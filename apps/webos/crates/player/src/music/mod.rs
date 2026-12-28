//! The music player (packages/tv/src/player/music.ts, the Android app's
//! `MusicPlayback`): one queue of tracks, played from keyed addresses, one
//! server session per track with its own client id (`<install id>-music`, so
//! a video doesn't end the music's session nor the other way round), its
//! progress reported. It plays on behind every page; a video or a live
//! channel starting makes it yield ([`MusicSession::yield_to_video`]).
//!
//! As on Android: a decode error in direct play asks again as a conversion,
//! once; a session gone (404) or a network error starts a new one where it
//! was, up to 3 times; a track that can't be played says so for 5 s, then the
//! next one plays; Previous restarts a track past 3 s; Repeat plays the queue
//! or the track again ([`queue`]), each time in a session of its own. Kept
//! from the TV app: a report every 30 s while paused, since LG's keyed
//! addresses die with a session the server stops hearing from. The user's
//! remote, on another of their devices, does what the buttons do
//! ([`MusicSession::obey`]).
//!
//! An audiobook's parts play as a queue of their own ([`book`]): once, in their order, at the
//! speed books play at, with Previous and Next going by chapter in a part that has some.
//!
//! Where the engine goes on into a source given ahead
//! ([`PlayerEngine::queue_next`]), the track that plays by itself after this
//! one is asked for 30 s before its end, beside it, and plays without a gap.
//! Whatever changes what comes next lets go of it. Where it can't (LG's), the
//! next track is asked for as this one ends.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use pley_core::ApiError;
use pley_core::http::NetError;
use pley_core::media::{EngineEvent, LoadRequest, MediaKind, PlayerEngine};
use pley_core::model::{
    Chapter, ClientCaps, Control, DeviceKind, ItemKind, ItemSummary, PlaybackInfo, PlaybackMethod, PlaybackMode,
    PlaybackRequest, ProgressReport, ProgressState, ServerEvent,
};
use pley_core::task::{Cancel, Promise};
use pley_i18n::t;

use crate::env::PlayerEnv;
use crate::remote::{Command, MUSIC_CONTROLS, RemoteAction, RemoteKind, RemotePlayer, remote_action};

pub mod book;
pub mod kept;
pub mod queue;

use book::Chapters;
pub use book::{BOOK_BACK_MS, BOOK_FORWARD_MS, BOOK_SPEEDS, is_book, nearest_speed, speed_after};
pub use kept::{MusicKeeper, SavedMusic, saved_music};
pub use queue::{MusicQueue, Repeat, shuffled};

/// Progress reports while music plays.
pub const REPORT_MS: i64 = 10_000;
/// While paused: the server forgets players it hasn't heard from for 90 s, and their addresses with them.
pub const PAUSED_REPORT_MS: i64 = 30_000;
/// New sessions for a track that keeps failing.
pub const MAX_RETRIES: u32 = 3;
/// A failing track is asked for again this long after.
const RETRY_AFTER_MS: i64 = 1_000;
/// How far a track plays before a failure is one of its own, not one more in a row.
const STEADY_MS: i64 = 10_000;
/// Earlier reports go first, this long at most, so the server ends the last session before this one starts.
const FLUSH_MS: u64 = 3_000;
/// How long a session's state is waited for after the engine fails.
const STATUS_MS: u64 = 20_000;
/// The next track is asked for this long before the one playing ends, where the engine takes it ahead.
pub const AHEAD_MS: i64 = 30_000;
/// A seek back this far from the end lets go of the track asked for ahead: the server forgets a
/// session it doesn't hear from.
const KEEP_AHEAD_MS: i64 = 60_000;
/// How long a track that can't be played says so before the next one plays.
pub const SKIP_AFTER_MS: i64 = 5_000;

/// Why the music stopped.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MusicError {
    Offline,
    SignedOut,
    Stopped,
    Unplayable,
}

impl MusicError {
    /// What Now Playing says (the Android app's words).
    pub fn text(self) -> &'static str {
        match self {
            MusicError::Offline => t!("player.music.offline"),
            MusicError::SignedOut => t!("player.music.signedOut"),
            MusicError::Stopped => t!("player.music.stopped"),
            MusicError::Unplayable => t!("player.music.unplayable"),
        }
    }

    fn of(e: &ApiError) -> MusicError {
        match e {
            ApiError::SessionStopped { .. } => MusicError::Stopped,
            ApiError::SignedOut => MusicError::SignedOut,
            _ if e.is(401) => MusicError::SignedOut,
            _ if e.unreachable() => MusicError::Offline,
            _ => MusicError::Unplayable,
        }
    }
}

/// What the music player is doing, for the pages that show it.
#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    pub track: ItemSummary,
    /// The place in play order, and how many there are.
    pub index: usize,
    pub count: usize,
    pub playing: bool,
    pub loading: bool,
    pub ended: bool,
    pub shuffle: bool,
    pub repeat: Repeat,
    /// Whether Next has somewhere to go: another track, or a book's next chapter.
    pub has_next: bool,
    /// The chapter playing, a place in [`MusicSession::chapters`]; none in music, before the first
    /// and in a part without chapters.
    pub chapter: Option<usize>,
    pub error: Option<MusicError>,
    /// The seconds until the next track plays, after one that can't be; Pause stops the count.
    pub next_in: Option<u32>,
}

/// Where Next or Previous leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Another track starts.
    Track,
    /// This place of the same track, which is the caller's to seek to.
    Within(i64),
    /// Nowhere.
    None,
}

/// A small random source for shuffling (xorshift, seeded from the clock).
fn clock_random() -> impl FnMut() -> f64 {
    let mut x =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x2545_f491, |d| d.as_nanos() as u64)
            | 1;
    move || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 11) as f64 / (1u64 << 53) as f64
    }
}

enum Done {
    Opened { g: u64, from_ms: i64, result: Result<PlaybackInfo, ApiError> },
    Ahead { g: u64, result: Result<PlaybackInfo, ApiError> },
    Status { g: u64, session: PlaybackInfo, result: Result<(), ApiError> },
    Chapters { part: i64, result: Result<Vec<Chapter>, ApiError> },
}

/// The track that plays by itself after this one, asked for ahead: its session, once the server
/// answers, waits in the engine behind what plays.
struct Ahead {
    /// Its place in the queue, and its id.
    index: usize,
    track: i64,
    session: Option<PlaybackInfo>,
}

/// The app's one music player.
pub struct MusicSession {
    env: PlayerEnv,
    engine: Box<dyn PlayerEngine>,
    queue: MusicQueue,
    now_playing: Option<NowPlaying>,
    session: Option<PlaybackInfo>,
    generation: Arc<AtomicU64>,
    /// The sessions asked for in a row for a track that fails.
    retries: u32,
    /// When it is asked for again, and from where.
    retry_at: Option<(i64, i64)>,
    /// The TV can't play the track's file as it is: it is asked for as a conversion.
    fallback: bool,
    report_at: Option<i64>,
    last_report_at: i64,
    /// Where the track is while the engine doesn't hold it: where it was asked for as it opens, where
    /// a video took over, or where a queue brought back waits. What the engine says meanwhile is
    /// about the track before.
    waiting_at: Option<i64>,
    /// A video took over, or the queue was brought back: the track waits, and a seek moves where.
    yielded: bool,
    /// Where the track opens, or was moved to last: where it is until the engine plays it.
    opens_at: i64,
    /// Where the engine last said the track is: one that closed after a failure says 0.
    last_at: i64,
    duration_ms: Option<u64>,
    buffered_end: Option<i64>,
    /// The track opens to play: the engine hasn't played or paused it yet. The remote counts it
    /// as playing, as Android's `playWhenReady` does.
    opening: bool,
    /// The remote paused the track while it opened: it opens paused.
    opens_paused: bool,
    /// It plays, or would if it could: a track that can't be played gives way to the next only then.
    wants_play: bool,
    ahead: Option<Ahead>,
    ahead_generation: Arc<AtomicU64>,
    /// Not asked ahead again for this track: the server refused it, or the engine did.
    ahead_refused: bool,
    /// Not asked ahead before this, the server having been out of reach.
    ahead_after: i64,
    /// Whether the engine goes on into a source given ahead; asked once.
    takes_next: Option<bool>,
    /// When the next track plays, after one that can't be.
    skip_at: Option<i64>,
    /// Tracks skipped one after another: a queue none of which plays stops.
    skipped: usize,
    /// The chapters of the part playing.
    chapters: Chapters,
    /// The speed books play at, and the one the engine was given last.
    book_speed: f32,
    rate: f32,
    now: i64,
    version: u64,
    jobs: Vec<Promise<Done>>,
    random: Box<dyn FnMut() -> f64 + Send>,
}

impl MusicSession {
    /// The music player on `engine`.
    pub fn new(env: PlayerEnv, engine: Box<dyn PlayerEngine>) -> MusicSession {
        MusicSession {
            env,
            engine,
            queue: MusicQueue::default(),
            now_playing: None,
            session: None,
            generation: Arc::new(AtomicU64::new(0)),
            retries: 0,
            retry_at: None,
            fallback: false,
            report_at: None,
            last_report_at: 0,
            waiting_at: None,
            yielded: false,
            opens_at: 0,
            last_at: 0,
            duration_ms: None,
            buffered_end: None,
            opening: false,
            opens_paused: false,
            wants_play: false,
            ahead: None,
            ahead_generation: Arc::new(AtomicU64::new(0)),
            ahead_refused: false,
            ahead_after: 0,
            takes_next: None,
            skip_at: None,
            skipped: 0,
            chapters: Chapters::default(),
            book_speed: 1.0,
            rate: 1.0,
            now: 0,
            version: 0,
            jobs: Vec::new(),
            random: Box::new(clock_random()),
        }
    }

    /// Shuffles with `random` (numbers in [0, 1)) instead of the clock's (tests).
    pub fn set_random(&mut self, random: impl FnMut() -> f64 + Send + 'static) {
        self.random = Box::new(random);
    }

    /// What plays; none once nothing does (Now Playing leaves the rail).
    pub fn now_playing(&self) -> Option<&NowPlaying> {
        self.now_playing.as_ref()
    }

    /// The queue in play order.
    pub fn list(&self) -> &[ItemSummary] {
        self.queue.tracks()
    }

    /// The queue.
    pub fn queue(&self) -> &MusicQueue {
        &self.queue
    }

    /// Changes with every change of what shows.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether an answer is still to come (tests wait for them).
    pub fn busy(&self) -> bool {
        !self.jobs.is_empty() || !self.env.reporter.idle()
    }

    /// Where the track is.
    pub fn position_ms(&self) -> i64 {
        if self.now_playing.as_ref().is_some_and(|n| n.ended) {
            return self.duration_ms();
        }
        if self.opening {
            return self.waiting_at.unwrap_or(self.opens_at);
        }
        self.waiting_at.unwrap_or_else(|| self.engine.position_ms() as i64)
    }

    /// Whether the track is on its way: asked for, or loading in the engine, which hasn't played or
    /// paused it yet.
    pub fn starting(&self) -> bool {
        let waits = self.now_playing.as_ref().is_some_and(|n| n.loading && !n.playing && n.error.is_none() && !n.ended);
        waits && (self.opening || self.session.is_none())
    }

    /// A track on its way opens paused, or playing after all.
    pub fn open_paused(&mut self, paused: bool) {
        if !self.starting() {
            return;
        }
        self.opens_paused = paused;
        self.wants_play = !paused;
        if self.session.is_some() && self.waiting_at.is_none() {
            if paused { self.engine.pause() } else { self.engine.play() }
        }
    }

    /// Whether the music gave way to a video, or was brought back: it waits at
    /// [`MusicSession::position_ms`], which a seek moves, and Play starts it there.
    pub fn given_way(&self) -> bool {
        self.yielded && self.now_playing.as_ref().is_some_and(|n| !n.ended)
    }

    /// The chapters of the part playing, by start; none for music, for a part of one, and until they
    /// are read.
    pub fn chapters(&self) -> &[Chapter] {
        self.chapters.list()
    }

    /// The speed books play at.
    pub fn book_speed(&self) -> f32 {
        self.book_speed
    }

    /// The speed what plays now plays at: music plays as recorded.
    pub fn speed(&self) -> f32 {
        if self.queue.is_book() { self.book_speed } else { 1.0 }
    }

    /// Books play at `speed`, one of [`BOOK_SPEEDS`], from now on; false when the engine can't.
    pub fn set_book_speed(&mut self, speed: f32) -> bool {
        if !BOOK_SPEEDS.contains(&speed) {
            return false;
        }
        let before = std::mem::replace(&mut self.book_speed, speed);
        if self.holds_track() && !self.apply_speed() {
            self.book_speed = before;
            return false;
        }
        self.changed();
        true
    }

    /// Gives the engine the speed of what plays; false when it can't play at it.
    fn apply_speed(&mut self) -> bool {
        let speed = self.speed();
        if speed != self.rate && !self.engine.set_rate(speed) {
            return false;
        }
        self.rate = speed;
        true
    }

    /// The track's length: the engine's, else the item's.
    pub fn duration_ms(&self) -> i64 {
        match self.duration_ms.filter(|d| *d > 0) {
            Some(d) => d as i64,
            None => self.queue.current().and_then(|t| t.duration_ms).unwrap_or(0),
        }
    }

    /// Where what is loaded ends.
    pub fn buffered_ms(&self) -> i64 {
        self.buffered_end.unwrap_or(0)
    }

    /// When [`MusicSession::tick`] has something to do next.
    pub fn next_wake(&self) -> Option<i64> {
        let count = self.skip_at.map(|at| at - (at - self.now - 1).max(0) / 1_000 * 1_000);
        let playing = self.now_playing.as_ref().is_some_and(|n| n.playing);
        let chapter =
            self.chapters.next_in(self.position_ms(), self.speed()).filter(|_| playing).map(|ms| self.now + ms);
        [self.report_at, self.retry_at.map(|r| r.0), count, self.ahead_due(), chapter].into_iter().flatten().min()
    }

    fn changed(&mut self) {
        self.version += 1;
    }

    fn update(&mut self, f: impl FnOnce(&mut NowPlaying)) {
        if let Some(n) = &mut self.now_playing {
            f(n);
            self.version += 1;
        }
    }

    /// Plays `tracks` from `at`; shuffled, `at` first and the rest in a random order.
    pub fn play(&mut self, tracks: Vec<ItemSummary>, at: usize, shuffle: bool) {
        self.play_from(tracks, at, shuffle, 0);
    }

    /// [`MusicSession::play`], `from_ms` into the first track (a remote's cast says where).
    pub fn play_from(&mut self, tracks: Vec<ItemSummary>, at: usize, shuffle: bool, from_ms: i64) {
        if tracks.is_empty() {
            return;
        }
        self.catch_up();
        self.end_session();
        self.queue.start(tracks, at, if shuffle { Some(&mut *self.random) } else { None });
        self.skipped = 0;
        self.start_track(from_ms.max(0));
    }

    /// Makes what was `saved` the queue without playing it: its track waits where it was, and Play
    /// starts it there. Nothing is asked of the server until then.
    pub fn cue(&mut self, saved: SavedMusic) {
        if saved.tracks.is_empty() {
            return;
        }
        self.stop();
        self.queue.restore(saved.tracks, saved.given, saved.index, saved.repeat);
        self.yielded = true;
        self.waiting_at = Some(saved.position_ms.max(0));
        self.now_playing = self.queue.current().cloned().map(|track| self.describe(track));
        self.read_chapters();
        self.changed();
    }

    /// Given way, waits at `ms` of the track at `position` instead (a book heard elsewhere since).
    pub fn wait_at(&mut self, position: usize, ms: i64) {
        if !self.given_way() || !self.queue.jump_to(position) {
            return;
        }
        self.waiting_at = Some(ms.max(0));
        self.now_playing = self.queue.current().cloned().map(|track| self.describe(track));
        self.read_chapters();
        self.changed();
    }

    /// Play or pause; after the end, the last track again; after an error or a video, a new session where it was.
    pub fn toggle(&mut self) {
        // Counting down to the next track, it is about to play.
        if self.skip_at.is_some() || self.now_playing.as_ref().is_some_and(|n| n.playing) {
            self.pause();
        } else {
            self.resume();
        }
    }

    /// Plays, unless it does.
    pub fn resume(&mut self) {
        let Some(now) = self.now_playing.as_ref().filter(|n| !n.playing) else { return };
        if now.ended {
            self.start_track(0);
        } else if now.error.is_some() || self.session.is_none() {
            self.retries = 0;
            self.start(self.position_ms());
        } else {
            self.wants_play = true;
            // At once, as a pause: the dashboard would show it paused until the next report, 10 s on.
            // Said before it plays: a player lost meanwhile gives 0 as its place.
            self.report(ProgressState::Playing);
            self.engine.play();
        }
    }

    /// Pauses; on a track that can't be played, the next one waits too.
    pub fn pause(&mut self) {
        self.wants_play = false;
        self.stop_counting();
        if self.now_playing.as_ref().is_some_and(|n| n.playing) {
            self.engine.pause();
        }
    }

    /// Nothing plays any more: the session ends and the queue goes.
    pub fn stop(&mut self) {
        self.catch_up();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.engine.pause();
        self.end_session();
        self.drop_ahead();
        self.engine.unload();
        self.queue.clear();
        self.retries = 0;
        self.retry_at = None;
        self.waiting_at = None;
        self.yielded = false;
        self.skip_at = None;
        self.skipped = 0;
        self.chapters = Chapters::default();
        // An answer that came and wasn't read yet: its session goes too.
        for mut job in std::mem::take(&mut self.jobs) {
            if let Some(Done::Opened { result: Ok(info), .. } | Done::Ahead { result: Ok(info), .. }) = job.take() {
                self.let_go(&info);
            }
        }
        self.opening = false;
        self.wants_play = false;
        self.now_playing = None;
        self.changed();
    }

    /// The next track, or a book's next chapter.
    pub fn go_next(&mut self) -> Step {
        self.catch_up();
        self.skipped = 0;
        if let Some(start) = self.chapters_now().and_then(|c| c.next_start(self.position_ms())) {
            self.seek_to(start);
            return Step::Within(start);
        }
        if !self.queue.has_next() {
            return Step::None;
        }
        self.end_session();
        self.queue.go_next();
        self.start_track(0);
        Step::Track
    }

    /// The track before; this one from its start when past 3 s, or the first. In a book, so by its
    /// chapters, then by its parts.
    pub fn go_previous(&mut self) -> Step {
        self.catch_up();
        if self.queue.is_empty() {
            return Step::None;
        }
        self.skipped = 0;
        let mut position = self.position_ms();
        if let Some(chapters) = self.chapters_now().filter(|c| c.at(position).is_some()) {
            if let Some(start) = chapters.previous_start(position) {
                self.seek_to(start);
                return Step::Within(start);
            }
            // In the first chapter's first seconds, an introduction before it or not: as from the
            // part's start.
            position = 0;
        }
        if self.queue.restarts(position) {
            self.seek_to(0);
            return Step::Within(0);
        }
        self.end_session();
        self.queue.go_previous();
        self.start_track(0);
        Step::Track
    }

    /// The track at `position` of the queue.
    pub fn jump_to(&mut self, position: usize) {
        if position >= self.queue.len() {
            return;
        }
        self.catch_up();
        self.skipped = 0;
        self.end_session();
        self.queue.jump_to(position);
        self.start_track(0);
    }

    /// Seeks in place: a conversion's playlist lists the whole track too. A track still asked for is
    /// asked for there instead; one that waits (the music gave way, or it failed) goes on waiting,
    /// there. Whether it moved within the session playing.
    pub fn seek_to(&mut self, ms: i64) -> bool {
        self.catch_up();
        let ms = ms.max(0);
        let failed = self.now_playing.as_ref().is_some_and(|n| n.error.is_some());
        // The engine gave up, and the server is being asked why.
        let asking = self.session.is_some() && self.waiting_at.is_some();
        if self.given_way() || failed || asking {
            self.waiting_at = Some(ms);
        } else if self.session.is_some() {
            self.engine.seek(ms as u64);
        } else {
            if !self.queue.is_empty() {
                let ended = self.now_playing.as_ref().is_some_and(|n| n.ended);
                if ended { self.start(ms) } else { self.start_again(ms) }
            }
            return false;
        }
        (self.opens_at, self.last_at) = (ms, ms);
        self.follow_chapter();
        self.changed();
        self.waiting_at.is_none()
    }

    /// Shuffle on (the track playing first) or off (the given order, at the same track).
    pub fn set_shuffle(&mut self, on: bool) {
        self.queue.set_shuffle(on, &mut *self.random);
        self.queue_changed();
    }

    /// What plays again once it ends: the queue, the track or nothing, from the track playing on.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.queue.set_repeat(repeat);
        self.queue_changed();
    }

    /// Another track may come next: what was asked for ahead follows, and what shows says so.
    fn queue_changed(&mut self) {
        self.look_ahead();
        let q = &self.queue;
        let (index, shuffle, repeat, has_next) = (q.index(), q.shuffle(), q.repeat(), self.has_next());
        self.update(|n| {
            n.index = index;
            n.shuffle = shuffle;
            n.repeat = repeat;
            n.has_next = has_next;
        });
    }

    /// A video takes the screen and the TV's media pipeline: the music pauses
    /// and lets go of its session; the queue and the place stay, and Play
    /// starts a new session there. A track on its way doesn't come.
    pub fn yield_to_video(&mut self) {
        if self.now_playing.is_none() || self.given_way() {
            return;
        }
        self.catch_up();
        self.generation.fetch_add(1, Ordering::SeqCst);
        self.engine.pause();
        let at = self.position_ms();
        self.end_session();
        self.drop_ahead();
        self.stop_counting();
        self.engine.unload();
        self.retry_at = None;
        self.opening = false;
        self.wants_play = false;
        self.update(|n| {
            n.playing = false;
            n.loading = false;
        });
        self.waiting_at = Some(at);
        self.yielded = true;
    }

    /// What the server says happened elsewhere: a stop of the music's session, or a command of
    /// the user's remote on another device.
    pub fn server_event(&mut self, event: &ServerEvent) {
        if let ServerEvent::SessionStopped { session_id, .. } = event
            && self.session.as_ref().is_some_and(|s| s.session_id == *session_id)
        {
            self.engine.pause();
            self.session = None;
            self.report_at = None;
            self.fail(MusicError::Stopped);
        } else if let Some(command) = Command::of(event) {
            self.obey(&command);
        }
    }

    /// The session the track plays in; none between tracks, after an error or a video took over.
    pub fn session_id(&self) -> Option<&str> {
        self.session.as_ref().map(|s| s.session_id.as_str())
    }

    /// A command of the user's remote, on another device, for the track playing
    /// ([`crate::remote`] has the rule), as the buttons here do it: what changed is reported at
    /// once, so the remote sees it. A pause reports as any pause does, another track with its own
    /// session; a play or pause that finds it so already says it again. What it did.
    pub fn obey(&mut self, command: &Command) -> RemoteAction {
        let Some(now) = self.now_playing.as_ref().filter(|n| n.error.is_none() && !n.ended) else {
            return RemoteAction::None;
        };
        let Some(session) = self.session.as_ref() else { return RemoteAction::None };
        let player = RemotePlayer {
            kind: RemoteKind::Music { index: self.queue.index() },
            session: Some(&session.session_id),
            playing: now.playing || (self.opening && !self.opens_paused),
            position_ms: self.position_ms(),
            duration_ms: Some(self.duration_ms()).filter(|d| *d > 0),
            has_next: self.has_next(),
        };
        let playing = player.playing;
        let mut action = remote_action(&player, command);
        // The button here knows more of where Previous goes: round a queue that repeats.
        if command.command == Control::Previous && action != RemoteAction::None {
            action = RemoteAction::Previous;
        }
        let state = if playing { ProgressState::Playing } else { ProgressState::Paused };
        match action {
            RemoteAction::Play => {
                self.opens_paused = false;
                self.wants_play = true;
                self.engine.play();
                self.report(ProgressState::Playing);
            }
            RemoteAction::Pause if self.opening => {
                // The engine opens it paused, and only then says so: the remote hears it now.
                self.opens_paused = true;
                self.wants_play = false;
                self.engine.pause();
                self.report(ProgressState::Paused);
            }
            RemoteAction::Pause => self.pause(),
            // Playing or paused already: said again, so a remote a little behind settles.
            RemoteAction::Report => self.report(state),
            RemoteAction::Seek(at) => {
                if self.seek_to(at) {
                    self.report_from(state, at);
                }
            }
            RemoteAction::Next | RemoteAction::Previous => {
                // The same track, moved: told at once, as a seek is. Another tells with its own session.
                let before = self.session_id().map(str::to_string);
                let step = if action == RemoteAction::Next { self.go_next() } else { self.go_previous() };
                if let Step::Within(at) = step
                    && self.session_id() == before.as_deref()
                {
                    self.report_from(state, at);
                }
            }
            RemoteAction::None
            | RemoteAction::Channel(_)
            | RemoteAction::Audio(_)
            | RemoteAction::Subtitles(_)
            | RemoteAction::Quality(_) => {}
        }
        action
    }

    /// Plays the queue's current track from `from_ms`: another one than before, or the same again.
    fn start_track(&mut self, from_ms: i64) {
        self.retries = 0;
        self.fallback = false;
        self.ahead_refused = false;
        self.ahead_after = 0;
        self.start(from_ms);
    }

    /// The same track in a new session: paused, it opens paused.
    fn start_again(&mut self, from_ms: i64) {
        let paused = !self.wants_play;
        self.start(from_ms);
        if paused {
            self.opens_paused = true;
            self.wants_play = false;
        }
    }

    fn start(&mut self, from_ms: i64) {
        let Some(track) = self.queue.current().cloned() else { return };
        // Asked for as it comes: whatever was asked for ahead is let go.
        self.drop_ahead();
        let g = self.generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.retry_at = None;
        self.skip_at = None;
        self.yielded = false;
        self.waiting_at = Some(from_ms);
        (self.opens_at, self.last_at) = (from_ms, from_ms);
        self.duration_ms = None;
        self.buffered_end = None;
        self.opening = true;
        self.opens_paused = false;
        self.wants_play = true;
        let id = track.id;
        self.now_playing = Some(self.describe(track));
        self.update(|n| n.loading = true);
        self.read_chapters();
        let reporter = self.env.reporter.clone();
        let mode = if self.fallback { PlaybackMode::Transcode } else { PlaybackMode::Auto };
        let ask = self.ask(id, from_ms, mode, false, g);
        self.jobs.push(self.env.tasks.spawn(move || {
            // Earlier reports first, so the server ends the last session before this one starts.
            reporter.flush(Duration::from_millis(FLUSH_MS));
            Done::Opened { g, from_ms, result: ask() }
        }));
    }

    /// `track`, the queue's current one, neither playing nor loading.
    fn describe(&self, track: ItemSummary) -> NowPlaying {
        NowPlaying {
            track,
            index: self.queue.index(),
            count: self.queue.len(),
            playing: false,
            loading: false,
            ended: false,
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
            has_next: self.has_next(),
            chapter: self.chapters_now().and_then(|c| c.at(self.position_ms())),
            error: None,
            next_in: None,
        }
    }

    /// The chapters of the queue's track, once they are read; none past its end.
    fn chapters_now(&self) -> Option<&Chapters> {
        let track = self.queue.current().map(|t| t.id);
        let ended = self.now_playing.as_ref().is_some_and(|n| n.ended);
        Some(&self.chapters).filter(|c| c.of == track && !ended && !c.list().is_empty())
    }

    /// Whether Next has another track to go to, or another chapter.
    fn has_next(&self) -> bool {
        self.queue.has_next() || self.chapters_now().is_some_and(|c| c.next_start(self.position_ms()).is_some())
    }

    /// Reads the chapters of a book's part, from its file, once per part: it plays as a whole
    /// meanwhile, and when the server can't say.
    fn read_chapters(&mut self) {
        let part = self.queue.current().filter(|t| t.kind == ItemKind::Part).map(|t| t.id);
        if part.is_some() && self.chapters.of == part {
            return;
        }
        self.chapters = Chapters::of(part);
        if let Some(part) = part {
            let server = self.env.server.clone();
            self.jobs.push(self.env.tasks.spawn(move || {
                let result = server.item(part).map(|mut detail| match detail.files.first_mut() {
                    Some(file) => std::mem::take(&mut file.chapters),
                    None => Vec::new(),
                });
                Done::Chapters { part, result }
            }));
        }
    }

    /// What plays says which chapter it is in, and whether there is another.
    fn follow_chapter(&mut self) {
        if self.chapters.list().is_empty() {
            return;
        }
        let chapter = self.chapters_now().and_then(|c| c.at(self.position_ms()));
        let has_next = self.has_next();
        if self.now_playing.as_ref().is_some_and(|n| n.chapter != chapter || n.has_next != has_next) {
            self.update(|n| (n.chapter, n.has_next) = (chapter, has_next));
        }
    }

    /// Asks the server for a session for `track`, on a task; `ahead`: beside the one playing, which
    /// plays on. A session nobody waits for any more by the time it comes is let go.
    fn ask(
        &self,
        track: i64,
        from_ms: i64,
        mode: PlaybackMode,
        ahead: bool,
        g: u64,
    ) -> impl FnOnce() -> Result<PlaybackInfo, ApiError> + Send + 'static {
        let (server, reporter, caps) = (self.env.server.clone(), self.env.reporter.clone(), self.env.caps.clone());
        let generation = if ahead { &self.ahead_generation } else { &self.generation }.clone();
        let client_id = format!("{}-music", self.env.client_id);
        let keyed_urls = self.env.keyed_urls;
        move || {
            let body = PlaybackRequest {
                item_id: track,
                start_ms: (from_ms > 0).then_some(from_ms),
                mode,
                client_id: Some(client_id),
                keep_previous: ahead,
                ahead,
                keyed_urls,
                controls: MUSIC_CONTROLS.to_vec(),
                device_kind: Some(DeviceKind::Tv),
                caps: caps().map_or_else(ClientCaps::empty, |r| r.caps),
                ..PlaybackRequest::default()
            };
            // Not canceled with the player: a session the server made is always let go.
            let result = Cancel::new().scope(|| server.play(&body));
            if let Ok(info) = &result
                && generation.load(Ordering::SeqCst) != g
            {
                let (server, session) = (server.clone(), info.session_id.clone());
                reporter.send(move || {
                    let _ = server.stop_session(&session);
                });
                return Err(ApiError::Net(NetError::Cancelled));
            }
            result
        }
    }

    /// What the engine opens for `info`, from `from_ms`.
    fn source(&self, info: &PlaybackInfo, from_ms: i64) -> LoadRequest {
        let kind = if info.hls { MediaKind::Hls } else { MediaKind::File };
        let mut req = LoadRequest::new(self.env.server.url(&info.url), kind);
        // A conversion's playlist lists the whole track: it too starts where it was.
        req.start_ms = from_ms.max(0) as u64;
        req.duration_hint_ms = (info.duration_ms > 0).then_some(info.duration_ms as u64);
        req.autoplay = true;
        req
    }

    /// Lets go of a session that never played: no report.
    fn let_go(&self, info: &PlaybackInfo) {
        let (server, session) = (self.env.server.clone(), info.session_id.clone());
        self.env.reporter.send(move || {
            let _ = server.stop_session(&session);
        });
    }

    /// Whether the engine holds the queue's track in a session, so the one after it may wait behind.
    fn holds_track(&self) -> bool {
        self.session.is_some()
            && self.waiting_at.is_none()
            && self.now_playing.as_ref().is_some_and(|n| n.error.is_none() && !n.ended)
    }

    /// How long the track has left at the speed it plays; none while that isn't known.
    fn left_ms(&self) -> Option<i64> {
        let duration = self.duration_ms();
        let left = (duration - self.position_ms()).max(0) as f64 / f64::from(self.speed());
        (duration > 0).then_some(left as i64)
    }

    /// Whether the next track isn't asked for ahead yet and may be, [`AHEAD_MS`] before the end.
    fn may_ask_ahead(&self) -> bool {
        self.ahead.is_none()
            && !self.ahead_refused
            && self.takes_next != Some(false)
            && self.holds_track()
            && self.now_playing.as_ref().is_some_and(|n| n.playing)
            && self.queue.upcoming().is_some()
    }

    /// When the next track is asked for ahead.
    fn ahead_due(&self) -> Option<i64> {
        let left = self.left_ms().filter(|_| self.may_ask_ahead())?;
        Some((self.now + (left - AHEAD_MS).max(0)).max(self.ahead_after))
    }

    /// Asks for the track that plays by itself after this one a while before this one's end, for the
    /// engine to go on into without a gap, and lets go of it once another comes next, or a seek
    /// takes this one back from its end.
    fn look_ahead(&mut self) {
        let next = self.queue.upcoming().map(|i| (i, self.queue.tracks()[i].id));
        if let Some(a) = &self.ahead {
            let near = self.left_ms().is_none_or(|left| left <= KEEP_AHEAD_MS);
            if self.holds_track() && next == Some((a.index, a.track)) && near {
                return;
            }
            self.drop_ahead();
        }
        let Some((index, track)) = next else { return };
        if !self.may_ask_ahead() {
            return;
        }
        if !*self.takes_next.get_or_insert_with(|| self.engine.queue_next(None)) {
            return;
        }
        if self.now < self.ahead_after || self.left_ms().is_none_or(|left| left > AHEAD_MS) {
            return;
        }
        let g = self.ahead_generation.fetch_add(1, Ordering::SeqCst) + 1;
        self.ahead = Some(Ahead { index, track, session: None });
        let ask = self.ask(track, 0, PlaybackMode::Auto, true, g);
        self.jobs.push(self.env.tasks.spawn(move || Done::Ahead { g, result: ask() }));
    }

    /// Hears of a track the engine has gone on to since the last tick, before anything asks where the
    /// track is: the one that ended isn't at the start of the next.
    fn catch_up(&mut self) {
        if self.ahead.as_ref().is_some_and(|a| a.session.is_some()) {
            for event in self.engine.events() {
                self.on_engine(event);
            }
        }
    }

    /// Lets go of what was asked for ahead, in the engine and on the server.
    fn drop_ahead(&mut self) {
        let Some(a) = self.ahead.take() else { return };
        self.ahead_generation.fetch_add(1, Ordering::SeqCst);
        if let Some(info) = a.session {
            self.engine.queue_next(None);
            self.let_go(&info);
        }
    }

    /// The server answered for the track asked for ahead: it waits behind this one in the engine.
    fn came_ahead(&mut self, result: Result<PlaybackInfo, ApiError>) {
        match result {
            Ok(info) => {
                if self.engine.queue_next(Some(self.source(&info, 0))) {
                    if let Some(a) = &mut self.ahead {
                        a.session = Some(info);
                    }
                } else {
                    self.ahead = None;
                    self.ahead_refused = true;
                    self.let_go(&info);
                }
            }
            Err(e) => {
                self.ahead = None;
                // Refused (no conversion free beside this one, say): the next track is asked for as it
                // comes. Out of reach for a moment, it is asked for again.
                if e.unreachable() {
                    self.ahead_after = self.now + REPORT_MS;
                } else {
                    self.ahead_refused = true;
                }
            }
        }
    }

    /// The track ended and the engine went on to the one given ahead: this one's session ends at its
    /// length, as at any end, and that one's is the track's now.
    fn went_on(&mut self) {
        let Some(track) = self.queue.current().map(|t| t.id) else { return };
        let ahead = self.ahead.take();
        self.ahead_generation.fetch_add(1, Ordering::SeqCst);
        let upcoming = self.queue.upcoming().map(|i| (i, self.queue.tracks()[i].id));
        let (next, stray) = match ahead {
            Some(a) if upcoming == Some((a.index, a.track)) => (a.session, None),
            Some(a) => (None, a.session),
            None => (None, None),
        };
        // It plays before the one before ends, so the server lists one or the other all along.
        if let (Some(info), Some((_, id))) = (&next, upcoming) {
            self.send_report(id, info, ProgressState::Playing, 0, info.duration_ms);
        }
        if let Some(last) = self.session.take() {
            let length = if last.duration_ms > 0 { last.duration_ms } else { self.duration_ms() };
            self.send_report(track, &last, ProgressState::Stopped, length, length);
            self.let_go(&last);
        }
        let Some(info) = next else {
            // Not the track to come: that one is asked for now.
            if let Some(info) = stray {
                self.let_go(&info);
            }
            self.engine.unload();
            self.after_the_end();
            return;
        };
        self.queue.advance();
        self.retries = 0;
        self.fallback = false;
        (self.opens_at, self.last_at) = (0, 0);
        self.skipped = 0;
        self.ahead_refused = false;
        self.ahead_after = 0;
        self.duration_ms = (info.duration_ms > 0).then_some(info.duration_ms as u64);
        self.buffered_end = None;
        self.session = Some(info);
        self.report_at = Some(self.now + REPORT_MS);
        if let Some(track) = self.queue.current().cloned() {
            self.now_playing = Some(NowPlaying { playing: true, ..self.describe(track) });
            self.read_chapters();
            self.changed();
        }
    }

    /// Collects answers and engine events and runs what is due at `now`; true when what shows changed.
    pub fn tick(&mut self, now: i64) -> bool {
        let before = self.version;
        self.now = now.max(self.now);
        self.collect();
        for event in self.engine.events() {
            self.on_engine(event);
        }
        self.count_down();
        if let Some((at, from)) = self.retry_at
            && self.now >= at
        {
            self.retry_at = None;
            self.start_again(from);
        }
        if self.report_at.is_some_and(|t| self.now >= t) {
            self.report_at = Some(self.now + REPORT_MS);
            let playing = self.now_playing.as_ref().is_some_and(|n| n.playing);
            if playing {
                self.report(ProgressState::Playing);
            } else if self.now - self.last_report_at >= PAUSED_REPORT_MS {
                self.report(ProgressState::Paused);
                // Paused a while: the session asked for ahead, which reports nothing until it plays, goes.
                self.drop_ahead();
            }
        }
        self.collect();
        self.look_ahead();
        self.follow_chapter();
        if self.holds_track() && self.position_ms() > 0 {
            self.last_at = self.position_ms();
        }
        self.version != before
    }

    fn collect(&mut self) {
        let mut i = 0;
        while i < self.jobs.len() {
            if self.jobs[i].ready() {
                if let Some(d) = self.jobs.swap_remove(i).take() {
                    self.on_done(d);
                }
            } else if self.jobs[i].failed() {
                self.jobs.swap_remove(i);
            } else {
                i += 1;
            }
        }
    }

    fn on_done(&mut self, done: Done) {
        let current = |g: u64| g == self.generation.load(Ordering::SeqCst);
        match done {
            Done::Opened { g, from_ms, result } => match result {
                // Nobody waits for it any more.
                Ok(info) if !current(g) => self.let_go(&info),
                Err(_) if !current(g) => {}
                Ok(info) => {
                    let mut req = self.source(&info, from_ms);
                    req.autoplay = !self.opens_paused;
                    self.session = Some(info);
                    self.engine.load(req);
                    self.waiting_at = None;
                    // An engine that keeps the speed of the source before may or may not: it is told
                    // again. One that can't play at it plays the book as recorded.
                    let speed = self.speed();
                    if speed != 1.0 {
                        self.rate = 1.0;
                    }
                    if !self.apply_speed() {
                        self.book_speed = 1.0;
                    }
                    self.report_at = Some(self.now + REPORT_MS);
                }
                Err(e) => self.fail(MusicError::of(&e)),
            },
            Done::Ahead { g, result } => {
                if self.ahead_generation.load(Ordering::SeqCst) == g {
                    self.came_ahead(result);
                } else if let Ok(info) = result {
                    self.let_go(&info);
                }
            }
            Done::Chapters { part, result } => {
                if self.chapters.of != Some(part) {
                    return;
                }
                match result {
                    Ok(chapters) => {
                        self.chapters.read(&chapters);
                        self.follow_chapter();
                        self.changed();
                    }
                    // Asked for again the next time the part starts.
                    Err(_) => self.chapters = Chapters::default(),
                }
            }
            Done::Status { g, session, result } => {
                if !current(g) {
                    return;
                }
                match result {
                    Ok(()) => self.track_failed(session),
                    Err(ApiError::SessionStopped { .. }) => self.stopped_by_server(&session.session_id),
                    Err(e) if e.is(404) => {
                        self.session = None;
                        self.report_at = None;
                        if self.retries < MAX_RETRIES {
                            self.retries += 1;
                            self.start_again(self.position_ms());
                        } else {
                            self.fail(MusicError::Unplayable);
                        }
                    }
                    Err(e) if e.unreachable() => self.fail(MusicError::Offline),
                    Err(_) => self.track_failed(session),
                }
            }
        }
    }

    fn on_engine(&mut self, event: EngineEvent) {
        // The track before, playing on until the one asked for comes: nothing about this one.
        if self.waiting_at.is_some() {
            return;
        }
        match event {
            EngineEvent::Playing => {
                self.opening = false;
                self.wants_play = true;
                self.skipped = 0;
                self.update(|n| {
                    n.playing = true;
                    n.loading = false;
                });
            }
            EngineEvent::Paused => {
                // A track that opens paused has loaded.
                let opened = std::mem::take(&mut self.opening);
                self.wants_play = false;
                self.update(|n| {
                    n.playing = false;
                    n.loading &= !opened;
                });
                self.report(ProgressState::Paused);
            }
            EngineEvent::Waiting(waiting) => self.update(|n| n.loading = waiting),
            EngineEvent::Loaded { duration_ms } => self.duration_ms = duration_ms,
            EngineEvent::Buffered { ahead_ms } => {
                self.buffered_end = Some(self.engine.position_ms() as i64 + ahead_ms as i64);
            }
            EngineEvent::Next => self.went_on(),
            EngineEvent::Ended => self.track_ended(),
            EngineEvent::Error { .. } => self.failed(),
            EngineEvent::FirstPicture
            | EngineEvent::AudioTracks(_)
            | EngineEvent::VideoInfo { .. }
            | EngineEvent::KeepsSpeed => {}
        }
    }

    /// The engine gave up, which it says no more about. The session tells:
    /// gone means a new one where it was; stopped means the server stopped it;
    /// no answer, the server is out of reach; alive, the track is at fault.
    fn failed(&mut self) {
        let Some(session) = self.session.clone() else { return };
        if self.now_playing.is_none() {
            return;
        }
        // The place is kept here from now on: an engine that closed says 0.
        let at = match self.position_ms() {
            0 => self.last_at,
            at => at,
        };
        self.waiting_at = Some(at);
        self.opening = false;
        if at - self.opens_at >= STEADY_MS {
            self.retries = 0;
        }
        let g = self.generation.load(Ordering::SeqCst);
        let server = self.env.server.clone();
        self.jobs.push(self.env.tasks.spawn(move || {
            let result = server.session_status(&session.session_id, Duration::from_millis(STATUS_MS)).map(drop);
            Done::Status { g, session, result }
        }));
    }

    fn track_failed(&mut self, session: PlaybackInfo) {
        // A file the TV can't decode: once more as a conversion; other trouble: a few new sessions.
        let at = self.position_ms();
        if session.method == PlaybackMethod::Direct && !self.fallback {
            self.fallback = true;
            self.retries += 1;
            self.end_session();
            self.start_again(at);
            return;
        }
        if self.retries < MAX_RETRIES {
            self.retries += 1;
            self.end_session();
            self.retry_at = Some((self.now + RETRY_AFTER_MS, at));
            // It loads until then: Pause opens it paused, as while any track opens.
            self.update(|n| {
                n.playing = false;
                n.loading = true;
            });
            return;
        }
        self.end_session();
        self.fail(MusicError::Unplayable);
    }

    /// The track fails for good. One that can't be played, while the music plays, gives way to the
    /// next after a moment to read why: not when the server is out of reach (the next would fail
    /// the same way), at the queue's end, or once round a queue none of which plays.
    fn fail(&mut self, why: MusicError) {
        self.drop_ahead();
        // Play tries again from there, whatever the engine says without a session.
        self.waiting_at = Some(self.position_ms());
        self.opening = false;
        // Out of reach, the session goes too: Play asks for one of its own.
        self.end_session();
        // The track before may play on until another comes: none will.
        self.engine.pause();
        let skips = why == MusicError::Unplayable
            && self.wants_play
            && self.queue.has_next()
            && self.skipped + 1 < self.queue.len();
        self.skip_at = skips.then_some(self.now + SKIP_AFTER_MS);
        self.update(|n| {
            n.playing = false;
            n.loading = false;
            n.error = Some(why);
            n.next_in = skips.then_some((SKIP_AFTER_MS / 1_000) as u32);
        });
    }

    /// Counts down to the next track after one that can't be played, then plays it.
    fn count_down(&mut self) {
        let Some(at) = self.skip_at else { return };
        if self.now >= at {
            self.skip_at = None;
            self.skipped += 1;
            if self.queue.go_next() {
                self.start_track(0);
            } else {
                // Repeat or Shuffle changed meanwhile: there is none after it any more.
                self.update(|n| n.next_in = None);
            }
            return;
        }
        let left = ((at - self.now + 999) / 1_000) as u32;
        if self.now_playing.as_ref().is_some_and(|n| n.next_in != Some(left)) {
            self.update(|n| n.next_in = Some(left));
        }
    }

    /// The next track doesn't play by itself after all.
    fn stop_counting(&mut self) {
        if self.skip_at.take().is_some() {
            self.update(|n| n.next_in = None);
        }
    }

    fn track_ended(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        // `stopped` at its length, then the session's end (once, as on Android).
        self.end_session();
        // The engine didn't go on to what was asked for ahead: it came too late.
        self.drop_ahead();
        self.after_the_end();
    }

    /// What follows a track that has ended: the next, the first again while the queue repeats, this
    /// one again while it does, or nothing.
    fn after_the_end(&mut self) {
        if self.queue.advance() {
            self.start_track(0);
        } else {
            self.wants_play = false;
            self.update(|n| {
                n.playing = false;
                n.ended = true;
                n.chapter = None;
                n.has_next = false;
            });
        }
    }

    fn report(&mut self, state: ProgressState) {
        self.report_from(state, self.position_ms());
    }

    /// `position_ms`: where the track went, when the TV's player may not say so yet (just after a seek).
    fn report_from(&mut self, state: ProgressState, position_ms: i64) {
        let (Some(s), Some(track)) = (self.session.as_ref(), self.queue.current()) else { return };
        self.send_report(track.id, s, state, position_ms, self.duration_ms());
        self.last_report_at = self.now;
    }

    fn send_report(&self, item: i64, session: &PlaybackInfo, state: ProgressState, position_ms: i64, duration_ms: i64) {
        // A track has no tracks for the remote to pick: its reports name none.
        let report = ProgressReport {
            position_ms,
            duration_ms: Some(duration_ms).filter(|d| *d > 0),
            state,
            session_id: Some(session.session_id.clone()),
            ..ProgressReport::default()
        };
        let server = self.env.server.clone();
        self.env.reporter.send(move || {
            let _ = server.progress(item, &report);
        });
    }

    /// The track's session ends: its last position, then the session itself.
    fn end_session(&mut self) {
        self.report(ProgressState::Stopped);
        if let Some(s) = self.session.take() {
            self.let_go(&s);
        }
        self.report_at = None;
    }

    fn stopped_by_server(&mut self, session: &str) {
        if self.session.as_ref().is_none_or(|s| s.session_id != session) {
            return;
        }
        self.engine.pause();
        self.session = None;
        self.report_at = None;
        self.fail(MusicError::Stopped);
    }
}

impl Drop for MusicSession {
    fn drop(&mut self) {
        self.end_session();
        self.drop_ahead();
    }
}

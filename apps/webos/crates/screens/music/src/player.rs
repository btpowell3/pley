//! The music that plays on while people browse: pley-player's [`MusicSession`] held by the shell
//! as its [`BackgroundSession`], so the rail shows Now Playing while it has a queue and the shell
//! runs it every frame, makes it give way when the app goes to the background or a video or a
//! channel plays, and ends it before a profile switch, a sign-out or another server.
//!
//! The pages reach the music through [`MusicPlayer`], which keeps two things Android's player
//! does that the session alone doesn't: Pause pressed while a track starts opens it paused
//! (`playWhenReady`); and an artist's Play starts as soon as their tracks come, whatever page
//! shows then, while the artist's page is on the stack (`ArtistViewModel.play` in
//! `viewModelScope`).
//!
//! What plays is kept on the device as it plays, and waits, paused where it was, when the app opens
//! after the system ended it ([`bring_back`]); a book then moves to where the profile is in it on
//! the server, having perhaps been heard elsewhere since. The device's own media controls hear of
//! what plays too ([`Device::now_playing`]).

use std::any::Any;
use std::sync::{Arc, Weak};

use pley_base::Key;
use pley_core::http::sentence;
use pley_core::model::{Chapter, Control, ItemKind, ItemList, ItemSummary, ServerEvent, left_at};
use pley_core::store::keys;
use pley_core::{Announced, Api, ApiError, Cover, Device, Place, PlayerEngine, Promise, Store, Tasks};
use pley_player::music::{
    BOOK_BACK_MS, BOOK_FORWARD_MS, MusicKeeper, Repeat, SavedMusic, Step as Way, is_book, nearest_speed, speed_after,
};
use pley_player::remote::{Command, RemoteAction};
use pley_player::{MusicSession, NowPlaying, PlayerEnv};
use pley_shell::{AppCx, BackgroundSession, CastTracks};
use pley_ui::Ui;

use crate::late_engine::LateEngine;
use crate::pages::{self, SEEK_STEP_MS};

/// How often the engine is asked for news while a track opens, and for how long at most. The
/// TV's engine wakes the app itself when it has news; the simulator's doesn't, and a track's start
/// shouldn't wait for the next frame. Mid-track waits aren't polled.
const OPENING_POLL_MS: i64 = 250;
const OPENING_POLL_FOR_MS: i64 = 10_000;
/// A track's end is looked for this long after the clock says it comes.
const END_SLACK_MS: i64 = 20;
/// How often the place in a playing track is kept, at least.
const KEEP_EVERY_MS: i64 = 15_000;
/// Places in a part this close are the same: what the device kept and what it last told the server
/// differ by a report's lag.
const SAME_PLACE_MS: i64 = 2_000;
/// The width of the cover the device's media controls show.
const COVER_PX: u32 = 480;

/// An answer from the server.
type Asked<T> = Promise<Result<T, ApiError>>;

/// How an artist's Play or Shuffle went ([`gather`]), for the page that asked.
#[derive(Clone, Debug, PartialEq)]
pub enum Gathered {
    /// The music started on their tracks.
    Played,
    /// They have no tracks.
    Nothing,
    /// Why the server couldn't give them, in a sentence.
    Failed(String),
    /// Nothing to tell: other music started first, the music ended, or the ask was canceled.
    Dropped,
}

/// An artist's tracks on their way: their albums, then every album's tracks, asked for together
/// (Android's `CachedPlayItem`).
struct Gathering {
    ticket: u64,
    shuffle: bool,
    /// The page that asked: once it goes, so does its Play, as Android's view model's work does.
    owner: Weak<()>,
    api: Api,
    tasks: Tasks,
    step: Step,
}

enum Step {
    Albums(Asked<ItemList>),
    Tracks(Vec<Asked<ItemList>>, Vec<Option<Vec<ItemSummary>>>),
}

impl Gathering {
    /// Moves on with what came: every track, in the albums' order, once all are in; the first
    /// failure; or `None` while answers are still to come.
    fn poll(&mut self) -> Option<Result<Vec<ItemSummary>, ApiError>> {
        if let Step::Albums(task) = &mut self.step {
            let albums: Vec<i64> = match answer(task)? {
                Ok(list) => list.items.iter().filter(|a| a.kind == ItemKind::Album).map(|a| a.id).collect(),
                Err(e) => return Some(Err(e)),
            };
            let tasks: Vec<Asked<ItemList>> = albums
                .into_iter()
                .map(|id| {
                    let api = self.api.clone();
                    self.tasks.spawn(move || api.children(id))
                })
                .collect();
            let got = tasks.iter().map(|_| None).collect();
            self.step = Step::Tracks(tasks, got);
        }
        let Step::Tracks(tasks, got) = &mut self.step else { return None };
        for (task, slot) in tasks.iter_mut().zip(got.iter_mut()) {
            if slot.is_none() {
                match answer(task) {
                    Some(Ok(list)) => *slot = Some(pages::tracks_of(&list.items)),
                    Some(Err(e)) => return Some(Err(e)),
                    None => {}
                }
            }
        }
        if got.iter().any(Option::is_none) {
            return None;
        }
        Some(Ok(got.iter_mut().flat_map(|t| t.take().unwrap_or_default()).collect()))
    }
}

/// A task's answer once it has one; a task that ended without one reads as a failure.
fn answer<T>(task: &mut Asked<T>) -> Option<Result<T, ApiError>> {
    match task.take() {
        Some(a) => Some(a),
        None if task.failed() => Some(Err(ApiError::Unreadable("the request stopped".into()))),
        None => None,
    }
}

/// The app's music player as the shell holds it ([`AppCx::music`]).
pub struct MusicPlayer {
    session: MusicSession,
    /// Pause came while the track was starting: it pauses as soon as it plays. The session would
    /// start the track over (or let it play); Android's player opens it paused.
    hold: bool,
    /// Since when the track opening now has been (the engine is asked for news meanwhile).
    opening_since: Option<i64>,
    gathering: Option<Gathering>,
    gathered: Option<(u64, Gathered)>,
    tickets: u64,
    now_ms: i64,
    /// Keeps what plays on the device; none in a test that doesn't look.
    keeper: Option<MusicKeeper>,
    /// What was kept last ([`MusicPlayer::keeps`]), and when.
    kept: Option<Keeps>,
    kept_ms: i64,
    /// The track moved: its place is kept at once.
    moved: bool,
    /// Where the books' speed is kept.
    speeds: Option<(Store, Tasks)>,
    /// The device, what it was last told plays, and the server its covers come from.
    device: Option<Arc<dyn Device>>,
    announced: Announced,
    api: Option<Api>,
    /// The cover of the track with this id.
    cover: Option<(i64, Option<Cover>)>,
    catching_up: Option<CatchingUp>,
}

/// A book brought back, while the server is asked where the profile is in it.
struct CatchingUp {
    /// The part the server has the profile in.
    place: Asked<Option<ItemSummary>>,
    /// Where it waits: the part's place in the queue, and the place in the part.
    at: (usize, i64),
}

/// What of the music is kept at once when it changes: the queue's version, the track's place in it,
/// what repeats, and whether it plays.
type Keeps = (u64, usize, Repeat, bool);

impl MusicPlayer {
    /// A music player on `engine`, the TV's media pipeline.
    pub fn new(env: PlayerEnv, engine: Box<dyn PlayerEngine>) -> MusicPlayer {
        MusicPlayer {
            session: MusicSession::new(env, engine),
            hold: false,
            opening_since: None,
            gathering: None,
            gathered: None,
            tickets: 0,
            now_ms: 0,
            keeper: None,
            kept: None,
            kept_ms: 0,
            moved: false,
            speeds: None,
            device: None,
            announced: Announced::default(),
            api: None,
            cover: None,
            catching_up: None,
        }
    }

    /// Keeps what plays with `keeper` and the books' speed in `store`.
    pub fn kept(mut self, keeper: Option<MusicKeeper>, store: Store, tasks: Tasks) -> Self {
        if let Some(speed) = store.get::<f32>(keys::BOOK_SPEED) {
            self.session.set_book_speed(nearest_speed(speed));
        }
        self.keeper = keeper;
        self.speeds = Some((store, tasks));
        self
    }

    /// Tells `device` what plays, with covers from `api`'s server.
    pub fn told(mut self, device: Arc<dyn Device>, api: Option<Api>) -> Self {
        (self.device, self.api) = (Some(device), api);
        self
    }

    /// The session underneath.
    pub fn session(&self) -> &MusicSession {
        &self.session
    }

    /// The session underneath, to drive directly (tests), without this player's rules.
    pub fn session_mut(&mut self) -> &mut MusicSession {
        &mut self.session
    }

    /// What plays; none without a queue.
    pub fn now_playing(&self) -> Option<&NowPlaying> {
        self.session.now_playing()
    }

    /// The queue in play order.
    pub fn list(&self) -> &[ItemSummary] {
        self.session.list()
    }

    /// Whether what plays is a book.
    pub fn book(&self) -> bool {
        is_book(self.session.list())
    }

    /// The chapter playing and its place in the part; none in music.
    pub fn chapter(&self) -> Option<(usize, &Chapter)> {
        let at = self.session.now_playing()?.chapter?;
        self.session.chapters().get(at).map(|c| (at, c))
    }

    /// Changes with every change of what shows.
    pub fn version(&self) -> u64 {
        self.session.version()
    }

    /// Where the track is: the place it gave way at, while it waits there.
    pub fn position_ms(&self) -> i64 {
        self.session.position_ms()
    }

    /// The track's length.
    pub fn duration_ms(&self) -> i64 {
        self.session.duration_ms()
    }

    /// Where what is loaded ends.
    pub fn buffered_ms(&self) -> i64 {
        self.session.buffered_ms()
    }

    /// Whether the track playing is marked as playing on the pages: it plays or is about to
    /// (Android's `playingTrack`: playing or loading).
    pub fn marks_playing(&self) -> bool {
        self.session.now_playing().is_some_and(|n| n.playing || (n.loading && n.error.is_none()))
    }

    /// Whether Play/Pause shows Pause: it plays or is about to, as Android's does (a Pause asked
    /// for during the start shows once the track is ready).
    pub fn shows_pause(&self) -> bool {
        self.session.now_playing().is_some_and(pages::shows_pause)
    }

    /// Now Playing's status line, and whether it reports a failure.
    pub fn status(&self) -> (String, bool) {
        self.session.now_playing().map(pages::status).unwrap_or_default()
    }

    /// Whether the track is starting: the engine hasn't played it yet.
    fn starting(&self) -> bool {
        self.session.starting()
    }

    /// The track that is starting opens paused, or plays after all.
    fn hold(&mut self, on: bool) {
        self.hold = on;
        self.session.open_paused(on);
    }

    /// Plays `tracks` from `at` (shuffled with `at` first); an artist's Play still on its way gives
    /// way to it.
    pub fn play(&mut self, tracks: Vec<ItemSummary>, at: usize, shuffle: bool) {
        self.play_from(tracks, at, shuffle, 0);
    }

    /// [`MusicPlayer::play`], `from_ms` into the first track.
    pub fn play_from(&mut self, tracks: Vec<ItemSummary>, at: usize, shuffle: bool, from_ms: i64) {
        self.gathering = None;
        self.catching_up = None;
        self.hold = false;
        self.session.play_from(tracks, at, shuffle, from_ms);
    }

    /// Play/Pause: plays or pauses; during a track's start, the start opens paused (or plays
    /// again); after giving way, plays from where it was.
    pub fn toggle(&mut self) {
        if self.starting() {
            self.hold(!self.hold);
        } else {
            self.session.toggle();
        }
    }

    /// The remote's Play: plays, never pauses.
    pub fn press_play(&mut self) {
        if self.starting() {
            self.hold(false);
        } else {
            self.session.resume();
        }
    }

    /// The remote's Pause: pauses, or opens a starting track paused.
    pub fn press_pause(&mut self) {
        if self.starting() {
            self.hold(true);
        } else {
            self.session.pause();
        }
    }

    /// The next track, playing; or a book's next chapter, playing or paused as it was.
    pub fn next(&mut self) {
        self.went(MusicSession::go_next);
    }

    /// The track before; this one from its start when past 3 s, or the first. Waiting where it
    /// gave way, it goes to the start and keeps waiting, as Android's paused player does. A book
    /// goes by its chapters so.
    pub fn previous(&mut self) {
        self.went(MusicSession::go_previous);
    }

    /// Whether the track is paused, rather than starting, over or failed: a move that needs a new
    /// session opens it paused too.
    fn paused(&self) -> bool {
        self.session.now_playing().is_some_and(|n| !n.playing && !n.loading && n.error.is_none() && !n.ended)
    }

    /// Goes to another track, which plays, or moves within this one.
    fn went(&mut self, go: impl FnOnce(&mut MusicSession) -> Way) {
        let paused = self.paused();
        match go(&mut self.session) {
            Way::Track => self.hold = false,
            Way::Within(_) => {
                self.moved = true;
                self.hold |= paused && self.starting();
            }
            Way::None => {}
        }
    }

    /// A book's back 15 seconds.
    pub fn back(&mut self) {
        self.skip(-BOOK_BACK_MS);
    }

    /// A book's forward 30 seconds.
    pub fn forward(&mut self) {
        self.skip(BOOK_FORWARD_MS);
    }

    /// Moves `step` ms from where the track is, within it.
    fn skip(&mut self, step: i64) {
        self.seek_to(pages::seek_target(self.position_ms(), step, self.duration_ms()));
    }

    /// The speed books play at.
    pub fn book_speed(&self) -> f32 {
        self.session.book_speed()
    }

    /// Books play at the next of the speeds offered, from now on and in the app's next starts.
    pub fn next_speed(&mut self) {
        let speed = speed_after(self.session.book_speed());
        if self.session.set_book_speed(speed)
            && let Some((store, tasks)) = &self.speeds
        {
            let store = store.clone();
            tasks.detach_store(move || {
                if let Err(e) = store.set(keys::BOOK_SPEED, &speed) {
                    log::warn!("the books' speed not saved: {e}");
                }
            });
        }
    }

    /// The track at `position` of the queue, playing.
    pub fn jump_to(&mut self, position: usize) {
        self.hold = false;
        self.session.jump_to(position);
    }

    /// Moves to `ms` of the track; where it gave way, it keeps waiting there.
    pub fn seek_to(&mut self, ms: i64) {
        self.moved = true;
        let paused = self.paused();
        self.session.seek_to(ms.max(0));
        self.hold |= paused && self.starting();
    }

    /// Shuffle on (the track playing first) or off.
    pub fn set_shuffle(&mut self, on: bool) {
        self.session.set_shuffle(on);
    }

    /// What plays again once it ends: the queue, the track or nothing.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.session.set_repeat(repeat);
    }

    /// Makes what was `saved` wait where it was, paused, as after giving way. For a book, `place`
    /// says the part to hear next, where the profile left it, once the server answers.
    fn cue(&mut self, saved: SavedMusic, place: Option<Asked<Option<ItemSummary>>>) {
        let at = (saved.index, saved.position_ms);
        self.session.cue(saved);
        self.kept = self.keeps();
        self.catching_up = place.map(|place| CatchingUp { place, at });
    }

    /// A book brought back goes to where the profile is in it on the server, when that is
    /// elsewhere, unless anything has happened to it since.
    fn catch_up(&mut self) {
        let Some(CatchingUp { place, at }) = &mut self.catching_up else { return };
        let Some(answer) = answer(place) else { return };
        let at = *at;
        self.catching_up = None;
        let waits = self.session.now_playing().is_some_and(|n| (n.index, self.session.position_ms()) == at);
        let Some(part) = answer.ok().flatten().filter(|_| waits && self.session.given_way()) else { return };
        let Some(index) = self.session.list().iter().position(|p| p.id == part.id) else { return };
        let place = left_at(&part);
        if index != at.0 || (place - at.1).abs() >= SAME_PLACE_MS {
            self.moved = true;
            self.session.wait_at(index, place);
        }
    }

    /// Carries out the pause asked for during the track's start once the engine plays it.
    fn keep_wishes(&mut self) {
        if !self.hold {
            return;
        }
        let (due, waits) = self
            .session
            .now_playing()
            .map_or((false, false), |n| (n.playing || n.error.is_some(), n.loading && n.error.is_none()));
        if due {
            // On a track that can't be played, the next one waits too.
            self.session.pause();
        }
        self.hold = waits && !due;
    }

    fn keeps(&self) -> Option<Keeps> {
        let n = self.session.now_playing()?;
        Some((self.session.queue().version(), n.index, n.repeat, self.shows_pause()))
    }

    /// Keeps the queue as it changes and the place in it as it moves, for the app's next start.
    fn keep(&mut self) {
        let keeps = self.keeps();
        let due = keeps.is_some_and(|k| k.3) && self.now_ms >= self.kept_ms + KEEP_EVERY_MS;
        if keeps.is_none() || !(self.moved || due || keeps != self.kept) {
            return;
        }
        let at = self.position_ms();
        if let Some(keeper) = &mut self.keeper {
            keeper.keep(self.session.queue(), at);
        }
        (self.kept, self.kept_ms, self.moved) = (keeps, self.now_ms, false);
    }

    /// Tells the device's media controls what plays and how far it is, when that changed.
    fn tell(&mut self) {
        let Some(device) = &self.device else { return };
        let Some(n) = self.session.now_playing() else { return self.announced.end() };
        let (title, byline) = pages::words(&n.track, self.chapter());
        if self.cover.as_ref().is_none_or(|(id, _)| *id != n.track.id) {
            let cover = self.api.as_ref().zip(pages::cover_of(&n.track));
            let cover = cover.map(|(api, path)| Cover { url: api.image_url(&path, COVER_PX), from: api.fetcher() });
            self.cover = Some((n.track.id, cover));
        }
        let what = pley_core::NowPlaying {
            music: true,
            title,
            // Under a track, whose it is; under a book's part, the book.
            subtitle: n.track.grandparent_title.clone().filter(|_| !self.book()).unwrap_or(byline),
            paused: !self.shows_pause(),
            next: n.has_next,
            // The first track starts again.
            previous: true,
            skips: true,
            cover: self.cover.as_ref().and_then(|(_, cover)| cover.clone()),
        };
        self.announced.play(device, what);
        self.announced.at(Place { at_ms: self.session.position_ms(), of_ms: self.session.duration_ms() });
    }

    fn gather_on(&mut self) {
        let Some(g) = self.gathering.as_mut() else { return };
        if g.owner.strong_count() == 0 {
            self.gathering = None;
            return;
        }
        let Some(answer) = g.poll() else { return };
        let (ticket, shuffle) = (g.ticket, g.shuffle);
        self.gathering = None;
        let outcome = match answer {
            Ok(tracks) if tracks.is_empty() => Gathered::Nothing,
            Ok(tracks) => {
                let at = if shuffle { random_below(tracks.len()) } else { 0 };
                self.play(tracks, at, shuffle);
                self.session.tick(self.now_ms);
                Gathered::Played
            }
            Err(e) if e.cancelled() => return,
            Err(e) => Gathered::Failed(sentence(&e.to_string())),
        };
        self.gathered = Some((ticket, outcome));
    }

    /// When the session next needs to run, in ms of the app's clock: its own timers (reports
    /// and retries), the engine while a track opens, and the end of the track playing.
    fn next_wake(&self, now_ms: i64) -> Option<i64> {
        let own = self.session.next_wake();
        let news = self.session.now_playing().and_then(|n| {
            if n.error.is_some() || n.ended || self.session.given_way() {
                None
            } else if n.playing {
                let duration = self.session.duration_ms();
                let left = (duration - self.session.position_ms()).max(0) as f64 / f64::from(self.session.speed());
                (duration > 0).then(|| now_ms + left.ceil() as i64 + END_SLACK_MS)
            } else {
                self.opening_since
                    .filter(|since| now_ms - since < OPENING_POLL_FOR_MS)
                    .map(|_| now_ms + OPENING_POLL_MS)
            }
        });
        [own, news].into_iter().flatten().min().map(|t| t.max(now_ms + 1))
    }
}

impl BackgroundSession for MusicPlayer {
    fn queued(&self) -> bool {
        self.session.now_playing().is_some()
    }

    fn tick(&mut self, now: f64) -> Option<f64> {
        let now_ms = (now * 1000.0) as i64;
        self.now_ms = now_ms;
        self.session.tick(now_ms);
        self.gather_on();
        self.catch_up();
        self.keep_wishes();
        self.keep();
        // Given way, a video may be what plays: its player says so itself.
        if !self.session.given_way() {
            self.tell();
        }
        self.opening_since = if self.starting() { Some(self.opening_since.unwrap_or(now_ms)) } else { None };
        self.next_wake(now_ms).map(|t| t as f64 / 1000.0)
    }

    /// The app went to the background, or a video or a live channel takes the TV's media
    /// pipeline (the TV app's `yieldToVideo`): the music pauses and lets go of its session and the
    /// pipeline; the queue and the place stay, and Play starts again there.
    fn pause(&mut self) {
        self.announced.end();
        self.session.yield_to_video();
        self.hold = false;
    }

    /// Playing, or about to: counting down to the next track after one that can't be played too.
    fn playing(&self) -> bool {
        self.shows_pause() && !self.hold
    }

    fn play_on(&mut self) {
        self.press_play();
    }

    /// The remote's media keys while music has a queue, whatever page shows but a player's: play,
    /// pause (as Stop does), play/pause, next, previous, ◀◀ and ▶▶ (10 s; in a book as its buttons
    /// go).
    fn media_keys(&mut self, ui: &mut Ui) -> bool {
        if self.now_playing().is_none() {
            return false;
        }
        // No player shows: what waits for Play is what the device's controls play.
        self.tell();
        let mut acted = false;
        if ui.take_key(Key::PlayPause) {
            self.toggle();
            acted = true;
        }
        if ui.take_key(Key::Play) {
            self.press_play();
            acted = true;
        }
        for key in [Key::Pause, Key::Stop] {
            if ui.take_key(key) {
                self.press_pause();
                acted = true;
            }
        }
        if ui.take_key(Key::Next) {
            self.next();
            acted = true;
        }
        if ui.take_key(Key::Previous) {
            self.previous();
            acted = true;
        }
        let (on, back) = if self.book() { (BOOK_FORWARD_MS, BOOK_BACK_MS) } else { (SEEK_STEP_MS, SEEK_STEP_MS) };
        for (key, step) in [(Key::FastForward, on), (Key::Rewind, -back)] {
            if ui.take_key(key) {
                self.skip(step);
                acted = true;
            }
        }
        acted
    }

    fn end(&mut self) {
        self.moved = true;
        self.settle();
        self.gathering = None;
        self.catching_up = None;
        self.hold = false;
        self.session.stop();
        self.announced.end();
    }

    fn stop(&mut self) {
        if let Some(mut keeper) = self.keeper.take() {
            keeper.forget();
        }
        self.end();
    }

    fn settle(&mut self) {
        self.keep();
        if let Some(keeper) = &self.keeper {
            keeper.settle();
        }
    }

    /// A stop, or the user's remote on another device. The remote acts only while a session
    /// plays the track, never on a place held after the music gave way: a track or place it goes
    /// to is the one shown. While the track starts, its Pause opens it paused, as the Pause here
    /// does, and its Play wins over a Pause pressed here.
    fn server_event(&mut self, event: &ServerEvent) {
        let Some(command) = Command::of(event) else {
            self.session.server_event(event);
            return;
        };
        let starting = self.starting();
        self.moved = true;
        match self.session.obey(&command) {
            RemoteAction::Seek(_) | RemoteAction::Next | RemoteAction::Previous => self.hold = false,
            RemoteAction::Play => self.hold = false,
            // A start counts as playing: Play finds it so.
            RemoteAction::Report if command.command == Control::Play => self.hold = false,
            RemoteAction::Pause if starting => self.hold = true,
            _ => {}
        }
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

/// The app's music player, when music has a queue or played since the app started.
pub fn music<'a>(cx: &'a mut AppCx) -> Option<&'a mut MusicPlayer> {
    // Music may start before the server has said who is signed in: it is kept from then on.
    if cx.music::<MusicPlayer>().is_some_and(|m| m.keeper.is_none())
        && let Some(keeper) = keeper(cx)
        && let Some(m) = cx.music::<MusicPlayer>()
    {
        (m.keeper, m.kept) = (Some(keeper), None);
    }
    cx.music::<MusicPlayer>()
}

/// What keeps the music of the profile signed in; none until it is known.
fn keeper(cx: &AppCx) -> Option<MusicKeeper> {
    let state = &cx.state;
    let (server, profile) = state.server().zip(state.profile())?;
    Some(MusicKeeper::new(state.snapshots().clone(), server, profile, cx.tasks().clone()))
}

/// The app's music player, made the first time; none without a server to play from.
fn player<'a>(cx: &'a mut AppCx) -> Option<&'a mut MusicPlayer> {
    if cx.music::<MusicPlayer>().is_none() {
        let engine = cx.device().engine();
        make(cx, engine)?;
    }
    music(cx)
}

/// Makes the app's music player on `engine`, keeping what the profile signed in now plays.
fn make(cx: &mut AppCx, engine: Box<dyn PlayerEngine>) -> Option<()> {
    let env = cx.player_env()?;
    let (store, tasks, device) = (cx.store().clone(), cx.tasks().clone(), cx.device().clone());
    let player = MusicPlayer::new(env, engine).kept(keeper(cx), store, tasks).told(device, cx.api().cloned());
    cx.set_music(Box::new(player));
    Some(())
}

/// Makes what was `saved` of the music or the book that played as the app was last ended wait,
/// paused where it was, in the app's music player: the rail has Now Playing, and Play starts it
/// there. The TV's player isn't made until then.
pub fn bring_back(cx: &mut AppCx, saved: SavedMusic) {
    if cx.music::<MusicPlayer>().is_some() {
        return;
    }
    let book = saved.tracks.first().filter(|_| is_book(&saved.tracks)).and_then(|p| p.parent_id);
    let place = book.map(|id| cx.spawn(move |api| api.on_deck(id)));
    let engine = LateEngine::new(cx.device().clone());
    if make(cx, Box::new(engine)).is_some()
        && let Some(m) = cx.music::<MusicPlayer>()
    {
        m.cue(saved, place);
    }
}

/// The track playing (or paused) and whether the pages mark it as playing.
pub fn current_track(cx: &mut AppCx) -> Option<(i64, bool)> {
    let m = music(cx)?;
    m.now_playing().map(|n| (n.track.id, m.marks_playing()))
}

/// Plays `tracks` from `at` (shuffled with `at` first) on the app's music player; false without a
/// server to play from.
pub fn play(cx: &mut AppCx, tracks: Vec<ItemSummary>, at: usize, shuffle: bool) -> bool {
    cast(cx, CastTracks { tracks, at, shuffle, start_ms: 0 })
}

/// Plays the tracks a remote cast on the app's music player, as an album's Play or Shuffle does,
/// from where the cast says in the first; false without a server to play from. The shell opens
/// Now Playing.
pub fn cast(cx: &mut AppCx, cast: CastTracks) -> bool {
    let CastTracks { tracks, at, shuffle, start_ms } = cast;
    if tracks.is_empty() {
        return false;
    }
    let now_ms = (cx.now * 1000.0) as i64;
    let Some(m) = player(cx) else { return false };
    m.play_from(tracks, at, shuffle, start_ms);
    m.session.tick(now_ms);
    true
}

/// Plays every track of artist `artist`, in their albums' order or shuffled, as soon as they come,
/// whatever page shows then, unless `owner` (held by the page that asked) is gone by then; the
/// ticket to ask [`gathered`] how it went. None without a server.
pub fn gather(cx: &mut AppCx, artist: i64, shuffle: bool, owner: &Arc<()>) -> Option<u64> {
    let api = cx.api()?.clone();
    let tasks = cx.tasks().clone();
    let albums = cx.spawn(move |api| api.children(artist));
    let m = player(cx)?;
    m.tickets += 1;
    let ticket = m.tickets;
    let owner = Arc::downgrade(owner);
    m.gathering = Some(Gathering { ticket, shuffle, owner, api, tasks, step: Step::Albums(albums) });
    Some(ticket)
}

/// How the artist's Play `ticket` went, once it did.
pub fn gathered(cx: &mut AppCx, ticket: u64) -> Option<Gathered> {
    let Some(m) = music(cx) else { return Some(Gathered::Dropped) };
    if m.gathered.as_ref().is_some_and(|(t, _)| *t == ticket) {
        return m.gathered.take().map(|(_, g)| g);
    }
    if m.gathering.as_ref().is_some_and(|g| g.ticket == ticket) { None } else { Some(Gathered::Dropped) }
}

/// A number below `n` for Shuffle's first track (xorshift on the clock: nothing here needs more).
pub fn random_below(n: usize) -> usize {
    let mut x = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0x9e37_79b9, |d| d.as_nanos())
        as u64
        | 1;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    if n == 0 { 0 } else { (x % n as u64) as usize }
}

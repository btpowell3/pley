//! The thread that has the system's player. It opens what the engines load, one at a time, and
//! tells them what became of it.
//!
//! One `MediaPlayer` plays everything, one source after the other: a second start with it takes a
//! tenth of a second where a new player takes half of one, and the last picture stays on screen
//! until the next source's first. Its calls and events come and go on this thread alone, so that
//! none holds up the interface.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pley_base::{CANVAS, Rect, Waker};
use pley_core::media::{AudioTrack, EngineEvent, EngineStats};
use pley_core::model::DynamicRange;
use pley_demux::{Error, SECOND, Ticks, Track, VideoTrack};
use windows::Media::Core::MediaDecoderStatus;
use windows::Media::Playback::{MediaPlaybackItem, MediaPlayerError};
use windows::core::{HRESULT, Result};

use super::beside::{Beside, Step};
use super::clock::Clock;
use super::feed::{Feed, News, Playing};
use super::formats;
use super::output::{Output, range_name};
use super::seat::{Event, Seat};
use super::source::Source;
use crate::display::{Display, Matched, Mode, Range, Wanted};
use crate::stage::Picture;

/// How long the display may take to change modes before the video plays in the one it is in.
const SWITCH_LIMIT: Duration = Duration::from_secs(5);
/// How long a TV shows nothing after a change of modes, as on Android TV.
const SETTLE: Duration = Duration::from_secs(2);
/// How long the display stays as it is after a video, for the next one of a series or of a
/// channel's neighbors.
const LINGER: Duration = Duration::from_secs(4);
/// How often the player is looked at: until its first picture, and after.
const SOON: Duration = Duration::from_millis(15);
const TICK: Duration = Duration::from_millis(100);
/// Waiting shorter than this isn't told: the system gathers now and then without the picture
/// standing.
const NOTICED: Duration = Duration::from_millis(250);
/// How far aside a jump goes that is to where the player is: it finds itself there already, within
/// some 10 ms, and asks for nothing.
const ASIDE: Ticks = SECOND / 20;
const BUFFERED_EVERY: Duration = Duration::from_millis(500);
/// A jump the player hasn't begun by now it won't make: it is on its way into the next song, say.
const JUMP_LIMIT: Duration = Duration::from_millis(1500);
/// What lies between a jump and a change of speed at least: the player starts anew for both, and one
/// that is told of the second on its way there may stand for good.
const APART: Duration = Duration::from_millis(150);
/// How long the player may stand that waits for nothing, and takes nothing, before what plays is
/// opened again, and how often at most in one load. A receiver takes a while until it hears sound of
/// another kind.
const STUCK: Duration = Duration::from_secs(4);
const REOPENINGS: u32 = 2;
/// How long it is let alone when it says that it jumped, and didn't.
const JUMP_AGAIN: Duration = Duration::from_millis(100);

/// The graphics device was removed, hung or reset, or Media Foundation wants another.
const GRAPHICS_LOST: [HRESULT; 5] = [
    HRESULT(0x887A_0005_u32 as i32),
    HRESULT(0x887A_0006_u32 as i32),
    HRESULT(0x887A_0007_u32 as i32),
    HRESULT(0x8004_1000_u32 as i32),
    HRESULT(0x8004_1001_u32 as i32),
];

/// The engine's error codes, as the shared player reads them.
pub mod code {
    pub const NETWORK: i32 = 2;
    pub const DECODE: i32 = 3;
    pub const SOURCE: i32 = 4;
}

/// What an engine and the player's thread share.
pub struct Shared {
    view: Mutex<View>,
    waker: Waker,
}

/// What the engine answers from, without asking anyone.
#[derive(Default)]
pub struct View {
    /// Which load it is of.
    pub serial: u64,
    pub events: Vec<EngineEvent>,
    pub clock: Clock,
    /// What it reads.
    pub feed: Option<Arc<Feed>>,
    /// The last jump asked for.
    pub jump: u64,
    pub stats: EngineStats,
    pub output: Output,
    pub has_video: Option<bool>,
    /// How many sounds the source has.
    pub sounds: Option<usize>,
}

impl Shared {
    pub fn new(waker: Waker) -> Arc<Shared> {
        Arc::new(Shared { view: Mutex::default(), waker })
    }

    pub fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the view of the load `serial`, unless another one took its place.
    fn tell(&self, serial: u64, change: impl FnOnce(&mut View)) {
        let mut view = self.view();
        if view.serial != serial {
            return;
        }
        let events = view.events.len();
        change(&mut view);
        let news = view.events.len() > events;
        drop(view);
        if news {
            self.waker.wake();
        }
    }
}

/// A load on its way to the player.
pub struct Load {
    pub serial: u64,
    pub engine: Arc<Shared>,
    pub feed: Arc<Feed>,
    /// The display is to follow its frame rate.
    pub match_rate: bool,
    pub duration_hint: Option<Ticks>,
    pub autoplay: bool,
    pub rate: f64,
    pub delay: Ticks,
}

/// What an engine asks for, about its load numbered `serial`.
pub enum Ask {
    Load(Box<Load>),
    Play(bool),
    /// To this place, by the jump of this number.
    Jump(Ticks, u64),
    Rate(f64),
    Sound(usize),
    Delay(Ticks),
    Rect(Option<Rect>),
    /// To go on with this stream of the same video, or with none.
    Swap(Option<Box<Load>>),
    /// To go on with this one at the end, or with none.
    Queue(Option<Box<Load>>),
    Unload,
    /// The engine is gone.
    Gone,
}

enum Message {
    Ask(u64, Ask),
    News(u64, News),
    /// The display is set up for this load.
    Matched(u64, Matched),
    /// From the system's player, playing its source of this number.
    Player(u64, Event),
    /// The app shows again, or is hidden.
    Shown(bool),
    /// To be answered once what was asked before is done.
    Idle(Sender<()>),
}

/// What the thread is set up with.
pub struct Setup {
    pub picture: Option<Picture>,
    pub display: Display,
    /// The person turned Dolby Vision off.
    pub without_dolby_vision: Arc<AtomicBool>,
    /// The screen's pixels where the display doesn't say: a computer's window.
    pub screen: (u32, u32),
    /// 1 but in tests: the TV's remote sets how loud it is.
    pub volume: f64,
}

/// The way to the player's thread, which ends with the last of them.
#[derive(Clone)]
pub struct Player {
    asks: Sender<Message>,
}

/// Where a feed tells its news.
pub struct Desk {
    asks: Sender<Message>,
    serial: u64,
}

impl Desk {
    pub fn tell(&self, news: News) {
        let _ = self.asks.send(Message::News(self.serial, news));
    }
}

/// Numbers every load of every engine.
static SERIAL: AtomicU64 = AtomicU64::new(1);

pub fn next_serial() -> u64 {
    SERIAL.fetch_add(1, Ordering::Relaxed)
}

impl Player {
    pub fn start(setup: Setup) -> Player {
        let (asks, inbox) = mpsc::channel();
        let events = asks.clone();
        let started =
            thread::Builder::new().name("pley-player".into()).spawn(move || Room::new(setup, events).run(&inbox));
        if let Err(e) = started {
            log::error!("nothing plays, without a thread: {e}");
        }
        Player { asks }
    }

    pub fn ask(&self, serial: u64, ask: Ask) {
        let _ = self.asks.send(Message::Ask(serial, ask));
    }

    /// The app shows again, or is hidden: the display is given back at once then.
    pub fn shown(&self, visible: bool) {
        let _ = self.asks.send(Message::Shown(visible));
    }

    /// Waits up to `limit` for what was asked so far to be done.
    pub fn wait_idle(&self, limit: Duration) {
        let (done, waits) = mpsc::channel();
        if self.asks.send(Message::Idle(done)).is_ok() && waits.recv_timeout(limit).is_err() {
            log::warn!("the player wasn't done before the system froze the app");
        }
    }

    pub fn desk(&self, serial: u64) -> Desk {
        Desk { asks: self.asks.clone(), serial }
    }
}

/// How far a load is.
enum Stage {
    /// Its feed reads what it holds.
    Reading,
    /// The display changes, for this long at most.
    Matching(Instant),
    /// The system's player has it, and opens it.
    Opening,
    Open,
}

/// A load, from its feed's opening to its end.
struct Session {
    load: Load,
    stage: Stage,
    playing: Playing,
    source: Option<Source>,
    matched: Option<Matched>,
    /// The sound asked for before it was known what the source holds.
    sound: Option<usize>,
    /// The person wants it to play.
    wants: bool,
    /// Not before: the TV shows nothing yet.
    from: Option<Instant>,
    /// Its first picture, or sound, came.
    shown: bool,
    told_playing: Option<bool>,
    /// The jump the player makes now, and the one asked for since.
    jumping: Option<(Ticks, u64)>,
    /// Since when it tries, and how often it said that it jumped and hadn't, until it does.
    jumps_since: Instant,
    missed: u32,
    /// The next is not made before.
    jumps_at: Instant,
    next_jump: Option<(Ticks, u64)>,
    /// Where it was before the last jump, which the player says until it plays from the new place.
    stale: Option<Ticks>,
    /// The player isn't told yet how fast it is to play, and not before then ([`APART`]).
    new_speed: bool,
    speeds_at: Instant,
    /// Since when it stands for want of data, and whether that was told.
    waits: Option<Instant>,
    told_waiting: bool,
    told_buffered: Option<Instant>,
    /// Where it started, by the player.
    began: Option<Ticks>,
    /// Where the player was last and what it had taken, and since when it stands ([`STUCK`]).
    at: (Ticks, u64),
    stuck: Option<Instant>,
    reopenings: u32,
    /// It was opened again after the player lost its graphics.
    reopened: bool,
    /// The player played it to its end. It is opened again to play on: from there the player only
    /// stands, and takes no other source.
    ended: bool,
    /// The load it went on from: what was asked of that one meanwhile is for this one.
    follows: Option<u64>,
}

impl Session {
    fn new(load: Load) -> Session {
        Session {
            wants: load.autoplay,
            load,
            stage: Stage::Reading,
            playing: Playing::default(),
            source: None,
            matched: None,
            sound: None,
            from: None,
            shown: false,
            told_playing: None,
            jumping: None,
            jumps_since: Instant::now(),
            missed: 0,
            jumps_at: Instant::now(),
            next_jump: None,
            stale: None,
            new_speed: false,
            speeds_at: Instant::now(),
            waits: None,
            told_waiting: false,
            told_buffered: None,
            began: None,
            at: (0, 0),
            stuck: None,
            reopenings: 0,
            reopened: false,
            ended: false,
            follows: None,
        }
    }

    /// One that goes on from `last`, playing as that did.
    fn following(load: Load, last: &Session) -> Session {
        let load = Load { rate: last.load.rate, ..load };
        Session {
            wants: last.wants,
            shown: true,
            new_speed: last.new_speed,
            speeds_at: Instant::now() + APART,
            follows: Some(last.load.serial),
            ..Session::new(load)
        }
    }

    /// The engine's view is of this one from here on, and not of `last`.
    fn take_view(&self, last: &Session, position: Ticks) {
        let mut view = self.load.engine.view();
        // Something else was loaded, whose message is on its way: it closes this.
        if view.serial == last.load.serial {
            view.serial = self.load.serial;
            view.feed = Some(self.load.feed.clone());
            view.stats = EngineStats::default();
            view.clock.read(position, self.rate(), Instant::now());
            if self.playing.video.is_none() {
                // A jump that was asked for as the last song ended was in that one.
                view.clock.arrived();
            }
            view.events.push(EngineEvent::Next);
            self.introduce(&mut view);
        }
        drop(view);
        self.load.engine.waker.wake();
    }

    fn tell(&self, change: impl FnOnce(&mut View)) {
        self.load.engine.tell(self.load.serial, change);
    }

    fn event(&self, event: EngineEvent) {
        self.tell(|view| view.events.push(event));
    }

    fn is_open(&self) -> bool {
        matches!(self.stage, Stage::Open)
    }

    /// How fast it plays.
    fn rate(&self) -> f64 {
        self.playing.speed(self.load.rate)
    }

    /// Says when that isn't what was asked for.
    fn tell_speed(&self) {
        if self.rate() != self.load.rate {
            self.tell(|view| view.events.push(EngineEvent::KeepsSpeed));
        }
    }

    /// Puts in `view` what the source holds.
    fn introduce(&self, view: &mut View) {
        let info = self.load.feed.info();
        let duration = info.duration.or(self.load.duration_hint).filter(|_| !self.load.feed.is_live());
        let sounds: Vec<AudioTrack> = info
            .tracks
            .iter()
            .filter_map(|(_, track)| match track {
                Track::Audio(a) => Some(AudioTrack {
                    ordinal: a.ordinal,
                    language: a.language.clone(),
                    codec: Some(formats::audio_name(a.codec).into()),
                    channels: Some(a.channels),
                }),
                Track::Video(_) => None,
            })
            .collect();
        (view.has_video, view.sounds) = (Some(self.playing.video.is_some()), Some(sounds.len()));
        view.clock.ends_at(duration);
        let duration_ms = duration.map(|d| (d / (SECOND / 1000)).max(0) as u64);
        view.events.push(EngineEvent::Loaded { duration_ms });
        view.events.push(EngineEvent::AudioTracks(sounds));
        if let Some((_, v)) = &self.playing.video {
            view.events.push(EngineEvent::VideoInfo {
                width: v.width,
                height: v.height,
                fps: v.fps.map(|(n, d)| n as f32 / d.max(1) as f32),
                dynamic_range: held_range(v),
            });
        }
    }
}

/// The song that is to follow the one that plays.
struct Behind {
    load: Load,
    playing: Playing,
    /// Once the player has it.
    source: Option<Source>,
}

/// The thread's own.
struct Room {
    setup: Setup,
    events: Sender<Message>,
    seat: Option<Seat>,
    /// Another one, free since a stream took over from the last.
    spare: Option<Seat>,
    rect: Option<Rect>,
    session: Option<Session>,
    /// What is to go on from the session.
    beside: Option<Beside>,
    /// What is to follow it.
    behind: Option<Behind>,
    /// How long a player took to start, the last time it was seen to.
    lead: Option<Ticks>,
    /// The player's last source, kept until the next one's first picture: with it goes its own.
    last: Option<Source>,
    /// The TV's mode before a video had it.
    before: Option<Mode>,
    /// Which video has the display, and when it is given back.
    holder: Option<u64>,
    give_back: Option<Instant>,
    /// The app is hidden.
    hidden: bool,
}

impl Room {
    fn new(setup: Setup, events: Sender<Message>) -> Room {
        Room {
            setup,
            events,
            seat: None,
            spare: None,
            rect: None,
            session: None,
            beside: None,
            behind: None,
            lead: None,
            last: None,
            before: None,
            holder: None,
            give_back: None,
            hidden: false,
        }
    }

    fn run(mut self, inbox: &Receiver<Message>) {
        loop {
            let wait = match &self.session {
                Some(_) if self.beside.as_ref().is_some_and(|b| b.seat.is_some()) => SOON,
                Some(s) if s.source.is_some() && (!s.shown || s.new_speed || s.next_jump.is_some()) => SOON,
                Some(_) => TICK,
                None => self.give_back.map_or(Duration::MAX, |at| at.saturating_duration_since(Instant::now())),
            };
            let message = if wait == Duration::MAX {
                inbox.recv().map_err(|_| RecvTimeoutError::Disconnected)
            } else {
                inbox.recv_timeout(wait)
            };
            match message {
                Ok(message) => self.take(message),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return self.close(),
            }
            while let Ok(message) = inbox.try_recv() {
                self.take(message);
            }
            self.tick(Instant::now());
        }
    }

    /// The load `serial`, when it is the one that is on.
    fn session(&mut self, serial: u64) -> Option<&mut Session> {
        self.session.as_mut().filter(|s| s.load.serial == serial)
    }

    fn take(&mut self, message: Message) {
        match message {
            Message::Ask(_, Ask::Load(load)) => self.load(*load),
            Message::Ask(serial, ask) => {
                if let Ask::Rect(rect) = ask {
                    self.rect = rect;
                    self.place();
                } else if self.session(serial).is_some() {
                    self.asked(ask);
                } else if self.session.as_ref().is_some_and(|s| s.follows == Some(serial)) {
                    self.asked_late(ask);
                } else if let Ask::Swap(Some(load)) | Ask::Queue(Some(load)) = ask {
                    // What it was to go on from is gone.
                    load.feed.close();
                } else if matches!(ask, Ask::Gone) && self.session.is_none() {
                    self.free_display();
                }
            }
            Message::News(serial, news) if self.session(serial).is_some() => match news {
                News::Opened => self.opened(),
                News::Elsewhere => {
                    // It may have been sent back meanwhile.
                    if self.session.as_ref().is_some_and(|s| s.load.feed.is_elsewhere()) {
                        self.let_go();
                        self.unqueue();
                        self.renewed();
                    }
                }
                News::Failed(e) => self.unread(&e),
            },
            Message::News(serial, news) if self.beside.as_ref().is_some_and(|b| b.load.serial == serial) => {
                let opened = if news == News::Opened { self.next_opened() } else { Ok(false) };
                if !matches!(opened, Ok(true)) {
                    self.let_go();
                }
            }
            Message::News(serial, news) if self.behind.as_ref().is_some_and(|b| b.load.serial == serial) => {
                let follows = if news == News::Opened { self.behind_opened() } else { Ok(false) };
                if !matches!(follows, Ok(true)) {
                    log::debug!("the next song waits for this one's end: {news:?}");
                    self.take_back();
                }
            }
            Message::Matched(serial, matched) if self.session(serial).is_some() => self.matched(matched),
            Message::Player(source, event) if self.seat.as_ref().is_some_and(|s| s.has(source)) => self.happened(event),
            Message::Player(source, event)
                if self.beside.as_ref().and_then(|b| b.seat.as_ref()).is_some_and(|s| s.has(source)) =>
            {
                self.next_happened(&event);
            }
            Message::Shown(visible) => {
                self.hidden = !visible;
                if self.hidden && self.give_back.is_some() {
                    self.free_display();
                }
            }
            Message::Idle(done) => {
                let _ = done.send(());
            }
            Message::News(..) | Message::Matched(..) | Message::Player(..) => {}
        }
    }

    fn load(&mut self, load: Load) {
        self.leave();
        self.give_back = None;
        self.session = Some(Session::new(load));
    }

    /// Stops what plays, its last picture staying on screen.
    fn leave(&mut self) {
        self.let_go();
        self.unqueue();
        let Some(session) = self.session.take() else { return };
        session.load.feed.close();
        if session.source.is_some() {
            if let Some(seat) = &self.seat {
                seat.leave();
            }
            self.last = session.source;
        }
    }

    /// Closes what plays, and shows nothing.
    fn unload(&mut self) {
        self.leave();
        if self.last.take().is_some()
            && let Some(seat) = &mut self.seat
        {
            seat.clear();
        }
        if let Some(spare) = self.spare.take() {
            spare.close();
        }
        if let Some(picture) = &self.setup.picture {
            let _ = picture.show(false);
        }
        self.give_back = self.holder.map(|_| Instant::now() + LINGER);
        if self.hidden {
            self.free_display();
        }
    }

    fn free_display(&mut self) {
        self.give_back = None;
        if let Some(holder) = self.holder.take() {
            self.setup.display.release(holder);
        }
    }

    fn close(mut self) {
        self.unload();
        self.free_display();
        if let Some(seat) = self.seat.take() {
            seat.close();
        }
    }

    fn asked(&mut self, ask: Ask) {
        if let Ask::Queue(next) = ask {
            return self.queue(next.map(|load| *load));
        }
        if !matches!(ask, Ask::Rect(_)) {
            // What comes next is made for playing on as it was.
            self.let_go();
        }
        let Some(session) = &mut self.session else { return };
        let system = self.seat.as_ref().filter(|_| session.is_open());
        let done = match ask {
            Ask::Play(on) => {
                session.wants = on;
                if on && session.ended {
                    session.tell(|view| view.clock.go(0));
                    self.open_again();
                    return;
                }
                match system {
                    Some(seat) if !on => seat.player.Pause(),
                    Some(seat) if session.from.is_none() => seat.player.Play(),
                    _ => Ok(()),
                }
            }
            Ask::Jump(to, number) => {
                // The player may have come to its start since this was asked for, and the clock
                // left the jump for that.
                session.tell(|view| {
                    if view.jump == number && view.clock.said().is_some() {
                        view.clock.go(to);
                    }
                });
                return self.jump(to, number);
            }
            Ask::Rate(rate) => {
                session.load.rate = rate;
                session.new_speed = true;
                return session.tell_speed();
            }
            Ask::Sound(ordinal) => return self.listen(ordinal),
            Ask::Delay(delay) => {
                session.load.delay = delay;
                if let Some(source) = &session.source {
                    source.delay(delay);
                    if session.playing.video.is_some() {
                        // What was given already plays as it was: it is given again.
                        return self.again();
                    }
                }
                Ok(())
            }
            Ask::Swap(next) => {
                if let Some(next) = next {
                    self.stand_by(*next);
                }
                return;
            }
            Ask::Unload => return self.unload(),
            Ask::Gone => {
                self.unload();
                return self.free_display();
            }
            Ask::Load(_) | Ask::Rect(_) | Ask::Queue(_) => Ok(()),
        };
        if let Err(e) = done {
            log::warn!("the player refused: {e}");
        }
    }

    /// Asked of what played as this went on from it.
    fn asked_late(&mut self, ask: Ask) {
        let video = self.session.as_ref().is_some_and(|s| s.playing.video.is_some());
        match ask {
            // Another stream of the same video is at the same place; another song isn't.
            Ask::Jump(..) if !video => {}
            Ask::Swap(next) | Ask::Queue(next) => {
                if let Some(load) = next {
                    load.feed.close();
                }
            }
            Ask::Sound(_) => {}
            ask => self.asked(ask),
        }
    }

    /// Opens `load` to go on from what plays, once that gets there.
    fn stand_by(&mut self, load: Load) {
        let plays = |s: &&mut Session| s.is_open() && s.shown && s.wants && s.playing.video.is_some();
        let Some(session) = self.session.as_mut().filter(plays) else { return load.feed.close() };
        session.load.feed.only_to(Some(load.feed.start() + SECOND));
        self.beside = Some(Beside::new(load, self.lead));
    }

    /// Takes back what was to go on.
    fn let_go(&mut self) {
        let Some(beside) = self.beside.take() else { return };
        beside.load.feed.close();
        if let Some(mut seat) = beside.seat {
            seat.clear();
            self.spare = Some(seat);
        }
        if let Some(session) = &self.session {
            session.load.feed.only_to(None);
        }
    }

    /// The next stream's feed knows what it holds. False when it can't go on from what plays.
    fn next_opened(&mut self) -> Result<bool> {
        let shown = self.session.as_ref().and_then(|s| s.matched).unwrap_or_default().range;
        let seat = match self.spare.take() {
            Some(seat) => seat,
            None => self.new_seat()?,
        };
        let Some(beside) = &mut self.beside else { return Ok(false) };
        let feed = &beside.load.feed;
        beside.playing = feed.playing();
        let (Some((_, video)), dolby_vision) = (&beside.playing.video, shown == Range::DolbyVision) else {
            return Ok(false);
        };
        // A receiver takes one sound at a time, and nothing can be mixed into it.
        if beside.playing.passes_sound() || self.session.as_ref().is_some_and(|s| s.playing.passes_sound()) {
            return Ok(false);
        }
        // The display stays as it is: a change of modes is black. SDR shows right in all of them.
        if !shows(shown, range_of(video, &self.setup)) || !dolby_vision && video.dovi.is_some_and(|d| d.profile == 5) {
            return Ok(false);
        }
        let source = Source::new(feed.clone(), dolby_vision, beside.load.delay)?;
        let seat = beside.seat.insert(seat);
        seat.player.SetVolume(0.0)?;
        seat.open(source.item())?;
        beside.source = Some(source);
        if let Some(picture) = &self.setup.picture {
            seat.surface(picture.compositor())?;
            seat.fit(pixels(video, &self.setup));
        }
        Ok(true)
    }

    fn next_happened(&mut self, event: &Event) {
        let Some(beside) = &mut self.beside else { return };
        let (Some(seat), Some(source)) = (&beside.seat, &beside.source) else { return };
        match event {
            Event::Opened if undecoded(&beside.playing, source).is_none() => {
                let rated = seat.playing.SetPlaybackRate(beside.load.rate);
                if let (Ok(()), Some((at, _))) = (rated, seat.place()) {
                    return beside.chase.stands(at.max(beside.load.feed.started().unwrap_or(at)));
                }
            }
            Event::Jumped => {
                if let Some(at) = beside.load.feed.started() {
                    return beside.chase.stands(at);
                }
            }
            _ => {}
        }
        self.let_go();
    }

    /// Brings the next stream to where the first one is, and goes on with it.
    fn chase(&mut self) {
        let (Some(beside), Some(first)) = (&mut self.beside, self.seat.as_ref().and_then(Seat::place)) else { return };
        let Some(seat) = &beside.seat else { return };
        let next = seat.place().filter(|(_, runs)| *runs).map(|(at, _)| at);
        match beside.chase.step(first.0, next, beside.load.rate) {
            Step::Wait => {}
            Step::Play => {
                if let Err(e) = seat.player.Play() {
                    log::warn!("the next stream doesn't start: {e}");
                    self.let_go();
                }
            }
            Step::Jump(to) => {
                let _ = seat.player.Pause();
                beside.load.feed.hold();
                beside.load.feed.go(to);
                seat.jump(to);
            }
            Step::TakeOver => self.take_over(),
            Step::LetGo => self.let_go(),
        }
    }

    /// The sound and the screen go from what plays to what plays beside it.
    fn take_over(&mut self) {
        let Some(mut beside) = self.beside.take() else { return };
        self.lead = Some(beside.chase.lead());
        let (Some(last), Some(seat), Some(mut before)) = (self.session.take(), beside.seat.take(), self.seat.take())
        else {
            return;
        };
        let _ = seat.player.SetVolume(self.setup.volume);
        let _ = before.player.SetVolume(0.0);
        let position = seat.place().map_or(0, |(at, _)| at);
        self.seat = Some(seat);
        let session = Session {
            stage: Stage::Open,
            playing: beside.playing,
            source: beside.source,
            matched: last.matched,
            ..Session::following(beside.load, &last)
        };
        session.take_view(&last, position);
        last.load.feed.close();
        self.session = Some(session);
        if let Err(e) = self.show() {
            log::warn!("the next stream isn't shown: {e}");
        }
        self.describe();
        before.clear();
        self.spare = Some(before);
    }

    /// Has `next` follow the song that plays, or nothing.
    fn queue(&mut self, next: Option<Load>) {
        self.take_back();
        self.behind = next.map(|load| Behind { load, playing: Playing::default(), source: None });
    }

    /// Takes back what was to follow, of a song that plays on.
    fn take_back(&mut self) {
        let leaves = self.leaves();
        self.unqueue();
        if leaves {
            self.open_again();
        }
    }

    /// Whether the player is on its way into the song that is to follow, having all of this one: it
    /// goes there even when that is taken from its row, or it is asked to jump.
    fn leaves(&self) -> bool {
        self.behind.as_ref().is_some_and(|b| b.source.is_some())
            && self.session.as_ref().is_some_and(|s| s.is_open() && s.load.feed.gave_all())
    }

    /// The song to follow knows what it holds. False when the player can't go on into it, or not
    /// from what plays.
    fn behind_opened(&mut self) -> Result<bool> {
        let (Some(behind), Some(session), Some(seat)) = (&mut self.behind, &self.session, &self.seat) else {
            return Ok(false);
        };
        let song = |playing: &Playing| match (&playing.video, &playing.audio) {
            (None, Some((_, a))) => formats::joins(a.codec),
            _ => false,
        };
        behind.playing = behind.load.feed.playing();
        if !session.is_open() || !song(&session.playing) || !song(&behind.playing) {
            return Ok(false);
        }
        let source = Source::new(behind.load.feed.clone(), false, behind.load.delay)?;
        let follows = seat.follow(source.item())?;
        behind.source = Some(source);
        Ok(follows)
    }

    /// Takes back what was to follow.
    fn unqueue(&mut self) {
        let Some(behind) = self.behind.take() else { return };
        if let (Some(source), Some(seat)) = (&behind.source, &self.seat) {
            seat.end_row(source.item());
        }
        behind.load.feed.close();
    }

    /// The player went on into the song that was to follow.
    fn went_on(&mut self) {
        let at = |b: &&mut Behind| {
            let item = b.source.as_ref().map(Source::item);
            item.is_some_and(|item| self.seat.as_ref().is_some_and(|seat| seat.is_at(item)))
        };
        if self.behind.as_mut().filter(at).is_none() {
            return;
        }
        let (Some(behind), Some(last)) = (self.behind.take(), self.session.take()) else { return };
        // It has only begun: anything else is still the last song's place.
        let position = self.seat.as_ref().and_then(Seat::place).map_or(0, |(at, _)| at);
        let position = if position < SECOND { position } else { 0 };
        let session = Session {
            stage: Stage::Open,
            playing: behind.playing,
            source: behind.source,
            matched: last.matched,
            ..Session::following(behind.load, &last)
        };
        session.take_view(&last, position);
        last.load.feed.close();
        self.session = Some(session);
        self.describe();
        if self.undecoded().is_some() {
            self.fail(code::DECODE, "audio: this device has no decoder for it");
        }
    }

    /// Jumps to where it is.
    fn again(&mut self) {
        let Some(session) = &self.session else { return };
        let (at, number) = {
            let view = session.load.engine.view();
            (view.clock.now(Instant::now()), view.jump)
        };
        if session.jumping.is_none() && session.is_open() {
            self.jump(at, number);
        }
    }

    fn jump(&mut self, to: Ticks, number: u64) {
        if self.leaves() {
            return self.take_back();
        }
        if self.session.as_ref().is_some_and(|s| s.ended) {
            self.open_again();
            return;
        }
        let Some(session) = &mut self.session else { return };
        if !session.load.feed.can_jump() {
            return;
        }
        let to = session.load.feed.within(to);
        let Some(seat) = self.seat.as_ref().filter(|_| session.is_open()) else {
            // The player isn't there yet: what it starts with is read from there.
            if matches!(session.stage, Stage::Opening) {
                session.next_jump = Some((to, number));
            }
            return session.load.feed.go(to);
        };
        if session.missed == 0 && session.jumping.is_none() && session.jumps_at > Instant::now() {
            session.next_jump = Some((to, number));
            return;
        }
        let video = session.playing.video.is_some();
        if session.jumping.is_some() || session.load.feed.started().is_none() || video && !session.load.feed.gave() {
            // The player ends one jump before it makes another, and makes none before its first
            // picture. It needs samples for both: it gets those of the new place. One that hasn't
            // started, as a song opened paused, starts there.
            session.next_jump = Some((to, number));
            return session.load.feed.go(to);
        }
        session.load.feed.hold();
        session.load.feed.go(to);
        (session.jumping, session.next_jump) = (Some((to, number)), None);
        if session.missed == 0 {
            session.jumps_since = Instant::now();
        }
        seat.jump(to);
    }

    /// Plays the file's sound number `ordinal`.
    fn listen(&mut self, ordinal: usize) {
        let Some(session) = &mut self.session else { return };
        if matches!(session.stage, Stage::Reading) {
            session.sound = Some(ordinal);
            return;
        }
        if session.playing.audio.as_ref().is_some_and(|(_, a)| a.ordinal == ordinal) {
            return;
        }
        let at = session.load.engine.view().clock.now(Instant::now());
        let at = session.next_jump.or(session.jumping).map_or(at, |(to, _)| to);
        if session.source.is_some() {
            session.load.feed.hold();
        }
        if !session.load.feed.select(ordinal, at) {
            return;
        }
        let rate = session.rate();
        session.playing = session.load.feed.playing();
        session.tell_speed();
        let Some(source) = &session.source else { return };
        source.listen(session.playing.audio.as_ref().map(|(id, _)| *id));
        let Some(place) = source.sound(ordinal) else { return };
        let chosen = source.item().AudioTracks().and_then(|tracks| tracks.SetSelectedIndex(place as i32));
        if session.rate() != rate {
            (session.new_speed, session.speeds_at) = (true, Instant::now() + APART);
        }
        if let Err(e) = chosen {
            log::warn!("the sound isn't switched: {e}");
        }
        self.describe();
    }

    /// The feed knows what the source holds.
    fn opened(&mut self) {
        let Some(session) = &mut self.session else { return };
        if let Some(sound) = session.sound.take()
            && session.load.feed.playing().audio.is_some_and(|(_, a)| a.ordinal != sound)
        {
            session.load.feed.select(sound, session.load.feed.start());
        }
        session.playing = session.load.feed.playing();
        self.introduce();
        let Some(session) = &mut self.session else { return };
        let Some((_, video)) = &session.playing.video else {
            // Sound has no use for the display, which may have been a video's until now.
            self.free_display();
            return self.matched(Matched::default());
        };
        let range = range_of(video, &self.setup);
        let wanted = Wanted {
            fps: video.fps.filter(|_| session.load.match_rate).map(|(n, d)| f64::from(n) / f64::from(d.max(1))),
            range,
        };
        if self.holder.is_none() {
            self.before = self.setup.display.modes().now;
        }
        session.stage = Stage::Matching(Instant::now() + SWITCH_LIMIT);
        let (events, serial) = (self.events.clone(), session.load.serial);
        // Its own from here on, for it to be given back even when the video is left before it is
        // set up.
        self.holder = Some(self.setup.display.match_to(&wanted, video.hdr10.as_ref(), move |matched| {
            let _ = events.send(Message::Matched(serial, matched));
        }));
    }

    /// Tells the engine what the source holds.
    fn introduce(&mut self) {
        let Some(session) = &self.session else { return };
        let start = session.load.feed.start();
        session.tell(|view| {
            session.introduce(view);
            // A file starts at the picture before the place asked for, unless a jump is on.
            if view.jump == 0 {
                view.clock.go(start);
            }
        });
        session.tell_speed();
        self.describe();
    }

    /// What Playback details shows of what plays.
    fn describe(&self) {
        let Some(session) = &self.session else { return };
        let (video, audio) = (session.playing.video.as_ref(), session.playing.audio.as_ref());
        let shown = session.matched.map(|m| m.range);
        let output = Output {
            before: self.before,
            ranges: video.and_then(|(_, v)| Some((held_range(v), shown?))),
            sound: audio.map(|(_, a)| a.codec),
        };
        session.tell(|view| {
            view.output = output;
            let stats = &mut view.stats;
            stats.player = "Media Foundation".into();
            stats.width = video.map(|(_, v)| v.width);
            stats.height = video.map(|(_, v)| v.height);
            stats.video_codec = video.map(|(_, v)| formats::video_name(v.codec).into());
            stats.fps = video.and_then(|(_, v)| v.fps).map(|(n, d)| n as f32 / d.max(1) as f32);
            stats.dynamic_range = video.and(shown).map(|range| range_name(range).into());
            stats.audio_codec = audio.map(|(_, a)| formats::audio_name(a.codec).into());
            stats.audio_channels = audio.map(|(_, a)| a.channels);
        });
    }

    /// The display is as the video needs it, or as near as it gets.
    fn matched(&mut self, matched: Matched) {
        let Some(session) = &mut self.session else { return };
        if session.source.is_some() {
            return;
        }
        session.from = matched.switched.then(|| Instant::now() + SETTLE);
        session.matched = Some(matched);
        self.describe();
        if let Err(e) = self.open() {
            self.fail(code::SOURCE, &format!("the source isn't taken: {e}"));
        }
    }

    /// Hands the system's player its source.
    fn open(&mut self) -> Result<()> {
        let seat = match self.seat.take() {
            Some(seat) => seat,
            None => self.new_seat()?,
        };
        let seat = self.seat.insert(seat);
        let Some(session) = &mut self.session else { return Ok(()) };
        let shown = session.matched.unwrap_or_default().range;
        if let Some((_, video)) = &session.playing.video {
            let dolby_vision = shown == Range::DolbyVision;
            if !dolby_vision && video.dovi.is_some_and(|d| d.profile == 5) {
                // Its colors mean nothing to a decoder that isn't told: green and purple.
                self.fail(code::DECODE, "video: Dolby Vision profile 5 needs a display in Dolby Vision");
                return Ok(());
            }
        }
        let source = Source::new(session.load.feed.clone(), shown == Range::DolbyVision, session.load.delay)?;
        let pictures = session.playing.video.is_some();
        if pictures || session.load.feed.is_live() { seat.open(source.item()) } else { seat.open_row(source.item()) }?;
        session.source = Some(source);
        session.stage = Stage::Opening;
        if pictures {
            self.show()?;
        }
        Ok(())
    }

    fn new_seat(&self) -> Result<Seat> {
        let events = self.events.clone();
        Seat::new(self.setup.volume, move |source, event| {
            let _ = events.send(Message::Player(source, event));
        })
    }

    /// Shows the player's picture on its layer.
    fn show(&mut self) -> Result<()> {
        let (Some(picture), Some(seat)) = (&self.setup.picture, &mut self.seat) else { return Ok(()) };
        picture.draw(&seat.surface(picture.compositor())?)?;
        picture.show(true)?;
        self.place();
        Ok(())
    }

    /// Puts the picture where it goes, whole and in its own proportions.
    fn place(&mut self) {
        let Some(picture) = &self.setup.picture else { return };
        let video = self.session.as_ref().and_then(|s| s.playing.video.as_ref());
        let (Some((_, video)), Some(seat)) = (video, &mut self.seat) else { return };
        let into = self.rect.unwrap_or(Rect { x: 0.0, y: 0.0, w: CANVAS.w, h: CANVAS.h });
        if let Err(e) = picture.place(fitted(video, into)) {
            log::warn!("the picture isn't placed: {e}");
        }
        seat.fit(pixels(video, &self.setup));
    }

    fn happened(&mut self, event: Event) {
        match event {
            Event::Opened => self.ready(),
            Event::Failed(_, code, _) if self.reopens(code) => {}
            Event::Failed(error, _, why) => self.refused(error, &why),
            Event::Ended => self.ended(),
            Event::Jumped => self.jumped(),
            Event::WentOn => self.went_on(),
            Event::SongFailed(item, error, code) => {
                let of = |source: Option<&Source>| source.is_some_and(|s| *s.item() == item);
                if of(self.session.as_ref().and_then(|s| s.source.as_ref())) {
                    self.refused(error, &format!("the song isn't played ({code:?})"));
                } else if of(self.behind.as_ref().and_then(|b| b.source.as_ref())) {
                    self.take_back();
                }
            }
        }
    }

    /// The system's player gives up on what is on.
    fn refused(&mut self, error: MediaPlayerError, why: &str) {
        let audio = if self.undecoded() == Some("audio") { "audio: " } else { "" };
        let code = match error {
            MediaPlayerError::NetworkError => code::NETWORK,
            MediaPlayerError::SourceNotSupported => code::SOURCE,
            _ => code::DECODE,
        };
        self.fail(code, &format!("{audio}{why}"));
    }

    /// Which stream of what plays the system has no decoder for.
    fn undecoded(&self) -> Option<&'static str> {
        let session = self.session.as_ref()?;
        undecoded(&session.playing, session.source.as_ref()?)
    }

    /// Goes on in a new player where the last one was, once, when it lost the graphics it draws
    /// with: the console takes them away now and then.
    fn reopens(&mut self, code: HRESULT) -> bool {
        let Some(session) = &mut self.session else { return false };
        if !GRAPHICS_LOST.contains(&code) || std::mem::replace(&mut session.reopened, true) {
            return false;
        }
        log::warn!("the player lost its graphics ({code:?}): the video opens again");
        self.let_go();
        for seat in [self.seat.take(), self.spare.take()].into_iter().flatten() {
            seat.close();
        }
        self.open_again()
    }

    /// Hands the player what plays once more, to go on where it is.
    fn open_again(&mut self) -> bool {
        self.let_go();
        let Some(session) = &mut self.session else { return false };
        let mut place = None;
        session.tell(|view| {
            // Where it is, or where a jump goes: that is shown until the player is there again.
            let at = view.clock.now(Instant::now());
            view.clock.go(at);
            place = Some((at, view.jump));
        });
        let Some((at, _)) = place else { return false };
        (session.source, session.jumping, session.next_jump, session.began) = (None, None, place, None);
        (session.missed, session.ended) = (0, false);
        session.load.feed.hold();
        session.load.feed.renewed();
        session.load.feed.go(at);
        self.open().is_ok()
    }

    /// The system's player opened the source: it can be told how to play it.
    fn ready(&mut self) {
        if let Some(stream) = self.undecoded() {
            return self.fail(code::DECODE, &format!("{stream}: this device has no decoder for it"));
        }
        let (Some(session), Some(seat)) = (&mut self.session, &self.seat) else { return };
        session.stage = Stage::Open;
        session.new_speed = false;
        let mut told = Ok(());
        if (session.rate() - 1.0).abs() > f64::EPSILON {
            told = seat.playing.SetPlaybackRate(session.rate());
        }
        if session.wants && session.from.is_none() {
            told = told.and(seat.player.Play());
        }
        if let Err(e) = told {
            log::warn!("the player refused: {e}");
        }
    }

    /// The player is where a jump went.
    fn jumped(&mut self) {
        let Some(session) = &mut self.session else { return };
        let done = session.jumping.take();
        if session.load.feed.is_awaited()
            && let Some((to, number)) = session.next_jump.take().or(done)
        {
            // It didn't move, and what comes next is to be of the new place.
            session.missed += 1;
            if session.missed > 1 {
                // It has something else to finish, which it may need samples for.
                session.next_jump = Some((to, number));
                session.jumps_at = Instant::now() + JUMP_AGAIN;
                session.load.feed.go(to);
                return session.load.feed.go_on();
            }
            let here = self.seat.as_ref().and_then(Seat::place).map_or(to, |(at, _)| at);
            let aside = if here > ASIDE { here - ASIDE } else { here + ASIDE };
            return self.jump(if (to - here).abs() < ASIDE { aside } else { to }, number);
        }
        if done.is_some() {
            session.missed = 0;
        }
        session.speeds_at = Instant::now() + APART;
        if let Some((to, number)) = session.next_jump.take() {
            if session.load.feed.started() == Some(to) {
                // It was sent there on its way.
                session.missed = 0;
                return self.arrived(to, number);
            }
            return self.jump(to, number);
        }
        if let Some((to, number)) = done {
            self.arrived(to, number);
        }
    }

    /// The jump `number` to `to` is made.
    fn arrived(&mut self, to: Ticks, number: u64) {
        let (Some(session), Some((position, _))) = (&mut self.session, self.seat.as_ref().and_then(Seat::place)) else {
            return;
        };
        let is_there = session.load.feed.started() == Some(to);
        session.stale = (is_there && position != to).then_some(position);
        let position = if is_there { to } else { position };
        session.tell(|view| {
            if view.jump == number {
                view.clock.read(position, 0.0, Instant::now());
                view.clock.arrived();
            }
        });
    }

    /// The source goes on in another format, which needs one of the system's of its own. False when
    /// it doesn't.
    fn renewed(&mut self) -> bool {
        let Some(session) = &mut self.session else { return false };
        if !session.load.feed.renew() {
            return false;
        }
        // Until that plays, it is where that starts, as after a jump.
        let start = session.load.feed.start();
        let mut place = None;
        session.tell(|view| {
            // A jump asked for just now is on its way here: that is where it goes.
            if view.clock.said().is_some() {
                view.clock.go(start);
            }
            place = Some((start, view.jump));
        });
        session.playing = session.load.feed.playing();
        let opens = session.source.take().is_some();
        (session.jumping, session.next_jump, session.began, session.missed) = (None, place, None, 0);
        self.introduce();
        // While the display changes, it isn't there yet.
        if opens && let Err(e) = self.open() {
            self.fail(code::SOURCE, &format!("the source isn't taken: {e}"));
        }
        true
    }

    /// The player says that it played to the end.
    fn ended(&mut self) {
        let Some(session) = &self.session else { return };
        if session.load.feed.started().is_none() {
            // That was the source before this one.
            return;
        }
        if session.jumping.is_some() && session.load.feed.is_awaited() {
            // It was sent elsewhere just before it said so. From its end it only stands there.
            self.open_again();
            return;
        }
        self.let_go();
        self.unqueue();
        if self.renewed() {
            return;
        }
        let Some(session) = &mut self.session else { return };
        session.told_playing = Some(false);
        (session.wants, session.ended) = (false, true);
        session.event(EngineEvent::Ended);
    }

    /// The feed gives no more.
    fn unread(&mut self, e: &Error) {
        match e {
            Error::Network(why) => self.fail(code::NETWORK, why),
            Error::Status(status) => self.fail(i32::from(*status), &e.to_string()),
            Error::Format(_) | Error::Unsupported(_) => self.fail(code::SOURCE, &format!("container: {e}")),
            Error::Canceled => {}
        }
    }

    fn fail(&mut self, code: i32, message: &str) {
        let Some(session) = &self.session else { return };
        log::warn!("playback failed ({code}): {message}");
        let error = EngineEvent::Error { code, message: message.to_owned(), before_first_picture: !session.shown };
        session.event(error);
        self.unload();
    }

    fn tick(&mut self, now: Instant) {
        self.chase();
        // Before its place is read, which is of the next song already.
        self.went_on();
        if self.give_back.is_some_and(|at| at <= now) && self.session.is_none() {
            self.free_display();
        }
        let Some(session) = &mut self.session else { return };
        if matches!(session.stage, Stage::Matching(until) if until <= now) {
            log::warn!("the display doesn't say it changed");
            return self.matched(Matched { switched: true, ..Matched::default() });
        }
        let Some(seat) = self.seat.as_ref().filter(|_| session.is_open()) else { return };
        if session.from.is_some_and(|at| at <= now) {
            session.from = None;
            if session.wants
                && let Err(e) = seat.player.Play()
            {
                log::warn!("the player refused: {e}");
            }
        }
        session.load.feed.let_on(now);
        let tries = session.jumping.is_some() && session.load.feed.is_awaited() || session.missed > 1;
        if tries && now - session.jumps_since > JUMP_LIMIT {
            log::warn!("the player doesn't jump: it opens again");
            self.open_again();
            return;
        }
        let Some((position, runs)) = seat.place() else { return };
        let settled = session.shown && session.jumping.or(session.next_jump).is_none();
        if session.new_speed && settled && session.speeds_at <= now {
            (session.new_speed, session.jumps_at) = (false, now + APART);
            if let Err(e) = seat.playing.SetPlaybackRate(session.rate()) {
                log::warn!("the player refused: {e}");
            }
        }
        let at = (position, session.load.feed.taken());
        let moved = std::mem::replace(&mut session.at, at) != at;
        let plays = session.wants && session.from.is_none() && !seat.is_paused();
        let stands = plays && !moved && !session.load.feed.is_asked();
        session.stuck = session.stuck.filter(|_| stands).or(stands.then_some(now));
        if session.stuck.is_some_and(|since| now - since > STUCK) {
            session.stuck = None;
            session.reopenings += 1;
            if session.reopenings > REOPENINGS {
                return self.fail(code::DECODE, "the player stands still");
            }
            log::warn!("the player stands still: it opens again");
            self.open_again();
            return;
        }
        let began = *session.began.get_or_insert(position);
        if session.jumping.is_none() && session.next_jump.is_some() && session.jumps_at <= now {
            // Asked for before the player could.
            let moves = if session.wants && session.from.is_none() { runs && position > began } else { !runs };
            let can = session.playing.video.is_none() || session.load.feed.gave() && moves;
            if can && session.load.feed.started().is_some() {
                return self.jumped();
            }
        }
        // A picture is there once the clock runs, or once the player stands ready with it. A song has
        // none to be ready with: the player asks for nothing of it until it is to play.
        let ready = session.playing.video.is_none() || session.load.feed.gave();
        let first = !session.shown && (runs && position > began || !session.wants && !runs && ready);
        session.shown |= first;
        if first {
            session.speeds_at = now + APART;
            self.last = None;
        }
        let jumping = session.jumping.or(session.next_jump).is_some() || session.load.feed.is_elsewhere();
        let ahead = if jumping { 0 } else { session.load.feed.at(position) };
        // Standing without being told to: the network, or a decoder that isn't fast enough.
        let stands = session.shown && session.wants && !runs && session.from.is_none() && !jumping;
        session.waits = session.waits.filter(|_| stands).or(stands.then_some(now));
        let waiting = session.waits.is_some_and(|since| now - since >= NOTICED);
        let wait_changed = std::mem::replace(&mut session.told_waiting, waiting) != waiting;
        let plays = session.wants && session.shown;
        let play_changed = session.shown && session.told_playing.replace(plays) != Some(plays);
        let buffered = session.told_buffered.is_none_or(|at| now - at >= BUFFERED_EVERY);
        if buffered {
            session.told_buffered = Some(now);
        }
        let counts = session.load.feed.counts();
        session.stale = session.stale.filter(|at| *at == position);
        let place = match session.load.feed.started() {
            Some(started) if session.stale.is_some() => started,
            _ => session.load.feed.place(position),
        };
        let rate = if runs && place == position { session.rate() } else { 0.0 };
        let has_video = session.playing.video.is_some();
        session.tell(|view| {
            if !jumping {
                view.clock.read(place, rate, now);
                if first {
                    view.clock.arrived();
                }
            }
            if play_changed {
                view.events.push(if plays { EngineEvent::Playing } else { EngineEvent::Paused });
            }
            if first {
                view.events.push(EngineEvent::FirstPicture);
            }
            if wait_changed {
                view.events.push(EngineEvent::Waiting(waiting));
            }
            let ahead_ms = (ahead / (SECOND / 1000)) as u64;
            view.stats.buffered_ahead_ms = Some(ahead_ms);
            if has_video {
                view.stats.total_frames = Some(counts.given);
                view.stats.dropped_frames = Some(counts.late);
                view.stats.longest_drop = Some(counts.most_in_a_row);
            }
            if buffered {
                view.events.push(EngineEvent::Buffered { ahead_ms });
            }
        });
    }
}

/// Which stream of what plays the system has no decoder for, or doesn't list: it leaves it out, and
/// plays the other without a word.
fn undecoded(playing: &Playing, source: &Source) -> Option<&'static str> {
    let item = source.item();
    let missing = |status: Result<MediaDecoderStatus>| {
        matches!(status, Ok(MediaDecoderStatus::UnsupportedSubtype | MediaDecoderStatus::UnsupportedEncoderProperties))
    };
    let picture = |item: &MediaPlaybackItem| item.VideoTracks()?.GetAt(0)?.SupportInfo()?.DecoderStatus();
    if playing.video.is_some() && missing(picture(item)) {
        return Some("video");
    }
    let (_, sound) = playing.audio.as_ref()?;
    let place = source.sound(sound.ordinal)? as u32;
    let status = || item.AudioTracks()?.GetAt(place)?.SupportInfo()?.DecoderStatus();
    let pictures = item.VideoTracks().and_then(|t| t.Size()).unwrap_or(0);
    let unlisted = pictures > 0 && item.AudioTracks().and_then(|t| t.Size()) == Ok(0);
    (unlisted || missing(status())).then_some("audio")
}

/// In how many pixels a video is made: for the whole screen even while it is aside, as only its
/// place changes then.
fn pixels(video: &VideoTrack, setup: &Setup) -> (u32, u32) {
    let screen = setup.display.modes().now.map_or(setup.screen, |m| (m.width, m.height));
    let whole = fitted(video, Rect { x: 0.0, y: 0.0, w: screen.0 as f32, h: screen.1 as f32 });
    (whole.w.round() as u32, whole.h.round() as u32)
}

/// The range a video is sent to the TV in.
fn range_of(video: &VideoTrack, setup: &Setup) -> Range {
    let shows = |test: fn(&crate::display::Mode) -> bool| setup.display.modes().all.iter().any(test);
    let dolby_vision = video.dovi.as_ref().is_some_and(|d| formats::dolby_vision_name(d).is_some())
        && !setup.without_dolby_vision.load(Ordering::Relaxed);
    if dolby_vision && shows(|m| m.dolby_vision) {
        Range::DolbyVision
    } else if video.color.transfer == 16 && shows(|m| m.hdr10) {
        Range::Hdr10
    } else {
        Range::Sdr
    }
}

/// Whether a display that is sent `shown` can go on with a video for `wanted` and lose nothing.
fn shows(shown: Range, wanted: Range) -> bool {
    match wanted {
        Range::Sdr => true,
        Range::Hdr10 => shown != Range::Sdr,
        Range::DolbyVision => shown == Range::DolbyVision,
    }
}

/// The range a video holds.
fn held_range(v: &VideoTrack) -> DynamicRange {
    match v.color.transfer {
        _ if v.dovi.is_some() => DynamicRange::DolbyVision,
        16 if v.hdr10plus => DynamicRange::Hdr10Plus,
        16 => DynamicRange::Hdr10,
        18 => DynamicRange::Hlg,
        _ => DynamicRange::Sdr,
    }
}

/// Where a video goes in `into`: as large as it fits, in the middle.
fn fitted(video: &VideoTrack, into: Rect) -> Rect {
    let wide = f64::from(video.width.max(1)) * f64::from(video.par.0.max(1)) / f64::from(video.par.1.max(1));
    let tall = f64::from(video.height.max(1));
    let aspect = if video.rotation.is_multiple_of(180) { wide / tall } else { tall / wide } as f32;
    let (w, h) = if into.w / into.h > aspect { (into.h * aspect, into.h) } else { (into.w, into.w / aspect) };
    // A picture that almost fills the screen fills it: a line of black at its side is seen.
    let (w, h) =
        (if into.w - w < into.w / 500.0 { into.w } else { w }, if into.h - h < into.h / 500.0 { into.h } else { h });
    Rect { x: into.x + (into.w - w) / 2.0, y: into.y + (into.h - h) / 2.0, w, h }
}

#[cfg(test)]
mod tests {
    use super::super::feed::tests::feed;
    use super::*;

    /// A song that plays, in a room that can tell nobody.
    fn room() -> Room {
        let setup = Setup {
            picture: None,
            display: Display::none(),
            without_dolby_vision: Arc::default(),
            screen: (1920, 1080),
            volume: 0.0,
        };
        let engine = Shared::new(Waker::noop());
        engine.view().serial = 1;
        let mut room = Room::new(setup, mpsc::channel().0);
        room.session = Some(Session::new(Load {
            serial: 1,
            engine,
            feed: Arc::new(feed(0)),
            match_rate: true,
            duration_hint: None,
            autoplay: true,
            rate: 1.0,
            delay: 0,
        }));
        room
    }

    fn has_ended(room: &Room) -> bool {
        let session = room.session.as_ref().unwrap();
        session.load.engine.view().events.contains(&EngineEvent::Ended)
    }

    #[test]
    fn an_end_the_player_was_sent_away_from_isnt_one() {
        let mut room = room();
        room.ended();
        assert!(!has_ended(&room), "it hasn't started: that was the last source's");

        let session = room.session.as_mut().unwrap();
        let feed = session.load.feed.clone();
        feed.starting(feed.source(), Some(0));
        feed.hold();
        session.jumping = Some((SECOND, 1));
        room.ended();
        assert!(!has_ended(&room) && room.session.as_ref().unwrap().wants);

        feed.starting(feed.source(), Some(SECOND));
        room.ended();
        assert!(has_ended(&room));
    }

    #[test]
    fn a_song_gives_back_the_display_a_video_had() {
        let mut room = room();
        room.holder = Some(1);
        room.opened();
        assert_eq!(room.holder, None);
    }
}

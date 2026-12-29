//! What the app's own player does with a film, apart from LG's library: when the pipeline is
//! opened, how far ahead it is fed, when it plays, waits and gives up. It runs on a thread of its
//! own ([`super::engine`]); tests run it on a pretend pipeline and clock.
//!
//! The rules:
//! - the file is read as it is and opened at once at the place to start from: the decoder is given
//!   the pictures since the keyframe before it, and shows none of them;
//! - the pipeline gets a second or two ahead of what shows. The rest waits here, where a jump
//!   forgets it at once;
//! - a file that comes too slowly holds the pipeline still until there is enough again: LG's clock
//!   would run on without a picture;
//! - a pipeline the TV takes back (the screen saver over a paused picture) is parked: the next
//!   command opens it again where it was;
//! - whatever fails is said once, and the film goes on in the TV's player
//!   (`PlaybackController::own_gives_way`).

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pley_core::media::{AudioTrack as Listed, EngineEvent, EngineStats, LoadRequest};
use pley_core::model::DynamicRange;
use pley_core::{Http, OwnPlayer};
use pley_demux::{AudioCodec, AudioTrack, Error, SECOND, Sample, Ticks, VideoTrack};
use pley_i18n::t;

use super::crash::Starts;
use super::events::{NO_RESOURCES, Said, TAKEN};
use super::payload;
use super::pictures::{AsTheyAre, Layers, OneLayer, Pictures};
use super::read::{Next, Opening, Reader, Stream, Tracks};
use super::sys::Fed;

/// How far ahead of what shows the pipeline is fed.
const AHEAD: Ticks = 16 * SECOND / 10;
/// What is held before playing starts, and starts again after the network fell behind.
const START: Ticks = SECOND;
const RESTART: Ticks = 3 * SECOND;
/// Less than this left to show, with nothing to give: it waits.
const SPENT: Ticks = SECOND / 4;
/// How long a film may take to show a picture.
const BUDGET: Duration = Duration::from_secs(20);
/// When a full pipeline is asked again.
const AGAIN: Duration = Duration::from_millis(10);
/// How often the player looks after itself without being told of anything.
const LOOK: Duration = Duration::from_millis(100);
/// How often it says what is held.
const SAY: Duration = Duration::from_millis(500);
/// How far the position runs on past the pipeline's last word.
const MOST_RUN_ON: Duration = Duration::from_secs(1);
/// How long after the last picture was given the pipeline may leave its end unsaid.
const LAST: Duration = Duration::from_secs(3);
/// How long the pipeline may say where it was before a jump.
const LANDING: Duration = Duration::from_secs(1);
/// Units the pipeline may refuse in a row.
const MOST_REFUSED: u32 = 20;
/// Pictures that tell whether a film's second layer is a full one.
const FIRST: usize = 8;
/// Units given at once before anything else is heard.
const AT_ONCE: usize = 32;
/// Another film's decoder may still be on its way back: how often and when the pipeline is opened
/// again.
const TRIES: u32 = 5;
const TRY_AGAIN: Duration = Duration::from_millis(400);
/// How long the picture waits for its sound to be connected before it starts.
const SOUND: Duration = Duration::from_secs(2);
/// A film that played this long didn't take the app down.
const STEADY: Duration = Duration::from_secs(30);

/// The codes the controller knows failures by (`engine_error`).
const NETWORK: i32 = 2;
const DECODE: i32 = 3;
const SOURCE: i32 = 4;

/// What Playback details calls this player.
const PLAYER: &str = "Pley (LG Starfish)";

/// One access unit for the pipeline.
#[derive(Clone, Debug, PartialEq)]
pub struct Unit {
    pub pts: Ticks,
    pub keyframe: bool,
    pub data: Vec<u8>,
}

/// What a pipeline is opened for.
#[derive(Clone, Debug)]
pub struct Plan {
    /// The exported window the picture goes to.
    pub window: Option<String>,
    pub video: VideoTrack,
    pub sound: Option<AudioTrack>,
    pub own: OwnPlayer,
    pub start: Ticks,
}

/// LG's pipeline, as the player uses it. All of it is called on the player's thread.
pub trait Pipeline {
    /// It said [`Said::Loaded`]: what is to be set in it before anything comes is set now.
    fn loaded(&mut self) -> Result<(), String>;
    fn feed(&mut self, stream: Stream, unit: &Unit) -> Fed;
    fn play(&mut self);
    fn pause(&mut self);
    /// Forgets what it was fed; what comes next plays from `to`. False when it won't.
    fn seek(&mut self, to: Ticks) -> bool;
    /// Nothing more comes.
    fn end(&mut self);
    /// Nor any more sound.
    fn end_sound(&mut self) {}
    /// Whether the sound it was given is on its way out.
    fn ready(&self) -> bool {
        true
    }
    /// Looks after itself; says why it can't go on.
    fn tend(&mut self) -> Result<(), String> {
        Ok(())
    }
}

/// Hears what a pipeline says, on the pipeline's threads.
pub type Listener = Box<dyn Fn(Said) + Send + Sync>;

/// Opens a pipeline.
pub type Maker = Box<dyn FnMut(&Plan, Listener) -> Result<Box<dyn Pipeline>, String> + Send>;

/// Where playing is, running on between what the pipeline says.
#[derive(Clone, Copy, Debug)]
struct Clock {
    at: Ticks,
    since: Instant,
    running: bool,
}

impl Clock {
    fn now(&self, now: Instant) -> Ticks {
        if !self.running {
            return self.at;
        }
        let ran = now.saturating_duration_since(self.since).min(MOST_RUN_ON);
        self.at + Ticks::try_from(ran.as_micros()).unwrap_or(0) * (SECOND / 1_000_000)
    }
}

/// What the controller's thread sees of the player.
pub struct View {
    /// The film the controller asked for last: what one before still does is nobody's news.
    pub serial: u64,
    /// The jump it asked for last.
    pub jump: u64,
    clock: Clock,
    /// Where the pipeline last said it was.
    pub reported: Option<Ticks>,
    /// The TV took the decoder back, there.
    pub parked: Option<Ticks>,
    pub events: Vec<EngineEvent>,
    pub stats: EngineStats,
    pub kbps: Option<f64>,
    /// Films whose pipeline is gone: their windows can go.
    pub released: Vec<u64>,
    /// The film's pipeline is to be opened again, which takes another window.
    pub window_due: bool,
    /// What the controller asked of a film the TV had just parked: to play, or to stand.
    pub asked: Option<bool>,
}

impl View {
    pub fn new() -> View {
        View {
            serial: 0,
            jump: 0,
            clock: Clock { at: 0, since: Instant::now(), running: false },
            reported: None,
            parked: None,
            events: Vec::new(),
            stats: EngineStats { player: PLAYER.into(), ..EngineStats::default() },
            kbps: None,
            released: Vec::new(),
            window_due: false,
            asked: None,
        }
    }

    /// The controller asks for another film, or for none.
    pub fn renew(&mut self, serial: u64) {
        let released = std::mem::take(&mut self.released);
        *self = View { serial, released, ..View::new() };
    }

    /// The controller goes to `to`: that is where it plays from now on.
    pub fn stand(&mut self, to: Ticks) {
        self.clock = Clock { at: to, since: Instant::now(), running: false };
        self.reported = None;
    }

    pub fn position(&self) -> Ticks {
        self.clock.now(Instant::now())
    }
}

/// What the player's thread is told.
pub enum Command {
    Load {
        serial: u64,
        req: Box<LoadRequest>,
        window: Option<String>,
    },
    Play,
    Pause,
    Seek {
        to: Ticks,
        jump: u64,
    },
    /// Another window for a film whose pipeline is opened again ([`View::window_due`]).
    Window {
        serial: u64,
        window: Option<String>,
    },
    Unload,
}

/// A jump, or the start, that the pipeline hasn't landed.
#[derive(Clone, Copy, Debug)]
struct Landing {
    to: Ticks,
    /// It said so, or has had the time to.
    since: Instant,
    done: bool,
}

struct Film {
    serial: u64,
    jump: u64,
    window: Option<String>,
    /// It waits for another one.
    windowless: bool,
    own: OwnPlayer,
    /// The tracks as the controller counts them come once.
    told_tracks: bool,
    began: Instant,
    reader: Reader,
    tracks: Option<Tracks>,
    pictures: Box<dyn Pictures>,
    pipe: Option<Box<dyn Pipeline>>,
    /// Pipelines opened for it, and when the next one is to be.
    tries: u32,
    again: Option<Instant>,
    loaded: bool,
    /// A jump asked for before the pipeline was there for it.
    late_jump: bool,
    /// By [`Stream`].
    units: [VecDeque<Unit>; 2],
    fed: [Ticks; 2],
    ended: [bool; 2],
    end_said: Option<Instant>,
    /// It played to its end.
    over: bool,
    /// When the pipeline was given the first of what plays from here.
    given: Option<Instant>,
    refused: [u32; 2],
    start: Ticks,
    want_play: bool,
    /// What the pipeline was told last.
    playing: bool,
    /// The person was told so.
    told: Option<bool>,
    waiting: bool,
    /// Enough is there to go on.
    filled: bool,
    /// Since when a picture shows.
    shown: Option<Instant>,
    /// Its start, or its last jump, is written down ([`Starts`]).
    risky: bool,
    /// Since when it has shown pictures after that.
    calm: Option<Instant>,
    clock: Clock,
    reported: Option<Ticks>,
    landing: Option<Landing>,
    said_ahead: Option<Instant>,
    frames: (u64, u64),
}

/// The player.
pub struct Player {
    http: Http,
    maker: Maker,
    layers: Layers,
    view: Arc<Mutex<View>>,
    /// Told of what a film's pipeline says, by its serial, and that something was read.
    heard: Arc<dyn Fn(u64, Option<Said>) + Send + Sync>,
    wake: Arc<dyn Fn() + Send + Sync>,
    starts: Option<Starts>,
    film: Option<Film>,
}

impl Player {
    pub fn new(
        http: Http,
        maker: Maker,
        layers: Layers,
        view: Arc<Mutex<View>>,
        heard: Arc<dyn Fn(u64, Option<Said>) + Send + Sync>,
        wake: Arc<dyn Fn() + Send + Sync>,
        starts: Option<Starts>,
    ) -> Player {
        Player { http, maker, layers, view, heard, wake, starts, film: None }
    }

    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn command(&mut self, command: Command, now: Instant) {
        match command {
            Command::Load { serial, req, window } => {
                self.close();
                self.load(serial, &req, window, now);
            }
            Command::Unload => self.close(),
            Command::Play | Command::Pause => {
                let play = matches!(command, Command::Play);
                let Some(film) = &mut self.film else { return self.missed(play.then_some(true)) };
                film.want_play = play;
                let events = film.wanted();
                self.tell(events);
            }
            Command::Window { serial, window } => {
                if let Some(film) = self.film.as_mut().filter(|f| f.serial == serial) {
                    (film.window, film.windowless) = (window, false);
                }
            }
            Command::Seek { to, jump } => {
                let Some(film) = &mut self.film else { return self.missed(Some(false)) };
                film.jump = jump;
                if film.shown.is_some() {
                    film.calm = Some(now);
                    if !std::mem::replace(&mut film.risky, true)
                        && let Some(starts) = &self.starts
                    {
                        starts.begin();
                    }
                }
                if !film.seek(to, now) {
                    self.fail(DECODE, "pipeline: it doesn't jump".into());
                }
            }
        }
    }

    /// The TV parked the film just before it was told this: the controller's thread, which hadn't
    /// heard, opens it again to play or to stand. A pause leaves it parked.
    fn missed(&self, play: Option<bool>) {
        let mut view = self.view();
        if view.parked.is_some() {
            view.asked = play;
            drop(view);
            (self.wake)();
        }
    }

    fn load(&mut self, serial: u64, req: &LoadRequest, window: Option<String>, now: Instant) {
        let own = req.own_player.unwrap_or_default();
        let start = ticks(req.start_ms);
        let opening = Opening { url: req.url.clone(), start, sound: req.audio_ordinal, two_layers: own.fel };
        let heard = self.heard.clone();
        let reader = Reader::open(self.http.clone(), opening, move || heard(serial, None));
        self.film = Some(Film {
            serial,
            jump: 0,
            window,
            windowless: false,
            own,
            told_tracks: false,
            began: now,
            reader,
            tracks: None,
            pictures: Box::new(AsTheyAre),
            pipe: None,
            tries: 0,
            again: None,
            loaded: false,
            late_jump: false,
            units: Default::default(),
            fed: [start; 2],
            ended: [false; 2],
            end_said: None,
            over: false,
            given: None,
            refused: [0; 2],
            start,
            want_play: req.autoplay,
            playing: false,
            told: None,
            waiting: false,
            filled: false,
            shown: None,
            risky: false,
            calm: None,
            clock: Clock { at: start, since: now, running: false },
            reported: None,
            landing: Some(Landing { to: start, since: now, done: true }),
            said_ahead: None,
            frames: (0, 0),
        });
    }

    /// Ends the film: its pipeline first, then its window can go.
    fn close(&mut self) {
        let Some(film) = self.film.take() else { return };
        let (serial, risky) = (film.serial, film.risky);
        // Its end may take the app down as well.
        let starts = self.starts.as_ref().filter(|_| risky || film.pipe.is_some());
        if let Some(starts) = starts.filter(|_| !risky) {
            starts.begin();
        }
        drop(film);
        if let Some(starts) = starts {
            starts.done();
        }
        self.view().released.push(serial);
        (self.wake)();
    }

    fn tell(&self, events: Vec<EngineEvent>) {
        let Some(film) = &self.film else { return };
        if events.is_empty() {
            return;
        }
        let mut view = self.view();
        if view.serial == film.serial {
            view.events.extend(events);
            drop(view);
            (self.wake)();
        }
    }

    fn fail(&mut self, code: i32, message: String) {
        crate::log::line(&format!("starfish: gave up: {message}"));
        let before_first_picture = self.film.as_ref().is_some_and(|f| f.shown.is_none());
        self.tell(vec![EngineEvent::Error { code, message, before_first_picture }]);
        self.close();
    }

    /// What the pipeline of film `serial` said.
    pub fn said(&mut self, serial: u64, said: Said, now: Instant) {
        // One that is gone may still have said something: that it went, say.
        let Some(film) = self.film.as_mut().filter(|f| f.serial == serial && f.pipe.is_some()) else { return };
        let mut events = Vec::new();
        match said {
            Said::Loaded => {
                let ready = film.pipe.as_mut().map_or(Ok(()), |pipe| pipe.loaded());
                if let Err(e) = ready {
                    return self.fail(SOURCE, format!("format: {e}"));
                }
                film.loaded = true;
                if std::mem::take(&mut film.late_jump) && !film.jump_in_pipe() {
                    return self.fail(DECODE, "pipeline: it doesn't jump".into());
                }
            }
            Said::At(ns) => {
                film.came_to(from_ns(ns), now);
                // Not every firmware says that it shows pictures.
                if film.reported.is_some_and(|at| at > film.start + SECOND / 2) {
                    film.picture(now, &mut events);
                }
            }
            Said::SeekDone => {
                if let Some(landing) = &mut film.landing {
                    landing.done = true;
                }
            }
            Said::Playing | Said::Paused => {
                let playing = said == Said::Playing;
                film.clock = Clock { at: film.clock.now(now), since: now, running: playing };
                // Told to go on, or to stand while the file comes in, it says so too: that isn't news.
                if playing == film.want_play && film.shown.is_some() && film.told != Some(playing) {
                    film.told = Some(playing);
                    events.push(if playing { EngineEvent::Playing } else { EngineEvent::Paused });
                }
            }
            Said::Shown(count) => {
                film.frames.1 += u64::from(count);
                if count > 0 {
                    film.picture(now, &mut events);
                }
            }
            Said::Dropped(count) => {
                film.frames.0 += u64::from(count);
                film.frames.1 += u64::from(count);
            }
            Said::Ended => {
                if film.end_said.is_some() {
                    film.finish(&mut events);
                }
            }
            Said::Video(picture) => {
                // Its size may be the first layer's: the file knows the picture's.
                let Some((_, video)) = film.tracks.as_ref().and_then(|t| t.video.as_ref()) else { return };
                events.push(EngineEvent::VideoInfo {
                    width: video.width,
                    height: video.height,
                    fps: picture.fps,
                    dynamic_range: film.range(picture.hdr.as_deref()),
                });
            }
            Said::Unloaded | Said::Failed { code: TAKEN, .. } if film.shown.is_some() => return self.park(now),
            Said::Unloaded => return self.fail(DECODE, "pipeline: the TV closed it".into()),
            Said::Failed { code: NO_RESOURCES, .. } if !film.loaded && film.tries < TRIES => {
                film.pipe = None;
                // A window shows the picture of one pipeline alone.
                (film.again, film.windowless) = (Some(now + TRY_AGAIN), true);
                let mut view = self.view.lock().unwrap_or_else(PoisonError::into_inner);
                if view.serial == serial {
                    view.window_due = true;
                    drop(view);
                    (self.wake)();
                }
            }
            Said::Failed { code, text } => return self.fail(DECODE, format!("video pipeline {code}: {text}")),
        }
        self.tell(events);
    }

    /// The TV took the decoder back. Whatever took it may still hold it, so the pipeline is opened
    /// again with the next command.
    fn park(&mut self, now: Instant) {
        let Some(film) = &self.film else { return };
        let (mut at, played) = (film.position(now), film.told == Some(true));
        crate::log::line("starfish: the TV took the decoder back");
        let mut view = self.view();
        if view.serial == film.serial {
            if view.jump != film.jump {
                // A jump is on its way here: that is where it goes on.
                at = view.position();
            }
            view.stand(at);
            view.parked = Some(at);
        }
        drop(view);
        if played {
            self.tell(vec![EngineEvent::Paused]);
        }
        self.close();
    }

    /// Does what there is to do, and says how long until there may be more.
    pub fn look(&mut self, now: Instant) -> Option<Duration> {
        let film = self.film.as_mut()?;
        if let Some(error) = film.reader.failed() {
            let (code, message) = failure(&error);
            self.fail(code, message);
            return None;
        }
        if film.shown.is_none() && now.saturating_duration_since(film.began) > BUDGET {
            self.fail(DECODE, "no picture in time".into());
            return None;
        }
        let waits = film.windowless || film.again.is_some_and(|at| now < at);
        if film.pipe.is_none() && (waits || !self.open(now)) {
            return self.film.as_ref().map(|_| LOOK);
        }
        let film = self.film.as_mut()?;
        if film.risky && film.calm.is_some_and(|at| now.saturating_duration_since(at) > STEADY) {
            film.risky = false;
            if let Some(starts) = &self.starts {
                starts.done();
            }
        }
        if !film.loaded {
            return Some(LOOK);
        }
        let (again, events) = match film.go_on(now) {
            Ok(done) => done,
            Err((code, message)) => {
                self.fail(code, message);
                return None;
            }
        };
        self.tell(events);
        self.show(now);
        Some(again)
    }

    /// Opens the pipeline once the file says what it holds. False while there is none.
    fn open(&mut self, now: Instant) -> bool {
        let Some(film) = &mut self.film else { return false };
        let Some(tracks) = film.tracks.clone().or_else(|| film.reader.tracks()) else { return false };
        let Some((_, video)) = tracks.video.clone().filter(|(_, v)| payload::takes_picture(v.codec)) else {
            self.fail(SOURCE, "container: no picture this player takes".into());
            return false;
        };
        let sound = tracks.audio.as_ref().map(|(_, a)| a.clone());
        let passes = film.own.truehd && sound.as_ref().is_some_and(|a| a.codec == AudioCodec::TrueHd);
        let takes = |a: &AudioTrack| passes || payload::takes_sound(a.codec);
        // A sound that can't be played is never left out without a word.
        if tracks.sounds.is_empty() != sound.is_none() || !sound.as_ref().is_none_or(takes) {
            self.fail(SOURCE, "container: a sound this player doesn't take".into());
            return false;
        }
        if film.own.fel && film.tries == 0 {
            let layers = self.layers;
            match film.reader.first(Stream::Video, FIRST, |first| layers(&video, first)) {
                None => return false,
                Some(Ok(pictures)) => film.pictures = pictures,
                Some(Err(why)) if passes => {
                    crate::log::line(&format!("starfish: one layer: {why}"));
                    film.own.fel = false;
                    film.pictures = Box::new(OneLayer::default());
                }
                Some(Err(why)) => {
                    self.fail(SOURCE, format!("format: {why}"));
                    return false;
                }
            }
        }
        film.own.truehd = passes;
        let own = film.own;
        let plan = Plan { window: film.window.clone(), video, sound, own, start: film.start };
        film.tracks = Some(tracks);
        film.tries += 1;
        if !std::mem::replace(&mut film.risky, true)
            && let Some(starts) = &self.starts
        {
            starts.begin();
        }
        let (serial, heard) = (film.serial, self.heard.clone());
        match (self.maker)(&plan, Box::new(move |said| heard(serial, Some(said)))) {
            Ok(pipe) => film.pipe = Some(pipe),
            Err(e) => {
                self.fail(SOURCE, format!("format: {e}"));
                return false;
            }
        }
        let events = film.introduce();
        self.tell(events);
        self.show(now);
        true
    }

    /// Lets the controller's thread see where things are.
    fn show(&self, now: Instant) {
        let Some(film) = &self.film else { return };
        let mut view = self.view();
        if view.serial != film.serial {
            return;
        }
        if view.jump == film.jump {
            (view.clock, view.reported) = (film.clock, film.reported);
        }
        view.kbps = film.reader.kbps();
        film.stats(&mut view.stats, now);
    }
}

impl Film {
    fn position(&self, now: Instant) -> Ticks {
        self.clock.now(now)
    }

    /// The file's facts, for the controller.
    fn introduce(&mut self) -> Vec<EngineEvent> {
        let Some(tracks) = self.tracks.as_ref().filter(|_| !self.told_tracks) else { return Vec::new() };
        let listed = tracks.sounds.iter().map(|a| Listed {
            ordinal: a.ordinal,
            language: a.language.clone(),
            codec: Some(codec_name(a.codec).into()),
            channels: Some(a.channels),
        });
        let duration_ms = tracks.duration.map(millis);
        self.told_tracks = true;
        vec![EngineEvent::Loaded { duration_ms }, EngineEvent::AudioTracks(listed.collect())]
    }

    /// The first picture shows.
    fn picture(&mut self, now: Instant, events: &mut Vec<EngineEvent>) {
        if self.shown.is_some() {
            return;
        }
        (self.shown, self.calm) = (Some(now), Some(now));
        events.push(EngineEvent::FirstPicture);
        if self.want_play {
            self.told = Some(true);
            events.push(EngineEvent::Playing);
        }
    }

    /// The person's word where the pipeline stands already, and so has nothing to say of it.
    fn wanted(&mut self) -> Vec<EngineEvent> {
        if self.shown.is_none() || self.playing {
            return Vec::new();
        }
        if self.want_play {
            return if self.waiting { vec![EngineEvent::Waiting(true)] } else { Vec::new() };
        }
        let news = self.told.replace(false) != Some(false);
        if news { vec![EngineEvent::Paused] } else { Vec::new() }
    }

    /// False when the pipeline won't.
    fn seek(&mut self, to: Ticks, now: Instant) -> bool {
        self.reader.seek(to);
        self.units = Default::default();
        self.pictures.reset();
        (self.fed, self.ended, self.end_said) = ([to; 2], [false; 2], None);
        (self.start, self.filled, self.refused) = (to, false, [0; 2]);
        (self.over, self.given, self.reported) = (false, None, None);
        self.clock = Clock { at: to, since: now, running: false };
        // Only a pipeline that is there was anywhere else.
        self.landing = Some(Landing { to, since: now, done: self.pipe.is_none() });
        if self.loaded {
            return self.jump_in_pipe();
        }
        // One that isn't open yet is opened for the new place.
        self.late_jump = self.pipe.is_some();
        true
    }

    fn jump_in_pipe(&mut self) -> bool {
        self.pipe.as_mut().is_none_or(|pipe| pipe.seek(self.start))
    }

    /// The pipeline says it is at `at`. Right after a jump that is where it was, for a while.
    fn came_to(&mut self, at: Ticks, now: Instant) {
        const NEAR: Ticks = SECOND / 10;
        if let Some(landing) = self.landing {
            let settled = landing.done || now.saturating_duration_since(landing.since) >= LANDING;
            let here = (landing.to - NEAR..=self.fed.into_iter().max().unwrap_or(landing.to) + NEAR).contains(&at);
            if !settled || !here {
                return;
            }
            self.landing = None;
        }
        self.clock = Clock { at, since: now, running: self.playing };
        self.reported = Some(at);
    }

    /// Feeds, plays and holds the pipeline. Gives how long until it is to be looked at again, or
    /// why it can't go on.
    fn go_on(&mut self, now: Instant) -> Result<(Duration, Vec<EngineEvent>), (i32, String)> {
        let mut events = Vec::new();
        let position = self.position(now);
        if let Some(pipe) = &mut self.pipe {
            pipe.tend().map_err(|why| (DECODE, format!("audio output: {why}")))?;
        }
        if !self.filled {
            let enough = if self.waiting { RESTART } else { START };
            self.filled = self.reader.holds(enough);
        }
        let mut again = LOOK;
        if self.filled || self.waiting {
            for stream in [Stream::Audio, Stream::Video] {
                again = again.min(self.feed(stream, position, now)?);
            }
        }
        self.hold(position, &mut events);
        // One opened to stand still plays until its first picture shows, and stands then.
        // Its sound is to be there with its picture, but not every firmware takes any before.
        let sound = self.playing
            || self.pipe.as_ref().is_none_or(|pipe| pipe.ready())
            || self.given.is_some_and(|at| now.saturating_duration_since(at) >= SOUND);
        let play = self.filled && !self.waiting && sound && (self.want_play || self.shown.is_none());
        if play != self.playing
            && let Some(pipe) = &mut self.pipe
        {
            if play {
                pipe.play()
            } else {
                pipe.pause()
            }
            self.playing = play;
            if !play {
                self.clock = Clock { at: position, since: now, running: false };
            }
        }
        self.end(position, now, &mut events);
        if self.said_ahead.is_none_or(|at| now.saturating_duration_since(at) >= SAY) {
            self.said_ahead = Some(now);
            let read = self.reader.at(position).unwrap_or(position);
            events.push(EngineEvent::Buffered { ahead_ms: millis(read - position) });
        }
        Ok((again, events))
    }

    fn plays(&self, stream: Stream) -> bool {
        self.tracks.as_ref().is_some_and(|t| match stream {
            Stream::Video => t.video.is_some(),
            Stream::Audio => t.audio.is_some(),
        })
    }

    fn feed(&mut self, stream: Stream, position: Ticks, now: Instant) -> Result<Duration, (i32, String)> {
        let at = stream as usize;
        if !self.plays(stream) {
            return Ok(LOOK);
        }
        for _ in 0..AT_ONCE {
            while self.units[at].is_empty() {
                match self.reader.next(stream) {
                    Next::Sample(sample) => self.take(stream, sample)?,
                    Next::Nothing => return Ok(LOOK),
                    Next::End if self.ended[at] => return Ok(LOOK),
                    Next::End => {
                        self.ended[at] = true;
                        if stream == Stream::Video {
                            self.pictures.finish(&mut self.units[at]).map_err(|e| (SOURCE, format!("format: {e}")))?;
                        } else if let Some(pipe) = &mut self.pipe {
                            pipe.end_sound();
                        }
                    }
                }
            }
            let (Some(unit), Some(pipe)) = (self.units[at].front(), &mut self.pipe) else { return Ok(LOOK) };
            if unit.pts > position + AHEAD {
                return Ok(LOOK);
            }
            match pipe.feed(stream, unit) {
                Fed::Taken => {
                    self.refused[at] = 0;
                    self.given.get_or_insert(now);
                    self.fed[at] = self.fed[at].max(unit.pts);
                    self.units[at].pop_front();
                }
                Fed::Full => return Ok(AGAIN),
                Fed::Refused => {
                    self.refused[at] += 1;
                    if self.refused[at] < MOST_REFUSED {
                        return Ok(AGAIN);
                    }
                    let what = if stream == Stream::Video { "video decoder" } else { "audio output" };
                    return Err((DECODE, format!("{what}: nothing more is taken")));
                }
            }
        }
        Ok(Duration::ZERO)
    }

    fn take(&mut self, stream: Stream, sample: Sample) -> Result<(), (i32, String)> {
        match stream {
            Stream::Video => {
                self.pictures.push(sample, &mut self.units[0]).map_err(|e| (SOURCE, format!("format: {e}")))
            }
            Stream::Audio => {
                // Sound before the start isn't to be heard, as those pictures aren't seen.
                if sample.pts + sample.duration.unwrap_or(0) / 2 >= self.start {
                    let Sample { pts, keyframe, data, .. } = sample;
                    self.units[1].push_back(Unit { pts, keyframe, data });
                }
                Ok(())
            }
        }
    }

    /// Whether the file fell behind, or came up again.
    fn hold(&mut self, position: Ticks, events: &mut Vec<EngineEvent>) {
        if self.waiting {
            if self.reader.holds(RESTART) {
                (self.waiting, self.filled) = (false, true);
                events.push(EngineEvent::Waiting(false));
            }
            return;
        }
        let spent = [Stream::Video, Stream::Audio].into_iter().any(|stream| {
            let at = stream as usize;
            self.plays(stream) && !self.ended[at] && self.units[at].is_empty() && self.fed[at] - position < SPENT
        });
        let short = self.shown.is_some() && self.playing && self.filled && spent && self.landing.is_none();
        // One stream may have nothing for long while the other goes on (a sound that ends early):
        // there is nothing to wait for then.
        if short && !self.reader.holds_one(START) {
            self.waiting = true;
            events.push(EngineEvent::Waiting(true));
        }
    }

    /// Says the end once all was fed, and takes it as there when the pipeline doesn't say so.
    fn end(&mut self, position: Ticks, now: Instant, events: &mut Vec<EngineEvent>) {
        let all = [Stream::Video, Stream::Audio]
            .into_iter()
            .all(|s| !self.plays(s) || self.ended[s as usize] && self.units[s as usize].is_empty());
        if !all || !self.playing || self.over {
            return;
        }
        let Some(since) = self.end_said else {
            if let Some(pipe) = &mut self.pipe {
                pipe.end();
            }
            self.end_said = Some(now);
            return;
        };
        let still = now.saturating_duration_since(self.clock.since) >= MOST_RUN_ON;
        if now.saturating_duration_since(since) > LAST && position >= self.fed[0] && still {
            self.finish(events);
        }
    }

    /// It played to its end.
    fn finish(&mut self, events: &mut Vec<EngineEvent>) {
        if !std::mem::replace(&mut self.over, true) {
            self.clock.running = false;
            events.push(EngineEvent::Ended);
        }
    }

    fn range(&self, hdr: Option<&str>) -> DynamicRange {
        match hdr.unwrap_or_default().to_ascii_lowercase().as_str() {
            "dolbyvision" => DynamicRange::DolbyVision,
            "hdr10" => DynamicRange::Hdr10,
            "hdr10plus" | "hdr10+" => DynamicRange::Hdr10Plus,
            "hlg" => DynamicRange::Hlg,
            _ if self.tracks.as_ref().and_then(|t| t.video.as_ref()).is_some_and(|(_, v)| v.dovi.is_some()) => {
                DynamicRange::DolbyVision
            }
            _ => DynamicRange::Sdr,
        }
    }

    fn stats(&self, stats: &mut EngineStats, now: Instant) {
        let Some(tracks) = &self.tracks else { return };
        if let Some((_, v)) = &tracks.video {
            stats.width = Some(v.width);
            stats.height = Some(v.height);
            stats.video_codec = Some(if v.codec == pley_demux::VideoCodec::Hevc { "hevc" } else { "h264" }.into());
            stats.fps = v.fps.filter(|(_, d)| *d > 0).map(|(n, d)| n as f32 / d as f32);
            stats.dynamic_range = v.dovi.map(|_| if self.own.fel { "Dolby Vision FEL" } else { "Dolby Vision" }.into());
        }
        if let Some((_, a)) = &tracks.audio {
            stats.audio_codec = Some(codec_name(a.codec).into());
            stats.audio_channels = Some(a.channels);
            let named = if a.atmos { "TrueHD Atmos" } else { "TrueHD" };
            stats.audio_output = self.own.truehd.then(|| t!("player.info.passedThrough", codec = named));
        }
        (stats.dropped_frames, stats.total_frames) = (Some(self.frames.0), Some(self.frames.1));
        let position = self.position(now);
        stats.buffered_ahead_ms = self.reader.at(position).map(|end| millis(end - position));
    }
}

fn codec_name(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Aac => "aac",
        AudioCodec::Ac3 => "ac3",
        AudioCodec::Eac3 => "eac3",
        AudioCodec::TrueHd => "truehd",
        AudioCodec::Dts => "dts",
        AudioCodec::Flac => "flac",
        AudioCodec::Alac => "alac",
        AudioCodec::Mp3 => "mp3",
        AudioCodec::Mp2 => "mp2",
        AudioCodec::Opus => "opus",
        AudioCodec::Vorbis => "vorbis",
        AudioCodec::Pcm | AudioCodec::PcmFloat => "pcm",
    }
}

/// A failed read as the controller takes it: the server is asked about the first two.
fn failure(error: &Error) -> (i32, String) {
    match error {
        Error::Network(_) => (NETWORK, error.to_string()),
        Error::Status(status) => (i32::from(*status), error.to_string()),
        Error::Format(_) | Error::Canceled => (SOURCE, format!("format: {error}")),
        Error::Unsupported(_) => (SOURCE, format!("container: {error}")),
    }
}

pub fn ticks(ms: u64) -> Ticks {
    Ticks::try_from(ms).unwrap_or(0).saturating_mul(SECOND / 1000)
}

pub fn millis(time: Ticks) -> u64 {
    u64::try_from(time / (SECOND / 1000)).unwrap_or(0)
}

fn from_ns(ns: u64) -> Ticks {
    Ticks::try_from(ns / 100).unwrap_or(0)
}

#[cfg(test)]
pub mod tests;

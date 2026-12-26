//! The player engine: the console's own `MediaPlayer`, which decodes and shows, reading from the
//! app's own demuxer.
//!
//! - [`feed`] reads a source ahead on a thread of its own;
//! - [`source`] is what the system's player asks for samples;
//! - [`player`] is the thread that has that player ([`seat`]), and another for a moment as one
//!   stream goes on from the other ([`beside`]);
//! - [`XboxEngine`] is what the controller holds: it asks, and answers from what the player's
//!   thread told last, so no call waits.

mod beside;
mod clock;
mod feed;
mod fetch;
mod formats;
mod output;
mod player;
mod queue;
mod seat;
mod source;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use pley_base::{Rect, Waker};
use pley_core::Http;
use pley_core::addresses::at_home;
use pley_core::media::{EngineEvent, EngineStats, LoadRequest, MediaKind, PlayerEngine};
use pley_demux::{Kind, SECOND, Ticks};
use windows::System::MemoryManager;

pub use formats::decoders;

use clock::Clock;
use feed::{Feed, Opening, Plan};
use player::{Ask, Load, Player, Setup, Shared, View};

use crate::display::Display;
use crate::stage::Picture;

const MS: Ticks = SECOND / 1000;
const MIB: usize = 1 << 20;

/// Makes the players of the app, which share the system's one.
#[derive(Clone)]
pub struct Engines {
    player: Player,
    http: Http,
    waker: Waker,
    display: Display,
    without_dolby_vision: Arc<AtomicBool>,
    /// Two videos play at once, for a moment.
    two: bool,
}

impl Engines {
    /// `picture`: where videos show. `screen`: its pixels, where the display doesn't say.
    /// `two`: whether the console decodes two videos at once.
    pub fn new(http: Http, waker: Waker, picture: Picture, display: Display, screen: (u32, u32), two: bool) -> Engines {
        Engines { two, ..Engines::start(http, waker, Some(picture), display, screen, 1.0) }
    }

    /// Players outside the app, for tests: their pictures go on `picture` or nowhere, and their
    /// sound is as loud as `volume`.
    #[doc(hidden)]
    pub fn alone(http: Http, picture: Option<Picture>, volume: f64) -> Engines {
        Engines::start(http, Waker::noop(), picture, Display::none(), (1920, 1080), volume)
    }

    fn start(
        http: Http,
        waker: Waker,
        picture: Option<Picture>,
        display: Display,
        screen: (u32, u32),
        volume: f64,
    ) -> Engines {
        let without_dolby_vision = Arc::new(AtomicBool::new(false));
        let setup = Setup {
            picture,
            display: display.clone(),
            without_dolby_vision: without_dolby_vision.clone(),
            screen,
            volume,
        };
        Engines { player: Player::start(setup), http, waker, display, without_dolby_vision, two: true }
    }

    /// A player of videos, or of songs: the app has one of each, and what one opens closes what
    /// the other plays.
    pub fn engine(&self) -> XboxEngine {
        XboxEngine { engines: self.clone(), shared: Shared::new(self.waker.clone()), rate: 1.0, delay: 0 }
    }

    /// The app shows again, or is hidden.
    pub fn shown(&self, visible: bool) {
        self.player.shown(visible);
    }

    /// Waits up to `limit` for the player to let go of what it was asked to.
    pub fn wait_idle(&self, limit: Duration) {
        self.player.wait_idle(limit);
    }

    /// The person's choice for Dolby Vision, for the next source.
    pub fn set_dolby_vision(&self, on: bool) {
        self.without_dolby_vision.store(!on, Ordering::Relaxed);
    }
}

/// How much is read ahead: as on Android TV, from what the console leaves the app.
fn plan(url: &str, kind: MediaKind) -> Plan {
    let near = at_home(url) || kind.is_live();
    let (start, restart) = if near { (SECOND / 2, SECOND * 3 / 2) } else { (SECOND, SECOND * 2) };
    let limit = MemoryManager::AppMemoryUsageLimit().unwrap_or(0) as usize;
    let bytes = match limit / MIB {
        // A console's app has 1 GB, or 3 where the console lets it decode 4K.
        0..1536 => 64 * MIB,
        1536..4096 => 96 * MIB,
        _ => 120 * MIB,
    };
    Plan { bytes, ahead: 50 * SECOND, start, restart }
}

/// What the controller holds.
pub struct XboxEngine {
    engines: Engines,
    shared: Arc<Shared>,
    rate: f64,
    delay: Ticks,
}

impl XboxEngine {
    fn ask(&self, ask: Ask) {
        let serial = self.shared.view().serial;
        self.engines.player.ask(serial, ask);
    }

    fn feed(&self) -> Option<Arc<Feed>> {
        self.shared.view().feed.clone()
    }

    /// Starts reading what `req` asks for.
    fn open(&self, req: LoadRequest, exact: bool) -> Box<Load> {
        let serial = player::next_serial();
        let kind = match req.kind {
            MediaKind::Hls => Kind::Hls,
            MediaKind::File => Kind::File,
            MediaKind::LiveHls => Kind::LiveHls,
            MediaKind::LiveTs => Kind::LiveTs,
        };
        let start = req.start_ms as Ticks * MS;
        // A stream the server makes has the one sound.
        let sound = req.audio_ordinal.filter(|_| req.kind == MediaKind::File);
        let opening = Opening { plan: plan(&req.url, req.kind), url: req.url, kind, start, exact, sound };
        let desk = self.engines.player.desk(serial);
        Box::new(Load {
            serial,
            engine: self.shared.clone(),
            feed: Feed::open(self.engines.http.clone(), opening, move |news| desk.tell(news)),
            match_rate: req.match_frame_rate,
            duration_hint: req.duration_hint_ms.map(|ms| ms as Ticks * MS),
            autoplay: req.autoplay,
            rate: self.rate,
            delay: self.delay,
        })
    }
}

impl PlayerEngine for XboxEngine {
    fn load(&mut self, req: LoadRequest) {
        let start = req.start_ms as Ticks * MS;
        // The same video in another quality goes on right where it was: what was seen isn't
        // shown again.
        let mut goes_on = false;
        if let Some(feed) = self.feed() {
            goes_on = (self.shared.view().clock.now(Instant::now()) - start).abs() < SECOND;
            feed.close();
        }
        self.rate = 1.0;
        let load = self.open(req, goes_on && start > 0);
        *self.shared.view() =
            View { serial: load.serial, clock: Clock::at(start), feed: Some(load.feed.clone()), ..View::default() };
        self.ask(Ask::Load(load));
    }

    fn play(&mut self) {
        self.ask(Ask::Play(true));
    }

    fn pause(&mut self) {
        self.shared.view().clock.stop(Instant::now());
        self.ask(Ask::Play(false));
    }

    fn seek(&mut self, position_ms: u64) {
        if !self.feed().is_some_and(|feed| feed.can_jump()) {
            return;
        }
        let to = i64::try_from(position_ms).unwrap_or(i64::MAX).saturating_mul(MS);
        let jump = {
            let mut view = self.shared.view();
            view.clock.go(to);
            view.jump += 1;
            view.jump
        };
        self.ask(Ask::Jump(to, jump));
    }

    fn set_rate(&mut self, rate: f32) -> bool {
        let rate = f64::from(rate);
        let sound_can = self.feed().is_none_or(|feed| feed.playing().speed(rate) == rate);
        if !(0.5..=source::FASTEST).contains(&rate) || !sound_can {
            return false;
        }
        if self.rate != rate {
            self.rate = rate;
            self.ask(Ask::Rate(rate));
        }
        true
    }

    fn speeds_passed_sound(&self) -> bool {
        false
    }

    fn select_audio(&mut self, ordinal: usize) -> bool {
        let there = {
            let view = self.shared.view();
            view.feed.is_some() && view.sounds.is_none_or(|sounds| ordinal < sounds)
        };
        if there {
            self.ask(Ask::Sound(ordinal));
        }
        there
    }

    fn set_video_rect(&mut self, rect: Option<Rect>) {
        self.ask(Ask::Rect(rect));
    }

    fn unload(&mut self) {
        let Some(feed) = self.feed() else { return };
        feed.close();
        self.ask(Ask::Unload);
        *self.shared.view() = View::default();
    }

    fn set_audio_delay(&mut self, ms: i32) -> bool {
        let delay = Ticks::from(ms) * MS;
        if self.delay != delay {
            self.delay = delay;
            self.ask(Ask::Delay(delay));
        }
        true
    }

    fn keeps_picture(&self) -> bool {
        true
    }

    fn swap(&mut self, next: Option<LoadRequest>) -> bool {
        let Some(feed) = self.feed().filter(|_| self.engines.two) else { return false };
        // A receiver takes one sound at a time: a stream with such a sound, or after one, is loaded
        // in the last one's place at once, rather than once this found out.
        let passed = |req: &LoadRequest| {
            feed.playing().passes_sound() || req.audio.as_ref().is_some_and(|a| formats::passed_by_name(&a.codec))
        };
        if next.as_ref().is_some_and(passed) {
            return false;
        }
        let next = next.map(|req| self.open(req, true));
        self.ask(Ask::Swap(next));
        true
    }

    fn queue_next(&mut self, next: Option<LoadRequest>) -> bool {
        if next.is_some() && self.feed().is_none() {
            return false;
        }
        // It is known only once it is read whether it can follow without a gap. One that can't is
        // let go, and loaded as any other once this one ends.
        let next = next.map(|req| self.open(req, false));
        self.ask(Ask::Queue(next));
        true
    }

    fn download_kbps(&self) -> Option<f64> {
        self.feed().and_then(|feed| feed.kbps())
    }

    fn events(&mut self) -> Vec<EngineEvent> {
        std::mem::take(&mut self.shared.view().events)
    }

    fn position_ms(&self) -> u64 {
        (self.shared.view().clock.now(Instant::now()) / MS) as u64
    }

    fn reported_ms(&self) -> Option<u64> {
        self.shared.view().clock.said().map(|at| (at / MS) as u64)
    }

    fn stats(&self) -> EngineStats {
        // As the TV is now: its mode may be another than the one the video asked for.
        let now = self.engines.display.modes().now;
        let view = self.shared.view();
        EngineStats {
            display: view.output.display(now),
            audio_output: view.output.decoded(),
            extra: view.output.lines(now),
            ..view.stats.clone()
        }
    }

    fn network_bps(&self) -> Option<u64> {
        self.download_kbps().map(|kbps| (kbps * 1000.0) as u64)
    }

    fn has_video(&self) -> Option<bool> {
        self.shared.view().has_video
    }
}

impl Drop for XboxEngine {
    fn drop(&mut self) {
        if let Some(feed) = self.feed() {
            feed.close();
        }
        self.ask(Ask::Gone);
    }
}

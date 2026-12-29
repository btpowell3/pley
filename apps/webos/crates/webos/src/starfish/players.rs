//! The engine the app gets on an LG TV: the TV's own player, and this app's for the files the
//! controller asks it for (`LoadRequest::own_player`). One plays at a time, as the TV has one
//! decoder of this size: the TV's player opens its next stream once this one's pipeline is gone.

use std::time::{Duration, Instant};

use pley_base::Rect;
use pley_core::media::{EngineEvent, EngineStats, LoadRequest, MediaKind, PlayerEngine};

use super::engine::OwnEngine;

/// How long the TV's player waits for this one's pipeline to go.
const MOST_WAIT: Duration = Duration::from_secs(4);

/// This app's player, as far as the TV's has to know it.
pub trait Own: PlayerEngine {
    /// Whether its pipelines are all gone.
    fn released(&mut self) -> bool;
}

impl Own for OwnEngine {
    fn released(&mut self) -> bool {
        OwnEngine::released(self)
    }
}

/// What the TV's player is to open once it can.
struct Waiting {
    req: LoadRequest,
    since: Instant,
    rate: f32,
}

/// Both players.
pub struct Players {
    tv: Box<dyn PlayerEngine>,
    own: Option<Box<dyn Own>>,
    /// Makes this app's player, for the first film it is asked for.
    make: Box<dyn FnMut() -> Box<dyn Own> + Send>,
    /// Whether nothing is left of a player before this one.
    alone: fn() -> bool,
    owns: bool,
    waiting: Option<Waiting>,
    rect: Option<Rect>,
    /// What this one has to say itself.
    events: Vec<EngineEvent>,
}

impl Players {
    pub fn new(
        tv: Box<dyn PlayerEngine>,
        make: impl FnMut() -> Box<dyn Own> + Send + 'static,
        alone: fn() -> bool,
    ) -> Players {
        Players {
            tv,
            own: None,
            make: Box::new(make),
            alone,
            owns: false,
            waiting: None,
            rect: None,
            events: Vec::new(),
        }
    }

    /// Whichever plays.
    fn on(&self) -> &dyn PlayerEngine {
        match &self.own {
            Some(own) if self.owns => &**own as &dyn PlayerEngine,
            _ => &*self.tv,
        }
    }

    fn on_mut(&mut self) -> &mut dyn PlayerEngine {
        match &mut self.own {
            Some(own) if self.owns => &mut **own as &mut dyn PlayerEngine,
            _ => &mut *self.tv,
        }
    }

    /// Opens what waits in the TV's player, once this app's is out of the way.
    fn go_on(&mut self) {
        if self.waiting.is_none() {
            return;
        }
        let free = self.own.as_mut().is_none_or(|own| own.released()) && (self.alone)();
        let Some(waiting) = self.waiting.take_if(|w| free || w.since.elapsed() > MOST_WAIT) else { return };
        self.tv.load(waiting.req);
        if waiting.rate != 1.0 && !self.tv.set_rate(waiting.rate) {
            self.events.push(EngineEvent::KeepsSpeed);
        }
    }
}

impl PlayerEngine for Players {
    fn load(&mut self, req: LoadRequest) {
        self.waiting = None;
        self.events.clear();
        if req.own_player.is_some() && req.kind == MediaKind::File && req.url.starts_with("http") {
            if !self.owns {
                self.tv.unload();
            }
            self.owns = true;
            let own = self.own.get_or_insert_with(|| (self.make)());
            own.set_video_rect(self.rect);
            own.load(req);
            return;
        }
        if self.owns
            && let Some(own) = &mut self.own
        {
            own.unload();
        }
        self.owns = false;
        self.waiting = Some(Waiting { req, since: Instant::now(), rate: 1.0 });
        self.go_on();
    }

    fn play(&mut self) {
        match &mut self.waiting {
            Some(waiting) => waiting.req.autoplay = true,
            None => self.on_mut().play(),
        }
    }

    fn pause(&mut self) {
        match &mut self.waiting {
            Some(waiting) => waiting.req.autoplay = false,
            None => self.on_mut().pause(),
        }
    }

    fn seek(&mut self, position_ms: u64) {
        match &mut self.waiting {
            Some(waiting) => waiting.req.start_ms = position_ms,
            None => self.on_mut().seek(position_ms),
        }
    }

    fn set_rate(&mut self, rate: f32) -> bool {
        match &mut self.waiting {
            Some(waiting) => {
                waiting.rate = rate;
                true
            }
            None => self.on_mut().set_rate(rate),
        }
    }

    fn speeds_passed_sound(&self) -> bool {
        self.on().speeds_passed_sound()
    }

    fn select_audio(&mut self, ordinal: usize) -> bool {
        self.waiting.is_none() && self.on_mut().select_audio(ordinal)
    }

    fn set_video_rect(&mut self, rect: Option<Rect>) {
        self.rect = rect;
        self.tv.set_video_rect(rect);
        if let Some(own) = &mut self.own {
            own.set_video_rect(rect);
        }
    }

    fn unload(&mut self) {
        self.waiting = None;
        self.events.clear();
        self.on_mut().unload();
    }

    fn queue_next(&mut self, next: Option<LoadRequest>) -> bool {
        !self.owns && self.waiting.is_none() && self.tv.queue_next(next)
    }

    fn set_audio_delay(&mut self, ms: i32) -> bool {
        self.on_mut().set_audio_delay(ms)
    }

    fn keeps_picture(&self) -> bool {
        self.on().keeps_picture()
    }

    fn swap(&mut self, next: Option<LoadRequest>) -> bool {
        !self.owns && self.waiting.is_none() && self.tv.swap(next)
    }

    fn download_kbps(&self) -> Option<f64> {
        self.on().download_kbps()
    }

    fn events(&mut self) -> Vec<EngineEvent> {
        // Its windows go here too, whichever plays.
        let own = self.own.as_mut().map(|own| own.events()).unwrap_or_default();
        self.go_on();
        let tv = self.tv.events();
        let mut events = std::mem::take(&mut self.events);
        events.extend(if self.owns { own } else { tv });
        events
    }

    fn position_ms(&self) -> u64 {
        self.waiting.as_ref().map_or_else(|| self.on().position_ms(), |w| w.req.start_ms)
    }

    fn reported_ms(&self) -> Option<u64> {
        if self.waiting.is_some() { None } else { self.on().reported_ms() }
    }

    fn stats(&self) -> EngineStats {
        self.on().stats()
    }

    fn has_video(&self) -> Option<bool> {
        if self.waiting.is_some() { None } else { self.on().has_video() }
    }

    fn network_bps(&self) -> Option<u64> {
        // The whole TV's, whoever plays.
        self.tv.network_bps()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use pley_core::OwnPlayer;

    use super::*;

    #[derive(Default)]
    struct Told {
        commands: Vec<String>,
        released: bool,
        events: Vec<EngineEvent>,
    }

    /// A player that writes down what it is told.
    #[derive(Clone, Default)]
    struct Scribe(Arc<Mutex<Told>>, &'static str);

    impl Scribe {
        fn say(&self, what: String) {
            self.0.lock().unwrap().commands.push(format!("{} {what}", self.1));
        }
    }

    impl PlayerEngine for Scribe {
        fn load(&mut self, req: LoadRequest) {
            self.say(format!("load {} {}", req.start_ms, req.autoplay));
        }
        fn play(&mut self) {
            self.say("play".into());
        }
        fn pause(&mut self) {
            self.say("pause".into());
        }
        fn seek(&mut self, position_ms: u64) {
            self.say(format!("seek {position_ms}"));
        }
        fn set_rate(&mut self, rate: f32) -> bool {
            self.say(format!("rate {rate}"));
            true
        }
        fn select_audio(&mut self, _ordinal: usize) -> bool {
            true
        }
        fn set_video_rect(&mut self, _rect: Option<Rect>) {}
        fn unload(&mut self) {
            self.say("unload".into());
        }
        fn events(&mut self) -> Vec<EngineEvent> {
            std::mem::take(&mut self.0.lock().unwrap().events)
        }
        fn position_ms(&self) -> u64 {
            7
        }
        fn stats(&self) -> EngineStats {
            EngineStats { player: self.1.into(), ..EngineStats::default() }
        }
    }

    impl Own for Scribe {
        fn released(&mut self) -> bool {
            self.0.lock().unwrap().released
        }
    }

    fn film(own: bool) -> LoadRequest {
        let req = LoadRequest::new("http://tv.test/film.mkv", MediaKind::File);
        LoadRequest { own_player: own.then(OwnPlayer::default), ..req }
    }

    fn both() -> (Players, Arc<Mutex<Told>>) {
        let told = Arc::new(Mutex::new(Told::default()));
        let (tv, own) = (Scribe(told.clone(), "tv"), Scribe(told.clone(), "own"));
        (Players::new(Box::new(tv), move || Box::new(own.clone()), || true), told)
    }

    fn commands(told: &Mutex<Told>) -> Vec<String> {
        std::mem::take(&mut told.lock().unwrap().commands)
    }

    #[test]
    fn each_film_goes_to_the_player_asked_for() {
        let (mut players, told) = both();
        players.load(film(false));
        players.play();
        assert_eq!(
            (commands(&told), players.stats().player.as_str()),
            (vec!["tv load 0 true".into(), "tv play".into()], "tv")
        );
        players.load(film(true));
        players.seek(1000);
        assert_eq!(commands(&told), ["tv unload", "own load 0 true", "own seek 1000"]);
        assert_eq!(players.stats().player, "own");
        assert!(!players.queue_next(None) && !players.swap(None));
        // One on a drive has no address of the server's.
        let drive = LoadRequest { url: "file:///media/film.mkv".into(), ..film(true) };
        told.lock().unwrap().released = true;
        players.load(drive);
        assert_eq!(commands(&told), ["own unload", "tv load 0 true"]);
    }

    #[test]
    fn the_tvs_player_waits_until_the_decoder_is_free() {
        let (mut players, told) = both();
        players.load(film(true));
        commands(&told);
        players.load(LoadRequest { start_ms: 5000, ..film(false) });
        assert_eq!((commands(&told), players.position_ms()), (vec!["own unload".into()], 5000));
        // What is asked for meanwhile is what it opens with.
        players.pause();
        players.seek(9000);
        assert!(players.set_rate(1.5) && !players.select_audio(1));
        assert!(players.events().is_empty() && commands(&told).is_empty());
        told.lock().unwrap().released = true;
        players.events();
        assert_eq!(commands(&told), ["tv load 9000 false", "tv rate 1.5"]);
        players.play();
        assert_eq!(commands(&told), ["tv play"]);
    }

    #[test]
    fn a_film_that_waits_goes_with_the_player() {
        let (mut players, told) = both();
        players.load(film(true));
        players.load(film(false));
        players.unload();
        told.lock().unwrap().released = true;
        commands(&told);
        players.events();
        assert!(commands(&told).is_empty());
    }
}

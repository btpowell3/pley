//! `SimEngine`: the player engine of the simulator and the tests. It shows
//! no picture (the screen draws a dark frame); its clock runs
//! while it plays, and it honors seeks, the rate, buffering and ends, so
//! everything above the engine behaves as on the TV. A [`SimHandle`] lets a
//! test (or the simulator's key script) make it wait, stand still without a
//! word, fail, end, drop frames or report its buffer. In the simulator (on
//! the app's clock) it reads a live channel's stream.ts from the app's relay
//! as the TV's player would, and throws it away.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use pley_base::Rect;
use pley_core::media::{AudioTrack, EngineEvent, EngineStats, LoadRequest, MediaKind, PlayerEngine};
use pley_core::model::DynamicRange;

/// How long a source takes to open, by default.
pub const SIM_LOAD_MS: i64 = 300;

/// The time a [`SimEngine`] runs on, in ms: the app's clock, or one a test moves.
#[derive(Clone)]
pub struct SimClock(Option<Arc<AtomicI64>>);

impl SimClock {
    /// The app's clock ([`crate::now_ms`]).
    pub fn system() -> SimClock {
        SimClock(None)
    }

    /// A clock at 0 that moves only when told.
    pub fn manual() -> SimClock {
        SimClock(Some(Arc::new(AtomicI64::new(0))))
    }

    /// The time now.
    pub fn now(&self) -> i64 {
        match &self.0 {
            Some(t) => t.load(Ordering::SeqCst),
            None => crate::now_ms(),
        }
    }

    /// Sets a manual clock (no effect on the system's).
    pub fn set(&self, ms: i64) {
        if let Some(t) = &self.0 {
            t.store(ms, Ordering::SeqCst);
        }
    }

    /// Moves a manual clock on.
    pub fn advance(&self, ms: i64) {
        if let Some(t) = &self.0 {
            t.fetch_add(ms, Ordering::SeqCst);
        }
    }
}

struct Sim {
    commands: Vec<String>,
    loads: Vec<LoadRequest>,
    source: Option<LoadRequest>,
    /// When the source opens; none once it has.
    opens_at: Option<i64>,
    open: bool,
    load_ms: i64,
    duration_ms: Option<u64>,
    /// The position at `base_at`, from which it moves at `rate` while playing.
    base_ms: f64,
    base_at: i64,
    rate: f32,
    can_rate: bool,
    /// The codecs whose sound goes to a receiver as it is, which plays at 1 alone, as on an Xbox.
    passes: Vec<String>,
    /// The codec of the sound that plays, where it is known.
    sound: Option<String>,
    /// The sound's delay, when it can delay it ([`PlayerEngine::set_audio_delay`]).
    delay: Option<i32>,
    /// It keeps the last picture between streams ([`PlayerEngine::keeps_picture`]).
    keeps_picture: bool,
    /// It goes from one stream to another as it plays ([`PlayerEngine::swap`]), and to which.
    can_swap: bool,
    swap: Option<LoadRequest>,
    /// How fast it says its downloads come in.
    download_kbps: Option<f64>,
    /// It goes on into a source given ahead ([`PlayerEngine::queue_next`]); LG's engine can't.
    can_queue: bool,
    /// What plays once the source ends.
    next: Option<LoadRequest>,
    playing: bool,
    want_play: bool,
    waiting: bool,
    wait_until: Option<i64>,
    /// It stands still without a word, whatever it loads.
    still: bool,
    /// It says where it is ([`PlayerEngine::reported_ms`]).
    reports: bool,
    ended: bool,
    events: VecDeque<EngineEvent>,
    tracks: Vec<AudioTrack>,
    /// What it says of a picture ([`PlayerEngine::has_video`]); none: a picture when the source
    /// has video facts, else not known.
    has_video: Option<bool>,
    switched: Vec<usize>,
    frames: Option<(u64, u64)>,
    longest_drop: Option<u64>,
    rect: Option<Rect>,
    /// Times the network's speed was asked for.
    network_asks: usize,
}

impl Sim {
    /// Whether the sound that plays goes to a receiver as it is.
    fn passes_sound(&self) -> bool {
        self.sound.as_ref().is_some_and(|s| self.passes.contains(s))
    }

    fn position(&self, now: i64) -> f64 {
        if !self.open {
            return self.base_ms;
        }
        let moving = self.playing && !self.waiting && !self.still && !self.ended;
        let at = if moving { self.base_ms + (now - self.base_at) as f64 * self.rate as f64 } else { self.base_ms };
        match self.duration_ms {
            Some(d) => at.min(d as f64),
            None => at,
        }
    }

    fn rebase(&mut self, now: i64) {
        self.base_ms = self.position(now);
        self.base_at = now;
    }

    fn advance(&mut self, now: i64) {
        if let Some(at) = self.opens_at.filter(|at| now >= *at) {
            self.opens_at = None;
            self.open = true;
            self.base_at = at;
            let duration = self.duration_ms;
            self.events.push_back(EngineEvent::Loaded { duration_ms: duration });
            self.describe();
            if self.rate != 1.0 && self.passes_sound() {
                self.rate = 1.0;
                self.events.push_back(EngineEvent::KeepsSpeed);
            }
            self.events.push_back(EngineEvent::FirstPicture);
            self.playing = self.want_play;
            self.events.push_back(if self.playing { EngineEvent::Playing } else { EngineEvent::Paused });
        }
        if let Some(until) = self.wait_until.filter(|u| now >= *u) {
            self.wait_until = None;
            self.base_at = until;
            self.waiting = false;
            self.events.push_back(EngineEvent::Waiting(false));
        }
        if self.open
            && let Some(at) = self.swap.as_ref().map(|s| s.start_ms)
            && self.position(now) >= at as f64
        {
            self.source = self.swap.take();
            self.sound = self.source.as_ref().and_then(|s| s.audio.as_ref()).map(|a| a.codec.clone());
            self.events.push_back(EngineEvent::Next);
            self.events.push_back(EngineEvent::Loaded { duration_ms: self.duration_ms });
            self.describe();
        }
        if self.open
            && !self.ended
            && let Some(d) = self.duration_ms
            && self.position(now) >= d as f64
        {
            self.finish(now);
        }
    }

    /// The source ends: what was given ahead plays on from its start, else nothing does.
    fn finish(&mut self, now: i64) {
        self.rebase(now);
        let Some(next) = self.next.take() else {
            self.ended = true;
            self.playing = false;
            self.events.push_back(EngineEvent::Ended);
            return;
        };
        self.commands.push(format!("next {}", next.url));
        self.base_ms = next.start_ms as f64;
        self.duration_ms = next.duration_hint_ms;
        self.source = Some(next);
        self.events.push_back(EngineEvent::Next);
    }

    /// The source's tracks and picture, as it opens.
    fn describe(&mut self) {
        if !self.tracks.is_empty() {
            self.events.push_back(EngineEvent::AudioTracks(self.tracks.clone()));
        }
        if let Some(v) = self.source.as_ref().and_then(|s| s.video.clone()) {
            self.events.push_back(EngineEvent::VideoInfo {
                width: v.width,
                height: v.height,
                fps: v.frame_rate.map(|f| f as f32),
                dynamic_range: v.dynamic_range,
            });
        }
    }
}

/// A handle on a [`SimEngine`] for whoever drives it from outside.
#[derive(Clone)]
pub struct SimHandle {
    sim: Arc<Mutex<Sim>>,
    clock: SimClock,
}

/// The engine of the simulator and the tests.
pub struct SimEngine {
    sim: Arc<Mutex<Sim>>,
    clock: SimClock,
    /// Stops the reading of a stream.ts.
    reading: Option<Arc<AtomicBool>>,
}

impl SimEngine {
    /// An engine on `clock`, with its handle.
    pub fn new(clock: SimClock) -> (SimEngine, SimHandle) {
        let sim = Arc::new(Mutex::new(Sim {
            commands: Vec::new(),
            loads: Vec::new(),
            source: None,
            opens_at: None,
            open: false,
            load_ms: SIM_LOAD_MS,
            duration_ms: None,
            base_ms: 0.0,
            base_at: 0,
            rate: 1.0,
            can_rate: true,
            passes: Vec::new(),
            sound: None,
            delay: None,
            keeps_picture: false,
            can_swap: false,
            swap: None,
            download_kbps: None,
            can_queue: false,
            next: None,
            playing: false,
            want_play: false,
            waiting: false,
            wait_until: None,
            still: false,
            reports: true,
            ended: false,
            events: VecDeque::new(),
            tracks: Vec::new(),
            has_video: None,
            switched: Vec::new(),
            frames: None,
            longest_drop: None,
            rect: None,
            network_asks: 0,
        }));
        (SimEngine { sim: sim.clone(), clock: clock.clone(), reading: None }, SimHandle { sim, clock })
    }

    fn sim(&self) -> MutexGuard<'_, Sim> {
        self.sim.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Reads a live channel's stream.ts as the TV's player does, in the simulator only (tests
    /// read it themselves); stops what it read before.
    fn read_stream(&mut self, req: Option<&LoadRequest>) {
        if let Some(stop) = self.reading.take() {
            stop.store(true, Ordering::SeqCst);
        }
        let Some(req) = req.filter(|r| r.kind == MediaKind::LiveTs && self.clock.0.is_none()) else { return };
        let stop = Arc::new(AtomicBool::new(false));
        self.reading = Some(stop.clone());
        let url = req.url.clone();
        let _ = std::thread::Builder::new().name("pley-sim-stream".into()).spawn(move || read_ts(&url, &stop));
    }
}

impl Drop for SimEngine {
    fn drop(&mut self) {
        self.read_stream(None);
    }
}

/// Reads `url` (plain HTTP) until it ends or `stop`, saying in the log what came (never the
/// address: its path stands in for the token).
fn read_ts(url: &str, stop: &AtomicBool) {
    let Some(rest) = url.strip_prefix("http://") else { return };
    let Some(slash) = rest.find('/') else { return };
    let (host, path) = rest.split_at(slash);
    let Ok(mut conn) = TcpStream::connect(host) else {
        log::info!("sim: the player can't reach the stream.ts");
        return;
    };
    let _ = conn.set_read_timeout(Some(Duration::from_secs(1)));
    if conn.write_all(format!("GET {path} HTTP/1.1\r\nHost: {host}\r\n\r\n").as_bytes()).is_err() {
        return;
    }
    let mut buf = vec![0u8; 64 * 1024];
    let mut total = 0usize;
    while !stop.load(Ordering::SeqCst) {
        match conn.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                if total == 0 {
                    let status = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_string();
                    log::info!("sim: the player reads the stream.ts: {status}");
                }
                total += n;
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    log::info!("sim: the player let go of the stream.ts after {} KB", total / 1024);
}

impl PlayerEngine for SimEngine {
    fn load(&mut self, req: LoadRequest) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.commands.push(format!("load {:?} {}", req.kind, req.start_ms));
        s.loads.push(req.clone());
        s.opens_at = Some(now + s.load_ms);
        s.open = false;
        s.base_ms = req.start_ms as f64;
        s.base_at = now;
        s.duration_ms = if req.kind.is_live() { None } else { req.duration_hint_ms };
        s.want_play = req.autoplay;
        s.playing = false;
        s.waiting = false;
        s.wait_until = None;
        s.ended = false;
        s.next = None;
        s.events.clear();
        s.swap = None;
        s.sound = req.audio.as_ref().map(|a| a.codec.clone());
        s.source = Some(req.clone());
        drop(s);
        self.read_stream(Some(&req));
    }

    fn play(&mut self) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.commands.push("play".into());
        s.want_play = true;
        if s.open && !s.playing && !s.ended {
            s.rebase(now);
            s.playing = true;
            s.events.push_back(EngineEvent::Playing);
        }
    }

    fn pause(&mut self) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.commands.push("pause".into());
        s.want_play = false;
        if s.open && s.playing {
            s.rebase(now);
            s.playing = false;
            s.events.push_back(EngineEvent::Paused);
        }
    }

    fn seek(&mut self, position_ms: u64) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.commands.push(format!("seek {position_ms}"));
        s.swap = None;
        s.base_ms = position_ms as f64;
        s.base_at = now;
        if s.ended {
            s.ended = false;
            s.playing = s.want_play;
        }
    }

    fn set_rate(&mut self, rate: f32) -> bool {
        let now = self.clock.now();
        let mut s = self.sim();
        s.commands.push(format!("rate {rate}"));
        // What a source's sound is, the engine knows once it is open.
        if !s.can_rate || (rate != 1.0 && s.open && s.passes_sound()) {
            return false;
        }
        s.rebase(now);
        s.rate = rate;
        true
    }

    fn speeds_passed_sound(&self) -> bool {
        self.sim().passes.is_empty()
    }

    fn select_audio(&mut self, ordinal: usize) -> bool {
        let mut s = self.sim();
        s.commands.push(format!("audio {ordinal}"));
        s.switched.push(ordinal);
        let track = s.tracks.iter().find(|t| t.ordinal == ordinal).cloned();
        if let Some(codec) = track.as_ref().and_then(|t| t.codec.clone()) {
            s.sound = Some(codec);
        }
        s.tracks.is_empty() || track.is_some()
    }

    fn set_video_rect(&mut self, rect: Option<Rect>) {
        let mut s = self.sim();
        s.commands.push(format!("rect {rect:?}"));
        s.rect = rect;
    }

    fn unload(&mut self) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.commands.push("unload".into());
        s.rebase(now);
        s.source = None;
        s.swap = None;
        s.next = None;
        s.opens_at = None;
        s.open = false;
        s.playing = false;
        s.events.clear();
        drop(s);
        self.read_stream(None);
    }

    fn set_audio_delay(&mut self, ms: i32) -> bool {
        let mut s = self.sim();
        if s.delay.is_none() {
            return false;
        }
        s.commands.push(format!("delay {ms}"));
        s.delay = Some(ms);
        true
    }

    fn keeps_picture(&self) -> bool {
        self.sim().keeps_picture
    }

    fn swap(&mut self, next: Option<LoadRequest>) -> bool {
        let mut s = self.sim();
        let passed =
            |n: &LoadRequest| s.passes_sound() || n.audio.as_ref().is_some_and(|a| s.passes.contains(&a.codec));
        if !s.can_swap || next.as_ref().is_some_and(passed) {
            return false;
        }
        match &next {
            Some(n) => s.commands.push(format!("swap {:?} {}", n.kind, n.start_ms)),
            None => s.commands.push("swap none".into()),
        }
        s.swap = next;
        true
    }

    fn download_kbps(&self) -> Option<f64> {
        self.sim().download_kbps
    }

    fn queue_next(&mut self, next: Option<LoadRequest>) -> bool {
        let mut s = self.sim();
        if !s.can_queue {
            return false;
        }
        if next.is_some() || s.next.is_some() {
            s.commands.push(next.as_ref().map_or("queue none".into(), |n| format!("queue {}", n.url)));
        }
        s.next = next;
        true
    }

    fn events(&mut self) -> Vec<EngineEvent> {
        let now = self.clock.now();
        let mut s = self.sim();
        s.advance(now);
        s.events.drain(..).collect()
    }

    fn position_ms(&self) -> u64 {
        let now = self.clock.now();
        self.sim().position(now).max(0.0) as u64
    }

    fn reported_ms(&self) -> Option<u64> {
        let now = self.clock.now();
        let s = self.sim();
        s.reports.then(|| s.position(now).max(0.0) as u64)
    }

    fn stats(&self) -> EngineStats {
        let s = self.sim();
        let video = s.source.as_ref().and_then(|r| r.video.clone());
        EngineStats {
            player: "Simulator".into(),
            width: video.as_ref().map(|v| v.width).filter(|w| *w > 0),
            height: video.as_ref().map(|v| v.height).filter(|h| *h > 0),
            video_codec: video.as_ref().map(|v| v.codec.clone()),
            fps: video.as_ref().and_then(|v| v.frame_rate).map(|f| f as f32),
            dynamic_range: video
                .as_ref()
                .map(|v| v.dynamic_range)
                .filter(|r| *r != DynamicRange::Sdr)
                .map(|r| r.as_str().to_string()),
            dropped_frames: s.frames.map(|f| f.0),
            total_frames: s.frames.map(|f| f.1),
            longest_drop: s.longest_drop,
            ..EngineStats::default()
        }
    }

    fn network_bps(&self) -> Option<u64> {
        self.sim().network_asks += 1;
        None
    }

    fn has_video(&self) -> Option<bool> {
        let s = self.sim();
        if !s.open {
            return None;
        }
        s.has_video.or_else(|| s.source.as_ref().and_then(|r| r.video.as_ref()).map(|_| true))
    }
}

impl SimHandle {
    fn sim(&self) -> MutexGuard<'_, Sim> {
        self.sim.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Every command, in words (`load Hls 600000`, `seek 1000`, `audio 1`…).
    pub fn commands(&self) -> Vec<String> {
        self.sim().commands.clone()
    }

    /// Every source loaded, in order.
    pub fn loads(&self) -> Vec<LoadRequest> {
        self.sim().loads.clone()
    }

    /// The audio tracks switched to.
    pub fn switched(&self) -> Vec<usize> {
        self.sim().switched.clone()
    }

    /// Where it plays.
    pub fn position(&self) -> u64 {
        let now = self.clock.now();
        self.sim().position(now).max(0.0) as u64
    }

    /// Whether it plays (not paused, waiting or ended).
    pub fn playing(&self) -> bool {
        let s = self.sim();
        s.open && s.playing && !s.waiting && !s.ended
    }

    /// The picture's place.
    pub fn rect(&self) -> Option<Rect> {
        self.sim().rect
    }

    /// How long a load takes from now on.
    pub fn set_load_ms(&self, ms: i64) {
        self.sim().load_ms = ms.max(0);
    }

    /// The audio tracks it lists when a source opens.
    pub fn set_tracks(&self, tracks: Vec<AudioTrack>) {
        self.sim().tracks = tracks;
    }

    /// What it says of a source's picture once open: `Some(false)` lists sound and no video, none
    /// goes by the source's video facts.
    pub fn set_has_video(&self, has_video: Option<bool>) {
        self.sim().has_video = has_video;
    }

    /// Whether it plays at other speeds.
    pub fn set_can_rate(&self, can: bool) {
        self.sim().can_rate = can;
    }

    /// The sound of `codecs` goes to a receiver as it is, at normal speed alone.
    pub fn set_passes(&self, codecs: &[&str]) {
        self.sim().passes = codecs.iter().map(|c| c.to_string()).collect();
    }

    /// The sound of what opened turns out to play at normal speed alone.
    pub fn keeps_speed(&self) {
        self.sim().events.push_back(EngineEvent::KeepsSpeed);
    }

    /// Whether it goes on into a source given ahead, as Xbox's engine does and LG's can't.
    pub fn set_can_queue(&self, can: bool) {
        self.sim().can_queue = can;
    }

    /// Its dropped and total frames (none: it can't tell, as LG's pipeline).
    pub fn set_frames(&self, frames: Option<(u64, u64)>) {
        self.sim().frames = frames;
    }

    /// The most frames it dropped in a row (none: it can't tell).
    pub fn set_longest_drop(&self, frames: Option<u64>) {
        self.sim().longest_drop = frames;
    }

    /// Whether it can play the sound later or earlier than the picture (it can't, as LG's
    /// pipeline).
    pub fn set_can_delay(&self, can: bool) {
        self.sim().delay = can.then_some(0);
    }

    /// The sound's delay, when it can delay it.
    pub fn delay(&self) -> Option<i32> {
        self.sim().delay
    }

    /// Whether it keeps the last picture between streams (it goes black, as LG's pipeline).
    pub fn set_keeps_picture(&self, keeps: bool) {
        self.sim().keeps_picture = keeps;
    }

    /// Whether it goes from one stream to another as it plays (it can't, as LG's pipeline).
    pub fn set_can_swap(&self, can: bool) {
        self.sim().can_swap = can;
    }

    /// The source it plays, by its address.
    pub fn source(&self) -> Option<String> {
        self.sim().source.as_ref().map(|s| s.url.clone())
    }

    /// How fast it says its downloads come in, in kbps.
    pub fn set_download_kbps(&self, kbps: Option<f64>) {
        self.sim().download_kbps = kbps;
    }

    /// Times the network's speed was asked for (LG's reads a file each time, at most once a second).
    pub fn network_asks(&self) -> usize {
        self.sim().network_asks
    }

    /// Waits for data (`true`) until told otherwise, or plays on (`false`).
    pub fn wait(&self, waiting: bool) {
        let now = self.clock.now();
        let mut s = self.sim();
        if s.waiting == waiting {
            return;
        }
        s.rebase(now);
        s.waiting = waiting;
        s.wait_until = None;
        s.events.push_back(EngineEvent::Waiting(waiting));
    }

    /// Waits for data for `ms`, then plays on.
    pub fn stall(&self, ms: i64) {
        self.wait(true);
        let now = self.clock.now();
        self.sim().wait_until = Some(now + ms);
    }

    /// Stands still (`true`) without saying it waits, fails or ends, as a pipeline that stalls
    /// and says nothing, whatever it loads from then on; or plays on (`false`).
    pub fn stand_still(&self, still: bool) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.rebase(now);
        s.still = still;
    }

    /// Whether it says where it is, whatever it loads from then on: a pipeline may play and
    /// never say.
    pub fn set_reports(&self, reports: bool) {
        self.sim().reports = reports;
    }

    /// Says how far ahead of the position it has loaded.
    pub fn buffered(&self, ahead_ms: u64) {
        self.sim().events.push_back(EngineEvent::Buffered { ahead_ms });
    }

    /// Fails with `code` (as `MediaError`: 2 network, 3 decode, 4 not supported;
    /// or an HTTP status) and stands still, as a pipeline that gave up.
    pub fn fail(&self, code: i32, message: &str) {
        let now = self.clock.now();
        let mut s = self.sim();
        let before = !s.open;
        s.rebase(now);
        s.playing = false;
        s.events.push_back(EngineEvent::Error { code, message: message.into(), before_first_picture: before });
    }

    /// Reaches the end now.
    pub fn end(&self) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.rebase(now);
        if let Some(d) = s.duration_ms {
            s.base_ms = d as f64;
        }
        s.base_at = now;
        s.finish(now);
    }

    /// Jumps to `ms` as if it had played there (tests).
    pub fn set_position(&self, ms: u64) {
        let now = self.clock.now();
        let mut s = self.sim();
        s.base_ms = ms as f64;
        s.base_at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_core::media::MediaKind;

    #[test]
    fn opens_plays_seeks_waits_and_ends() {
        let clock = SimClock::manual();
        let (mut e, h) = SimEngine::new(clock.clone());
        h.set_tracks(vec![AudioTrack { ordinal: 0, language: Some("eng".into()), ..AudioTrack::default() }]);
        let mut req = LoadRequest::new("http://x/a.mkv", MediaKind::File);
        req.start_ms = 10_000;
        req.duration_hint_ms = Some(20_000);
        e.load(req);
        assert!(e.events().is_empty());
        clock.advance(SIM_LOAD_MS);
        let first = e.events();
        assert!(matches!(first[0], EngineEvent::Loaded { duration_ms: Some(20_000) }));
        assert!(first.contains(&EngineEvent::FirstPicture));
        assert_eq!(first.last(), Some(&EngineEvent::Playing));
        clock.advance(1_000);
        assert_eq!(e.position_ms(), 11_000);
        e.set_rate(2.0);
        clock.advance(1_000);
        assert_eq!(e.position_ms(), 13_000);
        h.stall(500);
        clock.advance(400);
        assert_eq!(e.position_ms(), 13_000);
        assert_eq!(e.events(), [EngineEvent::Waiting(true)]);
        clock.advance(100);
        assert_eq!(e.events(), [EngineEvent::Waiting(false)]);
        e.seek(19_000);
        clock.advance(1_000);
        assert_eq!(e.events(), [EngineEvent::Ended]);
        assert_eq!(e.position_ms(), 20_000);
    }

    #[test]
    fn goes_on_into_what_was_given_ahead_only_where_it_can() {
        let source = |name: &str| {
            let mut req = LoadRequest::new(format!("http://x/{name}"), MediaKind::File);
            req.duration_hint_ms = Some(5_000);
            req
        };
        let clock = SimClock::manual();
        let (mut e, h) = SimEngine::new(clock.clone());
        e.load(source("a"));
        assert!(!e.queue_next(None) && !e.queue_next(Some(source("b"))), "LG's engine can't");
        h.set_can_queue(true);
        assert!(e.queue_next(None) && e.queue_next(Some(source("b"))));
        clock.advance(SIM_LOAD_MS);
        e.events();
        clock.advance(5_000);
        assert_eq!(e.events(), [EngineEvent::Next]);
        assert_eq!((e.position_ms(), h.playing()), (0, true));
        clock.advance(1_000);
        assert_eq!(e.position_ms(), 1_000);
        // Taken back, the source ends as any does.
        assert!(e.queue_next(Some(source("c"))) && e.queue_next(None));
        clock.advance(4_000);
        assert_eq!(e.events(), [EngineEvent::Ended]);
        assert_eq!(
            h.commands(),
            ["load File 0", "queue http://x/b", "next http://x/b", "queue http://x/c", "queue none"]
        );
    }
}

//! The app's own player as the controller sees it: commands go to the player's thread, and what it
//! came to is read back. The exported windows live here, on the controller's thread, which is the
//! window's. A pipeline takes a moment to go, which the interface never waits for: a screen that
//! is left leaves its windows to [`sweep`].

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pley_base::{Rect, Waker};
use pley_core::Http;
use pley_core::media::{EngineEvent, EngineStats, LoadRequest, PlayerEngine};
use pley_platform::VideoWindow;

use super::crash::Starts;
use super::events::Said;
use super::pictures::{Layers, two_layers};
use super::player::{Command, Maker, Player, View, millis, ticks};
use crate::sdl::ExportedWindow;
use crate::ums::machine::fit;

/// What the engine is set up with.
pub struct OwnConfig {
    /// The id SAM launched the app with.
    pub app_id: String,
    pub http: Http,
    /// Device pixels per dp on the interface plane.
    pub scale: f32,
    pub starts: Starts,
}

/// What the player's thread hears.
enum Message {
    Command(Command),
    Said(u64, Said),
    /// Something was read.
    Read,
    Quit,
}

/// How long the player's thread waits with nothing to play: a command wakes it.
const IDLE: Duration = Duration::from_secs(60);

/// The engine.
pub struct OwnEngine {
    to: Sender<Message>,
    /// The player's thread holds the other end until it is over.
    over: Option<Receiver<()>>,
    view: Arc<Mutex<View>>,
    /// By the film they were made for.
    windows: HashMap<u64, ExportedWindow>,
    /// Films told to play whose pipeline isn't gone.
    open: Vec<u64>,
    serial: u64,
    jump: u64,
    /// What plays, kept to open it again once parked.
    playing: Option<LoadRequest>,
    size: Option<(u32, u32)>,
    rect: Option<Rect>,
    scale: f32,
}

impl OwnEngine {
    /// The engine on LG's pipeline. Made on the thread that runs the controller.
    pub fn new(waker: Waker, cfg: OwnConfig) -> OwnEngine {
        let app_id = cfg.app_id;
        let maker: Maker = Box::new(move |plan, said| super::pipe::open(&app_id, plan, said));
        OwnEngine::with(waker, cfg.http, maker, two_layers, Some(cfg.starts), cfg.scale)
    }

    fn with(waker: Waker, http: Http, maker: Maker, layers: Layers, starts: Option<Starts>, scale: f32) -> OwnEngine {
        let (to, from) = mpsc::channel();
        let view = Arc::new(Mutex::new(View::new()));
        // Reading says so for every sample: one word of it at a time is enough.
        let read = Arc::new(AtomicBool::new(false));
        let heard = {
            let (to, read) = (to.clone(), read.clone());
            Arc::new(move |serial, said: Option<Said>| {
                let message = match said {
                    Some(said) => Message::Said(serial, said),
                    None if read.swap(true, Ordering::SeqCst) => return,
                    None => Message::Read,
                };
                let _ = to.send(message);
            })
        };
        let seen = view.clone();
        let wake = waker.clone();
        let play = move || {
            let mut player = Player::new(http, maker, layers, seen, heard, Arc::new(move || waker.wake()), starts);
            let mut wait = IDLE;
            loop {
                let mut next = match from.recv_timeout(wait) {
                    Ok(message) => Some(message),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                while let Some(message) = next {
                    let now = Instant::now();
                    match message {
                        Message::Command(command) => player.command(command, now),
                        Message::Said(serial, said) => player.said(serial, said, now),
                        Message::Read => read.store(false, Ordering::SeqCst),
                        Message::Quit => {
                            player.command(Command::Unload, now);
                            return;
                        }
                    }
                    next = from.try_recv().ok();
                }
                wait = player.look(Instant::now()).unwrap_or(IDLE);
            }
        };
        let (running, over) = mpsc::channel::<()>();
        let run = move || {
            play();
            drop(running);
            wake.wake();
        };
        if let Err(e) = thread::Builder::new().name("pley-own".into()).spawn(run) {
            crate::log::line(&format!("starfish: no thread to play on: {e}"));
        }
        OwnEngine {
            to,
            over: Some(over),
            view,
            windows: HashMap::new(),
            open: Vec::new(),
            serial: 0,
            jump: 0,
            playing: None,
            size: None,
            rect: None,
            scale,
        }
    }

    fn view(&self) -> MutexGuard<'_, View> {
        self.view.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, command: Command) {
        let _ = self.to.send(Message::Command(command));
    }

    /// Whether every pipeline is gone, and with it the decoder.
    pub fn released(&mut self) -> bool {
        self.sweep();
        self.open.is_empty()
    }

    /// Lets the windows go whose pipelines are gone.
    fn sweep(&mut self) {
        let released = std::mem::take(&mut self.view().released);
        for serial in released {
            self.windows.remove(&serial);
            self.open.retain(|open| *open != serial);
        }
    }

    fn place(&mut self) {
        let area = self.rect.map_or(crate::sdl::video::FULL, |r| {
            Rect::new(r.x * self.scale, r.y * self.scale, r.w * self.scale, r.h * self.scale)
        });
        let (source, dest) = match self.size {
            Some((w, h)) => (Rect::new(0.0, 0.0, w as f32, h as f32), fit(area, w as f32 / h as f32)),
            None => (crate::sdl::video::FULL, area),
        };
        if let Some(window) = self.windows.get_mut(&self.serial) {
            window.place(Some(source), Some(dest));
        }
    }

    /// Another window for the film, whose pipeline is opened again.
    fn renew_window(&mut self) {
        let mut window = ExportedWindow::default();
        let id = window.create();
        self.windows.insert(self.serial, window);
        self.place();
        self.tell(Command::Window { serial: self.serial, window: id });
    }

    /// Opens what was parked again: at `at`, or where it was.
    fn wake(&mut self, at: Option<u64>, play: bool) -> bool {
        let Some(parked) = self.view().parked.take() else { return false };
        let Some(mut req) = self.playing.take() else { return false };
        (req.start_ms, req.autoplay) = (at.unwrap_or(millis(parked)), play);
        self.load(req);
        true
    }
}

impl PlayerEngine for OwnEngine {
    fn load(&mut self, req: LoadRequest) {
        self.serial += 1;
        self.jump = 0;
        let mut window = ExportedWindow::default();
        let id = window.create();
        if id.is_none() {
            crate::log::line("starfish: no exported window: the picture may not show");
        }
        self.windows.insert(self.serial, window);
        self.open.push(self.serial);
        {
            let mut view = self.view();
            view.renew(self.serial);
            view.stand(ticks(req.start_ms));
        }
        self.size = req.video.as_ref().map(|v| (v.width, v.height)).filter(|(w, h)| *w > 0 && *h > 0);
        self.place();
        self.playing = Some(req.clone());
        self.tell(Command::Load { serial: self.serial, req: Box::new(req), window: id });
    }

    fn play(&mut self) {
        if !self.wake(None, true) {
            self.tell(Command::Play);
        }
    }

    fn pause(&mut self) {
        self.tell(Command::Pause);
    }

    fn seek(&mut self, position_ms: u64) {
        if self.wake(Some(position_ms), false) {
            return;
        }
        self.jump += 1;
        let (to, jump) = (ticks(position_ms), self.jump);
        {
            let mut view = self.view();
            view.jump = jump;
            view.stand(to);
        }
        self.tell(Command::Seek { to, jump });
    }

    /// The receiver takes the sound at its own speed alone.
    fn set_rate(&mut self, rate: f32) -> bool {
        rate == 1.0
    }

    fn speeds_passed_sound(&self) -> bool {
        false
    }

    /// Another track is another film to open; the controller asks for that.
    fn select_audio(&mut self, ordinal: usize) -> bool {
        self.playing.as_ref().is_some_and(|req| req.audio_ordinal == Some(ordinal))
    }

    fn set_video_rect(&mut self, rect: Option<Rect>) {
        self.rect = rect;
        self.place();
    }

    fn unload(&mut self) {
        self.playing = None;
        if self.open.is_empty() {
            return;
        }
        self.serial += 1;
        self.view().renew(self.serial);
        self.tell(Command::Unload);
    }

    fn events(&mut self) -> Vec<EngineEvent> {
        self.sweep();
        let (events, asked, window_due) = {
            let mut view = self.view();
            (std::mem::take(&mut view.events), view.asked.take(), std::mem::take(&mut view.window_due))
        };
        if window_due {
            self.renew_window();
        }
        if let Some(play) = asked {
            self.wake(None, play);
        }
        for event in &events {
            if let EngineEvent::VideoInfo { width, height, .. } = event
                && *width > 0
                && *height > 0
                && self.size != Some((*width, *height))
            {
                self.size = Some((*width, *height));
                self.place();
            }
        }
        events
    }

    fn position_ms(&self) -> u64 {
        millis(self.view().position())
    }

    fn reported_ms(&self) -> Option<u64> {
        self.view().reported.map(millis)
    }

    fn stats(&self) -> EngineStats {
        self.view().stats.clone()
    }

    fn has_video(&self) -> Option<bool> {
        Some(true)
    }

    fn download_kbps(&self) -> Option<f64> {
        self.view().kbps
    }
}

impl Drop for OwnEngine {
    fn drop(&mut self) {
        let _ = self.to.send(Message::Quit);
        if let Some(over) = self.over.take() {
            let windows = std::mem::take(&mut self.windows);
            // Without the list, the thread that has the windows is over too.
            let _ = LEFT.try_with(|left| left.borrow_mut().push(Left { over, windows }));
        }
    }
}

/// What a player that was left still holds: its pipeline, going on its own thread.
struct Left {
    over: Receiver<()>,
    #[expect(dead_code, reason = "they go when this does")]
    windows: HashMap<u64, ExportedWindow>,
}

thread_local! {
    static LEFT: RefCell<Vec<Left>> = const { RefCell::new(Vec::new()) };
}

/// Lets the windows go of players that were left and are over. The window's thread calls it each
/// time it comes round; true when nothing is left of any.
pub fn sweep() -> bool {
    LEFT.try_with(|left| {
        let mut left = left.borrow_mut();
        left.retain(|player| player.over.try_recv() == Err(TryRecvError::Empty));
        left.is_empty()
    })
    .unwrap_or(true)
}

/// The app ends: gives the pipelines the time to go first, `most` altogether.
pub fn finish(most: Duration) {
    let until = Instant::now() + most;
    let left = LEFT.try_with(|left| std::mem::take(&mut *left.borrow_mut())).unwrap_or_default();
    for player in left {
        let _ = player.over.recv_timeout(until.saturating_duration_since(Instant::now()));
    }
}

#[cfg(test)]
mod tests {
    use pley_core::OwnPlayer;
    use pley_core::media::MediaKind;

    use super::super::player::tests::{Server, Told, film, maker};
    use super::*;

    fn engine() -> (OwnEngine, Arc<Mutex<Told>>) {
        let told = Arc::new(Mutex::new(Told::default()));
        let http = Server::new(film(8, "A_AC3")).http();
        (OwnEngine::with(Waker::noop(), http, maker(&told), two_layers, None, 1.5), told)
    }

    fn request() -> LoadRequest {
        let own_player = Some(OwnPlayer::default());
        let req = LoadRequest::new("http://tv.test/film.mkv", MediaKind::File);
        LoadRequest { own_player, start_ms: 2000, audio_ordinal: Some(0), ..req }
    }

    fn until(mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "it never came");
            thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn a_film_is_opened_on_the_players_thread_and_let_go_there() {
        let (mut engine, told) = engine();
        assert!(engine.released());
        engine.load(request());
        assert_eq!((engine.position_ms(), engine.reported_ms()), (2000, None));
        until(|| engine.events().iter().any(|e| matches!(e, EngineEvent::Loaded { .. })));
        assert!(!engine.released() && engine.has_video() == Some(true));
        assert!(engine.select_audio(0) && !engine.select_audio(1));
        assert!(engine.set_rate(1.0) && !engine.set_rate(1.5) && !engine.speeds_passed_sound());
        engine.seek(5000);
        assert_eq!(engine.position_ms(), 5000);
        engine.unload();
        until(|| engine.released());
        assert_eq!(told.lock().unwrap().gone, 1);
        assert!(engine.windows.is_empty() && engine.events().is_empty());
    }

    #[test]
    fn a_parked_film_opens_again_with_the_next_command() {
        let (mut engine, told) = engine();
        for play in [true, false] {
            engine.load(request());
            let plans = told.lock().unwrap().plans.len();
            engine.view().parked = Some(ticks(3000));
            if play {
                engine.play()
            } else {
                engine.seek(4000)
            }
            assert_eq!(engine.position_ms(), if play { 3000 } else { 4000 });
            assert_eq!(engine.playing.as_ref().map(|req| req.autoplay), Some(play));
            until(|| told.lock().unwrap().plans.len() > plans);
        }
    }

    #[test]
    fn what_the_player_missed_or_lacks_is_seen_to_with_its_news() {
        let (mut engine, told) = engine();
        engine.load(request());
        until(|| !told.lock().unwrap().plans.is_empty());
        engine.view().window_due = true;
        engine.events();
        assert!(!engine.view().window_due && engine.windows.len() == 1);
        // Parked as play was pressed.
        {
            let mut view = engine.view();
            (view.parked, view.asked) = (Some(ticks(3000)), Some(true));
        }
        engine.events();
        assert_eq!((engine.position_ms(), engine.playing.as_ref().map(|req| req.autoplay)), (3000, Some(true)));
        until(|| told.lock().unwrap().plans.len() == 2);
    }

    #[test]
    fn a_player_that_is_left_goes_on_its_own_thread() {
        let (mut engine, told) = engine();
        engine.load(request());
        until(|| !told.lock().unwrap().plans.is_empty());
        drop(engine);
        until(sweep);
        assert_eq!(told.lock().unwrap().gone, 1);
        finish(Duration::ZERO);
    }
}

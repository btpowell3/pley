//! A headless app for the title, actions and person pages' tests: the shell with this crate's
//! screens and tile actions alone, over a fake TV whose player is pley-player's simulated engine, signed in to the
//! fake server as Alex. Frames run with pley-ui's stub shaper and pictures.

#![allow(dead_code)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use pley_base::{Cmd, DisplayList, Key, KeyEvent, Rect, Waker};
use pley_core::auth::{StoredTokens, TokenAnswerParsed, Tokens};
use pley_core::{FakeDevice, Http, PlayerEngine, Store, Tasks};
use pley_fixtures::{FixtureServer, JournalEntry, Options, ids};
use pley_player::{SimClock, SimEngine};
use pley_shell::{AppState, NavCommand, Registry, Route, Shell};
use pley_ui::testing::{StubImages, StubShaper};
use pley_ui::{FrameInput, Id, InputEvent, Ui, UiState};

/// The app without a window, and the fake server it is signed in to.
pub struct TestApp {
    pub ui: UiState,
    pub list: DisplayList,
    pub images: StubImages,
    pub shell: Shell,
    pub state: AppState,
    pub time: f64,
    pub server: FixtureServer,
}

impl TestApp {
    /// The app signed in to a new fake server as Alex, on Home (or wherever it starts).
    pub fn start() -> TestApp {
        TestApp::start_on(Tasks::new(Waker::noop()))
    }

    /// As [`TestApp::start`], with `threads` for requests: enough that a write isn't held behind
    /// answers the server is slow to give, as when another device or a refresh asked them.
    pub fn start_with_threads(threads: usize) -> TestApp {
        TestApp::start_on(Tasks::with_threads(threads, Waker::noop()))
    }

    fn start_on(tasks: Tasks) -> TestApp {
        let server = FixtureServer::start_with(Options { scan_every: None, ..Options::default() }).unwrap();
        let device =
            Arc::new(FakeDevice::new(|| Box::new(SimEngine::new(SimClock::system()).0) as Box<dyn PlayerEngine>));
        let store = {
            use pley_core::Device;
            Store::open(device.data_dir().join("store")).unwrap()
        };
        let http = Http::network("pleyLG/0.1.0 (webOS 22; test)");
        sign_in(&server, ids::ALEX, &store, &http);
        let mut registry = Registry::new();
        registry.add(pley_item::screen).tile_actions(pley_item::tile_actions);
        let mut state = AppState::new(device, store, http, tasks);
        let mut ui = UiState::new();
        let mut shell = Shell::new(registry);
        let route = state.start_route();
        shell.start(&mut state, &mut ui, route);
        let mut app = TestApp {
            ui,
            list: DisplayList::default(),
            images: StubImages::new(),
            shell,
            state,
            time: pley_base::time::now(),
            server,
        };
        app.frame(Vec::new());
        app
    }

    /// One frame at the app's time with `events`, drawn again while focus or the page settles.
    pub fn frame(&mut self, events: Vec<InputEvent>) {
        let now = self.time;
        let mut input = events;
        self.shell.filter_input(&mut input, now);
        self.shell.update(&mut self.state, &mut self.ui, now);
        for _ in 0..4 {
            let frame = FrameInput { time: now, events: std::mem::take(&mut input) };
            let mut ui = Ui::new(&mut self.ui, &mut self.list, &StubShaper, &mut self.images, 2.0, &frame);
            self.shell.frame(&mut ui, &mut self.state);
            let out = ui.finish();
            let changed = self.shell.finish(&mut self.state, &mut self.ui, now);
            if !(out.redraw || changed) {
                break;
            }
        }
    }

    /// `key` goes down, or comes up.
    pub fn key(&mut self, key: Key, pressed: bool) {
        self.frame(vec![InputEvent::Key(KeyEvent { key, pressed, repeat: false, code: 0 })]);
    }

    /// Presses and releases `key`, then lets 150 ms pass.
    pub fn press(&mut self, key: Key) {
        self.key(key, true);
        self.time += 0.05;
        self.key(key, false);
        self.advance(0.15);
    }

    /// Presses and releases `key`, without time for focus to rest after it.
    pub fn tap(&mut self, key: Key) {
        self.key(key, true);
        self.time += 0.02;
        self.key(key, false);
    }

    /// Holds `key` down for `secs`, then lets it go.
    pub fn hold(&mut self, key: Key, secs: f64) {
        self.key(key, true);
        self.repeat(key, secs);
        self.key(key, false);
        self.advance(0.15);
    }

    /// Lets `secs` pass with `key` down, repeating every 50 ms as a remote does.
    pub fn repeat(&mut self, key: Key, secs: f64) {
        let end = self.time + secs;
        while self.time < end {
            self.advance(0.05);
            self.frame(vec![InputEvent::Key(KeyEvent { key, pressed: true, repeat: true, code: 0 })]);
        }
    }

    /// Lets `secs` pass on the app's clock, drawing frames as it goes.
    pub fn advance(&mut self, secs: f64) {
        let end = self.time + secs;
        while self.time < end {
            self.time = (self.time + 0.05).min(end);
            self.frame(Vec::new());
        }
    }

    /// Draws frames until `done` holds, the app's clock following the real one, so answers from
    /// other threads come (10 s at most).
    pub fn until(&mut self, mut done: impl FnMut(&mut TestApp) -> bool) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(10) {
            self.time = self.time.max(pley_base::time::now());
            self.frame(Vec::new());
            if done(self) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        false
    }

    /// Opens `route` over the page on top.
    pub fn open(&mut self, route: Route) {
        self.shell.navigate(NavCommand::Push(route), &mut self.state, &mut self.ui);
        self.frame(Vec::new());
    }

    /// The page on top.
    pub fn route(&self) -> Option<&Route> {
        self.shell.top_route()
    }

    /// Whether the page on top has a panel or dialog open.
    pub fn modal(&self) -> bool {
        self.shell.top().is_some_and(|t| t.screen().modal())
    }

    /// The focus id of `path` (keys, group by group) on the page on top.
    pub fn id(&self, path: &[&str]) -> Id {
        path.iter().fold(self.shell.top().unwrap().group_id(), |id, key| id.with(key))
    }

    /// Where the last frame drew `id`, which can take focus, on the screen.
    pub fn rect(&self, id: Id) -> Option<Rect> {
        self.ui.rect(id)
    }

    /// The focused element.
    pub fn focused(&self) -> Option<Id> {
        self.ui.focused()
    }

    /// The top of `text` on the screen, where the last frame first drew it.
    pub fn text_y(&self, text: &str) -> Option<f32> {
        self.list.cmds.iter().find_map(|c| match c {
            Cmd::Text { origin, layout, .. } if &*layout.text == text => Some(origin.y),
            _ => None,
        })
    }

    /// Whether the answer saved under `key` (`pley_core::store::snapshot_keys`) came.
    pub fn kept(&self, key: &str) -> bool {
        let (Some(server), Some(profile)) = (self.state.server(), self.state.profile()) else { return false };
        self.state.snapshots().read(server, profile, key).is_some()
    }

    /// The toast showing.
    pub fn toast(&self) -> Option<&str> {
        self.shell.toast()
    }

    /// Whether the last frame drew `text`.
    pub fn shows(&self, text: &str) -> bool {
        self.list.texts().any(|t| t == text)
    }

    /// The writes the fake server took with `method` on `path`.
    pub fn writes(&self, method: &str, path: &str) -> Vec<JournalEntry> {
        self.server.writes(method, path)
    }
}

/// Keeps a sign-in of `profile` on `server` in `store`, and makes it the server in use, `profile`
/// its last: the profile is known from the start, as on every launch after the first, so what
/// the pages keep per profile is kept from their first answers.
fn sign_in(server: &FixtureServer, profile: i64, store: &Store, http: &Http) {
    let t = server.sign_in(profile);
    let parsed = TokenAnswerParsed {
        access_token: t.access_token,
        refresh_token: Some(t.refresh_token),
        expires_in: t.expires_in as u64,
        scope: t.scope,
        proof: None,
    };
    let url = server.url();
    let now_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as u64;
    let stored =
        StoredTokens::new(&parsed, url, &format!("{url}/api/oauth/token"), &format!("{url}/api/oauth/revoke"), now_ms);
    Tokens::shared(url, store, http).install(stored, &parsed.scope).unwrap();
    store.set_active_server(Some(url)).unwrap();
    store.set_last_profile(url, profile).unwrap();
}

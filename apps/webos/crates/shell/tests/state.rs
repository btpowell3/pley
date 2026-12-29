//! The app's state against the fake server: saved first then fresh, refreshes driven by the
//! server's events (gathered, and held while a playback is on top), the server out of reach and
//! back, signing out, and "saved first" for a screen's own answers.

mod common;

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use common::{Heard, TestApp, device, fixtures, http, registry, sign_in, store};
use pley_core::DeviceEvent;
use pley_core::store::{PassthroughChoice, PassthroughFormat, Settings, snapshot_keys};
use pley_fixtures::{Mode, ServerEvent, ids};
use pley_shell::{AppEvent, Load, OFFLINE_ASK, OFFLINE_NOTICE, Resource, Route};

fn signed_in_app(server: &pley_fixtures::FixtureServer, heard: &Heard) -> TestApp {
    let device = device();
    let (store, http) = (store(&device), http());
    sign_in(server, ids::ALEX, &store, &http);
    TestApp::new(device, store, http, registry(heard, &[]))
}

fn changes(heard: &Heard) -> usize {
    heard.borrow().iter().filter(|(_, e)| *e == AppEvent::Changed).count()
}

fn heard_server_event(heard: &Heard, pick: impl Fn(&pley_core::model::ServerEvent) -> bool) -> bool {
    heard.borrow().iter().any(|(_, e)| matches!(e, AppEvent::Server(s) if pick(s)))
}

#[test]
fn answers_show_saved_first_then_fresh() {
    let server = fixtures();
    let heard = Rc::new(RefCell::new(Vec::new()));
    let device = device();
    let (store, http) = (store(&device), http());
    sign_in(&server, ids::ALEX, &store, &http);
    let mut app = TestApp::new(device.clone(), store.clone(), http.clone(), registry(&heard, &[]));
    // Nothing was saved yet; the first frame asks.
    assert!(app.state.me().is_none() && app.state.home().is_none());
    app.settle();
    assert_eq!(app.state.me().map(|m| m.name.as_str()), Some("Alex"));
    assert!(!app.state.libraries().unwrap().is_empty());
    assert!(!app.state.home().unwrap().is_empty());
    assert!(app.state.home_fresh());
    assert!(app.state.live_available());
    let profile = app.state.profile().unwrap();
    let server_url = server.url().to_string();
    let snapshots = app.state.snapshots().clone();
    // Each answer is saved off the main thread.
    let keys = [snapshot_keys::ME, snapshot_keys::LIBRARIES, snapshot_keys::LIVE, snapshot_keys::HOME];
    let saved = || keys.iter().all(|k| snapshots.read(&server_url, profile, k).is_some());
    let start = Instant::now();
    while !saved() && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(saved(), "the answers weren't saved");
    drop(app);

    // The next start draws who, the libraries, Live TV and Home from what was saved, before asking.
    let state = pley_shell::AppState::new(device, store, http, pley_core::Tasks::new(pley_base::Waker::noop()));
    assert_eq!(state.me().map(|m| m.name.as_str()), Some("Alex"));
    assert!(state.libraries().is_some_and(|l| !l.is_empty()));
    assert!(state.home().is_some_and(|h| !h.is_empty()));
    assert!(state.live_available());
    assert!(!state.home_fresh());
}

#[test]
fn home_that_comes_before_who_is_watching_is_saved_once_that_is_known() {
    let server = fixtures();
    let device = device();
    let (store, http) = (store(&device), http());
    sign_in(&server, ids::ALEX, &store, &http);
    let tasks = pley_core::Tasks::new(pley_base::Waker::noop());
    let mut state = pley_shell::AppState::new(device, store, http, tasks);
    let start = Instant::now();
    let until = |state: &mut pley_shell::AppState, done: &dyn Fn(&pley_shell::AppState) -> bool| {
        while !done(state) {
            assert!(start.elapsed() < Duration::from_secs(20), "it never came");
            state.update(start.elapsed().as_secs_f64());
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    state.load_home();
    until(&mut state, &|s| s.home().is_some());
    assert_eq!(state.profile(), None);
    state.load_account();
    let (snapshots, url) = (state.snapshots().clone(), server.url().to_string());
    until(&mut state, &|_| snapshots.read(&url, ids::ALEX, snapshot_keys::HOME).is_some());
}

#[test]
fn server_events_drive_refreshes_gathered_and_held_while_playing() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    app.settle();
    // The stream connecting asks for everything again.
    assert!(app.until(|app| app.state.listening() && changes(&heard) >= 1), "the events never connected");
    app.settle();

    // A library's changes are gathered 1.5 s from the last.
    let before = changes(&heard);
    server.emit(ServerEvent::LibraryChanged { library_id: ids::MOVIES });
    assert!(
        app.until(|_| heard_server_event(&heard, |e| matches!(
            e,
            pley_core::model::ServerEvent::LibraryChanged { .. }
        )))
    );
    assert_eq!(changes(&heard), before);
    let due = app.state.next_due().unwrap();
    assert!((due - app.time - pley_shell::LIBRARY_GATHER).abs() < 0.05);
    app.advance(1.0);
    assert_eq!(changes(&heard), before);
    app.advance(0.6);
    assert_eq!(changes(&heard), before + 1);
    app.settle();

    // Watch-state changes are gathered 0.3 s from the first.
    let before = changes(&heard);
    server.emit(ServerEvent::UserStateChanged { item_ids: vec![11, 10], children: false });
    assert!(app.until(|_| heard_server_event(&heard, |e| matches!(
        e,
        pley_core::model::ServerEvent::UserStateChanged { .. }
    ))));
    app.advance(0.35);
    assert_eq!(changes(&heard), before + 1);
    app.settle();

    // While a playback is on top, nothing asks again until it ends.
    app.navigate(pley_shell::NavCommand::Push(Route::Player(pley_shell::PlayRequest::item(1))));
    let before = changes(&heard);
    server.emit(ServerEvent::WatchlistChanged);
    assert!(
        app.until(|_| heard_server_event(&heard, |e| matches!(e, pley_core::model::ServerEvent::WatchlistChanged)))
    );
    assert_eq!(changes(&heard), before);
    app.navigate(pley_shell::NavCommand::Pop);
    assert!(changes(&heard) > before);
}

#[test]
fn a_change_while_live_tvs_summary_is_on_its_way_is_asked_for_after_it() {
    let server = fixtures();
    let mut app = signed_in_app(&server, &Rc::new(RefCell::new(Vec::new())));
    assert!(app.until(|app| app.state.connected()), "the events never connected");
    app.settle();
    assert!(app.state.live().is_some_and(|l| l.has_recordings));
    // An answer made while there were recordings, and still on its way when the last one goes.
    server.set_mode(Mode::Slow).unwrap();
    app.state.load_live();
    std::thread::sleep(Duration::from_millis(300));
    server.set_mode(Mode::Normal).unwrap();
    server.set_live_recordings(Vec::new());
    assert!(
        app.until(|app| app.state.live().is_some_and(|l| !l.has_recordings)),
        "the summary from before the change stayed"
    );
}

#[test]
fn the_server_out_of_reach_shows_what_was_saved_and_comes_back() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    app.settle();
    assert!(!app.state.offline());

    server.set_mode(Mode::Down).unwrap();
    app.state.load_home();
    assert!(app.until(|app| app.state.offline()), "the server never went");
    assert!(app.state.offline_notice());
    app.advance(0.2);
    assert!(app.list.says(pley_shell::offline_text()));
    // What was saved stays.
    assert!(app.state.home().is_some());

    // The notice shows 6 s; the avatar's mark stays while the server is away.
    app.advance(OFFLINE_NOTICE - 1.2);
    assert!(app.state.offline_notice());
    app.advance(1.2);
    assert!(!app.state.offline_notice());
    assert!(app.state.offline());

    // The server is asked every 5 s; once it answers, the state clears and everything is asked again.
    server.set_mode(Mode::Normal).unwrap();
    let before = changes(&heard);
    app.advance(OFFLINE_ASK);
    assert!(app.until(|app| !app.state.offline()), "the server never came back");
    assert!(app.until(|_| changes(&heard) > before));
}

#[test]
fn signing_out_forgets_the_sign_in_and_what_was_saved() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    app.settle();
    assert!(app.state.signed_in());
    app.state.sign_out();
    assert!(!app.state.signed_in());
    assert!(app.state.me().is_none() && app.state.home().is_none());
    let url = server.url().to_string();
    assert_eq!(app.state.start_route(), Route::Link { server: url });
}

#[test]
fn a_setting_the_capabilities_depend_on_has_them_reported_again() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    let changes: [fn(&mut Settings); 2] =
        [|s| s.without_dolby_vision = true, |s| s.passthrough.set(PassthroughFormat::Dts, PassthroughChoice::Off)];
    for change in changes {
        app.state.probe_caps(false);
        app.settle();
        app.state.update_settings(|s| s.reduce_motion = !s.reduce_motion);
        assert!(app.state.caps().is_some(), "another setting forgot the report");
        app.state.update_settings(change);
        assert!(app.state.caps().is_none(), "the report from before the change is still used");
    }
}

#[test]
fn another_tv_or_receiver_has_the_capabilities_reported_again() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    app.state.probe_caps(false);
    for event in [DeviceEvent::Display, DeviceEvent::Sound] {
        app.settle();
        assert!(app.state.caps().is_some(), "what is there now isn't reported");
        app.shell.deliver(AppEvent::Device(event.clone()), &mut app.state, &mut app.ui, app.time);
        assert!(app.state.caps().is_none(), "the report from before {event:?} is still used");
    }
    app.settle();
    assert!(app.state.caps().is_some());
}

#[test]
fn a_screen_s_answer_shows_saved_first_then_fresh() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    app.settle();
    let key = snapshot_keys::item(ids::MOVIES);
    let mut res = Resource::new(Some(key.clone()), |api| api.libraries());
    let mut requests = pley_shell::Requests::default();
    let start = Instant::now();
    loop {
        let mut cx = pley_shell::AppCx::new(&mut app.state, &mut requests, app.time);
        res.update(&mut cx);
        if res.fresh() || start.elapsed() > Duration::from_secs(5) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(res.state(), Load::Ready { fresh: true, .. }));
    // Saved for the next screen: it shows at once, not fresh.
    let profile = app.state.profile().unwrap();
    let snapshots = app.state.snapshots().clone();
    let start = Instant::now();
    while snapshots.read(server.url(), profile, &key).is_none() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(snapshots.read(server.url(), profile, &key).is_some(), "the answer wasn't saved");
    let mut again = Resource::new(Some(key), |api| api.libraries());
    server.set_mode(Mode::Down).unwrap();
    // What was saved is read off the main thread, beside the ask: a server that refuses at once
    // can fail the ask first, and what was saved shows with the failure once read, as on Android.
    let start = Instant::now();
    loop {
        let mut cx = pley_shell::AppCx::new(&mut app.state, &mut requests, app.time);
        again.update(&mut cx);
        if (again.error().is_some() && again.value().is_some()) || start.elapsed() > Duration::from_secs(10) {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(matches!(again.state(), Load::Failed { stale: Some(_), .. }), "{:?}", again.error());
    assert!(app.state.offline());
}

#[test]
fn a_sign_in_the_server_ended_goes_back_to_its_code_screen() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let mut app = signed_in_app(&server, &heard);
    app.settle();
    // The server refuses the token a refresh just gave: the sign-in is over (pley-core's rule).
    let tokens = app.state.tokens().unwrap().clone();
    let stale = tokens.load().unwrap().access_token;
    let fresh = tokens.refresh(Some(&stale)).unwrap();
    assert!(tokens.refused_after_refresh(&fresh));
    let url = server.url().to_string();
    assert!(app.until(|app| app.shell.top_route() == Some(&Route::Link { server: url.clone() })));
    assert!(!app.state.signed_in());
    assert!(!app.state.listening());
    assert!(heard.borrow().iter().any(|(_, e)| *e == AppEvent::SignedOut));
    // Whoever signs in next is maybe someone else: nothing of the last profile is theirs.
    let nothing = |s: &pley_shell::AppState| {
        s.profile().is_none() && s.me().is_none() && s.libraries().is_none() && s.home().is_none()
    };
    assert!(nothing(&app.state), "the last profile's still shows");
    let (store, http) = (app.state.store().clone(), app.state.http().clone());
    sign_in(&server, ids::SAM, &store, &http);
    app.state.signed_in_now();
    assert!(nothing(&app.state));
    app.settle();
    assert_eq!(app.state.me().map(|m| m.name.as_str()), Some("Sam"));
    assert_eq!(app.state.profile(), Some(ids::SAM));
}

/// The app closed as a sign-in for someone else came: it starts on what it saved for the last
/// profile, until the server says who it is.
#[test]
fn a_start_as_another_profile_than_the_last_keeps_the_two_apart() {
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let device = device();
    let (store, http) = (store(&device), http());
    let start = |profile: i64| {
        sign_in(&server, profile, &store, &http);
        TestApp::new(device.clone(), store.clone(), http.clone(), registry(&heard, &[]))
    };
    let url = server.url().to_string();
    let mut app = start(ids::ALEX);
    app.settle();
    let snapshots = app.state.snapshots().clone();
    let kept = |profile: i64| snapshots.read(&url, profile, snapshot_keys::HOME);
    assert!(app.until(|_| kept(ids::ALEX).is_some()));
    let alex = kept(ids::ALEX);
    drop(app);

    // Home comes before who is watching.
    server.hold_back("/api/libraries");
    let mut app = start(ids::SAM);
    assert_eq!(app.state.profile(), Some(ids::ALEX));
    assert!(app.until(|a| a.state.home_fresh()));
    server.let_go();
    assert!(app.until(|a| a.state.profile() == Some(ids::SAM)), "the profile didn't follow");
    assert!(!app.state.profile_gate_passed(), "who is watching counts as answered");
    assert!(app.until(|_| kept(ids::SAM).is_some()), "Sam's Home wasn't saved");
    assert_eq!(app.state.me().map(|m| m.name.as_str()), Some("Sam"));
    assert_eq!(kept(ids::ALEX), alex, "Sam's Home was saved as Alex's");
}

/// A registry that counts the pages it makes, by route name.
fn counting(heard: &Heard, made: &Rc<RefCell<Vec<&'static str>>>) -> pley_shell::Registry {
    let inner = registry(heard, &[]);
    let mut r = pley_shell::Registry::new();
    let made = made.clone();
    r.add(move |route, cx| {
        made.borrow_mut().push(route.name());
        Some(inner.make(route, cx))
    });
    r
}

#[test]
fn the_accounts_language_shows_once_it_is_heard_and_the_pages_are_made_again() {
    use pley_i18n::Language;
    let server = fixtures();
    server.set_account_language(ids::ALEX, Some("fr"));
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let made = Rc::new(RefCell::new(Vec::new()));
    let device = device();
    let (store, http) = (store(&device), http());
    sign_in(&server, ids::ALEX, &store, &http);
    let mut app = TestApp::new(device.clone(), store.clone(), http.clone(), counting(&heard, &made));
    // Until the account is heard, the language shown last (none yet: the TV's, English).
    assert_eq!(app.state.language(), Language::En);
    let pages = made.borrow().len();
    assert!(app.until(|app| app.state.language() == Language::Fr), "the account's language never showed");
    assert_eq!(pley_i18n::language(), Language::Fr);
    assert_eq!(store.shown_language(), Some(Language::Fr));
    app.settle();
    assert!(made.borrow().len() > pages, "Home wasn't made again");

    // The next start shows French at once, before the account answers.
    server.set_account_language(ids::ALEX, None);
    drop(app);
    let state = pley_shell::AppState::new(device, store, http, pley_core::Tasks::new(pley_base::Waker::noop()));
    assert_eq!(state.language(), Language::Fr);
    // Automatic for the account: this TV's English.
    assert_eq!(state.account_automatic_language(), Language::En);
}

#[test]
fn signed_out_the_globe_s_choice_comes_before_the_tv_and_the_server() {
    use pley_i18n::Language;
    let server = fixtures();
    server.set_server_language("es");
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let device = device();
    device.set_languages(&["it-IT"]);
    let (store, http) = (store(&device), http());
    store.set_active_server(Some(server.url())).unwrap();
    let mut app = TestApp::new(device.clone(), store.clone(), http, registry(&heard, &[]));
    // A TV in a language Pley hasn't: the server's, once it has said.
    assert!(app.until(|app| app.state.language() == Language::Es), "the server's language never showed");
    assert_eq!(app.state.automatic_language(), Language::Es);
    // Picked with the globe: at once, and kept on the TV.
    app.state.choose_language_here(Some(Language::Fr));
    assert_eq!(app.state.language(), Language::Fr);
    assert_eq!(store.device_language(), Some(Language::Fr));
    assert_eq!(app.state.account_automatic_language(), Language::Fr);
    // Automatic forgets it.
    app.state.choose_language_here(None);
    assert_eq!(app.state.language(), Language::Es);
    assert_eq!(store.device_language(), None);
}

#[test]
fn english_dates_follow_the_tvs_region_and_the_formats_picked_draw_the_pages_again() {
    use pley_i18n::{DateForm, DateFormat, TimeFormat};
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let device = device();
    device.set_languages(&["en-GB"]);
    device.set_clock_24h(true);
    let (store, http) = (store(&device), http());
    let mut app = TestApp::new(device.clone(), store.clone(), http, registry(&heard, &[]));
    // Automatic: English in a British TV's order, the TV's clock.
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "5 Dec");
    assert!(app.state.clock_24h());
    app.state.update_settings(|s| {
        s.date_format = DateFormat::Ymd;
        s.time_format = TimeFormat::Hours12;
    });
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "12-05");
    assert!(!app.state.clock_24h());
    let now = app.state.now();
    assert!(app.state.update(now).contains(&AppEvent::Language), "the pages aren't drawn again");
    // Kept on the TV.
    let kept = pley_core::store::Settings::load(&store);
    assert_eq!((kept.date_format, kept.time_format), (DateFormat::Ymd, TimeFormat::Hours12));
}

#[test]
fn automatic_takes_the_servers_default_formats_and_keeps_them_for_the_next_start() {
    use pley_i18n::{DateForm, DateFormat, TimeFormat};
    let server = fixtures();
    let heard: Heard = Rc::new(RefCell::new(Vec::new()));
    let device = device();
    device.set_languages(&["en-US"]);
    device.set_clock_24h(false);
    let (store, http) = (store(&device), http());
    store.set_active_server(Some(server.url())).unwrap();
    let made = Rc::new(RefCell::new(Vec::new()));
    let mut app = TestApp::new(device.clone(), store.clone(), http.clone(), counting(&heard, &made));
    // A server that names no formats leaves Automatic the TV's.
    app.settle();
    assert_eq!(app.state.server_formats(), (DateFormat::Auto, TimeFormat::Auto));
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "Dec 5");
    let pages = made.borrow().len();
    // An administrator picks them meanwhile: the TV asks again when it shows again, and the answer
    // shows at once, the pages made again in its formats.
    server.set_server_formats("dmy-dots", "24");
    app.state.set_visible(false);
    app.state.set_visible(true);
    assert!(
        app.until(|app| app.state.server_formats() == (DateFormat::DmyDots, TimeFormat::Hours24)),
        "the server's formats never came"
    );
    app.settle();
    assert!(made.borrow().len() > pages, "the pages aren't made again");
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "05.12.");
    assert!(app.state.clock_24h());
    // A pick on this TV comes first, and Automatic goes back to the server's.
    app.state.update_settings(|s| {
        s.date_format = DateFormat::Ymd;
        s.time_format = TimeFormat::Hours12;
    });
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "12-05");
    assert!(!app.state.clock_24h());
    app.state.update_settings(|s| {
        s.date_format = DateFormat::Auto;
        s.time_format = TimeFormat::Auto;
    });
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "05.12.");
    assert!(app.state.clock_24h());
    // The next start writes in them before the server answers.
    assert_eq!(store.server_formats(server.url()), (DateFormat::DmyDots, TimeFormat::Hours24));
    drop(app);
    let mut state =
        pley_shell::AppState::new(device, store.clone(), http, pley_core::Tasks::new(pley_base::Waker::noop()));
    assert_eq!(state.server_formats(), (DateFormat::DmyDots, TimeFormat::Hours24));
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "05.12.");
    assert!(state.clock_24h());
    // Another server's are its own: none until it names them.
    state.forget_server(server.url());
    assert_eq!(state.server_formats(), (DateFormat::Auto, TimeFormat::Auto));
    assert_eq!(pley_i18n::date(2026, 12, 5, DateForm::Short), "Dec 5");
    assert!(!state.clock_24h());
    assert_eq!(store.server_formats(server.url()), (DateFormat::Auto, TimeFormat::Auto));
}

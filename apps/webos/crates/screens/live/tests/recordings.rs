//! Live TV's Recordings against the fake server: the view's rows, what OK plays and from where,
//! a show's page, the view alone without channels, the kept view, the event, and the empty and
//! error states.

mod common;

use common::TestApp;
use pley_base::Key;
use pley_core::Store;
use pley_fixtures::{Mode, ids};
use pley_shell::{PlayRequest, Route};
use serde_json::Value;

/// packages/tv/test/fixtures/recordings.json, which the core crate's tests check the rows against.
const SHARED: &str = include_str!("../../../../../../packages/tv/test/fixtures/recordings.json");

/// The recordings of the shared fixture's case named `name`.
fn shared_case(name: &str) -> Vec<Value> {
    let fixture: Value = serde_json::from_str(SHARED).unwrap();
    let case = fixture["cases"].as_array().unwrap().iter().find(|c| c["name"].as_str() == Some(name));
    case.unwrap_or_else(|| panic!("no case {name}"))["recordings"].as_array().unwrap().clone()
}

/// The app on Live TV's guide.
fn live() -> TestApp {
    let mut app = TestApp::start();
    app.open(Route::LiveTv);
    let guide = app.id(&["guide"]);
    assert!(app.until(|a| a.shows("Today") && a.focused() == Some(guide)), "the guide didn't take focus");
    app
}

/// The app on Live TV's Recordings, chosen from the guide's tabs, their rows drawn.
fn recordings() -> TestApp {
    let mut app = live();
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(app.id(&["tabs", "guide"])));
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["tabs", "recordings"])));
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("RECENTLY RECORDED") || a.shows("Recently recorded")), "no rows");
    app
}

/// What Live TV kept under the key starting `prefix`.
fn kept(store: &Store, prefix: &str) -> Option<String> {
    store.keys().into_iter().find(|k| k.starts_with(prefix)).and_then(|k| store.get::<String>(&k))
}

fn shows_heading(app: &TestApp, text: &str) -> bool {
    app.shows(text) || app.shows(&text.to_uppercase())
}

/// Focuses recording `id`'s tile in Recently recorded.
fn focus_recent(app: &mut TestApp, id: u64) {
    let tile = app.id(&["recordings", "rows"]).with(1u64).with("row").with(id);
    app.ui.request_focus(tile);
    app.advance(0.3);
    assert_eq!(app.focused(), Some(tile), "recording {id} hasn't focus");
}

/// The app on Fixture Quiz's page, opened from its tile among the shows, with the events connected.
fn quiz_show() -> TestApp {
    let mut app = recordings();
    assert!(app.until(|a| a.state.connected()), "no events");
    focus_recent(&mut app, 4);
    app.press(Key::Down);
    app.press(Key::Right);
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("Fixture Quiz") && a.shows("3 episodes")), "no show page");
    app
}

/// A film, "A New Film", and a show, "News at Ten", one recording each.
fn others() -> Vec<Value> {
    let mut list = shared_case("the same start: the later id first; a show takes its newest recording's title");
    list[0]["film"] = Value::Bool(true);
    list[0]["title"] = Value::String("A New Film".into());
    list
}

/// The recordings show again, without Fixture Quiz, and focus is on the show now in its place.
fn back_on_the_shows(app: &mut TestApp) {
    assert_eq!(app.route(), Some(&Route::LiveTv));
    assert!(app.until(|a| a.shows("A New Film") && !a.shows("Fixture Quiz")), "not the recordings as they are");
    app.advance(0.3);
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::RecordedShow { group: "newsatten".into() }), "focus isn't in the rows");
}

/// The player the page on top plays, if it is one.
fn playing(app: &TestApp) -> Option<&PlayRequest> {
    match app.route() {
        Some(Route::Player(r)) => Some(r),
        _ => None,
    }
}

#[test]
fn the_tab_shows_the_rows_and_the_guides_tabs_stay() {
    let app = recordings();
    for heading in ["Recently recorded", "Shows", "Films"] {
        assert!(shows_heading(&app, heading), "no {heading}");
    }
    for tab in ["Guide", "Channels", "Recordings"] {
        assert!(app.shows(tab), "no {tab} tab");
    }
    // The fixture's: the news two hours ago first, a show's tile with its count, the film.
    assert!(app.shows("Evening News") && app.shows("The Long Film") && app.shows("3 episodes"));
    // An episode's line, a recording with neither, and nothing of what doesn't play.
    assert!(app.shows("S1 · E3"), "{:?}", app.list.texts().collect::<Vec<_>>());
    assert!(app.list.texts().any(|t| t.starts_with("Pley One · ")), "no channel and day");
    assert!(!app.shows("Morning Show") && !app.shows("Old Film"), "a recording that doesn't play shows");
    // Nothing of the guide is drawn under the recordings.
    assert!(!app.shows("Today") && !app.shows("All channels"));
}

#[test]
fn ok_plays_the_recording_where_it_starts_never_through_its_page() {
    let mut app = TestApp::start();
    app.server.set_live_recordings(shared_case(
        "only what plays: done, with an item; newest first; shows grouped, films apart",
    ));
    app.open(Route::LiveTv);
    assert!(app.until(|a| a.shows("Today")), "no guide");
    for key in [Key::Up, Key::Right, Key::Right, Key::Ok] {
        app.press(key);
    }
    assert!(app.until(|a| a.shows("Quiz Night")), "no rows");
    // Recently recorded's first is recording 2, stopped at 10 minutes.
    focus_recent(&mut app, 2);
    app.press(Key::Ok);
    assert_eq!(playing(&app).map(|r| (r.item_id, r.start_ms)), Some((1002, Some(600_000))), "{:?}", app.route());
    app.press(Key::Back);
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)));
    // The next, 4, from its start.
    app.advance(0.3);
    app.press(Key::Right);
    app.press(Key::Ok);
    assert_eq!(playing(&app).map(|r| (r.item_id, r.start_ms)), Some((1004, Some(0))), "{:?}", app.route());
    assert!(!matches!(app.route(), Some(Route::Item { .. })));
}

#[test]
fn a_watched_recording_plays_from_its_start() {
    let mut app = recordings();
    // Recently recorded: the news, the third, the second (stopped at 8 s), the film, the pilot (watched).
    focus_recent(&mut app, 2);
    app.press(Key::Ok);
    assert_eq!(playing(&app).map(|r| (r.item_id, r.start_ms)), Some((ids::SHOW_S1E2, Some(8_000))));
    app.press(Key::Back);
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)));
    app.advance(0.3);
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Ok);
    assert_eq!(playing(&app).map(|r| (r.item_id, r.start_ms)), Some((ids::SHOW_S1E1, Some(0))));
}

#[test]
fn ok_on_a_show_opens_its_episodes_newest_first_and_back_comes_back() {
    let mut app = recordings();
    // Shows, under the news at the start of Recently recorded: the news first (its newest is the
    // newest), then Fixture Quiz.
    focus_recent(&mut app, 4);
    app.press(Key::Down);
    app.press(Key::Right);
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::RecordedShow { group: "fixturequiz".into() }));
    assert!(app.until(|a| a.shows("Fixture Quiz") && a.shows("3 episodes")), "no show page");
    // Each tile is its episode, not the show again: its channel, its day, its length or what is left.
    let texts: Vec<String> = app.list.texts().map(str::to_string).collect();
    assert_eq!(texts.iter().filter(|t| *t == "Fixture Quiz").count(), 1, "{texts:?}");
    assert!(app.shows("S1 · E1 · Pilot") && app.shows("S1 · E2") && app.shows("S1 · E3"), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("Pley One · ") && t.ends_with(" · 20s")), "{texts:?}");
    assert!(texts.iter().any(|t| t.starts_with("Pley One · ") && t.ends_with(" · 12s left")), "{texts:?}");
    let grid = app.id(&["show", "episodes"]);
    assert!(app.until(|a| a.focused() == Some(grid.with(0u64))), "the newest episode hasn't focus");
    // The newest first: OK plays the third, from its start.
    app.press(Key::Ok);
    assert_eq!(playing(&app).map(|r| (r.item_id, r.start_ms)), Some((ids::SHOW_S1E3, Some(0))));
    app.press(Key::Back);
    assert!(app.until(|a| matches!(a.route(), Some(Route::RecordedShow { .. }))));
    // Back from the show: the recordings, as they were.
    app.advance(0.3);
    app.press(Key::Back);
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)));
    assert!(app.until(|a| shows_heading(a, "Shows") && a.shows("3 episodes")), "not back on the recordings");
}

#[test]
fn recordings_without_channels_open_alone_and_ask_for_no_channels() {
    let mut app = TestApp::start();
    app.server.set_live_channels(false);
    app.state.load_live();
    assert!(app.until(|a| a.state.live().is_some_and(|l| !l.available && l.has_recordings)));
    // The rail shows Live TV for its recordings; nothing that has channels does.
    assert!(app.state.live_shown() && !app.state.live_available());
    // Even with the cards kept, it opens on the recordings.
    let server = app.server.url().to_string();
    let profile = app.state.profile().unwrap();
    app.state.store().set(&format!("pley.live.view.{server}.{profile}"), "channels").unwrap();
    app.open(Route::LiveTv);
    assert!(app.until(|a| shows_heading(a, "Recently recorded")), "no recordings");
    assert!(app.shows("Recordings"), "no tab");
    assert!(!app.shows("Guide") && !app.shows("Channels"), "a channels' tab shows");
    // Focus goes into the rows, on the newest: the news.
    let news = app.id(&["recordings", "rows"]).with(1u64).with("row").with(4u64);
    assert!(app.until(|a| a.focused() == Some(news)), "focus isn't on the newest recording");
    app.advance(1.0);
    assert!(app.server.live_reads().is_empty(), "channels were asked for: {:?}", app.server.live_reads());
    // A number key is the player's: the page has none.
    app.press(Key::Digit(5));
    assert_eq!(app.route(), Some(&Route::LiveTv));
    assert!(app.server.live_reads().is_empty());
}

#[test]
fn the_kept_view_is_never_the_recordings() {
    let mut app = recordings();
    let store = app.state.store().clone();
    app.advance(0.5);
    assert_ne!(kept(&store, "pley.live.view.").as_deref(), Some("recordings"));
    // Coming back to Live TV opens the guide.
    app.open(Route::LiveTv);
    let guide = app.id(&["guide"]);
    assert!(app.until(|a| a.shows("Today") && a.focused() == Some(guide)), "not on the guide");
    // The cards kept, then the recordings: the cards next time.
    app.press(Key::Up);
    app.press(Key::Right);
    app.press(Key::Ok);
    assert!(app.until(|_| kept(&store, "pley.live.view.").as_deref() == Some("channels")));
    app.press(Key::Right);
    app.press(Key::Ok);
    assert!(app.until(|a| shows_heading(a, "Recently recorded")));
    app.advance(0.5);
    assert_eq!(kept(&store, "pley.live.view.").as_deref(), Some("channels"));
    app.open(Route::LiveTv);
    assert!(app.until(|a| a.shows("Voyage News")), "not on the cards");
}

#[test]
fn down_from_the_tab_goes_to_the_newest_recording_then_to_the_tile_left() {
    let mut app = recordings();
    let tab = app.id(&["tabs", "recordings"]);
    let recent = app.id(&["recordings", "rows"]).with(1u64).with("row");
    // The news, the newest, at the row's start; not the tile under the tab, at the right.
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(recent.with(4u64)), "not on the newest recording");
    app.press(Key::Right);
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(tab));
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(recent.with(3u64)), "not on the tile left");
}

#[test]
fn down_from_the_tab_goes_back_into_the_shows_and_the_films() {
    let mut app = recordings();
    let tab = app.id(&["tabs", "recordings"]);
    let film = app.id(&["recordings", "rows"]).with(3u64).with("row").with(5u64);
    app.press(Key::Down);
    let mut left = app.focused();
    // Back from a lower row leaves the rows scrolled, the first of them above the tab.
    for row in ["Shows", "Films"] {
        app.press(Key::Down);
        assert_ne!(app.focused(), left, "Down didn't reach {row}");
        left = app.focused();
        app.press(Key::Back);
        assert_eq!(app.focused(), Some(tab));
        app.press(Key::Down);
        assert_eq!(app.focused(), left, "not back in {row}");
    }
    assert_eq!(left, Some(film));
}

#[test]
fn back_from_the_rows_goes_to_their_tab_then_leaves() {
    let mut app = recordings();
    app.press(Key::Down);
    assert_ne!(app.focused(), Some(app.id(&["tabs", "recordings"])));
    app.press(Key::Back);
    assert_eq!(app.route(), Some(&Route::LiveTv));
    assert_eq!(app.focused(), Some(app.id(&["tabs", "recordings"])));
    app.press(Key::Back);
    assert_ne!(app.focused(), Some(app.id(&["tabs", "recordings"])), "Back stayed on the tab");
}

#[test]
fn the_event_loads_the_recordings_again() {
    let mut app = recordings();
    assert!(app.until(|a| a.state.connected()), "no events");
    // Sends live_recordings_changed.
    app.server.set_live_recordings(others());
    assert!(app.until(|a| a.shows("A New Film") && a.shows("News at Ten")), "the view didn't load again");
    assert!(!app.shows("Evening News"));
    // The summary is asked for again too.
    app.server.set_live_recordings(Vec::new());
    assert!(app.until(|a| a.state.live().is_some_and(|l| !l.has_recordings)), "the summary wasn't asked for");
    assert!(app.until(|a| !a.shows("Recordings") && a.shows("Today")), "the recordings stayed");
}

#[test]
fn without_recordings_there_is_no_tab_until_there_are_some() {
    let mut app = TestApp::start();
    app.server.set_live_recordings(Vec::new());
    app.state.load_live();
    assert!(app.until(|a| a.state.live().is_some_and(|l| l.available && !l.has_recordings)));
    app.open(Route::LiveTv);
    let guide = app.id(&["guide"]);
    assert!(app.until(|a| a.shows("Today") && a.focused() == Some(guide)), "the guide didn't take focus");
    assert!(app.shows("Guide") && app.shows("Channels") && !app.shows("Recordings"));
    // Right of Channels there is nothing.
    app.press(Key::Up);
    app.press(Key::Right);
    app.press(Key::Right);
    let channels = app.id(&["tabs", "channels"]);
    assert_eq!(app.focused(), Some(channels));
    // The first recording brings the tab; the view and focus stay.
    assert!(app.until(|a| a.state.connected()), "no events");
    app.server.set_live_recordings(shared_case(
        "nothing plays yet: under way, to come and failed recordings leave every row empty",
    ));
    assert!(app.until(|a| a.shows("Recordings")), "no tab");
    assert!(app.shows("Today"));
    assert_eq!(app.focused(), Some(channels));
    app.press(Key::Right);
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("Nothing recorded yet")), "no empty state");
}

#[test]
fn the_tab_going_with_focus_in_the_rows_goes_into_the_kept_view() {
    let mut app = recordings();
    assert!(app.until(|a| a.state.connected()), "no events");
    focus_recent(&mut app, 4);
    // The rows stay until the summary says there are none: the list doesn't load again.
    app.server.fail_live_recordings(true);
    app.server.set_live_recordings(Vec::new());
    assert!(app.until(|a| !a.shows("Recordings")), "the tab stayed");
    let guide = app.id(&["guide"]);
    assert!(app.until(|a| a.shows("Today") && a.focused() == Some(guide)), "not in the guide: {:?}", app.focused());
    assert!(app.shows("Guide") && app.shows("Channels"));
    // The page goes on as ever: Up to its tabs.
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(app.id(&["tabs", "guide"])));
}

#[test]
fn the_tab_going_with_focus_on_it_goes_to_the_kept_views_tab() {
    let mut app = live();
    // The cards kept, then the recordings.
    for key in [Key::Up, Key::Right, Key::Ok, Key::Right, Key::Ok] {
        app.press(key);
    }
    assert!(app.until(|a| shows_heading(a, "Recently recorded")), "no rows");
    assert!(app.until(|a| a.state.connected()), "no events");
    let tab = app.id(&["tabs", "recordings"]);
    app.ui.request_focus(tab);
    app.advance(0.3);
    assert_eq!(app.focused(), Some(tab));
    app.server.set_live_recordings(Vec::new());
    assert!(app.until(|a| !a.shows("Recordings") && a.shows("Voyage News")), "not on the cards");
    app.advance(0.3);
    assert_eq!(app.focused(), Some(app.id(&["tabs", "channels"])));
}

#[test]
fn the_tab_going_leaves_focus_on_another_tab() {
    let mut app = recordings();
    assert!(app.until(|a| a.state.connected()), "no events");
    let channels = app.id(&["tabs", "channels"]);
    app.ui.request_focus(channels);
    app.advance(0.3);
    assert_eq!(app.focused(), Some(channels));
    app.server.set_live_recordings(Vec::new());
    assert!(app.until(|a| !a.shows("Recordings") && a.shows("Today")), "not on the guide");
    app.advance(0.3);
    assert_eq!(app.focused(), Some(channels));
}

#[test]
fn the_tab_going_under_a_shows_page_opens_the_kept_view_as_the_page_closes() {
    let mut app = quiz_show();
    app.server.set_live_recordings(Vec::new());
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)), "the show's page stayed");
    assert!(app.until(|a| !a.shows("Recordings") && a.shows("Today")), "not on the guide");
    app.advance(0.3);
    let (guide, tab) = (app.id(&["guide"]), app.id(&["tabs", "guide"]));
    assert!([Some(guide), Some(tab)].contains(&app.focused()), "not on the guide: {:?}", app.focused());
}

#[test]
fn the_last_recording_going_without_channels_falls_back_to_the_kept_view() {
    let mut app = TestApp::start();
    app.server.set_live_channels(false);
    app.state.load_live();
    assert!(app.until(|a| a.state.live().is_some_and(|l| !l.available && l.has_recordings)));
    app.open(Route::LiveTv);
    assert!(app.until(|a| shows_heading(a, "Recently recorded")), "no recordings");
    assert!(app.until(|a| a.state.connected()), "no events");
    app.server.set_live_recordings(Vec::new());
    assert!(app.until(|a| !a.shows("Recordings") && a.shows("Guide") && a.shows("Channels")), "the tab stayed");
    app.advance(0.3);
    let gone = app.id(&["tabs", "recordings"]);
    assert!(app.focused().is_some_and(|f| f != gone), "nothing has focus");
}

#[test]
fn back_from_a_shows_page_reads_what_changed_there() {
    let mut app = quiz_show();
    // They change while the show's page covers the recordings.
    let mut list = others();
    list[1]["group"] = Value::String("fixturequiz".into());
    app.server.set_live_recordings(list);
    assert!(app.until(|a| a.shows("1 episode")), "the show's page didn't hear of it");
    app.press(Key::Back);
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)));
    // At once, not once the list is 30 s old.
    assert!(app.until(|a| a.shows("A New Film")), "the recordings are as they were before");
    assert!(!app.shows("Evening News"));
}

#[test]
fn a_shows_page_closes_with_its_last_recording() {
    let mut app = quiz_show();
    // Not while the list can't be read: the show may still be there.
    app.server.fail_live_recordings(true);
    app.server.set_live_recordings(others());
    let start = std::time::Instant::now();
    app.until(|a| {
        assert!(a.shows("Fixture Quiz") && a.shows("3 episodes"), "the page went with the list unread");
        start.elapsed().as_millis() > 300
    });
    app.server.fail_live_recordings(false);
    app.server.set_live_recordings(others());
    let closed = app.until(|a| {
        assert!(!a.shows("Nothing recorded yet"), "it says nothing is recorded");
        a.route() == Some(&Route::LiveTv)
    });
    assert!(closed, "the show's page stayed");
    back_on_the_shows(&mut app);
}

/// The list was asked for before the show's page opened, and its answer came under that page.
#[test]
fn a_show_that_went_as_it_was_opened_leaves_focus_in_its_place() {
    let mut app = recordings();
    assert!(app.until(|a| a.state.connected()), "no events");
    focus_recent(&mut app, 4);
    app.press(Key::Down);
    app.press(Key::Right);
    app.server.set_mode(Mode::Slow).unwrap();
    app.server.set_live_recordings(others());
    let start = std::time::Instant::now();
    app.until(|_| start.elapsed().as_millis() > 400);
    assert!(app.shows("Fixture Quiz"), "the answer isn't late");
    app.press(Key::Ok);
    assert_eq!(app.route().map(|r| r.name()), Some("recorded-show"));
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)), "the show's page stayed");
    back_on_the_shows(&mut app);
}

#[test]
fn a_shows_page_closes_under_the_player() {
    let mut app = quiz_show();
    app.press(Key::Ok);
    let player = app.page();
    assert!(playing(&app).is_some());
    app.server.set_live_recordings(others());
    let under = |a: &TestApp| a.shell.routes().iter().rev().nth(1).map(|r| r.name());
    assert_eq!(under(&app), Some("recorded-show"));
    assert!(app.until(|a| under(a) == Some("live")), "the show's page stayed: {:?}", app.shell.routes());
    // What plays goes on.
    assert!(playing(&app).is_some() && app.page() == player);
    app.press(Key::Back);
    back_on_the_shows(&mut app);
}

#[test]
fn a_shows_page_closing_leaves_focus_in_the_open_rail() {
    let mut app = quiz_show();
    app.press(Key::Left);
    app.press(Key::Down);
    assert!(app.shell.rail_open());
    let entry = app.focused();
    app.server.set_live_recordings(others());
    assert!(app.until(|a| a.route() == Some(&Route::LiveTv)), "the show's page stayed");
    app.advance(0.3);
    assert!(app.shell.rail_open());
    assert_eq!(app.focused(), entry);
    // Out of the rail, into the rows: on the newest recording.
    assert!(app.until(|a| a.shows("A New Film")), "not the recordings as they are");
    app.press(Key::Right);
    assert!(!app.shell.rail_open());
    let newest = app.id(&["recordings", "rows"]).with(1u64).with("row").with(32u64);
    assert_eq!(app.focused(), Some(newest));
}

#[test]
fn nothing_recorded_says_so_with_its_hint() {
    let mut app = TestApp::start();
    app.server.set_live_recordings(shared_case(
        "nothing plays yet: under way, to come and failed recordings leave every row empty",
    ));
    app.open(Route::LiveTv);
    assert!(app.until(|a| a.shows("Today")));
    for key in [Key::Up, Key::Right, Key::Right, Key::Ok] {
        app.press(key);
    }
    assert!(app.until(|a| a.shows("Nothing recorded yet")), "no empty state");
    assert!(app.shows("Programs recorded from the guide in Pley's web app show here."));
    assert!(!shows_heading(&app, "Recently recorded"));
    assert_eq!(app.focused(), Some(app.id(&["tabs", "recordings"])));
}

#[test]
fn a_failure_says_so_and_try_again_loads_them() {
    let mut app = TestApp::start();
    app.server.fail_live_recordings(true);
    app.open(Route::LiveTv);
    assert!(app.until(|a| a.shows("Today")));
    for key in [Key::Up, Key::Right, Key::Right, Key::Ok] {
        app.press(key);
    }
    assert!(app.until(|a| a.shows("The recordings didn't load")), "no error");
    assert!(app.shows("Try again"));
    app.server.fail_live_recordings(false);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(app.id(&["recordings", "retry", "action"])));
    app.press(Key::Ok);
    assert!(app.until(|a| shows_heading(a, "Recently recorded")), "Try again didn't load them");
}

//! Home against the fake server: what it shows first, where focus goes, what the keys open and
//! what it asks the server ahead.

mod common;

use std::time::{Duration, Instant};

use common::TestApp;
use pley_base::{Key, KeyEvent, Point, PointerEvent, Priority};
use pley_core::model::ItemDetail;
use pley_core::store::{HomeBanner, snapshot_keys};
use pley_fixtures::{Mode, ids};
use pley_home::HomeScreen;
use pley_shell::{ITEM_TTL, Route};
use pley_ui::InputEvent;

/// The app on Home with its rows in, and Continue Watching's titles.
fn home() -> (TestApp, Vec<i64>) {
    let mut app = TestApp::start();
    assert_eq!(app.route(), Some(&Route::Home));
    assert!(app.until(|a| a.shows("Resume")), "Home showed no hero");
    let cw = app.state.home().unwrap()[0].clone();
    assert!(cw.continue_watching(), "the first row is {}", cw.key);
    let ids = cw.items.iter().map(|i| i.id).collect();
    (app, ids)
}

fn resume(app: &TestApp) -> pley_ui::Id {
    HomeScreen::resume_id(app.page())
}

fn tile(app: &TestApp, row: &str, item: i64) -> pley_ui::Id {
    HomeScreen::tile_id(app.page(), row, item)
}

#[test]
fn home_opens_on_resume_of_continue_watchings_first_title() {
    let (mut app, cw) = home();
    assert!(app.until(|a| a.focused() == Some(resume(a))), "focus is on {:?}", app.focused());
    let first = app.state.home().unwrap()[0].items[0].clone();
    assert_eq!(first.id, cw[0]);
    assert!(app.shows(&first.title), "the hero isn't Continue Watching's first title");
    assert!(app.shows("Continue Watching"));
    // The hero's title is read ahead once focus has rested on Resume.
    let path = format!("/api/items/{}/prefetch", cw[0]);
    assert!(app.until(|a| !a.server.writes("POST", &path).is_empty()), "no read-ahead of the hero");
}

#[test]
fn down_enters_the_rows_and_up_comes_back_to_the_button_it_left() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Right);
    app.press(Key::Right);
    let info = app.id(&["hero", "info"]);
    assert_eq!(app.focused(), Some(info), "Right twice from Resume (From start, then Info)");
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(tile(&app, "continue_watching", cw[0])));
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(info));
}

#[test]
fn resting_on_a_tile_shows_it_and_reads_it_ahead() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Down);
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(tile(&app, "continue_watching", cw[2])));
    let path = format!("/api/items/{}/prefetch", cw[2]);
    // The info block names it at once, but the server is asked for nothing before focus rests
    // (400 ms)...
    let title = app.state.home().unwrap()[0].items[2].title.clone();
    assert!(app.list.texts().filter(|t| *t == title).count() >= 2, "the info block doesn't name {title}");
    assert!(app.server.writes("POST", &path).is_empty());
    // ...then the server reads it ahead, and the info block says what its details say.
    app.advance(0.4);
    assert!(app.until(|a| !a.server.writes("POST", &path).is_empty()), "no read-ahead of the rested tile");
    let detail = app.state.api().unwrap().item(cw[2]).unwrap();
    let rating = detail.content_rating.clone().expect("the fixture's movies have a content rating");
    assert!(app.until(|a| a.shows(&rating)), "the info block hasn't the details' content rating {rating}");
}

#[test]
fn a_held_key_changes_the_info_block_only_where_it_lands() {
    let (mut app, _) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    let key = format!("recently_added:{}", ids::MOVIES);
    let rows = app.state.home().unwrap().to_vec();
    let at = rows.iter().position(|h| h.key == key).expect("no row of the movies");
    let titles: Vec<String> = rows[at].items.iter().map(|i| i.title.clone()).collect();
    for _ in 0..=at {
        app.press(Key::Down);
    }
    // The info block's title and the tile's caption under it.
    let named = |app: &TestApp, title: &str| app.list.texts().filter(|t| *t == title).count() >= 2;
    assert!(named(&app, &titles[0]), "the info block doesn't name {}", titles[0]);
    let right = |pressed, repeat| InputEvent::Key(KeyEvent { key: Key::Right, pressed, repeat, code: 0 });
    app.frame(vec![right(true, false)]);
    app.advance(0.1);
    assert!(named(&app, &titles[1]), "a press alone shows the tile it goes to");
    // Held: focus moves on by itself and the info block stays on the tile of the press.
    for _ in 0..12 {
        app.time += 0.05;
        app.frame(vec![right(true, true)]);
        app.frame(Vec::new());
    }
    let held = app.focused();
    assert_ne!(held, Some(tile(&app, &key, rows[at].items[1].id)), "the held key never moved focus");
    assert!(app.list.texts().any(|t| t == titles[1]), "the info block followed a held key");
    app.frame(vec![right(false, false)]);
    app.advance(0.05);
    let landed =
        rows[at].items.iter().find(|i| app.focused() == Some(tile(&app, &key, i.id))).expect("no tile focused");
    assert!(named(&app, &landed.title), "the info block isn't about {}, where the key was let go", landed.title);
}

#[test]
fn the_pointer_changes_the_info_block_only_where_it_settles() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Down);
    app.advance(0.6);
    let titles: Vec<String> = app.state.home().unwrap()[0].items.iter().map(|i| i.title.clone()).collect();
    // The rows can have a title more than once: the info block names it once more.
    let times = |app: &TestApp, i: usize| app.list.texts().filter(|t| *t == titles[i]).count();
    let before = [0, 1, 2].map(|i| times(&app, i));
    let at = |app: &TestApp, i: usize| {
        let r = app.ui.rect(tile(app, "continue_watching", cw[i])).expect("the tile isn't drawn");
        InputEvent::Pointer(PointerEvent::Moved(Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)))
    };
    for i in [1, 2] {
        let moved = at(&app, i);
        app.frame(vec![moved]);
        app.advance(0.1);
        assert_eq!(app.focused(), Some(tile(&app, "continue_watching", cw[i])), "the pointer took no focus");
        assert_eq!([0, 1, 2].map(|i| times(&app, i)), before, "the info block followed the pointer over {}", titles[i]);
    }
    app.advance(0.4);
    let after = [before[0] - 1, before[1], before[2] + 1];
    assert_eq!([0, 1, 2].map(|i| times(&app, i)), after, "the info block isn't about where the pointer stopped");
}

#[test]
fn back_in_the_rows_goes_to_the_hero_and_the_rail_whose_right_lands_on_resume() {
    let (mut app, _) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Down);
    app.press(Key::Down);
    app.press(Key::Down);
    assert!(app.focused() != Some(resume(&app)));
    app.press(Key::Back);
    app.advance(0.3);
    assert!(app.shell.rail_open(), "the rail didn't open");
    assert_eq!(app.route(), Some(&Route::Home), "Back left Home");
    app.press(Key::Right);
    app.advance(0.3);
    assert!(!app.shell.rail_open());
    assert_eq!(app.focused(), Some(resume(&app)));
}

#[test]
fn a_tile_opens_its_page_and_its_actions() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Down);
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::Item { id: cw[0] }));
    app.press(Key::Back);
    app.advance(0.3);
    assert_eq!(app.route(), Some(&Route::Home));
    let held = tile(&app, "continue_watching", cw[0]);
    assert_eq!(app.focused(), Some(held), "focus didn't come back to the tile");
    // Its actions open in a side panel over Home, which stays the page, focus on the first.
    app.hold_ok();
    assert!(app.until(|a| a.shell.panel_open() && a.shows("Remove from Continue Watching")), "no actions panel");
    assert_eq!(app.route(), Some(&Route::Home));
    assert!(app.shows("Resume") && app.shows("Play from start"));
    assert_ne!(app.focused(), Some(held), "focus stayed on the tile under the panel");
    // Back closes it, focus back on the tile.
    app.press(Key::Back);
    app.advance(0.3);
    assert!(!app.shell.panel_open());
    assert_eq!(app.route(), Some(&Route::Home), "Back left Home");
    assert_eq!(app.focused(), Some(held), "focus didn't come back to the tile");
}

#[test]
fn a_choice_in_a_tiles_actions_runs_with_focus_back_on_the_tile() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Down);
    let held = tile(&app, "continue_watching", cw[0]);
    app.press(Key::Menu);
    assert!(app.until(|a| a.shell.panel_open()), "no actions panel");
    // Play from start, the second row: the player opens over Home, and Back comes to the tile.
    app.press(Key::Down);
    app.press(Key::Ok);
    match app.route() {
        Some(Route::Player(request)) => assert!(request.item_id == cw[0] && request.from_start),
        other => panic!("Play from start opened {other:?}"),
    }
    app.press(Key::Back);
    app.advance(0.3);
    assert_eq!(app.route(), Some(&Route::Home));
    assert!(!app.shell.panel_open(), "the panel came back with Home");
    assert_eq!(app.focused(), Some(held), "focus didn't come back to the tile");
}

#[test]
fn a_tile_its_actions_took_away_leaves_focus_to_its_neighbour() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Down);
    let held = tile(&app, "continue_watching", cw[0]);
    app.press(Key::Menu);
    assert!(app.until(|a| a.shell.panel_open() && a.shows("Remove from Continue Watching")), "no actions panel");
    // Resume, Play from start, Mark as watched, then Remove from Continue Watching.
    for _ in 0..3 {
        app.press(Key::Down);
    }
    app.press(Key::Ok);
    // The panel closes and focus is back on the tile before the title leaves the row.
    assert!(!app.shell.panel_open(), "the panel didn't close");
    assert_eq!(app.focused(), Some(held), "focus didn't come back to the tile");
    let path = format!("/api/continue-watching/{}", cw[0]);
    assert!(app.until(|a| !a.server.writes("DELETE", &path).is_empty()), "the change wasn't sent");
    app.state.refresh();
    assert!(app.until(|a| a.state.home().is_some_and(|h| h[0].items.first().map(|i| i.id) == Some(cw[1]))));
    app.advance(0.2);
    assert_eq!(app.focused(), Some(tile(&app, "continue_watching", cw[1])));
}

#[test]
fn a_book_being_heard_opens_its_page_and_leaves_continue_listening() {
    let mut app = TestApp::start_with_books();
    assert!(app.until(|a| a.shows("Resume")), "Home showed no hero");
    let rows = app.state.home().unwrap().to_vec();
    let at = rows.iter().position(|h| h.continue_listening()).expect("no Continue Listening");
    assert_eq!(rows[at].items.iter().map(|i| i.id).collect::<Vec<_>>(), [ids::BOOK]);
    assert!(app.until(|a| a.focused() == Some(resume(a))));
    for _ in 0..=at {
        app.press(Key::Down);
    }
    let book = tile(&app, "continue_listening", ids::BOOK);
    assert_eq!(app.focused(), Some(book));
    // Over the rows once focus rests there, as under its cover: the book and its writer.
    let twice = |a: &TestApp, text: &str| a.list.texts().filter(|t| *t == text).count() >= 2;
    assert!(
        app.until(|a| twice(a, "The Salt Road") && twice(a, "Mira Voss")),
        "the block over the rows isn't the book's"
    );
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::Book { id: ids::BOOK }));
    app.press(Key::Back);
    app.advance(0.3);
    assert_eq!(app.focused(), Some(book), "focus didn't come back to the book");
    app.press(Key::Menu);
    assert!(app.until(|a| a.shell.panel_open() && a.shows("Remove from Continue Listening")), "no actions panel");
    assert!(!app.shows("Add to playlist") && !app.shows("Mark as watched"));
    app.press(Key::Down);
    app.press(Key::Ok);
    let path = format!("/api/continue-watching/{}", ids::BOOK);
    assert!(app.until(|a| !a.server.writes("DELETE", &path).is_empty()), "the change wasn't sent");
    app.state.refresh();
    assert!(app.until(|a| a.state.home().is_some_and(|h| !h.iter().any(|r| r.continue_listening()))));
}

#[test]
fn resume_plays_the_hero_from_where_it_was_left() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Ok);
    match app.route() {
        Some(Route::Player(request)) => assert!(request.item_id == cw[0] && !request.from_start),
        other => panic!("Resume opened {other:?}"),
    }
}

#[test]
fn marking_the_hero_watched_tells_the_server() {
    let (mut app, cw) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["hero", "watched"])));
    app.press(Key::Ok);
    let path = format!("/api/items/{}/watched", cw[0]);
    assert!(app.until(|a| !a.server.writes("POST", &path).is_empty()), "the mark didn't reach the server");
    // Watched, it leaves Continue Watching.
    let gone = |a: &mut TestApp| {
        a.state
            .home()
            .is_some_and(|h| h.iter().filter(|h| h.continue_watching()).all(|h| h.items.iter().all(|i| i.id != cw[0])))
    };
    assert!(app.until(gone), "the watched title is still in Continue Watching");
}

/// The rows asked for before the mark was made say the title isn't watched.
#[test]
fn a_mark_on_the_hero_stands_as_an_older_home_comes() {
    let (mut app, cw) = home();
    assert!(app.until(|a| a.focused() == Some(resume(a)) && a.state.listening() && !a.state.busy()));
    for _ in 0..3 {
        app.press(Key::Right);
    }
    assert!(app.until(|a| a.shows("Mark as watched")));
    app.server.hold_back("/api/hubs/home");
    app.state.refresh();
    assert!(app.until(|a| a.server.holds_back()));
    app.press(Key::Ok);
    let path = format!("/api/items/{}/watched", cw[0]);
    assert!(app.until(|a| !a.server.writes("POST", &path).is_empty()), "the mark didn't reach the server");
    // The app hears that the mark was taken, and only then what was so before.
    let heard = Instant::now();
    app.until(|_| heard.elapsed() > Duration::from_millis(300));
    app.server.hold_back("/api/hubs/home");
    assert!(app.until(|a| a.server.holds_back()), "Home wasn't asked for again");
    app.advance(0.1);
    assert!(app.shows("Mark as unwatched"), "the mark went as the older rows came");
    app.server.let_go();
}

#[test]
fn a_slow_server_shows_nothing_then_the_skeleton_then_home() {
    let mut app = TestApp::start_with(Mode::Slow);
    app.advance(0.1);
    assert!(!app.shows("Resume"));
    let blocks = |app: &TestApp| {
        app.list
            .cmds
            .iter()
            .filter(|c| matches!(c, pley_base::Cmd::Fill { rect, .. } if rect.y == 422.0 && rect.h == 115.0))
            .count()
    };
    assert_eq!(blocks(&app), 0, "the skeleton showed before 300 ms");
    app.advance(0.3);
    assert_eq!(blocks(&app), 4, "no skeleton after 300 ms");
    app.server.set_mode(Mode::Normal).unwrap();
    assert!(app.until(|a| a.shows("Resume")), "Home never came");
    assert!(app.until(|a| a.focused() == Some(resume(a))), "Resume didn't take focus once Home came");
}

#[test]
fn a_server_out_of_reach_says_so_and_retry_asks_again() {
    let mut app = TestApp::start_with(Mode::Down);
    assert!(app.until(|a| a.shows("Can't reach your server")), "no notice");
    let retry = app.id(&["message", "action"]);
    assert!(app.until(|a| a.focused() == Some(retry)), "Retry hasn't focus: {:?}", app.focused());
    app.server.set_mode(Mode::Normal).unwrap();
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("Resume")), "Retry didn't bring Home");
}

#[test]
fn the_tile_focus_rests_on_gets_its_details_whatever_was_asked_ahead() {
    let (mut app, _) = home();
    app.until(|a| a.focused() == Some(resume(a)));
    let key = format!("recently_added:{}", ids::MOVIES);
    let rows = app.state.home().unwrap().to_vec();
    let at = rows.iter().position(|h| h.key == key).expect("no row of the movies");
    let movies: Vec<i64> = rows[at].items.iter().map(|i| i.id).collect();
    assert!(movies.len() >= 15, "the row has {} movies", movies.len());
    for _ in 0..=at {
        app.press(Key::Down);
    }
    assert_eq!(app.focused(), Some(tile(&app, &key, movies[0])));
    // A slow server: while the first answers are on their way, focus rests on tile after tile,
    // each wanting the next two ahead, more than the queue holds.
    app.server.set_mode(Mode::Slow).unwrap();
    for i in [0, 3, 6, 9, 12] {
        while app.focused() != Some(tile(&app, &key, movies[i])) {
            app.press(Key::Right);
        }
        app.advance(0.45);
    }
    assert!(app.until(|a| a.state.cached_item(movies[12]).is_some()), "the rested tile's details never came");
}

#[test]
fn the_heros_saved_details_show_while_the_server_is_away() {
    let (mut app, cw) = home();
    let detail = app.state.api().unwrap().item(cw[0]).unwrap();
    let rating = detail.content_rating.clone().expect("the fixture's movies have a content rating");
    assert!(app.until(|a| a.shows(&rating)), "the hero hasn't its details' content rating {rating}");
    // Home saved them as the title's page does.
    let (server, profile) = (app.state.server().unwrap().to_string(), app.state.profile().unwrap());
    let saved = snapshot_keys::item(cw[0]);
    let found = |a: &mut TestApp| a.state.snapshots().get::<ItemDetail>(&server, profile, &saved).is_some();
    assert!(app.until(found), "the hero's details weren't saved");
    // Later, the server away and the app's own cache of them gone: a new Home shows them from what
    // was saved.
    app.server.set_mode(Mode::Down).unwrap();
    app.time += ITEM_TTL + 1.0;
    app.open(Route::Home);
    // The hero waits the moment they take to read: its buttons never show without them.
    assert!(app.until(|a| a.shows("Resume")), "no hero");
    assert!(app.shows(&rating), "the hero showed before its saved details");
}

/// Home with the banner featuring titles, and what it features: their ids, in turn.
fn featuring() -> (TestApp, Vec<i64>) {
    let mut app = TestApp::start();
    app.state.update_settings(|s| s.home_banner = HomeBanner::Featured);
    assert!(app.until(|a| a.shows("NEW IN MOVIES")), "Home features nothing");
    // What is new is known at once; the top rated come after it.
    assert!(app.until(|a| a.focused() == Some(resume(a))), "focus is on {:?}", app.focused());
    let hubs = app.state.home().unwrap().to_vec();
    let newest = hubs.iter().find(|h| h.key.starts_with("recently_added")).unwrap();
    (app, newest.items.iter().map(|i| i.id).collect())
}

/// The title of the item `id`, from Home's rows.
fn title(app: &TestApp, id: i64) -> String {
    let hubs = app.state.home().unwrap();
    hubs.iter().flat_map(|h| &h.items).find(|i| i.id == id).unwrap().title.clone()
}

#[test]
fn the_banner_turns_to_the_next_title_and_starts_over_on_play() {
    let (mut app, newest) = featuring();
    let first = title(&app, newest[0]);
    assert!(app.shows(&first));
    // The next title's backdrop is on its way before its turn.
    let shows = app.state.home().unwrap().iter().filter(|h| h.key.starts_with("recently_added")).nth(1).unwrap();
    let next = format!("/items/{}/images/backdrop", shows.items[0].id);
    assert!(app.images.requests().iter().any(|(r, p)| r.url.contains(&next) && *p == Priority::Prefetch));
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["hero", "info"])));
    // A press starts the title's time over.
    app.advance(8.0);
    app.press(Key::Right);
    let list = app.id(&["hero", "list"]);
    assert_eq!(app.focused(), Some(list));
    app.advance(8.0);
    assert!(app.shows("NEW IN MOVIES"), "it turned before its time");
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(list), "Right left the last button");
    app.advance(9.6);
    assert!(!app.shows("NEW IN MOVIES") && app.shows("NEW IN TV SHOWS"), "it didn't turn to the next library's title");
    assert_eq!(app.focused(), Some(resume(&app)));
}

#[test]
fn the_dashes_turn_the_titles_and_down_goes_back_to_play() {
    let (mut app, _) = featuring();
    app.press(Key::Right);
    app.press(Key::Up);
    let dashes = app.id(&["hero", "dashes"]);
    assert_eq!(app.focused(), Some(dashes), "Up from the buttons");
    app.press(Key::Right);
    assert!(app.shows("NEW IN TV SHOWS"), "Right didn't turn to the next title");
    app.press(Key::Left);
    assert!(app.shows("NEW IN MOVIES"), "Left didn't turn back");
    app.press(Key::Ok);
    assert!(app.shows("NEW IN TV SHOWS"), "OK didn't turn to the next title");
    // The titles go on turning under them.
    app.advance(9.6);
    assert!(!app.shows("NEW IN TV SHOWS"));
    assert_eq!(app.focused(), Some(dashes));
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(resume(&app)));
}

#[test]
fn the_banner_has_top_rated_titles_among_the_new_ones() {
    let (mut app, _) = featuring();
    app.press(Key::Up);
    // Left from the first is the last, a top rated title's place.
    assert!(app.until(|a| {
        a.press(Key::Left);
        a.list.texts().any(|t| t.starts_with("TOP RATED IN "))
    }));
}

#[test]
fn the_banner_stands_still_in_the_rows_under_a_dialog_and_with_less_motion() {
    let (mut app, _) = featuring();
    app.press(Key::Down);
    app.advance(12.0);
    app.press(Key::Up);
    assert!(app.shows("NEW IN MOVIES"), "it turned while focus was in the rows");
    // "Exit Pley?" over the page: Back twice from the hero.
    app.press(Key::Back);
    app.press(Key::Back);
    assert!(app.until(|a| a.shows("Exit Pley?")));
    app.advance(12.0);
    assert!(app.shows("NEW IN MOVIES"), "it turned under a dialog");
    app.press(Key::Back);
    app.ui.set_reduced_motion(true);
    app.advance(12.0);
    assert!(app.shows("NEW IN MOVIES"), "it turned with Reduce motion on");
}

#[test]
fn the_banners_title_goes_on_my_list_and_off_it() {
    let (mut app, newest) = featuring();
    let path = format!("/api/watchlist/{}", newest[0]);
    app.press(Key::Right);
    app.press(Key::Right);
    assert!(app.shows("Add to My List"));
    app.press(Key::Ok);
    assert!(app.shows("In My List"), "the button doesn't say so at once");
    assert!(app.until(|a| !a.server.writes("PUT", &path).is_empty()), "the server wasn't told");
    app.press(Key::Ok);
    assert!(app.until(|a| !a.server.writes("DELETE", &path).is_empty()));
    assert!(app.until(|a| a.shows("Add to My List")));
}

/// Puts the banner's title on My List and takes it off again, while the server's answer to `path`,
/// asked for in between, is on its way. It comes last, and `path` is then asked for again.
fn on_my_list_and_off_it_before(path: impl Fn(i64) -> String) -> (TestApp, i64) {
    let (mut app, newest) = featuring();
    let (path, title) = (path(newest[0]), format!("/api/watchlist/{}", newest[0]));
    // Nothing from before the first press is on its way.
    assert!(app.until(|a| a.state.listening() && !a.state.busy() && a.state.cached_item(newest[0]).is_some()));
    app.press(Key::Right);
    app.press(Key::Right);
    app.server.hold_back(&path);
    app.press(Key::Ok);
    assert!(app.until(|a| !a.server.writes("PUT", &title).is_empty()));
    assert!(app.until(|a| a.server.holds_back()), "{path} wasn't asked for with the title on My List");
    app.press(Key::Ok);
    assert!(app.until(|a| !a.server.writes("DELETE", &title).is_empty()));
    // The app hears that the title is off the list, and only then what was so before.
    let heard = Instant::now();
    app.until(|_| heard.elapsed() > Duration::from_millis(300));
    app.server.hold_back(&path);
    assert!(app.until(|a| a.server.holds_back()), "{path} wasn't asked for again");
    (app, newest[0])
}

#[test]
fn details_from_before_a_title_left_my_list_dont_say_it_is_on_it() {
    let (mut app, _) = on_my_list_and_off_it_before(|id| format!("/api/items/{id}"));
    assert!(app.shows("Add to My List"), "the older answer counted");
    app.server.let_go();
    assert!(app.until(|a| a.shows("Add to My List")));
}

#[test]
fn rows_from_before_a_title_left_my_list_are_asked_for_again() {
    let (mut app, title) = on_my_list_and_off_it_before(|_| "/api/hubs/home".into());
    let listed = |a: &mut TestApp| {
        let row = a.state.home().unwrap().iter().find(|h| h.key == "my_list");
        row.is_some_and(|h| h.items.iter().any(|i| i.id == title))
    };
    assert!(listed(&mut app), "the older rows never came");
    app.server.let_go();
    assert!(app.until(|a| !listed(a)), "the title stayed in the row");
}

#[test]
fn without_a_banner_home_opens_on_its_rows() {
    let mut app = TestApp::start();
    app.state.update_settings(|s| s.home_banner = HomeBanner::Off);
    assert!(app.until(|a| a.shows("Continue Watching")));
    let first = app.state.home().unwrap()[0].items[0].clone();
    let held = tile(&app, "continue_watching", first.id);
    assert!(app.until(|a| a.focused() == Some(held)), "focus is on {:?}", app.focused());
    assert!(!app.shows("Info") && !app.list.texts().any(|t| t == "Resume"), "the hero is still there");
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(held), "Up left the first row");
    // Back goes to the rail as from any other page of rows, and Right comes back to the tile.
    app.press(Key::Back);
    app.advance(0.3);
    assert!(app.shell.rail_open());
    app.press(Key::Right);
    app.advance(0.3);
    assert_eq!(app.focused(), Some(held));
}

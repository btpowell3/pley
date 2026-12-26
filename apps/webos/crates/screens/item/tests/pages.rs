//! The title, actions and person pages against the fake server: what they show, where focus goes,
//! what they play and the changes they ask of the server.

mod common;

use common::TestApp;
use pley_base::{Cmd, Key, Point, PointerEvent};
use pley_core::model::{DynamicRange, ItemDetail, ItemKind, MediaFile, MediaStream, StreamKind, TitleKind};
use pley_core::store::snapshot_keys;
use pley_fixtures::{ids, request_titles};
use pley_kit::TileKind;
use pley_shell::{AppCx, PlayRequest, Requests, Route};
use pley_ui::{Id, InputEvent};

/// The fixture movie in progress for Alex.
const MOVIE: i64 = ids::PGS_MOVIE;
const MOVIE_TITLE: &str = "The Electric Harbor";

fn open_movie(app: &mut TestApp) {
    app.open(Route::Item { id: MOVIE });
    assert!(app.until(|a| a.shows(MOVIE_TITLE) && a.shows("Resume")), "the movie's page never showed");
}

fn open_show(app: &mut TestApp) {
    app.open(Route::Item { id: ids::SHOW });
    assert!(app.until(|a| a.shows("Resume S1 · E2")), "the show's page never offered its next episode");
}

fn played(app: &TestApp) -> Option<PlayRequest> {
    match app.route() {
        Some(Route::Player(r)) => Some(r.clone()),
        _ => None,
    }
}

#[test]
fn the_factory_draws_its_pages_only() {
    let mut app = TestApp::start();
    let mut requests = Requests::default();
    let mut cx = AppCx::new(&mut app.state, &mut requests, 0.0);
    let ours = [Route::Item { id: 1 }, Route::ItemActions { id: 1, continue_watching: true }, Route::Person { id: 2 }];
    for route in ours {
        assert!(pley_item::screen(&route, &mut cx).is_some(), "{route:?}");
    }
    for route in [Route::Home, Route::Artist { id: 1 }, Route::Album { id: 2, track_id: None }, Route::Playlists] {
        assert!(pley_item::screen(&route, &mut cx).is_none(), "{route:?}");
    }
}

#[test]
fn someone_in_the_cast_without_a_photo_shows_their_initials() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: ids::SAMPLE_1080P });
    app.until(|a| a.focused() == Some(a.id(&["buttons", "play"])));
    app.press(Key::Down);
    assert!(app.until(|a| a.shows("Priya Gallo")), "the cast never showed");
    assert!(app.shows("PG"), "Priya Gallo has no photo and no initials");
    assert!(app.shows("Umar Duval") && !app.shows("UD"), "initials over someone's photo");
}

#[test]
fn a_movie_in_progress_resumes_or_starts_over() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    assert_eq!(app.focused(), Some(app.id(&["buttons", "play"])));
    app.press(Key::Ok);
    let r = played(&app).expect("Resume opened no player");
    assert_eq!((r.item_id, r.from_start, r.start_ms), (MOVIE, false, None));

    app.press(Key::Back);
    assert!(app.until(|a| a.focused() == Some(a.id(&["buttons", "play"]))), "focus didn't come back to Resume");
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["buttons", "from-start"])));
    assert!(app.shows("From start"));
    app.press(Key::Ok);
    let r = played(&app).expect("From start opened no player");
    assert_eq!((r.item_id, r.from_start), (MOVIE, true));
}

#[test]
fn the_tracks_panel_picks_what_play_asks_for() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    // Resume, From start, watched, then Audio and subtitles.
    for _ in 0..3 {
        app.press(Key::Right);
    }
    assert_eq!(app.focused(), Some(app.id(&["buttons", "tracks"])));
    app.press(Key::Ok);
    assert!(app.modal() && app.shows("Audio and subtitles") && app.shows("Automatic (English)"));
    // Focus starts on the version in force; the second version is one row down.
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(app.modal(), "choosing a version closed the panel");
    app.press(Key::Back);
    assert!(app.until(|a| !a.modal() && a.focused() == Some(a.id(&["buttons", "tracks"]))));
    for _ in 0..3 {
        app.press(Key::Left);
    }
    app.press(Key::Ok);
    let r = played(&app).expect("Resume opened no player");
    assert_eq!(r.item_id, MOVIE);
    assert!(r.file_id.is_some_and(|f| f != ids::PGS_MOVIE_FILE), "the version picked wasn't asked for: {r:?}");
}

const TWO_VERSIONS: i64 = 9_000_001;
const TWO_VERSIONS_4K: i64 = 9_100_001;
const TWO_VERSIONS_1080P: i64 = 9_200_001;

/// A title kept from another page, with a Dolby Vision profile 7 4K version first (the server lists
/// the tallest first) and a 1080p HDR10 one: the fake TV decodes no profile 7, so it plays the
/// 1080p one as it is. The fake server doesn't have it: the page shows it as kept.
fn two_versions() -> ItemDetail {
    let video = |height, range, dv_profile| MediaStream {
        index: 0,
        kind: StreamKind::Video,
        codec: "hevc".into(),
        default: true,
        profile: Some("Main 10".into()),
        width: Some(height * 16 / 9),
        height: Some(height),
        frame_rate: Some(23.976),
        bit_depth: Some(10),
        dynamic_range: Some(range),
        dv_profile,
        dv_bl_compat: dv_profile.map(|_| 6),
        ..MediaStream::default()
    };
    let audio = |index, language: &str| MediaStream {
        index,
        kind: StreamKind::Audio,
        codec: "eac3".into(),
        language: Some(language.into()),
        default: index == 1,
        channels: Some(6),
        ..MediaStream::default()
    };
    let file = |id, v: MediaStream| MediaFile {
        id,
        width: v.width,
        height: v.height,
        streams: vec![v, audio(1, "eng"), audio(2, "fra")],
        ..MediaFile::default()
    };
    let mut d = ItemDetail::default();
    d.summary.id = TWO_VERSIONS;
    d.summary.kind = ItemKind::Movie;
    d.summary.title = "Two Versions".into();
    d.files = vec![
        file(TWO_VERSIONS_4K, video(2160, DynamicRange::DolbyVision, Some(7))),
        file(TWO_VERSIONS_1080P, video(1080, DynamicRange::Hdr10, None)),
    ];
    d
}

#[test]
fn the_page_shows_the_version_the_tv_plays_and_play_names_one_only_when_picked() {
    let mut app = TestApp::start();
    app.state.keep_item(two_versions());
    app.open(Route::Item { id: TWO_VERSIONS });
    // The TV's capabilities aren't known yet: the first shows, and the player picks.
    assert!(app.until(|a| a.shows("Two Versions") && a.shows("4K") && !a.shows("1080p")), "the page never showed");
    app.press(Key::Ok);
    assert_eq!(played(&app).map(|r| r.file_id), Some(None), "Play named a version none picked");

    app.press(Key::Back);
    app.state.probe_caps(false);
    assert!(
        app.until(|a| a.shows("1080p") && !a.shows("4K") && a.focused() == Some(a.id(&["buttons", "play"]))),
        "the 1080p version never showed"
    );
    app.press(Key::Ok);
    assert_eq!(played(&app).map(|r| r.file_id), Some(None), "Play named a version none picked");

    // A track picked keeps its version, and Play names it.
    app.press(Key::Back);
    assert!(app.until(|a| a.focused() == Some(a.id(&["buttons", "play"]))));
    // Play, watched, then Audio and subtitles.
    for _ in 0..2 {
        app.press(Key::Right);
    }
    assert_eq!(app.focused(), Some(app.id(&["buttons", "tracks"])));
    app.press(Key::Ok);
    assert!(app.modal() && app.shows("Automatic (English)"));
    // Focus starts on the version in force, the 1080p one; Automatic, then English, are below it.
    app.press(Key::Down);
    app.press(Key::Down);
    app.press(Key::Ok);
    app.press(Key::Back);
    assert!(app.until(|a| !a.modal() && a.focused() == Some(a.id(&["buttons", "tracks"]))));
    for _ in 0..2 {
        app.press(Key::Left);
    }
    app.press(Key::Ok);
    let r = played(&app).expect("Play opened no player");
    assert_eq!((r.file_id, r.audio_index), (Some(TWO_VERSIONS_1080P), Some(1)));
}

#[test]
fn holding_ok_on_play_opens_the_titles_actions() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    app.hold(Key::Ok, 0.7);
    assert!(app.modal(), "holding OK opened nothing");
    assert!(app.shows("Play from start") && app.shows("Mark as watched"));
    // My List and Continue Watching aren't offered on the title's own page.
    assert!(!app.shows("Add to My List") && !app.shows("Remove from Continue Watching"));
    assert_eq!(played(&app), None, "holding OK also played");
    app.press(Key::Back);
    assert!(app.until(|a| !a.modal() && a.focused() == Some(a.id(&["buttons", "play"]))));
}

#[test]
fn marking_watched_shows_at_once_and_tells_the_server() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    app.press(Key::Right);
    app.press(Key::Right);
    assert!(app.shows("Mark as watched"));
    app.press(Key::Ok);
    assert!(app.shows("Mark as unwatched"), "the mark didn't change at once");
    let path = format!("/api/items/{MOVIE}/watched");
    assert!(app.until(|a| !a.writes("POST", &path).is_empty()), "the server wasn't told");
    // Watched, the title plays from its start: the pill says Play and From start goes.
    assert!(app.until(|a| a.shows("Play") && !a.shows("Resume")));
}

#[test]
fn a_mark_the_server_took_stays_over_an_answer_asked_before_it() {
    let mut app = TestApp::start_with_threads(16);
    open_movie(&mut app);
    // The page asks again (another device changed something), and those answers take 800 ms.
    app.server.set_mode(pley_fixtures::Mode::Slow).unwrap();
    app.state.refresh();
    let start = std::time::Instant::now();
    app.until(|_| start.elapsed() > std::time::Duration::from_millis(200));
    // The mark goes at once, and the server takes it before that answer comes.
    app.server.set_mode(pley_fixtures::Mode::Normal).unwrap();
    app.press(Key::Right);
    app.press(Key::Right);
    app.press(Key::Ok);
    let path = format!("/api/items/{MOVIE}/watched");
    assert!(app.until(|a| !a.writes("POST", &path).is_empty()), "the server wasn't told");
    // The answer asked before the mark comes, then the one asked after it: the mark stays.
    let start = std::time::Instant::now();
    app.until(|a| {
        assert!(a.shows("Mark as unwatched"), "an answer from before the mark took it back");
        start.elapsed() > std::time::Duration::from_millis(1_500)
    });
    assert!(app.until(|a| a.shows("Play") && !a.shows("Resume")));
}

#[test]
fn the_info_block_follows_the_episode_in_focus_at_once() {
    let mut app = TestApp::start();
    open_show(&mut app);
    assert!(app.until(|a| a.shows("2. Episode 2")));
    app.press(Key::Down);
    app.tap(Key::Down);
    assert!(app.shows("Season 1 · Episode 2") && app.shows("Oct 10, 2025"));
    // Along the row, the metadata line changes with the rest: the episode's air date, not the last.
    app.tap(Key::Right);
    assert!(app.shows("Season 1 · Episode 3") && app.shows("Dec 12, 2025"));
    assert!(!app.shows("Oct 10, 2025"), "the metadata line stayed on the episode before");
}

#[test]
fn the_info_block_waits_for_where_a_held_key_lands() {
    let mut app = TestApp::start();
    open_show(&mut app);
    assert!(app.until(|a| a.shows("2. Episode 2")));
    app.press(Key::Down);
    app.press(Key::Down);
    app.press(Key::Left);
    assert!(app.shows("Season 1 · Episode 1"));
    app.key(Key::Right, true);
    assert!(app.shows("Season 1 · Episode 2"), "a press isn't followed at once");
    // Once the key repeats, the episodes it passes are left out until it is let go.
    app.repeat(Key::Right, 0.6);
    assert_eq!(app.focused(), Some(app.id(&["episodes"]).with(ids::SHOW_S1E3 as u64)));
    assert!(app.shows("Season 1 · Episode 2") && !app.shows("Season 1 · Episode 3"));
    app.key(Key::Right, false);
    app.advance(0.05);
    assert!(app.shows("Season 1 · Episode 3"), "the episode the key landed on isn't told of");
}

#[test]
fn a_show_goes_down_through_its_seasons_to_its_next_episode_and_back_up() {
    let mut app = TestApp::start();
    open_show(&mut app);
    assert!(app.until(|a| a.shows("Season 1") && a.shows("Season 2") && a.shows("2. Episode 2")));
    app.press(Key::Down);
    let season1 = app.id(&["tabs"]).with(ids::SHOW_SEASON_1 as u64);
    assert_eq!(app.focused(), Some(season1), "Down from the buttons didn't land on the season shown");
    app.press(Key::Down);
    let next = app.id(&["episodes"]).with(ids::SHOW_S1E2 as u64);
    assert_eq!(app.focused(), Some(next), "Down didn't land on the next episode");
    // The info block tells of it, its metadata line the episode's own. Over the tabs it says no
    // more than the show's title and metadata line.
    app.advance(0.5);
    let told = "Season 1 · Episode 2";
    assert!(app.shows(told));
    assert!(app.shows("Oct 10, 2025"), "the metadata line isn't the episode's");
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(season1));
    app.advance(0.5);
    assert!(!app.shows(told) && !app.shows("Oct 10, 2025"), "the info block kept the episode on the tabs");
    assert_eq!(info_block_summary(&app), None, "the info block says the show's summary on the tabs");
    // Resting on the next tab shows its season.
    app.press(Key::Right);
    app.advance(0.5);
    assert!(app.until(|a| a.focused() == Some(a.id(&["tabs"]).with(ids::SHOW_SEASON_2 as u64))));
    // Season 2's three episodes, none started, replace season 1's (whose second is in progress).
    let unstarted = |a: &TestApp| a.list.texts().filter(|t| *t == "20s").count();
    assert!(app.until(|a| unstarted(a) == 3), "season 2's episodes never came");
    app.press(Key::Down);
    let first = app.id(&["episodes"]).with(ids::SHOW_S2E1 as u64);
    assert!(app.until(|a| a.focused() == Some(first)), "season 2's episodes never took focus");
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::Item { id: ids::SHOW_S2E1 }));
}

#[test]
fn each_season_comes_back_to_the_episode_focus_was_on_in_it() {
    let mut app = TestApp::start();
    open_show(&mut app);
    assert!(app.until(|a| a.shows("Season 1") && a.shows("Season 2") && a.shows("2. Episode 2")));
    let tab = |a: &TestApp, id: i64| a.id(&["tabs"]).with(id as u64);
    let episode = |a: &TestApp, id: i64| a.id(&["episodes"]).with(id as u64);
    // Season 1 opens on the episode to watch; focus moves on to the third.
    app.press(Key::Down);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(episode(&app, ids::SHOW_S1E2)));
    app.press(Key::Right);
    let third = app.focused();
    assert_ne!(third, Some(episode(&app, ids::SHOW_S1E2)));
    // Season 2, never watched or visited, opens on its first episode.
    app.press(Key::Up);
    app.press(Key::Right);
    app.advance(0.5);
    assert!(app.until(|a| a.focused() == Some(tab(a, ids::SHOW_SEASON_2))));
    assert!(app.until(|a| a.list.texts().filter(|t| *t == "20s").count() == 3), "season 2's episodes never came");
    app.press(Key::Down);
    assert!(app.until(|a| a.focused() == Some(episode(a, ids::SHOW_S2E1))));
    // Back in season 1, focus comes back to its third episode. Down waits on the tab while the
    // season's episodes load, rather than skipping to the cast.
    app.press(Key::Up);
    app.press(Key::Left);
    app.advance(0.5);
    assert!(app.until(|a| a.focused() == Some(tab(a, ids::SHOW_SEASON_1))));
    let back = app.until(|a| {
        if a.focused() == Some(tab(a, ids::SHOW_SEASON_1)) {
            a.press(Key::Down);
        }
        a.focused() != Some(tab(a, ids::SHOW_SEASON_1))
    });
    assert!(back && app.focused() == third, "season 1 forgot its episode");
}

/// The fixtures' summary in the info block, which is drawn last, over the page: what comes after
/// the last title.
fn info_block_summary(app: &TestApp) -> Option<String> {
    let texts: Vec<&str> = app.list.texts().collect();
    let title = texts.iter().rposition(|t| *t == "Fixture Show").expect("the info block isn't there");
    texts[title..].iter().find(|t| t.starts_with("In Fixture Show")).map(|t| t.to_string())
}

#[test]
fn the_info_block_says_the_shows_summary_by_the_rows_under_its_episodes() {
    let mut app = TestApp::start();
    open_show(&mut app);
    assert!(app.until(|a| a.shows("2. Episode 2") && a.shows("Cast & Crew")));
    app.press(Key::Down);
    assert_eq!(info_block_summary(&app), None);
    app.press(Key::Down);
    let episodes = info_block_summary(&app);
    assert!(episodes.is_some());
    app.press(Key::Down);
    let show = info_block_summary(&app);
    assert!(show.is_some() && show != episodes, "the show's summary isn't over its cast");
}

/// Opens a show of many seasons ([`ids::LONG_SHOW`], [`ids::LONG_SHOW_TABS`]) and waits for the
/// episodes of its newest, the season a show not started opens on.
fn open_long_show(app: &mut TestApp, show: i64) {
    app.open(Route::Item { id: show });
    let newest = app.id(&["episodes"]).with(ids::long_show_episode(show, ids::LONG_SHOW_SEASONS, 1) as u64);
    assert!(app.until(|a| a.rect(newest).is_some()), "the newest season's episodes never came");
}

#[test]
fn a_show_of_many_seasons_lists_the_newest_first_and_opens_on_it() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW_TABS);
    let tab = |a: &TestApp, season| a.id(&["tabs"]).with(ids::long_show_season(ids::LONG_SHOW_TABS, season) as u64);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(tab(&app, 14)));
    // The first tab: Left leaves the page for the rail, as from any row's start.
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(tab(&app, 13)));
    // The last is Specials'.
    for _ in 0..13 {
        app.press(Key::Right);
    }
    assert_eq!(app.focused(), Some(tab(&app, 0)));
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(tab(&app, 0)));
}

#[test]
fn what_follows_the_buttons_shows_whole_with_the_page_at_rest() {
    let mut app = TestApp::start();
    let ends = |a: &TestApp, tile: Id, kind: TileKind| a.rect(tile).map(|r| r.y + kind.row_height(false));
    let whole = |end: Option<f32>| end.is_some_and(|y| y <= pley_ui::theme::CANVAS_H);
    // A show's season posters with their names, its episodes under their tabs, and an episode's
    // season.
    open_long_show(&mut app, ids::LONG_SHOW);
    let end = ends(&app, poster(&app, 14), TileKind::Poster);
    assert!(whole(end), "the season posters end at {end:?}");
    assert!(app.shows("Starring"));
    for page in [ids::SHOW, ids::SHOW_S1E2] {
        app.open(Route::Item { id: page });
        let tile = app.id(&["episodes"]).with(ids::SHOW_S1E2 as u64);
        assert!(app.until(|a| a.rect(tile).is_some()), "page {page}'s episodes never came");
        app.advance(0.2);
        let end = ends(&app, tile, TileKind::Episode);
        assert!(whole(end), "page {page}'s episodes end at {end:?}");
    }
    // A movie's Cast & Crew, which names those the line over the buttons would.
    open_movie(&mut app);
    let end = app.text_y("Cast & Crew").map(|y| y + TileKind::Person.row_height(true));
    assert!(whole(end), "the cast ends at {end:?}");
    assert!(!app.shows("Starring"), "the cast is named twice");
}

/// The poster of season `season` of the long show, and its episode `episode`'s tile.
fn poster(app: &TestApp, season: i64) -> Id {
    app.id(&["seasons"]).with(ids::long_show_season(ids::LONG_SHOW, season) as u64)
}

fn episode(app: &TestApp, season: i64, episode: i64) -> Id {
    app.id(&["episodes"]).with(ids::long_show_episode(ids::LONG_SHOW, season, episode) as u64)
}

/// How often the last frame drew `text`.
fn times(app: &TestApp, text: &str) -> usize {
    app.list.texts().filter(|t| *t == text).count()
}

#[test]
fn a_season_with_its_own_poster_shows_the_seasons_as_posters() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(poster(&app, 14)), "Down from the buttons didn't land on the season shown");
    app.advance(0.5);
    // On the seasons' line, each named with its episodes, the one shown over its episodes too.
    assert_eq!(app.rect(poster(&app, 14)).map(|r| (r.x, r.y)), Some((96.0, 218.0)));
    assert!(app.shows("4 episodes") && app.shows("Season 13"));
    assert_eq!(times(&app, "Season 14"), 2);
    // Resting on another shows its episodes under the row.
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(poster(&app, 13)));
    assert!(app.until(|a| a.rect(episode(a, 13, 1)).is_some()), "season 13's episodes never came");
    assert_eq!(times(&app, "Season 13"), 2);
    // Down goes into them, and Up comes back to the season they are of.
    app.press(Key::Down);
    app.advance(0.5);
    assert_eq!(app.focused(), Some(episode(&app, 13, 1)));
    assert_eq!(app.rect(episode(&app, 13, 1)).map(|r| r.y), Some(272.0));
    app.press(Key::Right);
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(poster(&app, 13)));
    assert_eq!(app.route(), Some(&Route::Item { id: ids::LONG_SHOW }));
}

#[test]
fn ok_on_a_season_goes_down_into_its_episodes() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    app.press(Key::Down);
    // Before focus has rested on it: it shows now, and focus goes into its episodes as they come.
    app.tap(Key::Right);
    app.tap(Key::Ok);
    assert!(app.until(|a| a.focused() == Some(episode(a, 13, 1))), "focus never went into the season");
    assert_eq!(app.route(), Some(&Route::Item { id: ids::LONG_SHOW }), "OK on a season opened a page");
    // On the season shown too, on the episode focus left in it.
    app.press(Key::Right);
    app.press(Key::Up);
    app.press(Key::Ok);
    assert_eq!(app.focused(), Some(episode(&app, 13, 2)));
}

#[test]
fn focus_that_moved_on_isnt_taken_into_the_season_chosen() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    app.press(Key::Down);
    app.server.set_mode(pley_fixtures::Mode::Slow).unwrap();
    // Season 10's episodes weren't asked for ahead: they take 800 ms.
    for _ in 0..4 {
        app.tap(Key::Right);
    }
    app.tap(Key::Ok);
    app.tap(Key::Up);
    let play = app.id(&["buttons", "play"]);
    assert_eq!(app.focused(), Some(play));
    assert!(app.until(|a| a.rect(episode(a, 10, 1)).is_some()), "season 10's episodes never came");
    app.advance(0.5);
    assert_eq!(app.focused(), Some(play), "the season took focus back");
}

#[test]
fn holding_ok_on_a_season_opens_its_actions() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    app.press(Key::Down);
    app.press(Key::Right);
    assert!(app.until(|a| a.rect(episode(a, 13, 1)).is_some()));
    app.hold(Key::Ok, 0.7);
    assert!(app.modal(), "holding OK opened nothing");
    assert!(app.shows("Play") && app.shows("Mark as watched") && app.shows("Go to show"));
    // Play, then Mark as watched: the season and its episodes show it at once.
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(app.until(|a| !a.modal() && a.focused() == Some(poster(a, 13))), "focus didn't come back to the season");
    let path = format!("/api/items/{}/watched", ids::long_show_season(ids::LONG_SHOW, 13));
    assert!(app.until(|a| !a.writes("POST", &path).is_empty()), "the server wasn't told");
    app.hold(Key::Ok, 0.7);
    assert!(app.shows("Mark as unwatched"), "the season isn't marked");
    app.press(Key::Back);
    // The show's next episode is now in another season: this one stays the one shown.
    app.advance(0.5);
    assert_eq!(times(&app, "Season 13"), 2);
    // Its episodes are marked too.
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(episode(&app, 13, 1)));
    app.hold(Key::Ok, 0.7);
    assert!(app.shows("Mark as unwatched"), "the season's episodes aren't marked");
}

/// The long show open on its long season, whose episode `next` is the one to watch.
fn long_season_at(next: i64) -> TestApp {
    let mut app = TestApp::start();
    let season = ids::LONG_SHOW_LONG_SEASON;
    let before = (0..season).map(|s| ids::long_show_season(ids::LONG_SHOW, s));
    let watched = (1..next).map(|e| ids::long_show_episode(ids::LONG_SHOW, season, e));
    for id in before.chain(watched) {
        app.state.api().unwrap().set_watched(id, true).unwrap();
    }
    app.open(Route::Item { id: ids::LONG_SHOW });
    assert!(app.until(|a| a.rect(episode(a, season, next)).is_some()), "the season to watch never came");
    app
}

/// OK on the long season just marked watched, whose eighth episode was next: once the server has
/// the mark, or before a slow one does.
fn enter_a_season_just_marked(slow: bool) {
    let season = ids::LONG_SHOW_LONG_SEASON;
    let mut app = long_season_at(8);
    assert_eq!(app.rect(episode(&app, season, 1)), None, "the whole season is on screen");
    if slow {
        app.server.set_mode(pley_fixtures::Mode::Slow).unwrap();
    }
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(poster(&app, season)));
    app.hold(Key::Ok, 0.7);
    app.press(Key::Down);
    app.press(Key::Ok);
    let path = format!("/api/items/{}/watched", ids::long_show_season(ids::LONG_SHOW, season));
    let marked = app.until(|a| !a.modal() && (slow || !a.writes("POST", &path).is_empty()));
    assert!(marked, "the season wasn't marked");
    app.advance(0.5);
    app.press(Key::Ok);
    app.advance(0.2);
    assert_eq!(app.focused(), Some(episode(&app, season, 1)));
}

#[test]
fn ok_on_a_season_marked_watched_goes_to_its_first_episode() {
    enter_a_season_just_marked(false);
}

#[test]
fn ok_on_a_season_marked_watched_goes_to_its_first_episode_before_a_slow_server_answers() {
    enter_a_season_just_marked(true);
}

#[test]
fn ok_on_a_season_goes_to_the_episode_that_is_next_by_now() {
    let season = ids::LONG_SHOW_LONG_SEASON;
    let mut app = long_season_at(1);
    // Seven episodes on, as after an evening of Up Next.
    for e in 1..=7 {
        let id = ids::long_show_episode(ids::LONG_SHOW, season, e);
        app.state.api().unwrap().set_watched(id, true).unwrap();
    }
    app.state.refresh();
    // Play names the next episode; the eighth is on screen before it is that one.
    let next = format!("Play S{season} · E8");
    assert!(app.until(|a| a.shows(&next) && a.rect(episode(a, season, 8)).is_some()), "the row stayed where it was");
    app.press(Key::Down);
    app.press(Key::Ok);
    app.advance(0.2);
    assert_eq!(app.focused(), Some(episode(&app, season, 8)));
}

#[test]
fn a_seasons_mark_gives_way_to_one_made_elsewhere_after_it() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    let beside = snapshot_keys::children(ids::long_show_season(ids::LONG_SHOW, 12));
    assert!(app.until(|a| a.kept(&beside)));
    app.press(Key::Down);
    app.advance(0.5);
    // Each poster's unwatched count.
    let counts = times(&app, "4");
    app.hold(Key::Ok, 0.7);
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(app.until(|a| !a.modal()));
    assert_eq!(times(&app, "4"), counts - 1, "the season's count is still on its poster");
    let season = ids::long_show_season(ids::LONG_SHOW, 14);
    assert!(app.until(|a| !a.writes("POST", &format!("/api/items/{season}/watched")).is_empty()));
    // Another device takes the mark back. The seasons beside aren't asked again until they show,
    // which doesn't keep this one's mark on.
    app.state.api().unwrap().set_watched(season, false).unwrap();
    app.state.refresh();
    assert!(app.until(|a| times(a, "4") == counts), "the season kept a mark another device took back");
}

#[test]
fn a_seasons_own_page_keeps_to_the_season_chosen_as_its_actions_open() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: ids::SHOW_SEASON_1 });
    let episode = |a: &TestApp, id: i64| a.id(&["episodes"]).with(id as u64);
    assert!(app.until(|a| a.rect(episode(a, ids::SHOW_S1E2)).is_some() && a.shows("Season 2")));
    app.press(Key::Down);
    app.press(Key::Right);
    assert!(app.until(|a| a.rect(episode(a, ids::SHOW_S2E1)).is_some()), "season 2's episodes never came");
    // Play's own actions are the page's season's, which doesn't bring its tab back.
    app.press(Key::Up);
    app.hold(Key::Ok, 0.7);
    assert!(app.modal());
    app.press(Key::Back);
    app.advance(0.5);
    assert!(app.rect(episode(&app, ids::SHOW_S2E1)).is_some(), "the page went back to its own season");
}

#[test]
fn a_seasons_own_page_has_no_row_of_posters() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: ids::long_show_season(ids::LONG_SHOW, 5) });
    assert!(app.until(|a| a.rect(episode(a, 5, 1)).is_some()), "the season's episodes never came");
    assert!(app.until(|a| a.kept(&snapshot_keys::children(ids::LONG_SHOW))));
    app.advance(0.2);
    assert_eq!(app.rect(poster(&app, 5)), None);
    // Its name over its episodes, and Down from the buttons goes straight to them.
    assert!(times(&app, "Season 5") >= 2, "no header over the season's episodes");
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(episode(&app, 5, 1)));
}

#[test]
fn the_seasons_beside_the_one_shown_are_asked_for_ahead_and_none_under_a_held_key() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    let kept = |a: &TestApp, season| a.kept(&snapshot_keys::children(ids::long_show_season(ids::LONG_SHOW, season)));
    assert!(app.until(|a| kept(a, 13) && kept(a, 12)), "the next seasons' episodes were never asked for");
    assert!(!kept(&app, 11), "a season further on was asked for");
    // Held, focus runs to Specials at the end: the seasons it passes are never asked for. Season 13
    // had its rest before the hold began (400 ms), so it shows, and season 11 is one beside it.
    app.press(Key::Down);
    app.hold(Key::Right, 1.2);
    assert_eq!(app.focused(), Some(poster(&app, 0)));
    assert!(app.until(|a| kept(a, 0) && kept(a, 1) && kept(a, 2)), "Specials or those beside never came");
    for passed in 3..=10 {
        assert!(!kept(&app, passed), "season {passed} was asked for on the way");
    }
    // One asked for ahead shows as soon as focus rests on it.
    app.press(Key::Left);
    assert_eq!(app.focused(), Some(poster(&app, 1)));
    app.advance(0.05);
    assert!(app.rect(episode(&app, 1, 1)).is_some(), "season 1 waited for its episodes");
}

#[test]
fn a_seasons_episodes_that_couldnt_be_had_are_asked_for_again() {
    let mut app = TestApp::start();
    let season = |n| ids::long_show_season(ids::LONG_SHOW, n);
    // Those asked for ahead, as the season shows.
    app.server.refuse_children(season(13), 1);
    open_long_show(&mut app, ids::LONG_SHOW);
    assert!(app.until(|a| a.kept(&snapshot_keys::children(season(12)))), "the next seasons weren't asked for ahead");
    assert_eq!(app.server.refusals_left(), 0);
    app.press(Key::Down);
    app.press(Key::Right);
    assert!(app.until(|a| a.rect(episode(a, 13, 1)).is_some()), "season 13 stayed empty");

    // Those of the season shown: Down goes past them, and OK asks again and goes in.
    app.server.refuse_children(season(10), 2);
    app.press(Key::Right);
    assert!(app.until(|a| a.server.refusals_left() == 1), "season 10 wasn't asked for ahead");
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(poster(&app, 10)));
    assert!(app.until(|a| a.server.refusals_left() == 0), "season 10 wasn't asked for as it showed");
    let past = app.until(|a| {
        a.press(Key::Down);
        a.focused() != Some(poster(a, 10))
    });
    assert!(past, "Down stayed on a season without its episodes");
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(poster(&app, 10)));
    app.press(Key::Ok);
    assert!(app.until(|a| a.focused() == Some(episode(a, 10, 1))), "OK didn't ask for season 10 again");
}

#[test]
fn the_pointer_on_an_episode_leaves_the_title_it_shows_under_readable() {
    let mut app = TestApp::start();
    open_show(&mut app);
    let tile = app.id(&["episodes"]).with(ids::SHOW_S1E2 as u64);
    assert!(app.until(|a| a.rect(tile).is_some()));
    app.advance(0.2);
    let r = app.rect(tile).unwrap();
    app.frame(vec![InputEvent::Pointer(PointerEvent::Moved(Point::new(r.x + r.w / 2.0, r.y + r.h / 2.0)))]);
    app.advance(0.6);
    assert_eq!(app.focused(), Some(tile));
    // The page stays where it is, so what the episode is about isn't said over the show's own text.
    assert_eq!(app.rect(tile), Some(r));
    assert!(!app.shows("Season 1 · Episode 2"), "the info block is drawn over the title");
}

#[test]
fn a_shows_play_plays_its_next_episode() {
    let mut app = TestApp::start();
    open_show(&mut app);
    app.press(Key::Ok);
    // The episode offered can be the one saved: Play then plays the one the server names.
    assert!(app.until(|a| played(a).is_some()), "Play opened no player");
    let r = played(&app).unwrap();
    assert_eq!((r.item_id, r.from_start, r.file_id), (ids::SHOW_S1E2, false, None));
}

#[test]
fn a_show_missing_seasons_offers_to_request_more_of_them() {
    let mut app = TestApp::start();
    open_show(&mut app);
    // The button comes once the server named the seasons left (season 3 of the fixture show).
    let more = app.id(&["buttons", "request-more"]);
    let reached = app.until(|a| {
        a.ui.request_focus(more);
        a.frame(Vec::new());
        a.focused() == Some(more)
    });
    assert!(reached, "Request more seasons never showed");
    assert!(app.until(|a| a.shows("Request more seasons")), "its label shows with focus");
    app.press(Key::Ok);
    let picker = Route::Title { kind: TitleKind::Show, tmdb_id: request_titles::SHOW_PARTIAL, pick: true };
    assert_eq!(app.route(), Some(&picker));
}

#[test]
fn without_requests_a_show_offers_no_more_seasons() {
    let mut app = TestApp::start();
    app.server.set_requests(false);
    app.state.load_requests(false);
    assert!(app.until(|a| a.state.request_summary().is_some_and(|s| !s.enabled)), "requests never went off");
    open_show(&mut app);
    let more = app.id(&["buttons", "request-more"]);
    let start = std::time::Instant::now();
    let reached = app.until(|a| {
        a.ui.request_focus(more);
        a.frame(Vec::new());
        a.focused() == Some(more) || start.elapsed() > std::time::Duration::from_secs(1)
    });
    assert!(reached && app.focused() != Some(more), "no button to request more seasons");
}

#[test]
fn a_shows_play_before_its_next_episode_is_known_plays_it_once_named() {
    let mut app = TestApp::start();
    // Every answer takes 800 ms: the show comes, then its next episode.
    app.server.set_mode(pley_fixtures::Mode::Slow).unwrap();
    app.open(Route::Item { id: ids::SHOW });
    assert!(app.until(|a| a.shows("Play")), "the show never came");
    app.press(Key::Ok);
    assert_eq!(played(&app), None, "Play went ahead without the next episode");
    assert!(app.until(|a| played(a).is_some()), "the next episode never played");
    assert_eq!(played(&app).map(|r| r.item_id), Some(ids::SHOW_S1E2));
    assert_ne!(app.toast(), Some("Nothing to play: this item has no media files."));
}

#[test]
fn an_extra_resumes_where_it_was_left() {
    let mut app = TestApp::start();
    // The fourth movie has a trailer, in the row under the hero.
    app.open(Route::Item { id: 4 });
    assert!(app.until(|a| a.shows("Extras")), "the extras never showed");
    app.press(Key::Down);
    app.press(Key::Ok);
    let r = played(&app).expect("the extra didn't play");
    assert_eq!((r.item_id, r.from_start), (2_001, false));
}

#[test]
fn details_have_a_heading_only_over_facts() {
    let headings = |studio: Option<&str>| {
        let mut app = TestApp::start();
        app.state.keep_item(ItemDetail { studio: studio.map(str::to_owned), ..two_versions() });
        app.open(Route::Item { id: TWO_VERSIONS });
        assert!(app.until(|a| a.shows("Two Versions")), "the page never showed");
        app.press(Key::Down);
        assert!(app.until(|a| a.shows("Versions")), "the versions never showed");
        app.shows("Details")
    };
    assert!(headings(Some("Northlight Films")));
    assert!(!headings(None), "nothing is under Details");
}

#[test]
fn an_episode_page_names_its_show_and_place() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: ids::SHOW_S1E2 });
    assert!(app.until(|a| a.shows("Fixture Show") && a.shows("S1 · E2 · Episode 2")));
    assert!(app.shows("Season 1"), "no header over the season's episodes");
    // More leads to the show and the season.
    while app.focused() != Some(app.id(&["buttons", "more"])) {
        let before = app.focused();
        app.press(Key::Right);
        assert_ne!(app.focused(), before, "More was never reached");
    }
    app.press(Key::Ok);
    assert!(app.shows("Go to show") && app.shows("Go to season") && app.shows("Your rating"));
}

#[test]
fn an_episode_page_marks_its_own_episode_and_ok_on_it_plays_it() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: ids::SHOW_S1E2 });
    assert!(app.until(|a| a.shows("2. Episode 2")));
    // Its caption is bold and the others' aren't, before focus is on it (the stub shaper's glyphs
    // name their weight).
    let weight = |a: &TestApp, caption: &str| {
        a.list.cmds.iter().find_map(|c| match c {
            Cmd::Text { layout, .. } if &*layout.text == caption => layout.glyphs.first().map(|g| g.font),
            _ => None,
        })
    };
    let (own, other) = (weight(&app, "2. Episode 2"), weight(&app, "3. Episode 3"));
    assert!(own > other && other.is_some(), "the page's own episode isn't marked: {own:?}, {other:?}");
    // The row opens on it, and OK there plays it, as Play does.
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(app.id(&["episodes"]).with(ids::SHOW_S1E2 as u64)));
    app.press(Key::Ok);
    assert!(app.until(|a| played(a).is_some()), "OK on the page's own episode played nothing");
    assert_eq!(played(&app).map(|r| r.item_id), Some(ids::SHOW_S1E2));
}

#[test]
fn another_episode_takes_the_pages_place_so_back_goes_to_the_show() {
    let mut app = TestApp::start();
    open_long_show(&mut app, ids::LONG_SHOW);
    app.press(Key::Down);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(episode(&app, 14, 1)));
    app.press(Key::Ok);
    let id = |n| ids::long_show_episode(ids::LONG_SHOW, 14, n);
    // From the show, an episode opens its page over it; from there, each one the next's place.
    for n in 1..=3 {
        assert_eq!(app.route(), Some(&Route::Item { id: id(n) }));
        assert!(app.until(|a| a.rect(episode(a, 14, n + 1)).is_some()), "episode {n}'s season never came");
        app.press(Key::Down);
        assert_eq!(app.focused(), Some(episode(&app, 14, n)));
        app.press(Key::Right);
        app.press(Key::Ok);
    }
    assert_eq!(app.route(), Some(&Route::Item { id: id(4) }));
    app.press(Key::Back);
    assert_eq!(app.route(), Some(&Route::Item { id: ids::LONG_SHOW }));
    assert_eq!(app.focused(), Some(episode(&app, 14, 1)), "the show didn't come back where it was left");
}

#[test]
fn a_tiles_actions_page_acts_and_closes() {
    let mut app = TestApp::start();
    app.open(Route::ItemActions { id: MOVIE, continue_watching: true });
    assert!(app.until(|a| a.shows(MOVIE_TITLE) && a.shows("Remove from Continue Watching")));
    for label in ["Resume", "Play from start", "Mark as watched", "Add to My List", "Add to playlist"] {
        assert!(app.shows(label), "no {label}");
    }
    // The first row has focus: two down is Mark as watched.
    app.press(Key::Down);
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(!matches!(app.route(), Some(Route::ItemActions { .. })), "the actions page didn't close");
    let path = format!("/api/items/{MOVIE}/watched");
    assert!(app.until(|a| !a.writes("POST", &path).is_empty()), "the change wasn't sent");
}

#[test]
fn a_tiles_actions_play_a_show_from_its_next_episode() {
    let mut app = TestApp::start();
    app.open(Route::ItemActions { id: ids::SHOW, continue_watching: false });
    // A show isn't in progress itself: its first action is Play.
    assert!(app.until(|a| a.shows("Fixture Show") && a.shows("Play") && !a.shows("Go to show")));
    app.press(Key::Ok);
    assert!(app.until(|a| played(a).is_some()), "the next episode never played");
    assert_eq!(played(&app).map(|r| r.item_id), Some(ids::SHOW_S1E2));
}

#[test]
fn a_person_page_starts_on_their_first_title() {
    let mut app = TestApp::start();
    app.open(Route::Person { id: 1 });
    assert!(app.until(|a| a.shows("Ada Abbott") && a.shows("Acting")), "the person never showed");
    assert!(app.shows("41 movies · 8 shows in your libraries"));
    let focused = app.focused().expect("nothing focused");
    app.press(Key::Ok);
    assert!(matches!(app.route(), Some(Route::Item { .. })), "OK didn't open a title: {:?}", app.route());
    app.press(Key::Back);
    assert!(app.until(|a| a.focused() == Some(focused)), "focus didn't come back to the title");
    // The menu key opens its actions over the page; Back gives focus back to the title.
    app.press(Key::Menu);
    assert!(app.until(|a| a.shell.panel_open() && a.shows("Add to playlist")), "no actions panel");
    assert_eq!(app.route(), Some(&Route::Person { id: 1 }));
    assert!(!app.shows("Remove from Continue Watching"));
    app.press(Key::Back);
    app.advance(0.3);
    assert!(!app.shell.panel_open());
    assert_eq!(app.focused(), Some(focused), "focus didn't come back to the title");
}

#[test]
fn a_tiles_actions_panel_plays_a_show_from_its_next_episode() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: ids::SHOW_S1E2 });
    assert!(app.until(|a| a.shows("Fixture Show")));
    // What a tile asks for: the show's actions over the page; Play is first.
    app.shell.navigate(
        pley_shell::NavCommand::TileActions { id: ids::SHOW, continue_watching: false },
        &mut app.state,
        &mut app.ui,
    );
    assert!(app.until(|a| a.shell.panel_open()), "no actions panel");
    app.press(Key::Ok);
    assert!(!app.shell.panel_open(), "the panel didn't close");
    assert!(app.until(|a| played(a).is_some()), "the next episode never played");
    assert_eq!(played(&app).map(|r| r.item_id), Some(ids::SHOW_S1E2));
}

#[test]
fn a_title_that_isnt_there_says_so() {
    let mut app = TestApp::start();
    app.open(Route::Item { id: 987_654_321 });
    assert!(app.until(|a| a.shows("Item not found")), "no message");
    assert!(app.shows("It may have been removed, or this profile can't see it."));
    app.press(Key::Ok);
    assert!(!matches!(app.route(), Some(Route::Item { .. })), "Back didn't leave the page");
}

#[test]
fn a_page_shows_still_blocks_until_the_title_comes() {
    let mut app = TestApp::start();
    app.server.set_mode(pley_fixtures::Mode::Slow).unwrap();
    app.open(Route::Item { id: ids::SAMPLE_1080P });
    assert!(!app.list.texts().any(|t| t == "Play" || t == "Resume"), "the page drew buttons before its title came");
    app.server.set_mode(pley_fixtures::Mode::Normal).unwrap();
    assert!(app.until(|a| a.shows("Play") || a.shows("Resume")), "the title never came");
}

#[test]
fn down_past_media_info_reads_on_and_up_takes_the_steps_back() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    let media = app.id(&["details", "media"]);
    for _ in 0..6 {
        if app.focused() == Some(media) {
            break;
        }
        app.press(Key::Down);
    }
    assert_eq!(app.focused(), Some(media), "Media info was never reached");
    app.press(Key::Ok);
    assert!(app.shows("Video") && app.shows("Codec"), "Media info didn't open");
    // Nothing below takes focus: Down reads on, and Up first takes that step back.
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(media));
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(media), "Up moved focus before the step was taken back");
    app.press(Key::Up);
    assert_ne!(app.focused(), Some(media), "Up never left Media info");
}

/// Moves focus to the movie's Media info, opens it and reads on `steps` times.
fn read_on_past_media_info(app: &mut TestApp, steps: usize) {
    let media = app.id(&["details", "media"]);
    for _ in 0..6 {
        if app.focused() == Some(media) {
            break;
        }
        app.press(Key::Down);
    }
    assert_eq!(app.focused(), Some(media), "Media info was never reached");
    app.press(Key::Ok);
    for _ in 0..steps {
        app.press(Key::Down);
    }
    app.advance(0.5);
    assert_eq!(app.focused(), Some(media));
}

/// Whether `text` was drawn on the screen, under the safe area's top.
fn on_screen(app: &TestApp, text: &str) -> bool {
    app.text_y(text).is_some_and(|y| (27.0..540.0).contains(&y))
}

#[test]
fn closing_media_info_while_reading_keeps_it_on_screen() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    read_on_past_media_info(&mut app, 4);
    // Closed, the details are much shorter: the page doesn't stay read on past their end.
    app.press(Key::Ok);
    app.advance(0.5);
    assert!(on_screen(&app, "Media info"), "Media info went off screen: {:?}", app.text_y("Media info"));
    // Up first takes back what reading is left, then leaves Media info.
    for _ in 0..4 {
        app.press(Key::Up);
    }
    assert_ne!(app.focused(), Some(app.id(&["details", "media"])), "Up never left Media info");
}

#[test]
fn moving_along_a_row_ends_reading() {
    let mut app = TestApp::start();
    open_show(&mut app);
    // The rows come from other threads, and the moves below go by the app's clock alone: they
    // start once More Like This is in (the page keeps it once it has drawn it).
    assert!(app.until(|a| a.kept(&snapshot_keys::related(ids::SHOW))), "More Like This never came");
    // More Like This is the last row that takes focus; its header comes to the rows' line.
    let header = |a: &TestApp| a.text_y("More Like This");
    for _ in 0..6 {
        if header(&app) == Some(172.0) {
            break;
        }
        app.press(Key::Down);
        app.advance(0.4);
    }
    assert_eq!(header(&app), Some(172.0), "More Like This never took focus");
    // Down reads on into the details under it, moving the row up.
    app.press(Key::Down);
    app.advance(0.5);
    assert!(header(&app).is_some_and(|y| y < 100.0), "reading on didn't move the page: {:?}", header(&app));
    // The next title brings the row back to its line.
    app.press(Key::Right);
    app.advance(0.5);
    assert_eq!(header(&app), Some(172.0), "the row stayed read on");
}

#[test]
fn down_at_the_end_of_a_panel_leaves_the_page_where_it_was() {
    let mut app = TestApp::start();
    open_movie(&mut app);
    let more = app.id(&["buttons", "more"]);
    while app.focused() != Some(more) {
        let before = app.focused();
        app.press(Key::Right);
        assert_ne!(app.focused(), before, "More was never reached");
    }
    app.press(Key::Ok);
    assert!(app.modal() && app.shows("5 stars"));
    // Past the panel's last row, Down has nowhere to go: the page behind doesn't read on.
    for _ in 0..12 {
        app.press(Key::Down);
    }
    app.press(Key::Back);
    assert!(app.until(|a| !a.modal() && a.focused() == Some(more)), "focus didn't come back to More");
    app.advance(0.5);
    assert!(on_screen(&app, MOVIE_TITLE), "the hero went off screen: {:?}", app.text_y(MOVIE_TITLE));
    assert!(app.text_y("Details").is_none_or(|y| y > 540.0), "the page behind the panel read on");
}

#[test]
fn a_shows_episodes_sit_28_under_its_season_tabs_as_on_android() {
    let mut app = TestApp::start();
    open_show(&mut app);
    assert!(app.until(|a| a.shows("Season 1") && a.shows("2. Episode 2")));
    app.press(Key::Down);
    app.advance(1.0);
    // The tabs come to rest at 218 (`TabsTop`), their 40 dp pills' labels at 229; the episode
    // tiles 28 under the pills (`TabsToTiles`), at 286, their captions 104 + 14 under that.
    assert_eq!(app.text_y("Season 1"), Some(229.0));
    assert_eq!(app.text_y("2. Episode 2"), Some(218.0 + 40.0 + 28.0 + 104.0 + 14.0));
}

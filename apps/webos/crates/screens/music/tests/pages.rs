//! The music pages against the fake server: what they open, where focus goes, and the music
//! playing on behind the pages opened over Now Playing.

mod common;

use std::time::Duration;

use common::TestApp;
use pley_base::product::with_product;
use pley_base::{Cmd, Icon, Key, Product};
use pley_core::model::{BookQueue, ProgressReport, ProgressState, parts_of};
use pley_fixtures::{CastBody, Mode, ServerEvent, ids};
use pley_music::{book_now, play_book};
use pley_player::music::Repeat;
use pley_shell::{AppCx, NavCommand, PlayRequest, Requests, Route};

/// The first album's tracks: ten of 20 s.
const FIRST_TRACK: i64 = ids::TRACK;

fn album(app: &mut TestApp, track_id: Option<i64>) {
    app.open(Route::Album { id: ids::ALBUM, track_id });
    assert!(app.until(|a| a.shows("Golden Summit")), "the album's tracks never showed");
}

fn playing(app: &mut TestApp) -> bool {
    app.until(|a| a.now_playing().is_some_and(|n| n.1))
}

#[test]
fn the_factory_draws_the_music_pages_only() {
    let mut app = TestApp::start();
    let mut requests = Requests::default();
    let mut cx = AppCx::new(&mut app.state, &mut requests, 0.0);
    let album = Route::Album { id: 2, track_id: Some(3) };
    for route in [Route::Artist { id: 1 }, album, Route::Book { id: 4 }, Route::NowPlaying] {
        assert!(pley_music::screen(&route, &mut cx).is_some(), "{route:?}");
    }
    for route in [Route::Home, Route::Item { id: 1 }, Route::Playlists, Route::Search { query: String::new() }] {
        assert!(pley_music::screen(&route, &mut cx).is_none(), "{route:?}");
    }
}

#[test]
fn an_albums_play_opens_now_playing_on_its_tracks() {
    let mut app = TestApp::start();
    album(&mut app, None);
    assert_eq!(app.focused(), Some(app.id(&["left", "buttons", "play"])));
    assert!(app.shows("1976 · 10 tracks · 3m"));
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    assert!(playing(&mut app), "the album never played");
    assert_eq!(app.now_playing().map(|n| n.0), Some(FIRST_TRACK));
    assert_eq!(app.music().unwrap().list().len(), 10);
    // Now Playing starts on Play/Pause, which pauses.
    assert!(app.until(|a| a.focused() == Some(a.id(&["controls", "play"]))));
    app.press(Key::Ok);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "Play/Pause didn't pause");
}

#[test]
fn an_album_opened_from_a_track_focuses_it_and_plays_from_it() {
    let mut app = TestApp::start();
    let fourth = FIRST_TRACK + 3;
    album(&mut app, Some(fourth));
    let line = app.id(&["tracks"]).with(fourth);
    assert!(app.until(|a| a.focused() == Some(line)), "the track it was opened from never took focus");
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    assert!(playing(&mut app));
    let m = app.music().unwrap();
    assert_eq!(m.now_playing().map(|n| (n.track.id, n.index)), Some((fourth, 3)));
}

#[test]
fn ok_on_the_track_playing_pauses_and_resumes_it() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    // The album again, over Now Playing, which keeps the music.
    album(&mut app, None);
    // Play is focused; Right past the buttons (Play, Shuffle, Now playing) reaches the
    // tracks, at the one playing.
    assert!(app.until(|a| a.focused() == Some(a.id(&["left", "buttons", "play"]))));
    for _ in 0..3 {
        app.press(Key::Right);
    }
    assert_eq!(app.focused(), Some(app.id(&["tracks"]).with(FIRST_TRACK)));
    app.press(Key::Ok);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "OK didn't pause the track playing");
    assert!(matches!(app.route(), Some(Route::Album { .. })), "pausing stays on the album");
    app.press(Key::Ok);
    assert!(playing(&mut app), "OK didn't resume it");
}

#[test]
fn an_artists_play_gathers_every_album_and_down_reaches_them() {
    let mut app = TestApp::start();
    app.open(Route::Artist { id: ids::ARTIST });
    assert!(app.until(|a| a.shows("Albums")), "the albums never showed");
    assert!(app.shows("Artist"));
    assert!(app.shows("4 albums · 40 tracks  ·  Ambient"));
    assert_eq!(app.focused(), Some(app.id(&["buttons", "play"])));

    // The newest album comes first; OK opens it.
    app.press(Key::Down);
    let newest = ids::ALBUM + 3;
    assert_eq!(app.focused(), Some(app.id(&["albums"]).with(newest as u64)));
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::Album { id: newest, track_id: None }));
    app.press(Key::Back);

    app.press(Key::Up);
    app.press(Key::Ok);
    assert!(app.until(|a| a.route() == Some(&Route::NowPlaying)), "Play never opened Now Playing");
    assert!(playing(&mut app));
    let m = app.music().unwrap();
    assert_eq!(m.list().len(), 40);
    assert_eq!(m.list()[0].id, FIRST_TRACK, "in the albums' own order");
    assert_eq!(m.list()[10].id, FIRST_TRACK + 10, "the second album follows the first");

    // The artist again over Now Playing: Now playing beside Shuffle goes back to it.
    app.open(Route::Artist { id: ids::ARTIST });
    assert!(app.until(|a| a.focused() == Some(a.id(&["buttons", "play"]))), "Play wasn't focused");
    assert!(app.shows("Silent Rivers"));
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["buttons", "now"])));
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
}

#[test]
fn leaving_now_playing_stops_the_music() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    // A page opened over Now Playing keeps it, and the music plays on.
    app.open(Route::Home);
    assert!(playing(&mut app), "a page over Now Playing stopped the music");
    app.press(Key::Back);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    // Back out of it stops the music: nothing is left to play.
    app.press(Key::Back);
    assert!(matches!(app.route(), Some(Route::Album { .. })));
    assert!(app.music().is_none(), "the music played on behind the album");
    // So does another page chosen in the rail.
    app.press(Key::Ok);
    assert!(playing(&mut app));
    app.shell.navigate(NavCommand::Reset(Route::Home), &mut app.state, &mut app.ui);
    app.frame(Vec::new());
    assert!(app.music().is_none(), "the music played on behind Home");
}

/// The middle of `icon` on the screen, down it.
fn middle(app: &TestApp, icon: Icon) -> f32 {
    let drawn = app.list.cmds.iter().find_map(|c| match c {
        Cmd::Icon { rect, icon: i, .. } if *i == icon => Some(rect.center().y),
        _ => None,
    });
    drawn.unwrap_or_else(|| panic!("no {icon:?} on the page"))
}

#[test]
fn now_playings_buttons_are_level_with_its_play_button() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    app.advance(1.0);
    let play = middle(&app, Icon::Pause);
    for icon in [Icon::Shuffle, Icon::SkipBack, Icon::SkipForward, Icon::Repeat] {
        assert_eq!(middle(&app, icon), play, "{icon:?} isn't level with Pause");
    }
}

#[test]
fn now_playing_seeks_skips_and_jumps() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));

    // The scrubber: Right 10 s on, Left back.
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(app.id(&["scrubber"])));
    let before = app.music().unwrap().position_ms();
    app.press(Key::Right);
    let after = app.music().unwrap().position_ms();
    assert!((after - before - 10_000).abs() < 1_000, "{before} → {after}");
    app.press(Key::Left);
    assert!(app.music().unwrap().position_ms() < 10_000);

    // The remote's Next, anywhere on the page.
    app.press(Key::Next);
    assert_eq!(app.now_playing().map(|n| n.0), Some(FIRST_TRACK + 1));

    // The queue: Down from the controls enters at the track playing; OK on the next one jumps.
    app.press(Key::Down);
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(app.id(&["queue"]).with(1usize)));
    app.press(Key::Down);
    app.press(Key::Ok);
    assert_eq!(app.now_playing().map(|n| n.0), Some(FIRST_TRACK + 2));
    assert!(app.shows("Up next"));

    // Up out of the queue and Down again lands on the line focused last, not the track playing.
    let queue = app.id(&["queue"]);
    for _ in 0..3 {
        app.press(Key::Up);
    }
    assert!(app.focused().is_some_and(|f| (0..10usize).all(|i| f != queue.with(i))), "focus stayed in the queue");
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(queue.with(0usize)));
}

#[test]
fn a_track_that_ends_gives_way_to_the_next_while_people_browse() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    album(&mut app, None);
    app.music().unwrap().seek_to(19_700);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK + 1, true))), "the next track never started on its own");
    assert!(matches!(app.route(), Some(Route::Album { .. })));
}

#[test]
fn music_playing_as_the_app_leaves_plays_on_where_it_was_when_it_is_back() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    app.music().unwrap().seek_to(8_000);
    let now = app.time;
    app.shell.visible(false, &mut app.state, &mut app.ui, now);
    app.frame(Vec::new());
    assert_eq!(app.now_playing(), Some((FIRST_TRACK, false)), "the music played on behind the TV's Home");
    app.shell.visible(true, &mut app.state, &mut app.ui, now);
    assert!(playing(&mut app), "the music didn't play on as the app came back");
    assert!(app.music().unwrap().position_ms() >= 7_000, "it started over instead of where it was");
}

#[test]
fn leaving_the_app_paused_keeps_the_music_paused_and_play_comes_back_there() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    app.music().unwrap().seek_to(8_000);
    app.press(Key::Pause);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "Pause didn't pause");
    let now = app.time;
    app.shell.visible(false, &mut app.state, &mut app.ui, now);
    app.frame(Vec::new());
    app.shell.visible(true, &mut app.state, &mut app.ui, now);
    app.advance(0.3);
    assert_eq!(app.now_playing(), Some((FIRST_TRACK, false)), "paused music played as the app came back");
    // Its place still shows, and the scrubber moves it without playing (the TV's engine let go
    // of the track and knows no place by then).
    let held = app.player().unwrap().position_ms();
    assert!((7_000..9_000).contains(&held), "{held}");
    app.press(Key::Up);
    app.press(Key::Right);
    assert_eq!(app.player().unwrap().position_ms(), held + 10_000);
    app.press(Key::Left);
    assert_eq!(app.player().unwrap().position_ms(), held);
    assert_eq!(app.now_playing(), Some((FIRST_TRACK, false)), "a seek played it");
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(playing(&mut app), "Play didn't start the music again");
    assert!(app.music().unwrap().position_ms() >= 7_000, "it started over instead of where it was");
}

#[test]
fn pause_pressed_while_the_track_starts_opens_it_paused() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert_eq!(app.route(), Some(&Route::NowPlaying));
    let starting = app.music().unwrap().now_playing().is_some_and(|n| n.loading && !n.playing);
    assert!(starting, "the track was already playing");
    app.press(Key::Pause);
    let opened = |a: &mut TestApp| a.music().unwrap().now_playing().is_some_and(|n| !n.loading && !n.playing);
    assert!(app.until(opened), "the track never opened paused");
    std::thread::sleep(Duration::from_millis(300));
    app.until(|_| true);
    assert_eq!(app.now_playing(), Some((FIRST_TRACK, false)), "it played on");
    assert!(app.music().unwrap().position_ms() < 1_000);
    // Play/Pause then plays it.
    app.press(Key::PlayPause);
    assert!(playing(&mut app));
}

#[test]
fn the_remotes_media_keys_work_on_every_page_but_a_players() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    // Home, a page of another crate (the shell's placeholder here).
    app.open(Route::Home);
    app.press(Key::PlayPause);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "Play/Pause didn't pause on Home");
    app.press(Key::Play);
    assert!(playing(&mut app), "Play didn't play on Home");
    app.press(Key::Stop);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "Stop didn't pause the music");
    assert_eq!(app.music().unwrap().list().len(), 10, "Stop let go of the queue");
    // A video's player keeps them for itself.
    app.press(Key::Play);
    assert!(playing(&mut app));
    app.open(Route::Player(PlayRequest::item(ids::SAMPLE_1080P)));
    app.press(Key::Next);
    assert_eq!(app.now_playing().map(|n| n.0), Some(FIRST_TRACK), "Next skipped the music under a player");
}

#[test]
fn the_remotes_media_keys_work_on_the_album_and_the_artist() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    album(&mut app, None);
    app.press(Key::PlayPause);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "Play/Pause didn't pause on the album");
    app.press(Key::Next);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK + 1, true))), "Next didn't play the next track");
    app.open(Route::Artist { id: ids::ARTIST });
    assert!(app.until(|a| a.shows("Albums")));
    app.press(Key::Pause);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK + 1, false))), "Pause didn't pause on the artist");
}

#[test]
fn now_playing_without_music_says_so() {
    let mut app = TestApp::start();
    app.open(Route::NowPlaying);
    assert!(app.shows("Nothing is playing"));
    assert!(app.shows("Play an album or an artist and it shows here."));
    assert_eq!(app.focused(), Some(app.id(&["message"])));
    let below = app.shell.routes().len();
    app.press(Key::Ok);
    assert_eq!(app.shell.routes().len(), below - 1, "Back didn't close the page");
}

#[test]
fn an_album_that_isnt_there_says_so() {
    let mut app = TestApp::start();
    app.open(Route::Album { id: 999_999, track_id: None });
    assert!(app.until(|a| a.shows("Album not found")));
    assert!(app.shows("It may have been removed, or this profile can't see it."));
    assert!(app.shows("Back"));
}

/// The session the music plays in once the server lists it with what it obeys, and the event
/// stream it hears the remote on is open.
fn remote_session(app: &mut TestApp) -> String {
    let mut found = None;
    let heard = app.until(|a| {
        let playing = a.music().and_then(|m| m.session_id().map(str::to_string));
        found = a.server.sessions_of(ids::ALEX).into_iter().find(|s| {
            s["session_id"].as_str() == playing.as_deref() && s["controls"].as_array().is_some_and(|c| c.len() == 6)
        });
        found.is_some() && a.server.event_listeners() > 0
    });
    assert!(heard, "the music never said it obeys the remote, or the events never connected");
    let session = found.unwrap();
    assert_eq!(session["device_kind"], "tv");
    session["session_id"].as_str().unwrap().to_string()
}

fn remote(session: &str, command: &str) -> ServerEvent {
    ServerEvent::PlayerCommand {
        session_id: session.into(),
        command: command.into(),
        position_ms: None,
        offset_ms: None,
        stream_index: None,
        quality: None,
    }
}

#[test]
fn the_remote_reaches_the_music_playing_behind_other_pages() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    app.open(Route::Home);
    let session = remote_session(&mut app);
    app.server.emit(remote(&session, "pause"));
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))), "the remote's pause didn't pause");
    app.server.emit(remote(&session, "play"));
    assert!(playing(&mut app), "the remote's play didn't play");
    app.server.emit(remote(&session, "next"));
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK + 1, true))), "the remote's next didn't play the next");
    // The track before's session is gone: its commands do nothing.
    app.server.emit(remote(&session, "next"));
    app.advance(0.5);
    assert_eq!(app.now_playing().map(|n| n.0), Some(FIRST_TRACK + 1));
    let second = remote_session(&mut app);
    app.server.emit(remote(&second, "previous"));
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, true))), "the remote's previous didn't go back");
}

#[test]
fn a_cast_track_plays_its_album_from_it_in_now_playing() {
    let mut app = TestApp::start();
    let id = app.state.install_id().to_string();
    let receiving = |a: &TestApp| a.server.receivers_of(ids::ALEX).iter().any(|r| r["receiver_id"] == *id);
    assert!(app.until(|a| receiving(a)), "the TV never took casts");
    let fourth = CastBody { start_ms: Some(5_000), ..CastBody::item(FIRST_TRACK + 3) };
    assert_eq!(app.server.cast(ids::ALEX, &id, &fourth, Some("pleyAndroid/0.1.5 (Android 14; phone)")), 202);
    assert!(app.until(|a| a.route() == Some(&Route::NowPlaying)), "Now Playing never opened");
    assert!(app.until(|a| a.shows("Playing from Pley for Android")), "no word of where it came from");
    assert!(playing(&mut app), "the track never played");
    let m = app.music().unwrap();
    assert_eq!(m.now_playing().map(|n| (n.track.id, n.index, n.count)), Some((FIRST_TRACK + 3, 3, 10)));
    assert!(m.position_ms() >= 5_000, "it started at the track's start: {}", m.position_ms());
}

#[test]
fn the_remotes_pause_while_the_track_starts_opens_it_paused() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    let session = remote_session(&mut app);
    let starting = app.music().unwrap().now_playing().is_some_and(|n| n.loading && !n.playing);
    assert!(starting, "the track was already playing");
    app.server.emit(remote(&session, "pause"));
    let opened = |a: &mut TestApp| a.music().unwrap().now_playing().is_some_and(|n| !n.loading && !n.playing);
    assert!(app.until(opened), "the track never opened paused");
    std::thread::sleep(Duration::from_millis(300));
    app.until(|_| true);
    assert_eq!(app.now_playing(), Some((FIRST_TRACK, false)), "it played on");
    // The remote's Play then plays it.
    app.server.emit(remote(&session, "play"));
    assert!(playing(&mut app), "the remote's play didn't play");
}

#[test]
fn on_an_xbox_the_music_plays_on_as_people_leave_now_playing() {
    with_product(Product::Xbox, || {
        let mut app = TestApp::start();
        album(&mut app, None);
        app.press(Key::Ok);
        assert!(playing(&mut app));
        app.press(Key::Back);
        assert!(matches!(app.route(), Some(Route::Album { .. })));
        app.shell.navigate(NavCommand::Reset(Route::Home), &mut app.state, &mut app.ui);
        app.advance(0.3);
        assert_eq!(app.now_playing(), Some((FIRST_TRACK, true)), "leaving Now Playing stopped the music");
        app.press(Key::Next);
        assert_eq!(app.now_playing().map(|n| n.0), Some(FIRST_TRACK + 1));
    });
}

/// Lets go of the app as the system does, 8 s into the album's second track.
fn ended_in_the_second_track(route: Route) -> TestApp {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    app.press(Key::Next);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK + 1, true))));
    app.player().unwrap().seek_to(8_000);
    let now = app.time;
    app.shell.visible(false, &mut app.state, &mut app.ui, now);
    app.again(route)
}

#[test]
fn music_waits_paused_where_it_was_after_the_system_ended_the_app() {
    let mut app = ended_in_the_second_track(Route::Profiles);
    // Not while who is watching is asked: it may be another profile, or need its PIN.
    std::thread::sleep(Duration::from_millis(200));
    app.advance(0.5);
    assert!(app.music().is_none(), "it came back before a profile was picked");
    app.shell.navigate(NavCommand::Reset(Route::Home), &mut app.state, &mut app.ui);
    assert!(app.until(|a| a.music().is_some()), "the music didn't come back");
    assert_eq!(app.now_playing(), Some((FIRST_TRACK + 1, false)));
    let at = app.player().unwrap().position_ms();
    assert!((8_000..9_000).contains(&at), "{at}");
    assert_eq!(app.music().unwrap().list().len(), 10);
    assert!(app.music().unwrap().session_id().is_none(), "a session was asked for");
    app.press(Key::Play);
    assert!(playing(&mut app), "Play didn't play it");
    assert!(app.player().unwrap().position_ms() >= at);
}

#[test]
fn music_people_stopped_doesnt_come_back() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    app.press(Key::Back);
    assert!(app.music().is_none());
    // What was asked of the device's storage before is done by the time this is.
    app.state.tasks().spawn_store(|| ()).wait(Duration::from_secs(5)).unwrap();
    let mut app = app.again(Route::Home);
    // What was kept is looked for once the profile is known.
    assert!(app.until(|a| a.state.profile().is_some()));
    app.advance(0.1);
    app.state.tasks().spawn_store(|| ()).wait(Duration::from_secs(5)).unwrap();
    app.advance(0.5);
    assert!(app.music().is_none());
}

#[test]
fn the_devices_controls_hear_what_plays_and_when_it_stops() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    let title = app.music().unwrap().now_playing().unwrap().track.title.clone();
    let told = app.device.take_now_playing();
    let [Some(now)] = &told[..] else { panic!("told more than once, or nothing: {told:?}") };
    assert_eq!((&now.title, now.music, now.paused, now.next, now.previous), (&title, true, false, true, true));
    // With the album's cover, and how far it is.
    let cover = now.cover.as_ref().expect("no cover");
    assert!(cover.from.fetch(&cover.url).is_ok_and(|bytes| !bytes.is_empty()), "{}", cover.url);
    let length = app.music().unwrap().duration_ms();
    assert!(app.device.now_at().is_some_and(|p| p.of_ms == length && p.at_ms < length), "{:?}", app.device.now_at());
    // The controls' ▶▶ skips 10 seconds.
    let from = app.music().unwrap().position_ms();
    app.press(Key::FastForward);
    app.advance(0.3);
    assert!(app.device.now_at().is_some_and(|p| p.at_ms >= from + 10_000), "{:?}", app.device.now_at());
    app.press(Key::PlayPause);
    assert!(app.until(|a| a.now_playing() == Some((FIRST_TRACK, false))));
    assert_eq!(app.device.take_now_playing().last().unwrap().as_ref().map(|n| n.paused), Some(true));
    // A video takes over: it says what plays from then on.
    app.open(Route::Player(PlayRequest::item(ids::SAMPLE_1080P)));
    app.state.music.as_mut().unwrap().pause();
    app.advance(0.3);
    assert_eq!(app.device.take_now_playing(), [None]);
    app.press(Key::Back);
    app.advance(0.3);
    assert_eq!(app.device.take_now_playing().last().unwrap().as_ref().map(|n| n.paused), Some(true));
    app.press(Key::Back);
    assert_eq!(app.device.take_now_playing(), [None]);
}

#[test]
fn repeat_goes_from_the_queue_to_the_track_to_nothing() {
    let mut app = TestApp::start();
    album(&mut app, None);
    app.press(Key::Ok);
    assert!(playing(&mut app));
    let repeat = |app: &mut TestApp, key| {
        app.press(key);
        app.music().unwrap().now_playing().unwrap().repeat
    };
    assert_eq!(repeat(&mut app, Key::Right), Repeat::Off);
    assert_eq!(repeat(&mut app, Key::Right), Repeat::Off);
    assert_eq!(app.focused(), Some(app.id(&["controls", "repeat"])));
    app.advance(0.3);
    assert!(app.shows("Repeat"));
    assert_eq!(repeat(&mut app, Key::Ok), Repeat::All);
    app.advance(0.3);
    assert!(app.shows("Repeat this track"));
    assert_eq!(repeat(&mut app, Key::Ok), Repeat::One);
    assert!(app.shows("Stop repeating"));
    assert_eq!(repeat(&mut app, Key::Ok), Repeat::Off);
}

/// Plays the fake server's `book` from `from_ms` into its part `start`, in Now Playing.
fn book(app: &mut TestApp, book: i64, start: usize, from_ms: i64) {
    let (details, parts) = {
        let api = app.state.api().unwrap();
        (api.item(book).unwrap(), parts_of(&api.children(book).unwrap().items))
    };
    let queue = BookQueue::at(&details.summary, parts, start, from_ms).unwrap();
    assert!(app.with_cx(|cx| play_book(cx, queue)));
    app.open(Route::NowPlaying);
}

#[test]
fn a_book_goes_by_its_chapters_and_its_own_controls() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK_SHORT_CHAPTERS, 0, 0);
    assert!(playing(&mut app));
    let chapter = |a: &mut TestApp| a.player().unwrap().chapter().map(|(i, _)| i);
    assert!(app.until(|a| chapter(a) == Some(0)), "its chapters were never read");
    // Left of Play: Previous, then back 15 seconds.
    app.press(Key::Left);
    app.press(Key::Left);
    assert_eq!(app.focused(), Some(app.id(&["controls", "back"])));
    app.press(Key::Right);
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["controls", "play"])));
    assert!(app.with_cx(book_now).is_some_and(|n| n.playing));
    // Next, on the page and on the remote: the next chapter, by its name.
    app.press(Key::Right);
    app.press(Key::Ok);
    assert_eq!(chapter(&mut app), Some(1));
    let at = app.player().unwrap().position_ms();
    assert!((ids::BOOK_SHORT_CHAPTER_2_MS..ids::BOOK_SHORT_CHAPTER_2_MS + 1_000).contains(&at), "{at}");
    let name = app.player().unwrap().chapter().and_then(|(_, c)| c.title.clone()).unwrap();
    assert!(app.shows(&name), "the title isn't the chapter's");
    // Forward 30 seconds stays in the part; Previous goes back by chapter.
    app.press(Key::Right);
    assert_eq!(app.focused(), Some(app.id(&["controls", "forward"])));
    app.press(Key::Previous);
    assert_eq!(chapter(&mut app), Some(0));
    // Speed: each OK the next one, kept on the device.
    app.press(Key::Right);
    app.advance(0.3);
    assert!(app.shows("Speed 1×"));
    app.press(Key::Ok);
    assert!(app.shows("Speed 1.25×"));
    app.state.tasks().spawn_store(|| ()).wait(Duration::from_secs(5)).unwrap();
    assert_eq!(app.state.store().get::<f32>("pley.bookSpeed"), Some(1.25));
}

#[test]
fn a_book_brought_back_goes_to_where_the_profile_is_in_it() {
    let mut app = TestApp::start_with_books();
    // Played before the server has said who is signed in, it is kept once that is known.
    book(&mut app, ids::BOOK, 3, 60_000);
    assert!(app.until(|a| a.state.profile().is_some()) && playing(&mut app));
    let now = app.time;
    app.shell.visible(false, &mut app.state, &mut app.ui, now);
    // Heard on another device since, in the part before.
    let third = {
        let api = app.state.api().unwrap();
        let third = parts_of(&api.children(ids::BOOK).unwrap().items)[2].id;
        let report = ProgressReport { position_ms: 900_000, state: ProgressState::Stopped, ..Default::default() };
        api.progress(third, &report).unwrap();
        third
    };
    let mut app = app.again(Route::Home);
    let place = |a: &mut TestApp| {
        let at = a.player().map(|p| p.position_ms());
        a.now_playing().zip(at)
    };
    assert!(app.until(|a| place(a) == Some(((third, false), 900_000))), "{:?}", place(&mut app));
}

#[test]
fn a_book_the_server_cant_place_waits_where_it_was() {
    let mut app = TestApp::start_with_books();
    book(&mut app, ids::BOOK, 3, 60_000);
    assert!(app.until(|a| a.state.profile().is_some()) && playing(&mut app));
    let part = app.now_playing().unwrap().0;
    let now = app.time;
    app.shell.visible(false, &mut app.state, &mut app.ui, now);
    app.server.set_mode(Mode::Down).unwrap();
    let mut app = app.again(Route::Home);
    assert!(app.until(|a| a.music().is_some()), "the book didn't come back");
    app.advance(0.5);
    assert_eq!(app.now_playing(), Some((part, false)));
    let at = app.player().unwrap().position_ms();
    assert!((60_000..62_000).contains(&at), "{at}");
}

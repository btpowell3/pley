//! The live player against the fake server, on the simulator's engine: tuning, changing channel
//! round the category, typed numbers, the controls, the channel list beside the picture, and every
//! connection in use.

mod common;

use common::TestApp;
use pley_base::{Cmd, Key, KeyEvent};
use pley_core::model::LiveCategory;
use pley_fixtures::{CastBody, Mode, ServerEvent, ids};
use pley_kit::button::ROUND_SIZE;
use pley_live::picture_aside;
use pley_shell::Route;
use pley_ui::{InputEvent, theme};

/// The app on the live player of `channel`, channel up and down going through `category`; the
/// channel watched.
fn watching(channel: i64, category: LiveCategory) -> TestApp {
    let mut app = TestApp::start();
    app.open(Route::LivePlayer { channel_id: channel, category, pressed_at: 0.0 });
    assert!(app.until(|a| a.watches(channel) == 1), "channel {channel} wasn't watched");
    app
}

/// Waits until channel `id` is the one watched last.
fn tuned(app: &mut TestApp, id: i64) -> bool {
    app.until(|a| a.state.live_last_watched.as_ref().is_some_and(|l| l.0 == id) && a.watches(id) > 0)
}

#[test]
fn up_and_down_change_channel_round_the_category() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    assert_eq!(app.state.live_last_watched, Some((ids::LIVE_CHANNEL, LiveCategory::All)));
    app.press(Key::Up);
    assert!(tuned(&mut app, 2), "Up isn't the next channel");
    app.press(Key::ChannelDown);
    assert!(app.until(|a| a.watches(ids::LIVE_CHANNEL) == 2), "channel down isn't the one before");
    // Down from the first goes round to the last.
    app.press(Key::Down);
    assert!(tuned(&mut app, ids::LIVE_CHANNELS), "Down from the first channel didn't go round");
    // Left, Right and the media keys do nothing on live.
    for key in [Key::Left, Key::Right, Key::PlayPause, Key::Rewind, Key::FastForward] {
        app.press(key);
    }
    app.advance(0.3);
    assert_eq!(app.state.live_last_watched.as_ref().map(|l| l.0), Some(ids::LIVE_CHANNELS));
}

#[test]
fn next_and_previous_change_channel_as_channel_up_and_down_do() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    app.press(Key::Next);
    assert!(tuned(&mut app, 2), "Next isn't the next channel");
    app.press(Key::Previous);
    assert!(tuned(&mut app, ids::LIVE_CHANNEL), "Previous isn't the one before");
    assert_eq!(app.watches(2), 1, "Next tuned more than once");
}

#[test]
fn the_system_hears_which_channel_plays() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    app.advance(0.5);
    let said = app.device.take_now_playing();
    let first = said.last().cloned().flatten().expect("nothing was said to play");
    assert!(!first.music && !first.paused && first.next && first.previous && !first.skips, "{first:?}");
    assert!(!first.title.is_empty() && app.device.now_at().is_none(), "{first:?}");
    app.press(Key::Next);
    assert!(tuned(&mut app, 2));
    app.advance(0.5);
    let second = app.device.take_now_playing().last().cloned().flatten().expect("the channel wasn't said");
    assert_ne!(first.title, second.title);
    app.shell.visible(false, &mut app.state, &mut app.ui, app.time);
    assert_eq!(app.device.take_now_playing(), [None]);
}

#[test]
fn a_channel_playing_as_the_tv_hides_the_app_is_kept_until_it_shows_again() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::Favorites);
    app.shell.visible(false, &mut app.state, &mut app.ui, app.time);
    app.shell.visible(true, &mut app.state, &mut app.ui, app.time);
    assert_eq!(app.state.take_left_playing(&Route::Home), None);
    app.shell.visible(false, &mut app.state, &mut app.ui, app.time);
    let left = app.state.take_left_playing(&Route::Home);
    let category = LiveCategory::Favorites;
    assert_eq!(left, Some(Route::LivePlayer { channel_id: ids::LIVE_CHANNEL, category, pressed_at: 0.0 }));
    // Where "Who's watching?" or a PIN comes first, it is forgotten.
    app.shell.visible(true, &mut app.state, &mut app.ui, app.time);
    app.shell.visible(false, &mut app.state, &mut app.ui, app.time);
    assert_eq!(app.state.take_left_playing(&Route::Profiles), None);
    assert_eq!(app.state.take_left_playing(&Route::Home), None);
}

/// The pictures of the 36 dp tuning ring the last frame drew, by their keys (which name the
/// arc's angle).
fn rings(app: &TestApp) -> Vec<u64> {
    let cmds = &app.list.cmds;
    cmds.iter()
        .filter_map(|c| match c {
            Cmd::Raw { rect, key, .. } if rect.w == 36.0 && rect.h == 36.0 => Some(*key),
            _ => None,
        })
        .collect()
}

#[test]
fn the_ring_turns_while_the_channel_tunes() {
    let mut app = TestApp::start();
    // The server made slow, so the channel is still on its way a few frames on.
    app.server.set_mode(Mode::Slow).unwrap();
    app.open(Route::LivePlayer { channel_id: ids::LIVE_CHANNEL, category: LiveCategory::All, pressed_at: 0.0 });
    let first = rings(&app);
    assert_eq!(first.len(), 1, "no ring while the channel tunes");
    app.advance(0.3);
    let later = rings(&app);
    assert_eq!(later.len(), 1, "the ring went while the channel tunes");
    assert_ne!(first, later, "the ring stood still");
}

#[test]
fn favourites_zap_among_themselves() {
    // Alex's favorites are 1, 3, 9 and 17.
    let mut app = watching(3, LiveCategory::Favorites);
    app.press(Key::ChannelUp);
    assert!(tuned(&mut app, 9), "the next favorite");
    app.press(Key::ChannelUp);
    app.press(Key::ChannelUp);
    assert!(tuned(&mut app, ids::LIVE_CHANNEL), "round the favorites' end");
    assert_eq!(app.state.live_last_watched, Some((ids::LIVE_CHANNEL, LiveCategory::Favorites)));
}

#[test]
fn a_typed_number_tunes_its_channel_or_says_there_is_none() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    app.press(Key::Digit(1));
    app.press(Key::Digit(2));
    assert!(app.shows("12"), "the digits typed");
    assert_eq!(app.watches(12), 0, "tuned before 1.4 s");
    app.advance(1.4);
    assert!(tuned(&mut app, 12), "12 wasn't tuned");
    assert!(!app.shows("12"));
    for _ in 0..6 {
        app.press(Key::Digit(9));
    }
    assert!(app.shows("99999"), "five digits at most");
    app.advance(1.4);
    assert!(app.until(|a| a.shows("No channel 99999")), "no word of the missing number");
    app.advance(2.1);
    assert!(!app.shows("No channel 99999"), "the notice stays past 2 s");
}

#[test]
fn ok_held_shows_the_controls_and_their_channels_opens_the_list() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    let engine = app.engine().unwrap();
    assert!(app.until(|_| engine.playing()), "the channel didn't play");
    app.frame(vec![InputEvent::Key(KeyEvent { key: Key::Ok, pressed: true, repeat: false, code: 0 })]);
    app.advance(0.6);
    app.frame(vec![InputEvent::Key(KeyEvent { key: Key::Ok, pressed: false, repeat: false, code: 0 })]);
    app.advance(0.2);
    let channels = app.id(&["bar", "channels"]);
    assert!(app.until(|a| a.focused() == Some(channels)), "the controls' Channels hasn't focus");
    assert!(app.shows("LIVE"));
    assert!(!app.shows("Search channels"), "the held OK opened the list as it was let go");
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("Search channels")), "the list didn't open");
}

/// The controls, shown by holding OK: focus on their Channels.
fn hold_ok(app: &mut TestApp) {
    app.frame(vec![InputEvent::Key(KeyEvent { key: Key::Ok, pressed: true, repeat: false, code: 0 })]);
    app.advance(0.6);
    app.frame(vec![InputEvent::Key(KeyEvent { key: Key::Ok, pressed: false, repeat: false, code: 0 })]);
    app.advance(0.2);
    let channels = app.id(&["bar", "channels"]);
    assert!(app.until(|a| a.focused() == Some(channels)), "the controls' Channels hasn't focus");
}

/// What the last frame drew under `label` of Playback details: the text on its line, to its right.
fn fact(app: &TestApp, label: &str) -> Option<String> {
    let cmds = &app.list.cmds;
    let (x, y) = cmds.iter().find_map(|c| match c {
        Cmd::Text { origin, layout, .. } if &*layout.text == label => Some((origin.x, origin.y)),
        _ => None,
    })?;
    cmds.iter().find_map(|c| match c {
        Cmd::Text { origin, layout, .. } if origin.y == y && origin.x > x => Some(layout.text.to_string()),
        _ => None,
    })
}

#[test]
fn info_in_the_controls_opens_playback_details_asked_again_while_it_shows() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    let engine = app.engine().unwrap();
    assert!(app.until(|_| engine.playing()), "the channel didn't play");
    hold_ok(&mut app);
    app.press(Key::Right);
    app.press(Key::Right);
    let info = app.id(&["bar", "info"]);
    assert_eq!(app.focused(), Some(info), "Info isn't the controls' last button");
    // At the right end of the row, where the video player's Info is: its label shows under its middle.
    let middle = |a: &TestApp| {
        a.list.cmds.iter().find_map(|c| match c {
            Cmd::Text { origin, layout, .. } if &*layout.text == "Info" => Some(origin.x + layout.size.w / 2.0),
            _ => None,
        })
    };
    assert!(app.until(|a| middle(a).is_some()), "Info has no label");
    let end = theme::CANVAS_W - theme::SAFE_X - ROUND_SIZE / 2.0;
    assert!(middle(&app).is_some_and(|x| (x - end).abs() < 0.01), "Info is at {:?}, not {end}", middle(&app));
    app.press(Key::Ok);
    // The fake server sends the channel as it is: it plays from its stream.ts.
    assert!(app.until(|a| a.shows("Playback details") && fact(a, "Bitrate").is_some()), "no details");
    assert_eq!(fact(&app, "Playback").as_deref(), Some("Direct play"));
    // A video's rows and sections, in its words.
    assert_eq!(fact(&app, "Video").as_deref(), Some("H.264 1080p"));
    assert_eq!(fact(&app, "Audio").as_deref(), Some("AAC 2.0"));
    assert_eq!(fact(&app, "Resolution").as_deref(), Some("1920×1080 (1080p)"));
    assert_eq!(fact(&app, "Frame rate").as_deref(), Some("24 fps"));
    assert_eq!(fact(&app, "Channels").as_deref(), Some("Stereo"));
    assert!(app.shows("How it plays") && app.shows("This TV") && !app.shows("Why") && !app.shows("Encoder"));
    // The controls stay under the panel, as the video player's do, and take no key.
    assert!(app.shows("LIVE") && app.focused() != Some(info));
    // The plan is asked again while it shows: what the provider sends moves on.
    let first = fact(&app, "Bitrate");
    assert!(app.until(|a| fact(a, "Bitrate") != first), "the bitrate stayed at {first:?}");
    // Up and Down move the panel, not the channel, and the controls don't hide it after their 6 s.
    app.press(Key::Down);
    app.press(Key::Up);
    app.advance(6.5);
    assert!(app.shows("Playback details"));
    assert_eq!(app.watches(2) + app.watches(ids::LIVE_CHANNELS), 0, "Up or Down changed channel");
    // Channel up tunes under it, and it says how that channel plays.
    app.press(Key::ChannelUp);
    assert!(tuned(&mut app, 2), "channel up didn't tune under the details");
    assert!(app.until(|a| fact(a, "Playback").is_some()), "no details of the channel tuned");
    // Back goes to the controls, on Info; Back again to the picture.
    app.press(Key::Back);
    assert!(app.until(|a| a.focused() == Some(info) && !a.shows("Playback details")), "Back didn't close it");
    assert!(matches!(app.route(), Some(Route::LivePlayer { .. })));
    app.press(Key::Back);
    app.advance(0.4);
    assert!(!app.shows("LIVE"), "Back didn't hide the controls");
    assert!(matches!(app.route(), Some(Route::LivePlayer { .. })));
}

/// Where the last frame drew `text`'s left, if it did.
fn text_left(app: &TestApp, text: &str) -> Option<f32> {
    app.list.cmds.iter().find_map(|c| match c {
        Cmd::Text { origin, layout, .. } if &*layout.text == text => Some(origin.x),
        _ => None,
    })
}

#[test]
fn the_bar_says_how_the_channel_plays_in_the_video_player_s_badge_beside_live() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    let engine = app.engine().unwrap();
    assert!(app.until(|_| engine.playing()), "the channel didn't play");
    hold_ok(&mut app);
    // The fake server sends the channel as it is, which the tune learned: the badge says so,
    // before Live, with no panel open.
    assert!(app.until(|a| a.shows("Direct play")), "no badge");
    assert!(!app.shows("Playback details"));
    let (badge, live) = (text_left(&app, "Direct play").unwrap(), text_left(&app, "LIVE").unwrap());
    assert!(badge < live, "the badge at {badge} isn't before Live at {live}");
}

#[test]
fn settings_playback_details_keeps_the_readout_over_the_picture_while_nothing_else_shows() {
    let mut app = TestApp::start();
    app.state.update_settings(|s| s.playback_details = true);
    app.open(Route::LivePlayer { channel_id: ids::LIVE_CHANNEL, category: LiveCategory::All, pressed_at: 0.0 });
    assert!(app.until(|a| a.engine().is_some()), "no player");
    let engine = app.engine().unwrap();
    assert!(app.until(|_| engine.playing()), "the channel didn't play");
    // The video player's lines, from the live details, with no panel open.
    assert!(app.until(|a| fact(a, "Playback").as_deref() == Some("Direct play")), "no readout");
    assert_eq!(fact(&app, "Video").as_deref(), Some("H.264 1080p"));
    assert_eq!(fact(&app, "Audio").as_deref(), Some("AAC 2.0"));
    assert!(!app.shows("Playback details") && !app.shows("This TV"));
    // The controls take its place, as they do the video player's.
    hold_ok(&mut app);
    assert!(app.until(|a| fact(a, "Playback").is_none()), "the readout stayed under the controls");
    app.press(Key::Back);
    assert!(app.until(|a| fact(a, "Playback").is_some()), "the readout didn't come back");
}

/// Where the last frame drew `text`'s top, if it did.
fn text_top(app: &TestApp, text: &str) -> Option<f32> {
    app.list.cmds.iter().find_map(|c| match c {
        Cmd::Text { origin, layout, .. } if &*layout.text == text => Some(origin.y),
        _ => None,
    })
}

#[test]
fn sound_only_keeps_clear_of_the_controls() {
    // The server's plan says the radio channel has sound and no video.
    let mut app = watching(ids::LIVE_RADIO_CHANNEL, LiveCategory::All);
    assert!(app.until(|a| a.shows("Sound only")), "the channel isn't sound only");
    let alone = text_top(&app, "Sound only").unwrap();
    app.frame(vec![InputEvent::Key(KeyEvent { key: Key::Ok, pressed: true, repeat: false, code: 0 })]);
    app.advance(0.6);
    app.frame(vec![InputEvent::Key(KeyEvent { key: Key::Ok, pressed: false, repeat: false, code: 0 })]);
    app.advance(0.4);
    let channels = app.id(&["bar", "channels"]);
    assert!(app.until(|a| a.focused() == Some(channels)), "the controls' Channels hasn't focus");
    // Its caption and what's on rise above the bar's channel name, which they crowded.
    let caption = text_top(&app, "Sound only").unwrap();
    let name = text_top(&app, "Engine FM").expect("the bar names the channel");
    assert!(caption < alone, "the block didn't rise: {caption} from {alone}");
    let on = app.list.cmds.iter().filter_map(|c| match c {
        Cmd::Text { origin, layout, .. } if origin.y > caption && origin.y < name => Some(&*layout.text),
        _ => None,
    });
    assert_eq!(on.count(), 1, "what's on isn't between the caption and the bar");
    assert!(caption + 2.0 * 30.0 < name, "the caption at {caption} crowds the bar's name at {name}");
}

#[test]
fn ok_opens_the_channel_list_which_moves_the_picture_aside() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    let engine = app.engine().unwrap();
    assert!(app.until(|_| engine.playing()), "the channel didn't play");
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("Search channels")), "OK didn't open the list");
    assert_eq!(app.engine().unwrap().rect(), Some(picture_aside()));
    // The list opens on the channel playing; the next row tunes the next channel.
    let row = |a: &TestApp, i: u64| a.id(&["list", "rows"]).with(i);
    assert!(app.until(|a| a.focused() == Some(row(a, 0))), "focus isn't on the channel playing: {:?}", app.focused());
    app.press(Key::Down);
    assert_eq!(app.focused(), Some(row(&app, 1)));
    app.press(Key::Ok);
    assert!(tuned(&mut app, 2), "the list's row didn't tune");
    app.advance(0.4);
    assert!(!app.shows("Search channels"), "choosing a channel closes the list");
    assert_eq!(app.engine().unwrap().rect(), None, "the picture is full screen again");
}

#[test]
fn menu_opens_and_closes_the_list_and_back_leaves_last() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    app.press(Key::Menu);
    assert!(app.until(|a| a.shows("Search channels")), "Menu didn't open the list");
    assert!(app.shows("All channels"), "the list's heading names the category");
    app.press(Key::Menu);
    app.advance(0.4);
    assert!(!app.shows("Search channels"), "Menu didn't close the list");
    app.press(Key::Menu);
    assert!(app.until(|a| a.shows("Search channels")));
    app.press(Key::Back);
    app.advance(0.4);
    assert!(!app.shows("Search channels"), "Back didn't close the list");
    assert!(matches!(app.route(), Some(Route::LivePlayer { .. })), "Back left with the list open");
    app.press(Key::Back);
    assert!(!matches!(app.route(), Some(Route::LivePlayer { .. })), "Back didn't leave");
    // Leaving lets the session go on the server.
    assert!(app.until(|a| {
        a.server.journal().iter().any(|e| e.method == "DELETE" && e.path.starts_with("/api/live/sessions/"))
    }));
}

/// The app on the player of a channel the server doesn't have, its trouble card showing.
fn missing() -> TestApp {
    let mut app = TestApp::start();
    app.open(Route::LivePlayer { channel_id: 9999, category: LiveCategory::All, pressed_at: 0.0 });
    assert!(app.until(|a| a.shows("This channel isn't here any more")), "no card for the missing channel");
    app
}

#[test]
fn other_channels_play_after_the_first_couldnt_be_had() {
    let mut app = missing();
    let others = app.id(&["trouble", "others"]);
    assert!(app.until(|a| a.focused() == Some(others)), "Other channels hasn't focus");
    app.press(Key::Ok);
    assert!(app.until(|a| a.shows("Search channels")), "the list didn't open");
    // The missing channel isn't listed: the list opens on the first.
    let first = app.id(&["list", "rows"]).with(0_u64);
    assert!(app.until(|a| a.focused() == Some(first)), "focus isn't on the first channel");
    app.press(Key::Ok);
    assert!(tuned(&mut app, ids::LIVE_CHANNEL), "the channel chosen wasn't watched");
    assert!(app.until(|a| !a.shows("This channel isn't here any more")), "the card stayed");
}

#[test]
fn a_number_or_channel_up_plays_after_the_first_couldnt_be_had() {
    let mut app = missing();
    app.press(Key::Digit(4));
    app.advance(1.4);
    assert!(tuned(&mut app, 4), "the number typed wasn't watched");

    let mut app = missing();
    // Not in the category: channel up goes to its first channel.
    app.press(Key::ChannelUp);
    assert!(tuned(&mut app, ids::LIVE_CHANNEL), "channel up did nothing");
}

#[test]
fn the_channel_playing_isnt_tuned_again() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    app.press(Key::Menu);
    let first = app.id(&["list", "rows"]).with(0_u64);
    assert!(app.until(|a| a.focused() == Some(first)), "the list isn't on the channel playing");
    app.press(Key::Ok);
    app.advance(0.4);
    assert!(!app.shows("Search channels"), "choosing it closes the list");
    // Its number typed: the box goes, nothing else happens.
    app.press(Key::Digit(1));
    assert!(app.shows("1"), "the digit typed");
    app.advance(1.4);
    assert!(app.until(|a| !a.shows("1")), "the number wasn't looked up");
    app.advance(0.5);
    assert_eq!(app.watches(ids::LIVE_CHANNEL), 1, "the channel playing was watched again");
}

#[test]
fn the_groups_open_on_the_category_listed() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    app.press(Key::Menu);
    let first = app.id(&["list", "rows"]).with(0_u64);
    assert!(app.until(|a| a.focused() == Some(first)));
    app.press(Key::Up);
    app.press(Key::Up);
    assert_eq!(app.focused(), Some(app.id(&["list", "heading"])));
    app.press(Key::Ok);
    // Favorites, Recently watched, then All channels.
    let all = app.id(&["list", "groups"]).with(2_u64);
    assert!(app.until(|a| a.focused() == Some(all)), "focus isn't on All channels: {:?}", app.focused());
}

#[test]
fn every_connection_in_use_offers_to_watch_here_instead() {
    let mut app = TestApp::start();
    app.open(Route::LivePlayer {
        channel_id: ids::LIVE_CONFLICT_CHANNEL,
        category: LiveCategory::All,
        pressed_at: 0.0,
    });
    assert!(app.until(|a| a.shows("All connections are in use")), "no busy card");
    assert!(app.shows("Its one connection is in use:"));
    assert!(app.shows("You, on another device"));
    assert!(app.shows("Try again") && app.shows("Other channels") && app.shows("Back to the guide"));
    let take = app.id(&["trouble"]).with(("take", 0_u64));
    assert!(app.until(|a| a.focused() == Some(take)), "Watch here instead hasn't focus");
    app.press(Key::Ok);
    let path = format!("/api/live/channels/{}/watch", ids::LIVE_CONFLICT_CHANNEL);
    let took = |a: &mut TestApp| {
        a.server
            .writes("POST", &path)
            .iter()
            .any(|e| e.body.contains(&format!("\"take_over\":{}", ids::LIVE_BUSY_CHANNEL)))
    };
    assert!(app.until(took), "no watch taking the connection over");
    assert!(app.until(|a| !a.shows("All connections are in use")), "the card stayed");
}

#[test]
fn a_connection_a_recording_holds_is_never_offered() {
    for (alone, holds) in [(true, "Recording"), (false, "Recording · You, on another device")] {
        let mut app = TestApp::start();
        app.server.record_live_channel(Some(ids::LIVE_BUSY_CHANNEL), alone);
        app.open(Route::LivePlayer {
            channel_id: ids::LIVE_CONFLICT_CHANNEL,
            category: LiveCategory::All,
            pressed_at: 0.0,
        });
        assert!(app.until(|a| a.shows("All connections are in use")), "no busy card");
        assert!(app.shows(holds), "{:?}", app.list.texts().collect::<Vec<_>>());
        assert!(!app.shows("Watch here instead"), "the recording's connection is offered");
        assert!(app.shows_start("A channel already being watched can be joined"));
        // Try again has focus, and plays once the recording is over.
        let retry = app.id(&["trouble", "retry"]);
        assert!(app.until(|a| a.focused() == Some(retry)), "Try again hasn't focus");
        app.server.record_live_channel(None, true);
        app.press(Key::Ok);
        assert!(app.until(|a| !a.shows("All connections are in use")), "the card stayed");
    }
}

/// The live session the player watches as, once the server lists it with what its player obeys,
/// the event stream it hears the remote on is open, and the player has the watch's answer: the
/// server lists the session before the answer reaches the TV, and a command sent in between is
/// for a session the player doesn't know yet. Its channel playing says it has it.
fn remote_session(app: &mut TestApp) -> String {
    let engine = app.engine().unwrap();
    let mut found = None;
    let heard = app.until(|a| {
        found = a
            .server
            .sessions_of(ids::ALEX)
            .into_iter()
            .find(|s| s["kind"] == "live" && s["controls"][0] == "next" && s["controls"][1] == "previous");
        found.is_some() && a.server.event_listeners() > 0 && engine.playing()
    });
    assert!(
        heard,
        "the player never said it obeys the remote, its channel never played, or the events never connected"
    );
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
fn the_remotes_next_and_previous_change_channel_as_channel_up_and_down_do() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    let first = remote_session(&mut app);
    // Another session's, or what live doesn't do: nothing.
    app.server.emit(remote("someone-elses", "next"));
    app.server.emit(remote(&first, "pause"));
    app.advance(0.5);
    assert_eq!(app.watches(2), 0);
    app.server.emit(remote(&first, "next"));
    assert!(tuned(&mut app, 2), "the remote's next isn't the next channel");
    let second = remote_session(&mut app);
    assert_ne!(first, second);
    app.server.emit(remote(&second, "previous"));
    assert!(app.until(|a| a.watches(ids::LIVE_CHANNEL) == 2), "the remote's previous isn't the one before");
    // Down from the first goes round to the last, as the keys' does.
    let third = remote_session(&mut app);
    app.server.emit(remote(&third, "previous"));
    assert!(tuned(&mut app, ids::LIVE_CHANNELS), "the remote's previous from the first didn't go round");
}

#[test]
fn live_tv_stopped_from_another_device_says_so_with_the_message_on_its_own_line() {
    let mut app = watching(ids::LIVE_CHANNEL, LiveCategory::All);
    let session = remote_session(&mut app);
    app.server.emit(ServerEvent::SessionStopped {
        session_id: session.clone(),
        message: Some("Time for bed".into()),
        by_admin: false,
    });
    assert!(
        app.until(|a| a.shows("Live TV stopped") && a.shows("Live TV was stopped from another device.\nTime for bed")),
        "the card never said who stopped it"
    );
    assert!(app.shows("Watch again"));
    // Nothing is watched again by itself, and the remote changes nothing now.
    app.server.emit(remote(&session, "next"));
    app.advance(1.0);
    assert_eq!((app.watches(ids::LIVE_CHANNEL), app.watches(2)), (1, 0));
}

/// For a player watching channel 2 through Alex's favorites, which don't have it: the server made
/// slow, so a step from 2, which asks the server where it is, finds its channel 1.5 s later. The live
/// session the remote acts on.
fn stepping_from_outside_the_favourites(app: &mut TestApp) -> String {
    let session = remote_session(app);
    app.server.set_mode(Mode::Slow).unwrap();
    session
}

/// Lets `secs` pass on the real clock, drawing frames, so answers from other threads come.
fn wait(app: &mut TestApp, secs: f64) {
    let start = std::time::Instant::now();
    app.until(|_| start.elapsed().as_secs_f64() > secs);
}

#[test]
fn a_channel_picked_while_the_remotes_step_finds_its_channel_stays() {
    let mut app = watching(2, LiveCategory::Favorites);
    app.press(Key::Menu);
    // Not a favorite: the list opens on the first, 1 (where the step goes); the next is 3.
    let row = |a: &TestApp, i: u64| a.id(&["list", "rows"]).with(i);
    assert!(app.until(|a| a.focused() == Some(row(a, 0))), "the list didn't open on the first favorite");
    let session = stepping_from_outside_the_favourites(&mut app);
    app.server.emit(remote(&session, "next"));
    // The remote's next comes, and its step asks where channel 2 is.
    wait(&mut app, 0.5);
    app.press(Key::Down);
    app.press(Key::Ok);
    assert!(tuned(&mut app, 3), "the channel picked wasn't watched");
    // The step's answer comes, and the channel picked plays on.
    wait(&mut app, 2.5);
    assert_eq!(app.watches(ids::LIVE_CHANNEL), 0, "the remote's step tuned over the channel picked");
    assert_eq!(app.state.live_last_watched.as_ref().map(|l| l.0), Some(3));
}

#[test]
fn a_remote_step_whose_channel_comes_after_a_stop_tunes_nothing() {
    let mut app = watching(2, LiveCategory::Favorites);
    let session = stepping_from_outside_the_favourites(&mut app);
    app.server.emit(remote(&session, "next"));
    wait(&mut app, 0.5);
    app.server.emit(ServerEvent::SessionStopped { session_id: session, message: None, by_admin: false });
    assert!(app.until(|a| a.shows("Live TV stopped")), "Live TV didn't stop");
    wait(&mut app, 2.5);
    assert_eq!(app.watches(ids::LIVE_CHANNEL), 0, "the remote's step tuned after Live TV stopped");
    assert!(app.shows("Live TV stopped"), "the card went");
}

#[test]
fn watch_again_while_the_remotes_step_finds_its_channel_stays() {
    let mut app = watching(2, LiveCategory::Favorites);
    let session = stepping_from_outside_the_favourites(&mut app);
    app.server.emit(remote(&session, "next"));
    wait(&mut app, 0.5);
    app.server.emit(ServerEvent::SessionStopped { session_id: session, message: None, by_admin: false });
    let again = app.id(&["trouble"]).with("retry");
    assert!(app.until(|a| a.focused() == Some(again)), "Watch again hasn't focus");
    // The same channel again, before the step's answer comes: the step doesn't tune over it.
    app.press(Key::Ok);
    assert!(app.until(|a| a.watches(2) == 2), "Watch again didn't watch the channel again");
    wait(&mut app, 2.5);
    assert_eq!(app.watches(ids::LIVE_CHANNEL), 0, "the remote's step tuned over Watch again");
}

#[test]
fn a_cast_channel_is_tuned_in_the_live_player_with_where_it_came_from_over_it() {
    let mut app = TestApp::start();
    let id = app.state.install_id().to_string();
    // The TV takes Live TV once the server said the profile has it.
    let live = |a: &TestApp| {
        a.server.receivers_of(ids::ALEX).iter().any(|r| r["receiver_id"] == *id && r["casts"][1] == "live")
    };
    assert!(app.until(|a| live(a)), "the TV never took casts of Live TV: {:?}", app.server.receivers_of(ids::ALEX));
    let phone = Some("pleyAndroid/0.1.5 (Android 14; phone)");
    assert_eq!(app.server.cast(ids::ALEX, &id, &CastBody::channel(2), phone), 202);
    assert!(app.until(|a| a.watches(2) == 1), "the channel cast was never watched");
    assert!(matches!(app.route(), Some(Route::LivePlayer { channel_id: 2, category: LiveCategory::All, .. })));
    assert!(app.until(|a| a.shows("Playing from Pley for Android")), "no word of where it came from");
    // Channel up goes on through every channel, as from search.
    app.press(Key::ChannelUp);
    assert!(tuned(&mut app, 3), "channel up from the cast channel");

    // Another channel cast takes this one's place: it leaves, and the other is watched.
    assert_eq!(app.server.cast(ids::ALEX, &id, &CastBody::channel(12), phone), 202);
    assert!(app.until(|a| a.watches(12) == 1), "the second channel cast was never watched");
    assert!(app.until(|a| {
        a.server.journal().iter().any(|e| e.method == "DELETE" && e.path.starts_with("/api/live/sessions/"))
    }));
    assert_eq!(app.shell.depth(), 2, "the second player opened over the first");
}

#[test]
fn a_step_still_finding_its_channel_as_the_tv_hides_the_app_tunes_nothing() {
    let mut app = watching(2, LiveCategory::Favorites);
    stepping_from_outside_the_favourites(&mut app);
    app.press(Key::ChannelUp);
    let now = app.time;
    app.shell.visible(false, &mut app.state, &mut app.ui, now);
    wait(&mut app, 2.5);
    assert_eq!(app.watches(ids::LIVE_CHANNEL), 0, "the step tuned while the app was hidden");
}

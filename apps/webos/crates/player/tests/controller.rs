//! packages/tv/test/player/negotiation.test.ts (and prepare.test.ts's
//! warming), ported: the play request, the Dolby Vision rules, and the
//! controller against a pretend server on `SimEngine`.
//!
//! Where the TypeScript drives Samsung's player (its network figures), the
//! tests feed what LG's pipeline gives instead: waits and the buffer's growth.

mod common;

use std::sync::{Arc, Mutex};

use common::*;
use pley_core::media::MediaKind;
use pley_core::model::{
    AudioChoice, ClientCaps, Control, DeviceKind, DynamicRange, ItemKind, ItemSummary, PlaybackInfo, PlaybackMethod,
    PlaybackMode, PlaybackRequest, ServerEvent, SubtitleResult, SubtitleTrack,
};
use pley_core::store::FrameRateMatching;
use pley_core::{CapsReport, OwnPlayer};
use pley_player::autoquality::Remembered;
use pley_player::controller::{Phase, SubtitleSearch, TrackChoice};
use pley_player::plan::{
    dv_container_mode, dv_retry_mode, initial_audio, initial_subtitle, own_player_caps, playback_request,
    playing_audio, with_tracks,
};
use pley_player::prepare::warm_stream;
use pley_player::speed::SPEEDS;

// ---- the request

/// A remux's tracks: TrueHD Atmos first and default, its E-AC-3, a commentary.
fn remux() -> pley_core::model::MediaFile {
    let mut f = file();
    f.streams = vec![
        f.streams[0].clone(),
        stream(1, "audio", "truehd", Some("eng"), true, |s| s.channels = Some(8)),
        stream(2, "audio", "ac3", Some("eng"), false, |s| {
            s.channels = Some(2);
            s.title = Some("Director's Commentary".into());
        }),
        stream(3, "audio", "eac3", Some("eng"), false, |s| s.channels = Some(6)),
        stream(4, "audio", "eac3", Some("fra"), false, |s| s.channels = Some(6)),
    ];
    f
}

#[test]
fn the_audio_to_start_with_is_the_track_asked_for_else_none() {
    assert_eq!(initial_audio(Some(&remux()), Some(2)).map(|s| s.index), Some(2));
    assert_eq!(initial_audio(Some(&remux()), None), None);
    assert_eq!(initial_audio(Some(&remux()), Some(9)), None);
}

#[test]
fn the_audio_is_named_in_the_request_only_when_there_is_one() {
    let f = remux();
    let with =
        playback_request(70, &choices(|c| c.audio = initial_audio(Some(&f), Some(3))), "webos-abc", Some(&lg()), true);
    assert_eq!(with.audio_index, Some(3));
    let without =
        playback_request(70, &choices(|c| c.audio = initial_audio(Some(&f), None)), "webos-abc", Some(&lg()), true);
    assert_eq!(without.audio_index, None);
}

#[test]
fn the_audio_once_the_session_starts_is_the_one_the_server_says_plays() {
    assert_eq!(playing_audio(Some(&remux()), &info(|i| i.audio_index = Some(3))).map(|s| s.index), Some(3));
    assert_eq!(playing_audio(Some(&remux()), &info(|i| i.audio_index = None)).map(|s| s.index), Some(1));
}

#[test]
fn tracks_picked_on_the_titles_page_are_the_ones_a_playback_begins_with() {
    let picked = with_tracks(&item(file()), 7, Some(Some(2)), Some(4));
    let f = &picked.files[0];
    // The subtitles from the details kept; the audio is the server's to choose, the pick saved with it.
    assert_eq!(initial_audio(Some(f), None), None);
    assert_eq!(initial_subtitle(Some(f), None).map(|s| s.index), Some(4));
    assert_eq!(initial_subtitle(Some(&with_tracks(&picked, 7, Some(Some(2)), None).files[0]), None), None);
    assert_eq!(with_tracks(&item(file()), 8, Some(Some(2)), Some(4)).files[0], file());
}

#[test]
fn tracks_picked_say_whether_the_audio_is_a_pick() {
    let picked = &with_tracks(&item(file()), 7, Some(Some(2)), Some(4)).files[0];
    assert_eq!((picked.selected_audio, picked.audio_picked), (Some(2), Some(true)));
    let automatic = &with_tracks(&item(file()), 7, Some(None), Some(4)).files[0];
    assert_eq!((automatic.selected_audio, automatic.audio_picked), (None, Some(false)));
    let mut kept = file();
    kept.selected_audio = Some(2);
    kept.audio_picked = Some(true);
    let alone = &with_tracks(&item(kept), 7, None, None).files[0];
    assert_eq!((alone.selected_audio, alone.audio_picked, alone.selected_subtitle), (Some(2), Some(true), None));
}

#[test]
fn the_play_request_asks_for_keyed_addresses_says_it_plays_on_a_tv_and_sends_the_caps() {
    let req = playback_request(70, &choices(|_| ()), "webos-abc", Some(&lg()), true);
    let want = PlaybackRequest {
        item_id: 70,
        file_id: Some(7),
        start_ms: Some(600_000),
        mode: PlaybackMode::Auto,
        client_id: Some("webos-abc".into()),
        caps: lg(),
        keyed_urls: true,
        device_kind: Some(DeviceKind::Tv),
        ..PlaybackRequest::default()
    };
    assert_eq!(req, want);
}

#[test]
fn the_play_request_names_the_audio_picked_even_in_a_direct_play() {
    let f = file();
    let req = playback_request(70, &choices(|c| c.audio = Some(f.streams[2].clone())), "c", Some(&lg()), true);
    assert_eq!(req.audio_index, Some(2));
}

#[test]
fn picture_subtitles_are_named_only_to_burn_them_in() {
    let f = file();
    let pgs = f.streams[3].clone();
    let req = |sub: &pley_core::model::MediaStream, sideload: bool| {
        playback_request(
            70,
            &choices(|c| {
                c.subtitle = Some(sub.clone());
                c.streaming = true;
                c.sideload = sideload;
            }),
            "c",
            Some(&lg()),
            true,
        )
        .subtitle_index
    };
    assert_eq!(req(&pgs, true), None);
    assert_eq!(req(&pgs, false), Some(3));
    assert_eq!(req(&f.streams[4], false), None);
}

#[test]
fn dolby_vision_in_matroska_is_remuxed_where_the_tv_shows_it_only_from_mp4_and_ts() {
    let mp4_ts = ["mp4".to_string(), "ts".to_string()];
    let all = ["mp4".to_string(), "ts".to_string(), "mkv".to_string()];
    assert_eq!(dv_container_mode(Some(&dv_file(8, "mkv")), Some(&lg()), Some(&mp4_ts)), Some(PlaybackMode::Remux));
    assert_eq!(dv_container_mode(Some(&dv_file(8, "mp4")), Some(&lg()), Some(&mp4_ts)), None);
    assert_eq!(dv_container_mode(Some(&dv_file(8, "mkv")), Some(&lg()), Some(&all)), None);
    assert_eq!(dv_container_mode(Some(&dv_file(8, "mkv")), Some(&lg()), None), None);
}

#[test]
fn files_are_left_alone_on_a_tv_without_dolby_vision_and_hdr10_files_everywhere() {
    let samsung = ClientCaps {
        hdr_types: vec![DynamicRange::Hdr10, DynamicRange::Hdr10Plus, DynamicRange::Hlg],
        dolby_vision: false,
        dolby_vision_profiles: Vec::new(),
        ..lg()
    };
    let mp4 = ["mp4".to_string()];
    assert_eq!(dv_container_mode(Some(&dv_file(8, "mkv")), Some(&samsung), Some(&mp4)), None);
    assert_eq!(dv_container_mode(Some(&file()), Some(&lg()), Some(&mp4)), None);
}

#[test]
fn the_android_guards_profile_7_played_as_it_is_becomes_a_remux() {
    assert_eq!(
        dv_retry_mode(&info(|i| i.method = PlaybackMethod::Direct), Some(&dv_file(7, "mkv")), Some(&lg())),
        Some(PlaybackMode::Remux)
    );
    let remuxed = info(|i| {
        i.method = PlaybackMethod::Remux;
        i.hls = true;
    });
    assert_eq!(dv_retry_mode(&remuxed, Some(&dv_file(5, "mkv")), Some(&lg())), None);
    let mut no_master = lg();
    no_master.hls.master_playlist = false;
    assert_eq!(dv_retry_mode(&remuxed, Some(&dv_file(5, "mkv")), Some(&no_master)), Some(PlaybackMode::Transcode));
}

// ---- a playback session

#[test]
fn starts_at_the_resume_point_from_the_keyed_address_with_the_containers_type() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    let req = &w.fake.requests()[0];
    assert_eq!((req.item_id, req.file_id, req.start_ms, req.keyed_urls), (70, Some(7), Some(600_000), true));
    assert_eq!(req.client_id.as_deref(), Some("webos-abc"));
    let load = &w.sim.loads()[0];
    assert_eq!(load.url, "http://nas:7539/api/media/pley_mk_KEY/file.mkv");
    assert_eq!(
        (load.kind, load.container.as_deref(), load.start_ms),
        (MediaKind::File, Some("video/x-matroska"), 600_000)
    );
}

#[test]
fn asks_for_a_remux_of_dolby_vision_in_matroska_on_a_tv_that_shows_it_only_from_mp4_and_ts() {
    let fake = Fake::new(item(dv_file(8, "mkv")), |req| {
        info(|i| {
            let remux = req.mode == PlaybackMode::Remux;
            i.method = if remux { PlaybackMethod::Remux } else { PlaybackMethod::Direct };
            i.hls = remux;
            i.url = "/api/media/pley_mk_KEY/master.m3u8".into();
        })
    });
    let mut w = World::with_dv(fake, &["mp4", "ts"], |_| ());
    w.start();
    assert_eq!(w.fake.modes(), [PlaybackMode::Remux]);
    assert_eq!(w.sim.loads()[0].kind, MediaKind::Hls);
    assert_eq!(w.sim.loads()[0].audio_ordinal, None);
}

#[test]
fn the_display_is_asked_to_follow_a_video_as_settings_says() {
    let asked = |choice: FrameRateMatching, minutes: i64| {
        let mut detail = item(file());
        detail.summary.duration_ms = Some(minutes * 60_000);
        let fake = Fake::new(detail, move |_| info(|i| i.duration_ms = minutes * 60_000));
        let mut w = World::new(fake, |env| env.frame_rate = choice);
        w.start();
        w.sim.loads()[0].match_frame_rate
    };
    // Automatic waits for videos of ten minutes or more.
    assert!(asked(FrameRateMatching::Auto, 60));
    assert!(!asked(FrameRateMatching::Auto, 5));
    assert!(asked(FrameRateMatching::Always, 5));
    assert!(!asked(FrameRateMatching::Off, 60));
}

#[test]
fn plays_the_audio_the_server_chose_for_this_tv_and_its_menu_says_so() {
    // The server's pick: the TrueHD, second of the file's audio tracks (a receiver that takes it).
    let mut w = World::new(Fake::new(item(file()), |_| info(|i| i.audio_index = Some(2))), |_| ());
    w.start();
    w.open();
    assert_eq!(w.fake.requests()[0].audio_index, None);
    assert_eq!(w.sim.loads()[0].audio_ordinal, Some(1), "an engine that can starts with it");
    assert_eq!(w.sim.switched(), [1]);
    assert_eq!(selected(&w.c.state().audio), [Some(2)]);
}

#[test]
fn lets_the_server_choose_the_audio_again_for_a_lower_quality() {
    // The TrueHD as it is; converted at a lower quality, the server copies the first track instead.
    let fake =
        Fake::new(item(file()), |req| info(|i| i.audio_index = Some(if req.max_bitrate.is_some() { 1 } else { 2 })));
    let mut w = World::new(fake, |_| ());
    w.start();
    w.c.select_quality("4m");
    w.settle();
    let requests = w.fake.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[1].max_bitrate.is_some());
    assert_eq!(requests[1].audio_index, None);
    assert_eq!(selected(&w.c.state().audio), [Some(1)]);
}

#[test]
fn saves_subtitles_picked_without_the_audio_the_server_chose_and_the_audio_once_picked() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.c.select_subtitle(Some(4));
    w.c.select_audio(2);
    w.c.select_subtitle(None);
    w.settle();
    assert_eq!(
        w.fake.saved(),
        [(AudioChoice::Keep, Some(4)), (AudioChoice::Track(2), Some(4)), (AudioChoice::Track(2), None)]
    );
    // And the request names it from then on.
    assert_eq!(w.fake.requests().last().unwrap().audio_index, Some(2));
}

#[test]
fn refuses_a_server_too_old_for_keyed_addresses_ending_its_session_unplayed() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|i| i.url = "/api/files/7/stream".into())), |_| ());
    w.start();
    assert!(matches!(w.c.state().phase, Phase::Error { can_retry: false, .. }));
    assert!(w.sim.loads().is_empty());
    assert!(w.fake.calls().contains(&"delete s1".to_string()));
    assert!(w.fake.calls().iter().all(|c| !c.starts_with("progress")));
}

#[test]
fn reports_the_end_then_ends_the_session_when_the_player_closes() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.c.close();
    w.settle();
    assert_eq!(w.fake.calls(), ["start auto", "progress stopped 600000", "delete s1"]);
    assert_eq!(w.sim.commands().last().map(String::as_str), Some("unload"));
}

#[test]
fn stops_for_good_when_the_server_stops_the_session_keeping_the_resume_point() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.c.server_event(&ServerEvent::SessionStopped {
        session_id: "s1".into(),
        message: Some("Bedtime".into()),
        by_admin: true,
    });
    w.settle();
    let Phase::Error { message, can_retry, .. } = &w.c.state().phase else { panic!("not an error") };
    assert!(!can_retry);
    assert!(message.contains("Bedtime"));
    assert!(w.c.state().stopped_by_server);
    assert!(w.fake.calls().iter().all(|c| !c.starts_with("delete")));
}

// ---- the user's remote, on another device

fn command(session: &str, command: Control, position_ms: Option<i64>, offset_ms: Option<i64>) -> ServerEvent {
    ServerEvent::PlayerCommand {
        session_id: session.into(),
        command,
        position_ms,
        offset_ms,
        stream_index: None,
        quality: None,
    }
}

/// The progress reports said since the last look.
fn reports_since(w: &World, from: usize) -> Vec<String> {
    w.fake.calls().into_iter().filter(|c| c.starts_with("progress")).skip(from).collect()
}

fn reports_so_far(w: &World) -> usize {
    reports_since(w, 0).len()
}

#[test]
fn a_video_says_what_the_remote_may_do_and_obeys_it_on_its_own_session_reporting_at_once() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    // A film alone has nothing next: no next for the remote (its tracks follow the rest).
    let req = w.fake.requests()[0].clone();
    assert_eq!(req.controls[..4], [Control::Play, Control::Pause, Control::Seek, Control::Skip]);
    assert!(!req.controls.contains(&Control::Next));
    assert_eq!(req.device_kind, Some(DeviceKind::Tv));

    // Someone else's session: nothing.
    let before = reports_so_far(&w);
    w.c.server_event(&command("s2", Control::Pause, None, None));
    w.settle();
    assert_eq!(w.c.state().phase, Phase::Playing);
    assert_eq!(reports_so_far(&w), before);

    w.c.server_event(&command("s1", Control::Pause, None, None));
    w.settle();
    assert_eq!(w.c.state().phase, Phase::Paused);
    assert_eq!(reports_since(&w, before), ["progress paused 600000"]);
    // Paused already: said again at once, so a remote a little behind settles.
    w.c.server_event(&command("s1", Control::Pause, None, None));
    w.settle();
    assert_eq!(reports_since(&w, before), ["progress paused 600000", "progress paused 600000"]);
    w.c.server_event(&command("s1", Control::Play, None, None));
    w.settle();
    assert_eq!(w.c.state().phase, Phase::Playing);
    assert_eq!(reports_since(&w, before + 2), ["progress playing 600000"]);

    // A seek reports at once where it went, not a second later; past the end it stops short of it.
    w.c.server_event(&command("s1", Control::Seek, Some(1_200_000), None));
    w.settle();
    assert_eq!(reports_since(&w, before + 3), ["progress playing 1200000"]);
    assert_eq!(w.sim.position(), 1_200_000);
    w.advance(1_500);
    assert_eq!(reports_since(&w, before + 3).len(), 1, "the seek reported twice");
    let at = w.sim.position() as i64;
    w.c.server_event(&command("s1", Control::Skip, None, Some(-10_000)));
    w.settle();
    assert_eq!(w.sim.position() as i64, at - 10_000);
    w.c.server_event(&command("s1", Control::Seek, Some(9_000_000), None));
    w.settle();
    assert_eq!(w.sim.position(), 7_200_000 - 250);

    // Nothing next, and no previous on a video: nothing, and nothing said on the TV.
    let before = reports_so_far(&w);
    w.c.server_event(&command("s1", Control::Next, None, None));
    w.c.server_event(&command("s1", Control::Previous, None, None));
    w.settle();
    assert_eq!(reports_so_far(&w), before);
    assert!(w.fake.questions().iter().all(|q| q != "next"));
    assert!(w.notices.is_empty(), "{:?}", w.notices);
    assert_eq!(w.fake.requests().len(), 1);
}

#[test]
fn an_episodes_next_from_the_remote_plays_the_next_and_its_last_says_nothing_on_the_tv() {
    let mut detail = item(file());
    detail.summary.kind = ItemKind::Episode;
    let fake = Fake::new(detail, |req| info(|i| i.session_id = format!("s{}", req.item_id)));
    let mut w = World::new(fake, |_| ());
    w.start();
    w.open();
    assert_eq!(w.fake.requests()[0].controls.get(4), Some(&Control::Next));
    // The last episode: the remote's next finds nothing, and says nothing here.
    w.c.server_event(&command("s70", Control::Next, None, None));
    w.settle();
    assert!(w.fake.questions().iter().any(|q| q == "next"));
    assert!(w.notices.is_empty(), "{:?}", w.notices);
    assert_eq!(w.fake.requests().len(), 1);
    // With one after it, it plays that.
    w.fake.set_next(Some(ItemSummary { id: 71, kind: ItemKind::Episode, ..ItemSummary::default() }));
    w.c.server_event(&command("s70", Control::Next, None, None));
    w.settle();
    assert_eq!(w.fake.requests().last().map(|r| r.item_id), Some(71));
}

fn pick(session: &str, command: Control, stream_index: i64) -> ServerEvent {
    ServerEvent::PlayerCommand {
        session_id: session.into(),
        command,
        position_ms: None,
        offset_ms: None,
        stream_index: Some(stream_index),
        quality: None,
    }
}

/// The tracks the reports said, from the `from`-th on: `(state, audio, subtitles)`.
fn tracks_reported(w: &World, from: usize) -> Vec<(String, Option<i64>, Option<i64>)> {
    let reports = w.fake.reports();
    reports.iter().skip(from).map(|r| (r.state.as_str().to_string(), r.audio_index, r.subtitle_index)).collect()
}

#[test]
fn a_video_says_the_remote_may_pick_its_tracks_and_every_report_says_which_play() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    // Two audio tracks and two subtitle tracks: the remote picks among them, and the quality.
    let req = w.fake.requests()[0].clone();
    assert_eq!(
        req.controls,
        [
            Control::Play,
            Control::Pause,
            Control::Seek,
            Control::Skip,
            Control::Audio,
            Control::Subtitles,
            Control::Quality
        ]
    );
    // The audio the server chose, no subtitles: in the reports every 10 s, on pause, and at the end.
    w.advance(10_000);
    w.c.pause();
    w.settle();
    w.c.close();
    w.settle();
    let said = tracks_reported(&w, 0);
    assert_eq!(said.iter().map(|r| r.0.as_str()).collect::<Vec<_>>(), ["playing", "paused", "stopped"]);
    assert!(said.iter().all(|r| (r.1, r.2) == (Some(1), Some(-1))), "{said:?}");

    // A file without subtitles has none for the remote to pick.
    let mut bare = file();
    bare.streams.retain(|s| s.kind != pley_core::model::StreamKind::Subtitle);
    let mut w = World::new(Fake::new(item(bare), |_| info(|_| ())), |_| ());
    w.start();
    let controls = &w.fake.requests()[0].controls;
    assert_eq!(controls[controls.len() - 2..], [Control::Audio, Control::Quality]);
}

fn quality(session: &str, id: &str) -> ServerEvent {
    ServerEvent::PlayerCommand {
        session_id: session.into(),
        command: Control::Quality,
        position_ms: None,
        offset_ms: None,
        stream_index: None,
        quality: Some(id.into()),
    }
}

/// The quality the reports said, from the `from`-th on: `(state, quality)`.
fn qualities_reported(w: &World, from: usize) -> Vec<(String, Option<String>)> {
    w.fake.reports().iter().skip(from).map(|r| (r.state.as_str().to_string(), r.quality.clone())).collect()
}

#[test]
fn the_remotes_quality_plays_as_the_menus_does_and_every_report_says_which_is_picked() {
    let answer = |req: &PlaybackRequest| info(|i| i.session_id = format!("s{}", req.max_bitrate.map_or(1, |_| 2)));
    let mut w = World::new(Fake::new(item(file()), answer), |_| ());
    w.start();
    w.open();
    let from = w.fake.reports().len();
    let said = |state: &str, id: &str| (state.to_string(), Some(id.to_string()));
    // The one picked already: said again at once. One the menu doesn't offer, or another
    // session's: nothing.
    w.c.server_event(&quality("s1", "original"));
    w.c.server_event(&quality("s1", "best"));
    w.c.server_event(&quality("s2", "4m"));
    w.settle();
    assert_eq!(qualities_reported(&w, from), [said("playing", "original")]);
    assert_eq!(w.fake.requests().len(), 1);
    // Another: as picked in the menu, a new session made ready beside this one, which says the
    // pick as it begins.
    w.c.server_event(&quality("s1", "4m"));
    w.settle();
    let asked = w.fake.requests().last().cloned().unwrap();
    assert_eq!((asked.max_bitrate.is_some(), asked.keep_previous), (true, true));
    assert_eq!(
        qualities_reported(&w, from),
        [said("playing", "original"), said("stopped", "4m"), said("playing", "4m")]
    );
    assert_eq!(w.c.state().quality, "4 Mbps 720p");
}

#[test]
fn the_remotes_track_plays_as_the_menus_does_and_is_reported_at_once() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    let from = w.fake.reports().len();

    // Text subtitles, then picture ones drawn here from the server's .mks, then off: each said at once.
    w.c.server_event(&pick("s1", Control::Subtitles, 4));
    w.settle();
    assert!(w.fake.subtitle_asks().iter().any(|a| a.contains("/subtitles/4.vtt")), "{:?}", w.fake.subtitle_asks());
    w.c.server_event(&pick("s1", Control::Subtitles, 3));
    w.settle();
    assert!(w.fake.subtitle_asks().iter().any(|a| a.contains("/subtitles/3.mks")), "{:?}", w.fake.subtitle_asks());
    assert_eq!(selected(&w.c.state().subtitles), [Some(3)], "the menu shows the remote's pick");
    w.c.server_event(&pick("s1", Control::Subtitles, -1));
    w.settle();
    assert_eq!(selected(&w.c.state().subtitles), [None]);
    // What plays already changes nothing, and says so again, so the remote settles.
    w.c.server_event(&pick("s1", Control::Subtitles, -1));
    w.c.server_event(&pick("s1", Control::Audio, 1));
    w.settle();
    let playing = |audio, subtitles| ("playing".to_string(), Some(audio), Some(subtitles));
    assert_eq!(
        tracks_reported(&w, from),
        [playing(1, 4), playing(1, 3), playing(1, -1), playing(1, -1), playing(1, -1)]
    );
    // Saved as the menu's picks are, for the next episode or viewing.
    assert_eq!(w.fake.saved(), [(AudioChoice::Keep, Some(4)), (AudioChoice::Keep, Some(3)), (AudioChoice::Keep, None)]);
    // Another session's pick, or a track the file doesn't have: nothing changes.
    w.c.server_event(&pick("s2", Control::Subtitles, 4));
    w.c.server_event(&pick("s1", Control::Audio, 9));
    w.settle();
    assert_eq!((selected(&w.c.state().audio), selected(&w.c.state().subtitles)), (vec![Some(1)], vec![None]));
    assert_eq!(w.fake.requests().len(), 1, "a pick took a new session");
}

#[test]
fn an_audio_track_the_tv_cant_switch_to_in_place_plays_in_a_new_session_that_says_so() {
    // The session's id names its audio: the first the server's choice, then the pick.
    let answer = |req: &PlaybackRequest| {
        info(|i| {
            i.session_id = format!("s{}", req.audio_index.unwrap_or(1));
            i.audio_index = req.audio_index.or(Some(1));
        })
    };
    let mut w = World::new(Fake::new(item(file()), answer), |_| ());
    w.start();
    w.open();
    let from = w.fake.reports().len();
    // An E-AC-3 track switches in place: said at once.
    w.c.server_event(&pick("s1", Control::Audio, 1));
    w.settle();
    assert_eq!(tracks_reported(&w, from), [("playing".to_string(), Some(1), Some(-1))]);
    // TrueHD isn't decoded here: a new session, made ready beside this one, names it; this one's
    // last report still says the track it played.
    w.c.server_event(&pick("s1", Control::Audio, 2));
    w.settle();
    let asked = w.fake.requests().last().cloned().unwrap();
    assert_eq!((asked.audio_index, asked.keep_previous), (Some(2), true));
    assert_eq!(tracks_reported(&w, from + 1), [("stopped".to_string(), Some(1), Some(-1))]);
    assert_eq!(selected(&w.c.state().audio), [Some(2)]);
    w.open();
    w.c.pause();
    w.settle();
    assert_eq!(tracks_reported(&w, from + 2), [("paused".to_string(), Some(2), Some(-1))]);
    assert_eq!(w.c.session().map(|s| s.session_id.as_str()), Some("s2"));
}

/// What the screen is told the remote did with `event`, if anything.
fn said(w: &mut World, event: ServerEvent) -> Option<String> {
    let before = w.c.state().remote_notice_id;
    w.c.server_event(&event);
    w.settle();
    let s = w.c.state();
    (s.remote_notice_id != before).then(|| s.remote_notice.clone().unwrap_or_default())
}

#[test]
fn a_video_says_what_the_remote_changed_for_the_screen_to_show_and_nothing_for_the_rest() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    let said_as = |w: &mut World, event| said(w, event).unwrap_or_else(|| panic!("nothing was said"));
    // Another session's, a play while playing, and nothing next: nothing to say.
    assert_eq!(said(&mut w, command("s2", Control::Pause, None, None)), None);
    assert_eq!(said(&mut w, command("s1", Control::Play, None, None)), None);
    assert_eq!(said(&mut w, command("s1", Control::Next, None, None)), None);

    // A pause, the remote's until it plays again; a pause while paused says nothing.
    assert_eq!(said_as(&mut w, command("s1", Control::Pause, None, None)), "Paused");
    assert!(w.c.state().paused_by_remote);
    assert_eq!(said(&mut w, command("s1", Control::Pause, None, None)), None);
    // A skip says how far it was asked to go, a seek where to, in the player's times.
    assert_eq!(said_as(&mut w, command("s1", Control::Skip, None, Some(30_000))), "+30 s");
    assert_eq!(said_as(&mut w, command("s1", Control::Skip, None, Some(-10_000))), "−10 s");
    assert_eq!(said_as(&mut w, command("s1", Control::Seek, Some(754_000), None)), "Jumped to 12:34");
    assert_eq!(said_as(&mut w, command("s1", Control::Seek, Some(3_723_000), None)), "Jumped to 1:02:03");
    assert!(w.c.state().paused_by_remote, "a seek ended the remote's pause");
    assert_eq!(said_as(&mut w, command("s1", Control::Play, None, None)), "Playing");
    assert!(!w.c.state().paused_by_remote);
    // Played here, a pause of the remote's is over too.
    said_as(&mut w, command("s1", Control::Pause, None, None));
    w.c.play();
    w.settle();
    assert!(!w.c.state().paused_by_remote);

    // Tracks and qualities named as their menus name them; what is picked already says nothing.
    let label = |tracks: &[TrackChoice], i: i64| tracks.iter().find(|t| t.index == Some(i)).unwrap().label.clone();
    let english = label(&w.c.state().subtitles, 4);
    assert_eq!(said_as(&mut w, pick("s1", Control::Subtitles, 4)), format!("Subtitles: {english}"));
    assert_eq!(said(&mut w, pick("s1", Control::Subtitles, 4)), None);
    assert_eq!(said_as(&mut w, pick("s1", Control::Subtitles, -1)), "Subtitles off");
    assert_eq!(said(&mut w, pick("s1", Control::Subtitles, -1)), None);
    let truehd = label(&w.c.state().audio, 2);
    assert_eq!(said(&mut w, pick("s1", Control::Audio, 1)), None);
    assert_eq!(said_as(&mut w, pick("s1", Control::Audio, 2)), format!("Audio: {truehd}"));
    assert_eq!(said(&mut w, quality("s1", "original")), None);
    assert_eq!(said(&mut w, quality("s1", "best")), None);
    let menu = w.c.state().qualities.iter().find(|q| q.id == "4m").map(|q| q.label.clone()).unwrap();
    assert_eq!(said_as(&mut w, quality("s1", "4m")), format!("Quality: {menu}"));
    assert_eq!(said(&mut w, quality("s1", "4m")), None);
}

#[test]
fn a_video_stopped_or_in_trouble_obeys_nothing() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    w.c.server_event(&ServerEvent::SessionStopped { session_id: "s1".into(), message: None, by_admin: false });
    w.settle();
    let before = w.fake.calls().len();
    w.c.server_event(&command("s1", Control::Play, None, None));
    w.c.server_event(&command("s1", Control::Seek, Some(0), None));
    w.settle();
    assert_eq!(w.fake.calls().len(), before);
    assert!(matches!(w.c.state().phase, Phase::Error { .. }));
}

#[test]
fn tries_again_with_a_conversion_when_the_tv_cant_decode_the_file() {
    let fake = Fake::new(item(file()), |req| {
        info(|i| {
            if req.mode != PlaybackMode::Auto {
                i.session_id = "s2".into();
                i.method =
                    if req.mode == PlaybackMode::Remux { PlaybackMethod::Remux } else { PlaybackMethod::Transcode };
                i.hls = true;
                i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
            }
        })
    });
    let mut w = World::new(fake, |_| ());
    w.start();
    w.sim.fail(3, "decoder");
    w.advance(100);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Transcode]);
    let load = &w.sim.loads()[1];
    assert_eq!((load.kind, load.url.as_str()), (MediaKind::Hls, "http://nas:7539/api/media/pley_mk_KEY2/master.m3u8"));
}

#[test]
fn audio_the_tv_cant_decode_is_asked_again_without_that_codec_and_the_server_converts_it() {
    // Without E-AC-3 in the caps, the server converts the file's E-AC-3 in a remux.
    let fake = Fake::new(item(file()), |req| {
        info(|i| {
            if req.mode == PlaybackMode::Transcode {
                i.session_id = "s3".into();
                i.method = PlaybackMethod::Transcode;
                i.hls = true;
                i.url = "/api/media/pley_mk_KEY3/master.m3u8".into();
            } else if !req.caps.audio_codecs.iter().any(|c| c == "eac3") {
                i.session_id = "s2".into();
                i.method = PlaybackMethod::Remux;
                i.hls = true;
                i.audio_converted = true;
                i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
            }
        })
    });
    let mut w = World::new(fake, |_| ());
    w.start();
    w.open();
    w.advance(2_000);
    let at = w.c.live_position_ms();
    // LG's pipeline doesn't say which codec: the file's track that plays (E-AC-3) is the one.
    w.sim.fail(3, "audio decoder");
    w.advance(100);
    let requests = w.fake.requests();
    assert!(requests[0].caps.audio_codecs.iter().any(|c| c == "eac3"));
    // The same mode, not a remux that would copy the same E-AC-3 again.
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Auto]);
    let again = &requests[1];
    assert_eq!(again.start_ms, Some(at));
    let caps = &again.caps;
    assert!(!caps.audio_codecs.iter().chain(&caps.audio_decode).chain(&caps.audio_passthrough).any(|c| c == "eac3"));
    assert!(caps.audio_decode.iter().any(|c| c == "ac3"));
    assert_eq!(w.sim.loads()[1].kind, MediaKind::Hls);
    assert_eq!(w.c.state().note.as_deref(), Some("This device couldn't play the original audio."));
    assert_eq!(w.c.state().method.as_deref(), Some("Direct stream · Audio transcoding"));

    // Its video fails next: the ladder goes on, still without E-AC-3.
    w.open();
    w.sim.fail(3, "decoder");
    w.advance(100);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Auto, PlaybackMode::Transcode]);
    assert!(!w.fake.requests()[2].caps.audio_codecs.iter().any(|c| c == "eac3"));
}

#[test]
fn a_track_picked_whose_codec_failed_here_goes_to_the_server() {
    let fake = Fake::new(item(remux()), |req| {
        info(|i| {
            i.audio_index = req.audio_index.or(Some(3));
            if !req.caps.audio_codecs.iter().any(|c| c == "eac3") {
                i.session_id = "s2".into();
                i.audio_index = req.audio_index.or(Some(2));
            }
        })
    });
    let mut w = World::new(fake, |_| ());
    w.start();
    w.open();
    // The server's pick, the English E-AC-3, fails: asked again, the server plays the AC-3 as it is.
    w.sim.fail(3, "audio decoder");
    w.advance(100);
    w.open();
    assert_eq!(w.c.session().map(|s| s.session_id.as_str()), Some("s2"));
    assert_eq!(selected(&w.c.state().audio), [Some(2)]);
    // The French E-AC-3 picked isn't switched to in place: a new session names it, for the server to convert.
    w.c.select_audio(4);
    w.settle();
    let requests = w.fake.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2].audio_index, Some(4));
    assert!(!requests[2].caps.audio_codecs.iter().any(|c| c == "eac3"));
}

#[test]
fn an_audio_failure_before_the_switch_is_the_track_the_file_starts_with() {
    // The file starts with E-AC-3; once that is refused, the server picks the AC-3 beside it.
    let mut f = file();
    f.streams = vec![
        f.streams[0].clone(),
        stream(1, "audio", "eac3", Some("eng"), true, |s| s.channels = Some(6)),
        stream(2, "audio", "ac3", Some("eng"), false, |s| s.channels = Some(6)),
    ];
    let fake = Fake::new(item(f), |req| {
        info(|i| {
            let eac3 = req.caps.audio_codecs.iter().any(|c| c == "eac3");
            i.audio_index = req.audio_index.or(Some(if eac3 { 1 } else { 2 }));
            if req.mode == PlaybackMode::Remux {
                i.session_id = "s3".into();
                i.method = PlaybackMethod::Remux;
                i.hls = true;
                i.url = "/api/media/pley_mk_KEY3/master.m3u8".into();
            } else if !eac3 {
                i.session_id = "s2".into();
            }
        })
    });
    let mut w = World::new(fake, |_| ());
    w.start();
    w.open();
    w.sim.fail(3, "audio decoder");
    w.advance(100);
    // The AC-3 is switched to once the pipeline lists its tracks; before that, the E-AC-3 the
    // file starts with fails again. The AC-3 isn't refused: a remux carries it alone.
    assert_eq!(w.sim.loads().len(), 2);
    w.sim.fail(3, "audio decoder");
    w.advance(100);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Auto, PlaybackMode::Remux]);
    let caps = &w.fake.requests()[2].caps;
    assert!(caps.audio_decode.iter().any(|c| c == "ac3"));
    assert!(!caps.audio_codecs.iter().any(|c| c == "eac3"));
}

// ---- the server out of reach

/// A playback that has shown its picture, standing still.
fn playing() -> World {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    w
}

#[test]
fn keeps_the_place_and_waits_for_the_server_then_starts_again_where_it_was() {
    let mut w = playing();
    w.fake.set_down(true);
    w.sim.wait(true);
    w.sim.fail(2, "connection failed");
    w.advance(10);
    assert!(w.c.state().reconnecting);
    assert_eq!(w.c.state().phase, Phase::Buffering);
    // Away 30 s: no session spent, no conversion, no error.
    w.advance(30_000);
    assert_eq!(w.fake.requests().len(), 1);
    assert_eq!(w.c.state().phase, Phase::Buffering);
    w.fake.set_down(false);
    w.advance(2_100);
    assert!(!w.c.state().reconnecting);
    let starts: Vec<(PlaybackMode, Option<i64>)> = w.fake.requests().iter().map(|r| (r.mode, r.start_ms)).collect();
    assert_eq!(starts, [(PlaybackMode::Auto, Some(600_000)), (PlaybackMode::Auto, Some(600_000))]);
}

#[test]
fn says_so_after_90_s_and_try_again_starts_over() {
    let mut w = playing();
    w.fake.set_down(true);
    w.sim.fail(2, "connection failed");
    w.advance(89_000);
    assert_eq!(w.c.state().phase, Phase::Buffering);
    w.advance(3_000);
    let Phase::Error { title, can_retry, .. } = &w.c.state().phase else { panic!("not an error") };
    assert_eq!((title.as_deref(), *can_retry), (Some("Can't reach your server"), true));
    assert!(!w.c.state().reconnecting);
    w.fake.set_down(false);
    w.c.retry();
    w.advance(2_500);
    assert_eq!(w.fake.requests().len(), 2);
    assert!(!matches!(w.c.state().phase, Phase::Error { .. }));
}

#[test]
fn waits_out_a_transcoder_restart_mid_film_then_plays_on() {
    let mut w = playing();
    w.fake.set_restarting(true);
    w.sim.fail(2, "connection failed");
    w.advance(3_000);
    assert!(w.c.state().reconnecting);
    // The server answers all along; each new session it gives way to fails the same way, and the
    // wait goes on rather than ending in an error.
    w.advance(30_000);
    assert!(w.c.state().reconnecting);
    assert_eq!(w.c.state().phase, Phase::Buffering);
    w.fake.set_restarting(false);
    w.advance(2_500);
    assert!(!w.c.state().reconnecting);
    assert!(!matches!(w.c.state().phase, Phase::Error { .. }));
}

#[test]
fn a_transcoder_away_90_s_in_all_shows_the_server_s_words() {
    let mut w = playing();
    w.fake.set_restarting(true);
    w.sim.fail(2, "connection failed");
    w.advance(89_000);
    assert_eq!(w.c.state().phase, Phase::Buffering);
    w.advance(4_000);
    let Phase::Error { message, title, .. } = &w.c.state().phase else { panic!("not an error") };
    assert_eq!((message.as_str(), title.as_deref()), ("The transcoder isn't running.", None));
    assert!(!w.c.state().reconnecting);
}

#[test]
fn says_so_at_once_when_the_server_is_off_as_play_is_pressed() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.fake.set_down(true);
    w.start();
    let Phase::Error { title, can_retry, .. } = &w.c.state().phase else { panic!("not an error") };
    assert_eq!((title.as_deref(), *can_retry), (Some("Can't reach your server"), true));
}

#[test]
fn waits_for_the_server_rather_than_converting_when_a_stall_finds_it_gone() {
    let mut w = playing();
    w.fake.set_down(true);
    w.sim.wait(true);
    // The TV's own player says nothing: 12 s without moving.
    w.advance(13_000);
    assert!(w.c.state().reconnecting);
    w.fake.set_down(false);
    w.advance(2_100);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Auto]);
}

// ---- dropped frames

/// A file played as it is, its frames counted: E-AC-3, and an AC-3 track the TV plays too.
fn counting() -> World {
    let mut f = file();
    f.streams[2] = stream(2, "audio", "ac3", Some("eng"), false, |s| s.channels = Some(6));
    let mut w = World::new(Fake::new(item(f), |_| info(|_| ())), |_| ());
    w.start();
    w.open();
    w.frames = Some((0, 0));
    w
}

#[test]
fn dropped_frames_convert_a_video_that_drops_many() {
    let mut w = counting();
    w.drop_frames(4, 0);
    w.drop_frames(14, 130);
    assert_eq!(&w.fake.modes()[..2], [PlaybackMode::Auto, PlaybackMode::Transcode]);
}

#[test]
fn ten_frames_dropped_in_a_row_convert_a_video_at_once_with_the_file_playing_meanwhile() {
    let mut w = World::new(Fake::new(item(file()), live_converted), |_| ());
    w.start();
    w.open();
    w.frames = Some((0, 0));
    w.drop_frames(4, 0);
    w.sim.set_longest_drop(Some(9));
    w.drop_frames(4, 9);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto]);
    w.sim.set_longest_drop(Some(10));
    w.fake.hold_segments();
    w.drop_frames(3, 10);
    let kept: Vec<_> = w.fake.requests().iter().map(|r| (r.mode, r.keep_previous)).collect();
    assert_eq!(kept, [(PlaybackMode::Auto, false), (PlaybackMode::Transcode, true)]);
    // The file plays on while the conversion is made ready.
    assert_eq!((w.sim.loads().len(), &w.c.state().phase), (1, &Phase::Playing));
    w.fake.release_segment();
    w.until(|w| w.sim.loads().len() == 2);
}

#[test]
fn dropped_frames_arent_counted_as_a_track_switch_drops_them() {
    let mut w = counting();
    w.drop_frames(4, 0);
    w.c.select_audio(2);
    assert_eq!(w.sim.switched().last(), Some(&1));
    w.drop_frames(14, 130);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto]);
    // Counted again after: a video that drops them later still converts.
    w.drop_frames(14, 130);
    assert_eq!(&w.fake.modes()[..2], [PlaybackMode::Auto, PlaybackMode::Transcode]);
}

#[test]
fn the_tvs_network_speed_is_read_for_playback_details_alone_not_all_through_playback() {
    let mut w = counting();
    w.drop_frames(10, 0);
    // The frames are sampled every 2 s; LG's network speed reads a file, so they leave it.
    assert_eq!(w.sim.network_asks(), 0);
    let _ = w.c.engine_stats();
    assert_eq!(w.sim.network_asks(), 1);
}

// ---- stalls (Info's count)

#[test]
fn stalls_count_a_playing_video_waiting_for_more_not_the_wait_of_its_own_seek() {
    let mut w = playing();
    assert_eq!(w.c.state().phase, Phase::Playing);
    w.sim.wait(true);
    w.advance(10);
    w.sim.wait(false);
    w.advance(10);
    assert_eq!(w.c.state().stalls, 1);
    w.c.seek_to(1_200_000);
    w.sim.wait(true);
    w.advance(10);
    w.sim.wait(false);
    w.advance(10);
    assert_eq!(w.c.state().stalls, 1);
    w.advance(3_000);
    w.sim.wait(true);
    w.advance(10);
    assert_eq!(w.c.state().stalls, 2);
}

// ---- Automatic

/// The original as it is; a conversion asked for, or the original converted at the server's quality for it.
fn converted(req: &PlaybackRequest) -> pley_core::model::PlaybackInfo {
    info(|i| {
        if req.mode != PlaybackMode::Auto {
            i.session_id = format!("s{}", req.max_bitrate.map_or("t".to_string(), |b| b.to_string()));
            i.method = PlaybackMethod::Transcode;
            i.hls = true;
            i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
            i.auto_quality = if req.max_bitrate.is_some() { None } else { Some("30m".into()) };
        }
    })
}

#[test]
fn automatic_plays_the_original_and_its_menu_says_so_in_the_menus_order() {
    let mut w = automatic(item(file()), Memory::default(), None, converted);
    let asked: Vec<(PlaybackMode, Option<u32>)> = w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect();
    assert_eq!(asked, [(PlaybackMode::Auto, None)]);
    assert_eq!(w.c.state().quality, "Automatic · Original");
    let ids: Vec<&str> = w.c.state().qualities.iter().map(|q| q.id).collect();
    assert_eq!(ids, ["original", "auto", "30m", "15m", "20m", "12m", "8m", "4m", "2m"]);
    let chosen: Vec<&str> = w.c.state().qualities.iter().filter(|q| q.selected).map(|q| q.id).collect();
    assert_eq!(chosen, ["auto"]);
    w.c.close();
}

#[test]
fn automatic_keeps_the_dolby_vision_guard_of_the_original() {
    let fake = Fake::new(item(dv_file(8, "mkv")), converted);
    let mut w = World::with_dv(fake, &["mp4", "ts"], |env| env.quality = Arc::new(Picked::new("auto")));
    w.start();
    assert_eq!(w.fake.modes(), [PlaybackMode::Remux]);
}

/// A network too slow for the file, as LG's pipeline shows it: the buffer
/// refilling at 1.25 times the video's pace (50 Mbps at least, under 1.5 × the
/// file's 40), then 40 Mbps arriving at half speed, and a wait of 2.5 s:
/// 40 × 0.5 × 0.75 = 15 → 15 Mbps 4K.
fn slow_network(w: &mut World) {
    w.play(8, 1.25);
    w.play(20, 0.5);
    w.wait(2_500);
    w.advance(2_500);
}

#[test]
fn automatic_steps_down_on_a_2_s_wait_from_where_it_was_and_says_so_once() {
    let memory = Memory::default();
    let mut w = automatic(item(file()), memory.clone(), None, converted);
    slow_network(&mut w);
    let asked: Vec<(PlaybackMode, Option<u32>, Option<u32>)> =
        w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate, r.max_height)).collect();
    assert_eq!(asked, [(PlaybackMode::Auto, None, None), (PlaybackMode::Transcode, Some(15_000), Some(2160))]);
    assert!(w.fake.requests()[1].start_ms.unwrap() > 600_000);
    // Made ready beside the original, which ends once the step's stream is there.
    assert!(w.fake.requests()[1].keep_previous);
    let calls = w.fake.calls();
    let at = |c: &str| calls.iter().position(|x| x == c);
    assert!(at("start transcode").is_some() && at("delete s1") > at("start transcode"), "{calls:?}");
    assert_eq!(w.notices, ["Quality lowered to 15 Mbps 4K"]);
    assert_eq!(w.c.state().quality, "Automatic · 15 Mbps 4K");
    assert_eq!(w.c.state().note.as_deref(), Some("Lowered for your connection"));
    assert_eq!(auto_hint(&w), "Now 15 Mbps 4K · Lowered for your connection");
    assert_eq!(memory.value().map(|m| m.kbps), Some(15_000.0));
}

#[test]
fn automatic_plays_the_original_on_through_waits_on_a_network_that_carries_1_5_times_the_file() {
    let mut w = automatic(item(file()), Memory::default(), None, converted);
    // LG's measure: the buffer refilling at twice the video's pace shows 80 Mbps at least.
    w.play(12, 2.0);
    w.wait(2_500);
    w.ready();
    w.play(4, 0.5);
    w.wait(2_500);
    w.ready();
    w.play(4, 0.5);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto]);
    assert_eq!(w.c.state().quality, "Automatic · Original");
}

#[test]
fn automatic_doesnt_count_the_wait_of_a_seek_nor_waits_while_paused() {
    let mut w = automatic(item(file()), Memory::default(), None, converted);
    w.play(6, 1.2);
    w.c.seek_to(1_200_000);
    w.sim.set_position(1_200_000);
    w.buffered_end = 1_200_000.0;
    w.wait(3_000);
    w.ready();
    w.c.pause();
    w.wait(3_000);
    w.advance(3_000);
    w.wait(3_000);
    w.advance(3_000);
    assert_eq!(w.fake.requests().len(), 1);
}

#[test]
fn automatic_leaves_the_originals_dropped_frames_to_the_fallback_and_lowers_a_conversion_that_drops_them() {
    let mut w = automatic(item(file()), Memory::default(), None, converted);
    w.frames = Some((0, 0));
    w.drop_frames(4, 0);
    w.drop_frames(14, 130);
    w.advance(2_500);
    // As ever: the server's own quality for the file, once.
    let asked = |w: &World| w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect::<Vec<_>>();
    assert_eq!(asked(&w), [(PlaybackMode::Auto, None), (PlaybackMode::Transcode, None)]);
    w.ready();
    // Within 20 s of that change, nothing more.
    w.frames = Some((0, 0));
    w.drop_frames(14, 130);
    assert_eq!(w.fake.requests().len(), 2);
    // Then the conversion, at 30 Mbps 4K, goes one step down.
    w.drop_frames(4, 0);
    w.drop_frames(14, 130);
    w.advance(2_500);
    assert_eq!(asked(&w)[2..], [(PlaybackMode::Transcode, Some(15_000))]);
    assert_eq!(w.c.state().note.as_deref(), Some("The original didn't play smoothly on this device."));
}

#[test]
fn automatic_starts_the_next_title_at_the_remembered_network_and_picking_it_again_starts_afresh() {
    let memory = Memory::default();
    let mut first = automatic(item(file()), memory.clone(), None, converted);
    slow_network(&mut first);
    first.c.close();

    let mut next = automatic(item(file()), memory.clone(), None, converted);
    let asked = |w: &World| w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect::<Vec<_>>();
    assert_eq!(asked(&next), [(PlaybackMode::Transcode, Some(15_000))]);
    assert_eq!(next.c.state().quality, "Automatic · 15 Mbps 4K");
    next.c.select_quality("auto");
    next.advance(2_500);
    assert_eq!(asked(&next)[1..], [(PlaybackMode::Auto, None)]);
    assert_eq!(memory.value(), None);
    assert_eq!(next.picked(), ["auto"]);
}

#[test]
fn automatic_starts_where_the_server_says_this_network_allows_over_the_tvs_own_memory() {
    let memory = Memory::with(3_000.0, WALL - 60_000);
    let server = FakeNetwork::new(Some(Some(Remembered { kbps: 16_000.0, at: WALL - 3_600_000 })));
    let mut w = automatic(item(file()), memory.clone(), Some(server.clone()), converted);
    assert_eq!(server.asked(), 1);
    let asked: Vec<(PlaybackMode, Option<u32>)> = w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect();
    assert_eq!(asked, [(PlaybackMode::Transcode, Some(15_000))]);
    assert_eq!(w.c.state().note.as_deref(), Some("Lowered for your connection"));
    w.c.close();

    let none = FakeNetwork::new(Some(None));
    let fresh = automatic(item(file()), memory, Some(none), converted);
    let asked: Vec<(PlaybackMode, Option<u32>)> =
        fresh.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect();
    assert_eq!(asked, [(PlaybackMode::Auto, None)]);
}

#[test]
fn automatic_goes_by_the_tvs_own_memory_when_the_server_cant_say() {
    let memory = Memory::with(9_000.0, WALL - 60_000);
    let w = automatic(item(file()), memory, Some(FakeNetwork::new(None)), converted);
    let asked: Vec<(PlaybackMode, Option<u32>)> = w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect();
    assert_eq!(asked, [(PlaybackMode::Transcode, Some(8_000))]);
}

#[test]
fn automatic_asks_nothing_of_the_network_for_a_quality_picked() {
    let server = FakeNetwork::new(Some(Some(Remembered { kbps: 2_000.0, at: 0 })));
    let network = server.clone();
    let mut w = World::new(Fake::new(item(file()), converted), move |env| {
        env.quality = Arc::new(Picked::new("original"));
        env.network = Some(network);
    });
    w.start();
    assert_eq!(server.asked(), 0);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto]);
}

#[test]
fn automatic_tells_the_server_the_ceiling_of_a_step_down_and_to_forget_it_when_picked_again() {
    let server = FakeNetwork::new(Some(None));
    let mut w = automatic(item(file()), Memory::default(), Some(server.clone()), converted);
    slow_network(&mut w);
    assert_eq!(server.told(), [Some(15_000.0)]);
    w.c.select_quality("auto");
    w.settle();
    assert_eq!(server.told(), [Some(15_000.0), None]);
}

#[test]
fn automatic_doesnt_start_again_when_original_is_picked_while_it_plays_the_original() {
    let mut w = automatic(item(file()), Memory::default(), None, converted);
    w.c.select_quality("original");
    w.advance(2_500);
    assert_eq!(w.fake.requests().len(), 1);
    assert_eq!(w.picked(), ["original"]);
    assert_eq!(w.c.state().quality, "Original");
}

// ---- on LG, whose player goes black between streams

/// As `converted`, from a server whose conversions' bitrate changes as they are sent.
fn live_converted(req: &PlaybackRequest) -> pley_core::model::PlaybackInfo {
    let mut i = converted(req);
    i.live_bitrate = req.mode != PlaybackMode::Auto;
    i
}

/// The original, converted by the server at 30 Mbps 4K, its bitrate changing as it is sent.
fn converts_original(_: &PlaybackRequest) -> pley_core::model::PlaybackInfo {
    info(|i| {
        i.method = PlaybackMethod::Transcode;
        i.hls = true;
        i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
        i.auto_quality = Some("30m".into());
        i.live_bitrate = true;
    })
}

/// A 1080p film of 20 Mbps.
fn hd() -> pley_core::model::MediaFile {
    let mut f = file();
    f.bitrate = Some(20_000_000);
    f.width = Some(1920);
    f.height = Some(1080);
    f.streams[0] = stream(0, "video", "hevc", None, true, |s| {
        s.width = Some(1920);
        s.height = Some(1080);
    });
    f
}

#[test]
fn lg_steps_a_conversions_bitrate_as_it_is_sent() {
    let server = FakeNetwork::new(Some(Some(Remembered { kbps: 9_000.0, at: WALL })));
    let mut w = automatic(item(hd()), Memory::default(), Some(server.clone()), live_converted);
    let asked: Vec<(PlaybackMode, Option<u32>, Option<u32>)> =
        w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate, r.max_height)).collect();
    assert_eq!(asked, [(PlaybackMode::Transcode, Some(8_000), Some(1080))]);
    assert_eq!(w.c.state().quality, "Automatic · 8 Mbps 1080p");
    // 8 Mbps arriving at 0.7 of its pace: 8 × 0.7 × 0.75 = 4.2 → 4 Mbps, still 1080p.
    w.play(12, 0.7);
    w.wait(2_500);
    w.ready();
    assert_eq!(w.fake.bitrates(), ["bitrate s8000 4000"]);
    assert_eq!(w.fake.requests().len(), 1);
    assert_eq!(w.sim.loads().len(), 1);
    assert_eq!(w.c.state().quality, "Automatic · 4 Mbps 1080p");
    assert_eq!(w.c.state().note.as_deref(), Some("Lowered for your connection"));
    assert_eq!(auto_hint(&w), "Now 4 Mbps 1080p · Lowered for your connection");
    assert_eq!(w.notices, ["Quality lowered to 4 Mbps 1080p"]);
    // What the network carries, for the next title.
    assert_eq!(server.told(), [Some(4_200.0)]);

    // Again 20 s on: 4 × 0.3 × 0.75 is 0.9, but 1080p keeps 3 Mbps.
    w.play(21, 0.3);
    w.wait(2_500);
    w.ready();
    assert_eq!(w.fake.bitrates(), ["bitrate s8000 4000", "bitrate s8000 3000"]);
    // Below that, the network waits: no new stream, ever.
    w.play(21, 0.3);
    w.wait(2_500);
    w.ready();
    w.play(21, 0.3);
    assert_eq!(w.fake.bitrates().len(), 2);
    assert_eq!(w.fake.requests().len(), 1);
    assert_eq!(w.c.state().quality, "Automatic · 3 Mbps 1080p");
}

#[test]
fn lg_steps_back_up_the_same_way_and_a_new_stream_of_the_quality_goes_on_where_it_came_to() {
    let server = FakeNetwork::new(Some(Some(Remembered { kbps: 9_000.0, at: WALL })));
    let mut w = automatic(item(hd()), Memory::default(), Some(server), live_converted);
    w.play(12, 0.7);
    w.wait(2_500);
    w.ready();
    assert_eq!(w.fake.bitrates(), ["bitrate s8000 4000"]);
    // A recovery's new stream goes on at 4 Mbps too.
    w.sim.fail(2, "connection reset");
    w.advance(2_500);
    let asked: Vec<(PlaybackMode, Option<u32>)> = w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate)).collect();
    assert_eq!(asked, [(PlaybackMode::Transcode, Some(8_000)), (PlaybackMode::Transcode, Some(8_000))]);
    assert_eq!(w.fake.bitrates(), ["bitrate s8000 4000", "bitrate s8000 4000"]);
    w.ready();
    // The buffer refilling at 4 times its pace says the network carries 16 Mbps at least: 1.6 × 8 Mbps.
    w.play(8, 4.0);
    w.play(310, 1.02);
    assert_eq!(w.fake.bitrates(), ["bitrate s8000 4000", "bitrate s8000 4000", "bitrate s8000 8000"]);
    assert_eq!(w.fake.requests().len(), 2);
    assert_eq!(w.c.state().quality, "Automatic · 8 Mbps 1080p");
}

#[test]
fn lg_plays_on_as_it_was_when_the_server_cant_change_the_bitrate() {
    let server = FakeNetwork::new(Some(Some(Remembered { kbps: 9_000.0, at: WALL })));
    let mut w = automatic(item(hd()), Memory::default(), Some(server), live_converted);
    w.fake.refuse_bitrates();
    w.play(12, 0.7);
    w.wait(2_500);
    w.ready();
    assert_eq!(w.fake.bitrates(), ["bitrate s8000 4000"]);
    assert_eq!(w.c.state().quality, "Automatic · 8 Mbps 1080p");
    // From then on, a stream that can't change: short waits don't move it, and nothing is asked again.
    w.play(21, 1.2);
    w.wait(800);
    w.ready();
    w.play(10, 1.2);
    w.wait(800);
    w.ready();
    w.play(10, 1.2);
    assert_eq!(w.fake.bitrates().len(), 1);
    assert_eq!(w.fake.requests().len(), 1);
}

#[test]
fn lg_steps_the_original_the_server_converts_and_automatic_picked_again_sends_it_back_to_its_own_bitrate() {
    let mut w = automatic(item(file()), Memory::default(), None, converts_original);
    assert_eq!(w.c.state().quality, "Automatic · 30 Mbps 4K");
    // 30 × 0.5 × 0.75 = 11.25 → 11 Mbps, still 4K.
    w.play(12, 0.5);
    w.wait(2_500);
    w.ready();
    assert_eq!(w.fake.bitrates(), ["bitrate s1 11000"]);
    assert_eq!(w.c.state().quality, "Automatic · 11 Mbps 4K");
    assert_eq!(w.c.state().note.as_deref(), Some("Lowered for your connection"));
    w.c.select_quality("auto");
    w.advance(10);
    assert_eq!(w.fake.bitrates(), ["bitrate s1 11000", "bitrate s1 30000"]);
    assert_eq!(w.fake.requests().len(), 1);
    assert_eq!(w.c.state().quality, "Automatic · 30 Mbps 4K");
    assert_eq!(w.c.state().note, None);
}

#[test]
fn lg_moves_the_original_to_a_conversion_only_once_its_picture_stops_for_2_s() {
    let mut w = automatic(item(file()), Memory::default(), None, live_converted);
    w.wait(800);
    w.ready();
    w.play(10, 1.2);
    w.wait(800);
    w.ready();
    w.play(40, 0.8);
    assert_eq!(w.fake.requests().len(), 1);
    // 40 Mbps arriving at 0.8 of its pace: 40 × 0.8 × 0.75 = 24 → 15 Mbps 4K, a new stream made ready
    // beside it. The buffer refilling at 1.2 showed 48 Mbps at least: under 1.5 times the file's.
    w.wait(2_500);
    w.advance(2_500);
    let asked: Vec<(PlaybackMode, Option<u32>, bool)> =
        w.fake.requests().iter().map(|r| (r.mode, r.max_bitrate, r.keep_previous)).collect();
    assert_eq!(asked, [(PlaybackMode::Auto, None, false), (PlaybackMode::Transcode, Some(15_000), true)]);
    assert!(w.fake.bitrates().is_empty());
}

#[test]
fn lg_plays_the_original_on_through_dropped_frames_past_its_first_minute() {
    let server = FakeNetwork::new(Some(None));
    let mut w = automatic(item(file()), Memory::default(), Some(server.clone()), converted);
    w.frames = Some((0, 0));
    w.drop_frames(62, 0);
    w.drop_frames(14, 130);
    w.advance(2_500);
    assert_eq!(w.fake.requests().len(), 1);
    // 40 × 0.75 = 30 → 30 Mbps 4K, where the next title starts.
    assert_eq!(server.told(), [Some(30_000.0)]);
    assert_eq!(w.c.state().quality, "Automatic · Original");
}

// ---- on an engine that keeps the last picture between streams (Xbox), as on Android

#[test]
fn automatic_goes_down_and_back_up_where_the_picture_is_kept() {
    let mut w = automatic_on(
        |s| s.set_keeps_picture(true),
        item(hd()),
        Memory::default(),
        None,
        |req| match req.max_bitrate {
            Some(_) => live_converted(req),
            None => info(|_| ()),
        },
    );
    w.sim.set_download_kbps(Some(10_000.0));
    w.play(4, 0.5);
    w.wait(2_500);
    w.ready();
    w.advance(500);
    let asked = |w: &World| w.fake.requests().iter().map(|r| r.max_bitrate).collect::<Vec<_>>();
    assert_eq!(asked(&w).len(), 2, "{:?}", asked(&w));
    assert!(asked(&w)[1].is_some());
    assert!(w.notices[0].starts_with("Quality lowered to "), "{:?}", w.notices);
    // Calm minutes on a network that carries it: other streams, back to the original.
    w.sim.set_download_kbps(Some(60_000.0));
    w.play(1_500, 1.0);
    assert_eq!(w.c.state().quality, "Automatic · Original", "{:?}", asked(&w));
    assert_eq!(asked(&w).last(), Some(&None));
}

#[test]
fn automatic_counts_the_originals_dropped_frames_as_its_own_step_down() {
    let mut w = automatic_on(|s| s.set_keeps_picture(true), item(file()), Memory::default(), None, converted);
    w.frames = Some((0, 0));
    // Past the title's first minute too: the picture is kept.
    w.drop_frames(70, 0);
    w.drop_frames(14, 130);
    w.advance(1_000);
    let asked: Vec<_> = w.fake.requests().iter().map(|r| (r.mode, r.keep_previous)).collect();
    assert_eq!(asked, [(PlaybackMode::Auto, false), (PlaybackMode::Transcode, true)]);
    assert_eq!(w.notices, ["Quality lowered to 30 Mbps 4K"]);
    assert_eq!(w.c.state().note.as_deref(), Some("Lowered for this device"));
    // The menu's Original is the way back.
    assert!(!w.c.state().can_play_original);
}

#[test]
fn automatic_goes_lower_by_itself_when_the_server_converts_too_slowly() {
    let mut w = automatic_on(
        |s| s.set_keeps_picture(true),
        item(file()),
        Memory::default(),
        None,
        |req| if req.max_bitrate.is_some() { live_converted(req) } else { converts_original(req) },
    );
    w.fake.set_converting(Some(0.6));
    // Loaded, but not moving.
    w.advance(20_000);
    w.sim.stand_still(true);
    while w.now < 45_000 && w.notices.is_empty() {
        w.advance(500);
    }
    assert!(!w.c.state().suggest_lower_quality);
    assert!(w.notices.iter().any(|n| n.starts_with("Quality lowered to ")), "{:?}", w.notices);
}

// ---- a change while it plays

/// The original as it is (s1); a conversion asked for (s4000, s2000…).
fn answer(req: &PlaybackRequest) -> pley_core::model::PlaybackInfo {
    info(|i| {
        if let Some(b) = req.max_bitrate {
            i.session_id = format!("s{b}");
            i.method = PlaybackMethod::Transcode;
            i.hls = true;
            i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
        }
    })
}

/// A playback whose picture shows; the calls so far forgotten.
fn shown() -> World {
    let mut w = World::new(Fake::new(item(file()), answer), |_| ());
    w.start();
    w.open();
    w.fake.clear_calls();
    w
}

#[test]
fn makes_the_new_stream_ready_beside_the_one_playing_then_moves_to_it_from_where_that_one_got_to() {
    let mut w = shown();
    w.fake.hold_segments();
    w.c.select_quality("4m");
    w.until(|w| w.fake.calls().len() == 4);
    let r = &w.fake.requests()[1];
    assert_eq!((r.keep_previous, r.max_bitrate, r.start_ms), (true, Some(4000), Some(600_000)));
    // Asked for as the TV's player will: the playlist, the size it lists first, and the segment 4 s on.
    assert_eq!(
        w.fake.calls(),
        [
            "start transcode",
            "GET pley_mk_KEY2/master.m3u8",
            "GET pley_mk_KEY2/v0/index.m3u8",
            "HEAD pley_mk_KEY2/v0/151.ts"
        ]
    );
    // The one playing plays on meanwhile, without a ring.
    assert_eq!(w.sim.loads().len(), 1);
    assert_eq!(w.c.state().phase, Phase::Playing);
    w.sim.set_position(601_500);
    w.fake.release_segment();
    w.until(|w| w.sim.loads().len() == 2);
    w.settle();
    // Then it ends, at where it got to, and the engine moves on from there.
    assert_eq!(w.fake.calls()[4..], ["progress stopped 601500", "delete s1"]);
    let load = &w.sim.loads()[1];
    assert_eq!((load.kind, load.start_ms), (MediaKind::Hls, 601_500));
    assert_eq!(load.url, "http://nas:7539/api/media/pley_mk_KEY2/master.m3u8");
    assert_eq!(w.c.state().phase, Phase::Preparing);
    assert!(w.c.state().switching);
    w.advance(400);
    assert!(!w.c.state().switching);
}

#[test]
fn the_last_picture_stays_meanwhile_on_an_engine_that_keeps_it() {
    let mut w = shown();
    w.sim.set_keeps_picture(true);
    w.c.select_quality("4m");
    w.until(|w| w.sim.loads().len() == 2);
    let s = w.c.state();
    assert_eq!((s.switching, s.picture_kept, s.first_frame_ms), (true, true, None));
    w.open();
    let s = w.c.state();
    assert!(!s.switching && !s.picture_kept && s.first_frame_ms.is_some());
    // One that failed has nothing to keep.
    w.sim.fail(4, "the stream couldn't be opened");
    w.advance(50);
    assert_eq!(w.sim.loads().len(), 3);
    assert!(!w.c.state().picture_kept);
}

/// [`shown`], on an engine that goes on to the next stream as it plays.
fn swapping() -> World {
    let mut w = shown();
    w.sim.set_keeps_picture(true);
    w.sim.set_can_swap(true);
    w.c.select_quality("4m");
    w.until(|w| w.sim.commands().iter().any(|c| c.starts_with("swap")));
    w
}

#[test]
fn an_engine_that_can_goes_on_to_the_new_stream_as_the_last_one_plays() {
    let mut w = swapping();
    let first = w.sim.source();
    assert_eq!(w.sim.commands().last().map(String::as_str), Some("swap Hls 604000"));
    // Until then nothing changes: both sessions live, and the video plays on.
    w.advance(3_900);
    assert_eq!((w.sim.loads().len(), &w.c.state().phase), (1, &Phase::Playing));
    assert!(!w.c.state().switching);
    assert_eq!(w.sim.source(), first);
    assert!(!w.fake.calls().contains(&"delete s1".to_string()));
    w.advance(200);
    assert_ne!(w.sim.source(), first);
    let calls = w.fake.calls();
    assert!(calls.ends_with(&["progress stopped 604000".into(), "delete s1".into()]), "{calls:?}");
    // No ring, no black, and the clock goes on.
    let s = w.c.state();
    assert_eq!((&s.phase, s.switching, s.method.as_deref()), (&Phase::Playing, false, Some("Transcoding")));
    assert!(s.first_frame_ms.is_some());
    assert_eq!(w.sim.loads().len(), 1);
    w.advance(10_100);
    assert_eq!(w.sim.loads().len(), 1);
    assert!(w.c.clock().position_ms > 613_000);
    assert!(w.fake.calls().last().is_some_and(|c| c.starts_with("progress playing")), "{:?}", w.fake.calls());
}

#[test]
fn a_seek_before_it_goes_on_plays_the_new_stream_from_there() {
    let mut w = swapping();
    w.advance(1_000);
    w.c.seek_to(1_200_000);
    w.settle();
    let load = &w.sim.loads()[1];
    assert_eq!((load.kind, load.start_ms), (MediaKind::Hls, 1_200_000));
    assert!(w.fake.calls().contains(&"delete s1".to_string()));
    w.advance(20_000);
    assert_eq!(w.sim.loads().len(), 2);
    assert_eq!(w.c.state().phase, Phase::Playing);
}

#[test]
fn a_stream_the_engine_never_goes_on_to_is_loaded_and_another_change_lets_it_go() {
    let mut w = swapping();
    w.advance(1_000);
    w.c.pause();
    w.advance(10_500);
    assert_eq!(w.sim.loads().len(), 1);
    w.advance(600);
    let load = &w.sim.loads()[1];
    assert_eq!((load.start_ms, load.autoplay), (601_000, false));
    assert!(w.fake.calls().contains(&"delete s1".to_string()));

    let mut w = swapping();
    w.c.select_quality("2m");
    w.settle();
    assert!(w.fake.calls().contains(&"delete s4000".to_string()), "{:?}", w.fake.calls());
    assert!(!w.fake.calls().contains(&"delete s1".to_string()));
    w.advance(4_500);
    assert!(w.fake.calls().contains(&"delete s1".to_string()));
}

#[test]
fn moves_after_20_s_at_most_when_the_stream_isnt_ready_by_then() {
    let mut w = shown();
    w.fake.hold_segments();
    w.c.select_quality("4m");
    w.advance(19_000);
    assert_eq!(w.sim.loads().len(), 1);
    assert!(!w.fake.calls().contains(&"delete s1".to_string()));
    w.advance(1_100);
    assert_eq!(w.sim.loads().len(), 2);
    assert!(w.fake.calls().contains(&"delete s1".to_string()));
}

#[test]
fn ends_the_one_playing_first_when_no_transcode_is_free_for_two_at_once() {
    let mut w = shown();
    w.fake.set_busy(true);
    w.c.select_quality("4m");
    w.settle();
    let kept: Vec<bool> = w.fake.requests()[1..].iter().map(|r| r.keep_previous).collect();
    assert_eq!(kept, [true, false]);
    assert_eq!(w.fake.calls(), ["start transcode", "progress stopped 600000", "delete s1", "start transcode"]);
    let load = &w.sim.loads()[1];
    assert_eq!((load.kind, load.start_ms), (MediaKind::Hls, 600_000));
    assert!(!w.c.state().switching);
    assert!(!matches!(w.c.state().phase, Phase::Error { .. }));
}

#[test]
fn lets_a_session_it_was_making_ready_go_when_another_change_comes_first() {
    let mut w = shown();
    w.fake.hold_segments();
    w.c.select_quality("4m");
    w.until(|w| w.fake.calls().iter().any(|c| c.starts_with("HEAD")));
    w.c.select_quality("2m");
    w.until(|w| w.fake.calls().iter().filter(|c| c.starts_with("HEAD")).count() == 2);
    assert!(w.fake.calls().contains(&"delete s4000".to_string()));
    assert!(!w.fake.calls().contains(&"delete s1".to_string()));
    let r = &w.fake.requests()[2];
    assert_eq!((r.keep_previous, r.max_bitrate), (true, Some(2000)));
    w.fake.release_segment();
    w.until(|w| w.sim.loads().len() == 2);
    w.settle();
    assert!(w.fake.calls().contains(&"delete s1".to_string()));
}

#[test]
fn starts_again_at_once_to_recover_from_an_error_ending_the_one_that_failed_first() {
    let mut w = shown();
    w.sim.fail(3, "decoder");
    w.advance(10);
    let asked: Vec<(PlaybackMode, bool)> = w.fake.requests().iter().map(|r| (r.mode, r.keep_previous)).collect();
    assert_eq!(asked, [(PlaybackMode::Auto, false), (PlaybackMode::Transcode, false)]);
    assert_eq!(w.fake.calls()[..3], ["progress stopped 600000", "delete s1", "start transcode"]);
    assert!(w.fake.calls().iter().all(|c| !c.starts_with("HEAD")));
    assert!(!w.c.state().switching);
}

#[test]
fn starts_at_once_when_nothing_plays_yet() {
    let mut w = World::new(Fake::new(item(file()), answer), |_| ());
    w.start();
    // Its picture hasn't shown: nothing to keep playing beside the next.
    w.c.select_quality("4m");
    w.settle();
    let kept: Vec<bool> = w.fake.requests().iter().map(|r| r.keep_previous).collect();
    assert_eq!(kept, [false, false]);
}

// ---- warming a stream (prepare.test.ts)

#[test]
fn warming_asks_for_a_single_size_streams_segment_directly_and_is_done_when_anything_fails() {
    let fake = Fake::new(item(file()), answer);
    fake.fail_heads();
    warm_stream(fake.as_ref(), "http://nas:7539/api/media/k/index.m3u8", 7_000);
    assert_eq!(fake.calls(), ["GET k/index.m3u8", "HEAD k/1.ts"]);
}

// ---- speed

#[test]
fn speed_isnt_offered_where_the_player_cant_keep_the_sound() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |env| env.speeds = Vec::new());
    w.start();
    assert!(w.c.state().speeds.is_empty());
    w.c.set_speed(2.0);
    assert_eq!(w.c.state().speed, 1.0);
}

#[test]
fn plays_at_the_speed_picked_only_those_offered_and_keeps_it_for_the_titles_next_session() {
    let mut w =
        World::new(Fake::new(item(file()), |req| info(|i| i.session_id = format!("s-{}", req.mode.as_str()))), |_| ());
    w.start();
    assert_eq!(w.c.state().speeds, SPEEDS);
    w.c.set_speed(1.5);
    w.c.set_speed(3.0);
    let rates = |w: &World| w.sim.commands().into_iter().filter(|c| c.starts_with("rate")).collect::<Vec<_>>();
    assert_eq!((w.c.state().speed, rates(&w)), (1.5, vec!["rate 1.5".to_string()]));
    // Another session of the same title plays at it too.
    w.c.select_quality("8m");
    w.settle();
    assert_eq!(w.sim.loads().len(), 2);
    assert_eq!(rates(&w), ["rate 1.5", "rate 1.5"]);
}

#[test]
fn sound_that_plays_at_normal_speed_alone_says_so() {
    let mut w = playing();
    w.sim.set_can_rate(false);
    w.c.set_speed(1.5);
    w.settle();
    assert_eq!(w.c.state().speed, 1.0);
    assert_eq!(w.notices, ["This sound plays at normal speed only."]);
    // So does a track switched to while the title plays faster.
    w.sim.set_can_rate(true);
    w.c.set_speed(1.5);
    w.sim.set_can_rate(false);
    let said = w.c.state().notice_id;
    w.c.select_audio(2);
    w.settle();
    assert_eq!((w.c.state().speed, w.c.state().notice_id), (1.0, said + 1));
    // And one the engine knows only once it is open: said once, at the speed told back to it.
    w.sim.set_can_rate(true);
    w.c.set_speed(1.5);
    w.sim.keeps_speed();
    w.sim.keeps_speed();
    w.advance(100);
    assert_eq!((w.c.state().speed, w.c.state().notice_id), (1.0, said + 2));
    assert_eq!(w.sim.commands().last().map(String::as_str), Some("rate 1"));
}

/// An episode whose first sound, TrueHD, a receiver decodes, and after it the same in AC-3, on an
/// Xbox's engine: it goes to the receiver as it is at normal speed alone. The server converts it
/// where the TrueHD isn't among what the TV plays.
fn passed_through(more: impl Fn(&PlaybackRequest, &mut PlaybackInfo) + Send + Sync + 'static) -> World {
    let mut film = file();
    film.streams[1] = stream(1, "audio", "truehd", Some("eng"), true, |s| s.channels = Some(8));
    film.streams[2] = stream(2, "audio", "ac3", Some("eng"), false, |s| s.channels = Some(6));
    let mut detail = item(film);
    detail.summary.kind = ItemKind::Episode;
    let fake = Fake::new(detail, move |req| {
        info(|i| {
            i.audio_index = req.audio_index.or(Some(1));
            if i.audio_index == Some(1) && !req.caps.plays_audio("truehd") {
                i.session_id = "converted".into();
                i.method = PlaybackMethod::Remux;
                i.hls = true;
                i.audio_converted = true;
                i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
            }
            more(req, i);
        })
    });
    let mut w = World::new(fake, |env| {
        let caps = ClientCaps {
            audio_codecs: ["aac", "ac3", "truehd"].map(String::from).to_vec(),
            audio_decode: ["aac", "ac3"].map(String::from).to_vec(),
            audio_passthrough: vec!["truehd".into()],
            ..lg()
        };
        env.caps = Arc::new(move || Some(CapsReport { caps: caps.clone(), ..CapsReport::default() }));
    });
    w.sim.set_passes(&["truehd", "dts"]);
    w.sim.set_keeps_picture(true);
    w.sim.set_can_swap(true);
    w.start();
    w.open();
    w.fake.clear_calls();
    w
}

/// The rates the engine was told, in order.
fn rates(w: &World) -> Vec<String> {
    w.sim.commands().into_iter().filter(|c| c.starts_with("rate")).collect()
}

#[test]
fn another_speed_has_the_server_convert_sound_a_receiver_decodes_and_normal_passes_it_again() {
    let mut w = passed_through(|_, _| ());
    w.c.select_subtitle(Some(4));
    w.advance(60_000);
    let at = w.sim.position() as i64;
    w.fake.hold_segments();
    w.c.set_speed(1.5);
    w.until(|w| w.fake.requests().len() == 2 && w.fake.calls().iter().any(|c| c.starts_with("HEAD")));
    // The one playing plays on meanwhile, at its own speed; the speed picked shows.
    assert_eq!((w.c.state().speed, w.sim.loads().len(), w.sim.playing()), (1.5, 1, true));
    let asked = w.fake.requests()[1].clone();
    assert!(!asked.caps.plays_audio("truehd") && asked.caps.plays_audio("ac3"), "{:?}", asked.caps.audio_codecs);
    assert!(asked.caps.audio_passthrough.is_empty());
    // The same sound at the same place, not the AC-3 beside it, though nobody picked it.
    assert_eq!((asked.audio_index, asked.start_ms, asked.keep_previous), (Some(1), Some(at), true));
    // A third speed meanwhile takes no other session.
    w.c.set_speed(2.0);
    w.settle();
    assert_eq!(w.fake.requests().len(), 2);
    w.fake.release_segment();
    w.until(|w| w.sim.loads().len() == 2);
    w.open();
    let load = w.sim.loads()[1].clone();
    assert_eq!((load.kind, load.start_ms as i64, load.audio), (MediaKind::Hls, at, None));
    assert_eq!((w.c.state().speed, rates(&w).last().map(String::as_str)), (2.0, Some("rate 2")));
    assert_eq!(selected(&w.c.state().audio), [Some(1)]);
    assert_eq!(selected(&w.c.state().subtitles), [Some(4)]);
    assert!(w.fake.calls().contains(&"delete s1".to_string()));
    let on = w.sim.position();
    w.advance(1_000);
    assert_eq!(w.sim.position(), on + 2_000, "it doesn't play at the speed picked");

    // Another speed the converted sound plays at as it is.
    w.c.set_speed(1.25);
    w.settle();
    assert_eq!((w.fake.requests().len(), w.c.state().speed), (2, 1.25));
    // Back at Normal, the receiver gets the TrueHD again, from where it got to.
    let at = w.sim.position() as i64;
    w.c.set_speed(1.0);
    w.settle();
    w.open();
    let asked = w.fake.requests()[2].clone();
    assert!(asked.caps.plays_audio("truehd"));
    assert_eq!((asked.audio_index, asked.start_ms, asked.keep_previous), (None, Some(at), true));
    let load = w.sim.loads()[2].clone();
    assert_eq!((load.kind, load.audio.map(|a| a.codec)), (MediaKind::File, Some("truehd".into())));
    assert_eq!((w.c.state().speed, w.sim.loads().len()), (1.0, 3));
    assert_eq!(selected(&w.c.state().subtitles), [Some(4)]);
    assert!(w.notices.is_empty(), "{:?}", w.notices);
}

#[test]
fn a_speed_for_sound_the_tv_decodes_itself_takes_no_other_session() {
    let mut w = passed_through(|_, _| ());
    w.c.select_audio(2);
    w.settle();
    w.c.set_speed(1.5);
    w.c.set_speed(1.0);
    w.settle();
    assert_eq!((w.fake.requests().len(), rates(&w)), (1, vec!["rate 1.5".to_string(), "rate 1".to_string()]));
    // At another speed, the TrueHD picked comes converted at once.
    w.c.set_speed(1.5);
    w.c.select_audio(1);
    w.settle();
    let asked = w.fake.requests()[1].clone();
    assert_eq!((asked.audio_index, asked.caps.plays_audio("truehd")), (Some(1), false));
    w.advance(10_000);
    assert!(w.sim.source().is_some_and(|url| url.ends_with("master.m3u8")), "{:?}", w.sim.source());
    assert_eq!((w.c.state().speed, w.sim.playing()), (1.5, true));
    assert!(w.notices.is_empty(), "{:?}", w.notices);
}

#[test]
fn normal_again_before_the_converted_sound_is_there_lets_that_go() {
    let mut w = passed_through(|_, _| ());
    w.fake.hold_segments();
    w.c.set_speed(1.5);
    w.until(|w| w.fake.calls().iter().any(|c| c.starts_with("HEAD")));
    w.c.set_speed(1.0);
    w.settle();
    w.fake.release_segment();
    w.advance(1_000);
    assert_eq!((w.fake.requests().len(), w.sim.loads().len()), (2, 1), "what played wasn't left alone");
    assert!(w.fake.calls().contains(&"delete converted".to_string()), "{:?}", w.fake.calls());
    assert!(!w.fake.calls().contains(&"delete s1".to_string()));
    assert_eq!((w.c.state().speed, w.sim.playing()), (1.0, true));
}

#[test]
fn a_server_that_cant_convert_the_sound_leaves_it_playing_at_normal_speed_and_says_so() {
    // Away, and with every transcode taken: ending the file as it is would free none.
    for away in [true, false] {
        let mut w = passed_through(|_, _| ());
        if away {
            w.fake.set_down(true)
        } else {
            w.fake.set_busy(true)
        }
        w.c.set_speed(1.5);
        w.settle();
        assert_eq!((w.c.state().speed, w.sim.loads().len(), w.sim.playing()), (1.0, 1, true));
        assert_eq!(w.notices, ["This sound plays at normal speed only."]);
        assert!(!w.c.state().reconnecting && w.c.state().phase == Phase::Playing);
        assert!(w.fake.calls().iter().all(|c| !c.starts_with("delete")), "{:?}", w.fake.calls());
        // Another time it can.
        w.fake.set_down(false);
        w.fake.set_busy(false);
        w.c.set_speed(1.5);
        w.settle();
        w.open();
        assert_eq!((w.c.state().speed, w.sim.loads().len()), (1.5, 2));
    }
}

#[test]
fn sound_the_server_sends_as_it_is_all_the_same_plays_at_normal_speed_and_says_so() {
    let mut w = passed_through(|_, i| *i = info(|i| i.audio_index = Some(1)));
    w.c.set_speed(1.5);
    w.settle();
    w.open();
    assert_eq!((w.fake.requests().len(), w.c.state().speed), (2, 1.0));
    assert_eq!(w.notices, ["This sound plays at normal speed only."]);
}

#[test]
fn a_quality_picked_at_another_speed_asks_for_sound_the_tv_decodes() {
    let mut w = passed_through(|req, i| {
        if req.max_bitrate.is_some() {
            i.method = PlaybackMethod::Transcode;
            i.hls = true;
            i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
        }
    });
    w.fake.hold_segments();
    // Asked for at Normal, and again as the speed is picked before it plays.
    w.c.select_quality("4m");
    w.until(|w| w.fake.requests().len() == 2);
    w.c.set_speed(1.5);
    w.until(|w| w.fake.requests().len() == 3);
    w.fake.release_segment();
    w.fake.release_segment();
    w.until(|w| w.sim.loads().len() == 2);
    w.open();
    let asked: Vec<_> = w.fake.requests().iter().map(|r| (r.max_bitrate, r.caps.plays_audio("truehd"))).collect();
    assert_eq!(asked, [(None, true), (Some(4000), true), (Some(4000), false)]);
    assert_eq!(w.c.state().speed, 1.5);
    assert!(w.notices.is_empty(), "{:?}", w.notices);
}

#[test]
fn the_next_title_starts_at_normal_speed_with_its_sound_passed_through() {
    let mut w = passed_through(|_, _| ());
    w.c.set_speed(1.5);
    w.settle();
    w.open();
    w.fake.set_next(Some(ItemSummary { id: 71, kind: ItemKind::Episode, ..ItemSummary::default() }));
    w.c.play_next();
    w.settle();
    let asked = w.fake.requests().last().unwrap().clone();
    assert_eq!((asked.item_id, asked.caps.plays_audio("truehd"), w.c.state().speed), (71, true, 1.0));
}

// ---- the subtitles' look, and the sound moved against the picture

#[test]
fn only_text_subtitles_have_a_look_to_choose() {
    let mut w = playing();
    assert!(!w.c.state().subtitle_styled, "off");
    w.c.select_subtitle(Some(4));
    assert!(w.c.state().subtitle_styled, "text");
    w.c.select_subtitle(Some(3));
    assert!(!w.c.state().subtitle_styled, "pictures");
    w.c.select_subtitle(None);
    assert!(!w.c.state().subtitle_styled, "off again");
}

#[test]
fn a_player_that_cant_move_the_sound_offers_no_delay() {
    let mut w = playing();
    assert_eq!(w.c.state().audio_delay_ms, None);
    w.c.set_audio_delay(250);
    assert_eq!((w.c.state().audio_delay_ms, w.sim.delay()), (None, None));
}

#[test]
fn the_sounds_delay_stays_for_the_title_through_its_new_sessions() {
    let mut w = World::new(Fake::new(item(file()), answer), |_| ());
    w.sim.set_can_delay(true);
    w.start();
    w.open();
    assert_eq!(w.c.state().audio_delay_ms, Some(0));
    w.c.set_audio_delay(275);
    assert_eq!((w.c.state().audio_delay_ms, w.sim.delay()), (Some(300), Some(300)));
    w.c.set_audio_delay(-90_000);
    assert_eq!(w.sim.delay(), Some(-5_000));
    // Another quality is another session: the engine is told again once it has it.
    w.c.select_quality("4m");
    w.advance(500);
    let commands = w.sim.commands();
    let loaded = commands.iter().rposition(|c| c.starts_with("load Hls")).expect("loaded");
    assert!(commands[loaded..].contains(&"delay -5000".to_string()), "{commands:?}");
    assert_eq!(w.c.state().audio_delay_ms, Some(-5_000));
}

#[test]
fn frames_dropped_while_the_picture_waits_for_a_later_sound_arent_counted() {
    let mut f = file();
    f.streams.truncate(2);
    let mut w = World::new(Fake::new(item(f), |_| info(|_| ())), |_| ());
    w.sim.set_can_delay(true);
    w.start();
    w.open();
    w.frames = Some((0, 0));
    w.drop_frames(4, 0);
    w.c.set_audio_delay(5_000);
    // 8 s: the delay's 5 and 3 more.
    w.drop_frames(8, 400);
    w.drop_frames(6, 0);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto]);
}

// ---- picture subtitles

#[test]
fn picture_subtitles_are_asked_for_from_where_the_player_is_and_at_once_from_a_seek() {
    let mut w = World::new(Fake::new(item(file()), |_| info(|_| ())), |_| ());
    w.start();
    w.play(2, 1.0);
    let at = w.c.live_position_ms();
    w.c.select_subtitle(Some(3));
    w.settle();
    let asks = w.fake.subtitle_asks();
    assert_eq!(asks.len(), 1, "{asks:?}");
    assert!(at > 0 && asks[0].ends_with(&format!("/subtitles/3.mks?at={at}")), "{at} {asks:?}");
    // A seek asks at once from where it went, not 3 s after the last answer.
    w.c.seek_to(90_000);
    w.settle();
    let asks = w.fake.subtitle_asks();
    assert_eq!(asks.len(), 2, "{asks:?}");
    assert!(asks[1].ends_with("/subtitles/3.mks?at=90000"), "{asks:?}");
    // Then 3 s after that ask, from where the player is then.
    w.advance(2_900);
    assert_eq!(w.fake.subtitle_asks().len(), 2);
    w.advance(200);
    let asks = w.fake.subtitle_asks();
    assert_eq!(asks.len(), 3, "{asks:?}");
    assert!(asks[2].contains("/subtitles/3.mks?at="), "{asks:?}");
}

// ---- subtitles found on the server

#[test]
fn subtitles_found_are_searched_in_two_letter_codes_and_one_added_is_listed_and_shows() {
    let fake = Fake::new(item(file()), |_| {
        info(|i| {
            i.method = PlaybackMethod::Remux;
            i.hls = true;
            i.url = "/api/media/pley_mk_KEY/master.m3u8".into();
        })
    });
    fake.on_add(|result| SubtitleTrack {
        index: 2000,
        codec: "subrip".into(),
        language: Some("fre".into()),
        external: true,
        text_based: true,
        url: Some(format!("/api/files/7/subtitles/2000.vtt?r={result}")),
        added: true,
        ..SubtitleTrack::default()
    });
    let mut w = World::new(fake, |_| ());
    w.start();
    w.c.find_subtitles(Some("fre"));
    w.settle();
    assert_eq!(w.fake.searched(), [(70, Some(7), vec!["fr".to_string()])]);
    assert_eq!(w.c.state().search, SubtitleSearch::Found(Vec::new()));

    let found = SubtitleResult {
        id: "opensubtitles:9".into(),
        provider: "opensubtitles".into(),
        language: Some("fr".into()),
        name: "Film".into(),
        format: Some("srt".into()),
        downloads: 3,
        matched: Some("hash".into()),
        ..SubtitleResult::default()
    };
    w.c.add_found_subtitle(&found);
    w.settle();
    let last = w.c.state().subtitles.last().cloned().unwrap();
    assert_eq!((last.index, last.selected, last.added), (Some(2000), true, true));
    assert!(w.c.state().notice.as_deref().unwrap().starts_with("Subtitles added: French"));
    // Text: drawn by the TV from the same session, chosen for the title as any track picked.
    assert_eq!(w.fake.requests().len(), 1);
    assert_eq!(w.fake.saved().last(), Some(&(AudioChoice::Keep, Some(2000))));
}

// ---- the app's own player

/// A film in profile 7 with its full enhancement layer: TrueHD first, then the same in AC-3.
fn fel_film() -> pley_core::model::MediaFile {
    let mut film = dv_file(7, "mkv");
    film.streams[0].dv_el = Some("fel".into());
    film.streams[1] = stream(1, "audio", "truehd", Some("eng"), true, |s| s.channels = Some(8));
    film.streams[2] = stream(2, "audio", "ac3", Some("eng"), false, |s| s.channels = Some(6));
    film
}

const BOTH: OwnPlayer = OwnPlayer { fel: true, truehd: true };
const SOUND: OwnPlayer = OwnPlayer { fel: false, truehd: true };

/// `film` on a TV whose app plays `own` itself. The server sends it as it is where the capabilities
/// say it plays, and a stream otherwise.
fn owned(film: pley_core::model::MediaFile, own: OwnPlayer) -> World {
    let mut w = to_own(film, own);
    w.start();
    w
}

fn to_own(film: pley_core::model::MediaFile, own: OwnPlayer) -> World {
    to_own_with(film, own, lg())
}

fn to_own_with(film: pley_core::model::MediaFile, own: OwnPlayer, caps: ClientCaps) -> World {
    to_own_reported(film, caps, Arc::new(Mutex::new(own)))
}

/// The TV reports what `own` has as it is asked.
fn to_own_reported(film: pley_core::model::MediaFile, caps: ClientCaps, own: Arc<Mutex<OwnPlayer>>) -> World {
    let truehd_first = film.streams[1].codec == "truehd";
    let mut detail = item(film);
    detail.summary.kind = ItemKind::Episode;
    let fake = Fake::new(detail, move |req| {
        info(|i| {
            let seven = req.caps.dolby_vision_profiles.iter().any(|p| p.profile == 7);
            i.audio_index =
                req.audio_index.or(Some(if req.caps.plays_audio("truehd") || !truehd_first { 1 } else { 2 }));
            if !seven || req.mode != PlaybackMode::Auto {
                i.session_id = "stream".into();
                i.method = PlaybackMethod::Remux;
                i.hls = true;
                i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
                i.audio_converted = truehd_first && i.audio_index == Some(1);
            }
        })
    });
    World::new(fake, |env| {
        env.caps = Arc::new(move || {
            Some(CapsReport { caps: caps.clone(), own_player: *own.lock().unwrap(), ..CapsReport::default() })
        });
    })
}

/// Whether each session was asked for with what the app's own player adds.
fn asked_for_own(w: &World) -> Vec<bool> {
    w.fake.requests().iter().map(|r| r.caps.dolby_vision_profiles.iter().any(|p| p.profile == 7)).collect()
}

#[test]
fn what_the_apps_own_player_adds_is_told_for_a_matroska_file_that_has_it() {
    let truehd = |c: &ClientCaps| c.audio_passthrough.iter().any(|a| a == "truehd") && c.plays_audio("truehd");
    let seven = |c: &ClientCaps| c.dolby_vision_profiles.iter().any(|p| p.profile == 7);
    let film = fel_film();
    let both = own_player_caps(&lg(), &film, None, BOTH).unwrap();
    assert!(truehd(&both) && seven(&both) && both.dolby_vision_hdr10plus);
    // Its AC-3 picked: the picture alone.
    let picture = own_player_caps(&lg(), &film, Some(&film.streams[2]), BOTH).unwrap();
    assert!(!truehd(&picture) && seven(&picture));
    // A minimal enhancement layer adds nothing to 8.1: with its TrueHD, the file comes for the sound.
    let mut mel = film.clone();
    mel.streams[0].dv_el = Some("mel".into());
    assert_eq!(own_player_caps(&lg(), &mel, Some(&mel.streams[2]), BOTH), None);
    assert!(own_player_caps(&lg(), &mel, None, BOTH).is_some_and(|c| truehd(&c) && seven(&c)));
    // Without the sound, or in another container, or on a screen without Dolby Vision, nothing.
    let fel = OwnPlayer { fel: true, truehd: false };
    assert!(own_player_caps(&lg(), &film, None, fel).is_some_and(|c| !truehd(&c) && seven(&c)));
    assert_eq!(own_player_caps(&lg(), &mel, None, fel), None);
    assert_eq!(own_player_caps(&lg(), &film, None, OwnPlayer::default()), None);
    let mut mp4 = film.clone();
    mp4.container = Some("mp4".into());
    assert_eq!(own_player_caps(&lg(), &mp4, None, BOTH), None);
    let hdr10 = ClientCaps { hdr_types: vec![DynamicRange::Hdr10], ..lg() };
    assert_eq!(own_player_caps(&hdr10, &film, None, fel), None);
    assert!(own_player_caps(&hdr10, &film, None, BOTH).is_some_and(|c| truehd(&c) && !seven(&c)));
    // An HDR10 film with a TrueHD track comes for it alone.
    assert!(own_player_caps(&lg(), &file(), None, BOTH).is_some_and(|c| truehd(&c) && !seven(&c)));
}

#[test]
fn a_film_with_fel_and_truehd_plays_as_it_is_in_the_apps_own_player() {
    let mut w = owned(fel_film(), BOTH);
    w.open();
    assert_eq!((asked_for_own(&w), w.fake.modes()), (vec![true], vec![PlaybackMode::Auto]));
    let load = w.sim.loads()[0].clone();
    assert_eq!(load.own_player, Some(BOTH));
    assert_eq!((load.kind, load.audio.map(|a| a.codec)), (MediaKind::File, Some("truehd".into())));
    // Without it, the same film comes as 8.1, for the TV's player.
    let mut w = owned(fel_film(), OwnPlayer::default());
    w.open();
    assert_eq!(asked_for_own(&w), [false, false][..w.fake.requests().len()]);
    let load = w.sim.loads()[0].clone();
    assert_eq!((load.kind, load.own_player), (MediaKind::Hls, None));
}

#[test]
fn a_stream_sent_where_the_apps_own_player_was_to_play_is_asked_for_again_for_the_tvs() {
    // The server keeps to a limit on the bitrate.
    let fake = Fake::new(item(fel_film()), |_| {
        info(|i| {
            i.method = PlaybackMethod::Transcode;
            i.hls = true;
            i.url = "/api/media/pley_mk_KEY2/master.m3u8".into();
        })
    });
    let mut w = World::new(fake, |env| {
        env.caps = Arc::new(|| Some(CapsReport { caps: lg(), own_player: BOTH, ..CapsReport::default() }));
    });
    w.start();
    w.open();
    assert_eq!(asked_for_own(&w), [true, false]);
    assert!(!w.fake.requests()[1].caps.plays_audio("truehd"));
    assert_eq!(w.sim.loads().iter().map(|l| l.own_player).collect::<Vec<_>>(), [None]);
    // Its next session isn't asked for so again.
    w.c.select_audio(2);
    w.settle();
    assert_eq!(asked_for_own(&w).last(), Some(&false));
}

#[test]
fn what_fails_in_the_apps_own_player_goes_on_in_the_tvs_from_where_it_was() {
    for (code, message) in [(3, "video decoder"), (4, "format"), (0, "pipeline")] {
        let mut w = owned(fel_film(), BOTH);
        w.open();
        w.advance(20_000);
        let at = w.c.live_position_ms();
        w.sim.fail(code, message);
        w.advance(100);
        w.open();
        // The same film as the TV's player takes it: not converted, and nothing said against it.
        assert_eq!((asked_for_own(&w), w.fake.modes()), (vec![true, false], vec![PlaybackMode::Auto; 2]), "{message}");
        assert_eq!(w.fake.requests()[1].start_ms, Some(at));
        let load = w.sim.loads()[1].clone();
        assert_eq!((load.kind, load.own_player), (MediaKind::Hls, None));
        assert!(w.notices.is_empty(), "{:?}", w.notices);
    }
}

#[test]
fn truehd_that_cant_be_sent_on_leaves_the_film_its_full_picture() {
    let picture = OwnPlayer { fel: true, truehd: false };
    // Settings may have the TV's player pass TrueHD on as well.
    let mut passes = lg();
    passes.audio_codecs.push("truehd".into());
    passes.audio_passthrough.push("truehd".into());
    for (picked, caps) in [(false, lg()), (true, lg()), (false, passes.clone()), (true, passes)] {
        let mut w = to_own_with(fel_film(), BOTH, caps);
        w.start();
        w.open();
        if picked {
            w.c.select_audio(2);
            w.settle();
            w.open();
            w.c.select_audio(1);
            w.settle();
            w.open();
        }
        assert_eq!(w.sim.loads().last().unwrap().own_player, Some(BOTH));
        w.advance(20_000);
        let at = w.c.live_position_ms();
        w.sim.fail(3, "audio output: the sound goes elsewhere than to the receiver");
        w.advance(100);
        w.open();
        let last = w.fake.requests().last().unwrap().clone();
        assert_eq!((last.start_ms, last.audio_index), (Some(at), picked.then_some(2)), "{picked}");
        assert!(!last.caps.plays_audio("truehd"));
        let load = w.sim.loads().last().unwrap().clone();
        assert_eq!((load.kind, load.own_player), (MediaKind::File, Some(picture)));
        assert_eq!(load.audio.map(|a| a.codec), Some("ac3".into()));
        assert!(w.notices.is_empty(), "{:?}", w.notices);
        // What else fails there takes it to the TV's player, its other sound included.
        w.sim.fail(3, "audio output: nothing more is taken");
        w.advance(100);
        w.open();
        assert_eq!(asked_for_own(&w).last(), Some(&false));
        assert_eq!(w.sim.loads().last().unwrap().own_player, None);
    }
}

#[test]
fn a_film_that_comes_for_its_truehd_alone_goes_to_the_tvs_player_without_it() {
    let mut film = fel_film();
    film.streams[0].dv_el = Some("mel".into());
    let mut w = owned(film, BOTH);
    w.open();
    assert_eq!(w.sim.loads()[0].own_player, Some(SOUND));
    w.sim.fail(3, "audio output: the TV doesn't pass the sound on as it is");
    w.advance(100);
    w.open();
    assert_eq!((asked_for_own(&w), w.sim.loads()[1].own_player), (vec![true, false], None));
}

/// `film` playing as in [`owned`], and what the TV reports of the app's own player from then on.
fn owned_while(film: pley_core::model::MediaFile, own: OwnPlayer) -> (World, Arc<Mutex<OwnPlayer>>) {
    let reported = Arc::new(Mutex::new(own));
    let mut w = to_own_reported(film, lg(), reported.clone());
    w.start();
    w.open();
    (w, reported)
}

/// The next episode, and what the app's own player is to play of it.
fn next_episode(w: &mut World) -> Option<OwnPlayer> {
    let loads = w.sim.loads().len();
    w.fake.set_next(Some(ItemSummary { id: 71, kind: ItemKind::Episode, ..ItemSummary::default() }));
    w.c.play_next();
    w.settle();
    w.open();
    let next = w.sim.loads().split_off(loads);
    assert_eq!(next.len(), 1);
    next[0].own_player
}

const PICTURE: OwnPlayer = OwnPlayer { fel: true, truehd: false };

#[test]
fn the_next_episode_goes_by_where_the_sound_goes_by_then() {
    let (mut w, reported) = owned_while(fel_film(), PICTURE);
    assert_eq!(w.sim.loads()[0].own_player, Some(PICTURE));
    *reported.lock().unwrap() = BOTH;
    assert_eq!(next_episode(&mut w), Some(BOTH));
    *reported.lock().unwrap() = PICTURE;
    assert_eq!(next_episode(&mut w), Some(PICTURE));
}

#[test]
fn truehd_that_failed_is_tried_again_once_the_tv_reports_something_else() {
    let failed = "audio output: the TV doesn't pass the sound on as it is";
    // The TV says that it goes out, and it doesn't: no episode begins with that again.
    let (mut w, reported) = owned_while(fel_film(), BOTH);
    w.sim.fail(3, failed);
    w.advance(100);
    w.open();
    for _ in 0..2 {
        assert_eq!(next_episode(&mut w), Some(PICTURE));
    }
    *reported.lock().unwrap() = PICTURE;
    assert_eq!(next_episode(&mut w), Some(PICTURE));
    *reported.lock().unwrap() = BOTH;
    assert_eq!(next_episode(&mut w), Some(BOTH));
    // It fails as the sound is set to go elsewhere: set back, it goes out again.
    *reported.lock().unwrap() = PICTURE;
    w.sim.fail(3, failed);
    w.advance(100);
    w.open();
    *reported.lock().unwrap() = BOTH;
    assert_eq!(next_episode(&mut w), Some(BOTH));
    // A film that came for its sound alone: the next goes to the TV's player at once.
    let mut film = fel_film();
    film.streams[0].dv_el = Some("mel".into());
    let (mut w, _) = owned_while(film, BOTH);
    assert_eq!(w.sim.loads()[0].own_player, Some(SOUND));
    w.sim.fail(3, failed);
    w.advance(100);
    w.open();
    assert_eq!(next_episode(&mut w), None);
}

#[test]
fn another_speed_or_track_leaves_the_apps_own_player_and_normal_goes_back_to_it() {
    let mut w = owned(fel_film(), BOTH);
    w.sim.set_passes(&["truehd"]);
    w.open();
    w.c.set_speed(1.5);
    w.settle();
    w.open();
    assert_eq!(asked_for_own(&w), [true, false]);
    assert_eq!((w.c.state().speed, w.sim.loads()[1].own_player), (1.5, None));
    w.c.set_speed(1.0);
    w.settle();
    w.open();
    assert_eq!(asked_for_own(&w), [true, false, true]);
    assert_eq!(w.sim.loads()[2].own_player, Some(BOTH));
    // Its AC-3: the same picture, in a session of its own.
    w.c.select_audio(2);
    w.settle();
    w.open();
    assert_eq!(asked_for_own(&w), [true, false, true, true]);
    let last = w.fake.requests()[3].clone();
    assert_eq!((last.audio_index, last.caps.plays_audio("truehd")), (Some(2), false));
    let load = w.sim.loads()[3].clone();
    assert_eq!(
        (load.own_player, load.audio.map(|a| a.codec)),
        (Some(OwnPlayer { fel: true, truehd: false }), Some("ac3".into()))
    );
}

#[test]
fn a_film_the_apps_own_player_never_opens_goes_to_the_tvs() {
    let mut w = to_own(fel_film(), BOTH);
    // Not a word from it.
    w.sim.set_load_ms(60_000);
    w.start();
    w.sim.set_load_ms(300);
    let at = w.fake.requests()[0].start_ms;
    w.advance(13_000);
    w.open();
    assert_eq!((asked_for_own(&w), w.fake.modes()), (vec![true, false], vec![PlaybackMode::Auto; 2]));
    assert_eq!((w.fake.requests()[1].start_ms, w.sim.loads()[1].own_player), (at, None));
}

#[test]
fn a_file_the_apps_own_player_cant_read_goes_to_the_tvs_before_it_is_given_up() {
    let mut w = owned(fel_film(), BOTH);
    w.open();
    for _ in 0..10 {
        if asked_for_own(&w).last() == Some(&false) {
            break;
        }
        w.sim.fail(2, "connection failed");
        w.advance(3_000);
        w.open();
    }
    assert_eq!(asked_for_own(&w).last(), Some(&false));
    assert_eq!(w.c.state().phase, Phase::Playing);
}

/// A film in profile 8 with HDR10+: TrueHD first, then E-AC-3, which the server chooses.
fn hdr10plus_film(containers: &[&str]) -> World {
    let mut film = fel_film();
    (film.streams[0].dv_profile, film.streams[0].dv_el) = (Some(8), None);
    film.streams[2].codec = "eac3".into();
    let fake = Fake::new(item(film), |req| info(|i| i.audio_index = req.audio_index.or(Some(2))));
    let dv: Vec<String> = containers.iter().map(|c| c.to_string()).collect();
    let mut w = World::new(fake, |env| {
        let report = CapsReport { caps: lg(), own_player: BOTH, dv_containers: dv, ..CapsReport::default() };
        env.caps = Arc::new(move || Some(report.clone()));
    });
    w.start();
    w.open();
    w
}

/// Whether each session was asked for with TrueHD.
fn asked_for_truehd(w: &World) -> Vec<bool> {
    w.fake.requests().iter().map(|r| r.caps.plays_audio("truehd")).collect()
}

#[test]
fn a_file_with_a_track_the_apps_own_player_adds_nothing_to_is_asked_for_as_the_tvs_takes_it() {
    let mut w = hdr10plus_film(&["mkv", "mp4"]);
    // The TV's player shows no HDR10+ in Dolby Vision: the server is to know.
    assert_eq!(asked_for_truehd(&w), [true, false]);
    assert_eq!(w.sim.loads().iter().map(|l| l.own_player).collect::<Vec<_>>(), [None]);
    // Its TrueHD picked is for the app's player all the same.
    w.c.select_audio(1);
    w.settle();
    w.open();
    assert_eq!(asked_for_truehd(&w), [true, false, true]);
    assert_eq!(w.sim.loads()[1].own_player, Some(SOUND));
}

#[test]
fn the_apps_own_player_takes_dolby_vision_from_a_container_the_tvs_doesnt() {
    // webOS 23 and 24: the TV's player is asked for a remux.
    let mut w = hdr10plus_film(&["mp4", "ts"]);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Remux]);
    w.c.select_audio(1);
    w.settle();
    w.open();
    assert_eq!((w.fake.modes()[2], w.sim.loads()[1].own_player), (PlaybackMode::Auto, Some(SOUND)));
    w.sim.fail(3, "video decoder");
    w.advance(100);
    w.open();
    assert_eq!((w.fake.modes()[3], w.sim.loads()[2].own_player), (PlaybackMode::Remux, None));
}

#[test]
fn normal_goes_back_to_the_apps_own_player_after_another_session_at_another_speed() {
    let mut w = owned(fel_film(), BOTH);
    w.sim.set_passes(&["truehd"]);
    w.open();
    w.c.set_speed(1.5);
    w.settle();
    w.open();
    // A track the TV plays at any speed: nothing is converted for it.
    w.c.select_audio(2);
    w.settle();
    w.open();
    w.c.set_speed(1.0);
    w.settle();
    w.open();
    assert_eq!(asked_for_own(&w).last(), Some(&true));
    let last = w.sim.loads().last().and_then(|l| l.own_player);
    assert_eq!(last, Some(OwnPlayer { fel: true, truehd: false }));
}

//! The music player (packages/tv/src/player/music.ts, Android's
//! `MusicPlayback`) on `SimEngine` and the pretend server.

mod common;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use common::*;
use pley_base::Waker;
use pley_core::CapsReport;
use pley_core::media::MediaKind;
use pley_core::model::{
    Chapter, Control, DeviceKind, ItemDetail, ItemKind, ItemSummary, PlaybackMethod, PlaybackMode, ServerEvent,
};
use pley_core::task::Tasks;
use pley_player::Reporter;
use pley_player::env::PlayerEnv;
use pley_player::music::{MusicError, MusicSession, Repeat, SavedMusic, Step, shuffled};
use pley_player::server::PlayerServer;
use pley_player::sim::{SIM_LOAD_MS, SimClock, SimEngine, SimHandle};

fn track(id: i64) -> ItemSummary {
    ItemSummary {
        id,
        kind: ItemKind::Track,
        title: format!("Track {id}"),
        duration_ms: Some(200_000),
        ..ItemSummary::default()
    }
}

/// A book's part of 200 s, whose file the pretend server says has chapters at 0, 60 and 120 s.
fn part(id: i64) -> ItemSummary {
    ItemSummary { kind: ItemKind::Part, title: format!("Part {id}"), ..track(id) }
}

fn chaptered() -> ItemDetail {
    let chapter = |start_ms, end_ms| Chapter { start_ms, end_ms, ..Chapter::default() };
    let mut f = file();
    f.chapters = vec![chapter(0, 60_000), chapter(60_000, 120_000), chapter(120_000, 200_000)];
    item(f)
}

/// A track plays as it is (`m<id>`), or converted when asked.
fn answer(req: &pley_core::model::PlaybackRequest) -> pley_core::model::PlaybackInfo {
    info(|i| {
        i.session_id = format!("m{}", req.item_id);
        i.duration_ms = 200_000;
        if req.mode == PlaybackMode::Transcode {
            i.method = PlaybackMethod::Transcode;
            i.hls = true;
            i.url = format!("/api/media/pley_mk_{}/index.m3u8", req.item_id);
        } else {
            i.url = format!("/api/media/pley_mk_{}/file.flac", req.item_id);
        }
    })
}

struct Music {
    fake: Arc<Fake>,
    clock: SimClock,
    sim: SimHandle,
    m: MusicSession,
    now: i64,
}

impl Music {
    fn new() -> Music {
        Music::with(item(file()))
    }

    /// `detail`: what the server says of any item.
    fn with(detail: ItemDetail) -> Music {
        let fake = Fake::new(detail, answer);
        let clock = SimClock::manual();
        let (engine, sim) = SimEngine::new(clock.clone());
        let server: Arc<dyn PlayerServer> = fake.clone();
        let caps = Arc::new(|| Some(CapsReport { caps: lg(), lines: Vec::new(), dv_containers: Vec::new() }));
        let env = PlayerEnv::new(server, Tasks::with_threads(2, Waker::noop()), Reporter::new(), caps, "webos-abc");
        let mut m = MusicSession::new(env, Box::new(engine));
        // The same order each run: always the last of what is left.
        m.set_random(|| 0.999);
        Music { fake, clock, sim, m, now: 0 }
    }

    fn settle(&mut self) {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            self.m.tick(self.now);
            if !self.m.busy() {
                break;
            }
            assert!(Instant::now() < until, "a server call never came back");
            thread::sleep(Duration::from_millis(1));
        }
        self.m.tick(self.now);
    }

    fn advance(&mut self, ms: i64) {
        let end = self.now + ms;
        while self.now < end {
            self.now = (self.now + 50).min(end);
            self.clock.set(self.now);
            self.settle();
        }
    }

    fn calls(&self) -> Vec<String> {
        self.fake.calls()
    }

    /// The tracks asked for so far, and whether each was asked for ahead.
    fn asked(&self) -> Vec<(i64, bool)> {
        self.fake.requests().iter().map(|r| (r.item_id, r.ahead)).collect()
    }

    /// The track fails in every session it gets, until it can't be played.
    fn fail_for_good(&mut self) {
        for i in 0..4 {
            self.sim.fail(3, "decode");
            self.settle();
            if i < 3 {
                self.advance(1_000 + SIM_LOAD_MS);
            }
        }
        assert_eq!(self.m.now_playing().and_then(|n| n.error), Some(MusicError::Unplayable));
    }

    /// The chapter playing, and whether Next has somewhere to go.
    fn chapter(&self) -> (Option<usize>, bool) {
        self.m.now_playing().map(|n| (n.chapter, n.has_next)).unwrap()
    }

    /// On an engine that goes on into a source given ahead, playing `ids` from the first, to
    /// `left_ms` before its end.
    fn gapless(ids: &[i64], left_ms: i64) -> Music {
        let mut w = Music::new();
        w.sim.set_can_queue(true);
        w.m.play(ids.iter().map(|&id| track(id)).collect(), 0, false);
        w.settle();
        w.advance(SIM_LOAD_MS);
        w.m.seek_to(200_000 - left_ms);
        w.settle();
        w
    }
}

#[test]
fn shuffling_keeps_the_started_track_first() {
    let list = [1, 2, 3, 4, 5];
    let mut n = 0.0;
    let order = shuffled(&list, 2, || {
        n += 0.3;
        n % 1.0
    });
    assert_eq!(order[0], 3);
    let mut sorted = order.clone();
    sorted.sort();
    assert_eq!(sorted, list);
}

#[test]
fn plays_a_queue_in_order_one_session_per_track_with_musics_own_client_id() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2), track(3)], 0, false);
    w.settle();
    let req = &w.fake.requests()[0];
    assert_eq!(
        (req.item_id, req.client_id.as_deref(), req.keyed_urls, req.mode),
        (1, Some("webos-abc-music"), true, PlaybackMode::Auto)
    );
    assert_eq!(w.sim.loads()[0].url, "http://nas:7539/api/media/pley_mk_1/file.flac");
    w.advance(SIM_LOAD_MS);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.index, now.count, now.playing, now.loading), (0, 3, true, false));
    // The track ends: its last place, its session's end, then the next track by itself.
    w.sim.end();
    w.settle();
    assert_eq!(w.calls()[1..3], ["progress stopped 200000", "delete m1"]);
    assert_eq!(w.fake.requests().last().map(|r| r.item_id), Some(2));
    assert_eq!(w.m.now_playing().map(|n| n.index), Some(1));
}

#[test]
fn after_the_queue_play_starts_its_last_track_again() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.sim.end();
    w.settle();
    assert!(w.m.now_playing().unwrap().ended);
    assert_eq!(w.m.position_ms(), 200_000);
    w.m.toggle();
    w.settle();
    assert_eq!(w.fake.requests().iter().map(|r| r.item_id).collect::<Vec<_>>(), [1, 1]);
}

#[test]
fn previous_restarts_a_track_past_3_s_else_plays_the_one_before() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 1, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 5_000);
    w.m.go_previous();
    w.settle();
    assert_eq!(w.sim.commands().last().map(String::as_str), Some("seek 0"));
    w.advance(1_000);
    w.m.go_previous();
    w.settle();
    assert_eq!(w.fake.requests().last().map(|r| r.item_id), Some(1));
}

#[test]
fn shuffle_on_puts_the_track_playing_first_and_off_goes_back_to_the_order_at_the_same_track() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2), track(3), track(4)], 2, false);
    w.settle();
    w.m.set_shuffle(true);
    assert_eq!(w.m.list()[0].id, 3);
    assert_eq!(w.m.now_playing().map(|n| (n.index, n.shuffle)), Some((0, true)));
    w.m.set_shuffle(false);
    assert_eq!(w.m.list().iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3, 4]);
    assert_eq!(w.m.now_playing().map(|n| n.index), Some(2));
}

#[test]
fn a_track_that_fails_plays_as_a_conversion_once_then_in_new_sessions_then_cant_be_played() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    for _ in 0..4 {
        w.sim.fail(3, "decode");
        w.settle();
        w.advance(1_000 + SIM_LOAD_MS);
    }
    let modes: Vec<PlaybackMode> = w.fake.requests().iter().map(|r| r.mode).collect();
    assert_eq!(modes, [PlaybackMode::Auto, PlaybackMode::Transcode, PlaybackMode::Transcode, PlaybackMode::Transcode]);
    assert_eq!(w.m.now_playing().and_then(|n| n.error), Some(MusicError::Unplayable));
    assert_eq!(MusicError::Unplayable.text(), "This track can't be played.");
}

/// A part the TV can't decode, playing converted from `at` on.
fn converted(at: i64) -> Music {
    let mut w = Music::new();
    w.m.play_from(vec![part(1), part(2)], 0, false, at);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.sim.fail(3, "decode");
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert!(w.m.now_playing().unwrap().playing);
    w
}

#[test]
fn a_conversion_plays_from_where_the_track_was() {
    let mut w = Music::new();
    w.m.play(vec![part(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 70_000);
    w.sim.fail(3, "decode");
    w.settle();
    // The playlist lists the whole file: the player is told where in it to start.
    let load = w.sim.loads().pop().unwrap();
    assert_eq!((load.kind, load.start_ms), (MediaKind::Hls, 70_000));
    w.advance(SIM_LOAD_MS + 10_000);
    let last = w.fake.reports().pop().unwrap();
    assert!(last.position_ms >= 70_000, "the place went back to {}", last.position_ms);
}

#[test]
fn seeking_in_a_conversion_stays_in_it() {
    let mut w = converted(30_000);
    assert!(w.m.seek_to(90_000), "it wasn't moved in place");
    w.settle();
    w.advance(2_000);
    assert_eq!(w.fake.modes(), [PlaybackMode::Auto, PlaybackMode::Transcode], "another session was asked for");
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.playing, now.error), (true, None));
    assert_eq!(w.m.position_ms(), 92_000);
    // A new session for the same track is a conversion too.
    w.m.yield_to_video();
    w.settle();
    w.m.toggle();
    w.settle();
    assert_eq!(w.fake.modes().last(), Some(&PlaybackMode::Transcode));
}

#[test]
fn failures_far_apart_never_add_up_to_a_part_that_cant_be_played() {
    let mut w = Music::new();
    w.m.play(vec![part(1), part(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    for i in 1..=6 {
        w.advance(20_000);
        w.sim.fail(2, "network");
        w.settle();
        w.advance(1_000 + SIM_LOAD_MS);
        let now = w.m.now_playing().unwrap();
        assert_eq!((now.index, now.playing, now.error), (0, true, None), "after failure {i}");
    }
    assert!(w.m.position_ms() >= 120_000);
}

#[test]
fn a_session_that_is_gone_again_and_again_ends_as_one_that_cant_be_played() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 5_000);
    w.fake.set_gone(true);
    for _ in 0..6 {
        w.sim.fail(404, "gone");
        w.settle();
        w.advance(1_000 + SIM_LOAD_MS);
    }
    assert_eq!(w.fake.requests().len(), 4);
    assert_eq!(w.m.now_playing().and_then(|n| n.error), Some(MusicError::Unplayable));
    // Each session played a second more.
    assert_eq!(w.m.position_ms(), 8_000);
}

#[test]
fn a_player_that_lost_its_place_doesnt_lose_the_tracks() {
    // Closed after a load that failed, it says 0.
    let lose = |w: &mut Music| {
        w.sim.set_position(0);
        w.sim.fail(4, "closed");
        w.sim.set_position(0);
    };
    for gone in [false, true] {
        let mut w = Music::new();
        w.m.play(vec![part(1)], 0, false);
        w.settle();
        w.advance(SIM_LOAD_MS + 50_000);
        w.m.pause();
        w.settle();
        w.m.resume();
        w.fake.set_gone(gone);
        lose(&mut w);
        w.settle();
        assert_eq!(w.fake.requests().last().unwrap().start_ms, Some(50_000), "gone: {gone}");
        assert!(w.fake.reports().is_sorted_by_key(|r| r.position_ms), "a report took the place back");
    }
    // Out of reach, Play goes on from there.
    let mut w = Music::new();
    w.m.play(vec![part(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 50_000);
    w.fake.set_down(true);
    lose(&mut w);
    w.settle();
    assert_eq!(w.m.now_playing().and_then(|n| n.error), Some(MusicError::Offline));
    assert_eq!(w.m.position_ms(), 50_000);
}

#[test]
fn a_seek_after_a_failure_moves_where_play_starts() {
    let mut w = Music::new();
    w.m.play(vec![part(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 50_000);
    w.fake.set_down(true);
    w.sim.fail(2, "network");
    w.settle();
    assert_eq!(w.m.now_playing().and_then(|n| n.error), Some(MusicError::Offline));
    let asked = w.fake.requests().len();
    w.m.seek_to(90_000);
    w.settle();
    assert_eq!((w.m.position_ms(), w.fake.requests().len()), (90_000, asked), "a seek alone asks for nothing");
    w.fake.set_down(false);
    w.m.resume();
    w.settle();
    assert_eq!(w.fake.requests().last().unwrap().start_ms, Some(90_000));
}

#[test]
fn a_paused_track_that_fails_comes_back_paused() {
    for gone in [false, true] {
        let mut w = Music::new();
        w.m.play(vec![part(1)], 0, false);
        w.settle();
        w.advance(SIM_LOAD_MS + 50_000);
        w.m.pause();
        w.settle();
        w.fake.set_gone(gone);
        w.sim.fail(4, "gone");
        w.settle();
        w.advance(1_000 + SIM_LOAD_MS + 2_000);
        let now = w.m.now_playing().unwrap();
        assert_eq!((now.playing, now.loading, now.error), (false, false, None), "gone: {gone}");
        assert_eq!(w.m.position_ms(), 50_000);
        w.m.resume();
        w.settle();
        assert!(w.m.now_playing().unwrap().playing);
    }
}

#[test]
fn a_track_paused_as_it_waits_for_the_network_isnt_starting() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    assert!(w.m.starting());
    w.settle();
    w.advance(SIM_LOAD_MS + 5_000);
    w.sim.wait(true);
    w.settle();
    w.m.pause();
    w.settle();
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.playing, now.loading), (false, true));
    // Play plays it, rather than change how it opens.
    assert!(!w.m.starting());
}

#[test]
fn turning_repeat_off_as_it_counts_down_stops_the_count() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 1, false);
    w.m.set_repeat(Repeat::All);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.fail_for_good();
    assert_eq!(w.m.now_playing().unwrap().next_in, Some(5));
    w.m.set_repeat(Repeat::Off);
    w.advance(6_000);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.index, now.next_in, now.error), (1, None, Some(MusicError::Unplayable)));
}

#[test]
fn playing_on_after_a_pause_is_said_at_once() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    let progress = |w: &Music| w.calls().into_iter().filter(|c| c.starts_with("progress")).collect::<Vec<_>>();
    w.advance(5_000);
    let before = progress(&w).len();
    w.m.toggle();
    w.settle();
    w.advance(3_000);
    w.m.toggle();
    w.settle();
    assert_eq!(progress(&w)[before..], ["progress paused 4700", "progress playing 4700"]);
}

#[test]
fn reports_every_10_s_while_playing_paused_on_pause_and_every_30_s_paused() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    w.advance(10_000);
    let progress = |w: &Music| w.calls().into_iter().filter(|c| c.starts_with("progress")).collect::<Vec<_>>();
    assert_eq!(progress(&w), ["progress playing 9700"]);
    w.m.toggle();
    w.settle();
    assert_eq!(progress(&w).last().map(String::as_str), Some("progress paused 9700"));
    w.advance(20_000);
    assert_eq!(progress(&w).len(), 2);
    w.advance(10_000);
    assert_eq!(progress(&w).len(), 3);
}

#[test]
fn yields_to_a_video_and_play_starts_a_new_session_where_it_was() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 4_000);
    w.m.yield_to_video();
    w.settle();
    assert_eq!(w.calls()[1..], ["progress stopped 4000", "delete m1"]);
    assert!(!w.m.now_playing().unwrap().playing);
    w.m.toggle();
    w.settle();
    let last = w.fake.requests().last().cloned().unwrap();
    assert_eq!((last.item_id, last.start_ms), (1, Some(4_000)));
}

#[test]
fn a_session_the_server_stops_stops_the_music() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    w.m.server_event(&ServerEvent::SessionStopped { session_id: "m1".into(), message: None, by_admin: true });
    assert_eq!(w.m.now_playing().and_then(|n| n.error), Some(MusicError::Stopped));
    w.m.stop();
    assert!(w.m.now_playing().is_none());
}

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

#[test]
fn music_says_it_obeys_the_whole_remote_and_does_as_its_buttons_reporting_at_once() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2), track(3)], 1, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 10_000);
    let req = w.fake.requests()[0].clone();
    assert_eq!(
        req.controls,
        [Control::Play, Control::Pause, Control::Seek, Control::Skip, Control::Next, Control::Previous]
    );
    assert_eq!(req.device_kind, Some(DeviceKind::Tv));
    assert_eq!(w.m.session_id(), Some("m2"));
    let progress = |w: &Music| w.calls().into_iter().filter(|c| c.starts_with("progress")).collect::<Vec<_>>();
    let before = progress(&w).len();

    // Someone else's session: nothing.
    w.m.server_event(&command("m9", Control::Pause, None, None));
    w.settle();
    assert!(w.m.now_playing().unwrap().playing);
    // A pause reports as any pause does, and a pause on a pause says so again.
    w.m.server_event(&command("m2", Control::Pause, None, None));
    w.settle();
    assert!(!w.m.now_playing().unwrap().playing);
    w.m.server_event(&command("m2", Control::Pause, None, None));
    w.settle();
    assert_eq!(progress(&w)[before..], ["progress paused 10000", "progress paused 10000"]);
    w.m.server_event(&command("m2", Control::Play, None, None));
    w.settle();
    assert!(w.m.now_playing().unwrap().playing);
    assert_eq!(progress(&w)[before + 2..], ["progress playing 10000"]);
    // A seek in place reports where it went at once; a skip counts from where it is.
    w.m.server_event(&command("m2", Control::Seek, Some(120_000), None));
    w.settle();
    assert_eq!(progress(&w)[before + 3..], ["progress playing 120000"]);
    w.m.server_event(&command("m2", Control::Skip, None, Some(-30_000)));
    w.settle();
    assert_eq!(w.m.position_ms(), 90_000);
    // Previous past 3 s starts the track again; within them, the one before.
    w.m.server_event(&command("m2", Control::Previous, None, None));
    w.settle();
    assert_eq!((w.m.now_playing().unwrap().index, w.m.position_ms()), (1, 0));
    w.m.server_event(&command("m2", Control::Previous, None, None));
    w.settle();
    assert_eq!(w.m.now_playing().unwrap().index, 0);
    assert_eq!(w.fake.requests().last().map(|r| r.item_id), Some(1));
    // Next plays the next, with a session of its own; the old one's commands do nothing.
    w.m.server_event(&command("m1", Control::Next, None, None));
    w.settle();
    assert_eq!(w.m.now_playing().unwrap().index, 1);
    w.m.server_event(&command("m1", Control::Next, None, None));
    w.settle();
    assert_eq!(w.m.now_playing().unwrap().index, 1);
}

#[test]
fn music_has_no_tracks_for_the_remote_to_pick() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 10_000);
    let req = w.fake.requests()[0].clone();
    assert!(!req.controls.contains(&Control::Audio) && !req.controls.contains(&Control::Subtitles));
    let reports = w.fake.reports();
    assert!(!reports.is_empty(), "no report in 10 s");
    assert!(reports.iter().all(|r| r.audio_index.is_none() && r.subtitle_index.is_none()), "{reports:?}");
    // A track picked anyway changes nothing, and says nothing.
    let before = w.calls().len();
    let pick = ServerEvent::PlayerCommand {
        session_id: "m1".into(),
        command: Control::Audio,
        position_ms: None,
        offset_ms: None,
        stream_index: Some(1),
        quality: None,
    };
    w.m.server_event(&pick);
    w.settle();
    assert_eq!(w.calls().len(), before);
    assert_eq!(w.m.now_playing().map(|n| (n.index, n.playing)), Some((0, true)));
}

/// A track opening counts as playing, as Android's `playWhenReady` does: the remote that sees its
/// session at once can pause it before it plays.
#[test]
fn a_remote_pause_while_the_track_opens_opens_it_paused() {
    let mut w = Music::new();
    w.m.play(vec![track(1)], 0, false);
    w.settle();
    assert_eq!(w.m.session_id(), Some("m1"));
    assert!(w.m.now_playing().is_some_and(|n| n.loading && !n.playing), "the track had already opened");
    let progress = |w: &Music| w.calls().into_iter().filter(|c| c.starts_with("progress")).collect::<Vec<_>>();
    // Play finds it playing, and says so again.
    w.m.server_event(&command("m1", Control::Play, None, None));
    w.settle();
    assert_eq!(progress(&w), ["progress playing 0"]);
    // Pause says so at once, and it opens paused.
    w.m.server_event(&command("m1", Control::Pause, None, None));
    w.settle();
    assert_eq!(progress(&w)[1..], ["progress paused 0"]);
    w.advance(SIM_LOAD_MS + 2_000);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.playing, now.loading), (false, false), "it played, or still says it loads");
    assert!(w.m.position_ms() < 1_000);
    // Play then plays it.
    w.m.server_event(&command("m1", Control::Play, None, None));
    w.settle();
    assert!(w.m.now_playing().unwrap().playing);
    assert_eq!(progress(&w).last().map(String::as_str), Some("progress playing 0"));
}

#[test]
fn music_obeys_nothing_once_it_gave_way_or_was_stopped() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 4_000);
    w.m.yield_to_video();
    w.settle();
    assert_eq!(w.m.session_id(), None);
    let before = w.calls().len();
    w.m.server_event(&command("m1", Control::Play, None, None));
    w.m.server_event(&command("m1", Control::Next, None, None));
    w.settle();
    assert_eq!(w.calls().len(), before);
    assert_eq!(w.m.now_playing().map(|n| (n.index, n.playing)), Some((0, false)));
}

#[test]
fn repeat_plays_the_queue_or_the_track_again_each_time_in_a_session_of_its_own() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 1, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert!(!w.m.now_playing().unwrap().has_next);
    w.m.set_repeat(Repeat::All);
    assert_eq!(w.m.now_playing().map(|n| (n.repeat, n.has_next)), Some((Repeat::All, true)));
    w.sim.end();
    w.settle();
    assert_eq!(w.m.now_playing().map(|n| (n.index, n.ended)), Some((0, false)));
    // Previous on the first goes to the last, from the button and the user's remote alike.
    w.advance(SIM_LOAD_MS);
    w.m.server_event(&command("m1", Control::Previous, None, None));
    w.settle();
    assert_eq!(w.m.now_playing().map(|n| n.index), Some(1));
    w.m.set_repeat(Repeat::One);
    w.advance(SIM_LOAD_MS);
    w.sim.end();
    w.settle();
    assert_eq!(w.m.now_playing().map(|n| n.index), Some(1));
    assert_eq!(w.asked().iter().map(|a| a.0).collect::<Vec<_>>(), [2, 1, 2, 2]);
    // Other music goes on repeating as chosen; music stopped forgets it.
    w.m.play(vec![track(3)], 0, false);
    assert_eq!(w.m.now_playing().map(|n| n.repeat), Some(Repeat::One));
    w.m.stop();
    w.m.play(vec![track(3)], 0, false);
    assert_eq!(w.m.now_playing().map(|n| n.repeat), Some(Repeat::Off));
}

#[test]
fn the_next_track_is_asked_for_ahead_and_plays_without_another_load() {
    let mut w = Music::gapless(&[1, 2, 3], 35_000);
    assert_eq!(w.asked(), [(1, false)]);
    assert_eq!(w.m.next_wake().map(|t| t - w.now), Some(5_000), "30 s before the end");
    w.advance(5_000);
    assert_eq!(w.asked(), [(1, false), (2, true)]);
    let asked = w.fake.requests()[1].clone();
    assert!(asked.keep_previous, "it would end the track playing");
    assert_eq!(w.sim.commands().last().unwrap(), "queue http://nas:7539/api/media/pley_mk_2/file.flac");
    let before = w.calls().len();
    w.advance(30_000);
    // The next one reports first, so the server lists one or the other all along; then the end of the one before.
    let ends: Vec<String> = w.calls()[before..].iter().filter(|c| !c.contains("playing 1")).cloned().collect();
    assert_eq!(ends, ["progress playing 0", "progress stopped 200000", "delete m1"]);
    let last = w.fake.reports().iter().rev().take(2).map(|r| r.session_id.clone().unwrap()).collect::<Vec<_>>();
    assert_eq!(last, ["m1", "m2"]);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.index, now.track.id, now.playing, now.loading), (1, 2, true, false));
    assert_eq!((w.m.session_id(), w.m.position_ms(), w.sim.loads().len()), (Some("m2"), 0, 1));
    // It goes on so: its reports are its own, and the one after it is asked for in its turn.
    w.advance(10_000);
    assert_eq!(w.calls().last().unwrap(), "progress playing 10000");
    w.advance(160_000);
    assert_eq!(w.asked().last(), Some(&(3, true)));
    w.advance(30_000 + 200_000);
    assert!(w.m.now_playing().unwrap().ended);
    assert_eq!(w.asked().len(), 3, "nothing comes after the last");
}

#[test]
fn an_engine_that_takes_nothing_ahead_is_never_given_it() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.m.seek_to(180_000);
    w.advance(15_000);
    assert_eq!(w.asked(), [(1, false)]);
    w.advance(5_000);
    assert_eq!(w.asked(), [(1, false), (2, false)]);
    w.advance(SIM_LOAD_MS);
    assert_eq!((w.sim.loads().len(), w.m.now_playing().unwrap().playing), (2, true));
}

#[test]
fn what_was_asked_ahead_goes_once_another_track_comes_next() {
    let mut w = Music::gapless(&[1, 2, 3], 20_000);
    assert_eq!(w.asked(), [(1, false), (2, true)]);
    // The track repeats: it is what comes next.
    w.m.set_repeat(Repeat::One);
    w.settle();
    assert_eq!(w.asked().last(), Some(&(1, true)));
    assert!(w.calls().contains(&"delete m2".to_string()));
    w.m.set_repeat(Repeat::Off);
    w.settle();
    assert_eq!(w.asked().last(), Some(&(2, true)));
    // Shuffled, the last of the rest comes first here.
    w.m.set_shuffle(true);
    w.settle();
    assert_eq!(w.m.list().iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3], "the same next track stays");
    assert_eq!(w.asked().len(), 4);
    // Back near the start, it would wait longer than the server keeps it.
    w.m.seek_to(100_000);
    w.settle();
    assert_eq!(w.sim.commands().last().unwrap(), "queue none");
    assert_eq!(w.calls().last().unwrap(), "delete m2");
    // Next takes it back, and asks as it always did: a session that ends the last.
    w.m.seek_to(180_000);
    w.settle();
    assert_eq!(w.asked().last(), Some(&(2, true)));
    w.m.go_next();
    w.settle();
    assert_eq!(w.asked().last(), Some(&(2, false)));
    assert_eq!(w.m.now_playing().unwrap().index, 1);
}

#[test]
fn what_was_asked_ahead_goes_with_the_music_paused_a_while_or_giving_way() {
    let mut w = Music::gapless(&[1, 2], 20_000);
    w.m.pause();
    w.advance(20_000);
    assert!(!w.calls().contains(&"delete m2".to_string()), "a short pause keeps it");
    w.advance(20_000);
    assert!(w.calls().contains(&"delete m2".to_string()));
    assert_eq!(w.asked().len(), 2);
    w.m.resume();
    w.settle();
    assert_eq!(w.asked().last(), Some(&(2, true)), "playing again, it is asked for again");
    w.m.yield_to_video();
    w.settle();
    assert_eq!(w.calls().iter().filter(|c| *c == "delete m2").count(), 2);
}

#[test]
fn a_track_the_server_wont_give_ahead_comes_as_the_one_before_ends() {
    let mut w = Music::new();
    w.fake.set_busy(true);
    w.sim.set_can_queue(true);
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.m.seek_to(180_000);
    w.advance(20_000);
    assert_eq!(w.asked(), [(1, false), (2, true), (2, false)], "asked ahead once, then at the end");
    w.advance(SIM_LOAD_MS);
    assert!(w.m.now_playing().is_some_and(|n| n.playing && n.index == 1));
}

#[test]
fn a_track_asked_ahead_out_of_reach_is_asked_for_again() {
    let mut w = Music::gapless(&[1, 2], 31_000);
    w.fake.set_down(true);
    w.advance(1_000);
    assert!(w.m.now_playing().unwrap().playing, "the track playing plays on");
    w.fake.set_down(false);
    w.advance(9_000);
    assert_eq!(w.asked().len(), 1);
    w.advance(1_000);
    assert_eq!(w.asked().last(), Some(&(2, true)));
}

#[test]
fn next_pressed_as_the_engine_goes_on_ends_the_track_that_ended_at_its_end() {
    let mut w = Music::gapless(&[1, 2, 3], 10_000);
    // The engine went on; nothing has asked it for news yet.
    w.now += 10_500;
    w.clock.set(w.now);
    w.m.go_next();
    w.settle();
    let calls = w.calls();
    let end = calls.iter().position(|c| c == "delete m1").expect("the first track's session ended");
    assert_eq!(calls[end - 1], "progress stopped 200000");
    assert_eq!(w.m.now_playing().unwrap().track.id, 3);
}

#[test]
fn a_track_that_cant_be_played_says_so_for_5_s_then_the_next_plays() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.fail_for_good();
    assert_eq!(w.m.now_playing().unwrap().next_in, Some(5));
    assert_eq!(w.m.next_wake().map(|t| t - w.now), Some(1_000));
    w.advance(1_000);
    assert_eq!(w.m.now_playing().unwrap().next_in, Some(4));
    w.advance(3_950);
    assert_eq!(w.m.now_playing().map(|n| (n.index, n.next_in)), Some((0, Some(1))));
    w.advance(50 + SIM_LOAD_MS);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.index, now.playing, now.error, now.next_in), (1, true, None, None));
}

#[test]
fn pause_stops_the_count_and_play_tries_the_track_again() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.fail_for_good();
    w.m.toggle();
    assert_eq!(w.m.now_playing().unwrap().next_in, None);
    w.advance(10_000);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.index, now.error), (0, Some(MusicError::Unplayable)));
    w.m.toggle();
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert!(w.m.now_playing().is_some_and(|n| n.playing && n.index == 0));
    // Paused already as it fails, nothing plays by itself.
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    w.m.pause();
    w.settle();
    w.fake.set_restarting(true);
    w.m.seek_to(1_000);
    w.sim.fail(4, "gone");
    w.settle();
    w.advance(10_000);
    assert_eq!(w.m.now_playing().unwrap().next_in, None);
}

#[test]
fn a_queue_none_of_which_plays_stops_rather_than_go_round() {
    let mut w = Music::new();
    w.fake.set_restarting(true);
    w.m.set_repeat(Repeat::All);
    w.m.play(vec![track(1), track(2), track(3)], 0, false);
    w.settle();
    w.advance(60_000);
    assert_eq!(w.asked().iter().map(|a| a.0).collect::<Vec<_>>(), [1, 2, 3]);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.index, now.error, now.next_in), (2, Some(MusicError::Unplayable), None));
    // Chosen by hand, it goes on from there.
    w.m.go_next();
    w.settle();
    assert_eq!(w.m.now_playing().map(|n| (n.index, n.next_in)), Some((0, Some(5))));
}

#[test]
fn a_track_on_its_way_is_at_its_start_and_doesnt_come_once_the_music_gave_way() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 60_000);
    w.m.go_next();
    assert_eq!(w.m.position_ms(), 0, "the engine still plays the track before");
    w.m.yield_to_video();
    w.settle();
    w.advance(5_000);
    assert_eq!(w.sim.loads().len(), 1);
    assert_eq!(w.calls().last().unwrap(), "delete m2");
    w.m.toggle();
    w.settle();
    let last = w.fake.requests().last().cloned().unwrap();
    assert_eq!((last.item_id, last.start_ms), (2, None));
}

#[test]
fn a_queue_brought_back_waits_where_it_was_and_asks_for_nothing_until_play() {
    let mut w = Music::new();
    let saved = SavedMusic {
        tracks: vec![track(3), track(1), track(2)],
        index: 1,
        position_ms: 65_000,
        repeat: Repeat::All,
        given: Some(vec![2, 0, 1]),
    };
    w.m.cue(saved);
    w.settle();
    assert_eq!((w.m.position_ms(), w.m.duration_ms(), w.fake.requests().len()), (65_000, 200_000, 0));
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.track.id, now.index, now.playing, now.loading), (1, 1, false, false));
    assert_eq!((now.shuffle, now.repeat), (true, Repeat::All));
    assert_eq!(w.m.next_wake(), None, "it wakes the app for nothing");
    // Seeks move where it waits; the video that starts now changes nothing.
    w.m.seek_to(80_000);
    w.m.yield_to_video();
    w.settle();
    assert_eq!((w.m.position_ms(), w.m.given_way(), w.calls().len()), (80_000, true, 0));
    w.m.toggle();
    assert_eq!(w.m.position_ms(), 80_000, "its place shows as it opens");
    w.settle();
    assert_eq!(w.fake.requests()[0].start_ms, Some(80_000));
    assert_eq!(w.sim.loads()[0].start_ms, 80_000);
    // Shuffle off goes back to the order given.
    w.m.set_shuffle(false);
    assert_eq!(w.m.list().iter().map(|t| t.id).collect::<Vec<_>>(), [1, 2, 3]);
}

#[test]
fn a_books_parts_play_once_in_their_order_whatever_is_asked() {
    let mut w = Music::new();
    w.m.play(vec![track(8), track(9)], 0, false);
    w.m.set_repeat(Repeat::All);
    w.m.play(vec![part(1), part(2)], 0, true);
    w.settle();
    w.m.set_shuffle(true);
    w.m.set_repeat(Repeat::One);
    let now = w.m.now_playing().unwrap();
    assert_eq!((now.shuffle, now.repeat, now.index), (false, Repeat::Off, 0));
    w.advance(SIM_LOAD_MS);
    w.sim.end();
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert_eq!(w.m.now_playing().map(|n| n.track.id), Some(2));
    w.sim.end();
    w.settle();
    // The last part's end is told as such: the server then has the book finished.
    assert!(w.m.now_playing().unwrap().ended);
    let calls = w.calls();
    assert_eq!(calls[calls.len() - 2..], ["progress stopped 200000", "delete m2"]);
}

#[test]
fn a_book_goes_by_its_chapters_then_by_its_parts() {
    let mut w = Music::with(chaptered());
    w.m.play_from(vec![part(1), part(2)], 1, false, 70_000);
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert_eq!((w.m.chapters().len(), w.chapter()), (3, (Some(1), true)));
    // The next chapter's start; from the last chapter of the last part, nowhere.
    assert_eq!(w.m.go_next(), Step::Within(120_000));
    w.settle();
    assert_eq!((w.m.position_ms(), w.chapter()), (120_000, (Some(2), false)));
    assert_eq!(w.m.go_next(), Step::None);
    // Past 3 s the chapter again, else the one before.
    w.advance(5_000);
    assert_eq!(w.m.go_previous(), Step::Within(120_000));
    assert_eq!(w.m.go_previous(), Step::Within(60_000));
    assert_eq!(w.m.go_previous(), Step::Within(0));
    assert_eq!(w.fake.requests().len(), 1, "a chapter took a session of its own");
    // From the first chapter's start, the part before; from its last chapter, the part after.
    assert_eq!(w.m.go_previous(), Step::Track);
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert_eq!(w.m.now_playing().map(|n| n.track.id), Some(1));
    w.m.seek_to(150_000);
    assert_eq!((w.chapter(), w.m.go_next()), ((Some(2), true), Step::Track));
}

#[test]
fn the_next_chapter_is_said_as_it_starts_at_the_speed_the_book_plays() {
    let mut w = Music::with(chaptered());
    w.m.set_book_speed(2.0);
    w.m.play_from(vec![part(1)], 0, false, 52_000);
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert_eq!(w.chapter().0, Some(0));
    let left = (60_000 - w.m.position_ms()) / 2;
    assert_eq!(w.m.next_wake().map(|t| t - w.now), Some(left));
    w.advance(left);
    assert_eq!(w.chapter().0, Some(1));
}

#[test]
fn books_play_at_their_speed_and_music_as_recorded() {
    let mut w = Music::new();
    let rates = |w: &Music| -> Vec<String> { w.sim.commands().into_iter().filter(|c| c.starts_with("rate")).collect() };
    assert!(w.m.set_book_speed(1.8));
    w.m.play(vec![track(9)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert_eq!((w.m.speed(), rates(&w)), (1.0, Vec::new()));
    w.m.play(vec![part(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS);
    assert!(w.m.set_book_speed(0.8));
    assert!(!w.m.set_book_speed(3.0), "not one of the speeds offered");
    w.m.play(vec![track(9)], 0, false);
    w.settle();
    assert_eq!(rates(&w), ["rate 1.8", "rate 0.8", "rate 1"]);
    // An engine that can't play faster plays the book as recorded, and says so.
    w.sim.set_can_rate(false);
    w.m.play(vec![part(1)], 0, false);
    w.settle();
    assert_eq!(w.m.book_speed(), 1.0);
    assert!(!w.m.set_book_speed(1.5));
}

#[test]
fn the_remotes_next_goes_to_the_next_chapter_and_says_where() {
    let mut w = Music::with(chaptered());
    w.m.play(vec![part(1)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 1_000);
    w.m.server_event(&command("m1", Control::Next, None, None));
    w.settle();
    assert_eq!(w.m.position_ms(), 60_000);
    assert_eq!(w.calls().last().unwrap(), "progress playing 60000");
}

/// Next, while the server is out of reach: the page says the next track can't be had, so the one
/// before it must not go on being heard under that.
#[test]
fn the_track_before_is_silent_once_the_next_one_failed() {
    let mut w = Music::new();
    w.m.play(vec![track(1), track(2)], 0, false);
    w.settle();
    w.advance(SIM_LOAD_MS + 1_000);
    assert!(w.sim.playing());
    w.fake.set_down(true);
    w.m.go_next();
    w.settle();
    let n = w.m.now_playing().unwrap();
    assert_eq!((n.track.id, n.playing, n.error), (2, false, Some(MusicError::Offline)));
    // Pause is all a person can do about it, and the button shows Play.
    w.m.pause();
    w.advance(1_000);
    assert!(!w.sim.playing(), "track 1 goes on being heard under track 2's error");
}

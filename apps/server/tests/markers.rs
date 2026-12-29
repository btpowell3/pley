//! Intro and credits detection end to end (docs/API.md, "Intro and credits
//! detection"): pley's background worker against a transcoder stand-in whose
//! fingerprints are noise, except for a theme tune the episodes share (at
//! different times) and the same last minute of end credits.

use crate::common;

use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::IntoResponse;
use axum::routing::{get, post};
use pley_transcoder_api::{
    API_VERSION, Capabilities, Chapter, Fingerprint, FingerprintRequest, FrameStats, Frames, FramesRequest, MediaInfo,
    MediaStream, ProbeRequest, StreamKind, TranscoderInfo, TranscoderStatus,
};
use serde_json::{Value, json};

use common::TestApp;

/// Chromaprint's step: 1365 samples at 11025 Hz.
const ITEM_SECONDS: f64 = 1365.0 / 11025.0;
const DURATION_MS: i64 = 8 * 60_000;
/// A longer cut of an episode, told by its size in bytes: its credits begin a
/// minute and a half later.
const LONGER_CUT: usize = 4096;
const LONGER_MS: i64 = DURATION_MS + 90_000;
/// About 30 s of theme tune.
const THEME_ITEMS: usize = 242;
/// About the last minute: end credits.
const CREDITS_ITEMS: usize = 485;

fn item_ms() -> f64 {
    ITEM_SECONDS * 1000.0
}

/// Deterministic pseudo-random values (splitmix64).
fn noise(seed: u64) -> u32 {
    let mut z = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    (z ^ (z >> 31)) as u32
}

/// The length of a file.
fn duration_ms(path: &str) -> i64 {
    let longer = std::fs::metadata(path).is_ok_and(|file| file.len() == LONGER_CUT as u64);
    if longer { LONGER_MS } else { DURATION_MS }
}

/// Where each episode's theme starts, in fingerprint items.
fn theme_at(path: &str) -> usize {
    [("S01E01", 242), ("S01E02", 300), ("S01E03", 0), ("S02E01", 400)]
        .into_iter()
        .find(|(episode, _)| path.contains(episode))
        .map_or(usize::MAX / 2, |(_, at)| at)
}

/// Files named "Dub" have a theme of their own, those named "NoCredits" share
/// no credits.
fn fingerprint(req: &FingerprintRequest) -> Fingerprint {
    let first = (req.start_ms as f64 / item_ms()).round() as usize;
    let count = (req.duration_ms as f64 / item_ms()) as usize;
    let total = (duration_ms(&req.path) as f64 / item_ms()) as usize;
    let theme = theme_at(&req.path);
    // From the file's stem, not its path (which has the test's temporary folder)
    // or extension (so two versions of one episode share the same audio).
    let name = std::path::Path::new(&req.path).file_stem().unwrap().to_string_lossy();
    let own = name.bytes().fold(7u64, |h, b| h.wrapping_mul(31).wrapping_add(b as u64));
    let song = if req.path.contains("Dub") { 3_000_000 } else { 1_000_000 };
    let shared_credits = !req.path.contains("NoCredits");
    let data = (first..first + count)
        .map(|i| {
            if (theme..theme + THEME_ITEMS).contains(&i) {
                noise(song + (i - theme) as u64)
            } else if shared_credits && i + CREDITS_ITEMS >= total {
                noise(2_000_000 + (i + CREDITS_ITEMS - total) as u64)
            } else {
                noise(own.wrapping_mul(1_000_003).wrapping_add(i as u64))
            }
        })
        .collect();
    Fingerprint { start_ms: req.start_ms, item_seconds: ITEM_SECONDS, data }
}

/// Key frames 5 s apart: pictures, then text on black for the last minute.
fn frames(req: &FramesRequest) -> Frames {
    let picture = FrameStats { black: 10.0, ylow: 30.0, yhigh: 150.0, ymax: 235.0, sat: 20.0, ..Default::default() };
    let text = FrameStats { black: 97.0, ylow: 16.0, yhigh: 16.0, ymax: 235.0, ..Default::default() };
    let asked = req.start_ms..req.start_ms + req.duration_ms;
    let at = (0..DURATION_MS).step_by(5_000).filter(|ms| asked.contains(ms));
    let frame = |ms| FrameStats { ms, ..if ms < DURATION_MS - 60_000 { picture.clone() } else { text.clone() } };
    Frames { frames: at.map(frame).collect(), cues: None }
}

fn probe(path: &str) -> MediaInfo {
    let chapter = |start_ms, end_ms, title: &str| Chapter { start_ms, end_ms, title: Some(title.into()) };
    let chapters = if path.contains("S01E02") {
        vec![chapter(0, 37_000, "Cold Open"), chapter(37_000, 66_000, "Opening"), chapter(66_000, DURATION_MS, "Story")]
    } else if path.contains("Chaptered") {
        vec![
            chapter(0, 60_000, "Opening Credits"),
            chapter(60_000, DURATION_MS - 90_000, "Chapter 2"),
            chapter(DURATION_MS - 90_000, DURATION_MS, "End Credits"),
        ]
    } else {
        vec![]
    };
    MediaInfo {
        container: Some("mkv".into()),
        duration_ms: Some(duration_ms(path)),
        streams: vec![
            MediaStream { index: 0, kind: StreamKind::Video, codec: "h264".into(), ..Default::default() },
            MediaStream { index: 1, kind: StreamKind::Audio, codec: "aac".into(), default: true, ..Default::default() },
        ],
        chapters,
        ..Default::default()
    }
}

/// The stand-in: how many fingerprints it made, and how many transcodes it
/// says run (`/v1/status`).
async fn start_transcoder() -> (Arc<AtomicUsize>, Arc<AtomicU32>, String) {
    let fingerprints = Arc::new(AtomicUsize::new(0));
    let transcoding = Arc::new(AtomicU32::new(0));
    let running = transcoding.clone();
    let app = Router::new()
        .route(
            "/v1/info",
            get(|| async {
                Json(TranscoderInfo {
                    api_version: API_VERSION,
                    capabilities: Capabilities { ffmpeg_available: true, chromaprint: true, ..Default::default() },
                    ..Default::default()
                })
            }),
        )
        .route("/v1/probe", post(|Json(req): Json<ProbeRequest>| async move { Json(probe(&req.path)) }))
        .route(
            "/v1/fingerprint",
            post(|State(count): State<Arc<AtomicUsize>>, Json(req): Json<FingerprintRequest>| async move {
                count.fetch_add(1, Ordering::SeqCst);
                if req.path.contains("Silent") {
                    let error = json!({"code": "no_audio", "message": "no audio"});
                    return (StatusCode::UNPROCESSABLE_ENTITY, Json(error)).into_response();
                }
                Json(fingerprint(&req)).into_response()
            }),
        )
        .route(
            "/v1/frames",
            post(|Json(req): Json<FramesRequest>| async move {
                // Only of files named "Cards": the others' can't be read.
                match req.path.contains("Cards") {
                    true => Json(frames(&req)).into_response(),
                    false => StatusCode::NOT_FOUND.into_response(),
                }
            }),
        )
        .route("/v1/keyframes", post(|| async { axum::http::StatusCode::ACCEPTED }))
        .route(
            "/v1/status",
            get(move || {
                let running_processes = running.load(Ordering::SeqCst);
                async move { Json(TranscoderStatus { running_processes, ..Default::default() }) }
            }),
        )
        .with_state(fingerprints.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fingerprints, transcoding, format!("http://{addr}"))
}

async fn world() -> (TestApp, Arc<AtomicUsize>, String) {
    let (app, fingerprints, _, admin) = world_transcoding().await;
    (app, fingerprints, admin)
}

/// [`world`], and how many transcodes the stand-in says run.
async fn world_transcoding() -> (TestApp, Arc<AtomicUsize>, Arc<AtomicU32>, String) {
    let (fingerprints, transcoding, base) = start_transcoder().await;
    let app = TestApp::with_config(|c| c.transcoder_url = Some(base)).await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await);
    let admin = app.setup_admin().await;
    app.put("/api/settings", &admin, json!({"seek_previews": false})).await;
    app.state.markers.start();
    (app, fingerprints, transcoding, admin)
}

/// The markers of an item once the background worker stored `count` of them.
async fn markers(app: &TestApp, admin: &str, id: i64, count: usize) -> Vec<Value> {
    for _ in 0..1000 {
        // Scans queue an analysis of their own: read the markers once no
        // analysis is running, so they are the final ones.
        let busy = app.state.markers.status().is_some();
        let item = app.get(&format!("/api/items/{id}"), admin).await;
        let markers = item.body["markers"].as_array().cloned().unwrap_or_default();
        if !busy && markers.len() >= count {
            return markers;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("item {id} did not get {count} markers");
}

/// `(kind, start, end, source)` of a marker, with the times rounded to seconds.
fn summary(marker: &Value) -> (String, i64, i64, String) {
    let seconds = |v: &Value| (v.as_i64().unwrap() as f64 / 1000.0).round() as i64;
    (
        marker["kind"].as_str().unwrap().to_owned(),
        seconds(&marker["start_ms"]),
        seconds(&marker["end_ms"]),
        marker["source"].as_str().unwrap().to_owned(),
    )
}

fn seconds(items: usize) -> i64 {
    (items as f64 * ITEM_SECONDS).round() as i64
}

#[tokio::test]
async fn shared_themes_and_credits_become_markers() {
    let (app, fingerprints, admin) = world().await;
    for (s, e) in [(1, 1), (1, 2), (1, 3), (2, 1)] {
        app.media_file(&format!("tv/Show (2020)/Season {s:02}/Show - S{s:02}E{e:02}.mkv"), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["Show"];
    let seasons = app.children(show, &admin).await;
    let first = app.children(seasons["Season 1"], &admin).await;
    let second = app.children(seasons["Season 2"], &admin).await;
    assert_eq!(
        app.post(&format!("/api/items/{show}/analyze"), &admin, json!({})).await.status,
        axum::http::StatusCode::ACCEPTED
    );

    let end = DURATION_MS / 1000;
    let credits_start = end - seconds(CREDITS_ITEMS);
    // The theme is found where each episode plays it (the cut is padded a
    // little at both ends); credits that reach the end run to the end.
    let e1 = markers(&app, &admin, first["Episode 1"], 2).await;
    let intro = summary(&e1[0]);
    assert_eq!((intro.0.as_str(), intro.3.as_str()), ("intro", "fingerprint"));
    assert!((intro.1 - seconds(242)).abs() <= 1, "{intro:?}");
    assert!((intro.2 - seconds(242 + THEME_ITEMS)).abs() <= 2, "{intro:?}");
    let found = summary(&e1[1]);
    assert!((found.1 - credits_start).abs() <= 1 && found.2 == end && found.3 == "fingerprint", "{found:?}");

    // A theme opening the episode starts at 0:00.
    let e3 = markers(&app, &admin, first["Episode 3"], 2).await;
    assert_eq!(summary(&e3[0]).1, 0);
    // Chapters win over fingerprints.
    let e2 = markers(&app, &admin, first["Episode 2"], 2).await;
    assert_eq!(summary(&e2[0]), ("intro".to_owned(), 37, 66, "chapter".to_owned()));
    assert_eq!(summary(&e2[1]).0, "credits");
    // A season of one episode is compared with the rest of the show.
    let lone = markers(&app, &admin, second["Episode 1"], 2).await;
    assert!((summary(&lone[0]).1 - seconds(400)).abs() <= 1, "{:?}", summary(&lone[0]));
    assert_eq!((summary(&lone[1]).0, summary(&lone[1]).2), ("credits".to_owned(), end));

    // Fingerprints are cached: analyzing again asks the transcoder nothing.
    let asked = fingerprints.load(Ordering::SeqCst);
    assert!(asked > 0);
    sqlx::query("DELETE FROM markers").execute(&app.state.db.write).await.unwrap();
    app.post(&format!("/api/items/{}/analyze", first["Episode 1"]), &admin, json!({})).await;
    let again = markers(&app, &admin, first["Episode 1"], 2).await;
    assert_eq!(summary(&again[0]), intro);
    assert_eq!(fingerprints.load(Ordering::SeqCst), asked);
}

#[tokio::test]
async fn movies_use_their_chapters() {
    let (app, fingerprints, admin) = world().await;
    app.media_file("movies/Chaptered (2020).mkv", 1024);
    app.media_file("movies/Plain (2020).mkv", 1024);
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    let ids = app.ids(movies, &admin).await;
    for title in ["Chaptered", "Plain"] {
        let reply = app.post(&format!("/api/items/{}/analyze", ids[title]), &admin, json!({})).await;
        assert_eq!(reply.status, axum::http::StatusCode::ACCEPTED);
    }
    let found = markers(&app, &admin, ids["Chaptered"], 2).await;
    let end = DURATION_MS / 1000;
    assert_eq!(
        found.iter().map(summary).collect::<Vec<_>>(),
        [
            ("intro".to_owned(), 0, 60, "chapter".to_owned()),
            ("credits".to_owned(), end - 90, end, "chapter".to_owned())
        ]
    );
    let plain = app.get(&format!("/api/items/{}", ids["Plain"]), &admin).await;
    assert_eq!(plain.body["markers"], json!([]), "nothing to compare a movie with");
    assert_eq!(fingerprints.load(Ordering::SeqCst), 0, "movies are never fingerprinted");
}

#[tokio::test]
async fn a_mixed_library_gets_markers_for_both_types() {
    let (app, _, admin) = world().await;
    // Its season waits while the computer is busy, as CI's always is.
    let settings = json!({"library_work": "idle", "library_work_max_cpu": 100});
    assert!(app.put("/api/settings", &admin, settings).await.status.is_success());
    app.media_file("docs/Chaptered (2020).mkv", 1024);
    app.media_file("docs/Show/Season 01/Show S01E02.mkv", 1024);
    let body = json!({"name":"Docs","kind":"shows","paths":[app.media_path("docs")],"folder_kinds":["auto"]});
    let made = app.post("/api/libraries", &admin, body).await;
    app.wait_for_scans().await;
    // What the worker does after a scan, but not in its first 30 seconds.
    app.state.markers.enqueue_all().await;
    let ids = app.ids(made.body["id"].as_i64().unwrap(), &admin).await;
    let film = markers(&app, &admin, ids["Chaptered"], 2).await;
    assert_eq!(summary(&film[0]).3, "chapter");
    let season = *app.children(ids["Show"], &admin).await.values().next().unwrap();
    let episode = *app.children(season, &admin).await.values().next().unwrap();
    assert_eq!(summary(&markers(&app, &admin, episode, 1).await[0]).0, "intro");
}

/// The markers of an item, as soon as it has `count` of them.
async fn markers_soon(app: &TestApp, admin: &str, id: i64, count: usize) -> Vec<Value> {
    for _ in 0..500 {
        let item = app.get(&format!("/api/items/{id}"), admin).await;
        let markers = item.body["markers"].as_array().cloned().unwrap_or_default();
        if markers.len() >= count {
            return markers;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("item {id} did not get {count} markers");
}

#[tokio::test]
async fn the_season_playing_goes_first() {
    let (app, _, admin) = world().await;
    for (s, e) in [(1, 1), (1, 2), (1, 3), (2, 1)] {
        app.media_file(&format!("tv/Show (2020)/Season {s:02}/Show - S{s:02}E{e:02}.mkv"), 1024);
    }
    app.media_file("movies/Film (2020).mkv", 1024);
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    let show = app.ids(tv, &admin).await["Show"];
    let film = app.ids(movies, &admin).await["Film"];
    let seasons = app.children(show, &admin).await;
    let first = app.children(seasons["Season 1"], &admin).await;
    let second = app.children(seasons["Season 2"], &admin).await;
    let play = |item: i64, client: &str| json!({"item_id": item, "caps": {}, "mode": "direct", "client_id": client});

    // While something plays, background analysis waits.
    let reply = app.post("/api/playback", &admin, play(film, "tv")).await;
    assert_eq!(reply.status, axum::http::StatusCode::OK, "{:?}", reply.body);
    app.post(&format!("/api/items/{}/analyze", seasons["Season 2"]), &admin, json!({})).await;
    for _ in 0..500 {
        if app.state.markers.status().is_some_and(|s| s.item_id == seasons["Season 2"]) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(app.state.markers.status().is_some(), "season 2 waits to be fingerprinted");

    // An episode starts playing: its season goes first, playback or not.
    let reply = app.post("/api/playback", &admin, play(first["Episode 1"], "phone")).await;
    assert_eq!(reply.status, axum::http::StatusCode::OK, "{:?}", reply.body);
    let e1 = markers_soon(&app, &admin, first["Episode 1"], 2).await;
    assert_eq!(summary(&e1[0]).0, "intro");
    assert_eq!(summary(&e1[1]).0, "credits");
    markers_soon(&app, &admin, first["Episode 3"], 2).await;
    // The season it pushed aside waits for quiet again.
    let lone = app.get(&format!("/api/items/{}", second["Episode 1"]), &admin).await;
    assert_eq!(lone.body["markers"], json!([]));
}

#[tokio::test]
async fn nothing_is_fingerprinted_while_something_is_transcoded() {
    let (app, fingerprints, transcoding, admin) = world_transcoding().await;
    // A download being converted, say.
    transcoding.store(1, Ordering::SeqCst);
    for e in 1..=3 {
        app.media_file(&format!("tv/Show (2020)/Season 01/Show - S01E{e:02}.mkv"), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["Show"];
    let seasons = app.children(show, &admin).await;
    let first = app.children(seasons["Season 1"], &admin).await;

    // Not even the season being watched.
    let play = json!({"item_id": first["Episode 1"], "caps": {}, "mode": "direct", "client_id": "tv"});
    let reply = app.post("/api/playback", &admin, play).await;
    assert_eq!(reply.status, axum::http::StatusCode::OK, "{:?}", reply.body);
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(fingerprints.load(Ordering::SeqCst), 0, "it waits");

    // Once the transcode is done, it goes on.
    transcoding.store(0, Ordering::SeqCst);
    let e1 = markers_soon(&app, &admin, first["Episode 1"], 2).await;
    assert_eq!(summary(&e1[0]).0, "intro");
}

#[tokio::test]
async fn a_replaced_file_is_analyzed_again() {
    let (app, _, transcoding, admin) = world_transcoding().await;
    let file = |e: i64| format!("tv/Show (2020)/Season 01/Show - S01E{e:02}.mkv");
    for e in 1..=3 {
        app.media_file(&file(e), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["Show"];
    let season = app.children(show, &admin).await["Season 1"];
    let episodes = app.children(season, &admin).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    let credits = |markers: &[Value]| {
        let (kind, start, end, _) = summary(&markers[1]);
        assert_eq!(kind, "credits");
        (start, end)
    };
    let (start, end) = credits(&markers(&app, &admin, episodes["Episode 1"], 2).await);
    let third = markers(&app, &admin, episodes["Episode 3"], 2).await;
    let analyzed_as = async |e: i64| -> (i64, i64) {
        let sql =
            "SELECT a.size, f.size FROM marker_analysis a JOIN media_files f ON f.id = a.file_id WHERE f.item_id = ?";
        sqlx::query_as(sql).bind(e).fetch_one(&app.state.db.read).await.unwrap()
    };

    // A longer cut takes the first one's place, and the third one gets new
    // subtitles. While the season can't be analyzed (something is transcoded),
    // the longer cut has no times: the old ones would skip its end. The third
    // one is as long as before, so its own still hold.
    transcoding.store(1, Ordering::SeqCst);
    app.media_file(&file(1), LONGER_CUT);
    app.media_file(&file(3), 2048);
    app.post(&format!("/api/libraries/{tv}/scan"), &admin, json!({})).await;
    app.wait_for_scans().await;
    let shown = async |e: &str| app.get(&format!("/api/items/{}", episodes[e]), &admin).await.body["markers"].clone();
    assert_eq!(shown("Episode 1").await, json!([]));
    assert_eq!(shown("Episode 3").await, json!(third));
    assert_eq!(analyzed_as(episodes["Episode 3"]).await, (1024, 2048), "it waits to be analyzed too");

    // Then both are analyzed again. The server looks after every scan, but not in
    // its first 30 s: it is told to here.
    transcoding.store(0, Ordering::SeqCst);
    app.state.markers.enqueue_all().await;
    let again = credits(&markers(&app, &admin, episodes["Episode 1"], 2).await);
    let later = (LONGER_MS - DURATION_MS) / 1000;
    assert!((again.0 - start - later).abs() <= 1 && again.1 == end + later, "{again:?}, {start} to {end} before");
    markers(&app, &admin, episodes["Episode 3"], 2).await;
    assert_eq!(analyzed_as(episodes["Episode 3"]).await, (2048, 2048));
}

#[tokio::test]
async fn a_replaced_file_is_analyzed_again_in_each_library_that_has_it() {
    let (app, _, transcoding, admin) = world_transcoding().await;
    let file = |e: i64| format!("tv/Show (2020)/Season 01/Show - S01E{e:02}.mkv");
    for e in 1..=3 {
        app.media_file(&file(e), 1024);
    }
    let libraries = [app.library(&admin, "TV", "shows", "tv").await, app.library(&admin, "Twin", "shows", "tv").await];
    let mut firsts = Vec::new();
    for library in libraries {
        let show = app.ids(library, &admin).await["Show"];
        let season = app.children(show, &admin).await["Season 1"];
        app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
        firsts.push(app.children(season, &admin).await["Episode 1"]);
    }
    assert_ne!(firsts[0], firsts[1]);
    let mut before = Vec::new();
    for &first in &firsts {
        before.push(summary(&markers(&app, &admin, first, 2).await[1]).1);
    }

    // The old times go from each library as it is scanned…
    transcoding.store(1, Ordering::SeqCst);
    app.media_file(&file(1), LONGER_CUT);
    for (library, first) in libraries.into_iter().zip(&firsts) {
        app.post(&format!("/api/libraries/{library}/scan"), &admin, json!({})).await;
        app.wait_for_scans().await;
        assert_eq!(app.get(&format!("/api/items/{first}"), &admin).await.body["markers"], json!([]));
    }
    // …and each gets the new ones.
    transcoding.store(0, Ordering::SeqCst);
    app.state.markers.enqueue_all().await;
    for (&first, before) in firsts.iter().zip(before) {
        let later = summary(&markers(&app, &admin, first, 2).await[1]).1 - before;
        assert!((later - (LONGER_MS - DURATION_MS) / 1000).abs() <= 1, "{later} s later");
    }
}

#[tokio::test]
async fn versions_of_one_episode_are_not_compared_with_each_other() {
    let (app, _, admin) = world().await;
    // Two versions (identical audio) of each episode, with a shared theme but
    // no shared credits. Season 2 has a single episode with two versions.
    for (s, e) in [(1, 1), (1, 3), (2, 1)] {
        for ext in ["mkv", "mp4"] {
            app.media_file(&format!("tv/NoCredits (2020)/Season {s:02}/NoCredits - S{s:02}E{e:02}.{ext}"), 1024);
        }
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["NoCredits"];
    let seasons = app.children(show, &admin).await;
    let s1 = app.children(seasons["Season 1"], &admin).await;
    let s2 = app.children(seasons["Season 2"], &admin).await;
    assert_eq!(
        app.post(&format!("/api/items/{show}/analyze"), &admin, json!({})).await.status,
        axum::http::StatusCode::ACCEPTED
    );

    // Each version gets its intro from the other episodes, and no credits from
    // its own other version.
    for (id, expected_start) in [(s1["Episode 1"], seconds(242)), (s1["Episode 3"], 0), (s2["Episode 1"], seconds(400))]
    {
        let found = markers(&app, &admin, id, 2).await;
        assert_eq!(found.len(), 2, "unexpected markers for item {id}: {found:?}");
        for marker in &found {
            let intro = summary(marker);
            assert_eq!((intro.0.as_str(), intro.3.as_str()), ("intro", "fingerprint"));
            assert!((intro.1 - expected_start).abs() <= 1, "{intro:?}");
        }
    }
}

/// Analyzes the show `files` make, and gives the kind, start, end and source of
/// every file's markers, by the file's name.
async fn analyzed(files: &[&str]) -> std::collections::BTreeMap<String, Vec<(String, i64, i64, String)>> {
    let (app, _, admin) = world().await;
    for file in files {
        app.media_file(&format!("tv/NoCredits (2020)/Season {}/NoCredits - {file}.mkv", &file[1..3]), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["NoCredits"];
    app.post(&format!("/api/items/{show}/analyze"), &admin, json!({})).await;
    let done = async || -> i64 {
        let sql = "SELECT COUNT(*) FROM marker_analysis WHERE fingerprinted";
        sqlx::query_scalar(sql).fetch_one(&app.state.db.read).await.unwrap()
    };
    for _ in 0..1000 {
        if done().await == files.len() as i64 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(done().await, files.len() as i64, "not every file was analyzed");
    let mut found = std::collections::BTreeMap::new();
    for file in files {
        let markers: Vec<(String, i64, i64, String)> = sqlx::query_as(
            "SELECT m.kind, m.start_ms, m.end_ms, m.source FROM markers m JOIN media_files f ON f.id = m.file_id
             WHERE f.path LIKE ? ORDER BY m.start_ms",
        )
        .bind(format!("%NoCredits - {file}.mkv"))
        .fetch_all(&app.state.db.read)
        .await
        .unwrap();
        let seconds = |ms: i64| (ms as f64 / 1000.0).round() as i64;
        let markers =
            markers.into_iter().map(|(kind, start, end, source)| (kind, seconds(start), seconds(end), source));
        found.insert(file.to_string(), markers.collect());
    }
    found
}

#[tokio::test]
async fn a_dub_is_compared_with_the_other_episodes_dubs() {
    // The second season's other episode has no theme: its first one gets its
    // own from the first season's.
    let files = [
        "S01E01",
        "S01E01 Dub",
        "S01E03",
        "S01E03 Dub",
        "S01E04",
        "S01E04 Dub",
        "S02E01",
        "S02E01 Dub",
        "S02E02",
        "S02E02 Dub",
    ];
    let found = analyzed(&files).await;
    for (file, markers) in found {
        let theme = theme_at(&file);
        if theme > THEME_ITEMS * 10 {
            assert_eq!(markers, [], "{file} has no theme");
            continue;
        }
        let [(kind, start, _, source)] = &markers[..] else { panic!("{file}: {markers:?}") };
        assert_eq!((kind.as_str(), source.as_str()), ("intro", "fingerprint"), "{file}");
        assert!((start - seconds(theme)).abs() <= 1, "{file}: {markers:?}");
    }
}

#[tokio::test]
async fn an_episode_is_compared_with_the_version_that_has_sound() {
    let found = analyzed(&["S01E01", "S01E03", "S01E03 Silent"]).await;
    assert_eq!(found["S01E01"].len(), 1, "{found:?}");
    assert_eq!(found["S01E03 Silent"], []);
}

#[tokio::test]
async fn the_only_episode_of_a_show_gets_its_credits_from_the_pictures() {
    let end = DURATION_MS / 1000;
    let credits = [("credits".to_owned(), end - 60, end, "frames".to_owned())];
    for files in [&["S01E01 Cards"][..], &["S01E01 Cards", "S01E01 Cards Dub"]] {
        for (file, markers) in analyzed(files).await {
            assert_eq!(markers, credits, "{file}");
        }
    }
}

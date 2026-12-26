//! Intro and credits from TheIntroDB (docs/API.md, "Intro and credits
//! detection"): what Pley's own detection leaves an episode without, asked of
//! a local stand-in that answers like the API. Nothing leaves the machine.

use crate::common;

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use parking_lot::Mutex;
use pley_transcoder_api::{
    API_VERSION, Capabilities, Cue, Fingerprint, FingerprintRequest, Frames, FramesRequest, MediaInfo, MediaStream,
    ProbeRequest, StreamKind, TranscoderInfo, TranscoderStatus,
};
use serde_json::{Value, json};

use common::TestApp;

const DURATION_MS: i64 = 8 * 60_000;
/// What the stand-in says an episode's intro and credits are.
const INTRO: (i64, i64) = (60_000, 150_000);
const CREDITS_START_MS: i64 = 420_250;
/// The show, as its folder names it.
const TVDB_ID: i64 = 900_001;

/// The media of a file: one named "Subtitled" has a subtitle track.
fn probe(path: &str) -> MediaInfo {
    let subtitles = MediaStream { index: 2, kind: StreamKind::Subtitle, codec: "subrip".into(), ..Default::default() };
    MediaInfo {
        container: Some("mkv".into()),
        duration_ms: Some(DURATION_MS),
        streams: vec![
            MediaStream { index: 0, kind: StreamKind::Video, codec: "h264".into(), ..Default::default() },
            MediaStream { index: 1, kind: StreamKind::Audio, codec: "aac".into(), default: true, ..Default::default() },
        ]
        .into_iter()
        .chain(path.contains("Subtitled").then_some(subtitles))
        .collect(),
        ..Default::default()
    }
}

/// The subtitles of the first episode go on for half a minute after its
/// credits are said to begin; the others' stop before them. Those of a file
/// named "Stuck" are never read.
async fn frames(req: FramesRequest) -> Frames {
    if req.path.contains("Stuck") {
        std::future::pending::<()>().await;
    }
    let lines = if req.path.contains("E01") { 380..450 } else { 380..420 };
    let cue = |s: i64| Cue { start_ms: s * 1000, end_ms: s * 1000 + 2_000, text: format!("That's {s} of them.") };
    let cues = req.subtitles.as_ref().map(|_| lines.step_by(5).map(cue).filter(|c| c.end_ms > req.start_ms).collect());
    Frames { frames: Vec::new(), cues }
}

/// The transcoder, counting the fingerprints it is asked for. Without
/// Chromaprint it can make none, so what Pley finds here is nothing and the
/// markers can only be TheIntroDB's.
async fn start_transcoder(chromaprint: bool) -> (Arc<AtomicUsize>, String) {
    let fingerprints = Arc::new(AtomicUsize::new(0));
    let counted = fingerprints.clone();
    let app = Router::new()
        .route(
            "/v1/info",
            get(move || async move {
                Json(TranscoderInfo {
                    api_version: API_VERSION,
                    capabilities: Capabilities { ffmpeg_available: true, chromaprint, ..Default::default() },
                    ..Default::default()
                })
            }),
        )
        .route("/v1/probe", post(|Json(req): Json<ProbeRequest>| async move { Json(probe(&req.path)) }))
        .route("/v1/frames", post(|Json(req): Json<FramesRequest>| async move { Json(frames(req).await) }))
        .route(
            "/v1/fingerprint",
            post(|State(count): State<Arc<AtomicUsize>>, Json(req): Json<FingerprintRequest>| async move {
                count.fetch_add(1, Ordering::SeqCst);
                Json(Fingerprint { start_ms: req.start_ms, item_seconds: 1365.0 / 11025.0, data: vec![7; 64] })
            }),
        )
        .route("/v1/status", get(|| async { Json(TranscoderStatus::default()) }))
        .route("/v1/keyframes", post(|| async { StatusCode::ACCEPTED }))
        .with_state(counted);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (fingerprints, format!("http://{addr}"))
}

#[derive(Clone, Default)]
struct IntroDbStand {
    /// Every `/v4/media` request, path and query, in the order they came.
    requests: Arc<Mutex<Vec<String>>>,
    /// Each request's `Authorization`, empty when it carried none.
    authorization: Arc<Mutex<Vec<String>>>,
    /// Whether the database knows the episode (a `404` when it doesn't).
    known: Arc<AtomicBool>,
    /// Whether it fails every request (a `503`), as when it is down.
    down: Arc<AtomicBool>,
}

/// What `/v4/media` answers: the segments above, or a `404` for an episode
/// the database doesn't know.
async fn media(
    State(stand): State<IntroDbStand>,
    uri: Uri,
    headers: axum::http::HeaderMap,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    stand.requests.lock().push(format!("{}?{}", uri.path(), uri.query().unwrap_or_default()));
    let authorization =
        headers.get(axum::http::header::AUTHORIZATION).and_then(|v| v.to_str().ok()).unwrap_or_default();
    stand.authorization.lock().push(authorization.to_owned());
    if stand.down.load(Ordering::SeqCst) {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if !stand.known.load(Ordering::SeqCst) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let body = json!({
        "tvdb_id": TVDB_ID,
        "type": "tv",
        "season": query.get("season").and_then(|s| s.parse::<i64>().ok()),
        "episode": query.get("episode").and_then(|e| e.parse::<i64>().ok()),
        "intro": [{"start_ms": INTRO.0, "end_ms": INTRO.1, "confidence": 0.9}],
        "credits": [{"start_ms": CREDITS_START_MS, "end_ms": null}],
    });
    (StatusCode::OK, Json(body)).into_response()
}

async fn start_introdb(known: bool) -> (IntroDbStand, String) {
    let stand = IntroDbStand { known: Arc::new(AtomicBool::new(known)), ..Default::default() };
    let app = Router::new().route("/v4/media", get(media)).with_state(stand.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (stand, format!("http://{addr}/v4"))
}

/// A pley whose show of one episode names its TVDB id in its folder, with both
/// stand-ins: the transcoder's Chromaprint and the fingerprints it was asked
/// for, and whether TheIntroDB knows the episode.
async fn world_with(chromaprint: bool, known: bool) -> (TestApp, IntroDbStand, Arc<AtomicUsize>, String) {
    let (fingerprints, transcoder) = start_transcoder(chromaprint).await;
    let (stand, introdb) = start_introdb(known).await;
    let app = TestApp::with_config(|c| {
        c.transcoder_url = Some(transcoder);
        c.introdb = Some(introdb);
    })
    .await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await);
    let admin = app.setup_admin().await;
    // TheIntroDB is off until an administrator turns it on.
    app.put("/api/settings", &admin, json!({"seek_previews": false, "introdb": true})).await;
    app.state.markers.start();
    (app, stand, fingerprints, admin)
}

/// [`world_with`] without the fingerprints a transcoder without Chromaprint
/// couldn't make anyway.
async fn world(known: bool) -> (TestApp, IntroDbStand, String) {
    let (app, stand, _, admin) = world_with(false, known).await;
    (app, stand, admin)
}

/// The episode of a library holding one show of one episode.
async fn only_episode(app: &TestApp, admin: &str) -> (i64, i64) {
    app.media_file(&format!("tv/Show (2020) [tvdbid-{TVDB_ID}]/Season 01/Show - S01E01.mkv"), 1024);
    let tv = app.library(admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, admin).await["Show"];
    let seasons = app.children(show, admin).await;
    let episodes = app.children(seasons["Season 1"], admin).await;
    let episode = episodes["Episode 1"];
    let season: i64 = sqlx::query_scalar("SELECT parent_id FROM items WHERE id = ?")
        .bind(episode)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap();
    (season, episode)
}

/// A season of `episodes` episodes, whose folder names the show's TVDB id.
async fn season_of(app: &TestApp, admin: &str, episodes: i64) -> (i64, Vec<i64>) {
    for e in 1..=episodes {
        let name = format!("tv/Show (2020) [tvdbid-{TVDB_ID}]/Season 01/Show - S01E{e:02}.mkv");
        app.media_file(&name, 1024);
    }
    let tv = app.library(admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, admin).await["Show"];
    let seasons = app.children(show, admin).await;
    let season = seasons["Season 1"];
    let children = app.children(season, admin).await;
    let ids = (1..=episodes).map(|e| children[&format!("Episode {e}")]).collect();
    (season, ids)
}

/// The markers of an item once the background worker stored `count` of them.
async fn markers(app: &TestApp, admin: &str, id: i64, count: usize) -> Vec<Value> {
    for _ in 0..1000 {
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

/// A marker as `(kind, start, end, source)`, times rounded to seconds.
fn summary(marker: &Value) -> (String, i64, i64, String) {
    let seconds = |v: &Value| (v.as_i64().unwrap() as f64 / 1000.0).round() as i64;
    (
        marker["kind"].as_str().unwrap().to_owned(),
        seconds(&marker["start_ms"]),
        seconds(&marker["end_ms"]),
        marker["source"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn the_introdb_fills_what_a_lone_episode_cannot_compare() {
    let (app, stand, admin) = world(true).await;
    let (season, episode) = only_episode(&app, &admin).await;
    assert_eq!(
        app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await.status,
        StatusCode::ACCEPTED
    );

    let found = markers(&app, &admin, episode, 2).await;
    let intro = summary(&found[0]);
    assert_eq!(intro, ("intro".to_owned(), INTRO.0 / 1000, INTRO.1 / 1000, "introdb".to_owned()));
    assert_eq!(
        summary(&found[1]),
        ("credits".to_owned(), CREDITS_START_MS / 1000, DURATION_MS / 1000, "introdb".to_owned()),
        "credits without an end run to the end of the file"
    );

    // The show's TVDB id and the episode's numbers, which is what an episode is
    // to TheIntroDB, and the file's length, which tells its cut apart.
    let asked = stand.requests.lock().clone();
    assert_eq!(asked, [format!("/v4/media?tvdb_id={TVDB_ID}&season=1&episode=1&duration_ms={DURATION_MS}")]);
    assert!(stand.authorization.lock().iter().all(String::is_empty), "no key, no header");

    // Analyzing the season again reads the answer kept instead of asking: its
    // timestamps are the episode's, not this file's.
    sqlx::query("DELETE FROM markers").execute(&app.state.db.write).await.unwrap();
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    let again = markers(&app, &admin, episode, 2).await;
    assert_eq!(summary(&again[0]), intro);
    assert_eq!(stand.requests.lock().len(), 1, "TheIntroDB is asked once a file, not once an analysis");
}

#[tokio::test]
async fn an_episode_the_database_doesnt_know_is_asked_once() {
    let (app, stand, admin) = world(false).await;
    let (season, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;

    let item = app.get(&format!("/api/items/{episode}"), &admin).await;
    assert_eq!(item.body["markers"], json!([]), "a 404 leaves the episode without markers");
    assert_eq!(stand.requests.lock().len(), 1);

    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;
    assert_eq!(stand.requests.lock().len(), 1, "its answer is kept too");
}

#[tokio::test]
async fn the_introdb_is_asked_before_any_fingerprint() {
    let (app, stand, fingerprints, admin) = world_with(true, true).await;
    let (season, episodes) = season_of(&app, &admin, 3).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;

    let end = DURATION_MS / 1000;
    for episode in &episodes {
        let found = markers(&app, &admin, *episode, 2).await;
        assert_eq!(summary(&found[0]), ("intro".to_owned(), INTRO.0 / 1000, INTRO.1 / 1000, "introdb".to_owned()));
        assert_eq!(summary(&found[1]), ("credits".to_owned(), CREDITS_START_MS / 1000, end, "introdb".to_owned()));
    }
    // The season it answered for needs no audio compared.
    assert_eq!(fingerprints.load(Ordering::SeqCst), 0, "the transcoder is never asked");
    assert_eq!(stand.requests.lock().len(), 3, "one request an episode");
}

#[tokio::test]
async fn credits_that_begin_before_the_episode_is_over_are_dropped() {
    let (app, _, fingerprints, admin) = world_with(true, true).await;
    for e in 1..=2 {
        app.media_file(&format!("tv/Subtitled (2020) [tvdbid-{TVDB_ID}]/Season 01/Subtitled - S01E{e:02}.mkv"), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["Subtitled"];
    let season = app.children(show, &admin).await["Season 1"];
    let episodes = app.children(season, &admin).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 2).await;

    // People still speak in the first one's credits: Skip Credits and Up Next
    // would cut its end off. Its intro stays, and Pley looked for its credits.
    let found = markers(&app, &admin, episodes["Episode 1"], 1).await;
    assert_eq!(found.iter().map(|m| summary(m).0).collect::<Vec<_>>(), ["intro"]);
    assert!(fingerprints.load(Ordering::SeqCst) > 0, "the audio is compared instead");
    // The other one's hold.
    let found = markers(&app, &admin, episodes["Episode 2"], 2).await;
    assert_eq!(summary(&found[1]).0, "credits");
    assert_eq!(found[1]["start_ms"], CREDITS_START_MS);
}

#[tokio::test]
async fn an_episode_playing_gets_its_intro_before_the_credits_are_checked() {
    let (app, _, admin) = world(true).await;
    app.media_file(&format!("tv/Subtitled (2020) [tvdbid-{TVDB_ID}]/Season 01/Stuck - S01E01.mkv"), 1024);
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["Subtitled"];
    let season = app.children(show, &admin).await["Season 1"];
    let episode = app.children(season, &admin).await["Episode 1"];
    let play = json!({"item_id": episode, "caps": {}, "mode": "direct", "client_id": "tv"});
    let reply = app.post("/api/playback", &admin, play).await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);

    // Its credits wait for its subtitles, and aren't shown unchecked.
    let found = markers(&app, &admin, episode, 1).await;
    assert_eq!(found.iter().map(|m| summary(m).0).collect::<Vec<_>>(), ["intro"]);
}

#[tokio::test]
async fn a_key_is_sent_as_the_bearer_it_asks_for() {
    let (app, stand, admin) = world(true).await;
    app.put("/api/settings", &admin, json!({"introdb_api_key": " tid_introdb_key "})).await;
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    markers(&app, &admin, episode, 2).await;
    assert_eq!(stand.authorization.lock().clone(), ["Bearer tid_introdb_key"], "trimmed, as the other keys are");
}

#[tokio::test]
async fn turned_off_nothing_is_asked() {
    let (app, stand, admin) = world(true).await;
    app.put("/api/settings", &admin, json!({"introdb": false})).await;
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;

    let item = app.get(&format!("/api/items/{episode}"), &admin).await;
    assert_eq!(item.body["markers"], json!([]));
    assert!(stand.requests.lock().is_empty(), "TheIntroDB is never asked");
}

#[tokio::test]
async fn turned_on_later_the_episodes_analyzed_without_it_are_asked() {
    let (app, stand, admin) = world(true).await;
    app.put("/api/settings", &admin, json!({"introdb": false})).await;
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;
    assert!(stand.requests.lock().is_empty());

    // Turning it on looks at the libraries again: the episode it owes is
    // asked, though its file hasn't changed.
    app.put("/api/settings", &admin, json!({"introdb": true})).await;
    let found = markers(&app, &admin, episode, 2).await;
    assert_eq!(summary(&found[0]).3, "introdb");
    assert_eq!(stand.requests.lock().len(), 1);
}

#[tokio::test]
async fn an_episode_it_couldnt_answer_for_is_asked_after_the_next_scan() {
    let (app, stand, admin) = world(true).await;
    stand.down.store(true, Ordering::SeqCst);
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;
    let item = app.get(&format!("/api/items/{episode}"), &admin).await;
    assert_eq!(item.body["markers"], json!([]), "nothing while it fails");

    // Back up: the next look at the library asks for it.
    stand.down.store(false, Ordering::SeqCst);
    app.state.markers.enqueue_all().await;
    let found = markers(&app, &admin, episode, 2).await;
    assert_eq!(summary(&found[0]).3, "introdb");
}

#[tokio::test]
async fn an_answer_of_none_is_asked_again_a_month_later() {
    let (app, stand, admin) = world(false).await;
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;
    assert_eq!(stand.requests.lock().len(), 1);

    // A look at the library soon after asks nothing: the answer is fresh.
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 1).await;
    assert_eq!(stand.requests.lock().len(), 1, "a fresh answer of none isn't asked again");

    // A month on, the community has added the episode.
    stand.known.store(true, Ordering::SeqCst);
    sqlx::query("UPDATE introdb_lookups SET fetched_at = fetched_at - 31 * 24 * 60 * 60")
        .execute(&app.state.db.write)
        .await
        .unwrap();
    app.state.markers.enqueue_all().await;
    let found = markers(&app, &admin, episode, 2).await;
    assert_eq!(summary(&found[0]).3, "introdb");
    assert_eq!(stand.requests.lock().len(), 2);
}

#[tokio::test]
async fn a_show_given_its_ids_later_or_matched_again_is_asked_again() {
    let (app, stand, admin) = world(true).await;
    app.media_file("tv/Show (2020)/Season 01/Show - S01E01.mkv", 1024);
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let show = app.ids(tv, &admin).await["Show"];
    let seasons = app.children(show, &admin).await;
    let episode = app.children(seasons["Season 1"], &admin).await["Episode 1"];
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;
    assert!(stand.requests.lock().is_empty(), "a show without ids isn't asked");

    // Its ids come later, as from a metadata source: the next look asks.
    let set_tvdb = |id: i64| {
        sqlx::query("UPDATE items SET tvdb_id = ? WHERE id = ?").bind(id).bind(show).execute(&app.state.db.write)
    };
    set_tvdb(TVDB_ID).await.unwrap();
    app.state.markers.enqueue_all().await;
    let found = markers(&app, &admin, episode, 2).await;
    assert_eq!(summary(&found[0]).3, "introdb");
    assert_eq!(stand.requests.lock().len(), 1);

    // Fix Match makes it another show, whose episode the kept answer isn't.
    set_tvdb(TVDB_ID + 1).await.unwrap();
    app.state.markers.enqueue_all().await;
    for _ in 0..1000 {
        if stand.requests.lock().len() >= 2 && app.state.markers.status().is_none() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let asked = stand.requests.lock().clone();
    assert_eq!(asked.len(), 2, "asked again, once");
    assert!(asked[1].starts_with(&format!("/v4/media?tvdb_id={}&", TVDB_ID + 1)), "{}", asked[1]);
}

/// Wait until the background worker recorded `count` analyses.
async fn wait_analyzed(app: &TestApp, count: i64) {
    for _ in 0..1000 {
        let done: i64 =
            sqlx::query_scalar("SELECT count(*) FROM marker_analysis").fetch_one(&app.state.db.read).await.unwrap();
        if done >= count && app.state.markers.status().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the worker did not analyze {count} files");
}

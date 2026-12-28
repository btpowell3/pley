//! Intro and credits from TheIntroDB (docs/API.md, "Intro and credits
//! detection"): what Pley's own detection leaves an episode without, asked of
//! a local stand-in that answers like the API. Nothing leaves the machine.

use crate::common;

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;

use axum::Json;
use axum::Router;
use axum::extract::{Query, State};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use parking_lot::Mutex;
use pley_transcoder_api::{
    API_VERSION, Capabilities, Chapter, Cue, Fingerprint, FingerprintRequest, FrameStats, Frames, FramesRequest,
    MediaInfo, MediaStream, ProbeRequest, StreamKind, TranscoderInfo, TranscoderStatus,
};
use serde_json::{Value, json};

use common::TestApp;

const DURATION_MS: i64 = 8 * 60_000;
/// What the stand-in says an episode's intro and credits are.
const INTRO: (i64, i64) = (60_000, 150_000);
const CREDITS_START_MS: i64 = 420_250;
/// The same where it has short ones.
const SHORT_CREDITS_START_MS: i64 = 436_250;
/// The same for the fifth episode of a season: in the middle of a scene.
const SCENE_MS: i64 = 340_250;
/// Where the credits of a file named "Paged" or "Rolled" really begin.
const PAGE_MS: i64 = 442_000;
/// The show, as its folder names it.
const TVDB_ID: i64 = 900_001;

/// The media of a file: one named "Subtitled" has a subtitle track, and one
/// named "Chaptered" chapters for its intro and credits.
fn probe(path: &str) -> MediaInfo {
    let chapter = |start_ms, end_ms, title: &str| Chapter { start_ms, end_ms, title: Some(title.into()) };
    let chapters = [chapter(0, 60_000, "Opening"), chapter(440_000, DURATION_MS, "Credits")];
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
        chapters: if path.contains("Chaptered") { chapters.into() } else { Vec::new() },
        ..Default::default()
    }
}

/// The subtitles of the first episode go on for half a minute after its
/// credits are said to begin; the others' stop before them. Those of a file
/// named "Stuck" are never read. One named "Paged" shows text on black while
/// they still speak, and once they are nearly done, one named "Rolled" from
/// there to its end, and a picture until then. Those named "Short" speak on
/// nearly to the end, but for the fourth. In the first of those named "Scene"
/// people also speak in what TheIntroDB says is its intro, and in all of them
/// half a minute after the credits begin.
async fn frames(req: FramesRequest) -> Frames {
    if req.path.contains("Stuck") {
        std::future::pending::<()>().await;
    }
    let episode = ["E01", "E02", "E03", "E04"].into_iter().find(|e| req.path.contains(e)).unwrap_or_default();
    let until = match (req.path.contains("Short"), episode) {
        (true, "E01" | "E03") => 465,
        (true, "E02") => 470,
        (false, "E01") => 445,
        _ => 415,
    };
    let text = |s: i64| format!("That's {s} of them in {episode}.");
    let cue = |s: i64| Cue { start_ms: s * 1000, end_ms: s * 1000 + 2_000, text: text(s) };
    let read = |c: &Cue| c.end_ms > req.start_ms && c.start_ms < req.start_ms + req.duration_ms;
    let lines = |from: i64, until: i64| (from..=until).step_by(5);
    let scenes = match (req.path.contains("Scene"), episode) {
        (true, "E01") => lines(70, 100).chain(lines(455, 475)).collect(),
        (true, _) => lines(455, 475).collect(),
        _ => Vec::new(),
    };
    let cues = req.subtitles.as_ref().map(|_| lines(380, until).chain(scenes).map(cue).filter(read).collect());
    let page =
        |s: i64| FrameStats { ms: s * 1000, black: 97.0, ylow: 16.0, yhigh: 16.0, ymax: 235.0, ..Default::default() };
    let scene = |s: i64| FrameStats { ms: s * 1000, black: 10.0, ylow: 30.0, yhigh: 150.0, ymax: 235.0, sat: 20.0 };
    let first = PAGE_MS / 1000;
    let frames = match req.path.as_str() {
        path if path.contains("Paged") => [428, first].map(page).into(),
        path if path.contains("Rolled") => {
            let shot = (req.start_ms / 1000..first).step_by(5).map(scene);
            shot.chain((first..DURATION_MS / 1000).step_by(5).map(page)).collect()
        }
        _ => Vec::new(),
    };
    Frames { frames, cues }
}

/// The audio of a file named "Titled": the season's opening where its intro is
/// (from the start where its chapters say so, as long as TheIntroDB says), and
/// around it its own. Any other's is silence.
fn fingerprint(req: &FingerprintRequest) -> Fingerprint {
    let item_seconds = 1365.0 / 11025.0;
    let item = |ms: i64| (ms as f64 / 1000.0 / item_seconds) as i64;
    let start_ms = if req.path.contains("Chaptered") { 0 } else { INTRO.0 };
    let opening = item(start_ms)..item(start_ms) + item(INTRO.1 - INTRO.0);
    let value = |at: i64| {
        let mut hasher = DefaultHasher::new();
        if opening.contains(&at) {
            (at - opening.start).hash(&mut hasher)
        } else {
            (&req.path, at).hash(&mut hasher)
        }
        hasher.finish() as u32
    };
    let data = match req.path.contains("Titled") {
        true => (item(req.start_ms)..item(req.start_ms + req.duration_ms)).map(value).collect(),
        false => vec![7; 64],
    };
    Fingerprint { start_ms: req.start_ms, item_seconds, data }
}

#[derive(Clone, Default)]
struct TranscoderStand {
    /// The fingerprints it was asked for.
    fingerprints: Arc<AtomicUsize>,
    /// The files it was asked to read pictures and subtitles of.
    read: Arc<AtomicUsize>,
    /// What it says it is transcoding.
    transcoding: Arc<AtomicU32>,
    /// Whether it can't be reached.
    away: Arc<AtomicBool>,
    /// Whether the drive its files are on is.
    drive_away: Arc<AtomicBool>,
}

/// The transcoder. Without Chromaprint it can make no fingerprints, so what
/// Pley finds here is nothing and the markers can only be TheIntroDB's.
async fn start_transcoder(chromaprint: bool) -> (TranscoderStand, String) {
    let stand = TranscoderStand::default();
    let app = Router::new()
        .route(
            "/v1/info",
            get(move |State(stand): State<TranscoderStand>| async move {
                if stand.away.load(Ordering::SeqCst) {
                    return Err(StatusCode::SERVICE_UNAVAILABLE);
                }
                Ok(Json(TranscoderInfo {
                    api_version: API_VERSION,
                    capabilities: Capabilities { ffmpeg_available: true, chromaprint, ..Default::default() },
                    ..Default::default()
                }))
            }),
        )
        .route("/v1/probe", post(|Json(req): Json<ProbeRequest>| async move { Json(probe(&req.path)) }))
        .route(
            "/v1/frames",
            post(|State(stand): State<TranscoderStand>, Json(req): Json<FramesRequest>| async move {
                // Ends the connection without an answer.
                assert!(!stand.away.load(Ordering::SeqCst), "away");
                stand.read.fetch_add(1, Ordering::SeqCst);
                if stand.drive_away.load(Ordering::SeqCst) {
                    let error = json!({"code": "not_found", "message": "file not found"});
                    return (StatusCode::NOT_FOUND, Json(error)).into_response();
                }
                Json(frames(req).await).into_response()
            }),
        )
        .route(
            "/v1/fingerprint",
            post(|State(stand): State<TranscoderStand>, Json(req): Json<FingerprintRequest>| async move {
                stand.fingerprints.fetch_add(1, Ordering::SeqCst);
                Json(fingerprint(&req))
            }),
        )
        .route(
            "/v1/status",
            get(|State(stand): State<TranscoderStand>| async move {
                let running_processes = stand.transcoding.load(Ordering::SeqCst);
                Json(TranscoderStatus { running_processes, ..Default::default() })
            }),
        )
        .route("/v1/keyframes", post(|| async { StatusCode::ACCEPTED }))
        .with_state(stand.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (stand, format!("http://{addr}"))
}

#[derive(Clone, Default)]
struct IntroDbStand {
    /// Every `/v4/media` request, path and query, in the order they came.
    requests: Arc<Mutex<Vec<String>>>,
    /// Each request's `Authorization`, empty when it carried none.
    authorization: Arc<Mutex<Vec<String>>>,
    /// Whether the database knows the episode (a `404` when it doesn't).
    known: Arc<AtomicBool>,
    /// Whether it has the episodes' credits alone.
    no_intros: Arc<AtomicBool>,
    /// Whether the credits it has are short.
    short_credits: Arc<AtomicBool>,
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
    let intros = match stand.no_intros.load(Ordering::SeqCst) {
        true => json!([]),
        false => json!([{"start_ms": INTRO.0, "end_ms": INTRO.1, "confidence": 0.9}]),
    };
    let credits = match stand.short_credits.load(Ordering::SeqCst) {
        true => SHORT_CREDITS_START_MS,
        false if query.get("episode").is_some_and(|e| e == "5") => SCENE_MS,
        false => CREDITS_START_MS,
    };
    let body = json!({
        "tvdb_id": TVDB_ID,
        "type": "tv",
        "season": query.get("season").and_then(|s| s.parse::<i64>().ok()),
        "episode": query.get("episode").and_then(|e| e.parse::<i64>().ok()),
        "intro": intros,
        "credits": [{"start_ms": credits, "end_ms": null}],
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
/// stand-ins: whether the transcoder has Chromaprint, and whether TheIntroDB
/// knows the episode.
async fn world_with(chromaprint: bool, known: bool) -> (TestApp, IntroDbStand, TranscoderStand, String) {
    let (stand_in, transcoder) = start_transcoder(chromaprint).await;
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
    (app, stand, stand_in, admin)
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

/// The season of a show in a library of its own, and its episodes, with these
/// files.
async fn show_of(app: &TestApp, admin: &str, show: &str, tvdb_id: i64, files: &[&str]) -> (i64, Vec<i64>) {
    for (file, e) in files.iter().zip(1..) {
        app.media_file(&format!("{show}/{show} (2020) [tvdbid-{tvdb_id}]/Season 01/{file} - S01E{e:02}.mkv"), 1024);
    }
    let library = app.library(admin, show, "shows", show).await;
    let id = app.ids(library, admin).await[show];
    let season = app.children(id, admin).await["Season 1"];
    let children = app.children(season, admin).await;
    (season, (1..=files.len()).map(|e| children[&format!("Episode {e}")]).collect())
}

async fn play(app: &TestApp, admin: &str, episode: i64, client: &str) {
    let play = json!({"item_id": episode, "caps": {}, "mode": "direct", "client_id": client});
    let reply = app.post("/api/playback", admin, play).await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
}

/// The kinds of the markers of an item once it has `count` of them.
async fn kinds(app: &TestApp, admin: &str, id: i64, count: usize) -> Vec<String> {
    markers(app, admin, id, count).await.iter().map(|m| summary(m).0).collect()
}

/// How many files are recorded as analyzed by this version.
async fn analyzed(app: &TestApp) -> i64 {
    sqlx::query_scalar("SELECT COUNT(*) FROM marker_analysis WHERE version > 0")
        .fetch_one(&app.state.db.read)
        .await
        .unwrap()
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
    let (app, stand, transcoder, admin) = world_with(true, true).await;
    let (season, episodes) = season_of(&app, &admin, 3).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;

    let end = DURATION_MS / 1000;
    for episode in &episodes {
        let found = markers(&app, &admin, *episode, 2).await;
        assert_eq!(summary(&found[0]), ("intro".to_owned(), INTRO.0 / 1000, INTRO.1 / 1000, "introdb".to_owned()));
        assert_eq!(summary(&found[1]), ("credits".to_owned(), CREDITS_START_MS / 1000, end, "introdb".to_owned()));
    }
    // The season it answered for needs no audio compared, only a look at the
    // credits.
    assert_eq!(transcoder.fingerprints.load(Ordering::SeqCst), 0, "no audio");
    assert_eq!(transcoder.read.load(Ordering::SeqCst), 3, "each one's credits, once");
    assert_eq!(stand.requests.lock().len(), 3, "one request an episode");
}

#[tokio::test]
async fn credits_that_begin_before_the_episode_is_over_are_corrected() {
    let (app, _, transcoder, admin) = world_with(true, true).await;
    let (season, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Subtitled"; 2]).await;
    let (paged_season, paged) = show_of(&app, &admin, "Subtitled Too", TVDB_ID + 1, &["Paged"]).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 2).await;

    // People still speak in the first one's credits: Skip Credits and Up Next
    // would cut its end off. Its intro stays, and Pley looked for its credits.
    assert_eq!(kinds(&app, &admin, episodes[0], 1).await, ["intro"]);
    assert!(transcoder.fingerprints.load(Ordering::SeqCst) > 0, "the audio is compared instead");
    // The other one's hold.
    let found = markers(&app, &admin, episodes[1], 2).await;
    assert_eq!(summary(&found[1]).0, "credits");
    assert_eq!(found[1]["start_ms"], CREDITS_START_MS);

    // Where their first page shows, once people don't speak on, they begin.
    app.post(&format!("/api/items/{paged_season}/analyze"), &admin, json!({})).await;
    let found = markers(&app, &admin, paged[0], 2).await;
    assert_eq!((&found[1]["start_ms"], &found[1]["end_ms"]), (&json!(PAGE_MS), &json!(DURATION_MS)));
}

#[tokio::test]
async fn an_intro_and_credits_that_hold_a_scene_are_looked_for_instead() {
    let (app, _, transcoder, admin) = world_with(true, true).await;
    let (season, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Scene", "Scene"]).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 2).await;

    // Two episodes' intros don't back each other up, so both are read. The
    // credits of both go on in a scene half a minute later.
    assert_eq!(kinds(&app, &admin, episodes[0], 0).await, [""; 0]);
    assert_eq!(kinds(&app, &admin, episodes[1], 1).await, ["intro"]);
    assert!(transcoder.fingerprints.load(Ordering::SeqCst) > 0, "the audio is compared instead");

    // Three do, and only their credits are read.
    let (season, episodes) = show_of(&app, &admin, "Subtitled Too", TVDB_ID + 1, &["Scene"; 3]).await;
    let read = transcoder.read.load(Ordering::SeqCst);
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 5).await;
    assert_eq!(kinds(&app, &admin, episodes[0], 1).await, ["intro"]);
    // Once to check them, once to look for them.
    assert_eq!(transcoder.read.load(Ordering::SeqCst) - read, 6);
}

#[tokio::test]
async fn credits_begin_where_the_text_on_black_rolls() {
    let (app, _, transcoder, admin) = world_with(false, true).await;
    let start_of = async |episode: i64| {
        let found = markers(&app, &admin, episode, 2).await;
        assert_eq!(found[1]["end_ms"], DURATION_MS);
        found[1]["start_ms"].as_i64().unwrap()
    };
    // Without subtitles, what shows before it is the episode.
    let (season, episodes) = show_of(&app, &admin, "Show", TVDB_ID, &["Rolled"; 5]).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 5).await;
    for episode in episodes {
        assert_eq!(start_of(episode).await, PAGE_MS);
    }
    assert_eq!(transcoder.read.load(Ordering::SeqCst), 5, "each once");

    // With some, only in the one people still speak in.
    let (season, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID + 1, &["Rolled"; 2]).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 7).await;
    assert_eq!(start_of(episodes[0]).await, PAGE_MS);
    assert_eq!(start_of(episodes[1]).await, CREDITS_START_MS);
}

#[tokio::test]
async fn an_intro_that_stops_before_the_opening_goes_on_with_its_audio() {
    let (app, _, transcoder, admin) = world_with(true, true).await;
    let files = ["Titled", "Titled", "Titled", "Titled Chaptered"];
    let (season, episodes) = show_of(&app, &admin, "Show", TVDB_ID, &files).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 4).await;

    // The last one's chapters end it after a minute; the others' take 90 s.
    let found = markers(&app, &admin, episodes[3], 2).await;
    let (_, start, end, source) = summary(&found[0]);
    assert_eq!((start, source.as_str()), (0, "chapter"));
    assert!((88..=91).contains(&end), "{end} s");
    for episode in &episodes[..3] {
        let found = markers(&app, &admin, *episode, 2).await;
        assert_eq!(summary(&found[0]), ("intro".to_owned(), INTRO.0 / 1000, INTRO.1 / 1000, "introdb".to_owned()));
    }
    assert_eq!(transcoder.fingerprints.load(Ordering::SeqCst), 4, "each one's opening, once");
}

#[tokio::test]
async fn short_credits_begin_where_the_seasons_episodes_stop_speaking() {
    let (app, introdb, _, admin) = world_with(false, true).await;
    introdb.short_credits.store(true, Ordering::SeqCst);
    let (season, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Short"; 4]).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 4).await;

    // The last line of the second one, over 30 s after the start TheIntroDB
    // has for all of them, is over 8 s before the end. The others stop sooner,
    // the fourth before that start: their stories end without a word.
    for episode in episodes {
        let found = markers(&app, &admin, episode, 2).await;
        assert_eq!((&found[1]["start_ms"], &found[1]["end_ms"]), (&json!(472_000), &json!(DURATION_MS)));
    }
}

#[tokio::test]
async fn credits_an_older_version_took_as_they_were_are_checked() {
    let (app, stand, admin) = world(true).await;
    let (_, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Subtitled"; 2]).await;
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 2).await;
    stand.known.store(false, Ordering::SeqCst);
    show_of(&app, &admin, "Unknown", TVDB_ID + 1, &["Other"]).await;
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 3).await;
    let db = &app.state.db;
    sqlx::query(
        "INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at)
         SELECT id, 'credits', ?, duration_ms, 'introdb', 0 FROM media_files WHERE item_id = ?",
    )
    .bind(CREDITS_START_MS)
    .bind(episodes[0])
    .execute(&db.write)
    .await
    .unwrap();
    assert_eq!(kinds(&app, &admin, episodes[0], 2).await, ["intro", "credits"]);

    // The upgrade has only the seasons with such markers looked at again, and
    // shows no unchecked credits until then.
    sqlx::raw_sql(include_str!("../migrations/0095_recheck_markers.sql")).execute(&db.write).await.unwrap();
    assert_eq!(analyzed(&app).await, 1);
    for episode in &episodes {
        assert_eq!(kinds(&app, &admin, *episode, 1).await, ["intro"]);
    }
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 3).await;
    assert_eq!(kinds(&app, &admin, episodes[0], 1).await, ["intro"]);
    assert_eq!(kinds(&app, &admin, episodes[1], 2).await, ["intro", "credits"]);
}

#[tokio::test]
async fn what_plays_gets_what_is_known_before_the_credits_are_checked() {
    let (app, _, admin) = world(true).await;
    let (_, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Stuck", "Chaptered"]).await;
    play(&app, &admin, episodes[0], "tv").await;
    play(&app, &admin, episodes[1], "phone").await;

    // TheIntroDB's credits wait for the subtitles, and aren't shown unchecked;
    // those the other file's chapters name need no check.
    assert_eq!(kinds(&app, &admin, episodes[0], 1).await, ["intro"]);
    assert_eq!(kinds(&app, &admin, episodes[1], 2).await, ["intro", "credits"]);
    assert_eq!(analyzed(&app).await, 0, "looked at again if the check never ends");
}

#[tokio::test]
async fn an_intro_missing_from_what_plays_is_looked_for_before_the_credits_are_checked() {
    let (app, stand, transcoder, admin) = world_with(true, true).await;
    stand.no_intros.store(true, Ordering::SeqCst);
    let (_, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Stuck", "Subtitled"]).await;
    play(&app, &admin, episodes[1], "tv").await;
    for _ in 0..500 {
        if transcoder.fingerprints.load(Ordering::SeqCst) > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the audio waits for the other episode's credits");
}

#[tokio::test]
async fn a_season_waiting_for_a_transcode_lets_the_others_watched_go_first() {
    let (app, _, transcoder, admin) = world_with(false, true).await;
    let (_, waiting) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Subtitled"; 2]).await;
    let (_, other) = show_of(&app, &admin, "Other", TVDB_ID + 1, &["Chaptered"]).await;
    transcoder.transcoding.store(1, Ordering::SeqCst);
    play(&app, &admin, waiting[1], "tv").await;
    assert_eq!(kinds(&app, &admin, waiting[1], 1).await, ["intro"]);
    // Nothing of this one has to be read.
    play(&app, &admin, other[0], "phone").await;
    assert_eq!(kinds(&app, &admin, other[0], 2).await, ["intro", "credits"]);
    assert_eq!(kinds(&app, &admin, waiting[1], 1).await, ["intro"], "still to be checked");

    transcoder.transcoding.store(0, Ordering::SeqCst);
    assert_eq!(kinds(&app, &admin, waiting[1], 2).await, ["intro", "credits"]);
}

#[tokio::test]
async fn credits_are_checked_once_the_transcoder_is_back() {
    let (app, stand, transcoder, admin) = world_with(false, true).await;
    let (season, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Subtitled"; 2]).await;
    // Looked for again at once rather than 15 s later.
    transcoder.away.store(true, Ordering::SeqCst);
    app.state.transcoder.start();
    until("the transcoder is away", || !app.state.transcoder.is_available()).await;
    app.post(&format!("/api/items/{season}/analyze"), &admin, json!({})).await;
    until("TheIntroDB is asked", || stand.requests.lock().len() >= 2).await;
    // What needs no check is there; nothing is recorded unchecked.
    assert_eq!(kinds(&app, &admin, episodes[1], 1).await, ["intro"]);
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(analyzed(&app).await, 0);

    transcoder.away.store(false, Ordering::SeqCst);
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await);
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 2).await;
    assert_eq!(kinds(&app, &admin, episodes[0], 1).await, ["intro"]);
    assert_eq!(kinds(&app, &admin, episodes[1], 2).await, ["intro", "credits"]);
}

#[tokio::test]
async fn credits_are_checked_once_the_drive_is_back() {
    let (app, _, transcoder, admin) = world_with(false, true).await;
    transcoder.drive_away.store(true, Ordering::SeqCst);
    let (_, episodes) = show_of(&app, &admin, "Subtitled", TVDB_ID, &["Subtitled"; 2]).await;
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 2).await;
    // What needs no check is there.
    assert_eq!(kinds(&app, &admin, episodes[1], 1).await, ["intro"]);

    transcoder.drive_away.store(false, Ordering::SeqCst);
    app.state.markers.enqueue_all().await;
    assert_eq!(kinds(&app, &admin, episodes[1], 2).await, ["intro", "credits"]);
    assert_eq!(kinds(&app, &admin, episodes[0], 1).await, ["intro"]);
}

#[tokio::test]
async fn a_file_that_goes_away_doesnt_hold_its_season_back() {
    let (app, _, transcoder, admin) = world_with(true, false).await;
    show_of(&app, &admin, "Other", TVDB_ID, &["Other"; 2]).await;
    // Once their audio is compared, their pictures can't be read.
    transcoder.drive_away.store(true, Ordering::SeqCst);
    app.state.markers.enqueue_all().await;
    wait_analyzed(&app, 2).await;
    assert!(transcoder.read.load(Ordering::SeqCst) > 0);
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
async fn an_answer_newer_than_its_analysis_is_used() {
    let (app, _, admin) = world(false).await;
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    wait_analyzed(&app, 1).await;

    // An analysis asked again, then was put off before it stored anything.
    sqlx::query("UPDATE introdb_lookups SET status = 'found', credits_start_ms = ?, fetched_at = fetched_at + 1")
        .bind(CREDITS_START_MS)
        .execute(&app.state.db.write)
        .await
        .unwrap();
    app.state.markers.enqueue_all().await;
    assert_eq!(kinds(&app, &admin, episode, 1).await, ["credits"]);
}

#[tokio::test]
async fn what_it_answered_before_serves_while_it_is_down() {
    let (app, stand, admin) = world(true).await;
    let (_, episode) = only_episode(&app, &admin).await;
    app.post(&format!("/api/items/{episode}/analyze"), &admin, json!({})).await;
    assert_eq!(kinds(&app, &admin, episode, 2).await, ["intro", "credits"]);

    stand.down.store(true, Ordering::SeqCst);
    for sql in [
        "UPDATE introdb_lookups SET fetched_at = fetched_at - 31 * 24 * 60 * 60",
        "DELETE FROM markers",
        "DELETE FROM marker_analysis",
    ] {
        sqlx::query(sql).execute(&app.state.db.write).await.unwrap();
    }
    app.state.markers.enqueue_all().await;
    assert_eq!(kinds(&app, &admin, episode, 2).await, ["intro", "credits"]);
    assert_eq!(stand.requests.lock().len(), 2, "asked again first");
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

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..1000 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("not within 20 s: {what}");
}

/// Wait until the background worker recorded `count` analyses.
async fn wait_analyzed(app: &TestApp, count: i64) {
    for _ in 0..1000 {
        if analyzed(app).await >= count && app.state.markers.status().is_none() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("the worker did not analyze {count} files");
}

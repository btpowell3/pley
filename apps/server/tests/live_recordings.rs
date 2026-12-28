//! Recording Live TV (docs/API.md, "Recordings"): programs and series
//! scheduled from a stand-in provider's guide, recorded into Live TV's
//! recordings folder and played from Live TV alone (no list, search or
//! compatibility API shows them); conflicts, the tuners a recording holds,
//! stopping, restarts, free space, caps, and who sees, keeps and deletes
//! what; recording off until turned on, the recordings folder and the
//! libraries' kept apart, recordings kept so many days or so many of a
//! series, the most space they take, and room made for new ones.

use crate::common;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{Method, StatusCode, header};
use axum::response::IntoResponse;
use axum::routing::get;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use common::TestApp;

/// A program of the stand-in's guide.
#[derive(Clone, Default)]
struct Prog {
    /// `one`, `two` or `three`.
    channel: &'static str,
    /// From now, in seconds.
    start: i64,
    stop: i64,
    title: &'static str,
    subtitle: Option<&'static str>,
    /// XMLTV's `xmltv_ns`, `0.1.` for S01E02.
    numbers: Option<&'static str>,
    key: Option<&'static str>,
    new: bool,
    /// The guide has a picture of it.
    picture: bool,
}

#[derive(Default)]
struct Provider {
    open: AtomicUsize,
    /// The most open at once.
    peak: AtomicUsize,
    /// Streams refused: an HDHomeRun's tuners all in use.
    refused: AtomicUsize,
}

impl Provider {
    /// A stream opens: counted, and the most at once kept.
    fn opened(self: &Arc<Self>) -> Open {
        let now = self.open.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        Open(self.clone())
    }
}

/// MPEG-TS packets, for as long as they are read.
fn packets(open: Open) -> Body {
    Body::from_stream(futures::stream::unfold(open, |open| async move {
        tokio::time::sleep(Duration::from_millis(20)).await;
        let mut chunk = vec![0u8; 188 * 10];
        for packet in chunk.chunks_mut(188) {
            packet[0] = 0x47;
            packet[1] = 0x1f;
            packet[2] = 0xff;
            packet[3] = 0x10;
        }
        Some((Ok::<_, std::io::Error>(bytes::Bytes::from(chunk)), open))
    }))
}

struct Open(Arc<Provider>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.open.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Unix seconds as XMLTV's `YYYYMMDDHHMMSS` (UTC).
fn xmltv_time(t: i64) -> String {
    let days = t.div_euclid(86_400);
    let secs = t.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}{m:02}{d:02}{:02}{:02}{:02} +0000", secs / 3600, secs % 3600 / 60, secs % 60)
}

fn guide(programs: &[Prog], at: i64) -> String {
    guide_named(programs, at, ["One", "Two", "Three"])
}

/// The guide, its channels `one`, `two` and `three` named `names`.
fn guide_named(programs: &[Prog], at: i64, names: [&str; 3]) -> String {
    let mut xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tv>\
         <channel id=\"one\"><display-name>{}</display-name></channel>\
         <channel id=\"two\"><display-name>{}</display-name></channel>\
         <channel id=\"three\"><display-name>{}</display-name></channel>\n",
        names[0], names[1], names[2]
    );
    for p in programs {
        xml.push_str(&format!(
            "<programme channel=\"{}\" start=\"{}\" stop=\"{}\"><title>{}</title>",
            p.channel,
            xmltv_time(at + p.start),
            xmltv_time(at + p.stop),
            p.title
        ));
        if let Some(sub) = p.subtitle {
            xml.push_str(&format!("<sub-title>{sub}</sub-title>"));
        }
        if let Some(n) = p.numbers {
            xml.push_str(&format!("<episode-num system=\"xmltv_ns\">{n}</episode-num>"));
        }
        if let Some(k) = p.key {
            xml.push_str(&format!("<episode-num system=\"dd_progid\">{k}</episode-num>"));
        }
        if p.new {
            xml.push_str("<new/>");
        }
        if p.picture {
            xml.push_str("<icon src=\"BASE/picture.png\"/>");
        }
        xml.push_str("</programme>\n");
    }
    xml.push_str("</tv>");
    xml
}

/// A provider's guide, made as it's first read: its programs last seconds,
/// which a busy computer may take to start the server that reads it.
fn guide_route(make: impl Fn(i64) -> String + Send + Sync + 'static) -> axum::routing::MethodRouter<Arc<Provider>> {
    let guide = Arc::new((std::sync::OnceLock::new(), make));
    get(move || async move {
        let (made, make) = &*guide;
        ([(header::CONTENT_TYPE, "application/xml")], made.get_or_init(|| make(pley::util::now())).clone())
    })
}

/// The stand-in provider: three channels sending MPEG-TS packets for as
/// long as they are read, and a guide of `programs`.
async fn provider(programs: Vec<Prog>) -> (String, Arc<Provider>) {
    let counts = Arc::new(Provider::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let playlist = format!(
        "#EXTM3U url-tvg=\"{base}/guide.xml\"\n\
         #EXTINF:-1 tvg-id=\"one\" tvg-chno=\"1\",One\n{base}/live/1.ts\n\
         #EXTINF:-1 tvg-id=\"two\" tvg-chno=\"2\",Two\n{base}/live/2.ts\n\
         #EXTINF:-1 tvg-id=\"three\" tvg-chno=\"3\",Three\n{base}/live/3.ts\n"
    );
    let at = base.clone();
    // The same channels at new addresses, as after a new password or domain.
    let moved = playlist.replace("/live/", "/moved/");
    let stream = get(|State(counts): State<Arc<Provider>>, Path(_n): Path<String>| async move {
        ([(header::CONTENT_TYPE, "video/mp2t")], packets(counts.opened())).into_response()
    });
    let app = Router::new()
        .route("/picture.png", get(|| async { ([(header::CONTENT_TYPE, "image/png")], crate::live_tv::PNG) }))
        .route("/list.m3u", get(move || async move { playlist }))
        .route("/moved.m3u", get(move || async move { moved }))
        .route("/guide.xml", guide_route(move |now| guide(&programs, now).replace("BASE", &at)))
        .route("/live/{n}", stream.clone())
        .route("/moved/{n}", stream)
        .with_state(counts.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, counts)
}

/// A server with the provider as a source of `connections`, recording on
/// (no free space asked for), and its recorder running.
struct Dvr {
    app: TestApp,
    admin: String,
    /// Channels One, Two and Three.
    channels: [i64; 3],
    recorder: CancellationToken,
}

async fn dvr(programs: Vec<Prog>, connections: i64) -> (Dvr, Arc<Provider>) {
    let (base, provider) = provider(programs).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let added = app
        .post(
            "/api/live/sources",
            &admin,
            json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": connections}),
        )
        .await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let recorder = turn_on(&app, &admin).await;
    let listed = app.get("/api/live/channels", &admin).await.body;
    let id = |i: usize| listed[i]["id"].as_i64().unwrap();
    let channels = [id(0), id(1), id(2)];
    (Dvr { app, admin, channels, recorder }, provider)
}

/// Turns recording on (no free space asked for) and starts the recorder.
async fn turn_on(app: &TestApp, admin: &str) -> CancellationToken {
    let mut settings = app.get("/api/live/settings", admin).await.body;
    assert_eq!(settings["recording_enabled"], false, "recording is off until turned on");
    settings["recording_enabled"] = json!(true);
    settings["recordings_min_free_auto"] = json!(false);
    settings["recordings_min_free_gb"] = json!(0);
    let saved = app.put("/api/live/settings", admin, settings).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let recorder = app.state.stopping.child_token();
    app.state.live.start_recordings(recorder.clone());
    recorder
}

/// Pley's own recordings folder, in its data folder.
fn recordings(d: &Dvr) -> std::path::PathBuf {
    d.app.state.config.data_dir.join("recordings")
}

async fn wait_until_read(app: &TestApp, admin: &str) {
    for _ in 0..100 {
        let sources = app.get("/api/live/sources", admin).await.body;
        let read = |s: &Value| s["guide_at"].is_i64() && !s["refreshing"].as_bool().unwrap_or(true);
        if sources.as_array().is_some_and(|all| !all.is_empty() && all.iter().all(read)) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the source wasn't read");
}

/// The guide from `back` seconds ago for `hours`.
async fn guide_from(d: &Dvr, back: i64, hours: i64) -> Value {
    let at = pley::util::now();
    let guide = d.app.get(&format!("/api/live/guide?from={}&to={}", at - back, at + hours * 3600), &d.admin).await;
    assert_eq!(guide.status, StatusCode::OK, "{:?}", guide.body);
    guide.body
}

/// The guide's start of the first program on `channel` titled `title`.
async fn start_of(d: &Dvr, channel: i64, title: &str) -> i64 {
    let guide = guide_from(d, 600, 12).await;
    guide["programs"][channel.to_string()]
        .as_array()
        .unwrap_or_else(|| panic!("no programs for {channel}: {guide:?}"))
        .iter()
        .find(|p| p["title"] == title)
        .unwrap_or_else(|| panic!("no {title}"))["start"]
        .as_i64()
        .unwrap()
}

/// Polls `token`'s recordings until `done` says, for at most `secs`.
async fn wait_for(app: &TestApp, token: &str, secs: u64, done: impl Fn(&Value) -> bool) -> Value {
    let mut last = Value::Null;
    for _ in 0..secs * 10 {
        last = app.get("/api/live/recordings", token).await.body;
        if done(&last) {
            return last;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("not as expected in time: {last:#}");
}

fn find(list: &Value, id: i64) -> &Value {
    list.as_array().unwrap().iter().find(|r| r["id"] == id).unwrap_or(&Value::Null)
}

fn state_of(list: &Value, id: i64) -> &str {
    find(list, id)["state"].as_str().unwrap_or("")
}

async fn record(d: &Dvr, token: &str, channel: i64, start: i64) -> Value {
    let body = json!({"channel_id": channel, "start": start, "padding_before": 0, "padding_after": 0});
    let r = d.app.post("/api/live/recordings", token, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body
}

#[tokio::test]
async fn a_scheduled_recording_records_and_plays_from_live_tv_alone() {
    let soon = Prog {
        channel: "one",
        start: 8,
        stop: 12,
        title: "The Show",
        subtitle: Some("Pilot: Part 1"),
        numbers: Some("0.1."),
        picture: true,
        ..Prog::default()
    };
    let (d, _) = dvr(vec![soon], 2).await;
    let start = start_of(&d, d.channels[0], "The Show").await;
    let made = record(&d, &d.admin, d.channels[0], start).await;
    assert_eq!((made["state"].as_str(), made["mine"].as_bool()), (Some("scheduled"), Some(true)), "{made}");
    let id = made["id"].as_i64().unwrap();
    // The guide marks it.
    let guide = guide_from(&d, 60, 1).await;
    assert_eq!(guide["programs"][d.channels[0].to_string()][0]["recording"], "scheduled");

    wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "recording").await;
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done").await;
    let done = find(&list, id);
    assert!(done["bytes"].as_i64().unwrap() > 188 * 10, "{done}");
    assert_eq!(done["reason"], Value::Null, "{done}");
    let file = recordings(&d).join("The Show/Season 01/The Show - S01E02 - Pilot Part 1.ts");
    let bytes = std::fs::read(&file).unwrap_or_else(|e| panic!("{file:?}: {e}"));
    assert!(bytes.len() as i64 == done["bytes"].as_i64().unwrap() && bytes[0] == 0x47);
    let work = recordings(&d).join(".pley-recordings");
    assert_eq!(std::fs::read_dir(&work).map_or(0, |d| d.count()), 0, "nothing is left in the work folder");
    // Kept relative to the data folder, so it moves with it.
    let (root, path): (String, String) = sqlx::query_as("SELECT root, path FROM live_recordings WHERE id = ?")
        .bind(id)
        .fetch_one(&d.app.state.db.read)
        .await
        .unwrap();
    assert_eq!(
        (root.as_str(), path.as_str()),
        ("recordings", "The Show/Season 01/The Show - S01E02 - Pilot Part 1.ts")
    );
    // Its item plays, with its place and watched said in the list.
    let list = wait_for(&d.app, &d.admin, 20, |l| find(l, id)["item_id"].is_i64()).await;
    let item = find(&list, id)["item_id"].as_i64().unwrap();
    assert_eq!(find(&list, id)["watched"], false);
    let opened = d.app.get(&format!("/api/items/{item}"), &d.admin).await;
    assert_eq!(opened.status, StatusCode::OK, "{:?}", opened.body);
    assert_eq!(opened.body["title"], "The Show – Pilot: Part 1");
    assert_eq!(opened.body["live_recording"], true, "it has no page among the libraries' titles");
    // Apps group it with its show, and show the guide's picture of it.
    assert_eq!((find(&list, id)["film"].as_bool(), find(&list, id)["group"].as_str()), (Some(false), Some("theshow")));
    let picture = d.app.get(&format!("/api/items/{item}/images/thumb"), &d.admin).await;
    assert_eq!((picture.status, picture.bytes.as_slice()), (StatusCode::OK, crate::live_tv::PNG));
    let watched = d.app.post(&format!("/api/items/{item}/watched"), &d.admin, json!({})).await;
    assert_eq!(watched.status, StatusCode::NO_CONTENT, "{:?}", watched.body);
    assert_eq!(find(&d.app.get("/api/live/recordings", &d.admin).await.body, id)["watched"], true);

    // Nothing else shows it: no library, search, list or compatibility API.
    let libraries = d.app.get("/api/libraries", &d.admin).await.body;
    assert_eq!(libraries.as_array().map(Vec::len), Some(0), "{libraries}");
    // Nor a library's cover, which is drawn from its titles' pictures.
    let hidden = pley::library::recordings_library(&d.app.state.db).await.unwrap();
    for cover in ["images/cover", "artwork/cover"] {
        let cover = d.app.get(&format!("/api/libraries/{hidden}/{cover}"), &d.admin).await;
        assert_eq!(cover.status, StatusCode::NOT_FOUND, "{:?}", cover.body);
    }
    // Nor may it be deleted as one, with every recording's item.
    let removed = d.app.delete(&format!("/api/libraries/{hidden}"), &d.admin).await;
    assert_eq!(removed.status, StatusCode::NOT_FOUND, "{:?}", removed.body);
    let counts = &d.app.get("/api/system", &d.admin).await.body["counts"];
    assert_eq!((&counts["movies"], &counts["files"]), (&json!(0), &json!(0)), "{counts}");
    let upload = format!("/api/libraries/{hidden}/artwork/cover/upload");
    let uploaded = d.app.send_body(Method::POST, &upload, &d.admin, "image/png", crate::live_tv::PNG.to_vec()).await;
    assert_eq!(uploaded.status, StatusCode::NOT_FOUND, "{:?}", uploaded.body);
    assert_eq!(d.app.get("/api/search?q=pilot", &d.admin).await.body["items"], json!([]));
    assert_eq!(d.app.get(&format!("/api/items/{item}/children"), &d.admin).await.status, StatusCode::NOT_FOUND);
    let plex = d.app.plex_token(&d.admin).await;
    let found = d.app.plex_json("/hubs/search?query=show", &plex).await;
    assert!(!found.to_string().contains("The Show"), "{found}");
    assert_eq!(
        d.app.plex(Method::GET, &format!("/library/metadata/{item}"), &plex, &[]).await.status,
        StatusCode::NOT_FOUND
    );
    let jf = d.app.jellyfin_token(&d.admin).await;
    let found = d.app.jf_json("/Items?SearchTerm=show&Recursive=true", &jf).await;
    assert!(!found.to_string().contains("The Show"), "{found}");
    // Nor is it scanned with the libraries, which would take it for gone.
    let manager = d.app.compatibility_token(&d.admin, "manage").await;
    let folders = d.app.jf_json("/Library/MediaFolders", &manager).await;
    assert_eq!(folders["TotalRecordCount"], 0, "{folders}");
    let changed = json!({"Updates": [{"Path": file, "UpdateType": "Modified"}]});
    for (uri, body) in [("/Library/Refresh", None), ("/Library/Media/Updated", Some(changed))] {
        let scan = d.app.jf_raw(Method::POST, uri, &[("x-emby-token", &manager)], body).await;
        assert_eq!(scan.status, StatusCode::NO_CONTENT, "{uri}: {:?}", scan.body);
    }
    d.app.wait_for_scans().await;
    assert_eq!(d.app.get(&format!("/api/items/{item}"), &d.admin).await.status, StatusCode::OK);
    assert!(file.is_file());
    d.recorder.cancel();
}

#[tokio::test]
async fn a_series_records_its_new_airings_once_each() {
    let at = |channel, start, key: Option<&'static str>, numbers, new| Prog {
        channel,
        start,
        stop: start + 1800,
        title: "Quiz Night",
        key,
        numbers,
        new,
        ..Prog::default()
    };
    let programs = vec![
        at("one", 3600, Some("EP00000001.0001"), Some("0.0."), true),
        // A rerun.
        at("one", 7200, Some("EP00000001.0002"), Some("0.1."), false),
        // The first again on another channel, and by its numbers alone.
        at("two", 3600 * 3, Some("EP00000001.0001"), Some("0.0."), true),
        at("two", 3600 * 4, None, Some("0.0."), true),
        at("one", 3600 * 5, Some("EP00000001.0003"), Some("0.2."), true),
        // Another title.
        Prog { title: "Other", ..at("three", 3600, None, None, true) },
    ];
    let (d, _) = dvr(programs, 2).await;
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "quiz night"})).await;
    assert_eq!(rule.status, StatusCode::CREATED, "{:?}", rule.body);
    assert_eq!(rule.body["new_only"], true, "new only by default");
    assert_eq!((rule.body["padding_before"].as_i64(), rule.body["padding_after"].as_i64()), (Some(60), Some(180)));
    wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() >= 2).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    let got: Vec<(i64, Option<i64>)> =
        list.as_array().unwrap().iter().map(|r| (r["channel_id"].as_i64().unwrap(), r["episode"].as_i64())).collect();
    assert_eq!(got, [(d.channels[0], Some(1)), (d.channels[0], Some(3))], "{list:#}");
    assert!(list.as_array().unwrap().iter().all(|r| r["series"] == true && r["state"] == "scheduled"));
    // The guide marks the series' programs.
    let guide = guide_from(&d, 0, 12).await;
    let on_one = guide["programs"][d.channels[0].to_string()].as_array().unwrap();
    assert!(on_one.iter().all(|p| p["series_rule"] == true), "{on_one:?}");
    assert_eq!(on_one[0]["recording"], "scheduled");
    assert_eq!(on_one[1]["recording"], Value::Null, "a rerun");

    // An episode canceled stays canceled, at its other airings too; the
    // series' end cancels the rest.
    let first = list[0]["id"].as_i64().unwrap();
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{first}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    d.app.state.live.recordings_changed();
    tokio::time::sleep(Duration::from_millis(800)).await;
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!(list.as_array().unwrap().len(), 1, "{list:#}");
    let rule_id = rule.body["id"].as_i64().unwrap();
    let rules = d.app.get("/api/live/rules", &d.admin).await.body;
    assert_eq!(rules[0]["scheduled"], 1, "{rules}");
    let changed = d.app.put(&format!("/api/live/rules/{rule_id}"), &d.admin, json!({"new_only": false})).await;
    assert_eq!(changed.body["new_only"], false);
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 2).await;
    assert!(list.as_array().unwrap().iter().any(|r| r["episode"] == 2), "the rerun, now: {list:#}");
    assert_eq!(d.app.delete(&format!("/api/live/rules/{rule_id}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().is_empty()).await;
    // Asked for again, the series records what it did, the episode canceled aside.
    let again = d.app.post("/api/live/rules", &d.admin, json!({"title": "Quiz Night", "new_only": false})).await;
    assert_eq!(again.status, StatusCode::CREATED, "{:?}", again.body);
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 2).await;
    let episodes: Vec<i64> = list.as_array().unwrap().iter().filter_map(|r| r["episode"].as_i64()).collect();
    assert_eq!(episodes, [2, 3], "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn recordings_beyond_the_connections_are_conflicts() {
    let programs = vec![
        Prog { channel: "one", start: 3600, stop: 7200, title: "First", ..Prog::default() },
        Prog { channel: "two", start: 3600, stop: 7200, title: "Second", ..Prog::default() },
        Prog { channel: "three", start: 7200, stop: 9000, title: "Later", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 1).await;
    let first = record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], "First").await).await;
    let second = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "Second").await).await;
    let later = record(&d, &d.admin, d.channels[2], start_of(&d, d.channels[2], "Later").await).await;
    let (first, second, later) =
        (first["id"].as_i64().unwrap(), second["id"].as_i64().unwrap(), later["id"].as_i64().unwrap());
    let list = wait_for(&d.app, &d.admin, 10, |l| find(l, second)["conflict"] == true).await;
    assert_eq!(find(&list, first)["conflict"], false, "the first asked for keeps the connection");
    assert_eq!(find(&list, later)["conflict"], false, "after the others");
    let guide = guide_from(&d, 0, 4).await;
    assert_eq!(guide["programs"][d.channels[1].to_string()][0]["recording"], "conflict");
    // The first canceled, the second has the connection.
    d.app.delete(&format!("/api/live/recordings/{first}"), &d.admin).await;
    wait_for(&d.app, &d.admin, 10, |l| find(l, second)["conflict"] == false && find(l, first).is_null()).await;
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recordings_connection_isnt_taken_by_a_viewer_and_an_administrator_stops_it() {
    let programs = vec![Prog { channel: "one", start: -60, stop: 600, title: "Now On", ..Prog::default() }];
    let (d, provider) = dvr(programs, 1).await;
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let now = d.app.post("/api/live/recordings", &d.admin, json!({"channel_id": d.channels[0], "now": true})).await;
    assert_eq!(now.status, StatusCode::CREATED, "{:?}", now.body);
    let id = now.body["id"].as_i64().unwrap();
    wait_for(&d.app, &d.admin, 10, |l| state_of(l, id) == "recording").await;
    // Recording, it tunes the channel.
    for _ in 0..50 {
        if provider.open.load(Ordering::SeqCst) == 1 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(provider.open.load(Ordering::SeqCst), 1);

    // Neither Bob nor the administrator gets the connection for another channel.
    for (token, client) in [(&bob, "tv"), (&d.admin, "pc")] {
        let refused = d
            .app
            .post(&format!("/api/live/channels/{}/watch", d.channels[1]), token, json!({"client_id": client}))
            .await;
        assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
        let held = &refused.body["connections"][0];
        assert_eq!((held["recording"].as_bool(), held["can_take_over"].as_bool()), (Some(true), Some(false)), "{held}");
        let taken = d
            .app
            .post(
                &format!("/api/live/channels/{}/watch", d.channels[1]),
                token,
                json!({"client_id": client, "take_over": d.channels[0]}),
            )
            .await;
        assert_eq!(taken.status, StatusCode::FORBIDDEN, "{:?}", taken.body);
    }
    // Watching the channel recorded shares its connection.
    let joined =
        d.app.post(&format!("/api/live/channels/{}/watch", d.channels[0]), &bob, json!({"client_id": "tv"})).await;
    assert_eq!(joined.status, StatusCode::OK, "{:?}", joined.body);
    let tuners = d.app.get("/api/live/tuners", &d.admin).await.body;
    assert_eq!(tuners[0]["recordings"], 1, "{tuners}");

    // Bob may not delete it, nor see it.
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{id}"), &bob).await.status, StatusCode::NOT_FOUND);
    tokio::time::sleep(Duration::from_secs(2)).await;
    // An administrator stops the connection: the recording ends with what it has.
    let stopped = d.app.delete(&format!("/api/live/tuners/{}", d.channels[0]), &d.admin).await;
    assert!(stopped.status.is_success(), "{:?}", stopped.body);
    let list = wait_for(&d.app, &d.admin, 10, |l| state_of(l, id) == "done").await;
    assert_eq!(find(&list, id)["reason"], "stopped", "{list:#}");
    assert!(recordings(&d).join("Now On").read_dir().unwrap().count() == 1);
    d.recorder.cancel();
}

#[tokio::test]
async fn a_restart_mid_recording_records_the_rest() {
    let programs = vec![Prog { channel: "two", start: -5, stop: 8, title: "Long", ..Prog::default() }];
    let (mut d, _) = dvr(programs, 2).await;
    let now = d
        .app
        .post("/api/live/recordings", &d.admin, json!({"channel_id": d.channels[1], "now": true, "padding_after": 0}))
        .await;
    let id = now.body["id"].as_i64().unwrap();
    wait_for(&d.app, &d.admin, 10, |l| state_of(l, id) == "recording").await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    // The server stops: the recording keeps its file and its state.
    d.app.state.live.stop_recordings().await;
    // Named for its recording and the name made as it started.
    let token: String = sqlx::query_scalar("SELECT work_name FROM live_recordings WHERE id = ?")
        .bind(id)
        .fetch_one(&d.app.state.db.read)
        .await
        .unwrap();
    let temp = recordings(&d).join(format!(".pley-recordings/{id}-{token}.ts"));
    let before = std::fs::metadata(&temp).unwrap().len();
    assert!(before > 0);
    let row: String = sqlx::query_scalar("SELECT state FROM live_recordings WHERE id = ?")
        .bind(id)
        .fetch_one(&d.app.state.db.read)
        .await
        .unwrap();
    assert_eq!(row, "recording");
    // The power went as it wrote a packet: what comes after isn't put out of place by it.
    std::fs::File::options().write(true).open(&temp).unwrap().set_len(before - 100).unwrap();
    d.app.restart().await;
    d.app.state.live.start_recordings(d.app.state.stopping.child_token());
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done").await;
    let done = find(&list, id);
    assert_eq!(done["reason"], "interrupted", "{done}");
    assert!(done["bytes"].as_u64().unwrap() > before + 188 * 10 * 10, "the rest was added: {done} after {before}");
    assert!(!temp.exists());
    let file = std::fs::read(file_of(&d, id).await).unwrap();
    assert!(file.len() % 188 == 0 && file.chunks(188).all(|packet| packet[0] == 0x47), "whole packets, end to end");
}

#[tokio::test]
async fn a_recording_with_too_little_free_space_fails() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 60, title: "Big", ..Prog::default() }];
    let (d, _) = dvr(programs, 2).await;
    let mut settings = d.app.get("/api/live/settings", &d.admin).await.body;
    settings["recordings_min_free_auto"] = json!(false);
    settings["recordings_min_free_gb"] = json!(100_000);
    assert_eq!(d.app.put("/api/live/settings", &d.admin, settings).await.status, StatusCode::OK);
    let now = d.app.post("/api/live/recordings", &d.admin, json!({"channel_id": d.channels[0], "now": true})).await;
    let id = now.body["id"].as_i64().unwrap();
    let list = wait_for(&d.app, &d.admin, 10, |l| state_of(l, id) == "failed").await;
    assert_eq!(find(&list, id)["reason"], "disk_full");
    d.recorder.cancel();
}

#[tokio::test]
async fn an_account_schedules_so_many_recordings_and_series() {
    let programs: Vec<Prog> = (0..201)
        .map(|i| Prog {
            channel: "three",
            start: 3600 + i * 60,
            stop: 3660 + i * 60,
            title: "Minute",
            ..Prog::default()
        })
        .collect();
    let (d, _) = dvr(programs, 2).await;
    let guide = guide_from(&d, 0, 6).await;
    let starts: Vec<i64> = guide["programs"][d.channels[2].to_string()]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| p["start"].as_i64().unwrap())
        .collect();
    assert_eq!(starts.len(), 201);
    for start in &starts[..200] {
        record(&d, &d.admin, d.channels[2], *start).await;
    }
    let refused =
        d.app.post("/api/live/recordings", &d.admin, json!({"channel_id": d.channels[2], "start": starts[200]})).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::CONFLICT, Some("too_many_recordings")));
    for i in 0..500 {
        let r = d.app.post("/api/live/rules", &d.admin, json!({"title": format!("Series {i}")})).await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    }
    let refused = d.app.post("/api/live/rules", &d.admin, json!({"title": "One more"})).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::CONFLICT, Some("too_many_series")));
    // The same title again changes the series there.
    let again = d.app.post("/api/live/rules", &d.admin, json!({"title": "SERIES 7", "new_only": false})).await;
    assert_eq!((again.status, again.body["new_only"].as_bool()), (StatusCode::CREATED, Some(false)));
    // Bounded input.
    for bad in [json!({"title": "x".repeat(301)}), json!({"title": "?!"}), json!({"title": "A", "padding_after": 3601})]
    {
        assert_eq!(d.app.post("/api/live/rules", &d.admin, bad).await.status, StatusCode::BAD_REQUEST);
    }
    d.recorder.cancel();
}

#[tokio::test]
async fn recording_is_for_administrators_unless_opened_and_recordings_are_shared_as_set() {
    let programs = vec![
        Prog { channel: "one", start: 3600, stop: 7200, title: "Shared", ..Prog::default() },
        Prog { channel: "two", start: 3600, stop: 7200, title: "Mine", ..Prog::default() },
        Prog { channel: "three", start: -5, stop: 15, title: "Short", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 3).await;
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let (carol, _) = d.app.user(&d.admin, "carol", json!({})).await;
    let shared_start = start_of(&d, d.channels[0], "Shared").await;
    let body = json!({"channel_id": d.channels[0], "start": shared_start});
    let refused = d.app.post("/api/live/recordings", &bob, body.clone()).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::FORBIDDEN, Some("no_recording_access")));
    let refused = d.app.post("/api/live/rules", &bob, json!({"title": "Shared"})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    assert_eq!(d.app.get("/api/live", &bob).await.body["can_record"], false);
    assert_eq!(d.app.get("/api/live", &d.admin).await.body["can_record"], true);

    let mut settings = d.app.get("/api/live/settings", &d.admin).await.body;
    assert_eq!(settings["recording"], "admins", "administrators by default");
    settings["recording"] = json!("everyone");
    d.app.put("/api/live/settings", &d.admin, settings).await;
    assert_eq!(d.app.get("/api/live", &bob).await.body["can_record"], true);
    let bobs = d.app.post("/api/live/recordings", &bob, body.clone()).await;
    assert_eq!(bobs.status, StatusCode::CREATED, "{:?}", bobs.body);
    let shared = bobs.body["id"].as_i64().unwrap();
    assert!(bobs.body.get("owners").is_none(), "owners are for administrators");
    let carols = record(&d, &carol, d.channels[1], start_of(&d, d.channels[1], "Mine").await).await;
    let mine = carols["id"].as_i64().unwrap();

    // Each sees their own; administrators see everyone's, with who asked.
    let ids = |l: &Value| l.as_array().unwrap().iter().map(|r| r["id"].as_i64().unwrap()).collect::<Vec<_>>();
    assert_eq!(ids(&d.app.get("/api/live/recordings", &bob).await.body), [shared]);
    assert_eq!(ids(&d.app.get("/api/live/recordings", &carol).await.body), [mine]);
    let all = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!(find(&all, shared)["owners"][0]["username"], "bob", "{all:#}");
    assert_eq!(find(&all, shared)["mine"], false);
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{mine}"), &bob).await.status, StatusCode::NOT_FOUND);

    // Carol asks for Bob's too: one recording, both see it.
    let again = d.app.post("/api/live/recordings", &carol, body).await;
    assert_eq!(again.body["id"], shared);
    assert_eq!(ids(&d.app.get("/api/live/recordings", &carol).await.body).len(), 2);
    // Bob cancels his: Carol's goes on.
    d.app.delete(&format!("/api/live/recordings/{shared}"), &bob).await;
    assert!(ids(&d.app.get("/api/live/recordings", &bob).await.body).is_empty());
    assert_eq!(state_of(&d.app.get("/api/live/recordings", &carol).await.body, shared), "scheduled");

    // A recording done: seen by those the settings share it with.
    let short = d
        .app
        .post("/api/live/recordings", &bob, json!({"channel_id": d.channels[2], "now": true, "padding_after": 0}))
        .await;
    let short = short.body["id"].as_i64().unwrap();
    let list = wait_for(&d.app, &bob, 40, |l| state_of(l, short) == "done" && find(l, short)["item_id"].is_i64()).await;
    let item = find(&list, short)["item_id"].as_i64().unwrap();
    let folder = recordings(&d).join("Short");
    assert_eq!(folder.read_dir().unwrap().count(), 1);
    let opens = |token: &str| {
        let uri = format!("/api/items/{item}");
        let token = token.to_owned();
        let app = &d.app;
        async move { app.get(&uri, &token).await.status }
    };
    // Home's by default: Bob and Carol aren't in Home, so only Bob sees it.
    assert_eq!(d.app.get("/api/live/settings", &d.admin).await.body["recordings_seen_by"], "home");
    sqlx::query("UPDATE users SET home = 0 WHERE username IN ('bob', 'carol')")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    assert!(!ids(&d.app.get("/api/live/recordings", &carol).await.body).contains(&short));
    assert_eq!((opens(&bob).await, opens(&carol).await), (StatusCode::OK, StatusCode::NOT_FOUND));
    // In Home together: Carol sees Bob's.
    sqlx::query("UPDATE users SET home = 1 WHERE username IN ('bob', 'carol')")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    assert!(ids(&d.app.get("/api/live/recordings", &carol).await.body).contains(&short));
    assert_eq!(opens(&carol).await, StatusCode::OK);
    // Only who asked for them: Carol no longer does.
    set(&d, json!({"recordings_seen_by": "owners"})).await;
    assert_eq!(opens(&carol).await, StatusCode::NOT_FOUND);
    // Everyone: she sees it, can't delete it, and keeping it makes it hers.
    set(&d, json!({"recordings_seen_by": "everyone"})).await;
    assert_eq!(opens(&carol).await, StatusCode::OK);
    let refused = d.app.delete(&format!("/api/live/recordings/{short}"), &carol).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::FORBIDDEN, Some("not_yours")));
    let kept = d.app.put(&format!("/api/live/recordings/{short}"), &carol, json!({"keep": true})).await;
    assert_eq!((kept.status, kept.body["mine"].as_bool()), (StatusCode::OK, Some(true)), "{:?}", kept.body);
    // Bob lets it go: Carol still has it, and its file.
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{short}"), &bob).await.status, StatusCode::NO_CONTENT);
    assert_eq!(folder.read_dir().unwrap().count(), 1);
    assert_eq!(state_of(&d.app.get("/api/live/recordings", &carol).await.body, short), "done");
    // Carol, the last, lets it go: it's deleted, off every list, and
    // remembered, so a series doesn't record it again.
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{short}"), &carol).await.status, StatusCode::NO_CONTENT);
    assert_eq!(folder.read_dir().unwrap().count(), 0);
    assert_eq!(opens(&d.admin).await, StatusCode::NOT_FOUND, "its item went with it");
    assert_eq!(find(&d.app.get("/api/live/recordings", &d.admin).await.body, short), &Value::Null);
    let list = d.app.get("/api/live/recordings?state=deleted", &d.admin).await.body;
    assert_eq!((state_of(&list, short), find(&list, short)["reason"].as_str()), ("deleted", Some("removed")));
    d.recorder.cancel();
}

#[tokio::test]
async fn recordings_of_someone_who_may_no_longer_record_dont_take_a_tuner() {
    let programs = vec![Prog { channel: "one", start: 6, stop: 30, title: "Revoked", ..Prog::default() }];
    let (d, provider) = dvr(programs, 1).await;
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let mut settings = d.app.get("/api/live/settings", &d.admin).await.body;
    settings["recording"] = json!("everyone");
    d.app.put("/api/live/settings", &d.admin, settings.clone()).await;
    let made = record(&d, &bob, d.channels[0], start_of(&d, d.channels[0], "Revoked").await).await;
    let id = made["id"].as_i64().unwrap();
    // Recording is for administrators again before it starts.
    settings["recording"] = json!("admins");
    d.app.put("/api/live/settings", &d.admin, settings).await;
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "failed").await;
    assert_eq!(find(&list, id)["reason"], "stopped", "{list:#}");
    assert_eq!(provider.open.load(Ordering::SeqCst), 0, "no tuner was held for it");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recording_in_conflict_leaves_the_tuner_to_the_one_placed_before_it() {
    let programs = vec![
        Prog { channel: "one", start: 8, stop: 16, title: "First", ..Prog::default() },
        // Sooner, but asked for after: over before the first is.
        Prog { channel: "two", start: 5, stop: 12, title: "Second", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 1).await;
    let first = record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], "First").await).await;
    // Asked for a second later (times are in seconds).
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let second = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "Second").await).await;
    let (first, second) = (first["id"].as_i64().unwrap(), second["id"].as_i64().unwrap());
    wait_for(&d.app, &d.admin, 10, |l| find(l, second)["conflict"] == true).await;
    let list =
        wait_for(&d.app, &d.admin, 25, |l| state_of(l, first) == "done" && state_of(l, second) == "failed").await;
    assert_eq!(find(&list, first)["reason"], Value::Null, "recorded whole: {list:#}");
    assert_eq!(find(&list, second)["reason"], "no_tuner", "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn libraries_and_the_recordings_folder_stay_apart() {
    let (d, _) = dvr(Vec::new(), 1).await;
    let media = d.app.media.path().to_path_buf();
    let library = d.app.library(&d.admin, "TV", "shows", "tv").await;
    // A recordings folder in a library's folder, or holding one, is refused.
    let inside = media.join("tv/Recordings");
    let found = d.app.post("/api/live/settings/recordings/check", &d.admin, json!({"path": inside})).await;
    assert_eq!(found.body["problem"], "library_folder", "{:?}", found.body);
    let mut settings = d.app.get("/api/live/settings", &d.admin).await.body;
    settings["recordings_folder"] = json!(media);
    let refused = d.app.put("/api/live/settings", &d.admin, settings).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::CONFLICT, Some("recordings_folder")));
    // A library over the recordings folder, made or changed, is refused.
    let dvr = media.join("dvr");
    set(&d, json!({"recordings_folder": dvr})).await;
    assert!(dvr.is_dir(), "made when saved");
    let made = d.app.post("/api/libraries", &d.admin, json!({"name": "All", "kind": "movies", "paths": [media]})).await;
    assert_eq!((made.status, made.body["code"].as_str()), (StatusCode::CONFLICT, Some("recordings_folder")));
    std::fs::create_dir(dvr.join("Films")).unwrap();
    let url = format!("/api/libraries/{library}");
    let changed = d.app.patch(&url, &d.admin, json!({"name": "Series", "paths": [dvr.join("Films")]})).await;
    assert_eq!((changed.status, changed.body["code"].as_str()), (StatusCode::CONFLICT, Some("recordings_folder")));
    assert_eq!(d.app.get(&url, &d.admin).await.body["name"], "TV", "nothing of a refused change is saved");
    // A folder recordings were written in before the setting changed still
    // holds them: a library isn't made over it either.
    sqlx::query(
        "INSERT INTO live_recordings (channel_name, title, title_key, start, stop, padding_before, padding_after, \
         state, root, path, created_at) VALUES ('One', 'Old', 'old', 0, 60, 0, 0, 'done', ?, 'Old/Old.ts', 0)",
    )
    .bind(dvr.to_string_lossy().into_owned())
    .execute(&d.app.state.db.write)
    .await
    .unwrap();
    let elsewhere = media.join("dvr2");
    set(&d, json!({"recordings_folder": elsewhere})).await;
    let over_old =
        d.app.post("/api/libraries", &d.admin, json!({"name": "Old", "kind": "movies", "paths": [dvr]})).await;
    assert_eq!((over_old.status, over_old.body["code"].as_str()), (StatusCode::CONFLICT, Some("recordings_folder")));
    // Its disk away later: the other settings still save.
    std::fs::rename(&elsewhere, media.join("dvr-away")).unwrap();
    set(&d, json!({"recording": "everyone"})).await;
    d.recorder.cancel();
}

#[tokio::test]
async fn programs_read_before_the_update_get_their_titles_folded() {
    let programs: Vec<Prog> = (0..2500)
        .map(|i| Prog { channel: "one", start: i * 60, stop: i * 60 + 60, title: "Quiz Night!", ..Prog::default() })
        .collect();
    let (d, _) = dvr(programs, 1).await;
    d.recorder.cancel();
    let db = &d.app.state.db;
    let unfolded = sqlx::query("UPDATE live_programs SET title_key = NULL").execute(&db.write).await.unwrap();
    assert!(unfolded.rows_affected() > 2000, "more than a batch");
    let recorder = d.app.state.stopping.child_token();
    d.app.state.live.start_recordings(recorder.clone());
    for _ in 0..100 {
        let left: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM live_programs WHERE title_key IS NULL")
            .fetch_one(&db.read)
            .await
            .unwrap();
        if left == 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let keys: Vec<String> = sqlx::query_scalar("SELECT DISTINCT IFNULL(title_key, '-') FROM live_programs")
        .fetch_all(&db.read)
        .await
        .unwrap();
    assert_eq!(keys, ["quiznight"]);
    recorder.cancel();
}

/// Sets Live TV's settings `changes` as an administrator.
async fn set(d: &Dvr, changes: Value) {
    let mut settings = d.app.get("/api/live/settings", &d.admin).await.body;
    for (key, value) in changes.as_object().unwrap() {
        settings[key] = value.clone();
    }
    let saved = d.app.put("/api/live/settings", &d.admin, settings).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
}

/// The file of recording `id`, done: below the folder it was written in,
/// kept relative to the data folder when it's in it.
async fn file_of(d: &Dvr, id: i64) -> std::path::PathBuf {
    let (root, path): (String, String) = sqlx::query_as("SELECT root, path FROM live_recordings WHERE id = ?")
        .bind(id)
        .fetch_one(&d.app.state.db.read)
        .await
        .unwrap();
    d.app.state.config.data_dir.join(root).join(path)
}

/// Makes the file of recording `id`, done, `size` long (sparse: it takes no
/// disk), as though it had been recorded so.
async fn grow(d: &Dvr, id: i64, size: i64) {
    let file = file_of(d, id).await;
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(size as u64).unwrap();
    sqlx::query("UPDATE live_recordings SET file_size = ?, file_print = ? WHERE id = ?")
        .bind(size)
        .bind(pley::store::fingerprint(&file).unwrap())
        .bind(id)
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    // A look over the files between the two took it for another file, and
    // the recording for missing: the next one finds it again.
    tokio::time::sleep(Duration::from_secs(1)).await;
    set(d, json!({})).await;
    wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done").await;
}

#[tokio::test]
async fn recording_is_off_until_an_administrator_turns_it_on() {
    let programs = vec![Prog { channel: "one", start: 3600, stop: 7200, title: "Later", ..Prog::default() }];
    let (d, _) = dvr(programs, 2).await;
    set(&d, json!({"recording_enabled": false})).await;
    let start = start_of(&d, d.channels[0], "Later").await;
    let body = json!({"channel_id": d.channels[0], "start": start});
    let refused = d.app.post("/api/live/recordings", &d.admin, body.clone()).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::FORBIDDEN, Some("recording_off")));
    let refused = d.app.post("/api/live/rules", &d.admin, json!({"title": "Later"})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    let live = d.app.get("/api/live", &d.admin).await.body;
    assert_eq!((live["can_record"].as_bool(), live["has_recordings"].as_bool()), (Some(false), Some(false)));
    // Administrators are told it's off; others aren't told what they can't change.
    assert_eq!(live["why_not_record"], "off");
    set(&d, json!({"access": "everyone", "recording": "admins"})).await;
    let (viewer, _) = d.app.user(&d.admin, "viewer", json!({})).await;
    assert_eq!(d.app.get("/api/live", &viewer).await.body["why_not_record"], Value::Null);

    // On, but not for everyone: they're told so.
    set(&d, json!({"recording_enabled": true})).await;
    assert_eq!(d.app.get("/api/live", &viewer).await.body["why_not_record"], "not_allowed");
    assert_eq!(d.app.get("/api/live", &d.admin).await.body["why_not_record"], Value::Null);
    set(&d, json!({"recording_enabled": false})).await;

    // Turned on, then off with one scheduled: it is kept, not recorded.
    set(&d, json!({"recording_enabled": true})).await;
    let made = d.app.post("/api/live/recordings", &d.admin, body).await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    set(&d, json!({"recording_enabled": false})).await;
    let live = d.app.get("/api/live", &d.admin).await.body;
    assert_eq!((live["can_record"].as_bool(), live["has_recordings"].as_bool()), (Some(false), Some(true)));
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!(state_of(&list, made.body["id"].as_i64().unwrap()), "scheduled");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recordings_folder_is_checked_then_recordings_go_there() {
    let programs = vec![
        Prog { channel: "one", start: -5, stop: 10, title: "Now On", ..Prog::default() },
        Prog { channel: "two", start: -5, stop: 120, title: "Long On", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 2).await;
    let d = &d;
    let check = |path: Value| {
        let body = json!({"path": path});
        async move { d.app.post("/api/live/settings/recordings/check", &d.admin, body).await }
    };
    let relative = check(json!("dvr")).await;
    assert_eq!(relative.status, StatusCode::OK, "{:?}", relative.body);
    assert_eq!(relative.body["problem"], "not_absolute");
    // Pley's own, in its data folder, when none is given; the rest of the
    // data folder never.
    let own = check(json!("")).await.body;
    assert_eq!((own["path"].as_str(), own["problem"].as_str()), (recordings(d).to_str(), None), "{own}");
    assert_eq!(own["in_data_folder"], true, "backups of the data folder take it");
    assert_eq!(check(json!(d.app.state.config.data_dir)).await.body["problem"], "in_data_folder");
    let folder = d.app.media.path().join("dvr");
    let found = check(json!(folder)).await.body;
    assert_eq!((found["problem"].clone(), found["in_data_folder"].clone()), (Value::Null, json!(false)), "{found}");
    assert_eq!((found["writable"].as_bool(), found["will_create"].as_bool()), (Some(true), Some(true)));
    assert!(found["free_bytes"].as_u64().is_some_and(|f| f > 0), "{found}");
    assert!(!folder.exists(), "a check makes nothing");
    // For administrators only.
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let refused = d.app.post("/api/live/settings/recordings/check", &bob, json!({"path": folder})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);

    // Saved: made, and recordings go there, kept by their full path.
    set(d, json!({"recordings_folder": folder})).await;
    assert!(folder.is_dir());
    let body = json!({"channel_id": d.channels[0], "now": true, "padding_after": 0});
    let id = d.app.post("/api/live/recordings", &d.admin, body).await.body["id"].as_i64().unwrap();
    wait_for(&d.app, &d.admin, 30, |l| state_of(l, id) == "done").await;
    let file = file_of(d, id).await;
    assert!(file.starts_with(&folder) && file.is_file(), "{file:?}");
    wait_for(&d.app, &d.admin, 20, |l| find(l, id)["item_id"].is_i64()).await;

    // Its disk away: recordings fail, saying so, and nothing is made where
    // it was.
    std::fs::rename(&folder, d.app.media.path().join("away")).unwrap();
    let space = d.app.get("/api/live/recordings/space", &d.admin).await.body;
    assert_eq!(space["folders"][0]["found"], false, "{space}");
    assert_eq!(space["folders"][0]["free_bytes"], Value::Null, "{space}");
    let body = json!({"channel_id": d.channels[1], "now": true, "padding_after": 0});
    let asked = d.app.post("/api/live/recordings", &d.admin, body).await;
    let id = asked.body["id"].as_i64().unwrap_or_else(|| panic!("{:?} {}", asked.status, asked.body));
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "failed").await;
    assert_eq!(find(&list, id)["reason"], "no_folder", "{list:#}");
    assert!(!folder.exists(), "nothing is made where the disk was");
    d.recorder.cancel();
}

#[tokio::test]
async fn old_recordings_go_unless_kept_and_room_is_made_for_new_ones() {
    let programs = vec![
        Prog { channel: "one", start: -5, stop: 10, title: "Kept", ..Prog::default() },
        Prog { channel: "two", start: -5, stop: 10, title: "Old", ..Prog::default() },
        Prog { channel: "three", start: 20, stop: 120, title: "New", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 3).await;
    let now = |channel| {
        d.app.post("/api/live/recordings", &d.admin, json!({"channel_id": channel, "now": true, "padding_after": 0}))
    };
    let kept = now(d.channels[0]).await.body["id"].as_i64().unwrap();
    let old = now(d.channels[1]).await.body["id"].as_i64().unwrap();
    wait_for(&d.app, &d.admin, 30, |l| state_of(l, kept) == "done" && state_of(l, old) == "done").await;
    let (kept_file, old_file) = (file_of(&d, kept).await, file_of(&d, old).await);
    let kept_out = d.app.put(&format!("/api/live/recordings/{kept}"), &d.admin, json!({"keep": true})).await;
    assert_eq!((kept_out.status, kept_out.body["keep"].as_bool()), (StatusCode::OK, Some(true)), "{:?}", kept_out.body);

    // Kept a day, both three days old: the one not kept goes.
    sqlx::query("UPDATE live_recordings SET ended_at = ended_at - 3 * 86400")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    set(&d, json!({"recordings_keep_days": 1})).await;
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, old) == "deleted").await;
    assert_eq!(find(&list, old)["reason"], "expired");
    assert_eq!((state_of(&list, kept), find(&list, kept)["expires_at"].as_i64()), ("done", None));
    assert!(!old_file.exists() && kept_file.exists());

    // The most recordings take, met by a big one (sparse: it takes no disk).
    set(&d, json!({"recordings_keep_days": 0, "recordings_max_gb": 2})).await;
    d.app.put(&format!("/api/live/recordings/{kept}"), &d.admin, json!({"keep": false})).await;
    grow(&d, kept, 1_800_000_000).await;
    let space = d.app.get("/api/live/recordings/space", &d.admin).await.body;
    assert_eq!((space["used_bytes"].as_u64(), space["max_bytes"].as_u64()), (Some(1_800_000_000), Some(2 << 30)));
    assert!(space["folders"][0]["free_bytes"].as_u64().is_some(), "{space}");
    let new = start_of(&d, d.channels[2], "New").await;
    let new = record(&d, &d.admin, d.channels[2], new).await["id"].as_i64().unwrap();
    let list = wait_for(&d.app, &d.admin, 40, |l| state_of(l, new) == "failed").await;
    assert_eq!(find(&list, new)["reason"], "over_limit");
    assert!(kept_file.exists(), "nothing is deleted unless the settings say so");

    // Room made: the oldest goes, and the new one records.
    set(&d, json!({"recordings_make_room": true})).await;
    let again = d.app.post("/api/live/recordings", &d.admin, json!({"channel_id": d.channels[2], "now": true})).await;
    assert_eq!(again.body["id"].as_i64(), Some(new), "{:?}", again.body);
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, new) == "recording").await;
    assert_eq!((state_of(&list, kept), find(&list, kept)["reason"].as_str()), ("deleted", Some("made_room")));
    assert!(!kept_file.exists());
    d.recorder.cancel();
}

#[tokio::test]
async fn a_series_keeps_its_latest_and_room_is_made_with_what_was_watched_first() {
    let programs = vec![
        Prog { channel: "one", start: -5, stop: 10, title: "Daily", ..Prog::default() },
        Prog { channel: "two", start: -5, stop: 10, title: "Daily", ..Prog::default() },
        Prog { channel: "three", start: -5, stop: 10, title: "Seen", ..Prog::default() },
        Prog { channel: "one", start: 30, stop: 120, title: "New", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 3).await;
    let now = |channel| {
        d.app.post("/api/live/recordings", &d.admin, json!({"channel_id": channel, "now": true, "padding_after": 0}))
    };
    let older = now(d.channels[0]).await.body["id"].as_i64().unwrap();
    let latest = now(d.channels[1]).await.body["id"].as_i64().unwrap();
    let seen = now(d.channels[2]).await.body["id"].as_i64().unwrap();
    let ready = |l: &Value, id| state_of(l, id) == "done" && find(l, id)["item_id"].is_i64();
    wait_for(&d.app, &d.admin, 30, |l| ready(l, older) && ready(l, latest) && ready(l, seen)).await;
    sqlx::query("UPDATE live_recordings SET start = start - 3600, ended_at = ended_at - 7200 WHERE id = ?")
        .bind(older)
        .execute(&d.app.state.db.write)
        .await
        .unwrap();

    // A series that keeps its latest: the older airing goes.
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Daily"})).await;
    assert_eq!((rule.status, rule.body["keep_latest"].as_i64()), (StatusCode::CREATED, Some(0)), "{:?}", rule.body);
    let rule = rule.body["id"].as_i64().unwrap();
    sqlx::query("UPDATE live_recording_owners SET rule_id = ? WHERE recording_id IN (?, ?)")
        .bind(rule)
        .bind(older)
        .bind(latest)
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    let changed = d.app.put(&format!("/api/live/rules/{rule}"), &d.admin, json!({"keep_latest": 1})).await;
    assert_eq!((changed.status, changed.body["keep_latest"].as_i64()), (StatusCode::OK, Some(1)), "{:?}", changed.body);
    let refused = d.app.put(&format!("/api/live/rules/{rule}"), &d.admin, json!({"keep_latest": 1000})).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    let list = wait_for(&d.app, &d.admin, 30, |l| state_of(l, older) == "deleted").await;
    assert_eq!(find(&list, older)["reason"], "series_kept", "{list:#}");
    assert_eq!(state_of(&list, latest), "done");

    // Room made: the one everyone who asked for it watched goes first,
    // though it's newer than the other.
    let item = find(&list, seen)["item_id"].as_i64().unwrap();
    d.app.post(&format!("/api/items/{item}/watched"), &d.admin, json!({})).await;
    grow(&d, seen, 1_800_000_000).await;
    sqlx::query("UPDATE live_recordings SET ended_at = ended_at + 60 WHERE id = ?")
        .bind(seen)
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    set(&d, json!({"recordings_max_gb": 2, "recordings_make_room": true})).await;
    let new = record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], "New").await).await;
    let new = new["id"].as_i64().unwrap();
    let list = wait_for(&d.app, &d.admin, 60, |l| state_of(l, new) == "recording").await;
    assert_eq!((state_of(&list, seen), find(&list, seen)["reason"].as_str()), ("deleted", Some("made_room")));
    assert_eq!(state_of(&list, latest), "done", "the one not watched stays: {list:#}");
    d.recorder.cancel();
}

/// A stand-in HDHomeRun of `tuners` tuners: channels 1, 2 and 3 (the
/// guide's One, Two and Three, by number), MPEG-TS at `/auto/v<number>`,
/// and `503` with `X-HDHomeRun-Error: 805` for a stream beyond its tuners,
/// as the device answers.
async fn hdhomerun(programs: Vec<Prog>, tuners: usize) -> (String, Arc<Provider>) {
    let counts = Arc::new(Provider::default());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let discover = json!({
        "FriendlyName": "HDHomeRun", "ModelNumber": "HDHR5-4US", "DeviceID": "10ABCDEF",
        "BaseURL": base, "LineupURL": format!("{base}/lineup.json"), "TunerCount": tuners,
    });
    let lineup = json!([
        {"GuideNumber": "1", "GuideName": "ONE", "URL": format!("{base}/auto/v1")},
        {"GuideNumber": "2", "GuideName": "TWO", "URL": format!("{base}/auto/v2")},
        {"GuideNumber": "3", "GuideName": "THREE", "URL": format!("{base}/auto/v3")},
    ]);
    let app = Router::new()
        .route("/discover.json", get(move || async move { axum::Json(discover) }))
        .route("/lineup.json", get(move || async move { axum::Json(lineup) }))
        .route("/guide.xml", guide_route(move |now| guide_named(&programs, now, ["1", "2", "3"])))
        .route(
            "/auto/{channel}",
            get(move |State(counts): State<Arc<Provider>>, Path(_c): Path<String>| async move {
                if counts.open.load(Ordering::SeqCst) >= tuners {
                    counts.refused.fetch_add(1, Ordering::SeqCst);
                    return (StatusCode::SERVICE_UNAVAILABLE, [("x-hdhomerun-error", "805 All Tuners In Use")])
                        .into_response();
                }
                ([(header::CONTENT_TYPE, "video/mp2t")], packets(counts.opened())).into_response()
            }),
        )
        .with_state(counts.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, counts)
}

/// Under way with its connection, not waiting for one.
fn holding(list: &Value, id: i64) -> bool {
    state_of(list, id) == "recording" && find(list, id)["waiting"] == false
}

/// Waits until `count` recordings hold a tuner.
async fn wait_held(app: &TestApp, admin: &str, count: i64) {
    for _ in 0..100 {
        let tuners = app.get("/api/live/tuners", admin).await.body;
        if tuners.as_array().unwrap().iter().filter_map(|t| t["recordings"].as_i64()).sum::<i64>() == count {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("not {count} held");
}

/// Records what's on now on `channel`, with no padding after.
async fn record_now(app: &TestApp, token: &str, channel: i64) -> i64 {
    let body = json!({"channel_id": channel, "now": true, "padding_after": 0});
    let r = app.post("/api/live/recordings", token, body).await;
    assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
    r.body["id"].as_i64().unwrap()
}

/// A source's channels in the lineup, by number.
async fn lineup_of(app: &TestApp, admin: &str, source: i64) -> Vec<i64> {
    let lineup = app.get(&format!("/api/live/lineup?source_id={source}"), admin).await.body;
    let mut channels: Vec<(String, i64)> = lineup
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["number"].as_str().unwrap_or_default().to_owned(), c["id"].as_i64().unwrap()))
        .collect();
    channels.sort();
    channels.into_iter().map(|(_, id)| id).collect()
}

fn three_at_once() -> Vec<Prog> {
    vec![
        Prog { channel: "one", start: -5, stop: 25, title: "First", ..Prog::default() },
        Prog { channel: "two", start: -5, stop: 25, title: "Second", ..Prog::default() },
        Prog { channel: "three", start: -5, stop: 25, title: "Third", ..Prog::default() },
    ]
}

#[tokio::test]
async fn recordings_take_no_more_than_an_hdhomeruns_tuners() {
    let (base, device) = hdhomerun(three_at_once(), 2).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    // However many connections are asked for, the device's tuners are its connections.
    let body = json!({
        "name": "Tuner", "kind": "hdhomerun", "url": base.trim_start_matches("http://"),
        "guide_url": format!("{base}/guide.xml"), "max_connections": 9,
    });
    let added = app.post("/api/live/sources", &admin, body).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    assert_eq!(app.get("/api/live/sources", &admin).await.body[0]["max_connections"], 2);
    let recorder = turn_on(&app, &admin).await;
    let channels = lineup_of(&app, &admin, added.body["id"].as_i64().unwrap()).await;
    assert_eq!(channels.len(), 3);
    let first = record_now(&app, &admin, channels[0]).await;
    let second = record_now(&app, &admin, channels[1]).await;
    let third = record_now(&app, &admin, channels[2]).await;
    // The third, asked for last, is the one that doesn't fit.
    let list =
        wait_for(&app, &admin, 20, |l| holding(l, first) && holding(l, second) && find(l, third)["conflict"] == true)
            .await;
    assert_eq!(
        (find(&list, first)["conflict"].as_bool(), find(&list, second)["conflict"].as_bool()),
        (Some(false), Some(false))
    );
    wait_held(&app, &admin, 2).await;
    // A viewer can't have a tuner while both record.
    let refused =
        app.post(&format!("/api/live/channels/{}/watch", channels[2]), &admin, json!({"client_id": "tv"})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT, "{:?}", refused.body);
    let said = refused.body["message"].as_str().unwrap();
    assert!(said.contains("in use: recording ") && !said.contains("watching"), "{said}");
    let held = refused.body["connections"].as_array().unwrap();
    assert_eq!(held.len(), 2, "{held:?}");
    assert!(held.iter().all(|c| c["recording"] == true && c["can_take_over"] == false), "{held:?}");
    let list = wait_for(&app, &admin, 45, |l| {
        state_of(l, first) == "done" && state_of(l, second) == "done" && state_of(l, third) == "failed"
    })
    .await;
    assert_eq!(find(&list, third)["reason"], "no_tuner", "{list:#}");
    // The device was never asked for a third stream.
    assert_eq!(device.peak.load(Ordering::SeqCst), 2);
    assert_eq!(device.refused.load(Ordering::SeqCst), 0);
    recorder.cancel();
}

/// An HDHomeRun's tuners are others' too: Pley's own count of them says one
/// is free, and the device itself refuses it.
#[tokio::test]
async fn a_recording_waits_for_a_tuner_taken_outside_pley() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 40, title: "First", ..Prog::default() }];
    let (base, device) = hdhomerun(programs, 1).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let body = json!({
        "name": "Tuner", "kind": "hdhomerun", "url": base.trim_start_matches("http://"),
        "guide_url": format!("{base}/guide.xml"),
    });
    let added = app.post("/api/live/sources", &admin, body).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    wait_until_read(&app, &admin).await;
    let recorder = turn_on(&app, &admin).await;
    let channels = lineup_of(&app, &admin, added.body["id"].as_i64().unwrap()).await;
    let outside = reqwest::get(format!("{base}/auto/v3")).await.unwrap();
    assert_eq!(outside.status(), StatusCode::OK);
    let id = record_now(&app, &admin, channels[0]).await;
    wait_for(&app, &admin, 20, |l| state_of(l, id) == "recording" && find(l, id)["waiting"] == true).await;
    // Asked again in a while, and refused again: waiting all along.
    for _ in 0..240 {
        let list = app.get("/api/live/recordings", &admin).await.body;
        assert_eq!((state_of(&list, id), &find(&list, id)["waiting"]), ("recording", &json!(true)), "{list:#}");
        if device.refused.load(Ordering::SeqCst) >= 2 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(device.refused.load(Ordering::SeqCst) >= 2);
    drop(outside);
    wait_for(&app, &admin, 20, |l| holding(l, id)).await;
    let list = wait_for(&app, &admin, 45, |l| state_of(l, id) == "done").await;
    assert_eq!(find(&list, id)["reason"], "interrupted", "{list:#}");
    recorder.cancel();
}

#[tokio::test]
async fn a_recording_goes_to_a_copy_on_another_source_when_its_own_is_full() {
    let (first_base, first_provider) = provider(three_at_once()).await;
    let (second_base, second_provider) = provider(three_at_once()).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let mut sources = Vec::new();
    for (name, base) in [("A", &first_base), ("B", &second_base)] {
        let body = json!({"name": name, "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1, "failover": true});
        let added = app.post("/api/live/sources", &admin, body).await;
        assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
        sources.push(added.body["id"].as_i64().unwrap());
    }
    wait_until_read(&app, &admin).await;
    let recorder = turn_on(&app, &admin).await;
    let channels = lineup_of(&app, &admin, sources[0]).await;
    let first = record_now(&app, &admin, channels[0]).await;
    let second = record_now(&app, &admin, channels[1]).await;
    let third = record_now(&app, &admin, channels[2]).await;
    // A's one connection records the first; B's copy the second; nothing is left for the third.
    let list =
        wait_for(&app, &admin, 20, |l| holding(l, first) && holding(l, second) && find(l, third)["conflict"] == true)
            .await;
    assert_eq!(find(&list, second)["conflict"], false, "{list:#}");
    // All three end in the same second, in any order.
    wait_for(&app, &admin, 45, |l| {
        state_of(l, first) == "done" && state_of(l, second) == "done" && state_of(l, third) == "failed"
    })
    .await;
    assert_eq!(first_provider.peak.load(Ordering::SeqCst), 1, "source A's one connection");
    assert_eq!(second_provider.peak.load(Ordering::SeqCst), 1, "source B's one connection");
    recorder.cancel();
}

#[tokio::test]
async fn no_more_than_eight_record_at_once_on_sources_without_a_limit() {
    let (base, provider) = provider(three_at_once()).await;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let mut sources = Vec::new();
    for name in ["A", "B", "C"] {
        // 0: as many connections as are asked for.
        let body = json!({"name": name, "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 0});
        let added = app.post("/api/live/sources", &admin, body).await;
        assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
        sources.push(added.body["id"].as_i64().unwrap());
    }
    wait_until_read(&app, &admin).await;
    let recorder = turn_on(&app, &admin).await;
    let mut ids = Vec::new();
    for source in &sources {
        for channel in lineup_of(&app, &admin, *source).await {
            ids.push(record_now(&app, &admin, channel).await);
        }
    }
    assert_eq!(ids.len(), 9);
    let list = wait_for(&app, &admin, 25, |l| {
        ids.iter().filter(|id| holding(l, **id)).count() == 8 && find(l, ids[8])["conflict"] == true
    })
    .await;
    assert!(ids[..8].iter().all(|id| find(&list, *id)["conflict"] == false), "{list:#}");
    wait_for(&app, &admin, 45, |l| ids[..8].iter().all(|id| state_of(l, *id) == "done")).await;
    assert_eq!(provider.peak.load(Ordering::SeqCst), 8);
    recorder.cancel();
}

#[tokio::test]
async fn a_recording_waits_for_a_viewers_connection_its_owner_may_not_take() {
    let programs = vec![
        Prog { channel: "one", start: -5, stop: 90, title: "Long", ..Prog::default() },
        Prog { channel: "two", start: -5, stop: 90, title: "Watched", ..Prog::default() },
        Prog { channel: "three", start: -5, stop: 90, title: "Taken", ..Prog::default() },
    ];
    let (d, provider) = dvr(programs, 1).await;
    set(&d, json!({"recording": "everyone"})).await;
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let (carol, _) = d.app.user(&d.admin, "carol", json!({})).await;
    // Bob watches Two: the one connection is his.
    let watching =
        d.app.post(&format!("/api/live/channels/{}/watch", d.channels[1]), &bob, json!({"client_id": "tv"})).await;
    assert_eq!(watching.status, StatusCode::OK, "{:?}", watching.body);
    let session = watching.body["session_id"].as_str().unwrap().to_owned();
    // Carol's recording can't take it from him: it waits, and he keeps watching.
    let carols = record_now(&d.app, &carol, d.channels[0]).await;
    tokio::time::sleep(Duration::from_secs(4)).await;
    // Under way, but said to be waiting for a connection.
    let list = d.app.get("/api/live/recordings", &carol).await.body;
    assert_eq!(
        (state_of(&list, carols), find(&list, carols)["waiting"].as_bool()),
        ("recording", Some(true)),
        "{list:#}"
    );
    // The guide doesn't say it's being recorded either.
    let at = pley::util::now();
    let hers = d.app.get(&format!("/api/live/guide?from={}&to={}", at - 60, at + 60), &carol).await.body;
    assert_eq!(hers["programs"][d.channels[0].to_string()][0]["recording"], "waiting", "{hers:#}");
    let tuners = d.app.get("/api/live/tuners", &d.admin).await.body;
    assert_eq!(tuners.as_array().unwrap().len(), 1, "{tuners}");
    assert_eq!(tuners[0]["channel_id"], d.channels[1], "{tuners}");
    // Bob stops: the connection is free, and her recording starts.
    assert_eq!(d.app.delete(&format!("/api/live/sessions/{session}"), &bob).await.status, StatusCode::NO_CONTENT);
    wait_for(&d.app, &carol, 40, |l| state_of(l, carols) == "recording" && find(l, carols)["waiting"] == false).await;
    assert_eq!(provider.peak.load(Ordering::SeqCst), 1, "never more than the source's one connection");
    d.recorder.cancel();
}

/// Records what's on `channel` now for the administrator, then stops it: done.
async fn record_and_stop(d: &Dvr, channel: i64) -> i64 {
    let id = record_now(&d.app, &d.admin, channel).await;
    wait_for(&d.app, &d.admin, 20, |l| holding(l, id)).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    let stopped = d.app.delete(&format!("/api/live/recordings/{id}"), &d.admin).await;
    assert_eq!(stopped.status, StatusCode::NO_CONTENT, "{:?}", stopped.body);
    wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done" && find(l, id)["item_id"].is_i64()).await;
    id
}

#[tokio::test]
async fn a_recording_waiting_for_a_later_program_takes_no_ones_place() {
    // Eight to come on One, back to back, asked for before the one on Two,
    // which is on first.
    let mut programs = vec![Prog { channel: "two", start: 8, stop: 14, title: "First", ..Prog::default() }];
    let later = ["A", "B", "C", "D", "E", "F", "G", "H"];
    programs.extend((0..).zip(later).map(|(n, title)| Prog {
        channel: "one",
        start: 30 + n * 5,
        stop: 35 + n * 5,
        title,
        ..Prog::default()
    }));
    let (d, _) = dvr(programs, 2).await;
    for title in later {
        record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], title).await).await;
    }
    let first = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "First").await).await;
    let id = first["id"].as_i64().unwrap();
    let list = wait_for(&d.app, &d.admin, 25, |l| matches!(state_of(l, id), "done" | "failed")).await;
    assert_eq!((state_of(&list, id), &find(&list, id)["reason"]), ("done", &Value::Null), "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_program_that_goes_long_is_recorded_to_its_new_end() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 10, title: "Match", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let id = record_now(&d.app, &d.admin, d.channels[0]).await;
    let list = wait_for(&d.app, &d.admin, 10, |l| holding(l, id)).await;
    let stop = find(&list, id)["stop"].as_i64().unwrap() + 6;
    // The guide, read again, has it end later.
    sqlx::query("UPDATE live_programs SET stop = ?").bind(stop).execute(&d.app.state.db.write).await.unwrap();
    d.app.state.live.recordings_changed();
    wait_for(&d.app, &d.admin, 10, |l| find(l, id)["stop"] == stop).await;
    let list = wait_for(&d.app, &d.admin, 30, |l| state_of(l, id) == "done").await;
    assert_eq!(find(&list, id)["reason"], Value::Null, "{list:#}");
    assert!(pley::util::now() >= stop, "to its new end");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_program_stopped_while_it_is_on_is_recorded_again_as_another() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Long", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let first = record_and_stop(&d, d.channels[0]).await;
    let again = record_and_stop(&d, d.channels[0]).await;
    assert_ne!(first, again);
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!((state_of(&list, first), state_of(&list, again)), ("done", "done"), "{list:#}");
    let (one, two) = (file_of(&d, first).await, file_of(&d, again).await);
    assert!(one != two && one.is_file() && two.is_file(), "{one:?} {two:?}");
    // Deleted, and asked for again: another too.
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{again}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    assert!(!two.exists());
    let third = record_and_stop(&d, d.channels[0]).await;
    assert!(third != first && third != again);
    assert!(one.is_file(), "the first is untouched");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recording_whose_file_is_gone_leaves_every_list_once_nobody_wants_it() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Gone", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let id = record_and_stop(&d, d.channels[0]).await;
    let item = find(&d.app.get("/api/live/recordings", &d.admin).await.body, id)["item_id"].as_i64().unwrap();
    std::fs::remove_file(file_of(&d, id).await).unwrap();
    set(&d, json!({})).await;
    wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "missing").await;
    let removed = d.app.delete(&format!("/api/live/recordings/{id}"), &d.admin).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{:?}", removed.body);
    // An administrator sees everyone's: it isn't there either.
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!(find(&list, id), &Value::Null, "{list:#}");
    assert_eq!(d.app.get(&format!("/api/items/{item}"), &d.admin).await.status, StatusCode::NOT_FOUND);
    d.recorder.cancel();
}

#[tokio::test]
async fn a_hidden_channels_recordings_to_come_take_no_connection() {
    let programs = vec![
        Prog { channel: "one", start: 3600, stop: 7200, title: "Hidden", ..Prog::default() },
        Prog { channel: "two", start: 3600, stop: 7200, title: "Shown", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 1).await;
    record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], "Hidden").await).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let shown = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "Shown").await).await;
    let shown = shown["id"].as_i64().unwrap();
    wait_for(&d.app, &d.admin, 10, |l| find(l, shown)["conflict"] == true).await;
    let hide = d.app.patch("/api/live/lineup", &d.admin, json!({"ids": [d.channels[0]], "hidden": true})).await;
    assert!(hide.status.is_success(), "{:?} {:?}", hide.status, hide.body);
    d.app.state.live.recordings_changed();
    wait_for(&d.app, &d.admin, 10, |l| find(l, shown)["conflict"] == false).await;
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recording_left_under_way_ends_with_what_it_had_when_recording_is_turned_off() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Long", ..Prog::default() }];
    let (mut d, _) = dvr(programs, 1).await;
    let id = record_now(&d.app, &d.admin, d.channels[0]).await;
    wait_for(&d.app, &d.admin, 10, |l| holding(l, id)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    // The server stops as it records, and starts again with recording off.
    d.app.state.live.stop_recordings().await;
    set(&d, json!({"recording_enabled": false})).await;
    d.app.restart().await;
    d.app.state.live.start_recordings(d.app.state.stopping.child_token());
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done").await;
    assert_eq!(find(&list, id)["reason"], "recording_off", "{list:#}");
    assert!(find(&list, id)["bytes"].as_i64().unwrap() > 0 && file_of(&d, id).await.is_file());
}

#[tokio::test]
async fn a_recording_the_server_was_killed_in_ends_with_its_clock() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Killed", ..Prog::default() }];
    let (mut d, _) = dvr(programs, 1).await;
    let id = record_now(&d.app, &d.admin, d.channels[0]).await;
    wait_for(&d.app, &d.admin, 10, |l| holding(l, id)).await;
    d.app.state.live.stop_recordings().await;
    // What a kill leaves: a packet with the clock, others, one cut short,
    // its time past when the server is back.
    let token: String = sqlx::query_scalar("SELECT work_name FROM live_recordings WHERE id = ?")
        .bind(id)
        .fetch_one(&d.app.state.db.read)
        .await
        .unwrap();
    let mut left = vec![0xff; 188 * 200 + 100];
    for (i, packet) in left.chunks_mut(188).enumerate() {
        packet[..4].copy_from_slice(&[0x47, 0x01, 0x00, 0x10 | (i % 16) as u8]);
    }
    left[3] = 0x30;
    left[4..12].copy_from_slice(&[7, 0x10, 0, 1, 0x5f, 0x90, 0x7e, 0]);
    std::fs::write(recordings(&d).join(format!(".pley-recordings/{id}-{token}.ts")), &left).unwrap();
    sqlx::query("UPDATE live_recordings SET stop = ?, rec_stop = NULL, padding_after = 0 WHERE id = ?")
        .bind(pley::util::now() - 1)
        .bind(id)
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    d.app.restart().await;
    d.app.state.live.start_recordings(d.app.state.stopping.child_token());
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done").await;
    let file = std::fs::read(file_of(&d, id).await).unwrap();
    assert_eq!(find(&list, id)["bytes"].as_u64().unwrap(), file.len() as u64);
    assert_eq!(file.len(), 188 * 201, "the packet cut short gives way to the clock");
    assert!(file[..188 * 200] == left[..188 * 200], "what was whole stays as it was");
    let end = &file[188 * 200..];
    assert_eq!(end[..4], [0x47, 0x01, 0x00, 0x20 | (199 % 16) as u8]);
    assert_eq!(end[5..11], left[5..11], "the last clock it had");
}

#[tokio::test]
async fn while_recording_is_off_a_library_may_hold_the_recordings_folder() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    // The data folder below a library's: nothing is recorded, so nothing is
    // kept apart.
    let data = app.state.config.data_dir.clone();
    let made = app.post("/api/libraries", &admin, json!({"name": "All", "kind": "movies", "paths": [data]})).await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    let library = format!("/api/libraries/{}", made.body["id"].as_i64().unwrap());
    // Turned on, recordings would show in it.
    let mut settings = app.get("/api/live/settings", &admin).await.body;
    settings["recording_enabled"] = json!(true);
    let refused = app.put("/api/live/settings", &admin, settings.clone()).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::CONFLICT, Some("recordings_folder")));
    // With them in another folder, the library still takes a new name, its
    // folders sent with it as they are.
    settings["recordings_folder"] = json!(app.media.path().join("dvr"));
    let saved = app.put("/api/live/settings", &admin, settings).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    let renamed = app.patch(&library, &admin, json!({"name": "Everything", "paths": [data]})).await;
    assert_eq!((renamed.status, renamed.body["name"].as_str()), (StatusCode::OK, Some("Everything")));
}

#[tokio::test]
async fn pleys_own_folder_on_another_disk_isnt_made_while_that_is_away() {
    let (base, _) = provider(vec![Prog { channel: "one", start: -5, stop: 90, title: "Now", ..Prog::default() }]).await;
    let disk = tempfile::tempdir().unwrap();
    let own = disk.path().join("usb/recordings");
    let app = TestApp::with_config(|config| config.recordings_dir = own.clone()).await;
    let admin = app.setup_admin().await;
    let source = json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1});
    assert_eq!(app.post("/api/live/sources", &admin, source).await.status, StatusCode::CREATED);
    wait_until_read(&app, &admin).await;
    std::fs::create_dir(disk.path().join("usb")).unwrap();
    let recorder = turn_on(&app, &admin).await;
    assert!(own.is_dir(), "made as recording is turned on");
    // The disk goes away: recordings fail and say why, and nothing is
    // written in its place.
    std::fs::rename(disk.path().join("usb"), disk.path().join("away")).unwrap();
    std::fs::create_dir(disk.path().join("usb")).unwrap();
    let space = app.get("/api/live/recordings/space", &admin).await.body;
    assert_eq!(space["folders"][0]["found"], false, "{space}");
    let channel = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    let id = record_now(&app, &admin, channel).await;
    let list = wait_for(&app, &admin, 20, |l| state_of(l, id) == "failed").await;
    assert_eq!(find(&list, id)["reason"], "no_folder", "{list:#}");
    assert!(!own.exists());
    recorder.cancel();
}

#[tokio::test]
async fn as_many_old_recordings_go_as_a_new_one_needs() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 60, title: "New", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    // Eight of a gigabyte each (sparse: they take no disk).
    let old = recordings(&d).join("Old");
    std::fs::create_dir_all(&old).unwrap();
    for n in 1..=8_i64 {
        std::fs::File::create(old.join(format!("{n}.ts"))).unwrap().set_len(1 << 30).unwrap();
        sqlx::query(
            "INSERT INTO live_recordings (channel_name, title, title_key, start, stop, padding_before, padding_after, \
             state, root, path, bytes, file_size, ended_at, created_at) \
             VALUES ('One', 'Old', 'old', ?1, ?1, 0, 0, 'done', 'recordings', ?2, 1073741824, 1073741824, ?1, 0)",
        )
        .bind(n)
        .bind(format!("Old/{n}.ts"))
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    }
    // Two gigabytes at most: seven go, five and then two, the oldest first.
    set(&d, json!({"recordings_max_gb": 2, "recordings_make_room": true})).await;
    let id = record_now(&d.app, &d.admin, d.channels[0]).await;
    wait_for(&d.app, &d.admin, 20, |l| holding(l, id)).await;
    let left: Vec<bool> = (1..=8).map(|n| old.join(format!("{n}.ts")).exists()).collect();
    assert_eq!(left, [false, false, false, false, false, false, false, true]);
    d.recorder.cancel();
}

#[tokio::test]
async fn a_series_records_from_a_guide_that_marks_nothing_new() {
    let at = |channel, start, numbers| Prog {
        channel,
        start,
        stop: start + 1800,
        title: "Quiz Night",
        numbers,
        ..Prog::default()
    };
    // None marked new, as many guides have it; the first again later.
    let programs =
        vec![at("one", 3600, Some("0.0.")), at("one", 7200, Some("0.1.")), at("two", 3600 * 3, Some("0.0."))];
    let (d, _) = dvr(programs, 2).await;
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Quiz Night"})).await;
    assert_eq!((rule.status, &rule.body["new_only"]), (StatusCode::CREATED, &json!(true)));
    wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() >= 2).await;
    tokio::time::sleep(Duration::from_millis(800)).await;
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    let episodes: Vec<i64> = list.as_array().unwrap().iter().filter_map(|r| r["episode"].as_i64()).collect();
    assert_eq!(episodes, [1, 2], "each episode once: {list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_program_asked_for_where_another_was_canceled_is_recorded_as_itself() {
    let programs = vec![Prog { channel: "one", start: 3600, stop: 5400, title: "Quiz", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let start = start_of(&d, d.channels[0], "Quiz").await;
    let first = record(&d, &d.admin, d.channels[0], start).await["id"].as_i64().unwrap();
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{first}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    // Asked for again as it was: the same one, taken up.
    let again = record(&d, &d.admin, d.channels[0], start).await;
    assert_eq!((again["id"].as_i64(), again["title"].as_str()), (Some(first), Some("Quiz")));
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{first}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    // The guide has a longer film there now.
    sqlx::query("UPDATE live_programs SET title = 'The Film', title_key = 'the film', stop = stop + 3600")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    let film = record(&d, &d.admin, d.channels[0], start).await;
    assert_ne!(film["id"].as_i64(), Some(first));
    assert_eq!((film["title"].as_str(), film["stop"].as_i64()), (Some("The Film"), Some(start + 5400)), "{film}");
    d.recorder.cancel();
}

#[tokio::test]
async fn deleting_a_recording_whose_file_went_away_takes_it_off_every_list() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Gone", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let id = record_and_stop(&d, d.channels[0]).await;
    let item = find(&d.app.get("/api/live/recordings", &d.admin).await.body, id)["item_id"].as_i64().unwrap();
    // Not yet found missing.
    std::fs::remove_file(file_of(&d, id).await).unwrap();
    let removed = d.app.delete(&format!("/api/live/recordings/{id}"), &d.admin).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{:?}", removed.body);
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!(find(&list, id), &Value::Null, "{list:#}");
    assert_eq!(d.app.get(&format!("/api/items/{item}"), &d.admin).await.status, StatusCode::NOT_FOUND);
    // The last one gone, there are none to show; those deleted can be asked for.
    assert_eq!(d.app.get("/api/live", &d.admin).await.body["has_recordings"], false);
    let deleted = d.app.get("/api/live/recordings?state=deleted", &d.admin).await.body;
    assert_eq!(find(&deleted, id)["reason"], "removed", "{deleted:#}");
    d.recorder.cancel();
}

/// A folder that can't be written in for a while: recordings stay in its
/// work folder, which can.
#[cfg(unix)]
#[tokio::test]
async fn a_recording_not_moved_is_moved_later_as_it_ended_or_deleted_with_its_file() {
    use std::os::unix::fs::PermissionsExt;
    let programs = vec![
        Prog { channel: "one", start: -5, stop: 6, title: "Whole", ..Prog::default() },
        Prog { channel: "two", start: -5, stop: 6, title: "Unwanted", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 2).await;
    let whole = record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], "Whole").await).await;
    let unwanted = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "Unwanted").await).await;
    let (whole, unwanted) = (whole["id"].as_i64().unwrap(), unwanted["id"].as_i64().unwrap());
    wait_for(&d.app, &d.admin, 10, |l| holding(l, whole) && holding(l, unwanted)).await;
    let folder = recordings(&d);
    let mode = |mode| std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(0o555);
    let failed = |l: &Value, id| state_of(l, id) == "failed" && find(l, id)["reason"] == "not_moved";
    let list = wait_for(&d.app, &d.admin, 25, |l| failed(l, whole) && failed(l, unwanted)).await;
    assert!(find(&list, whole)["bytes"].as_i64().unwrap() > 0, "what it takes is counted: {list:#}");
    let work = || std::fs::read_dir(folder.join(".pley-recordings")).unwrap().count();
    assert_eq!(work(), 2);
    // Let go of by the only one who asked: its file goes too.
    let removed = d.app.delete(&format!("/api/live/recordings/{unwanted}"), &d.admin).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{:?}", removed.body);
    assert_eq!(work(), 1);
    // The folder can be written in again: the other is moved, whole.
    mode(0o755);
    set(&d, json!({})).await;
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, whole) == "done").await;
    assert_eq!(find(&list, whole)["reason"], Value::Null, "nothing of it is missing: {list:#}");
    assert_eq!(find(&list, unwanted), &Value::Null, "{list:#}");
    assert_eq!(work(), 0);
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recording_stopped_before_it_goes_on_after_a_restart_keeps_what_it_had() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Long", ..Prog::default() }];
    let (mut d, provider) = dvr(programs, 1).await;
    let id = record_now(&d.app, &d.admin, d.channels[0]).await;
    wait_for(&d.app, &d.admin, 10, |l| holding(l, id)).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    d.app.state.live.stop_recordings().await;
    d.app.restart().await;
    // Nothing records it yet as it is stopped.
    let stopped = d.app.delete(&format!("/api/live/recordings/{id}"), &d.admin).await;
    assert_eq!(stopped.status, StatusCode::NO_CONTENT, "{:?}", stopped.body);
    provider.peak.store(0, Ordering::SeqCst);
    d.app.state.live.start_recordings(d.app.state.stopping.child_token());
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, id) == "done").await;
    assert_eq!(find(&list, id)["reason"], "stopped", "{list:#}");
    assert!(file_of(&d, id).await.is_file());
    assert_eq!(provider.peak.load(Ordering::SeqCst), 0, "it didn't go on");
}

#[tokio::test]
async fn those_who_see_others_recordings_are_told_of_them() {
    use pley::events::ServerEvent;
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Shared", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let (_, bob) = d.app.user(&d.admin, "bob", json!({})).await;
    let mut events = d.app.state.events.subscribe();
    let mut told = |to: i64| {
        let mut any = false;
        while let Ok(event) = events.try_recv() {
            any |= matches!(event, ServerEvent::LiveRecordingsChanged { user_id, .. } if user_id == to);
        }
        any
    };
    // Only their owners see them since, which bob is told: then of none.
    set(&d, json!({"recordings_seen_by": "owners"})).await;
    assert!(told(bob), "he sees them no more");
    let id = record_and_stop(&d, d.channels[0]).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(!told(bob));
    // Everyone does: told of one gone, and of one more.
    set(&d, json!({"recordings_seen_by": "everyone"})).await;
    assert!(told(bob), "he sees them since");
    assert_eq!(d.app.delete(&format!("/api/live/recordings/{id}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    assert!(told(bob), "one deleted");
    record_and_stop(&d, d.channels[0]).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(told(bob), "one done");
    d.recorder.cancel();
}

/// Windows deletes no file the transcoder reads: one deleted then is off
/// the lists at once, and its file goes once it's free.
#[cfg(windows)]
#[tokio::test]
async fn a_recording_deleted_while_its_file_is_read_goes_once_it_is_free() {
    use std::os::windows::fs::OpenOptionsExt;
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Read", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let (id, kept) = (record_and_stop(&d, d.channels[0]).await, record_and_stop(&d, d.channels[0]).await);
    let file = file_of(&d, id).await;
    // Shared for reading and writing, as FFmpeg opens it, not for deleting.
    let reading = std::fs::File::options().read(true).share_mode(1 | 2).open(&file).unwrap();
    let deleted = d.app.delete(&format!("/api/live/recordings/{id}?state=done"), &d.admin).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT, "{:?}", deleted.body);
    let list = d.app.get("/api/live/recordings?state=done", &d.admin).await.body;
    assert!(list.as_array().unwrap().iter().map(|r| r["id"].as_i64().unwrap()).eq([kept]), "{list:#}");
    assert!(file.is_file());
    drop(reading);
    for _ in 0..100 {
        let gone = d.app.get("/api/live/recordings?state=deleted", &d.admin).await.body;
        if gone.as_array().unwrap().iter().any(|r| r["id"] == id) {
            assert!(!file.exists());
            assert!(file_of(&d, kept).await.is_file());
            d.recorder.cancel();
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("its file stayed");
}

#[tokio::test]
async fn subtitles_added_to_a_recording_are_deleted_by_whoever_added_them() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Subbed", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let id = record_and_stop(&d, d.channels[0]).await;
    let item = find(&d.app.get("/api/live/recordings", &d.admin).await.body, id)["item_id"].as_i64().unwrap();
    let srt = "1\r\n00:00:01,000 --> 00:00:02,000\r\nHello\r\n";
    let body = format!(
        "--b\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.srt\"\r\n\r\n{srt}\r\n\
         --b\r\nContent-Disposition: form-data; name=\"language\"\r\n\r\nen\r\n--b--\r\n"
    );
    let uri = format!("/api/items/{item}/subtitles");
    let kind = "multipart/form-data; boundary=b";
    let added = d.app.send_body(Method::POST, &uri, &d.admin, kind, body.into_bytes()).await;
    assert_eq!(added.status, StatusCode::CREATED, "{:?}", added.body);
    let index = added.body["index"].as_i64().unwrap();
    assert_eq!(d.app.delete(&format!("{uri}/{index}"), &d.admin).await.status, StatusCode::NO_CONTENT);
    d.recorder.cancel();
}

/// The recordings to come or done of the administrator, by title and channel.
fn told(list: &Value) -> Vec<(&str, i64)> {
    list.as_array().unwrap().iter().map(|r| (r["title"].as_str().unwrap(), r["channel_id"].as_i64().unwrap())).collect()
}

/// Changes the guide as though it were read again, and has the plan made.
async fn guide_says(d: &Dvr, sql: &str) {
    let changed = sqlx::query(sqlx::AssertSqlSafe(sql)).execute(&d.app.state.db.write).await.unwrap();
    assert!(changed.rows_affected() > 0, "{sql}");
    d.app.state.live.recordings_changed();
}

#[tokio::test]
async fn an_episode_put_off_or_told_of_later_is_recorded_when_it_is_on() {
    let quiz =
        |start, numbers| Prog { channel: "one", start, stop: start + 1800, title: "Quiz", numbers, ..Prog::default() };
    let programs = vec![
        quiz(3600, Some("0.4.")),
        // Days ahead, the guide has a title alone.
        quiz(7200, None),
        Prog { channel: "two", title: "Later", ..quiz(36_000, None) },
    ];
    let (d, _) = dvr(programs, 2).await;
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Quiz"})).await;
    assert_eq!(rule.status, StatusCode::CREATED, "{:?}", rule.body);
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 2).await;
    let untold = list[1]["id"].as_i64().unwrap();
    // It says which episode the second is: the recording does too.
    let start = list[1]["start"].as_i64().unwrap();
    guide_says(
        &d,
        &format!("UPDATE live_programs SET season = 1, episode = 6, subtitle = 'Six' WHERE start = {start}"),
    )
    .await;
    let list = wait_for(&d.app, &d.admin, 10, |l| find(l, untold)["episode"] == 6).await;
    assert_eq!((find(&list, untold)["season"].as_i64(), &find(&list, untold)["subtitle"]), (Some(1), &json!("Six")));
    // A match takes the first's place, and it is on much later, on another
    // channel: recorded there, not the match under its name.
    let start = list[0]["start"].as_i64().unwrap();
    let programs = "UPDATE live_programs SET title = CASE WHEN title = 'Later' THEN 'Quiz' ELSE 'The Match' END, \
                    title_key = CASE WHEN title = 'Later' THEN 'quiz' ELSE 'thematch' END, season = 1, episode = 5";
    guide_says(&d, &format!("{programs} WHERE title = 'Later' OR start = {start}")).await;
    let list =
        wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().iter().any(|r| r["channel_id"] == d.channels[1]))
            .await;
    assert_eq!(told(&list), [("Quiz", d.channels[0]), ("Quiz", d.channels[1])], "{list:#}");
    assert_eq!((list[0]["id"].as_i64(), list[1]["episode"].as_i64()), (Some(untold), Some(5)));
    d.recorder.cancel();
}

#[tokio::test]
async fn one_asked_for_alone_goes_before_a_series() {
    let programs = vec![
        Prog { channel: "one", start: 3600, stop: 7200, title: "Series", ..Prog::default() },
        Prog { channel: "two", start: 3600, stop: 7200, title: "The Film", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 1).await;
    d.app.post("/api/live/rules", &d.admin, json!({"title": "Series"})).await;
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 1).await;
    let series = list[0]["id"].as_i64().unwrap();
    assert_eq!(list[0]["conflict"], false);
    // Asked for later than the series was.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let film = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "The Film").await).await;
    let film = film["id"].as_i64().unwrap();
    let list = wait_for(&d.app, &d.admin, 10, |l| find(l, series)["conflict"] == true).await;
    assert_eq!(find(&list, film)["conflict"], false, "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_program_asked_for_by_name_isnt_recorded_as_the_one_the_guide_had_there() {
    let programs = vec![Prog { channel: "one", start: 3600, stop: 5400, title: "News", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let start = start_of(&d, d.channels[0], "News").await;
    let news = record(&d, &d.admin, d.channels[0], start).await["id"].as_i64().unwrap();
    guide_says(&d, "UPDATE live_programs SET title = 'The Film', title_key = 'thefilm', stop = stop + 3600").await;
    set(&d, json!({"access": "everyone", "recording": "everyone"})).await;
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let film = record(&d, &bob, d.channels[0], start).await;
    assert_eq!((film["title"].as_str(), film["stop"].as_i64()), (Some("The Film"), Some(start + 5400)), "{film}");
    // One recording of what is on then, for both.
    assert_eq!(film["id"].as_i64(), Some(news));
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    assert_eq!(told(&list), [("The Film", d.channels[0])], "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_hidden_channels_recording_takes_no_connection_at_its_time_either() {
    let programs = vec![
        Prog { channel: "one", start: 9, stop: 60, title: "Hidden", ..Prog::default() },
        Prog { channel: "two", start: 12, stop: 60, title: "Shown", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 1).await;
    let hidden = record(&d, &d.admin, d.channels[0], start_of(&d, d.channels[0], "Hidden").await).await;
    let hidden = hidden["id"].as_i64().unwrap();
    let hide = d.app.patch("/api/live/lineup", &d.admin, json!({"ids": [d.channels[0]], "hidden": true})).await;
    assert!(hide.status.is_success(), "{:?} {:?}", hide.status, hide.body);
    let shown = record(&d, &d.admin, d.channels[1], start_of(&d, d.channels[1], "Shown").await).await;
    let shown = shown["id"].as_i64().unwrap();
    wait_for(&d.app, &d.admin, 20, |l| state_of(l, hidden) == "recording").await;
    d.app.state.live.recordings_changed();
    let list = wait_for(&d.app, &d.admin, 20, |l| holding(l, shown)).await;
    assert_eq!(find(&list, hidden)["waiting"], true, "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_series_recordings_to_come_follow_its_options() {
    let at = |start, numbers, new| Prog {
        channel: "one",
        start,
        stop: start + 1800,
        title: "Quiz",
        numbers,
        new,
        ..Prog::default()
    };
    let (d, _) = dvr(vec![at(3600, Some("0.0."), true), at(9000, Some("0.1."), false)], 1).await;
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Quiz", "new_only": false})).await;
    let rule = format!("/api/live/rules/{}", rule.body["id"].as_i64().unwrap());
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 2).await;
    let first = list[0]["id"].as_i64().unwrap();
    // Someone else asks for the first, with more time after it.
    set(&d, json!({"access": "everyone", "recording": "everyone"})).await;
    let (bob, _) = d.app.user(&d.admin, "bob", json!({})).await;
    let more =
        json!({"channel_id": d.channels[0], "start": list[0]["start"], "padding_before": 0, "padding_after": 900});
    assert_eq!(d.app.post("/api/live/recordings", &bob, more).await.body["id"].as_i64(), Some(first));
    let changed = d.app.put(&rule, &d.admin, json!({"padding_before": 0, "padding_after": 600})).await;
    assert_eq!(changed.status, StatusCode::OK, "{:?}", changed.body);
    let list = d.app.get("/api/live/recordings", &d.admin).await.body;
    let padding = |r: &Value| (r["padding_before"].as_i64().unwrap(), r["padding_after"].as_i64().unwrap());
    // Never less than bob asked for.
    assert_eq!((padding(&list[0]), padding(&list[1])), ((60, 900), (0, 600)), "{list:#}");
    // Only new ones: the repeat goes, and comes back with them.
    d.app.put(&rule, &d.admin, json!({"new_only": true})).await;
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 1).await;
    assert_eq!(list[0]["id"].as_i64(), Some(first));
    d.app.put(&rule, &d.admin, json!({"new_only": false, "padding_after": 60})).await;
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 2).await;
    assert_eq!(padding(&list[1]), (0, 60), "{list:#}");
    d.recorder.cancel();
}

#[tokio::test]
async fn a_series_changed_as_the_plan_is_made_records_as_it_is_now() {
    let at = |start, numbers, new| Prog {
        channel: "one",
        start,
        stop: start + 1800,
        title: "Quiz",
        numbers,
        new,
        ..Prog::default()
    };
    let (d, _) = dvr(vec![at(3600, Some("0.0."), true), at(9000, Some("0.1."), false)], 1).await;
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Quiz", "new_only": false})).await;
    let rule = format!("/api/live/rules/{}", rule.body["id"].as_i64().unwrap());
    // Many accounts' series: the plan reads who may record between the
    // series and the recordings, which takes it a while.
    for sql in [
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 400) \
         INSERT INTO users (username, password_hash, created_at) SELECT 'viewer' || i, '', 1 FROM n",
        "INSERT INTO live_recording_rules (user_id, title, title_key, created_at) \
         SELECT id, 'Other', 'other', 1 FROM users WHERE username LIKE 'viewer%'",
    ] {
        sqlx::query(sql).execute(&d.app.state.db.write).await.unwrap();
    }
    for wait in [5, 10, 20, 30, 40] {
        wait_for(&d.app, &d.admin, 20, |l| l.as_array().unwrap().len() == 2).await;
        d.app.state.live.recordings_changed();
        tokio::time::sleep(Duration::from_millis(wait)).await;
        d.app.put(&rule, &d.admin, json!({"new_only": true})).await;
        // The plan being made then is done, and the one after it.
        tokio::time::sleep(Duration::from_secs(1)).await;
        let list = d.app.get("/api/live/recordings", &d.admin).await.body;
        assert_eq!(list.as_array().unwrap().len(), 1, "the repeat came back, changed after {wait} ms: {list:#}");
        d.app.put(&rule, &d.admin, json!({"new_only": false})).await;
    }
    d.recorder.cancel();
}

#[tokio::test]
async fn an_episode_canceled_then_asked_for_alone_stays_when_its_series_is_stopped() {
    let programs = vec![
        Prog { channel: "one", start: 3600, stop: 5400, title: "Quiz", numbers: Some("0.0."), ..Prog::default() },
        Prog { channel: "one", start: 9000, stop: 10_800, title: "Quiz", numbers: Some("0.1."), ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 1).await;
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Quiz", "new_only": false})).await;
    let rule = format!("/api/live/rules/{}", rule.body["id"].as_i64().unwrap());
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 2).await;
    let (first, start) = (list[0]["id"].as_i64().unwrap(), list[0]["start"].as_i64().unwrap());
    let canceled = d.app.delete(&format!("/api/live/recordings/{first}?state=scheduled"), &d.admin).await;
    assert_eq!(canceled.status, StatusCode::NO_CONTENT, "{:?}", canceled.body);
    let again = record(&d, &d.admin, d.channels[0], start).await;
    assert_eq!((again["id"].as_i64(), again["series"].as_bool()), (Some(first), Some(false)), "{again}");
    assert_eq!(d.app.delete(&rule, &d.admin).await.status, StatusCode::NO_CONTENT);
    let list = wait_for(&d.app, &d.admin, 10, |l| l.as_array().unwrap().len() == 1).await;
    assert_eq!((list[0]["id"].as_i64(), state_of(&list, first)), (Some(first), "scheduled"));
    d.recorder.cancel();
}

/// What [`transcoder`] was asked, and is.
#[derive(Clone, Default)]
struct Transcoder {
    /// The files it was asked the keyframes of.
    keyframes: Arc<parking_lot::Mutex<Vec<String>>>,
    /// It reads files: from a second after it is first asked what it is.
    ready: Arc<std::sync::atomic::AtomicBool>,
}

/// A stand-in transcoder that reads any file as H.264 in MPEG-TS.
async fn transcoder() -> (String, Transcoder) {
    use axum::Json;
    use axum::routing::post;
    use pley_transcoder_api as api;
    let asked = Transcoder::default();
    let (keyframes, starting, ready) = (asked.keyframes.clone(), asked.ready.clone(), asked.ready.clone());
    let capabilities = api::Capabilities { ffmpeg_available: true, ffprobe_available: true, ..Default::default() };
    let info = api::TranscoderInfo {
        name: "pley-transcoder".into(),
        version: "9.9.9".into(),
        api_version: api::API_VERSION,
        capabilities,
        ..Default::default()
    };
    let video = api::MediaStream {
        kind: api::StreamKind::Video,
        codec: "h264".into(),
        width: Some(1280),
        height: Some(720),
        bit_depth: Some(8),
        ..Default::default()
    };
    let media = api::MediaInfo {
        container: Some("mpegts".into()),
        duration_ms: Some(1000),
        streams: vec![video],
        ..Default::default()
    };
    let app = Router::new()
        .route(
            "/v1/info",
            get(move || async move {
                if !starting.load(Ordering::SeqCst) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    starting.store(true, Ordering::SeqCst);
                }
                Json(info)
            }),
        )
        .route("/v1/status", get(|| async { Json(api::TranscoderStatus { max_jobs: 8, ..Default::default() }) }))
        .route(
            "/v1/probe",
            post(move || async move {
                if ready.load(Ordering::SeqCst) { Ok(Json(media)) } else { Err(StatusCode::SERVICE_UNAVAILABLE) }
            }),
        )
        .route(
            "/v1/keyframes",
            post(move |Json(req): Json<api::KeyframesRequest>| async move {
                keyframes.lock().push(req.path);
                StatusCode::ACCEPTED
            }),
        );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (base, asked)
}

/// A server whose transcoder is [`transcoder`].
async fn dvr_with_transcoder() -> (Dvr, Transcoder) {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Film", ..Prog::default() }];
    let (base, _) = provider(programs).await;
    let (transcoder, asked) = transcoder().await;
    let app = TestApp::with_config(|c| {
        c.transcoder_url = Some(transcoder);
        c.transcoder_token = Some("shared-secret".into());
    })
    .await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(Duration::from_secs(10)).await);
    let admin = app.setup_admin().await;
    let source = json!({"name": "P", "kind": "m3u", "url": format!("{base}/list.m3u"), "max_connections": 1});
    assert_eq!(app.post("/api/live/sources", &admin, source).await.status, StatusCode::CREATED);
    wait_until_read(&app, &admin).await;
    let recorder = turn_on(&app, &admin).await;
    let one = app.get("/api/live/channels", &admin).await.body[0]["id"].as_i64().unwrap();
    (Dvr { app, admin, channels: [one; 3], recorder }, asked)
}

/// Killed between a recording's end and its item, the server makes it as it
/// starts, while its transcoder does too.
#[tokio::test]
async fn a_recording_done_as_the_server_was_killed_is_read_once_the_transcoder_is_ready() {
    let (mut d, transcoder) = dvr_with_transcoder().await;
    let id = record_and_stop(&d, d.channels[0]).await;
    d.app.state.live.stop_recordings().await;
    sqlx::query("DELETE FROM items").execute(&d.app.state.db.write).await.unwrap();
    transcoder.ready.store(false, Ordering::SeqCst);
    d.app.restart().await;
    d.app.state.transcoder.start();
    d.app.state.live.start_recordings(d.app.state.stopping.child_token());
    let list = wait_for(&d.app, &d.admin, 20, |l| find(l, id)["item_id"].is_i64()).await;
    assert_eq!(find(&list, id)["duration_ms"], 1000, "the file's, not the program's: {list:#}");
    let read: Vec<(Option<String>, bool)> =
        sqlx::query_as("SELECT video_codec, probed FROM media_files").fetch_all(&d.app.state.db.read).await.unwrap();
    assert_eq!(read, [(Some("h264".to_owned()), true)]);
    d.app.state.live.stop_recordings().await;
}

#[tokio::test]
async fn a_recording_done_has_its_keyframes_read_for_its_first_play() {
    let (d, asked) = dvr_with_transcoder().await;
    let id = record_and_stop(&d, d.channels[0]).await;
    for _ in 0..50 {
        if !asked.keyframes.lock().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    let asked: Vec<std::path::PathBuf> = asked.keyframes.lock().iter().map(Into::into).collect();
    assert_eq!(asked, [file_of(&d, id).await]);
    d.recorder.cancel();
}

#[tokio::test]
async fn a_recording_is_deleted_only_as_the_asker_saw_it_and_remembered_from_then() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Long Ago", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let id = record_and_stop(&d, d.channels[0]).await;
    let (uri, file) = (format!("/api/live/recordings/{id}"), file_of(&d, id).await);
    // Asked to stop it, or to cancel it, once it is done: it stays.
    for state in ["recording", "scheduled"] {
        let late = d.app.delete(&format!("{uri}?state={state}"), &d.admin).await;
        assert_eq!(
            (late.status, late.body["code"].as_str()),
            (StatusCode::CONFLICT, Some("state_changed")),
            "{:?}",
            late.body
        );
    }
    assert!(file.is_file());
    // Its folder away, the file may still be there: not deleted.
    let (folder, away) = (recordings(&d), d.app.state.config.data_dir.join("away"));
    std::fs::rename(&folder, &away).unwrap();
    let refused = d.app.delete(&uri, &d.admin).await;
    assert_eq!((refused.status, refused.body["code"].as_str()), (StatusCode::CONFLICT, Some("not_deleted")));
    std::fs::rename(&away, &folder).unwrap();
    // It aired long ago: once deleted it is remembered from now, so that its
    // series doesn't record it again.
    sqlx::query("UPDATE live_recordings SET start = start - 40 * 86400, stop = stop - 40 * 86400, ended_at = ended_at - 40 * 86400")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    assert_eq!(d.app.delete(&format!("{uri}?state=done"), &d.admin).await.status, StatusCode::NO_CONTENT);
    assert!(!file.exists());
    d.app.state.live.recordings_changed();
    tokio::time::sleep(Duration::from_millis(800)).await;
    let deleted = d.app.get("/api/live/recordings?state=deleted", &d.admin).await.body;
    assert_eq!(find(&deleted, id)["reason"], "removed", "{deleted:#}");
    // Forgotten thirty days after.
    sqlx::query("UPDATE live_recordings SET ended_at = ended_at - 31 * 86400")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    d.app.state.live.recordings_changed();
    for _ in 0..50 {
        if d.app.get("/api/live/recordings?state=deleted", &d.admin).await.body == json!([]) {
            d.recorder.cancel();
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("not forgotten");
}

#[tokio::test]
async fn a_recording_moved_as_the_server_stopped_is_done_and_one_in_anothers_place_is_read_anew() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 90, title: "Moved", ..Prog::default() }];
    let (d, _) = dvr(programs, 1).await;
    let first = record_and_stop(&d, d.channels[0]).await;
    let file = file_of(&d, first).await;
    // Tried again after it couldn't be moved, and moved as the server stopped.
    sqlx::query("UPDATE live_recordings SET state = 'failed', reason = 'not_moved', cut_reason = 'stopped'")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    set(&d, json!({})).await;
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, first) == "done").await;
    assert_eq!(find(&list, first)["reason"], "stopped", "{list:#}");

    // Its file deleted by hand, its name goes to another recording, which
    // has nothing of what was read of it.
    sqlx::query("UPDATE media_files SET probed = 1, video_codec = 'before', duration_ms = 1")
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    set(&d, json!({})).await;
    wait_for(&d.app, &d.admin, 20, |l| state_of(l, first) == "missing").await;
    let second = record_and_stop(&d, d.channels[0]).await;
    assert_eq!(file_of(&d, second).await, file);
    let read: Vec<(Option<String>, bool)> =
        sqlx::query_as("SELECT video_codec, probed FROM media_files").fetch_all(&d.app.state.db.read).await.unwrap();
    assert_eq!(read, [(None, false)]);
    d.recorder.cancel();
}

#[tokio::test]
async fn a_series_lets_go_of_none_its_owner_is_watching() {
    let programs = vec![
        Prog { channel: "one", start: -5, stop: 90, title: "Daily", ..Prog::default() },
        Prog { channel: "two", start: -4, stop: 90, title: "Daily", ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 2).await;
    let older = record_and_stop(&d, d.channels[0]).await;
    let latest = record_and_stop(&d, d.channels[1]).await;
    set(&d, json!({"access": "everyone", "recording": "everyone"})).await;
    let (bob, bob_id) = d.app.user(&d.admin, "bob", json!({})).await;
    let rule = d.app.post("/api/live/rules", &bob, json!({"title": "Daily"})).await.body["id"].as_i64().unwrap();
    sqlx::query("UPDATE live_recording_owners SET user_id = ?, rule_id = ?")
        .bind(bob_id)
        .bind(rule)
        .execute(&d.app.state.db.write)
        .await
        .unwrap();
    let list = d.app.get("/api/live/recordings", &bob).await.body;
    let item = find(&list, older)["item_id"].as_i64().unwrap();
    let caps = json!({"containers": ["mpegts"], "video_codecs": ["h264"], "audio_codecs": ["aac"]});
    let playing = d.app.post("/api/playback", &bob, json!({"item_id": item, "caps": caps})).await;
    assert_eq!(playing.status, StatusCode::OK, "{:?}", playing.body);
    let session = playing.body["session_id"].as_str().unwrap().to_owned();
    // He watches the older one as his series comes to keep the latest alone.
    d.app.put(&format!("/api/live/rules/{rule}"), &bob, json!({"keep_latest": 1})).await;
    tokio::time::sleep(Duration::from_secs(2)).await;
    let list = d.app.get("/api/live/recordings", &bob).await.body;
    assert_eq!((state_of(&list, older), state_of(&list, latest)), ("done", "done"), "{list:#}");
    assert_eq!(d.app.get(&format!("/api/items/{item}"), &bob).await.status, StatusCode::OK);
    // Once he is done, it goes, and says why.
    assert!(d.app.delete(&format!("/api/playback/{session}"), &bob).await.status.is_success());
    set(&d, json!({})).await;
    let list = wait_for(&d.app, &d.admin, 20, |l| state_of(l, older) == "deleted").await;
    assert_eq!(
        (find(&list, older)["reason"].as_str(), state_of(&list, latest)),
        (Some("series_kept"), "done"),
        "{list:#}"
    );
    d.recorder.cancel();
}

#[tokio::test]
async fn recordings_whose_channel_is_gone_take_no_ones_place() {
    let programs = vec![Prog { channel: "one", start: -5, stop: 120, title: "On now", ..Prog::default() }];
    let (d, _) = dvr(programs, 0).await;
    // Eight under way when their source's channels went (its address changed):
    // each waits for its channel until its program is over. Put there with
    // whom they are for at once: one for nobody is let go of.
    let at = pley::util::now();
    let mut tx = d.app.state.db.write.begin().await.unwrap();
    for n in 0..8 {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO live_recordings (channel_name, title, title_key, start, stop, padding_before, padding_after, \
             state, started_at, created_at) \
             VALUES ('Gone', 'Gone ' || ?1, 'gone' || ?1, ?2 - 5, ?2 + 120, 0, 0, 'recording', ?2 - 5, ?2 - 5) \
             RETURNING id",
        )
        .bind(n)
        .bind(at)
        .fetch_one(&mut *tx)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO live_recording_owners (recording_id, user_id, created_at) \
             SELECT ?, id, ? FROM users WHERE is_admin",
        )
        .bind(id)
        .bind(at)
        .execute(&mut *tx)
        .await
        .unwrap();
    }
    tx.commit().await.unwrap();
    let waiting = |l: &Value| l.as_array().unwrap().iter().filter(|r| r["waiting"] == true).count();
    wait_for(&d.app, &d.admin, 20, |l| waiting(l) == 8).await;
    let id = record_now(&d.app, &d.admin, d.channels[0]).await;
    wait_for(&d.app, &d.admin, 20, |l| holding(l, id)).await;
    d.recorder.cancel();
}

#[tokio::test]
async fn a_source_at_a_new_address_keeps_its_channels_and_their_recordings() {
    let programs = vec![
        Prog { channel: "one", start: 12, stop: 20, title: "Soon", ..Prog::default() },
        Prog { channel: "two", start: 3600, stop: 5400, title: "Later", ..Prog::default() },
        Prog { channel: "two", start: 7200, stop: 9000, title: "Weekly", new: true, ..Prog::default() },
    ];
    let (d, _) = dvr(programs, 2).await;
    let [one, two, _] = d.channels;
    let soon = record(&d, &d.admin, one, start_of(&d, one, "Soon").await).await["id"].as_i64().unwrap();
    let later = record(&d, &d.admin, two, start_of(&d, two, "Later").await).await["id"].as_i64().unwrap();
    let rule = d.app.post("/api/live/rules", &d.admin, json!({"title": "Weekly", "channel_id": two})).await;
    assert_eq!(rule.status, StatusCode::CREATED, "{:?}", rule.body);
    let liked = d.app.put(&format!("/api/live/channels/{two}/favorite"), &d.admin, json!({})).await;
    assert_eq!(liked.status, StatusCode::NO_CONTENT);

    let source = d.app.get("/api/live/sources", &d.admin).await.body[0].clone();
    let id = source["id"].as_i64().unwrap();
    let moved = source["url"].as_str().unwrap().replace("list.m3u", "moved.m3u");
    let input = json!({"name": "P", "kind": "m3u", "url": moved, "max_connections": 2});
    let saved = d.app.put(&format!("/api/live/sources/{id}"), &d.admin, input).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    tokio::time::sleep(Duration::from_secs(2)).await;
    wait_until_read(&d.app, &d.admin).await;

    let listed = d.app.get("/api/live/channels", &d.admin).await.body;
    let list = wait_for(&d.app, &d.admin, 40, |l| !matches!(state_of(l, soon), "scheduled" | "recording")).await;
    assert_eq!(state_of(&list, soon), "done", "{list:#}");
    let ids: Vec<i64> = listed.as_array().unwrap().iter().map(|c| c["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, d.channels, "the same channels");
    assert_eq!(listed[1]["favorite"], true, "{listed:#}");
    assert_eq!(find(&list, later)["channel_id"], two);
    d.recorder.cancel();
}

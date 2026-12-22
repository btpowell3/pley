//! Settings → Troubleshooting (docs/API.md, "System"): the checks, the
//! last plays, the log and the report.

use crate::common;

use std::path::Path;

use axum::Json;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use pley_transcoder_api::{API_VERSION, Capabilities, EncoderInfo, HwAccel, TranscoderInfo, VideoCodec};
use serde_json::{Value, json};

use common::TestApp;

/// `(status, reason)` of the checks named `id`.
fn checks(found: &Value, id: &str) -> Vec<(String, String)> {
    let text = |check: &Value, field: &str| check[field].as_str().unwrap().to_owned();
    let all = found["checks"].as_array().unwrap().iter().filter(|check| check["id"] == id);
    all.map(|check| (text(check, "status"), text(check, "reason"))).collect()
}

fn one(status: &str, reason: &str) -> Vec<(String, String)> {
    vec![(status.into(), reason.into())]
}

fn write_log(app: &TestApp, text: &str) {
    let path = app.state.config.log_file();
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[tokio::test]
async fn library_folders_are_looked_into_only_when_asked() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let fresh = app.get("/api/system/diagnostics", &admin).await;
    assert_eq!(fresh.status, StatusCode::OK, "{:?}", fresh.body);
    assert_eq!(checks(&fresh.body, "libraries"), one("note", "none"));
    assert_eq!(checks(&fresh.body, "secret_key"), one("ok", "ok"));
    let disk = fresh.body["checks"].as_array().unwrap().iter().find(|check| check["id"] == "disk").unwrap();
    assert_eq!(disk["values"]["place"], "data");
    assert!(disk["values"]["total"].as_u64().unwrap() > 0);
    // Kept for a while.
    let again = app.get("/api/system/diagnostics", &admin).await;
    assert_eq!(again.body, fresh.body);

    app.media_file("movies/Clip (2001)/Clip (2001).mkv", 10);
    app.library(&admin, "Films", "movies", "movies").await;
    let look = async || app.post("/api/system/diagnostics", &admin, json!({})).await.body;
    let found = look().await;
    assert_eq!((checks(&found, "libraries"), &found["folders_checked"]), (one("ok", "ok"), &json!(true)));
    // The worst first.
    let order = ["error", "warning", "note", "unknown", "ok"];
    let place = |check: &Value| order.iter().position(|status| check["status"] == *status).unwrap();
    assert!(found["checks"].as_array().unwrap().is_sorted_by_key(place), "{found}");

    let folder = app.media.path().join("movies");
    std::fs::rename(&folder, app.media.path().join("away")).unwrap();
    let kept = app.get("/api/system/diagnostics", &admin).await.body;
    assert_eq!(checks(&kept, "libraries"), one("ok", "ok"), "opening the page asks no folder");
    let found = look().await;
    assert_eq!(checks(&found, "libraries"), one("error", "missing"));
    let check = found["checks"].as_array().unwrap().iter().find(|check| check["reason"] == "missing").unwrap();
    assert_eq!(check["values"], json!({ "library": "Films", "folder": app.media_path("movies") }));

    // Where a drive was mounted.
    std::fs::create_dir(&folder).unwrap();
    assert_eq!(checks(&look().await, "libraries"), one("error", "empty"));
    std::fs::remove_dir(&folder).unwrap();
    std::fs::rename(app.media.path().join("away"), &folder).unwrap();
    assert_eq!(checks(&look().await, "libraries"), one("ok", "ok"));
}

#[tokio::test]
async fn what_the_last_scan_could_not_reach_is_told() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Clip (2001)/Clip (2001).mkv", 10);
    let library = app.library(&admin, "Films", "movies", "movies").await;
    std::fs::rename(app.media.path().join("movies"), app.media.path().join("away")).unwrap();
    app.post(&format!("/api/libraries/{library}/scan"), &admin, json!({})).await;
    app.wait_for_scans().await;
    let found = app.get("/api/system/diagnostics", &admin).await.body;
    assert_eq!(checks(&found, "libraries"), one("error", "offline"), "{found}");
}

/// A look opens the library's folder, not those in it: what the scan
/// couldn't read there is still said.
#[cfg(unix)]
#[tokio::test]
async fn a_look_does_not_clear_what_the_scan_could_not_read() {
    use std::os::unix::fs::PermissionsExt;
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Clip (2001)/Clip (2001).mkv", 10);
    app.media_file("movies/Locked/Other (2002).mkv", 10);
    let locked = app.media.path().join("movies/Locked");
    let mode = |mode| std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(mode)).unwrap();
    mode(0o000);
    if std::fs::read_dir(&locked).is_ok() {
        // Root reads it all the same.
        return;
    }
    app.library(&admin, "Films", "movies", "movies").await;
    let found = app.get("/api/system/diagnostics", &admin).await.body;
    let looked = app.post("/api/system/diagnostics", &admin, json!({})).await.body;
    mode(0o755);
    assert_eq!(checks(&found, "libraries"), one("warning", "partly_unreadable"), "{found}");
    assert_eq!(checks(&looked, "libraries"), one("warning", "partly_unreadable"), "{looked}");
}

/// What scans found is forgotten with a restart: that isn't "fine".
#[tokio::test]
async fn nothing_is_known_of_the_libraries_until_a_scan_or_a_look() {
    let mut app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Clip (2001)/Clip (2001).mkv", 10);
    let library = app.library(&admin, "Films", "movies", "movies").await;
    let libraries = async |app: &TestApp| checks(&app.get("/api/system/diagnostics", &admin).await.body, "libraries");
    assert_eq!(libraries(&app).await, one("ok", "ok"));
    app.restart().await;
    assert_eq!(libraries(&app).await, one("unknown", "unseen"));
    let looked = app.post("/api/system/diagnostics", &admin, json!({})).await.body;
    assert_eq!(checks(&looked, "libraries"), one("ok", "ok"));

    app.restart().await;
    app.post(&format!("/api/libraries/{library}/scan"), &admin, json!({})).await;
    app.wait_for_scans().await;
    assert_eq!(libraries(&app).await, one("ok", "ok"));
}

/// A transcoder elsewhere whose FFmpeg found `encoders`.
async fn with_encoders(encoders: &[(&str, HwAccel)]) -> (TestApp, String) {
    let encoder = |&(name, accel): &(&str, HwAccel)| EncoderInfo {
        name: name.into(),
        codec: VideoCodec::H264,
        hardware: accel != HwAccel::None,
        accel,
        main10: false,
        low_power: false,
        reorder_frames: None,
    };
    let info = TranscoderInfo {
        api_version: API_VERSION,
        version: "1.2.3".into(),
        capabilities: Capabilities {
            ffmpeg_available: true,
            ffprobe_available: true,
            encoders: encoders.iter().map(encoder).collect(),
            ..Default::default()
        },
        ..Default::default()
    };
    let router = Router::new().route("/v1/info", get(move || async move { Json(info) }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
    let app = TestApp::with_config(|config| config.transcoder_url = Some(base)).await;
    app.state.transcoder.start();
    assert!(app.state.transcoder.wait_ready(std::time::Duration::from_secs(10)).await);
    let admin = app.setup_admin().await;
    (app, admin)
}

#[tokio::test]
async fn what_converts_video_is_named() {
    let (app, admin) = with_encoders(&[("h264_qsv", HwAccel::Qsv), ("libx264", HwAccel::None)]).await;
    let hardware = async |settings: Value| {
        assert_eq!(app.put("/api/settings", &admin, settings).await.status, StatusCode::OK);
        let found = app.post("/api/system/diagnostics", &admin, json!({})).await.body;
        // Another version is as good, started apart from Pley.
        assert_eq!(checks(&found, "transcoder"), one("ok", "ok"));
        checks(&found, "hardware")
    };
    assert_eq!(hardware(json!({ "hwaccel": "auto" })).await, one("ok", "ok"));
    assert_eq!(hardware(json!({ "hwaccel": "none" })).await, one("ok", "software"));
    assert_eq!(hardware(json!({ "transcode_video": false })).await, one("note", "video_off"));

    let (app, admin) = with_encoders(&[("libx264", HwAccel::None)]).await;
    let found = app.get("/api/system/diagnostics", &admin).await.body;
    assert_eq!(checks(&found, "hardware"), one("note", "none_found"));
    // Chosen while there was a GPU for it: the API refuses it now.
    let patch = serde_json::from_value(json!({ "hwaccel": "nvenc" })).unwrap();
    app.state.settings.update(&app.state.db, patch).await.unwrap();
    let found = app.post("/api/system/diagnostics", &admin, json!({})).await.body;
    assert_eq!(checks(&found, "hardware"), one("warning", "unavailable"));
}

#[tokio::test]
async fn the_last_plays_say_how_they_went() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Clip (2001)/Clip (2001).mkv", 10);
    let library = app.library(&admin, "Films", "movies", "movies").await;
    let item = app.ids(library, &admin).await["Clip"];
    assert_eq!(app.get("/api/system/plays", &admin).await.body, json!([]));
    let play = async |body: Value| app.post("/api/playback", &admin, body).await.status;
    assert_eq!(play(json!({ "item_id": item, "mode": "direct", "device_kind": "tv" })).await, StatusCode::OK);
    let again = json!({ "item_id": item, "mode": "transcode", "max_bitrate": 4000, "device_name": "Den",
        "fallback_reason": "unplayable", "player_error": "NOT_SUPPORTED" });
    assert_eq!(play(again).await, StatusCode::SERVICE_UNAVAILABLE);
    let plays = app.get("/api/system/plays", &admin).await.body;
    let (failed, direct) = (&plays[0], &plays[1]);
    assert_eq!((&direct["method"], &direct["failure"]), (&json!("direct"), &Value::Null), "{direct}");
    assert_eq!((&direct["title"], &direct["device_kind"]), (&json!("Clip (2001)"), &json!("tv")));
    assert_eq!((&failed["method"], &failed["failure"]["code"]), (&Value::Null, &json!("unavailable")), "{failed}");
    assert_eq!((&failed["user"], &failed["device"]), (&json!("admin"), &json!("Den")));
    assert_eq!((&failed["after"], &failed["player_error"]), (&json!("unplayable"), &json!("NOT_SUPPORTED")));
    assert_eq!(failed["max_bitrate"], 4000);
}

#[tokio::test]
async fn the_log_is_read_in_pages() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let none = app.get("/api/system/logs", &admin).await;
    assert_eq!((none.status, &none.body["entries"], &none.body["files"]), (StatusCode::OK, &json!([]), &json!([])));
    assert_eq!(none.body["debug"], json!({ "available": false, "until": null }));

    let line = |n: usize, level: &str| format!("2026-12-21T10:00:0{n}.000001Z {level:>5} number {n}\n");
    let text = line(1, "INFO") + &line(2, "WARN") + &line(3, "ERROR") + &line(4, "INFO");
    write_log(&app, &text);
    let first = app.get("/api/system/logs?limit=3", &admin).await.body;
    let said = |page: &Value| -> Vec<String> {
        page["entries"].as_array().unwrap().iter().map(|e| e["message"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(said(&first), ["number 4", "number 3", "number 2"]);
    assert_eq!(
        first["entries"][1],
        json!({ "at": "2026-12-21T10:00:03.000001Z", "level": "error", "message": "number 3" })
    );
    let next = format!("/api/system/logs?before={}", first["before"].as_str().unwrap());
    assert_eq!(said(&app.get(&next, &admin).await.body), ["number 1"]);
    assert_eq!(said(&app.get("/api/system/logs?level=warn", &admin).await.body), ["number 3", "number 2"]);
    assert_eq!(said(&app.get("/api/system/logs?q=NUMBER%204", &admin).await.body), ["number 4"]);
    let long = format!("/api/system/logs?q={}", "a".repeat(201));
    for uri in ["/api/system/logs?level=loud", &long] {
        assert_eq!(app.get(uri, &admin).await.status, StatusCode::BAD_REQUEST, "{uri}");
    }

    let file = app.get("/api/system/logs/0", &admin).await;
    assert_eq!((file.status, file.text()), (StatusCode::OK, text));
    assert_eq!(file.headers["content-type"], "text/plain; charset=utf-8");
    assert_eq!(file.headers["content-disposition"], "attachment; filename=\"pley.log\"");
    for missing in [1, 4, 99] {
        assert_eq!(app.get(&format!("/api/system/logs/{missing}"), &admin).await.status, StatusCode::NOT_FOUND);
    }
    let debug = app.put("/api/system/logs/debug", &admin, json!({ "on": true })).await;
    assert_eq!(debug.status, StatusCode::SERVICE_UNAVAILABLE, "tests log to no file");
}

#[tokio::test]
async fn only_administrators_see_it() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (user, _) = app.user(&admin, "bob", json!({})).await;
    write_log(&app, "2026-12-21T10:00:01.000001Z  INFO x\n");
    for path in ["diagnostics", "plays", "logs", "logs/0", "report"] {
        let uri = format!("/api/system/{path}");
        assert_eq!(app.get(&uri, &user).await.status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(app.get(&uri, "").await.status, StatusCode::UNAUTHORIZED, "{uri}");
    }
    assert_eq!(app.post("/api/system/diagnostics", &user, json!({})).await.status, StatusCode::FORBIDDEN);
    let on = json!({ "on": true });
    assert_eq!(app.put("/api/system/logs/debug", &user, on).await.status, StatusCode::FORBIDDEN);
}

/// Everything private the server knows, put where the report could take it
/// from: its log, its libraries, its plays.
#[tokio::test]
async fn the_report_names_no_one() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.user(&admin, "marguerite", json!({ "display_name": "Aunt Maggie" })).await;
    app.media_file("secret folder/Clip (2001)/Clip (2001).mkv", 10);
    let library = app.library(&admin, "Holiday tapes", "movies", "secret folder").await;
    let item = app.ids(library, &admin).await["Clip"];
    app.post("/api/playback", &admin, json!({ "item_id": item, "mode": "transcode", "device_name": "Den TV" })).await;
    let settings = json!({
        "server_name": "Attic", "tmdb_api_key": "tmdb-key-0123", "radarr_url": "http://radarr.lan:7878",
        "radarr_api_key": "radarr-key-0123", "proxy_addresses": ["https://films.example.net:9999"],
    });
    let saved = app.put("/api/settings", &admin, settings).await;
    assert_eq!(saved.status, StatusCode::OK, "{:?}", saved.body);
    sqlx::query(
        "INSERT INTO live_sources (uid, name, kind, url, username, password, created_at)
         VALUES ('u1', 'Cousin''s TV', 'xtream', 'http://tv.example.org:8080', 'cousin77', 'hunter22', 0)",
    )
    .execute(&app.state.db.write)
    .await
    .unwrap();
    let invite = app.post("/api/invites", &admin, json!({})).await.body["code"].as_str().unwrap().to_owned();
    let private = [
        "marguerite",
        "Aunt Maggie",
        "secret folder",
        "Clip",
        "Holiday",
        "Den TV",
        "Attic",
        "tmdb-key-0123",
        "radarr.lan",
        "radarr-key-0123",
        "films.example.net",
        "Cousin's TV",
        "tv.example.org",
        "cousin77",
        "hunter22",
        "192.168.7.8",
        "ann@example.com",
        &invite,
    ];
    let mut log = String::new();
    // What a log line says of a title, a library or a device by name alone
    // can't be told from other words.
    let unknown = ["Clip", "Holiday", "Den TV", "secret folder"];
    for (n, private) in private.iter().enumerate().filter(|(_, private)| !unknown.contains(private)) {
        log += &format!("2026-12-21T10:00:{n:02}.000001Z  WARN number {n}: {private} didn't answer\n");
    }
    log += &format!("2026-12-21T10:01:00.000001Z ERROR cannot read {}\n", app.media_path("secret folder/Clip (2001)"));
    log += "2026-12-21T10:01:01.000001Z  INFO an info line\n";
    write_log(&app, &log);

    let report = app.get("/api/system/report", &admin).await.body["text"].as_str().unwrap().to_owned();
    let with_log = app.get("/api/system/report?log=1", &admin).await.body["text"].as_str().unwrap().to_owned();
    for private in private {
        assert!(!report.contains(private) && !with_log.contains(private), "{private} in:\n{with_log}");
    }
    let data = app.state.config.data_dir.to_string_lossy().into_owned();
    assert!(!with_log.contains(&data) && !with_log.contains(Path::new(&data).file_name().unwrap().to_str().unwrap()));
    assert!(
        !report.contains("didn't answer") && with_log.contains("WARN number 1: <name> didn't answer"),
        "{with_log}"
    );
    assert!(!with_log.contains("an info line"));
    for part in [env!("CARGO_PKG_VERSION"), "Health", "hwaccel auto", "failed (unavailable)", "https port 9999"] {
        assert!(report.contains(part), "{part} not in:\n{report}");
    }
    assert!(with_log.contains("cannot read <path>"), "{with_log}");

    // What isn't known can't be taken out: the log stays out, and says so.
    sqlx::query("ALTER TABLE live_sources RENAME TO gone").execute(&app.state.db.write).await.unwrap();
    let without = app.get("/api/system/report?log=1", &admin).await.body["text"].as_str().unwrap().to_owned();
    assert!(without.contains("left out: ") && !without.contains("didn't answer"), "{without}");
    for private in private {
        assert!(!without.contains(private), "{private} in:\n{without}");
    }
}

//! Subtitles people add to a title: uploaded from the web app, or found on
//! OpenSubtitles (a local stand-in here, answering with the fixtures in
//! `tests/fixtures/opensubtitles`). They are kept in the data folder and
//! listed as the file's own external tracks, to every client.

use crate::common;

use std::net::SocketAddr;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use parking_lot::Mutex;
use serde_json::{Value, json};

use common::TestApp;

const SEARCH: &str = include_str!("fixtures/opensubtitles/search.json");
const QUOTA: &str = include_str!("fixtures/opensubtitles/download_quota.json");
const SRT: &str = "1\r\n00:00:01,000 --> 00:00:02,000\r\nHello\r\n";

// ------------------------------------------------------------------ OpenSubtitles

/// A request: what was asked, with its Api-Key, User-Agent and Authorization.
type Asked = (String, String, String, String);

#[derive(Clone, Default)]
struct Mock {
    /// "GET /os/subtitles?…" and the rest, for every request.
    requests: Arc<Mutex<Vec<Asked>>>,
    /// The next download is over the day's quota.
    quota: Arc<Mutex<bool>>,
}

impl Mock {
    fn requested(&self, prefix: &str) -> Vec<Asked> {
        self.requests.lock().iter().filter(|r| r.0.starts_with(prefix)).cloned().collect()
    }
}

async fn record(State(mock): State<Mock>, req: Request<Body>, next: axum::middleware::Next) -> Response {
    let line = {
        let header = |name: &str| req.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_owned();
        (format!("{} {}", req.method(), req.uri()), header("api-key"), header("user-agent"), header("authorization"))
    };
    mock.requests.lock().push(line);
    next.run(req).await
}

async fn start_mock() -> (Mock, String) {
    let mock = Mock::default();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    let base = format!("http://{addr}");
    let link_base = base.clone();
    let app = Router::new()
        .route(
            "/os/subtitles",
            get(|headers: HeaderMap| async move {
                if headers.get("api-key").is_some_and(|k| k == "wrong") {
                    return (StatusCode::UNAUTHORIZED, "{}").into_response();
                }
                ([(header::CONTENT_TYPE, "application/json")], SEARCH).into_response()
            }),
        )
        .route(
            "/os/login",
            post(|axum::Json(body): axum::Json<Value>| async move {
                if body["password"] == json!("right") {
                    axum::Json(json!({"token": "jwt-1", "base_url": "api.opensubtitles.com", "status": 200}))
                        .into_response()
                } else {
                    (StatusCode::UNAUTHORIZED, "{}").into_response()
                }
            }),
        )
        .route(
            "/os/download",
            post(move |State(mock): State<Mock>, axum::Json(body): axum::Json<Value>| {
                let base = link_base.clone();
                async move {
                    if std::mem::take(&mut *mock.quota.lock()) {
                        return (StatusCode::NOT_ACCEPTABLE, QUOTA).into_response();
                    }
                    let id = body["file_id"].as_i64().unwrap();
                    let name = if id == 2081045 { "Joker.2019.SDH.ass" } else { "Joker.2019.1080p.BluRay.x264-SPARKS.srt" };
                    axum::Json(json!({
                        "link": format!("{base}/os/file/{id}"),
                        "file_name": name,
                        "requests": 1,
                        "remaining": 99,
                    }))
                    .into_response()
                }
            }),
        )
        .route(
            "/os/file/{id}",
            get(|Path(id): Path<i64>| async move {
                match id {
                    // Windows-1252, as many older subtitles are.
                    1923552 | 4934512 => b"1\r\n00:00:01,000 --> 00:00:02,000\r\nGar\xe7on!\r\n".to_vec(),
                    2081045 => b"[Script Info]\nScriptType: v4.00+\n\n[Events]\nFormat: Layer, Start, End, Style, Text\nDialogue: 0,0:00:01.00,0:00:02.00,Default,[DOOR SLAMS]\n".to_vec(),
                    _ => b"not subtitles".to_vec(),
                }
            }),
        )
        .layer(axum::middleware::from_fn_with_state(mock.clone(), record))
        .with_state(mock.clone());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (mock, base)
}

struct World {
    app: TestApp,
    mock: Mock,
    admin: String,
    joker: i64,
    file: i64,
}

/// pley with OpenSubtitles at the stand-in (the other providers too; they
/// are never asked here) and a movie library with "Joker", whose IMDb id is
/// known.
async fn world() -> World {
    let (mock, base) = start_mock().await;
    let app = TestApp::with_config(|c| {
        c.metadata_endpoints = Some(pley::providers::Endpoints {
            tvmaze: format!("{base}/tvmaze"),
            tvdb: format!("{base}/tvdb"),
            musicbrainz: format!("{base}/mb"),
            cover_art: format!("{base}/caa"),
            fanart: format!("{base}/fanart"),
            tmdb: format!("{base}/tmdb"),
            tmdb_images: format!("{base}/tmdb-images"),
            opensubtitles: format!("{base}/os"),
            audnexus: format!("{base}/audnexus"),
            openlibrary: format!("{base}/ol"),
            openlibrary_covers: format!("{base}/olcovers"),
        });
    })
    .await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Joker (2019)/Joker (2019).mkv", 200_000);
    let library = app.library(&admin, "Movies", "movies", "movies").await;
    let joker = app.ids(library, &admin).await["Joker"];
    sqlx::query("UPDATE items SET imdb_id = 'tt7286456' WHERE id = ?")
        .bind(joker)
        .execute(&app.state.db.write)
        .await
        .unwrap();
    let file = app.file_of(joker).await;
    World { app, mock, admin, joker, file }
}

/// A `multipart/form-data` body of these parts (name, file name, contents).
fn form(parts: &[(&str, Option<&str>, &[u8])]) -> (String, Vec<u8>) {
    let boundary = "----pley-test-boundary";
    let mut body = Vec::new();
    for (name, filename, data) in parts {
        body.extend(format!("--{boundary}\r\n").bytes());
        match filename {
            Some(f) => body
                .extend(format!("Content-Disposition: form-data; name=\"{name}\"; filename=\"{f}\"\r\n\r\n").bytes()),
            None => body.extend(format!("Content-Disposition: form-data; name=\"{name}\"\r\n\r\n").bytes()),
        }
        body.extend_from_slice(data);
        body.extend(b"\r\n");
    }
    body.extend(format!("--{boundary}--\r\n").bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

async fn upload(app: &TestApp, token: &str, item: i64, parts: &[(&str, Option<&str>, &[u8])]) -> common::Reply {
    let (content_type, body) = form(parts);
    app.send_body(Method::POST, &format!("/api/items/{item}/subtitles"), token, &content_type, body).await
}

/// The subtitle streams of a title's first file, as its page lists them.
async fn listed(app: &TestApp, token: &str, item: i64) -> Vec<Value> {
    let detail = app.get(&format!("/api/items/{item}"), token).await;
    let streams = detail.body["files"][0]["streams"].as_array().cloned().unwrap_or_default();
    streams.into_iter().filter(|s| s["kind"] == json!("subtitle")).collect()
}

#[tokio::test]
async fn uploaded_subtitles_are_kept_in_the_data_folder_and_listed_as_the_files_own() {
    let w = world().await;
    let (app, admin, joker, file) = (&w.app, w.admin.as_str(), w.joker, w.file);
    // UTF-16 with its byte order mark, named from a Windows path.
    let utf16: Vec<u8> = [0xFF, 0xFE]
        .into_iter()
        .chain("1\r\n00:00:01,000 --> 00:00:02,000\r\nCafé\r\n".encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let added = upload(
        app,
        admin,
        joker,
        &[("file", Some("C:\\Subs\\Joker.Commentary.srt"), &utf16), ("language", None, b"fr")],
    )
    .await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.text());
    assert_eq!(
        added.body,
        json!({
            "index": 9000,
            "codec": "subrip",
            "language": "fre",
            "title": "Joker.Commentary",
            "default": false,
            "forced": false,
            "external": true,
            "text_based": true,
            "url": format!("/api/files/{file}/subtitles/9000.vtt"),
            "added": true,
            "deletable": true,
        })
    );
    // In the data folder, as UTF-8; nothing next to the film.
    let data = app.state.config.added_subtitles_dir().join(file.to_string());
    let kept: Vec<_> = std::fs::read_dir(&data).unwrap().flatten().map(|e| e.path()).collect();
    assert_eq!(kept.len(), 1);
    assert!(std::fs::read_to_string(&kept[0]).unwrap().contains("Café"));
    let folder = app.media.path().join("movies/Joker (2019)");
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 1, "only the film");

    // WebVTT named .srt, forced, for SDH: the next index.
    let vtt = b"WEBVTT\n\n00:01.000 --> 00:02.000\nHi\n";
    let second = upload(
        app,
        admin,
        joker,
        &[
            ("file", Some("signs.srt"), vtt),
            ("language", None, b"English"),
            ("forced", None, b"true"),
            ("hearing_impaired", None, b"1"),
        ],
    )
    .await;
    assert_eq!(second.status, StatusCode::CREATED, "{}", second.text());
    assert_eq!(
        (&second.body["index"], &second.body["codec"], &second.body["forced"]),
        (&json!(9001), &json!("webvtt"), &json!(true))
    );
    let streams = listed(app, admin, joker).await;
    let indexes: Vec<&Value> = streams.iter().map(|s| &s["index"]).collect();
    assert_eq!(indexes, [&json!(9000), &json!(9001)]);
    assert!(streams.iter().all(|s| s["added"] == json!(true) && s["external"] == json!(true)));

    // Files that aren't subtitles pley takes, or that are too big, aren't.
    let bad = [
        (&[("file", Some("x.srt"), b"hello".as_slice()), ("language", None, b"en".as_slice())][..], "not subtitles"),
        (&[("file", Some("x.sub"), SRT.as_bytes()), ("language", None, b"en")][..], "not a format taken"),
        (&[("file", Some("x.srt"), SRT.as_bytes())][..], "no language"),
        (&[("file", Some("x.srt"), SRT.as_bytes()), ("language", None, b"not a language")][..], "a wrong language"),
        (&[("language", None, b"en".as_slice())][..], "no file"),
    ];
    for (parts, why) in bad {
        assert_eq!(upload(app, admin, joker, parts).await.status, StatusCode::BAD_REQUEST, "{why}");
    }
    let big = SRT.repeat(2 * 1024 * 1024 / SRT.len() + 1);
    let too_big =
        upload(app, admin, joker, &[("file", Some("big.srt"), big.as_bytes()), ("language", None, b"en")]).await;
    assert!(matches!(too_big.status, StatusCode::BAD_REQUEST | StatusCode::PAYLOAD_TOO_LARGE), "{}", too_big.status);
    assert_eq!(listed(app, admin, joker).await.len(), 2);

    // The Jellyfin-compatible API lists them and serves them, as WebVTT or SubRip.
    let (item, source) = (app.jf_item(joker), app.jf_source(file, admin).await);
    for name in ["Stream.vtt", "Stream.srt"] {
        let stream = app.jf(Method::GET, &format!("/Videos/{item}/{source}/Subtitles/9000/{name}"), "", None).await;
        assert_eq!(stream.status, StatusCode::OK, "{name}");
        assert!(stream.text().contains("Café"), "{}", stream.text());
    }
    let meta = app.jf_json(&format!("/Items/{item}"), admin).await.to_string();
    assert!(meta.contains(&format!("/Videos/{item}/{source}/Subtitles/9001/Stream.")), "{meta}");
}

/// Subtitles added without naming a file go to the version the user
/// picked last, else the first; from a Jellyfin app too, which lists that
/// version first.
#[tokio::test]
async fn subtitles_added_without_a_file_go_to_the_version_picked() {
    let w = world().await;
    let (app, admin) = (&w.app, w.admin.as_str());
    app.media_file("pairs/Pair (2018)/Pair (2018) {edition-Theatrical}.mkv", 4000);
    app.media_file("pairs/Pair (2018)/Pair (2018) {edition-Final Cut}.mkv", 4500);
    let library = app.library(admin, "Pairs", "movies", "pairs").await;
    let pair = app.ids(library, admin).await["Pair"];
    let files: Vec<i64> = sqlx::query_scalar("SELECT id FROM media_files WHERE item_id = ? ORDER BY id")
        .bind(pair)
        .fetch_all(&app.state.db.read)
        .await
        .unwrap();
    let srt = b"1\n00:00:01,000 --> 00:00:02,000\nHi\n";
    let parts: &[(&str, Option<&str>, &[u8])] = &[("file", Some("pair.srt"), srt), ("language", None, b"en")];
    let added_to = async |file: i64| -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM added_subtitles WHERE file_id = ?")
            .bind(file)
            .fetch_one(&app.state.db.read)
            .await
            .unwrap()
    };
    // The second, then the first again, which forgets the pick.
    for picked in [files[1], files[0]] {
        let chose = app.put(&format!("/api/items/{pair}/version"), admin, json!({"file_id": picked})).await;
        assert_eq!(chose.status, StatusCode::NO_CONTENT, "{:?}", chose.body);
        let added = upload(app, admin, pair, parts).await;
        assert_eq!(added.status, StatusCode::CREATED, "{}", added.text());
        let url = added.body["url"].as_str().unwrap();
        assert!(url.starts_with(&format!("/api/files/{picked}/")), "{url}");
        let before = added_to(picked).await;
        let data = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, srt);
        let body = json!({"Language": "fre", "Format": "srt", "IsForced": false, "Data": data});
        let sent = app.jf(Method::POST, &format!("/Videos/{}/Subtitles", app.jf_item(pair)), admin, Some(body)).await;
        assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.text());
        assert_eq!(added_to(picked).await, before + 1);
    }
}

#[tokio::test]
async fn whoever_added_subtitles_or_an_administrator_deletes_them() {
    let w = world().await;
    let (app, admin, joker) = (&w.app, w.admin.as_str(), w.joker);
    let (ana, _) = app.user(admin, "ana", json!({})).await;
    let (bo, _) = app.user(admin, "bo", json!({})).await;
    let theirs = |token: &str| {
        let token = token.to_owned();
        async move {
            upload(app, &token, joker, &[("file", Some("a.srt"), SRT.as_bytes()), ("language", None, b"en")]).await
        }
    };
    let by_ana = theirs(&ana).await;
    assert_eq!(by_ana.status, StatusCode::CREATED, "anyone who sees the title adds");
    let by_admin = theirs(admin).await;
    let (ana_index, admin_index) = (by_ana.body["index"].as_i64().unwrap(), by_admin.body["index"].as_i64().unwrap());

    // Each sees which they may delete when playing.
    let delete = |token: &str, index: i64| {
        let (uri, token) = (format!("/api/items/{joker}/subtitles/{index}"), token.to_owned());
        async move { app.delete(&uri, &token).await }
    };
    assert_eq!(delete(&bo, ana_index).await.status, StatusCode::FORBIDDEN);
    assert_eq!(delete(&ana, admin_index).await.status, StatusCode::FORBIDDEN);
    assert_eq!(delete(&ana, ana_index).await.status, StatusCode::NO_CONTENT);
    assert_eq!(delete(&ana, ana_index).await.status, StatusCode::NOT_FOUND, "gone");
    let by_bo = theirs(&bo).await;
    assert_eq!(by_bo.body["index"], json!(admin_index + 1), "indexes aren't given twice while the highest stays");
    assert_eq!(delete(admin, by_bo.body["index"].as_i64().unwrap()).await.status, StatusCode::NO_CONTENT);
    // Only added tracks: not the file's own, nor sidecars.
    assert_eq!(delete(admin, 2).await.status, StatusCode::NOT_FOUND);
    assert_eq!(delete(admin, 1000).await.status, StatusCode::NOT_FOUND);
    assert_eq!(listed(app, admin, joker).await.len(), 1);
    // Their files go with them.
    let data = app.state.config.added_subtitles_dir().join(w.file.to_string());
    assert_eq!(std::fs::read_dir(&data).unwrap().count(), 1);

    // A title someone can't see can't be given subtitles by them.
    let (kid, _) = app.user(admin, "kid", json!({"all_libraries": false, "library_ids": []})).await;
    let hidden = upload(app, &kid, joker, &[("file", Some("a.srt"), SRT.as_bytes()), ("language", None, b"en")]).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn subtitle_search_says_when_it_isnt_set_up() {
    let w = world().await;
    let (app, admin, joker) = (&w.app, w.admin.as_str(), w.joker);
    let search = app.get(&format!("/api/items/{joker}/subtitles/search"), admin).await;
    assert_eq!(search.status, StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!((&search.body["code"], &search.body["setup"]), (&json!("unavailable"), &json!(false)));
    assert!(search.body["message"].as_str().unwrap().contains("Settings"));
    let pick =
        app.post(&format!("/api/items/{joker}/subtitles"), admin, json!({"result": "opensubtitles:1923552:en"})).await;
    assert_eq!((pick.status, &pick.body["setup"]), (StatusCode::SERVICE_UNAVAILABLE, &json!(false)));
    assert!(w.mock.requested("").is_empty(), "OpenSubtitles isn't asked");

    // A key OpenSubtitles rejects: set up, but not working.
    app.put("/api/settings", admin, json!({"opensubtitles_api_key": "wrong"})).await;
    let search = app.get(&format!("/api/items/{joker}/subtitles/search"), admin).await;
    assert_eq!((search.status, &search.body["setup"]), (StatusCode::SERVICE_UNAVAILABLE, &json!(true)));
    assert!(search.text().contains("rejected the API key"), "{}", search.text());
}

#[tokio::test]
async fn subtitles_are_found_on_opensubtitles_and_added() {
    let w = world().await;
    let (app, admin, joker, file) = (&w.app, w.admin.as_str(), w.joker, w.file);
    let settings = app
        .put(
            "/api/settings",
            admin,
            json!({"opensubtitles_api_key": "key-1", "opensubtitles_username": "ana", "opensubtitles_password": "right"}),
        )
        .await;
    assert_eq!(settings.status, StatusCode::OK);
    assert_eq!(settings.body["opensubtitles_password_set"], json!(true));
    assert!(!settings.mentions("\"right\""), "the password is never sent back");
    // The user's subtitle language, else English.
    app.put("/api/me/track-defaults", admin, json!({"subtitle_language": "fre"})).await;

    let search = app.get(&format!("/api/items/{joker}/subtitles/search"), admin).await;
    assert_eq!(search.status, StatusCode::OK, "{}", search.text());
    let results = search.body["results"].as_array().unwrap();
    assert_eq!(results[0]["matched"], json!("hash"));
    assert_eq!(
        results[1],
        json!({
            "id": "opensubtitles:1923552:en",
            "provider": "opensubtitles",
            "language": "en",
            "name": "Joker.2019.1080p.WEBRip.x264-[YTS.LT]",
            "format": "srt",
            "hearing_impaired": false,
            "forced": false,
            "downloads": 113298,
            "matched": "title",
        })
    );
    let asked = w.mock.requested("GET /os/subtitles");
    let (line, key, agent, _) = &asked[0];
    let fingerprint: String = sqlx::query_scalar("SELECT fingerprint FROM media_files WHERE id = ?")
        .bind(file)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap();
    assert_eq!(line, &format!("GET /os/subtitles?imdb_id=7286456&languages=fr&moviehash={fingerprint}"));
    assert_eq!(key, "key-1");
    assert!(agent.starts_with("pley v"), "{agent}");
    // Languages asked for, in OpenSubtitles' codes.
    app.get(&format!("/api/items/{joker}/subtitles/search?language=eng,por"), admin).await;
    assert!(
        w.mock.requested("GET /os/subtitles")[1].0.contains("languages=en%2Cpt-br%2Cpt-pt"),
        "{:?}",
        w.mock.requested("GET")
    );
    let wrong = app.get(&format!("/api/items/{joker}/subtitles/search?language=en,!!"), admin).await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);

    // Picking one downloads it with the account's token, as UTF-8.
    let added =
        app.post(&format!("/api/items/{joker}/subtitles"), admin, json!({"result": "opensubtitles:1923552:en"})).await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.text());
    assert_eq!(
        (&added.body["index"], &added.body["language"], &added.body["added"]),
        (&json!(9000), &json!("eng"), &json!(true))
    );
    assert_eq!(added.body["title"], json!("Joker.2019.1080p.BluRay.x264-SPARKS"));
    let (_, _, _, authorization) = &w.mock.requested("POST /os/download")[0];
    assert_eq!(authorization, "Bearer jwt-1");
    assert_eq!(w.mock.requested("POST /os/login").len(), 1);
    let (item, source) = (app.jf_item(joker), app.jf_source(file, admin).await);
    let stream = app.jf(Method::GET, &format!("/Videos/{item}/{source}/Subtitles/9000/Stream.vtt"), admin, None).await;
    assert!(stream.text().contains("Garçon!"), "{}", stream.text());

    // An SDH ASS, as ASS; the token is used again.
    let sdh = app
        .post(&format!("/api/items/{joker}/subtitles"), admin, json!({"result": "opensubtitles:2081045:en:hi"}))
        .await;
    assert_eq!(sdh.status, StatusCode::CREATED, "{}", sdh.text());
    assert_eq!(sdh.body["codec"], json!("ass"));
    assert_eq!(w.mock.requested("POST /os/login").len(), 1);

    // The day's quota used up: said with OpenSubtitles' words.
    *w.mock.quota.lock() = true;
    let over =
        app.post(&format!("/api/items/{joker}/subtitles"), admin, json!({"result": "opensubtitles:4934512:en"})).await;
    assert_eq!(over.status, StatusCode::TOO_MANY_REQUESTS);
    assert!(over.text().contains("allowed 20 subtitles"), "{}", over.text());
    // What isn't subtitles isn't added; nor are ids that aren't results.
    let junk = app.post(&format!("/api/items/{joker}/subtitles"), admin, json!({"result": "opensubtitles:5:en"})).await;
    assert_eq!(junk.status, StatusCode::BAD_REQUEST);
    let made_up = app.post(&format!("/api/items/{joker}/subtitles"), admin, json!({"result": "elsewhere:5"})).await;
    assert_eq!(made_up.status, StatusCode::BAD_REQUEST);
    assert_eq!(listed(app, admin, joker).await.len(), 2);

    // The settings' test signs the account in.
    let test = app.post("/api/settings/test", admin, json!({"service": "opensubtitles"})).await;
    assert_eq!(test.body["ok"], json!(true), "{}", test.text());
    let test = app
        .post("/api/settings/test", admin, json!({"service": "opensubtitles", "username": "ana", "password": "nope"}))
        .await;
    assert_eq!(test.body["ok"], json!(false));
    assert!(test.body["message"].as_str().unwrap().contains("username or password"), "{}", test.text());
}

#[tokio::test]
async fn jellyfin_apps_find_and_add_subtitles() {
    let w = world().await;
    let (app, admin, joker) = (&w.app, w.admin.as_str(), w.joker);
    let item = app.jf_item(joker);
    let (ana, _) = app.user(admin, "ana", json!({})).await;
    // What apps look at before they offer the search: off while there is no
    // key to search with.
    let offered = || async { app.jf_json("/Users/Me", &ana).await["Policy"]["EnableSubtitleManagement"].clone() };
    assert_eq!(offered().await, json!(false));
    // The languages to choose from, Pley's own choice for the user first.
    let cultures = app.jf_json("/Localization/Cultures", &ana).await;
    let names: Vec<&str> = cultures.as_array().unwrap().iter().filter_map(|c| c["Name"].as_str()).collect();
    assert_eq!(names[..3], ["English", "Afrikaans", "Albanian"]);
    let french = cultures.as_array().unwrap().iter().find(|c| c["Name"] == json!("French")).unwrap();
    assert_eq!(
        french,
        &json!({
            "Name": "French",
            "DisplayName": "French",
            "TwoLetterISOLanguageName": "fr",
            "ThreeLetterISOLanguageName": "fre",
            "ThreeLetterISOLanguageNames": ["fre", "fra"],
        })
    );

    // Theirs, in the code the picker has, whichever the account was given.
    app.put("/api/me/track-defaults", &ana, json!({"subtitle_language": "deu"})).await;
    let cultures = app.jf_json("/Localization/Cultures", &ana).await;
    let me = app.jf_json("/Users/Me", &ana).await;
    assert_eq!(cultures[0]["ThreeLetterISOLanguageName"], json!("ger"));
    assert_eq!(me["Configuration"]["SubtitleLanguagePreference"], json!("ger"));

    // No key: nothing found, as without a provider in Jellyfin, and
    // OpenSubtitles isn't asked.
    let search = format!("/Items/{item}/RemoteSearch/Subtitles");
    assert_eq!(app.jf_json(&format!("{search}/eng"), &ana).await, json!([]));
    let pick = app.jf(Method::POST, &format!("{search}/opensubtitles:1923552:en"), &ana, None).await;
    assert_eq!(pick.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(w.mock.requested("").is_empty());

    app.put("/api/settings", admin, json!({"opensubtitles_api_key": "key-1"})).await;
    assert_eq!(offered().await, json!(true));
    let found = app.jf_json(&format!("{search}/eng"), &ana).await;
    let found = found.as_array().unwrap();
    assert_eq!(found[0]["IsHashMatch"], json!(true), "made for this file: first");
    assert_eq!(
        found[1],
        json!({
            "ThreeLetterISOLanguageName": "eng",
            "Id": "opensubtitles:1923552:en",
            "ProviderName": "OpenSubtitles",
            "Name": "Joker.2019.1080p.WEBRip.x264-[YTS.LT]",
            "Format": "srt",
            "DownloadCount": 113298,
            "IsHashMatch": false,
            "Forced": false,
            "HearingImpaired": false,
        })
    );
    assert!(w.mock.requested("GET /os/subtitles")[0].0.contains("languages=en&"));
    let perfect = app.jf_json(&format!("{search}/eng?isPerfectMatch=true"), &ana).await;
    let perfect = perfect.as_array().unwrap();
    assert!(!perfect.is_empty() && perfect.len() < found.len());
    assert!(perfect.iter().all(|s| s["IsHashMatch"] == json!(true)));
    let wrong = app.jf(Method::GET, &format!("{search}/!!"), &ana, None).await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);

    // Picked by its id, percent-encoded as Jellyfin's SDK writes it, or not.
    for id in ["opensubtitles%3A1923552%3Aen", "opensubtitles:2081045:en:hi"] {
        let added = app.jf(Method::POST, &format!("{search}/{id}"), &ana, None).await;
        assert_eq!(added.status, StatusCode::NO_CONTENT, "{id}: {}", added.text());
    }
    // Picked again, as when an app doesn't show it was added: once is enough.
    let again = app.jf(Method::POST, &format!("{search}/opensubtitles:1923552:en"), &ana, None).await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);
    assert_eq!(w.mock.requested("POST /os/download").len(), 2, "nor is it downloaded again");
    // One of the app's own, as base64.
    let body = |format: &str, data: &str| json!({"Language": "fre", "Format": format, "IsForced": true, "IsHearingImpaired": false, "Data": data});
    let srt = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, SRT);
    let videos = format!("/Videos/{item}/Subtitles");
    let sent = app.jf(Method::POST, &videos, &ana, Some(body("srt", &srt))).await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.text());
    for (format, data) in [("sub", srt.as_str()), ("srt", "not base64!"), ("srt", "aGVsbG8=")] {
        let bad = app.jf(Method::POST, &videos, &ana, Some(body(format, data))).await;
        assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{format} {data}");
    }
    // As big as a file may be; and one byte more.
    let filled = |len: usize| {
        let text = format!("{SRT}{}", " ".repeat(len - SRT.len()));
        base64::Engine::encode(&base64::engine::general_purpose::STANDARD, text)
    };
    let most = pley::subtitles::MAX_BYTES;
    let big = app.jf(Method::POST, &videos, &ana, Some(body("srt", &filled(most)))).await;
    assert_eq!(big.status, StatusCode::NO_CONTENT, "{}", big.text());
    let bigger = app.jf(Method::POST, &videos, &ana, Some(body("srt", &filled(most + 1)))).await;
    assert_eq!(bigger.status, StatusCode::BAD_REQUEST);

    // They are the title's added subtitles, in Pley and in the app, and
    // whoever added them deletes them in Pley.
    let streams = listed(app, &ana, joker).await;
    let kept: Vec<_> = streams.iter().map(|s| (&s["codec"], &s["language"], &s["forced"])).collect();
    let (srt, ass) = (json!("subrip"), json!("ass"));
    let (eng, fre, yes, no) = (json!("eng"), json!("fre"), json!(true), json!(false));
    assert_eq!(kept, [(&srt, &eng, &no), (&ass, &eng, &no), (&srt, &fre, &yes), (&srt, &fre, &yes)]);
    let details = app.jf_json(&format!("/Items/{item}"), &ana).await.to_string();
    assert!(details.contains("/Subtitles/9000/Stream.") && details.contains("/Subtitles/9002/Stream."), "{details}");
    let deleted = app.delete(&format!("/api/items/{joker}/subtitles/9000"), &ana).await;
    assert_eq!(deleted.status, StatusCode::NO_CONTENT);

    // A download that fails says so: the day's quota is used up.
    *w.mock.quota.lock() = true;
    let over = app.jf(Method::POST, &format!("{search}/opensubtitles:4934512:en"), &ana, None).await;
    assert_eq!(over.status, StatusCode::SERVICE_UNAVAILABLE);
    assert!(over.text().contains("allowed 20 subtitles"), "{}", over.text());
    let made_up = app.jf(Method::POST, &format!("{search}/elsewhere:5"), &ana, None).await;
    assert_eq!(made_up.status, StatusCode::NOT_FOUND);
    app.put("/api/settings", admin, json!({"opensubtitles_api_key": "wrong"})).await;
    assert_eq!(app.jf_json(&format!("{search}/eng"), &ana).await, json!([]), "a search finds nothing, as in Jellyfin");

    // Only a title the user may see, and only signed in.
    let (kid, _) = app.user(admin, "kid", json!({"all_libraries": false, "library_ids": []})).await;
    let asked = w.mock.requested("").len();
    for (method, uri, body) in [
        (Method::GET, format!("{search}/eng"), None),
        (Method::POST, format!("{search}/opensubtitles:1923552:en"), None),
        (Method::POST, videos.clone(), Some(body("srt", "aGVsbG8="))),
    ] {
        let hidden = app.jf(method.clone(), &uri, &kid, body.clone()).await;
        assert_eq!(hidden.status, StatusCode::NOT_FOUND, "{method} {uri}");
        let nobody = app.jf_raw(method.clone(), &uri, &[], body).await;
        assert_eq!(nobody.status, StatusCode::UNAUTHORIZED, "{method} {uri}");
    }
    assert_eq!(w.mock.requested("").len(), asked, "OpenSubtitles isn't asked for them");
}

#[tokio::test]
async fn a_result_picked_twice_at_once_is_added_once() {
    let w = world().await;
    let (app, admin) = (&w.app, w.admin.as_str());
    app.put("/api/settings", admin, json!({"opensubtitles_api_key": "key-1"})).await;
    let uri = format!("/Items/{}/RemoteSearch/Subtitles/opensubtitles:1923552:en", app.jf_item(w.joker));
    let pick = || app.jf(Method::POST, &uri, admin, None);
    let (one, two) = tokio::join!(pick(), pick());
    assert_eq!((one.status, two.status), (StatusCode::NO_CONTENT, StatusCode::NO_CONTENT));
    assert_eq!(w.mock.requested("POST /os/download").len(), 1);
    assert_eq!(listed(app, admin, w.joker).await.len(), 1);
}

#[tokio::test]
async fn subtitles_uploaded_for_the_hearing_impaired_say_so() {
    let w = world().await;
    let (app, admin) = (&w.app, w.admin.as_str());
    // In lines, as some write base64.
    let srt = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, SRT);
    let (first, rest) = srt.split_at(20);
    let body = json!({"Language": "eng", "Format": "srt", "IsHearingImpaired": true, "Data": format!("{first}\r\n{rest}\r\n")});
    let item = app.jf_item(w.joker);
    let sent = app.jf(Method::POST, &format!("/Videos/{item}/Subtitles"), admin, Some(body)).await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.text());
    let details = app.jf_json(&format!("/Items/{item}"), admin).await;
    let streams = details["MediaSources"][0]["MediaStreams"].as_array().unwrap();
    let added = streams.iter().find(|s| s["Index"] == 9000).unwrap();
    assert_eq!((&added["IsHearingImpaired"], &added["Title"]), (&json!(true), &json!("SDH")), "{added}");
}

#[tokio::test]
async fn jellyfin_apps_add_subtitles_to_the_version_they_name() {
    let w = world().await;
    let (app, admin, joker) = (&w.app, w.admin.as_str(), w.joker);
    app.media_file("movies/Joker (2019)/Joker (2019) - 4K.mkv", 300_000);
    let library: i64 = sqlx::query_scalar("SELECT library_id FROM items WHERE id = ?")
        .bind(joker)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap();
    app.post(&format!("/api/libraries/{library}/scan"), admin, json!({})).await;
    app.wait_for_scans().await;
    let files: Vec<i64> = sqlx::query_scalar("SELECT id FROM media_files WHERE item_id = ? ORDER BY id")
        .bind(joker)
        .fetch_all(&app.state.db.read)
        .await
        .unwrap();
    assert_eq!(files.len(), 2, "two versions");
    let srt = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, SRT);
    let body = json!({"Language": "eng", "Format": "srt", "IsForced": false, "IsHearingImpaired": false, "Data": srt});
    for file in &files {
        let source = app.jf_source(*file, admin).await;
        let sent = app.jf(Method::POST, &format!("/Videos/{source}/Subtitles"), admin, Some(body.clone())).await;
        assert_eq!(sent.status, StatusCode::NO_CONTENT, "{}", sent.text());
    }
    let added: Vec<i64> = sqlx::query_scalar("SELECT file_id FROM added_subtitles ORDER BY file_id")
        .fetch_all(&app.state.db.read)
        .await
        .unwrap();
    assert_eq!(added, files, "one each");
}

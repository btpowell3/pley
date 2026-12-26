//! Remote control of a user's own players (docs/API.md, "Remote control"):
//! `GET /api/sessions` lists them, `POST /api/sessions/{id}/command` sends
//! them `player_command` on the user's event streams.

use crate::common;

use std::time::Duration;

use axum::http::{Method, StatusCode};
use futures::StreamExt;
use serde_json::{Value, json};

use common::TestApp;

/// What a browser playing Matroska directly says it plays.
const CAPS: &str = r#"{"containers": ["mkv"], "video_codecs": ["h264"], "audio_codecs": ["aac"]}"#;
/// The film's length, in milliseconds.
const LENGTH_MS: i64 = 100_000;

struct World {
    app: TestApp,
    admin: String,
    viewer: String,
    viewer_id: i64,
    other: String,
    film: i64,
}

async fn world() -> World {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Film (2001)/Film (2001).mkv", 2048);
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    let film = app.ids(movies, &admin).await["Film"];
    sqlx::query("UPDATE items SET duration_ms = ?").bind(LENGTH_MS).execute(&app.state.db.write).await.unwrap();
    let (viewer, viewer_id) = app.user(&admin, "viewer", json!({})).await;
    let (other, _) = app.user(&admin, "other", json!({})).await;
    World { app, admin, viewer, viewer_id, other, film }
}

/// A direct play of the film by `token`'s user, with `fields` added to the
/// play request and `headers` sent with it: its session id.
async fn play_with(w: &World, token: &str, fields: Value, headers: &[(&str, &str)]) -> String {
    let mut body = json!({"item_id": w.film, "caps": serde_json::from_str::<Value>(CAPS).unwrap()});
    body.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    let started = w.app.call(Method::POST, "/api/playback", Some(token), Some(body), headers).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text());
    assert_eq!(started.body["method"], json!("direct"));
    started.body["session_id"].as_str().unwrap().to_owned()
}

/// A play by a player that obeys every command.
async fn play(w: &World, token: &str) -> String {
    let controls = json!({"controls": ["play", "pause", "seek", "skip", "next", "previous"]});
    play_with(w, token, controls, &[]).await
}

async fn command(w: &World, token: &str, session: &str, body: Value) -> common::Reply {
    w.app.post(&format!("/api/sessions/{session}/command"), token, body).await
}

/// The events stream of `token`'s user, read until `until` shows up (or
/// `wait` has passed).
async fn events_until(w: &World, token: &str, act: impl Future<Output = ()>, until: &str, wait: Duration) -> String {
    streams_until(w, &[token], act, until, wait).await.remove(0)
}

/// What the events stream of each of `tokens` sent while `act` ran, and
/// for `wait` after it (or until it sent `until`).
async fn streams_until(
    w: &World,
    tokens: &[&str],
    act: impl Future<Output = ()>,
    until: &str,
    wait: Duration,
) -> Vec<String> {
    let mut streams = Vec::new();
    for token in tokens {
        let request = axum::http::Request::builder()
            .uri("/api/events")
            .header("authorization", format!("Bearer {token}"))
            .body(axum::body::Body::empty())
            .unwrap();
        let response = tower::ServiceExt::oneshot(w.app.api.clone(), request).await.unwrap();
        streams.push(response.into_body().into_data_stream());
    }
    act.await;
    let mut out = Vec::new();
    for mut stream in streams {
        let mut received = String::new();
        let read = async {
            while let Some(chunk) = stream.next().await {
                received.push_str(&String::from_utf8_lossy(&chunk.unwrap()));
                if received.contains(until) {
                    return;
                }
            }
        };
        let _ = tokio::time::timeout(wait, read).await;
        out.push(received);
    }
    out
}

/// The events of `kind` among what an events stream sent.
fn events_of(received: &str, kind: &str) -> Vec<Value> {
    received
        .lines()
        .filter_map(|line| line.strip_prefix("data: ").or_else(|| line.strip_prefix("data:")))
        .filter_map(|data| serde_json::from_str::<Value>(data).ok())
        .filter(|event| event["type"] == kind)
        .collect()
}

/// The kinds of the events sent since `events` subscribed.
fn kinds(events: &mut tokio::sync::broadcast::Receiver<pley::events::ServerEvent>) -> Vec<String> {
    let mut kinds = Vec::new();
    while let Ok(event) = events.try_recv() {
        kinds.push(serde_json::to_value(&event).unwrap()["type"].as_str().unwrap().to_owned());
    }
    kinds
}

#[tokio::test]
async fn a_users_players_are_listed_to_them_alone() {
    let w = world().await;
    let app = &w.app;
    // A player that names its device, and lists a command this server
    // doesn't know and one twice.
    let fields = json!({
        "controls": ["pause", "rewind", 5, "play", "pause"],
        "device_name": "  Living\u{202E} room\tTV  ",
    });
    let named = play_with(&w, &w.viewer, fields, &[]).await;
    // One that doesn't: named from its User-Agent.
    let chrome =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";
    let unnamed = play_with(&w, &w.viewer, json!({}), &[("user-agent", chrome)]).await;
    play(&w, &w.other).await;
    play(&w, &w.admin).await;

    let listed = app.get("/api/sessions", &w.viewer).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    let sessions = listed.body.as_array().unwrap();
    assert_eq!(sessions.len(), 2, "only the viewer's own: {sessions:?}");
    // Sessions started in the same second come in any order.
    let of = |id: &str| sessions.iter().find(|s| s["session_id"] == json!(id)).unwrap();
    let first = of(&named);
    assert_eq!(first["kind"], json!("item"));
    assert_eq!(first["device"], json!("Living room TV"), "cleaned like an app's name");
    assert_eq!(first["controls"], json!(["play", "pause"]), "known ones, once each");
    assert_eq!(first["item"]["id"], json!(w.film));
    assert_eq!(first["channel"], Value::Null);
    assert_eq!(first["state"], json!("playing"));
    assert_eq!((first["position_ms"].clone(), first["duration_ms"].clone()), (json!(0), json!(LENGTH_MS)));
    assert!(first["updated_at"].as_i64().unwrap() > 0);
    assert_eq!(of(&unnamed)["device"], json!("Chrome on Windows"));
    assert_eq!(of(&unnamed)["controls"], json!([]), "a player that never said obeys none");

    // An administrator's remote lists only their own players too; the
    // dashboard shows everyone's, with the device.
    let mine = app.get("/api/sessions", &w.admin).await.body;
    assert_eq!(mine.as_array().unwrap().len(), 1);
    let activity = app.get("/api/activity", &w.admin).await.body;
    let dashboard = activity["sessions"].as_array().unwrap();
    assert_eq!(dashboard.len(), 4);
    let shown = dashboard.iter().find(|s| s["session_id"] == json!(named)).unwrap();
    assert_eq!((shown["kind"].clone(), shown["device"].clone()), (json!("item"), json!("Living room TV")));

    // A stopped session isn't listed.
    assert_eq!(app.delete(&format!("/api/sessions/{named}"), &w.viewer).await.status, StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/sessions", &w.viewer).await.body.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_session_carries_the_intro_and_credits_of_the_file_it_plays() {
    let w = world().await;
    let app = &w.app;
    let file: i64 = sqlx::query_scalar("SELECT id FROM media_files WHERE item_id = ?")
        .bind(w.film)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap();
    for (kind, start, end) in [("intro", 5_000, 35_000), ("credits", 90_000, LENGTH_MS)] {
        sqlx::query("INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at) VALUES (?, ?, ?, ?, 'chapter', 0)")
            .bind(file)
            .bind(kind)
            .bind(start)
            .bind(end)
            .execute(&app.state.db.write)
            .await
            .unwrap();
    }
    play(&w, &w.viewer).await;
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    let markers = &listed[0]["markers"];
    assert_eq!(markers.as_array().map(Vec::len), Some(2), "{listed}");
    assert_eq!(
        (markers[0]["kind"].clone(), markers[0]["start_ms"].clone(), markers[0]["end_ms"].clone()),
        (json!("intro"), json!(5_000), json!(35_000))
    );
    assert_eq!((markers[1]["kind"].clone(), markers[1]["file_id"].clone()), (json!("credits"), json!(file)));
}

/// Tokens of one of pley's own apps (`client_id`, saying `user_agent`)
/// acting as `user_id`.
async fn first_party_token(w: &World, user_id: i64, client_id: &str, user_agent: &str) -> String {
    let issued = w
        .app
        .state
        .auth
        .issue(pley::auth::grants::NewGrant {
            user_id,
            approved_by: user_id,
            client_id: client_id.into(),
            client_name: Some("pley".into()),
            scopes: pley::auth::scopes::Scopes::parse("library play").unwrap(),
            refresh: true,
            first_party: true,
            session_hash: None,
            user_agent: Some(user_agent.into()),
            ip: Some("10.0.0.9".into()),
        })
        .await
        .unwrap();
    issued.access_token
}

/// Tokens of pley's Roku app acting as `user_id`.
async fn roku_token(w: &World, user_id: i64) -> String {
    first_party_token(w, user_id, common::ROKU_APP, "pleyRoku/0.1.0 (Roku OS 15.0; Roku Ultra)").await
}

#[tokio::test]
async fn sessions_say_which_device_plays_them_and_what_kind_it_is() {
    let w = world().await;
    let app = &w.app;
    // Two plays by one browser sign-in: one device, a browser, whatever
    // the player calls it; another sign-in is another device.
    let tab = play_with(&w, &w.viewer, json!({"client_id": "tab-1", "device_name": "Den"}), &[]).await;
    let again = play_with(&w, &w.viewer, json!({"client_id": "tab-2", "keep_previous": true}), &[]).await;
    let other = play_with(&w, &w.other, json!({}), &[]).await;
    // Pley's Android app, which doesn't say what it plays on, and once it
    // does; a Roku and an Xbox, told from the app alone; a kind the server
    // doesn't know.
    let (android, _) = app.app_token(w.viewer_id, "library play").await;
    let phone = play_with(&w, &android, json!({"client_id": "android"}), &[]).await;
    let tv = json!({"client_id": "android", "device_kind": "tv", "keep_previous": true});
    let tv = play_with(&w, &android, tv, &[]).await;
    let roku = play_with(&w, &roku_token(&w, w.viewer_id).await, json!({}), &[]).await;
    let xbox = "pleyXbox/0.1.0 (Xbox OS 10.0.26100; Xbox Series X)";
    let xbox = first_party_token(&w, w.viewer_id, common::XBOX_APP, xbox).await;
    let xbox = play_with(&w, &xbox, json!({"client_id": "xbox-1f3a"}), &[]).await;
    let fridge = play_with(&w, &w.viewer, json!({"client_id": "tab-3", "device_kind": "fridge"}), &[]).await;
    // A Jellyfin app's reports: its sign-in's token is its device.
    let report = json!({"ItemId": app.jf_item(w.film), "PositionTicks": 10_000_000_i64, "IsPaused": false});
    assert_eq!(app.jf(Method::POST, "/Sessions/Playing", &w.viewer, Some(report)).await.status, StatusCode::NO_CONTENT);

    let sessions = app.get("/api/activity", &w.admin).await.body["sessions"].clone();
    let sessions = sessions.as_array().unwrap();
    let of = |id: &str| sessions.iter().find(|s| s["session_id"] == json!(id)).unwrap();
    let device = |id: &str| (of(id)["device_id"].as_str().unwrap().to_owned(), of(id)["device_kind"].clone());
    let (web, kind) = device(&tab);
    assert!(web.starts_with("web-") && web.len() == "web-".len() + 16, "{web}");
    assert_eq!(kind, json!("browser"));
    assert_eq!(device(&again), (web.clone(), json!("browser")), "the same sign-in, another tab");
    assert_eq!(device(&fridge), (web.clone(), json!("browser")), "a kind the server doesn't know");
    assert_eq!(of(&tab)["device"], json!("Den"), "what the player calls it is beside it");
    let (theirs, kind) = device(&other);
    assert!(theirs.starts_with("web-") && theirs != web, "{theirs}");
    assert_eq!(kind, json!("browser"));
    let (grant, kind) = device(&phone);
    assert!(grant.starts_with("app-"), "{grant}");
    assert_eq!(kind, json!("other"), "the Android app hasn't said");
    assert_eq!(device(&tv), (grant, json!("tv")), "the same app's sign-in, once it says");
    let (roku_device, kind) = device(&roku);
    assert!(roku_device.starts_with("app-") && roku_device != device(&phone).0, "{roku_device}");
    assert_eq!(kind, json!("tv"));
    assert_eq!(device(&xbox).1, json!("tv"));
    let jellyfin = sessions.iter().find(|s| s["device"] == json!("Bench")).expect("the Jellyfin app's session");
    assert!(jellyfin["device_id"].as_str().unwrap().starts_with("token-"), "{jellyfin}");
    assert_eq!(jellyfin["device_kind"], json!("other"));

    // The user's own list says the same.
    let mine = app.get("/api/sessions", &w.viewer).await.body;
    for session in mine.as_array().unwrap() {
        let id = session["session_id"].as_str().unwrap();
        let listed = of(id);
        assert_eq!((&session["device_id"], &session["device_kind"]), (&listed["device_id"], &listed["device_kind"]));
    }
}

#[tokio::test]
async fn sessions_changed_goes_to_the_user_and_administrators() {
    let w = world().await;
    let start = async {
        play(&w, &w.viewer).await;
    };
    let heard =
        streams_until(&w, &[&w.viewer, &w.admin, &w.other], start, "sessions_changed", Duration::from_secs(1)).await;
    let expected = vec![json!({"type": "sessions_changed"})];
    assert_eq!(events_of(&heard[0], "sessions_changed"), expected, "the user's own: {}", heard[0]);
    assert_eq!(events_of(&heard[1], "sessions_changed"), expected, "an administrator's: {}", heard[1]);
    assert!(events_of(&heard[2], "sessions_changed").is_empty(), "nobody else's: {}", heard[2]);
}

#[tokio::test]
async fn an_administrators_own_app_allowed_activity_hears_everyones_sessions_and_controls_only_its_own() {
    let w = world().await;
    let app = &w.app;
    let (oversees, _) = app.app_token(1, "library play activity profiles").await;
    let (play_only, _) = app.app_token(1, "library play").await;
    // Everyone's sessions' changes, as the dashboard hears them; an app of
    // the administrator's that may only play hears its own alone.
    let start = async {
        play(&w, &w.viewer).await;
    };
    let heard = streams_until(&w, &[&oversees, &play_only], start, "sessions_changed", Duration::from_secs(1)).await;
    assert_eq!(events_of(&heard[0], "sessions_changed"), vec![json!({"type": "sessions_changed"})], "{}", heard[0]);
    assert!(events_of(&heard[1], "sessions_changed").is_empty(), "{}", heard[1]);

    // It stops the viewer's session (tests/stop_session.rs), but controls
    // nothing of theirs and casts nothing to their devices.
    let session = play(&w, &w.viewer).await;
    let refused = command(&w, &oversees, &session, json!({"command": "pause"})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    // The household's, on the viewer's profile: a cast there takes their
    // profile's name (below), not one without it.
    let listed = household(&w, &oversees).await;
    assert_eq!(listed[0]["profile"]["id"], json!(w.viewer_id), "{listed}");
    let refused = cast(&w, &oversees, "tv-1", json!({"item_id": w.film})).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
    let received = read_until(&mut tv, r#""type":"cast""#, Duration::from_millis(500)).await;
    assert!(events_of(&received, "cast").is_empty(), "{received}");
    // Its own sessions list is its own too.
    assert_eq!(app.get("/api/sessions", &oversees).await.body, json!([]));
}

#[tokio::test]
async fn a_command_reaches_the_users_own_streams() {
    let w = world().await;
    let session = play(&w, &w.viewer).await;

    let pause = async {
        let sent = command(&w, &w.viewer, &session, json!({"command": "pause"})).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, pause, "player_command", Duration::from_secs(10)).await;
    let expected = json!({
        "type": "player_command", "session_id": session, "command": "pause", "position_ms": null, "offset_ms": null,
        "stream_index": null, "quality": null,
    });
    assert_eq!(events_of(&heard, "player_command"), vec![expected]);

    // A seek and a skip carry where and how far; values the command doesn't
    // take are left out.
    let seek = async {
        let body = json!({"command": "seek", "position_ms": 42_000, "offset_ms": 5});
        assert_eq!(command(&w, &w.viewer, &session, body).await.status, StatusCode::ACCEPTED);
    };
    let heard = events_until(&w, &w.viewer, seek, "player_command", Duration::from_secs(10)).await;
    let event = &events_of(&heard, "player_command")[0];
    assert_eq!((event["command"].clone(), event["position_ms"].clone()), (json!("seek"), json!(42_000)));
    assert_eq!(event["offset_ms"], Value::Null);
    let skip = async {
        let body = json!({"command": "skip", "offset_ms": -30_000});
        assert_eq!(command(&w, &w.viewer, &session, body).await.status, StatusCode::ACCEPTED);
    };
    let heard = events_until(&w, &w.viewer, skip, "player_command", Duration::from_secs(10)).await;
    assert_eq!(events_of(&heard, "player_command")[0]["offset_ms"], json!(-30_000));

    // Nobody else's streams hear it, an administrator's neither.
    for token in [&w.other, &w.admin] {
        let next = async {
            assert_eq!(command(&w, &w.viewer, &session, json!({"command": "next"})).await.status, StatusCode::ACCEPTED);
        };
        let heard = events_until(&w, token, next, "player_command", Duration::from_millis(500)).await;
        assert!(events_of(&heard, "player_command").is_empty(), "{heard}");
    }
}

#[tokio::test]
async fn only_its_user_controls_a_session() {
    let w = world().await;
    let app = &w.app;
    let session = play(&w, &w.viewer).await;
    let pause = json!({"command": "pause"});

    let refused = command(&w, &w.other, &session, pause.clone()).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());
    // An administrator may stop it, nothing more.
    let refused = command(&w, &w.admin, &session, pause.clone()).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());

    assert_eq!(command(&w, &w.viewer, "no-such-session", pause.clone()).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.delete(&format!("/api/sessions/{session}"), &w.admin).await.status, StatusCode::NO_CONTENT);
    assert_eq!(command(&w, &w.viewer, &session, pause).await.status, StatusCode::NOT_FOUND, "stopped");
}

#[tokio::test]
async fn a_command_is_checked() {
    let w = world().await;
    let session = play(&w, &w.viewer).await;
    for body in [
        json!({}),
        json!({"command": "rewind"}),
        json!({"command": "seek"}),
        json!({"command": "seek", "position_ms": -1}),
        json!({"command": "seek", "position_ms": LENGTH_MS + 1}),
        json!({"command": "skip"}),
        json!({"command": "skip", "offset_ms": 600_001}),
        json!({"command": "skip", "offset_ms": -600_001}),
    ] {
        let refused = command(&w, &w.viewer, &session, body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}: {}", refused.text());
    }
    for body in [
        json!({"command": "seek", "position_ms": 0}),
        json!({"command": "seek", "position_ms": LENGTH_MS}),
        json!({"command": "skip", "offset_ms": 600_000}),
        json!({"command": "skip", "offset_ms": -600_000}),
    ] {
        assert_eq!(command(&w, &w.viewer, &session, body.clone()).await.status, StatusCode::ACCEPTED, "{body}");
    }

    // What the player didn't say it obeys.
    let pauses = play_with(&w, &w.viewer, json!({"client_id": "tv", "controls": ["pause"]}), &[]).await;
    let refused = command(&w, &w.viewer, &pauses, json!({"command": "next"})).await;
    assert_eq!(refused.status, StatusCode::CONFLICT);
    assert_eq!(refused.body["code"], json!("not_controllable"));
    let silent = play_with(&w, &w.viewer, json!({"client_id": "kodi"}), &[]).await;
    let refused = command(&w, &w.viewer, &silent, json!({"command": "pause"})).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_controllable")));
}

#[tokio::test]
async fn commands_are_limited_each_second() {
    let w = world().await;
    let session = play(&w, &w.viewer).await;
    let mut answers = Vec::new();
    for _ in 0..12 {
        answers.push(command(&w, &w.viewer, &session, json!({"command": "pause"})).await.status);
    }
    // All within a second, unless the machine is very slow: ten at most.
    let sent = answers.iter().filter(|s| **s == StatusCode::ACCEPTED).count();
    assert!(answers.contains(&StatusCode::TOO_MANY_REQUESTS), "{answers:?}");
    assert!(sent >= 10, "{answers:?}");
    // Another session has its own.
    let other = play_with(&w, &w.viewer, json!({"client_id": "tv", "controls": ["pause"]}), &[]).await;
    assert_eq!(command(&w, &w.viewer, &other, json!({"command": "pause"})).await.status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn apps_control_with_the_play_scope() {
    let w = world().await;
    let app = &w.app;
    let session = play(&w, &w.viewer).await;
    let (phone, _) = app.app_token(w.viewer_id, "library play").await;
    let (browse, _) = app.app_token(w.viewer_id, "library").await;
    let uri = format!("/api/sessions/{session}/command");

    let listed = app.app_call(Method::GET, "/api/sessions", &phone, None).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    assert_eq!(listed.body.as_array().unwrap().len(), 1);
    let sent = app.app_call(Method::POST, &uri, &phone, Some(json!({"command": "pause"}))).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());

    let refused = app.app_call(Method::GET, "/api/sessions", &browse, None).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::FORBIDDEN, json!("insufficient_scope")));
    let refused = app.app_call(Method::POST, &uri, &browse, Some(json!({"command": "pause"}))).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::FORBIDDEN, json!("insufficient_scope")));
}

#[tokio::test]
async fn a_report_after_a_seek_says_sessions_changed() {
    let w = world().await;
    let app = &w.app;
    let session = play(&w, &w.viewer).await;
    let progress = format!("/api/items/{}/progress", w.film);
    let report = |position_ms: i64| json!({"position_ms": position_ms, "duration_ms": LENGTH_MS, "state": "playing", "session_id": session});
    // The dashboard's list says it the same way, and nothing before a report.
    let dashboard_age = || async { app.get("/api/activity", &w.viewer).await.body["sessions"][0]["age_ms"].clone() };
    assert_eq!(dashboard_age().await, Value::Null, "no report yet");

    // Playing on as it was: nothing for remotes to show.
    let mut events = app.state.events.subscribe();
    assert_eq!(app.post(&progress, &w.viewer, report(1_000)).await.status, StatusCode::NO_CONTENT);
    assert!(!kinds(&mut events).contains(&"sessions_changed".to_owned()));

    // Somewhere else at once: a seek, which remotes show.
    assert_eq!(app.post(&progress, &w.viewer, report(60_000)).await.status, StatusCode::NO_CONTENT);
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()));
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    assert_eq!(listed[0]["position_ms"], json!(60_000));
    // How long ago that report was, by the server's clock: remotes move the
    // place on from it whatever their own clock says.
    let age = listed[0]["age_ms"].as_i64().unwrap();
    assert!((0..5_000).contains(&age), "just reported: {age}");
    app.state.sessions.get(&session).unwrap().play.lock().reported_at_ms = Some(pley::util::now_ms() - 10_000);
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    let age = listed[0]["age_ms"].as_i64().unwrap();
    assert!((10_000..15_000).contains(&age), "reported ten seconds ago: {age}");
    assert_eq!(listed[0]["position_ms"], json!(60_000), "the place is still the report's");
    let age = dashboard_age().await.as_i64().unwrap();
    assert!((10_000..15_000).contains(&age), "the dashboard's: {age}");
}

#[tokio::test]
async fn reading_the_file_between_reports_is_no_jump() {
    let w = world().await;
    let app = &w.app;
    let controls =
        json!({"item_id": w.film, "caps": serde_json::from_str::<Value>(CAPS).unwrap(), "controls": ["seek"]});
    let started = app.post("/api/playback", &w.viewer, controls).await;
    assert_eq!(started.status, StatusCode::OK, "{}", started.text());
    let (session, url) = (started.body["session_id"].as_str().unwrap(), started.body["url"].as_str().unwrap());
    let progress = format!("/api/items/{}/progress", w.film);
    let report = |position_ms: i64| json!({"position_ms": position_ms, "duration_ms": LENGTH_MS, "state": "playing", "session_id": session});

    assert_eq!(app.post(&progress, &w.viewer, report(1_000)).await.status, StatusCode::NO_CONTENT);
    // Ten seconds on, with the file read just now: the player is ten
    // seconds further, which is no jump.
    app.state.sessions.get(session).unwrap().play.lock().reported_at_ms = Some(pley::util::now_ms() - 10_000);
    let read = app.call(Method::GET, url, Some(&w.viewer), None, &[("range", "bytes=0-99")]).await;
    assert_eq!(read.status, StatusCode::PARTIAL_CONTENT);
    let mut events = app.state.events.subscribe();
    assert_eq!(app.post(&progress, &w.viewer, report(11_000)).await.status, StatusCode::NO_CONTENT);
    assert!(!kinds(&mut events).contains(&"sessions_changed".to_owned()));
}

type JellyfinSocket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The Jellyfin socket of `token`'s user from device `bench-1` (the device
/// [`TestApp::jf`] sends as), once it has said hello.
async fn jellyfin_socket(w: &World, token: &str) -> JellyfinSocket {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(pley::jellyfin::serve(w.app.state.clone(), listener, std::future::pending()));
    let token = w.app.jellyfin_token(token).await;
    let url = format!("ws://{addr}/socket?api_key={token}&deviceId=bench-1");
    let mut ws = tokio_tungstenite::connect_async(url).await.unwrap().0;
    next_message(&mut ws, "ForceKeepAlive").await;
    ws
}

/// The socket's next message of type `kind`, within 10 s.
async fn next_message(ws: &mut JellyfinSocket, kind: &str) -> Value {
    let read = async {
        while let Some(message) = ws.next().await {
            if let Ok(tokio_tungstenite::tungstenite::Message::Text(text)) = message {
                let value: Value = serde_json::from_str(&text).unwrap();
                if value["MessageType"] == json!(kind) {
                    return value["Data"].clone();
                }
            }
        }
        panic!("the socket closed");
    };
    tokio::time::timeout(Duration::from_secs(10), read).await.expect("a message in time")
}

#[tokio::test]
async fn a_jellyfin_client_that_takes_media_control_obeys_through_its_socket() {
    let w = world().await;
    let app = &w.app;
    let film = app.jf_item(w.film);
    let started = app.jf(Method::POST, "/Sessions/Playing", &w.viewer, Some(json!({"ItemId": film}))).await;
    assert_eq!(started.status, StatusCode::NO_CONTENT, "{}", started.text());
    let session = app.state.sessions.list()[0].id.clone();
    let controls = || async { app.get("/api/sessions", &w.viewer).await.body[0]["controls"].clone() };

    // A client that never said it takes media control can only be stopped.
    assert_eq!(controls().await, json!([]));
    let refused = command(&w, &w.viewer, &session, json!({"command": "pause"})).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_controllable")));

    // Said so, with its socket open: every command, as Playstate, and a
    // change of track as a GeneralCommand.
    let said = app.jf(Method::POST, "/Sessions/Capabilities?SupportsMediaControl=true", &w.viewer, None).await;
    assert_eq!(said.status, StatusCode::NO_CONTENT);
    assert_eq!(controls().await, json!([]), "not without its socket");
    let mut ws = jellyfin_socket(&w, &w.viewer).await;
    let every = json!(["play", "pause", "seek", "skip", "next", "previous", "audio", "subtitles"]);
    assert_eq!(controls().await, every);
    assert_eq!(command(&w, &w.viewer, &session, json!({"command": "pause"})).await.status, StatusCode::ACCEPTED);
    assert_eq!(next_message(&mut ws, "Playstate").await, json!({"Command": "Pause"}));
    let seek = json!({"command": "seek", "position_ms": 30_000});
    assert_eq!(command(&w, &w.viewer, &session, seek).await.status, StatusCode::ACCEPTED);
    assert_eq!(
        next_message(&mut ws, "Playstate").await,
        json!({"Command": "Seek", "SeekPositionTicks": 300_000_000_i64})
    );
    let off = json!({"command": "subtitles", "stream_index": -1});
    assert_eq!(command(&w, &w.viewer, &session, off).await.status, StatusCode::ACCEPTED);
    let general = next_message(&mut ws, "GeneralCommand").await;
    assert_eq!(
        (general["Name"].clone(), general["Arguments"].clone()),
        (json!("SetSubtitleStreamIndex"), json!({"Index": "-1"}))
    );
    assert_eq!(general["ControllingUserId"], json!(app.jf_user(&w.viewer).await));
    // Its reports say which tracks it plays.
    let report =
        json!({"ItemId": film, "PositionTicks": 300_000_000_i64, "AudioStreamIndex": 1, "SubtitleStreamIndex": -1});
    assert_eq!(
        app.jf(Method::POST, "/Sessions/Playing/Progress", &w.viewer, Some(report)).await.status,
        StatusCode::NO_CONTENT
    );
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    assert_eq!((listed[0]["audio_index"].clone(), listed[0]["subtitle_index"].clone()), (json!(1), json!(-1)));

    // Saying it no longer does, in the full capabilities' body.
    let body = json!({"PlayableMediaTypes": ["Video"], "SupportsMediaControl": false});
    let said = app.jf(Method::POST, "/Sessions/Capabilities/Full", &w.viewer, Some(body)).await;
    assert_eq!(said.status, StatusCode::NO_CONTENT);
    assert_eq!(controls().await, json!([]));
}

/// A stand-in IPTV provider with two channels, One (in the guide, with a
/// logo) and Two, whose streams send MPEG-TS packets for as long as they
/// are read: its playlist's address.
async fn provider() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let playlist = format!(
        "#EXTM3U url-tvg=\"{base}/guide.xml\"\n\
         #EXTINF:-1 tvg-id=\"one.test\" tvg-chno=\"1\" tvg-logo=\"{base}/logo.png\",One\n\
         {base}/live/1.ts\n\
         #EXTINF:-1 tvg-chno=\"2\",Two\n\
         {base}/live/2.ts\n"
    );
    // On from long before the test to long after it.
    let guide = r#"<?xml version="1.0" encoding="UTF-8"?>
<tv>
  <channel id="one.test"><display-name>One</display-name></channel>
  <programme start="20000101000000 +0000" stop="21000101000000 +0000" channel="one.test"><title>The News</title></programme>
</tv>"#;
    let app = axum::Router::new()
        .route("/list.m3u", axum::routing::get(move || async move { playlist }))
        .route("/guide.xml", axum::routing::get(move || async move { guide }))
        .route(
            "/live/{n}",
            axum::routing::get(|| async {
                let packets = futures::stream::unfold((), |()| async {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                    let mut chunk = vec![0u8; 188 * 10];
                    for packet in chunk.chunks_mut(188) {
                        packet[0] = 0x47;
                    }
                    Some((Ok::<_, std::io::Error>(bytes::Bytes::from(chunk)), ()))
                });
                ([("content-type", "video/mp2t")], axum::body::Body::from_stream(packets))
            }),
        );
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("{base}/list.m3u")
}

/// The world with Live TV: the provider's channels read, One's id and Two's.
async fn live_world() -> (World, i64, i64) {
    let w = world().await;
    let source = json!({"name": "Provider", "kind": "m3u", "url": provider().await, "max_connections": 4});
    let added = w.app.post("/api/live/sources", &w.admin, source).await;
    assert_eq!(added.status, StatusCode::CREATED, "{}", added.text());
    for _ in 0..100 {
        let sources = w.app.get("/api/live/sources", &w.admin).await.body;
        if sources[0]["guide_at"].is_i64() && !sources[0]["refreshing"].as_bool().unwrap_or(true) {
            let channels = w.app.get("/api/live/channels", &w.viewer).await.body;
            let (one, two) = (channels[0]["id"].as_i64().unwrap(), channels[1]["id"].as_i64().unwrap());
            return (w, one, two);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the source wasn't read");
}

/// `token`'s user watching `channel` as device `client`, with `fields` added
/// to the request: its session id.
async fn watch(w: &World, token: &str, channel: i64, client: &str, fields: Value) -> String {
    let mut body = json!({"client_id": client});
    body.as_object_mut().unwrap().extend(fields.as_object().unwrap().clone());
    let watching = w.app.post(&format!("/api/live/channels/{channel}/watch"), token, body).await;
    assert_eq!(watching.status, StatusCode::OK, "{}", watching.text());
    watching.body["session_id"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn live_viewers_are_listed_with_their_channel() {
    let (w, one, two) = live_world().await;
    let app = &w.app;
    let mut events = app.state.events.subscribe();
    let fields = json!({"controls": ["next", "previous", "fly"], "device_name": "Bedroom TV"});
    let session = watch(&w, &w.viewer, one, "tv", fields).await;
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "a start is a change");
    watch(&w, &w.other, two, "tv", json!({})).await;
    // The stream the TV reads for its session is that session, not another.
    let request = axum::http::Request::builder()
        .uri(format!("/api/live/channels/{one}/stream.ts?client_id=tv-stream"))
        .header("authorization", format!("Bearer {}", w.viewer))
        .body(axum::body::Body::empty())
        .unwrap();
    let reader = tower::ServiceExt::oneshot(app.api.clone(), request).await.unwrap();
    assert_eq!(reader.status(), StatusCode::OK);
    play(&w, &w.viewer).await;

    let sessions = app.get("/api/sessions", &w.viewer).await.body;
    let sessions = sessions.as_array().unwrap();
    assert_eq!(sessions.len(), 2, "the film and the channel, theirs alone: {sessions:?}");
    let live = sessions.iter().find(|s| s["kind"] == json!("live")).unwrap();
    let listed = &app.get("/api/live/channels", &w.viewer).await.body[0];
    assert_eq!(live["session_id"], json!(session));
    assert_eq!(live["device"], json!("Bedroom TV"));
    assert_eq!(live["item"], Value::Null);
    let channel = json!({
        "id": one, "name": "One", "number": "1", "logo": listed["logo"], "now": "The News",
        "now_start": listed["now"]["start"], "now_stop": listed["now"]["stop"], "next": null,
    });
    assert!(listed["now"]["start"].is_i64(), "the program's times: {listed}");
    assert_eq!(live["channel"], channel);
    assert!(live["channel"]["logo"].as_str().unwrap().starts_with(&format!("/api/live/channels/{one}/logo")));
    assert_eq!(live["state"], json!("playing"));
    assert_eq!((live["position_ms"].clone(), live["duration_ms"].clone()), (json!(0), Value::Null));
    assert_eq!(live["controls"], json!(["next", "previous"]));
    let age = live["age_ms"].as_i64().unwrap();
    assert!((0..5_000).contains(&age), "since the player last asked for the channel: {age}");
    // The channel and the film play on the same device: the sign-in's.
    let film = sessions.iter().find(|s| s["kind"] == json!("item")).unwrap();
    assert_eq!(live["device_id"], film["device_id"]);
    assert!(live["device_id"].as_str().unwrap().starts_with("web-"), "{}", live["device_id"]);
    assert_eq!((live["device_kind"].clone(), film["device_kind"].clone()), (json!("browser"), json!("browser")));

    // Changing channel on the device: the session it watched before is gone.
    // This time the player says what it plays on.
    drop(reader);
    let _ = kinds(&mut events);
    let changed = watch(&w, &w.viewer, two, "tv", json!({"device_kind": "tv"})).await;
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "a change of channel");
    let sessions = app.get("/api/sessions", &w.viewer).await.body;
    let live: Vec<&Value> = sessions.as_array().unwrap().iter().filter(|s| s["kind"] == json!("live")).collect();
    assert_eq!(live.len(), 1, "{live:?}");
    assert_eq!((live[0]["session_id"].clone(), live[0]["channel"]["now"].clone()), (json!(changed), Value::Null));
    assert_eq!(live[0]["controls"], json!([]), "this time it obeys none");
    assert_eq!(live[0]["device_kind"], json!("tv"));

    // Leaving: no longer listed, which remotes hear.
    let _ = kinds(&mut events);
    assert_eq!(app.delete(&format!("/api/live/sessions/{changed}"), &w.viewer).await.status, StatusCode::NO_CONTENT);
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "an end");
    let sessions = app.get("/api/sessions", &w.viewer).await.body;
    assert!(sessions.as_array().unwrap().iter().all(|s| s["kind"] == json!("item")), "{sessions}");
}

#[tokio::test]
async fn a_command_reaches_a_live_player() {
    let (w, one, _) = live_world().await;
    let session = watch(&w, &w.viewer, one, "tv", json!({"controls": ["next", "previous"]})).await;

    let next = async {
        let sent = command(&w, &w.viewer, &session, json!({"command": "next"})).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, next, "player_command", Duration::from_secs(10)).await;
    let expected = json!({
        "type": "player_command", "session_id": session, "command": "next", "position_ms": null, "offset_ms": null,
        "stream_index": null, "quality": null,
    });
    assert_eq!(events_of(&heard, "player_command"), vec![expected]);

    // No pause or seek unless the player says it obeys them.
    for body in [json!({"command": "pause"}), json!({"command": "seek", "position_ms": 0})] {
        let refused = command(&w, &w.viewer, &session, body.clone()).await;
        assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_controllable")));
    }
    // A channel has no tracks to pick, whatever its player says.
    let tracks = watch(&w, &w.viewer, one, "tablet", json!({"controls": ["audio", "subtitles"]})).await;
    for body in [json!({"command": "audio", "stream_index": 1}), json!({"command": "subtitles", "stream_index": -1})] {
        assert_eq!(command(&w, &w.viewer, &tracks, body.clone()).await.status, StatusCode::BAD_REQUEST, "{body}");
    }
    let sessions = w.app.get("/api/sessions", &w.viewer).await.body;
    let live = sessions.as_array().unwrap().iter().find(|s| s["session_id"] == json!(tracks)).unwrap();
    assert_eq!((live["audio_index"].clone(), live["subtitle_index"].clone()), (Value::Null, Value::Null));
    assert_eq!(live["tracks"], json!({"audio": [], "subtitles": []}));
    let timeshifts = watch(&w, &w.viewer, one, "phone", json!({"controls": ["pause", "seek", "skip"]})).await;
    for body in [
        json!({"command": "pause"}),
        json!({"command": "seek", "position_ms": 3_600_000}),
        json!({"command": "skip", "offset_ms": -30_000}),
    ] {
        assert_eq!(command(&w, &w.viewer, &timeshifts, body.clone()).await.status, StatusCode::ACCEPTED, "{body}");
    }
    // Its length isn't known: a seek goes at most a day in.
    for body in [
        json!({"command": "skip", "offset_ms": 600_001}),
        json!({"command": "seek", "position_ms": 24 * 3_600_000 + 1}),
        json!({"command": "seek", "position_ms": i64::MAX}),
    ] {
        assert_eq!(command(&w, &w.viewer, &timeshifts, body.clone()).await.status, StatusCode::BAD_REQUEST, "{body}");
    }
    let day = json!({"command": "seek", "position_ms": 24 * 3_600_000});
    assert_eq!(command(&w, &w.viewer, &timeshifts, day).await.status, StatusCode::ACCEPTED);

    // Its user's alone, an administrator's request included.
    for token in [&w.other, &w.admin] {
        let refused = command(&w, token, &session, json!({"command": "next"})).await;
        assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());
    }
}

#[tokio::test]
async fn stopping_a_live_viewer_ends_it() {
    let (w, one, _) = live_world().await;
    let app = &w.app;
    let session = watch(&w, &w.viewer, one, "tv", json!({"controls": ["next"]})).await;
    let uri = format!("/api/sessions/{session}");

    // Only its user or an administrator.
    assert_eq!(app.delete(&uri, &w.other).await.status, StatusCode::FORBIDDEN);
    let mut events = app.state.events.subscribe();
    let stop = async {
        let stopped = app.call(Method::DELETE, &uri, Some(&w.admin), Some(json!({"message": "Bedtime."})), &[]).await;
        assert_eq!(stopped.status, StatusCode::NO_CONTENT, "{}", stopped.text());
    };
    let heard = events_until(&w, &w.viewer, stop, "session_stopped", Duration::from_secs(10)).await;
    let expected = json!({"type": "session_stopped", "session_id": session, "message": "Bedtime.", "by_admin": true});
    assert_eq!(events_of(&heard, "session_stopped"), vec![expected]);
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()));

    // Its player is told why from then on.
    let gone = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &w.viewer).await;
    assert_eq!((gone.status, gone.body["message"].clone()), (StatusCode::GONE, json!("Bedtime.")), "{}", gone.text());
    assert!(app.get("/api/sessions", &w.viewer).await.body.as_array().unwrap().is_empty());
    assert_eq!(command(&w, &w.viewer, &session, json!({"command": "next"})).await.status, StatusCode::NOT_FOUND);
    // Stopped already is fine, to its user; anyone else is refused.
    assert_eq!(app.delete(&uri, &w.viewer).await.status, StatusCode::NO_CONTENT);
    assert_eq!(app.delete(&uri, &w.other).await.status, StatusCode::FORBIDDEN);

    // Its user stops their own: the stream a TV reads for it ends too.
    let session = watch(&w, &w.viewer, one, "tv", json!({})).await;
    let request = axum::http::Request::builder()
        .uri(format!("/api/live/channels/{one}/stream.ts?client_id=tv-stream"))
        .header("authorization", format!("Bearer {}", w.viewer))
        .body(axum::body::Body::empty())
        .unwrap();
    let reader = tower::ServiceExt::oneshot(app.api.clone(), request).await.unwrap();
    assert_eq!(reader.status(), StatusCode::OK);
    assert_eq!(app.delete(&format!("/api/sessions/{session}"), &w.viewer).await.status, StatusCode::NO_CONTENT);
    let mut stream = reader.into_body().into_data_stream();
    let ended = tokio::time::timeout(Duration::from_secs(5), async {
        while let Some(chunk) = stream.next().await {
            chunk.unwrap();
        }
    })
    .await;
    assert!(ended.is_ok(), "the stream goes on");
    let gone = app.get(&format!("/api/live/sessions/{session}/index.m3u8"), &w.viewer).await;
    assert_eq!(gone.status, StatusCode::GONE);
}

// ------------------------------------------------------------------ tracks

/// Gives the film the streams a probe would find: H.264 video, English
/// audio (the default) and French surround audio, forced English subtitles
/// and French ones.
async fn with_tracks(w: &World) {
    use pley_transcoder_api::{MediaInfo, MediaStream, StreamKind};
    let stream = |index, kind, codec: &str, language: Option<&str>| MediaStream {
        index,
        kind,
        codec: codec.into(),
        language: language.map(str::to_owned),
        ..Default::default()
    };
    let mut video = stream(0, StreamKind::Video, "h264", None);
    (video.width, video.height, video.pix_fmt) = (Some(1920), Some(1080), Some("yuv420p".into()));
    let mut english = stream(1, StreamKind::Audio, "aac", Some("eng"));
    (english.channels, english.default) = (Some(2), true);
    let mut french = stream(2, StreamKind::Audio, "aac", Some("fre"));
    (french.channels, french.title) = (Some(6), Some("Surround".into()));
    let mut signs = stream(3, StreamKind::Subtitle, "subrip", Some("eng"));
    (signs.forced, signs.title, signs.text_based) = (true, Some("Signs".into()), Some(true));
    let mut subtitles = stream(4, StreamKind::Subtitle, "subrip", Some("fre"));
    subtitles.text_based = Some(true);
    let info = MediaInfo {
        container: Some("mkv".into()),
        duration_ms: Some(LENGTH_MS),
        streams: vec![video, english, french, signs, subtitles],
        ..Default::default()
    };
    sqlx::query("UPDATE media_files SET media_info = ?, video_codec = 'h264', audio_codec = 'aac' WHERE id = ?")
        .bind(serde_json::to_string(&info).unwrap())
        .bind(w.app.file_of(w.film).await)
        .execute(&w.app.state.db.write)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_change_of_track_is_one_of_the_files() {
    let w = world().await;
    with_tracks(&w).await;
    let session = play(&w, &w.viewer).await;
    // The player said it changes neither.
    for body in [json!({"command": "audio", "stream_index": 2}), json!({"command": "subtitles", "stream_index": 4})] {
        let refused = command(&w, &w.viewer, &session, body.clone()).await;
        assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_controllable")));
    }
    let controls = json!({"client_id": "tv", "controls": ["audio", "subtitles"]});
    let session = play_with(&w, &w.viewer, controls, &[]).await;

    let french = async {
        let sent = command(&w, &w.viewer, &session, json!({"command": "audio", "stream_index": 2})).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, french, "player_command", Duration::from_secs(10)).await;
    let expected = json!({
        "type": "player_command", "session_id": session, "command": "audio", "position_ms": null, "offset_ms": null,
        "stream_index": 2, "quality": null,
    });
    assert_eq!(events_of(&heard, "player_command"), vec![expected]);
    let off = async {
        let body = json!({"command": "subtitles", "stream_index": -1, "position_ms": 5});
        assert_eq!(command(&w, &w.viewer, &session, body).await.status, StatusCode::ACCEPTED);
    };
    let heard = events_until(&w, &w.viewer, off, "player_command", Duration::from_secs(10)).await;
    let event = &events_of(&heard, "player_command")[0];
    assert_eq!((event["stream_index"].clone(), event["position_ms"].clone()), (json!(-1), Value::Null));

    for body in [
        json!({"command": "subtitles", "stream_index": 3}),
        json!({"command": "subtitles", "stream_index": 4}),
        json!({"command": "audio", "stream_index": 1}),
    ] {
        assert_eq!(command(&w, &w.viewer, &session, body.clone()).await.status, StatusCode::ACCEPTED, "{body}");
    }
    for body in [
        json!({"command": "audio"}),
        json!({"command": "audio", "stream_index": 0}),
        json!({"command": "audio", "stream_index": 3}),
        json!({"command": "audio", "stream_index": -1}),
        json!({"command": "audio", "stream_index": 9}),
        json!({"command": "subtitles"}),
        json!({"command": "subtitles", "stream_index": 1}),
        json!({"command": "subtitles", "stream_index": -2}),
        json!({"command": "subtitles", "stream_index": "3"}),
    ] {
        let refused = command(&w, &w.viewer, &session, body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}: {}", refused.text());
    }
}

#[tokio::test]
async fn sessions_say_which_tracks_play_and_which_there_are() {
    let w = world().await;
    let app = &w.app;
    with_tracks(&w).await;
    let session = play(&w, &w.viewer).await;
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    // What the play request picked: the default audio, and the forced
    // subtitles in its language, as the user's choices have it.
    assert_eq!((listed[0]["audio_index"].clone(), listed[0]["subtitle_index"].clone()), (json!(1), json!(3)));
    let tracks = json!({
        "audio": [
            {"index": 1, "language": "eng", "title": null, "codec": "aac", "channels": 2, "default": true, "forced": false},
            {"index": 2, "language": "fre", "title": "Surround", "codec": "aac", "channels": 6, "default": false,
             "forced": false},
        ],
        "subtitles": [
            {"index": 3, "language": "eng", "title": "Signs", "codec": "subrip", "channels": null, "default": false,
             "forced": true},
            {"index": 4, "language": "fre", "title": null, "codec": "subrip", "channels": null, "default": false,
             "forced": false},
        ],
    });
    assert_eq!(listed[0]["tracks"], tracks);

    // The player says what it plays: remotes hear of a change at once.
    let progress = format!("/api/items/{}/progress", w.film);
    let report = |audio: Value, subtitles: Value| {
        json!({"position_ms": 1_000, "state": "paused", "session_id": session, "audio_index": audio,
               "subtitle_index": subtitles})
    };
    assert_eq!(app.post(&progress, &w.viewer, report(json!(1), json!(3))).await.status, StatusCode::NO_CONTENT);
    let mut events = app.state.events.subscribe();
    assert_eq!(app.post(&progress, &w.viewer, report(json!(1), json!(3))).await.status, StatusCode::NO_CONTENT);
    assert!(!kinds(&mut events).contains(&"sessions_changed".to_owned()), "the same tracks");
    assert_eq!(app.post(&progress, &w.viewer, report(json!(2), json!(-1))).await.status, StatusCode::NO_CONTENT);
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "another track");
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    assert_eq!((listed[0]["audio_index"].clone(), listed[0]["subtitle_index"].clone()), (json!(2), json!(-1)));
    // A report that doesn't say, or says nothing a file has, changes nothing.
    assert_eq!(app.post(&progress, &w.viewer, report(Value::Null, json!(-7))).await.status, StatusCode::NO_CONTENT);
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    assert_eq!((listed[0]["audio_index"].clone(), listed[0]["subtitle_index"].clone()), (json!(2), json!(-1)));

    // A file whose tracks aren't known says nothing of them.
    sqlx::query("UPDATE media_files SET media_info = NULL").execute(&app.state.db.write).await.unwrap();
    let other = play_with(&w, &w.other, json!({}), &[]).await;
    let theirs = app.get("/api/sessions", &w.other).await.body;
    assert_eq!(theirs[0]["session_id"], json!(other));
    assert_eq!((theirs[0]["audio_index"].clone(), theirs[0]["subtitle_index"].clone()), (Value::Null, Value::Null));
    assert_eq!(theirs[0]["tracks"], json!({"audio": [], "subtitles": []}));
}

#[tokio::test]
async fn a_change_of_quality_is_one_the_player_offers() {
    let w = world().await;
    let app = &w.app;
    with_tracks(&w).await;
    // A 1080p file at 10 Mbps: 8 Mbps and below make it smaller.
    sqlx::query("UPDATE media_files SET width = 1920, height = 1080, bitrate = 10000000")
        .execute(&app.state.db.write)
        .await
        .unwrap();
    let session = play_with(&w, &w.viewer, json!({"client_id": "tv", "controls": ["quality"]}), &[]).await;
    let listed = app.get("/api/sessions", &w.viewer).await.body;
    let offered: Vec<Value> = listed[0]["qualities"].as_array().unwrap().iter().map(|q| q["id"].clone()).collect();
    assert_eq!(offered, [json!("original"), json!("auto"), json!("8m"), json!("4m"), json!("2m")]);
    assert_eq!(listed[0]["qualities"][2], json!({"id": "8m", "label": "8 Mbps 1080p"}));
    assert_eq!(listed[0]["quality"], Value::Null, "not said yet");

    let lower = async {
        let sent = command(&w, &w.viewer, &session, json!({"command": "quality", "quality": "8m"})).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, lower, "player_command", Duration::from_secs(10)).await;
    let expected = json!({
        "type": "player_command", "session_id": session, "command": "quality", "position_ms": null, "offset_ms": null,
        "stream_index": null, "quality": "8m",
    });
    assert_eq!(events_of(&heard, "player_command"), vec![expected]);
    for body in [json!({"command": "quality"}), json!({"command": "quality", "quality": "20m"})] {
        let refused = command(&w, &w.viewer, &session, body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}: {}", refused.text());
    }
    // A player that didn't say it changes quality is sent none.
    let other = play(&w, &w.viewer).await;
    let refused = command(&w, &w.viewer, &other, json!({"command": "quality", "quality": "auto"})).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_controllable")));

    // The player says which it plays: remotes hear of a change at once.
    let progress = format!("/api/items/{}/progress", w.film);
    let report =
        |quality: &str| json!({"position_ms": 1_000, "state": "playing", "session_id": session, "quality": quality});
    let mut events = app.state.events.subscribe();
    assert_eq!(app.post(&progress, &w.viewer, report("8m")).await.status, StatusCode::NO_CONTENT);
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "another quality");
    let ours = |listed: Value| listed.as_array().unwrap().iter().find(|s| s["session_id"] == json!(session)).cloned();
    assert_eq!(ours(app.get("/api/sessions", &w.viewer).await.body).unwrap()["quality"], json!("8m"));
    assert_eq!(app.post(&progress, &w.viewer, report("9m")).await.status, StatusCode::NO_CONTENT);
    assert_eq!(
        ours(app.get("/api/sessions", &w.viewer).await.body).unwrap()["quality"],
        json!("8m"),
        "none of the menu's"
    );
}

// ------------------------------------------------------------------ casting

type Body = axum::body::BodyDataStream;

/// An events stream of `token`'s user, opened with `query` and held: the
/// body it sends. A receiver it names lasts as long as it is held.
async fn stream(w: &World, token: &str, query: &str) -> Body {
    let request = axum::http::Request::builder()
        .uri(format!("/api/events?{query}"))
        .header("authorization", format!("Bearer {token}"))
        .body(axum::body::Body::empty())
        .unwrap();
    let response = tower::ServiceExt::oneshot(w.app.api.clone(), request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.into_body().into_data_stream()
}

/// What `stream` sent until `until` showed up, or `wait` passed.
async fn read_until(stream: &mut Body, until: &str, wait: Duration) -> String {
    let mut received = String::new();
    let read = async {
        while let Some(chunk) = stream.next().await {
            received.push_str(&String::from_utf8_lossy(&chunk.unwrap()));
            if received.contains(until) {
                return;
            }
        }
    };
    let _ = tokio::time::timeout(wait, read).await;
    received
}

async fn devices(w: &World, token: &str) -> Value {
    let listed = w.app.get("/api/remote/devices", token).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    listed.body
}

/// A cast to `receiver`. To another profile's (`profile_id`), with the
/// `device_id` the caller's household list shows for it, as a remote sends
/// it, unless `body` names one.
async fn cast(w: &World, token: &str, receiver: &str, mut body: Value) -> common::Reply {
    if body.get("profile_id").is_some() && body.get("device_id").is_none() {
        let listed = w.app.get("/api/remote/devices?household=1", token).await.body;
        let device = listed.as_array().and_then(|all| all.iter().find(|d| d["receiver_id"] == receiver));
        if let Some(device) = device {
            body["device_id"] = device["device_id"].clone();
        }
    }
    w.app.post(&format!("/api/remote/devices/{receiver}/cast"), token, body).await
}

#[tokio::test]
async fn a_receiver_is_listed_while_its_stream_is_open() {
    let w = world().await;
    let app = &w.app;
    let mut events = app.state.events.subscribe();
    let tv =
        stream(&w, &w.viewer, "receiver=tv-1&device_name=%20Den%20TV%20&device_kind=tv&casts=live,item,fax,switch")
            .await;
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "a device appeared");
    let listed = devices(&w, &w.viewer).await;
    let device_id = listed[0]["device_id"].as_str().unwrap().to_owned();
    assert!(device_id.starts_with("web-"), "{device_id}");
    let expected = json!([{"receiver_id": "tv-1", "device_id": device_id, "name": "Den TV", "kind": "tv", "casts": ["item", "live"]}]);
    assert_eq!(listed, expected);
    // Remotes merge it with what it plays by its device.
    play(&w, &w.viewer).await;
    assert_eq!(app.get("/api/sessions", &w.viewer).await.body[0]["device_id"], json!(device_id));

    // The household's other profiles list it, on the viewer's profile, an
    // administrator's too (tests below cast there).
    let on_viewer = json!({"id": w.viewer_id, "name": "viewer"});
    for token in [&w.other, &w.admin] {
        assert_eq!(devices(&w, token).await, json!([]), "without household=1, their own alone");
        let theirs = household(&w, token).await;
        assert_eq!(
            (theirs[0]["receiver_id"].clone(), theirs[0]["profile"].clone()),
            (json!("tv-1"), on_viewer.clone())
        );
    }
    // Streams that don't name a receiver, or name it wrong, are none.
    let plain = stream(&w, &w.viewer, "").await;
    let spaced = stream(&w, &w.viewer, "receiver=tv%202&casts=item").await;
    let long = stream(&w, &w.viewer, &format!("receiver={}&casts=item", "a".repeat(129))).await;
    let twice = stream(&w, &w.viewer, "receiver=tv-3&receiver=tv-4").await;
    assert_eq!(devices(&w, &w.viewer).await, expected);

    // Gone with its stream.
    let _ = kinds(&mut events);
    drop(tv);
    assert_eq!(devices(&w, &w.viewer).await, json!([]));
    assert!(kinds(&mut events).contains(&"sessions_changed".to_owned()), "a device went");
    drop((plain, spaced, long, twice));
}

#[tokio::test]
async fn a_device_is_listed_once() {
    let w = world().await;
    let app = &w.app;
    // Two tabs of one sign-in are one device: the one that connected last
    // is listed. Two streams of one receiver count once.
    let first = stream(&w, &w.viewer, "receiver=tab-1&device_name=Kitchen&casts=item").await;
    let second = stream(&w, &w.viewer, "receiver=tab-2&device_name=Kitchen&casts=item").await;
    let again = stream(&w, &w.viewer, "receiver=tab-2&device_name=Kitchen&casts=item").await;
    // An app's sign-in is another device, whose kind it says.
    let (android, _) = app.app_token(w.viewer_id, "library play").await;
    let phone = stream(&w, &android, "receiver=phone-1&device_name=Bedroom&device_kind=phone&casts=item,live").await;

    let listed = devices(&w, &w.viewer).await;
    let ids = |listed: &Value| -> Vec<String> {
        listed.as_array().unwrap().iter().map(|d| d["receiver_id"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(ids(&listed), ["phone-1", "tab-2"], "by name: {listed}");
    assert_eq!((listed[0]["name"].clone(), listed[1]["name"].clone()), (json!("Bedroom"), json!("Kitchen")));
    assert!(listed[0]["device_id"].as_str().unwrap().starts_with("app-"), "{listed}");
    assert_eq!((listed[0]["kind"].clone(), listed[1]["kind"].clone()), (json!("phone"), json!("browser")));
    drop(second);
    assert_eq!(ids(&devices(&w, &w.viewer).await), ["phone-1", "tab-2"], "its other stream is open");
    drop(again);
    assert_eq!(ids(&devices(&w, &w.viewer).await), ["phone-1", "tab-1"]);

    // Apps list them with the play scope.
    let (browse, _) = app.app_token(w.viewer_id, "library").await;
    let refused = app.app_call(Method::GET, "/api/remote/devices", &browse, None).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::FORBIDDEN, json!("insufficient_scope")));
    let listed = app.app_call(Method::GET, "/api/remote/devices", &android, None).await;
    assert_eq!(ids(&listed.body), ["phone-1", "tab-1"]);
    drop((first, phone));
}

#[tokio::test]
async fn a_cast_reaches_the_users_own_streams() {
    let w = world().await;
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    let chrome =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/140.0 Safari/537.36";
    let send = async {
        let body = json!({"item_id": w.film, "start_ms": 5_000});
        let uri = "/api/remote/devices/tv-1/cast";
        let sent = w.app.call(Method::POST, uri, Some(&w.viewer), Some(body), &[("user-agent", chrome)]).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let tokens = [w.viewer.as_str(), w.other.as_str(), w.admin.as_str()];
    let heard = streams_until(&w, &tokens, send, r#""type":"cast""#, Duration::from_secs(1)).await;
    let expected = json!({
        "type": "cast", "receiver_id": "tv-1", "item_id": w.film, "playlist_id": null, "channel_id": null,
        "start_ms": 5_000, "shuffle": false, "audio_index": null, "subtitle_index": null,
        "from": "Chrome on Windows",
    });
    assert_eq!(events_of(&heard[0], "cast"), vec![expected.clone()], "the user's other streams");
    assert!(events_of(&heard[1], "cast").is_empty(), "nobody else's: {}", heard[1]);
    assert!(events_of(&heard[2], "cast").is_empty(), "an administrator's neither: {}", heard[2]);
    let received = read_until(&mut tv, r#""type":"cast""#, Duration::from_secs(10)).await;
    assert_eq!(events_of(&received, "cast"), vec![expected], "the receiver's own");

    // A playlist of the user's, shuffled.
    let made = w.app.post("/api/playlists", &w.viewer, json!({"title": "Mine", "item_ids": [w.film]})).await;
    assert_eq!(made.status, StatusCode::CREATED, "{}", made.text());
    let playlist = made.body["id"].as_i64().unwrap();
    let send = async {
        let sent = cast(&w, &w.viewer, "tv-1", json!({"playlist_id": playlist, "shuffle": true})).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, send, r#""type":"cast""#, Duration::from_secs(10)).await;
    let event = &events_of(&heard, "cast")[0];
    assert_eq!((event["playlist_id"].clone(), event["item_id"].clone()), (json!(playlist), Value::Null));
    assert_eq!((event["shuffle"].clone(), event["start_ms"].clone()), (json!(true), Value::Null));
}

#[tokio::test]
async fn a_cast_carries_the_tracks_picked() {
    let w = world().await;
    with_tracks(&w).await;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    let send = async {
        let body = json!({"item_id": w.film, "audio_index": 2, "subtitle_index": -1});
        let sent = cast(&w, &w.viewer, "tv-1", body).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, send, r#""type":"cast""#, Duration::from_secs(10)).await;
    let event = &events_of(&heard, "cast")[0];
    assert_eq!((event["audio_index"].clone(), event["subtitle_index"].clone()), (json!(2), json!(-1)));

    let made = w.app.post("/api/playlists", &w.viewer, json!({"title": "Mine", "item_ids": [w.film]})).await;
    let playlist = made.body["id"].clone();
    for body in [
        json!({"item_id": w.film, "audio_index": 3}),
        json!({"item_id": w.film, "subtitle_index": 1}),
        json!({"item_id": w.film, "subtitle_index": -2}),
        json!({"playlist_id": playlist, "audio_index": 1}),
    ] {
        let refused = cast(&w, &w.viewer, "tv-1", body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}: {}", refused.text());
    }
}

/// Gives the film (with [`with_tracks`]) a second version whose tracks are
/// laid out otherwise: English audio, then an English commentary, the
/// forced English signs, then full English subtitles.
async fn with_second_version(w: &World) {
    use pley_transcoder_api::{MediaInfo, MediaStream, StreamKind};
    let stream = |index, kind, language: &str, title: Option<&str>| MediaStream {
        index,
        kind,
        codec: if kind == StreamKind::Subtitle { "subrip" } else { "aac" }.into(),
        language: Some(language.to_owned()),
        title: title.map(str::to_owned),
        ..Default::default()
    };
    let mut video = MediaStream { index: 0, kind: StreamKind::Video, codec: "h264".into(), ..Default::default() };
    (video.width, video.height, video.pix_fmt) = (Some(1920), Some(1080), Some("yuv420p".into()));
    let mut english = stream(1, StreamKind::Audio, "eng", None);
    english.default = true;
    let mut signs = stream(3, StreamKind::Subtitle, "eng", Some("Signs"));
    signs.forced = true;
    let streams = vec![
        video,
        english,
        stream(2, StreamKind::Audio, "eng", Some("Commentary")),
        signs,
        stream(4, StreamKind::Subtitle, "eng", None),
    ];
    let info = MediaInfo { container: Some("mkv".into()), duration_ms: Some(LENGTH_MS), streams, ..Default::default() };
    sqlx::query(
        "INSERT INTO media_files (item_id, library_id, path, size, mtime, added_at, updated_at, media_info,
                                  video_codec, audio_codec)
         SELECT item_id, library_id, path || '.other.mkv', size, mtime, added_at, updated_at, ?, 'h264', 'aac'
         FROM media_files WHERE id = ?",
    )
    .bind(serde_json::to_string(&info).unwrap())
    .bind(w.app.file_of(w.film).await)
    .execute(&w.app.state.db.write)
    .await
    .unwrap();
}

/// The audio and the subtitles a cast of the film that picked `audio` and
/// `subtitles` reaches `tv-1` with.
async fn tracks_cast(w: &World, audio: i64, subtitles: i64) -> (Value, Value) {
    let send = async {
        let body = json!({"item_id": w.film, "audio_index": audio, "subtitle_index": subtitles});
        let sent = cast(w, &w.viewer, "tv-1", body).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(w, &w.viewer, send, r#""type":"cast""#, Duration::from_secs(10)).await;
    let event = &events_of(&heard, "cast")[0];
    (event["audio_index"].clone(), event["subtitle_index"].clone())
}

#[tokio::test]
async fn a_cast_carries_a_track_only_where_it_is_the_same_in_every_version() {
    let w = world().await;
    with_tracks(&w).await;
    with_second_version(&w).await;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    // The receiver plays the version it plays best: an index that is the
    // same track in both goes, as do subtitles off.
    assert_eq!(tracks_cast(&w, 1, 3).await, (json!(1), json!(3)));
    assert_eq!(tracks_cast(&w, 1, -1).await, (json!(1), json!(-1)));
    // French in one version is the commentary or English in the other: the
    // receiver starts with what the saved choice gives the version it plays.
    assert_eq!(tracks_cast(&w, 2, 4).await, (Value::Null, Value::Null));
    // One version alone, as before.
    sqlx::query("DELETE FROM media_files WHERE path LIKE '%.other.mkv'").execute(&w.app.state.db.write).await.unwrap();
    assert_eq!(tracks_cast(&w, 2, 4).await, (json!(2), json!(4)));
}

/// Where the cast `token` sends to `tv-1`, saying `user_agent`, says it
/// came from.
async fn cast_from(w: &World, token: &str, user_agent: &str) -> Value {
    let send = async {
        let uri = "/api/remote/devices/tv-1/cast";
        let body = Some(json!({"item_id": w.film}));
        let sent = w.app.call(Method::POST, uri, Some(token), body, &[("user-agent", user_agent)]).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(w, &w.viewer, send, r#""type":"cast""#, Duration::from_secs(10)).await;
    events_of(&heard, "cast")[0]["from"].clone()
}

#[tokio::test]
async fn a_cast_comes_from_the_name_the_remote_gave_its_device() {
    let w = world().await;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    let (android, _) = w.app.app_token(w.viewer_id, "library play").await;
    // A remote that isn't a receiver is named from its User-Agent.
    assert_eq!(cast_from(&w, &android, "pleyAndroid/0.1.6").await, json!("Pley for Android"));
    // One that is goes by the name it gave its device there.
    let _phone = stream(&w, &android, "receiver=phone-1&device_name=Bedroom&device_kind=phone&casts=item").await;
    assert_eq!(cast_from(&w, &android, "pleyAndroid/0.1.6").await, json!("Bedroom"));
}

#[tokio::test]
async fn a_cast_from_home_assistant_says_so() {
    let w = world().await;
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    // Pley for Home Assistant plays nothing itself: the TV it sends a title
    // to names it as people know it.
    let agent = "pleyHomeAssistant/0.1.0 (Home Assistant 2026.11.0)";
    let home = first_party_token(&w, w.viewer_id, common::HOMEASSISTANT_APP, agent).await;
    assert_eq!(cast_from(&w, &home, agent).await, json!("Home Assistant"));
    let received = read_until(&mut tv, r#""type":"cast""#, Duration::from_secs(10)).await;
    assert_eq!(events_of(&received, "cast")[0]["from"], json!("Home Assistant"), "the receiver's own");
}

#[tokio::test]
async fn a_cast_is_checked() {
    let w = world().await;
    let app = &w.app;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    let _radio = stream(&w, &w.viewer, "receiver=radio&casts=live").await;
    let film = json!({"item_id": w.film});

    // Someone else's receiver is as unknown as one that isn't there.
    for (token, receiver) in [(&w.other, "tv-1"), (&w.admin, "tv-1"), (&w.viewer, "tv-2")] {
        let refused = cast(&w, token, receiver, film.clone()).await;
        assert_eq!(refused.status, StatusCode::NOT_FOUND, "{receiver}: {}", refused.text());
    }
    // One target, the user may see, that the receiver plays.
    for body in [
        json!({}),
        json!({"item_id": w.film, "playlist_id": 1}),
        json!({"item_id": w.film, "channel_id": 1}),
        json!({"item_id": "film"}),
        json!({"item_id": w.film, "start_ms": -1}),
        json!({"item_id": w.film, "start_ms": 24 * 3_600_000 + 1}),
    ] {
        let refused = cast(&w, &w.viewer, "tv-1", body.clone()).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{body}: {}", refused.text());
    }
    assert_eq!(cast(&w, &w.viewer, "tv-1", json!({"item_id": 999_999})).await.status, StatusCode::NOT_FOUND);
    let theirs = app.post("/api/playlists", &w.other, json!({"title": "Theirs", "item_ids": [w.film]})).await;
    let theirs = json!({"playlist_id": theirs.body["id"]});
    assert_eq!(cast(&w, &w.viewer, "tv-1", theirs).await.status, StatusCode::NOT_FOUND, "another user's playlist");
    let refused = cast(&w, &w.viewer, "radio", film.clone()).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_castable")));
    let day = json!({"item_id": w.film, "start_ms": 24 * 3_600_000});
    assert_eq!(cast(&w, &w.viewer, "tv-1", day).await.status, StatusCode::ACCEPTED);

    // A title in a library the user can't open is unknown to them.
    let (kid, _) = app.user(&w.admin, "kid", json!({"all_libraries": false, "library_ids": []})).await;
    let _kids_tv = stream(&w, &kid, "receiver=tv-1&casts=item").await;
    let refused = cast(&w, &kid, "tv-1", film.clone()).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());

    // Apps cast with the play scope.
    let (browse, _) = app.app_token(w.viewer_id, "library").await;
    let refused = app.app_call(Method::POST, "/api/remote/devices/tv-1/cast", &browse, Some(film.clone())).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::FORBIDDEN, json!("insufficient_scope")));
    let (phone, _) = app.app_token(w.viewer_id, "library play").await;
    let sent = app.app_call(Method::POST, "/api/remote/devices/tv-1/cast", &phone, Some(film)).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
}

#[tokio::test]
async fn casts_are_limited_each_second() {
    let w = world().await;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item").await;
    let _box = stream(&w, &w.viewer, "receiver=box&casts=item").await;
    let mut answers = Vec::new();
    for _ in 0..12 {
        answers.push(cast(&w, &w.viewer, "tv-1", json!({"item_id": w.film})).await.status);
    }
    // All within a second, unless the machine is very slow: ten at most.
    let sent = answers.iter().filter(|s| **s == StatusCode::ACCEPTED).count();
    assert!(answers.contains(&StatusCode::TOO_MANY_REQUESTS), "{answers:?}");
    assert!(sent >= 10, "{answers:?}");
    // Another receiver has its own.
    assert_eq!(cast(&w, &w.viewer, "box", json!({"item_id": w.film})).await.status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_channel_is_cast_with_live_tv_access() {
    let (w, one, _) = live_world().await;
    let app = &w.app;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,live").await;
    let _films = stream(&w, &w.viewer, "receiver=films&casts=item").await;

    let send = async {
        let sent = cast(&w, &w.viewer, "tv-1", json!({"channel_id": one})).await;
        assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    };
    let heard = events_until(&w, &w.viewer, send, r#""type":"cast""#, Duration::from_secs(10)).await;
    let event = &events_of(&heard, "cast")[0];
    assert_eq!((event["channel_id"].clone(), event["item_id"].clone()), (json!(one), Value::Null));
    let refused = cast(&w, &w.viewer, "films", json!({"channel_id": one})).await;
    assert_eq!((refused.status, refused.body["code"].clone()), (StatusCode::CONFLICT, json!("not_castable")));
    assert_eq!(cast(&w, &w.viewer, "tv-1", json!({"channel_id": 999_999})).await.status, StatusCode::NOT_FOUND);

    // Live TV for administrators only: the user casts no channel.
    let mut settings = app.get("/api/live/settings", &w.admin).await.body;
    settings["access"] = json!("admins");
    assert_eq!(app.put("/api/live/settings", &w.admin, settings).await.status, StatusCode::OK);
    let refused = cast(&w, &w.viewer, "tv-1", json!({"channel_id": one})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());
}

// ------------------------------------------------------------------ the household's receivers

/// The OAuth grant an app switches profile with (tests/app_profiles.rs).
const SWITCH: &str = "urn:pley:params:oauth:grant-type:switch-profile";

fn form(pairs: &[(&str, &str)]) -> String {
    url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs).finish()
}

/// `token`'s list of receivers, the household's other profiles' too.
async fn household(w: &World, token: &str) -> Value {
    let listed = w.app.get("/api/remote/devices?household=1", token).await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    listed.body
}

/// `token`'s profile id.
async fn id_of(w: &World, token: &str) -> i64 {
    w.app.get("/api/auth/me", token).await.body["id"].as_i64().unwrap()
}

/// The one cast `tv` hears within a moment.
async fn heard_cast(tv: &mut Body) -> Value {
    let received = read_until(tv, r#""type":"cast""#, Duration::from_secs(2)).await;
    let casts = events_of(&received, "cast");
    assert_eq!(casts.len(), 1, "{received}");
    casts[0].clone()
}

#[tokio::test]
async fn someone_outside_the_household_neither_lists_nor_casts_to_its_receivers() {
    let w = world().await;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    let (friend, _) = w.app.user(&w.admin, "friend", json!({"home": false})).await;
    assert_eq!(household(&w, &friend).await, json!([]));
    let refused = cast(&w, &friend, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
    // Nor does a home member reach it outside: the friend's own receiver.
    let _theirs = stream(&w, &friend, "receiver=tv-9&casts=item,switch").await;
    let friend_id = id_of(&w, &friend).await;
    let refused = cast(&w, &w.other, "tv-9", json!({"item_id": w.film, "profile_id": friend_id})).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
}

#[tokio::test]
async fn a_cast_to_another_profiles_receiver_carries_a_ticket_it_switches_with_once() {
    let w = world().await;
    let app = &w.app;
    let other_id = id_of(&w, &w.other).await;
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    let sent = cast(&w, &w.other, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    // It reaches the viewer's streams, with the caster's profile.
    let heard = heard_cast(&mut tv).await;
    assert_eq!((heard["item_id"].clone(), heard["profile_id"].clone()), (json!(w.film), json!(other_id)));
    let ticket = heard["switch_ticket"].as_str().unwrap().to_owned();

    // The device the cast went to switches with it, as the web app's switch.
    let switched = app.post("/api/auth/switch", &w.viewer, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    assert_eq!(switched.body["user"]["id"], json!(other_id));
    // Once: the same ticket again gets nothing (shown by another sign-in of
    // the viewer's; one not spent yet is refused there too, below).
    let viewer_again = app.login("viewer", "test-pass-1").await;
    let spent = app.post("/api/auth/switch", &viewer_again, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!((spent.status, &spent.body["code"]), (StatusCode::FORBIDDEN, &json!("ticket_spent")));

    // A ticket shown by another device is spent, and the device it was for
    // can't use it after: someone copied it. (Another receiver id: the first
    // sign-in's stream is still listed as tv-1.)
    let mut tv = stream(&w, &viewer_again, "receiver=tv-2&casts=item,switch").await;
    cast(&w, &w.other, "tv-2", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    let elsewhere = app.login("viewer", "test-pass-1").await;
    let copied = app.post("/api/auth/switch", &elsewhere, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!(copied.body["code"], json!("ticket_spent"));
    let late = app.post("/api/auth/switch", &viewer_again, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!(late.body["code"], json!("ticket_spent"));
    // Nor does a ticket switch to anyone but the caster.
    cast(&w, &w.other, "tv-2", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    let admin_id = id_of(&w, &w.admin).await;
    let wrong = app.post("/api/auth/switch", &viewer_again, json!({"user_id": admin_id, "ticket": ticket})).await;
    assert_eq!(wrong.body["code"], json!("ticket_spent"));
}

/// A TV's event stream as its app opens it: a receiver that switches.
const TV: &str = "receiver=tv-1&device_name=Living%20room%20TV&device_kind=tv&casts=item,switch";

/// The devices `token`'s household list shows under receiver `id`, by
/// `device_id`.
async fn listed_as(w: &World, token: &str, id: &str) -> Vec<Value> {
    let listed = household(w, token).await;
    listed.as_array().unwrap().iter().filter(|d| d["receiver_id"] == id).map(|d| d["device_id"].clone()).collect()
}

#[tokio::test]
async fn a_device_back_with_a_new_token_is_listed_again() {
    let w = world().await;
    let app = &w.app;
    let other_id = id_of(&w, &w.other).await;
    let first = stream(&w, &w.viewer, TV).await;
    let [old] = listed_as(&w, &w.other, "tv-1").await.try_into().unwrap();
    // The TV signed in again, a device of another id to the server, while
    // its first sign-in's stream lingers: listed at once, beside it, and
    // cast to as the device it is, without waiting for the old one to go.
    let again = app.login("viewer", "test-pass-1").await;
    let mut tv = stream(&w, &again, TV).await;
    let both = listed_as(&w, &w.other, "tv-1").await;
    assert!(both.len() == 2 && both.contains(&old), "{both:?}");
    let new = both.into_iter().find(|d| *d != old).unwrap();
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "device_id": new});
    let sent = cast(&w, &w.other, "tv-1", body).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    // Once the first stream goes, the new one is listed alone.
    drop(first);
    assert_eq!(listed_as(&w, &w.other, "tv-1").await, [new]);
    let switched = app.post("/api/auth/switch", &again, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
}

#[tokio::test]
async fn a_look_alike_never_takes_the_tvs_place_before_or_after_the_tv_drops() {
    let w = world().await;
    // The TV's app, and another sign-in of the viewer's (a phone's app)
    // that names itself after it: the TV's id and name.
    let (tv_token, _) = w.app.app_token(w.viewer_id, "library play profiles").await;
    let (phone_token, _) = w.app.app_token(w.viewer_id, "library play profiles").await;
    let tv = stream(&w, &tv_token, TV).await;
    let [tv_device] = listed_as(&w, &w.other, "tv-1").await.try_into().unwrap();

    // Before the TV drops: both are listed, under one name, which the apps
    // number.
    let copy = stream(&w, &phone_token, TV).await;
    let both = listed_as(&w, &w.other, "tv-1").await;
    assert!(both.len() == 2 && both.contains(&tv_device), "{both:?}");
    let own = devices(&w, &w.viewer).await;
    let names: Vec<_> = own.as_array().unwrap().iter().map(|d| d["name"].clone()).collect();
    assert_eq!(names, [json!("Living room TV"), json!("Living room TV")]);
    // The TV drops (asleep, a network blip) and comes back: listed again.
    drop(tv);
    assert!(!listed_as(&w, &w.other, "tv-1").await.contains(&tv_device), "gone with its stream");
    let tv = stream(&w, &tv_token, TV).await;
    assert!(listed_as(&w, &w.other, "tv-1").await.contains(&tv_device));

    // After the TV drops: the look-alike opens the id while the TV is away,
    // and the TV, back, is listed beside it and gets what is cast to it.
    drop((tv, copy));
    let mut copy = stream(&w, &phone_token, TV).await;
    let mut tv = stream(&w, &tv_token, TV).await;
    let both = listed_as(&w, &w.other, "tv-1").await;
    assert!(both.len() == 2 && both.contains(&tv_device), "{both:?}");
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "device_id": tv_device});
    let sent = cast(&w, &w.other, "tv-1", body).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    assert!(heard_cast(&mut tv).await["switch_ticket"].is_string());
    let received = read_until(&mut copy, r#""type":"cast""#, Duration::from_millis(500)).await;
    assert!(events_of(&received, "cast").is_empty(), "the look-alike hears nothing: {received}");
}

#[tokio::test]
async fn an_app_receiver_switches_with_the_ticket_through_the_switch_grant() {
    let w = world().await;
    let app = &w.app;
    let other_id = id_of(&w, &w.other).await;
    let (access, refresh) = app.app_token(w.viewer_id, "library play profiles").await;
    let mut tv = stream(&w, &access, "receiver=tv-1&casts=item,switch").await;
    cast(&w, &w.other, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    let profile = other_id.to_string();
    let grant = |refresh: String, ticket: String| {
        let profile = profile.clone();
        async move {
            let pairs = [
                ("grant_type", SWITCH),
                ("client_id", common::ANDROID_APP),
                ("refresh_token", refresh.as_str()),
                ("profile", profile.as_str()),
                ("ticket", ticket.as_str()),
            ];
            app.form_post("/api/oauth/token", &form(&pairs), &[]).await
        }
    };
    let switched = grant(refresh, ticket.clone()).await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    let new_access = switched.body["access_token"].as_str().unwrap().to_owned();
    assert_eq!(id_of(&w, &new_access).await, other_id, "the app acts as the caster's profile");
    // Spent: refused, as `ticket_spent`, and nothing else of the grant is.
    let new_refresh = switched.body["refresh_token"].as_str().unwrap().to_owned();
    let again = grant(new_refresh, ticket).await;
    assert_eq!(
        (again.status, again.body["error"].clone(), again.body["reason"].clone()),
        (StatusCode::BAD_REQUEST, json!("invalid_grant"), json!("ticket_spent"))
    );
}

#[tokio::test]
async fn a_profile_with_a_pin_gives_it_to_cast_to_another_profiles_receiver() {
    let w = world().await;
    let app = &w.app;
    let other_id = id_of(&w, &w.other).await;
    let pinned = app.patch(&format!("/api/users/{other_id}"), &w.admin, json!({"pin": "4321"})).await;
    assert_eq!(pinned.status, StatusCode::OK, "{}", pinned.text());
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    let to_viewer = |pin: Option<&str>| {
        let mut body = json!({"item_id": w.film, "profile_id": w.viewer_id});
        if let Some(pin) = pin {
            body["pin"] = json!(pin);
        }
        cast(&w, &w.other, "tv-1", body)
    };
    let without = to_viewer(None).await;
    assert_eq!((without.status, &without.body["code"]), (StatusCode::FORBIDDEN, &json!("pin_needed")));
    let wrong = to_viewer(Some("0000")).await;
    assert_eq!((wrong.status, &wrong.body["code"]), (StatusCode::FORBIDDEN, &json!("wrong_pin")));
    assert_eq!(to_viewer(Some("4321")).await.status, StatusCode::ACCEPTED);
    // Its own receivers take no PIN.
    let _own = stream(&w, &w.other, "receiver=tv-2&casts=item,switch").await;
    assert_eq!(cast(&w, &w.other, "tv-2", json!({"item_id": w.film})).await.status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_cast_to_the_tvs_device_reaches_the_tv_alone_and_its_ticket_works_nowhere_else() {
    let w = world().await;
    let app = &w.app;
    let other_id = id_of(&w, &w.other).await;
    let mut tv = stream(&w, &w.viewer, TV).await;
    let [tv_device] = listed_as(&w, &w.other, "tv-1").await.try_into().unwrap();
    // A phone of the viewer's (its own sign-in) opens a stream with the TV's
    // id and name, as listed to remotes: a receiver of its own, beside it.
    let phone = app.login("viewer", "test-pass-1").await;
    let mut copy = stream(&w, &phone, TV).await;
    assert_eq!(listed_as(&w, &w.other, "tv-1").await.len(), 2);
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "device_id": tv_device});
    let sent = cast(&w, &w.other, "tv-1", body).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    let received = read_until(&mut copy, r#""type":"cast""#, Duration::from_millis(500)).await;
    assert!(events_of(&received, "cast").is_empty(), "the phone hears nothing: {received}");
    // Nor does the ticket work there: it is the TV's.
    let refused = app.post("/api/auth/switch", &phone, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!(refused.body["code"], json!("ticket_spent"));
    assert_eq!(id_of(&w, &phone).await, w.viewer_id);
}

/// An app's access token for `user_id`, allowed `scope`: Pley's own Android
/// app's when `first_party`, else another app's.
async fn app_access(w: &World, user_id: i64, scope: &str, first_party: bool) -> String {
    let client_id = if first_party { common::ANDROID_APP } else { "https://example.com/remote-app.json" };
    let issued = w
        .app
        .state
        .auth
        .issue(pley::auth::grants::NewGrant {
            user_id,
            approved_by: user_id,
            client_id: client_id.into(),
            client_name: Some("Remote".into()),
            scopes: pley::auth::scopes::Scopes::parse(scope).unwrap(),
            refresh: false,
            first_party,
            session_hash: None,
            user_agent: Some("remote-app/1.0".into()),
            ip: Some("10.0.0.9".into()),
        })
        .await
        .unwrap();
    issued.access_token
}

#[tokio::test]
async fn only_pleys_own_apps_allowed_to_switch_profiles_reach_the_households_devices() {
    let w = world().await;
    let other_id = id_of(&w, &w.other).await;
    let _tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    let to_viewer = json!({"item_id": w.film, "profile_id": w.viewer_id});
    for (scope, first_party) in [("library play", true), ("library play profiles", false)] {
        let token = app_access(&w, other_id, scope, first_party).await;
        assert_eq!(household(&w, &token).await, json!([]), "{scope}, first party: {first_party}");
        let refused = cast(&w, &token, "tv-1", to_viewer.clone()).await;
        assert_eq!((refused.status, &refused.body["code"]), (StatusCode::FORBIDDEN, &json!("not_allowed")));
    }
    let token = app_access(&w, other_id, "library play profiles", true).await;
    assert_eq!(household(&w, &token).await.as_array().unwrap().len(), 1);
    assert_eq!(cast(&w, &token, "tv-1", to_viewer).await.status, StatusCode::ACCEPTED);
}

#[tokio::test]
async fn a_home_member_lists_none_of_the_devices_outside_the_household_nor_a_disabled_profiles() {
    let w = world().await;
    let app = &w.app;
    let (friend, _) = app.user(&w.admin, "friend", json!({"home": false})).await;
    let (gone, gone_id) = app.user(&w.admin, "gone", json!({})).await;
    let _friends = stream(&w, &friend, "receiver=tv-9&casts=item,switch").await;
    let _gones = stream(&w, &gone, "receiver=tv-8&casts=item,switch").await;
    let disabled = app.patch(&format!("/api/users/{gone_id}"), &w.admin, json!({"disabled": true})).await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.text());
    for token in [&w.viewer, &w.other, &w.admin] {
        assert_eq!(household(&w, token).await, json!([]), "neither the friend's nor a disabled profile's");
    }
    // The friend's own is theirs alone, without a profile.
    let theirs = household(&w, &friend).await;
    assert_eq!((theirs.as_array().unwrap().len(), theirs[0].get("profile")), (1, None));
    let refused = cast(&w, &w.other, "tv-8", json!({"item_id": w.film, "profile_id": gone_id})).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
}

#[tokio::test]
async fn a_cast_from_another_profile_reaches_its_receiver_alone() {
    let w = world().await;
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    let phone = w.app.login("viewer", "test-pass-1").await;
    let mut other_device = stream(&w, &phone, "receiver=phone-1&casts=item,switch").await;
    let mut plain = stream(&w, &w.viewer, "").await;
    let sent = cast(&w, &w.other, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    assert!(heard_cast(&mut tv).await["switch_ticket"].is_string());
    // The profile's other streams hear neither the title nor the ticket.
    for stream in [&mut other_device, &mut plain] {
        let received = read_until(stream, r#""type":"cast""#, Duration::from_millis(500)).await;
        assert!(events_of(&received, "cast").is_empty(), "{received}");
    }
    // A cast of the profile's own still reaches its streams as before.
    cast(&w, &w.viewer, "phone-1", json!({"item_id": w.film})).await;
    let received = read_until(&mut plain, r#""type":"cast""#, Duration::from_secs(2)).await;
    assert_eq!(events_of(&received, "cast").len(), 1, "{received}");
}

#[tokio::test]
async fn a_ticket_stops_working_once_either_profile_leaves_the_household() {
    let w = world().await;
    let app = &w.app;
    let other_id = id_of(&w, &w.other).await;
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    cast(&w, &w.other, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    let left = app.patch(&format!("/api/users/{other_id}"), &w.admin, json!({"home": false})).await;
    assert_eq!(left.status, StatusCode::OK, "{}", left.text());
    let refused = app.post("/api/auth/switch", &w.viewer, json!({"user_id": other_id, "ticket": ticket})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN, "{}", refused.text());
    assert_eq!(id_of(&w, &w.viewer).await, w.viewer_id, "still the viewer's");
}

#[tokio::test]
async fn only_receivers_that_switch_are_offered_across_profiles_and_only_when_asked() {
    let w = world().await;
    let _switches = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    // Another device of the viewer's (its own sign-in) with an older app.
    let elsewhere = w.app.login("viewer", "test-pass-1").await;
    let _old_app = stream(&w, &elsewhere, "receiver=tv-2&casts=item").await;
    // An older remote, which doesn't ask, sees its own alone.
    assert_eq!(devices(&w, &w.other).await, json!([]));
    let listed = household(&w, &w.other).await;
    let ids: Vec<_> = listed.as_array().unwrap().iter().map(|d| d["receiver_id"].clone()).collect();
    assert_eq!(ids, vec![json!("tv-1")], "an app that wouldn't switch isn't offered: {listed}");
    // Nor cast to: it would play the cast as the viewer.
    let refused = cast(&w, &w.other, "tv-2", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{}", refused.text());
    // The viewer's own list has both, as ever.
    assert_eq!(devices(&w, &w.viewer).await.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn a_freer_profile_casts_to_another_profiles_device_only_with_its_pin() {
    let w = world().await;
    let app = &w.app;
    let admin_id = id_of(&w, &w.admin).await;
    // The viewer's TV, an app, and their browser.
    let (access, refresh) = app.app_token(w.viewer_id, "library play profiles").await;
    let mut tv = stream(&w, &access, "receiver=tv-1&casts=item,switch").await;
    let _browser = stream(&w, &w.viewer, "receiver=desk-1&casts=item,switch").await;
    // An administrator without a PIN would make the viewer's device theirs
    // with no password: refused.
    let refused = cast(&w, &w.admin, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    assert_eq!((refused.status, &refused.body["code"]), (StatusCode::FORBIDDEN, &json!("not_allowed")));
    // With a PIN on their profile, it takes the PIN, as a switch to them does.
    let pinned = app.put("/api/me/pin", &w.admin, json!({"pin": "2468", "password": "secret-one"})).await;
    assert_eq!(pinned.status, StatusCode::NO_CONTENT, "{}", pinned.text());
    let without = cast(&w, &w.admin, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id})).await;
    assert_eq!(without.body["code"], json!("pin_needed"));
    // Never to a browser's or the desktop app's sign-in, PIN or not: it would
    // stay signed in as the administrator, with their rights.
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "pin": "2468"});
    let to_browser = cast(&w, &w.admin, "desk-1", body.clone()).await;
    assert_eq!((to_browser.status, &to_browser.body["code"]), (StatusCode::FORBIDDEN, &json!("not_allowed")));
    let sent = cast(&w, &w.admin, "tv-1", body).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    let ticket = heard_cast(&mut tv).await["switch_ticket"].as_str().unwrap().to_owned();
    // Their PIN gone before the ticket is spent: the switch is refused at
    // the device, by the same rule.
    let removed = app.put("/api/me/pin", &w.admin, json!({"pin": null, "password": "secret-one"})).await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT, "{}", removed.text());
    let admin = admin_id.to_string();
    let pairs = [
        ("grant_type", SWITCH),
        ("client_id", common::ANDROID_APP),
        ("refresh_token", refresh.as_str()),
        ("profile", admin.as_str()),
        ("ticket", ticket.as_str()),
    ];
    let refused = app.form_post("/api/oauth/token", &form(&pairs), &[]).await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.text());
    assert_eq!(id_of(&w, &access).await, w.viewer_id);
}

#[tokio::test]
async fn a_cast_switches_an_app_to_an_administrator_without_their_rights_over_others() {
    let w = world().await;
    let app = &w.app;
    let admin_id = id_of(&w, &w.admin).await;
    let pinned = app.put("/api/me/pin", &w.admin, json!({"pin": "2468", "password": "secret-one"})).await;
    assert_eq!(pinned.status, StatusCode::NO_CONTENT, "{}", pinned.text());
    // The app's switch-profile grant: its new access and refresh tokens.
    let switch = async |refresh: &str, profile: i64, with: Option<(&str, &str)>| {
        let profile = profile.to_string();
        let mut pairs = vec![
            ("grant_type", SWITCH),
            ("client_id", common::ANDROID_APP),
            ("refresh_token", refresh),
            ("profile", profile.as_str()),
        ];
        pairs.extend(with);
        let reply = app.form_post("/api/oauth/token", &form(&pairs), &[]).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let token = |name: &str| reply.body[name].as_str().unwrap().to_owned();
        (token("access_token"), token("refresh_token"))
    };
    // Whether the app is told it manages the server, and does.
    let manages = async |access: &str| {
        let told = app.get("/api/auth/me", access).await.body["account_admin"].clone();
        let users = app.get("/api/users", access).await.status;
        assert_eq!(told == json!(true), users == StatusCode::OK, "{told} {users}");
        users == StatusCode::OK
    };

    // The viewer's phone, which the administrator signed in themselves,
    // allowing it to manage the server, and left on the viewer's profile.
    let (own, refresh) = app.app_token(admin_id, "library play profiles approvals server").await;
    assert!(manages(&own).await, "on their profile, as they signed in");
    let (viewers, refresh) = switch(&refresh, w.viewer_id, None).await;
    assert_eq!(id_of(&w, &viewers).await, w.viewer_id);
    assert!(!manages(&viewers).await);

    // The administrator casts to it, their PIN given on their own device:
    // the phone plays as them, and whoever holds it manages nothing.
    let mut phone = stream(&w, &viewers, "receiver=phone-1&casts=item,switch").await;
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "pin": "2468"});
    let sent = cast(&w, &w.admin, "phone-1", body).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    let ticket = heard_cast(&mut phone).await["switch_ticket"].as_str().unwrap().to_owned();
    let (cast_to, refresh) = switch(&refresh, admin_id, Some(("ticket", &ticket))).await;
    assert_eq!(id_of(&w, &cast_to).await, admin_id, "the app acts as the caster's profile");
    assert_eq!(app.get("/api/libraries", &cast_to).await.status, StatusCode::OK, "and plays as it");
    assert!(!manages(&cast_to).await, "a cast gives none of the role's rights over others");
    // Nor after a refresh.
    let pairs = [("grant_type", "refresh_token"), ("client_id", common::ANDROID_APP), ("refresh_token", &refresh)];
    let refreshed = app.form_post("/api/oauth/token", &form(&pairs), &[]).await;
    assert_eq!(refreshed.status, StatusCode::OK, "{}", refreshed.text());
    assert!(!manages(refreshed.body["access_token"].as_str().unwrap()).await);
    let refresh = refreshed.body["refresh_token"].as_str().unwrap().to_owned();

    // The administrator picks their profile on the phone, with their PIN.
    let (picked, _) = switch(&refresh, admin_id, Some(("pin", "2468"))).await;
    assert!(manages(&picked).await, "picked on the device: theirs again");
}

#[tokio::test]
async fn a_cast_goes_to_the_device_listed_or_not_at_all() {
    let w = world().await;
    let mut tv = stream(&w, &w.viewer, "receiver=tv-1&casts=item,switch").await;
    let listed = household(&w, &w.other).await[0]["device_id"].clone();
    // Without the device it lists: refused.
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "device_id": null});
    let without = w.app.post("/api/remote/devices/tv-1/cast", &w.other, body).await;
    assert_eq!(without.status, StatusCode::BAD_REQUEST, "{}", without.text());
    // A device that isn't there under the id: as unknown, and nothing
    // reaches the TV.
    let body = json!({"item_id": w.film, "profile_id": w.viewer_id, "device_id": "web-0000000000000000"});
    let elsewhere = cast(&w, &w.other, "tv-1", body).await;
    assert_eq!(elsewhere.status, StatusCode::NOT_FOUND, "{}", elsewhere.text());
    let received = read_until(&mut tv, r#""type":"cast""#, Duration::from_millis(300)).await;
    assert!(events_of(&received, "cast").is_empty(), "{received}");
    // The one listed: on its way.
    let sent =
        cast(&w, &w.other, "tv-1", json!({"item_id": w.film, "profile_id": w.viewer_id, "device_id": listed})).await;
    assert_eq!(sent.status, StatusCode::ACCEPTED, "{}", sent.text());
    assert!(heard_cast(&mut tv).await["switch_ticket"].is_string());
}

#[tokio::test]
async fn another_publishers_app_never_offers_to_switch() {
    let w = world().await;
    let issued = w
        .app
        .state
        .auth
        .issue(pley::auth::grants::NewGrant {
            user_id: w.viewer_id,
            approved_by: w.viewer_id,
            client_id: "https://apps.example.com/player.json".into(),
            client_name: Some("Example Player".into()),
            scopes: pley::auth::scopes::Scopes::parse("library play profiles").unwrap(),
            refresh: true,
            first_party: false,
            session_hash: None,
            user_agent: None,
            ip: None,
        })
        .await
        .unwrap();
    let _tv = stream(&w, &issued.access_token, "receiver=tv-1&casts=item,switch").await;
    assert_eq!(household(&w, &w.other).await, json!([]), "it isn't offered across profiles");
}

#[tokio::test]
async fn a_report_of_another_profiles_session_is_kept_for_neither() {
    let w = world().await;
    let session = play(&w, &w.viewer).await;
    let place = |token: &str| {
        let (app, film, token) = (&w.app, w.film, token.to_owned());
        async move {
            app.get(&format!("/api/items/{film}"), &token).await.body["user_state"]["position_ms"].as_i64().unwrap_or(0)
        }
    };
    // The viewer's device switched to the other profile for a cast as its
    // last report left: it went with the other's token, and isn't theirs.
    let report = json!({"position_ms": 40_000, "duration_ms": LENGTH_MS, "state": "stopped", "session_id": session});
    let late = w.app.post(&format!("/api/items/{}/progress", w.film), &w.other, report.clone()).await;
    assert_eq!(late.status, StatusCode::NO_CONTENT, "{}", late.text());
    assert_eq!(place(&w.other).await, 0, "nothing kept for the profile that didn't watch");
    // The viewer's own report of it is kept, as ever.
    let own = w.app.post(&format!("/api/items/{}/progress", w.film), &w.viewer, report).await;
    assert_eq!(own.status, StatusCode::NO_CONTENT, "{}", own.text());
    assert_eq!(place(&w.viewer).await, 40_000);
}

//! The language Pley is in: each account's own, the device's, and the
//! server language (Settings → General) (docs/API.md, "Language").

use crate::common;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use common::{TestApp, titles};

async fn home(app: &TestApp, token: &str, accept_language: Option<&str>) -> Vec<String> {
    let extra: Vec<(&str, &str)> = accept_language.map(|v| ("accept-language", v)).into_iter().collect();
    let reply = app.call(Method::GET, "/api/hubs/home", Some(token), None, &extra).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    titles(&reply.body["hubs"])
}

#[tokio::test]
async fn home_is_in_the_accounts_then_the_devices_then_the_servers_language() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Alien (1979).mkv", 1024);
    app.library(&admin, "Movies", "movies", "movies").await;
    let (bob, bob_id) = app.user(&admin, "bob", json!({})).await;

    // Nothing chosen: the device's language where Pley has it, else the
    // server language, English until an administrator picks one.
    assert_eq!(home(&app, &bob, Some("es-MX,es;q=0.9,en;q=0.5")).await, ["Añadido recientemente en Movies"]);
    assert_eq!(home(&app, &bob, Some("pl-PL,pl;q=0.9,en;q=0.5")).await, ["Ostatnio dodane: Movies"]);
    assert_eq!(home(&app, &bob, Some("de-AT,de;q=0.9,en;q=0.5")).await, ["Zuletzt hinzugefügt in Movies"]);
    assert_eq!(home(&app, &bob, Some("tr-TR,tr;q=0.9,en;q=0.5")).await, ["Son eklenenler: Movies"]);
    assert_eq!(home(&app, &bob, Some("ja-JP,ja;q=0.9,en;q=0.5")).await, ["最近追加：Movies"]);
    assert_eq!(home(&app, &bob, Some("ko-KR,ko;q=0.9,en;q=0.5")).await, ["최근 추가된 Movies"]);
    assert_eq!(home(&app, &bob, Some("it-IT,it;q=0.9")).await, ["Recently Added in Movies"]);
    assert_eq!(home(&app, &bob, None).await, ["Recently Added in Movies"]);
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!(status.body["language"], json!("en"), "English until chosen");

    let saved = app.put("/api/settings", &admin, json!({"language": "fr"})).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    assert_eq!(home(&app, &bob, Some("it-IT")).await, ["Ajouts récents dans Movies"]);
    assert_eq!(home(&app, &bob, None).await, ["Ajouts récents dans Movies"]);
    assert_eq!(home(&app, &bob, Some("es")).await, ["Añadido recientemente en Movies"], "the device's first");
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!(status.body["language"], json!("fr"), "shown before signing in");

    // The account's own before both.
    let me = app.patch("/api/me", &bob, json!({"language": "es"})).await;
    assert_eq!(me.status, StatusCode::OK, "{}", me.text());
    assert_eq!(me.body["language"], json!("es"));
    assert_eq!(home(&app, &bob, Some("en")).await, ["Añadido recientemente en Movies"]);
    assert_eq!(app.get("/api/auth/me", &bob).await.body["language"], json!("es"));

    // Only Pley's languages; null goes back to automatic.
    for wrong in [json!("it"), json!("fr-FR"), json!(7)] {
        let reply = app.patch("/api/me", &bob, json!({"language": wrong})).await;
        assert!(reply.status.is_client_error(), "{wrong}: {}", reply.status);
    }
    assert_eq!(app.patch("/api/me", &bob, json!({"language": Value::Null})).await.body["language"], Value::Null);
    assert_eq!(home(&app, &bob, Some("it")).await, ["Ajouts récents dans Movies"]);

    // An app sets it as the web does, with the play scope.
    let (bob_app, _) = app.app_token(bob_id, "library play").await;
    let chosen = app.put("/api/me/language", &bob_app, json!({"language": "es"})).await;
    assert_eq!(chosen.status, StatusCode::OK, "{}", chosen.text());
    assert_eq!(chosen.body["language"], json!("es"));
    assert_eq!(app.put("/api/me/language", &bob_app, json!({"language": "it"})).await.status, StatusCode::BAD_REQUEST);
    let traditional = app.put("/api/me/language", &bob_app, json!({"language": "zh-TW"})).await;
    assert_eq!(traditional.status, StatusCode::OK, "{}", traditional.text());
    assert_eq!(traditional.body["language"], json!("zh-TW"));
    let polish = app.put("/api/me/language", &bob_app, json!({"language": "pl"})).await;
    assert_eq!(polish.status, StatusCode::OK, "{}", polish.text());
    assert_eq!(polish.body["language"], json!("pl"));
    assert_eq!(home(&app, &bob, Some("en")).await, ["Ostatnio dodane: Movies"]);
    let turkish = app.put("/api/me/language", &bob_app, json!({"language": "tr"})).await;
    assert_eq!(turkish.status, StatusCode::OK, "{}", turkish.text());
    assert_eq!(turkish.body["language"], json!("tr"));
    assert_eq!(home(&app, &bob, Some("en")).await, ["Son eklenenler: Movies"]);
    let japanese = app.put("/api/me/language", &bob_app, json!({"language": "ja"})).await;
    assert_eq!(japanese.status, StatusCode::OK, "{}", japanese.text());
    assert_eq!(japanese.body["language"], json!("ja"));
    assert_eq!(home(&app, &bob, Some("en")).await, ["最近追加：Movies"]);
    let korean = app.put("/api/me/language", &bob_app, json!({"language": "ko"})).await;
    assert_eq!(korean.status, StatusCode::OK, "{}", korean.text());
    assert_eq!(korean.body["language"], json!("ko"));
    assert_eq!(home(&app, &bob, Some("en")).await, ["최근 추가된 Movies"]);
    // An account's language is one of the server's codes, not a tag that names it.
    for tag in ["zh-Hant", "pl-PL", "ja-JP", "ko-KR"] {
        assert_eq!(
            app.put("/api/me/language", &bob_app, json!({"language": tag})).await.status,
            StatusCode::BAD_REQUEST,
            "{tag}"
        );
    }
    assert_eq!(app.put("/api/me/language", &bob_app, json!({})).await.body["language"], Value::Null);
    let (library_only, _) = app.app_token(bob_id, "library").await;
    assert_eq!(
        app.put("/api/me/language", &library_only, json!({"language": "es"})).await.status,
        StatusCode::FORBIDDEN
    );

    // Polish as the server language, for a device in a language Pley hasn't.
    let polish = app.put("/api/settings", &admin, json!({"language": "pl"})).await;
    assert_eq!(polish.status, StatusCode::OK, "{}", polish.text());
    assert_eq!(home(&app, &bob, Some("it")).await, ["Ostatnio dodane: Movies"]);
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!(status.body["language"], json!("pl"));

    // Not chosen again: English.
    app.put("/api/settings", &admin, json!({"language": ""})).await;
    assert_eq!(home(&app, &bob, Some("it")).await, ["Recently Added in Movies"]);
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!(status.body["language"], json!("en"));
}

#[tokio::test]
async fn devices_learn_the_servers_date_and_time_formats_before_signing_in() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;

    // Not chosen: each device writes dates and times its own way.
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!((&status.body["date_format"], &status.body["time_format"]), (&json!("auto"), &json!("auto")));

    let saved = app.put("/api/settings", &admin, json!({"date_format": "dmy-dots", "time_format": "24"})).await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!((&status.body["date_format"], &status.body["time_format"]), (&json!("dmy-dots"), &json!("24")));

    // Only an administrator chooses them, and only from the apps' formats.
    let refused = app.put("/api/settings", &bob, json!({"date_format": "ymd"})).await;
    assert_eq!(refused.status, StatusCode::FORBIDDEN);
    for wrong in [json!({"date_format": "dd.mm.yyyy"}), json!({"time_format": "24h"})] {
        assert_eq!(app.put("/api/settings", &admin, wrong).await.status, StatusCode::BAD_REQUEST);
    }

    // Automatic again, by the apps' word for it.
    app.put("/api/settings", &admin, json!({"date_format": "auto", "time_format": ""})).await;
    let status = app.get_from("127.0.0.1:50000", "/api/server", &[]).await;
    assert_eq!((&status.body["date_format"], &status.body["time_format"]), (&json!("auto"), &json!("auto")));
}

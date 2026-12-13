//! A library's cover: one an administrator uploads wins over the one Pley
//! draws from its first titles, until it's reset.

mod common;

use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};

use common::TestApp;

/// A PNG of one color, `width` × `height`.
fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(width, height, image::Rgb(rgb)))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

/// A movie library of two films, each with a poster of its own color.
async fn films(app: &TestApp, admin: &str) -> (i64, [Vec<u8>; 2]) {
    let posters = [png(200, 300, [200, 40, 40]), png(200, 300, [40, 160, 40])];
    for (name, poster) in [("Alien (1979)", &posters[0]), ("Heat (1995)", &posters[1])] {
        app.media_file(&format!("films/{name}/{name}.mkv"), 1024);
        std::fs::write(app.media.path().join(format!("films/{name}/poster.png")), poster).unwrap();
    }
    let library = app.library(admin, "Films", "movies", "films").await;
    (library, posters)
}

async fn upload(app: &TestApp, id: i64, token: &str, body: Vec<u8>) -> common::Reply {
    app.send_body(Method::POST, &format!("/api/libraries/{id}/cover/upload"), token, "image/png", body).await
}

/// The library as `/api/libraries/{id}` answers it.
async fn library(app: &TestApp, id: i64, token: &str) -> Value {
    app.get(&format!("/api/libraries/{id}"), token).await.body
}

#[tokio::test]
async fn an_uploaded_cover_wins_until_it_is_reset() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (id, _) = films(&app, &admin).await;

    // Without an upload everyone sees the cover drawn from its films' posters.
    let drawn = library(&app, id, &admin).await;
    assert_eq!(drawn["cover"], json!("drawn"));
    let drawn_url = drawn["cover_url"].as_str().unwrap().to_owned();
    let cover = app.get(&drawn_url, &admin).await;
    assert_eq!(cover.status, StatusCode::OK, "{:?}", cover.body);
    assert_eq!(cover.headers[header::CONTENT_TYPE], "image/jpeg");
    let shown = image::load_from_memory(&cover.bytes).unwrap().to_rgb8();
    assert_eq!(shown.dimensions(), (1920, 1080), "16:9, as Jellyfin's apps draw a library");

    // Listed with the libraries, the same way.
    let listed = app.get("/api/libraries", &admin).await.body;
    let found = listed.as_array().unwrap().iter().find(|l| l["id"] == json!(id)).unwrap();
    assert_eq!((found["cover"].clone(), found["cover_url"].clone()), (json!("drawn"), json!(drawn_url)));

    let uploaded = upload(&app, id, &admin, png(200, 300, [20, 40, 200])).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{:?}", uploaded.body);
    assert_eq!(uploaded.body["cover"], json!("custom"));
    assert_ne!(uploaded.body["cover_url"], json!(drawn_url), "a new version, past caches");
    let picture = app.get(uploaded.body["cover_url"].as_str().unwrap(), &admin).await;
    assert_eq!(picture.status, StatusCode::OK);
    let shown = image::load_from_memory(&picture.bytes).unwrap().to_rgb8();
    let [r, g, b] = shown.get_pixel(100, 150).0;
    assert!(b > 180 && r < 70 && g < 80, "the uploaded picture: {r} {g} {b}");

    // Everyone sees the same one, whatever they may watch.
    let (bob, _) = app.user(&admin, "bob", json!({"all_libraries": true})).await;
    assert_eq!(library(&app, id, &bob).await["cover_url"], uploaded.body["cover_url"]);

    let reset = app.delete(&format!("/api/libraries/{id}/cover"), &admin).await;
    assert_eq!(reset.status, StatusCode::OK, "{:?}", reset.body);
    assert_eq!(reset.body["cover"], json!("drawn"));
    let after = app.get(reset.body["cover_url"].as_str().unwrap(), &admin).await;
    assert_eq!(after.status, StatusCode::OK);
    assert_eq!(after.bytes, cover.bytes, "drawn as before");
}

#[tokio::test]
async fn a_library_with_nothing_to_draw_from_has_no_cover_until_one_is_uploaded() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    std::fs::create_dir_all(app.media.path().join("empty")).unwrap();
    let id = app.library(&admin, "Empty", "movies", "empty").await;

    let empty = library(&app, id, &admin).await;
    assert_eq!(empty["cover"], json!("none"));
    assert!(empty.get("cover_url").is_none(), "{empty}");
    assert_eq!(app.get(&format!("/api/libraries/{id}/cover"), &admin).await.status, StatusCode::NOT_FOUND);

    // An uploaded one is enough, without any title.
    let uploaded = upload(&app, id, &admin, png(200, 300, [200, 40, 40])).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{:?}", uploaded.body);
    assert_eq!(uploaded.body["cover"], json!("custom"));
    assert_eq!(app.get(uploaded.body["cover_url"].as_str().unwrap(), &admin).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_cover_is_everyones_to_see_and_administrators_alone_to_change() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (id, _) = films(&app, &admin).await;
    let (bob, _) = app.user(&admin, "bob", json!({"all_libraries": true})).await;
    let (kid, _) = app.user(&admin, "kid", json!({"all_libraries": false, "library_ids": []})).await;

    let covered = library(&app, id, &bob).await;
    assert_eq!(app.get(covered["cover_url"].as_str().unwrap(), &bob).await.status, StatusCode::OK);
    assert_eq!(upload(&app, id, &bob, png(200, 300, [200, 40, 40])).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.delete(&format!("/api/libraries/{id}/cover"), &bob).await.status, StatusCode::FORBIDDEN);

    // A library they may not open answers 404, cover and all.
    assert_eq!(app.get(&format!("/api/libraries/{id}/cover"), &kid).await.status, StatusCode::NOT_FOUND);
    assert_eq!(upload(&app, id, &kid, png(200, 300, [200, 40, 40])).await.status, StatusCode::FORBIDDEN);

    assert_eq!(app.get("/api/libraries/999/cover", &admin).await.status, StatusCode::NOT_FOUND);
    assert_eq!(upload(&app, 999, &admin, png(10, 10, [0, 0, 0])).await.status, StatusCode::NOT_FOUND);
    let path = format!("/api/libraries/{id}/cover/upload");
    let not_a_picture = app.send_body(Method::POST, &path, &admin, "image/png", b"not a picture".to_vec()).await;
    assert_eq!(not_a_picture.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_cover_changes_when_the_titles_it_is_drawn_from_change() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (id, _) = films(&app, &admin).await;
    let before = library(&app, id, &admin).await["cover_url"].as_str().unwrap().to_owned();

    // Another film among the first titles: another cover, at another address.
    for name in ["Blade Runner (1982)", "Arrival (2016)"] {
        app.media_file(&format!("films/{name}/{name}.mkv"), 1024);
    }
    app.post(&format!("/api/libraries/{id}/scan"), &admin, json!({})).await;
    app.wait_for_scans().await;
    let after = library(&app, id, &admin).await["cover_url"].as_str().unwrap().to_owned();
    assert_ne!(after, before);
    assert_eq!(app.get(&before, &admin).await.status, StatusCode::OK, "the old cover is still a picture");
}

#[tokio::test]
async fn jellyfins_apps_get_the_cover_as_the_librarys_primary_picture() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let (id, _) = films(&app, &admin).await;

    // Listed as views, each library carries its cover's tag and a wide shape.
    let views = app.jf_json("/UserViews", &admin).await;
    let view = views["Items"].as_array().unwrap().iter().find(|v| v["Id"] == json!(app.jf_library(id))).unwrap();
    let tag = view["ImageTags"]["Primary"].as_str().unwrap();
    assert_eq!(view["PrimaryImageAspectRatio"], json!(16.0 / 9.0));
    // The cover itself, as its Primary picture, is wide.
    let picture =
        app.jf(Method::GET, &format!("/Items/{}/Images/Primary?tag={tag}", app.jf_library(id)), &admin, None).await;
    assert_eq!(picture.status, StatusCode::OK, "{}", picture.text());
    let shown = image::load_from_memory(&picture.bytes).unwrap().to_rgb8();
    assert_eq!(shown.dimensions(), (1920, 1080));

    // An uploaded one is what the apps get, at once.
    let uploaded = upload(&app, id, &admin, png(1600, 900, [20, 40, 200])).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{:?}", uploaded.body);
    let views = app.jf_json("/UserViews", &admin).await;
    let view = views["Items"].as_array().unwrap().iter().find(|v| v["Id"] == json!(app.jf_library(id))).unwrap();
    assert_ne!(view["ImageTags"]["Primary"].as_str().unwrap(), tag, "a new picture, past caches");
}

#[tokio::test]
async fn a_library_with_no_cover_has_no_primary_picture_in_jellyfin() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    std::fs::create_dir_all(app.media.path().join("empty")).unwrap();
    let id = app.library(&admin, "Empty", "movies", "empty").await;

    let views = app.jf_json("/UserViews", &admin).await;
    let view = views["Items"].as_array().unwrap().iter().find(|v| v["Id"] == json!(app.jf_library(id))).unwrap();
    assert!(view.get("ImageTags").is_none() || view["ImageTags"].get("Primary").is_none(), "{view}");
    let picture = app.jf(Method::GET, &format!("/Items/{}/Images/Primary", app.jf_library(id)), &admin, None).await;
    assert_eq!(picture.status, StatusCode::NOT_FOUND);
}

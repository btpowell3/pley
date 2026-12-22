//! A library's cover: one an administrator uploads wins over the one Pley
//! draws from its titles, until it's reset. Jellyfin's apps get it as the
//! library's picture, with or without a token.

use crate::common;

use axum::http::{Method, StatusCode, header};
use serde_json::{Value, json};

use common::TestApp;
use pley::events::ServerEvent;

/// A PNG of one color, `width` × `height`.
fn png(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    image::DynamicImage::ImageRgb8(image::RgbImage::from_pixel(width, height, image::Rgb(rgb)))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .unwrap();
    out
}

const RED: [u8; 3] = [200, 40, 40];
const GREEN: [u8; 3] = [40, 160, 40];

/// A movie library of two films, each with a poster of its own color.
async fn films(app: &TestApp, admin: &str) -> i64 {
    for (name, color) in [("Alien (1979)", RED), ("Heat (1995)", GREEN)] {
        app.media_file(&format!("films/{name}/{name}.mkv"), 1024);
        std::fs::write(app.media.path().join(format!("films/{name}/poster.png")), png(200, 300, color)).unwrap();
    }
    app.library(admin, "Films", "movies", "films").await
}

async fn upload(app: &TestApp, id: i64, token: &str, body: Vec<u8>) -> common::Reply {
    app.send_body(Method::POST, &format!("/api/libraries/{id}/artwork/cover/upload"), token, "image/png", body).await
}

/// The library's cover as `/api/libraries/{id}/artwork/cover` answers an
/// administrator.
async fn cover(app: &TestApp, id: i64, token: &str) -> Value {
    let reply = app.get(&format!("/api/libraries/{id}/artwork/cover"), token).await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    reply.body
}

/// The address of the library's cover as `token`'s user sees it, at its
/// version: the one their list of views tags it with.
async fn address(app: &TestApp, id: i64, token: &str) -> String {
    let tag = view(app, id, token).await["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    format!("/api/libraries/{id}/images/cover?v={}", &tag[..tag.len() - 32])
}

/// The picture at `url`, decoded.
async fn picture(app: &TestApp, url: &str, token: &str) -> image::RgbImage {
    let reply = app.get(url, token).await;
    assert_eq!(reply.status, StatusCode::OK, "{url}: {:?}", reply.body);
    assert_eq!(reply.headers[header::CONTENT_TYPE], "image/jpeg");
    image::load_from_memory(&reply.bytes).unwrap().to_rgb8()
}

/// Whether a pixel is about `rgb` (a JPEG's colors are never exact).
fn about(pixel: &image::Rgb<u8>, rgb: [u8; 3]) -> bool {
    pixel.0.iter().zip(rgb).all(|(a, b)| a.abs_diff(b) < 30)
}

/// How many of `colors` show among the pixels along the cover's middle row.
fn shown(cover: &image::RgbImage, colors: &[[u8; 3]]) -> usize {
    let y = cover.height() / 2;
    colors.iter().filter(|color| (0..cover.width()).any(|x| about(cover.get_pixel(x, y), **color))).count()
}

/// The view of library `id` among `/UserViews`.
async fn view(app: &TestApp, id: i64, token: &str) -> Value {
    let views = app.jf_json("/UserViews", token).await;
    views["Items"].as_array().unwrap().iter().find(|v| v["Id"] == json!(app.jf_library(id))).unwrap().clone()
}

/// The files of drawn covers kept in the cache.
fn drawn_files(app: &TestApp) -> usize {
    let dir = app.state.config.cache_dir().join("library-covers");
    std::fs::read_dir(dir).map(|files| files.count()).unwrap_or(0)
}

#[tokio::test]
async fn an_uploaded_cover_wins_until_it_is_reset() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;

    // Without an upload, the cover is drawn from its films' posters: both, whole.
    let drawn = cover(&app, id, &admin).await;
    assert_eq!(drawn["kind"], json!("drawn"));
    let drawn_url = drawn["url"].as_str().unwrap().to_owned();
    let first = picture(&app, &drawn_url, &admin).await;
    assert_eq!(first.dimensions(), (1280, 720), "16:9, as Jellyfin's apps draw a library");
    assert_eq!(shown(&first, &[RED, GREEN]), 2);

    // A tall picture uploaded is cut to a cover's shape, and not blown up.
    let uploaded = upload(&app, id, &admin, png(400, 900, [20, 40, 200])).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{:?}", uploaded.body);
    assert_eq!(uploaded.body["kind"], json!("custom"));
    let uploaded_url = uploaded.body["url"].as_str().unwrap().to_owned();
    assert_ne!(uploaded_url, drawn_url, "a new version, past caches");
    let custom = picture(&app, &uploaded_url, &admin).await;
    assert_eq!(custom.dimensions(), (400, 225));
    assert!(about(custom.get_pixel(200, 110), [20, 40, 200]), "the uploaded picture");
    // A huge one comes down to a cover's size.
    let large = upload(&app, id, &admin, png(4000, 2000, [20, 40, 200])).await;
    assert_eq!(picture(&app, large.body["url"].as_str().unwrap(), &admin).await.dimensions(), (1280, 720));

    // Everyone sees the same one, whatever they may watch.
    let (bob, _) = app.user(&admin, "bob", json!({"all_libraries": true})).await;
    assert_eq!(json!(address(&app, id, &bob).await), large.body["url"]);

    let reset = app.delete(&format!("/api/libraries/{id}/artwork/cover"), &admin).await;
    assert_eq!(reset.status, StatusCode::OK, "{:?}", reset.body);
    assert_eq!(reset.body, drawn, "drawn as before");
}

#[tokio::test]
async fn a_cover_is_not_listed_with_the_libraries() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    // Pley's own apps draw no cover: its state is asked for where it's set.
    let listed = app.get("/api/libraries", &admin).await.body;
    let one = app.get(&format!("/api/libraries/{id}"), &admin).await.body;
    for library in [&listed[0], &one] {
        assert_eq!(library["id"], json!(id));
        assert!(library.get("cover").is_none() && library.get("cover_url").is_none(), "{library}");
    }
}

#[tokio::test]
async fn a_library_with_nothing_to_draw_from_has_no_cover_until_one_is_uploaded() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    std::fs::create_dir_all(app.media.path().join("empty")).unwrap();
    let id = app.library(&admin, "Empty", "movies", "empty").await;

    assert_eq!(cover(&app, id, &admin).await, json!({"kind": "none"}));
    assert_eq!(app.get(&format!("/api/libraries/{id}/images/cover"), &admin).await.status, StatusCode::NOT_FOUND);
    // Nor a picture in Jellyfin's apps.
    let listed = view(&app, id, &admin).await;
    assert!(listed.get("ImageTags").is_none() || listed["ImageTags"].get("Primary").is_none(), "{listed}");
    let primary = format!("/Items/{}/Images/Primary", app.jf_library(id));
    assert_eq!(app.jf(Method::GET, &primary, &admin, None).await.status, StatusCode::NOT_FOUND);

    // An uploaded one is enough, without any title.
    let uploaded = upload(&app, id, &admin, png(320, 180, RED)).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{:?}", uploaded.body);
    assert_eq!(uploaded.body["kind"], json!("custom"));
    picture(&app, uploaded.body["url"].as_str().unwrap(), &admin).await;
}

#[tokio::test]
async fn titles_without_a_poster_draw_nothing_and_nothing_is_kept() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("bare/Solaris (1972)/Solaris (1972).mkv", 1024);
    let bare = app.library(&admin, "Bare", "movies", "bare").await;
    assert_eq!(cover(&app, bare, &admin).await, json!({"kind": "none"}));

    // A poster that can't be read since it was found: listed, but no picture,
    // and no blank one in the cache.
    let id = films(&app, &admin).await;
    let listed = cover(&app, id, &admin).await;
    for name in ["Alien (1979)", "Heat (1995)"] {
        std::fs::write(app.media.path().join(format!("films/{name}/poster.png")), b"not a picture").unwrap();
    }
    assert_eq!(app.get(listed["url"].as_str().unwrap(), &admin).await.status, StatusCode::NOT_FOUND);
    assert_eq!(drawn_files(&app), 0);
}

#[tokio::test]
async fn a_music_librarys_cover_is_drawn_from_its_albums() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    // Artists without a picture, as most are. The cover is on the older
    // album; the newer one has none, and comes after it.
    for album in ["Record (2001)", "Later (2010)"] {
        app.media_file(&format!("music/Band/{album}/01 - Song.mp3"), 512);
    }
    std::fs::write(app.media.path().join("music/Band/Record (2001)/cover.png"), png(300, 300, RED)).unwrap();
    let id = app.library(&admin, "Music", "music", "music").await;

    let drawn = cover(&app, id, &admin).await;
    assert_eq!(drawn["kind"], json!("drawn"));
    let picture = picture(&app, drawn["url"].as_str().unwrap(), &admin).await;
    assert_eq!(shown(&picture, &[RED]), 1);
    // A Jellyfin app's tile for the library has it too.
    let tag = view(&app, id, &admin).await["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    let primary = format!("/Items/{}/Images/Primary?tag={tag}", app.jf_library(id));
    assert_eq!(app.jf(Method::GET, &primary, "", None).await.status, StatusCode::OK);
}

#[tokio::test]
async fn a_cover_drawn_without_one_of_its_posters_is_not_kept_for_good() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let tag = view(&app, id, &admin).await["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    let addresses = [
        cover(&app, id, &admin).await["url"].as_str().unwrap().to_owned(),
        format!("/Items/{}/Images/Primary?tag={tag}", app.jf_library(id)),
    ];
    let get = async |address: &str| {
        let reply = match address.starts_with("/api/") {
            true => app.get(address, &admin).await,
            false => app.jf(Method::GET, address, "", None).await,
        };
        assert_eq!(reply.status, StatusCode::OK, "{address}");
        let kept = reply.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable");
        (image::load_from_memory(&reply.bytes).unwrap().to_rgb8(), kept)
    };

    // One film's poster can't be reached just now, as on a drive that is away.
    let poster = app.media.path().join("films/Heat (1995)/poster.png");
    let away = app.media.path().join("away.png");
    std::fs::rename(&poster, &away).unwrap();
    for address in &addresses {
        let (cover, kept) = get(address).await;
        assert_eq!((shown(&cover, &[RED]), shown(&cover, &[GREEN]), kept), (1, 0, false), "{address}");
    }
    // It is back: so is the whole cover, at the same address.
    std::fs::rename(&away, &poster).unwrap();
    for address in &addresses {
        let (cover, kept) = get(address).await;
        assert_eq!((shown(&cover, &[RED, GREEN]), kept), (2, true), "{address}");
    }
}

#[tokio::test]
async fn a_poster_replaced_by_one_of_the_same_name_draws_the_cover_again() {
    const BLUE: [u8; 3] = [40, 40, 200];
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let url = cover(&app, id, &admin).await["url"].as_str().unwrap().to_owned();
    assert_eq!(shown(&picture(&app, &url, &admin).await, &[RED, GREEN]), 2);
    // Of another size too: a clock may be too coarse to tell the two apart.
    std::fs::write(app.media.path().join("films/Heat (1995)/poster.png"), png(400, 600, BLUE)).unwrap();
    let now = picture(&app, &url, &admin).await;
    assert_eq!((shown(&now, &[RED, BLUE]), shown(&now, &[GREEN])), (2, 0));
}

#[tokio::test]
async fn apps_hear_of_a_cover_that_changes() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let mut events = app.state.events.subscribe();
    let mut told = || {
        let mut told = 0;
        while let Ok(event) = events.try_recv() {
            told += usize::from(matches!(event, ServerEvent::LibraryChanged { library_id } if library_id == id));
        }
        told
    };
    told();
    assert_eq!(upload(&app, id, &admin, png(320, 180, RED)).await.status, StatusCode::OK);
    assert_eq!(told(), 1, "uploaded");
    let reset = app.delete(&format!("/api/libraries/{id}/artwork/cover"), &admin).await;
    assert_eq!(reset.status, StatusCode::OK);
    assert_eq!(told(), 1, "drawn again");
}

#[tokio::test]
async fn an_uploaded_cover_whose_file_is_gone_is_the_drawn_one() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let drawn = cover(&app, id, &admin).await;
    assert_eq!(upload(&app, id, &admin, png(320, 180, RED)).await.body["kind"], json!("custom"));

    let blob: String = sqlx::query_scalar("SELECT custom_cover FROM libraries WHERE id = ?")
        .bind(id)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap();
    std::fs::remove_file(app.state.store.path(&blob).unwrap()).unwrap();
    assert_eq!(cover(&app, id, &admin).await, drawn, "said as it is served");
}

#[tokio::test]
async fn a_cover_is_everyones_to_see_and_administrators_alone_to_change() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let (bob, _) = app.user(&admin, "bob", json!({"all_libraries": true})).await;
    let (kid, _) = app.user(&admin, "kid", json!({"all_libraries": false, "library_ids": []})).await;

    let covered = cover(&app, id, &admin).await;
    let images = format!("/api/libraries/{id}/images/cover");
    let artwork = format!("/api/libraries/{id}/artwork/cover");
    // The picture is anyone's who may open the library; what it is and
    // changing it are an administrator's, as a title's artwork is.
    picture(&app, &images, &bob).await;
    assert_eq!(app.get(&artwork, &bob).await.status, StatusCode::FORBIDDEN);
    assert_eq!(upload(&app, id, &bob, png(200, 300, RED)).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.delete(&artwork, &bob).await.status, StatusCode::FORBIDDEN);

    // A library they may not open answers 404.
    assert_eq!(app.get(&images, &kid).await.status, StatusCode::NOT_FOUND);
    assert_eq!(upload(&app, id, &kid, png(200, 300, RED)).await.status, StatusCode::FORBIDDEN);

    assert_eq!(app.get("/api/libraries/999/images/cover", &admin).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/api/libraries/999/artwork/cover", &admin).await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.delete("/api/libraries/999/artwork/cover", &admin).await.status, StatusCode::NOT_FOUND);
    assert_eq!(upload(&app, 999, &admin, png(10, 10, [0, 0, 0])).await.status, StatusCode::NOT_FOUND);
    // Only its cover: a library has no other picture.
    let poster = format!("/api/libraries/{id}/images/poster");
    assert_eq!(app.get(&poster, &admin).await.status, StatusCode::NOT_FOUND);
    let path = format!("/api/libraries/{id}/artwork/cover/upload");
    let not_a_picture = app.send_body(Method::POST, &path, &admin, "image/png", b"not a picture".to_vec()).await;
    assert_eq!(not_a_picture.status, StatusCode::BAD_REQUEST);
    assert_eq!(cover(&app, id, &admin).await, covered, "left as it was");
}

#[tokio::test]
async fn people_who_see_the_same_titles_share_one_drawn_cover() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    app.set_rating("Alien", Some("R")).await;
    app.set_rating("Heat", Some("PG")).await;
    let (bob, _) = app.user(&admin, "bob", json!({"all_libraries": true})).await;
    let (kid, _) = app.user(&admin, "kid", json!({"all_libraries": true, "max_age": 12})).await;

    // The same address and the same file for the two who see both films.
    let whole = cover(&app, id, &admin).await["url"].as_str().unwrap().to_owned();
    assert_eq!(address(&app, id, &bob).await, whole);
    let url = whole.as_str();
    assert_eq!(app.get(url, &admin).await.bytes, app.get(url, &bob).await.bytes);
    assert_eq!(drawn_files(&app), 1);

    // Another for the one who may not see Alien, without it; and the
    // others' address shows them no more than their own.
    let theirs = address(&app, id, &kid).await;
    assert_ne!(theirs, whole);
    let fewer = picture(&app, &theirs, &kid).await;
    assert_eq!((shown(&fewer, &[GREEN]), shown(&fewer, &[RED])), (1, 0));
    assert_eq!(drawn_files(&app), 2);
    let asked = app.get(url, &kid).await;
    assert_eq!(shown(&image::load_from_memory(&asked.bytes).unwrap().to_rgb8(), &[RED]), 0);
    // An address that isn't its cover's is never kept for long.
    assert!(!asked.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    let own = app.get(&theirs, &kid).await;
    assert!(own.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
}

#[tokio::test]
async fn the_cover_changes_when_the_titles_it_is_drawn_from_change() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let before = cover(&app, id, &admin).await["url"].as_str().unwrap().to_owned();
    let tag = view(&app, id, &admin).await["ImageTags"]["Primary"].as_str().unwrap().to_owned();

    // A film without a poster isn't drawn: the cover stays as it is.
    app.media_file("films/Arrival (2016)/Arrival (2016).mkv", 1024);
    app.post(&format!("/api/libraries/{id}/scan"), &admin, json!({})).await;
    app.wait_for_scans().await;
    assert_eq!(cover(&app, id, &admin).await["url"], json!(before));

    // Another film with one: another cover, at another address and tag.
    let name = "Blade Runner (1982)";
    app.media_file(&format!("films/{name}/{name}.mkv"), 1024);
    std::fs::write(app.media.path().join(format!("films/{name}/poster.png")), png(200, 300, [40, 40, 200])).unwrap();
    app.post(&format!("/api/libraries/{id}/scan"), &admin, json!({})).await;
    app.wait_for_scans().await;
    let after = cover(&app, id, &admin).await["url"].as_str().unwrap().to_owned();
    assert_ne!(after, before);
    assert_ne!(view(&app, id, &admin).await["ImageTags"]["Primary"], json!(tag));
    assert_eq!(shown(&picture(&app, &after, &admin).await, &[RED, GREEN, [40, 40, 200]]), 3);
    // The old address still answers, with the new cover, and not for good.
    let old = app.get(&before, &admin).await;
    assert_eq!(old.status, StatusCode::OK);
    assert!(!old.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
}

#[tokio::test]
async fn jellyfins_apps_get_the_cover_as_the_librarys_primary_picture() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    let primary = format!("/Items/{}/Images/Primary", app.jf_library(id));

    // Listed as views, each library carries its cover's tag and a wide shape.
    let listed = view(&app, id, &admin).await;
    let tag = listed["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    assert_eq!(listed["PrimaryImageAspectRatio"], json!(16.0 / 9.0));
    // The same tag wherever the library is listed.
    let folders = app.jf_json("/Library/MediaFolders", &admin).await;
    assert_eq!(folders["Items"][0]["ImageTags"]["Primary"], json!(tag));
    let one = app.jf_json(&format!("/Items/{}", app.jf_library(id)), &admin).await;
    assert_eq!(one["ImageTags"]["Primary"], json!(tag));

    // The cover itself, with the token and, as many players load pictures,
    // without one: the tag says whose list it was in.
    for token in [admin.as_str(), ""] {
        let reply = app.jf(Method::GET, &format!("{primary}?tag={tag}&fillWidth=640"), token, None).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let cover = image::load_from_memory(&reply.bytes).unwrap().to_rgb8();
        assert_eq!(cover.width() * 9, cover.height() * 16, "wide");
        assert_eq!(shown(&cover, &[RED, GREEN]), 2);
        assert!(reply.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    }
    // Only its Primary picture.
    let backdrop = format!("/Items/{}/Images/Backdrop?tag={tag}", app.jf_library(id));
    assert_eq!(app.jf(Method::GET, &backdrop, &admin, None).await.status, StatusCode::NOT_FOUND);

    // An uploaded one is what the apps get, at once, token or not.
    let uploaded = upload(&app, id, &admin, png(1600, 900, [20, 40, 200])).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{:?}", uploaded.body);
    let relisted = view(&app, id, &admin).await;
    let new_tag = relisted["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    assert_ne!(new_tag, tag, "a new picture, past caches");
    assert_ne!(relisted["Etag"], listed["Etag"], "and a view that changed, for apps that keep it");
    let reply = app.jf(Method::GET, &format!("{primary}?tag={new_tag}"), "", None).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert!(about(image::load_from_memory(&reply.bytes).unwrap().to_rgb8().get_pixel(800, 450), [20, 40, 200]));
    // The old tag answers with the new cover, and not for good.
    let old = app.jf(Method::GET, &format!("{primary}?tag={tag}"), "", None).await;
    assert_eq!(old.bytes, reply.bytes);
    assert!(!old.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
}

#[tokio::test]
async fn a_cover_loaded_without_a_token_is_its_tags_users_alone() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let id = films(&app, &admin).await;
    app.set_rating("Alien", Some("R")).await;
    app.set_rating("Heat", Some("PG")).await;
    let (kid, _) = app.user(&admin, "kid", json!({"all_libraries": true, "max_age": 12})).await;
    let (out, _) = app.user(&admin, "out", json!({"all_libraries": false, "library_ids": []})).await;
    let primary = format!("/Items/{}/Images/Primary", app.jf_library(id));
    let get = async |uri: String, token: &str| app.jf(Method::GET, &uri, token, None).await;

    let tag = view(&app, id, &admin).await["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    let version = &tag[..tag.len() - 32];
    assert_eq!(&tag[version.len()..], app.jf_user(&admin).await);

    // No tag, a tag with no user, and one made up: no picture.
    assert_eq!(get(primary.clone(), "").await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(format!("{primary}?tag={version}"), "").await.status, StatusCode::NOT_FOUND);
    let forged = format!("{version}{}", "0123456789abcdef".repeat(2));
    assert_eq!(get(format!("{primary}?tag={forged}"), "").await.status, StatusCode::NOT_FOUND);
    // A user's id is not their number.
    assert_eq!(get(format!("{primary}?tag={version}{:032x}", 1), "").await.status, StatusCode::NOT_FOUND);

    // The tag of someone who may not open the library opens nothing, even
    // with the version of the cover others see.
    let theirs = format!("{version}{}", app.jf_user(&out).await);
    assert_eq!(get(format!("{primary}?tag={theirs}"), "").await.status, StatusCode::NOT_FOUND);
    assert_eq!(get(format!("{primary}?tag={tag}"), &out).await.status, StatusCode::NOT_FOUND, "nor does their token");

    // The tag of someone who sees fewer titles shows only those, whatever
    // version it claims; and a token counts before a tag.
    let fewer = format!("{version}{}", app.jf_user(&kid).await);
    for (uri, token) in [(format!("{primary}?tag={fewer}"), ""), (format!("{primary}?tag={tag}"), kid.as_str())] {
        let reply = get(uri, token).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let cover = image::load_from_memory(&reply.bytes).unwrap().to_rgb8();
        assert_eq!((shown(&cover, &[GREEN]), shown(&cover, &[RED])), (1, 0));
        assert!(!reply.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    }
    let own = view(&app, id, &kid).await["ImageTags"]["Primary"].as_str().unwrap().to_owned();
    assert_ne!(&own[..own.len() - 32], version, "their own cover's version");
}

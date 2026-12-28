//! Libraries that share folders, or have one inside another's: each has its
//! own entry for a file, with its own title, and none takes another's.

use crate::common;

use std::collections::BTreeMap;

use axum::http::StatusCode;
use serde_json::{Value, json};

use common::{Reply, TestApp};

/// A file whose bytes are its own (`seed`), as a renamed one is told by them.
fn film(app: &TestApp, rel: &str, seed: u8) {
    let path = app.media.path().join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let content: Vec<u8> = (0..2000).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
    std::fs::write(path, content).unwrap();
}

/// Scans `library` again and fingerprints its files, as is done after a scan.
async fn rescan(app: &TestApp, admin: &str, library: i64) {
    let reply = app.post(&format!("/api/libraries/{library}/scan"), admin, json!({})).await;
    assert_eq!(reply.status, StatusCode::ACCEPTED);
    app.wait_for_scans().await;
    app.state.store.fingerprint_pending().await;
}

/// A media folder as the web app's folder picker names it: with `\` alone on
/// Windows, so that libraries know a file they share by one path.
fn folder(app: &TestApp, rel: &str) -> std::path::PathBuf {
    rel.split('/').filter(|name| !name.is_empty()).fold(app.media.path().to_owned(), |path, name| path.join(name))
}

/// A library of several media folders, scanned.
async fn library(app: &TestApp, admin: &str, name: &str, kind: &str, folders: &[&str]) -> i64 {
    let paths: Vec<_> = folders.iter().map(|rel| folder(app, rel)).collect();
    let made = app.post("/api/libraries", admin, json!({"name": name, "kind": kind, "paths": paths})).await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    app.wait_for_scans().await;
    app.state.store.fingerprint_pending().await;
    made.body["id"].as_i64().unwrap()
}

/// The files of a library by their paths in the media folder, each with its
/// title's id.
async fn files(app: &TestApp, library: i64) -> BTreeMap<String, i64> {
    let rows: Vec<(String, i64)> = sqlx::query_as(
        "SELECT f.path, f.item_id FROM media_files f JOIN items i ON i.id = f.item_id AND i.library_id = f.library_id
         WHERE f.library_id = ?",
    )
    .bind(library)
    .fetch_all(&app.state.db.read)
    .await
    .unwrap();
    let media = app.media.path();
    let within = |path: &str| {
        let rel = std::path::Path::new(path).strip_prefix(media).unwrap().to_string_lossy().replace('\\', "/");
        rel.to_owned()
    };
    rows.into_iter().map(|(path, item)| (within(&path), item)).collect()
}

async fn paths(app: &TestApp, library: i64) -> Vec<String> {
    files(app, library).await.into_keys().collect()
}

/// The first bytes of `item`'s file, as a player asks for them.
async fn plays(app: &TestApp, token: &str, item: i64) -> Reply {
    let files = app.get(&format!("/api/items/{item}"), token).await.body["files"].clone();
    let file = files[0]["id"].as_i64().unwrap_or_else(|| panic!("nothing to play: {files}"));
    app.get(&format!("/api/files/{file}/stream"), token).await
}

async fn watched(app: &TestApp, token: &str, item: i64) -> Value {
    app.get(&format!("/api/items/{item}"), token).await.body["user_state"]["watched"].clone()
}

async fn mark_watched(app: &TestApp, token: &str, item: i64) {
    let reply = app.post(&format!("/api/items/{item}/watched"), token, json!({})).await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT, "{}", reply.text());
}

const HEAT: &str = "films/Heat (1995).mkv";
const UP: &str = "films/Kids/Up (2009).mkv";

/// The same folder, one inside it and one around it, scanned in any order.
#[tokio::test]
async fn each_library_has_every_file_of_its_folders() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    film(&app, HEAT, 1);
    film(&app, UP, 2);
    film(&app, "more/Blue (1993).mkv", 3);
    let films = library(&app, &admin, "Films", "movies", &["films"]).await;
    let kids = library(&app, &admin, "Kids", "movies", &["films/Kids"]).await;
    let twin = library(&app, &admin, "Twin", "movies", &["films"]).await;
    let all = library(&app, &admin, "Everything", "movies", &[""]).await;
    // One of its own folders inside another: each file once.
    let both = library(&app, &admin, "Both", "movies", &["films", "films/Kids"]).await;

    let held = [
        (films, vec![HEAT, UP]),
        (kids, vec![UP]),
        (twin, vec![HEAT, UP]),
        (all, vec![HEAT, UP, "more/Blue (1993).mkv"]),
        (both, vec![HEAT, UP]),
    ];
    let first: Vec<_> = {
        let mut found = Vec::new();
        for (library, expected) in &held {
            assert_eq!(paths(&app, *library).await, *expected, "library {library}");
            found.push(files(&app, *library).await);
        }
        found
    };
    for library in [all, kids, films, both, twin, films] {
        rescan(&app, &admin, library).await;
    }
    for ((library, _), first) in held.iter().zip(&first) {
        assert_eq!(files(&app, *library).await, *first, "library {library} keeps its files and titles");
        for item in first.values() {
            assert_eq!(plays(&app, &admin, *item).await.status, StatusCode::OK);
        }
    }
    let ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM media_files ORDER BY id").fetch_all(&app.state.db.read).await.unwrap();
    assert_eq!(ids.len(), 10, "a file's entry is one library's: {ids:?}");
    let files: i64 =
        sqlx::query_scalar("SELECT COUNT(DISTINCT path) FROM media_files").fetch_one(&app.state.db.read).await.unwrap();
    assert_eq!(files, 3, "under the one path they share");
}

/// Each kind takes what it knows of a folder they share.
#[tokio::test]
async fn libraries_of_other_kinds_share_a_folder() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    film(&app, "media/Heat (1995)/Heat (1995).mkv", 1);
    film(&app, "media/Harbor/Season 01/Harbor S01E01.mkv", 2);
    film(&app, "media/Band/Album/01 Song.mp3", 3);
    let films = library(&app, &admin, "Films", "movies", &["media"]).await;
    let shows = library(&app, &admin, "Shows", "shows", &["media"]).await;
    let music = library(&app, &admin, "Music", "music", &["media"]).await;
    let mixed = json!({"name": "Mixed", "kind": "shows", "paths": [app.media_path("media")], "folder_kinds": ["auto"]});
    let mixed = app.post("/api/libraries", &admin, mixed).await.body["id"].as_i64().unwrap();
    app.wait_for_scans().await;
    let before = [files(&app, films).await, files(&app, shows).await, files(&app, mixed).await];
    assert!(before[0].contains_key("media/Heat (1995)/Heat (1995).mkv"));
    assert!(before[1].contains_key("media/Harbor/Season 01/Harbor S01E01.mkv"));
    assert_eq!(before[2].len(), 2, "{:?}", before[2]);
    assert_eq!(paths(&app, music).await, ["media/Band/Album/01 Song.mp3"]);

    for library in [films, music, shows, mixed, films] {
        rescan(&app, &admin, library).await;
    }
    assert_eq!([files(&app, films).await, files(&app, shows).await, files(&app, mixed).await], before);
}

/// A file renamed, moved or deleted is so in each library that has it, whose
/// title keeps what was done with it there.
#[tokio::test]
async fn what_happens_to_a_file_happens_in_each_library() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    film(&app, HEAT, 1);
    film(&app, UP, 2);
    film(&app, "films/Kids/Bolt (2008).mkv", 3);
    let films = library(&app, &admin, "Films", "movies", &["films"]).await;
    let kids = library(&app, &admin, "Kids", "movies", &["films/Kids"]).await;
    let (in_films, in_kids) = (files(&app, films).await[UP], files(&app, kids).await[UP]);
    assert_ne!(in_films, in_kids);
    mark_watched(&app, &admin, in_films).await;
    assert_eq!(watched(&app, &admin, in_kids).await, false, "each library's title is watched on its own");
    mark_watched(&app, &admin, in_kids).await;

    // Renamed, seen by a scan of what changed.
    let at = |rel: &str| app.media.path().join(rel);
    let renamed = "films/Kids/Up again (2009).mkv";
    std::fs::rename(at(UP), at(renamed)).unwrap();
    for library in [films, kids] {
        app.state.scanner.enqueue_changes(library, vec![at(UP), at(renamed)]);
    }
    app.wait_for_scans().await;
    for (library, title) in [(films, in_films), (kids, in_kids)] {
        let now = files(&app, library).await[renamed];
        assert_eq!(watched(&app, &admin, now).await, true, "library {library}, title {title} as {now}");
    }

    // Moved out of the smaller library's folder, still in the bigger one's.
    let out = "films/Up again (2009).mkv";
    std::fs::rename(at(renamed), at(out)).unwrap();
    for library in [kids, films] {
        rescan(&app, &admin, library).await;
    }
    assert_eq!(paths(&app, kids).await, ["films/Kids/Bolt (2008).mkv"]);
    let now = files(&app, films).await;
    assert_eq!(now.len(), 3, "{now:?}");
    assert_eq!(watched(&app, &admin, now[out]).await, true);

    std::fs::remove_file(at(out)).unwrap();
    for library in [films, kids] {
        rescan(&app, &admin, library).await;
    }
    assert_eq!(paths(&app, films).await, [HEAT, "films/Kids/Bolt (2008).mkv"]);
    assert_eq!(paths(&app, kids).await, ["films/Kids/Bolt (2008).mkv"]);
}

/// What is known of one library's file (markers, added subtitles) is its own,
/// and stays when another library that shares its folder changes or goes.
#[tokio::test]
async fn a_library_that_goes_takes_nothing_of_the_others() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    film(&app, HEAT, 1);
    film(&app, UP, 2);
    std::fs::create_dir_all(app.media.path().join("empty")).unwrap();
    let films = library(&app, &admin, "Films", "movies", &["films"]).await;
    let twin = library(&app, &admin, "Twin", "movies", &["films"]).await;
    let kids = library(&app, &admin, "Kids", "movies", &["films/Kids"]).await;
    for library in [films, twin, kids] {
        let file = app.file_of(files(&app, library).await[UP]).await;
        for sql in [
            "INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at)
             VALUES (?, 'intro', 1000, 2000, 'chapter', 0)",
            "INSERT INTO added_subtitles (file_id, idx, codec, source, added_at) VALUES (?, 9000, 'subrip', 'upload', 0)",
        ] {
            sqlx::query(sql).bind(file).execute(&app.state.db.write).await.unwrap();
        }
    }
    let before = files(&app, films).await;
    let kept = async |library: i64| -> (i64, i64) {
        sqlx::query_as(
            "SELECT (SELECT COUNT(*) FROM markers m JOIN media_files f ON f.id = m.file_id WHERE f.library_id = ?1),
                    (SELECT COUNT(*) FROM added_subtitles s JOIN media_files f ON f.id = s.file_id WHERE f.library_id = ?1)",
        )
        .bind(library)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap()
    };

    // One moves off the shared folder, another is deleted.
    let moved = app.patch(&format!("/api/libraries/{twin}"), &admin, json!({"paths": [app.media_path("empty")]})).await;
    assert_eq!(moved.status, StatusCode::OK, "{:?}", moved.body);
    app.wait_for_scans().await;
    assert_eq!(app.delete(&format!("/api/libraries/{kids}"), &admin).await.status, StatusCode::NO_CONTENT);
    app.wait_for_scans().await;
    assert_eq!((files(&app, films).await, kept(films).await), (before.clone(), (1, 1)));
    let orphans: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM markers").fetch_one(&app.state.db.read).await.unwrap();
    let left = kept(twin).await.0;
    assert_eq!(orphans, 1 + left, "the deleted library's went with it");

    // And a library comes to a folder another has by a change of its folders.
    let paths = json!({"paths": [app.media_path("empty"), app.media_path("films")]});
    assert_eq!(app.patch(&format!("/api/libraries/{twin}"), &admin, paths).await.status, StatusCode::OK);
    app.wait_for_scans().await;
    assert_eq!(files(&app, twin).await.len(), 2);
    assert_eq!((files(&app, films).await, kept(films).await), (before, (1, 1)));
}

/// Who may open one of two libraries that share a folder sees its titles
/// alone, and no file of the other's.
#[tokio::test]
async fn sharing_a_folder_opens_no_other_library() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    film(&app, HEAT, 1);
    film(&app, UP, 2);
    let films = library(&app, &admin, "Films", "movies", &["films"]).await;
    let kids = library(&app, &admin, "Kids", "movies", &["films/Kids"]).await;
    let (kid, _) = app.user(&admin, "kid", json!({"all_libraries": false, "library_ids": [kids]})).await;
    let (all, own) = (files(&app, films).await, files(&app, kids).await);
    assert_eq!(plays(&app, &kid, own[UP]).await.status, StatusCode::OK);
    for item in all.values() {
        assert_eq!(app.get(&format!("/api/items/{item}"), &kid).await.status, StatusCode::NOT_FOUND);
        let file = app.file_of(*item).await;
        assert_eq!(app.get(&format!("/api/files/{file}/stream"), &kid).await.status, StatusCode::NOT_FOUND);
    }
    let found = app.get("/api/search?q=up", &kid).await;
    assert!(found.mentions("Up") && !found.mentions(&format!("\"id\":{},", all[UP])), "{}", found.text());
}

/// A library whose files another one took, before each had its own, has them
/// again from its next scan: the same titles, with what was done with them.
#[tokio::test]
async fn files_taken_before_come_back_to_their_titles() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    film(&app, HEAT, 1);
    film(&app, UP, 2);
    let films = library(&app, &admin, "Films", "movies", &["films"]).await;
    let kids = library(&app, &admin, "Kids", "movies", &["films/Kids"]).await;
    let (before, taker) = (files(&app, films).await, files(&app, kids).await);
    mark_watched(&app, &admin, before[UP]).await;
    sqlx::query("DELETE FROM media_files WHERE item_id = ?")
        .bind(before[UP])
        .execute(&app.state.db.write)
        .await
        .unwrap();
    assert_eq!(paths(&app, films).await, [HEAT]);

    // Also when that scan is of another title's folder, where something changed.
    let new = "films/Blue (1993)/Blue (1993).mkv";
    film(&app, new, 3);
    app.state.scanner.enqueue_changes(films, vec![app.media.path().join(new)]);
    app.wait_for_scans().await;
    let mut now = files(&app, films).await;
    assert!(now.remove(new).is_some());
    assert_eq!(now, before);
    assert_eq!(watched(&app, &admin, before[UP]).await, true);
    assert_eq!(files(&app, kids).await, taker, "the other keeps its own");
}

/// `.strm` files, whose entries are written another way.
#[tokio::test]
async fn each_library_has_its_own_strm_files() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    let on = app.put("/api/settings", &admin, json!({"strm_files": true})).await;
    assert_eq!(on.status, StatusCode::OK, "{:?}", on.body);
    let link = app.media.path().join("films/Kids/Up (2009).strm");
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::fs::write(&link, "http://media.test/up.mkv").unwrap();
    let films = library(&app, &admin, "Films", "movies", &["films"]).await;
    let kids = library(&app, &admin, "Kids", "movies", &["films/Kids"]).await;
    let before = [files(&app, films).await, files(&app, kids).await];
    std::fs::write(&link, "http://media.test/up-again.mkv").unwrap();
    for library in [films, kids, films] {
        rescan(&app, &admin, library).await;
    }
    assert_eq!([files(&app, films).await, files(&app, kids).await], before);
    assert_eq!((before[0].len(), before[1].len()), (1, 1));
    let keys: Vec<Option<String>> =
        sqlx::query_scalar("SELECT DISTINCT link_key FROM media_files").fetch_all(&app.state.db.read).await.unwrap();
    assert_eq!(keys.len(), 1, "both read the address it names now: {keys:?}");
}

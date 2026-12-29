//! Editions set by hand (docs/API.md, Versions): an administrator names a
//! version's cut, in Pley's web app or through the Plex-compatible API, and
//! every reader of editions sees it in place of the one its name gives.

use crate::common;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use common::TestApp;

/// A file whose bytes are its own (`seed`), so that a move is told from a
/// new file by its fingerprint.
fn file_of_its_own(app: &TestApp, rel: &str, seed: u8) {
    let path = app.media.path().join(rel);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let content: Vec<u8> = (0..4096).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
    std::fs::write(path, content).unwrap();
}

/// A path as the scan writes it: with the system's separator throughout,
/// which on Windows isn't the `/` of `rel`.
fn scanned(app: &TestApp, rel: &str) -> String {
    rel.split('/').fold(app.media.path().to_path_buf(), |path, part| path.join(part)).to_string_lossy().into_owned()
}

const TAGGED: &str = "movies/Blade Runner (1982)/Blade Runner (1982) {edition-Final Cut}.mkv";
const UNTAGGED: &str = "movies/Blade Runner (1982)/Blade Runner (1982).mkv";

struct World {
    app: TestApp,
    admin: String,
    movies: i64,
    film: i64,
    /// The Final Cut by its name, in 4K, listed first.
    tagged: i64,
    /// No edition by its name, at 1080p.
    untagged: i64,
}

async fn world() -> World {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    file_of_its_own(&app, TAGGED, 1);
    file_of_its_own(&app, UNTAGGED, 2);
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    app.state.store.fingerprint_pending().await;
    let film = app.ids(movies, &admin).await["Blade Runner"];
    let file = |rel: &str| {
        let path = scanned(&app, rel);
        let db = app.state.db.read.clone();
        async move {
            sqlx::query_scalar::<_, i64>("SELECT id FROM media_files WHERE path = ?")
                .bind(path)
                .fetch_one(&db)
                .await
                .unwrap()
        }
    };
    let (tagged, untagged) = (file(TAGGED).await, file(UNTAGGED).await);
    for (id, height) in [(tagged, 2160), (untagged, 1080)] {
        sqlx::query("UPDATE media_files SET height = ? WHERE id = ?")
            .bind(height)
            .bind(id)
            .execute(&app.state.db.write)
            .await
            .unwrap();
    }
    World { app, admin, movies, film, tagged, untagged }
}

impl World {
    async fn set(&self, token: &str, item: i64, file: i64, edition: Value) -> StatusCode {
        let uri = format!("/api/items/{item}/files/{file}/edition");
        let reply = self.app.put(&uri, token, json!({ "edition": edition })).await;
        assert!(reply.status != StatusCode::NO_CONTENT || reply.bytes.is_empty());
        reply.status
    }

    async fn edit(&self, file: i64, edition: Value) {
        assert_eq!(self.set(&self.admin, self.film, file, edition).await, StatusCode::NO_CONTENT);
    }

    async fn detail(&self) -> Value {
        let reply = self.app.get(&format!("/api/items/{}", self.film), &self.admin).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        reply.body
    }

    /// `(id, edition, parsed_edition, edition_edited)` of each file, in the
    /// item's order.
    async fn editions(&self) -> Vec<(i64, Value, Value, Value)> {
        let detail = self.detail().await;
        let files = detail["files"].as_array().unwrap();
        files
            .iter()
            .map(|f| {
                let id = f["id"].as_i64().unwrap();
                (id, f["edition"].clone(), f["parsed_edition"].clone(), f["edition_edited"].clone())
            })
            .collect()
    }

    /// `(edition, parsed_edition, edition_edited)` of `file`.
    async fn file(&self, file: i64) -> (Value, Value, Value) {
        let found = self.editions().await.into_iter().find(|f| f.0 == file);
        found.map(|(_, edition, parsed, edited)| (edition, parsed, edited)).expect("the item's file")
    }

    async fn edition(&self, file: i64) -> Value {
        self.file(file).await.0
    }

    async fn rescan(&self, force: bool) {
        let reply =
            self.app.post(&format!("/api/libraries/{}/scan", self.movies), &self.admin, json!({"force": force})).await;
        assert_eq!(reply.status, StatusCode::ACCEPTED);
        self.app.wait_for_scans().await;
        self.app.state.store.fingerprint_pending().await;
    }

    async fn plex_edition(&self) -> Value {
        self.app.plex_json(&format!("/library/metadata/{}", self.film), &self.admin).await["Metadata"][0]["editionTitle"]
            .clone()
    }

    /// The name of `file` as a Jellyfin media source of the film.
    async fn jellyfin_name(&self, file: i64) -> String {
        let item = self.app.jf_json(&format!("/Items/{}", self.app.jf_item(self.film)), &self.admin).await;
        let ids = self.app.jf_ids();
        let source = item["MediaSources"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| ids.read_source(s["Id"].as_str().unwrap()).map(|(id, _)| id) == Some(file));
        source.unwrap()["Name"].as_str().unwrap().to_owned()
    }

    async fn default_and_pick(&self, token: &str) -> (Value, Value) {
        let detail = self.app.get(&format!("/api/items/{}", self.film), token).await.body;
        (detail["default_file_id"].clone(), detail["picked_file_id"].clone())
    }

    async fn stored_choices(&self) -> (Option<String>, Vec<Option<String>>) {
        let default: Option<String> = sqlx::query_scalar("SELECT edition FROM version_defaults WHERE item_id = ?")
            .bind(self.film)
            .fetch_optional(&self.app.state.db.read)
            .await
            .unwrap()
            .flatten();
        let picks: Vec<Option<String>> =
            sqlx::query_scalar("SELECT edition FROM version_picks WHERE item_id = ? ORDER BY user_id")
                .bind(self.film)
                .fetch_all(&self.app.state.db.read)
                .await
                .unwrap();
        (default, picks)
    }
}

#[tokio::test]
async fn an_edition_set_by_hand_takes_the_place_of_the_names_everywhere() {
    let w = world().await;
    // As after an upgrade, scanned before editions could be set: nothing
    // is stored, and names give the editions on each request.
    let stored: Vec<Option<String>> =
        sqlx::query_scalar("SELECT edition FROM media_files").fetch_all(&w.app.state.db.read).await.unwrap();
    assert_eq!(stored, [None, None]);
    w.rescan(false).await;
    assert_eq!(w.file(w.tagged).await, (json!("Final Cut"), json!("Final Cut"), json!(false)));
    assert_eq!(w.file(w.untagged).await, (json!(null), json!(null), json!(false)));
    assert_eq!(w.plex_edition().await, json!("Final Cut"));

    // Named by hand.
    w.edit(w.untagged, json!("Theatrical")).await;
    assert_eq!(w.file(w.untagged).await, (json!("Theatrical"), json!(null), json!(true)));
    assert_eq!(w.jellyfin_name(w.untagged).await, "Theatrical");
    assert_eq!(w.jellyfin_name(w.tagged).await, "Final Cut");

    // None: hides the name's, in Pley's API, Plex's and Jellyfin's.
    w.edit(w.tagged, json!("")).await;
    assert_eq!(w.file(w.tagged).await, (json!(null), json!("Final Cut"), json!(true)));
    assert_eq!(w.plex_edition().await, json!(null));
    assert_eq!(w.jellyfin_name(w.tagged).await, "Blade Runner (1982) {edition-Final Cut}", "its file's name");

    // `null` gives the name's back.
    w.edit(w.tagged, json!(null)).await;
    assert_eq!(w.file(w.tagged).await, (json!("Final Cut"), json!("Final Cut"), json!(false)));
    assert_eq!(w.plex_edition().await, json!("Final Cut"));
    assert_eq!(w.jellyfin_name(w.tagged).await, "Final Cut");
}

#[tokio::test]
async fn an_edition_set_by_hand_outlives_scans_moves_and_its_file_written_again() {
    let w = world().await;
    w.edit(w.untagged, json!("Theatrical")).await;
    w.rescan(false).await;
    assert_eq!(w.edition(w.untagged).await, json!("Theatrical"), "a scan");
    w.rescan(true).await;
    assert_eq!(w.edition(w.untagged).await, json!("Theatrical"), "a scan of every file");

    // Moved: found by its fingerprint, the same file.
    let moved = "movies/Blade Runner (1982)/Blade Runner (1982) - 1080p.mkv";
    std::fs::rename(w.app.media.path().join(UNTAGGED), w.app.media.path().join(moved)).unwrap();
    w.rescan(false).await;
    assert_eq!(w.edition(w.untagged).await, json!("Theatrical"), "moved");

    // Written again where it is: still that file.
    let path = w.app.media.path().join(moved);
    std::fs::write(&path, vec![9u8; 5000]).unwrap();
    w.rescan(false).await;
    assert_eq!(w.edition(w.untagged).await, json!("Theatrical"), "replaced in place");

    // Replaced by another file under another name: a new version, named by
    // its own name.
    std::fs::remove_file(&path).unwrap();
    file_of_its_own(&w.app, "movies/Blade Runner (1982)/Blade Runner (1982) - Remux.mkv", 3);
    w.rescan(false).await;
    let editions = w.editions().await;
    assert_eq!(editions.len(), 2);
    let new = editions.iter().find(|f| f.0 != w.tagged).unwrap();
    assert_ne!(new.0, w.untagged);
    assert_eq!((&new.1, &new.3), (&json!(null), &json!(false)), "{editions:?}");
}

#[tokio::test]
async fn defaults_and_picks_follow_an_edited_edition_and_a_replacement_of_their_file() {
    let w = world().await;
    let (bob, _) = w.app.user(&w.admin, "bob", json!({})).await;
    let made =
        w.app.put(&format!("/api/items/{}/default-version", w.film), &w.admin, json!({"file_id": w.untagged})).await;
    assert_eq!(made.status, StatusCode::NO_CONTENT);
    let picked = w.app.put(&format!("/api/items/{}/version", w.film), &bob, json!({"file_id": w.tagged})).await;
    assert_eq!(picked.status, StatusCode::NO_CONTENT);
    assert_eq!(w.stored_choices().await, (None, vec![Some("Final Cut".to_owned())]));

    // Edited: still the versions chosen, remembered with their new editions.
    w.edit(w.untagged, json!("Theatrical")).await;
    w.edit(w.tagged, json!("")).await;
    assert_eq!(w.default_and_pick(&bob).await, (json!(w.untagged), json!(w.tagged)));
    assert_eq!(w.stored_choices().await, (Some("Theatrical".to_owned()), vec![None]));

    // The default's file replaced by a copy its name calls Theatrical: the
    // default goes to it.
    std::fs::remove_file(w.app.media.path().join(UNTAGGED)).unwrap();
    let copy = "movies/Blade Runner (1982)/Blade Runner (1982) {edition-Theatrical}.mkv";
    file_of_its_own(&w.app, copy, 4);
    w.rescan(false).await;
    let theatrical: i64 = sqlx::query_scalar("SELECT id FROM media_files WHERE path = ?")
        .bind(scanned(&w.app, copy))
        .fetch_one(&w.app.state.db.read)
        .await
        .unwrap();
    assert_eq!(w.default_and_pick(&w.admin).await.0, json!(theatrical));

    // The copy edited, though the default still names the file it replaced:
    // the default follows the copy to its new edition, and back.
    w.edit(theatrical, json!("Extended")).await;
    assert_eq!(w.default_and_pick(&w.admin).await.0, json!(theatrical));
    assert_eq!(w.stored_choices().await.0.as_deref(), Some("Extended"));
    w.edit(theatrical, json!(null)).await;
    assert_eq!(w.default_and_pick(&w.admin).await.0, json!(theatrical));
    assert_eq!(w.stored_choices().await.0.as_deref(), Some("Theatrical"));

    // Replaced again, by a copy its name gives no edition: it may be any
    // cut, so no version is the default and each device plays its best
    // (Automatic), rather than another cut.
    std::fs::remove_file(w.app.media.path().join(copy)).unwrap();
    file_of_its_own(&w.app, "movies/Blade Runner (1982)/Blade Runner (1982) - Copy.mkv", 5);
    w.rescan(false).await;
    assert_eq!(w.default_and_pick(&w.admin).await.0, json!(null));
    assert_eq!(w.stored_choices().await.0.as_deref(), Some("Theatrical"), "kept for a Theatrical copy to come");
}

#[tokio::test]
async fn an_edition_typed_as_another_versions_is_spelled_as_it_and_is_that_cut() {
    let w = world().await;
    w.edit(w.untagged, json!("  final   CUT ")).await;
    assert_eq!(w.edition(w.untagged).await, json!("Final Cut"));
    // One cut in two copies: a 1080p screen plays the 1080p copy of the
    // Final Cut preferred in 4K.
    let files = pley::catalog::files_for_item(&w.app.state.db, w.film).await.unwrap();
    let plays = |_: &pley::catalog::FileRow| pley::versions::Plays::AsItIs;
    assert_eq!(pley::versions::best_for_device(&files, Some(w.tagged), true, Some(1080), plays), Some(w.untagged));
    // Spaces made one, and kept as typed otherwise.
    w.edit(w.untagged, json!(" Extended    Cut ")).await;
    assert_eq!(w.edition(w.untagged).await, json!("Extended Cut"));
    w.edit(w.untagged, json!("IMAX 70mm")).await;
    assert_eq!(w.edition(w.untagged).await, json!("IMAX 70mm"));
    let files = pley::catalog::files_for_item(&w.app.state.db, w.film).await.unwrap();
    assert_eq!(pley::versions::best_for_device(&files, Some(w.tagged), true, Some(1080), plays), Some(w.tagged));
}

#[tokio::test]
async fn only_an_administrator_names_a_movies_or_an_episodes_version() {
    let w = world().await;
    w.app.media_file("tv/Show (2010)/Season 01/Show - S01E01 - Pilot.mkv", 2048);
    w.app.media_file("music/Artist/Album (2001)/01 - Song.mp3", 100);
    let tv = w.app.library(&w.admin, "TV", "shows", "tv").await;
    let music = w.app.library(&w.admin, "Music", "music", "music").await;
    let show = w.app.ids(tv, &w.admin).await["Show"];
    let season = w.app.children(show, &w.admin).await["Season 1"];
    let pilot = w.app.children(season, &w.admin).await["Pilot"];
    let pilot_file = w.app.get(&format!("/api/items/{pilot}"), &w.admin).await.body["files"][0]["id"].as_i64().unwrap();
    let artist = w.app.ids(music, &w.admin).await["Artist"];
    let album = w.app.children(artist, &w.admin).await["Album"];
    let song = w.app.children(album, &w.admin).await["Song"];
    let song_file = w.app.get(&format!("/api/items/{song}"), &w.admin).await.body["files"][0]["id"].as_i64().unwrap();

    let (bob, _) = w.app.user(&w.admin, "bob", json!({})).await;
    assert_eq!(w.set(&bob, w.film, w.untagged, json!("Mine")).await, StatusCode::FORBIDDEN);
    let (app, _) = w.app.app_token(1, "library play server").await;
    let uri = format!("/api/items/{}/files/{}/edition", w.film, w.untagged);
    let from_app = w.app.app_call(Method::PUT, &uri, &app, Some(json!({"edition": "Mine"}))).await;
    assert_eq!(from_app.status, StatusCode::FORBIDDEN, "Pley's web app only");
    assert_eq!(w.set(&w.admin, w.film, pilot_file, json!("Mine")).await, StatusCode::NOT_FOUND, "another's file");
    assert_eq!(w.set(&w.admin, song, song_file, json!("Live")).await, StatusCode::BAD_REQUEST, "a track");
    assert_eq!(w.set(&w.admin, w.film, w.untagged, json!("x".repeat(101))).await, StatusCode::BAD_REQUEST);
    for hidden in ["Cut\u{7}", "Final\nCut", "\u{202E}tuC", "Final\u{200B}Cut", "\u{FEFF}Cut"] {
        assert_eq!(w.set(&w.admin, w.film, w.untagged, json!(hidden)).await, StatusCode::BAD_REQUEST, "{hidden:?}");
    }
    assert_eq!(w.edition(w.untagged).await, json!(null), "nothing refused was written");
    // A hundred characters, counted as characters.
    w.edit(w.untagged, json!("é".repeat(100))).await;
    assert_eq!(w.set(&w.admin, pilot, pilot_file, json!("Black and White")).await, StatusCode::NO_CONTENT);
    let pilot = w.app.get(&format!("/api/items/{pilot}"), &w.admin).await.body;
    assert_eq!(pilot["files"][0]["edition"], json!("Black and White"));
}

#[tokio::test]
async fn plex_tools_set_the_edition_of_a_movies_cut() {
    let w = world().await;
    w.app.media_file("tv/Show (2010)/Season 01/Show - S01E01 - Pilot.mkv", 2048);
    let tv = w.app.library(&w.admin, "TV", "shows", "tv").await;
    let show = w.app.ids(tv, &w.admin).await["Show"];
    let season = w.app.children(show, &w.admin).await["Season 1"];
    let pilot = w.app.children(season, &w.admin).await["Pilot"];
    let put = |uri: String| {
        let w = &w;
        async move { w.app.plex(Method::PUT, &uri, &w.admin, &[]).await.status }
    };

    // As Kometa sets it: the cut the movie's `editionTitle` names, its
    // first version's, and only it.
    let edit = format!("/library/metadata/{}?editionTitle.value=Extended%20Cut&editionTitle.locked=1", w.film);
    assert_eq!(put(edit).await, StatusCode::OK);
    assert_eq!(w.plex_edition().await, json!("Extended Cut"));
    assert_eq!(w.edition(w.tagged).await, json!("Extended Cut"));
    assert_eq!(w.edition(w.untagged).await, json!(null));
    let pley = w.app.get(&format!("/api/items/{}", w.film), &w.admin).await.body;
    assert_eq!(pley["locked_fields"], json!([]), "a version's, not an override");

    // Several items, one of them an episode: refused whole.
    let both = format!("/library/metadata/{},{pilot}?editionTitle.value=Other", w.film);
    assert_eq!(put(both).await, StatusCode::BAD_REQUEST);
    let section = format!("/library/sections/{}/all?type=1&id={}&editionTitle.value=%E2%80%AEOther", w.movies, w.film);
    assert_eq!(put(section).await, StatusCode::BAD_REQUEST, "what hides or turns text");
    assert_eq!(w.plex_edition().await, json!("Extended Cut"));

    // Only a token that may manage edits.
    let play = w.app.compatibility_token(&w.admin, "play").await;
    let edit = format!("/library/metadata/{}?editionTitle.value=Mine", w.film);
    assert_eq!(w.app.plex(Method::PUT, &edit, &play, &[]).await.status, StatusCode::FORBIDDEN);

    // Empty: the name's edition again.
    assert_eq!(put(format!("/library/metadata/{}?editionTitle.value=", w.film)).await, StatusCode::OK);
    assert_eq!(w.plex_edition().await, json!("Final Cut"));
    assert_eq!(w.file(w.tagged).await.2, json!(false));
}

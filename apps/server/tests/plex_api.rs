//! More of the Plex-compatible API (docs/COMPATIBILITY.md): server endpoints, section
//! listings and filter choices, the order of sections, hubs, watch-state
//! reports and what only administrators may do. tests/plex.rs covers the
//! basics.

use crate::common;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use common::{TestApp, plex_titles, titles};

/// Movies with genres and ratings, a two-season show and an album.
async fn world() -> (TestApp, String, i64, i64, i64) {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    for name in ["Alien (1979)", "Brazil (1985)", "2001 A Space Odyssey (1968)", "Zardoz (1974)"] {
        app.media_file(&format!("movies/{name}.mkv"), 1024);
    }
    for (s, e) in [(1, 1), (1, 2), (2, 1)] {
        app.media_file(&format!("tv/Show (2015)/Season {s:02}/Show - S{s:02}E{e:02}.mkv"), 1024);
    }
    app.media_file("music/Band/Record (2001)/01 - First.mp3", 512);
    app.media_file("music/Band/Record (2001)/02 - Second.mp3", 512);
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let music = app.library(&admin, "Music", "music", "music").await;
    let m = app.ids(movies, &admin).await;
    for (title, genres, rating, studio) in [
        ("Alien", r#"["Horror","Science Fiction"]"#, "R", "Brandywine"),
        ("Brazil", r#"["Comedy","Science Fiction"]"#, "R", "Embassy"),
        ("2001 A Space Odyssey", r#"["Science Fiction"]"#, "G", "MGM"),
    ] {
        sqlx::query("UPDATE items SET genres = ?, content_rating = ?, studio = ? WHERE id = ?")
            .bind(genres)
            .bind(rating)
            .bind(studio)
            .bind(m[title])
            .execute(&app.state.db.write)
            .await
            .unwrap();
    }
    (app, admin, movies, tv, music)
}

/// The `Guid` ids of an item's details.
async fn guids(app: &TestApp, token: &str, id: i64) -> Vec<String> {
    let details = app.plex_json(&format!("/library/metadata/{id}"), token).await;
    let item = details["Metadata"].as_array().and_then(|m| m.first()).or_else(|| details["Directory"].get(0)).unwrap();
    item["Guid"]
        .as_array()
        .map(|g| g.iter().map(|g| g["id"].as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

fn directory_titles(container: &Value) -> Vec<String> {
    container["Directory"]
        .as_array()
        .map(|d| d.iter().map(|d| d["title"].as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

#[tokio::test]
async fn server_endpoints() {
    let (app, admin, ..) = world().await;
    app.put("/api/settings", &admin, json!({"server_name": "Den"})).await;
    let (bob, bob_id) = app.user(&admin, "bob", json!({})).await;

    let root = app.plex_json("/", &admin).await;
    assert_eq!(root["friendlyName"], json!("Den"));
    assert_eq!(root["machineIdentifier"].as_str().unwrap().len(), 40);
    let prefs = app.plex_json("/:/prefs", &admin).await;
    let friendly = prefs["Setting"].as_array().unwrap().iter().find(|s| s["id"] == "FriendlyName").unwrap().clone();
    assert_eq!(friendly["value"], json!("Den"));
    // No token changes the server's settings, whatever its scopes.
    assert_eq!(app.plex(Method::PUT, "/:/prefs?FriendlyName=x", &admin, &[]).await.status, StatusCode::FORBIDDEN);
    assert_eq!(app.get("/api/settings", &admin).await.body["server_name"], json!("Den"), "Plex can't change settings");

    // Accounts: administrators see everyone, others themselves.
    let accounts = app.plex_json("/accounts", &admin).await;
    assert_eq!(accounts["size"], json!(2));
    let mine = app.plex_json("/accounts", &bob).await;
    assert_eq!((mine["size"].clone(), mine["Account"][0]["id"].clone()), (json!(1), json!(bob_id)));
    let myplex = app.plex(Method::GET, "/myplex/account", &bob, &[]).await;
    assert_eq!(myplex.body["MyPlex"]["username"], json!("bob"));
    assert_eq!(myplex.body["MyPlex"]["authToken"], json!(""), "never linked to plex.tv");

    // The server is reported at the address the client used.
    let servers = app.plex(Method::GET, "/servers", &admin, &[("host", "media.lan:32401")]).await;
    let server = &servers.body["MediaContainer"]["Server"][0];
    assert_eq!((server["host"].clone(), server["port"].clone()), (json!("media.lan"), json!(32401)));
    // No port: the scheme's (a reverse proxy in front of pley's port).
    let servers = app.plex(Method::GET, "/servers", &admin, &[("host", "media.lan")]).await;
    assert_eq!(servers.body["MediaContainer"]["Server"][0]["port"], json!(80));
    let proxied = [("host", "media.example.com"), ("x-forwarded-proto", "https")];
    let servers = app.plex(Method::GET, "/servers", &admin, &proxied).await;
    assert_eq!(servers.body["MediaContainer"]["Server"][0]["port"], json!(443));

    // Errors are Plex-style HTML pages.
    let missing = app.plex(Method::GET, "/library/metadata/999999", &admin, &[]).await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
    assert!(missing.text().contains("<h1>404 Not Found</h1>"), "{}", missing.text());
    let bad = app.plex(Method::GET, "/:/timeline?state=playing", &admin, &[]).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    assert!(bad.text().contains("ratingKey or key is required"));
}

#[tokio::test]
async fn provider_guids_as_plex_reports_them() {
    let (app, admin, _, tv, music) = world().await;
    let show = app.ids(tv, &admin).await["Show"];
    let artist = app.ids(music, &admin).await["Band"];
    let album = app.children(artist, &admin).await["Record"];
    for (id, column, value) in [
        (show, "tvdb_id", json!(73739)),
        (show, "imdb_id", json!("tt0411008")),
        (album, "musicbrainz_id", json!("b8048f24-c026-3398-b23a-b5e50716cbc7")),
        (artist, "musicbrainz_id", json!("a74b1b7f-71a5-4011-9441-d0b5e4122711")),
    ] {
        sqlx::query(sqlx::AssertSqlSafe(format!("UPDATE items SET {column} = ? WHERE id = ?")))
            .bind(value.as_i64().map(|n| n.to_string()).unwrap_or_else(|| value.as_str().unwrap().to_owned()))
            .bind(id)
            .execute(&app.state.db.write)
            .await
            .unwrap();
    }
    assert_eq!(guids(&app, &admin, show).await, ["imdb://tt0411008", "tvdb://73739"]);
    assert_eq!(guids(&app, &admin, album).await, ["mbid://b8048f24-c026-3398-b23a-b5e50716cbc7"]);
    assert_eq!(guids(&app, &admin, artist).await, ["mbid://a74b1b7f-71a5-4011-9441-d0b5e4122711"]);
    // Found by them, as Overseerr and Kometa look shows up.
    let found = app.plex_json(&format!("/library/sections/{tv}/all?guid=tvdb://73739"), &admin).await;
    assert_eq!(plex_titles(&found), ["Show"]);
    let found = app.plex_json(&format!("/library/sections/{music}/all?type=9&guid=mbid://nothing"), &admin).await;
    assert!(plex_titles(&found).is_empty());
}

#[tokio::test]
async fn intro_and_credits_markers_on_request() {
    let (app, admin, movies, ..) = world().await;
    let alien = app.ids(movies, &admin).await["Alien"];
    let file: i64 = sqlx::query_scalar("SELECT id FROM media_files WHERE item_id = ?")
        .bind(alien)
        .fetch_one(&app.state.db.read)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at)
         VALUES (?, 'intro', 30000, 90000, 'fingerprint', 0), (?, 'credits', 5000000, 5400000, 'chapter', 0)",
    )
    .bind(file)
    .bind(file)
    .execute(&app.state.db.write)
    .await
    .unwrap();
    let markers = |details: &Value| details["Metadata"][0]["Marker"].as_array().cloned().unwrap_or_default();

    let plain = app.plex_json(&format!("/library/metadata/{alien}"), &admin).await;
    assert!(markers(&plain).is_empty(), "only when asked for, as Plex does");
    let details = app.plex_json(&format!("/library/metadata/{alien}?includeMarkers=1"), &admin).await;
    let found = markers(&details);
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(found[0]["type"], json!("intro"));
    assert_eq!((found[0]["startTimeOffset"].as_i64(), found[0]["endTimeOffset"].as_i64()), (Some(30000), Some(90000)));
    assert_eq!(found[0]["final"], Value::Null);
    assert_eq!(found[1]["type"], json!("credits"));
    assert_eq!(found[1]["final"], Value::Null, "the file's length is unknown");
    assert_ne!(found[0]["id"], found[1]["id"]);

    // Credits running to the end of the file are the last: Plex apps offer
    // the next episode there. Credits a scene follows aren't.
    for (duration, last) in [(5_400_000, Some(1)), (5_410_000, Some(1)), (5_500_000, None)] {
        sqlx::query("UPDATE media_files SET duration_ms = ? WHERE id = ?")
            .bind(duration)
            .bind(file)
            .execute(&app.state.db.write)
            .await
            .unwrap();
        let details = app.plex_json(&format!("/library/metadata/{alien}?includeMarkers=1"), &admin).await;
        assert_eq!(markers(&details)[1]["final"].as_i64(), last, "{duration}");
    }
}

#[tokio::test]
async fn more_like_this_as_plex_clients_read_it() {
    let (app, admin, movies, ..) = world().await;
    let m = app.ids(movies, &admin).await;
    let alien = m["Alien"];

    let related = app.plex_json(&format!("/library/metadata/{alien}/related"), &admin).await;
    let hub = &related["Hub"][0];
    assert_eq!(
        (&hub["title"], &hub["hubIdentifier"], &hub["type"]),
        (&json!("More Like This"), &json!("movie.similar"), &json!("movie"))
    );
    let titles = plex_titles(hub);
    assert!(titles.contains(&"Brazil".to_owned()) && titles.contains(&"2001 A Space Odyssey".to_owned()), "{titles:?}");
    assert!(!titles.contains(&"Alien".to_owned()), "not the item itself");
    let similar = app.plex_json(&format!("/library/metadata/{alien}/similar"), &admin).await;
    assert_eq!(plex_titles(&similar), titles, "the same items as a list");

    // Hidden items have no neighbors either.
    let (kid, _) = app.user(&admin, "kid", json!({"max_age": 12})).await;
    let hidden = app.plex(Method::GET, &format!("/library/metadata/{alien}/related"), &kid, &[]).await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_administrators_refresh() {
    let (app, admin, movies, ..) = world().await;
    let (bob, _) = app.user(&admin, "bob", json!({})).await;
    let alien = app.ids(movies, &admin).await["Alien"];
    for uri in [
        format!("/library/sections/{movies}/refresh"),
        "/library/sections/all/refresh".to_owned(),
        format!("/library/metadata/{alien}/refresh"),
    ] {
        assert_eq!(app.plex(Method::PUT, &uri, &bob, &[]).await.status, StatusCode::FORBIDDEN, "{uri}");
        assert_eq!(app.plex(Method::PUT, &uri, &admin, &[]).await.status, StatusCode::OK, "{uri}");
    }
    app.wait_for_scans().await;
    let gone = app.plex(Method::PUT, "/library/sections/999/refresh", &admin, &[]).await;
    assert_eq!(gone.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn section_directories_and_filter_choices() {
    let (app, admin, movies, tv, music) = world().await;
    let section = app.plex_json(&format!("/library/sections/{movies}"), &admin).await;
    let keys: Vec<&str> = section["Directory"].as_array().unwrap().iter().map(|d| d["key"].as_str().unwrap()).collect();
    assert_eq!(keys, ["all", "recentlyAdded", "onDeck", "genre", "year", "decade", "search?type=1"]);
    let music_section = app.plex_json(&format!("/library/sections/{music}"), &admin).await;
    assert!(!directory_titles(&music_section).contains(&"On Deck".to_owned()), "music has no on deck");

    let genres = app.plex_json(&format!("/library/sections/{movies}/genre"), &admin).await;
    assert_eq!(directory_titles(&genres), ["Comedy", "Horror", "Science Fiction"]);
    let fast_key = genres["Directory"][2]["fastKey"].as_str().unwrap();
    assert_eq!(fast_key, format!("/library/sections/{movies}/all?type=1&genre=Science%20Fiction"));
    let by_genre = app.plex_json(&format!("{fast_key}&sort=titleSort"), &admin).await;
    assert_eq!(plex_titles(&by_genre), ["2001 A Space Odyssey", "Alien", "Brazil"]);
    let years = app.plex_json(&format!("/library/sections/{movies}/year"), &admin).await;
    assert_eq!(directory_titles(&years), ["1985", "1979", "1974", "1968"]);
    let decades = app.plex_json(&format!("/library/sections/{movies}/decade"), &admin).await;
    assert_eq!(directory_titles(&decades), ["1980", "1970", "1960"]);
    let ratings = app.plex_json(&format!("/library/sections/{movies}/contentRating"), &admin).await;
    assert_eq!(directory_titles(&ratings), ["G", "R"]);
    let studios = app.plex_json(&format!("/library/sections/{movies}/studio"), &admin).await;
    assert_eq!(directory_titles(&studios), ["Brandywine", "Embassy", "MGM"]);
    let unknown = app.plex(Method::GET, &format!("/library/sections/{movies}/mood"), &admin, &[]).await;
    assert_eq!(unknown.status, StatusCode::NOT_FOUND);

    // First letters of the sort titles; digits are "#".
    let letters = app.plex_json(&format!("/library/sections/{movies}/firstCharacter"), &admin).await;
    let counts: Vec<(String, i64)> = letters["Directory"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| (d["title"].as_str().unwrap().to_owned(), d["size"].as_i64().unwrap()))
        .collect();
    assert_eq!(counts, [("#".to_owned(), 1), ("A".to_owned(), 1), ("B".to_owned(), 1), ("Z".to_owned(), 1)]);

    // Shows by type, seasons by index, albums of music sections.
    let seasons = app.plex_json(&format!("/library/sections/{tv}/all?type=3"), &admin).await;
    assert_eq!(plex_titles(&seasons), ["Season 1", "Season 2"]);
    let show = app.ids(tv, &admin).await["Show"];
    let second = app.plex_json(&format!("/library/metadata/{show}/children?index=2"), &admin).await;
    assert_eq!(plex_titles(&second), ["Season 2"]);
    let albums = app.plex_json(&format!("/library/sections/{music}/albums"), &admin).await;
    assert_eq!(plex_titles(&albums), ["Record"]);
    let tracks = app.plex_json(&format!("/library/sections/{music}/all?type=10&sort=index"), &admin).await;
    assert_eq!(plex_titles(&tracks), ["First", "Second"]);
    assert_eq!(tracks["Metadata"][1]["grandparentTitle"], json!("Band"));
    assert_eq!(tracks["Metadata"][1]["parentIndex"], json!(1), "disc 1 when there is no disc number");
}

#[tokio::test]
async fn library_tools_connect_and_filter_as_kometa_does() {
    let (app, admin, movies, tv, _) = world().await;
    // `allowSync` says whether the token may change the libraries: Kometa
    // stops at a section without it, calling the token read-only.
    let sync = |sections: &Value| -> Vec<Option<bool>> {
        sections["Directory"].as_array().unwrap().iter().map(|d| d["allowSync"].as_bool()).collect()
    };
    assert_eq!(sync(&app.plex_json("/library/sections", &admin).await), [Some(true); 3]);
    let watching = app.compatibility_token(&admin, "play activity").await;
    assert_eq!(sync(&app.plex_json("/library/sections", &watching).await), [Some(false); 3]);

    // A library's settings: none to list, and none to change.
    let prefs = app.plex_json(&format!("/library/sections/{movies}/prefs"), &watching).await;
    assert_eq!(prefs["size"], json!(0));
    let change = format!("/library/sections/{movies}/prefs?enableCinemaTrailers=0");
    assert_eq!(app.plex(Method::PUT, &change, &admin, &[]).await.status, StatusCode::FORBIDDEN);
    let elsewhere = app.plex(Method::GET, "/library/sections/999/prefs", &admin, &[]).await;
    assert_eq!(elsewhere.status, StatusCode::NOT_FOUND);

    // Kometa's queries: groups joined by `or`, and operators in the key.
    let listed = |query: &str| {
        let app = &app;
        let admin = &admin;
        let uri = format!("/library/sections/{movies}/all?{query}&sort=titleSort");
        async move { plex_titles(&app.plex_json(&uri, admin).await) }
    };
    assert_eq!(listed("push=1&genre=Horror&or=1&genre=Comedy&pop=1").await, ["Alien", "Brazil"]);
    assert_eq!(listed("push=1&genre=Horror&or=1&genre=Comedy&pop=1&and=1&year%3E%3E=1980").await, ["Brazil"]);
    assert_eq!(listed("title%3D=Alien").await, ["Alien"]);
    assert_eq!(listed("title!%3D=Alien").await, ["2001 A Space Odyssey", "Brazil", "Zardoz"]);
    assert_eq!(listed("year%3E=1979").await, ["Alien", "Brazil"]);
    assert_eq!(listed("year%3C=1974").await, ["2001 A Space Odyssey", "Zardoz"]);

    // A filter Pley can't apply is refused, never taken for everything.
    for (section, query) in [(movies, "hdr=1"), (movies, "editionTitle=Final"), (tv, "episode.title=Pilot")] {
        let refused = app.plex(Method::GET, &format!("/library/sections/{section}/all?{query}"), &admin, &[]).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{query}");
        assert!(refused.text().contains("Pley can't filter by"), "{}", refused.text());
    }
    // And a smart collection isn't made of one.
    let uri = format!("server://x/com.plexapp.plugins.library/library/sections/{movies}/all?type=1&hdr=1");
    let made = app
        .plex(
            Method::POST,
            &format!("/library/collections?type=1&title=HDR&smart=1&sectionId={movies}&uri={}", common::encode(&uri)),
            &admin,
            &[],
        )
        .await;
    assert_eq!(made.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn sections_and_hubs_follow_the_library_order() {
    let (app, admin, movies, tv, music) = world().await;
    let order = app.put("/api/libraries/order", &admin, json!({"ids": [tv, music, movies]})).await;
    assert_eq!(order.status, StatusCode::OK, "{:?}", order.body);
    let (kid, _) = app.user(&admin, "kid", json!({"all_libraries": false, "library_ids": [movies, tv]})).await;

    // Everyone sees the sections in that order, users only theirs.
    for (token, wanted) in [(&admin, vec!["TV", "Music", "Movies"]), (&kid, vec!["TV", "Movies"])] {
        let sections = app.plex_json("/library/sections", token).await;
        assert_eq!(directory_titles(&sections), wanted);
        let providers = app.plex_json("/media/providers", token).await;
        assert_eq!(directory_titles(&providers["MediaProvider"][0]["Feature"][0]), wanted);
        // Home keeps the order administrators give its rows.
        let hubs = app.plex_json("/hubs", token).await;
        let home: Vec<&str> = ["Movies", "TV", "Music"].into_iter().filter(|name| wanted.contains(name)).collect();
        let rows: Vec<String> = home.iter().map(|name| format!("Recently Added in {name}")).collect();
        assert_eq!(titles(&hubs["Hub"]), rows);
    }
}

#[tokio::test]
async fn watch_state_reports() {
    let (app, admin, movies, tv, _) = world().await;
    let alien = app.ids(movies, &admin).await["Alien"];
    let show = app.ids(tv, &admin).await["Show"];
    let scrobble = |key: i64, action: &str| format!("/:/{action}?key={key}&identifier=com.plexapp.plugins.library");

    // Played and unplayed work on whole shows.
    assert_eq!(app.plex(Method::GET, &scrobble(show, "scrobble"), &admin, &[]).await.status, StatusCode::OK);
    let detail = app.plex_json(&format!("/library/metadata/{show}"), &admin).await;
    assert_eq!(
        (detail["Metadata"][0]["viewedLeafCount"].clone(), detail["Metadata"][0]["leafCount"].clone()),
        (json!(3), json!(3))
    );
    app.plex(Method::GET, &scrobble(show, "unscrobble"), &admin, &[]).await;
    let detail = app.plex_json(&format!("/library/metadata/{show}"), &admin).await;
    assert_eq!(detail["Metadata"][0]["viewedLeafCount"], json!(0));

    // Progress reports record the position, from `key` paths too.
    let progress = format!("/:/progress?key=/library/metadata/{alien}&time=125000&state=paused");
    assert_eq!(app.plex(Method::GET, &progress, &admin, &[]).await.status, StatusCode::OK);
    assert_eq!(app.get(&format!("/api/items/{alien}"), &admin).await.body["user_state"]["position_ms"], json!(125_000));
    let negative = format!("/:/timeline?ratingKey={alien}&time=-5&state=playing");
    app.plex(Method::GET, &negative, &admin, &[("x-plex-client-identifier", "tv")]).await;
    assert_eq!(app.get(&format!("/api/items/{alien}"), &admin).await.body["user_state"]["position_ms"], json!(0));
    // Containers can't report progress.
    let show_progress = format!("/:/timeline?ratingKey={show}&time=1000&state=playing");
    assert_eq!(app.plex(Method::GET, &show_progress, &admin, &[]).await.status, StatusCode::BAD_REQUEST);

    // A player that only ever says "stopped" never becomes a session.
    let sessions = || async { app.get("/api/activity", &admin).await.body["sessions"].as_array().unwrap().len() };
    let before = sessions().await;
    let stopped = format!("/:/timeline?ratingKey={alien}&time=1000&state=stopped");
    app.plex(Method::GET, &stopped, &admin, &[("x-plex-client-identifier", "ghost")]).await;
    assert_eq!(sessions().await, before);

    // Ratings: 0-10, negative clears, anything else is refused.
    let rate = |value: &str| format!("/:/rate?key={alien}&identifier=com.plexapp.plugins.library&rating={value}");
    assert_eq!(app.plex(Method::GET, &rate("11"), &admin, &[]).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.plex(Method::GET, &rate("good"), &admin, &[]).await.status, StatusCode::BAD_REQUEST);
    assert_eq!(app.plex(Method::GET, &rate("7.6"), &admin, &[]).await.status, StatusCode::OK);
    assert_eq!(app.get(&format!("/api/items/{alien}"), &admin).await.body["user_state"]["rating"], json!(8.0));
}

#[tokio::test]
async fn hubs_and_on_deck() {
    let (app, admin, movies, tv, music) = world().await;
    let show = app.ids(tv, &admin).await["Show"];
    let seasons = app.children(show, &admin).await;
    let first = app.children(seasons["Season 1"], &admin).await;
    let finished = json!({"position_ms": 95_000, "duration_ms": 100_000});
    app.post(&format!("/api/items/{}/progress", first["Episode 1"]), &admin, finished).await;

    // The show knows what comes next.
    let detail = app.plex_json(&format!("/library/metadata/{show}?includeOnDeck=1"), &admin).await;
    assert_eq!(detail["Metadata"][0]["OnDeck"][0]["Metadata"][0]["title"], json!("Episode 2"));
    let continuing = app.plex_json("/hubs/continueWatching/items", &admin).await;
    assert_eq!(plex_titles(&continuing), ["Episode 2"]);

    // Section hubs: what has content, music without continue watching.
    let identifiers = |hubs: &Value| -> Vec<String> {
        hubs["Hub"].as_array().unwrap().iter().map(|h| h["hubIdentifier"].as_str().unwrap().to_owned()).collect()
    };
    assert_eq!(
        identifiers(&app.plex_json(&format!("/hubs/sections/{tv}"), &admin).await),
        ["tv.inprogress", "tv.recentlyadded"]
    );
    assert_eq!(identifiers(&app.plex_json(&format!("/hubs/sections/{music}"), &admin).await), ["music.recentlyadded"]);
    let counted = app.plex_json(&format!("/hubs/sections/{movies}?count=2"), &admin).await;
    assert_eq!(counted["Hub"][0]["size"], json!(2));
    // TV's Recently Added opens its shows, as the hub holds them and Plex's
    // does; the section's own list is of episodes.
    let key = |hubs: &Value, identifier: &str| -> Value {
        hubs["Hub"].as_array().unwrap().iter().find(|h| h["hubIdentifier"] == identifier).unwrap()["key"].clone()
    };
    let tv_hubs = app.plex_json(&format!("/hubs/sections/{tv}"), &admin).await;
    assert_eq!(key(&tv_hubs, "tv.recentlyadded"), json!(format!("/hubs/home/recentlyAdded?type=2&sectionID={tv}")));
    let movie_hubs = app.plex_json(&format!("/hubs/sections/{movies}"), &admin).await;
    assert_eq!(key(&movie_hubs, "movie.recentlyadded"), json!(format!("/library/sections/{movies}/recentlyAdded")));
    let home = app.plex_json("/hubs", &admin).await;
    assert_eq!(key(&home, "home.television.recent"), json!(format!("/hubs/home/recentlyAdded?type=2&sectionID={tv}")));
    // A music section's are its albums.
    let albums = app.plex_json(&format!("/library/sections/{music}/recentlyAdded"), &admin).await;
    let types: Vec<&Value> = albums["Metadata"].as_array().unwrap().iter().map(|m| &m["type"]).collect();
    assert!(!types.is_empty() && types.iter().all(|t| **t == json!("album")), "{types:?}");
    assert_eq!(albums["viewGroup"], json!("album"));

    // Home hubs, narrowed to some sections or hubs.
    let home = app.plex_json(&format!("/hubs?contentDirectoryID={music}"), &admin).await;
    assert_eq!(identifiers(&home), ["home.music.recent"]);
    let only = app.plex_json("/hubs?identifier=home.continue", &admin).await;
    assert_eq!(identifiers(&only), ["home.continue"]);
    let recent = app.plex_json(&format!("/hubs/home/recentlyAdded?type=1&sectionID={movies}"), &admin).await;
    assert_eq!(recent["size"], json!(4));
}

#[tokio::test]
async fn sidecar_subtitles_are_served_as_they_are() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Alien (1979)/Alien (1979).mkv", 1024);
    let srt = "1\n00:00:01,000 --> 00:00:02,000\nHello\n";
    std::fs::write(app.media.path().join("movies/Alien (1979)/Alien (1979).en.srt"), srt).unwrap();
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    let alien = app.ids(movies, &admin).await["Alien"];
    let file = app.file_of(alien).await;

    let detail = app.plex_json(&format!("/library/metadata/{alien}"), &admin).await;
    let streams = detail["Metadata"][0]["Media"][0]["Part"][0]["Stream"].as_array().unwrap().clone();
    let subtitle = streams.iter().find(|s| s["streamType"] == 3).expect("the sidecar is listed");
    assert_eq!(subtitle["id"], json!(file * 10_000 + 1000));
    let key = subtitle["key"].as_str().unwrap();
    let served = app.plex(Method::GET, key, &admin, &[]).await;
    assert_eq!(served.status, StatusCode::OK);
    assert_eq!(served.text(), srt);
    // Ids of other files' streams don't reach this one.
    let elsewhere =
        app.plex(Method::GET, &format!("/library/streams/{}", (file + 1) * 10_000 + 1000), &admin, &[]).await;
    assert_eq!(elsewhere.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn recently_added_dates_seasons_by_their_own_and_shows_by_their_newest_episode() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Alien (1979)/Alien (1979).mkv", 1024);
    app.media_file("tv/Show (2010)/Season 01/Show - S01E01 - Pilot.mkv", 1024);
    app.media_file("tv/Show (2010)/Season 01/Show - S01E02 - Second.mkv", 1024);
    app.media_file("tv/Show (2010)/Season 02/Show - S02E01 - Return.mkv", 1024);
    app.library(&admin, "Movies", "movies", "movies").await;
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    // The show came first, the film after it, then its second season, then
    // the first season's second episode, the newest of all.
    let db = &app.state.db.write;
    sqlx::query("UPDATE items SET added_at = CASE WHEN kind = 'movie' THEN 2000 ELSE 1000 END")
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE items SET added_at = 2500 WHERE title = 'Return' OR (kind = 'season' AND idx = 2)")
        .execute(db)
        .await
        .unwrap();
    sqlx::query("UPDATE items SET added_at = 3000 WHERE title = 'Second'").execute(db).await.unwrap();
    let show = app.ids(tv, &admin).await["Show"];

    // Everything new on the server has a TV library's new episodes by their
    // seasons, newest first by when each season was added, as Plex has them:
    // the first season's new episode doesn't bring it back up.
    let recent = app.plex_json("/library/recentlyAdded", &admin).await;
    let rows = recent["Metadata"].as_array().unwrap();
    let seen: Vec<_> =
        rows.iter().map(|m| (m["type"].clone(), m["parentTitle"].clone(), m["addedAt"].clone())).collect();
    assert_eq!(
        seen,
        [
            (json!("season"), json!("Show"), json!(2500)),
            (json!("movie"), Value::Null, json!(2000)),
            (json!("season"), json!("Show"), json!(1000)),
        ]
    );
    assert_eq!(rows[0]["index"], json!(2));
    assert_eq!(rows[0]["parentRatingKey"], json!(show.to_string()));
    let season = rows[0]["ratingKey"].as_str().unwrap();
    assert_eq!(rows[0]["key"], json!(format!("/library/metadata/{season}/children")));
    assert_eq!(recent["mixedParents"], json!(true));
    // The hub's seasons go by their own dates too.
    let seasons = app.plex_json(&format!("/hubs/home/recentlyAdded?type=3&sectionID={tv}"), &admin).await;
    let dates: Vec<&Value> = seasons["Metadata"].as_array().unwrap().iter().map(|m| &m["addedAt"]).collect();
    assert_eq!(dates, [&json!(2500), &json!(1000)]);

    // The home hub has shows, which carry their newest episode's addedAt
    // there, as Plex's do; the show itself keeps its own.
    for uri in ["/hubs/home/recentlyAdded".to_owned(), format!("/hubs/home/recentlyAdded?type=2&sectionID={tv}")] {
        let hub = app.plex_json(&uri, &admin).await;
        let first = &hub["Metadata"][0];
        assert_eq!((&first["title"], &first["addedAt"]), (&json!("Show"), &json!(3000)), "{uri}");
    }
    assert_eq!(plex_titles(&app.plex_json("/hubs/home/recentlyAdded", &admin).await), ["Show", "Alien"]);
    let own = app.plex_json(&format!("/library/metadata/{show}"), &admin).await;
    assert_eq!(own["Metadata"][0]["addedAt"], json!(1000));
}

#[tokio::test]
async fn recently_added_shows_are_those_with_the_newest_episodes() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    // More shows than the hub lists; the first one added gets an episode last.
    for n in 0..51 {
        app.media_file(&format!("tv/Show {n:02} (2010)/Season 01/Show {n:02} - S01E01 - Pilot.mkv"), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    let db = &app.state.db.write;
    sqlx::query("UPDATE items SET added_at = CASE WHEN title = 'Show 00' THEN 1000 ELSE 2000 END")
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE items SET added_at = 3000
         WHERE kind = 'episode' AND grandparent_id = (SELECT id FROM items WHERE title = 'Show 00')",
    )
    .execute(db)
    .await
    .unwrap();
    let hub = app.plex_json(&format!("/hubs/home/recentlyAdded?type=2&sectionID={tv}"), &admin).await;
    let titles = plex_titles(&hub);
    assert_eq!((titles.len(), titles.first().map(String::as_str)), (50, Some("Show 00")));
}

#[tokio::test]
async fn a_tv_sections_recently_added_lists_its_newest_episodes() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    for n in 1..=3 {
        app.media_file(&format!("tv/Old (2001)/Season 01/Old - S01E0{n} - Old {n}.mkv"), 1024);
        app.media_file(&format!("tv/New (2020)/Season 02/New - S02E0{n} - New {n}.mkv"), 1024);
    }
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    // Old's last episode came after all of New's.
    let db = &app.state.db.write;
    for (title, added) in [("Old 1", 1001), ("Old 2", 1002), ("New 1", 5001), ("New 2", 5002), ("New 3", 5003)] {
        sqlx::query("UPDATE items SET added_at = ? WHERE title = ?").bind(added).bind(title).execute(db).await.unwrap();
    }
    sqlx::query("UPDATE items SET added_at = 9000 WHERE title = 'Old 3'").execute(db).await.unwrap();

    let recent = app.plex_json(&format!("/library/sections/{tv}/recentlyAdded"), &admin).await;
    assert_eq!(plex_titles(&recent), ["Old 3", "New 3", "New 2", "New 1", "Old 2", "Old 1"]);
    assert_eq!((&recent["viewGroup"], &recent["mixedParents"]), (&json!("episode"), &json!(true)));
    let first = &recent["Metadata"][0];
    assert_eq!(first["type"], json!("episode"));
    assert_eq!(
        (&first["grandparentTitle"], &first["parentIndex"], &first["index"]),
        (&json!("Old"), &json!(1), &json!(3))
    );

    // Pages reach past the newest, with how many there are.
    let page = app
        .plex_json(
            &format!("/library/sections/{tv}/recentlyAdded?X-Plex-Container-Start=4&X-Plex-Container-Size=4"),
            &admin,
        )
        .await;
    assert_eq!(plex_titles(&page), ["Old 2", "Old 1"]);
    assert_eq!((&page["totalSize"], &page["offset"]), (&json!(6), &json!(4)));

    // Shows are there by asking for them, those with the newest episodes
    // first, as in Recently Added's hub.
    let shows = app.plex_json(&format!("/library/sections/{tv}/recentlyAdded?type=2"), &admin).await;
    assert_eq!(plex_titles(&shows), ["Old", "New"]);
    assert_eq!(shows["viewGroup"], json!("show"));
    // Dated by those episodes, as the hub dates them.
    let dates: Vec<&Value> = shows["Metadata"].as_array().unwrap().iter().map(|m| &m["addedAt"]).collect();
    assert_eq!(dates, [&json!(9000), &json!(5003)]);
    // A kind the section doesn't hold has nothing.
    let films = app.plex_json(&format!("/library/sections/{tv}/recentlyAdded?type=1"), &admin).await;
    assert_eq!(films["size"], json!(0));

    // Episodes of a show above someone's age limit aren't theirs.
    app.set_rating("Old", Some("R")).await;
    app.set_rating("New", Some("PG")).await;
    let (kid, _) = app.user(&admin, "kid", json!({"max_age": 12})).await;
    let theirs = app.plex_json(&format!("/library/sections/{tv}/recentlyAdded"), &kid).await;
    assert_eq!(plex_titles(&theirs), ["New 3", "New 2", "New 1"]);
    assert_eq!(theirs["totalSize"], json!(3));
}

#[tokio::test]
async fn a_movie_sections_recently_added_comes_by_pages() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Film (2001)/Film (2001).mkv", 1024);
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 60)
         INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
         SELECT ?, 'movie', 'movie:more:' || i, 'More ' || i, 'more ' || i, 7, 0 FROM n",
    )
    .bind(movies)
    .execute(&app.state.db.write)
    .await
    .unwrap();
    let uri = format!("/library/sections/{movies}/recentlyAdded");
    // Without a page, the newest 50, and how many there are.
    let newest = app.plex_json(&uri, &admin).await;
    assert_eq!(
        (&newest["size"], &newest["totalSize"], &newest["viewGroup"]),
        (&json!(50), &json!(61), &json!("movie"))
    );
    // Pages reach the oldest (Film, scanned now, is the newest; the others,
    // added in one second, go newest scanned first, not by title).
    let last = app.plex_json(&format!("{uri}?X-Plex-Container-Start=58&X-Plex-Container-Size=50"), &admin).await;
    assert_eq!(plex_titles(&last), ["More 3", "More 2", "More 1"]);
}

#[tokio::test]
async fn more_items_than_one_answer_carries_come_by_pages() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Film (2001)/Film (2001).mkv", 1024);
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    sqlx::query(
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 600)
         INSERT INTO items (library_id, kind, key, title, sort_title, added_at, updated_at)
         SELECT ?, 'movie', 'movie:more:' || i, 'More ' || i, 'more ' || i, 0, 0 FROM n",
    )
    .bind(movies)
    .execute(&app.state.db.write)
    .await
    .unwrap();
    let mut ids: Vec<i64> =
        sqlx::query_scalar("SELECT id FROM items WHERE kind = 'movie'").fetch_all(&app.state.db.read).await.unwrap();
    assert_eq!(ids.len(), 601);
    // Keys of nothing the user may see come first; they count for nothing.
    ids.splice(0..0, 1_000_000..1_000_200);
    let uri = format!("/library/metadata/{}", ids.iter().map(i64::to_string).collect::<Vec<_>>().join(","));
    let counts = |found: &Value| (found["size"].clone(), found["totalSize"].clone(), found["offset"].clone());
    // Without a page, as many as an answer carries, and how many there are.
    assert_eq!(counts(&app.plex_json(&uri, &admin).await), (json!(500), json!(601), json!(0)));
    // Pages as python-plexapi asks for them, of 100 or of more than 500.
    for size in [100, 1000] {
        let mut seen = std::collections::HashSet::new();
        for start in (0..=600).step_by(size) {
            let (start, size) = (start.to_string(), size.to_string());
            let headers = [("x-plex-container-start", start.as_str()), ("x-plex-container-size", size.as_str())];
            let found = app.plex(Method::GET, &uri, &admin, &headers).await;
            assert_eq!(found.status, StatusCode::OK, "{}", found.text());
            assert_eq!(found.body["MediaContainer"]["totalSize"], json!(601));
            seen.extend(plex_titles(&found.body["MediaContainer"]));
        }
        assert_eq!(seen.len(), 601, "pages of {size}");
    }
    // A page past the end is empty, and too many keys are refused.
    let past = app.plex(Method::GET, &uri, &admin, &[("x-plex-container-start", "700")]).await;
    assert_eq!(counts(&past.body["MediaContainer"]), (json!(0), json!(601), json!(601)));
    let many = format!("/library/metadata/{}", (1..=5001).map(|i| i.to_string()).collect::<Vec<_>>().join(","));
    assert_eq!(app.plex(Method::GET, &many, &admin, &[]).await.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn last_episode_date_added_sorts_shows_by_their_newest_episode() {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    app.media_file("movies/Film (2001)/Film (2001).mkv", 1024);
    app.media_file("tv/Old (2010)/Season 01/Old - S01E01 - Pilot.mkv", 1024);
    app.media_file("tv/New (2012)/Season 01/New - S01E01 - Pilot.mkv", 1024);
    app.library(&admin, "Movies", "movies", "movies").await;
    let tv = app.library(&admin, "TV", "shows", "tv").await;
    // The old show came first and got an episode last; the film came
    // between the new show and that episode.
    let db = &app.state.db.write;
    sqlx::query("UPDATE items SET added_at = CASE title WHEN 'Old' THEN 1000 WHEN 'Film' THEN 2500 ELSE 2000 END")
        .execute(db)
        .await
        .unwrap();
    sqlx::query(
        "UPDATE items SET added_at = 3000
         WHERE kind = 'episode' AND grandparent_id = (SELECT id FROM items WHERE title = 'Old')",
    )
    .execute(db)
    .await
    .unwrap();
    let (app, admin) = (&app, admin.as_str());
    let titles = |uri: String| async move { plex_titles(&app.plex_json(&uri, admin).await) };
    let section = format!("/library/sections/{tv}/all?type=2");
    assert_eq!(titles(format!("{section}&sort=episode.addedAt:desc")).await, ["Old", "New"]);
    assert_eq!(titles(format!("{section}&sort=episode.addedAt")).await, ["New", "Old"]);
    // Date Added stays the show's own.
    assert_eq!(titles(format!("{section}&sort=addedAt:desc")).await, ["New", "Old"]);
    // Merged across libraries, a film by its own date.
    assert_eq!(titles("/library/all?sort=episode.addedAt:desc".into()).await, ["Old", "Film", "New"]);
    assert_eq!(titles("/library/all?sort=addedAt:desc".into()).await, ["Film", "New", "Old"]);
}

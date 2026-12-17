//! Collections and playlists through the Plex-compatible API
//! (docs/COMPATIBILITY.md), as python-plexapi (and so Kometa) reaches them:
//! by `ratingKey`s of their own under `/library/metadata/{key}`.

use crate::common;

use axum::http::{Method, StatusCode};
use serde_json::{Value, json};

use common::{TestApp, encode, plex_titles};

struct World {
    app: TestApp,
    admin: String,
    movies: i64,
    alien: i64,
    brazil: i64,
}

async fn world() -> World {
    let app = TestApp::new().await;
    let admin = app.setup_admin().await;
    for name in ["Alien (1979)", "Brazil (1985)", "Casablanca (1942)"] {
        app.media_file(&format!("movies/{name}.mkv"), 1024);
    }
    let movies = app.library(&admin, "Movies", "movies", "movies").await;
    let ids = app.ids(movies, &admin).await;
    World { alien: ids["Alien"], brazil: ids["Brazil"], app, admin, movies }
}

fn items(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    encode(&format!("server://m/com.plexapp.plugins.library/library/metadata/{}", ids.join(",")))
}

impl World {
    async fn send(&self, method: Method, uri: &str) -> common::Reply {
        self.app.plex(method, uri, &self.admin, &[]).await
    }

    /// A collection of `ids` made as python-plexapi makes one: its `ratingKey`.
    async fn collection(&self, title: &str, ids: &[i64]) -> i64 {
        let uri = format!(
            "/library/collections?type=1&title={}&smart=0&sectionId={}&uri={}",
            encode(title),
            self.movies,
            items(ids)
        );
        let made = self.send(Method::POST, &uri).await;
        assert_eq!(made.status, StatusCode::OK, "{}", made.text());
        key(&made.body["MediaContainer"]["Metadata"][0])
    }

    /// Titles of what `path` lists.
    async fn titles(&self, path: &str) -> Vec<String> {
        plex_titles(&self.app.plex_json(path, &self.admin).await)
    }

    /// The collection with `key`, as `/library/collections/{key}` lists it.
    async fn details(&self, path: &str) -> Value {
        self.app.plex_json(path, &self.admin).await["Metadata"][0].clone()
    }
}

fn tags(node: &Value, element: &str) -> Vec<String> {
    node[element]
        .as_array()
        .map(|t| t.iter().map(|t| t["tag"].as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

fn directory_titles(container: &Value) -> Vec<String> {
    container["Directory"]
        .as_array()
        .map(|d| d.iter().map(|d| d["title"].as_str().unwrap().to_owned()).collect())
        .unwrap_or_default()
}

fn key(node: &Value) -> i64 {
    node["ratingKey"].as_str().unwrap().parse().unwrap()
}

fn png() -> Vec<u8> {
    let mut png = Vec::new();
    image::RgbImage::from_pixel(40, 60, image::Rgb([30, 120, 30]))
        .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
        .unwrap();
    png
}

#[tokio::test]
async fn items_added_to_a_collection_or_playlist_are_taken_whole_or_refused() {
    let w = world().await;
    let collection = w.collection("Mine", &[w.alien]).await;
    let made = w.send(Method::POST, &format!("/playlists?type=video&title=Tonight&uri={}", items(&[w.alien]))).await;
    let playlist = key(&made.body["MediaContainer"]["Metadata"][0]);
    let not_a_number =
        encode(&format!("server://m/com.plexapp.plugins.library/library/metadata/{},x,{}", w.brazil, w.alien));
    let too_many = items(&(1..=5001).collect::<Vec<i64>>());
    for uri in [not_a_number, too_many] {
        for (method, path) in [
            (Method::POST, format!("/library/collections?type=1&title=New&smart=0&sectionId={}&uri={uri}", w.movies)),
            (Method::PUT, format!("/library/collections/{collection}/items?uri={uri}")),
            (Method::POST, format!("/playlists?type=video&title=New&uri={uri}")),
            (Method::PUT, format!("/playlists/{playlist}/items?uri={uri}")),
        ] {
            let refused = w.send(method, &path).await;
            assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{}", refused.text());
        }
    }
    // Nothing of them was added, nor made empty.
    assert_eq!(w.titles(&format!("/library/metadata/{collection}/children")).await, ["Alien"]);
    assert_eq!(w.titles(&format!("/playlists/{playlist}/items")).await, ["Alien"]);
    let db = &w.app.state.db.read;
    let lists: (i64, i64) = sqlx::query_as(
        "SELECT (SELECT COUNT(*) FROM collections WHERE builtin IS NULL), (SELECT COUNT(*) FROM playlists)",
    )
    .fetch_one(db)
    .await
    .unwrap();
    assert_eq!(lists, (1, 1));
    // As many as a playlist holds are taken (ids of no item add nothing).
    let most = items(&[w.brazil].into_iter().chain(100_000..104_999).collect::<Vec<i64>>());
    let added = w.send(Method::PUT, &format!("/library/collections/{collection}/items?uri={most}")).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text());
    assert_eq!(w.titles(&format!("/library/metadata/{collection}/children")).await, ["Alien", "Brazil"]);
}

#[tokio::test]
async fn collections_and_playlists_have_keys_of_their_own() {
    let w = world().await;
    let collection = w.collection("Two Films", &[w.alien, w.brazil]).await;
    let id: i64 = sqlx::query_scalar("SELECT id FROM collections WHERE builtin IS NULL")
        .fetch_one(&w.app.state.db.read)
        .await
        .unwrap();
    assert_eq!(collection, 1_000_000_000 + id);
    assert!(collection > w.alien.max(w.brazil), "not an item's id");

    // Fetched by its key, as python-plexapi's fetchItem() does: the collection, not a film.
    let fetched = w.details(&format!("/library/metadata/{collection}")).await;
    assert_eq!((&fetched["type"], &fetched["title"]), (&json!("collection"), &json!("Two Films")));
    assert_eq!(fetched["key"], json!(format!("/library/collections/{collection}/children")));
    let children = w.app.plex_json(&format!("/library/metadata/{collection}/children"), &w.admin).await;
    assert_eq!(plex_titles(&children), ["Alien", "Brazil"]);
    // Its id as this API gave it before still names it where collections are named.
    assert_eq!(w.details(&format!("/library/collections/{id}")).await["title"], json!("Two Films"));

    // Its poster goes onto the collection, not onto the item that has its id.
    let uploaded =
        w.app.plex_upload(Method::POST, &format!("/library/metadata/{collection}/posters"), &w.admin, png()).await;
    assert_eq!(uploaded.status, StatusCode::OK, "{}", uploaded.text());
    let own: Option<String> = sqlx::query_scalar("SELECT custom_poster FROM collections WHERE builtin IS NULL")
        .fetch_one(&w.app.state.db.read)
        .await
        .unwrap();
    assert!(own.is_some());
    let untouched: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM item_overrides").fetch_one(&w.app.state.db.read).await.unwrap();
    assert_eq!(untouched, 0, "no item was given the picture");
    let thumb = w.send(Method::GET, &format!("/library/metadata/{collection}/thumb")).await;
    assert_eq!(thumb.status, StatusCode::OK);
    let refreshed = w.send(Method::PUT, &format!("/library/metadata/{collection}/refresh")).await;
    assert_eq!(refreshed.status, StatusCode::OK);
    // Its summary, edited by its key.
    let edited =
        w.send(Method::PUT, &format!("/library/metadata/{collection}?summary.value=Both&summary.locked=1")).await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    assert_eq!(w.details(&format!("/library/collections/{collection}")).await["summary"], json!("Both"));

    // A playlist: a key of its own too, and no picture of its own to upload.
    let made = w.send(Method::POST, &format!("/playlists?type=video&title=Tonight&uri={}", items(&[w.alien]))).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.text());
    let playlist = key(&made.body["MediaContainer"]["Metadata"][0]);
    assert!(playlist > 2_000_000_000);
    let fetched = w.details(&format!("/library/metadata/{playlist}")).await;
    assert_eq!((&fetched["type"], &fetched["title"]), (&json!("playlist"), &json!("Tonight")));
    let entries = w.app.plex_json(&format!("/playlists/{playlist}/items"), &w.admin).await;
    assert_eq!(plex_titles(&entries), ["Alien"]);
    let upload =
        w.app.plex_upload(Method::POST, &format!("/library/metadata/{playlist}/posters"), &w.admin, png()).await;
    assert_eq!(upload.status, StatusCode::BAD_REQUEST, "{}", upload.text());
    let queue = w.send(Method::POST, &format!("/playQueues?type=video&playlistID={playlist}")).await;
    assert_eq!(plex_titles(&queue.body["MediaContainer"]), ["Alien"]);
    let from_collection = format!(
        "/playQueues?type=video&uri={}",
        encode(&format!("server://m/com.plexapp.plugins.library/library/collections/{collection}"))
    );
    let queue = w.send(Method::POST, &from_collection).await;
    assert_eq!(queue.status, StatusCode::OK, "{}", queue.text());
    assert_eq!(plex_titles(&queue.body["MediaContainer"]), ["Alien", "Brazil"]);

    // Both in one request, beside an item.
    let several = w.app.plex_json(&format!("/library/metadata/{},{collection},{playlist}", w.alien), &w.admin).await;
    assert_eq!(plex_titles(&several), ["Alien", "Two Films", "Tonight"]);

    // Only a token that may manage changes a collection.
    let play = w.app.compatibility_token(&w.admin, "play").await;
    let upload =
        w.app.plex_upload(Method::POST, &format!("/library/metadata/{collection}/posters"), &play, png()).await;
    assert_eq!(upload.status, StatusCode::FORBIDDEN);
    let refresh = w.app.plex(Method::PUT, &format!("/library/metadata/{collection}/refresh"), &play, &[]).await;
    assert_eq!(refresh.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn collections_keep_labels_and_are_found_by_them() {
    let w = world().await;
    let made = w.collection("Made By Kometa", &[w.alien]).await;
    let other = w.collection("Kept By Hand", &[w.brazil]).await;
    let section = format!("/library/sections/{}/all", w.movies);

    // As python-plexapi's addLabel() sends it: the current labels and the new one.
    let labelled = format!("{section}?type=18&id={made}&label[0].tag.tag=Kometa&label[1].tag.tag=Space&label.locked=1");
    assert_eq!(w.send(Method::PUT, &labelled).await.status, StatusCode::OK);
    assert_eq!(tags(&w.details(&format!("/library/collections/{made}")).await, "Label"), ["Kometa", "Space"]);
    let listed = w.app.plex_json(&format!("{section}?type=18"), &w.admin).await;
    let listed: Vec<Vec<String>> = listed["Metadata"].as_array().unwrap().iter().map(|c| tags(c, "Label")).collect();
    assert_eq!(listed, [vec![], vec!["Kometa".to_owned(), "Space".to_owned()]], "Kept By Hand, then Made By Kometa");

    // Found by label, as Kometa finds the collections it made.
    let found = w.app.plex_json(&format!("{section}?type=18&label=kometa"), &w.admin).await;
    assert_eq!(plex_titles(&found), ["Made By Kometa"]);
    let found = w.app.plex_json(&format!("{section}?type=18&label!=Kometa"), &w.admin).await;
    assert_eq!(plex_titles(&found), ["Kept By Hand"]);
    let none = w.app.plex_json(&format!("{section}?type=18&label=Elsewhere"), &w.admin).await;
    assert_eq!(none["size"], json!(0));
    // And by title, as python-plexapi's collection() searches.
    let found = w.app.plex_json(&format!("{section}?includeGuids=1&title=by%20hand&type=18"), &w.admin).await;
    assert_eq!(plex_titles(&found), ["Kept By Hand"]);
    let sorted = format!("/library/sections/{}/collections?sort=titleSort:desc", w.movies);
    assert_eq!(plex_titles(&w.app.plex_json(&sorted, &w.admin).await), ["Made By Kometa", "Kept By Hand"]);
    // A filter that can't be applied lists nothing.
    for unknown in ["genre=Horror", "label%3E=Kometa", "push=1&label=Kometa&or=1&label=Space&pop=1"] {
        let refused = w.send(Method::GET, &format!("{section}?type=18&{unknown}")).await;
        assert_eq!(refused.status, StatusCode::BAD_REQUEST, "{unknown}: {}", refused.text());
    }

    // The section's label choices name collections' labels too.
    let choices = w.app.plex_json(&format!("/library/sections/{}/label?type=1", w.movies), &w.admin).await;
    assert_eq!(directory_titles(&choices), ["Kometa", "Space"]);
    let choices = w.app.plex_json(&format!("/library/sections/{}/label?type=18", w.movies), &w.admin).await;
    assert_eq!(directory_titles(&choices), ["Kometa", "Space"]);
    assert_eq!(choices["Directory"][0]["fastKey"], json!(format!("{section}?type=18&label=Kometa")));

    // Removed as python-plexapi sends it, names percent-encoded once more.
    let removed = format!("{section}?type=18&id={made}&label[].tag.tag-=Space&label.locked=1");
    assert_eq!(w.send(Method::PUT, &removed).await.status, StatusCode::OK);
    assert_eq!(tags(&w.details(&format!("/library/metadata/{made}")).await, "Label"), ["Kometa"]);
    assert_eq!(tags(&w.details(&format!("/library/metadata/{other}")).await, "Label"), Vec::<String>::new());

    let play = w.app.compatibility_token(&w.admin, "play").await;
    assert_eq!(w.app.plex(Method::PUT, &labelled, &play, &[]).await.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn collection_items_move_and_what_pley_lacks_says_so() {
    let w = world().await;
    let casablanca = w.app.ids(w.movies, &w.admin).await["Casablanca"];
    let collection = w.collection("Three", &[w.alien, w.brazil, casablanca]).await;
    let children = format!("/library/collections/{collection}/children");
    assert_eq!(w.titles(&children).await, ["Casablanca", "Alien", "Brazil"]);

    // python-plexapi's moveItem(): from the order shown, kept as a custom one.
    let first = format!("/library/collections/{collection}/items/{}/move", w.brazil);
    assert_eq!(w.send(Method::PUT, &first).await.status, StatusCode::OK);
    assert_eq!(w.titles(&children).await, ["Brazil", "Casablanca", "Alien"]);
    let after = format!("/library/collections/{collection}/items/{}/move?after={casablanca}", w.alien);
    assert_eq!(w.send(Method::PUT, &after).await.status, StatusCode::OK);
    assert_eq!(w.titles(&children).await, ["Brazil", "Casablanca", "Alien"]);
    let after = format!("/library/collections/{collection}/items/{casablanca}/move?after={}", w.alien);
    assert_eq!(w.send(Method::PUT, &after).await.status, StatusCode::OK);
    assert_eq!(w.titles(&children).await, ["Brazil", "Alien", "Casablanca"]);
    assert_eq!(w.details(&format!("/library/collections/{collection}")).await["collectionSort"], json!(2));
    let stranger = format!("/library/collections/{collection}/items/{}/move?after=999999", w.alien);
    assert_eq!(w.send(Method::PUT, &stranger).await.status, StatusCode::NOT_FOUND);

    // A refresh changes nothing and says it's done, as Kometa asks after a failed upload.
    let refresh = format!("/library/collections/{collection}/refresh");
    assert_eq!(w.send(Method::PUT, &refresh).await.status, StatusCode::OK);

    // Theme music, logos and square art: none kept, none taken.
    for key in [w.alien, collection] {
        for list in ["themes", "clearLogos", "squareArts"] {
            assert_eq!(w.app.plex_json(&format!("/library/metadata/{key}/{list}"), &w.admin).await["size"], json!(0));
            let upload =
                w.app.plex_upload(Method::POST, &format!("/library/metadata/{key}/{list}"), &w.admin, png()).await;
            assert_eq!(upload.status, StatusCode::BAD_REQUEST, "{list}: {}", upload.text());
        }
        let chosen =
            format!("/library/metadata/{key}/clearLogo?url=https%3A%2F%2Fimage.tmdb.org%2Ft%2Fp%2Foriginal%2Fx.png");
        assert_eq!(w.send(Method::PUT, &chosen).await.status, StatusCode::BAD_REQUEST);
    }

    // Hubs: Kometa reads a collection's promotions (none yet) and sets them.
    let manage = format!("/hubs/sections/{}/manage", w.movies);
    let hubs = w.app.plex_json(&format!("{manage}?metadataItemId={collection}"), &w.admin).await;
    assert_eq!(hubs["size"], json!(0));
    let nowhere = format!(
        "{manage}?metadataItemId={collection}&promotedToRecommended=0&promotedToOwnHome=0&promotedToSharedHome=0"
    );
    assert_eq!(w.send(Method::POST, &nowhere).await.status, StatusCode::OK);
    assert_eq!(w.app.plex_json(&format!("{manage}?metadataItemId={collection}"), &w.admin).await["size"], json!(0));
    let promoted = format!("{manage}?metadataItemId={collection}&promotedToRecommended=1&promotedToOwnHome=0");
    assert_eq!(w.send(Method::POST, &promoted).await.status, StatusCode::OK);
    let hubs = w.app.plex_json(&format!("{manage}?metadataItemId={collection}"), &w.admin).await;
    let hub = &hubs["Hub"][0];
    assert_eq!(hub["identifier"], json!(format!("custom.collection.{}.{collection}", w.movies)));
    assert_eq!((&hub["promotedToRecommended"], &hub["promotedToOwnHome"]), (&json!("1"), &json!("0")));
    // First on the section's Recommended.
    let moved = format!("{manage}/custom.collection.{}.{collection}/move", w.movies);
    assert_eq!(w.send(Method::PUT, &moved).await.status, StatusCode::OK);
    let section = w.app.plex_json(&format!("/hubs/sections/{}", w.movies), &w.admin).await;
    assert_eq!(section["Hub"][0]["hubIdentifier"], json!(format!("custom.collection.{}.{collection}", w.movies)));

    let play = w.app.compatibility_token(&w.admin, "play").await;
    for (method, uri) in [(Method::PUT, first), (Method::PUT, refresh), (Method::POST, nowhere), (Method::PUT, moved)] {
        assert_eq!(w.app.plex(method, &uri, &play, &[]).await.status, StatusCode::FORBIDDEN, "{uri}");
    }
    let read = w.app.plex(Method::GET, &manage, &play, &[]).await;
    assert_eq!(read.status, StatusCode::FORBIDDEN, "it names collections the token may not see");
}

#[tokio::test]
async fn collections_describe_their_searches() {
    let w = world().await;
    let made = w.collection("Made By Kometa", &[w.alien]).await;
    w.collection("Kept By Hand", &[w.brazil]).await;
    let section = format!("/library/sections/{}/all", w.movies);
    let labelled = format!("{section}?type=18&id={made}&label[0].tag.tag=Kometa");
    assert_eq!(w.send(Method::PUT, &labelled).await.status, StatusCode::OK);

    // As python-plexapi loads a section's filters.
    let meta = format!(
        "/library/sections/{}/collections?includeMeta=1&includeAdvanced=1&X-Plex-Container-Start=0&X-Plex-Container-Size=0",
        w.movies
    );
    let listed = w.app.plex_json(&meta, &w.admin).await;
    assert_eq!(listed["size"], json!(0));
    let kind = &listed["Meta"][0]["Type"][0];
    assert_eq!((&kind["type"], &kind["key"]), (&json!("collection"), &json!(format!("{section}?type=18"))));
    assert_eq!(kind["Filter"][0]["key"], json!(format!("/library/sections/{}/label?type=18", w.movies)));
    let sorts: Vec<&str> = kind["Sort"].as_array().unwrap().iter().map(|s| s["key"].as_str().unwrap()).collect();
    assert_eq!(sorts, ["titleSort", "addedAt", "updatedAt"]);
    let fields: Vec<&str> = kind["Field"].as_array().unwrap().iter().map(|f| f["key"].as_str().unwrap()).collect();
    assert_eq!(fields, ["collection.title", "collection.label"]);

    // A search validated against it, as python-plexapi sends it.
    let validated =
        format!("{section}?includeGuids=1&sort=collection.titleSort%3Adesc&type=18&collection.label=Kometa");
    assert_eq!(w.titles(&validated).await, ["Made By Kometa"]);
}

/// The value of setting `id` in `node`'s preferences.
fn preference(node: &Value, id: &str) -> Option<i64> {
    let settings = node["Preferences"]["Setting"].as_array()?;
    settings.iter().find(|s| s["id"] == id).and_then(|s| s["value"].as_i64())
}

#[tokio::test]
async fn collection_order_through_preferences() {
    let w = world().await;
    let casablanca = w.app.ids(w.movies, &w.admin).await["Casablanca"];
    let collection = w.collection("Two Films", &[w.brazil, casablanca]).await;
    let children = format!("/library/collections/{collection}/children");
    assert_eq!(plex_titles(&w.app.plex_json(&children, &w.admin).await), ["Casablanca", "Brazil"], "by release");
    let details = format!("/library/collections/{collection}?includePreferences=1");
    let node = w.details(&details).await;
    assert_eq!((&node["collectionMode"], &node["collectionSort"]), (&json!(-1), &json!(0)), "Plex's defaults");
    assert_eq!((preference(&node, "collectionMode"), preference(&node, "collectionSort")), (Some(-1), Some(0)));
    // Only what Pley takes, so python-plexapi refuses another mode itself.
    let values = |node: &Value, n: usize| node["Preferences"]["Setting"][n]["enumValues"].as_str().unwrap().to_owned();
    assert_eq!(values(&node, 0), "-1:Library default");
    assert_eq!(values(&node, 1), "0:Release date|1:Alphabetical|2:Custom");

    // python-plexapi's sortUpdate("alpha"): Pley's title order.
    let prefs = format!("/library/collections/{collection}/prefs");
    assert_eq!(w.send(Method::PUT, &format!("{prefs}?collectionSort=1")).await.status, StatusCode::OK);
    assert_eq!(w.details(&details).await["collectionSort"], json!(1));
    let id = collection - 1_000_000_000;
    assert_eq!(w.app.get(&format!("/api/collections/{id}"), &w.admin).await.body["sort"], json!("title"));
    assert_eq!(plex_titles(&w.app.plex_json(&children, &w.admin).await), ["Brazil", "Casablanca"]);

    // Modes Pley doesn't have: the default is kept, a change refused whole.
    assert_eq!(w.send(Method::PUT, &format!("{prefs}?collectionMode=-1")).await.status, StatusCode::OK);
    for refused in ["collectionMode=0", "collectionSort=2&collectionMode=1", "collectionSort=7", "hidden=1"] {
        let reply = w.send(Method::PUT, &format!("{prefs}?{refused}")).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{refused}");
    }
    assert_eq!(w.details(&details).await["collectionSort"], json!(1), "unchanged");

    // Smart collections are in their filter's order, as each viewer may see them.
    let listing =
        encode(&format!("server://m/com.plexapp.plugins.library/library/sections/{}/all?type=1&title=a", w.movies));
    let uri = format!("/library/collections?type=1&title=Smart&smart=1&sectionId={}&uri={listing}", w.movies);
    let smart = key(&w.send(Method::POST, &uri).await.body["MediaContainer"]["Metadata"][0]);
    let node = w.details(&format!("/library/collections/{smart}?includePreferences=1")).await;
    assert_eq!(preference(&node, "collectionFilterBasedOnUser"), Some(1));
    assert_eq!(values(&node, 1), "0:Release date", "its filter's order alone");
    assert_eq!(values(&node, 2), "1:Current viewer");
    let smart_prefs = format!("/library/collections/{smart}/prefs");
    assert_eq!(
        w.send(Method::PUT, &format!("{smart_prefs}?collectionFilterBasedOnUser=1")).await.status,
        StatusCode::OK
    );
    for refused in ["collectionFilterBasedOnUser=0", "collectionSort=1"] {
        assert_eq!(w.send(Method::PUT, &format!("{smart_prefs}?{refused}")).await.status, StatusCode::BAD_REQUEST);
    }

    let play = w.app.compatibility_token(&w.admin, "play").await;
    let reply = w.app.plex(Method::PUT, &format!("{prefs}?collectionSort=0"), &play, &[]).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

/// Kometa's `visible_library`, `visible_home` and `visible_shared`, and its
/// group labels, as it sends them through python-plexapi.
#[tokio::test]
async fn kometa_places_collections_on_pleys_pages() {
    let w = world().await;
    let made = w.collection("Christmas", &[w.alien, w.brazil]).await;
    let section = format!("/library/sections/{}/all", w.movies);
    let manage = format!("/hubs/sections/{}/manage", w.movies);
    let identifier = format!("custom.collection.{}.{made}", w.movies);

    // Labeled Kometa and Seasonal: the Seasonal category.
    let labelled = format!("{section}?type=18&id={made}&label[0].tag.tag=Kometa&label[1].tag.tag=Seasonal");
    assert_eq!(w.send(Method::PUT, &labelled).await.status, StatusCode::OK);
    let id = made - 1_000_000_000;
    let pley = w.app.get(&format!("/api/collections/{id}"), &w.admin).await;
    assert_eq!(pley.body["category"]["title"], json!("Seasonal"), "{:?}", pley.body);

    // Pley's own collections are Plex's built-in hubs.
    let hubs = w.app.plex_json(&manage, &w.admin).await;
    let identifiers: Vec<&str> =
        hubs["Hub"].as_array().unwrap().iter().map(|h| h["identifier"].as_str().unwrap()).collect();
    assert_eq!(identifiers, ["movie.recentlyadded", "movie.recentlyreleased", "movie.toprated", "movie.topunwatched"]);

    // On both Homes: on Pley's one Home, and listed so.
    let home =
        format!("{manage}?metadataItemId={made}&promotedToRecommended=1&promotedToOwnHome=1&promotedToSharedHome=1");
    assert_eq!(w.send(Method::POST, &home).await.status, StatusCode::OK);
    let hub = &w.app.plex_json(&format!("{manage}?metadataItemId={made}"), &w.admin).await["Hub"][0];
    assert_eq!((&hub["promotedToOwnHome"], &hub["promotedToSharedHome"]), (&json!("1"), &json!("1")));
    let pley = w.app.get(&format!("/api/collections/{id}"), &w.admin).await;
    assert!(pley.body["home_position"].is_i64() && pley.body["recommended_position"].is_i64(), "{:?}", pley.body);
    let plex_home = w.app.plex_json("/hubs", &w.admin).await;
    assert!(plex_home["Hub"].as_array().unwrap().iter().any(|h| h["hubIdentifier"] == json!(identifier)));
    let api_home = w.app.get("/api/hubs/home", &w.admin).await;
    assert!(api_home.body["hubs"].as_array().unwrap().iter().any(|h| h["key"] == json!(format!("collection:{id}"))));

    // The owner's Home is Pley's: clearing the friends' alone keeps it on
    // Home, clearing the owner's takes it off.
    let shared_off = format!("{manage}/{identifier}?promotedToOwnHome=1&promotedToSharedHome=0");
    assert_eq!(w.send(Method::PUT, &shared_off).await.status, StatusCode::OK);
    assert!(w.app.get(&format!("/api/collections/{id}"), &w.admin).await.body["home_position"].is_i64());
    let own_off = format!("{manage}/{identifier}?promotedToOwnHome=0&promotedToSharedHome=1");
    assert_eq!(w.send(Method::PUT, &own_off).await.status, StatusCode::OK);
    assert!(w.app.get(&format!("/api/collections/{id}"), &w.admin).await.body["home_position"].is_null());

    // A built-in hub is hidden, not deleted.
    let hidden = format!("{manage}/movie.toprated?promotedToRecommended=0");
    assert_eq!(w.send(Method::PUT, &hidden).await.status, StatusCode::OK);
    let section_hubs = w.app.plex_json(&format!("/hubs/sections/{}", w.movies), &w.admin).await;
    let shown: Vec<&str> =
        section_hubs["Hub"].as_array().unwrap().iter().map(|h| h["hubIdentifier"].as_str().unwrap()).collect();
    assert!(!shown.contains(&"movie.toprated"), "{shown:?}");
    assert!(shown.contains(&identifier.as_str()), "{shown:?}");
    assert_eq!(w.send(Method::DELETE, &format!("{manage}/movie.toprated")).await.status, StatusCode::BAD_REQUEST);
    // Moving a hidden hub leaves it hidden.
    assert_eq!(w.send(Method::PUT, &format!("{manage}/movie.toprated/move")).await.status, StatusCode::OK);
    let section_hubs = w.app.plex_json(&format!("/hubs/sections/{}", w.movies), &w.admin).await;
    assert!(!section_hubs["Hub"].as_array().unwrap().iter().any(|h| h["hubIdentifier"] == json!("movie.toprated")));
    // After a hidden one: last.
    let last = format!("{manage}/movie.recentlyadded/move?after=movie.toprated");
    assert_eq!(w.send(Method::PUT, &last).await.status, StatusCode::OK);
    let section_hubs = w.app.plex_json(&format!("/hubs/sections/{}", w.movies), &w.admin).await;
    let shown = section_hubs["Hub"].as_array().unwrap();
    assert_eq!(shown.last().unwrap()["hubIdentifier"], json!("movie.recentlyadded"));
    // A collection's hub goes; the collection stays.
    assert_eq!(w.send(Method::DELETE, &format!("{manage}/{identifier}")).await.status, StatusCode::OK);
    assert_eq!(w.app.plex_json(&format!("{manage}?metadataItemId={made}"), &w.admin).await["size"], json!(0));
    assert_eq!(w.app.get(&format!("/api/collections/{id}"), &w.admin).await.status, StatusCode::OK);
}

/// A hub's `(promotedToRecommended, promotedToOwnHome, promotedToSharedHome)`
/// as the hub management listing gives them.
async fn hub_flags(w: &World, identifier: &str) -> (bool, bool, bool) {
    let hubs = w.app.plex_json(&format!("/hubs/sections/{}/manage", w.movies), &w.admin).await;
    let hub = hubs["Hub"].as_array().unwrap().iter().find(|h| h["identifier"] == json!(identifier)).cloned();
    let hub = hub.unwrap_or_else(|| panic!("{identifier} isn't listed: {hubs:?}"));
    let flag = |name: &str| hub[name] == json!("1");
    (flag("promotedToRecommended"), flag("promotedToOwnHome"), flag("promotedToSharedHome"))
}

/// python-plexapi's `ManagedHub.updateVisibility`: every flag sent, those it
/// doesn't change as it last read them, then the hub read again.
async fn update_visibility(
    w: &World,
    identifier: &str,
    recommended: Option<bool>,
    home: Option<bool>,
    shared: Option<bool>,
) -> (bool, bool, bool) {
    let (r, h, s) = hub_flags(w, identifier).await;
    let n = |v: Option<bool>, was: bool| u8::from(v.unwrap_or(was));
    let uri = format!(
        "/hubs/sections/{}/manage/{identifier}?promotedToRecommended={}&promotedToOwnHome={}&promotedToSharedHome={}",
        w.movies,
        n(recommended, r),
        n(home, h),
        n(shared, s)
    );
    assert_eq!(w.send(Method::PUT, &uri).await.status, StatusCode::OK, "{uri}");
    hub_flags(w, identifier).await
}

/// Pley's one Home is the one its administrators see: Plex's own Home
/// decides, as python-plexapi's `promoteHome()` and `demoteHome()` and
/// Kometa's `visible_home` set it, each sending the friends' Home as it read
/// it.
#[tokio::test]
async fn the_owners_home_puts_a_hub_on_home_and_takes_it_off() {
    let w = world().await;
    // python-plexapi's own test of hub management, on Pley's Recently Added.
    let hub = "movie.recentlyadded";
    assert_eq!(hub_flags(&w, hub).await, (true, true, true));
    update_visibility(&w, hub, Some(false), None, None).await;
    assert_eq!(update_visibility(&w, hub, None, Some(false), None).await, (false, false, false), "demoteHome()");
    assert_eq!(update_visibility(&w, hub, None, None, Some(false)).await, (false, false, false), "demoteShared()");
    update_visibility(&w, hub, Some(true), None, None).await;
    assert_eq!(update_visibility(&w, hub, None, Some(true), None).await, (true, true, true), "promoteHome()");
    // Only the friends' Home changes nothing: Pley's is the owner's too.
    assert_eq!(update_visibility(&w, hub, None, None, Some(false)).await, (true, true, true), "demoteShared()");

    // Kometa's `visible_home` alone, as it posts it: the other flags as read.
    let made = w.collection("Christmas", &[w.alien, w.brazil]).await;
    let manage = format!("/hubs/sections/{}/manage?metadataItemId={made}", w.movies);
    let kometa = |home: u8, shared: u8| {
        format!("{manage}&promotedToRecommended=0&promotedToOwnHome={home}&promotedToSharedHome={shared}")
    };
    assert_eq!(w.send(Method::POST, &kometa(1, 0)).await.status, StatusCode::OK);
    let identifier = format!("custom.collection.{}.{made}", w.movies);
    assert_eq!(hub_flags(&w, &identifier).await, (false, true, true));
    // Out of season, `visible_home: false`.
    assert_eq!(w.send(Method::POST, &kometa(0, 1)).await.status, StatusCode::OK);
    assert_eq!(w.app.plex_json(&manage, &w.admin).await["size"], json!(0), "off Home, and so not listed");
    let id = made - 1_000_000_000;
    assert!(w.app.get(&format!("/api/collections/{id}"), &w.admin).await.body["home_position"].is_null());

    // Plex's built-in hubs say they can't be removed, which python-plexapi
    // reads before it tries; a collection's can.
    let on_recommended = format!("{manage}&promotedToRecommended=1&promotedToOwnHome=0&promotedToSharedHome=0");
    assert_eq!(w.send(Method::POST, &on_recommended).await.status, StatusCode::OK);
    let hubs = w.app.plex_json(&format!("/hubs/sections/{}/manage", w.movies), &w.admin).await;
    let deletable: Vec<(&str, &str)> = hubs["Hub"]
        .as_array()
        .unwrap()
        .iter()
        .map(|h| (h["identifier"].as_str().unwrap(), h["deletable"].as_str().unwrap()))
        .collect();
    assert_eq!(
        deletable,
        // Recently Added came back last, when it was put back.
        [
            ("movie.recentlyreleased", "0"),
            ("movie.toprated", "0"),
            ("movie.recentlyadded", "0"),
            (identifier.as_str(), "1"),
            ("movie.topunwatched", "0")
        ]
    );
}

#[tokio::test]
async fn a_label_with_a_plus_in_its_name_fills_a_smart_collection() {
    let w = world().await;
    let section = format!("/library/sections/{}/all", w.movies);
    // As Kometa labels the movies a streaming service has.
    for (id, label) in [(w.alien, "Disney+ Movies"), (w.brazil, "Disney+ Movies"), (w.alien, "Space")] {
        let labelled = format!("{section}?type=1&id={id}&label[].tag.tag={}", encode(label));
        assert_eq!(w.send(Method::PUT, &labelled).await.status, StatusCode::OK);
    }

    // A name a query string would break has a key that passes through one;
    // other names are their own keys.
    let choices = w.app.plex_json(&format!("/library/sections/{}/label?type=1", w.movies), &w.admin).await;
    assert_eq!(directory_titles(&choices), ["Disney+ Movies", "Space"]);
    let key_of = |n: usize| choices["Directory"][n]["key"].as_str().unwrap().to_owned();
    let disney = key_of(0);
    assert!(disney.chars().all(|c| c.is_ascii_alphanumeric() || c == '~'), "{disney}");
    assert_eq!(key_of(1), "Space");

    // Kometa puts the key into the smart filter as it is.
    let listing = format!("server://m/com.plexapp.plugins.library{section}?type=1&sort=titleSort&label={disney}");
    let uri =
        format!("/library/collections?type=1&title=Disney&smart=1&sectionId={}&uri={}", w.movies, encode(&listing));
    let made = w.send(Method::POST, &uri).await;
    assert_eq!(made.status, StatusCode::OK, "{}", made.text());
    let smart = key(&made.body["MediaContainer"]["Metadata"][0]);
    assert_eq!(w.titles(&format!("/library/collections/{smart}/children")).await, ["Alien", "Brazil"]);

    // python-plexapi encodes it; the name itself is still taken.
    assert_eq!(w.titles(&format!("{section}?type=1&label={}", encode(&disney))).await, ["Alien", "Brazil"]);
    assert_eq!(w.titles(&format!("{section}?type=1&label!={}", encode("Disney+ Movies"))).await, ["Casablanca"]);
}

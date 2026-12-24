//! The audiobooks library against the fixture server: only for an app that says it shows books,
//! and what a book's page and rows ask of it.

mod common;

use std::time::Duration;

use common::{Api, Events, Reply, send};
use pley_fixtures::{FixtureServer, Options, ServerEvent, ids};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(5);

fn server() -> FixtureServer {
    FixtureServer::start_with(Options { audiobooks: true, scan_every: None, ..Options::default() }).unwrap()
}

/// Alex's app, which says it shows books.
struct App(Api);

impl App {
    fn new(server: &FixtureServer) -> App {
        App(Api::alex(server))
    }

    fn ask(&self, method: &str, path: &str, body: &[u8]) -> Reply {
        let token = format!("Bearer {}", self.0.token);
        send(&self.0.base, method, path, &[("Authorization", &token), ("X-Pley-Features", "audiobooks")], body)
    }

    fn get(&self, path: &str) -> Reply {
        self.ask("GET", path, b"")
    }

    fn post(&self, path: &str, body: &Value) -> Reply {
        self.ask("POST", path, body.to_string().as_bytes())
    }
}

fn ids_of(items: &Value) -> Vec<i64> {
    items.as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect()
}

fn keys(hubs: &Value) -> Vec<String> {
    hubs["hubs"].as_array().unwrap().iter().map(|h| h["key"].as_str().unwrap().to_string()).collect()
}

/// The row `key` of an answer with hubs.
fn row(hubs: &Value, key: &str) -> Vec<i64> {
    let found = hubs["hubs"].as_array().unwrap().iter().find(|h| h["key"] == key);
    found.map(|h| ids_of(&h["items"])).unwrap_or_default()
}

fn part(book: i64, n: i64) -> i64 {
    // The parts are numbered book after book: six of the first, then three of the second.
    ids::PART + n + if book == ids::BOOK { 0 } else { 6 }
}

#[test]
fn an_app_that_doesnt_say_it_shows_books_hears_of_none() {
    let server = server();
    let api = Api::alex(&server);
    assert_eq!(ids_of(&api.get("/api/libraries").json()), [ids::MOVIES, ids::SHOWS, ids::MUSIC]);
    for path in ["", "/items", "/hubs", "/filters", "/collections"] {
        assert_eq!(api.get(&format!("/api/libraries/4{path}")).status, 404, "{path}");
    }
    let home = keys(&api.get("/api/hubs/home").json());
    assert!(!home.iter().any(|k| k.contains("listening") || k == "recently_added:4"), "{home:?}");
    assert_eq!(api.get("/api/search?q=salt%20road").json()["items"], json!([]));
    let history = api.get("/api/history?limit=200").json();
    assert!(history["entries"].as_array().unwrap().iter().all(|e| e["item"]["kind"] != "part"));
    // The order of the libraries it has is a whole order, and one asked for by its id is answered.
    assert_eq!(api.put("/api/me/libraries/order", &json!({ "ids": [3, 2, 1] })).status, 200);
    assert_eq!(api.get(&format!("/api/items/{}", ids::BOOK)).status, 200);

    let mut plain = Events::open(&api);
    let mut told = Events::open_with(&api, "/api/events", "X-Pley-Features: audiobooks\r\n");
    server.emit(ServerEvent::LibraryChanged { library_id: ids::AUDIOBOOKS });
    server.emit(ServerEvent::LibraryChanged { library_id: ids::MOVIES });
    assert_eq!(told.wait_for("library_changed", WAIT).unwrap()["library_id"], ids::AUDIOBOOKS);
    assert_eq!(plain.wait_for("library_changed", WAIT).unwrap()["library_id"], ids::MOVIES);
}

#[test]
fn a_book_has_its_people_its_parts_and_where_it_was_left() {
    let server = server();
    let api = App::new(&server);
    let libraries = api.get("/api/libraries").json();
    assert_eq!((&libraries[3]["kind"], &libraries[3]["item_count"]), (&json!("audiobooks"), &json!(7)));

    let list = api.get("/api/libraries/4/items").json();
    assert_eq!(list["items"][0]["title"], "The Harbor Bell");
    assert_eq!(list["items"][0]["authors"], json!(["Ines Carrow", "Paul Ferrant"]));
    assert_eq!(list["items"][0]["user_state"]["watched"], true, "every part of it was heard");

    let book = api.get(&format!("/api/items/{}", ids::BOOK)).json();
    assert_eq!(
        (&book["kind"], &book["leaf_count"], &book["viewed_leaf_count"]),
        (&json!("audiobook"), &json!(6), &json!(2))
    );
    assert_eq!(book["book"]["narrators"], json!(["Edwin Hale"]));
    assert_eq!((&book["files"], &book["user_state"]["position_ms"]), (&json!([]), &json!(0)));
    let children = api.get(&format!("/api/items/{}/children", ids::BOOK)).json();
    let parts = children["items"].as_array().unwrap();
    assert!(parts.iter().all(|p| p["kind"] == "part" && p["parent_id"] == ids::BOOK && p.get("authors").is_none()));
    let deck = api.get(&format!("/api/items/{}/on-deck", ids::BOOK)).json();
    assert_eq!(deck["item"]["id"], part(ids::BOOK, 2));
    assert_eq!(deck["item"]["user_state"]["position_ms"], ids::BOOK_LEFT_AT_MS);

    // The one part of a book in one file has its chapters, in its file.
    let children = api.get(&format!("/api/items/{}/children", ids::BOOK_CHAPTERS)).json();
    let only = api.get(&format!("/api/items/{}", children["items"][0]["id"])).json();
    let chapters = only["files"][0]["chapters"].as_array().unwrap();
    assert_eq!(chapters.len(), 9);
    assert!(chapters[2]["title"].is_null());
    assert_eq!(api.get(&format!("/api/items/{}/images/poster?w=320", ids::BOOK)).status, 200);
    assert_eq!(api.get(&format!("/api/items/{}/images/backdrop", ids::BOOK)).status, 404);
}

#[test]
fn continue_listening_holds_the_books_part_way_through() {
    let server = server();
    let api = App::new(&server);
    let home = api.get("/api/hubs/home").json();
    let order = keys(&home);
    assert_eq!(order[..3], ["continue_watching", "continue_listening", "my_list"]);
    assert_eq!(row(&home, "continue_listening"), [ids::BOOK]);
    assert!(!row(&home, "continue_watching").contains(&ids::BOOK));
    assert_eq!(row(&home, "recently_added:4").len(), 7);
    assert_eq!(keys(&api.get("/api/libraries/4/hubs").json()), ["continue_listening:4", "recently_added:4"]);

    // Another book heard a little comes first.
    let short = api.get(&format!("/api/items/{}/children", ids::BOOK_CHAPTERS)).json()["items"][0]["id"].clone();
    api.post(&format!("/api/items/{short}/progress"), &json!({ "position_ms": 60_000, "state": "paused" }));
    assert_eq!(row(&api.get("/api/hubs/home").json(), "continue_listening"), [ids::BOOK_CHAPTERS, ids::BOOK]);

    // Taken out, it stays out until it is heard again.
    assert_eq!(api.ask("DELETE", &format!("/api/continue-watching/{}", ids::BOOK), b"").status, 204);
    assert_eq!(row(&api.get("/api/hubs/home").json(), "continue_listening"), [ids::BOOK_CHAPTERS]);

    // Finished by hand, every part is, and the book leaves the row; unfinished, it starts over.
    assert_eq!(api.post(&format!("/api/items/{}/watched", ids::BOOK_CHAPTERS), &json!({})).status, 204);
    assert!(row(&api.get("/api/hubs/home").json(), "continue_listening").is_empty());
    assert_eq!(api.post(&format!("/api/items/{}/unwatched", ids::BOOK), &json!({})).status, 204);
    let book = api.get(&format!("/api/items/{}", ids::BOOK)).json();
    assert_eq!((&book["viewed_leaf_count"], &book["user_state"]["watched"]), (&json!(0), &json!(false)));
}

#[test]
fn a_part_is_heard_in_its_last_half_minute_and_history_names_its_book() {
    let server = server();
    let api = App::new(&server);
    let third = part(ids::BOOK, 2);
    let report = |ms: i64| api.post(&format!("/api/items/{third}/progress"), &json!({ "position_ms": ms }));
    // Its length is 3,305,000 ms: a film would be watched here.
    assert_eq!(report(3_200_000).status, 204);
    assert_eq!(api.get(&format!("/api/items/{third}")).json()["user_state"]["watched"], false);
    report(3_280_000);
    assert_eq!(api.get(&format!("/api/items/{third}")).json()["user_state"]["watched"], true);
    assert_eq!(api.get(&format!("/api/items/{third}/next")).json()["item"]["id"], third + 1);

    let newest = api.get("/api/history?limit=1").json()["entries"][0]["item"].clone();
    assert_eq!((&newest["kind"], &newest["title"]), (&json!("part"), &json!("Part 3")));
    assert_eq!(newest["parent_title"], "The Salt Road");
}

#[test]
fn search_finds_books_but_not_their_parts() {
    let server = server();
    let api = App::new(&server);
    let found = api.get("/api/search?q=lantern%20deep").json();
    assert_eq!(ids_of(&found["items"]), [ids::BOOK_CHAPTERS]);
    let parts = api.get("/api/search?q=part").json();
    assert!(parts["items"].as_array().unwrap().iter().all(|i| i["kind"] != "part"));
}

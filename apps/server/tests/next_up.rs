//! Which episode comes next: Continue Watching's next episodes and a show's
//! Play (docs/API.md, "Continue Watching").

use crate::common;

use axum::http::StatusCode;
use serde_json::{Value, json};

use common::{TestApp, titles};

const EPISODES: [&str; 4] = ["Emissary", "Past Prologue", "A Man Alone", "Babel"];

struct Show {
    app: TestApp,
    token: String,
    show: i64,
    episodes: std::collections::HashMap<String, i64>,
}

impl Show {
    /// A season of four episodes, nothing watched.
    async fn new() -> Self {
        let app = TestApp::new().await;
        let token = app.setup_admin().await;
        for (e, title) in EPISODES.iter().enumerate() {
            let e = e + 1;
            app.media_file(
                &format!("tv/Deep Space Nine (1993)/Season 01/Deep Space Nine - S01E{e:02} - {title}.mkv"),
                1024,
            );
        }
        let lib = app.library(&token, "TV", "shows", "tv").await;
        let show = app.ids(lib, &token).await["Deep Space Nine"];
        let season = app.children(show, &token).await["Season 1"];
        let episodes = app.children(season, &token).await;
        Show { app, token, show, episodes }
    }

    async fn progress(&self, title: &str, position_ms: i64) {
        let r = self
            .app
            .post(
                &format!("/api/items/{}/progress", self.episodes[title]),
                &self.token,
                json!({"position_ms": position_ms, "duration_ms": 3_000_000, "state": "stopped"}),
            )
            .await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
    }

    /// Watches `title` to the end, at `at` (viewings are seconds apart, the
    /// server's clock counts seconds).
    async fn watch(&self, title: &str, at: i64) {
        self.progress(title, 2_900_000).await;
        sqlx::query("UPDATE user_item_state SET last_played_at = ? WHERE item_id = ?")
            .bind(at)
            .bind(self.episodes[title])
            .execute(&self.app.state.db.write)
            .await
            .unwrap();
    }

    /// Leaves `title` part way, at `at`.
    async fn leave(&self, title: &str, at: i64) {
        self.progress(title, 600_000).await;
        sqlx::query("UPDATE user_item_state SET last_played_at = ? WHERE item_id = ?")
            .bind(at)
            .bind(self.episodes[title])
            .execute(&self.app.state.db.write)
            .await
            .unwrap();
    }

    /// The titles a list of the Jellyfin-compatible API answers.
    async fn jellyfin(&self, path: &str) -> Vec<String> {
        let list = self.app.jf_json(path, &self.token).await;
        list["Items"].as_array().unwrap().iter().filter_map(|i| i["Name"].as_str()).map(str::to_owned).collect()
    }

    /// Watches `title` again from the start, at `at`.
    async fn rewatch(&self, title: &str, at: i64) {
        self.progress(title, 600_000).await;
        self.watch(title, at).await;
    }

    /// Continue Watching's titles, and what the show's Play starts.
    async fn next_up(&self) -> (Vec<String>, Value) {
        let home = self.app.get("/api/hubs/home", &self.token).await;
        let cw = home.body["hubs"].as_array().unwrap().iter().find(|h| h["key"] == "continue_watching").cloned();
        let deck = self.app.get(&format!("/api/items/{}/on-deck", self.show), &self.token).await;
        (cw.map(|h| titles(&h["items"])).unwrap_or_default(), deck.body["item"]["title"].clone())
    }

    /// An hour goes by: what was done so far is that much older.
    async fn an_hour_passes(&self) {
        for sql in [
            "UPDATE user_item_state SET last_played_at = last_played_at - 3600",
            "UPDATE shows_marked_watched SET marked_at = marked_at - 3600",
        ] {
            sqlx::query(sql).execute(&self.app.state.db.write).await.unwrap();
        }
    }

    /// Marks an episode, or the show, watched or not.
    async fn mark(&self, item: i64, watched: bool) {
        let what = if watched { "watched" } else { "unwatched" };
        let r = self.app.post(&format!("/api/items/{item}/{what}"), &self.token, json!({})).await;
        assert_eq!(r.status, StatusCode::NO_CONTENT);
    }

    async fn play_count(&self, title: &str) -> Value {
        let detail = self.app.get(&format!("/api/items/{}", self.episodes[title]), &self.token).await;
        detail.body["user_state"]["play_count"].clone()
    }
}

/// Watching a show through again: Continue Watching and the show's Play go
/// on in order through the episodes seen the first time, not past them.
#[tokio::test]
async fn a_rewatch_goes_on_in_order() {
    let s = Show::new().await;
    for (i, title) in EPISODES.into_iter().enumerate() {
        s.watch(title, 1_000 + i as i64 * 3_000).await;
    }
    // Seen through: nothing comes next.
    assert_eq!(s.next_up().await.0, Vec::<String>::new());

    // Started again: after the first episode, the second, seen or not.
    s.rewatch("Emissary", 100_000).await;
    assert_eq!(s.play_count("Emissary").await, json!(2));
    assert_eq!(s.next_up().await, (vec!["Past Prologue".to_owned()], json!("Past Prologue")));

    // And on, in order.
    s.rewatch("Past Prologue", 103_000).await;
    assert_eq!(s.next_up().await, (vec!["A Man Alone".to_owned()], json!("A Man Alone")));
}

/// One favorite seen again while part way through: back to where the user
/// had got to, not to the episode after the favorite.
#[tokio::test]
async fn a_favourite_seen_again_keeps_the_place() {
    let s = Show::new().await;
    s.watch("Emissary", 1_000).await;
    s.watch("Past Prologue", 4_000).await;
    s.watch("A Man Alone", 7_000).await;
    s.rewatch("Emissary", 100_000).await;
    assert_eq!(s.next_up().await, (vec!["Babel".to_owned()], json!("Babel")));
}

/// A seen episode stopped part way through a rewatch is in Continue Watching
/// with its place, in place of the show's next up, and the show's Play takes
/// it up there.
#[tokio::test]
async fn a_rewatch_stopped_part_way_is_taken_up_there() {
    let s = Show::new().await;
    s.watch("Emissary", 1_000).await;
    s.watch("Past Prologue", 4_000).await;
    s.progress("Emissary", 600_000).await;
    assert_eq!(s.next_up().await, (vec!["Emissary".to_owned()], json!("Emissary")));
    let detail = s.app.get(&format!("/api/items/{}", s.episodes["Emissary"]), &s.token).await;
    assert_eq!(detail.body["user_state"]["position_ms"], json!(600_000));
    assert_eq!(detail.body["user_state"]["watched"], json!(true));
}

/// A scene of a seen episode watched again, then a later episode: the show
/// goes on to its next one, and the scene's place stays in Continue Watching.
#[tokio::test]
async fn a_scene_seen_again_doesnt_hold_the_show_back() {
    let s = Show::new().await;
    s.watch("Emissary", 1_000).await;
    s.watch("Past Prologue", 4_000).await;
    s.progress("Emissary", 600_000).await;
    sqlx::query("UPDATE user_item_state SET last_played_at = 5000 WHERE item_id = ?")
        .bind(s.episodes["Emissary"])
        .execute(&s.app.state.db.write)
        .await
        .unwrap();
    s.watch("A Man Alone", 9_000).await;
    assert_eq!(s.next_up().await, (vec!["Babel".to_owned(), "Emissary".to_owned()], json!("Babel")));
}

/// A show marked watched is done with: no episode seen before comes next,
/// whatever was played of it before, until one is played again.
#[tokio::test]
async fn nothing_comes_after_a_show_marked_watched() {
    // Seen once, and twice, as shows from Plex often were.
    for times in [1, 2] {
        let s = Show::new().await;
        for time in 0..times {
            for (i, title) in EPISODES.into_iter().enumerate() {
                s.progress(title, 600_000).await;
                s.watch(title, 1_000 + time * 20_000 + i as i64 * 3_000).await;
            }
        }
        let season = s.app.children(s.show, &s.token).await["Season 1"];
        let done = async |why: &str| {
            let first = json!("Emissary");
            assert_eq!(s.next_up().await, (Vec::<String>::new(), first), "{why}, seen {times} times");
        };
        done("seen through").await;

        for (item, what) in [(s.show, "show"), (season, "season")] {
            // One marked not watched, by mistake say.
            s.mark(s.episodes["Past Prologue"], false).await;
            s.mark(item, true).await;
            done(&format!("one marked not watched, then the {what}")).await;
            // One started again, and left part way.
            s.mark(s.episodes["Past Prologue"], false).await;
            s.progress("Past Prologue", 1_500_000).await;
            s.mark(item, true).await;
            done(&format!("one left part way, then the {what}")).await;
            // Begun again, and given up.
            s.an_hour_passes().await;
            s.rewatch("Emissary", pley::util::now() - 1800).await;
            assert_eq!(s.next_up().await.0, ["Past Prologue"], "a rewatch goes on");
            s.mark(item, true).await;
            done(&format!("a rewatch, then the {what}")).await;
            s.mark(item, false).await;
            s.progress("Emissary", 2_900_000).await;
            s.mark(item, true).await;
            done(&format!("played again after unmarking it, then the {what}")).await;
        }

        // An import may give the others their own dates again.
        sqlx::query("UPDATE user_item_state SET last_played_at = 500, play_count = 2 WHERE item_id != ?")
            .bind(s.episodes["Emissary"])
            .execute(&s.app.state.db.write)
            .await
            .unwrap();
        done("dates from Plex").await;

        // What isn't watched, a new episode say, still comes.
        s.mark(s.episodes["A Man Alone"], false).await;
        assert_eq!(s.next_up().await, (vec!["A Man Alone".to_owned()], json!("A Man Alone")));
        s.mark(s.episodes["A Man Alone"], true).await;
        // And so does the next one when they watch it again after all.
        s.an_hour_passes().await;
        s.rewatch("Emissary", pley::util::now() - 1800).await;
        assert_eq!(s.next_up().await, (vec!["Past Prologue".to_owned()], json!("Past Prologue")));
    }
}

/// One episode marked not watched, by mistake say, and marked again isn't
/// taken for a rewatch.
#[tokio::test]
async fn an_episode_marked_again_is_no_rewatch() {
    let s = Show::new().await;
    for (i, title) in EPISODES.into_iter().enumerate() {
        s.watch(title, 1_000 + i as i64 * 3_000).await;
    }
    s.mark(s.episodes["Past Prologue"], false).await;
    s.mark(s.episodes["Past Prologue"], true).await;
    assert_eq!(s.play_count("Past Prologue").await, json!(1));
    assert_eq!(s.next_up().await.0, Vec::<String>::new());
}

/// The user's devices hear that a show left Continue Watching, once, though
/// no episode's state changes.
#[tokio::test]
async fn devices_hear_that_a_rewatch_is_over() {
    let s = Show::new().await;
    for (i, title) in EPISODES.into_iter().enumerate() {
        s.watch(title, 1_000 + i as i64 * 3_000).await;
    }
    s.rewatch("Emissary", 100_000).await;
    let mut events = s.app.state.events.subscribe();
    s.mark(s.show, true).await;
    s.mark(s.show, true).await;
    let told = std::iter::from_fn(|| events.try_recv().ok())
        .filter(|e| matches!(e, pley::events::ServerEvent::UserStateChanged { .. }))
        .count();
    assert_eq!(told, 1);
}

/// Several unfinished episodes of the same show: Continue Watching and
/// Jellyfin's Resume show only the one played most recently, while other
/// unfinished titles stay alongside it.
#[tokio::test]
async fn continue_watching_keeps_only_the_latest_unfinished_episode_per_show() {
    let s = Show::new().await;
    s.app.media_file("movies/Solaris (1972)/Solaris (1972).mkv", 1024);
    s.app.media_file("movies/Stalker (1979)/Stalker (1979).mkv", 1024);
    let movies_lib = s.app.library(&s.token, "Movies", "movies", "movies").await;
    let movies = s.app.ids(movies_lib, &s.token).await;

    let set_progress = |item: i64, at: i64| {
        let app = &s.app;
        let token = &s.token;
        async move {
            let r = app
                .post(
                    &format!("/api/items/{item}/progress"),
                    token,
                    json!({"position_ms": 600_000, "duration_ms": 3_000_000, "state": "stopped"}),
                )
                .await;
            assert_eq!(r.status, StatusCode::NO_CONTENT);
            sqlx::query("UPDATE user_item_state SET last_played_at = ? WHERE item_id = ?")
                .bind(at)
                .bind(item)
                .execute(&app.state.db.write)
                .await
                .unwrap();
        }
    };

    // Two movies and three episodes of one show, all left part way.
    set_progress(movies["Solaris"], 1_000).await;
    set_progress(s.episodes["Emissary"], 2_000).await;
    set_progress(s.episodes["Past Prologue"], 3_000).await;
    set_progress(movies["Stalker"], 4_000).await;
    set_progress(s.episodes["A Man Alone"], 5_000).await;

    // Only the latest unfinished episode of the show appears; both movies stay.
    assert_eq!(
        s.next_up().await,
        (vec!["A Man Alone".to_owned(), "Stalker".to_owned(), "Solaris".to_owned()], json!("A Man Alone"))
    );
    let jf = s.app.jf_json("/UserItems/Resume", &s.token).await;
    let jf_names: Vec<&str> = jf["Items"].as_array().unwrap().iter().filter_map(|i| i["Name"].as_str()).collect();
    assert_eq!(jf_names, ["A Man Alone", "Stalker", "Solaris"]);

    // Returning to an earlier unfinished episode promotes it to the show's entry.
    set_progress(s.episodes["Emissary"], 6_000).await;
    assert_eq!(
        s.next_up().await,
        (vec!["Emissary".to_owned(), "Stalker".to_owned(), "Solaris".to_owned()], json!("Emissary"))
    );

    // Finishing it falls back to the next most recently played unfinished episode.
    s.watch("Emissary", 7_000).await;
    assert_eq!(
        s.next_up().await,
        (vec!["A Man Alone".to_owned(), "Stalker".to_owned(), "Solaris".to_owned()], json!("A Man Alone"))
    );
}

/// Of several episodes left part way, the one that stays is the one the
/// show's Play starts, though another was played since.
#[tokio::test]
async fn of_several_left_part_way_the_one_play_starts_stays() {
    // The one after the last finished, left before an earlier one.
    let s = Show::new().await;
    s.leave("A Man Alone", 1_000).await;
    s.leave("Emissary", 2_000).await;
    s.watch("Past Prologue", 3_000).await;
    assert_eq!(s.next_up().await, (vec!["A Man Alone".to_owned()], json!("A Man Alone")));
    assert_eq!(s.jellyfin("/UserItems/Resume").await, ["A Man Alone"]);
    assert_eq!(s.jellyfin("/Shows/NextUp").await, Vec::<String>::new());

    // It stands where the show was left last, not where it was left itself:
    // before a film played in between.
    let mut s = Show::new().await;
    s.app.media_file("movies/Solaris (1972)/Solaris (1972).mkv", 1024);
    let movies = s.app.library(&s.token, "Movies", "movies", "movies").await;
    s.episodes.extend(s.app.ids(movies, &s.token).await);
    s.leave("A Man Alone", 1_000).await;
    s.leave("Solaris", 2_000).await;
    s.leave("Emissary", 3_000).await;
    s.watch("Past Prologue", 4_000).await;
    let both = ["A Man Alone", "Solaris"];
    assert_eq!(s.next_up().await.0, both);
    assert_eq!(s.jellyfin("/UserItems/Resume").await, both);

    // One not seen yet, left before a scene of a seen one.
    let s = Show::new().await;
    s.watch("Emissary", 1_000).await;
    s.leave("Past Prologue", 2_000).await;
    s.leave("Emissary", 3_000).await;
    assert_eq!(s.next_up().await, (vec!["Emissary".to_owned()], json!("Emissary")), "while it is the last played");
    s.watch("Babel", 4_000).await;
    assert_eq!(s.next_up().await, (vec!["Past Prologue".to_owned()], json!("Past Prologue")));
    assert_eq!(s.jellyfin("/UserItems/Resume").await, ["Past Prologue"]);
}

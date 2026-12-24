//! What played when the TV hid the app, kept on disk until the app shows again. The system may end a
//! hidden app; the next start then opens the player over Home where it was, as Android TV brings
//! back what played (`SavedPlaybackState.kt`). It never opens past a PIN or "Who's watching?", nor
//! for another profile or server, nor hours later (`PlayerGate.kt`).

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use pley_core::Store;
use pley_core::model::LiveCategory;
use pley_core::store::keys;
use serde::{Deserialize, Serialize};

use crate::route::{PlayQueue, PlayRequest, Route};
use crate::state::AppState;

/// What played longer ago than this isn't opened again.
pub const LEFT_FOR_MS: u64 = 4 * 60 * 60 * 1000;

#[derive(Serialize, Deserialize)]
struct Left {
    server: String,
    profile: i64,
    /// When, in Unix milliseconds.
    at: u64,
    played: Played,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Played {
    Video {
        item: i64,
        file: Option<i64>,
        start_ms: u64,
        audio: Option<i64>,
        subtitle: Option<i64>,
        queue: Option<Queue>,
        /// A video on the drive, by its path.
        path: Option<PathBuf>,
        paused: bool,
    },
    Channel {
        id: i64,
        /// The category channel up and down go through.
        category: String,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Queue {
    Playlist(i64),
    Collection(i64),
    Collections(Vec<i64>),
}

/// What is kept of `route`; none for a page that plays nothing.
fn played(route: &Route) -> Option<Played> {
    match route {
        Route::Player(r) => Some(Played::Video {
            item: r.item_id,
            file: r.file_id,
            start_ms: r.start_ms.unwrap_or(0),
            audio: r.audio_index,
            subtitle: r.subtitle_index,
            queue: r.queue.as_ref().map(|q| match q {
                PlayQueue::Playlist(id) => Queue::Playlist(*id),
                PlayQueue::Collection(id) => Queue::Collection(*id),
                PlayQueue::Collections(ids) => Queue::Collections(ids.clone()),
            }),
            path: r.file.clone(),
            paused: r.paused,
        }),
        Route::LivePlayer { channel_id, category, .. } => {
            Some(Played::Channel { id: *channel_id, category: category.key() })
        }
        _ => None,
    }
}

/// The page that plays it again.
fn route(played: Played) -> Route {
    match played {
        Played::Video { item, file, start_ms, audio, subtitle, queue, path, paused } => Route::Player(PlayRequest {
            file_id: file,
            start_ms: Some(start_ms),
            audio_index: audio,
            subtitle_index: subtitle,
            queue: queue.map(|q| match q {
                Queue::Playlist(id) => PlayQueue::Playlist(id),
                Queue::Collection(id) => PlayQueue::Collection(id),
                Queue::Collections(ids) => PlayQueue::Collections(ids),
            }),
            file: path,
            paused,
            ..PlayRequest::item(item)
        }),
        Played::Channel { id, category } => {
            Route::LivePlayer { channel_id: id, category: LiveCategory::parse(&category), pressed_at: 0.0 }
        }
    }
}

/// What was kept, gone from the store with this: none for another server or profile, or for one
/// kept too long ago (or in the future, by a clock set back since).
fn take(store: &Store, server: Option<&str>, profile: Option<i64>, now_ms: u64) -> Option<Route> {
    store.get_raw(keys::LEFT_PLAYING)?;
    let left: Option<Left> = store.get(keys::LEFT_PLAYING);
    if let Err(e) = store.remove(keys::LEFT_PLAYING) {
        // Kept, it would open at every start.
        log::warn!("what played isn't forgotten, so it isn't opened: {e}");
        return None;
    }
    let left = left?;
    let recent = left.at <= now_ms && now_ms - left.at <= LEFT_FOR_MS;
    let same = Some(left.server.as_str()) == server && Some(left.profile) == profile;
    (recent && same).then(|| route(left.played))
}

fn unix_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

impl AppState {
    /// Keeps what the player's page `route` plays, as the TV hides the app. Written before this
    /// returns: the system may stop the app at any moment from here on.
    pub fn keep_left_playing(&self, route: &Route) {
        let (Some(server), Some(profile), Some(played)) = (self.server(), self.profile(), played(route)) else {
            return;
        };
        let left = Left { server: server.to_string(), profile, at: unix_ms(), played };
        if let Err(e) = self.store().set(keys::LEFT_PLAYING, &left) {
            log::warn!("what plays isn't kept: {e}");
        }
    }

    /// The app shows again, or what played ended: nothing is to be opened at the next start.
    pub fn forget_left_playing(&self) {
        let _ = self.store().remove(keys::LEFT_PLAYING);
    }

    /// The player's page to open over `start`, the page the app starts at: what played when the
    /// system ended the app. Read once; only over Home, which no PIN or question comes before.
    pub fn take_left_playing(&self, start: &Route) -> Option<Route> {
        let left = take(self.store(), self.server(), self.profile(), unix_ms())?;
        let playable = match &left {
            Route::Player(PlayRequest { file: Some(file), .. }) => {
                self.device().drive_at_start().is_some_and(|d| d.readable() && file.starts_with(&d.root))
            }
            _ => true,
        };
        (*start == Route::Home && playable).then_some(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_core::device::scratch_dir;

    const SERVER: &str = "https://pley.example.com";

    fn film() -> Route {
        Route::Player(PlayRequest {
            file_id: Some(7),
            start_ms: Some(605_000),
            audio_index: Some(2),
            subtitle_index: Some(4),
            queue: Some(PlayQueue::Collections(vec![3, 9])),
            paused: true,
            ..PlayRequest::item(70)
        })
    }

    fn keep(store: &Store, what: &Route, at: u64) {
        let left = Left { server: SERVER.into(), profile: 2, at, played: played(what).unwrap() };
        store.set(keys::LEFT_PLAYING, &left).unwrap();
    }

    #[test]
    fn what_played_comes_back_once() {
        let store = Store::open(scratch_dir("left")).unwrap();
        let channel =
            Route::LivePlayer { channel_id: 12, category: LiveCategory::Group("News".into()), pressed_at: 0.0 };
        for what in [film(), channel] {
            keep(&store, &what, 1_000);
            assert_eq!(take(&store, Some(SERVER), Some(2), 61_000), Some(what));
            assert_eq!(take(&store, Some(SERVER), Some(2), 61_000), None);
        }
        assert!(played(&Route::Home).is_none());
    }

    #[test]
    fn not_for_another_profile_or_server_nor_hours_later_and_then_it_is_forgotten() {
        let store = Store::open(scratch_dir("left")).unwrap();
        let at = 10 * LEFT_FOR_MS;
        for (server, profile, now) in [
            (Some(SERVER), Some(3), at),
            (Some(SERVER), None, at),
            (Some("https://other.example.com"), Some(2), at),
            (None, Some(2), at),
            (Some(SERVER), Some(2), at + LEFT_FOR_MS + 1),
            (Some(SERVER), Some(2), at - 1),
        ] {
            keep(&store, &film(), at);
            assert_eq!(take(&store, server, profile, now), None, "{server:?} {profile:?} {now}");
            assert!(store.get_raw(keys::LEFT_PLAYING).is_none());
        }
        // One that doesn't read goes too.
        store.set_raw(keys::LEFT_PLAYING, b"{").unwrap();
        assert_eq!(take(&store, Some(SERVER), Some(2), at), None);
        assert!(store.get_raw(keys::LEFT_PLAYING).is_none());
    }
}

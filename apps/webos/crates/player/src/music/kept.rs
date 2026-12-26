//! What music was playing, kept on the device so it waits, paused where it was, once the app opens
//! again after the system ended it (the Android app's `MusicResume`).
//!
//! It is kept with the saved answers of the profile that played it ([`Snapshots`]), so another
//! profile never gets it and signing out deletes it. The queue is written when it changes, the
//! place in it as it moves; music that was stopped is forgotten. A long queue keeps
//! [`MAX_TRACKS`] tracks around the one playing.

use std::sync::Arc;
use std::time::Duration;

use pley_core::model::{ItemKind, ItemSummary};
use pley_core::store::snapshot_keys;
use pley_core::{Snapshots, Tasks};
use serde::{Deserialize, Serialize};

use super::queue::{MusicQueue, Repeat};

/// The most tracks kept, and how many of them come before the one playing.
const MAX_TRACKS: usize = 500;
const BEHIND: usize = 50;
/// A track left this close to its end starts over: brought back there, it would end at once.
const NEAR_END_MS: i64 = 5_000;
/// How long [`MusicKeeper::settle`] waits for the device's storage. The tests read what was written
/// right after it, on computers that may be busy.
const SETTLE: Duration = Duration::from_millis(if cfg!(test) { 10_000 } else { 300 });

/// What music was playing: the tracks in the order they played, which one, and where in it.
#[derive(Clone, Debug, PartialEq)]
pub struct SavedMusic {
    pub tracks: Vec<ItemSummary>,
    pub index: usize,
    pub position_ms: i64,
    pub repeat: Repeat,
    /// Shuffled, where each track comes in the order the queue was given.
    pub given: Option<Vec<usize>>,
}

/// The queue as written. `written` pairs it with its place: one that was written for another queue
/// says nothing about this one.
#[derive(Serialize, Deserialize)]
struct KeptQueue {
    written: u64,
    tracks: Vec<ItemSummary>,
    given: Option<Vec<usize>>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
struct KeptPlace {
    written: u64,
    index: usize,
    position_ms: i64,
    repeat: Repeat,
}

/// Keeps a profile's music as it plays.
pub struct MusicKeeper {
    snapshots: Arc<Snapshots>,
    server: String,
    profile: i64,
    tasks: Tasks,
    /// The queue's version written last, and which of its tracks were.
    version: Option<u64>,
    from: usize,
    count: usize,
    written: u64,
    place: Option<KeptPlace>,
}

impl MusicKeeper {
    /// Keeps the music `profile` plays from `server`.
    pub fn new(snapshots: Arc<Snapshots>, server: impl Into<String>, profile: i64, tasks: Tasks) -> MusicKeeper {
        MusicKeeper {
            snapshots,
            server: server.into(),
            profile,
            tasks,
            version: None,
            from: 0,
            count: 0,
            written: 0,
            place: None,
        }
    }

    /// Keeps `queue` and where its track is.
    pub fn keep(&mut self, queue: &MusicQueue, position_ms: i64) {
        let tracks = queue.tracks();
        if tracks.is_empty() {
            return;
        }
        // Of a long queue, the tracks kept stay the same while its track is among them: only the
        // place is written then.
        let stays =
            self.version == Some(queue.version()) && (self.from..self.from + self.count).contains(&queue.index());
        if !stays {
            self.count = tracks.len().min(MAX_TRACKS);
            self.from = queue.index().saturating_sub(BEHIND).min(tracks.len() - self.count);
            self.version = Some(queue.version());
            self.written = stamp(self.written);
            let kept = self.from..self.from + self.count;
            let queue = KeptQueue {
                written: self.written,
                tracks: tracks[kept.clone()].to_vec(),
                given: queue.shuffle().then(|| ranks(&queue.given()[kept])),
            };
            self.write(snapshot_keys::MUSIC_QUEUE, queue);
        }
        let place = KeptPlace {
            written: self.written,
            index: queue.index() - self.from,
            position_ms: position_ms.max(0),
            repeat: queue.repeat(),
        };
        if self.place != Some(place) {
            self.place = Some(place);
            self.write(snapshot_keys::MUSIC_PLACE, place);
        }
    }

    /// The music was stopped: nothing of it comes back.
    pub fn forget(&mut self) {
        (self.version, self.place) = (None, None);
        let (snapshots, server, profile) = (self.snapshots.clone(), self.server.clone(), self.profile);
        self.tasks.detach_store(move || {
            for key in [snapshot_keys::MUSIC_QUEUE, snapshot_keys::MUSIC_PLACE] {
                snapshots.remove(&server, profile, key);
            }
        });
    }

    /// Waits until what was kept so far is written, a moment at most: the system may end the app
    /// from here on.
    pub fn settle(&self) {
        let (tx, rx) = std::sync::mpsc::channel();
        self.tasks.detach_store(move || {
            let _ = tx.send(());
        });
        if rx.recv_timeout(SETTLE).is_err() {
            log::warn!("what plays wasn't written in time");
        }
    }

    fn write(&self, key: &'static str, value: impl Serialize + Send + 'static) {
        let (snapshots, server, profile) = (self.snapshots.clone(), self.server.clone(), self.profile);
        self.tasks.detach_store(move || {
            if let Err(e) = snapshots.put(&server, profile, key, &value) {
                log::warn!("what plays not saved: {e}");
            }
        });
    }
}

/// What was kept of the music `profile` played last from `server`; none when nothing was, or it
/// doesn't read.
pub fn saved_music(snapshots: &Snapshots, server: &str, profile: i64) -> Option<SavedMusic> {
    let queue: KeptQueue = snapshots.get(server, profile, snapshot_keys::MUSIC_QUEUE)?;
    // Music's tracks, or a book's parts.
    let kind = queue.tracks.first().map(|t| t.kind).filter(|k| matches!(k, ItemKind::Track | ItemKind::Part))?;
    let fits = queue.tracks.len() <= MAX_TRACKS && queue.tracks.iter().all(|t| t.kind == kind);
    if !fits {
        return None;
    }
    let place = snapshots
        .get::<KeptPlace>(server, profile, snapshot_keys::MUSIC_PLACE)
        .filter(|p| p.written == queue.written && p.index < queue.tracks.len());
    let index = place.map_or(0, |p| p.index);
    let length = queue.tracks[index].duration_ms.filter(|d| *d > 0);
    let position_ms = place
        .map(|p| p.position_ms)
        .filter(|at| *at > 0 && length.is_none_or(|length| *at < length - NEAR_END_MS))
        .unwrap_or(0);
    Some(SavedMusic {
        tracks: queue.tracks,
        index,
        position_ms,
        repeat: place.map_or(Repeat::Off, |p| p.repeat),
        given: queue.given,
    })
}

/// `places` among themselves, from 0: the order given of the part of a long queue that is kept.
fn ranks(places: &[usize]) -> Vec<usize> {
    let mut sorted = places.to_vec();
    sorted.sort_unstable();
    places.iter().map(|p| sorted.partition_point(|s| s < p)).collect()
}

/// A number no queue was written with before `last`, in this run or another.
fn stamp(last: u64) -> u64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    now.max(last + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_base::Waker;
    use pley_core::device::scratch_dir;

    const SERVER: &str = "http://nas:7539";

    fn track(id: i64) -> ItemSummary {
        ItemSummary { id, kind: ItemKind::Track, duration_ms: Some(200_000), ..ItemSummary::default() }
    }

    fn queue(ids: std::ops::Range<i64>, at: usize) -> MusicQueue {
        let mut q = MusicQueue::default();
        q.start(ids.map(track).collect(), at, None);
        q
    }

    struct Kept {
        snapshots: Arc<Snapshots>,
        tasks: Tasks,
    }

    impl Kept {
        fn new(name: &str) -> Kept {
            let snapshots = Arc::new(Snapshots::open(scratch_dir(&format!("music-{name}")).join("snapshots")));
            std::fs::create_dir_all(snapshots.root().parent().unwrap()).unwrap();
            Kept { snapshots, tasks: Tasks::with_threads(1, Waker::noop()) }
        }

        fn keeper(&self, profile: i64) -> MusicKeeper {
            MusicKeeper::new(self.snapshots.clone(), SERVER, profile, self.tasks.clone())
        }

        fn saved(&self, profile: i64) -> Option<SavedMusic> {
            saved_music(&self.snapshots, SERVER, profile)
        }
    }

    fn ids(saved: &SavedMusic) -> Vec<i64> {
        saved.tracks.iter().map(|t| t.id).collect()
    }

    #[test]
    fn a_queue_comes_back_at_its_place_to_the_profile_that_played_it_until_it_is_stopped() {
        let k = Kept::new("trip");
        let mut keeper = k.keeper(1);
        let mut q = queue(1..4, 1);
        q.set_repeat(Repeat::All);
        q.set_shuffle(true, &mut || 0.0);
        keeper.keep(&q, 65_000);
        keeper.settle();
        let saved = k.saved(1).expect("the music was kept");
        assert_eq!((ids(&saved), saved.index, saved.position_ms), (vec![2, 3, 1], 0, 65_000));
        assert_eq!((saved.repeat, saved.given), (Repeat::All, Some(vec![1, 2, 0])));
        assert_eq!(k.saved(2), None, "another profile never gets it");
        keeper.forget();
        keeper.settle();
        assert_eq!(k.saved(1), None);
    }

    #[test]
    fn a_track_left_in_its_last_seconds_starts_over() {
        let k = Kept::new("end");
        let mut keeper = k.keeper(1);
        let q = queue(1..3, 1);
        keeper.keep(&q, 194_999);
        keeper.settle();
        assert_eq!(k.saved(1).map(|s| (s.index, s.position_ms)), Some((1, 194_999)));
        keeper.keep(&q, 195_000);
        keeper.settle();
        assert_eq!(k.saved(1).map(|s| (s.index, s.position_ms)), Some((1, 0)));
    }

    #[test]
    fn a_long_queue_keeps_what_is_around_its_track_and_writes_it_once() {
        let k = Kept::new("long");
        let mut keeper = k.keeper(1);
        let mut q = queue(0..2_000, 1_000);
        keeper.keep(&q, 0);
        keeper.settle();
        let saved = k.saved(1).unwrap();
        assert_eq!((saved.tracks.len(), saved.tracks[0].id, saved.index), (MAX_TRACKS, 950, BEHIND));
        let written = keeper.written;
        q.jump_to(1_449);
        keeper.keep(&q, 5);
        assert_eq!(keeper.written, written, "its track is among those kept: only its place is written");
        q.jump_to(1_990);
        keeper.keep(&q, 7);
        keeper.settle();
        let saved = k.saved(1).unwrap();
        assert_eq!(
            (saved.tracks[saved.index].id, saved.position_ms, saved.tracks.last().unwrap().id),
            (1_990, 7, 1_999)
        );
    }

    #[test]
    fn a_books_parts_are_kept_as_tracks_are_but_never_with_them() {
        let k = Kept::new("book");
        let part = |id| ItemSummary { kind: ItemKind::Part, parent_id: Some(70), ..track(id) };
        let mut q = MusicQueue::default();
        q.start(vec![part(1), part(2)], 1, None);
        let mut keeper = k.keeper(1);
        keeper.keep(&q, 65_000);
        keeper.settle();
        assert_eq!(k.saved(1).map(|s| (ids(&s), s.index, s.position_ms)), Some((vec![1, 2], 1, 65_000)));
        let mixed = KeptQueue { written: u64::MAX, tracks: vec![part(1), track(9)], given: None };
        k.snapshots.put(SERVER, 1, snapshot_keys::MUSIC_QUEUE, &mixed).unwrap();
        assert_eq!(k.saved(1), None);
    }

    #[test]
    fn a_place_of_another_queue_and_what_isnt_music_are_left_out() {
        let k = Kept::new("strays");
        let mut keeper = k.keeper(1);
        keeper.keep(&queue(1..4, 2), 9_000);
        keeper.settle();
        // Ended between the two writes of a new queue.
        let newer = KeptQueue { written: u64::MAX, tracks: vec![track(8), track(9), track(10)], given: None };
        k.snapshots.put(SERVER, 1, snapshot_keys::MUSIC_QUEUE, &newer).unwrap();
        assert_eq!(k.saved(1).map(|s| (ids(&s), s.index, s.position_ms)), Some((vec![8, 9, 10], 0, 0)));
        let mut film = newer;
        film.tracks[1].kind = ItemKind::Movie;
        k.snapshots.put(SERVER, 1, snapshot_keys::MUSIC_QUEUE, &film).unwrap();
        assert_eq!(k.saved(1), None);
        k.snapshots.write(SERVER, 1, snapshot_keys::MUSIC_QUEUE, b"{broken").unwrap();
        assert_eq!(k.saved(1), None);
    }
}

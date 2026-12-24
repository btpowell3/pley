//! The tracks to play and which one plays (the Android app's `MusicQueue`). The queue keeps the
//! order it was given in; shuffled, it plays a permutation of it that starts with the track
//! playing, and unshuffled it goes back to the order given, at the same track. The same track may
//! be in it twice: places, not ids, say which one plays. A book's parts play once, in their order:
//! a queue of them neither shuffles nor repeats.

use pley_core::model::ItemSummary;
use serde::{Deserialize, Serialize};

use super::book::is_book;
use crate::remote::RESTART_AFTER_MS;

/// What plays once the queue's last track ends, or the track itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    /// The queue again, from its first track.
    All,
    /// The same track again. Next and Previous still move.
    One,
}

impl Repeat {
    /// What the Repeat button goes to: the queue, then the track, then nothing.
    pub fn after(self) -> Repeat {
        match self {
            Repeat::Off => Repeat::All,
            Repeat::All => Repeat::One,
            Repeat::One => Repeat::Off,
        }
    }
}

/// Fisher–Yates, `first` kept first; `random` gives numbers in [0, 1).
pub fn shuffled<T: Clone>(list: &[T], first: usize, mut random: impl FnMut() -> f64) -> Vec<T> {
    let mut rest: Vec<T> = list.iter().enumerate().filter(|(i, _)| *i != first).map(|(_, t)| t.clone()).collect();
    for i in (1..rest.len()).rev() {
        let j = ((random() * (i + 1) as f64).floor() as usize).min(i);
        rest.swap(i, j);
    }
    if first < list.len() {
        rest.insert(0, list[first].clone());
    }
    rest
}

/// The queue.
#[derive(Clone, Debug, Default)]
pub struct MusicQueue {
    /// The tracks in the order they play.
    tracks: Vec<ItemSummary>,
    /// Where each of `tracks` is in the order the queue was given.
    given: Vec<usize>,
    index: usize,
    shuffle: bool,
    repeat: Repeat,
    version: u64,
}

impl MusicQueue {
    /// The tracks in the order they play.
    pub fn tracks(&self) -> &[ItemSummary] {
        &self.tracks
    }

    /// Where each of [`MusicQueue::tracks`] is in the order the queue was given.
    pub fn given(&self) -> &[usize] {
        &self.given
    }

    /// Where in [`MusicQueue::tracks`] the current track is.
    pub fn index(&self) -> usize {
        self.index
    }

    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty()
    }

    pub fn current(&self) -> Option<&ItemSummary> {
        self.tracks.get(self.index)
    }

    pub fn shuffle(&self) -> bool {
        self.shuffle
    }

    pub fn repeat(&self) -> Repeat {
        self.repeat
    }

    /// Whether it holds a book's parts.
    pub fn is_book(&self) -> bool {
        is_book(&self.tracks)
    }

    /// Changes with the tracks and their order.
    pub fn version(&self) -> u64 {
        self.version
    }

    /// Whether [`MusicQueue::next`] has a track to go to.
    pub fn has_next(&self) -> bool {
        self.index + 1 < self.tracks.len() || (self.repeat == Repeat::All && !self.tracks.is_empty())
    }

    /// Starts over with `tracks` at `at`; with `random`, shuffled, that track first. What repeats
    /// goes on repeating, but for a book.
    pub fn start(&mut self, tracks: Vec<ItemSummary>, at: usize, random: Option<&mut dyn FnMut() -> f64>) {
        self.given = (0..tracks.len()).collect();
        self.index = at.min(tracks.len().saturating_sub(1));
        self.tracks = tracks;
        self.shuffle = false;
        self.version += 1;
        if self.is_book() {
            self.repeat = Repeat::Off;
        } else if let Some(random) = random {
            self.set_shuffle(true, random);
        }
    }

    /// Starts over with `tracks` as they played, at `at`: shuffled when `given` places each of them
    /// once in the order the queue was given, which Shuffle off goes back to.
    pub fn restore(&mut self, tracks: Vec<ItemSummary>, given: Option<Vec<usize>>, at: usize, repeat: Repeat) {
        self.start(tracks, at, None);
        if self.is_book() {
            return;
        }
        self.repeat = repeat;
        let places = given.filter(|g| {
            let mut sorted = g.clone();
            sorted.sort_unstable();
            sorted.iter().copied().eq(0..self.tracks.len())
        });
        if let Some(places) = places {
            self.given = places;
            self.shuffle = true;
        }
    }

    /// Forgets every track, and what repeats.
    pub fn clear(&mut self) {
        self.start(Vec::new(), 0, None);
        self.repeat = Repeat::Off;
    }

    /// Shuffles: the current track first, the rest after it in a random order. Unshuffles: the
    /// order given, at the same track. A book stays in its order.
    pub fn set_shuffle(&mut self, on: bool, random: &mut dyn FnMut() -> f64) {
        if on == self.shuffle || self.tracks.is_empty() || self.is_book() {
            return;
        }
        let places: Vec<usize> = (0..self.tracks.len()).collect();
        let order = if on {
            shuffled(&places, self.index, random)
        } else {
            let mut order = places;
            order.sort_by_key(|&i| self.given[i]);
            order
        };
        self.index = if on { 0 } else { self.given[self.index] };
        self.tracks = order.iter().map(|&i| self.tracks[i].clone()).collect();
        self.given = order.iter().map(|&i| self.given[i]).collect();
        self.shuffle = on;
        self.version += 1;
    }

    /// What repeats from the track playing on; a queue that has ended stays at its end, and a book
    /// never repeats.
    pub fn set_repeat(&mut self, repeat: Repeat) {
        self.repeat = if self.is_book() { Repeat::Off } else { repeat };
    }

    /// Moves to the next track, the first after the last while the queue repeats; false at the end.
    pub fn go_next(&mut self) -> bool {
        if !self.has_next() {
            return false;
        }
        self.index = if self.index + 1 < self.tracks.len() { self.index + 1 } else { 0 };
        true
    }

    /// Where the track is that plays by itself once this one ends: this one again when it repeats,
    /// else as [`MusicQueue::next`]; none at the end.
    pub fn upcoming(&self) -> Option<usize> {
        match self.repeat {
            _ if self.tracks.is_empty() => None,
            Repeat::One => Some(self.index),
            _ if self.index + 1 < self.tracks.len() => Some(self.index + 1),
            Repeat::All => Some(0),
            Repeat::Off => None,
        }
    }

    /// Moves to [`MusicQueue::upcoming`]; false at the end.
    pub fn advance(&mut self) -> bool {
        let Some(at) = self.upcoming() else { return false };
        self.index = at;
        true
    }

    /// Whether Previous, `position_ms` into the track, starts it again: past 3 s, or on the first
    /// track, before which a queue that repeats has its last.
    pub fn restarts(&self, position_ms: i64) -> bool {
        let wraps = self.repeat == Repeat::All && self.tracks.len() > 1;
        position_ms > RESTART_AFTER_MS || (self.index == 0 && !wraps)
    }

    /// Moves to the track before, the last before the first.
    pub fn go_previous(&mut self) {
        self.index = self.index.checked_sub(1).unwrap_or(self.tracks.len().saturating_sub(1));
    }

    /// Moves to the track at `position`; false when there is none.
    pub fn jump_to(&mut self, position: usize) -> bool {
        if position >= self.tracks.len() {
            return false;
        }
        self.index = position;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn queue(ids: &[i64], at: usize) -> MusicQueue {
        let mut q = MusicQueue::default();
        q.start(ids.iter().map(|&id| ItemSummary { id, ..ItemSummary::default() }).collect(), at, None);
        q
    }

    fn ids(q: &MusicQueue) -> Vec<i64> {
        q.tracks().iter().map(|t| t.id).collect()
    }

    #[test]
    fn shuffle_starts_with_the_track_playing_and_goes_back_to_the_order_at_the_same_one() {
        // The same track twice: its second place is the one playing.
        let mut q = queue(&[1, 2, 1, 4], 2);
        let mut last = || 0.0;
        q.set_shuffle(true, &mut last);
        assert_eq!((ids(&q), q.index(), q.given().to_vec()), (vec![1, 2, 4, 1], 0, vec![2, 1, 3, 0]));
        // On again changes nothing: the shuffle heard so far stays.
        let version = q.version();
        q.set_shuffle(true, &mut last);
        assert_eq!(q.version(), version);
        q.set_shuffle(false, &mut last);
        assert_eq!((ids(&q), q.index()), (vec![1, 2, 1, 4], 2));
    }

    #[test]
    fn repeating_the_queue_goes_round_its_ends() {
        let mut q = queue(&[1, 2, 3], 2);
        assert!(!q.has_next() && q.upcoming().is_none() && !q.go_next());
        q.set_repeat(Repeat::All);
        assert!(q.has_next());
        assert_eq!(q.upcoming(), Some(0));
        assert!(q.go_next());
        assert_eq!(q.index(), 0);
        assert!(!q.restarts(3_000) && q.restarts(3_001));
        q.go_previous();
        assert_eq!(q.index(), 2);
        // One track: nothing before it but itself.
        let mut one = queue(&[1], 0);
        one.set_repeat(Repeat::All);
        assert_eq!((one.restarts(0), one.upcoming()), (true, Some(0)));
    }

    #[test]
    fn repeating_the_track_plays_it_again_and_next_still_moves() {
        let mut q = queue(&[1, 2], 0);
        q.set_repeat(Repeat::One);
        assert!(q.advance());
        assert_eq!(q.index(), 0);
        assert!(q.go_next());
        assert_eq!(q.index(), 1);
        assert!(!q.has_next(), "the queue doesn't repeat");
        assert!(!q.restarts(0));
        q.go_previous();
        assert!(q.restarts(0));
        assert_eq!(
            [Repeat::Off.after(), Repeat::All.after(), Repeat::One.after()],
            [Repeat::All, Repeat::One, Repeat::Off]
        );
    }

    #[test]
    fn what_repeats_goes_on_with_new_music_and_goes_with_the_queue() {
        let mut q = queue(&[1], 0);
        q.set_repeat(Repeat::All);
        q.start(vec![ItemSummary::default(); 2], 0, None);
        assert_eq!(q.repeat(), Repeat::All);
        q.clear();
        assert_eq!((q.repeat(), q.len(), q.upcoming()), (Repeat::Off, 0, None));
    }

    #[test]
    fn a_queue_comes_back_as_it_played() {
        let mut q = queue(&[], 0);
        let tracks = || [3, 1, 2].map(|id| ItemSummary { id, ..ItemSummary::default() }).to_vec();
        q.restore(tracks(), Some(vec![2, 0, 1]), 1, Repeat::All);
        assert_eq!((ids(&q), q.index(), q.shuffle(), q.repeat()), (vec![3, 1, 2], 1, true, Repeat::All));
        q.set_shuffle(false, &mut || 0.0);
        assert_eq!((ids(&q), q.index()), (vec![1, 2, 3], 0));
        // Places that aren't each track's own once: the order they come in is the order given.
        q.restore(tracks(), Some(vec![0, 0, 1]), 9, Repeat::Off);
        assert_eq!((ids(&q), q.index(), q.shuffle()), (vec![3, 1, 2], 2, false));
    }
}

//! An audiobook in the music player, as on Android: its parts are a queue that plays once and in
//! its order; a part with chapters is gone through by them; and books play at a speed of their own,
//! kept on the device, while music plays as recorded.

use pley_core::model::{Chapter, ItemKind, ItemSummary, chapter_at, playable_chapters};

use crate::remote::RESTART_AFTER_MS;

/// The speeds a book plays at, in the order Speed goes through them.
pub const BOOK_SPEEDS: [f32; 6] = [1.0, 1.25, 1.5, 1.8, 2.0, 0.8];
/// How far a book's back and forward buttons go.
pub const BOOK_BACK_MS: i64 = 15_000;
pub const BOOK_FORWARD_MS: i64 = 30_000;
/// The next chapter is looked for this soon at least, and this late at most, should the engine's
/// clock and the app's drift.
const CHAPTER_SLACK_MS: i64 = 250;
const CHAPTER_CHECK_MS: i64 = 60_000;

/// The speed Speed goes to from `speed`.
pub fn speed_after(speed: f32) -> f32 {
    let at = BOOK_SPEEDS.iter().position(|s| *s == speed);
    BOOK_SPEEDS[at.map_or(0, |i| (i + 1) % BOOK_SPEEDS.len())]
}

/// The speed offered nearest to one that was kept.
pub fn nearest_speed(kept: f32) -> f32 {
    if !kept.is_finite() {
        return BOOK_SPEEDS[0];
    }
    BOOK_SPEEDS.into_iter().min_by(|a, b| (a - kept).abs().total_cmp(&(b - kept).abs())).unwrap_or(BOOK_SPEEDS[0])
}

/// Whether `tracks` are a book's parts, not music.
pub fn is_book(tracks: &[ItemSummary]) -> bool {
    tracks.first().is_some_and(|t| t.kind == ItemKind::Part)
}

/// The chapters of the part playing, by start; none for music, and for a part of one chapter.
#[derive(Debug, Default)]
pub(super) struct Chapters {
    /// The part they are of, once read or being read.
    pub of: Option<i64>,
    list: Vec<Chapter>,
}

impl Chapters {
    /// Those of `part`, still to be read.
    pub fn of(part: Option<i64>) -> Chapters {
        Chapters { of: part, list: Vec::new() }
    }

    /// The part's file says it has `chapters`.
    pub fn read(&mut self, chapters: &[Chapter]) {
        self.list = playable_chapters(chapters);
    }

    pub fn list(&self) -> &[Chapter] {
        &self.list
    }

    /// Which one `position_ms` is in; none before the first.
    pub fn at(&self, position_ms: i64) -> Option<usize> {
        chapter_at(&self.list, position_ms)
    }

    /// Where the chapter after `position_ms` starts, the first before it.
    pub fn next_start(&self, position_ms: i64) -> Option<i64> {
        self.list.get(self.at(position_ms).map_or(0, |i| i + 1)).map(|c| c.start_ms)
    }

    /// Where Previous goes from `position_ms`: the chapter's start, or within its first 3 s the
    /// start of the one before. None from there in the first chapter, and before it.
    pub fn previous_start(&self, position_ms: i64) -> Option<i64> {
        let at = self.at(position_ms)?;
        let start = self.list[at].start_ms;
        if position_ms - start > RESTART_AFTER_MS {
            return Some(start);
        }
        at.checked_sub(1).map(|i| self.list[i].start_ms)
    }

    /// How long until the next chapter starts, playing on from `position_ms` at `speed`.
    pub fn next_in(&self, position_ms: i64, speed: f32) -> Option<i64> {
        let left = self.next_start(position_ms)? - position_ms;
        Some(((left as f64 / f64::from(speed)) as i64).clamp(CHAPTER_SLACK_MS, CHAPTER_CHECK_MS))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speed_goes_round_the_speeds_offered_and_a_kept_one_is_the_nearest() {
        let mut speed = 1.0;
        let round: Vec<f32> = (0..6)
            .map(|_| {
                speed = speed_after(speed);
                speed
            })
            .collect();
        assert_eq!(round, [1.25, 1.5, 1.8, 2.0, 0.8, 1.0]);
        assert_eq!([nearest_speed(1.75), nearest_speed(9.0), nearest_speed(f32::NAN)], [1.8, 2.0, 1.0]);
    }

    #[test]
    fn previous_and_next_go_by_chapter() {
        let chapter = |start_ms, end_ms| Chapter { start_ms, end_ms, ..Chapter::default() };
        let chapters = vec![chapter(10_000, 60_000), chapter(60_000, 90_000)];
        let mut c = Chapters::of(Some(4));
        assert_eq!((c.at(70_000), c.next_start(0), c.previous_start(70_000)), (None, None, None));
        c.read(&chapters);
        assert_eq!((c.next_start(0), c.next_start(20_000), c.next_start(60_000)), (Some(10_000), Some(60_000), None));
        assert_eq!(c.previous_start(63_001), Some(60_000), "past its first 3 s, the chapter again");
        assert_eq!(c.previous_start(62_000), Some(10_000));
        assert_eq!((c.previous_start(12_000), c.previous_start(4_000)), (None, None), "the part's own rule");
        assert_eq!(c.next_in(20_000, 2.0), Some(20_000));
        assert_eq!(c.next_in(59_700, 1.0), Some(300));
        assert_eq!(c.next_in(59_760, 1.0), None, "it counts as the next already");
    }
}

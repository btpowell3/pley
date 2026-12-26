//! Audiobooks: who wrote and reads one, its chapters, and a book on its way to the player.

use serde::{Deserialize, Serialize};

use super::{Chapter, ItemKind, ItemSummary, nd};

/// A seek to a chapter's start may land this long before it, and still counts as in it.
const CHAPTER_EARLY_MS: i64 = 250;

/// An audiobook's people and series, from its first part's tags, else its
/// folders (apps/server/src/catalog.rs, `Book`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Book {
    /// "Unknown Author" when nothing says.
    #[serde(default, deserialize_with = "nd")]
    pub authors: Vec<String>,
    /// Who reads it; may be empty.
    #[serde(default, deserialize_with = "nd")]
    pub narrators: Vec<String>,
    pub series: Option<String>,
    /// The book's place in its series: 2, or 2.5 between two books.
    pub series_index: Option<f64>,
}

/// The chapters a part is gone through by, by start: those with a length, and
/// none for a part of one chapter.
pub fn playable_chapters(chapters: &[Chapter]) -> Vec<Chapter> {
    let mut out: Vec<Chapter> = chapters.iter().filter(|c| c.end_ms > c.start_ms).cloned().collect();
    out.sort_by_key(|c| c.start_ms);
    if out.len() < 2 { Vec::new() } else { out }
}

/// Which of `chapters` (by start) `position_ms` is in; none before the first.
pub fn chapter_at(chapters: &[Chapter], position_ms: i64) -> Option<usize> {
    chapters.iter().rposition(|c| c.start_ms <= position_ms + CHAPTER_EARLY_MS)
}

/// The parts of a book's children, in the order they play.
pub fn parts_of(children: &[ItemSummary]) -> Vec<ItemSummary> {
    children.iter().filter(|p| p.kind == ItemKind::Part).cloned().collect()
}

/// Where a part goes on from: where it was left, or its start once heard to its end.
pub fn left_at(part: &ItemSummary) -> i64 {
    if part.user_state.watched { 0 } else { part.user_state.position_ms.max(0) }
}

/// A book on its way to the player: its parts, which play once and in their
/// order, and where to start.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BookQueue {
    /// The audiobook.
    pub id: i64,
    pub title: String,
    /// Its writers, as listings name them: "A, B"; empty when nobody is named.
    pub author: String,
    pub poster_url: Option<String>,
    /// Every part in order, with its `duration_ms`; its chapters are its file's
    /// (`files[0].chapters` of its details, through [`playable_chapters`]).
    pub parts: Vec<ItemSummary>,
    /// The part to start at, a place in `parts`.
    pub start: usize,
    /// The place in that part, in ms.
    pub from_ms: i64,
}

impl BookQueue {
    /// `book` with its `parts` from the one at `start`, `from_ms` into it; none without parts.
    pub fn at(book: &ItemSummary, parts: Vec<ItemSummary>, start: usize, from_ms: i64) -> Option<BookQueue> {
        if parts.is_empty() {
            return None;
        }
        Some(BookQueue {
            id: book.id,
            title: book.title.clone(),
            author: book.authors.join(", "),
            poster_url: book.poster_url.clone(),
            start: start.min(parts.len() - 1),
            parts,
            from_ms: from_ms.max(0),
        })
    }

    /// `book` from where the profile is in it: `next`, the server's on-deck part, where it was
    /// left; the first part when there's none.
    pub fn resumed(book: &ItemSummary, parts: Vec<ItemSummary>, next: Option<&ItemSummary>) -> Option<BookQueue> {
        let start = next.and_then(|n| parts.iter().position(|p| p.id == n.id));
        // The on-deck answer is the newer of the two: the book may have been heard elsewhere since.
        let from_ms = if start.is_some() { next.map_or(0, left_at) } else { parts.first().map_or(0, left_at) };
        BookQueue::at(book, parts, start.unwrap_or(0), from_ms)
    }

    /// The part it starts at.
    pub fn first(&self) -> Option<&ItemSummary> {
        self.parts.get(self.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::UserState;

    fn chapter(start_ms: i64, end_ms: i64) -> Chapter {
        Chapter { start_ms, end_ms, ..Chapter::default() }
    }

    fn part(id: i64, position_ms: i64, watched: bool) -> ItemSummary {
        ItemSummary {
            id,
            kind: ItemKind::Part,
            duration_ms: Some(1_000_000),
            user_state: UserState { position_ms, watched, ..UserState::default() },
            ..ItemSummary::default()
        }
    }

    fn book() -> ItemSummary {
        ItemSummary {
            id: 9,
            kind: ItemKind::Audiobook,
            title: "The Salt Road".into(),
            authors: vec!["Mira Voss".into(), "Edwin Hale".into()],
            ..ItemSummary::default()
        }
    }

    #[test]
    fn chapters_are_gone_through_by_start_and_only_when_there_are_two() {
        let read = playable_chapters(&[chapter(60_000, 90_000), chapter(0, 60_000), chapter(90_000, 90_000)]);
        assert_eq!(read, [chapter(0, 60_000), chapter(60_000, 90_000)]);
        assert!(playable_chapters(&[chapter(0, 60_000)]).is_empty());
        let late = [chapter(10_000, 60_000), chapter(60_000, 90_000)];
        assert_eq!(chapter_at(&late, 5_000), None, "an introduction without a mark");
        assert_eq!(chapter_at(&late, 59_000), Some(0));
        assert_eq!(chapter_at(&late, 59_800), Some(1), "a seek to its start lands just before it");
        assert_eq!(chapter_at(&[], 5_000), None);
    }

    #[test]
    fn a_book_goes_on_at_the_part_and_place_the_server_says() {
        let parts = vec![part(1, 0, true), part(2, 40_000, false), part(3, 0, false)];
        let queue = BookQueue::resumed(&book(), parts.clone(), Some(&part(2, 70_000, false))).unwrap();
        assert_eq!((queue.id, queue.start, queue.from_ms), (9, 1, 70_000));
        assert_eq!(queue.author, "Mira Voss, Edwin Hale");
        assert_eq!(queue.first().map(|p| p.id), Some(2));
        // Heard to its end: from its start. An on-deck part it doesn't have: from the first.
        let again = BookQueue::resumed(&book(), parts.clone(), Some(&part(1, 900_000, true))).unwrap();
        assert_eq!((again.start, again.from_ms), (0, 0));
        let odd = BookQueue::resumed(&book(), parts.clone(), Some(&part(77, 5_000, false))).unwrap();
        assert_eq!((odd.start, odd.from_ms), (0, 0));
        assert_eq!(BookQueue::at(&book(), parts, 12, -5).map(|q| (q.start, q.from_ms)), Some((2, 0)));
        assert_eq!(BookQueue::at(&book(), Vec::new(), 0, 0), None);
    }
}

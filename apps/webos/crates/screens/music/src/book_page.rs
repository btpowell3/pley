//! What an audiobook's page says, worked out from the server's answers (Android's `BookPages.kt`):
//! its series, who wrote and reads it, its length and parts, how far the profile is in it, and the
//! lines of its list, the parts or the chapters of a book in one file.

use pley_core::format::{format_clock, format_duration, format_time_left};
use pley_core::model::{Chapter, ItemDetail, ItemSummary};
use pley_i18n::t;

/// The page's words.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BookPage {
    /// "The Tidewatch, book 2", else "Audiobook": the line above the title.
    pub kicker: String,
    /// "By A and B"; empty when nobody is named.
    pub byline: String,
    /// "Read by C"; empty when nobody is named.
    pub read_by: String,
    /// "2019 · 5h 12m · 6 parts" (the parts when there are several).
    pub meta: String,
    pub summary: String,
    /// Part way through: how far. None before it is started and once it is finished.
    pub progress: Option<Progress>,
    /// Every part was heard to its end: Play says Listen again.
    pub finished: bool,
    /// "Up to Part 3", the part Play goes on from; empty unless part way through several.
    pub up_to: String,
    pub rows: Vec<BookRow>,
}

/// How far a book is heard.
#[derive(Clone, Debug, PartialEq)]
pub struct Progress {
    /// 0 to 1.
    pub fraction: f32,
    /// "37% heard · 7h 2m left".
    pub line: String,
}

/// A line of a book's list.
#[derive(Clone, Debug, PartialEq)]
pub struct BookRow {
    pub number: String,
    pub title: String,
    /// "1:02:10": a part's length, or where a chapter starts.
    pub time: String,
    pub plays: RowPlays,
}

/// What a line plays the book from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowPlays {
    /// The part of this id, at this place in the book, heard to its end or not.
    Part { id: i64, at: usize, heard: bool },
    /// The place in the book's one part where a chapter starts, in ms.
    Chapter(i64),
}

impl BookPage {
    /// Part way through: Play says Resume, and From the start is offered.
    pub fn started(&self) -> bool {
        self.progress.is_some()
    }

    /// Its list is of chapters.
    pub fn chapters(&self) -> bool {
        matches!(self.rows.first(), Some(BookRow { plays: RowPlays::Chapter(_), .. }))
    }
}

/// Names as people say them: "A", "A and B", "A, B and C". Chinese and Japanese, whose "and" is in
/// their own writing, list them with "、" and no spaces.
fn join_names(names: &[String]) -> String {
    let and = t!("book.pages.and");
    let own_writing = and.chars().any(|c| matches!(c, '\u{3000}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}'));
    match names {
        [] => String::new(),
        [one] => one.clone(),
        _ if own_writing => names.join("、"),
        [first @ .., last] => format!("{} {and} {last}", first.join(", ")),
    }
}

/// A book's place in its series, as short as it says it: "2", "2.5" ("2,5" in French).
fn place_of(place: f64) -> String {
    let short = |digits: usize| {
        let scale = 10f64.powi(digits as i32);
        ((place * scale).round() / scale - place).abs() < 0.001
    };
    pley_i18n::decimal(place, (0..2).find(|d| short(*d)).unwrap_or(2))
}

/// How much of a book has been heard, in ms: the parts heard to their end, and how far it is in
/// the others.
fn heard_ms(parts: &[ItemSummary]) -> i64 {
    parts
        .iter()
        .map(|p| {
            let length = p.duration_ms.unwrap_or(0).max(0);
            let at = p.user_state.position_ms.max(0);
            match (p.user_state.watched, length) {
                (true, _) => length,
                (false, 0) => at,
                (false, _) => at.min(length),
            }
        })
        .sum()
}

/// The page of `book` with its `parts`, the part the server says Play goes on from (`next`), and
/// the `chapters` of its one part (none for a book of several, or a file without).
pub fn book_page(
    book: &ItemDetail,
    parts: &[ItemSummary],
    next: Option<&ItemSummary>,
    chapters: &[Chapter],
) -> BookPage {
    let about = book.book.as_ref();
    let total = book.duration_ms.filter(|d| *d > 0).unwrap_or_else(|| parts.iter().filter_map(|p| p.duration_ms).sum());
    let heard = heard_ms(parts);
    let finished = !parts.is_empty() && parts.iter().all(|p| p.user_state.watched);
    let series = about.and_then(|b| b.series.as_deref()).filter(|s| !s.trim().is_empty());
    let kicker = match (series, about.and_then(|b| b.series_index)) {
        (Some(series), Some(place)) => t!("book.pages.inSeries", series = series, place = place_of(place)),
        (Some(series), None) => series.to_string(),
        _ => t!("book.kind").to_string(),
    };
    let authors = about.map(|b| &b.authors).filter(|a| !a.is_empty()).unwrap_or(&book.authors);
    let narrators = about.map_or(&[][..], |b| &b.narrators);
    let named = |names: &[String], line: &dyn Fn(String) -> String| {
        if names.is_empty() { String::new() } else { line(join_names(names)) }
    };
    let meta = [
        book.year.map(|y| y.to_string()),
        Some(format_duration(Some(total).filter(|t| *t > 0))).filter(|d| !d.is_empty()),
        (parts.len() > 1).then(|| t!("book.count.parts", count = parts.len())),
    ];
    let progress = (!finished && heard > 0 && total > 0).then(|| {
        let fraction = (heard as f64 / total as f64).clamp(0.0, 1.0);
        // Never all of it before its end.
        let percent = ((fraction * 100.0).floor() as i64).min(99);
        let left = format_time_left(heard, Some(total));
        let line = [t!("book.pages.percentHeard", percent = percent), left];
        Progress {
            fraction: fraction as f32,
            line: line.into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · "),
        }
    });
    BookPage {
        kicker,
        byline: named(authors, &|names| t!("book.pages.by", names = names)),
        read_by: named(narrators, &|names| t!("book.pages.readBy", names = names)),
        meta: meta.into_iter().flatten().collect::<Vec<_>>().join(" · "),
        summary: book.summary.summary.as_deref().unwrap_or("").trim().to_string(),
        up_to: next
            .filter(|_| progress.is_some() && parts.len() > 1)
            .map(|n| t!("book.pages.upTo", part = n.title))
            .unwrap_or_default(),
        progress,
        finished,
        rows: if parts.len() == 1 && chapters.len() > 1 { chapter_rows(chapters) } else { part_rows(parts) },
    }
}

fn part_rows(parts: &[ItemSummary]) -> Vec<BookRow> {
    parts
        .iter()
        .enumerate()
        .map(|(at, p)| BookRow {
            number: p.index.unwrap_or(at as i64 + 1).to_string(),
            title: p.title.clone(),
            time: p.duration_ms.filter(|d| *d > 0).map(|d| format_clock(Some(d))).unwrap_or_default(),
            plays: RowPlays::Part { id: p.id, at, heard: p.user_state.watched },
        })
        .collect()
}

/// The chapters by number and name, "Chapter 3" for one without.
fn chapter_rows(chapters: &[Chapter]) -> Vec<BookRow> {
    chapters
        .iter()
        .enumerate()
        .map(|(at, c)| BookRow {
            number: (at + 1).to_string(),
            title: match c.title.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
                Some(title) => title.to_string(),
                None => t!("book.pages.chapter", number = at + 1),
            },
            time: format_clock(Some(c.start_ms)),
            plays: RowPlays::Chapter(c.start_ms),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_core::model::{Book, ItemKind, UserState};
    use pley_i18n::{Language, with_language};

    const HOUR: i64 = 3_600_000;

    fn part(id: i64, hours: i64, position_ms: i64, watched: bool) -> ItemSummary {
        ItemSummary {
            id,
            kind: ItemKind::Part,
            title: format!("Part {id}"),
            index: Some(id),
            duration_ms: Some(hours * HOUR),
            user_state: UserState { position_ms, watched, ..UserState::default() },
            ..ItemSummary::default()
        }
    }

    fn book(total: i64) -> ItemDetail {
        let mut d = ItemDetail::default();
        d.summary.kind = ItemKind::Audiobook;
        d.summary.title = "The Salt Road".into();
        d.summary.year = Some(2019);
        d.summary.duration_ms = Some(total);
        d.summary.authors = vec!["Mira Voss".into()];
        d.book =
            Some(Book { authors: vec!["Mira Voss".into()], narrators: vec!["Edwin Hale".into()], ..Book::default() });
        d
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|n| n.to_string()).collect()
    }

    #[test]
    fn a_book_part_way_says_how_far_and_where_play_goes_on() {
        let parts = [part(1, 1, 0, true), part(2, 1, HOUR / 2, false), part(3, 2, 0, false)];
        let page = book_page(&book(4 * HOUR), &parts, Some(&parts[1]), &[]);
        assert_eq!(page.kicker, "Audiobook");
        assert_eq!((page.byline.as_str(), page.read_by.as_str()), ("By Mira Voss", "Read by Edwin Hale"));
        assert_eq!(page.meta, "2019 · 4h · 3 parts");
        let progress = page.progress.as_ref().unwrap();
        assert_eq!(progress.fraction, 0.375);
        assert_eq!(progress.line, format!("37% heard · {}", format_time_left(3 * HOUR / 2, Some(4 * HOUR))));
        assert_eq!(page.up_to, "Up to Part 2");
        assert!(page.started() && !page.finished && !page.chapters());
        assert_eq!(page.rows[1].plays, RowPlays::Part { id: 2, at: 1, heard: false });
        assert_eq!((page.rows[0].number.as_str(), page.rows[0].time.as_str()), ("1", "1:00:00"));
    }

    #[test]
    fn a_book_is_never_all_heard_before_its_end() {
        let nearly = [part(1, 1, HOUR - 1, false)];
        let page = book_page(&book(HOUR), &nearly, None, &[]);
        assert!(page.progress.unwrap().line.starts_with("99% heard"));
        let done = [part(1, 1, 0, true), part(2, 1, 0, true)];
        let page = book_page(&book(2 * HOUR), &done, Some(&done[0]), &[]);
        assert!(page.finished && !page.started());
        assert_eq!(page.up_to, "");
        // Nothing heard, and nothing known of its parts yet.
        let fresh = book_page(&book(2 * HOUR), &[], None, &[]);
        assert!(!fresh.finished && !fresh.started() && fresh.rows.is_empty());
        assert_eq!(fresh.meta, "2019 · 2h");
    }

    #[test]
    fn a_series_names_the_books_place_and_people_are_joined_as_said() {
        let mut d = book(HOUR);
        d.book = Some(Book {
            authors: names(&["A", "B"]),
            narrators: names(&["C", "D", "E"]),
            series: Some("The Tidewatch".into()),
            series_index: Some(2.0),
        });
        let page = book_page(&d, &[], None, &[]);
        assert_eq!(page.kicker, "The Tidewatch, book 2");
        assert_eq!((page.byline.as_str(), page.read_by.as_str()), ("By A and B", "Read by C, D and E"));
        with_language(Language::Fr, || {
            d.book.as_mut().unwrap().series_index = Some(2.5);
            assert_eq!(book_page(&d, &[], None, &[]).kicker, "The Tidewatch, tome 2,5");
        });
        with_language(Language::Ja, || assert!(book_page(&d, &[], None, &[]).read_by.contains("C、D、E")));
        d.book.as_mut().unwrap().series_index = None;
        assert_eq!(book_page(&d, &[], None, &[]).kicker, "The Tidewatch");
        // A server that names writers on the book alone.
        d.book = None;
        assert_eq!(book_page(&d, &[], None, &[]).byline, "By Mira Voss");
        assert_eq!(place_of(1.25), "1.25");
    }

    #[test]
    fn a_book_in_one_file_lists_its_chapters() {
        let chapter = |start_ms, end_ms, title: Option<&str>| Chapter {
            start_ms,
            end_ms,
            title: title.map(Into::into),
            ..Chapter::default()
        };
        let chapters = [chapter(0, 60_000, Some(" Opening ")), chapter(60_000, HOUR, None)];
        let page = book_page(&book(HOUR), &[part(1, 1, 0, false)], None, &chapters);
        assert!(page.chapters());
        let lines: Vec<(&str, &str, &str)> =
            page.rows.iter().map(|r| (r.number.as_str(), r.title.as_str(), r.time.as_str())).collect();
        assert_eq!(lines, [("1", "Opening", "0:00"), ("2", "Chapter 2", "1:00")]);
        assert_eq!(page.rows[1].plays, RowPlays::Chapter(60_000));
        assert_eq!(page.meta, "2019 · 1h", "one part isn't counted");
        // Several parts are listed as parts, whatever chapters they have.
        let several = book_page(&book(2 * HOUR), &[part(1, 1, 0, false), part(2, 1, 0, false)], None, &chapters);
        assert!(!several.chapters());
    }
}

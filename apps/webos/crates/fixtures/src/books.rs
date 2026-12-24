//! The audiobooks library ([`ids::AUDIOBOOKS`]): a few invented books, one of each kind a book's
//! page tells apart: several parts, one file with chapters, one without, of a series, half heard,
//! finished, and one nobody is named on.

use crate::catalog::{BASE_TIME, DAY, FILE_BASE, HOUR, audio_file, image, sort_title};
use crate::ids;
use crate::media::Clip;
use crate::model::{Book, Chapter, ItemDetail, Kind};

/// The series two and a half of the books are of.
const SERIES: &str = "The Tidewatch";

/// A book as the shelf has it.
struct Volume {
    id: i64,
    title: &'static str,
    authors: &'static [&'static str],
    narrators: &'static [&'static str],
    /// Its place in [`SERIES`].
    place: Option<f64>,
    year: Option<i64>,
    genre: &'static str,
    summary: Option<&'static str>,
    /// Its parts' lengths, in ms.
    parts: &'static [i64],
    /// Where each chapter of a book in one file starts, and its name.
    chapters: &'static [(i64, Option<&'static str>)],
}

const VOLUMES: [Volume; 7] = [
    Volume {
        id: ids::BOOK,
        title: "The Salt Road",
        authors: &["Mira Voss"],
        narrators: &["Edwin Hale"],
        place: None,
        year: Some(2019),
        genre: "Adventure",
        summary: Some(
            "A cartographer follows a trade route nobody has walked for a century, and finds that the towns \
             on it are still waiting for the last caravan. Nothing here is a real book: Pley's fixture \
             server made it up.",
        ),
        parts: &[3_012_000, 2_874_000, 3_305_000, 2_991_000, 3_140_000, 2_702_000],
        chapters: &[],
    },
    Volume {
        id: ids::BOOK_FINISHED,
        title: "The Harbor Bell",
        authors: &["Ines Carrow", "Paul Ferrant"],
        narrators: &["Edwin Hale", "Noor Adeyemi", "Lena Birch"],
        place: Some(1.0),
        year: Some(2021),
        genre: "Mystery",
        summary: Some("The bell of a drowned village rings every night at two, and one night somebody answers."),
        parts: &[7_260_000, 6_840_000, 8_015_000],
        chapters: &[],
    },
    Volume {
        id: ids::BOOK_CHAPTERS,
        title: "A Lantern for the Deep",
        authors: &["Ines Carrow", "Paul Ferrant"],
        narrators: &["Noor Adeyemi"],
        place: Some(2.0),
        year: Some(2023),
        genre: "Mystery",
        summary: Some("The keeper of the Tidewatch goes down to the village, and the lantern stays lit."),
        parts: &[27_480_000],
        chapters: &[
            (0, Some("Opening Credits")),
            (42_000, Some("The Keeper's Log")),
            (3_180_000, None),
            (6_744_000, Some("What the Divers Brought Up")),
            (10_260_000, Some("Low Water")),
            (13_902_000, None),
            (17_430_000, Some("The Second Lantern")),
            (21_084_000, Some("Everyone Who Ever Rang the Bell, in the Order They Rang It")),
            (27_401_000, Some("End Credits")),
        ],
    },
    Volume {
        id: ids::BOOK_BETWEEN,
        title: "The Quiet Fleet",
        authors: &["Ines Carrow"],
        narrators: &["Noor Adeyemi"],
        place: Some(2.5),
        year: Some(2024),
        genre: "Mystery",
        summary: None,
        parts: &[5_520_000],
        chapters: &[],
    },
    Volume {
        id: ids::BOOK_UNKNOWN,
        title: "Notes Toward a Complete Catalog of the Lighthouses of the Northern Coast",
        // What the server says of a book nothing names a writer of.
        authors: &["Unknown Author"],
        narrators: &[],
        place: None,
        year: None,
        genre: "History",
        summary: None,
        parts: &[4_020_000, 3_960_000],
        chapters: &[],
    },
    Volume {
        id: ids::BOOK_SHORT,
        title: "Three Short Tales",
        authors: &["Tomas Reed"],
        narrators: &["Lena Birch"],
        place: None,
        year: Some(2017),
        genre: "Short Stories",
        summary: Some("A tale of rain, a tale of snow and a tale of neither."),
        parts: &[Clip::Sdr1080.duration_ms(); 3],
        chapters: &[],
    },
    Volume {
        id: ids::BOOK_SHORT_CHAPTERS,
        title: "One Minute by the Sea",
        authors: &["Tomas Reed"],
        narrators: &["Lena Birch"],
        place: None,
        year: Some(2018),
        genre: "Short Stories",
        summary: None,
        parts: &[Clip::Sdr1080.duration_ms()],
        chapters: &[(0, Some("Ebb")), (ids::BOOK_SHORT_CHAPTER_2_MS, Some("Slack Water")), (13_000, Some("Flood"))],
    },
];

/// The books with their parts, in the order they were added, newest first.
pub(crate) fn shelf() -> Vec<(ItemDetail, Vec<ItemDetail>)> {
    let mut part = ids::PART;
    VOLUMES
        .iter()
        .enumerate()
        .map(|(n, v)| {
            let added = BASE_TIME - 2 * DAY - n as i64 * 31 * HOUR;
            let parts: Vec<ItemDetail> = (0..v.parts.len())
                .map(|at| {
                    part += 1;
                    part_of(v, at, part - 1, added)
                })
                .collect();
            (book_of(v, added), parts)
        })
        .collect()
}

fn names(list: &[&str]) -> Vec<String> {
    list.iter().map(|n| n.to_string()).collect()
}

fn book_of(v: &Volume, added: i64) -> ItemDetail {
    let mut book = ItemDetail::new(v.id, ids::AUDIOBOOKS, Kind::Audiobook, v.title, sort_title(v.title), added);
    let b = &mut book.base;
    b.year = v.year;
    b.duration_ms = Some(v.parts.iter().sum());
    b.poster_url = Some(image(v.id, "poster", added));
    b.leaf_count = Some(v.parts.len() as i64);
    b.summary = v.summary.map(Into::into);
    b.authors = names(v.authors);
    book.genres = vec![v.genre.to_string()];
    book.book = Some(Book {
        authors: names(v.authors),
        narrators: names(v.narrators),
        series: v.place.map(|_| SERIES.to_string()),
        series_index: v.place,
    });
    book
}

/// The part of `v` at `at`: "Part 2", or the book's own title when it is the only one.
fn part_of(v: &Volume, at: usize, id: i64, added: i64) -> ItemDetail {
    let number = at as i64 + 1;
    let title = if v.parts.len() == 1 { v.title.to_string() } else { format!("Part {number}") };
    let mut file = audio_file(id + FILE_BASE, &format!("{title}.m4b"), v.parts[at]);
    file.chapters = v
        .chapters
        .iter()
        .enumerate()
        .map(|(n, (start, name))| Chapter {
            start_ms: *start,
            end_ms: v.chapters.get(n + 1).map_or(v.parts[at], |next| next.0),
            title: name.map(Into::into),
            thumb_url: None,
        })
        .collect();
    let mut part = ItemDetail::new(id, ids::AUDIOBOOKS, Kind::Part, &title, &format!("part {number:010}"), added);
    let b = &mut part.base;
    b.year = v.year;
    b.index = Some(number);
    b.parent_id = Some(v.id);
    b.parent_title = Some(v.title.to_string());
    b.duration_ms = Some(v.parts[at]);
    b.poster_url = Some(image(v.id, "poster", added));
    part.files = vec![file];
    part
}

/// How far a part has to be heard to count as heard to its end: its last 30 seconds, or its last
/// tenth when that is shorter.
pub(crate) fn heard_from(duration_ms: i64) -> i64 {
    duration_ms - (30_000).min(duration_ms / 10)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shelf_has_one_book_of_each_kind() {
        let shelf = shelf();
        let ids: Vec<i64> = shelf.iter().map(|(b, _)| b.id()).collect();
        assert_eq!(
            ids,
            [
                ids::BOOK,
                ids::BOOK_FINISHED,
                ids::BOOK_CHAPTERS,
                ids::BOOK_BETWEEN,
                ids::BOOK_UNKNOWN,
                ids::BOOK_SHORT,
                ids::BOOK_SHORT_CHAPTERS
            ]
        );
        assert_eq!(shelf[0].1[0].id(), ids::PART);
        assert_eq!(shelf[0].1.len(), 6);
        assert!(ids::BOOK_LEFT_AT_MS < shelf[0].1[2].base.duration_ms.unwrap());
        for (book, parts) in &shelf {
            assert!(parts.iter().all(|p| p.base.parent_id == Some(book.id())));
            for c in parts.iter().flat_map(|p| &p.files[0].chapters) {
                assert!(c.end_ms > c.start_ms, "{}: a chapter ends before it starts", book.base.title);
            }
        }
    }

    #[test]
    fn a_part_counts_as_heard_in_its_last_half_minute() {
        assert_eq!(heard_from(27_480_000), 27_450_000);
        assert_eq!(heard_from(20_000), 18_000);
    }
}

//! Reads the log back for Settings → Troubleshooting: `pley.log` and the
//! files before it as one log, newest first, a page at a time.
//!
//! The files are read backwards in windows, so that the newest entries cost
//! the same however long the log is, and a page stops after [`MAX_READ`]
//! whether or not it found enough: a word that is nowhere in 40 MB takes a
//! few pages, not one long one. The writer's lock is never taken: an event
//! being written is left for the next read.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::ops::Range;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{KEEP, sibling};

/// The most entries in a page.
pub const MAX_ENTRIES: usize = 200;
/// The longest text to look for.
pub const MAX_SEARCH: usize = 200;
/// Read from the end at once. An entry longer than this shows its start.
const WINDOW: u64 = 1024 * 1024;
/// The most read for a page.
const MAX_READ: u64 = 10 * 1024 * 1024;
/// The most of an entry shown (a panic's backtrace is a few KB).
const MAX_ENTRY: usize = 16 * 1024;
/// The most text in a page, but for its last entry.
const MAX_PAGE: usize = 512 * 1024;
/// The start of a file's first line that tells it from the others, whose
/// name changes as the log is rotated: it has the time to the microsecond.
const MARK: usize = 64;

/// How serious an entry is, the worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    Error,
    Warn,
    Info,
    Debug,
    Trace,
}

impl Level {
    fn named(name: &[u8]) -> Option<Self> {
        Some(match name {
            b"ERROR" => Self::Error,
            b"WARN" => Self::Warn,
            b"INFO" => Self::Info,
            b"DEBUG" => Self::Debug,
            b"TRACE" => Self::Trace,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
            Self::Trace => "TRACE",
        }
    }
}

/// One event, with the lines that belong to it (a backtrace's).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// When, as the log has it (RFC 3339, UTC).
    pub at: String,
    pub level: Level,
    pub message: String,
}

/// What to read.
#[derive(Debug, Clone, Default)]
pub struct Query {
    /// This serious or more; everything when `None`.
    pub level: Option<Level>,
    /// Text in the message, in any case.
    pub search: Option<String>,
    /// Where the page before this one ended ([`Page::before`]).
    pub before: Option<String>,
    pub limit: usize,
}

#[derive(Debug, Default, Serialize)]
pub struct Page {
    /// Newest first.
    pub entries: Vec<Entry>,
    /// Where the next page goes on; `None` at the log's beginning. A page
    /// can be empty and have one: nothing matched in what was read.
    pub before: Option<String>,
    /// The place asked for is gone (the log was rotated past it), and this
    /// is the newest page instead.
    pub restarted: bool,
}

/// One of the log's files.
#[derive(Debug, Serialize)]
pub struct LogFileInfo {
    /// 0 is the one written now, 1 the one before it, and so on.
    pub index: usize,
    pub name: String,
    pub bytes: u64,
    /// When it was last written, in Unix seconds.
    pub modified_at: i64,
}

/// The path of file `index` of the log at `log`, if the log has such a file.
pub fn file_path(log: &Path, index: usize) -> Option<std::path::PathBuf> {
    match index {
        0 => Some(log.to_owned()),
        1..=KEEP => Some(sibling(log, index)),
        _ => None,
    }
}

/// The files there are, the newest first.
pub fn files(log: &Path) -> Vec<LogFileInfo> {
    (0..=KEEP)
        .filter_map(|index| {
            let path = file_path(log, index)?;
            let meta = path.metadata().ok().filter(|m| m.is_file())?;
            Some(LogFileInfo {
                index,
                name: path.file_name()?.to_string_lossy().into_owned(),
                bytes: meta.len(),
                modified_at: meta.modified().map(crate::util::system_time_secs).unwrap_or(0),
            })
        })
        .collect()
}

/// A file being read, and how it is named in a page's place.
struct Opened {
    file: File,
    len: u64,
    mark: String,
}

impl Opened {
    fn open(path: &Path) -> Option<Self> {
        let mut file = File::open(path).ok()?;
        let len = file.metadata().ok()?.len();
        let mut start = Vec::with_capacity(MARK);
        file.by_ref().take(MARK as u64).read_to_end(&mut start).ok()?;
        // A first line not whole yet has nothing to show, and no mark.
        let line = match start.iter().position(|&b| b == b'\n') {
            Some(end) => &start[..end],
            None if start.len() == MARK => &start[..],
            None => return None,
        };
        let mark = crate::auth::hash_token(&String::from_utf8_lossy(line))[..16].to_owned();
        Some(Self { file, len, mark })
    }

    fn read(&mut self, range: Range<u64>) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity((range.end - range.start) as usize);
        self.file.seek(SeekFrom::Start(range.start))?;
        self.file.by_ref().take(range.end - range.start).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// A page of the log at `log`. Blocks: it reads files.
pub fn page(log: &Path, query: &Query) -> io::Result<Page> {
    let mut files: Vec<Opened> = Vec::new();
    for path in (0..=KEEP).filter_map(|index| file_path(log, index)) {
        // Rotated while they are opened, a file can come by two names.
        if let Some(file) = Opened::open(&path).filter(|file| files.iter().all(|f| f.mark != file.mark)) {
            files.push(file);
        }
    }
    let place = query.before.as_deref().map(|before| {
        let (mark, offset) = before.split_once('.')?;
        let offset: u64 = offset.parse().ok()?;
        files.iter().position(|f| f.mark == mark && offset <= f.len).map(|index| (index, offset))
    });
    let mut page = Page { restarted: place == Some(None), ..Page::default() };
    let (first, from) = place.flatten().map_or((0, None), |(index, offset)| (index, Some(offset)));
    let search = match query.search.as_deref().filter(|text| !text.is_empty()) {
        Some(text) => Some(
            regex::bytes::RegexBuilder::new(&regex::escape(text))
                .case_insensitive(true)
                .build()
                .map_err(io::Error::other)?,
        ),
        None => None,
    };
    let limit = query.limit.clamp(1, MAX_ENTRIES);
    let (mut read, mut text) = (0, 0);
    for (index, file) in files.iter_mut().enumerate().skip(first) {
        let mut end = match from {
            Some(offset) if index == first => offset,
            _ => file.len,
        };
        // An entry goes on past `end`: the window after it was all its own.
        let mut goes_on = false;
        while end > 0 {
            if read >= MAX_READ {
                page.before = Some(format!("{}.{end}", file.mark));
                return Ok(page);
            }
            let start = end.saturating_sub(WINDOW);
            let mut bytes = file.read(start..end)?;
            read += end - start;
            if end == file.len {
                // An event being written has no end yet.
                bytes.truncate(bytes.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1));
            }
            let entries = entries(&bytes, start == 0);
            // The window may hold only the first words of that one.
            let long = match entries.last() {
                Some(last) if goes_on && last.len() <= MAX_ENTRY => {
                    let from = start + last.start as u64;
                    file.read(from..(from + 2 * MAX_ENTRY as u64).min(file.len))?
                }
                _ => Vec::new(),
            };
            for (n, range) in entries.iter().enumerate().rev() {
                let raw = if n + 1 == entries.len() && !long.is_empty() { &long } else { &bytes[range.clone()] };
                let (at, level, message) = parts(raw);
                if query.level.is_some_and(|least| level > least)
                    || search.as_ref().is_some_and(|s| !s.is_match(message))
                {
                    continue;
                }
                let entry = Entry { at: at.to_owned(), level, message: shown(message) };
                text += entry.message.len();
                page.entries.push(entry);
                if page.entries.len() == limit || text >= MAX_PAGE {
                    page.before = Some(format!("{}.{}", file.mark, start + range.start as u64));
                    return Ok(page);
                }
            }
            // The window's first lines belong to an entry that starts before it.
            end = start + entries.first().map_or(0, |range| range.start as u64);
            goes_on = entries.is_empty();
        }
    }
    Ok(page)
}

/// Where each entry of `bytes` is: from a line that starts with a time to
/// the next such line. What comes before the first belongs to an entry that
/// starts earlier, unless this `is_start` of the file.
fn entries(bytes: &[u8], is_start: bool) -> Vec<Range<usize>> {
    let mut starts: Vec<usize> = Vec::new();
    let mut line = 0;
    while line < bytes.len() {
        if time(&bytes[line..]).is_some() || (line == 0 && is_start) {
            starts.push(line);
        }
        line = bytes[line..].iter().position(|&b| b == b'\n').map_or(bytes.len(), |end| line + end + 1);
    }
    starts.iter().enumerate().map(|(i, &start)| start..starts.get(i + 1).copied().unwrap_or(bytes.len())).collect()
}

/// The time a line starts with: `2026-12-21T10:20:30.123456Z`.
fn time(line: &[u8]) -> Option<&str> {
    let time = &line[..line.iter().take(40).position(|&b| b == b' ')?];
    let shape = b"0000-00-00T00:00:00";
    let fits = time.len() > shape.len()
        && time.ends_with(b"Z")
        && shape.iter().zip(time).all(|(s, b)| if *s == b'0' { b.is_ascii_digit() } else { s == b });
    fits.then(|| std::str::from_utf8(time).ok()).flatten()
}

/// An entry's time, level and message.
fn parts(entry: &[u8]) -> (&str, Level, &[u8]) {
    let entry = entry.trim_ascii_end();
    let Some(at) = time(entry) else { return ("", Level::Info, entry) };
    let rest = entry[at.len()..].trim_ascii_start();
    let word = rest.iter().position(|&b| b == b' ').unwrap_or(rest.len());
    match Level::named(&rest[..word]) {
        Some(level) => (at, level, rest[word..].trim_ascii_start()),
        None => (at, Level::Info, rest),
    }
}

/// A message as text to show: cut to [`MAX_ENTRY`], and with the characters
/// that move or hide others (control characters, and those that turn the
/// direction of writing) spelled out, so that a file's name can't make a
/// line read as another.
fn shown(message: &[u8]) -> String {
    let cut = message.len() > MAX_ENTRY;
    let text = String::from_utf8_lossy(&message[..message.len().min(MAX_ENTRY)]);
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let hides = c.is_control() && !matches!(c, '\n' | '\t')
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}');
        match c {
            '\r' => {}
            _ if hides => out.extend(c.escape_unicode()),
            _ => out.push(c),
        }
    }
    if cut {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(n: usize, level: &str, message: &str) -> String {
        format!("2026-12-21T10:{:02}:{:02}.{:06}Z {level:>5} {message}\n", n / 60 % 60, n % 60, n)
    }

    fn all(log: &Path, mut query: Query) -> (Vec<Entry>, usize) {
        let (mut entries, mut pages) = (Vec::new(), 0);
        loop {
            let page = page(log, &query).unwrap();
            assert!(!page.restarted);
            pages += 1;
            entries.extend(page.entries);
            match page.before {
                Some(before) => query.before = Some(before),
                None => return (entries, pages),
            }
        }
    }

    fn messages(entries: &[Entry]) -> Vec<&str> {
        entries.iter().map(|e| e.message.as_str()).collect()
    }

    #[test]
    fn the_files_read_as_one_log_newest_first() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("pley.log");
        let part = |from: usize, to: usize| (from..to).map(|n| line(n, "INFO", &format!("n{n}"))).collect::<String>();
        std::fs::write(sibling(&log, 2), part(0, 5)).unwrap();
        std::fs::write(sibling(&log, 1), part(5, 10)).unwrap();
        // The last event isn't whole yet.
        std::fs::write(&log, part(10, 13) + "2026-12-21T10:59:59.000000Z  INFO half").unwrap();
        for limit in [1, 2, 5, 7, 200] {
            let (entries, _) = all(&log, Query { limit, ..Query::default() });
            let expected: Vec<String> = (0..13).rev().map(|n| format!("n{n}")).collect();
            assert_eq!(messages(&entries), expected, "{limit} at a time");
        }
        assert_eq!(
            files(&log).iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["pley.log", "pley.log.1", "pley.log.2"]
        );
        assert!(file_path(&log, KEEP + 1).is_none());
    }

    #[test]
    fn a_page_goes_on_where_it_ended_after_the_log_was_rotated() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("pley.log");
        std::fs::write(&log, (0..6).map(|n| line(n, "INFO", &format!("n{n}"))).collect::<String>()).unwrap();
        let first = page(&log, &Query { limit: 2, ..Query::default() }).unwrap();
        assert_eq!(messages(&first.entries), ["n5", "n4"]);
        std::fs::rename(&log, sibling(&log, 1)).unwrap();
        std::fs::write(&log, line(6, "INFO", "n6")).unwrap();
        let query = Query { limit: 2, before: first.before, ..Query::default() };
        let second = page(&log, &query).unwrap();
        assert_eq!((messages(&second.entries), second.restarted), (vec!["n3", "n2"], false));
        // Rotated out: from the newest again, and it says so.
        std::fs::remove_file(sibling(&log, 1)).unwrap();
        let gone = page(&log, &query).unwrap();
        assert_eq!((messages(&gone.entries), gone.restarted), (vec!["n6"], true));
        for nonsense in ["", "x", ".", "x.1", "0123456789abcdef.99999999999999999999"] {
            assert!(page(&log, &Query { before: Some(nonsense.into()), ..query.clone() }).unwrap().restarted);
        }
    }

    #[test]
    fn lines_without_a_time_belong_to_the_entry_before() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("pley.log");
        let text = "left by another program\n".to_owned()
            + &line(1, "ERROR", "thread 'x' panicked at a.rs:1\nbacktrace:\n   0: main")
            + &line(2, "WARN", "[transcoder] slow")
            + &line(3, "INFO", "fine");
        std::fs::write(&log, text).unwrap();
        let (entries, _) = all(&log, Query { limit: 9, ..Query::default() });
        assert_eq!(
            messages(&entries),
            [
                "fine",
                "[transcoder] slow",
                "thread 'x' panicked at a.rs:1\nbacktrace:\n   0: main",
                "left by another program"
            ]
        );
        assert_eq!((entries[2].at.as_str(), entries[2].level), ("2026-12-21T10:00:01.000001Z", Level::Error));
        let least = |level| messages(&all(&log, Query { level: Some(level), limit: 9, ..Query::default() }).0).len();
        assert_eq!([Level::Error, Level::Warn, Level::Info, Level::Debug].map(least), [1, 2, 4, 4]);
        // In any case, in any line of an entry, and never as a pattern.
        let found = |text: &str| all(&log, Query { search: Some(text.into()), limit: 9, ..Query::default() }).0.len();
        assert_eq!([found("SLOW"), found("0: MAIN"), found("[transcoder]"), found(".*"), found("")], [1, 1, 1, 0, 4]);
    }

    /// Windows cut entries anywhere: each is still read once and whole, and
    /// a search that finds nothing ends, a few pages later.
    #[test]
    fn long_logs_are_read_in_bounded_pages() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("pley.log");
        let filler = "é".repeat(700);
        let count = 16_000;
        let text: String = (0..count).map(|n| line(n, "DEBUG", &format!("n{n} {filler}\n  more"))).collect();
        assert!(text.len() as u64 > 2 * MAX_READ);
        std::fs::write(&log, text).unwrap();
        let (none, pages) = all(&log, Query { search: Some("nowhere".into()), limit: 200, ..Query::default() });
        assert!(none.is_empty() && (3..=4).contains(&pages), "{pages} pages");
        let (found, _) = all(&log, Query { search: Some("n7 ".into()), limit: 200, ..Query::default() });
        assert_eq!(found.len(), 1);
        let (entries, _) = all(&log, Query { limit: 200, ..Query::default() });
        assert_eq!(entries.len(), count);
        assert!(entries.iter().rev().enumerate().all(|(n, e)| e.message == format!("n{n} {filler}\n  more")));
    }

    #[test]
    fn an_entry_longer_than_a_window_shows_its_start() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("pley.log");
        let huge = format!("huge\n{}", "x".repeat(3 * WINDOW as usize));
        std::fs::write(&log, line(1, "INFO", "before") + &line(2, "ERROR", &huge) + &line(3, "INFO", "after")).unwrap();
        let (entries, _) = all(&log, Query { limit: 200, ..Query::default() });
        assert_eq!(entries.len(), 3, "{:?}", entries.iter().map(|e| e.message.len()).collect::<Vec<_>>());
        assert!(entries[1].message.starts_with("huge\nxxx") && entries[1].message.ends_with('…'));
        assert!(entries[1].message.len() < MAX_ENTRY + 10);
    }

    #[test]
    fn characters_that_hide_others_are_spelled_out() {
        assert_eq!(shown("a\u{202e}b\u{1b}[31m\tc\r\nd".as_bytes()), "a\\u{202e}b\\u{1b}[31m\tc\nd");
        assert_eq!(shown(b"\xff ok"), "\u{fffd} ok");
        assert_eq!(shown("日本語 é".as_bytes()), "日本語 é");
    }

    #[test]
    fn no_log_is_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("pley.log");
        assert!(page(&log, &Query::default()).unwrap().entries.is_empty() && files(&log).is_empty());
        std::fs::write(&log, "").unwrap();
        assert!(page(&log, &Query::default()).unwrap().before.is_none());
    }
}

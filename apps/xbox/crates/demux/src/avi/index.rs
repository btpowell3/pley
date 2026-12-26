//! What an AVI says of its streams in front, and where it says their chunks are: in the table at
//! its end (`idx1`), or in OpenDML's, one for each part of a longer file.

use crate::bits::{le16, le32};
use crate::source::Reader;
use crate::{Error, Result};

/// How much is believed to come before the pictures, and to be in one of the tables.
const MAX_HEAD: u64 = 16 << 20;
const MAX_TABLE: u64 = 64 << 20;
/// The most chunks known of a file: days of them.
pub(super) const MAX_CHUNKS: usize = 1 << 22;
/// Streams are told by two digits.
const MAX_STREAMS: usize = 100;

/// A chunk of a stream: what it holds, without its own header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Chunk {
    pub at: u64,
    pub size: u32,
    pub keyframe: bool,
}

/// What the file says of a stream.
#[derive(Default)]
pub(super) struct About {
    pub kind: [u8; 4],
    /// `rate / scale` of what the stream counts in come in a second.
    pub scale: u32,
    pub rate: u32,
    pub start: u32,
    pub length: u32,
    /// The bytes of what it counts in; 0 when that is whole chunks.
    pub block: u32,
    pub format: Vec<u8>,
    pub name: Option<String>,
    /// OpenDML's table of this stream, or of the tables of its parts.
    table: Vec<u8>,
}

/// What comes before the pictures.
pub(super) struct Head {
    pub streams: Vec<About>,
    /// How long a picture is shown, in microseconds.
    pub frame: u32,
    /// Where the list with the chunks starts, at its name, and where the first part of the file
    /// says it ends.
    pub list: u64,
    pub end: u64,
    after: u64,
}

/// The chunks in `data`, and the lists by their own names.
fn chunks(mut data: &[u8]) -> impl Iterator<Item = ([u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let mut name = *data.first_chunk::<4>()?;
        let size = le32(data, 4)? as usize;
        // The last one may be cut short.
        let mut body = &data[8..];
        body = &body[..size.min(body.len())];
        data = data.get(8 + size.next_multiple_of(2)..).unwrap_or_default();
        if name == *b"LIST" {
            (name, body) = (*body.first_chunk()?, &body[4..]);
        }
        Some((name, body))
    })
}

fn le64(data: &[u8], at: usize) -> Option<u64> {
    le32(data, at).zip(le32(data, at + 4)).map(|(low, high)| u64::from(high) << 32 | u64::from(low))
}

/// Reads up to the chunks.
pub(super) fn head(reader: &mut Reader) -> Result<Head> {
    let end = 8 + u64::from(le32(reader.peek(12)?, 4).unwrap_or(0));
    let mut head = Head { streams: Vec::new(), frame: 0, list: 0, end, after: 0 };
    reader.consume(12);
    while reader.position() < MAX_HEAD {
        let at = reader.position();
        let next = reader.peek(12)?;
        let (Some(name), Some(size)) = (next.first_chunk::<4>(), le32(next, 4)) else { break };
        let list = if name == b"LIST" { next.get(8..12) } else { None };
        let size = u64::from(size);
        match list {
            Some(b"movi") => {
                (head.list, head.after) = (at + 8, at + 8 + size.next_multiple_of(2));
                if head.streams.is_empty() {
                    break;
                }
                return Ok(head);
            }
            Some(b"hdrl") => {
                reader.consume(12);
                let body = reader.read(size.saturating_sub(4), MAX_HEAD)?;
                head.read(&body);
            }
            _ => {}
        }
        reader.seek(at + 8 + size.next_multiple_of(2));
    }
    Err(Error::Format("an AVI without streams".into()))
}

impl Head {
    fn read(&mut self, body: &[u8]) {
        for (name, body) in chunks(body) {
            match &name {
                b"avih" => self.frame = le32(body, 0).unwrap_or(0),
                b"strl" if self.streams.len() < MAX_STREAMS => {
                    let mut about = About::default();
                    for (name, body) in chunks(body) {
                        about.read(name, body);
                    }
                    self.streams.push(about);
                }
                _ => {}
            }
        }
    }
}

impl About {
    fn read(&mut self, name: [u8; 4], body: &[u8]) {
        let word = |at| le32(body, at).unwrap_or(0);
        match &name {
            b"strh" => {
                self.kind = body.first_chunk().copied().unwrap_or_default();
                (self.scale, self.rate, self.start) = (word(20), word(24), word(28));
                (self.length, self.block) = (word(32), word(44));
            }
            b"strf" => self.format = body.to_vec(),
            b"indx" => self.table = body.to_vec(),
            b"strn" => {
                let text = body.split(|b| *b == 0).next().unwrap_or_default();
                let text = std::str::from_utf8(text).unwrap_or_default().trim();
                self.name = Some(text).filter(|t| !t.is_empty() && t.len() < 200).map(str::to_owned);
            }
            _ => {}
        }
    }
}

/// The stream a chunk is of, by its name: two digits, and two letters for what it holds.
pub(super) fn stream_of(name: &[u8]) -> Option<usize> {
    let [a @ b'0'..=b'9', b @ b'0'..=b'9', what @ ..] = name else { return None };
    // Palettes and text are nothing here.
    let known = what.len() == 2 && what.iter().all(u8::is_ascii_alphanumeric) && !matches!(what, b"pc" | b"tx");
    known.then_some(usize::from(a - b'0') * 10 + usize::from(b - b'0'))
}

/// The chunks of every stream as the file's tables have them, by the streams' numbers. Nothing
/// for a file without tables, or whose tables are of another file.
pub(super) fn tables(reader: &Reader, head: &Head) -> Result<Option<Vec<Vec<Chunk>>>> {
    let mut reader = reader.another();
    let end = reader.len().unwrap_or(u64::MAX);
    // A table that can't be read to its end is as good as none.
    let mut found = match newer(&mut reader, head, end) {
        Err(Error::Format(_)) => None,
        found => found?,
    };
    if found.is_none() {
        found = match older(&mut reader, head, end) {
            Err(Error::Format(_)) => None,
            found => found?,
        };
    }
    // What was cut off is still listed.
    for chunks in found.iter_mut().flatten() {
        chunks.retain(|chunk| chunk.at.saturating_add(chunk.size.into()) <= end);
        chunks.shrink_to_fit();
    }
    Ok(found)
}

/// OpenDML's tables, when every stream has its own.
fn newer(reader: &mut Reader, head: &Head, end: u64) -> Result<Option<Vec<Vec<Chunk>>>> {
    let mut found = Vec::new();
    // All of them together are a small part of the file.
    let mut left = end.min(4 * MAX_TABLE);
    for about in &head.streams {
        let table = &about.table;
        let mut chunks = Vec::new();
        // The streams together have as many chunks as one may: they can name the same tables.
        let most = MAX_CHUNKS - found.iter().map(Vec::len).sum::<usize>();
        match (table.get(3), le32(table, 4)) {
            (Some(0), Some(count)) => {
                let parts = table.get(24..).unwrap_or_default().as_chunks::<16>().0;
                for part in parts.iter().take(count as usize) {
                    let (Some(at), Some(size)) = (le64(part, 0), le32(part, 8)) else { break };
                    // Of a file that is cut off, the parts that are there.
                    if size < 8 || at.saturating_add(size.into()) > end {
                        break;
                    }
                    reader.seek(at + 8);
                    let body = reader.read(u64::from(size - 8), MAX_TABLE.min(left))?;
                    left = left.saturating_sub(size.into());
                    part_of(&body, &mut chunks, most);
                }
            }
            (Some(1), _) => part_of(table, &mut chunks, most),
            _ => {}
        }
        if chunks.is_empty() && about.length > 0 && matches!(&about.kind, b"vids" | b"auds") {
            return Ok(None);
        }
        found.push(chunks);
    }
    let fits = found.iter().any(|chunks| !chunks.is_empty()) && all_there(reader, &found, 0)?;
    Ok(fits.then_some(found))
}

/// Adds the chunks one of OpenDML's tables lists, up to `most` in all.
fn part_of(table: &[u8], chunks: &mut Vec<Chunk>, most: usize) {
    let (Some(words), Some(count), Some(base)) = (le16(table, 0), le32(table, 4), le64(table, 12)) else { return };
    let each = usize::from(words) * 4;
    if table[3] != 1 || each < 8 {
        return;
    }
    let entries = table.get(24..).unwrap_or_default().chunks_exact(each);
    for entry in entries.take((count as usize).min(most.saturating_sub(chunks.len()))) {
        let (Some(at), Some(size)) = (le32(entry, 0), le32(entry, 4)) else { break };
        let at = base.saturating_add(at.into());
        chunks.push(Chunk { at, size: size & 0x7FFF_FFFF, keyframe: size >> 31 == 0 });
    }
}

/// The table after the list of chunks. Its places count from the list, from the beginning of the
/// file, or from wherever its writer thought.
fn older(reader: &mut Reader, head: &Head, end: u64) -> Result<Option<Vec<Vec<Chunk>>>> {
    let mut at = head.after;
    let size = loop {
        reader.seek(at);
        let next = reader.peek(12)?;
        let (Some(name), Some(size)) = (next.first_chunk::<4>(), le32(next, 4)) else { return Ok(None) };
        match name {
            b"idx1" => break size,
            // The next part of a longer file: the table would have come before.
            b"RIFF" => return Ok(None),
            _ => at = at + 8 + u64::from(size).next_multiple_of(2),
        }
        if at >= end {
            return Ok(None);
        }
    };
    reader.consume(8);
    let mut found: Vec<Vec<Chunk>> = head.streams.iter().map(|_| Vec::new()).collect();
    let mut left = u64::from(size).min(end.saturating_sub(at + 8)).min(MAX_CHUNKS as u64 * 16) / 16;
    while left > 0 {
        let some = left.min(4096);
        left -= some;
        for entry in reader.read(some * 16, MAX_TABLE)?.as_chunks::<16>().0 {
            let stream = stream_of(&entry[..4]).and_then(|n| found.get_mut(n));
            if let (Some(chunks), Some(flags), Some(at), Some(size)) =
                (stream, le32(entry, 4), le32(entry, 8), le32(entry, 12))
            {
                chunks.push(Chunk { at: u64::from(at) + 8, size, keyframe: flags & 0x10 != 0 });
            }
        }
    }
    let Some(first) = found.iter().filter_map(|chunks| chunks.first()).map(|chunk| chunk.at).min() else {
        return Ok(None);
    };
    let really = next_chunk(reader, head.list + 4, found.len())?.map(|(_, chunk, _)| chunk.at);
    for base in [Some(head.list), Some(0), really.and_then(|at| at.checked_sub(first))].into_iter().flatten() {
        if all_there(reader, &found, base)? {
            found.iter_mut().flatten().for_each(|chunk| chunk.at += base);
            return Ok(Some(found));
        }
    }
    Ok(None)
}

/// Whether chunks of the streams are where a table says that counts from `base`: some of them from
/// one end to the other.
fn all_there(reader: &mut Reader, found: &[Vec<Chunk>], base: u64) -> Result<bool> {
    let end = reader.len().unwrap_or(u64::MAX);
    for part in 0..=4 {
        for (stream, chunks) in found.iter().enumerate() {
            let Some(last) = chunks.len().checked_sub(1) else { continue };
            let chunk = chunks[last * part / 4];
            let at = base.saturating_add(chunk.at);
            if at.saturating_add(chunk.size.into()) > end {
                // Cut off, most likely.
                continue;
            }
            reader.seek(at.saturating_sub(8));
            if stream_of(reader.peek(4)?) != Some(stream) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

/// The next chunk of one of the `streams`' from `from` on, which it is of, and where the file goes
/// on after it.
pub(super) fn next_chunk(reader: &mut Reader, from: u64, streams: usize) -> Result<Option<(usize, Chunk, u64)>> {
    let end = reader.len().unwrap_or(u64::MAX);
    let mut at = from;
    loop {
        reader.seek(at);
        let next = reader.peek(12)?;
        let (Some(name), Some(size)) = (next.first_chunk::<4>(), le32(next, 4)) else { return Ok(None) };
        let after = at.saturating_add(8 + u64::from(size));
        let next_one = after.saturating_add(u64::from(size % 2));
        if matches!(name, b"RIFF" | b"LIST") && matches!(next.get(8..), Some(b"AVI " | b"AVIX" | b"movi" | b"rec ")) {
            // What is in them comes next, however long they say they are.
            at += 12;
        } else if name == b"idx1" && after > end {
            // The table that comes last, itself cut off: what it lists would look like chunks.
            return Ok(None);
        } else if after > end || !name.iter().all(|b| (b' '..=b'z').contains(b)) {
            // Damaged here, or cut off: on from the next that is one.
            reader.consume(1);
            let Some(found) = find_chunk(reader, streams)? else { return Ok(None) };
            at = found;
        } else if let Some(stream) = stream_of(name).filter(|n| *n < streams) {
            let chunk = Chunk { at: at + 8, size, keyframe: false };
            return Ok(Some((stream, chunk, next_one)));
        } else {
            at = next_one;
        }
    }
}

/// The first place from where `reader` stands on that looks like a chunk of one of the `streams`,
/// or like the table after them, whose entries look like chunks too.
fn find_chunk(reader: &mut Reader, streams: usize) -> Result<Option<u64>> {
    let end = reader.len().unwrap_or(u64::MAX);
    loop {
        let from = reader.position();
        let held = reader.peek_more(8)?;
        if held.len() < 8 {
            return Ok(None);
        }
        let found = held.windows(8).enumerate().find(|(n, window)| {
            let named = matches!(&window[2..4], b"dc" | b"db" | b"wb");
            let size = u64::from(le32(window, 4).unwrap_or(0));
            let there = from + *n as u64 + 8 + size <= end;
            &window[..4] == b"idx1" || named && there && stream_of(&window[..4]).is_some_and(|n| n < streams)
        });
        if let Some((n, _)) = found {
            return Ok(Some(from + n as u64));
        }
        let passed = held.len() - 7;
        reader.consume(passed);
    }
}

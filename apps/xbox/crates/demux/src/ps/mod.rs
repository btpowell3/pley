//! MPEG's program stream: .mpg and .mpeg files of MPEG-1 and MPEG-2, a DVD's among them.

mod parser;

use parser::{Finder, MAP, Parser, is_stream, part};

use crate::reading::{Container, Tracks};
use crate::source::Reader;
use crate::ts::{Feed, Start, last_time, place_before, unwrapped};
use crate::{Error, Result, Ticks};

/// How much of the beginning is looked at for the streams there are, and how much while there is
/// none.
const LOOKED_AT: u64 = 4 << 20;
const MAX_LOOKED_AT: u64 = 16 << 20;
/// How much is searched for the next packet where there should be one.
const MAX_GARBAGE: u64 = 64 << 20;
/// The most of a packet that doesn't say how long it is.
const MAX_UNSAID: u64 = 4 << 20;
/// As much of a packet as holds all it says before its data.
const HEAD: usize = 9 + 255 + 4;

/// What starts with a start code of the program stream's own.
struct Unit {
    code: u8,
    at: u64,
    /// How long it is with its start code; none when it doesn't say.
    size: Option<u64>,
}

/// Where the first pack starts, when these are the first bytes of a program stream.
pub(crate) fn starts(head: &[u8]) -> Option<u64> {
    let packs = memchr::memmem::find_iter(head, &[0, 0, 1, 0xBA]);
    // Something of the stream's follows, in case these four bytes were chance.
    let follows = |at: usize| Some(head.get(at + pack(&head[at..])? as usize..)?.starts_with(&[0, 0, 1]));
    { packs }.find(|at| follows(*at) == Some(true)).map(|at| at as u64)
}

/// The length of a pack's header, which is all it has of its own.
fn pack(head: &[u8]) -> Option<u64> {
    let mark = *head.get(4)?;
    if mark >> 6 == 1 {
        return Some(14 + u64::from(head.get(13)? & 7));
    }
    (mark >> 4 == 2).then_some(12)
}

/// The unit at `at`, if one starts there.
fn unit(head: &[u8], at: u64) -> Option<Unit> {
    if !head.starts_with(&[0, 0, 1]) {
        return None;
    }
    let code = *head.get(3)?;
    let size = match code {
        0xB9 => Some(4),
        0xBA => Some(pack(head)?),
        0xBB.. => match u64::from(u16::from_be_bytes([*head.get(4)?, *head.get(5)?])) {
            0 if matches!(code, 0xE0..=0xEF) => None,
            size => Some(6 + size),
        },
        // Of a stream: there is none here.
        _ => return None,
    };
    Some(Unit { code, at, size })
}

/// The next unit from where `reader` stands on; it stands at the unit then. Where none starts
/// there, one is searched for that another follows.
fn next_unit(reader: &mut Reader) -> Result<Option<Unit>> {
    let from = reader.position();
    if let Some(unit) = unit(reader.peek(14)?, from) {
        return Ok(Some(unit));
    }
    while reader.position() - from < MAX_GARBAGE {
        let Some(at) = reader.find(&[0, 0, 1], MAX_GARBAGE)? else { break };
        if let Some(unit) = unit(reader.peek(14)?, at) {
            let Some(size) = unit.size else { return Ok(Some(unit)) };
            let next = reader.peek_far(size as usize + 3)?.get(size as usize..);
            if next.is_none_or(|next| next.is_empty() || next.starts_with(&[0, 0, 1])) {
                return Ok(Some(unit));
            }
        }
        reader.consume(1);
    }
    Ok(None)
}

/// Reads the unit that `reader` stands at; what is there of it, at the end.
fn read_unit(reader: &mut Reader, unit: &Unit) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let Some(size) = unit.size else {
        // Up to the next one: a stream has none of these start codes in it.
        reader.read_to(&mut data, 4)?;
        while (data.len() as u64) < MAX_UNSAID {
            let held = reader.peek_more(4)?;
            let next =
                memchr::memmem::find_iter(held, &[0, 0, 1]).find(|at| held.get(at + 3).is_none_or(|b| *b >= 0xB9));
            // The beginning of one may be at the end of what is held.
            let some = next.unwrap_or(if held.len() < 4 { held.len() } else { held.len() - 3 });
            let ends = next.is_some_and(|at| at + 3 < held.len());
            data.extend_from_slice(&held[..some]);
            reader.consume(some);
            if ends || some == 0 {
                break;
            }
        }
        return Ok(data);
    };
    let left = reader.len().map_or(size, |len| len.saturating_sub(unit.at));
    reader.read_to(&mut data, size.min(left) as usize)?;
    Ok(data)
}

pub(crate) struct Ps {
    reader: Reader,
    /// Where the first pack is.
    first: u64,
    feed: Feed<Parser>,
    duration: Option<Ticks>,
}

impl Ps {
    /// Reads a file whose first pack is at `first`.
    pub fn open(mut reader: Reader, first: u64, to_81: bool) -> Result<(Ps, Tracks)> {
        let mut finder = Finder::default();
        reader.seek(first);
        let mut enough = LOOKED_AT;
        while let Some(unit) = next_unit(&mut reader)? {
            let far = unit.at - first;
            if far > enough {
                if far > MAX_LOOKED_AT || finder.found() {
                    break;
                }
                // Not after every packet: it goes through all that came again.
                enough = far + (1 << 20);
            }
            if is_stream(unit.code) || unit.code == MAP {
                finder.packet(&read_unit(&mut reader, &unit)?);
            } else {
                reader.skip(unit.size.unwrap_or(4));
            }
        }
        let parser = finder.parser(to_81);
        reader.seek(first);
        let mut ps = Ps { reader, first, feed: Feed::new(parser, Start::First), duration: None };
        let mut tracks = Tracks::new("mpg");
        tracks.may_change = true;
        ps.feed.drain(&mut tracks);
        if tracks.streams.is_empty() {
            return Err(Error::Unsupported("a program stream without video or sound that is read here".into()));
        }
        while ps.feed.base.is_none() && ps.reader.position() < first + MAX_LOOKED_AT && ps.step(&mut tracks)? {}
        let mut ahead = ps.reader.another();
        if let (Some(base), Some(len)) = (ps.feed.base, ahead.len()) {
            let streams: Vec<_> = tracks.streams.iter().map(|stream| (stream.id, stream.is_video())).collect();
            let duration = last_time(first..len, &streams, base, |id, from| {
                from.into_iter().for_each(|from| ahead.seek(from));
                let found = ps.next_time(&mut ahead, id, len)?;
                Ok(found.map(|(_, time, _)| time))
            });
            ps.duration = duration.filter(|duration| *duration > 0);
        }
        tracks.info.duration = ps.duration;
        Ok((ps, tracks))
    }

    /// The next time said for a stream from where `reader` stands on, before `end`: its packet's
    /// place, and when it is shown and decoded, as if the clock never wrapped. The reader is past
    /// the packet then.
    fn next_time(&self, reader: &mut Reader, id: u32, end: u64) -> Result<Option<(u64, i64, i64)>> {
        let base = self.feed.base.unwrap_or(0);
        while let Some(unit) = next_unit(reader)?.filter(|unit| unit.at < end) {
            if is_stream(unit.code)
                && let Some(part) = part(reader.peek(HEAD)?).filter(|part| part.id == id)
                && let Some((pts, dts)) = part.time
            {
                reader.skip(unit.size.unwrap_or(4));
                return Ok(Some((unit.at, unwrapped(pts, base), unwrapped(dts.unwrap_or(pts), base))));
            }
            reader.skip(unit.size.unwrap_or(4));
        }
        Ok(None)
    }

    fn read(&mut self, tracks: &mut Tracks) -> Result<bool> {
        self.feed.want(tracks);
        let Some(unit) = next_unit(&mut self.reader)? else {
            self.feed.finish(tracks);
            return Ok(false);
        };
        if is_stream(unit.code) {
            let packet = read_unit(&mut self.reader, &unit)?;
            self.feed.parser.packet(&packet);
            self.feed.drain(tracks);
        } else {
            self.reader.skip(unit.size.unwrap_or(4));
        }
        Ok(true)
    }
}

impl Container for Ps {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let at = self.reader.position();
        let read = self.read(tracks);
        if read.is_err() {
            self.reader.seek(at);
        }
        read
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        self.feed.reset();
        let base = self.feed.base.unwrap_or(0);
        let mut ahead = self.reader.another();
        let (mut at, mut from) = (self.first, 0);
        if let (Some(id), Some(len)) = (self.feed.leads(tracks), ahead.len()) {
            (at, from) = place_before(at..len, self.duration, to, base, |from, end| {
                ahead.seek(from);
                Ok(self.next_time(&mut ahead, id, end)?.map(|(at, _, time)| (at, time)))
            })?;
        }
        self.reader.seek(at);
        self.feed.go_on_from(from);
        Ok(false)
    }
}

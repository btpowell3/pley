//! Matroska and WebM.

use std::collections::HashMap;

use crate::picture::reduced;
use crate::reading::{Container, Tracks};
use crate::source::{MAX_SAMPLE, Reader};
use crate::track::{Said, Stream, audio_track, rate_of_nanos};
use crate::{AudioCodec, AudioTrack, Color, Error, FAR, Hdr10, Result, SECOND, Ticks, Track, VideoCodec};
use crate::{audio, bits, dovi, search, vfw};

mod id {
    pub const EBML: u32 = 0x1A45_DFA3;
    pub const SEGMENT: u32 = 0x1853_8067;
    pub const SEEK_HEAD: u32 = 0x114D_9B74;
    pub const INFO: u32 = 0x1549_A966;
    pub const TRACKS: u32 = 0x1654_AE6B;
    pub const CUES: u32 = 0x1C53_BB6B;
    pub const CLUSTER: u32 = 0x1F43_B675;
    pub const CHAPTERS: u32 = 0x1043_A770;
    pub const TAGS: u32 = 0x1254_C367;
    pub const ATTACHMENTS: u32 = 0x1941_A469;
    pub const TIMESTAMP: u32 = 0xE7;
    pub const SIMPLE_BLOCK: u32 = 0xA3;
    pub const BLOCK_GROUP: u32 = 0xA0;
    pub const BLOCK: u32 = 0xA1;
    pub const BLOCK_DURATION: u32 = 0x9B;
    pub const PADDING: u32 = 0x75A2;
    pub const REFERENCE: u32 = 0xFB;
    pub const CRC: u32 = 0xBF;
}

/// The largest header element read whole: a track's fonts and pictures aren't in them.
const MAX_HEADER: u64 = 16 << 20;
/// Cues of a day of video, every keyframe and subtitle in them.
const MAX_CUES: u64 = 64 << 20;
/// The longest beginning of every frame that is believed to be left out: a few bytes are.
const MAX_STRIPPED: usize = 4 << 10;
/// How much of a damaged file is searched for the next cluster at once.
const MAX_SEARCH: u64 = 256 << 20;

/// An element's id, its header's length, and its size (none when it isn't known).
fn element(head: &[u8]) -> Option<(u32, usize, Option<u64>)> {
    let first = *head.first()?;
    let id_len = first.leading_zeros() as usize + 1;
    if id_len > 4 {
        return None;
    }
    let id = head.get(..id_len)?.iter().fold(0, |id, b| id << 8 | u32::from(*b));
    let (size, size_len) = number(head.get(id_len..)?)?;
    let unknown = (1u64 << (7 * size_len)) - 1;
    Some((id, id_len + size_len, Some(size).filter(|s| *s != unknown)))
}

/// A variable-length number and how many bytes it takes.
fn number(data: &[u8]) -> Option<(u64, usize)> {
    let first = *data.first()?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 {
        return None;
    }
    let rest = data.get(1..len)?;
    let first = u64::from(first) & ((1u64 << (8 - len)) - 1);
    Some((rest.iter().fold(first, |n, b| n << 8 | u64::from(*b)), len))
}

/// The elements inside one that was read whole, as far as they are sound.
fn children(mut data: &[u8]) -> impl Iterator<Item = (u32, &[u8])> {
    std::iter::from_fn(move || {
        let (id, head, size) = element(data)?;
        let rest = &data[head..];
        // The last may be cut short, or not know its size.
        let size = size.map_or(rest.len(), |s| (s as usize).min(rest.len()));
        let (body, after) = rest.split_at(size);
        data = after;
        Some((id, body))
    })
}

fn uint(body: &[u8]) -> u64 {
    body.iter().take(8).fold(0, |n, b| n << 8 | u64::from(*b))
}

fn signed(body: &[u8]) -> i64 {
    let unused = 64 - 8 * body.len().min(8) as u32;
    if body.is_empty() { 0 } else { (uint(body) << unused) as i64 >> unused }
}

fn float(body: &[u8]) -> f64 {
    match body.len() {
        4 => f64::from(f32::from_bits(uint(body) as u32)),
        8 => f64::from_bits(uint(body)),
        _ => 0.0,
    }
}

fn text(body: &[u8]) -> String {
    let end = body.iter().position(|b| *b == 0).unwrap_or(body.len());
    String::from_utf8_lossy(&body[..end]).trim().to_owned()
}

/// How a track's blocks are packed.
#[derive(Clone, Debug, PartialEq)]
enum Packing {
    None,
    /// Every frame starts with these bytes, left out of the file.
    Stripped(Vec<u8>),
    Zlib,
}

struct Lane {
    number: u64,
    index: usize,
    packing: Packing,
    /// How long a frame lasts, when the file says.
    frame: Option<Ticks>,
    delay: Ticks,
}

#[derive(Clone, Copy)]
struct Cluster {
    end: Option<u64>,
    time: Option<i64>,
}

#[derive(Clone, Copy)]
struct Cue {
    time: u64,
    at: u64,
}

pub(crate) struct Mkv {
    reader: Reader,
    /// Where the segment's elements start: places in the file count from there.
    segment: u64,
    end: Option<u64>,
    /// Nanoseconds in a unit of time.
    scale: u64,
    lanes: Vec<Lane>,
    seek_head: HashMap<u32, u64>,
    /// Read when first asked for; empty when there are none. They are of one track, and read again
    /// when another is played.
    cues: Option<Vec<Cue>>,
    cues_of: Option<u32>,
    first_cluster: u64,
    cluster: Option<Cluster>,
    duration: Option<Ticks>,
}

impl Mkv {
    pub fn open(mut reader: Reader, to_81: bool) -> Result<(Mkv, Tracks)> {
        let (_, size) = head(&mut reader, id::EBML)?;
        let header = reader.read(size.unwrap_or(0), 4096)?;
        if let Some((_, kind)) = children(&header).find(|(id, _)| *id == 0x4282)
            && !matches!(text(kind).as_str(), "matroska" | "webm")
        {
            return Err(Error::Unsupported(format!("an EBML file of type {}", text(kind))));
        }
        let (_, size) = head(&mut reader, id::SEGMENT)?;
        let segment = reader.position();
        let mut mkv = Mkv {
            reader,
            segment,
            end: size.and_then(|s| segment.checked_add(s)),
            scale: 1_000_000,
            lanes: Vec::new(),
            seek_head: HashMap::new(),
            cues: None,
            cues_of: None,
            first_cluster: segment,
            cluster: None,
            duration: None,
        };
        let mut tracks = Tracks::new("mkv");
        let (mut info, mut streams) = (false, false);
        loop {
            let at = mkv.reader.position();
            let head = mkv.reader.peek(12)?;
            if head.is_empty() {
                break;
            }
            let Some((id, len, size)) = element(head) else {
                return Err(Error::Format("no element where one should be".into()));
            };
            if id == id::CLUSTER {
                mkv.first_cluster = at;
                break;
            }
            let size = size.ok_or_else(|| Error::Format("a header of no known size".into()))?;
            mkv.reader.consume(len);
            match id {
                id::SEEK_HEAD => {
                    let body = mkv.reader.read(size, MAX_HEADER)?;
                    mkv.read_seek_head(&body);
                }
                id::INFO => {
                    let body = mkv.reader.read(size, MAX_HEADER)?;
                    mkv.read_info(&body);
                    info = true;
                }
                id::TRACKS => {
                    let body = mkv.reader.read(size, MAX_HEADER)?;
                    mkv.read_tracks(&body, &mut tracks, to_81);
                    streams = true;
                }
                id::CUES if size <= MAX_CUES => {
                    let body = mkv.reader.read(size, MAX_CUES)?;
                    mkv.read_cues(&body, &tracks);
                }
                _ => mkv.reader.skip(size),
            }
        }
        // What a muxer put after the video.
        if !info && let Some(body) = mkv.elsewhere(id::INFO, MAX_HEADER)? {
            mkv.read_info(&body);
        }
        if !streams {
            let body = mkv.elsewhere(id::TRACKS, MAX_HEADER)?;
            let body = body.ok_or_else(|| Error::Format("it names no tracks".into()))?;
            mkv.read_tracks(&body, &mut tracks, to_81);
        }
        if tracks.streams.is_empty() {
            return Err(Error::Unsupported("none of its tracks is read here".into()));
        }
        if mkv.duration.is_none() {
            mkv.duration = mkv.last_time().map(|t| mkv.ticks(t));
        }
        tracks.info.duration = mkv.duration;
        Ok((mkv, tracks))
    }

    fn ticks(&self, time: i64) -> Ticks {
        (i128::from(time) * i128::from(self.scale) / 100).clamp(i128::from(-FAR), i128::from(FAR)) as Ticks
    }

    /// Reads an element the seek head names, with a request of its own.
    fn elsewhere(&self, wanted: u32, most: u64) -> Result<Option<Vec<u8>>> {
        let Some(at) = self.seek_head.get(&wanted) else { return Ok(None) };
        let mut reader = self.reader.another();
        reader.seek(*at);
        match element(reader.peek(12)?) {
            Some((id, len, Some(size))) if id == wanted => {
                reader.consume(len);
                match reader.read(size, most) {
                    Err(Error::Format(_)) => Ok(None),
                    read => read.map(Some),
                }
            }
            _ => Ok(None),
        }
    }

    fn read_seek_head(&mut self, body: &[u8]) {
        for (_, seek) in children(body).filter(|(id, _)| *id == 0x4DBB) {
            let (mut wanted, mut at) = (0, None);
            for (id, body) in children(seek) {
                match id {
                    0x53AB => wanted = uint(body) as u32,
                    0x53AC => at = self.segment.checked_add(uint(body)),
                    _ => {}
                }
            }
            if let Some(at) = at {
                self.seek_head.entry(wanted).or_insert(at);
            }
        }
    }

    fn read_info(&mut self, body: &[u8]) {
        let mut duration = 0.0;
        for (id, body) in children(body) {
            match id {
                0x2A_D7B1 => self.scale = uint(body).clamp(1, 1_000_000_000_000),
                0x4489 => duration = float(body),
                _ => {}
            }
        }
        let duration = duration * self.scale as f64 / 100.0;
        self.duration = (duration >= 1.0 && duration < i64::MAX as f64 / 4.0).then_some(duration as Ticks);
    }

    fn read_tracks(&mut self, body: &[u8], tracks: &mut Tracks, to_81: bool) {
        let mut sounds = 0;
        for (_, entry) in children(body).filter(|(id, _)| *id == 0xAE).take(1000) {
            let entry = Entry::read(entry);
            let ordinal = sounds;
            sounds += usize::from(entry.kind == 2);
            let taken = self.lanes.iter().any(|l| l.number == entry.number) || entry.number > u64::from(u32::MAX);
            let Some(packing) = entry.packing.clone().filter(|_| !taken) else { continue };
            let stream = match entry.kind {
                1 => entry.video(to_81),
                2 => entry.audio(ordinal),
                _ => None,
            };
            let Some(mut stream) = stream else { continue };
            stream.preroll = (entry.preroll / 100).min(SECOND as u64) as Ticks;
            self.lanes.push(Lane {
                number: entry.number,
                index: tracks.streams.len(),
                packing,
                frame: Some((entry.frame / 100) as Ticks).filter(|f| (1..60 * SECOND).contains(f)),
                delay: (entry.delay / 100).min(SECOND as u64) as Ticks,
            });
            tracks.streams.push(stream);
        }
    }

    /// Keeps the cues of the track that jumps go by: the video's, else the sound's.
    fn read_cues(&mut self, body: &[u8], tracks: &Tracks) {
        self.cues_of = played(tracks);
        let wanted = self.cues_of.map(u64::from);
        let mut cues = Vec::new();
        let mut others = Vec::new();
        for (_, point) in children(body).filter(|(id, _)| *id == 0xBB) {
            let mut time = 0;
            for (id, body) in children(point) {
                match id {
                    0xB3 => time = uint(body),
                    0xB7 => {
                        let (mut track, mut at) = (0, None);
                        for (id, body) in children(body) {
                            match id {
                                0xF7 => track = uint(body),
                                0xF1 => at = self.segment.checked_add(uint(body)),
                                _ => {}
                            }
                        }
                        let Some(at) = at else { continue };
                        if Some(track) == wanted {
                            cues.push(Cue { time, at });
                        } else if cues.is_empty() {
                            others.push(Cue { time, at });
                        }
                    }
                    _ => {}
                }
            }
        }
        if cues.is_empty() {
            cues = others;
        }
        cues.sort_by_key(|c| c.time);
        cues.shrink_to_fit();
        self.cues = Some(cues);
    }

    /// The time of the last block, for a file that doesn't say how long it is.
    fn last_time(&mut self) -> Option<i64> {
        let len = self.reader.len()?;
        let mut reader = self.reader.another();
        let mut last = None;
        // Most often a small part of the end has it.
        for tail in [512 << 10, 2 << 20, 8 << 20] {
            let from = len.saturating_sub(tail).max(self.first_cluster);
            reader.seek(from);
            while let Ok(Some((at, time))) = next_cluster(&mut reader, len) {
                last = Some((at, time));
                reader.seek(at + 4);
            }
            // Or all of it was read.
            if last.is_some() || from == self.first_cluster {
                break;
            }
        }
        let (at, time) = last?;
        reader.seek(at);
        let mut end = time;
        while let Ok(head) = reader.peek(24)
            && let Some((id, header, size)) = element(head)
        {
            match id {
                // What is in them comes next.
                id::CLUSTER | id::BLOCK_GROUP => reader.consume(header),
                _ => {
                    if matches!(id, id::SIMPLE_BLOCK | id::BLOCK)
                        && let Some((_, track)) = number(&head[header..])
                        && let Some(later) = head.get(header + track..header + track + 2)
                    {
                        end = end.max(time + i64::from(i16::from_be_bytes([later[0], later[1]])));
                    }
                    let Some(size) = size else { break };
                    reader.skip(header as u64 + size);
                }
            }
        }
        Some(end)
    }

    /// The last cluster that starts at or before `to`, found by reading here and there.
    fn search(&mut self, to: Ticks) -> Result<u64> {
        let end = self.end.into_iter().chain(self.reader.len()).min().unwrap_or(0);
        let scale = self.scale;
        let of = |time: i64| (i128::from(time) * i128::from(scale) / 100).min(i128::from(i64::MAX)) as Ticks;
        let reader = &mut self.reader;
        search::last_before(self.first_cluster..end, search::NEAR, self.duration, to, |from, end| {
            reader.seek(from);
            Ok(next_cluster(reader, end)?.map(|(at, time)| (at, of(time))))
        })
    }

    /// Reads one element; false at the end.
    fn element(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let at = self.reader.position();
        if self.end.is_some_and(|end| at >= end) {
            return Ok(false);
        }
        if let Some(Cluster { end: Some(end), .. }) = self.cluster
            && at >= end
        {
            self.cluster = None;
            // A block that says it is longer than its cluster is wrong about one of the two.
            if at > end {
                return Err(Error::Format("a block runs over its cluster".into()));
            }
        }
        let head = self.reader.peek(12)?;
        if head.is_empty() {
            return Ok(false);
        }
        let Some((id, len, size)) = element(head) else {
            return Err(Error::Format("no element where one should be".into()));
        };
        match id {
            id::CLUSTER => {
                self.reader.consume(len);
                let end = size.map(|size| at.saturating_add(len as u64).saturating_add(size));
                self.cluster = Some(Cluster { end, time: None });
                return Ok(true);
            }
            id::SEEK_HEAD | id::INFO | id::TRACKS | id::CUES | id::CHAPTERS | id::TAGS | id::ATTACHMENTS => {
                self.cluster = None;
            }
            _ => {}
        }
        let size = size.ok_or_else(|| Error::Format("an element of no known size".into()))?;
        let to = at + len as u64 + size.min(u64::MAX / 4);
        if let Some(Cluster { end: Some(end), .. }) = self.cluster
            && to > end
        {
            return Err(Error::Format("an element runs over its cluster".into()));
        }
        self.reader.consume(len);
        match (id, &mut self.cluster) {
            (id::TIMESTAMP, Some(cluster)) => {
                let time = uint(&self.reader.read(size, 8)?);
                cluster.time = Some(time.min(i64::MAX as u64 / 4) as i64);
            }
            (id::SIMPLE_BLOCK, Some(_)) => {
                if let Some(block) = self.frames(tracks, size, true)? {
                    self.give(tracks, block, None, 0);
                }
            }
            (id::BLOCK_GROUP, Some(_)) => self.group(tracks, to)?,
            _ => self.reader.seek(to),
        }
        Ok(true)
    }

    /// A block with what is said beside it. That may come after it, whether it is a keyframe too.
    fn group(&mut self, tracks: &mut Tracks, to: u64) -> Result<()> {
        let mut block = None;
        let (mut duration, mut padding, mut keyframe) = (None, 0, true);
        while self.reader.position() < to {
            let at = self.reader.position();
            let Some((id, len, Some(size))) = element(self.reader.peek(12)?) else {
                return Err(Error::Format("no element where one should be".into()));
            };
            let end = at + len as u64 + size.min(u64::MAX / 4);
            if end > to {
                return Err(Error::Format("an element runs over its group".into()));
            }
            self.reader.consume(len);
            match id {
                id::BLOCK => {
                    let Some(read) = self.frames(tracks, size, false)? else {
                        self.reader.seek(to);
                        return Ok(());
                    };
                    block = Some(read);
                }
                id::PADDING => padding = signed(&self.reader.read(size, 8)?),
                id::BLOCK_DURATION => duration = Some(uint(&self.reader.read(size, 8)?)),
                id::REFERENCE => {
                    keyframe = false;
                    self.reader.seek(end);
                }
                _ => self.reader.seek(end),
            }
        }
        if let Some(mut block) = block {
            block.keyframe = keyframe;
            let duration = duration.map(|d| self.ticks(d.min(i64::MAX as u64 / 4) as i64));
            self.give(tracks, block, duration, padding);
        }
        Ok(())
    }

    /// Passes on a block's frames; `padding` is how much of the last one's end is none of the
    /// sound, in nanoseconds.
    fn give(&mut self, tracks: &mut Tracks, block: Block, duration: Option<Ticks>, padding: i64) {
        let lane = &self.lanes[block.lane];
        let (index, delay) = (lane.index, lane.delay);
        let count = block.frames.len() as Ticks;
        let mut pts = self.ticks(block.time) - delay;
        let whole = duration.filter(|d| *d > 0).map(|d| d / count.max(1)).or(lane.frame);
        let last = block.frames.len() - 1;
        for (n, data) in block.frames.into_iter().enumerate() {
            if n == last {
                tracks.streams[index].padding = padding / 100;
            }
            let mut each = whole;
            if let Track::Audio(track) = &tracks.streams[index].track
                && let Some(holds) = crate::track::audio_duration(track, &data)
            {
                // A last block said to last less than it holds: the rest is padding.
                let said = duration.filter(|said| *said > 0 && last == 0 && padding == 0);
                let short = said.filter(|said| holds - said > SECOND / 1000);
                if let Some(said) = short {
                    tracks.streams[index].padding = holds - said;
                }
                each = Some(holds);
            }
            tracks.packet(index, pts, None, each, block.keyframe, data);
            pts += each.unwrap_or(0);
        }
    }

    /// Reads a block of `size` bytes; none when nobody wants it. `simple` ones say themselves
    /// whether they are keyframes.
    fn frames(&mut self, tracks: &mut Tracks, size: u64, simple: bool) -> Result<Option<Block>> {
        let end = self.reader.position() + size;
        let head = self.reader.peek(size.min(12) as usize)?;
        let damaged = || Error::Format("a damaged block".into());
        let (number, len) = number(head).ok_or_else(damaged)?;
        let rest = head.get(len..len + 3).ok_or_else(damaged)?;
        let (relative, flags) = (i16::from_be_bytes([rest[0], rest[1]]), rest[2]);
        let keyframe = flags & 0x80 != 0;
        let lane = self.lanes.iter().position(|l| l.number == number);
        let lane = lane.filter(|l| tracks.takes(self.lanes[*l].index, simple.then_some(keyframe)));
        let (Some(lane), Some(time)) = (lane, self.cluster.and_then(|c| c.time)) else {
            self.reader.seek(end);
            return Ok(None);
        };
        self.reader.consume(len + 3);
        let size = size - (len + 3) as u64;
        if size > MAX_SAMPLE {
            return Err(Error::Format("a block too large".into()));
        }
        let size = size as usize;
        let packing = &self.lanes[lane].packing;
        let mut frames = Vec::with_capacity(1);
        if flags & 6 == 0 {
            let mut data = match packing {
                Packing::Stripped(prefix) => prefix.clone(),
                _ => Vec::new(),
            };
            self.reader.read_to(&mut data, size)?;
            frames.push(data);
        } else {
            let mut data = Vec::new();
            self.reader.read_to(&mut data, size)?;
            let sizes = laced(&data, flags >> 1 & 3).ok_or_else(damaged)?;
            let mut at = data.len() - sizes.iter().sum::<usize>();
            for size in sizes {
                let mut frame = match packing {
                    Packing::Stripped(prefix) => prefix.clone(),
                    _ => Vec::new(),
                };
                frame.extend_from_slice(&data[at..at + size]);
                at += size;
                frames.push(frame);
            }
        }
        if *packing == Packing::Zlib {
            // All of a block's frames together take no more than one sample may.
            let mut left = MAX_SAMPLE as usize;
            for frame in &mut frames {
                *frame = inflate(frame, left).ok_or_else(damaged)?;
                left = left.saturating_sub(frame.capacity());
            }
        }
        Ok(Some(Block { lane, time: time.saturating_add(i64::from(relative)), keyframe, frames }))
    }
}

struct Block {
    lane: usize,
    time: i64,
    keyframe: bool,
    frames: Vec<Vec<u8>>,
}

impl Container for Mkv {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let (at, cluster) = (self.reader.position(), self.cluster);
        match self.element(tracks) {
            Err(Error::Format(_)) => {
                // Damaged here: on from the next cluster, if one follows.
                let from = cluster.and_then(|c| c.end).filter(|end| *end > at && self.is_cluster(*end));
                self.reader.seek(from.unwrap_or(at + 1));
                self.cluster = None;
                tracks.wait_for_keyframe();
                Ok(from.is_some() || self.reader.find(&id::CLUSTER.to_be_bytes(), MAX_SEARCH)?.is_some())
            }
            Err(e) => {
                self.reader.seek(at);
                self.cluster = cluster;
                Err(e)
            }
            read => read,
        }
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        if self.cues.is_none() || self.cues_of != played(tracks) {
            match self.elsewhere(id::CUES, MAX_CUES)? {
                Some(body) => self.read_cues(&body, tracks),
                None => drop(self.cues.get_or_insert_default()),
            }
            self.cues_of = played(tracks);
        }
        self.cluster = None;
        // Rounded as the file's own times are.
        let scale = i128::from(self.scale);
        let time = ((i128::from(to) * 100 + scale / 2) / scale).clamp(0, i128::from(i64::MAX)) as u64;
        let cues = self.cues.as_deref().unwrap_or_default();
        let next = cues.partition_point(|c| c.time <= time);
        // Of several keyframes in a cluster, the first one comes first.
        let several = next >= 2 && cues[next - 2].at == cues[next - 1].at;
        // Before the first cue, from the first cluster.
        let at = match next.checked_sub(1) {
            Some(last) => cues[last].at,
            None if !cues.is_empty() || to <= 0 => self.first_cluster,
            None => self.search(to)?,
        };
        self.reader.seek(at);
        if self.reader.peek(4)? != id::CLUSTER.to_be_bytes() {
            // Cues that point nowhere, of a file cut or joined carelessly.
            self.cues = Some(Vec::new());
            let at = self.search(to)?;
            self.reader.seek(at);
        }
        Ok(!several && self.cues.as_ref().is_some_and(|cues| !cues.is_empty()))
    }
}

impl Mkv {
    /// Whether a cluster (or another of the segment's elements) starts at `at`. A failure to read
    /// there says no.
    fn is_cluster(&mut self, at: u64) -> bool {
        self.reader.seek(at);
        self.reader.peek(4).is_ok_and(|head| head == id::CLUSTER.to_be_bytes() || head == id::CUES.to_be_bytes())
    }
}

/// The track that jumps go by: the video that is played, else the first, else the sound.
fn played(tracks: &Tracks) -> Option<u32> {
    let video = tracks.video_index().or_else(|| tracks.streams.iter().position(|s| s.is_video()));
    tracks.streams.get(video.unwrap_or(0)).map(|s| s.id)
}

/// Reads the header of the element that must come next.
fn head(reader: &mut Reader, wanted: u32) -> Result<(u32, Option<u64>)> {
    loop {
        match element(reader.peek(12)?) {
            Some((id, len, size)) if id == wanted => {
                reader.consume(len);
                return Ok((id, size));
            }
            // Padding.
            Some((0xEC | id::CRC, len, Some(size))) => reader.skip(len as u64 + size),
            _ => return Err(Error::Format("not a Matroska file".into())),
        }
    }
}

/// The next cluster from where `reader` stands on, before `end`: where it starts, and its time.
fn next_cluster(reader: &mut Reader, end: u64) -> Result<Option<(u64, i64)>> {
    loop {
        let from = reader.position();
        let Some(at) = reader.find(&id::CLUSTER.to_be_bytes(), end.saturating_sub(from).min(MAX_SEARCH))? else {
            return Ok(None);
        };
        if at >= end {
            return Ok(None);
        }
        let head = reader.peek(64)?;
        if let Some((_, len, _)) = element(head) {
            for (id, body) in children(&head[len..]).take(3) {
                match id {
                    id::TIMESTAMP if body.len() <= 8 => {
                        return Ok(Some((at, uint(body).min(i64::MAX as u64 / 4) as i64)));
                    }
                    id::CRC | 0xEC | 0xA7 | 0xAB => {}
                    _ => break,
                }
            }
        }
        // The same four bytes inside a frame.
        reader.consume(4);
    }
}

/// The sizes of the frames laced in a block, whose bytes end `data`.
fn laced(data: &[u8], how: u8) -> Option<Vec<usize>> {
    let count = usize::from(*data.first()?) + 1;
    let mut at = 1;
    let mut sizes = Vec::with_capacity(count);
    if how == 2 {
        let each = (data.len() - 1) / count;
        return (each > 0 && each * count == data.len() - 1).then(|| vec![each; count]);
    }
    let mut total = 0usize;
    for frame in 0..count - 1 {
        let size = if how == 1 {
            let mut size = 0;
            loop {
                let byte = *data.get(at)?;
                at += 1;
                size += i64::from(byte);
                if byte != 255 {
                    break;
                }
            }
            size
        } else {
            let (n, len) = number(data.get(at..)?)?;
            at += len;
            if frame == 0 {
                n as i64
            } else {
                // The difference from the one before, around the middle of what it can hold.
                sizes[frame - 1] as i64 + n as i64 - ((1i64 << (7 * len - 1)) - 1)
            }
        };
        let size = usize::try_from(size).ok()?;
        total = total.checked_add(size)?;
        sizes.push(size);
    }
    sizes.push(data.len().checked_sub(at)?.checked_sub(total)?);
    Some(sizes)
}

fn inflate(data: &[u8], most: usize) -> Option<Vec<u8>> {
    miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(data, most).ok()
}

/// A track as the file describes it.
#[derive(Default)]
struct Entry {
    number: u64,
    kind: u64,
    codec: String,
    private: Vec<u8>,
    default: bool,
    frame: u64,
    delay: u64,
    preroll: u64,
    language: Option<String>,
    title: Option<String>,
    /// None when it is encrypted, or packed in a way not known here.
    packing: Option<Packing>,
    width: u32,
    height: u32,
    display: Option<(u64, u64)>,
    interlaced: Option<bool>,
    color: Color,
    hdr10: Option<Hdr10>,
    bits: Option<u8>,
    dovi: Option<crate::Dovi>,
    rate: f64,
    channels: u32,
    depth: u32,
}

impl Entry {
    fn read(body: &[u8]) -> Entry {
        let mut entry = Entry {
            kind: u64::MAX,
            default: true,
            packing: Some(Packing::None),
            rate: 8000.0,
            channels: 1,
            ..Entry::default()
        };
        let mut tag = None;
        for (id, body) in children(body) {
            match id {
                0xD7 => entry.number = uint(body),
                0x83 if entry.kind == u64::MAX => entry.kind = uint(body),
                0x86 => entry.codec = text(body),
                0x63A2 => entry.private = body.to_vec(),
                0x88 => entry.default = uint(body) != 0,
                0x23_E383 => entry.frame = uint(body),
                0x56AA => entry.delay = uint(body),
                0x56BB => entry.preroll = uint(body),
                0x22_B59C => entry.language = Some(text(body)),
                0x22_B59D => tag = Some(text(body)),
                0x536E => entry.title = Some(text(body)).filter(|t| !t.is_empty()),
                0x6D80 => entry.packing = packing(body),
                0x41E4 => {
                    let find = |wanted| children(body).find(|(id, _)| *id == wanted).map(|(_, body)| body);
                    let kind = find(0x41E7).map(|b| (uint(b) as u32).to_be_bytes());
                    if kind.is_some_and(|kind| dovi::is_record(&kind)) {
                        match find(0x41ED).and_then(dovi::record) {
                            Some((record, true)) => entry.dovi = Some(record),
                            // Another track's enhancement layer, which nothing here decodes.
                            Some((_, false)) => entry.kind = 0,
                            None => {}
                        }
                    }
                }
                0xE0 => entry.read_video(body),
                0xE1 => {
                    for (id, body) in children(body) {
                        match id {
                            0xB5 => entry.rate = float(body),
                            0x9F => entry.channels = uint(body).min(255) as u32,
                            0x6264 => entry.depth = uint(body).min(64) as u32,
                            _ => {}
                        }
                    }
                }
                _ => {}
            }
        }
        entry.language = tag.or(entry.language).filter(|l| !l.is_empty() && l != "und");
        entry
    }

    fn read_video(&mut self, body: &[u8]) {
        let (mut wide, mut high, mut unit) = (0, 0, 0);
        for (id, body) in children(body) {
            match id {
                0xB0 => self.width = uint(body).min(1 << 16) as u32,
                0xBA => self.height = uint(body).min(1 << 16) as u32,
                0x54B0 => wide = uint(body).min(1 << 20),
                0x54BA => high = uint(body).min(1 << 20),
                0x54B2 => unit = uint(body),
                0x9A => {
                    self.interlaced = match uint(body) {
                        1 => Some(true),
                        2 => Some(false),
                        _ => None,
                    }
                }
                0x55B0 => self.read_color(body),
                _ => {}
            }
        }
        // In pixels, centimeters or inches, or as a ratio: a shape all the same.
        if unit <= 3 && wide > 0 && high > 0 {
            self.display = Some((wide, high));
        }
    }

    fn read_color(&mut self, body: &[u8]) {
        let mut light = (0, 0);
        let mut mastering = None;
        for (id, body) in children(body) {
            let n = uint(body).min(u64::from(u16::MAX));
            match id {
                0x55B1 => self.color.matrix = n as u8,
                0x55B2 => self.bits = Some(n as u8).filter(|b| *b > 0),
                0x55B9 => self.color.full_range = n == 2,
                0x55BA => self.color.transfer = n as u8,
                0x55BB => self.color.primaries = n as u8,
                0x55BC => light.0 = n as u16,
                0x55BD => light.1 = n as u16,
                0x55D0 => {
                    let mut values = [0.0; 10];
                    for (id, body) in children(body) {
                        if let Some(value) = values.get_mut((id as usize).wrapping_sub(0x55D1)) {
                            *value = float(body);
                        }
                    }
                    let point =
                        |n: usize| ((values[n] * 50_000.0).round() as u16, (values[n + 1] * 50_000.0).round() as u16);
                    mastering = Some(Hdr10 {
                        red: point(0),
                        green: point(2),
                        blue: point(4),
                        white: point(6),
                        max_luminance: (values[8] * 10_000.0).round() as u32,
                        min_luminance: (values[9] * 10_000.0).round() as u32,
                        ..Hdr10::default()
                    });
                }
                _ => {}
            }
        }
        if mastering.is_some() || light != (0, 0) {
            let mastering = mastering.unwrap_or_default();
            self.hdr10 = Some(Hdr10 { max_cll: light.0, max_fall: light.1, ..mastering });
        }
    }

    fn video(&self, to_81: bool) -> Option<Stream> {
        let mut config = &self.private[..];
        let codec = match self.codec.as_str() {
            "V_MPEG4/ISO/AVC" => VideoCodec::H264,
            "V_MPEGH/ISO/HEVC" => VideoCodec::Hevc,
            "V_VP8" => VideoCodec::Vp8,
            "V_VP9" => VideoCodec::Vp9,
            "V_AV1" => VideoCodec::Av1,
            "V_MPEG2" => VideoCodec::Mpeg2,
            "V_MPEG4/ISO/SP" | "V_MPEG4/ISO/ASP" | "V_MPEG4/ISO/AP" => VideoCodec::Mpeg4,
            "V_MS/VFW/FOURCC" => {
                let image = vfw::image(config)?;
                config = image.config;
                image.codec?
            }
            _ => return None,
        };
        let par = self
            .display
            .filter(|_| self.width > 0 && self.height > 0)
            .map(|(wide, high)| reduced((wide * u64::from(self.height), high * u64::from(self.width))));
        let said = Said {
            width: self.width,
            height: self.height,
            // Sizes a pixel or so off the shape round to the same picture.
            par: par.map(|(w, h)| if w.abs_diff(h) * 200 < w { (1, 1) } else { (w, h) }),
            fps: rate_of_nanos(self.frame),
            interlaced: self.interlaced,
            color: self.color,
            hdr10: self.hdr10,
            dovi: self.dovi,
            bit_depth: self.bits,
            ..Said::default()
        };
        Some(Stream::video(self.number as u32, codec, config, said, to_81))
    }

    fn audio(&self, ordinal: usize) -> Option<Stream> {
        let mut private = &self.private[..];
        let mut big = false;
        let mut depth = self.depth;
        let codec = match self.codec.as_str() {
            "A_AC3" | "A_AC3/BSID9" | "A_AC3/BSID10" => AudioCodec::Ac3,
            "A_EAC3" => AudioCodec::Eac3,
            "A_TRUEHD" => AudioCodec::TrueHd,
            c if c.starts_with("A_DTS") => AudioCodec::Dts,
            "A_FLAC" => AudioCodec::Flac,
            "A_ALAC" => AudioCodec::Alac,
            "A_MPEG/L3" => AudioCodec::Mp3,
            "A_MPEG/L2" => AudioCodec::Mp2,
            "A_OPUS" => AudioCodec::Opus,
            "A_VORBIS" => AudioCodec::Vorbis,
            "A_PCM/INT/LIT" => AudioCodec::Pcm,
            "A_PCM/INT/BIG" => {
                big = true;
                AudioCodec::Pcm
            }
            "A_PCM/FLOAT/IEEE" => AudioCodec::PcmFloat,
            "A_MS/ACM" => {
                let wave = vfw::wave(private)?;
                (depth, private) = (wave.bits, wave.config);
                wave.codec?
            }
            c if c.starts_with("A_AAC") => AudioCodec::Aac,
            _ => return None,
        };
        let mut track = AudioTrack {
            sample_rate: self.rate.clamp(0.0, 1e6) as u32,
            channels: self.channels,
            bits: depth,
            language: self.language.clone(),
            title: self.title.clone(),
            default: self.default,
            ..audio_track(codec, ordinal)
        };
        match codec {
            AudioCodec::Aac => {
                track.header = match audio::aac_config(private) {
                    Some(_) => private.to_vec(),
                    None => audio::aac_lc(track.sample_rate, track.channels)?.to_vec(),
                };
                let said = audio::aac_config(&track.header)?;
                (track.sample_rate, track.channels) = (said.sample_rate, said.channels);
            }
            AudioCodec::Flac => {
                track.header = audio::flac_header(private.strip_prefix(b"fLaC")?)?;
                let (rate, channels, bits, _) = audio::flac_info(&track.header[8..])?;
                (track.sample_rate, track.channels, track.bits) = (rate, channels, bits);
            }
            AudioCodec::Opus => {
                track.header = Some(private).filter(|h| h.starts_with(b"OpusHead"))?.to_vec();
                (track.sample_rate, track.channels) = (48_000, u32::from(*private.get(9)?));
            }
            AudioCodec::Vorbis => {
                track.header = private.to_vec();
                let [info, ..] = audio::vorbis_headers(private)?;
                let (channels, rate) = audio::vorbis_info(info)?;
                (track.sample_rate, track.channels) = (rate, channels);
            }
            AudioCodec::Alac => {
                let cookie = audio::alac_cookie(private)?;
                track.header = cookie.to_vec();
                (track.bits, track.channels) = (u32::from(cookie[5]), u32::from(cookie[9]));
                track.sample_rate = bits::be32(cookie, 20)?;
            }
            AudioCodec::Pcm | AudioCodec::PcmFloat => {
                if !matches!(track.bits, 8 | 16 | 24 | 32 | 64) || track.channels == 0 || track.sample_rate == 0 {
                    return None;
                }
                track.bitrate = track.sample_rate.checked_mul(track.channels * track.bits);
            }
            _ => {}
        }
        let bytes = track.bits as usize / 8;
        let stream = Stream::audio(self.number as u32, track);
        Some(if big { stream.swapped(bytes) } else { stream })
    }
}

/// How the frames of a track are packed; none when that isn't known here.
fn packing(body: &[u8]) -> Option<Packing> {
    let mut found = Packing::None;
    for (_, encoding) in children(body).filter(|(id, _)| *id == 0x6240) {
        let find = |wanted| children(encoding).find(|(id, _)| *id == wanted).map(|(_, body)| body);
        if find(0x5033).map_or(0, uint) != 0 || found != Packing::None {
            return None;
        }
        // Whether the frames are packed, and not only the codec's header.
        let frames = find(0x5032).is_none_or(|scope| uint(scope) & 1 == 1);
        let compression = find(0x5034).unwrap_or_default();
        let find = |wanted| children(compression).find(|(id, _)| *id == wanted).map(|(_, body)| body);
        if frames {
            found = match find(0x4254).map_or(0, uint) {
                0 => Packing::Zlib,
                3 => {
                    let stripped = find(0x4255).unwrap_or_default();
                    Packing::Stripped(Some(stripped).filter(|s| s.len() <= MAX_STRIPPED)?.to_vec())
                }
                _ => return None,
            };
        }
    }
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_say_their_id_and_size() {
        assert_eq!(element(&[0x1A, 0x45, 0xDF, 0xA3, 0x84]), Some((id::EBML, 5, Some(4))));
        assert_eq!(element(&[0xA3, 0x40, 0x02]), Some((0xA3, 3, Some(2))));
        assert_eq!(element(&[0xA3, 0xFF]), Some((0xA3, 2, None)));
        let unknown = [0x1F, 0x43, 0xB6, 0x75, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF];
        assert_eq!(element(&unknown), Some((id::CLUSTER, 12, None)));
        assert_eq!(element(&[0x08, 0, 0, 0, 0, 0, 0]), None);
        assert_eq!(element(&[0xA3]), None);
    }

    #[test]
    fn frames_laced_every_way() {
        let of = |how, head: &[u8], frames: usize| laced(&[head, &vec![0; frames]].concat(), how);
        assert_eq!(of(1, &[2, 255, 5, 3], 300), Some(vec![260, 3, 37]));
        assert_eq!(of(2, &[3], 40), Some(vec![10; 4]));
        assert_eq!(of(2, &[3], 41), None);
        // 800 as two bytes, then 500 and what is left, by their differences.
        assert_eq!(of(3, &[2, 0x43, 0x20, 0x5E, 0xD3], 2300), Some(vec![800, 500, 1000]));
        assert_eq!(of(3, &[1, 0x43, 0x20], 700), None, "more than there is");
        assert_eq!(laced(&[], 1), None);
    }

    #[test]
    fn frames_are_unpacked() {
        let packed = miniz_oxide::deflate::compress_to_vec_zlib(&[7; 5000], 6);
        assert_eq!(inflate(&packed, 5000), Some(vec![7; 5000]));
        assert_eq!(inflate(&packed, 4999), None, "more than is left of its block");
        assert_eq!(inflate(&packed[..8], 5000), None);
        let encoding = |inner: &[u8]| {
            let mut body = vec![0x50, 0x34, 0x80 | inner.len() as u8];
            body.extend_from_slice(inner);
            [&[0x62, 0x40, 0x80 | body.len() as u8][..], &body].concat()
        };
        assert_eq!(
            packing(&encoding(&[0x42, 0x54, 0x81, 3, 0x42, 0x55, 0x82, 0x0B, 0x77])),
            Some(Packing::Stripped(vec![0x0B, 0x77]))
        );
        assert_eq!(packing(&encoding(&[])), Some(Packing::Zlib), "the default");
        assert_eq!(packing(&encoding(&[0x42, 0x54, 0x81, 1])), None, "bzip2");
        assert_eq!(packing(&[]), Some(Packing::None));
    }
}

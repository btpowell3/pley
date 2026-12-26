//! MPEG-TS: files, Blu-ray's M2TS among them, and channels that never end.

mod parser;
mod tables;

use std::ops::Range;

pub(crate) use parser::{Event, Lane, PACKET, Packet, Packets, Parser, header, time};
pub(crate) use tables::{Carries, carried, language};

use crate::reading::{Container, Tracks};
use crate::source::Reader;
use crate::track::Stream;
use crate::{Error, Result, SECOND, Ticks, search};

/// Times are kept in 33 bits.
const WRAP: i64 = 1 << 33;
/// A second by the streams' clock.
const CLOCK: i64 = 90_000;
/// Where the server's segments, and every file FFmpeg writes, put the beginning.
const SERVERS_START: i64 = 126_000;
/// How far times go on or back by themselves; further, and the clock was set anew.
const AHEAD: i64 = 10 * CLOCK;
const BACK: i64 = CLOCK;
/// How much is read in search of the program's table, and then of the streams' first times.
const MAX_START: u64 = 16 << 20;
/// How much of a channel is read for something of it to come: more than ten seconds of a rich one.
const MAX_JOINING: u64 = 48 << 20;
/// How much of the end is read for the last time.
const TAIL: u64 = 1 << 20;
/// Of how many streams the last time is looked for.
const MAX_LAST: usize = 8;
/// The most held until it is known where the timeline starts: seconds of a rich channel, or a clock
/// that stands still.
const MAX_HELD: usize = 16 << 20;
/// How far back from a time a keyframe is looked for first.
pub(crate) const BEFORE: Ticks = 2 * SECOND;

/// Puts a stream's times on one line that goes on through wraps and jumps of its clock.
#[derive(Default)]
pub(crate) struct Timeline {
    /// What is added to a time as the stream has it, and what was before the last jump: streams
    /// don't jump at the same packet.
    offset: i64,
    before: Option<i64>,
    last: Vec<Last>,
    /// The last time of all: about where the next one is of a stream without any.
    near: i64,
    /// Where the next packet goes, whatever its time.
    joins: Option<Join>,
}

enum Join {
    At(i64),
    /// After the last one of its stream.
    On,
}

/// The last packet of a stream.
struct Last {
    id: u32,
    time: i64,
    /// How much later than the one before it was.
    step: i64,
    offset: i64,
}

impl Timeline {
    /// A line whose 0 is `base` by the stream's clock, read from around `near` on.
    pub fn new(base: i64, near: Ticks) -> Timeline {
        Timeline { offset: -base, before: None, last: Vec::new(), near: near * 9 / 1000, joins: None }
    }

    /// Goes on at `at` with what comes next, by whatever clock it has.
    pub fn join(&mut self, at: Ticks) {
        self.joins = Some(Join::At(at * 9 / 1000));
    }

    /// Goes on with what comes next where what was read ends, by whatever clock it has.
    pub fn go_on(&mut self) {
        self.joins.get_or_insert(Join::On);
    }

    /// Goes on around `near`, by the clock there was.
    pub fn read_from(&mut self, near: Ticks) {
        self.last.clear();
        (self.before, self.near) = (None, near * 9 / 1000);
    }

    /// Where what comes next would go on.
    pub fn now(&self) -> Ticks {
        let now = match self.joins {
            Some(Join::At(at)) => at,
            _ => self.end(),
        };
        now * 1000 / 9
    }

    /// The end of what was read of any stream.
    fn end(&self) -> i64 {
        self.last.iter().map(|last| last.time + last.step).max().unwrap_or(self.near)
    }

    /// When a packet is shown and decoded, and whether the clock was set anew before it.
    pub fn place(&mut self, packet: &Packet) -> (Ticks, Option<Ticks>, bool) {
        let raw = packet.dts.unwrap_or(packet.pts);
        if let Some(join) = self.joins.take() {
            let own = self.last.iter().find(|last| last.id == packet.id);
            let at = match (join, own) {
                (Join::At(at), _) => at,
                (Join::On, Some(last)) => last.time + last.step,
                (Join::On, None) => self.end(),
            };
            self.last.clear();
            (self.before, self.near, self.offset) = (None, at, at - raw);
        }
        let known = self.last.iter_mut().find(|last| last.id == packet.id);
        let near = known.as_ref().map_or(self.near, |last| last.time);
        // The way round the clock that is nearest.
        let by = |offset: i64| near + (raw + offset - near + WRAP / 2).rem_euclid(WRAP) - WRAP / 2;
        // By itself or, after a pause of its own, with the others.
        let along = |time: i64, near: i64| (-BACK..AHEAD).contains(&(time - near));
        let goes_on = |offset: &i64| along(by(*offset), near) || along(by(*offset), self.near);
        let offsets = [Some(self.offset), self.before].into_iter().flatten();
        let (time, jumped) = match (known, { offsets }.find(goes_on)) {
            (Some(last), Some(offset)) => {
                let jumped = last.offset != offset;
                let step = by(offset) - near;
                if (1..CLOCK).contains(&step) && !jumped {
                    last.step = step;
                }
                (last.time, last.offset) = (by(offset), offset);
                (last.time, jumped)
            }
            (Some(last), None) => {
                last.time = near + last.step;
                last.offset = last.time - raw;
                (self.before, self.offset) = (Some(self.offset), last.offset);
                (last.time, true)
            }
            (None, _) => {
                let time = by(self.offset);
                self.last.push(Last { id: packet.id, time, step: 0, offset: self.offset });
                (time, false)
            }
        };
        self.near = time;
        let later = (packet.pts - raw + WRAP / 2).rem_euclid(WRAP) - WRAP / 2;
        let ticks = |time: i64| time * 1000 / 9;
        (ticks(time + later) + packet.after, packet.dts.map(|_| ticks(time)), jumped)
    }
}

/// Passes what the parser found to the tracks.
pub(crate) fn pass(event: Event, timeline: &mut Timeline, tracks: &mut Tracks) {
    match event {
        Event::Streams(streams) => take_on(streams, tracks),
        Event::Sound(id, track) => {
            if let Some(index) = tracks.index(id) {
                tracks.streams[index].became(track);
                if tracks.is_primed() {
                    tracks.announce();
                }
            }
        }
        Event::Packet(packet) => {
            let Some(index) = tracks.index(packet.id) else { return };
            let (pts, dts, jumped) = timeline.place(&packet);
            if jumped {
                tracks.gap_in(index);
            }
            tracks.packet(index, pts, dts, None, packet.keyframe, packet.data);
        }
    }
}

/// Takes on a program's streams, keeping what is known of those that go on.
pub(crate) fn take_on(streams: Vec<Stream>, tracks: &mut Tracks) {
    tracks.others_follow();
    let mut before = std::mem::take(&mut tracks.streams);
    for mut stream in streams {
        stream.also_said(&tracks.told);
        if let Some(old) = before.iter().position(|old| old.id == stream.id && old.goes_on_as(&stream)) {
            stream = before.swap_remove(old);
        }
        tracks.streams.push(stream);
    }
    if tracks.is_primed() {
        tracks.announce();
    } else {
        tracks.choose();
    }
}

/// How packets lie in what is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    /// Where the first one starts.
    pub first: u64,
    pub stride: usize,
}

/// Whether a packet may start at `at`: every one says that it holds something. The time stamp
/// before a disc's may have the byte they start with, the same for many in a row, and says nothing.
fn starts(data: &[u8], at: usize) -> bool {
    data.get(at) == Some(&0x47) && data.get(at + 3).is_none_or(|b| b & 0x30 != 0)
}

/// Finds the packets in the first bytes of a file.
pub(crate) fn layout(head: &[u8]) -> Option<Layout> {
    const IN_A_ROW: usize = 5;
    let places = memchr::memchr_iter(0x47, head).take_while(|from| *from < 4096);
    for from in places.filter(|from| starts(head, *from)) {
        for stride in [PACKET, 192, 204] {
            let packets = (1..IN_A_ROW).map(|n| from + n * stride).take_while(|at| *at < head.len());
            let (mut seen, mut sound) = (1, true);
            for at in packets {
                sound &= head[at] == 0x47;
                seen += 1;
            }
            // A short file has as many as it has.
            if sound && (seen == IN_A_ROW || seen > 1 && from < 8) {
                return Some(Layout { first: from as u64, stride });
            }
        }
    }
    None
}

/// Where the timeline of what is read starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Start {
    /// At a file's first time.
    First,
    /// At a channel's first keyframe, which is at this time.
    Keyframe(Ticks),
    /// So that what is read first is at this time: a segment of a playlist.
    At(Ticks),
}

/// Packets held until it is known where the timeline starts.
#[derive(Default)]
struct Held {
    packets: Vec<Packet>,
    /// About how much memory they take.
    size: usize,
    /// The first time of all, and the streams they are of.
    first: Option<i64>,
    ids: Vec<u32>,
}

impl Held {
    fn push(&mut self, packet: Packet) {
        self.size += packet.data.len() + 256;
        self.first = Some(self.first.map_or(packet.pts, |first| least(first, packet.pts)));
        if !self.ids.contains(&packet.id) {
            self.ids.push(packet.id);
        }
        self.packets.push(packet);
    }
}

/// The earlier of two times by a clock that may wrap between them.
fn least(a: i64, b: i64) -> i64 {
    if (b - a).rem_euclid(WRAP) > WRAP / 2 { b } else { a }
}

/// Packets on their way through the parser onto the timeline and to the tracks.
pub(crate) struct Feed<P = Parser> {
    pub parser: P,
    pub timeline: Timeline,
    start: Start,
    /// The time by the streams' clock that is 0 here. Until it is known, what was read is held.
    pub base: Option<i64>,
    held: Held,
}

impl<P: Packets> Feed<P> {
    pub fn new(parser: P, start: Start) -> Feed<P> {
        Feed { parser, timeline: Timeline::default(), start, base: None, held: Held::default() }
    }

    /// Forgets what isn't passed on yet: what comes next is from another place.
    pub fn reset(&mut self) {
        self.parser.reset();
        self.held = Held::default();
    }

    /// Only what is wanted is put together, once it is known where the timeline starts.
    pub fn want(&mut self, tracks: &Tracks) {
        if self.base.is_some() {
            self.parser.want(|id| tracks.index(id).is_none_or(|index| tracks.wants(index)));
        }
    }

    /// The stream that jumps go by: the video that is played, else the first there is.
    pub fn leads(&self, tracks: &Tracks) -> Option<u32> {
        let video = tracks.video_index().map(|index| tracks.streams[index].id);
        video.or_else(|| self.parser.streams().next().map(|(id, _)| id))
    }

    /// Goes on with what is read around `near`, after a jump.
    pub fn go_on_from(&mut self, near: Ticks) {
        self.timeline = Timeline::new(self.base.unwrap_or(0), near);
    }

    /// Passes on all there was: nothing follows.
    pub fn finish(&mut self, tracks: &mut Tracks) {
        self.parser.finish();
        self.drain(tracks);
        self.settle(tracks);
    }

    /// Passes on what came out of the packets that were read.
    pub fn drain(&mut self, tracks: &mut Tracks) {
        while let Some(event) = self.parser.events().pop_front() {
            match event {
                Event::Packet(packet) if self.base.is_none() => {
                    self.held.push(packet);
                    if self.held_enough() {
                        self.settle(tracks);
                    }
                }
                event => {
                    if matches!(event, Event::Streams(_)) {
                        self.settle(tracks);
                    }
                    pass(event, &mut self.timeline, tracks);
                }
            }
        }
    }

    /// Settles where the timeline starts, and passes on what was held.
    fn settle(&mut self, tracks: &mut Tracks) {
        let (Some(first), None) = (self.held.first, self.base) else { return };
        let held = std::mem::take(&mut self.held).packets;
        let joins = matches!(self.start, Start::Keyframe(_)) && self.parser.has_video();
        let keyframes = held.iter().filter(|p| joins && p.video && p.keyframe);
        let mut base = keyframes.map(|p| p.pts).reduce(least).unwrap_or(first);
        let near = match self.start {
            Start::First => 0,
            Start::Keyframe(time) | Start::At(time) => time,
        };
        base -= near * 9 / 1000;
        if matches!(self.start, Start::At(_)) {
            // A playlist's times are rounded, and sound and pictures don't start together: what
            // comes near where the server puts a file's beginning is there.
            for usual in [SERVERS_START, 0] {
                if (base - usual).abs() < CLOCK {
                    base = usual;
                    break;
                }
            }
        }
        self.base = Some(base);
        self.timeline = Timeline::new(base, near);
        for packet in held {
            pass(Event::Packet(packet), &mut self.timeline, tracks);
        }
    }

    /// Whether enough is held to know where the timeline starts: from a channel its first
    /// keyframe, else the first time of every stream.
    fn held_enough(&self) -> bool {
        let (Some(last), Some(first)) = (self.held.packets.last(), self.held.first) else { return false };
        let longest = (last.pts - first + WRAP / 2).rem_euclid(WRAP) - WRAP / 2;
        let live = matches!(self.start, Start::Keyframe(_));
        if self.held.size > MAX_HELD {
            return true;
        }
        if live && self.parser.has_video() {
            return last.video && last.keyframe || longest > 5 * CLOCK;
        }
        live || longest > CLOCK || self.parser.streams().all(|(id, _)| self.held.ids.contains(&id))
    }
}

/// A time by a clock that wraps, as if it never did since `base`.
pub(crate) fn unwrapped(time: i64, base: i64) -> i64 {
    // Up to ten minutes before the first one, it is before it.
    let since = (time - base).rem_euclid(WRAP);
    base + if since > WRAP - 600 * CLOCK { since - WRAP } else { since }
}

/// When the last of what lies in `places` ends. `next` finds the next time something is shown that
/// is said for a stream: from a place on, or from the last one on.
pub(crate) fn last_time(
    places: Range<u64>,
    streams: &[(u32, bool)],
    base: i64,
    mut next: impl FnMut(u32, Option<u64>) -> Result<Option<i64>>,
) -> Option<Ticks> {
    for tail in [TAIL, 8 * TAIL] {
        let from = places.end.saturating_sub(tail).max(places.start);
        let mut found = None;
        for (id, video) in streams.iter().take(MAX_LAST) {
            let mut from = Some(from);
            let mut last: Option<(i64, i64)> = None;
            while let Ok(Some(time)) = next(*id, from.take()) {
                // The last frame lasts about as long as the one before.
                last = Some(match last {
                    Some((before, step)) if time > before => (time, step.min(time - before)),
                    Some(last) => last,
                    None => (time, CLOCK),
                });
            }
            let end = last.map(|(time, step)| time + step % CLOCK);
            if *video && end.is_some() {
                found = end;
                break;
            }
            found = found.max(end);
        }
        if let Some(end) = found {
            return Some((end - base) * 1000 / 9);
        }
        if from == places.start {
            break;
        }
    }
    None
}

/// Where to read from in `places` for the keyframe before `to`, and from which time on: one that is
/// said some seconds earlier, or 0 at the beginning. `next` finds the next one from a place on,
/// before another: that of its packet, and when it is decoded.
pub(crate) fn place_before(
    places: Range<u64>,
    duration: Option<Ticks>,
    to: Ticks,
    base: i64,
    mut next: impl FnMut(u64, u64) -> Result<Option<(u64, i64)>>,
) -> Result<(u64, Ticks)> {
    // Past the end, it is the end that is gone to.
    let from = duration.map_or(to, |duration| to.min(duration)) - BEFORE;
    let first = places.start;
    if from <= 0 {
        return Ok((first, 0));
    }
    let at = search::last_before(places, search::NEAR, duration, from, |from, end| {
        Ok(next(from, end)?.map(|(at, time)| (at, (time - base) * 1000 / 9)))
    })?;
    Ok((at, if at == first { 0 } else { from }))
}

impl Feed {
    /// Reads on; false at the end, when everything there was has been passed on.
    pub fn read(&mut self, reader: &mut Reader, stride: usize, tracks: &mut Tracks) -> Result<bool> {
        self.want(tracks);
        let data = reader.peek_more(stride)?;
        // As much at once as makes a picture or two.
        let data = &data[..data.len().min(64 << 10)];
        let ended = data.len() < PACKET;
        let read = self.parser.read(data, stride);
        reader.consume(read);
        if reader.take_restarted() {
            self.parser.reset();
            tracks.wait_for_keyframe();
        }
        let ended = ended || read == 0 && !resynchronize(reader, stride)?;
        if ended {
            self.finish(tracks);
        } else {
            self.drain(tracks);
        }
        Ok(!ended)
    }
}

/// Goes past what is no packet, to where they start again.
fn resynchronize(reader: &mut Reader, stride: usize) -> Result<bool> {
    loop {
        let data = reader.peek_more(3 * stride + 1)?;
        if data.len() < PACKET {
            return Ok(false);
        }
        let packet = |at: usize| data.get(at).is_none_or(|b| *b == 0x47);
        let found = memchr::memchr_iter(0x47, &data[1..]).map(|at| at + 1);
        let found = found.take_while(|at| at + PACKET <= data.len());
        match { found }.find(|at| starts(data, *at) && packet(at + stride) && packet(at + 2 * stride)) {
            Some(at) => {
                reader.consume(at);
                return Ok(true);
            }
            None => {
                let read = data.len() - PACKET + 1;
                reader.consume(read);
            }
        }
    }
}

pub(crate) struct Ts {
    reader: Reader,
    layout: Layout,
    feed: Feed,
    duration: Option<Ticks>,
    live: bool,
}

impl Ts {
    pub fn open(mut reader: Reader, layout: Layout, to_81: bool, live: bool) -> Result<(Ts, Tracks)> {
        reader.seek(layout.first);
        let parser = Parser::new(layout.stride == 192, to_81);
        let feed = Feed::new(parser, if live { Start::Keyframe(0) } else { Start::First });
        let mut ts = Ts { reader, layout, feed, duration: None, live };
        let mut tracks = Tracks::new("ts");
        tracks.may_change = true;
        if live {
            tracks.join();
        }
        while ts.feed.base.is_none() && ts.step(&mut tracks)? {
            let far = !live && ts.reader.position() > MAX_START;
            if far && !ts.feed.parser.knows() {
                return Err(Error::Unsupported("no program that is read here".into()));
            }
            if far {
                break;
            }
            if live && ts.reader.position() > MAX_JOINING {
                return Err(Error::Unsupported("a channel without video or sound that is read here".into()));
            }
        }
        if !live {
            let mut ahead = ts.reader.another();
            if let (Some(base), Some(len)) = (ts.feed.base, ahead.len()) {
                let streams: Vec<_> = ts.feed.parser.streams().collect();
                ts.duration = last_time(layout.first..len, &streams, base, |id, from| {
                    from.into_iter().for_each(|from| ahead.seek(from));
                    let found = ts.next_time(&mut ahead, id as u16, len)?;
                    found.iter().for_each(|(at, ..)| ahead.seek(at + layout.stride as u64));
                    Ok(found.map(|(_, time, _)| time))
                });
            }
            tracks.info.duration = ts.duration;
        }
        Ok((ts, tracks))
    }

    /// The next time said for a stream from where `reader` stands on, before `end`: its packet's
    /// place, and when it is shown and decoded, as if the clock never wrapped.
    fn next_time(&self, reader: &mut Reader, pid: u16, end: u64) -> Result<Option<(u64, i64, i64)>> {
        let base = self.feed.base.unwrap_or(0);
        let stride = self.layout.stride as u64;
        // Packets lie evenly from the first one on, unless something is missing.
        let from = reader.position().max(self.layout.first) - self.layout.first;
        reader.seek(self.layout.first + from.next_multiple_of(stride));
        loop {
            let at = reader.position();
            if at + PACKET as u64 > end {
                return Ok(None);
            }
            let data = reader.peek_more(PACKET)?;
            if data.len() < PACKET {
                return Ok(None);
            }
            let mut from = 0;
            while let Some(packet) = data.get(from..from + PACKET) {
                if packet[0] != 0x47 {
                    // On from the next that is one.
                    from += 1 + memchr::memchr(0x47, &data[from + 1..]).unwrap_or(data.len() - from - 1);
                    continue;
                }
                if u16::from_be_bytes([packet[1], packet[2]]) & 0x5FFF == 0x4000 | pid
                    && let Some((pts, dts)) = parser::first_time(packet)
                    && at + (from as u64) < end
                {
                    return Ok(Some((at + from as u64, unwrapped(pts, base), unwrapped(dts, base))));
                }
                from += self.layout.stride;
            }
            // Perhaps a few bytes past what is held, to where the next one starts.
            reader.skip(from as u64);
        }
    }
}

impl Container for Ts {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        self.feed.read(&mut self.reader, self.layout.stride, tracks)
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        if self.live {
            return Err(Error::Unsupported("a channel is only read as it comes".into()));
        }
        self.feed.reset();
        let base = self.feed.base.unwrap_or(0);
        let mut ahead = self.reader.another();
        let (mut at, mut from) = (self.layout.first, 0);
        if let (Some(id), Some(len)) = (self.feed.leads(tracks), ahead.len()) {
            (at, from) = place_before(at..len, self.duration, to, base, |from, end| {
                ahead.seek(from);
                Ok(self.next_time(&mut ahead, id as u16, end)?.map(|(at, _, time)| (at, time)))
            })?;
        }
        self.reader.seek(at);
        self.feed.go_on_from(from);
        Ok(false)
    }

    fn seekable(&self) -> bool {
        !self.live
    }
}

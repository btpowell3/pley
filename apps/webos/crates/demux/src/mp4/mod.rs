//! MP4 and QuickTime's MOV, with their samples indexed at once or fragment by fragment.

mod entry;
mod table;

pub(crate) use entry::header as box_header;
use entry::{Label, boxes, find};
use table::{Cursor, Place, Table, scaled};

use crate::bits::{Bytes, be32};
use crate::reading::{Container, Tracks};
use crate::source::{MAX_SAMPLE, Reader, Readers};
use crate::track::Said;
use crate::{AudioCodec, Error, FAR, Result, SECOND, Ticks, Track, search};

/// The index of a day of video with many tracks.
const MAX_MOVIE: u64 = 256 << 20;
/// A fragment's index: a fragment is seconds long.
const MAX_FRAGMENT: u64 = 16 << 20;
/// Where a file in fragments holds its last, which tells the length of a file that doesn't say it:
/// how much of its end is read first, and at most.
const TAIL: u64 = 512 << 10;
const MAX_TAIL: u64 = 8 << 20;
/// How many boxes are looked at between `moov` and the first fragment.
const MAX_BETWEEN: usize = 32;
/// More samples in one fragment than any holds, and those that are kept: of sound that is plain
/// numbers many are read as one.
const MAX_SAMPLES: usize = 1 << 22;
const MAX_PIECES: usize = 1 << 20;
/// How many fragments' starts are kept where no index has them: of a day in seconds, of many tracks.
const MAX_STARTS: usize = 1 << 20;
/// An encoder's padding is a few frames at most.
const PADDING: Ticks = SECOND / 4;
/// How far before a time a keyframe is looked for first when the index says of none where it is.
const UNSAID: Ticks = 2 * SECOND;
/// How far apart in time tracks may come out when the file has them so: past that, the one that
/// lags is read from where it is.
const APART: Ticks = SECOND;

/// A track of the file that is read here.
struct Lane {
    id: u32,
    index: usize,
    scale: u32,
    video: bool,
    /// What an edit list adds to the track's times: a start later, less what is cut before it.
    shift: Ticks,
    table: Table,
    cursor: Cursor,
    /// Its descriptions (`stsd`'s entries), and which one its stream was made of.
    entries: Vec<([u8; 4], Vec<u8>)>,
    entry: u32,
    label: Label,
    /// Whether it was passed over: its cursor stands where it was last read.
    left: bool,
    /// The bytes of a frame of all channels, for sound that is plain numbers: its samples are as
    /// short as that, and are read many at once.
    frame: Option<u32>,
    /// What its fragments leave unsaid.
    defaults: Defaults,
}

#[derive(Clone, Copy, Default)]
struct Defaults {
    entry: u32,
    length: u32,
    size: u32,
    flags: u32,
}

impl Lane {
    fn ticks(&self, time: i64) -> Ticks {
        scaled(time, self.scale) + self.shift
    }

    /// A time by the track's own clock.
    fn time(&self, time: Ticks) -> i64 {
        let time = i128::from(time - self.shift) * i128::from(self.scale) / i128::from(SECOND);
        time.clamp(0, i128::from(i64::MAX / 4)) as i64
    }

    /// Goes to the keyframe at or before a time.
    fn go_to(&mut self, time: Ticks) {
        let sample = self.table.keyframe_at(self.time(time));
        self.cursor = Cursor::at(&self.table, sample);
        self.left = false;
    }

    /// How many samples to read at once, and their bytes.
    fn together(&self, place: &Place) -> (u32, usize) {
        match self.frame {
            Some(frame) => {
                let most = (self.scale / 25).clamp(256, 8192);
                let count = self.cursor.left_in_chunk(&self.table).min(most).max(1);
                (count, count as usize * frame as usize)
            }
            None => (1, place.size as usize),
        }
    }
}

/// Where fragments start, and when the first keyframe each has of a track is shown, by its clock.
type Starts = Vec<(u64, usize, i64)>;

/// What `moov` says.
pub(crate) struct Movie {
    lanes: Vec<Lane>,
    to_81: bool,
    fragmented: bool,
    /// Whether the first samples are listed in `moov`, before those in fragments.
    mixed: bool,
    duration: Option<Ticks>,
    /// Whether there are fragments that don't say when they start, and what an index says of those.
    unsaid: bool,
    starts: Starts,
    /// What the fragments of tracks that aren't read leave unsaid, by their ids: where the samples
    /// of others lie may count from the end of theirs.
    others: Vec<(u32, Defaults)>,
}

/// A sample of a fragment.
struct Piece {
    lane: usize,
    offset: u64,
    size: u32,
    dts: i64,
    shown: i32,
    length: u32,
    key: bool,
}

impl Movie {
    pub fn read(moov: &[u8], tracks: &mut Tracks, to_81: bool) -> Result<Movie> {
        let mut movie = Movie {
            lanes: Vec::new(),
            to_81,
            fragmented: false,
            mixed: false,
            duration: None,
            unsaid: false,
            starts: Vec::new(),
            others: Vec::new(),
        };
        let header = find(moov, b"mvhd").ok_or_else(|| Error::Format("a movie without a header".into()))?;
        let (scale, duration) = clock(header).ok_or_else(|| Error::Format("a damaged header".into()))?;
        movie.duration = duration.map(|d| scaled(d, scale));
        let mut sounds = 0;
        for (_, trak) in boxes(moov).filter(|(name, _)| *name == b"trak").take(1000) {
            let sound = handler(trak) == Some(*b"soun");
            let lane = movie.track(trak, scale, sounds, tracks);
            sounds += usize::from(sound);
            if let Some(lane) = lane {
                movie.lanes.push(lane);
            }
        }
        if let Some(extends) = find(moov, b"mvex") {
            movie.fragmented = true;
            movie.mixed = movie.lanes.iter().any(|lane| lane.table.sizes.count > 0);
            if movie.mixed {
                // What is said of the end is of those in `moov` alone.
                movie.duration = None;
                tracks.streams.iter_mut().for_each(|stream| stream.end = None);
            }
            for (name, body) in boxes(extends) {
                let word = |n: usize| be32(body, 4 * n).unwrap_or(0);
                if name == b"trex" {
                    let defaults = Defaults { entry: word(2), length: word(3), size: word(4), flags: word(5) };
                    match movie.lanes.iter_mut().find(|l| l.id == word(1)) {
                        Some(lane) => lane.defaults = defaults,
                        None if movie.others.len() < 1000 => movie.others.push((word(1), defaults)),
                        None => {}
                    }
                }
                if name == b"mehd" {
                    let mut b = Bytes::new(body);
                    let wide = b.u32().is_some_and(|flags| flags >> 24 == 1);
                    let duration = if wide { b.u64() } else { b.u32().map(u64::from) };
                    let duration = duration.filter(|d| *d > 0 && *d < i64::MAX as u64);
                    movie.duration = duration.map(|d| scaled(d as i64, scale)).or(movie.duration);
                }
            }
        }
        let song = find(moov, b"udta").filter(|_| !movie.mixed).and_then(gapless);
        if let ([lane], Some(gapless)) = (&mut movie.lanes[..], song) {
            let stream = &mut tracks.streams[lane.index];
            let rate = match &stream.track {
                Track::Audio(track) if track.sample_rate == lane.scale => lane.scale,
                _ => 0,
            };
            if rate > 0 {
                if lane.shift == 0 {
                    lane.shift = -scaled(gapless.0, rate);
                }
                let end = lane.shift + scaled(gapless.0.saturating_add(gapless.1), rate);
                let last = scaled(lane.table.end(), rate) + lane.shift;
                stream.end = Some(end).filter(|end| (0..PADDING).contains(&(last - end))).or(stream.end);
            }
        }
        if movie.lanes.is_empty() {
            return Err(Error::Unsupported("none of its tracks is read here".into()));
        }
        Ok(movie)
    }

    /// Reads what comes before a playlist's segments (its `EXT-X-MAP`).
    pub fn initial(data: &[u8], tracks: &mut Tracks, to_81: bool) -> Result<Movie> {
        let moov = find(data, b"moov").ok_or_else(|| Error::Format("segments without a beginning".into()))?;
        Movie::read(moov, tracks, to_81)
    }

    /// Moves everything to come by a time.
    pub fn shift(&mut self, by: Ticks) {
        for lane in &mut self.lanes {
            lane.shift += by;
        }
    }

    fn track(&self, trak: &[u8], movie_scale: u32, ordinal: usize, tracks: &mut Tracks) -> Option<Lane> {
        let video = match &handler(trak)? {
            b"vide" => true,
            b"soun" => false,
            _ => return None,
        };
        // The enhancement layer of Dolby Vision's profile 7 depends on the track it enhances.
        if find(trak, b"tref").is_some_and(|tref| find(tref, b"vdep").is_some()) {
            return None;
        }
        let tkhd = find(trak, b"tkhd")?;
        let mut b = Bytes::new(tkhd);
        let flags = b.u32()?;
        b.skip(if flags >> 24 == 1 { 16 } else { 8 })?;
        let id = b.u32()?;
        if id == 0 || self.lanes.iter().any(|l| l.id == id) {
            return None;
        }
        b.skip(if flags >> 24 == 1 { 12 } else { 8 } + 16)?;
        let rotation = match (b.i32()?.signum(), b.i32()?.signum()) {
            (0, 1) => 90,
            (-1, 0) => 180,
            (0, -1) => 270,
            _ => 0,
        };
        let mdia = find(trak, b"mdia")?;
        let mdhd = find(mdia, b"mdhd")?;
        let (scale, _) = clock(mdhd)?;
        let long = find(mdia, b"elng").and_then(|b| b.get(4..)).map(text);
        let label = Label {
            id,
            ordinal,
            language: long.or_else(|| language(mdhd)).filter(|l| l != "und" && !l.is_empty()),
            title: find(trak, b"udta").and_then(title),
            default: flags & 1 == 1,
            rotation,
            clock: scale,
        };
        let stbl = find(find(mdia, b"minf")?, b"stbl")?;
        let mut entries = Vec::new();
        for (name, body) in boxes(find(stbl, b"stsd")?.get(8..)?).take(64) {
            entries.push((*name, body.to_vec()));
        }
        let at = entries.iter().position(|(name, body)| {
            let stream = entry::stream(name, body, &label, video, self.to_81);
            stream.map(|stream| tracks.streams.push(stream)).is_some()
        })?;
        let mut table = Table::default();
        for (name, body) in boxes(stbl) {
            table.read(name, body);
        }
        let list = find(trak, b"edts").and_then(|edts| find(edts, b"elst"));
        let (shift, ends) = list.and_then(|list| edits(list, movie_scale, scale)).unwrap_or_default();
        if !video {
            let last = scaled(table.end(), scale) + shift;
            let ends = table.short_end().map(|end| scaled(end, scale) + shift).or(ends);
            // One far from the last sample is no padding but a cut, or wrong.
            tracks.streams.last_mut()?.end = ends.filter(|end| (0..PADDING).contains(&(last - end)));
        }
        if video && let Some(fps) = frame_rate(&table, scale) {
            tracks.streams.last_mut()?.also_said(&Said { fps: Some(fps), ..Said::default() });
        }
        let frame = match &tracks.streams.last()?.track {
            Track::Audio(track) if matches!(track.codec, AudioCodec::Pcm | AudioCodec::PcmFloat) => {
                Some(track.channels * track.bits / 8)
            }
            _ => None,
        };
        let frame = frame.filter(|frame| table.all_of(*frame));
        let index = tracks.streams.len() - 1;
        let cursor = Cursor::at(&table, 0);
        let defaults = Defaults::default();
        let entry = at as u32 + 1;
        Some(Lane {
            id,
            index,
            scale,
            video,
            shift,
            table,
            cursor,
            entries,
            entry,
            label,
            left: false,
            frame,
            defaults,
        })
    }

    /// When the last of the samples listed in `moov` ends: the video's, else of any track.
    fn listed(&self) -> Ticks {
        let ends = |video: bool| self.lanes.iter().filter(move |l| l.video == video).map(|l| l.ticks(l.table.end()));
        ends(true).max().or(ends(false).max()).unwrap_or(0)
    }

    /// Changes what a track is to another of its descriptions, from its next sample on.
    fn describe(&mut self, lane: usize, wanted: u32, tracks: &mut Tracks) {
        let lane = &mut self.lanes[lane];
        // Fragments that name none go on with the one before.
        if wanted == lane.entry || wanted == 0 {
            return;
        }
        let made = lane.entries.get(wanted as usize - 1);
        let made = made.and_then(|(name, body)| entry::stream(name, body, &lane.label, lane.video, self.to_81));
        if let Some(stream) = made {
            tracks.streams[lane.index] = stream;
            lane.entry = wanted;
            if tracks.is_primed() {
                tracks.announce();
            }
        }
    }

    /// Lists the samples of a fragment (`moof`, whose box starts at `at`) in the order of the file.
    fn fragment(&mut self, moof: &[u8], at: u64, pieces: &mut Vec<Piece>, tracks: &mut Tracks) -> Result<()> {
        let damaged = || Error::Format("a damaged fragment".into());
        pieces.clear();
        // Where a track fragment without a place of its own goes on.
        let mut end = at;
        let mut samples = 0;
        for (_, traf) in boxes(moof).filter(|(name, _)| *name == b"traf") {
            let tfhd = find(traf, b"tfhd").ok_or_else(damaged)?;
            let mut b = Bytes::new(tfhd);
            let flags = b.u32().ok_or_else(damaged)?;
            let id = b.u32().ok_or_else(damaged)?;
            let lane = self.lanes.iter().position(|l| l.id == id);
            let mut defaults = match lane {
                Some(n) => self.lanes[n].defaults,
                None => self.others.iter().find(|(other, _)| *other == id).map(|(_, d)| *d).unwrap_or_default(),
            };
            let base = if flags & 1 != 0 {
                b.u64().ok_or_else(damaged)?
            } else if flags & 0x2_0000 != 0 {
                at
            } else {
                end
            };
            for (flag, value) in [
                (2, &mut defaults.entry),
                (8, &mut defaults.length),
                (0x10, &mut defaults.size),
                (0x20, &mut defaults.flags),
            ] {
                if flags & flag != 0 {
                    *value = b.u32().ok_or_else(damaged)?;
                }
            }
            let mut dts = 0;
            if let Some(n) = lane {
                self.describe(n, defaults.entry, tracks);
                dts = match find(traf, b"tfdt") {
                    Some(tfdt) => start_time(tfdt).ok_or_else(damaged)?,
                    // Going on from the fragment before.
                    None => {
                        self.unsaid = true;
                        self.lanes[n].cursor.dts()
                    }
                };
            }
            end = base;
            for (_, trun) in boxes(traf).filter(|(name, _)| *name == b"trun") {
                let mut b = Bytes::new(trun);
                let flags = b.u32().ok_or_else(damaged)?;
                let count = b.u32().ok_or_else(damaged)? as usize;
                if flags & 1 != 0 {
                    let offset = b.i32().ok_or_else(damaged)?;
                    end = base.checked_add_signed(i64::from(offset)).ok_or_else(damaged)?;
                }
                let first = if flags & 4 != 0 { Some(b.u32().ok_or_else(damaged)?) } else { None };
                // They may take no bytes of the fragment: a number is all there is of them.
                samples = count.saturating_add(samples);
                if samples > MAX_SAMPLES {
                    return Err(damaged());
                }
                for sample in 0..count {
                    let mut said = |flag, unsaid| if flags & flag != 0 { b.u32() } else { Some(unsaid) };
                    let length = said(0x100, defaults.length).ok_or_else(damaged)?;
                    let size = said(0x200, defaults.size).ok_or_else(damaged)?;
                    let own = said(0x400, defaults.flags).ok_or_else(damaged)?;
                    let shown = said(0x800, 0).ok_or_else(damaged)? as i32;
                    let Some(n) = lane else {
                        end = end.saturating_add(u64::from(size));
                        continue;
                    };
                    let own = first.filter(|_| sample == 0).unwrap_or(own);
                    // Neither said not to be a keyframe, nor to depend on others.
                    let key = !self.lanes[n].video || own & 0x0101_0000 == 0;
                    let room = pieces.len() < MAX_PIECES;
                    match pieces.last_mut() {
                        _ if size == 0 => {}
                        // Sound that is plain numbers, a frame at a time.
                        Some(last)
                            if self.lanes[n].frame == Some(size)
                                && last.lane == n
                                && last.offset + u64::from(last.size) == end
                                && last.size < 8192 =>
                        {
                            last.size += size;
                            last.length = last.length.saturating_add(length);
                        }
                        _ if room => pieces.push(Piece { lane: n, offset: end, size, dts, shown, length, key }),
                        _ => return Err(damaged()),
                    }
                    end = end.saturating_add(u64::from(size));
                    dts = dts.saturating_add(i64::from(length));
                }
            }
            if let Some(n) = lane {
                self.lanes[n].cursor.start_at(dts);
            }
        }
        pieces.sort_by_key(|p| p.offset);
        Ok(())
    }

    /// When the first keyframe of each track is shown among these samples of a fragment.
    fn firsts(&self, pieces: &[Piece]) -> Vec<Option<i64>> {
        let mut firsts = vec![None; self.lanes.len()];
        for piece in pieces.iter().filter(|p| p.key) {
            firsts[piece.lane].get_or_insert(piece.dts.saturating_add(i64::from(piece.shown)));
        }
        firsts
    }

    /// When the index says the first keyframe of a track is shown in the fragment at `at`.
    fn start(&self, at: u64, lane: usize) -> Option<i64> {
        let next = self.starts.partition_point(|(a, n, _)| (*a, *n) < (at, lane));
        self.starts.get(next).filter(|(a, n, _)| (*a, *n) == (at, lane)).map(|(.., time)| *time)
    }

    /// Moves the samples of the fragment at `at`, which was read after a jump and doesn't say when it
    /// starts, to when the index says it does.
    fn put_in_place(&mut self, at: u64, pieces: &mut [Piece]) {
        let firsts = self.firsts(pieces).into_iter().enumerate();
        let off = firsts.map(|(n, first)| first.zip(self.start(at, n)).map_or(0, |(is, said)| said.saturating_sub(is)));
        let off: Vec<i64> = off.collect();
        for (lane, off) in self.lanes.iter_mut().zip(&off) {
            lane.cursor.start_at(lane.cursor.dts().saturating_add(*off));
        }
        for piece in pieces {
            piece.dts = piece.dts.saturating_add(off[piece.lane]);
        }
    }

    /// How long a fragment's video lasts, else its first track.
    fn fragment_length(&self, moof: &[u8]) -> Ticks {
        let (mut found, mut video) = (0, 0i64);
        for (_, traf) in boxes(moof).filter(|(name, _)| *name == b"traf") {
            let Some(tfhd) = find(traf, b"tfhd") else { continue };
            let Some(lane) = self.lanes.iter().find(|l| Some(l.id) == be32(tfhd, 4)) else { continue };
            let flags = be32(tfhd, 0).unwrap_or(0);
            let at = 8 + if flags & 1 != 0 { 8 } else { 0 } + if flags & 2 != 0 { 4 } else { 0 };
            let usual = be32(tfhd, at).filter(|_| flags & 8 != 0).unwrap_or(lane.defaults.length);
            let mut length = 0i64;
            for (_, trun) in boxes(traf).filter(|(name, _)| *name == b"trun") {
                let (flags, count) = (be32(trun, 0).unwrap_or(0), be32(trun, 4).unwrap_or(0));
                let each = 4 * (flags >> 8 & 15).count_ones() as usize;
                let more = if flags & 0x100 == 0 {
                    // As many as are read of a fragment.
                    i64::from(count.min(MAX_SAMPLES as u32)) * i64::from(usual)
                } else {
                    let entries = trun.get(8 + 4 * (flags & 5).count_ones() as usize..).unwrap_or_default();
                    let lengths = entries.chunks_exact(each).take(count as usize);
                    lengths.map(|e| i64::from(be32(e, 0).unwrap_or(0))).sum()
                };
                length = length.saturating_add(more);
            }
            if lane.video {
                video = video.saturating_add(length);
                // Shown as much later than decoded as its edit list makes up for.
                found = scaled(video, lane.scale) - lane.shift.min(0);
            } else if found == 0 {
                found = scaled(length, lane.scale);
            }
        }
        found
    }

    /// When the first keyframe of a fragment is decoded: its video's, else its first track's. The
    /// end of time where neither it nor an index says.
    fn fragment_time(&self, moof: &[u8], at: u64) -> Option<Ticks> {
        let mut found = None;
        for (_, traf) in boxes(moof).filter(|(name, _)| *name == b"traf") {
            let id = be32(find(traf, b"tfhd")?, 4)?;
            let Some(n) = self.lanes.iter().position(|l| l.id == id) else { continue };
            let lane = &self.lanes[n];
            let time = match find(traf, b"tfdt") {
                Some(tfdt) => lane.ticks(start_time(tfdt)?),
                None => self.start(at, n).map_or(Ticks::MAX, |time| lane.ticks(time)),
            };
            if lane.video {
                return Some(time);
            }
            found = found.or(Some(time));
        }
        found
    }
}

/// `mvhd`'s and `mdhd`'s clock: its rate, and how long it runs when it says.
fn clock(body: &[u8]) -> Option<(u32, Option<i64>)> {
    let mut b = Bytes::new(body);
    let wide = b.u32()? >> 24 == 1;
    b.skip(if wide { 16 } else { 8 })?;
    let scale = b.u32().filter(|s| *s > 0)?;
    let duration = if wide { b.u64()? } else { u64::from(b.u32().filter(|d| *d != u32::MAX).unwrap_or(0)) };
    Some((scale, i64::try_from(duration).ok().filter(|d| *d > 0)))
}

fn handler(trak: &[u8]) -> Option<[u8; 4]> {
    let hdlr = find(find(trak, b"mdia")?, b"hdlr")?;
    hdlr.get(8..12)?.first_chunk::<4>().copied()
}

fn start_time(tfdt: &[u8]) -> Option<i64> {
    let mut b = Bytes::new(tfdt);
    let time = if b.u32()? >> 24 == 1 { b.u64()? } else { u64::from(b.u32()?) };
    Some(time.min(i64::MAX as u64 / 4) as i64)
}

/// The language `mdhd` packs in three times five bits.
fn language(mdhd: &[u8]) -> Option<String> {
    let packed = Bytes::new(mdhd.get(if mdhd.first()? == &1 { 32 } else { 20 }..)?).u16()?;
    let letters = [packed >> 10 & 31, packed >> 5 & 31, packed & 31].map(|n| n as u8 + 0x60);
    letters.iter().all(u8::is_ascii_lowercase).then(|| String::from_utf8_lossy(&letters).into_owned())
}

fn text(body: &[u8]) -> String {
    let end = body.iter().position(|b| *b == 0).unwrap_or(body.len());
    String::from_utf8_lossy(&body[..end]).trim().to_owned()
}

fn title(udta: &[u8]) -> Option<String> {
    let name = find(udta, b"name").map(text);
    name.or_else(|| find(udta, b"titl").and_then(|b| b.get(6..)).map(text)).filter(|t| !t.is_empty())
}

/// What iTunes notes of a song it encoded: the samples of priming before it, and those of the song.
fn gapless(udta: &[u8]) -> Option<(i64, i64)> {
    let meta = find(udta, b"meta")?;
    let items = find(meta.get(4..)?, b"ilst")?;
    let named = |body: &[u8]| find(body, b"name").and_then(|b| b.get(4..)) == Some(b"iTunSMPB");
    let (_, item) = boxes(items).find(|(name, body)| *name == b"----" && named(body))?;
    let numbers = std::str::from_utf8(find(item, b"data")?.get(8..)?).ok()?;
    let mut numbers = numbers.split_ascii_whitespace().skip(1).map(|n| i64::from_str_radix(n, 16).ok());
    let (priming, _, song) = (numbers.next()??, numbers.next()??, numbers.next()??);
    ((0..100_000).contains(&priming) && (1..1 << 48).contains(&song)).then_some((priming, song))
}

/// What an edit list does to a track's times: empty edits start it later, and the first other
/// says where in the track the movie starts, and where it ends if it is the last. Cuts are played
/// through.
fn edits(list: &[u8], movie_scale: u32, scale: u32) -> Option<(Ticks, Option<Ticks>)> {
    let mut b = Bytes::new(list);
    let wide = b.u32()? >> 24 == 1;
    let mut later = 0;
    for left in (0..b.u32()?.min(1000)).rev() {
        let (length, from) = if wide {
            (b.u64()?.min(i64::MAX as u64 / 4) as i64, b.u64()? as i64)
        } else {
            (i64::from(b.u32()?), i64::from(b.i32()?))
        };
        b.skip(4)?;
        if from >= 0 {
            // By a clock coarser than the track's, up to a unit later than said.
            let end = later + scaled(length + i64::from(movie_scale < scale), movie_scale);
            return Some((later - scaled(from, scale), (left == 0 && length > 0).then_some(end)));
        }
        later += scaled(length, movie_scale);
    }
    Some((later, None))
}

/// The frame rate of a track whose frames all last as long.
fn frame_rate(table: &Table, scale: u32) -> Option<(u32, u32)> {
    let longest = table.times.iter().max_by_key(|(count, _)| *count)?;
    let count: u64 = table.times.iter().map(|(count, _)| u64::from(*count)).sum();
    // The last may last longer, and a few be off.
    let even = longest.1 > 0 && u64::from(longest.0) * 10 >= count * 9;
    even.then(|| crate::picture::frame_rate(f64::from(longest.1) / f64::from(scale))).flatten()
}

/// Where an index says fragments start, and the last one ends.
struct Index {
    fragments: Vec<(Ticks, u64)>,
    end: u64,
}

pub(crate) struct Mp4 {
    movie: Movie,
    readers: Readers,
    fragments: Fragments,
    /// Whether the samples listed in `moov` are read, and not fragments.
    in_table: bool,
    /// Where the fragments start, and their index once it was looked for.
    first: u64,
    index: Option<Index>,
    /// When the sample that was read last is decoded.
    now: Ticks,
}

impl Mp4 {
    pub fn open(mut reader: Reader, to_81: bool) -> Result<(Mp4, Tracks)> {
        let mut segments = None;
        let mut data = None;
        let (moov, after) = loop {
            let at = reader.position();
            let Some((_, name, head, size)) = box_header(reader.peek(16)?) else {
                return Err(Error::Format("it has no index".into()));
            };
            let (name, size) = (*name, size.map(|s| s.saturating_sub(head as u64)));
            match &name {
                b"moov" => {
                    let left = reader.len().map_or(MAX_MOVIE, |len| len.saturating_sub(at + head as u64));
                    // Once the samples were passed, the request that stands at them stays open: the
                    // index at the end is read with another.
                    reader.consume(head);
                    let moov = reader.read(size.unwrap_or(left), MAX_MOVIE)?;
                    break (moov, reader.position());
                }
                b"mdat" | b"moof" if data.is_none() => {
                    let elsewhere = reader.another();
                    data = Some(std::mem::replace(&mut reader, elsewhere));
                    reader.seek(at);
                }
                b"sidx" if data.is_none() => {
                    reader.consume(head);
                    let body = reader.read(size.unwrap_or(0), MAX_FRAGMENT)?;
                    segments = Some((body, reader.position()));
                    continue;
                }
                _ => {}
            }
            let Some(size) = size else { return Err(Error::Format("it has no index".into())) };
            reader.consume(head.min(8));
            reader.seek(at.saturating_add(head as u64).saturating_add(size));
            if reader.len().is_some_and(|len| reader.position() >= len) {
                return Err(Error::Format("it has no index".into()));
            }
        };
        let mut tracks = Tracks::new("mp4");
        let movie = Movie::read(&moov, &mut tracks, to_81)?;
        drop(moov);
        tracks.info.duration = movie.duration;
        let first = data.as_ref().map_or(after, Reader::position);
        let readers = Readers::new(data.unwrap_or(reader));
        let in_table = !movie.fragmented || movie.mixed;
        let mut mp4 = Mp4 { movie, readers, fragments: Fragments::default(), in_table, first, index: None, now: 0 };
        if mp4.movie.fragmented {
            match segments {
                Some((body, end)) => mp4.keep_segments(&body, end),
                None => mp4.find_segments()?,
            }
            if mp4.movie.duration.is_none() {
                // Where the server can't be read from here, the length stays unknown.
                let _ = mp4.find_index();
                let listed = mp4.movie.mixed.then(|| mp4.movie.listed());
                mp4.movie.duration = mp4.last_time().max(listed);
            }
            tracks.info.duration = mp4.movie.duration;
        }
        Ok((mp4, tracks))
    }

    /// Reads the boxes between `moov` and the first fragment: one may be an index.
    fn find_segments(&mut self) -> Result<()> {
        for _ in 0..MAX_BETWEEN {
            let reader = &mut self.readers.first;
            let at = reader.position();
            let Some((_, name, head, Some(size))) = box_header(reader.peek(16)?) else { break };
            let (name, after) = (*name, at.saturating_add(size));
            if [b"moof", b"mdat"].contains(&&name) || size < head as u64 {
                break;
            }
            if &name == b"sidx" && size <= MAX_FRAGMENT {
                reader.consume(head);
                let body = reader.read(size - head as u64, MAX_FRAGMENT)?;
                self.keep_segments(&body, after);
            }
            self.readers.first.seek(after);
            self.first = after;
        }
        Ok(())
    }

    /// Keeps the index a `sidx` box (which ends at `end`) gives, when it is one of all the file: the
    /// video's, or that of another track until there is one.
    fn keep_segments(&mut self, body: &[u8], end: u64) {
        let Some(Segments { id, mut fragments, until, end }) = segment_index(body, end) else { return };
        let lane = self.movie.lanes.iter().find(|lane| lane.id == id);
        if self.index.is_some() && !lane.is_some_and(|lane| lane.video) {
            return;
        }
        // It counts as the samples do, before the track's edit list.
        let shift = lane.map_or(0, |lane| lane.shift);
        let until = until.saturating_add(shift);
        let whole = match self.readers.first.len() {
            Some(len) => (len - len / 10..=len).contains(&end),
            None => self.movie.duration.is_some_and(|d| until > d - d / 10),
        };
        if whole {
            fragments.iter_mut().for_each(|(time, _)| *time = time.saturating_add(shift));
            self.movie.duration = self.movie.duration.or(Some(until).filter(|end| (1..FAR).contains(end)));
            self.index = Some(Index { fragments, end });
        }
    }

    /// The index of a file in fragments, from its end where writers put one (`mfra`).
    fn find_index(&mut self) -> Result<()> {
        if self.index.is_some() {
            return Ok(());
        }
        let (mut fragments, mut end) = (Vec::new(), u64::MAX);
        let mut reader = self.readers.first.another();
        if let Some(len) = reader.len().filter(|len| *len > 16) {
            reader.seek(len - 16);
            let tail = reader.read(16, 16)?;
            if tail.get(4..8) == Some(b"mfro")
                && let Some(size) = be32(&tail, 12).map(u64::from).filter(|s| (24..len.min(64 << 20)).contains(s))
            {
                reader.seek(len - size);
                let body = reader.read(size, 64 << 20)?;
                (fragments, self.movie.starts) =
                    find(&body, b"mfra").map(|mfra| self.random_access(mfra)).unwrap_or_default();
                end = len - size;
            }
        }
        self.index = Some(Index { fragments, end });
        Ok(())
    }

    /// Makes an index of fragments that don't say when they start, where no index does: each starts
    /// where those before it end.
    fn add_up(&mut self, tracks: &mut Tracks) -> Result<()> {
        self.start_clocks(None);
        let lead = self.movie.lanes.iter().position(|lane| lane.video).unwrap_or(0);
        let mut reader = self.readers.first.another();
        reader.seek(self.first);
        let (mut read, mut fragments, mut starts) = (Fragments::default(), Vec::new(), Vec::new());
        loop {
            let at = reader.position();
            match read.read_box(at, &mut self.movie, &mut reader, tracks) {
                Ok(true) => {}
                Ok(false) | Err(Error::Format(_)) => break,
                Err(e) => return Err(e),
            }
            let Some(after) = read.after.take() else { continue };
            for (n, first) in self.movie.firsts(&read.pieces).into_iter().enumerate() {
                let Some(first) = first else { continue };
                starts.push((at, n, first));
                if n == lead {
                    fragments.push((self.movie.lanes[n].ticks(first), at));
                }
            }
            if starts.len() >= MAX_STARTS {
                break;
            }
            reader.seek(after);
        }
        fragments.sort_unstable();
        self.movie.starts = starts;
        self.index = Some(Index { fragments, end: u64::MAX });
        Ok(())
    }

    /// Where the times of fragments that don't say theirs go on from: a time that was jumped to, else
    /// the end of what `moov` lists.
    fn start_clocks(&mut self, at: Option<Ticks>) {
        for lane in &mut self.movie.lanes {
            let time = at.map_or(lane.table.end(), |at| lane.time(at));
            lane.cursor.start_at(time);
        }
    }

    /// What `mfra` says: when the video's fragments start and where, else another track's, and the
    /// same of every track.
    fn random_access(&self, mfra: &[u8]) -> (Vec<(Ticks, u64)>, Starts) {
        let mut found: Vec<(Ticks, u64)> = Vec::new();
        let mut starts = Starts::new();
        for (_, tfra) in boxes(mfra).filter(|(name, _)| *name == b"tfra") {
            let mut b = Bytes::new(tfra);
            let (Some(flags), Some(id), Some(lengths), Some(count)) = (b.u32(), b.u32(), b.u32(), b.u32()) else {
                continue;
            };
            let Some(n) = self.movie.lanes.iter().position(|l| l.id == id) else { continue };
            let lane = &self.movie.lanes[n];
            let leads = found.is_empty() || lane.video;
            if leads {
                found.clear();
            }
            let wide = flags >> 24 == 1;
            let skip = (lengths >> 4 & 3) + (lengths >> 2 & 3) + (lengths & 3) + 3;
            for _ in 0..count {
                let entry =
                    if wide { b.u64().zip(b.u64()) } else { b.u32().map(u64::from).zip(b.u32().map(u64::from)) };
                let Some((time, at)) = entry else { break };
                if b.skip(skip as usize).is_none() {
                    break;
                }
                // Its times are those samples are shown at.
                let time = time.min(i64::MAX as u64 / 4) as i64;
                starts.push((at, n, time));
                if leads {
                    found.push((lane.ticks(time), at));
                }
            }
        }
        found.sort_unstable();
        found.dedup_by_key(|(_, at)| *at);
        starts.sort_unstable();
        (found, starts)
    }

    /// When the last fragment ends: of the last one the index names, else of those in the end of the
    /// file.
    fn last_time(&self) -> Option<Ticks> {
        let mut reader = self.readers.first.another();
        let len = reader.len()?;
        let mut last = None;
        let ends = |time: Ticks, moof: &[u8]| Some(time.saturating_add(self.movie.fragment_length(moof)));
        if let Some((Index { end, .. }, (_, at))) = self.index.as_ref().and_then(|i| Some((i, i.fragments.last()?))) {
            // Those after it, which the index may leave out when none of them has a keyframe.
            reader.seek(*at);
            while reader.position() < at.saturating_add(MAX_TAIL).min(*end) {
                let at = reader.position();
                let Some((_, name, head, Some(size))) = box_header(reader.peek(16).ok()?) else { break };
                let (fragment, after) = (name == b"moof", at.saturating_add(size));
                if size < head as u64 {
                    break;
                }
                if fragment && size <= MAX_FRAGMENT {
                    reader.consume(head);
                    let moof = reader.read(size - head as u64, MAX_FRAGMENT).ok()?;
                    let time = self.movie.fragment_time(&moof, at).filter(|time| *time < FAR);
                    last = last.max(time.and_then(|time| ends(time, &moof)));
                }
                reader.seek(after);
            }
        }
        let mut tail = TAIL;
        while last.is_none() && tail <= MAX_TAIL {
            let from = len.saturating_sub(tail).max(self.first);
            reader.seek(from);
            while let Ok(Some((_, time, moof))) = self.next_fragment(&mut reader, len) {
                last = ends(time, &moof);
            }
            // All of it was read.
            if from == self.first {
                break;
            }
            tail *= 4;
        }
        last.filter(|end| *end < FAR)
    }

    /// The next fragment from where `reader` stands on: where it starts, its time, and its index.
    fn next_fragment(&self, reader: &mut Reader, end: u64) -> Result<Option<(u64, Ticks, Vec<u8>)>> {
        loop {
            let from = reader.position();
            let Some(name) = reader.find(b"moof", end.saturating_sub(from).min(256 << 20))? else { return Ok(None) };
            let Some(at) = name.checked_sub(4).filter(|at| *at >= from && *at < end) else {
                reader.consume(4);
                if name >= end {
                    return Ok(None);
                }
                continue;
            };
            // The size before it belongs to it, and its header follows: no accident in a sample.
            let head = {
                reader.seek(at);
                reader.peek(16)?.to_vec()
            };
            let size = be32(&head, 0).map_or(0, u64::from);
            if head.get(12..16) == Some(b"mfhd") && (24..=MAX_FRAGMENT).contains(&size) && at + size <= end {
                reader.consume(8);
                let moof = reader.read(size - 8, MAX_FRAGMENT)?;
                if let Some(time) = self.movie.fragment_time(&moof, at) {
                    return Ok(Some((at, time, moof)));
                }
            }
            reader.seek(name + 4);
        }
    }

    /// Reads the next sample of the chosen tracks, in the order of the file as long as they don't
    /// come too far apart.
    fn step_table(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let mut next: Option<(usize, Place, Ticks)> = None;
        for (n, lane) in self.movie.lanes.iter_mut().enumerate() {
            if !tracks.wants(lane.index) {
                lane.left = true;
                continue;
            }
            if lane.left {
                // Chosen now: on from where the others are.
                lane.go_to(self.now);
                tracks.gap_in(lane.index);
            }
            let Some(place) = lane.cursor.place(&lane.table) else { continue };
            let time = lane.ticks(place.dts);
            let better = next.as_ref().is_none_or(|(_, before, before_time)| {
                if (time - before_time).abs() > APART { time < *before_time } else { place.offset < before.offset }
            });
            if better {
                next = Some((n, place, time));
            }
        }
        let Some((n, place, now)) = next else { return Ok(false) };
        self.now = now;
        self.movie.describe(n, place.description, tracks);
        let lane = &self.movie.lanes[n];
        let (count, size) = lane.together(&place);
        if tracks.takes(lane.index, lane.video.then_some(place.key)) {
            if size as u64 > MAX_SAMPLE {
                return Err(Error::Format("a sample too large".into()));
            }
            let reader = self.readers.at(n, place.offset);
            let mut data = Vec::new();
            match reader.read_to(&mut data, size) {
                // Cut short: whatever other tracks still have comes.
                Err(Error::Format(_)) => data.clear(),
                read => read?,
            }
            let lane = &self.movie.lanes[n];
            let pts = lane.ticks(place.dts.saturating_add(i64::from(place.shown)));
            let length = scaled(i64::from(place.length) * i64::from(count), lane.scale);
            let length = Some(length).filter(|l| *l > 0);
            tracks.packet(lane.index, pts, Some(lane.ticks(place.dts)), length, place.key, data);
        }
        let lane = &mut self.movie.lanes[n];
        for _ in 0..count {
            lane.cursor.advance(&lane.table);
        }
        Ok(true)
    }

    /// Goes on with the fragments, after the samples listed in `moov`.
    fn leave_table(&mut self) {
        self.in_table = false;
        self.start_clocks(None);
        self.read_fragments(self.first);
    }

    fn read_fragments(&mut self, from: u64) {
        self.fragments.clear();
        self.readers.together();
        self.readers.first.seek(from);
    }

    /// Reads which samples the next fragment has, and passes over its video up to the last keyframe
    /// at or before `to`. Whether there is one.
    fn start_in_fragment(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        let video = tracks.video_index().and_then(|v| self.movie.lanes.iter().position(|l| l.index == v));
        while self.fragments.pieces.is_empty() {
            let at = self.readers.first.position();
            if !self.fragments.read_box(at, &mut self.movie, &mut self.readers.first, tracks)? {
                return Ok(true);
            }
            if self.movie.unsaid {
                self.movie.put_in_place(at, &mut self.fragments.pieces);
            }
        }
        let Some(video) = video else { return Ok(true) };
        let lane = &self.movie.lanes[video];
        let shown = |p: &Piece| lane.ticks(p.dts.saturating_add(i64::from(p.shown)));
        let pieces = &mut self.fragments.pieces;
        let of_video = || pieces.iter().filter(|p| p.lane == video);
        if of_video().all(|p| p.key) {
            // Some writers don't say which are none: a fragment starts with one, as a rule.
            return Ok(of_video().next().is_some_and(|first| shown(first) <= to));
        }
        let key = of_video().filter(|p| p.key && shown(p) <= to).map(|p| p.dts).max();
        pieces.retain(|p| p.lane != video || key.is_none_or(|key| p.dts >= key));
        Ok(key.is_some())
    }
}

/// What comes one fragment after another, in a file or in the segments of a playlist.
#[derive(Default)]
pub(crate) struct Fragments {
    /// Where the one being read starts.
    at: u64,
    /// Its samples, and the next of them.
    pieces: Vec<Piece>,
    next: usize,
    /// Where the boxes go on after it: its last samples may be of a track nobody reads.
    after: Option<u64>,
}

impl Fragments {
    pub fn clear(&mut self) {
        self.pieces.clear();
        (self.at, self.next, self.after) = (0, 0, None);
    }

    /// Reads the next box, or the next sample of the fragment it stands in; false at the end.
    /// Where the network fails, the same can be asked for again.
    pub fn step(&mut self, movie: &mut Movie, reader: &mut Reader, tracks: &mut Tracks) -> Result<bool> {
        if let Some(piece) = self.pieces.get(self.next) {
            read_piece(movie, piece, reader, tracks)?;
            self.next += 1;
            return Ok(true);
        }
        if let Some(after) = self.after.take() {
            reader.seek(after);
        }
        let at = reader.position();
        self.read_box(at, movie, reader, tracks).inspect_err(|e| {
            if !matches!(e, Error::Format(_)) {
                reader.seek(at);
            }
        })
    }

    fn read_box(&mut self, at: u64, movie: &mut Movie, reader: &mut Reader, tracks: &mut Tracks) -> Result<bool> {
        let head = reader.peek(16)?;
        if head.len() < 8 {
            return Ok(false);
        }
        let Some((_, name, head, size)) = box_header(head) else {
            return Err(Error::Format("no box where one should be".into()));
        };
        let end = size.map(|size| at.saturating_add(size));
        match name {
            b"moof" => {
                reader.consume(head);
                let moof = reader.read(size.unwrap_or(0).saturating_sub(head as u64), MAX_FRAGMENT)?;
                let after = reader.position();
                let data = box_header(reader.peek(16)?).filter(|(_, name, ..)| *name == b"mdat");
                self.clear();
                self.at = at;
                movie.fragment(&moof, at, &mut self.pieces, tracks)?;
                self.after = match data {
                    Some((.., size)) => Some(size.map_or(u64::MAX, |size| after.saturating_add(size))),
                    None => Some(after),
                };
            }
            b"mfra" => return Ok(false),
            _ => match end {
                Some(end) => reader.seek(end),
                None => return Ok(false),
            },
        }
        Ok(true)
    }

    /// When the fragment that was just read about starts to show, and when it ends, before any of
    /// its samples is read.
    pub fn times(&self, movie: &Movie) -> Option<(Ticks, Ticks)> {
        let pieces = || self.pieces.iter().filter(|_| self.next == 0);
        let first = pieces().find(|p| movie.lanes[p.lane].video).or_else(|| pieces().next())?;
        let last = pieces().rfind(|p| p.lane == first.lane).unwrap_or(first);
        let ticks = |time: i64| movie.lanes[first.lane].ticks(time);
        let shown = first.dts.saturating_add(i64::from(first.shown));
        let end = last.dts.saturating_add(i64::from(last.length)).saturating_add(i64::from(first.shown));
        Some((ticks(shown), ticks(end)))
    }
}

/// Reads a sample of a fragment.
fn read_piece(movie: &Movie, piece: &Piece, reader: &mut Reader, tracks: &mut Tracks) -> Result<()> {
    let lane = &movie.lanes[piece.lane];
    if !tracks.takes(lane.index, lane.video.then_some(piece.key)) {
        return Ok(());
    }
    if u64::from(piece.size) > MAX_SAMPLE {
        return Err(Error::Format("a sample too large".into()));
    }
    reader.seek(piece.offset);
    let mut data = Vec::new();
    reader.read_to(&mut data, piece.size as usize)?;
    let pts = lane.ticks(piece.dts.saturating_add(i64::from(piece.shown)));
    let length = Some(scaled(i64::from(piece.length), lane.scale)).filter(|l| *l > 0);
    tracks.packet(lane.index, pts, Some(lane.ticks(piece.dts)), length, piece.key, data);
    Ok(())
}

/// What a `sidx` box says: of which track it is, when each fragment starts and where, and when and
/// where the last one ends.
struct Segments {
    id: u32,
    fragments: Vec<(Ticks, u64)>,
    until: Ticks,
    end: u64,
}

/// Reads a `sidx` box that ends at `end`.
fn segment_index(body: &[u8], end: u64) -> Option<Segments> {
    let mut b = Bytes::new(body);
    let wide = b.u32()? >> 24 == 1;
    let (id, scale) = (b.u32()?, b.u32()?);
    let (start, first) = if wide { (b.u64()?, b.u64()?) } else { (u64::from(b.u32()?), u64::from(b.u32()?)) };
    b.skip(2)?;
    let mut time = i64::try_from(start).ok()?;
    let mut at = end.checked_add(first)?;
    let mut fragments = Vec::new();
    for _ in 0..b.u16()? {
        let (size, length, _) = (b.u32()?, b.u32()?, b.u32()?);
        // An index of indexes.
        if size >> 31 == 1 {
            return None;
        }
        fragments.push((scaled(time, scale), at));
        time = time.checked_add(i64::from(length))?;
        at = at.checked_add(u64::from(size))?;
    }
    Some(Segments { id, fragments, until: scaled(time, scale), end: at })
}

impl Container for Mp4 {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        if self.in_table {
            let more = self.step_table(tracks)?;
            if !more && self.movie.fragmented {
                self.leave_table();
            }
            return Ok(more || self.movie.fragmented);
        }
        let at = self.readers.first.position();
        match self.fragments.step(&mut self.movie, &mut self.readers.first, tracks) {
            Err(Error::Format(_)) => {
                // Damaged here: on from the next fragment, if one follows. What was read of this one
                // may lie before it.
                let at = at.max(self.fragments.at);
                self.fragments.clear();
                tracks.wait_for_keyframe();
                let other = self.readers.first.another();
                let mut reader = std::mem::replace(&mut self.readers.first, other);
                reader.seek(at + 1);
                let end = reader.len().unwrap_or(u64::MAX);
                let next = self.next_fragment(&mut reader, end);
                if let Ok(Some((at, ..))) = next {
                    reader.seek(at);
                }
                self.readers.first = reader;
                Ok(next?.is_some())
            }
            read => read,
        }
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        self.in_table = !self.movie.fragmented || self.movie.mixed && to < self.movie.listed();
        if self.in_table {
            self.readers.together();
            let video = tracks.video_index().and_then(|v| self.movie.lanes.iter().position(|l| l.index == v));
            let sure = video.is_none_or(|n| self.movie.lanes[n].table.says_keyframes());
            // Times come and go through the track's own clock, which rounds them.
            let mut from = to + SECOND / 2000;
            // The video first: the sound starts where its keyframe is shown.
            for n in video.into_iter().chain((0..self.movie.lanes.len()).filter(|n| Some(*n) != video)) {
                let lane = &mut self.movie.lanes[n];
                let back = match Some(n) == video {
                    true if sure => 0,
                    true => UNSAID,
                    false => tracks.streams[lane.index].preroll,
                };
                lane.go_to(from - back);
                if Some(n) == video
                    && let Some(place) = lane.cursor.place(&lane.table)
                {
                    from = lane.ticks(place.dts.saturating_add(i64::from(place.shown)));
                }
            }
            return Ok(sure);
        }
        self.find_index()?;
        if self.movie.unsaid && self.movie.starts.is_empty() && self.readers.first.len().is_some() {
            self.add_up(tracks)?;
        }
        let fragments = self.index.as_ref().map(|i| &i.fragments[..]).unwrap_or_default();
        // Where nothing says where the last one before it is, reading on tells.
        let found = !fragments.is_empty() || self.readers.first.len().is_some();
        let next = fragments.partition_point(|(time, _)| *time <= to + SECOND / 2000);
        let at = match next.checked_sub(1) {
            Some(n) => fragments[n].1,
            None if !fragments.is_empty() || to <= 0 => self.first,
            None => {
                let mut reader = self.readers.first.another();
                let end = reader.len().unwrap_or(0);
                search::last_before(self.first..end, search::NEAR, self.movie.duration, to, |from, end| {
                    reader.seek(from);
                    Ok(self.next_fragment(&mut reader, end)?.map(|(at, time, _)| (at, time)))
                })?
            }
        };
        self.start_clocks(next.checked_sub(1).map(|n| fragments[n].0));
        self.read_fragments(at);
        // Reading on tells what is wrong with a damaged one, and finds the next.
        match self.start_in_fragment(tracks, to + SECOND / 2000) {
            Err(Error::Format(_)) => {
                self.read_fragments(at);
                Ok(false)
            }
            starts => starts.map(|starts| starts && found),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed(name: &[u8; 4], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32 + 8).to_be_bytes()[..], name, body].concat()
    }

    #[test]
    fn gapless_songs_of_itunes() {
        let numbers = " 00000000 00000840 000001CA 00000000003F31F6 00000000 00000000";
        let note = [
            boxed(b"mean", b"\0\0\0\0com.apple.iTunes"),
            boxed(b"name", b"\0\0\0\0iTunSMPB"),
            boxed(b"data", &[&[0, 0, 0, 1, 0, 0, 0, 0], numbers.as_bytes()].concat()),
        ];
        let items = [boxed(b"\xA9nam", &boxed(b"data", b"\0\0\0\x01\0\0\0\0A song")), boxed(b"----", &note.concat())];
        let meta = [&[0; 4][..], &boxed(b"ilst", &items.concat())].concat();
        assert_eq!(gapless(&boxed(b"meta", &meta)), Some((0x840, 0x3F_31F6)));
    }

    #[test]
    fn edit_lists() {
        let list = |entries: &[[u32; 3]]| {
            let words = [0, entries.len() as u32].into_iter().chain(entries.iter().flatten().copied());
            words.flat_map(u32::to_be_bytes).collect::<Vec<u8>>()
        };
        // Half a second of nothing, then from the 1024th sample on.
        let late = list(&[[500, u32::MAX, 0x10000], [1000, 1024, 0x10000]]);
        let (shift, end) = edits(&late, 1000, 48_000).unwrap();
        assert_eq!(shift, SECOND / 2 - 213_333);
        assert_eq!(end, Some(SECOND * 1501 / 1000));
        // Two parts of a film: played through.
        let cut = list(&[[1000, 0, 0x10000], [1000, 96_000, 0x10000]]);
        assert_eq!(edits(&cut, 1000, 48_000), Some((0, None)));
        assert_eq!(edits(&late[..10], 1000, 48_000), None);
    }
}

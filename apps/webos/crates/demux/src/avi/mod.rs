//! AVI: with the table at its end, with OpenDML's for what is longer than one gigabyte, and
//! without any, as what was never finished or is cut off has none.

mod index;
mod pictures;
mod sound;

use index::{About, Chunk, Head, MAX_CHUNKS};
use pictures::Pictures;
use sound::Sound;

use crate::picture::frame_rate;
use crate::reading::{Container, Tracks};
use crate::source::{MAX_SAMPLE, Reader, Readers};
use crate::track::{Said, Stream, audio_track};
use crate::{AudioTrack, Error, FAR, Result, SECOND, Ticks, VideoCodec, codecs, vfw};

/// Two tracks this far apart in the file are read side by side.
const APART: Ticks = SECOND;
/// How much of a file without a table is gone through to tell how long it is.
const MEASURED: u64 = 8 << 20;
/// How much of it one jump goes through in search of its place.
const MAX_WALK: u64 = 768 << 20;
/// How far back a keyframe is looked for first where nothing says which pictures are ones.
const BEFORE: Ticks = 2 * SECOND;
/// How much of a picture shows whether it is a keyframe: the encoder's notes come first.
const BEGINNING: usize = 2048;

/// What a stream counts its time in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unit {
    /// A chunk, whatever is in it: a picture.
    Chunk,
    /// As much of a chunk as this many bytes, which one frame of sound takes at most.
    Block(u32),
    Byte,
}

/// How a stream's time goes: each unit lasts `scale / rate` of a second.
#[derive(Clone, Copy, Debug)]
struct Clock {
    unit: Unit,
    scale: u64,
    rate: u64,
    start: Ticks,
}

impl Clock {
    fn new(about: &About, unit: Unit, scale: u32, rate: u64) -> Clock {
        let clock = Clock { unit, scale: scale.max(1).into(), rate: rate.max(1), start: 0 };
        // Where one starts an hour late, that isn't what is meant.
        let each = if unit == Unit::Byte { u64::from(about.block.max(1)) } else { 1 };
        let start = clock.time(u64::from(about.start) * each);
        Clock { start: if start < 3600 * SECOND { start } else { 0 }, ..clock }
    }

    fn units(&self, size: u32) -> u64 {
        match self.unit {
            Unit::Chunk => 1,
            Unit::Block(block) => size.div_ceil(block).into(),
            Unit::Byte => size.into(),
        }
    }

    fn time(&self, units: u64) -> Ticks {
        let time = u128::from(units) * u128::from(self.scale) * SECOND as u128 / u128::from(self.rate);
        time.min(FAR as u128) as Ticks + self.start
    }

    /// The unit that `time` lies in.
    fn unit_at(&self, time: Ticks) -> u64 {
        let time = (time - self.start).max(0) as u128;
        let units = time * u128::from(self.rate) / (u128::from(self.scale) * SECOND as u128);
        units.min(u64::MAX.into()) as u64
    }
}

enum Holds {
    Pictures(Box<Pictures>),
    Sound(Box<Sound>),
}

/// A stream being read.
struct Lane {
    /// Its number in the file, and its place among the tracks.
    number: usize,
    index: usize,
    codec: Option<VideoCodec>,
    clock: Clock,
    chunks: Vec<Chunk>,
    /// How many units all of them are.
    units: u64,
    /// The next chunk, the units before it, and how much of it was read already.
    next: usize,
    before: u64,
    within: u32,
    /// Whether the others went on without it.
    left: bool,
    holds: Holds,
}

impl Lane {
    fn push(&mut self, chunk: Chunk) {
        self.units += self.clock.units(chunk.size);
        self.chunks.push(chunk);
    }

    /// When the chunks that are known end.
    fn end(&self) -> Ticks {
        self.clock.time(self.units)
    }

    /// How long one of its units is.
    fn each(&self) -> Ticks {
        self.clock.time(1) - self.clock.start
    }

    /// Where the next chunk goes on, and when what is there is due.
    fn place(&self) -> Option<(u64, Ticks)> {
        let chunk = self.chunks.get(self.next)?;
        Some((chunk.at + u64::from(self.within), self.clock.time(self.unit())))
    }

    /// The unit that comes next.
    fn unit(&self) -> u64 {
        self.before + if self.within > 0 { self.clock.units(self.within) } else { 0 }
    }

    /// Goes `bytes` further in the chunk that is read.
    fn pass(&mut self, bytes: u32) {
        let Some(chunk) = self.chunks.get(self.next) else { return };
        self.within = self.within.saturating_add(bytes);
        if self.within >= chunk.size {
            self.before += self.clock.units(chunk.size);
            (self.next, self.within) = (self.next + 1, 0);
        }
    }

    /// Goes to what is due at `time`.
    fn go_to(&mut self, time: Ticks) {
        let unit = self.clock.unit_at(time);
        (self.next, self.before, self.within, self.left) = (0, 0, 0, false);
        for chunk in &self.chunks {
            let units = self.clock.units(chunk.size);
            if self.before + units > unit {
                break;
            }
            self.before += units;
            self.next += 1;
        }
        match &mut self.holds {
            Holds::Pictures(pictures) => pictures.reset(),
            Holds::Sound(sound) => {
                sound.reset();
                if self.clock.unit == Unit::Byte && self.next < self.chunks.len() {
                    self.within = sound.whole(unit).saturating_sub(self.before) as u32;
                }
            }
        }
    }

    /// Gives what waits for more, when there is none.
    fn finish(&mut self, tracks: &mut Tracks) {
        let (index, each) = (self.index, self.each());
        match &mut self.holds {
            Holds::Pictures(pictures) => pictures.finish(&mut |at, keyframe, data| {
                tracks.packet(index, at, None, Some(each), keyframe, data);
            }),
            Holds::Sound(sound) => sound.give(&self.clock, index, true, tracks),
        }
    }

    /// Reads on in what is due at `time`; `reader` stands there.
    fn read(&mut self, reader: &mut Reader, time: Ticks, tracks: &mut Tracks) -> Result<()> {
        let (unit, each, index) = (self.unit(), self.each(), self.index);
        let Some(chunk) = self.chunks.get(self.next).copied() else { return Ok(()) };
        let left = chunk.size.saturating_sub(self.within);
        // Cut short, or larger than anything: what is there of it is of no use.
        let usable = |read: Result<()>| match read {
            Err(Error::Format(_)) => Ok(false),
            read => read.map(|()| true),
        };
        let passed = match &mut self.holds {
            Holds::Pictures(pictures) => {
                let mut data = Vec::new();
                if u64::from(left) <= MAX_SAMPLE && !usable(reader.read_to(&mut data, left as usize))? {
                    data.clear();
                }
                // The other codecs' pictures tell better than the table.
                let keyframe = chunk.keyframe && self.codec == Some(VideoCodec::Wmv3);
                pictures.add(time, keyframe, data, &mut |at, keyframe, data| {
                    tracks.packet(index, at, None, Some(each), keyframe, data);
                });
                left
            }
            Holds::Sound(sound) => match sound.some(left) {
                some if some > 0 && usable(sound.read(reader, some, unit))? => {
                    sound.give(&self.clock, index, false, tracks);
                    some
                }
                _ => left,
            },
        };
        self.pass(passed);
        Ok(())
    }
}

/// What is known of a file.
struct Movie {
    lanes: Vec<Lane>,
    /// How many streams it has, those not read here among them.
    streams: usize,
    /// Where it goes on after the chunks that are known: none when it ends there.
    rest: Option<u64>,
}

impl Movie {
    /// Goes one chunk further than what is known; false at the end.
    fn walk(&mut self, reader: &mut Reader) -> Result<bool> {
        let Some(from) = self.rest else { return Ok(false) };
        let known: usize = self.lanes.iter().map(|lane| lane.chunks.len()).sum();
        let next = if known < MAX_CHUNKS { index::next_chunk(reader, from, self.streams)? } else { None };
        let Some((stream, mut chunk, after)) = next else {
            self.rest = None;
            return Ok(false);
        };
        if let Some(lane) = self.lanes.iter_mut().find(|lane| lane.number == stream) {
            if let Some(codec) = lane.codec {
                let beginning = reader.peek(8 + (chunk.size as usize).min(BEGINNING))?;
                chunk.keyframe = codecs::is_keyframe(codec, beginning.get(8..).unwrap_or_default(), false);
            }
            lane.push(chunk);
        }
        self.rest = Some(after);
        Ok(true)
    }
}

pub(crate) struct Avi {
    readers: Readers,
    movie: Movie,
    /// When what was read last is due.
    now: Ticks,
}

impl Avi {
    pub fn open(mut reader: Reader, to_81: bool) -> Result<(Avi, Tracks)> {
        let head = index::head(&mut reader)?;
        let mut tracks = Tracks::new("avi");
        let mut lanes = Vec::new();
        let (mut sounds, mut refused) = (0, None);
        for (number, about) in head.streams.iter().enumerate() {
            let made = match &about.kind {
                b"vids" => match video(number, about, head.frame, to_81) {
                    Ok(made) => Some(made),
                    Err(name) => {
                        refused.get_or_insert(name);
                        None
                    }
                },
                // A camera's, with the sound inside its pictures.
                b"iavs" => {
                    refused.get_or_insert("DV".to_owned());
                    None
                }
                b"auds" => {
                    sounds += 1;
                    audio(number, about, sounds - 1)
                }
                _ => None,
            };
            if let Some((stream, codec, clock, holds)) = made {
                let index = tracks.streams.len();
                tracks.streams.push(stream);
                let (next, before, within, units) = (0, 0, 0, 0);
                let chunks = Vec::new();
                lanes.push(Lane {
                    number,
                    index,
                    codec,
                    clock,
                    chunks,
                    units,
                    next,
                    before,
                    within,
                    left: false,
                    holds,
                });
            }
        }
        // Its sound alone is not the video that was asked for.
        if let Some(name) = refused.filter(|_| lanes.iter().all(|lane| lane.codec.is_none())) {
            return Err(Error::Unsupported(format!("an AVI's {name} video")));
        }
        if lanes.is_empty() {
            return Err(Error::Unsupported("none of its tracks is read here".into()));
        }
        let first = head.list + 4;
        let mut movie = Movie { lanes, streams: head.streams.len(), rest: Some(first) };
        if let Some(mut found) = index::tables(&reader, &head)? {
            let ends = found.iter().flatten().map(|chunk| chunk.at + u64::from(chunk.size).next_multiple_of(2));
            movie.rest = Some(ends.max().unwrap_or(first));
            for lane in &mut movie.lanes {
                std::mem::take(&mut found[lane.number]).into_iter().for_each(|chunk| lane.push(chunk));
            }
        }
        // Whether anything follows what the table has shows at once.
        let mut ahead = reader.another();
        while movie.walk(&mut ahead)? && movie.rest.is_some_and(|at| at < first + MEASURED) {}
        for lane in movie.lanes.iter().filter(|lane| lane.codec.is_some()) {
            // Some count in much less than a picture takes, with empty chunks in between: how many
            // there are a second is measured then.
            let empty = lane.chunks.iter().filter(|chunk| chunk.size == 0).count();
            let frame = lane.clock.scale as f64 / lane.clock.rate as f64;
            let fps = frame_rate(frame).filter(|_| empty * 8 <= lane.chunks.len());
            tracks.streams[lane.index].also_said(&Said { fps, ..Said::default() });
        }
        tracks.info.duration = duration(&movie, &head, reader.len());
        Ok((Avi { readers: Readers::new(reader), movie, now: 0 }, tracks))
    }

    /// The stream that jumps go by: the video that is played, else the first, else the sound.
    fn leads(&self, tracks: &Tracks) -> usize {
        let lanes = &self.movie.lanes;
        let played = tracks.video_index().and_then(|index| lanes.iter().position(|lane| lane.index == index));
        played.or_else(|| lanes.iter().position(|lane| lane.codec.is_some())).unwrap_or(0)
    }
}

/// How long a file of `len` bytes is: as long as its chunks; as far as they aren't all known, as
/// it says; and where that can't be, because it is cut off or was never finished, as if the rest
/// went on like what is known.
fn duration(movie: &Movie, head: &Head, len: Option<u64>) -> Option<Ticks> {
    let lane = movie.lanes.iter().find(|lane| lane.codec.is_some()).or(movie.lanes.first())?;
    let mut end = lane.end();
    if let (Some(at), Some(len)) = (movie.rest.filter(|_| end > 0), len) {
        let about = &head.streams[lane.number];
        let each = if lane.clock.unit == Unit::Byte { about.block.max(1) } else { 1 };
        let said = lane.clock.time(u64::from(about.length) * u64::from(each));
        let first = head.list + 4;
        let share = (len.saturating_sub(first)) as f64 / (at.saturating_sub(first).max(1)) as f64;
        let whole = head.end <= len && said > end;
        end = if whole { said } else { (end as f64 * share.max(1.0)).min(FAR as f64) as Ticks };
    }
    (end > 0).then_some(end)
}

impl Container for Avi {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let mut next: Option<(usize, u64, Ticks)> = None;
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
            let Some((at, time)) = lane.place() else {
                if self.movie.rest.is_none() {
                    lane.finish(tracks);
                }
                continue;
            };
            let sooner =
                next.is_none_or(|(_, before, due)| if (time - due).abs() > APART { time < due } else { at < before });
            if sooner {
                next = Some((n, at, time));
            }
        }
        if let Some((n, at, time)) = next {
            self.movie.lanes[n].read(self.readers.at(n, at), time, tracks)?;
            self.now = time;
            return Ok(true);
        }
        self.movie.walk(&mut self.readers.first)
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        self.readers.together();
        let n = self.leads(tracks);
        // Times are rounded on their way through the player.
        let to = to + SECOND / 2000;
        if let Some(from) = self.movie.rest {
            let mut ahead = self.readers.first.another();
            while self.movie.lanes[n].end() <= to
                && self.movie.rest.is_some_and(|at| at - from < MAX_WALK)
                && self.movie.walk(&mut ahead)?
            {}
        }
        let lane = &mut self.movie.lanes[n];
        let (mut at, mut sure) = (to, true);
        if lane.codec.is_some() {
            lane.go_to(to);
            let known = lane.chunks.len().min(lane.next + 1);
            let keyframe = lane.chunks[..known].iter().rposition(|chunk| chunk.keyframe);
            sure = keyframe.is_some();
            at = keyframe.map_or(to - BEFORE, |n| lane.clock.time(n as u64));
        }
        for lane in &mut self.movie.lanes {
            lane.go_to(if lane.codec.is_some() { at } else { at - sound::BEFORE });
        }
        self.now = at.max(0);
        Ok(sure)
    }
}

type Made = (Stream, Option<VideoCodec>, Clock, Holds);

/// A stream of pictures, or the name of a codec that isn't read here.
fn video(number: usize, about: &About, frame: u32, to_81: bool) -> std::result::Result<Made, String> {
    let image = vfw::image(&about.format).ok_or("unnamed")?;
    let named = || {
        let name: String = image.fourcc.iter().filter(|b| b.is_ascii_graphic()).map(|b| char::from(*b)).collect();
        if name.is_empty() { "unnamed".to_owned() } else { name }
    };
    let codec = image.codec.ok_or_else(named)?;
    let plausible = |(scale, rate): &(u32, u32)| {
        let frame = f64::from(*scale) / f64::from(*rate);
        (0.001..=10.0).contains(&frame)
    };
    let said = [(about.scale, about.rate), (frame, 1_000_000)].into_iter().find(plausible);
    let (scale, rate) = said.unwrap_or((1, 25));
    let clock = Clock::new(about, Unit::Chunk, scale, rate.into());
    let said = Said { width: image.width, height: image.height, ..Said::default() };
    let stream = Stream::video(number as u32, codec, image.config, said, to_81);
    let pictures = Pictures::new(codec, image.config, clock.time(1) - clock.start);
    Ok((stream, Some(codec), clock, Holds::Pictures(Box::new(pictures))))
}

/// A stream of sound; none when it isn't read here.
fn audio(number: usize, about: &About, ordinal: usize) -> Option<Made> {
    let wave = vfw::wave(&about.format)?;
    let track = AudioTrack {
        sample_rate: wave.sample_rate,
        channels: wave.channels,
        bits: wave.bits,
        title: about.name.clone(),
        ..audio_track(wave.codec?, ordinal)
    };
    let sound = Sound::new(&wave, track)?;
    let clock = if let Some(bytes) = sound.numbers() {
        Clock::new(about, Unit::Byte, 1, bytes.into())
    } else if about.scale == 0 || about.rate == 0 {
        Clock::new(about, Unit::Byte, 1, wave.bytes_a_second.into())
    } else if about.block > 0 {
        Clock::new(about, Unit::Byte, about.scale, u64::from(about.rate) * u64::from(about.block))
    } else {
        // Some say 1 or so for frames of any size.
        let block = if wave.block > 4 { wave.block } else { u32::MAX };
        Clock::new(about, Unit::Block(block), about.scale, about.rate.into())
    };
    Some((Stream::audio(number as u32, sound.track().clone()), None, clock, Holds::Sound(Box::new(sound))))
}

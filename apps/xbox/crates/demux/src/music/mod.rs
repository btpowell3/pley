//! Songs in files of their own: FLAC, MP3, AAC with ADTS headers, WAV, and Ogg's.

mod headers;
mod ogg;

use std::sync::Arc;

use headers::{Gapless, Notes};
use memchr::memchr_iter;

use crate::audio::{self, Cut, count, flac_frame};
use crate::meter::Meter;
use crate::reading::{Container, Reading, Tracks};
use crate::source::Reader;
use crate::track::{Stream, audio_track};
use crate::{AudioCodec, AudioTrack, Demuxer, Error, Result, Ticks, search};

/// The longest FLAC frame believed: 65535 samples of eight channels.
const MAX_FRAME: usize = 4 << 20;
/// How far frames are looked for before a file is taken for something else.
const MAX_START: usize = 256 << 10;
/// As much as shows what a file's frames are.
const START: usize = 16 << 10;
/// How much that is no frame is passed over before the rest is given up.
const MAX_LOST: usize = 4 << 20;
/// How close two places are to go on from the first one by reading.
const NEAR: u64 = 256 << 10;
/// How much later an MP3 decoder gives its sound than it was put in.
const MP3_DELAY: i64 = 529;
/// The id of a song's only track.
const ID: u32 = 1;
/// The most bytes a FLAC frame's header takes.
const FLAC_HEADER: usize = 16;

/// Opens a file of sound; none when it is none that is known here.
pub(crate) fn open(mut reader: Reader, start: Ticks, meter: Arc<Meter>) -> Result<Option<Box<dyn Demuxer>>> {
    let gapless = headers::id3(&mut reader)?;
    let head = reader.peek(12)?;
    let (song, tracks) = match head {
        [b'f', b'L', b'a', b'C', ..] => Song::flac(reader)?,
        [b'O', b'g', b'g', b'S', ..] => {
            let (ogg, tracks) = ogg::Ogg::open(reader)?;
            return Ok(Some(Box::new(Reading::open(ogg, tracks, start, meter)?)));
        }
        [b'R', b'I' | b'F', b'F' | b'6', b'F' | b'4', _, _, _, _, b'W', b'A', b'V', b'E'] => Song::wav(reader)?,
        _ => match frames(&mut reader)? {
            Some(codec) => Song::frames(reader, codec, gapless)?,
            None => return Ok(None),
        },
    };
    Ok(Some(Box::new(Reading::open(song, tracks, start, meter)?)))
}

/// The codec whose frames `reader` stands at, or comes to soon; it is at the first one then.
fn frames(reader: &mut Reader) -> Result<Option<AudioCodec>> {
    let from = reader.position();
    if let Some((at, codec)) = starts(reader.peek(START)?) {
        reader.seek(from + at as u64);
        return Ok(Some(codec));
    }
    let mut data = Vec::new();
    while data.len() < MAX_START {
        let chunk = reader.chunk()?;
        if chunk.is_empty() {
            break;
        }
        data.extend_from_slice(chunk);
        let read = chunk.len();
        reader.consume(read);
    }
    Ok(starts(&data).map(|(at, codec)| {
        reader.seek(from + at as u64);
        codec
    }))
}

/// Where four frames, or as many as there are, follow each other in `data`, and their codec.
fn starts(data: &[u8]) -> Option<(usize, AudioCodec)> {
    let row = |codec: AudioCodec, from: usize| {
        let (mut at, mut count) = (from, 0);
        while let Cut::Frame(frame, _) = audio::cut(codec, &data[at..], true) {
            at += frame.size;
            count += 1;
            if count == 4 {
                return true;
            }
        }
        count > 1 && at == data.len()
    };
    let codecs = [AudioCodec::Aac, AudioCodec::Mp3, AudioCodec::Ac3, AudioCodec::Dts];
    let firsts = codecs.into_iter().filter_map(|codec| {
        let mut at = 0;
        while at < data.len() {
            at += audio::sync(codec, &data[at..]);
            if at < data.len() && row(codec, at) {
                return Some((at, codec));
            }
            at += 1;
        }
        None
    });
    firsts.min_by_key(|(at, _)| *at)
}

/// How long the frames at the front of `data` are, on average, and their bitrate where all have the
/// same; none when there is no frame.
fn in_a_row(codec: AudioCodec, data: &[u8]) -> Option<(f64, Option<u32>)> {
    let (mut at, mut count) = (0, 0u32);
    let (mut bitrate, mut even) = (None, true);
    while let Cut::Frame(frame, _) = audio::cut(codec, &data[at..], true) {
        at += frame.size;
        count += 1;
        even &= count == 1 || frame.bitrate == bitrate;
        bitrate = frame.bitrate;
    }
    (count > 0).then(|| (at as f64 / f64::from(count), bitrate.filter(|_| even)))
}

/// Whether another MP3 follows at `at`, where one should end by its notes: behind its tags, and
/// behind those of the next.
fn goes_on(reader: &Reader, at: u64) -> Result<bool> {
    let mut other = reader.another();
    other.seek(at);
    if other.peek(3)? == b"TAG" {
        other.skip(128);
    }
    headers::id3(&mut other)?;
    Ok(starts(other.peek(START)?).is_some_and(|(_, codec)| codec == AudioCodec::Mp3))
}

/// How a song's sound is laid out.
enum Form {
    Flac(headers::Flac),
    /// Frames that say their length, each of `samples`.
    Frames {
        codec: AudioCodec,
        samples: u32,
        map: Map,
    },
    /// Numbers, so many bytes for one moment.
    Numbers {
        bytes: u64,
    },
}

/// Where in a file of frames each of them is.
enum Map {
    /// So many bytes from one to the next.
    Even(f64),
    /// By hundredths of the song, from the frame with the encoder's notes on.
    Places { from: u64, bytes: f64, frames: f64, places: [u8; 100] },
}

pub(crate) struct Song {
    reader: Reader,
    form: Form,
    rate: u32,
    /// Where the sound starts and ends in the file.
    first: u64,
    end: Option<u64>,
    /// The samples before the song.
    delay: i64,
    /// What was read and not cut yet, from `at` on, and how much of that holds no other frame.
    data: Vec<u8>,
    at: usize,
    scanned: usize,
    ended: bool,
    /// Whether the next frame is known to be where it should.
    synced: bool,
    lost: usize,
    /// The first sample of the next frame.
    next: i64,
    ending: Ending,
}

/// Where a song of frames ends. A jump in one of uneven bitrate lands only about where it was to,
/// so its last frames tell then, not the length its encoder noted.
#[derive(Default)]
struct Ending {
    /// By the notes, and whether a jump comes to just the frame it was to.
    said: Option<Ticks>,
    exact: bool,
    /// How many samples of the last frames are behind the song.
    behind: Option<i64>,
    /// Where the last frame ends in the file, or about there.
    at: Option<u64>,
    /// Whether it is still to be found, by those frames.
    sought: bool,
}

impl Song {
    fn new(reader: Reader, form: Form, rate: u32) -> Song {
        Song {
            first: reader.position(),
            reader,
            form,
            rate,
            end: None,
            delay: 0,
            data: Vec::new(),
            at: 0,
            scanned: 0,
            ended: false,
            synced: true,
            lost: 0,
            next: 0,
            ending: Ending::default(),
        }
    }

    fn tracks(&self, container: &'static str, track: AudioTrack, length: Option<i64>) -> Tracks {
        let mut tracks = Tracks::new(container);
        let mut stream = Stream::audio(ID, track);
        stream.end = length.map(|length| self.time(length));
        tracks.info.duration = stream.end;
        tracks.streams.push(stream);
        tracks
    }

    fn flac(mut reader: Reader) -> Result<(Song, Tracks)> {
        let flac = headers::flac(&mut reader)?;
        let (rate, channels, bits, _) =
            audio::flac_info(&flac.header[8..]).ok_or_else(|| Error::Format("FLAC without its beginning".into()))?;
        let mut track = audio_track(AudioCodec::Flac, 0);
        (track.sample_rate, track.channels, track.bits) = (rate, channels, bits);
        track.header.clone_from(&flac.header);
        let length = flac.total.map(|total| total as i64);
        let song = Song::new(reader, Form::Flac(flac), rate);
        let tracks = song.tracks("flac", track, length);
        Ok((song, tracks))
    }

    fn wav(mut reader: Reader) -> Result<(Song, Tracks)> {
        let wav = headers::wav(&mut reader)?;
        let mut track = audio_track(wav.codec, 0);
        (track.sample_rate, track.channels, track.bits) = (wav.sample_rate, wav.channels, wav.bits);
        let bytes = u64::from(wav.channels * wav.bits / 8);
        track.bitrate = u32::try_from(bytes * 8 * u64::from(wav.sample_rate)).ok();
        reader.seek(wav.first);
        if (wav.codec, wav.channels, wav.bits) == (AudioCodec::Pcm, 2, 16)
            && headers::is_surround(reader.peek_far(64 << 10)?)
        {
            return Err(Error::Unsupported("surround sound in a WAV".into()));
        }
        let mut song = Song::new(reader, Form::Numbers { bytes }, wav.sample_rate);
        song.end = wav.end;
        let length = wav.end.map(|end| (end.saturating_sub(wav.first) / bytes) as i64);
        let tracks = song.tracks("wav", track, length);
        Ok((song, tracks))
    }

    /// A file of frames `reader` stands at.
    fn frames(mut reader: Reader, codec: AudioCodec, gapless: Option<Gapless>) -> Result<(Song, Tracks)> {
        let from = reader.position();
        let unreadable = || Error::Format("no frames where there were some".into());
        let data = reader.peek(START)?;
        let Cut::Frame(first, _) = audio::cut(codec, data, true) else { return Err(unreadable()) };
        let notes = if codec == AudioCodec::Mp3 { headers::notes(&data[..first.size]) } else { None };
        let skipped = if notes.is_some() { first.size } else { 0 };
        // The frames at hand stand for the rest, unless something is said of it.
        let (mut each, bitrate) = in_a_row(codec, &data[skipped..]).ok_or_else(unreadable)?;
        let bitrate = bitrate.filter(|_| codec == AudioCodec::Mp3);
        let mut even = bitrate.is_some();
        let mut track = audio_track(codec, 0);
        if let Some((frame, _, config)) = audio::adts(data).filter(|_| codec == AudioCodec::Aac) {
            (track.sample_rate, track.channels) = (frame.sample_rate, frame.channels);
            track.header = config.to_vec();
        }
        if let Some(bitrate) = bitrate {
            each = f64::from(first.samples / 8 * bitrate) / f64::from(first.sample_rate);
        }
        reader.seek(from + skipped as u64);

        let mut notes = notes.unwrap_or_default();
        let mut gapless = notes.gapless.or(gapless.filter(|_| codec == AudioCodec::Mp3));
        let joined = match notes.bytes.map(u64::from).zip(reader.len()) {
            Some((bytes, len)) if len.saturating_sub(from) > bytes + bytes / 16 => goes_on(&reader, from + bytes)?,
            _ => false,
        };
        if joined {
            // Of songs put one behind the other, the notes are the first one's.
            notes = Notes::default();
            gapless = gapless.map(|gapless| Gapless { length: None, ..gapless });
        }
        let sound = reader.len().map(|len| len.saturating_sub(reader.position()) as f64);
        let mut map = Map::Even(each);
        // Its beginning says little of the rest: it may be silence.
        if let Some(frames) = notes.frames.map(f64::from) {
            if let Some(bytes) = notes.bytes.map(f64::from).or(sound) {
                even &= notes.even || (bytes - each * frames).abs() < 3.0 * each;
                match notes.places {
                    _ if even => {}
                    Some(places) if places.is_sorted() && places[99] > 0 => {
                        map = Map::Places { from, bytes, frames, places };
                    }
                    _ => map = Map::Even(bytes / frames),
                }
            }
        } else if let Some(sound) = sound.filter(|sound| *sound > 16.0 * START as f64) {
            let (mut sum, mut places) = (0.0, 0.0);
            let mut other = reader.another();
            for part in [2, 1, 3] {
                other.seek(reader.position() + (sound * f64::from(part) / 4.0) as u64);
                let data = other.peek(START)?;
                let Some((from, _)) = starts(data).filter(|(_, found)| *found == codec) else { continue };
                let Some((found, rate)) = in_a_row(codec, &data[from..]) else { continue };
                even &= rate == bitrate;
                if even && !joined {
                    break;
                }
                sum += found;
                places += 1.0;
            }
            if !even && places > 0.0 {
                map = Map::Even(sum / places);
            }
        }
        let each = if let Map::Even(each) = map { each } else { each };
        let samples = i64::from(first.samples);
        let said = notes.frames.map(|frames| i64::from(frames) * samples);
        let guessed = || sound.map(|sound| (sound / each).round() as i64 * samples);
        let length = gapless.and_then(|g| g.length).or(said).or_else(guessed);
        let name = match codec {
            AudioCodec::Aac => "aac",
            AudioCodec::Mp3 => "mp3",
            AudioCodec::Dts => "dts",
            _ => "ac3",
        };
        let mut song = Song::new(reader, Form::Frames { codec, samples: first.samples, map }, first.sample_rate);
        song.delay = gapless.map_or(0, |gapless| gapless.delay + MP3_DELAY);
        let mut tracks = song.tracks(name, track, length);
        let stream = &mut tracks.streams[0];
        // A frame leans on the one before it; an MP3's on more, whose spare bytes it uses.
        let before = if codec == AudioCodec::Mp3 { 2 } else { 1 };
        stream.preroll = audio::samples(before * u64::from(first.samples), first.sample_rate);
        if gapless.is_none_or(|gapless| gapless.length.is_none()) {
            // Only about there.
            stream.end = None;
        }
        let len = song.reader.len();
        let noted = notes.bytes.map(|bytes| from + u64::from(bytes));
        let whole = said.filter(|_| noted.zip(len).is_none_or(|(noted, len)| noted <= len));
        song.ending = Ending {
            said: stream.end,
            exact: even,
            behind: whole.zip(gapless.and_then(|g| g.length)).map(|(whole, length)| whole - song.delay - length),
            at: noted.or(len),
            sought: false,
        };
        Ok((song, tracks))
    }

    fn time(&self, sample: i64) -> Ticks {
        audio::time(sample, self.rate)
    }

    /// Reads more into what is to be cut; false when there is no more.
    fn fill(&mut self) -> Result<bool> {
        if self.at >= 64 << 10 || self.at == self.data.len() {
            self.data.drain(..self.at);
            self.at = 0;
        }
        let chunk = self.reader.chunk()?;
        self.data.extend_from_slice(chunk);
        let read = chunk.len();
        self.reader.consume(read);
        self.ended = read == 0;
        Ok(read > 0)
    }

    /// Goes past `n` bytes that are no frame; false when there have been too many of them.
    fn lose(&mut self, n: usize) -> bool {
        self.at += n;
        self.lost += n;
        (self.synced, self.scanned) = (false, 0);
        self.lost <= MAX_LOST
    }

    /// Passes on a frame of `size` bytes, less a header its decoder doesn't take.
    fn give(&mut self, tracks: &mut Tracks, header: usize, size: usize, samples: u32) {
        if !self.synced && self.lost > 0 {
            tracks.gap_in(0);
        }
        let data = self.data[self.at + header..self.at + size].to_vec();
        self.at += size;
        (self.synced, self.lost, self.scanned) = (true, 0, 0);
        let pts = self.time(self.next - self.delay);
        self.next += i64::from(samples);
        tracks.packet(0, pts, None, None, true, data);
    }

    /// Whether what was read comes to about where the last frame ends.
    fn is_near_the_end(&self) -> bool {
        self.ended || self.ending.at.is_some_and(|end| self.reader.position() + START as u64 >= end)
    }

    /// Finds where the song ends from the frames that are left, the next one of which is at hand.
    fn find_end(&mut self, codec: AudioCodec, tracks: &mut Tracks) -> Result<()> {
        // A tag behind the song may be long.
        let enough = self.ending.at.map_or(u64::MAX, |end| end + START as u64);
        while !self.ended && self.reader.position() < enough {
            self.fill()?;
        }
        self.ending.sought = false;
        let (mut at, mut samples) = (self.at, 0);
        while let Cut::Frame(frame, _) = audio::cut(codec, &self.data[at..], true) {
            at += frame.size;
            samples += i64::from(frame.samples);
        }
        // Frames that follow behind damage weren't counted.
        if let (Some(behind), None) = (self.ending.behind, starts(&self.data[at..])) {
            tracks.streams[0].end = Some(self.time(self.next + samples - self.delay - behind));
        }
        Ok(())
    }

    fn step_frames(&mut self, codec: AudioCodec, tracks: &mut Tracks) -> Result<bool> {
        loop {
            let data = &self.data[self.at..];
            match audio::cut(codec, data, self.ended) {
                Cut::Frame(frame, header) if frame.sample_rate == self.rate => {
                    let rest = &data[frame.size..];
                    // Anything may look like a frame: not two in a row.
                    let follows = self.synced
                        || match audio::cut(codec, rest, self.ended) {
                            Cut::Frame(next, _) => next.sample_rate == self.rate,
                            Cut::More if rest.len() < 32 => {
                                self.fill()?;
                                continue;
                            }
                            Cut::More => true,
                            Cut::None => rest.is_empty(),
                        };
                    if follows {
                        if self.ending.sought && self.is_near_the_end() {
                            self.find_end(codec, tracks)?;
                            continue;
                        }
                        self.give(tracks, header, frame.size, frame.samples);
                        return Ok(true);
                    }
                }
                Cut::More => {
                    self.fill()?;
                    continue;
                }
                _ if data.is_empty() => return Ok(false),
                _ => {}
            }
            let next = 1 + audio::sync(codec, &data[1..]);
            if !self.lose(next) {
                return Ok(false);
            }
        }
    }

    fn step_flac(&mut self, tracks: &mut Tracks) -> Result<bool> {
        loop {
            let Form::Flac(flac) = &self.form else { return Ok(false) };
            let data = &self.data[self.at..];
            if data.len() < FLAC_HEADER && !self.ended {
                self.fill()?;
                continue;
            }
            if data.is_empty() {
                return Ok(false);
            }
            let Some((samples, start, header)) = flac.frame(data) else {
                let next = 1 + memchr::memchr(0xFF, &data[1..]).unwrap_or(data.len() - 1);
                if !self.lose(next) {
                    return Ok(false);
                }
                continue;
            };
            // It ends where the next one starts, whose number tells it from what only looks so.
            let after = start + u64::from(samples);
            let whole = flac.total.is_some_and(|total| after >= total);
            let from = self.scanned.max(header).max(flac.smallest as usize).min(data.len());
            let next = memchr_iter(0xFF, &data[from..]).map(|at| from + at).find(|at| {
                let next = flac.frame(&data[*at..]);
                next.is_some_and(|(_, start, _)| (after..=after + 16 * u64::from(flac.block)).contains(&start))
            });
            let size = match next {
                Some(at) => at,
                None if !self.ended => {
                    self.scanned = data.len().saturating_sub(FLAC_HEADER - 1);
                    if data.len() > MAX_FRAME {
                        // Megabytes were gone through for it, which isn't done for ever.
                        self.lost += MAX_LOST / 4;
                        if !self.lose(header) {
                            return Ok(false);
                        }
                    } else {
                        self.fill()?;
                    }
                    continue;
                }
                // An old tag may stand behind the last one.
                None if whole && data.len() > 128 && data[data.len() - 128..].starts_with(b"TAG") => data.len() - 128,
                None => data.len(),
            };
            self.next = start as i64;
            self.give(tracks, 0, size, samples);
            if next.is_none() {
                self.at = self.data.len();
            }
            return Ok(true);
        }
    }

    fn step_numbers(&mut self, bytes: u64, tracks: &mut Tracks) -> Result<bool> {
        let at = self.reader.position();
        let left = self.end.map_or(u64::MAX, |end| end.saturating_sub(at)) / bytes;
        // A twenty-fifth of a second.
        let samples = left.min(u64::from(self.rate) / 25);
        if samples == 0 {
            return Ok(false);
        }
        let mut data = Vec::new();
        match self.reader.read_to(&mut data, (samples * bytes) as usize) {
            Ok(()) => {}
            Err(Error::Format(_)) => return Ok(false),
            Err(e) => {
                self.reader.seek(at);
                return Err(e);
            }
        }
        let pts = self.time(((at - self.first) / bytes) as i64);
        tracks.packet(0, pts, None, None, true, data);
        Ok(true)
    }

    /// Finds the last FLAC frame at or before a sample.
    fn find(&self, flac: &headers::Flac, sample: u64) -> Result<u64> {
        let mut reader = self.reader.another();
        let Some(len) = reader.len() else { return Ok(self.first) };
        let after = flac.places.partition_point(|(at, _)| *at <= sample);
        let place = |n: usize| flac.places.get(n).map(|(_, at)| self.first.saturating_add(*at)).filter(|at| *at < len);
        let low = after.checked_sub(1).and_then(place).unwrap_or(self.first);
        let high = place(after).unwrap_or(len).max(low);
        let total = flac.total.map(|total| total as Ticks).filter(|_| flac.places.is_empty());
        search::last_before(low..high, NEAR, total, sample as Ticks, |from, end| {
            reader.seek(from);
            loop {
                let at = reader.position();
                let data = reader.peek_more(FLAC_HEADER)?;
                if at >= end || data.is_empty() {
                    return Ok(None);
                }
                let found =
                    memchr_iter(0xFF, data).find_map(|n| flac.frame(&data[n..]).map(|(_, start, _)| (n, start)));
                if let Some((n, start)) = found {
                    let at = at + n as u64;
                    return Ok((at < end).then_some((at, start as Ticks)));
                }
                let read = (data.len() + 1).saturating_sub(FLAC_HEADER).max(1);
                reader.consume(read);
            }
        })
    }
}

impl headers::Flac {
    /// What the frame at the front of `data` says, if there is one of this file: its samples, the
    /// first one's number, and its header's length.
    fn frame(&self, data: &[u8]) -> Option<(u32, u64, usize)> {
        let (samples, number, header) = flac_frame(data)?;
        // All of a stream number the same way: samples, or frames that are as long.
        let start = if data[1] & 1 == 1 { number } else { number * u64::from(self.block) };
        (samples <= self.block && self.total.is_none_or(|total| start < total)).then_some((samples, start, header))
    }
}

impl Map {
    /// Where frame `n` is, a few bytes early rather than late; frames start at `first`.
    fn place(&self, first: u64, n: i64) -> u64 {
        match self {
            Map::Even(each) => first.saturating_add((n as f64 * each) as u64),
            Map::Places { from, bytes, frames, places } => {
                let share = (n as f64 / frames * 100.0).clamp(0.0, 99.999);
                let place = |n: usize| places.get(n).map_or(256.0, |place| f64::from(*place));
                let (whole, part) = (share as usize, share.fract());
                let place = place(whole) + (place(whole + 1) - place(whole)) * part;
                (from + (place / 256.0 * bytes) as u64).max(first)
            }
        }
    }
}

impl Container for Song {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        match self.form {
            Form::Flac(_) => self.step_flac(tracks),
            Form::Frames { codec, .. } => self.step_frames(codec, tracks),
            Form::Numbers { bytes } => self.step_numbers(bytes, tracks),
        }
    }

    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool> {
        let sample = (count(to, self.rate) + self.delay).max(0);
        let at = match &self.form {
            Form::Flac(flac) => self.find(flac, sample as u64)?,
            Form::Frames { samples, map, .. } => {
                let samples = i64::from(*samples);
                let before = count(tracks.streams[0].preroll, self.rate) / samples;
                let mut frame = (sample / samples - before).max(0);
                // Past the end there is nothing to land at.
                if let Some(len) = self.reader.len() {
                    while frame > 0 && map.place(self.first, frame) >= len {
                        frame = frame * 99 / 100;
                    }
                }
                self.next = frame * samples;
                let said = self.ending.said;
                self.ending.sought = said.is_some_and(|end| to < end) && frame > 0 && !self.ending.exact;
                tracks.streams[0].end = said.filter(|_| !self.ending.sought);
                map.place(self.first, frame).saturating_sub(4).max(self.first)
            }
            Form::Numbers { bytes } => {
                // The nearest may be the one after.
                let sample = sample.saturating_sub(1).max(0) as u64;
                let at = self.first.saturating_add(sample.saturating_mul(*bytes));
                at.min(self.end.map_or(at, |end| end - (end - self.first) % bytes))
            }
        };
        self.reader.seek(at);
        self.data.clear();
        (self.at, self.scanned, self.lost) = (0, 0, 0);
        self.ended = false;
        self.synced = at == self.first;
        Ok(true)
    }
}

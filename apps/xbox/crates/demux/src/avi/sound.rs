//! The sound of an AVI, whose chunks need not hold whole frames: they are cut out of what the
//! chunks hold together, and timed by how long they are.

use std::collections::VecDeque;

use super::{Clock, Unit};
use crate::audio::{self, Cut};
use crate::reading::Tracks;
use crate::source::Reader;
use crate::vfw::Wave;
use crate::{AudioCodec, AudioTrack, Result, SECOND, Ticks};

/// The most read at once of sound in frames, and the longest a frame of AAC by itself is.
const PIECE: u32 = 64 << 10;
const MAX_FRAME: u32 = 1 << 20;
/// How much of it is read before a place: its first whole frame is there then.
pub(super) const BEFORE: Ticks = SECOND / 10;

#[derive(Clone, Copy)]
enum Kind {
    /// Numbers, this many bytes for one of each channel, and this many read at once.
    Numbers { block: u32, piece: u32 },
    /// Frames that say their length.
    Frames,
    /// AAC without anything around it: a frame a chunk, of so many samples at such a rate.
    Whole { samples: u32, rate: u32 },
}

pub(super) struct Sound {
    track: AudioTrack,
    kind: Kind,
    /// What was read and not given yet, and from where in it on it is of which unit.
    data: Vec<u8>,
    marks: VecDeque<(i64, u64)>,
    /// When the frames that follow one another began, and how many samples ago at which rate:
    /// truer than the chunks' own count.
    since: Option<(Ticks, u64, u32)>,
}

/// What AAC's decoder needs, and what it says of the sound. None when the frames say it.
fn aac(wave: &Wave) -> Option<(Vec<u8>, audio::AacConfig)> {
    let config = match audio::aac_config(wave.config) {
        Some(_) => wave.config.to_vec(),
        None => audio::aac_lc(wave.sample_rate, wave.channels)?.to_vec(),
    };
    audio::aac_config(&config).map(|said| (config, said))
}

impl Sound {
    /// None when it isn't read here.
    pub fn new(wave: &Wave, mut track: AudioTrack) -> Option<Sound> {
        let kind = match track.codec {
            AudioCodec::Pcm | AudioCodec::PcmFloat => {
                let bits = if track.codec == AudioCodec::Pcm { &[8, 16, 24, 32][..] } else { &[32, 64] };
                let plausible = (1000..=768_000).contains(&track.sample_rate) && (1..=32).contains(&track.channels);
                if !plausible || !bits.contains(&track.bits) {
                    return None;
                }
                let block = track.channels * track.bits / 8;
                track.bitrate = Some(track.sample_rate * block * 8);
                Kind::Numbers { block, piece: track.sample_rate / 10 * block }
            }
            AudioCodec::Aac => match aac(wave) {
                Some((config, said)) => {
                    track.header = config;
                    (track.sample_rate, track.channels) = (said.sample_rate, said.channels);
                    Kind::Whole { samples: said.frame, rate: said.core_rate }
                }
                None => Kind::Frames,
            },
            _ => Kind::Frames,
        };
        Some(Sound { track, kind, data: Vec::new(), marks: VecDeque::new(), since: None })
    }

    pub fn track(&self) -> &AudioTrack {
        &self.track
    }

    /// The bytes a second of plain numbers, which their own description tells best.
    pub fn numbers(&self) -> Option<u32> {
        match self.kind {
            Kind::Numbers { block, .. } => Some(self.track.sample_rate * block),
            _ => None,
        }
    }

    /// Forgets what is held: what comes next is from another place.
    pub fn reset(&mut self) {
        self.data.clear();
        self.marks.clear();
        self.since = None;
    }

    /// Where to start reading for what is `unit` bytes into the stream, from there on or a little
    /// before.
    pub fn whole(&self, unit: u64) -> u64 {
        match self.kind {
            Kind::Numbers { block, .. } => unit - unit % u64::from(block),
            _ => unit,
        }
    }

    /// How much to read at once of the `left` bytes of a chunk; none of one that is damaged.
    pub fn some(&self, left: u32) -> u32 {
        match self.kind {
            Kind::Numbers { piece, .. } => left.min(piece),
            Kind::Frames => left.min(PIECE),
            Kind::Whole { .. } => Some(left).filter(|left| *left <= MAX_FRAME).unwrap_or(0),
        }
    }

    /// Reads the next `some` bytes, the first of which is of `unit`.
    pub fn read(&mut self, reader: &mut Reader, some: u32, unit: u64) -> Result<()> {
        let held = self.data.len();
        reader.read_to(&mut self.data, some as usize).inspect_err(|_| self.data.truncate(held))?;
        self.marks.push_back((held as i64, unit));
        Ok(())
    }

    /// When what is `at` in the data starts, as the chunks count.
    fn counted(&self, clock: &Clock, at: usize) -> Ticks {
        let at = at as i64;
        let mark = self.marks.iter().take_while(|(from, _)| *from <= at).last();
        mark.map_or(0, |(from, unit)| clock.time(unit + clock.units((at - from) as u32)))
    }

    /// Whether a chunk starts at `at`.
    fn starts(&self, at: usize) -> bool {
        self.marks.iter().any(|(from, _)| *from == at as i64)
    }

    /// Lets go of the first `bytes`.
    fn passed(&mut self, bytes: usize) {
        self.data.drain(..bytes);
        for mark in &mut self.marks {
            mark.0 -= bytes as i64;
        }
        while self.marks.get(1).is_some_and(|(from, _)| *from <= 0) {
            self.marks.pop_front();
        }
        if self.data.is_empty() {
            self.marks.clear();
        }
    }

    /// Gives what is whole of what was read; `last` when no more comes.
    pub fn give(&mut self, clock: &Clock, index: usize, last: bool, tracks: &mut Tracks) {
        match self.kind {
            Kind::Numbers { block, .. } => {
                let whole = self.data.len() - self.data.len() % block as usize;
                if whole > 0 {
                    tracks.packet(index, self.counted(clock, 0), None, None, true, self.data[..whole].to_vec());
                }
                self.passed(if last { self.data.len() } else { whole });
            }
            // Some put the header there that a stream by itself has.
            Kind::Whole { .. } if audio::adts(&self.data).is_some() => {
                self.kind = Kind::Frames;
                self.give(clock, index, last, tracks);
            }
            Kind::Whole { samples, rate } => {
                if !self.data.is_empty() {
                    let at = self.next(clock, 0, samples, rate);
                    let each = audio::samples(samples.into(), rate);
                    tracks.packet(index, at, None, Some(each), true, std::mem::take(&mut self.data));
                    self.marks.clear();
                }
            }
            Kind::Frames => self.frames(clock, index, last, tracks),
        }
    }

    /// When the next frame starts, which is `at` in the data and has so many samples.
    fn next(&mut self, clock: &Clock, at: usize, samples: u32, rate: u32) -> Ticks {
        let mut since = self.since.unwrap_or_else(|| (self.counted(clock, at), 0, rate));
        let time = since.0 + audio::samples(since.1, since.2);
        if since.2 != rate {
            since = (time, 0, rate);
        }
        since.1 += u64::from(samples);
        self.since = Some(since);
        time
    }

    fn frames(&mut self, clock: &Clock, index: usize, last: bool, tracks: &mut Tracks) {
        let codec = self.track.codec;
        let mut at = 0;
        while at < self.data.len() {
            let rest = &self.data[at..];
            let (frame, header) = match audio::cut(codec, rest, last) {
                Cut::Frame(frame, header) => (frame, header),
                Cut::More => break,
                Cut::None => {
                    self.since = None;
                    at += 1 + audio::sync(codec, &rest[1..]);
                    continue;
                }
            };
            if self.since.is_none() && (clock.unit == Unit::Byte || !self.starts(at)) {
                // Another must follow for this to be one.
                let next = &rest[frame.size..];
                match audio::cut(codec, next, last) {
                    Cut::None if !next.is_empty() => {
                        at += 1;
                        continue;
                    }
                    Cut::More | Cut::None if !last => break,
                    _ => {}
                }
            }
            if codec == AudioCodec::Aac
                && let Some((frame, _, config)) = audio::adts(rest)
                && self.track.header != config
            {
                self.track.header = config.to_vec();
                (self.track.sample_rate, self.track.channels) = (frame.sample_rate, frame.channels);
                tracks.streams[index].became(self.track.clone());
                if tracks.is_primed() {
                    tracks.announce();
                }
            }
            let data = rest[header..frame.size].to_vec();
            let time = self.next(clock, at, frame.samples, frame.sample_rate);
            tracks.packet(index, time, None, Some(frame.duration()), true, data);
            at += frame.size;
        }
        self.passed(at.min(self.data.len()));
    }
}

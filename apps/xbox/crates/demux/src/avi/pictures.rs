//! When the pictures of an AVI are shown. The file says no more than how many there are a second:
//! they come in the order they are decoded in, and take turns by what each says of itself.

use std::collections::VecDeque;

use crate::codecs::{lies_between, mpeg4_clock, mpeg4_drawn};
use crate::nal::units;
use crate::order::Order;
use crate::{Ticks, VideoCodec, avc, hevc};

/// How many pictures later one may come that is shown earlier: the most B pictures in a row any
/// encoder writes.
const MOST_BETWEEN: usize = 16;
/// The most held until that is known.
const MAX_HELD: usize = 64 << 20;
/// How many pictures a chunk is taken apart into.
const MAX_PACKED: usize = 8;

/// A picture, and whether the file calls it a keyframe.
struct Held {
    /// Its turn among those held: its group, which comes after all of the one before, and its
    /// place in that.
    turn: (i64, i64),
    keyframe: bool,
    data: Vec<u8>,
}

/// Holds pictures until it is known when each one's turn is. The first shown takes the first of
/// the times there are, so that pictures and sound go together as they were recorded, whatever
/// the decoder needs to put the pictures in order.
pub(super) struct Pictures {
    codec: VideoCodec,
    /// The bytes of the length before each of H.264's and HEVC's units, 0 with start codes.
    length_size: usize,
    order: Order,
    /// How long a picture is shown.
    each: Ticks,
    /// The bits MPEG-4 Part 2 counts time in, once its header came.
    clock: Option<usize>,
    /// The times of the pictures that are held, and the last one that was taken.
    times: VecDeque<Ticks>,
    last: Ticks,
    held: VecDeque<Held>,
    size: usize,
    turn: (i64, i64),
    /// How many times there are too few for the pictures: DivX and Xvid put a picture into the
    /// chunk of the one decoded before it, and something empty where it should be.
    owed: usize,
}

/// A picture inside a chunk.
struct Found {
    from: usize,
    /// Whether it is a B picture, and whether there is anything in it.
    between: bool,
    drawn: bool,
}

impl Pictures {
    /// `config` is what the container has for the decoder.
    pub fn new(codec: VideoCodec, config: &[u8], each: Ticks) -> Pictures {
        let coded = config.starts_with(&[0, 0, 1]) || config.starts_with(&[0, 0, 0, 1]);
        let read = match codec {
            VideoCodec::H264 if !coded => avc::config(config),
            VideoCodec::Hevc if !coded => hevc::config(config),
            _ => None,
        };
        let (length_size, header) = read.unwrap_or_else(|| (0, config.to_vec()));
        let mut pictures = Pictures {
            codec,
            length_size,
            order: Order::default(),
            each,
            clock: None,
            times: VecDeque::new(),
            last: -each,
            held: VecDeque::new(),
            size: 0,
            turn: (0, 0),
            owed: 0,
        };
        for (from, to) in units(&header) {
            pictures.header(&header[from..to]);
        }
        pictures
    }

    /// Forgets what is held: what comes next is from another place.
    pub fn reset(&mut self) {
        self.held.clear();
        self.times.clear();
        (self.size, self.owed, self.last) = (0, 0, -self.each);
    }

    fn header(&mut self, unit: &[u8]) {
        match self.codec {
            VideoCodec::Mpeg4 if matches!(unit[0], 0x20..=0x2F) => self.clock = mpeg4_clock(unit).or(self.clock),
            VideoCodec::H264 | VideoCodec::Hevc => self.order.header(self.codec, unit),
            _ => {}
        }
    }

    /// Takes the chunk whose time is `at`, and gives the pictures whose turn is known then: each
    /// one's time, whether the file calls it a keyframe, and the picture.
    pub fn add(&mut self, at: Ticks, keyframe: bool, data: Vec<u8>, give: &mut dyn FnMut(Ticks, bool, Vec<u8>)) {
        // Nothing at all where a picture was left out, or Xvid's word for that.
        let found = if data.is_empty() || data == [0x7F] { Vec::new() } else { self.look(&data) };
        if found.is_empty() || self.owed > 0 && found.iter().all(|picture| !picture.drawn) {
            // What is shown stays, unless this is the place of one that came already.
            if self.owed > 0 {
                self.owed -= 1;
                self.times.push_back(at);
            }
            return;
        }
        if !found[0].between && self.owed > 0 {
            // The places of the group before never came: they are between the others.
            let last = self.times.back().copied().unwrap_or(self.last);
            let (count, owed) = (self.owed as Ticks + 1, std::mem::take(&mut self.owed) as Ticks);
            self.times.extend((1..=owed).map(|n| last + (at - last) * n / count));
        }
        self.times.push_back(at);
        self.owed += found.len() - 1;
        let ends = found[1..].iter().map(|next| next.from).chain([data.len()]).collect::<Vec<_>>();
        let packed = found.len() > 1;
        let mut data = data;
        for (picture, end) in found.iter().zip(ends) {
            let turn = self.turn(picture, &data[picture.from..end]);
            let part = match (picture.drawn, packed) {
                // It has its turn, but there is nothing to show then.
                (false, _) => Vec::new(),
                (true, true) => data[picture.from..end].to_vec(),
                (true, false) => std::mem::take(&mut data),
            };
            self.size += part.len();
            self.held.push_back(Held { turn, keyframe: keyframe && picture.from == 0, data: part });
            self.give(false, give);
        }
    }

    /// Gives what is held at the end, when no other picture comes.
    pub fn finish(&mut self, give: &mut dyn FnMut(Ticks, bool, Vec<u8>)) {
        self.give(true, give);
    }

    fn give(&mut self, all: bool, give: &mut dyn FnMut(Ticks, bool, Vec<u8>)) {
        while let (Some(first), Some(newest)) = (self.held.front(), self.held.back()) {
            let known = newest.turn.0 > first.turn.0 || self.held.len() > MOST_BETWEEN + 1 || self.size > MAX_HELD;
            if !known && !all {
                break;
            }
            let earlier = self.held.iter().filter(|other| other.turn < first.turn).count();
            // Damage may leave fewer times than pictures.
            let at = self.times.remove(earlier).unwrap_or(self.last + self.each);
            self.last = self.last.max(at);
            let Some(held) = self.held.pop_front() else { break };
            self.size -= held.data.len();
            if !held.data.is_empty() {
                give(at, held.keyframe, held.data);
            }
        }
    }

    /// Finds the pictures in a chunk: one, but for MPEG-4 Part 2's packed ones.
    fn look(&mut self, data: &[u8]) -> Vec<Found> {
        let one = |between| vec![Found { from: 0, between, drawn: true }];
        match self.codec {
            VideoCodec::Mpeg2 => {
                let picture = units(data).map(|(from, to)| &data[from..to]).find(|unit| unit[0] == 0);
                one(picture.is_some_and(|unit| lies_between(self.codec, unit)))
            }
            VideoCodec::Mpeg4 => {
                let mut found: Vec<Found> = Vec::new();
                // Where the headers before a picture start.
                let mut start = Some(0);
                for (from, to) in units(data) {
                    let unit = &data[from..to];
                    if unit[0] != 0xB6 {
                        self.header(unit);
                        start = start.or(Some(from - 3));
                        continue;
                    }
                    let from = start.take().unwrap_or(from - 3);
                    if found.len() < MAX_PACKED {
                        let drawn = self.clock.is_none_or(|clock| mpeg4_drawn(unit, clock));
                        found.push(Found { from, between: lies_between(self.codec, unit), drawn });
                    }
                }
                if found.is_empty() { one(false) } else { found }
            }
            _ => one(false),
        }
    }

    /// The turn of the next picture.
    fn turn(&mut self, picture: &Found, data: &[u8]) -> (i64, i64) {
        if matches!(self.codec, VideoCodec::H264 | VideoCodec::Hevc) {
            return self.counted(data);
        }
        // Those between two others are shown before the later of them, which came just before.
        self.turn = match picture.between {
            true => (self.turn.0, self.turn.1 + 1),
            false => (self.turn.0 + 1, 0),
        };
        if picture.between { self.turn } else { (self.turn.0, i64::MAX) }
    }

    /// The turn of a picture that counts itself.
    fn counted(&mut self, data: &[u8]) -> (i64, i64) {
        let mut slice = None;
        for unit in split(data, self.length_size) {
            let starts = match self.codec {
                VideoCodec::H264 => matches!(unit[0] & 0x1F, 1 | 2 | 5),
                _ => unit[0] >> 1 & 0x3F < 32 && unit.len() > 2,
            };
            if starts {
                slice = Some(unit);
                break;
            }
            self.header(unit);
        }
        let shown = slice.map(|unit| self.order.picture(self.codec, unit)).unwrap_or_default();
        if shown.anew || shown.count.is_none() {
            self.turn.0 += 1;
        }
        (self.turn.0, shown.count.unwrap_or(0))
    }
}

/// The units of a picture, between start codes or after their lengths.
fn split(data: &[u8], length_size: usize) -> impl Iterator<Item = &[u8]> {
    let coded = (length_size == 0).then(|| units(data).map(|(from, to)| &data[from..to]));
    let mut at = 0;
    let measured = std::iter::from_fn(move || {
        let from = at + length_size;
        let length = data.get(at..from).filter(|length| !length.is_empty())?;
        at = from.checked_add(length.iter().fold(0, |n, b| n << 8 | usize::from(*b)))?;
        data.get(from..at)
    });
    coded.into_iter().flatten().chain(measured).filter(|unit| !unit.is_empty())
}

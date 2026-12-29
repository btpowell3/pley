//! NAL units, H.264's and HEVC's: found between start codes, and made over from the
//! length-prefixed form containers keep them in.

use memchr::memmem;

use crate::dovi::Rpu81;
use crate::{VideoCodec, codecs};

pub(crate) const START_CODE: [u8; 4] = [0, 0, 0, 1];

/// The places of the NAL units of a stream with start codes, from their header to their end;
/// those with nothing in them left out.
pub(crate) fn units(data: &[u8]) -> impl Iterator<Item = (usize, usize)> + '_ {
    let mut starts = memmem::find_iter(data, &[0, 0, 1]);
    let mut next = starts.next().map(|at| at + 3);
    std::iter::from_fn(move || {
        loop {
            let from = next?;
            let found = starts.next();
            next = found.map(|at| at + 3);
            let mut to = found.unwrap_or(data.len());
            // A four-byte start code's first zero, and padding.
            while to > from && data[to - 1] == 0 {
                to -= 1;
            }
            if to > from {
                return Some((from, to));
            }
        }
    })
}

/// A NAL unit without the bytes that keep start codes out of it, up to `most` bytes of it.
pub(crate) fn unescape(unit: &[u8], most: usize) -> Vec<u8> {
    let unit = &unit[..unit.len().min(most)];
    let mut out = Vec::with_capacity(unit.len());
    let mut from = 0;
    for at in memmem::find_iter(unit, &[0, 0, 3]) {
        out.extend_from_slice(&unit[from..at + 2]);
        from = at + 3;
    }
    out.extend_from_slice(&unit[from..]);
    out
}

/// The first `N` bytes of what [`unescape`] makes of a unit, zeros after its end: enough for the
/// beginning of a picture's header.
pub(crate) fn unescaped<const N: usize>(unit: &[u8]) -> [u8; N] {
    let (mut out, mut zeros) = ([0; N], 0);
    let mut bytes = unit.iter().filter(|byte| {
        let escape = zeros >= 2 && **byte == 3;
        zeros = if **byte == 0 { zeros + 1 } else { 0 };
        !escape
    });
    out.iter_mut().zip(&mut bytes).for_each(|(to, from)| *to = *from);
    out
}

/// What a NAL unit is, as far as passing it on goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unit {
    /// An access unit delimiter.
    Delimiter,
    /// A sequence parameter set: the sample brings its own headers.
    Sequence,
    /// The other parameter sets.
    Parameters,
    Sei,
    /// Dolby Vision's metadata, and its enhancement layer (or another layer of the picture).
    Rpu,
    Enhancement,
    /// A slice of a picture decoding can start at.
    KeySlice,
    Slice,
    Other,
}

pub(crate) fn unit(codec: VideoCodec, unit: &[u8]) -> Unit {
    let Some(first) = unit.first() else { return Unit::Other };
    if codec == VideoCodec::H264 {
        return match first & 0x1F {
            1..=4 => Unit::Slice,
            5 => Unit::KeySlice,
            6 => Unit::Sei,
            7 => Unit::Sequence,
            8 | 13 | 15 => Unit::Parameters,
            9 => Unit::Delimiter,
            _ => Unit::Other,
        };
    }
    let layer = (first & 1) << 5 | unit.get(1).map_or(0, |b| b >> 3);
    match first >> 1 & 0x3F {
        62 => Unit::Rpu,
        63 => Unit::Enhancement,
        _ if layer > 0 => Unit::Enhancement,
        16..=23 => Unit::KeySlice,
        0..=31 => Unit::Slice,
        33 => Unit::Sequence,
        32 | 34 => Unit::Parameters,
        35 => Unit::Delimiter,
        39 | 40 => Unit::Sei,
        _ => Unit::Other,
    }
}

/// Makes H.264 and HEVC samples over into what Media Foundation takes: start codes, the
/// parameter sets before every keyframe, and Dolby Vision profile 7 as 8.1.
pub(crate) struct Units {
    pub codec: VideoCodec,
    /// The bytes of each unit's length, 0 for a stream that has start codes already.
    pub length_size: usize,
    /// The parameter sets, with start codes.
    pub header: Vec<u8>,
    pub to_81: Option<Rpu81>,
}

impl Units {
    /// `data` as its decoder takes it, and whether it is a keyframe: as the container says, or as
    /// its slices show, looked at closely when `unmarked`.
    pub fn sample(&mut self, data: Vec<u8>, keyframe: bool, unmarked: bool) -> (Vec<u8>, bool) {
        let mut seen = Seen::default();
        let mut out = match self.length_size {
            0 => self.start_codes(data, &mut seen),
            4 => self.lengths_in_place(data, &mut seen),
            n => self.rebuilt(&data, n, 0, Vec::with_capacity(data.len() + 64), &mut seen),
        };
        let keyframe = keyframe
            || seen.key
            || unmarked && codecs::is_keyframe(self.codec, &out, !seen.sequence && !self.header.is_empty());
        if keyframe && !seen.sequence && !self.header.is_empty() {
            let at = seen.delimiter_end.min(out.len());
            out.splice(at..at, self.header.iter().copied());
        }
        (out, keyframe)
    }

    /// The common form: each four-byte length becomes a start code where it is.
    fn lengths_in_place(&mut self, mut data: Vec<u8>, seen: &mut Seen) -> Vec<u8> {
        let mut at = 0;
        while at < data.len() {
            let length = crate::bits::be32(&data, at).map(|n| n as usize);
            let from = at + 4;
            let Some(to) = length.and_then(|n| from.checked_add(n)).filter(|to| *to <= data.len()) else {
                // Damaged from here on: what came before may still show.
                data.truncate(at);
                break;
            };
            let kind = unit(self.codec, &data[from..to]);
            if from == to || self.to_81.is_some() && matches!(kind, Unit::Rpu | Unit::Enhancement) {
                let mut out = Vec::with_capacity(data.len() + self.header.len() + 64);
                out.extend_from_slice(&data[..at]);
                return self.rebuilt(&data, 4, at, out, seen);
            }
            data[at..from].copy_from_slice(&START_CODE);
            seen.unit(kind, to);
            at = to;
        }
        data
    }

    /// The units of `data` from `at` on, written after `out`: those left out left out.
    fn rebuilt(&mut self, data: &[u8], size: usize, mut at: usize, mut out: Vec<u8>, seen: &mut Seen) -> Vec<u8> {
        while let Some(prefix) = data.get(at..at + size) {
            let length = prefix.iter().fold(0, |n, b| n << 8 | usize::from(*b));
            let from = at + size;
            let Some(body) = from.checked_add(length).and_then(|to| data.get(from..to)) else { break };
            self.add(body, &mut out, seen);
            at = from + length;
        }
        out
    }

    /// A stream with start codes is passed on as it is, unless Dolby Vision is to be made over.
    fn start_codes(&mut self, data: Vec<u8>, seen: &mut Seen) -> Vec<u8> {
        let mut made_over = false;
        for (from, to) in units(&data) {
            let kind = unit(self.codec, &data[from..to]);
            made_over |= self.to_81.is_some() && matches!(kind, Unit::Rpu | Unit::Enhancement);
            seen.unit(kind, to);
        }
        if !made_over {
            return data;
        }
        *seen = Seen::default();
        let mut out = Vec::with_capacity(data.len() + self.header.len() + 64);
        for (from, to) in units(&data) {
            self.add(&data[from..to], &mut out, seen);
        }
        out
    }

    fn add(&mut self, body: &[u8], out: &mut Vec<u8>, seen: &mut Seen) {
        if body.is_empty() {
            return;
        }
        let kind = unit(self.codec, body);
        match (&mut self.to_81, kind) {
            (Some(_), Unit::Enhancement) => return,
            (Some(rpu), Unit::Rpu) => {
                if let Some(made) = rpu.make_over(body) {
                    out.extend_from_slice(&START_CODE);
                    out.extend_from_slice(&made);
                }
                return;
            }
            _ => {
                out.extend_from_slice(&START_CODE);
                out.extend_from_slice(body);
            }
        }
        seen.unit(kind, out.len());
    }
}

/// What a sample turned out to hold.
#[derive(Default)]
struct Seen {
    key: bool,
    sequence: bool,
    /// Where the delimiter it starts with ends: the parameter sets come after it.
    delimiter_end: usize,
    any: bool,
}

impl Seen {
    fn unit(&mut self, kind: Unit, end: usize) {
        match kind {
            Unit::KeySlice => self.key = true,
            Unit::Sequence => self.sequence = true,
            Unit::Delimiter if !self.any => self.delimiter_end = end,
            _ => {}
        }
        self.any = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn prefixed(units: &[&[u8]], size: usize) -> Vec<u8> {
        units.iter().flat_map(|u| [&(u.len() as u32).to_be_bytes()[4 - size..], u].concat()).collect()
    }

    fn with_codes(units: &[&[u8]]) -> Vec<u8> {
        units.iter().flat_map(|u| [&START_CODE[..], u].concat()).collect()
    }

    fn h264(length_size: usize) -> Units {
        let header = with_codes(&[&[0x67, 1, 2], &[0x68, 3]]);
        Units { codec: VideoCodec::H264, length_size, header, to_81: None }
    }

    #[test]
    fn units_lie_between_start_codes_of_either_length() {
        let data = [9, 0, 0, 0, 1, 0x67, 5, 0, 0, 0, 1, 0x68, 0, 0, 1, 0x65, 1, 0, 0];
        let found: Vec<&[u8]> = units(&data).map(|(from, to)| &data[from..to]).collect();
        assert_eq!(found, [&[0x67, 5][..], &[0x68], &[0x65, 1]]);
        assert_eq!(units(&[]).count(), 0);
    }

    #[test]
    fn escapes_go() {
        assert_eq!(unescape(&[1, 0, 0, 3, 1, 0, 0, 3, 0, 0, 3], 99), [1, 0, 0, 1, 0, 0, 0, 0]);
        assert_eq!(unescape(&[1, 0, 0, 3, 1], 3), [1, 0, 0]);
        assert_eq!(unescaped(&[1, 0, 0, 3, 1, 0, 0, 3, 0, 0, 3]), [1, 0, 0, 1, 0, 0, 0, 0, 0]);
        assert_eq!(unescaped(&[0, 0, 0, 3, 3, 1]), [0, 0, 0, 3]);
    }

    #[test]
    fn keyframes_get_the_parameter_sets_after_their_delimiter() {
        let (key, slice): (&[u8], &[u8]) = (&[0x65, 9, 9, 9], &[0x41, 8]);
        for size in [2, 3, 4] {
            let (out, keyframe) = h264(size).sample(prefixed(&[&[9, 0x10], key], size), false, false);
            assert!(keyframe, "its slice says so");
            assert_eq!(out, with_codes(&[&[9, 0x10], &[0x67, 1, 2], &[0x68, 3], key]));
            let (out, keyframe) = h264(size).sample(prefixed(&[slice], size), false, false);
            assert_eq!((out, keyframe), (with_codes(&[slice]), false));
        }
        let intra: &[u8] = &[0x41, 0x88];
        assert!(!h264(4).sample(prefixed(&[intra], 4), false, false).1);
        let expected = (with_codes(&[&[0x67, 1, 2], &[0x68, 3], intra]), true);
        assert_eq!(h264(4).sample(prefixed(&[intra], 4), false, true), expected, "of a file that marks none");
        let own = [&[0x67, 7][..], &[0x68, 7], key];
        assert_eq!(h264(4).sample(prefixed(&own, 4), true, false).0, with_codes(&own), "its own");
        assert_eq!(h264(0).sample(with_codes(&own), true, false).0, with_codes(&own));
    }

    #[test]
    fn a_damaged_length_ends_the_sample() {
        let mut data = prefixed(&[&[0x41, 1, 2, 3]], 4);
        data.extend_from_slice(&[0xFF, 0xFF, 0xFF, 0xF0, 1, 2]);
        assert_eq!(h264(4).sample(data.clone(), false, false).0, with_codes(&[&[0x41, 1, 2, 3]]));
        data.truncate(8);
        data.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        assert_eq!(h264(4).sample(data, false, false).0, with_codes(&[&[0x41, 1, 2, 3]]), "an empty unit");
    }
}

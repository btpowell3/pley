//! The file's pictures, made into what LG's decoder takes.

use std::collections::VecDeque;

use pley_demux::{Sample, VideoTrack};
use pley_fel::{Converter, Decoder, Plain, Settings};

use super::player::Unit;

/// Makes the decoder's pictures of the file's.
pub trait Pictures {
    fn push(&mut self, sample: Sample, out: &mut VecDeque<Unit>) -> Result<(), String>;
    /// The file has no more.
    fn finish(&mut self, out: &mut VecDeque<Unit>) -> Result<(), String>;
    /// What comes next starts with a keyframe elsewhere.
    fn reset(&mut self);
}

/// Makes one stream of a film's two layers, whose first samples it is given; or says why it can't.
pub type Layers = fn(&VideoTrack, &[&Sample]) -> Result<Box<dyn Pictures>, String>;

/// The file's pictures as they are, but for HDR10+'s metadata, which LG's TVs don't know.
pub struct AsTheyAre;

impl Pictures for AsTheyAre {
    fn push(&mut self, sample: Sample, out: &mut VecDeque<Unit>) -> Result<(), String> {
        out.push_back(Unit { pts: sample.pts, keyframe: sample.keyframe, data: without_hdr10plus(sample.data) });
        Ok(())
    }

    fn finish(&mut self, _out: &mut VecDeque<Unit>) -> Result<(), String> {
        Ok(())
    }

    fn reset(&mut self) {}
}

/// Dolby Vision profile 7 with its full enhancement layer, for the decoder that takes both layers.
struct BothLayers {
    converter: Converter,
    made: Vec<pley_fel::Unit>,
}

/// The [`Layers`] of LG's newer decoder. A film whose second layer adds nothing is refused too.
pub fn two_layers(video: &VideoTrack, first: &[&Sample]) -> Result<Box<dyn Pictures>, String> {
    let settings = Settings::new(Decoder::New, video.fps.unwrap_or((24_000, 1001)));
    let first = first.iter().flat_map(|sample| units(&sample.data));
    let converter = Converter::new(settings, units(&video.header), [], first).map_err(|e| e.to_string())?;
    Ok(Box::new(BothLayers { converter, made: Vec::new() }))
}

impl BothLayers {
    fn give(&mut self, out: &mut VecDeque<Unit>) {
        out.extend(self.made.drain(..).map(|unit| Unit {
            pts: unit.pts_ns / NS,
            keyframe: unit.keyframe,
            data: unit.data,
        }));
    }
}

/// Ns in a tick.
const NS: i64 = 100;

impl Pictures for BothLayers {
    fn push(&mut self, sample: Sample, out: &mut VecDeque<Unit>) -> Result<(), String> {
        let pushed = self.converter.push(units(&sample.data), sample.pts * NS, &mut self.made);
        self.give(out);
        pushed.map_err(|e| e.to_string())
    }

    fn finish(&mut self, out: &mut VecDeque<Unit>) -> Result<(), String> {
        self.converter.flush(&mut self.made);
        self.give(out);
        Ok(())
    }

    fn reset(&mut self) {
        self.made.clear();
        self.converter.reset_for_seek();
    }
}

/// The first of the two layers alone, as profile 8.1: for a film that can't have both, but whose
/// sound is this player's.
#[derive(Default)]
pub struct OneLayer(Plain);

impl Pictures for OneLayer {
    fn push(&mut self, sample: Sample, out: &mut VecDeque<Unit>) -> Result<(), String> {
        let mut data = Vec::with_capacity(sample.data.len());
        self.0.convert(units(&sample.data), &mut data);
        AsTheyAre.push(Sample { data, ..sample }, out)
    }

    fn finish(&mut self, _out: &mut VecDeque<Unit>) -> Result<(), String> {
        Ok(())
    }

    fn reset(&mut self) {
        self.0 = Plain::default();
    }
}

/// The NAL units of `data`, without their start codes.
fn units(data: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut at = start_code(data, 0);
    std::iter::from_fn(move || {
        let from = at + 3;
        let rest = data.get(from..)?;
        at = start_code(data, from);
        // The zeros before the next start code are its own: no unit ends in one.
        let end = rest[..at - from].iter().rposition(|b| *b != 0).map_or(0, |last| last + 1);
        Some(&rest[..end])
    })
    .filter(|unit| !unit.is_empty())
}

/// An HEVC access unit without HDR10+'s messages, which come before its first slice.
fn without_hdr10plus(mut data: Vec<u8>) -> Vec<u8> {
    let mut at = start_code(&data, 0);
    while let Some(&header) = data.get(at + 3) {
        let kind = header >> 1 & 0x3f;
        if kind < 32 {
            break;
        }
        let end = start_code(&data, at + 3);
        if is_hdr10plus(&data[at + 3..end]) {
            data.drain(at..end);
        } else {
            at = end;
        }
    }
    data
}

/// Where the next start code is, from `from` on; the end when there is none.
fn start_code(data: &[u8], from: usize) -> usize {
    memchr::memmem::find(&data[from..], &[0, 0, 1]).map_or(data.len(), |at| from + at)
}

/// Whether the NAL unit is an SEI message (39) of a registered user's (4) with HDR10+: the United
/// States, Samsung, and which of theirs it is.
fn is_hdr10plus(unit: &[u8]) -> bool {
    const THEIRS: [u8; 6] = [0xb5, 0x00, 0x3c, 0x00, 0x01, 0x04];
    let [header, _, 4, message @ ..] = unit else { return false };
    // Its size may take several bytes.
    let size = message.iter().take_while(|b| **b == 0xff).count() + 1;
    header >> 1 & 0x3f == 39 && message.get(size..).is_some_and(|m| m.starts_with(&THEIRS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_told_apart_by_their_start_codes() {
        let apart = |data: &[u8]| units(data).map(<[u8]>::to_vec).collect::<Vec<_>>();
        assert_eq!(apart(&[0, 0, 0, 1, 7, 8, 0, 0, 1, 9, 0, 0, 0, 1, 5]), [vec![7, 8], vec![9], vec![5]]);
        assert_eq!(apart(&[0, 0, 1, 0, 0, 1, 6, 0, 0]), [vec![6]]);
        assert!(apart(&[]).is_empty() && apart(&[1, 2, 3]).is_empty() && apart(&[0, 0, 1]).is_empty());
    }

    #[test]
    fn hdr10_plus_goes_and_all_else_stays() {
        let unit = |header: u8, rest: &[u8]| [&[0, 0, 0, 1, header, 1][..], rest].concat();
        let (parameters, slice) = (unit(32 << 1, &[1, 2, 3]), unit(19 << 1, &[4, 5]));
        let plus = unit(39 << 1, &[4, 0xff, 9, 0xb5, 0, 0x3c, 0, 1, 4, 7, 7]);
        let captions = unit(39 << 1, &[4, 9, 0xb5, 0, 0x31, 0, 1, 4, 7, 7]);
        let light = unit(39 << 1, &[0x90, 4, 1, 2, 3, 4]);
        let with = [&parameters[..], &plus, &captions, &light, &slice].concat();
        // The byte before a start code of three belongs to it or not: either way it is a zero.
        let without: Vec<u8> = [&parameters[..], &captions, &light, &slice].concat();
        assert_eq!(without_hdr10plus(with), without);
        // What comes after a slice isn't looked at, nor what isn't whole.
        let after = [&slice[..], &plus].concat();
        assert_eq!(without_hdr10plus(after.clone()), after);
        for odd in [vec![], vec![0, 0, 1], unit(39 << 1, &[4]), unit(39 << 1, &[4, 0xff, 0xff])] {
            assert_eq!(without_hdr10plus(odd.clone()), odd);
        }
    }
}

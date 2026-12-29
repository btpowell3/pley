//! What the headers of the other video codecs say of the picture: VP9, AV1, MPEG-2, MPEG-4
//! Part 2 and VC-1.

use std::ops::Range;

use crate::bits::{Bits, Bytes};
use crate::nal::units;
use crate::picture::{Messages, Picture, is_hdr10plus, reduced};
use crate::{Color, Hdr10, VideoCodec, avc};

fn picture(codec: VideoCodec, width: u32, height: u32) -> Picture {
    Picture {
        codec,
        width,
        height,
        par: None,
        fps: None,
        interlaced: false,
        bit_depth: 8,
        profile: None,
        level: None,
        color: Color::default(),
    }
}

/// Reads the header of a VP9 frame; only a keyframe's says anything.
pub(crate) fn vp9(frame: &[u8]) -> Option<Picture> {
    let mut b = Bits::new(frame);
    if b.read(2)? != 2 {
        return None;
    }
    let profile = b.read(1)? | b.read(1)? << 1;
    if profile == 3 {
        b.flag()?;
    }
    let shows_existing = b.flag()?;
    let inter = b.flag()?;
    b.skip(2)?;
    if shows_existing || inter || b.read(24)? != 0x49_83_42 {
        return None;
    }
    let bit_depth = match profile {
        2.. => 10 + 2 * b.read(1)? as u8,
        _ => 8,
    };
    let mut color = Color::default();
    match b.read(3)? {
        1 => (color.primaries, color.transfer, color.matrix) = (6, 6, 6),
        2 => (color.primaries, color.transfer, color.matrix) = (1, 1, 1),
        3 => (color.primaries, color.transfer, color.matrix) = (6, 6, 6),
        4 => (color.primaries, color.transfer, color.matrix) = (7, 7, 7),
        // BT.2020; whether PQ, HLG or neither, only the container can say.
        5 => (color.primaries, color.matrix) = (9, 9),
        7 => {
            (color.primaries, color.transfer, color.matrix, color.full_range) = (1, 13, 0, true);
            if profile & 1 == 1 {
                b.flag()?;
            }
        }
        _ => {}
    }
    if color.matrix != 0 {
        color.full_range = b.flag()?;
        if profile & 1 == 1 {
            b.skip(3)?;
        }
    }
    let (width, height) = (b.read(16)? + 1, b.read(16)? + 1);
    Some(Picture { bit_depth, profile: Some(profile), color, ..picture(VideoCodec::Vp9, width, height) })
}

/// The parts of an AV1 temporal unit: each one's type, where it starts, and where its body lies.
pub(crate) fn obus(data: &[u8]) -> impl Iterator<Item = (u8, usize, Range<usize>)> {
    let mut at = 0;
    std::iter::from_fn(move || {
        let from = at;
        let first = *data.get(at)?;
        at += 1;
        if first & 4 != 0 {
            at += 1;
        }
        let size = if first & 2 != 0 {
            let mut size = 0usize;
            for i in 0..5 {
                let byte = *data.get(at)?;
                at += 1;
                size |= usize::from(byte & 0x7F) << (7 * i);
                if byte & 0x80 == 0 {
                    break;
                }
            }
            size
        } else {
            data.len().checked_sub(at)?
        };
        let body = at..at.checked_add(size).filter(|to| *to <= data.len())?;
        at = body.end;
        Some((first >> 3 & 15, from, body))
    })
}

pub(crate) const OBU_SEQUENCE: u8 = 1;
pub(crate) const OBU_DELIMITER: u8 = 2;
const OBU_METADATA: u8 = 5;

/// What an AV1 temporal unit, or the units of its configuration record, says of the stream.
pub(crate) fn av1(data: &[u8]) -> (Option<Picture>, Messages) {
    let mut found = None;
    let mut messages = Messages::default();
    for (kind, _, body) in obus(data) {
        let body = &data[body];
        match kind {
            OBU_SEQUENCE if found.is_none() => found = av1_sequence(body),
            OBU_METADATA => {
                let mut b = Bytes::new(body);
                match b.u8() {
                    Some(1) => {
                        messages.light = b.u16().zip(b.u16());
                    }
                    Some(2) => messages.mastering = av1_mastering(&mut b),
                    Some(4) => messages.hdr10plus |= is_hdr10plus(b.rest()),
                    _ => {}
                }
            }
            _ => {}
        }
    }
    (found, messages)
}

/// AV1 writes the primaries red first, in 1/65536, and luminances in 1/256 and 1/16384 cd/m².
fn av1_mastering(b: &mut Bytes) -> Option<Hdr10> {
    let mut point = || {
        let scaled = |n: u16| (u32::from(n) * 50_000 / 65_536) as u16;
        Some((scaled(b.u16()?), scaled(b.u16()?)))
    };
    let (red, green, blue, white) = (point()?, point()?, point()?, point()?);
    let max_luminance = (u64::from(b.u32()?) * 10_000 / 256).min(u64::from(u32::MAX)) as u32;
    let min_luminance = (u64::from(b.u32()?) * 10_000 / 16_384) as u32;
    Some(Hdr10 { red, green, blue, white, max_luminance, min_luminance, max_cll: 0, max_fall: 0 })
}

fn av1_sequence(body: &[u8]) -> Option<Picture> {
    let mut b = Bits::new(body);
    let profile = b.read(3)?;
    b.flag()?;
    let reduced_header = b.flag()?;
    let mut fps = None;
    let level = if reduced_header {
        b.read(5)?
    } else {
        let mut decoder_model = None;
        if b.flag()? {
            let (ticks, scale) = (b.read(32)?, b.read(32)?);
            let equal = b.flag()?;
            let per_picture = if equal { b.ue()?.checked_add(1)? } else { 1 };
            if equal && ticks > 0 && scale > 0 {
                fps = Some(reduced((u64::from(scale), u64::from(ticks) * u64::from(per_picture))));
            }
            if b.flag()? {
                decoder_model = Some(b.read(5)? as usize + 1);
                b.skip(32 + 5 + 5)?;
            }
        }
        let display_delay = b.flag()?;
        let points = b.read(5)? + 1;
        let mut first = 0;
        for point in 0..points {
            b.skip(12)?;
            let index = b.read(5)?;
            if point == 0 {
                first = index;
            }
            if index > 7 {
                b.flag()?;
            }
            if let Some(bits) = decoder_model
                && b.flag()?
            {
                b.skip(2 * bits + 1)?;
            }
            if display_delay && b.flag()? {
                b.skip(4)?;
            }
        }
        first
    };
    let (width_bits, height_bits) = (b.read(4)? as usize + 1, b.read(4)? as usize + 1);
    let (width, height) = (b.read(width_bits)? + 1, b.read(height_bits)? + 1);
    if !reduced_header && b.flag()? {
        b.skip(4 + 3)?;
    }
    b.skip(3)?;
    if !reduced_header {
        b.skip(4)?;
        let order_hint = b.flag()?;
        if order_hint {
            b.skip(2)?;
        }
        let screen_content = if b.flag()? { 2 } else { b.read(1)? };
        if screen_content > 0 && !b.flag()? {
            b.flag()?;
        }
        if order_hint {
            b.skip(3)?;
        }
    }
    b.skip(3)?;
    let high = b.flag()?;
    let bit_depth = if profile == 2 && high {
        if b.flag()? { 12 } else { 10 }
    } else if high {
        10
    } else {
        8
    };
    if profile != 1 {
        b.flag()?;
    }
    let mut color = Color::default();
    if b.flag()? {
        color.primaries = b.read(8)? as u8;
        color.transfer = b.read(8)? as u8;
        color.matrix = b.read(8)? as u8;
    }
    color.full_range = (color.primaries, color.transfer, color.matrix) == (1, 13, 0) || b.flag()?;
    Some(Picture {
        fps,
        bit_depth,
        profile: Some(profile),
        level: Some(level),
        color,
        ..picture(VideoCodec::Av1, width, height)
    })
}

/// The frame rate an MPEG-2 sequence header names.
pub(crate) fn mpeg2_rate(code: u8) -> Option<(u32, u32)> {
    const RATES: [(u32, u32); 8] =
        [(24000, 1001), (24, 1), (25, 1), (30000, 1001), (30, 1), (50, 1), (60000, 1001), (60, 1)];
    RATES.get(usize::from(code).checked_sub(1)?).copied()
}

/// Reads an MPEG-2 sequence header and its extensions, or MPEG-1's, wherever they are in `data`.
pub(crate) fn mpeg2(data: &[u8]) -> Option<Picture> {
    let mut found: Option<Picture> = None;
    let (mut shape, mut extended) = (0, false);
    for (from, to) in units(data) {
        let unit = &data[from..to];
        match (unit[0], &mut found) {
            (0xB3, None) => {
                let mut b = Bits::new(&unit[1..]);
                let (width, height) = (b.read(12)?, b.read(12)?);
                shape = b.read(4)?;
                let fps = mpeg2_rate(b.read(4)? as u8);
                if width == 0 || height == 0 {
                    return None;
                }
                found = Some(Picture { fps, ..picture(VideoCodec::Mpeg2, width, height) });
            }
            (0xB5, Some(picture)) => {
                let mut b = Bits::new(&unit[1..]);
                match b.read(4)? {
                    1 => {
                        extended = true;
                        b.flag()?;
                        picture.profile = Some(b.read(3)?);
                        picture.level = Some(b.read(4)?);
                        // What each picture says of itself isn't asked: broadcasts change it within a
                        // stream, whose format stays the same.
                        picture.interlaced = !b.flag()?;
                        b.skip(2)?;
                        picture.width |= b.read(2)? << 12;
                        picture.height |= b.read(2)? << 12;
                    }
                    2 => {
                        b.skip(3)?;
                        if b.flag()? {
                            picture.color.primaries = b.read(8)? as u8;
                            picture.color.transfer = b.read(8)? as u8;
                            picture.color.matrix = b.read(8)? as u8;
                        }
                    }
                    _ => {}
                }
            }
            (1..=0xAF, Some(_)) => break,
            _ => {}
        }
    }
    let mut picture = found?;
    if !extended {
        // MPEG-1 says how high a pixel is for its width, and MPEG-2 how the whole picture is shown.
        const HEIGHTS: [u64; 14] =
            [10_000, 6735, 7031, 7615, 8055, 8437, 8935, 9157, 9815, 10_255, 10_695, 10_950, 11_575, 12_015];
        let height = (shape as usize).checked_sub(1).and_then(|n| HEIGHTS.get(n));
        picture.par = height.map(|height| reduced((10_000, *height)));
        return Some(picture);
    }
    let display = match shape {
        2 => (4, 3),
        3 => (16, 9),
        4 => (221, 100),
        _ => return Some(picture),
    };
    let par = (display.0 * u64::from(picture.height), display.1 * u64::from(picture.width));
    picture.par = Some(reduced(par));
    Some(picture)
}

/// Whether decoding can start at a picture, by its units one after another.
#[derive(Default)]
pub(crate) struct Starts {
    /// Whether H.264's parameter sets are there: an intra picture with them can be started at.
    pub sequence: bool,
}

impl Starts {
    /// Whether it can be as `unit` shows.
    pub fn at(&mut self, codec: VideoCodec, unit: &[u8]) -> bool {
        match codec {
            VideoCodec::H264 => match unit[0] & 0x1F {
                5 => true,
                6 => {
                    let mut messages = Messages::default();
                    messages.read(codec, unit);
                    messages.recovery
                }
                7 => {
                    self.sequence = true;
                    false
                }
                1 => self.sequence && avc::intra_slice(unit),
                _ => false,
            },
            VideoCodec::Hevc => matches!(unit[0] >> 1, 16..=23),
            // An I picture.
            VideoCodec::Mpeg2 => unit[0] == 0 && unit.get(2).is_some_and(|b| b >> 3 & 7 == 1),
            VideoCodec::Mpeg4 => unit[0] == 0xB6 && unit.get(1).is_some_and(|b| b >> 6 == 0),
            // VC-1's sequence header, or an entry point.
            _ => matches!(unit[0], 0x0E | 0x0F),
        }
    }
}

/// Whether a picture is one decoding can start at, as it shows itself; `with_header` when the
/// container has the parameter sets it lacks.
pub(crate) fn is_keyframe(codec: VideoCodec, sample: &[u8], with_header: bool) -> bool {
    match codec {
        VideoCodec::Vp8 => sample.first().is_some_and(|b| b & 1 == 0),
        VideoCodec::Vp9 => vp9(sample).is_some(),
        VideoCodec::Av1 => obus(sample).any(|(kind, ..)| kind == OBU_SEQUENCE),
        VideoCodec::Wmv3 => false,
        _ => {
            let mut starts = Starts { sequence: with_header };
            units(sample).any(|(from, to)| starts.at(codec, &sample[from..to]))
        }
    }
}

/// Whether a picture is one between two others, both of which are decoded before it (a B picture),
/// by the unit that starts it.
pub(crate) fn lies_between(codec: VideoCodec, unit: &[u8]) -> bool {
    match codec {
        VideoCodec::Mpeg2 => unit.get(2).is_some_and(|b| b >> 3 & 7 == 3),
        VideoCodec::Mpeg4 => unit.get(1).is_some_and(|b| b >> 6 == 2),
        _ => false,
    }
}

/// Whether there is anything in an MPEG-4 Part 2 picture, by the unit that starts it and the bits
/// its stream counts time in ([`mpeg4_clock`]). One without anything repeats the one before.
pub(crate) fn mpeg4_drawn(unit: &[u8], clock: usize) -> bool {
    let mut b = Bits::new(unit.get(1..).unwrap_or_default());
    let mut drawn = || {
        b.skip(2)?;
        while b.flag()? {}
        b.skip(1 + clock + 1)?;
        b.flag()
    };
    drawn().unwrap_or(true)
}

/// The bits the pictures of an MPEG-4 Part 2 video count their time in, by the unit that starts
/// its layer.
pub(crate) fn mpeg4_clock(unit: &[u8]) -> Option<usize> {
    mpeg4_layer(unit.get(1..)?).map(|(_, clock)| clock)
}

/// Reads an MPEG-4 Part 2 video object layer, wherever it is in `data`.
pub(crate) fn mpeg4(data: &[u8]) -> Option<Picture> {
    let mut profile = None;
    for (from, to) in units(data) {
        let unit = &data[from..to];
        match unit[0] {
            0xB0 => profile = unit.get(1).map(|b| u32::from(*b)),
            0x20..=0x2F => {
                let (mut picture, _) = mpeg4_layer(&unit[1..])?;
                picture.profile = profile;
                return Some(picture);
            }
            _ => {}
        }
    }
    None
}

/// The picture, and the bits of its clock.
fn mpeg4_layer(body: &[u8]) -> Option<(Picture, usize)> {
    let mut b = Bits::new(body);
    b.skip(1 + 8)?;
    if b.flag()? {
        b.skip(4 + 3)?;
    }
    let par = match b.read(4)? {
        1 => Some((1, 1)),
        2 => Some((12, 11)),
        3 => Some((10, 11)),
        4 => Some((16, 11)),
        5 => Some((40, 33)),
        15 => Some((b.read(8)?, b.read(8)?)).filter(|(w, h)| *w > 0 && *h > 0),
        _ => None,
    };
    if b.flag()? {
        b.skip(2 + 1)?;
        if b.flag()? {
            b.skip(15 + 1 + 15 + 1 + 15 + 1 + 3 + 11 + 1 + 15 + 1)?;
        }
    }
    if b.read(2)? != 0 {
        return None;
    }
    b.flag()?;
    let resolution = b.read(16)?;
    b.flag()?;
    let mut fps = None;
    let clock = (32 - resolution.saturating_sub(1).leading_zeros()).max(1) as usize;
    if b.flag()? {
        let step = b.read(clock)?;
        fps = Some((resolution, step)).filter(|(r, s)| *r > 0 && *s > 0);
    }
    b.flag()?;
    let width = b.read(13)?;
    b.flag()?;
    let height = b.read(13)?;
    b.flag()?;
    let interlaced = b.flag()?;
    if width == 0 || height == 0 {
        return None;
    }
    Some((Picture { par, fps, interlaced, ..picture(VideoCodec::Mpeg4, width, height) }, clock))
}

/// Reads the advanced profile sequence header of VC-1, wherever it is in `data`.
pub(crate) fn vc1(data: &[u8]) -> Option<Picture> {
    let (from, to) = units(data).find(|(from, _)| data[*from] == 0x0F)?;
    let body = crate::nal::unescape(&data[from + 1..to], 256);
    let mut b = Bits::new(&body);
    let profile = b.read(2)?;
    if profile != 3 {
        return None;
    }
    let level = b.read(3)?;
    b.skip(2 + 3 + 5 + 1)?;
    let (width, height) = (b.read(12)? * 2 + 2, b.read(12)? * 2 + 2);
    b.flag()?;
    let interlaced = b.flag()?;
    b.skip(4)?;
    let mut picture =
        Picture { interlaced, profile: Some(profile), level: Some(level), ..picture(VideoCodec::Vc1, width, height) };
    let _ = vc1_display(&mut b, &mut picture);
    Some(picture)
}

fn vc1_display(b: &mut Bits, picture: &mut Picture) -> Option<()> {
    if !b.flag()? {
        return None;
    }
    b.skip(28)?;
    if b.flag()? {
        const SHAPES: [(u32, u32); 14] = [
            (0, 0),
            (1, 1),
            (12, 11),
            (10, 11),
            (16, 11),
            (40, 33),
            (24, 11),
            (20, 11),
            (32, 11),
            (80, 33),
            (18, 11),
            (15, 11),
            (64, 33),
            (160, 99),
        ];
        let named = b.read(4)? as usize;
        let par = if named == 15 { (b.read(8)? + 1, b.read(8)? + 1) } else { *SHAPES.get(named)? };
        picture.par = Some(par).filter(|(w, _)| *w > 0);
    }
    if b.flag()? {
        if b.flag()? {
            picture.fps = Some((b.read(16)? + 1, 32));
        } else {
            let (rate, divisor) = (b.read(8)?, b.read(4)?);
            let rate = [0, 24, 25, 30, 50, 60, 48, 72].get(rate as usize).copied().filter(|r| *r > 0)?;
            picture.fps = Some((rate * 1000, if divisor == 2 { 1001 } else { 1000 }));
        }
    }
    if b.flag()? {
        picture.color.primaries = b.read(8)? as u8;
        picture.color.transfer = b.read(8)? as u8;
        picture.color.matrix = b.read(8)? as u8;
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The headers before a 720x576 picture's slices, its coding extension as given, in a sequence
    /// of whole pictures only (`progressive`) or not.
    fn headers(progressive: bool, coding: &[u8]) -> Vec<u8> {
        let mut data = vec![0, 0, 1, 0xB3, 0x2D, 0x02, 0x40, 0x33, 0xFF, 0xFF, 0xE0, 0x18];
        data.extend([0, 0, 1, 0xB5, 0x14, if progressive { 0x8A } else { 0x82 }, 0, 1, 0, 0]);
        data.extend([0, 0, 1, 0, 0, 0x0F, 0xFF, 0xF8, 0, 0, 1, 0xB5]);
        data.extend_from_slice(coding);
        data
    }

    /// Pictures of fields and whole ones, as a channel sends them by turns, are one format, or the
    /// player would start again at each change. The extension of a picture of fields ends in zeros.
    #[test]
    fn an_mpeg2_stream_of_fields_and_whole_pictures_is_one_format() {
        let slice = [0, 0, 1, 1, 0x0B, 0xFC];
        let codings: [&[u8]; 4] = [
            &[0x8F, 0xFF, 0xF3, 0x80, 0],
            &[0x8F, 0xFF, 0xF3, 0, 0],
            &[0x8F, 0xFF, 0xF3, 0x80, 0, 0, 0],
            &[0x8F, 0xFF, 0xF3, 0x81, 0x80],
        ];
        for coding in codings {
            for (progressive, interlaced) in [(false, true), (true, false)] {
                let picture = mpeg2(&[&headers(progressive, coding)[..], &slice].concat()).expect("a picture");
                assert_eq!((picture.width, picture.height, picture.fps), (720, 576, Some((25, 1))));
                assert_eq!(picture.interlaced, interlaced, "{coding:02X?}");
            }
        }
    }
}

//! H.264's parameter sets: `avcC`, and what a sequence parameter set says of the picture.

use crate::bits::{Bits, Bytes};
use crate::nal::{START_CODE, unescape, unescaped};
use crate::order::Count;
use crate::picture::{Picture, aspect_ratio};
use crate::{Color, VideoCodec};

/// Reads an `AVCDecoderConfigurationRecord`: the bytes of each unit's length, and the parameter
/// sets with start codes.
pub(crate) fn config(data: &[u8]) -> Option<(usize, Vec<u8>)> {
    let mut bytes = Bytes::new(data);
    if bytes.u8()? != 1 {
        return None;
    }
    bytes.skip(3)?;
    let length_size = usize::from(bytes.u8()? & 3) + 1;
    let mut header = Vec::new();
    let sequences = bytes.u8()? & 0x1F;
    for round in 0..2 {
        // Some muxers leave the picture parameter sets out, for the stream to bring.
        let count = if round == 0 { sequences } else { bytes.u8().unwrap_or(0) };
        for _ in 0..count {
            let Some(len) = bytes.u16() else { break };
            let Some(set) = bytes.take(usize::from(len)) else { break };
            if !set.is_empty() {
                header.extend_from_slice(&START_CODE);
                header.extend_from_slice(set);
            }
        }
    }
    Some((length_size, header))
}

/// Reads a sequence parameter set (with its NAL header).
pub(crate) fn sequence(unit: &[u8]) -> Option<Picture> {
    read_sequence(unit).map(|(picture, _)| picture)
}

/// The same, with how its pictures are counted.
pub(crate) fn read_sequence(unit: &[u8]) -> Option<(Picture, Count)> {
    let unit = unescape(unit.get(1..)?, 4096);
    let mut b = Bits::new(&unit);
    let profile = b.read(8)?;
    b.skip(8)?;
    let level = b.read(8)?;
    b.ue()?;
    let mut chroma = 1;
    let (mut depth, mut separate) = (8, false);
    if matches!(profile, 100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134 | 135) {
        chroma = b.ue()?;
        if chroma > 3 {
            return None;
        }
        if chroma == 3 {
            separate = b.flag()?;
        }
        depth = b.ue()?.checked_add(8)?;
        b.ue()?;
        b.flag()?;
        if b.flag()? {
            for list in 0..if chroma == 3 { 12 } else { 8 } {
                if b.flag()? {
                    scaling_list(&mut b, if list < 6 { 16 } else { 64 })?;
                }
            }
        }
    }
    let mut count = Count { number: b.ue()?.min(12) as usize + 4, planes: separate, ..Count::default() };
    match b.ue()? {
        0 => count.bits = Some(b.ue()?.min(12) as usize + 4),
        1 => {
            b.flag()?;
            b.se()?;
            b.se()?;
            for _ in 0..b.ue()?.min(255) {
                b.se()?;
            }
        }
        _ => {}
    }
    b.ue()?;
    b.flag()?;
    let width = b.ue()?.checked_add(1)?.checked_mul(16)?;
    let map_height = b.ue()?.checked_add(1)?.checked_mul(16)?;
    let frames_only = b.flag()?;
    count.fields = !frames_only;
    if !frames_only {
        b.flag()?;
    }
    let height = map_height.checked_mul(if frames_only { 1 } else { 2 })?;
    b.flag()?;
    let (mut crop_x, mut crop_y) = (0, 0);
    if b.flag()? {
        let (left, right, top, bottom) = (b.ue()?, b.ue()?, b.ue()?, b.ue()?);
        let sampled = !separate;
        let unit_x = if sampled && matches!(chroma, 1 | 2) { 2 } else { 1 };
        let unit_y = if sampled && chroma == 1 { 2 } else { 1 } * if frames_only { 1 } else { 2 };
        crop_x = left.checked_add(right)?.checked_mul(unit_x)?;
        crop_y = top.checked_add(bottom)?.checked_mul(unit_y)?;
    }
    let mut picture = Picture {
        codec: VideoCodec::H264,
        width: width.checked_sub(crop_x).filter(|w| *w > 0)?,
        height: height.checked_sub(crop_y).filter(|h| *h > 0)?,
        par: None,
        fps: None,
        interlaced: !frames_only,
        bit_depth: depth.min(16) as u8,
        profile: Some(profile),
        level: Some(level),
        color: Color::default(),
    };
    if b.flag() == Some(true) {
        // What the usability information says before it is cut short still counts.
        let _ = usability(&mut b, &mut picture);
    }
    Some((picture, count))
}

fn scaling_list(b: &mut Bits, size: usize) -> Option<()> {
    let (mut last, mut next) = (8i32, 8i32);
    for _ in 0..size {
        if next != 0 {
            next = last.wrapping_add(b.se()?).rem_euclid(256);
        }
        if next != 0 {
            last = next;
        }
    }
    Some(())
}

fn usability(b: &mut Bits, picture: &mut Picture) -> Option<()> {
    if b.flag()? {
        picture.par = aspect_ratio(b)?;
    }
    if b.flag()? {
        b.flag()?;
    }
    if b.flag()? {
        picture.color = signal(b)?;
    }
    if b.flag()? {
        b.ue()?;
        b.ue()?;
    }
    if b.flag()? {
        let (ticks, scale) = (b.read(32)?, b.read(32)?);
        picture.fps = Some((scale, ticks.checked_mul(2)?)).filter(|(scale, ticks)| *scale > 0 && *ticks > 0);
    }
    Some(())
}

/// The video signal type, H.264's and HEVC's alike.
pub(crate) fn signal(b: &mut Bits) -> Option<Color> {
    b.skip(3)?;
    let mut color = Color { full_range: b.flag()?, ..Color::default() };
    if b.flag()? {
        color.primaries = b.read(8)? as u8;
        color.transfer = b.read(8)? as u8;
        color.matrix = b.read(8)? as u8;
    }
    Some(color)
}

/// Whether a slice starts a picture: its first macroblock is the picture's first.
pub(crate) fn starts_picture(unit: &[u8]) -> bool {
    // `first_mb_in_slice` is an Exp-Golomb 0, a single set bit.
    unit.get(1).is_some_and(|b| b & 0x80 != 0)
}

/// Whether a slice is intra coded throughout (I or SI), as far as its header says.
pub(crate) fn intra_slice(unit: &[u8]) -> bool {
    let head = unescaped::<16>(unit.get(1..).unwrap_or_default());
    let mut b = Bits::new(&head);
    b.ue().and_then(|_| b.ue()).is_some_and(|kind| matches!(kind, 2 | 4 | 7 | 9))
}

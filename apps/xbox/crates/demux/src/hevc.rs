//! HEVC's parameter sets: `hvcC`, and what a sequence parameter set says of the picture.

use crate::avc::signal;
use crate::bits::{Bits, Bytes};
use crate::nal::{START_CODE, unescape};
use crate::order::Count;
use crate::picture::{Picture, aspect_ratio};
use crate::{Color, VideoCodec};

/// Reads an `HEVCDecoderConfigurationRecord`: the bytes of each unit's length, and the parameter
/// sets (and any messages kept with them) with start codes.
pub(crate) fn config(data: &[u8]) -> Option<(usize, Vec<u8>)> {
    let mut bytes = Bytes::new(data);
    // Some files say version 0.
    if bytes.u8()? > 1 {
        return None;
    }
    bytes.skip(20)?;
    let length_size = usize::from(bytes.u8()? & 3) + 1;
    let mut sets: Vec<(u8, &[u8])> = Vec::new();
    for _ in 0..bytes.u8()? {
        let Some(kind) = bytes.u8() else { break };
        let count = bytes.u16().unwrap_or(0);
        for _ in 0..count {
            let Some(len) = bytes.u16() else { break };
            let Some(unit) = bytes.take(usize::from(len)) else { break };
            // An enhancement layer's sets are no use to a decoder of the base layer.
            if unit.len() > 2 && (unit[0] & 1) << 5 | unit[1] >> 3 == 0 {
                sets.push((kind & 0x3F, unit));
            }
        }
    }
    // Video, sequence and picture sets in the order a decoder needs them, then the messages.
    let order = |kind: u8| [32, 33, 34, 39].iter().position(|k| *k == kind);
    sets.retain(|(kind, _)| order(*kind).is_some());
    sets.sort_by_key(|(kind, _)| order(*kind));
    let mut header = Vec::new();
    for (_, unit) in sets {
        header.extend_from_slice(&START_CODE);
        header.extend_from_slice(unit);
    }
    Some((length_size, header))
}

struct Tier {
    profile: u32,
    level: u32,
    progressive: bool,
    interlaced: bool,
}

fn profile_tier_level(b: &mut Bits, sub_layers: u32) -> Option<Tier> {
    b.skip(3)?;
    let mut profile = b.read(5)?;
    let compatible = b.read(32)?;
    let (progressive, interlaced) = (b.flag()?, b.flag()?);
    b.skip(46)?;
    let level = b.read(8)?;
    if profile == 0 {
        // Said only by the profiles it is compatible with.
        profile = (1..=4).find(|p| compatible >> (31 - p) & 1 == 1).unwrap_or(0);
    }
    let mut present = Vec::new();
    for _ in 0..sub_layers {
        present.push((b.flag()?, b.flag()?));
    }
    if sub_layers > 0 {
        b.skip(2 * (8 - sub_layers as usize))?;
    }
    for (tier, level) in present {
        b.skip(if tier { 88 } else { 0 } + if level { 8 } else { 0 })?;
    }
    Some(Tier { profile, level, progressive, interlaced })
}

/// Reads a sequence parameter set (with its NAL header).
pub(crate) fn sequence(unit: &[u8]) -> Option<Picture> {
    read_sequence(unit).map(|(picture, _)| picture)
}

/// The same, with how its pictures are counted.
pub(crate) fn read_sequence(unit: &[u8]) -> Option<(Picture, Count)> {
    let unit = unescape(unit.get(2..)?, 4096);
    let mut b = Bits::new(&unit);
    b.skip(4)?;
    let sub_layers = b.read(3)?;
    b.flag()?;
    let tier = profile_tier_level(&mut b, sub_layers.min(6))?;
    b.ue()?;
    let chroma = b.ue()?;
    let separate = chroma == 3 && b.flag()?;
    let (mut width, mut height) = (b.ue()?, b.ue()?);
    if chroma > 3 || width > 1 << 16 || height > 1 << 16 {
        return None;
    }
    if b.flag()? {
        let (left, right, top, bottom) = (b.ue()?, b.ue()?, b.ue()?, b.ue()?);
        let unit_x = if !separate && matches!(chroma, 1 | 2) { 2 } else { 1 };
        let unit_y = if !separate && chroma == 1 { 2 } else { 1 };
        width = width.checked_sub(left.checked_add(right)?.checked_mul(unit_x)?)?;
        height = height.checked_sub(top.checked_add(bottom)?.checked_mul(unit_y)?)?;
    }
    if width == 0 || height == 0 {
        return None;
    }
    let depth = b.ue()?.checked_add(8)?;
    let mut picture = Picture {
        codec: VideoCodec::Hevc,
        width,
        height,
        par: None,
        fps: None,
        interlaced: tier.interlaced && !tier.progressive,
        bit_depth: depth.min(16) as u8,
        profile: Some(tier.profile).filter(|p| *p > 0),
        level: Some(tier.level),
        color: Color::default(),
    };
    // What comes before the usability information only has to be passed over; a set cut short
    // still said its size.
    b.ue();
    let bits = b.ue().map(|bits| bits as usize + 4).filter(|bits| *bits <= 16);
    if let Some(bits) = bits {
        let _ = usability(&mut b, sub_layers, chroma, bits, &mut picture);
    }
    Some((picture, Count { bits, planes: separate, ..Count::default() }))
}

fn usability(b: &mut Bits, sub_layers: u32, chroma: u32, order_bits: usize, picture: &mut Picture) -> Option<()> {
    let all = b.flag()?;
    for _ in if all { 0 } else { sub_layers }..=sub_layers {
        for _ in 0..3 {
            b.ue()?;
        }
    }
    for _ in 0..6 {
        b.ue()?;
    }
    if b.flag()? && b.flag()? {
        scaling_lists(b, chroma)?;
    }
    b.skip(2)?;
    if b.flag()? {
        b.skip(8)?;
        b.ue()?;
        b.ue()?;
        b.flag()?;
    }
    let sets = b.ue()?;
    if sets > 64 {
        return None;
    }
    let mut pictures = 0;
    for set in 0..sets {
        pictures = reference_set(b, set, pictures)?;
    }
    if b.flag()? {
        for _ in 0..b.ue()?.min(32) {
            b.skip(order_bits + 1)?;
        }
    }
    b.skip(2)?;
    if !b.flag()? {
        return Some(());
    }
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
    b.flag()?;
    let fields = b.flag()?;
    picture.interlaced |= fields;
    b.flag()?;
    if b.flag()? {
        for _ in 0..4 {
            b.ue()?;
        }
    }
    if b.flag()? {
        let (ticks, scale) = (b.read(32)?, b.read(32)?);
        // A tick is a picture's, so a field's in a stream of fields.
        let ticks = ticks.checked_mul(if fields { 2 } else { 1 })?;
        picture.fps = Some((scale, ticks)).filter(|(scale, ticks)| *scale > 0 && *ticks > 0);
    }
    Some(())
}

fn scaling_lists(b: &mut Bits, chroma: u32) -> Option<()> {
    for size in 0..4u32 {
        let step = if size == 3 && chroma != 3 { 3 } else { 1 };
        for _ in (0..6).step_by(step) {
            if !b.flag()? {
                b.ue()?;
                continue;
            }
            if size > 1 {
                b.se()?;
            }
            for _ in 0..64.min(1u32 << (4 + 2 * size)) {
                b.se()?;
            }
        }
    }
    Some(())
}

/// Passes over a short-term reference picture set; says how many pictures it holds, which the
/// next one may count on.
fn reference_set(b: &mut Bits, index: u32, before: u32) -> Option<u32> {
    if index > 0 && b.flag()? {
        b.flag()?;
        b.ue()?;
        let mut pictures = 0;
        for _ in 0..=before {
            let used = b.flag()?;
            if used || b.flag()? {
                pictures += 1;
            }
        }
        return Some(pictures);
    }
    let (negative, positive) = (b.ue()?, b.ue()?);
    if negative > 16 || positive > 16 {
        return None;
    }
    for _ in 0..negative + positive {
        b.ue()?;
        b.flag()?;
    }
    Some(negative + positive)
}

/// Whether a slice starts a picture.
pub(crate) fn starts_picture(unit: &[u8]) -> bool {
    unit.get(2).is_some_and(|b| b & 0x80 != 0)
}

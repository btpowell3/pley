//! The upper layer of the two-layer stream as the second view of a film in 3D (multiview HEVC, clause
//! G), which FFmpeg decodes: it has the same parameter sets, references between layers and slice
//! headers. The lower layer becomes a picture of the same size.

use super::check::{Checker, Seen};
use super::parse::{self, Bits, Slice};
use super::single::{self, Out, append};

/// What layer 0's parameters are numbered from, after those of the upper layer.
const FROM: u64 = 32;

/// Video parameters: two views of the same size, the second predicted from the first.
fn video(checker: &Checker) -> Vec<u8> {
    let vps = checker.vps.as_ref().unwrap();
    let profile = |out: &mut Out, profile: usize| {
        out.u(8, 0b0010_0000 | profile as u64);
        out.u(32, 0x8000_0000 >> profile);
        out.u(4, 0b1001);
        out.u(44, 0);
        out.u(8, 180);
    };
    let mut out = Out::default();
    out.u(4, 0);
    out.u(2, 0b11);
    out.u(6, 1);
    out.u(3, 0);
    out.u(1, 1);
    out.u(16, 0xFFFF);
    profile(&mut out, 2);
    out.u(1, 1);
    out.ue(vps.buffers[1] - 1);
    out.ue(0);
    out.ue(0);
    out.u(6, 1);
    out.ue(1);
    out.u(2, 0b11);
    out.u(1, 0);
    out.u(1, 1);
    while out.bits.len() % 8 != 0 {
        out.u(1, 1);
    }
    out.u(8, 180);
    out.u(1, 0);
    // The second of the sixteen kinds of layers: views.
    out.u(16, 0x8000 >> 1);
    out.u(3, 0);
    out.u(1, 0);
    out.u(1, 1);
    // The views' ids.
    out.u(4, 1);
    out.u(2, 0b01);
    out.u(1, 1);
    out.u(3, 0);
    out.ue(2);
    out.u(1, 1);
    profile(&mut out, 6);
    // Every layer is output.
    out.ue(0);
    out.u(2, 0);
    out.u(2, 1);
    out.u(2, 2);
    // One size for both.
    out.ue(0);
    out.u(16, vps.sizes[1].0);
    out.u(16, vps.sizes[1].1);
    out.u(1, 1);
    out.u(2, 1);
    out.u(4, 2);
    out.u(4, 2);
    out.u(1, 0);
    out.u(1, 1);
    out.u(1, 0);
    out.u(1, 0);
    out.ue(vps.buffers[1] - 1);
    out.ue(vps.buffers[1] - 1);
    out.ue(0);
    out.ue(0);
    out.ue(0);
    out.u(1, 1);
    out.u(2, 0);
    out.ue(0);
    out.u(1, 0);
    out.u(1, 0);
    parse::unit(32, 0, &out.end())
}

/// A slice header with the parameters of layer 0.
fn renumbered(payload: &[u8], slice: &Slice) -> Out {
    let mut out = Out::default();
    out.copy(payload, 0, slice.at.pps.0);
    out.ue(slice.pps + FROM);
    out
}

/// The film's picture in layer 0.
fn lower_slice(unit: &[u8], slice: &Slice) -> Vec<u8> {
    let single = single::single_slice(unit, slice, None);
    let (payload, places) = parse::payload(&single[..single.len().min(8192)]);
    let mut b = Bits { data: &payload, at: slice.at.pps.0 };
    b.ue();
    let mut out = renumbered(&payload, slice);
    // The header ends where the data that follows is the same as before.
    let data = places.iter().position(|place| single.len() - place == unit.len() - slice.data).unwrap();
    let mut end = 8 * data - 1;
    while !(Bits { data: &payload, at: end }).flag() {
        end -= 1;
    }
    out.copy(&payload, b.at, end);
    let mut renumbered = parse::unit(slice.kind, 0, &out.end());
    renumbered.extend(&unit[slice.data..]);
    renumbered
}

/// A copy, in layer 0, of the picture at a distance: the slice data of the made picture of the upper
/// layer, whose blocks all take the one motion there is, none.
fn copy(unit: &[u8], slice: &Slice, distance: i64, checker: &Checker) -> Vec<u8> {
    let (payload, _) = parse::payload(&unit[..unit.len().min(8192)]);
    let sps = checker.sps[1].as_ref().unwrap();
    let mut out = renumbered(&payload, slice);
    out.copy(&payload, slice.at.pps.1, slice.at.output);
    out.u(1, 1);
    out.copy(&payload, slice.at.order, slice.at.references);
    out.u(1, 0);
    let references: Vec<_> = slice.references.iter().map(|(delta, _)| (*delta, *delta == distance)).collect();
    single::write_references(&mut out, &references);
    if sps.motion {
        out.u(1, 0);
    }
    if sps.offset_filter {
        out.u(2, 0);
    }
    out.u(1, 0);
    out.u(1, 0);
    // Weights of a half each.
    out.ue(6);
    out.se(0);
    out.u(4, 0);
    out.ue(4);
    out.se(0);
    let mut copy = parse::unit(1, 0, &out.end());
    copy.extend(&unit[slice.data..]);
    copy
}

/// Appends a unit of the two-layer stream to one of two views. The upper layer's units stay as they
/// are. The lower layer has the upper one's film picture too and, beside a made one, a copy of the
/// picture at `distance`.
pub fn append_views(stream: &mut Vec<u8>, data: &[u8], seen: &Seen, distance: Option<i64>, checker: &Checker) {
    let units = parse::split(data);
    let upper = |unit: &&&[u8]| parse::layer(unit) == 1;
    append(stream, units[units.iter().position(|unit| parse::kind(unit) == 35).unwrap()]);
    for unit in &units {
        match parse::kind(unit) {
            32 => append(stream, &video(checker)),
            33 if parse::layer(unit) == 1 => {
                append(stream, &single::upper_sequence(unit, 0, checker));
                append(stream, unit);
            }
            34 if parse::layer(unit) == 1 => {
                let (payload, _) = parse::payload(unit);
                let mut b = Bits { data: &payload, at: 0 };
                let mut out = Out::default();
                out.ue(b.ue() + FROM);
                out.ue(b.ue() - 1);
                let last = payload.iter().rposition(|byte| *byte != 0).unwrap();
                let end = 8 * last + 7 - payload[last].trailing_zeros() as usize;
                out.copy(&payload, b.at, end);
                append(stream, &parse::unit(34, 0, &out.end()));
                append(stream, unit);
            }
            _ => {}
        }
    }
    let slices = &seen.slices[1];
    for (slice, place) in slices {
        let unit = &data[place.clone()];
        append(stream, &distance.map_or_else(|| lower_slice(unit, slice), |by| copy(unit, slice, by, checker)));
    }
    units.iter().filter(upper).filter(|unit| parse::kind(unit) < 32).for_each(|unit| append(stream, unit));
}

//! Streams of one layer made of the two-layer stream's parts, for decoders that know no more: the same
//! slice data, behind headers with only the fields a single layer has.

use super::check::{Checker, Seen};
use super::parse::{self, Bits, Slice};

/// Writes bits.
#[derive(Default)]
pub struct Out {
    pub bits: Vec<bool>,
}

impl Out {
    pub fn u(&mut self, count: usize, value: u64) {
        self.bits.extend((0..count).rev().map(|bit| value >> bit & 1 == 1));
    }

    pub fn ue(&mut self, value: u64) {
        let length = (value + 1).ilog2() as usize;
        self.u(length, 0);
        self.u(length + 1, value + 1);
    }

    pub fn se(&mut self, value: i64) {
        self.ue(if value > 0 { 2 * value - 1 } else { -2 * value } as u64);
    }

    /// The bits of a payload from one place to another.
    pub fn copy(&mut self, payload: &[u8], from: usize, to: usize) {
        let mut b = Bits { data: payload, at: from };
        self.bits.extend((from..to).map(|_| b.flag()));
    }

    /// Ends with a one bit and zeros.
    pub fn end(mut self) -> Vec<u8> {
        self.bits.push(true);
        self.bits.resize(self.bits.len().div_ceil(8) * 8, false);
        self.bits.chunks(8).map(|byte| byte.iter().fold(0, |sum, bit| sum << 1 | u8::from(*bit))).collect()
    }
}

/// `st_ref_pic_set` in a sequence without any.
pub fn write_references(out: &mut Out, references: &[(i64, bool)]) {
    let after = references.iter().filter(|(delta, _)| *delta > 0).count();
    out.ue((references.len() - after) as u64);
    out.ue(after as u64);
    let mut last = 0i64;
    for (delta, used) in references {
        if last.signum() != delta.signum() {
            last = 0;
        }
        out.ue((delta.abs() - last.abs() - 1) as u64);
        out.u(1, u64::from(*used));
        last = *delta;
    }
}

pub fn append(stream: &mut Vec<u8>, unit: &[u8]) {
    stream.extend([0, 0, 0, 1]);
    stream.extend(unit);
}

/// The video parameters of a stream of one layer.
pub fn video() -> Vec<u8> {
    let mut out = Out::default();
    out.u(4, 0);
    out.u(2, 0b11);
    out.u(6, 0);
    out.u(3, 0);
    out.u(1, 1);
    out.u(16, 0xFFFF);
    write_profile(&mut out);
    out.u(1, 1);
    out.ue(7);
    out.ue(0);
    out.ue(0);
    out.u(6, 0);
    out.ue(0);
    out.u(2, 0);
    parse::unit(32, 0, &out.end())
}

/// Main 10, level 6.
pub fn write_profile(out: &mut Out) {
    out.u(8, 0b0010_0010);
    out.u(32, 0x2000_0000);
    out.u(4, 0b1001);
    out.u(44, 0);
    out.u(8, 180);
}

/// The upper layer's sequence parameters as a single layer's.
pub fn upper_sequence(unit: &[u8], id: u64, checker: &Checker) -> Vec<u8> {
    let (payload, _) = parse::payload(unit);
    let sps = parse::sps(unit);
    let vps = checker.vps.as_ref().unwrap();
    let mut out = Out::default();
    out.u(4, 0);
    out.u(3, 0);
    out.u(1, 1);
    write_profile(&mut out);
    out.ue(id);
    out.ue(1);
    out.ue(vps.sizes[1].0);
    out.ue(vps.sizes[1].1);
    out.u(1, 0);
    out.ue(2);
    out.ue(2);
    out.ue(sps.order_bits as u64 - 4);
    out.u(1, 1);
    out.ue(vps.buffers[1] - 1);
    out.ue(0);
    out.ue(0);
    out.copy(&payload, sps.at.0, sps.at.1);
    out.u(1, 0);
    parse::unit(33, 0, &out.end())
}

/// A slice in a single layer: shown, and without the fields of an upper layer. With `other`, the
/// distance of another of its pictures, that one takes the lower layer's place.
pub fn single_slice(unit: &[u8], slice: &Slice, other: Option<i64>) -> Vec<u8> {
    let (payload, _) = parse::payload(&unit[..unit.len().min(8192)]);
    let at = slice.at;
    let mut out = Out::default();
    if slice.dependent {
        out.copy(&payload, 0, at.end);
    } else {
        out.copy(&payload, 0, at.output);
        out.u(1, 1);
        if !matches!(slice.kind, 19 | 20) {
            out.copy(&payload, at.order, at.references);
            // Not one of the sequence's sets.
            out.u(1, 0);
            let used = |(delta, used): &(i64, bool)| (*delta, *used || Some(*delta) == other);
            write_references(&mut out, &slice.references.iter().map(used).collect::<Vec<_>>());
            out.copy(&payload, at.after_references, at.from_lower);
        }
        out.copy(&payload, at.from_lower + usize::from(slice.layer > 0), at.end);
    }
    let mut single = parse::unit(slice.kind, 0, &out.end());
    single.extend(&unit[slice.data..]);
    single
}

/// Appends a unit's parameter sets and its slices of one layer to a stream of that layer alone.
pub fn append_layer(stream: &mut Vec<u8>, data: &[u8], seen: &Seen, layer: u8, checker: &Checker, other: Option<i64>) {
    let mut slices = seen.slices[layer as usize].iter();
    for unit in parse::split(data) {
        match (parse::kind(unit), parse::layer(unit)) {
            (35, _) => append(stream, unit),
            (32, _) => append(stream, &video()),
            (33, own) if own == layer && layer == 1 => append(stream, &upper_sequence(unit, 1, checker)),
            (33 | 34, own) if own == layer => {
                let mut single = unit.to_vec();
                single[1] = 1;
                append(stream, &single);
            }
            (0..=31, own) if own == layer => {
                append(stream, &single_slice(unit, &slices.next().unwrap().0, other));
            }
            _ => {}
        }
    }
}

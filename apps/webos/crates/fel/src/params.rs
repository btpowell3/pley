//! Parameter sets: those of the film's two layers read, and the ones of the two-layer stream written
//! (H.265, clause 7.3.2 and annex F).
//!
//! What describes how blocks are coded is copied bit for bit, since the pictures' data stays as it is.
//! What describes the stream around them is written anew.

use crate::bits::{Reader, Writer, unescape};
use crate::cabac::Blocks;
use crate::nal;

/// More bytes than a sequence's or picture's parameters take, scaling lists and tiles included.
const LONGEST: usize = 8 << 10;
/// The bits of the picture order count in every slice header: the most there can be, so that the
/// shown pictures' numbers fit beside the hidden ones'.
pub(crate) const ORDER_BITS: u32 = 16;
/// The id of the one VPS.
const VIDEO_ID: u32 = 0;
/// Level 6, times 30: the first whose picture buffer holds more than six 4K pictures.
const LEVEL: u32 = 180;

/// Why a stream can't be made into two layers.
pub(crate) type Refused = &'static str;

/// Bits kept from a parameter set, to be written into another.
#[derive(Clone, Debug, Default, PartialEq)]
struct Kept {
    bytes: Vec<u8>,
    bits: usize,
}

impl Kept {
    /// From `start` to where `reader` is.
    fn new(payload: &[u8], start: usize, reader: &Reader) -> Option<Self> {
        let bits = reader.position().checked_sub(start)?;
        let mut from = Reader::new(payload);
        from.skip(start)?;
        let mut w = Writer::with_capacity(bits / 8 + 1);
        w.copy(&mut from, bits)?;
        Some(Self { bytes: w.into_bytes(), bits })
    }

    fn write(&self, w: &mut Writer) {
        // Never short: `bits` is what was written.
        let _ = w.copy(&mut Reader::new(&self.bytes), self.bits);
    }
}

/// The pictures a picture may refer to, or that later ones will: how far each is in output order, and
/// whether this picture uses it. Those before it first, then those after it, the nearest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct References {
    pub before: Vec<(i32, bool)>,
    pub after: Vec<(i32, bool)>,
}

/// More references than the standard allows a picture.
const MOST_REFERENCES: usize = 16;

impl References {
    pub fn iter(&self) -> impl Iterator<Item = (i32, bool)> + '_ {
        self.before.iter().chain(&self.after).copied()
    }

    /// How many pictures this one uses.
    pub fn used(&self) -> u32 {
        self.iter().filter(|(_, used)| *used).count() as u32
    }

    /// Reads `st_ref_pic_set`, the one after `known` in the sequence's list, or a slice's own.
    pub fn read(r: &mut Reader, known: &[Self], in_slice: bool) -> Option<Self> {
        if !known.is_empty() && r.flag()? {
            return Self::read_from_another(r, known, in_slice);
        }
        let before = r.ue_up_to(MOST_REFERENCES as u32)?;
        let after = r.ue_up_to(MOST_REFERENCES as u32)?;
        let mut side = |count: u32, sign: i32| {
            let mut distance = 0;
            (0..count)
                .map(|_| {
                    distance += r.ue_up_to(0x7FFF)? as i32 + 1;
                    Some((sign * distance, r.flag()?))
                })
                .collect::<Option<Vec<_>>>()
        };
        Self { before: side(before, -1)?, after: side(after, 1)? }.checked()
    }

    /// A set given by its difference from one of the sequence's.
    fn read_from_another(r: &mut Reader, known: &[Self], in_slice: bool) -> Option<Self> {
        let back = if in_slice { r.ue_up_to(known.len() as u32 - 1)? as usize + 1 } else { 1 };
        let other = &known[known.len() - back];
        let negative = r.flag()?;
        let distance = r.ue_up_to(0x7FFF)? as i32 + 1;
        let shift = if negative { -distance } else { distance };
        // Whether each of the other's pictures is used by this one, and else whether it is kept. The
        // last pair is for the other picture itself.
        let mut flags = Vec::with_capacity(other.before.len() + other.after.len() + 1);
        for _ in 0..=other.before.len() + other.after.len() {
            let used = r.flag()?;
            flags.push((used, used || r.flag()?));
        }
        let own = flags[flags.len() - 1];
        let (before, after) = (other.before.len(), other.after.len());
        let mut moved = Vec::with_capacity(flags.len());
        moved.extend(other.iter().zip(&flags).map(|((delta, _), flag)| (delta + shift, *flag)));
        moved.push((shift, own));
        debug_assert_eq!(moved.len(), before + after + 1);
        let side = |sign: i32| {
            let mut side: Vec<(i32, bool)> =
                moved.iter().filter(|(d, (_, kept))| d * sign > 0 && *kept).map(|(d, (used, _))| (*d, *used)).collect();
            side.sort_by_key(|(d, _)| d.abs());
            side
        };
        Self { before: side(-1), after: side(1) }.checked()
    }

    fn checked(self) -> Option<Self> {
        let rising = |side: &[(i32, bool)]| side.windows(2).all(|pair| pair[0].0.abs() < pair[1].0.abs());
        let near = self.iter().all(|(delta, _)| delta.abs() <= 0x8000);
        let few = self.before.len() + self.after.len() <= MOST_REFERENCES;
        (few && near && rising(&self.before) && rising(&self.after)).then_some(self)
    }

    /// Adds a picture that this one doesn't use but later ones need. One that is there already stays.
    pub fn keep(&mut self, delta: i32) {
        let side = if delta < 0 { &mut self.before } else { &mut self.after };
        if let Err(place) = side.binary_search_by_key(&delta.abs(), |(d, _)| d.abs()) {
            side.insert(place, (delta, false));
        }
    }

    /// Marks a picture as used, adding it when it isn't there.
    pub fn refer(&mut self, delta: i32) {
        self.keep(delta);
        for entry in self.before.iter_mut().chain(&mut self.after) {
            entry.1 |= entry.0 == delta;
        }
    }

    /// As a slice's own set, in a sequence that lists none.
    pub fn write(&self, w: &mut Writer) {
        w.ue(self.before.len() as u32);
        w.ue(self.after.len() as u32);
        for side in [&self.before, &self.after] {
            let mut last = 0;
            for (delta, used) in side {
                w.ue((delta.abs() - last - 1) as u32);
                w.flag(*used);
                last = delta.abs();
            }
        }
    }
}

/// A sequence's parameters.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Sequence {
    pub id: u32,
    /// How many temporal sub-layers the film has: lower ones do without higher ones.
    pub sub_layers: u32,
    pub width: u32,
    pub height: u32,
    /// What is cut off at the left, right, top and bottom, in chroma samples.
    pub window: [u32; 4],
    pub order_bits: u32,
    /// The pictures a decoder needs to hold, the current one included.
    pub buffers: u32,
    /// The most pictures that come before one they are shown after.
    pub reorder: u32,
    pub blocks: Blocks,
    pub offset_filter: bool,
    pub sets: Vec<References>,
    pub motion_from_before: bool,
    /// From the smallest coding block's size to the transform hierarchy's depths.
    sizes: Kept,
    /// The scaling lists after the flag that says there are some.
    scaling: Option<Kept>,
    /// From asymmetric partitions to plain samples.
    tools: Kept,
    strong_smoothing: bool,
    /// The picture's colors: the video signal type, and where chroma samples are.
    signal: Kept,
    chroma_place: Kept,
}

/// A picture's parameters.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub id: u32,
    pub sequence: u32,
    pub dependent_slices: bool,
    pub output_flag: bool,
    pub extra_bits: u32,
    pub cabac_init: bool,
    pub references: [u32; 2],
    pub chroma_offsets: bool,
    pub weighted: bool,
    pub weighted_both: bool,
    pub entry_points: bool,
    pub filter_across: bool,
    pub deblocking_override: bool,
    pub deblocking_off: bool,
    pub reorders_lists: bool,
    pub header_extension: bool,
    /// From sign data hiding to the merge level: everything between the bits about slice headers.
    body: Kept,
}

/// The payload of a parameter set of the given type.
fn payload(unit: &[u8], kind: u8) -> Option<Vec<u8>> {
    if nal::kind(unit)? != kind {
        return None;
    }
    let mut payload = Vec::with_capacity(unit.len().min(LONGEST));
    unescape(unit.get(2..)?, LONGEST, &mut payload);
    Some(payload)
}

/// Skips the profile, tier and level, and those of the lower sub-layers.
fn skip_profile(r: &mut Reader, sub_layers: u32) -> Option<()> {
    r.skip(88 + 8)?;
    let mut present = Vec::with_capacity(8);
    if sub_layers > 1 {
        for _ in 1..sub_layers {
            present.push((r.flag()?, r.flag()?));
        }
        r.skip(2 * (9 - sub_layers as usize))?;
    }
    for (profile, level) in present {
        r.skip(if profile { 88 } else { 0 } + if level { 8 } else { 0 })?;
    }
    Some(())
}

fn skip_scaling_lists(r: &mut Reader) -> Option<()> {
    for size in 0..4 {
        for _ in 0..if size == 3 { 2 } else { 6 } {
            if !r.flag()? {
                r.ue()?;
                continue;
            }
            if size > 1 {
                r.se()?;
            }
            for _ in 0..64.min(1 << (4 + 2 * size)) {
                r.se()?;
            }
        }
    }
    Some(())
}

impl Sequence {
    pub fn id_of(unit: &[u8]) -> Option<u32> {
        let payload = payload(unit, nal::SPS)?;
        let mut r = Reader::new(&payload);
        r.skip(4)?;
        let sub_layers = r.bits(3).filter(|count| *count <= 6)? + 1;
        r.skip(1)?;
        skip_profile(&mut r, sub_layers)?;
        r.ue_up_to(15)
    }

    /// Reads an SPS. `None` when it is damaged, and the error says what isn't supported.
    pub fn read(unit: &[u8]) -> Option<Result<Self, Refused>> {
        let payload = &payload(unit, nal::SPS)?;
        let mut r = Reader::new(payload);
        r.skip(4)?;
        let sub_layers = r.bits(3).filter(|count| *count <= 6)? + 1;
        r.skip(1)?;
        skip_profile(&mut r, sub_layers)?;
        let id = r.ue_up_to(15)?;
        if r.ue_up_to(3)? != 1 {
            return Some(Err("chroma that isn't 4:2:0"));
        }
        let (width, height) = (r.ue_up_to(8192)?, r.ue_up_to(4320)?);
        let mut window = [0; 4];
        if r.flag()? {
            for edge in &mut window {
                *edge = r.ue_up_to(4096)?;
            }
        }
        if (r.ue_up_to(8)?, r.ue_up_to(8)?) != (2, 2) {
            return Some(Err("samples that aren't 10 bits"));
        }
        let order_bits = r.ue_up_to(12)? + 4;
        let (mut buffers, mut reorder) = (0, 0);
        for _ in 0..if r.flag()? { sub_layers } else { 1 } {
            // The last is the highest sub-layer's: the whole stream's.
            buffers = r.ue_up_to(15)? + 1;
            reorder = r.ue_up_to(15)?;
            r.ue()?;
        }
        let start = r.position();
        let least_coding = r.ue_up_to(3)? + 3;
        let tree = least_coding + r.ue_up_to(3)?;
        let least_transform = r.ue_up_to(3)? + 2;
        let most_transform = least_transform + r.ue_up_to(3)?;
        r.ue_up_to(4)?;
        let intra_splits = r.ue_up_to(4)?;
        let sizes = Kept::new(payload, start, &r)?;
        let whole = |size: u32| size > 0 && size.is_multiple_of(1 << least_coding);
        let sound = (4..=6).contains(&tree) && most_transform <= 5.min(tree) && least_transform < least_coding;
        if !(sound && whole(width) && whole(height)) {
            return None;
        }
        let start = r.position() + 1;
        let scaling = if r.flag()? {
            if r.flag()? {
                skip_scaling_lists(&mut r)?;
            }
            Some(Kept::new(payload, start, &r)?)
        } else {
            None
        };
        let start = r.position();
        r.skip(1)?;
        let offset_filter = r.flag()?;
        let plain = if r.flag()? {
            r.skip(8)?;
            let least = r.ue_up_to(2)? + 3;
            let most = least + r.ue_up_to(2)?;
            r.skip(1)?;
            Some((least, most))
        } else {
            None
        };
        let tools = Kept::new(payload, start, &r)?;
        let count = r.ue_up_to(64)?;
        let mut sets = Vec::with_capacity(count as usize);
        for _ in 0..count {
            let set = References::read(&mut r, &sets, false)?;
            sets.push(set);
        }
        if r.flag()? {
            return Some(Err("long-term references"));
        }
        let (motion_from_before, strong_smoothing) = (r.flag()?, r.flag()?);
        let (mut signal, mut chroma_place) = (None, None);
        if r.flag()? {
            (signal, chroma_place) = Self::read_usability(payload, &mut r, sub_layers)?;
        }
        if r.flag()? && r.bits(8)? != 0 {
            return Some(Err("extensions of the sequence parameters"));
        }
        // Without a description: "not present".
        let none = || Kept { bytes: vec![0], bits: 1 };
        let blocks = Blocks { width, height, least_coding, tree, least_transform, most_transform, intra_splits, plain };
        Some(Ok(Self {
            id,
            sub_layers,
            width,
            height,
            window,
            order_bits,
            buffers,
            reorder,
            blocks,
            offset_filter,
            sets,
            motion_from_before,
            sizes,
            scaling,
            tools,
            strong_smoothing,
            signal: signal.unwrap_or_else(none),
            chroma_place: chroma_place.unwrap_or_else(none),
        }))
    }

    /// Reads the usability information up to its end, and keeps what it says about colors.
    fn read_usability(payload: &[u8], r: &mut Reader, sub_layers: u32) -> Option<(Option<Kept>, Option<Kept>)> {
        if r.flag()? && r.bits(8)? == 255 {
            r.skip(32)?;
        }
        if r.flag()? {
            r.skip(1)?;
        }
        let start = r.position();
        if r.flag()? {
            r.skip(4)?;
            if r.flag()? {
                r.skip(24)?;
            }
        }
        let signal = Kept::new(payload, start, r)?;
        let start = r.position();
        if r.flag()? {
            r.ue_up_to(5)?;
            r.ue_up_to(5)?;
        }
        let chroma_place = Kept::new(payload, start, r)?;
        r.skip(3)?;
        if r.flag()? {
            for _ in 0..4 {
                r.ue()?;
            }
        }
        if r.flag()? {
            r.skip(64)?;
            if r.flag()? {
                r.ue()?;
            }
            if r.flag()? {
                skip_buffering(r, sub_layers)?;
            }
        }
        if r.flag()? {
            r.skip(3)?;
            for _ in 0..5 {
                r.ue()?;
            }
        }
        Some((Some(signal), Some(chroma_place)))
    }

    /// The size of the picture that shows.
    pub fn shown(&self) -> (u32, u32) {
        let [left, right, top, bottom] = self.window.map(|edge| 2 * edge);
        (self.width.saturating_sub(left + right), self.height.saturating_sub(top + bottom))
    }

    /// The coded picture's size in coding tree blocks, as slice addresses count them.
    pub fn address_bits(&self) -> u32 {
        (self.blocks.trees().max(1) - 1).checked_ilog2().map_or(0, |bits| bits + 1)
    }

    /// Writes the NAL unit for a layer. The upper layer's leaves its size and its buffers to the VPS.
    pub fn write(&self, layer: u8, colors: &Sequence, buffers: u32, rate: (u32, u32)) -> Vec<u8> {
        let mut w = Writer::with_capacity(256);
        w.bits(4, VIDEO_ID);
        if layer == 0 {
            w.bits(3, 0);
            w.flag(true);
            write_profile(&mut w, 2);
        } else {
            // Says that this is a dependent layer's.
            w.bits(3, 7);
        }
        w.ue(layer.into());
        if layer == 0 {
            w.ue(1);
            w.ue(self.width);
            w.ue(self.height);
            self.write_window(&mut w);
            w.ue(2);
            w.ue(2);
        } else {
            w.flag(false);
        }
        w.ue(ORDER_BITS - 4);
        if layer == 0 {
            w.flag(true);
            w.ue(buffers - 1);
            w.ue(0);
            w.ue(0);
        }
        self.sizes.write(&mut w);
        w.flag(self.scaling.is_some());
        if let Some(scaling) = &self.scaling {
            if layer > 0 {
                // The lists are this layer's own.
                w.flag(false);
            }
            scaling.write(&mut w);
        }
        self.tools.write(&mut w);
        // No sets of references: each slice has its own.
        w.ue(0);
        w.flag(false);
        w.flag(self.motion_from_before);
        w.flag(self.strong_smoothing);
        w.flag(true);
        colors.write_usability(&mut w, rate);
        w.flag(layer > 0);
        if layer > 0 {
            // The multilayer extension, which has one flag: motion between views isn't constrained.
            w.bits(8, 0b0100_0000);
            w.flag(false);
        }
        w.stop();
        finish(nal::SPS, layer, &w)
    }

    fn write_window(&self, w: &mut Writer) {
        let there = self.window != [0; 4];
        w.flag(there);
        if there {
            self.window.iter().for_each(|edge| w.ue(*edge));
        }
    }

    fn write_usability(&self, w: &mut Writer, rate: (u32, u32)) {
        w.flag(false);
        w.flag(false);
        self.signal.write(w);
        self.chroma_place.write(w);
        w.bits(3, 0);
        w.flag(false);
        w.flag(true);
        w.bits(32, rate.1);
        w.bits(32, rate.0);
        // The numbers of the pictures aren't in proportion to time, and there is no buffering model.
        w.flag(false);
        w.flag(false);
        w.flag(false);
    }
}

/// The hypothetical decoder's parameters, which the two-layer stream has no use for.
fn skip_buffering(r: &mut Reader, sub_layers: u32) -> Option<()> {
    let (network, video) = (r.flag()?, r.flag()?);
    let mut by_unit = false;
    if network || video {
        by_unit = r.flag()?;
        r.skip(if by_unit { 19 } else { 0 } + 8 + if by_unit { 4 } else { 0 } + 15)?;
    }
    for _ in 0..sub_layers {
        let fixed = r.flag()? || r.flag()?;
        let low_delay = if fixed {
            r.ue()?;
            false
        } else {
            r.flag()?
        };
        let count = if low_delay { 1 } else { r.ue_up_to(31)? + 1 };
        for _ in 0..count * (u32::from(network) + u32::from(video)) {
            for _ in 0..if by_unit { 4 } else { 2 } {
                r.ue()?;
            }
            r.skip(1)?;
        }
    }
    Some(())
}

impl Picture {
    /// Reads a PPS. `None` when it is damaged, and the error says what isn't supported.
    pub fn read(unit: &[u8]) -> Option<Result<Self, Refused>> {
        let payload = &payload(unit, nal::PPS)?;
        let mut r = Reader::new(payload);
        let (id, sequence) = (r.ue_up_to(63)?, r.ue_up_to(15)?);
        let (dependent_slices, output_flag, extra_bits) = (r.flag()?, r.flag()?, r.bits(3)?);
        let start = r.position();
        r.skip(1)?;
        let cabac_init = r.flag()?;
        let references = [r.ue_up_to(14)? + 1, r.ue_up_to(14)? + 1];
        r.se()?;
        r.skip(2)?;
        if r.flag()? {
            r.ue_up_to(3)?;
        }
        r.se()?;
        r.se()?;
        let chroma_offsets = r.flag()?;
        let (weighted, weighted_both) = (r.flag()?, r.flag()?);
        r.skip(1)?;
        let (tiles, wavefronts) = (r.flag()?, r.flag()?);
        if tiles {
            let (columns, rows) = (r.ue_up_to(19)?, r.ue_up_to(21)?);
            if !r.flag()? {
                for _ in 0..columns + rows {
                    r.ue()?;
                }
            }
            r.skip(1)?;
        }
        let filter_across = r.flag()?;
        let (mut deblocking_override, mut deblocking_off) = (false, false);
        if r.flag()? {
            (deblocking_override, deblocking_off) = (r.flag()?, r.flag()?);
            if !deblocking_off {
                r.se()?;
                r.se()?;
            }
        }
        if r.flag()? {
            skip_scaling_lists(&mut r)?;
        }
        let reorders_lists = r.flag()?;
        r.ue_up_to(4)?;
        let body = Kept::new(payload, start, &r)?;
        let header_extension = r.flag()?;
        if r.flag()? && r.bits(8)? != 0 {
            return Some(Err("extensions of the picture parameters"));
        }
        Some(Ok(Self {
            id,
            sequence,
            dependent_slices,
            output_flag,
            extra_bits,
            cabac_init,
            references,
            chroma_offsets,
            weighted,
            weighted_both,
            entry_points: tiles || wavefronts,
            filter_across,
            deblocking_override,
            deblocking_off,
            reorders_lists,
            header_extension,
            body,
        }))
    }

    /// Writes the NAL unit for a layer, under another id. Its slices say whether they are output, and
    /// have neither spare bits nor extensions.
    pub fn write(&self, layer: u8, id: u32) -> Vec<u8> {
        let mut w = Writer::with_capacity(64);
        w.ue(id);
        w.ue(layer.into());
        w.flag(self.dependent_slices);
        w.flag(true);
        w.bits(3, 0);
        self.body.write(&mut w);
        w.flag(false);
        w.flag(false);
        w.stop();
        finish(nal::PPS, layer, &w)
    }
}

/// How the enhancement layer's samples lie on the base layer's, for the decoder that enlarges it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Alignment {
    /// The parts of the two pictures that show, when they aren't all of them.
    pub windows: Option<([u32; 4], [u32; 4])>,
    /// How far down the enlarged picture moves, in sixteenths of an enhancement sample, for luma and
    /// chroma, when that isn't what the standard takes for granted.
    pub down: Option<[u32; 2]>,
}

/// The picture parameters of the pictures the converter adds.
pub(crate) fn write_added(layer: u8, id: u32, alignment: Alignment) -> Vec<u8> {
    let combines = layer > 0;
    let mut w = Writer::with_capacity(32);
    w.ue(id);
    w.ue(layer.into());
    // No dependent slices, an output flag in each header, no spare bits, no sign hiding, one CABAC
    // start.
    w.bits(7, 0b0100000);
    // One reference in each list.
    w.ue(0);
    w.ue(0);
    w.se(0);
    // No constrained intra prediction, transform skipping, quantizer changes.
    w.bits(3, 0);
    w.se(0);
    w.se(0);
    w.flag(false);
    w.flag(false);
    w.flag(combines);
    // No lossless blocks, tiles, wavefronts or filters across slices.
    w.bits(4, 0);
    // Deblocking off, for good.
    w.bits(3, 0b101);
    w.flag(false);
    w.flag(combines);
    w.ue(0);
    w.flag(false);
    let extended = combines && alignment != Alignment::default();
    w.flag(extended);
    if extended {
        // The multilayer extension alone.
        w.bits(8, 0b0100_0000);
        w.bits(2, 0);
        w.ue(1);
        w.bits(6, 0);
        let there = |window: &[u32; 4]| *window != [0; 4];
        let (enhancement, base) = alignment.windows.unwrap_or_default();
        for window in [base, enhancement] {
            w.flag(there(&window));
            if there(&window) {
                let [left, right, top, bottom] = window;
                [left, top, right, bottom].iter().for_each(|edge| w.se(*edge as i32));
            }
        }
        w.flag(alignment.down.is_some());
        if let Some([luma, chroma]) = alignment.down {
            w.ue(0);
            w.ue(luma);
            w.ue(8);
            w.ue(chroma + 8);
        }
        w.flag(false);
    }
    w.stop();
    finish(nal::PPS, layer, &w)
}

/// The general profile and level: 2 for Main 10, 7 for Scalable Main 10.
fn write_profile(w: &mut Writer, profile: u32) {
    // The high tier, since UHD Blu-ray's rates need it.
    w.bits(3, 0b001);
    w.bits(5, profile);
    w.bits(32, 0x8000_0000 >> profile);
    // Progressive frames.
    w.bits(4, 0b1001);
    if profile == 7 {
        // 12, 10, not 8 bits; 4:2:2, 4:2:0, not monochrome; not intra alone, nor one picture; and a
        // bit rate within the lower limits.
        w.bits(9, 0b1_1011_0001);
    } else {
        w.bits(9, 0);
    }
    w.bits(32, 0);
    w.bits(3, 0);
    w.bits(8, LEVEL);
}

/// Writes the VPS: two layers, of which the upper refers to the lower, and only the upper is shown.
/// `buffers` holds how many pictures each needs, and `rate` the frames per second, as a fraction.
pub(crate) fn write_video(base: &Sequence, buffers: [u32; 2], sizes: [(u32, u32); 2], rate: (u32, u32)) -> Vec<u8> {
    let mut w = Writer::with_capacity(128);
    w.bits(4, VIDEO_ID);
    // The lower layer is in this stream.
    w.bits(2, 0b11);
    w.bits(6, 1);
    w.bits(3, 0);
    w.flag(true);
    w.bits(16, 0xFFFF);
    write_profile(&mut w, 2);
    w.flag(true);
    w.ue(buffers[0] - 1);
    w.ue(0);
    w.ue(0);
    // The highest layer id, and one set of layers beside the lower one alone: both.
    w.bits(6, 1);
    w.ue(1);
    w.bits(2, 0b11);
    w.flag(true);
    w.bits(32, rate.1);
    w.bits(32, rate.0);
    w.flag(false);
    w.ue(0);
    w.flag(true);
    while !w.is_aligned() {
        w.flag(true);
    }
    write_video_extension(&mut w, base, buffers, sizes);
    w.flag(false);
    w.stop();
    finish(nal::VPS, 0, &w)
}

fn write_video_extension(w: &mut Writer, base: &Sequence, buffers: [u32; 2], sizes: [(u32, u32); 2]) {
    // The lower layer's level.
    w.bits(8, LEVEL);
    w.flag(false);
    // The layers differ in their spatial scalability id: the third of sixteen kinds, one bit long.
    w.bits(16, 0x8000 >> 2);
    w.bits(3, 0);
    w.flag(false);
    w.bits(1, 1);
    // No view ids.
    w.bits(4, 0);
    // The upper layer refers to the lower.
    w.flag(true);
    // Sub-layers as before, no limits on what the layers refer to, and each slice says whether it
    // refers to the lower layer.
    w.bits(3, 0);
    // Three profiles: the whole stream's, the lower layer's and the upper's, which follows.
    w.ue(2);
    w.flag(true);
    write_profile(w, 7);
    // No more output sets than the sets of layers, and only the highest layer of each is output.
    w.ue(0);
    w.bits(2, 1);
    w.bits(2, 1);
    w.bits(2, 2);
    // The lower layer is never output in the upper's place.
    w.flag(false);
    // Two sizes, one for each layer.
    w.ue(1);
    for (width, height) in sizes {
        w.bits(16, width);
        w.bits(16, height);
        w.flag(true);
        w.bits(2, 1);
        w.bits(4, 2);
        w.bits(4, 2);
        if (width, height) == (base.width, base.height) {
            base.write_window(w);
        } else {
            w.flag(false);
        }
    }
    // Which layer has which size: in order.
    w.flag(false);
    // One layer to refer to at a time, and numbers that need no alignment.
    w.flag(true);
    w.flag(false);
    // The picture buffers of the one set of two layers. No picture waits to be output.
    w.flag(false);
    w.ue(buffers[0] - 1);
    w.ue(buffers[1] - 1);
    w.ue(0);
    w.ue(0);
    // Samples are predicted between the layers, motion isn't.
    w.ue(0);
    w.flag(true);
    w.bits(2, 0);
    w.ue(0);
    w.flag(false);
}

fn finish(kind: u8, layer: u8, w: &Writer) -> Vec<u8> {
    let mut unit = Vec::with_capacity(w.bytes().len() + 8);
    unit.extend(nal::header(kind, layer));
    crate::bits::escape(w.bytes(), &mut unit);
    unit
}

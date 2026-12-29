//! Slice headers: the film's read and written again around their untouched slice data, and those of
//! the pictures the converter adds (H.265, clauses 7.3.6 and F.7.3.6).

use crate::bits::{Reader, Writer, escape, escaped_length, unescape};
use crate::compose::Weights;
use crate::nal;
use crate::params::{ORDER_BITS, Picture, References, Sequence};

/// More bytes than a slice header takes, with an entry point for every row of blocks.
const LONGEST: usize = 4 << 10;

/// What a slice predicts from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Prediction {
    Both,
    One,
    None,
}

/// The header of one of the film's slices.
#[derive(Clone, Debug)]
pub(crate) struct Slice {
    pub kind: u8,
    pub first: bool,
    /// The header is that of the slice before it, but for its address.
    pub dependent: bool,
    pub address: u32,
    pub prediction: Prediction,
    /// The low bits of the picture's number in output order: 0 in an IDR picture, which has none.
    pub order: u32,
    pub references: References,
    motion_from_before: bool,
    /// The fields that stay, in bits of [`Self::payload`]: from the offset filter's flags on.
    kept: (usize, usize),
    payload: Vec<u8>,
    /// Where the slice data starts in the NAL unit.
    data: usize,
}

/// The id of the picture parameters a slice uses.
pub(crate) fn parameters_of(unit: &[u8]) -> Option<u32> {
    let kind = nal::kind(unit)?;
    let mut payload = Vec::with_capacity(16);
    unescape(unit.get(2..)?, 16, &mut payload);
    let mut r = Reader::new(&payload);
    r.skip(if nal::is_start(kind) { 2 } else { 1 })?;
    r.ue_up_to(63)
}

impl Slice {
    pub fn read(unit: &[u8], picture: &Picture, sequence: &Sequence) -> Option<Self> {
        let kind = nal::kind(unit)?;
        let mut payload = Vec::with_capacity(unit.len().min(LONGEST));
        unescape(unit.get(2..)?, LONGEST, &mut payload);
        let mut r = Reader::new(&payload);
        let first = r.flag()?;
        if nal::is_start(kind) {
            r.skip(1)?;
        }
        r.ue_up_to(63)?;
        let (mut dependent, mut address) = (false, 0);
        if !first {
            dependent = picture.dependent_slices && r.flag()?;
            address = r.bits(sequence.address_bits()).filter(|address| *address < sequence.blocks.trees())?;
        }
        let mut slice = Self {
            kind,
            first,
            dependent,
            address,
            prediction: Prediction::None,
            order: 0,
            references: References::default(),
            motion_from_before: false,
            kept: (0, 0),
            payload: Vec::new(),
            data: 0,
        };
        let start = if dependent { r.position() } else { slice.read_picture_fields(&mut r, picture, sequence)? };
        if picture.entry_points {
            let count = r.ue_up_to(LONGEST as u32)? as usize;
            if count > 0 {
                let bits = r.ue_up_to(31)? as usize + 1;
                r.skip(count * bits)?;
            }
        }
        slice.kept = (start, r.position());
        if picture.header_extension {
            let bytes = r.ue_up_to(256)? as usize;
            r.skip(8 * bytes)?;
        }
        r.flag()?.then_some(())?;
        r.align();
        let header = r.position() / 8;
        slice.data = 2 + escaped_length(&unit[2..], header);
        slice.payload = payload;
        // Zeros at the end belong to no unit.
        unit.get(slice.data..)?.iter().any(|byte| *byte != 0).then_some(slice)
    }

    /// The fields between the slice's address and its entry points. Returns where those start that
    /// stay as they are.
    fn read_picture_fields(&mut self, r: &mut Reader, picture: &Picture, sequence: &Sequence) -> Option<usize> {
        r.skip(picture.extra_bits as usize)?;
        self.prediction = match r.ue_up_to(2)? {
            0 => Prediction::Both,
            1 => Prediction::One,
            _ => Prediction::None,
        };
        if picture.output_flag {
            r.skip(1)?;
        }
        if !nal::is_idr(self.kind) {
            self.order = r.bits(sequence.order_bits)?;
            self.references = if r.flag()? {
                let bits = sequence.sets.len().max(1).next_power_of_two().ilog2();
                sequence.sets.get(r.bits(bits)? as usize)?.clone()
            } else {
                References::read(r, &sequence.sets, true)?
            };
            self.motion_from_before = sequence.motion_from_before && r.flag()?;
        }
        // One that decoding can start at uses no others, and one that predicts does.
        let used = self.references.used();
        if (nal::is_start(self.kind) && used > 0) || (self.prediction != Prediction::None && used == 0) {
            return None;
        }
        let start = r.position();
        let mut filtered = false;
        if sequence.offset_filter {
            filtered = r.flag()? | r.flag()?;
        }
        if self.prediction != Prediction::None {
            self.skip_prediction(r, picture)?;
        }
        r.se()?;
        if picture.chroma_offsets {
            r.se()?;
            r.se()?;
        }
        let mut deblocking_off = picture.deblocking_off;
        if picture.deblocking_override && r.flag()? {
            deblocking_off = r.flag()?;
            if !deblocking_off {
                r.se()?;
                r.se()?;
            }
        }
        if picture.filter_across && (filtered || !deblocking_off) {
            r.skip(1)?;
        }
        Some(start)
    }

    /// Skips the fields only P and B slices have.
    fn skip_prediction(&self, r: &mut Reader, picture: &Picture) -> Option<()> {
        let both = self.prediction == Prediction::Both;
        let mut active = [picture.references[0], if both { picture.references[1] } else { 0 }];
        if r.flag()? {
            active[0] = r.ue_up_to(14)? + 1;
            if both {
                active[1] = r.ue_up_to(14)? + 1;
            }
        }
        let used = self.references.used();
        if picture.reorders_lists && used > 1 {
            let bits = used.next_power_of_two().ilog2() as usize;
            for count in active.iter().take(if both { 2 } else { 1 }) {
                if r.flag()? {
                    r.skip(bits * *count as usize)?;
                }
            }
        }
        if both {
            r.skip(1)?;
        }
        if picture.cabac_init {
            r.skip(1)?;
        }
        if self.motion_from_before {
            let from_first = !both || r.flag()?;
            if active[usize::from(!from_first)] > 1 {
                r.ue_up_to(15)?;
            }
        }
        if if both { picture.weighted_both } else { picture.weighted } {
            let luma = r.ue_up_to(7)? as i32;
            (0..=7).contains(&r.se()?.checked_add(luma)?).then_some(())?;
            for count in active.into_iter().filter(|count| *count > 0) {
                let mut flags = || (0..count).map(|_| r.flag()).collect::<Option<Vec<_>>>();
                let (luma, chroma) = (flags()?, flags()?);
                for (luma, chroma) in luma.into_iter().zip(chroma) {
                    // A weight and an offset for luma, then for each chroma.
                    for wide in [false, true, true].into_iter().filter(|wide| if *wide { chroma } else { luma }) {
                        let within = |limit: i32, value: i32| (-limit..limit).contains(&value).then_some(());
                        within(128, r.se()?)?;
                        within(if wide { 512 } else { 128 }, r.se()?)?;
                    }
                }
            }
        }
        r.ue_up_to(4)?;
        Some(())
    }

    /// Appends the slice, `unit`, to an access unit with a header for the two-layer stream.
    pub fn write(&self, unit: &[u8], as_picture: &Placed, sequence: &Sequence, out: &mut Vec<u8>) {
        let Placed { layer, parameters, may_depend, order, start, references } = as_picture;
        let mut w = Writer::with_capacity(self.kept.1 / 8 + 64);
        w.flag(self.first);
        if *start {
            // Pictures that wait to be shown still are.
            w.flag(false);
        }
        w.ue(*parameters);
        if !self.first {
            if self.dependent {
                w.flag(true);
            } else if *may_depend {
                w.flag(false);
            }
            w.bits(sequence.address_bits(), self.address);
        }
        if !self.dependent {
            w.ue(self.prediction as u32);
            // Not for output: the picture made of it is.
            w.flag(false);
            if !start || *layer > 0 {
                w.bits(ORDER_BITS, order & 0xFFFF);
            }
            if !start {
                w.flag(false);
                references.write(&mut w);
                if sequence.motion_from_before {
                    w.flag(self.motion_from_before);
                }
            }
            if *layer > 0 {
                // Nothing is predicted from the enhancement layer.
                w.flag(false);
            }
        }
        let mut kept = Reader::new(&self.payload);
        // Both were read from this payload before.
        let _ = kept.skip(self.kept.0);
        let _ = w.copy(&mut kept, self.kept.1 - self.kept.0);
        w.stop();
        nal::begin(out, if *start { nal::IDR_N_LP } else { nal::TRAIL_R }, *layer);
        escape(w.bytes(), out);
        // The header ends in a byte that isn't zero, so what follows needs no other emulation
        // prevention than it had.
        out.extend_from_slice(&unit[self.data..]);
    }
}

/// Where a picture goes in the two-layer stream.
#[derive(Clone, Debug)]
pub(crate) struct Placed<'a> {
    pub layer: u8,
    /// The id of its picture parameters.
    pub parameters: u32,
    /// Those parameters allow dependent slices.
    pub may_depend: bool,
    /// Its number in output order.
    pub order: u32,
    /// Decoding starts here: an IDR picture.
    pub start: bool,
    pub references: &'a References,
}

/// What an added picture is.
pub(crate) enum Added<'a> {
    /// Grey, and decoding starts here.
    Grey,
    /// A copy of the one picture it uses, in the lower layer.
    Copy(&'a References),
    /// The one picture it uses in the upper layer combined with the lower layer's, for output or not.
    Made { references: &'a References, weights: &'a Weights, shown: bool },
}

/// Appends an added picture's slice: one for the whole picture, with `data` made by [`crate::cabac`].
pub(crate) fn write_added(added: &Added, picture: (u8, u32, u32), sequence: &Sequence, data: &[u8], out: &mut Vec<u8>) {
    let (layer, parameters, order) = picture;
    let mut w = Writer::with_capacity(64);
    w.flag(true);
    let start = matches!(added, Added::Grey);
    if start {
        w.flag(false);
    }
    w.ue(parameters);
    let (prediction, references, weights, shown) = match added {
        Added::Grey => (Prediction::None, None, None, false),
        Added::Copy(references) => (Prediction::One, Some(*references), None, false),
        Added::Made { references, weights, shown } => (Prediction::Both, Some(*references), Some(*weights), *shown),
    };
    w.ue(prediction as u32);
    w.flag(shown);
    if !start || layer > 0 {
        w.bits(ORDER_BITS, order & 0xFFFF);
    }
    if let Some(references) = references {
        w.flag(false);
        references.write(&mut w);
        if sequence.motion_from_before {
            w.flag(false);
        }
    }
    if layer > 0 {
        w.flag(weights.is_some());
    }
    if sequence.offset_filter {
        w.bits(2, 0);
    }
    if prediction != Prediction::None {
        // As many references as the parameters say: one.
        w.flag(false);
        if let Some(weights) = weights {
            // The lists hold the upper layer's picture first, so the second list takes the other one.
            w.bits(3, 0b011);
            w.flag(false);
            weights.write(&mut w);
        }
        // One candidate for the blocks to take their motion from, which is none.
        w.ue(4);
    }
    w.se(0);
    w.stop();
    nal::begin(out, if start { nal::IDR_N_LP } else { nal::TRAIL_R }, layer);
    escape(w.bytes(), out);
    out.extend_from_slice(data);
}

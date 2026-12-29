//! A reader of HEVC's headers for one and two layers, written from H.265 (10/2014) for the tests
//! alone: it shares nothing with the crate, so that a mistake there shows here. It panics on what the
//! standard doesn't allow.

/// Reads one bit at a time.
pub struct Bits<'a> {
    pub data: &'a [u8],
    pub at: usize,
}

impl Bits<'_> {
    pub fn u(&mut self, count: usize) -> u64 {
        (0..count).fold(0, |value, _| {
            assert!(self.at < self.data.len() * 8, "read past the end");
            let bit = self.data[self.at / 8] >> (7 - self.at % 8) & 1;
            self.at += 1;
            value << 1 | u64::from(bit)
        })
    }

    pub fn flag(&mut self) -> bool {
        self.u(1) == 1
    }

    pub fn ue(&mut self) -> u64 {
        let mut zeros = 0;
        while self.u(1) == 0 {
            zeros += 1;
            assert!(zeros <= 32);
        }
        (1 << zeros) - 1 + self.u(zeros)
    }

    pub fn se(&mut self) -> i64 {
        let code = self.ue() as i64;
        if code & 1 == 1 { (code + 1) / 2 } else { -(code / 2) }
    }

    /// Numbers of no interest, signed or not.
    pub fn skip_ue(&mut self, count: u64) {
        for _ in 0..count {
            self.ue();
        }
    }

    /// `rbsp_trailing_bits`, and nothing after it.
    pub fn trailing(&mut self) {
        assert!(self.flag(), "no stop bit");
        while !self.at.is_multiple_of(8) {
            assert!(!self.flag());
        }
        assert_eq!(self.at, self.data.len() * 8, "something after the end");
    }
}

/// The NAL units of an Annex B stream.
pub fn split(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 2 < stream.len() {
        if stream[i + 2] > 1 {
            i += 3;
        } else if stream[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let ends = starts.iter().skip(1).map(|next| next - 3).chain([stream.len()]);
    let unit = |(start, end): (&usize, usize)| {
        let unit = &stream[*start..end];
        &unit[..unit.iter().rposition(|byte| *byte != 0).map_or(0, |last| last + 1)]
    };
    starts.iter().zip(ends).map(unit).collect()
}

/// The payload of a NAL unit after its header, and where each byte of it was.
pub fn payload(unit: &[u8]) -> (Vec<u8>, Vec<usize>) {
    let (mut bytes, mut places) = (Vec::new(), Vec::new());
    for i in 2..unit.len() {
        if i >= 4 && unit[i - 2..=i] == [0, 0, 3] {
            continue;
        }
        assert!(i < 4 || unit[i - 2..i] != [0, 0] || unit[i] > 2, "a start code within a unit");
        bytes.push(unit[i]);
        places.push(i);
    }
    (bytes, places)
}

/// A NAL unit from its header and payload.
pub fn unit(kind: u8, layer: u8, payload: &[u8]) -> Vec<u8> {
    let mut unit = vec![kind << 1, layer << 3 | 1];
    let mut zeros = 0;
    for byte in payload {
        if zeros == 2 && *byte < 4 {
            unit.push(3);
            zeros = 0;
        }
        unit.push(*byte);
        zeros = if *byte == 0 { zeros + 1 } else { 0 };
    }
    unit
}

pub fn kind(unit: &[u8]) -> u8 {
    unit[0] >> 1 & 63
}

pub fn layer(unit: &[u8]) -> u8 {
    (unit[0] & 1) << 5 | unit[1] >> 3
}

/// Profile, tier and level. Returns the profile, when there is one, and the level.
fn profile(b: &mut Bits, with_profile: bool, sub_layers: u64) -> (u64, u64) {
    let mut idc = 0;
    if with_profile {
        assert_eq!(b.u(2), 0);
        b.u(1);
        idc = b.u(5);
        assert_eq!(b.u(32) >> (31 - idc) & 1, 1, "compatible with itself");
        b.u(4 + 43 + 1);
    }
    let level = b.u(8);
    let present: Vec<_> = (1..sub_layers).map(|_| (b.flag(), b.flag())).collect();
    if sub_layers > 1 {
        b.u(2 * (9 - sub_layers as usize));
    }
    for (profile, level) in present {
        b.u(if profile { 44 } else { 0 });
        b.u(if profile { 44 } else { 0 });
        b.u(if level { 8 } else { 0 });
    }
    (idc, level)
}

fn buffering(b: &mut Bits, sub_layers: u64) {
    let (nal, vcl) = (b.flag(), b.flag());
    let mut by_unit = false;
    if nal || vcl {
        by_unit = b.flag();
        b.u(if by_unit { 19 } else { 0 });
        b.u(8);
        b.u(if by_unit { 4 } else { 0 });
        b.u(15);
    }
    for _ in 0..sub_layers {
        let general = b.flag();
        let within = general || b.flag();
        let mut low_delay = false;
        if within {
            b.ue();
        } else {
            low_delay = b.flag();
        }
        let count = if low_delay { 1 } else { b.ue() + 1 };
        for _ in 0..u64::from(nal) + u64::from(vcl) {
            for _ in 0..count {
                b.ue();
                b.ue();
                if by_unit {
                    b.ue();
                    b.ue();
                }
                b.flag();
            }
        }
    }
}

fn scaling(b: &mut Bits) {
    for size in 0..4 {
        for _ in (0..6).step_by(if size == 3 { 3 } else { 1 }) {
            if b.flag() {
                if size > 1 {
                    b.se();
                }
                b.skip_ue(64.min(1 << (4 + (size << 1))));
            } else {
                b.ue();
            }
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Vps {
    pub rate: (u64, u64),
    /// Of the output layer set with both layers: for each layer, and the pictures that wait.
    pub buffers: [u64; 2],
    pub reorder: u64,
    pub sizes: Vec<(u64, u64)>,
    pub levels: Vec<u64>,
}

/// Reads a VPS with the extension for two layers.
pub fn vps(unit: &[u8]) -> Vps {
    let (data, _) = payload(unit);
    let b = &mut Bits { data: &data, at: 0 };
    let mut vps = Vps::default();
    assert_eq!(b.u(4), 0);
    assert_eq!((b.u(1), b.u(1)), (1, 1), "the base layer is in the stream");
    let layers = b.u(6) + 1;
    let sub_layers = b.u(3) + 1;
    assert!(b.flag() || sub_layers > 1);
    assert_eq!(b.u(16), 0xFFFF);
    let mut levels = vec![profile(b, true, sub_layers)];
    for _ in 0..if b.flag() { sub_layers } else { 1 } {
        b.skip_ue(3);
    }
    assert_eq!(b.u(6), 1, "the highest layer id");
    let sets = b.ue() + 1;
    for _ in 1..sets {
        assert_eq!((b.flag(), b.flag()), (true, true));
    }
    if b.flag() {
        let tick = b.u(32);
        vps.rate = (b.u(32), tick);
        if b.flag() {
            b.ue();
        }
        assert_eq!(b.ue(), 0);
    }
    assert!(b.flag(), "no extension");
    while !b.at.is_multiple_of(8) {
        assert!(b.flag());
    }
    assert_eq!(layers, 2);
    levels.push(profile(b, false, sub_layers));
    assert!(!b.flag());
    let mask: Vec<_> = (0..16).filter(|_| b.flag()).collect();
    assert!(mask.is_empty() || mask.len() == 1);
    let length = b.u(3) as usize + 1;
    if b.flag() {
        assert_eq!(b.u(6), 1);
    }
    assert_eq!(b.u(length), 1, "the upper layer's dependency id");
    let views = b.u(4) as usize;
    if views > 0 {
        b.u(views);
    }
    assert!(b.flag(), "the upper layer depends on the lower");
    if b.flag() {
        b.u(6);
    }
    if b.flag() {
        b.u(3);
    }
    assert!(!b.flag(), "each slice says whether it uses the lower layer");
    let profiles = b.ue() + 1;
    for _ in 2..profiles {
        let there = b.flag();
        levels.push(profile(b, there, sub_layers));
    }
    let added = b.ue();
    assert_eq!((sets, added), (2, 0));
    assert_eq!(b.u(2), 1, "only the highest layer is output");
    let bits = (profiles as f64).log2().ceil() as usize;
    assert_eq!((b.u(bits), b.u(bits)), (1, 2));
    assert!(!b.flag(), "no other layer in the place of the highest");
    let formats = b.ue() + 1;
    for _ in 0..formats {
        vps.sizes.push((b.u(16), b.u(16)));
        if b.flag() {
            assert_eq!((b.u(2), b.u(4), b.u(4)), (1, 2, 2));
        }
        if b.flag() {
            b.skip_ue(4);
        }
    }
    if formats > 1 {
        assert!(!b.flag());
    }
    assert!(b.flag(), "one layer to refer to");
    b.flag();
    assert!(!b.flag());
    vps.buffers = [b.ue() + 1, b.ue() + 1];
    vps.reorder = b.ue();
    b.ue();
    let length = b.ue() as usize + 2;
    assert!(b.flag());
    assert_eq!(b.u(length), 0, "samples are predicted between layers, motion isn't");
    assert_eq!(b.ue(), 0);
    assert!(!b.flag());
    assert!(!b.flag());
    b.trailing();
    assert_eq!(levels.iter().map(|(profile, _)| *profile).collect::<Vec<_>>(), [2, 0, 7]);
    vps.levels = levels.into_iter().map(|(_, level)| level).collect();
    vps
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sps {
    pub id: u64,
    /// It leaves the picture's size and the buffers to the VPS.
    pub dependent: bool,
    pub size: (u64, u64),
    pub window: [u64; 4],
    pub order_bits: usize,
    pub buffers: u64,
    pub reorder: u64,
    /// Smallest coding block, tree block, smallest and largest transform block: logarithms.
    pub blocks: [u64; 4],
    pub offset_filter: bool,
    pub sets: Vec<Vec<(i64, bool)>>,
    pub long_term: bool,
    pub motion: bool,
    pub rate: (u64, u64),
    pub colors: [u64; 3],
    pub range_extension: bool,
    /// The bits from the smallest coding block to the plain samples, but for the scaling list's.
    pub tools: Vec<u64>,
    /// Where the smallest coding block's size is, and the extension flag, in bits of the payload.
    pub at: (usize, usize),
}

pub fn sps(unit: &[u8]) -> Sps {
    let (data, _) = payload(unit);
    let b = &mut Bits { data: &data, at: 0 };
    let mut sps = Sps::default();
    assert_eq!(b.u(4), 0);
    let mut sub_layers = b.u(3) + 1;
    sps.dependent = layer(unit) > 0 && sub_layers == 8;
    if sps.dependent {
        sub_layers = 1;
    } else {
        b.flag();
        profile(b, true, sub_layers);
    }
    sps.id = b.ue();
    if sps.dependent {
        assert!(!b.flag());
    } else {
        assert_eq!(b.ue(), 1, "4:2:0");
        sps.size = (b.ue(), b.ue());
        if b.flag() {
            sps.window = [b.ue(), b.ue(), b.ue(), b.ue()];
        }
        assert_eq!((b.ue(), b.ue()), (2, 2), "10 bits");
    }
    sps.order_bits = b.ue() as usize + 4;
    if !sps.dependent {
        for _ in 0..if b.flag() { sub_layers } else { 1 } {
            sps.buffers = b.ue() + 1;
            sps.reorder = b.ue();
            b.ue();
        }
    }
    sps.at.0 = b.at;
    let sizes = [b.ue(), b.ue(), b.ue(), b.ue()];
    sps.blocks = [sizes[0] + 3, sizes[0] + 3 + sizes[1], sizes[2] + 2, sizes[2] + 2 + sizes[3]];
    sps.tools.extend(sizes);
    sps.tools.extend([b.ue(), b.ue()]);
    if b.flag() {
        if sps.dependent {
            assert!(!b.flag());
        }
        if b.flag() {
            scaling(b);
        }
    }
    sps.tools.push(b.u(1));
    sps.offset_filter = b.flag();
    if b.flag() {
        sps.tools.extend([b.u(4), b.u(4), b.ue(), b.ue(), b.u(1)]);
    }
    let count = b.ue();
    for index in 0..count {
        let set = reference_set(b, index, count, &sps.sets);
        sps.sets.push(set);
    }
    sps.long_term = b.flag();
    assert!(!sps.long_term);
    sps.motion = b.flag();
    b.flag();
    if b.flag() {
        usability(b, sub_layers, &mut sps);
    }
    sps.at.1 = b.at;
    if b.flag() {
        sps.range_extension = b.flag();
        let multilayer = b.flag();
        assert_eq!(b.u(6), 0);
        assert!(!sps.range_extension);
        if multilayer {
            assert!(layer(unit) > 0);
            b.flag();
        }
    }
    b.trailing();
    sps
}

fn usability(b: &mut Bits, sub_layers: u64, sps: &mut Sps) {
    if b.flag() && b.u(8) == 255 {
        b.u(32);
    }
    if b.flag() {
        b.flag();
    }
    if b.flag() {
        b.u(4);
        if b.flag() {
            sps.colors = [b.u(8), b.u(8), b.u(8)];
        }
    }
    if b.flag() {
        b.ue();
        b.ue();
    }
    b.u(3);
    if b.flag() {
        b.skip_ue(4);
    }
    if b.flag() {
        let tick = b.u(32);
        sps.rate = (b.u(32), tick);
        if b.flag() {
            b.ue();
        }
        if b.flag() {
            buffering(b, sub_layers);
        }
    }
    if b.flag() {
        b.u(3);
        b.skip_ue(5);
    }
}

/// `st_ref_pic_set`: distances and whether each is used, those before first, nearest first.
fn reference_set(b: &mut Bits, index: u64, count: u64, sets: &[Vec<(i64, bool)>]) -> Vec<(i64, bool)> {
    if index > 0 && b.flag() {
        let back = if index == count { b.ue() + 1 } else { 1 };
        let other = &sets[(index - back) as usize];
        let sign = b.u(1) as i64;
        let shift = (1 - 2 * sign) * (b.ue() as i64 + 1);
        let mut found = Vec::new();
        for j in 0..=other.len() {
            let distance = other.get(j).map_or(0, |(distance, _)| *distance) + shift;
            let used = b.flag();
            let kept = used || b.flag();
            if kept && distance != 0 {
                found.push((distance, used));
            }
        }
        // (7-61) and (7-62) give both sides in order of distance.
        found.sort_by_key(|(distance, _)| (*distance > 0, distance.abs()));
        return found;
    }
    let (before, after) = (b.ue(), b.ue());
    let mut set = Vec::new();
    for (count, sign) in [(before, -1), (after, 1)] {
        let mut distance = 0;
        for _ in 0..count {
            distance += b.ue() as i64 + 1;
            set.push((sign * distance, b.flag()));
        }
    }
    assert!(set.len() <= 16);
    set
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pps {
    pub id: u64,
    pub sps: u64,
    pub dependent_slices: bool,
    pub output_flag: bool,
    pub extra_bits: usize,
    pub cabac_init: bool,
    pub active: [u64; 2],
    pub quantizer: i64,
    pub chroma_offsets: bool,
    pub weighted: [bool; 2],
    pub tiles: bool,
    pub wavefronts: bool,
    pub across: bool,
    pub deblocking_override: bool,
    pub deblocking_off: bool,
    pub lists: bool,
    pub header_extension: bool,
    /// Luma and chroma phases, horizontal then vertical, chroma's plus 8.
    pub phases: Option<[u64; 4]>,
    /// The parts of the upper and the lower layer's pictures that lie on each other.
    pub regions: [[i64; 4]; 2],
}

pub fn pps(unit: &[u8]) -> Pps {
    let (data, _) = payload(unit);
    let b = &mut Bits { data: &data, at: 0 };
    let mut pps = Pps { id: b.ue(), sps: b.ue(), ..Pps::default() };
    pps.dependent_slices = b.flag();
    pps.output_flag = b.flag();
    pps.extra_bits = b.u(3) as usize;
    b.flag();
    pps.cabac_init = b.flag();
    pps.active = [b.ue() + 1, b.ue() + 1];
    pps.quantizer = 26 + b.se();
    b.flag();
    b.flag();
    if b.flag() {
        b.ue();
    }
    b.se();
    b.se();
    pps.chroma_offsets = b.flag();
    pps.weighted = [b.flag(), b.flag()];
    b.flag();
    pps.tiles = b.flag();
    pps.wavefronts = b.flag();
    if pps.tiles {
        let (columns, rows) = (b.ue(), b.ue());
        if !b.flag() {
            b.skip_ue(columns + rows);
        }
        b.flag();
    }
    pps.across = b.flag();
    if b.flag() {
        pps.deblocking_override = b.flag();
        pps.deblocking_off = b.flag();
        if !pps.deblocking_off {
            b.se();
            b.se();
        }
    }
    if b.flag() {
        scaling(b);
    }
    pps.lists = b.flag();
    b.ue();
    pps.header_extension = b.flag();
    if b.flag() {
        assert!(!b.flag(), "a range extension");
        let multilayer = b.flag();
        assert_eq!(b.u(6), 0);
        if multilayer {
            multilayer_extension(b, &mut pps);
        }
    }
    b.trailing();
    pps
}

fn multilayer_extension(b: &mut Bits, pps: &mut Pps) {
    assert!(!b.flag(), "picture numbers can be reset");
    assert!(!b.flag());
    for _ in 0..b.ue() {
        assert_eq!(b.u(6), 0);
        for region in &mut pps.regions {
            if b.flag() {
                *region = [b.se(), b.se(), b.se(), b.se()];
            }
        }
        if b.flag() {
            pps.phases = Some([b.ue(), b.ue(), b.ue(), b.ue()]);
        }
    }
    assert!(!b.flag(), "a color mapping");
}

/// Weights and offsets of one reference: luma, Cb, Cr, as the decoder uses them.
pub type Weighting = [(i64, i64); 3];

/// Where a slice header's fields start.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Places {
    /// The id of the picture parameters, and what follows it.
    pub pps: (usize, usize),
    pub output: usize,
    pub order: usize,
    pub references: usize,
    pub after_references: usize,
    pub from_lower: usize,
    /// The bit that ends the header.
    pub end: usize,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Slice {
    pub kind: u8,
    pub layer: u8,
    pub first: bool,
    pub pps: u64,
    pub dependent: bool,
    pub address: u64,
    /// 0 for B, 1 for P, 2 for I.
    pub prediction: u64,
    pub output: bool,
    pub order: u64,
    pub references: Vec<(i64, bool)>,
    pub motion: bool,
    pub from_lower: bool,
    /// Offset filter flags.
    pub filtered: [bool; 2],
    pub active: [u64; 2],
    /// Entries of the changed lists.
    pub lists: [Option<Vec<u64>>; 2],
    pub no_second_motion: bool,
    pub cabac_init: bool,
    pub collocated: Option<(bool, u64)>,
    pub denominators: [u64; 2],
    pub weights: [Vec<Weighting>; 2],
    pub candidates: u64,
    pub quantizer: i64,
    /// The rest of the numbers, in order.
    pub rest: Vec<i64>,
    pub entries: Vec<u64>,
    /// Where fields are, in bits of the payload.
    pub at: Places,
    /// Where the slice data starts, in the unit.
    pub data: usize,
}

/// Reads a slice header, in the lower layer as in a stream of one layer.
pub fn slice(unit: &[u8], pps: &[Option<Pps>], sps: &[Option<Sps>], trees: impl Fn(&Sps) -> u64) -> Slice {
    let (data, places) = payload(&unit[..unit.len().min(8192)]);
    let b = &mut Bits { data: &data, at: 0 };
    let mut s = Slice { kind: kind(unit), layer: layer(unit), ..Slice::default() };
    let idr = matches!(s.kind, 19 | 20);
    s.first = b.flag();
    if (16..=23).contains(&s.kind) {
        assert!(!b.flag() || s.layer == 0, "earlier pictures are thrown away");
    }
    s.at.pps.0 = b.at;
    s.pps = b.ue();
    s.at.pps.1 = b.at;
    let pps = pps[s.pps as usize].as_ref().expect("a slice without its picture parameters");
    let sps = sps[pps.sps as usize].as_ref().expect("a slice without its sequence parameters");
    if !s.first {
        s.dependent = pps.dependent_slices && b.flag();
        s.address = b.u((trees(sps) as f64).log2().ceil() as usize);
    }
    if !s.dependent {
        b.u(pps.extra_bits);
        s.prediction = b.ue();
        s.at.output = b.at;
        s.output = !pps.output_flag || b.flag();
        s.at.order = b.at;
        if !idr || s.layer > 0 {
            s.order = b.u(sps.order_bits);
        }
        if !idr {
            let count = sps.sets.len() as u64;
            s.at.references = b.at;
            s.references = if !b.flag() {
                reference_set(b, count, count, &sps.sets)
            } else {
                let index = if count > 1 { b.u((count as f64).log2().ceil() as usize) } else { 0 };
                sps.sets[index as usize].clone()
            };
            s.at.after_references = b.at;
            s.motion = sps.motion && b.flag();
        }
        s.at.from_lower = b.at;
        s.from_lower = s.layer > 0 && b.flag();
        if sps.offset_filter {
            s.filtered = [b.flag(), b.flag()];
        }
        if s.prediction < 2 {
            prediction_fields(b, &mut s, pps);
        }
        s.quantizer = pps.quantizer + b.se();
        if pps.chroma_offsets {
            s.rest.extend([b.se(), b.se()]);
        }
        let mut deblocking_off = pps.deblocking_off;
        if pps.deblocking_override && b.flag() {
            deblocking_off = b.flag();
            s.rest.push(deblocking_off.into());
            if !deblocking_off {
                s.rest.extend([b.se(), b.se()]);
            }
        }
        if pps.across && (s.filtered != [false; 2] || !deblocking_off) {
            s.rest.push(b.u(1) as i64);
        }
    }
    if pps.tiles || pps.wavefronts {
        let count = b.ue();
        if count > 0 {
            let bits = b.ue() as usize + 1;
            s.entries = (0..count).map(|_| b.u(bits)).collect();
        }
    }
    if pps.header_extension {
        let bytes = b.ue();
        b.at += 8 * bytes as usize;
    }
    s.at.end = b.at;
    assert!(b.flag(), "no end of the header");
    while !b.at.is_multiple_of(8) {
        assert!(!b.flag());
    }
    assert!(b.at / 8 < places.len(), "no slice data: {unit:02x?} {s:?}");
    s.data = places[b.at / 8];
    s
}

fn prediction_fields(b: &mut Bits, s: &mut Slice, pps: &Pps) {
    let both = s.prediction == 0;
    s.active = [pps.active[0], if both { pps.active[1] } else { 0 }];
    if b.flag() {
        s.active[0] = b.ue() + 1;
        if both {
            s.active[1] = b.ue() + 1;
        }
    }
    let sides = if both { 2 } else { 1 };
    let total = s.references.iter().filter(|(_, used)| *used).count() as u64 + u64::from(s.from_lower);
    assert!(total > 0, "predicted from nothing");
    if pps.lists && total > 1 {
        let bits = (total as f64).log2().ceil() as usize;
        for side in 0..sides {
            if b.flag() {
                s.lists[side] = Some((0..s.active[side]).map(|_| b.u(bits)).collect());
            }
        }
    }
    s.no_second_motion = both && b.flag();
    s.cabac_init = pps.cabac_init && b.flag();
    if s.motion {
        let first = !both || b.flag();
        let index = if s.active[usize::from(!first)] > 1 { b.ue() } else { 0 };
        s.collocated = Some((first, index));
    }
    if pps.weighted[usize::from(both)] {
        let luma = b.ue();
        let chroma = (luma as i64 + b.se()) as u64;
        assert!(luma <= 7 && chroma <= 7);
        s.denominators = [luma, chroma];
        for side in 0..sides {
            let luma_flags: Vec<_> = (0..s.active[side]).map(|_| b.flag()).collect();
            let chroma_flags: Vec<_> = (0..s.active[side]).map(|_| b.flag()).collect();
            for (with_luma, with_chroma) in luma_flags.into_iter().zip(chroma_flags) {
                let mut weighting = [(1 << luma, 0), (1 << chroma, 0), (1 << chroma, 0)];
                if with_luma {
                    let (weight, offset) = (b.se(), b.se());
                    assert!((-128..=127).contains(&weight) && (-128..=127).contains(&offset));
                    weighting[0] = ((1 << luma) + weight, offset);
                }
                if with_chroma {
                    for color in &mut weighting[1..] {
                        let (delta, offset) = (b.se(), b.se());
                        assert!((-128..=127).contains(&delta) && (-512..=511).contains(&offset));
                        let weight = (1 << chroma) + delta;
                        *color = (weight, (128 + offset - ((128 * weight) >> chroma)).clamp(-128, 127));
                    }
                }
                s.weights[side].push(weighting);
            }
        }
    }
    s.candidates = 5 - b.ue();
}

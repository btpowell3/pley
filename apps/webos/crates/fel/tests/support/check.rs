//! A strict model of the TV's decoder: it reads each unit of the two-layer stream, keeps the pictures
//! the standard says it keeps (H.265, clauses F.8.3 and F.13.5.2), and panics on anything the stream
//! must not ask of it: a reference that isn't there, one picture more than there is room for, a shown
//! picture out of order or, as LG's decoder drops it, in the last buffer there is.

use super::parse::{self, Pps, Slice, Sps, Vps, Weighting};

/// The 4K layer's picture buffers in the TV's decoder.
const BUFFERS: u64 = 8;

/// A unit, read.
#[derive(Debug, Default)]
pub struct Seen {
    /// The pictures' number in output order.
    pub order: i64,
    /// Each layer's slices, with where they are in the unit's data.
    pub slices: [Vec<(Slice, std::ops::Range<usize>)>; 2],
    pub metadata: Option<Vec<u8>>,
    /// The upper picture combines both layers, with these weights for the upper and the lower.
    pub weights: Option<[Weighting; 2]>,
    pub denominators: [u64; 2],
    /// The number of the hidden picture it is made of.
    pub made_of: Option<i64>,
    /// Decoding starts here.
    pub start: bool,
}

pub struct Checker {
    pub vps: Option<Vps>,
    pub sps: Vec<Option<Sps>>,
    pub pps: Vec<Option<Pps>>,
    stored: [Vec<i64>; 2],
    before: i64,
    shown: Option<i64>,
    time: Option<i64>,
    ended: bool,
    /// The most pictures each layer had at once, the current one included.
    pub most: [usize; 2],
    pub units: usize,
}

impl Checker {
    pub fn new() -> Self {
        Self {
            vps: None,
            sps: vec![None; 16],
            pps: vec![None; 64],
            stored: [Vec::new(), Vec::new()],
            before: 0,
            shown: None,
            time: None,
            ended: true,
            most: [0; 2],
            units: 0,
        }
    }

    /// The size of a layer's pictures, and its tree blocks.
    pub fn trees(&self, sps: &Sps) -> u64 {
        let vps = self.vps.as_ref().unwrap();
        let (width, height) = if sps.dependent { vps.sizes[1] } else { sps.size };
        width.div_ceil(1 << sps.blocks[1]) * height.div_ceil(1 << sps.blocks[1])
    }

    /// Reads the next unit. `shown` and `time` are what the converter says of it. After a jump the
    /// times may go back.
    pub fn read(&mut self, data: &[u8], shown: bool, time: i64) -> Seen {
        self.units += 1;
        let mut seen = Seen::default();
        // The order the kinds of unit come in: what is seen may only go up.
        let mut stage = 0;
        for unit in parse::split(data) {
            let (kind, layer) = (parse::kind(unit), parse::layer(unit) as usize);
            assert_eq!(unit[1] & 7, 1, "everything is in the lowest sub-layer");
            let place = match kind {
                36 => 0,
                35 => 1,
                32 => 2,
                33 => 3,
                34 => 4,
                39 => 5,
                0..=31 => 6 + layer,
                62 => 8,
                _ => panic!("a unit of kind {kind}"),
            };
            assert!(place >= stage, "a unit of kind {kind} comes late");
            stage = place;
            match kind {
                36 => {
                    assert_eq!(unit.len(), 2);
                    self.ended = true;
                    (self.shown, self.time) = (None, None);
                }
                35 => assert_eq!(&unit[2..], [0x50]),
                32 => self.vps = Some(parse::vps(unit)),
                33 => {
                    let sps = parse::sps(unit);
                    let id = sps.id as usize;
                    self.sps[id] = Some(sps);
                }
                34 => {
                    let pps = parse::pps(unit);
                    let id = pps.id as usize;
                    assert_eq!(pps.sps, layer as u64, "each layer has its own parameters");
                    self.pps[id] = Some(pps);
                }
                39 => assert_eq!(layer, 0),
                62 => {
                    assert_eq!(&unit[..2], [0x7C, 0x01]);
                    assert!(seen.metadata.replace(unit.to_vec()).is_none());
                }
                _ => {
                    let start = unit.as_ptr() as usize - data.as_ptr() as usize;
                    let slice = parse::slice(unit, &self.pps, &self.sps, |sps| self.trees(sps));
                    assert_eq!(slice.first, seen.slices[layer].is_empty());
                    seen.slices[layer].push((slice, start..start + unit.len()));
                }
            }
        }
        assert!(stage >= 7, "both layers have a picture");
        self.decode(&mut seen, shown);
        assert_eq!(seen.metadata.is_some(), shown, "metadata goes with shown pictures");
        assert!(self.time.is_none_or(|before| time >= before), "time goes back");
        self.time = Some(time);
        seen
    }

    fn decode(&mut self, seen: &mut Seen, shown: bool) {
        let start = seen.slices[0][0].0.kind == 20;
        for (layer, slices) in seen.slices.iter().enumerate() {
            let first = &slices[0].0;
            for (slice, _) in slices {
                assert_eq!((slice.kind, slice.layer as usize), (if start { 20 } else { 1 }, layer));
                if !slice.dependent {
                    assert_eq!((slice.order, &slice.references), (first.order, &first.references));
                    assert_eq!(slice.output, shown && layer == 1, "layer {layer}");
                }
            }
            assert!(slices.windows(2).all(|pair| pair[0].0.address < pair[1].0.address));
        }
        assert!(start || !self.ended, "a stream starts at a keyframe");
        self.ended = false;
        seen.start = start;
        assert_eq!(seen.slices[0][0].0.order, seen.slices[1][0].0.order, "both layers count alike");
        // Clause 8.3.1.
        let low = seen.slices[1][0].0.order as i64;
        let round = 1 << 16;
        let before = self.before.rem_euclid(round);
        let mut high = self.before - before;
        if low < before && before - low >= round / 2 {
            high += round;
        } else if low > before && low - before > round / 2 {
            high -= round;
        }
        seen.order = if start { low } else { high + low };
        self.before = seen.order;
        if start {
            assert_eq!(seen.order, 0);
            self.stored = [Vec::new(), Vec::new()];
            self.shown = None;
        } else {
            assert!(seen.order > 0, "a picture before the keyframe it follows");
        }
        let vps = self.vps.as_ref().expect("no parameters");
        assert_eq!(vps.reorder, 0);
        assert!(vps.buffers[1] <= BUFFERS);
        assert_eq!(self.sps[0].as_ref().unwrap().buffers, vps.buffers[0]);
        for (layer, slices) in seen.slices.iter().enumerate() {
            let listed: Vec<i64> = slices[0].0.references.iter().map(|(delta, _)| seen.order + delta).collect();
            for order in &listed {
                assert!((seen.order - order).abs() <= 1 << 15, "layer {layer}: {order} is far from {}", seen.order);
                assert!(self.stored[layer].contains(order), "layer {layer}: picture {order} isn't there");
            }
            self.stored[layer].retain(|order| listed.contains(order));
            assert!(
                (listed.len() as u64) < vps.buffers[layer],
                "layer {layer}: picture {} has more references than declared: {listed:?}, {:?}",
                seen.order,
                vps.buffers,
            );
            assert!(!self.stored[layer].contains(&seen.order), "two pictures {}", seen.order);
            self.stored[layer].push(seen.order);
            self.most[layer] = self.most[layer].max(self.stored[layer].len());
            // LG's decoder shows a picture only while a buffer of its layer is free beside it.
            let free = u64::from(layer == 1);
            assert!(self.stored[layer].len() as u64 + free <= vps.buffers[layer]);
        }
        Self::combine(seen);
        if shown {
            assert!(self.shown.is_none_or(|before| seen.order > before), "shown out of order");
            self.shown = Some(seen.order);
            assert!(seen.made_of.is_some());
        }
    }

    /// Follows the references of a picture made of both layers.
    fn combine(seen: &mut Seen) {
        let slice = &seen.slices[1][0].0;
        if !slice.from_lower {
            return;
        }
        assert_eq!((slice.prediction, slice.active, slice.candidates), (0, [1, 1], 1));
        // Clause F.8.3.4: the upper layer's own pictures before the current one, then the lower
        // layer's; the other way around in the second list, where those after would come first.
        let used: Vec<i64> = slice.references.iter().filter(|(_, used)| *used).map(|(delta, _)| *delta).collect();
        assert!(used.len() == 1 && used[0] < 0);
        let own = |list: &Option<Vec<u64>>| list.as_ref().map_or(0, |entries| entries[0]) == 0;
        assert!(own(&slice.lists[0]) && !own(&slice.lists[1]), "one of each layer");
        seen.made_of = Some(seen.order + used[0]);
        seen.weights = Some([slice.weights[0][0], slice.weights[1][0]]);
        seen.denominators = slice.denominators;
        // The lower layer's picture is a copy of that of the same frame.
        let lower = &seen.slices[0][0].0;
        let copied: Vec<i64> = lower.references.iter().filter(|(_, used)| *used).map(|(delta, _)| *delta).collect();
        assert_eq!((lower.prediction, lower.active[0], lower.candidates, copied), (1, 1, 1, used));
    }
}

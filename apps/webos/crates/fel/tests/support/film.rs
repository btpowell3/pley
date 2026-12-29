//! Films made up for the tests: profile 7 streams of two small layers with the structures that UHD
//! Blu-rays have and may have. The headers are real, the slices' data is noise.

use super::parse;
use super::single::Out;

/// A generator of numbers that are the same each time.
#[derive(Clone)]
pub struct Dice(pub u64);

impl Dice {
    pub fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 16
    }

    pub fn below(&mut self, limit: usize) -> usize {
        (self.next() % limit as u64) as usize
    }

    pub fn one_in(&mut self, times: usize) -> bool {
        self.below(times) == 0
    }
}

/// How a film is coded.
#[derive(Clone, Debug)]
pub struct Style {
    /// The base layer's size. The other's is half.
    pub size: (u64, u64),
    /// The numbers of frames from one keyframe to the next, over and over.
    pub groups: Vec<i64>,
    /// The kind of the keyframes after the first: 19 and 20 (IDR), 21 (CRA).
    pub keyframes: Vec<u8>,
    /// The frames from one picture that later ones refer to to the next.
    pub distance: i64,
    /// Bits of the pictures' numbers, for each layer.
    pub order_bits: [u64; 2],
    /// What the enhancement layer's numbers are ahead of the base layer's, in a film without IDR
    /// pictures, whose number is always 0.
    pub ahead: i64,
    /// Slices for each picture.
    pub slices: u64,
    /// Picks header fields and parameters of all kinds.
    pub mixed: bool,
    /// The coded pictures are larger than what is shown of them, at the bottom.
    pub window: bool,
    /// The step of the residual, in 1/4 of a value. None for a minimal layer.
    pub step: Option<u64>,
    pub seed: u64,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            size: (256, 144),
            groups: vec![24],
            keyframes: vec![20],
            distance: 4,
            order_bits: [8, 8],
            ahead: 0,
            slices: 1,
            mixed: false,
            window: false,
            step: Some(1),
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

/// One frame of a film, in decoding order.
#[derive(Clone, Debug)]
pub struct Frame {
    /// NAL units, as in the container.
    pub units: Vec<Vec<u8>>,
    pub time: i64,
    pub kind: u8,
    /// The frame's place in the film as it is shown.
    pub place: i64,
    /// The base layer's pictures it refers to or keeps, as the encoder meant it.
    pub references: Vec<(i64, bool)>,
}

pub const FRAME: i64 = 1_000_000_000 / 24;

/// A picture as planned: its number, its kind, and the numbers of those it uses.
#[derive(Clone, Debug)]
struct Planned {
    order: i64,
    kind: u8,
    uses: Vec<i64>,
    /// Where the count that `order` belongs to starts in the film.
    start: i64,
    references: Vec<(i64, bool)>,
}

/// The pictures between two others, the middle one first.
fn between(from: i64, to: i64, plan: &mut Vec<(i64, Vec<i64>)>) {
    if to - from > 1 {
        let middle = (from + to) / 2;
        plan.push((middle, vec![from, to]));
        between(from, middle, plan);
        between(middle, to, plan);
    }
}

fn plan(style: &Style, frames: i64) -> Vec<Planned> {
    let mut plan: Vec<Planned> = Vec::new();
    let (mut start, mut place, mut group) = (0, 0, 0);
    let mut last_key = None;
    while place < frames {
        let kind =
            if place == 0 && style.keyframes[0] != 21 { 20 } else { style.keyframes[group % style.keyframes.len()] };
        // Pictures shown before the keyframe and decoded after it.
        let leading = if kind == 20 || place == 0 { 0 } else { style.distance - 1 };
        if kind != 21 {
            start = place + leading;
        }
        let key = place + leading - start;
        plan.push(Planned { order: key, kind, uses: vec![], start, references: vec![] });
        let mut pictures = Vec::new();
        if leading > 0 {
            // Open: they use the picture before the keyframe too. Closed: only what comes after it.
            let from = if kind == 21 { last_key.unwrap() } else { key - leading - 1 };
            between(from, key, &mut pictures);
            for (order, uses) in pictures.drain(..) {
                let uses = uses.into_iter().filter(|used| kind == 21 || *used >= key - leading).collect();
                plan.push(Planned { order, kind: if kind == 21 { 9 } else { 7 }, uses, start, references: vec![] });
            }
        }
        let length = style.groups[group % style.groups.len()];
        let mut at = key;
        while at - key < length - leading - 1 {
            let next = (at + style.distance).min(key + length - leading - 1);
            pictures.push((next, vec![at]));
            between(at, next, &mut pictures);
            for (order, uses) in pictures.drain(..) {
                plan.push(Planned { order, kind: 1, uses, start, references: vec![] });
            }
            at = next;
        }
        last_key = Some(at);
        place = start + at + 1;
        group += 1;
    }
    // Every picture keeps what later ones of its count use.
    for index in 0..plan.len() {
        let later = |order: i64| {
            let after = plan[index + 1..].iter().take_while(|picture| picture.start == plan[index].start);
            after.into_iter().any(|picture| picture.uses.contains(&order))
        };
        if !matches!(plan[index].kind, 19 | 20) {
            let order = plan[index].order;
            let before = plan[..index].iter().filter(|picture| picture.start == plan[index].start);
            let mut references: Vec<(i64, bool)> = before
                .map(|picture| (picture.order - order, plan[index].uses.contains(&picture.order)))
                .filter(|(delta, used)| *used || later(delta + order))
                .collect();
            references.sort_by_key(|(delta, _)| (*delta > 0, delta.abs()));
            plan[index].references = references;
        }
    }
    // Pictures nothing refers to say so.
    for index in 0..plan.len() {
        let Planned { order, start, kind, .. } = plan[index];
        if kind < 16 && !plan.iter().any(|picture| picture.start == start && picture.uses.contains(&order)) {
            plan[index].kind = if kind == 1 { 0 } else { kind - 1 };
        }
    }
    plan
}

/// How many pictures a decoder holds at most, and how many wait for ones shown before them.
fn needs(plan: &[Planned]) -> (u64, u64) {
    let place = |picture: &Planned| picture.start + picture.order;
    let waits = |index: usize| plan[..index].iter().filter(|before| place(before) > place(&plan[index])).count();
    let reorder = (0..plan.len()).map(waits).max().unwrap();
    let mut held: Vec<(i64, bool)> = Vec::new();
    let mut most = 0;
    for picture in plan {
        let at = place(picture);
        if matches!(picture.kind, 19 | 20) {
            held.clear();
        }
        held.retain(|(other, waits)| *waits || picture.references.iter().any(|(delta, _)| at + delta == *other));
        held.push((at, true));
        most = most.max(held.len());
        while held.iter().filter(|(_, waits)| *waits).count() > reorder {
            held.iter_mut().filter(|(_, waits)| *waits).min_by_key(|(at, _)| *at).unwrap().1 = false;
        }
    }
    (most as u64, reorder as u64)
}

/// A layer's parameters.
#[derive(Clone)]
struct Layer {
    size: (u64, u64),
    order_bits: u64,
    /// Sets of references the sequence lists.
    sets: Vec<Vec<(i64, bool)>>,
    needs: (u64, u64),
    mixed: bool,
    offset_filter: bool,
    /// Lines that aren't shown.
    hidden: u64,
}

fn write_set(out: &mut Out, set: &[(i64, bool)], known: &[Vec<(i64, bool)>], in_slice: bool) {
    // From another set when the two are alike but for a distance.
    let backs = if in_slice { known.len() } else { known.len().min(1) };
    for back in 1..=backs {
        let other = &known[known.len() - back];
        for shift in (-16..=16).filter(|shift| *shift != 0) {
            let moved: Vec<i64> = other.iter().map(|(delta, _)| delta + shift).chain([shift]).collect();
            if !set.iter().all(|(delta, _)| moved.contains(delta)) {
                continue;
            }
            out.u(1, 1);
            if in_slice {
                out.ue(back as u64 - 1);
            }
            out.u(1, u64::from(shift < 0));
            out.ue(shift.unsigned_abs() - 1);
            for moved in moved {
                match set.iter().find(|(delta, _)| *delta == moved) {
                    Some((_, true)) => out.u(1, 1),
                    Some(_) => out.u(2, 0b01),
                    None => out.u(2, 0b00),
                }
            }
            return;
        }
    }
    if !known.is_empty() {
        out.u(1, 0);
    }
    super::single::write_references(out, set);
}

impl Layer {
    fn sequence(&self) -> Vec<u8> {
        let mut out = Out::default();
        out.u(8, 0b0000_0001);
        super::single::write_profile(&mut out);
        out.ue(0);
        out.ue(1);
        out.ue(self.size.0);
        out.ue(self.size.1);
        out.u(1, u64::from(self.hidden > 0));
        if self.hidden > 0 {
            [0, 0, 0, self.hidden / 2].iter().for_each(|edge| out.ue(*edge));
        }
        out.ue(2);
        out.ue(2);
        out.ue(self.order_bits - 4);
        out.u(1, 1);
        out.ue(self.needs.0 - 1);
        out.ue(self.needs.1);
        out.ue(0);
        // Blocks from 8 to 64, transforms from 4 to 32.
        [0, 3, 0, 3, 1, 1].iter().for_each(|value| out.ue(*value));
        // Scaling lists: the standard's own.
        out.u(1, u64::from(self.mixed));
        if self.mixed {
            out.u(1, 0);
        }
        out.u(2, u64::from(self.offset_filter));
        out.u(1, u64::from(self.mixed));
        if self.mixed {
            out.u(8, 0x99);
            out.ue(0);
            out.ue(2);
            out.u(1, 0);
        }
        out.ue(self.sets.len() as u64);
        for index in 0..self.sets.len() {
            write_set(&mut out, &self.sets[index], &self.sets[..index], false);
        }
        out.u(1, 0);
        out.u(2, 0b11);
        self.usability(&mut out);
        out.u(1, 0);
        parse::unit(33, 0, &out.end())
    }

    fn usability(&self, out: &mut Out) {
        out.u(1, 1);
        // Square samples, a wide overscan, BT.2020 with PQ, chroma beside the first line.
        out.u(1, 1);
        out.u(8, 1);
        out.u(1, 0);
        out.u(1, 1);
        out.u(5, 0b10101);
        [9, 16, 9].iter().for_each(|value| out.u(8, *value));
        out.u(1, 1);
        out.ue(2);
        out.ue(2);
        out.u(4, 0);
        out.u(1, 1);
        out.u(32, 1);
        out.u(32, 24);
        out.u(1, 0);
        // A buffering model, of the network's kind.
        out.u(1, u64::from(self.mixed));
        if self.mixed {
            out.u(3, 0b100);
            out.u(8, 0);
            out.u(15, 0x7BDE);
            out.u(1, 1);
            out.ue(0);
            out.u(1, 0);
            out.ue(0);
            out.ue(1000);
            out.ue(1000);
            out.u(1, 0);
        }
        out.u(1, 1);
        out.u(3, 0b010);
        (0..5).for_each(|_| out.ue(0));
    }

    /// Two pictures' parameters: the second has every option.
    fn pictures(&self) -> Vec<Vec<u8>> {
        let one = |id: u64, all: bool| {
            let bit = u64::from(all);
            let mut out = Out::default();
            out.ue(id);
            out.ue(0);
            out.u(1, bit);
            out.u(1, bit);
            out.u(3, if all { 2 } else { 0 });
            out.u(1, 1);
            out.u(1, bit);
            out.ue(if all { 2 } else { 0 });
            out.ue(0);
            out.se(-3);
            out.u(2, 0b01);
            out.u(1, 1);
            out.ue(1);
            out.se(-2);
            out.se(2);
            out.u(1, bit);
            out.u(2, if all { 0b11 } else { 0b10 });
            out.u(1, 0);
            out.u(1, 0);
            out.u(1, 1);
            out.u(1, 1);
            out.u(1, 1);
            out.u(1, bit);
            out.u(1, 0);
            out.se(1);
            out.se(-1);
            out.u(1, 0);
            out.u(1, bit);
            out.ue(0);
            out.u(1, bit);
            out.u(1, 0);
            parse::unit(34, 0, &out.end())
        };
        vec![one(0, false), one(5, true)]
    }

    fn slice(&self, planned: &Planned, order: i64, index: u64, count: u64, dice: &mut Dice) -> Vec<u8> {
        let all = self.mixed && index.is_multiple_of(2);
        let bit = u64::from(all);
        let mut out = Out::default();
        out.u(1, u64::from(index == 0));
        let (idr, start) = (matches!(planned.kind, 19 | 20), planned.kind >= 16);
        if start {
            out.u(1, 0);
        }
        out.ue(if all { 5 } else { 0 });
        let trees = self.size.0.div_ceil(64) * self.size.1.div_ceil(64);
        if index > 0 {
            if all {
                out.u(1, 0);
            }
            out.u((trees as f64).log2().ceil() as usize, index * trees / count);
        }
        if all {
            out.u(2, 0b10);
        }
        let used = planned.references.iter().filter(|(_, used)| *used).count() as u64;
        let both = used > 1 || (used == 1 && self.mixed && dice.one_in(2));
        let prediction = if used == 0 { 2 } else { u64::from(!both) };
        out.ue(prediction);
        if all {
            out.u(1, 1);
        }
        let mut motion = false;
        if !idr {
            out.u(self.order_bits as usize, order.rem_euclid(1 << self.order_bits) as u64);
            match self.sets.iter().position(|set| *set == planned.references) {
                Some(set) if dice.one_in(2) => {
                    out.u(1, 1);
                    out.u((self.sets.len() as f64).log2().ceil() as usize, set as u64);
                }
                _ => {
                    out.u(1, 0);
                    write_set(&mut out, &planned.references, &self.sets, true);
                }
            }
            motion = used > 0 && (order + planned.start) % 2 == 0;
            out.u(1, u64::from(motion));
        }
        if self.offset_filter {
            out.u(2, dice.next() & 3);
        }
        if used > 0 {
            self.prediction(&mut out, all, both, motion, used, dice);
        }
        out.se(dice.below(20) as i64 - 10);
        if all {
            out.se(1);
            out.se(-1);
            // Its own deblocking.
            out.u(2, 0b10);
            out.se(2);
            out.se(-2);
        }
        out.u(1, 1);
        // Entry points for the rows of blocks.
        let rows = 1 + dice.below(3) as u64;
        out.ue(rows);
        out.ue(31 - bit);
        (0..rows).for_each(|_| out.u(32 - bit as usize, dice.next() >> 17 & 0x7FFF_FFFF));
        if all {
            out.ue(3);
            out.u(24, 0x00_0001);
        }
        let mut payload = out.end();
        // Noise with many zeros, for emulation prevention.
        let length = 20 + dice.below(400);
        payload.extend((0..length).map(|_| if dice.one_in(3) { dice.next() as u8 } else { dice.next() as u8 & 1 }));
        payload.push(0x80);
        parse::unit(planned.kind, 0, &payload)
    }

    fn prediction(&self, out: &mut Out, all: bool, both: bool, motion: bool, used: u64, dice: &mut Dice) {
        let active = if dice.one_in(2) {
            let active = [1 + dice.below(4) as u64, if both { 1 + dice.below(3) as u64 } else { 0 }];
            out.u(1, 1);
            active.iter().filter(|count| **count > 0).for_each(|count| out.ue(count - 1));
            active
        } else {
            out.u(1, 0);
            [if all { 3 } else { 1 }, u64::from(both)]
        };
        let sides = if both { 2 } else { 1 };
        if all && used > 1 {
            for count in active.iter().take(sides) {
                let changed = dice.one_in(2);
                out.u(1, u64::from(changed));
                if changed {
                    (0..*count).for_each(|_| out.u((used as f64).log2().ceil() as usize, dice.next() % used));
                }
            }
        }
        if both {
            out.u(1, dice.next() & 1);
        }
        if all {
            out.u(1, dice.next() & 1);
        }
        if motion {
            let mut first = true;
            if both {
                first = dice.one_in(2);
                out.u(1, u64::from(first));
            }
            let count = active[usize::from(!first)];
            if count > 1 {
                out.ue(dice.next() % count);
            }
        }
        if !both || all {
            out.ue(6);
            out.se(-1);
            for count in active.into_iter().take(sides) {
                let flags: Vec<bool> = (0..2 * count).map(|_| dice.one_in(2)).collect();
                flags.iter().for_each(|flag| out.u(1, u64::from(*flag)));
                for index in 0..count as usize {
                    let numbers = if flags[index] { 2 } else { 0 } + if flags[index + count as usize] { 4 } else { 0 };
                    (0..numbers).for_each(|_| out.se(dice.below(200) as i64 - 100));
                }
            }
        }
        out.ue(dice.below(5) as u64);
    }
}

/// A unit of metadata: a bent luma curve, chroma from all colors, and a residual with this step, in
/// 1/4 of a value of 10 bits. Without one the layer is a minimal one.
pub fn metadata(step: Option<u64>, seed: u64) -> Vec<u8> {
    write_metadata(step, seed, false)
}

/// The same, but for the mapping, which is said to be that of the frame before.
pub fn metadata_that_repeats(step: Option<u64>, seed: u64) -> Vec<u8> {
    write_metadata(step, seed, true)
}

fn write_metadata(step: Option<u64>, seed: u64, repeats: bool) -> Vec<u8> {
    let mut out = Out::default();
    out.u(8, 25);
    out.u(6, 2);
    out.u(11, 18);
    out.u(8, 0x10);
    out.u(2, 0b10);
    out.u(2, 0);
    out.ue(23);
    out.u(2, 1);
    out.u(1, 0);
    [2, 2, 4].iter().for_each(|depth| out.ue(*depth));
    out.u(4, 0);
    // A smaller enhancement layer with a residual, display management, perhaps a mapping of its own.
    out.u(3, 0b101);
    out.u(1, u64::from(repeats));
    if repeats {
        out.ue(0);
    } else {
        write_mapping(&mut out, step, seed);
    }
    write_display(&mut out, seed);
    finish_metadata(out)
}

fn write_mapping(out: &mut Out, step: Option<u64>, seed: u64) {
    (0..3).for_each(|_| out.ue(0));
    let bent = step.is_some();
    out.ue(u64::from(bent));
    out.u(10, 0);
    if bent {
        out.u(10, 400);
    }
    out.u(10, if bent { 623 } else { 1023 });
    for _ in 0..2 {
        out.ue(0);
        out.u(10, 0);
        out.u(10, 1023);
    }
    out.u(3, 0);
    out.u(20, 1023);
    out.ue(0);
    out.ue(0);
    let number = |value: f64| {
        let fixed = (value * f64::from(1 << 23)).round() as i64;
        (fixed >> 23, (fixed & 0x7F_FFFF) as u64)
    };
    let one = |out: &mut Out, (whole, part): (i64, u64)| {
        out.se(whole);
        out.u(23, part);
    };
    if bent {
        let slope = 0.94 + (seed % 5) as f64 / 100.0;
        for (at, slope) in [(0.0, 1.0), (400.0 / 1024.0 * (1.0 - slope), slope)] {
            out.ue(0);
            out.ue(0);
            out.u(1, 0);
            one(out, number(at));
            one(out, number(slope));
        }
        for own in [2, 3] {
            out.ue(1);
            out.u(2, 0);
            for term in 0..8 {
                one(
                    out,
                    number(if term == own {
                        0.875
                    } else if term == 0 {
                        0.0625
                    } else {
                        0.0
                    }),
                );
            }
        }
    } else {
        for _ in 0..3 {
            out.ue(0);
            out.ue(0);
            out.u(1, 0);
            one(out, (0, 0));
            one(out, (1, 0));
        }
    }
    for _ in 0..3 {
        let (middle, most, step) = match step {
            Some(step) => (512, number(0.125), number(step as f64 / 4096.0)),
            None => (0, (1, 0), (0, 0)),
        };
        out.u(10, middle);
        for (whole, part) in [most, step, (0, 0)] {
            out.ue(whole as u64);
            out.u(23, part);
        }
    }
}

fn write_display(out: &mut Out, seed: u64) {
    // Display management: ids, matrices, the source, one block of level 1.
    (0..3).for_each(|_| out.ue(0));
    (0..9).for_each(|at| out.u(16, 1000 + at));
    (0..3).for_each(|_| out.u(32, 77));
    (0..9).for_each(|at| out.u(16, 2000 + at));
    [16, 16, 16, 32].iter().for_each(|bits| out.u(*bits, 0));
    out.u(11, 0b011_0000_0100);
    out.u(12, 7);
    out.u(12, 3079);
    out.u(10, 42);
    out.ue(1);
    out.bits.resize(out.bits.len().div_ceil(8) * 8, false);
    out.ue(5);
    out.u(8, 1);
    out.u(40, 0x00_1234_5678 ^ seed);
    out.bits.resize(out.bits.len().div_ceil(8) * 8, false);
}

fn finish_metadata(out: Out) -> Vec<u8> {
    let mut data = out.end();
    // The end's bit made a byte of its own, which stands for the checksum's place.
    data.pop();
    let mut sum = 0xFFFF_FFFFu32;
    for byte in &data[1..] {
        sum ^= u32::from(*byte) << 24;
        for _ in 0..8 {
            sum = if sum >> 31 == 1 { sum << 1 ^ 0x04C1_1DB7 } else { sum << 1 };
        }
    }
    data.extend(sum.to_be_bytes());
    data.push(0x80);
    parse::unit(62, 0, &data)
}

/// Mastering display and light level, between a message about buffering and a picture's checksum.
fn messages() -> Vec<u8> {
    let mut data = vec![0, 3, 1, 2, 3, 137, 24];
    data.extend(100..124);
    data.extend([144, 4, 3, 232, 1, 144, 132, 5, 0, 1, 2, 3, 4, 0x80]);
    parse::unit(39, 0, &data)
}

fn wrapped(unit: &[u8]) -> Vec<u8> {
    [&[63 << 1, 1], unit].concat()
}

/// Makes a film.
pub fn film(style: &Style, frames: i64) -> Vec<Frame> {
    let mut dice = Dice(style.seed);
    let plan = plan(style, frames);
    let needs = needs(&plan);
    let mut sets: Vec<Vec<(i64, bool)>> = Vec::new();
    for picture in &plan {
        if style.mixed && sets.len() < 7 && !picture.references.is_empty() && !sets.contains(&picture.references) {
            sets.push(picture.references.clone());
        }
    }
    let hidden = if style.window { 16 } else { 0 };
    let layer = |index: usize| Layer {
        size: if index == 0 {
            (style.size.0, style.size.1 + hidden)
        } else {
            (style.size.0 / 2, (style.size.1 + hidden) / 2)
        },
        hidden: hidden >> index,
        order_bits: style.order_bits[index],
        sets: sets.clone(),
        needs,
        mixed: style.mixed,
        offset_filter: style.mixed,
    };
    let layers = [layer(0), layer(1)];
    let mut film = Vec::new();
    for (index, picture) in plan.iter().enumerate() {
        let mut units = vec![parse::unit(35, 0, &[0x50])];
        let key = picture.kind >= 16;
        if key {
            units.push(super::single::video());
            units.push(layers[0].sequence());
            units.extend(layers[0].pictures());
            units.push(messages());
        }
        for slice in 0..style.slices {
            units.push(layers[0].slice(picture, picture.order, slice, style.slices, &mut dice));
        }
        if key {
            units.push(wrapped(&layers[1].sequence()));
            units.extend(layers[1].pictures().iter().map(|unit| wrapped(unit)));
        }
        let order = picture.order + style.ahead;
        for slice in 0..style.slices {
            units.push(wrapped(&layers[1].slice(picture, order, slice, style.slices, &mut dice)));
        }
        units.push(metadata(style.step, index as u64));
        let place = picture.start + picture.order;
        let references = picture.references.clone();
        film.push(Frame { units, time: place * FRAME, kind: picture.kind, place, references });
    }
    film
}

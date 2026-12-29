//! One of the film's two layers as it comes in: its parameter sets, the numbers of its pictures, and
//! which of them the TV's decoder holds.

use crate::nal;
use crate::params::{Picture, References, Refused, Sequence};
use crate::slice::{self, Placed, Slice};

/// A picture of the film, in one layer: its slices and what their first header says.
pub(crate) struct Coded<'a> {
    pub slices: Vec<(&'a [u8], Slice)>,
    pub kind: u8,
    /// Its number in output order, as the film counts.
    pub order: i64,
    pub references: References,
    /// No picture of its own layer will refer to it.
    pub last: bool,
}

/// A picture in the TV's decoder.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Held {
    /// Its number in output order, as the two-layer stream counts.
    pub order: i64,
    /// Later pictures may refer to it.
    pub needed: bool,
    /// The made picture that refers to it isn't out yet.
    pub waiting: bool,
    /// It is the film's, not a copy in the place of one.
    pub genuine: bool,
}

/// The parameters of the film's pictures, as they came and as they go out.
struct Parameters {
    came: Vec<u8>,
    read: Picture,
    /// Under its number in the two-layer stream, which counts both layers' and the added pictures'.
    number: u32,
    out: Vec<u8>,
    /// The two-layer stream has it.
    sent: bool,
}

pub(crate) struct Layer {
    /// The layer in the two-layer stream.
    pub layer: u8,
    sequences: Vec<(u32, Vec<u8>)>,
    pictures: Vec<Parameters>,
    /// Pictures can be decoded: one that decoding can start at came, and nothing was lost since.
    pub going: bool,
    /// The high bits of the last picture's number that later ones count from.
    before: i64,
    /// From the film's numbers to the two-layer stream's.
    pub shift: i64,
    /// What the TV's decoder holds, in decoding order.
    pub held: Vec<Held>,
}

/// More picture parameters than a layer has, so that both layers' and the added pictures' ids fit.
const MOST_PARAMETERS: usize = 31;

impl Layer {
    pub fn new(layer: u8) -> Self {
        Self { layer, sequences: Vec::new(), pictures: Vec::new(), going: false, before: 0, shift: 0, held: Vec::new() }
    }

    /// Takes in a parameter set. Other units are none of its concern.
    pub fn learn(&mut self, unit: &[u8]) -> Result<(), Refused> {
        match nal::kind(unit) {
            Some(nal::SPS) => {
                let Some(id) = Sequence::id_of(unit) else { return Ok(()) };
                match self.sequences.iter_mut().find(|(known, _)| *known == id) {
                    Some((_, known)) if known == unit => {}
                    Some((_, known)) => *known = unit.to_vec(),
                    None => self.sequences.push((id, unit.to_vec())),
                }
            }
            Some(nal::PPS) if !self.pictures.iter().any(|known| known.came == unit) => {
                let Some(read) = Picture::read(unit) else { return Ok(()) };
                let read = read?;
                let place = self.pictures.iter().position(|known| known.read.id == read.id);
                let index = place.unwrap_or(self.pictures.len());
                if index == MOST_PARAMETERS {
                    return Err("too many picture parameters");
                }
                let number = 2 + 2 * index as u32 + u32::from(self.layer);
                let out = read.write(self.layer, number);
                let parameters = Parameters { came: unit.to_vec(), read, number, out, sent: false };
                match self.pictures.get_mut(index) {
                    Some(known) => *known = parameters,
                    None => self.pictures.push(parameters),
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// The parameters of the sequence a slice belongs to. `None` when they are missing or damaged.
    pub fn sequence_of(&self, unit: &[u8]) -> Option<Result<Sequence, Refused>> {
        let id = self.parameters(unit)?.read.sequence;
        Sequence::read(&self.sequences.iter().find(|(known, _)| *known == id)?.1)
    }

    fn parameters(&self, unit: &[u8]) -> Option<&Parameters> {
        let id = slice::parameters_of(unit)?;
        self.pictures.iter().find(|known| known.read.id == id)
    }

    /// The parameter sets for pictures that the two-layer stream needs: every one at a point where
    /// decoding can start, else those that are new.
    pub fn parameters_out(&mut self, sequence: &Sequence, every: bool) -> impl Iterator<Item = &[u8]> {
        self.pictures.iter_mut().filter_map(move |parameters| {
            let due = parameters.read.sequence == sequence.id && (every || !parameters.sent);
            parameters.sent |= due;
            due.then_some(parameters.out.as_slice())
        })
    }

    /// Reads the headers of a picture's slices. `None` when one is damaged.
    pub fn read<'a>(&mut self, units: &[&'a [u8]], sequence: &Sequence) -> Option<Coded<'a>> {
        let mut slices: Vec<(&'a [u8], Slice)> = Vec::with_capacity(units.len());
        for unit in units {
            let parameters = self.parameters(unit)?;
            let slice = Slice::read(unit, &parameters.read, sequence)?;
            let alike = slices.first().is_none_or(|(_, first)| {
                let same = first.order == slice.order && first.references == slice.references;
                first.kind == slice.kind && (slice.dependent || same)
            });
            // The picture's first slice comes first, and the others in the order of their blocks.
            let follows = match slices.last() {
                Some((_, last)) => !slice.first && slice.address > last.address,
                None => slice.first,
            };
            if !follows || !alike || parameters.read.sequence != sequence.id {
                return None;
            }
            slices.push((unit, slice));
        }
        let (unit, first) = slices.first()?;
        let kind = first.kind;
        let order = self.count(kind, i64::from(first.order), sequence.order_bits);
        // Later pictures count from this one, unless it is of a kind they can do without.
        let without = kind < nal::BLA_W_LP && (kind % 2 == 0 || (nal::RADL_N..=nal::RASL_R).contains(&kind));
        if nal::temporal(unit)? == 0 && !without {
            self.before = order;
        }
        let last = kind < nal::BLA_W_LP && kind % 2 == 0 && sequence.sub_layers == 1;
        let references = first.references.clone();
        Some(Coded { slices, kind, order, references, last })
    }

    /// A picture's whole number from its low bits.
    fn count(&self, kind: u8, low: i64, bits: u32) -> i64 {
        if nal::is_start(kind) && (kind != nal::CRA || !self.going) {
            return low;
        }
        let round = 1i64 << bits;
        let before = self.before.rem_euclid(round);
        let high = self.before - before;
        if low < before && before - low >= round / 2 {
            high + round + low
        } else if low > before && low - before > round / 2 {
            high - round + low
        } else {
            high + low
        }
    }

    /// Appends a picture's slices to an access unit, numbered `order` and, when `start` is set, as one
    /// that decoding can start at.
    pub fn write(&mut self, picture: &Coded, order: i64, start: bool, sequence: &Sequence, out: &mut Vec<u8>) {
        let references = self.refer(order, &picture.references);
        for (unit, slice) in &picture.slices {
            let Some(parameters) = self.parameters(unit) else { continue };
            let placed = Placed {
                layer: self.layer,
                parameters: parameters.number,
                may_depend: parameters.read.dependent_slices,
                order: order as u32,
                start,
                references: &references,
            };
            slice.write(unit, &placed, sequence, out);
        }
    }

    /// Whether the decoder holds every picture that the one numbered `order` uses.
    pub fn has(&self, order: i64, references: &References) -> bool {
        references.iter().filter(|(_, used)| *used).all(|(delta, _)| {
            let order = order + i64::from(delta);
            self.held.iter().any(|held| held.order == order && held.genuine)
        })
    }

    /// The decoder's next picture is numbered `order` and refers to these: forgets what it needs no
    /// more. Returns the references to write: with every picture that is held, or it would be lost.
    pub fn refer(&mut self, order: i64, references: &References) -> References {
        for held in &mut self.held {
            let delta = held.order - order;
            held.needed = references.iter().any(|(listed, _)| i64::from(listed) == delta);
        }
        self.held.retain(|held| held.needed || held.waiting);
        let mut kept = references.clone();
        let there = |delta: i32| self.held.iter().any(|held| held.order == order + i64::from(delta));
        kept.before.retain(|(delta, _)| there(*delta));
        kept.after.retain(|(delta, _)| there(*delta));
        self.keep_held(order, &mut kept);
        kept
    }

    /// References for an added picture numbered `order`: it uses one, and every other stays.
    pub fn refer_to_one(&self, order: i64, one: i64) -> References {
        let mut references = References::default();
        self.keep_held(order, &mut references);
        references.refer((one - order) as i32);
        references
    }

    /// Nothing comes that refers to these pictures: one is enough, to be copied.
    pub fn keep_one(&mut self) {
        let last = self.held.len().saturating_sub(1);
        self.held.iter_mut().enumerate().for_each(|(index, held)| held.needed = index == last);
        self.held.retain(|held| held.needed || held.waiting);
    }

    fn keep_held(&self, order: i64, references: &mut References) {
        for held in &self.held {
            references.keep((held.order - order) as i32);
        }
    }

    /// The made picture of one is out: it is only held as long as others refer to it.
    pub fn shown(&mut self, order: i64) {
        for held in self.held.iter_mut().filter(|held| held.order == order) {
            held.waiting = false;
        }
        self.held.retain(|held| held.needed || held.waiting);
    }
}

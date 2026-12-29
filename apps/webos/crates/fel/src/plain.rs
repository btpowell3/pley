//! The film without its enhancement layer: one layer, with profile 8.1's metadata.

use crate::nal;
use crate::rpu::Rpu;

/// Makes plain profile 8.1 of a profile 7 film, for films whose enhancement layer is a minimal one,
/// and where the two-layer stream isn't possible.
#[derive(Default)]
pub struct Plain {
    /// The parameter sets from the container, for keyframes that have none of their own.
    sets: Vec<Vec<u8>>,
    /// The film's last metadata, whose curves the next may repeat.
    metadata: Option<Rpu>,
}

impl Plain {
    /// `sets` are the base layer's parameter sets from the container (`hvcC`).
    pub fn new<'a>(sets: impl IntoIterator<Item = &'a [u8]>) -> Self {
        Self { sets: sets.into_iter().map(<[u8]>::to_vec).collect(), metadata: None }
    }

    /// Appends an access unit, NAL units without start codes, to `out` as Annex B. Metadata that can't
    /// be read is left out.
    pub fn convert<'a>(&mut self, access_unit: impl IntoIterator<Item = &'a [u8]>, out: &mut Vec<u8>) {
        let mut with_sets = false;
        for unit in access_unit {
            match nal::kind(unit) {
                Some(nal::ENHANCEMENT) | None => {}
                Some(nal::RPU) => {
                    let Some(metadata) = Rpu::read(unit, self.metadata.as_ref()) else { continue };
                    let mut converted = metadata.clone();
                    converted.become_81_alone();
                    nal::append(out, &converted.write());
                    self.metadata = Some(metadata);
                }
                Some(kind) => {
                    with_sets |= kind == nal::SPS;
                    if nal::is_start(kind) && !std::mem::replace(&mut with_sets, true) {
                        self.sets.iter().for_each(|unit| nal::append(out, unit));
                    }
                    nal::append(out, unit);
                }
            }
        }
    }
}

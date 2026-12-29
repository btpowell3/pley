//! Dolby Vision: the configuration record files carry, and profile 7's metadata made over as
//! 8.1, for decoders that take the base layer alone.

use std::panic::{AssertUnwindSafe, catch_unwind};

use dolby_vision::rpu::ConversionMode;
use dolby_vision::rpu::dovi_rpu::DoviRpu;

use crate::Dovi;
use crate::bits::Bits;
use crate::nal::unescape;

/// The names a configuration record goes by.
pub(crate) fn is_record(name: &[u8]) -> bool {
    matches!(name, b"dvcC" | b"dvvC" | b"dvwC")
}

/// Reads a `DOVIDecoderConfigurationRecord` (`dvcC`, `dvvC`, `dvwC`), and whether the track holds
/// a base layer: one that doesn't is only the enhancement of another.
pub(crate) fn record(data: &[u8]) -> Option<(Dovi, bool)> {
    let mut bits = Bits::new(data);
    bits.skip(16)?;
    let profile = bits.read(7)? as u8;
    let level = bits.read(6)? as u8;
    // Whether the metadata and an enhancement layer are there.
    bits.skip(2)?;
    let base = bits.flag()?;
    let compatibility = bits.read(4)? as u8;
    (profile <= 10).then_some((Dovi { profile, level, compatibility, source_profile: profile }, base))
}

/// `dovi` as it plays: profile 7 made over is 8.1.
pub(crate) fn as_played(dovi: Dovi, to_81: bool) -> Dovi {
    if to_81 && dovi.source_profile == 7 { Dovi { profile: 8, compatibility: 1, ..dovi } } else { dovi }
}

/// Goes through metadata (an RPU) as the `dolby_vision` crate does, and says whether its counts and
/// lengths are ones there can be: the crate takes memory for as many as they say before it finds
/// them missing, and an app that is refused memory ends. It panics at some of the others.
fn believable(unit: &[u8]) -> Option<()> {
    let sure = |condition: bool| condition.then_some(());
    let end = unit.iter().rposition(|b| *b != 0)? + 1;
    let mut b = Bits::new(unit.get(2..end)?);
    sure(b.read(8)? == 25 && b.read(6)? == 2)?;
    let format = b.read(11)?;
    b.skip(4 + 4)?;
    // Without its depths the crate takes none.
    sure(b.flag()? && format & 0x700 == 0)?;
    b.skip(1)?;
    let whole_numbers = match b.read(2)? {
        0 => true,
        1 => false,
        _ => return None,
    };
    let fraction = if whole_numbers { b.ue().filter(|n| *n <= 23)? as usize } else { 32 };
    b.skip(2 + 1)?;
    // Of the base layer and, in its low eight bits, the enhancement.
    sure(b.ue()? == 2 && b.ue()? & 0xFF == 2)?;
    b.ue()?;
    b.skip(1)?;
    let compressed = b.read(3)? == 1;
    b.skip(1)?;
    let residual = !b.flag()?;
    let (display, previous) = (b.flag()?, b.flag()?);
    // A number of the mapping: its whole part when it has one, and its fraction.
    let number = |b: &mut Bits| {
        if whole_numbers {
            b.ue()?;
        }
        b.skip(fraction)
    };
    if previous {
        b.ue()?;
    } else {
        (0..3).try_for_each(|_| b.ue().map(|_| ()))?;
        let mut pieces = [0; 3];
        for pieces in &mut pieces {
            *pieces = b.ue().filter(|n| *n <= 7)? + 1;
            b.skip(10 * (*pieces as usize + 1))?;
        }
        if residual {
            sure(b.read(3)? == 0)?;
            b.skip(2 * 10)?;
        }
        (0..2).try_for_each(|_| b.ue().map(|_| ()))?;
        for pieces in pieces {
            let mut method = None;
            for _ in 0..pieces {
                // The same for all of a color's pieces.
                let own = b.ue()?;
                sure(*method.get_or_insert(own) == own)?;
                let numbers = match own {
                    // A polynomial of the first or second order. The crate has no straight lines.
                    0 => {
                        let order = b.ue().filter(|n| *n <= 1)?;
                        sure(order == 1 || !b.flag()?)?;
                        order + 2
                    }
                    1 => 1 + 7 * (b.read(2).filter(|n| *n <= 2)? + 1),
                    _ => return None,
                };
                (0..numbers).try_for_each(|_| number(&mut b))?;
            }
        }
        if residual {
            for _ in 0..3 {
                b.skip(10)?;
                (0..3).try_for_each(|_| number(&mut b))?;
            }
        }
    }
    if display {
        (0..3).try_for_each(|_| b.ue().map(|_| ()))?;
        if !compressed {
            // The color matrices, the signal and the mastering display.
            b.skip(9 * 16 + 3 * 32 + 9 * 16 + 3 * 16 + 32 + 5 + 3 * 2 + 2 * 12 + 10)?;
        }
        // The blocks of version 2.9, and those of 4.0 when more than the checksum follows.
        for version in 0..2 {
            if version == 1 && b.left() < 56 {
                break;
            }
            let blocks = b.ue().filter(|n| *n <= 254)?;
            b.align();
            for _ in 0..blocks {
                let length = b.ue().filter(|n| *n <= 255)?;
                sure(match b.read(8)? {
                    8 => matches!(length, 10 | 12 | 13 | 19 | 25),
                    9 => matches!(length, 1 | 17),
                    10 => matches!(length, 5 | 21),
                    _ => true,
                })?;
                b.skip(8 * length as usize)?;
            }
        }
    }
    Some(())
}

/// Rewrites the metadata (RPU) of each picture of profile 7 for profile 8.1.
#[derive(Default)]
pub(crate) struct Rpu81 {
    /// The last one and what became of it: a scene's pictures may share theirs.
    last: Option<(Vec<u8>, Option<Vec<u8>>)>,
}

impl Rpu81 {
    /// `unit` (NAL type 62, with its header) made over; none when it can't be read, and its
    /// picture then shows as the base layer.
    pub fn make_over(&mut self, unit: &[u8]) -> Option<Vec<u8>> {
        if let Some((_, made)) = self.last.as_ref().filter(|(from, _)| from == unit) {
            return made.clone();
        }
        // Hundreds of bytes: far more is no metadata. The crate checks the checksum only after
        // reading everything, so what is damaged must not take the app down with it.
        let made = if unit.len() > 16 << 10 || believable(&unescape(unit, unit.len())).is_none() {
            None
        } else {
            catch_unwind(AssertUnwindSafe(|| {
                let mut rpu = DoviRpu::parse_unspec62_nalu(unit).ok()?;
                rpu.convert_with_mode(ConversionMode::To81).ok()?;
                rpu.write_hevc_unspec62_nalu().ok()
            }))
            .ok()
            .flatten()
        };
        self.last = Some((unit.to_vec(), made.clone()));
        made
    }
}

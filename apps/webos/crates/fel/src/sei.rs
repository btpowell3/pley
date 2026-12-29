//! Supplemental messages: which of the film's stay.

use crate::bits::{escape, unescape};
use crate::nal;

/// The mastering display's colors, the content's light level, and the transfer function to prefer:
/// what HDR10 needs, and what is true of the whole film. Others are about the pictures as they were
/// coded, or buffering.
const KEPT: [u32; 3] = [137, 144, 147];
/// More bytes than a unit with these messages has.
const LONGEST: usize = 4 << 10;

/// A unit with those of a unit's messages that are true of the two-layer stream too.
pub(crate) fn light(unit: &[u8]) -> Option<Vec<u8>> {
    let mut payload = Vec::with_capacity(unit.len().min(LONGEST));
    unescape(unit.get(2..)?, LONGEST, &mut payload);
    let mut kept = Vec::new();
    let mut rest = payload.as_slice();
    // The last byte is the end's.
    while rest.len() > 2 {
        let mut number = || {
            let mut sum = 0;
            loop {
                let (byte, after) = rest.split_first()?;
                rest = after;
                sum += u32::from(*byte);
                if *byte != 255 {
                    return Some(sum);
                }
            }
        };
        let (Some(kind), Some(size)) = (number(), number()) else { break };
        if rest.len() < size as usize {
            break;
        }
        let (message, after) = rest.split_at(size as usize);
        if KEPT.contains(&kind) && size < 255 {
            kept.extend([kind as u8, size as u8]);
            kept.extend(message);
        }
        rest = after;
    }
    if kept.is_empty() {
        return None;
    }
    kept.push(0x80);
    let mut light = nal::header(nal::PREFIX_SEI, 0).to_vec();
    escape(&kept, &mut light);
    Some(light)
}

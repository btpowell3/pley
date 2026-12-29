//! NAL units: their two-byte header, and the start code before each in the stream.

pub(crate) const TRAIL_R: u8 = 1;
pub(crate) const RADL_N: u8 = 6;
pub(crate) const RASL_N: u8 = 8;
pub(crate) const RASL_R: u8 = 9;
pub(crate) const BLA_W_LP: u8 = 16;
pub(crate) const IDR_W_RADL: u8 = 19;
pub(crate) const IDR_N_LP: u8 = 20;
pub(crate) const CRA: u8 = 21;
pub(crate) const IRAP_LAST: u8 = 23;
pub(crate) const VPS: u8 = 32;
pub(crate) const SPS: u8 = 33;
pub(crate) const PPS: u8 = 34;
pub(crate) const DELIMITER: u8 = 35;
pub(crate) const END_OF_SEQUENCE: u8 = 36;
pub(crate) const END_OF_STREAM: u8 = 37;
pub(crate) const PREFIX_SEI: u8 = 39;
/// Dolby Vision's metadata.
pub(crate) const RPU: u8 = 62;
/// A NAL unit of Dolby Vision's enhancement layer, whole, after this one's own header.
pub(crate) const ENHANCEMENT: u8 = 63;

const START: [u8; 4] = [0, 0, 0, 1];

/// The type of a NAL unit.
pub(crate) fn kind(unit: &[u8]) -> Option<u8> {
    unit.first().map(|byte| (byte >> 1) & 0x3F)
}

/// The layer of a NAL unit.
pub(crate) fn layer(unit: &[u8]) -> Option<u8> {
    unit.get(1).map(|byte| ((unit[0] & 1) << 5) | (byte >> 3))
}

/// The temporal sub-layer of a NAL unit; none when the header is damaged.
pub(crate) fn temporal(unit: &[u8]) -> Option<u8> {
    unit.get(1).and_then(|byte| (byte & 7).checked_sub(1))
}

/// Whether a type is a picture's.
pub(crate) fn is_picture(kind: u8) -> bool {
    kind <= RASL_R || (BLA_W_LP..=CRA).contains(&kind)
}

/// Whether a type is that of a picture decoding can start at.
pub(crate) fn is_start(kind: u8) -> bool {
    (BLA_W_LP..=IRAP_LAST).contains(&kind)
}

pub(crate) fn is_idr(kind: u8) -> bool {
    kind == IDR_W_RADL || kind == IDR_N_LP
}

/// The header of a NAL unit in the lowest temporal sub-layer.
pub(crate) fn header(kind: u8, layer: u8) -> [u8; 2] {
    [(kind << 1) | (layer >> 5), (layer << 3) | 1]
}

/// Starts a NAL unit in the stream.
pub(crate) fn begin(out: &mut Vec<u8>, kind: u8, layer: u8) {
    out.extend(START);
    out.extend(header(kind, layer));
}

/// Appends a whole NAL unit.
pub(crate) fn append(out: &mut Vec<u8>, unit: &[u8]) {
    out.reserve(START.len() + unit.len());
    out.extend(START);
    out.extend(unit);
}

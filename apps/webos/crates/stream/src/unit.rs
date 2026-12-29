//! TrueHD's access units: 1/1200 s of sound each (1/1102.5 s at 44.1 kHz and its multiples),
//! opening with their size, the time they are due at the decoder, and, in every hundredth or so,
//! a *major sync*: what the sound is, and a fresh start for a decoder.

/// The major sync's first bytes.
const MAJOR_SYNC: [u8; 4] = [0xF8, 0x72, 0x6F, 0xBA];
/// Where the major sync stands in its unit, and how long it is without its extension.
const MAJOR_AT: usize = 4;
const MAJOR_SIZE: usize = 28;
/// The first substream's restart header opens with this, in 14 bits.
const RESTART_SYNC: u16 = 0x31EA;

/// What a TrueHD track sounds like, as its major syncs say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// 48, 96 or 192 kHz, or 44.1, 88.2 or 176.4.
    pub sample_rate: u32,
    /// Speakers of the fullest presentation, without Atmos's objects.
    pub channels: u32,
    /// Whether it carries Atmos: the 16-channel presentation, in a fourth substream.
    pub atmos: bool,
}

impl Format {
    /// The format an access unit says, when it has a major sync.
    pub fn read(unit: &[u8]) -> Option<Format> {
        Unit::read(unit, 0)?.major.map(|m| m.format)
    }

    /// The name people know it by.
    pub fn name(&self) -> &'static str {
        if self.atmos { "TrueHD Atmos" } else { "TrueHD" }
    }

    /// The rate a digital output runs at to carry it, with 8 channels of 16 bits.
    pub fn link_rate(&self) -> u32 {
        4 * self.base_rate()
    }

    /// 48 kHz or 44.1, which its rate is a multiple of.
    pub(crate) fn base_rate(&self) -> u32 {
        if self.sample_rate.is_multiple_of(48_000) { 48_000 } else { 44_100 }
    }
}

/// An access unit, read as far as packing it takes.
#[derive(Debug)]
pub(crate) struct Unit<'a> {
    /// The whole unit, its header included.
    pub data: &'a [u8],
    /// When it is due at the decoder, in samples: a counter that wraps.
    pub input: u16,
    pub major: Option<Major>,
}

/// What a unit with a major sync says besides.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Major {
    pub format: Format,
    /// How many substreams this unit and those after it have.
    pub substreams: usize,
    /// When its first sample leaves the decoder, on the same counter as [`Unit::input`]. None
    /// without a restart header: a decoder can't start there.
    pub output: Option<u16>,
}

impl<'a> Unit<'a> {
    /// The unit `data` starts with. None when it is cut short or its header is damaged, which its
    /// check says once `substreams`, the last major sync's count, is known (0 before it).
    pub fn read(data: &'a [u8], substreams: usize) -> Option<Unit<'a>> {
        let head = data.first_chunk::<4>()?;
        let size = usize::from(u16::from_be_bytes([head[0] & 0x0F, head[1]])) * 2;
        let data = data.get(..size)?;
        let mut unit = Unit { data, input: u16::from_be_bytes([head[2], head[3]]), major: None };
        let sync = data.get(MAJOR_AT..).filter(|d| d.starts_with(&MAJOR_SYNC));
        let (directory, substreams) = match sync {
            Some(sync) => {
                let (format, substreams, length) = major_sync(sync)?;
                unit.major = Some(Major { format, substreams, output: None });
                (MAJOR_AT + length, substreams)
            }
            None => (MAJOR_AT, substreams),
        };
        // The substreams' directory: where each ends, in 2 bytes, or 4 when the first bit is set.
        let mut at = directory;
        for _ in 0..substreams {
            at += if data.get(at)? & 0x80 != 0 { 4 } else { 2 };
        }
        let check = head.iter().chain(data.get(directory..at)?).fold(0, |x, b| x ^ b);
        if substreams > 0 && (check >> 4) ^ (check & 0x0F) != 0x0F {
            return None;
        }
        if let Some(major) = &mut unit.major {
            major.output = restart(data.get(at..)?);
        }
        Some(unit)
    }
}

/// Reads the major sync `data` starts with: the format, the number of substreams, and how long it
/// is. None when it is damaged.
fn major_sync(data: &[u8]) -> Option<(Format, usize, usize)> {
    let sync = data.first_chunk::<MAJOR_SIZE>()?;
    // The channels' meaning may go on past its 8 bytes, which its last bit says; the length of the
    // rest, in words and without the first, is in the next 4 bits.
    let more = if sync[25] & 1 != 0 { usize::from(sync[26] >> 4) * 2 + 2 } else { 0 };
    let length = MAJOR_SIZE + more;
    let (checked, end) = data.get(..length)?.split_last_chunk::<4>()?;
    if crc(checked) ^ u16::from_be_bytes([end[0], end[1]]) != u16::from_be_bytes([end[2], end[3]]) {
        return None;
    }
    let info = u32::from_be_bytes([sync[4], sync[5], sync[6], sync[7]]);
    let sample_rate = match info >> 28 {
        n @ 0..=2 => 48_000 << n,
        n @ 8..=10 => 44_100 << (n - 8),
        _ => return None,
    };
    let (six, eight) = (info >> 15 & 0x1F, info & 0x1FFF);
    let substreams = usize::from(sync[16] >> 4);
    if substreams == 0 {
        return None;
    }
    let format = Format {
        sample_rate,
        channels: speakers(if eight != 0 { eight } else { six }),
        atmos: substreams == 4 && sync[17] & 0x80 != 0,
    };
    Some((format, substreams, length))
}

/// The major sync's check, x^16 + x^5 + x^3 + x^2 + 1, over all but its last two words: the word
/// before the check is added to it as it is.
pub(crate) fn crc(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |sum, byte| {
        (0..8).fold(sum ^ u16::from(*byte) << 8, |s, _| if s & 0x8000 != 0 { s << 1 ^ 0x2D } else { s << 1 })
    })
}

/// How many speakers a presentation's channel assignment names: some of its bits stand for two.
fn speakers(assignment: u32) -> u32 {
    const COUNTS: [u32; 13] = [2, 1, 1, 2, 2, 2, 2, 1, 1, 2, 2, 1, 1];
    COUNTS.iter().enumerate().filter(|(bit, _)| assignment >> bit & 1 == 1).map(|(_, n)| n).sum()
}

/// The output timing in the restart header a substream opens with: two bits that say the headers
/// are there, the restart header's sync, then the time.
fn restart(substream: &[u8]) -> Option<u16> {
    let head = substream.first_chunk::<4>()?;
    let sync = u16::from_be_bytes([head[0], head[1]]);
    (sync == 0xC000 | RESTART_SYNC).then(|| u16::from_be_bytes([head[2], head[3]]))
}

//! What comes before the sound in a song's file: tags, and what an encoder or a container says
//! of the whole.

use crate::audio;
use crate::bits::{be32, le32};
use crate::source::Reader;
use crate::{AudioCodec, Error, Result};

/// The most read of one of ID3's comments, and how many of its frames are looked at.
const MAX_COMMENT: u32 = 4096;
const MAX_FRAMES: usize = 256;

/// The samples an encoder put before a song, and the song's length without them and without what
/// came after.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Gapless {
    pub delay: i64,
    pub length: Option<i64>,
}

/// Goes past the ID3 tags `reader` stands at, and gives what iTunes left there of the song's
/// length.
pub(crate) fn id3(reader: &mut Reader) -> Result<Option<Gapless>> {
    let mut gapless = None;
    for _ in 0..8 {
        let head = reader.peek(10)?.first_chunk::<10>().copied();
        let Some([b'I', b'D', b'3', version @ 2..=4, _, flags, size @ ..]) = head else {
            break;
        };
        let start = reader.position() + 10;
        let end = start + u64::from(seven_bits(size)) + if flags & 0x10 != 0 { 10 } else { 0 };
        reader.consume(10);
        if version > 2 && flags & 0x40 != 0 {
            let size = be32(reader.peek(4)?, 0).unwrap_or(0);
            // The size leaves itself out, or doesn't.
            let size = if version == 4 { seven_bits(size.to_be_bytes()) } else { size.saturating_add(4) };
            reader.skip(u64::from(size.max(4)));
        }
        let long = if version == 2 { 6 } else { 10 };
        for _ in 0..MAX_FRAMES {
            if reader.position() + long as u64 > end {
                break;
            }
            let head = reader.peek(long)?;
            if head.len() < long || head[0] == 0 {
                break;
            }
            let size = match version {
                2 => u32::from_be_bytes([0, head[3], head[4], head[5]]),
                3 => u32::from_be_bytes([head[4], head[5], head[6], head[7]]),
                _ => seven_bits([head[4], head[5], head[6], head[7]]),
            };
            let comment = head.starts_with(b"COM");
            reader.consume(long);
            if reader.position() + u64::from(size) > end {
                break;
            }
            if comment && size <= MAX_COMMENT {
                let text = reader.read(u64::from(size), u64::from(MAX_COMMENT))?;
                gapless = gapless.or(itunes(&text));
            } else {
                reader.skip(u64::from(size));
            }
        }
        reader.seek(end);
    }
    Ok(gapless)
}

fn seven_bits(size: [u8; 4]) -> u32 {
    size.iter().fold(0, |n, byte| n << 7 | u32::from(byte & 0x7F))
}

/// `iTunSMPB 00000000 00000210 000007AC 0000000000A1B2C4 …`: what is before, after and between.
fn itunes(comment: &[u8]) -> Option<Gapless> {
    // UTF-16 has a zero beside every one of these letters.
    let text: Vec<u8> = comment.iter().copied().filter(|b| b.is_ascii_graphic() || *b == b' ').collect();
    let from = memchr::memmem::find(&text, b"iTunSMPB")? + 8;
    let numbers = std::str::from_utf8(&text[from..]).ok()?;
    let mut numbers = numbers.split_ascii_whitespace().skip(1).map(|n| i64::from_str_radix(n, 16).ok());
    let (delay, _, length) = (numbers.next()??, numbers.next()??, numbers.next()??);
    let sound = (0..100_000).contains(&delay) && (1..1 << 48).contains(&length);
    sound.then_some(Gapless { delay, length: Some(length) })
}

/// What the frame in front of an MP3 says, which holds no sound but the encoder's notes.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Notes {
    pub frames: Option<u32>,
    pub bytes: Option<u32>,
    /// Whether the encoder says that every frame has the same bitrate.
    pub even: bool,
    /// Where in the file, of 256, each hundredth of the song is.
    pub places: Option<[u8; 100]>,
    pub gapless: Option<Gapless>,
}

/// Reads the notes Xing's encoder, LAME and their like leave (`Xing`, `Info`), or Fraunhofer's
/// (`VBRI`).
pub(crate) fn notes(frame: &[u8]) -> Option<Notes> {
    let (head, _) = audio::mpeg_audio(frame)?;
    let first_version = frame[1] >> 3 & 3 == 3;
    let side = match (first_version, head.channels) {
        (true, 1) | (false, 2) => 17,
        (true, _) => 32,
        (false, _) => 9,
    };
    let at = 4 + side;
    if frame.get(36..40) == Some(b"VBRI") {
        let number = |at| be32(frame, at).filter(|n| *n > 0);
        return Some(Notes { frames: number(50), bytes: number(46), ..Notes::default() });
    }
    if !matches!(frame.get(at..at + 4)?, b"Xing" | b"Info") {
        return None;
    }
    let even = &frame[at..at + 4] == b"Info";
    let flags = be32(frame, at + 4)?;
    let mut at = at + 8;
    let mut number = |flag: u32| {
        let value = if flags & flag != 0 { be32(frame, at) } else { None };
        at += if flags & flag != 0 { 4 } else { 0 };
        value.filter(|n| *n > 0)
    };
    let (frames, bytes) = (number(1), number(2));
    let places = if flags & 4 != 0 { frame.get(at..at + 100).and_then(|p| p.try_into().ok()) } else { None };
    at += if flags & 4 != 0 { 100 } else { 0 } + if flags & 8 != 0 { 4 } else { 0 };
    // LAME's own, and what others write in its place: a name, and the two lengths behind it.
    let named = frame.get(at..at + 4).is_some_and(|name| name.iter().all(u8::is_ascii_alphanumeric));
    let lengths = frame.get(at + 21..at + 24).filter(|_| named);
    let gapless = lengths.map(|b| {
        let (delay, padding) =
            (i64::from(b[0]) << 4 | i64::from(b[1] >> 4), i64::from(b[1] & 15) << 8 | i64::from(b[2]));
        let whole = frames.map(|frames| i64::from(frames) * i64::from(head.samples) - delay - padding);
        Gapless { delay, length: whole.filter(|length| *length > 0) }
    });
    Some(Notes { frames, bytes, even, places, gapless })
}

/// What FLAC says before its frames.
pub(crate) struct Flac {
    /// `fLaC` and STREAMINFO.
    pub header: Vec<u8>,
    /// The samples in every frame, when all have as many; the most in one else.
    pub block: u32,
    /// The bytes of the smallest frame.
    pub smallest: u32,
    pub total: Option<u64>,
    /// Places in the file, from the first frame, by the sample that starts there.
    pub places: Vec<(u64, u64)>,
}

/// The largest table of places read; without one they are looked for.
const MAX_PLACES: u64 = 1 << 20;

/// Reads FLAC's metadata; `reader` is at the first frame then.
pub(crate) fn flac(reader: &mut Reader) -> Result<Flac> {
    let damaged = || Error::Format("FLAC without its beginning".into());
    reader.skip(4);
    let mut found: Option<Flac> = None;
    for _ in 0..10_000 {
        let head = *reader.peek(4)?.first_chunk::<4>().ok_or_else(damaged)?;
        let size = u64::from(u32::from_be_bytes([0, head[1], head[2], head[3]]));
        match (head[0] & 0x7F, &mut found) {
            (0, None) => {
                let block = reader.read(4 + size.min(34), 64)?;
                reader.skip(size.saturating_sub(34));
                let (_, _, _, total) = audio::flac_info(&block[4..]).ok_or_else(damaged)?;
                let mut header = audio::flac_header(&block).ok_or_else(damaged)?;
                header.truncate(42);
                let largest = u32::from(u16::from_be_bytes([block[6], block[7]])).max(16);
                let smallest = u32::from_be_bytes([0, block[8], block[9], block[10]]);
                let total = Some(total).filter(|total| *total > 0);
                found = Some(Flac { header, block: largest, smallest, total, places: Vec::new() });
            }
            (3, Some(flac)) if size <= MAX_PLACES => {
                reader.skip(4);
                let table = reader.read(size, MAX_PLACES)?;
                let places = table.as_chunks::<18>().0.iter().map(|place| {
                    let number = |at: usize| (0..8).fold(0u64, |n, i| n << 8 | u64::from(place[at + i]));
                    (number(0), number(8))
                });
                flac.places = places.filter(|(sample, _)| *sample != u64::MAX).collect();
                // One that isn't in order isn't one to go by.
                if !flac.places.is_sorted_by(|a, b| a.0 < b.0 && a.1 < b.1) {
                    flac.places.clear();
                }
            }
            (127, _) | (_, None) => return Err(damaged()),
            _ => reader.skip(4 + size),
        }
        if head[0] & 0x80 != 0 {
            return found.ok_or_else(damaged);
        }
    }
    Err(damaged())
}

/// What a WAV holds, and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Wav {
    pub codec: AudioCodec,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits: u32,
    pub first: u64,
    pub end: Option<u64>,
}

/// Reads a WAV's chunks up to its sound.
pub(crate) fn wav(reader: &mut Reader) -> Result<Wav> {
    let start = reader.position();
    let mut long = None;
    let mut format = None;
    reader.skip(12);
    for _ in 0..1000 {
        let head = reader.peek(8)?;
        if head.len() < 8 {
            break;
        }
        let size = le32(head, 4).unwrap_or(0);
        let name = [head[0], head[1], head[2], head[3]];
        let first = reader.position() + 8;
        let next = first + u64::from(size) + u64::from(size & 1);
        reader.consume(8);
        match &name {
            // Lengths past 32 bits.
            b"ds64" => {
                let data = reader.peek(16)?;
                long = le32(data, 8).zip(le32(data, 12)).map(|(low, high)| u64::from(high) << 32 | u64::from(low));
            }
            b"fmt " => format = Some(wave_format(reader.peek(size.min(40) as usize)?)?),
            b"data" => {
                let Some((codec, sample_rate, channels, bits)) = format else { break };
                let size = match size {
                    u32::MAX => long,
                    // Of what was written as it came nobody knew the length.
                    0 => None,
                    size => Some(u64::from(size)),
                };
                let end = size.map(|size| first.saturating_add(size));
                let end = match (end, reader.len()) {
                    (Some(end), Some(len)) => Some(end.min(len)),
                    (end, len) => end.or(len),
                };
                return Ok(Wav { codec, sample_rate, channels, bits, first, end });
            }
            _ => {}
        }
        if next <= start {
            break;
        }
        reader.seek(next);
    }
    Err(Error::Format("a WAV without sound".into()))
}

/// Whether what a WAV calls numbers, of 16 bits in stereo, is DTS as CDs have it, or anything else
/// the way it goes over a cable (IEC 61937): what starts its frames comes again a frame later.
pub(crate) fn is_surround(data: &[u8]) -> bool {
    const STARTS: [[u8; 4]; 5] = [
        [0xFE, 0x7F, 0x01, 0x80],
        [0x7F, 0xFE, 0x80, 0x01],
        // With 14 bits in every 16.
        [0xFF, 0x1F, 0x00, 0xE8],
        [0x1F, 0xFF, 0xE8, 0x00],
        [0x72, 0xF8, 0x1F, 0x4E],
    ];
    // DTS has frames of 512 to 2048 samples, AC-3 of 1536, and E-AC-3 takes the room of four.
    let frames = [512, 1024, 1536, 2048, 6144].map(|samples| samples * 4);
    STARTS.iter().any(|start| {
        let again = |at: usize| frames.iter().any(|frame| data[at..].get(*frame..frame + 4) == Some(start));
        memchr::memmem::find_iter(data, start).any(again)
    })
}

/// WAVEFORMATEX, and WAVEFORMATEXTENSIBLE: codec, rate, channels, bits.
fn wave_format(format: &[u8]) -> Result<(AudioCodec, u32, u32, u32)> {
    let short = |at: usize| format.get(at..at + 2).map(|b| u32::from(u16::from_le_bytes([b[0], b[1]])));
    let read = || {
        let kind = short(0)?;
        let kind = if kind == 0xFFFE { short(24)? } else { kind };
        Some((kind, le32(format, 4)?, short(2)?, short(14)?, short(12)?))
    };
    let (kind, rate, channels, bits, frame) = read().ok_or_else(|| Error::Format("a WAV of no format".into()))?;
    let codec = match (kind, bits) {
        (1, 8 | 16 | 24 | 32) => AudioCodec::Pcm,
        (3, 32 | 64) => AudioCodec::PcmFloat,
        _ => return Err(Error::Unsupported(format!("a WAV of format {kind} with {bits} bits"))),
    };
    if !(1..=32).contains(&channels) || !(1000..=768_000).contains(&rate) || frame != channels * bits / 8 {
        return Err(Error::Format("a WAV of no format".into()));
    }
    Ok((codec, rate, channels, bits))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_itunes_says() {
        let text = b"\x00eng\x00iTunSMPB\x00 00000000 00000210 00000A2C 0000000000A8ABF4 00000000 00000000\x00";
        let expected = Some(Gapless { delay: 0x210, length: Some(0xA8_ABF4) });
        assert_eq!(itunes(text), expected);
        let wide: Vec<u8> = text.iter().flat_map(|b| [*b, 0]).collect();
        assert_eq!(itunes(&wide), expected);
        assert_eq!(itunes(b"\x00eng\x00iTunNORM\x00 00000210 00000210 00000210 00000210"), None);
    }

    #[test]
    fn what_lame_says() {
        // MPEG-1 layer 3, 128 kbit/s, 44.1 kHz, stereo.
        let mut frame = vec![0xFF, 0xFB, 0x90, 0x00];
        frame.resize(417, 0);
        frame[36..44].copy_from_slice(b"Info\0\0\0\x0F");
        frame[44..48].copy_from_slice(&100u32.to_be_bytes());
        frame[48..52].copy_from_slice(&41_700u32.to_be_bytes());
        frame[156..165].copy_from_slice(b"LAME3.100");
        frame[177..180].copy_from_slice(&[0x24, 0x06, 0xF4]);
        let notes = notes(&frame).unwrap();
        assert_eq!((notes.frames, notes.bytes, notes.places), (Some(100), Some(41_700), Some([0; 100])));
        assert_eq!(notes.gapless, Some(Gapless { delay: 576, length: Some(115_200 - 576 - 1780) }));
        frame[156] = 0;
        assert_eq!(super::notes(&frame).unwrap().gapless, None);
        frame[36] = 0;
        assert_eq!(super::notes(&frame), None);
    }

    #[test]
    fn a_wav_of_more_than_two_channels() {
        let mut format = vec![0xFE, 0xFF, 6, 0];
        format.extend(48_000u32.to_le_bytes());
        format.extend((48_000u32 * 24).to_le_bytes());
        format.extend([24, 0, 32, 0, 22, 0, 32, 0, 0x3F, 0, 0, 0, 3, 0]);
        assert_eq!(wave_format(&format), Ok((AudioCodec::PcmFloat, 48_000, 6, 32)));
        format[24] = 0x55;
        assert!(matches!(wave_format(&format), Err(Error::Unsupported(_))));
        assert!(matches!(wave_format(&format[..10]), Err(Error::Format(_))));
    }
}

//! MPEG-TS' tables: which programs there are, and what each of their streams is.

use crate::bits::{Bits, Bytes};
use crate::{AudioCodec, Dovi, VideoCodec, dovi};

/// What a stream of a program carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Carries {
    Video(VideoCodec),
    Audio(AudioCodec),
    /// AAC in LATM.
    Latm,
    /// Blu-ray's PCM, with a header of its own.
    Lpcm,
    /// Sound that isn't read here, which still counts among the file's.
    OtherSound,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Entry {
    pub pid: u16,
    pub carries: Carries,
    pub language: Option<String>,
    pub dovi: Option<Dovi>,
}

/// A table being put together from the packets of its PID.
pub(crate) struct Section {
    /// Its kind, and the program it must be about where others' share the PID.
    kind: u8,
    program: Option<u16>,
    data: Vec<u8>,
    /// The last whole one: tables repeat many times a second.
    whole: Vec<u8>,
}

impl Section {
    pub fn of(kind: u8, program: Option<u16>) -> Section {
        Section { kind, program, data: Vec::new(), whole: Vec::new() }
    }

    /// Adds a packet's payload. True once a table is whole that differs from the last; it is in
    /// [`Section::table`] then.
    pub fn add(&mut self, payload: &[u8], starts: bool) -> bool {
        // Where one starts in it, the one before may go on until there.
        let next = payload.first().map_or(0, |pointer| usize::from(*pointer) + 1);
        let (rest, next) = match starts {
            true => (payload.get(1..next).unwrap_or_default(), payload.get(next..).unwrap_or_default()),
            false => (payload, &[][..]),
        };
        let mut news = false;
        if !self.data.is_empty() {
            self.data.extend_from_slice(rest);
            news = self.cut();
        }
        if starts {
            self.data.clear();
            self.data.extend_from_slice(next);
            news |= self.cut();
        }
        news
    }

    /// Takes the tables that are whole out of what came. Whether one differs from the last.
    fn cut(&mut self) -> bool {
        let (mut at, mut news) = (0, false);
        while let Some(head) = self.data.get(at..).and_then(<[u8]>::first_chunk::<3>) {
            if head[0] == 0xFF {
                // Nothing but filler follows.
                at = self.data.len();
                break;
            }
            let size = (usize::from(head[1] & 0x0F) << 8 | usize::from(head[2])) + 3;
            let Some(table) = self.data.get(at..at + size) else { break };
            at += size;
            // One that holds already, not from some time on.
            let holds = size >= 12 && table[0] == self.kind && table[5] & 1 == 1;
            let ours = holds && self.program.is_none_or(|program| program.to_be_bytes() == table[3..5]);
            if ours && table != self.whole && checksum(table) == 0 {
                self.whole = table.to_vec();
                news = true;
            }
        }
        self.data.drain(..at);
        news
    }

    /// The table without its header and its checksum.
    pub fn table(&self) -> &[u8] {
        self.whole.get(8..self.whole.len().saturating_sub(4)).unwrap_or_default()
    }
}

/// CRC-32 as MPEG-2 has it; 0 over a table with its checksum.
pub(crate) fn checksum(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte) << 24, |crc, _| crc << 1 ^ if crc >> 31 == 1 { 0x04C1_1DB7 } else { 0 })
    })
}

/// The programs by their numbers and the PIDs of their own tables, from the first table's body.
pub(crate) fn programs(table: &[u8]) -> impl Iterator<Item = (u16, u16)> + '_ {
    let entries = table.as_chunks::<4>().0.iter();
    let entries = entries.map(|e| (u16::from_be_bytes([e[0], e[1]]), u16::from_be_bytes([e[2], e[3]]) & 0x1FFF));
    entries.filter(|(program, _)| *program != 0)
}

/// The streams of a program's table that are video or sound. `disc` when the packets are a
/// Blu-ray disc's, which numbers some codecs its own way.
pub(crate) fn streams(table: &[u8], disc: bool) -> Option<Vec<Entry>> {
    let mut b = Bytes::new(table);
    b.skip(2)?;
    let length = usize::from(b.u16()? & 0x0FFF);
    let numbering = registration(b.take(length)?);
    let disc = disc || numbering.is_some_and(|r| r == *b"HDMV" || r == *b"HDPR");
    let cable = numbering == Some(*b"SCTE");
    let mut found = Vec::new();
    while let Some(kind) = b.u8() {
        let pid = b.u16()? & 0x1FFF;
        let length = usize::from(b.u16()? & 0x0FFF);
        let about = b.take(length.min(b.left()))?;
        let mut enhancement = false;
        let mut entry = Entry { pid, carries: Carries::OtherSound, language: language(about), dovi: None };
        for (tag, body) in descriptors(about) {
            if tag != 0xB0 {
                continue;
            }
            match dovi::record(body) {
                Some((record, true)) => entry.dovi = Some(record),
                // The enhancement layer of another stream, which nothing here decodes.
                Some((_, false)) => enhancement = true,
                None => {}
            }
        }
        if let Some(carries) = carried(kind, about, disc, cable).filter(|_| !enhancement) {
            entry.carries = carries;
            found.push(entry);
        }
    }
    Some(found)
}

/// What a stream of a kind carries; `about` is what is said beside it.
pub(crate) fn carried(kind: u8, about: &[u8], disc: bool, cable: bool) -> Option<Carries> {
    use AudioCodec::*;
    use Carries::*;
    Some(match kind {
        0x01 | 0x02 => Video(VideoCodec::Mpeg2),
        0x80 if !disc => Video(VideoCodec::Mpeg2),
        0x10 => Video(VideoCodec::Mpeg4),
        0x1B | 0x20 => Video(VideoCodec::H264),
        0x24 | 0x25 => Video(VideoCodec::Hevc),
        0xEA => Video(VideoCodec::Vc1),
        0x03 | 0x04 => Audio(Mp3),
        0x0F => Audio(Aac),
        0x11 => Latm,
        0x80 => Lpcm,
        0x81 => Audio(Ac3),
        0x85 | 0x86 | 0xA2 if disc => Audio(Dts),
        // Subtitles on American cable; files take the disc's numbers for sound.
        0x82 if !cable => Audio(Dts),
        0x8A => Audio(Dts),
        0x83 if !cable => Audio(TrueHd),
        0x84 | 0xA1 if disc => Audio(Eac3),
        0x87 => Audio(Eac3),
        // Named by what is said beside it.
        0x06 | 0x80.. => {
            let extended = |wanted| descriptors(about).any(|(tag, body)| tag == 0x7F && body.first() == Some(&wanted));
            let has = |wanted| descriptors(about).any(|(tag, _)| tag == wanted);
            match registration(about).as_ref() {
                Some(b"AC-3") => Audio(Ac3),
                Some(b"EAC3") => Audio(Eac3),
                Some(b"DTS1" | b"DTS2" | b"DTS3") => Audio(Dts),
                Some(b"HEVC") => Video(VideoCodec::Hevc),
                // Dolby Vision that is of no use to older players, which profile 9 has in H.264.
                Some(b"DOVI") => {
                    let record =
                        descriptors(about).find(|(tag, _)| *tag == 0xB0).and_then(|(_, body)| dovi::record(body));
                    let h264 = record.is_some_and(|(dovi, _)| dovi.profile == 9);
                    Video(if h264 { VideoCodec::H264 } else { VideoCodec::Hevc })
                }
                Some(b"VC-1") => Video(VideoCodec::Vc1),
                Some(b"Opus" | b"AC-4") => OtherSound,
                _ if kind != 0x06 => return None,
                _ if has(0x6A) => Audio(Ac3),
                _ if has(0x7A) => Audio(Eac3),
                _ if has(0x7B) => Audio(Dts),
                _ if extended(0x15) => OtherSound,
                _ => return None,
            }
        }
        _ => return None,
    })
}

/// The language that is said beside a stream.
pub(crate) fn language(about: &[u8]) -> Option<String> {
    let mut codes = descriptors(about).filter(|(tag, _)| *tag == 0x0A).filter_map(|(_, body)| {
        let code = body.get(..3).filter(|c| c.iter().all(u8::is_ascii_alphabetic))?;
        Some(String::from_utf8_lossy(code).to_ascii_lowercase())
    });
    codes.find(|code| code != "und")
}

fn descriptors(mut data: &[u8]) -> impl Iterator<Item = (u8, &[u8])> {
    std::iter::from_fn(move || {
        let (tag, size) = (*data.first()?, usize::from(*data.get(1)?));
        let body = data.get(2..2 + size)?;
        data = &data[2 + size..];
        Some((tag, body))
    })
}

fn registration(about: &[u8]) -> Option<[u8; 4]> {
    descriptors(about).find(|(tag, _)| *tag == 5)?.1.first_chunk().copied()
}

/// The channels, rate and bits of Blu-ray's PCM, from the four bytes before it.
pub(crate) fn lpcm(head: [u8; 4]) -> Option<(u32, u32, u32)> {
    let mut b = Bits::new(&head[2..]);
    let channels = [0, 1, 0, 2, 3, 3, 4, 4, 5, 6, 7, 8].get(b.read(4)? as usize).copied().filter(|n| *n > 0)?;
    let rate = match b.read(4)? {
        1 => 48_000,
        4 => 96_000,
        5 => 192_000,
        _ => return None,
    };
    let bits = match b.read(2)? {
        1 => 16,
        2 | 3 => 24,
        _ => return None,
    };
    Some((channels, rate, bits))
}

/// Blu-ray's PCM as the console takes it: little-endian, the channels in WAVE's order, and
/// without the silent one that makes their number even.
pub(crate) fn lpcm_made_over(data: &[u8], channels: u32, bits: u32) -> Vec<u8> {
    // The disc puts the low frequencies last.
    let order: &[usize] = match channels {
        6 => &[0, 1, 2, 5, 3, 4],
        7 => &[0, 1, 2, 4, 5, 3, 6],
        8 => &[0, 1, 2, 7, 4, 5, 3, 6],
        _ => &[0, 1, 2, 3, 4, 5, 6, 7],
    };
    let (channels, bytes) = (channels as usize, bits as usize / 8);
    let frame = channels.next_multiple_of(2) * bytes;
    let mut out = Vec::with_capacity(data.len());
    for frame in data.chunks_exact(frame) {
        for channel in &order[..channels] {
            let at = channel * bytes;
            out.extend(frame[at..at + bytes].iter().rev());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_checksum(mut table: Vec<u8>) -> Vec<u8> {
        let size = table.len() + 4 - 3;
        table[1] = 0xB0 | (size >> 8) as u8;
        table[2] = size as u8;
        let sum = checksum(&table);
        table.extend_from_slice(&sum.to_be_bytes());
        table
    }

    #[test]
    fn a_table_comes_in_parts_and_is_told_once() {
        let mut body = vec![2, 0, 0, 0, 1, 0xC1, 0, 0];
        body.extend((0..300).map(|n| n as u8));
        let table = with_checksum(body.clone());
        let mut section = Section::of(2, None);
        assert!(!section.add(&table[..100], false), "its beginning is missing");
        for (again, expected) in [(0, true), (1, false)] {
            assert!(!section.add(&[&[0], &table[..180]].concat(), true));
            assert_eq!(section.add(&table[180..], false), expected, "{again}");
        }
        assert_eq!(section.table(), &body[8..]);
        let mut damaged = table;
        damaged[50] ^= 1;
        assert!(!section.add(&[&[0], &damaged[..]].concat(), true));
        assert_eq!(section.table(), &body[8..]);
    }

    /// One packet may hold several, of which those of another kind, and one that is to hold later,
    /// are none of ours.
    #[test]
    fn a_table_among_others() {
        let table = |kind, holds: u8, says| with_checksum(vec![kind, 0, 0, 0, 1, 0xC0 | holds, 0, 0, says]);
        let mut section = Section::of(2, None);
        let others = [&[0][..], &table(0xC0, 1, 1), &table(2, 1, 2), &table(2, 0, 3), &table(0xC0, 1, 4), &[0xFF; 9]];
        assert!(section.add(&others.concat(), true));
        assert_eq!(section.table(), [2]);
        assert!(!section.add(&others.concat(), true));
        assert!(section.add(&[&[0][..], &table(2, 1, 5), &[0xFF; 2]].concat(), true));
        assert_eq!(section.table(), [5]);
    }

    #[test]
    fn what_streams_carry() {
        let stream = |kind: u8, pid: u16, about: &[u8]| {
            [&[kind, 0xE0 | (pid >> 8) as u8, pid as u8, 0xF0, about.len() as u8], about].concat()
        };
        let table = [
            &[0xE1, 0, 0xF0, 0][..],
            &stream(0x1B, 0x100, &[]),
            &stream(0x06, 0x101, &[0x0A, 4, b'D', b'E', b'U', 0, 0x6A, 1, 0]),
            &stream(0x06, 0x102, &[0x59, 1, 0]),
            &stream(0x86, 0x103, &[]),
            &stream(0x24, 0x104, &[0xB0, 5, 1, 0, 0x10, 0x35, 0x10]),
            &stream(0x24, 0x105, &[0xB0, 7, 1, 0, 0x0E, 0x36, 0xE0, 0x20, 0x10]),
        ];
        let table = table.concat();
        let found = streams(&table, false).unwrap();
        assert_eq!(found.iter().map(|e| e.pid).collect::<Vec<_>>(), [0x100, 0x101, 0x104]);
        assert_eq!(found[1].carries, Carries::Audio(AudioCodec::Ac3));
        assert_eq!(found[1].language.as_deref(), Some("deu"));
        assert_eq!(found[2].dovi.map(|d| (d.profile, d.level, d.compatibility)), Some((8, 6, 1)));
        let disc = streams(&table, true).unwrap();
        assert_eq!(disc.iter().map(|e| e.pid).collect::<Vec<_>>(), [0x100, 0x101, 0x103, 0x104]);
    }

    #[test]
    fn numbers_of_a_disc() {
        assert_eq!(lpcm([0, 0, 0x91, 0x40]), Some((6, 48_000, 16)));
        assert_eq!(lpcm([0, 0, 0x11, 0xC0]), Some((1, 48_000, 24)));
        assert_eq!(lpcm([0, 0, 0x01, 0x40]), None);
        let six: Vec<u8> = (1..=6).flat_map(|n| [n, 0]).collect();
        assert_eq!(lpcm_made_over(&six, 6, 16), [0, 1, 0, 2, 0, 3, 0, 6, 0, 4, 0, 5]);
        assert_eq!(lpcm_made_over(&[1, 2, 3, 0, 0, 0, 4, 5, 6, 0, 0, 0], 1, 24), [3, 2, 1, 6, 5, 4]);
    }
}

//! The MPEG-TS Pley writes into a channel's stream itself: sound kept apart
//! from its picture ([`super::audio`]), and segments that come as fragmented
//! MP4 ([`super::fmp4`]).

use pley_transcoder_api::ts::{PACKET, SYNC};

pub(super) type Packet = [u8; PACKET];

/// MPEG timestamps count 90,000 a second and wrap at 33 bits.
pub(super) const SECOND: u64 = 90_000;
pub(super) const TIME_MASK: u64 = (1 << 33) - 1;

/// The PES stream ids of the first MPEG audio stream, of the first video
/// stream, and of the private streams AC-3 comes as.
pub(super) const AUDIO_STREAM_ID: u8 = 0xc0;
pub(super) const VIDEO_STREAM_ID: u8 = 0xe0;
pub(super) const PRIVATE_STREAM_ID: u8 = 0xbd;
/// The stream type of ADTS AAC.
pub(super) const ADTS_AAC: u8 = 0x0f;

/// The sample rates an AAC header names by their index.
const SAMPLE_RATES: [u32; 13] =
    [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];

pub(super) fn sample_rate(index: u8) -> Option<u32> {
    SAMPLE_RATES.get(usize::from(index)).copied()
}

pub(super) fn sample_rate_index(rate: u32) -> Option<u8> {
    SAMPLE_RATES.iter().position(|&r| r == rate).map(|index| index as u8)
}

/// Begins a PES packet of the stream `id` in `out`: shown at `pts`, and
/// decoded at `dts` when that is another moment. `length` is that of what
/// follows; `None`, for a picture alone, says none.
pub(super) fn pes_header(out: &mut Vec<u8>, id: u8, pts: u64, dts: Option<u64>, length: Option<usize>) {
    let times = if dts.is_some() { 10 } else { 5 };
    let length = length.and_then(|n| u16::try_from(n + 3 + times).ok()).unwrap_or(0);
    out.extend_from_slice(&[0, 0, 1, id]);
    out.extend_from_slice(&length.to_be_bytes());
    // Data aligned; which times follow, and their bytes.
    out.extend_from_slice(&[0x84, if dts.is_some() { 0xc0 } else { 0x80 }, times as u8]);
    let mut time = |mark: u8, t: u64| {
        out.extend_from_slice(&[
            mark << 4 | 1 | ((t >> 29) & 0x0e) as u8,
            (t >> 22) as u8,
            0x01 | ((t >> 14) & 0xfe) as u8,
            (t >> 7) as u8,
            0x01 | ((t << 1) & 0xfe) as u8,
        ]);
    };
    match dts {
        Some(dts) => {
            time(3, pts);
            time(1, dts);
        }
        None => time(2, pts),
    }
}

/// What the first packet of a PES packet says besides.
pub(super) struct Start {
    /// A demuxer can start here.
    pub(super) keyframe: bool,
    /// The program clock.
    pub(super) clock: Option<u64>,
}

/// A PES packet cut into TS packets on `pid`, each given to `push`; the last
/// is filled out by its adaptation field.
pub(super) fn cut<E>(
    pes: &[u8],
    pid: u16,
    continuity: &mut u8,
    start: Option<&Start>,
    mut push: impl FnMut(Packet) -> Result<(), E>,
) -> Result<(), E> {
    let mut rest = pes;
    let mut start = start;
    let mut first = 0x40;
    while !rest.is_empty() {
        let mut p = [0xff; PACKET];
        p[0] = SYNC;
        p[1] = first | (pid >> 8) as u8;
        p[2] = pid as u8;
        // The bytes of the adaptation field that say something.
        let mut said = 0;
        if let Some(start) = start.take() {
            p[5] = if start.keyframe { 0x40 } else { 0 };
            said = 2;
            if let Some(t) = start.clock {
                p[5] |= 0x10;
                p[6..12].copy_from_slice(&[
                    (t >> 25) as u8,
                    (t >> 17) as u8,
                    (t >> 9) as u8,
                    (t >> 1) as u8,
                    ((t & 1) as u8) << 7 | 0x7e,
                    0,
                ]);
                said = 8;
            }
        }
        let take = rest.len().min(PACKET - 4 - said);
        let field = PACKET - 4 - take;
        p[3] = 0x10 | *continuity;
        if field > 0 {
            p[3] |= 0x20;
            p[4] = (field - 1) as u8;
            if said == 0 && field > 1 {
                p[5] = 0;
            }
        }
        p[PACKET - take..].copy_from_slice(&rest[..take]);
        push(p)?;
        *continuity = (*continuity + 1) & 0x0f;
        rest = &rest[take..];
        first = 0;
    }
    Ok(())
}

/// A stream of a program: its type, PID and descriptors.
pub(super) struct Named {
    pub(super) kind: u8,
    pub(super) pid: u16,
    pub(super) descriptors: &'static [u8],
}

/// A PAT naming one program, its PMT on `pmt`.
pub(super) fn pat(pmt: u16, continuity: u8) -> Packet {
    table(0, continuity, 0x00, 1, 0, &[0, 1, 0xe0 | (pmt >> 8) as u8, pmt as u8])
}

/// The program's PMT. `streams` are few enough for one packet.
pub(super) fn pmt(pid: u16, continuity: u8, version: u8, clock: u16, streams: &[Named]) -> Packet {
    let mut body = vec![0xe0 | (clock >> 8) as u8, clock as u8, 0xf0, 0];
    for s in streams {
        body.extend_from_slice(&[s.kind, 0xe0 | (s.pid >> 8) as u8, s.pid as u8, 0xf0, s.descriptors.len() as u8]);
        body.extend_from_slice(s.descriptors);
    }
    table(pid, continuity, 0x02, 1, version, &body)
}

/// A packet holding the one section of a table.
fn table(pid: u16, continuity: u8, id: u8, extension: u16, version: u8, body: &[u8]) -> Packet {
    let mut p = [0xff; PACKET];
    p[..5].copy_from_slice(&[SYNC, 0x40 | (pid >> 8) as u8, pid as u8, 0x10 | continuity, 0]);
    let length = 5 + body.len() + 4;
    let [high, low] = extension.to_be_bytes();
    p[5..13].copy_from_slice(&[id, 0xb0, length as u8, high, low, 0xc1 | version << 1, 0, 0]);
    let end = 13 + body.len();
    p[13..end].copy_from_slice(body);
    let crc = crc32(&p[5..end]);
    p[end..end + 4].copy_from_slice(&crc.to_be_bytes());
    p
}

/// The CRC that ends an MPEG-TS table section.
pub(super) fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xffff_ffffu32;
    for &byte in data {
        crc ^= u32::from(byte) << 24;
        for _ in 0..8 {
            crc = if crc & 0x8000_0000 != 0 { crc << 1 ^ 0x04c1_1db7 } else { crc << 1 };
        }
    }
    crc
}

#[cfg(test)]
mod tests {
    use pley_transcoder_api::ts;

    use super::*;

    #[test]
    fn a_pes_packet_is_cut_and_comes_back_whole() {
        // From a packet's leftovers of nothing to a byte short of one more.
        for length in (1..PACKET * 2).chain([5000]) {
            let pes: Vec<u8> = (0..length).map(|i| i as u8).collect();
            for start in [
                None,
                Some(Start { keyframe: true, clock: None }),
                Some(Start { keyframe: false, clock: Some(TIME_MASK) }),
            ] {
                let (mut continuity, mut packets) = (14, Vec::new());
                cut(&pes, 0x101, &mut continuity, start.as_ref(), |p| {
                    packets.push(p);
                    Ok::<_, ()>(())
                })
                .unwrap();
                let back: Vec<u8> = packets.iter().flat_map(|p| ts::payload(p).unwrap()).copied().collect();
                assert_eq!(back, pes);
                for (i, p) in packets.iter().enumerate() {
                    assert_eq!((p[0], p[2], p[3] & 0x0f), (SYNC, 1, (14 + i as u8) & 0x0f));
                    assert_eq!(p[1], if i == 0 { 0x41 } else { 0x01 });
                }
                let first = packets[0];
                if let Some(start) = &start {
                    assert_eq!(first[5], if start.keyframe { 0x40 } else { 0x10 });
                    if start.clock.is_some() {
                        assert_eq!(first[6..12], [0xff, 0xff, 0xff, 0xff, 0xfe, 0]);
                    }
                }
            }
        }
    }

    #[test]
    fn tables_name_the_program_and_its_streams() {
        let pat = pat(0x1000, 3);
        assert_eq!(ts::pmt_pid(&pat), Some(0x1000));
        let streams = [
            Named { kind: 0x1b, pid: 0x100, descriptors: &[] },
            Named { kind: 0x81, pid: 0x101, descriptors: b"\x05\x04AC-3" },
        ];
        let pmt = pmt(0x1000, 3, 2, 0x100, &streams);
        let section = &pmt[5..];
        let length = usize::from(section[2]);
        // A section and its CRC come to 0.
        assert_eq!(crc32(&section[..3 + length]), 0);
        assert_eq!(section[5], 0xc5, "version 2, current");
        assert_eq!(section[12..17], [0x1b, 0xe1, 0x00, 0xf0, 0]);
        assert_eq!(section[17..28], *b"\x81\xe1\x01\xf0\x06\x05\x04AC-3");
    }
}

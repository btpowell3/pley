//! What audio frames say of themselves: AAC (ADTS, LATM and its configuration), AC-3 and
//! E-AC-3, DTS, TrueHD, MPEG audio.

use crate::bits::{Bits, be32, le32};
use crate::{AudioCodec, FAR, SECOND, Ticks};

/// What one frame says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Frame {
    /// Its bytes, header included.
    pub size: usize,
    pub sample_rate: u32,
    pub channels: u32,
    /// The samples of each channel it decodes to.
    pub samples: u32,
    pub bitrate: Option<u32>,
    pub atmos: bool,
}

impl Frame {
    pub fn duration(&self) -> Ticks {
        samples(u64::from(self.samples), self.sample_rate)
    }
}

/// How long `n` samples last.
pub(crate) fn samples(n: u64, rate: u32) -> Ticks {
    if rate == 0 { 0 } else { (u128::from(n) * SECOND as u128 / u128::from(rate)) as Ticks }
}

/// When sample `n` starts, before 0 too.
pub(crate) fn time(n: i64, rate: u32) -> Ticks {
    if rate == 0 {
        return 0;
    }
    let time = (i128::from(n) * i128::from(SECOND)).div_euclid(i128::from(rate));
    time.clamp(i128::from(-FAR), i128::from(FAR)) as Ticks
}

/// How many samples a time holds, to the nearest.
pub(crate) fn count(ticks: Ticks, rate: u32) -> i64 {
    let doubled = 2 * i128::from(ticks) * i128::from(rate) + i128::from(SECOND);
    doubled.div_euclid(2 * i128::from(SECOND)) as i64
}

const AAC_RATES: [u32; 13] =
    [96_000, 88_200, 64_000, 48_000, 44_100, 32_000, 24_000, 22_050, 16_000, 12_000, 11_025, 8_000, 7_350];

/// What an AudioSpecificConfig says.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AacConfig {
    /// The rate frames are counted in (1024 samples each); the sound's own is twice it with SBR.
    pub core_rate: u32,
    pub sample_rate: u32,
    pub channels: u32,
    /// 960 or 1024.
    pub frame: u32,
}

impl AacConfig {
    pub fn duration(&self) -> Ticks {
        samples(u64::from(self.frame), self.core_rate)
    }
}

fn aac_rate(b: &mut Bits) -> Option<u32> {
    match b.read(4)? {
        15 => b.read(24),
        n => AAC_RATES.get(n as usize).copied(),
    }
}

fn aac_type(b: &mut Bits) -> Option<u32> {
    match b.read(5)? {
        31 => Some(32 + b.read(6)?),
        n => Some(n),
    }
}

fn aac_channels(configuration: u32) -> u32 {
    match configuration {
        1..=6 => configuration,
        7 | 12 | 14 => 8,
        11 => 7,
        _ => 0,
    }
}

/// Reads an AudioSpecificConfig.
pub(crate) fn aac_config(data: &[u8]) -> Option<AacConfig> {
    aac_config_bits(&mut Bits::new(data), data.len() * 8)
}

/// Reads an AudioSpecificConfig of `end` bits at most, wherever the bits stand.
fn aac_config_bits(b: &mut Bits, end: usize) -> Option<AacConfig> {
    let mut kind = aac_type(b)?;
    let core_rate = aac_rate(b).filter(|r| *r > 0)?;
    let configuration = b.read(4)?;
    let mut channels = aac_channels(configuration);
    let mut sample_rate = core_rate;
    let mut stereo = false;
    if kind == 5 || kind == 29 {
        stereo = kind == 29;
        sample_rate = aac_rate(b).filter(|r| *r > 0)?;
        kind = aac_type(b)?;
    }
    let mut frame = 1024;
    if matches!(kind, 1..=4 | 6 | 7 | 17 | 19..=23) {
        if b.flag()? {
            frame = 960;
        }
        if b.flag()? {
            b.skip(14)?;
        }
        b.flag()?;
        if configuration == 0 {
            channels = program_channels(b)?;
        }
        // SBR and PS said after everything else, for decoders that know neither.
        let mut late = b.clone();
        if sample_rate == core_rate
            && end >= late.position() + 16
            && late.read(11) == Some(0x2B7)
            && aac_type(&mut late) == Some(5)
            && late.flag() == Some(true)
        {
            if let Some(rate) = aac_rate(&mut late).filter(|r| *r > 0) {
                sample_rate = rate;
            }
            stereo = late.read(11) == Some(0x548) && late.flag() == Some(true);
        }
    }
    if stereo && channels == 1 {
        channels = 2;
    }
    (channels > 0).then_some(AacConfig { core_rate, sample_rate, channels, frame })
}

/// Counts the channels of a program config element.
fn program_channels(b: &mut Bits) -> Option<u32> {
    b.skip(4 + 2 + 4)?;
    let counts = [b.read(4)?, b.read(4)?, b.read(4)?];
    let low = b.read(2)?;
    let (data, coupling) = (b.read(3)?, b.read(4)?);
    for skip in [4, 4, 3] {
        if b.flag()? {
            b.skip(skip)?;
        }
    }
    let mut channels = low;
    for _ in 0..counts.iter().sum::<u32>() {
        channels += if b.flag()? { 2 } else { 1 };
        b.skip(4)?;
    }
    b.skip(4 * low as usize + 4 * data as usize + 5 * coupling as usize)?;
    b.align();
    let comment = b.read(8)?;
    b.skip(8 * comment as usize)?;
    Some(channels)
}

/// Writes the configuration of plain AAC.
pub(crate) fn write_aac_config(kind: u8, rate_index: u8, channels: u8) -> [u8; 2] {
    [kind << 3 | rate_index >> 1, rate_index << 7 | channels << 3]
}

/// The configuration of plain AAC-LC at `rate`, for a track that names none.
pub(crate) fn aac_lc(rate: u32, channels: u32) -> Option<[u8; 2]> {
    let index = AAC_RATES.iter().position(|r| *r == rate)?;
    let configuration = match channels {
        1..=6 => channels as u8,
        8 => 7,
        _ => return None,
    };
    Some(write_aac_config(2, index as u8, configuration))
}

/// Reads an ADTS header: its frame, the header's own bytes, and the configuration it stands for.
pub(crate) fn adts(data: &[u8]) -> Option<(Frame, usize, [u8; 2])> {
    let head = data.first_chunk::<7>()?;
    if head[0] != 0xFF || head[1] & 0xF6 != 0xF0 {
        return None;
    }
    let header = if head[1] & 1 == 1 { 7 } else { 9 };
    let index = head[2] >> 2 & 15;
    let sample_rate = *AAC_RATES.get(usize::from(index))?;
    let configuration = (head[2] & 1) << 2 | head[3] >> 6;
    let size = usize::from(head[3] & 3) << 11 | usize::from(head[4]) << 3 | usize::from(head[5] >> 5);
    let blocks = u32::from(head[6] & 3) + 1;
    if size <= header {
        return None;
    }
    let channels = aac_channels(u32::from(configuration)).max(1);
    let frame = Frame { size, sample_rate, channels, samples: 1024 * blocks, bitrate: None, atmos: false };
    Some((frame, header, write_aac_config((head[2] >> 6) + 1, index, configuration)))
}

/// AAC in LATM, inside LOAS frames, as European broadcasts carry it.
#[derive(Default)]
pub(crate) struct Latm {
    pub config: Vec<u8>,
    pub said: AacConfig,
    /// How the length of each frame is written: 0 when in bytes before it.
    length_type: u32,
    fixed: u32,
    other_data: u32,
    known: bool,
}

/// The bytes of a LOAS frame, its three-byte header included.
pub(crate) fn loas(data: &[u8]) -> Option<usize> {
    let head = data.first_chunk::<3>()?;
    let size = usize::from(head[1] & 0x1F) << 8 | usize::from(head[2]);
    (head[0] == 0x56 && head[1] & 0xE0 == 0xE0 && size > 0).then_some(size + 3)
}

impl Latm {
    /// The AAC frame in a LOAS frame.
    pub fn frame(&mut self, loas: &[u8]) -> Option<Vec<u8>> {
        let mut b = Bits::new(loas.get(3..)?);
        if !b.flag()? {
            self.known = false;
            self.known = self.configure(&mut b).is_some();
        }
        if !self.known {
            return None;
        }
        let bits = if self.length_type == 0 {
            let mut bytes = 0;
            loop {
                let more = b.read(8)?;
                bytes += more as usize;
                if more != 255 {
                    break;
                }
            }
            bytes * 8
        } else {
            (self.fixed as usize + 20) * 8
        };
        copy_bits(&mut b, bits)
    }

    fn configure(&mut self, b: &mut Bits) -> Option<()> {
        let version = b.read(1)?;
        if version == 1 && b.read(1)? == 1 {
            return None;
        }
        if version == 1 {
            latm_value(b)?;
        }
        // One program of one layer with one frame at a time, as broadcasts have it.
        if !b.flag()? || b.read(6)? != 0 || b.read(4)? != 0 || b.read(3)? != 0 {
            return None;
        }
        let length = if version == 1 { Some(latm_value(b)? as usize) } else { None };
        let from = b.clone();
        let start = b.position();
        self.said = aac_config_bits(b, length.map_or(0, |n| start + n))?;
        let used = b.position() - start;
        let bits = length.unwrap_or(used).max(used);
        b.skip(bits - used)?;
        self.config = copy_bits(&mut from.clone(), bits)?;
        self.length_type = b.read(3)?;
        match self.length_type {
            0 => {
                b.skip(8)?;
            }
            1 => self.fixed = b.read(9)?,
            _ => return None,
        }
        self.other_data = 0;
        if b.flag()? {
            if version == 1 {
                self.other_data = latm_value(b)?;
            } else {
                loop {
                    let more = b.flag()?;
                    self.other_data = self.other_data << 8 | b.read(8)?;
                    if !more {
                        break;
                    }
                }
            }
        }
        if b.flag()? {
            b.skip(8)?;
        }
        Some(())
    }
}

fn latm_value(b: &mut Bits) -> Option<u32> {
    let bytes = b.read(2)? as usize + 1;
    b.read(8 * bytes)
}

/// `bits` bits from wherever they stand, padded to whole bytes.
fn copy_bits(b: &mut Bits, bits: usize) -> Option<Vec<u8>> {
    if bits > b.left() {
        return None;
    }
    let mut out = Vec::with_capacity(bits.div_ceil(8));
    for _ in 0..bits / 32 {
        out.extend_from_slice(&b.read(32)?.to_be_bytes());
    }
    let rest = bits % 32;
    if rest > 0 {
        out.extend_from_slice(&(b.read(rest)? << (32 - rest)).to_be_bytes()[..rest.div_ceil(8)]);
    }
    Some(out)
}

const AC3_RATES: [u32; 3] = [48_000, 44_100, 32_000];
const AC3_CHANNELS: [u32; 8] = [2, 1, 2, 3, 3, 4, 4, 5];

/// Reads the header of an AC-3 or E-AC-3 syncframe; whether it is E-AC-3, and a dependent
/// substream of the frame before it.
pub(crate) fn ac3(data: &[u8]) -> Option<(Frame, bool, bool)> {
    const KBPS: [u32; 19] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384, 448, 512, 576, 640];
    if data.len() < 8 || data[..2] != [0x0B, 0x77] {
        return None;
    }
    let version = data[5] >> 3;
    if version <= 10 {
        let (rate, code) = (data[4] >> 6, usize::from(data[4] & 0x3F));
        let kbps = *KBPS.get(code / 2)?;
        let words = match rate {
            0 => 2 * kbps,
            1 => kbps * 96_000 / 44_100 + code as u32 % 2,
            2 => 3 * kbps,
            _ => return None,
        };
        let mode = data[6] >> 5;
        let mut b = Bits::new(&data[6..]);
        b.skip(3)?;
        if mode & 1 == 1 && mode != 1 {
            b.skip(2)?;
        }
        if mode & 4 != 0 {
            b.skip(2)?;
        }
        if mode == 2 {
            b.skip(2)?;
        }
        let low = u32::from(b.flag()?);
        // Versions 9 and 10 are at half and a quarter of the rate.
        let slower = u32::from(version.max(8) - 8);
        let frame = Frame {
            size: words as usize * 2,
            sample_rate: AC3_RATES[usize::from(rate)] >> slower,
            channels: AC3_CHANNELS[usize::from(mode)] + low,
            samples: 1536,
            bitrate: Some((kbps * 1000) >> slower),
            atmos: false,
        };
        return Some((frame, false, false));
    }
    if version > 16 {
        return None;
    }
    let mut b = Bits::new(&data[2..]);
    let kind = b.read(2)?;
    b.skip(3)?;
    let size = (b.read(11)? as usize + 1) * 2;
    let rate = b.read(2)?;
    let (sample_rate, blocks) = if rate == 3 {
        (*AC3_RATES.get(b.read(2)? as usize)? / 2, 6)
    } else {
        (AC3_RATES[rate as usize], [1, 2, 3, 6][b.read(2)? as usize])
    };
    let mode = b.read(3)?;
    let low = b.flag()?;
    let samples = blocks * 256;
    let bits_a_second = (size as u64 * 8 * u64::from(sample_rate) / u64::from(samples)) as u32;
    let mut frame = Frame {
        size,
        sample_rate,
        channels: AC3_CHANNELS[mode as usize] + u32::from(low),
        samples,
        bitrate: Some(bits_a_second),
        atmos: false,
    };
    b.skip(5)?;
    let dependent = kind == 1;
    if let Some((atmos, channels)) = eac3_rest(&mut b, kind, mode, low, blocks, rate) {
        frame.atmos = atmos;
        if dependent {
            frame.channels = channels.unwrap_or(0);
        }
    }
    Some((frame, true, dependent))
}

/// The rest of E-AC-3's bit stream information: whether it carries Atmos objects (JOC), and for
/// a dependent substream the channels it adds.
fn eac3_rest(b: &mut Bits, kind: u32, mode: u32, low: bool, blocks: u32, rate: u32) -> Option<(bool, Option<u32>)> {
    for _ in 0..if mode == 0 { 2 } else { 1 } {
        b.skip(5)?;
        if b.flag()? {
            b.skip(8)?;
        }
    }
    let mut channels = None;
    if kind == 1 && b.flag()? {
        let map = b.read(16)?;
        // Those past the five of the independent substream, which the others stand in for: pairs
        // of rear and of height channels.
        let pairs: u32 = [10, 9, 6, 5, 4, 2].iter().map(|bit| map >> bit & 1).sum();
        let singles: u32 = [8, 7, 3, 1].iter().map(|bit| map >> bit & 1).sum();
        channels = Some(2 * pairs + singles);
    }
    if b.flag()? {
        if mode > 2 {
            b.skip(2)?;
        }
        if mode & 1 == 1 && mode > 2 {
            b.skip(6)?;
        }
        if mode & 4 != 0 {
            b.skip(6)?;
        }
        if low && b.flag()? {
            b.skip(5)?;
        }
        if kind == 0 {
            for _ in 0..if mode == 0 { 2 } else { 1 } {
                if b.flag()? {
                    b.skip(6)?;
                }
            }
            if b.flag()? {
                b.skip(6)?;
            }
            match b.read(2)? {
                1 => b.skip(5)?,
                2 => b.skip(12)?,
                3 => {
                    let bytes = b.read(5)? as usize + 2;
                    b.skip(8 * bytes)?;
                }
                _ => {}
            }
            if mode < 2 {
                for _ in 0..if mode == 0 { 2 } else { 1 } {
                    if b.flag()? {
                        b.skip(14)?;
                    }
                }
            }
            if b.flag()? {
                if blocks == 1 {
                    b.skip(5)?;
                } else {
                    for _ in 0..blocks {
                        if b.flag()? {
                            b.skip(5)?;
                        }
                    }
                }
            }
        }
    }
    if b.flag()? {
        b.skip(3 + 1 + 1)?;
        if mode == 2 {
            b.skip(4)?;
        }
        if mode >= 6 {
            b.skip(2)?;
        }
        for _ in 0..if mode == 0 { 2 } else { 1 } {
            if b.flag()? {
                b.skip(8)?;
            }
        }
        if rate < 3 {
            b.skip(1)?;
        }
    }
    if kind == 0 && blocks != 6 {
        b.skip(1)?;
    }
    if kind == 2 && (blocks == 6 || b.flag()?) {
        b.skip(6)?;
    }
    let mut atmos = false;
    if b.flag()? {
        let more = b.read(6)?;
        if more >= 1 {
            b.skip(7)?;
            atmos = b.flag()?;
        }
    }
    Some((atmos, channels))
}

/// Reads the core of a DTS frame, and the size of all of it with its extension (DTS-HD's).
pub(crate) fn dts(data: &[u8]) -> Option<Frame> {
    const RATES: [u32; 16] =
        [0, 8_000, 16_000, 32_000, 0, 0, 11_025, 22_050, 44_100, 0, 0, 12_000, 24_000, 48_000, 96_000, 192_000];
    const KBPS: [u32; 25] = [
        32, 56, 64, 96, 112, 128, 192, 224, 256, 320, 384, 448, 512, 576, 640, 768, 960, 1024, 1152, 1280, 1344, 1408,
        1411, 1472, 1536,
    ];
    const CHANNELS: [u32; 16] = [1, 2, 2, 2, 2, 3, 3, 4, 4, 5, 6, 6, 6, 7, 8, 8];
    if be32(data, 0)? != 0x7FFE_8001 {
        // DTS Express and lossless streams without a core start with the extension.
        let size = dts_extension(data)?;
        return Some(Frame { size, sample_rate: 48_000, channels: 0, samples: 512, bitrate: None, atmos: false });
    }
    let mut b = Bits::new(&data[4..]);
    b.skip(1 + 5 + 1)?;
    let blocks = b.read(7)? + 1;
    let core = b.read(14)? as usize + 1;
    let mode = b.read(6)? as usize;
    let rate = b.read(4)? as usize;
    let bits = b.read(5)? as usize;
    b.skip(1 + 1 + 1 + 1 + 1 + 3 + 1 + 1)?;
    let low = b.read(2)?;
    if core < 96 || RATES[rate] == 0 {
        return None;
    }
    // The extension starts at a multiple of four bytes.
    let aligned = core.next_multiple_of(4);
    let extension = data.get(aligned..).and_then(dts_extension).map(|n| aligned + n);
    Some(Frame {
        size: extension.unwrap_or(core),
        sample_rate: RATES[rate],
        channels: CHANNELS.get(mode).copied().unwrap_or(6) + u32::from(low == 1 || low == 2),
        samples: blocks * 32,
        bitrate: KBPS.get(bits).map(|k| k * 1000),
        atmos: false,
    })
}

/// The size of a DTS extension substream.
pub(crate) fn dts_extension(data: &[u8]) -> Option<usize> {
    if be32(data, 0)? != 0x6458_2025 {
        return None;
    }
    let mut b = Bits::new(&data[4..]);
    b.skip(8 + 2)?;
    let size = if b.flag()? {
        b.skip(12)?;
        b.read(20)?
    } else {
        b.skip(8)?;
        b.read(16)?
    };
    Some(size as usize + 1)
}

/// Reads a TrueHD access unit; its rate and channels are said only by one with a major sync.
pub(crate) fn truehd(data: &[u8]) -> Option<(usize, Option<Frame>)> {
    let head = data.first_chunk::<8>()?;
    let size = (usize::from(head[0] & 0x0F) << 8 | usize::from(head[1])) * 2;
    if size < 4 {
        return None;
    }
    if head[4..] != [0xF8, 0x72, 0x6F, 0xBA] {
        return Some((size, None));
    }
    let mut b = Bits::new(data.get(8..)?);
    let rate = match b.read(4)? {
        n @ 0..=2 => 48_000 << n,
        n @ 8..=10 => 44_100 << (n - 8),
        _ => return None,
    };
    b.skip(4)?;
    b.skip(2 + 2)?;
    let six = b.read(5)?;
    b.skip(2)?;
    let eight = b.read(13)?;
    b.skip(16 + 16 + 16)?;
    b.flag()?;
    let peak = b.read(15)?;
    let substreams = b.read(4)?;
    b.skip(2 + 2)?;
    let info = b.read(8)?;
    let frame = Frame {
        size,
        sample_rate: rate,
        channels: truehd_channels(if eight != 0 { eight } else { six }),
        samples: 40 * (rate / if rate % 48_000 == 0 { 48_000 } else { 44_100 }),
        bitrate: Some((u64::from(peak) * u64::from(rate) / 16) as u32),
        atmos: substreams == 4 && info & 0x80 != 0,
    };
    Some((size, Some(frame)))
}

/// Channels of a TrueHD presentation: some of the speakers' bits stand for two.
fn truehd_channels(map: u32) -> u32 {
    const COUNTS: [u32; 13] = [2, 1, 1, 2, 2, 2, 2, 1, 1, 2, 2, 1, 1];
    COUNTS.iter().enumerate().filter(|(bit, _)| map >> bit & 1 == 1).map(|(_, n)| n).sum()
}

/// Reads an MPEG audio header; its layer besides.
pub(crate) fn mpeg_audio(data: &[u8]) -> Option<(Frame, u8)> {
    const KBPS: [[u32; 15]; 5] = [
        [0, 32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384],
        [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320],
        [0, 32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256],
        [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160],
    ];
    let head = be32(data, 0)?;
    if head >> 21 != 0x7FF {
        return None;
    }
    let version = head >> 19 & 3;
    let layer = 4 - (head >> 17 & 3);
    let (rate, index) = ((head >> 12 & 15) as usize, (head >> 10 & 3) as usize);
    if version == 1 || layer == 4 || index == 3 || rate == 0 || rate == 15 {
        return None;
    }
    let first = version == 3;
    let sample_rate = [44_100, 48_000, 32_000][index]
        >> if first {
            0
        } else if version == 2 {
            1
        } else {
            2
        };
    let row = match (first, layer) {
        (true, 1) => 0,
        (true, 2) => 1,
        (true, _) => 2,
        (false, 1) => 3,
        (false, _) => 4,
    };
    let bitrate = KBPS[row][rate] * 1000;
    let padding = head >> 9 & 1;
    let samples = match (layer, first) {
        (1, _) => 384,
        (3, false) => 576,
        _ => 1152,
    };
    let size = if layer == 1 {
        (12 * bitrate / sample_rate + padding) * 4
    } else {
        samples / 8 * bitrate / sample_rate + padding
    };
    let channels = if head >> 6 & 3 == 3 { 1 } else { 2 };
    let frame = Frame { size: size as usize, sample_rate, channels, samples, bitrate: Some(bitrate), atmos: false };
    Some((frame, layer as u8))
}

/// How long an Opus packet lasts, in samples at 48 kHz.
pub(crate) fn opus_samples(packet: &[u8]) -> Option<u32> {
    let first = *packet.first()?;
    let size = match first >> 3 {
        n @ 0..=11 => [480, 960, 1920, 2880][usize::from(n % 4)],
        n @ 12..=15 => [480, 960][usize::from(n % 2)],
        n => [120, 240, 480, 960][usize::from(n % 4)],
    };
    let count = match first & 3 {
        0 => 1,
        1 | 2 => 2,
        _ => u32::from(packet.get(1)? & 0x3F),
    };
    Some(size * count).filter(|n| (1..=5760).contains(n))
}

/// What FLAC's STREAMINFO says: rate, channels, bits, and the samples in all.
pub(crate) fn flac_info(info: &[u8]) -> Option<(u32, u32, u32, u64)> {
    let mut b = Bits::new(info.get(10..18)?);
    let rate = b.read(20)?;
    let (channels, bits) = (b.read(3)? + 1, b.read(5)? + 1);
    let total = u64::from(b.read(4)?) << 32 | u64::from(b.read(32)?);
    (rate > 0).then_some((rate, channels, bits, total))
}

/// FLAC's header for its decoder, from the metadata that follows `fLaC`: STREAMINFO alone, since
/// pictures and tags are no matter for one.
pub(crate) fn flac_header(metadata: &[u8]) -> Option<Vec<u8>> {
    let info = metadata.get(..38).filter(|m| m[0] & 0x7F == 0 && m[1..4] == [0, 0, 34])?;
    let mut header = b"fLaC".to_vec();
    header.extend_from_slice(info);
    header[4] |= 0x80;
    Some(header)
}

/// ALAC's magic cookie, with or without the header QuickTime puts before it.
pub(crate) fn alac_cookie(data: &[u8]) -> Option<&[u8]> {
    let data = if data.get(4..8) == Some(b"alac") { data.get(12..)? } else { data };
    // Four bytes of version and flags, when the box is kept whole.
    let data = if data.len() == 28 { &data[4..] } else { data };
    data.get(..24).filter(|cookie| cookie[9] > 0)
}

/// What Vorbis' first header says: channels and rate.
pub(crate) fn vorbis_info(header: &[u8]) -> Option<(u32, u32)> {
    let rest = header.strip_prefix(b"\x01vorbis")?;
    let channels = u32::from(*rest.get(4)?);
    let rate = le32(rest, 5)?;
    (rate > 0 && channels > 0).then_some((channels, rate))
}

/// How long Vorbis' packets last, which takes their blocks' sizes from the headers and the
/// packet before.
pub(crate) struct Vorbis {
    /// A short block's samples, and a long one's.
    blocks: [u32; 2],
    /// Whether each mode is of long blocks, and how many bits name one.
    long: Vec<bool>,
    bits: u32,
    before: Option<u32>,
}

impl Vorbis {
    /// From the three headers as [`vorbis_headers`] takes them.
    pub fn new(headers: &[u8]) -> Option<Vorbis> {
        let [info, _, setup] = vorbis_headers(headers)?;
        let sizes = *info.get(28)?;
        let blocks = [1 << (sizes & 15), 1 << (sizes >> 4)];
        let long = vorbis_modes(setup)?;
        let bits = (long.len() - 1).checked_ilog2().map_or(0, |n| n + 1);
        Some(Vorbis { blocks, long, bits, before: None })
    }

    /// The samples a packet adds: the first one after a gap none, since it only prepares the next.
    pub fn samples(&mut self, packet: &[u8]) -> Option<u32> {
        let first = *packet.first().filter(|b| *b & 1 == 0)?;
        let mode = usize::from(first >> 1 & ((1u16 << self.bits) - 1) as u8);
        let block = self.blocks[usize::from(*self.long.get(mode)?)];
        Some(self.before.replace(block).map_or(0, |before| (before + block) / 4))
    }

    pub fn after_gap(&mut self) {
        self.before = None;
    }
}

/// Vorbis' three headers, which Matroska keeps one behind the other with the sizes of the first
/// two before them: as many bytes of 255 as fit in one, and the rest.
pub(crate) fn vorbis_headers(data: &[u8]) -> Option<[&[u8]; 3]> {
    let (2, mut rest) = data.split_first().map(|(count, rest)| (*count, rest))? else { return None };
    let mut size = || {
        let more = rest.iter().position(|byte| *byte < 255)?;
        let size = more * 255 + usize::from(rest[more]);
        rest = &rest[more + 1..];
        Some(size)
    };
    let (first, second) = (size()?, size()?);
    let (first, rest) = rest.split_at_checked(first)?;
    let (second, third) = rest.split_at_checked(second)?;
    Some([first, second, third])
}

/// Which modes of Vorbis' third header are of long blocks. They come last in it, after tables
/// that take a decoder to read past: they are read from the end, where a mode is known by the
/// zeros it holds, and their beginning by their count.
fn vorbis_modes(setup: &[u8]) -> Option<Vec<bool>> {
    const MODE: usize = 1 + 16 + 16 + 8;
    let last = setup.iter().rposition(|b| *b != 0)?;
    let field = |at: usize, bits: usize| {
        (0..bits).fold(0u32, |n, bit| n | u32::from(setup[(at + bit) / 8] >> ((at + bit) % 8) & 1) << bit)
    };
    // After the last mode there is one bit set, and nothing.
    let end = last * 8 + 7 - setup[last].leading_zeros() as usize;
    let mut found = None;
    for count in 1..=64 {
        let Some(at) = end.checked_sub(count * MODE).filter(|at| *at >= 6) else { break };
        if field(at + 1, 32) != 0 || field(at + 33, 8) > 63 {
            break;
        }
        if field(at - 6, 6) as usize + 1 == count {
            found = Some((0..count).map(|n| field(at + n * MODE, 1) == 1).collect());
        }
    }
    found
}

/// The size of a FLAC frame's blocks in samples, its number (of the frame when all are as large,
/// else of its first sample) and its header's length; none for what isn't the start of one.
pub(crate) fn flac_frame(data: &[u8]) -> Option<(u32, u64, usize)> {
    if data.len() < 6 || data[0] != 0xFF || data[1] & 0xFE != 0xF8 || data[3] & 1 != 0 || data[3] >> 4 > 10 {
        return None;
    }
    let (block, rate) = (data[2] >> 4, data[2] & 15);
    if block == 0 || rate == 15 {
        return None;
    }
    // The number, written as UTF-8 writes characters, up to 36 bits.
    let more = match data[4].leading_ones() as usize {
        0 => 0,
        n @ 2..=7 => n - 1,
        _ => return None,
    };
    let mut number = u64::from(data[4]) & (0x7F >> if more == 0 { 0 } else { more + 1 });
    for byte in data.get(5..5 + more)? {
        number = number << 6 | u64::from(byte & 0x3F);
    }
    let mut at = 5 + more;
    let samples = match block {
        1 => 192,
        2..=5 => 144 << block,
        6 => u32::from(*data.get(at)?) + 1,
        7 => u32::from(u16::from_be_bytes([*data.get(at)?, *data.get(at + 1)?])) + 1,
        n => 1 << n,
    };
    at += match block {
        6 => 1,
        7 => 2,
        _ => 0,
    };
    at += match rate {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    let mut check = 0u8;
    for byte in data.get(..at)? {
        check ^= byte;
        for _ in 0..8 {
            check = check << 1 ^ if check & 0x80 != 0 { 7 } else { 0 };
        }
    }
    (*data.get(at)? == check).then_some((samples, number, at + 1))
}

/// The samples of an ALAC frame that isn't of the usual size.
pub(crate) fn alac_short(frame: &[u8]) -> Option<u32> {
    let mut b = Bits::new(frame);
    b.skip(3 + 4 + 12)?;
    let sized = b.flag()?;
    b.skip(3)?;
    if sized { b.read(32) } else { None }
}

/// What data that should hold frames of sound starts with.
pub(crate) enum Cut {
    /// A whole frame, and how much of it is a header its decoder doesn't take.
    Frame(Frame, usize),
    /// Too little to tell, or for the whole frame.
    More,
    /// No frame.
    None,
}

/// Cuts a frame off the front of a stream of `codec`; `last` when no more follows `data`.
pub(crate) fn cut(codec: AudioCodec, data: &[u8], last: bool) -> Cut {
    // As much as headers take, and TrueHD's longest.
    let short = data.len() < 32;
    let more = || if last { Cut::None } else { Cut::More };
    let frame = match codec {
        AudioCodec::Aac => adts(data).map(|(frame, header, _)| (frame, header)),
        AudioCodec::Mp3 | AudioCodec::Mp2 => mpeg_audio(data).map(|(frame, _)| (frame, 0)),
        AudioCodec::Ac3 | AudioCodec::Eac3 => match ac3(data) {
            // To plain AC-3 nothing is added where E-AC-3 isn't named: there is no need to wait for it.
            Some((_, enhanced, _)) => match ac3_unit(data, last || !enhanced && codec == AudioCodec::Ac3) {
                Some((size, frame, _)) => Some((Frame { size, ..frame }, 0)),
                None => return more(),
            },
            None => None,
        },
        AudioCodec::Dts => match dts(data) {
            // Its extension shows only behind it.
            Some(frame) if !last && data.len() < frame.size + 32 => return Cut::More,
            found => found.map(|frame| (frame, 0)),
        },
        AudioCodec::TrueHd => truehd(data).map(|(size, frame)| {
            let quiet = Frame { size, sample_rate: 48_000, samples: 40, ..Frame::default() };
            (Frame { size, ..frame.unwrap_or(quiet) }, 0)
        }),
        _ => None,
    };
    match frame {
        Some((frame, header)) if frame.size > header && frame.size <= data.len() => Cut::Frame(frame, header),
        Some((frame, _)) if frame.size > data.len() => more(),
        None if short => more(),
        _ => Cut::None,
    }
}

pub(crate) fn cut_loas(data: &[u8], last: bool) -> Cut {
    match loas(data) {
        Some(size) if size <= data.len() => Cut::Frame(Frame { size, ..Frame::default() }, 0),
        None if data.len() >= 3 => Cut::None,
        _ if last => Cut::None,
        _ => Cut::More,
    }
}

/// How far on in `data` a frame of `codec` may start.
pub(crate) fn sync(codec: AudioCodec, data: &[u8]) -> usize {
    let found = match codec {
        AudioCodec::Ac3 | AudioCodec::Eac3 => memchr::memchr(0x0B, data),
        AudioCodec::Dts => memchr::memchr2(0x7F, 0x64, data),
        AudioCodec::TrueHd => {
            let found = memchr::memmem::find(data.get(4..).unwrap_or_default(), &[0xF8, 0x72, 0x6F, 0xBA]);
            // The rest may hold the beginning of one.
            return found.unwrap_or(data.len().saturating_sub(7));
        }
        _ => memchr::memchr(0xFF, data),
    };
    found.unwrap_or(data.len())
}

pub(crate) fn sync_loas(data: &[u8]) -> usize {
    memchr::memchr(0x56, data).unwrap_or(data.len())
}

/// Puts AC-3 frames that belong together in one sample: an independent substream, plain AC-3 on
/// some discs, with those of E-AC-3 that depend on it. The bytes of the first sample in `data`,
/// what it says, and whether any is E-AC-3; none when `data` ends before it does.
pub(crate) fn ac3_unit(data: &[u8], last: bool) -> Option<(usize, Frame, bool)> {
    let (mut first, mut enhanced, _) = ac3(data)?;
    let mut end = first.size;
    if end > data.len() {
        return None;
    }
    // No more than eight can belong to one.
    for _ in 0..8 {
        match data.get(end..) {
            Some(rest) if rest.len() >= 8 => match ac3(rest) {
                Some((more, true, true)) => {
                    end += more.size;
                    if end > data.len() {
                        return None;
                    }
                    enhanced = true;
                    first.channels += more.channels;
                    first.atmos |= more.atmos;
                    first.bitrate = first.bitrate.zip(more.bitrate).map(|(a, b)| a.saturating_add(b));
                }
                _ => break,
            },
            // Whether more belongs to it shows only with what follows.
            _ if !last => return None,
            _ => break,
        }
    }
    Some((end, first, enhanced))
}

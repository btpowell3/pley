//! What a video stream says of its own pictures, whatever its codec, and how that goes with
//! what its container says.

use crate::bits::Bits;
use crate::nal::{Unit, unescape, unit, units};
use crate::{Color, Hdr10, VideoCodec, avc, hevc};

/// What a stream's own headers say.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Picture {
    pub codec: VideoCodec,
    pub width: u32,
    pub height: u32,
    pub par: Option<(u32, u32)>,
    pub fps: Option<(u32, u32)>,
    pub interlaced: bool,
    pub bit_depth: u8,
    pub profile: Option<u32>,
    pub level: Option<u32>,
    pub color: Color,
}

/// What the messages beside the pictures say.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Messages {
    pub mastering: Option<Hdr10>,
    pub light: Option<(u16, u16)>,
    pub hdr10plus: bool,
    /// The transfer to go by instead of the parameter set's (HLG's, in a stream that names an
    /// SDR one for older players).
    pub transfer: Option<u8>,
    /// Decoding can start here though no slice says so (H.264's recovery point).
    pub recovery: bool,
}

impl Messages {
    /// HDR10's metadata, with what its container says of the half that no message holds.
    pub fn hdr10(&self, said: Option<Hdr10>) -> Option<Hdr10> {
        if self.mastering.is_none() && self.light.is_none() {
            return said;
        }
        let said = said.unwrap_or_default();
        let (max_cll, max_fall) = self.light.unwrap_or((said.max_cll, said.max_fall));
        Some(Hdr10 { max_cll, max_fall, ..self.mastering.unwrap_or(said) })
    }

    /// Reads the messages of an SEI unit (with its header).
    pub fn read(&mut self, codec: VideoCodec, sei: &[u8]) {
        let header = if codec == VideoCodec::H264 { 1 } else { 2 };
        // Those looked for are short and come early; captions and the like are passed over.
        let body = unescape(sei.get(header..).unwrap_or_default(), 4096);
        let mut rest = &body[..];
        while rest.len() > 2 {
            let kind = sum(&mut rest);
            let size = sum(&mut rest);
            let (message, after) = rest.split_at(size.min(rest.len()));
            rest = after;
            self.message(kind, message);
        }
    }

    fn message(&mut self, kind: usize, data: &[u8]) {
        match kind {
            4 => self.hdr10plus |= is_hdr10plus(data),
            6 => self.recovery = true,
            137 => self.mastering = mastering(data),
            144 => {
                let mut b = Bits::new(data);
                if let (Some(cll), Some(fall)) = (b.read(16), b.read(16)) {
                    self.light = Some((cll as u16, fall as u16));
                }
            }
            147 => self.transfer = data.first().copied(),
            _ => {}
        }
    }
}

/// A number written as a run of bytes, all but the last 255.
fn sum(rest: &mut &[u8]) -> usize {
    let mut n = 0;
    while let Some((first, after)) = rest.split_first() {
        *rest = after;
        n += usize::from(*first);
        if *first != 0xFF {
            break;
        }
    }
    n
}

/// Whether a registered user data message (ITU-T T.35, from its country code on) is HDR10+'s:
/// the United States, Samsung's provider code, SMPTE ST 2094-40.
pub(crate) fn is_hdr10plus(data: &[u8]) -> bool {
    matches!(data, [0xB5, 0x00, 0x3C, 0x00, 0x01, 0x04, ..])
}

/// SMPTE ST 2086 as HEVC's SEI and MP4's `mdcv` write it: green, blue, red, white, luminances.
pub(crate) fn mastering(data: &[u8]) -> Option<Hdr10> {
    let mut b = Bits::new(data);
    let mut point = || Some((b.read(16)? as u16, b.read(16)? as u16));
    let (green, blue, red, white) = (point()?, point()?, point()?, point()?);
    let (max_luminance, min_luminance) = (b.read(32)?, b.read(32)?);
    Some(Hdr10 { red, green, blue, white, max_luminance, min_luminance, max_cll: 0, max_fall: 0 })
}

/// What an H.264 or HEVC sample (or its header), with start codes, says of the stream.
#[derive(Default)]
pub(crate) struct Learned {
    pub picture: Option<Picture>,
    pub messages: Messages,
    /// The parameter sets, with start codes, and whether every kind is there.
    pub header: Vec<u8>,
    pub complete: bool,
}

pub(crate) fn learn(codec: VideoCodec, data: &[u8]) -> Learned {
    let mut learned = Learned::default();
    let mut kinds: Vec<u8> = Vec::new();
    for (from, to) in units(data) {
        let body = &data[from..to];
        let kind = unit(codec, body);
        match kind {
            Unit::Sequence | Unit::Parameters => {
                if !kinds.contains(&body[0]) {
                    kinds.push(body[0]);
                }
                learned.header.extend_from_slice(&crate::nal::START_CODE);
                learned.header.extend_from_slice(body);
                if kind == Unit::Sequence && learned.picture.is_none() {
                    learned.picture =
                        if codec == VideoCodec::H264 { avc::sequence(body) } else { hevc::sequence(body) };
                }
            }
            Unit::Sei => learned.messages.read(codec, body),
            _ => {}
        }
    }
    learned.complete = kinds.len() >= if codec == VideoCodec::H264 { 2 } else { 3 };
    learned
}

/// The sample aspect ratio, H.264's and HEVC's alike; none when it isn't said.
#[allow(clippy::option_option)]
pub(crate) fn aspect_ratio(b: &mut Bits) -> Option<Option<(u32, u32)>> {
    const NAMED: [(u32, u32); 17] = [
        (0, 0),
        (1, 1),
        (12, 11),
        (10, 11),
        (16, 11),
        (40, 33),
        (24, 11),
        (20, 11),
        (32, 11),
        (80, 33),
        (18, 11),
        (15, 11),
        (64, 33),
        (160, 99),
        (4, 3),
        (3, 2),
        (2, 1),
    ];
    let named = b.read(8)? as usize;
    let par = if named == 255 { (b.read(16)?, b.read(16)?) } else { NAMED.get(named).copied().unwrap_or_default() };
    Some(Some(par).filter(|(w, h)| *w > 0 && *h > 0))
}

/// A fraction in its lowest terms.
pub(crate) fn reduced((a, b): (u64, u64)) -> (u32, u32) {
    let (mut x, mut y) = (a, b);
    while y > 0 {
        (x, y) = (y, x % y);
    }
    let (mut a, mut b) = (a / x.max(1), b / x.max(1));
    while a > u64::from(u32::MAX) || b > u64::from(u32::MAX) {
        (a, b) = (a >> 1, b >> 1);
    }
    (a as u32, b as u32)
}

/// Frames a second from the time a frame lasts, as the rates video is made at: containers round
/// their times. None for what is no frame rate.
pub(crate) fn frame_rate(frame: f64) -> Option<(u32, u32)> {
    let fps = 1.0 / frame;
    if !(1.0..=1000.0).contains(&fps) {
        return None;
    }
    const RATES: [(u32, u32); 16] = [
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (48000, 1001),
        (48, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
        (100, 1),
        (120000, 1001),
        (120, 1),
        (15, 1),
        (12, 1),
        (10, 1),
    ];
    let of = |(n, d): (u32, u32)| f64::from(n) / f64::from(d);
    let nearest = RATES.into_iter().min_by(|a, b| (of(*a) - fps).abs().total_cmp(&(of(*b) - fps).abs()))?;
    if (of(nearest) - fps).abs() / fps < 0.0004 {
        return Some(nearest);
    }
    Some(reduced(((fps * 1000.0).round() as u64, 1000)))
}

/// The frame rate the times of a stream's first pictures show; none unless they come evenly.
pub(crate) fn measured_rate(times: &mut [i64]) -> Option<(u32, u32)> {
    times.sort_unstable();
    let gaps: Vec<i64> = times.windows(2).map(|w| w[1] - w[0]).filter(|gap| *gap > 0).collect();
    if gaps.len() < 4 {
        return None;
    }
    let mean = gaps.iter().sum::<i64>() as f64 / gaps.len() as f64;
    // Matroska rounds to the millisecond, and a rate is only one when the frames keep to it.
    if gaps.iter().any(|gap| (*gap as f64 - mean).abs() > 11_000.0_f64.max(mean / 50.0)) {
        return None;
    }
    let fps = crate::SECOND as f64 / mean;
    let (least, most) = gaps.iter().fold((i64::MAX, 0), |(a, b), gap| (a.min(*gap), b.max(*gap)));
    if most - least < 2_000 {
        return frame_rate(1.0 / fps);
    }
    // 24 and 23.976 are the same through that rounding, and video is made at the second.
    let rate = [(24000, 1001), (25, 1), (30000, 1001), (50, 1), (60000, 1001), (120000, 1001)]
        .into_iter()
        .find(|(n, d)| (f64::from(*n) / f64::from(*d) - fps).abs() / fps < 0.004);
    rate.or_else(|| frame_rate(1.0 / fps))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_rates_are_those_video_is_made_at() {
        assert_eq!(frame_rate(0.041_708_333), Some((24000, 1001)));
        assert_eq!(frame_rate(0.041_666_667), Some((24, 1)));
        assert_eq!(frame_rate(0.016_683_333), Some((60000, 1001)));
        assert_eq!(frame_rate(0.08), Some((25, 2)));
        assert_eq!(frame_rate(0.0), None);
        assert_eq!(frame_rate(f64::NAN), None);
    }

    #[test]
    fn frame_rates_measured_from_rounded_times() {
        let mut film: Vec<i64> = (0..12).map(|n| (f64::from(n) * 1001.0 / 24.0).round() as i64 * 10_000).collect();
        assert_eq!(measured_rate(&mut film), Some((24000, 1001)));
        let mut uneven: Vec<i64> = [0, 40, 80, 200, 240, 400].map(|t| t * 10_000).to_vec();
        assert_eq!(measured_rate(&mut uneven), None);
    }

    #[test]
    fn a_depth_of_more_bits_than_can_be_counted() {
        let bytes = |bits: String| -> Vec<u8> {
            let byte = |bits: &[u8]| bits.iter().fold(0, |byte, bit| byte << 1 | (bit - b'0'));
            bits.as_bytes().as_chunks::<8>().0.iter().map(|bits| byte(bits)).collect()
        };
        let depth = format!("{}{}", "0".repeat(31), "1".repeat(32));
        // The high profile, 4.0, number 0, 4:2:0.
        let sequence = bytes(format!("01100111{}0000000000101000{}{depth}1111111", "01100100", "1010"));
        assert_eq!(avc::sequence(&sequence), None);
        // No profile, number 1, 4:2:0, 16 by 16.
        let tier = "0".repeat(96);
        let size = "000010001".repeat(2);
        let sequence = bytes(format!("010000100000000100000001{tier}010010{size}0{depth}1111111"));
        assert_eq!(hevc::sequence(&sequence), None);
    }

    #[test]
    fn messages_are_read_past_those_unknown() {
        let mut sei = vec![39 << 1, 1, 200, 2, 9, 9, 137, 24];
        for n in [13250u16, 34500, 7500, 3000, 34000, 16000, 15635, 16450] {
            sei.extend_from_slice(&n.to_be_bytes());
        }
        sei.extend_from_slice(&10_000_000u32.to_be_bytes());
        // The minimum, 1, holds zeros that take an escape.
        sei.extend_from_slice(&[0, 0, 3, 0, 1]);
        sei.extend_from_slice(&[144, 4, 0x03, 0xE8, 0x01, 0x90, 4, 7, 0xB5, 0, 0x3C, 0, 1, 4, 1, 0x80]);
        let mut messages = Messages::default();
        messages.read(VideoCodec::Hevc, &sei);
        let hdr10 = messages.hdr10(None).unwrap();
        assert_eq!((hdr10.red, hdr10.white), ((34000, 16000), (15635, 16450)));
        assert_eq!((hdr10.max_luminance, hdr10.min_luminance), (10_000_000, 1));
        assert_eq!((hdr10.max_cll, hdr10.max_fall), (1000, 400));
        assert!(messages.hdr10plus);
    }
}

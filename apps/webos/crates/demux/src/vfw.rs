//! Windows' own descriptions of a picture and of a sound, which AVI keeps for each of its streams
//! and Matroska for what came out of one.

use crate::bits::{le16, le32};
use crate::{AudioCodec, VideoCodec};

/// BITMAPINFOHEADER.
pub(crate) struct Image<'a> {
    /// None for one that isn't read here.
    pub codec: Option<VideoCodec>,
    pub fourcc: [u8; 4],
    pub width: u32,
    pub height: u32,
    /// What follows it: the headers its decoder needs, when they aren't in the stream.
    pub config: &'a [u8],
}

pub(crate) fn image(data: &[u8]) -> Option<Image<'_>> {
    let fourcc: [u8; 4] = data.get(16..20)?.try_into().ok()?;
    let codec = match &fourcc.map(|b| b.to_ascii_uppercase()) {
        b"H264" | b"X264" | b"AVC1" | b"DAVC" | b"VSSH" => VideoCodec::H264,
        b"HEVC" | b"H265" | b"X265" | b"HVC1" | b"HEV1" => VideoCodec::Hevc,
        // MPEG-4 Part 2 by the names of the encoders that write it.
        b"XVID" | b"DIVX" | b"DX50" | b"FMP4" | b"MP4V" | b"3IV2" | b"3IVX" | b"M4S2" | b"MP4S" | b"DIV1" | b"BLZ0"
        | b"HDX4" | b"RMP4" | b"SEDG" | b"SMP4" | b"UMP4" | b"WV1F" | b"XVIX" => VideoCodec::Mpeg4,
        b"MPG2" | b"MPG1" | b"MPEG" | b"MP2V" => VideoCodec::Mpeg2,
        b"WVC1" => VideoCodec::Vc1,
        b"WMV3" => VideoCodec::Wmv3,
        b"VP80" => VideoCodec::Vp8,
        b"VP90" => VideoCodec::Vp9,
        b"AV01" => VideoCodec::Av1,
        _ => return Some(Image { codec: None, fourcc, width: 0, height: 0, config: &[] }),
    };
    // Pictures kept upside down have a height below 0.
    let side = |at| le32(data, at).map_or(0, |n| (n as i32).unsigned_abs().min(1 << 16));
    let config = data.get(40..).unwrap_or_default();
    Some(Image { codec: Some(codec), fourcc, width: side(4), height: side(8), config })
}

/// WAVEFORMATEX, and WAVEFORMATEXTENSIBLE.
pub(crate) struct Wave<'a> {
    /// None for one that isn't read here.
    pub codec: Option<AudioCodec>,
    pub sample_rate: u32,
    pub channels: u32,
    pub bits: u32,
    pub bytes_a_second: u32,
    /// The bytes that belong together: a number of each channel, or a frame.
    pub block: u32,
    /// What follows it for the decoder.
    pub config: &'a [u8],
}

pub(crate) fn wave(data: &[u8]) -> Option<Wave<'_>> {
    let short = |at| le16(data, at).map(u32::from);
    let mut kind = short(0)?;
    // What came before there was a field for it ends early.
    let more = short(16).unwrap_or(0) as usize;
    let mut config = data.get(18..).unwrap_or_default();
    if more > 0 {
        config = &config[..config.len().min(more)];
    }
    if kind == 0xFFFE {
        // The same numbers, inside a longer one.
        kind = short(24).unwrap_or(1);
        config = config.get(22..).unwrap_or_default();
    }
    let codec = match kind {
        1 => Some(AudioCodec::Pcm),
        3 => Some(AudioCodec::PcmFloat),
        0x50 => Some(AudioCodec::Mp2),
        0x55 => Some(AudioCodec::Mp3),
        0xFF | 0x1600 => Some(AudioCodec::Aac),
        0x2000 => Some(AudioCodec::Ac3),
        0x08 | 0x2001 => Some(AudioCodec::Dts),
        _ => None,
    };
    Some(Wave {
        codec,
        sample_rate: le32(data, 4)?,
        channels: short(2)?,
        bits: short(14).unwrap_or(0),
        bytes_a_second: le32(data, 8)?,
        block: short(12)?,
        config,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures() {
        let mut data = vec![0; 44];
        data[4] = 128;
        data[8..12].copy_from_slice(&(-72i32).to_le_bytes());
        data[16..20].copy_from_slice(b"xvid");
        data[40..].copy_from_slice(&[0, 0, 1, 0xB0]);
        let found = image(&data).unwrap();
        assert_eq!((found.codec, found.width, found.height), (Some(VideoCodec::Mpeg4), 128, 72));
        assert_eq!(found.config, [0, 0, 1, 0xB0]);
        data[16..20].copy_from_slice(b"DIV3");
        assert_eq!(image(&data).unwrap().codec, None, "Microsoft's own MPEG-4 is another codec");
        assert!(image(&data[..18]).is_none());
    }

    #[test]
    fn sounds() {
        let mut data = vec![0x55, 0, 2, 0];
        data.extend(48_000u32.to_le_bytes());
        data.extend(16_000u32.to_le_bytes());
        data.extend([0x80, 4, 0, 0, 2, 0, 9, 9, 7]);
        let found = wave(&data).unwrap();
        assert_eq!((found.codec, found.sample_rate, found.channels), (Some(AudioCodec::Mp3), 48_000, 2));
        assert_eq!((found.bytes_a_second, found.block, found.config), (16_000, 1152, &[9, 9][..]));
        // Without its size, as the oldest are, and too short to say anything.
        assert_eq!(wave(&data[..16]).unwrap().config, [0; 0]);
        assert!(wave(&data[..12]).is_none());
        // Floats, named inside the longer form.
        data.truncate(18);
        (data[0], data[1], data[16]) = (0xFE, 0xFF, 22);
        data.extend([32, 0, 3, 0, 0, 0, 3, 0]);
        data.resize(40, 0);
        assert_eq!(wave(&data).unwrap().codec, Some(AudioCodec::PcmFloat));
        assert_eq!(wave(&data[..18]).unwrap().codec, Some(AudioCodec::Pcm));
    }
}

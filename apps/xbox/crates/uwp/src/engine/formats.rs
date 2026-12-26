//! What the system's decoders are told of each track: its properties as Media Foundation names
//! them.

use pley_demux::{AudioCodec, AudioTrack, Color, Dovi, Hdr10, VideoCodec, VideoTrack};
use windows::Foundation::PropertyValue;
use windows::Media::Core::{CodecCategory, CodecKind, CodecQuery};
use windows::Media::MediaProperties::{AudioEncodingProperties, VideoEncodingProperties};
use windows::core::{GUID, HSTRING, IInspectable, Result};

/// The attributes of a stream's type, from `mfapi.h` and `mfidl.h`.
mod key {
    use windows::core::GUID;

    pub const SEQUENCE_HEADER: GUID = GUID::from_u128(0x3c036de7_3ad0_4c9e_9216_ee6d6ac21cb3);
    pub const INTERLACE: GUID = GUID::from_u128(0xe2724bb8_e676_4806_b4b2_a8d6efb44ccd);
    pub const ROTATION: GUID = GUID::from_u128(0xc380465d_2271_428c_9b83_ecea3b4a85c1);
    pub const PRIMARIES: GUID = GUID::from_u128(0xdbfbe4d7_0740_4ee0_8192_850ab0e21935);
    pub const TRANSFER: GUID = GUID::from_u128(0x5fb0fce9_be5c_4935_a811_ec838f8eed93);
    pub const MATRIX: GUID = GUID::from_u128(0x3e23d450_2c75_4d25_a00e_b91670d12327);
    pub const NOMINAL_RANGE: GUID = GUID::from_u128(0xc21b8ee5_b956_4071_8daf_325edf5cab11);
    pub const MAX_LIGHT: GUID = GUID::from_u128(0x50253128_c110_4de4_98ae_46a324fae6da);
    pub const MAX_AVERAGE_LIGHT: GUID = GUID::from_u128(0x58d4bf57_6f52_4733_a195_a9e29ecf9e27);
    pub const MAX_MASTERING: GUID = GUID::from_u128(0xd6c6b997_272f_4ca1_8d00_8042111a0ff6);
    pub const MIN_MASTERING: GUID = GUID::from_u128(0x839a4460_4e7e_4b4f_ae79_cc08905c7b27);
    pub const CUSTOM_PRIMARIES: GUID = GUID::from_u128(0x47537213_8cfb_4722_aa34_fbc9e24d77b8);
    /// The Dolby Vision profile the TV is told.
    pub const RENDERER_PROFILE: GUID = GUID::from_u128(0x8437d4b9_d448_4fcd_9b6b_839bf96c7798);
    pub const FORWARD_NALU: GUID = GUID::from_u128(0xed336efd_244f_428d_9153_28f399458890);
    pub const FORWARD_IN_DECODE_ORDER: GUID = GUID::from_u128(0xf13bbe3c_36d4_410a_b985_7a951a1e6294);
    pub const USE_MAX_RESOLUTION: GUID = GUID::from_u128(0x4c547c24_af9a_4f38_96ad_978773cf53e7);
    pub const MAX_DPB_COUNT: GUID = GUID::from_u128(0x67be144c_88b7_4ca9_9628_c808d5262217);
    /// FLAC's STREAMINFO, as the system's own FLAC reader hands it to the decoder.
    pub const FLAC_INFO: GUID = GUID::from_u128(0x3eadb782_73df_4c6c_bf3a_e31977954435);
}

/// The NAL unit type Dolby Vision's metadata comes in.
const DOLBY_VISION_NALU: u32 = 62;

/// A codec by its FourCC, where the system has no name for it.
const fn four(code: &[u8; 4]) -> GUID {
    by_number(u32::from_le_bytes(*code))
}

/// A codec by its number, a FourCC or that of a WAVE format.
const fn by_number(number: u32) -> GUID {
    GUID::from_values(number, 0, 0x10, [0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71])
}

const VP8: GUID = four(b"VP80");
const VP9: GUID = four(b"VP90");
const AV1: GUID = four(b"AV01");
const MPEG2: GUID = GUID::from_u128(0xe06d8026_db46_11cf_b4d1_00805f6cbbea);
const MPEG4: GUID = four(b"MP4V");
const VC1: GUID = four(b"WVC1");
const WMV3: GUID = four(b"WMV3");
const MP2: GUID = by_number(0x50);
const DTS: GUID = by_number(0x08);
const OPUS: GUID = by_number(0x704F);
const VORBIS: GUID = GUID::from_u128(0x8d2fd10b_5841_4a6b_8905_588fec1aded9);
const TRUEHD: GUID = GUID::from_u128(0xeb27cec4_163e_4ca3_8b74_8e25f91b517e);

/// A codec the system is to be told, or asked about, by its id: "{…}".
fn id(guid: GUID) -> HSTRING {
    HSTRING::from(format!("{{{guid:?}}}"))
}

fn number(value: u32) -> Result<IInspectable> {
    PropertyValue::CreateUInt32(value)
}

/// What a video's decoder and the screen are told. `dolby_vision`: the display shows it now, and
/// the video is to be shown as such.
pub fn video(v: &VideoTrack, dolby_vision: bool) -> Result<VideoEncodingProperties> {
    let named = |codec: GUID| {
        let made = VideoEncodingProperties::new()?;
        made.SetSubtype(&id(codec))?;
        Ok(made)
    };
    let made = match v.codec {
        VideoCodec::H264 => VideoEncodingProperties::CreateH264(),
        VideoCodec::Hevc => VideoEncodingProperties::CreateHevc(),
        VideoCodec::Mpeg2 => VideoEncodingProperties::CreateMpeg2(),
        VideoCodec::Vp8 => named(VP8),
        VideoCodec::Vp9 => named(VP9),
        VideoCodec::Av1 => named(AV1),
        VideoCodec::Mpeg4 => named(MPEG4),
        VideoCodec::Vc1 => named(VC1),
        VideoCodec::Wmv3 => named(WMV3),
    }?;
    made.SetWidth(v.width)?;
    made.SetHeight(v.height)?;
    if let Some((frames, seconds)) = v.fps {
        made.FrameRate()?.SetNumerator(frames)?;
        made.FrameRate()?.SetDenominator(seconds)?;
    }
    made.PixelAspectRatio()?.SetNumerator(v.par.0)?;
    made.PixelAspectRatio()?.SetDenominator(v.par.1)?;
    let more = made.Properties()?;
    let set = |key, value: IInspectable| more.Insert(key, &value).map(drop);
    if !v.header.is_empty() {
        match v.codec {
            VideoCodec::H264 | VideoCodec::Hevc | VideoCodec::Mpeg2 | VideoCodec::Mpeg4 => {
                set(key::SEQUENCE_HEADER, PropertyValue::CreateUInt8Array(&v.header)?)?;
            }
            VideoCodec::Vc1 | VideoCodec::Wmv3 => made.SetFormatUserData(&v.header)?,
            VideoCodec::Vp8 | VideoCodec::Vp9 | VideoCodec::Av1 => {}
        }
    }
    // Progressive, or either from one picture to the next.
    set(key::INTERLACE, number(if v.interlaced { 7 } else { 2 })?)?;
    if v.rotation != 0 {
        set(key::ROTATION, number(u32::from(v.rotation))?)?;
    }
    let colors = [
        (key::PRIMARIES, primaries(v.color.primaries)),
        (key::TRANSFER, transfer(v.color.transfer)),
        (key::MATRIX, matrix(v.color.matrix)),
        (key::NOMINAL_RANGE, Some(if v.color.full_range { 1 } else { 2 })),
    ];
    for (key, value) in colors {
        if let Some(value) = value {
            set(key, number(value)?)?;
        }
    }
    if let Some(light) = &v.hdr10 {
        set(key::MAX_LIGHT, number(light.max_cll.into())?)?;
        set(key::MAX_AVERAGE_LIGHT, number(light.max_fall.into())?)?;
        // Whole cd/m² at the bright end, ten-thousandths at the dark one.
        set(key::MAX_MASTERING, number(light.max_luminance / 10_000)?)?;
        set(key::MIN_MASTERING, number(light.min_luminance)?)?;
        set(key::CUSTOM_PRIMARIES, PropertyValue::CreateUInt8Array(&chromaticities(light))?)?;
    }
    let mut largest = v.width > 1920 || v.height > 1088;
    if let Some(profile) = v.dovi.filter(|_| dolby_vision).as_ref().and_then(dolby_vision_name) {
        set(key::RENDERER_PROFILE, PropertyValue::CreateString(&HSTRING::from(profile))?)?;
        set(key::FORWARD_NALU, number(DOLBY_VISION_NALU)?)?;
        set(key::FORWARD_IN_DECODE_ORDER, number(1)?)?;
        // The metadata's pictures are held beside the decoder's own: it is to keep fewer.
        set(key::MAX_DPB_COUNT, number(3)?)?;
        largest = true;
    }
    if largest {
        // The decoder makes room for the largest pictures at once, not as they come: Microsoft asks
        // for it in 4K, against pictures left out.
        set(key::USE_MAX_RESOLUTION, number(1)?)?;
    }
    Ok(made)
}

/// The Dolby Vision profile as the console knows it, for those it shows.
pub fn dolby_vision_name(dovi: &Dovi) -> Option<&'static str> {
    match dovi.profile {
        5 => Some("dvhe.05"),
        8 => Some("dvhe.08"),
        _ => None,
    }
}

/// `MFVideoPrimaries` of ISO/IEC 23091-2's numbers.
fn primaries(code: u8) -> Option<u32> {
    Some(match code {
        1 => 2,
        4 => 3,
        5 => 4,
        6 => 5,
        7 => 6,
        9 => 9,
        11 | 12 => 11,
        _ => return None,
    })
}

/// `MFVideoTransferFunction` of the same.
fn transfer(code: u8) -> Option<u32> {
    Some(match code {
        1 | 6 => 5,
        4 => 4,
        5 => 8,
        7 => 6,
        8 => 1,
        13 => 7,
        14 | 15 => 13,
        16 => 15,
        18 => 16,
        _ => return None,
    })
}

/// `MFVideoTransferMatrix` of the same.
fn matrix(code: u8) -> Option<u32> {
    Some(match code {
        1 => 1,
        5 | 6 => 2,
        7 => 3,
        9 | 10 => 4,
        _ => return None,
    })
}

/// `MT_CUSTOM_VIDEO_PRIMARIES`: red, green, blue and white as pairs of floats.
fn chromaticities(light: &Hdr10) -> Vec<u8> {
    [light.red, light.green, light.blue, light.white]
        .iter()
        .flat_map(|(x, y)| [*x, *y])
        .flat_map(|v| (f32::from(v) / 50_000.0).to_le_bytes())
        .collect()
}

/// Whether sound in this codec goes to a receiver as it is: nothing on the way can play it faster
/// or slower.
pub fn passed_through(codec: AudioCodec) -> bool {
    matches!(codec, AudioCodec::TrueHd | AudioCodec::Dts)
}

/// [`passed_through`], of a codec by the server's name for it.
pub fn passed_by_name(codec: &str) -> bool {
    [AudioCodec::TrueHd, AudioCodec::Dts].into_iter().any(|c| audio_name(c).eq_ignore_ascii_case(codec))
}

/// Whether the system's player goes on into a song in this codec, or on from one, as if they were
/// one piece. A second song in Vorbis it decodes as noise.
pub fn joins(codec: AudioCodec) -> bool {
    use AudioCodec::{Aac, Alac, Flac, Mp3, Opus, Pcm, PcmFloat};
    matches!(codec, Aac | Alac | Flac | Mp3 | Opus | Pcm | PcmFloat)
}

/// What a sound's decoder is told.
pub fn audio(a: &AudioTrack) -> Result<AudioEncodingProperties> {
    let (rate, channels) = (a.sample_rate, a.channels);
    let bits = if a.bits == 0 { 16 } else { a.bits };
    let bitrate = a.bitrate.unwrap_or(192_000);
    let named = |codec: &HSTRING| {
        let made = AudioEncodingProperties::new()?;
        made.SetSubtype(codec)?;
        made.SetSampleRate(rate)?;
        made.SetChannelCount(channels)?;
        Ok(made)
    };
    match a.codec {
        AudioCodec::Aac => {
            let made = AudioEncodingProperties::CreateAac(rate, channels, bitrate)?;
            // What follows the wave format in `HEAACWAVEFORMAT`: raw frames of a profile that
            // isn't said, then the AudioSpecificConfig.
            let mut data = vec![0, 0, 0xFE, 0, 0, 0, 0, 0, 0, 0, 0, 0];
            data.extend_from_slice(&a.header);
            made.SetFormatUserData(&data)?;
            Ok(made)
        }
        AudioCodec::Ac3 => named(&"AC3".into()),
        AudioCodec::Eac3 => named(&"EAC3".into()),
        AudioCodec::Mp3 => AudioEncodingProperties::CreateMp3(rate, channels, bitrate),
        AudioCodec::Mp2 => named(&id(MP2)),
        AudioCodec::Flac => {
            let made = AudioEncodingProperties::CreateFlac(rate, channels, bits)?;
            let info = PropertyValue::CreateUInt8Array(a.header.strip_prefix(b"fLaC").unwrap_or(&a.header))?;
            made.Properties()?.Insert(key::FLAC_INFO, &info)?;
            Ok(made)
        }
        AudioCodec::Alac => {
            let made = AudioEncodingProperties::CreateAlac(rate, channels, bits)?;
            made.SetFormatUserData(&a.header)?;
            Ok(made)
        }
        AudioCodec::Pcm => AudioEncodingProperties::CreatePcm(rate, channels, bits),
        AudioCodec::PcmFloat => {
            let made = AudioEncodingProperties::CreatePcm(rate, channels, bits)?;
            made.SetSubtype(&"Float".into())?;
            Ok(made)
        }
        AudioCodec::Opus | AudioCodec::Vorbis => {
            let made = named(&id(if a.codec == AudioCodec::Opus { OPUS } else { VORBIS }))?;
            made.SetFormatUserData(&a.header)?;
            Ok(made)
        }
        AudioCodec::TrueHd => named(&id(TRUEHD)),
        AudioCodec::Dts => named(&id(DTS)),
    }
}

/// The colors of a picture of `depth` bits: 10 bits in BT.2020 that don't name their curve are
/// HDR10 in practice, and the server takes them for it too, so it sends them as they are.
pub fn colors(color: Color, depth: u8) -> Color {
    let wide = color.primaries == 9 || matches!(color.matrix, 9 | 10);
    if color.transfer == 2 && depth >= 10 && wide { Color { primaries: 9, transfer: 16, ..color } } else { color }
}

/// Whether the source made for `a` plays `b` too: decoders take a new size and new parameter sets
/// as they come, but not another codec, and the screen no other range.
pub fn same_video(a: &VideoTrack, b: &VideoTrack) -> bool {
    a.codec == b.codec && a.dovi == b.dovi && a.color.transfer == b.color.transfer && a.interlaced == b.interlaced
}

pub fn same_audio(a: &AudioTrack, b: &AudioTrack) -> bool {
    let of = |a: &AudioTrack| (a.codec, a.sample_rate, a.channels, a.bits);
    let configured = !matches!(a.codec, AudioCodec::Flac);
    of(a) == of(b) && (!configured || a.header == b.header)
}

/// A codec's name as the server and ffprobe have it.
pub fn video_name(codec: VideoCodec) -> &'static str {
    match codec {
        VideoCodec::H264 => "h264",
        VideoCodec::Hevc => "hevc",
        VideoCodec::Vp8 => "vp8",
        VideoCodec::Vp9 => "vp9",
        VideoCodec::Av1 => "av1",
        VideoCodec::Mpeg2 => "mpeg2video",
        VideoCodec::Mpeg4 => "mpeg4",
        VideoCodec::Vc1 => "vc1",
        VideoCodec::Wmv3 => "wmv3",
    }
}

pub fn audio_name(codec: AudioCodec) -> &'static str {
    match codec {
        AudioCodec::Aac => "aac",
        AudioCodec::Ac3 => "ac3",
        AudioCodec::Eac3 => "eac3",
        AudioCodec::TrueHd => "truehd",
        AudioCodec::Dts => "dts",
        AudioCodec::Flac => "flac",
        AudioCodec::Alac => "alac",
        AudioCodec::Mp3 => "mp3",
        AudioCodec::Mp2 => "mp2",
        AudioCodec::Opus => "opus",
        AudioCodec::Vorbis => "vorbis",
        AudioCodec::Pcm | AudioCodec::PcmFloat => "pcm",
    }
}

/// The decoders the system has of those not every console has, by the server's names. Asking takes
/// a moment: for a thread that may wait.
pub fn decoders() -> Vec<&'static str> {
    let Ok(query) = CodecQuery::new() else { return Vec::new() };
    let found = |kind, codec| {
        query.FindAllAsync(kind, CodecCategory::Decoder, &id(codec)).and_then(|a| a.join()?.Size()).unwrap_or(0) > 0
    };
    let video = [
        (VideoCodec::Vp9, VP9),
        (VideoCodec::Av1, AV1),
        (VideoCodec::Mpeg2, MPEG2),
        (VideoCodec::Mpeg4, MPEG4),
        (VideoCodec::Vc1, VC1),
        (VideoCodec::Wmv3, WMV3),
    ];
    let audio = [(AudioCodec::Mp2, MP2), (AudioCodec::Opus, OPUS), (AudioCodec::Vorbis, VORBIS)];
    let video =
        video.into_iter().filter(|(_, codec)| found(CodecKind::Video, *codec)).map(|(codec, _)| video_name(codec));
    let audio =
        audio.into_iter().filter(|(_, codec)| found(CodecKind::Audio, *codec)).map(|(codec, _)| audio_name(codec));
    video.chain(audio).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_names_say_what_a_receiver_decodes() {
        assert_eq!(["truehd", "dts", "DTS"].map(passed_by_name), [true; 3]);
        assert_eq!(["ac3", "eac3", "aac", "flac", "opus", ""].map(passed_by_name), [false; 6]);
    }

    #[test]
    fn wide_colors_that_dont_name_their_curve_are_hdr10() {
        let color = |primaries, transfer, matrix| Color { primaries, transfer, matrix, full_range: false };
        assert_eq!(colors(color(2, 2, 9), 10), color(9, 16, 9));
        assert_eq!(colors(color(9, 2, 2), 10), color(9, 16, 2));
        // Said, not wide, or too few bits for it.
        for (said, depth) in [(color(9, 18, 9), 10), (color(9, 1, 9), 10), (color(1, 2, 1), 10), (color(9, 2, 9), 8)] {
            assert_eq!(colors(said, depth), said);
        }
    }
}

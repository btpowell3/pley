//! A track's sample description: which codec, and what its decoder needs.

use crate::bits::{Bits, Bytes, be32};
use crate::picture::mastering;
use crate::track::{Said, Stream, audio_track};
use crate::{AudioCodec, AudioTrack, Hdr10, VideoCodec, audio, dovi};

/// The boxes in a box, as far as they are sound.
pub(crate) fn boxes(mut data: &[u8]) -> impl Iterator<Item = (&[u8; 4], &[u8])> {
    std::iter::from_fn(move || {
        let (_, name, head, size) = header(data)?;
        let size = size.map_or(data.len(), |s| (s as usize).min(data.len()));
        let (this, after) = data.split_at(size.max(head));
        data = after;
        Some((name, &this[head..]))
    })
}

/// A box's header: its size field, name, header length, and size (none: to the end).
pub(crate) fn header(data: &[u8]) -> Option<(u32, &[u8; 4], usize, Option<u64>)> {
    let short = be32(data, 0)?;
    let name = data.get(4..8)?.first_chunk::<4>()?;
    let (head, size) = match short {
        0 => (8, None),
        1 => (16, Some(u64::from_be_bytes(*data.get(8..16)?.first_chunk::<8>()?))),
        n => (8, Some(u64::from(n))),
    };
    (size.is_none_or(|s| s >= head as u64) && data.len() >= head).then_some((short, name, head, size))
}

pub(crate) fn find<'a>(data: &'a [u8], wanted: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(data).find(|(name, _)| *name == wanted).map(|(_, body)| body)
}

/// What the rest of a track says of its sound.
#[derive(Clone, Default)]
pub(crate) struct Label {
    pub id: u32,
    pub ordinal: usize,
    pub language: Option<String>,
    pub title: Option<String>,
    pub default: bool,
    /// How the picture is turned.
    pub rotation: u16,
    /// The rate of the track's clock.
    pub clock: u32,
}

/// Makes a track of one entry of `stsd` (`name` and its body); none for what isn't read here.
pub(crate) fn stream(name: &[u8; 4], body: &[u8], label: &Label, video: bool, to_81: bool) -> Option<Stream> {
    if video { picture(name, body, label, to_81) } else { sound(name, body, label) }
}

fn picture(name: &[u8; 4], body: &[u8], label: &Label, to_81: bool) -> Option<Stream> {
    let mut b = Bytes::new(body);
    b.skip(24)?;
    let (width, height) = (u32::from(b.u16()?), u32::from(b.u16()?));
    b.skip(50)?;
    let inner = b.rest();
    let mut said = Said { width, height, rotation: label.rotation, ..Said::default() };
    let mut light = None;
    for (name, body) in boxes(inner) {
        match name {
            b"colr" => {
                let mut b = Bytes::new(body);
                let kind = b.take(4).unwrap_or_default();
                if matches!(kind, b"nclx" | b"nclc") {
                    let mut next = || b.u16().map_or(2, |n| n as u8);
                    (said.color.primaries, said.color.transfer, said.color.matrix) = (next(), next(), next());
                    said.color.full_range = kind == b"nclx" && b.u8().is_some_and(|b| b & 0x80 != 0);
                }
            }
            b"pasp" => said.par = be32(body, 0).zip(be32(body, 4)).filter(|(w, h)| *w > 0 && *h > 0),
            b"mdcv" => said.hdr10 = mastering(body),
            b"clli" => light = Bytes::new(body).u32(),
            b"fiel" => said.interlaced = body.first().map(|fields| *fields == 2),
            name if dovi::is_record(name) => match dovi::record(body) {
                Some((record, true)) => said.dovi = Some(record),
                // The enhancement layer of another track, which nothing here decodes.
                Some((_, false)) => return None,
                None => {}
            },
            _ => {}
        }
    }
    if let Some(light) = light {
        let hdr10 = said.hdr10.unwrap_or_default();
        said.hdr10 = Some(Hdr10 { max_cll: (light >> 16) as u16, max_fall: light as u16, ..hdr10 });
    }
    let config = |wanted| find(inner, wanted).unwrap_or_default();
    let mut from_esds = Vec::new();
    let (codec, config) = match name {
        b"avc1" | b"avc3" | b"dva1" | b"dvav" => (VideoCodec::H264, config(b"avcC")),
        b"hvc1" | b"hev1" | b"dvh1" | b"dvhe" => (VideoCodec::Hevc, config(b"hvcC")),
        b"vp08" => (VideoCodec::Vp8, &[][..]),
        b"vp09" => {
            // Profile and level, then the depth and the colors, which the stream says in part.
            let mut b = Bits::new(config(b"vpcC").get(4..).unwrap_or_default());
            if let (Some(profile), Some(level), Some(depth)) = (b.read(8), b.read(8), b.read(4)) {
                (said.profile, said.level, said.bit_depth) = (Some(profile), Some(level), Some(depth as u8));
                let _ = b.skip(4);
                let mut next = || b.read(8).map_or(2, |n| n as u8);
                if said.color.transfer == 2 {
                    (said.color.primaries, said.color.transfer, said.color.matrix) = (next(), next(), next());
                }
            }
            (VideoCodec::Vp9, &[][..])
        }
        b"av01" | b"dav1" => (VideoCodec::Av1, config(b"av1C")),
        b"mp4v" => {
            let (kind, specific, _) = descriptors(config(b"esds"))?;
            from_esds.extend_from_slice(specific);
            let codec = match kind {
                0x20 => VideoCodec::Mpeg4,
                0x60..=0x65 => VideoCodec::Mpeg2,
                0xA3 => VideoCodec::Vc1,
                _ => return None,
            };
            (codec, &from_esds[..])
        }
        b"vc-1" => (VideoCodec::Vc1, config(b"dvc1").get(7..).unwrap_or_default()),
        b"mp2v" | b"mpg2" | b"hdv1" | b"hdv2" | b"hdv3" => (VideoCodec::Mpeg2, &[][..]),
        b"XVID" | b"DIVX" | b"FMP4" => (VideoCodec::Mpeg4, &[][..]),
        _ => return None,
    };
    if matches!(codec, VideoCodec::H264 | VideoCodec::Hevc) && config.is_empty() {
        return None;
    }
    Some(Stream::video(label.id, codec, config, said, to_81))
}

/// Reads an `esds` box: the kind of stream, its decoder's configuration, and its bitrate.
fn descriptors(esds: &[u8]) -> Option<(u8, &[u8], u32)> {
    fn descriptor<'a>(b: &mut Bytes<'a>) -> Option<(u8, Bytes<'a>)> {
        let tag = b.u8()?;
        let mut size = 0;
        for _ in 0..4 {
            let byte = b.u8()?;
            size = size << 7 | usize::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                break;
            }
        }
        let body = b.take(size.min(b.left()))?;
        Some((tag, Bytes::new(body)))
    }
    let mut b = Bytes::new(esds.get(4..)?);
    let (tag, mut stream) = descriptor(&mut b)?;
    if tag == 3 {
        stream.skip(2)?;
        let flags = stream.u8()?;
        if flags & 0x80 != 0 {
            stream.skip(2)?;
        }
        if flags & 0x40 != 0 {
            let length = stream.u8()?;
            stream.skip(usize::from(length))?;
        }
        if flags & 0x20 != 0 {
            stream.skip(2)?;
        }
        (_, stream) = descriptor(&mut stream).filter(|(tag, _)| *tag == 4)?;
    }
    let kind = stream.u8()?;
    stream.skip(8)?;
    let average = stream.u32()?;
    let specific = descriptor(&mut stream).filter(|(tag, _)| *tag == 5).map_or(&[][..], |(_, b)| b.rest());
    Some((kind, specific, average))
}

/// How a sound's samples are written when they are plain numbers.
struct Numbers {
    codec: AudioCodec,
    bits: u32,
    big: bool,
}

fn sound(name: &[u8; 4], body: &[u8], label: &Label) -> Option<Stream> {
    let mut b = Bytes::new(body);
    b.skip(8)?;
    let version = b.u16()?;
    b.skip(6)?;
    let mut track = AudioTrack {
        channels: u32::from(b.u16()?),
        bits: u32::from(b.u16()?),
        language: label.language.clone(),
        title: label.title.clone(),
        default: label.default,
        ..audio_track(AudioCodec::Pcm, label.ordinal)
    };
    b.skip(4)?;
    track.sample_rate = b.u32()? >> 16;
    let mut flags = 0;
    // QuickTime's own versions say more before the boxes. An ISO file may use the number for
    // something else: whether boxes follow tells.
    let boxed = |rest: &[u8]| header(rest).is_some_and(|(_, name, ..)| name.iter().all(u8::is_ascii));
    if version == 1 && b.rest().get(16..).is_some_and(|rest| rest.is_empty() || boxed(rest)) {
        b.skip(16)?;
    } else if version == 2 {
        b.skip(4)?;
        track.sample_rate = f64::from_bits(b.u64()?).clamp(0.0, 1e6) as u32;
        track.channels = b.u32()?;
        b.skip(4)?;
        track.bits = b.u32()?;
        flags = b.u32()?;
        b.skip(8)?;
    }
    let inner = b.rest();
    // QuickTime keeps the decoder's boxes a level down.
    let wave = find(inner, b"wave").unwrap_or_default();
    let config = |wanted| find(inner, wanted).or_else(|| find(wave, wanted)).unwrap_or_default();
    let little = config(b"enda").get(1) == Some(&1);
    let number = |bits, big| Some(Numbers { codec: AudioCodec::Pcm, bits, big });
    let float = |bits, big| Some(Numbers { codec: AudioCodec::PcmFloat, bits, big });
    let numbers = match name {
        b"sowt" | b"twos" if track.bits == 8 => number(8, false),
        b"sowt" => number(16, false),
        b"twos" => number(track.bits.max(16), true),
        b"raw " => number(8, false),
        b"in24" => number(24, !little),
        b"in32" => number(32, !little),
        b"fl32" => float(32, !little),
        b"fl64" => float(64, !little),
        b"lpcm" if flags & 1 == 1 => float(track.bits, flags & 2 != 0),
        b"lpcm" => number(track.bits, flags & 2 != 0),
        b"ipcm" | b"fpcm" => {
            let config = config(b"pcmC").get(4..6)?;
            let kind = if name == b"ipcm" { AudioCodec::Pcm } else { AudioCodec::PcmFloat };
            Some(Numbers { codec: kind, bits: u32::from(config[1]), big: config[0] & 1 == 0 })
        }
        _ => None,
    };
    if let Some(Numbers { codec, bits, big }) = numbers {
        if track.sample_rate == 0 {
            // Rates over 16 bits don't fit there. The clock of plain numbers counts them.
            track.sample_rate = be32(config(b"srat"), 4).unwrap_or(label.clock);
        }
        if !matches!(bits, 8 | 16 | 24 | 32 | 64) || !(1..=64).contains(&track.channels) || track.sample_rate == 0 {
            return None;
        }
        (track.codec, track.bits) = (codec, bits);
        track.bitrate = track.sample_rate.checked_mul(track.channels * bits);
        let stream = Stream::audio(label.id, track);
        return Some(match name {
            b"sowt" | b"twos" if bits == 8 => stream.signed(),
            _ if big => stream.swapped(bits as usize / 8),
            _ => stream,
        });
    }
    match name {
        b"mp4a" => {
            let (kind, specific, bitrate) = descriptors(config(b"esds"))?;
            track.bitrate = Some(bitrate).filter(|b| *b > 0);
            track.codec = match kind {
                0x40 | 0x66..=0x68 => AudioCodec::Aac,
                0x69 | 0x6B => AudioCodec::Mp3,
                0xA5 => AudioCodec::Ac3,
                0xA6 => AudioCodec::Eac3,
                0xA9..=0xAC => AudioCodec::Dts,
                _ => return None,
            };
            if track.codec == AudioCodec::Aac {
                track.header = match audio::aac_config(specific) {
                    Some(_) => specific.to_vec(),
                    None => audio::aac_lc(track.sample_rate, track.channels)?.to_vec(),
                };
                let said = audio::aac_config(&track.header)?;
                (track.sample_rate, track.channels) = (said.sample_rate, said.channels);
            }
        }
        b"ac-3" | b"sac3" => track.codec = AudioCodec::Ac3,
        b"ec-3" => {
            track.codec = AudioCodec::Eac3;
            track.atmos = eac3_atmos(config(b"dec3")).unwrap_or(false);
        }
        b"mlpa" => {
            track.codec = AudioCodec::TrueHd;
            // Rates over 16 bits don't fit where the others are said.
            track.sample_rate = track.sample_rate.max(48_000);
        }
        b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" | b"dts-" | b"DTS " => track.codec = AudioCodec::Dts,
        b".mp3" | b"mp3 " => track.codec = AudioCodec::Mp3,
        b"fLaC" => {
            track.codec = AudioCodec::Flac;
            track.header = audio::flac_header(config(b"dfLa").get(4..)?)?;
            let (rate, channels, bits, _) = audio::flac_info(&track.header[8..])?;
            (track.sample_rate, track.channels, track.bits) = (rate, channels, bits);
        }
        b"alac" => {
            track.codec = AudioCodec::Alac;
            track.header = audio::alac_cookie(config(b"alac"))?.to_vec();
            let cookie = &track.header;
            (track.bits, track.channels) = (u32::from(cookie[5]), u32::from(cookie[9]));
            track.sample_rate = be32(cookie, 20)?;
        }
        b"Opus" => {
            track.codec = AudioCodec::Opus;
            track.header = opus_head(config(b"dOps"))?;
            (track.sample_rate, track.channels) = (48_000, u32::from(track.header[9]));
        }
        _ => return None,
    }
    let codec = track.codec;
    let mut stream = Stream::audio(label.id, track);
    if codec == AudioCodec::Opus {
        stream.preroll = crate::SECOND * 80 / 1000;
    }
    Some(stream)
}

/// Whether `dec3` says the sound carries Atmos objects.
fn eac3_atmos(dec3: &[u8]) -> Option<bool> {
    let mut b = Bits::new(dec3);
    b.skip(13)?;
    for _ in 0..=b.read(3)? {
        b.skip(2 + 5 + 1 + 1 + 3 + 3 + 1 + 3)?;
        let dependent = b.read(4)?;
        b.skip(if dependent > 0 { 9 } else { 1 })?;
    }
    b.skip(7)?;
    b.flag()
}

/// `OpusHead` as Ogg has it, from what MP4 keeps of it in big-endian numbers.
fn opus_head(dops: &[u8]) -> Option<Vec<u8>> {
    let mut b = Bytes::new(dops);
    b.skip(1)?;
    let channels = b.u8()?;
    let (skip, rate, gain) = (b.u16()?, b.u32()?, b.u16()?);
    let mut head = b"OpusHead\x01".to_vec();
    head.push(channels);
    head.extend_from_slice(&skip.to_le_bytes());
    head.extend_from_slice(&rate.to_le_bytes());
    head.extend_from_slice(&gain.to_le_bytes());
    head.extend_from_slice(b.rest().get(..1)?);
    if b.u8()? != 0 {
        head.extend_from_slice(b.rest());
    }
    Some(head)
}

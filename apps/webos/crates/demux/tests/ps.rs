//! MPEG program streams against what ffprobe says of the same files.

mod common;

use std::sync::Arc;

use common::ps::{PACK, is_packet, map, packet, shifted, taken_apart};
use common::*;
use pley_demux::*;

/// What ffprobe says of a stream, for these samples of it: a zero between two pictures may belong
/// to either.
fn probed(name: &str, stream: usize, samples: &[&Sample]) -> Vec<Packet> {
    let mut packets = from_zero(name, stream);
    for (packet, sample) in packets.iter_mut().zip(samples) {
        if packet.size.abs_diff(sample.data.len()) == 1 {
            packet.size = sample.data.len();
        }
    }
    packets
}

/// Opens a program stream made on the spot.
fn file(data: Vec<u8>) -> Box<dyn Demuxer> {
    open_with(&Arc::new(Server::with("made", data)), "made", Kind::File, Options::default()).unwrap()
}

#[test]
fn pictures_and_sound() {
    use {AudioCodec::*, VideoCodec::*};
    for (name, codec, sound) in [("ps-mpeg1.mpg", Mpeg2, Mp2), ("ps-mpeg2.mpg", Mpeg2, Ac3), ("ps-h264.mpg", H264, Mp2)]
    {
        let mut demuxer = play(name);
        let info = demuxer.info().clone();
        assert_eq!(info.container, "mpg");
        // One of a DVD's sounds ends a little later than the pictures do.
        assert!((seconds(info.duration.unwrap()) - 3.01).abs() < 0.1, "{name}: {:?}", info.duration);
        let (video, v) = videos(&info)[0];
        assert_eq!((v.codec, v.width, v.height, v.fps), (codec, 128, 72, Some((24000, 1001))), "{name}");
        assert_eq!((v.par, v.header.starts_with(&[0, 0, 0, 1]) || v.header.starts_with(&[0, 0, 1])), ((1, 1), true));
        let (audio, a) = audios(&info)[0];
        assert_eq!((a.codec, a.sample_rate, a.channels, a.ordinal), (sound, 48_000, 1, 0), "{name}");
        let samples = all(&mut *demuxer);
        let pictures = of(&samples, video);
        same(&format!("{name}, video"), &pictures, &probed(name, 0, &pictures), 0, 0);
        same(&format!("{name}, audio"), &of(&samples, audio), &from_zero(name, 1), 0, 0);
        assert!(samples.iter().all(|s| !s.discontinuity));
    }
}

#[test]
fn every_audio_codec() {
    use AudioCodec::*;
    let name = "ps-sounds.mpg";
    let info = play(name).info().clone();
    let found: Vec<_> = audios(&info).iter().map(|(_, a)| (a.codec, a.ordinal, a.sample_rate, a.channels)).collect();
    // As a disc numbers them: the first of each kind, and then the second of MPEG's own.
    let expected = [Mp2, Ac3, Dts, Pcm, Mp3];
    assert_eq!(found, expected.iter().enumerate().map(|(n, codec)| (*codec, n, 48_000, 2)).collect::<Vec<_>>());
    for (n, (id, a)) in audios(&info).into_iter().enumerate() {
        let mut demuxer = play(name);
        demuxer.select(None, Some(id));
        let samples = all(&mut *demuxer);
        assert!(samples.iter().all(|s| s.duration.is_some()), "{:?}", a.codec);
        // What a disc says before its numbers counts for ffprobe.
        let less = if a.codec == Pcm { 3 } else { 0 };
        same(&format!("{:?}", a.codec), &samples.iter().collect::<Vec<_>>(), &from_zero(name, n), 0, less);
        if a.codec == Pcm {
            assert_eq!(a.bits, 16);
            // A tone is even from one number to the next, once their bytes are in order.
            let data: Vec<u8> = samples.into_iter().flat_map(|s| s.data).collect();
            let left: Vec<i32> =
                data.as_chunks::<4>().0.iter().map(|b| i16::from_le_bytes([b[0], b[1]]).into()).collect();
            assert!(left.iter().any(|n| *n > 1000) && left.windows(2).all(|w| (w[1] - w[0]).abs() < 1000));
        }
    }
}

#[test]
fn seeking() {
    for name in ["ps-mpeg1.mpg", "ps-mpeg2.mpg", "ps-h264.mpg"] {
        let server = Arc::new(Server::with(name, read(name)));
        seeks(name, &server, 0.0011);
    }
}

#[test]
fn a_broken_network_is_read_past() {
    broken("ps-mpeg2.mpg");
}

#[test]
fn each_track_by_itself() {
    for name in ["ps-mpeg1.mpg", "ps-mpeg2.mpg", "ps-h264.mpg", "ps-sounds.mpg"] {
        alone(name);
    }
}

#[test]
fn a_clock_that_wraps() {
    let data = read("ps-mpeg2.mpg");
    let mut whole = file(data.clone());
    // Two seconds in.
    let mut demuxer = file(shifted(&data, (1 << 33) - 220_000));
    assert_eq!(demuxer.info().duration, whole.info().duration);
    assert!(all(&mut *demuxer) == all(&mut *whole));
    let landed = seconds(demuxer.seek(ticks(2.7)).unwrap());
    let key = keyframe_before(&from_zero("ps-mpeg2.mpg", 0), 2.7);
    assert!((landed - key).abs() < 0.001, "{landed}, not {key}");
}

/// Recordings joined to one file, as a DVD's titles are.
#[test]
fn a_clock_that_jumps() {
    let data = read("ps-mpeg2.mpg");
    let whole = all(&mut *file(data.clone()));
    for by in [5_000_000, -30_000, 1 << 32] {
        let mut demuxer = file([data.clone(), shifted(&data, by)].concat());
        let (video, audio) = (videos(demuxer.info())[0].0, audios(demuxer.info())[0].0);
        let samples = all(&mut *demuxer);
        assert_eq!(samples.len(), 2 * whole.len());
        for track in [video, audio] {
            let samples = of(&samples, track);
            let half = samples.len() / 2;
            let gaps: Vec<usize> = (0..samples.len()).filter(|n| samples[*n].discontinuity).collect();
            assert_eq!(gaps, [half], "by {by}");
            let step = seconds(samples[half].pts - samples[0].pts);
            assert!((2.9..3.2).contains(&step), "by {by}: {step}");
        }
    }
}

/// A file's own table names what its streams are and the language of each.
#[test]
fn a_table_of_the_streams() {
    let data = read("ps-h264.mpg");
    let table = map(&[(0x1B, 0xE2, &[]), (0x04, 0xC0, &[0x0A, 4, b'd', b'e', b'u', 0])]);
    let demuxer = file([&PACK[..], &table, &data].concat());
    assert_eq!(audios(demuxer.info())[0].1.language.as_deref(), Some("deu"));
    assert_eq!(videos(demuxer.info())[0].1.codec, VideoCodec::H264);
}

/// AAC, whose frames start anywhere in the packets, beside streams that hold no video or sound.
#[test]
fn frames_and_packets_that_start_apart() {
    let song = read("song.aac");
    let mut data = PACK.to_vec();
    for (n, part) in song.chunks(1000).enumerate() {
        data.extend(packet(0xC0, (n == 0).then_some((90_000, 90_000)), part, true));
        data.extend(packet(0xBD, None, &[0x20, 1, 2, 3], true));
        data.extend([0, 0, 1, 0xBE, 0, 3, 0xFF, 0xFF, 0xFF]);
    }
    let mut demuxer = file(data);
    assert_eq!(demuxer.info().tracks.len(), 1);
    let (_, a) = audios(demuxer.info())[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Aac, 44_100, 1));
    let samples = all(&mut *demuxer);
    let mut alone = play("song.aac");
    let expected = all(&mut *alone);
    assert!(samples.iter().map(|s| &s.data).eq(expected.iter().map(|s| &s.data)));
    assert!(samples.iter().enumerate().all(|(n, s)| (seconds(s.pts) - n as f64 * 1024.0 / 44_100.0).abs() < 1e-4));
}

/// Video whose packets don't say how long they are, each up to the next one.
#[test]
fn packets_without_a_length() {
    let whole = all(&mut *play("ps-mpeg2.mpg"));
    let (video, _) = videos(play("ps-mpeg2.mpg").info())[0];
    let pictures = of(&whole, video);
    let mut data = PACK.to_vec();
    for picture in &pictures {
        let time = |time: Ticks| 90_000 + time * 9 / 1000;
        data.extend(packet(0xE0, Some((time(picture.pts), time(picture.dts.unwrap()))), &picture.data, false));
    }
    let mut demuxer = file(data);
    let samples = all(&mut *demuxer);
    assert!(samples.iter().map(|s| (&s.data, s.keyframe)).eq(pictures.iter().map(|s| (&s.data, s.keyframe))));
    let first = seconds(pictures[0].pts);
    let off = samples.iter().zip(&pictures).map(|(s, p)| (seconds(s.pts) - seconds(p.pts) + first).abs());
    assert!(off.fold(0.0, f64::max) < 0.001);
}

#[test]
fn what_is_damaged_is_passed_over() {
    let data = read("ps-mpeg2.mpg");
    let whole = all(&mut *file(data.clone()));
    let middle = data.len() / 2;
    let garbage: Vec<u8> = (0..5000u32).map(|n| ((n * n) >> 3) as u8 | 1).collect();
    let cases = [
        [&data[..middle], &garbage, &data[middle..]].concat(),
        [&data[..middle], &data[middle + 500..]].concat(),
        [&[0, 0, 1, 0x47][..], &garbage, &data].concat(),
    ];
    for (n, data) in cases.into_iter().enumerate() {
        let samples = all(&mut *file(data));
        let lost = whole.len() - samples.len();
        assert!(lost < 20, "case {n}: {lost} lost");
        assert!(samples.last().unwrap().pts == whole.last().unwrap().pts, "case {n}");
    }
    // Cut off, as a copy that stopped is.
    let mut demuxer = file(data[..middle].to_vec());
    let duration = demuxer.info().duration.unwrap();
    let samples = all(&mut *demuxer);
    assert!(samples.len() > whole.len() / 3);
    let last = samples.iter().map(|s| s.pts).max().unwrap();
    assert!((seconds(duration) - seconds(last)).abs() < 0.1, "{} of {}", seconds(last), seconds(duration));
}

/// A Video CD's file as Windows copies it: the disc's sectors, with what each has around it.
#[test]
fn a_video_cds_sectors() {
    let data = read("ps-mpeg1.mpg");
    let sectors =
        taken_apart(&data).chunk_by(|_, next| next[3] != 0xBA).map(|units| units.concat()).collect::<Vec<_>>();
    let mut disc = [b"RIFF", &[0; 4][..], b"CDXAfmt ", &[16, 0, 0, 0], &[0; 16], b"data", &[0; 4]].concat();
    for (n, sector) in sectors.iter().enumerate() {
        // The bytes that start a sector, its place on the disc and what it holds.
        let place = [(n / 75 / 60) as u8, (n / 75 % 60) as u8, (n % 75) as u8, 2];
        disc.extend([&[0][..], &[0xFF; 10], &[0], &place, &[1, 1, 0x62, 0x0F, 1, 1, 0x62, 0x0F]].concat());
        disc.extend_from_slice(sector);
        disc.extend([0x12, 0x34, 0x56, 0x78]);
    }
    let (mut demuxer, mut whole) = (file(disc), file(data));
    assert_eq!(demuxer.info(), whole.info());
    assert!(all(&mut *demuxer) == all(&mut *whole));
}

/// What nobody here can read says so.
#[test]
fn a_stream_of_nothing() {
    let subtitles = packet(0xBD, Some((90_000, 90_000)), &[0x20, 1, 2, 3], true);
    let data = [&PACK[..], &subtitles.repeat(200)].concat();
    let opened = open_with(&Arc::new(Server::with("made", data)), "made", Kind::File, Options::default());
    assert!(matches!(opened, Err(Error::Unsupported(_))));
    assert!(taken_apart(&read("ps-mpeg2.mpg")).into_iter().any(is_packet));
}

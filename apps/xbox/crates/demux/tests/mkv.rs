//! Matroska and WebM against what ffprobe says of the same files.

mod common;

use std::sync::Arc;

use common::*;
use pley_demux::*;

#[test]
fn h264_and_aac_with_all_the_file_says() {
    let mut demuxer = play("mkv-h264.mkv");
    let info = demuxer.info().clone();
    assert_eq!(info.container, "mkv");
    assert!((seconds(info.duration.unwrap()) - 3.0).abs() < 0.1, "{:?}", info.duration);
    assert_eq!(info.tracks.len(), 2, "the subtitles are left out");
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.par, v.fps), (VideoCodec::H264, 128, 72, (1, 1), Some((24000, 1001))));
    assert_eq!((v.profile, v.bit_depth, v.interlaced), (Some(100), 8, false));
    assert!(v.header.starts_with(&[0, 0, 0, 1, 0x67]));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels, a.ordinal), (AudioCodec::Aac, 48_000, 1, 0));
    assert_eq!((a.language.as_deref(), a.title.as_deref()), (Some("fre"), Some("Commentary")));
    assert_eq!(a.header.len(), 5);

    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets("mkv-h264.mkv", 0), v.header.len(), 0);
    same("audio", &of(&samples, audio), &packets("mkv-h264.mkv", 1), 0, 0);
    for sample in of(&samples, video) {
        assert!(sample.data.starts_with(&[0, 0, 0, 1]));
        assert_eq!(sample.data.starts_with(&v.header), sample.keyframe);
    }
    assert!(samples.iter().all(|s| !s.discontinuity));
}

#[test]
fn hdr10_and_eac3() {
    let mut demuxer = play("mkv-hdr10.mkv");
    let info = demuxer.info().clone();
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.bit_depth), (VideoCodec::Hevc, 128, 72, 10));
    assert_eq!(v.color, Color { primaries: 9, transfer: 16, matrix: 9, full_range: false });
    let hdr10 = Hdr10 {
        red: (34000, 16000),
        green: (13250, 34500),
        blue: (7500, 3000),
        white: (15635, 16450),
        max_luminance: 10_000_000,
        min_luminance: 1,
        max_cll: 1000,
        max_fall: 400,
    };
    assert_eq!((v.hdr10, v.hdr10plus, v.dovi), (Some(hdr10), false, None));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels, a.atmos), (AudioCodec::Eac3, 48_000, 6, false));
    assert_eq!(a.bitrate, Some(96_000));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets("mkv-hdr10.mkv", 0), v.header.len(), 0);
    same("audio", &of(&samples, audio), &packets("mkv-hdr10.mkv", 1), 0, 0);
}

#[test]
fn every_video_codec() {
    let expected = [
        (VideoCodec::Vp8, None),
        (VideoCodec::Vp9, Some(0)),
        (VideoCodec::Av1, Some(0)),
        (VideoCodec::Mpeg2, Some(4)),
        (VideoCodec::Mpeg4, Some(1)),
        (VideoCodec::H264, Some(100)),
    ];
    let info = play("mkv-videos.mkv").info().clone();
    assert_eq!(info.tracks.len(), expected.len());
    for (n, ((id, v), (codec, profile))) in videos(&info).into_iter().zip(expected).enumerate() {
        assert_eq!((v.codec, v.width, v.height, v.fps), (codec, 128, 72, Some((25, 1))));
        assert_eq!((v.profile, v.bit_depth), (profile, 8), "{codec:?}");
        let mut demuxer = play("mkv-videos.mkv");
        demuxer.select(Some(id), None);
        let samples = all(&mut *demuxer);
        let packets = packets("mkv-videos.mkv", n);
        same(&format!("{codec:?}"), &samples.iter().collect::<Vec<_>>(), &packets, v.header.len(), 0);
    }
}

#[test]
fn every_audio_codec() {
    use AudioCodec::*;
    let expected =
        [Aac, Ac3, Eac3, TrueHd, Dts, Flac, Alac, Mp3, Mp2, Opus, Vorbis, Pcm, Pcm, PcmFloat].into_iter().enumerate();
    let info = play("mkv-sounds.mka").info().clone();
    for ((n, codec), (id, a)) in expected.zip(audios(&info)) {
        assert_eq!((a.codec, a.ordinal, a.channels), (codec, n, 2));
        assert_eq!(a.sample_rate, if n > 10 { 8_000 } else { 48_000 }, "{codec:?}");
        let mut demuxer = play("mkv-sounds.mka");
        demuxer.select(None, Some(id));
        let samples = all(&mut *demuxer);
        let mut packets = packets("mkv-sounds.mka", n);
        if codec == TrueHd {
            // ffprobe calls every one a keyframe.
            let major = |s: &Sample| s.data[4..8] == [0xF8, 0x72, 0x6F, 0xBA];
            assert!(samples.iter().any(|s| !s.keyframe) && samples.iter().all(|s| s.keyframe == major(s)));
            packets.iter_mut().zip(&samples).for_each(|(p, s)| p.keyframe = s.keyframe);
        }
        same(&format!("{codec:?}"), &samples.iter().collect::<Vec<_>>(), &packets, 0, 0);
        assert!(samples.iter().all(|s| s.duration.is_some() || codec == Vorbis), "{codec:?}");
    }
    let header = |n: usize| audios(&info)[n].1.header.clone();
    assert_eq!((&header(5)[..4], header(5).len()), (&b"fLaC"[..], 42));
    assert!(header(9).starts_with(b"OpusHead"));
    assert_eq!(header(10)[0], 2, "three headers");
}

#[test]
fn seeking_by_cues() {
    for name in ["mkv-h264.mkv", "mkv-front.mkv"] {
        let server = Arc::new(Server::with(name, read(name)));
        seeks(name, &server, 0.0011);
    }
}

#[test]
fn seeking_without_cues() {
    let server = Arc::new(Server::with("mkv-live.mkv", read("mkv-live.mkv")));
    let demuxer = open_with(&server, "mkv-live.mkv", Kind::File, Options::default()).unwrap();
    let length = seconds(demuxer.info().duration.unwrap());
    assert!((length - 3.0).abs() < 0.05, "as far as the last block: {length}");
    seeks("mkv-live.mkv", &server, 0.0011);
}

/// The clip with none of its pictures marked as a keyframe.
fn unmarked(name: &str) -> Vec<u8> {
    let mut data = read(name);
    let mut marked = 0;
    for at in 0..data.len() - 8 {
        let size = data[at + 1].leading_zeros() as usize + 1;
        if data[at] == 0xA3 && size <= 4 && data[at + 1 + size] == 0x81 && data[at + 4 + size] == 0x80 {
            data[at + 4 + size] = 0;
            marked += 1;
        }
    }
    assert!(marked > 1);
    data
}

#[test]
fn pictures_that_nobody_says_are_keyframes() {
    let name = "mkv-live.mkv";
    let server = Arc::new(Server::with(name, unmarked(name)));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    assert!(all(&mut *demuxer) == all(&mut *play(name)));
    seeks(name, &server, 0.0011);
}

/// A file that says it lasts longer than it does, as one cut short: past its end is its last keyframe,
/// however far that is.
#[test]
fn seeking_past_an_end_that_comes_early() {
    let size = [element(0xB0, &[1, 0]), element(0xBA, &[1, 0])].concat();
    let video = vec![element(0x83, &[1]), element(0x86, b"V_VP8"), element(0xE0, &size)];
    // Keyframes in the first half minute alone.
    let picture = |n: u64| element(0xA3, &block(1, 0, if n < 30 { 0x80 } else { 0 }, &[u8::from(n >= 30)]));
    let clusters: Vec<_> = (0..100).map(|n| (n * 1000, vec![picture(n)])).collect();
    let mut data = matroska(&[video], &clusters);
    let length = element(0x4489, &7_200_000f64.to_be_bytes());
    let info = data.windows(4).position(|w| w == [0x15, 0x49, 0xA9, 0x66]).unwrap();
    data[info - 1] += length.len() as u8;
    data[info + 7] += length.len() as u8;
    data.splice(info + 8..info + 8, length);
    let mut demuxer = file(data);
    assert_eq!(demuxer.info().duration, Some(ticks(7200.0)));
    for to in [7000.0, 95.0, 7200.0] {
        assert_eq!(demuxer.seek(ticks(to)), Ok(ticks(29.0)), "to {to}");
        assert_eq!(demuxer.next().unwrap().unwrap().pts, ticks(29.0));
    }
}

/// Several keyframes in one cluster, each with a cue of its own: a jump lands at the last one before
/// its time, and what is before that isn't passed on.
#[test]
fn seeking_inside_a_cluster() {
    let size = [element(0xB0, &[1, 0]), element(0xBA, &[1, 0])].concat();
    let video = vec![element(0x83, &[1]), element(0x86, b"V_VP8"), element(0xE0, &size)];
    // A second each, with a keyframe every fifth.
    let picture = |n: i16| element(0xA3, &block(1, n * 40, if n % 5 == 0 { 0x80 } else { 0 }, &[u8::from(n % 5 != 0)]));
    let clusters: Vec<_> = (0..4).map(|n| (n * 1000, (0..25).map(picture).collect())).collect();
    let cues: Vec<_> = (0..20).map(|n| (n * 200, n as usize / 5)).collect();
    let mut demuxer = file(matroska_with_cues(&[video], &cues, &clusters));
    for (to, key) in [(3.7, 3.6), (1.0, 1.0), (2.5, 2.4), (0.3, 0.2), (0.1, 0.0)] {
        assert_eq!(demuxer.seek(ticks(to)), Ok(ticks(key)), "to {to}");
        let samples = all(&mut *demuxer);
        assert_eq!((samples[0].pts, samples.len()), (ticks(key), 100 - (key * 25.0).round() as usize), "to {to}");
    }
}

/// Pictures that lean on others from the first one on: played from there, wherever a jump goes.
#[test]
fn a_file_without_keyframes() {
    let size = [element(0xB0, &[1, 0]), element(0xBA, &[1, 0])].concat();
    let video = vec![element(0x83, &[1]), element(0x86, b"V_VP8"), element(0xE0, &size)];
    let picture = |n: u64| (n * 20, vec![element(0xA3, &block(1, 0, 0, &[1, n as u8]))]);
    let mut demuxer = file(matroska(&[video], &(0..3500).map(picture).collect::<Vec<_>>()));
    let samples = all(&mut *demuxer);
    assert_eq!((samples.len(), samples[0].pts), (3500, 0));
    assert_eq!(demuxer.seek(30 * SECOND), Ok(0));
    assert_eq!(all(&mut *demuxer).len(), 3500);
}

#[test]
fn opening_at_a_time_starts_there() {
    let server = Arc::new(Server::with("a", read("mkv-h264.mkv")));
    let options = Options { start: ticks(1.7), ..Options::default() };
    let mut demuxer = open_with(&server, "a", Kind::File, options).unwrap();
    let samples = all(&mut *demuxer);
    let key = keyframe_before(&packets("mkv-h264.mkv", 0), 1.7);
    assert!((seconds(of(&samples, 1)[0].pts) - key).abs() < 0.001);
    assert!(samples.iter().all(|s| !s.discontinuity));
}

#[test]
fn a_broken_network_is_read_past() {
    broken("mkv-h264.mkv");
}

/// 0.4 s of sound came in: what the samples decode to, less what isn't to be heard, is as long.
#[test]
fn sound_is_as_long_as_it_was() {
    for name in ["mkv-sounds.mka", "mp4-sounds.mp4", "mov-sounds.mov"] {
        exact(name, 0.4);
    }
}

/// The first frames of one of the clips' tracks.
fn frames(name: &str, id: u32, count: usize) -> (AudioTrack, Vec<Sample>) {
    let mut demuxer = play(name);
    let track = audios(demuxer.info()).into_iter().find(|(track, _)| *track == id).unwrap().1.clone();
    demuxer.select(None, Some(id));
    let mut samples = all(&mut *demuxer);
    samples.truncate(count);
    (track, samples)
}

fn ac3_entry() -> Vec<Vec<u8>> {
    let sound = [element(0xB5, &48_000f32.to_be_bytes()), element(0x9F, &[2])].concat();
    vec![element(0x83, &[2]), element(0x86, b"A_AC3"), element(0xE1, &sound)]
}

fn file(data: Vec<u8>) -> Box<dyn Demuxer> {
    open_with(&Arc::new(Server::with("made", data)), "made", Kind::File, Options::default()).unwrap()
}

/// Several frames in one block, their lengths written in each of the ways there are.
/// Vorbis' second header, with its tags, is often longer than a byte says.
#[test]
fn vorbis_with_long_tags() {
    let (track, samples) = frames("mkv-sounds.mka", 11, 8);
    let header = &track.header;
    let (first, second) = (usize::from(header[1]), usize::from(header[2]));
    assert!(header[0] == 2 && second < 255);
    let tags = [&header[3 + first..3 + first + second], &[0; 700]].concat();
    let sizes = [&[2, first as u8][..], &vec![255; tags.len() / 255], &[(tags.len() % 255) as u8]].concat();
    let private = [&sizes, &header[3..3 + first], &tags, &header[3 + first + second..]].concat();
    let entry = vec![element(0x83, &[2]), element(0x86, b"A_VORBIS"), element(0x63A2, &private)];
    let blocks = samples.iter().map(|s| element(0xA3, &block(1, 0, 0x80, &s.data))).collect();
    let mut demuxer = file(matroska(&[entry], &[(0, blocks)]));
    let info = demuxer.info().clone();
    let (_, found) = audios(&info)[0];
    assert_eq!((found.codec, found.sample_rate, found.channels), (AudioCodec::Vorbis, 48_000, 2));
    assert_eq!(all(&mut *demuxer).len(), 8);
}

#[test]
fn frames_laced_into_blocks() {
    let (_, frames) = frames("mkv-sounds.mka", 2, 8);
    let (first, second) = frames.split_at(4);
    let size = first[0].data.len();
    assert!(frames.iter().all(|f| f.data.len() == size));
    let all_of = |frames: &[Sample]| frames.iter().flat_map(|f| f.data.clone()).collect::<Vec<u8>>();
    let xiph: Vec<u8> = (0..3).flat_map(|_| [vec![255; size / 255], vec![(size % 255) as u8]].concat()).collect();
    let ebml = [&[0x40 | (size >> 8) as u8, size as u8][..], &[0xBF, 0xBF]].concat();
    for (flags, lengths) in [(0x04, Vec::new()), (0x02, xiph), (0x06, ebml)] {
        let of = |frames: &[Sample]| [&[3][..], &lengths, &all_of(frames)].concat();
        let simple = element(0xA3, &block(1, 0, 0x80 | flags, &of(first)));
        let group = element(0xA0, &element(0xA1, &block(1, 128, flags, &of(second))));
        let samples = all(&mut *file(matroska(&[ac3_entry()], &[(0, vec![simple, group])])));
        assert_eq!(samples.len(), 8, "{flags}");
        for (n, (got, expected)) in samples.iter().zip(&frames).enumerate() {
            assert!(got.data == expected.data && got.pts == n as i64 * 320_000, "{flags}, {n}: {}", got.pts);
        }
    }
}

/// A block said to last no time at all is one whose length nobody knew.
#[test]
fn a_block_that_lasts_nothing() {
    let (_, frames) = frames("mkv-sounds.mka", 2, 3);
    let group = |(n, frame): (usize, &Sample)| {
        element(0xA0, &[element(0xA1, &block(1, n as i16 * 32, 0, &frame.data)), element(0x9B, &[0])].concat())
    };
    let blocks = frames.iter().enumerate().map(group).collect();
    let samples = all(&mut *file(matroska(&[ac3_entry()], &[(0, blocks)])));
    assert_eq!(samples.iter().map(|s| (s.duration, s.trim)).collect::<Vec<_>>(), [(Some(320_000), (0, 0)); 3]);
}

/// What every frame starts with left out of the file, and frames packed with zlib.
#[test]
fn frames_made_smaller() {
    let (_, frames) = frames("mkv-sounds.mka", 2, 8);
    for packed in [false, true] {
        let how = if packed { element(0x4254, &[0]) } else { element(0x4255, &[0x0B, 0x77]) };
        let how = if packed { how } else { [element(0x4254, &[3]), how].concat() };
        let encoding = element(0x6240, &[element(0x5033, &[0]), element(0x5034, &how)].concat());
        let mut entry = ac3_entry();
        entry.push(element(0x6D80, &encoding));
        let blocks = frames.iter().enumerate().map(|(n, frame)| {
            let data = match packed {
                true => miniz_oxide::deflate::compress_to_vec_zlib(&frame.data, 6),
                false => frame.data[2..].to_vec(),
            };
            element(0xA3, &block(1, n as i16 * 32, 0x80, &data))
        });
        let samples = all(&mut *file(matroska(&[entry], &[(0, blocks.collect())])));
        assert!(samples.iter().map(|s| &s.data).eq(frames.iter().map(|s| &s.data)), "{packed}");
    }
}

#[test]
fn what_is_damaged_is_passed_over() {
    for name in ["mkv-h264.mkv", "mkv-live.mkv", "mkv-hdr10.mkv"] {
        let data = read(name);
        let whole = all(&mut *play(name));
        let middle = data.len() * 2 / 5;
        for n in 0..12 {
            let at = middle + n * 37;
            let holed = [&data[..at], &[0x55; 90], &data[at + 90..]].concat();
            let samples = all(&mut *file(holed));
            // A cluster, or the rest of one, at most.
            assert!(samples.len() * 3 > whole.len(), "{name}, {n}: {} of {}", samples.len(), whole.len());
            assert!(samples.last().unwrap().pts > ticks(2.5), "{name}, {n}: {}", seconds(samples.last().unwrap().pts));
        }
    }
}

/// How few requests playing takes: one for the file, one for the index at its end, and one from
/// where that says to go.
#[test]
fn requests() {
    let name = "mkv-h264.mkv";
    let server = Arc::new(Server::with(name, read(name)));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    all(&mut *demuxer);
    assert!(server.request_count() <= 3, "{:?}", server.requests.lock().unwrap());
    for _ in 0..20 {
        demuxer.seek(ticks(1.0)).unwrap();
        demuxer.next().unwrap();
    }
    assert!(server.request_count() <= 3 + 20);
}

/// A sound by itself of 64 seconds, in 12 MB.
fn long_sound() -> Vec<u8> {
    let (_, frames) = frames("mkv-sounds.mka", 2, 1);
    let blocks = |cluster: u64| {
        let long = element(0xEC, &vec![0; 60_000]);
        let block = |n: i16| element(0xA3, &block(1, n * 32, 0x80, &frames[0].data));
        (cluster * 320, [vec![long], (0..10).map(block).collect()].concat())
    };
    let data = matroska(&[ac3_entry()], &(0..200).map(blocks).collect::<Vec<_>>());
    assert!(data.len() > 10 << 20);
    data
}

/// Past the end of a sound by itself there is nothing, and what is before isn't read to see it.
#[test]
fn jumping_past_the_end_of_a_sound() {
    let server = Arc::new(Server::with("a", long_sound()));
    let mut demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
    for to in [ticks(64.0), ticks(100.0), Ticks::MAX] {
        let before = *server.sent.lock().unwrap();
        demuxer.seek(to).unwrap();
        let sent = *server.sent.lock().unwrap() - before;
        assert!(sent < 3 << 20, "{sent} bytes to get to {to}");
        assert_eq!(demuxer.next(), Ok(None));
    }
    assert_eq!(demuxer.seek(ticks(63.99)), Ok(ticks(63.968)));
    assert_eq!(all(&mut *demuxer).len(), 1);
}

/// A server that can't give parts of files: what is near the front plays, and what would take
/// reading through all of it says so.
#[test]
fn a_server_without_ranges() {
    let mut server = Server::with("a", long_sound());
    server.without_ranges = true;
    let server = Arc::new(server);
    let mut demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
    assert!(matches!(demuxer.seek(ticks(50.0)), Err(Error::Unsupported(_))));
    let mut demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
    assert_eq!(all(&mut *demuxer).len(), 2_000);
}

#[test]
fn each_track_by_itself() {
    for name in ["mkv-h264.mkv", "mkv-live.mkv", "mkv-front.mkv", "mkv-hdr10.mkv", "mkv-videos.mkv", "mkv-sounds.mka"] {
        alone(name);
    }
}

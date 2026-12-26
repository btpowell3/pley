//! MP4 and MOV against what ffprobe says of the same files.

mod common;

use std::sync::Arc;

use common::*;
use pley_demux::*;

#[test]
fn h264_and_aac_with_the_index_in_front() {
    let name = "mp4-h264.mp4";
    let server = Arc::new(Server::with(name, read(name)));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    let info = demuxer.info().clone();
    assert_eq!(info.container, "mp4");
    assert!((seconds(info.duration.unwrap()) - 3.0).abs() < 0.1, "{:?}", info.duration);
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.par, v.fps), (VideoCodec::H264, 128, 72, (1, 1), Some((24000, 1001))));
    assert_eq!((v.profile, v.bit_depth, v.interlaced, v.rotation), (Some(100), 8, false, 0));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels, a.ordinal), (AudioCodec::Aac, 48_000, 1, 0));
    assert_eq!((a.language.as_deref(), a.default), (Some("fre"), true));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets(name, 0), v.header.len(), 0);
    same("audio", &of(&samples, audio), &packets(name, 1), 0, 0);
    assert!(samples.iter().all(|s| !s.discontinuity && s.duration.is_some() && s.dts.is_some_and(|dts| dts <= s.pts)));
    assert_eq!(server.request_count(), 1, "read front to back");
}

#[test]
fn hdr10_and_ac3_with_the_index_at_the_end() {
    let name = "mp4-hdr10.mp4";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.bit_depth), (VideoCodec::Hevc, 128, 72, 10));
    assert_eq!(v.color, Color { primaries: 9, transfer: 16, matrix: 9, full_range: false });
    let hdr10 = v.hdr10.unwrap();
    assert_eq!((hdr10.green, hdr10.max_luminance, hdr10.max_cll), ((13250, 34500), 10_000_000, 1000));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels, a.bitrate), (AudioCodec::Ac3, 48_000, 6, Some(192_000)));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets(name, 0), v.header.len(), 0);
    same("audio", &of(&samples, audio), &packets(name, 1), 0, 0);
}

#[test]
fn every_video_codec() {
    use VideoCodec::*;
    let expected = [(Vp9, Some(0)), (Av1, Some(0)), (Mpeg2, Some(4)), (Mpeg4, Some(1)), (Hevc, Some(1))];
    let name = "mp4-videos.mp4";
    let info = play(name).info().clone();
    assert_eq!(info.tracks.len(), expected.len());
    for (n, ((id, v), (codec, profile))) in videos(&info).into_iter().zip(expected).enumerate() {
        assert_eq!((v.codec, v.width, v.height, v.fps), (codec, 128, 72, Some((25, 1))));
        assert_eq!((v.profile, v.bit_depth), (profile, 8), "{codec:?}");
        let mut demuxer = play(name);
        demuxer.select(Some(id), None);
        let samples = all(&mut *demuxer);
        same(&format!("{codec:?}"), &samples.iter().collect::<Vec<_>>(), &packets(name, n), v.header.len(), 0);
    }
}

/// Plain numbers are cut into samples as each reader likes: one after another they are the same.
fn same_numbers(what: &str, samples: &[Sample], packets: &[Packet], track: &AudioTrack) {
    let bytes = |samples: &[Sample]| samples.iter().map(|s| s.data.len()).sum::<usize>();
    assert_eq!(bytes(samples), packets.iter().map(|p| p.size).sum::<usize>(), "{what}");
    let rate = (track.sample_rate * track.channels * track.bits / 8) as usize;
    for (n, sample) in samples.iter().enumerate() {
        let expected = bytes(&samples[..n]) as f64 / rate as f64;
        assert!((seconds(sample.pts) - expected).abs() < 1e-6, "{what}: {} at {expected}", seconds(sample.pts));
        assert!((sample.duration.unwrap() - ticks(sample.data.len() as f64 / rate as f64)).abs() <= 1, "{what}");
    }
    assert!(samples.len() < 60, "{what}: {} samples", samples.len());
}

#[test]
fn every_audio_codec() {
    use AudioCodec::*;
    let codecs = [Aac, Ac3, Eac3, TrueHd, Dts, Flac, Alac, Mp3, Mp2, Opus, Pcm];
    let quicktime = [Pcm, Pcm, Pcm, PcmFloat, Aac, Alac];
    for (name, expected) in [("mp4-sounds.mp4", &codecs[..]), ("mov-sounds.mov", &quicktime)] {
        let info = play(name).info().clone();
        assert_eq!(info.tracks.len(), expected.len());
        for (n, ((id, a), codec)) in audios(&info).into_iter().zip(expected).enumerate() {
            assert_eq!((a.codec, a.ordinal, a.channels), (*codec, n, 2), "{name} {n}");
            let slow = name.starts_with("mov") || *codec == Pcm;
            assert_eq!(a.sample_rate, if slow { 8_000 } else { 48_000 }, "{codec:?}");
            let mut demuxer = play(name);
            demuxer.select(None, Some(id));
            let samples = all(&mut *demuxer);
            let mut packets = packets(name, n);
            if matches!(codec, Pcm | PcmFloat) {
                same_numbers(&format!("{name} {n}"), &samples, &packets, a);
                continue;
            }
            packets.iter_mut().zip(&samples).for_each(|(p, s)| p.keyframe = s.keyframe);
            same(&format!("{codec:?}"), &samples.iter().collect::<Vec<_>>(), &packets, 0, 0);
            assert!(samples.iter().all(|s| s.duration.is_some()), "{codec:?}");
        }
    }
}

/// Rates of 88.2 kHz and more don't fit where a sound's is said: a box beside it says it, or nothing
/// but the track's clock.
#[test]
fn numbers_at_a_rate_that_does_not_fit() {
    let name = "mp4-sounds.mp4";
    let whole = play(name);
    let (id, track) = audios(whole.info())[10];
    assert_eq!((track.codec, track.sample_rate), (AudioCodec::Pcm, 8_000));
    let rate_box = [&words([16])[..], b"srat", &words([0, 96_000])].concat();
    for (more, rate) in [(&[][..], 8_000), (&rate_box, 96_000)] {
        let data = made_over(&read(name), &|name, body| {
            (name == b"stsd" && &body[12..16] == b"ipcm").then(|| {
                let size = body.len() - 8 + more.len();
                [&body[..8], &words([size as u32]), &body[12..40], &[0; 4], &body[44..], more].concat()
            })
        });
        let mut demuxer = open_with(&Arc::new(Server::with(name, data)), name, Kind::File, Options::default()).unwrap();
        let expected = AudioTrack { sample_rate: rate, bitrate: Some(rate * 32), ..track.clone() };
        let info = demuxer.info().clone();
        assert_eq!(audios(&info).last(), Some(&(id, &expected)));
        demuxer.select(None, Some(id));
        assert_eq!(all(&mut *demuxer).iter().map(|s| s.data.len()).sum::<usize>(), 8_000 * 4 * 2 / 5);
    }
}

/// Of the two halves of HDR10's metadata a stream may have one alone, and the file the other.
#[test]
fn hdr10_said_half_by_the_stream_and_half_by_the_file() {
    let name = "mp4-hdr10.mp4";
    let whole = videos(play(name).info())[0].1.hdr10.unwrap();
    let light = [&words([12])[..], b"clli", &words([2_000 << 16 | 300])].concat();
    let points = [1, 2, 3, 4, 5, 6, 7, 8].map(u16::to_be_bytes).concat();
    let mastering = [&words([32])[..], b"mdcv", &points, &words([40_000_000, 50])].concat();
    let of_file = Hdr10 {
        green: (1, 2),
        blue: (3, 4),
        red: (5, 6),
        white: (7, 8),
        max_luminance: 40_000_000,
        min_luminance: 50,
        max_cll: 2_000,
        max_fall: 300,
    };
    let both = [&light[..], &mastering].concat();
    let says = |left_out: Option<u8>| {
        let mut data = made_over(&read(name), &|name, body| {
            (name == b"stsd")
                .then(|| [&body[..8], &words([(body.len() - 8 + both.len()) as u32]), &body[12..], &both].concat())
        });
        // The message becomes one nobody knows.
        for at in 0..data.len() - 3 {
            if data[at..].starts_with(&[0x4E, 1]) && Some(data[at + 2]) == left_out {
                data[at + 2] = 200;
            }
        }
        let server = Arc::new(Server::with(name, data));
        let demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
        videos(demuxer.info())[0].1.hdr10.unwrap()
    };
    assert_eq!(says(None), whole);
    assert_eq!(says(Some(144)), Hdr10 { max_cll: 2_000, max_fall: 300, ..whole });
    assert_eq!(says(Some(137)), Hdr10 { max_cll: whole.max_cll, max_fall: whole.max_fall, ..of_file });
}

/// A sample of plain numbers is a frame of all the channels, unless it says that it lasts longer.
#[test]
fn numbers_of_many_frames_a_sample() {
    let name = "mp4-sounds.mp4";
    // One sample for each chunk, as long as the chunk is.
    let data = made_over(&read(name), &|name, body| {
        let ours = name == b"stbl" && body.windows(4).any(|w| w == b"ipcm");
        ours.then(|| {
            let mut runs = Vec::new();
            places(body, 0, body.len(), b"stsc", &mut runs);
            let word = |at: usize| u32::from_be_bytes(body[at..at + 4].try_into().unwrap());
            let count = word(runs[0] + 4) as usize;
            let run = |n: usize| (word(runs[0] + 8 + 12 * n), word(runs[0] + 12 + 12 * n));
            let frames = (1..=20).map(|chunk| (0..count).map(run).take_while(|run| run.0 <= chunk).last().unwrap().1);
            let frames: Vec<u32> = frames.collect();
            assert_eq!(frames.iter().sum::<u32>(), 3_200);
            made_over(body, &|name, _| match name {
                b"stts" => Some(words([0, 20].into_iter().chain(frames.iter().flat_map(|n| [1, *n])))),
                b"stsc" => Some(words([0, 1, 1, 1, 1])),
                b"stsz" => Some(words([0, 0, 20].into_iter().chain(frames.iter().map(|n| n * 4)))),
                _ => None,
            })
        })
    });
    let sound = |data: Vec<u8>, from: f64| {
        let mut demuxer = open_with(&Arc::new(Server::with(name, data)), name, Kind::File, Options::default()).unwrap();
        let id = audios(demuxer.info())[10].0;
        demuxer.select(None, Some(id));
        if from > 0.0 {
            demuxer.seek(ticks(from)).unwrap();
        }
        all(&mut *demuxer)
    };
    let bytes = |samples: &[Sample]| samples.iter().flat_map(|s| s.data.clone()).collect::<Vec<u8>>();
    let (frames, long) = (sound(read(name), 0.0), sound(data.clone(), 0.0));
    assert_eq!(long.len(), 20);
    assert!(bytes(&long) == bytes(&frames));
    assert_eq!(long[0].duration, Some(155 * SECOND / 8_000));
    let late = sound(data, 0.3);
    assert!((0.27..=0.3).contains(&seconds(late[0].pts)));
    assert!(bytes(&frames).ends_with(&bytes(&late)));
}

/// QuickTime's big-endian numbers come out as its little-endian ones do.
#[test]
fn numbers_are_little_endian() {
    let info = play("mov-sounds.mov").info().clone();
    let data = |n: usize| {
        let mut demuxer = play("mov-sounds.mov");
        demuxer.select(None, Some(info.tracks[n].0));
        all(&mut *demuxer).into_iter().flat_map(|s| s.data).collect::<Vec<u8>>()
    };
    let (little, big, longer) = (data(0), data(1), data(2));
    assert_eq!(little, big);
    assert_eq!(little.len() / 2, longer.len() / 3);
    for (short, long) in little.as_chunks::<2>().0.iter().zip(longer.as_chunks::<3>().0) {
        assert!(i16::from_le_bytes(*short).abs_diff(i16::from_le_bytes([long[1], long[2]])) < 3);
    }
}

/// QuickTime's numbers of one byte have a sign, which a decoder's have not.
#[test]
fn numbers_of_one_byte() {
    let name = "mov-sounds.mov";
    let info = play(name).info().clone();
    // The same bytes, taken for four channels of one each.
    let data = made_over(&read(name), &|name, body| {
        (name == b"stsd" && [&b"sowt"[..], b"twos"].contains(&&body[12..16])).then(|| {
            assert_eq!(body[32..36], [0, 2, 0, 16]);
            [&body[..32], &[0, 4, 0, 8], &body[36..]].concat()
        })
    });
    let server = Arc::new(Server::with(name, data));
    for n in [0, 1] {
        let sound = |mut demuxer: Box<dyn Demuxer>| {
            demuxer.select(None, Some(info.tracks[n].0));
            all(&mut *demuxer).into_iter().flat_map(|s| s.data).collect::<Vec<u8>>()
        };
        let demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
        let track = audios(demuxer.info())[n].1;
        assert_eq!((track.channels, track.bits, track.bitrate), (4, 8, Some(256_000)));
        let mut expected = sound(play(name));
        if n == 1 {
            expected.as_chunks_mut::<2>().0.iter_mut().for_each(|sample| sample.reverse());
        }
        expected.iter_mut().for_each(|byte| *byte ^= 0x80);
        assert!(sound(demuxer) == expected, "{n}");
    }
}

#[test]
fn fragments() {
    for name in ["fmp4-sidx.mp4", "fmp4-mfra.mp4", "fmp4-bare.mp4"] {
        let mut demuxer = play(name);
        let info = demuxer.info().clone();
        let length = seconds(info.duration.unwrap());
        // The one with an index of segments has no edit list: its video starts and ends 83 ms later.
        let late = if name == "fmp4-sidx.mp4" { 0.0834 } else { 0.0 };
        assert!((2.95..3.05).contains(&(length - late)), "{name}: {length}");
        let (video, v) = videos(&info)[0];
        assert_eq!((v.codec, v.width, v.height), (VideoCodec::H264, 128, 72));
        assert_eq!(v.fps, Some((24000, 1001)), "{name}");
        let samples = all(&mut *demuxer);
        same(name, &of(&samples, video), &packets(name, 0), v.header.len(), 0);
        same(name, &of(&samples, audios(&info)[0].0), &packets(name, 1), 0, 0);
    }
}

/// An index of all the fragments saves looking for them, at the end of the file or anywhere in it.
#[test]
fn an_index_before_the_fragments() {
    let name = "fmp4-sidx.mp4";
    let mut data = read(name);
    let find = |what: &[u8]| (0..data.len()).filter(|at| data[*at..].starts_with(what)).collect::<Vec<_>>();
    let (indexes, last) = (find(b"sidx"), *find(b"mdat").last().unwrap() - 4);
    // The last fragment is a large one.
    let more = 8 << 20;
    for at in [last].into_iter().chain(indexes.iter().map(|at| at + 36 + 5 * 12)) {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) + more;
        data[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    data.resize(data.len() + more as usize, 0);
    let server = Arc::new(Server::with(name, data.clone()));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    assert_eq!(server.request_count(), 1);
    demuxer.seek(ticks(2.6)).unwrap();
    assert!(server.request_count() <= 2);
    seeks(name, &server, 0.0002);
    // One of the first half alone isn't used, nor one that goes on past the end of the file.
    for (at, value) in [(34, &[0, 3][..]), (36, &[0x7F; 4])] {
        let mut odd = data.clone();
        for from in &indexes {
            odd[from + at..from + at + value.len()].copy_from_slice(value);
        }
        seeks(name, &Arc::new(Server::with(name, odd)), 0.0002);
    }
}

/// Older fragments' tracks lie where the one before ends, which may be one that isn't read here.
#[test]
fn fragments_after_those_of_an_unknown_track() {
    let name = "fmp4-bare.mp4";
    let mut data = read(name);
    let all_of = |data: &[u8], name: &[u8]| (0..data.len()).filter(|at| data[*at..].starts_with(name)).collect();
    let (heads, runs): (Vec<usize>, Vec<usize>) = (all_of(&data, b"tfhd"), all_of(&data, b"trun"));
    for (head, run) in heads.into_iter().zip(runs) {
        assert_eq!(data[head + 5], 2, "it lies where its fragment starts");
        data[head + 5] = 0;
        if data[head + 11] == 2 {
            data[run + 12..run + 16].fill(0);
        }
    }
    let sound = |data: Vec<u8>| {
        let server = Arc::new(Server::with(name, data));
        let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
        demuxer.select(None, Some(2));
        all(&mut *demuxer)
    };
    let expected = sound(read(name));
    assert!(sound(data.clone()) == expected);
    let video = data.windows(4).position(|w| w == b"vide").unwrap();
    data[video..video + 4].copy_from_slice(b"text");
    assert!(sound(data.clone()) == expected);
}

/// A fragment that says its first picture lies before it, and its next is larger than any: reading
/// goes on with the fragment after it, not with the one after that picture.
#[test]
fn a_damaged_fragment_whose_samples_lie_before_it() {
    let name = "fmp4-bare.mp4";
    let mut data = read(name);
    let find = |from: usize, name: &[u8]| from + data[from..].windows(4).position(|w| w == name).unwrap();
    let moof = find(find(0, b"moof") + 4, b"moof") - 4;
    let trun = find(moof, b"trun");
    assert_eq!(data[trun + 4..trun + 8], [0, 0, 0x0A, 5], "its place, its flags, and each one's size and time");
    data[trun + 12..trun + 16].copy_from_slice(&(100 - moof as i32).to_be_bytes());
    data[trun + 28..trun + 32].fill(0xFF);
    let server = Arc::new(Server::with(name, data));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    let whole = all(&mut *play(name));
    let samples: Vec<Sample> = (0..=whole.len()).map_while(|_| demuxer.next().unwrap()).collect();
    assert!(samples.len() < whole.len(), "it never ends");
    // The first fragment, and all from the third on.
    assert!(samples.ends_with(&whole[whole.len() - 60..]));
}

/// Smooth Streaming's files and those of older writers don't say when each fragment starts: their
/// index does, or how long those before it are.
#[test]
fn fragments_that_do_not_say_when_they_start() {
    for name in ["fmp4-mfra.mp4", "fmp4-bare.mp4", "fmp4-sidx.mp4"] {
        let mut data = read(name);
        for at in 0..data.len() - 4 {
            if &data[at..at + 4] == b"tfdt" {
                data[at..at + 4].copy_from_slice(b"free");
            }
        }
        let server = Arc::new(Server::with(name, data));
        let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
        assert!(all(&mut *demuxer) == all(&mut *play(name)), "{name}");
        let duration = demuxer.info().duration.map(seconds);
        assert!(duration.is_none_or(|end| (2.95..3.1).contains(&end)), "{name}: {duration:?}");
        assert_eq!(duration.is_some(), name != "fmp4-bare.mp4");
        seeks(name, &server, 0.0002);
    }
}

/// The clip in fragments with the samples of the first one listed in the index of the file, as
/// FFmpeg writes one it can't go back in.
fn mixed() -> Vec<u8> {
    let data = read("fmp4-bare.mp4");
    let moof = data.windows(4).position(|w| w == b"moof").unwrap() - 4;
    let word = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
    let after = moof + word(moof) as usize;
    let mut runs = Vec::new();
    places(&data, moof, after, b"trun", &mut runs);
    let made = |start: usize| {
        let track = std::cell::Cell::new(0);
        made_over(&data[..moof], &|name, body| {
            // It seems to end where the fragments start.
            if name == b"mvhd" {
                return Some([&body[..16], &words([24_024]), &body[20..]].concat());
            }
            let run = (name == b"stbl").then(|| runs[track.replace(track.get() + 1)])?;
            let (video, count) = (word(run) & 0x800 != 0, word(run + 4));
            let (from, each) = if video { (run + 16, 8) } else { (run + 12, 4) };
            let of = |at: usize| (0..count as usize).map(move |n| word(from + n * each + at));
            let shown = of(4).flat_map(|offset| [1, offset]);
            let tables = [
                (b"stts", words([0, 1, count, if video { 1001 } else { 1024 }])),
                (b"ctts", if video { words([0, count].into_iter().chain(shown)) } else { words([0, 0]) }),
                (b"stsz", words([0, 0, count].into_iter().chain(of(0)))),
                (b"stsc", words([0, 1, 1, count, 1])),
                (b"stco", words([0, 1, start as u32 + word(run + 8) - word(moof)])),
            ];
            let keys = video.then(|| (b"stss", words([0, 1, 1])));
            let mut inside = body[..u32::from_be_bytes(body[..4].try_into().unwrap()) as usize].to_vec();
            for (name, table) in tables.into_iter().chain(keys) {
                inside.extend([&words([table.len() as u32 + 8]), &name[..], &table].concat());
            }
            Some(inside)
        })
    };
    [&made(made(0).len()), &data[after..]].concat()
}

#[test]
fn the_first_samples_in_the_index_and_the_rest_in_fragments() {
    let name = "fmp4-bare.mp4";
    let server = Arc::new(Server::with(name, mixed()));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    let mut whole = play(name);
    assert_eq!(demuxer.info(), whole.info());
    assert!(all(&mut *demuxer) == all(&mut *whole));
    seeks(name, &server, 0.0002);
    broken_among(name, &|| Arc::new(Server::with(name, mixed())));
}

/// The clip with every two of its fragments made one, with two keyframes in it, and at the end where
/// the first so many of them start.
fn long_fragments(listed: usize) -> Vec<u8> {
    let data = read("fmp4-bare.mp4");
    let word = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let mut moofs: Vec<usize> =
        (4..data.len() - 4).filter(|at| &data[*at..at + 4] == b"moof").map(|at| at - 4).collect();
    let mut out = data[..moofs[0]].to_vec();
    let mut starts = Vec::new();
    moofs.push(data.len());
    // Their headers, and how long the rest of their index is.
    let (head, index) = (24, |at: usize| word(at) - 24);
    for pair in moofs[..moofs.len() - 1].chunks(2) {
        let whole = head + pair.iter().map(|at| index(*at)).sum::<usize>();
        let (mut inside, mut samples) = (data[pair[0] + 8..pair[0] + head].to_vec(), Vec::new());
        for at in pair {
            let (moof, mdat) = (&data[*at..at + word(*at)], at + word(*at));
            let moved = whole + samples.len();
            let made = made_over(moof, &|name, body| {
                (name == b"trun").then(|| {
                    let place = u32::from_be_bytes(body[8..12].try_into().unwrap()) as usize - moof.len() + moved;
                    [&body[..8], &words([place as u32]), &body[12..]].concat()
                })
            });
            inside.extend(&made[head..]);
            samples.extend(&data[mdat + 8..mdat + word(mdat)]);
        }
        let mut times = Vec::new();
        places(&data, pair[0], pair[0] + word(pair[0]), b"tfdt", &mut times);
        // Its first picture is shown two frames after it is decoded.
        starts.push([&words([word(times[0] + 8) as u32 + 2002, out.len() as u32])[..], &[1; 3]].concat());
        out.extend([&words([whole as u32]), &b"moof"[..], &inside].concat());
        out.extend([&words([samples.len() as u32 + 8]), &b"mdat"[..], &samples].concat());
    }
    starts.truncate(listed);
    let index = [words([0, 1, 0, starts.len() as u32]), starts.concat()].concat();
    let size = index.len() as u32 + 8;
    let index = [words([size + 24]), b"mfra".to_vec(), words([size]), b"tfra".to_vec(), index];
    [out, index.concat(), words([16]), b"mfro".to_vec(), words([0, size + 24])].concat()
}

#[test]
fn fragments_with_several_keyframes() {
    let name = "fmp4-bare.mp4";
    let server = Arc::new(Server::with(name, long_fragments(3)));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    assert!(all(&mut *demuxer) == all(&mut *play(name)));
    // The file ends with the last of them, listed or not.
    let some = Arc::new(Server::with(name, long_fragments(1)));
    let some = open_with(&some, name, Kind::File, Options::default()).unwrap();
    assert_eq!([some.info().duration, demuxer.info().duration], [play(name).info().duration; 2]);
    seeks(name, &server, 0.0002);
}

/// A fragment that says its samples last longer than numbers go.
#[test]
fn a_length_no_one_can_show() {
    let mut data = read("fmp4-bare.mp4");
    let moof = data.windows(4).rposition(|w| w == b"moof").unwrap();
    let find = |data: &[u8], name: &[u8]| moof + data[moof..].windows(4).position(|w| w == name).unwrap();
    let (tfhd, trun) = (find(&data, b"tfhd"), find(&data, b"trun"));
    assert_eq!(data[tfhd + 7] & 8, 8, "it says how long its samples last");
    data[tfhd + 12..tfhd + 16].fill(0xFF);
    // As many as a number holds, and nothing said of each.
    data[trun + 6] = 0;
    data[trun + 8..trun + 12].fill(0xFF);
    let server = Arc::new(Server::with("a", data));
    let demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
    assert_eq!(demuxer.info().duration, None);
}

#[test]
fn seeking() {
    for name in ["mp4-h264.mp4", "fmp4-sidx.mp4", "fmp4-mfra.mp4", "fmp4-bare.mp4"] {
        for without_lengths in [false, true] {
            let mut server = Server::with(name, read(name));
            server.without_lengths = without_lengths;
            seeks(name, &Arc::new(server), 0.0002);
        }
    }
}

/// An index that names keyframes, but none.
#[test]
fn pictures_that_nobody_says_are_keyframes() {
    let name = "mp4-h264.mp4";
    let (mut data, mut found) = (read(name), Vec::new());
    places(&data, 0, data.len(), b"stss", &mut found);
    data[found[0] + 4..found[0] + 8].fill(0);
    let server = Arc::new(Server::with(name, data));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    assert!(all(&mut *demuxer) == all(&mut *play(name)));
    seeks(name, &server, 0.0002);
}

#[test]
fn a_broken_network_is_read_past() {
    for name in ["mp4-h264.mp4", "fmp4-bare.mp4"] {
        broken(name);
    }
}

/// Every box of a kind in an index, by the place of its body.
fn places(data: &[u8], from: usize, to: usize, wanted: &[u8; 4], found: &mut Vec<usize>) {
    let mut at = from;
    while at + 8 <= to {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let name = &data[at + 4..at + 8];
        if name == wanted {
            found.push(at + 8);
        } else if [&b"moov"[..], b"trak", b"mdia", b"minf", b"stbl", b"moof", b"traf"].contains(&name) {
            places(data, at + 8, at + size, wanted, found);
        }
        at += size.max(8);
    }
}

/// The clip with all its video first and all its sound megabytes further on.
fn badly_interleaved(name: &str) -> Vec<u8> {
    let data = read(name);
    let word = |at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let mut tables = Vec::new();
    places(&data, 0, data.len(), b"stco", &mut tables);
    assert_eq!(tables.len(), 2);
    let mut starts: Vec<usize> =
        tables.iter().flat_map(|t| (0..word(t + 4)).map(|n| word(t + 8 + 4 * n)).collect::<Vec<_>>()).collect();
    starts.sort_unstable();
    starts.push(data.len());
    let mut out = data[..starts[0]].to_vec();
    for table in tables {
        for entry in (0..word(table + 4)).map(|n| table + 8 + 4 * n) {
            let from = word(entry);
            let to = starts[starts.iter().position(|s| *s == from).unwrap() + 1];
            let at = out.len() as u32;
            out[entry..entry + 4].copy_from_slice(&at.to_be_bytes());
            out.extend_from_slice(&data[from..to]);
        }
        out.resize(out.len() + (3 << 20), 0);
    }
    out
}

#[test]
fn tracks_far_apart_are_read_side_by_side() {
    let name = "mp4-h264.mp4";
    let server = Arc::new(Server::with(name, badly_interleaved(name)));
    let mut demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    let samples = all(&mut *demuxer);
    assert_eq!(server.request_count(), 2, "one for each");
    same("video", &of(&samples, 1), &packets(name, 0), videos(demuxer.info())[0].1.header.len(), 0);
    same("audio", &of(&samples, 2), &packets(name, 1), 0, 0);
    let mut reached = [0.0; 3];
    for sample in &samples {
        reached[sample.track as usize] = seconds(sample.dts.unwrap());
        assert!(f64::abs(reached[1] - reached[2]) < 1.1, "never far apart: {reached:?}");
    }
    seeks(name, &server, 0.0002);
}

/// Sound that is chosen on the way starts where the video is.
#[test]
fn another_sound_goes_on_with_the_video() {
    let name = "mp4-h264.mp4";
    let mut demuxer = play(name);
    let (video, audio) = (videos(demuxer.info())[0].0, audios(demuxer.info())[0].0);
    demuxer.select(Some(video), None);
    let mut at = 0;
    while at < ticks(1.5) {
        at = demuxer.next().unwrap().unwrap().dts.unwrap();
    }
    demuxer.select(Some(video), Some(audio));
    let samples = all(&mut *demuxer);
    let sounds = of(&samples, audio);
    assert!((sounds[0].pts - at).abs() < ticks(0.05), "{} with {}", seconds(sounds[0].pts), seconds(at));
    assert!(sounds[0].discontinuity);
    let whole = all(&mut *play(name));
    assert!(of(&whole, audio).iter().rev().zip(sounds[1..].iter().rev()).all(|(a, b)| a == b));
}

#[test]
fn each_track_by_itself() {
    for name in [
        "mp4-h264.mp4",
        "mp4-hdr10.mp4",
        "mp4-videos.mp4",
        "mp4-sounds.mp4",
        "mov-sounds.mov",
        "fmp4-bare.mp4",
        "fmp4-mfra.mp4",
        "fmp4-sidx.mp4",
    ] {
        alone(name);
    }
}

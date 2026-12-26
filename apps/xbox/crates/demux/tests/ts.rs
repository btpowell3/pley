//! MPEG-TS and M2TS against what ffprobe says of the same files.

mod common;

use std::sync::Arc;

use common::*;
use pley_demux::*;

#[test]
fn h264_and_aac() {
    let name = "ts-h264.ts";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    assert_eq!(info.container, "ts");
    assert!((seconds(info.duration.unwrap()) - 3.02).abs() < 0.01, "{:?}", info.duration);
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::H264, 128, 72, Some((24000, 1001))));
    assert!(v.header.starts_with(&[0, 0, 0, 1, 0x67]));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Aac, 48_000, 1));
    assert_eq!((a.language.as_deref(), a.header.len()), (Some("fre"), 2));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &from_zero(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &from_zero(name, 1), 0, 7);
    assert!(samples.iter().all(|s| !s.discontinuity));
}

#[test]
fn hevc_and_eac3() {
    let name = "ts-hevc.ts";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.bit_depth), (VideoCodec::Hevc, 128, 72, 10));
    assert_eq!((v.color.transfer, v.hdr10.unwrap().max_cll, v.fps), (16, 1000, Some((24000, 1001))));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Eac3, 48_000, 6));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &from_zero(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &from_zero(name, 1), 0, 0);
}

#[test]
fn mpeg2_and_mp2() {
    let name = "ts-mpeg2.ts";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::Mpeg2, 128, 72, Some((24000, 1001))));
    assert!(v.header.starts_with(&[0, 0, 1, 0xB3]));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels, a.bitrate), (AudioCodec::Mp2, 48_000, 1, Some(32_000)));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &from_zero(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &from_zero(name, 1), 0, 0);
}

#[test]
fn every_audio_codec() {
    use AudioCodec::*;
    for (name, expected) in [("ts-sounds.ts", &[Aac, Ac3, Dts, Mp3, Mp2, Eac3][..]), ("ts-latm.ts", &[Aac])] {
        let info = play(name).info().clone();
        assert_eq!(info.tracks.len(), expected.len());
        for (n, ((id, a), codec)) in audios(&info).into_iter().zip(expected).enumerate() {
            assert_eq!((a.codec, a.ordinal, a.channels, a.sample_rate), (*codec, n, 2, 48_000), "{name} {n}");
            let mut demuxer = play(name);
            demuxer.select(None, Some(id));
            let samples = all(&mut *demuxer);
            let what = format!("{name} {codec:?}");
            let samples = samples.iter().collect::<Vec<_>>();
            match (codec, name) {
                (Aac, "ts-sounds.ts") => same(&what, &samples, &from_zero(name, n), 0, 7),
                (Aac, _) => assert_eq!(samples.len(), packets(name, n).len()),
                _ => same(&what, &samples, &from_zero(name, n), 0, 0),
            }
            assert!(samples.iter().all(|s| s.duration.is_some()), "{what}");
        }
    }
}

#[test]
fn seeking() {
    for name in ["ts-h264.ts", "ts-hevc.ts", "ts-mpeg2.ts"] {
        let server = Arc::new(Server::with(name, read(name)));
        seeks(name, &server, 0.0011);
    }
}

#[test]
fn a_broken_network_is_read_past() {
    broken("ts-h264.ts");
}

/// Opens an MPEG-TS made on the spot.
fn file(data: Vec<u8>) -> Box<dyn Demuxer> {
    open_with(&Arc::new(Server::with("made", data)), "made", Kind::File, Options::default()).unwrap()
}

fn live(server: &Arc<Server>) -> Box<dyn Demuxer> {
    open_with(server, "live", Kind::LiveTs, Options::default()).unwrap()
}

#[test]
fn a_blu_ray() {
    use AudioCodec::*;
    let name = "bluray.m2ts";
    let info = play(name).info().clone();
    let codecs: Vec<_> = audios(&info).iter().map(|(_, a)| (a.codec, a.ordinal)).collect();
    // The AC-3 inside TrueHD counts, as it does for ffprobe, though this one has none.
    assert_eq!(codecs, [(TrueHd, 0), (Pcm, 2), (Dts, 3), (Ac3, 4)]);
    for (n, (id, a)) in audios(&info).into_iter().map(|(id, a)| (a.ordinal, (id, a))) {
        assert_eq!((a.sample_rate, a.channels), (48_000, 2));
        let mut demuxer = play(name);
        demuxer.select(None, Some(id));
        let samples = all(&mut *demuxer);
        let mut packets = from_zero(name, n);
        packets.iter_mut().zip(&samples).for_each(|(p, s)| p.keyframe = s.keyframe);
        same(&format!("{:?}", a.codec), &samples.iter().collect::<Vec<_>>(), &packets, 0, if n == 2 { 4 } else { 0 });
    }
}

/// The stamp before each of a disc's packets may look like a packet's beginning for many of them in
/// a row, and a network gives a file in pieces of any length.
#[test]
fn stamps_that_look_like_packets() {
    let name = "bluray.m2ts";
    let info = play(name).info().clone();
    let sounds = |what: &str, data: &[u8], piece: Option<usize>| {
        let mut server = Server::with(name, data.to_vec());
        server.piece = piece;
        let server = Arc::new(server);
        let read = |(id, _): &(u32, Track)| {
            let opened = open_with(&server, name, Kind::File, Options::default());
            let mut demuxer = opened.unwrap_or_else(|e| panic!("{what}: {e}"));
            assert_eq!(demuxer.info(), &info, "{what}");
            demuxer.select(None, Some(*id));
            let whole = all(&mut *demuxer);
            let landed = demuxer.seek(ticks(0.1)).unwrap();
            (whole, landed, all(&mut *demuxer))
        };
        info.tracks.iter().map(read).collect::<Vec<_>>()
    };
    let whole = sounds("as it is", &read(name), None);
    // Once it is known where the packets are, and from the first one on.
    for from in [8, 0] {
        let mut data = read(name);
        data.as_chunks_mut::<192>().0.iter_mut().skip(from).for_each(|packet| packet[1] = 0x47);
        for piece in [192, 193, 1460, 64 << 10] {
            let what = format!("from packet {from}, {piece} bytes at once");
            assert!(sounds(&what, &data, Some(piece)) == whole, "{what}");
        }
    }
}

/// The same where a jump looks for its place, among pictures as long as a disc's.
#[test]
fn seeking_among_stamps_that_look_like_packets() {
    let name = "ts-hevc.ts";
    let filler = [&[0, 0, 1, 0x4C, 1][..], &[0xFF; 60_000]].concat();
    let mut units: Vec<Unit> = Vec::new();
    for sample in all(&mut *play(name)) {
        let time = |t: Ticks| 90_000 + t * 9 / 1000;
        let times = Some((time(sample.pts), time(sample.dts.unwrap_or(sample.pts))));
        let more = if sample.track == 0x100 { &filler[..] } else { &[] };
        units.push(Unit { pid: sample.track as u16, times, data: [&sample.data, more].concat(), part: None });
    }
    units.sort_by_key(|unit| unit.times.unwrap().1);
    let packets = mux(&[(0x24, 0x100, &[]), (0x87, 0x101, &[])], &units);
    let mut server = Server::with(name, packets.chunks(188).flat_map(|p| [&[0, 0x47, 0, 0], p].concat()).collect());
    server.piece = Some(193);
    let server = Arc::new(server);
    let demuxer = open_with(&server, name, Kind::File, Options::default()).unwrap();
    assert!((seconds(demuxer.info().duration.unwrap()) - 3.02).abs() < 0.02, "{:?}", demuxer.info().duration);
    seeks(name, &server, 0.0011);
}

/// The frames of the test clip's track of a codec.
fn frames(codec: AudioCodec) -> Vec<Vec<u8>> {
    let mut demuxer = play("mkv-sounds.mka");
    let id = audios(demuxer.info()).iter().find(|(_, a)| a.codec == codec).unwrap().0;
    demuxer.select(None, Some(id));
    all(&mut *demuxer).into_iter().map(|s| s.data).collect()
}

/// Discs' 7.1 in E-AC-3 is plain AC-3 of 5.1 for older receivers, and frames that add to it.
#[test]
fn ac3_with_more_channels_beside_it() {
    let core = frames(AudioCodec::Ac3);
    // A substream that depends on it, of 1024 bytes and six blocks: a stereo pair, at the back.
    let fields = [(0x0B77, 16), (1, 2), (0, 3), (511, 11), (0, 2), (3, 2), (2, 3), (0, 1), (16, 5), (0, 6), (1, 1)];
    let bits = fields.iter().chain(&[(1 << 9, 16)]).fold(0u128, |all, (value, bits)| all << bits | value);
    let more = [&(bits << (128 - 68)).to_be_bytes()[..], &[0; 1008]].concat();
    let whole: Vec<Vec<u8>> = core.iter().map(|core| [&core[..], &more].concat()).collect();
    // Two of 32 ms in each packet.
    let units = (0..).zip(whole.chunks(2)).map(|(n, two)| {
        let time = 90_000 + n * 5760;
        Unit { pid: 0x102, times: Some((time, time)), data: two.concat(), part: None }
    });
    let mut demuxer = file(mux(&[(0x87, 0x102, &[])], &units.collect::<Vec<_>>()));
    let samples = all(&mut *demuxer);
    let (_, track) = audios(demuxer.info())[0];
    let clip = play("mkv-sounds.mka");
    let alone = audios(clip.info()).iter().find(|(_, a)| a.codec == AudioCodec::Ac3).unwrap().1.channels;
    assert_eq!((track.codec, track.channels), (AudioCodec::Eac3, alone + 2));
    assert!(samples.iter().map(|s| &s.data).eq(&whole));
    assert!(samples.iter().enumerate().all(|(n, s)| (seconds(s.pts) - n as f64 * 0.032).abs() < 1e-6));
}

/// Packets of a PID with tables, one right after the other.
fn sections(pid: u16, tables: &[&[u8]]) -> Vec<u8> {
    let (data, mut at, mut out) = (tables.concat(), 0, Vec::new());
    let starts: Vec<usize> = (0..tables.len()).map(|n| tables[..n].concat().len()).collect();
    while at < data.len() {
        let next = starts.iter().find(|start| (at..at + 183).contains(*start));
        let pointer = next.map(|start| (start - at) as u8);
        let end = data.len().min(at + 184 - pointer.iter().len());
        out.extend([0x47, (pid >> 8) as u8 | if pointer.is_some() { 0x40 } else { 0 }, pid as u8, 0x10]);
        out.extend(pointer);
        out.extend(&data[at..end]);
        out.resize(out.len().next_multiple_of(188), 0xFF);
        at = end;
    }
    out
}

/// Programs may share the PID of their tables, and a packet hold the end of one and the next.
#[test]
fn tables_that_share_their_packets() {
    let frames = frames(AudioCodec::Ac3);
    let time = |n: usize| 90_000 + n as i64 * 2880;
    let unit = |n: usize| Unit { pid: 0x101, times: Some((time(n), time(n))), data: frames[n % 3].clone(), part: None };
    let packets = mux(&[(0x81, 0x101, &[])], &(0..200).map(unit).collect::<Vec<_>>());
    let whole = all(&mut *file(packets.clone()));
    // Its first two packets are the tables.
    let packets = &packets[2 * 188..];
    for (apart, about) in [(true, 0), (false, 0), (false, 250), (false, 181), (false, 182)] {
        let about = [&[0x80, about as u8][..], &vec![1; about]].concat();
        let first = table(2, 1, &program(&[(0x81, 0x101, &about)]));
        let second = table(2, 2, &program(&[(0x81, 0x201, &about), (0x81, 0x202, &[])]));
        let mut data = sections(0, &[&table(0, 1, &[0, 1, 0xF0, 0, 0, 2, 0xF0, 0])]);
        for packets in packets.chunks(5 * 188) {
            if apart {
                data.extend([&first, &second].map(|table| sections(0x1000, &[table])).concat());
            } else {
                data.extend(sections(0x1000, &[&first, &second, &first, &second]));
            }
            data.extend_from_slice(packets);
        }
        let mut demuxer = file(data);
        let what = format!("{} bytes each, apart: {apart}", first.len());
        assert_eq!(demuxer.info().tracks.iter().map(|(id, _)| *id).collect::<Vec<_>>(), [0x101], "{what}");
        assert!(all(&mut *demuxer) == whole, "{what}");
        assert!(!demuxer.changed(), "{what}");
    }
}

/// Where a packet's payload starts.
fn payload(packet: &[u8]) -> usize {
    if packet[3] & 0x20 != 0 { 5 + usize::from(packet[4]) } else { 4 }
}

/// What a packet has before its payload may leave a few bytes of it for the header of what starts
/// there, which goes on in the next one then.
#[test]
fn headers_that_go_on_in_the_next_packet() {
    let data = read("ts-h264.ts");
    let whole = all(&mut *file(data.clone()));
    for held in [1, 8, 9, 13, 18] {
        let (mut counters, mut out) = ([0; 2], Vec::new());
        for packet in data.chunks(188) {
            let pid = usize::from(packet[1] & 0x1F) << 8 | usize::from(packet[2]);
            if !(0x100..0x102).contains(&pid) {
                out.extend_from_slice(packet);
                continue;
            }
            let body = &packet[payload(packet)..];
            let (first, rest) = body.split_at(if packet[1] & 0x40 != 0 { held } else { body.len() });
            for (start, part) in [(packet[1], first), (packet[1] & 0x1F, rest)] {
                if part.is_empty() {
                    continue;
                }
                let filler = 184 - part.len();
                out.extend([0x47, start, packet[2], if filler > 0 { 0x30 } else { 0x10 } | counters[pid - 0x100]]);
                out.extend((0..filler).map(|n| [filler as u8 - 1, 0].get(n).copied().unwrap_or(0xFF)));
                out.extend_from_slice(part);
                counters[pid - 0x100] = (counters[pid - 0x100] + 1) & 15;
            }
        }
        assert!(all(&mut *file(out)) == whole, "{held} bytes");
    }
}

/// A picture larger than its packet can say, from a writer that says the rest of the number.
#[test]
fn pictures_longer_than_their_length_says() {
    let filler = [&[0, 0, 1, 0x4C, 1][..], &[0xFF; 70_000]].concat();
    let mut units: Vec<Unit> = Vec::new();
    for sample in all(&mut *play("ts-hevc.ts")).into_iter().filter(|s| s.track == 0x100) {
        let time = |t: Ticks| 90_000 + t * 9 / 1000;
        let times = Some((time(sample.pts), time(sample.dts.unwrap_or(sample.pts))));
        units.push(Unit { pid: 0x100, times, data: [&sample.data[..], &filler].concat(), part: None });
    }
    let mut data = mux(&[(0x24, 0x100, &[])], &units);
    let mut lengths = units.iter().map(|unit| unit.data.len() as u16);
    for packet in data.chunks_mut(188).skip(2).filter(|packet| packet[1] & 0x40 != 0) {
        let from = payload(packet);
        packet[from + 4..from + 6].copy_from_slice(&(lengths.next().unwrap().wrapping_add(13)).to_be_bytes());
    }
    let samples = all(&mut *file(data));
    assert_eq!(samples.len(), units.len());
    for (n, (sample, unit)) in samples.iter().zip(&units).enumerate() {
        assert!(sample.data == unit.data, "picture {n}: {} bytes of {}", sample.data.len(), unit.data.len());
    }
}

/// Only a video's packets may leave out how long they are, but some writers leave it out of all.
#[test]
fn sound_in_packets_that_do_not_say_their_length() {
    let frames = frames(AudioCodec::Ac3);
    let time = |n: i64| 90_000 + n * 2880;
    let unit = |(n, data): (i64, &Vec<u8>)| Unit {
        pid: 0x101,
        times: Some((time(n), time(n))),
        data: data.clone(),
        part: None,
    };
    let units: Vec<Unit> = (0..4000).zip(frames.iter().cycle()).map(unit).collect();
    let mut demuxer = file(mux(&[(0x81, 0x101, &[])], &units));
    let samples = all(&mut *demuxer);
    assert_eq!(samples.len(), units.len());
    assert!(samples.iter().zip(&units).all(|(s, u)| s.data == u.data));
}

/// Dolby Vision that no older player shows is said to be private data, by Dolby's name.
#[test]
fn dolby_vision_by_its_name_alone() {
    let units: Vec<Unit> = all(&mut *play("ts-hevc.ts"))
        .into_iter()
        .filter(|sample| sample.track == 0x100)
        .map(|sample| {
            let time = |t: Ticks| 90_000 + t * 9 / 1000;
            let times = Some((time(sample.pts), time(sample.dts.unwrap_or(sample.pts))));
            Unit { pid: 0x100, times, data: sample.data, part: None }
        })
        .collect();
    let about = [&[5, 4][..], b"DOVI", &[0xB0, 5, 1, 0, 0x0A, 0x35, 0]].concat();
    let mut demuxer = file(mux(&[(0x06, 0x100, &about)], &units));
    let info = demuxer.info().clone();
    let (_, video) = videos(&info)[0];
    assert_eq!((video.codec, video.dovi.map(|d| (d.profile, d.level))), (VideoCodec::Hevc, Some((5, 6))));
    assert_eq!(all(&mut *demuxer).len(), units.len());
}

/// Films' TrueHD comes with an AC-3 for older receivers on the same PID.
#[test]
fn truehd_and_the_ac3_inside_it() {
    let (lossless, core) = (frames(AudioCodec::TrueHd), frames(AudioCodec::Ac3));
    let unit = |part: u8, every: i64| {
        move |(n, data): (i64, &Vec<u8>)| {
            let time = 90_000 + n * every;
            Unit { pid: 0x1100, times: Some((time, time)), data: data.clone(), part: Some(part) }
        }
    };
    let mut units: Vec<Unit> = (0..).zip(&lossless).map(unit(0x72, 75)).collect();
    units.extend((0..).zip(&core).map(unit(0x76, 2880)));
    units.sort_by_key(|unit| unit.times);
    let about = [&[0x05, 4][..], b"HDMV"].concat();
    let packets = mux(&[(0x83, 0x1100, &about)], &units);
    let disc: Vec<u8> = packets.chunks(188).flat_map(|packet| [&[0; 4], packet].concat()).collect();
    let demuxer = file(disc.clone());
    let tracks = audios(demuxer.info()).into_iter().map(|(id, a)| (id, a.codec, a.ordinal)).collect::<Vec<_>>();
    let [(first, AudioCodec::TrueHd, 0), (second, AudioCodec::Ac3, 1)] = tracks[..] else { panic!("{tracks:?}") };
    for (id, frames) in [(first, lossless), (second, core)] {
        let mut demuxer = file(disc.clone());
        demuxer.select(None, Some(id));
        assert!(all(&mut *demuxer).iter().map(|s| &s.data).eq(&frames), "{id}");
    }
}

#[test]
fn a_clock_that_wraps() {
    let data = read("ts-h264.ts");
    let whole = all(&mut *file(data.clone()));
    // Two seconds in.
    let wrapping = shifted(&data, (1 << 33) - 300_000);
    let server = Arc::new(Server::with("made", wrapping));
    let mut demuxer = open_with(&server, "made", Kind::File, Options::default()).unwrap();
    assert!((seconds(demuxer.info().duration.unwrap()) - 3.02).abs() < 0.01);
    assert!(all(&mut *demuxer) == whole);
    let landed = seconds(demuxer.seek(ticks(2.7)).unwrap());
    let key = keyframe_before(&from_zero("ts-h264.ts", 0), 2.7);
    assert!((landed - key).abs() < 0.001, "{landed}, not {key}");
}

#[test]
fn a_clock_that_jumps() {
    let data = read("ts-h264.ts");
    let whole = all(&mut *file(data.clone()));
    for by in [5_000_000, -100_000, 1 << 32] {
        let mut demuxer = file([data.clone(), shifted(&data, by)].concat());
        let (video, audio) = (videos(demuxer.info())[0].0, audios(demuxer.info())[0].0);
        let samples = all(&mut *demuxer);
        assert_eq!(samples.len(), 2 * whole.len());
        for track in [video, audio] {
            let samples = of(&samples, track);
            let half = samples.len() / 2;
            let gaps: Vec<usize> = (0..samples.len()).filter(|n| samples[*n].discontinuity).collect();
            assert_eq!(gaps, [half], "by {by}");
            let dts = |n: usize| seconds(samples[n].dts.unwrap_or(samples[n].pts));
            let step = dts(half) - dts(half - 1);
            assert!((-0.05..0.1).contains(&step), "by {by}: {step}");
            for n in 1..half {
                assert!((dts(half + n) - dts(half) - dts(n) + dts(0)).abs() < 1e-4);
            }
        }
    }
}

/// What a channel is joined at is its next keyframe, and the sound that goes with it.
#[test]
fn a_channel_starts_at_its_next_keyframe() {
    let data = read("ts-h264.ts");
    let server = Arc::new(Server::with("live", data[data.len() / 5 / 188 * 188 + 77..].to_vec()));
    let mut demuxer = live(&server);
    let (video, audio) = (videos(demuxer.info())[0].0, audios(demuxer.info())[0].0);
    assert_eq!((demuxer.info().duration, demuxer.window()), (None, None));
    let samples = all(&mut *demuxer);
    let pictures = of(&samples, video);
    assert_eq!((pictures[0].pts, pictures[0].keyframe), (0, true));
    let keys = from_zero("ts-h264.ts", 0).iter().filter(|p| p.keyframe).count();
    assert!(pictures.iter().filter(|p| p.keyframe).count() < keys);
    let first = seconds(of(&samples, audio)[0].pts);
    assert!((-0.022..0.03).contains(&first), "{first}");
    assert!(matches!(demuxer.seek(0), Err(Error::Unsupported(_))));
}

#[test]
fn a_channel_goes_on_after_its_connection_broke() {
    let data = read("ts-h264.ts");
    let server = Arc::new(Server::with("live", data.clone()));
    server.breaks.lock().unwrap().push_back(data.len() as u64 / 2 + 50);
    let mut demuxer = live(&server);
    let video = videos(demuxer.info())[0].0;
    let mut samples = Vec::new();
    // The sender is further on by then.
    server.put("live", shifted(&data, 123_456_789));
    server.refusals.lock().unwrap().insert("live".into(), [0].into());
    let mut errors = 0;
    loop {
        match demuxer.next() {
            Ok(Some(sample)) => samples.push(sample),
            Ok(None) => break,
            Err(Error::Network(_)) => errors += 1,
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(errors, 1);
    let pictures = of(&samples, video);
    let gaps: Vec<_> = pictures.iter().enumerate().filter(|(_, s)| s.discontinuity).collect();
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0].1.keyframe);
    assert!(pictures.windows(2).all(|w| (w[1].dts.unwrap() - w[0].dts.unwrap()) < SECOND / 5), "no hole");
}

#[test]
fn a_channel_that_changes_its_format() {
    let data = [read("ts-h264.ts"), shifted(&read("ts-mpeg2.ts"), 270_000)].concat();
    let server = Arc::new(Server::with("live", data));
    let mut demuxer = live(&server);
    let mut codecs = vec![videos(demuxer.info())[0].1.codec];
    let mut pictures = [0, 0];
    while let Some(sample) = demuxer.next().unwrap() {
        if demuxer.changed() {
            codecs.push(videos(demuxer.info())[0].1.codec);
            assert_eq!(audios(demuxer.info())[0].1.codec, AudioCodec::Mp2);
        }
        if sample.track == 0x100 {
            let mpeg2 = sample.data.starts_with(&[0, 0, 1]);
            assert_eq!(mpeg2, *codecs.last().unwrap() == VideoCodec::Mpeg2, "at {}", seconds(sample.pts));
            pictures[usize::from(mpeg2)] += 1;
        }
    }
    assert!(codecs.starts_with(&[VideoCodec::H264, VideoCodec::Mpeg2]), "{codecs:?}");
    assert_eq!(pictures, [72, 72]);
}

/// A radio whose program names a video that never comes, or comes after all.
#[test]
fn a_channel_without_the_video_it_names() {
    let mut demuxer = file(read("ts-sounds.ts"));
    demuxer.select(None, Some(0x101));
    let frames = all(&mut *demuxer);
    let mut units: Vec<Unit> = Vec::new();
    for n in 0..40 {
        for frame in &frames {
            let time = 200_000 + n * 37_440 + frame.pts * 9 / 1000;
            units.push(Unit { pid: 0x101, times: Some((time, time)), data: frame.data.clone(), part: None });
        }
    }
    let streams: [(u8, u16, &[u8]); 2] = [(0x1B, 0x100, &[]), (0x81, 0x101, &[])];
    let server = Arc::new(Server::with("live", mux(&streams, &units)));
    let mut demuxer = live(&server);
    assert_eq!((videos(demuxer.info()).len(), audios(demuxer.info()).len()), (0, 1));
    assert_eq!(all(&mut *demuxer).len(), units.len());

    // Ten seconds late.
    let whole = all(&mut *file(read("ts-h264.ts")));
    let pictures = of(&whole, 0x100).into_iter().map(|s| {
        let time = |t: Ticks| 1_100_000 + t * 9 / 1000;
        Unit { pid: 0x100, times: Some((time(s.pts), time(s.dts.unwrap()))), data: s.data.clone(), part: None }
    });
    units.extend(pictures);
    units.sort_by_key(|u| u.times.unwrap().1);
    let server = Arc::new(Server::with("live", mux(&streams, &units)));
    let mut demuxer = live(&server);
    let mut pictures = Vec::new();
    while let Some(sample) = demuxer.next().unwrap() {
        if sample.track == 0x100 {
            assert_eq!(videos(demuxer.info())[0].1.width, 128);
            pictures.push(sample);
        }
    }
    assert!(pictures[0].keyframe);
    assert_eq!(pictures.len(), 72);
}

/// What nobody here can read says so, and doesn't go on for ever.
#[test]
fn a_channel_of_nothing() {
    let mut data =
        mux(&[(0x1B, 0x100, &[])], &[Unit { pid: 0x100, times: Some((0, 0)), data: vec![1; 150_000], part: None }]);
    // Scrambled.
    for packet in data.as_chunks_mut::<188>().0.iter_mut().skip(2) {
        packet[3] |= 0x80;
    }
    let packets = data.repeat(400);
    let server = Arc::new(Server::with("live", packets));
    let opened = open_with(&server, "live", Kind::LiveTs, Options::default());
    assert!(matches!(opened, Err(Error::Unsupported(_))));
}

#[test]
fn what_is_damaged_is_passed_over() {
    let data = read("ts-h264.ts");
    let whole = all(&mut *file(data.clone()));
    let middle = data.len() / 2 / 188 * 188;
    let garbage: Vec<u8> = (0..5000u32).map(|n| ((n * n) >> 3) as u8 | 1).collect();
    let cases = [
        [&data[..middle], &garbage, &data[middle..]].concat(),
        [&data[..middle], &data[middle + 188 * 3..]].concat(),
        [&data[..middle + 50], &data[middle + 111..]].concat(),
    ];
    for (n, data) in cases.into_iter().enumerate() {
        let samples = all(&mut *file(data));
        let lost = whole.len() - samples.len();
        assert!(lost < 20, "case {n}: {lost} lost");
        assert!(samples.last().unwrap().pts == whole.last().unwrap().pts, "case {n}");
    }
}

/// Pictures that start anywhere in their packets, as old broadcasts have them.
#[test]
fn pictures_and_packets_that_start_apart() {
    let whole = all(&mut *file(read("ts-mpeg2.ts")));
    let pictures = of(&whole, 0x100);
    let (mut stream, mut starts) = (Vec::new(), Vec::new());
    for picture in &pictures {
        starts.push((stream.len(), picture.pts * 9 / 1000 + 9000, picture.dts.unwrap() * 9 / 1000 + 9000));
        stream.extend_from_slice(&picture.data);
    }
    // Of the many that start in one packet when they are long, only the first has a time.
    for size in [150, 1000] {
        let mut units = Vec::new();
        for (n, part) in stream.chunks(size).enumerate() {
            let first = starts.iter().find(|s| (n * size..n * size + part.len()).contains(&s.0));
            units.push(Unit { pid: 0x100, times: first.map(|s| (s.1, s.2)), data: part.to_vec(), part: None });
        }
        let samples = all(&mut *file(mux(&[(2, 0x100, &[])], &units)));
        assert_eq!(samples.len(), pictures.len());
        // A zero between two may belong to either.
        let bytes = |samples: &mut dyn Iterator<Item = &Sample>| samples.map(|s| s.data.len()).sum::<usize>();
        assert_eq!(bytes(&mut samples.iter()), stream.len());
        let shift = samples[0].dts.unwrap() - pictures[0].dts.unwrap();
        for (got, expected) in samples.iter().zip(&pictures) {
            assert!(got.data.len().abs_diff(expected.data.len()) < 2 && got.keyframe == expected.keyframe);
            let off = seconds(got.dts.unwrap() - expected.dts.unwrap() - shift);
            assert!(off.abs() < if size == 150 { 0.0001 } else { 0.1 }, "{size}: off by {off}");
        }
    }
}

/// Most pictures may come without a time: their own headers say in which order they are shown.
#[test]
fn pictures_that_do_not_say_their_times() {
    for name in ["ts-h264.ts", "ts-hevc.ts", "ts-mpeg2.ts"] {
        let whole = all(&mut *play(name));
        let video = videos(play(name).info())[0].0;
        let whole = of(&whole, video);
        // Each keyframe says its time, or the first one alone.
        for only_first in [false, true] {
            let (mut data, mut n) = (read(name), 0);
            for packet in data.as_chunks_mut::<188>().0 {
                let from = if packet[3] & 0x20 != 0 { 5 + usize::from(packet[4]) } else { 4 };
                if packet[1] & 0x40 == 0 || !packet[from..].starts_with(&[0, 0, 1, 0xE0]) {
                    continue;
                }
                if !whole[n].keyframe || only_first && n > 0 {
                    let more = usize::from(packet[from + 8]);
                    packet[from + 7] = 0;
                    packet[from + 9..from + 9 + more].fill(0xFF);
                }
                n += 1;
            }
            let samples = all(&mut *file(data));
            let got = of(&samples, video);
            assert_eq!((got.len(), n), (whole.len(), whole.len()), "{name}");
            for (n, (got, whole)) in got.iter().zip(&whole).enumerate() {
                let (at, wanted) = (seconds(got.pts), seconds(whole.pts));
                assert!((at - wanted).abs() < 0.002, "{name}, picture {n}: at {at}, not {wanted}");
            }
        }
    }
}

/// VC-1, for which there is no free encoder: headers as its standard writes them, and frames of
/// nothing in particular.
#[test]
fn vc1() {
    // Advanced profile, level 3, 1920 by 1080, progressive.
    let mut bits = String::from("1101101000000000");
    for (value, size) in [(959, 12), (539, 12), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (0, 1), (1, 1)]
    {
        bits += &format!("{value:0size$b}");
    }
    let bytes: Vec<u8> =
        bits.as_bytes().chunks(8).map(|b| b.iter().enumerate().fold(0, |n, (i, b)| n | (b & 1) << (7 - i))).collect();
    let sequence = [&[0, 0, 1, 0x0F][..], &bytes].concat();
    let entry = [0, 0, 1, 0x0E, 0x48, 0x10, 0x20];
    let units: Vec<Unit> = (0..30i64)
        .map(|n| {
            let frame = [&[0, 0, 1, 0x0D][..], &[n as u8 | 0x40; 300]].concat();
            let data = if n % 10 == 0 { [&sequence[..], &entry, &frame].concat() } else { frame };
            Unit { pid: 0x1011, times: Some((90_000 + n * 3750, 90_000 + n * 3750)), data, part: None }
        })
        .collect();
    let mut demuxer = file(mux(&[(0xEA, 0x1011, b"\x05\x04VC-1")], &units));
    let info = demuxer.info().clone();
    let v = videos(&info)[0].1;
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::Vc1, 1920, 1080, Some((24, 1))));
    assert!(v.header.starts_with(&sequence) && v.header.ends_with(&entry), "{:x?}", v.header);
    let samples = all(&mut *demuxer);
    assert!(samples.iter().zip(&units).all(|(s, u)| s.data == u.data));
    assert_eq!(samples.iter().filter(|s| s.keyframe).count(), 3);
}

#[test]
fn each_track_by_itself() {
    for name in ["ts-h264.ts", "ts-hevc.ts", "ts-mpeg2.ts", "ts-sounds.ts", "ts-latm.ts", "bluray.m2ts"] {
        alone(name);
    }
}

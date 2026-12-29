//! HLS: whole files against what ffprobe says of the same playlists, and channels that go on.

mod common;

use std::sync::Arc;
use std::time::Duration;

use common::*;
use pley_demux::*;

#[test]
fn segments_of_mpeg_ts() {
    let name = "hls-ts/index.m3u8";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    assert_eq!((info.container, demuxer.window()), ("hls", None));
    assert!((seconds(info.duration.unwrap()) - 3.003).abs() < 0.001);
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::H264, 128, 72, Some((24000, 1001))));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Aac, 48_000, 1));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &from_zero(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &from_zero(name, 1), 0, 7);
    assert!(samples.iter().all(|s| !s.discontinuity));
}

#[test]
fn segments_of_mp4() {
    let name = "hls-fmp4/index.m3u8";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    assert!((seconds(info.duration.unwrap()) - 3.003).abs() < 0.001);
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.bit_depth), (VideoCodec::Hevc, 128, 72, 10));
    assert_eq!((v.color.transfer, v.hdr10.unwrap().max_cll, v.fps), (16, 1000, Some((24000, 1001))));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Eac3, 48_000, 6));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets(name, 0), v.header.len(), 0);
    same("audio", &of(&samples, audio), &packets(name, 1), 0, 0);
    assert!(samples.iter().all(|s| !s.discontinuity));
}

#[test]
fn seeking() {
    for name in ["hls-ts/index.m3u8", "hls-fmp4/index.m3u8"] {
        seeks(name, &serving(name), 0.0011);
    }
}

#[test]
fn a_broken_network_is_read_past() {
    broken("hls-ts/index.m3u8");
    broken("hls-fmp4/index.m3u8");
}

const SEGMENT: f64 = 1.001;

/// A playlist of `numbers`, segments that take turns with the clip's three; `before` says what
/// comes before one.
fn playlist(numbers: std::ops::Range<u64>, before: &dyn Fn(u64) -> &'static str) -> Vec<u8> {
    let mut text = format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{}\n", numbers.start);
    for n in numbers {
        text += &format!("{}#EXTINF:{SEGMENT},\ns{n}.ts?job=7\n", before(n));
    }
    text.into_bytes()
}

/// A channel whose segments come one a second, `window` of them kept; as they are made `make`
/// gives them (none: nothing comes that second).
fn channel(window: u64, make: impl Fn(u64) -> Option<Vec<u8>> + Send + 'static) -> Arc<Server> {
    let server = Arc::new(Server::new());
    for n in 0..window {
        server.put(&format!("live/s{n}.ts"), make(n).unwrap());
    }
    server.put("live/index.m3u8", playlist(0..window, &|_| ""));
    let mut next = window;
    let mut time = Duration::ZERO;
    *server.on_wait.lock().unwrap() = Some(Box::new(move |server, waited| {
        time += waited;
        while time >= Duration::from_secs(1) {
            time -= Duration::from_secs(1);
            let Some(data) = make(next) else { continue };
            server.put(&format!("live/s{next}.ts"), data);
            next += 1;
            server.remove(&format!("live/s{}.ts", next - window - 1));
            server.put("live/index.m3u8", playlist(next - window..next, &|_| ""));
        }
        Ok(())
    }));
    server
}

/// The `n`th second of a channel by one clock: the clip over and over.
fn second(n: u64) -> Vec<u8> {
    let clip = read(&format!("hls-ts/{}.ts", n % 3));
    shifted(&clip, (n / 3) as i64 * (3.0 * SEGMENT * 90_000.0) as i64)
}

fn live(server: &Arc<Server>) -> Box<dyn Demuxer> {
    open_with(server, "live/index.m3u8", Kind::LiveHls, Options::default()).unwrap()
}

/// Reads until a time, and gives what was read.
fn until(demuxer: &mut dyn Demuxer, time: f64) -> Vec<Sample> {
    let mut samples = Vec::new();
    while samples.last().is_none_or(|s: &Sample| seconds(s.pts) < time) {
        samples.push(demuxer.next().unwrap().unwrap());
    }
    samples
}

/// Whether the pictures follow each other as they were made.
fn even(pictures: &[&Sample]) {
    let mut times: Vec<f64> = pictures.iter().map(|s| seconds(s.pts)).collect();
    times.sort_by(f64::total_cmp);
    // Of the last ones some that show earlier may still come.
    times.truncate(times.len() - 3);
    for pair in times.windows(2) {
        assert!((0.03..0.055).contains(&(pair[1] - pair[0])), "{pair:?}");
    }
}

#[test]
fn a_channel() {
    let server = channel(10, |n| Some(second(n)));
    let mut demuxer = live(&server);
    let info = demuxer.info().clone();
    let (video, audio) = (videos(&info)[0].0, audios(&info)[0].0);
    assert_eq!(info.duration, None);
    // Ten seconds are there, and it starts three of them before the end.
    let (from, to) = demuxer.window().unwrap();
    assert!(from == 0 && (seconds(to) - 10.01).abs() < 0.001);
    assert_eq!(server.requests.lock().unwrap()[1].0, "live/s7.ts?job=7");
    let samples = until(&mut *demuxer, 60.0);
    let pictures = of(&samples, video);
    assert!(pictures[0].keyframe && (seconds(pictures[0].pts) - 7.007).abs() < 0.09, "{:?}", pictures[0].pts);
    even(&pictures);
    assert!(samples.iter().all(|s| !s.discontinuity));
    let sounds = of(&samples, audio);
    // The clip's sound is a frame longer than its pictures.
    assert!(sounds.windows(2).all(|p| (-0.022..0.044).contains(&seconds(p[1].pts - p[0].pts))));
    let (from, to) = demuxer.window().unwrap();
    assert!((seconds(to - from) - 10.01).abs() < 0.001);
    assert!((60.0..64.0).contains(&seconds(to)), "{to}");
    // About as often as a segment comes.
    let asked = server.requests.lock().unwrap().iter().filter(|r| r.0.ends_with("m3u8")).count();
    assert!((50..70).contains(&asked), "{asked}");

    // Back a little, on to the end, and beyond what is kept.
    let landed = demuxer.seek(from + ticks(4.2)).unwrap();
    assert!((3.0..4.21).contains(&seconds(landed - from)), "{}", seconds(landed - from));
    let samples = until(&mut *demuxer, seconds(landed) + 3.0);
    let pictures = of(&samples, video);
    assert!(pictures[0].pts == landed && pictures[0].keyframe);
    even(&pictures);
    let landed = demuxer.seek(Ticks::MAX).unwrap();
    let edge = seconds(demuxer.window().unwrap().1 - landed);
    assert!((2.5..3.5).contains(&edge), "{edge}");
    let landed = demuxer.seek(0).unwrap();
    assert!((seconds(landed - demuxer.window().unwrap().0)).abs() < 0.1);
}

/// Another program, another clock, another format: a new one after `EXT-X-DISCONTINUITY`.
#[test]
fn a_channel_that_changes() {
    let server = Arc::new(Server::new());
    for n in 0..3 {
        server.put(&format!("live/s{n}.ts"), second(n));
    }
    server.put("live/s3.ts", read("ts-mpeg2.ts"));
    server.put("live/s4.ts", shifted(&second(0), 1 << 31));
    let before = |n| if n >= 3 { "#EXT-X-DISCONTINUITY\n" } else { "" };
    server.put("live/index.m3u8", [&playlist(0..5, &before)[..], b"#EXT-X-ENDLIST\n"].concat());
    let mut demuxer = open_with(&server, "live/index.m3u8", Kind::Hls, Options::default()).unwrap();
    let mut seen = Vec::new();
    let mut codec = videos(demuxer.info())[0].1.codec;
    let mut gaps = 0;
    while let Some(sample) = demuxer.next().unwrap() {
        let changed = demuxer.changed();
        let videos = videos(demuxer.info());
        if changed && videos[0].1.codec != codec {
            codec = videos[0].1.codec;
            seen.push((codec, seconds(sample.pts).round()));
            assert!(sample.discontinuity);
        }
        gaps += u32::from(sample.discontinuity && sample.track == videos[0].0);
        if sample.keyframe && sample.track == videos[0].0 {
            assert_eq!(sample.data.starts_with(&[0, 0, 1, 0xB3]), codec == VideoCodec::Mpeg2);
        }
    }
    assert_eq!(seen, [(VideoCodec::Mpeg2, 3.0), (VideoCodec::H264, 4.0)]);
    assert_eq!(gaps, 2);
}

/// What was played slowly, or not at all for a while, is gone when it is asked for.
#[test]
fn falling_behind() {
    let server = channel(8, |n| Some(second(n)));
    let mut demuxer = live(&server);
    let video = videos(demuxer.info())[0].0;
    until(&mut *demuxer, 6.0);
    server.wait(Duration::from_secs(60)).unwrap();
    let samples = until(&mut *demuxer, 16.0);
    let pictures = of(&samples, video);
    let gaps: Vec<_> = pictures.iter().filter(|s| s.discontinuity).collect();
    assert_eq!(gaps.len(), 1);
    assert!(gaps[0].keyframe);
    even(&pictures);
    let (from, to) = demuxer.window().unwrap();
    let last = samples.last().unwrap().pts;
    assert!(from < last && last < to, "{from} {last} {to}");
}

/// The channel was started anew: its segments count from 0 again.
#[test]
fn numbers_that_start_over() {
    let server = channel(8, |n| Some(second(n)));
    let mut demuxer = live(&server);
    until(&mut *demuxer, 20.0);
    let anew = channel(6, |n| Some(shifted(&second(n), 777_777)));
    for n in 0..6 {
        server.put(&format!("live/s{n}.ts"), shifted(&second(n), 777_777));
    }
    server.put("live/index.m3u8", playlist(0..6, &|_| ""));
    *server.on_wait.lock().unwrap() = anew.on_wait.lock().unwrap().take();
    let samples = until(&mut *demuxer, 40.0);
    let video = videos(demuxer.info())[0].0;
    let pictures = of(&samples, video);
    assert_eq!(pictures.iter().filter(|s| s.discontinuity).count(), 1);
    even(&pictures);
}

#[test]
fn a_channel_that_stops() {
    let server = channel(8, |n| (n < 12).then(|| second(n)));
    let mut demuxer = live(&server);
    let mut read = 0;
    let error = loop {
        match demuxer.next() {
            Ok(sample) => read += usize::from(sample.is_some()),
            Err(error) => break error,
        }
    };
    assert!(matches!(error, Error::Network(_)) && read > 300, "{error} {read}");
    assert!((20..40).contains(&server.waited.lock().unwrap().as_secs()));
    // Ended for good: said by the server.
    server.refusals.lock().unwrap().insert("live/index.m3u8".into(), [410].into());
    assert_eq!(demuxer.next(), Err(Error::Status(410)));
    // It was only the network.
    server.refusals.lock().unwrap().insert("live/index.m3u8".into(), [0].into());
    assert!(matches!(demuxer.next(), Err(Error::Network(_))));
    server.put("live/s12.ts", second(12));
    server.put("live/index.m3u8", playlist(5..13, &|_| ""));
    assert!(!demuxer.next().unwrap().unwrap().discontinuity);
}

/// A segment the server makes when it is asked for takes its time; one it hasn't any more, or
/// can't make, is said to be missing.
#[test]
fn what_the_server_says_of_segments() {
    let name = "hls-ts/index.m3u8";
    let whole = all(&mut *play(name));
    let server = serving(name);
    server.refusals.lock().unwrap().insert("hls-ts/1.ts".into(), [503, 504, 503].into());
    let mut demuxer = open_with(&server, name, Kind::Hls, Options::default()).unwrap();
    assert!(all(&mut *demuxer) == whole);
    assert!(server.waited.lock().unwrap().as_millis() > 1000);
    // Only what is played was asked for, once.
    assert_eq!(server.request_count(), 4 + 3);

    server.refusals.lock().unwrap().insert("hls-ts/1.ts".into(), [404].into());
    let mut demuxer = open_with(&server, name, Kind::Hls, Options::default()).unwrap();
    let error = loop {
        if let Err(error) = demuxer.next() {
            break error;
        }
    };
    assert_eq!(error, Error::Status(404));

    // Starting late asks for nothing before.
    let server = serving(name);
    let options = Options { start: ticks(2.7), ..Options::default() };
    let mut demuxer = open_with(&server, name, Kind::Hls, options).unwrap();
    let first = demuxer.next().unwrap().unwrap();
    assert!((2.5..2.7).contains(&seconds(first.pts)) && !first.discontinuity);
    let asked: Vec<String> = server.requests.lock().unwrap().iter().map(|r| r.0.clone()).collect();
    assert_eq!(asked, [name, "hls-ts/2.ts"]);
}

/// Waiting ends when reading is given up.
#[test]
fn giving_up() {
    let server = channel(8, |_| Some(second(0)));
    *server.on_wait.lock().unwrap() = Some(Box::new(|_, _| Err(Error::Canceled)));
    let mut demuxer = live(&server);
    let error = loop {
        if let Err(error) = demuxer.next() {
            break error;
        }
    };
    assert_eq!(error, Error::Canceled);
}

/// One file cut into segments by its bytes, and a damaged one among them.
#[test]
fn parts_of_a_file_and_damage() {
    let name = "hls-fmp4/index.m3u8";
    let whole = all(&mut *play(name));
    let parts = ["init.mp4", "0.m4s", "1.m4s", "2.m4s"].map(|part| read(&format!("hls-fmp4/{part}")));
    let len = |n: usize| parts[n].len();
    let text = format!(
        "#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MAP:URI=\"all.mp4\",BYTERANGE=\"{}@0\"\n\
         #EXTINF:1.001,\n#EXT-X-BYTERANGE:{}@{}\nall.mp4\n#EXTINF:1.001,\n#EXT-X-BYTERANGE:{}\nall.mp4\n\
         #EXTINF:1.001,\n#EXT-X-BYTERANGE:{}\nall.mp4\n#EXT-X-ENDLIST\n",
        len(0),
        len(1),
        len(0),
        len(2),
        len(3)
    );
    let server = Arc::new(Server::with("a/index.m3u8", text.into_bytes()));
    server.put("a/all.mp4", parts.concat());
    let mut demuxer = open_with(&server, "a/index.m3u8", Kind::Hls, Options::default()).unwrap();
    assert!(all(&mut *demuxer) == whole);

    let server = serving(name);
    server.put("hls-fmp4/1.m4s", parts[2][..len(2) / 2].to_vec());
    let samples = all(&mut *open_with(&server, name, Kind::Hls, Options::default()).unwrap());
    let gaps: Vec<_> = samples.iter().filter(|s| s.discontinuity && s.keyframe).collect();
    assert!((seconds(gaps[0].pts) - 2.0).abs() < 0.1, "{}", seconds(gaps[0].pts));
    assert!(samples.last() == whole.last());
}

/// What only the master playlist says: Dolby Vision in a remux to MPEG-TS, and the range.
#[test]
fn what_a_master_adds() {
    let server = serving("hls-ts/index.m3u8");
    let master = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=300,CODECS=\"avc1.64000a\"\nv1.m3u8\n\
                  #EXT-X-STREAM-INF:BANDWIDTH=9000,CODECS=\"hvc1.2.4.L153.B0,mp4a.40.2\",\
                  SUPPLEMENTAL-CODECS=\"dvh1.08.06/db1p\",VIDEO-RANGE=PQ,FRAME-RATE=23.976\nindex.m3u8\n";
    server.put("hls-ts/master.m3u8", master.into());
    let demuxer = open_with(&server, "hls-ts/master.m3u8", Kind::Hls, Options::default()).unwrap();
    let video = videos(demuxer.info())[0].1.clone();
    assert_eq!(video.dovi, Some(Dovi { profile: 8, level: 6, compatibility: 1, source_profile: 8 }));
    assert_eq!((video.color.primaries, video.color.transfer, video.fps), (9, 16, Some((24000, 1001))));
}

#[test]
fn each_track_by_itself() {
    for name in ["hls-ts/index.m3u8", "hls-fmp4/index.m3u8"] {
        alone(name);
    }
}

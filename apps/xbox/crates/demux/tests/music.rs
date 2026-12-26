//! Songs in files of their own, against what ffprobe says of them.

mod common;

use std::sync::Arc;

use common::*;
use pley_demux::*;

const SONGS: [&str; 9] = [
    "song.flac",
    "song.mp3",
    "song-uneven.mp3",
    "song-bare.mp3",
    "song.aac",
    "song.opus",
    "song.ogg",
    "song.oga",
    "song.wav",
];

fn file(data: Vec<u8>) -> Box<dyn Demuxer> {
    open_with(&Arc::new(Server::with("made", data)), "made", Kind::File, Options::default()).unwrap()
}

fn track(demuxer: &dyn Demuxer) -> AudioTrack {
    assert_eq!(demuxer.info().tracks.len(), 1);
    audios(demuxer.info())[0].1.clone()
}

#[test]
fn every_kind() {
    use AudioCodec::*;
    // What an MP3 starts late by: LAME's delay and the decoder's.
    let late = 1105.0 / 44_100.0;
    for (name, container, codec, rate, late, less) in [
        ("song.flac", "flac", Flac, 16_000, 0.0, 0),
        ("song.mp3", "mp3", Mp3, 44_100, late, 0),
        ("song-uneven.mp3", "mp3", Mp3, 44_100, late, 0),
        ("song-bare.mp3", "mp3", Mp3, 44_100, 0.0, 0),
        ("song.aac", "aac", Aac, 44_100, 0.0, 7),
        ("song.opus", "ogg", Opus, 48_000, 0.0, 0),
        ("song.ogg", "ogg", Vorbis, 44_100, 0.0, 0),
        ("song.oga", "ogg", Flac, 8_000, 0.0, 0),
    ] {
        let mut demuxer = play(name);
        let info = demuxer.info().clone();
        let a = track(&*demuxer);
        assert_eq!((info.container, a.codec, a.sample_rate, a.channels), (container, codec, rate, 1), "{name}");
        let length = seconds(info.duration.unwrap());
        let guessed = name == "song-bare.mp3" || name == "song.aac";
        assert!((length - 3.1).abs() < if guessed { 0.3 } else { 1e-6 }, "{name}: {length}");
        let mut packets = packets(name, 0);
        packets.iter_mut().for_each(|p| p.time -= late);
        let samples = all(&mut *demuxer);
        let mut samples: Vec<&Sample> = samples.iter().collect();
        if codec == Vorbis {
            // The first one only prepares the next.
            assert_eq!(
                (samples[0].duration, samples[0].trim, samples[0].data.len()),
                (Some(0), (0, 0), packets[0].size)
            );
            samples.remove(0);
            packets.remove(0);
        }
        same(name, &samples, &packets, 0, less);
        assert!(samples.iter().all(|s| !s.discontinuity && s.track == 1), "{name}");
    }
    assert!(track(&*play("song.opus")).header.starts_with(b"OpusHead"));
    assert_eq!(track(&*play("song.ogg")).header[0], 2, "three headers");
    assert_eq!(track(&*play("song.aac")).header, [0x12, 0x08]);
    for name in ["song.flac", "song.oga"] {
        let header = track(&*play(name)).header;
        assert_eq!((&header[..5], header.len()), (&b"fLaC\x80"[..], 42));
    }
}

/// Without what an encoder added, every song is exactly as long as what it was made of.
#[test]
fn songs_are_as_long_as_they_were() {
    for name in SONGS {
        match name {
            "song-bare.mp3" | "song.aac" => {}
            "song.wav" => exact(name, 0.5),
            _ => exact(name, 3.1),
        }
    }
}

#[test]
fn numbers_in_a_wav() {
    let data = read("song.wav");
    let mut demuxer = play("song.wav");
    let a = track(&*demuxer);
    assert_eq!((a.codec, a.bits, a.sample_rate, a.bitrate), (AudioCodec::Pcm, 16, 8_000, Some(128_000)));
    let samples = all(&mut *demuxer);
    let whole: Vec<u8> = samples.iter().flat_map(|s| s.data.clone()).collect();
    assert_eq!(whole, data[78..]);
    // Written as it came, with no length; and with one past what there is, or of 64 bits.
    let at = data.windows(4).position(|w| w == b"data").unwrap();
    for size in [0, u32::MAX, 9_999_999] {
        let mut data = data.clone();
        data[at + 4..at + 8].copy_from_slice(&size.to_le_bytes());
        assert_eq!(all(&mut *file(data)), samples);
    }
    let mut long = b"RF64\xFF\xFF\xFF\xFFWAVEds64\x1C\0\0\0".to_vec();
    long.extend(0u64.to_le_bytes());
    long.extend(4_000u64.to_le_bytes());
    long.extend([0; 12]);
    long.extend_from_slice(&data[12..at]);
    long.extend(b"data\xFF\xFF\xFF\xFF");
    long.extend_from_slice(&data[at + 8..]);
    let half = all(&mut *file(long));
    assert_eq!(half.iter().map(|s| s.data.len()).sum::<usize>(), 4_000);
}

/// Surround on a CD, or recorded from a cable, calls itself numbers: played as such it is noise.
#[test]
fn surround_that_calls_itself_numbers() {
    // Numbers of 16 bits in stereo.
    let wav = |sound: &[u8]| {
        let mut data = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x02\0".to_vec();
        data.extend([&44_100u32.to_le_bytes()[..], &176_400u32.to_le_bytes(), b"\x04\0\x10\0data"].concat());
        data.extend((sound.len() as u32).to_le_bytes());
        [&data[..], sound].concat()
    };
    let open = |sound: &[u8]| {
        let server = Arc::new(Server::with("made", wav(sound)));
        open_with(&server, "made", Kind::File, Options::default()).map(|demuxer| demuxer.info().container)
    };
    let quiet = [0; 1000];
    for (start, frame) in [
        ([0xFE, 0x7F, 0x01, 0x80], 2_048),
        ([0x7F, 0xFE, 0x80, 0x01], 2_048),
        ([0xFF, 0x1F, 0x00, 0xE8], 4_096),
        ([0x1F, 0xFF, 0xE8, 0x00], 4_096),
        ([0x72, 0xF8, 0x1F, 0x4E], 6_144),
    ] {
        let mut one = start.to_vec();
        one.resize(frame, 0x55);
        let surround = [&quiet[..], &one.repeat(20)].concat();
        assert!(matches!(open(&surround), Err(Error::Unsupported(_))), "{start:02X?}");
        // Numbers may look like the start of a frame by chance.
        let chance = [&quiet[..], &one, &quiet[..996], &one, &[0x11; 90_000]].concat();
        assert_eq!(open(&chance), Ok("wav"), "{start:02X?}");
    }
}

#[test]
fn seeking() {
    for name in SONGS {
        let whole = all(&mut *play(name));
        let mut demuxer = play(name);
        // Of a bitrate that varies hundredths of the song, or an average, say only about where.
        let uneven = matches!(name, "song-uneven.mp3" | "song.aac");
        let (exact, off) = if uneven { (false, 0.3) } else { (true, 0.0) };
        for to in [2.0, 0.0, 0.31, 1.234, 3.05, 0.02, 2.9, 1.0] {
            let to = if name == "song.wav" { to / 7.0 } else { to };
            let landed = seconds(demuxer.seek(ticks(to)).unwrap());
            assert!(landed <= to + 1e-6 && landed > to - 0.25 - off, "{name}, to {to}: {landed}");
            let samples = all(&mut *demuxer);
            assert!(samples[0].discontinuity && samples[1..].iter().all(|s| !s.discontinuity), "{name}, to {to}");
            assert!((seconds(samples[0].pts) - landed).abs() < 1e-6);
            if name == "song.wav" {
                let bytes = |samples: &[Sample]| samples.iter().flat_map(|s| s.data.clone()).collect::<Vec<u8>>();
                assert!(bytes(&whole).ends_with(&bytes(&samples)));
                continue;
            }
            // From there on it is as it was.
            let rest = &whole[whole.len() - samples.len()..];
            for (n, (got, expected)) in samples.iter().zip(rest).enumerate() {
                assert!(got.data == expected.data, "{name}, to {to}: sample {n}");
                let apart = seconds(got.pts - expected.pts).abs();
                assert!(apart < if exact { 1e-6 } else { off }, "{name}, to {to}: sample {n} is {apart} off");
                // Vorbis' first one prepares the next.
                assert!(!exact || n == 0 || got.trim == expected.trim, "{name}, to {to}: sample {n}");
            }
        }
        // Past the end there is nothing.
        demuxer.seek(ticks(60.0)).unwrap();
        assert_eq!(demuxer.next(), Ok(None), "{name}");
    }
}

#[test]
fn a_broken_network_is_read_past() {
    broken("song.flac");
    // Longer than what is read at once.
    for name in ["song-bare.mp3", "song.aac"] {
        broken_among(name, &|| Arc::new(Server::with(name, read(name).repeat(8))));
    }
    let ogg = long_ogg(400);
    broken_among("ogg", &|| Arc::new(Server::with("ogg", ogg.clone())));
}

/// A page of Ogg, with its number, its flags and the number of its last sample; `whole` when its last
/// packet ends there.
fn ogg_page(n: u32, flags: u8, last: i64, packets: &[Vec<u8>], whole: bool) -> Vec<u8> {
    let mut sizes: Vec<u8> = Vec::new();
    for packet in packets {
        sizes.extend(std::iter::repeat_n(255, packet.len() / 255));
        sizes.push((packet.len() % 255) as u8);
    }
    if !whole {
        sizes.pop();
    }
    let numbers = [&last.to_le_bytes()[..], &7u32.to_le_bytes(), &n.to_le_bytes(), &[0; 4]].concat();
    [&b"OggS\0"[..], &[flags], &numbers, &[sizes.len() as u8], &sizes, &packets.concat()].concat()
}

const OPUS_HEAD: &[u8] = b"OpusHead\x01\x02\x38\x01\x80\xBB\0\0\0\0\0";

/// An Opus of `count` pages of a second, each with a packet that goes on on the next page.
fn long_ogg(count: u32) -> Vec<u8> {
    let mut data = ogg_page(0, 2, 0, &[OPUS_HEAD.to_vec()], true);
    data.extend(ogg_page(1, 0, 0, &[b"OpusTags\0\0\0\0\0\0\0\0".to_vec()], true));
    // 20 ms each; the last one on a page but the last goes on.
    let packet = |n: u32, size: usize| [&[0xFC][..], &n.to_be_bytes(), &vec![0x4F; size - 5]].concat();
    for n in 0..count {
        let end = n + 1 == count;
        let mut packets: Vec<Vec<u8>> = (0..50).map(|i| packet(n * 50 + i, 100 + i as usize)).collect();
        if !end {
            packets[49] = packet(n * 50 + 49, 510);
        }
        if n > 0 {
            packets.insert(0, vec![0x4F; 90]);
        }
        let ended = i64::from(n) * 48_000 + if end { 47_500 } else { 47_040 };
        data.extend(ogg_page(n + 2, u8::from(n > 0) | if end { 4 } else { 0 }, ended, &packets, end));
    }
    data
}

#[test]
fn finding_a_place_in_a_long_ogg() {
    let server = Arc::new(Server::with("a", long_ogg(400)));
    let mut demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
    let late = 312.0 / 48_000.0;
    assert!((seconds(demuxer.info().duration.unwrap()) - (399.0 + 47_500.0 / 48_000.0 - late)).abs() < 1e-6);
    let number = |s: &Sample| u32::from_be_bytes([s.data[1], s.data[2], s.data[3], s.data[4]]);
    for to in [200.0, 0.0, 399.5, 17.0] {
        let requests = server.request_count();
        let landed = seconds(demuxer.seek(ticks(to)).unwrap());
        // With what the decoder needs before.
        assert!(landed <= to && landed > to - 0.12, "to {to}: {landed}");
        assert!(server.request_count() - requests < 16);
        let samples: Vec<Sample> = (0..20).filter_map(|_| demuxer.next().unwrap()).collect();
        for sample in &samples {
            assert!((seconds(sample.pts) - f64::from(number(sample)) * 0.02 + late).abs() < 1e-6, "to {to}");
        }
        assert!(samples.windows(2).all(|pair| number(&pair[1]) == number(&pair[0]) + 1), "to {to}");
    }
    let samples = all(&mut *open_with(&server, "a", Kind::File, Options::default()).unwrap());
    assert_eq!(samples.len(), 20_000);
    assert!(samples.iter().enumerate().all(|(n, s)| number(s) == n as u32 && !s.discontinuity));
    assert_eq!((samples[49].data.len(), samples[0].trim.0, samples[19_999].trim.1), (600, 312, 500));
}

/// Where the pages of an Ogg start.
fn pages(data: &[u8]) -> Vec<usize> {
    data.windows(5).enumerate().filter(|(_, w)| *w == b"OggS\0").map(|(at, _)| at).collect()
}

/// The same Ogg as the stream numbered `serial`.
fn as_stream(mut data: Vec<u8>, serial: u32) -> Vec<u8> {
    for at in pages(&data) {
        data[at + 14..at + 18].copy_from_slice(&serial.to_le_bytes());
    }
    data
}

/// Songs joined to one file, or a radio's as they came, are streams one behind the other, each of
/// which counts from 0.
#[test]
fn an_ogg_of_streams_behind_one_another() {
    let ogg = |name: &str| if name == "made" { long_ogg(30) } else { read(name) };
    for name in ["made", "song.opus", "song.ogg", "song.oga"] {
        // With a number for each, as it should be, and with one for all.
        for serials in [[7, 8, 9], [7, 7, 7]] {
            let joined = serials.map(|serial| as_stream(ogg(name), serial)).concat();
            let alone = all(&mut *file(ogg(name)));
            let length = seconds(file(ogg(name)).info().duration.unwrap());
            let mut demuxer = file(joined.clone());
            let whole = all(&mut *demuxer);
            assert_eq!(whole.len(), 3 * alone.len(), "{name}");
            assert_eq!(demuxer.info().duration, None, "{name}: it isn't known how long all are");
            assert!(!demuxer.changed(), "{name}: they are alike");
            for (n, (got, expected)) in whole.iter().zip(alone.iter().cycle()).enumerate() {
                let begins = length * (n / alone.len()) as f64;
                assert!((seconds(got.pts) - begins - seconds(expected.pts)).abs() < 1e-6, "{name}: sample {n}");
                assert_eq!((got.trim, got.duration), (expected.trim, expected.duration), "{name}: sample {n}");
                assert_eq!(got.discontinuity, n > 0 && n % alone.len() == 0, "{name}: sample {n}");
                assert!(got.data == expected.data, "{name}: sample {n}");
            }
            for to in [2.5, 0.5, 1.2, 2.9, 0.0].map(|songs| songs * length) {
                let jump = |demuxer: &mut dyn Demuxer| {
                    let landed = seconds(demuxer.seek(ticks(to)).unwrap());
                    assert!(landed <= to && landed > to - 0.5, "{name}, to {to}: {landed}");
                    let rest = all(demuxer);
                    let expected = whole[whole.len() - rest.len()..].iter();
                    assert!(
                        rest.iter().map(|s| (s.pts, &s.data)).eq(expected.map(|s| (s.pts, &s.data))),
                        "{name}, to {to}"
                    );
                };
                jump(&mut *demuxer);
                // Where the streams behind the first aren't known yet.
                if serials[1] != 7 {
                    jump(&mut *file(joined.clone()));
                }
            }
        }
    }
    let joined = [long_ogg(20), as_stream(long_ogg(20), 8)].concat();
    broken_among("ogg", &|| Arc::new(Server::with("ogg", joined.clone())));
    // The first one may have no sound at all.
    let (one, other) = (long_ogg(1), as_stream(long_ogg(20), 8));
    assert!(all(&mut *file([&one[..pages(&one)[2]], &other].concat())) == all(&mut *file(long_ogg(20))));
    // The last one says nothing of how long the others are.
    assert_eq!(all(&mut *file([long_ogg(30), long_ogg(3)].concat())).len(), 33 * 50);
}

#[test]
fn an_ogg_that_goes_on_as_something_else() {
    // Where what the encoder put in front of the sound starts, and how many channels there are.
    let (before, channels) = (28 + 10, 28 + 9);
    let mut other = as_stream(long_ogg(3), 8);
    other[before] = 0x40;
    let mut demuxer = file([long_ogg(3), other].concat());
    let (mut count, mut changed) = (0, Vec::new());
    while let Some(sample) = demuxer.next().unwrap() {
        if demuxer.changed() {
            changed.push((count, track(&*demuxer).header[10], sample.trim.0));
        }
        count += 1;
    }
    assert_eq!((count, changed), (300, vec![(150, 0x40, 0x140)]));
    // What can't be played on as it was isn't read either.
    let mut mono = as_stream(long_ogg(400), 8);
    mono[channels] = 1;
    let mut speech = as_stream(long_ogg(400), 8);
    speech[28..36].copy_from_slice(b"Speex   ");
    for other in [mono, speech] {
        let server = Arc::new(Server::with("a", [long_ogg(3), other].concat()));
        let mut demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
        let samples = all(&mut *demuxer);
        assert_eq!((samples.len(), samples[149].trim.1), (150, 500));
        assert_eq!(demuxer.next(), Ok(None));
        let sent = *server.sent.lock().unwrap();
        assert!(sent < 1 << 20, "{sent} bytes");
        // Nor is it gone through for a jump.
        assert!(seconds(demuxer.seek(ticks(1.0)).unwrap()) > 0.8);
        assert!(*server.sent.lock().unwrap() - sent < 1 << 20);
    }
}

/// Pages with numbers no recording comes to, among others and by themselves.
#[test]
fn an_ogg_with_numbers_out_of_bounds() {
    let plain = long_ogg(8);
    let pages = pages(&plain);
    let ends = [i64::MAX, 1 << 62, 0, 47_040];
    // Each of the first pages with sound, one in the middle, and the last.
    for (first, second, middle, last) in ends.iter().flat_map(|a| ends.map(|b| (*a, b, b, *a))) {
        let mut data = plain.clone();
        for (page, number) in [(2, first), (3, second), (6, middle), (9, last)] {
            data[pages[page] + 6..pages[page] + 14].copy_from_slice(&number.to_le_bytes());
        }
        let mut demuxer = open_with(&Arc::new(Server::with("a", data)), "a", Kind::File, Options::default()).unwrap();
        for to in [None, Some(0), Some(ticks(4.0)), Some(1 << 53), Some(i64::MAX)] {
            if let Some(to) = to {
                demuxer.seek(to).unwrap();
            }
            while let Some(sample) = demuxer.next().unwrap() {
                assert!(sample.pts.abs() <= 1 << 53, "{first} {second} {middle} {last}: {}", sample.pts);
            }
        }
    }
}

/// Tags with a picture in them, longer than a page: the sound starts where they end.
#[test]
fn an_ogg_with_long_tags() {
    let plain = long_ogg(3);
    let head = ogg_page(0, 2, 0, &[OPUS_HEAD.to_vec()], true);
    let first = 1 + plain[1..].windows(4).position(|w| w == b"OggS").unwrap();
    let sound = first + 1 + plain[first + 1..].windows(4).position(|w| w == b"OggS").unwrap();
    let tags = [b"OpusTags".to_vec(), vec![0; 502]].concat();
    let tagged = [
        &head[..],
        &ogg_page(1, 0, -1, &[tags], false),
        &ogg_page(2, 1, -1, &[vec![0; 510]], false),
        &ogg_page(3, 1, 0, &[vec![0; 90]], true),
        &plain[sound..],
    ];
    let read = |data: Vec<u8>| {
        let mut demuxer = open_with(&Arc::new(Server::with("a", data)), "a", Kind::File, Options::default()).unwrap();
        (demuxer.info().clone(), all(&mut *demuxer))
    };
    assert!(read(tagged.concat()) == read(plain));
}

/// A FLAC of frames of nothing in particular, `count` of 4096 samples at 44.1 kHz.
fn long_flac(count: u64, places: bool) -> Vec<u8> {
    let crc = |data: &[u8]| {
        data.iter()
            .fold(0u8, |crc, byte| (0..8).fold(crc ^ byte, |crc, _| crc << 1 ^ if crc & 0x80 != 0 { 7 } else { 0 }))
    };
    let (mut frames, mut seekpoints) = (Vec::new(), Vec::new());
    let mut noise = 1u32;
    for n in 0..count {
        if n % 100 == 0 {
            seekpoints.extend((n * 4096).to_be_bytes());
            seekpoints.extend((frames.len() as u64).to_be_bytes());
            seekpoints.extend(4096u16.to_be_bytes());
        }
        let mut frame = vec![0xFF, 0xF8, 0xC9, 0x18];
        match n {
            0..0x80 => frame.push(n as u8),
            0x80..0x800 => frame.extend([0xC0 | (n >> 6) as u8, 0x80 | n as u8 & 63]),
            _ => frame.extend([0xE0 | (n >> 12) as u8, 0x80 | (n >> 6) as u8 & 63, 0x80 | n as u8 & 63]),
        }
        frame.push(crc(&frame));
        let size = 6_000 + n % 77 * 100;
        frame.extend((0..size).map(|_| {
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (noise >> 24) as u8
        }));
        frames.extend(frame);
    }
    let mut data = b"fLaC\0\0\0\x22\x10\0\x10\0\0\0\0\0\0\0".to_vec();
    data.extend((44_100u64 << 44 | 1 << 41 | 15 << 36 | (count * 4096)).to_be_bytes());
    data.extend([0; 16]);
    if places {
        data.push(3);
        data.extend(&(seekpoints.len() as u32).to_be_bytes()[1..]);
        data.extend(seekpoints);
    }
    // A picture.
    data.extend([0x86, 0x01, 0x86, 0xA0]);
    data.extend(std::iter::repeat_n(0xFF, 100_000));
    data.extend(frames);
    data
}

#[test]
fn finding_a_place_in_a_long_flac() {
    for places in [true, false] {
        let data = long_flac(3000, places);
        let size = data.len() as u64;
        let server = Arc::new(Server::with("a", data));
        let mut demuxer = open_with(&server, "a", Kind::File, Options::default()).unwrap();
        assert!((seconds(demuxer.info().duration.unwrap()) - 278.639).abs() < 0.001);
        let frame = 4096.0 / 44_100.0;
        for to in [200.0, 3.0, 278.6, 100.0, 0.0] {
            let (requests, sent) = (server.request_count(), *server.sent.lock().unwrap());
            let landed = seconds(demuxer.seek(ticks(to)).unwrap());
            assert!((landed - (to / frame + 1e-6).floor() * frame).abs() < 1e-5, "to {to}: {landed}");
            let requests = server.request_count() - requests;
            assert!(requests < if places { 7 } else { 16 }, "{requests} requests");
            let sent = *server.sent.lock().unwrap() - sent;
            assert!(sent < 5 << 20, "{sent} of {size} bytes");
            let samples: Vec<Sample> = (0..5).filter_map(|_| demuxer.next().unwrap()).collect();
            for (n, sample) in samples.iter().enumerate() {
                assert!((seconds(sample.pts) - landed - n as f64 * frame).abs() < 1e-5);
                assert!((6_000..14_000).contains(&sample.data.len()));
            }
        }
    }
    // All of it, one after another.
    let samples = all(&mut *file(long_flac(3000, false)));
    assert_eq!(samples.len(), 3000);
    assert!(samples.iter().enumerate().all(|(n, s)| s.data.len() as u64 - n as u64 % 77 * 100 < 6_009));
    // Its places aren't needed: room for more than anyone has, all of it empty, is passed over.
    let plain = long_flac(100, false);
    let table = [&[3, 0x20, 0, 0][..], &vec![0xFF; 0x20_0000]].concat();
    assert!(all(&mut *file([&plain[..42], &table, &plain[42..]].concat())) == samples[..100]);
}

fn tag(version: u8, frames: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let seven = |n: usize| [(n >> 21 & 127) as u8, (n >> 14 & 127) as u8, (n >> 7 & 127) as u8, (n & 127) as u8];
    let mut body = Vec::new();
    for (name, data) in frames {
        body.extend_from_slice(name.as_bytes());
        match version {
            2 => body.extend(&(data.len() as u32).to_be_bytes()[1..]),
            3 => body.extend([&(data.len() as u32).to_be_bytes()[..], &[0, 0]].concat()),
            _ => body.extend([&seven(data.len())[..], &[0, 0]].concat()),
        }
        body.extend_from_slice(data);
    }
    body.extend([0; 50]);
    [&b"ID3"[..], &[version, 0, 0], &seven(body.len()), &body].concat()
}

/// An MP3 at 44.1 kHz of frames of these bitrates, in kbit/s, behind the notes LAME leaves: where
/// each hundredth of the song is, and that its last `padding` samples are none of it.
fn made_mp3(kbps: &[u32], padding: u32) -> Vec<u8> {
    const KBPS: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    let (mut frames, mut starts, mut left) = (Vec::new(), Vec::new(), 0);
    for (n, kbps) in (0u32..).zip(kbps) {
        starts.push(417 + frames.len());
        let index = KBPS.iter().position(|of| of == kbps).unwrap() as u8;
        // What frames can't hold of their share, a later one has a byte more for.
        left += 144_000 * kbps % 44_100;
        let longer = left >= 44_100;
        left -= if longer { 44_100 } else { 0 };
        let mut frame = vec![0xFF, 0xFB, index << 4 | u8::from(longer) << 1, 0];
        frame.resize(36, 0);
        frame.extend(n.to_be_bytes());
        frame.resize((144_000 * kbps / 44_100) as usize + usize::from(longer), 0x55);
        frames.extend(frame);
    }
    let size = 417 + frames.len();
    let mut notes = vec![0xFF, 0xFB, 0x90, 0];
    notes.resize(417, 0);
    let even = kbps.iter().all(|of| *of == kbps[0]);
    notes[36..44].copy_from_slice(if even { b"Info\0\0\0\x0F" } else { b"Xing\0\0\0\x0F" });
    notes[44..48].copy_from_slice(&(kbps.len() as u32).to_be_bytes());
    notes[48..52].copy_from_slice(&(size as u32).to_be_bytes());
    for (n, place) in notes[52..152].iter_mut().enumerate() {
        *place = (starts[n * kbps.len() / 100] * 256 / size) as u8;
    }
    notes[156..165].copy_from_slice(b"LAME3.100");
    notes[177..180].copy_from_slice(&(576 << 12 | padding).to_be_bytes()[1..]);
    [notes, frames].concat()
}

/// The number a frame of [`made_mp3`] carries.
fn numbered(sample: &Sample) -> u32 {
    u32::from_be_bytes(sample.data[36..40].try_into().unwrap())
}

/// Where a jump lands in one of uneven bitrate is known only about, and where the song ends then by
/// its last frames alone.
#[test]
fn an_uneven_song_plays_to_its_end_after_a_jump() {
    // Nearly four minutes. The last samples are part of the last frame, or all of it and more.
    let kbps: Vec<u32> = (0..9_000).map(|n| [128, 192, 320, 160, 224][(n + 365) / 370 % 5]).collect();
    for padding in [1000, 1780] {
        let data = made_mp3(&kbps, padding);
        let old = [&b"TAG"[..], &[b' '; 125]].concat();
        for data in [data.clone(), [data, old].concat()] {
            let mut demuxer = file(data);
            let whole = all(&mut *demuxer);
            let length = seconds(demuxer.info().duration.unwrap());
            for to in [length / 2.0, 0.0, 10.0, length - 0.25, length - 30.0] {
                let landed = seconds(demuxer.seek(ticks(to)).unwrap());
                assert!(landed <= to && landed > to - 0.1, "to {to}: {landed}");
                let samples = all(&mut *demuxer);
                let place = f64::from(numbered(&samples[0])) * 1152.0 / 44_100.0;
                assert!((place - landed).abs() < 0.01 * length, "to {to}: at {place}, said to be {landed}");
                let (last, expected) = (samples.last().unwrap(), whole.last().unwrap());
                assert_eq!((numbered(last), last.trim), (numbered(expected), expected.trim), "{padding}, to {to}");
                assert!(samples.windows(2).all(|pair| numbered(&pair[1]) == numbered(&pair[0]) + 1), "to {to}");
            }
            // Past the end there is nothing.
            demuxer.seek(ticks(2.0 * length)).unwrap();
            assert_eq!(demuxer.next(), Ok(None));
        }
    }
}

/// A song may begin evenly, in silence say, and go on otherwise.
#[test]
fn a_song_that_goes_on_otherwise_than_it_begins() {
    for (quiet, count, loud) in [(32, 200, 192), (320, 40, 128)] {
        let kbps = [vec![quiet; count], vec![loud; 2_000]].concat();
        let made = made_mp3(&kbps, 1000);
        let bare = made[417..].to_vec();
        // Its encoder says how long it is and where its parts are; without that it is looked at.
        for (data, about) in [(made, 0.01), (bare, 0.15)] {
            let mut demuxer = file(data);
            let length = kbps.len() as f64 * 1152.0 / 44_100.0;
            let said = seconds(demuxer.info().duration.unwrap());
            assert!((said - length).abs() < about * length, "{quiet} to {loud}: {said} of {length}");
            demuxer.seek(ticks(length / 2.0)).unwrap();
            let sample = demuxer.next().unwrap().unwrap();
            let (place, called) = (f64::from(numbered(&sample)) * 1152.0 / 44_100.0, seconds(sample.pts));
            assert!((place - called).abs() < about * length, "{quiet} to {loud}: at {place}, said to be {called}");
        }
    }
}

/// Notes of nothing, and of more than there can be: Fraunhofer's, and Xing's.
#[test]
fn notes_that_say_nothing() {
    let made = made_mp3(&[128, 192, 320, 160].repeat(100), 1000);
    let length = 400.0 * 1152.0 / 44_100.0;
    for (frames, bytes) in [(0u32, 0u32), (0, 50_000), (400, 0), (1, u32::MAX), (u32::MAX, 1)] {
        let mut fraunhofer = made.clone();
        fraunhofer[36..417].fill(0);
        fraunhofer[36..40].copy_from_slice(b"VBRI");
        fraunhofer[46..54].copy_from_slice(&[bytes.to_be_bytes(), frames.to_be_bytes()].concat());
        let mut xing = made.clone();
        xing[44..52].copy_from_slice(&[frames.to_be_bytes(), bytes.to_be_bytes()].concat());
        for data in [fraunhofer, xing] {
            let mut demuxer = file(data);
            let said = seconds(demuxer.info().duration.unwrap());
            if frames == 0 || frames == 400 {
                assert!((said - length).abs() < 0.1 * length, "{frames} frames of {bytes} bytes: {said}");
            }
            for to in [0.0, 5.0, 1e9] {
                demuxer.seek(ticks(to)).unwrap();
                let samples = all(&mut *demuxer);
                assert!(to > 0.0 || frames == 1 || samples.len() >= 399, "{frames} frames of {bytes} bytes");
            }
        }
    }
}

/// Of songs put one behind the other, what the first one says of itself isn't true of the rest.
#[test]
fn songs_joined_in_one_file() {
    let old = [&b"TAG"[..], &[b' '; 125]].concat();
    for (name, data) in [
        ("song.mp3", read("song.mp3")),
        ("song-uneven.mp3", read("song-uneven.mp3")),
        ("made", made_mp3(&[128, 192, 320, 160].repeat(300), 1000)),
    ] {
        let once = all(&mut *file(data.clone())).len();
        let length = seconds(file(data.clone()).info().duration.unwrap());
        let front = tag(3, &[("APIC", [0xFF, 0xD8].repeat(data.len() / 40))]);
        for between in [Vec::new(), [&old[..], &front].concat()] {
            let mut demuxer = file([&data[..], &between, &data].concat());
            let said = seconds(demuxer.info().duration.unwrap());
            assert!((said - 2.0 * length).abs() < 0.2 * length, "{name}: {said}, of {length} each");
            let samples = all(&mut *demuxer);
            assert!(samples.len() >= 2 * once, "{name}: {} of twice {once}", samples.len());
            assert!(data.ends_with(&samples.last().unwrap().data), "{name}");
        }
        // Tags behind a song, however large, are no song.
        let tagged = file([&data[..], b"APETAGEX", &[0xD8; 60_000]].concat());
        assert_eq!(seconds(tagged.info().duration.unwrap()), length, "{name}");
    }
    // Each may have a bitrate of its own.
    let demuxer = file([made_mp3(&[128; 1_000], 1000), made_mp3(&[320; 1_000], 1000)].concat());
    let (said, length) = (seconds(demuxer.info().duration.unwrap()), 2_000.0 * 1152.0 / 44_100.0);
    assert!((said - length).abs() < 0.2 * length, "{said} of {length}");
}

/// Tags in front of a song and behind it are no part of it, whatever is in them.
#[test]
fn tags_are_passed_over() {
    let picture: Vec<u8> = [0xFF, 0xFB, 0x90, 0x00, 0xFF, 0xD8].repeat(50_000);
    let bare = read("song-bare.mp3");
    let whole = all(&mut *file(bare.clone()));
    for version in [2, 3, 4] {
        let names = if version == 2 { ["PIC", "COM"] } else { ["APIC", "COMM"] };
        let comment = b"\0eng\0iTunSMPB\0 00000000 00000240 00000300 0000000000021340 00000000".to_vec();
        let old = [&b"TAG"[..], &[b' '; 125]].concat();
        let front = tag(version, &[(names[0], picture.clone()), (names[1], comment)]);
        let samples = all(&mut *file([&front[..], &bare, &old].concat()));
        assert_eq!(samples.len(), whole.len(), "{version}");
        assert!(samples.iter().zip(&whole).all(|(a, b)| a.data == b.data));
        // iTunes' own notes on where the song starts and ends.
        assert_eq!((samples[0].trim, samples.last().unwrap().trim), ((576 + 529, 0), (0, 120 * 1152 - 0x21340 - 1105)));
        let heard: i64 = samples.iter().map(|s| s.duration.unwrap() * 441 / 100_000 - i64::from(s.trim.0)).sum();
        assert!((heard - 0x21340).abs() <= 120, "{heard}");
    }
    let flac = read("song.flac");
    let whole = all(&mut *file(flac.clone()));
    let old = [&b"TAG"[..], &[b' '; 125]].concat();
    assert!(all(&mut *file([&tag(3, &[("APIC", picture)])[..], &flac, &old].concat())) == whole);
}

#[test]
fn what_is_damaged_is_passed_over() {
    for name in SONGS {
        let data = read(name);
        let whole = all(&mut *play(name));
        let middle = data.len() / 2;
        let holes = [
            [&data[..middle], &data[middle + 700..]].concat(),
            [&data[..middle], &[0xFF; 700], &data[middle + 700..]].concat(),
            [&data[..middle], &[0x55; 5000], &data[middle..]].concat(),
        ];
        for (n, holed) in holes.into_iter().enumerate() {
            let samples = all(&mut *file(holed));
            assert!(samples.len() + 30 > whole.len(), "{name}, {n}: {} of {}", samples.len(), whole.len());
            if name != "song.wav" {
                assert!(samples.last().unwrap().data == whole.last().unwrap().data, "{name}, {n}");
            }
        }
        // As much as there is of one that was cut off.
        let samples = all(&mut *file(data[..data.len() * 3 / 4].to_vec()));
        assert!(samples.len() > whole.len() / 3, "{name}: {} of {}", samples.len(), whole.len());
    }
}

/// Frames of films' sound in a file of their own.
#[test]
fn surround_by_itself() {
    for (codec, container, id) in [(AudioCodec::Ac3, "ac3", 0x101), (AudioCodec::Dts, "dts", 0x102)] {
        let mut demuxer = play("ts-sounds.ts");
        demuxer.select(None, Some(id));
        let frames = all(&mut *demuxer);
        let data: Vec<u8> = frames.iter().flat_map(|s| s.data.clone()).collect();
        let mut demuxer = file(data);
        assert_eq!((track(&*demuxer).codec, demuxer.info().container), (codec, container));
        let samples = all(&mut *demuxer);
        assert!(samples.iter().map(|s| &s.data).eq(frames.iter().map(|s| &s.data)));
        assert_eq!((samples[0].pts, samples[1].pts), (0, samples[0].duration.unwrap()));
    }
}

#[test]
fn what_is_no_song() {
    for data in [b"<html><body>Not found</body></html>".to_vec(), vec![0xFF; 300_000], vec![0; 100], Vec::new()] {
        let opened = open_with(&Arc::new(Server::with("a", data)), "a", Kind::File, Options::default());
        assert!(matches!(opened, Err(Error::Unsupported(_))));
    }
}

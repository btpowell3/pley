//! AVI against what ffprobe says of the same files, whose times are those of the same pictures in
//! Matroska: AVI itself has none.

mod common;

use std::sync::Arc;

use common::avi::*;
use common::*;
use pley_demux::*;

fn serve(data: Vec<u8>) -> Arc<Server> {
    Arc::new(Server::with("made", data))
}

fn file(data: Vec<u8>) -> Box<dyn Demuxer> {
    open_with(&serve(data), "made", Kind::File, Options::default()).unwrap()
}

/// Whether two demuxers give the same: every picture, and every sound at the same time.
fn alike(what: &str, got: &[Sample], expected: &[Sample]) {
    let of = |samples: &[Sample], track| samples.iter().filter(|s| s.track == track).cloned().collect::<Vec<_>>();
    for track in 0..4 {
        let (got, expected) = (of(got, track), of(expected, track));
        assert_eq!(got.len(), expected.len(), "{what}, track {track}");
        for (n, (a, b)) in got.iter().zip(&expected).enumerate() {
            assert!(a == b, "{what}, track {track}, sample {n}: at {} and {}", seconds(a.pts), seconds(b.pts));
        }
    }
}

#[test]
fn mpeg4_and_mp3() {
    let name = "avi-mpeg4.avi";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    assert_eq!(info.container, "avi");
    assert!((seconds(info.duration.unwrap()) - 3.003).abs() < 0.001, "{:?}", info.duration);
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::Mpeg4, 128, 72, Some((24000, 1001))));
    assert!(v.header.starts_with(&[0, 0, 1, 0xB0]));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels, a.bitrate), (AudioCodec::Mp3, 48_000, 1, Some(32_000)));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &sounding(name, 1), 0, 0);
    assert!(samples.iter().all(|s| !s.discontinuity));
}

/// The packets of a sound that hold any.
fn sounding(name: &str, stream: usize) -> Vec<Packet> {
    packets(name, stream).into_iter().filter(|p| p.size > 0).collect()
}

#[test]
fn h264_and_ac3() {
    let name = "avi-h264.avi";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::H264, 128, 72, Some((24000, 1001))));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Ac3, 48_000, 1));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &sounding(name, 1), 0, 0);
}

#[test]
fn mpeg2_and_mp2() {
    let name = "avi-mpeg2.avi";
    let mut demuxer = play(name);
    let info = demuxer.info().clone();
    let (video, v) = videos(&info)[0];
    assert_eq!((v.codec, v.width, v.height, v.fps), (VideoCodec::Mpeg2, 128, 72, Some((24000, 1001))));
    let (audio, a) = audios(&info)[0];
    assert_eq!((a.codec, a.sample_rate, a.channels), (AudioCodec::Mp2, 48_000, 1));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, video), &packets(name, 0), 0, 0);
    same("audio", &of(&samples, audio), &sounding(name, 1), 0, 0);
}

#[test]
fn every_audio_codec() {
    use AudioCodec::*;
    let name = "avi-sounds.avi";
    let expected = [Mp3, Ac3, Aac, Mp2, Dts, Pcm, Pcm, PcmFloat];
    let info = play(name).info().clone();
    assert_eq!(info.tracks.len(), expected.len());
    for (n, ((id, a), codec)) in audios(&info).into_iter().zip(expected).enumerate() {
        let rate = if n < 5 { 48_000 } else { 8_000 };
        assert_eq!((a.codec, a.ordinal, a.channels, a.sample_rate), (codec, n, 2, rate), "{n}");
        let mut demuxer = play(name);
        demuxer.select(None, Some(id));
        let samples = all(&mut *demuxer);
        let bytes = |sizes: &mut dyn Iterator<Item = usize>| sizes.sum::<usize>();
        let mut packets = sounding(name, n);
        if codec == Dts {
            // Whose length ffprobe misreads: 512 samples each.
            (0..).zip(&mut packets).for_each(|(n, packet)| packet.time = f64::from(n) * 512.0 / 48_000.0);
        }
        if n < 5 {
            same(&format!("{codec:?}"), &samples.iter().collect::<Vec<_>>(), &packets, 0, 0);
        } else {
            // Numbers may be cut elsewhere, but none is missing.
            let (got, all) = (samples.iter().map(|s| s.data.len()), packets.iter().map(|p| p.size));
            assert_eq!(bytes(&mut { got }), bytes(&mut { all }), "{n}");
            let block = [4, 6, 8][n - 5];
            let mut before = 0;
            for sample in &samples {
                assert!((seconds(sample.pts) - before as f64 / block as f64 / 8000.0).abs() < 1e-6, "{n}");
                assert_eq!(sample.data.len() % block, 0);
                before += sample.data.len();
            }
        }
        assert!(samples.iter().all(|s| s.duration.is_some()), "{codec:?}");
    }
}

#[test]
fn seeking() {
    for name in ["avi-mpeg4.avi", "avi-h264.avi", "avi-mpeg2.avi"] {
        seeks(name, &serving(name), 0.0011);
    }
}

#[test]
fn a_broken_network_is_read_past() {
    broken("avi-mpeg4.avi");
}

#[test]
fn each_track_by_itself() {
    for name in ["avi-mpeg4.avi", "avi-h264.avi", "avi-mpeg2.avi", "avi-sounds.avi"] {
        alone(name);
    }
}

/// However the chunks are found, the same comes of them, from the beginning and after a jump.
#[test]
fn every_kind_of_table() {
    use Table::*;
    for name in ["avi-mpeg4.avi", "avi-h264.avi"] {
        let (streams, chunks) = taken_apart(&read(name));
        let mut whole = play(name);
        let expected = all(&mut *whole);
        let landed = whole.seek(ticks(1.7)).unwrap();
        let after = all(&mut *whole);
        let tables =
            [Old(From::List), Old(From::Beginning), Old(From::Elsewhere), Parts(50), Parts(1000), Direct, None];
        for (table, together) in tables.into_iter().flat_map(|table| [(table, 0), (table, 7)]) {
            let what = format!("{name}, {table:?}, {together} together");
            let mut demuxer = file(avi(&streams, &chunks, table, together));
            assert_eq!(demuxer.info().duration, play(name).info().duration, "{what}");
            alike(&what, &all(&mut *demuxer), &expected);
            assert_eq!(demuxer.seek(ticks(1.7)).unwrap(), landed, "{what}");
            alike(&what, &all(&mut *demuxer), &after);
        }
    }
}

/// Of a file that is cut off, what is there plays, for as long as that is.
#[test]
fn cut_off() {
    let (streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    let expected = all(&mut *play("avi-mpeg4.avi"));
    for table in [Table::Old(From::List), Table::Parts(50), Table::Direct] {
        let mut data = avi(&streams, &chunks, table, 0);
        data.truncate(data.len() * 6 / 10);
        let mut demuxer = file(data);
        let length = seconds(demuxer.info().duration.unwrap());
        assert!((1.0..2.4).contains(&length), "{table:?}: {length}");
        let samples = all(&mut *demuxer);
        assert!(samples.len() > expected.len() / 2, "{table:?}: {}", samples.len());
        let last = samples.iter().map(|s| seconds(s.pts)).fold(0.0, f64::max);
        assert!((last - length).abs() < 0.2, "{table:?}: {last} of {length}");
        // The last pictures lack those after them; before, all is as it was.
        for track in [0, 1] {
            let (got, all) = (of(&samples, track), of(&expected, track));
            let alike = got.iter().zip(&all).take_while(|(a, b)| a == b).count();
            assert!(alike + 3 >= got.len(), "{table:?}, track {track}: {alike} of {}", got.len());
        }
        assert!(demuxer.seek(ticks(2.9)).unwrap() <= ticks(length), "{table:?}");
    }
}

/// A file cut off in the table after its chunks, or whose table says it is longer than it is, plays
/// as the whole one: what the table lists isn't taken for chunks.
#[test]
fn cut_off_in_the_table() {
    for name in ["avi-mpeg4.avi", "avi-h264.avi", "avi-mpeg2.avi"] {
        let whole = read(name);
        let expected = all(&mut *play(name));
        let table = whole.windows(4).rposition(|w| w == b"idx1").unwrap();
        let size = u32::from_le_bytes(whole[table + 4..][..4].try_into().unwrap());
        let mut longer = whole.clone();
        longer[table + 4..][..4].copy_from_slice(&(size + 16).to_le_bytes());
        let cut = [table + 8 + 24, table + 8 + 168, whole.len() - 16].map(|len| whole[..len].to_vec());
        for data in cut.into_iter().chain([longer]) {
            let what = format!("{name}, {} of {} bytes", data.len(), whole.len());
            let mut demuxer = file(data);
            assert!(seconds(demuxer.info().duration.unwrap()) < 3.1, "{what}: {:?}", demuxer.info().duration);
            alike(&what, &all(&mut *demuxer), &expected);
        }
        // Damaged right before it, the last chunk is lost and nothing of the table takes its place.
        let last = taken_apart(&whole).1.pop().unwrap();
        let mut damaged = whole[..whole.len() - 16].to_vec();
        damaged[table - last.data.len().next_multiple_of(2) - 8..][..8].fill(0xEE);
        let samples = all(&mut *file(damaged));
        assert!(samples.len() < expected.len(), "{name}: {} of {}", samples.len(), expected.len());
    }
}

/// Garbage among the chunks of a file without a table is passed over.
#[test]
fn chunks_after_garbage() {
    let (streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    let data = avi(&streams, &chunks, Table::None, 0);
    let whole = all(&mut *file(data.clone()));
    let mut damaged = data;
    let at = damaged.len() / 2;
    damaged[at..at + 300].fill(0xEE);
    let samples = all(&mut *file(damaged));
    assert!(samples.len() + 8 > whole.len() && samples.len() <= whole.len(), "{} of {}", samples.len(), whole.len());
}

/// Puts B pictures into the chunk of the one they are decoded after, as DivX and Xvid do, and
/// `empty` where there is nothing left to put.
fn packed(chunks: &[Chunk], empty: &[u8]) -> Vec<Chunk> {
    let kind = |data: &[u8]| data.windows(4).position(|w| w == [0, 0, 1, 0xB6]).map(|at| data[at + 4] >> 6);
    let mut packed: Vec<Chunk> = Vec::new();
    // The chunks of B pictures since the last other one: each takes the next one's.
    let mut pictures: Vec<usize> = Vec::new();
    for one in chunks {
        packed.push(one.clone());
        if one.stream != 0 {
            continue;
        }
        let last = packed.len() - 1;
        if kind(&one.data) == Some(2) {
            let data = std::mem::replace(&mut packed[last].data, empty.to_vec());
            let before = *pictures.last().unwrap();
            if pictures.len() == 1 {
                packed[before].data.extend(data);
            } else {
                packed[before].data = data;
            }
            pictures.push(last);
        } else {
            pictures = vec![last];
        }
    }
    assert_ne!(packed, chunks);
    packed
}

#[test]
fn pictures_packed_together() {
    let (streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    let expected = all(&mut *play("avi-mpeg4.avi"));
    // As the encoder leaves places out: nothing, a byte, or a picture with nothing in it.
    let empties: [&[u8]; 3] = [&[], &[0x7F], &[0, 0, 1, 0xB6, 0x50, 0x00, 0x01]];
    for empty in empties {
        let packed = packed(&chunks, empty);
        let samples = all(&mut *file(avi(&streams, &packed, Table::Old(From::List), 0)));
        alike(&format!("{empty:?}"), &samples, &expected);
    }
}

/// A file cut short may end with two pictures in a chunk, and no place for the second: it follows
/// the first, after a jump back as well.
#[test]
fn a_picture_without_a_place_after_a_jump() {
    let (streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    let mut packed = packed(&chunks, &[]);
    let two = |one: &Chunk| one.data.windows(4).filter(|w| *w == [0, 0, 1, 0xB6]).count() == 2;
    packed.truncate(packed.iter().rposition(two).unwrap() + 1);
    let mut demuxer = file(avi(&streams, &packed, Table::Old(From::List), 0));
    let video = videos(demuxer.info())[0].0;
    demuxer.select(Some(video), None);
    let whole = all(&mut *demuxer);
    demuxer.seek(0).unwrap();
    assert!(all(&mut *demuxer).iter().map(|s| s.pts).eq(whole.iter().map(|s| s.pts)));
}

/// Some count time in much less than a picture takes, with empty chunks where none starts.
#[test]
fn empty_chunks_between_the_pictures() {
    let (mut streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    streams[0].header[20..24].copy_from_slice(&1001u32.to_le_bytes());
    streams[0].header[24..28].copy_from_slice(&96_000u32.to_le_bytes());
    let mut spread = Vec::new();
    for one in chunks {
        let empty = Chunk { data: Vec::new(), keyframe: false, ..one };
        let more = if one.stream == 0 { 3 } else { 0 };
        spread.push(one);
        spread.extend(std::iter::repeat_n(empty, more));
    }
    let mut demuxer = file(avi(&streams, &spread, Table::Old(From::List), 0));
    let samples = all(&mut *demuxer);
    same("video", &of(&samples, 0), &packets("avi-mpeg4.avi", 0), 0, 0);
    let (_, v) = videos(demuxer.info())[0];
    assert_eq!(v.fps, Some((24_000, 1001)), "as it is shown, not as it is counted");
}

/// MP3 of an even bitrate, counted in bytes, whose chunks end anywhere in its frames.
#[test]
fn frames_across_chunks() {
    let mp3 = play_all("avi-mpeg4.avi", 1);
    let stream: Vec<u8> = mp3.iter().flat_map(|s| s.data.clone()).collect();
    let about = About {
        header: header(b"auds", 1, 4000, stream.len() as u32, 1),
        format: wave(0x55, 1, 48_000, 4000, 1, 0, &[]),
        letters: *b"wb",
    };
    let chunks: Vec<Chunk> =
        stream.chunks(1000).map(|part| Chunk { stream: 0, keyframe: true, data: part.to_vec() }).collect();
    let mut demuxer = file(avi(&[about], &chunks, Table::Old(From::List), 0));
    let length = seconds(demuxer.info().duration.unwrap());
    assert!((length - mp3.len() as f64 * 0.024).abs() < 0.001, "{length}");
    let samples = all(&mut *demuxer);
    assert!(samples.iter().map(|s| (s.pts, &s.data)).eq(mp3.iter().map(|s| (s.pts, &s.data))));
    // In the middle of a chunk, and of a frame.
    let landed = demuxer.seek(ticks(1.31)).unwrap();
    let rest = all(&mut *demuxer);
    assert!(landed <= ticks(1.31) && landed > ticks(1.25), "{}", seconds(landed));
    let from = mp3.iter().position(|s| s.data == rest[0].data && (s.pts - rest[0].pts).abs() < 10_000);
    let from = from.unwrap_or_else(|| panic!("at {}", seconds(rest[0].pts)));
    assert!(rest.iter().map(|s| &s.data).eq(mp3[from..].iter().map(|s| &s.data)));
}

fn play_all(name: &str, track: u32) -> Vec<Sample> {
    let mut demuxer = play(name);
    let video = videos(demuxer.info())[0].0;
    demuxer.select((track == video).then_some(video), (track != video).then_some(track));
    all(&mut *demuxer)
}

/// Numbers counted in blocks, described the longer way, with chunks that end between a block's
/// bytes.
#[test]
fn numbers_across_chunks() {
    let numbers: Vec<u8> = (0..48_000u32).flat_map(|n| [n as u8, (n >> 8) as u8, !n as u8, (!n >> 8) as u8]).collect();
    let more = [
        &16u16.to_le_bytes()[..],
        &3u32.to_le_bytes(),
        &[1, 0, 0, 0, 0, 0, 0x10, 0],
        &[0x80, 0, 0, 0xAA, 0, 0x38, 0x9B, 0x71],
    ];
    let about = About {
        header: header(b"auds", 1, 48_000, 48_000, 4),
        format: wave(0xFFFE, 2, 48_000, 192_000, 4, 16, &more.concat()),
        letters: *b"wb",
    };
    let chunks: Vec<Chunk> =
        numbers.chunks(5_001).map(|part| Chunk { stream: 0, keyframe: true, data: part.to_vec() }).collect();
    let mut demuxer = file(avi(&[about], &chunks, Table::Parts(9), 0));
    assert_eq!(demuxer.info().duration, Some(SECOND));
    let samples = all(&mut *demuxer);
    assert!(samples.iter().flat_map(|s| &s.data).eq(&numbers));
    demuxer.seek(ticks(0.5)).unwrap();
    let rest = all(&mut *demuxer);
    let from = (rest[0].pts * 48_000 / SECOND) as usize * 4;
    assert!(rest[0].pts <= ticks(0.5) && rest.iter().flat_map(|s| &s.data).eq(&numbers[from..]), "from {from}");
}

/// Tracks one after the other are read side by side.
#[test]
fn tracks_that_lie_apart() {
    let (streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    let (pictures, sounds): (Vec<_>, Vec<_>) = chunks.into_iter().partition(|chunk| chunk.stream == 0);
    let server = serve(avi(&streams, &[pictures, sounds].concat(), Table::Old(From::List), 0));
    let samples = all(&mut *open_with(&server, "made", Kind::File, Options::default()).unwrap());
    let expected = all(&mut *play("avi-mpeg4.avi"));
    alike("apart", &samples, &expected);
    assert!(server.request_count() < 12, "{}", server.request_count());
}

/// Codecs nothing here decodes are refused by their name, and what only a sound is of isn't
/// played for the video.
#[test]
fn what_is_not_read_here() {
    let (mut streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    for name in [b"DIV3", b"MJPG", b"WMV2", b"cvid"] {
        streams[0].format[16..20].copy_from_slice(name);
        let made = serve(avi(&streams, &chunks, Table::Old(From::List), 0));
        let Err(Error::Unsupported(why)) = open_with(&made, "made", Kind::File, Options::default()) else {
            panic!("{name:?} was read");
        };
        assert!(why.contains(std::str::from_utf8(name).unwrap()), "{why}");
    }
    // A sound of a kind that isn't leaves the video by itself.
    let (mut streams, chunks) = taken_apart(&read("avi-mpeg4.avi"));
    streams[1].format[..2].copy_from_slice(&[0x61, 1]);
    let mut demuxer = file(avi(&streams, &chunks, Table::Old(From::List), 0));
    assert_eq!((videos(demuxer.info()).len(), audios(demuxer.info()).len()), (1, 0));
    same("video", &of(&all(&mut *demuxer), 0), &packets("avi-mpeg4.avi", 0), 0, 0);
}

//! Files as damage, broken downloads and malice leave them: whatever is in them, reading ends, asks
//! for no more than the file, and takes no memory the file only claims to need.

mod common;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::Arc;

use common::dual::*;
use common::*;
use pley_demux::*;

/// Counts what each thread holds.
struct Counting;

thread_local! {
    static HELD: Cell<isize> = const { Cell::new(0) };
    static MOST: Cell<isize> = const { Cell::new(0) };
}

fn count(by: isize) {
    let _ = HELD.try_with(|held| {
        held.set(held.get() + by);
        let _ = MOST.try_with(|most| most.set(most.get().max(held.get())));
    });
}

// SAFETY: the system's allocator does it all; only sizes are counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(layout.size() as isize);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        count(-(layout.size() as isize));
        unsafe { System.dealloc(at, layout) }
    }
}

#[global_allocator]
static COUNTING: Counting = Counting;

/// Numbers that look random and are the same every time (xorshift).
struct Dice(u64);

impl Dice {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, most: usize) -> usize {
        (self.next() >> 16) as usize % most.max(1)
    }

    /// A place in a file: as often as not where its headers are.
    fn place(&mut self, length: usize) -> usize {
        match self.below(4) {
            0 => self.below(length.min(800)),
            1 => self.below(length.min(6000)),
            2 => length - 1 - self.below(length.min(3000)),
            _ => self.below(length),
        }
    }
}

fn mangle(data: &mut Vec<u8>, dice: &mut Dice) {
    for _ in 0..1 + dice.below(4) {
        if data.len() < 16 {
            return;
        }
        let at = dice.place(data.len());
        let some = (1 + dice.below(400)).min(data.len() - at);
        match dice.below(9) {
            0 => data.truncate(at.max(16)),
            1 => data[at] ^= 1 << dice.below(8),
            2 => (0..20).for_each(|_| {
                let at = dice.place(data.len());
                data[at] = dice.next() as u8;
            }),
            3 => data[at..at + some].fill(0xFF),
            4 => data[at..at + some].fill(0),
            5 => drop(data.drain(at..at + some)),
            6 => {
                let again = data[at..at + some].to_vec();
                let to = dice.place(data.len());
                data.splice(to..to, again);
            }
            // Lengths and counts, as large as they get and next to nothing.
            7 => data[at..].iter_mut().take(4).for_each(|b| *b = 0xFF),
            _ => data[at..].iter_mut().take(4).zip([0, 0, 0, 1]).for_each(|(b, new)| *b = new),
        }
    }
}

/// Plays, jumps about and plays on, as long as there is anything.
fn exercise(server: &Arc<Server>, name: &str, kind: Kind, dice: &mut Dice) {
    let options = Options { start: [0, 0, ticks(1.5), ticks(1e9)][dice.below(4)], ..Options::default() };
    let Ok(mut demuxer) = open_with(server, name, kind, options) else { return };
    let ids: Vec<u32> = demuxer.info().tracks.iter().map(|(id, _)| *id).collect();
    for round in 0..4 {
        let mut failed = 0;
        for n in 0.. {
            assert!(n < 50_000, "it never ends");
            match demuxer.next() {
                Ok(None) => break,
                Ok(Some(_)) if round > 0 && n > 30 => break,
                Ok(Some(_)) => failed = 0,
                Err(_) if failed > 3 => break,
                Err(_) => failed += 1,
            }
            demuxer.changed();
        }
        if dice.below(3) == 0 && !ids.is_empty() {
            let id = ids[dice.below(ids.len())];
            demuxer.select(Some(ids[0]), Some(id));
        }
        let _ = demuxer.seek([ticks(0.9), 0, ticks(2.4), Ticks::MAX, -5][dice.below(5)]);
    }
}

fn rounds() -> u64 {
    std::env::var("PLEY_DAMAGE_ROUNDS").ok().and_then(|n| n.parse().ok()).unwrap_or(12)
}

fn check(name: &str, kind: Kind) {
    let folder = name.split_once('/').map(|(folder, _)| folder);
    let files: Vec<String> = match folder {
        Some(folder) => std::fs::read_dir(media(folder))
            .unwrap()
            .map(|file| format!("{folder}/{}", file.unwrap().file_name().to_str().unwrap()))
            .filter(|file| !file.ends_with(".txt"))
            .collect(),
        None => vec![name.to_owned()],
    };
    let only = std::env::var("PLEY_DAMAGE_SEED").ok().and_then(|n| n.parse().ok());
    for seed in only.map_or(1..=rounds(), |seed| seed..=seed) {
        let case = format!("{name}, {kind:?}, seed {seed}");
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ name.len() as u64);
        let server = Arc::new(Server::new());
        let mut length = 0;
        for file in &files {
            let mut data = read(file);
            if files.len() == 1 || dice.below(3) == 0 {
                mangle(&mut data, &mut dice);
            }
            length += data.len() as u64;
            server.put(file, data);
        }
        let _named = Named(case.clone());
        let before = HELD.get();
        MOST.set(before);
        exercise(&server, name, kind, &mut dice);
        let most = MOST.get() - before;
        // The most samples a fragment may have take 60 MB.
        assert!(most < 64 << 20, "{case}: {} MB held", most >> 20);
        let sent = *server.sent.lock().unwrap();
        if only.is_some() {
            println!("{case}: {sent} of {length}, {:?}", server.requests.lock().unwrap());
        }
        // Several jumps, each of which may look around; what is asked for comes in large pieces.
        assert!(sent < 400 * length + (1 << 20), "{case}: {sent} bytes read of {length}");
    }
}

/// The same of a file that is made here.
fn check_data(name: &str, data: &[u8]) {
    for seed in 1..=rounds() {
        let case = format!("{name}, seed {seed}");
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ name.len() as u64);
        let mut data = data.to_vec();
        mangle(&mut data, &mut dice);
        let length = data.len() as u64;
        let server = Arc::new(Server::with("a", data));
        let _named = Named(case.clone());
        let before = HELD.get();
        MOST.set(before);
        exercise(&server, "a", Kind::File, &mut dice);
        let most = MOST.get() - before;
        assert!(most < 64 << 20, "{case}: {} MB held", most >> 20);
        let sent = *server.sent.lock().unwrap();
        assert!(sent < 400 * length + (1 << 20), "{case}: {sent} bytes read of {length}");
    }
}

/// Dolby Vision metadata that is wrong, and says of itself that it is right.
#[test]
fn metadata() {
    let sound = [false, true].map(dual_layer);
    for seed in 1..=rounds() {
        let _named = Named(format!("metadata, seed {seed}"));
        let mut dice = Dice(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut pictures = sound[dice.below(2)].clone();
        for (_, units) in &mut pictures {
            let metadata = units.last_mut().unwrap();
            let body = metadata.len() - 5;
            for _ in 0..1 + dice.below(3) {
                let among = [12, 60, body - 3][dice.below(3)];
                let at = 3 + dice.below(among);
                match dice.below(3) {
                    0 => metadata[at] ^= 1 << dice.below(8),
                    1 => metadata[at] = 0,
                    _ => metadata[at] = dice.next() as u8,
                }
            }
            // As it is read: without the bytes that keep start codes out.
            let mut read = Vec::new();
            for byte in &metadata[2..body] {
                if !(*byte == 3 && read.ends_with(&[0, 0])) {
                    read.push(*byte);
                }
            }
            let sum = crc32(&read[1..]).to_be_bytes();
            metadata.splice(body..body + 4, sum);
        }
        let data = in_matroska(&pictures);
        let before = HELD.get();
        MOST.set(before);
        let samples =
            all(&mut *open_with(&Arc::new(Server::with("a", data)), "a", Kind::File, Options::default()).unwrap());
        assert_eq!(samples.len(), pictures.len());
        assert!(MOST.get() - before < 4 << 20, "{} KB held", (MOST.get() - before) >> 10);
    }
}

/// The most megabytes held while a file made to take many is read to its end.
fn held(kind: Kind, data: Vec<u8>) -> isize {
    let server = Arc::new(Server::with("a", data));
    let before = HELD.get();
    MOST.set(before);
    if let Ok(mut demuxer) = open_with(&server, "a", kind, Options::default()) {
        let _ = demuxer.seek(SECOND);
        while let Ok(Some(_)) = demuxer.next() {}
    }
    (MOST.get() - before) >> 20
}

/// A track of sound of 16-bit numbers, whose frames are packed: with zlib, or without a
/// beginning they all have.
fn packed_sound(packing: &[u8]) -> Vec<Vec<u8>> {
    let sound = [element(0xB5, &8000f32.to_be_bytes()), element(0x9F, &[1]), element(0x6264, &[16])];
    let packing = element(0x6D80, &element(0x6240, &element(0x5034, packing)));
    vec![element(0x83, &[2]), element(0x86, b"A_PCM/INT/LIT"), packing, element(0xE1, &sound.concat())]
}

const ZLIB: &[u8] = &[0x42, 0x54, 0x81, 0];

fn zeros(count: usize) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(&vec![0; count], 9)
}

#[test]
fn frames_that_unpack_to_more_and_more() {
    let frames = 100;
    let laced = [vec![frames - 1], zeros(4 << 20).repeat(usize::from(frames))].concat();
    let data = common::matroska(&[packed_sound(ZLIB)], &[(0, vec![element(0xA3, &block(1, 0, 0x84, &laced))])]);
    let most = held(Kind::File, data);
    assert!(most < 80, "{most} MB");
}

#[test]
fn a_long_beginning_of_every_frame() {
    let stripped = [element(0x4254, &[3]), element(0x4255, &vec![0; 1 << 20])].concat();
    let laced = [vec![199], vec![1; 400]].concat();
    let data = common::matroska(&[packed_sound(&stripped)], &[(0, vec![element(0xA3, &block(1, 0, 0x84, &laced))])]);
    let most = held(Kind::File, data);
    assert!(most < 8, "{most} MB");
}

#[test]
fn much_sound_before_a_keyframe_that_never_comes() {
    let size = [element(0xB0, &[1, 0]), element(0xBA, &[1, 0])].concat();
    let video = vec![element(0x83, &[1]), element(0x86, b"V_VP8"), element(0xE0, &size)];
    let sound = element(0xA3, &block(2, 0, 0x80, &zeros(256 << 10)));
    let picture = |n: u64| element(0xA3, &block(1, 0, if n == 0 { 0x80 } else { 0 }, &[1, 2, 3]));
    // All of it after the second that is gone to.
    let sounds = |n: u64| vec![sound.clone(); if n < 20 { 1 } else { 20 }];
    let clusters: Vec<_> = (0..40).map(|n| (n * 60, [vec![picture(n)], sounds(n)].concat())).collect();
    let most = held(Kind::File, common::matroska(&[video, packed_sound(ZLIB)], &clusters));
    assert!(most < 24, "{most} MB");
}

/// A fragment with runs of a million samples that say nothing of themselves, not even a size.
#[test]
fn samples_that_take_no_bytes() {
    let mut data = read("fmp4-bare.mp4");
    let find = |data: &[u8], name: &[u8]| data.windows(4).position(|w| w == name).unwrap() - 4;
    let word = |data: &[u8], at: usize| u32::from_be_bytes(data[at..at + 4].try_into().unwrap());
    let (moof, traf) = (find(&data, b"moof"), find(&data, b"traf"));
    let runs = [&16u32.to_be_bytes()[..], b"trun", &[0; 4], &(1u32 << 20).to_be_bytes()].concat().repeat(30);
    let end = traf + word(&data, traf) as usize;
    for at in [moof, traf] {
        let size = word(&data, at) + runs.len() as u32;
        data[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
    data.splice(end..end, runs);
    let most = held(Kind::File, data);
    assert!(most < 100, "{most} MB");
}

#[test]
fn a_playlist_that_says_much_of_each_segment() {
    let map = format!("#EXTM3U\n#EXT-X-MAP:URI=\"{}\"\n", "a".repeat(20_000));
    let text = [&map[..], &"#EXTINF:1\na\n".repeat(20_000), "#EXT-X-ENDLIST\n"].concat();
    let most = held(Kind::Hls, text.into_bytes());
    assert!(most < 16, "{most} MB");
}

/// Pictures all at one time, in a program that names a sound that never comes.
#[test]
fn a_clock_that_stands_still() {
    let picture =
        |n| [&[0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, if n == 0 { 0x65 } else { 0x41 }, 0x88][..], &[1; 1800]].concat();
    let units: Vec<Unit> =
        (0..20_000).map(|n| Unit { pid: 0x101, times: Some((900, 900)), data: picture(n), part: None }).collect();
    let most = held(Kind::File, mux(&[(0x1B, 0x101, &[]), (0x0F, 0x102, &[])], &units));
    assert!(most < 32, "{most} MB");
}

/// Goes through a file made to keep a processor busy, which takes a moment at most, or some seconds
/// in a build that isn't optimized, on a computer busy with others.
fn soon(data: Vec<u8>) {
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        if let Ok(mut demuxer) = open_with(&Arc::new(Server::with("a", data)), "a", Kind::File, Options::default()) {
            while let Ok(Some(_)) = demuxer.next() {}
            let _ = demuxer.seek(SECOND * 10_000);
        }
        let _ = done.send(());
    });
    assert_eq!(wait.recv_timeout(std::time::Duration::from_secs(30)), Ok(()));
}

/// An index that says a track has billions of samples, all past the end of the file: nothing is
/// asked of the network on the way through them.
fn samples_past_the_end() -> Vec<u8> {
    made_over(&read("mp4-h264.mp4"), &|name, _| match name {
        b"stsz" => Some(words([0, 1000, u32::MAX])),
        b"stsc" => Some(words([0, 1, 1, u32::MAX, 1])),
        b"stco" => Some(words([0, 1, 1 << 30])),
        b"stss" => Some(words([0, 1, 1])),
        _ => None,
    })
}

#[test]
fn more_samples_than_anyone_goes_through() {
    soon(samples_past_the_end());
}

#[test]
fn reading_that_asks_for_nothing_is_canceled_too() {
    let server = Arc::new(Server::with("a", samples_past_the_end()));
    *server.on_wait.lock().unwrap() = Some(Box::new(|_, _| Err(Error::Canceled)));
    let demuxer = open_with(&server, "a", Kind::File, Options::default());
    assert_eq!(demuxer.err(), Some(Error::Canceled));
    assert_eq!(*server.waited.lock().unwrap(), std::time::Duration::ZERO);
}

#[test]
fn a_song_of_nothing_but_beginnings_of_frames() {
    let mut data = read("song.flac");
    let first = data.windows(2).position(|w| w == [0xFF, 0xF8]).unwrap();
    let header = data[first..first + 8].to_vec();
    data.truncate(first);
    data.extend(header.repeat(800_000));
    soon(data);
}

/// E-AC-3 whose first frame has more and more that belongs to it, in a file of its own and in an
/// AVI.
#[test]
fn surround_that_never_ends() {
    use common::avi::{About, Chunk, From, Table, avi, header, wave};
    // Of 8 bytes each: 48 kHz, six blocks, stereo; by themselves, and what belongs to one.
    let alone = [0x0B, 0x77, 0, 3, 0x34, 0x80, 0, 0].repeat(10);
    let more = [0x0B, 0x77, 0x40, 3, 0x34, 0x80, 0, 0].repeat(1 << 16);
    let sound = [alone, more].concat();
    let about = About {
        header: header(b"auds", 1, 24_000, sound.len() as u32, 1),
        format: wave(0x2000, 2, 48_000, 24_000, 1, 0, &[]),
        letters: *b"wb",
    };
    let chunks: Vec<Chunk> =
        sound.chunks(4 << 10).map(|part| Chunk { stream: 0, keyframe: true, data: part.to_vec() }).collect();
    for data in [sound, avi(&[about], &chunks, Table::Old(From::List), 0)] {
        let mut demuxer =
            open_with(&Arc::new(Server::with("a", data.clone())), "a", Kind::File, Options::default()).unwrap();
        let largest = all(&mut *demuxer).iter().map(|s| s.data.len()).max();
        assert!(largest <= Some(9 * 8), "{largest:?} bytes");
        soon(data);
    }
}

#[test]
fn keyframes_shown_long_after_they_are_decoded() {
    let count = 30_000;
    soon(made_over(&read("mp4-h264.mp4"), &|name, _| match name {
        b"stts" => Some(words([0, 1, count, 512])),
        b"stsz" => Some(words([0, 100, count])),
        b"ctts" => Some(words([0, count].into_iter().chain((0..count).flat_map(|_| [1, i32::MAX as u32])))),
        b"stss" => Some(words([0, count].into_iter().chain(1..=count))),
        _ => None,
    }));
}

/// A table of an AVI with millions of chunks, all of them nothing, and all in one place.
#[test]
fn an_avi_of_empty_chunks() {
    let (streams, chunks) = common::avi::taken_apart(&read("avi-mpeg4.avi"));
    let first = common::avi::Table::Old(common::avi::From::List);
    let mut data = common::avi::avi(&streams, &chunks[..1], first, 0);
    let listed = data.windows(4).rposition(|w| w == b"idx1").unwrap();
    let entry = [&data[listed + 8..listed + 20], &[0; 4]].concat();
    data.truncate(listed + 4);
    data.extend((16 * 2_000_000u32).to_le_bytes());
    data.extend(entry.repeat(2_000_000));
    soon(data);
}

/// Chunks of a video that say they are as large as chunks get.
#[test]
fn an_avi_of_chunks_larger_than_the_file() {
    let (streams, chunks) = common::avi::taken_apart(&read("avi-mpeg4.avi"));
    let mut data = common::avi::avi(&streams, &chunks, common::avi::Table::Old(common::avi::From::List), 0);
    for at in 0..data.len() - 8 {
        if data[at..].starts_with(b"00dc") {
            data[at + 4..at + 8].fill(0xFF);
        }
    }
    let most = held(Kind::File, data);
    assert!(most < 8, "{most} MB");
}

/// Program streams of nothing but beginnings: of packets that don't say how long they are, of
/// packets that follow none, of packets as short as they get and of pictures.
#[test]
fn a_program_stream_of_beginnings() {
    use common::ps::{PACK, packet};
    let real = read("ps-mpeg2.mpg");
    let times = Some((90_000, 90_000));
    for unit in [
        packet(0xE0, times, &[], false),
        [0, 0, 1, 0xE0, 0xFF].to_vec(),
        [0, 0, 1, 0xE0, 0, 0].to_vec(),
        [0, 0, 1, 0xC0, 0, 1, 0x0F].to_vec(),
        packet(0xE0, times, &[0, 0, 1, 0, 0, 0x0F], true),
        packet(0xBD, times, &[0xA0, 1, 0, 4, 0, 1, 0x80], true),
        PACK.to_vec(),
    ] {
        soon([&real[..], &unit.repeat((2 << 20) / unit.len()), &real].concat());
    }
}

/// A packet that never says its length, nor ends.
#[test]
fn a_packet_as_long_as_the_file() {
    let mut data = [&common::ps::PACK[..], &common::ps::packet(0xE0, None, &[1; 100], false)].concat();
    data.resize(100 << 20, 1);
    let most = held(Kind::File, [&read("ps-mpeg2.mpg")[..], &data].concat());
    assert!(most < 120, "{most} MB");
}

/// Video in small packets, each with a time and none with a new picture in it.
#[test]
fn a_picture_that_never_ends() {
    let mut units: Vec<Unit> = Vec::new();
    for n in 0..60_000 {
        let mut data = if n == 0 { vec![0, 0, 0, 1, 9, 0x10, 0, 0, 0, 1, 0x65, 0x88] } else { Vec::new() };
        data.resize(160, 1);
        units.push(Unit { pid: 0x101, times: Some((n * 10, n * 10)), data, part: None });
    }
    soon(mux(&[(0x1B, 0x101, &[])], &units));
}

/// Says which case it was when one panics.
struct Named(String);

impl Drop for Named {
    fn drop(&mut self) {
        if std::thread::panicking() {
            eprintln!("it was {}", self.0);
        }
    }
}

#[test]
fn matroska() {
    for name in ["mkv-h264.mkv", "mkv-live.mkv", "mkv-front.mkv", "mkv-hdr10.mkv", "mkv-videos.mkv", "mkv-sounds.mka"] {
        check(name, Kind::File);
    }
}

#[test]
fn mp4() {
    for name in ["mp4-h264.mp4", "mp4-hdr10.mp4", "mp4-videos.mp4", "mp4-sounds.mp4", "mov-sounds.mov"] {
        check(name, Kind::File);
    }
}

#[test]
fn fragmented_mp4() {
    for name in ["fmp4-bare.mp4", "fmp4-mfra.mp4", "fmp4-sidx.mp4"] {
        check(name, Kind::File);
    }
}

#[test]
fn avi() {
    for name in ["avi-mpeg4.avi", "avi-h264.avi", "avi-mpeg2.avi", "avi-sounds.avi"] {
        check(name, Kind::File);
    }
}

/// Every other way an AVI's chunks are found.
#[test]
fn avi_tables() {
    let (streams, chunks) = common::avi::taken_apart(&read("avi-mpeg4.avi"));
    use common::avi::{From, Table};
    for table in [Table::None, Table::Old(From::Elsewhere), Table::Parts(40), Table::Direct] {
        let data = common::avi::avi(&streams, &chunks, table, 9);
        check_data(&format!("{table:?}"), &data);
    }
}

#[test]
fn mpeg_ps() {
    for name in ["ps-mpeg1.mpg", "ps-mpeg2.mpg", "ps-h264.mpg", "ps-sounds.mpg"] {
        check(name, Kind::File);
    }
}

#[test]
fn mpeg_ts() {
    for name in ["ts-h264.ts", "ts-hevc.ts", "ts-mpeg2.ts", "ts-sounds.ts", "ts-latm.ts", "bluray.m2ts"] {
        check(name, Kind::File);
        check(name, Kind::LiveTs);
    }
}

#[test]
fn hls() {
    for folder in ["hls-ts", "hls-fmp4"] {
        for name in std::fs::read_dir(media(folder)).unwrap() {
            let name = name.unwrap().file_name().into_string().unwrap();
            if name.ends_with(".m3u8") {
                check(&format!("{folder}/{name}"), Kind::Hls);
                check(&format!("{folder}/{name}"), Kind::LiveHls);
            }
        }
    }
}

#[test]
fn songs() {
    for name in ["song.mp3", "song-bare.mp3", "song-uneven.mp3", "song.aac", "song.flac", "song.wav"] {
        check(name, Kind::File);
    }
    for name in ["song.ogg", "song.opus", "song.oga"] {
        check(name, Kind::File);
        // One behind the other.
        check_data(&format!("{name}, joined"), &read(name).repeat(3));
    }
}

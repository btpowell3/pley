//! A server for the tests: files held in memory, answered as HTTP would, with its faults.
#![allow(dead_code)]

pub mod avi;
pub mod dual;
pub mod ps;

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use pley_demux::{
    AudioCodec, AudioTrack, Body, Demuxer, Error, Fetch, Kind, MediaInfo, Options, Result, SECOND, Sample, Ticks,
    Track, VideoTrack,
};

#[derive(Default)]
pub struct Server {
    files: Mutex<HashMap<String, Arc<[u8]>>>,
    /// Every request: address, first byte, length asked for.
    pub requests: Mutex<Vec<(String, u64, Option<u64>)>>,
    /// Bytes sent in all.
    pub sent: Arc<Mutex<u64>>,
    /// How many bytes each of the next answers gives before its connection breaks.
    pub breaks: Mutex<VecDeque<u64>>,
    /// Statuses the next requests of an address get instead of an answer; 200 gets one.
    pub refusals: Mutex<HashMap<String, VecDeque<u16>>>,
    pub without_ranges: bool,
    pub without_lengths: bool,
    /// The most bytes that come at once, when not many do.
    pub piece: Option<usize>,
    /// Time waited, which no test waits for.
    pub waited: Mutex<Duration>,
    /// Called at every wait: a live playlist's time goes by.
    #[allow(clippy::type_complexity)]
    pub on_wait: Mutex<Option<Box<dyn FnMut(&Server, Duration) -> Result<()> + Send>>>,
}

pub fn media(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/media").join(name)
}

pub fn read(name: &str) -> Vec<u8> {
    std::fs::read(media(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

impl Server {
    pub fn new() -> Server {
        Server::default()
    }

    pub fn with(url: &str, data: Vec<u8>) -> Server {
        let server = Server::new();
        server.put(url, data);
        server
    }

    pub fn put(&self, url: &str, data: Vec<u8>) {
        self.files.lock().unwrap().insert(url.to_owned(), data.into());
    }

    pub fn remove(&self, url: &str) {
        self.files.lock().unwrap().remove(url);
    }

    pub fn request_count(&self) -> usize {
        self.requests.lock().unwrap().len()
    }
}

struct Answer {
    data: Arc<[u8]>,
    at: usize,
    end: usize,
    piece: usize,
    breaks: Option<u64>,
    sent: Arc<Mutex<u64>>,
}

impl Read for Answer {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let mut n = into.len().min(self.end - self.at).min(self.piece);
        if let Some(left) = &mut self.breaks {
            if *left == 0 {
                return Err(io::Error::new(io::ErrorKind::ConnectionReset, "the connection broke"));
            }
            n = n.min(*left as usize);
            *left -= n as u64;
        }
        into[..n].copy_from_slice(&self.data[self.at..self.at + n]);
        self.at += n;
        *self.sent.lock().unwrap() += n as u64;
        Ok(n)
    }
}

impl Fetch for Server {
    fn get(&self, url: &str, from: u64, len: Option<u64>) -> Result<Body> {
        self.requests.lock().unwrap().push((url.to_owned(), from, len));
        let refusal = self.refusals.lock().unwrap().get_mut(url).and_then(VecDeque::pop_front);
        if let Some(status) = refusal.filter(|status| *status != 200) {
            return Err(if status == 0 { Error::Network("no answer".into()) } else { Error::Status(status) });
        }
        let name = url.split('?').next().unwrap();
        let data = self.files.lock().unwrap().get(name).cloned().ok_or(Error::Status(404))?;
        let total = data.len();
        let from = if self.without_ranges { 0 } else { from as usize };
        if from > 0 && from >= total {
            return Err(Error::Status(416));
        }
        let end = match len {
            Some(len) if !self.without_ranges => total.min(from.saturating_add(len as usize)),
            _ => total,
        };
        let breaks = self.breaks.lock().unwrap().pop_front();
        let (piece, sent) = (self.piece.unwrap_or(64 << 10), self.sent.clone());
        Ok(Body {
            read: Box::new(Answer { data, at: from, end, piece, breaks, sent }),
            from: from as u64,
            total: (!self.without_lengths).then_some(total as u64),
            content_type: None,
            url: url.to_owned(),
        })
    }

    fn wait(&self, time: Duration) -> Result<()> {
        *self.waited.lock().unwrap() += time;
        let mut on_wait = self.on_wait.lock().unwrap().take();
        if let Some(on_wait) = &mut on_wait {
            on_wait(self, time)?;
        }
        let mut slot = self.on_wait.lock().unwrap();
        if slot.is_none() {
            *slot = on_wait;
        }
        Ok(())
    }
}

pub fn open_with(server: &Arc<Server>, url: &str, kind: Kind, options: Options) -> Result<Box<dyn Demuxer>> {
    pley_demux::open(server.clone(), url, kind, options)
}

pub fn kind(name: &str) -> Kind {
    if name.ends_with("m3u8") { Kind::Hls } else { Kind::File }
}

/// A server with a clip, or with a playlist and its segments.
pub fn serving(name: &str) -> Arc<Server> {
    let server = Server::new();
    match name.split_once('/') {
        Some((folder, _)) => {
            for file in std::fs::read_dir(media(folder)).unwrap() {
                let name = format!("{folder}/{}", file.unwrap().file_name().to_str().unwrap());
                server.put(&name, read(&name));
            }
        }
        None => server.put(name, read(name)),
    }
    Arc::new(server)
}

pub fn play(name: &str) -> Box<dyn Demuxer> {
    open_with(&serving(name), name, kind(name), Options::default()).unwrap_or_else(|e| panic!("{name}: {e}"))
}

/// A packet as ffprobe tells it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Packet {
    pub stream: usize,
    pub time: f64,
    pub size: usize,
    pub keyframe: bool,
}

/// What ffprobe says of a clip's packets, those of one stream in the order of the file.
pub fn packets(name: &str, stream: usize) -> Vec<Packet> {
    let text = String::from_utf8(read(&format!("{name}.txt"))).unwrap();
    let packets = text.lines().filter_map(|line| {
        let mut fields = line.split(',');
        Some(Packet {
            stream: fields.next()?.parse().ok()?,
            time: fields.next()?.parse().ok()?,
            size: fields.next()?.parse().ok()?,
            keyframe: fields.next()?.starts_with('K'),
        })
    });
    packets.filter(|p| p.stream == stream).collect()
}

/// The same, by the time the first of all is at in MPEG's streams (the segments of a playlist have
/// their beginning at 1.4 s, as the server's do): other containers start at 0.
pub fn from_zero(name: &str, stream: usize) -> Vec<Packet> {
    let first = if name.starts_with("hls-ts") {
        1.4
    } else if name.ends_with("ts") || name.ends_with("mpg") {
        (0..8).flat_map(|n| packets(name, n)).map(|p| p.time).fold(f64::MAX, f64::min)
    } else {
        0.0
    };
    packets(name, stream).into_iter().map(|p| Packet { time: p.time - first, ..p }).collect()
}

pub fn ticks(seconds: f64) -> Ticks {
    (seconds * SECOND as f64).round() as Ticks
}

pub fn seconds(ticks: Ticks) -> f64 {
    ticks as f64 / SECOND as f64
}

/// Everything the chosen tracks hold, to the end.
pub fn all(demuxer: &mut dyn Demuxer) -> Vec<Sample> {
    let mut samples = Vec::new();
    while let Some(sample) = demuxer.next().unwrap() {
        samples.push(sample);
    }
    samples
}

pub fn of(samples: &[Sample], track: u32) -> Vec<&Sample> {
    samples.iter().filter(|s| s.track == track).collect()
}

pub fn videos(info: &MediaInfo) -> Vec<(u32, &VideoTrack)> {
    let videos = info.tracks.iter().filter_map(|(id, track)| match track {
        Track::Video(video) => Some((*id, video)),
        Track::Audio(_) => None,
    });
    videos.collect()
}

pub fn audios(info: &MediaInfo) -> Vec<(u32, &AudioTrack)> {
    let audios = info.tracks.iter().filter_map(|(id, track)| match track {
        Track::Audio(audio) => Some((*id, audio)),
        Track::Video(_) => None,
    });
    audios.collect()
}

/// Samples against the packets ffprobe found: as many, at the same times (to a millisecond, as
/// Matroska keeps them), of the same size. A keyframe may be larger by the track's header, and
/// every sample smaller by what its container puts before it (`less`).
pub fn same(what: &str, samples: &[&Sample], packets: &[Packet], header: usize, less: usize) {
    for (n, (sample, packet)) in samples.iter().zip(packets).enumerate() {
        let time = seconds(sample.pts);
        assert!((time - packet.time).abs() < 0.0011, "{what}, sample {n}: at {time}, not {}", packet.time);
        let (size, expected) = (sample.data.len(), packet.size - less);
        let with_header = sample.keyframe && size == expected + header;
        assert!(size == expected || with_header, "{what}, sample {n} at {time}: {size}, not {expected}");
        assert_eq!(sample.keyframe, packet.keyframe, "{what}, sample {n} at {time}");
    }
    assert_eq!(samples.len(), packets.len(), "{what}");
}

/// The last keyframe at or before a time.
pub fn keyframe_before(packets: &[Packet], time: f64) -> f64 {
    let keys = packets.iter().filter(|p| p.keyframe && p.time <= time + 0.000_501).map(|p| p.time);
    keys.fold(packets[0].time, f64::max)
}

/// Seeks everywhere, in a file and with what it takes for an index, and compares what comes with
/// what ffprobe found from there on; times are kept to within `off`.
pub fn seeks(name: &str, server: &Arc<Server>, off: f64) {
    let mut demuxer = open_with(server, name, kind(name), Options::default()).unwrap();
    let info = demuxer.info().clone();
    let (video, audio) = (videos(&info)[0].0, audios(&info)[0].0);
    let (pictures, sounds) = (from_zero(name, 0), from_zero(name, 1));
    // The last but one is past what the clock of an MPEG stream counts to.
    for to in [2.6, 0.0, 1.4, 0.5005, 0.6, 2.99, 10.0, 10_000.0, 216_000.0, 0.2] {
        let landed = seconds(demuxer.seek(ticks(to)).unwrap());
        let key = keyframe_before(&pictures, to);
        assert!((landed - key).abs() < off, "{name}, to {to}: landed at {landed}, not {key}");
        let samples = all(&mut *demuxer);
        let from = pictures.iter().position(|p| p.time == key).unwrap();
        let expected: Vec<Packet> = pictures[from..].iter().copied().filter(|p| p.time >= key).collect();
        let got = of(&samples, video);
        assert_eq!(got.len(), expected.len(), "{name}, to {to}");
        assert!((seconds(got[0].pts) - key).abs() < off && got[0].keyframe && got[0].discontinuity);
        let first = of(&samples, audio)[0];
        assert!(first.discontinuity);
        let gap = seconds(first.pts) - key;
        assert!((-0.033..0.044).contains(&gap), "{name}, to {to}: the sound starts {gap} after");
        let last = sounds.last().unwrap().time;
        assert!((seconds(of(&samples, audio).last().unwrap().pts) - last).abs() < off);
    }
}

/// A connection that breaks here and there changes nothing of what is read; a server that
/// doesn't answer says so, and reading goes on once it does.
pub fn broken(name: &str) {
    broken_among(name, &|| serving(name));
}

/// The same of what `serve` makes a server of.
pub fn broken_among(name: &str, serve: &dyn Fn() -> Arc<Server>) {
    let whole = all(&mut *open_with(&serve(), name, kind(name), Options::default()).unwrap());
    for each in [1u64, 100, 3_000, 12_345] {
        let server = serve();
        server.breaks.lock().unwrap().extend(std::iter::repeat_n(each.max(700), 200));
        let mut demuxer = open_with(&server, name, kind(name), Options::default()).unwrap();
        let refused = name.replace("index.m3u8", if name.contains("mp4") { "1.m4s" } else { "1.ts" });
        // Refused at first, and then every other time it is asked for the rest.
        let refusals = [0, 0, 503].into_iter().cycle().take(9).chain([200, 0].into_iter().cycle().take(40));
        server.refusals.lock().unwrap().insert(refused, refusals.collect());
        let mut samples = Vec::new();
        let mut errors = 0;
        loop {
            match demuxer.next() {
                Ok(Some(sample)) => samples.push(sample),
                Ok(None) => break,
                Err(Error::Network(_) | Error::Status(503)) => errors += 1,
                Err(e) => panic!("{e}"),
            }
            assert!(errors < 100);
        }
        // A segment that isn't made yet is waited for.
        let expected = if kind(name) == Kind::Hls { 6 } else { 9 };
        assert!(errors >= expected || each > 10_000, "{errors}");
        assert!(samples == whole, "{} of {}", samples.len(), whole.len());
    }
}

/// Every track read by itself is what it is when others are read with it, and as long as ffprobe
/// says.
pub fn alone(name: &str) {
    let info = play(name).info().clone();
    let read = |video: Option<u32>, audio: Option<u32>| {
        let mut demuxer = play(name);
        demuxer.select(video, audio);
        all(&mut *demuxer)
    };
    let (video, audio) = (videos(&info).first().map(|v| v.0), audios(&info).first().map(|a| a.0));
    for (id, _) in videos(&info) {
        let both = read(Some(id), audio);
        assert!(read(Some(id), None).iter().eq(of(&both, id)), "{name}, video {id}");
    }
    for (id, track) in audios(&info) {
        let samples = read(None, Some(id));
        assert!(samples.iter().eq(of(&read(video, Some(id)), id)), "{name}, audio {id}");
        let end = samples.last().map_or(0, |s| s.pts + s.duration.unwrap_or(0));
        let whole = info.duration.unwrap_or(end);
        // Of a stream that doesn't say, to within its last packet.
        assert!(
            (end - whole).abs() < SECOND * 2 / 5,
            "{name}, {:?}: {} of {}",
            track.codec,
            seconds(end),
            seconds(whole)
        );
    }
    // After a jump too, to the end.
    let tracks = videos(&info).into_iter().map(|v| (Some(v.0), None));
    for (video, audio) in tracks.chain(audios(&info).into_iter().map(|a| (None, Some(a.0)))) {
        let whole = read(video, audio);
        let to = whole[whole.len() / 2].pts;
        let mut demuxer = play(name);
        demuxer.select(video, audio);
        demuxer.seek(to).unwrap();
        let rest = all(&mut *demuxer);
        let first = rest.first().unwrap().pts;
        assert!(first <= to + SECOND / 1000, "{name}, {video:?} {audio:?}: {} for {}", seconds(first), seconds(to));
        let Some(place) = whole.iter().position(|s| s.pts == first) else {
            // Plain numbers may be cut elsewhere, but are the same ones.
            let numbers = |samples: &[Sample]| samples.iter().flat_map(|s| s.data.clone()).collect::<Vec<u8>>();
            assert!(numbers(&whole).ends_with(&numbers(&rest)), "{name}, {video:?} {audio:?}");
            continue;
        };
        // Pictures shown before the keyframe they come after lean on others before it.
        let expected = whole[place..].iter().filter(|s| s.pts >= first);
        assert!(rest.iter().map(|s| &s.data).eq(expected.map(|s| &s.data)), "{name}, {video:?} {audio:?}");
    }
}

/// Whether what every sound of a file decodes to, less what isn't to be heard, lasts exactly
/// `length`.
pub fn exact(name: &str, length: f64) {
    let info = play(name).info().clone();
    for (id, a) in audios(&info) {
        let mut demuxer = play(name);
        demuxer.select(None, Some(id));
        let samples = all(&mut *demuxer);
        let frames = |time: Ticks| (time as f64 * f64::from(a.sample_rate) / SECOND as f64).round() as i64;
        let heard: i64 = samples.iter().map(|s| frames(s.duration.unwrap()) - i64::from(s.trim.0)).sum();
        let expected = (length * f64::from(a.sample_rate)).round() as i64;
        // FFmpeg's MP2 encoder leaves the last samples in.
        let off = if a.codec == AudioCodec::Mp2 { 100 } else { 0 };
        assert!((heard - expected).abs() <= off, "{name} {:?}: {heard}, not {expected}", a.codec);
    }
}

/// One access unit, or several, or a part of one, for [`mux`].
pub struct Unit {
    pub pid: u16,
    pub times: Option<(i64, i64)>,
    pub data: Vec<u8>,
    /// The extension of its stream number: which of the streams on one PID it is of.
    pub part: Option<u8>,
}

/// The checksum of MPEG-2's tables, and of Dolby Vision's metadata.
pub fn crc32(data: &[u8]) -> u32 {
    data.iter().fold(u32::MAX, |crc, byte| {
        (0..8).fold(crc ^ u32::from(*byte) << 24, |crc, _| crc << 1 ^ if crc >> 31 == 1 { 0x04C1_1DB7 } else { 0 })
    })
}

/// A table of an MPEG-TS: its kind, and the number of what it is about.
pub fn table(kind: u8, number: u8, body: &[u8]) -> Vec<u8> {
    let size = body.len() + 9;
    let mut table = vec![kind, 0xB0 | (size >> 8) as u8, size as u8, 0, number, 0xC1, 0, 0];
    table.extend_from_slice(body);
    table.extend_from_slice(&crc32(&table).to_be_bytes());
    table
}

/// What the table of a program with these streams says.
pub fn program(streams: &[(u8, u16, &[u8])]) -> Vec<u8> {
    let mut program = vec![0xE1, 0, 0xF0, 0];
    for (kind, pid, about) in streams {
        program.extend([*kind, 0xE0 | (pid >> 8) as u8, *pid as u8, 0xF0, about.len() as u8]);
        program.extend_from_slice(about);
    }
    program
}

/// What a packetized elementary stream's packet has before its data, without a length.
fn pes(code: u8, times: Option<(i64, i64)>) -> Vec<u8> {
    let mut pes = vec![0, 0, 1, code, 0, 0, 0x80];
    match times {
        Some((pts, dts)) => {
            pes.extend([0xC0, 10]);
            for (mark, time) in [(0x31, pts), (0x11, dts)] {
                pes.push(mark | (time >> 29 & 14) as u8);
                pes.extend([(time >> 22) as u8, (time >> 14) as u8 | 1, (time >> 7) as u8, (time << 1) as u8 | 1]);
            }
        }
        None => pes.extend([0, 0]),
    }
    pes
}

/// Puts units into MPEG-TS packets, with a program of `streams`: each one's type, PID and
/// descriptors.
pub fn mux(streams: &[(u8, u16, &[u8])], units: &[Unit]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut counters = HashMap::new();
    let mut packets = |out: &mut Vec<u8>, pid: u16, data: &[u8]| {
        for (n, part) in data.chunks(184).enumerate() {
            let counter: &mut u8 = counters.entry(pid).or_default();
            let start = if n == 0 { 0x40 } else { 0 };
            let stuffing = 184 - part.len();
            out.extend([0x47, start | (pid >> 8) as u8, pid as u8, if stuffing > 0 { 0x30 } else { 0x10 } | *counter]);
            *counter = (*counter + 1) & 15;
            if stuffing > 0 {
                out.push(stuffing as u8 - 1);
                out.extend((1..stuffing).map(|n| if n == 1 { 0 } else { 0xFF }));
            }
            out.extend_from_slice(part);
        }
    };
    packets(&mut out, 0, &[&[0][..], &table(0, 1, &[0, 1, 0xF0, 0])].concat());
    packets(&mut out, 0x1000, &[&[0][..], &table(2, 1, &program(streams))].concat());
    for unit in units {
        let mut pes = pes(0xE0, unit.times);
        if let Some(part) = unit.part {
            pes[7] |= 1;
            pes[8] += 3;
            pes.extend([0x0F, 0x81, part]);
        }
        pes.extend_from_slice(&unit.data);
        packets(&mut out, unit.pid, &pes);
    }
    out
}

/// Adds to every time in an MPEG-TS, whose clock wraps after 33 bits.
pub fn shifted(data: &[u8], by: i64) -> Vec<u8> {
    let mut data = data.to_vec();
    for packet in data.as_chunks_mut::<188>().0 {
        let from = if packet[3] & 0x20 != 0 { 5 + usize::from(packet[4]) } else { 4 };
        if packet[1] & 0x40 == 0 || from + 19 > 188 || packet[from..from + 3] != [0, 0, 1] {
            continue;
        }
        shift(&mut packet[from..], by);
    }
    data
}

/// Adds to the times that a packetized elementary stream's packet says.
fn shift(pes: &mut [u8], by: i64) {
    let flags = pes[7];
    for (flag, at) in [(0x80, 9), (0x40, 14)] {
        if flags & flag != 0 {
            let b = &mut pes[at..at + 5];
            let time = i64::from(b[0] >> 1 & 7) << 30
                | i64::from(b[1]) << 22
                | i64::from(b[2] >> 1) << 15
                | i64::from(b[3]) << 7
                | i64::from(b[4] >> 1);
            let time = (time + by).rem_euclid(1 << 33);
            b[0] = b[0] & 0xF1 | (time >> 29 & 14) as u8;
            (b[1], b[2]) = ((time >> 22) as u8, (time >> 14) as u8 | 1);
            (b[3], b[4]) = ((time >> 7) as u8, (time << 1) as u8 | 1);
        }
    }
}

/// What a box holds instead, by its name and what it holds.
type Other<'a> = &'a dyn Fn(&[u8; 4], &[u8]) -> Option<Vec<u8>>;

/// An MP4 with the insides of some of its boxes made over.
pub fn made_over(data: &[u8], other: Other) -> Vec<u8> {
    let (mut out, mut at) = (Vec::new(), 0);
    while at + 8 <= data.len() {
        let size = u32::from_be_bytes(data[at..at + 4].try_into().unwrap()) as usize;
        let (name, body) = (data[at + 4..at + 8].try_into().unwrap(), &data[at + 8..at + size]);
        let holds = [b"moov", b"trak", b"mdia", b"minf", b"stbl", b"moof", b"traf"].contains(&name);
        let inside = other(name, body).unwrap_or_else(|| if holds { made_over(body, other) } else { body.to_vec() });
        out.extend_from_slice(&(inside.len() as u32 + 8).to_be_bytes());
        out.extend_from_slice(name);
        out.extend(inside);
        at += size;
    }
    out
}

pub fn words(words: impl IntoIterator<Item = u32>) -> Vec<u8> {
    words.into_iter().flat_map(u32::to_be_bytes).collect()
}

/// An EBML element, its size written in four bytes.
pub fn element(id: u32, body: &[u8]) -> Vec<u8> {
    let id = id.to_be_bytes();
    let size = (body.len() as u32 | 0x1000_0000).to_be_bytes();
    [&id[id.iter().position(|b| *b != 0).unwrap()..], &size, body].concat()
}

/// A Matroska file: its tracks' entries (without their numbers, which count from 1) and its
/// clusters, each with its time in milliseconds and its blocks.
pub fn matroska(tracks: &[Vec<Vec<u8>>], clusters: &[(u64, Vec<Vec<u8>>)]) -> Vec<u8> {
    matroska_with_cues(tracks, &[], clusters)
}

/// The same, with cues before the clusters: each one's time, and which cluster it is in.
pub fn matroska_with_cues(tracks: &[Vec<Vec<u8>>], cues: &[(u64, usize)], clusters: &[(u64, Vec<Vec<u8>>)]) -> Vec<u8> {
    let entry = |(n, about): (usize, &Vec<Vec<u8>>)| {
        let number = [element(0xD7, &[n as u8 + 1]), element(0x73C5, &[n as u8 + 1])].concat();
        element(0xAE, &[number, about.concat()].concat())
    };
    let cluster = |(time, blocks): &(u64, Vec<Vec<u8>>)| {
        element(0x1F43_B675, &[element(0xE7, &time.to_be_bytes()), blocks.concat()].concat())
    };
    let head = [
        element(0x1549_A966, &element(0x2A_D7B1, &1_000_000u32.to_be_bytes())),
        element(0x1654_AE6B, &tracks.iter().enumerate().map(entry).collect::<Vec<_>>().concat()),
    ];
    let clusters: Vec<Vec<u8>> = clusters.iter().map(cluster).collect();
    let cues = |first: usize| {
        let point = |(time, n): &(u64, usize)| {
            let at = (first + clusters[..*n].iter().map(Vec::len).sum::<usize>()) as u64;
            let place = [element(0xF7, &[1]), element(0xF1, &at.to_be_bytes())].concat();
            element(0xBB, &[element(0xB3, &time.to_be_bytes()), element(0xB7, &place)].concat())
        };
        let points = cues.iter().map(point).collect::<Vec<_>>().concat();
        if cues.is_empty() { points } else { element(0x1C53_BB6B, &points) }
    };
    let first = head.concat().len() + cues(0).len();
    let segment = [head.concat(), cues(first), clusters.concat()];
    [element(0x1A45_DFA3, &element(0x4282, b"matroska")), element(0x1853_8067, &segment.concat())].concat()
}

/// The inside of a block: its track, its time from its cluster's, its flags and what it holds.
pub fn block(track: u8, time: i16, flags: u8, data: &[u8]) -> Vec<u8> {
    [&[0x80 | track][..], &time.to_be_bytes(), &[flags], data].concat()
}

/// The NAL units of a sample, without their start codes.
pub fn nals(sample: &[u8]) -> Vec<&[u8]> {
    let starts: Vec<usize> = (0..sample.len().saturating_sub(2)).filter(|n| sample[*n..*n + 3] == [0, 0, 1]).collect();
    let ends = starts[1..].iter().map(|n| if sample[n - 1] == 0 { n - 1 } else { *n }).chain([sample.len()]);
    starts.iter().zip(ends).map(|(from, to)| &sample[from + 3..to]).collect()
}

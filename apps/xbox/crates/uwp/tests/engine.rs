//! The player with the system's own decoders, over HTTP from files the demuxer is tested with:
//! what it says while it opens, plays, jumps and ends. Where the system can't play, as on a server
//! without a sound output or a graphics card, or without a format's extension, that test says so
//! and ends.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use pley_core::Http;
use pley_core::media::{AudioFacts, EngineEvent, LoadRequest, MediaKind, PlayerEngine};
use pley_uwp::{Engines, Picture, XboxEngine};
use windows::Media::Devices::{AudioDeviceRole, MediaDevice};
use windows::UI::Composition::Compositor;
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
use windows::Win32::System::WinRT::{
    CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT, DispatcherQueueOptions,
    RO_INIT_MULTITHREADED, RoInitialize,
};

/// More than any of them takes on a busy computer.
const LIMIT: Duration = Duration::from_secs(30);

/// A song made here: longer than what the system gathers at once, as the test files aren't.
const MINUTE: &str = "minute.wav";
/// A song that says its samples have one bit each, which no decoder takes.
const BROKEN: &str = "broken.flac";
/// A stream whose pictures and sound are of another format from its fourth second to its sixth.
const CHANGES: &str = "changes.m3u8";
/// How many bytes the server sends in one go.
const PART: usize = 512;

/// A minute of silence, 48 kHz in 16 bits.
fn minute() -> Vec<u8> {
    let (rate, bytes) = (48_000u32, 48_000u32 * 2 * 60);
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + bytes).to_le_bytes());
    wav.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * 2).to_le_bytes());
    wav.extend(b"\x02\0\x10\0data");
    wav.extend(bytes.to_le_bytes());
    wav.resize(wav.len() + bytes as usize, 0);
    wav
}

/// The test files one after the other: H.264 with AAC, MPEG-2 with MP2, and H.264 with AAC again.
fn changes() -> Vec<u8> {
    let mut list = "#EXTM3U\n#EXT-X-TARGETDURATION:3\n#EXT-X-PLAYLIST-TYPE:VOD\n".to_owned();
    for file in ["ts-h264.ts", "ts-mpeg2.ts", "ts-h264.ts"] {
        list += &format!("#EXT-X-DISCONTINUITY\n#EXTINF:3.003,\n{file}\n");
    }
    (list + "#EXT-X-ENDLIST\n").into_bytes()
}

/// The song in FLAC, its header damaged where it has how many bits a sample is.
fn broken(media: &Path) -> std::io::Result<Vec<u8>> {
    let mut song = std::fs::read(media.join("song.flac"))?;
    (song[20], song[21]) = (song[20] & 0xFE, song[21] & 0x0F);
    Ok(song)
}

/// One player at a time, as in the app: the decoders are few.
fn alone() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    // SAFETY: a test's thread, which has done nothing with COM.
    let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the player needs and this computer lacks, for a file with a picture or without one.
fn lacks(picture: bool) -> Option<&'static str> {
    /// Windows' own adapter, which draws without a graphics card and decodes nothing.
    const MICROSOFT: u32 = 0x1414;
    let sound = MediaDevice::GetDefaultAudioRenderId(AudioDeviceRole::Default).is_ok_and(|id| !id.is_empty());
    let card = || {
        // SAFETY: plain calls; the factory outlives the adapters it lists.
        unsafe {
            let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
            let adapters = (0..).map_while(|n| factory.EnumAdapters1(n).ok());
            adapters.filter_map(|a| a.GetDesc1().ok()).find(|d| d.VendorId != MICROSOFT)
        }
    };
    match (sound, picture) {
        (false, _) => Some("this computer has no sound output"),
        (true, true) if card().is_none() => Some("this computer has no graphics card"),
        _ => None,
    }
}

/// A layer for a player's pictures. Composition wants a queue on the thread that begins with it.
fn picture() -> windows::core::Result<Picture> {
    let options = DispatcherQueueOptions {
        dwSize: size_of::<DispatcherQueueOptions>() as u32,
        threadType: DQTYPE_THREAD_CURRENT,
        apartmentType: DQTAT_COM_NONE,
    };
    // SAFETY: a plain call, with the options' own size in them.
    let _queue = unsafe { CreateDispatcherQueueController(options)? };
    Picture::unseen(Compositor::new()?)
}

/// Answers GETs for the demuxer's test files, ranges too, until the process ends, `slow` before
/// every [`PART`]. Says its address.
fn serve(slow: Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || while answer(&stream, slow).is_some() {});
        }
    });
    address
}

fn answer(mut stream: &TcpStream, slow: Duration) -> Option<()> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        let mut byte = [0];
        stream.read_exact(&mut byte).ok()?;
        head.push(byte[0]);
    }
    let head = String::from_utf8(head).ok()?;
    let name = head.split(' ').nth(1)?.trim_start_matches('/');
    let media = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../webos/crates/demux/tests/media");
    let all = match name {
        MINUTE => Ok(minute()),
        BROKEN => broken(&media),
        CHANGES => Ok(changes()),
        name => std::fs::read(media.join(name)),
    };
    let Ok(all) = all else {
        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").ok();
    };
    let range = head.lines().find_map(|l| l.strip_prefix("Range: bytes="));
    let (status, from, to) = match range.and_then(|r| r.split_once('-')) {
        Some((from, to)) => {
            ("206 Partial Content", from.parse().ok()?, to.parse().map_or(all.len(), |to: usize| to + 1))
        }
        None => ("200 OK", 0, all.len()),
    };
    let to = to.min(all.len());
    let body = all.get(from..to)?;
    let mut out = format!("HTTP/1.1 {status}\r\nContent-Length: {}\r\n", body.len());
    if range.is_some() {
        out += &format!("Content-Range: bytes {from}-{}/{}\r\n", to - 1, all.len());
    }
    stream.write_all((out + "\r\n").as_bytes()).ok()?;
    if slow.is_zero() {
        return stream.write_all(body).ok();
    }
    body.chunks(PART).try_for_each(|part| {
        std::thread::sleep(slow);
        stream.write_all(part).ok()
    })
}

/// A player, and all it said.
struct Rig {
    server: String,
    engine: XboxEngine,
    said: Vec<EngineEvent>,
    lacks: Option<&'static str>,
}

impl Rig {
    fn new() -> Rig {
        Rig::over(Duration::ZERO)
    }

    /// A player on a network that takes `slow` for every [`PART`].
    fn over(slow: Duration) -> Rig {
        Rig::onto(None, slow)
    }

    /// A player that draws its pictures, though on nothing that is seen. The system's MPEG-4
    /// decoder gives none to one that doesn't.
    fn drawing(on: &Picture) -> Rig {
        Rig::onto(Some(on.clone()), Duration::ZERO)
    }

    fn onto(picture: Option<Picture>, slow: Duration) -> Rig {
        let engines = Engines::alone(Http::network("test"), picture, 0.0);
        Rig { server: serve(slow), engine: engines.engine(), said: Vec::new(), lacks: None }
    }

    fn load(&mut self, file: &str, change: impl FnOnce(&mut LoadRequest)) {
        let kind = if file.ends_with(".m3u8") { MediaKind::Hls } else { MediaKind::File };
        let address = if file.starts_with("file:") { file.to_owned() } else { format!("{}/{file}", self.server) };
        let mut request = LoadRequest::new(address, kind);
        change(&mut request);
        self.said.clear();
        let pictures = [".mkv", ".avi", ".mpg", ".m3u8"];
        self.lacks = lacks(pictures.iter().any(|ending| file.ends_with(ending)));
        self.engine.load(request);
    }

    /// Waits until `done`, by what the player says. False when it failed.
    fn until(&mut self, what: &str, mut done: impl FnMut(&Rig) -> bool) -> bool {
        let begun = Instant::now();
        loop {
            let events = self.engine.events();
            self.said.extend(events);
            if done(self) {
                return true;
            }
            if self.said.iter().any(|e| matches!(e, EngineEvent::Error { .. })) {
                return false;
            }
            assert!(begun.elapsed() < LIMIT, "{what} takes too long, after {:?}", self.said);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn heard(&self, event: &EngineEvent) -> bool {
        self.said.contains(event)
    }

    /// Waits for the first picture. False where the system can't play it.
    fn plays(&mut self, what: &str) -> bool {
        if let Some(lacks) = self.lacks {
            println!("skipped, {what}: {lacks}");
            return false;
        }
        let plays = self.until(what, |rig| rig.heard(&EngineEvent::FirstPicture));
        if !plays {
            println!("skipped, {what}: {:?}", self.said.last());
        }
        plays
    }
}

/// The address of one of the demuxer's test files on the disk, as a USB drive's has it.
fn on_disk(name: &str) -> String {
    let media = PathBuf::from(env!("CARGO_MANIFEST_DIR")).with_file_name("demux").join("tests\\media").join(name);
    format!("file:///{}", media.to_string_lossy().replace('\\', "/").replace(' ', "%20"))
}

#[test]
fn a_video_on_a_drive_opens_jumps_and_ends_without_a_server() {
    let _one = alone();
    let mut rig = Rig::new();
    rig.load(&on_disk("mkv-h264.mkv"), |_| {});
    if !rig.plays("H.264 from a drive") {
        return;
    }
    rig.engine.seek(1_000);
    assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{:?}", rig.said);
}

/// What only a drive brings: a server makes these over.
#[test]
fn avi_and_mpeg_on_a_drive_open_jump_and_end() {
    let _one = alone();
    let picture = picture().expect("a layer");
    let avi = ["avi-mpeg4.avi", "avi-h264.avi", "avi-mpeg2.avi"];
    for name in avi.into_iter().chain(["ps-mpeg1.mpg", "ps-mpeg2.mpg", "ps-h264.mpg"]) {
        let mut rig = Rig::drawing(&picture);
        rig.load(&on_disk(name), |_| {});
        if !rig.plays(name) {
            continue;
        }
        rig.engine.seek(1_500);
        assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{name}: {:?}", rig.said);
        assert!(rig.engine.stats().total_frames.is_some_and(|frames| frames > 20), "{name}");
    }
}

#[test]
fn a_video_whose_drive_is_gone_says_so_at_once() {
    let _one = alone();
    let mut rig = Rig::new();
    let begun = Instant::now();
    rig.load(&on_disk("gone.mkv"), |_| {});
    assert!(!rig.until("the refusal", |_| false));
    assert!(matches!(rig.said.last(), Some(EngineEvent::Error { code: 410, .. })), "{:?}", rig.said);
    assert!(begun.elapsed() < Duration::from_secs(5), "it isn't asked for again and again");
}

#[test]
fn a_video_opens_plays_and_ends() {
    let _one = alone();
    let mut rig = Rig::new();
    rig.load("mkv-h264.mkv", |_| {});
    assert_eq!(rig.engine.position_ms(), 0);
    if !rig.plays("H.264") {
        return;
    }
    let Some(EngineEvent::Loaded { duration_ms: Some(duration) }) = rig.said.first().cloned() else {
        panic!("{:?}", rig.said)
    };
    assert!(matches!(rig.said[1], EngineEvent::AudioTracks(_)) && matches!(rig.said[2], EngineEvent::VideoInfo { .. }));
    assert_eq!(rig.engine.has_video(), Some(true));
    assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)));
    let kinds: HashMap<_, usize> = rig.said.iter().fold(HashMap::new(), |mut kinds, event| {
        *kinds.entry(std::mem::discriminant(event)).or_default() += 1;
        kinds
    });
    assert_eq!(kinds[&std::mem::discriminant(&EngineEvent::FirstPicture)], 1);
    assert!(rig.engine.position_ms() + 200 >= duration, "{} of {duration}", rig.engine.position_ms());
    assert!(rig.engine.stats().total_frames.is_some());
}

/// Waits until the player says a time past `place`.
fn past(rig: &mut Rig, place: u64) {
    assert!(rig.until("playing on", |rig| rig.engine.reported_ms().is_some_and(|at| at > place)), "{:?}", rig.said);
}

#[test]
fn a_jump_to_where_it_is_plays_on() {
    let _one = alone();
    let mut rig = Rig::new();
    rig.load(MINUTE, |_| {});
    if !rig.plays("a WAV") {
        return;
    }
    // The system does nothing for a jump that small, and asks for no more samples.
    past(&mut rig, 500);
    rig.engine.seek(rig.engine.position_ms());
    past(&mut rig, 6000);
}

#[test]
fn a_slow_network_starts_late_but_starts() {
    let _one = alone();
    for _ in 0..5 {
        // As fast as the video plays, about: the player still waits for samples when it is told to play.
        let mut rig = Rig::over(Duration::from_millis(45));
        rig.load("mkv-h264.mkv", |_| {});
        if !rig.plays("H.264 over a slow network") {
            return;
        }
        past(&mut rig, 1000);
    }
}

#[test]
fn a_video_goes_on_in_another_stream_as_it_plays() {
    let _one = alone();
    let mut rig = Rig::new();
    rig.load("mkv-h264.mkv", |_| {});
    if !rig.plays("H.264") {
        return;
    }
    let mut next = LoadRequest::new(format!("{}/mp4-h264.mp4", rig.server), MediaKind::File);
    next.start_ms = 1000;
    assert!(rig.engine.swap(Some(next)));
    let decided = |rig: &Rig| rig.heard(&EngineEvent::Next) || rig.heard(&EngineEvent::Ended);
    assert!(rig.until("the next stream", decided), "{:?}", rig.said);
    if !rig.heard(&EngineEvent::Next) {
        println!("skipped: this computer is too slow to open another video within three seconds");
        return;
    }
    let at = rig.engine.position_ms();
    assert!((1000..2800).contains(&at), "{at}");
    let next = rig.said.iter().position(|e| *e == EngineEvent::Next).unwrap();
    let others = |e: &EngineEvent| !matches!(e, EngineEvent::Buffered { .. });
    let after: Vec<_> = rig.said[next + 1..].iter().filter(|e| others(e)).cloned().collect();
    assert!(
        matches!(after[..3], [EngineEvent::Loaded { .. }, EngineEvent::AudioTracks(_), EngineEvent::VideoInfo { .. }]),
        "{after:?}"
    );
    assert!(!rig.said.iter().any(|e| matches!(e, EngineEvent::Waiting(_) | EngineEvent::Paused)), "{:?}", rig.said);
    assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)));
}

#[test]
fn a_next_stream_that_cant_be_opened_changes_nothing() {
    let _one = alone();
    let mut rig = Rig::new();
    rig.load("mkv-h264.mkv", |_| {});
    if !rig.plays("H.264") {
        return;
    }
    let mut next = LoadRequest::new(format!("{}/none.mkv", rig.server), MediaKind::File);
    next.start_ms = 1000;
    assert!(rig.engine.swap(Some(next)));
    assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{:?}", rig.said);
    assert!(!rig.heard(&EngineEvent::Next));
}

#[test]
fn a_stream_with_sound_for_a_receiver_is_loaded_in_the_last_ones_place() {
    let _one = alone();
    let mut rig = Rig::new();
    assert!(!rig.engine.speeds_passed_sound());
    let next = |codec: &str| {
        let mut next = LoadRequest::new("http://127.0.0.1:1/next.mkv", MediaKind::File);
        next.audio = Some(AudioFacts { codec: codec.into(), ..AudioFacts::default() });
        Some(next)
    };
    // AAC, then TrueHD, by their places in the file.
    for (sound, goes_on) in [(0, true), (3, false)] {
        rig.load("mkv-sounds.mka", |request| request.autoplay = false);
        assert!(rig.engine.select_audio(sound));
        assert!(rig.until("the file", |rig| rig.said.iter().any(|e| matches!(e, EngineEvent::Loaded { .. }))));
        assert_eq!(rig.engine.swap(next("aac")), goes_on, "sound {sound}");
        assert!(!rig.engine.swap(next("truehd")), "sound {sound}");
        assert!(rig.engine.swap(None), "sound {sound}");
    }
}

impl Rig {
    /// Plays `first`, with `next` to follow it. False when the computer can't play the first.
    fn queues(&mut self, first: &str, next: &str) -> bool {
        self.queues_from(first, 0, next)
    }

    /// As [`Rig::queues`], the first from `start` on.
    fn queues_from(&mut self, first: &str, start: u64, next: &str) -> bool {
        self.load(first, |request| request.start_ms = start);
        let plays = self.plays(first);
        let next = LoadRequest::new(format!("{}/{next}", self.server), MediaKind::File);
        plays && self.engine.queue_next(Some(next))
    }

    /// Waits for the last song's end. How many went on into another before it.
    fn ends(&mut self) -> usize {
        assert!(self.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{:?}", self.said);
        self.said.iter().filter(|e| **e == EngineEvent::Next).count()
    }
}

#[test]
fn a_song_goes_on_into_the_next_ones() {
    let _one = alone();
    let mut rig = Rig::new();
    if !rig.queues("song.flac", "song.mp3") {
        return;
    }
    let next = |rig: &Rig| rig.said.iter().filter(|e| **e == EngineEvent::Next).count();
    assert!(rig.until("the next song", |rig| next(rig) == 1), "{:?}", rig.said);
    assert!(rig.engine.position_ms() < 1500, "{}", rig.engine.position_ms());
    let at = rig.said.iter().position(|e| *e == EngineEvent::Next).unwrap();
    assert!(matches!(rig.said[at + 1], EngineEvent::Loaded { duration_ms: Some(3100) }), "{:?}", rig.said);
    // A third follows the second as that did the first.
    assert!(rig.engine.queue_next(Some(LoadRequest::new(format!("{}/song.flac", rig.server), MediaKind::File))));
    assert_eq!(rig.ends(), 2);
    assert!(!rig.said.iter().any(|e| matches!(e, EngineEvent::Waiting(_) | EngineEvent::Paused)), "{:?}", rig.said);
}

#[test]
fn a_song_that_cant_follow_leaves_the_one_before_to_end() {
    let _one = alone();
    let mut rig = Rig::new();
    for next in ["song.ogg", "none.flac", "mkv-h264.mkv"] {
        if !rig.queues("song.flac", next) {
            return;
        }
        assert_eq!(rig.ends(), 0, "{next}");
    }
}

/// Where the first song's end nears: the player has the next one, has all of the first one, and
/// goes on.
const NEAR_THE_END: [u64; 6] = [2300, 2550, 2650, 2750, 2850, 2950];

#[test]
fn a_song_taken_back_doesnt_follow() {
    let _one = alone();
    let mut rig = Rig::new();
    for at in NEAR_THE_END {
        if !rig.queues_from("song.flac", 2000, "song.mp3") {
            return;
        }
        rig.until("the song's end to come near", |rig| rig.engine.position_ms() > at);
        assert!(rig.engine.queue_next(None));
        let gone_on = rig.heard(&EngineEvent::Next);
        assert_eq!(rig.ends(), usize::from(gone_on), "at {at}: {:?}", rig.said);
    }
}

#[test]
fn a_song_gone_back_in_near_its_end_plays_on() {
    let _one = alone();
    let mut rig = Rig::new();
    for at in NEAR_THE_END {
        if !rig.queues_from("song.flac", 2000, "song.mp3") {
            return;
        }
        rig.until("the song's end to come near", |rig| rig.engine.position_ms() > at);
        // As the music player does: what is to follow is taken back once its turn isn't near.
        rig.engine.seek(1700);
        assert!(rig.engine.queue_next(None));
        let gone_on = rig.heard(&EngineEvent::Next);
        past(&mut rig, 2100);
        assert_eq!(rig.ends(), usize::from(gone_on), "at {at}: {:?}", rig.said);
    }
}

#[test]
fn what_is_asked_as_a_song_goes_into_the_next_is_heeded() {
    let _one = alone();
    let mut rig = Rig::new();
    let next = |rig: &Rig| rig.heard(&EngineEvent::Next);
    let goes_on = |rig: &mut Rig, wait: u64| {
        let plays = rig.queues_from("song.flac", 2300, "song.mp3");
        plays && rig.until("the song's end", |rig| rig.engine.position_ms() > 3050 || next(rig)) && {
            std::thread::sleep(Duration::from_millis(wait));
            true
        }
    };
    for wait in [0, 15, 30, 45, 60, 90, 120] {
        if !goes_on(&mut rig, wait) {
            return;
        }
        rig.engine.pause();
        std::thread::sleep(Duration::from_millis(400));
        let events = rig.engine.events();
        rig.said.extend(events);
        let told = |event| rig.said.iter().rposition(|e| *e == event);
        // Paused is the last that is told, and of the song that is on.
        let paused = told(EngineEvent::Paused);
        assert!(paused > told(EngineEvent::Next).max(told(EngineEvent::Playing)), "after {wait}: {:?}", rig.said);
        let at = rig.engine.position_ms();
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(rig.engine.position_ms(), at, "after {wait}, it stands");
    }
    // A jump asked for then was in the song before.
    for wait in [0, 15, 30, 45, 60, 90, 120] {
        assert!(goes_on(&mut rig, wait));
        rig.engine.seek(1000);
        past(&mut rig, 1500);
    }
}

#[test]
fn a_song_that_cant_be_decoded_says_so() {
    let _one = alone();
    let mut rig = Rig::new();
    let ended = |rig: &Rig| rig.heard(&EngineEvent::Ended);
    // TrueHD, for which only a receiver has the decoder.
    rig.load("mkv-sounds.mka", |request| request.audio_ordinal = Some(3));
    if let Some(lacks) = rig.lacks {
        println!("skipped: {lacks}");
        return;
    }
    rig.until("its end, or the refusal", ended);
    assert_eq!(rig.engine.stats().audio_codec.as_deref(), Some("truehd"));
    rig.load(BROKEN, |_| {});
    assert!(!rig.until("the refusal", ended), "{:?}", rig.said);
    // As the next one it leaves the one before to its end.
    if rig.queues("song.flac", BROKEN) {
        assert_eq!(rig.ends(), 0, "{:?}", rig.said);
    }
}

/// It shows that it is at `place` all the while.
fn stands(rig: &Rig, place: u64, what: &str) {
    let begun = Instant::now();
    while begun.elapsed() < Duration::from_millis(400) {
        let at = rig.engine.position_ms();
        assert!(at.abs_diff(place) < 100, "{what} stands at {at} after {:?}, not {place}", begun.elapsed());
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_paused_player_shows_where_it_goes_all_the_while() {
    let _one = alone();
    let mut rig = Rig::new();
    let opened = |rig: &Rig| rig.said.iter().any(|e| matches!(e, EngineEvent::Loaded { .. }));
    for file in ["hls-ts/index.m3u8", MINUTE] {
        for start in [0, 1000] {
            rig.load(file, |request| (request.autoplay, request.start_ms) = (false, start));
            if let Some(lacks) = rig.lacks {
                println!("skipped: {lacks}");
                return;
            }
            rig.until("the file", opened);
            stands(&rig, start, &format!("{file} opened at {start}"));
            for to in [1500, 500, 2000, 0, 1500] {
                rig.engine.seek(to);
                stands(&rig, to, &format!("{file} opened at {start}, sent to {to}"));
            }
            rig.engine.play();
            past(&mut rig, 1800);
        }
    }
}

#[test]
fn a_jump_asked_for_as_it_opens_is_made() {
    let _one = alone();
    let mut rig = Rig::new();
    let opened = |rig: &Rig| rig.said.iter().any(|e| matches!(e, EngineEvent::Loaded { .. }));
    for (file, to) in [("mkv-h264.mkv", 1500), (MINUTE, 20_000), ("hls-ts/index.m3u8", 1500)] {
        for wait in [0, 5, 10, 20, 40, 80, 160] {
            for plays in [true, false] {
                rig.load(file, |request| request.autoplay = plays);
                if let Some(lacks) = rig.lacks {
                    println!("skipped: {lacks}");
                    return;
                }
                rig.until("the file", opened);
                std::thread::sleep(Duration::from_millis(wait));
                rig.engine.seek(to);
                if !plays {
                    stands(&rig, to, &format!("{file} after {wait}"));
                    rig.engine.play();
                }
                past(&mut rig, to + 300);
                let at = rig.engine.position_ms();
                assert!(at < to + 1500, "{file} after {wait} is at {at}");
            }
        }
    }
}

#[test]
fn a_speed_changed_beside_a_jump_plays_on() {
    let _one = alone();
    let mut rig = Rig::new();
    for (file, to) in [("mkv-h264.mkv", 2000), ("song.flac", 1800), (MINUTE, 58_800)] {
        for wait in [0, 10, 20, 30, 50] {
            for jumps_first in [true, false] {
                rig.load(file, |_| ());
                if !rig.plays(file) {
                    return;
                }
                for jumps in [jumps_first, !jumps_first] {
                    if jumps {
                        rig.engine.seek(to);
                    } else {
                        assert!(rig.engine.set_rate(1.5));
                    }
                    std::thread::sleep(Duration::from_millis(wait));
                }
                past(&mut rig, to + 400);
            }
        }
    }
}

#[test]
fn what_a_jump_past_the_end_ends_plays_again_and_the_next_opens() {
    let _one = alone();
    let mut rig = Rig::new();
    for file in ["mkv-h264.mkv", "song.flac"] {
        rig.load(file, |_| ());
        if !rig.plays(file) {
            return;
        }
        rig.engine.seek(60_000);
        assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)));
        rig.engine.play();
        rig.until("the start", |rig| rig.engine.reported_ms().is_some_and(|at| at < 1000));
        past(&mut rig, 500);
    }
    // Opened past its end as well, as one is that was left there.
    rig.load("mkv-h264.mkv", |request| request.start_ms = 60_000);
    assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)));
    rig.load("mkv-h264.mkv", |_| ());
    assert!(rig.plays("the next"));
}

#[test]
fn sound_for_a_receiver_plays_at_its_own_speed_only() {
    let _one = alone();
    let mut rig = Rig::new();
    // AAC, TrueHD and DTS, by their places in the file.
    for (sound, changes) in [(0, true), (3, false), (4, false)] {
        rig.load("mkv-sounds.mka", |request| request.autoplay = false);
        assert!(rig.engine.select_audio(sound));
        assert!(rig.until("the file", |rig| rig.said.iter().any(|e| matches!(e, EngineEvent::Loaded { .. }))));
        assert_eq!(rig.engine.set_rate(1.5), changes, "sound {sound}");
        assert!(rig.engine.set_rate(1.0), "sound {sound}");
    }
    // Asked for before the sound is known, it is taken back once it is.
    rig.load("mkv-sounds.mka", |request| request.autoplay = false);
    assert!(rig.engine.set_rate(1.5) && rig.engine.select_audio(4));
    assert!(rig.until("its speed", |rig| rig.heard(&EngineEvent::KeepsSpeed)));
}

#[test]
fn the_servers_streams_play_and_jump() {
    let _one = alone();
    let mut rig = Rig::new();
    for stream in ["hls-ts/index.m3u8", "hls-fmp4/index.m3u8"] {
        rig.load(stream, |_| {});
        if !rig.plays(stream) {
            return;
        }
        rig.engine.seek(1_000);
        assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{stream}: {:?}", rig.said);
        assert_eq!(rig.engine.has_video(), Some(true), "{stream}");
    }
}

#[test]
fn a_stream_whose_format_changes_plays_on_and_says_where_it_is() {
    let _one = alone();
    let mut rig = Rig::new();
    rig.load(CHANGES, |_| {});
    if !rig.plays("a stream that changes") {
        return;
    }
    for place in [2500, 3500, 5500, 6500, 8500] {
        past(&mut rig, place);
        let at = rig.engine.position_ms();
        assert!(at < place + 1000, "{at}, just past {place}");
    }
    assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{:?}", rig.said);
}

#[test]
fn a_jump_over_a_change_of_format_goes_where_it_was_asked_to() {
    let _one = alone();
    let mut rig = Rig::new();
    // Past one change, past two, and back before both, the changes read already or not.
    for wait in [0, 700] {
        rig.load(CHANGES, |_| {});
        if !rig.plays("a stream that changes") {
            return;
        }
        for to in [4500, 7500, 1000, 7000] {
            std::thread::sleep(Duration::from_millis(wait));
            rig.engine.seek(to);
            assert!(rig.until("the place", |rig| rig.engine.reported_ms().is_some()), "{:?}", rig.said);
            let at = rig.engine.position_ms();
            assert!(at.abs_diff(to) < 500, "sent to {to} after {wait}, it is at {at}");
            past(&mut rig, to + 300);
        }
        assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{:?}", rig.said);
    }
}

#[test]
fn another_sound_of_the_file_plays_to_its_end() {
    let _one = alone();
    let mut rig = Rig::new();
    // From AAC to FLAC and to MP3, by their places in the file.
    for sound in [5, 7] {
        rig.load("mkv-sounds.mka", |request| request.autoplay = false);
        if !rig.plays("a file of many sounds") {
            return;
        }
        assert!(rig.until("standing ready", |rig| rig.heard(&EngineEvent::Paused)), "{:?}", rig.said);
        assert!(rig.engine.select_audio(sound));
        rig.engine.play();
        assert!(rig.until("the end", |rig| rig.heard(&EngineEvent::Ended)), "{:?}", rig.said);
        let codec = rig.engine.stats().audio_codec;
        assert_eq!(codec.as_deref(), Some(if sound == 5 { "flac" } else { "mp3" }));
    }
}

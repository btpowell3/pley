//! The file being read: a thread of its own reads it ahead of the player, within bounds of memory
//! and time, into one queue for the picture and one for the sound.

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pley_core::Http;
use pley_demux::{AudioTrack, Demuxer, Error, Kind, MediaInfo, Options, SECOND, Sample, Ticks, Track, VideoTrack};
use pley_fetch::{Net, Retries};

/// What is held of the file at most: some 5 s of the densest Blu-ray discs. The app is to fit a
/// TV that gives it 160 MB.
const MOST_BYTES: usize = 48 << 20;
/// And this much more while the other stream has nothing: a file can hold its sound that far from
/// its picture.
const SPARE_BYTES: usize = 16 << 20;
/// How far ahead is read at most.
const MOST_AHEAD: Ticks = 30 * SECOND;
/// Bytes the demuxer holds itself.
const READ_AHEAD: usize = 4 << 20;

/// The two streams that play.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Video,
    Audio,
}

/// What a file is opened with.
#[derive(Clone, Debug)]
pub struct Opening {
    /// Never logged: it carries its key.
    pub url: String,
    pub start: Ticks,
    /// The sound to play, by its place in the file; else the one the file starts with.
    pub sound: Option<usize>,
    /// Keep Dolby Vision's enhancement layer; without it, profile 7 is read as 8.1.
    pub two_layers: bool,
}

/// The tracks that play.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tracks {
    pub video: Option<(u32, VideoTrack)>,
    pub audio: Option<(u32, AudioTrack)>,
    /// Every sound the file has.
    pub sounds: Vec<AudioTrack>,
    pub duration: Option<Ticks>,
}

impl Tracks {
    fn of(info: &MediaInfo, sound: Option<usize>) -> Tracks {
        let video = info.tracks.iter().find_map(|(id, track)| match track {
            Track::Video(v) => Some((*id, v.clone())),
            Track::Audio(_) => None,
        });
        let sounds = || {
            info.tracks.iter().filter_map(|(id, track)| match track {
                Track::Audio(a) => Some((*id, a)),
                Track::Video(_) => None,
            })
        };
        let audio = match sound {
            // One picked that isn't read here is never another one in its place.
            Some(ordinal) => sounds().find(|(_, a)| a.ordinal == ordinal),
            None => sounds().find(|(_, a)| a.default).or_else(|| sounds().next()),
        };
        let audio = audio.map(|(id, a)| (id, a.clone()));
        Tracks { video, audio, sounds: sounds().map(|(_, a)| a.clone()).collect(), duration: info.duration }
    }
}

/// What the player finds when it asks.
#[derive(Debug, PartialEq)]
pub enum Next {
    Sample(Sample),
    /// Not read yet.
    Nothing,
    /// The stream has no more.
    End,
}

#[derive(Default)]
struct State {
    tracks: Option<Tracks>,
    queues: [VecDeque<Sample>; 2],
    bytes: usize,
    /// Where each queue was read to.
    ends: [Option<Ticks>; 2],
    /// Where the player is: reading stops [`MOST_AHEAD`] of it.
    position: Ticks,
    ended: bool,
    failed: Option<Error>,
    jump: Option<Ticks>,
    closed: bool,
}

impl State {
    fn clear(&mut self) {
        self.queues = Default::default();
        (self.bytes, self.ends) = (0, [None; 2]);
        (self.ended, self.failed) = (false, None);
    }

    fn full(&self) -> bool {
        let tracks = self.tracks.as_ref();
        let plays = [tracks.is_some_and(|t| t.video.is_some()), tracks.is_some_and(|t| t.audio.is_some())];
        let starved = plays.iter().zip(&self.queues).any(|(plays, queue)| *plays && queue.is_empty());
        let most = if starved { MOST_BYTES + SPARE_BYTES } else { MOST_BYTES };
        self.bytes >= most || !starved && self.end().is_some_and(|end| end - self.position >= MOST_AHEAD)
    }

    /// Up to where both streams are read.
    fn end(&self) -> Option<Ticks> {
        self.ends.iter().flatten().copied().min()
    }
}

struct Shared {
    net: Arc<Net>,
    state: Mutex<State>,
    wake: Condvar,
    /// Something was read, or can't be.
    news: Box<dyn Fn() + Send + Sync>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// False when that counts no more: a jump came, or the end.
    fn fail(&self, error: Error) -> bool {
        let mut state = self.state();
        if state.closed || state.jump.is_some() {
            return false;
        }
        state.failed = Some(error);
        drop(state);
        (self.news)();
        true
    }

    /// Waits before asking again; a jump or the end comes first.
    fn pause(&self, time: Duration) {
        let until = Instant::now() + time;
        let mut state = self.state();
        while !state.closed && state.jump.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            state = self.wake.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    fn open(&self, opening: &Opening) -> Option<Box<dyn Demuxer>> {
        let mut retries = Retries::default();
        let mut start = opening.start;
        loop {
            let mut state = self.state();
            if state.closed {
                return None;
            }
            if let Some(to) = state.jump.take() {
                start = to;
                self.net.anew();
            }
            drop(state);
            let options = Options { start, dovi7_to_81: !opening.two_layers, read_ahead: READ_AHEAD };
            match pley_demux::open(self.net.clone(), &opening.url, Kind::File, options) {
                Ok(mut demuxer) => {
                    let tracks = Tracks::of(demuxer.info(), opening.sound);
                    demuxer.select(tracks.video.as_ref().map(|v| v.0), tracks.audio.as_ref().map(|a| a.0));
                    // The position stays: it is where a jump made meanwhile goes.
                    self.state().tracks = Some(tracks);
                    (self.news)();
                    return Some(demuxer);
                }
                Err(Error::Canceled) => {}
                Err(e) => match retries.after(&e, false, Instant::now()) {
                    Some(wait) => self.pause(wait),
                    None if self.fail(e) => return None,
                    None => {}
                },
            }
        }
    }

    fn run(&self, opening: &Opening) {
        let Some(mut demuxer) = self.open(opening) else { return };
        let mut retries = Retries::default();
        // A jump the network cut short is made again.
        let mut jump = None;
        loop {
            let mut state = self.state();
            while !state.closed
                && state.jump.is_none()
                && jump.is_none()
                && (state.ended || state.failed.is_some() || state.full())
            {
                state = self.wake.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
            if state.closed {
                return;
            }
            if let Some(to) = state.jump.take() {
                jump = Some(to);
                self.net.anew();
            }
            drop(state);
            let read = match jump {
                Some(to) => demuxer.seek(to).map(|_| None),
                None => demuxer.next().map(Some),
            };
            match read {
                Ok(None) => {
                    jump = None;
                    retries.read();
                }
                Ok(Some(sample)) => {
                    retries.read();
                    self.came(sample);
                }
                // The next jump, or the end, is there already.
                Err(Error::Canceled) => jump = None,
                Err(e) => match retries.after(&e, true, Instant::now()) {
                    Some(wait) => self.pause(wait),
                    None => {
                        jump = None;
                        self.fail(e);
                    }
                },
            }
        }
    }

    fn came(&self, sample: Option<Sample>) {
        let mut state = self.state();
        if state.closed || state.jump.is_some() {
            return;
        }
        match sample {
            Some(sample) => {
                let video = state.tracks.as_ref().and_then(|t| t.video.as_ref()).is_some_and(|v| v.0 == sample.track);
                let stream = if video { Stream::Video } else { Stream::Audio } as usize;
                state.bytes += sample.data.len();
                state.ends[stream] = state.ends[stream].max(Some(sample.pts));
                state.queues[stream].push_back(sample);
            }
            None => state.ended = true,
        }
        drop(state);
        (self.news)();
    }
}

/// A file being read, until it is dropped.
pub struct Reader {
    shared: Arc<Shared>,
}

impl Reader {
    /// Starts reading; `news` is called from the reading thread whenever something came.
    pub fn open(http: Http, opening: Opening, news: impl Fn() + Send + Sync + 'static) -> Reader {
        let shared = Arc::new(Shared {
            net: Arc::new(Net::new(http)),
            state: Mutex::new(State { position: opening.start, ..State::default() }),
            wake: Condvar::new(),
            news: Box::new(news),
        });
        let reading = shared.clone();
        let started = thread::Builder::new().name("pley-read".into()).spawn(move || reading.run(&opening));
        if let Err(e) = started {
            shared.fail(Error::Format(format!("no thread to read with: {e}")));
        }
        Reader { shared }
    }

    /// What plays, once the file is open.
    pub fn tracks(&self) -> Option<Tracks> {
        self.shared.state().tracks.clone()
    }

    /// Why nothing more comes, once what came before is taken.
    pub fn failed(&self) -> Option<Error> {
        let state = self.shared.state();
        state.failed.clone().filter(|_| state.tracks.is_none() || state.queues.iter().any(VecDeque::is_empty))
    }

    /// The next of `stream`, in the file's order.
    pub fn next(&self, stream: Stream) -> Next {
        let mut state = self.shared.state();
        let Some(sample) = state.queues[stream as usize].pop_front() else {
            return if state.ended { Next::End } else { Next::Nothing };
        };
        state.bytes -= sample.data.len();
        drop(state);
        self.shared.wake.notify_all();
        Next::Sample(sample)
    }

    /// Gives `look` the first `count` of `stream`, or all there are, and leaves them; none while they
    /// haven't come.
    pub fn first<T>(&self, stream: Stream, count: usize, look: impl FnOnce(&[&Sample]) -> T) -> Option<T> {
        let state = self.shared.state();
        let queue = &state.queues[stream as usize];
        let there = queue.len() >= count || state.ended;
        there.then(|| look(&queue.iter().take(count).collect::<Vec<_>>()))
    }

    /// The player is at `position`. Says up to where the file is read.
    pub fn at(&self, position: Ticks) -> Option<Ticks> {
        let mut state = self.shared.state();
        state.position = position;
        let end = state.end();
        drop(state);
        self.shared.wake.notify_all();
        end
    }

    /// Whether what comes next goes on for `time`, or is all there is.
    pub fn holds(&self, time: Ticks) -> bool {
        let state = self.shared.state();
        let long = |queue| spans(queue, time);
        let Some(tracks) = &state.tracks else { return false };
        state.ended
            || state.bytes >= MOST_BYTES
            || (tracks.video.is_none() || long(&state.queues[0])) && (tracks.audio.is_none() || long(&state.queues[1]))
    }

    /// Whether one of the streams goes on for `time` at least: another that has nothing then has
    /// nothing in this part of the file.
    pub fn holds_one(&self, time: Ticks) -> bool {
        self.shared.state().queues.iter().any(|queue| spans(queue, time))
    }

    /// Reads on from the keyframe at or before `to`; what was held goes.
    pub fn seek(&self, to: Ticks) {
        let mut state = self.shared.state();
        state.clear();
        (state.jump, state.position) = (Some(to), to);
        // Under the lock: the reading thread lets reads go on once it takes the jump.
        self.shared.net.stop();
        drop(state);
        self.shared.wake.notify_all();
    }

    /// How fast the file comes in, in kbps.
    pub fn kbps(&self) -> Option<f64> {
        self.shared.net.kbps()
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        let mut state = self.shared.state();
        state.closed = true;
        state.clear();
        self.shared.net.stop();
        drop(state);
        self.shared.wake.notify_all();
    }
}

fn spans(queue: &VecDeque<Sample>, time: Ticks) -> bool {
    match (queue.front(), queue.back()) {
        (Some(first), Some(last)) => last.pts - first.pts >= time,
        _ => false,
    }
}

#[cfg(test)]
pub mod tests {
    use std::io;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::{OnceLock, Weak};

    use pley_core::http::{NetError, Request, Streamed, Transport};

    use super::*;

    /// A sample file, given by ranges as the server does.
    pub struct OnDisk(pub &'static str);

    impl Transport for OnDisk {
        fn open(&self, request: Request) -> Result<Streamed, NetError> {
            let at = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../demux/tests/media").join(self.0);
            let file = std::fs::read(at).unwrap();
            let range = request.header_value("Range").and_then(|r| r.strip_prefix("bytes=")?.split_once('-'));
            let from = range.map_or(0, |(from, _)| from.parse().unwrap());
            let to = range.and_then(|(_, to)| to.parse().ok()).map_or(file.len(), |to: usize| (to + 1).min(file.len()));
            let headers = vec![("Content-Range".into(), format!("bytes {from}-{}/{}", to - 1, file.len()))];
            Ok(Streamed { status: 206, headers, body: Box::new(io::Cursor::new(file[from..to].to_vec())) })
        }
    }

    pub fn http(name: &'static str) -> Http {
        Http::new(Arc::new(OnDisk(name)), "test")
    }

    fn opening(start: Ticks) -> Opening {
        Opening { url: "http://tv.test/film.mkv".into(), start, sound: None, two_layers: false }
    }

    /// Whether the file was read to its end.
    pub fn ended(reader: &Reader) -> bool {
        reader.shared.state().ended
    }

    fn until<T>(mut ready: impl FnMut() -> Option<T>) -> T {
        for _ in 0..2000 {
            if let Some(value) = ready() {
                return value;
            }
            thread::sleep(Duration::from_millis(5));
        }
        panic!("it never came");
    }

    /// Takes all there is of `stream`.
    fn all(reader: &Reader, stream: Stream) -> Vec<Sample> {
        let mut out = Vec::new();
        until(|| {
            loop {
                match reader.next(stream) {
                    Next::Sample(sample) => out.push(sample),
                    Next::Nothing => return None,
                    Next::End => return Some(()),
                }
            }
        });
        out
    }

    #[test]
    fn a_file_is_read_ahead_picture_and_sound_apart() {
        let reader = Reader::open(http("mkv-h264.mkv"), opening(0), || ());
        let tracks = until(|| reader.tracks());
        let (video, audio) = (tracks.video.unwrap(), tracks.audio.unwrap());
        until(|| reader.holds(SECOND / 10).then_some(()));
        let pictures = all(&reader, Stream::Video);
        let sounds = all(&reader, Stream::Audio);
        assert!(pictures[0].keyframe && pictures.iter().all(|s| s.track == video.0));
        assert!(!sounds.is_empty() && sounds.iter().all(|s| s.track == audio.0));
        assert_eq!(reader.failed(), None);
        assert_eq!(reader.shared.state().bytes, 0);
    }

    #[test]
    fn a_jump_forgets_what_was_read_and_goes_on_from_there() {
        let reader = Reader::open(http("mkv-h264.mkv"), opening(0), || ());
        let looked = until(|| reader.first(Stream::Video, 2, |first| first.iter().map(|s| s.pts).collect::<Vec<_>>()));
        let first = all(&reader, Stream::Video);
        assert_eq!(looked, [first[0].pts, first[1].pts]);
        let last = first.last().unwrap().pts;
        reader.seek(0);
        let again = all(&reader, Stream::Video);
        assert_eq!(first.len(), again.len());
        reader.seek(last);
        let end = all(&reader, Stream::Video);
        assert!(end[0].keyframe && end[0].pts <= last && end.len() <= first.len());
    }

    /// A film whose person jumps a second in at one step of its reading: a request, or some of the
    /// answer.
    struct Jumping {
        reader: Weak<OnceLock<Reader>>,
        /// The steps left before it.
        left: AtomicUsize,
        /// The first request is answered 404.
        missing: AtomicBool,
    }

    impl Jumping {
        fn step(&self) {
            if self.left.fetch_sub(1, Ordering::SeqCst) == 0
                && let Some(reader) = self.reader.upgrade()
            {
                reader.wait().seek(SECOND);
            }
        }
    }

    struct Server(Arc<Jumping>);

    impl Transport for Server {
        fn open(&self, request: Request) -> Result<Streamed, NetError> {
            self.0.step();
            if self.0.missing.swap(false, Ordering::SeqCst) {
                return Ok(Streamed { status: 404, headers: Vec::new(), body: Box::new(io::empty()) });
            }
            let answer = OnDisk("mkv-h264.mkv").open(request)?;
            Ok(Streamed { body: Box::new(Bytes(answer.body, self.0.clone())), ..answer })
        }
    }

    struct Bytes(Box<dyn io::Read + Send>, Arc<Jumping>);

    impl io::Read for Bytes {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            self.1.step();
            self.0.read(into)
        }
    }

    /// Reads the film with a jump at `step`; false when it was read without coming to that.
    fn jumps_at(step: usize, missing: bool) -> bool {
        let reader = Arc::new(OnceLock::new());
        let jumping = Arc::new(Jumping { reader: Arc::downgrade(&reader), left: step.into(), missing: missing.into() });
        let http = Http::new(Arc::new(Server(jumping.clone())), "test");
        assert!(reader.set(Reader::open(http, opening(0), || ())).is_ok());
        let reader = reader.wait();
        until(|| ended(reader).then_some(()));
        let from = reader.first(Stream::Video, 1, |first| first[0].pts).unwrap();
        let position = reader.shared.state().position;
        // It counts on, around zero.
        if jumping.left.load(Ordering::SeqCst) <= step {
            return false;
        }
        // The keyframe before it, half a second in.
        assert!(position == SECOND && (SECOND / 4..=SECOND).contains(&from), "{step}: {position}, {from}");
        true
    }

    #[test]
    fn a_jump_while_the_file_opens_is_where_reading_goes_on() {
        // At each step in turn, the last of the opening among them.
        let steps = (0..).take_while(|step| jumps_at(*step, false)).count();
        assert!(steps > 1, "{steps}");
        // As the last try fails.
        assert!(jumps_at(0, true));
    }

    #[test]
    fn a_sound_that_isnt_there_is_none_and_not_another() {
        let info = MediaInfo { container: "mkv", duration: None, tracks: Vec::new() };
        assert_eq!(Tracks::of(&info, Some(1)), Tracks::default());
        let reader = Reader::open(http("mkv-h264.mkv"), Opening { sound: Some(40), ..opening(0) }, || ());
        assert_eq!(until(|| reader.tracks()).audio, None);
    }

    #[test]
    fn what_isnt_a_film_fails_at_once() {
        let reader = Reader::open(http("make.ps1"), opening(0), || ());
        assert!(matches!(until(|| reader.failed()), Error::Unsupported(_) | Error::Format(_)));
    }

    #[test]
    fn reading_stops_far_enough_ahead_but_not_while_a_stream_has_nothing() {
        let sample = |track, pts, len| Sample {
            track,
            pts,
            dts: None,
            duration: None,
            keyframe: true,
            discontinuity: false,
            trim: (0, 0),
            data: vec![0; len],
        };
        let reader = Reader::open(http("mkv-h264.mkv"), opening(0), || ());
        let tracks = until(|| reader.tracks());
        let mut state = State { tracks: Some(tracks), ..State::default() };
        let hold = |state: &mut State, stream: Stream, s: Sample| {
            state.bytes += s.data.len();
            state.ends[stream as usize] = Some(s.pts);
            state.queues[stream as usize].push_back(s);
        };
        hold(&mut state, Stream::Video, sample(1, 40 * SECOND, MOST_BYTES));
        assert!(!state.full(), "the sound may come yet");
        hold(&mut state, Stream::Audio, sample(2, SECOND, 10));
        assert!(state.full());
        state.bytes = 0;
        assert!(!state.full());
        hold(&mut state, Stream::Audio, sample(2, 31 * SECOND, 10));
        assert!(state.full(), "both are read far ahead");
        state.position = 5 * SECOND;
        assert!(!state.full());
    }
}

//! HLS as the server makes it: a whole file cut into segments that are made when they are asked
//! for, and channels whose playlist goes on growing.

mod playlist;

use std::sync::Arc;
use std::time::{Duration, Instant};

use playlist::{Media, Part, Playlist, Variant};

use crate::mp4::{Fragments, Movie};
use crate::reading::{Container, Tracks};
use crate::source::Reader;
use crate::track::Said;
use crate::ts::{Feed, PACKET, Parser, Start, take_on};
use crate::{Error, Fetch, Result, SECOND, Ticks};

const MAX_PLAYLIST: u64 = 16 << 20;
const MAX_INITIAL: u64 = 16 << 20;
/// How long a server that is busy, or still making what was asked for, is asked again.
const PATIENCE: Duration = Duration::from_secs(60);
/// How long a channel's playlist may stay as it is before the channel is taken for dead.
const STILL: Duration = Duration::from_secs(20);
/// How many damaged segments in a row are passed over.
const MAX_DAMAGED: u32 = 5;
/// How many segments are read in search of tracks.
const WITHOUT_TRACKS: u64 = 3;
/// How late a segment may start against its playlist, whose times are rounded: going back for
/// the one before would make the server start over there.
const LATE: Ticks = SECOND / 2;

/// How segments are read.
enum Format {
    Ts(Box<Feed>),
    Mp4 {
        movie: Movie,
        fragments: Fragments,
        /// Where the next fragment goes, whatever its time; until then, by its own.
        place: Option<Place>,
        /// The end of what was read.
        now: Ticks,
    },
}

#[derive(Clone, Copy)]
enum Place {
    /// About there, as its own times say if they agree.
    Near(Ticks),
    Exactly(Ticks),
}

struct Current {
    number: u64,
    reader: Reader,
}

pub(crate) struct Hls {
    fetch: Arc<dyn Fetch>,
    read_ahead: usize,
    to_81: bool,
    /// Played from the edge of what there is, instead of from the beginning.
    live: bool,
    url: String,
    playlist: Media,
    loaded: Instant,
    /// Whether the last look at the playlist found something new, and how long there was nothing.
    news: bool,
    still: Duration,
    /// The time of the playlist's beginning, which moves on with a channel.
    origin: Ticks,
    format: Option<Format>,
    map: Option<Arc<Part>>,
    next: u64,
    current: Option<Current>,
    /// What comes next doesn't follow what was read last.
    broken: bool,
    /// A segment the server no longer had, and how many were damaged since a sound one.
    missing: Option<u64>,
    damaged: u32,
}

impl Hls {
    /// Opens the playlist at `url`, and reads from the segment that holds `start` far enough to
    /// know its tracks.
    pub fn open(
        fetch: Arc<dyn Fetch>,
        url: &str,
        live: bool,
        start: Ticks,
        to_81: bool,
        read_ahead: usize,
    ) -> Result<(Hls, Tracks)> {
        let mut said = Variant::default();
        let (mut playlist, mut answered) = load(&fetch, url)?;
        if let Playlist::Master(variants) = playlist {
            // The first of the best: the server lists the job's own first.
            let best = variants.iter().map(|v| v.bandwidth).max().unwrap_or(0);
            said = variants.into_iter().find(|v| v.bandwidth == best).unwrap_or_default();
            (playlist, answered) = load(&fetch, &said.url)?;
        }
        let Playlist::Media(playlist) = playlist else {
            return Err(Error::Format("a playlist of playlists of playlists".into()));
        };
        let live = live && !playlist.ended;
        let mut hls = Hls {
            fetch,
            read_ahead,
            to_81,
            live,
            url: answered,
            next: playlist.sequence,
            loaded: Instant::now(),
            news: true,
            still: Duration::ZERO,
            origin: 0,
            format: None,
            map: None,
            current: None,
            broken: false,
            missing: None,
            damaged: 0,
            playlist,
        };
        let mut tracks = Tracks::new("hls");
        tracks.may_change = true;
        tracks.told = Said { dovi: said.dovi, color: said.color, fps: said.fps, ..Said::default() };
        if live {
            tracks.join();
            hls.next = live_start(&hls.playlist);
        } else {
            tracks.info.duration = hls.playlist.ended.then(|| hls.playlist.duration());
            hls.next = hls.holding(start);
        }
        let first = hls.next;
        while tracks.streams.is_empty() && hls.step(&mut tracks)? {
            if hls.next > first + WITHOUT_TRACKS {
                return Err(Error::Unsupported("segments without video or sound that is read here".into()));
            }
        }
        Ok((hls, tracks))
    }

    /// The number of the segment that holds `to`.
    fn holding(&self, to: Ticks) -> u64 {
        let after = self.playlist.segments.partition_point(|s| self.origin + s.start <= to + SECOND / 2000);
        self.playlist.sequence + after.saturating_sub(1) as u64
    }

    /// Opens the next segment, waiting for it where it takes that; false after the last.
    fn open_next(&mut self, tracks: &mut Tracks) -> Result<bool> {
        loop {
            if let Some(segment) = self.playlist.get(self.next) {
                if segment.gap {
                    self.next += 1;
                    self.broken = true;
                    continue;
                }
                let segment = segment.clone();
                let start = self.origin + segment.start;
                // Where it goes when its own times don't say.
                let at = if self.live && self.format.is_some() { self.now() } else { start };
                if self.format.is_none() || segment.map != self.map {
                    self.begin(segment.map, at, tracks)?;
                } else if segment.discontinuity || self.broken {
                    self.go_on(at);
                    tracks.wait_for_keyframe();
                } else if let (false, Some(Format::Ts(feed))) = (self.live, &mut self.format) {
                    feed.timeline.read_from(start);
                }
                self.broken = false;
                if self.live && (at - start).abs() > SECOND {
                    self.origin = at - segment.start;
                }
                self.current = Some(Current { number: self.next, reader: self.reader(&segment.part) });
                return Ok(true);
            }
            if self.next < self.playlist.sequence {
                // Fallen behind: on from what there still is, and will be for a while.
                let ahead = (self.playlist.segments.len() as u64 / 2).min(3);
                self.next = self.playlist.sequence + ahead;
                self.broken = true;
                continue;
            }
            if self.playlist.ended {
                return Ok(false);
            }
            self.reload()?;
        }
    }

    /// Starts reading segments of one kind, from `at` on, with what they need before them.
    fn begin(&mut self, map: Option<Arc<Part>>, at: Ticks, tracks: &mut Tracks) -> Result<()> {
        let first = self.format.is_none();
        let format = if let Some(map) = &map {
            let mut reader = self.reader(map);
            patiently(&self.fetch, || reader.peek(1).map(|_| ()))?;
            let data = whole(&mut reader, MAX_INITIAL)?;
            let mut made = Tracks::new("hls");
            let movie = Movie::initial(&data, &mut made, self.to_81)?;
            take_on(made.streams, tracks);
            let place = Some(if self.live { Place::Exactly(at) } else { Place::Near(at) });
            Format::Mp4 { movie, fragments: Fragments::default(), place, now: at }
        } else {
            let start = if self.live { Start::Keyframe(at) } else { Start::At(at) };
            Format::Ts(Box::new(Feed::new(Parser::new(false, self.to_81), start)))
        };
        if !first {
            tracks.wait_for_keyframe();
        }
        (self.format, self.map) = (Some(format), map);
        Ok(())
    }

    fn reader(&self, part: &Part) -> Reader {
        let (from, len) = part.range.map_or((0, None), |(from, len)| (from, Some(len)));
        Reader::part(self.fetch.clone(), &part.url, from, len, self.read_ahead).through_anyway()
    }

    /// Asks for the playlist again, once it is time to.
    fn reload(&mut self) -> Result<()> {
        let every = Duration::from_nanos(self.playlist.target as u64 * 100);
        let every = if self.news { every } else { every / 2 };
        let since = self.loaded.elapsed();
        if since < every {
            self.fetch.wait(every - since)?;
        }
        let playlist = match load(&self.fetch, &self.url)? {
            (Playlist::Media(playlist), _) => playlist,
            _ => return Err(Error::Format("a channel became a list of channels".into())),
        };
        self.loaded = Instant::now();
        self.still += since.max(every);
        let before = std::mem::replace(&mut self.playlist, playlist);
        self.news = self.playlist.end() != before.end() || self.playlist.ended;
        if self.news {
            self.still = Duration::ZERO;
        }
        if self.playlist.end() < before.end() {
            // Its numbers start over: the channel was started anew.
            self.next = live_start(&self.playlist);
            self.origin = self.now();
            self.broken = true;
        } else if let Some(first) = before.get(self.playlist.sequence) {
            self.origin += first.start;
        } else {
            self.origin += before.duration();
        }
        if self.still > STILL {
            self.still = Duration::ZERO;
            return Err(Error::Network("the channel doesn't go on".into()));
        }
        Ok(())
    }

    /// The time up to which was read.
    fn now(&self) -> Ticks {
        match &self.format {
            Some(Format::Ts(feed)) if feed.base.is_some() => feed.timeline.now(),
            Some(Format::Mp4 { now, .. }) => *now,
            _ => self.origin + self.playlist.get(self.next).map_or(0, |s| s.start),
        }
    }

    /// Forgets what isn't passed on yet: what comes next doesn't follow it.
    fn forget(&mut self) {
        match &mut self.format {
            Some(Format::Ts(feed)) => feed.reset(),
            Some(Format::Mp4 { fragments, .. }) => fragments.clear(),
            None => {}
        }
    }

    /// Goes on with what comes next where what was read ends (of a file, at `at`, as its playlist
    /// says), whatever its own times are.
    fn go_on(&mut self, at: Ticks) {
        if self.live
            && let Some(Format::Ts(feed)) = &mut self.format
        {
            feed.reset();
            feed.timeline.go_on();
        } else {
            self.go_on_at(at);
        }
    }

    /// Puts what comes next at `at`, whatever its own times are.
    fn go_on_at(&mut self, at: Ticks) {
        self.forget();
        match &mut self.format {
            Some(Format::Ts(feed)) => feed.timeline.join(at),
            Some(Format::Mp4 { place, now, .. }) => (*place, *now) = (Some(Place::Exactly(at)), at),
            None => {}
        }
    }

    /// Reads on in the segment that is open; false at its end.
    fn read_on(&mut self, tracks: &mut Tracks) -> Result<bool> {
        let (Some(current), Some(format)) = (&mut self.current, &mut self.format) else { return Ok(false) };
        if current.reader.position() == 0 {
            let reader = &mut current.reader;
            patiently(&self.fetch, || reader.peek(1).map(|_| ()))?;
        }
        match format {
            Format::Ts(feed) => feed.read(&mut current.reader, PACKET, tracks),
            Format::Mp4 { movie, fragments, place, now } => {
                let more = fragments.step(movie, &mut current.reader, tracks)?;
                if let Some((first, end)) = fragments.times(movie) {
                    let by = match place.take() {
                        Some(Place::Near(at)) if (first - at).abs() < SECOND => 0,
                        Some(Place::Near(at) | Place::Exactly(at)) => at - first,
                        None => 0,
                    };
                    movie.shift(by);
                    *now = end + by;
                }
                Ok(more)
            }
        }
    }
}

/// Asks for a playlist; what answered is what its addresses are relative to.
fn load(fetch: &Arc<dyn Fetch>, url: &str) -> Result<(Playlist, String)> {
    let mut reader = Reader::new(fetch.clone(), url, 64 << 10).through_anyway();
    patiently(fetch, || reader.peek(1).map(|_| ()))?;
    let text = whole(&mut reader, MAX_PLAYLIST)?;
    let answered = reader.final_url().to_owned();
    Ok((playlist::read(&String::from_utf8_lossy(&text), &answered)?, answered))
}

fn whole(reader: &mut Reader, most: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    loop {
        let chunk = reader.chunk()?;
        if chunk.is_empty() {
            return Ok(data);
        }
        if (data.len() + chunk.len()) as u64 > most {
            return Err(Error::Format("more than a playlist or a beginning is".into()));
        }
        data.extend_from_slice(chunk);
        let read = chunk.len();
        reader.consume(read);
    }
}

/// Asks again while the server is busy or not done making what was asked for.
fn patiently(fetch: &Arc<dyn Fetch>, mut ask: impl FnMut() -> Result<()>) -> Result<()> {
    let start = Instant::now();
    let mut waited = Duration::ZERO;
    loop {
        match ask() {
            Err(Error::Status(429 | 502 | 503 | 504)) if start.elapsed().max(waited) < PATIENCE => {
                let time = (Duration::from_millis(500) + waited / 2).min(Duration::from_secs(5));
                fetch.wait(time)?;
                waited += time;
            }
            answer => return answer,
        }
    }
}

/// Where a channel is joined: as it asks, else three of its longest segments before its end.
fn live_start(playlist: &Media) -> u64 {
    let whole = playlist.duration();
    let at = match playlist.start {
        Some(start) if start < 0 => whole + start,
        Some(start) => start,
        None => whole - 3 * playlist.target,
    };
    let after = playlist.segments.partition_point(|s| s.start <= at);
    playlist.sequence + after.saturating_sub(1) as u64
}

impl Container for Hls {
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool> {
        if self.current.is_none() && !self.open_next(tracks)? {
            return Ok(false);
        }
        let (number, untouched) =
            self.current.as_ref().map_or((self.next, true), |c| (c.number, c.reader.position() == 0));
        match self.read_on(tracks) {
            Ok(true) => return Ok(true),
            Ok(false) => {
                self.damaged = 0;
                // The next one starts with a keyframe.
                if let Some(next) = self.playlist.get(number + 1) {
                    tracks.next_keyframe(self.origin + next.start);
                }
            }
            // Gone from a channel's window, unless a new look at it says otherwise.
            Err(Error::Status(404)) if !self.playlist.ended && untouched && self.missing != Some(number) => {
                self.missing = Some(number);
                self.current = None;
                self.reload()?;
                return Ok(true);
            }
            Err(Error::Status(404)) if !self.playlist.ended => self.broken = true,
            Err(Error::Format(_)) if self.damaged < MAX_DAMAGED => {
                self.damaged += 1;
                self.broken = self.live;
                self.forget();
                tracks.wait_for_keyframe();
            }
            Err(e) => return Err(e),
        }
        self.current = None;
        self.next = number + 1;
        Ok(true)
    }

    fn seek(&mut self, _: &mut Tracks, to: Ticks) -> Result<bool> {
        let mut number = self.holding(to);
        // Of a place too near the end, the segment's beginning will do.
        let mut near_end = false;
        if self.live {
            // The playlist is as old as the last segment read.
            let to_edge = to >= self.origin + self.playlist.duration();
            if self.loaded.elapsed() > Duration::from_nanos(self.playlist.target as u64 * 100) {
                self.reload()?;
                number = self.holding(to);
            }
            let edge = live_start(&self.playlist);
            near_end = to_edge || number > edge;
            number = if near_end { edge } else { number };
        }
        let start = self.origin + self.playlist.get(number).map_or(0, |s| s.start);
        let read = self.current.as_ref().map_or(self.next.saturating_sub(1), |c| c.number);
        let clock = |number: u64| {
            let count = (number + 1).saturating_sub(self.playlist.sequence);
            self.playlist.segments.iter().take(count as usize).filter(|s| s.discontinuity).count()
        };
        if self.live || clock(read) != clock(number) {
            self.go_on_at(start);
        }
        self.forget();
        (self.next, self.broken) = (number, false);
        match &mut self.current {
            // What is held of it is read again without asking.
            Some(current) if current.number == number => {
                current.reader.seek(0);
                if let (false, Some(Format::Ts(feed))) = (self.live, &mut self.format) {
                    feed.timeline.read_from(start);
                }
            }
            _ => self.current = None,
        }
        Ok(near_end)
    }

    fn late(&self) -> Ticks {
        LATE
    }

    fn window(&self) -> Option<(Ticks, Ticks)> {
        self.live.then(|| (self.origin, self.origin + self.playlist.duration()))
    }
}

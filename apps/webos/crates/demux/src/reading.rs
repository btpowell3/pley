//! What reading any container has in common: which tracks are wanted, the samples made and not
//! yet asked for, where a jump lands, and learning what the tracks are from their first samples.

use std::collections::VecDeque;
use std::sync::Arc;

use crate::meter::Meter;
use crate::picture::measured_rate;
use crate::track::{Said, Stream};
use crate::{AudioCodec, Demuxer, Error, FAR, MediaInfo, Result, SECOND, Sample, Ticks, Track};

/// The most read to learn what the tracks are, when some of them never come.
const PRIMING_BYTES: usize = 8 << 20;
const PRIMING_SAMPLES: usize = 4000;

/// The most held to find a later keyframe before the place jumped to.
const MAX_SETTLING: usize = 64 << 20;
const MAX_READ_SETTLING: u64 = 512 << 20;

/// The most sound held for a keyframe that comes after it: seconds of the richest there is.
const MAX_EARLY: usize = 16 << 20;

/// About what a sample takes besides its data, which may be as little as a byte.
const EACH: usize = 256;

/// How many steps in a row give nothing to play, of elements that take next to nothing to go
/// through, and how many of them the caller may have given up in.
const MAX_IDLE: u32 = 1 << 20;
const UNASKED: u32 = 1 << 10;

/// How many pictures measure a frame rate nobody says.
const RATE_PICTURES: usize = 12;

/// How many pictures are passed over for a keyframe that never comes, in a file and in what has
/// no end, and how much is read of a file for one.
const WITHOUT_KEYFRAME: usize = 3000;
const WITHOUT_KEYFRAME_LIVE: usize = 300;
const MAX_WITHOUT_KEYFRAME: u64 = 256 << 20;

/// How much sound comes without any picture before a channel is taken for a radio.
const WITHOUT_PICTURES: Ticks = 5 * SECOND;

/// A container being read, one element at a time.
pub(crate) trait Container: Send {
    /// Reads on, giving `tracks` what comes; false at the end. When the network fails it stays
    /// where it was, to be asked again.
    fn step(&mut self, tracks: &mut Tracks) -> Result<bool>;

    /// Moves to where the keyframe at or before `to` can be read from. Whether an index said so:
    /// a place found by searching may be of an earlier one.
    fn seek(&mut self, tracks: &mut Tracks, to: Ticks) -> Result<bool>;

    fn seekable(&self) -> bool {
        true
    }

    /// How much after the time asked for a jump may land without another try from further back.
    /// Matroska's times are off by up to half a millisecond.
    fn late(&self) -> Ticks {
        SECOND / 2000
    }

    fn window(&self) -> Option<(Ticks, Ticks)> {
        None
    }
}

enum Item {
    Sample(Sample),
    /// The tracks are others from the next sample on.
    Info(Box<MediaInfo>),
}

impl Item {
    /// About how much memory it takes.
    fn weight(&self) -> usize {
        match self {
            Item::Sample(sample) => weight(sample),
            Item::Info(info) => EACH * (1 + info.tracks.len()),
        }
    }
}

fn weight(sample: &Sample) -> usize {
    sample.data.len() + EACH
}

/// Sound that came before a keyframe it may still belong after, each sample with its end.
#[derive(Default)]
struct Early {
    samples: VecDeque<(Ticks, Sample)>,
    held: usize,
}

impl Early {
    /// Holds a sample, and lets go of the oldest when there are too many.
    fn push(&mut self, end: Ticks, sample: Sample) {
        self.held += weight(&sample);
        self.samples.push_back((end, sample));
        while self.held > MAX_EARLY
            && let Some((_, first)) = self.samples.pop_front()
        {
            self.held -= weight(&first);
        }
    }
}

/// Where reading stands after a jump.
enum Landing {
    /// Pictures are passed over until a keyframe (without video, sound until `to`). Sound that
    /// came first may still belong after it; from a stream's beginning (no `to`) all of it does.
    Waiting { to: Option<Ticks>, passed: usize, early: Early },
    /// It came: what is before it is of no use.
    Landed { at: Ticks, sound: Ticks, video_done: bool },
}

/// The tracks being read, and their samples on their way out.
pub(crate) struct Tracks {
    pub streams: Vec<Stream>,
    pub info: MediaInfo,
    video: Option<u32>,
    audio: Option<u32>,
    chosen: bool,
    queue: VecDeque<Item>,
    /// About how much memory the queue takes.
    queued: usize,
    pictures: usize,
    /// How many samples were put into the queue.
    given: u64,
    /// Every track is read until each is known.
    priming: bool,
    landing: Landing,
    /// Where a jump goes while a later keyframe before it may still come: that one is landed at
    /// then.
    settling: Option<Ticks>,
    /// Whether sound that is played by itself came since a jump, and was over before its place.
    over: bool,
    /// Streams whose next sample comes after a gap.
    gaps: Vec<u32>,
    /// What is said of the video elsewhere: by a master playlist.
    pub told: Said,
    /// Whether formats may change on the way, as a channel's do.
    pub may_change: bool,
    /// Whether it goes on for ever: what doesn't come can't be waited for.
    endless: bool,
    /// Whether a place to start is looked for: that nothing is a keyframe is seen to by who looks.
    looking: bool,
    /// A file without keyframes, as far as can be told: any picture will do.
    anything: bool,
}

impl Tracks {
    pub fn new(container: &'static str) -> Tracks {
        Tracks {
            streams: Vec::new(),
            info: MediaInfo { container, duration: None, tracks: Vec::new() },
            video: None,
            audio: None,
            chosen: false,
            queue: VecDeque::new(),
            queued: 0,
            pictures: 0,
            given: 0,
            priming: true,
            landing: Landing::Waiting { to: None, passed: 0, early: Early::default() },
            settling: None,
            over: false,
            gaps: Vec::new(),
            told: Said::default(),
            may_change: false,
            endless: false,
            looking: true,
            anything: false,
        }
    }

    /// Settles which tracks are read when nobody chose: the first video, and the default sound.
    pub fn choose(&mut self) {
        let has = |id: Option<u32>, streams: &[Stream]| id.is_some_and(|id| streams.iter().any(|s| s.id == id));
        let known = || self.streams.iter().filter(|s| self.priming || s.described());
        if !self.chosen || self.video.is_some() && !has(self.video, &self.streams) {
            self.video = known().find(|s| s.is_video()).map(|s| s.id);
        }
        if !self.chosen || self.audio.is_some() && !has(self.audio, &self.streams) {
            let sounds = || known().filter(|s| !s.is_video());
            let default = sounds().find(|s| matches!(&s.track, Track::Audio(a) if a.default));
            self.audio = default.or_else(|| sounds().next()).map(|s| s.id);
        }
    }

    pub fn index(&self, id: u32) -> Option<usize> {
        self.streams.iter().position(|s| s.id == id)
    }

    fn chosen(&self, id: u32) -> bool {
        self.video == Some(id) || self.audio == Some(id)
    }

    /// The video that is played, by its place.
    pub fn video_index(&self) -> Option<usize> {
        self.video.and_then(|id| self.index(id))
    }

    /// Whether a stream is of any use, so worth reading.
    pub fn wants(&self, index: usize) -> bool {
        let stream = &self.streams[index];
        // What never came yet may still turn out to be something.
        self.priming || self.chosen(stream.id) || !stream.described()
    }

    /// Whether the next sample of a stream is worth reading; `keyframe` as far as its container
    /// says.
    pub fn takes(&mut self, index: usize, keyframe: Option<bool>) -> bool {
        if !self.wants(index) {
            return false;
        }
        let stream = &self.streams[index];
        let Landing::Waiting { passed, .. } = &mut self.landing else { return true };
        // Until one is marked as a keyframe, the pictures themselves say whether they are.
        if keyframe != Some(false) || !stream.is_video() || !stream.marked || self.anything {
            return true;
        }
        *passed += 1;
        !self.looking && *passed > WITHOUT_KEYFRAME
    }

    /// Takes a sample as its container holds it.
    pub fn packet(
        &mut self,
        index: usize,
        pts: Ticks,
        dts: Option<Ticks>,
        duration: Option<Ticks>,
        keyframe: bool,
        data: Vec<u8>,
    ) {
        let stream = &mut self.streams[index];
        let (data, mut keyframe) = stream.sample(data, keyframe);
        if data.is_empty() {
            return;
        }
        let learn = !stream.learned || self.may_change && keyframe && stream.is_video();
        if learn && stream.learn(&data, keyframe) && !self.priming {
            self.announce();
        }
        let stream = &mut self.streams[index];
        let is_video = stream.is_video();
        let Some((duration, trim)) = stream.heard(pts, duration, &data) else { return };
        if let Track::Audio(track) = &stream.track {
            keyframe = track.codec != AudioCodec::TrueHd
                || crate::audio::truehd(&data).is_some_and(|(_, major)| major.is_some());
        }
        let (track, preroll) = (stream.id, stream.preroll);
        self.land(is_video, preroll, Sample { track, pts, dts, duration, keyframe, discontinuity: false, trim, data });
    }

    /// Passes a sample on, unless it lies before where a jump lands; `preroll` is how much sound
    /// before that its decoder needs.
    fn land(&mut self, is_video: bool, preroll: Ticks, sample: Sample) {
        let end = sample.pts.saturating_add(sample.duration.unwrap_or(0)).saturating_add(preroll);
        if let (Some(to), Some(at), true) = (self.settling, self.landed(), is_video) {
            if sample.pts > to {
                self.settling = None;
            } else if sample.keyframe && sample.pts > at {
                self.land_again(sample.pts);
            }
        }
        match &mut self.landing {
            Landing::Landed { at, sound, video_done } => {
                // Pictures shown before the keyframe they come after lean on some that were
                // passed over.
                if if is_video { !*video_done && sample.pts < *at } else { end <= *sound } {
                    return;
                }
                *video_done |= is_video && sample.pts > *at;
            }
            Landing::Waiting { to, passed, early } => {
                let with_video = self.video.is_some_and(|id| self.streams.iter().any(|s| s.id == id));
                let enough = if self.endless {
                    *passed > WITHOUT_KEYFRAME_LIVE
                } else {
                    self.anything || !self.looking && *passed > WITHOUT_KEYFRAME
                };
                let first = early.samples.front().map_or(sample.pts, |(_, first)| first.pts);
                let lands = if with_video {
                    is_video && (sample.keyframe || enough)
                } else if self.endless {
                    true
                } else {
                    to.is_none_or(|to| end > to)
                };
                if !lands {
                    match to {
                        _ if is_video => *passed += 1,
                        None => self.push(false, sample),
                        // By itself, sound lands at the first that is of use.
                        Some(_) if !with_video => self.over = true,
                        // As much sound as may lie before a keyframe in the file and still go
                        // with it.
                        Some(_) => {
                            early.push(end, sample);
                            if self.endless && *passed == 0 && end - first > WITHOUT_PICTURES {
                                self.without_video();
                            }
                        }
                    }
                    return;
                }
                let at = sample.pts;
                let sound = if to.is_some() { at } else { Ticks::MIN };
                let early = std::mem::take(early);
                self.landing = Landing::Landed { at, sound, video_done: false };
                for (_, sample) in early.samples.into_iter().filter(|(end, _)| *end > sound) {
                    self.push(false, sample);
                }
            }
        }
        self.push(is_video, sample);
    }

    /// Goes on with the sound alone: the video there should be never comes.
    fn without_video(&mut self) {
        self.video = None;
        if let Landing::Waiting { early, .. } = &mut self.landing {
            let early = std::mem::take(early).samples;
            let at = early.front().map_or(0, |(_, first)| first.pts);
            self.landing = Landing::Landed { at, sound: Ticks::MIN, video_done: true };
            early.into_iter().for_each(|(_, sample)| self.push(false, sample));
        }
    }

    /// What comes next starts at a keyframe at `at`: whether one before the place jumped to may
    /// still come is settled when that is past it.
    pub fn next_keyframe(&mut self, at: Ticks) {
        if self.settling.is_some_and(|to| at > to) && self.landed().is_some() {
            self.settling = None;
        }
    }

    /// Lands at a later keyframe after all: what is before it goes, but for the sound that goes
    /// with it.
    fn land_again(&mut self, at: Ticks) {
        let streams = &self.streams;
        let sound = |sample: &Sample| {
            let stream = streams.iter().find(|s| s.id == sample.track && !s.is_video());
            stream.is_some_and(|s| sample.pts + sample.duration.unwrap_or(0) + s.preroll > at)
        };
        self.queue.retain(|item| match item {
            Item::Sample(sample) => sound(sample),
            Item::Info(_) => true,
        });
        self.pictures = 0;
        self.queued = self.queue.iter().map(Item::weight).sum();
        self.gap();
        for item in &mut self.queue {
            if let Item::Sample(sample) = item
                && let Some(gap) = self.gaps.iter().position(|id| *id == sample.track)
            {
                self.gaps.swap_remove(gap);
                sample.discontinuity = true;
            }
        }
        self.landing = Landing::Landed { at, sound: at, video_done: false };
    }

    fn push(&mut self, is_video: bool, mut sample: Sample) {
        if let Some(gap) = self.gaps.iter().position(|id| *id == sample.track) {
            self.gaps.swap_remove(gap);
            sample.discontinuity = true;
        }
        self.pictures += usize::from(is_video);
        self.given += 1;
        self.add(Item::Sample(sample));
    }

    fn add(&mut self, item: Item) {
        self.queued += item.weight();
        self.queue.push_back(item);
    }

    fn take(&mut self) -> Option<Item> {
        let item = self.queue.pop_front()?;
        self.queued -= item.weight();
        Some(item)
    }

    /// The next samples of every track come after a gap.
    pub fn gap(&mut self) {
        self.gaps = self.streams.iter().map(|s| s.id).collect();
        self.streams.iter_mut().for_each(Stream::after_gap);
    }

    /// The next sample of one track comes after a gap.
    pub fn gap_in(&mut self, index: usize) {
        let stream = &mut self.streams[index];
        stream.after_gap();
        if !self.gaps.contains(&stream.id) {
            self.gaps.push(stream.id);
        }
    }

    /// Reading joins what goes on already: nothing before the first keyframe is of use.
    pub fn join(&mut self) {
        self.endless = true;
        self.landing = Landing::Waiting { to: Some(Ticks::MIN), passed: 0, early: Early::default() };
    }

    /// After a gap nothing can be decoded before the next keyframe.
    pub fn wait_for_keyframe(&mut self) {
        self.gap();
        if !matches!(self.landing, Landing::Waiting { .. }) {
            self.landing = Landing::Waiting { to: None, passed: 0, early: Early::default() };
        }
    }

    /// Forgets what was read, for a jump to `to`.
    pub fn jump(&mut self, to: Ticks) {
        self.queue.retain(|item| matches!(item, Item::Info(_)));
        self.queued = self.queue.iter().map(Item::weight).sum();
        self.pictures = 0;
        self.gap();
        self.landing = Landing::Waiting { to: Some(to), passed: 0, early: Early::default() };
        self.settling = None;
        self.over = false;
    }

    /// What was read so far is the beginning of what is played, not what follows a gap.
    fn begin(&mut self) {
        self.gaps.clear();
        for item in &mut self.queue {
            if let Item::Sample(sample) = item {
                sample.discontinuity = false;
            }
        }
    }

    fn landed(&self) -> Option<Ticks> {
        match self.landing {
            Landing::Landed { at, .. } => Some(at),
            _ => None,
        }
    }

    /// Whether pictures were passed over for a keyframe that hasn't come yet.
    fn passing(&self) -> bool {
        matches!(self.landing, Landing::Waiting { passed, .. } if passed > 0)
    }

    /// Whether as many pictures of a file were passed over, or as much was read (`read`), as it
    /// takes to see that no keyframe comes.
    fn passed_enough(&self, read: u64) -> bool {
        let Landing::Waiting { passed, .. } = self.landing else { return false };
        !self.endless
            && passed > 0
            && (passed > WITHOUT_KEYFRAME || read > MAX_WITHOUT_KEYFRAME || self.queued > MAX_SETTLING)
    }

    pub fn is_primed(&self) -> bool {
        !self.priming
    }

    /// The tracks that are known: of some there may never be anything.
    fn described(&self) -> Vec<(u32, Track)> {
        self.streams.iter().filter(|s| s.described()).map(|s| (s.id, s.track.clone())).collect()
    }

    /// Says what the tracks are now, to be known once the samples before are taken.
    pub fn announce(&mut self) {
        self.choose();
        let info = MediaInfo { tracks: self.described(), ..self.info.clone() };
        let last = self.queue.iter().rposition(|item| matches!(item, Item::Info(_)));
        let after = last.map_or(0, |last| last + 1);
        // One not taken yet can still say more of tracks no sample came of since.
        let came = |id| self.queue.iter().skip(after).any(|item| matches!(item, Item::Sample(s) if s.track == id));
        if let Some(Item::Info(last)) = last.and_then(|last| self.queue.get(last)) {
            let news = info.tracks.iter().filter(|track| !last.tracks.contains(track));
            if **last == info {
                return;
            }
            if !{ news }.any(|(id, _)| came(*id)) {
                let info = Item::Info(Box::new(info));
                self.queued += info.weight();
                self.queued -= std::mem::replace(&mut self.queue[after - 1], info).weight();
                return;
            }
        } else if self.info == info {
            return;
        }
        self.add(Item::Info(Box::new(info)));
    }

    /// The tracks become others: those there were are as well known as they get.
    pub fn others_follow(&mut self) {
        if self.priming && self.queue.iter().any(|item| matches!(item, Item::Sample(_))) {
            self.primed();
        }
    }

    /// Whether enough was read to know the tracks.
    fn known(&self) -> bool {
        if !self.priming || self.queued > PRIMING_BYTES || self.queue.len() > PRIMING_SAMPLES {
            return true;
        }
        let rate = |s: &Stream| !s.without_rate() || self.pictures >= RATE_PICTURES;
        !self.streams.is_empty() && self.streams.iter().all(|s| s.learned && rate(s))
    }

    /// Settles what was learned from the first samples.
    fn primed(&mut self) {
        if !self.priming {
            return;
        }
        for stream in &mut self.streams {
            if stream.without_rate() {
                let mut times: Vec<Ticks> = Vec::new();
                for item in &self.queue {
                    if let Item::Sample(sample) = item
                        && sample.track == stream.id
                    {
                        times.push(sample.pts);
                    }
                }
                stream.measured(measured_rate(&mut times));
            }
        }
        self.priming = false;
        self.choose();
        self.info.tracks = self.described();
    }
}

/// A container and its tracks, as the app sees them.
pub(crate) struct Reading<C> {
    container: C,
    tracks: Tracks,
    changed: bool,
    ended: bool,
    meter: Arc<Meter>,
    /// How many steps gave nothing since one did.
    idle: u32,
}

impl<C: Container> Reading<C> {
    /// Starts at `start`, with what the tracks are learned from their first samples.
    pub fn open(container: C, tracks: Tracks, start: Ticks, meter: Arc<Meter>) -> Result<Reading<C>> {
        let mut reading = Reading { container, tracks, changed: false, ended: false, meter, idle: 0 };
        reading.tracks.choose();
        if start > 0 {
            reading.go_to(start)?;
            reading.tracks.begin();
        }
        let mut first = None;
        let before = reading.meter.read();
        while !reading.tracks.known() || reading.tracks.passing() {
            if !reading.step()? {
                reading.ended = true;
                break;
            }
            if reading.tracks.passed_enough(reading.meter.read().saturating_sub(before)) {
                reading.without_keyframes(0)?;
                reading.tracks.begin();
            }
            // A track without samples in the first second and a half may have none for hours.
            if let (None, Some(Item::Sample(sample))) = (first, reading.tracks.queue.front()) {
                first = Some(sample.pts);
            }
            if let (Some(first), Some(Item::Sample(sample))) = (first, reading.tracks.queue.back())
                && sample.pts - first > SECOND * 3 / 2
                && !reading.tracks.passing()
            {
                break;
            }
        }
        reading.tracks.looking = false;
        reading.tracks.primed();
        if reading.tracks.info.tracks.is_empty() {
            return Err(Error::Unsupported("no video or sound that is read here".into()));
        }
        Ok(reading)
    }

    /// Reads on; false at the end.
    fn step(&mut self) -> Result<bool> {
        if self.idle % UNASKED == UNASKED - 1 {
            self.meter.look()?;
        }
        if self.idle > MAX_IDLE {
            return Err(Error::Format("nothing to play for too long".into()));
        }
        let given = self.tracks.given;
        let more = self.container.step(&mut self.tracks)?;
        self.idle = if self.tracks.given == given { self.idle + 1 } else { 0 };
        Ok(more)
    }

    /// Goes to the beginning of a file that has no keyframe at `to`, and starts there whatever
    /// comes first when there is none there either.
    fn without_keyframes(&mut self, to: Ticks) -> Result<Ticks> {
        self.tracks.anything |= to == 0;
        self.meter.restart();
        self.go_to(0)
    }

    fn go_to(&mut self, to: Ticks) -> Result<Ticks> {
        let to = if self.tracks.anything { 0 } else { to };
        let (mut from, mut back) = (to, 0);
        loop {
            self.tracks.jump(to);
            self.ended = false;
            let before = self.meter.read();
            let sure = self.container.seek(&mut self.tracks, (from - back).max(0))?;
            // From further back, a later one may still come.
            let settles = (!sure || back > 0) && self.tracks.video_index().is_some();
            self.tracks.settling = settles.then_some(to + SECOND / 2000);
            while self.tracks.landed().is_none() || self.tracks.settling.is_some() {
                if !self.step()? {
                    self.ended = true;
                    break;
                }
                // Pictures take their memory, and time to read: rather an earlier keyframe than
                // all of them.
                let much = self.tracks.queued > MAX_SETTLING || self.meter.read() > MAX_READ_SETTLING;
                if self.tracks.landed().is_some() && much {
                    break;
                }
                if self.tracks.passed_enough(self.meter.read().saturating_sub(before)) {
                    return self.without_keyframes(to);
                }
            }
            self.tracks.settling = None;
            let landed = self.tracks.landed();
            if landed.is_none() && self.tracks.over && back > 0 {
                // Tried once more for times that are guessed by the place: from still further back
                // the same would come.
                return Ok(to);
            }
            // A place found without an index may lie past the last keyframe before it: from
            // further back, then.
            let late = landed.is_none_or(|at| at > to + self.container.late());
            if !late || back >= 40 * SECOND && landed.is_some() || back >= from {
                return Ok(landed.unwrap_or(to));
            }
            if landed.is_none() {
                // Past the end, from which it is as far back as from there.
                from = self.tracks.info.duration.map_or(from, |end| from.min(end));
            }
            back = (back * 2).max(2 * SECOND);
        }
    }
}

impl<C: Container> Demuxer for Reading<C> {
    fn info(&self) -> &MediaInfo {
        &self.tracks.info
    }

    fn select(&mut self, video: Option<u32>, audio: Option<u32>) {
        (self.tracks.video, self.tracks.audio) = (video, audio);
        self.tracks.chosen = true;
    }

    fn next(&mut self) -> Result<Option<Sample>> {
        loop {
            match self.tracks.take() {
                Some(Item::Sample(sample)) => {
                    if self.tracks.chosen(sample.track) {
                        return Ok(Some(sample));
                    }
                }
                Some(Item::Info(info)) => {
                    self.tracks.info = *info;
                    self.changed = true;
                }
                None if self.ended => return Ok(None),
                None => {
                    self.ended = !self.step()?;
                    if !self.tracks.queue.is_empty() {
                        self.meter.restart();
                    }
                }
            }
        }
    }

    fn seek(&mut self, to: Ticks) -> Result<Ticks> {
        if !self.container.seekable() {
            return Err(Error::Unsupported("this can't be gone back in".into()));
        }
        self.meter.restart();
        self.idle = 0;
        self.tracks.looking = true;
        let landed = self.go_to(to.clamp(0, FAR));
        self.tracks.looking = false;
        landed
    }

    fn changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    fn window(&self) -> Option<(Ticks, Ticks)> {
        self.container.window()
    }
}

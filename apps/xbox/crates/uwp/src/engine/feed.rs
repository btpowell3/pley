//! A source being read: a thread of its own reads the demuxer ahead of the player, within bounds
//! of memory and time, and what the player asks for is answered from what it read, or as soon as
//! it comes.

use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pley_core::Http;
use pley_demux::{AudioTrack, Demuxer, Error, Kind, MediaInfo, Options, SECOND, Sample, Ticks, Track, VideoTrack};
use pley_fetch::{Net, Retries};

use super::formats;
use super::queue::{Held, Queue};

/// What starts this soon after the place that is being read is read already.
const NEAR: Ticks = 2 * SECOND;

/// Pictures aren't counted before one this long after a start: those before the start are decoded
/// and not seen, and come in the decoder's order.
const SETTLED: Ticks = SECOND / 2;

/// The player that has less than this left is about to stand.
const SPENT: Ticks = SECOND / 2;

/// What is left to play at least, wherever playing starts.
const SHORT: Ticks = SECOND / 4;

/// How long a player that waits for samples may take to jump: some 20 ms, on a busy computer more.
const PATIENCE: Duration = Duration::from_millis(200);

/// What is read ahead at least, also of a stream that is about to end.
const LEAST: Ticks = 4 * SECOND;

/// How much is read ahead of the player.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Plan {
    pub bytes: usize,
    pub ahead: Ticks,
    /// What is held before playing starts, and starts again after the network fell behind: less
    /// would only stop it again.
    pub start: Ticks,
    pub restart: Ticks,
}

/// What a source is opened with.
#[derive(Clone, Debug)]
pub struct Opening {
    /// Never logged: it carries its key.
    pub url: String,
    pub kind: Kind,
    pub start: Ticks,
    /// Start right there, not at the picture before that a file can be read from.
    pub exact: bool,
    /// The sound to play, by its place in a file; else the one the file starts with.
    pub sound: Option<usize>,
    pub plan: Plan,
}

/// What a feed tells the player's thread.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    /// It is known what the source holds.
    Opened,
    /// What there is where the player was sent to is of another format: its source has nothing to
    /// play there ([`Feed::renew`]).
    Elsewhere,
    /// Nothing more comes, and all that came was given.
    Failed(Error),
}

/// What the player gets for asking.
pub enum Given {
    Sample(Held),
    /// The track has no more.
    End,
    /// Nothing: whoever asked has no use for it any more.
    Canceled,
}

pub type Answer = Box<dyn FnOnce(Given) + Send>;

/// The two streams the player asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stream {
    Video,
    Audio,
}

/// The tracks that are read, and what of them the player's source is made with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Playing {
    pub video: Option<(u32, VideoTrack)>,
    pub audio: Option<(u32, AudioTrack)>,
}

impl Playing {
    /// The tracks to play of `info`: its first picture, and the sound `wanted`, else the one the
    /// file starts with.
    fn of(info: &MediaInfo, wanted: Option<usize>) -> Playing {
        let video = info.tracks.iter().find_map(|(id, track)| match track {
            Track::Video(v) => Some((*id, VideoTrack { color: formats::colors(v.color, v.bit_depth), ..v.clone() })),
            Track::Audio(_) => None,
        });
        let sounds = || {
            info.tracks.iter().filter_map(|(id, track)| match track {
                Track::Audio(audio) => Some((*id, audio)),
                Track::Video(_) => None,
            })
        };
        let audio = sounds()
            .find(|(_, a)| Some(a.ordinal) == wanted)
            .or_else(|| sounds().find(|(_, a)| a.default))
            .or_else(|| sounds().next());
        Playing { video, audio: audio.map(|(id, a)| (id, a.clone())) }
    }

    /// How fast it plays when the person wants it at `rate`.
    pub fn speed(&self, rate: f64) -> f64 {
        if self.passes_sound() { 1.0 } else { rate }
    }

    /// Whether its sound goes to a receiver as it is.
    pub fn passes_sound(&self) -> bool {
        self.audio.as_ref().is_some_and(|(_, a)| formats::passed_through(a.codec))
    }

    /// Whether what is made for this one plays `other` too.
    fn goes_on_as(&self, other: &Playing) -> bool {
        let video = match (&self.video, &other.video) {
            (Some((_, a)), Some((_, b))) => formats::same_video(a, b),
            (None, None) => true,
            _ => false,
        };
        let audio = match (&self.audio, &other.audio) {
            (Some((_, a)), Some((_, b))) => formats::same_audio(a, b),
            (None, None) => true,
            _ => false,
        };
        video && audio
    }
}

/// Reading goes on elsewhere, or with another sound.
#[derive(Clone, Copy, Debug)]
struct Jump {
    to: Ticks,
    audio: Option<u32>,
}

#[derive(Default)]
struct State {
    info: MediaInfo,
    playing: Playing,
    /// By [`Stream`].
    queues: [Option<Queue>; 2],
    asks: [Option<Answer>; 2],
    /// Which of the system's sources reads it: what one before still says is about another place.
    source: u64,
    /// What the ones before asked and never got. It is answered once the next one starts: until then
    /// their player would take it for their end.
    left: Vec<Answer>,
    /// The demuxer has no more, or none that this player's source can take.
    ended: bool,
    /// What comes after a change of format: the first sample of it.
    renewed: Option<Option<Sample>>,
    /// What is read is of another format than what plays, also after a jump from before the change.
    others: bool,
    failed: Option<Error>,
    told: bool,
    jump: Option<Jump>,
    /// Where the player is to start, until it does.
    goal: Option<Ticks>,
    /// Between a jump being asked of the player and its start there: what it asks for meanwhile
    /// is still of the place before, and isn't answered.
    held: Option<Instant>,
    /// The player hasn't started anew since, answered or not.
    awaited: bool,
    /// Nothing is given until this much is there, counted from the first.
    filling: Option<(Ticks, Ticks)>,
    position: Ticks,
    /// No more is read past this ([`Feed::only_to`]).
    limit: Option<Ticks>,
    open: bool,
    closed: bool,
    window: Option<(Ticks, Ticks)>,
    /// Where the last jump of the reading went, while what is held starts there.
    from: Option<Ticks>,
    /// Where the player started last.
    started: Option<Ticks>,
    /// How much later than its time a sample is given ([`Feed::go`]).
    shift: Ticks,
    /// Whether pictures are counted ([`SETTLED`]).
    counting: bool,
    counts: Counts,
    /// Whether the player was given anything of this source, and the end of it since it started.
    gave: bool,
    gave_all: bool,
    /// How many samples it took.
    taken: u64,
}

impl State {
    /// The next of the system's sources reads it from here on.
    fn next_source(&mut self) {
        self.source += 1;
        self.left.extend(std::mem::take(&mut self.asks).into_iter().flatten());
    }

    /// Whether nothing was read for the player since the last jump.
    fn nothing(&self) -> bool {
        self.queues.iter().flatten().all(|queue| queue.end().is_none())
    }

    /// Whether all there is where the player was sent to is of another format.
    fn elsewhere(&self) -> bool {
        self.renewed.is_some() && self.nothing()
    }
}

/// The pictures given to the decoder, and those of them that came after their time: it is too slow
/// for them, and they are never seen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub given: u64,
    pub late: u64,
    in_a_row: u64,
    pub most_in_a_row: u64,
}

impl Counts {
    fn count(&mut self, late: bool) {
        self.given += 1;
        self.late += u64::from(late);
        self.in_a_row = if late { self.in_a_row + 1 } else { 0 };
        self.most_in_a_row = self.most_in_a_row.max(self.in_a_row);
    }
}

/// Answers to give once the state is let go: the player may ask again from within one.
type Answers = Vec<(Answer, Given)>;

fn give(answers: Answers) {
    for (answer, given) in answers {
        answer(given);
    }
}

pub struct Feed {
    net: Arc<Net>,
    plan: Plan,
    kind: Kind,
    state: Mutex<State>,
    wake: Condvar,
    news: Box<dyn Fn(News) + Send + Sync>,
}

impl Feed {
    /// Starts reading on a thread that ends with [`Feed::close`].
    pub fn open(http: Http, opening: Opening, news: impl Fn(News) + Send + Sync + 'static) -> Arc<Feed> {
        let feed = Arc::new(Feed {
            net: Arc::new(Net::new(http).with_files(crate::files::answer)),
            plan: opening.plan,
            kind: opening.kind,
            state: Mutex::new(State {
                goal: Some(opening.start),
                filling: Some((opening.start, opening.plan.start)),
                position: opening.start,
                ..State::default()
            }),
            wake: Condvar::new(),
            news: Box::new(news),
        });
        let reader = feed.clone();
        let started = thread::Builder::new().name("pley-feed".into()).spawn(move || reader.run(&opening));
        if let Err(e) = started {
            feed.fail(Error::Format(format!("no thread to read with: {e}")));
        }
        feed
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the reading at once, and forgets what was read.
    pub fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        state.queues = [None, None];
        state.next_source();
        let asks = std::mem::take(&mut state.left);
        drop(state);
        self.net.stop();
        self.wake.notify_all();
        // One that is never answered keeps the player from taking its next source.
        give(asks.into_iter().map(|answer| (answer, Given::End)).collect());
    }

    pub fn kbps(&self) -> Option<f64> {
        self.net.kbps()
    }

    pub fn info(&self) -> MediaInfo {
        self.state().info.clone()
    }

    pub fn playing(&self) -> Playing {
        self.state().playing.clone()
    }

    pub fn counts(&self) -> Counts {
        self.state().counts
    }

    pub fn is_live(&self) -> bool {
        matches!(self.kind, Kind::LiveHls | Kind::LiveTs)
    }

    /// Whether it can be read from another place: not a stream that is sent once.
    pub fn can_jump(&self) -> bool {
        self.kind != Kind::LiveTs
    }

    /// Where the player is to start.
    pub fn start(&self) -> Ticks {
        self.state().goal.unwrap_or_default()
    }

    /// The player is at `position`: what is far behind goes, and as much is read ahead. Says how
    /// far ahead of it what was read goes.
    pub fn at(&self, position: Ticks) -> Ticks {
        let mut state = self.state();
        let full = self.full(&state);
        // It says where it was until it plays from where it started: reading would stop before that
        // for being far ahead.
        let position = state.started.map_or(state.position, |started| position.max(started));
        state.position = position;
        let mut went = false;
        for queue in state.queues.iter_mut().flatten() {
            went |= queue.tidy(position, self.plan.bytes / 4);
        }
        if went {
            // A jump back there has to read it again.
            state.from = None;
        }
        if full && !self.full(&state) {
            self.wake.notify_all();
        }
        let end = state.queues.iter().flatten().filter_map(Queue::end).min();
        end.map_or(0, |end| (end - position).max(0))
    }

    /// Reads no further than `limit`, as another stream takes over there and needs the network.
    pub fn only_to(&self, limit: Option<Ticks>) {
        self.state().limit = limit;
        self.wake.notify_all();
    }

    /// The place nearest to `to` that can be started from.
    pub fn within(&self, to: Ticks) -> Ticks {
        let state = self.state();
        match state.window {
            Some((oldest, end)) => to.min(end).max(oldest),
            None => before_the_end(to, &state.info),
        }
    }

    /// Reads on from `to`, from what is held where it holds it.
    ///
    /// The player makes one jump at a time, and none before the last one's first picture came. One
    /// that is to go elsewhere by then gets the pictures of the new place at once, as if they were
    /// those it waits for.
    pub fn go(&self, to: Ticks) {
        let mut state = self.state();
        state.goal = Some(to);
        state.shift = state.started.filter(|_| state.held.is_none()).map_or(0, |started| started - to);
        self.turn(&mut state, to);
        let answers = self.answers(&mut state);
        drop(state);
        self.wake.notify_all();
        give(answers);
    }

    fn turn(&self, state: &mut State, to: Ticks) {
        // Before a change of format, what is held ends, and not the source.
        let ended = state.ended && state.renewed.is_none();
        let queues = || state.queues.iter().flatten();
        if state.jump.is_none() && queues().next().is_some() && queues().all(|q| q.holds(to, ended)) {
            for queue in state.queues.iter_mut().flatten() {
                queue.seek(to, ended);
            }
            (state.position, state.counting) = (to, false);
            state.filling = Some((to, self.plan.start));
        } else if state.from.is_some_and(|from| (from..from + NEAR).contains(&to)) {
            // On its way there already: the player may start more than once.
            state.queues.iter_mut().flatten().for_each(Queue::rewind);
            state.position = to;
        } else {
            self.jump(state, to, None);
        }
    }

    /// Reads the sound numbered `ordinal` instead, from `to` on. False when there is none.
    pub fn select(&self, ordinal: usize, to: Ticks) -> bool {
        let mut state = self.state();
        let playing = Playing::of(&state.info, Some(ordinal));
        let Some((id, audio)) = playing.audio.filter(|(_, a)| a.ordinal == ordinal) else { return false };
        state.playing.audio = Some((id, audio));
        state.queues[Stream::Audio as usize] = Some(Queue::new(id, false));
        state.goal = Some(to);
        self.jump(&mut state, to, Some(id));
        drop(state);
        self.wake.notify_all();
        true
    }

    fn jump(&self, state: &mut State, to: Ticks, audio: Option<u32>) {
        state.queues.iter_mut().flatten().for_each(Queue::clear);
        (state.ended, state.failed, state.told, state.renewed) = (false, None, false, None);
        state.filling = Some((to, self.plan.start));
        (state.position, state.from, state.counting) = (to, Some(to), false);
        let audio = audio.or(state.jump.and_then(|jump| jump.audio));
        state.jump = Some(Jump { to, audio });
        self.net.stop();
    }

    /// The player was asked to jump: until it starts anew, it asks for what comes after the place
    /// it was at.
    pub fn hold(&self) {
        let mut state = self.state();
        (state.held, state.awaited) = (Some(Instant::now()), true);
    }

    /// Whether it hasn't started anew since.
    pub fn is_awaited(&self) -> bool {
        self.state().awaited
    }

    /// Answers a player that waits for samples before it jumps, as it does until its first
    /// picture came: with those of the new place, as [`Feed::go`] says.
    pub fn let_on(&self, now: Instant) {
        let state = self.state();
        let waits = state.asks.iter().any(Option::is_some);
        if !waits || state.held.is_none_or(|since| now.saturating_duration_since(since) < PATIENCE) {
            return;
        }
        log::debug!("the player waits, and doesn't jump");
        self.release(state);
    }

    /// The player says that it jumped, and didn't start anew: it is given the samples of the new
    /// place, as if they were those of where it is.
    pub fn go_on(&self) {
        let mut state = self.state();
        state.awaited = false;
        self.release(state);
    }

    fn release(&self, mut state: MutexGuard<'_, State>) {
        state.held = None;
        state.shift = state.started.zip(state.goal).map_or(0, |(started, goal)| started - goal);
        let answers = self.answers(&mut state);
        drop(state);
        self.wake.notify_all();
        give(answers);
    }

    /// A new source of the system's plays it from here on, which was given nothing yet.
    pub fn renewed(&self) {
        let mut state = self.state();
        state.next_source();
        (state.started, state.gave, state.gave_all) = (None, false, false);
    }

    /// The number of the source that is made for it now.
    pub fn source(&self) -> u64 {
        self.state().source
    }

    /// The player starts the source numbered `source` anew at `at`, or where it is when it doesn't
    /// say. Says where it is to start: where the last jump goes, if it goes elsewhere by now.
    pub fn starting(&self, source: u64, at: Option<Ticks>) -> Ticks {
        let mut state = self.state();
        if source != state.source {
            return at.unwrap_or(state.position);
        }
        let left = std::mem::take(&mut state.left);
        (state.held, state.awaited, state.shift, state.gave_all) = (None, false, 0, false);
        // What it asked for before a jump is nobody's any more. When it goes on after a pause, it
        // still waits for it.
        let asks = if at.is_some() { std::mem::take(&mut state.asks) } else { [None, None] };
        // Also where it is to go already: some of that may have been given ([`Feed::let_on`]).
        let start = match state.goal.take().or(at) {
            Some(start) => {
                self.turn(&mut state, start);
                start
            }
            None => state.position,
        };
        state.started = Some(start);
        let answers = self.answers(&mut state);
        drop(state);
        self.wake.notify_all();
        give(answers);
        give(left.into_iter().map(|answer| (answer, Given::Canceled)).collect());
        drop(asks);
        start
    }

    /// Where the player started last.
    pub fn started(&self) -> Option<Ticks> {
        self.state().started
    }

    /// Where a player is that says `position`: it says 0 until it plays from where it started, or
    /// is to start.
    pub fn place(&self, position: Ticks) -> Ticks {
        let state = self.state();
        state.started.or(state.goal).map_or(position, |start| position.max(start))
    }

    /// Whether the player waits for samples.
    pub fn is_asked(&self) -> bool {
        self.state().asks.iter().any(Option::is_some)
    }

    /// How many samples the player took so far.
    pub fn taken(&self) -> u64 {
        self.state().taken
    }

    /// Whether the player was given anything.
    pub fn gave(&self) -> bool {
        self.state().gave
    }

    /// Whether it was told that no more comes: a song's player is then on its way into the next.
    pub fn gave_all(&self) -> bool {
        self.state().gave_all
    }

    /// Asks for the next sample of `stream` for the source numbered `source`, answered now or once
    /// there is one.
    pub fn ask(&self, source: u64, stream: Stream, answer: Answer) {
        let mut state = self.state();
        if source != state.source && !state.closed {
            if state.started.is_none() {
                return state.left.push(answer);
            }
            drop(state);
            return answer(Given::Canceled);
        }
        if state.closed || state.open && state.queues[stream as usize].is_none() {
            drop(state);
            return answer(Given::End);
        }
        state.asks[stream as usize] = Some(answer);
        let answers = self.answers(&mut state);
        let failed = self.failure(&mut state);
        drop(state);
        self.wake.notify_all();
        give(answers);
        if let Some(e) = failed {
            (self.news)(News::Failed(e));
        }
    }

    /// Whether all there is where the player was sent to is of another format ([`News::Elsewhere`]).
    /// It may say yet that it is where it was.
    pub fn is_elsewhere(&self) -> bool {
        self.state().elsewhere()
    }

    /// Whether the source goes on in another format, once the player played what came before:
    /// what it holds is of that one from here on.
    pub fn renew(&self) -> bool {
        let mut state = self.state();
        let Some(first) = state.renewed.take() else { return false };
        // After a jump it starts where that went, not at the keyframe before.
        let to = state.from.filter(|_| state.nothing());
        let start = to.or(first.as_ref().map(|s| s.pts)).unwrap_or(state.position);
        let sound = state.playing.audio.as_ref().map(|(_, a)| a.ordinal);
        state.playing = Playing::of(&state.info, sound);
        state.queues = queues(&state.playing);
        state.next_source();
        (state.ended, state.others, state.gave, state.gave_all) = (false, false, false, false);
        (state.goal, state.position, state.from, state.started) = (Some(start), start, Some(start), None);
        state.filling = Some((start, self.plan.start));
        if let Some(first) = first {
            push(&mut state, first);
        }
        drop(state);
        self.wake.notify_all();
        true
    }

    /// What can be answered now.
    fn answers(&self, state: &mut State) -> Answers {
        let mut out = Vec::new();
        // A player that is told that its source ends before it has anything of the place it was sent
        // to takes that for a failure.
        if state.held.is_some() || !state.open || state.elsewhere() {
            return out;
        }
        if let Some((from, level)) = state.filling {
            let there = |q: &Queue| q.end().is_some_and(|end| end - from >= level);
            let enough = state.queues.iter().flatten().all(there) || self.bytes(state) >= self.plan.bytes;
            if !(enough || state.ended || state.failed.is_some()) {
                return out;
            }
            state.filling = None;
        }
        // One stream far ahead of a file whose other one stops: it ends there.
        let hopeless = self.bytes(state) >= self.plan.bytes * 2;
        for (at, (queue, ask)) in state.queues.iter_mut().zip(&mut state.asks).enumerate() {
            let Some(answer) = ask.take() else { continue };
            match queue.as_mut().and_then(Queue::pop) {
                Some(mut sample) => {
                    if at == Stream::Video as usize {
                        let late = sample.pts < state.position;
                        state.counting |= sample.pts >= state.position + SETTLED;
                        if state.counting {
                            state.counts.count(late);
                        }
                    }
                    sample.pts += state.shift;
                    sample.dts = sample.dts.map(|dts| dts + state.shift);
                    state.gave = true;
                    state.taken += 1;
                    out.push((answer, Given::Sample(sample)));
                }
                None if state.ended || hopeless || queue.is_none() => {
                    state.gave_all = true;
                    out.push((answer, Given::End));
                }
                None => {
                    let end = queue.as_ref().and_then(Queue::end).unwrap_or(state.position);
                    // The player holds some itself, and more of the sound than of the picture:
                    // only once it nears the end of that is it to wait for more than the next.
                    let plays = state.started.is_some_and(|start| state.position > start);
                    let runs_out = plays && end - state.position < SPENT;
                    if state.failed.is_none() && runs_out {
                        state.filling = Some((end, self.plan.restart));
                    }
                    *ask = Some(answer);
                }
            }
        }
        out
    }

    /// The failure to tell: once the player waits for what won't come.
    fn failure(&self, state: &mut State) -> Option<Error> {
        let waits = state.asks.iter().any(Option::is_some) || !state.open;
        let failed = state.failed.clone().filter(|_| waits && !state.told && state.held.is_none() && !state.closed)?;
        state.told = true;
        Some(failed)
    }

    fn bytes(&self, state: &State) -> usize {
        state.queues.iter().flatten().map(Queue::bytes).sum()
    }

    /// Whether enough is read ahead.
    fn full(&self, state: &State) -> bool {
        let queues = || state.queues.iter().flatten();
        let bytes = self.bytes(state);
        if queues().any(Queue::dry) {
            return bytes >= self.plan.bytes * 2;
        }
        bytes >= self.plan.bytes
            || queues().filter_map(Queue::end).min().is_some_and(|end| {
                let ahead = end - state.position;
                // Never so little that it stops, should the other stream not come.
                ahead >= self.plan.ahead || ahead >= LEAST && state.limit.is_some_and(|limit| end >= limit)
            })
    }

    fn fail(&self, e: Error) {
        let mut state = self.state();
        state.failed = Some(e);
        let answers = self.answers(&mut state);
        let failed = self.failure(&mut state);
        drop(state);
        give(answers);
        if let Some(e) = failed {
            log::warn!("reading ended: {e}");
            (self.news)(News::Failed(e));
        }
    }

    /// Waits before reading again, from `jump` on when it is one that failed; a newer jump and the
    /// end don't wait.
    fn pause(&self, time: Duration, jump: Option<Jump>) {
        let until = Instant::now() + time;
        let mut state = self.state();
        while !state.closed && state.jump.is_none() {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                state.jump = jump;
                return;
            }
            state = self.wake.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
    }

    /// Opens the source, and reads as far as its first picture. None when it can't be, or isn't
    /// wanted any more.
    fn opened(&self, opening: &Opening) -> Option<Box<dyn Demuxer>> {
        let mut retries = Retries::default();
        let mut start = opening.start;
        loop {
            let mut state = self.state();
            if state.closed {
                return None;
            }
            if let Some(jump) = state.jump.take() {
                start = jump.to;
                self.net.anew();
            }
            drop(state);
            let options = Options { start, ..Options::default() };
            let read =
                pley_demux::open(self.net.clone(), &opening.url, opening.kind, options).and_then(|mut demuxer| {
                    let playing = Playing::of(demuxer.info(), opening.sound);
                    demuxer.select(playing.video.as_ref().map(|v| v.0), playing.audio.as_ref().map(|a| a.0));
                    let first = first_samples(&mut *demuxer, playing.video.as_ref().map(|v| v.0))?;
                    Ok((demuxer, first))
                });
            match read {
                Ok((mut demuxer, first)) => {
                    if self.begin(opening, &mut *demuxer, first) {
                        return Some(demuxer);
                    }
                }
                Err(Error::Canceled) => {}
                Err(e) => match retries.after(&e, false, Instant::now()) {
                    Some(wait) => {
                        log::info!("opening again in {wait:?}: {e}");
                        self.pause(wait, None);
                    }
                    None => {
                        self.fail(e);
                        return None;
                    }
                },
            }
        }
    }

    /// The source is open, its first samples `first`. False when the player went elsewhere since.
    fn begin(&self, opening: &Opening, demuxer: &mut dyn Demuxer, first: Vec<Sample>) -> bool {
        demuxer.changed();
        let mut state = self.state();
        if state.closed || state.jump.is_some() {
            return false;
        }
        state.info = demuxer.info().clone();
        state.playing = Playing::of(&state.info, opening.sound);
        state.queues = queues(&state.playing);
        state.window = demuxer.window();
        state.open = true;
        let picture = first.iter().find(|s| state.playing.video.as_ref().is_none_or(|v| v.0 == s.track)).map(|s| s.pts);
        let asked = state.goal.unwrap_or_default();
        let goal = before_the_end(asked, &state.info);
        let start = match (self.kind, picture) {
            (Kind::LiveHls | Kind::LiveTs, Some(at)) => at,
            // A file goes on from the picture it was left at, or just before: what lies between
            // needn't be decoded unseen first (as on Android TV). A stream of the server's starts
            // where it was asked to.
            (Kind::File, Some(at)) if goal > 0 && !opening.exact => at.clamp(0, goal),
            _ => goal,
        };
        (state.goal, state.position, state.from) = (Some(start), start, Some(start));
        state.filling = Some((start, self.plan.start));
        if asked > goal && !self.is_live() {
            // Opened past its end: what is read goes on from before that.
            self.jump(&mut state, start, None);
        }
        for sample in first {
            push(&mut state, sample);
        }
        drop(state);
        (self.news)(News::Opened);
        true
    }

    /// Takes a sample in, or the end.
    fn came(&self, demuxer: &mut dyn Demuxer, sample: Option<Sample>) {
        let changed = demuxer.changed();
        let mut state = self.state();
        if state.closed || state.jump.is_some() {
            return;
        }
        state.window = demuxer.window();
        if changed || state.others {
            state.info = demuxer.info().clone();
            let sound = state.playing.audio.as_ref().map(|(_, a)| a.ordinal);
            let now = Playing::of(&state.info, sound);
            demuxer.select(now.video.as_ref().map(|v| v.0), now.audio.as_ref().map(|a| a.0));
            state.others = !state.playing.goes_on_as(&now);
            if state.others {
                state.renewed = Some(sample);
                state.ended = true;
                let elsewhere = state.elsewhere();
                let answers = self.answers(&mut state);
                drop(state);
                if elsewhere {
                    (self.news)(News::Elsewhere);
                }
                return give(answers);
            }
            for (queue, id) in
                state.queues.iter_mut().zip([now.video.as_ref().map(|v| v.0), now.audio.as_ref().map(|a| a.0)])
            {
                if let (Some(queue), Some(id)) = (queue, id) {
                    queue.id = id;
                }
            }
            state.playing = now;
        }
        match sample {
            Some(sample) => push(&mut state, sample),
            None => state.ended = true,
        }
        let answers = self.answers(&mut state);
        drop(state);
        give(answers);
    }

    fn run(&self, opening: &Opening) {
        let Some(mut demuxer) = self.opened(opening) else { return };
        let mut retries = Retries::default();
        loop {
            let mut state = self.state();
            while !state.closed && state.jump.is_none() && (state.ended || state.failed.is_some() || self.full(&state))
            {
                state = self.wake.wait(state).unwrap_or_else(PoisonError::into_inner);
            }
            if state.closed {
                return;
            }
            let jump = state.jump.take();
            if jump.is_some() {
                self.net.anew();
            }
            let playing = [state.playing.video.as_ref().map(|v| v.0), state.playing.audio.as_ref().map(|a| a.0)];
            drop(state);
            let read = match jump {
                Some(jump) => {
                    if let Some(audio) = jump.audio {
                        demuxer.select(playing[0], Some(audio));
                    }
                    demuxer.seek(jump.to).map(|_| None)
                }
                None => demuxer.next().map(Some),
            };
            match read {
                Ok(None) => retries.read(),
                Ok(Some(sample)) => {
                    retries.read();
                    self.came(&mut *demuxer, sample);
                }
                // The next jump, or the end, is there already.
                Err(Error::Canceled) => {}
                Err(e) => match retries.after(&e, true, Instant::now()) {
                    Some(wait) => {
                        log::info!("reading again in {wait:?}: {e}");
                        self.pause(wait, jump);
                    }
                    None => self.fail(e),
                },
            }
        }
    }
}

/// `to`, or a little before the end when it is later: the system's player that starts at the end is
/// told to play nothing, stands there for good, and takes no other source.
fn before_the_end(to: Ticks, info: &MediaInfo) -> Ticks {
    info.duration.map_or(to, |end| to.min(end - SHORT)).max(0)
}

fn queues(playing: &Playing) -> [Option<Queue>; 2] {
    [playing.video.as_ref().map(|v| Queue::new(v.0, true)), playing.audio.as_ref().map(|a| Queue::new(a.0, false))]
}

fn push(state: &mut State, sample: Sample) {
    if let Some(queue) = state.queues.iter_mut().flatten().find(|q| q.id == sample.track) {
        queue.push(Held::new(sample));
    }
}

/// Reads up to the first picture, or the first sound of what has none.
fn first_samples(demuxer: &mut dyn Demuxer, video: Option<u32>) -> pley_demux::Result<Vec<Sample>> {
    let mut first = Vec::new();
    while first.len() < 1000 {
        let Some(sample) = demuxer.next()? else { break };
        let found = video.is_none_or(|id| id == sample.track);
        first.push(sample);
        if found {
            break;
        }
    }
    Ok(first)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use pley_core::http::{NetError, Request, Streamed, Transport};
    use pley_demux::AudioCodec;

    struct Nowhere;

    impl Transport for Nowhere {
        fn open(&self, _: Request) -> Result<Streamed, NetError> {
            Err(NetError::Cancelled)
        }
    }

    fn song(codec: AudioCodec) -> Playing {
        let track = AudioTrack {
            ordinal: 0,
            codec,
            sample_rate: 48_000,
            channels: 2,
            bits: 0,
            bitrate: None,
            atmos: false,
            language: None,
            title: None,
            default: false,
            header: Vec::new(),
        };
        Playing { video: None, audio: Some((1, track)) }
    }

    fn info(playing: &Playing) -> MediaInfo {
        let tracks = playing.audio.iter().map(|(id, a)| (*id, Track::Audio(a.clone()))).collect();
        MediaInfo { tracks, ..MediaInfo::default() }
    }

    /// What is read is as this says, and wasn't before.
    struct Changing(MediaInfo, bool);

    impl Demuxer for Changing {
        fn info(&self) -> &MediaInfo {
            &self.0
        }

        fn select(&mut self, _: Option<u32>, _: Option<u32>) {}

        fn next(&mut self) -> pley_demux::Result<Option<Sample>> {
            Ok(None)
        }

        fn seek(&mut self, to: Ticks) -> pley_demux::Result<Ticks> {
            Ok(to)
        }

        fn changed(&mut self) -> bool {
            std::mem::take(&mut self.1)
        }
    }

    /// A song that starts at `start`, of which nothing was read yet.
    pub fn feed(start: Ticks) -> Feed {
        let playing = song(AudioCodec::Flac);
        let state = State {
            open: true,
            info: info(&playing),
            queues: queues(&playing),
            playing,
            goal: Some(start),
            from: Some(start),
            position: start,
            ..State::default()
        };
        Feed {
            net: Arc::new(Net::new(Http::new(Arc::new(Nowhere), "test"))),
            plan: Plan { bytes: 1 << 20, ahead: 50 * SECOND, start: SECOND, restart: SECOND },
            kind: Kind::File,
            state: Mutex::new(state),
            wake: Condvar::new(),
            news: Box::new(|_| ()),
        }
    }

    /// A second of it.
    fn second(pts: Ticks) -> Sample {
        Sample {
            track: 1,
            pts,
            dts: None,
            duration: Some(SECOND),
            keyframe: true,
            discontinuity: false,
            trim: (0, 0),
            data: vec![0; 9],
        }
    }

    /// Plays what was read of it.
    fn play(feed: &Feed) {
        while feed.state().queues.iter_mut().flatten().any(|queue| queue.pop().is_some()) {}
    }

    #[test]
    fn a_player_that_doesnt_say_yet_where_it_started_is_read_for() {
        let start = 3000 * SECOND;
        let feed = feed(start);
        assert_eq!(feed.starting(0, Some(0)), start);
        push(&mut feed.state(), second(start));
        assert_eq!(feed.at(0), SECOND);
        assert!(!feed.full(&feed.state()), "a second isn't enough");
        assert_eq!(feed.at(start + SECOND / 2), SECOND / 2);
    }

    #[test]
    fn a_jump_back_to_the_start_is_read_again_once_that_went() {
        let feed = feed(0);
        feed.starting(0, Some(0));
        (0..60).for_each(|n| push(&mut feed.state(), second(n * SECOND)));
        play(&feed);
        feed.at(10 * SECOND);
        feed.go(0);
        assert!(feed.state().jump.is_none(), "it is held yet");
        play(&feed);
        feed.at(60 * SECOND);
        feed.go(SECOND);
        assert_eq!(feed.state().jump.map(|jump| jump.to), Some(SECOND));
        // The player starts there while that is read: once is enough.
        feed.state().jump = None;
        assert_eq!(feed.starting(0, Some(SECOND)), SECOND);
        assert!(feed.state().jump.is_none());
    }

    #[test]
    fn a_jump_past_a_change_of_format_is_read_and_so_is_one_back() {
        let (before, after) = (song(AudioCodec::Flac), song(AudioCodec::Aac));
        let feed = feed(0);
        feed.starting(0, Some(0));
        (0..60).for_each(|n| push(&mut feed.state(), second(n * SECOND)));
        let mut demuxer = Changing(info(&after), true);
        feed.came(&mut demuxer, Some(second(60 * SECOND)));
        feed.go(100 * SECOND);
        assert_eq!(feed.state().jump.take().map(|jump| jump.to), Some(100 * SECOND), "it isn't held");
        // There the demuxer says nothing new: it was in that format already. It is at the keyframe
        // before.
        feed.came(&mut demuxer, Some(second(97 * SECOND)));
        assert!(feed.state().queues.iter().flatten().all(Queue::dry), "the player's source can't take it");
        assert!(feed.renew());
        assert_eq!((feed.start(), feed.playing()), (100 * SECOND, after));
        // The source before starts there only now, and the next one at its beginning.
        assert_eq!(feed.starting(0, Some(100 * SECOND)), 100 * SECOND);
        assert_eq!(feed.starting(feed.source(), Some(0)), 100 * SECOND);

        feed.go(10 * SECOND);
        feed.state().jump = None;
        feed.came(&mut Changing(info(&before), true), Some(second(9 * SECOND)));
        assert!(feed.renew());
        assert_eq!((feed.start(), feed.playing()), (10 * SECOND, before));
    }

    #[test]
    fn sound_that_isnt_decoded_keeps_its_speed() {
        let speed = |codec| song(codec).speed(1.5);
        assert_eq!([AudioCodec::Aac, AudioCodec::Eac3].map(speed), [1.5, 1.5]);
        assert_eq!([AudioCodec::TrueHd, AudioCodec::Dts].map(speed), [1.0, 1.0]);
        assert_eq!(Playing::default().speed(1.5), 1.5);
    }
}

//! Intro and credits markers (Skip Intro / Skip Credits).
//!
//! Sources, in the order they are asked:
//! 1. **Chapters** named like an intro or credits ("Opening", "OP", "Intro",
//!    "Ending", "ED", "End Credits", …) give exact times for any video.
//! 2. **TheIntroDB** ([`crate::introdb`]), a community's times for the
//!    episode: one request a file, which is cheaper than the transcoder and
//!    finds what a season holding one episode cannot compare, or a show whose
//!    intro changes every week. Its times are the episode's rather than the
//!    file's, so a different cut's may be a little off; a segment that cannot
//!    fit the file is dropped, and so is an intro that holds a scene
//!    ([`drop_scenes`]). Credits that begin before the episode is over, by
//!    what people say ([`correct_early_credits`]) or by the pictures
//!    ([`wait_for_black`]), are moved to where it is, or dropped: players
//!    would offer the next one over its end. What it doesn't answer is found
//!    below.
//! 3. **Audio fingerprints** of episodes, for what neither answered: an intro
//!    is audio of 12 s to 3 min near the start that other episodes of the
//!    season share, credits are shared audio near the end. The transcoder
//!    computes Chromaprint fingerprints of the first half (at most 10 min) and
//!    the last 35 % (at most 8 min) of each episode; they are cached per file
//!    version, so an episode added later is only compared against cached
//!    data. Each episode is compared with the 8 nearest of its season, then (a
//!    premiere with an intro of its own, a short season) with episodes of the
//!    show's other seasons already fingerprinted: with each version they have,
//!    as a dub may have songs of its own, but never with its own other
//!    versions, which share all of its audio. Intros of the other two
//!    that aren't as long as the season's are compared with those
//!    ([`MarkerService::fit_intros`]): some stop before the opening does, and
//!    some take part of a scene along.
//! 4. **Key frames**, for credits no other episode shares (a different song
//!    every week): the last stretch of text on black near the end, as
//!    Plex and Jellyfin's Intro Skipper find them. They also settle where
//!    shared credits that stop before the end of the file end, since
//!    players offer the next episode only at credits that run to the end,
//!    and so does the subtitles' timing: credits no one speaks after run to
//!    the end.
//!
//! A single background worker analyses one season at a time after library
//! scans (and on demand), at low priority and pausing while anything plays:
//! a playback that starts stops the request under way (it is made again at
//! the worker's next turn). A season being watched goes first, during
//! playback (the transcoder holds it back while a playback starts), one
//! request at a time: the episodes playing before the rest of it, and their
//! players are told when they have markers. No file is read while something
//! is being transcoded (a playback's or a download's): the transcoder pauses
//! what it was making until it is done. Seasons an
//! administrator asks for go next; then those of shows likely to be watched
//! soon, and the rest of the libraries at the hours [`crate::schedule`]
//! gives library work.

#[cfg(test)]
mod eval;
pub mod matcher;

use std::collections::{HashMap, HashSet, VecDeque};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use parking_lot::Mutex;
use pley_transcoder_api::{
    Chapter, Cue, CuesSource, FingerprintRequest, FrameStats, Frames, FramesRequest, MediaInfo, MediaStream,
    StreamKind, is_text_subtitle_codec,
};
use regex::Regex;
use serde::Serialize;
use tokio::sync::Notify;
use tokio_util::sync::CancellationToken;

use crate::db::Db;
use crate::events::{EventBus, ServerEvent};
use crate::introdb::{self, Address, Answer, Lookup, Segment};
use crate::library::{LibraryKind, get_library};
use crate::playback::{QUIET_BEFORE_BACKGROUND_SECS, Sessions};
use crate::schedule::{self, Class, Scheduler};
use crate::settings::SettingsStore;
use crate::transcoder::{TRANSCODING_LOOK, Transcoder, TranscoderError};
use crate::util::now;
use matcher::{MatchParams, consensus, shared_run};

/// Bump when detection improves so every file is analyzed again.
pub const ALGORITHM_VERSION: i64 = 3;
/// How long TheIntroDB's answer for a file is used before it is asked again:
/// its timestamps are the episode's, which don't change with the file. An
/// answer of none is asked again after it on a later scan, since the
/// community may have added the episode since.
const INTRODB_TTL_SECS: i64 = 30 * 24 * 60 * 60;
/// What TheIntroDB takes for an intro (its own rules, wider than Pley's
/// detection, which has only audio to go on).
const INTRODB_INTRO_MIN_MS: i64 = 5_000;
const INTRODB_INTRO_MAX_MS: i64 = 5 * 60_000;
/// The shortest credits it takes, and how long before the end of the file they
/// may start: it has some at the very beginning, or minutes into the story.
const INTRODB_CREDITS_MIN_MS: i64 = 5_000;
const INTRODB_CREDITS_MAX_MS: i64 = 10 * 60_000;
/// This many episodes of a season with credits at the very same millisecond
/// were given one start for all of them, not each its own. As many show how
/// its episodes end.
const INTRODB_COPIES: usize = 3;
/// Such a start may be a guess, unless subtitles say otherwise, where it leaves
/// more than one in this many parts of the episode: credits a few minutes long
/// are common in one of an hour, half a minute isn't in one of seven.
const INTRODB_GUESS_PART: i64 = 20;
/// An episode that isn't over is spoken in this soon after its credits are
/// said to begin. What is said later may be a scene within or after them.
const SPEAKS_ON_MS: i64 = 30_000;
/// Up Next's countdown, in every app: credits that begin this much too soon
/// cut nothing off the episode.
const COUNTDOWN_MS: i64 = 10_000;
/// The episode as TheIntroDB is asked for it, in a query over `f` (the file),
/// `e` (its episode), `s` (the season) and `sh` (the show): the show's ids, the
/// episode's numbers and the file's length. A show matched again, or given its
/// ids only later, makes it another episode, to ask about again.
macro_rules! introdb_episode {
    () => {
        "printf('%s/%s/%s/%s/%s/%s', sh.tvdb_id, sh.tmdb_id, sh.imdb_id, s.idx, e.idx, f.duration_ms)"
    };
}
/// Whether TheIntroDB still owes a file something, in a query over
/// [`introdb_episode!`]'s tables, `a` (the file's analysis) and `l`
/// (TheIntroDB's kept answer), with two values: whether it can be asked now,
/// and the oldest answer of none still trusted. A file it has given all it
/// can for another episode or none, answered none for a month ago, or answered
/// since (an analysis that was put off), while the show has an id to ask with.
const INTRODB_OWED: &str = concat!(
    "(? AND (sh.tvdb_id > 0 OR sh.tmdb_id > 0 OR sh.imdb_id LIKE 'tt%')
        AND (a.introdb IS NOT ",
    introdb_episode!(),
    " OR (l.status IN ('none', 'unknown') AND l.fetched_at < ?)
             OR (l.status = 'found' AND l.fetched_at > a.analyzed_at)))"
);
/// Episodes each episode is compared with (the nearest ones in the season).
const NEIGHBORS: usize = 8;
/// Episodes of the show's other seasons compared with one its own season
/// shares nothing with (cached fingerprints only).
const OTHER_SEASONS: usize = 6;
const INTRO_MIN_SECONDS: f64 = 12.0;
const INTRO_MAX_MS: i64 = 3 * 60_000;
/// Intros this close in length agree on it…
const INTRO_AGREES_MS: i64 = 2_000;
/// …and one this much shorter or longer than [`INTRODB_COPIES`] or more agree
/// on may not be just the opening ([`odd_intros`]).
const INTRO_ODD_MS: i64 = 3_000;
/// Episodes with an intro as long such a one is compared with (the nearest).
const INTRO_PEERS: usize = 3;
/// What is compared of their openings begins this long before the intro, and
/// ends as long after it, or after the length they agree on.
const INTRO_AROUND_MS: i64 = 20_000;
const CREDITS_MIN_SECONDS: f64 = 15.0;
/// The shortest marker shared audio leaves, once trimmed to the file.
const MARKER_MIN_MS: i64 = 10_000;
/// The last matching fingerprint value is computed from audio that starts
/// about this long before the shared audio ends.
const END_PADDING_MS: i64 = 1_300;
/// The first match usually starts before the shared audio (its analysis
/// window still overlaps the audio before): about a second, measured
/// against chapter-marked intros.
const START_OFFSET_MS: i64 = 1_000;
/// A match ending this close to the end of the other fingerprint was cut
/// short by it rather than by the audio.
const TRUNCATION_MS: f64 = 3_000.0;
/// Credits ending this close to the end of the file run to the end: nothing
/// that short after them is a scene of its own (credits are at least as
/// long), only a studio's logo, a channel's promo or black. They end at the
/// end of the file, and players offer the next episode when they begin.
pub const CREDITS_TAIL_MS: i64 = 15_000;
/// A key frame is a page of credits when this share (%) of its pixels is
/// near black…
const PAGE_BLACK: f32 = 85.0;
/// …and surely a picture under this one: dense text leaves more.
const PICTURE_BLACK: f32 = 75.0;
/// Luma range of a page with text on it…
const PAGE_TEXT: f32 = 60.0;
/// …and of one on pure black, where nothing else is: a card fading in or out.
const PAGE_FAINT_TEXT: f32 = 30.0;
/// Pages this close together belong to the same credits, though a key frame
/// between them isn't a page or is missing: FFmpeg loses one now and then when
/// it decodes nothing else. Encoders place them up to 250 frames apart, which
/// is 10.4 s at 24 a second.
const PAGES_GAP_MS: i64 = 21_000;
/// On-screen credits end at most this long before the end of the file (an
/// after-credits scene); a dark stretch earlier is part of the episode.
const CREDITS_NEAR_END_MS: i64 = 120_000;
/// A file replaced by one this much longer or shorter at most is still the same
/// cut: another release's sound or subtitles end a little sooner or later.
const SAME_CUT_MS: i64 = 1_000;
/// A subtitle track tells when people speak near the end only if it has
/// this many lines in the minutes before the credits (and the episode isn't
/// over where this many are still to come, [`correct_early_credits`])…
const SPEECH_LINES: usize = 3;
/// …this long before them (a full track, not a forced one that is quiet).
const SPEECH_BEFORE_MS: i64 = 180_000;
/// Luma of the brightest 10 % of a page of text on pure black: nearly all of
/// it at studio black, not the darkest scene.
const PURE_BLACK_HIGH: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MarkerKind {
    Intro,
    Credits,
}

impl MarkerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MarkerKind::Intro => "intro",
            MarkerKind::Credits => "credits",
        }
    }
}

#[derive(Debug, Clone, Serialize, sqlx::FromRow)]
pub struct Marker {
    pub file_id: i64,
    /// `intro` or `credits`.
    pub kind: String,
    pub start_ms: i64,
    pub end_ms: i64,
    /// `chapter`, `fingerprint`, `frames` or `introdb`.
    pub source: String,
}

impl Marker {
    /// Credits that run to the end of their file (`duration_ms`): players
    /// offer the next episode when they begin, as Plex does at its `final`
    /// credits. Credits that something else follows (an after-credits scene)
    /// only bring Skip Credits.
    pub fn reaches_end(&self, duration_ms: i64) -> bool {
        self.kind == MarkerKind::Credits.as_str() && duration_ms > 0 && duration_ms - self.end_ms <= CREDITS_TAIL_MS
    }
}

/// Markers of every file of an item.
pub async fn for_item(db: &Db, item_id: i64) -> sqlx::Result<Vec<Marker>> {
    sqlx::query_as(
        "SELECT m.file_id, m.kind, m.start_ms, m.end_ms, m.source FROM markers m
         JOIN media_files f ON f.id = m.file_id WHERE f.item_id = ? ORDER BY m.file_id, m.start_ms",
    )
    .bind(item_id)
    .fetch_all(&db.read)
    .await
}

/// Drop the markers of a library's file that its scan finds replaced by a
/// longer or shorter one: another cut, where Skip Credits would jump over some
/// of it until its season is analyzed again, which waits for a quiet time. One
/// as long as before (its subtitles or sound changed, say) keeps them until
/// then.
pub async fn forget_other_cut(
    conn: &mut sqlx::SqliteConnection,
    library_id: i64,
    path: &str,
    (size, mtime): (i64, i64),
    duration_ms: Option<i64>,
) -> sqlx::Result<()> {
    sqlx::query(
        "DELETE FROM markers WHERE file_id IN
             (SELECT id FROM media_files
              WHERE path = ?1 AND library_id = ?2 AND (size != ?3 OR mtime != ?4)
                AND COALESCE(ABS(duration_ms - ?5) > ?6, 1))",
    )
    .bind(path)
    .bind(library_id)
    .bind(size)
    .bind(mtime)
    .bind(duration_ms)
    .bind(SAME_CUT_MS)
    .execute(conn)
    .await?;
    Ok(())
}

/// What the worker is doing, for `/api/activity`.
#[derive(Debug, Clone, Serialize)]
pub struct AnalysisStatus {
    pub item_id: i64,
    pub title: String,
    pub done: u32,
    pub total: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Job {
    /// Queue whatever in the library is not analyzed yet.
    Library(i64),
    Season {
        id: i64,
        force: bool,
    },
    /// Chapters of a movie's files.
    Movie(i64),
}

impl Job {
    /// Whether it waits for the hours of library work: a season a scan
    /// found ([`Class`]). Seasons asked for go at once, and the rest reads
    /// only the database.
    fn scheduled(self) -> bool {
        matches!(self, Job::Season { force: false, .. })
    }
}

pub struct MarkerService {
    db: Db,
    transcoder: Arc<Transcoder>,
    settings: Arc<SettingsStore>,
    sessions: Arc<Sessions>,
    schedule: Arc<Scheduler>,
    events: EventBus,
    introdb: Arc<introdb::IntroDb>,
    cache_dir: PathBuf,
    /// What waits, in the order it came (but see [`MarkerService::next_job`]).
    queue: Mutex<VecDeque<Job>>,
    /// Something was queued.
    more: Notify,
    queued: Mutex<HashSet<Job>>,
    /// Seasons being watched that aren't analyzed yet: before any [`Job`].
    watched: Mutex<VecDeque<i64>>,
    /// Wakes the worker for a season in `watched`.
    wake: Notify,
    /// What library work the job in progress is, if it waits for its hours.
    class: Mutex<Option<Class>>,
    status: Mutex<Option<AnalysisStatus>>,
    /// Canceled when the server shuts down: the worker stops.
    stopping: CancellationToken,
}

/// A media file of an episode, with what analysis needs.
#[derive(Debug, Clone)]
struct EpisodeFile {
    file_id: i64,
    item_id: i64,
    path: String,
    size: i64,
    mtime: i64,
    duration_ms: i64,
    audio_index: Option<i64>,
    chapters: Vec<Chapter>,
    /// Subtitles whose cues say when people speak, if it has any.
    subtitles: Option<CuesSource>,
    /// What TheIntroDB knows the episode as; nothing without an id.
    address: Address,
    /// Whether TheIntroDB has nothing more to give the file: asked, not
    /// needed (chapters gave both markers), or nothing to ask it with. A file
    /// it still owes is analyzed again once it can be asked.
    introdb_done: bool,
    /// The episode as TheIntroDB is asked for it ([`introdb_episode!`]),
    /// recorded with its answer and once it has nothing more to give.
    introdb_episode: String,
    /// Its answer from TheIntroDB is none, and old enough to ask again.
    introdb_stale: bool,
    current: bool,
}

impl EpisodeFile {
    /// Whether its subtitles are text: pictures don't tell a song's words from
    /// what people say.
    fn has_text(&self) -> bool {
        self.subtitles.as_ref().is_some_and(|s| s.text)
    }
}

#[derive(sqlx::FromRow)]
struct EpisodeFileRow {
    file_id: i64,
    item_id: i64,
    path: String,
    size: i64,
    mtime: i64,
    duration_ms: Option<i64>,
    media_info: Option<String>,
    version: Option<i64>,
    analyzed_size: Option<i64>,
    analyzed_mtime: Option<i64>,
    fingerprinted: Option<bool>,
    #[sqlx(default)]
    analyzed_at: Option<i64>,
    /// The show's ids, for TheIntroDB; the movie query selects none.
    #[sqlx(default)]
    show_tvdb_id: Option<i64>,
    #[sqlx(default)]
    show_tmdb_id: Option<i64>,
    #[sqlx(default)]
    show_imdb_id: Option<String>,
    /// The episode's place in its show.
    #[sqlx(default)]
    season_number: Option<i64>,
    #[sqlx(default)]
    episode_number: Option<i64>,
    /// The episode [`EpisodeFile::introdb_done`] was last recorded for.
    #[sqlx(default)]
    introdb_done: Option<String>,
    /// The episode as it is asked for now.
    #[sqlx(default)]
    introdb_episode: Option<String>,
    /// TheIntroDB's kept answer: what it was, and when.
    #[sqlx(default)]
    introdb_status: Option<String>,
    #[sqlx(default)]
    introdb_fetched_at: Option<i64>,
}

impl EpisodeFileRow {
    /// `introdb`: when TheIntroDB can be asked now, the oldest answer of none
    /// still trusted; a file it still owes isn't current.
    fn into_file(self, chromaprint: bool, introdb: Option<i64>) -> Option<EpisodeFile> {
        // A `.strm` file's media is read only to play it ([`crate::strm`]).
        if crate::library::walk::is_strm(std::path::Path::new(&self.path)) {
            return None;
        }
        let duration_ms = self.duration_ms.filter(|d| *d > 0)?;
        let info: Option<MediaInfo> = self.media_info.as_deref().and_then(|j| serde_json::from_str(j).ok());
        let subtitles = dialogue_subtitles(info.as_ref().map_or(&[][..], |i| &i.streams));
        let address = Address {
            tvdb_id: self.show_tvdb_id,
            tmdb_id: self.show_tmdb_id,
            imdb_id: self.show_imdb_id,
            season: self.season_number,
            episode: self.episode_number,
            duration_ms: Some(duration_ms),
        };
        let introdb_stale = !address.is_empty()
            && matches!(self.introdb_status.as_deref(), Some("none" | "unknown"))
            && introdb.zip(self.introdb_fetched_at).is_some_and(|(trusted, fetched)| fetched < trusted);
        let introdb_newer =
            self.introdb_status.as_deref() == Some("found") && self.introdb_fetched_at > self.analyzed_at;
        let episode = self.introdb_episode.unwrap_or_default();
        let introdb_owed = introdb.is_some()
            && !address.is_empty()
            && (self.introdb_done.as_deref() != Some(episode.as_str()) || introdb_stale || introdb_newer);
        let current = self.version.is_some_and(|v| v >= ALGORITHM_VERSION)
            && self.analyzed_size == Some(self.size)
            && self.analyzed_mtime == Some(self.mtime)
            && (self.fingerprinted == Some(true) || !chromaprint)
            && !introdb_owed;
        Some(EpisodeFile {
            file_id: self.file_id,
            item_id: self.item_id,
            path: self.path,
            size: self.size,
            mtime: self.mtime,
            duration_ms,
            audio_index: info.as_ref().and_then(|i| i.default_audio()).map(|a| a.index),
            chapters: info.map(|i| i.chapters).unwrap_or_default(),
            subtitles,
            introdb_done: address.is_empty(),
            introdb_episode: episode,
            introdb_stale,
            address,
            current,
        })
    }
}

/// The subtitles to tell when people speak from: a full embedded track (not
/// forced, nor only signs, songs, foreign parts or commentary), text first,
/// then pictures.
fn dialogue_subtitles(streams: &[MediaStream]) -> Option<CuesSource> {
    let full = |s: &&MediaStream| {
        let title = s.title.as_deref().unwrap_or_default().to_lowercase();
        s.kind == StreamKind::Subtitle
            && !s.forced
            && !["forced", "sign", "song", "foreign", "commentary"].iter().any(|w| title.contains(w))
    };
    let text = streams.iter().filter(full).find(|s| is_text_subtitle_codec(&s.codec)).map(|s| (s.index, true));
    let picture = || {
        streams
            .iter()
            .filter(full)
            .find(|s| ["hdmv_pgs_subtitle", "dvd_subtitle", "dvb_subtitle"].contains(&s.codec.as_str()))
            .map(|s| (s.index, false))
    };
    text.or_else(picture).map(|(index, text)| CuesSource { stream: Some(index), text })
}

const EPISODE_FILES: &str = concat!(
    "SELECT f.id AS file_id, e.id AS item_id, f.path, f.size, f.mtime, f.duration_ms,
        f.media_info, a.version, a.size AS analyzed_size, a.mtime AS analyzed_mtime, a.fingerprinted,
        a.analyzed_at, a.introdb AS introdb_done, ",
    introdb_episode!(),
    " AS introdb_episode, sh.tvdb_id AS show_tvdb_id, sh.tmdb_id AS show_tmdb_id, sh.imdb_id AS show_imdb_id,
        s.idx AS season_number, e.idx AS episode_number, l.status AS introdb_status, l.fetched_at AS introdb_fetched_at
     FROM items e JOIN media_files f ON f.item_id = e.id
     LEFT JOIN items s ON s.id = e.parent_id
     LEFT JOIN items sh ON sh.id = e.grandparent_id
     LEFT JOIN marker_analysis a ON a.file_id = f.id
     LEFT JOIN introdb_lookups l ON l.file_id = f.id"
);

/// What TheIntroDB answered for a file, as it is kept.
#[derive(sqlx::FromRow)]
struct KeptAnswer {
    /// The episode it answered for ([`introdb_episode!`]).
    episode: String,
    fetched_at: i64,
    status: String,
    intro_start_ms: Option<i64>,
    intro_end_ms: Option<i64>,
    credits_start_ms: Option<i64>,
    credits_end_ms: Option<i64>,
}

impl KeptAnswer {
    /// What was answered, as a lookup.
    fn lookup(&self) -> Lookup {
        match self.status.as_str() {
            "found" => {
                let answer = Answer {
                    intro: self.intro_start_ms.map(|start_ms| Segment { start_ms, end_ms: self.intro_end_ms }),
                    credits: self.credits_start_ms.map(|start_ms| Segment { start_ms, end_ms: self.credits_end_ms }),
                };
                if answer.is_empty() { Lookup::None } else { Lookup::Found(answer) }
            }
            "unknown" => Lookup::Unknown,
            _ => Lookup::None,
        }
    }
}

/// Fingerprint of one window of one file.
#[derive(Debug, Clone)]
struct Fp {
    start_ms: i64,
    /// End of the analyzed audio (ms in the file).
    end_ms: i64,
    item_ms: f64,
    data: Vec<u32>,
}

impl Fp {
    /// The part of it from `start_ms` to `end_ms` in the file.
    fn part(&self, start_ms: i64, end_ms: i64) -> Fp {
        let item = |ms: i64| (((ms - self.start_ms) as f64 / self.item_ms) as usize).min(self.data.len());
        let first = item(start_ms.max(self.start_ms));
        Fp {
            start_ms: self.start_ms + (first as f64 * self.item_ms).round() as i64,
            end_ms: end_ms.min(self.end_ms),
            item_ms: self.item_ms,
            data: self.data[first..item(end_ms).max(first)].to_vec(),
        }
    }
}

/// Fingerprinting cannot proceed right now (transcoder gone or lacking
/// Chromaprint): keep what can be done without it.
#[derive(Debug)]
enum FpError {
    Retry(String),
    /// The transcoder can't find the file: its drive may be away.
    Missing(String),
    Unsupported,
    /// A season being watched goes first: this one waits its turn again.
    Preempted,
}

impl MarkerService {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        db: Db,
        transcoder: Arc<Transcoder>,
        settings: Arc<SettingsStore>,
        sessions: Arc<Sessions>,
        schedule: Arc<Scheduler>,
        events: EventBus,
        introdb: Arc<introdb::IntroDb>,
        cache_dir: PathBuf,
        stopping: CancellationToken,
    ) -> Arc<Self> {
        Arc::new(Self {
            db,
            transcoder,
            settings,
            sessions,
            schedule,
            events,
            introdb,
            cache_dir,
            queue: Mutex::default(),
            more: Notify::new(),
            queued: Mutex::default(),
            watched: Mutex::default(),
            wake: Notify::new(),
            class: Mutex::default(),
            status: Mutex::default(),
            stopping,
        })
    }

    /// Start the worker: analyze what is missing shortly after start-up and
    /// after every library scan.
    pub fn start(self: &Arc<Self>) {
        tokio::spawn(self.clone().worker());
        let this = self.clone();
        tokio::spawn(async move {
            let mut events = this.events.subscribe();
            tokio::time::sleep(Duration::from_secs(30)).await;
            this.enqueue_all().await;
            loop {
                match events.recv().await {
                    Ok(ServerEvent::ScanFinished { library_id, .. }) => this.enqueue(Job::Library(library_id)),
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => this.enqueue_all().await,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
        let this = self.clone();
        tokio::spawn(async move {
            let mut events = this.events.subscribe();
            loop {
                match events.recv().await {
                    Ok(ServerEvent::SessionsChanged { .. })
                    | Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                        if let Err(err) = this.watch_playing().await {
                            tracing::warn!("intro/credits detection of what plays: {err:#}");
                        }
                    }
                    Ok(_) => {}
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });
    }

    /// Put the seasons of the episodes playing that aren't analyzed yet
    /// before everything else.
    async fn watch_playing(&self) -> sqlx::Result<()> {
        let files: Vec<i64> = self.sessions.active().iter().map(|s| s.file_id).collect();
        if files.is_empty() || !self.settings.get().detect_markers {
            return Ok(());
        }
        let sql = format!(
            "SELECT DISTINCT e.parent_id FROM items e
             JOIN media_files f ON f.item_id = e.id
             LEFT JOIN marker_analysis a ON a.file_id = f.id
             LEFT JOIN items s ON s.id = e.parent_id
             LEFT JOIN items sh ON sh.id = e.grandparent_id
             LEFT JOIN introdb_lookups l ON l.file_id = f.id
             WHERE f.id IN ({}) AND e.kind = 'episode' AND e.parent_id IS NOT NULL AND f.duration_ms > 0
               AND f.link_size IS NULL
               AND (a.file_id IS NULL OR a.version < ? OR a.size != f.size OR a.mtime != f.mtime
                    OR (a.fingerprinted = 0 AND ?) OR {INTRODB_OWED})",
            vec!["?"; files.len()].join(", ")
        );
        let mut query = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.as_str()));
        for id in &files {
            query = query.bind(id);
        }
        let seasons: Vec<i64> = query
            .bind(ALGORITHM_VERSION)
            .bind(self.chromaprint())
            .bind(self.introdb_ready())
            .bind(now() - INTRODB_TTL_SECS)
            .fetch_all(&self.db.read)
            .await?;
        let mut watched = self.watched.lock();
        for id in seasons {
            if !watched.contains(&id) {
                watched.push_back(id);
                // The worker, idle or waiting to fingerprint something else.
                self.wake.notify_waiters();
                self.wake.notify_one();
            }
        }
        Ok(())
    }

    pub fn status(&self) -> Option<AnalysisStatus> {
        self.status.lock().clone()
    }

    /// Analyze an item again: a movie, or every episode of an episode's
    /// season, a season or a show.
    pub async fn analyze_item(&self, item_id: i64, kind: &str) -> sqlx::Result<bool> {
        match kind {
            "movie" => self.enqueue(Job::Movie(item_id)),
            "episode" => {
                let season: Option<i64> = sqlx::query_scalar("SELECT parent_id FROM items WHERE id = ?")
                    .bind(item_id)
                    .fetch_one(&self.db.read)
                    .await?;
                let Some(season) = season else { return Ok(false) };
                self.enqueue(Job::Season { id: season, force: true });
            }
            "season" => self.enqueue(Job::Season { id: item_id, force: true }),
            "show" => {
                let seasons: Vec<i64> =
                    sqlx::query_scalar("SELECT id FROM items WHERE parent_id = ? AND kind = 'season' ORDER BY idx")
                        .bind(item_id)
                        .fetch_all(&self.db.read)
                        .await?;
                for id in seasons {
                    self.enqueue(Job::Season { id, force: true });
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn enqueue(&self, job: Job) {
        if self.queued.lock().insert(job) {
            self.queue.lock().push_back(job);
            self.more.notify_one();
        }
    }

    /// Queue a season put off again, before the rest: its fingerprints made
    /// so far are cached, so it is soon done once its turn comes.
    fn put_off(&self, job: Job) {
        if self.queued.lock().insert(job) {
            self.queue.lock().push_front(job);
            self.more.notify_one();
        }
    }

    /// Seasons waiting for intro and credits detection.
    pub fn pending(&self) -> usize {
        self.queue.lock().iter().filter(|job| matches!(job, Job::Season { .. })).count()
    }

    /// Look at every movie and show library for what isn't analyzed, or
    /// still waits for TheIntroDB.
    pub async fn enqueue_all(&self) {
        let libraries: Vec<i64> = sqlx::query_scalar("SELECT id FROM libraries WHERE kind IN ('shows', 'movies')")
            .fetch_all(&self.db.read)
            .await
            .unwrap_or_default();
        for id in libraries {
            self.enqueue(Job::Library(id));
        }
    }

    fn chromaprint(&self) -> bool {
        self.transcoder.info().is_some_and(|i| i.capabilities.chromaprint)
    }

    /// Analyses what is queued until the server shuts down, which drops the
    /// job in progress (it would only fail without the database and the
    /// transcoder; its season is analyzed again next time).
    async fn worker(self: Arc<Self>) {
        let stopping = self.stopping.clone();
        tokio::select! {
            () = stopping.cancelled() => {}
            () = self.work() => {}
        }
    }

    async fn work(&self) {
        loop {
            // A season being watched first.
            let watched = self.watched.lock().pop_front();
            let (job, class) = match watched {
                Some(id) => (Job::Season { id, force: false }, None),
                None => match self.next_job().await {
                    Some(next) => next,
                    None => {
                        // Until something is queued, a season is watched, a
                        // playback starts or ends, new libraries are done
                        // filling in, or a look again (the hours, the
                        // processors).
                        tokio::select! {
                            () = self.more.notified() => {}
                            () = self.wake.notified() => {}
                            () = self.sessions.changed() => {}
                            () = self.schedule.let_go() => {}
                            () = tokio::time::sleep(schedule::LOOK) => {}
                        }
                        continue;
                    }
                },
            };
            if watched.is_none() {
                self.queued.lock().remove(&job);
            }
            if !self.settings.get().detect_markers {
                continue;
            }
            *self.class.lock() = class;
            let result = match job {
                Job::Library(id) => self.library(id).await,
                Job::Season { id, force } => self.season(id, force, watched.is_some()).await,
                Job::Movie(id) => self.movie(id).await,
            };
            *self.status.lock() = None;
            if let Err(err) = result {
                tracing::warn!("intro/credits detection ({job:?}) failed: {err:#}");
            }
        }
    }

    /// The job to do next, if one may begin now: first one that doesn't
    /// wait for library work's hours ([`Job::scheduled`]), then a season of
    /// a show likely to be watched soon, then the rest (see
    /// [`Scheduler::turn`]); with the [`Class`] of a season that does.
    async fn next_job(&self) -> Option<(Job, Option<Class>)> {
        {
            let mut queue = self.queue.lock();
            if let Some(at) = queue.iter().position(|job| !job.scheduled()) {
                return queue.remove(at).map(|job| (job, None));
            }
            if queue.is_empty() {
                return None;
            }
        }
        self.schedule.turn(Class::Soon).ok()?;
        let soon = self.schedule.soon().await;
        let later = self.schedule.turn(Class::Later).is_ok();
        let mut queue = self.queue.lock();
        let likely = queue.iter().position(|job| matches!(job, Job::Season { id, .. } if soon.seasons.contains(id)));
        match likely {
            Some(at) => queue.remove(at).map(|job| (job, Some(Class::Soon))),
            None if later => queue.pop_front().map(|job| (job, Some(Class::Later))),
            None => None,
        }
    }

    async fn library(&self, library_id: i64) -> anyhow::Result<()> {
        let Some(lib) = get_library(&self.db, library_id).await? else { return Ok(()) };
        // Make sure probing data is there (the transcoder reports Chromaprint support).
        if !self.transcoder.is_available() {
            self.transcoder.wait_ready(Duration::from_secs(60)).await;
        }
        let chromaprint = self.chromaprint();
        // A mixed library holds both.
        if lib.is_mixed() || lib.kind() == LibraryKind::Shows {
            let sql = format!(
                "SELECT DISTINCT e.parent_id FROM items e
                 JOIN media_files f ON f.item_id = e.id
                 LEFT JOIN marker_analysis a ON a.file_id = f.id
                 LEFT JOIN items s ON s.id = e.parent_id
                 LEFT JOIN items sh ON sh.id = e.grandparent_id
                 LEFT JOIN introdb_lookups l ON l.file_id = f.id
                 WHERE e.library_id = ? AND e.kind = 'episode' AND e.parent_id IS NOT NULL AND f.duration_ms > 0
                   AND f.link_size IS NULL
                   AND (a.file_id IS NULL OR a.version < ? OR a.size != f.size OR a.mtime != f.mtime
                        OR (a.fingerprinted = 0 AND ?) OR {INTRODB_OWED})",
            );
            let seasons: Vec<i64> = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(library_id)
                .bind(ALGORITHM_VERSION)
                .bind(chromaprint)
                .bind(self.introdb_ready())
                .bind(now() - INTRODB_TTL_SECS)
                .fetch_all(&self.db.read)
                .await?;
            for id in seasons {
                self.enqueue(Job::Season { id, force: false });
            }
        }
        if lib.is_mixed() || lib.kind() == LibraryKind::Movies {
            let movies: Vec<i64> = sqlx::query_scalar(
                "SELECT DISTINCT f.item_id FROM media_files f
                 JOIN items i ON i.id = f.item_id
                 LEFT JOIN marker_analysis a ON a.file_id = f.id
                 WHERE f.library_id = ? AND i.kind = 'movie' AND f.link_size IS NULL
                   AND (a.file_id IS NULL OR a.version < ? OR a.size != f.size OR a.mtime != f.mtime)",
            )
            .bind(library_id)
            .bind(ALGORITHM_VERSION)
            .fetch_all(&self.db.read)
            .await?;
            for id in movies {
                self.movie(id).await?;
            }
        }
        Ok(())
    }

    /// Movies: chapter markers only (there is nothing to compare with).
    async fn movie(&self, item_id: i64) -> anyhow::Result<()> {
        let rows: Vec<EpisodeFileRow> = sqlx::query_as(
            "SELECT f.id AS file_id, f.item_id, f.path, f.size, f.mtime, f.duration_ms, f.media_info,
                    a.version, a.size AS analyzed_size, a.mtime AS analyzed_mtime, a.fingerprinted
             FROM media_files f LEFT JOIN marker_analysis a ON a.file_id = f.id WHERE f.item_id = ?",
        )
        .bind(item_id)
        .fetch_all(&self.db.read)
        .await?;
        let found: Vec<(EpisodeFile, Vec<Found>)> = rows
            .into_iter()
            .filter_map(|r| r.into_file(false, None))
            .map(|f| {
                let markers = chapter_markers(&f.chapters, f.duration_ms);
                (f, markers)
            })
            .collect();
        self.save(&found, true).await
    }

    /// Analyze a season. `watched`: it plays, so it runs during playback, the
    /// episodes playing first, and players are told about new markers.
    async fn season(&self, season_id: i64, force: bool, watched: bool) -> anyhow::Result<()> {
        let chromaprint = self.chromaprint();
        let season = self.episode_files("e.parent_id = ?", season_id, chromaprint).await?;
        if season.is_empty() || (!force && season.iter().all(|f| f.current)) {
            return Ok(());
        }
        let title: Option<String> = sqlx::query_scalar(
            "SELECT COALESCE(sh.title || ' — ', '') || s.title FROM items s LEFT JOIN items sh ON sh.id = s.parent_id
             WHERE s.id = ?",
        )
        .bind(season_id)
        .fetch_optional(&self.db.read)
        .await?;
        let show: Option<i64> = sqlx::query_scalar("SELECT parent_id FROM items WHERE id = ?")
            .bind(season_id)
            .fetch_one(&self.db.read)
            .await?;
        let whole_show = match show {
            Some(show) => self.episode_files("e.grandparent_id = ?", show, chromaprint).await?,
            None => season.clone(),
        };
        // Single-episode seasons borrow neighbors from the rest of the show.
        let alone = season.iter().all(|f| f.item_id == season[0].item_id);
        let pool = if alone { whole_show.clone() } else { season.clone() };
        // Episodes of other seasons, for what the season shares nothing of.
        let elsewhere: Vec<EpisodeFile> =
            whole_show.into_iter().filter(|f| !season.iter().any(|s| s.file_id == f.file_id)).collect();

        // Chapters first, then TheIntroDB, then fingerprints and key frames
        // for what those two don't cover: the network is cheaper than the
        // transcoder, and a season it answers for needs no fingerprints at all.
        let mut found = from_chapters(&season);
        self.introdb_fill(&mut found).await;
        // What is known now, before any file is read.
        self.add(season_id, &found, watched).await?;
        // The episodes playing first: their players get markers sooner.
        let playing: HashSet<i64> =
            if watched { self.sessions.active().iter().map(|s| s.file_id).collect() } else { HashSet::new() };
        let (first, rest): (Vec<usize>, Vec<usize>) =
            (0..found.len()).partition(|&i| playing.contains(&found[i].0.file_id));
        // Recorded so files are fingerprinted once Chromaprint becomes available.
        let mut fingerprinted = chromaprint;
        if chromaprint {
            *self.status.lock() = Some(AnalysisStatus {
                item_id: season_id,
                title: title.clone().unwrap_or_default(),
                done: 0,
                total: 0,
            });
            // Checking what TheIntroDB gave may read the whole season: an
            // intro it doesn't have for what plays is wanted sooner.
            if !first.is_empty() && found.iter().any(|(_, markers)| introdb_credits(markers).is_some()) {
                match self.detect(&pool, &elsewhere, &mut found, &first, watched).await {
                    Ok(()) => self.add(season_id, &found, watched).await?,
                    Err(FpError::Unsupported) => {}
                    Err(why) => {
                        self.postpone(why, season_id, force, watched);
                        return Ok(());
                    }
                }
            }
        }
        if let Err(why) = self.check_introdb(&mut found, watched).await {
            self.postpone(why, season_id, force, watched);
            return Ok(());
        }
        if chromaprint {
            for targets in [first, rest] {
                if targets.is_empty() {
                    continue;
                }
                match self.detect(&pool, &elsewhere, &mut found, &targets, watched).await {
                    Ok(()) => {}
                    Err(FpError::Unsupported) => {
                        fingerprinted = false;
                        break;
                    }
                    Err(why) => {
                        self.postpone(why, season_id, force, watched);
                        return Ok(());
                    }
                }
                if watched && targets.len() < found.len() {
                    // Not recorded as fingerprinted: their intros may go on
                    // as far as the season's, once those are known.
                    let done: Vec<_> = targets.iter().map(|&i| found[i].clone()).collect();
                    self.save(&done, false).await?;
                    self.announce(season_id).await?;
                }
            }
        }
        if fingerprinted {
            match self.fit_intros(&mut found, watched).await {
                Ok(()) => {}
                Err(FpError::Unsupported) => fingerprinted = false,
                Err(why) => {
                    self.postpone(why, season_id, force, watched);
                    return Ok(());
                }
            }
        }
        self.save(&found, fingerprinted).await?;
        if watched {
            self.announce(season_id).await?;
        }
        let intros = found.iter().filter(|(_, m)| m.iter().any(|m| m.kind == MarkerKind::Intro)).count();
        let credits = found.iter().filter(|(_, m)| m.iter().any(|m| m.kind == MarkerKind::Credits)).count();
        tracing::info!(
            "{}: intro found in {intros}/{n} episodes, credits in {credits}/{n}",
            title.as_deref().unwrap_or("season"),
            n = found.len()
        );
        Ok(())
    }

    /// A season whose files couldn't be read now is left for later instead of
    /// being recorded as analyzed: to its next turn when another goes first
    /// (what was read is cached, so nothing is lost), else to the next scan.
    fn postpone(&self, why: FpError, season_id: i64, force: bool, watched: bool) {
        match why {
            // After the others being watched.
            FpError::Preempted if watched => {
                let mut seasons = self.watched.lock();
                if !seasons.contains(&season_id) {
                    seasons.push_back(season_id);
                }
            }
            FpError::Preempted => self.put_off(Job::Season { id: season_id, force }),
            FpError::Retry(why) | FpError::Missing(why) => {
                tracing::info!("intro/credits detection postponed: {why}");
            }
            FpError::Unsupported => {}
        }
    }

    /// Whether TheIntroDB is asked now: turned on, reachable in this build,
    /// and not asking Pley to wait.
    fn introdb_ready(&self) -> bool {
        self.settings.get().introdb && self.introdb.asks() && !self.introdb.paused()
    }

    /// Ask TheIntroDB for what the season's chapters left it without (see
    /// [`crate::introdb`]), before any fingerprint work: one request an
    /// episode at most, and none for an episode whose answer is still kept.
    /// Once it can't be asked (offline, asked to wait, shutting down), the
    /// rest of the season isn't asked either: what it answered before serves,
    /// and the other files stay owed and are analyzed again after a later scan.
    async fn introdb_fill(&self, found: &mut [(EpisodeFile, Vec<Found>)]) {
        let on = self.settings.get().introdb;
        let mut ready = self.introdb_ready();
        for (file, markers) in found.iter_mut() {
            let wanted: Vec<MarkerKind> = [MarkerKind::Intro, MarkerKind::Credits]
                .into_iter()
                .filter(|kind| !markers.iter().any(|m| m.kind == *kind))
                .collect();
            if wanted.is_empty() || file.address.is_empty() {
                file.introdb_done = true;
                // Its old answer of none would have it analyzed again on
                // every scan, for nothing.
                if file.introdb_stale {
                    self.forget_answer(file.file_id).await;
                }
                continue;
            }
            if !on {
                continue;
            }
            ready &= !self.stopping.is_cancelled();
            let answer = match self.introdb_answer(file, &mut ready).await {
                Lookup::Found(answer) => answer,
                Lookup::None | Lookup::Unknown => {
                    file.introdb_done = true;
                    continue;
                }
                Lookup::Unavailable => continue,
            };
            file.introdb_done = true;
            for kind in wanted {
                let segment = match kind {
                    MarkerKind::Intro => answer.intro,
                    MarkerKind::Credits => answer.credits,
                };
                markers.extend(introdb_marker(kind, segment, file.duration_ms));
            }
        }
    }

    /// Check what TheIntroDB gave. Of the intros no other episodes back up
    /// ([`lone_intros`]), those that hold a scene go ([`drop_scenes`]). The
    /// credits it begins before the episode is over are corrected
    /// ([`correct_early_credits`], [`wait_for_black`]). What goes is looked for
    /// as if it had none.
    ///
    /// A transcoder that is away fails the check, so the season is analyzed
    /// later. A file that isn't found (its drive may be away) stays owed what
    /// TheIntroDB has, and goes without its credits, which aren't kept
    /// unchecked.
    async fn check_introdb(&self, found: &mut [(EpisodeFile, Vec<Found>)], watched: bool) -> Result<(), FpError> {
        let mut within: Vec<Option<Within>> = found.iter().map(|_| None).collect();
        for i in lone_intros(found) {
            let (file, markers) = &mut found[i];
            let intro = markers.iter().find(|m| m.kind == MarkerKind::Intro);
            // Pictures don't tell a scene from an opening.
            let Some(intro) = intro.filter(|_| file.has_text()) else { continue };
            match self.frames(file, (intro.start_ms, intro.end_ms - intro.start_ms), watched).await {
                Err(FpError::Missing(_)) => file.introdb_done = false,
                shown => within[i] = shown?.and_then(|shown| Within::of(file, intro, &shown)),
            }
        }
        drop_scenes(found, within);
        let mut shown = Vec::with_capacity(found.len());
        for (file, markers) in found.iter_mut() {
            let Some(at) = markers.iter().position(is_introdb_credits) else {
                shown.push(None);
                continue;
            };
            // To the end of the file: what follows them tells too.
            let start_ms = markers[at].start_ms;
            shown.push(match self.frames(file, (start_ms, file.duration_ms - start_ms), watched).await {
                Err(FpError::Missing(why)) => {
                    tracing::debug!("TheIntroDB's credits of {} can't be checked: {why}", file.path);
                    file.introdb_done = false;
                    markers.remove(at);
                    None
                }
                shown => shown?,
            });
        }
        let within = found
            .iter()
            .zip(&shown)
            .map(|((file, markers), shown)| Within::of(file, introdb_credits(markers)?, shown.as_ref()?))
            .collect();
        correct_early_credits(found, within);
        wait_for_black(found, &shown);
        Ok(())
    }

    /// TheIntroDB's answer for a file: the one kept while it is fresh, and for
    /// the same episode, else a new request, which is kept. While it can't be
    /// asked (`ready`, cleared when it turns out so), markers it gave before
    /// are still the episode's.
    async fn introdb_answer(&self, file: &EpisodeFile, ready: &mut bool) -> Lookup {
        let kept = sqlx::query_as::<_, KeptAnswer>(
            "SELECT episode, fetched_at, status, intro_start_ms, intro_end_ms, credits_start_ms, credits_end_ms
             FROM introdb_lookups WHERE file_id = ?",
        )
        .bind(file.file_id)
        .fetch_optional(&self.db.read)
        .await
        .ok()
        .flatten()
        .filter(|kept| kept.episode == file.introdb_episode);
        if let Some(kept) = &kept
            && now() - kept.fetched_at < INTRODB_TTL_SECS
        {
            return kept.lookup();
        }
        let lookup = if *ready { self.introdb.ask(&file.address).await } else { Lookup::Unavailable };
        let (status, answer) = match &lookup {
            Lookup::Found(answer) => ("found", Some(answer)),
            Lookup::None => ("none", None),
            Lookup::Unknown => ("unknown", None),
            // Offline, or asked to wait: nothing is kept, so the next analysis
            // asks again.
            Lookup::Unavailable => {
                *ready = false;
                return kept.map(|kept| kept.lookup()).filter(|l| matches!(l, Lookup::Found(_))).unwrap_or(lookup);
            }
        };
        self.keep_answer(file, status, answer).await;
        lookup
    }

    /// Drop TheIntroDB's kept answer for a file that needs it no more.
    async fn forget_answer(&self, file_id: i64) {
        let deleted =
            sqlx::query("DELETE FROM introdb_lookups WHERE file_id = ?").bind(file_id).execute(&self.db.write).await;
        if let Err(e) = deleted {
            tracing::warn!("could not drop TheIntroDB's answer for file {file_id}: {e}");
        }
    }

    /// Record what TheIntroDB answered, so the next analysis of the season
    /// reads it instead of asking again.
    async fn keep_answer(&self, file: &EpisodeFile, status: &str, answer: Option<&Answer>) {
        let file_id = file.file_id;
        let intro = answer.and_then(|answer| answer.intro);
        let credits = answer.and_then(|answer| answer.credits);
        let written = sqlx::query(
            "INSERT INTO introdb_lookups (file_id, episode, fetched_at, status, intro_start_ms, intro_end_ms,
                 credits_start_ms, credits_end_ms)
             SELECT id, ?, ?, ?, ?, ?, ?, ? FROM media_files WHERE id = ?
             ON CONFLICT(file_id) DO UPDATE SET episode = excluded.episode, fetched_at = excluded.fetched_at,
                 status = excluded.status,
                 intro_start_ms = excluded.intro_start_ms, intro_end_ms = excluded.intro_end_ms,
                 credits_start_ms = excluded.credits_start_ms, credits_end_ms = excluded.credits_end_ms",
        )
        .bind(&file.introdb_episode)
        .bind(now())
        .bind(status)
        .bind(intro.map(|segment| segment.start_ms))
        .bind(intro.and_then(|segment| segment.end_ms))
        .bind(credits.map(|segment| segment.start_ms))
        .bind(credits.and_then(|segment| segment.end_ms))
        .bind(file_id)
        .execute(&self.db.write)
        .await;
        if let Err(e) = written {
            tracing::warn!("could not keep TheIntroDB's answer for file {file_id}: {e}");
        }
    }

    /// Fingerprint matches for what chapters left the episodes `targets`
    /// (indices in `found`) without; then the show's other seasons, and the
    /// key frames for credits.
    async fn detect(
        &self,
        pool: &[EpisodeFile],
        elsewhere: &[EpisodeFile],
        found: &mut [(EpisodeFile, Vec<Found>)],
        targets: &[usize],
        watched: bool,
    ) -> Result<(), FpError> {
        let wanted: Vec<(usize, MarkerKind)> = targets
            .iter()
            .flat_map(|&i| {
                let markers = &found[i].1;
                [MarkerKind::Intro, MarkerKind::Credits]
                    .into_iter()
                    .filter(|kind| !markers.iter().any(|m| m.kind == *kind))
                    .map(move |kind| (i, kind))
            })
            .collect();
        // Which fingerprints are needed: the targets and their neighbors.
        let mut needed: Vec<(usize, MarkerKind)> = Vec::new();
        let mut plans: Vec<(usize, MarkerKind, usize, Vec<Range<usize>>)> = Vec::new();
        let episodes = by_episode(pool);
        for &(i, kind) in &wanted {
            let target = &found[i].0;
            let Some(pos) = pool.iter().position(|p| p.file_id == target.file_id) else { continue };
            let others = neighbours(&episodes, pos);
            // The show's only episode has nothing to be compared with.
            let own = (!others.is_empty()).then_some(pos);
            for p in own.into_iter().chain(others.iter().cloned().flatten()) {
                if !needed.contains(&(p, kind)) {
                    needed.push((p, kind));
                }
            }
            plans.push((i, kind, pos, others));
        }

        if let Some(status) = self.status.lock().as_mut() {
            status.total += needed.len() as u32;
        }
        let fps = self.fingerprints(pool, &needed, watched).await?;
        for (i, kind, pos, others) in plans {
            let target = found[i].0.clone();
            let own = fps.get(&(pos, kind));
            if own.is_none() && !others.is_empty() {
                continue;
            }
            let others = others.into_iter().map(|versions| versions.filter_map(|p| fps.get(&(p, kind))));
            let mut marker = own.and_then(|own| detect_one(own, others, kind, target.duration_ms));
            if let (Some(own), None) = (own, &marker) {
                // Other seasons, as far as they are fingerprinted already.
                let cached: Vec<Vec<Fp>> = by_episode(elsewhere)
                    .into_iter()
                    .map(|versions| {
                        let read = |f: &EpisodeFile| read_cached(&self.cache_path(f, window(kind, f.duration_ms)));
                        elsewhere[versions].iter().filter_map(read).collect::<Vec<_>>()
                    })
                    .filter(|versions| !versions.is_empty())
                    .take(OTHER_SEASONS)
                    .collect();
                marker = detect_one(own, &cached, kind, target.duration_ms);
            }
            if kind == MarkerKind::Credits && marker.as_ref().is_none_or(|m| m.end_ms < target.duration_ms) {
                // Shared audio that stops before the end of the file is
                // settled by the pictures after it; without shared audio the
                // pictures are all there is.
                let window = window(kind, target.duration_ms);
                let end = match self.frames(&target, window, watched).await {
                    // Gone since its audio was read.
                    Err(FpError::Missing(_)) => None,
                    end => end?,
                };
                if let Some(end) = end {
                    marker = credits_from_pictures(marker, &end.frames, end.cues.as_deref(), target.duration_ms);
                }
            }
            found[i].1.extend(marker);
        }
        Ok(())
    }

    /// Fit the intros that aren't as long as the season's ([`odd_intros`]) to
    /// the audio they share with those ([`fit_intro`]).
    async fn fit_intros(&self, found: &mut [(EpisodeFile, Vec<Found>)], watched: bool) -> Result<(), FpError> {
        let (whole_ms, odd) = odd_intros(found);
        for (at, peers) in odd {
            let Some(own) = self.opening(&found[at], whole_ms, watched).await? else { continue };
            let mut others: Vec<Vec<Fp>> = Vec::new();
            for versions in peers {
                let mut read = Vec::new();
                for peer in versions {
                    read.extend(self.opening(&found[peer], whole_ms, watched).await?);
                }
                others.push(read);
            }
            // None could be read: that says nothing about it.
            if others.iter().all(Vec::is_empty) {
                continue;
            }
            let shared: Vec<_> = others.iter().filter_map(|o| shared_with(&own, o, MarkerKind::Intro)).collect();
            let (file, markers) = &mut found[at];
            if let Some(i) = markers.iter().position(|m| m.kind == MarkerKind::Intro) {
                let fitted = fit_intro(markers.remove(i), consensus(&shared), whole_ms, file.duration_ms);
                markers.extend(fitted);
            }
        }
        Ok(())
    }

    /// The fingerprint of an episode's opening: its intro and what is around
    /// it, were it at least `whole_ms` long.
    async fn opening(
        &self,
        (file, markers): &(EpisodeFile, Vec<Found>),
        whole_ms: i64,
        watched: bool,
    ) -> Result<Option<Fp>, FpError> {
        let Some(intro) = markers.iter().find(|m| m.kind == MarkerKind::Intro) else { return Ok(None) };
        let start_ms = (intro.start_ms - INTRO_AROUND_MS).max(0);
        let end_ms = intro.end_ms.max(intro.start_ms + whole_ms) + INTRO_AROUND_MS;
        let end_ms = end_ms.min(file.duration_ms);
        // Part of what was read to look for an intro, if it was.
        let read = read_cached(&self.cache_path(file, window(MarkerKind::Intro, file.duration_ms)));
        match read.filter(|fp| end_ms <= fp.end_ms) {
            Some(fp) => Ok(Some(fp.part(start_ms, end_ms))),
            None => self.fingerprint(file, (start_ms, end_ms - start_ms), watched).await,
        }
    }

    /// Players refetch the items of the season's library (new markers).
    async fn announce(&self, season_id: i64) -> sqlx::Result<()> {
        let library: Option<i64> = sqlx::query_scalar("SELECT library_id FROM items WHERE id = ?")
            .bind(season_id)
            .fetch_optional(&self.db.read)
            .await?;
        if let Some(library_id) = library {
            self.events.send(ServerEvent::LibraryChanged { library_id });
        }
        Ok(())
    }

    async fn episode_files(&self, filter: &str, id: i64, chromaprint: bool) -> sqlx::Result<Vec<EpisodeFile>> {
        let rows: Vec<EpisodeFileRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
            "{EPISODE_FILES} WHERE {filter} AND e.kind = 'episode'
             ORDER BY COALESCE(s.idx, 0), COALESCE(e.idx, 0), e.id, f.id"
        )))
        .bind(id)
        .fetch_all(&self.db.read)
        .await?;
        let introdb = self.introdb_ready().then(|| now() - INTRODB_TTL_SECS);
        Ok(rows.into_iter().filter_map(|r| r.into_file(chromaprint, introdb)).collect())
    }

    /// Fingerprints of `needed` (pool index, window), from the cache or the
    /// transcoder. Files that cannot be fingerprinted are simply missing.
    async fn fingerprints(
        &self,
        pool: &[EpisodeFile],
        needed: &[(usize, MarkerKind)],
        watched: bool,
    ) -> Result<HashMap<(usize, MarkerKind), Fp>, FpError> {
        let mut out = HashMap::new();
        // Two at a time, like the transcoder's own limit; one while it plays,
        // which reads the disk too.
        for chunk in needed.chunks(if watched { 1 } else { 2 }) {
            let mut fetches = Vec::with_capacity(chunk.len());
            for &(i, kind) in chunk {
                fetches.push(self.fingerprint(&pool[i], window(kind, pool[i].duration_ms), watched));
            }
            let results = futures::future::join_all(fetches).await;
            for (&(i, kind), result) in chunk.iter().zip(results) {
                if let Some(fp) = result? {
                    out.insert((i, kind), fp);
                }
            }
            if let Some(status) = self.status.lock().as_mut() {
                status.done += chunk.len() as u32;
            }
        }
        Ok(out)
    }

    /// Where the fingerprint of part of `file` (`(start, length)` in ms) is
    /// cached.
    fn cache_path(&self, file: &EpisodeFile, (start_ms, duration_ms): (i64, i64)) -> PathBuf {
        self.cache_dir.join(format!("{}_{}_{}_{}_{}.fp", file.file_id, file.size, file.mtime, start_ms, duration_ms))
    }

    /// Background work: playback has the machine to itself, except for the
    /// markers of what plays (which the transcoder holds back while a
    /// playback starts). Transcodes come first, even for those: a season being
    /// watched that waits for one lets the others go before it. A season
    /// whose hours end, or that new libraries filling in hold back, is put
    /// off until its next turn (other programs busy
    /// meanwhile only keep the next one from beginning: an external
    /// transcoder on this machine counts as one, fingerprinting this one).
    async fn wait_turn(&self, watched: bool) -> Result<(), FpError> {
        loop {
            let class = if watched { None } else { *self.class.lock() };
            if let Some(Err(schedule::Wait::Hours | schedule::Wait::Scanning)) = class.map(|c| self.schedule.turn(c)) {
                return Err(FpError::Preempted);
            }
            let quiet = watched || self.sessions.quiet_for() >= QUIET_BEFORE_BACKGROUND_SECS;
            if quiet && !self.transcoder.transcoding().await {
                return Ok(());
            }
            if !watched && !self.watched.lock().is_empty() {
                return Err(FpError::Preempted);
            }
            let look = if quiet { TRANSCODING_LOOK } else { Duration::from_secs(15) };
            let woken = tokio::time::timeout(look, self.wake.notified()).await.is_ok();
            if woken && watched && !self.watched.lock().is_empty() {
                return Err(FpError::Preempted);
            }
        }
    }

    /// What `request` answers once it is this work's turn (see
    /// [`MarkerService::wait_turn`]). Library work that a playback starting
    /// interrupts (dropping the request stops the transcoder's FFmpeg) is
    /// asked again at its next turn; the markers of what plays go on. A
    /// transcode beginning meanwhile pauses the transcoder's FFmpeg instead:
    /// held past the request's time, it is asked again too.
    async fn in_turn<T, F: Future<Output = Result<T, TranscoderError>>>(
        &self,
        watched: bool,
        request: impl Fn() -> F,
    ) -> Result<Result<T, TranscoderError>, FpError> {
        loop {
            self.wait_turn(watched).await?;
            let starts = self.sessions.starts();
            tokio::select! {
                result = request() => {
                    let timed_out = matches!(&result, Err(TranscoderError::Http(err)) if err.is_timeout());
                    if !timed_out || !self.transcoder.transcoding().await {
                        return Ok(result);
                    }
                    tracing::debug!("intro/credits detection put off: something is being transcoded");
                }
                () = self.sessions.started_since(starts), if !watched => {
                    tracing::debug!("intro/credits detection put off: a playback is starting");
                }
            }
        }
    }

    /// The key frames of part of `file` (`(start, length)` in ms), and the
    /// cues of its subtitles there, from the cache or the transcoder; `None`
    /// for files without video or a transcoder that can't.
    async fn frames(
        &self,
        file: &EpisodeFile,
        (start_ms, duration_ms): (i64, i64),
        watched: bool,
    ) -> Result<Option<Frames>, FpError> {
        // Named for the subtitles read with them too.
        let subtitles = match &file.subtitles {
            Some(CuesSource { stream: Some(index), text }) => format!("{}{index}", if *text { "t" } else { "p" }),
            _ => "n".to_owned(),
        };
        let cache = self.cache_dir.join(format!(
            "{}_{}_{}_{}_{}_{subtitles}.frames2",
            file.file_id, file.size, file.mtime, start_ms, duration_ms
        ));
        if let Some(frames) = std::fs::read(&cache).ok().and_then(|b| serde_json::from_slice(&b).ok()) {
            return Ok(Some(frames));
        }
        let req = FramesRequest { path: file.path.clone(), start_ms, duration_ms, subtitles: file.subtitles.clone() };
        match self.in_turn(watched, || self.transcoder.frames(&req)).await? {
            Ok(frames) => {
                if let Ok(bytes) = serde_json::to_vec(&frames) {
                    write_cache_file(&self.cache_dir, &cache, file.file_id, &bytes);
                }
                Ok(Some(frames))
            }
            Err(TranscoderError::Api { status: 404, message, .. }) => Err(FpError::Missing(message)),
            Err(TranscoderError::Api { message, .. }) => {
                tracing::debug!("no key frames for {}: {message}", file.path);
                Ok(None)
            }
            Err(err) => Err(FpError::Retry(err.to_string())),
        }
    }

    /// The fingerprint of part of `file` (`(start, length)` in ms), from the
    /// cache or the transcoder; `None` for a file that has none.
    async fn fingerprint(
        &self,
        file: &EpisodeFile,
        (start_ms, duration_ms): (i64, i64),
        watched: bool,
    ) -> Result<Option<Fp>, FpError> {
        let cache = self.cache_path(file, (start_ms, duration_ms));
        if let Some(fp) = read_cached(&cache) {
            return Ok(Some(fp));
        }
        let req = FingerprintRequest { path: file.path.clone(), stream_index: file.audio_index, start_ms, duration_ms };
        match self.in_turn(watched, || self.transcoder.fingerprint(&req)).await? {
            Ok(fp) => {
                let fp = Fp {
                    start_ms: fp.start_ms,
                    end_ms: (start_ms + duration_ms).min(file.duration_ms),
                    item_ms: fp.item_seconds * 1000.0,
                    data: fp.data,
                };
                write_cached(&self.cache_dir, &cache, file.file_id, &fp);
                Ok(Some(fp))
            }
            Err(TranscoderError::Api { status: 400, .. }) => Err(FpError::Unsupported),
            Err(TranscoderError::Api { message, .. }) => {
                // No audio, unreadable file, …: nothing to compare for this one.
                tracing::debug!("no fingerprint for {}: {message}", file.path);
                Ok(None)
            }
            Err(err) => Err(FpError::Retry(err.to_string())),
        }
    }

    /// Give the files of a season that isn't analyzed yet the markers they lack,
    /// and tell the players watching it. Nothing they have goes, and they aren't
    /// recorded as analyzed. TheIntroDB's credits wait for their check: Up Next
    /// comes at them by itself, where Skip Intro only offers.
    async fn add(&self, season_id: i64, found: &[(EpisodeFile, Vec<Found>)], watched: bool) -> sqlx::Result<()> {
        let mut added = 0;
        let mut tx = self.db.write.begin().await?;
        for (file, markers) in found {
            let unchecked = introdb_credits(markers);
            for m in markers.iter().filter(|m| Some(*m) != unchecked) {
                added += insert(&mut tx, file, m, now()).await?;
            }
        }
        tx.commit().await?;
        if watched && added > 0 {
            self.announce(season_id).await?;
        }
        Ok(())
    }

    /// Replace the markers of every analyzed file and record the analysis.
    async fn save(&self, found: &[(EpisodeFile, Vec<Found>)], fingerprinted: bool) -> anyhow::Result<()> {
        let now = now();
        let mut tx = self.db.write.begin().await?;
        for (file, markers) in found {
            sqlx::query("DELETE FROM markers WHERE file_id = ?").bind(file.file_id).execute(&mut *tx).await?;
            for m in markers {
                insert(&mut tx, file, m, now).await?;
            }
            sqlx::query(
                "INSERT INTO marker_analysis (file_id, version, size, mtime, fingerprinted, introdb, analyzed_at)
                 SELECT id, ?, ?, ?, ?, ?, ? FROM media_files WHERE id = ?
                 ON CONFLICT(file_id) DO UPDATE SET version = excluded.version, size = excluded.size,
                    mtime = excluded.mtime, fingerprinted = excluded.fingerprinted, introdb = excluded.introdb,
                    analyzed_at = excluded.analyzed_at",
            )
            .bind(ALGORITHM_VERSION)
            .bind(file.size)
            .bind(file.mtime)
            .bind(fingerprinted)
            .bind(file.introdb_done.then_some(file.introdb_episode.as_str()))
            .bind(now)
            .bind(file.file_id)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Store a marker unless the file has one of its kind: how many were stored.
async fn insert(tx: &mut sqlx::SqliteConnection, file: &EpisodeFile, marker: &Found, now: i64) -> sqlx::Result<u64> {
    // INSERT … SELECT: the file may have been removed or replaced meanwhile.
    let stored = sqlx::query(
        "INSERT INTO markers (file_id, kind, start_ms, end_ms, source, created_at)
         SELECT id, ?, ?, ?, ?, ? FROM media_files WHERE id = ? AND size = ? AND mtime = ?
         ON CONFLICT DO NOTHING",
    )
    .bind(marker.kind.as_str())
    .bind(marker.start_ms)
    .bind(marker.end_ms)
    .bind(marker.source)
    .bind(now)
    .bind(file.file_id)
    .bind(file.size)
    .bind(file.mtime)
    .execute(tx)
    .await?;
    Ok(stored.rows_affected())
}

/// A marker found for a file, before it is stored.
#[derive(Debug, Clone, PartialEq)]
struct Found {
    kind: MarkerKind,
    start_ms: i64,
    end_ms: i64,
    source: &'static str,
}

/// The part of a file fingerprinted to look for `kind`: `(start, length)` in ms.
fn window(kind: MarkerKind, duration_ms: i64) -> (i64, i64) {
    match kind {
        MarkerKind::Intro => (0, (duration_ms / 2).min(10 * 60_000)),
        MarkerKind::Credits => {
            let len = (duration_ms * 35 / 100).min(8 * 60_000);
            (duration_ms - len, len)
        }
    }
}

/// Where each episode's files are in `files`, which has an episode's versions
/// one after the other ([`MarkerService::episode_files`]).
fn by_episode(files: &[EpisodeFile]) -> Vec<Range<usize>> {
    let mut end = 0;
    let versions = files.chunk_by(|a, b| a.item_id == b.item_id);
    versions
        .map(|versions| {
            let start = end;
            end += versions.len();
            start..end
        })
        .collect()
}

/// Up to [`NEIGHBORS`] other `episodes` ([`by_episode`]) than the one with the
/// file at `pos`, nearest first. Not its own other versions: they share all of
/// its audio, not only an intro and credits.
fn neighbours(episodes: &[Range<usize>], pos: usize) -> Vec<Range<usize>> {
    let Some(own) = episodes.iter().position(|versions| versions.contains(&pos)) else { return Vec::new() };
    nearest(own, episodes.len(), NEIGHBORS).into_iter().map(|at| episodes[at].clone()).collect()
}

/// Up to `count` other positions in a list of `len`, nearest first.
fn nearest(pos: usize, len: usize, count: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for d in 1..len {
        for p in [pos.checked_sub(d), pos.checked_add(d).filter(|p| *p < len)].into_iter().flatten() {
            if out.len() < count {
                out.push(p);
            }
        }
    }
    out
}

/// An episode's marker of `kind` from its fingerprint and other episodes',
/// each by its versions'.
fn detect_one<'a>(
    own: &Fp,
    others: impl IntoIterator<Item: IntoIterator<Item = &'a Fp>>,
    kind: MarkerKind,
    duration_ms: i64,
) -> Option<Found> {
    let candidates: Vec<_> = others.into_iter().filter_map(|versions| shared_with(own, versions, kind)).collect();
    finalize(consensus(&candidates), kind, duration_ms)
}

/// The segment of `own` that another episode shares, by the version of it that
/// shares the most: another's audio may be a dub's.
fn shared_with<'a>(own: &Fp, versions: impl IntoIterator<Item = &'a Fp>, kind: MarkerKind) -> Option<(i64, i64)> {
    versions.into_iter().filter_map(|other| shared_segment(own, other, kind)).max_by_key(|(start, end)| end - start)
}

/// The segment of `own` (in ms within its file) that `other` shares.
fn shared_segment(own: &Fp, other: &Fp, kind: MarkerKind) -> Option<(i64, i64)> {
    let min_seconds = match kind {
        MarkerKind::Intro => INTRO_MIN_SECONDS,
        MarkerKind::Credits => CREDITS_MIN_SECONDS,
    };
    let run = shared_run(&own.data, &other.data, &MatchParams::new(own.item_ms / 1000.0, min_seconds))?;
    let own_at = |i: usize| own.start_ms + (i as f64 * own.item_ms).round() as i64;
    let other_at = |j: usize| other.start_ms + (j as f64 * other.item_ms).round() as i64;
    let start = own_at(run.a.start) + START_OFFSET_MS;
    let mut end = own_at(run.a.end - 1) + END_PADDING_MS;
    // The other fingerprint ended while the audio still matched (its credits
    // run to the end of its file): the shared audio lasts at least until the
    // end of the other's audio, mapped onto this file.
    let tail = (TRUNCATION_MS / other.item_ms).ceil() as usize;
    if run.b.end + tail >= other.data.len() {
        let shift = own_at(run.a.start) - other_at(run.b.start);
        end = end.max(other.end_ms + shift);
    }
    Some((start, end))
}

/// Sanity checks and final boundaries of a fingerprint match.
fn finalize(range: Option<(i64, i64)>, kind: MarkerKind, duration_ms: i64) -> Option<Found> {
    let (start, end) = range?;
    let mut start = start.max(0);
    let mut end = end.min(duration_ms);
    match kind {
        MarkerKind::Intro => {
            if end - start > INTRO_MAX_MS {
                return None;
            }
            // An intro opening the file starts at 0:00 (as Intro Skipper
            // does for starts within 2 s).
            if start <= 2_000 {
                start = 0;
            }
        }
        MarkerKind::Credits => {
            if start < duration_ms / 2 {
                return None;
            }
            if duration_ms - end <= CREDITS_TAIL_MS {
                end = duration_ms;
            }
        }
    }
    (end - start >= MARKER_MIN_MS).then_some(Found { kind, start_ms: start, end_ms: end, source: "fingerprint" })
}

/// An intro's place in the season, and those of the episodes to compare it with,
/// each by its versions.
type OddIntro = (usize, Vec<Vec<usize>>);

/// The intros that may not be just the opening, by their places in `found`:
/// chapters' and TheIntroDB's [`INTRO_ODD_MS`] or more shorter than
/// [`INTRODB_COPIES`] or more episodes agree on, and TheIntroDB's as much
/// longer (chapters are the file's own). Each with the nearest other episodes
/// that agree, by their versions, to compare it with; and how long those are.
fn odd_intros(found: &[(EpisodeFile, Vec<Found>)]) -> (i64, Vec<OddIntro>) {
    let intros: Vec<(usize, i64, &str)> = found
        .iter()
        .enumerate()
        .filter_map(|(i, (_, markers))| {
            let intro = markers.iter().find(|m| m.kind == MarkerKind::Intro)?;
            Some((i, intro.end_ms - intro.start_ms, intro.source))
        })
        .collect();
    let lengths = intros.iter().map(|(_, ms, _)| *ms);
    let Some(whole_ms) = lengths.filter(|ms| intros_as_long(found, *ms) >= INTRODB_COPIES).max() else {
        return (0, Vec::new());
    };
    let whole: Vec<usize> =
        intros.iter().filter(|(_, ms, _)| (ms - whole_ms).abs() <= INTRO_AGREES_MS).map(|&(i, ..)| i).collect();
    let odd = |&&(_, ms, source): &&(usize, i64, &str)| match source {
        "chapter" => whole_ms - ms >= INTRO_ODD_MS,
        "introdb" => (whole_ms - ms).abs() >= INTRO_ODD_MS,
        _ => false,
    };
    let odd = intros.iter().filter(odd).map(|&(at, ..)| {
        let episode = |i: usize| found[i].0.item_id;
        let versions = whole.chunk_by(|&a, &b| episode(a) == episode(b));
        let mut peers: Vec<Vec<usize>> = versions.filter(|v| episode(v[0]) != episode(at)).map(<[_]>::to_vec).collect();
        peers.sort_by_key(|versions| versions.iter().map(|peer| peer.abs_diff(at)).min());
        peers.truncate(INTRO_PEERS);
        (at, peers)
    });
    (whole_ms, odd.collect())
}

/// How many episodes have an intro about `ms` long.
fn intros_as_long(found: &[(EpisodeFile, Vec<Found>)], ms: i64) -> usize {
    let agrees = |m: &Found| m.kind == MarkerKind::Intro && (m.end_ms - m.start_ms - ms).abs() <= INTRO_AGREES_MS;
    let agree = found.iter().filter(|(_, markers)| markers.iter().any(agrees));
    // Episodes by number: one may have several files.
    agree.map(|(file, _)| file.address.episode).collect::<HashSet<_>>().len()
}

/// The intros only TheIntroDB vouches for, by their places in `found`: fewer
/// than [`INTRODB_COPIES`] episodes agree on their length.
fn lone_intros(found: &[(EpisodeFile, Vec<Found>)]) -> Vec<usize> {
    let lone = |m: &Found| {
        m.kind == MarkerKind::Intro
            && m.source == "introdb"
            && intros_as_long(found, m.end_ms - m.start_ms) < INTRODB_COPIES
    };
    (0..found.len()).filter(|&i| found[i].1.iter().any(lone)).collect()
}

/// Fit an intro to the audio it `shared` with the season's, `whole_ms` long.
/// A shorter one goes on to where that ends, at most to their length: some
/// chapters and some of TheIntroDB's times leave the opening's last part, the
/// title, to the episode. Of a longer one only what is shared stays, if
/// anything is: the rest is a scene, which Skip Intro must not take along.
fn fit_intro(intro: Found, shared: Option<(i64, i64)>, whole_ms: i64, duration_ms: i64) -> Option<Found> {
    if intro.end_ms - intro.start_ms > whole_ms {
        return finalize(shared, MarkerKind::Intro, duration_ms);
    }
    let Some((start_ms, end_ms)) = shared else { return Some(intro) };
    let end_ms = end_ms.min(intro.start_ms + whole_ms);
    let goes_on = start_ms < intro.end_ms && end_ms - intro.end_ms > INTRO_AGREES_MS;
    Some(Found { end_ms: if goes_on { end_ms } else { intro.end_ms }, ..intro })
}

/// The credits of a file, from its `shared` audio if any stops before its
/// end, and the key frames and subtitle cues of the end of it
/// ([`settle_credits`], [`credits_from_frames`], [`quiet_to_the_end`]).
/// Key frames that stop before the shared audio begins say nothing about
/// it: it stays as it is. Credits the pictures leave shorter than shared
/// audio may be ([`MARKER_MIN_MS`]) are none: a fade to black between two
/// shots isn't credits.
fn credits_from_pictures(
    shared: Option<Found>,
    frames: &[FrameStats],
    cues: Option<&[Cue]>,
    duration_ms: i64,
) -> Option<Found> {
    if let Some(shared) = &shared
        && !frames.iter().any(|f| f.ms >= shared.start_ms)
    {
        return Some(shared.clone());
    }
    let credits = match shared {
        Some(shared) => settle_credits(shared, frames, duration_ms),
        None => credits_from_frames(frames, duration_ms),
    }?;
    let credits = quiet_to_the_end(credits, frames, cues, duration_ms);
    (credits.end_ms - credits.start_ms >= MARKER_MIN_MS).then_some(credits)
}

/// Credits found from shared audio that stops before the end of the file,
/// settled by the key frames of the end of it. Players offer the next
/// episode when credits that run to the end begin, so credits only do when
/// nothing but credits follows them: a scene after them would be skipped.
///
/// - Key frames of true black (black, or text on black) right after the
///   shared audio are more of the credits: they run on to the first key
///   frame that isn't one. A dark scene isn't true black: it has color or
///   gray in it.
/// - When something else follows them and text on black comes after that,
///   the shared audio was a scene's music (a game show's thinking music, a
///   song two episodes share): the text on black are the credits.
/// - Otherwise they are credits only when text on black, or true black,
///   shows while the shared audio plays, and from there: their music can
///   begin over the last shot of a scene. They stop where the pictures
///   change (an after-credits scene). Shared audio over pictures alone,
///   short of the end, is no proof of credits: none.
fn settle_credits(shared: Found, frames: &[FrameStats], duration_ms: i64) -> Option<Found> {
    let first = frames.partition_point(|f| f.ms <= shared.end_ms);
    let pages = frames[first..].iter().take_while(|f| is_black_page(f)).count();
    let settled = match pages {
        0 => shared,
        _ => Found { end_ms: credits_end(frames, first + pages - 1, duration_ms), ..shared },
    };
    if settled.end_ms == duration_ms {
        return Some(settled);
    }
    // Text on black among the key frames after them, opening on black (text
    // of any color) rather than a dark scene.
    let rest = &frames[first + pages..];
    if let Some(later) = credits_from_frames(rest, duration_ms)
        && rest.iter().any(|f| f.ms == later.start_ms && is_on_black(f))
    {
        return Some(later);
    }
    let on_screen = frames.iter().find(|f| (settled.start_ms..=settled.end_ms).contains(&f.ms) && is_black_page(f))?;
    Some(Found { start_ms: on_screen.ms, ..settled })
}

/// Credits short of the end that no one speaks after run to the end: what
/// follows them is then a channel's promos, a logo or a preview, not a
/// scene. That takes subtitles with people speaking in the minutes before
/// the credits (a full track, near the end), and nothing from the credits
/// on but music and the subtitles' own credits. The credits must also show
/// as text on pure black within [`PAGES_GAP_MS`] of their start: their music
/// can begin over a silent last shot. They then begin there.
fn quiet_to_the_end(credits: Found, frames: &[FrameStats], cues: Option<&[Cue]>, duration_ms: i64) -> Found {
    let Some(cues) = cues else { return credits };
    if credits.end_ms >= duration_ms {
        return credits;
    }
    let before = cues
        .iter()
        .filter(|c| (credits.start_ms - SPEECH_BEFORE_MS..credits.start_ms).contains(&c.start_ms) && is_speech(c))
        .count();
    if before < SPEECH_LINES || cues.iter().any(|c| c.start_ms >= credits.start_ms && !is_music_or_credit(c)) {
        return credits;
    }
    let near = credits.start_ms..=credits.start_ms + PAGES_GAP_MS;
    match frames.iter().find(|f| near.contains(&f.ms) && is_text_page(f)) {
        Some(page) => Found { start_ms: page.ms, end_ms: duration_ms, ..credits },
        None => credits,
    }
}

/// A key frame of text on pure black.
fn is_text_page(f: &FrameStats) -> bool {
    is_black_page(f) && f.yhigh <= PURE_BLACK_HIGH && f.ymax - f.ylow >= PAGE_TEXT
}

static TAGS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>|\{[^}]*\}").unwrap());
/// Lyrics (♪), a music description ("[theme music]"), and the subtitles' own
/// credits ("Synced by …", "Captioned by …").
static MUSIC_OR_CREDIT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)[♪♫]|^\s*#|[\[(][^\])]*(music|song|singing|sings|theme|instrumental)[^\])]*[\])]|subtitles? by|subtitled by|synced|sync by|resync|corrected by|captioned by|captioning|transcribed by|translated by|opensubtitles|addic7ed|www\.|\.(com|org|net)\b",
    )
    .unwrap()
});

/// A cue that isn't music or the subtitles' own credits: after the credits,
/// any of them is a scene (sounds, "[gunshot]", count). Picture subtitles,
/// with no text, all are.
fn is_music_or_credit(cue: &Cue) -> bool {
    MUSIC_OR_CREDIT.is_match(&TAGS.replace_all(&cue.text, ""))
}

/// A line someone says: not music, the subtitles' credits, a sound
/// description ("[door closes]") or a speaker's name alone. Picture
/// subtitles, with no text, count.
fn is_speech(cue: &Cue) -> bool {
    static NOT_SAID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?m)[\[(（【][^\])）】]*[\])）】]|^\s*[\p{Lu} ]+:|-").unwrap());
    if cue.text.is_empty() {
        return true;
    }
    let text = TAGS.replace_all(&cue.text, "");
    !NOT_SAID.replace_all(&text, "").trim().is_empty() && !MUSIC_OR_CREDIT.is_match(&text)
}

/// Where credits whose last page is `frames[last]` end: at the next key
/// frame (an after-credits scene), else at the end of the file, unless the
/// key frames stop farther from it than they are apart (the video stops
/// before the file does). Credits ending [`CREDITS_TAIL_MS`] or less before
/// the end run to it.
fn credits_end(frames: &[FrameStats], last: usize, duration_ms: i64) -> i64 {
    let spacing = last.checked_sub(1).map_or(0, |before| frames[last].ms - frames[before].ms);
    let end = match frames.get(last + 1) {
        Some(next) => next.ms,
        None if duration_ms - frames[last].ms <= spacing.max(CREDITS_TAIL_MS) => duration_ms,
        None => frames[last].ms,
    };
    if duration_ms - end <= CREDITS_TAIL_MS { duration_ms } else { end }
}

/// A key frame that may be a page of credits: mostly near black, as true
/// black always is. Dense text, less of the page near black, doesn't count:
/// by these measures it looks like a dim scene.
fn is_page(f: &FrameStats) -> bool {
    f.black >= PAGE_BLACK || is_black_page(f)
}

/// A key frame of black, or text of any color on it: studio-range luma 16
/// at its darkest tenth and its brightest tenth at most luma 32, so nine
/// tenths of it near black (a dark scene has gray in it).
fn is_on_black(f: &FrameStats) -> bool {
    f.ylow <= 16.5 && f.yhigh <= 32.0
}

/// A key frame of true black, or text on it: on black, with no color.
fn is_black_page(f: &FrameStats) -> bool {
    is_on_black(f) && f.sat <= 4.0
}

/// A page with text on it, not plain black or a dark scene.
fn has_text(f: &FrameStats) -> bool {
    let faint = is_black_page(f) && f.yhigh <= PURE_BLACK_HIGH;
    f.ymax - f.ylow >= if faint { PAGE_FAINT_TEXT } else { PAGE_TEXT }
}

/// Credits as text on black in key frames (sorted by time) of the end of a
/// file: the last stretch of pages at most [`PAGES_GAP_MS`] apart, at least
/// [`CREDITS_MIN_SECONDS`] long, mostly pages and the pages mostly with text,
/// ending near the end of the file. Black stretches without text (a fade
/// between scenes) and dark scenes (no true black) don't count.
fn credits_from_frames(frames: &[FrameStats], duration_ms: i64) -> Option<Found> {
    let shortest = (CREDITS_MIN_SECONDS * 1000.0) as i64;
    let mut best: Option<(usize, usize, i64)> = None;
    let mut i = 0;
    while i < frames.len() {
        if !is_page(&frames[i]) {
            i += 1;
            continue;
        }
        let (first, mut last) = (i, i);
        for (j, f) in frames.iter().enumerate().skip(i + 1) {
            if f.ms - frames[last].ms > PAGES_GAP_MS {
                break;
            }
            if is_page(f) {
                last = j;
            }
        }
        i = last + 1;
        // They begin at the first page on black, text of any color or black,
        // from which pages run on unbroken for the shortest credits (to where
        // they end, when they reach the last page): a dark scene with flashes
        // of black before the roll is the episode's, and so is a night scene
        // between black bars (gray in it). Failing that, at the first page on
        // black from which pages run unbroken to their end, for as long as a
        // marker may be: a short roll after shots cut between cards. Credits
        // with neither keep their first page: a key frame of black just before
        // they end isn't where they begin.
        let end_ms = credits_end(frames, last, duration_ms);
        let on_black_for = |i: usize, min_ms: i64, to_the_end: bool| {
            let run = (i..last).take_while(|&j| is_page(&frames[j + 1])).count();
            let until = if i + run == last { end_ms } else { frames[i + run].ms };
            is_on_black(&frames[i]) && (i + run == last || !to_the_end) && until - frames[i].ms >= min_ms
        };
        let begin = (first..=last)
            .find(|&i| on_black_for(i, shortest, false))
            .or_else(|| (first..=last).find(|&i| on_black_for(i, MARKER_MIN_MS, true)));
        let are_credits = |from: usize| {
            let pages: Vec<&FrameStats> = frames[from..=last].iter().filter(|f| is_page(f)).collect();
            // Black after the last of it, as around a logo, is no scene's.
            let Some(last_text) = pages.iter().rposition(|f| has_text(f)) else { return false };
            let with_text = pages.iter().filter(|f| has_text(f)).count();
            let long = frames[last].ms - frames[from].ms >= shortest;
            long && pages.len() * 2 > last - from && with_text * 2 > last_text
        };
        // All of it, or only from where they begin: a dark scene or a fade to
        // black shortly before them has pages too, but few.
        if are_credits(first) || begin.is_some_and(are_credits) {
            best = Some((begin.unwrap_or(first), last, end_ms));
        }
    }
    let (begin, last, end_ms) = best?;
    let near_end = duration_ms - frames[last].ms <= CREDITS_NEAR_END_MS;
    near_end.then(|| Found { kind: MarkerKind::Credits, start_ms: frames[begin].ms, end_ms, source: "frames" })
}

/// A marker from one of TheIntroDB's segments, when the file can hold it: as
/// long as TheIntroDB takes for what it is, and inside the file, credits near
/// its end. Credits that reach the end of the file bring Up Next, as Pley's
/// own found ones do.
fn introdb_marker(kind: MarkerKind, segment: Option<Segment>, duration_ms: i64) -> Option<Found> {
    let segment = segment?;
    let start_ms = segment.start_ms.max(0);
    let mut end_ms = segment.end_ms.unwrap_or(duration_ms).min(duration_ms);
    let length_ms = end_ms - start_ms;
    let plausible = match kind {
        MarkerKind::Intro => (INTRODB_INTRO_MIN_MS..=INTRODB_INTRO_MAX_MS).contains(&length_ms),
        MarkerKind::Credits => {
            length_ms >= INTRODB_CREDITS_MIN_MS
                && start_ms >= duration_ms / 2
                && duration_ms - start_ms <= INTRODB_CREDITS_MAX_MS
        }
    };
    if !plausible || start_ms >= duration_ms {
        return None;
    }
    if kind == MarkerKind::Credits && duration_ms - end_ms <= CREDITS_TAIL_MS {
        end_ms = duration_ms;
    }
    Some(Found { kind, start_ms, end_ms, source: "introdb" })
}

/// The credits TheIntroDB gave a file, if it did.
fn introdb_credits(markers: &[Found]) -> Option<&Found> {
    markers.iter().find(|m| is_introdb_credits(m))
}

fn is_introdb_credits(marker: &Found) -> bool {
    marker.kind == MarkerKind::Credits && marker.source == "introdb"
}

/// The part of TheIntroDB's credits that tells whether the episode goes on
/// there: their first [`SPEAKS_ON_MS`], or all of them where little more is
/// left.
fn first_part(credits: &Found) -> Range<i64> {
    let first = credits.start_ms + SPEAKS_ON_MS;
    let all = credits.end_ms - first <= CREDITS_TAIL_MS;
    credits.start_ms..if all { credits.end_ms } else { first }
}

/// What a file shows and says within a marker TheIntroDB gave it.
struct Within {
    /// The sentences people say, and when. Only lines that end like one count:
    /// the words of a song rarely do.
    said: HashMap<String, i64>,
    /// Its pages of text on black.
    pages: Vec<i64>,
    /// How long before its end the last line is over.
    quiet_ms: i64,
}

impl Within {
    /// `None` when its subtitles don't tell: they aren't text, or people speak,
    /// but no line ends like a sentence (as in Chinese or Thai).
    fn of(file: &EpisodeFile, marker: &Found, Frames { frames, cues }: &Frames) -> Option<Within> {
        static SENTENCE: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r#"[.!?…。！？؟।][\s"'”“’»)\]」』]*$"#).unwrap());
        let cues = cues.as_ref().filter(|_| file.has_text())?;
        let all = marker.start_ms..marker.end_ms;
        let spoken: Vec<&Cue> = cues.iter().filter(|c| all.contains(&c.start_ms) && is_speech(c)).collect();
        let lines: HashMap<String, i64> =
            spoken.iter().map(|c| (TAGS.replace_all(&c.text, "").trim().to_lowercase(), c.start_ms)).collect();
        let people_speak = lines.len() >= SPEECH_LINES;
        let said: HashMap<String, i64> = lines.into_iter().filter(|(line, _)| SENTENCE.is_match(line)).collect();
        if people_speak && said.is_empty() {
            return None;
        }
        let pages = frames.iter().filter(|f| all.contains(&f.ms) && is_text_page(f)).map(|f| f.ms).collect();
        let last_ms = spoken.iter().map(|c| c.end_ms).max().unwrap_or(marker.start_ms);
        Some(Within { said, pages, quiet_ms: marker.end_ms - last_ms })
    }

    /// Whether people speak on in a part of it: they say [`SPEECH_LINES`] or
    /// more sentences.
    fn spoken(&self, part: &Range<i64>) -> bool {
        self.said.values().filter(|at| part.contains(at)).count() >= SPEECH_LINES
    }
}

/// Forget the sentences other episodes have there too: they are the words of
/// the song they share.
fn forget_shared(found: &[(EpisodeFile, Vec<Found>)], within: &mut [Option<Within>]) {
    // Episodes by number: one may have several files.
    let mut saying: HashMap<String, HashSet<Option<i64>>> = HashMap::new();
    for ((file, _), within) in found.iter().zip(&*within) {
        for line in within.iter().flat_map(|w| w.said.keys()) {
            saying.entry(line.clone()).or_default().insert(file.address.episode);
        }
    }
    for within in within.iter_mut().flatten() {
        within.said.retain(|line, _| saying[line].len() == 1);
    }
}

/// Drop the intros of TheIntroDB that people speak on `within`: they are a
/// scene, a recap or a preview, and the opening may come after it.
fn drop_scenes(found: &mut [(EpisodeFile, Vec<Found>)], mut within: Vec<Option<Within>>) {
    forget_shared(found, &mut within);
    for ((file, markers), within) in found.iter_mut().zip(within) {
        if within.is_some_and(|w| w.spoken(&(0..file.duration_ms))) {
            tracing::debug!("TheIntroDB's intro of {} holds a scene", file.path);
            markers.retain(|m| m.kind != MarkerKind::Intro);
        }
    }
}

/// Correct the credits TheIntroDB begins before the episode is over, or
/// before a scene within or after them. `within`: what is in each file's, if
/// its subtitles tell.
///
/// They begin at the first page of text on black people no longer speak on
/// after. Without one, short ones ([`first_part`]) begin after the last line,
/// and last no longer than nobody speaks at the end of three in four of the
/// season's episodes that are spoken through (at least [`INTRODB_COPIES`]):
/// an episode may end without a word. The others go, as do those it ends
/// before the file does: that end is no better than their start.
///
/// People speak on in credits with [`SPEECH_LINES`] or more sentences. Fewer
/// may be a voice over them, or the episode's last words. A start that
/// [`INTRODB_COPIES`] or more episodes share is early too where it can't be
/// the file's own:
/// - several are spoken through from it, and most of those that could be
///   checked: the others only end without a word;
/// - none is known not to be, and it is a whole second that leaves a long end
///   ([`INTRODB_GUESS_PART`]): a guess for them all;
/// - the file is longer than the others by more than what may follow credits.
fn correct_early_credits(found: &mut [(EpisodeFile, Vec<Found>)], mut within: Vec<Option<Within>>) {
    forget_shared(found, &mut within);
    #[derive(Default)]
    struct Shared {
        lengths: HashMap<Option<i64>, i64>,
        checked: HashSet<Option<i64>>,
        spoken: HashSet<Option<i64>>,
    }
    let mut starts: HashMap<i64, Shared> = HashMap::new();
    // How long nobody speaks at the end of those spoken through.
    let mut quiet: HashMap<Option<i64>, i64> = HashMap::new();
    for ((file, markers), within) in found.iter().zip(&within) {
        let Some(credits) = introdb_credits(markers) else { continue };
        let episode = file.address.episode;
        let shared = starts.entry(credits.start_ms).or_default();
        shared.lengths.insert(episode, file.duration_ms);
        let Some(within) = within else { continue };
        shared.checked.insert(episode);
        let first = first_part(credits);
        if within.spoken(&first) {
            shared.spoken.insert(episode);
            quiet.extend((first.end == credits.end_ms).then_some((episode, within.quiet_ms)));
        }
    }
    let mut quiet: Vec<i64> = quiet.into_values().collect();
    quiet.sort_unstable();
    let usual_quiet = (quiet.len() >= INTRODB_COPIES).then(|| quiet[(quiet.len() - 1) / 4]);
    for ((file, markers), within) in found.iter_mut().zip(&within) {
        let Some(at) = markers.iter().position(is_introdb_credits) else { continue };
        let Found { start_ms, end_ms, .. } = markers[at];
        let short = first_part(&markers[at]).end == end_ms;
        let speaks_on = |from_ms: i64| within.as_ref().is_some_and(|w| w.spoken(&(from_ms..end_ms)));
        let shared = &starts[&start_ms];
        let mut lengths: Vec<i64> = shared.lengths.values().copied().collect();
        lengths.sort_unstable();
        let usual = lengths[lengths.len() / 2];
        let (through, checked) = (shared.spoken.len(), shared.checked.len());
        let guess = start_ms % 1_000 == 0 && (usual - start_ms) * INTRODB_GUESS_PART > usual;
        let wrong = through > 1 && through * 2 > checked || through == checked && guess;
        let copied = lengths.len() >= INTRODB_COPIES;
        if speaks_on(start_ms) || copied && (wrong || file.duration_ms - usual > CREDITS_TAIL_MS) {
            tracing::debug!("TheIntroDB's credits of {} begin before it is over", file.path);
            let page = within.as_ref().and_then(|w| w.pages.iter().copied().find(|&page| !speaks_on(page)));
            let quiet = match within {
                Some(own) => usual_quiet.filter(|_| short).map(|usual| own.quiet_ms.min(usual)),
                None => usual_quiet,
            };
            let after_last_line = quiet.map(|quiet_ms| start_ms.max(end_ms - quiet_ms));
            let long_enough = |start_ms: &i64| end_ms - start_ms >= INTRODB_CREDITS_MIN_MS;
            let begins = page.into_iter().chain(after_last_line).find(long_enough);
            match begins.filter(|_| end_ms == file.duration_ms) {
                Some(start_ms) => markers[at].start_ms = start_ms,
                None => drop(markers.remove(at)),
            }
        }
    }
}

/// Let TheIntroDB's credits wait for the text on black that rolls over
/// [`COUNTDOWN_MS`] into them ([`credits_from_pictures`]), when a key frame
/// before it shows a picture: the episode goes on until then. `shown`: what
/// each file shows and says from where TheIntroDB began them.
///
/// Names may also come over that picture. So when subtitles say that nobody
/// speaks until then, the credits wait only if [`INTRODB_COPIES`] or more of
/// the season's episodes have theirs on black from the start, and a line or a
/// sound is heard, or it takes no more than [`SPEAKS_ON_MS`]: scenes without
/// either are short.
fn wait_for_black(found: &mut [(EpisodeFile, Vec<Found>)], shown: &[Option<Frames>]) {
    // Episodes by number: one may have several files.
    let mut on_black: HashSet<Option<i64>> = HashSet::new();
    let mut later: Vec<(usize, Found, bool)> = Vec::new();
    for (i, ((file, markers), shown)) in found.iter().zip(shown).enumerate() {
        let (Some(credits), Some(Frames { frames, cues })) = (introdb_credits(markers), shown) else { continue };
        let soon = |ms: i64| ms - credits.start_ms <= COUNTDOWN_MS;
        let frames = &frames[frames.partition_point(|f| f.ms < credits.start_ms)..];
        // Names that fade in may be on an even black a little above true black.
        let even = |f: &FrameStats| is_page(f) && f.yhigh - f.ylow <= 1.0;
        let page = frames.iter().any(|f| soon(f.ms) && (is_on_black(f) || even(f)) && has_text(f));
        let roll = credits_from_pictures(None, frames, cues.as_deref(), file.duration_ms);
        let picture = |roll: &Found| frames.iter().any(|f| f.ms < roll.start_ms && f.black < PICTURE_BLACK);
        match roll {
            Some(roll) if !page && !soon(roll.start_ms) && picture(&roll) => {
                let until = credits.start_ms..roll.start_ms;
                let count = |kind: fn(&Cue) -> bool| {
                    cues.iter().flatten().filter(|c| until.contains(&c.start_ms) && kind(c)).count()
                };
                let spoken = cues.is_none() || count(is_speech) >= SPEECH_LINES;
                let heard = count(|c| !is_music_or_credit(c)) > 0;
                if spoken || heard || until.end - until.start <= SPEAKS_ON_MS {
                    later.push((i, roll, spoken));
                }
            }
            Some(_) => _ = on_black.insert(file.address.episode),
            None if page => _ = on_black.insert(file.address.episode),
            None => {}
        }
    }
    for (i, roll, spoken) in later {
        if spoken || on_black.len() >= INTRODB_COPIES {
            let (file, markers) = &mut found[i];
            tracing::debug!("TheIntroDB's credits of {} begin before the text on black", file.path);
            markers.retain(|m| m.kind != MarkerKind::Credits);
            markers.push(roll);
        }
    }
}

/// The markers each file's own chapters name.
fn from_chapters(files: &[EpisodeFile]) -> Vec<(EpisodeFile, Vec<Found>)> {
    files.iter().map(|f| (f.clone(), chapter_markers(&f.chapters, f.duration_ms))).collect()
}

/// Markers from chapter titles ("Opening", "OP", "Intro", "Ending", "ED",
/// "End Credits", …).
fn chapter_markers(chapters: &[Chapter], duration_ms: i64) -> Vec<Found> {
    let mut out: Vec<Found> = Vec::new();
    let mut next = 0;
    let kind_of = |c: &Chapter| c.title.as_deref().and_then(chapter_kind);
    let can_be_intro = |start: i64, end: i64| (5_000..=5 * 60_000).contains(&(end - start));
    while let Some(chapter) = chapters.get(next) {
        next += 1;
        let Some(kind) = kind_of(chapter) else { continue };
        let (start, mut end) = (chapter.start_ms.max(0), chapter.end_ms);
        // An "Intro" right before the "OP" is the scene before the opening.
        if kind == MarkerKind::Intro
            && chapters.get(next).is_some_and(|c| kind_of(c) == Some(kind) && can_be_intro(c.start_ms, c.end_ms))
        {
            continue;
        }
        if kind == MarkerKind::Credits {
            // Chapters of more credits right after them ("Fan Club Credits")
            // are the same credits.
            while let Some(more) = chapters
                .get(next)
                .filter(|c| c.start_ms <= end + 1_000 && c.title.as_deref().is_some_and(names_credits))
            {
                end = more.end_ms;
                next += 1;
            }
        }
        // Chapters can run past the end of the file (a longer cut's): what
        // they say of it is what is in it.
        end = end.min(duration_ms);
        let plausible = match kind {
            MarkerKind::Intro => can_be_intro(start, end),
            // Shorter "Credits" chapters mark the last seconds of a file (a
            // logo), not the credits: those are found as if there were none.
            MarkerKind::Credits => (end - start) as f64 >= CREDITS_MIN_SECONDS * 1000.0,
        };
        if kind == MarkerKind::Credits && duration_ms - end <= CREDITS_TAIL_MS {
            end = duration_ms;
        }
        if plausible && !out.iter().any(|m| m.kind == kind) {
            out.push(Found { kind, start_ms: start, end_ms: end, source: "chapter" });
        }
    }
    out
}

/// The words of a chapter title, lowercase, without a number after them
/// ("OP 2", "Ending 1"). A number before them is kept: a film's numbered
/// chapters are named for their scenes ("28. Ending", "12. Credits" over its
/// last scene).
fn title_words(title: &str) -> Vec<String> {
    let lower = title.to_lowercase();
    let mut words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    if words.len() > 1 && words.last().is_some_and(|w| w.chars().all(|c| c.is_ascii_digit())) {
        words.pop();
    }
    words.into_iter().map(str::to_owned).collect()
}

/// A chapter of more credits after the credits, named only for which
/// credits they are ("Fan Club Credits", "Dubbing Credits"); not one that
/// holds something else too ("Epilogue/End Credits", "Bloopers & Credits")
/// or a scene beside them ("Post-Credits Scene", "Pre-Credits").
fn names_credits(title: &str) -> bool {
    const WHICH: [&str; 12] = [
        "fan",
        "club",
        "official",
        "extended",
        "additional",
        "more",
        "cast",
        "crew",
        "dubbing",
        "end",
        "closing",
        "final",
    ];
    let words = title_words(title);
    chapter_kind(title) == Some(MarkerKind::Credits)
        || words
            .split_last()
            .is_some_and(|(last, rest)| last == "credits" && rest.iter().all(|w| WHICH.contains(&w.as_str())))
}

fn chapter_kind(title: &str) -> Option<MarkerKind> {
    let joined = title_words(title).join(" ");
    let intro = [
        "intro",
        "opening",
        "op",
        "opening credits",
        "opening titles",
        "opening theme",
        "opening song",
        "title sequence",
        "main titles",
        "main title",
        "theme song",
    ];
    let credits = [
        "credits",
        "end credits",
        "ending credits",
        "closing credits",
        "ending",
        "ed",
        "outro",
        "end titles",
        "ending theme",
        "ending song",
        "credits roll",
    ];
    let numbered =
        |s: &str, prefix: &str| s.strip_prefix(prefix).is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
    if intro.contains(&joined.as_str()) || numbered(&joined, "op") {
        Some(MarkerKind::Intro)
    } else if credits.contains(&joined.as_str()) || numbered(&joined, "ed") {
        Some(MarkerKind::Credits)
    } else {
        None
    }
}

// ------------------------------------------------------------------ cache

const CACHE_MAGIC: &[u8; 4] = b"PFP2";
const CACHE_HEADER: usize = 32;

fn read_cached(path: &Path) -> Option<Fp> {
    let bytes = std::fs::read(path).ok()?;
    if bytes.len() < CACHE_HEADER || &bytes[..4] != CACHE_MAGIC {
        return None;
    }
    let start_ms = i64::from_le_bytes(bytes[4..12].try_into().ok()?);
    let end_ms = i64::from_le_bytes(bytes[12..20].try_into().ok()?);
    let item_ms = f64::from_le_bytes(bytes[20..28].try_into().ok()?);
    let count = u32::from_le_bytes(bytes[28..32].try_into().ok()?) as usize;
    let data = bytes.get(CACHE_HEADER..CACHE_HEADER + count * 4)?;
    Some(Fp {
        start_ms,
        end_ms,
        item_ms,
        data: data.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect(),
    })
}

/// Store a fingerprint, dropping cached ones of older versions of the file.
fn write_cached(dir: &Path, path: &Path, file_id: i64, fp: &Fp) {
    let mut bytes = Vec::with_capacity(CACHE_HEADER + fp.data.len() * 4);
    bytes.extend_from_slice(CACHE_MAGIC);
    bytes.extend_from_slice(&fp.start_ms.to_le_bytes());
    bytes.extend_from_slice(&fp.end_ms.to_le_bytes());
    bytes.extend_from_slice(&fp.item_ms.to_le_bytes());
    bytes.extend_from_slice(&(fp.data.len() as u32).to_le_bytes());
    for v in &fp.data {
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    write_cache_file(dir, path, file_id, &bytes);
}

/// Store `bytes` at `path` (`{file}_{size}_{mtime}_…`), dropping what is
/// cached for older versions of the file.
fn write_cache_file(dir: &Path, path: &Path, file_id: i64, bytes: &[u8]) {
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let keep: &str = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    // "{file}_{size}_{mtime}_": the separator keeps mtime 55 from matching 555.
    let version_prefix = format!("{}_", keep.splitn(4, '_').take(3).collect::<Vec<_>>().join("_"));
    let file_prefix = format!("{file_id}_");
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(&file_prefix) && !name.starts_with(&version_prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    let tmp = path.with_extension("tmp");
    if std::fs::write(&tmp, bytes).is_ok() {
        let _ = std::fs::rename(&tmp, path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chapter_titles() {
        for t in ["Intro", "Opening", "OP", "OP2", "Opening 1", "Opening Credits", "Title Sequence", "OP - 1"] {
            assert_eq!(chapter_kind(t), Some(MarkerKind::Intro), "{t}");
        }
        for t in ["Credits", "End Credits", "Ending", "ED", "ED1", "Ending 2", "Outro", "Closing Credits"] {
            assert_eq!(chapter_kind(t), Some(MarkerKind::Credits), "{t}");
        }
        for t in ["Chapter 1", "Opening Scene", "Prologue", "Part A", "Preview", "The End of the World", "Edit"] {
            assert_eq!(chapter_kind(t), None, "{t}");
        }
        assert_eq!(chapter_kind("End Credits."), Some(MarkerKind::Credits));
        // A film's numbered chapters are named for their scenes, and a scene
        // and the credits in one chapter is not credits.
        for t in ["3. Opening", "28. Ending", "94. End Credits", "Chapter 12: Credits", "Epilogue/End Credits"] {
            assert_eq!(chapter_kind(t), None, "{t}");
        }
        for t in ["Fan Club Credits", "Official Cast Credits", "Dubbing Credits", "Credits", "Closing Credits"] {
            assert!(names_credits(t), "{t}");
        }
        for t in [
            "Post-Credits Scene",
            "After the Credits",
            "Mid-Credits",
            "Pre-Credits",
            "Opening Credits",
            "Epilogue",
            "Epilogue/End Credits",
            "Bloopers & Credits",
        ] {
            assert!(!names_credits(t), "{t}");
        }
    }

    #[test]
    fn credits_chapters_run_on_through_more_credits_to_the_end() {
        let ch = |start_ms, end_ms, title: &str| Chapter { start_ms, end_ms, title: Some(title.into()) };
        // The credits, then more of them.
        let chapters = [
            ch(0, 6_000_000, "Story"),
            ch(6_000_000, 6_600_000, "End Credits"),
            ch(6_600_000, 7_200_000, "Dubbing Credits"),
        ];
        let found = chapter_markers(&chapters, 7_200_400);
        assert_eq!((found[0].start_ms, found[0].end_ms), (6_000_000, 7_200_400));
        // A scene after the credits stays after them.
        let chapters = [
            ch(0, 1_200_000, "Story"),
            ch(1_200_000, 1_260_000, "Credits"),
            ch(1_260_000, 1_320_000, "Post-Credits Scene"),
        ];
        let found = chapter_markers(&chapters, 1_320_000);
        assert_eq!((found[0].start_ms, found[0].end_ms), (1_200_000, 1_260_000));
        // A logo chapter of a few seconds at the end is no scene.
        let chapters =
            [ch(0, 1_200_000, "Story"), ch(1_200_000, 1_310_000, "Credits"), ch(1_310_000, 1_320_000, "Logo")];
        assert_eq!(chapter_markers(&chapters, 1_320_000)[0].end_ms, 1_320_000);
        // An epilogue in the chapter after the credits is no more credits.
        let chapters = [
            ch(0, 1_200_000, "Story"),
            ch(1_200_000, 1_260_000, "End Credits"),
            ch(1_260_000, 1_400_000, "Epilogue/End Credits"),
        ];
        assert_eq!(chapter_markers(&chapters, 1_400_000)[0].end_ms, 1_260_000);
        // A "Credits" chapter of a few seconds is a logo, however near the
        // end: the credits are found as if there were no chapters.
        let chapters =
            [ch(0, 1_283_000, "Story"), ch(1_283_000, 1_293_000, "Credits"), ch(1_293_000, 1_300_000, "Logo")];
        assert!(chapter_markers(&chapters, 1_300_000).is_empty());
    }

    #[test]
    fn credits_reach_the_end_when_nothing_else_follows() {
        let credits = |m: Marker| m.reaches_end(1_300_000);
        let marker = |kind: &str, end_ms| Marker {
            file_id: 1,
            kind: kind.into(),
            start_ms: 1_200_000,
            end_ms,
            source: "fingerprint".into(),
        };
        assert!(credits(marker("credits", 1_300_000)));
        assert!(credits(marker("credits", 1_286_000)), "a logo after them");
        assert!(!credits(marker("credits", 1_260_000)), "a scene after them");
        assert!(!credits(marker("intro", 1_300_000)));
        assert!(!marker("credits", 1_300_000).reaches_end(0), "a file of unknown length");
    }

    #[test]
    fn shared_credits_stopping_early_are_settled_by_the_pictures() {
        // A 30 min episode; the shared audio is 28:00–29:00.
        let shared = Found { kind: MarkerKind::Credits, start_ms: 1_680_000, end_ms: 1_740_000, source: "fingerprint" };
        let settled = |kind: &dyn Fn(i64) -> &'static str| {
            let frames = key_frames(1_170, 1_800, kind);
            settle_credits(shared.clone(), &frames, 1_800_000)
        };
        let settle = |kind: &dyn Fn(i64) -> &'static str| settled(kind).expect("credits");
        // The roll goes on in silence, or on black: to the end.
        for after in ["page", "black"] {
            let found = settle(&|s| if s >= 1_680 { after } else { "scene" });
            assert_eq!((found.start_ms, found.end_ms, found.source), (1_680_000, 1_800_000, "fingerprint"), "{after}");
        }
        // A studio's logo in the last seconds.
        let found = settle(&|s| match s {
            1_680..1_790 => "page",
            1_790.. => "scene",
            _ => "scene",
        });
        assert_eq!(found.end_ms, 1_800_000);
        // An after-credits scene: the credits end at its first key frame.
        let found = settle(&|s| match s {
            1_680..1_760 => "page",
            _ => "scene",
        });
        assert_eq!(found.end_ms, 1_762_000);
        // Credits on black while the shared audio plays, then a scene right
        // after it: the credits stop there. They begin at their first page:
        // their music can begin over the last shot of a scene.
        let found = settle(&|s| if (1_680..1_740).contains(&s) { "page" } else { "scene" });
        assert_eq!((found.start_ms, found.end_ms), (1_682_000, 1_740_000));
        let found = settle(&|s| if (1_700..1_740).contains(&s) { "page" } else { "scene" });
        assert_eq!((found.start_ms, found.end_ms), (1_702_000, 1_740_000));
        // A scene right after: credits over pictures, or a scene's music.
        // Text on black later on is the credits.
        let found = settle(&|s| if s >= 1_772 { "page" } else { "scene" });
        assert_eq!((found.start_ms, found.end_ms, found.source), (1_774_000, 1_800_000, "frames"));
        // In color too.
        let found = settle(&|s| if s >= 1_772 { "color" } else { "scene" });
        assert_eq!((found.start_ms, found.end_ms, found.source), (1_774_000, 1_800_000, "frames"));
        // Shared audio over pictures alone, short of the end, a dark scene
        // after it even letterboxed: no credits.
        assert_eq!(settled(&|_| "scene"), None);
        assert_eq!(settled(&|s| if s >= 1_740 { "night" } else { "scene" }), None);
        // A fade to black, a scene, then the roll to the end: the roll.
        let found = settle(&|s| match s {
            1_742 => "black",
            1_746..1_772 => "scene",
            1_772.. => "page",
            _ => "scene",
        });
        assert_eq!((found.start_ms, found.end_ms, found.source), (1_774_000, 1_800_000, "frames"));
        // A short scene, then the roll to the end: the roll.
        let found = settle(&|s| {
            if (1_742..1_756).contains(&s) {
                "scene"
            } else if s >= 1_756 {
                "page"
            } else {
                "scene"
            }
        });
        assert_eq!((found.start_ms, found.source), (1_758_000, "frames"));
        // A fade to black, a short scene, then the roll to the end: the roll.
        let found = settle(&|s| match s {
            1_742 => "black",
            1_746..1_758 => "scene",
            1_758.. => "page",
            _ => "scene",
        });
        assert_eq!((found.start_ms, found.end_ms, found.source), (1_758_000, 1_800_000, "frames"));
        // Key frames that stop before the end don't reach it.
        let frames = key_frames(1_170, 1_750, |s| if s >= 1_680 { "page" } else { "scene" });
        assert_eq!(settle_credits(shared.clone(), &frames, 1_800_000).map(|f| f.end_ms), Some(1_746_000));
        // Key frames far apart over still credits do, when the last one is
        // no farther from the end than they are from each other.
        let frames: Vec<FrameStats> = (0..30)
            .map(|i| {
                let ms = 1_202_000 + i * 20_000;
                let page = ms > 1_740_000;
                FrameStats {
                    ms,
                    black: if page { 95.0 } else { 10.0 },
                    ylow: if page { 16.0 } else { 30.0 },
                    yhigh: if page { 16.0 } else { 150.0 },
                    ymax: if page { 200.0 } else { 235.0 },
                    sat: if page { 0.1 } else { 20.0 },
                }
            })
            .filter(|f| f.ms < 1_800_000)
            .collect();
        assert_eq!(frames.last().map(|f| f.ms), Some(1_782_000));
        assert_eq!(settle_credits(shared.clone(), &frames, 1_800_000).map(|f| f.end_ms), Some(1_800_000));
    }

    #[test]
    fn speech_and_what_counts_after_the_credits() {
        let cue = |text: &str| Cue { start_ms: 0, end_ms: 2_000, text: text.into() };
        // Lines people say.
        for t in ["Where were you?", "- Out.\n- Late.", "JOHN: Here.", "I stand corrected.", ""] {
            assert!(is_speech(&cue(t)), "{t:?}");
        }
        for t in ["[door closes]", "<i>(sighs)</i>", "JOHN:", "♪ La la la ♪", "Synced and corrected by somebody"] {
            assert!(!is_speech(&cue(t)), "{t:?}");
        }
        // After the credits only music and the subtitles' credits don't
        // count: a sound is a scene.
        for t in ["♪ La la la ♪", "[theme music playing]", "Captioned by Media Access Group", "www.example.org"] {
            assert!(is_music_or_credit(&cue(t)), "{t:?}");
        }
        for t in ["[gunshot]", "(gasps)", "Where were you?", ""] {
            assert!(!is_music_or_credit(&cue(t)), "{t:?}");
        }
    }

    #[test]
    fn dialogue_comes_from_a_full_track() {
        let sub = |index, codec: &str, title: Option<&str>, forced| MediaStream {
            index,
            kind: StreamKind::Subtitle,
            codec: codec.into(),
            title: title.map(Into::into),
            forced,
            ..Default::default()
        };
        let source = |s: Option<CuesSource>| s.map(|s| (s.stream, s.text));
        let streams = [
            sub(2, "hdmv_pgs_subtitle", None, false),
            sub(3, "subrip", Some("Signs & Songs"), false),
            sub(4, "subrip", None, true),
            sub(5, "subrip", Some("Foreign parts"), false),
            sub(6, "ass", None, false),
        ];
        assert_eq!(source(dialogue_subtitles(&streams)), Some((Some(6), true)));
        assert_eq!(source(dialogue_subtitles(&streams[..1])), Some((Some(2), false)), "pictures");
        assert_eq!(source(dialogue_subtitles(&streams[1..4])), None, "only signs, forced and foreign parts");
    }

    #[test]
    fn credits_no_one_speaks_after_run_to_the_end_from_their_first_page() {
        // Credits found 28:00–29:00 of a 30 min episode, a scene after them.
        let credits =
            Found { kind: MarkerKind::Credits, start_ms: 1_680_000, end_ms: 1_740_000, source: "fingerprint" };
        let ends = |page_from: i64| {
            key_frames(1_170, 1_800, move |s| match s {
                1_686 => "black",
                1_680..1_740 if s < page_from => "dim",
                1_680..1_740 => "page",
                _ => "scene",
            })
        };
        let frames = ends(1_694);
        let line = |s: i64, text: &str| Cue { start_ms: s * 1000, end_ms: s * 1000 + 2_000, text: text.into() };
        let before: Vec<Cue> = [1_560, 1_600, 1_640, 1_670].map(|s| line(s, "Words.")).to_vec();
        let with = |after: &[Cue]| [before.clone(), after.to_vec()].concat();
        let quiet =
            |frames: &[FrameStats], cues: Option<&[Cue]>| quiet_to_the_end(credits.clone(), frames, cues, 1_800_000);
        // No one speaks after them: to the end, from the first page of text
        // on pure black (their music began over a dim last shot, a fade to
        // black without text before it).
        let found = quiet(&frames, Some(&before));
        assert_eq!((found.start_ms, found.end_ms, found.source), (1_694_000, 1_800_000, "fingerprint"));
        // Lyrics after them are no scene.
        assert_eq!(quiet(&frames, Some(&with(&[line(1_760, "♪ la la ♪")]))).end_ms, 1_800_000);
        // Someone speaks after them, or a sound: an after-credits scene.
        assert_eq!(quiet(&frames, Some(&with(&[line(1_760, "Hello?")]))), credits);
        assert_eq!(quiet(&frames, Some(&with(&[line(1_760, "[gunshot]")]))), credits);
        // Text on pure black only well into them: their start is unsure.
        assert_eq!(quiet(&ends(1_710), Some(&before)), credits);
        // A track that is quiet before them tells nothing, nor no subtitles.
        assert_eq!(quiet(&frames, Some(&before[2..])), credits);
        assert_eq!(quiet(&frames, None), credits);
    }

    #[test]
    fn chapters_become_markers() {
        let ch = |start_ms, end_ms, title: &str| Chapter { start_ms, end_ms, title: Some(title.into()) };
        let chapters = [
            ch(0, 90_000, "Prologue"),
            ch(90_000, 180_000, "Opening"),
            ch(180_000, 1_300_000, "Part A"),
            ch(1_300_000, 1_390_000, "Ending"),
            ch(1_390_000, 1_420_000, "Preview"),
        ];
        let found = chapter_markers(&chapters, 1_420_000);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].kind, found[0].start_ms, found[0].end_ms), (MarkerKind::Intro, 90_000, 180_000));
        assert_eq!((found[1].kind, found[1].start_ms, found[1].end_ms), (MarkerKind::Credits, 1_300_000, 1_390_000));
    }

    #[test]
    fn an_intro_before_the_opening_is_a_scene() {
        let ch = |start_ms, end_ms, title: &str| Chapter { start_ms, end_ms, title: Some(title.into()) };
        let intro = |chapters: &[Chapter]| {
            let found = chapter_markers(chapters, 1_420_000);
            found.first().map(|m| (m.start_ms, m.end_ms))
        };
        let story = ch(298_000, 1_420_000, "Part A");
        let opening = ch(208_000, 298_000, "OP");
        assert_eq!(intro(&[ch(0, 208_000, "Intro"), opening.clone(), story.clone()]), Some((208_000, 298_000)));
        // Not with something between them, nor when the other can't be one.
        assert_eq!(intro(&[ch(0, 90_000, "Intro"), ch(90_000, 208_000, "Recap"), opening, story]), Some((0, 90_000)));
        assert_eq!(intro(&[ch(0, 90_000, "Intro"), ch(90_000, 1_420_000, "Opening")]), Some((0, 90_000)));
    }

    fn episode_file(episode: i64, duration_ms: i64) -> EpisodeFile {
        EpisodeFile {
            file_id: 0,
            item_id: episode,
            path: String::new(),
            size: 0,
            mtime: 0,
            duration_ms,
            audio_index: None,
            chapters: Vec::new(),
            subtitles: None,
            address: Address { season: Some(1), episode: Some(episode), ..Address::default() },
            introdb_done: true,
            introdb_episode: String::new(),
            introdb_stale: false,
            current: false,
        }
    }

    /// An episode, with its intro if it has one.
    fn with_intro(episode: i64, intro: Option<(i64, i64, &'static str)>) -> (EpisodeFile, Vec<Found>) {
        let marker = |(start_ms, end_ms, source)| Found { kind: MarkerKind::Intro, start_ms, end_ms, source };
        (episode_file(episode, 3_000_000), intro.map(marker).into_iter().collect())
    }

    #[test]
    fn intros_not_as_long_as_the_seasons_are_compared() {
        let whole = |episode| with_intro(episode, Some((5_000, 97_000 + episode * 100, "introdb")));
        let short = |episode, source| with_intro(episode, Some((5_000, 83_900, source)));
        let season =
            [whole(1), whole(2), short(3, "introdb"), whole(4), with_intro(5, None), short(6, "chapter"), whole(7)];
        // Each with the nearest whole ones.
        let (whole_ms, found) = odd_intros(&season);
        assert_eq!(whole_ms, 92_700);
        assert_eq!(found, [(2, vec![vec![1], vec![3], vec![0]]), (5, vec![vec![6], vec![3], vec![1]])]);
        // By every version of theirs, and none of its own.
        let versions =
            [whole(1), whole(1), whole(2), short(2, "introdb"), whole(3), whole(3), whole(4), whole(5), whole(5)];
        assert_eq!(odd_intros(&versions).1, [(3, vec![vec![4, 5], vec![0, 1], vec![6]])]);
        // Shared audio settled its own already; a little shorter or longer is
        // the same.
        let compared = |last| odd_intros(&[whole(1), whole(2), whole(3), last]).1.len();
        assert_eq!(compared(short(4, "fingerprint")), 0);
        assert_eq!(compared(with_intro(4, Some((6_000, 96_000, "introdb")))), 0);
        assert_eq!(compared(with_intro(4, Some((6_000, 101_000, "introdb")))), 0);
        // One of TheIntroDB's may be too long, not a chapter.
        assert_eq!(compared(with_intro(4, Some((6_000, 102_000, "introdb")))), 1);
        assert_eq!(compared(with_intro(4, Some((6_000, 102_000, "chapter")))), 0);
        // Two agree on nothing, nor do three files of one episode.
        assert!(odd_intros(&[whole(1), whole(2), short(3, "introdb")]).1.is_empty());
        assert!(odd_intros(&[whole(1), whole(1), whole(1), short(2, "introdb")]).1.is_empty());
        assert!(odd_intros(&[]).1.is_empty());
    }

    #[test]
    fn a_long_intro_is_only_the_audio_it_shares() {
        let fit = |shared| {
            let intro = Found { kind: MarkerKind::Intro, start_ms: 6_000, end_ms: 112_000, source: "introdb" };
            fit_intro(intro, shared, 93_000, 1_400_000).map(|m| (m.start_ms, m.end_ms))
        };
        // A scene before it, or after it.
        assert_eq!(fit(Some((19_000, 112_500))), Some((19_000, 112_500)));
        assert_eq!(fit(Some((1_000, 93_500))), Some((0, 93_500)));
        // A scene alone.
        assert_eq!(fit(None), None);
    }

    #[test]
    fn a_short_intro_goes_on_as_far_as_its_audio_is_shared() {
        let end = |shared| {
            let intro = Found { kind: MarkerKind::Intro, start_ms: 6_000, end_ms: 82_000, source: "chapter" };
            let intro = fit_intro(intro, shared, 93_000, 1_400_000).unwrap();
            assert_eq!((intro.start_ms, intro.source), (6_000, "chapter"));
            intro.end_ms
        };
        assert_eq!(end(Some((1_000, 97_500))), 97_500);
        // No longer than the others'.
        assert_eq!(end(Some((1_000, 140_000))), 99_000);
        // A shorter version of the opening ends where it does; a jingle after
        // it, or nothing shared, says nothing.
        assert_eq!(end(Some((1_000, 82_900))), 82_000);
        assert_eq!(end(Some((85_000, 98_000))), 82_000);
        assert_eq!(end(None), 82_000);
    }

    #[test]
    fn part_of_a_fingerprint() {
        let fp = Fp { start_ms: 4_000, end_ms: 104_000, item_ms: 125.0, data: (0..780).collect() };
        let part = fp.part(10_000, 60_000);
        assert_eq!((part.start_ms, part.end_ms, part.item_ms), (10_000, 60_000, 125.0));
        assert_eq!(part.data, (48..448).collect::<Vec<u32>>());
        // Never more than there is.
        let whole = fp.part(0, 200_000);
        assert_eq!((whole.start_ms, whole.end_ms, whole.data.len()), (4_000, 104_000, 780));
        assert!(fp.part(150_000, 160_000).data.is_empty());
    }

    #[test]
    fn windows_and_neighbours() {
        assert_eq!(window(MarkerKind::Intro, 300_000), (0, 150_000));
        assert_eq!(window(MarkerKind::Intro, 3_600_000), (0, 600_000));
        assert_eq!(window(MarkerKind::Credits, 300_000), (195_000, 105_000));
        assert_eq!(window(MarkerKind::Credits, 3_600_000), (3_120_000, 480_000));
        assert_eq!(nearest(0, 6, 4), vec![1, 2, 3, 4]);
        assert_eq!(nearest(3, 6, 4), vec![2, 4, 1, 5]);
        // The nearest episodes with every version they have, and none of its own.
        let near = |ids: &[i64], pos| {
            let files: Vec<_> = ids.iter().map(|&id| episode_file(id, 300_000)).collect();
            neighbours(&by_episode(&files), pos)
        };
        assert_eq!(near(&[1, 2, 3], 1), [0..1, 2..3]);
        assert_eq!(near(&[1, 1, 2, 3, 3, 3], 1), [2..3, 3..6]);
        assert_eq!(near(&[1, 1, 2, 3, 3, 3], 2), [0..2, 3..6]);
        assert!(near(&[1, 1], 0).is_empty());
        let twice: Vec<i64> = (0..24).map(|file| file / 2).collect();
        assert_eq!(near(&twice, 7), [4..6, 8..10, 2..4, 10..12, 0..2, 12..14, 14..16, 16..18]);
    }

    /// Key frames 4 s apart from `from_s` to `to_s`, each as `kind` says.
    fn key_frames(from_s: i64, to_s: i64, kind: impl Fn(i64) -> &'static str) -> Vec<FrameStats> {
        (from_s..to_s)
            .step_by(4)
            .map(|s| {
                let (black, ylow, yhigh, ymax, sat) = match kind(s) {
                    // White text on black.
                    "page" => (95.0, 16.0, 16.0, 200.0, 0.1),
                    // The same as it fades.
                    "faint" => (98.0, 16.0, 17.0, 50.0, 0.1),
                    // Dense text in color on black.
                    "dense" => (82.0, 16.0, 95.0, 223.0, 8.0),
                    // Plain black between scenes or pages.
                    "black" => (100.0, 16.0, 16.0, 17.0, 0.0),
                    // A dark scene: never true black, some color.
                    "dark" => (70.0, 22.0, 45.0, 180.0, 2.5),
                    // A night scene between black bars: mostly near black,
                    // but graded in color.
                    "night" => (88.0, 16.0, 40.0, 210.0, 7.0),
                    // Colored text on black.
                    "color" => (93.0, 16.0, 16.0, 190.0, 6.0),
                    // A dim, colorless shot: true black, not pure.
                    "dim" => (90.0, 16.0, 28.0, 200.0, 2.0),
                    // Text on a black a little lifted (luma 18).
                    "lifted" => (95.0, 18.0, 18.0, 230.0, 0.1),
                    _ => (10.0, 30.0, 150.0, 235.0, 20.0),
                };
                FrameStats { ms: s * 1000, black, ylow, yhigh, ymax, sat }
            })
            .collect()
    }

    #[test]
    fn credits_are_found_as_text_on_black() {
        // A 30 min episode: credits from 28:00 to 29:20, an after-credits scene.
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_680..1_760 => "page",
            1_500..1_600 => "dark",
            _ => "scene",
        });
        let found = credits_from_frames(&frames, 1_800_000).unwrap();
        assert_eq!((found.start_ms, found.end_ms, found.source), (1_680_000, 1_760_000, "frames"));

        // Running to the end of the file.
        let frames = key_frames(1_320, 1_800, |s| if s >= 1_740 { "page" } else { "scene" });
        assert_eq!(
            credits_from_frames(&frames, 1_800_000).map(|f| (f.start_ms, f.end_ms)),
            Some((1_740_000, 1_800_000))
        );

        // Key frames as far apart as encoders place them, one of them lost.
        let mut frames = key_frames(0, 160, |s| if s >= 100 { "page" } else { "scene" });
        frames.iter_mut().enumerate().for_each(|(i, f)| f.ms = 1_382_920 + i as i64 * 10_427);
        frames.remove(30);
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_643_595));

        // Cards with black between them, some caught as they fade.
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_740.. if s % 12 == 0 => "page",
            1_740.. if s % 12 == 4 => "faint",
            1_740.. => "black",
            _ => "scene",
        });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_740_000));

        // Black without text (a fade), a dark scene, credits too short or too
        // far from the end: none.
        for kind in ["black", "dark"] {
            let frames = key_frames(1_320, 1_800, |s| if s >= 1_700 { kind } else { "scene" });
            assert_eq!(credits_from_frames(&frames, 1_800_000), None, "{kind}");
        }
        let frames = key_frames(1_320, 1_800, |s| if (1_780..1_790).contains(&s) { "page" } else { "scene" });
        assert_eq!(credits_from_frames(&frames, 1_800_000), None, "10 s");
        let frames = key_frames(1_320, 1_800, |s| if (1_400..1_480).contains(&s) { "page" } else { "scene" });
        assert_eq!(credits_from_frames(&frames, 1_800_000), None, "5 min before the end");

        // A dark scene with flashes of black just before the roll is the
        // episode's: the credits begin where pages run on unbroken.
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_688 | 1_696 => "black",
            1_680..1_720 => "dark",
            1_720.. => "page",
            _ => "scene",
        });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_720_000));
        // So is a longer scene with fewer, which doesn't hide them.
        let few = |s: i64| if s % 16 == 0 { "black" } else { "scene" };
        let frames = key_frames(1_320, 1_800, |s| if s >= 1_740 { "page" } else { few(s) });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_740_000));
        assert_eq!(credits_from_frames(&key_frames(1_320, 1_800, few), 1_800_000), None);
        // Credits in color on black keep their first page, a key frame of
        // black among them too.
        let frames = key_frames(1_320, 1_800, |s| if s >= 1_740 { "color" } else { "scene" });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_740_000));
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_740 => "black",
            1_680.. => "color",
            _ => "scene",
        });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_680_000));
        // A night scene between black bars before the roll is the episode's.
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_660..1_720 => "night",
            1_720.. => "page",
            _ => "scene",
        });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_720_000));
        // Credits on a lifted black, never true black, that end on a key
        // frame of black begin at their first page, not at that last frame.
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_796 => "black",
            1_700.. => "lifted",
            _ => "scene",
        });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_700_000));
        // Cards cut with shots, then a short roll on black to the end: the
        // roll.
        let frames = key_frames(1_320, 1_800, |s| match s {
            1_740 | 1_744 | 1_756 | 1_760 | 1_772 | 1_776 | 1_788.. => "page",
            _ => "scene",
        });
        assert_eq!(credits_from_frames(&frames, 1_800_000).map(|f| f.start_ms), Some(1_788_000));
    }

    #[test]
    fn a_fade_to_black_is_no_credits_and_pictures_that_miss_the_music_leave_it() {
        // A 30 min episode; the shared audio is 28:00–29:00, a scene after it.
        let shared = Found { kind: MarkerKind::Credits, start_ms: 1_680_000, end_ms: 1_740_000, source: "fingerprint" };
        let from = |frames: &[FrameStats]| credits_from_pictures(Some(shared.clone()), frames, None, 1_800_000);
        // One key frame of black, a fade between two shots, inside the music
        // or right after it: no credits.
        for fade in [1_734, 1_742] {
            let frames = key_frames(1_170, 1_800, |s| if s == fade { "black" } else { "scene" });
            assert_eq!(from(&frames), None, "{fade}");
        }
        // Ten seconds of it is as short as shared audio may be.
        let frames = key_frames(1_170, 1_800, |s| if s == 1_730 { "black" } else { "scene" });
        assert_eq!(from(&frames).map(|f| (f.start_ms, f.end_ms)), Some((1_730_000, 1_740_000)));
        // Credits on black while the music plays, long enough, still are.
        let frames = key_frames(1_170, 1_800, |s| if (1_700..1_740).contains(&s) { "page" } else { "scene" });
        assert_eq!(from(&frames).map(|f| (f.start_ms, f.end_ms)), Some((1_702_000, 1_740_000)));
        // No key frames, or none from where the music begins: the pictures
        // say nothing about it, and the shared audio stays.
        assert_eq!(from(&[]), Some(shared.clone()));
        assert_eq!(from(&key_frames(1_170, 1_600, |_| "scene")), Some(shared.clone()));
    }

    #[test]
    fn short_credits_chapters_are_not_credits() {
        let chapter = |start_ms, end_ms, title: &str| Chapter { start_ms, end_ms, title: Some(title.into()) };
        let found =
            chapter_markers(&[chapter(0, 1_560_000, "Episode"), chapter(1_566_000, 1_571_000, "Credits")], 1_571_000);
        assert!(found.is_empty(), "{found:?}");
        let found = chapter_markers(&[chapter(1_500_000, 1_571_000, "Credits")], 1_571_000);
        assert_eq!(found.len(), 1);
        // Credits past the end of the file, from a longer cut's chapters, or
        // only their first seconds in it; an intro past it.
        let found =
            chapter_markers(&[chapter(0, 1_200_000, "Episode"), chapter(1_300_000, 1_400_000, "Credits")], 1_250_000);
        assert!(found.is_empty(), "{found:?}");
        let found =
            chapter_markers(&[chapter(0, 1_245_000, "Episode"), chapter(1_245_000, 1_400_000, "Credits")], 1_250_000);
        assert!(found.is_empty(), "{found:?}");
        let found = chapter_markers(&[chapter(1_300_000, 1_360_000, "Intro")], 1_250_000);
        assert!(found.is_empty(), "{found:?}");
        // Credits that are in it run to its end.
        let found =
            chapter_markers(&[chapter(0, 1_100_000, "Episode"), chapter(1_100_000, 1_400_000, "Credits")], 1_250_000);
        assert_eq!((found[0].start_ms, found[0].end_ms), (1_100_000, 1_250_000));
    }

    #[test]
    fn credits_reaching_the_end_run_to_the_end() {
        let found = finalize(Some((1_250_000, 1_297_000)), MarkerKind::Credits, 1_300_000).unwrap();
        assert_eq!(found.end_ms, 1_300_000);
        let found = finalize(Some((1_200_000, 1_260_000)), MarkerKind::Credits, 1_300_000).unwrap();
        assert_eq!(found.end_ms, 1_260_000, "a post-credits scene follows");
        assert!(finalize(Some((100_000, 160_000)), MarkerKind::Credits, 1_300_000).is_none());
        assert!(finalize(Some((10_000, 300_000)), MarkerKind::Intro, 1_300_000).is_none());
    }

    #[test]
    fn introdb_segments_are_markers_only_where_the_file_can_hold_them() {
        let segment = |start_ms: i64, end_ms: Option<i64>| Some(Segment { start_ms, end_ms });
        // The episode's intro, 60 s to 150 s.
        let found = introdb_marker(MarkerKind::Intro, segment(60_000, Some(150_000)), 1_300_000).unwrap();
        assert_eq!((found.start_ms, found.end_ms, found.source), (60_000, 150_000, "introdb"));
        // Credits without an end run to the end of the file, which is what
        // players offer the next episode at.
        let found = introdb_marker(MarkerKind::Credits, segment(1_250_000, None), 1_300_000).unwrap();
        assert_eq!((found.start_ms, found.end_ms), (1_250_000, 1_300_000));
        // A longer cut's segment stops at this file's end.
        let found = introdb_marker(MarkerKind::Credits, segment(1_200_000, Some(1_330_000)), 1_300_000).unwrap();
        assert_eq!(found.end_ms, 1_300_000);
        // Credits an after-credits scene follows stay where they are.
        let found = introdb_marker(MarkerKind::Credits, segment(1_200_000, Some(1_260_000)), 1_300_000).unwrap();
        assert_eq!(found.end_ms, 1_260_000);
        // TheIntroDB's own limits, wider than Pley's detection: a 6 s intro
        // or 4-minute one, 8 s of credits.
        assert!(introdb_marker(MarkerKind::Intro, segment(0, Some(6_000)), 1_300_000).is_some());
        assert!(introdb_marker(MarkerKind::Intro, segment(30_000, Some(270_000)), 1_300_000).is_some());
        assert!(introdb_marker(MarkerKind::Credits, segment(1_292_000, None), 1_300_000).is_some());
        // What is too short for what it says it is, or outside the file, is
        // nothing: another cut's times can be.
        assert!(introdb_marker(MarkerKind::Intro, segment(60_000, Some(64_000)), 1_300_000).is_none());
        assert!(introdb_marker(MarkerKind::Intro, segment(0, Some(400_000)), 1_300_000).is_none());
        assert!(introdb_marker(MarkerKind::Credits, segment(1_297_000, None), 1_300_000).is_none());
        assert!(introdb_marker(MarkerKind::Credits, segment(1_400_000, None), 1_300_000).is_none());
        // Credits far from the end are no end credits.
        assert!(introdb_marker(MarkerKind::Credits, segment(0, None), 420_000).is_none());
        assert!(introdb_marker(MarkerKind::Credits, segment(200_000, None), 420_000).is_none());
        assert!(introdb_marker(MarkerKind::Credits, segment(2_600_000, None), 3_400_000).is_none());
        assert!(introdb_marker(MarkerKind::Credits, segment(3_084_000, None), 3_400_000).is_some());
        assert!(introdb_marker(MarkerKind::Intro, None, 1_300_000).is_none());
    }

    #[test]
    fn credits_that_begin_before_the_episode_is_over_go() {
        // Where each file's credits by TheIntroDB begin then: (episode,
        // length, their start, the lines said in them every two seconds, if
        // its subtitles tell), the pages of text on black there, and how long
        // nobody speaks at the end of each file (0 if not given).
        type File = (i64, i64, i64, Option<&'static [&'static str]>);
        let starts = |files: &[File], pages: &[i64], quiet: &[i64]| -> Vec<Option<i64>> {
            let segment = |start_ms, end_ms| Some(Segment { start_ms, end_ms });
            let mut found: Vec<(EpisodeFile, Vec<Found>)> = files
                .iter()
                .map(|&(episode, duration_ms, start_ms, _)| {
                    let intro = introdb_marker(MarkerKind::Intro, segment(0, Some(20_000)), duration_ms);
                    let credits = introdb_marker(MarkerKind::Credits, segment(start_ms, None), duration_ms);
                    (episode_file(episode, duration_ms), intro.into_iter().chain(credits).collect())
                })
                .collect();
            let within = |(n, &(_, _, start_ms, lines)): (usize, &File)| {
                let said = lines?.iter().zip(1..).map(|(&line, n)| (line.to_owned(), start_ms + n * 2_000)).collect();
                Some(Within { said, pages: pages.to_vec(), quiet_ms: quiet.get(n).copied().unwrap_or(0) })
            };
            let within = files.iter().enumerate().map(within).collect();
            correct_early_credits(&mut found, within);
            assert!(found.iter().all(|(_, m)| m[0].kind == MarkerKind::Intro), "intros stay");
            found.iter().map(|(_, m)| introdb_credits(m).map(|credits| credits.start_ms)).collect()
        };
        let kept = |files: &[File]| starts(files, &[], &[]).iter().map(Option::is_some).collect::<Vec<_>>();
        let early: Option<&[&str]> = Some(&["wait for me!", "come on, then.", "good night."]);
        let early_too: Option<&[&str]> = Some(&["is it over?", "not yet.", "nearly."]);
        let over: Option<&[&str]> = Some(&[]);
        let voices: Option<&[&str]> = Some(&["whoo!", "whoo-hoo!"]);
        // Each on its own evidence.
        assert_eq!(kept(&[(1, 420_000, 390_100, early), (2, 420_000, 401_200, voices)]), [false, true]);
        // The words of a song every episode ends with, not of one episode in
        // two files.
        assert_eq!(kept(&[(1, 1_400_000, 1_300_100, early), (2, 1_400_000, 1_301_200, early)]), [true; 2]);
        assert_eq!(kept(&[(1, 1_400_000, 1_300_100, early), (1, 1_400_000, 1_301_200, early)]), [false; 2]);
        // One start for the season, too early in most: also in the one that
        // ends without a word or has no subtitles, not in one with its own.
        let season = [
            (1, 420_000, 390_000, early),
            (2, 422_000, 390_000, early_too),
            (3, 421_000, 390_000, over),
            (4, 420_000, 390_000, None),
            (5, 420_000, 401_000, over),
        ];
        assert_eq!(kept(&season), [false, false, false, false, true]);
        // Right in most, though typed to the second: only those spoken through go.
        let typed = [
            (1, 420_000, 395_000, over),
            (2, 420_500, 395_000, None),
            (3, 421_000, 395_000, voices),
            (4, 420_000, 395_000, early),
            (5, 420_000, 395_000, early_too),
            (6, 420_000, 395_000, over),
        ];
        assert_eq!(kept(&typed), [true, true, true, false, false, true]);
        // One episode spoken through says nothing of the others, nor do two
        // files of it…
        let alone = [(1, 420_000, 390_100, early), (2, 420_000, 390_100, None), (3, 420_000, 390_100, None)];
        assert_eq!(kept(&alone), [false, true, true]);
        let twice = [alone[0], alone[0], alone[1], alone[2]];
        assert_eq!(kept(&twice), [false, false, true, true]);
        // …unless their start may be a guess.
        let guessed = alone.map(|(e, length, _, lines)| (e, length, 390_000, lines));
        assert_eq!(kept(&guessed), [false; 3]);
        // No subtitles at all: a whole second for three episodes is a guess,
        // not for two, nor for three files of one episode, nor a measured one.
        let unknown = |episodes: [i64; 3], start_ms| episodes.map(|e| (e, 420_000, start_ms, None));
        assert_eq!(kept(&unknown([1, 2, 3], 390_000)), [false; 3]);
        assert_eq!(kept(&unknown([1, 2, 3], 390_000)[1..]), [true; 2]);
        assert_eq!(kept(&unknown([1, 1, 1], 390_000)), [true; 3]);
        assert_eq!(kept(&unknown([1, 2, 3], 390_100)), [true; 3]);
        // Nor one that leaves no longer an end than credits often are.
        assert_eq!(kept(&unknown([1, 2, 3], 402_000)), [true; 3]);
        assert_eq!(kept(&[1, 2, 3].map(|e| (e, 2_700_000, 2_640_000, None))), [true; 3]);
        // Right for episodes that are all as long, not one half a minute longer;
        // late for a shorter one.
        let lengths = [
            (1, 1_400_000, 1_340_315, over),
            (2, 1_401_500, 1_340_315, over),
            (3, 1_399_000, 1_340_315, None),
            (4, 1_431_000, 1_340_315, over),
            (5, 1_370_000, 1_340_315, over),
        ];
        assert_eq!(kept(&lengths), [true, true, true, false, true]);
        // Text on black soon after the start is where they really begin; right
        // ones stay as they are.
        let two = [(1, 420_000, 390_100, early), (2, 420_000, 392_200, voices)];
        assert_eq!(starts(&two, &[405_000], &[]), [Some(405_000), Some(392_200)]);
        // Not text the story goes on after ("The next morning"), nor a logo at
        // the very end.
        assert_eq!(starts(&two, &[391_000, 394_000], &[]), [Some(394_000), Some(392_200)]);
        assert_eq!(starts(&two, &[391_000, 417_000], &[]), [None, Some(392_200)]);
        // Without such text they begin where the season's episodes stop
        // speaking, also in the one that ends without a word or has no
        // subtitles, but not before people do in this one, nor sooner than
        // TheIntroDB says.
        let lines: [&'static [&'static str]; 5] =
            [&["a.", "b.", "c."], &["d.", "e.", "f."], &["g.", "h.", "i."], &["j.", "k.", "l."], &["m.", "n.", "o."]];
        let mut season: Vec<File> = lines.iter().zip(1..).map(|(&said, e)| (e, 420_000, 390_000, Some(said))).collect();
        season.extend([(6, 421_000, 390_000, over), (7, 402_000, 390_000, None)]);
        let quiet = [16_000, 17_000, 8_000, 22_000, 14_000, 31_000];
        let begins = [406_000, 406_000, 412_000, 406_000, 406_000, 407_000, 390_000];
        assert_eq!(starts(&season, &[], &quiet), begins.map(Some));
        // A page tells better.
        assert_eq!(starts(&season, &[398_000], &quiet)[..6], [Some(398_000); 6]);
        // One spoken in nearly to the end has next to none left.
        let voices = [16_000, 17_000, 3_000, 22_000, 14_000, 31_000];
        assert_eq!(starts(&season, &[], &voices)[1..4], [Some(406_000), None, Some(406_000)]);
        // Two episodes may both end without a word, and long credits may have a
        // scene after them.
        assert_eq!(starts(&[season[0], season[1], season[5]], &[], &quiet), [None; 3]);
        let long: Vec<File> = season[..5].iter().map(|&(e, _, start_ms, said)| (e, 480_000, start_ms, said)).collect();
        assert_eq!(starts(&long, &[], &quiet), [None; 5]);
    }

    #[test]
    fn credits_with_a_scene_in_them_begin_after_it() {
        // Three episodes' credits by TheIntroDB, the same for all: the last
        // 120 s, or up to `end_ms`. Where they begin then, by their pages of
        // text on black, and what is said in the first two's, in seconds from
        // their start.
        let begin = |end_ms: Option<i64>, pages: &[i64], said: &[i64]| -> Vec<Option<i64>> {
            let credits = Segment { start_ms: 1_280_100, end_ms };
            let credits = introdb_marker(MarkerKind::Credits, Some(credits), 1_400_100).unwrap();
            let at = |&s: &i64| credits.start_ms + s * 1000;
            let mut found: Vec<_> = (1..=3).map(|e| (episode_file(e, 1_400_100), vec![credits.clone()])).collect();
            let within = |e: i64| {
                let said = said.iter().filter(|_| e < 3).map(|s| (format!("{e}: {s}."), at(s))).collect();
                Some(Within { said, pages: pages.iter().map(at).collect(), quiet_ms: 0 })
            };
            correct_early_credits(&mut found, (1..=3).map(within).collect());
            found.iter().map(|(_, m)| m.first().map(|m| (m.start_ms - credits.start_ms) / 1000)).collect()
        };
        // The third, which nobody speaks in, stays as it is.
        assert_eq!(begin(None, &[10, 60, 90, 100], &[62, 70, 88]), [Some(90), Some(90), Some(0)]);
        // A preview up to the end leaves them to be looked for.
        assert_eq!(begin(None, &[10, 60], &[80, 90, 115]), [None, None, Some(0)]);
        // Two lines may be a voice over them.
        assert_eq!(begin(None, &[10, 60], &[80, 90]), [Some(0); 3]);
        // Where most episodes aren't over yet, nor is the third.
        assert_eq!(begin(None, &[10, 60], &[2, 10, 20, 29]), [Some(60), Some(60), Some(10)]);
        // Those that end before the file does are looked for.
        assert_eq!(begin(Some(1_380_100), &[10, 60, 90], &[62, 70, 88]), [None, None, Some(0)]);
    }

    #[test]
    fn intros_that_hold_a_scene_go() {
        // Which files keep their intro: (episode, its length in seconds, who
        // gave it, the lines said in it, if its subtitles tell).
        type File = (i64, i64, &'static str, Option<&'static [&'static str]>);
        let kept = |files: &[File]| -> Vec<bool> {
            let mut found: Vec<_> = files
                .iter()
                .map(|&(episode, seconds, source, _)| {
                    let intro =
                        Found { kind: MarkerKind::Intro, start_ms: 5_000, end_ms: 5_000 + seconds * 1000, source };
                    let credits = Found { kind: MarkerKind::Credits, start_ms: 1_300_000, end_ms: 1_400_000, source };
                    (episode_file(episode, 1_400_000), vec![intro, credits])
                })
                .collect();
            let lone = lone_intros(&found);
            let within = files.iter().enumerate().map(|(i, &(.., lines))| {
                let lines = lines.filter(|_| lone.contains(&i))?;
                let said = lines.iter().zip(1..).map(|(&line, n)| (line.to_owned(), 5_000 + n * 2_000)).collect();
                Some(Within { said, pages: Vec::new(), quiet_ms: 0 })
            });
            let within = within.collect();
            drop_scenes(&mut found, within);
            assert!(found.iter().all(|(_, m)| m.last().unwrap().kind == MarkerKind::Credits), "credits stay");
            found.iter().map(|(_, m)| m.len() == 2).collect()
        };
        let scene: Option<&[&str]> = Some(&["who is it?", "it's me.", "come in!"]);
        let words: Option<&[&str]> = Some(&["previously…", "the end."]);
        assert_eq!(kept(&[(1, 90, "introdb", scene), (2, 60, "introdb", words)]), [false, true]);
        assert_eq!(kept(&[(1, 90, "introdb", None), (2, 60, "chapter", scene)]), [true; 2]);
        // The words of the opening's song, not of one episode in two files.
        assert_eq!(kept(&[(1, 90, "introdb", scene), (2, 60, "introdb", scene)]), [true; 2]);
        assert_eq!(kept(&[(1, 90, "introdb", scene), (1, 60, "introdb", scene)]), [false; 2]);
        // As long as two other episodes', wherever theirs are from: an opening
        // may be spoken over.
        let season = [(1, 90, "introdb", scene), (2, 91, "introdb", None), (3, 89, "chapter", None)];
        assert_eq!(kept(&season), [true; 3]);
        assert_eq!(kept(&[season[0], season[1], season[1]]), [false, true, true]);
        assert_eq!(kept(&[season[0], season[1], (3, 87, "chapter", None)]), [false, true, true]);
    }

    #[test]
    fn credits_wait_for_the_text_on_black_that_rolls_later() {
        // Where the credits of 30 min episodes, the last two minutes by
        // TheIntroDB, are then: (episode, what it shows from there, when people
        // speak, if its subtitles tell), in seconds from their start.
        type File = (i64, fn(i64) -> &'static str, Option<&'static [i64]>);
        let credits = |files: &[File]| -> Vec<(i64, i64)> {
            let start = 1_680;
            let given =
                Found { kind: MarkerKind::Credits, start_ms: start * 1000, end_ms: 1_800_000, source: "introdb" };
            let mut found: Vec<_> = files.iter().map(|f| (episode_file(f.0, 1_800_000), vec![given.clone()])).collect();
            let shown = files.iter().map(|&(_, kind, said)| {
                let line = |&s: &i64| Cue { start_ms: (start + s) * 1000, end_ms: 0, text: "Come on.".into() };
                let mut frames = key_frames(start, 1_800, |s| kind(s - start));
                frames.retain(|f| kind(f.ms / 1000 - start) != "none");
                Some(Frames { frames, cues: said.map(|said| said.iter().map(line).collect()) })
            });
            let shown: Vec<_> = shown.collect();
            wait_for_black(&mut found, &shown);
            let seconds = |ms: i64| ms / 1000 - start;
            found.iter().map(|(_, m)| (seconds(m[0].start_ms), seconds(m[0].end_ms))).collect()
        };
        let roll = |s: i64| if s >= 60 { "page" } else { "scene" };
        // People speak until they roll, or no subtitles say they don't.
        assert_eq!(credits(&[(1, roll, None), (2, roll, Some(&[2, 40, 58]))]), [(60, 120); 2]);
        // Nobody does: they may be titles over pictures…
        let silent: File = (1, roll, Some(&[2, 40, 70]));
        assert_eq!(credits(&[silent]), [(0, 120)]);
        // …but not in a season whose others have theirs on black.
        let on_black = |episode| -> File { (episode, |_| "page", Some(&[])) };
        let season = [silent, on_black(2), on_black(3), on_black(4)];
        assert_eq!(credits(&season), [(60, 120), (0, 120), (0, 120), (0, 120)]);
        assert_eq!(credits(&season[..3])[0], (0, 120));
        assert_eq!(credits(&[silent, on_black(2), on_black(3), on_black(3)])[0], (0, 120));
        let lifted = |episode| -> File { (episode, |_| "lifted", Some(&[])) };
        assert_eq!(credits(&[silent, lifted(2), lifted(3), lifted(4)])[0], (60, 120));
        // Nor there when nothing at all is heard for long.
        let after = |file| credits(&[file, on_black(2), on_black(3), on_black(4)])[0];
        assert_eq!(after((1, roll, Some(&[]))), (0, 120));
        assert_eq!(after((1, |s| if s >= 28 { "page" } else { "scene" }, Some(&[]))), (28, 120));
        // They stop where a scene follows them.
        let scene_after = |s: i64| if (40..80).contains(&s) { "page" } else { "scene" };
        assert_eq!(credits(&[(1, scene_after, None)]), [(40, 80)]);
        // A dark scene is one too; a fade out and Up Next's countdown leave them
        // as they are, as do credits on black before a scene and more of them.
        assert_eq!(credits(&[(1, |s| if s >= 60 { "page" } else { "dark" }, None)]), [(60, 120)]);
        assert_eq!(credits(&[(1, |s| if s >= 8 { "page" } else { "scene" }, None)]), [(0, 120)]);
        assert_eq!(credits(&[(1, |s| if s >= 24 { "page" } else { "black" }, None)]), [(0, 120)]);
        // Names that fade in first, then between pictures.
        let between = |s: i64| match s {
            0..8 => "lifted",
            8..60 => "scene",
            _ => "page",
        };
        assert_eq!(credits(&[(1, between, None)]), [(0, 120)]);
        assert_eq!(credits(&[(1, |s| if (8..60).contains(&s) { "scene" } else { "color" }, None)]), [(0, 120)]);
        // Names on black may go without a key frame, a scene doesn't; dense ones
        // aren't a picture.
        assert_eq!(credits(&[(1, |s| if s >= 28 { "page" } else { "none" }, None)]), [(0, 120)]);
        assert_eq!(credits(&[(1, |s| if s >= 28 { "page" } else { "dense" }, None)]), [(0, 120)]);
        // One page of a short roll may be all there is, with black around it.
        let short = |s: i64| match s {
            0..60 | 100..108 => "scene",
            60 | 108 => "black",
            80 => "page",
            _ => "none",
        };
        assert_eq!(credits(&[(1, short, None)]), [(60, 100)]);
        // Nor does a logo or a card at the very end tell, nor pictures alone.
        assert_eq!(credits(&[(1, |s| if s >= 108 { "page" } else { "scene" }, None)]), [(0, 120)]);
        assert_eq!(credits(&[(1, |_| "scene", None)]), [(0, 120)]);
    }

    #[test]
    fn what_people_say_within_the_credits() {
        let segment = Some(Segment { start_ms: 390_000, end_ms: Some(600_000) });
        let credits = introdb_marker(MarkerKind::Credits, segment, 700_000).unwrap();
        let line = |s: i64, text: &str| Cue { start_ms: s * 1000, end_ms: s * 1000 + 2_000, text: text.into() };
        // Not what comes before them, songs or sounds, with a note or without,
        // or shapes drawn on the picture; a line shown in several pieces is one.
        let cues = [
            line(389, "Nearly."),
            line(391, "♪ Come on, sing! ♪"),
            line(392, "* Over the hills *"),
            line(393, "<font size=\"20\">m 0 0 l 100 0 100 100 0 100</font>"),
            line(394, "And far away"),
            line(395, "{\\an8}<i>Whoo!</i>"),
            line(395, "Whoo!"),
            line(399, "[Applause.]"),
            line(402, "He said \"good night.\""),
            line(405, "もう終わり？」"),
            line(406, "« Bonne nuit. »"),
            // A scene later on.
            line(431, "Still here?"),
            line(601, "Nor this."),
        ];
        let said = [
            ("whoo!", 395),
            ("he said \"good night.\"", 402),
            ("もう終わり？」", 405),
            ("« bonne nuit. »", 406),
            ("still here?", 431),
        ];
        let said = HashMap::from(said.map(|(line, s)| (line.to_owned(), s * 1000)));
        // Their pages are text on black, not a picture or plain black.
        let frame = |s: i64, yhigh, ymax| FrameStats { ms: s * 1000, ylow: 16.0, yhigh, ymax, ..Default::default() };
        let frames =
            [frame(388, 17.0, 235.0), frame(392, 90.0, 235.0), frame(396, 16.0, 16.0), frame(408, 17.0, 235.0)];
        let subtitles = |text| Some(CuesSource { stream: Some(2), text });
        let file = EpisodeFile { subtitles: subtitles(true), ..episode_file(1, 700_000) };
        let of = |credits: &Found, frames: &[FrameStats], cues: &[Cue]| {
            Within::of(&file, credits, &Frames { frames: frames.to_vec(), cues: Some(cues.to_vec()) })
        };
        let within = of(&credits, &frames, &cues).unwrap();
        assert_eq!((within.said, within.pages, within.quiet_ms), (said, vec![408_000], 167_000));
        // Whether the episode goes on shows in their first 30 s, or in all of
        // them when they are hardly longer.
        let first = |end_ms| first_part(&Found { end_ms, ..credits.clone() });
        assert_eq!([first(435_000), first(435_001)], [390_000..435_000, 390_000..420_000]);
        // How long nobody speaks at the end.
        let quiet = |end_ms, cues| of(&Found { end_ms, ..credits.clone() }, &[], cues).unwrap().quiet_ms;
        assert_eq!((quiet(400_000, &cues), quiet(420_000, &cues[..1])), (3_000, 30_000));
        // Subtitles without full stops don't tell, nor do pictures; none at all
        // there do.
        let chinese = [line(391, "我们回家吧"), line(394, "等等我"), line(397, "晚安")];
        assert!(of(&credits, &[], &chinese).is_none());
        assert!(of(&credits, &[], &chinese[..2]).is_some_and(|w| w.said.is_empty()));
        let pictures = EpisodeFile { subtitles: subtitles(false), ..file.clone() };
        assert!(Within::of(&pictures, &credits, &Frames { frames: Vec::new(), cues: Some(Vec::new()) }).is_none());
    }

    #[test]
    fn matches_cut_short_by_the_other_file_reach_its_end() {
        let mut x = 99u32;
        let mut noise = |n: usize| -> Vec<u32> {
            (0..n)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x
                })
                .collect()
        };
        let credits = noise(300);
        // This file: 10 s of show, 30 s of credits, 10 s of post-credits scene.
        let own = Fp {
            start_ms: 600_000,
            end_ms: 650_000,
            item_ms: 100.0,
            data: [noise(100), credits.clone(), noise(100)].concat(),
        };
        // The other file's credits run to its end (its audio ends 1.5 s
        // after its last fingerprint value starts).
        let other =
            Fp { start_ms: 500_000, end_ms: 535_000 + 1_500, item_ms: 100.0, data: [noise(50), credits].concat() };
        let (start, end) = shared_segment(&own, &other, MarkerKind::Credits).unwrap();
        // The first match starts up to a second early: START_OFFSET_MS.
        assert!((start - 610_700).abs() <= 400, "{start}");
        assert_eq!(end, 640_000 + 1_500, "extended to where the other's audio ends");
        assert_eq!(finalize(Some((300, 30_100)), MarkerKind::Intro, 1_300_000).map(|f| f.start_ms), Some(0));
    }

    #[test]
    fn cache_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("7_100_5_0_1000.fp");
        let fp = Fp { start_ms: 42, end_ms: 1_042, item_ms: 123.8, data: vec![1, 2, u32::MAX] };
        write_cached(dir.path(), &old, 7, &fp);
        let back = read_cached(&old).unwrap();
        assert_eq!((back.start_ms, back.end_ms, back.data.clone()), (42, 1_042, vec![1, 2, u32::MAX]));
        // A new version of file 7 replaces the old cache entries.
        let new = dir.path().join("7_200_6_0_1000.fp");
        write_cached(dir.path(), &new, 7, &fp);
        assert!(!old.exists() && new.exists());
    }
}

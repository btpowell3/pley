//! Recording Live TV (a DVR): series and single airings to record, and the
//! recorder that records them into Live TV's recordings folder.
//!
//! - One task plans ([`super::plan`]): every half minute, after each change
//!   of series, recordings or settings, and after each read of a guide. It
//!   schedules series' airings, marks conflicts, and starts a recording's own
//!   task shortly before it is due.
//! - A recording's task sleeps until its start (less its padding), holds its
//!   channel's tuner ([`super::tuner::Tuners::record`]) and writes what the
//!   tuner sends to `<recordings folder>/.pley-recordings/<id>.ts` through a
//!   writer of its own, made safe on disk every [`SYNC_EVERY`]. A tuner that
//!   ends (the provider gave up, the device was busy) is held again every
//!   [`RETRY_EVERY`], what comes added to the same file (MPEG-TS goes on
//!   from where it left off), and data the writer couldn't keep up with is
//!   logged: either way it is `interrupted`. It stops at its stop (plus
//!   padding), [`MAX_LENGTH`] at most, when its disk has less free than the
//!   settings ask, or when it is stopped.
//! - Done, its file moves to its name in the recordings folder
//!   ([`super::paths`]) and becomes an item of the recordings library, which
//!   nothing lists: only Live TV opens it, to those who see it
//!   ([`LiveTv::may_open_recording`]). One that recorded nothing failed.
//! - When the server stops, recordings close their files and stay
//!   `recording`; when it starts again, one whose time hasn't passed records
//!   the rest into the same file, and one whose time has is finished as it is.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::{Duration, Instant};

use bytes::Bytes;
use parking_lot::Mutex;
use pley_transcoder_api::MediaInfo;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::{Notify, broadcast, mpsc};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

use super::plan::{self, Change, State};
use super::timeline::{self, Timeline};
use super::tuner::{RecordAs, Tune};
use super::{Access, ChannelRow, LiveSettings, LiveTv, SeenBy, SourceOf, folder, paths};
use crate::auth::AuthUser;
use crate::error::AppError;
use crate::events::ServerEvent;
use crate::transcoder::Transcoder;
use crate::trickplay::TrickplayService;
use crate::util::now;

/// How often the plan is made again, at most this long apart.
const TICK: Duration = Duration::from_secs(30);
/// A recording's task starts this long before the recording does (it sleeps
/// until then): ticks may be [`TICK`] apart.
const LEAD: i64 = 90;
/// A recording is never longer than this.
pub const MAX_LENGTH: i64 = plan::MAX_LENGTH;
/// How late a recording may start before it counts as cut short.
const LATE: i64 = 60;
/// A tuner lost is held again this often.
const RETRY_EVERY: Duration = Duration::from_secs(10);
/// One that starts as another ends on the same connection finds it still
/// held for a moment: it asks every second for this long.
const HANDOVER: i64 = 15;
/// A recording done waits this long for a transcoder that is starting to
/// read its file; past it, the next look over the files has it read.
const TRANSCODER_WAIT: Duration = Duration::from_secs(30);
/// What is written is made safe on disk this often.
const SYNC_EVERY: Duration = Duration::from_secs(10);
/// Free space is looked at this often while recording.
const SPACE_EVERY: Duration = Duration::from_secs(60);
/// How often a recording under way looks again at when it ends.
const WINDOW_EVERY: Duration = Duration::from_secs(10);
/// Bytes waiting for the writer, at most: a disk slower than the tuner
/// (or one that stopped answering) has what comes past it dropped, which
/// is said, rather than hold the recording up.
const WRITER_BYTES: usize = 64 << 20;
/// A gigabyte of the settings, as the apps show sizes: 1,024³ bytes.
const GB: u64 = 1 << 30;
/// Recordings canceled, failed or deleted are listed this long.
const KEPT: i64 = 30 * 86_400;
/// Recordings' files are looked over this often: gone, back, expired, or
/// left in a work folder.
const SWEEP_EVERY: Duration = Duration::from_secs(600);
/// A file left in a work folder by no recording goes after this long.
const ORPHAN_AFTER: Duration = Duration::from_secs(86_400);
/// A file to be deleted that is still read is waited for this long.
const LET_GO: Duration = Duration::from_secs(3);
/// How many pages of 100 recordings making room looks through.
const ROOM_PAGES: usize = 20;
/// Recordings deleted at most at once to make room, then the space is
/// looked at again.
const ROOM_AT_ONCE: usize = 5;
/// Room made ahead: what a recording writes in this long at its rate.
const ROOM_AHEAD: u64 = 300;
/// The rate a recording is taken to write before its own is known: an
/// HDHomeRun's ATSC channel, 19.4 Mb/s, is about 8 GB an hour.
const RATE_GUESS: u64 = 8_000_000_000 / 3600;
/// Padding, in seconds, at most and by default.
pub const MAX_PADDING: i64 = 3600;
pub const PADDING_BEFORE: i64 = 60;
pub const PADDING_AFTER: i64 = 180;

/// Why a recording failed or was cut short.
pub mod reason {
    pub const NO_TUNER: &str = "no_tuner";
    pub const CHANNEL_GONE: &str = "channel_gone";
    pub const DISK_FULL: &str = "disk_full";
    pub const WRITE_FAILED: &str = "write_failed";
    /// The folder it goes into isn't there: a disk away, a share not
    /// mounted. Pley doesn't make it, lest it write on what's below.
    pub const NO_FOLDER: &str = "no_folder";
    pub const INTERRUPTED: &str = "interrupted";
    pub const STOPPED: &str = "stopped";
    pub const RECORDING_OFF: &str = "recording_off";
    /// Deleted: past the days recordings are kept.
    pub const EXPIRED: &str = "expired";
    /// Deleted: a recording needed its room.
    pub const MADE_ROOM: &str = "made_room";
    /// Deleted by those who asked for it, or an administrator.
    pub const REMOVED: &str = "removed";
    /// Deleted: its series keeps only its latest.
    pub const SERIES_KEPT: &str = "series_kept";
    /// Recordings take the most space the settings let them.
    pub const OVER_LIMIT: &str = "over_limit";
    /// Recorded, but not yet given its name (a folder it couldn't write
    /// in): it stays in its work folder, tried again in a while.
    pub const NOT_MOVED: &str = "not_moved";

    /// The reason a recording done was cut short for, as it is kept.
    pub fn cut_short(kept: &str) -> Option<&'static str> {
        [NO_TUNER, CHANNEL_GONE, DISK_FULL, WRITE_FAILED, NO_FOLDER, INTERRUPTED, STOPPED, RECORDING_OFF, OVER_LIMIT]
            .into_iter()
            .find(|why| *why == kept)
    }
}

pub struct Recorder {
    /// Reads a recording's file when it's done.
    transcoder: Arc<Transcoder>,
    trickplay: Arc<TrickplayService>,
    /// Where a recording's picture is kept as its item's.
    store: Arc<crate::store::Store>,
    /// Pley's data folder: recordings' folders in it are kept relative to it,
    /// so they move with it.
    data_dir: PathBuf,
    /// The recordings folder when the settings choose none: `recordings` in
    /// the data folder unless the configuration says otherwise.
    own_dir: PathBuf,
    /// What is played now: a recording played isn't deleted.
    sessions: Arc<crate::playback::Sessions>,
    /// When the files were last looked over.
    swept: Mutex<Option<Instant>>,
    /// They are looked over now.
    sweeping: std::sync::atomic::AtomicBool,
    /// Recordings left in a work folder whose move was tried again once.
    salvaged: Mutex<HashSet<i64>>,
    /// Recordings let go of as their series keeps only its latest, until
    /// they're deleted: said so.
    series_let_go: Mutex<HashSet<i64>>,
    /// Recordings deleted whose file is still read: off every list, their
    /// file goes once it's free ([`LiveTv::delete_once_free`]).
    leaving: Mutex<HashSet<i64>>,
    /// Pley's own folders, never a recordings folder ([`super::folder`]).
    protected: Vec<PathBuf>,
    /// Held while a library's folders, or the recordings folder, are looked
    /// at and written: changed at the same time, neither would see the other.
    folders: tokio::sync::Mutex<()>,
    /// Makes the plan again now.
    poke: Notify,
    /// The recordings whose task runs, by id.
    running: Mutex<HashMap<i64, Running>>,
    tasks: TaskTracker,
    /// The server stopping: tasks close their files and leave their state.
    stopping: Mutex<CancellationToken>,
}

/// A recording's task, as others stop it.
#[derive(Clone)]
struct Running {
    stop: CancellationToken,
    /// Why it was stopped ([`reason::STOPPED`] by its owners).
    why: Arc<Mutex<Option<&'static str>>>,
    /// The channel it records.
    channel_id: Option<i64>,
    /// The channel and source whose tuner it holds, or held last while it
    /// waits to hold one again: an administrator stopping either stops it.
    held: Arc<Mutex<Option<(i64, i64)>>>,
    /// It holds the tuner now.
    holding: Arc<std::sync::atomic::AtomicBool>,
    /// It was refused a tuner, by Pley's count or the provider itself (a
    /// tuner that gave nothing), since anything last came: it waits for one.
    /// Until then it is only being given it.
    refused: Arc<std::sync::atomic::AtomicBool>,
    /// When its program is on: counted among the [`plan::AT_ONCE`] only
    /// with those on at the same time, as the plan counts them (not in its
    /// padding, nor while it waits for a later program).
    program: (i64, i64),
}

impl Running {
    fn new(channel_id: Option<i64>, program: (i64, i64)) -> Self {
        Self {
            program,
            stop: CancellationToken::new(),
            why: Arc::default(),
            channel_id,
            held: Arc::default(),
            holding: Arc::default(),
            refused: Arc::default(),
        }
    }
}

/// `info` of recording `row`'s file with a length that can be: a player
/// told a wrong one has a seek bar of hours, and no end to say it was
/// watched. A file's is the time between its first and last pictures, by its
/// timestamps, which run on as they're written ([`Timeline`]); where a stream
/// has them wrong all the same, it is as long as it recorded.
fn timed(mut info: MediaInfo, row: &RecordingRow) -> MediaInfo {
    let (Some(began), Some(ended)) = (row.started_at, row.ended_at) else { return info };
    let recorded = (ended - began) * 1000;
    let whole = row.reason.is_none();
    let can_be =
        info.duration_ms.is_some_and(|d| d <= recorded + recorded / 4 + 120_000 && !(whole && d < recorded / 2));
    if recorded > 0 && !can_be {
        info.duration_ms = Some(recorded);
        info.bitrate = row.file_size.map(|size| size.saturating_mul(8000) / recorded);
    }
    info
}

impl Recorder {
    pub fn new(
        transcoder: Arc<Transcoder>,
        trickplay: Arc<TrickplayService>,
        store: Arc<crate::store::Store>,
        (data_dir, own_dir, protected): (PathBuf, PathBuf, Vec<PathBuf>),
        sessions: Arc<crate::playback::Sessions>,
    ) -> Self {
        Self {
            transcoder,
            trickplay,
            store,
            data_dir,
            own_dir,
            sessions,
            swept: Mutex::default(),
            sweeping: std::sync::atomic::AtomicBool::new(false),
            salvaged: Mutex::default(),
            series_let_go: Mutex::default(),
            leaving: Mutex::default(),
            protected,
            folders: tokio::sync::Mutex::default(),
            poke: Notify::new(),
            running: Mutex::default(),
            tasks: TaskTracker::new(),
            stopping: Mutex::new(CancellationToken::new()),
        }
    }
}

/// A recording's row.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RecordingRow {
    pub id: i64,
    pub channel_id: Option<i64>,
    pub channel_name: String,
    pub title: String,
    pub title_key: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub categories: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub program_key: Option<String>,
    pub start: i64,
    pub stop: i64,
    pub padding_before: i64,
    pub padding_after: i64,
    pub state: String,
    pub reason: Option<String>,
    pub conflict: bool,
    pub library_id: Option<i64>,
    pub path: Option<String>,
    pub bytes: i64,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub created_at: i64,
    pub tune_channel_id: Option<i64>,
    pub rec_start: Option<i64>,
    pub rec_stop: Option<i64>,
    pub root: Option<String>,
    pub file_size: Option<i64>,
    pub file_print: Option<String>,
    pub work_name: Option<String>,
    /// Its item in the recordings library, once done.
    pub item_id: Option<i64>,
    /// The guide's picture of its program, kept when it was scheduled.
    pub image: Option<String>,
    /// Why one not yet moved into its folder was cut short, if it was.
    pub cut_reason: Option<String>,
}

impl RecordingRow {
    pub fn state(&self) -> State {
        match self.state.as_str() {
            "recording" => State::Recording,
            "done" => State::Done,
            "failed" => State::Failed,
            "canceled" => State::Canceled,
            "deleted" => State::Deleted,
            "missing" => State::Missing,
            _ => State::Scheduled,
        }
    }

    /// As the plan looks at it, with its owners.
    fn planned(&self, owners: Vec<plan::Owner>) -> plan::Recording {
        plan::Recording {
            id: self.id,
            channel_id: self.channel_id,
            start: self.start,
            stop: self.stop,
            padding_before: self.padding_before,
            padding_after: self.padding_after,
            state: self.state(),
            conflict: self.conflict,
            title_key: self.title_key.clone(),
            subtitle: self.subtitle.clone(),
            description: self.description.clone(),
            season: self.season,
            episode: self.episode,
            program_key: self.program_key.clone(),
            owners,
            tune_channel_id: self.tune_channel_id,
            rec: self.rec_start.zip(self.rec_stop),
        }
    }

    pub fn categories(&self) -> Vec<String> {
        self.categories.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default()
    }

    /// When it starts and stops recording: as the plan placed it (its
    /// padding trimmed where a connection was needed), else padding and
    /// all; no longer than [`MAX_LENGTH`].
    pub fn window(&self) -> (i64, i64) {
        match (self.rec_start, self.rec_stop) {
            (Some(from), Some(until)) if from < until => (from, until.min(from + MAX_LENGTH)),
            _ => plan::padded(self.start, self.stop, self.padding_before, self.padding_after),
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct OwnerRow {
    pub recording_id: i64,
    pub user_id: i64,
    pub rule_id: Option<i64>,
    pub canceled: bool,
    pub created_at: i64,
    /// They keep it: it isn't deleted for its age or for room.
    pub keep: bool,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct RuleRow {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub title_key: String,
    pub channel_id: Option<i64>,
    pub new_only: bool,
    pub padding_before: i64,
    pub padding_after: i64,
    pub created_at: i64,
    /// Its latest recordings done kept for whoever records it; none: all.
    pub keep_latest: Option<i64>,
}

/// What a program row gives the plan.
#[derive(sqlx::FromRow)]
struct ProgramFound {
    source_id: i64,
    guide_id: String,
    start: i64,
    stop: i64,
    title: String,
    subtitle: Option<String>,
    description: Option<String>,
    categories: Option<String>,
    season: Option<i64>,
    episode: Option<i64>,
    program_key: Option<String>,
    is_new: bool,
    image: Option<String>,
}

/// Whether a program of `categories` is a film: it's named as one.
pub(crate) fn is_film(categories: &[String]) -> bool {
    categories.iter().any(|c| matches!(c.trim().to_lowercase().as_str(), "movie" | "movies" | "film" | "films"))
}

fn not_deleted() -> AppError {
    AppError::ConflictAs("not_deleted", "the recording's file couldn't be deleted".into())
}

fn internal(e: impl Into<anyhow::Error>) -> AppError {
    AppError::Internal(e.into())
}

/// How a recording's task ended.
#[derive(Debug, Default)]
struct Outcome {
    /// Something was missed: a gap, data dropped, a restart.
    gap: bool,
    /// Why it ended before its time, or never started.
    why: Option<&'static str>,
    /// The tuner was never had: why not.
    never: Option<&'static str>,
    /// The server is stopping: nothing is finished.
    shutdown: bool,
}

impl Outcome {
    /// Why parts of the recording are missing, if any are.
    fn cut_short(&self) -> Option<&'static str> {
        self.why.or(self.gap.then_some(reason::INTERRUPTED))
    }
}

impl LiveTv {
    /// Starts the recorder's task, until `stopping`.
    pub fn start_recordings(self: &Arc<Self>, stopping: CancellationToken) {
        *self.recorder.stopping.lock() = stopping.clone();
        // One chosen in the settings was checked then; the configuration's may
        // be another since. On a task of its own: a share may take a while.
        let this = self.clone();
        tokio::spawn(async move {
            if this.settings().recording_enabled {
                let folder = this.recordings_dir();
                if let Some(problem) = this.check_folder(&folder.to_string_lossy()).await.problem {
                    tracing::warn!("the recordings folder {} doesn't take recordings: {problem}", folder.display());
                }
            }
        });
        let this = self.clone();
        tokio::spawn(async move {
            this.fold_titles().await;
            loop {
                if this.settings().recording_enabled {
                    // Only what the plan placed starts: one asked for while it
                    // was made waits for the next, which comes at once.
                    let placed = match this.plan_recordings().await {
                        Ok(placed) => Some(placed),
                        Err(err) => {
                            tracing::warn!("planning Live TV recordings failed: {err}");
                            None
                        }
                    };
                    if let Err(err) = this.start_due(placed.as_ref()).await {
                        tracing::warn!("starting Live TV recordings failed: {err}");
                    }
                } else if let Err(err) = this.while_off().await {
                    tracing::warn!("stopping Live TV recordings failed: {err}");
                }
                this.sweep_when_due(&stopping);
                tokio::select! {
                    () = stopping.cancelled() => break,
                    () = this.recorder.poke.notified() => {}
                    () = tokio::time::sleep(TICK) => {}
                }
            }
        });
    }

    /// Looks the files over when that is due, on a task of its own, one at
    /// a time: a slow share or a picture's site that doesn't answer never
    /// holds up the recordings about to start.
    fn sweep_when_due(self: &Arc<Self>, stopping: &CancellationToken) {
        use std::sync::atomic::Ordering::SeqCst;
        let due = self.recorder.swept.lock().is_none_or(|at| at.elapsed() >= SWEEP_EVERY);
        if !due || self.recorder.sweeping.swap(true, SeqCst) {
            return;
        }
        *self.recorder.swept.lock() = Some(Instant::now());
        // Over however it ends; asked for again meanwhile, it comes at once.
        struct Swept(Arc<LiveTv>);
        impl Drop for Swept {
            fn drop(&mut self) {
                self.0.recorder.sweeping.store(false, SeqCst);
                if self.0.recorder.swept.lock().is_none() {
                    self.0.recordings_changed();
                }
            }
        }
        let (swept, stopping) = (Swept(self.clone()), stopping.clone());
        tokio::spawn(async move {
            tokio::select! {
                () = stopping.cancelled() => {}
                done = swept.0.sweep() => if let Err(err) = done {
                    tracing::warn!("looking over Live TV recordings' files failed: {err}");
                },
            }
        });
    }

    /// Waits a while for recordings to close their files, as the server stops.
    pub async fn stop_recordings(&self) {
        self.recorder.stopping.lock().cancel();
        self.recorder.tasks.close();
        let _ = tokio::time::timeout(Duration::from_secs(15), self.recorder.tasks.wait()).await;
    }

    /// Series, recordings or settings changed: the plan is made again now.
    pub fn recordings_changed(&self) {
        self.recorder.poke.notify_one();
    }

    /// Tells the owners of recordings `ids` (and administrators) that they changed.
    async fn tell_owners(&self, ids: &[i64]) {
        let mut users = HashSet::new();
        for id in ids {
            if let Ok(owners) = self.owners(*id).await {
                users.extend(owners.iter().map(|o| o.user_id));
            }
        }
        for user_id in users {
            self.events.send(ServerEvent::LiveRecordingsChanged { user_id, shared: false });
        }
    }

    /// Tells those who see others' recordings done (as
    /// [`LiveTv::sharing`] says) that they changed: one more, or one gone.
    async fn tell_sharers(&self) {
        self.tell_those_seeing(self.settings().recordings_seen_by).await;
    }

    /// Tells those who see others' recordings when `seen_by` do.
    async fn tell_those_seeing(&self, seen_by: SeenBy) {
        let sql = match seen_by {
            SeenBy::Owners => return,
            SeenBy::Home => "SELECT id FROM users WHERE home AND max_age IS NULL",
            SeenBy::Everyone => "SELECT id FROM users WHERE max_age IS NULL",
        };
        match sqlx::query_scalar::<_, i64>(sql).fetch_all(&self.db.read).await {
            Ok(users) => {
                for user_id in users {
                    self.events.send(ServerEvent::LiveRecordingsChanged { user_id, shared: true });
                }
            }
            Err(err) => tracing::warn!("those who see recordings weren't told of a change: {err}"),
        }
    }

    pub async fn owners(&self, id: i64) -> sqlx::Result<Vec<OwnerRow>> {
        sqlx::query_as("SELECT * FROM live_recording_owners WHERE recording_id = ? ORDER BY created_at, user_id")
            .bind(id)
            .fetch_all(&self.db.read)
            .await
    }

    pub async fn recording_row(&self, id: i64) -> sqlx::Result<Option<RecordingRow>> {
        sqlx::query_as("SELECT * FROM live_recordings WHERE id = ?").bind(id).fetch_optional(&self.db.read).await
    }

    /// Whether `user` may record: administrators always (whatever signed
    /// them in); others who may watch, as `recording` says.
    pub async fn may_record(&self, user: &AuthUser) -> bool {
        if user.is_admin || self.account_is_admin(user.id).await {
            return true;
        }
        if !self.may_watch(user).await {
            return false;
        }
        match self.settings().recording {
            Access::Admins => false,
            Access::Home => self.in_home(user.id).await.unwrap_or(false),
            Access::Everyone => true,
        }
    }

    /// Whether account `user_id` may record (not when it is disabled or
    /// gone), each asked once in `known`.
    async fn may_record_cached(&self, known: &mut HashMap<i64, bool>, user_id: i64) -> Result<bool, AppError> {
        if let Some(may) = known.get(&user_id) {
            return Ok(*may);
        }
        let may = match AuthUser::load(&self.db, user_id).await.map_err(internal)? {
            Some(user) => self.may_record(&user).await,
            None => false,
        };
        known.insert(user_id, may);
        Ok(may)
    }

    /// The recordings folder: the one the settings choose, else Pley's own.
    pub fn recordings_dir(&self) -> PathBuf {
        self.recordings_dir_of(&self.settings())
    }

    fn recordings_dir_of(&self, settings: &LiveSettings) -> PathBuf {
        settings.recordings_folder.as_deref().map_or_else(|| self.recorder.own_dir.clone(), PathBuf::from)
    }

    /// Whether Pley's own recordings folder is in its data folder, not one
    /// the server was started with on another disk, which may be away.
    fn own_in_data_dir(&self) -> bool {
        self.recorder.own_dir.starts_with(&self.recorder.data_dir)
    }

    /// Pley's own recordings folder, used when the settings choose none.
    pub fn own_recordings_dir(&self) -> &Path {
        &self.recorder.own_dir
    }

    /// Where recordings go takes them, when recording is on and that, or
    /// the folder, changed: checked, and made when it isn't there yet. A
    /// folder chosen before isn't looked at again: a disk away for a while
    /// doesn't keep Live TV's other settings from being saved.
    pub(crate) async fn check_recordings_folder(
        &self,
        settings: &LiveSettings,
        before: &LiveSettings,
    ) -> Result<(), AppError> {
        let changed = settings.recordings_folder != before.recordings_folder
            || (settings.recording_enabled && !before.recording_enabled);
        if !settings.recording_enabled || !changed {
            return Ok(());
        }
        let folder = self.recordings_dir_of(settings);
        let found = self.check_folder(&folder.to_string_lossy()).await;
        if let Some(problem) = found.problem {
            return Err(AppError::ConflictAs(
                "recordings_folder",
                format!("recordings can't be written in {}: {problem}", folder.display()),
            ));
        }
        if found.will_create {
            crate::util::blocking(move || Ok::<_, anyhow::Error>(std::fs::create_dir_all(&folder)?))
                .await
                .map_err(|err| AppError::ConflictAs("recordings_folder", format!("{err:#}")))?;
        }
        Ok(())
    }

    /// Whether folder `path` takes recordings ([`folder::check`]): Pley's
    /// own recordings folder when it is empty.
    pub async fn check_folder(&self, path: &str) -> folder::FolderCheck {
        let path = match path.trim() {
            "" => self.recorder.own_dir.to_string_lossy().into_owned(),
            path => path.to_owned(),
        };
        let libraries: Vec<PathBuf> = crate::library::list_libraries(&self.db)
            .await
            .unwrap_or_default()
            .into_iter()
            .flat_map(|l| l.paths())
            .collect();
        let (protected, own) = (self.recorder.protected.clone(), self.recorder.own_dir.clone());
        let data_dir = self.recorder.data_dir.clone();
        let checked = crate::util::blocking(move || {
            let mounts = crate::network::in_container().then(|| crate::folders::mounts(&data_dir));
            let cx = folder::Context {
                protected: &protected,
                own: Some(&own),
                libraries: &libraries,
                mounts: mounts.as_deref(),
            };
            let mut found = folder::check(&path, &cx);
            found.in_data_folder = folder::real_path(Path::new(&path)).starts_with(folder::real_path(&data_dir));
            if matches!(found.problem, Some("read_only" | "denied" | "not_mounted" | "write_failed")) {
                found.hint = folder::hint(Path::new(&path));
            }
            Ok::<_, anyhow::Error>(found)
        })
        .await;
        checked.unwrap_or_default()
    }

    /// Held from the look at the folders of libraries and recordings until
    /// what was asked for is written, so that they never overlap.
    pub async fn changing_folders(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.recorder.folders.lock().await
    }

    /// Whether a library's folder `path` would hold the recordings folder,
    /// or one recordings were written in before it changed, or be in it:
    /// refused, as the library would show recordings.
    pub async fn holds_recordings(&self, path: &Path) -> bool {
        let earlier: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT root FROM live_recordings WHERE root IS NOT NULL \
             AND state IN ('scheduled', 'recording', 'done', 'missing', 'failed')",
        )
        .fetch_all(&self.db.read)
        .await
        .unwrap_or_default();
        // Off, with none recorded, there is nothing to keep apart: turning it
        // on checks its folder against the libraries'.
        let mut dirs = Vec::new();
        if self.settings().recording_enabled {
            dirs.push(self.recordings_dir());
        }
        dirs.extend(earlier.into_iter().map(|root| kept_at(&self.recorder.data_dir, &root)));
        let path = path.to_path_buf();
        crate::util::blocking(move || Ok::<_, anyhow::Error>(dirs.iter().any(|dir| folder::overlap(&path, dir))))
            .await
            .unwrap_or(false)
    }

    /// The settings changed: the files are looked over again soon, as the
    /// days recordings are kept may have, and those who see others'
    /// recordings since, or no more (who does `was` another), are told.
    pub(crate) async fn settings_changed(&self, was: SeenBy) {
        *self.recorder.swept.lock() = None;
        if was != self.settings().recordings_seen_by {
            self.tell_those_seeing(SeenBy::Everyone).await;
        }
    }

    /// Folds the titles of programs read before titles were folded, once:
    /// a batch of rows at a time, each found by its key (a title at a time
    /// would read every row left for each title).
    async fn fold_titles(&self) {
        loop {
            let rows: Vec<(i64, String, i64, String)> = match sqlx::query_as(
                "SELECT source_id, guide_id, start, title FROM live_programs WHERE title_key IS NULL LIMIT 2000",
            )
            .fetch_all(&self.db.read)
            .await
            {
                Ok(rows) if !rows.is_empty() => rows,
                _ => return,
            };
            let folded = async {
                let mut tx = self.db.write.begin().await?;
                for (source_id, guide_id, start, title) in &rows {
                    sqlx::query(
                        "UPDATE live_programs SET title_key = ? WHERE source_id = ? AND guide_id = ? AND start = ?",
                    )
                    .bind(plan::fold(title))
                    .bind(source_id)
                    .bind(guide_id)
                    .bind(start)
                    .execute(&mut *tx)
                    .await?;
                }
                tx.commit().await
            };
            if let Err(err) = folded.await {
                tracing::warn!("folding the guide's titles failed: {err}");
                return;
            }
        }
    }

    /// Makes the plan again and does what it says: the recordings it
    /// placed, those to come and those it scheduled.
    async fn plan_recordings(&self) -> Result<HashSet<i64>, AppError> {
        let at = now();
        let lineup = self.lineup().await?;
        // The series of those who may record now.
        let all_rules: Vec<RuleRow> =
            sqlx::query_as("SELECT * FROM live_recording_rules").fetch_all(&self.db.read).await.map_err(internal)?;
        let mut allowed: HashMap<i64, bool> = HashMap::new();
        let mut rules = Vec::new();
        for r in &all_rules {
            if self.may_record_cached(&mut allowed, r.user_id).await? {
                rules.push(plan::Rule {
                    id: r.id,
                    user_id: r.user_id,
                    title_key: r.title_key.clone(),
                    channel_id: r.channel_id,
                    new_only: r.new_only,
                    padding_before: r.padding_before,
                    padding_after: r.padding_after,
                    created_at: r.created_at,
                });
            }
        }
        // The recordings: those to come, and those of the series' titles.
        let rows: Vec<RecordingRow> = sqlx::query_as(
            "SELECT * FROM live_recordings WHERE state IN ('scheduled', 'recording') OR (state = 'canceled' AND stop > ?) \
             OR title_key IN (SELECT title_key FROM live_recording_rules)",
        )
        .bind(at)
        .fetch_all(&self.db.read)
        .await
        .map_err(internal)?;
        let ids: HashSet<i64> = rows.iter().map(|r| r.id).collect();
        let mut owners: HashMap<i64, Vec<plan::Owner>> = HashMap::new();
        let owner_rows: Vec<OwnerRow> =
            sqlx::query_as("SELECT * FROM live_recording_owners").fetch_all(&self.db.read).await.map_err(internal)?;
        for o in owner_rows.into_iter().filter(|o| ids.contains(&o.recording_id)) {
            // Someone who may no longer record has none placed on the tuners
            // (the recorder doesn't start theirs): as if they had let it go,
            // for this plan only.
            let may = o.canceled || self.may_record_cached(&mut allowed, o.user_id).await?;
            // A series' as old as the series, scheduled or about to be.
            let series = o.rule_id.and_then(|id| all_rules.iter().find(|r| r.id == id));
            owners.entry(o.recording_id).or_default().push(plan::Owner {
                user_id: o.user_id,
                rule_id: o.rule_id,
                canceled: o.canceled || !may,
                since: series.map_or(o.created_at, |r| r.created_at),
            });
        }
        let recordings: Vec<plan::Recording> =
            rows.iter().map(|r| r.planned(owners.remove(&r.id).unwrap_or_default())).collect();
        // The sources whose guides mark nothing new: a series of new episodes
        // only would record nothing there, so each airing counts as new, and
        // the plan records each episode once.
        let unmarked: HashSet<i64> = sqlx::query_scalar("SELECT id FROM live_sources WHERE guide_marks_new = 0")
            .fetch_all(&self.db.read)
            .await
            .map_err(internal)?
            .into_iter()
            .collect();
        // The guide: the series' titles from now on, and around the
        // recordings to come and under way, by the channels shown.
        let mut by_key: HashMap<(i64, &str), Vec<&ChannelRow>> = HashMap::new();
        for c in lineup.shown() {
            if let Some(key) = c.guide_key() {
                by_key.entry((c.source_id, key)).or_default().push(c);
            }
        }
        let by_id: HashMap<i64, &ChannelRow> = lineup.rows.iter().map(|c| (c.id, c)).collect();
        let mut found: Vec<ProgramFound> = Vec::new();
        let keys: HashSet<&str> = rules.iter().map(|r| r.title_key.as_str()).collect();
        for key in keys {
            found.extend(
                sqlx::query_as::<_, ProgramFound>("SELECT * FROM live_programs WHERE title_key = ? AND stop > ?")
                    .bind(key)
                    .bind(at)
                    .fetch_all(&self.db.read)
                    .await
                    .map_err(internal)?,
            );
        }
        let followed = recordings.iter().filter(|r| {
            matches!(r.state, State::Scheduled | State::Recording)
                && r.stop > at
                && r.owners.iter().any(|o| !o.canceled)
        });
        for r in followed {
            let Some(c) = r.channel_id.and_then(|id| by_id.get(&id)) else { continue };
            let Some(key) = c.guide_key() else { continue };
            found.extend(
                sqlx::query_as::<_, ProgramFound>(
                    "SELECT * FROM live_programs WHERE source_id = ? AND guide_id = ? AND stop > ? AND start < ?",
                )
                .bind(c.source_id)
                .bind(key)
                .bind(r.start - plan::MOVED_WITHIN)
                .bind(r.stop + plan::MOVED_WITHIN)
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?,
            );
        }
        let mut airings: Vec<plan::Airing> = Vec::new();
        let mut seen = HashSet::new();
        for p in &found {
            for c in by_key.get(&(p.source_id, p.guide_id.as_str())).into_iter().flatten() {
                if !seen.insert((c.id, p.start)) {
                    continue;
                }
                airings.push(plan::Airing {
                    channel_id: c.id,
                    start: p.start,
                    stop: p.stop,
                    title: p.title.clone(),
                    title_key: plan::fold(&p.title),
                    subtitle: p.subtitle.clone(),
                    description: p.description.clone(),
                    categories: p.categories.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default(),
                    season: p.season,
                    episode: p.episode,
                    program_key: p.program_key.clone(),
                    is_new: p.is_new || unmarked.contains(&p.source_id),
                    image: p.image.clone(),
                });
            }
        }
        // The channel each recording under way holds the tuner of.
        let holding: HashMap<i64, i64> = self
            .recorder
            .running
            .lock()
            .iter()
            .filter(|(_, r)| r.holding.load(Relaxed))
            .filter_map(|(id, r)| r.held.lock().map(|(channel, _)| (*id, channel)))
            .collect();
        // Where each channel can be recorded, and each source's connections.
        let mut channels: HashMap<i64, plan::Placement> = HashMap::new();
        let held: HashSet<i64> =
            recordings.iter().filter(|r| holding.contains_key(&r.id)).filter_map(|r| r.channel_id).collect();
        let involved = airings.iter().map(|a| a.channel_id).chain(recordings.iter().filter_map(|r| r.channel_id));
        for id in involved {
            if channels.contains_key(&id) {
                continue;
            }
            let Some(c) = by_id.get(&id) else { continue };
            // Hidden: nothing records it (one that has its connection goes
            // on), so it takes no connection.
            if c.hidden && !held.contains(&id) {
                continue;
            }
            let on = std::iter::once(*c).chain(lineup.twins(c)).map(|c| (c.id, c.source_id)).collect();
            channels.insert(id, plan::Placement { on });
        }
        let sources: HashMap<i64, i64> = self
            .source_rows()
            .await
            .map_err(internal)?
            .into_iter()
            .filter(|s| s.enabled)
            .map(|s| (s.id, s.max_connections))
            .collect();
        let changes = plan::plan(&plan::World {
            now: at,
            rules: &rules,
            airings: &airings,
            recordings: &recordings,
            channels: &channels,
            sources: &sources,
            holding: &holding,
        });
        let changed = self.apply(&changes, &rules, &by_id).await?;
        let mut placed = ids;
        placed.extend(changed.iter().copied());
        let cleaned = self.clean_up(at).await?;
        let told: Vec<i64> = changed.into_iter().chain(cleaned).collect();
        if !told.is_empty() {
            self.tell_owners(&told).await;
        }
        Ok(placed)
    }

    /// Does what the plan says, made of `rules` as they were read: the
    /// recordings it changed.
    async fn apply(
        &self,
        changes: &[Change],
        rules: &[plan::Rule],
        channels: &HashMap<i64, &ChannelRow>,
    ) -> Result<Vec<i64>, AppError> {
        if changes.is_empty() {
            return Ok(Vec::new());
        }
        let at = now();
        let mut tx = self.db.write.begin().await.map_err(internal)?;
        let mut changed = Vec::new();
        for change in changes {
            match change {
                Change::Conflict { id, conflict } => {
                    sqlx::query("UPDATE live_recordings SET conflict = ? WHERE id = ?")
                        .bind(conflict)
                        .bind(id)
                        .execute(&mut *tx)
                        .await
                        .map_err(internal)?;
                    changed.push(*id);
                }
                Change::Move { id, to } => {
                    tracing::info!(recording = id, "a recording's airing moved in the guide: following it");
                    sqlx::query(
                        "UPDATE OR IGNORE live_recordings SET start = ?, stop = ?, title = ?, subtitle = ?, description = ?, \
                         season = ?, episode = ?, program_key = ?, rec_start = NULL, rec_stop = NULL \
                         WHERE id = ? AND state = 'scheduled'",
                    )
                    .bind(to.start)
                    .bind(to.stop)
                    .bind(&to.title)
                    .bind(&to.subtitle)
                    .bind(&to.description)
                    .bind(to.season)
                    .bind(to.episode)
                    .bind(&to.program_key)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(internal)?;
                    changed.push(*id);
                }
                Change::Tell { id, subtitle, description, season, episode, program_key } => {
                    sqlx::query(
                        "UPDATE live_recordings SET subtitle = ?, description = ?, season = ?, episode = ?, program_key = ? \
                         WHERE id = ? AND state IN ('scheduled', 'recording')",
                    )
                    .bind(subtitle)
                    .bind(description)
                    .bind(season)
                    .bind(episode)
                    .bind(program_key)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(internal)?;
                    changed.push(*id);
                }
                Change::LetGo { id, user_id } => {
                    tracing::info!(
                        recording = id,
                        "a series records an episode at another airing: this one can't happen"
                    );
                    // Not canceled by them: the series goes on recording it.
                    sqlx::query(
                        "DELETE FROM live_recording_owners WHERE recording_id = ? AND user_id = ? AND rule_id IS NOT NULL \
                         AND canceled = 0 AND recording_id IN (SELECT id FROM live_recordings WHERE state = 'scheduled')",
                    )
                    .bind(id)
                    .bind(user_id)
                    .execute(&mut *tx)
                    .await
                    .map_err(internal)?;
                    changed.push(*id);
                }
                Change::Stop { id, stop } => {
                    tracing::info!(recording = id, "a recording's program ends at another time in the guide now");
                    sqlx::query(
                        "UPDATE live_recordings SET stop = ? WHERE id = ? AND state IN ('scheduled', 'recording')",
                    )
                    .bind(stop)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(internal)?;
                    changed.push(*id);
                }
                Change::Place { id, channel_id, window } => {
                    sqlx::query(
                        "UPDATE live_recordings SET tune_channel_id = ?, rec_start = ?, rec_stop = ? \
                         WHERE id = ? AND state IN ('scheduled', 'recording')",
                    )
                    .bind(channel_id)
                    .bind(window.0)
                    .bind(window.1)
                    .bind(id)
                    .execute(&mut *tx)
                    .await
                    .map_err(internal)?;
                }
                Change::Schedule { airing, user_id, rule_id, padding_before, padding_after, conflict, place } => {
                    // Its series was changed or stopped since it was read:
                    // the next plan, which that asked for, has it as it is.
                    let now: Option<(bool, i64, i64)> = sqlx::query_as(
                        "SELECT new_only, padding_before, padding_after FROM live_recording_rules WHERE id = ?",
                    )
                    .bind(rule_id)
                    .fetch_optional(&mut *tx)
                    .await
                    .map_err(internal)?;
                    let read = rules.iter().find(|r| r.id == *rule_id);
                    if now.is_none() || now != read.map(|r| (r.new_only, r.padding_before, r.padding_after)) {
                        continue;
                    }
                    let name =
                        channels.get(&airing.channel_id).map(|c| c.display_name().to_owned()).unwrap_or_default();
                    let padding = (*padding_before, *padding_after);
                    free_slot(&mut tx, airing).await?;
                    let id = upsert(&mut tx, airing, &name, padding, *conflict, *place, at).await?;
                    sqlx::query(
                        "INSERT INTO live_recording_owners (recording_id, user_id, rule_id, canceled, created_at) \
                         VALUES (?, ?, ?, 0, ?) ON CONFLICT DO NOTHING",
                    )
                    .bind(id)
                    .bind(user_id)
                    .bind(rule_id)
                    .bind(at)
                    .execute(&mut *tx)
                    .await
                    .map_err(internal)?;
                    changed.push(id);
                }
            }
        }
        tx.commit().await.map_err(internal)?;
        Ok(changed)
    }

    /// Recordings nobody wants any more go: scheduled ones are canceled,
    /// those over are forgotten, and canceled, failed or deleted ones a
    /// while after they were ([`KEPT`]).
    async fn clean_up(&self, at: i64) -> Result<Vec<i64>, AppError> {
        let canceled: Vec<i64> = sqlx::query_scalar(
            "UPDATE live_recordings SET state = 'canceled', ended_at = ? WHERE state = 'scheduled' AND NOT EXISTS \
             (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = live_recordings.id AND o.canceled = 0) \
             RETURNING id",
        )
        .bind(at)
        .fetch_all(&self.db.write)
        .await
        .map_err(internal)?;
        // Done ones stay without owners: their file is still there, still
        // counts, and still expires; administrators see them.
        sqlx::query(
            "DELETE FROM live_recordings WHERE COALESCE(reason, '') <> 'not_moved' AND \
             ((state IN ('failed', 'canceled', 'deleted') AND NOT EXISTS \
             (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = live_recordings.id)) \
             OR (state IN ('failed', 'canceled', 'deleted') AND MAX(stop, COALESCE(ended_at, 0)) < ?))",
        )
        .bind(at - KEPT)
        .execute(&self.db.write)
        .await
        .map_err(internal)?;
        Ok(canceled)
    }

    /// Recording is turned off: those under way stop (what they recorded goes
    /// into the library), and those whose time passes meanwhile fail.
    async fn while_off(self: &Arc<Self>) -> Result<(), AppError> {
        let ids: Vec<i64> = self.recorder.running.lock().keys().copied().collect();
        for id in ids {
            self.stop_recording(id, reason::RECORDING_OFF);
        }
        // Under way when the server stopped, and nothing records it now:
        // what was written is kept.
        let left: Vec<i64> = sqlx::query_scalar("SELECT id FROM live_recordings WHERE state = 'recording'")
            .fetch_all(&self.db.read)
            .await
            .map_err(internal)?;
        for id in left {
            if self.recorder.running.lock().contains_key(&id) {
                continue;
            }
            // As it is now: its task may have finished it since.
            let row = self.recording_row(id).await.map_err(internal)?;
            if let Some(row) = row.filter(|r| r.state() == State::Recording) {
                let outcome = Outcome { gap: true, why: Some(reason::RECORDING_OFF), ..Outcome::default() };
                self.run(row, |this, row, _| async move { this.finish(&row, outcome).await });
            }
        }
        let at = now();
        let missed: Vec<i64> = sqlx::query_scalar(
            "UPDATE live_recordings SET state = 'failed', reason = ?, ended_at = ? \
             WHERE state = 'scheduled' AND COALESCE(rec_stop, stop + padding_after) <= ? RETURNING id",
        )
        .bind(reason::RECORDING_OFF)
        .bind(at)
        .bind(at)
        .fetch_all(&self.db.write)
        .await
        .map_err(internal)?;
        let cleaned = self.clean_up(at).await?;
        let told: Vec<i64> = missed.into_iter().chain(cleaned).collect();
        if !told.is_empty() {
            self.tell_owners(&told).await;
        }
        Ok(())
    }

    /// Starts the task of each recording due soon whose task isn't running,
    /// and finishes those whose time passed while the server was stopped.
    /// With `placed`, one to come that the plan didn't place yet (asked for
    /// as it was made) waits for the next plan, lest it start before the
    /// plan finds it in conflict.
    async fn start_due(self: &Arc<Self>, placed: Option<&HashSet<i64>>) -> Result<(), AppError> {
        let at = now();
        let due: Vec<RecordingRow> = sqlx::query_as(
            "SELECT * FROM live_recordings WHERE state IN ('scheduled', 'recording') AND start - padding_before <= ? \
             ORDER BY start",
        )
        .bind(at + LEAD)
        .fetch_all(&self.db.read)
        .await
        .map_err(internal)?;
        for row in due {
            if self.recorder.running.lock().contains_key(&row.id) {
                continue;
            }
            // As it is now: its task may have finished it since it was read.
            let Some(row) = self.recording_row(row.id).await.map_err(internal)? else { continue };
            if !matches!(row.state(), State::Scheduled | State::Recording) {
                continue;
            }
            if row.state() == State::Scheduled && placed.is_some_and(|p| !p.contains(&row.id)) {
                self.recordings_changed();
                continue;
            }
            let owners = self.owners(row.id).await.map_err(internal)?;
            let wanted = owners.iter().any(|o| !o.canceled);
            let passed = row.window().1 <= at;
            // Stopped before it went on after a restart ([`Self::stop_waiting`]).
            let stopped = row.reason.as_deref() == Some(reason::STOPPED);
            if row.state() == State::Recording && (stopped || passed || !wanted || self.taker(row.id).await.is_none()) {
                // Recording when the server stopped, and over since, let go,
                // or for nobody who may record now: what was written is kept.
                let why = (stopped || !passed).then_some(reason::STOPPED);
                let outcome = Outcome { gap: true, why, ..Outcome::default() };
                self.run(row, |this, row, _| async move { this.finish(&row, outcome).await });
                continue;
            }
            if !wanted {
                // Canceled by the plan's clean-up.
                continue;
            }
            if passed {
                // Its time passed while the server was stopped, or the tuners were others'.
                self.fail(&row, if row.conflict { reason::NO_TUNER } else { reason::INTERRUPTED }).await;
                continue;
            }
            // In conflict, it waits: the tuners are for the recordings placed
            // before it, until the plan finds it room.
            if row.conflict && row.state() == State::Scheduled {
                continue;
            }
            // One waiting for a connection takes no place: the plan keeps it one
            // while its channel is there, and none once it's gone.
            let programs: Vec<(i64, i64)> = {
                let running = self.recorder.running.lock();
                let recording = running.values().filter(|r| r.holding.load(Relaxed) || !r.refused.load(Relaxed));
                recording.map(|r| r.program).collect()
            };
            if plan::overlapping(&programs, (row.start.max(at), row.stop.max(at + 1))) >= plan::AT_ONCE {
                continue;
            }
            self.run(row, |this, row, running| async move { this.record(row, running).await });
        }
        Ok(())
    }

    /// Does `work` for recording `row` on a task of its own, among those
    /// running until it's done.
    fn run<F: Future<Output = ()> + Send + 'static>(
        self: &Arc<Self>,
        row: RecordingRow,
        work: impl FnOnce(Arc<Self>, RecordingRow, Running) -> F,
    ) {
        // Gone from those running however the task ends, a panic too.
        struct Ran(Arc<LiveTv>, i64);
        impl Drop for Ran {
            fn drop(&mut self) {
                self.0.recorder.running.lock().remove(&self.1);
                self.0.recordings_changed();
            }
        }
        let running = Running::new(row.channel_id, (row.start, row.stop));
        self.recorder.running.lock().insert(row.id, running.clone());
        let ran = Ran(self.clone(), row.id);
        let work = work(self.clone(), row, running);
        self.recorder.tasks.spawn(async move {
            let _ran = ran;
            work.await;
        });
    }

    /// An administrator stopped channel `channel_id`, or every channel of
    /// source `source_id`: the recordings of it, or holding its tuner, or
    /// that held it last and wait to hold it again, stop.
    pub fn stop_recordings_of(&self, channel_id: Option<i64>, source_id: Option<i64>) {
        let ids: Vec<i64> = self
            .recorder
            .running
            .lock()
            .iter()
            .filter(|(_, r)| {
                let held = *r.held.lock();
                channel_id.is_some_and(|c| r.channel_id == Some(c) || held.is_some_and(|(h, _)| h == c))
                    || source_id.is_some_and(|s| held.is_some_and(|(_, hs)| hs == s))
            })
            .map(|(id, _)| *id)
            .collect();
        for id in ids {
            self.stop_recording(id, reason::STOPPED);
        }
    }

    /// Stops recording `id` if it is recording: `why` is said of it.
    pub fn stop_recording(&self, id: i64, why: &'static str) -> bool {
        let running = self.recorder.running.lock().get(&id).cloned();
        match running {
            Some(r) => {
                *r.why.lock() = Some(why);
                r.stop.cancel();
                true
            }
            None => false,
        }
    }

    /// Stops recording `id`, under way with nothing recording it now (the
    /// server restarted, or as many record as may): it doesn't go on, and
    /// what was written is kept.
    async fn stop_waiting(&self, id: i64) -> Result<(), AppError> {
        sqlx::query("UPDATE live_recordings SET reason = ? WHERE id = ? AND state = 'recording'")
            .bind(reason::STOPPED)
            .bind(id)
            .execute(&self.db.write)
            .await
            .map_err(internal)?;
        // Its task may have begun meanwhile.
        self.stop_recording(id, reason::STOPPED);
        self.recordings_changed();
        Ok(())
    }

    async fn set_state(&self, id: i64, state: &str, reason: Option<&str>) {
        let result = sqlx::query("UPDATE live_recordings SET state = ?, reason = ?, ended_at = ? WHERE id = ?")
            .bind(state)
            .bind(reason)
            .bind(now())
            .bind(id)
            .execute(&self.db.write)
            .await;
        if let Err(err) = result {
            tracing::warn!(recording = id, "a recording's state wasn't saved: {err}");
        }
        self.tell_owners(&[id]).await;
    }

    async fn fail(&self, row: &RecordingRow, why: &str) {
        tracing::info!(recording = row.id, "a recording failed: {why}");
        self.set_state(row.id, "failed", Some(why)).await;
    }

    /// The channel and its copies, with their sources, as watching tunes them.
    async fn tunes_of(&self, id: i64) -> Result<Vec<(ChannelRow, SourceOf)>, AppError> {
        let row = self.channel_row(id).await?;
        // Hidden since it was scheduled: nobody may watch it, nor record it.
        if row.hidden {
            return Err(AppError::not_found(format!("channel {id} is hidden")));
        }
        let twins = self.twins(&row).await?;
        let mut out = Vec::with_capacity(1 + twins.len());
        for channel in std::iter::once(row).chain(twins) {
            match self.source_of(&channel).await {
                Ok(source) => out.push((channel, source)),
                Err(AppError::NotFound(_)) if !out.is_empty() => continue,
                Err(err) => return Err(err),
            }
        }
        Ok(out)
    }

    /// The owner whose rights the recording takes a connection with: an
    /// administrator among them, else the first to ask for it. Only those
    /// who may record now count: taking it away (or disabling the account)
    /// stops what they scheduled from holding a tuner.
    async fn taker(&self, id: i64) -> Option<(i64, String, bool)> {
        let owners = self.owners(id).await.ok()?;
        let mut first = None;
        for o in owners.iter().filter(|o| !o.canceled) {
            let Some(user) = AuthUser::load(&self.db, o.user_id).await.ok().flatten() else { continue };
            if !self.may_record(&user).await {
                continue;
            }
            let admin = user.is_admin;
            if admin {
                return Some((user.id, user.username, true));
            }
            first.get_or_insert((user.id, user.username, false));
        }
        first
    }

    /// The folder recording `row` was written in, once it began.
    fn root_dir(&self, row: &RecordingRow) -> Option<PathBuf> {
        row.root.as_deref().map(|root| kept_at(&self.recorder.data_dir, root))
    }

    /// Recording `row`'s file, once it was given its name.
    fn file_of(&self, row: &RecordingRow) -> Option<PathBuf> {
        let path = row.path.as_deref()?;
        Some(kept_at(&self.root_dir(row).unwrap_or_else(|| self.recorder.data_dir.clone()), path))
    }

    /// Where recording `row` is written: the folder it began in, once it
    /// began, else the recordings folder as the settings say now.
    fn root_for(&self, row: &RecordingRow) -> PathBuf {
        self.root_dir(row).unwrap_or_else(|| self.recordings_dir())
    }

    /// Whether the disk of `root` is the data folder's, where Automatic
    /// leaves the database room.
    async fn on_data_disk(&self, root: &Path) -> bool {
        let (root, data) = (root.to_path_buf(), self.recorder.data_dir.clone());
        crate::util::blocking(move || Ok::<_, anyhow::Error>(paths::same_disk(&root, &data))).await.unwrap_or(false)
    }

    /// Whether a recording below `root` may write `ahead` bytes more: the
    /// disk keeps the free space the settings ask for, and recordings stay
    /// within the most they may take (Automatic: as much as there is, but
    /// half of it on the data folder's disk, which the database needs too,
    /// where only the recordings on that disk count).
    /// Recordings are deleted to make room when the settings say so: a few,
    /// then the space is looked at again, and no more than what was missing
    /// at first, as a disk with snapshots frees nothing. A disk
    /// whose free space can't be read is written on (within the most
    /// recordings take): one that fills says so, and what was recorded is
    /// kept.
    async fn room(&self, root: &Path, ahead: u64, recording: i64) -> Result<(), &'static str> {
        let settings = self.settings();
        let data_disk = settings.recordings_max_gb == 0 && self.on_data_disk(root).await;
        // What may still be deleted: what was missing at first.
        let mut left: Option<u64> = None;
        loop {
            let space = {
                let root = root.to_path_buf();
                crate::util::blocking(move || Ok::<_, anyhow::Error>(paths::disk_space(&root)?)).await
            };
            let (free, total) = match space {
                Ok((free, total)) => (Some(free), (total > 0).then_some(total)),
                Err(err) => {
                    tracing::debug!("the free space of a recordings folder can't be read: {err:#}");
                    (None, None)
                }
            };
            let min_free = settings.min_free_bytes(total);
            let used = if data_disk { self.used_on_disk(root).await } else { self.used_bytes().await };
            let max = match (settings.recordings_max_gb, free) {
                (0, Some(free)) if data_disk => auto_max_on_data_disk(free, used),
                (gb, _) => u64::from(gb) * GB,
            };
            let short_free = free.map_or(0, |free| (min_free + ahead).saturating_sub(free));
            let short_max = if max > 0 { (used + ahead).saturating_sub(max) } else { 0 };
            if short_free == 0 && short_max == 0 {
                return Ok(());
            }
            let why = if short_free > 0 { reason::DISK_FULL } else { reason::OVER_LIMIT };
            let may = left.unwrap_or(short_free.max(short_max));
            if !settings.recordings_make_room || may == 0 {
                return Err(why);
            }
            let made = self.make_room(root, short_free.min(may), short_max.min(may), data_disk, recording).await;
            if made == 0 {
                return Err(why);
            }
            left = Some(may.saturating_sub(made));
        }
    }

    /// The bytes recordings take: those done, and those recording.
    async fn used_bytes(&self) -> u64 {
        sqlx::query_scalar::<_, i64>(
            "SELECT COALESCE(SUM(COALESCE(file_size, bytes)), 0) FROM live_recordings \
             WHERE state IN ('done', 'recording') OR (state = 'failed' AND reason = 'not_moved')",
        )
        .fetch_one(&self.db.read)
        .await
        .map_or(0, |b| u64::try_from(b).unwrap_or(0))
    }

    /// The bytes recordings take on the disk of `root`.
    async fn used_on_disk(&self, root: &Path) -> u64 {
        let folders: Vec<(Option<String>, i64)> = sqlx::query_as(
            "SELECT root, COALESCE(SUM(COALESCE(file_size, bytes)), 0) FROM live_recordings \
             WHERE state IN ('done', 'recording') OR (state = 'failed' AND reason = 'not_moved') GROUP BY root",
        )
        .fetch_all(&self.db.read)
        .await
        .unwrap_or_default();
        let (root, data) = (root.to_path_buf(), self.recorder.data_dir.clone());
        crate::util::blocking(move || {
            Ok::<_, anyhow::Error>(
                folders
                    .into_iter()
                    .filter(|(of, _)| {
                        let of = of.as_deref().map_or_else(|| data.clone(), |of| kept_at(&data, of));
                        paths::same_disk(&of, &root)
                    })
                    .map(|(_, bytes)| u64::try_from(bytes).unwrap_or(0))
                    .sum(),
            )
        })
        .await
        .unwrap_or(0)
    }

    /// Deletes recordings done that nobody keeps nor plays, a few at a time:
    /// first those everyone who asked for them has watched, then the
    /// oldest; `free` bytes on the disk of `root` (only those there free
    /// any), and `under_max` bytes anywhere, or on that disk alone when
    /// `here_only`. The bytes deleted.
    async fn make_room(&self, root: &Path, free: u64, under_max: u64, here_only: bool, recording: i64) -> u64 {
        let (mut free, mut under_max) = (free, under_max);
        let (mut deleted, mut made) = (0, 0_u64);
        // Oldest first, a page at a time: those on another disk, played or
        // that can't be deleted are passed over, and the next page looked at.
        for watched_first in [true, false] {
            let mut after = (i64::MIN, i64::MIN);
            for _ in 0..ROOM_PAGES {
                if (free == 0 && under_max == 0) || deleted >= ROOM_AT_ONCE {
                    break;
                }
                let watched = if watched_first { WATCHED_BY_ALL } else { "1" };
                let sql = format!(
                    "SELECT * FROM live_recordings r WHERE state = 'done' AND path IS NOT NULL AND NOT EXISTS \
                 (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id AND o.keep AND NOT o.canceled) \
                 AND {watched} AND (COALESCE(ended_at, stop), id) > (?, ?) \
                 ORDER BY COALESCE(ended_at, stop), id LIMIT 100"
                );
                let candidates: Vec<RecordingRow> = match sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
                    .bind(after.0)
                    .bind(after.1)
                    .fetch_all(&self.db.read)
                    .await
                {
                    Ok(rows) => rows,
                    Err(err) => {
                        tracing::warn!("recordings to make room with weren't read: {err}");
                        return made;
                    }
                };
                let Some(last) = candidates.last() else { break };
                after = (last.ended_at.unwrap_or(last.stop), last.id);
                for row in candidates {
                    if (free == 0 && under_max == 0) || deleted >= ROOM_AT_ONCE {
                        break;
                    }
                    // On the disk written on: its file's, or its folder's.
                    let here = {
                        let root = root.to_path_buf();
                        let of = self.file_of(&row).or_else(|| self.root_dir(&row));
                        crate::util::blocking(move || {
                            Ok::<_, anyhow::Error>(of.is_some_and(|of| paths::same_disk(&of, &root)))
                        })
                        .await
                        .unwrap_or(false)
                    };
                    // Elsewhere, it frees nothing on this disk.
                    if (under_max == 0 || here_only) && !here {
                        continue;
                    }
                    let size = u64::try_from(row.file_size.unwrap_or(row.bytes)).unwrap_or(0);
                    match self.delete_file_of(&row, reason::MADE_ROOM, false).await {
                        Ok(true) => {
                            tracing::info!(
                                recording = row.id,
                                for_recording = recording,
                                "a recording was deleted to make room"
                            );
                            deleted += 1;
                            made = made.saturating_add(size.max(1));
                            under_max = under_max.saturating_sub(size);
                            if here {
                                free = free.saturating_sub(size);
                            }
                        }
                        Ok(false) => {}
                        Err(err) => {
                            tracing::warn!(recording = row.id, "a recording wasn't deleted to make room: {err:#}")
                        }
                    }
                }
            }
        }
        made
    }

    /// The media file ids played now.
    fn played_files(&self) -> HashSet<i64> {
        self.recorder.sessions.active().iter().map(|s| s.file_id).collect()
    }

    /// Deletes recording `row`'s file and its item, and marks it deleted
    /// for `why`: `Ok(false)` when it is played now, or someone keeps it
    /// (since the list it was found in was read), unless `asked` for by
    /// those it is for. Only Pley's own
    /// recording is deleted: below the folder it was written in, the same
    /// size, with the same fingerprint. A file not there, or not that one,
    /// isn't deleted, and the recording is forgotten as missing; one whose
    /// disk is away is an error, as it may still be there.
    async fn delete_file_of(&self, row: &RecordingRow, why: &str, asked: bool) -> anyhow::Result<bool> {
        let Some(file) = self.file_of(row) else { return Ok(false) };
        if !asked && (self.is_played(row).await || self.is_kept(row.id).await?) {
            return Ok(false);
        }
        if let Some(item_id) = row.item_id {
            for id in self.files_of(item_id).await? {
                self.recorder.trickplay.leave(id);
            }
        }
        let roots: Vec<PathBuf> = self.root_dir(row).into_iter().collect();
        let (size, print) = (row.file_size, row.file_print.clone());
        let removed = crate::util::blocking(move || {
            let removed = once_let_go(|| remove_own_file(&file, &roots, size, print.as_deref()))?;
            if removed == Removed::NotOurs
                && file_seen(&file, roots.first().map(PathBuf::as_path), None) == Seen::Unknown
            {
                anyhow::bail!("its folder can't be read");
            }
            Ok(removed)
        })
        .await?;
        let state = match removed {
            Removed::Deleted => "deleted",
            Removed::NotOurs => "missing",
        };
        // Missing too: a look over the files may have found it gone first.
        // It ended now: remembered from when it was deleted.
        sqlx::query(
            "UPDATE live_recordings SET state = ?1, reason = ?2, \
             ended_at = CASE WHEN ?1 = 'deleted' THEN ?3 ELSE ended_at END \
             WHERE id = ?4 AND state IN ('done', 'missing')",
        )
        .bind(state)
        .bind(if state == "deleted" { Some(why) } else { None })
        .bind(now())
        .bind(row.id)
        .execute(&self.db.write)
        .await?;
        // Its item goes with its file: watched, progress and previews too.
        if removed == Removed::Deleted
            && let Some(item_id) = row.item_id
        {
            self.drop_item(row.id, item_id).await?;
        }
        self.tell_owners(&[row.id]).await;
        self.tell_sharers().await;
        Ok(removed == Removed::Deleted)
    }

    /// Whether anyone who wants recording `id` keeps it.
    async fn is_kept(&self, id: i64) -> sqlx::Result<bool> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM live_recording_owners WHERE recording_id = ? AND keep AND NOT canceled)",
        )
        .bind(id)
        .fetch_one(&self.db.read)
        .await
    }

    /// Whether recording `row` is played now.
    async fn is_played(&self, row: &RecordingRow) -> bool {
        let Some(item_id) = row.item_id else { return false };
        let files = self.files_of(item_id).await.unwrap_or_default();
        let played = self.played_files();
        files.iter().any(|id| played.contains(id))
    }

    /// The files of item `item_id`: a recording has one.
    async fn files_of(&self, item_id: i64) -> sqlx::Result<Vec<i64>> {
        sqlx::query_scalar("SELECT id FROM media_files WHERE item_id = ?").bind(item_id).fetch_all(&self.db.read).await
    }

    /// Recording `id`'s item `item_id`, which is the recordings library's, goes.
    async fn drop_item(&self, id: i64, item_id: i64) -> sqlx::Result<()> {
        sqlx::query(
            "DELETE FROM items WHERE id = ? AND library_id IN (SELECT id FROM libraries WHERE kind = 'recordings')",
        )
        .bind(item_id)
        .execute(&self.db.write)
        .await?;
        sqlx::query("UPDATE live_recordings SET item_id = NULL WHERE id = ?").bind(id).execute(&self.db.write).await?;
        Ok(())
    }

    /// Deletes the recordings done that everyone who asked for them let go
    /// of, and those past the latest a series keeps for whoever records it
    /// (let go of for them): a few at a time, those played passed over.
    /// One nobody asked for any more (their accounts deleted) stays, the
    /// administrators', as long as recordings are kept.
    async fn let_go_of(&self) -> Result<(), AppError> {
        // Past their series' latest: each owner whose series keeps fewer lets go.
        let rules: Vec<(i64, i64)> =
            sqlx::query_as("SELECT id, keep_latest FROM live_recording_rules WHERE keep_latest IS NOT NULL")
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?;
        for (rule_id, latest) in rules {
            let past: Vec<i64> = sqlx::query_scalar(
                "SELECT r.id FROM live_recordings r JOIN live_recording_owners o ON o.recording_id = r.id \
                 WHERE o.rule_id = ? AND NOT o.canceled AND NOT o.keep AND r.state = 'done' \
                 ORDER BY r.start DESC, r.id DESC LIMIT -1 OFFSET ?",
            )
            .bind(rule_id)
            .bind(latest.max(0))
            .fetch_all(&self.db.read)
            .await
            .map_err(internal)?;
            for id in past {
                // Watched now, by them or another: let go of once it's over.
                let Some(row) = self.recording_row(id).await.map_err(internal)? else { continue };
                if self.is_played(&row).await {
                    continue;
                }
                // Unless they keep it since.
                let let_go = sqlx::query(
                    "UPDATE live_recording_owners SET canceled = 1 WHERE recording_id = ? AND rule_id = ? AND NOT keep",
                )
                .bind(id)
                .bind(rule_id)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
                if let_go.rows_affected() > 0 {
                    self.recorder.series_let_go.lock().insert(id);
                }
            }
        }
        // Twenty at a time; those that can't go now (played, a share away)
        // are passed over, so they never hold up the rest.
        let (mut deleted, mut after) = (0, 0_i64);
        for _ in 0..ROOM_PAGES {
            let gone: Vec<RecordingRow> = sqlx::query_as(
                "SELECT * FROM live_recordings r WHERE state = 'done' AND id > ? \
                 AND EXISTS (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id) \
                 AND NOT EXISTS (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id AND NOT o.canceled) \
                 ORDER BY id LIMIT 100",
            )
            .bind(after)
            .fetch_all(&self.db.read)
            .await
            .map_err(internal)?;
            let Some(last) = gone.last() else { break };
            after = last.id;
            for row in gone {
                if deleted >= 20 {
                    return Ok(());
                }
                let series = self.recorder.series_let_go.lock().contains(&row.id);
                let why = if series { reason::SERIES_KEPT } else { reason::REMOVED };
                match self.delete_file_of(&row, why, false).await {
                    Ok(true) => {
                        tracing::info!(recording = row.id, "a recording everyone let go of was deleted");
                        self.recorder.series_let_go.lock().remove(&row.id);
                        deleted += 1;
                    }
                    Ok(false) => {}
                    Err(err) => tracing::warn!(recording = row.id, "a recording let go of wasn't deleted: {err:#}"),
                }
            }
        }
        Ok(())
    }

    /// Looks the recordings' files over: those done whose file is gone are
    /// missing, and back when it is; those done without their item (the
    /// transcoder away when they were done) get it; those past the days
    /// kept, those everyone let go of and those past what their series
    /// keeps are deleted; files left in work folders are given their name,
    /// or go.
    async fn sweep(&self) -> Result<(), AppError> {
        // Done or missing: is the file there? Only said when its folder
        // can be read: a disk away doesn't make recordings missing.
        let rows: Vec<RecordingRow> =
            sqlx::query_as("SELECT * FROM live_recordings WHERE state IN ('done', 'missing') AND path IS NOT NULL")
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?;
        // The transcoder starts as the server does: a file it hasn't read yet
        // would stay unread until the next look.
        if !rows.is_empty() {
            self.recorder.transcoder.wait_ready(TRANSCODER_WAIT).await;
        }
        let mut changed = Vec::new();
        for row in &rows {
            let (Some(path), Some(root)) = (self.file_of(row), self.root_dir(row)) else { continue };
            let size = row.file_size.and_then(|s| u64::try_from(s).ok());
            let seen = {
                let path = path.clone();
                crate::util::blocking(move || Ok::<_, anyhow::Error>(file_seen(&path, Some(&root), size))).await
            };
            let seen = seen.unwrap_or(Seen::Unknown);
            // There, and done: its item, made or where the file is now (the
            // data folder moved).
            if seen == Seen::There
                && let Err(err) = self.ensure_item(row, &path).await
            {
                tracing::debug!(recording = row.id, "a recording's item wasn't made yet: {err:#}");
            }
            let next = match (seen, row.state()) {
                (Seen::Gone, State::Done) => "missing",
                (Seen::There, State::Missing) => "done",
                _ => continue,
            };
            // One deleted meanwhile stays deleted.
            sqlx::query("UPDATE live_recordings SET state = ? WHERE id = ? AND state = ?")
                .bind(next)
                .bind(row.id)
                .bind(&row.state)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
            changed.push(row.id);
        }
        self.let_go_of().await?;
        // Past the days kept: deleted, unless kept or played; twenty at a
        // time, so a clock set far ahead takes hours to, not one sweep. Those
        // that can't be deleted now (open elsewhere, a share away) are passed
        // over, so they never hold up the rest.
        let settings = self.settings();
        if settings.recording_enabled && settings.recordings_keep_days > 0 {
            let before = now() - i64::from(settings.recordings_keep_days) * 86_400;
            let (mut deleted, mut after) = (0, (i64::MIN, 0_i64));
            'pages: for _ in 0..ROOM_PAGES {
                let old: Vec<RecordingRow> = sqlx::query_as(
                    "SELECT * FROM live_recordings r WHERE state = 'done' AND COALESCE(ended_at, stop) < ? \
                     AND (COALESCE(ended_at, stop), id) > (?, ?) AND NOT EXISTS \
                     (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id AND o.keep AND NOT o.canceled) \
                     ORDER BY COALESCE(ended_at, stop), id LIMIT 100",
                )
                .bind(before)
                .bind(after.0)
                .bind(after.1)
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?;
                let Some(last) = old.last() else { break };
                after = (last.ended_at.unwrap_or(last.stop), last.id);
                for row in old {
                    match self.delete_file_of(&row, reason::EXPIRED, false).await {
                        Ok(true) => {
                            tracing::info!(recording = row.id, "a recording was deleted past the days kept");
                            deleted += 1;
                            if deleted >= 20 {
                                break 'pages;
                            }
                        }
                        Ok(false) => {}
                        // Open elsewhere (Windows): tried again next time.
                        Err(err) => tracing::warn!(recording = row.id, "an old recording wasn't deleted: {err:#}"),
                    }
                }
            }
        }
        // Files left in work folders.
        let roots: HashSet<String> =
            sqlx::query_scalar::<_, String>("SELECT DISTINCT root FROM live_recordings WHERE root IS NOT NULL")
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?
                .into_iter()
                .collect();
        for root in roots {
            let root = kept_at(&self.recorder.data_dir, &root);
            let listed = {
                let root = root.clone();
                crate::util::blocking(move || Ok::<_, anyhow::Error>(work_files(&root))).await.unwrap_or_default()
            };
            for (id, token, path, age) in listed {
                let row = self.recording_row(id).await.map_err(internal)?;
                // Only a work file of this server's own recording, named as
                // it was when it started: another server's (one folder for
                // two), or one of an id given again, is left alone.
                let Some(r) = row.filter(|r| r.work_name == token) else { continue };
                match r.state() {
                    // Under way, or to come.
                    State::Scheduled | State::Recording => {}
                    // Recorded but not put into its library, or cut short
                    // with no time to: put there now, and tried again each
                    // time until it is, as the only copy of the recording.
                    State::Failed if self.root_dir(&r).as_deref() == Some(root.as_path()) => {
                        if self.recorder.salvaged.lock().insert(id) {
                            tracing::info!(recording = id, "a recording left in its work folder is given its name");
                        }
                        // One recorded that couldn't be moved ended as it
                        // did then; another was cut short.
                        let why = if r.reason.as_deref() == Some(reason::NOT_MOVED) {
                            r.cut_reason.as_deref().and_then(reason::cut_short)
                        } else {
                            Some(reason::INTERRUPTED)
                        };
                        self.finish(&r, Outcome { why, ..Outcome::default() }).await;
                    }
                    _ if age >= ORPHAN_AFTER => {
                        // Looked at again just before: the same work folder,
                        // and a file of its own there.
                        let (root, path) = (root.clone(), path.clone());
                        let removed = crate::util::blocking(move || {
                            let again =
                                paths::work_folder(&root)?.and_then(|dir| paths::work_file(&dir, id, token.as_deref()));
                            if again.as_deref() != Some(path.as_path()) {
                                return Ok::<_, anyhow::Error>(false);
                            }
                            std::fs::remove_file(&path)?;
                            Ok(true)
                        })
                        .await;
                        if matches!(removed, Ok(true)) {
                            tracing::info!(recording = id, "a file no recording has was deleted from a work folder");
                        }
                    }
                    _ => {}
                }
            }
        }
        // Moved as the server stopped, when they were tried again: in their
        // folder, their work file gone.
        let moved: Vec<RecordingRow> = sqlx::query_as(
            "SELECT * FROM live_recordings WHERE state = 'failed' AND reason = 'not_moved' AND path IS NOT NULL",
        )
        .fetch_all(&self.db.read)
        .await
        .map_err(internal)?;
        for row in moved {
            let (Some(path), Some(root)) = (self.file_of(&row), self.root_dir(&row)) else { continue };
            let size = row.file_size.and_then(|s| u64::try_from(s).ok());
            let seen = crate::util::blocking(move || Ok::<_, anyhow::Error>(file_seen(&path, Some(&root), size))).await;
            if size.is_some() && matches!(seen, Ok(Seen::There)) {
                let why = row.cut_reason.as_deref().and_then(reason::cut_short);
                self.finish(&row, Outcome { why, ..Outcome::default() }).await;
            }
        }
        if !changed.is_empty() {
            self.tell_owners(&changed).await;
            self.tell_sharers().await;
        }
        Ok(())
    }

    /// Whether the disk of `root` has room for a recording to start.
    async fn space_left(&self, root: PathBuf, recording: i64) -> Result<(), &'static str> {
        self.room(&root, ROOM_AHEAD * RATE_GUESS, recording).await
    }

    /// Records `row` from its start to its stop, then finishes it.
    async fn record(self: &Arc<Self>, mut row: RecordingRow, running: Running) {
        let stopping = self.recorder.stopping.lock().clone();
        let id = row.id;
        // Until its start, as its row says then: the guide may move it, or
        // another's padding start it sooner, while this waits.
        loop {
            let wait = Duration::from_secs(u64::try_from(row.window().0 - now()).unwrap_or(0));
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                () = running.stop.cancelled() => {
                    // Canceled before it started: its owners' doing, nothing to finish.
                    return;
                }
                () = stopping.cancelled() => return,
            }
            match self.recording_row(id).await {
                Ok(Some(now_row)) => row = now_row,
                _ => return,
            }
            // Canceled, or in conflict now: the recorder starts it again if it fits later.
            let waiting = row.state() == State::Scheduled && row.conflict;
            if !matches!(row.state(), State::Scheduled | State::Recording) || waiting {
                return;
            }
            if row.window().0 <= now() {
                break;
            }
        }
        let from = row.window().0;
        // Recording already when the server stopped: what was written is
        // there, and is finished rather than lost if it can't go on.
        let resumed = row.state() == State::Recording;
        let cut_short = |why: &'static str| Outcome { gap: true, why: Some(why), ..Outcome::default() };
        // Nobody who may record wants it any more.
        if self.taker(id).await.is_none() {
            return if resumed {
                self.finish(&row, cut_short(reason::STOPPED)).await
            } else {
                self.fail(&row, reason::STOPPED).await
            };
        }
        // Stopped as it was given its name: finished, not begun again.
        if resumed && row.path.is_some() {
            return self.finish(&row, Outcome { gap: true, ..Outcome::default() }).await;
        }
        let root = self.root_for(&row);
        // Pley's own folder is made when it isn't there (its data folder is);
        // one chosen, in the settings or as the server starts, never is,
        // lest what's below a disk away be written in its place.
        if root == self.recorder.own_dir && self.own_in_data_dir() && self.recorder.data_dir.is_dir() {
            let own = root.clone();
            if let Err(err) =
                crate::util::blocking(move || Ok::<_, anyhow::Error>(std::fs::create_dir_all(&own)?)).await
            {
                tracing::warn!(recording = id, "the recordings folder can't be made: {err:#}");
            }
        }
        if !tokio::fs::metadata(&root).await.is_ok_and(|m| m.is_dir()) {
            tracing::warn!(recording = id, "a recording's folder isn't there");
            return if resumed {
                self.finish(&row, cut_short(reason::NO_FOLDER)).await
            } else {
                self.fail(&row, reason::NO_FOLDER).await
            };
        }
        if let Err(why) = self.space_left(root.clone(), id).await {
            return if resumed { self.finish(&row, cut_short(why)).await } else { self.fail(&row, why).await };
        }
        // Its work file's own name: begun again with a new one, as another
        // server's recording of the same id may write in the same folder.
        let token = if resumed { row.work_name.clone() } else { Some(paths::new_token()) };
        let opened = {
            let (root, token) = (root.clone(), token.clone());
            crate::util::blocking(move || {
                let (path, file) = paths::open_temp(&root, id, token.as_deref(), resumed)?;
                let mut last = None;
                if resumed && let Ok((at, end)) = timeline::last_of(&path) {
                    use std::io::Seek;
                    last = at;
                    file.set_len(end)?;
                    (&file).seek(std::io::SeekFrom::End(0))?;
                }
                Ok::<_, anyhow::Error>((file, last))
            })
            .await
        };
        let (file, last) = match opened {
            Ok(opened) => opened,
            Err(err) => {
                tracing::warn!(recording = id, "a recording's file can't be made: {err:#}");
                return if resumed {
                    self.finish(&row, cut_short(reason::WRITE_FAILED)).await
                } else {
                    self.fail(&row, reason::WRITE_FAILED).await
                };
            }
        };
        // Due before the server started (not asked for once on): what it
        // records comes after a gap.
        let late = row.started_at.is_none() && row.created_at <= from && now() > from + LATE;
        // Kept relative to the data folder when it's in it, so it moves with it.
        let kept_root = kept_path(&root, &self.recorder.data_dir);
        let started = sqlx::query(
            "UPDATE live_recordings SET state = 'recording', conflict = 0, root = ?, work_name = ?, \
             started_at = COALESCE(started_at, ?) WHERE id = ? AND state IN ('scheduled', 'recording')",
        )
        .bind(&kept_root)
        .bind(&token)
        .bind(now())
        .bind(id)
        .execute(&self.db.write)
        .await;
        if !matches!(started, Ok(done) if done.rows_affected() == 1) {
            // Canceled in the meantime.
            drop(file);
            let temp = paths::temp_of(&root, id, token.as_deref());
            if tokio::fs::symlink_metadata(&temp).await.is_ok_and(|m| m.is_file() && m.len() == 0) {
                let _ = tokio::fs::remove_file(&temp).await;
            }
            return;
        }
        row.root = Some(kept_root);
        row.work_name = token;
        self.tell_owners(&[id]).await;
        tracing::info!(recording = id, channel = ?row.channel_id, "recording started{}", if resumed { " again" } else { "" });

        let writer = Writer::new(file, Timeline::new(last));
        let mut outcome = Outcome { gap: resumed || late, ..Outcome::default() };
        let mut until = row.window().1;
        let ended = tokio::time::sleep(Duration::from_secs(u64::try_from(until - now()).unwrap_or(0)));
        tokio::pin!(ended);
        let mut space_checked = Instant::now();
        // What the file held before (a recording resumed): not this run's.
        let mut written_before = writer.written();
        let mut after = None;
        // Channels that gave nothing when it held them: their copies first.
        let mut silent: Vec<i64> = Vec::new();
        let mut had_tuner = false;
        let began = now();
        'recording: loop {
            // What it held gave nothing, and a copy of it wasn't tried yet.
            let mut copy_left = false;
            let tunes = match row.channel_id {
                Some(channel) => self.tunes_of(channel).await,
                None => Err(AppError::not_found("the channel is gone")),
            };
            let held = match &tunes {
                Ok(tunes) => {
                    let mut tune: Vec<Tune<'_>> = tunes
                        .iter()
                        .map(|(channel, source)| Tune {
                            channel,
                            source_name: source.name.clone(),
                            max_connections: source.max_connections,
                            user_agent: source.user_agent.clone(),
                            device: source.device,
                        })
                        .collect();
                    // The channel the plan placed it on first: what records
                    // is what the plan fitted.
                    if let Some(at) = row.tune_channel_id.and_then(|c| tune.iter().position(|t| t.channel.id == c)) {
                        let first = tune.remove(at);
                        tune.insert(0, first);
                    }
                    if tune.iter().all(|t| silent.contains(&t.channel.id)) {
                        silent.clear();
                    }
                    tune.sort_by_key(|t| silent.contains(&t.channel.id));
                    match self.taker(id).await {
                        Some((user_id, username, admin)) => {
                            let how = RecordAs { recording_id: id, user_id, username: &username, admin, after };
                            let held = self.tuners.record(how, &tune).await.map_err(|err| (reason::NO_TUNER, err));
                            if let Ok(h) = &held
                                && let Some(t) = tune.iter().find(|t| t.channel.id == h.channel_id)
                            {
                                *running.held.lock() = Some((h.channel_id, t.channel.source_id));
                            }
                            held
                        }
                        None => Err((reason::STOPPED, AppError::not_found("nobody wants it"))),
                    }
                }
                Err(err) => Err((reason::CHANNEL_GONE, err.again())),
            };
            match held {
                Ok(mut held) => {
                    // It waited for it past its start.
                    outcome.gap |= !had_tuner && now() > began + LATE;
                    had_tuner = true;
                    after = Some(held.serial);
                    running.holding.store(true, Relaxed);
                    let mut chunks = std::mem::take(&mut held.backlog).into_iter();
                    let gaps = held.gaps.load(Relaxed);
                    let mut came = false;
                    let mut space = tokio::time::interval_at(
                        tokio::time::Instant::now() + SPACE_EVERY.saturating_sub(space_checked.elapsed()),
                        SPACE_EVERY,
                    );
                    let mut window = tokio::time::interval(WINDOW_EVERY);
                    let stop = 'held: loop {
                        let chunk = if let Some(chunk) = chunks.next() {
                            Ok(chunk)
                        } else {
                            // Stops first: a tuner stopped also closes what it sends.
                            tokio::select! {
                                biased;
                                () = held.stopped.cancelled() => {
                                    outcome.why = Some(reason::STOPPED);
                                    break 'held true;
                                }
                                () = running.stop.cancelled() => {
                                    outcome.why = running.why.lock().or(Some(reason::STOPPED));
                                    break 'held true;
                                }
                                () = stopping.cancelled() => {
                                    outcome.shutdown = true;
                                    break 'held true;
                                }
                                () = &mut ended => {
                                    // Its program made longer since its end was
                                    // last looked at.
                                    match self.recording_row(id).await {
                                        Ok(Some(now_row)) if now_row.window().1 > now() => {
                                            until = now_row.window().1;
                                            ended.as_mut().reset(
                                                tokio::time::Instant::now()
                                                    + Duration::from_secs(u64::try_from(until - now()).unwrap_or(0)),
                                            );
                                            continue;
                                        }
                                        _ => break 'held true,
                                    }
                                }
                                _ = space.tick() => {
                                    // What it writes in the next minutes, at its own rate.
                                    let written = writer.written();
                                    let rate = written.saturating_sub(written_before)
                                        / space_checked.elapsed().as_secs().max(1);
                                    written_before = written;
                                    space_checked = Instant::now();
                                    let _ = sqlx::query("UPDATE live_recordings SET bytes = ? WHERE id = ?")
                                        .bind(i64::try_from(written).unwrap_or(i64::MAX))
                                        .bind(id)
                                        .execute(&self.db.write)
                                        .await;
                                    if let Err(why) = self.room(&root, ROOM_AHEAD * rate.max(1), id).await {
                                        tracing::warn!(recording = id, why, "a recording stopped: no room for it");
                                        outcome.why = Some(why);
                                        break 'held true;
                                    }
                                    continue;
                                }
                                _ = window.tick() => {
                                    // The plan may have moved its end (its
                                    // padding given way to another's, or back):
                                    // looked at often, as the next recording
                                    // on this connection waits for it.
                                    if let Ok(Some(now_row)) = self.recording_row(id).await
                                        && now_row.window().1 != until
                                    {
                                        until = now_row.window().1;
                                        ended.as_mut().reset(
                                            tokio::time::Instant::now()
                                                + Duration::from_secs(u64::try_from(until - now()).unwrap_or(0)),
                                        );
                                    }
                                    // By the clock too: a computer that slept,
                                    // or a clock set, doesn't record on.
                                    if now() >= until {
                                        break 'held true;
                                    }
                                    continue;
                                }
                                got = held.rx.recv() => got,
                            }
                        };
                        match chunk {
                            Ok(chunk) => match writer.send(chunk) {
                                Sent::Queued => {
                                    if !came && running.refused.swap(false, Relaxed) {
                                        self.tell_owners(&[id]).await;
                                    }
                                    came = true;
                                }
                                Sent::Dropped => {
                                    if !outcome.gap {
                                        tracing::warn!(
                                            recording = id,
                                            "a recording's disk can't keep up: data was lost"
                                        );
                                    }
                                    outcome.gap = true;
                                }
                                Sent::Failed => {
                                    outcome.why = Some(reason::WRITE_FAILED);
                                    break 'held true;
                                }
                            },
                            Err(broadcast::error::RecvError::Lagged(missed)) => {
                                tracing::warn!(
                                    recording = id,
                                    "a recording fell behind its tuner: {missed} chunks of it were lost"
                                );
                                outcome.gap = true;
                            }
                            Err(broadcast::error::RecvError::Closed) if held.stopped.is_cancelled() => {
                                outcome.why = Some(reason::STOPPED);
                                break 'held true;
                            }
                            Err(broadcast::error::RecvError::Closed) => {
                                tracing::info!(recording = id, "a recording's tuner stopped: holding it again");
                                outcome.gap = true;
                                break 'held false;
                            }
                        }
                    };
                    // Its tuner had its connection again, a while after losing it.
                    outcome.gap |= held.gaps.load(Relaxed) != gaps;
                    if !came {
                        silent.push(held.channel_id);
                        copy_left = tunes.is_ok_and(|on| on.iter().any(|(channel, _)| !silent.contains(&channel.id)));
                    }
                    running.holding.store(false, Relaxed);
                    self.tuners.unhold(held.channel_id, id);
                    if stop {
                        break 'recording;
                    }
                    if !came && !running.refused.swap(true, Relaxed) {
                        self.tell_owners(&[id]).await;
                    }
                }
                Err((why, err)) => {
                    if why == reason::STOPPED {
                        outcome.why = Some(why);
                        break 'recording;
                    }
                    // Missed while it waits, after a while or once it is late:
                    // the one before it on its connection takes a moment to end.
                    outcome.gap |= had_tuner || now() > began + LATE;
                    if !had_tuner {
                        outcome.never = Some(why);
                    }
                    tracing::info!(recording = id, "a recording has no tuner now: {err}");
                    if !running.refused.swap(true, Relaxed) {
                        self.tell_owners(&[id]).await;
                    }
                }
            }
            // Again in a while, unless its time is up or it is stopped. Its
            // end as the plan has it now: its padding may have given way.
            if let Ok(Some(now_row)) = self.recording_row(id).await
                && now_row.window().1 != until
            {
                until = now_row.window().1;
                ended.as_mut().reset(
                    tokio::time::Instant::now() + Duration::from_secs(u64::try_from(until - now()).unwrap_or(0)),
                );
            }
            let soon = copy_left || (!had_tuner && now() <= began + HANDOVER);
            tokio::select! {
                () = tokio::time::sleep(if soon { Duration::from_secs(1) } else { RETRY_EVERY }) => {}
                () = &mut ended => break,
                () = running.stop.cancelled() => {
                    outcome.why = running.why.lock().or(Some(reason::STOPPED));
                    break;
                }
                () = stopping.cancelled() => {
                    outcome.shutdown = true;
                    break;
                }
            }
        }
        match writer.close().await {
            Ok(()) => {}
            Err(err) if is_full(&err) => {
                tracing::warn!(recording = id, "a recording stopped: its disk is full ({err})");
                outcome.why = Some(reason::DISK_FULL);
            }
            Err(err) => {
                tracing::warn!(recording = id, "writing a recording failed: {err}");
                outcome.why = outcome.why.or(Some(reason::WRITE_FAILED));
            }
        }
        if outcome.shutdown {
            tracing::info!(recording = id, "recording paused as the server stops");
            return;
        }
        let row = self.recording_row(id).await.ok().flatten().unwrap_or(row);
        self.finish(&row, outcome).await;
    }

    /// Moves a recording into its library, or fails it when nothing came.
    /// One that can't be moved stays in its work folder, failed as not
    /// moved, for the sweep to try again ([`Self::sweep`]).
    async fn finish(&self, row: &RecordingRow, outcome: Outcome) {
        let id = row.id;
        // The folder it was written below, kept once it started (none: it
        // never started).
        let Some(root) = self.root_dir(row) else {
            return self.fail(row, outcome.never.unwrap_or(reason::NO_TUNER)).await;
        };
        // Only a file of its own in a work folder that is no link.
        let temp = {
            let (root, token) = (root.clone(), row.work_name.clone());
            crate::util::blocking(move || {
                Ok::<_, anyhow::Error>(
                    paths::work_folder(&root)?.and_then(|dir| paths::work_file(&dir, id, token.as_deref())),
                )
            })
            .await
        };
        // None: no file, or one that isn't its own (a link): nothing to move.
        let temp = match temp {
            Ok(temp) => temp,
            Err(err) => {
                tracing::warn!(recording = id, "a recording's work folder isn't one: {err:#}");
                return self.fail(row, reason::WRITE_FAILED).await;
            }
        };
        let bytes = match &temp {
            Some(temp) => match tokio::fs::symlink_metadata(temp).await {
                Ok(m) => {
                    if m.is_file() {
                        m.len()
                    } else {
                        0
                    }
                }
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => 0,
                // Its disk doesn't answer: the recording may be whole, so it
                // stays there and is looked at again.
                Err(err) => {
                    tracing::warn!(
                        recording = id,
                        "a recording's file can't be read, and stays in its work folder: {err}"
                    );
                    let _ = sqlx::query("UPDATE live_recordings SET cut_reason = ? WHERE id = ?")
                        .bind(outcome.cut_short())
                        .bind(id)
                        .execute(&self.db.write)
                        .await;
                    return self.fail(row, reason::NOT_MOVED).await;
                }
            },
            None => 0,
        };
        let bytes = if bytes > 0 { self.end_with_clock(row, &root).await.unwrap_or(bytes) } else { bytes };
        // Where it was being moved to when the server stopped, or the
        // database couldn't be written: there, or an empty file left there.
        let chosen = self.file_of(row);
        let at_chosen = match &chosen {
            Some(path) => tokio::fs::symlink_metadata(path).await.ok().filter(|m| m.is_file()).map(|m| m.len()),
            None => None,
        };
        if bytes == 0 {
            // Only the file it moved: the size it had, said before it moved.
            let moved = at_chosen.filter(|size| *size > 0 && i64::try_from(*size).ok() == row.file_size);
            if let (Some(path), Some(size)) = (chosen, moved) {
                tracing::info!(recording = id, "a recording moved before the server stopped is done");
                let print = {
                    let path = path.clone();
                    crate::util::blocking(move || Ok::<_, anyhow::Error>(crate::store::fingerprint(&path).ok()))
                        .await
                        .ok()
                        .flatten()
                };
                return self.done(row, &root, path, size, print, &outcome).await;
            }
            if let Some(temp) = &temp {
                let _ = tokio::fs::remove_file(temp).await;
            }
            let why = match outcome.why {
                Some(
                    why @ (reason::DISK_FULL
                    | reason::OVER_LIMIT
                    | reason::WRITE_FAILED
                    | reason::NO_FOLDER
                    | reason::STOPPED
                    | reason::RECORDING_OFF),
                ) => why,
                _ => outcome.never.unwrap_or(reason::NO_TUNER),
            };
            return self.fail(row, why).await;
        }
        let Some(temp) = temp else { return };
        // Copied whole to another disk before the server stopped, its work
        // file not yet deleted: done there, not copied again.
        if let Some(path) = &chosen
            && at_chosen == Some(bytes)
            && row.file_size == i64::try_from(bytes).ok()
        {
            tracing::info!(recording = id, "a recording copied before the server stopped is done");
            let _ = tokio::fs::remove_file(&temp).await;
            let print = {
                let path = path.clone();
                crate::util::blocking(move || Ok::<_, anyhow::Error>(crate::store::fingerprint(&path).ok()))
                    .await
                    .ok()
                    .flatten()
            };
            return self.done(row, &root, path.clone(), bytes, print, &outcome).await;
        }
        if let (Some(path), Some(0)) = (&chosen, at_chosen) {
            let _ = tokio::fs::remove_file(path).await;
        }
        let local: Option<String> =
            sqlx::query_scalar("SELECT strftime('%Y-%m-%d|%H.%M', ?, 'unixepoch', 'localtime')")
                .bind(row.start)
                .fetch_one(&self.db.read)
                .await
                .ok();
        let (date, time) = local.as_deref().and_then(|l| l.split_once('|')).unwrap_or(("0000-00-00", "00.00"));
        let film = is_film(&row.categories());
        let named = paths::Named {
            title: row.title.clone(),
            subtitle: row.subtitle.clone(),
            season: row.season,
            episode: row.episode,
            film,
            date: date.to_owned(),
            time: time.to_owned(),
        };
        let rel = paths::relative(&named);
        let placed = {
            let (temp, root) = (temp.clone(), root.clone());
            let (db, handle) = (self.db.write.clone(), tokio::runtime::Handle::current());
            crate::util::blocking(move || {
                // Its path said before it moves: a stop between finds it.
                let path = paths::place(&temp, &root, &rel, |chosen| {
                    handle
                        .block_on(
                            sqlx::query("UPDATE live_recordings SET path = ?, file_size = ? WHERE id = ?")
                                .bind(kept_path(chosen, &root))
                                .bind(i64::try_from(bytes).unwrap_or(i64::MAX))
                                .bind(id)
                                .execute(&db),
                        )
                        .map(|_| ())
                        .map_err(std::io::Error::other)
                })?;
                // What tells this file from one put in its place later.
                let print = crate::store::fingerprint(&path).ok();
                Ok::<_, anyhow::Error>((path, print))
            })
            .await
        };
        let (path, print) = match placed {
            Ok(placed) => placed,
            Err(err) => {
                tracing::warn!(
                    recording = id,
                    "a recording couldn't be given its name, and stays in its work folder: {err:#}"
                );
                // The name it was to take is free again: another recording
                // may take it, so it's no longer this one's.
                // Why it was cut short, if it was, is said once it's moved.
                let _ = sqlx::query(
                    "UPDATE live_recordings SET path = NULL, file_size = NULL, bytes = ?, cut_reason = ? WHERE id = ?",
                )
                .bind(bytes as i64)
                .bind(outcome.cut_short())
                .bind(id)
                .execute(&self.db.write)
                .await;
                return self.fail(row, reason::NOT_MOVED).await;
            }
        };
        self.done(row, &root, path, bytes, print, &outcome).await;
    }

    /// Ends the work file of recording `row`, below `root`, with its program
    /// clock ([`timeline`]) when its writer couldn't, the server killed as it
    /// recorded: its size, unless it can't be opened.
    async fn end_with_clock(&self, row: &RecordingRow, root: &Path) -> Option<u64> {
        let (id, root, token) = (row.id, root.to_owned(), row.work_name.clone());
        let size = crate::util::blocking(move || {
            use std::io::{Seek, SeekFrom, Write};
            let (path, mut file) = paths::open_temp(&root, id, token.as_deref(), true)?;
            let ended = timeline::end_of(&path).and_then(|missing| {
                let Some((end, clock)) = missing else { return Ok(()) };
                file.set_len(end)?;
                file.seek(SeekFrom::Start(end))?;
                file.write_all(&clock)?;
                file.sync_all()
            });
            if let Err(err) = ended {
                // As on a full disk: it's kept without.
                tracing::warn!(recording = id, "a recording has no clock at its end: {err}");
            }
            Ok::<_, anyhow::Error>(file.metadata()?.len())
        });
        size.await.inspect_err(|err| tracing::warn!(recording = id, "a recording's file can't be opened: {err:#}")).ok()
    }

    /// Recording `row` is done, its file at `path` below `root`: it gets
    /// its item.
    async fn done(
        &self,
        row: &RecordingRow,
        root: &Path,
        path: PathBuf,
        bytes: u64,
        print: Option<String>,
        outcome: &Outcome,
    ) {
        let id = row.id;
        let why = outcome.cut_short();
        let result = sqlx::query(
            "UPDATE live_recordings SET state = 'done', reason = ?, path = ?, bytes = ?, file_size = ?, \
             file_print = ?, ended_at = ? WHERE id = ?",
        )
        .bind(why)
        .bind(kept_path(&path, root))
        .bind(bytes as i64)
        .bind(bytes as i64)
        .bind(print)
        .bind(now())
        .bind(id)
        .execute(&self.db.write)
        .await;
        match result {
            Ok(saved) if saved.rows_affected() == 0 => {
                // Its last owner removed it as it was moved: its file goes too.
                tracing::info!(recording = id, "a recording removed as it was moved: its file is deleted");
                let _ = tokio::fs::remove_file(&path).await;
                return;
            }
            Ok(_) => {}
            Err(err) => tracing::warn!(recording = id, "a recording's state wasn't saved: {err}"),
        }
        tracing::info!(recording = id, bytes, "recording done");
        let row = self.recording_row(id).await.ok().flatten();
        // The transcoder reads it, and may be starting, as the server is.
        self.recorder.transcoder.wait_ready(TRANSCODER_WAIT).await;
        if let Some(row) = row
            && let Err(err) = self.ensure_item(&row, &path).await
        {
            // Made at the next look over the files.
            tracing::warn!(recording = id, "a recording's item wasn't made: {err:#}");
        }
        self.tell_owners(&[id]).await;
        self.tell_sharers().await;
    }

    /// Recording `row`, done, has its item in the recordings library, its
    /// file at `path` (where it is now, should the data folder have moved):
    /// read by the transcoder, named by the guide (which no metadata source
    /// changes), its seek previews asked for.
    async fn ensure_item(&self, row: &RecordingRow, path: &Path) -> anyhow::Result<()> {
        if row.state() != State::Done {
            return Ok(());
        }
        let shown = path.to_string_lossy().into_owned();
        if let Some(item_id) = row.item_id {
            // Where its file is now.
            sqlx::query("UPDATE media_files SET path = ? WHERE item_id = ? AND path <> ?")
                .bind(&shown)
                .bind(item_id)
                .bind(&shown)
                .execute(&self.db.write)
                .await?;
            self.read_again(row, item_id, &shown).await?;
            self.keep_picture(row, item_id).await;
            return Ok(());
        }
        // Not read (the transcoder away): its item is there meanwhile, and
        // its file is read at the next look over the files.
        let info = self.recorder.transcoder.probe(&shown).await.ok().map(|info| timed(info, row));
        let library_id = crate::library::recordings_library(&self.db).await?;
        let title = match row.subtitle.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(subtitle) => format!("{} – {subtitle}", row.title),
            None => row.title.clone(),
        };
        let date: Option<String> = sqlx::query_scalar("SELECT strftime('%Y-%m-%d', ?, 'unixepoch', 'localtime')")
            .bind(row.start)
            .fetch_one(&self.db.read)
            .await
            .ok();
        let video = info.as_ref().and_then(|i| i.video());
        let audio = info.as_ref().and_then(|i| i.default_audio());
        let duration = info.as_ref().and_then(|i| i.duration_ms).or(Some((row.stop - row.start) * 1000));
        let (size, mtime) = {
            let path = path.to_path_buf();
            crate::util::blocking(move || {
                let meta = std::fs::metadata(&path)?;
                let mtime = meta
                    .modified()
                    .ok()
                    .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs() as i64);
                Ok::<_, anyhow::Error>((meta.len() as i64, mtime))
            })
            .await?
        };
        let at = now();
        let mut tx = self.db.write.begin().await?;
        // Made once: a second look finds the one made.
        let item_id: i64 = sqlx::query_scalar(
            "INSERT INTO items (id, library_id, kind, key, title, sort_title, summary, genres, release_date, \
             duration_ms, added_at, updated_at, metadata_at, metadata_locked) \
             VALUES ((SELECT last + 1 FROM item_ids), ?, 'movie', ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 1) \
             ON CONFLICT (library_id, key) DO UPDATE SET updated_at = excluded.updated_at, \
             duration_ms = excluded.duration_ms RETURNING id",
        )
        .bind(library_id)
        .bind(format!("recording:{}", row.id))
        .bind(&title)
        .bind(crate::util::sort_title(&title))
        .bind(&row.description)
        .bind(row.categories.as_deref().filter(|c| c.starts_with('[')))
        .bind(date)
        .bind(duration)
        .bind(at)
        .bind(at)
        .bind(at)
        .fetch_one(&mut *tx)
        .await?;
        // One whose file was deleted by hand, its name given to this one:
        // nothing read of that file (its tracks, its previews) is this one's.
        sqlx::query("DELETE FROM media_files WHERE path = ? AND library_id = ? AND item_id <> ?")
            .bind(&shown)
            .bind(library_id)
            .bind(item_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "INSERT INTO media_files (id, item_id, library_id, path, size, mtime, container, duration_ms, bitrate, \
             width, height, video_codec, dynamic_range, audio_codec, media_info, external_subs, probed, added_at, \
             updated_at) VALUES ((SELECT last + 1 FROM file_ids), ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, '[]', ?, ?, ?) \
             ON CONFLICT (path) DO UPDATE SET item_id = excluded.item_id, library_id = excluded.library_id, \
             size = excluded.size, mtime = excluded.mtime, updated_at = excluded.updated_at, \
             container = excluded.container, duration_ms = excluded.duration_ms, bitrate = excluded.bitrate, \
             width = excluded.width, height = excluded.height, video_codec = excluded.video_codec, \
             dynamic_range = excluded.dynamic_range, audio_codec = excluded.audio_codec, \
             media_info = excluded.media_info, probed = excluded.probed",
        )
        .bind(item_id)
        .bind(library_id)
        .bind(&shown)
        .bind(size)
        .bind(mtime)
        .bind(info.as_ref().and_then(|i| i.container.clone()).unwrap_or_else(|| "mpegts".to_owned()))
        .bind(duration)
        .bind(info.as_ref().and_then(|i| i.bitrate))
        .bind(video.and_then(|v| v.width))
        .bind(video.and_then(|v| v.height))
        .bind(video.map(|v| v.codec.clone()))
        .bind(video.map(|v| v.dynamic_range().as_str()))
        .bind(audio.map(|a| a.codec.clone()))
        .bind(info.as_ref().map(serde_json::to_string).transpose()?)
        .bind(info.is_some())
        .bind(at)
        .bind(at)
        .execute(&mut *tx)
        .await?;
        sqlx::query("UPDATE live_recordings SET item_id = ? WHERE id = ?")
            .bind(item_id)
            .bind(row.id)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        if let Some(file) = crate::catalog::files_for_item(&self.db, item_id).await?.into_iter().next() {
            self.recorder.trickplay.request(&file);
        }
        self.read_keyframes(info.as_ref(), &shown);
        self.keep_picture(row, item_id).await;
        Ok(())
    }

    /// Has the transcoder read item `item_id`'s file at `path` when it
    /// wasn't, being away as the recording was done: what a player needs to
    /// choose how it plays, and its seek previews.
    async fn read_again(&self, row: &RecordingRow, item_id: i64, path: &str) -> anyhow::Result<()> {
        let unread: Option<i64> = sqlx::query_scalar("SELECT id FROM media_files WHERE item_id = ? AND probed = 0")
            .bind(item_id)
            .fetch_optional(&self.db.read)
            .await?;
        let Some(file_id) = unread.filter(|_| self.recorder.transcoder.is_available()) else { return Ok(()) };
        let info = timed(self.recorder.transcoder.probe(path).await?, row);
        let (video, audio) = (info.video(), info.default_audio());
        sqlx::query(
            "UPDATE media_files SET container = COALESCE(?, container), duration_ms = COALESCE(?, duration_ms), \
             bitrate = ?, width = ?, height = ?, video_codec = ?, dynamic_range = ?, audio_codec = ?, media_info = ?, \
             probed = 1, updated_at = ? WHERE id = ?",
        )
        .bind(&info.container)
        .bind(info.duration_ms)
        .bind(info.bitrate)
        .bind(video.and_then(|v| v.width))
        .bind(video.and_then(|v| v.height))
        .bind(video.map(|v| v.codec.clone()))
        .bind(video.map(|v| v.dynamic_range().as_str()))
        .bind(audio.map(|a| a.codec.clone()))
        .bind(serde_json::to_string(&info)?)
        .bind(now())
        .bind(file_id)
        .execute(&self.db.write)
        .await?;
        if let Some(duration) = info.duration_ms {
            sqlx::query("UPDATE items SET duration_ms = ? WHERE id = ?")
                .bind(duration)
                .bind(item_id)
                .execute(&self.db.write)
                .await?;
        }
        if let Some(file) = crate::catalog::files_for_item(&self.db, item_id).await?.into_iter().next() {
            self.recorder.trickplay.request(&file);
        }
        self.read_keyframes(Some(&info), path);
        Ok(())
    }

    /// Has the transcoder read the keyframes of the recording at `path`, for
    /// its first play to be remuxed: a title of a library has them read as
    /// its page opens, and a recording has none.
    fn read_keyframes(&self, info: Option<&MediaInfo>, path: &str) {
        if !info.is_some_and(|i| crate::library::scanner::remux_candidate(i.container.as_deref(), &i.streams)) {
            return;
        }
        let (transcoder, path) = (self.recorder.transcoder.clone(), path.to_owned());
        tokio::spawn(async move {
            if let Err(err) = transcoder.request_keyframes(&path).await {
                tracing::debug!("a recording's keyframes weren't asked for: {err}");
            }
        });
    }

    /// The guide's picture of recording `row`'s program, stored as its
    /// item's: the apps show it. Tried again at each look over the files
    /// until it's there (Live TV's pictures aren't fetched again for a
    /// while once they failed); a recording without one shows a frame of
    /// itself.
    async fn keep_picture(&self, row: &RecordingRow, item_id: i64) {
        let Some(url) = row.image.as_deref() else {
            return;
        };
        let has: Option<Option<String>> = sqlx::query_scalar("SELECT thumb FROM items WHERE id = ?")
            .bind(item_id)
            .fetch_optional(&self.db.read)
            .await
            .ok()
            .flatten();
        if !matches!(has, Some(None)) {
            return;
        }
        let kept = async {
            let path = self.picture(url, false).await.map_err(|e| anyhow::anyhow!("{e}"))?;
            let bytes = tokio::fs::read(&path).await?;
            let ext = crate::store::picture_ext(&bytes).ok_or_else(|| anyhow::anyhow!("not a picture"))?;
            let reference = self.recorder.store.put(&bytes, ext).await?;
            sqlx::query("UPDATE items SET thumb = ? WHERE id = ? AND thumb IS NULL")
                .bind(&reference)
                .bind(item_id)
                .execute(&self.db.write)
                .await?;
            anyhow::Ok(())
        };
        if let Err(err) = kept.await {
            tracing::debug!(recording = row.id, "a recording's picture wasn't kept: {err:#}");
        }
    }
}

/// What of others' recordings someone sees ([`LiveTv::sharing`]).
#[derive(Debug, Default, Clone, Copy)]
struct Sharing {
    /// Everyone's, to come and done: an administrator.
    admin: bool,
    /// Those done that anyone asked for.
    all: bool,
    /// Those done that someone in Home asked for.
    home: bool,
}

/// SQL: recording `r` is seen by a user, its own (owned) or shared: binds
/// [`Sharing::admin`], the user's id, [`Sharing::all`] and
/// [`Sharing::home`]. One nobody owns any more (accounts deleted) is the
/// administrators' alone.
const SEEN: &str = "(? OR EXISTS (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id \
    AND NOT o.canceled AND o.user_id = ?) \
    OR (r.state = 'done' AND ((? AND EXISTS (SELECT 1 FROM live_recording_owners o \
        WHERE o.recording_id = r.id AND NOT o.canceled)) \
    OR (? AND EXISTS (SELECT 1 FROM live_recording_owners o JOIN users u ON u.id = o.user_id \
        WHERE o.recording_id = r.id AND NOT o.canceled AND u.home)))))";

/// SQL: recording `r` is worth listing. One someone deleted isn't news to
/// them: it's kept only so that its series doesn't record it again.
const NEWS: &str = "NOT (r.state = 'deleted' AND r.reason = 'removed')";

/// `path` as kept in the database: relative to `base` when it's in it, so it
/// moves with it, else as it is. A relative one has `/` between its folders
/// on every system: a data folder can move from Windows to another.
fn kept_path(path: &Path, base: &Path) -> String {
    match path.strip_prefix(base) {
        Ok(rel) if !rel.as_os_str().is_empty() => {
            rel.components().map(|part| part.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
        }
        _ => path.to_string_lossy().into_owned(),
    }
}

/// The path [`kept_path`] kept as `kept`, below `base` when it's relative:
/// a folder at a time, as `/` parts nothing in Windows' `\\?\` paths.
fn kept_at(base: &Path, kept: &str) -> PathBuf {
    if Path::new(kept).is_absolute() {
        return PathBuf::from(kept);
    }
    let mut path = base.to_path_buf();
    path.extend(kept.split('/'));
    path
}

/// SQL: recording `r` has someone who asked for it, and all of them watched
/// it.
const WATCHED_BY_ALL: &str = "r.item_id IS NOT NULL \
    AND EXISTS (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id AND NOT o.canceled) \
    AND NOT EXISTS (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = r.id AND NOT o.canceled \
        AND NOT EXISTS (SELECT 1 FROM user_item_state s WHERE s.user_id = o.user_id AND s.item_id = r.item_id AND s.watched))";

/// The most recordings take on the data folder's disk when that is
/// Automatic: half of what they have there, which is what is free and what
/// they take already.
pub(crate) fn auto_max_on_data_disk(free: u64, used: u64) -> u64 {
    ((free + used) / 2).max(1)
}

/// Whether `err` says the disk (or the quota on it) is full.
fn is_full(err: &std::io::Error) -> bool {
    matches!(err.kind(), std::io::ErrorKind::StorageFull | std::io::ErrorKind::QuotaExceeded)
}

/// What [`Writer::send`] did with a chunk.
enum Sent {
    Queued,
    /// More than [`WRITER_BYTES`] wait: this one is lost.
    Dropped,
    /// The writer stopped: it failed.
    Failed,
}

/// Writes a recording's file on a task of its own, its timestamps running on
/// ([`Timeline`]), so that a slow disk never holds up what reads the tuner:
/// what doesn't fit in [`WRITER_BYTES`] is dropped.
struct Writer {
    tx: mpsc::UnboundedSender<Bytes>,
    queued: Arc<std::sync::atomic::AtomicUsize>,
    /// Bytes given to the writer so far, dropped ones aside.
    sent: std::sync::atomic::AtomicU64,
    task: tokio::task::JoinHandle<std::io::Result<u64>>,
}

impl Writer {
    fn new(file: std::fs::File, timeline: Timeline) -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let queued = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let start = file.metadata().map_or(0, |m| m.len());
        let task = tokio::spawn(write(file, timeline, rx, queued.clone()));
        Self { tx, queued, sent: std::sync::atomic::AtomicU64::new(start), task }
    }

    /// The file's size once what was given is written.
    fn written(&self) -> u64 {
        self.sent.load(std::sync::atomic::Ordering::Relaxed)
    }

    fn send(&self, chunk: Bytes) -> Sent {
        use std::sync::atomic::Ordering;
        if self.tx.is_closed() {
            return Sent::Failed;
        }
        if self.queued.load(Ordering::Relaxed) + chunk.len() > WRITER_BYTES {
            return Sent::Dropped;
        }
        self.queued.fetch_add(chunk.len(), Ordering::Relaxed);
        self.sent.fetch_add(chunk.len() as u64, Ordering::Relaxed);
        if self.tx.send(chunk).is_err() { Sent::Failed } else { Sent::Queued }
    }

    /// Writes what waits, and closes the file.
    async fn close(self) -> std::io::Result<()> {
        drop(self.tx);
        match self.task.await {
            Ok(result) => result.map(|_| ()),
            Err(err) => Err(std::io::Error::other(err)),
        }
    }
}

/// A recording, as apps get it.
#[derive(Debug, Clone, Serialize)]
pub struct RecordingOut {
    pub id: i64,
    pub channel_id: Option<i64>,
    pub channel_name: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub start: i64,
    pub stop: i64,
    pub padding_before: i64,
    pub padding_after: i64,
    /// `scheduled`, `recording`, `done`, `failed`, `deleted` (its file is
    /// gone: [`reason`] says why) or `missing` (its file isn't where it was).
    pub state: &'static str,
    /// Why it failed or was cut short ([`reason`]).
    pub reason: Option<String>,
    /// It can't be recorded: the connections are taken by recordings before it.
    pub conflict: bool,
    /// Under way, but waiting for a connection: none was free for it, or
    /// its owners may not take the one there is.
    pub waiting: bool,
    pub bytes: i64,
    /// Its item once done, to play it.
    pub item_id: Option<i64>,
    /// Where the asker stopped watching it, and whether they watched it.
    pub position_ms: i64,
    pub watched: bool,
    /// How long it plays, once done.
    pub duration_ms: Option<i64>,
    /// The asker asked for it, or keeps it (others see it as the settings
    /// say, administrators everyone's).
    pub mine: bool,
    /// One of the asker's series scheduled it.
    pub series: bool,
    /// The asker keeps it: it isn't deleted for its age or for room.
    pub keep: bool,
    /// When it is deleted for its age, unless someone keeps it.
    pub expires_at: Option<i64>,
    /// The guide names it a film.
    pub film: bool,
    /// Recordings of one show share it: its title, folded.
    pub group: String,
    /// Who asked for it: for administrators only.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub owners: Option<Vec<OwnerOut>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct OwnerOut {
    pub user_id: i64,
    pub username: String,
    pub series: bool,
    pub keep: bool,
}

/// The space recordings take and have.
#[derive(Debug, Clone, Serialize)]
pub struct SpaceOut {
    /// What recordings done and under way take.
    pub used_bytes: u64,
    /// Recordings done.
    pub recordings: i64,
    /// The most they may take; none: Automatic, as much as the disks have.
    pub max_bytes: Option<u64>,
    /// What recordings may take now when that is automatic: what they take,
    /// and what each disk has free beyond what it keeps (none: unknown).
    pub could_take_bytes: Option<u64>,
    /// What recordings leave free is worked out from each disk.
    pub min_free_auto: bool,
    /// What recordings leave free on a disk whose size is unknown, or on
    /// each when that isn't automatic.
    pub min_free_bytes: u64,
    pub keep_days: u32,
    pub make_room: bool,
    /// Where recordings go now, with each disk's space (none: unknown).
    pub folders: Vec<SpaceFolder>,
}

#[derive(Debug, Clone, Serialize)]
pub struct SpaceFolder {
    pub path: String,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    /// What recordings leave free on its disk.
    pub min_free_bytes: u64,
    /// The folder is there: not, when its disk is away or its share isn't
    /// mounted, and recordings fail (`no_folder`).
    pub found: bool,
    /// On the disk of Pley's data folder: Automatic leaves half of it to
    /// the database and the rest.
    pub on_data_disk: bool,
}

/// A series to record, as apps get it.
#[derive(Debug, Clone, Serialize)]
pub struct RuleOut {
    pub id: i64,
    pub title: String,
    /// Its airings on this channel only; on any otherwise.
    pub channel_id: Option<i64>,
    pub channel_name: Option<String>,
    pub new_only: bool,
    pub padding_before: i64,
    pub padding_after: i64,
    /// Its latest recordings done that are kept; 0: all of them.
    pub keep_latest: i64,
    /// Its recordings to come.
    pub scheduled: i64,
}

/// What `POST /api/live/recordings` takes.
#[derive(Debug, Deserialize)]
pub struct RecordInput {
    pub channel_id: i64,
    /// The program's start, as the guide has it.
    #[serde(default)]
    pub start: Option<i64>,
    /// What's on now, instead.
    #[serde(default)]
    pub now: bool,
    #[serde(default)]
    pub padding_before: Option<i64>,
    #[serde(default)]
    pub padding_after: Option<i64>,
}

/// What `POST /api/live/rules` takes.
#[derive(Debug, Deserialize)]
pub struct RuleInput {
    pub title: String,
    #[serde(default)]
    pub channel_id: Option<i64>,
    #[serde(default)]
    pub new_only: Option<bool>,
    #[serde(default)]
    pub padding_before: Option<i64>,
    #[serde(default)]
    pub padding_after: Option<i64>,
    /// Its latest recordings kept; 0: all of them.
    #[serde(default)]
    pub keep_latest: Option<i64>,
}

/// What `PUT /api/live/rules/{id}` takes.
#[derive(Debug, Deserialize)]
pub struct RulePatch {
    #[serde(default)]
    pub new_only: Option<bool>,
    #[serde(default)]
    pub padding_before: Option<i64>,
    #[serde(default)]
    pub padding_after: Option<i64>,
    #[serde(default)]
    pub keep_latest: Option<i64>,
}

/// The most of a series' latest recordings that keeping only those keeps.
pub const MAX_KEEP_LATEST: i64 = 100;

/// A series' `keep_latest` as asked for: none for all (0), else 1 to
/// [`MAX_KEEP_LATEST`].
fn keep_latest(value: i64) -> Result<Option<i64>, AppError> {
    match value {
        0 => Ok(None),
        1..=MAX_KEEP_LATEST => Ok(Some(value)),
        _ => Err(AppError::bad_request("keep_latest must be between 0 and 100")),
    }
}

/// The most series one account has.
pub const RULES_PER_USER: i64 = 500;
/// The most characters of a series' title.
const MAX_TITLE: usize = 300;
/// The most recordings listed.
const LISTED: i64 = 1000;

fn padding(value: Option<i64>, default: i64) -> Result<i64, AppError> {
    match value {
        None => Ok(default),
        Some(v) if (0..=MAX_PADDING).contains(&v) => Ok(v),
        Some(_) => Err(AppError::bad_request("padding must be between 0 and 3600 seconds")),
    }
}

fn state_name(state: State) -> &'static str {
    match state {
        State::Scheduled => "scheduled",
        State::Recording => "recording",
        State::Done => "done",
        State::Failed => "failed",
        State::Canceled => "canceled",
        State::Deleted => "deleted",
        State::Missing => "missing",
    }
}

impl LiveTv {
    /// What of others' recordings `user` sees, besides their own: all of
    /// them for administrators; those done of anyone (`all`) or of the
    /// household's (`home`), as the settings say. A profile with an age
    /// limit sees only its own: recordings have no ratings to hold them to.
    async fn sharing(&self, user: &AuthUser) -> Sharing {
        if user.is_admin {
            return Sharing { admin: true, all: true, home: true };
        }
        if user.max_age.is_some() {
            return Sharing::default();
        }
        match self.settings().recordings_seen_by {
            SeenBy::Owners => Sharing::default(),
            SeenBy::Everyone => Sharing { all: true, ..Sharing::default() },
            SeenBy::Home => Sharing { home: self.in_home(user.id).await.unwrap_or(false), ..Sharing::default() },
        }
    }

    /// Whether `user` has recordings to list: those they see.
    pub async fn has_recordings(&self, user: &AuthUser) -> bool {
        let sharing = self.sharing(user).await;
        let sql = format!(
            "SELECT EXISTS (SELECT 1 FROM live_recordings r WHERE r.state <> 'canceled' AND {NEWS} AND {SEEN})"
        );
        sqlx::query_scalar::<_, bool>(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(sharing.admin)
            .bind(user.id)
            .bind(sharing.all)
            .bind(sharing.home)
            .fetch_one(&self.db.read)
            .await
            .unwrap_or(false)
    }

    /// Whether `user` may play item `item_id` as a recording they see, and
    /// watch Live TV: the one way into the recordings library, which
    /// `catalog::VISIBLE` keeps out of everything else.
    pub async fn may_open_recording(&self, user: &AuthUser, item_id: i64) -> bool {
        let id: Option<i64> = sqlx::query_scalar("SELECT id FROM live_recordings WHERE item_id = ?")
            .bind(item_id)
            .fetch_optional(&self.db.read)
            .await
            .ok()
            .flatten();
        match id {
            Some(id) => self.may_watch(user).await && self.seen_recording(user, id).await.is_ok(),
            None => false,
        }
    }

    /// Refuses those who may not record, and everyone while recording is off.
    pub async fn check_record(&self, user: &AuthUser) -> Result<(), AppError> {
        self.check_access(user).await?;
        if !self.settings().recording_enabled {
            return Err(AppError::ForbiddenAs("recording_off", "recording Live TV is turned off".into()));
        }
        if self.may_record(user).await {
            Ok(())
        } else {
            Err(AppError::ForbiddenAs("no_recording_access", "recording Live TV isn't open to this account".into()))
        }
    }

    /// The recordings under way that have their connection, or are being
    /// given it: none was refused them.
    fn connected(&self) -> HashSet<i64> {
        let running = self.recorder.running.lock();
        running.iter().filter(|(_, r)| !r.refused.load(Relaxed)).map(|(id, _)| *id).collect()
    }

    /// Marks the programs the asker records or whose series they record.
    pub(crate) async fn mark_recordings(
        &self,
        user_id: i64,
        programs: &mut HashMap<i64, Vec<super::Program>>,
    ) -> Result<(), AppError> {
        // Nothing records while recording is off.
        if programs.is_empty() || !self.settings().recording_enabled {
            return Ok(());
        }
        let theirs: Vec<(i64, i64, i64, String, bool)> = sqlx::query_as(
            "SELECT r.id, r.channel_id, r.start, r.state, r.conflict FROM live_recordings r \
             JOIN live_recording_owners o ON o.recording_id = r.id \
             WHERE o.user_id = ? AND o.canceled = 0 AND r.state IN ('scheduled', 'recording') AND r.channel_id IS NOT NULL",
        )
        .bind(user_id)
        .fetch_all(&self.db.read)
        .await
        .map_err(internal)?;
        let rules: Vec<(String, Option<i64>)> =
            sqlx::query_as("SELECT title_key, channel_id FROM live_recording_rules WHERE user_id = ?")
                .bind(user_id)
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?;
        if theirs.is_empty() && rules.is_empty() {
            return Ok(());
        }
        let connected = self.connected();
        let marks: HashMap<(i64, i64), &'static str> = theirs
            .into_iter()
            .map(|(id, channel, start, state, conflict)| {
                let mark = match (state.as_str(), conflict) {
                    ("recording", _) if connected.contains(&id) => "recording",
                    ("recording", _) => "waiting",
                    (_, true) => "conflict",
                    _ => "scheduled",
                };
                ((channel, start), mark)
            })
            .collect();
        for (channel, list) in programs.iter_mut() {
            for p in list {
                p.recording = marks.get(&(*channel, p.start)).copied();
                if !rules.is_empty() {
                    let key = plan::fold(&p.title);
                    p.series_rule = rules.iter().any(|(k, c)| *k == key && c.is_none_or(|c| c == *channel));
                }
            }
        }
        Ok(())
    }

    /// The recordings the asker sees ([`Self::sharing`]): those to come
    /// first, then the rest, newest first.
    pub async fn recordings(&self, user: &AuthUser, state: Option<&str>) -> Result<Vec<RecordingOut>, AppError> {
        let states: &[&str] = match state {
            None => &["scheduled", "recording", "done", "failed", "deleted", "missing"],
            Some("scheduled") => &["scheduled"],
            Some("recording") => &["recording"],
            Some("done") => &["done"],
            Some("failed") => &["failed"],
            Some("deleted") => &["deleted"],
            Some("missing") => &["missing"],
            Some(_) => {
                return Err(AppError::bad_request(
                    "state must be scheduled, recording, done, failed, deleted or missing",
                ));
            }
        };
        let list = vec!["?"; states.len()].join(", ");
        let news = if state.is_none() { NEWS } else { "TRUE" };
        let sql = format!(
            "SELECT * FROM live_recordings r WHERE r.state IN ({list}) AND {news} AND {SEEN} \
             ORDER BY r.state IN ('scheduled', 'recording') DESC, \
             CASE WHEN r.state IN ('scheduled', 'recording') THEN r.start ELSE -r.start END LIMIT ?"
        );
        let mut query = sqlx::query_as::<_, RecordingRow>(sqlx::AssertSqlSafe(sql.as_str()));
        for s in states {
            query = query.bind(*s);
        }
        let sharing = self.sharing(user).await;
        let rows = query
            .bind(sharing.admin)
            .bind(user.id)
            .bind(sharing.all)
            .bind(sharing.home)
            .bind(LISTED)
            .fetch_all(&self.db.read)
            .await
            .map_err(internal)?;
        let leaving = self.recorder.leaving.lock().clone();
        self.recordings_out(user, rows.into_iter().filter(|r| !leaving.contains(&r.id)).collect()).await
    }

    async fn recordings_out(&self, user: &AuthUser, rows: Vec<RecordingRow>) -> Result<Vec<RecordingOut>, AppError> {
        let mut out = Vec::with_capacity(rows.len());
        let mut names: HashMap<i64, String> = HashMap::new();
        let keep_days = self.settings().recordings_keep_days;
        let held = self.connected();
        for row in rows {
            let owners: Vec<OwnerRow> =
                self.owners(row.id).await.map_err(internal)?.into_iter().filter(|o| !o.canceled).collect();
            let own = owners.iter().find(|o| o.user_id == user.id);
            let item_id = row.item_id.filter(|_| row.state() == State::Done);
            // Where the asker stopped watching it, and whether they did.
            let (position_ms, watched, duration_ms): (i64, bool, Option<i64>) = match item_id {
                Some(item_id) => sqlx::query_as(
                    "SELECT COALESCE(s.position_ms, 0), COALESCE(s.watched, 0), i.duration_ms FROM items i \
                     LEFT JOIN user_item_state s ON s.item_id = i.id AND s.user_id = ? WHERE i.id = ?",
                )
                .bind(user.id)
                .bind(item_id)
                .fetch_optional(&self.db.read)
                .await
                .map_err(internal)?
                .unwrap_or((0, false, None)),
                None => (0, false, None),
            };
            let listed = if user.is_admin {
                let mut listed = Vec::with_capacity(owners.len());
                for o in &owners {
                    let username = match names.get(&o.user_id) {
                        Some(name) => name.clone(),
                        None => {
                            let name: Option<String> = sqlx::query_scalar("SELECT username FROM users WHERE id = ?")
                                .bind(o.user_id)
                                .fetch_optional(&self.db.read)
                                .await
                                .map_err(internal)?;
                            let name = name.unwrap_or_default();
                            names.insert(o.user_id, name.clone());
                            name
                        }
                    };
                    listed.push(OwnerOut { user_id: o.user_id, username, series: o.rule_id.is_some(), keep: o.keep });
                }
                Some(listed)
            } else {
                None
            };
            out.push(RecordingOut {
                id: row.id,
                channel_id: row.channel_id,
                channel_name: row.channel_name.clone(),
                title: row.title.clone(),
                subtitle: row.subtitle.clone(),
                description: row.description.clone(),
                categories: row.categories(),
                season: row.season,
                episode: row.episode,
                start: row.start,
                stop: row.stop,
                padding_before: row.padding_before,
                padding_after: row.padding_after,
                state: state_name(row.state()),
                reason: row.reason.clone(),
                conflict: row.conflict,
                waiting: row.state() == State::Recording && !held.contains(&row.id),
                bytes: row.bytes,
                item_id,
                position_ms,
                watched,
                duration_ms,
                mine: own.is_some(),
                series: own.is_some_and(|o| o.rule_id.is_some()),
                keep: own.is_some_and(|o| o.keep),
                expires_at: (row.state() == State::Done && keep_days > 0 && !owners.iter().any(|o| o.keep))
                    .then(|| row.ended_at.unwrap_or(row.stop) + i64::from(keep_days) * 86_400),
                film: is_film(&row.categories()),
                group: group_of(&row.title_key, &row.title),
                owners: listed,
            });
        }
        Ok(out)
    }

    /// One recording, when the asker may see it.
    async fn seen_recording(&self, user: &AuthUser, id: i64) -> Result<(RecordingRow, Vec<OwnerRow>), AppError> {
        let missing = || AppError::not_found(format!("recording {id} not found"));
        let row = self.recording_row(id).await.map_err(internal)?.ok_or_else(missing)?;
        if row.state() == State::Canceled {
            return Err(missing());
        }
        let sharing = self.sharing(user).await;
        let sql = format!("SELECT EXISTS (SELECT 1 FROM live_recordings r WHERE r.id = ? AND {SEEN})");
        let seen: bool = sqlx::query_scalar(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(id)
            .bind(sharing.admin)
            .bind(user.id)
            .bind(sharing.all)
            .bind(sharing.home)
            .fetch_one(&self.db.read)
            .await
            .map_err(internal)?;
        if !seen {
            return Err(missing());
        }
        let owners: Vec<OwnerRow> = self.owners(id).await.map_err(internal)?;
        Ok((row, owners))
    }

    /// Records a program of the guide (or what's on now) for `user`.
    pub async fn record_program(&self, user: &AuthUser, input: RecordInput) -> Result<RecordingOut, AppError> {
        let settings = self.settings();
        let padding_before = padding(input.padding_before, settings.recordings_padding_before)?;
        let padding_after = padding(input.padding_after, settings.recordings_padding_after)?;
        // Shown to the asker.
        self.channel(user, input.channel_id).await?;
        let row = self.channel_row(input.channel_id).await?;
        let at = now();
        let Some(key) = row.guide_key() else {
            return Err(AppError::not_found("the channel has no guide"));
        };
        let program: Option<ProgramFound> = if input.now {
            sqlx::query_as(
                "SELECT * FROM live_programs WHERE source_id = ? AND guide_id = ? AND start <= ? AND stop > ? \
                 ORDER BY start DESC LIMIT 1",
            )
            .bind(row.source_id)
            .bind(key)
            .bind(at)
            .bind(at)
            .fetch_optional(&self.db.read)
            .await
            .map_err(internal)?
        } else {
            let Some(start) = input.start else {
                return Err(AppError::bad_request("start or now is needed"));
            };
            sqlx::query_as("SELECT * FROM live_programs WHERE source_id = ? AND guide_id = ? AND start = ?")
                .bind(row.source_id)
                .bind(key)
                .bind(start)
                .fetch_optional(&self.db.read)
                .await
                .map_err(internal)?
        };
        let Some(p) = program else {
            return Err(AppError::not_found("no such program in the guide"));
        };
        if p.stop <= at {
            return Err(AppError::bad_request("that program is over"));
        }
        let mine: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM live_recording_owners o JOIN live_recordings r ON r.id = o.recording_id \
             WHERE o.user_id = ? AND o.canceled = 0 AND r.state IN ('scheduled', 'recording')",
        )
        .bind(user.id)
        .fetch_one(&self.db.read)
        .await
        .map_err(internal)?;
        let all: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM live_recordings WHERE state = 'scheduled'")
            .fetch_one(&self.db.read)
            .await
            .map_err(internal)?;
        if mine >= plan::PER_USER as i64 {
            return Err(AppError::ConflictAs(
                "too_many_recordings",
                format!("an account has at most {} recordings to come", plan::PER_USER),
            ));
        }
        if all >= plan::SCHEDULED as i64 {
            return Err(AppError::ConflictAs(
                "too_many_scheduled",
                format!("the server has at most {} recordings to come", plan::SCHEDULED),
            ));
        }
        let airing = plan::Airing {
            channel_id: row.id,
            start: p.start,
            stop: p.stop,
            title: p.title.clone(),
            title_key: plan::fold(&p.title),
            subtitle: p.subtitle,
            description: p.description,
            categories: p.categories.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default(),
            season: p.season,
            episode: p.episode,
            program_key: p.program_key,
            is_new: p.is_new,
            image: p.image,
        };
        let mut tx = self.db.write.begin().await.map_err(internal)?;
        // Stopped or deleted while the program is still on: the rest is
        // recorded as a new one. What there is keeps its file and gives up
        // its place in the guide.
        sqlx::query(
            "UPDATE live_recordings SET channel_id = NULL WHERE channel_id = ? AND start = ? \
             AND (state IN ('done', 'deleted', 'missing') OR (state = 'failed' AND reason = 'not_moved'))",
        )
        .bind(airing.channel_id)
        .bind(airing.start)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
        free_slot(&mut tx, &airing).await?;
        retitle(&mut tx, &airing).await?;
        let id = upsert(&mut tx, &airing, row.display_name(), (padding_before, padding_after), false, None, at).await?;
        // A failed one whose time hasn't passed is tried again.
        sqlx::query(
            "UPDATE live_recordings SET state = 'scheduled', reason = NULL WHERE id = ? AND state = 'failed' AND stop > ?",
        )
        .bind(id)
        .bind(at)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
        // One canceled out of its series is asked for alone now: it stays when
        // the series is stopped.
        sqlx::query(
            "INSERT INTO live_recording_owners (recording_id, user_id, rule_id, canceled, created_at) \
             VALUES (?, ?, NULL, 0, ?) ON CONFLICT (recording_id, user_id) DO UPDATE SET canceled = 0, \
             rule_id = CASE WHEN canceled THEN NULL ELSE rule_id END, \
             created_at = CASE WHEN canceled THEN excluded.created_at ELSE created_at END",
        )
        .bind(id)
        .bind(user.id)
        .bind(at)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        tracing::info!(recording = id, "a recording was asked for");
        self.recordings_changed();
        self.tell_owners(&[id]).await;
        let row = self.recording_row(id).await.map_err(internal)?.ok_or_else(|| AppError::not_found("gone"))?;
        Ok(self.recordings_out(user, vec![row]).await?.remove(0))
    }

    /// Lets a recording go for the asker, or for everyone who asked for it
    /// when an administrator who didn't ask for it does. One to come is
    /// canceled, and one under way stopped, once nobody wants it: the
    /// asker who stops it keeps what it recorded. One done is deleted once
    /// everyone let go of it (refused while its file can't go: its disk
    /// away); one failed or deleted leaves the list, and its series
    /// records the episode at another airing.
    pub async fn delete_recording(
        self: &Arc<Self>,
        user: &AuthUser,
        id: i64,
        only: Option<&str>,
    ) -> Result<(), AppError> {
        let (row, owners) = self.seen_recording(user, id).await?;
        if only.is_some_and(|only| only != state_name(row.state())) {
            return Err(AppError::ConflictAs(
                "state_changed",
                format!("the recording is {} now", state_name(row.state())),
            ));
        }
        let holding: Vec<i64> = owners.iter().filter(|o| !o.canceled).map(|o| o.user_id).collect();
        let owns = holding.contains(&user.id);
        if !owns && !user.is_admin {
            return Err(AppError::ForbiddenAs("not_yours", "only those who asked for a recording delete it".into()));
        }
        let last = !owns || holding.len() <= 1;
        let state = row.state();
        // Stopped by its last owner, or an administrator: those who asked
        // for it keep what it recorded.
        if state == State::Recording && last {
            if !self.stop_recording(id, reason::STOPPED) {
                self.stop_waiting(id).await?;
            }
            self.tell(&holding);
            return Ok(());
        }
        // Its file goes first: a recording whose file can't go stays as it was.
        let mut read = false;
        if state == State::Done && last {
            match self.delete_done(&row).await {
                Ok(()) => {}
                Err(err) if still_read(&err) => read = true,
                Err(err) => {
                    tracing::warn!(recording = id, "a recording's file wasn't deleted: {err:#}");
                    return Err(not_deleted());
                }
            }
        }
        // One recorded that couldn't be moved goes with its work file, lest
        // it be moved later, for nobody.
        if state == State::Failed && last && row.reason.as_deref() == Some(reason::NOT_MOVED) {
            if let Err(err) = self.remove_work_file(&row).await {
                tracing::warn!(recording = id, "a recording's work file wasn't deleted: {err:#}");
                return Err(not_deleted());
            }
            let gone = sqlx::query("DELETE FROM live_recordings WHERE id = ? AND state = 'failed'")
                .bind(id)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
            // Moved just now, after all: asked again, it goes as one done.
            if gone.rows_affected() == 0 {
                return Err(not_deleted());
            }
            tracing::info!(recording = id, "a recording not moved into its folder was deleted");
            self.tell(&holding);
            self.recordings_changed();
            return Ok(());
        }
        // One that failed or is gone is let go rather than canceled: its
        // series records the episode at another airing.
        let forget = matches!(state, State::Failed | State::Deleted | State::Missing);
        self.let_go(id, owns.then_some(user.id), forget).await?;
        // Let go of, which a restart remembers: its file goes after.
        if read {
            tracing::info!(recording = id, "a recording's file is still read: deleted once it isn't");
            self.delete_once_free(id);
            self.tell_sharers().await;
        }
        // Its file is gone, and now nobody wants it: its item goes, and the
        // administrators' lists lose it too.
        if state == State::Missing && last {
            if let Some(item_id) = row.item_id {
                self.drop_item(id, item_id).await.map_err(internal)?;
            }
            sqlx::query(
                "DELETE FROM live_recordings WHERE id = ? AND state = 'missing' AND NOT EXISTS \
                 (SELECT 1 FROM live_recording_owners o WHERE o.recording_id = live_recordings.id)",
            )
            .bind(id)
            .execute(&self.db.write)
            .await
            .map_err(internal)?;
        }
        if last && state == State::Scheduled {
            self.stop_recording(id, reason::STOPPED);
            sqlx::query(
                "UPDATE live_recordings SET state = 'canceled', ended_at = ? WHERE id = ? AND state = 'scheduled'",
            )
            .bind(now())
            .bind(id)
            .execute(&self.db.write)
            .await
            .map_err(internal)?;
        }
        self.tell(&holding);
        self.recordings_changed();
        Ok(())
    }

    /// Deletes recording `row`, done, for those it is for, and its file: one
    /// whose file was gone already is deleted all the same.
    async fn delete_done(&self, row: &RecordingRow) -> anyhow::Result<()> {
        if self.delete_file_of(row, reason::REMOVED, true).await? {
            tracing::info!(recording = row.id, "a recording everyone let go of was deleted");
            return Ok(());
        }
        if let Some(item_id) = row.item_id {
            self.drop_item(row.id, item_id).await?;
        }
        sqlx::query(
            "UPDATE live_recordings SET state = 'deleted', reason = ?, ended_at = ? WHERE id = ? AND state = 'missing'",
        )
        .bind(reason::REMOVED)
        .bind(now())
        .bind(row.id)
        .execute(&self.db.write)
        .await?;
        tracing::info!(recording = row.id, "a recording whose file was gone was deleted");
        Ok(())
    }

    /// Deletes recording `id`, let go of, as soon as nothing reads its file:
    /// Windows deletes none that the transcoder reads (its keyframes looked
    /// for, a play just left). Off every list until then. One still read
    /// after a while, or as the server stops, goes at a later look over the
    /// files ([`LiveTv::let_go_of`]).
    fn delete_once_free(self: &Arc<Self>, id: i64) {
        if !self.recorder.leaving.lock().insert(id) {
            return;
        }
        let (live, stopping) = (self.clone(), self.recorder.stopping.lock().clone());
        tokio::spawn(async move {
            let until = Instant::now() + SWEEP_EVERY;
            while Instant::now() < until {
                tokio::select! {
                    () = stopping.cancelled() => break,
                    () = tokio::time::sleep(Duration::from_secs(1)) => {}
                }
                // Deleted meanwhile, or asked for again: it stays as it is.
                let Ok(Some(row)) = live.recording_row(id).await else { break };
                let wanted = live.owners(id).await.is_ok_and(|owners| owners.iter().any(|o| !o.canceled));
                if row.state() != State::Done || wanted {
                    break;
                }
                match live.delete_done(&row).await {
                    Err(err) if still_read(&err) => {}
                    Err(err) => {
                        tracing::warn!(recording = id, "a recording let go of wasn't deleted: {err:#}");
                        break;
                    }
                    Ok(()) => break,
                }
            }
            live.recorder.leaving.lock().remove(&id);
            live.tell_owners(&[id]).await;
        });
    }

    /// Deletes the file recording `row` was written in, in its work folder:
    /// its own alone. None there is as good.
    async fn remove_work_file(&self, row: &RecordingRow) -> anyhow::Result<()> {
        let Some(root) = self.root_dir(row) else { return Ok(()) };
        let (id, token) = (row.id, row.work_name.clone());
        crate::util::blocking(move || {
            // A folder that isn't there (a disk away) may still hold it.
            std::fs::metadata(&root)?;
            if let Some(file) = paths::work_folder(&root)?.and_then(|dir| paths::work_file(&dir, id, token.as_deref()))
            {
                std::fs::remove_file(file)?;
            }
            Ok(())
        })
        .await
    }

    /// `user_id` lets recording `id` go (everyone, when none): canceled, or
    /// forgotten when `forget`.
    async fn let_go(&self, id: i64, user_id: Option<i64>, forget: bool) -> Result<(), AppError> {
        let sql = match (forget, user_id.is_some()) {
            (false, true) => "UPDATE live_recording_owners SET canceled = 1 WHERE recording_id = ? AND user_id = ?",
            (false, false) => "UPDATE live_recording_owners SET canceled = 1 WHERE recording_id = ?",
            (true, true) => "DELETE FROM live_recording_owners WHERE recording_id = ? AND user_id = ?",
            (true, false) => "DELETE FROM live_recording_owners WHERE recording_id = ?",
        };
        let mut query = sqlx::query(sql).bind(id);
        if let Some(user_id) = user_id {
            query = query.bind(user_id);
        }
        query.execute(&self.db.write).await.map_err(internal)?;
        Ok(())
    }

    /// Tells `users` their recordings changed.
    fn tell(&self, users: &[i64]) {
        for user_id in users {
            self.events.send(ServerEvent::LiveRecordingsChanged { user_id: *user_id, shared: false });
        }
    }

    /// Keeps a recording, or lets it go, for the asker: one kept isn't
    /// deleted for its age, for room or past its series' latest. Anyone who
    /// may record keeps one they see, which makes it theirs too. An
    /// administrator who doesn't keep it may stop it being kept by anyone.
    pub async fn keep_recording(&self, user: &AuthUser, id: i64, keep: bool) -> Result<RecordingOut, AppError> {
        let (row, owners) = self.seen_recording(user, id).await?;
        let owns = owners.iter().any(|o| o.user_id == user.id && !o.canceled);
        if owns {
            sqlx::query("UPDATE live_recording_owners SET keep = ? WHERE recording_id = ? AND user_id = ?")
                .bind(keep)
                .bind(id)
                .bind(user.id)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
        } else if keep {
            if row.state() != State::Done || !self.may_record(user).await {
                return Err(AppError::ForbiddenAs("not_yours", "only those who may record keep a recording".into()));
            }
            sqlx::query(
                "INSERT INTO live_recording_owners (recording_id, user_id, rule_id, canceled, keep, created_at) \
                 VALUES (?, ?, NULL, 0, 1, ?) ON CONFLICT (recording_id, user_id) DO UPDATE SET canceled = 0, keep = 1, \
                 rule_id = CASE WHEN canceled THEN NULL ELSE rule_id END",
            )
            .bind(id)
            .bind(user.id)
            .bind(now())
            .execute(&self.db.write)
            .await
            .map_err(internal)?;
        } else if user.is_admin {
            sqlx::query("UPDATE live_recording_owners SET keep = 0 WHERE recording_id = ?")
                .bind(id)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
        } else {
            return Err(AppError::ForbiddenAs("not_yours", "only those who keep a recording let it go".into()));
        }
        self.tell_owners(&[id]).await;
        Ok(self.recordings_out(user, vec![row]).await?.remove(0))
    }

    /// The space recordings take and have, for administrators.
    pub async fn recordings_space(&self) -> Result<SpaceOut, AppError> {
        let settings = self.settings();
        let used = self.used_bytes().await;
        let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM live_recordings WHERE state = 'done'")
            .fetch_one(&self.db.read)
            .await
            .map_err(internal)?;
        let root = self.recordings_dir_of(&settings);
        // Pley's own folder is made as it's needed: its data folder's disk
        // says what it has. A folder chosen that isn't there is away, and the
        // disk below it says nothing of it.
        let own = root == self.recorder.own_dir && self.own_in_data_dir();
        let found = tokio::fs::metadata(&root).await.is_ok_and(|m| m.is_dir())
            || (own && tokio::fs::metadata(&self.recorder.data_dir).await.is_ok_and(|m| m.is_dir()));
        let measured = if found {
            let at = if own && !root.is_dir() { self.recorder.data_dir.clone() } else { root.clone() };
            crate::util::blocking(move || Ok::<_, anyhow::Error>(paths::disk_space(&at)?)).await.ok()
        } else {
            None
        };
        let there = if root.is_dir() { &root } else { &self.recorder.data_dir };
        let on_data_disk = found && self.on_data_disk(there).await;
        let here = if found { self.used_on_disk(there).await } else { 0 };
        let total = measured.map(|(_, total)| total).filter(|t| *t > 0);
        let min_free = settings.min_free_bytes(total);
        // What recordings could take now: what they take and what the disk
        // has beyond what it keeps free, within half of it on the data
        // folder's disk; and what earlier ones take on other disks.
        let could_take = measured.map(|(free, _)| {
            let take = here + free.saturating_sub(min_free);
            let take = if on_data_disk { take.min(auto_max_on_data_disk(free, here)) } else { take };
            take + used.saturating_sub(here)
        });
        let folders = vec![SpaceFolder {
            path: root.to_string_lossy().into_owned(),
            free_bytes: measured.map(|(free, _)| free),
            total_bytes: total,
            min_free_bytes: min_free,
            found,
            on_data_disk,
        }];
        Ok(SpaceOut {
            used_bytes: used,
            recordings: count,
            max_bytes: (settings.recordings_max_gb > 0).then(|| u64::from(settings.recordings_max_gb) * GB),
            could_take_bytes: could_take,
            min_free_auto: settings.recordings_min_free_auto,
            min_free_bytes: settings.min_free_bytes(None),
            keep_days: settings.recordings_keep_days,
            make_room: settings.recordings_make_room,
            folders,
        })
    }

    /// The asker's series.
    pub async fn rules(&self, user: &AuthUser) -> Result<Vec<RuleOut>, AppError> {
        let rows: Vec<RuleRow> =
            sqlx::query_as("SELECT * FROM live_recording_rules WHERE user_id = ? ORDER BY title COLLATE NOCASE")
                .bind(user.id)
                .fetch_all(&self.db.read)
                .await
                .map_err(internal)?;
        let mut out = Vec::with_capacity(rows.len());
        for r in rows {
            out.push(self.rule_out(r).await?);
        }
        Ok(out)
    }

    async fn rule_out(&self, r: RuleRow) -> Result<RuleOut, AppError> {
        let scheduled: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM live_recording_owners o JOIN live_recordings l ON l.id = o.recording_id \
             WHERE o.rule_id = ? AND o.canceled = 0 AND l.state IN ('scheduled', 'recording')",
        )
        .bind(r.id)
        .fetch_one(&self.db.read)
        .await
        .map_err(internal)?;
        let channel_name = match r.channel_id {
            Some(id) => self.channel_row(id).await.ok().map(|c| c.display_name().to_owned()),
            None => None,
        };
        Ok(RuleOut {
            id: r.id,
            title: r.title,
            channel_id: r.channel_id,
            channel_name,
            new_only: r.new_only,
            padding_before: r.padding_before,
            padding_after: r.padding_after,
            keep_latest: r.keep_latest.unwrap_or(0),
            scheduled,
        })
    }

    async fn own_rule(&self, user: &AuthUser, id: i64) -> Result<RuleRow, AppError> {
        sqlx::query_as("SELECT * FROM live_recording_rules WHERE id = ? AND user_id = ?")
            .bind(id)
            .bind(user.id)
            .fetch_optional(&self.db.read)
            .await
            .map_err(internal)?
            .ok_or_else(|| AppError::not_found(format!("series {id} not found")))
    }

    /// Records a series for `user`: the one there for its title (and
    /// channel) is changed instead.
    pub async fn add_rule(&self, user: &AuthUser, input: RuleInput) -> Result<RuleOut, AppError> {
        let title = input.title.trim();
        let key = plan::fold(title);
        if title.chars().count() > MAX_TITLE || key.is_empty() {
            return Err(AppError::bad_request("a series' title must have letters or digits, 300 characters at most"));
        }
        if let Some(channel) = input.channel_id {
            self.channel(user, channel).await?;
        }
        let settings = self.settings();
        let padding_before = padding(input.padding_before, settings.recordings_padding_before)?;
        let padding_after = padding(input.padding_after, settings.recordings_padding_after)?;
        let new_only = input.new_only.unwrap_or(true);
        let latest = keep_latest(input.keep_latest.unwrap_or(0))?;
        let there: Option<i64> = sqlx::query_scalar(
            "SELECT id FROM live_recording_rules WHERE user_id = ? AND title_key = ? AND IFNULL(channel_id, 0) = ?",
        )
        .bind(user.id)
        .bind(&key)
        .bind(input.channel_id.unwrap_or(0))
        .fetch_optional(&self.db.read)
        .await
        .map_err(internal)?;
        let id = match there {
            Some(id) => {
                let was = self.own_rule(user, id).await?;
                sqlx::query(
                    "UPDATE live_recording_rules SET new_only = ?, padding_before = ?, padding_after = ?, \
                     keep_latest = ? WHERE id = ?",
                )
                .bind(new_only)
                .bind(padding_before)
                .bind(padding_after)
                .bind(latest)
                .bind(id)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
                self.follow_rule(&was, &self.own_rule(user, id).await?).await?;
                id
            }
            None => {
                let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM live_recording_rules WHERE user_id = ?")
                    .bind(user.id)
                    .fetch_one(&self.db.read)
                    .await
                    .map_err(internal)?;
                if count >= RULES_PER_USER {
                    return Err(AppError::ConflictAs(
                        "too_many_series",
                        format!("an account records at most {RULES_PER_USER} series"),
                    ));
                }
                sqlx::query_scalar(
                    "INSERT INTO live_recording_rules (user_id, title, title_key, channel_id, new_only, padding_before, \
                     padding_after, keep_latest, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
                )
                .bind(user.id)
                .bind(title)
                .bind(&key)
                .bind(input.channel_id)
                .bind(new_only)
                .bind(padding_before)
                .bind(padding_after)
                .bind(latest)
                .bind(now())
                .fetch_one(&self.db.write)
                .await
                .map_err(internal)?
            }
        };
        self.after_rules(user).await;
        let rule = self.own_rule(user, id).await?;
        self.rule_out(rule).await
    }

    /// Changes one of the asker's series.
    pub async fn update_rule(&self, user: &AuthUser, id: i64, patch: RulePatch) -> Result<RuleOut, AppError> {
        let rule = self.own_rule(user, id).await?;
        let new_only = patch.new_only.unwrap_or(rule.new_only);
        let padding_before = padding(patch.padding_before, rule.padding_before)?;
        let padding_after = padding(patch.padding_after, rule.padding_after)?;
        let latest = match patch.keep_latest {
            Some(value) => keep_latest(value)?,
            None => rule.keep_latest,
        };
        sqlx::query(
            "UPDATE live_recording_rules SET new_only = ?, padding_before = ?, padding_after = ?, keep_latest = ? \
             WHERE id = ?",
        )
        .bind(new_only)
        .bind(padding_before)
        .bind(padding_after)
        .bind(latest)
        .bind(id)
        .execute(&self.db.write)
        .await
        .map_err(internal)?;
        let was = rule;
        let rule = self.own_rule(user, id).await?;
        self.follow_rule(&was, &rule).await?;
        self.after_rules(user).await;
        self.rule_out(rule).await
    }

    /// The recordings to come of a series follow its options, `was` before
    /// and `now` changed: its padding (never less than others of a recording
    /// they share asked for), and only new ones, the airings its guide marks
    /// as repeats let go of.
    async fn follow_rule(&self, was: &RuleRow, now: &RuleRow) -> Result<(), AppError> {
        if (was.padding_before, was.padding_after) != (now.padding_before, now.padding_after) {
            sqlx::query(
                "UPDATE live_recordings SET \
                 padding_before = CASE WHEN shared THEN MAX(padding_before, ?2) ELSE ?2 END, \
                 padding_after = CASE WHEN shared THEN MAX(padding_after, ?3) ELSE ?3 END \
                 FROM (SELECT o.recording_id AS theirs, EXISTS (SELECT 1 FROM live_recording_owners x \
                       WHERE x.recording_id = o.recording_id AND x.user_id <> o.user_id AND NOT x.canceled) AS shared \
                       FROM live_recording_owners o WHERE o.rule_id = ?1 AND NOT o.canceled) \
                 WHERE id = theirs AND state = 'scheduled'",
            )
            .bind(now.id)
            .bind(now.padding_before)
            .bind(now.padding_after)
            .execute(&self.db.write)
            .await
            .map_err(internal)?;
        }
        if !now.new_only || was.new_only {
            return Ok(());
        }
        let to_come: Vec<RecordingRow> = sqlx::query_as(
            "SELECT r.* FROM live_recordings r JOIN live_recording_owners o ON o.recording_id = r.id \
             WHERE o.rule_id = ? AND NOT o.canceled AND r.state = 'scheduled'",
        )
        .bind(now.id)
        .fetch_all(&self.db.read)
        .await
        .map_err(internal)?;
        for row in to_come {
            let Some(channel) = row.channel_id else { continue };
            let Ok(channel) = self.channel_row(channel).await else { continue };
            let Some(key) = channel.guide_key() else { continue };
            // As the plan has it: where a guide marks none, all are new.
            let repeat: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM live_programs p JOIN live_sources s ON s.id = p.source_id \
                 WHERE p.source_id = ? AND p.guide_id = ? AND p.start = ? AND p.title_key = ? AND NOT p.is_new \
                 AND s.guide_marks_new <> 0)",
            )
            .bind(channel.source_id)
            .bind(key)
            .bind(row.start)
            .bind(&row.title_key)
            .fetch_one(&self.db.read)
            .await
            .map_err(internal)?;
            if !repeat {
                continue;
            }
            sqlx::query("DELETE FROM live_recording_owners WHERE recording_id = ? AND rule_id = ? AND canceled = 0")
                .bind(row.id)
                .bind(now.id)
                .execute(&self.db.write)
                .await
                .map_err(internal)?;
            if self.owners(row.id).await.map_err(internal)?.iter().all(|o| o.canceled) {
                self.stop_recording(row.id, reason::STOPPED);
            }
        }
        Ok(())
    }

    /// Stops recording one of the asker's series: its recordings to come
    /// are canceled (those under way go on).
    pub async fn delete_rule(&self, user: &AuthUser, id: i64) -> Result<(), AppError> {
        self.own_rule(user, id).await?;
        let mut tx = self.db.write.begin().await.map_err(internal)?;
        // Let go rather than canceled: a canceled episode is one the series
        // never records again, and the series may be asked for again.
        let let_go: Vec<i64> = sqlx::query_scalar(
            "DELETE FROM live_recording_owners WHERE rule_id = ? AND canceled = 0 AND recording_id IN \
             (SELECT id FROM live_recordings WHERE state = 'scheduled') RETURNING recording_id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await
        .map_err(internal)?;
        sqlx::query("DELETE FROM live_recording_rules WHERE id = ?")
            .bind(id)
            .execute(&mut *tx)
            .await
            .map_err(internal)?;
        tx.commit().await.map_err(internal)?;
        // A task waiting to start one nobody wants now doesn't.
        for recording in let_go {
            if self.owners(recording).await.map_err(internal)?.iter().all(|o| o.canceled) {
                self.stop_recording(recording, reason::STOPPED);
            }
        }
        self.after_rules(user).await;
        Ok(())
    }

    async fn after_rules(&self, user: &AuthUser) {
        self.events.send(ServerEvent::LiveRecordingsChanged { user_id: user.id, shared: false });
        self.recordings_changed();
        // What a series keeps is looked at soon.
        *self.recorder.swept.lock() = None;
    }
}

/// A canceled or failed recording in the slot of `airing`, of another
/// program the guide had there before, gives up its place: `airing` is
/// recorded as itself, not under the other's name and to its end.
async fn free_slot(tx: &mut sqlx::SqliteConnection, airing: &plan::Airing) -> Result<(), AppError> {
    let there: Option<RecordingRow> = sqlx::query_as(
        "SELECT * FROM live_recordings WHERE channel_id = ? AND start = ? AND state IN ('canceled', 'failed')",
    )
    .bind(airing.channel_id)
    .bind(airing.start)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;
    if let Some(row) = there.filter(|r| r.planned(Vec::new()).is_other(airing)) {
        sqlx::query("UPDATE live_recordings SET channel_id = NULL WHERE id = ?")
            .bind(row.id)
            .execute(&mut *tx)
            .await
            .map_err(internal)?;
    }
    Ok(())
}

/// A recording to come or under way in the slot of `airing`, of another
/// program the guide had there before, is of `airing` from now on: that is
/// what is on then, and someone asks for it by its name. A series whose
/// title it no longer has lets go of one to come.
async fn retitle(tx: &mut sqlx::SqliteConnection, airing: &plan::Airing) -> Result<(), AppError> {
    let there: Option<RecordingRow> = sqlx::query_as(
        "SELECT * FROM live_recordings WHERE channel_id = ? AND start = ? AND state IN ('scheduled', 'recording')",
    )
    .bind(airing.channel_id)
    .bind(airing.start)
    .fetch_optional(&mut *tx)
    .await
    .map_err(internal)?;
    let Some(row) = there.filter(|r| r.planned(Vec::new()).is_other(airing)) else { return Ok(()) };
    if row.state() == State::Scheduled && row.title_key != airing.title_key {
        sqlx::query(
            "DELETE FROM live_recording_owners WHERE recording_id = ? AND rule_id IS NOT NULL AND canceled = 0",
        )
        .bind(row.id)
        .execute(&mut *tx)
        .await
        .map_err(internal)?;
    }
    sqlx::query(
        "UPDATE live_recordings SET title = ?, title_key = ?, subtitle = ?, description = ?, categories = ?, season = ?, \
         episode = ?, program_key = ?, image = ?, \
         stop = CASE WHEN state = 'recording' THEN MAX(stop, ?10) ELSE ?10 END WHERE id = ?11",
    )
    .bind(&airing.title)
    .bind(&airing.title_key)
    .bind(&airing.subtitle)
    .bind(&airing.description)
    .bind((!airing.categories.is_empty()).then(|| serde_json::to_string(&airing.categories).unwrap_or_default()))
    .bind(airing.season)
    .bind(airing.episode)
    .bind(&airing.program_key)
    .bind(&airing.image)
    .bind(airing.stop)
    .bind(row.id)
    .execute(&mut *tx)
    .await
    .map_err(internal)?;
    Ok(())
}

/// Makes the recording of `airing`, or takes up the one there: a canceled
/// one is scheduled again, as the guide has it now. Its id.
async fn upsert(
    tx: &mut sqlx::SqliteConnection,
    airing: &plan::Airing,
    channel_name: &str,
    (padding_before, padding_after): (i64, i64),
    conflict: bool,
    place: Option<(i64, (i64, i64))>,
    at: i64,
) -> Result<i64, AppError> {
    // A canceled one taken up again is as the plan says now, its conflict
    // and its place; one there already keeps its own until the next plan.
    sqlx::query_scalar(
        "INSERT INTO live_recordings (channel_id, channel_name, title, title_key, subtitle, description, categories, \
         season, episode, program_key, start, stop, padding_before, padding_after, state, conflict, created_at, \
         tune_channel_id, rec_start, rec_stop, image) \
         VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, 'scheduled', ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (channel_id, start) DO UPDATE SET \
         image = COALESCE(excluded.image, image), \
         title = CASE WHEN state = 'canceled' THEN excluded.title ELSE title END, \
         subtitle = CASE WHEN state = 'canceled' THEN excluded.subtitle ELSE subtitle END, \
         description = CASE WHEN state = 'canceled' THEN excluded.description ELSE description END, \
         categories = CASE WHEN state = 'canceled' THEN excluded.categories ELSE categories END, \
         season = CASE WHEN state = 'canceled' THEN excluded.season ELSE season END, \
         episode = CASE WHEN state = 'canceled' THEN excluded.episode ELSE episode END, \
         program_key = CASE WHEN state = 'canceled' THEN excluded.program_key ELSE program_key END, \
         stop = CASE WHEN state = 'canceled' THEN excluded.stop ELSE stop END, \
         conflict = CASE WHEN state = 'canceled' THEN excluded.conflict ELSE conflict END, \
         tune_channel_id = CASE WHEN state = 'canceled' THEN excluded.tune_channel_id ELSE tune_channel_id END, \
         rec_start = CASE WHEN state = 'canceled' THEN excluded.rec_start ELSE rec_start END, \
         rec_stop = CASE WHEN state = 'canceled' THEN excluded.rec_stop ELSE rec_stop END, \
         reason = CASE WHEN state = 'canceled' THEN NULL ELSE reason END, \
         state = CASE WHEN state = 'canceled' THEN 'scheduled' ELSE state END, \
         padding_before = CASE WHEN state = 'canceled' THEN excluded.padding_before \
                          ELSE MAX(padding_before, excluded.padding_before) END, \
         padding_after = CASE WHEN state = 'canceled' THEN excluded.padding_after \
                         ELSE MAX(padding_after, excluded.padding_after) END \
         RETURNING id",
    )
    .bind(airing.channel_id)
    .bind(channel_name)
    .bind(&airing.title)
    .bind(&airing.title_key)
    .bind(&airing.subtitle)
    .bind(&airing.description)
    .bind((!airing.categories.is_empty()).then(|| serde_json::to_string(&airing.categories).unwrap_or_default()))
    .bind(airing.season)
    .bind(airing.episode)
    .bind(&airing.program_key)
    .bind(airing.start)
    .bind(airing.stop)
    .bind(padding_before)
    .bind(padding_after)
    .bind(conflict)
    .bind(at)
    .bind(place.map(|(channel, _)| channel))
    .bind(place.map(|(_, w)| w.0))
    .bind(place.map(|(_, w)| w.1))
    .bind(&airing.image)
    .fetch_one(&mut *tx)
    .await
    .map_err(internal)
}

/// Writes what comes to `file` until the sender goes: the bytes written.
async fn write(
    file: std::fs::File,
    mut timeline: Timeline,
    mut rx: mpsc::UnboundedReceiver<Bytes>,
    queued: Arc<std::sync::atomic::AtomicUsize>,
) -> std::io::Result<u64> {
    let mut out = tokio::io::BufWriter::with_capacity(1 << 20, tokio::fs::File::from_std(file));
    let mut written = 0u64;
    let mut synced = Instant::now();
    while let Some(chunk) = rx.recv().await {
        queued.fetch_sub(chunk.len(), std::sync::atomic::Ordering::Relaxed);
        let ready = timeline.push(&chunk);
        out.write_all(&ready).await?;
        written += ready.len() as u64;
        if synced.elapsed() >= SYNC_EVERY {
            out.flush().await?;
            out.get_ref().sync_data().await?;
            synced = Instant::now();
        }
    }
    let rest = timeline.finish();
    out.write_all(&rest).await?;
    out.flush().await?;
    out.get_ref().sync_all().await?;
    Ok(written + rest.len() as u64)
}

/// What the recordings of a show share: its title folded, or as it is when
/// that leaves nothing of it ("!!!" and "???" are two shows).
fn group_of(title_key: &str, title: &str) -> String {
    if title_key.is_empty() { title.trim().to_lowercase() } else { title_key.to_owned() }
}

/// What [`remove_own_file`] did.
#[derive(Debug, PartialEq)]
enum Removed {
    Deleted,
    /// Not there, or another file in its place: left as it is.
    NotOurs,
}

/// Deletes the recording `file`, written below one of `roots`, only when it
/// is that recording's: a file, inside them, of `size` bytes and
/// fingerprint `print` (when known).
fn remove_own_file(file: &Path, roots: &[PathBuf], size: Option<i64>, print: Option<&str>) -> std::io::Result<Removed> {
    let meta = match std::fs::symlink_metadata(file) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Removed::NotOurs),
        Err(err) => return Err(err),
    };
    let real = file.canonicalize()?;
    let inside = roots.iter().filter_map(|r| r.canonicalize().ok()).any(|r| real.starts_with(r));
    if !meta.is_file() || !inside {
        return Ok(Removed::NotOurs);
    }
    if size.is_some_and(|size| u64::try_from(size).ok() != Some(meta.len())) {
        return Ok(Removed::NotOurs);
    }
    if let Some(print) = print
        && crate::store::fingerprint(&real)? != print
    {
        return Ok(Removed::NotOurs);
    }
    // Where it is, looked at again just before: a folder swapped for a link
    // meanwhile leads somewhere else.
    if file.canonicalize().ok().as_deref() != Some(real.as_path())
        || !std::fs::symlink_metadata(&real).is_ok_and(|m| m.is_file())
    {
        return Ok(Removed::NotOurs);
    }
    std::fs::remove_file(&real)?;
    Ok(Removed::Deleted)
}

/// Does `remove`, again for a while when Windows says the file is still open:
/// what read it (its seek previews) was stopped, and takes a moment to end.
fn once_let_go(remove: impl Fn() -> std::io::Result<Removed>) -> std::io::Result<Removed> {
    let until = Instant::now() + LET_GO;
    loop {
        match remove() {
            Err(err) if is_open(&err) && Instant::now() < until => std::thread::sleep(Duration::from_millis(100)),
            done => return done,
        }
    }
}

/// Whether Windows says a file is open (a sharing violation).
fn is_open(err: &std::io::Error) -> bool {
    cfg!(windows) && err.raw_os_error() == Some(32)
}

/// Whether a file wasn't deleted because something reads it.
fn still_read(err: &anyhow::Error) -> bool {
    err.chain().any(|e| e.downcast_ref::<std::io::Error>().is_some_and(is_open))
}

/// Whether a file is where it was.
#[derive(Debug, PartialEq)]
enum Seen {
    There,
    Gone,
    /// Its folder can't be read: a disk or share away.
    Unknown,
}

/// Whether `path` is there, told only when its folder (and `root`) can be
/// read.
fn file_seen(path: &Path, root: Option<&Path>, size: Option<u64>) -> Seen {
    if let Ok(meta) = std::fs::symlink_metadata(path) {
        // Another file in its place (of another size) isn't the recording.
        return if size.is_none_or(|size| meta.len() == size) { Seen::There } else { Seen::Gone };
    }
    let readable = |dir: &Path| std::fs::read_dir(dir).is_ok();
    if root.is_some_and(|r| !readable(r)) {
        return Seen::Unknown;
    }
    // Its folder gone with it, below a root that is there: gone too.
    let mut parent = path.parent();
    while let Some(dir) = parent {
        if readable(dir) {
            return Seen::Gone;
        }
        if root.is_some_and(|r| dir == r) {
            break;
        }
        parent = dir.parent();
    }
    Seen::Unknown
}

/// The work files below `root`: each recording's id, the token of its
/// name, its path and age. None when its work folder isn't one
/// ([`paths::work_folder`]).
fn work_files(root: &Path) -> Vec<(i64, Option<String>, PathBuf, Duration)> {
    let dir = match paths::work_folder(root) {
        Ok(Some(dir)) => dir,
        Ok(None) => return Vec::new(),
        Err(err) => {
            tracing::warn!("a recordings work folder isn't looked in: {err:#}");
            return Vec::new();
        }
    };
    let Ok(read) = std::fs::read_dir(&dir) else { return Vec::new() };
    read.flatten()
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let (id, token) = paths::parse_work_name(&name)?;
            let path = paths::work_file(&dir, id, token.as_deref())?;
            let age = std::fs::symlink_metadata(&path).ok()?.modified().ok()?.elapsed().unwrap_or_default();
            Some((id, token, path, age))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_recordings_own_file_is_deleted() {
        let dir = crate::testing::tempdir();
        let root = dir.path().join("tv");
        std::fs::create_dir_all(root.join("Show")).unwrap();
        let file = root.join("Show/a.ts");
        std::fs::write(&file, vec![0x47; 4096]).unwrap();
        let print = crate::store::fingerprint(&file).unwrap();
        let roots = [root.clone()];
        // Another file in its place, the same size: left.
        std::fs::write(&file, vec![0x48; 4096]).unwrap();
        assert_eq!(remove_own_file(&file, &roots, Some(4096), Some(&print)).unwrap(), Removed::NotOurs);
        assert!(file.exists());
        // Another size: left.
        std::fs::write(&file, vec![0x47; 100]).unwrap();
        assert_eq!(remove_own_file(&file, &roots, Some(4096), None).unwrap(), Removed::NotOurs);
        // Outside the folder it was written in: left.
        let outside = dir.path().join("b.ts");
        std::fs::write(&outside, b"x").unwrap();
        assert_eq!(remove_own_file(&outside, &roots, None, None).unwrap(), Removed::NotOurs);
        assert!(outside.exists());
        // Gone already: nothing to do.
        assert_eq!(remove_own_file(&root.join("gone.ts"), &roots, None, None).unwrap(), Removed::NotOurs);
        // Its own.
        std::fs::write(&file, vec![0x47; 4096]).unwrap();
        assert_eq!(remove_own_file(&file, &roots, Some(4096), Some(&print)).unwrap(), Removed::Deleted);
        assert!(!file.exists());
    }

    #[test]
    fn shows_without_letters_or_digits_are_told_apart() {
        let group = |title: &str| group_of(&plan::fold(title), title);
        assert_eq!(group("The Show!"), "theshow");
        assert_eq!(group("the show"), "theshow");
        assert_ne!(group("!!!"), group("???"));
        assert_eq!(group(" !!! "), group("!!!"));
    }

    #[cfg(windows)]
    #[test]
    fn a_file_still_read_is_deleted_once_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.ts");
        std::fs::write(&file, vec![0x47; 4096]).unwrap();
        // Read as FFmpeg reads it: others may read it, none delete it.
        let open = || std::fs::OpenOptions::new().read(true).share_mode(1).open(&file).unwrap();
        let roots = [dir.path().to_owned()];
        let remove = || remove_own_file(&file, &roots, Some(4096), None);
        let read = open();
        assert!(remove().is_err());
        let reader = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(read);
        });
        assert_eq!(once_let_go(remove).unwrap(), Removed::Deleted);
        assert!(!file.exists());
        reader.join().unwrap();
        // Read on, it stays.
        std::fs::write(&file, vec![0x47; 4096]).unwrap();
        let _read = open();
        assert!(once_let_go(remove).is_err());
        assert!(file.exists());
    }

    #[cfg(unix)]
    #[test]
    fn work_files_are_only_looked_for_in_a_work_folder_of_its_own() {
        let dir = crate::testing::tempdir();
        let root = dir.path().join("tv");
        let elsewhere = dir.path().join("elsewhere");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("7.ts"), b"x").unwrap();
        // A link in the work folder's place: nothing there is listed.
        std::os::unix::fs::symlink(&elsewhere, root.join(paths::TEMP_DIR)).unwrap();
        assert!(work_files(&root).is_empty());
        std::fs::remove_file(root.join(paths::TEMP_DIR)).unwrap();
        // A work folder of its own: its files, but not a link among them.
        let work = root.join(paths::TEMP_DIR);
        std::fs::create_dir(&work).unwrap();
        std::fs::write(work.join("3.ts"), b"x").unwrap();
        std::os::unix::fs::symlink(elsewhere.join("7.ts"), work.join("7.ts")).unwrap();
        let ids: Vec<i64> = work_files(&root).into_iter().map(|(id, _, _, _)| id).collect();
        assert_eq!(ids, vec![3]);
    }

    #[test]
    fn a_file_is_missing_only_when_its_folder_can_be_read() {
        let dir = crate::testing::tempdir();
        let root = dir.path().join("tv");
        std::fs::create_dir_all(root.join("Show")).unwrap();
        let file = root.join("Show/a.ts");
        assert_eq!(file_seen(&file, Some(&root), None), Seen::Gone);
        std::fs::write(&file, b"x").unwrap();
        assert_eq!(file_seen(&file, Some(&root), None), Seen::There);
        assert_eq!(file_seen(&file, Some(&root), Some(1)), Seen::There);
        // Another file in its place.
        assert_eq!(file_seen(&file, Some(&root), Some(2)), Seen::Gone);
        // Its show's folder gone, the root there: gone.
        std::fs::remove_dir_all(root.join("Show")).unwrap();
        assert_eq!(file_seen(&file, Some(&root), None), Seen::Gone);
        // The disk away: not known.
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(file_seen(&file, Some(&root), None), Seen::Unknown);
    }

    #[test]
    fn a_path_is_kept_relative_with_slashes_and_found_again() {
        let base = Path::new("data").join("pley");
        let file = base.join("recordings").join("The Show").join("a.ts");
        assert_eq!(kept_path(&file, &base), "recordings/The Show/a.ts");
        assert_eq!(kept_at(&base, "recordings/The Show/a.ts"), file);
        // One elsewhere stays as it is.
        let away = std::env::temp_dir().join("dvr");
        let kept = kept_path(&away, &base);
        assert_eq!((Path::new(&kept), kept_at(&base, &kept)), (away.as_path(), away.clone()));
    }

    #[test]
    fn films_are_told_by_their_categories() {
        assert!(is_film(&["Movie".to_owned()]) && is_film(&[" Films ".to_owned()]));
        assert!(!is_film(&["News".to_owned()]) && !is_film(&[]));
    }

    fn a_day_long() -> RecordingRow {
        RecordingRow {
            id: 1,
            channel_id: Some(1),
            channel_name: String::new(),
            title: String::new(),
            title_key: String::new(),
            subtitle: None,
            description: None,
            categories: None,
            season: None,
            episode: None,
            program_key: None,
            start: 1000,
            stop: 1000 + 86_400,
            padding_before: 60,
            padding_after: 180,
            state: "scheduled".into(),
            reason: None,
            conflict: false,
            library_id: None,
            path: None,
            bytes: 0,
            started_at: None,
            ended_at: None,
            created_at: 0,
            tune_channel_id: None,
            rec_start: None,
            rec_stop: None,
            root: None,
            image: None,
            file_size: None,
            file_print: None,
            work_name: None,
            item_id: None,
            cut_reason: None,
        }
    }

    #[test]
    fn a_recording_is_no_longer_than_twelve_hours() {
        let row = a_day_long();
        assert_eq!(row.window(), (940, 940 + MAX_LENGTH));
        assert_eq!(RecordingRow { stop: 2000, ..row.clone() }.window(), (940, 2180));
        // As the plan placed it, its padding trimmed.
        assert_eq!(
            RecordingRow { stop: 2000, rec_start: Some(1000), rec_stop: Some(2000), ..row }.window(),
            (1000, 2000)
        );
    }

    #[test]
    fn a_recordings_length_is_what_it_recorded_when_its_file_cant_say() {
        // An hour, 4.5 GB.
        let row = RecordingRow {
            started_at: Some(1000),
            ended_at: Some(4600),
            file_size: Some(4_500_000_000),
            ..a_day_long()
        };
        let read = |ms: Option<i64>, row: &RecordingRow| {
            let info = timed(MediaInfo { duration_ms: ms, bitrate: Some(7), ..MediaInfo::default() }, row);
            (info.duration_ms, info.bitrate)
        };
        // What the file says, a little more or less than the clock.
        for ms in [3_600_000, 3_612_000, 3_541_000] {
            assert_eq!(read(Some(ms), &row), (Some(ms), Some(7)));
        }
        // The broadcast's clock jumped on, or back, or its times can't be read.
        for ms in [Some(80_025_400), Some(3_000), None] {
            assert_eq!(read(ms, &row), (Some(3_600_000), Some(10_000_000)), "{ms:?}");
        }
        // Half of it was missed: it is that short.
        let cut = RecordingRow { reason: Some(reason::INTERRUPTED.to_owned()), ..row.clone() };
        assert_eq!(read(Some(900_000), &cut), (Some(900_000), Some(7)));
        // One from before Pley kept when it began.
        assert_eq!(read(Some(3_000), &RecordingRow { started_at: None, ..row }), (Some(3_000), Some(7)));
    }
}

//! What is wrong with this server, for Settings → Troubleshooting: a list
//! of checks, each with how it went and a reason the web app words.
//!
//! Looking costs little and disturbs nothing. Opening the page reads what
//! Pley knows already and how full its own disks are; what a library
//! folder is like comes from the last scan, since asking it wakes a
//! sleeping drive. "Check again" does look into the folders. Whatever may
//! hang (a share whose server is gone) is asked off the async workers, all
//! of it at once within [`ANSWER`], and isn't asked again until it answers.
//! Results are kept for [`FRESH`], and looked for once at a time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use pley_transcoder_api::{API_VERSION, HwAccel, TranscoderInfo, VideoCodec};
use serde::Serialize;
use serde_json::{Map, Value};

use crate::library::walk::Drive;
use crate::library::{LibraryKind, LibraryRow, drives, list_libraries};
use crate::network::{Kind, Listener};
use crate::state::AppState;
use crate::util::now;

pub mod report;
mod scrub;

/// How long what was found is answered with again.
const FRESH: Duration = Duration::from_secs(30);
/// How long the disks, folders and the database have to answer.
const ANSWER: Duration = Duration::from_secs(5);
/// A folder that hasn't answered for this long isn't just waking its drive.
const STUCK: Duration = Duration::from_secs(60);
/// Backups are made once a day: none for this long is worth a warning.
const BACKUP_OLD: i64 = 3 * 24 * 3600;
/// How long after starting Pley has had the time to back up.
const BACKUP_SOON: Duration = Duration::from_secs(3600);
/// Memory in use for a whole minute that leaves next to nothing.
const MEMORY_FULL: f64 = 95.0;

/// How a check went, the worst first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Something doesn't work.
    Error,
    /// Something works badly, or soon won't.
    Warning,
    /// Nothing wrong, but it may explain what someone sees.
    Note,
    /// It couldn't be told.
    Unknown,
    Ok,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Check {
    pub id: &'static str,
    pub status: Status,
    /// With `id`, what the web app has words for.
    pub reason: &'static str,
    /// What those words name: a size, a folder, a version.
    pub values: Map<String, Value>,
    /// The error itself, in English.
    pub detail: Option<String>,
}

impl Check {
    fn new(id: &'static str, status: Status, reason: &'static str) -> Self {
        Self { id, status, reason, values: Map::new(), detail: None }
    }

    fn with(mut self, name: &str, value: impl Into<Value>) -> Self {
        self.values.insert(name.to_owned(), value.into());
        self
    }

    fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// It didn't answer in time.
    fn unanswered(id: &'static str) -> Self {
        Self::new(id, Status::Unknown, "unanswered")
    }
}

/// What this server is, for the page's first line and the report.
#[derive(Debug, Clone, Serialize)]
pub struct Server {
    pub version: &'static str,
    pub commit: &'static str,
    pub os: &'static str,
    pub arch: &'static str,
    pub container: bool,
    pub uptime_secs: u64,
    pub transcoder_managed: bool,
    pub transcoder_version: Option<String>,
    pub ffmpeg_version: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Findings {
    /// In Unix seconds.
    pub checked_at: i64,
    /// Whether the library folders were looked into for this.
    pub folders_checked: bool,
    /// The worst first.
    pub checks: Vec<Check>,
    pub server: Server,
}

/// What a look at a library folder found.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Folder {
    Fine,
    Empty,
    Missing,
    Unreadable(String),
}

/// What may take forever to answer, asked once at a time.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Question {
    /// How much room the disk of this folder has.
    Space(PathBuf),
    /// How this library folder is.
    Folder(PathBuf),
}

pub struct Diagnostics {
    /// What was found last, and when looking for it began.
    kept: tokio::sync::Mutex<Option<(Instant, Arc<Findings>)>>,
    /// The questions still waiting for their answer, and since when.
    asked: Arc<Mutex<HashMap<Question, Instant>>>,
    /// The library folders looked into, and when.
    folders: Arc<Mutex<HashMap<PathBuf, (i64, Folder)>>>,
    /// The log is read once at a time.
    pub log_reads: Arc<tokio::sync::Semaphore>,
}

impl Default for Diagnostics {
    fn default() -> Self {
        Self {
            kept: Default::default(),
            asked: Default::default(),
            folders: Default::default(),
            log_reads: Arc::new(tokio::sync::Semaphore::new(1)),
        }
    }
}

/// A question being asked, given up when dropped.
struct Asking {
    asked: Arc<Mutex<HashMap<Question, Instant>>>,
    question: Question,
}

impl Drop for Asking {
    fn drop(&mut self) {
        self.asked.lock().remove(&self.question);
    }
}

impl Diagnostics {
    /// What is wrong with the server: found now when `again` (the library
    /// folders looked into), else at most [`FRESH`] ago.
    pub async fn findings(&self, state: &AppState, again: bool) -> Arc<Findings> {
        let wanted = Instant::now();
        let mut kept = self.kept.lock().await;
        if let Some((began, found)) = &*kept {
            // Someone else may have asked for the same while this waited.
            let enough = if again { *began >= wanted && found.folders_checked } else { began.elapsed() < FRESH };
            if enough {
                return found.clone();
            }
        }
        let began = Instant::now();
        let found = Arc::new(self.find(state, again).await);
        *kept = Some((began, found.clone()));
        found
    }

    /// Has what is wrong found again when it is next asked for.
    pub async fn outdate(&self) {
        *self.kept.lock().await = None;
    }

    async fn find(&self, state: &AppState, look: bool) -> Findings {
        let info = state.transcoder.info();
        let deadline = tokio::time::Instant::now() + ANSWER;
        let (libraries, mut space, live, backups, network) = tokio::join!(
            self.libraries(state, look, deadline),
            self.disks(state, deadline),
            live_tv(state, deadline),
            backups(state, deadline),
            network(state, deadline),
        );
        let mut checks = vec![database(state)];
        checks.extend(transcoder(state, info.as_ref()));
        checks.extend(hardware(state, info.as_ref()));
        checks.append(&mut space);
        checks.extend(libraries);
        checks.extend(live);
        checks.extend(backups);
        checks.extend(network);
        checks.extend(memory(state));
        checks.push(match state.two_step.can_set_up() {
            true => Check::new("secret_key", Status::Ok, "ok"),
            false => Check::new("secret_key", Status::Error, "unusable"),
        });
        checks.sort_by_key(|check| check.status);
        Findings {
            checked_at: now(),
            folders_checked: look,
            checks,
            server: Server {
                version: crate::VERSION,
                commit: crate::COMMIT,
                os: std::env::consts::OS,
                arch: std::env::consts::ARCH,
                container: crate::network::in_container(),
                uptime_secs: state.started_at.elapsed().as_secs(),
                transcoder_managed: state.transcoder.is_managed(),
                transcoder_version: info.as_ref().map(|i| i.version.clone()),
                ffmpeg_version: info.and_then(|i| i.capabilities.ffmpeg_version),
            },
        }
    }

    /// The answer to `question` if it comes before `deadline`. One still
    /// waiting for its answer isn't asked again.
    async fn ask<T: Send + 'static>(
        &self,
        question: Question,
        deadline: tokio::time::Instant,
        answer: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        {
            let mut asked = self.asked.lock();
            if asked.contains_key(&question) {
                return None;
            }
            asked.insert(question.clone(), Instant::now());
        }
        // Given up only once answered, however long this waited for it.
        let asking = Asking { asked: self.asked.clone(), question };
        let answer = tokio::task::spawn_blocking(move || {
            let answer = answer();
            drop(asking);
            answer
        });
        tokio::time::timeout_at(deadline, answer).await.ok()?.ok()
    }

    /// Whether `question` has waited for its answer for longer than a drive
    /// takes to wake.
    fn stuck(&self, question: &Question) -> bool {
        self.asked.lock().get(question).is_some_and(|since| since.elapsed() >= STUCK)
    }

    /// How full the disks Pley writes to are. A transcoder elsewhere keeps
    /// its files there.
    async fn disks(&self, state: &AppState, deadline: tokio::time::Instant) -> Vec<Check> {
        let data = state.config.data_dir.clone();
        let transcodes = state.transcoder.is_managed().then(|| state.config.transcode_dir.clone());
        let ask = |path: PathBuf| self.ask(Question::Space(path.clone()), deadline, move || space(&path));
        let (data_space, transcodes_space) = tokio::join!(ask(data.clone()), async {
            match transcodes.clone().filter(|dir| *dir != data) {
                Some(dir) => ask(dir).await,
                None => Some(None),
            }
        });
        let mut checks = Vec::new();
        let places = [("data", Some(data), data_space), ("transcodes", transcodes, transcodes_space)];
        for (place, path, space) in places {
            let Some(path) = path.map(|path| path.to_string_lossy().into_owned()) else { continue };
            let (free, total, volume) = match space {
                Some(Some(space)) => space,
                // The system won't say.
                Some(None) => continue,
                None => {
                    checks.push(Check::unanswered("disk").with("place", place).with("path", path));
                    continue;
                }
            };
            if place == "transcodes"
                && volume.is_some()
                && matches!(data_space, Some(Some((.., data_volume))) if data_volume == volume)
            {
                continue;
            }
            let (status, reason) = room(free, total);
            checks.push(
                Check::new("disk", status, reason)
                    .with("place", place)
                    .with("path", path)
                    .with("free", free)
                    .with("total", total),
            );
        }
        if let Some((folder, reason)) = &state.config.transcode_dir_problem {
            checks.push(
                Check::new("transcode_folder", Status::Warning, "unusable")
                    .with("path", folder.to_string_lossy())
                    .with("used", state.config.transcode_dir.to_string_lossy())
                    .detail(reason),
            );
        }
        checks
    }

    /// The libraries' folders and scans, whether Pley hears of changes in
    /// them, and whether their movies can get details.
    async fn libraries(&self, state: &AppState, look: bool, deadline: tokio::time::Instant) -> Vec<Check> {
        let libraries = match tokio::time::timeout_at(deadline, list_libraries(&state.db)).await {
            Ok(Ok(libraries)) => libraries,
            Ok(Err(err)) => {
                return vec![Check::new("libraries", Status::Error, "unlisted").detail(err.to_string())];
            }
            Err(_) => return vec![Check::unanswered("libraries")],
        };
        if libraries.is_empty() {
            return vec![Check::new("libraries", Status::Note, "none")];
        }
        if look {
            let mut folders: Vec<_> = libraries.iter().flat_map(LibraryRow::paths).map(|path| (path, None)).collect();
            for library in &libraries {
                let away = state.scanner.trouble(library.id).1.map(|unreached| unreached.drives).unwrap_or_default();
                if away.is_empty() {
                    continue;
                }
                let recorded = tokio::time::timeout_at(deadline, drives::recorded(&state.db, library)).await;
                let Ok(Ok(recorded)) = recorded else { continue };
                folders.extend(away.into_iter().filter_map(|path| {
                    let drive = *recorded.drives.get(&path)?;
                    Some((path, Some((drive, library.kind()))))
                }));
            }
            let looks = folders.into_iter().map(|(folder, drive)| self.look_into(folder, drive, deadline));
            futures::future::join_all(looks).await;
        }
        let mut checks = Vec::new();
        let mut unseen = false;
        for library in &libraries {
            let (failed, unreached) = state.scanner.trouble(library.id);
            if let Some((at, error)) = failed {
                checks.push(
                    Check::new("libraries", Status::Error, "scan_failed")
                        .with("library", &*library.name)
                        .with("at", at)
                        .detail(error),
                );
            }
            let scanned = unreached.is_some();
            let unreached = unreached.unwrap_or_default();
            // Then the drives within them that were away.
            let drives = unreached.drives.iter().cloned().map(|drive| (drive, true));
            for (folder, drive) in library.paths().into_iter().map(|folder| (folder, false)).chain(drives) {
                let name = |check: Check| {
                    check.with("library", &*library.name).with("folder", folder.to_string_lossy().into_owned())
                };
                // A drive that isn't there can be forgotten, which its
                // library's id is for.
                let gone = |check: Check| match drive {
                    true => name(check).with("library_id", library.id),
                    false => name(check),
                };
                let question = Question::Folder(folder.clone());
                if self.asked.lock().contains_key(&question) {
                    checks.push(name(match self.stuck(&question) {
                        true => Check::new("libraries", Status::Error, "stuck"),
                        false => Check::new("libraries", Status::Note, "asleep"),
                    }));
                    continue;
                }
                // Whichever saw it last: the scan, or a look.
                let looked = self.folders.lock().get(&folder).filter(|(at, _)| *at >= unreached.at).cloned();
                unseen |= !scanned && looked.is_none();
                match looked {
                    Some((_, Folder::Missing)) => {
                        checks.push(gone(Check::new("libraries", Status::Error, "missing")));
                    }
                    Some((_, Folder::Unreadable(why))) => {
                        checks.push(name(Check::new("libraries", Status::Error, "unreadable")).detail(why));
                    }
                    Some((_, Folder::Empty)) => {
                        if held_media(state, library.id, &folder, deadline).await {
                            checks.push(gone(Check::new("libraries", Status::Error, "empty")));
                        }
                    }
                    None if drive || unreached.offline.contains(&folder) => {
                        let check = Check::new("libraries", Status::Error, "offline").with("at", unreached.at);
                        checks.push(gone(check));
                    }
                    // Back since. What can't be read on it is counted with
                    // its library folder's.
                    Some((_, Folder::Fine)) if drive => {}
                    // A look opens the folder itself, not those within it.
                    None | Some((_, Folder::Fine)) => {
                        let within = unreached.unreadable.iter().filter(|path| path.starts_with(&folder));
                        let count = within.count();
                        if count > 0 {
                            let check = Check::new("libraries", Status::Warning, "partly_unreadable")
                                .with("count", count)
                                .with("at", unreached.at);
                            checks.push(name(check));
                        }
                    }
                }
            }
        }
        if checks.is_empty() {
            // What scans found is forgotten when Pley restarts, the first
            // thing people try: until the next one, nothing is known.
            checks.push(if unseen {
                Check::new("libraries", Status::Unknown, "unseen")
            } else {
                let folders: usize = libraries.iter().map(|library| library.paths().len()).sum();
                Check::new("libraries", Status::Ok, "ok").with("count", folders)
            });
        }
        let settings = state.settings.get();
        let problems = state.watcher.problems();
        checks.push(if !settings.watch_libraries {
            Check::new("watching", Status::Note, "off")
        } else if problems.is_empty() {
            Check::new("watching", Status::Ok, "ok")
        } else {
            Check::new("watching", Status::Warning, "failed").detail(problems.join("\n"))
        });
        if settings.tmdb_api_key.trim().is_empty() && libraries.iter().any(|library| library.kind == "movies") {
            checks.push(Check::new("metadata", Status::Note, "no_tmdb_key"));
        }
        for name in state.metadata.refused_keys() {
            checks.push(Check::new("metadata", Status::Warning, "key_refused").with("name", name));
        }
        checks
    }

    /// Looks into a library folder, or that of a `drive` within one, and
    /// keeps what it is like, also when the answer comes after `deadline`.
    async fn look_into(&self, folder: PathBuf, drive: Option<(Drive, LibraryKind)>, deadline: tokio::time::Instant) {
        let folders = self.folders.clone();
        let question = Question::Folder(folder.clone());
        self.ask(question, deadline, move || {
            let found = folder_at(&folder);
            // Something other than its drive is there (a new disk's
            // `lost+found`, a marker file): what the scan said still holds.
            let without = |(drive, kind): &(Drive, LibraryKind)| drives::is_gone(&folder, drive, *kind);
            if found == Folder::Fine && drive.as_ref().is_some_and(without) {
                folders.lock().remove(&folder);
                return;
            }
            folders.lock().insert(folder, (now(), found));
        })
        .await;
    }
}

/// How the folder at `path` is.
fn folder_at(path: &Path) -> Folder {
    let unreadable = |err: std::io::Error| match err.kind() {
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory => Folder::Missing,
        _ => Folder::Unreadable(err.to_string()),
    };
    match std::fs::read_dir(path) {
        Ok(mut entries) => match entries.next() {
            Some(Ok(_)) => Folder::Fine,
            Some(Err(err)) => unreadable(err),
            None => Folder::Empty,
        },
        Err(err) => unreadable(err),
    }
}

/// Whether the library has files that were in `folder`.
async fn held_media(state: &AppState, library: i64, folder: &Path, deadline: tokio::time::Instant) -> bool {
    let start = format!("{}{}", crate::util::path_str(folder).trim_end_matches(['/', '\\']), std::path::MAIN_SEPARATOR);
    let held = sqlx::query_scalar::<_, bool>(
        "SELECT EXISTS (SELECT 1 FROM media_files WHERE library_id = ? AND substr(path, 1, length(?)) = ?)",
    )
    .bind(library)
    .bind(&start)
    .bind(&start)
    .fetch_one(&state.db.read);
    matches!(tokio::time::timeout_at(deadline.max(tokio::time::Instant::now() + ANSWER / 5), held).await, Ok(Ok(true)))
}

/// Whether `free` bytes of `total` are enough: little of a large disk is
/// still a lot, and of a small one, not much is needed.
fn room(free: u64, total: u64) -> (Status, &'static str) {
    const GB: u64 = 1024 * 1024 * 1024;
    if free < GB.min(total / 50) {
        (Status::Error, "full")
    } else if free < (5 * GB).min(total / 10) {
        (Status::Warning, "low")
    } else {
        (Status::Ok, "ok")
    }
}

/// The free and total bytes of the disk `path` is on, and which disk that
/// is (if known); `None` when the system won't say.
#[cfg(unix)]
fn space(path: &Path) -> Option<(u64, u64, Option<u64>)> {
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::fs::MetadataExt;
    let device = path.metadata().ok()?.dev();
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is a valid output buffer for statvfs(3).
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated path and a valid buffer.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    #[allow(clippy::unnecessary_cast, reason = "32 bits wide on some systems")]
    let (unit, free, total) = (stat.f_frsize as u64, stat.f_bavail as u64, stat.f_blocks as u64);
    Some((free.saturating_mul(unit), total.saturating_mul(unit), Some(device)))
}

#[cfg(windows)]
fn space(path: &Path) -> Option<(u64, u64, Option<u64>)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeInformationW, GetVolumePathNameW};
    let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let (mut free, mut total) = (0, 0);
    // SAFETY: a NUL-terminated path, and numbers to write to.
    if unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } == 0 {
        return None;
    }
    let (mut root, mut serial) = ([0u16; 1024], 0u32);
    // SAFETY: NUL-terminated paths (the second is written by the first
    // call), a buffer of the length given, and a number to write to.
    let known = unsafe {
        GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) != 0
            && GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                &mut serial,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            ) != 0
    };
    Some((free, total, known.then(|| u64::from(serial))))
}

fn database(state: &AppState) -> Check {
    let health = state.backups.health();
    match (health.ok, health.problem) {
        (Some(true), _) => Check::new("database", Status::Ok, "ok"),
        (Some(false), problem) => Check::new("database", Status::Error, "damaged").detail(problem.unwrap_or_default()),
        (None, _) => Check::new("database", Status::Unknown, "checking"),
    }
}

fn transcoder(state: &AppState, info: Option<&TranscoderInfo>) -> Vec<Check> {
    let check = |status, reason| Check::new("transcoder", status, reason);
    let Some(info) = info else {
        return vec![match state.transcoder.last_error() {
            Some(err) => check(Status::Error, "down").detail(err),
            // Its tests of the graphics card take a while.
            None => check(Status::Unknown, "starting"),
        }];
    };
    let mut checks = Vec::new();
    if !info.capabilities.ffmpeg_available || !info.capabilities.ffprobe_available {
        checks.push(check(Status::Error, "no_ffmpeg"));
    }
    if info.api_version != API_VERSION {
        checks.push(check(Status::Error, "other_api").with("version", &*info.version));
    } else if state.transcoder.is_managed() && info.version != crate::VERSION {
        checks.push(
            check(Status::Warning, "other_version").with("version", &*info.version).with("server", crate::VERSION),
        );
    }
    if checks.is_empty() {
        checks.push(check(Status::Ok, "ok").with("version", &*info.version));
    }
    checks
}

/// What converts video, and whether it is what was chosen.
fn hardware(state: &AppState, info: Option<&TranscoderInfo>) -> Option<Check> {
    let settings = state.settings.get();
    let check = |status, reason| Check::new("hardware", status, reason);
    if !settings.transcode_video {
        return Some(check(Status::Note, "video_off"));
    }
    let caps = &info.filter(|info| info.capabilities.ffmpeg_available)?.capabilities;
    let chosen = settings.hwaccel;
    let name = crate::settings::accel_name(chosen);
    let os = state.transcoder.is_managed().then_some(std::env::consts::OS);
    if let Some(problem) = crate::settings::hwaccel_problem(chosen, os, Some(caps)) {
        return Some(check(Status::Warning, "unavailable").with("name", name).detail(problem));
    }
    Some(match (chosen, crate::settings::picked_encoder(caps, VideoCodec::H264, chosen, false)) {
        (HwAccel::None, _) => check(Status::Ok, "software"),
        (HwAccel::Vulkan, _) => check(Status::Ok, "ok").with("name", name),
        (_, Some(encoder)) if encoder.hardware => {
            check(Status::Ok, "ok").with("name", crate::settings::accel_name(encoder.accel))
        }
        // Docker keeps the graphics card from a container it isn't given to.
        _ if os.is_some() && crate::network::in_container() => check(Status::Note, "none_in_container"),
        _ => check(Status::Note, "none_found"),
    })
}

async fn live_tv(state: &AppState, deadline: tokio::time::Instant) -> Vec<Check> {
    let sources = match tokio::time::timeout_at(deadline, state.live.sources()).await {
        Ok(Ok(sources)) => sources,
        // The database's trouble, which has a check of its own.
        _ => return vec![Check::unanswered("live_tv")],
    };
    let mut checks = Vec::new();
    let enabled = sources.iter().filter(|source| source.enabled);
    for source in enabled.clone() {
        for (error, reason) in [(&source.channels_error, "channels"), (&source.guide_error, "guide")] {
            if let Some(error) = error.as_deref().filter(|error| !error.is_empty()) {
                checks.push(Check::new("live_tv", Status::Warning, reason).with("source", &*source.name).detail(error));
            }
        }
    }
    let count = enabled.count();
    if checks.is_empty() && count > 0 {
        checks.push(Check::new("live_tv", Status::Ok, "ok").with("count", count));
    }
    checks
}

async fn backups(state: &AppState, deadline: tokio::time::Instant) -> Option<Check> {
    let Ok(backups) = tokio::time::timeout_at(deadline, state.backups.list()).await else {
        return Some(Check::unanswered("backups"));
    };
    let had_time = state.started_at.elapsed() >= BACKUP_SOON;
    match backups.first() {
        Some(last) if had_time && now() - last.created_at > BACKUP_OLD => {
            Some(Check::new("backups", Status::Warning, "old").with("at", last.created_at))
        }
        Some(last) => Some(Check::new("backups", Status::Ok, "ok").with("at", last.created_at)),
        None => had_time.then(|| Check::new("backups", Status::Warning, "none")),
    }
}

/// Whether Pley listens where it should. Whether it can be reached from
/// outside isn't looked at: only something outside can tell.
async fn network(state: &AppState, deadline: tokio::time::Instant) -> Vec<Check> {
    use crate::network::{adapters, in_container, on_container_network};
    let listeners = state.network.listeners();
    let mut checks = listening(&listeners);
    if in_container() {
        let adapters = tokio::time::timeout_at(deadline, tokio::task::spawn_blocking(adapters)).await;
        if matches!(adapters, Ok(Ok(adapters)) if on_container_network(true, &adapters)) {
            checks.push(Check::new("network", Status::Note, "container_network"));
        }
    }
    if checks.is_empty() && !listeners.is_empty() {
        checks.push(Check::new("network", Status::Ok, "ok"));
    }
    checks
}

/// What is wrong with where Pley listens.
fn listening(listeners: &[Listener]) -> Vec<Check> {
    let mut checks: Vec<Check> = listeners
        .iter()
        .filter_map(|listener| {
            let error = listener.error.as_deref()?;
            let check = Check::new("network", Status::Warning, "not_listening");
            Some(check.with("address", listener.address.to_string()).detail(error))
        })
        .collect();
    let mut web = listeners.iter().filter(|listener| listener.kind == Kind::Web).peekable();
    if web.peek().is_some() && web.all(|listener| listener.address.ip().is_loopback()) {
        checks.push(Check::new("network", Status::Note, "this_computer_only"));
    }
    checks
}

fn memory(state: &AppState) -> Option<Check> {
    let used = state.resources.memory_used(Duration::from_secs(60))?;
    let (status, reason) = if used > MEMORY_FULL { (Status::Warning, "full") } else { (Status::Ok, "ok") };
    Some(Check::new("memory", status, reason).with("percent", used.round() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disk_is_low_by_its_size() {
        const GB: u64 = 1 << 30;
        for (free, total, status) in [
            (400 * GB, 4000 * GB, Status::Ok),
            (6 * GB, 4000 * GB, Status::Ok),
            (4 * GB, 4000 * GB, Status::Warning),
            (GB / 2, 4000 * GB, Status::Error),
            // A small board's card.
            (3 * GB, 16 * GB, Status::Ok),
            (GB, 16 * GB, Status::Warning),
            (GB / 4, 16 * GB, Status::Error),
            (0, 0, Status::Ok),
        ] {
            assert_eq!(room(free, total).0, status, "{free} of {total}");
        }
    }

    #[test]
    fn folders_say_how_they_are() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(folder_at(dir.path()), Folder::Empty);
        std::fs::write(dir.path().join("a"), "").unwrap();
        assert_eq!(folder_at(dir.path()), Folder::Fine);
        assert_eq!(folder_at(&dir.path().join("missing")), Folder::Missing);
        let (free, total, volume) = space(dir.path()).unwrap();
        assert!(free <= total && total > 0);
        assert_eq!(space(&dir.path().join(".")).unwrap().2, volume);
        assert!(space(&dir.path().join("missing")).is_none());
    }

    /// A folder that hangs is asked once, and its answer is kept when it
    /// comes late.
    #[tokio::test]
    async fn what_hangs_is_not_asked_again() {
        let diagnostics = Diagnostics::default();
        let question = || Question::Folder("nas".into());
        let (release, held) = std::sync::mpsc::channel::<()>();
        let soon = || tokio::time::Instant::now() + Duration::from_millis(50);
        assert!(diagnostics.ask(question(), soon(), move || held.recv().is_ok()).await.is_none());
        assert!(diagnostics.ask(question(), soon(), || panic!("asked again")).await.is_none());
        assert!(!diagnostics.stuck(&question()));
        assert_eq!(diagnostics.ask(Question::Folder("other".into()), soon(), || 1).await, Some(1));
        release.send(()).unwrap();
        while !diagnostics.asked.lock().is_empty() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(diagnostics.ask(question(), soon(), || 2).await, Some(2));
    }
}

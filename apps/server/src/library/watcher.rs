//! Automatic rescans: debounced filesystem notifications plus a periodic timer
//! (for network shares where notifications are unreliable). A library whose
//! last scan failed is tried again after a growing delay
//! ([`super::scanner::ScanFailures`]).
//!
//! A notification rescans only where it changed ([`super::scope`]); the
//! periodic scan, and a burst of more changes than notifications are sure to
//! carry, rescan the whole library.
//!
//! A library is rescanned once it goes quiet, so a file still being copied
//! isn't read half-way. One that keeps changing (a long copy, a download)
//! has the titles that no longer do rescanned meanwhile
//! ([`Changes::take_settled`]), which adds and updates titles and takes
//! none away.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use parking_lot::Mutex;
use tokio::sync::mpsc;

use super::scanner::Scanner;
use super::scope::MOST_PATHS;
use super::walk::is_subtitle_folder;
use super::{LibraryRow, get_library, list_libraries};
use crate::db::Db;
use crate::settings::SettingsStore;

const QUIET_PERIOD: Duration = Duration::from_secs(10);
/// How long changes wait for the whole library to go quiet before the
/// titles that are quiet are rescanned without the others.
const LONGEST_WAIT: Duration = Duration::from_secs(5 * 60);

/// What the file system says.
#[derive(Debug)]
enum Notice {
    /// Something changed at this path.
    Changed(PathBuf),
    /// Notifications were lost (under these paths; anywhere when none).
    Missed(Vec<PathBuf>),
}

/// What changed in a library since it was last rescanned.
#[derive(Debug)]
struct Changes {
    /// When the wait began, and the last change.
    since: Instant,
    last: Instant,
    /// The paths that changed; `None`: anything may have.
    paths: Option<BTreeSet<PathBuf>>,
    /// What changed directly in the library's folders: titles' folders, and
    /// files of the library folder's own.
    entries: HashMap<PathBuf, Entry>,
}

/// An entry of a library folder, or something in it, that changed.
#[derive(Debug)]
struct Entry {
    last: Instant,
    /// Something in it changed: it is a folder.
    folder: bool,
}

impl Changes {
    fn new(at: Instant) -> Self {
        Self { since: at, last: at, paths: Some(BTreeSet::new()), entries: HashMap::new() }
    }

    /// `path`, in the library folder `root`, changed.
    fn add(&mut self, root: &Path, path: PathBuf) {
        let mut names = path.strip_prefix(root).into_iter().flat_map(Path::components);
        if let Some(name) = names.next() {
            let entry = self.entries.entry(root.join(name)).or_insert(Entry { last: self.last, folder: false });
            entry.last = self.last;
            // Subtitles beside the library folder's own files are theirs.
            let own = name.as_os_str().to_str().is_some_and(is_subtitle_folder);
            entry.folder |= names.next().is_some() && !own;
        }
        if let Some(paths) = &mut self.paths {
            paths.insert(path);
            if paths.len() > MOST_PATHS {
                self.paths = None;
            }
        }
    }

    /// What is quiet at `now` of a library whose changes have waited
    /// [`LONGEST_WAIT`], to be rescanned without the rest: titles' folders
    /// each on its own, and the files of the library folder's own (with
    /// folders moved in whole) together, as they are rescanned. Given once,
    /// unless it changes again; the rescan of the library once it is quiet
    /// looks at it with the rest.
    fn take_settled(&mut self, now: Instant) -> Vec<PathBuf> {
        if now.duration_since(self.since) < LONGEST_WAIT {
            return Vec::new();
        }
        let quiet = |entry: &Entry| now.duration_since(entry.last) >= QUIET_PERIOD;
        let own_quiet = self.entries.values().filter(|entry| !entry.folder).all(quiet);
        let settled: Vec<PathBuf> = self
            .entries
            .iter()
            .filter(|(_, entry)| quiet(entry) && (entry.folder || own_quiet))
            .map(|(path, _)| path.clone())
            .take(MOST_PATHS)
            .collect();
        // None: looked at again in a while, not at every change.
        self.since = if settled.is_empty() { self.since + QUIET_PERIOD } else { now };
        for entry in &settled {
            self.entries.remove(entry);
        }
        settled
    }
}

pub struct LibraryWatcher {
    db: Db,
    scanner: Arc<Scanner>,
    settings: Arc<SettingsStore>,
    watcher: Mutex<Option<RecommendedWatcher>>,
    roots: Arc<Mutex<Vec<(PathBuf, i64)>>>,
    /// Why folders aren't watched, though they should be.
    problems: Mutex<Vec<String>>,
    tx: mpsc::UnboundedSender<Notice>,
}

impl LibraryWatcher {
    pub fn new(db: Db, scanner: Arc<Scanner>, settings: Arc<SettingsStore>) -> Arc<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        let watcher = Arc::new(Self {
            db,
            scanner,
            settings,
            watcher: Mutex::new(None),
            roots: Arc::default(),
            problems: Mutex::default(),
            tx,
        });
        tokio::spawn(watcher.clone().debounce(rx));
        tokio::spawn(watcher.clone().periodic());
        watcher
    }

    /// Why library folders aren't watched, though they should be: one for
    /// each folder, or one for them all.
    pub fn problems(&self) -> Vec<String> {
        self.problems.lock().clone()
    }

    /// Re-read the library list and (re)arm filesystem watches.
    pub async fn reload(&self) {
        let libraries = match list_libraries(&self.db).await {
            Ok(libs) => libs,
            Err(err) => {
                tracing::warn!("cannot load libraries for watching: {err}");
                return;
            }
        };
        let roots: Vec<(PathBuf, i64)> =
            libraries.iter().flat_map(|l| l.paths().into_iter().map(move |p| (p, l.id))).collect();
        *self.roots.lock() = roots.clone();

        // notify's watcher on Windows wakes ten times a second for as long
        // as it lives: none without folders to watch.
        if !self.settings.get().watch_libraries || roots.is_empty() {
            *self.watcher.lock() = None;
            self.problems.lock().clear();
            return;
        }
        let tx = self.tx.clone();
        let created = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(event) = res {
                if event.need_rescan() {
                    let _ = tx.send(Notice::Missed(event.paths));
                    return;
                }
                if matches!(event.kind, notify::EventKind::Access(_)) {
                    return;
                }
                for path in event.paths {
                    let _ = tx.send(Notice::Changed(path));
                }
            }
        });
        let mut watcher = match created {
            Ok(w) => w,
            Err(err) => {
                tracing::warn!("file watching unavailable: {err}");
                *self.problems.lock() = vec![err.to_string()];
                return;
            }
        };
        let mut problems = Vec::new();
        // A folder several libraries have is watched once.
        for root in roots.iter().map(|(root, _)| root).collect::<BTreeSet<_>>() {
            if let Err(err) = watcher.watch(root, RecursiveMode::Recursive) {
                tracing::warn!("cannot watch {}: {err}", root.display());
                problems.push(format!("{}: {err}", root.display()));
            }
        }
        *self.problems.lock() = problems;
        *self.watcher.lock() = Some(watcher);
    }

    async fn debounce(self: Arc<Self>, mut rx: mpsc::UnboundedReceiver<Notice>) {
        let mut pending: HashMap<i64, Changes> = HashMap::new();
        loop {
            tokio::select! {
                notice = rx.recv() => {
                    let Some(notice) = notice else { break };
                    note(&mut pending, &self.roots.lock(), notice, Instant::now());
                }
                // A look every second while a library waits for its quiet
                // period; with none waiting, nothing to look at until a
                // change comes.
                _ = tokio::time::sleep(Duration::from_secs(1)), if !pending.is_empty() => {}
            }
            let now = Instant::now();
            let due: Vec<i64> = pending
                .iter()
                .filter(|(_, changes)| {
                    now.duration_since(changes.last) >= QUIET_PERIOD
                        || now.duration_since(changes.since) >= LONGEST_WAIT
                })
                .map(|(id, _)| *id)
                .collect();
            let interval = self.settings.get().scan_interval_minutes as i64 * 60;
            for id in due {
                let Some(changes) = pending.get_mut(&id) else { continue };
                let quiet = now.duration_since(changes.last) >= QUIET_PERIOD;
                // Try again once the running scan finished, or once a library
                // whose last scan failed has waited.
                if self.scanner.is_scanning(id) || self.scanner.backing_off(id, interval) {
                    if quiet {
                        (changes.since, changes.last) = (now, now);
                    }
                    continue;
                }
                if !quiet {
                    let settled = changes.take_settled(now);
                    if !settled.is_empty() {
                        tracing::info!(
                            "library {id} keeps changing: rescanning the {} places in it that don't",
                            settled.len()
                        );
                        self.scanner.enqueue_settled(id, settled);
                    }
                    continue;
                }
                let Some(changes) = pending.remove(&id) else { continue };
                match changes.paths {
                    Some(paths) => {
                        tracing::info!("changes detected in library {id} at {} paths, rescanning there", paths.len());
                        self.scanner.enqueue_changes(id, paths.into_iter().collect());
                    }
                    None => {
                        tracing::info!("changes detected in library {id}, rescanning");
                        self.scanner.enqueue(id, false);
                    }
                }
            }
        }
    }

    async fn periodic(self: Arc<Self>) {
        let mut tick = tokio::time::interval(Duration::from_secs(60));
        loop {
            tick.tick().await;
            let interval = self.settings.get().scan_interval_minutes as i64 * 60;
            if interval == 0 {
                continue;
            }
            let Ok(libraries) = list_libraries(&self.db).await else { continue };
            self.scan_due(libraries, interval).await;
        }
    }

    /// Queues the periodic scans that are due of `libraries`, as they were
    /// when listed.
    pub(crate) async fn scan_due(&self, libraries: Vec<LibraryRow>, interval: i64) {
        for lib in libraries {
            // A failed scan leaves `walked_at` as it was: the scanner
            // spaces out the next tries.
            if !self.scanner.due(&lib, interval) || self.scanner.is_scanning(lib.id) {
                continue;
            }
            // Its scan may have ended since it was listed: with none under
            // way, the library as it is now says when the last one was.
            if let Ok(Some(lib)) = get_library(&self.db, lib.id).await
                && self.scanner.due(&lib, interval)
            {
                self.scanner.enqueue(lib.id, false);
            }
        }
    }
}

/// Notes `notice`, come `at`, in the changes `pending` for the libraries of
/// `roots`: a change waits for its library to go quiet again.
fn note(pending: &mut HashMap<i64, Changes>, roots: &[(PathBuf, i64)], notice: Notice, at: Instant) {
    fn changes(pending: &mut HashMap<i64, Changes>, id: i64, at: Instant) -> &mut Changes {
        let changes = pending.entry(id).or_insert_with(|| Changes::new(at));
        changes.last = at;
        changes
    }
    match notice {
        // A recording being written (`.pley-recordings`) changes every
        // moment for hours: its library would never go quiet. It is scanned
        // when it is moved into the library.
        Notice::Changed(path) if path.components().any(|c| c.as_os_str() == crate::livetv::paths::TEMP_DIR) => {}
        Notice::Changed(path) => {
            for (id, root) in holders(roots, &path) {
                changes(pending, id, at).add(root, path.clone());
            }
        }
        Notice::Missed(paths) if paths.is_empty() => {
            let mut ids: Vec<i64> = roots.iter().map(|(_, id)| *id).collect();
            ids.sort_unstable();
            ids.dedup();
            for id in ids {
                changes(pending, id, at).paths = None;
            }
        }
        Notice::Missed(paths) => {
            for path in paths {
                for id in holders(roots, &path).into_keys() {
                    changes(pending, id, at).paths = None;
                }
            }
        }
    }
}

/// The libraries a changed path is in, each with its folder that holds the
/// path: the deepest, as a library's folders can be nested. Libraries can
/// share a folder, or have one inside another's.
fn holders<'a>(roots: &'a [(PathBuf, i64)], path: &Path) -> BTreeMap<i64, &'a Path> {
    let mut holders: BTreeMap<i64, &Path> = BTreeMap::new();
    for (root, id) in roots.iter().filter(|(root, _)| path.starts_with(root)) {
        let deepest = holders.entry(*id).or_insert(root);
        // Both hold the path: one is inside the other.
        if root.starts_with(&deepest) {
            *deepest = root;
        }
    }
    holders
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_go_to_every_library_that_holds_them_whatever_the_order() {
        let movies = (PathBuf::from("/media/movies"), 1);
        let kids = (PathBuf::from("/media/movies/kids"), 2);
        let also_kids = (PathBuf::from("/media/movies/kids"), 3);
        // The third has the folder around it too: the deepest is the one.
        let all = (PathBuf::from("/media/movies"), 3);
        let mut roots = [movies, kids, also_kids, all];
        for _ in 0..2 {
            let held = |path: &str| {
                let held = holders(&roots, Path::new(path)).into_iter();
                held.map(|(id, root)| (id, root.to_str().unwrap().to_owned())).collect::<Vec<_>>()
            };
            let own = |id: i64, root: &str| (id, root.to_owned());
            assert_eq!(
                held("/media/movies/kids/Up (2009)/Up.mkv"),
                [own(1, "/media/movies"), own(2, "/media/movies/kids"), own(3, "/media/movies/kids")]
            );
            assert_eq!(held("/media/movies/Heat (1995).mkv"), [own(1, "/media/movies"), own(3, "/media/movies")]);
            assert_eq!(held("/media/movies-4k/Heat (1995).mkv"), []);
            assert_eq!(held("/media/music/Song.mp3"), []);
            roots.reverse();
        }
    }

    #[test]
    fn a_change_waits_in_each_library_that_shares_the_folder() {
        let roots = [(PathBuf::from("/media/movies"), 1), (PathBuf::from("/media/movies/kids"), 2)];
        let at = Instant::now();
        let mut pending = HashMap::new();
        let film = PathBuf::from("/media/movies/kids/Up (2009)/Up.mkv");
        note(&mut pending, &roots, Notice::Changed(film.clone()), at);
        for (id, entry) in [(1, "/media/movies/kids"), (2, "/media/movies/kids/Up (2009)")] {
            let changes = &pending[&id];
            assert_eq!(changes.paths, Some(BTreeSet::from([film.clone()])), "library {id}");
            assert!(changes.entries[Path::new(entry)].folder, "library {id}: {:?}", changes.entries);
        }
        note(&mut pending, &roots, Notice::Missed(vec![PathBuf::from("/media/movies/kids")]), at);
        assert!(pending[&1].paths.is_none() && pending[&2].paths.is_none());
    }

    #[tokio::test]
    async fn a_library_whose_first_scan_a_restart_cut_short_is_scanned_as_the_server_starts() {
        let dir = crate::testing::tempdir();
        let mut config = crate::config::Config::for_data_dir(dir.path());
        config.transcoder_path = Some(dir.path().join("no-transcoder-in-tests"));
        let db = Db::open(&config.db_path()).await.unwrap();
        sqlx::query(
            "INSERT INTO libraries (id, name, kind, paths, created_at) VALUES (1, 'Movies', 'movies', '[]', 0)",
        )
        .execute(&db.write)
        .await
        .unwrap();
        db.close().await;

        let state = crate::state::AppState::init(config).await.unwrap();
        for _ in 0..400 {
            if get_library(&state.db, 1).await.unwrap().unwrap().walked_at.is_some() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("it wasn't scanned");
    }

    #[test]
    fn changes_are_kept_by_library_until_there_are_too_many_to_trust() {
        let roots = [(PathBuf::from("/media/movies"), 1), (PathBuf::from("/media/tv"), 2)];
        let start = Instant::now();
        let mut pending = HashMap::new();
        let changed = |path: &str| Notice::Changed(PathBuf::from(path));
        note(&mut pending, &roots, changed("/media/movies/Film (2001)/Film (2001).mkv"), start);
        note(&mut pending, &roots, changed("/media/movies/Film (2001)/Film (2001).en.srt"), start);
        note(&mut pending, &roots, changed("/media/elsewhere/x.mkv"), start);
        note(&mut pending, &roots, changed("/media/tv/.pley-recordings/7.ts"), start);
        assert!(!pending.contains_key(&2), "a recording being written isn't a change");
        let later = start + Duration::from_secs(3);
        note(&mut pending, &roots, changed("/media/tv/Show/Season 1/Show - S01E01.mkv"), later);
        let paths = |id: i64, pending: &HashMap<i64, Changes>| {
            pending[&id]
                .paths
                .as_ref()
                .map(|paths| paths.iter().map(|p| p.to_string_lossy().into_owned()).collect::<Vec<_>>())
        };
        assert_eq!(pending.len(), 2);
        assert_eq!(
            paths(1, &pending),
            Some(vec![
                "/media/movies/Film (2001)/Film (2001).en.srt".into(),
                "/media/movies/Film (2001)/Film (2001).mkv".into()
            ])
        );
        assert_eq!((pending[&1].last, pending[&2].last), (start, later), "each library goes quiet on its own");

        // A folder of titles at once: the whole library.
        for n in 0..=MOST_PATHS {
            note(&mut pending, &roots, changed(&format!("/media/tv/Show {n}/Show {n} - S01E01.mkv")), later);
        }
        assert_eq!(paths(2, &pending), None);
        assert!(paths(1, &pending).is_some());
        // Notifications lost somewhere: every library.
        note(&mut pending, &roots, Notice::Missed(Vec::new()), later);
        assert_eq!((paths(1, &pending), paths(2, &pending)), (None, None));
        let mut pending = HashMap::new();
        note(&mut pending, &roots, Notice::Missed(vec![PathBuf::from("/media/tv/Show")]), later);
        assert_eq!(pending.len(), 1);
        assert_eq!(paths(2, &pending), None);
    }

    #[test]
    fn what_is_quiet_is_rescanned_without_a_long_copy_beside_it() {
        let root = PathBuf::from("/media/movies");
        let roots = [(root.clone(), 1)];
        let start = Instant::now();
        let at = |secs: u64| start + Duration::from_secs(secs);
        let mut pending = HashMap::new();
        let change = |pending: &mut HashMap<i64, Changes>, path: &str, secs| {
            note(pending, &roots, Notice::Changed(root.join(path)), at(secs))
        };
        let settled = |pending: &mut HashMap<i64, Changes>, secs| {
            let mut settled = pending.get_mut(&1).unwrap().take_settled(at(secs));
            settled.sort();
            settled
                .iter()
                .map(|p| p.strip_prefix("/media/movies").unwrap().to_str().unwrap().to_owned())
                .collect::<Vec<_>>()
        };

        // Films copied one after another, one moved in whole, and a last one
        // that takes a while.
        change(&mut pending, "One (2001)", 0);
        change(&mut pending, "One (2001)/One (2001).mkv", 60);
        change(&mut pending, "Two (2002)/Two (2002).mkv", 120);
        change(&mut pending, "Moved (2003)", 130);
        for secs in 130..=600 {
            change(&mut pending, "Long (2004)/Long (2004).mkv", secs);
        }
        assert!(settled(&mut pending, 299).is_empty(), "the library may still go quiet");
        assert_eq!(settled(&mut pending, 600), ["Moved (2003)", "One (2001)", "Two (2002)"]);
        // All of it is looked at again once the long one is done.
        assert_eq!(pending[&1].paths.as_ref().map(BTreeSet::len), Some(5));

        // A film in the library folder itself is read with the others there:
        // none is while one is being copied.
        change(&mut pending, "Loose (2005).mkv", 610);
        change(&mut pending, "Subs/Loose (2005).srt", 610);
        change(&mut pending, "Three (2006)/Three (2006).mkv", 610);
        change(&mut pending, "Loose too (2007).mkv", 899);
        change(&mut pending, "Long (2004)/Long (2004).mkv", 900);
        assert!(settled(&mut pending, 899).is_empty(), "it waits as long again");
        assert_eq!(settled(&mut pending, 900), ["Three (2006)"]);
        change(&mut pending, "Long (2004)/Long (2004).mkv", 1200);
        assert_eq!(settled(&mut pending, 1200), ["Loose (2005).mkv", "Loose too (2007).mkv", "Subs"]);

        // More folders than notifications are sure to carry: the finished
        // ones a part at a time, and the whole library once it is quiet.
        for n in 0..=MOST_PATHS {
            change(&mut pending, &format!("Film {n}/Film {n}.mkv"), 1210);
        }
        change(&mut pending, "Long (2004)/Long (2004).mkv", 1500);
        assert_eq!(settled(&mut pending, 1500).len(), MOST_PATHS);
        assert_eq!(pending[&1].paths, None);
        change(&mut pending, "Long (2004)/Long (2004).mkv", 1800);
        assert_eq!(settled(&mut pending, 1800).len(), 1);
    }
}

use std::fs::{File, OpenOptions};
use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, Once, OnceLock, PoisonError};
use std::time::Duration;

use tracing::{Metadata, Subscriber};
use tracing_subscriber::fmt::MakeWriter;
use tracing_subscriber::fmt::writer::EitherWriter;
use tracing_subscriber::prelude::*;
use tracing_subscriber::{EnvFilter, fmt, reload};

pub mod read;

/// Start a new log file once the current one is larger than this.
const ROTATE_BYTES: u64 = 10 * 1024 * 1024;
/// Earlier log files kept: `pley.log.1` (the latest) to `pley.log.3`.
const KEEP: usize = 3;

/// Target of the events that report panics (see [`install_panic_hook`]).
const PANIC_TARGET: &str = "pley::panic";

/// Cleared when the process leaves its console window (the Windows tray
/// does); log lines then only go to the log file.
static CONSOLE: AtomicBool = AtomicBool::new(true);

/// Stop writing log lines to the console. Call before detaching from it.
pub fn console_detached() {
    CONSOLE.store(false, Ordering::SeqCst);
}

/// Standard error while there is a console, nothing after.
struct Console;

impl<'a> MakeWriter<'a> for Console {
    type Writer = EitherWriter<std::io::Stderr, std::io::Sink>;

    fn make_writer(&'a self) -> Self::Writer {
        if CONSOLE.load(Ordering::Relaxed) {
            EitherWriter::A(std::io::stderr())
        } else {
            EitherWriter::B(std::io::sink())
        }
    }

    /// Panics are left out: Rust's own message is printed there already.
    fn make_writer_for(&'a self, meta: &Metadata<'_>) -> Self::Writer {
        if meta.target() == PANIC_TARGET { EitherWriter::B(std::io::sink()) } else { self.make_writer() }
    }
}

/// Initialize tracing and log panics (see [`install_panic_hook`]). `filter`
/// uses `EnvFilter` syntax; a bare level such as `info` keeps noisy
/// dependencies at `warn`. With `file`, logs also go to that file (the
/// server's, so they survive without a console window), rotated by size.
pub fn init(filter: &str, file: Option<&Path>) {
    let (subscriber, debug) = subscriber(filter, file);
    if subscriber.try_init().is_ok()
        && let Some(debug) = debug
    {
        let _ = DEBUG_LOG.set(debug);
    }
    install_panic_hook();
}

/// What [`init`] sets up, and the debug log's switch when there is a file.
fn subscriber(filter: &str, file: Option<&Path>) -> (impl Subscriber + Send + Sync + use<>, Option<DebugLog>) {
    let filter = if filter.contains('=') || filter.contains(',') {
        filter.to_owned()
    } else {
        format!("{filter},sqlx=warn,hyper=warn,tower_http=warn,reqwest=warn,zbus=warn")
    };
    let stderr = fmt::layer()
        .with_target(false)
        .with_ansi(std::io::stderr().is_terminal())
        .log_internal_errors(false)
        .with_writer(Console)
        .compact()
        .with_filter(parsed(&filter));
    let mut debug = None;
    // The file has a filter of its own, for the debug log to change.
    let file = file.map(|path| {
        let (own, handle) = reload::Layer::new(parsed(&filter));
        debug = Some(DebugLog {
            usual: filter.clone(),
            change: Box::new(move |filter| handle.reload(parsed(filter)).is_ok()),
            on: Mutex::new(On { until: None, turn: 0 }),
        });
        let file = LogFile::open(path, ROTATE_BYTES, KEEP);
        fmt::layer()
            .with_target(false)
            .with_ansi(false)
            .log_internal_errors(false)
            .with_writer(file)
            .compact()
            .with_filter(own)
    });
    (tracing_subscriber::registry().with(stderr).with(file), debug)
}

fn parsed(filter: &str) -> EnvFilter {
    EnvFilter::try_new(filter).unwrap_or_else(|_| EnvFilter::new("info"))
}

/// How long the debug log stays on: long enough to see a problem happen
/// again, and it goes off by itself.
pub const DEBUG_FOR: Duration = Duration::from_secs(30 * 60);

/// What the debug log adds: Pley's own debug lines, and how each request
/// was answered. Libraries' debug lines stay out, which may quote what they
/// send.
const DEBUG: &str = "pley=debug,tower_http::trace::on_response=debug";

/// The switch of the running server's debug log (Settings →
/// Troubleshooting); not set without a log file.
static DEBUG_LOG: OnceLock<DebugLog> = OnceLock::new();

/// More detail in the log file for a while. The console (Docker's log, the
/// system's journal) goes on as `--log` says.
struct DebugLog {
    /// The filter `--log` gave.
    usual: String,
    /// Gives the log file another filter; whether it could.
    change: Box<dyn Fn(&str) -> bool + Send + Sync>,
    on: Mutex<On>,
}

struct On {
    /// Until when, in Unix seconds; `None` while off.
    until: Option<i64>,
    /// Counts the times it was turned on or off, so that the end of one
    /// time on doesn't end the next.
    turn: u64,
}

impl DebugLog {
    /// Turns it on until `until`, or off; the turn this was. With `during`,
    /// only if that turn still goes on.
    fn set(&self, until: Option<i64>, during: Option<u64>) -> Option<u64> {
        let mut on = self.on.lock().unwrap_or_else(PoisonError::into_inner);
        if during.is_some_and(|turn| turn != on.turn) {
            return None;
        }
        let filter = match until {
            // `trace` says more already.
            Some(_) if !self.usual.contains("trace") => format!("{},{DEBUG}", self.usual),
            _ => self.usual.clone(),
        };
        if !(self.change)(&filter) {
            return None;
        }
        *on = On { until, turn: on.turn + 1 };
        Some(on.turn)
    }

    fn until(&self) -> Option<i64> {
        self.on.lock().unwrap_or_else(PoisonError::into_inner).until
    }
}

/// Whether this server's debug log can be turned on: it has a log file.
pub fn debug_available() -> bool {
    DEBUG_LOG.get().is_some()
}

/// Until when the debug log is on, in Unix seconds; `None` while off.
pub fn debug_until() -> Option<i64> {
    DEBUG_LOG.get()?.until()
}

/// Turns the debug log on for [`DEBUG_FOR`] from now, or off. `false` when
/// there is none.
pub fn set_debug(on: bool) -> bool {
    let Some(log) = DEBUG_LOG.get() else { return false };
    let until = on.then(|| crate::util::now() + DEBUG_FOR.as_secs() as i64);
    let Some(turn) = log.set(until, None) else { return false };
    if on {
        tokio::spawn(async move {
            tokio::time::sleep(DEBUG_FOR).await;
            if log.set(None, Some(turn)).is_some() {
                tracing::info!("the debug log is off again");
            }
        });
    }
    true
}

/// Log panics through tracing: the log file gets the message, where it
/// happened and a backtrace, then the previous hook prints Rust's usual
/// message to the console. Once the tray has detached from the console,
/// standard error leads nowhere and the log file is the only trace.
fn install_panic_hook() {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let previous = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let payload = info.payload();
            let message = payload
                .downcast_ref::<&str>()
                .copied()
                .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
                .unwrap_or("Box<dyn Any>");
            let location = info.location().map_or_else(|| "an unknown place".to_owned(), ToString::to_string);
            let thread = std::thread::current();
            let backtrace = std::backtrace::Backtrace::force_capture();
            tracing::error!(
                target: PANIC_TARGET,
                "thread '{}' panicked at {location}: {message}\nbacktrace:\n{backtrace}",
                thread.name().unwrap_or("<unnamed>")
            );
            previous(info);
        }));
    });
}

/// The log file, rotated by size while pley runs: once `pley.log` reached
/// its limit, it becomes `pley.log.1` (`.1` becomes `.2` and so on, the
/// oldest is deleted) and a new `pley.log` is started. The size is checked
/// before each event, so an event is never split over two files.
struct LogFile {
    path: PathBuf,
    limit: u64,
    /// Earlier files kept (at least 1).
    keep: usize,
    current: Mutex<Current>,
}

/// `pley.log` with `suffix` added, e.g. `pley.log.1`.
fn sibling(path: &Path, suffix: impl std::fmt::Display) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{suffix}"));
    name.into()
}

struct Current {
    /// `None` while the file can't be opened; tried again at the next event.
    file: Option<File>,
    /// Size of the file when it was opened plus what was written since.
    size: u64,
}

impl LogFile {
    fn open(path: &Path, limit: u64, keep: usize) -> Self {
        let log = Self {
            path: path.to_owned(),
            limit,
            keep: keep.max(1),
            current: Mutex::new(Current { file: None, size: 0 }),
        };
        log.reopen(&mut log.lock());
        log
    }

    fn lock(&self) -> MutexGuard<'_, Current> {
        self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn sibling(&self, suffix: impl std::fmt::Display) -> PathBuf {
        sibling(&self.path, suffix)
    }

    /// Open the file (again), appending to it.
    fn reopen(&self, current: &mut Current) {
        let file = match self.path.parent() {
            Some(dir) => std::fs::create_dir_all(dir),
            None => Ok(()),
        }
        .and_then(|()| OpenOptions::new().create(true).append(true).open(&self.path));
        current.size = file.as_ref().ok().and_then(|f| f.metadata().ok()).map_or(0, |m| m.len());
        current.file = file.ok();
    }

    fn rotate(&self, current: &mut Current) {
        // Closed first: Windows renames open files only when every program
        // that has them open allows it.
        current.file = None;
        // Moved aside before anything else, so that when another program
        // holds it, the earlier files are left as they are.
        let staged = self.sibling("rotating");
        let moved = std::fs::rename(&self.path, &staged).is_ok();
        if moved {
            let _ = std::fs::remove_file(self.sibling(self.keep));
            for n in (1..self.keep).rev() {
                let _ = std::fs::rename(self.sibling(n), self.sibling(n + 1));
            }
            let _ = std::fs::rename(&staged, self.sibling(1));
        }
        self.reopen(current);
        if !moved {
            // Keep appending to it, and try again after another `limit` bytes.
            current.size = 0;
        }
    }
}

impl<'a> MakeWriter<'a> for LogFile {
    type Writer = LogWriter<'a>;

    fn make_writer(&'a self) -> Self::Writer {
        let mut current = self.lock();
        if current.file.is_none() {
            self.reopen(&mut current);
        } else if current.size >= self.limit {
            self.rotate(&mut current);
        }
        LogWriter(current)
    }
}

/// Writes one event to the log file, which it holds meanwhile.
struct LogWriter<'a>(MutexGuard<'a, Current>);

impl Write for LogWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let current = &mut *self.0;
        let Some(file) = current.file.as_mut() else { return Ok(buf.len()) };
        let written = file.write(buf)?;
        current.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.0.file.as_mut().map_or(Ok(()), Write::flush)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pley's debug lines and requests' answers reach the file while the
    /// debug log is on, and only then; what `--log` says stays as it is.
    #[test]
    fn the_debug_log_adds_to_the_file_and_goes_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pley.log");
        let (subscriber, debug) = subscriber("info", Some(&path));
        let debug = debug.expect("there is a file");
        let say = |n: u32| {
            tracing::info!("info {n}");
            tracing::debug!("debug {n}");
            tracing::debug!(target: "tower_http::trace::on_response", "answered {n}");
            tracing::debug!(target: "sqlx::query", "a library's {n}");
            tracing::info!(target: "sqlx::query", "a library's info {n}");
        };
        tracing::subscriber::with_default(subscriber, || {
            say(1);
            assert_eq!(debug.until(), None);
            let first = debug.set(Some(98), None).unwrap();
            let second = debug.set(Some(99), None).unwrap();
            assert_eq!(debug.set(None, Some(first)), None, "the first time's end leaves the second alone");
            assert_eq!(debug.until(), Some(99));
            say(2);
            assert_eq!(debug.set(None, Some(second)), Some(second + 1));
            say(3);
        });
        let log = read(&path);
        let said: Vec<&str> = log.lines().map(|l| l.split_once(' ').unwrap().1.trim_start()).collect();
        assert_eq!(said, ["INFO info 1", "INFO info 2", "DEBUG debug 2", "DEBUG answered 2", "INFO info 3"], "{log}");
    }

    /// `--log` with directives of its own keeps them, and `trace` isn't
    /// brought down to `debug`.
    #[test]
    fn the_debug_log_keeps_what_the_command_line_says() {
        let dir = tempfile::tempdir().unwrap();
        for (filter, on) in [("warn,sqlx=error", "warn,sqlx=error,"), ("trace", "trace,")] {
            let (_, debug) = subscriber(filter, Some(&dir.path().join("pley.log")));
            let mut debug = debug.unwrap();
            let asked = std::sync::Arc::new(Mutex::new(String::new()));
            let told = asked.clone();
            debug.change = Box::new(move |filter| {
                *told.lock().unwrap() = filter.to_owned();
                true
            });
            debug.set(Some(1), None);
            let asked = asked.lock().unwrap().clone();
            assert!(asked.starts_with(on), "{asked}");
            assert_eq!(asked.ends_with(DEBUG), filter != "trace", "{asked}");
        }
        assert!(subscriber("info", None).1.is_none(), "no file, no debug log");
    }

    fn event(log: &LogFile, line: &str) {
        log.make_writer().write_all(line.as_bytes()).unwrap();
    }

    fn read(path: &Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    /// Lines of 40 bytes: "07 xxx…\n".
    fn line(n: usize) -> String {
        format!("{n:02} {}\n", "x".repeat(36))
    }

    #[test]
    fn the_log_is_rotated_by_size_while_it_is_written() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("logs").join("pley.log");
        let log = LogFile::open(&path, 100, 2);
        for n in 0..12 {
            event(&log, &line(n));
        }
        // Three whole lines per file (the size is checked before each one);
        // the two files before the current one are kept.
        assert_eq!(read(&path), [9, 10, 11].map(line).concat());
        assert_eq!(read(&log.sibling(1)), [6, 7, 8].map(line).concat());
        assert_eq!(read(&log.sibling(2)), [3, 4, 5].map(line).concat());
        assert!(!log.sibling(3).exists() && !log.sibling("rotating").exists());
    }

    #[test]
    fn a_large_log_of_an_earlier_run_is_rotated_first() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pley.log");
        std::fs::write(&path, "x".repeat(150)).unwrap();
        std::fs::write(dir.path().join("pley.log.1"), "older").unwrap();
        let log = LogFile::open(&path, 100, 3);
        event(&log, "new\n");
        assert_eq!(read(&path), "new\n");
        assert_eq!(read(&log.sibling(1)).len(), 150);
        assert_eq!(read(&log.sibling(2)), "older");
    }

    #[test]
    fn a_log_that_cannot_be_opened_is_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let in_the_way = dir.path().join("logs");
        std::fs::write(&in_the_way, "a file where the folder goes").unwrap();
        let path = in_the_way.join("pley.log");
        let log = LogFile::open(&path, 100, 3);
        event(&log, "lost\n");
        std::fs::remove_file(&in_the_way).unwrap();
        event(&log, "back\n");
        assert_eq!(read(&path), "back\n");
    }

    /// A program that reads the log without letting it be renamed (some log
    /// viewers on Windows): pley goes on appending, then tries again later.
    #[cfg(windows)]
    #[test]
    fn a_log_held_open_elsewhere_is_rotated_once_it_is_let_go() {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("pley.log");
        let log = LogFile::open(&path, 100, 3);
        std::fs::write(log.sibling(1), "older").unwrap();
        for n in 0..3 {
            event(&log, &line(n));
        }
        let viewer = OpenOptions::new().read(true).share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE).open(&path).unwrap();
        event(&log, &line(3));
        assert_eq!(read(&path), [0, 1, 2, 3].map(line).concat(), "appended");
        assert_eq!(read(&log.sibling(1)), "older", "earlier files untouched");

        drop(viewer);
        for n in 4..7 {
            event(&log, &line(n));
        }
        assert_eq!(read(&path), line(6), "rotated after another 100 bytes");
        assert_eq!(read(&log.sibling(1)), [0, 1, 2, 3, 4, 5].map(line).concat());
        assert_eq!(read(&log.sibling(2)), "older");
    }
}

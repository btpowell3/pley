//! A guard on opening the window.
//!
//! On the way to the window, LG's SDL waits for the TV's services and its
//! compositor. Its calls to the services are kept from waiting without a limit
//! ([`crate::sdl`]'s `luna`), but should anything else hold the window back,
//! the TV would show the app's launch picture for good. So where those calls
//! are bounded, the window opens under a guard: if it isn't open within [`LIMIT`], the guard writes to the
//! log where each thread waits, and ends the app; the TV goes back to Home,
//! and the app can be opened again.

use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// How long the window may take to open before the app ends: SDL and the
/// window take well under a second, and an unanswered call to the TV's
/// services holds SDL back for 3.
pub const LIMIT: Duration = Duration::from_secs(15);

/// Watches the window open; [`Guard::opened`] says it did.
pub struct Guard {
    opened: Arc<(Mutex<bool>, Condvar)>,
}

impl Guard {
    /// Starts watching: if [`Guard::opened`] isn't called within `limit`, the
    /// app ends.
    pub fn start(limit: Duration) -> Guard {
        let opened = Arc::new((Mutex::new(false), Condvar::new()));
        let watch = opened.clone();
        let spawned = std::thread::Builder::new().name("pley-startup".into()).spawn(move || {
            let (lock, opened) = &*watch;
            let done = lock.lock().unwrap_or_else(|e| e.into_inner());
            let (done, _) = opened.wait_timeout_while(done, limit, |done| !*done).unwrap_or_else(|e| e.into_inner());
            if !*done {
                // The lock stays held: a window that opens now waits, rather than
                // racing the end.
                stuck(limit);
            }
        });
        if let Err(e) = spawned {
            crate::log::line(&format!("startup: no guard: {e}"));
        }
        Guard { opened }
    }

    /// The window is open: the guard stops.
    pub fn opened(self) {
        let (lock, opened) = &*self.opened;
        *lock.lock().unwrap_or_else(|e| e.into_inner()) = true;
        opened.notify_all();
    }
}

/// The window didn't open in time: says where each thread waits, and ends
/// the app.
fn stuck(limit: Duration) {
    crate::log::line(&format!("startup: no window after {} s; the threads wait in:", limit.as_secs()));
    for line in threads() {
        crate::log::line(&format!("startup:   {line}"));
    }
    crate::log::line("startup: the app ends");
    // The log's writer thread takes lines from a pipe: time for it to write the
    // last ones.
    std::thread::sleep(Duration::from_millis(300));
    leave();
}

/// Ends the process at once: the main thread is stuck inside LG's libraries,
/// whose exit handlers could wait on what it holds.
fn leave() -> ! {
    #[cfg(unix)]
    // SAFETY: _exit ends the process without running anything else.
    unsafe {
        libc::_exit(1)
    }
    #[cfg(not(unix))]
    std::process::exit(1)
}

/// The most threads described: the app has about twenty.
const MAX_THREADS: usize = 64;
/// How much of a waiting thread's stack is read for return addresses.
const STACK_BYTES: usize = 4096;
/// The most return addresses given for one thread.
const MAX_FRAMES: usize = 16;

/// A line for each thread: its name, where it sleeps in the kernel, the system
/// call it is in and, read off its stack, the code it was called from.
fn threads() -> Vec<String> {
    let maps = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else { return vec!["(no /proc/self/task)".into()] };
    let mut lines = Vec::new();
    for task in tasks.flatten().take(MAX_THREADS) {
        let dir = task.path();
        let read = |name: &str| std::fs::read_to_string(dir.join(name)).map(|s| s.trim().to_string());
        let comm = read("comm").unwrap_or_else(|_| "?".into());
        let wchan = read("wchan").unwrap_or_else(|_| "?".into());
        let syscall = read("syscall").unwrap_or_else(|_| "?".into());
        let frames = stack_pointer(&syscall).map(|sp| return_addresses(&stack(sp), &maps)).unwrap_or_default();
        lines.push(describe(&comm, &wchan, &syscall, &frames, &maps));
    }
    lines
}

/// One thread's line. `syscall` is `/proc/<tid>/syscall`: the call's number,
/// its six arguments, the stack pointer and the program counter, or
/// `running`, or `-1` with the last two when the thread isn't in a call.
pub(crate) fn describe(comm: &str, wchan: &str, syscall: &str, frames: &[String], maps: &str) -> String {
    let fields: Vec<&str> = syscall.split_whitespace().collect();
    let call = match fields.as_slice() {
        [nr, .., _, _] if fields.len() >= 3 => format!("call {nr}"),
        _ => syscall.to_string(),
    };
    let at = fields.last().filter(|_| fields.len() >= 3).and_then(|pc| hex(pc)).and_then(|pc| locate(pc, maps));
    let mut line = format!("{comm}: {wchan}, {call}");
    if let Some(at) = at {
        line.push_str(&format!(" at {at}"));
    }
    if !frames.is_empty() {
        line.push_str(&format!(", from {}", frames.join(" < ")));
    }
    line
}

/// The stack pointer in `/proc/<tid>/syscall`, when the thread is stopped.
fn stack_pointer(syscall: &str) -> Option<u64> {
    let fields: Vec<&str> = syscall.split_whitespace().collect();
    if fields.len() < 3 {
        return None;
    }
    hex(fields[fields.len() - 2])
}

fn hex(text: &str) -> Option<u64> {
    u64::from_str_radix(text.trim_start_matches("0x"), 16).ok()
}

/// Up to [`STACK_BYTES`] of this process's memory from `sp`, as words.
fn stack(sp: u64) -> Vec<u64> {
    use std::io::{Read, Seek, SeekFrom};
    let width = std::mem::size_of::<usize>();
    let mut bytes = vec![0; STACK_BYTES];
    let Ok(mut mem) = std::fs::File::open("/proc/self/mem") else { return Vec::new() };
    if mem.seek(SeekFrom::Start(sp)).is_err() {
        return Vec::new();
    }
    // A stack nearer its top than STACK_BYTES gives what there is.
    let mut got = 0;
    while got < bytes.len() {
        match mem.read(&mut bytes[got..]) {
            Ok(0) | Err(_) => break,
            Ok(n) => got += n,
        }
    }
    bytes[..got - got % width]
        .chunks(width)
        .map(|w| w.iter().rev().fold(0u64, |n, &b| (n << 8) | u64::from(b)))
        .collect()
}

/// The words on a stack that point into code, in order and each once, as
/// places in the libraries ([`locate`]): return addresses, and now and then a
/// stale one or a constant in a library's read-only data.
pub(crate) fn return_addresses(words: &[u64], maps: &str) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    words
        .iter()
        .filter(|&&w| code(w, maps) && seen.insert(w))
        .filter_map(|&w| locate(w, maps))
        .take(MAX_FRAMES)
        .collect()
}

/// Whether `address` is in an executable mapping.
fn code(address: u64, maps: &str) -> bool {
    mapping(address, maps).is_some_and(|m| m.perms.contains('x'))
}

/// Where `address` is, as the file it is mapped from and the offset in it
/// (`libSDL2-2.0.so.0.14.0+0x17d85`): what a disassembly of that file shows.
pub(crate) fn locate(address: u64, maps: &str) -> Option<String> {
    let m = mapping(address, maps)?;
    let name = m.path.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or("anonymous");
    Some(format!("{name}+{:#x}", m.offset + (address - m.start)))
}

struct Mapping<'a> {
    start: u64,
    perms: &'a str,
    offset: u64,
    path: &'a str,
}

/// The line of `/proc/<pid>/maps` that holds `address`.
fn mapping(address: u64, maps: &str) -> Option<Mapping<'_>> {
    maps.lines().find_map(|line| {
        let mut fields = line.splitn(6, ' ');
        let (range, perms, offset) = (fields.next()?, fields.next()?, fields.next()?);
        let path = fields.nth(2).unwrap_or("").trim();
        let (start, end) = range.split_once('-')?;
        let (start, end) = (hex(start)?, hex(end)?);
        if !(start..end).contains(&address) {
            return None;
        }
        Some(Mapping { start, perms, offset: hex(offset)?, path })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAPS: &str = "\
00454000-00f6a000 r-xp 00000000 b3:3c 207404                             /media/developer/apps/usr/palm/applications/media.pley.app/pley
f6ad0000-f6b9a000 r-xp 00000000 00:2d 56145                              /usr/lib/libSDL2-2.0.so.0.14.0
f6b9a000-f6b9e000 r--p 000c9000 00:2d 56145                              /usr/lib/libSDL2-2.0.so.0.14.0
f7800000-f7900000 r-xp 00010000 00:2d 56378                              /usr/lib/libc.so.6
ff000000-ff100000 rw-p 00000000 00:00 0                                  [stack]";

    #[test]
    fn an_address_is_named_by_its_file_and_its_offset_in_it() {
        assert_eq!(locate(0xf6ae7d85, MAPS).as_deref(), Some("libSDL2-2.0.so.0.14.0+0x17d85"));
        // A mapping that starts partway into its file adds that offset.
        assert_eq!(locate(0xf7800010, MAPS).as_deref(), Some("libc.so.6+0x10010"));
        assert_eq!(locate(0x10, MAPS), None);
    }

    #[test]
    fn a_waiting_thread_says_its_call_where_it_was_made_and_who_called() {
        let syscall = "162 0xff0ffe00 0x0 0x0 0x0 0x0 0x0 0xff0ffdf0 0xf7800010";
        let frames = return_addresses(&[0x1, 0xf6ae7d85, 0xff000010, 0x00460001, 0xf6b9a100, 0xf6ae7d85], MAPS);
        assert_eq!(frames, ["libSDL2-2.0.so.0.14.0+0x17d85", "pley+0xc001"], "only words in code count, once");
        assert_eq!(
            describe("pley", "hrtimer_nanosleep", syscall, &frames, MAPS),
            "pley: hrtimer_nanosleep, call 162 at libc.so.6+0x10010, from libSDL2-2.0.so.0.14.0+0x17d85 < pley+0xc001"
        );
        assert_eq!(stack_pointer(syscall), Some(0xff0ffdf0));
    }

    #[test]
    fn a_running_thread_or_an_unreadable_one_says_so() {
        assert_eq!(describe("pley-log", "0", "running", &[], MAPS), "pley-log: 0, running");
        assert_eq!(describe("tLibSystrim", "?", "?", &[], MAPS), "tLibSystrim: ?, ?");
        assert_eq!(stack_pointer("running"), None);
    }

    #[test]
    fn the_guard_lets_an_opened_window_be() {
        let guard = Guard::start(Duration::from_secs(60));
        guard.opened();
    }
}

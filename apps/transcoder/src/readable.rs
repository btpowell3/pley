// SPDX-License-Identifier: AGPL-3.0-only
//! Whether a file can be read. FFmpeg makes do with what it has read when
//! its input stops being readable, and exits as if all were well; and it
//! fails alike on a damaged file and on one that can't be read. What is made
//! of a file is kept as long as the file stays the same, so a share that
//! drops for a moment must not pass for the file's own end or damage.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Semaphore;
use tokio::task::JoinError;

/// How long a file is waited for at first: a share whose disks spin up
/// answers within it.
pub const FILE_LOOK: Duration = Duration::from_secs(60);
/// Files looked at at once at most: a share that doesn't answer holds a
/// blocking thread for each, and no more than these, however often its
/// files are asked for again.
pub const LOOKS_AT_ONCE: usize = 4;
/// What FFmpeg (6.1 and later) logs when it can't read its input on (a share
/// that drops, a bad sector, a cloud mount that errors), before the system's
/// words for why. It then makes do with what it has read, and exits as if all
/// were well. Files that end early get other lines.
pub const READ_ERROR: &str = "Error during demuxing";
/// Its words for why when it is the file that is damaged, not the reading of
/// it that fails (an Ogg file, for one): it won't be whole another time.
const DAMAGED: &str = "Invalid data found when processing input";
/// The system's words for why a file can't be read, as FFmpeg and ffprobe
/// end their log with when they can't open it.
const UNREAD: [&str; 8] = [
    "Input/output error",
    "I/O error",
    "Permission denied",
    "Stale file handle",
    "Host is down",
    "Connection timed out",
    "Connection reset by peer",
    "Transport endpoint is not connected",
];

/// Where [`read_throughout`] reads a file, evenly from its start to its end,
/// and how much there. More than its start: what was read of a file before
/// its share dropped may still be in memory.
const PLACES_READ: u64 = 16;
const READ_AT_EACH: u64 = 4096;

/// `look`, which blocks, run off the async workers with one of `permits`,
/// and its answer if that comes within `wait`, the wait for a permit
/// included (`None` if not). It keeps its permit until it ends, answered
/// in time or not, so that no more than the permits ever block at once.
pub async fn bounded<T: Send + 'static>(
    permits: Arc<Semaphore>,
    wait: Duration,
    look: impl FnOnce() -> Option<T> + Send + 'static,
) -> Result<Option<T>, JoinError> {
    let run = async move {
        let Ok(permit) = permits.acquire_owned().await else { return Ok(None) };
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            look()
        })
        .await
    };
    tokio::time::timeout(wait, run).await.unwrap_or(Ok(None))
}

/// The read error that cut short an FFmpeg run that went through, as its
/// `log` says it.
pub fn read_error(log: &str) -> Option<&str> {
    log.lines()
        .filter_map(|line| line.find(READ_ERROR).map(|at| line[at..].trim_end()))
        .find(|error| !error.ends_with(DAMAGED))
}

/// Reads a little of `file`, of `size` bytes, in several places, and says
/// what fails.
pub fn read_throughout(file: &mut (impl Read + Seek), size: u64) -> io::Result<()> {
    let last = size.saturating_sub(READ_AT_EACH);
    for place in 0..PLACES_READ {
        file.seek(SeekFrom::Start(last * place / (PLACES_READ - 1)))?;
        io::copy(&mut file.by_ref().take(READ_AT_EACH), &mut io::sink())?;
    }
    Ok(())
}

/// Whether the `log` of an FFmpeg or ffprobe that failed ends with the system
/// refusing to read, rather than with what is wrong with the file.
pub fn says_unread(log: &str) -> bool {
    let log = log.trim_end();
    UNREAD.iter().any(|why| log.ends_with(why))
}

/// Why the file at `path` can't be read just now, looked at in several places
/// with one of `permits` ([`bounded`]); `None` when it can.
pub async fn why_unread(permits: Arc<Semaphore>, path: &Path) -> Result<Option<String>, JoinError> {
    let path = path.to_owned();
    let look = move || {
        let read = std::fs::File::open(&path).and_then(|mut file| {
            let size = file.metadata()?.len();
            read_throughout(&mut file, size)
        });
        Some(read.err().map(|why| why.to_string()))
    };
    Ok(bounded(permits, FILE_LOOK, look).await?.unwrap_or_else(|| Some("no answer within a minute".into())))
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    #[tokio::test]
    async fn files_that_do_not_answer_hold_a_few_threads_at_most() {
        let permits = Arc::new(Semaphore::new(2));
        let wait = Duration::from_millis(100);
        // Files on a share that doesn't answer are taken for files that
        // aren't there, but keep their threads and permits...
        let mut releases = Vec::new();
        for _ in 0..2 {
            let (release, held) = std::sync::mpsc::channel::<()>();
            assert_eq!(bounded(permits.clone(), wait, move || held.recv().ok()).await.unwrap(), None);
            releases.push(release);
        }
        // ...so that no other file is looked at, however often it is asked for.
        let looked = Arc::new(AtomicBool::new(false));
        for _ in 0..3 {
            let looked = looked.clone();
            let look = move || {
                looked.store(true, Ordering::SeqCst);
                Some(())
            };
            assert_eq!(bounded(permits.clone(), wait, look).await.unwrap(), None);
        }
        assert!(!looked.load(Ordering::SeqCst));
        // Once the share answers, files are looked at again.
        for release in releases {
            release.send(()).unwrap();
        }
        assert_eq!(bounded(permits, Duration::from_secs(10), || Some(3)).await.unwrap(), Some(3));
    }

    #[test]
    fn a_read_error_is_told_from_a_file_that_ends_early_or_is_damaged() {
        let mkv = "[in#0/matroska,webm @ 0000019a8cdf4c80] Error during demuxing: Permission denied";
        assert_eq!(read_error(mkv), Some("Error during demuxing: Permission denied"));
        let ts = "[h264 @ 0x5581] error while decoding MB 6 0\r\n\
                  [in#0/mpegts @ 0x5580] Error during demuxing: Input/output error\r\n\
                  [h264 @ 0x5582] error while decoding MB 6 0";
        assert_eq!(read_error(ts), Some("Error during demuxing: Input/output error"));
        // An MP4 says of both that a sample isn't whole.
        let mp4 = "[in#0/mov,mp4,m4a,3gp,3g2,mj2 @ 0x5580] stream 0, offset 0x3000c0: partial file\n";
        let decoding = "[vist#0:0/h264 @ 0x5590] [dec:h264 @ 0x5591] Decoding error: Invalid data found when \
                        processing input";
        let unread =
            format!("{mp4}[in#0/mov,mp4,m4a,3gp,3g2,mj2 @ 0x5580] Error during demuxing: I/O error\n{decoding}");
        assert_eq!(read_error(&unread), Some("Error during demuxing: I/O error"));
        let early = "[in#0/matroska,webm @ 0x5580] File ended prematurely";
        for ended in [format!("{mp4}{decoding}").as_str(), early, ""] {
            assert_eq!(read_error(ended), None, "{ended}");
        }
        let damaged = "[in#0/ogg @ 0x5580] Error during demuxing: Invalid data found when processing input\r\n";
        assert_eq!(read_error(damaged), None);
        assert_eq!(read_error(&format!("{damaged}{mkv}")), Some("Error during demuxing: Permission denied"));
    }

    #[test]
    fn a_failure_to_read_is_told_from_damage() {
        assert!(says_unread("ffprobe failed: /media/movie.mkv: Permission denied\r\n"));
        assert!(says_unread("/media/movie.mkv: Input/output error"));
        assert!(!says_unread("/media/movie.mkv: Invalid data found when processing input"));
        assert!(!says_unread("[mov @ 0x5580] moov atom not found"));
        assert!(!says_unread(""));
    }

    #[tokio::test]
    async fn a_file_that_can_be_read_says_no_reason() {
        let dir = tempfile::tempdir().unwrap();
        let movie = dir.path().join("movie.mkv");
        let looks = || Arc::new(Semaphore::new(1));
        assert!(why_unread(looks(), &movie).await.unwrap().is_some());
        std::fs::write(&movie, b"not really a movie").unwrap();
        assert_eq!(why_unread(looks(), &movie).await.unwrap(), None);
    }

    #[test]
    fn a_file_is_read_from_its_start_to_its_end() {
        /// A file whose first `readable` bytes can be read.
        struct Dropped {
            at: u64,
            readable: u64,
        }
        impl Read for Dropped {
            fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
                self.at += bytes.len() as u64;
                if self.at > self.readable { Err(io::ErrorKind::ConnectionReset.into()) } else { Ok(bytes.len()) }
            }
        }
        impl Seek for Dropped {
            fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
                let SeekFrom::Start(at) = to else { unreachable!("read from its start") };
                self.at = at;
                Ok(at)
            }
        }
        let size = 70_000_000_000;
        let read = |readable| read_throughout(&mut Dropped { at: 0, readable }, size);
        assert!(read(size).is_ok());
        for readable in [0, READ_AT_EACH, size / 100, size / 2, size - 1] {
            assert!(read(readable).is_err(), "{readable}");
        }
        // Files shorter than what is read of each place, too.
        for bytes in [&b""[..], b"short"] {
            assert!(read_throughout(&mut io::Cursor::new(bytes), bytes.len() as u64).is_ok());
        }
    }
}

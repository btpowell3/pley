//! Reading the folders and files of a USB drive. A system may let an app at them only through
//! functions of its own, as the Xbox's does, so what reads a drive asks its device's
//! [`DriveFiles`]; everywhere else those are the standard library's ([`StdFiles`]).

use std::ffi::OsString;
use std::fs::{self, File, Metadata};
use std::io;
use std::path::Path;

/// What a path on a drive is, links followed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FileFacts {
    pub folder: bool,
    /// A file with bytes to read: no pipe, socket or device.
    pub file: bool,
    pub size: u64,
}

impl From<Metadata> for FileFacts {
    fn from(meta: Metadata) -> FileFacts {
        FileFacts { folder: meta.is_dir(), file: meta.is_file(), size: meta.len() }
    }
}

/// A name in a folder of a drive.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DriveItem {
    pub name: OsString,
    /// It leads elsewhere, maybe off the drive.
    pub link: bool,
    /// What it is, where the folder says so as it is listed; else [`DriveFiles::facts`] does.
    pub facts: Option<FileFacts>,
}

/// The names in a folder, read as they are asked for: a folder may hold any number.
pub type DriveItems = Box<dyn Iterator<Item = DriveItem>>;

/// How the app reads a drive. Its calls wait for the disk: never on the main thread.
pub trait DriveFiles: Send + Sync {
    /// What `dir` holds, in the disk's order. An error when it can't be read.
    fn list(&self, dir: &Path) -> io::Result<DriveItems>;

    /// What `path` is, links followed.
    fn facts(&self, path: &Path) -> io::Result<FileFacts>;

    /// Opens `path` for reading.
    fn open(&self, path: &Path) -> io::Result<File>;

    /// Whether `path` is on the drive at `root` once links and `..` are followed: a link on a
    /// drive may lead anywhere on the device the app can read. False when that can't be told.
    fn within(&self, root: &Path, path: &Path) -> bool;
}

/// The standard library's functions.
#[derive(Clone, Copy, Debug, Default)]
pub struct StdFiles;

impl DriveFiles for StdFiles {
    fn list(&self, dir: &Path) -> io::Result<DriveItems> {
        Ok(Box::new(fs::read_dir(dir)?.filter_map(Result::ok).map(|entry| DriveItem {
            name: entry.file_name(),
            link: entry.file_type().is_ok_and(|t| t.is_symlink()),
            facts: None,
        })))
    }

    fn facts(&self, path: &Path) -> io::Result<FileFacts> {
        fs::metadata(path).map(FileFacts::from)
    }

    fn open(&self, path: &Path) -> io::Result<File> {
        File::open(path)
    }

    fn within(&self, root: &Path, path: &Path) -> bool {
        match (fs::canonicalize(root), fs::canonicalize(path)) {
            (Ok(root), Ok(path)) => path.starts_with(root),
            _ => false,
        }
    }
}

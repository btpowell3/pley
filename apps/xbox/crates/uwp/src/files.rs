//! The folders and files of a USB drive, and what the player reads of a file there.
//!
//! An app's own folders open with the usual functions. A drive's open only with the app model's,
//! whose names end in `FromApp`: they go by what the package declares (`removableStorage`, and the
//! types of file it opens), and otherwise work as the ones they are named for
//! (<https://learn.microsoft.com/windows/win32/api/fileapifromapp/>). What they open is read as any
//! file is.

use std::ffi::OsString;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{FromRawHandle, OwnedHandle};
use std::path::{Component, Path, PathBuf};

use pley_core::drive::{DriveFiles, DriveItem, DriveItems, FileFacts};
use pley_core::task::Cancel;
use pley_demux::{Body, Error, Result};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, GENERIC_READ, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFile2FromAppW, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
    FILE_ATTRIBUTE_SYSTEM, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, FindClose,
    FindExInfoBasic, FindExSearchNameMatch, FindFirstFileExFromAppW, FindNextFileW, GetFileAttributesExFromAppW,
    GetFileExInfoStandard, OPEN_EXISTING, WIN32_FILE_ATTRIBUTE_DATA, WIN32_FIND_DATAW,
};
use windows::core::PCWSTR;

/// A path this long, in UTF-16, is given in the form that has no limit: a folder's is 248.
const LONG: usize = 240;
/// What reading a file that can't be read answers, as a server says of what it no longer has. It
/// is final: nothing asks again and again for a drive that was pulled out.
const GONE: u16 = 410;

/// The app model's functions.
#[derive(Clone, Copy, Debug, Default)]
pub struct AppFiles;

impl DriveFiles for AppFiles {
    /// Leaves out what is marked hidden or the system's, as Windows does, and links, which only
    /// NTFS has: where one leads is not asked for.
    fn list(&self, dir: &Path) -> io::Result<DriveItems> {
        let mut first = WIN32_FIND_DATAW::default();
        let pattern = wide(&dir.join("*"))?;
        // SAFETY: the pattern ends in NUL, and the structure is the one this level fills.
        let handle = unsafe {
            FindFirstFileExFromAppW(
                PCWSTR(pattern.as_ptr()),
                FindExInfoBasic,
                (&raw mut first).cast(),
                FindExSearchNameMatch,
                None,
                FIND_FIRST_EX_LARGE_FETCH.0,
            )
        };
        if handle.is_invalid() {
            let error = io::Error::last_os_error();
            // An empty drive; a folder always holds itself.
            let empty = error.raw_os_error() == Some(ERROR_FILE_NOT_FOUND.0 as i32);
            return if empty { Ok(Box::new(std::iter::empty())) } else { Err(error) };
        }
        Ok(Box::new(Found { handle, next: Some(first) }.filter_map(|found| item(&found))))
    }

    fn facts(&self, path: &Path) -> io::Result<FileFacts> {
        let found = attributes(path)?;
        Ok(facts(found.dwFileAttributes, found.nFileSizeHigh, found.nFileSizeLow))
    }

    fn open(&self, path: &Path) -> io::Result<File> {
        let share = FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE;
        let path = wide(path)?;
        // SAFETY: the path ends in NUL.
        let handle =
            unsafe { CreateFile2FromAppW(PCWSTR(path.as_ptr()), GENERIC_READ.0, share.0, OPEN_EXISTING.0, None) };
        if handle.is_invalid() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the handle was just opened, and nothing else has it.
        Ok(File::from(unsafe { OwnedHandle::from_raw_handle(handle.0) }))
    }

    /// By the path's own words: no part of it goes up, and none is a link. A part that can't be
    /// looked at leads nowhere the app could read either.
    fn within(&self, root: &Path, path: &Path) -> bool {
        let Ok(below) = path.strip_prefix(root) else { return false };
        let mut at = root.to_path_buf();
        below.components().all(|part| {
            at.push(part);
            matches!(part, Component::Normal(_))
                && !attributes(&at).is_ok_and(|a| a.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0)
        })
    }
}

fn attributes(path: &Path) -> io::Result<WIN32_FILE_ATTRIBUTE_DATA> {
    let mut found = WIN32_FILE_ATTRIBUTE_DATA::default();
    let path = wide(path)?;
    // SAFETY: the path ends in NUL, and the structure is the one this level fills.
    let read =
        unsafe { GetFileAttributesExFromAppW(PCWSTR(path.as_ptr()), GetFileExInfoStandard, (&raw mut found).cast()) };
    if read.as_bool() { Ok(found) } else { Err(io::Error::last_os_error()) }
}

/// `path` for the system, ending in NUL. No form of it opens a name that ends in a dot or a space:
/// the app model's functions drop that, even after `\\?\`.
fn wide(path: &Path) -> io::Result<Vec<u16>> {
    let mut wide: Vec<u16> = path.as_os_str().encode_wide().collect();
    if wide.contains(&0) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    if wide.len() >= LONG && wide.get(1) == Some(&u16::from(b':')) {
        wide.splice(..0, r"\\?\".encode_utf16());
    }
    wide.push(0);
    Ok(wide)
}

fn facts(attributes: u32, high: u32, low: u32) -> FileFacts {
    let folder = attributes & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
    FileFacts { folder, file: !folder, size: u64::from(high) << 32 | u64::from(low) }
}

fn item(found: &WIN32_FIND_DATAW) -> Option<DriveItem> {
    let left_out = FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM | FILE_ATTRIBUTE_REPARSE_POINT;
    let end = found.cFileName.iter().position(|c| *c == 0).unwrap_or(found.cFileName.len());
    let name = OsString::from_wide(&found.cFileName[..end]);
    let shown = found.dwFileAttributes & left_out.0 == 0 && name != "." && name != "..";
    let facts = facts(found.dwFileAttributes, found.nFileSizeHigh, found.nFileSizeLow);
    shown.then_some(DriveItem { name, link: false, facts: Some(facts) })
}

/// A folder being listed.
struct Found {
    handle: HANDLE,
    next: Option<WIN32_FIND_DATAW>,
}

impl Iterator for Found {
    type Item = WIN32_FIND_DATAW;

    fn next(&mut self) -> Option<WIN32_FIND_DATAW> {
        let found = self.next.take()?;
        let mut next = WIN32_FIND_DATAW::default();
        // SAFETY: the handle is this listing's own, open until it is dropped.
        self.next = unsafe { FindNextFileW(self.handle, &mut next) }.is_ok().then_some(next);
        Some(found)
    }
}

impl Drop for Found {
    fn drop(&mut self) {
        // SAFETY: as above; nothing uses it after.
        let _ = unsafe { FindClose(self.handle) };
    }
}

/// What a `file:` address answers to the player, straight from the disk: `len` bytes from `from`
/// on, or all the rest. None for an address that isn't a file's.
pub fn answer(address: &str, from: u64, len: Option<u64>, cancel: &Cancel) -> Option<Result<Body>> {
    if !address.starts_with("file:") {
        return None;
    }
    Some(read(address, from, len, cancel.clone()))
}

fn read(address: &str, from: u64, len: Option<u64>, cancel: Cancel) -> Result<Body> {
    // The error is told by its kind alone, here and below: a path is someone's own.
    let gone = |e: io::Error| {
        log::warn!("a file on the drive can't be opened: {}", e.kind());
        Error::Status(GONE)
    };
    let path = path_of(address).ok_or(Error::Status(GONE))?;
    let mut file = AppFiles.open(&path).map_err(gone)?;
    let total = file.metadata().map_err(gone)?.len();
    if from > 0 && from >= total {
        return Err(Error::Status(416));
    }
    file.seek(SeekFrom::Start(from)).map_err(gone)?;
    let part = Part { file: file.take(len.unwrap_or(u64::MAX)), cancel };
    Ok(Body { read: Box::new(part), from, total: Some(total), content_type: None, url: address.to_owned() })
}

/// A part of a file being read.
struct Part {
    file: io::Take<File>,
    cancel: Cancel,
}

impl Read for Part {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.cancel.is_cancelled() {
            return Err(io::Error::other(Error::Canceled));
        }
        self.file.read(into).map_err(|e| {
            log::warn!("a file on the drive can't be read on: {}", e.kind());
            io::Error::other(Error::Status(GONE))
        })
    }
}

/// The path of an address as `pley_local::LocalServer` writes them: `file:///E:/Films/A%20b.mkv`.
fn path_of(address: &str) -> Option<PathBuf> {
    let mut parts = address.strip_prefix("file:///")?.split('/');
    let drive = parts.next()?;
    if drive.len() != 2 || !drive.ends_with(':') {
        return None;
    }
    let mut path = OsString::from(drive);
    for part in parts {
        path.push("\\");
        path.push(decoded(part)?);
    }
    Some(path.into())
}

/// `part` with each `%20` as the byte it stands for; none when that isn't a name.
fn decoded(part: &str) -> Option<OsString> {
    let mut bytes = Vec::with_capacity(part.len());
    let mut rest = part.bytes();
    while let Some(b) = rest.next() {
        bytes.push(if b == b'%' {
            let mut digit = || char::from(rest.next()?).to_digit(16);
            (digit()? << 4 | digit()?) as u8
        } else {
            b
        });
    }
    let mut name: Vec<u16> = Vec::with_capacity(bytes.len());
    let mut rest = &bytes[..];
    while let Err(e) = str::from_utf8(rest) {
        let (text, after) = rest.split_at(e.valid_up_to());
        name.extend(str::from_utf8(text).ok()?.encode_utf16());
        // Half a surrogate pair, which Windows takes in a name (one cut in the middle of an emoji).
        let [0xED, high @ 0xA0..=0xBF, low @ 0x80..=0xBF, more @ ..] = after else { return None };
        name.push(0xD000 | u16::from(high & 0x3F) << 6 | u16::from(low & 0x3F));
        rest = more;
    }
    name.extend(str::from_utf8(rest).ok()?.encode_utf16());
    let leads_off = name.iter().any(|c| [b'/', b'\\', 0].map(u16::from).contains(c)) || name == [u16::from(b'.'); 2];
    (!leads_off).then(|| OsString::from_wide(&name))
}

#[cfg(test)]
mod tests {
    use super::*;

    use pley_base::Product;
    use pley_base::product::with_product;
    use pley_core::device::scratch_dir;
    use pley_local::folder;

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<_> = AppFiles.list(dir).unwrap().map(|i| i.name.to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn address(path: &Path) -> String {
        format!("file:///{}", path.to_string_lossy().replace('\\', "/").replace(' ', "%20"))
    }

    #[test]
    fn a_folder_lists_what_it_holds_and_what_each_is() {
        let dir = scratch_dir("uwp-files");
        std::fs::create_dir(dir.join("Season 1")).unwrap();
        std::fs::write(dir.join("Film.mkv"), [7; 300]).unwrap();
        assert_eq!(names(&dir), ["Film.mkv", "Season 1"]);
        assert_eq!(names(&dir.join("Season 1")), [""; 0], "neither itself nor the one above");
        let film = AppFiles.list(&dir).unwrap().find(|i| i.name == "Film.mkv").unwrap();
        let facts = FileFacts { folder: false, file: true, size: 300 };
        assert_eq!((film.link, film.facts), (false, Some(facts)));
        assert_eq!(AppFiles.facts(&dir.join("Film.mkv")).unwrap(), facts);
        assert!(AppFiles.facts(&dir).unwrap().folder);
        assert!(AppFiles.list(&dir.join("gone")).is_err() && AppFiles.facts(&dir.join("gone")).is_err());
        assert!(AppFiles.open(&dir.join("gone.mkv")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_path_longer_than_windows_usually_takes_is_read_all_the_same() {
        let root = scratch_dir("uwp-long");
        let mut dir = root.clone();
        while dir.as_os_str().len() < 300 {
            dir.push("A folder with quite a long name");
        }
        // The standard library lengthens the limit the same way.
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Film.mkv"), "abc").unwrap();
        assert_eq!(names(&dir), ["Film.mkv"]);
        let mut text = String::new();
        AppFiles.open(&dir.join("Film.mkv")).unwrap().read_to_string(&mut text).unwrap();
        assert_eq!(text, "abc");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_package_declares_every_type_the_drives_page_shows() {
        let manifest = include_str!("../../../package/AppxManifest.xml");
        let declared: Vec<_> =
            manifest.split("<uap:FileType>.").skip(1).filter_map(|rest| rest.split('<').next()).collect();
        let videos = with_product(Product::Xbox, folder::videos);
        assert_eq!(declared, [videos, &folder::SUBTITLES].concat());
    }

    #[test]
    fn only_what_is_below_the_drives_top_is_on_it() {
        let root = Path::new(r"E:\");
        assert!(AppFiles.within(root, Path::new(r"E:\Films\A.mkv")) && AppFiles.within(root, root));
        for off in [r"F:\Films\A.mkv", r"E:\Films\..\..\A.mkv", r"\\server\share\A.mkv", "A.mkv"] {
            assert!(!AppFiles.within(root, Path::new(off)), "{off}");
        }
    }

    #[test]
    fn an_address_leads_to_its_path_and_nowhere_else() {
        let path = |address| path_of(address).map(|p| p.to_string_lossy().into_owned());
        assert_eq!(path("file:///E:/Films%20%231/Am%C3%A9lie.mkv").as_deref(), Some(r"E:\Films #1\Amélie.mkv"));
        // Half an emoji, and the whole one.
        let cut = Path::new(r"E:\").join(OsString::from_wide(&[0x61, 0xD83D, 0x62]));
        assert_eq!(path_of(&pley_local::LocalServer::file_url(&cut)), Some(cut));
        assert_eq!(path("file:///E:/%F0%9F%8D%BF.mkv").as_deref(), Some("E:\\\u{1F37F}.mkv"));
        for bad in [
            "file:///E:/%2E%2E/a.mkv",
            "file:///E:/a%5C..%5Cb.mkv",
            "file:///E:/a%2",
            "file:///E:/%FF.mkv",
            "file:///tmp/usb/a.mkv",
            "file://server/share/a.mkv",
        ] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_file_answers_the_part_asked_for() {
        let dir = scratch_dir("uwp-answer");
        let film = dir.join("A film.mkv");
        std::fs::write(&film, "0123456789").unwrap();
        let (url, cancel) = (address(&film), Cancel::new());
        let ask = |from, len| answer(&url, from, len, &cancel).unwrap();
        let all = |body: Body| io::read_to_string(body.read).unwrap();
        let part = ask(3, Some(4)).unwrap();
        assert_eq!((part.from, part.total), (3, Some(10)));
        assert_eq!(all(part), "3456");
        assert_eq!(all(ask(0, None).unwrap()), "0123456789");
        assert_eq!(all(ask(8, Some(100)).unwrap()), "89");
        assert_eq!(ask(10, None).err(), Some(Error::Status(416)));
        assert!(answer("http://tv.test/a", 0, None, &cancel).is_none());

        // Stopped, it says so; gone, it says that at once and for good.
        let mut open = ask(0, None).unwrap();
        cancel.cancel();
        let error = open.read.read(&mut [0; 4]).unwrap_err();
        assert_eq!(error.get_ref().and_then(|e| e.downcast_ref::<Error>()), Some(&Error::Canceled));
        drop(open);
        std::fs::remove_file(&film).unwrap();
        assert_eq!(answer(&url, 0, None, &Cancel::new()).unwrap().err(), Some(Error::Status(GONE)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_drive_pulled_out_while_a_file_is_read_ends_the_reading_for_good() {
        let dir = scratch_dir("uwp-pulled");
        let film = dir.join("Film.mkv");
        std::fs::write(&film, [7; 4096]).unwrap();
        let mut body = answer(&address(&film), 0, None, &Cancel::new()).unwrap().unwrap();
        body.read.read_exact(&mut [0; 1024]).unwrap();
        // Another's lock fails the next read, as a drive that is gone does.
        let other = File::options().write(true).open(&film).unwrap();
        other.lock().unwrap();
        let error = body.read.read(&mut [0; 1024]).unwrap_err();
        assert_eq!(error.get_ref().and_then(|e| e.downcast_ref::<Error>()), Some(&Error::Status(GONE)));
        drop((body, other));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

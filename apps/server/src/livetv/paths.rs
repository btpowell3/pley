//! Where a recording's file goes, and getting it there safely.
//!
//! A recording is written to `<root>/.pley-recordings/<id>.ts` (a work
//! folder of its own in the recordings folder), then moved to a name people
//! can tell it by ([`relative`]):
//!
//! - an episode with its numbers: `Show/Season 01/Show - S01E02 - Subtitle.ts`
//! - one without: `Show/Show - 2026-12-20 - Subtitle.ts`, in the server's time
//! - a film: `Films/Title/Title.ts`
//!
//! Names come from the guide, which comes from outside: characters no file
//! system takes are replaced, leading dots and trailing dots and spaces go,
//! Windows' reserved names and folders scans leave out (`Sample`) get a
//! `_`, each folder is at most [`MAX_COMPONENT`] bytes and the file name
//! [`MAX_FILE_NAME`] (an encrypted Synology share takes 143). Folders are
//! made one at a time below the recordings folder, each checked to be a
//! folder and not a link, and the last checked to be inside it; the file's
//! name is taken with a new empty file (`create_new`), never opened where
//! something is, and the recording renamed over it, which replaces the name
//! and writes through nothing. A name taken gets ` (2)`, ` (3)`.
//!
//! Files and folders made take their permissions from the folder they go
//! in, not from the server's umask: a service that keeps its own files to
//! itself (`UMask=0077`) still makes recordings the folder's other readers
//! (a backup, a file share) can read.

use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// The folder below the recordings folder that recordings are written in.
pub const TEMP_DIR: &str = ".pley-recordings";
/// The most bytes of a folder's name.
pub const MAX_COMPONENT: usize = 120;
/// The most bytes of a file's name, its extension and any ` (2)` included:
/// within an encrypted Synology share's 143.
pub const MAX_FILE_NAME: usize = 140;
/// How many names with ` (n)` are tried before giving up: a film's name has
/// no date, and a program recorded daily as a film is one.
const TRIES: usize = 1000;

/// What a recording is, for its name.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Named {
    pub title: String,
    pub subtitle: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    /// A film, named as one.
    pub film: bool,
    /// When it aired in the server's time: `2026-12-20` and `20.30`.
    pub date: String,
    pub time: String,
}

/// Where a recording goes below the recordings folder: its folders, its
/// file's name, and that name with the time it aired, for a second
/// episode of the same day without numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct Relative {
    pub folders: Vec<String>,
    pub file: String,
    pub with_time: Option<String>,
}

/// `name` as a file system takes it: see the module.
pub fn sanitize(name: &str, max: usize) -> String {
    let mut out = String::with_capacity(name.len());
    let mut space = false;
    for c in name.chars() {
        let c =
            if c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') { ' ' } else { c };
        // Spaces in a row are one.
        if c.is_whitespace() {
            space = true;
            continue;
        }
        if space && !out.is_empty() {
            out.push(' ');
        }
        space = false;
        out.push(c);
    }
    let trimmed = out.trim_start_matches(['.', ' ']);
    let mut out = cut(trimmed, max).trim_end_matches(['.', ' ']).to_owned();
    // After the stem: `CON.x_ - S01E02.ts` would still be `CON`'s.
    if reserved(&out) {
        let stem = out.find('.').unwrap_or(out.len());
        out.insert(stem, '_');
    }
    out
}

/// Windows' reserved names, alone or before an extension (`CON`, `nul.txt`).
fn reserved(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|n| matches!(n, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"))
    };
    matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || numbered("COM") || numbered("LPT")
}

/// `text` cut to at most `max` bytes, on a character's boundary.
fn cut(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A file's name of `stem` and `.ts`, room left for ` (nnnn)`.
fn file_name(stem: &str) -> String {
    let stem = cut(stem, MAX_FILE_NAME - ".ts".len() - " (1000)".len()).trim_end_matches(['.', ' ']);
    format!("{stem}.ts")
}

/// A folder's name that scans don't leave out: `Sample`, `@eaDir` and the
/// like get a `_`.
fn folder_name(name: String) -> String {
    if crate::library::walk::left_out_folder(&name, crate::library::LibraryKind::Shows) {
        format!("{name}_")
    } else {
        name
    }
}

/// Where recording `named` goes below the recordings folder.
pub fn relative(named: &Named) -> Relative {
    let title = match sanitize(&named.title, MAX_COMPONENT) {
        t if t.is_empty() => "Untitled".to_owned(),
        t => folder_name(t),
    };
    let subtitle = named.subtitle.as_deref().map(|s| sanitize(s, MAX_COMPONENT)).filter(|s| !s.is_empty());
    let with = |stem: String| match &subtitle {
        Some(sub) => format!("{stem} - {sub}"),
        None => stem,
    };
    if named.film {
        return Relative { folders: vec![FILMS.to_owned(), title.clone()], file: file_name(&title), with_time: None };
    }
    match (named.season, named.episode) {
        (Some(season), Some(episode)) if (0..=9999).contains(&season) && (0..=99_999).contains(&episode) => Relative {
            folders: vec![title.clone(), format!("Season {season:02}")],
            file: file_name(&with(format!("{title} - S{season:02}E{episode:02}"))),
            with_time: None,
        },
        _ => {
            let dated = format!("{title} - {}", named.date);
            Relative {
                folders: vec![title.clone()],
                file: file_name(&with(dated.clone())),
                with_time: Some(file_name(&with(format!("{dated} ({})", named.time)))),
            }
        }
    }
}

/// The folder films go in, apart from series of the same name.
pub const FILMS: &str = "Films";

fn refused(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, what.to_owned())
}

/// Makes `parts` below `root`, one folder at a time: each must be a folder
/// and not a link, and the last inside `root`. The folder made, as its
/// real path is.
pub fn make_folders(root: &Path, parts: &[String]) -> io::Result<PathBuf> {
    let root = root.canonicalize()?;
    let mut dir = root.clone();
    for part in parts {
        if part.is_empty() || part == "." || part == ".." || part.contains(['/', '\\']) {
            return Err(refused("a folder's name isn't one"));
        }
        let parent = dir.clone();
        dir.push(part);
        match std::fs::create_dir(&dir) {
            Ok(()) => same_folder_access(&dir, &parent),
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
        let meta = std::fs::symlink_metadata(&dir)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(refused("a folder of the recording's path is a link or a file"));
        }
    }
    let real = dir.canonicalize()?;
    if !real.starts_with(&root) {
        return Err(refused("the recording's folder isn't in the recordings folder"));
    }
    Ok(real)
}

/// The file recording `id` is written in, below recordings folder `root`:
/// added to when `resume` (after a restart, what was written stays), else
/// begun again (a file left by a recording of the same id, as a restored
/// database gives ids again, isn't added to). Never through a link, nor
/// into a file with another name elsewhere, as the file opened says.
pub fn open_temp(root: &Path, id: i64, token: Option<&str>, resume: bool) -> io::Result<(PathBuf, File)> {
    let dir = make_folders(root, &[TEMP_DIR.to_owned()])?;
    let path = dir.join(work_name(id, token));
    if let Ok(meta) = std::fs::symlink_metadata(&path)
        && (!meta.is_file() || hard_linked(&meta))
    {
        return Err(refused("the recording's file is a link or a folder"));
    }
    // Opened to write, not to add to: Windows doesn't cut back a file
    // opened to be added to. Cut back, or written from its end, once what
    // was opened is known to be its own.
    let mut options = OpenOptions::new();
    options.create(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(&path)?;
    // What was opened, not what was looked at before: the name may have
    // changed between.
    let meta = file.metadata()?;
    if !meta.is_file() || hard_linked(&meta) {
        return Err(refused("the recording's file is a link or a folder"));
    }
    if resume {
        use std::io::Seek;
        (&file).seek(io::SeekFrom::End(0))?;
    } else {
        file.set_len(0)?;
    }
    same_access(&file, &dir);
    Ok((path, file))
}

/// Gives `file` the permissions the files of folder `dir` have: its own,
/// less running them. Unix only; elsewhere files take their folder's.
#[cfg(unix)]
fn same_access(file: &File, dir: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(dir) {
        // Never writable by everyone, even in a folder that is.
        let mode = meta.permissions().mode() & 0o664;
        let _ = file.set_permissions(std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn same_access(_file: &File, _dir: &Path) {}

/// Gives folder `dir`, just made, the permissions of `parent`.
#[cfg(unix)]
fn same_folder_access(dir: &Path, parent: &Path) {
    use std::os::unix::fs::PermissionsExt;
    if let Ok(meta) = std::fs::metadata(parent) {
        let mode = meta.permissions().mode() & 0o7777;
        let _ = std::fs::set_permissions(dir, std::fs::Permissions::from_mode(mode));
    }
}

#[cfg(not(unix))]
fn same_folder_access(_dir: &Path, _parent: &Path) {}

/// A file with another name elsewhere: what is added to it would be
/// written there too.
#[cfg(unix)]
fn hard_linked(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.nlink() > 1
}

#[cfg(not(unix))]
fn hard_linked(_meta: &std::fs::Metadata) -> bool {
    false
}

/// The name of recording `id`'s work file: its id, and the name made for it
/// when it started (none: its id alone, as recordings had before).
pub fn work_name(id: i64, token: Option<&str>) -> String {
    match token {
        Some(token) => format!("{id}-{token}.ts"),
        None => format!("{id}.ts"),
    }
}

/// A token made for a recording's work file as it starts.
pub fn new_token() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..TOKEN_LEN].to_owned()
}

const TOKEN_LEN: usize = 12;

/// The recording a work file's name says, and its token: none for a name
/// that isn't one.
pub fn parse_work_name(name: &str) -> Option<(i64, Option<String>)> {
    let stem = name.strip_suffix(".ts")?;
    if let Some((id, token)) = stem.split_once('-')
        && token.len() == TOKEN_LEN
        && token.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Some((id.parse().ok().filter(|id: &i64| *id > 0)?, Some(token.to_owned())));
    }
    Some((stem.parse().ok().filter(|id: &i64| *id > 0)?, None))
}

/// Whether `a` and `b` are on one disk: deleting below one frees space for
/// the other.
#[cfg(unix)]
pub fn same_disk(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (std::fs::metadata(a), std::fs::metadata(b)) {
        (Ok(a), Ok(b)) => a.dev() == b.dev(),
        _ => false,
    }
}

/// Whether `a` and `b` are on one disk: their drive, or their share.
#[cfg(windows)]
pub fn same_disk(a: &Path, b: &Path) -> bool {
    let volume = |p: &Path| {
        let real = p.canonicalize().ok()?;
        match real.components().next()? {
            std::path::Component::Prefix(prefix) => Some(prefix.as_os_str().to_string_lossy().to_lowercase()),
            _ => None,
        }
    };
    matches!((volume(a), volume(b)), (Some(a), Some(b)) if a == b)
}

#[cfg(not(any(unix, windows)))]
pub fn same_disk(_a: &Path, _b: &Path) -> bool {
    false
}

/// The work folder below `root`, when it is there: a folder, not a link,
/// inside `root` as it really is. What is read, moved or deleted in it goes
/// through this, so a link put in its place leads nowhere else.
pub fn work_folder(root: &Path) -> io::Result<Option<PathBuf>> {
    let dir = root.join(TEMP_DIR);
    match std::fs::symlink_metadata(&dir) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
        Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
            return Err(refused("the work folder is a link or a file"));
        }
        Ok(_) => {}
    }
    let real = dir.canonicalize()?;
    if real.parent() != Some(root.canonicalize()?.as_path()) {
        return Err(refused("the work folder isn't in its folder"));
    }
    Ok(Some(real))
}

/// The file recording `id` is written in, in work folder `dir`, when it is
/// a file of its own (not a link, nor linked elsewhere).
pub fn work_file(dir: &Path, id: i64, token: Option<&str>) -> Option<PathBuf> {
    let path = dir.join(work_name(id, token));
    let meta = std::fs::symlink_metadata(&path).ok()?;
    (meta.is_file() && !hard_linked(&meta)).then_some(path)
}

/// The temporary file of recording `id` below `root`, when it is there.
pub fn temp_of(root: &Path, id: i64, token: Option<&str>) -> PathBuf {
    root.join(TEMP_DIR).join(work_name(id, token))
}

/// Moves recording `temp` into `root` as `rel` says: the path it has now.
/// `chosen` is told the path first, before anything is moved, so that a
/// stop between is found again. When a folder of its path can't be made or
/// written in (a show's folder of another app's), it goes into `root`
/// itself.
pub fn place(
    temp: &Path,
    root: &Path,
    rel: &Relative,
    mut chosen: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let rename = |from: &Path, to: &Path| std::fs::rename(from, to);
    match place_with(temp, root, rel, &mut chosen, rename) {
        // The system's refusal, not ours (a link, a folder outside).
        Err(err)
            if err.kind() == io::ErrorKind::PermissionDenied
                && err.raw_os_error().is_some()
                && !rel.folders.is_empty() =>
        {
            let here = Relative { folders: Vec::new(), ..rel.clone() };
            place_with(temp, root, &here, &mut chosen, rename)
        }
        placed => placed,
    }
}

fn place_with(
    temp: &Path,
    root: &Path,
    rel: &Relative,
    chosen: &mut impl FnMut(&Path) -> io::Result<()>,
    rename: impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let dir = make_folders(root, &rel.folders)?;
    // Said below the recordings folder as the settings name it (not as its
    // real path is), as it's kept.
    let shown = rel.folders.iter().fold(root.to_path_buf(), |path, folder| path.join(folder));
    let names = std::iter::once(rel.file.clone()).chain(rel.with_time.clone());
    let numbered = (2..TRIES).map(|n| {
        let base = rel.with_time.as_ref().unwrap_or(&rel.file);
        format!("{} ({n}).ts", base.trim_end_matches(".ts"))
    });
    for name in names.chain(numbered) {
        let target = dir.join(&name);
        // The name is ours: made new, and closed before the recording is
        // renamed over it (Windows doesn't replace a file open elsewhere on
        // a share or a FAT disk).
        match OpenOptions::new().write(true).create_new(true).open(&target) {
            Ok(file) => {
                same_access(&file, &dir);
                drop(file);
            }
            Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(err),
        }
        if let Err(err) = chosen(&shown.join(&name)) {
            let _ = std::fs::remove_file(&target);
            return Err(err);
        }
        match rename(temp, &target) {
            Ok(()) => {}
            // Another file system below the same folder (a pool of disks,
            // a share): copied beside it under a hidden name, which scans
            // leave out until it is whole, then renamed over the name.
            Err(err) if other_disk(&err) => {
                if let Err(err) = copy_into(temp, &dir, &target) {
                    let _ = std::fs::remove_file(&target);
                    return Err(err);
                }
                // Moved: a work file that can't be deleted now (open
                // elsewhere) is the sweep's, which deletes it later. Failing
                // here would move it again, and again.
                let _ = std::fs::remove_file(temp);
            }
            Err(err) => {
                let _ = std::fs::remove_file(&target);
                return Err(err);
            }
        }
        return Ok(shown.join(name));
    }
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "every name for the recording is taken"))
}

/// Copies `temp` into folder `dir` as `target`, through a hidden file that
/// goes if the copy fails.
fn copy_into(temp: &Path, dir: &Path, target: &Path) -> io::Result<()> {
    let part = dir.join(format!(".pley-copy-{}.part", uuid::Uuid::new_v4().simple()));
    let copied = (|| {
        let mut to = OpenOptions::new().write(true).create_new(true).open(&part)?;
        same_access(&to, dir);
        io::copy(&mut open_own(temp)?, &mut to)?;
        to.sync_all()?;
        drop(to);
        std::fs::rename(&part, target)
    })();
    if copied.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    copied
}

/// Opens `path` to read, never through a link, and only a file of no
/// other hard link: what was checked may have been swapped since.
fn open_own(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || hard_linked(&meta) {
        return Err(refused("the recording's file is a link or a folder"));
    }
    Ok(file)
}

/// Whether a rename failed for being across file systems (`EXDEV`, or
/// Windows' `ERROR_NOT_SAME_DEVICE`).
fn other_disk(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::CrossesDevices || (cfg!(windows) && err.raw_os_error() == Some(17))
}

/// Bytes free for this server's use on the disk of `path`.
pub fn free_bytes(path: &Path) -> io::Result<u64> {
    disk_space(path).map(|(free, _)| free)
}

/// Bytes free for this server's use on the disk of `path`, and its size.
#[cfg(unix)]
pub fn disk_space(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::unix::ffi::OsStrExt;
    let c = std::ffi::CString::new(path.as_os_str().as_bytes()).map_err(|_| refused("a path with a NUL in it"))?;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c` is a NUL-terminated path and `stat` a place for the answer.
    if unsafe { libc::statvfs(c.as_ptr(), &mut stat) } != 0 {
        return Err(io::Error::last_os_error());
    }
    #[allow(clippy::unnecessary_cast)]
    let unit = stat.f_frsize as u64;
    #[allow(clippy::unnecessary_cast)]
    Ok((stat.f_bavail as u64 * unit, stat.f_blocks as u64 * unit))
}

/// Bytes free for this server's use on the disk of `path`, and its size.
#[cfg(windows)]
pub fn disk_space(path: &Path) -> io::Result<(u64, u64)> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    // A share's name is asked with a backslash after it (`\\nas\media\`).
    let mut text = path.as_os_str().to_owned();
    if !text.to_string_lossy().ends_with('\\') {
        text.push("\\");
    }
    let wide: Vec<u16> = text.encode_wide().chain(std::iter::once(0)).collect();
    let (mut free, mut total) = (0u64, 0u64);
    // SAFETY: `wide` is a NUL-terminated path; the third answer isn't asked for.
    if unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((free, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(title: &str) -> Named {
        Named { title: title.into(), date: "2026-12-20".into(), time: "20.30".into(), ..Default::default() }
    }

    #[test]
    fn names_are_what_file_systems_take() {
        assert_eq!(sanitize("Law & Order: SVU", 120), "Law & Order SVU");
        assert_eq!(sanitize("a/b\\c*d?e\"f<g>h|i", 120), "a b c d e f g h i");
        assert_eq!(sanitize("..\u{0}hidden\nname.. ", 120), "hidden name");
        assert_eq!(sanitize("..", 120), "");
        assert_eq!(sanitize("CON", 120), "CON_");
        assert_eq!(sanitize("nul.txt", 120), "nul_.txt");
        assert_eq!(sanitize("CON.x", 120), "CON_.x");
        assert_eq!(sanitize("com1", 120), "com1_");
        assert_eq!(sanitize("COM¹", 120), "COM¹_");
        assert_eq!(sanitize("COM0", 120), "COM0");
        assert_eq!(sanitize("Console", 120), "Console");
        // Cut on a character's boundary, in bytes.
        let long = "é".repeat(100);
        let cut = sanitize(&long, MAX_COMPONENT);
        assert!(cut.len() <= MAX_COMPONENT && cut.chars().all(|c| c == 'é'));
        assert_eq!(cut.len(), 120);
    }

    #[test]
    fn episodes_go_by_their_numbers_or_the_day_and_films_by_their_title() {
        let ep = Named { season: Some(1), episode: Some(2), subtitle: Some("Pilot".into()), ..named("The Show") };
        let rel = relative(&ep);
        assert_eq!(rel.folders, ["The Show", "Season 01"]);
        assert_eq!(rel.file, "The Show - S01E02 - Pilot.ts");
        assert_eq!(rel.with_time, None);
        let dated = relative(&Named { subtitle: Some("Tonight".into()), ..named("News") });
        assert_eq!((dated.folders, dated.file.as_str()), (vec!["News".to_owned()], "News - 2026-12-20 - Tonight.ts"));
        assert_eq!(dated.with_time.as_deref(), Some("News - 2026-12-20 (20.30) - Tonight.ts"));
        let film = relative(&Named { film: true, ..named("Heat") });
        assert_eq!((film.folders, film.file.as_str()), (vec!["Films".to_owned(), "Heat".to_owned()], "Heat.ts"));
        // An empty title, and one only of what's taken out.
        assert_eq!(relative(&named(" ?? ")).folders, ["Untitled"]);
        // A folder scans leave out isn't one.
        assert_eq!(relative(&named("Sample")).folders, ["Sample_"]);
        assert_eq!(relative(&named("@eaDir")).folders, ["@eaDir_"]);
        // Long names: each folder and the whole file name within bounds.
        let long =
            Named { subtitle: Some("ü".repeat(300)), season: Some(1), episode: Some(1), ..named(&"x".repeat(500)) };
        let rel = relative(&long);
        assert!(rel.folders.iter().all(|f| f.len() <= MAX_COMPONENT));
        assert!(rel.file.len() + " (99)".len() <= MAX_FILE_NAME, "{}", rel.file.len());
        assert!(rel.file.ends_with(".ts"));
    }

    #[cfg(unix)]
    #[test]
    fn a_show_folder_pley_cant_write_in_leaves_it_in_the_library_folder() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::testing::tempdir();
        let root = dir.path().join("tv");
        let theirs = root.join("News").join("Season 01");
        std::fs::create_dir_all(&theirs).unwrap();
        std::fs::set_permissions(root.join("News"), std::fs::Permissions::from_mode(0o555)).unwrap();
        std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o555)).unwrap();
        let (temp, _) = open_temp(&root, 1, None, false).unwrap();
        std::fs::write(&temp, b"ts").unwrap();
        let mut told = Vec::new();
        let rel = relative(&Named { season: Some(1), episode: Some(2), ..named("News") });
        let placed = place(&temp, &root, &rel, |p| {
            told.push(p.to_path_buf());
            Ok(())
        });
        std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(root.join("News"), std::fs::Permissions::from_mode(0o755)).unwrap();
        // Nothing is refused to root: nothing to show.
        // SAFETY: geteuid has no preconditions.
        if unsafe { libc::geteuid() } == 0 {
            return;
        }
        let placed = placed.unwrap();
        assert_eq!(placed.parent(), Some(root.as_path()));
        assert_eq!(told, vec![placed.clone()], "told before it moved");
        assert_eq!(std::fs::read(&placed).unwrap(), b"ts");
    }

    #[test]
    fn work_files_are_named_for_their_recording() {
        let token = new_token();
        assert_eq!(parse_work_name(&work_name(7, Some(&token))), Some((7, Some(token.clone()))));
        assert_eq!(parse_work_name(&work_name(7, None)), Some((7, None)));
        for not_one in ["7", "x.ts", "-7.ts", "0.ts", "7-short.ts", "7-ABCDEF123456.ts", ".ts"] {
            assert_eq!(parse_work_name(not_one), None, "{not_one}");
        }
    }

    #[test]
    fn a_recording_lands_below_its_library_under_a_name_of_its_own() {
        let dir = crate::testing::tempdir();
        let root = dir.path().join("TV");
        std::fs::create_dir(&root).unwrap();
        let rel = relative(&Named { subtitle: Some("Tonight".into()), ..named("News") });
        let write = |id: i64| {
            let (path, mut file) = open_temp(&root, id, None, true).unwrap();
            io::Write::write_all(&mut file, b"ts").unwrap();
            path
        };
        let first = place(&write(1), &root, &rel, |_| Ok(())).unwrap();
        assert_eq!(first, root.join("News/News - 2026-12-20 - Tonight.ts"));
        assert_eq!(std::fs::read(&first).unwrap(), b"ts");
        // Taken: with its time, then numbered.
        let second = place(&write(2), &root, &rel, |_| Ok(())).unwrap();
        assert!(second.ends_with("News/News - 2026-12-20 (20.30) - Tonight.ts"), "{second:?}");
        let third = place(&write(3), &root, &rel, |_| Ok(())).unwrap();
        assert!(third.ends_with("News/News - 2026-12-20 (20.30) - Tonight (2).ts"), "{third:?}");
        assert!(!temp_of(&root, 1, None).exists());
        // Added to after a restart, not begun again.
        let path = write(4);
        write(4);
        assert_eq!(std::fs::read(&path).unwrap(), b"tsts");
        // A recording begun anew over a file of the same id left behind.
        let (_, file) = open_temp(&root, 4, None, false).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 0);
    }

    #[test]
    fn a_folder_that_is_a_link_or_leads_out_is_refused() {
        let dir = crate::testing::tempdir();
        let root = dir.path().join("TV");
        let outside = dir.path().join("elsewhere");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::create_dir_all(&outside).unwrap();
        for bad in ["..", ".", "", "a/b", "a\\b"] {
            assert!(make_folders(&root, &[bad.to_owned()]).is_err(), "{bad}");
        }
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, root.join("News")).unwrap();
            let rel = relative(&named("News"));
            let (temp, _) = open_temp(&root, 1, None, false).unwrap();
            assert!(place(&temp, &root, &rel, |_| Ok(())).is_err());
            assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0, "nothing was written through the link");
            // The temporary folder or file a link: refused too.
            let other = dir.path().join("other");
            std::fs::create_dir_all(&other).unwrap();
            std::os::unix::fs::symlink(&outside, other.join(TEMP_DIR)).unwrap();
            assert!(open_temp(&other, 1, None, false).is_err());
            std::fs::remove_file(temp_of(&root, 2, None)).ok();
            std::os::unix::fs::symlink(outside.join("x.ts"), temp_of(&root, 2, None)).unwrap();
            assert!(open_temp(&root, 2, None, false).is_err());
            assert!(!outside.join("x.ts").exists());
            // Nor a hard link to a file elsewhere.
            std::fs::write(outside.join("z.ts"), b"").unwrap();
            std::fs::hard_link(outside.join("z.ts"), temp_of(&root, 4, None)).unwrap();
            assert!(open_temp(&root, 4, None, true).is_err());
            // A file where a name is taken is never written through.
            let target = root.join("Films/Film");
            std::fs::create_dir_all(&target).unwrap();
            std::os::unix::fs::symlink(outside.join("y.ts"), target.join("Film.ts")).unwrap();
            let (temp, _) = open_temp(&root, 3, None, false).unwrap();
            let placed = place(&temp, &root, &relative(&Named { film: true, ..named("Film") }), |_| Ok(())).unwrap();
            assert!(placed.ends_with("Films/Film/Film (2).ts"), "{placed:?}");
            assert!(!outside.join("y.ts").exists());
        }
    }

    #[test]
    fn a_move_across_file_systems_copies() {
        let dir = crate::testing::tempdir();
        let root = dir.path().join("TV");
        std::fs::create_dir(&root).unwrap();
        let (temp, mut file) = open_temp(&root, 1, None, false).unwrap();
        io::Write::write_all(&mut file, b"packets").unwrap();
        let across = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::CrossesDevices));
        let placed =
            place_with(&temp, &root, &relative(&Named { film: true, ..named("Heat") }), &mut |_| Ok(()), across)
                .unwrap();
        assert_eq!(std::fs::read(placed).unwrap(), b"packets");
        assert!(!temp.exists());
        // Any other failure leaves the recording where it was, and no empty file.
        let (temp, _) = open_temp(&root, 2, None, false).unwrap();
        let broken = |_: &Path, _: &Path| Err(io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(
            place_with(&temp, &root, &relative(&Named { film: true, ..named("Ronin") }), &mut |_| Ok(()), broken)
                .is_err()
        );
        assert!(temp.exists() && !root.join("Films/Ronin/Ronin.ts").exists());
        // Nor a half-copied file beside it.
        let leftovers = std::fs::read_dir(root.join("Films/Heat")).unwrap().count();
        assert_eq!(leftovers, 1, "only the film, no hidden copy");
    }

    #[cfg(unix)]
    #[test]
    fn files_and_folders_made_read_as_their_folder_does() {
        use std::os::unix::fs::PermissionsExt;
        let dir = crate::testing::tempdir();
        let root = dir.path().join("TV");
        std::fs::create_dir(&root).unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o775)).unwrap();
        let (temp, _) = open_temp(&root, 1, None, false).unwrap();
        let placed = place(&temp, &root, &relative(&named("News")), |_| Ok(())).unwrap();
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&root.join("News")), 0o775);
        assert_eq!(mode(&placed), 0o664);
    }

    #[test]
    fn free_space_is_read() {
        let dir = crate::testing::tempdir();
        assert!(free_bytes(dir.path()).unwrap() > 0);
    }
}

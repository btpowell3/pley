//! Drives within a library folder, beside other media: one mounted there,
//! or one a link leads to ([`Drive`]).
//!
//! When such a drive goes away it leaves an empty folder where it was, or
//! none, and the library folder looks as if its titles had been deleted. So
//! a scan records which folder a drive is while it finds media there, as it
//! does of library folders (`library_folders`), and when it finds none any
//! more ([`look`]):
//!
//! - the same folder was emptied, and its titles go;
//! - another folder, or one that can't be read, says the drive is away;
//! - so does no folder, unless it was a link: deleting one is how people
//!   take what it leads to out of a library.
//!
//! Each is told by its own media: a drive mounted in another one may stay
//! where that one goes.
//!
//! Titles on a drive that is away stay, until it is back or an administrator
//! says that it won't be ([`forget`]). Where a system doesn't say which
//! folder is which (Windows), no drive is recorded.
//!
//! A pool of disks (mergerfs, say) that goes on without one of them is the
//! same folder with fewer files, which nothing tells from files deleted.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::walk::{Drive, FolderId, Walked, folder_id, walk};
use super::{LibraryKind, LibraryRow};
use crate::db::Db;
use crate::util::path_str;

/// Rows written per transaction: a library made of links to another drive
/// has as many drives as titles.
const BATCH: usize = 500;

/// The folders recorded of a library.
#[derive(Debug, Default)]
pub struct Recorded {
    /// Its library folders, and those it had.
    pub folders: HashMap<String, FolderId>,
    /// The drives within its library folders.
    pub drives: HashMap<PathBuf, Drive>,
}

/// The folders recorded of `lib`, the drives apart from the rest.
pub async fn recorded(db: &Db, lib: &LibraryRow) -> sqlx::Result<Recorded> {
    let roots = lib.paths();
    let rows: Vec<(String, i64, i64, Option<i64>, bool)> =
        sqlx::query_as("SELECT path, device, inode, created, link FROM library_folders WHERE library_id = ?")
            .bind(lib.id)
            .fetch_all(&db.read)
            .await?;
    let mut recorded = Recorded::default();
    for (path, device, inode, created, link) in rows {
        let id = FolderId { device, inode, created };
        let folder = Path::new(&path);
        if roots.iter().all(|root| folder != root) && roots.iter().any(|root| folder.starts_with(root)) {
            recorded.drives.insert(folder.to_path_buf(), Drive { id, link });
        } else {
            recorded.folders.insert(path, id);
        }
    }
    Ok(recorded)
}

/// Whether `path` is on one of `drives` that is mounted, not linked.
pub fn mounted(drives: &HashMap<PathBuf, Drive>, path: &Path) -> bool {
    !drives.is_empty() && path.ancestors().any(|folder| drives.get(folder).is_some_and(|drive| !drive.link))
}

/// The one of `drives` that `path` is on: the innermost, where a drive is on
/// another.
pub fn drive_of<'a>(drives: &'a HashMap<PathBuf, Drive>, path: &Path) -> Option<&'a Path> {
    if drives.is_empty() {
        return None;
    }
    path.ancestors().find_map(|folder| drives.get_key_value(folder)).map(|(drive, _)| drive.as_path())
}

/// Those of the drives `known` that a scan `walked` found media on. Media on
/// another drive in one of them says nothing of it: that one may still be
/// mounted where this one isn't.
fn with_media<'a>(known: &'a HashMap<PathBuf, Drive>, walked: &Walked) -> HashSet<&'a Path> {
    let mut found = HashSet::new();
    if known.is_empty() {
        return found;
    }
    for file in &walked.media {
        for folder in file.path.ancestors() {
            if let Some((drive, _)) = known.get_key_value(folder) {
                found.insert(drive.as_path());
            }
            if walked.drives.contains_key(folder) {
                break;
            }
        }
    }
    found
}

/// What is at the path of a drive's folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum There {
    Nothing,
    Unreadable,
    /// A folder, and which one where the system says.
    Folder(Option<FolderId>),
}

fn there(path: &Path) -> There {
    match (std::fs::symlink_metadata(path), std::fs::read_dir(path)) {
        (Err(err), _) if matches!(err.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => There::Nothing,
        (Ok(_), Ok(_)) => There::Folder(folder_id(path)),
        // A link that leads nowhere is one of these.
        _ => There::Unreadable,
    }
}

/// Whether a drive no media was found on is away, by what is `there` now:
/// else it was emptied, or its link was deleted. `came` says whether the
/// folder, still the drive's, holds media after all: it was mounted while
/// the library was scanned.
fn is_away(drive: &Drive, there: There, came: impl FnOnce() -> bool) -> bool {
    match there {
        There::Nothing => !drive.link,
        There::Unreadable => true,
        There::Folder(id) => !id.is_some_and(|id| id.same_folder(&drive.id)) || came(),
    }
}

/// Whether media is in the folder `path`, not on another drive in it, or it
/// can't be told: the folder can't be read, or isn't the one it was a moment
/// ago (`there`).
fn may_hold_media(path: &Path, there: There, kind: LibraryKind) -> bool {
    let walked = walk(&[path.to_path_buf()], kind);
    let its_own = |file: &Path| !file.ancestors().any(|folder| walked.drives.contains_key(folder));
    walked.media.iter().any(|file| its_own(&file.path)) || walked.maybe_unavailable(path) || self::there(path) != there
}

/// Whether nothing is left of the drive at `path`: neither its folder nor
/// media in another one, so that a scan finds its titles deleted once it is
/// forgotten ([`forget`]).
pub fn is_gone(path: &Path, drive: &Drive, kind: LibraryKind) -> bool {
    match there(path) {
        There::Nothing => true,
        There::Unreadable => false,
        folder @ There::Folder(id) => {
            !id.is_some_and(|id| id.same_folder(&drive.id)) && !may_hold_media(path, folder, kind)
        }
    }
}

/// The drives of a library that are away.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Away {
    /// Those with files of the library, which stay.
    pub drives: Vec<PathBuf>,
    /// Those to name to people: a drive on another one that is away isn't
    /// named besides it.
    pub named: Vec<PathBuf>,
}

/// A drive to tell whether it is away.
#[derive(Debug, Clone, Copy)]
struct Asked {
    drive: Drive,
    /// Media was found on it: it is there.
    found: bool,
    /// Whether it is away decides on files of its own, not only on what a
    /// link on it that is gone means.
    decides: bool,
}

/// Which of the drives `known` in a library are away, after a scan `walked`
/// it, all of it or where it `covers`; and records those media was found on
/// as they are now. `files` are the library's known files.
pub async fn look<'a>(
    db: &Db,
    lib: &LibraryRow,
    known: &HashMap<PathBuf, Drive>,
    walked: &Walked,
    files: impl Iterator<Item = &'a Path>,
    covers: &(dyn Fn(&Path) -> bool + Send + Sync),
) -> anyhow::Result<Away> {
    let (roots, kind) = (lib.paths(), lib.kind());
    let with_media = with_media(known, walked);
    let with_files: HashSet<&Path> = files.filter_map(|file| drive_of(known, file)).collect();
    // Those with a file on another drive in them too.
    let around_files: HashSet<&Path> =
        with_files.iter().flat_map(|drive| drive.ancestors()).filter(|folder| known.contains_key(*folder)).collect();

    // A known drive stays as it was recorded until media is found on it
    // again: what is at its place now may be its mount point, with another
    // drive in it. It is forgotten when media is found there on no other
    // drive than the library folder's, or none of the library's files is in
    // it.
    let found: Vec<(&PathBuf, &Drive)> = walked
        .drives
        .iter()
        .filter(|(path, drive)| match known.get(*path) {
            Some(known) => known != *drive && with_media.contains(path.as_path()),
            None => !roots.contains(path),
        })
        .collect();
    let past: Vec<&PathBuf> = known
        .keys()
        .filter(|path| match with_media.contains(path.as_path()) {
            true => covers(path) && !walked.drives.contains_key(*path),
            false => !around_files.contains(path.as_path()),
        })
        .collect();
    record(db, lib.id, &found).await?;
    remove(db, lib.id, &past).await?;

    // Those without media, and the drives they are on. What a folder that
    // can't be read holds stays anyway.
    let mut asked: BTreeMap<PathBuf, Asked> = BTreeMap::new();
    let without_media =
        with_files.iter().filter(|path| !with_media.contains(*path) && covers(path) && !walked.maybe_unavailable(path));
    for path in without_media {
        for folder in path.ancestors() {
            let Some(drive) = known.get(folder) else { continue };
            let found = with_media.contains(folder);
            let asked = asked.entry(folder.to_path_buf()).or_insert(Asked { drive: *drive, found, decides: false });
            asked.decides |= folder == *path;
        }
    }
    if asked.is_empty() {
        return Ok(Away::default());
    }
    let away =
        crate::util::blocking(move || Ok(tell(asked, there, |path, there| may_hold_media(path, there, kind)))).await?;
    for path in &away.named {
        tracing::warn!("no media was found in {}; assuming its drive is not mounted", path.display());
    }
    Ok(away)
}

/// Which of the drives `asked` about are away, by what is `there` now, and
/// whether one that is still there `came` during the scan ([`is_away`]).
fn tell(asked: BTreeMap<PathBuf, Asked>, there: impl Fn(&Path) -> There, came: impl Fn(&Path, There) -> bool) -> Away {
    /// What was told of a drive.
    struct Told {
        away: bool,
        /// Not even its folder is there.
        nothing: bool,
        /// The outermost of the drives that are away with it.
        named: PathBuf,
    }
    let mut away = Away::default();
    let mut told: HashMap<PathBuf, Told> = HashMap::new();
    // A folder comes before those in it.
    for (path, Asked { drive, found, decides }) in asked {
        let above = path.ancestors().skip(1).find_map(|folder| told.get(folder));
        let there = if found { There::Folder(Some(drive.id)) } else { there(&path) };
        let nothing = there == There::Nothing;
        let is_away = match above {
            // It went with the drive it is on, or with the link to it; or a
            // link was on a drive that is away.
            Some(above) if nothing && (above.nothing || drive.link) => above.away,
            _ => !found && is_away(&drive, there, || decides && came(&path, there)),
        };
        let named = above.filter(|above| above.away).map_or_else(|| path.clone(), |above| above.named.clone());
        if decides && is_away {
            away.drives.push(path.clone());
            if !away.named.contains(&named) {
                away.named.push(named.clone());
            }
        } else if decides {
            tracing::info!("{} was emptied, or its link deleted; its titles go", path.display());
        }
        told.insert(path, Told { away: is_away, nothing, named });
    }
    away
}

async fn record(db: &Db, library_id: i64, drives: &[(&PathBuf, &Drive)]) -> sqlx::Result<()> {
    for chunk in drives.chunks(BATCH) {
        let mut tx = db.write.begin().await?;
        for (path, Drive { id, link }) in chunk {
            sqlx::query(
                "INSERT INTO library_folders (library_id, path, device, inode, created, link) VALUES (?, ?, ?, ?, ?, ?)
                 ON CONFLICT (library_id, path) DO UPDATE SET device = excluded.device, inode = excluded.inode,
                    created = excluded.created, link = excluded.link",
            )
            .bind(library_id)
            .bind(path_str(path))
            .bind(id.device)
            .bind(id.inode)
            .bind(id.created)
            .bind(link)
            .execute(&mut *tx)
            .await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

async fn remove(db: &Db, library_id: i64, drives: &[&PathBuf]) -> sqlx::Result<()> {
    for chunk in drives.chunks(BATCH) {
        let mut tx = db.write.begin().await?;
        for path in chunk {
            sqlx::query("DELETE FROM library_folders WHERE library_id = ? AND path = ?")
                .bind(library_id)
                .bind(path_str(path))
                .execute(&mut *tx)
                .await?;
        }
        tx.commit().await?;
    }
    Ok(())
}

/// Forgets the drive at `path` in the library, and those on it: the next
/// scan of the whole library takes their titles for deleted, unless it finds
/// them.
pub async fn forget(db: &Db, lib: &LibraryRow, path: &Path) -> sqlx::Result<()> {
    let drives = recorded(db, lib).await?.drives;
    let on_it: Vec<&PathBuf> = drives.keys().filter(|drive| drive.starts_with(path)).collect();
    remove(db, lib.id, &on_it).await
}

/// Of the files `kept` for a drive that is away, with their titles, those
/// whose title has got another file in the scan, which it plays from:
/// `written` are the titles files were written to.
pub async fn replaced(db: &Db, kept: &[(i64, i64)], written: &HashSet<i64>) -> anyhow::Result<Vec<i64>> {
    let files: Vec<i64> = kept.iter().filter(|(_, title)| written.contains(title)).map(|(file, _)| *file).collect();
    if files.is_empty() {
        return Ok(files);
    }
    Ok(sqlx::query_scalar(
        "SELECT f.id FROM media_files f WHERE f.id IN (SELECT value FROM json_each(?1))
         AND EXISTS (SELECT 1 FROM media_files o
                     WHERE o.item_id = f.item_id AND o.id NOT IN (SELECT value FROM json_each(?1)))",
    )
    .bind(serde_json::to_string(&files)?)
    .fetch_all(&db.read)
    .await?)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: FolderId = FolderId { device: 7, inode: 2, created: Some(50) };

    #[test]
    fn a_drive_is_away_unless_it_is_known_to_be_there_or_its_link_is_gone() {
        let (mounted, linked) = (Drive { id: ID, link: false }, Drive { id: ID, link: true });
        let not_asked = || -> bool { panic!("nothing to look for media in") };
        assert!(is_away(&mounted, There::Nothing, not_asked));
        assert!(!is_away(&linked, There::Nothing, not_asked), "deleted");
        for drive in [mounted, linked] {
            assert!(is_away(&drive, There::Unreadable, not_asked));
            // The mount point without its drive, another drive with the same
            // first folder, and a system that can't tell.
            for other in [
                Some(FolderId { device: 1, inode: 900, created: Some(50) }),
                Some(FolderId { device: 8, ..ID }),
                Some(FolderId { created: Some(51), ..ID }),
                None,
            ] {
                assert!(is_away(&drive, There::Folder(other), not_asked), "{other:?}");
            }
            for same in [ID, FolderId { created: None, ..ID }] {
                assert!(!is_away(&drive, There::Folder(Some(same)), || false), "emptied");
                assert!(is_away(&drive, There::Folder(Some(same)), || true), "mounted since");
            }
        }
    }

    #[test]
    fn files_are_told_to_be_on_a_drive_by_the_folders_they_are_in() {
        let drives = HashMap::from([
            (PathBuf::from("/m/usb"), Drive { id: ID, link: false }),
            (PathBuf::from("/m/usb/more"), Drive { id: ID, link: false }),
            (PathBuf::from("/m/Film (2001)"), Drive { id: ID, link: true }),
        ]);
        assert!(mounted(&drives, Path::new("/m/usb/Film (2002)/Film.mkv")));
        assert!(!mounted(&drives, Path::new("/m/usb 1/Film (2002)/Film.mkv")));
        assert!(!mounted(&drives, Path::new("/m/Film (2001)/Film.mkv")), "a link");
        let on = |file: &str| drive_of(&drives, Path::new(file)).map(|drive| drive.to_str().unwrap().to_owned());
        assert_eq!(on("/m/usb/Film.mkv").as_deref(), Some("/m/usb"));
        assert_eq!(on("/m/usb/more/Film.mkv").as_deref(), Some("/m/usb/more"));
        assert_eq!(on("/m/Film (2001) 2/Film.mkv"), None);
    }

    #[test]
    fn media_on_a_drive_says_nothing_of_the_drive_around_it() {
        let drive = Drive { id: ID, link: false };
        let drives =
            |paths: &[&str]| -> HashMap<PathBuf, Drive> { paths.iter().map(|path| (path.into(), drive)).collect() };
        let known = drives(&["/m/nas", "/m/nas/more"]);
        let with = |media: &[&str], there: &[&str]| {
            let media = media.iter().map(|path| super::super::walk::FoundFile {
                kind: super::super::LibraryKind::Movies,
                naming_root: None,
                path: path.into(),
                root: "/m".into(),
                size: 1,
                mtime: 1,
                extra: None,
                device: None,
            });
            let walked = Walked { media: media.collect(), drives: drives(there), ..Default::default() };
            let mut found: Vec<String> =
                with_media(&known, &walked).into_iter().map(|path| path.to_str().unwrap().to_owned()).collect();
            found.sort();
            found
        };
        let (outer, inner) = ("/m/nas/Film.mkv", "/m/nas/more/Film.mkv");
        assert_eq!(with(&[outer, inner], &["/m/nas", "/m/nas/more"]), ["/m/nas", "/m/nas/more"]);
        // The outer one's mount point is on the library folder's disk, or on
        // another.
        assert_eq!(with(&[inner], &["/m/nas/more"]), ["/m/nas/more"]);
        assert_eq!(with(&[inner], &["/m/nas", "/m/nas/more"]), ["/m/nas/more"]);
        // The outer one's own media in what was the inner one's folder, or
        // both copied to the library folder's disk.
        assert_eq!(with(&[inner], &["/m/nas"]), ["/m/nas", "/m/nas/more"]);
        assert_eq!(with(&[inner], &[]), ["/m/nas", "/m/nas/more"]);
        assert_eq!(with(&["/m/Film.mkv"], &[]), [""; 0]);
    }

    #[test]
    fn a_drive_on_another_is_away_for_itself() {
        const OTHER: There = There::Folder(Some(FolderId { device: 1, inode: 900, created: None }));
        const SAME: There = There::Folder(Some(ID));
        // Of each, from the outermost: its path, whether it is a link, and
        // what is there now (none: media was found on it).
        let told = |drives: &[(&str, bool, Option<There>)]| {
            let asked = |link, found| Asked { drive: Drive { id: ID, link }, found, decides: !found };
            let away = tell(
                drives.iter().map(|(path, link, there)| (path.into(), asked(*link, there.is_none()))).collect(),
                |path| drives.iter().find(|(of, ..)| path == Path::new(of)).unwrap().2.expect("not asked about"),
                |_, _| false,
            );
            let names = |paths: Vec<PathBuf>| {
                paths.iter().map(|path| path.to_str().unwrap().to_owned()).collect::<Vec<_>>().join(" ")
            };
            (names(away.drives), names(away.named))
        };
        let both = |away: &str, named: &str| (away.to_owned(), named.to_owned());
        let (outer, inner) = ("/m/nas", "/m/nas/more");
        // The outer one went, with the inner one or without.
        for gone in [There::Nothing, OTHER] {
            for link in [false, true] {
                let went = told(&[(outer, false, Some(gone)), (inner, link, Some(There::Nothing))]);
                assert_eq!(went, both("/m/nas /m/nas/more", outer), "{gone:?} {link}");
            }
        }
        assert_eq!(told(&[(outer, false, Some(OTHER)), (inner, false, Some(SAME))]), both(outer, outer), "emptied");
        // The outer one is there, with its media or emptied.
        for there in [None, Some(SAME)] {
            let without = |link, gone| told(&[(outer, false, there), (inner, link, Some(gone))]);
            assert_eq!(without(false, There::Nothing), both(inner, inner));
            assert_eq!(without(false, OTHER), both(inner, inner));
            assert_eq!(without(true, There::Nothing), both("", ""), "its link was deleted");
        }
        // The link to the outer one was deleted, and took the inner one along.
        assert_eq!(told(&[(outer, true, Some(There::Nothing)), (inner, false, Some(There::Nothing))]), both("", ""));
        // One in the middle that is there parts those around it.
        let far = "/m/nas/more/far";
        assert_eq!(
            told(&[(outer, false, Some(OTHER)), (inner, false, None), (far, true, Some(There::Nothing))]),
            both(outer, outer)
        );
        assert_eq!(
            told(&[(outer, false, Some(OTHER)), (inner, false, None), (far, false, Some(There::Nothing))]),
            both("/m/nas /m/nas/more/far", "/m/nas /m/nas/more/far")
        );
    }

    #[test]
    fn a_drive_asked_about_for_a_link_on_it_only_names_it() {
        let asked = |link, decides| Asked { drive: Drive { id: ID, link }, found: false, decides };
        let drives =
            || BTreeMap::from([("/m/nas".into(), asked(false, false)), ("/m/nas/a".into(), asked(true, true))]);
        let gone = tell(drives(), |_| There::Nothing, |_, _| panic!("no files of its own"));
        assert_eq!(gone, Away { drives: vec!["/m/nas/a".into()], named: vec!["/m/nas".into()] });
        let there = |path: &Path| match path.ends_with("a") {
            true => There::Nothing,
            false => There::Folder(Some(ID)),
        };
        assert_eq!(tell(drives(), there, |_, _| panic!("no files of its own")), Away::default());
    }

    #[test]
    fn what_is_at_a_drives_folder_is_looked_at_again() {
        let dir = crate::testing::tempdir();
        let folder = dir.path().join("usb");
        let drive = Drive { id: ID, link: false };
        assert_eq!(there(&folder), There::Nothing);
        assert!(is_gone(&folder, &drive, LibraryKind::Movies));
        std::fs::create_dir(&folder).unwrap();
        assert_eq!(there(&folder), There::Folder(folder_id(&folder)));
        assert!(is_gone(&folder, &drive, LibraryKind::Movies), "an empty mount point");
        if let Some(id) = folder_id(&folder) {
            assert!(!is_gone(&folder, &Drive { id, ..drive }, LibraryKind::Movies), "there, though empty");
        }
        let at = there(&folder);
        assert!(!may_hold_media(&folder, at, LibraryKind::Movies));
        std::fs::write(folder.join("Film (2001).mkv"), b"x").unwrap();
        assert!(may_hold_media(&folder, at, LibraryKind::Movies));
        assert!(!is_gone(&folder, &drive, LibraryKind::Movies));
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(may_hold_media(&folder, at, LibraryKind::Movies), "it can't be told any more");
        std::fs::write(&folder, b"x").unwrap();
        assert_eq!(there(&folder), There::Unreadable, "no folder at all");
    }
}

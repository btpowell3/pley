//! The USB drive plugged into the console: the first one the app can read, for as long as it is
//! plugged in, followed as drives come and go on a thread of its own (`pley-drives`).
//!
//! The system lists the drives among its known folders for an app whose package declares
//! `removableStorage`, and tells a device watcher when one comes or goes. Microsoft counts looking
//! for devices among what an app on a console can't rely on
//! (<https://learn.microsoft.com/uwp/extension-sdks/uwp-limitations-on-xbox>), so until the
//! watcher has told of a change, the letters in use are compared besides, which asks no disk
//! anything.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Condvar, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use pley_core::drive::DriveFiles;
use pley_core::{Drive, DriveSpace};
use windows::ApplicationModel::Core::CoreApplication;
use windows::Devices::Enumeration::{
    DeviceClass, DeviceInformation, DeviceInformationUpdate, DeviceWatcher, DeviceWatcherStatus,
};
use windows::Foundation::{EventHandler, IReference, TypedEventHandler};
use windows::Storage::{KnownFolders, StorageFolder};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::core::{HSTRING, IInspectable, Interface, Result};
use windows_collections::IIterable;

use crate::files::AppFiles;

/// When the drives are looked at after news: a drive is told of before its files can be read, and
/// a disk that has to spin up takes longer.
const LOOKS: [Duration; 4] = [Duration::ZERO, Duration::from_secs(1), Duration::from_secs(4), Duration::from_secs(10)];
/// How often the letters are compared while no watcher tells of drives.
const COMPARE: Duration = Duration::from_secs(3);
/// The longest the first look is waited for.
const FIRST_LOOK: Duration = Duration::from_secs(1);
/// `DRIVE_CDROM`.
const DISC: u32 = 5;

/// What is plugged in, as last seen.
#[derive(Default)]
pub struct Plugged {
    /// None until the first look.
    seen: Mutex<Option<Option<Drive>>>,
    there: Condvar,
}

impl Plugged {
    pub fn now(&self) -> Option<Drive> {
        self.seen.lock().unwrap_or_else(PoisonError::into_inner).clone().flatten()
    }

    /// The same, once the drives were looked at a first time, or that took too long.
    pub fn at_start(&self) -> Option<Drive> {
        let seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let (seen, _) =
            self.there.wait_timeout_while(seen, FIRST_LOOK, |s| s.is_none()).unwrap_or_else(PoisonError::into_inner);
        seen.clone().flatten()
    }

    /// Whether that is news. The first look finding nothing isn't.
    pub fn set(&self, drive: Option<Drive>) -> bool {
        let was = self.seen.lock().unwrap_or_else(PoisonError::into_inner).replace(drive.clone());
        self.there.notify_all();
        was.flatten() != drive
    }
}

/// What makes the thread look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum News {
    /// The watcher told of a storage device that came or went: it sees them.
    Device,
    /// The watcher ended.
    Blind,
    /// The drives may be others than they were: the app was away, or the watcher lists what was
    /// there before it, which doesn't say that it will tell of a change.
    Perhaps,
}

/// Follows the drives from now on. `told` hears what is plugged in at each look, and says whether
/// anyone still wants to know.
pub fn follow(told: impl Fn(Option<Drive>) -> bool + Send + 'static) -> std::io::Result<()> {
    let (tx, rx) = channel();
    thread::Builder::new().name("pley-drives".into()).spawn(move || {
        let watcher = watch(&tx).inspect_err(|e| log::info!("no watcher of drives: {e}")).ok();
        let resumed = tx.clone();
        let handler = EventHandler::<IInspectable>::new(move |_, _| {
            let _ = resumed.send(News::Perhaps);
            Ok(())
        });
        let _ = CoreApplication::Resuming(&handler);
        run(&rx, told);
        if let Some(watcher) = watcher {
            let _ = watcher.Stop();
        }
    })?;
    Ok(())
}

/// Tells `news` of each storage device that comes and goes.
fn watch(news: &Sender<News>) -> Result<DeviceWatcher> {
    let watcher = DeviceInformation::CreateWatcherDeviceClass(DeviceClass::PortableStorageDevice)?;
    let listed = Arc::<AtomicBool>::default();
    let tell = || {
        let (news, listed) = (news.clone(), listed.clone());
        move || {
            let _ = news.send(if listed.load(Ordering::SeqCst) { News::Device } else { News::Perhaps });
            Ok(())
        }
    };
    let (came, went, changed, ended) = (tell(), tell(), tell(), news.clone());
    watcher.Added(&TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, _| came()))?;
    watcher.Removed(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, _| went()))?;
    watcher.Updated(&TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, _| changed()))?;
    watcher.EnumerationCompleted(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |_, _| {
        listed.store(true, Ordering::SeqCst);
        Ok(())
    }))?;
    watcher.Stopped(&TypedEventHandler::<DeviceWatcher, IInspectable>::new(move |watcher, _| {
        if watcher.ok().and_then(|w| w.Status()) == Ok(DeviceWatcherStatus::Aborted) {
            let _ = ended.send(News::Blind);
        }
        Ok(())
    }))?;
    watcher.Start()?;
    Ok(watcher)
}

fn run(news: &Receiver<News>, told: impl Fn(Option<Drive>) -> bool) {
    let mut pace = Pace::new(Instant::now());
    let mut letters = letters_in_use();
    let mut drive: Option<Drive> = None;
    loop {
        if pace.look(Instant::now()) {
            match plugged_in(drive.as_ref().map(|d| &*d.root)) {
                Ok(found) => drive = found,
                // No news of the drive: a video on it plays on, and the next look says more.
                Err(e) => log::warn!("the drives can't be listed: {e}"),
            }
            if !told(drive.clone()) {
                return;
            }
        }
        let next = match pace.wait(Instant::now()) {
            Some(wait) => news.recv_timeout(wait),
            None => news.recv().map_err(|_| RecvTimeoutError::Disconnected),
        };
        let now = Instant::now();
        match next {
            Ok(what) => pace.heard(what, now),
            Err(RecvTimeoutError::Timeout) => {
                let in_use = letters_in_use();
                if std::mem::replace(&mut letters, in_use) != in_use {
                    pace.again(now);
                }
            }
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// When to look at the drives, and when to compare the letters.
struct Pace {
    /// The looks still to come, the next one last.
    looks: Vec<Instant>,
    /// A watcher tells of drives.
    told: bool,
}

impl Pace {
    fn new(now: Instant) -> Pace {
        let mut pace = Pace { looks: Vec::new(), told: false };
        pace.again(now);
        pace
    }

    /// Something changed: looks now, and a few times more.
    fn again(&mut self, now: Instant) {
        self.looks = LOOKS.iter().rev().map(|after| now + *after).collect();
    }

    fn heard(&mut self, news: News, now: Instant) {
        self.told = match news {
            News::Device => true,
            News::Blind => false,
            News::Perhaps => self.told,
        };
        self.again(now);
    }

    /// Whether it is time to look; what was missed meanwhile is one look.
    fn look(&mut self, now: Instant) -> bool {
        let before = self.looks.len();
        self.looks.retain(|at| *at > now);
        self.looks.len() < before
    }

    /// How long until there is something to do; none: until there is news.
    fn wait(&self, now: Instant) -> Option<Duration> {
        let look = self.looks.last().map(|at| at.saturating_duration_since(now));
        if self.told { look } else { Some(look.map_or(COMPARE, |look| look.min(COMPARE))) }
    }
}

/// A bit for each drive letter in use.
fn letters_in_use() -> u32 {
    // SAFETY: takes nothing and answers a number.
    unsafe { GetLogicalDrives() }
}

/// The drive at `now` while it can be read, whatever else is plugged in; else the first the app can
/// read; else the first there is, as one it can't.
fn plugged_in(now: Option<&Path>) -> Result<Option<Drive>> {
    let roots = drives()?.into_iter().map(|(root, _)| root);
    Ok(first(now, roots, |root| {
        AppFiles.list(root).inspect_err(|e| log::info!("a drive can't be read: {}", e.kind())).is_ok()
    }))
}

fn first(now: Option<&Path>, roots: impl Iterator<Item = PathBuf>, readable: impl Fn(&Path) -> bool) -> Option<Drive> {
    let mut roots: Vec<_> = roots.collect();
    roots.sort_by_key(|root| Some(&**root) != now);
    let mut unreadable = None;
    for root in roots {
        if readable(&root) {
            return Some(Drive { root, hidden: false });
        }
        unreadable.get_or_insert(root);
    }
    unreadable.map(|root| Drive { root, hidden: true })
}

/// The drives plugged in, without discs, and without phones and cameras, which have no path.
fn drives() -> Result<Vec<(PathBuf, StorageFolder)>> {
    let mut drives = Vec::new();
    for folder in KnownFolders::RemovableDevices()?.GetFoldersAsyncOverloadDefaultOptionsStartAndCount()?.join()? {
        let path = folder.Path()?;
        // SAFETY: the path ends in NUL, as every HSTRING does.
        if !path.is_empty() && unsafe { GetDriveTypeW(&path) } != DISC {
            drives.push((PathBuf::from(path.to_os_string()), folder));
        }
    }
    Ok(drives)
}

/// The system's folder at `root`.
fn folder(root: &Path) -> Result<StorageFolder> {
    let listed = drives().ok().and_then(|all| all.into_iter().find(|(path, _)| path == root));
    match listed {
        Some((_, folder)) => Ok(folder),
        None => StorageFolder::GetFolderFromPathAsync(&HSTRING::from(root))?.join(),
    }
}

/// How full the drive at `root` is.
pub fn space(root: &Path) -> Option<DriveSpace> {
    let (free, total) = (HSTRING::from("System.FreeSpace"), HSTRING::from("System.Capacity"));
    let asked = || {
        let names = IIterable::from(vec![free.clone(), total.clone()]);
        let said = folder(root)?.Properties()?.RetrievePropertiesAsync(&names)?.join()?;
        let bytes = |name: &HSTRING| said.Lookup(name)?.cast::<IReference<u64>>()?.Value();
        Ok(DriveSpace { free: bytes(&free)?, total: bytes(&total)? })
    };
    asked().inspect_err(|e: &windows::core::Error| log::info!("the drive doesn't say how full it is: {e}")).ok()
}

/// The name of the drive at `root` as the system shows it, without its letter.
pub fn name(root: &Path) -> Option<String> {
    let shown = folder(root).and_then(|f| f.DisplayName()).ok()?.to_string();
    without_letter(&shown)
}

/// "KINGSTON" of "KINGSTON (E:)"; none where the letter is all there is.
fn without_letter(shown: &str) -> Option<String> {
    let is_letter = |s: &str| s.len() == 2 && s.ends_with(':');
    let name = match shown.trim().strip_suffix(')').and_then(|s| s.rsplit_once('(')) {
        Some((name, letter)) if is_letter(letter) => name.trim(),
        _ => shown.trim().trim_end_matches('\\'),
    };
    (!name.is_empty() && !is_letter(name)).then(|| name.to_owned())
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize};

    use super::*;

    #[test]
    fn the_first_drive_the_app_can_read_is_the_drive() {
        let roots = || ["E:\\", "F:\\", "G:\\"].map(PathBuf::from).into_iter();
        let drive = |root: &str, hidden| Some(Drive { root: root.into(), hidden });
        let first = |now: Option<&str>, readable: fn(&Path) -> bool| first(now.map(Path::new), roots(), readable);
        assert_eq!(first(None, |_| true), drive("E:\\", false));
        assert_eq!(first(None, |root| root == Path::new("G:\\")), drive("G:\\", false));
        assert_eq!(first(None, |_| false), drive("E:\\", true), "plugged in, but not to be read");
        // The one in use stays it, until it goes.
        assert_eq!(first(Some("F:\\"), |_| true), drive("F:\\", false));
        assert_eq!(first(Some("F:\\"), |root| root != Path::new("F:\\")), drive("E:\\", false));
        assert_eq!(first(Some("H:\\"), |_| true), drive("E:\\", false));
        assert_eq!(super::first(None, std::iter::empty(), |_| true), None);
    }

    #[test]
    fn a_drives_name_goes_without_its_letter() {
        for (shown, name) in [
            ("KINGSTON (E:)", Some("KINGSTON")),
            ("Films (2019) (F:)", Some("Films (2019)")),
            ("Films (2019)", Some("Films (2019)")),
            ("(E:)", None),
            ("E:\\", None),
            ("", None),
        ] {
            assert_eq!(without_letter(shown).as_deref(), name, "{shown}");
        }
    }

    #[test]
    fn a_folder_says_its_name_and_how_full_its_disk_is() {
        // SAFETY: a thread of the test's own.
        let _ = unsafe { RoInitialize(RO_INIT_MULTITHREADED) };
        let dir = pley_core::device::scratch_dir("uwp-space");
        assert_eq!(name(&dir).as_deref(), dir.file_name().and_then(|n| n.to_str()));
        let space = space(&dir).unwrap();
        assert!(space.total > space.free && space.free > 0, "{space:?}");
        assert_eq!(super::space(&dir.join("gone")), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn news_makes_a_few_looks_and_then_none() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut pace = Pace::new(start);
        assert!(pace.look(start) && !pace.look(start));
        // No watcher has told of a change: the letters are compared meanwhile.
        assert_eq!(pace.wait(at(0)), Some(Duration::from_secs(1)));
        assert!(pace.look(at(1_000)) && pace.look(at(4_000)));
        assert_eq!(pace.wait(at(4_000)), Some(COMPARE));
        assert!(pace.look(at(30_000)));
        assert_eq!(pace.wait(at(30_000)), Some(COMPARE));
        pace.heard(News::Perhaps, at(30_000));
        assert!(pace.look(at(39_000)) && pace.look(at(40_000)));
        assert_eq!(pace.wait(at(40_000)), Some(COMPARE), "what was there before tells nothing");
        // Once one has, there is nothing to do until the next news.
        pace.heard(News::Device, at(40_000));
        assert!(pace.look(at(40_000)) && pace.look(at(60_000)), "looks missed are one");
        assert_eq!(pace.wait(at(60_000)), None);
        pace.heard(News::Perhaps, at(70_000));
        assert!(pace.look(at(70_000)));
        assert_eq!(pace.wait(at(80_000)), Some(Duration::ZERO));
        pace.heard(News::Blind, at(90_000));
        assert!(pace.look(at(200_000)));
        assert_eq!(pace.wait(at(200_000)), Some(COMPARE));
    }

    #[test]
    fn the_first_look_is_waited_for_and_each_change_is_told_once() {
        let plugged = std::sync::Arc::new(Plugged::default());
        assert_eq!(plugged.now(), None);
        let looking = plugged.clone();
        let drive = Some(Drive { root: "E:\\".into(), hidden: false });
        let found = drive.clone();
        let look = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            looking.set(found)
        });
        assert_eq!(plugged.at_start(), drive);
        assert!(look.join().unwrap());
        assert!(!plugged.set(drive.clone()) && plugged.set(None) && !plugged.set(None));
        assert_eq!(plugged.at_start(), None);
        assert!(!Plugged::default().set(None), "none at first is no news");
    }
}

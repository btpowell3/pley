//! The simulator's TV: a [`Device`] over pley-core's fake TV that leaves the
//! window when the app leaves, with a folder for a USB drive (`--drive`).

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};

use pley_base::{Tier, Waker};
use pley_core::{
    CapsOverrides, CapsReport, Device, DeviceEvent, DeviceInfo, Drive, DriveSpace, FakeDevice, PlayerEngine,
};
use pley_player::{SimClock, SimEngine};

/// The simulator's TV: a 2022 LG OLED's facts and capabilities, its folders under the data
/// folder, the tier asked for, and leaving that closes the window.
pub struct SimDevice {
    inner: FakeDevice,
    version: &'static str,
    tier: Tier,
    left: Arc<AtomicBool>,
    waker: Mutex<Option<Waker>>,
    /// The folder that stands in for a USB drive (`--drive`).
    drive: Mutex<Option<PathBuf>>,
}

impl SimDevice {
    /// A TV running the app's `version`, keeping its data under `root`. Its player is
    /// pley-player's [`SimEngine`] on the app's clock: no picture, but positions, seeks, the rate
    /// and the end as the TV's.
    pub fn new(root: PathBuf, tier: Option<Tier>, version: &'static str) -> SimDevice {
        let inner =
            FakeDevice::in_dir(root, || Box::new(SimEngine::new(SimClock::system()).0) as Box<dyn PlayerEngine>);
        let tier = tier.unwrap_or_else(|| inner.tier());
        SimDevice {
            inner,
            version,
            tier,
            left: Arc::new(AtomicBool::new(false)),
            waker: Mutex::new(None),
            drive: Mutex::new(None),
        }
    }

    /// Wakes `waker` when the app leaves.
    pub fn set_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap_or_else(|e| e.into_inner()) = Some(waker);
    }

    /// Makes `dir` the USB drive, plugged in.
    pub fn set_drive_folder(&self, dir: PathBuf) {
        *self.drive.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir);
        self.plug(true);
    }

    /// Plugs the drive in or pulls it out (the script's `drive:in` and `drive:out`); nothing
    /// without `--drive`.
    pub fn plug(&self, on: bool) {
        let dir = self.drive.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let Some(root) = dir else { return };
        self.inner.set_drive(on.then_some(Drive { root, hidden: false }));
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w.wake();
        }
    }

    /// Leaves the choices an Xbox does (`--xbox`).
    pub fn set_console(&self, on: bool) {
        self.inner.set_console(on);
    }

    /// The language of the TV's menus (`--locale`).
    pub fn set_languages(&self, languages: &[&str]) {
        self.inner.set_languages(languages);
    }

    /// Set once the app leaves.
    pub fn left(&self) -> Arc<AtomicBool> {
        self.left.clone()
    }
}

impl Device for SimDevice {
    fn info(&self) -> DeviceInfo {
        DeviceInfo { app_version: self.version.into(), ..self.inner.info() }
    }

    fn data_dir(&self) -> PathBuf {
        self.inner.data_dir()
    }

    fn cache_dir(&self) -> PathBuf {
        self.inner.cache_dir()
    }

    fn font_dirs(&self) -> Vec<PathBuf> {
        self.inner.font_dirs()
    }

    fn tier(&self) -> Tier {
        self.tier
    }

    fn caps(&self, overrides: &CapsOverrides) -> CapsReport {
        self.inner.caps(overrides)
    }

    fn local_ipv4(&self) -> Option<Ipv4Addr> {
        self.inner.local_ipv4()
    }

    fn clock_24h(&self) -> bool {
        self.inner.clock_24h()
    }

    fn languages(&self) -> Vec<String> {
        self.inner.languages()
    }

    fn screen_reader(&self) -> bool {
        self.inner.screen_reader()
    }

    fn keep_awake(&self, on: bool) {
        self.inner.keep_awake(on)
    }

    fn exit(&self) {
        self.left.store(true, Ordering::SeqCst);
        if let Some(w) = self.waker.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            w.wake();
        }
    }

    fn engine(&self) -> Box<dyn PlayerEngine> {
        self.inner.engine()
    }

    fn matches_frame_rate(&self) -> bool {
        self.inner.matches_frame_rate()
    }

    fn dolby_vision_choice(&self) -> bool {
        self.inner.dolby_vision_choice()
    }

    fn own_player_choice(&self) -> bool {
        self.inner.own_player_choice()
    }

    fn passthrough_choice(&self) -> bool {
        self.inner.passthrough_choice()
    }

    fn subscribe(&self, tx: Sender<DeviceEvent>) {
        self.inner.subscribe(tx)
    }

    fn drive(&self) -> Option<Drive> {
        self.inner.drive()
    }

    /// The folder's file system's, as the TV says of a drive (none on Windows: the caption stays
    /// empty).
    fn drive_space(&self, root: &Path) -> Option<DriveSpace> {
        self.drive().filter(|d| d.root == root)?;
        space(root)
    }

    fn drive_name(&self, root: &Path) -> Option<String> {
        self.inner.drive_name(root)
    }
}

#[cfg(unix)]
fn space(dir: &Path) -> Option<DriveSpace> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
    // SAFETY: a zeroed statvfs is a valid output buffer for statvfs(3).
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a NUL-terminated path and a valid buffer.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let unit = stat.f_frsize as u64;
    Some(DriveSpace {
        free: (stat.f_bavail as u64).saturating_mul(unit),
        total: (stat.f_blocks as u64).saturating_mul(unit),
    })
}

#[cfg(not(unix))]
fn space(_dir: &Path) -> Option<DriveSpace> {
    None
}

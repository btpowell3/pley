//! The console as the app sees it: its model and system, folders, network address, language and
//! clock, what plays on it, and leaving it.

use std::net::{IpAddr, Ipv4Addr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::thread;
use std::time::Duration;

use pley_base::{Tier, Waker};
use pley_core::device::{NowPlaying, Place};
use pley_core::{
    CapsOverrides, CapsReport, Device, DeviceEvent, DeviceInfo, Drive, DriveFiles, DriveSpace, Http, PlayerEngine,
};
use pley_platform::Platform;
use windows::ApplicationModel::Core::CoreApplication;
use windows::Networking::Connectivity::{NetworkInformation, NetworkStatusChangedEventHandler};
use windows::Networking::HostNameType;
use windows::Storage::ApplicationData;
use windows::System::Display::DisplayRequest;
use windows::System::Profile::AnalyticsInfo;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::UI::Core::CoreWindow;
use windows::Win32::Gaming::{
    GAMING_DEVICE_DEVICE_ID_XBOX_ONE, GAMING_DEVICE_DEVICE_ID_XBOX_ONE_S, GAMING_DEVICE_DEVICE_ID_XBOX_ONE_X,
    GAMING_DEVICE_DEVICE_ID_XBOX_ONE_X_DEVKIT, GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_S,
    GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_X, GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_X_DEVKIT,
    GetGamingDeviceModelInformation,
};
use windows::core::Result;

use crate::caps::{Facts, xbox_caps};
use crate::controls::Controls;
use crate::display::Display;
use crate::drives::{self, Plugged};
use crate::engine::{self, Engines};
use crate::files::AppFiles;
use crate::fonts;
use crate::narrator::Narrator;
use crate::window::{BackLeaves, XboxWindow};

/// The longest the console's address is waited for.
const ADDRESS_LIMIT: Duration = Duration::from_secs(1);

/// The consoles, by what they can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Console {
    /// The Xbox One of 2013, which shows neither 4K nor HDR.
    One,
    OneS,
    OneX,
    SeriesS,
    SeriesX,
    /// A computer, or a console newer than the app.
    Other,
}

impl Console {
    fn this() -> Console {
        // SAFETY: fills a structure of its own.
        match unsafe { GetGamingDeviceModelInformation() }.map(|i| i.deviceId) {
            Ok(GAMING_DEVICE_DEVICE_ID_XBOX_ONE) => Console::One,
            Ok(GAMING_DEVICE_DEVICE_ID_XBOX_ONE_S) => Console::OneS,
            Ok(GAMING_DEVICE_DEVICE_ID_XBOX_ONE_X | GAMING_DEVICE_DEVICE_ID_XBOX_ONE_X_DEVKIT) => Console::OneX,
            Ok(GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_S) => Console::SeriesS,
            Ok(GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_X | GAMING_DEVICE_DEVICE_ID_XBOX_SERIES_X_DEVKIT) => {
                Console::SeriesX
            }
            _ => Console::Other,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Console::One => "Xbox One",
            Console::OneS => "Xbox One S",
            Console::OneX => "Xbox One X",
            Console::SeriesS => "Xbox Series S",
            Console::SeriesX => "Xbox Series X",
            Console::Other => "Xbox",
        }
    }

    /// Whether it decodes two videos at once without either of them faltering. The first consoles
    /// have little to spare next to one.
    fn plays_two(self) -> bool {
        !matches!(self, Console::One | Console::OneS)
    }

    fn tier(self) -> Tier {
        match self {
            Console::One | Console::OneS => Tier::Mid,
            _ => Tier::High,
        }
    }
}

/// Keeps the screen on; only this module uses the object, one call at a time.
struct Awake(DisplayRequest);

// SAFETY: `DisplayRequest` is agile (its class is marked so); the mutex around it orders its calls.
unsafe impl Send for Awake {}

struct Inner {
    info: DeviceInfo,
    console: Console,
    data: PathBuf,
    cache: PathBuf,
    back_leaves: BackLeaves,
    narrator: Option<Narrator>,
    awake: Mutex<(Option<Awake>, bool)>,
    subscribers: Mutex<Vec<Sender<DeviceEvent>>>,
    network: Address,
    asks_address: Mutex<()>,
    drive: Plugged,
    display: Display,
    /// The window's pixels.
    screen: (u32, u32),
    /// What the system decodes, once asked.
    decoders: OnceLock<Vec<&'static str>>,
    controls: Option<Controls>,
    engines: Engines,
    waker: Waker,
    /// What stands in for the system's language, once a test build is asked for one.
    language: OnceLock<String>,
}

/// The console's address, none when it has none. Asking for it takes the system up to half a second,
/// so a thread does while the app starts.
#[derive(Default)]
struct Address {
    said: Mutex<Option<Option<Ipv4Addr>>>,
    there: Condvar,
}

impl Address {
    /// What was said, waited for while it is asked for the first time.
    fn get(&self) -> Option<Ipv4Addr> {
        let said = self.said.lock().unwrap_or_else(PoisonError::into_inner);
        let (said, _) =
            self.there.wait_timeout_while(said, ADDRESS_LIMIT, |s| s.is_none()).unwrap_or_else(PoisonError::into_inner);
        said.flatten()
    }

    /// The address now; whether it is another than was said.
    fn set(&self, ipv4: Option<Ipv4Addr>) -> bool {
        let before = self.said.lock().unwrap_or_else(PoisonError::into_inner).replace(ipv4);
        self.there.notify_all();
        before != Some(ipv4)
    }

    /// The first answer, unless the network changed while it was on its way.
    fn begin(&self, ipv4: Option<Ipv4Addr>) {
        self.said.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(ipv4);
        self.there.notify_all();
    }
}

/// The console.
#[derive(Clone)]
pub struct XboxDevice {
    inner: Arc<Inner>,
}

impl XboxDevice {
    /// The console `window` is on, called on its thread.
    pub fn new(app_version: &str, window: &XboxWindow) -> Result<XboxDevice> {
        let folders = ApplicationData::Current()?;
        let console = Console::this();
        let build = system_build().unwrap_or_default();
        let model = match (console, AnalyticsInfo::DeviceForm()) {
            // A console the app doesn't know yet says its own name.
            (Console::Other, Ok(form)) if form.to_string().starts_with("Xbox") => form.to_string(),
            _ => console.name().to_string(),
        };
        let info = DeviceInfo {
            maker: "Microsoft".into(),
            os: format!("Xbox OS {build}"),
            os_major: 0,
            firmware: None,
            app_version: app_version.into(),
            user_agent: format!("pleyXbox/{app_version} (Xbox OS {build}; {model})"),
            data_durable: true,
            model,
        };
        let display = Display::new(CoreWindow::GetForCurrentThread()?.Dispatcher()?);
        // Videos have connections of their own: none waits for a page's pictures.
        let http = Http::network(&info.user_agent);
        let picture = window.stage().picture();
        let two = console.plays_two();
        let engines = Engines::new(http, window.waker(), picture, display.clone(), window.surface_size(), two);
        let players = engines.clone();
        window.on_suspend(move |limit| players.wait_idle(limit));
        let device = XboxDevice {
            inner: Arc::new(Inner {
                info,
                console,
                data: PathBuf::from(folders.LocalFolder()?.Path()?.to_os_string()),
                cache: PathBuf::from(folders.LocalCacheFolder()?.Path()?.to_os_string()),
                back_leaves: window.back_leaves(),
                narrator: window.narrator(),
                awake: Mutex::new((DisplayRequest::new().ok().map(Awake), false)),
                subscribers: Mutex::new(Vec::new()),
                network: Address::default(),
                asks_address: Mutex::default(),
                drive: Plugged::default(),
                display,
                screen: window.surface_size(),
                decoders: OnceLock::new(),
                controls: Controls::new(window.keys()).inspect_err(|e| log::warn!("no media controls: {e}")).ok(),
                engines,
                waker: window.waker(),
                language: OnceLock::new(),
            }),
        };
        let weak = Arc::downgrade(&device.inner);
        device.inner.display.on_change(move || {
            if let Some(inner) = weak.upgrade() {
                inner.send(DeviceEvent::Display);
            }
        });
        let weak = Arc::downgrade(&device.inner);
        window.on_shown(move |visible| {
            let Some(inner) = weak.upgrade() else { return };
            inner.engines.shown(visible);
            if visible {
                inner.display.shown();
                // The system tells a suspended app nothing of its network.
                ask_address(&inner, Inner::network_is);
            }
        });
        device.watch_network();
        Ok(device)
    }

    fn watch_network(&self) {
        let weak = Arc::downgrade(&self.inner);
        let changed = NetworkStatusChangedEventHandler::new(move |_| {
            let Some(inner) = weak.upgrade() else { return Ok(()) };
            // Another network, maybe: the server proves itself again before its next token.
            pley_core::auth::network_may_have_changed();
            inner.network_is(address());
            Ok(())
        });
        if let Err(e) = NetworkInformation::NetworkStatusChanged(&changed) {
            log::warn!("the network isn't followed: {e}");
        }
        if !ask_address(&self.inner, |inner, ipv4| inner.network.begin(ipv4)) {
            self.inner.network.begin(None);
        }
    }

    /// Follows the USB drive plugged in from now on.
    pub fn follow_drives(&self) {
        let weak = Arc::downgrade(&self.inner);
        let followed = drives::follow(move |drive| weak.upgrade().map(|inner| inner.plugged(drive)).is_some());
        if let Err(e) = followed {
            log::warn!("drives aren't followed: {e}");
            self.inner.drive.set(None);
        }
    }

    /// Makes `drive` the USB drive plugged in, where none is followed: a folder that stands in for
    /// one.
    #[doc(hidden)]
    pub fn stand_in_drive(&self, drive: Option<PathBuf>) {
        self.inner.plugged(drive.map(|root| Drive { root, hidden: false }));
    }

    /// Makes `tag` the system's language, before the app asks for it.
    #[doc(hidden)]
    pub fn stand_in_language(&self, tag: &str) {
        let _ = self.inner.language.set(tag.to_string());
    }
}

/// Asks for the console's address on a thread of its own, for `tell`; whether it could.
fn ask_address(inner: &Arc<Inner>, tell: impl FnOnce(&Inner, Option<Ipv4Addr>) + Send + 'static) -> bool {
    let inner = inner.clone();
    let asked = thread::Builder::new().name("pley-address".into()).spawn(move || {
        // One after the other: the last to tell has asked last.
        let _asks = inner.asks_address.lock().unwrap_or_else(PoisonError::into_inner);
        tell(&inner, address());
    });
    asked.inspect_err(|e| log::warn!("the console's address isn't asked for: {e}")).is_ok()
}

impl Inner {
    /// The console's address now, told where it is another than before.
    fn network_is(&self, ipv4: Option<Ipv4Addr>) {
        if self.network.set(ipv4) {
            self.send(DeviceEvent::Network { connected: ipv4.is_some(), ipv4 });
        }
    }

    /// What is plugged in now.
    fn plugged(&self, drive: Option<Drive>) {
        if self.drive.set(drive.clone()) {
            let words = drive.as_ref().map_or("no drive", |d| if d.readable() { "a drive" } else { "a hidden drive" });
            log::info!("{words} is plugged in");
            self.send(DeviceEvent::Drive(drive));
        }
    }

    fn send(&self, event: DeviceEvent) {
        self.subscribers.lock().unwrap_or_else(PoisonError::into_inner).retain(|tx| tx.send(event.clone()).is_ok());
        self.waker.wake();
    }
}

impl Device for XboxDevice {
    fn info(&self) -> DeviceInfo {
        self.inner.info.clone()
    }

    fn data_dir(&self) -> PathBuf {
        self.inner.data.clone()
    }

    fn cache_dir(&self) -> PathBuf {
        self.inner.cache.clone()
    }

    fn font_dirs(&self) -> Vec<PathBuf> {
        fonts::places()
    }

    fn tier(&self) -> Tier {
        self.inner.console.tier()
    }

    fn caps(&self, overrides: &CapsOverrides) -> CapsReport {
        let inner = &self.inner;
        inner.engines.set_dolby_vision(!overrides.without_dolby_vision);
        let facts = Facts {
            console: inner.console,
            model: inner.info.model.clone(),
            system: inner.info.os.clone(),
            tier: inner.console.tier(),
            modes: inner.display.modes(),
            screen: inner.screen,
            decoders: inner.decoders.get_or_init(engine::decoders).clone(),
        };
        xbox_caps(&facts, overrides)
    }

    fn local_ipv4(&self) -> Option<Ipv4Addr> {
        self.inner.network.get()
    }

    fn clock_24h(&self) -> bool {
        GlobalizationPreferences::Clocks().and_then(|c| c.GetAt(0)).is_ok_and(|c| c.to_string().starts_with("24"))
    }

    fn languages(&self) -> Vec<String> {
        if let Some(tag) = self.inner.language.get() {
            return vec![tag.clone()];
        }
        GlobalizationPreferences::Languages()
            .map(|l| l.into_iter().map(|tag| tag.to_string()).collect())
            .unwrap_or_default()
    }

    fn screen_reader(&self) -> bool {
        self.inner.narrator.as_ref().is_some_and(Narrator::listening)
    }

    fn speak(&self, text: &str) {
        if let Some(narrator) = &self.inner.narrator {
            narrator.say(text);
        }
    }

    fn keep_awake(&self, on: bool) {
        let mut awake = self.inner.awake.lock().unwrap_or_else(PoisonError::into_inner);
        let (Some(request), was) = &*awake else { return };
        if *was == on {
            return;
        }
        let asked = if on { request.0.RequestActive() } else { request.0.RequestRelease() };
        match asked {
            Ok(()) => awake.1 = on,
            Err(e) => log::warn!("the screen may dim: {e}"),
        }
    }

    fn exit(&self) {
        if let Err(e) = CoreApplication::Exit() {
            log::warn!("the app doesn't close: {e}");
        }
    }

    fn back_leaves(&self, leaves: bool) {
        self.inner.back_leaves.set(leaves);
    }

    fn engine(&self) -> Box<dyn PlayerEngine> {
        Box::new(self.inner.engines.engine())
    }

    fn now_playing(&self, what: Option<&NowPlaying>) {
        if let Some(controls) = &self.inner.controls {
            controls.show(what);
        }
    }

    fn now_at(&self, place: Place) {
        if let Some(controls) = &self.inner.controls {
            controls.at(place);
        }
    }

    fn matches_frame_rate(&self) -> bool {
        self.inner.display.can_switch()
    }

    fn dolby_vision_choice(&self) -> bool {
        self.inner.display.modes().all.iter().any(|mode| mode.dolby_vision)
    }

    fn passthrough_choice(&self) -> bool {
        true
    }

    fn subscribe(&self, tx: Sender<DeviceEvent>) {
        self.inner.subscribers.lock().unwrap_or_else(PoisonError::into_inner).push(tx);
    }

    fn drive(&self) -> Option<Drive> {
        self.inner.drive.now()
    }

    fn drive_at_start(&self) -> Option<Drive> {
        self.inner.drive.at_start()
    }

    fn drive_space(&self, root: &Path) -> Option<DriveSpace> {
        drives::space(root)
    }

    fn drive_name(&self, root: &Path) -> Option<String> {
        drives::name(root)
    }

    fn drive_files(&self) -> Arc<dyn DriveFiles> {
        Arc::new(AppFiles)
    }
}

/// The system's version as Settings on the console shows it: `10.0.26100.4061`.
fn system_build() -> Option<String> {
    let v: u64 = AnalyticsInfo::VersionInfo().ok()?.DeviceFamilyVersion().ok()?.to_string().parse().ok()?;
    let part = |shift: u32| (v >> shift) & 0xFFFF;
    Some(format!("{}.{}.{}.{}", part(48), part(32), part(16), part(0)))
}

/// The console's address, as the system lists it or, where it doesn't, as a connection has it.
fn address() -> Option<Ipv4Addr> {
    listed_address().or_else(own_address)
}

/// The address a connection to the outside would come from. A UDP socket that is told where to send
/// picks it, and sends nothing.
fn own_address() -> Option<Ipv4Addr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    // Reserved for examples: any address outside shows the way there.
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() && !ip.is_loopback() && !ip.is_link_local() => Some(ip),
        _ => None,
    }
}

/// The console's address on the network its way to the internet goes through, else on any.
fn listed_address() -> Option<Ipv4Addr> {
    let main = NetworkInformation::GetInternetConnectionProfile()
        .and_then(|p| p.NetworkAdapter())
        .and_then(|a| a.NetworkAdapterId())
        .ok();
    let mut any = None;
    for host in NetworkInformation::GetHostNames().ok()? {
        if host.Type() != Ok(HostNameType::Ipv4) {
            continue;
        }
        let Some(ip) = host.CanonicalName().ok().and_then(|n| n.to_string().parse::<Ipv4Addr>().ok()) else { continue };
        let on = host.IPInformation().and_then(|i| i.NetworkAdapter()).and_then(|a| a.NetworkAdapterId()).ok();
        if main.is_some() && on == main {
            return Some(ip);
        }
        any = any.or(Some(ip)).filter(|ip| !ip.is_link_local());
    }
    any
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_waited_for_once_and_a_change_beats_the_first_answer() {
        let (old, new) = (Ipv4Addr::new(192, 168, 1, 50), Ipv4Addr::new(10, 0, 0, 7));
        let address = Arc::new(Address::default());
        let asked = address.clone();
        let asking = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            asked.begin(Some(old));
        });
        assert_eq!(address.get(), Some(old));
        asking.join().unwrap();
        assert!(address.set(Some(new)));
        address.begin(Some(old));
        assert_eq!(address.get(), Some(new));
        assert!(!address.set(Some(new)), "the same address isn't news");
        assert!(address.set(None));
        assert_eq!(address.get(), None, "no network, and nothing to wait for");
    }
}

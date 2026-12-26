//! Pley for Xbox: the app's start. The window, the device and the player are `pley-uwp`'s, the
//! frame loop `pley-host`'s, and the screens those of Pley for LG TV.

#![windows_subsystem = "windows"]

mod screens;
mod shims;

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use pley_base::Product;
use pley_core::addresses::origin;
use pley_core::{Device, Http, Store};
use pley_d3d::D3dGpu;
use pley_gfx::Gpu;
use pley_host::args::Args;
#[cfg(feature = "fixtures")]
use pley_host::args::DriveArg;
use pley_host::run::{self, Start};
use pley_host::{App, logger};
use pley_i18n::t;
use pley_uwp::{DataProtection, FirstFrame, XboxDevice, XboxWindow};
use windows::ApplicationModel::Activation::{IActivatedEventArgs, IFileActivatedEventArgs};
use windows::ApplicationModel::Core::{
    CoreApplication, CoreApplicationView, IFrameworkView, IFrameworkView_Impl, IFrameworkViewSource,
    IFrameworkViewSource_Impl,
};
use windows::Foundation::TypedEventHandler;
use windows::Storage::ApplicationData;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::UI::Core::{CoreProcessEventsOption, CoreWindow};
use windows::UI::Popups::MessageDialog;
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};
use windows::core::{HSTRING, Interface, Ref, Result, implement};

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() -> Result<()> {
    let started = pley_base::time::now();
    Product::Xbox.start();
    // SAFETY: the first thing this thread does with COM, which the app's view expects to be
    // multithreaded.
    unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
    let folder = ApplicationData::Current()?.LocalFolder()?.Path()?;
    logger::init(Some(&Path::new(&folder.to_os_string()).join("logs")), cfg!(debug_assertions));
    log::info!("Pley for Xbox {VERSION}");
    let view: IFrameworkViewSource = Source { started }.into();
    CoreApplication::Run(&view)
}

/// Makes the app's one view.
#[implement(IFrameworkViewSource)]
struct Source {
    started: f64,
}

impl IFrameworkViewSource_Impl for Source_Impl {
    fn CreateView(&self) -> Result<IFrameworkView> {
        Ok(View { started: self.started, first_frame: FirstFrame::default(), files: Files::default() }.into())
    }
}

/// The app's view: the system calls it on the thread that has the window.
#[implement(IFrameworkView)]
struct View {
    started: f64,
    first_frame: FirstFrame,
    files: Files,
}

/// The files the app is asked to open: what the system asks before there is a window waits for it.
#[derive(Clone, Default)]
struct Files(Arc<Mutex<Asked>>);

#[derive(Default)]
struct Asked {
    waits: Option<PathBuf>,
    open: Option<Box<dyn Fn(PathBuf) + Send>>,
}

impl Files {
    fn asked(&self) -> MutexGuard<'_, Asked> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn open(&self, file: PathBuf) {
        let mut asked = self.asked();
        match &asked.open {
            Some(open) => open(file),
            None => asked.waits = Some(file),
        }
    }

    fn open_with(&self, open: impl Fn(PathBuf) + Send + 'static) {
        let mut asked = self.asked();
        if let Some(file) = asked.waits.take() {
            open(file);
        }
        asked.open = Some(Box::new(open));
    }
}

/// The file the app is started with, one of the types its manifest names.
fn opened_file(args: &IActivatedEventArgs) -> Option<PathBuf> {
    let files = args.cast::<IFileActivatedEventArgs>().ok()?.Files();
    let path = files.and_then(|files| files.GetAt(0)?.Path());
    match path {
        Ok(path) if !path.is_empty() => Some(PathBuf::from(path.to_os_string())),
        // One that is in no folder: another app's, or in the cloud.
        Ok(_) => {
            log::warn!("the file to open has no path");
            None
        }
        Err(e) => {
            log::warn!("the file to open isn't said: {e}");
            None
        }
    }
}

impl IFrameworkView_Impl for View_Impl {
    fn Initialize(&self, view: Ref<CoreApplicationView>) -> Result<()> {
        // At its start, or opened again while it runs. The window shows with its first frame.
        let (first_frame, files) = (self.first_frame.clone(), self.files.clone());
        let activated = TypedEventHandler::<CoreApplicationView, IActivatedEventArgs>::new(move |_, args| {
            if let Some(file) = args.as_ref().and_then(opened_file) {
                files.open(file);
            }
            if first_frame.drawn() { CoreWindow::GetForCurrentThread()?.Activate() } else { Ok(()) }
        });
        view.ok()?.Activated(&activated)?;
        Ok(())
    }

    fn SetWindow(&self, _window: Ref<CoreWindow>) -> Result<()> {
        Ok(())
    }

    fn Load(&self, _entry: &HSTRING) -> Result<()> {
        Ok(())
    }

    fn Run(&self) -> Result<()> {
        if let Err(e) = start(self.started, self.first_frame.clone(), &self.files) {
            log::error!("{e}");
            return say_it_failed().inspect_err(|e| log::error!("nor does the app say so: {e}"));
        }
        Ok(())
    }

    fn Uninitialize(&self) -> Result<()> {
        Ok(())
    }
}

/// Runs the app in this thread's window until it is left.
fn start(started: f64, first_frame: FirstFrame, files: &Files) -> std::result::Result<(), String> {
    let window = XboxWindow::new(first_frame).map_err(|e| format!("no window: {e}"))?;
    log::debug!("window ready");
    files.open_with(window.opener());
    let surface = window.surface();
    let gpu = move || D3dGpu::new(surface.now()).map(|gpu| Box::new(gpu) as Box<dyn Gpu>);
    let console = XboxDevice::new(VERSION, &window).map_err(|e| format!("no device: {e}"))?;
    let args = args(&console.data_dir())?;
    let stand_in = stand_in(&args, &console.data_dir())?;
    match &stand_in {
        Some(_) => console.stand_in_drive(stand_in.clone()),
        None => console.follow_drives(),
    }
    if let Some(locale) = &args.locale {
        console.stand_in_language(locale);
    }
    let device: Arc<dyn Device> = Arc::new(console.clone());
    let info = device.info();
    log::info!("{} · {}", info.model, info.os);
    let store = Store::open_sealed(device.data_dir().join("store"), Box::new(DataProtection))
        .map_err(|e| format!("the data folder can't be used: {e}"))?;
    let http = Http::network(&info.user_agent).on_device(&info.model);
    let app = App { version: VERSION, screens: screens::registry };
    #[cfg(feature = "fixtures")]
    let _fixtures = if args.fixtures {
        Some(pley_host::fake::sign_in_to_fixtures(&store, &http, beside("media").ok())?)
    } else {
        None
    };
    if let Some(url) = &args.server {
        let server = origin(url).ok_or_else(|| format!("not a server address: {url}"))?;
        store.set_active_server(Some(&server)).map_err(|e| e.to_string())?;
    }
    let left = Arc::new(AtomicBool::new(false));
    let plug = move |on: bool| console.stand_in_drive(stand_in.clone().filter(|_| on));
    run::run(&app, window, &gpu, Start { device, store, http, args: &args, started, left, plug: &plug })
}

/// Says that the app couldn't start, in the console's language, and closes it once that is read.
fn say_it_failed() -> Result<()> {
    let languages: Vec<String> = GlobalizationPreferences::Languages()?.into_iter().map(|l| l.to_string()).collect();
    pley_i18n::set_language(pley_i18n::of_system(None, &languages));
    let window = CoreWindow::GetForCurrentThread()?;
    window.Activate()?;
    let dialog = MessageDialog::Create(&HSTRING::from(t!("errors.start.failed")))?;
    dialog.ShowAsync()?.when(|_| {
        let _ = CoreApplication::Exit();
    })?;
    window.Dispatcher()?.ProcessEvents(CoreProcessEventsOption::ProcessUntilQuit)
}

/// What a debug build is asked to do by `args.txt` beside it, one argument a line, since the
/// system starts apps without a command line; nothing in the app people get. Pictures it is asked
/// for go in the app's `data` folder, the one it may write in.
#[cfg(debug_assertions)]
fn args(data: &Path) -> std::result::Result<Args, String> {
    let Ok(text) = std::fs::read_to_string(beside("args.txt")?) else { return Ok(Args::default()) };
    let lines = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string);
    let mut args = pley_host::args::parse(lines)?.unwrap_or_default();
    args.screenshot = args.screenshot.map(|name| data.join(name));
    Ok(args)
}

/// The folder that stands in for a USB drive (`--drive`), in the app's `data` folder unless its
/// whole path is given.
#[cfg(feature = "fixtures")]
fn stand_in(args: &Args, data: &Path) -> std::result::Result<Option<PathBuf>, String> {
    Ok(match &args.drive {
        Some(DriveArg::Folder(dir)) => Some(data.join(dir)),
        Some(DriveArg::Fixtures) => Some(pley_host::fake::sample_drive(data)?),
        None => None,
    })
}

#[cfg(not(feature = "fixtures"))]
fn stand_in(_args: &Args, _data: &Path) -> std::result::Result<Option<PathBuf>, String> {
    Ok(None)
}

/// A file or folder of the package, beside the app.
#[cfg(any(debug_assertions, feature = "fixtures"))]
fn beside(name: &str) -> std::result::Result<PathBuf, String> {
    Ok(std::env::current_exe().map_err(|e| e.to_string())?.with_file_name(name))
}

#[cfg(not(debug_assertions))]
fn args(_data: &Path) -> std::result::Result<Args, String> {
    Ok(Args::default())
}

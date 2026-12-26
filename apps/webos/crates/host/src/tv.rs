//! The app on the TV: `pley-webos`'s window over the firmware's SDL2, its device (facts, data
//! folder, capability report, media pipeline) and its log file.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use pley_core::{Device, Http, Store};
use pley_platform::Platform;
use pley_webos::{WebosDevice, WebosPlatform, startup};

use crate::App;
use crate::args::Args;
use crate::gl_gpu;
use crate::logger;
use crate::run::{self, Start};

/// Runs the app on the TV until the TV closes it.
pub fn main(app: &App, args: &Args, started: f64) -> Result<(), String> {
    // SAFETY: the first thing the app does, before any other thread exists: it sets environment
    // variables LG's SDL reads.
    unsafe { pley_webos::sdl::prepare() };
    // The log starts before the window, so a start that hangs in LG's SDL says where.
    if let Err(e) = pley_webos::log::start(Path::new(pley_webos::log::LOG_DIR)) {
        eprintln!("no log file: {e}");
    }
    // Lines go to stderr, which the TV's log captures.
    logger::init(None, args.verbose);
    log::info!("Pley for LG TV {}", app.version);
    // Only a start whose waits are bounded is ended when it takes too long.
    let guard = pley_webos::sdl::waits_bounded().then(|| startup::Guard::start(startup::LIMIT));
    // SAFETY: the environment is set, and this thread keeps the window.
    let platform = unsafe { WebosPlatform::new() }.map_err(|e| format!("no window: {}", e.0))?;
    if let Some(guard) = guard {
        guard.opened();
    }
    let luna = pley_webos::Luna::start();
    let device: Arc<dyn Device> = Arc::new(WebosDevice::new(luna, platform.waker(), app.version));
    let info = device.info();
    let dir = device.data_dir().join("store");
    let store = if info.data_durable { Store::open(&dir) } else { Store::open_volatile(&dir) }
        .map_err(|e| format!("the data folder can't be used: {e}"))?;
    let http = Http::network(&info.user_agent);
    // Up to webOS 5 the TV leaves the app itself (Back on the first page shows Home); the loop ends
    // on SDL's quit, or on Exit in "Exit Pley?" from webOS 6.
    let gl = platform.gl();
    let left = Arc::new(AtomicBool::new(false));
    run::run(app, platform, &|| gl_gpu(&gl), Start { device, store, http, args, started, left, plug: &|_| {} })
}

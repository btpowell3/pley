//! macOS: PleyServer.app starts at login as a login item of its own, the
//! way Mac apps do (System Settings → General → Login Items shows it with
//! its name and icon). Only for the app on macOS 13 and later: pley run on
//! its own, or on an older macOS, has the launch agent in `autostart`.

use anyhow::anyhow;
use objc2::rc::Retained;
use objc2::runtime::AnyClass;
use objc2_foundation::NSBundle;
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// PleyServer.app's bundle identifier (`deploy/macos/Info.plist.in`).
const BUNDLE_ID: &str = "app.pley.server";

/// The app's login item, when pley runs as PleyServer.app on a macOS that has
/// them.
pub fn app() -> Option<LoginItem> {
    let ours = NSBundle::mainBundle().bundleIdentifier().is_some_and(|id| id.to_string() == BUNDLE_ID);
    // SMAppService came with macOS 13: on 12 the class isn't there.
    (ours && AnyClass::get(c"SMAppService").is_some()).then_some(LoginItem)
}

pub struct LoginItem;

impl LoginItem {
    fn service(&self) -> Retained<SMAppService> {
        // SAFETY: the class exists (`app` checked) and this has no preconditions.
        unsafe { SMAppService::mainAppService() }
    }

    fn status(&self) -> SMAppServiceStatus {
        // SAFETY: a plain query.
        unsafe { self.service().status() }
    }

    /// On: not when it waits for the user's approval, or the user turned it
    /// off in System Settings, as then it doesn't start.
    pub fn is_enabled(&self) -> bool {
        self.status() == SMAppServiceStatus::Enabled
    }

    /// Registered, waiting for the user to allow it in System Settings.
    pub fn awaits_approval(&self) -> bool {
        self.status() == SMAppServiceStatus::RequiresApproval
    }

    pub fn enable(&self) -> anyhow::Result<()> {
        // SAFETY: registers the running app itself.
        let registered = unsafe { self.service().registerAndReturnError() }
            .map_err(|err| anyhow!("adding PleyServer to the login items: {}", err.localizedDescription()));
        // macOS may want the user to allow it first (registering then fails
        // or waits): take them to where they do.
        if self.awaits_approval() {
            // SAFETY: opens System Settings, nothing more.
            unsafe { SMAppService::openSystemSettingsLoginItems() };
        }
        registered
    }

    pub fn disable(&self) -> anyhow::Result<()> {
        if matches!(self.status(), SMAppServiceStatus::NotRegistered | SMAppServiceStatus::NotFound) {
            return Ok(());
        }
        // SAFETY: unregisters the running app itself.
        unsafe { self.service().unregisterAndReturnError() }
            .map_err(|err| anyhow!("removing PleyServer from the login items: {}", err.localizedDescription()))
    }
}

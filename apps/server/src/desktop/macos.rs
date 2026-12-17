//! macOS: AppKit only works on the main thread, so the server runs on a
//! helper thread while the main thread shows the menu bar item. The process
//! exits once the server has shut down.

use std::cell::RefCell;
use std::sync::mpsc;

use objc2::rc::Retained;
use objc2::runtime::ProtocolObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSApplicationTerminateReply};
use objc2_foundation::{NSObject, NSObjectProtocol};
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};

use super::{Command, TrayContext, autostart, item};
use crate::Config;

pub fn serve(runtime: tokio::runtime::Runtime, config: Config) -> anyhow::Result<()> {
    let (ctx_tx, ctx_rx) = mpsc::channel();
    let server = std::thread::Builder::new().name("pley-server".into()).spawn(move || {
        let launcher: super::TrayLauncher = Box::new(move |ctx| {
            ctx.open_setup_if_new();
            let _ = ctx_tx.send(ctx);
            None
        });
        crate::run_on(runtime, config, Some(launcher))
    })?;
    let Ok(ctx) = ctx_rx.recv() else {
        // The server stopped before listening (e.g. the port is taken).
        return server.join().unwrap_or_else(|_| Err(anyhow::anyhow!("the server thread panicked")));
    };
    std::thread::spawn(move || {
        let code = match server.join() {
            Ok(Ok(())) => 0,
            Ok(Err(err)) => {
                tracing::error!("{err:#}");
                1
            }
            Err(_) => 1,
        };
        std::process::exit(code);
    });
    run_menu_bar(ctx)
}

fn run_menu_bar(ctx: TrayContext) -> ! {
    let mtm = MainThreadMarker::new().expect("AppKit runs on the main thread");
    let app = NSApplication::sharedApplication(mtm);
    // A menu bar item only: no Dock icon, no app menu.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    // AppKit holds its delegate weakly: this one lives as long as the process.
    let delegate = Delegate::new(mtm, ctx.clone());
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let _tray = match build(&ctx) {
        Ok(tray) => Some(tray),
        Err(err) => {
            tracing::warn!("no menu bar icon: {err}");
            None
        }
    };
    app.run();
    // `run` only returns when AppKit is told to stop; the server thread owns
    // the process lifetime, so just wait for it.
    loop {
        std::thread::park();
    }
}

thread_local! {
    /// The Start at login item, on the main thread where its menu lives.
    static AUTOSTART_ITEM: RefCell<Option<CheckMenuItem>> = const { RefCell::new(None) };
}

fn build(ctx: &TrayContext) -> Result<TrayIcon, String> {
    let autostart_on = autostart::is_enabled();
    // Off where it can't be turned on (PleyServer run from its disk image),
    // unless it's on already, so it can still be turned off.
    let autostart_item = CheckMenuItem::with_id(
        item::AUTOSTART,
        ctx.plain_label("mac.autostart"),
        autostart_on || autostart::available(),
        autostart_on,
        None,
    );
    let menu = Menu::new();
    menu.append_items(&[
        // macOS's menus are in title case in English: `tray.mac` has them so.
        &MenuItem::with_id(item::OPEN, ctx.plain_label("open"), true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(item::SCAN, ctx.plain_label("mac.scan"), true, None),
        &MenuItem::with_id(item::LOGS, ctx.plain_label("mac.logs"), true, None),
        &PredefinedMenuItem::separator(),
        &autostart_item,
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(item::QUIT, ctx.plain_label("quit"), true, None),
    ])
    .map_err(|e| e.to_string())?;

    AUTOSTART_ITEM.set(Some(autostart_item));

    // Menu events come on the main thread, where the menu's items live. The
    // checkmark shows what is so after the change, not the click: macOS may
    // still want the user's approval, or the change may fail.
    let handler_ctx = ctx.clone();
    MenuEvent::set_event_handler(Some(move |event: MenuEvent| match event.id.0.as_str() {
        item::OPEN => handler_ctx.open_web_ui(),
        item::SCAN => handler_ctx.send(Command::ScanLibraries),
        item::LOGS => handler_ctx.open_logs(),
        item::AUTOSTART => {
            handler_ctx.toggle_autostart(!autostart::is_enabled());
            let on = autostart::is_enabled();
            AUTOSTART_ITEM.with_borrow(|item| {
                if let Some(item) = item {
                    item.set_checked(on);
                    item.set_enabled(on || autostart::available());
                }
            });
        }
        item::QUIT => handler_ctx.send(Command::Quit),
        _ => {}
    }));

    let (pixels, width, height) =
        super::rgba(include_bytes!("../../assets/tray-template.png")).ok_or("bad embedded icon")?;
    let icon = Icon::from_rgba(pixels, width, height).map_err(|e| e.to_string())?;
    TrayIconBuilder::new()
        .with_id("pley")
        .with_icon_templated(icon)
        .with_tooltip(ctx.tooltip())
        .with_menu(Box::new(menu))
        .build()
        .map_err(|e| e.to_string())
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Delegate` doesn't
    // implement `Drop`.
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    #[ivars = TrayContext]
    struct Delegate;

    // SAFETY: `NSObjectProtocol` has no safety requirements.
    unsafe impl NSObjectProtocol for Delegate {}

    // SAFETY: `NSApplicationDelegate` has no safety requirements.
    unsafe impl NSApplicationDelegate for Delegate {
        /// PleyServer.app opened again while it runs (from Finder, Spotlight
        /// or Launchpad): it has no window to show, so it opens Pley, as the
        /// menu's Open Pley does.
        // SAFETY: the signature is NSApplicationDelegate's.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _sender: &NSApplication, _has_visible_windows: bool) -> bool {
            self.ivars().open_web_ui();
            false
        }

        /// Quit from the Dock's menu, or the user signing out or restarting:
        /// the server shuts down as the menu's Quit has it, and the process
        /// exits once it has, which is AppKit's answer.
        // SAFETY: the signature is NSApplicationDelegate's.
        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            self.ivars().send(Command::Quit);
            NSApplicationTerminateReply::TerminateLater
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, ctx: TrayContext) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ctx);
        // SAFETY: NSObject's `init` has this signature.
        unsafe { msg_send![super(this), init] }
    }
}

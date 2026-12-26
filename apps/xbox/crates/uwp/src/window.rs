//! The app's window (a `CoreWindow`): its events, its size, and frames shown at the screen's pace.
//!
//! B is also the system's: what the app leaves unhandled takes the person back to where they came
//! from, which is how an Xbox app is left. [`BackLeaves`] says when.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use pley_base::{Key, KeyEvent, Point, PointerEvent, RgbaImage, Waker};
use pley_d3d::Screen;
use pley_platform::{Finish, Platform, PlatformEvent, VideoWindow};
use windows::ApplicationModel::Core::CoreApplication;
use windows::ApplicationModel::SuspendingEventArgs;
use windows::Foundation::{EventHandler, TypedEventHandler};
use windows::Graphics::Display::DisplayInformation;
use windows::UI::Core::{
    BackRequestedEventArgs, CharacterReceivedEventArgs, CoreCursor, CoreCursorType, CoreDispatcher,
    CoreDispatcherPriority, CoreProcessEventsOption, CoreWindow, CoreWindowEventArgs, DispatchedHandler, KeyEventArgs,
    PointerEventArgs, SystemNavigationManager, VisibilityChangedEventArgs, WindowSizeChangedEventArgs,
};
use windows::UI::ViewManagement::{ApplicationView, ApplicationViewBoundsMode, InputPane};
use windows::core::{IInspectable, Result};

use crate::alarm::Alarm;
use crate::input::{GAMEPAD_B, Typed, key_of, typed};
use crate::narrator::Narrator;
use crate::stage::Stage;

/// A wait shorter than this is a frame of an animation: it waits for the screen alone.
const NEXT_FRAME: Duration = Duration::from_millis(4);
/// The pace of frames that show nothing, which the screen doesn't take.
const UNSEEN_FRAME: Duration = Duration::from_millis(16);
/// The system's own Back for a press of B comes this soon after it.
const SAME_PRESS: Duration = Duration::from_millis(300);
/// How often the GPU is asked for again after it was reset, and how many times: 10 seconds.
const GPU_RETRY: Duration = Duration::from_millis(250);
const GPU_TRIES: u32 = 40;
/// The longest a suspension waits for the main loop, of the 5 seconds the system gives.
const SUSPEND_LIMIT: Duration = Duration::from_secs(2);
/// What each thing left to finish gets of the app's last seconds however long the ones before it
/// took: the server hears where the video stopped after a player that was slow to close, too.
const FINISH_LEAST: Duration = Duration::from_millis(500);

/// Whether Back now leaves the app: the system does it, so the app must let the press through.
/// The interface sets it after each frame.
#[derive(Clone, Default)]
pub struct BackLeaves(Arc<AtomicBool>);

impl BackLeaves {
    pub fn set(&self, leaves: bool) {
        self.0.store(leaves, Ordering::Relaxed);
    }

    fn get(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// Whether the app's first frame is drawn. Its window takes the splash screen's place only then, so
/// nothing blank shows between the two.
#[derive(Clone, Default)]
pub struct FirstFrame(Arc<AtomicBool>);

impl FirstFrame {
    pub fn drawn(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }
}

/// The surface the interface is drawn on, as it is now: a reset of the GPU takes it, and the window
/// makes another.
#[derive(Clone)]
pub struct Surface(Rc<RefCell<Rc<Screen>>>);

impl Surface {
    pub fn now(&self) -> Rc<Screen> {
        self.0.borrow().clone()
    }
}

/// What the window's handlers, on any thread, leave for the main loop.
#[derive(Default)]
struct Inbox {
    events: Mutex<Vec<PlatformEvent>>,
    hidden: AtomicBool,
    /// The main loop has drawn the frame that followed the news that the app is hidden.
    settled: Mutex<bool>,
    settling: Condvar,
    /// The system resumed the app, which may not show yet.
    resumed: AtomicBool,
    /// Told that the app shows again or is hidden, before the main loop is.
    shown: OnceLock<Box<dyn Fn(bool) + Send + Sync>>,
    /// What is waited for before the system freezes the app, each for the time it is given.
    finish: Mutex<Vec<Finish>>,
}

impl Inbox {
    fn push(&self, event: PlatformEvent) {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).push(event);
    }

    /// The app shows, or is hidden. The system says so for the window and again for the app it
    /// suspends or resumes, and once as the window opens: the loop hears only what changes.
    fn visible(&self, visible: bool) {
        if self.hidden.swap(!visible, Ordering::SeqCst) == visible {
            *self.settled.lock().unwrap_or_else(PoisonError::into_inner) = false;
            if let Some(tell) = self.shown.get() {
                tell(visible);
            }
            self.push(PlatformEvent::Visible(visible));
        }
    }

    fn waiting(&self) -> bool {
        !self.events.lock().unwrap_or_else(PoisonError::into_inner).is_empty()
    }

    /// The main loop let go of what a hidden app doesn't need.
    fn settle(&self) {
        *self.settled.lock().unwrap_or_else(PoisonError::into_inner) = self.hidden.load(Ordering::SeqCst);
        self.settling.notify_all();
    }

    /// Waits until the main loop has let go, and then for what it left to finish.
    fn wait_settled(&self, limit: Duration) {
        let until = Instant::now() + limit;
        {
            let settled = self.settled.lock().unwrap_or_else(PoisonError::into_inner);
            let _ = self.settling.wait_timeout_while(settled, limit, |settled| !*settled);
        }
        for finish in self.finish.lock().unwrap_or_else(PoisonError::into_inner).iter() {
            finish(until.saturating_duration_since(Instant::now()).max(FINISH_LEAST));
        }
    }

    fn key(&self, key: Key, pressed: bool, repeat: bool, code: i32) {
        self.push(PlatformEvent::Key(KeyEvent { key, pressed, repeat, code }));
    }
}

/// Sends keys to the window from elsewhere: the media controls' buttons.
#[derive(Clone)]
pub struct Keys {
    inbox: Arc<Inbox>,
    waker: Waker,
}

impl Keys {
    /// A press of `key`, down and up.
    pub fn press(&self, key: Key) {
        self.inbox.key(key, true, false, 0);
        self.inbox.key(key, false, false, 0);
        self.waker.wake();
    }
}

/// The app's window, on the thread it belongs to.
pub struct XboxWindow {
    window: CoreWindow,
    dispatcher: CoreDispatcher,
    display: DisplayInformation,
    surface: Surface,
    /// The GPU is gone, and the surface with it.
    gone: bool,
    /// How many surfaces were made or tried for since a frame was last shown.
    tries: u32,
    /// When it was asked for last: what wakes the loop meanwhile doesn't count as a try.
    tried: Option<Instant>,
    stage: Rc<Stage>,
    inbox: Arc<Inbox>,
    waker: Waker,
    alarm: Alarm,
    back_leaves: BackLeaves,
    narrator: Option<Narrator>,
    first_frame: FirstFrame,
    size: (u32, u32),
    /// A frame was given to the screen since the last wait for it.
    presented: Cell<bool>,
    pointer: Cell<Option<bool>>,
    /// The main loop was told last that the app is hidden, and draws the frame that follows.
    hiding: bool,
    quit: bool,
}

impl XboxWindow {
    /// Takes over this thread's window, drawing the interface on a surface of its size. The window
    /// is shown with `first_frame`.
    pub fn new(first_frame: FirstFrame) -> Result<XboxWindow> {
        let window = CoreWindow::GetForCurrentThread()?;
        // The whole screen, not the part every TV is sure to show: the interface keeps what must
        // be seen inside that itself.
        let view = ApplicationView::GetForCurrentView()?;
        if let Err(e) = view.SetDesiredBoundsMode(ApplicationViewBoundsMode::UseCoreWindow) {
            log::warn!("the screen's edges stay the system's: {e}");
        }
        let display = DisplayInformation::GetForCurrentView()?;
        let size = pixels(&window, &display)?;
        let screen = Screen::new(size)?;
        let stage = Rc::new(Stage::new(screen.chain().expect("a screen's own swap chain"))?);
        let dispatcher = window.Dispatcher()?;
        let waker = waker(&dispatcher);
        let narrator = Narrator::new(&window).inspect_err(|e| log::warn!("Narrator can't read the app: {e}")).ok();
        let mut made = XboxWindow {
            alarm: Alarm::new(waker.clone()),
            window,
            dispatcher,
            display,
            surface: Surface(Rc::new(RefCell::new(screen))),
            gone: false,
            tries: 0,
            tried: None,
            stage,
            inbox: Arc::default(),
            waker,
            back_leaves: BackLeaves::default(),
            narrator,
            first_frame,
            size,
            presented: Cell::new(false),
            pointer: Cell::new(None),
            hiding: false,
            quit: false,
        };
        made.listen()?;
        Ok(made)
    }

    /// The surface the interface is drawn on.
    pub fn surface(&self) -> Surface {
        self.surface.clone()
    }

    /// The screen's layers.
    pub fn stage(&self) -> Rc<Stage> {
        self.stage.clone()
    }

    pub fn back_leaves(&self) -> BackLeaves {
        self.back_leaves.clone()
    }

    /// The way to Narrator, where the system lets the app speak to it.
    pub fn narrator(&self) -> Option<Narrator> {
        self.narrator.clone()
    }

    /// Calls `tell` when the app shows again or is hidden, on any thread.
    pub fn on_shown(&self, tell: impl Fn(bool) + Send + Sync + 'static) {
        let _ = self.inbox.shown.set(Box::new(tell));
    }

    /// Calls `finish` before the system freezes the app, with the time it may take.
    pub fn on_suspend(&self, finish: impl Fn(Duration) + Send + Sync + 'static) {
        self.inbox.finish.lock().unwrap_or_else(PoisonError::into_inner).push(Box::new(finish));
    }

    /// The way to have the app play a file opened from outside it.
    pub fn opener(&self) -> impl Fn(PathBuf) + Send + 'static {
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        move |path| {
            inbox.push(PlatformEvent::Open(path));
            waker.wake();
        }
    }

    pub fn keys(&self) -> Keys {
        Keys { inbox: self.inbox.clone(), waker: self.waker.clone() }
    }

    /// Subscribes to the window's events and the app's.
    fn listen(&mut self) -> Result<()> {
        let w = &self.window;
        let last_b = Arc::new(Mutex::new(None::<Instant>));
        // The app took the press of B that is on: its end is the app's too.
        let took_b = Arc::new(AtomicBool::new(false));
        {
            let (inbox, leaves, last_b) = (self.inbox.clone(), self.back_leaves.clone(), last_b.clone());
            let took_b = took_b.clone();
            w.KeyDown(&TypedEventHandler::<CoreWindow, KeyEventArgs>::new(move |_, args| {
                let args = args.ok()?;
                let (code, repeat) = (args.VirtualKey()?.0, args.KeyStatus()?.WasKeyDown);
                if code == GAMEPAD_B {
                    // Held down since a page before, B goes back no further than the app's first.
                    if leaves.get() && !repeat {
                        took_b.store(false, Ordering::Relaxed);
                        return Ok(());
                    }
                    took_b.store(true, Ordering::Relaxed);
                    *last_b.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                }
                inbox.key(key_of(code), true, repeat, code);
                args.SetHandled(true)
            }))?;
        }
        {
            let (inbox, last_b) = (self.inbox.clone(), last_b.clone());
            w.KeyUp(&TypedEventHandler::<CoreWindow, KeyEventArgs>::new(move |_, args| {
                let args = args.ok()?;
                let code = args.VirtualKey()?.0;
                inbox.key(key_of(code), false, false, code);
                if code == GAMEPAD_B && took_b.swap(false, Ordering::Relaxed) {
                    // A Back the system makes of a long press comes as B is let go.
                    *last_b.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
                    return args.SetHandled(true);
                }
                Ok(())
            }))?;
        }
        {
            let inbox = self.inbox.clone();
            w.CharacterReceived(&TypedEventHandler::<CoreWindow, CharacterReceivedEventArgs>::new(move |_, args| {
                match typed(args.ok()?.KeyCode()?) {
                    Some(Typed::Digit(d)) => {
                        inbox.key(Key::Digit(d), true, false, 0);
                        inbox.key(Key::Digit(d), false, false, 0);
                    }
                    Some(Typed::Char(c)) => inbox.push(PlatformEvent::Text(c.into())),
                    None => {}
                }
                Ok(())
            }))?;
        }
        {
            let (inbox, leaves) = (self.inbox.clone(), self.back_leaves.clone());
            SystemNavigationManager::GetForCurrentView()?.BackRequested(
                &EventHandler::<BackRequestedEventArgs>::new(move |_, args| {
                    let args = args.ok()?;
                    let known = last_b
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .is_some_and(|at| at.elapsed() < SAME_PRESS);
                    if known {
                        return args.SetHandled(true);
                    }
                    if leaves.get() {
                        return Ok(());
                    }
                    inbox.key(Key::Back, true, false, 0);
                    inbox.key(Key::Back, false, false, 0);
                    args.SetHandled(true)
                }),
            )?;
        }
        self.listen_pointer()?;
        {
            // The size is asked for at the next wait, on this thread.
            let waker = self.waker.clone();
            w.SizeChanged(&TypedEventHandler::<CoreWindow, WindowSizeChangedEventArgs>::new(move |_, _| {
                waker.wake();
                Ok(())
            }))?;
            let waker = self.waker.clone();
            self.display.DpiChanged(&TypedEventHandler::<DisplayInformation, IInspectable>::new(move |_, _| {
                waker.wake();
                Ok(())
            }))?;
        }
        {
            let inbox = self.inbox.clone();
            w.VisibilityChanged(&TypedEventHandler::<CoreWindow, VisibilityChangedEventArgs>::new(move |_, args| {
                inbox.visible(args.ok()?.Visible()?);
                Ok(())
            }))?;
            let inbox = self.inbox.clone();
            w.Closed(&TypedEventHandler::<CoreWindow, CoreWindowEventArgs>::new(move |_, _| {
                inbox.push(PlatformEvent::Quit);
                Ok(())
            }))?;
        }
        // The system hides an app first, and suspends it later. By then it holds this window's
        // thread in `ProcessEvents` until it resumes the app, so another thread answers: an app
        // that doesn't within 5 seconds is ended.
        let inbox = self.inbox.clone();
        CoreApplication::Suspending(&EventHandler::<SuspendingEventArgs>::new(move |_, args| {
            let deferral = args.ok()?.SuspendingOperation()?.GetDeferral()?;
            log::info!("the system suspends the app");
            inbox.visible(false);
            let (inbox, answer) = (inbox.clone(), deferral.clone());
            let waits = std::thread::Builder::new().name("pley-suspend".into()).spawn(move || {
                inbox.wait_settled(SUSPEND_LIMIT);
                let _ = answer.Complete();
            });
            if waits.is_err() { deferral.Complete() } else { Ok(()) }
        }))?;
        let (inbox, waker) = (self.inbox.clone(), self.waker.clone());
        CoreApplication::Resuming(&EventHandler::<IInspectable>::new(move |_, _| {
            log::info!("the system resumes the app");
            inbox.resumed.store(true, Ordering::SeqCst);
            waker.wake();
            Ok(())
        }))?;
        Ok(())
    }

    /// A mouse, on a console that has one plugged in or on a computer.
    fn listen_pointer(&self) -> Result<()> {
        let scale = self.display.RawPixelsPerViewPixel()? as f32;
        let w = &self.window;
        let at = move |args: &PointerEventArgs| -> Result<PlatformEvent> {
            let p = args.CurrentPoint()?.Position()?;
            Ok(PlatformEvent::Pointer(PointerEvent::Moved(Point::new(p.X * scale, p.Y * scale))))
        };
        let inbox = self.inbox.clone();
        w.PointerMoved(&TypedEventHandler::<CoreWindow, PointerEventArgs>::new(move |_, args| {
            inbox.push(at(args.ok()?)?);
            Ok(())
        }))?;
        for pressed in [true, false] {
            let inbox = self.inbox.clone();
            let handler = TypedEventHandler::<CoreWindow, PointerEventArgs>::new(move |_, args| {
                inbox.push(at(args.ok()?)?);
                inbox.push(PlatformEvent::Pointer(PointerEvent::Button { pressed }));
                Ok(())
            });
            if pressed {
                w.PointerPressed(&handler)?
            } else {
                w.PointerReleased(&handler)?
            };
        }
        let inbox = self.inbox.clone();
        w.PointerWheelChanged(&TypedEventHandler::<CoreWindow, PointerEventArgs>::new(move |_, args| {
            let turned = args.ok()?.CurrentPoint()?.Properties()?.MouseWheelDelta()?;
            inbox.push(PlatformEvent::Pointer(PointerEvent::Wheel(turned as f32 / 120.0)));
            Ok(())
        }))?;
        let inbox = self.inbox.clone();
        w.PointerExited(&TypedEventHandler::<CoreWindow, PointerEventArgs>::new(move |_, _| {
            inbox.push(PlatformEvent::Pointer(PointerEvent::Hidden));
            Ok(())
        }))?;
        Ok(())
    }

    fn process(&self, option: CoreProcessEventsOption) {
        if let Err(e) = self.dispatcher.ProcessEvents(option) {
            log::warn!("the window's events: {e}");
        }
    }

    /// The app is hidden and the frame that says so is drawn: the system may suspend it.
    fn settle(&mut self) {
        if std::mem::take(&mut self.hiding) {
            self.surface.now().trim();
            self.inbox.settle();
        }
    }

    /// Makes the surface anew once the GPU was reset, which may take it a moment to be back from;
    /// false while it isn't.
    fn has_surface(&mut self, out: &mut Vec<PlatformEvent>) -> bool {
        if !self.gone {
            return true;
        }
        if self.tried.is_some_and(|at| at.elapsed() < GPU_RETRY) {
            return false;
        }
        self.tried = Some(Instant::now());
        self.tries += 1;
        let made = Screen::new(self.size).and_then(|screen| {
            self.stage.draw_interface(screen.chain().expect("a screen's own swap chain"))?;
            Ok(screen)
        });
        match made {
            Ok(screen) => {
                log::info!("the interface has a surface again");
                self.surface.0.replace(screen);
                self.gone = false;
                out.push(PlatformEvent::Remade);
                return true;
            }
            Err(e) if self.tries < GPU_TRIES => log::warn!("the GPU isn't back yet: {e}"),
            Err(e) => {
                log::error!("the GPU stays away: {e}");
                self.quit = true;
            }
        }
        false
    }
}

impl Platform for XboxWindow {
    fn surface_size(&self) -> (u32, u32) {
        self.size
    }

    fn wait_events(&mut self, timeout: Option<Duration>, out: &mut Vec<PlatformEvent>) {
        self.settle();
        let timeout = if self.has_surface(out) { timeout } else { Some(GPU_RETRY) };
        let animating = timeout.is_some_and(|t| t < NEXT_FRAME);
        let shown = self.presented.replace(false);
        if animating && shown {
            // Input is collected after the wait, so the frame starts from the newest.
            self.surface.now().wait();
        }
        self.process(CoreProcessEventsOption::ProcessAllIfPresent);
        let wait = match timeout {
            _ if self.quit || !out.is_empty() || self.inbox.waiting() => None,
            Some(_) if animating => (!shown).then_some(Some(UNSEEN_FRAME)),
            other => Some(other),
        };
        if let Some(limit) = wait {
            self.alarm.set(limit.and_then(|t| Instant::now().checked_add(t)));
            self.process(CoreProcessEventsOption::ProcessOneAndAllPending);
            self.alarm.set(None);
        }
        if !animating && shown {
            self.surface.now().wait();
        }
        match pixels(&self.window, &self.display) {
            Ok(size) if size != self.size => {
                self.size = size;
                out.push(PlatformEvent::Resized(size.0, size.1));
            }
            _ => {}
        }
        // Suspended without having been hidden, it isn't told that it shows.
        if self.inbox.resumed.swap(false, Ordering::SeqCst) && self.window.Visible().unwrap_or(true) {
            self.inbox.visible(true);
        }
        out.append(&mut self.inbox.events.lock().unwrap_or_else(PoisonError::into_inner));
        let told = out.iter().rev().find_map(|e| if let PlatformEvent::Visible(v) = e { Some(*v) } else { None });
        self.hiding = told.map_or(self.hiding, |visible| !visible);
        if self.quit {
            out.push(PlatformEvent::Quit);
        }
    }

    /// It counts as another of the tries, which only a frame that shows starts over.
    fn remake(&mut self) -> bool {
        self.gone = true;
        self.tries < GPU_TRIES
    }

    fn present(&mut self) {
        if self.gone {
            return;
        }
        let screen = self.surface.now();
        // Hidden once a frame without anything replaced what it showed, and shown again before
        // the next frame that has something.
        let shows = screen.shows();
        if shows {
            let _ = self.stage.show_interface(true);
        }
        if shows || self.stage.interface_shown() {
            match screen.present() {
                Ok(()) => {
                    self.presented.set(true);
                    self.tries = 0;
                }
                // Reset, as by a crash of its driver: it is asked for again before the next frame.
                Err(e) => {
                    log::warn!("the GPU is gone: {e}");
                    self.gone = true;
                    self.quit |= self.tries >= GPU_TRIES;
                    return;
                }
            }
        }
        if !shows {
            let _ = self.stage.show_interface(false);
        }
        if !self.first_frame.0.swap(true, Ordering::Relaxed)
            && let Err(e) = self.window.Activate()
        {
            log::error!("the window doesn't show: {e}");
        }
    }

    fn waker(&self) -> Waker {
        self.waker.clone()
    }

    fn set_pointer_visible(&mut self, visible: bool) {
        if self.pointer.replace(Some(visible)) == Some(visible) {
            return;
        }
        let cursor = if visible { CoreCursor::CreateCursor(CoreCursorType::Arrow, 0).ok() } else { None };
        let _ = self.window.SetPointerCursor(cursor.as_ref());
    }

    fn video_window(&mut self) -> Option<&mut dyn VideoWindow> {
        None
    }

    fn show_keyboard(&mut self) {
        match InputPane::GetForCurrentView().and_then(|pane| pane.TryShow()) {
            Ok(true) => {}
            Ok(false) => log::info!("the system shows no keyboard"),
            Err(e) => log::warn!("the system's keyboard: {e}"),
        }
    }

    fn before_suspend(&mut self, finish: Finish) {
        self.on_suspend(finish);
    }

    fn quit(&mut self) {
        self.quit = true;
    }

    fn read_frame(&mut self) -> RgbaImage {
        self.surface.now().read().unwrap_or_else(|e| {
            log::warn!("the frame wasn't read: {e}");
            RgbaImage::new(self.size.0, self.size.1)
        })
    }
}

/// The window's size in the screen's own pixels: 1920×1080 on a console, whatever the TV.
fn pixels(window: &CoreWindow, display: &DisplayInformation) -> Result<(u32, u32)> {
    let (bounds, scale) = (window.Bounds()?, display.RawPixelsPerViewPixel()?);
    let px = |dp: f32| ((f64::from(dp) * scale).round() as u32).max(1);
    Ok((px(bounds.Width), px(bounds.Height)))
}

/// Wakes the window's wait from any thread, once however often it is asked before it wakes.
fn waker(dispatcher: &CoreDispatcher) -> Waker {
    let (dispatcher, pending) = (dispatcher.clone(), Arc::new(AtomicBool::new(false)));
    Waker::new(move || {
        if pending.swap(true, Ordering::AcqRel) {
            return;
        }
        let woken = pending.clone();
        let handler = DispatchedHandler::new(move || {
            woken.store(false, Ordering::Release);
            Ok(())
        });
        if dispatcher.RunAsync(CoreDispatcherPriority::Normal, &handler).is_err() {
            pending.store(false, Ordering::Release);
        }
    })
}

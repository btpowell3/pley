//! What LG's SDL asks the TV's services as it starts, kept from waiting for
//! good.
//!
//! LG's SDL (2.0.14, webOS 7 and later) calls the TV's services through
//! function pointers it exports, `HELPER_HLunaServiceCall` and
//! `HELPER_HLunaServiceMessage`, which `LoadWEBOSBASELibrary` fills from
//! `libhelpers.so.2` once, and which `SDL_Init` leaves alone when they're
//! already filled. So the app fills them first and puts its own functions in
//! between. Until the window is open, each call SDL makes and each answer it
//! reads goes to the log.
//!
//! On its way to the window SDL waits, without a limit, for three answers:
//!
//! - The application manager's about the app (`getAppInfo`), inside
//!   `SDL_Init`, for the lifecycle version in its `appinfo.json`, which says
//!   how SDL registers the app (`registerApp` for 2, `registerNativeApp`
//!   before). On a newly set up 2026 set no answer came for the TV's first
//!   minutes, and the app stayed on its launch picture; after that, webOS 11
//!   turns the call down for an app from Developer Mode, SDL registers the
//!   app the older way, and the application manager refuses it, its
//!   `appinfo.json` being on version 2. So SDL gets its answer from the app:
//!   the app's own `appinfo.json`, as the application manager gives it.
//! - The panel's resolution, after the window is made. Any answer ends the
//!   wait: the call goes to the TV with the app's own reply in SDL's place, and
//!   if the TV hasn't answered in [`WAIT`], SDL is told the call was turned
//!   down, as webOS 11 answers it. An answer that comes later still gives the
//!   app the panel's resolution, for the capability report.
//! - The panel's size in inches (`com.webos.service.config/getConfigs`,
//!   `tv.model.moduleInchType`), inside `SDL_Init`. Only a successful answer
//!   ends the wait, and SDL only works out the screen's DPI from it, which the
//!   app never reads: the call is left out, fails at once, and SDL goes on as
//!   it does when the services can't be reached.
//!
//! SDL's calls are made in order on a thread of the app's (`pley-luna-call`).
//! Until the window is open, SDL hears at once that a call was made: until the
//! TV first answers the app, libhelpers spins for up to 10 seconds in each
//! call, and SDL waits for none of the others' answers. A call that can't be
//! made is then answered as turned down. Once the window is open, SDL waits
//! for each call to be made, as it would without the app, so its calls stay in
//! the order it made them.
//!
//! An SDL without the pointers (webOS 4 to 6), or with pointers that hold
//! something other than libhelpers' own functions, is left alone.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use crate::dl::Lib;

/// How long SDL is kept waiting for an answer it would wait for without a
/// limit: the TV answers in a few milliseconds.
pub(crate) const WAIT: Duration = Duration::from_secs(3);

/// libhelpers' `HLunaServiceCall(uri, payload, context)`: 0 when the call is
/// made, and the context's callback gets the reply; anything else, and the
/// caller frees the context.
type Call = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void) -> c_int;
/// libhelpers' `HLunaServiceMessage(message)`: a reply's text.
type Message = unsafe extern "C" fn(*mut c_void) -> *const c_char;
/// A reply's callback, `(handle, message, context)`, as luna-service2 calls it.
type Callback = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> c_int;

static CALL: AtomicUsize = AtomicUsize::new(0);
/// Whether the app is between SDL and the TV's services.
static TAPPED: AtomicBool = AtomicBool::new(false);
static MESSAGE: AtomicUsize = AtomicUsize::new(0);
/// Until the window is open, calls and the status of answers go to the log,
/// and SDL hears at once that its calls were made.
static STARTING: AtomicBool = AtomicBool::new(true);

/// The longest call the log keeps.
const LOGGED: usize = 400;

/// The most of `appinfo.json` that is read: it is under a kilobyte.
const MAX_APP_INFO: u64 = 64 * 1024;

/// The message SDL is handed with the app's own `getAppInfo` answer.
static APP_INFO_MESSAGE: u8 = 0;

/// What SDL is told when the TV doesn't answer in [`WAIT`].
const NO_ANSWER: &CStr = c"{\"returnValue\":false,\"errorCode\":-1,\"errorText\":\"No answer\"}";
/// The message SDL is handed with [`NO_ANSWER`]: an address that is no
/// luna-service2 message, which only [`message`] reads.
static NO_ANSWER_MESSAGE: u8 = 0;

/// libhelpers' call context (`__HContext`), as SDL fills it: the callback, then
/// words libhelpers passes along, the fourth set for a subscription.
const CONTEXT_WORDS: usize = 6;
const SUBSCRIBES: usize = 3;

/// The app's own context in SDL's place: libhelpers' words, with [`answered`]
/// as the callback, then SDL's context.
#[repr(C)]
struct Reply {
    words: [usize; CONTEXT_WORDS],
    sdl: *mut usize,
    answered: AtomicBool,
    /// What the app takes from an answer that comes after SDL was told there
    /// was none.
    late: Option<fn(&str)>,
}

// SAFETY: SDL's context is only handed back to SDL's callback, once.
unsafe impl Sync for Reply {}
// SAFETY: as above.
unsafe impl Send for Reply {}

/// Puts the app between LG's SDL and the TV's services, before `SDL_Init`.
///
/// # Safety
///
/// Call it once, before `SDL_Init`, on the thread that calls it.
pub(crate) unsafe fn tap(sdl: &Lib) {
    // SAFETY: the types are LG's: `int LoadWEBOSBASELibrary(void)`, and the two
    // exported variables, each a function pointer.
    let (load, call_slot, message_slot) = unsafe {
        (
            sdl.sym::<unsafe extern "C" fn() -> c_int>("LoadWEBOSBASELibrary"),
            sdl.sym::<*mut AtomicUsize>("HELPER_HLunaServiceCall"),
            sdl.sym::<*mut AtomicUsize>("HELPER_HLunaServiceMessage"),
        )
    };
    let (Some(load), Some(call_slot), Some(message_slot)) = (load, call_slot, message_slot) else {
        return;
    };
    // SAFETY: SDL's own loader, which SDL_Init calls again and finds done.
    if unsafe { load() } != 0 {
        crate::log::line("luna: LG's SDL couldn't load its helpers; its calls are left as they are");
        return;
    }
    let Some(helpers) = Lib::open_loaded(&["libhelpers.so.2"]) else { return };
    // SAFETY: libhelpers' exported functions, looked up for their addresses.
    let (real_call, real_message) =
        unsafe { (helpers.sym::<usize>("HLunaServiceCall"), helpers.sym::<usize>("HLunaServiceMessage")) };
    // SAFETY: the exported variables are pointer-sized and aligned, and only SDL's
    // thread, this one, reads them before SDL_Init.
    let (call_slot, message_slot) = unsafe { (&*call_slot, &*message_slot) };
    let (held_call, held_message) = (call_slot.load(Ordering::Acquire), message_slot.load(Ordering::Acquire));
    if real_call != Some(held_call) || real_message != Some(held_message) || held_call == 0 || held_message == 0 {
        crate::log::line("luna: LG's SDL holds other calls than libhelpers'; they are left as they are");
        return;
    }
    CALL.store(held_call, Ordering::Release);
    MESSAGE.store(held_message, Ordering::Release);
    call_slot.store(call as Call as usize, Ordering::Release);
    message_slot.store(message as Message as usize, Ordering::Release);
    TAPPED.store(true, Ordering::Release);
}

/// Whether SDL's waits are bounded: the app is between SDL and the TV's
/// services.
pub(crate) fn tapped() -> bool {
    TAPPED.load(Ordering::Acquire)
}

/// The window is open: calls and answers no longer go to the log.
pub(crate) fn started() {
    STARTING.store(false, Ordering::Release);
}

/// What the app does with a call SDL makes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Handling {
    /// Made as SDL made it.
    Pass,
    /// Answered by the app, from its `appinfo.json`.
    Answered,
    /// Made with the app's reply in SDL's place, which tells SDL after
    /// [`WAIT`] that the call was turned down.
    Bounded,
    /// Not made: SDL waits for its answer without a limit and gets nothing the
    /// app needs from it.
    LeftOut,
}

pub(crate) fn handling(uri: &str, payload: &str) -> Handling {
    match uri {
        "luna://com.webos.service.config/getConfigs" if payload.contains("tv.model.moduleInchType") => {
            Handling::LeftOut
        }
        "luna://com.webos.applicationManager/getAppInfo" => Handling::Answered,
        "luna://com.webos.service.panelcontroller/getPanelResolution" => Handling::Bounded,
        _ => Handling::Pass,
    }
}

/// `HLunaServiceCall` in SDL's place.
unsafe extern "C" fn call(uri: *const c_char, payload: *const c_char, context: *mut c_void) -> c_int {
    // SAFETY: SDL passes NUL-terminated strings, or null.
    let (u, p) = unsafe { (text(uri), text(payload)) };
    if STARTING.load(Ordering::Acquire) {
        crate::log::line(&format!("luna: SDL calls {u} {}", clip(&p)));
    }
    let handling = handling(&u, &p);
    match handling {
        Handling::LeftOut => {
            crate::log::line(&format!("luna: SDL's call to {u} is left out: SDL would wait for it without a limit"));
            -1
        }
        // SAFETY: SDL's context, filled for libhelpers.
        Handling::Answered if one_reply(context) && app_info().is_some_and(|info| asks_about(&p, &info.id)) => {
            crate::log::line(&format!("luna: SDL's call to {u} is answered from the app's appinfo.json"));
            let message = &APP_INFO_MESSAGE as *const u8 as *mut c_void;
            // SAFETY: SDL's callback with its context, once, before SDL waits
            // (it neither frees nor reads the context after the call), and a
            // message only `message` reads.
            unsafe { deliver(context as *mut usize, std::ptr::null_mut(), message) };
            0
        }
        Handling::Answered | Handling::Bounded if one_reply(context) => {
            let late = (handling == Handling::Bounded).then_some(panel_answered as fn(&str));
            // SAFETY: as above.
            unsafe { bounded(&u, uri, payload, context as *mut usize, late) }
        }
        // A call SDL makes from a reply on the app's thread is made there, in
        // order, rather than waiting on that thread for itself.
        // SAFETY: libhelpers' function, checked in `tap`, with SDL's arguments.
        _ if std::thread::current().name() == Some(CALLER) => unsafe { real_call(uri, payload, context) },
        _ => {
            let starting = STARTING.load(Ordering::Acquire);
            // Copies: SDL builds the payload on its stack.
            // SAFETY: SDL passes NUL-terminated strings, or null.
            let mut job = unsafe {
                Job { uri: owned(uri), payload: owned(payload), context: context as usize, ..Job::default() }
            };
            let made = if starting {
                job.one_reply = one_reply(context);
                None
            } else {
                let (send, receive) = std::sync::mpsc::sync_channel(1);
                job.made = Some(send);
                Some(receive)
            };
            match (submit(job), made) {
                (Ok(()), None) => 0,
                (Ok(()), Some(made)) => made.recv().unwrap_or(-1),
                // SAFETY: libhelpers' function, checked in `tap`, with SDL's arguments.
                (Err(_), _) => unsafe { real_call(uri, payload, context) },
            }
        }
    }
}

/// The app's thread that makes SDL's calls.
const CALLER: &str = "pley-luna-call";

/// A call made on the app's thread.
#[derive(Default)]
struct Job {
    uri: Option<std::ffi::CString>,
    payload: Option<std::ffi::CString>,
    context: usize,
    /// The app's reply in SDL's place, told when the call can't be made.
    reply: Option<&'static Reply>,
    /// Whether SDL's own context, handed over before the call was made, asks
    /// for one reply: SDL is then told when the call can't be made.
    one_reply: bool,
    /// Where SDL, waiting for the call to be made, hears how it went.
    made: Option<std::sync::mpsc::SyncSender<c_int>>,
}

/// Hands a call to the app's thread, started on the first; gives the call
/// back when there is no thread.
fn submit(job: Job) -> Result<(), Job> {
    static CALLS: std::sync::OnceLock<Option<std::sync::Mutex<std::sync::mpsc::Sender<Job>>>> =
        std::sync::OnceLock::new();
    let calls = CALLS.get_or_init(|| {
        let (send, receive) = std::sync::mpsc::channel::<Job>();
        let spawned = std::thread::Builder::new().name(CALLER.into()).spawn(move || {
            for job in receive {
                // SAFETY: libhelpers' function, checked in `tap`, with copies of
                // SDL's strings and SDL's context, or one laid out as it.
                let made = unsafe { real_call(ptr(&job.uri), ptr(&job.payload), job.context as *mut c_void) };
                if let Some(waiting) = job.made {
                    // SDL frees its context itself when the call wasn't made.
                    let _ = waiting.send(made);
                    continue;
                }
                if made == 0 {
                    continue;
                }
                let uri = job.uri.as_deref().map(CStr::to_string_lossy).unwrap_or_default();
                if let Some(reply) = job.reply {
                    no_answer(reply, &format!("luna: {uri} couldn't be called; SDL is told it was turned down"));
                } else if job.one_reply {
                    crate::log::line(&format!("luna: {uri} couldn't be called; SDL is told it was turned down"));
                    let message = &NO_ANSWER_MESSAGE as *const u8 as *mut c_void;
                    // SAFETY: SDL's callback with its context, which SDL handed
                    // over and no reply reaches, once; a message only `message`
                    // reads.
                    unsafe { deliver(job.context as *mut usize, std::ptr::null_mut(), message) };
                } else {
                    crate::log::line(&format!("luna: SDL's subscription to {uri} couldn't be made"));
                }
            }
        });
        match spawned {
            Ok(_) => Some(std::sync::Mutex::new(send)),
            Err(e) => {
                crate::log::line(&format!("luna: SDL's calls are made on SDL's thread: {e}"));
                None
            }
        }
    });
    match calls {
        Some(send) => send.lock().unwrap_or_else(|e| e.into_inner()).send(job).map_err(|e| e.0),
        None => Err(job),
    }
}

/// Whether SDL's context asks for one reply, as SDL's waited calls do.
fn one_reply(context: *mut c_void) -> bool {
    // SAFETY: SDL's context, filled for libhelpers, at least CONTEXT_WORDS long.
    !context.is_null() && unsafe { *(context as *const usize).add(SUBSCRIBES) } == 0
}

/// The app's `appinfo.json`, as the application manager gives it.
struct AppInfo {
    id: String,
    answer: std::ffi::CString,
}

/// The app's info from its `appinfo.json` beside the program, read once;
/// `None` when it can't be read.
fn app_info() -> Option<&'static AppInfo> {
    static INFO: std::sync::OnceLock<Option<AppInfo>> = std::sync::OnceLock::new();
    INFO.get_or_init(|| {
        use std::io::Read;
        let path = std::env::current_exe().ok()?.with_file_name("appinfo.json");
        let mut text = String::new();
        std::fs::File::open(&path).ok()?.take(MAX_APP_INFO).read_to_string(&mut text).ok()?;
        let Some((id, answer)) = app_info_answer(&text) else {
            crate::log::line(&format!("luna: {} isn't an app's appinfo.json", path.display()));
            return None;
        };
        Some(AppInfo { id, answer: std::ffi::CString::new(answer).ok()? })
    })
    .as_ref()
}

/// The id of the app whose `appinfo.json` is `text`, and `getAppInfo`'s answer
/// about it.
pub(crate) fn app_info_answer(text: &str) -> Option<(String, String)> {
    let info: serde_json::Value = serde_json::from_str(text).ok()?;
    let id = info.get("id")?.as_str()?.to_owned();
    Some((id, serde_json::json!({ "returnValue": true, "appInfo": info }).to_string()))
}

/// Whether a `getAppInfo` call's `payload` asks about the app `id`.
pub(crate) fn asks_about(payload: &str, id: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(payload)
        .is_ok_and(|asked| asked.get("id").and_then(|v| v.as_str()) == Some(id))
}

/// Makes SDL's call with a [`Reply`] in place of SDL's context, and tells SDL
/// the call was turned down if the TV hasn't answered in [`WAIT`]; an answer
/// that comes later goes to `late`.
///
/// # Safety
///
/// `uri` and `payload` are SDL's, and `sdl` is SDL's context for one reply.
unsafe fn bounded(
    name: &str,
    uri: *const c_char,
    payload: *const c_char,
    sdl: *mut usize,
    late: Option<fn(&str)>,
) -> c_int {
    let mut words = [0; CONTEXT_WORDS];
    // SAFETY: SDL allocates its context with at least these words.
    unsafe { std::ptr::copy_nonoverlapping(sdl, words.as_mut_ptr(), CONTEXT_WORDS) };
    words[0] = answered as Callback as usize;
    // Kept for the process's life: an answer can still come after SDL was told
    // there was none, and a call or two are made so at most.
    let reply: &'static Reply = Box::leak(Box::new(Reply { words, sdl, answered: AtomicBool::new(false), late }));
    let context = reply as *const Reply as usize;
    // Copies: SDL builds the payload on its stack, which is gone once SDL heard.
    // SAFETY: SDL passes NUL-terminated strings, or null.
    let job =
        unsafe { Job { uri: owned(uri), payload: owned(payload), context, reply: Some(reply), ..Job::default() } };
    if submit(job).is_err() {
        crate::log::line(&format!("luna: SDL waits for {name} without a limit"));
        // SAFETY: libhelpers' function, checked in `tap`, with SDL's strings and a
        // context laid out as SDL's.
        return unsafe { real_call(uri, payload, context as *mut c_void) };
    }
    let called = name.to_owned();
    let watch = std::thread::Builder::new().name("pley-luna-wait".into()).spawn(move || {
        std::thread::sleep(WAIT);
        let why = format!("luna: no answer from {called} in {} s; SDL is told it was turned down", WAIT.as_secs());
        no_answer(reply, &why);
    });
    if let Err(e) = watch {
        crate::log::line(&format!("luna: SDL waits for {name} without a limit: {e}"));
    }
    0
}

/// Tells SDL its call was turned down, unless it heard already.
fn no_answer(reply: &Reply, why: &str) {
    if !reply.answered.swap(true, Ordering::AcqRel) {
        crate::log::line(why);
        let message = &NO_ANSWER_MESSAGE as *const u8 as *mut c_void;
        // SAFETY: SDL's callback, with SDL's context, once, and a message only
        // `message` reads.
        unsafe { deliver(reply.sdl, std::ptr::null_mut(), message) };
    }
}

/// The TV's reply to a bounded call: on to SDL, unless SDL was already told
/// there was none.
unsafe extern "C" fn answered(handle: *mut c_void, message: *mut c_void, context: *mut c_void) -> c_int {
    // SAFETY: the context is the app's [`Reply`], kept for the process's life.
    let reply = unsafe { &*(context as *const Reply) };
    if reply.answered.swap(true, Ordering::AcqRel) {
        match reply.late {
            // SAFETY: luna-service2's message, read as libhelpers reads it.
            Some(late) => late(&unsafe { text(real_message(message)) }),
            None => crate::log::line("luna: an answer came after SDL was told there was none; it is dropped"),
        }
        return 1;
    }
    // SAFETY: SDL's callback with SDL's context, once.
    unsafe { deliver(reply.sdl, handle, message) }
}

/// The panel's resolution, answered after SDL was told there was none.
fn panel_answered(answer: &str) {
    match panel_resolution(answer) {
        Some((w, h)) => {
            crate::log::line(&format!("luna: the panel's resolution came late: {w}×{h}"));
            super::panel_known((w, h));
        }
        None => crate::log::line(&format!("luna: the panel's resolution came late, without one: {}", summary(answer))),
    }
}

/// The panel's width and height in `panelcontroller/getPanelResolution`'s
/// answer.
pub(crate) fn panel_resolution(answer: &str) -> Option<(u32, u32)> {
    let answer: serde_json::Value = serde_json::from_str(answer).ok()?;
    let side = |name| answer.get(name)?.as_u64().filter(|&n| n > 0).and_then(|n| u32::try_from(n).ok());
    Some((side("width")?, side("height")?))
}

/// SDL's callback, as libhelpers would call it.
///
/// # Safety
///
/// `sdl` is SDL's context, not yet answered.
unsafe fn deliver(sdl: *mut usize, handle: *mut c_void, message: *mut c_void) -> c_int {
    // SAFETY: the first word of SDL's context is its callback.
    let callback = unsafe { std::mem::transmute::<usize, Callback>(*sdl) };
    // SAFETY: called as libhelpers calls it.
    unsafe { callback(handle, message, sdl as *mut c_void) }
}

/// `HLunaServiceMessage` in SDL's place.
unsafe extern "C" fn message(msg: *mut c_void) -> *const c_char {
    let answer = if std::ptr::eq(msg as *const u8, &NO_ANSWER_MESSAGE) {
        NO_ANSWER.as_ptr()
    } else if std::ptr::eq(msg as *const u8, &APP_INFO_MESSAGE) {
        app_info().map_or(NO_ANSWER.as_ptr(), |info| info.answer.as_ptr())
    } else {
        // SAFETY: SDL's argument, a luna-service2 message.
        unsafe { real_message(msg) }
    };
    if STARTING.load(Ordering::Acquire) {
        // SAFETY: a NUL-terminated text, or null.
        crate::log::line(&format!("luna: SDL reads {}", summary(&unsafe { text(answer) })));
    }
    answer
}

/// What the log keeps of an answer: its status, not what it carries, such as
/// the parameters the app was opened with.
pub(crate) fn summary(answer: &str) -> String {
    const STATUS: [&str; 6] = ["returnValue", "errorCode", "errorText", "event", "subscribed", "missingConfigs"];
    match serde_json::from_str::<serde_json::Value>(answer) {
        Ok(serde_json::Value::Object(fields)) => {
            let kept: serde_json::Map<_, _> =
                fields.into_iter().filter(|(name, _)| STATUS.contains(&name.as_str())).collect();
            clip(&serde_json::Value::Object(kept).to_string())
        }
        _ => format!("an answer of {} bytes", answer.len()),
    }
}

/// libhelpers' `HLunaServiceMessage`.
///
/// # Safety
///
/// As libhelpers' function, after [`tap`] found it.
unsafe fn real_message(msg: *mut c_void) -> *const c_char {
    // SAFETY: libhelpers' function, checked in `tap`.
    unsafe { std::mem::transmute::<usize, Message>(MESSAGE.load(Ordering::Acquire))(msg) }
}

/// libhelpers' `HLunaServiceCall`.
///
/// # Safety
///
/// As libhelpers' function, after [`tap`] found it.
unsafe fn real_call(uri: *const c_char, payload: *const c_char, context: *mut c_void) -> c_int {
    // SAFETY: libhelpers' function, checked in `tap`.
    unsafe { std::mem::transmute::<usize, Call>(CALL.load(Ordering::Acquire))(uri, payload, context) }
}

/// A copy of a C string, or `None` for null.
///
/// # Safety
///
/// `raw` is NUL-terminated, or null.
unsafe fn owned(raw: *const c_char) -> Option<std::ffi::CString> {
    // SAFETY: as the caller promises.
    (!raw.is_null()).then(|| unsafe { CStr::from_ptr(raw) }.to_owned())
}

fn ptr(s: &Option<std::ffi::CString>) -> *const c_char {
    s.as_deref().map_or(std::ptr::null(), CStr::as_ptr)
}

unsafe fn text(raw: *const c_char) -> String {
    if raw.is_null() {
        return "(none)".into();
    }
    // SAFETY: the caller promises a NUL-terminated string.
    unsafe { CStr::from_ptr(raw) }.to_string_lossy().into_owned()
}

pub(crate) fn clip(text: &str) -> String {
    match text.char_indices().nth(LOGGED) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panels_size_is_left_out_and_the_waits_that_end_on_any_answer_are_bounded() {
        let config = "luna://com.webos.service.config/getConfigs";
        assert_eq!(handling(config, r#"{"configNames":["tv.model.moduleInchType"]}"#), Handling::LeftOut);
        assert_eq!(handling(config, r#"{"configNames":["tv.hw.emmcSize","tv.hw.dramSize"]}"#), Handling::Pass);
        let app_info = "luna://com.webos.applicationManager/getAppInfo";
        assert_eq!(handling(app_info, r#"{"id":"media.pley.app"}"#), Handling::Answered);
        assert_eq!(handling("luna://com.webos.service.panelcontroller/getPanelResolution", "{}"), Handling::Bounded);
        assert_eq!(handling("luna://com.webos.applicationManager/registerNativeApp", "{}"), Handling::Pass);
        assert_eq!(handling("luna://com.webos.service.tvpower/power/getPowerState", "{}"), Handling::Pass);
    }

    #[test]
    fn sdl_hears_once_whether_the_tv_answered_or_not() {
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        unsafe extern "C" fn sdl_callback(_: *mut c_void, message: *mut c_void, _: *mut c_void) -> c_int {
            assert!(!message.is_null());
            CALLS.fetch_add(1, Ordering::SeqCst);
            1
        }
        let mut sdl = [sdl_callback as Callback as usize, 0, 0, 0, 0, 1];
        let words = [answered as Callback as usize, 0, 0, 0, 0, 1];
        let reply = Reply { words, sdl: sdl.as_mut_ptr(), answered: AtomicBool::new(false), late: None };
        let context = &reply as *const Reply as *mut c_void;
        let message = &NO_ANSWER_MESSAGE as *const u8 as *mut c_void;
        // SAFETY: the reply's context and a message the callback only checks.
        unsafe {
            assert_eq!(answered(std::ptr::null_mut(), message, context), 1);
            assert_eq!(answered(std::ptr::null_mut(), message, context), 1);
        }
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "a second answer is dropped");
    }

    #[test]
    fn sdl_reads_no_answer_as_a_call_turned_down() {
        let msg = &NO_ANSWER_MESSAGE as *const u8 as *mut c_void;
        // SAFETY: the no-answer message, which never reaches libhelpers.
        let text = unsafe { text(message(msg)) };
        assert!(text.contains(r#""returnValue":false"#), "{text}");
    }

    #[test]
    fn sdl_learns_the_lifecycle_version_from_the_apps_own_appinfo() {
        let shipped = include_str!("../../../../appinfo.json");
        let (id, answer) = app_info_answer(shipped).unwrap();
        assert_eq!(id, "media.pley.app");
        let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
        assert_eq!(answer["returnValue"], true);
        assert_eq!(answer["appInfo"]["id"], "media.pley.app");
        assert_eq!(answer["appInfo"]["nativeLifeCycleInterfaceVersion"], 2);
        assert_eq!(app_info_answer("[1, 2]"), None);
        assert_eq!(app_info_answer("{"), None);
        assert_eq!(app_info_answer(r#"{"title":"Pley"}"#), None, "an appinfo.json without an id");
    }

    #[test]
    fn only_a_call_about_the_app_itself_is_answered_from_its_appinfo() {
        assert!(asks_about(r#"{"id":"media.pley.app"}"#, "media.pley.app"));
        assert!(asks_about(r#"{"id":"media.pley.app","subscribe":false}"#, "media.pley.app"));
        assert!(!asks_about(r#"{"id":"com.webos.app.home"}"#, "media.pley.app"));
        assert!(!asks_about("{}", "media.pley.app"));
        assert!(!asks_about("not json", "media.pley.app"));
    }

    #[test]
    fn a_late_answer_still_gives_the_panels_resolution() {
        assert_eq!(panel_resolution(r#"{"returnValue":true,"width":3840,"height":2160}"#), Some((3840, 2160)));
        assert_eq!(panel_resolution(r#"{"returnValue":true,"width":0,"height":2160}"#), None);
        assert_eq!(panel_resolution(r#"{"returnValue":false,"errorText":"Denied"}"#), None);
        assert_eq!(panel_resolution(r#"{"width":-1,"height":1080}"#), None);
    }

    #[test]
    fn the_log_keeps_an_answers_status_and_not_what_it_carries() {
        let relaunched = r#"{"event":"relaunch","returnValue":true,"parameters":{"contentTarget":"secret"}}"#;
        let kept: serde_json::Value = serde_json::from_str(&summary(relaunched)).unwrap();
        assert_eq!(kept, serde_json::json!({"event": "relaunch", "returnValue": true}));
        let denied = r#"{"returnValue":false,"errorCode":-1,"errorText":"Denied method call"}"#;
        assert_eq!(serde_json::from_str::<serde_json::Value>(&summary(denied)).unwrap()["errorCode"], -1);
        assert_eq!(summary("plain text"), "an answer of 10 bytes");
    }

    #[test]
    fn a_long_answer_is_clipped() {
        assert_eq!(clip("short"), "short");
        let long = "é".repeat(LOGGED + 5);
        assert_eq!(clip(&long).chars().count(), LOGGED + 1);
        assert!(clip(&long).ends_with('…'));
    }
}

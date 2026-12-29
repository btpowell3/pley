//! LG's `StarfishMediaAPIs`: the C++ class that runs the TV's media pipeline inside the process
//! that makes it, and takes the streams from it. Its functions are found by their C++ names; the
//! object lies in memory of ours.

use std::ffi::{CStr, CString, c_char, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::Duration;

use super::events::{self, Said};
use crate::dl::Lib;

const LIBRARY: &[&str] = &["libplayerAPIs.so.1"];
const CPP: &[&str] = &["libstdc++.so.6"];

/// Far more than the object takes on any firmware (its size isn't published).
const OBJECT: usize = 64 << 10;
/// How long a pipeline may take to go once it was told to.
const UNLOADING: Duration = Duration::from_secs(3);
/// And one that never opened, which may have nothing to say.
const NEVER_LOADED: Duration = Duration::from_secs(1);

/// A pipeline never went: another one would wait for its decoder for ever.
static STUCK: AtomicBool = AtomicBool::new(false);

type Callback = unsafe extern "C" fn(i32, i64, *const c_char, *mut c_void);

/// `std::string` as libstdc++ lays it out: where the text is, how long it is, and room for a
/// short one.
#[repr(C)]
struct CppString {
    data: *const c_char,
    len: usize,
    short: [u8; 16],
}

/// The functions every firmware with this player has. A C++ exception from the first two ends the
/// app: Rust can't catch one.
#[derive(Clone, Copy)]
struct Api {
    new: unsafe extern "C-unwind" fn(*mut c_void, *const c_char),
    load: unsafe extern "C-unwind" fn(*mut c_void, *const c_char, Callback, *mut c_void) -> u8,
    delete: unsafe extern "C" fn(*mut c_void),
    /// Returns a string, which C++ writes to the address given first.
    feed: unsafe extern "C" fn(*mut CppString, *mut c_void, *const c_char),
    play: unsafe extern "C" fn(*mut c_void) -> u8,
    pause: unsafe extern "C" fn(*mut c_void) -> u8,
    unload: unsafe extern "C" fn(*mut c_void) -> u8,
    seek: unsafe extern "C" fn(*mut c_void, *const c_char) -> u8,
    end: unsafe extern "C" fn(*mut c_void) -> u8,
    foreground: unsafe extern "C" fn(*mut c_void) -> u8,
    /// Frees a string's text (`operator delete`).
    free: unsafe extern "C" fn(*mut c_void),
}

impl Api {
    fn open() -> Result<Api, String> {
        // The text of a long reply is freed with the library it was made by.
        let cpp = Lib::open_loaded(CPP).ok_or("no C++ library")?;
        let lib = Lib::open(LIBRARY).ok_or("no player library")?;
        fn find<T: Copy>(lib: &Lib, name: &str) -> Result<T, String> {
            // SAFETY: each caller below gives the function's own type, as LG's C++ declares it.
            unsafe { lib.sym::<T>(name) }.ok_or_else(|| format!("no {name}"))
        }
        Ok(Api {
            new: find(&lib, "_ZN17StarfishMediaAPIsC1EPKc")?,
            load: find(&lib, "_ZN17StarfishMediaAPIs4LoadEPKcPFvixS1_PvES2_")?,
            delete: find(&lib, "_ZN17StarfishMediaAPIsD1Ev")?,
            feed: find(&lib, "_ZN17StarfishMediaAPIs4FeedB5cxx11EPKc")?,
            play: find(&lib, "_ZN17StarfishMediaAPIs4PlayEv")?,
            pause: find(&lib, "_ZN17StarfishMediaAPIs5PauseEv")?,
            unload: find(&lib, "_ZN17StarfishMediaAPIs6UnloadEv")?,
            seek: find(&lib, "_ZN17StarfishMediaAPIs4SeekEPKc")?,
            end: find(&lib, "_ZN17StarfishMediaAPIs7pushEOSEv")?,
            foreground: find(&lib, "_ZN17StarfishMediaAPIs16notifyForegroundEv")?,
            free: find(&cpp, "_ZdlPv")?,
        })
    }

    /// The functions, looked up once.
    fn get() -> Result<Api, String> {
        static API: OnceLock<Result<Api, String>> = OnceLock::new();
        API.get_or_init(Api::open).clone()
    }
}

/// Whether this firmware has the player, else what it lacks.
pub fn available() -> Result<(), String> {
    if STUCK.load(Ordering::SeqCst) {
        return Err("a pipeline before it never went".into());
    }
    Api::get().map(|_| ())
}

/// What became of a unit given to the pipeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fed {
    Taken,
    /// Its queue is full: the same unit again a little later.
    Full,
    Refused,
}

impl Fed {
    /// What the pipeline answered: a word by itself or, on webOS 26, in JSON
    /// (`{"returnValue":"Ok"}`).
    fn of(answer: &[u8]) -> Fed {
        let says = |word: &[u8]| memchr::memmem::find(answer, word).is_some();
        match (says(b"BufferFull"), says(b"Ok")) {
            (true, _) => Fed::Full,
            (false, true) => Fed::Taken,
            (false, false) => Fed::Refused,
        }
    }
}

/// One pipeline, for one file. Every call is made on the thread that made it.
pub struct Starfish {
    api: Api,
    object: *mut c_void,
    listener: Option<&'static Listener>,
    /// It took what it is to play, and may still be opening it.
    accepted: bool,
}

/// Who a pipeline's callbacks are for.
struct Listener {
    said: Box<dyn Fn(Said) + Send + Sync>,
    loaded: AtomicBool,
    failed: AtomicBool,
    /// It is told to go: what it says from now on is nobody's news.
    closing: AtomicBool,
    unloaded: Mutex<bool>,
    wake: Condvar,
}

impl Starfish {
    /// Makes the object. Nothing is opened yet.
    pub fn new() -> Result<Starfish, String> {
        available()?;
        let api = Api::get()?;
        // Never freed: the pipeline's threads may name it after it is gone.
        let object = Box::leak(vec![0u128; OBJECT / size_of::<u128>()].into_boxed_slice()).as_mut_ptr().cast();
        // SAFETY: the constructor of an object in zeroed memory larger than it and aligned for
        // anything. No name: the class then takes one LG lets media clients have.
        unsafe { (api.new)(object, ptr::null()) };
        // SAFETY: an object just made.
        unsafe { (api.foreground)(object) };
        Ok(Starfish { api, object, listener: None, accepted: false })
    }

    /// Opens the pipeline `payload` describes. It is ready when [`Said::Loaded`] comes; false when
    /// it is refused at once. `said` is called from the pipeline's threads.
    pub fn load(&mut self, payload: &str, said: impl Fn(Said) + Send + Sync + 'static) -> bool {
        let Ok(payload) = CString::new(payload) else { return false };
        // Leaked with the object, and for the same reason.
        let listener: &'static Listener = Box::leak(Box::new(Listener {
            said: Box::new(said),
            loaded: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            closing: AtomicBool::new(false),
            unloaded: Mutex::new(false),
            wake: Condvar::new(),
        }));
        self.listener = Some(listener);
        // SAFETY: the payload lasts for the call, the listener for ever.
        let loaded =
            unsafe { (self.api.load)(self.object, payload.as_ptr(), heard, ptr::from_ref(listener).cast_mut().cast()) };
        self.accepted = loaded != 0;
        self.accepted
    }

    /// Gives `data` to stream `es` (1 the picture, 2 the sound), to show at `pts` ns. The pipeline
    /// copies it.
    pub fn feed(&self, es: u8, pts: u64, data: &[u8]) -> Fed {
        let payload = super::payload::feed(data.as_ptr() as usize, data.len(), pts, es);
        let Ok(payload) = CString::new(payload) else { return Fed::Refused };
        let mut reply = CppString { data: ptr::null(), len: 0, short: [0; 16] };
        // SAFETY: a loaded object, a payload that names `data`, which lasts for the call, and room
        // for the string the function returns.
        unsafe { (self.api.feed)(&mut reply, self.object, payload.as_ptr()) };
        if reply.data.is_null() {
            return Fed::Refused;
        }
        // SAFETY: the string just returned: `len` bytes at `data`.
        let text = unsafe { std::slice::from_raw_parts(reply.data.cast::<u8>(), reply.len.min(256)) };
        let fed = Fed::of(text);
        if fed == Fed::Refused {
            crate::log::line(&format!("starfish: not taken: {}", String::from_utf8_lossy(text)));
        }
        if !ptr::eq(reply.data.cast(), reply.short.as_ptr()) {
            // SAFETY: a text too long for the string itself was allocated with `operator new`.
            unsafe { (self.api.free)(reply.data.cast_mut().cast()) };
        }
        fed
    }

    pub fn play(&self) -> bool {
        // SAFETY: a loaded object, here and in the calls below.
        unsafe { (self.api.play)(self.object) != 0 }
    }

    pub fn pause(&self) -> bool {
        // SAFETY: as in `play`.
        unsafe { (self.api.pause)(self.object) != 0 }
    }

    /// Empties the pipeline and has it go on from `ms`.
    pub fn seek(&self, ms: u64) -> bool {
        let Ok(at) = CString::new(ms.to_string()) else { return false };
        // SAFETY: as in `play`; the text lasts for the call.
        unsafe { (self.api.seek)(self.object, at.as_ptr()) != 0 }
    }

    /// Nothing more comes.
    pub fn end(&self) -> bool {
        // SAFETY: as in `play`.
        unsafe { (self.api.end)(self.object) != 0 }
    }
}

impl Drop for Starfish {
    fn drop(&mut self) {
        if let Some(listener) = self.listener {
            listener.closing.store(true, Ordering::SeqCst);
            // One that is still opening has threads at work too.
            let opening = self.accepted && !listener.failed.load(Ordering::SeqCst);
            let loaded = opening || listener.loaded.load(Ordering::SeqCst);
            let gone = listener.unloaded.lock().unwrap_or_else(PoisonError::into_inner);
            // The TV may have taken the decoder itself, and said so.
            let gone = if *gone {
                gone
            } else {
                drop(gone);
                // SAFETY: as in `play`.
                unsafe { (self.api.unload)(self.object) };
                let gone = listener.unloaded.lock().unwrap_or_else(PoisonError::into_inner);
                let most = if loaded { UNLOADING } else { NEVER_LOADED };
                let wait = listener.wake.wait_timeout_while(gone, most, |gone| !*gone);
                wait.unwrap_or_else(PoisonError::into_inner).0
            };
            if !*gone && loaded {
                // Its threads still run: the object can't go from under them.
                crate::log::line("starfish: the pipeline never went");
                STUCK.store(true, Ordering::SeqCst);
                return;
            }
        }
        // SAFETY: the last call on the object; its memory stays.
        unsafe { (self.api.delete)(self.object) };
    }
}

/// The pipeline's callback, on a thread of its own.
unsafe extern "C" fn heard(kind: i32, number: i64, text: *const c_char, listener: *mut c_void) {
    // SAFETY: only these kinds come with a text, which lasts for the call.
    let text = (events::has_text(kind) && !text.is_null()).then(|| unsafe { CStr::from_ptr(text) }.to_string_lossy());
    let Some(said) = events::said(kind, number, text.as_deref()) else { return };
    // SAFETY: the listener `load` leaked.
    let listener = unsafe { &*listener.cast_const().cast::<Listener>() };
    if said == Said::Loaded {
        listener.loaded.store(true, Ordering::SeqCst);
    }
    if said == Said::Unloaded {
        *listener.unloaded.lock().unwrap_or_else(PoisonError::into_inner) = true;
        listener.wake.notify_all();
    }
    if matches!(said, Said::Failed { .. }) {
        listener.failed.store(true, Ordering::SeqCst);
    }
    if !listener.closing.load(Ordering::SeqCst) {
        (listener.said)(said);
    }
}

#[cfg(test)]
mod tests {
    use super::Fed;

    #[test]
    fn an_answer_is_read_as_a_word_or_as_json() {
        for (answer, fed) in [
            ("Ok", Fed::Taken),
            ("BufferFull", Fed::Full),
            (r#"{"returnValue":"Ok"}"#, Fed::Taken),
            (r#"{"returnValue":"BufferFull"}"#, Fed::Full),
            (r#"{"returnValue":"Failed"}"#, Fed::Refused),
            ("", Fed::Refused),
        ] {
            assert_eq!(Fed::of(answer.as_bytes()), fed, "{answer}");
        }
    }
}

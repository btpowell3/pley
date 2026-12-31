//! LG's app-switching control block (`libAcbAPI.so.1`, webOS 4.x only), one
//! of webOS 4's candidates for binding an address playback's picture.
//!
//! Each playback gets its own ACB handle, initialized with the app id SAM
//! launched (a wrong id binds the plane for another app: sound, a black
//! picture, no error) and finalized and destroyed when the playback unloads
//! (an existing handle refuses `setSinkType` and `setMediaId` once registered).
//! Once the pipeline has loaded: the main sink, the pipeline's `mediaId`,
//! `LOADED`, the display window, then the play state, which follows the
//! pipeline's from then on. Every call's trailing task-id pointer is passed:
//! the shorter form corrupts memory.

use std::ffi::{CStr, CString, c_char, c_int, c_long};
use std::sync::OnceLock;

use pley_base::Rect;

use super::machine::AcbState;
use crate::dl::{Lib, fn_table};

type Callback = unsafe extern "C" fn(c_long, c_long, c_long, c_long, c_long, *const c_char);

fn_table! {
    /// The ACB functions the binding uses.
    struct AcbApi {
        AcbAPI_create: unsafe extern "C" fn() -> c_long,
        AcbAPI_initialize: unsafe extern "C" fn(c_long, c_int, *const c_char, Callback) -> c_int,
        AcbAPI_setSinkType: unsafe extern "C" fn(c_long, c_int) -> c_int,
        AcbAPI_setMediaId: unsafe extern "C" fn(c_long, *const c_char) -> c_int,
        AcbAPI_setState: unsafe extern "C" fn(c_long, c_int, c_int, *mut c_long) -> c_int,
        AcbAPI_setDisplayWindow: unsafe extern "C" fn(c_long, c_long, c_long, c_long, c_long, c_int, *mut c_long) -> c_int,
        AcbAPI_setMediaVideoData: unsafe extern "C" fn(c_long, *const c_char, *mut c_long) -> c_int,
        AcbAPI_finalize: unsafe extern "C" fn(c_long) -> c_int,
        AcbAPI_destroy: unsafe extern "C" fn(c_long),
    }
}

// The values LG's URI media clients (NDL_Media) pass.
const PLAYER_TYPE_VIDEO: c_int = 0;
const SINK_MAIN: c_int = 0;
const APP_FOREGROUND: c_int = 1;
const PLAY_UNLOADED: c_int = 0;
const PLAY_LOADED: c_int = 1;
const PLAY_PLAYING: c_int = 2;
const PLAY_PAUSED: c_int = 3;

/// One playback's ACB handle; finalized and destroyed on drop.
pub struct Acb {
    api: &'static AcbApi,
    handle: c_long,
}

/// Answers ACB's notices; logs replies carrying an error so refusals aren't silent.
unsafe extern "C" fn on_event(
    _acb: c_long,
    _task: c_long,
    event: c_long,
    app: c_long,
    play: c_long,
    reply: *const c_char,
) {
    if !reply.is_null() {
        // SAFETY: ACB passes a NUL-terminated string valid for the callback.
        let text = unsafe { CStr::from_ptr(reply) }.to_string_lossy();
        if text.contains("false") || text.contains("ERROR") || text.contains("error") {
            crate::log::line(&format!("acb: event={event} app={app} play={play} {text}"));
        }
    }
}

fn api() -> Option<&'static AcbApi> {
    static API: OnceLock<Option<AcbApi>> = OnceLock::new();
    API.get_or_init(|| {
        let lib = Lib::open(&["libAcbAPI.so.1"])?;
        match AcbApi::load(&lib) {
            Ok(api) => Some(api),
            Err(missing) => {
                crate::log::line(&format!("acb: {} lacks {}", lib.name, missing.join(", ")));
                None
            }
        }
    })
    .as_ref()
}

impl Acb {
    /// Whether this firmware has `libAcbAPI.so.1` with the symbols the binding
    /// uses (webOS 4.x).
    pub fn available() -> bool {
        api().is_some()
    }

    /// Creates a handle for `app_id`, binds the pipeline `media_id`'s picture
    /// to `dest` (device pixels), and sets its play state; `None` when the
    /// library isn't there or a step is refused.
    pub fn bind(app_id: &str, media_id: &str, dest: Rect, full: bool, playing: bool) -> Option<Acb> {
        let api = api()?;
        let app = CString::new(app_id).ok()?;
        let media = CString::new(media_id).ok()?;
        // SAFETY: ACB's functions with their C signatures; the callback lives
        // for the process.
        let handle = unsafe { (api.AcbAPI_create)() };
        if handle == 0 {
            crate::log::line("acb: AcbAPI_create returned 0");
            return None;
        }
        let mut acb = Acb { api, handle };
        let mut task: c_long = 0;
        // SAFETY: a live handle and valid arguments, the task pointer included.
        if !ok(unsafe { (api.AcbAPI_initialize)(handle, PLAYER_TYPE_VIDEO, app.as_ptr(), on_event) }) {
            crate::log::line("acb: AcbAPI_initialize failed");
            return None;
        }
        if !ok(unsafe { (api.AcbAPI_setSinkType)(handle, SINK_MAIN) }) {
            crate::log::line("acb: AcbAPI_setSinkType failed");
            return None;
        }
        if !ok(unsafe { (api.AcbAPI_setMediaId)(handle, media.as_ptr()) }) {
            crate::log::line("acb: AcbAPI_setMediaId failed");
            return None;
        }
        if !ok(unsafe { (api.AcbAPI_setState)(handle, APP_FOREGROUND, PLAY_LOADED, &mut task) }) {
            crate::log::line("acb: AcbAPI_setState(LOADED) failed");
            return None;
        }
        if !acb.place(dest, full) {
            crate::log::line("acb: AcbAPI_setDisplayWindow failed");
            return None;
        }
        let state = if playing { AcbState::Playing } else { AcbState::Paused };
        if !acb.set_state(state) {
            crate::log::line("acb: AcbAPI_setState(play/pause) failed");
            return None;
        }
        Some(acb)
    }

    /// Moves the picture.
    pub fn place(&mut self, dest: Rect, full: bool) -> bool {
        let mut task: c_long = 0;
        let r = |v: f32| v.round() as c_long;
        // SAFETY: as in `bind`.
        ok(unsafe {
            (self.api.AcbAPI_setDisplayWindow)(
                self.handle,
                r(dest.x),
                r(dest.y),
                r(dest.w),
                r(dest.h),
                full as c_int,
                &mut task,
            )
        })
    }

    /// Sends the video's format (`videoInfo`) so ACB unmutes the video plane.
    pub fn set_video_data(&mut self, json: &str) -> bool {
        let Ok(data) = CString::new(json) else { return false };
        let mut task: c_long = 0;
        // SAFETY: a live handle, NUL-terminated JSON, and a valid task pointer.
        let res = ok(unsafe { (self.api.AcbAPI_setMediaVideoData)(self.handle, data.as_ptr(), &mut task) });
        if !res {
            crate::log::line("acb: AcbAPI_setMediaVideoData failed");
        }
        res
    }

    /// Follows the pipeline's play state.
    pub fn set_state(&mut self, state: AcbState) -> bool {
        let play = match state {
            AcbState::Playing => PLAY_PLAYING,
            AcbState::Paused => PLAY_PAUSED,
            AcbState::Unloaded => PLAY_UNLOADED,
        };
        let mut task: c_long = 0;
        // SAFETY: as in `bind`.
        ok(unsafe { (self.api.AcbAPI_setState)(self.handle, APP_FOREGROUND, play, &mut task) })
    }
}

impl Drop for Acb {
    fn drop(&mut self) {
        // SAFETY: a handle created by AcbAPI_create, finalized and destroyed once.
        unsafe {
            (self.api.AcbAPI_finalize)(self.handle);
            (self.api.AcbAPI_destroy)(self.handle);
        }
    }
}

/// ACB's calls answer true (non-zero) when they went through; -1 is a refusal.
fn ok(result: c_int) -> bool {
    result > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn off_webos_4_there_is_no_control_block() {
        if cfg!(not(target_os = "linux")) {
            assert!(!Acb::available());
        }
        assert!(ok(1) && !ok(0) && !ok(-1));
    }
}

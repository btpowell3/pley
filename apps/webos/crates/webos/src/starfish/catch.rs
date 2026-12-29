//! The pipeline LG's player makes for itself, caught as it is made. Its `libpf` calls
//! `gst_pipeline_new`, and the loader looks for that in the program first: the TV's build exports
//! one (`crates/app/build.rs` has the linker put it in the dynamic symbols), which calls
//! GStreamer's and keeps a reference to what it made.

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard, PoisonError};

use super::gst::{Gst, Ref};

/// What is made while a pipeline is being opened.
enum Net {
    Away,
    Out(Vec<Ref>),
}

static NET: Mutex<Net> = Mutex::new(Net::Away);

fn net() -> MutexGuard<'static, Net> {
    NET.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Keeps the pipelines LG's library makes from now on.
pub fn start() {
    *net() = Net::Out(Vec::new());
}

/// The one it made since [`start`]; none, or more than one, says that this firmware does it
/// another way.
pub fn take() -> Result<Ref, String> {
    let Net::Out(mut made) = std::mem::replace(&mut *net(), Net::Away) else {
        return Err("no pipeline was looked for".into());
    };
    match (made.pop(), made.len()) {
        (Some(pipeline), 0) => Ok(pipeline),
        (None, _) => Err("LG's pipeline wasn't seen being made".into()),
        (Some(_), more) => Err(format!("LG's player made {} pipelines", more + 1)),
    }
}

/// Stops looking: what was opened goes, or needs nothing of its own.
pub fn stop() {
    *net() = Net::Away;
}

/// `made` came out of `gst_pipeline_new`, for the code at `caller`.
///
/// # Safety
///
/// `made` is null or the pipeline just made.
#[cfg_attr(not(all(target_os = "linux", target_arch = "arm")), allow(dead_code))]
unsafe fn made(made: *mut c_void, caller: *const c_void) {
    let Net::Out(kept) = &mut *net() else { return };
    if from_lg(caller)
        && let Ok(gst) = Gst::get()
    {
        // SAFETY: the caller's word. The reference is one more: the pipeline is its maker's still.
        kept.extend(unsafe { gst.hold(made) });
    }
}

/// Whether the code at `caller` is in LG's `libpf`, whose pipelines are the player's.
#[cfg(unix)]
fn from_lg(caller: *const c_void) -> bool {
    // SAFETY: an all-zero Dl_info is a valid one; `dladdr` fills it for any address, with a name
    // that lasts as long as the library.
    unsafe {
        let mut info: libc::Dl_info = std::mem::zeroed();
        libc::dladdr(caller, &mut info) != 0
            && !info.dli_fname.is_null()
            && std::ffi::CStr::from_ptr(info.dli_fname).to_bytes().windows(6).any(|name| name == b"/libpf")
    }
}

#[cfg(not(unix))]
#[allow(dead_code)]
fn from_lg(_caller: *const c_void) -> bool {
    false
}

/// `gst_pipeline_new` for every library in the process: GStreamer's own does the work.
///
/// The caller's address is in `lr` as the function starts, where no Rust can read it: a few
/// instructions pass it on as a second argument.
#[cfg(all(target_os = "linux", target_arch = "arm"))]
#[unsafe(no_mangle)]
#[unsafe(naked)]
pub unsafe extern "C" fn gst_pipeline_new(_name: *const std::ffi::c_char) -> *mut c_void {
    std::arch::naked_asm!("mov r1, lr", "b {new}", new = sym new_for)
}

#[cfg(all(target_os = "linux", target_arch = "arm"))]
unsafe extern "C" fn new_for(name: *const std::ffi::c_char, caller: *const c_void) -> *mut c_void {
    let Some(new) = super::gst::new_pipeline() else { return std::ptr::null_mut() };
    // SAFETY: the caller's own call, passed on, and what it returned.
    unsafe {
        let pipeline = new(name);
        made(pipeline, caller);
        pipeline
    }
}

/// Keeps the function above in the program, where nothing calls it.
#[cfg(all(target_os = "linux", target_arch = "arm"))]
#[used]
static KEPT: unsafe extern "C" fn(*const std::ffi::c_char) -> *mut c_void = gst_pipeline_new;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pipeline_that_wasnt_seen_is_said_so() {
        assert!(take().is_err());
        start();
        // What isn't LG's library's isn't kept.
        // SAFETY: nothing was made.
        unsafe { made(std::ptr::null_mut(), std::ptr::null()) };
        assert_eq!(take().err().as_deref(), Some("LG's pipeline wasn't seen being made"));
        start();
        stop();
        assert!(take().is_err());
    }
}

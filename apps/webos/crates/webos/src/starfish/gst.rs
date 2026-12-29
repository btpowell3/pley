//! The TV's GStreamer, as much of it as this player reaches: the copy LG's pipeline runs on, opened
//! at run time as every library of the TV's. Types and prototypes are GStreamer's public ones
//! (stable for all of 1.x); nothing newer than 1.16 is used.

use std::ffi::{CStr, c_char, c_int, c_uint, c_ulong, c_void};
use std::ptr::{self, NonNull};
use std::sync::OnceLock;

use crate::dl::{Lib, fn_table};

const GSTREAMER: &[&str] = &["libgstreamer-1.0.so.0"];
const GOBJECT: &[&str] = &["libgobject-2.0.so.0"];
const GLIB: &[&str] = &["libglib-2.0.so.0"];

/// Any of GStreamer's and GLib's objects.
pub type Ptr = *mut c_void;

/// `GstState`.
pub const PAUSED: c_int = 3;
pub const PLAYING: c_int = 4;
const NULL: c_int = 1;
/// `GstStateChangeReturn`'s failure.
const FAILURE: c_int = 0;
/// `GST_FORMAT_TIME`, and no time.
const TIME: c_int = 3;
pub const NO_TIME: u64 = u64::MAX;

/// `GstPadProbeType`.
pub const BUFFER: c_uint = 0x10;
pub const BUFFER_LIST: c_uint = 0x20;
pub const EVENT_DOWNSTREAM: c_uint = 0x40;
pub const EVENT_FLUSH: c_uint = 0x100;
/// `GstPadProbeReturn`.
pub const DROP: c_int = 0;
pub const OK: c_int = 1;
pub const HANDLED: c_int = 4;
/// `GstFlowReturn`.
pub const FLOW_OK: c_int = 0;
pub const FLOW_NOT_NEGOTIATED: c_int = -4;

/// `GstEventType`.
pub const FLUSH_STOP: c_uint = 0x1407;
pub const STREAM_START: c_uint = 0x280e;
pub const CAPS: c_uint = 0x320e;
pub const SEGMENT: c_uint = 0x460e;
/// The flag of events a pad keeps.
const STICKY: c_uint = 1 << 3;

/// GLib's fundamental types.
pub const BOOLEAN: usize = 5 << 2;
pub const INT: usize = 6 << 2;
pub const STRING: usize = 16 << 2;

/// `GstMiniObject`, which buffers, events and caps start with.
#[repr(C)]
struct MiniObject {
    kind: usize,
    refcount: c_int,
    lockstate: c_int,
    flags: c_uint,
    copy: Ptr,
    dispose: Ptr,
    free: Ptr,
    priv_uint: c_uint,
    priv_pointer: Ptr,
}

#[repr(C)]
struct Buffer {
    object: MiniObject,
    pool: Ptr,
    pts: u64,
    dts: u64,
    duration: u64,
}

#[repr(C)]
struct Event {
    object: MiniObject,
    kind: c_uint,
}

/// `GstPadProbeInfo`.
#[repr(C)]
pub struct ProbeInfo {
    pub kind: c_uint,
    id: c_ulong,
    /// The buffer or the event.
    pub data: Ptr,
    offset: u64,
    size: c_uint,
    result: ProbeResult,
}

#[repr(C)]
union ProbeResult {
    reserved: [Ptr; 4],
    flow: c_int,
}

impl ProbeInfo {
    /// What became of the buffer, for a probe that answers [`HANDLED`].
    pub fn set_flow(&mut self, flow: c_int) {
        self.result.flow = flow;
    }
}

/// `GstSegment`: how a stream's times lie on the pipeline's clock.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct Segment {
    flags: c_uint,
    rate: f64,
    applied_rate: f64,
    format: c_int,
    base: u64,
    offset: u64,
    start: u64,
    stop: u64,
    time: u64,
    position: u64,
    duration: u64,
    reserved: [usize; 4],
}

impl Segment {
    /// Whether a time of the stream comes at the same time by both.
    pub fn places_as(&self, other: &Segment) -> bool {
        let where_to = |s: &Segment| (s.rate, s.base, s.offset, s.start);
        where_to(self) == where_to(other)
    }
}

#[repr(C)]
struct Value {
    kind: usize,
    data: [u64; 2],
}

/// `GParamSpec`'s beginning.
#[repr(C)]
struct Param {
    class: Ptr,
    name: *const c_char,
    flags: c_uint,
    kind: usize,
}

// The layouts on the TV, as GStreamer's headers make them there.
#[cfg(target_arch = "arm")]
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<MiniObject>() == 36);
    assert!(offset_of!(Buffer, pts) == 40 && offset_of!(Buffer, duration) == 56);
    assert!(offset_of!(Event, kind) == 36);
    assert!(offset_of!(ProbeInfo, data) == 8 && offset_of!(ProbeInfo, result) == 28);
    assert!(size_of::<Segment>() == 104 && offset_of!(Segment, base) == 32);
    assert!(size_of::<Value>() == 24 && offset_of!(Param, kind) == 12);
};

pub type Probe = unsafe extern "C" fn(Ptr, *mut ProbeInfo, Ptr) -> c_int;
type Destroy = unsafe extern "C" fn(Ptr);

fn_table! {
    struct GstFns {
        gst_init_check: unsafe extern "C" fn(*mut c_int, *mut Ptr, *mut Ptr) -> c_int,
        gst_version_string: unsafe extern "C" fn() -> *mut c_char,
        gst_parse_launch: unsafe extern "C" fn(*const c_char, *mut Ptr) -> Ptr,
        gst_bin_get_by_name: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
        gst_bin_iterate_recurse: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_iterator_next: unsafe extern "C" fn(Ptr, *mut Value) -> c_int,
        gst_iterator_resync: unsafe extern "C" fn(Ptr),
        gst_iterator_free: unsafe extern "C" fn(Ptr),
        gst_element_get_factory: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_element_factory_get_metadata: unsafe extern "C" fn(Ptr, *const c_char) -> *const c_char,
        gst_element_set_state: unsafe extern "C" fn(Ptr, c_int) -> c_int,
        gst_element_get_state: unsafe extern "C" fn(Ptr, *mut c_int, *mut c_int, u64) -> c_int,
        gst_element_get_clock: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_element_get_base_time: unsafe extern "C" fn(Ptr) -> u64,
        gst_element_set_base_time: unsafe extern "C" fn(Ptr, u64),
        gst_element_set_start_time: unsafe extern "C" fn(Ptr, u64),
        gst_pipeline_use_clock: unsafe extern "C" fn(Ptr, Ptr),
        gst_element_send_event: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
        gst_element_get_static_pad: unsafe extern "C" fn(Ptr, *const c_char) -> Ptr,
        gst_pad_get_peer: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_pad_get_parent_element: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_pad_add_probe: unsafe extern "C" fn(Ptr, c_uint, Probe, Ptr, Option<Destroy>) -> c_ulong,
        gst_pad_remove_probe: unsafe extern "C" fn(Ptr, c_ulong),
        gst_pad_push: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
        gst_pad_push_list: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
        gst_pad_push_event: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
        gst_pad_get_sticky_event: unsafe extern "C" fn(Ptr, c_uint, c_uint) -> Ptr,
        gst_pad_store_sticky_event: unsafe extern "C" fn(Ptr, Ptr) -> c_int,
        gst_event_get_seqnum: unsafe extern "C" fn(Ptr) -> u32,
        gst_event_set_seqnum: unsafe extern "C" fn(Ptr, u32),
        gst_event_copy_segment: unsafe extern "C" fn(Ptr, *mut Segment),
        gst_event_parse_caps: unsafe extern "C" fn(Ptr, *mut Ptr),
        gst_event_new_caps: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_event_new_flush_start: unsafe extern "C" fn() -> Ptr,
        gst_event_new_flush_stop: unsafe extern "C" fn(c_int) -> Ptr,
        gst_segment_to_running_time: unsafe extern "C" fn(*const Segment, c_int, u64) -> u64,
        gst_caps_copy: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_caps_get_structure: unsafe extern "C" fn(Ptr, c_uint) -> Ptr,
        gst_structure_remove_field: unsafe extern "C" fn(Ptr, *const c_char),
        gst_structure_set: unsafe extern "C" fn(Ptr, *const c_char, ...),
        gst_buffer_new_allocate: unsafe extern "C" fn(Ptr, usize, Ptr) -> Ptr,
        gst_buffer_fill: unsafe extern "C" fn(Ptr, usize, *const c_void, usize) -> usize,
        gst_buffer_memset: unsafe extern "C" fn(Ptr, usize, u8, usize) -> usize,
        gst_buffer_get_size: unsafe extern "C" fn(Ptr) -> usize,
        gst_mini_object_ref: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_mini_object_unref: unsafe extern "C" fn(Ptr),
        gst_mini_object_make_writable: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_object_ref: unsafe extern "C" fn(Ptr) -> Ptr,
        gst_object_unref: unsafe extern "C" fn(Ptr),
    }
}

fn_table! {
    struct ObjectFns {
        g_object_set: unsafe extern "C" fn(Ptr, *const c_char, ...),
        g_object_get: unsafe extern "C" fn(Ptr, *const c_char, ...),
        g_object_class_find_property: unsafe extern "C" fn(Ptr, *const c_char) -> *const Param,
        g_signal_emit_by_name: unsafe extern "C" fn(Ptr, *const c_char, ...),
        g_signal_connect_data: unsafe extern "C" fn(
            Ptr,
            *const c_char,
            Ptr,
            Ptr,
            Option<unsafe extern "C" fn(Ptr, Ptr)>,
            c_uint,
        ) -> c_ulong,
        g_signal_handler_disconnect: unsafe extern "C" fn(Ptr, c_ulong),
        g_type_name: unsafe extern "C" fn(usize) -> *const c_char,
        g_value_get_object: unsafe extern "C" fn(*const Value) -> Ptr,
        g_value_reset: unsafe extern "C" fn(*mut Value) -> *mut Value,
        g_value_unset: unsafe extern "C" fn(*mut Value),
    }
}

fn_table! {
    struct GlibFns {
        g_free: unsafe extern "C" fn(Ptr),
        g_clear_error: unsafe extern "C" fn(*mut Ptr),
    }
}

/// GStreamer, once it is open.
pub struct Gst {
    gst: GstFns,
    object: ObjectFns,
    glib: GlibFns,
}

/// A reference of ours to an element, a pad or a clock.
pub struct Ref {
    gst: &'static Gst,
    ptr: NonNull<c_void>,
}

// SAFETY: GStreamer's objects are counted atomically and take calls from any thread.
unsafe impl Send for Ref {}
// SAFETY: as above.
unsafe impl Sync for Ref {}

impl Clone for Ref {
    fn clone(&self) -> Ref {
        // SAFETY: an object we hold a reference to.
        unsafe { (self.gst.gst.gst_object_ref)(self.ptr()) };
        Ref { gst: self.gst, ptr: self.ptr }
    }
}

impl Drop for Ref {
    fn drop(&mut self) {
        // SAFETY: the reference this one holds.
        unsafe { (self.gst.gst.gst_object_unref)(self.ptr()) };
    }
}

impl Ref {
    pub fn ptr(&self) -> Ptr {
        self.ptr.as_ptr()
    }
}

/// A reference of ours to an event.
pub struct EventRef {
    gst: &'static Gst,
    ptr: NonNull<c_void>,
}

impl EventRef {
    /// Which segment, stream or seek it is of: events that belong together have the same.
    pub fn seqnum(&self) -> u32 {
        // SAFETY: an event we hold.
        unsafe { (self.gst.gst.gst_event_get_seqnum)(self.ptr.as_ptr()) }
    }

    /// A segment event's segment.
    pub fn segment(&self) -> Segment {
        let mut segment = Segment::default();
        // SAFETY: an event of that kind (`Gst::sticky`'s caller asked for it), and room for it.
        unsafe { (self.gst.gst.gst_event_copy_segment)(self.ptr.as_ptr(), &mut segment) };
        segment
    }

    /// The event, its reference the caller's now.
    pub fn into_ptr(self) -> Ptr {
        let ptr = self.ptr.as_ptr();
        std::mem::forget(self);
        ptr
    }
}

impl Drop for EventRef {
    fn drop(&mut self) {
        // SAFETY: the reference this one holds.
        unsafe { (self.gst.gst.gst_mini_object_unref)(self.ptr.as_ptr()) };
    }
}

/// `gst_pipeline_new`.
#[cfg(all(target_os = "linux", target_arch = "arm"))]
pub type NewPipeline = unsafe extern "C" fn(*const c_char) -> Ptr;

/// GStreamer's own `gst_pipeline_new`: asked of the library itself, which never finds the one this
/// program exports under that name.
#[cfg(all(target_os = "linux", target_arch = "arm"))]
pub fn new_pipeline() -> Option<NewPipeline> {
    static REAL: OnceLock<Option<NewPipeline>> = OnceLock::new();
    // SAFETY: the function's public prototype.
    *REAL.get_or_init(|| unsafe { Lib::open_loaded(GSTREAMER)?.sym("gst_pipeline_new") })
}

impl Gst {
    /// GStreamer, opened and set up once; what is missing where it isn't.
    pub fn get() -> Result<&'static Gst, String> {
        static GST: OnceLock<Result<Gst, String>> = OnceLock::new();
        GST.get_or_init(Gst::open).as_ref().map_err(Clone::clone)
    }

    fn open() -> Result<Gst, String> {
        let missing = |names: Vec<&str>| format!("no {}", names.join(", "));
        let lib = Lib::open_loaded(GSTREAMER).ok_or("no GStreamer")?;
        let gst = GstFns::load(&lib).map_err(missing)?;
        let object = ObjectFns::load(&Lib::open_loaded(GOBJECT).ok_or("no GObject")?).map_err(missing)?;
        let glib = GlibFns::load(&Lib::open_loaded(GLIB).ok_or("no GLib")?).map_err(missing)?;
        // SAFETY: no arguments and no error asked for; the second time it does nothing.
        if unsafe { (gst.gst_init_check)(ptr::null_mut(), ptr::null_mut(), ptr::null_mut()) } == 0 {
            return Err("GStreamer doesn't start".into());
        }
        let this = Gst { gst, object, glib };
        // SAFETY: a string that is ours to free.
        let version = unsafe { this.text((this.gst.gst_version_string)()) };
        crate::log::line(&format!("starfish: {}", version.unwrap_or_default()));
        Ok(this)
    }

    /// Takes over a string GLib allocated.
    ///
    /// # Safety
    ///
    /// `text` is null or such a string, which nothing else frees.
    unsafe fn text(&self, text: *mut c_char) -> Option<String> {
        if text.is_null() {
            return None;
        }
        // SAFETY: the caller's word.
        unsafe {
            let copy = CStr::from_ptr(text).to_string_lossy().into_owned();
            (self.glib.g_free)(text.cast());
            Some(copy)
        }
    }

    /// The object at `ptr`, whose reference is ours to give back; none for null.
    fn own(&'static self, ptr: Ptr) -> Option<Ref> {
        NonNull::new(ptr).map(|ptr| Ref { gst: self, ptr })
    }

    /// The object at `ptr` with a reference of its own; none for null.
    ///
    /// # Safety
    ///
    /// `ptr` is null or a live object of GStreamer's.
    pub unsafe fn hold(&'static self, ptr: Ptr) -> Option<Ref> {
        if !ptr.is_null() {
            // SAFETY: the caller's word.
            unsafe { (self.gst.gst_object_ref)(ptr) };
        }
        self.own(ptr)
    }

    /// A pipeline as `gst-launch` describes it.
    pub fn launch(&'static self, description: &CStr) -> Result<Ref, String> {
        let mut error = ptr::null_mut();
        // SAFETY: a description and room for an error.
        let made = unsafe { (self.gst.gst_parse_launch)(description.as_ptr(), &mut error) };
        let made = self.own(made);
        if !error.is_null() {
            // SAFETY: the error just given. A pipeline can come with one: it lacks something.
            unsafe { (self.glib.g_clear_error)(&mut error) };
            return Err("the sound's pipeline can't be made".into());
        }
        made.ok_or_else(|| "no pipeline for the sound".into())
    }

    pub fn named(&'static self, bin: &Ref, name: &CStr) -> Option<Ref> {
        // SAFETY: a bin we hold; what is returned is ours.
        self.own(unsafe { (self.gst.gst_bin_get_by_name)(bin.ptr(), name.as_ptr()) })
    }

    /// Everything in `bin`, and in the bins in it.
    pub fn elements(&'static self, bin: &Ref) -> Vec<Ref> {
        const DONE: c_int = 0;
        const FOUND: c_int = 1;
        const CHANGED: c_int = 2;
        let mut found = Vec::new();
        let mut value = Value { kind: 0, data: [0; 2] };
        let mut again = 5;
        // SAFETY: a bin we hold, an iterator of ours, and a value that starts empty, as GLib has
        // it; each element is held before the value lets it go.
        unsafe {
            let elements = (self.gst.gst_bin_iterate_recurse)(bin.ptr());
            if elements.is_null() {
                return found;
            }
            loop {
                match (self.gst.gst_iterator_next)(elements, &mut value) {
                    FOUND => {
                        found.extend(self.hold((self.object.g_value_get_object)(&value)));
                        (self.object.g_value_reset)(&mut value);
                    }
                    CHANGED if again > 0 => {
                        again -= 1;
                        found.clear();
                        (self.gst.gst_iterator_resync)(elements);
                    }
                    DONE => break,
                    _ => break,
                }
            }
            if value.kind != 0 {
                (self.object.g_value_unset)(&mut value);
            }
            (self.gst.gst_iterator_free)(elements);
        }
        found
    }

    /// The name of the type of the object at `ptr`: `GstH265Parse`.
    ///
    /// # Safety
    ///
    /// `ptr` is a live GObject.
    pub unsafe fn type_name(&self, ptr: Ptr) -> String {
        // SAFETY: an object starts with its class, which starts with its type.
        unsafe {
            let class = *ptr.cast::<*const usize>();
            let name = (self.object.g_type_name)(*class);
            if name.is_null() { String::new() } else { CStr::from_ptr(name).to_string_lossy().into_owned() }
        }
    }

    pub fn type_of(&self, object: &Ref) -> String {
        // SAFETY: an object we hold.
        unsafe { self.type_name(object.ptr()) }
    }

    /// What an element says it is: `Sink/Video`.
    pub fn class_of(&self, element: &Ref) -> String {
        // SAFETY: an element we hold; its factory and the text are the registry's.
        unsafe {
            let factory = (self.gst.gst_element_get_factory)(element.ptr());
            if factory.is_null() {
                return String::new();
            }
            let class = (self.gst.gst_element_factory_get_metadata)(factory, c"klass".as_ptr());
            if class.is_null() { String::new() } else { CStr::from_ptr(class).to_string_lossy().into_owned() }
        }
    }

    /// Whether the object at `ptr` has a property `name` of `kind` that can be set.
    ///
    /// # Safety
    ///
    /// `ptr` is a live GObject.
    pub unsafe fn takes(&self, ptr: Ptr, name: &CStr, kind: usize) -> bool {
        const WRITABLE: c_uint = 2;
        // SAFETY: an object starts with its class, whose list of properties is asked.
        unsafe {
            let class = *ptr.cast::<Ptr>();
            let found = (self.object.g_object_class_find_property)(class, name.as_ptr());
            !found.is_null() && (*found).kind == kind && (*found).flags & WRITABLE != 0
        }
    }

    pub fn has(&self, object: &Ref, name: &CStr, kind: usize) -> bool {
        // SAFETY: an object we hold.
        unsafe { self.takes(object.ptr(), name, kind) }
    }

    /// Sets a property [`Gst::has`] found, a [`BOOLEAN`] one.
    pub fn set_bool(&self, object: &Ref, name: &CStr, on: bool) {
        // SAFETY: an object we hold and a property of that type; null ends the list.
        unsafe { (self.object.g_object_set)(object.ptr(), name.as_ptr(), c_int::from(on), ptr::null::<c_char>()) };
    }

    /// Sets a [`STRING`] property of the object at `ptr`.
    ///
    /// # Safety
    ///
    /// `ptr` is a live GObject, and [`Gst::takes`] found the property.
    pub unsafe fn set_text(&self, ptr: Ptr, name: &CStr, text: &CStr) {
        // SAFETY: the caller's word; the object copies the text, and null ends the list.
        unsafe { (self.object.g_object_set)(ptr, name.as_ptr(), text.as_ptr(), ptr::null::<c_char>()) };
    }

    /// Reads a [`STRING`] property [`Gst::has`] found.
    pub fn text_of(&self, object: &Ref, name: &CStr) -> Option<String> {
        let mut text: *mut c_char = ptr::null_mut();
        // SAFETY: an object we hold, a property of that type and room for the string, which is
        // ours to free; null ends the list.
        unsafe {
            (self.object.g_object_get)(
                object.ptr(),
                name.as_ptr(),
                &mut text as *mut *mut c_char,
                ptr::null::<c_char>(),
            );
            self.text(text)
        }
    }

    /// Reads a 64-bit property: the caller knows it is one.
    pub fn number_of(&self, object: &Ref, name: &CStr) -> u64 {
        let mut number = 0u64;
        // SAFETY: as in `text_of`.
        unsafe {
            (self.object.g_object_get)(object.ptr(), name.as_ptr(), &mut number as *mut u64, ptr::null::<c_char>());
        }
        number
    }

    /// Sets an element's state; false when it refuses.
    pub fn set_state(&self, element: &Ref, state: c_int) -> bool {
        // SAFETY: an element we hold.
        unsafe { (self.gst.gst_element_set_state)(element.ptr(), state) != FAILURE }
    }

    /// Stops an element for good.
    pub fn stop(&self, element: &Ref) {
        self.set_state(element, NULL);
    }

    /// The state an element is in; none while it goes from one to another.
    pub fn state(&self, element: &Ref) -> Option<c_int> {
        let (mut state, mut pending) = (0, 0);
        // SAFETY: an element we hold and room for both; it doesn't wait.
        unsafe { (self.gst.gst_element_get_state)(element.ptr(), &mut state, &mut pending, 0) };
        (pending == 0).then_some(state)
    }

    pub fn base_time(&self, element: &Ref) -> u64 {
        // SAFETY: an element we hold.
        unsafe { (self.gst.gst_element_get_base_time)(element.ptr()) }
    }

    /// Has `pipeline` run by the clock and the times of `other`; false while that has no clock.
    pub fn run_as(&'static self, pipeline: &Ref, other: &Ref, base_time: u64) -> bool {
        // SAFETY: pipelines we hold; the clock's reference is ours.
        unsafe {
            let Some(clock) = self.own((self.gst.gst_element_get_clock)(other.ptr())) else { return false };
            (self.gst.gst_pipeline_use_clock)(pipeline.ptr(), clock.ptr());
            // Otherwise the pipeline sets a base time of its own when it plays.
            (self.gst.gst_element_set_start_time)(pipeline.ptr(), NO_TIME);
            (self.gst.gst_element_set_base_time)(pipeline.ptr(), base_time);
        }
        true
    }

    /// Empties an element that is fed, and has it go on after.
    pub fn flush(&self, element: &Ref) {
        // SAFETY: an element we hold; it takes the events. The times go on as they were.
        unsafe {
            (self.gst.gst_element_send_event)(element.ptr(), (self.gst.gst_event_new_flush_start)());
            (self.gst.gst_element_send_event)(element.ptr(), (self.gst.gst_event_new_flush_stop)(0));
        }
    }

    pub fn pad(&'static self, element: &Ref, name: &CStr) -> Option<Ref> {
        // SAFETY: an element we hold; the pad's reference is ours.
        self.own(unsafe { (self.gst.gst_element_get_static_pad)(element.ptr(), name.as_ptr()) })
    }

    /// The element `pad` is linked to.
    pub fn linked(&'static self, pad: &Ref) -> Option<Ref> {
        // SAFETY: a pad we hold; both references are ours.
        unsafe {
            let peer = self.own((self.gst.gst_pad_get_peer)(pad.ptr()))?;
            self.own((self.gst.gst_pad_get_parent_element)(peer.ptr()))
        }
    }

    /// Has `probe` see what of `mask` goes through `pad`, with `with`, until the probe or the pad
    /// goes.
    ///
    /// # Safety
    ///
    /// `probe` takes its last argument as a `*const T`.
    pub unsafe fn watch<T: Send + Sync>(
        &self,
        pad: &Ref,
        mask: c_uint,
        probe: Probe,
        with: std::sync::Arc<T>,
    ) -> c_ulong {
        unsafe extern "C" fn done<T>(with: Ptr) {
            // SAFETY: the count `into_raw` left with the pad.
            drop(unsafe { std::sync::Arc::from_raw(with.cast_const().cast::<T>()) });
        }
        let with = std::sync::Arc::into_raw(with).cast_mut().cast();
        // SAFETY: a pad we hold; `with` lasts until `done`.
        unsafe { (self.gst.gst_pad_add_probe)(pad.ptr(), mask, probe, with, Some(done::<T>)) }
    }

    pub fn unwatch(&self, pad: &Ref, id: c_ulong) {
        // SAFETY: a pad we hold and a probe of ours on it.
        unsafe { (self.gst.gst_pad_remove_probe)(pad.ptr(), id) };
    }

    /// Has `handler` hear a signal of `object`, with `with`.
    ///
    /// # Safety
    ///
    /// `handler` is a C function of the signal's prototype, whose last argument is a `*const T`.
    pub unsafe fn connect<T: Send + Sync>(
        &self,
        object: &Ref,
        signal: &CStr,
        handler: Ptr,
        with: std::sync::Arc<T>,
    ) -> c_ulong {
        unsafe extern "C" fn done<T>(with: Ptr, _closure: Ptr) {
            // SAFETY: the count `into_raw` left with the signal.
            drop(unsafe { std::sync::Arc::from_raw(with.cast_const().cast::<T>()) });
        }
        let with = std::sync::Arc::into_raw(with).cast_mut().cast();
        // SAFETY: an object we hold; the caller's word for the handler.
        unsafe { (self.object.g_signal_connect_data)(object.ptr(), signal.as_ptr(), handler, with, Some(done::<T>), 0) }
    }

    pub fn disconnect(&self, object: &Ref, id: c_ulong) {
        // SAFETY: an object we hold and a handler of ours on it.
        unsafe { (self.object.g_signal_handler_disconnect)(object.ptr(), id) };
    }

    /// The last event of `kind` that went through `pad`.
    pub fn sticky(&'static self, pad: &Ref, kind: c_uint) -> Option<EventRef> {
        // SAFETY: a pad we hold; the event's reference is ours.
        let event = unsafe { (self.gst.gst_pad_get_sticky_event)(pad.ptr(), kind, 0) };
        NonNull::new(event).map(|ptr| EventRef { gst: self, ptr })
    }

    /// When `at` ns of a stream's time is, counted from the pipeline's base time; none outside it.
    pub fn running_time(&self, segment: &Segment, at: u64) -> Option<u64> {
        // SAFETY: a segment, copied from an event.
        let time = unsafe { (self.gst.gst_segment_to_running_time)(segment, TIME, at) };
        (time != NO_TIME).then_some(time)
    }

    /// Gives `data` to an `appsrc`, to play at `pts`.
    pub fn push(&self, source: &Ref, pts: u64, duration: u64, data: &[u8]) -> c_int {
        let mut flow: c_int = FLOW_OK;
        // SAFETY: a buffer of our own, filled within its size; its times are plain fields, set
        // before anything else sees it. The signal doesn't take the buffer.
        unsafe {
            let buffer = (self.gst.gst_buffer_new_allocate)(ptr::null_mut(), data.len(), ptr::null_mut());
            if buffer.is_null() {
                return -5;
            }
            (self.gst.gst_buffer_fill)(buffer, 0, data.as_ptr().cast(), data.len());
            let times = buffer.cast::<Buffer>();
            (*times).pts = pts;
            (*times).duration = duration;
            (self.object.g_signal_emit_by_name)(source.ptr(), c"push-buffer".as_ptr(), buffer, &mut flow as *mut c_int);
            (self.gst.gst_mini_object_unref)(buffer);
        }
        flow
    }

    /// Makes the buffer a probe was given silence.
    ///
    /// # Safety
    ///
    /// `info` is a probe's, with a buffer.
    pub unsafe fn silence(&self, info: &mut ProbeInfo) {
        // SAFETY: the caller's word; the buffer may be made anew, and is given back so.
        unsafe {
            info.data = (self.gst.gst_mini_object_make_writable)(info.data);
            (self.gst.gst_buffer_memset)(info.data, 0, 0, (self.gst.gst_buffer_get_size)(info.data));
        }
    }

    /// An event's type.
    ///
    /// # Safety
    ///
    /// `event` is a live event.
    pub unsafe fn event_kind(&self, event: Ptr) -> c_uint {
        // SAFETY: the caller's word.
        unsafe { (*event.cast::<Event>()).kind }
    }

    /// Sends a buffer or a list on from `pad`, which takes it.
    ///
    /// # Safety
    ///
    /// `data` is a buffer, or a list where `list`, whose reference is the caller's.
    pub unsafe fn send(&self, pad: &Ref, data: Ptr, list: bool) -> c_int {
        // SAFETY: the caller's word.
        unsafe {
            if list { (self.gst.gst_pad_push_list)(pad.ptr(), data) } else { (self.gst.gst_pad_push)(pad.ptr(), data) }
        }
    }

    /// Gives a buffer, a list or an event back.
    ///
    /// # Safety
    ///
    /// Its reference is the caller's.
    pub unsafe fn let_go(&self, data: Ptr) {
        // SAFETY: the caller's word.
        unsafe { (self.gst.gst_mini_object_unref)(data) };
    }

    /// Sends an event on from `pad`; the caller keeps its own reference.
    ///
    /// # Safety
    ///
    /// `event` is a live event.
    pub unsafe fn send_event(&self, pad: &Ref, event: Ptr) {
        // SAFETY: the caller's word; the pad takes a reference of its own.
        unsafe {
            (self.gst.gst_mini_object_ref)(event);
            (self.gst.gst_pad_push_event)(pad.ptr(), event);
        }
    }

    /// Has the pad at `pad` remember an event that never gets through it.
    ///
    /// # Safety
    ///
    /// Both are live objects of their kind.
    pub unsafe fn remember(&self, pad: Ptr, event: Ptr) {
        // SAFETY: the caller's word; the pad takes a reference of its own.
        unsafe {
            if self.event_kind(event) & STICKY != 0 {
                (self.gst.gst_pad_store_sticky_event)(pad, event);
            }
        }
    }

    /// The caps event `event` with its first structure changed by `change`.
    ///
    /// # Safety
    ///
    /// `event` is a live caps event.
    pub unsafe fn caps_with(&'static self, event: Ptr, change: impl FnOnce(Structure<'_>)) -> Option<EventRef> {
        let mut caps = ptr::null_mut();
        // SAFETY: the caller's word. The copy is ours alone, so its structure can be changed; the
        // new event holds a reference of its own.
        unsafe {
            (self.gst.gst_event_parse_caps)(event, &mut caps);
            if caps.is_null() {
                return None;
            }
            let copy = (self.gst.gst_caps_copy)(caps);
            let structure = (self.gst.gst_caps_get_structure)(copy, 0);
            if structure.is_null() {
                (self.gst.gst_mini_object_unref)(copy);
                return None;
            }
            change(Structure { gst: self, ptr: structure });
            let made = (self.gst.gst_event_new_caps)(copy);
            (self.gst.gst_mini_object_unref)(copy);
            (self.gst.gst_event_set_seqnum)(made, (self.gst.gst_event_get_seqnum)(event));
            NonNull::new(made).map(|ptr| EventRef { gst: self, ptr })
        }
    }
}

/// Caps being changed.
pub struct Structure<'a> {
    gst: &'a Gst,
    ptr: Ptr,
}

impl Structure<'_> {
    pub fn remove(&self, field: &CStr) {
        // SAFETY: a structure of ours, here and below.
        unsafe { (self.gst.gst.gst_structure_remove_field)(self.ptr, field.as_ptr()) };
    }

    pub fn text(&self, field: &CStr, text: &CStr) {
        // SAFETY: a field, its type and a value of it, which is copied; null ends the list.
        unsafe {
            (self.gst.gst.gst_structure_set)(self.ptr, field.as_ptr(), STRING, text.as_ptr(), ptr::null::<c_char>());
        }
    }

    pub fn number(&self, field: &CStr, number: c_int) {
        // SAFETY: as in `text`.
        unsafe { (self.gst.gst.gst_structure_set)(self.ptr, field.as_ptr(), INT, number, ptr::null::<c_char>()) };
    }

    pub fn yes(&self, field: &CStr) {
        // SAFETY: as in `text`.
        unsafe {
            (self.gst.gst.gst_structure_set)(self.ptr, field.as_ptr(), BOOLEAN, 1 as c_int, ptr::null::<c_char>())
        };
    }
}

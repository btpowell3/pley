//! LG's decoder told to take HEVC in two layers, which is how Dolby Vision's full enhancement
//! layer reaches it (`pley-fel` makes the layers). Its elements have a property for that, set
//! before anything is fed; and the parser before them, which would cut each picture in two where
//! its second layer starts, is gone round.

use std::ffi::{CStr, c_int, c_ulong};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::gst::{self, Gst, ProbeInfo, Ptr, Ref};

/// Which layers the decoder takes, and the word for both.
const LAYERS: &CStr = c"shvc-layer";
const BOTH: &CStr = c"el";

/// The bin that decodes Dolby Vision, the decoder it makes in itself later, and the parser
/// before them.
const BIN: &str = "GstDVBin";
const DECODER: &str = "GstLXVideoDec";
const PARSER: &str = "GstH265Parse";

/// A pipeline whose decoder takes both layers, until it is dropped.
pub struct TwoLayers {
    gst: &'static Gst,
    pipeline: Ref,
    signal: c_ulong,
}

impl TwoLayers {
    /// Switches the decoder of `pipeline`, open and not fed yet. `size` is the picture's.
    pub fn new(gst: &'static Gst, pipeline: &Ref, size: (u32, u32)) -> Result<TwoLayers, String> {
        let elements = gst.elements(pipeline);
        let only = |kind: &str| {
            let mut found = elements.iter().filter(|e| gst.type_of(e) == kind);
            match (found.next(), found.next()) {
                (Some(one), None) => Ok(one),
                (one, _) => Err(format!("{} {kind}", if one.is_some() { "more than one" } else { "no" })),
            }
        };
        let (bin, parser) = (only(BIN)?, only(PARSER)?);
        if !gst.has(bin, LAYERS, gst::STRING) {
            return Err("the decoder takes one layer".into());
        }
        let (sink, src) = match (gst.pad(parser, c"sink"), gst.pad(parser, c"src")) {
            (Some(sink), Some(src)) => (sink, src),
            _ => return Err("the parser has no pads".into()),
        };
        if gst.linked(&src).is_none_or(|next| next.ptr() != bin.ptr()) {
            return Err("the parser leads elsewhere".into());
        }
        // SAFETY: an element we hold, and a property it has.
        unsafe { gst.set_text(bin.ptr(), LAYERS, BOTH) };
        let took = gst.text_of(bin, LAYERS);
        if took.as_deref().map(str::as_bytes) != Some(BOTH.to_bytes()) {
            return Err("the decoder didn't take both layers".into());
        }
        let around = Arc::new(Around { gst, src, size, told: Default::default() });
        let mask = gst::BUFFER | gst::BUFFER_LIST | gst::EVENT_DOWNSTREAM | gst::EVENT_FLUSH;
        // SAFETY: the probe and the handler take what they are given here.
        let signal = unsafe {
            gst.watch(&sink, mask, go_round, around);
            let handler = added as unsafe extern "C" fn(Ptr, Ptr, Ptr, Ptr) as Ptr;
            gst.connect(pipeline, c"deep-element-added", handler, Arc::new(Layers(gst)))
        };
        Ok(TwoLayers { gst, pipeline: pipeline.clone(), signal })
    }
}

impl Drop for TwoLayers {
    fn drop(&mut self) {
        self.gst.disconnect(&self.pipeline, self.signal);
        // The probe goes with the pad: pictures may still be on their way to a parser that would
        // cut them in two.
    }
}

/// What the signal's handler is given.
struct Layers(&'static Gst);

/// An element came into the pipeline: the decoder is told as the bin was.
unsafe extern "C" fn added(_pipeline: Ptr, _bin: Ptr, element: Ptr, with: Ptr) {
    // SAFETY: what `TwoLayers::new` connected this with, and an element that is alive.
    unsafe {
        let gst = (*with.cast_const().cast::<Layers>()).0;
        if gst.type_name(element) == DECODER && gst.takes(element, LAYERS, gst::STRING) {
            gst.set_text(element, LAYERS, BOTH);
        }
    }
}

/// The way round the parser: what comes to its sink pad goes out of its source pad.
struct Around {
    gst: &'static Gst,
    src: Ref,
    size: (u32, u32),
    /// Which of [`FIRST`] went out. They and the pictures come one after another; only a flush
    /// comes between, from another thread, and never waits for them.
    told: [AtomicBool; 3],
}

/// What the elements after the parser hear before any picture, in this order.
const FIRST: [u32; 3] = [gst::STREAM_START, gst::CAPS, gst::SEGMENT];

impl Around {
    /// Sends the event at `event` on; the caps say what the parser would have found out.
    ///
    /// # Safety
    ///
    /// `event` is a live event.
    unsafe fn tell(&self, event: Ptr) {
        // SAFETY: the caller's word.
        unsafe {
            let kind = self.gst.event_kind(event);
            match kind {
                gst::CAPS => {
                    let Some(caps) = self.gst.caps_with(event, |s| self.name(&s)) else { return };
                    let caps = caps.into_ptr();
                    self.gst.send_event(&self.src, caps);
                    self.gst.let_go(caps);
                }
                _ => self.gst.send_event(&self.src, event),
            }
            match kind {
                gst::STREAM_START => self.told([true, false, false]),
                // The segment before it is forgotten with what was in the pipeline.
                gst::FLUSH_STOP => self.told[2].store(false, Ordering::SeqCst),
                _ => {
                    if let Some(at) = FIRST.iter().position(|first| *first == kind) {
                        self.told[at].store(true, Ordering::SeqCst);
                    }
                }
            }
        }
    }

    fn told(&self, which: [bool; 3]) {
        for (told, which) in self.told.iter().zip(which) {
            told.store(which, Ordering::SeqCst);
        }
    }

    fn name(&self, caps: &gst::Structure<'_>) {
        caps.remove(c"codec_data");
        caps.text(c"stream-format", c"byte-stream");
        caps.text(c"alignment", c"au");
        caps.yes(c"parsed");
        caps.number(c"width", self.size.0 as c_int);
        caps.number(c"height", self.size.1 as c_int);
        caps.yes(c"dolby-vision");
        caps.number(c"dolby-vision-profile", 8);
    }

    /// Before a picture: what comes first and hasn't gone out, as the parser's sink pad `from`
    /// remembers it. False when it doesn't.
    fn introduce(&self, from: &Ref) -> bool {
        for (at, kind) in FIRST.into_iter().enumerate() {
            if self.told[at].load(Ordering::SeqCst) {
                continue;
            }
            let Some(event) = self.gst.sticky(from, kind) else { return false };
            let event = event.into_ptr();
            // SAFETY: the event just taken, given back after.
            unsafe {
                self.tell(event);
                self.gst.let_go(event);
            }
        }
        true
    }
}

/// The probe on the parser's sink pad.
unsafe extern "C" fn go_round(pad: Ptr, info: *mut ProbeInfo, with: Ptr) -> c_int {
    // SAFETY: a probe's arguments: a live pad, its own info with a buffer, a list or an event,
    // and what `TwoLayers::new` set it up with.
    unsafe {
        let (info, around) = (&mut *info, &*with.cast_const().cast::<Around>());
        if info.data.is_null() {
            return gst::OK;
        }
        if info.kind & (gst::BUFFER | gst::BUFFER_LIST) != 0 {
            let data = std::mem::replace(&mut info.data, std::ptr::null_mut());
            let introduced = around.gst.hold(pad).is_some_and(|pad| around.introduce(&pad));
            let flow = if introduced {
                around.gst.send(&around.src, data, info.kind & gst::BUFFER_LIST != 0)
            } else {
                around.gst.let_go(data);
                gst::FLOW_NOT_NEGOTIATED
            };
            info.set_flow(flow);
            return gst::HANDLED;
        }
        // The pad only remembers what gets through it.
        around.gst.remember(pad, info.data);
        if around.gst.event_kind(info.data) == gst::SEGMENT {
            // The two before it may have come before the probe: they go out first.
            around.told[2].store(false, Ordering::SeqCst);
            if let Some(pad) = around.gst.hold(pad) {
                around.introduce(&pad);
            }
        } else {
            around.tell(info.data);
        }
        gst::DROP
    }
}

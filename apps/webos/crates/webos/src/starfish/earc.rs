//! TrueHD sent to a receiver as it is, over eARC. LG's pipeline knows no TrueHD, so its sound goes
//! another way: a small pipeline of our own into LG's audio sink, given IEC 61937's bursts
//! (`pley-stream`) as eight channels of PCM at 192 kHz. It runs by the clock and the times of the
//! pipeline that shows the picture. LG's converter is told to leave the samples as they are, and
//! the TV's audio service that they are TrueHD, before the first of them goes through.
//!
//! Bursts taken for PCM are a loud noise. So none goes out before the TV says that it sends them
//! on as they are, and silence takes their place whenever it stops saying so.

use std::ffi::{CString, c_int, c_ulong};
use std::path::{Component, Path};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use pley_stream::Packer;
use serde_json::{Value, json};

use super::gst::{self, Gst, ProbeInfo, Ptr, Ref, Segment};
use super::player::Unit;
use super::sys::Fed;
use crate::luna::{Luna, Subscription};

/// Half a second of bursts, held before the sink.
const MOST_BYTES: u64 = 1_536_000;
/// The mixer's port the sound goes in by, and what its service calls it.
const PORT: u32 = 4;
/// How long the audio service may take to answer.
const ANSWER: Duration = Duration::from_secs(2);
/// How long the TV has to say that it passes the sound on before any goes out: right after a start
/// or a pause it may still say what was before.
const SURE: Duration = Duration::from_millis(300);
/// How long the TV may go without passing the sound on before it is given up.
const COMING_ROUND: Duration = Duration::from_secs(4);
/// How long the sound has to come up in the pipeline once the picture plays.
const COMING_UP: Duration = Duration::from_secs(5);

/// The kernel's list of the audio driver's parts, and the driver.
const INSTANCES: &str = "/proc/aaudio/instances";
const DRIVER: &str = "/dev/lg/audio_uimc";

/// Where the TV's sound goes when a receiver gets it.
pub const RECEIVER: &str = "external_arc";
/// The same for an LG soundbar that shares the TV's sound modes. The TV's settings call it [`RECEIVER`].
const RECEIVER_IN_SYNC: &str = "external_arc_sound_mode_sync";

/// The driver's number for MAT sent over eARC as it is given.
const MAT: i32 = 6;

/// The app's name on the bus for the audio service, which goes down when a client without one
/// registers a pipeline. `com.webos.avconnector.*` is what an installed app may take.
fn client() -> Option<&'static Luna> {
    static CLIENT: OnceLock<Option<Luna>> = OnceLock::new();
    CLIENT.get_or_init(|| Luna::start_only_as(&format!("com.webos.avconnector.pley-{}-1", std::process::id()))).as_ref()
}

/// The sound's pipeline, until it is dropped.
pub struct Receiver {
    gst: &'static Gst,
    /// LG's, which shows the picture, and the pad its picture goes into last.
    picture: Ref,
    shown: Ref,
    ours: Ref,
    source: Ref,
    /// The audio sink's pad, and the probe on it.
    going_in: (Ref, c_ulong),
    way: Arc<Way>,
    /// Hears where the TV's sound goes.
    _output: Option<Subscription>,
    packer: Packer,
    /// Bursts made and not taken yet.
    held: Vec<(u64, u64, Vec<u8>)>,
    /// Where the picture's times lie; none after a jump, until the picture is there.
    segment: Option<(u32, Segment)>,
    left: Option<u32>,
    /// The base time both run by, while it plays.
    running: Option<u64>,
    beside: Beside,
}

impl Receiver {
    /// Makes the sound's pipeline beside `picture`, open and not fed yet.
    pub fn new(gst: &'static Gst, picture: &Ref) -> Result<Receiver, String> {
        let shown = gst
            .elements(picture)
            .into_iter()
            .find(|e| {
                let class = gst.class_of(e);
                class.contains("Sink") && class.contains("Video")
            })
            .and_then(|sink| gst.pad(&sink, c"sink"))
            .ok_or("the picture's sink wasn't found")?;
        let before = converters(Path::new(INSTANCES));
        let ours = gst.launch(&description())?;
        let (source, sink) = match (gst.named(&ours, c"source"), gst.named(&ours, c"sink")) {
            (Some(source), Some(sink)) => (source, sink),
            _ => return Err("the sound's pipeline lacks its ends".into()),
        };
        // Other makers' sinks have numbers under the same names.
        if !gst.has(&sink, c"pcm-bypass", gst::BOOLEAN) || !gst.has(&sink, c"pcm-multi-ch", gst::BOOLEAN) {
            return Err("this TV's audio sink takes no bursts".into());
        }
        let way = Arc::new(Way {
            gst,
            sink: sink.clone(),
            before,
            id: random_id(),
            buffers: AtomicU32::new(0),
            joined: AtomicBool::new(false),
            guard: Mutex::new(Guard::default()),
            failed: Mutex::new(None),
        });
        let pad = gst.pad(&sink, c"sink").ok_or("the audio sink has no pad")?;
        // SAFETY: the probe takes what it is given here.
        let probe = unsafe { gst.watch(&pad, gst::BUFFER, going_in, way.clone()) };
        let hears = Arc::downgrade(&way);
        let output = client().map(|luna| {
            luna.subscribe(&uri("getSoundOutput"), &json!({}), ANSWER, move |answer| {
                // The first answer may only say that more will come.
                if let (Ok(answer), Some(way)) = (answer, hears.upgrade())
                    && answer.get("soundOutput").is_some()
                    && !to_receiver(&answer)
                {
                    way.fail("the sound goes elsewhere than to the receiver".into());
                }
            })
        });
        let this = Receiver {
            gst,
            picture: picture.clone(),
            shown,
            ours,
            source,
            going_in: (pad, probe),
            way,
            _output: output,
            packer: Packer::new(),
            held: Vec::new(),
            segment: None,
            left: None,
            running: None,
            beside: Beside::default(),
        };
        if !gst.set_state(&this.ours, gst::PAUSED) {
            return Err("the sound's pipeline doesn't open".into());
        }
        Ok(this)
    }

    /// Whether sound is in the sink and connected: the picture can start with it.
    pub fn ready(&self) -> bool {
        self.way.joined.load(Ordering::SeqCst)
    }

    /// Takes a unit of the track, or says that it has enough for now.
    pub fn feed(&mut self, unit: &Unit) -> Fed {
        if !self.give() {
            return Fed::Full;
        }
        let held = &mut self.held;
        self.packer.push(unit.pts, &unit.data, |burst| {
            held.push((
                u64::try_from(burst.pts_ns).unwrap_or(0),
                burst.duration_ns.unsigned_abs(),
                burst.data.to_vec(),
            ));
        });
        if self.packer.format().is_some_and(|f| f.link_rate() != 192_000) {
            // The link would run at another rate, which no TV was seen to do.
            return Fed::Refused;
        }
        self.give();
        Fed::Taken
    }

    /// Hands over what is held, as far as there is room; true when nothing is left.
    fn give(&mut self) -> bool {
        if self.held.is_empty() {
            return true;
        }
        let Some((_, segment)) = self.placed() else { return false };
        let mut given = 0;
        for (pts, duration, data) in &self.held {
            if self.gst.number_of(&self.source, c"current-level-bytes") >= MOST_BYTES {
                break;
            }
            // Outside what the picture's pipeline plays: a burst from before the start.
            if let Some(at) = self.gst.running_time(&segment, *pts) {
                self.gst.push(&self.source, at, *duration, data);
            }
            given += 1;
        }
        self.held.drain(..given);
        self.held.is_empty()
    }

    /// Where the picture's times lie on its clock: known once a picture came to its end.
    fn placed(&mut self) -> Option<(u32, Segment)> {
        if self.segment.is_none() {
            let event = self.gst.sticky(&self.shown, gst::SEGMENT)?;
            let number = event.seqnum();
            if self.left != Some(number) {
                (self.segment, self.left) = (Some((number, event.segment())), None);
            }
        }
        self.segment
    }

    /// After two jumps in a row the times found first may be those of the one before: what was
    /// placed by them goes, once the picture has others.
    fn place_again(&mut self) {
        let Some((number, before)) = self.segment else { return };
        let Some(event) = self.gst.sticky(&self.shown, gst::SEGMENT).filter(|e| e.seqnum() != number) else { return };
        let segment = event.segment();
        if !segment.places_as(&before) {
            self.pause();
            self.gst.flush(&self.source);
        }
        self.segment = Some((event.seqnum(), segment));
    }

    /// The picture's pipeline pauses: the sound does at once.
    pub fn pause(&mut self) {
        (self.running, self.beside.from) = (None, None);
        self.gst.set_state(&self.ours, gst::PAUSED);
    }

    /// The picture's pipeline is about to jump.
    pub fn jump(&mut self) {
        self.pause();
        self.gst.flush(&self.source);
        self.packer.reset();
        self.held.clear();
        // The one it has now is still there for a while after.
        self.left = self.gst.sticky(&self.shown, gst::SEGMENT).map(|event| event.seqnum());
        self.segment = None;
    }

    /// The track has no more.
    pub fn end(&mut self) {
        let held = &mut self.held;
        self.packer.finish(|burst| {
            held.push((
                u64::try_from(burst.pts_ns).unwrap_or(0),
                burst.duration_ns.unsigned_abs(),
                burst.data.to_vec(),
            ));
        });
    }

    /// Keeps the sound with the picture; says why when it can't be heard.
    pub fn tend(&mut self) -> Result<(), String> {
        if let Some(why) = self.way.failed.lock().unwrap_or_else(PoisonError::into_inner).clone() {
            return Err(why);
        }
        self.place_again();
        self.give();
        let plays = self.gst.state(&self.picture) == Some(gst::PLAYING);
        let base = self.gst.base_time(&self.picture);
        if self.running.is_some_and(|by| !plays || by != base) {
            self.pause();
        }
        if plays
            && self.running.is_none()
            && self.placed().is_some()
            && self.gst.run_as(&self.ours, &self.picture, base)
        {
            if !self.gst.set_state(&self.ours, gst::PLAYING) {
                return Err("the sound doesn't play".into());
            }
            (self.running, self.beside.from) = (Some(base), Some(self.way.buffers.load(Ordering::SeqCst)));
        }
        let more = !self.held.is_empty() || self.gst.number_of(&self.source, c"current-level-bytes") > 0;
        let buffers = self.way.buffers.load(Ordering::SeqCst);
        if self.beside.stands_still(plays, buffers, more, Instant::now()) {
            return Err("the sound stands still in the TV".into());
        }
        Ok(())
    }
}

impl Drop for Receiver {
    fn drop(&mut self) {
        self.gst.stop(&self.ours);
        // It holds the sink, which holds it.
        self.gst.unwatch(&self.going_in.0, self.going_in.1);
        self.way.leave();
    }
}

/// Whether the sound comes up beside a picture that plays, each time it starts to run.
#[derive(Default)]
struct Beside {
    /// The buffers that had reached the sink as it started to run; none while it doesn't.
    from: Option<u32>,
    /// It has come up before.
    came_up: bool,
    /// Since when the picture plays without it.
    alone: Option<Instant>,
}

impl Beside {
    /// `plays`: the picture does. `buffers` reached the sink so far, and there may be `more` for it.
    fn stands_still(&mut self, plays: bool, buffers: u32, more: bool, now: Instant) -> bool {
        let up = self.from.is_some_and(|from| buffers.wrapping_sub(from) >= 3);
        self.came_up |= up;
        // One that played has nothing left near the track's end.
        if !plays || up || self.came_up && !more {
            self.alone = None;
            return false;
        }
        now.duration_since(*self.alone.get_or_insert(now)) > COMING_UP
    }
}

/// The pipeline, as `gst-launch` has it. The bursts are said to be what LG's own modules say of
/// theirs: a coded stream at four times its clock.
fn description() -> CString {
    let caps = "audio/x-raw,format=(string)S16LE,layout=(string)interleaved,rate=(int)192000,channels=(int)8,\
                channel-mask=(bitmask)0xc3f,acmod=(uint)0,es=(boolean)true,codec-str=(string)mat,\
                clock-x4=(boolean)true,data-rate=(int)192000,data-channels=(int)8,data-bps=(int)16";
    let text = format!(
        "appsrc name=source format=time max-bytes={MOST_BYTES} caps=\"{caps}\" ! \
         audiosink name=sink mixer=true index={PORT} lipsync=true pcm-multi-ch=true"
    );
    CString::new(text).unwrap_or_default()
}

/// What the probe on the sink has to do with the first buffers.
struct Way {
    gst: &'static Gst,
    sink: Ref,
    /// The converters there were before this pipeline.
    before: Vec<u32>,
    /// The audio service's name for this pipeline.
    id: String,
    buffers: AtomicU32,
    joined: AtomicBool,
    guard: Mutex<Guard>,
    failed: Mutex<Option<String>>,
}

/// Judges by what the TV says it sends whether bursts may go out.
#[derive(Default)]
struct Guard {
    /// Since when it sends the sound on as it is.
    ours: Option<Instant>,
    /// Since when it sends something else, or mixes other sound in.
    other: Option<Instant>,
    /// When it was asked last, and what it said.
    last: Option<(Instant, [i32; 5])>,
}

#[derive(Debug, PartialEq, Eq)]
enum Verdict {
    Out,
    Silence,
    /// The sound can't go this way.
    Never(&'static str),
}

impl Guard {
    /// `output` as [`output`] reads it, for the buffer going in at `now`.
    fn judge(&mut self, output: Option<[i32; 5]>, now: Instant) -> Verdict {
        let Some(said) = output else {
            return Verdict::Never("the TV doesn't say what it sends to the receiver");
        };
        let last = self.last.replace((now, said));
        if last.is_none_or(|(_, before)| before != said) {
            crate::log::line(&format!("starfish: eARC sends {said:?}"));
        }
        // Paused in between: what was so long ago says nothing.
        if last.is_some_and(|(at, _)| now.duration_since(at) > Duration::from_millis(500)) {
            (self.ours, self.other) = (None, None);
        }
        let [_, codec, _, _, mixed] = said;
        if codec == MAT && mixed == 0 {
            self.other = None;
            let sure = now.duration_since(*self.ours.get_or_insert(now)) >= SURE;
            return if sure { Verdict::Out } else { Verdict::Silence };
        }
        self.ours = None;
        if now.duration_since(*self.other.get_or_insert(now)) > COMING_ROUND {
            Verdict::Never("the TV doesn't pass the sound on as it is")
        } else {
            Verdict::Silence
        }
    }
}

impl Way {
    /// The sound can't go this way: silence from here on, until [`Receiver::tend`] says so.
    fn fail(&self, why: String) {
        self.failed.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert(why);
    }

    /// Before the first buffer goes in: the converter leaves the samples as they are, and the
    /// audio service connects the pipeline as TrueHD.
    fn join(&self) -> Result<(), String> {
        let luna = client().ok_or("no way to the audio service")?;
        let output = luna.call(&uri("getSoundOutput"), &json!({}), ANSWER).wait();
        if !to_receiver(&output.map_err(|e| format!("getSoundOutput: {e}"))?) {
            return Err("the sound doesn't go to a receiver".into());
        }
        self.gst.set_bool(&self.sink, c"pcm-multi-ch", false);
        let converter = converters(Path::new(INSTANCES))
            .into_iter()
            .rfind(|uid| !self.before.contains(uid))
            .ok_or("no converter for the sound")?;
        set_converter(converter)?;
        for (method, payload) in joining(&self.id) {
            luna.call(&uri(method), &payload, ANSWER).wait().map_err(|e| format!("{method}: {e}"))?;
        }
        Ok(())
    }

    fn leave(&self) {
        // Nothing was said of the pipeline before its first buffer.
        if self.buffers.load(Ordering::SeqCst) == 0 {
            return;
        }
        if let Some(luna) = client() {
            for (method, payload) in leaving(&self.id) {
                luna.call_with(&uri(method), &payload, ANSWER, |_| ());
            }
        }
    }
}

/// The probe on the audio sink's pad.
unsafe extern "C" fn going_in(_pad: Ptr, info: *mut ProbeInfo, with: Ptr) -> c_int {
    // SAFETY: a probe's arguments: its own info with a buffer, and what `Receiver::new` set it up
    // with.
    unsafe {
        let (info, way) = (&mut *info, &*with.cast_const().cast::<Way>());
        if info.data.is_null() {
            return gst::OK;
        }
        match way.buffers.fetch_add(1, Ordering::SeqCst) {
            0 => match way.join() {
                Ok(()) => way.joined.store(true, Ordering::SeqCst),
                Err(why) => way.fail(why),
            },
            1 => way.gst.set_bool(&way.sink, c"pcm-multi-ch", true),
            _ => {}
        }
        let mut failed = way.failed.lock().unwrap_or_else(PoisonError::into_inner);
        let verdict = match *failed {
            Some(_) => Verdict::Silence,
            None => way.guard.lock().unwrap_or_else(PoisonError::into_inner).judge(output(), Instant::now()),
        };
        if let Verdict::Never(why) = verdict {
            *failed = Some(why.into());
        }
        if verdict != Verdict::Out {
            way.gst.silence(info);
        }
        gst::OK
    }
}

fn uri(method: &str) -> String {
    format!("luna://com.webos.service.audio/{method}")
}

/// Whether `getSoundOutput` says that the TV's sound goes to a receiver alone.
fn to_receiver(answer: &Value) -> bool {
    matches!(answer.get("soundOutput").and_then(Value::as_str), Some(RECEIVER | RECEIVER_IN_SYNC))
}

/// What the audio service is told before the first buffer, in this order.
fn joining(id: &str) -> [(&'static str, Value); 3] {
    [
        ("UMI/register", json!({ "pipelineId": id, "streamType": "umimedia" })),
        (
            "tv/setQualityAttribute",
            json!({
                "categoryType": "audioInputInfo",
                "requestType": "setAudioInputInfo",
                "pipelineInfo": {
                    "pipelineId": id,
                    "streamType": "umimedia",
                    "resource": format!("AMIXER{PORT}"),
                    "sourceType": "MEDIA",
                    "sourceAttribute": "MEDIA",
                    "contentType": "movie",
                    "pipelinetype": "audiovideo",
                },
                "categoryInfo": { "codec": "truehd", "channel": "8", "immersive": "atmos" },
            }),
        ),
        (
            "UMI/connect",
            json!({
                "pipelineId": id,
                "streamType": "umimedia",
                "source": "AMIXER",
                "sourcePort": PORT,
                "sink": "MAIN",
                "pipelineAttribute": attribute(),
                "activate": true,
            }),
        ),
    ]
}

/// And once the pipeline is gone.
fn leaving(id: &str) -> [(&'static str, Value); 2] {
    [
        (
            "UMI/disconnect",
            json!({
                "pipelineId": id,
                "streamType": "umimedia",
                "source": "AMIXER",
                "sourcePort": PORT,
                "sink": "MAIN",
            }),
        ),
        ("UMI/unregister", json!({ "pipelineId": id, "streamType": "umimedia", "pipelineAttribute": attribute() })),
    ]
}

fn attribute() -> Value {
    json!({ "sourceType": "MEDIA", "sourceAttribute": "MEDIA", "playFormatType": "media" })
}

/// A name for a pipeline that no other has: LG's own are as long.
fn random_id() -> String {
    use std::hash::{BuildHasher, RandomState};
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let word = |n: u64| RandomState::new().hash_one((n, std::process::id(), COUNT.fetch_add(1, Ordering::Relaxed)));
    let mut id = format!("{:016x}{:016x}", word(0), word(1));
    id.truncate(31);
    id
}

/// The driver's PCM converters, by number. Only the names and where they point are read: some of
/// the driver's files stop the TV when they are.
fn converters(folder: &Path) -> Vec<u32> {
    let Ok(entries) = std::fs::read_dir(folder) else { return Vec::new() };
    let mut found: Vec<u32> = entries
        .flatten()
        .filter(|entry| {
            std::fs::read_link(entry.path())
                .is_ok_and(|to| to.components().any(|c| matches!(c, Component::Normal(name) if name == "srcbin")))
        })
        .filter_map(|entry| u32::from_str_radix(entry.file_name().to_str()?.trim_start_matches("0x"), 16).ok())
        .collect();
    found.sort_unstable();
    found
}

/// The message that has a converter pass eight channels of 16 bits at 192 kHz through as they are.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn unchanged(converter: u32) -> [u32; 16] {
    const SET_ALL_FORMATS: u32 = 0x5002_0020;
    const COMMAND: u32 = 1;
    const FORMATS: u32 = 32;
    let (rate, channels, bits) = (192_000, 8, 16);
    let mut message = [0; 16];
    (message[0], message[3], message[5], message[7]) = (SET_ALL_FORMATS, COMMAND, converter, FORMATS);
    message[8..11].copy_from_slice(&[rate, channels, bits]);
    message[13..16].copy_from_slice(&[rate, channels, bits]);
    message
}

/// A request to the audio driver.
#[repr(C)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
struct Request {
    timeout: i32,
    length: u32,
    /// The message's address.
    message: u64,
}

#[cfg(target_os = "linux")]
fn set_converter(converter: u32) -> Result<(), String> {
    use std::os::fd::AsRawFd;
    /// `_IOW('M', 2, Request)`.
    const SEND: u32 = 0x4010_4d02;
    let driver = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(DRIVER)
        .map_err(|e| format!("the audio driver: {e}"))?;
    let message = unchanged(converter);
    let mut request = Request { timeout: 0, length: 32, message: message.as_ptr() as usize as u64 };
    // SAFETY: the driver's request of that size, with the address of a message that lasts for the
    // call.
    let done = unsafe { libc::ioctl(driver.as_raw_fd(), SEND as _, &mut request) };
    if done < 0 {
        return Err(format!("the audio driver: {}", std::io::Error::last_os_error()));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn set_converter(_converter: u32) -> Result<(), String> {
    Err(format!("no {DRIVER} here"))
}

/// What the TV sends over eARC: something of its own, the codec, its channels, something else and
/// whether other sound is mixed in. Only ever read: writing it stopped a TV. None where it isn't
/// said.
#[cfg(all(target_os = "linux", target_arch = "arm"))]
fn output() -> Option<[i32; 5]> {
    use std::os::fd::AsRawFd;
    const CARD: &str = "/dev/snd/controlC0";
    const NAME: &[u8] = b"Sndout EARC Outputtype";
    /// `SNDRV_CTL_IOCTL_ELEM_READ` with the 712 bytes of 32-bit ARM's `snd_ctl_elem_value`.
    const READ: u32 = 0xc2c8_5512;
    const MIXER: u32 = 2;
    #[repr(C, align(8))]
    struct Element([u8; 712]);
    let card = std::fs::File::open(CARD).ok()?;
    let mut element = Element([0; 712]);
    element.0[4..8].copy_from_slice(&MIXER.to_ne_bytes());
    element.0[16..16 + NAME.len()].copy_from_slice(NAME);
    // SAFETY: the structure the kernel fills in, of the size the request names.
    if unsafe { libc::ioctl(card.as_raw_fd(), READ as _, &mut element) } < 0 {
        return None;
    }
    let (values, _) = element.0[72..92].as_chunks::<4>();
    let mut said = [0; 5];
    for (said, value) in said.iter_mut().zip(values) {
        *said = i32::from_ne_bytes(*value);
    }
    Some(said)
}

#[cfg(not(all(target_os = "linux", target_arch = "arm")))]
fn output() -> Option<[i32; 5]> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_converter_is_told_to_change_nothing() {
        let message = unchanged(0x1234);
        assert_eq!(message[..8], [0x5002_0020, 0, 0, 1, 0, 0x1234, 0, 32]);
        assert_eq!(message[8..], [192_000, 8, 16, 0, 0, 192_000, 8, 16]);
        assert_eq!(size_of::<Request>(), 16);
    }

    #[test]
    fn the_audio_service_hears_of_one_pipeline_from_start_to_end() {
        let id = random_id();
        assert!(id.len() == 31 && id.bytes().all(|b| b.is_ascii_hexdigit()) && id != random_id());
        let calls: Vec<_> = joining(&id).into_iter().chain(leaving(&id)).collect();
        let methods: Vec<_> = calls.iter().map(|c| c.0).collect();
        let order = ["UMI/register", "tv/setQualityAttribute", "UMI/connect", "UMI/disconnect", "UMI/unregister"];
        assert_eq!(methods, order);
        for (method, payload) in &calls {
            let named = payload.get("pipelineInfo").unwrap_or(payload);
            assert_eq!(named["pipelineId"], json!(id), "{method}");
        }
        assert_eq!(calls[1].1["categoryInfo"], json!({ "codec": "truehd", "channel": "8", "immersive": "atmos" }));
        assert_eq!(calls[2].1["sourcePort"], 4);
    }

    #[test]
    fn nothing_goes_out_that_the_tv_would_make_noise_of() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let (ours, mixed) = ([2, MAT, 0, 0, 0], [2, MAT, 0, 0, 1]);
        let mut guard = Guard::default();
        // When the first burst goes out from `from` on, the TV saying `ours` each 20 ms.
        let out = |guard: &mut Guard, from: u64| {
            (from..from + 1000).step_by(20).find(|ms| guard.judge(Some(ours), at(*ms)) == Verdict::Out)
        };
        // What it says first may be of the film before.
        assert_eq!(out(&mut guard, 0), Some(300));
        // A sound of the TV's own comes in, for a moment.
        assert_eq!(guard.judge(Some(mixed), at(400)), Verdict::Silence);
        assert_eq!(out(&mut guard, 420), Some(720));
        assert_eq!(guard.judge(Some(ours), at(740)), Verdict::Out);
        // Paused, and played on.
        assert_eq!(out(&mut guard, 60_000), Some(60_300));
        // MAT the TV makes of what it takes for PCM (Digital Sound Output on Auto), and PCM.
        for output in [[2, 7, 0, 0, 1], [2, 7, 0, 0, 0], [2, 1, 8, 0, 0]] {
            let mut guard = Guard::default();
            let mut judged = (0..4_100).step_by(20).map(|ms| guard.judge(Some(output), at(ms)));
            assert!(judged.by_ref().take(200).all(|verdict| verdict == Verdict::Silence), "{output:?}");
            assert!(matches!(judged.last(), Some(Verdict::Never(_))), "{output:?}");
        }
        // A TV that doesn't say isn't tried.
        assert!(matches!(Guard::default().judge(None, start), Verdict::Never(_)));
        // What was before a pause doesn't count.
        let mut guard = Guard::default();
        guard.judge(Some(mixed), at(0));
        assert_eq!(guard.judge(Some(mixed), at(60_000)), Verdict::Silence);
    }

    #[test]
    fn sound_that_stands_still_is_noticed_at_every_start() {
        let start = Instant::now();
        let at = |s: u64| start + Duration::from_secs(s);
        let mut beside = Beside::default();
        // It never runs, or takes nothing: with nothing to give it either.
        assert!(!beside.stands_still(true, 1, false, at(0)));
        beside.from = Some(1);
        assert!(!beside.stands_still(true, 2, false, at(5)));
        assert!(beside.stands_still(true, 2, false, at(6)));
        // It comes up, and stays up.
        assert!(!beside.stands_still(true, 4, true, at(7)));
        assert!(!beside.stands_still(true, 4, true, at(600)));
        // A jump: the picture is back, the sound isn't, whatever it took before.
        beside.from = None;
        assert!(!beside.stands_still(false, 5000, true, at(601)));
        beside.from = Some(5001);
        assert!(!beside.stands_still(true, 5002, true, at(602)));
        assert!(beside.stands_still(true, 5002, true, at(608)));
        // Close to the end there may be no three left.
        assert!(!beside.stands_still(true, 5002, false, at(609)));
        assert!(!beside.stands_still(true, 5002, false, at(700)));
    }

    #[test]
    fn sound_goes_out_to_a_receiver_alone() {
        for output in ["external_arc", "external_arc_sound_mode_sync"] {
            assert!(to_receiver(&json!({ "returnValue": true, "soundOutput": output })), "{output}");
        }
        for output in ["tv_speaker", "tv_speaker_external_arc", "external_arc_sound_alive", ""] {
            assert!(!to_receiver(&json!({ "soundOutput": output })), "{output}");
        }
        assert!(!to_receiver(&json!({ "returnValue": true })));
    }

    #[test]
    fn the_pipeline_is_described_in_one_line() {
        let text = description().into_string().unwrap();
        assert!(text.contains("codec-str=(string)mat") && text.contains("index=4") && !text.contains('\n'));
        assert!(!text.contains("  "), "{text}");
    }

    #[cfg(unix)]
    #[test]
    fn converters_are_known_by_where_their_links_point() {
        let folder = pley_core::device::scratch_dir("aaudio");
        std::fs::create_dir_all(&folder).unwrap();
        let link = |name: &str, to: &str| std::os::unix::fs::symlink(to, folder.join(name)).unwrap();
        link("2b", "../processors/processor_40/srcbin/3");
        link("1a", "../processors/processor_40/srcbin/2");
        link("1b", "../processors/processor_40/appsink/2");
        link("name", "../processors/processor_40/srcbin/9");
        assert_eq!(converters(&folder), [0x1a, 0x2b]);
        assert!(converters(&folder.join("none")).is_empty());
    }
}

// SPDX-License-Identifier: AGPL-3.0-only
//! HLS transcode jobs.
//!
//! A job owns a fixed segment layout (its VOD playlist never changes) and at
//! most one ffmpeg process producing a window of segments. Segment requests
//! are served from disk (or memory, see [`crate::memory`]) when ready;
//! otherwise the running process is awaited when it is about to produce the
//! segment, or a new process is started right at the requested segment
//! (seeking). Idle processes are stopped, idle jobs expire, and segments far
//! behind the playhead are pruned.

use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime};

use parking_lot::Mutex;
use pley_transcoder_api::{
    EncoderInfo, JobCreated, JobRequest, JobState, JobStatus, Limits, Load, MediaInfo, MediaStream, ProcessStatus,
    SegmentFormat, TonemapQuality, VideoCodec, VideoMode,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::ChildStdout;
use tokio::sync::{Notify, oneshot, watch};

use crate::adaptive;
use crate::background::{self, Background, Starting, Transcoding};
use crate::cpuload::CpuMeter;
use crate::error::{ApiError, ApiResult};
use crate::extract::Extractor;
use crate::ffmpeg::Ffmpeg;
use crate::fmp4::{self, BoxReader, Fragment, Init};
use crate::hls;
use crate::keyframes::KeyframeStore;
use crate::memory::{self, Lease, MemoryStore};
use crate::metrics::Metrics;
use crate::plan::{
    ArgsContext, Burn, MAX_DURATION_MS, PROCESS_WINDOW, Pipeline, Plan, READRATE, READRATE_BURST_MS, READRATE_CATCHUP,
};
use crate::probe::Prober;
use crate::share::{self, Lessons, Share};
use crate::tsedit::{self, Edited, Edits};
use crate::util::now_ms;

/// Wait for the running process instead of restarting when the requested
/// segment is at most this far ahead of it (3 segments of 4 s, 6 of 2 s).
const LOOKAHEAD: Duration = Duration::from_secs(12);
const SEGMENT_WAIT: Duration = Duration::from_secs(45);
/// Stop ffmpeg when nobody requested anything for this long (paused player).
const PROCESS_IDLE_MS: i64 = 60_000;
/// Forget jobs nobody touched for this long.
const JOB_EXPIRE_MS: i64 = 20 * 60_000;
/// Segments on disk kept behind the most recently requested one: this long
/// of them (90 segments of 4 s, 180 of 2 s). In memory, less
/// ([`memory::KEEP_BEHIND`]).
const KEEP_BEHIND: Duration = Duration::from_secs(6 * 60);
/// Give up on a segment after this many failed process starts at it.
const MAX_FAILURES: u32 = 2;
/// A process younger than this is not killed for a far-away request while
/// another request is waiting for it (prevents two requests from restarting
/// each other forever).
const PREEMPT_GRACE: Duration = Duration::from_secs(3);
/// What stopping a process costs, until one was stopped (FFmpeg takes
/// 0.1-0.3 s to exit, tone mapping on Vulkan the longest).
const STOP_COST: Duration = Duration::from_millis(300);
/// Segments deleted per lock acquisition when pruning.
const PRUNE_BATCH: usize = 32;
/// Jobs whose hardware encoder failed before the capability cache is
/// deleted, so that the next start tests the encoders again: a driver
/// update or a GPU gone leaves the cache saying they work.
const HARDWARE_FAILURES: u32 = 3;
/// A process starts (and background work waits, see [`crate::background`])
/// until it has made this many segments: what players buffer before they
/// play.
const STARTED_AFTER: u32 = 3;
/// Throttling: a process this far ahead of the last segment the player
/// asked for is paused (suspended), until it is less than [`RESUME_AHEAD`]
/// ahead. Players buffer ahead of what they show, so that is a few minutes
/// ahead of the picture. What is made beyond goes to waste when the player
/// stops or seeks, and takes the processor from other playbacks meanwhile.
const PAUSE_AHEAD: Duration = Duration::from_secs(90);
/// The lowest video bitrate a player may ask a job for as it plays (kbps).
pub const MIN_BITRATE_KBPS: u32 = 1_000;
/// Segments past the one its player asked for last that a new bitrate
/// leaves as they are: the next is likely being fetched already.
const REBITRATE_KEEP: u32 = 2;
const RESUME_AHEAD: Duration = Duration::from_secs(60);
/// How often a process paused for another player's start ([`Job::yields`])
/// looks again: that start may end, and its own player come closer.
const YIELD_LOOK: Duration = Duration::from_millis(250);

/// Concurrency budget shared by all jobs.
pub struct Slots {
    used: Mutex<(u32, u32)>,
    max: u32,
    max_hw: u32,
    /// Background work, held while a slot is taken: transcodes come first.
    background: Arc<Background>,
}

impl Slots {
    pub fn new(limits: &Limits, background: Arc<Background>) -> Self {
        Self { used: Mutex::new((0, 0)), max: limits.max_jobs.max(1), max_hw: limits.max_hw_jobs, background }
    }

    /// A process slot, with a hardware session when `want_hw` and one is
    /// free; `None` when every slot is taken.
    pub(crate) fn take(self: &Arc<Self>, want_hw: bool) -> Option<Slot> {
        let hw = self.acquire(want_hw)?;
        Some(Slot { slots: self.clone(), hw, _transcoding: self.background.transcode() })
    }

    /// Reserve a process slot. Returns whether a hardware session was granted,
    /// or `None` when every slot is taken.
    fn acquire(&self, want_hw: bool) -> Option<bool> {
        let mut used = self.used.lock();
        if used.0 >= self.max {
            return None;
        }
        used.0 += 1;
        let hw = want_hw && used.1 < self.max_hw;
        if hw {
            used.1 += 1;
        }
        Some(hw)
    }

    fn release(&self, hw: bool) {
        let mut used = self.used.lock();
        used.0 = used.0.saturating_sub(1);
        if hw {
            used.1 = used.1.saturating_sub(1);
        }
    }

    pub fn counts(&self) -> (u32, u32) {
        *self.used.lock()
    }
}

/// A transcode slot, given back however the process (or conversion)
/// holding it ends.
pub(crate) struct Slot {
    slots: Arc<Slots>,
    /// Whether it holds a hardware encoder session.
    pub hw: bool,
    _transcoding: Transcoding,
}

impl Drop for Slot {
    fn drop(&mut self) {
        self.slots.release(self.hw);
    }
}

pub struct JobManager {
    ff: Arc<Ffmpeg>,
    prober: Arc<Prober>,
    keyframes: Arc<KeyframeStore>,
    extractor: Arc<Extractor>,
    metrics: Arc<Metrics>,
    jobs_dir: PathBuf,
    /// libplacebo's shader cache (see [`crate::plan::shader_cache_option`]).
    shader_cache: Option<PathBuf>,
    /// The capability cache, deleted after [`HARDWARE_FAILURES`] jobs whose
    /// hardware encoder failed.
    capabilities: Option<PathBuf>,
    hardware_failures: AtomicU32,
    pub limits: Limits,
    pub slots: Arc<Slots>,
    /// Background work, held while jobs start.
    pub background: Arc<Background>,
    jobs: Mutex<HashMap<String, Arc<Job>>>,
    /// The folder in RAM that jobs asking for it keep their segments in
    /// ([`crate::memory`]), when this system has one.
    memory: OnceLock<Arc<MemoryStore>>,
    /// Set on shutdown: no new jobs are accepted.
    closed: AtomicBool,
    /// Job creations begun so far, and when the last began: reading ahead
    /// (`prefetch.rs`) keeps out of a starting playback's way.
    creations: AtomicU64,
    last_creation: Mutex<Option<Instant>>,
    /// How busy the CPU is, and with whose work.
    cpu: Arc<CpuMeter>,
    /// Memory the transcoder can still take, in bytes, looked at with the
    /// CPU ([`memory::available`]); `u64::MAX` where unknown.
    memory_available: AtomicU64,
    /// What jobs falling behind their players taught (see [`crate::share`]).
    lessons: Mutex<Lessons>,
    /// Since when the jobs tone mapping on the GPU have been the same:
    /// until their speeds are measured beside each other, nothing is
    /// learned from them.
    tonemapping_settled: Mutex<share::Settled>,
    /// The videos ([`pley_transcoder_api::decode_key`]) FFmpeg's own
    /// hardware decoder failed on, of jobs Quick Sync could decode in its
    /// place ([`Plan::quick_sync_would_decode`]): the next ones start there.
    /// OpenCL takes none of them, which needs that decoder's frames
    /// ([`Plan::opencl_could_tonemap`]). Each for [`LATCH_HOLDS`] after it
    /// last failed: a driver reset is no reason to give the decoder up for
    /// good.
    decode_failed: Mutex<HashMap<String, Instant>>,
    /// The playbacks ([`playback_id`]) whose process tone mapping on OpenCL
    /// failed before its first segment, Dolby Vision on Intel's GPU
    /// ([`Runtime::opencl_failed`]) or HDR on a Mali GPU
    /// ([`Runtime::mali_failed`]), and when: while [`OPENCL_FAILURES`] of
    /// them are within [`LATCH_HOLDS`], no job goes there. A file that can't
    /// be read fails there too.
    opencl_failed: Mutex<HashMap<String, Instant>>,
    /// Whether the video of files probed before probes looked for HDR10's
    /// static metadata carries it, and the brightness it gives, as their
    /// first frames said, by path and video stream, with the file's size and
    /// time of change: read once a file rather than at each job's start.
    hdr10_metadata: Mutex<HashMap<(PathBuf, i64), (FileStamp, Hdr10Said)>>,
    /// Whether the CPU may decode for a GPU that falls behind (see
    /// [`crate::share`]).
    cpu_decode: AtomicBool,
    /// What the software encoder's presets were measured to make, for each
    /// kind of job ([`Plan::encode_kind`]): what the automatic preset goes
    /// by (see [`crate::adaptive`]).
    preset_speeds: Mutex<HashMap<String, adaptive::Speeds>>,
    /// The software encodes running, as the reaper last saw them: whether a
    /// process's speed is its preset's alone, and whether jobs may move for
    /// how many there are.
    crowd: Mutex<adaptive::Crowd>,
}

/// The kinds of job whose presets' speeds are kept ([`JobManager::preset_speeds`]):
/// past that many, those that tell nothing any more go.
const PRESET_KINDS: usize = 64;

/// How often the reaper looks at the jobs.
const REAP_EVERY: Duration = Duration::from_secs(5);
/// How often the automatic preset looks at them (see [`JobManager::adapt`]):
/// a process started for a waiting player makes many seconds of video a
/// second at its quick preset, and moves as soon as its speed is known.
const ADAPT_EVERY: Duration = Duration::from_secs(1);
/// The fastest the players play (× real time): the web app's and Android's
/// speed menus go up to 2.
const FASTEST_PLAYBACK: f64 = 2.0;

/// How near the read rate's limit (ms of video) a process counts as held by
/// it: FFmpeg limits what it reads, which is a few seconds ahead of what it
/// has written, and it starts a moment after the process does.
const HELD_WITHIN_MS: i64 = 10_000;

pub struct Job {
    pub id: String,
    pub request: JobRequest,
    pub media: Arc<MediaInfo>,
    pub plan: Plan,
    pub input: PathBuf,
    pub dir: PathBuf,
    pub created_at_ms: i64,
    last_access_ms: AtomicI64,
    last_requested: AtomicU32,
    /// Where each segment made is: `None` until it is.
    ready: Mutex<Vec<Option<Place>>>,
    ready_count: AtomicU32,
    /// Segments that requests are currently waiting for (one entry per request).
    waiting: Mutex<Vec<u32>>,
    /// Set when the job is removed; no process may be started afterwards.
    closed: AtomicBool,
    /// Its first segment has been handed out (and its wait logged).
    started: AtomicBool,
    notify: Notify,
    process: tokio::sync::Mutex<Option<Proc>>,
    runtime: Mutex<Runtime>,
    served_segments: AtomicU64,
    served_bytes: AtomicU64,
    /// Its lower renditions ([`JobRequest::variants`]), each a job of its
    /// own in a folder of this one's (`v1`…). The job manager knows this one
    /// only: they come and go with it.
    variants: Vec<Arc<Job>>,
    /// What the segments are named with: "" for a job's own, "v1-"… for its
    /// variants'.
    prefix: String,
    /// The rendition its player asked for last: 0 for its own, 1 for its
    /// first variant…
    active: AtomicU32,
    /// Its folder in RAM, when it asked for memory and may have it.
    memory: Option<JobMemory>,
    /// The video bitrate its player asked for since it started (kbps), in
    /// place of the plan's: see [`JobManager::set_bitrate`].
    bitrate: Mutex<Option<u32>>,
    /// An fMP4 job's initialization segment (`init.mp4` in its folder on
    /// disk), once its first process wrote it: every later process must
    /// write the same (see [`Job::store_init`]).
    init: Mutex<Option<Arc<[u8]>>>,
    /// What made its init: every later process makes its video the same
    /// way (see [`restart_encoder`]).
    init_encoder: Mutex<Option<InitEncoder>>,
}

/// The encoder an fMP4 job's init was made with. The init holds the
/// encoder's parameter sets and B-frame delay, which MPEG-TS carried in
/// every segment: a process on another encoder, or at another x264 preset,
/// would make segments that don't play after the init players have.
#[derive(Debug, Clone, PartialEq, Eq)]
struct InitEncoder {
    /// Made on the GPU, with the planned hardware encoder.
    hardware: bool,
    /// The software encoder that stood in for the planned hardware one,
    /// when one did.
    stand_in: Option<String>,
    /// The automatic preset it was made at (index in [`adaptive::LADDER`]).
    preset: Option<usize>,
}

/// What a process encodes its video with (see [`restart_encoder`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EncoderChoice {
    /// The planned encoder: on the GPU when it is a hardware one.
    Planned,
    /// The software stand-in: the hardware encoder failed the job.
    Retreat,
    /// The software stand-in: every hardware session is in use.
    NoSession,
    /// The software stand-in, which made the fMP4 job's init.
    Kept,
}

impl EncoderChoice {
    fn stands_in(self) -> bool {
        self != EncoderChoice::Planned
    }
}

/// What the next process of a job encodes with, and at which automatic
/// preset (`preset` asked for, `None` to choose one): `planned_hw` when the
/// planned encoder is a hardware one, `stand_in` when a software encoder
/// can stand in for it, `hardware_failed` once the hardware encoder failed
/// the job, and `hw_slot` when the process has a hardware session. Before
/// an fMP4 job has an init (`pinned`), the stand-in takes over from a
/// failed or busy hardware encoder. Once it has one, every process makes
/// the video as the one that made it: the same encoder at the same preset,
/// or none. A failure there is tried again on the same encoder, since
/// `hardware_failed` also follows a read error or a bad spot after a seek;
/// failing twice at a segment ends the job ([`MAX_FAILURES`]).
fn restart_encoder(
    pinned: Option<&InitEncoder>,
    planned_hw: bool,
    stand_in: bool,
    hardware_failed: bool,
    preset: Option<usize>,
    hw_slot: bool,
) -> ApiResult<(EncoderChoice, Option<usize>)> {
    let Some(pinned) = pinned else {
        let choice = if stand_in && hardware_failed {
            EncoderChoice::Retreat
        } else if planned_hw && !hw_slot {
            if !stand_in {
                return Err(ApiError::Busy(
                    "all hardware encoder sessions are in use and no software encoder is available".into(),
                ));
            }
            EncoderChoice::NoSession
        } else {
            EncoderChoice::Planned
        };
        return Ok((choice, preset));
    };
    let choice = if pinned.hardware {
        if !hw_slot {
            return Err(ApiError::Busy(
                "all hardware encoder sessions are in use, and this stream can't change encoder".into(),
            ));
        }
        EncoderChoice::Planned
    } else if pinned.stand_in.is_some() {
        if !stand_in {
            return Err(ApiError::Failed("the encoder this stream began with is gone".into()));
        }
        EncoderChoice::Kept
    } else {
        EncoderChoice::Planned
    };
    Ok((choice, pinned.preset))
}

/// Where a segment is made: in the job's folder on disk, or in RAM
/// ([`crate::memory`]). Each process chooses for the segments it makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    Disk,
    Memory,
}

/// A job's (a rendition's) folder in RAM.
struct JobMemory {
    store: Arc<MemoryStore>,
    dir: PathBuf,
    /// What its segments are reckoned to take ([`memory::reckoned_bytes`]).
    want: u64,
    /// Its reservation, while its segments go to memory.
    lease: Mutex<Option<Lease>>,
    /// Bytes of its segments in memory now.
    bytes: AtomicU64,
}

impl JobMemory {
    /// A job's folder in RAM, `folder` in `store`, with what FFmpeg reads
    /// from its folder on disk, `disk` (burned-in text subtitles): each
    /// process runs in the folder it writes its segments to. `None` when
    /// it can't be made: its segments go to disk.
    async fn make(
        store: Option<&Arc<MemoryStore>>,
        folder: Option<PathBuf>,
        disk: &Path,
        plan: &Plan,
        media: &MediaInfo,
    ) -> Option<JobMemory> {
        let (store, folder) = (store?, folder?);
        let made = async {
            tokio::fs::create_dir_all(&folder).await?;
            if let Some(Burn::Text { file_name, .. }) = &plan.burn {
                tokio::fs::copy(disk.join(file_name), folder.join(file_name)).await?;
            }
            std::io::Result::Ok(())
        };
        if let Err(err) = made.await {
            tracing::warn!("segments go to disk: {} can't be made: {err}", folder.display());
            return None;
        }
        Some(JobMemory {
            store: store.clone(),
            dir: folder,
            want: memory::reckoned_bytes(plan, media),
            lease: Mutex::new(None),
            bytes: AtomicU64::new(0),
        })
    }

    /// Its segments of `bytes` left memory.
    fn removed(&self, bytes: u64) {
        // No more than it counted (a prune finishing after the job went).
        if let Ok(before) = self.bytes.try_update(Relaxed, Relaxed, |b| Some(b.saturating_sub(bytes))) {
            self.store.removed(before.min(bytes));
        }
    }

    /// The job is gone: so are its segments in memory, and its reservation.
    fn release(&self) {
        self.store.removed(self.bytes.swap(0, Relaxed));
        self.lease.lock().take();
    }
}

/// A job's file by name ([`JobRequest::variants`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobFile {
    /// `master.m3u8`.
    Master,
    /// A rendition's media playlist: `index.m3u8` (0), `v1.m3u8`…
    Playlist(usize),
    /// An fMP4 rendition's initialization segment: `init.mp4` (0),
    /// `v1-init.mp4`…
    Init(usize),
    /// A rendition's segment: `12.ts` or `12.m4s` (0), `v1-12.ts` or
    /// `v1-12.m4s`…
    Segment(usize, u32, SegmentFormat),
}

impl JobFile {
    pub fn parse(name: &str) -> Option<JobFile> {
        let rendition = |k: &str| k.parse().ok().filter(|k| *k > 0);
        match name {
            "master.m3u8" => Some(JobFile::Master),
            "index.m3u8" => Some(JobFile::Playlist(0)),
            "init.mp4" => Some(JobFile::Init(0)),
            _ => {
                if let Some(playlist) = name.strip_suffix(".m3u8") {
                    return playlist.strip_prefix('v').and_then(rendition).map(JobFile::Playlist);
                }
                if let Some(init) = name.strip_suffix("-init.mp4") {
                    return init.strip_prefix('v').and_then(rendition).map(JobFile::Init);
                }
                let (segment, format) = match name.strip_suffix(".ts") {
                    Some(segment) => (segment, SegmentFormat::Ts),
                    None => (name.strip_suffix(".m4s")?, SegmentFormat::Fmp4),
                };
                match segment.strip_prefix('v').and_then(|s| s.split_once('-')) {
                    Some((k, n)) => Some(JobFile::Segment(rendition(k)?, n.parse().ok()?, format)),
                    None => Some(JobFile::Segment(0, segment.parse().ok()?, format)),
                }
            }
        }
    }
}

#[derive(Default)]
struct Runtime {
    state: JobState,
    /// Counts the processes started: the latest one's is the only exit that
    /// says how the job stands (one stopped long before may go after
    /// another started, see [`Proc::stop`]).
    generation: u64,
    process: Option<ProcessStatus>,
    last_error: Option<String>,
    restarts: u32,
    started_any: bool,
    warnings: Vec<String>,
    encoder_override: Option<EncoderInfo>,
    /// The hardware encoder failed before its first segment: the software
    /// one takes over (see [`JobManager::spawn`]).
    hardware_failed: bool,
    /// FFmpeg said the GPU couldn't decode the video, and decodes it on the
    /// CPU instead.
    decoded_in_software: bool,
    /// A process tone mapping on OpenCL ([`Share::opencl`]) failed before
    /// its first segment: libplacebo tone maps again, as planned.
    opencl_failed: bool,
    /// This rendition put its playback among those OpenCL failed
    /// ([`JobManager::opencl_fails`]), and it alone takes it back out, once
    /// the process after that failure shows it wasn't OpenCL's
    /// ([`JobManager::opencl_taken_back`]).
    opencl_counted: bool,
    /// The process after that failure, tone mapping as planned, failed
    /// before its first segment too: the encoder, the decoder or the file
    /// failed, not OpenCL.
    opencl_disproved: bool,
    /// A process whose frames came from Quick Sync's own decoder
    /// ([`Plan::decodes_on_quick_sync`]), which has no software fallback,
    /// failed before its first segment: FFmpeg's decoder paired with the
    /// encoder takes the video from then on.
    qsv_decode_failed: bool,
    /// A process whose frames came from Rockchip's decoder
    /// ([`Plan::decodes_on_rkmpp`]), which has no software fallback, failed
    /// before its first segment: the CPU decodes the video from then on.
    rkmpp_decode_failed: bool,
    /// A process tone mapping on the Mali GPU ([`Plan::tonemaps_on_mali`])
    /// failed before its first segment: the CPU tone maps from then on.
    mali_failed: bool,
    /// NVIDIA's or the Mac's own tone mapping failed before its first
    /// segment, or its own subtitles at any point: the CPU does them from
    /// then on, the GPU's decoder and encoder kept
    /// ([`Plan::without_own_gpu_filters`]).
    own_gpu_failed: bool,
    /// The latest process tone maps on the CPU in the Mali GPU's place, its
    /// job's or [`OPENCL_FAILURES`] others' having failed there
    /// ([`JobManager::mali_fails`]).
    mali_off: bool,
    /// The job's playback counts among those that failed on the Mali GPU
    /// ([`JobManager::mali_fails`]), until its decoder's failure shows the
    /// first was the decoder's too ([`JobManager::mali_taken_back`]).
    mali_counted: bool,
    /// A process tone mapping on the CPU in the Mali GPU's place made
    /// segments: the Mali GPU's failure was its own, whatever fails after.
    mali_confirmed: bool,
    failures: HashMap<u32, u32>,
    /// The automatic preset of the running process (index in
    /// [`adaptive::LADDER`]), and when it started or moved.
    preset: Option<(usize, Instant)>,
    /// Whether that process started at one quick for a waiting player, to
    /// hand over to the steady one ([`adaptive::hand_over`]).
    quick: bool,
    /// The preset it last left for a faster one beside other software
    /// encodes, which it stays off while as many run ([`adaptive::Left`]).
    left: Option<adaptive::Left>,
    /// What kind of software encode its process is ([`Plan::encode_kind`]),
    /// as the GPU's load and failed decoders left it: what its preset's
    /// speeds are kept under.
    kind: Option<String>,
    /// Its kind with the CPU decoding in the GPU's place
    /// ([`Plan::without_gpu_decoding`]): what `kind` becomes once FFmpeg
    /// says it couldn't decode the video there ([`Job::gpu_decoding_failed`]).
    kind_on_cpu: Option<String>,
    /// The kind of the process FFmpeg last said couldn't decode the video on
    /// the GPU: a later one of that kind asks for the same decoder and
    /// decodes on the CPU too, so it is kept under its kind there from its
    /// start.
    fell_back: Option<String>,
    /// What the latest process does on the GPU, when libplacebo tone maps
    /// (see [`crate::share`]).
    share: Option<Share>,
    /// What a restart for a waiting request costs this job: from starting
    /// FFmpeg to its first segment (the latest such process's), and
    /// stopping the one before.
    start_cost: Option<Duration>,
    stop_cost: Option<Duration>,
}

/// Jobs whose tone mapping on OpenCL failed before its first segment after
/// which no job is tone mapped there, while they are within
/// [`LATCH_HOLDS`]. One alone goes back to libplacebo (on a Mali GPU, to
/// the CPU): a file that fails every way isn't OpenCL's doing.
const OPENCL_FAILURES: usize = 3;

/// The playback `job` is for, which the latches count failures by: a
/// variant's ([`Job::variants`], `{id}-v{k}`) is its main job's, so one
/// playback whose renditions all fail counts once.
fn playback_id(job: &Job) -> &str {
    job.id.split_once("-v").map_or(job.id.as_str(), |(main, _)| main)
}

/// How long a decoder or OpenCL failure keeps other jobs off it
/// ([`JobManager::own_decoder_failed`], [`JobManager::opencl_fails`]).
/// Trying again costs a job one process that fails or decodes on the CPU.
const LATCH_HOLDS: Duration = Duration::from_secs(30 * 60);

/// A file's size and time of change: what tells it changed.
type FileStamp = (u64, Option<SystemTime>);

/// What a video's first frames said of HDR10's static metadata: whether
/// they carry it, and the brightness it gives ([`MediaStream::hdr10_peak`]).
type Hdr10Said = (Option<bool>, Option<u32>);

/// What a job warns of once FFmpeg said its GPU couldn't decode the video.
const GPU_DECODING_FAILED: &str = "GPU decoding failed, using the CPU";

/// What a job warns of once Quick Sync's own decoder failed on the video.
const QSV_DECODING_FAILED: &str = "Quick Sync's decoder failed, using FFmpeg's";

/// What a job warns of once it tone maps on the CPU in the Mali GPU's place.
const MALI_FAILED: &str = "tone mapping on the Mali GPU failed, using the CPU";

impl Runtime {
    /// Whether the latest process decodes with Quick Sync what FFmpeg's own
    /// decoder was planned for: the HDR10 base layer of Dolby Vision or
    /// HDR10+ ([`Plan::quick_sync_would_decode`]).
    fn quick_sync_decodes(&self, plan: &Plan) -> bool {
        plan.quick_sync_would_decode() && self.share.is_some_and(|s| s.base_layer || s.quick_sync)
    }

    /// HDR10 whose frames FFmpeg's decoder on Direct3D 11 couldn't bring
    /// OpenCL: Quick Sync's decoder brings libplacebo's again, as planned,
    /// for the process about to start with `share`, and the CPU decodes
    /// nothing of it. Not once Quick Sync's decoder failed too: FFmpeg's
    /// decoder brings libplacebo its frames then, and the CPU may still be
    /// decoding them.
    fn decodes_on_quick_sync_again(&mut self, plan: &Plan, share: Option<Share>) {
        if self.decoded_in_software
            && !self.qsv_decode_failed
            && plan.opencl_first()
            && plan.decodes_on_quick_sync()
            && !share.is_some_and(|s| s.opencl)
        {
            self.decoded_in_software = false;
            self.warnings.retain(|w| w != GPU_DECODING_FAILED);
        }
    }
}

struct Proc {
    /// The segment it started at.
    start: u32,
    end: u32,
    /// Where it writes its segments.
    place: Place,
    started: Instant,
    next: Arc<AtomicU32>,
    /// [`LOOKAHEAD`] in the job's segments.
    lookahead: u32,
    pace: Arc<Mutex<Pace>>,
    exited: watch::Receiver<bool>,
    kill: Option<oneshot::Sender<()>>,
    /// Whether it is paused (see [`PAUSE_AHEAD`]): its task suspends or
    /// resumes it as this changes. Its segment reader pauses it too.
    pause: Arc<watch::Sender<bool>>,
    /// Whether its task holds it suspended now: paused far ahead of its
    /// player, or making way for another player's start ([`Job::yields`]).
    suspended: Arc<AtomicBool>,
}

/// How fast a process has been going over the last few seconds. FFmpeg's
/// own `speed` is the average since the process started, which the burst
/// before the read rate applies keeps high long after it ended.
#[derive(Default)]
struct Pace {
    /// When the process was where (ms of media), oldest first.
    samples: VecDeque<(Instant, i64)>,
    /// It was paused and went on: FFmpeg's own average counts the time it
    /// stood still from then on, and tells nothing.
    resumed: bool,
}

impl Pace {
    /// How long the speed is measured over.
    const WINDOW: Duration = Duration::from_secs(4);
    /// The least of them that gives a speed.
    const MIN_SPAN: Duration = Duration::from_secs(2);
    /// How long its steady speed is measured over, which judges its share
    /// of the GPU (see [`share::verdict`]).
    const STEADY: Duration = Duration::from_secs(20);

    /// It was paused and goes on: its speed is measured anew.
    fn went_on(&mut self) {
        self.samples.clear();
        self.resumed = true;
    }

    fn record(&mut self, at: Instant, out_ms: i64) {
        self.samples.push_back((at, out_ms));
        while self.samples.get(1).is_some_and(|(t, _)| at.saturating_duration_since(*t) >= Self::STEADY) {
            self.samples.pop_front();
        }
    }

    /// Media seconds made per second lately.
    fn speed(&self) -> Option<f64> {
        self.speed_over(Self::WINDOW, Self::MIN_SPAN)
    }

    /// The same over the last 20 s, once there are 15.
    fn steady_speed(&self) -> Option<f64> {
        self.speed_over(Self::STEADY, Self::STEADY * 3 / 4)
    }

    /// Its speed as last measured, over the last 4 s and over all it has of
    /// the last 20 s, with when that was and where the process was then (ms
    /// of media): a paused process keeps what it last made.
    fn latest(&self) -> Option<(f64, f64, Instant, i64)> {
        let &(at, out_ms) = self.samples.back()?;
        let lately = self.speed()?;
        Some((lately, self.speed_over(Self::STEADY, Self::MIN_SPAN).unwrap_or(lately), at, out_ms))
    }

    /// The speed from the latest sample `window` old (or the oldest) to the
    /// last, when they are `least` apart.
    fn speed_over(&self, window: Duration, least: Duration) -> Option<f64> {
        let &(t1, m1) = self.samples.back()?;
        let old = self.samples.iter().rev().find(|(t, _)| t1.saturating_duration_since(*t) >= window);
        let &(t0, m0) = old.or(self.samples.front())?;
        let span = t1.saturating_duration_since(t0);
        (span >= least).then(|| (m1 - m0) as f64 / 1000.0 / span.as_secs_f64())
    }
}

impl Proc {
    fn running(&self) -> bool {
        !*self.exited.borrow()
    }

    /// Whether this process will produce segment `n` soon, so a request for it
    /// should wait rather than restart ffmpeg. Segments the process already
    /// passed (pruned or skipped) are not coming back.
    fn will_produce(&self, n: u32) -> bool {
        let next = self.next.load(Relaxed);
        n >= next && n < self.end && n <= next + self.lookahead
    }

    /// Stops it, and says where it stopped: the first segment it didn't
    /// make. A segment it listed just before is ready by then, so a process
    /// started in its place goes on after it rather than writing it again
    /// while it may be served.
    async fn stop(mut self) -> u32 {
        if let Some(kill) = self.kill.take() {
            let _ = kill.send(());
        }
        let _ = tokio::time::timeout(Duration::from_secs(10), self.exited.wait_for(|exited| *exited)).await;
        self.next.load(Relaxed)
    }

    fn paused(&self) -> bool {
        *self.pause.borrow()
    }

    /// Whether it makes nothing now: its task holds it suspended, far ahead
    /// of its player or while another player's start has the processor.
    /// Where a process can't be suspended (macOS), one meant to pause goes
    /// on at the read rate, and counts as going.
    fn halted(&self) -> bool {
        self.suspended.load(Relaxed)
    }

    /// Pauses or resumes the process; whether that changed anything. Its
    /// speed is measured anew after a pause.
    fn set_paused(&self, on: bool) -> bool {
        let changed = self.pause.send_if_modified(|paused| std::mem::replace(paused, on) != on);
        if changed && !on {
            self.pace.lock().went_on();
        }
        changed
    }
}

impl JobManager {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        ff: Arc<Ffmpeg>,
        prober: Arc<Prober>,
        keyframes: Arc<KeyframeStore>,
        extractor: Arc<Extractor>,
        metrics: Arc<Metrics>,
        jobs_dir: PathBuf,
        shader_cache: Option<PathBuf>,
        capabilities: Option<PathBuf>,
        limits: Limits,
        background: Arc<Background>,
    ) -> Arc<Self> {
        Arc::new(Self {
            slots: Arc::new(Slots::new(&limits, background.clone())),
            background,
            ff,
            prober,
            keyframes,
            extractor,
            metrics,
            jobs_dir,
            shader_cache,
            capabilities,
            hardware_failures: AtomicU32::new(0),
            limits,
            jobs: Mutex::default(),
            memory: OnceLock::new(),
            closed: AtomicBool::new(false),
            creations: AtomicU64::new(0),
            last_creation: Mutex::new(None),
            cpu: Arc::default(),
            memory_available: AtomicU64::new(u64::MAX),
            lessons: Mutex::default(),
            tonemapping_settled: Mutex::default(),
            decode_failed: Mutex::default(),
            opencl_failed: Mutex::default(),
            hdr10_metadata: Mutex::default(),
            cpu_decode: AtomicBool::new(true),
            preset_speeds: Mutex::default(),
            crowd: Mutex::default(),
        })
    }

    /// The GPU decodes what it planned to, however far behind it falls (see
    /// [`crate::share`]).
    pub fn never_decode_on_cpu(&self) {
        self.cpu_decode.store(false, Relaxed);
    }

    /// How many job creations have begun so far.
    pub fn creations(&self) -> u64 {
        self.creations.load(Relaxed)
    }

    /// A job creation begins.
    pub(crate) fn note_creation(&self) {
        *self.last_creation.lock() = Some(Instant::now());
        self.creations.fetch_add(1, Relaxed);
    }

    /// Whether a job creation began within `window`.
    pub fn created_within(&self, window: Duration) -> bool {
        self.last_creation.lock().is_some_and(|at| at.elapsed() < window)
    }

    /// Jobs asking for memory keep their segments in `store` from now on.
    pub fn keep_in_memory(&self, store: Arc<MemoryStore>) {
        let _ = self.memory.set(store);
    }

    /// Bytes of segments in memory now.
    pub fn memory_bytes(&self) -> u64 {
        self.memory.get().map_or(0, |store| store.used())
    }

    /// How busy the processors are, looked at every few seconds (the
    /// reaper's turn).
    pub fn cpu(&self) -> Arc<CpuMeter> {
        self.cpu.clone()
    }

    /// What the computer has to spare, as of the last look (`/v1/status`).
    pub fn load(&self) -> Load {
        let memory = self.memory_available.load(Relaxed);
        Load {
            cores: self.cpu.room().unwrap_or_else(|| f64::from(crate::util::processors())),
            busy: self.cpu.busy(),
            foreign: self.cpu.foreign(),
            memory_available: (memory != u64::MAX).then_some(memory),
        }
    }

    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        self.jobs.lock().get(id).cloned()
    }

    pub fn list(&self) -> Vec<Arc<Job>> {
        let mut jobs: Vec<_> = self.jobs.lock().values().cloned().collect();
        jobs.sort_by_key(|j| j.created_at_ms);
        jobs
    }

    /// Every job's renditions ([`Job::renditions`]), whose processes run.
    fn renditions(&self) -> Vec<Arc<Job>> {
        self.list().iter().flat_map(Job::renditions).collect()
    }

    pub async fn create(self: &Arc<Self>, req: JobRequest) -> ApiResult<JobCreated> {
        if self.closed.load(Relaxed) {
            return Err(ApiError::Busy("the transcoder is shutting down".into()));
        }
        if !self.ff.caps.ffmpeg_available {
            return Err(ApiError::Failed("ffmpeg is not available on the transcoder host".into()));
        }
        self.note_creation();
        let creating = Instant::now();
        // Until its process takes over (see `spawn`), with its player waiting.
        let _starting = self.background.start_waited();
        let input = PathBuf::from(&req.input);
        // An address ([`crate::source`]) is there or not once it is read.
        match tokio::fs::metadata(&input).await {
            _ if crate::source::is_remote(&input) => {}
            Ok(m) if m.is_file() => {}
            Ok(_) => return Err(ApiError::BadRequest(format!("{} is not a file", req.input))),
            Err(_) => return Err(ApiError::NotFound(format!("input not found: {}", req.input))),
        }
        let wants_copy = req.video.as_ref().is_some_and(|v| v.mode == VideoMode::Copy);
        // Remuxing needs the container start time (keyframe times are absolute,
        // seeking is relative to it); media info from older servers lacks it.
        // An implausible duration (stored from an older transcoder's probe) is
        // probed again: the probe now looks past it.
        // A playback waits for this probe: it doesn't wait in line behind
        // library scans' (`Prober::probe_now`).
        let probing = Instant::now();
        let media = match req
            .media
            .clone()
            .filter(|m| m.duration_ms.is_some_and(|d| d > 0 && d <= MAX_DURATION_MS) && !m.streams.is_empty())
            .filter(|m| !wants_copy || m.start_ms.is_some())
        {
            Some(media) => Arc::new(media),
            None => match self.prober.probe_now(&input).await {
                Ok(media) => media,
                // Whether it's the file's trouble, or that it can't be read just now.
                Err(e) => {
                    return Err(match self.prober.failure(&input, e, true).await {
                        // An address may answer nothing for reasons of its own.
                        ApiError::Failed(why) if crate::source::is_remote(&input) => {
                            ApiError::Failed(format!("probe failed: {why}"))
                        }
                        ApiError::Failed(why) => ApiError::Unreadable(format!("probe failed: {why}")),
                        ApiError::Internal(why) => ApiError::Internal(why.context("probe failed")),
                        other => other,
                    });
                }
            },
        };
        // Media info from before probes looked for HDR10's static metadata:
        // Quick Sync's tone mapping does nothing without it (see
        // `Plan::quick_sync_could_tonemap`), so the first frames say now.
        let unknown = |v: &&MediaStream| v.has_hdr10_base() && v.hdr10_metadata.is_none();
        let media = match media.video().filter(unknown).map(|v| v.index) {
            Some(stream) if self.ff.caps.qsv_tonemap && !wants_copy => {
                Arc::new(self.with_hdr10_metadata(&input, &media, stream).await)
            }
            _ => media,
        };
        // Media info from before probes read the pixels' shape, which
        // Rockchip's encoder leaves out of its stream and Pley writes in.
        // A remux asked for too: it is transcoded where it can't be made
        // (no keyframe index yet, a turned picture, subtitles burned in).
        let rockchip =
            self.ff.caps.encoders.iter().any(|e| e.hardware && e.accel == pley_transcoder_api::HwAccel::Rkmpp);
        let media =
            if rockchip { Arc::new(self.prober.with_rockchip_details(&input, &media, true).await) } else { media };
        let probed = probing.elapsed();
        let indexing = Instant::now();
        let keyframes = if wants_copy {
            let index = self.keyframes.get_or_read(&input).await;
            if index.is_none() {
                self.keyframes.request(&input);
            }
            index
        } else {
            None
        };
        let indexed = indexing.elapsed();
        let mut plan = Plan::build(&req, &media, &self.ff, keyframes.as_deref().map(Vec::as_slice))
            .map_err(ApiError::BadRequest)?;
        // tonemapx reads no HDR10 metadata: it is told the peak, which media
        // info from before probes read it lacks, so the first frames say it
        // now; OpenCL and NVIDIA are told one where they carry none (see
        // `Plan::wants_hdr10_peak`).
        let media = match plan.wants_hdr10_peak(&media) {
            Some(stream) => {
                let read = Arc::new(self.with_hdr10_metadata(&input, &media, stream).await);
                plan = Plan::build(&req, &read, &self.ff, keyframes.as_deref().map(Vec::as_slice))
                    .map_err(ApiError::BadRequest)?;
                read
            }
            None => media,
        };
        // libplacebo shares the GPU with the jobs tone mapping on it now.
        plan.share_tonemapping(&self.ff.caps, &media, self.tonemapping_load());

        let id = uuid::Uuid::new_v4().simple().to_string();
        let dir = self.jobs_dir.join(&id);
        // `jobs` as it was made at start-up, even if something took it away
        // since: never made again with the default permissions, nor a link.
        crate::own_folder(&self.jobs_dir)?;
        tokio::fs::create_dir(&dir).await?;
        // Its folder in RAM, when it asks for memory and is throttled: its
        // lead on the player is bounded then.
        let store = self.memory.get().filter(|_| req.options.in_memory && plan.throttle);
        let memory_dir = store.map(|store| store.root().join(&id));
        let unmade = Unmade(std::iter::once(dir.clone()).chain(memory_dir.clone()).collect());
        let mut fonts = None;
        if let Some(Burn::Text { source, file_name, .. }) = &plan.burn {
            // The file's fonts are read while the track is extracted, which
            // takes longer: they cost the start nothing.
            let ass = dir.join(file_name);
            let extracted = self.extractor.extract_ass(&input, source, &ass);
            let (extracted, found) = tokio::join!(extracted, self.extractor.attached_fonts(&input));
            extracted?;
            fonts = found;
        }
        plan.use_fonts(fonts.clone());

        let start_segment = plan.segment_for(req.start_ms.unwrap_or(0));
        let mut variants = Vec::new();
        for (k, (variant, mut plan)) in self.variant_plans(&req, &media, &plan).into_iter().enumerate() {
            let k = k + 1;
            plan.use_fonts(fonts.clone());
            let variant_dir = dir.join(format!("v{k}"));
            tokio::fs::create_dir_all(&variant_dir).await?;
            // Its subtitles are the job's: extracted once.
            if let Some(Burn::Text { file_name, .. }) = &plan.burn {
                tokio::fs::copy(dir.join(file_name), variant_dir.join(file_name)).await?;
            }
            let folder = memory_dir.as_ref().map(|d| d.join(format!("v{k}")));
            let memory = JobMemory::make(store, folder, &variant_dir, &plan, &media).await;
            let job =
                Job::new(format!("{id}-v{k}"), variant, media.clone(), plan, input.clone(), variant_dir, start_segment);
            variants.push(Arc::new(Job { prefix: format!("v{k}-"), memory, ..job }));
        }
        let memory = JobMemory::make(store, memory_dir, &dir, &plan, &media).await;
        let created = JobCreated {
            id: id.clone(),
            duration_ms: plan.duration_ms,
            segment_seconds: plan.segment_seconds,
            segment_count: plan.segment_count(),
            video: plan.video_plan(&media, None),
            audio: plan.audio_plan(&media),
            warnings: plan.warnings.clone(),
            variants: variants.len() as u32,
            segment_format: plan.segment_format,
        };
        let job =
            Arc::new(Job { variants, memory, ..Job::new(id.clone(), req, media, plan, input, dir, start_segment) });
        self.jobs.lock().insert(id.clone(), job.clone());
        unmade.made();
        Metrics::inc(&self.metrics.jobs_created);

        // Start producing right away so the first segment request is fast.
        // Its player asks for that segment next, and waits for it.
        let waiting = Waiting::register(&job, start_segment);
        let started = self.ensure_producing(&job, start_segment).await;
        drop(waiting);
        if let Err(err) = started {
            if matches!(err, ApiError::Busy(_)) {
                self.remove(&id).await;
                return Err(err);
            }
            tracing::warn!(job = %id, "could not pre-start transcode: {err:?}");
        }
        // As its first process runs: the GPU's share may have moved its tone
        // mapping (OpenCL or Quick Sync for 4K Dolby Vision, say).
        let mut created = created;
        created.video = job.own_status().video;
        tracing::info!(
            job = %id,
            "new job '{}' for {}: {} (made in {} ms: {} probing, {} reading keyframes)",
            job.request.label.as_deref().unwrap_or("-"),
            job.request.owner.as_deref().unwrap_or("-"),
            describe(&created),
            creating.elapsed().as_millis(),
            probed.as_millis(),
            indexed.as_millis()
        );
        // The jobs already on the GPU make room for it now.
        self.share_gpu().await;
        Ok(created)
    }

    /// The lower renditions of `req` ([`JobRequest::variants`]) that make a
    /// difference: each no bigger and with fewer bits than the one above it,
    /// and laid out as `top`, so a player moves between them at any segment.
    fn variant_plans(&self, req: &JobRequest, media: &MediaInfo, top: &Plan) -> Vec<(JobRequest, Plan)> {
        let mut made: Vec<(JobRequest, Plan)> = Vec::new();
        if top.video.as_ref().is_none_or(|v| v.copy) {
            return made;
        }
        for want in &req.variants {
            let mut variant = JobRequest { variants: Vec::new(), ..req.clone() };
            if let Some(v) = variant.video.as_mut() {
                (v.max_width, v.max_height, v.max_bitrate_kbps) =
                    (want.max_width, want.max_height, want.max_bitrate_kbps);
            }
            let Ok(mut plan) = Plan::build(&variant, media, &self.ff, None) else { continue };
            plan.tone_map_like(top);
            let above = made.last().map_or(top, |(_, plan)| plan);
            let (Some(v), Some(a)) = (plan.video.as_ref(), above.video.as_ref()) else { continue };
            let lower = !v.copy && v.width * v.height <= a.width * a.height && v.bitrate_kbps < a.bitrate_kbps;
            if lower && plan.boundaries == top.boundaries {
                made.push((variant, plan));
            }
        }
        made
    }

    /// Segment `n` of rendition `k` of `job` ([`JobFile`]), the rendition
    /// its player takes from now on: the others stop making segments (those
    /// made stay, for when it comes back).
    pub async fn rendition_segment(
        self: &Arc<Self>,
        job: &Arc<Job>,
        k: usize,
        n: u32,
    ) -> ApiResult<(Arc<Job>, PathBuf)> {
        let (rendition, _) = job.activate(k)?;
        let path = self.segment(&rendition, n).await?;
        // Asked for before its player moved on: made, and stopped again.
        if job.active.load(Relaxed) as usize != k {
            park(rendition.clone());
        }
        Ok((rendition, path))
    }

    /// The initialization segment of fMP4 rendition `k` of `job`
    /// ([`JobFile::Init`]). Once made, it is there at once; before, the
    /// rendition is taken as by [`JobManager::rendition_segment`] for the
    /// segment its player asked for last, and the answer waits for the
    /// process that makes it.
    pub async fn rendition_init(self: &Arc<Self>, job: &Arc<Job>, k: usize) -> ApiResult<(Arc<Job>, PathBuf)> {
        let rendition = job.rendition(k)?;
        if !rendition.fmp4() {
            return Err(ApiError::NotFound("its segments are MPEG-TS: it has no init.mp4".into()));
        }
        if rendition.has_init() {
            job.touch();
            return Ok((rendition.clone(), rendition.init_path()));
        }
        let (rendition, before) = job.activate(k)?;
        // Where the player is, in whichever rendition it took last.
        let n = job.rendition(before)?.last_requested.load(Relaxed).min(rendition.plan.segment_count() - 1);
        rendition.touch();
        let waiting = Waiting::register(&rendition, n);
        let deadline = Instant::now() + SEGMENT_WAIT;
        let made = loop {
            let notified = rendition.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if rendition.has_init() {
                break Ok(rendition.init_path());
            }
            self.ensure_producing(&rendition, n).await?;
            let now = Instant::now();
            if now >= deadline {
                break Err(ApiError::Timeout("the init segment was not ready in time".into()));
            }
            let wait = (deadline - now).min(Duration::from_secs(1));
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(wait) => {}
            }
        };
        drop(waiting);
        if job.active.load(Relaxed) as usize != k {
            park(rendition.clone());
        }
        Ok((rendition, made?))
    }

    /// Changes the video bitrate of `job` as it is sent (docs/QUALITY.md,
    /// "Players that go black between streams"): the segments its player
    /// hasn't fetched yet are made again at `kbps`, the same size and
    /// layout, so the player plays on from the same playlist without a new
    /// stream. Between [`MIN_BITRATE_KBPS`] and the job's own bitrate. Not
    /// for fMP4 jobs: another rate can make x264 choose another level, which
    /// the init players have says (see [`InitEncoder`]).
    pub async fn set_bitrate(self: &Arc<Self>, job: &Arc<Job>, kbps: u32) -> ApiResult<u32> {
        if job.fmp4() {
            return Err(ApiError::BadRequest("an fMP4 stream's bitrate can't change as it is made".into()));
        }
        let planned = match job.plan.video.as_ref() {
            Some(v) if !v.copy => v.bitrate_kbps,
            _ => return Err(ApiError::BadRequest("the video isn't converted: its bitrate is the file's".into())),
        };
        let kbps = kbps.clamp(MIN_BITRATE_KBPS.min(planned), planned);
        job.touch();
        let mut guard = job.process.lock().await;
        if job.closed.load(Relaxed) {
            return Err(ApiError::JobNotFound(format!("job {} was removed", job.id)));
        }
        let before = job.bitrate.lock().replace(kbps).unwrap_or(planned);
        if before == kbps {
            return Ok(kbps);
        }
        // What the player may be fetching now (the one it asked for last and
        // the next) stays; the rest is made again.
        let from = job.last_requested.load(Relaxed).saturating_add(REBITRATE_KEEP).min(job.plan.segment_count());
        let running = guard.as_ref().is_some_and(Proc::running);
        if let Some(old) = guard.take() {
            old.stop().await;
        }
        let forgotten = job.forget_from(from);
        tracing::info!(
            job = %job.id,
            "bitrate {before} → {kbps} kbps from segment {from} ({forgotten} made again)"
        );
        if running && from < job.plan.segment_count() {
            *guard = Some(self.spawn(job, from, None)?);
        }
        drop(guard);
        job.notify.notify_waiters();
        Ok(kbps)
    }

    /// Path of segment `n`, waiting for or (re)starting ffmpeg as needed.
    pub async fn segment(self: &Arc<Self>, job: &Arc<Job>, n: u32) -> ApiResult<PathBuf> {
        if n >= job.plan.segment_count() {
            return Err(ApiError::NotFound(format!("segment {n} out of range")));
        }
        job.touch();
        job.last_requested.store(n, Relaxed);
        let _waiting = Waiting::register(job, n);
        let deadline = Instant::now() + SEGMENT_WAIT;
        loop {
            let notified = job.notify.notified();
            tokio::pin!(notified);
            notified.as_mut().enable();
            if job.is_ready(n) {
                return Ok(job.first_out(n));
            }
            self.ensure_producing(job, n).await?;
            if job.is_ready(n) {
                return Ok(job.first_out(n));
            }
            let now = Instant::now();
            if now >= deadline {
                return Err(ApiError::Timeout(format!("segment {n} was not ready in time")));
            }
            let wait = (deadline - now).min(Duration::from_secs(1));
            tokio::select! {
                _ = &mut notified => {}
                _ = tokio::time::sleep(wait) => {}
            }
        }
    }

    async fn ensure_producing(self: &Arc<Self>, job: &Arc<Job>, n: u32) -> ApiResult<()> {
        let mut guard = job.process.lock().await;
        // Checked under the process lock: `remove` sets the flag before taking
        // the lock, so no process can be started for a removed job.
        if job.closed.load(Relaxed) {
            return Err(ApiError::JobNotFound(format!("job {} was removed", job.id)));
        }
        if job.is_ready(n) {
            return Ok(());
        }
        if let Some(p) = guard.as_ref().filter(|p| p.running()) {
            // A segment the player waits for: a paused process goes on at once.
            p.set_paused(false);
            if p.will_produce(n) {
                match job.restart_wait(p, n) {
                    None => return Ok(()),
                    Some(wait) => tracing::debug!(
                        job = %job.id,
                        "segment {n}: restarting rather than waiting {:.1} s for the process",
                        wait.as_secs_f64()
                    ),
                }
            } else if p.started.elapsed() < PREEMPT_GRACE && job.is_awaited(|m| m != n && p.will_produce(m)) {
                // Another request is waiting for this young process: let it be
                // served first. This request retries after the next segment or second.
                return Ok(());
            }
        }
        {
            let rt = job.runtime.lock();
            if rt.failures.get(&n).copied().unwrap_or(0) >= MAX_FAILURES {
                return Err(ApiError::Failed(rt.last_error.clone().unwrap_or_else(|| "transcode failed".into())));
            }
        }
        if let Some(old) = guard.take() {
            let running = old.running();
            let stopping = Instant::now();
            old.stop().await;
            if running {
                job.runtime.lock().stop_cost = Some(stopping.elapsed());
            }
        }
        *guard = Some(self.spawn(job, n, None)?);
        Ok(())
    }

    /// A job's hardware encoder failed: after [`HARDWARE_FAILURES`], the
    /// next start tests the encoders again.
    fn hardware_failed(&self) {
        let failures = self.hardware_failures.fetch_add(1, Relaxed) + 1;
        let Some(cache) = self.capabilities.as_ref().filter(|_| failures == HARDWARE_FAILURES) else { return };
        match std::fs::remove_file(cache) {
            Ok(()) => tracing::warn!(
                "the hardware encoder failed {failures} jobs: the encoders are tested again at the next start"
            ),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!("could not delete {}: {err}", cache.display()),
        }
    }

    /// What the automatic preset depends on for `job` now, counting it.
    fn load_for(&self, job: &Job) -> adaptive::Load {
        let (pixels, hevc) = job
            .plan
            .video
            .as_ref()
            .map_or((0, false), |v| (v.width.max(0) as u64 * v.height.max(0) as u64, v.codec == VideoCodec::Hevc));
        let others = self.renditions().iter().filter(|j| j.id != job.id && j.encodes_in_software()).count() as u32;
        let fps = job.plan.source_rate(&job.media).map_or(24.0, |(_, fps)| fps);
        adaptive::Load {
            software_jobs: others + 1,
            cores: crate::util::processors(),
            pixels,
            fps,
            hevc,
            segment_secs: job.plan.segment_seconds,
        }
    }

    /// The preset the next process of `job` starts with at segment `start`,
    /// on the automatic preset: by what jobs of its `kind` were measured to
    /// make, or the load's before any was (see [`adaptive::start`]); and
    /// whether it is one quick for a waiting player. An fMP4 job keeps its
    /// first process's (see [`InitEncoder`]), which never moves: the steady
    /// one.
    fn start_preset(&self, job: &Job, start: u32, kind: Option<&str>) -> (usize, bool) {
        let now = Instant::now();
        let speeds = kind.and_then(|kind| self.preset_speeds.lock().get(kind).cloned()).unwrap_or_default();
        let (current, left) = {
            let rt = job.runtime.lock();
            (rt.preset.map(|(preset, _)| preset), rt.left)
        };
        let lead = if job.fmp4() { f64::INFINITY } else { job.lead_secs(start) };
        let load = self.load_for(job);
        let preset = adaptive::start(&speeds, load, lead, current, now);
        let ceiling = left.and_then(|left| left.ceiling(load.software_jobs, now));
        (ceiling.map_or(preset, |ceiling| preset.min(ceiling)), lead <= 0.0)
    }

    /// Learns what the presets of jobs on the automatic one make from how
    /// their processes go, and moves a job whose lead over the player and
    /// speed call for another preset (see [`crate::adaptive`]), restarting
    /// ffmpeg where it was.
    async fn adapt(self: &Arc<Self>) {
        let now = Instant::now();
        let jobs = self.renditions();
        // The software encodes running, and those of them encoding now
        // rather than paused far ahead: one whose process is being started
        // or stopped counts as encoding.
        let (mut software, mut encoding) = (0, 0);
        for job in jobs.iter().filter(|job| job.encodes_in_software()) {
            software += 1;
            let process = job.process.try_lock();
            if process.map_or(true, |p| p.as_ref().is_some_and(|p| p.running() && !p.halted())) {
                encoding += 1;
            }
        }
        let crowd = {
            let mut crowd = self.crowd.lock();
            crowd.tick(software, encoding, now);
            *crowd
        };
        if software == 0 {
            return;
        }
        for job in &jobs {
            let Ok(mut guard) = job.process.try_lock() else { continue };
            let Some(proc) = guard.as_ref().filter(|p| p.running()) else { continue };
            // Read under the process's lock: a seek may have just started
            // another one.
            let (preset, quick, left, kind) = {
                let rt = job.runtime.lock();
                (rt.preset, rt.quick, rt.left, rt.kind.clone())
            };
            let (Some((current, moved_at)), Some(kind)) = (preset, kind) else { continue };
            let next = proc.next.load(Relaxed);
            if next >= proc.end {
                continue;
            }
            let load = self.load_for(job);
            let sharing = load.software_jobs;
            let measured = job.measured(proc);
            // A paused process makes nothing now: what it made before tells
            // of its preset, not of how it goes.
            let going = measured.filter(|_| !proc.halted());
            let speed = going.map(|(speed, ..)| speed);
            let made = going.and_then(|(_, of_its_preset, _)| match of_its_preset {
                adaptive::Measured::Exactly(made) => Some(made),
                adaptive::Measured::AtLeast(_) => None,
            });
            let (lead, ahead) = (job.lead_secs(next), job.ahead_of_player(proc, next));
            let (to, expected) = {
                let mut kinds = self.preset_speeds.lock();
                if kinds.len() >= PRESET_KINDS && !kinds.contains_key(&kind) {
                    kinds.retain(|_, speeds| speeds.any(now));
                }
                let speeds = kinds.entry(kind).or_default();
                // As fast as it goes, a process tells what its preset makes
                // only if no other encode ran beside it meanwhile.
                if let Some((_, of_its_preset, at)) = measured
                    && (crowd.alone(at, Pace::STEADY + ADAPT_EVERY)
                        || matches!(of_its_preset, adaptive::Measured::AtLeast(_)))
                {
                    speeds.learn(current, of_its_preset, at);
                }
                // An fMP4 job's preset is that of its init (see
                // [`InitEncoder`]). And nothing waits for a process its player
                // went past, into segments made before (a seek): it is left
                // to end where they begin. Nor is one moved while a request
                // waits for a segment it won't make (a seek): that request
                // restarts it there.
                let pinned = job.init_encoder.lock().is_some();
                let passed = lead < -f64::from(proc.lookahead) * job.plan.segment_seconds;
                if pinned || passed || job.sought_elsewhere(next, proc.lookahead) {
                    continue;
                }
                let ceiling = left.and_then(|left| left.ceiling(sharing, now));
                let going = adaptive::Going {
                    preset: current,
                    speed,
                    made,
                    lead_secs: lead,
                    since_move: moved_at.elapsed(),
                    jobs: sharing,
                    settled: crowd.settled(now),
                    ceiling,
                };
                // A process started quick for a waiting player hands over to
                // the steady preset once its speed is known: what it made
                // before it paused, where it got far enough ahead first (a
                // quick preset on a big computer makes a minute and a half
                // of video in seconds).
                let hand_over = quick && measured.is_some();
                let to = adaptive::decide(speeds, going, now).or_else(|| {
                    hand_over
                        .then(|| adaptive::hand_over(speeds, load, current, moved_at.elapsed(), ahead, ceiling, now))?
                });
                let Some(to) = to else { continue };
                (to, speeds.expect(to, now).map(|alone| alone / f64::from(sharing.max(1))))
            };
            let times = |speed: Option<f64>| speed.map_or("?".into(), |s| format!("{s:.1}"));
            tracing::info!(
                job = %job.id,
                "preset {} → {} ({ahead:.0} s ahead of the player, making {}× real time, {}× expected)",
                adaptive::LADDER[current],
                adaptive::LADDER[to],
                times(measured.map(|(_, of_its_preset, _)| of_its_preset.speed())),
                times(expected)
            );
            if let Some(left) = adaptive::Left::moved(current, to, sharing, now) {
                job.runtime.lock().left = Some(left);
            }
            let Some(old) = guard.take() else { continue };
            let (lookahead, end) = (old.lookahead, old.end);
            let next = old.stop().await;
            // A seek that came while it stopped starts the next process
            // where it asks, as soon as it has the lock: one started here
            // would be stopped again at once.
            if job.sought_elsewhere(next, lookahead) {
                tracing::debug!(job = %job.id, "preset move left to a seek");
            } else if next < end {
                match self.spawn(job, next, Some(to)) {
                    Ok(process) => *guard = Some(process),
                    Err(err) => tracing::warn!(job = %job.id, "could not restart at a new preset: {err:?}"),
                }
            }
            drop(guard);
            job.notify.notify_waiters();
        }
    }

    /// What the next process of `job` does on the GPU with the jobs running
    /// now (see [`crate::share`]), `hardware` when it encodes on the GPU;
    /// `None` when libplacebo doesn't tone map its video.
    fn gpu_share(&self, job: &Job, hardware: bool) -> Option<Share> {
        let need = job.plan.tonemap_need(&job.media)?;
        let others: Vec<Arc<Job>> = self.renditions().into_iter().filter(|j| j.id != job.id).collect();
        let around: f64 =
            others.iter().filter(|j| j.tone_maps_on_gpu()).filter_map(|j| j.plan.tonemap_need(&j.media)).sum();
        let speed = self.ff.caps.tonemap_speed.as_ref();
        let held = self.lessons.lock().holding(need + around, Instant::now());
        let quality = held.cap(job.plan.shared_quality(&self.ff.caps, &job.media, around)?);
        let gpu = share::Gpu {
            engine_shared: hardware && job.plan.decodes_on_shared_engine(),
            behind: held.gpu_behind() || job.plan.tonemapping_falls_behind(speed, &job.media, around),
        };
        // Other programs' work keeps a job from starting to decode on the
        // CPU, not one decoding there from going on: that one stops when
        // the CPU is found with no time to spare.
        let cores = crate::util::processors();
        let decoding = job.runtime.lock().share.is_some_and(|s| s.cpu_decode);
        let cpu = share::Cpu {
            cores,
            decoding: others.iter().map(|j| j.cpu_decode_cores()).sum(),
            software_encodes: others.iter().filter(|j| j.encodes_in_software()).count() as u32,
            foreign: if decoding { 0.0 } else { self.cpu.foreign().unwrap_or(0.0) },
        };
        let takes = job.plan.source_rate(&job.media).map_or(0.0, |(pixels, fps)| share::decode_cores(pixels, fps));
        // Dolby Vision goes to OpenCL where it can, its metadata applied
        // without a frame leaving the GPU, where libplacebo gets them whole
        // through memory, and so does HDR10+, by HDR10's metadata: where the
        // GPU falls behind or the CPU has no time to spare, before Quick
        // Sync's tone mapping and the CPU's decoding. HDR10 goes there from
        // the start. Not once FFmpeg's decoder, whose frames it takes,
        // failed on the GPU, nor once it failed itself.
        let own_decoder_failed = self.own_decoder_failed(job);
        // Quick Sync's own decoder failed on this video: it neither decodes
        // the base layer nor tone maps (it decodes what it tone maps).
        let qsv_decode_failed = job.runtime.lock().qsv_decode_failed;
        // `Plan::opencl_first`: HDR10 from the start, as a job's first
        // choice; not to move one already running on libplacebo (where a
        // latch on OpenCL's or the decoder's failures ran out, say), which
        // would change its picture mid-film.
        let on_libplacebo = job.runtime.lock().share.is_some_and(|s| !s.opencl);
        // Asked first, whatever else holds: a failure libplacebo confirmed
        // since counts against OpenCL here.
        let opencl_failed = job.plan.opencl_could_tonemap() && self.opencl_fails(job);
        let opencl = (gpu.behind || held.cpu_busy || (job.plan.opencl_first() && !on_libplacebo))
            && job.plan.opencl_could_tonemap()
            && !own_decoder_failed
            && !opencl_failed;
        // Where Quick Sync decodes and scales, its scaler tone maps instead,
        // several times cheaper: where the GPU falls behind, and where the
        // CPU has no time to spare for video Quick Sync would decode in its
        // place (Dolby Vision and HDR10+, as their HDR10 base layer).
        let relieved = gpu.behind || (held.cpu_busy && job.plan.quick_sync_would_decode());
        let quick_sync = !opencl
            && !qsv_decode_failed
            && relieved
            && job.plan.quick_sync_could_tonemap(&job.media, self.ff.caps.qsv_tonemap);
        let base_layer = !opencl && !qsv_decode_failed && own_decoder_failed && job.plan.quick_sync_would_decode();
        // Quick Sync decodes what it tone maps, and what it took over;
        // FFmpeg's decoder on the GPU what OpenCL tone maps.
        let cpu_decode = !opencl
            && !quick_sync
            && !base_layer
            && self.cpu_decode.load(Relaxed)
            && !held.cpu_busy
            && share::cpu_decodes(gpu, cpu, takes);
        Some(Share { quality, cpu_decode, quick_sync, base_layer, opencl })
    }

    /// `media` with whether its video stream `stream` carries HDR10's static
    /// metadata, and the brightness it gives ([`MediaStream::hdr10_peak`]),
    /// from its first frames: read once a file and stream (as long as the
    /// file doesn't change), since the server keeps the media info it was
    /// given.
    async fn with_hdr10_metadata(&self, input: &Path, media: &MediaInfo, stream: i64) -> MediaInfo {
        let mut known = media.clone();
        // An address names the version of its media itself.
        let stamp = if crate::source::is_remote(input) {
            Some((0, None))
        } else {
            tokio::fs::metadata(input).await.ok().map(|m| (m.len(), m.modified().ok()))
        };
        let key = (input.to_path_buf(), stream);
        let read_before = stamp.and_then(|stamp| {
            let cache = self.hdr10_metadata.lock();
            cache.get(&key).filter(|(was, _)| *was == stamp).map(|(_, said)| *said)
        });
        let said = match read_before {
            Some(said) => Some(said),
            None => {
                // Only this of what the frames say: the rest stays as the
                // server has it, which is all the file's later jobs get.
                // A read that found no frames (a share that didn't answer in
                // time) leaves it as it was, and the file's next job tries
                // again.
                let mut read = media.clone();
                let found = self.prober.read_first_frames_of(input, &mut read, stream).await;
                let said = read.stream(stream).filter(|_| found).map(|v| (v.hdr10_metadata, v.hdr10_peak));
                if let (Some(stamp), Some(said)) = (stamp, said) {
                    let mut cache = self.hdr10_metadata.lock();
                    // A library's worth, then started again.
                    if cache.len() >= 4096 {
                        cache.clear();
                    }
                    cache.insert(key, (stamp, said));
                }
                said
            }
        };
        let video =
            known.streams.iter_mut().find(|s| s.index == stream && s.kind == pley_transcoder_api::StreamKind::Video);
        if let (Some(video), Some((has, peak))) = (video, said) {
            (video.hdr10_metadata, video.hdr10_peak) = (has, peak);
        }
        known
    }

    /// Whether FFmpeg's own decoder failed on the GPU for `job`'s Dolby
    /// Vision or HDR10+, on this job or on an earlier one's video of the
    /// same kind (some Intel drivers give Direct3D 11 no HEVC). Quick Sync
    /// then decodes the HDR10 base layer for libplacebo in its place, where
    /// there is one ([`Plan::quick_sync_would_decode`]): the CPU would
    /// decode it otherwise, 4K HEVC taking cores of it; the metadata goes
    /// unread, and libplacebo tone maps the HDR10 picture under it.
    fn own_decoder_failed(&self, job: &Job) -> bool {
        if !job.plan.quick_sync_would_decode() && !job.plan.opencl_could_tonemap() {
            return false;
        }
        let Some(key) = job.plan.decode_key(&job.media) else { return false };
        let now = Instant::now();
        let mut failed = self.decode_failed.lock();
        failed.retain(|_, at| now.duration_since(*at) < LATCH_HOLDS);
        if job.runtime.lock().decoded_in_software && failed.insert(key.clone(), now).is_none() {
            tracing::info!(
                job = %job.id,
                "FFmpeg's own decoder failed on the GPU for {key}: Quick Sync decodes the HDR10 base layer of Dolby Vision and HDR10+"
            );
        }
        failed.contains_key(&key)
    }

    /// Whether OpenCL failed to tone map `job`'s HDR, or that of
    /// [`OPENCL_FAILURES`] jobs before it: a driver or an FFmpeg that passed
    /// the start-up test and fails real videos, say. libplacebo tone maps it
    /// then, as planned. The playback counts at once, so that the next jobs
    /// don't each try OpenCL while this one plays on, and no longer once
    /// its next process fails before its first segment too
    /// ([`JobManager::opencl_taken_back`]): an encoder, a decoder or a file
    /// that fails every way isn't OpenCL's doing. Its renditions started
    /// after that take libplacebo too.
    fn opencl_fails(&self, job: &Job) -> bool {
        let now = Instant::now();
        let mut failed = self.opencl_failed.lock();
        failed.retain(|_, at| now.duration_since(*at) < LATCH_HOLDS);
        let given_up = failed.len() >= OPENCL_FAILURES;
        let mut rt = job.runtime.lock();
        let this = rt.opencl_failed;
        // A rendition the playback starts after OpenCL failed one of its
        // others takes libplacebo from its start, as that one went on with:
        // their pictures match, and it doesn't fail the same way first. One
        // already running keeps its tone mapper, as it would its picture.
        let playback = rt.share.is_none() && failed.contains_key(playback_id(job));
        // Counted by the rendition that put the playback there alone, so that
        // another's failure disproved doesn't take back one of its own.
        if this && !rt.opencl_disproved && !given_up && (rt.opencl_counted || !failed.contains_key(playback_id(job))) {
            rt.opencl_counted = true;
            if failed.insert(playback_id(job).to_owned(), now).is_none() {
                let from_here_on =
                    if failed.len() >= OPENCL_FAILURES { ", and every job for the next half hour" } else { "" };
                tracing::warn!(
                    job = %job.id,
                    "OpenCL failed to tone map HDR before its first segment: libplacebo tone maps this job{from_here_on}"
                );
            }
        }
        this || given_up || playback
    }

    /// Takes `job`'s playback out of those OpenCL failed
    /// ([`JobManager::opencl_fails`]) once the process after that failure
    /// failed before its first segment too ([`Runtime::opencl_disproved`]).
    /// Run as each of its processes exits, as [`JobManager::mali_taken_back`].
    fn opencl_taken_back(&self, job: &Job) {
        let mut failed = self.opencl_failed.lock();
        let mut rt = job.runtime.lock();
        if rt.opencl_counted && rt.opencl_disproved {
            rt.opencl_counted = false;
            if failed.remove(playback_id(job)).is_some() {
                tracing::info!(
                    job = %job.id,
                    "libplacebo failed too where OpenCL seemed to: the playback no longer counts against OpenCL"
                );
            }
        }
    }

    /// Whether OpenCL failed to tone map `job`'s HDR on the Mali GPU, or
    /// that of [`OPENCL_FAILURES`] jobs before it: an Arm driver or firmware
    /// that passed the start-up test and fails on real videos, say. The CPU
    /// tone maps it then ([`Plan::without_mali_tonemapping`]).
    fn mali_fails(&self, job: &Job) -> bool {
        if !job.plan.tonemaps_on_mali() {
            return false;
        }
        let now = Instant::now();
        let mut failed = self.opencl_failed.lock();
        failed.retain(|_, at| now.duration_since(*at) < LATCH_HOLDS);
        let mut rt = job.runtime.lock();
        let given_up = failed.len() >= OPENCL_FAILURES;
        let this = rt.mali_failed;
        if this && !given_up {
            rt.mali_counted = true;
            if failed.insert(playback_id(job).to_owned(), now).is_none() {
                let from_here_on =
                    if failed.len() >= OPENCL_FAILURES { ", and every job for the next half hour" } else { "" };
                tracing::warn!(
                    job = %job.id,
                    "OpenCL failed to tone map on the Mali GPU before its first segment: the CPU tone maps this job{from_here_on}"
                );
            }
        }
        this || given_up
    }

    /// Takes `job`'s playback out of those that failed on the Mali GPU
    /// ([`JobManager::mali_fails`]) once its decoder's failure showed the
    /// first was the decoder's too: a file that fails every way isn't the
    /// Mali GPU's doing. Run as each of its processes exits, so a playback
    /// that starts no other process doesn't keep counting.
    fn mali_taken_back(&self, job: &Job) {
        if !job.plan.tonemaps_on_mali() {
            return;
        }
        let mut failed = self.opencl_failed.lock();
        let mut rt = job.runtime.lock();
        if rt.mali_counted && !rt.mali_failed {
            rt.mali_counted = false;
            if failed.remove(playback_id(job)).is_some() {
                tracing::info!(
                    job = %job.id,
                    "Rockchip's decoder failed where the Mali GPU seemed to: the playback no longer counts against the Mali GPU"
                );
            }
        }
    }

    /// What the jobs tone mapping on the GPU now need together (see
    /// [`Plan::tonemap_need`]).
    fn tonemapping_load(&self) -> f64 {
        self.renditions().iter().filter(|j| j.tone_maps_on_gpu()).filter_map(|j| j.plan.tonemap_need(&j.media)).sum()
    }

    /// Learns from the jobs tone mapping on the GPU whether they keep ahead
    /// of their players, once their processes have run a while, each beside
    /// what the others get done (see [`share::verdict`]).
    fn judge(&self) {
        let (load, cpu_busy, now) = (self.tonemapping_load(), self.cpu.busy(), Instant::now());
        // Speeds measured before other jobs ended tell of the load there
        // was, more than there is.
        if !self.tonemapping_settled.lock().for_at_least(load, Pace::STEADY, now) {
            return;
        }
        // What each process making on the GPU gets done (its speed, and the
        // work that is), and those that have run long enough to be judged.
        let mut going = Vec::new();
        for job in self.renditions() {
            let Some(share) = job.runtime.lock().share else { continue };
            let Ok(guard) = job.process.try_lock() else { continue };
            let Some(proc) = guard.as_ref().filter(|p| p.running() && !p.halted()) else { continue };
            let Some(speed) = proc.pace.lock().steady_speed() else { continue };
            let next = proc.next.load(Relaxed);
            let judged = next < proc.end && proc.started.elapsed() >= share::JUDGE_AFTER;
            let work = speed * job.plan.tonemap_need(&job.media).unwrap_or(1.0);
            going.push((job.clone(), share, speed, work, judged.then(|| job.lead_secs(next))));
        }
        let work: Vec<(Share, f64)> = going.iter().map(|g| (g.1, g.3)).collect();
        for (i, (job, share, speed, _, lead_secs)) in going.iter().enumerate() {
            let (share, speed) = (*share, *speed);
            let Some(lead_secs) = *lead_secs else { continue };
            let others = share::others(&work, i);
            let verdict = share::verdict(share::Measured { speed, lead_secs, cpu_busy, others });
            if verdict == share::Verdict::Starved {
                tracing::trace!(
                    job = %job.id,
                    "{speed:.2}× real time, held back by its input: another job tone mapping alike gets {others:.1} times as much done"
                );
            }
            // A job moved off libplacebo learns with the load it would add
            // there, as it is asked whether to go back (`Self::gpu_share`).
            let moved = share.quick_sync || share.opencl;
            let own = if moved { job.plan.tonemap_need(&job.media).unwrap_or(0.0) } else { 0.0 };
            if !self.lessons.lock().learn(verdict, share, load + own, now) {
                continue;
            }
            let opencl = job.plan.opencl_could_tonemap() && !self.opencl_fails(job);
            let learned = match verdict {
                share::Verdict::CpuBound if opencl => {
                    "the CPU has no time to spare: OpenCL tone maps HDR on the GPU".to_owned()
                }
                share::Verdict::CpuBound
                    if job.plan.quick_sync_would_decode()
                        && job.plan.quick_sync_could_tonemap(&job.media, self.ff.caps.qsv_tonemap) =>
                {
                    "the CPU has no time to spare: Quick Sync decodes and tone maps the HDR10 base layer".to_owned()
                }
                share::Verdict::CpuBound => "the CPU has no time to spare: the GPU decodes".to_owned(),
                _ if share.quick_sync => "the GPU falls behind even with Quick Sync tone mapping".to_owned(),
                _ if share.opencl => "the GPU falls behind even with OpenCL tone mapping".to_owned(),
                _ if share.quality == TonemapQuality::Fast && opencl => {
                    "the GPU falls behind even at fast: OpenCL tone maps HDR".to_owned()
                }
                _ if share.quality == TonemapQuality::Fast
                    && job.plan.quick_sync_could_tonemap(&job.media, self.ff.caps.qsv_tonemap) =>
                {
                    "the GPU falls behind even at fast: Quick Sync tone maps".to_owned()
                }
                _ if share.quality == TonemapQuality::Fast => {
                    "the GPU falls behind even at fast: the CPU decodes where it has the cores".to_owned()
                }
                _ => format!("the GPU falls behind at {}: a cheaper quality", share.quality.as_str()),
            };
            tracing::info!(
                job = %job.id,
                "{learned} ({speed:.2}× real time, {lead_secs:.0} s ahead of the player, the CPU {} busy)",
                cpu_busy.map_or("?".into(), |busy| format!("{:.0} %", busy * 100.0))
            );
        }
    }

    /// Moves the jobs tone mapping on the GPU to what its load calls for
    /// now (see [`crate::share`]): at once to less work for the GPU when
    /// another job starts using it, or for the CPU found with no time to
    /// spare, back to more once a job is left alone, has run a while and is
    /// well ahead of its player. Each move restarts ffmpeg where it was,
    /// between two segments.
    async fn share_gpu(self: &Arc<Self>) {
        self.judge();
        let cpu_busy = self.lessons.lock().holding(self.tonemapping_load(), Instant::now()).cpu_busy;
        for job in self.renditions() {
            let (have, hardware) = {
                let rt = job.runtime.lock();
                (rt.share, rt.process.as_ref().is_some_and(|p| p.hardware))
            };
            let Some(have) = have else { continue };
            let Some(want) = self.gpu_share(&job, hardware).filter(|want| !want.same_work(have)) else { continue };
            let Ok(mut guard) = job.process.try_lock() else { continue };
            // A paused process is far ahead already: it moves once it goes on.
            let Some(proc) = guard.as_ref().filter(|p| p.running() && !p.paused()) else { continue };
            let next = proc.next.load(Relaxed);
            if next >= proc.end {
                continue;
            }
            if !have.moves_at_once(want, cpu_busy)
                && (proc.started.elapsed() < share::MORE_AFTER || job.lead_secs(next) < share::MORE_LEAD_SECS)
            {
                continue;
            }
            let decoder = |s: Share| match (s.cpu_decode, s.base_layer) {
                (true, _) => "CPU",
                (false, true) => "Quick Sync",
                (false, false) => "GPU",
            };
            let mapper = |s: Share| match (s.quick_sync, s.opencl) {
                (true, _) => "Quick Sync",
                (false, true) => "OpenCL",
                (false, false) => s.quality.as_str(),
            };
            tracing::info!(
                job = %job.id,
                "the GPU's load changed: tone mapping {} → {}, decoding on the {} → {}",
                mapper(have),
                mapper(want),
                decoder(have),
                decoder(want)
            );
            let preset = job.runtime.lock().preset.map(|(i, _)| i);
            let Some(old) = guard.take() else { continue };
            let end = old.end;
            let next = old.stop().await;
            if next < end {
                match self.spawn(&job, next, preset) {
                    Ok(process) => *guard = Some(process),
                    Err(err) => tracing::warn!(job = %job.id, "could not restart for the GPU's load: {err:?}"),
                }
            }
            drop(guard);
            job.notify.notify_waiters();
        }
    }

    fn spawn(self: &Arc<Self>, job: &Arc<Job>, start: u32, preset: Option<usize>) -> ApiResult<Proc> {
        let plan = &job.plan;
        // Stop before the first segment that is already on disk: ffmpeg would
        // truncate and rewrite it while it may be being served.
        let limit = (start + PROCESS_WINDOW).min(plan.segment_count());
        let end = job.first_ready(start + 1, limit).unwrap_or(limit);
        let planned = plan.encoder();
        let stand_in = plan.software_stand_in(&self.ff);
        // Once the hardware encoder failed the job, the software one takes
        // over; once an fMP4 job has its init, the encoder that made it
        // stays.
        let pinned = job.init_encoder.lock().clone();
        let planned_hw = planned.is_some_and(|e| e.hardware);
        let hardware_failed = job.runtime.lock().hardware_failed;
        let encoder = |hw_slot| {
            restart_encoder(pinned.as_ref(), planned_hw, stand_in.is_some(), hardware_failed, preset, hw_slot)
        };
        let want_hw = planned_hw && encoder(true)?.0 == EncoderChoice::Planned;
        let slot = self
            .slots
            .take(want_hw)
            .ok_or_else(|| ApiError::Busy(format!("all {} transcode slots are in use", self.limits.max_jobs)))?;
        let hw = slot.hw;
        let (choice, preset) = encoder(hw).map_err(|err| match err {
            ApiError::Busy(_) if pinned.is_none() => ApiError::Busy(format!(
                "all {} hardware encoder sessions are in use and no software encoder is available",
                self.limits.max_hw_jobs
            )),
            err => err,
        })?;
        let fallback = choice.stands_in().then_some(stand_in).flatten();
        match (choice, fallback) {
            (EncoderChoice::Retreat, Some(software)) => {
                if job.warn("hardware encoder failed, using software") {
                    let failed = planned.map_or("the hardware encoder", |e| e.name.as_str());
                    tracing::warn!(
                        job = %job.id,
                        "{failed} failed before its first segment: encoding with {} instead",
                        software.name
                    );
                    self.hardware_failed();
                }
            }
            (EncoderChoice::NoSession, _) => {
                job.warn("hardware encoder busy, using software");
            }
            _ => {}
        }

        // What the GPU's load leaves it, and a bitrate the player asked for
        // since: the same plan with them.
        let share = self.gpu_share(job, hw && fallback.is_none());
        let bitrate = *job.bitrate.lock();
        // Quick Sync's own decoder failed on the video: FFmpeg's in its place.
        // Rockchip's: the CPU's.
        let (qsv_decode_failed, rkmpp_decode_failed) = {
            let rt = job.runtime.lock();
            (rt.qsv_decode_failed, rt.rkmpp_decode_failed)
        };
        // OpenCL failed on the Mali GPU, here or on other jobs: the CPU
        // tone maps.
        let mali_off = self.mali_fails(job);
        if mali_off {
            job.warn(MALI_FAILED);
        } else if job.plan.tonemaps_on_mali() {
            // Neither its own failure nor others' keep it off the Mali GPU
            // (any more): no warning of it.
            job.runtime.lock().warnings.retain(|w| w != MALI_FAILED);
        }
        let own_gpu_failed = job.runtime.lock().own_gpu_failed;
        let failed_on_gpu = qsv_decode_failed || rkmpp_decode_failed || mali_off || own_gpu_failed;
        let adjusted = (share.is_some() || bitrate.is_some() || failed_on_gpu).then(|| {
            let mut plan = share.map_or_else(|| plan.clone(), |s| plan.with_share(s));
            if qsv_decode_failed {
                plan = plan.without_quick_sync_decoding();
            }
            if mali_off {
                plan = plan.without_mali_tonemapping();
            }
            if own_gpu_failed {
                plan = plan.without_own_gpu_filters();
            }
            if rkmpp_decode_failed {
                plan = plan.without_rkmpp_decoding();
            }
            if let (Some(kbps), Some(v)) = (bitrate, plan.video.as_mut()) {
                v.bitrate_kbps = kbps;
            }
            plan
        });
        // What kind of encode it is, as it runs: what its preset's speeds
        // are kept under. A process asks for the GPU's decoder again where
        // it couldn't decode this video, and FFmpeg decodes on the CPU again.
        let (kind, kind_on_cpu) = job.encode_kinds(adjusted.as_ref().unwrap_or(plan));
        // The software encoder's preset: the planned one, or the automatic
        // one, which starts fast enough for the player to wait little when
        // nothing is ready ahead.
        let software = planned.is_some() && (!want_hw || fallback.is_some());
        let auto = job.plan.video.as_ref().is_some_and(|v| v.preset == adaptive::AUTO);
        let (chosen, quick) = match preset {
            _ if !(software && auto) => (None, false),
            Some(preset) => (Some(preset), false),
            None => {
                let (preset, quick) = self.start_preset(job, start, kind.as_deref());
                (Some(preset), quick)
            }
        };
        let preset_name = match chosen {
            Some(i) => Some(adaptive::LADDER[i].to_owned()),
            None if software => job.plan.video.as_ref().map(|v| v.preset.clone()),
            None => None,
        };
        let ctx = ArgsContext {
            input: &job.input,
            encoder: fallback,
            relative_split_times: self.ff.segment_times_relative,
            preset: preset_name.as_deref(),
            shader_cache: self.shader_cache.as_deref(),
        };
        let args = adjusted.as_ref().unwrap_or(plan).ffmpeg_args(&ctx, start, end);
        tracing::debug!(job = %job.id, "ffmpeg {}", args.iter().map(|a| a.to_string_lossy()).collect::<Vec<_>>().join(" "));
        // It writes its segments where it runs.
        let place = job.choose_place();
        let mut cmd = self.ff.command();
        cmd.args(&args)
            .current_dir(job.folder(place))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        // A player waits for its first segment (Play, a seek), or it starts
        // ahead of the player (another preset, bitrate or share of the GPU):
        // processes far ahead of their players pause only for the first (see
        // `Job::yields`). Asked by the request itself: early on, a player
        // has every segment made, and a hand-over keeps it waiting for none
        // unless it goes on asking for the one being made (see
        // `Job::ahead_of_player`).
        let awaited = job.is_awaited(|m| m == start);
        let starting = match awaited {
            true => self.background.start_waited(),
            false => self.background.start(),
        };
        let spawned = Instant::now();
        let mut child =
            cmd.spawn().map_err(|err| ApiError::Internal(anyhow::anyhow!("failed to start ffmpeg: {err}")))?;
        Metrics::inc(&self.metrics.processes_started);
        let (Some(stdout), Some(stderr)) = (child.stdout.take(), child.stderr.take()) else {
            return Err(ApiError::Internal(anyhow::anyhow!("ffmpeg pipes unavailable")));
        };

        let start_ms = plan.boundaries[start as usize];
        let generation = {
            let mut rt = job.runtime.lock();
            rt.generation += 1;
            if rt.started_any {
                rt.restarts += 1;
            }
            rt.started_any = true;
            rt.state = JobState::Running;
            rt.encoder_override = fallback.cloned();
            rt.preset = chosen.map(|i| (i, Instant::now()));
            rt.quick = quick;
            rt.kind = kind;
            rt.kind_on_cpu = kind_on_cpu;
            rt.decodes_on_quick_sync_again(&job.plan, share);
            rt.share = share;
            rt.mali_off = mali_off;
            rt.process = Some(ProcessStatus {
                pid: child.id(),
                start_segment: start,
                started_at_ms: now_ms(),
                out_time_ms: start_ms,
                hardware: hw,
                preset: preset_name.clone(),
                ..Default::default()
            });
            rt.generation
        };

        let next = Arc::new(AtomicU32::new(start));
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let pace = Arc::new(Mutex::new(Pace::default()));
        let (pause_tx, mut pause_rx) = watch::channel(false);
        let pause_tx = Arc::new(pause_tx);
        let made = SegmentsMade {
            job: job.clone(),
            place,
            next: next.clone(),
            spawned,
            // A move to another preset isn't what a request's restart
            // costs, whoever asks for its first segment meanwhile.
            awaited: awaited && preset.is_none(),
            starting: Some(starting),
            metrics: self.metrics.clone(),
            pause: pause_tx.clone(),
            count: 0,
        };
        // Why its output couldn't be used, when that stopped it.
        let reason = Arc::new(Mutex::new(None));
        let lister = if job.fmp4() {
            let encoder = InitEncoder {
                hardware: hw && fallback.is_none(),
                stand_in: fallback.map(|e| e.name.clone()),
                preset: chosen,
            };
            tokio::spawn(read_fragments(stdout, start, end, generation, encoder, made, reason.clone()))
        } else {
            tokio::spawn(async move {
                read_segment_list(stdout, made).await;
                None
            })
        };
        tokio::spawn(read_progress(job.clone(), stderr, start_ms, tail.clone(), pace.clone(), generation));

        let (exit_tx, exit_rx) = watch::channel(false);
        let (kill_tx, mut kill_rx) = oneshot::channel::<()>();
        let metrics = self.metrics.clone();
        let manager = Arc::downgrade(self);
        let job_ref = job.clone();
        let next_ref = next.clone();
        let pace_ref = pace.clone();
        let background = self.background.clone();
        let suspended_flag = Arc::new(AtomicBool::new(false));
        let suspended_ref = suspended_flag.clone();
        tokio::spawn(async move {
            // What was done to it: Windows counts suspensions.
            let mut suspended = false;
            // Paused far ahead of its player (see `PAUSE_AHEAD`).
            let mut far_ahead = false;
            let mut changes = background.changes();
            let waited = loop {
                // While another player waits for a start, it pauses too
                // when far enough ahead of its own (see `Job::yields`).
                let someone_waits = background.waited();
                let yields = someone_waits && job_ref.yields(next_ref.load(Relaxed));
                let on = far_ahead || yields;
                // Between polls of `wait`: the pid is still the child's.
                if on != suspended && background::pause(&child, on) {
                    suspended = on;
                    suspended_ref.store(on, Relaxed);
                    if !on {
                        pace_ref.lock().went_on();
                    }
                    tracing::debug!(
                        job = %job_ref.id,
                        "ffmpeg {}",
                        match (on, far_ahead) {
                            (true, true) => "paused: far enough ahead of the player",
                            (true, false) => "paused: another player waits for a start",
                            (false, _) => "resumed",
                        }
                    );
                }
                tokio::select! {
                    status = child.wait() => break Some(status),
                    _ = &mut kill_rx => break None,
                    Ok(()) = pause_rx.changed() => far_ahead = *pause_rx.borrow_and_update(),
                    Ok(()) = changes.changed() => {}
                    // A start lasts a while at most, its own player may come
                    // closer, and one bursting ahead gets far enough to yield.
                    () = tokio::time::sleep(YIELD_LOOK), if someone_waits => {}
                }
            };
            let (status, killed) = match waited {
                Some(status) => (status, false),
                None => {
                    let _ = child.start_kill();
                    (child.wait().await, true)
                }
            };
            // Every segment it listed is ready (edited, when it needs it)
            // before the process counts as gone: a request coming then
            // must not start another one that writes them again. An fMP4
            // process's last segment ends with its output: made when it
            // ended well, else gone.
            if let Some(pending) = lister.await.ok().flatten() {
                let ended_well = !killed && status.as_ref().is_ok_and(ExitStatus::success) && reason.lock().is_none();
                if !ended_well {
                    pending.discard().await;
                } else if let Err(err) = pending.commit().await {
                    *reason.lock() = Some(format!("a segment couldn't be written: {err}"));
                }
            }
            drop(slot);
            let at = next_ref.load(Relaxed);
            let reason = reason.lock().take();
            if job_ref.on_exit(generation, end, at, status, killed, reason, &tail, &metrics) && place == Place::Memory {
                // The segment it was making, half made, takes no memory.
                job_ref.drop_unmade(at, generation);
            }
            if let Some(manager) = manager.upgrade() {
                manager.mali_taken_back(&job_ref);
                manager.opencl_taken_back(&job_ref);
            }
            let _ = exit_tx.send(true);
            job_ref.notify.notify_waiters();
        });

        Ok(Proc {
            start,
            end,
            place,
            started: Instant::now(),
            next,
            lookahead: job.segments_in(LOOKAHEAD),
            pace,
            exited: exit_rx,
            kill: Some(kill_tx),
            pause: pause_tx,
            suspended: suspended_flag,
        })
    }

    pub async fn remove(&self, id: &str) -> bool {
        let Some(job) = self.jobs.lock().remove(id) else { return false };
        for rendition in job.renditions() {
            rendition.closed.store(true, Relaxed);
            if let Some(p) = rendition.process.lock().await.take() {
                p.stop().await;
            }
            // Wake waiting requests so they fail now instead of at their timeout.
            rendition.notify.notify_waiters();
            if let Some(memory) = &rendition.memory {
                memory.release();
            }
        }
        // The variants' folders with it.
        remove_dir_with_retry(&job.dir).await;
        if let Some(store) = self.memory.get() {
            remove_dir_with_retry(&store.root().join(id)).await;
        }
        tracing::info!(job = %id, "job removed");
        true
    }

    pub fn spawn_reaper(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(ADAPT_EVERY);
            let reap_every = (REAP_EVERY.as_secs_f64() / ADAPT_EVERY.as_secs_f64()).round() as u32;
            for n in (0..reap_every).cycle() {
                tick.tick().await;
                let Some(mgr) = weak.upgrade() else { break };
                if n == 0 {
                    mgr.reap().await;
                } else {
                    mgr.adapt().await;
                }
            }
        });
    }

    /// The rendition to move to disk, when memory runs short
    /// ([`memory::short`]): of those whose segments go to memory, the one
    /// with most there.
    fn memory_victim(&self) -> Option<Arc<Job>> {
        if !self.memory.get()?.short() {
            return None;
        }
        self.renditions()
            .into_iter()
            .filter_map(|job| {
                let memory = job.memory.as_ref()?;
                let bytes = memory.lease.lock().is_some().then(|| memory.bytes.load(Relaxed))?;
                Some((bytes, job))
            })
            .max_by_key(|(bytes, _)| *bytes)
            .map(|(_, job)| job)
    }

    /// When memory runs short, moves a rendition to disk (one a look, see
    /// [`JobManager::memory_victim`]): its reservation goes, and a process
    /// writing to memory starts again on disk where it was (a paused one,
    /// far ahead, at the next request). What it made stays where it is,
    /// served from there until pruned.
    async fn relieve_memory(self: &Arc<Self>) {
        let Some(job) = self.memory_victim() else { return };
        let Ok(mut guard) = job.process.try_lock() else { return };
        if let Some(memory) = &job.memory {
            memory.lease.lock().take();
        }
        tracing::info!(job = %job.id, "memory runs short: its segments go to disk from now on");
        let Some(old) = guard.take_if(|p| p.running() && p.place == Place::Memory) else { return };
        let (end, paused) = (old.end, old.paused());
        let next = old.stop().await;
        if !paused && next < end {
            let preset = job.runtime.lock().preset.map(|(i, _)| i);
            match self.spawn(&job, next, preset) {
                Ok(process) => *guard = Some(process),
                Err(err) => tracing::warn!(job = %job.id, "could not go on on disk: {err:?}"),
            }
        }
        drop(guard);
        job.notify.notify_waiters();
    }

    async fn reap(self: &Arc<Self>) {
        // Reads /proc on Linux: a few hundred small files on a busy computer.
        let mgr = self.clone();
        let _ = tokio::task::spawn_blocking(move || {
            mgr.cpu.sample();
            mgr.memory_available.store(memory::available().unwrap_or(u64::MAX), Relaxed);
        })
        .await;
        self.adapt().await;
        self.share_gpu().await;
        self.relieve_memory().await;
        let now = now_ms();
        for job in self.list() {
            // A job is asked for whichever rendition its player takes.
            let idle = now - job.last_access_ms.load(Relaxed);
            if idle > JOB_EXPIRE_MS {
                tracing::info!(job = %job.id, "job expired after {}s idle", idle / 1000);
                self.remove(&job.id).await;
                continue;
            }
            for job in job.renditions() {
                let idle = now - job.last_access_ms.load(Relaxed);
                if idle > PROCESS_IDLE_MS
                    && let Ok(mut guard) = job.process.try_lock()
                    && guard.as_ref().is_some_and(Proc::running)
                {
                    tracing::debug!(job = %job.id, "stopping idle ffmpeg process");
                    if let Some(p) = guard.take() {
                        p.stop().await;
                    }
                }
                if let Ok(guard) = job.process.try_lock()
                    && let Some(p) = guard.as_ref().filter(|p| p.running())
                {
                    job.pace_lead(p);
                }
                let pruned = job.clone();
                let _ = tokio::task::spawn_blocking(move || pruned.prune()).await;
            }
        }
    }

    /// FFmpeg as detected, for live channels ([`crate::live`]).
    pub fn ffmpeg(&self) -> Arc<Ffmpeg> {
        self.ff.clone()
    }

    /// Stop every job (concurrently) and refuse new ones.
    pub async fn shutdown(&self) {
        self.closed.store(true, Relaxed);
        let ids: Vec<String> = self.jobs.lock().keys().cloned().collect();
        futures::future::join_all(ids.iter().map(|id| self.remove(id))).await;
    }
}

/// Stops the job's process, if it runs: what it made stays.
fn park(job: Arc<Job>) {
    tokio::spawn(async move {
        if let Some(p) = job.process.lock().await.take() {
            p.stop().await;
            tracing::debug!(job = %job.id, "stopped: its player took another rendition");
        }
    });
}

/// Registers a request as waiting for a segment for as long as it lives.
struct Waiting<'a> {
    job: &'a Job,
    n: u32,
}

impl<'a> Waiting<'a> {
    fn register(job: &'a Job, n: u32) -> Self {
        job.waiting.lock().push(n);
        Self { job, n }
    }
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        let mut waiting = self.job.waiting.lock();
        if let Some(i) = waiting.iter().position(|&m| m == self.n) {
            waiting.swap_remove(i);
        }
        drop(waiting);
        // A request held back for this one (see `ensure_producing`), now
        // gone (served, or aborted by its player), looks again right away
        // rather than at its next timer tick.
        self.job.notify.notify_waiters();
    }
}

impl Job {
    fn new(
        id: String,
        request: JobRequest,
        media: Arc<MediaInfo>,
        plan: Plan,
        input: PathBuf,
        dir: PathBuf,
        start_segment: u32,
    ) -> Job {
        let count = plan.segment_count() as usize;
        Job {
            id,
            request,
            media,
            plan,
            input,
            dir,
            created_at_ms: now_ms(),
            last_access_ms: AtomicI64::new(now_ms()),
            last_requested: AtomicU32::new(start_segment),
            ready: Mutex::new(vec![None; count]),
            ready_count: AtomicU32::new(0),
            waiting: Mutex::default(),
            closed: AtomicBool::new(false),
            started: AtomicBool::new(false),
            notify: Notify::new(),
            process: tokio::sync::Mutex::new(None),
            runtime: Mutex::new(Runtime::default()),
            served_segments: AtomicU64::new(0),
            served_bytes: AtomicU64::new(0),
            variants: Vec::new(),
            prefix: String::new(),
            active: AtomicU32::new(0),
            bitrate: Mutex::new(None),
            memory: None,
            init: Mutex::new(None),
            init_encoder: Mutex::new(None),
        }
    }

    /// The job and its lower renditions, highest first: rendition `k` is
    /// `[k]`.
    pub fn renditions(self: &Arc<Self>) -> Vec<Arc<Job>> {
        std::iter::once(self.clone()).chain(self.variants.iter().cloned()).collect()
    }

    /// Rendition `k`: the job itself (0), or one of its variants.
    fn rendition(self: &Arc<Self>, k: usize) -> ApiResult<Arc<Job>> {
        match k.checked_sub(1) {
            None => Ok(self.clone()),
            Some(i) => self.variants.get(i).cloned().ok_or_else(|| ApiError::NotFound(format!("no rendition {k}"))),
        }
    }

    /// Rendition `k`, the one its player takes from now on: the others stop
    /// making segments (those made stay, for when it comes back). With the
    /// one it took before.
    fn activate(self: &Arc<Self>, k: usize) -> ApiResult<(Arc<Job>, usize)> {
        let rendition = self.rendition(k)?;
        self.touch();
        let before = self.active.swap(k as u32, Relaxed) as usize;
        if before != k {
            tracing::info!(job = %self.id, "the player moved from rendition {before} to {k}");
            for (i, other) in self.renditions().into_iter().enumerate() {
                if i != k {
                    park(other);
                }
            }
        }
        Ok((rendition, before))
    }

    /// Whether its segments are fragmented MP4 (see [`crate::fmp4`]).
    pub fn fmp4(&self) -> bool {
        self.plan.segment_format == SegmentFormat::Fmp4
    }

    fn has_init(&self) -> bool {
        self.init.lock().is_some()
    }

    /// Where an fMP4 job's `init.mp4` is: always on disk, a few kilobytes
    /// that players fetch once and must find again for as long as it plays.
    fn init_path(&self) -> PathBuf {
        self.dir.join("init.mp4")
    }

    /// The initialization segment a process of this fMP4 job wrote
    /// (`generation`): the first one's is kept as `init.mp4`, and every
    /// later one must be the same, byte for byte. Players fetch it once and
    /// decode every segment with it: segments made with another (another
    /// encoder or its settings) wouldn't play. The first one's `encoder`
    /// makes every later process's video ([`restart_encoder`]). Why not,
    /// when it isn't the same.
    fn store_init(&self, bytes: &[u8], generation: u64, encoder: &InitEncoder) -> Result<(), String> {
        let mut init = self.init.lock();
        if let Some(kept) = init.as_deref() {
            if kept == bytes {
                return Ok(());
            }
            tracing::warn!(
                job = %self.id,
                "process {generation} wrote another init segment ({} bytes, {} kept): it stops",
                bytes.len(),
                kept.len()
            );
            return Err("the init segment changed after a restart (encoder settings differ)".into());
        }
        // Small: written under the lock, so no two processes write it at once.
        let part = self.dir.join(format!("init.mp4.p{generation}"));
        let written = std::fs::write(&part, bytes).and_then(|()| std::fs::rename(&part, self.init_path()));
        if let Err(err) = written {
            let _ = std::fs::remove_file(&part);
            return Err(format!("the init segment couldn't be written: {err}"));
        }
        *init = Some(Arc::from(bytes));
        *self.init_encoder.lock() = Some(encoder.clone());
        drop(init);
        self.notify.notify_waiters();
        Ok(())
    }

    pub fn touch(&self) {
        self.last_access_ms.store(now_ms(), Relaxed);
    }

    /// Whether a process of this job is tone mapping with libplacebo now:
    /// not one moved to Quick Sync's scaler or to OpenCL, which leaves
    /// libplacebo nothing of it to do.
    fn tone_maps_on_gpu(&self) -> bool {
        let rt = self.runtime.lock();
        rt.state == JobState::Running
            && rt.process.is_some()
            && self.plan.tone_maps_with_libplacebo()
            && !rt.share.is_some_and(|s| s.quick_sync || s.opencl)
    }

    /// Whether a process of this job is encoding video in software now.
    fn encodes_in_software(&self) -> bool {
        let rt = self.runtime.lock();
        rt.state == JobState::Running
            && rt.process.as_ref().is_some_and(|p| !p.hardware)
            && self.plan.video.as_ref().is_some_and(|v| !v.copy)
    }

    /// Whether the latest process (its runtime `rt`) took its frames from
    /// Quick Sync's own decoder: as planned ([`Plan::decodes_on_quick_sync`]),
    /// or as its share moved it there (Quick Sync's tone mapping, or the
    /// base layer it decodes).
    fn quick_sync_decoded(&self, rt: &Runtime) -> bool {
        rt.share.is_some_and(|s| s.quick_sync || s.base_layer)
            || rt.share.map_or_else(|| self.plan.clone(), |s| self.plan.with_share(s)).decodes_on_quick_sync()
    }

    /// The cores a process of this job takes decoding its video on the CPU
    /// now (see [`share::decode_cores`]): none when the GPU decodes it.
    fn cpu_decode_cores(&self) -> f64 {
        let rt = self.runtime.lock();
        let planned =
            self.plan.video.as_ref().is_some_and(|v| v.pipeline == Pipeline::Software && v.hw_decode.is_none());
        let failed = rt.decoded_in_software && !rt.quick_sync_decodes(&self.plan);
        let on_cpu = planned || failed || rt.share.is_some_and(|s| s.cpu_decode);
        match self.plan.source_rate(&self.media) {
            Some((pixels, fps)) if on_cpu && rt.state == JobState::Running && rt.process.is_some() => {
                share::decode_cores(pixels, fps)
            }
            _ => 0.0,
        }
    }

    /// The wait for segment `n` from process `p`, which will produce it, when
    /// restarting at `n` is quicker, so the request doesn't wait. A restart
    /// skips the segments before `n` (a skip forward, past a whole segment
    /// at least), and starts quick on the automatic preset; for the segment
    /// being made and the one after, it is quicker only when the read rate
    /// holds the process back: past its burst, going at that rate (the
    /// encoder isn't what limits it), so slower than a new process with a
    /// burst of its own. A player that fetches two at once may ask for the
    /// one after first, and would have the process restarted for it and
    /// again for the one before. And only when the wait is longer than a
    /// restart costs this job, and no other request waits for a segment the
    /// process is about to make (players that fetch several at once).
    fn restart_wait(&self, p: &Proc, n: u32) -> Option<Duration> {
        let bounds = &self.plan.boundaries;
        let next = p.next.load(Relaxed) as usize;
        let n = n as usize;
        if n < next || n + 1 >= bounds.len() || next + 1 >= bounds.len() {
            return None;
        }
        // A process that stands still (its input stopped coming: a disk
        // waking, a share that hangs) has no wait to count: the request
        // waits for it, as long as any request waits for a segment.
        let speed = p.pace.lock().speed().filter(|speed| *speed > 0.0)?;
        let held = self.plan.throttle
            && bounds[next] - bounds[p.start as usize] >= READRATE_BURST_MS
            && (speed - READRATE).abs() <= READRATE * 0.1;
        if n <= next + 1 && !held {
            return None;
        }
        // Up to the end of `n`, from halfway through the one being made.
        let media_ms = (bounds[n + 1] - bounds[next]) - (bounds[next + 1] - bounds[next]) / 2;
        let wait = Duration::from_secs_f64(media_ms.max(0) as f64 / 1000.0 / speed);
        let restart = {
            let rt = self.runtime.lock();
            rt.start_cost? + rt.stop_cost.unwrap_or(STOP_COST)
        };
        let others = self.is_awaited(|m| m as usize != n && p.will_produce(m));
        (wait > restart && !others).then_some(wait)
    }

    /// Throttling (see [`PAUSE_AHEAD`]): pauses process `p` once it is far
    /// enough ahead of the player, and resumes it when the player comes
    /// closer. Never while a request waits for a segment it is to make.
    fn pace_lead(&self, p: &Proc) {
        let next = p.next.load(Relaxed);
        if !self.plan.throttle || next >= p.end {
            return;
        }
        let lead = self.lead_secs(next);
        let awaited = self.is_awaited(|m| p.will_produce(m));
        let ahead = if p.paused() { RESUME_AHEAD } else { PAUSE_AHEAD };
        let on = !awaited && lead >= ahead.as_secs_f64();
        if p.set_paused(on) {
            tracing::debug!(job = %self.id, "{} {lead:.0} s ahead of the player", if on { "pausing" } else { "resuming" });
            // Paused, it makes nothing: no speed, rather than the last one.
            if on && let Some(process) = self.runtime.lock().process.as_mut() {
                process.speed = None;
            }
        }
    }

    /// What process `p` was last measured to make at its preset (see
    /// [`adaptive::Measured`]): over its last 4 s, over its last 20 s (4 s
    /// of film take a third more or less than the next), and when. It goes
    /// as fast as the computer makes it unless FFmpeg's read rate holds it,
    /// which works like this (`readrate_sleep` in FFmpeg's
    /// `ffmpeg_demux.c`): the first 120 s of video are read freely. Past
    /// them, a process may have read as much video as time has gone by
    /// since it started, and those 120 s: at that limit it is held to real
    /// time. Behind the limit (it is slower than that, or was paused), it
    /// is held to twice real time until it reaches it, counted from when it
    /// last fell further behind than it had been: paused again before it
    /// caught up, it reads freely for a while. An FFmpeg without
    /// `-readrate_catchup` reads freely there. A speed under what holds it
    /// is the computer's, and one over it is at least what the preset
    /// makes.
    fn measured(&self, p: &Proc) -> Option<(adaptive::Measured, adaptive::Measured, Instant)> {
        use adaptive::Measured::{AtLeast, Exactly};
        let (speed, steady, at, out_ms) = p.pace.lock().latest()?;
        let made_ms = out_ms - self.plan.boundaries.get(p.start as usize).copied()?;
        let held_to = if !self.plan.throttle || made_ms <= READRATE_BURST_MS - HELD_WITHIN_MS {
            f64::INFINITY
        } else {
            let running_ms = at.saturating_duration_since(p.started).as_secs_f64() * 1000.0;
            let limit_ms = READRATE_BURST_MS as f64 + running_ms * READRATE;
            match (made_ms as f64) < limit_ms - HELD_WITHIN_MS as f64 {
                true if self.plan.catchup => READRATE_CATCHUP,
                true => f64::INFINITY,
                false => READRATE,
            }
        };
        // FFmpeg keeps to the read rate within a hundredth.
        let told = |speed: f64| if speed < held_to * 0.97 { Exactly(speed) } else { AtLeast(speed) };
        Some((told(speed), told(steady), at))
    }

    /// Whether a process at segment `next` pauses while another player
    /// waits for a start ([`Background::start_waited`]), so that start has
    /// the processor: it has more video ready past the segment its own
    /// player asked for last than that start lasts at most
    /// ([`background::MAX_START`]), on top of what that player fetched.
    fn yields(&self, next: u32) -> bool {
        self.plan.throttle && self.lead_secs(next) >= background::MAX_START.as_secs_f64()
    }

    /// Whether a request waits for a segment that isn't made and that a
    /// process at segment `next` won't make soon (`lookahead` segments
    /// ahead at most, see [`Proc::will_produce`]): a seek, which restarts
    /// the process where it asks.
    fn sought_elsewhere(&self, next: u32, lookahead: u32) -> bool {
        let waiting = self.waiting.lock().clone();
        waiting.into_iter().any(|m| (m < next || m > next + lookahead) && !self.is_ready(m))
    }

    /// Whether a process at segment `next` is far enough ahead of the
    /// player to pause (see [`PAUSE_AHEAD`]), and no request waits for a
    /// segment it has yet to make.
    fn far_ahead(&self, next: u32) -> bool {
        self.plan.throttle && self.lead_secs(next) >= PAUSE_AHEAD.as_secs_f64() && !self.is_awaited(|m| m >= next)
    }

    /// How many of this job's segments last `span` (at least one).
    fn segments_in(&self, span: Duration) -> u32 {
        (span.as_secs_f64() / self.plan.segment_seconds).round().max(1.0) as u32
    }

    /// Seconds of video ready past the segment the player asked for last,
    /// with `next` the first segment not ready (negative: it is waiting).
    fn lead_secs(&self, next: u32) -> f64 {
        let asked = self.last_requested.load(Relaxed);
        (f64::from(next) - f64::from(asked) - 1.0) * self.plan.segment_seconds
    }

    /// Seconds of video ready past where the player can be, with process
    /// `p` at segment `next`: more than [`Self::lead_secs`] says early in
    /// the process, while the player asks for each segment as it comes. The
    /// player was at most a segment into where `p` started, and has played
    /// since at [`FASTEST_PLAYBACK`] at most. One that asks for the segment
    /// being made, or for the one after it with it (FFmpeg's HLS reader
    /// fetches two at once), is taken to have all that was made before:
    /// with a buffer longer than the read rate's burst it asks so for as
    /// long as it plays. A skip forward that lands on one of those two is
    /// taken for it, and may wait for a hand-over once. A request further
    /// on is a skip forward: nothing hands over while that player waits.
    fn ahead_of_player(&self, p: &Proc, next: u32) -> f64 {
        let lead = self.lead_secs(next);
        if self.last_requested.load(Relaxed) > next.saturating_add(1) {
            return lead;
        }
        let made = f64::from(next.saturating_sub(p.start + 1)) * self.plan.segment_seconds;
        lead.max(made - FASTEST_PLAYBACK * p.started.elapsed().as_secs_f64())
    }

    /// [`Self::segment_path`] of segment `n`, made and handed out, saying
    /// how long the first took from the job's creation: how long a
    /// playback waited for its picture, but for the player's own part.
    fn first_out(&self, n: u32) -> PathBuf {
        if !self.started.swap(true, Relaxed) {
            let waited = (now_ms() - self.created_at_ms).max(0);
            tracing::info!(job = %self.id, "first segment ({n}) out {waited} ms after the job was made");
        }
        self.segment_path(n)
    }

    /// Where segment `n` is, when made; else where it would be on disk.
    pub fn segment_path(&self, n: u32) -> PathBuf {
        let place = self.ready.lock().get(n as usize).copied().flatten();
        self.path_in(place.unwrap_or(Place::Disk), n)
    }

    fn path_in(&self, place: Place, n: u32) -> PathBuf {
        self.folder(place).join(format!("{n}.{}", self.plan.segment_format.extension()))
    }

    /// Where process `generation` writes fMP4 segment `n` in `place` until
    /// it is whole: a process stopped long ago, still going, writes its own.
    fn part_path(&self, place: Place, n: u32, generation: u64) -> PathBuf {
        self.folder(place).join(format!("{n}.m4s.p{generation}"))
    }

    /// The folder segments made in `place` are in.
    fn folder(&self, place: Place) -> &Path {
        match (place, &self.memory) {
            (Place::Memory, Some(memory)) => &memory.dir,
            _ => &self.dir,
        }
    }

    /// Where a process starting now makes its segments: in memory when the
    /// job asked for it and has its reservation, or gets one now; else on
    /// disk.
    fn choose_place(&self) -> Place {
        let Some(memory) = &self.memory else { return Place::Disk };
        let mut lease = memory.lease.lock();
        if lease.is_none() {
            *lease = memory.store.lease(memory.want);
            if lease.is_none() {
                tracing::debug!(job = %self.id, "no room in memory: segments go to disk");
            }
        }
        if lease.is_some() { Place::Memory } else { Place::Disk }
    }

    fn is_ready(&self, n: u32) -> bool {
        self.ready.lock().get(n as usize).is_some_and(Option::is_some)
    }

    /// First ready segment in `[from, to)`.
    fn first_ready(&self, from: u32, to: u32) -> Option<u32> {
        let ready = self.ready.lock();
        (from..to).find(|&n| ready.get(n as usize).is_some_and(Option::is_some))
    }

    /// Whether any request is waiting for a segment matching `pred`.
    fn is_awaited(&self, pred: impl Fn(u32) -> bool) -> bool {
        self.waiting.lock().iter().any(|&m| pred(m))
    }

    /// Marks segment `n` ready in `place`, without waking anyone: see
    /// [`segment_written`].
    fn mark_ready(&self, n: u32, place: Place) {
        // What it takes in memory (a tmpfs answers at once).
        let bytes = match (place, &self.memory) {
            (Place::Memory, Some(_)) => std::fs::metadata(self.path_in(place, n)).map_or(0, |m| m.len()),
            _ => 0,
        };
        let mut ready = self.ready.lock();
        if let Some(slot) = ready.get_mut(n as usize)
            && slot.is_none()
        {
            *slot = Some(place);
            self.ready_count.fetch_add(1, Relaxed);
            if let (Some(memory), true) = (&self.memory, bytes > 0) {
                memory.bytes.fetch_add(bytes, Relaxed);
                memory.store.added(bytes);
            }
        }
    }

    /// Adds `message` to the job's warnings: whether it is a new one.
    fn warn(&self, message: &str) -> bool {
        let mut rt = self.runtime.lock();
        let new = !rt.warnings.iter().any(|w| w == message);
        if new {
            rt.warnings.push(message.to_owned());
        }
        new
    }

    /// The GPU couldn't decode the video: the CPU does, which the job says.
    fn decoded_in_software(&self) {
        self.runtime.lock().decoded_in_software = true;
        if self.warn(GPU_DECODING_FAILED) {
            tracing::warn!(job = %self.id, "hardware decoding failed: decoding on the CPU");
        }
    }

    /// FFmpeg said process `generation` couldn't decode the video on the
    /// GPU ([`Job::decoded_in_software`]). Where that is the latest
    /// process, its preset's speeds are kept under its kind on the CPU from
    /// then on: it says so as its decoder starts, before anything is
    /// measured. One stopped since changes no other's kind.
    fn gpu_decoding_failed(&self, generation: u64) {
        {
            let mut guard = self.runtime.lock();
            let rt = &mut *guard;
            if rt.generation == generation && rt.kind != rt.kind_on_cpu {
                rt.fell_back = std::mem::replace(&mut rt.kind, rt.kind_on_cpu.clone());
            }
        }
        self.decoded_in_software();
    }

    /// What kind of software encode a process of this job running `plan` is
    /// ([`Plan::encode_kind`]), and its kind once FFmpeg decodes the video
    /// on the CPU in the GPU's place ([`Plan::without_gpu_decoding`]): the
    /// latter from the start where an earlier process of that kind did
    /// ([`Runtime::fell_back`]).
    fn encode_kinds(&self, plan: &Plan) -> (Option<String>, Option<String>) {
        let kind = plan.encode_kind(&self.media);
        let on_cpu = plan.without_gpu_decoding().encode_kind(&self.media);
        if kind.is_some() && kind == self.runtime.lock().fell_back {
            return (on_cpu.clone(), on_cpu);
        }
        (kind, on_cpu)
    }

    pub fn record_served(&self, bytes: u64) {
        self.served_segments.fetch_add(1, Relaxed);
        self.served_bytes.fetch_add(bytes, Relaxed);
    }

    /// Process `generation` exited, at segment `next` of those it was to
    /// make up to `end`: whether it is the latest one (none started since).
    /// With a `reason` its output couldn't be used for (an fMP4 process's),
    /// it failed, for that reason rather than what FFmpeg said last.
    #[allow(clippy::too_many_arguments)]
    fn on_exit(
        &self,
        generation: u64,
        end: u32,
        next: u32,
        status: std::io::Result<ExitStatus>,
        killed: bool,
        reason: Option<String>,
        tail: &Mutex<VecDeque<String>>,
        metrics: &Metrics,
    ) -> bool {
        let success = status.as_ref().is_ok_and(ExitStatus::success) && reason.is_none();
        tracing::debug!(job = %self.id, "ffmpeg exited at segment {next} (killed: {killed}, success: {success})");
        let mut rt = self.runtime.lock();
        if rt.generation != generation {
            // Stopped long ago, gone at last: the job is the running one's.
            return false;
        }
        let process = rt.process.take();
        // The CPU's tone mapping made segments where the Mali GPU's failed:
        // that failure was the Mali GPU's own.
        if rt.mali_failed && rt.mali_off && process.as_ref().is_some_and(|p| next > p.start_segment) {
            rt.mali_confirmed = true;
        }
        // The process after OpenCL's failure, tone mapping as planned,
        // failing before it made anything too shows the fault was elsewhere
        // (the encoder, the decoder, the file), as every HDR10 job's first
        // process on Intel's GPU tone maps on OpenCL (`Plan::opencl_first`):
        // the playback no longer counts against OpenCL
        // (`JobManager::opencl_taken_back`). Not Quick Sync's tone mapping,
        // which a job takes after OpenCL where the GPU falls behind or the
        // CPU has no time to spare: it fails on the same driver as OpenCL
        // may, which says nothing of it.
        if rt.opencl_failed
            && !killed
            && !success
            && !rt.share.is_some_and(|s| s.opencl || s.quick_sync)
            && process.as_ref().is_some_and(|p| next == p.start_segment)
        {
            rt.opencl_disproved = true;
        }
        if killed {
            rt.state = JobState::Idle;
        } else if success {
            rt.state = if end >= self.plan.segment_count() { JobState::Finished } else { JobState::Idle };
        } else {
            Metrics::inc(&metrics.process_failures);
            if rt.state != JobState::Failed {
                Metrics::inc(&metrics.jobs_failed);
            }
            let lines: Vec<String> = tail.lock().iter().cloned().collect();
            let message = if let Some(reason) = reason {
                reason
            } else if lines.is_empty() {
                match &status {
                    Ok(s) => format!("ffmpeg exited with {s}"),
                    Err(e) => format!("ffmpeg could not be awaited: {e}"),
                }
            } else {
                lines[lines.len().saturating_sub(4)..].join(" | ")
            };
            tracing::warn!(job = %self.id, "ffmpeg failed at segment {next}: {message}");
            rt.last_error = Some(message);
            rt.state = JobState::Failed;
            let made_nothing = process.as_ref().is_some_and(|p| next == p.start_segment);
            if made_nothing && !rt.opencl_failed && rt.share.is_some_and(|s| s.opencl) {
                // OpenCL's tone mapping failing before it made anything is
                // taken for its own failure, not the encoder's or the
                // video's: the next process tone maps as planned, and this
                // one doesn't count against the segment.
                rt.opencl_failed = true;
            } else if made_nothing
                && !rt.mali_failed
                && !rt.mali_off
                && !rt.rkmpp_decode_failed
                && rt.encoder_override.is_none()
                && self.plan.tonemaps_on_mali()
            {
                // So is OpenCL's on the Mali GPU (its driver, or firmware
                // that doesn't match it), where the process took that route:
                // the CPU tone maps for the next one, Rockchip's decoder and
                // encoder kept. A second failure is the decoder's, and so was
                // the first (below).
                rt.mali_failed = true;
            } else if !rt.own_gpu_failed
                && rt.encoder_override.is_none()
                && ((made_nothing && self.plan.tonemaps_on_own_gpu()) || self.plan.burns_on_own_gpu())
            {
                // So is NVIDIA's or the Mac's own tone mapping failing before
                // it made anything, or its own subtitles whenever (the first
                // may come late): the CPU does them for the next process, the
                // GPU's decoder and encoder kept, as a conversion does, and
                // this one doesn't count against the segment. A second
                // failure is the encoder's or the video's (below).
                tracing::warn!(job = %self.id, "the GPU's own tone mapping or subtitles failed: on the CPU instead");
                rt.own_gpu_failed = true;
            } else if made_nothing && !rt.qsv_decode_failed && self.quick_sync_decoded(&rt) {
                // So is Quick Sync's own decoder failing before it made
                // anything, which has no software fallback: the next process
                // decodes with FFmpeg's decoder, as on other GPUs, and this
                // one doesn't count against the segment. A second failure
                // is the encoder's (below).
                tracing::warn!(job = %self.id, "Quick Sync's decoder failed: FFmpeg's decoder takes the video");
                rt.qsv_decode_failed = true;
            } else if made_nothing && !rt.rkmpp_decode_failed && self.plan.decodes_on_rkmpp() {
                // So is Rockchip's decoder, which has none either: the CPU
                // decodes for the next process, which the job says as it
                // says another GPU's decoder failing. A second failure is
                // the encoder's.
                tracing::warn!(job = %self.id, "Rockchip's decoder failed: decoding on the CPU");
                rt.rkmpp_decode_failed = true;
                rt.decoded_in_software = true;
                if !rt.warnings.iter().any(|w| w == GPU_DECODING_FAILED) {
                    rt.warnings.push(GPU_DECODING_FAILED.to_owned());
                }
                // Failing with the CPU in the Mali GPU's place before that
                // made anything, the first failure was the decoder's too:
                // OpenCL tone maps the CPU's frames from memory, as without
                // the Mali GPU's route.
                if rt.mali_failed && !rt.mali_confirmed {
                    rt.mali_failed = false;
                    rt.warnings.retain(|w| w != MALI_FAILED);
                }
            } else {
                *rt.failures.entry(next).or_insert(0) += 1;
                // A hardware encoder failing before it made anything (a
                // driver update, a GPU gone, a session refused) won't do
                // better at the next try.
                if made_nothing && process.is_some_and(|p| p.hardware) {
                    rt.hardware_failed = true;
                    // Rockchip's encoder failing with the CPU decoding too
                    // (a size its encoder doesn't make): the first failures
                    // were the encoder's as well, not its decoder's, which
                    // brings the software encoder its frames again. A failure
                    // the Mali GPU kept, the CPU's tone mapping having made
                    // segments since, stays its own.
                    if rt.rkmpp_decode_failed {
                        rt.rkmpp_decode_failed = false;
                        rt.decoded_in_software = false;
                        rt.warnings.retain(|w| w != GPU_DECODING_FAILED);
                    }
                }
            }
        }
        true
    }

    /// Delete segments far behind the playhead: on disk [`KEEP_BEHIND`],
    /// in memory [`memory::KEEP_BEHIND`], and in memory those far ahead of
    /// it too ([`memory::KEEP_AHEAD`]: a seek back leaves them). Blocking:
    /// run it on the blocking pool. The lock is held per batch so segment
    /// lookups never wait long, and a segment is only marked missing once
    /// its file is gone.
    fn prune(&self) {
        let last = self.last_requested.load(Relaxed) as usize;
        let behind = |keep: Duration| last.saturating_sub(self.segments_in(keep) as usize);
        let disk_from = behind(KEEP_BEHIND);
        let (memory_from, memory_to) =
            (behind(memory::KEEP_BEHIND), last + self.segments_in(memory::KEEP_AHEAD) as usize);
        let stale = |n: usize, place: Place| match place {
            Place::Disk => n < disk_from,
            Place::Memory => n < memory_from || n > memory_to,
        };
        let mut n = 0;
        loop {
            let mut ready = self.ready.lock();
            // Without memory, nothing past the disk's cutoff goes.
            let end = if self.memory.is_some() { ready.len() } else { disk_from.min(ready.len()) };
            if n >= end {
                return;
            }
            let mut deleted = 0;
            while n < end && deleted < PRUNE_BATCH {
                if let Some(place) = ready[n].filter(|&place| stale(n, place)) {
                    let path = self.path_in(place, n as u32);
                    let bytes = (place == Place::Memory).then(|| std::fs::metadata(&path).map_or(0, |m| m.len()));
                    if std::fs::remove_file(&path).is_ok() {
                        ready[n] = None;
                        self.ready_count.fetch_sub(1, Relaxed);
                        if let (Some(bytes), Some(memory)) = (bytes, &self.memory) {
                            memory.removed(bytes);
                        }
                        deleted += 1;
                    }
                }
                n += 1;
            }
        }
    }

    /// Deletes the segments made from `from` on, to be made again (a new
    /// bitrate): how many went. One that can't be deleted (being served)
    /// stays as it is.
    fn forget_from(&self, from: u32) -> usize {
        let mut ready = self.ready.lock();
        let mut gone = 0;
        for n in from as usize..ready.len() {
            let Some(place) = ready[n] else { continue };
            let path = self.path_in(place, n as u32);
            let bytes = (place == Place::Memory).then(|| std::fs::metadata(&path).map_or(0, |m| m.len()));
            if std::fs::remove_file(&path).is_ok() {
                ready[n] = None;
                self.ready_count.fetch_sub(1, Relaxed);
                if let (Some(bytes), Some(memory)) = (bytes, &self.memory) {
                    memory.removed(bytes);
                }
                gone += 1;
            }
        }
        gone
    }

    /// Process `generation` writing to memory stopped at segment `n`, not
    /// made: what it wrote of it goes.
    fn drop_unmade(&self, n: u32, generation: u64) {
        if self.ready.lock().get(n as usize).copied().flatten() != Some(Place::Memory) {
            let _ = std::fs::remove_file(self.path_in(Place::Memory, n));
        }
        if self.fmp4() {
            let _ = std::fs::remove_file(self.part_path(Place::Memory, n, generation));
        }
    }

    /// The multivariant playlist, naming the codecs (see [`crate::hls`]),
    /// and the lower renditions.
    pub fn master_playlist(&self) -> String {
        let renditions: Vec<(&Plan, String)> = std::iter::once((&self.plan, "index.m3u8".to_owned()))
            .chain(self.variants.iter().enumerate().map(|(i, v)| (&v.plan, format!("v{}.m3u8", i + 1))))
            .collect();
        hls::renditions_playlist(&renditions, &self.media)
    }

    /// Does to segment `n`'s video what FFmpeg couldn't (see
    /// [`crate::tsedit`]), before anyone is told it is ready.
    async fn edit_segment(&self, n: u32, place: Place, edits: Edits) {
        let path = self.path_in(place, n);
        let edited = tokio::task::spawn_blocking(move || tsedit::edit_segment(&path, edits)).await;
        match edited {
            Ok(Ok(edited)) => {
                if let Some(err) = edited.first_error.as_deref().filter(|_| edited.rpus_dropped > 0) {
                    tracing::debug!(job = %self.id, "segment {n}: {} RPUs left out: {err}", edited.rpus_dropped);
                    self.warn("some Dolby Vision metadata dropped");
                }
            }
            Ok(Err(err)) => {
                tracing::warn!(job = %self.id, "segment {n} could not be edited: {err}");
                self.warn("a segment's Dolby Vision metadata dropped");
            }
            Err(err) => tracing::warn!(job = %self.id, "segment {n} could not be edited: {err}"),
        }
    }

    pub fn playlist(&self) -> String {
        let bounds = &self.plan.boundaries;
        let longest = bounds.windows(2).map(|w| w[1] - w[0]).max().unwrap_or(0);
        let target = ((longest as f64) / 1000.0).ceil().max(1.0) as i64;
        let mut out = String::with_capacity(bounds.len() * 24 + 256);
        // fMP4 segments (EXT-X-MAP) take version 7, as Apple's authoring
        // specification asks.
        out.push_str(if self.fmp4() { "#EXTM3U\n#EXT-X-VERSION:7\n" } else { "#EXTM3U\n#EXT-X-VERSION:3\n" });
        out.push_str(&format!("#EXT-X-TARGETDURATION:{target}\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n"));
        if self.plan.video.is_some() {
            out.push_str("#EXT-X-INDEPENDENT-SEGMENTS\n");
        }
        if self.fmp4() {
            out.push_str(&format!("#EXT-X-MAP:URI=\"{}init.mp4\"\n", self.prefix));
        }
        let extension = self.plan.segment_format.extension();
        for (i, w) in bounds.windows(2).enumerate() {
            out.push_str(&format!("#EXTINF:{:.3},\n{}{i}.{extension}\n", (w[1] - w[0]) as f64 / 1000.0, self.prefix));
        }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }

    /// How the job goes: that of the rendition its player takes, with what
    /// all of them served.
    pub fn status(&self) -> JobStatus {
        if self.variants.is_empty() {
            return self.own_status();
        }
        let renditions: Vec<&Job> = std::iter::once(self).chain(self.variants.iter().map(Arc::as_ref)).collect();
        let k = (self.active.load(Relaxed) as usize).min(renditions.len() - 1);
        JobStatus {
            id: self.id.clone(),
            last_access_ms: self.last_access_ms.load(Relaxed),
            served_segments: renditions.iter().map(|r| r.served_segments.load(Relaxed)).sum(),
            served_bytes: renditions.iter().map(|r| r.served_bytes.load(Relaxed)).sum(),
            rendition: k as u32,
            variants: self.variants.len() as u32,
            memory_bytes: renditions.iter().filter_map(|r| r.memory.as_ref()).map(|m| m.bytes.load(Relaxed)).sum(),
            ..renditions[k].own_status()
        }
    }

    fn own_status(&self) -> JobStatus {
        // A process paused far ahead of its player makes nothing: no speed,
        // rather than its last one.
        let paused =
            self.process.try_lock().is_ok_and(|guard| guard.as_ref().is_some_and(|p| p.running() && p.halted()));
        let rt = self.runtime.lock();
        let mut video = if rt.mali_off {
            self.plan.without_mali_tonemapping().video_plan(&self.media, rt.encoder_override.as_ref())
        } else if rt.own_gpu_failed {
            self.plan.without_own_gpu_filters().video_plan(&self.media, rt.encoder_override.as_ref())
        } else {
            self.plan.video_plan(&self.media, rt.encoder_override.as_ref())
        };
        // The bitrate its player asked for since (see `JobManager::set_bitrate`).
        if let (Some(v), Some(kbps)) = (video.as_mut().filter(|v| v.mode != VideoMode::Copy), *self.bitrate.lock()) {
            v.bitrate_kbps = Some(kbps);
        }
        // Quick Sync's own decoder failed: FFmpeg's paired with the encoder
        // took over (see `Plan::without_quick_sync_decoding`).
        if rt.qsv_decode_failed
            && self.plan.decodes_on_quick_sync()
            && let Some(v) = video.as_mut()
        {
            let fallback = self.plan.video.as_ref().and_then(|p| p.qsv_fallback_decode.clone());
            v.decoder = Some(fallback.unwrap_or_else(|| "cpu".into()));
        }
        // Quick Sync took the decoding over from the decoder that failed.
        let quick_sync_decodes = rt.quick_sync_decodes(&self.plan);
        if let Some(v) = video.as_mut().filter(|_| rt.decoded_in_software && !quick_sync_decodes) {
            v.decoder = Some("cpu".into());
            if v.pipeline.as_deref() == Some("gpu") {
                v.pipeline = Some("hybrid".into());
            }
        }
        // What its latest process does on the GPU.
        if let (Some(v), Some(share)) = (video.as_mut(), rt.share) {
            v.tonemap_quality = Some(share.quality);
            if share.cpu_decode {
                v.decoder = Some("cpu".into());
            }
            if quick_sync_decodes {
                v.decoder = Some("qsv".into());
            }
            // Tone mapped by Quick Sync's scaler or by OpenCL, maybe without
            // leaving the GPU.
            if (share.quick_sync || share.opencl)
                && let Some(intel) = self.plan.with_share(share).video_plan(&self.media, rt.encoder_override.as_ref())
            {
                (v.tonemap, v.tonemap_quick_sync, v.tonemap_quality) = (intel.tonemap, intel.tonemap_quick_sync, None);
                // CPU-decoded frames still go through memory (`hybrid`, above).
                if !rt.decoded_in_software || quick_sync_decodes {
                    v.pipeline = intel.pipeline;
                }
                // OpenCL's frames come from FFmpeg's decoder on Direct3D 11,
                // HDR10's in place of Quick Sync's.
                if share.opencl && !rt.decoded_in_software {
                    v.decoder = intel.decoder;
                }
            }
        }
        let mut warnings = self.plan.warnings.clone();
        // The CPU decodes no more once Quick Sync took over.
        warnings.extend(rt.warnings.iter().filter(|w| !(quick_sync_decodes && *w == GPU_DECODING_FAILED)).cloned());
        if rt.qsv_decode_failed {
            warnings.push(QSV_DECODING_FAILED.to_owned());
        }
        JobStatus {
            id: self.id.clone(),
            label: self.request.label.clone(),
            owner: self.request.owner.clone(),
            input: self.request.input.clone(),
            state: rt.state,
            created_at_ms: self.created_at_ms,
            last_access_ms: self.last_access_ms.load(Relaxed),
            duration_ms: self.plan.duration_ms,
            segment_seconds: self.plan.segment_seconds,
            segment_count: self.plan.segment_count(),
            segments_ready: self.ready_count.load(Relaxed),
            video,
            audio: self.plan.audio_plan(&self.media),
            process: rt.process.clone().map(|mut process| {
                if paused {
                    (process.speed, process.fps) = (None, None);
                }
                process
            }),
            restarts: rt.restarts,
            served_segments: self.served_segments.load(Relaxed),
            served_bytes: self.served_bytes.load(Relaxed),
            last_error: rt.last_error.clone(),
            warnings,
            rendition: 0,
            variants: 0,
            in_memory: self.memory.as_ref().is_some_and(|m| m.lease.lock().is_some()),
            memory_bytes: self.memory.as_ref().map_or(0, |m| m.bytes.load(Relaxed)),
        }
    }

    /// A process's progress, with its speed and frame rate over the last
    /// seconds (`recent`) rather than FFmpeg's own, averages since it
    /// started: those stand in until the first seconds are measured, while
    /// they tell (`averages`: not once it was paused, which they count as
    /// time it was slow in).
    fn update_progress(&self, progress: &HashMap<String, String>, start_ms: i64, recent: Option<f64>, averages: bool) {
        let mut rt = self.runtime.lock();
        let Some(p) = rt.process.as_mut() else { return };
        let num = |k: &str| progress.get(k).and_then(|v| v.trim().parse::<f64>().ok());
        p.frame = num("frame").map(|v| v as u64);
        let average_fps = num("fps").filter(|v| *v > 0.0);
        let average =
            progress.get("speed").and_then(|v| v.trim().trim_end_matches('x').parse().ok()).filter(|v: &f64| *v > 0.0);
        let recent = recent.filter(|v| *v > 0.0);
        p.speed = recent.or(average.filter(|_| averages));
        let rate = self.plan.video.as_ref().filter(|v| !v.copy).and_then(|v| self.media.stream(v.stream_index));
        let rate = rate.and_then(|s| s.frame_rate).filter(|rate| rate.is_finite() && *rate > 0.0);
        p.fps = match frames_a_second(recent, rate, average_fps.zip(average)) {
            Some(fps) => Some(fps),
            None => average_fps.filter(|_| averages),
        };
        p.bitrate_kbps = progress.get("bitrate").and_then(|v| v.trim().trim_end_matches("kbits/s").parse().ok());
        p.total_size = num("total_size").map(|v| v as u64);
        p.dup_frames = num("dup_frames").map(|v| v as u64);
        p.drop_frames = num("drop_frames").map(|v| v as u64);
        if let Some(us) = num("out_time_us").filter(|v| *v >= 0.0) {
            p.out_time_ms = start_ms + (us / 1000.0) as i64;
        }
    }
}

/// The frames a second a process makes at `speed` × real time: that many
/// times the video's frame `rate`, which a transcode keeps. Without a rate
/// known, FFmpeg's average frames a second over its average speed
/// (`averages`), both over the same time, are the frames in a second of
/// video, though they read up to a third low for a process's first few
/// seconds.
fn frames_a_second(speed: Option<f64>, rate: Option<f64>, averages: Option<(f64, f64)>) -> Option<f64> {
    let speed = speed?;
    rate.or(averages.map(|(fps, average)| fps / average)).map(|rate| speed * rate)
}

/// The segments a process has made so far, and what each one made does:
/// for either reader ([`read_segment_list`], [`read_fragments`]).
struct SegmentsMade {
    job: Arc<Job>,
    place: Place,
    next: Arc<AtomicU32>,
    spawned: Instant,
    /// Whether it was started for a request waiting for its first segment,
    /// by that request.
    awaited: bool,
    /// Held until it made [`STARTED_AFTER`] segments.
    starting: Option<Starting>,
    metrics: Arc<Metrics>,
    pause: Arc<watch::Sender<bool>>,
    count: u32,
}

impl SegmentsMade {
    /// Segment `n` is whole in its place: it is ready.
    fn segment(&mut self, n: u32) {
        let job = &self.job;
        tracing::trace!(job = %job.id, "segment {n} ready");
        // What a restart for a waiting request costs (see
        // `Job::restart_wait`): not a move to another preset.
        if self.count == 0 && self.awaited {
            job.runtime.lock().start_cost = Some(self.spawned.elapsed());
        }
        segment_written(job, &self.next, n, self.place);
        Metrics::inc(&self.metrics.segments_produced);
        // Throttling: far enough ahead, it pauses (see `PAUSE_AHEAD`)
        // right away rather than at the reaper's next look.
        if job.far_ahead(n + 1) {
            self.pause.send_if_modified(|paused| !std::mem::replace(paused, true));
        }
        self.count += 1;
        if self.count == STARTED_AFTER {
            // Started: background work goes on.
            drop(self.starting.take());
        }
    }
}

/// Reads the segment list an MPEG-TS process writes, a line for each
/// segment it finished.
async fn read_segment_list(stdout: ChildStdout, mut made: SegmentsMade) {
    let mut lines = BufReader::new(stdout).lines();
    let edits = made.job.plan.segment_edits();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some(n) = parse_list_line(&line) {
            if let Some(edits) = edits {
                made.job.edit_segment(n, made.place, edits).await;
            }
            made.segment(n);
        }
    }
}

/// The fMP4 segment a process was writing when its output ended: whole if
/// the process ended well (`-t`, or the end of the media), else not.
struct Pending {
    n: u32,
    part: PathBuf,
    file: tokio::fs::File,
    made: SegmentsMade,
}

impl Pending {
    async fn commit(mut self) -> std::io::Result<()> {
        let path = self.made.job.path_in(self.made.place, self.n);
        commit_part(&mut self.file, &self.part, &path).await?;
        self.made.segment(self.n);
        Ok(())
    }

    async fn discard(self) {
        drop(self.file);
        let _ = tokio::fs::remove_file(&self.part).await;
    }
}

/// Writes out what `file` holds and names it `path` from `part`.
async fn commit_part(file: &mut tokio::fs::File, part: &Path, path: &Path) -> std::io::Result<()> {
    // A tokio file writes in the background: done once flushed.
    file.flush().await?;
    tokio::fs::rename(part, path).await
}

/// The init a process's `ftyp` and `moov` make: for a Dolby Vision
/// remux, with the configuration record its stream now has (or none,
/// copied without being named), so that every process writes the same.
pub(crate) fn fmp4_init(plan: &Plan, media: &MediaInfo, ftyp: &[u8], moov: &[u8]) -> Result<Init, String> {
    let init = Init::parse(ftyp, moov).map_err(|why| format!("its init segment couldn't be read: {why}"))?;
    let Some(config) = plan.init_dolby_vision(media) else { return Ok(init) };
    fmp4::set_dovi(&init.bytes, config)
        .and_then(|bytes| Init::from_bytes(&bytes))
        .map_err(|why| format!("its init segment's Dolby Vision couldn't be written: {why}"))
}

/// A fragment as its segment gets it ([`prepare_fragment`]).
pub(crate) struct Prepared {
    /// The fragment written anew, when anything changed.
    pub bytes: Option<Vec<u8>>,
    /// What the Dolby Vision and HDR10+ edits did.
    pub edited: Option<Edited>,
    /// Warnings for the job, each with what the log says of it.
    pub warnings: Vec<(&'static str, String)>,
}

/// Leaves out a fragment's audio from before 0 (encoder priming, in a
/// process that started at 0: players take a negative start badly), and
/// makes the edits a remux's video needs ([`Plan::segment_edits`]), as
/// MPEG-TS segments get them.
pub(crate) fn prepare_fragment(plan: &Plan, init: &Init, fragment: &mut Fragment) -> Prepared {
    let mut warnings = Vec::new();
    let mut changed = false;
    if fragment.needs_trim(init) {
        if fragment.trim_before_zero(init) {
            changed = true;
        } else {
            warnings.push((
                "a segment's sound starts before the stream does",
                "a fragment's audio before 0 couldn't be left out".into(),
            ));
        }
    }
    let mut edited = None;
    if let Some(edits) = plan.segment_edits() {
        match fragment.edit_video(init, edits) {
            Ok(Some(done)) => {
                if let Some(err) = done.first_error.as_deref().filter(|_| done.rpus_dropped > 0) {
                    warnings.push((
                        "some Dolby Vision metadata dropped",
                        format!("a fragment's {} RPUs left out: {err}", done.rpus_dropped),
                    ));
                }
                edited = Some(done);
                changed = true;
            }
            Ok(None) => {}
            Err(why) => warnings
                .push(("a segment's Dolby Vision metadata dropped", format!("a fragment could not be edited: {why}"))),
        }
    }
    Prepared { bytes: changed.then(|| fragment.to_bytes()), edited, warnings }
}

/// The segment a fragment whose first video sample is shown at `t` (ms)
/// goes in, as the segment muxer splits: a segment begins at the first
/// keyframe at or after its split time ([`Plan::split_at`]).
pub(crate) fn segment_of(plan: &Plan, t: i64) -> u32 {
    let count = plan.segment_count() as usize;
    plan.split_at[..count].partition_point(|&s| s <= t).max(1) as u32 - 1
}

/// Reads the fragmented MP4 an fMP4 process (`generation`, making segments
/// `[start, end)`) writes on stdout and cuts it into segments: its `ftyp`
/// and `moov` are the job's `init.mp4` ([`Job::store_init`]), and each
/// `moof` and `mdat` goes in the segment its first video sample is shown
/// in, as the segment muxer splits MPEG-TS ([`Plan::split_at`]). Fragments
/// before `start` (a remux's seek landing a keyframe early) and from `end`
/// on are left out: other processes make those. A segment is written to a
/// part file of the process's own and named `{n}.m4s` once the next one
/// begins; the last is given back, made when the process ended well.
/// Output it can't use sets `reason` and ends the reading, which stops
/// FFmpeg (its pipe is closed).
async fn read_fragments(
    stdout: impl AsyncRead + Unpin,
    start: u32,
    end: u32,
    generation: u64,
    encoder: InitEncoder,
    mut made: SegmentsMade,
    reason: Arc<Mutex<Option<String>>>,
) -> Option<Pending> {
    let job = made.job.clone();
    let place = made.place;
    let mut reader = BoxReader::new(stdout);
    let mut ftyp: Option<Vec<u8>> = None;
    let mut init: Option<Init> = None;
    // The segment being written: its number, part file and file.
    let mut open: Option<(u32, PathBuf, tokio::fs::File)> = None;
    let failed = loop {
        let top = match reader.next().await {
            Ok(Some(top)) => top,
            Ok(None) => break None,
            Err(err) => break Some(format!("its fMP4 output couldn't be read: {err}")),
        };
        match &top.kind {
            b"ftyp" => ftyp = Some(top.bytes),
            b"moov" => {
                let Some(ftyp) = ftyp.take() else { break Some("its fMP4 output has no file type box".into()) };
                let parsed = match fmp4_init(&job.plan, &job.media, &ftyp, &top.bytes) {
                    Ok(parsed) => parsed,
                    Err(why) => break Some(why),
                };
                if let Err(why) = job.store_init(&parsed.bytes, generation, &encoder) {
                    break Some(why);
                }
                init = Some(parsed);
            }
            b"moof" => {
                let Some(init) = init.as_ref() else { break Some("its fMP4 output has no movie box".into()) };
                let mdat = match reader.next().await {
                    Ok(Some(mdat)) if mdat.kind == *b"mdat" => mdat,
                    Ok(_) => break Some("a fragment of its fMP4 output has no media data".into()),
                    Err(err) => break Some(format!("its fMP4 output couldn't be read: {err}")),
                };
                let mut fragment = match Fragment::parse(top.bytes, mdat.bytes, init) {
                    Ok(fragment) => fragment,
                    Err(why) => break Some(format!("a fragment of its fMP4 output couldn't be read: {why}")),
                };
                let prepared = prepare_fragment(&job.plan, init, &mut fragment);
                if let Some(edited) = &prepared.edited {
                    tracing::trace!(job = %job.id, "a fragment edited: {edited:?}");
                }
                for (warning, detail) in prepared.warnings {
                    if job.warn(warning) {
                        tracing::warn!(job = %job.id, "{detail}");
                    } else {
                        tracing::debug!(job = %job.id, "{detail}");
                    }
                }
                let rewritten = prepared.bytes;
                // Without video (the last flush), it goes with the one before.
                let k = match fragment.presentation_start_ms(init) {
                    Some(t) => segment_of(&job.plan, t),
                    None => match &open {
                        Some((n, ..)) => *n,
                        None => continue,
                    },
                };
                if k < start || k >= end {
                    tracing::trace!(job = %job.id, "a fragment of segment {k} left out: made by another process");
                    continue;
                }
                if open.as_ref().is_none_or(|(n, ..)| k > *n) {
                    let first = match open.take() {
                        Some((n, part, mut file)) => {
                            if let Err(err) = commit_part(&mut file, &part, &job.path_in(place, n)).await {
                                break Some(format!("segment {n} couldn't be written: {err}"));
                            }
                            made.segment(n);
                            n + 1
                        }
                        None => start,
                    };
                    if k > first {
                        tracing::warn!(job = %job.id, "segments {first} to {} have no keyframe: never made", k - 1);
                    }
                    let part = job.part_path(place, k, generation);
                    match tokio::fs::File::create(&part).await {
                        Ok(file) => open = Some((k, part, file)),
                        Err(err) => break Some(format!("segment {k} couldn't be written: {err}")),
                    }
                } else if open.as_ref().is_some_and(|(n, ..)| k < *n) {
                    tracing::debug!(job = %job.id, "a fragment of segment {k} after a later one: left out");
                    continue;
                }
                let bytes = rewritten.as_deref().unwrap_or(&fragment.bytes);
                if let Some((n, _, file)) = open.as_mut()
                    && let Err(err) = file.write_all(bytes).await
                {
                    break Some(format!("segment {n} couldn't be written: {err}"));
                }
            }
            _ => break Some("its fMP4 output has media data without a fragment".into()),
        }
    };
    match failed {
        None => open.map(|(n, part, file)| Pending { n, part, file, made }),
        Some(why) => {
            tracing::warn!(job = %job.id, "process {generation} stopped: {why}");
            *reason.lock() = Some(why);
            if let Some((_, part, file)) = open {
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
            }
            None
        }
    }
}

/// FFmpeg finished segment `n`: it is ready, and the process is past it,
/// before anyone wakes. A woken request then never sees the process still
/// owing the segment just finished (and wait on it for nothing).
fn segment_written(job: &Job, next: &AtomicU32, n: u32, place: Place) {
    job.mark_ready(n, place);
    next.store(n + 1, Relaxed);
    job.notify.notify_waiters();
}

/// Reads the log and progress of process `generation` of `job`, started at
/// `start_ms`.
async fn read_progress(
    job: Arc<Job>,
    stderr: impl AsyncRead + Unpin,
    start_ms: i64,
    tail: Arc<Mutex<VecDeque<String>>>,
    pace: Arc<Mutex<Pace>>,
    generation: u64,
) {
    const PROGRESS_KEYS: [&str; 12] = [
        "frame",
        "fps",
        "bitrate",
        "total_size",
        "out_time_us",
        "out_time_ms",
        "out_time",
        "dup_frames",
        "drop_frames",
        "speed",
        "progress",
        "stream_0_0_q",
    ];
    let mut lines = BufReader::new(stderr).lines();
    let mut block: HashMap<String, String> = HashMap::new();
    while let Ok(Some(line)) = lines.next_line().await {
        if let Some((key, value)) = line.split_once('=') {
            let key = key.trim();
            if PROGRESS_KEYS.contains(&key) || key.starts_with("stream_") {
                if key == "progress" {
                    let out_us = block.get("out_time_us").and_then(|v| v.trim().parse::<f64>().ok());
                    let mut recent = None;
                    // FFmpeg's own speed and frame rate are averages since
                    // it started: right until it is first paused.
                    let mut averages = true;
                    if let Some(us) = out_us.filter(|us| *us >= 0.0) {
                        let out_ms = start_ms + (us / 1000.0) as i64;
                        let mut pace = pace.lock();
                        pace.record(Instant::now(), out_ms);
                        averages = !pace.resumed;
                        recent = pace.speed().map(|speed| {
                            // Held to the read rate past its burst: real time, as meant
                            // (players take less than 1× for a transcoder falling behind).
                            let paced = job.plan.throttle
                                && out_ms - start_ms >= READRATE_BURST_MS
                                && (speed - READRATE).abs() <= READRATE * 0.1;
                            if paced { READRATE } else { speed }
                        });
                    }
                    job.update_progress(&block, start_ms, recent, averages);
                    block.clear();
                } else {
                    block.insert(key.to_owned(), value.to_owned());
                }
                continue;
            }
        }
        let line = line.trim();
        if crate::ffmpeg::hardware_decoder_failed(line) {
            job.gpu_decoding_failed(generation);
        }
        if !line.is_empty() {
            let mut tail = tail.lock();
            tail.push_back(line.to_owned());
            if tail.len() > 20 {
                tail.pop_front();
            }
        }
    }
}

/// The segment a line of FFmpeg's segment list names:
/// `"12.ts,48.000000,52.000000"` → `Some(12)`. Most builds list the file
/// (some with its path); SynoCommunity's for Synology DSM lists the number
/// alone, zero-padded (`"012,48.000000,52.000000"`).
pub(crate) fn parse_list_line(line: &str) -> Option<u32> {
    let name = line.split(',').next()?.trim();
    let name = name.rsplit(['/', '\\']).next()?;
    let number = name.strip_suffix(".ts").unwrap_or(name);
    if number.is_empty() || !number.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    number.parse().ok()
}

fn describe(created: &JobCreated) -> String {
    let video = created.video.as_ref().map(|v| {
        format!(
            "video {} {}→{} {}x{}→{}x{}{}{}{}{}{}{}",
            if v.mode == VideoMode::Copy { "copy" } else { "transcode" },
            v.codec_in,
            v.codec_out,
            v.width_in.unwrap_or(0),
            v.height_in.unwrap_or(0),
            v.width_out.unwrap_or(0),
            v.height_out.unwrap_or(0),
            // The source's HDR as Pley names it, and what decodes it: what
            // keeps a hardware encoder's job busy on the CPU.
            if v.dynamic_range_in.is_hdr() { format!(" {}", v.range_in_label()) } else { String::new() },
            v.decoder
                .as_deref()
                .filter(|_| v.mode != VideoMode::Copy)
                .map(|d| format!(" decoder {d}"))
                .unwrap_or_default(),
            v.encoder.as_deref().map(|e| format!(" via {e}")).unwrap_or_default(),
            // The tone mapper by the filter that runs, as the command names it.
            match (v.dynamic_range_out.filter(|r| r.is_hdr()), v.tonemapper_name()) {
                (Some(out), Some(t)) => format!(" {t} to {}", out.label()),
                (Some(out), None) => format!(" keeping {}", out.label()),
                (None, t) => t
                    .map(|t| {
                        let quality = v.tonemap_quality.map(|q| format!(" ({})", q.as_str())).unwrap_or_default();
                        format!(" tonemap {t}{quality}")
                    })
                    .unwrap_or_default(),
            },
            v.dolby_vision.map(|m| format!(" dolby vision {m:?}").to_lowercase()).unwrap_or_default(),
            if v.hdr10plus_stripped { " without hdr10+" } else { "" },
        )
    });
    let audio = created
        .audio
        .as_ref()
        .map(|a| format!("audio {}→{} {}ch", a.codec_in, a.codec_out, a.channels_out.unwrap_or(0)));
    let format = if created.segment_format == SegmentFormat::Fmp4 { " fMP4" } else { "" };
    let warnings = (!created.warnings.is_empty()).then(|| format!("[{}]", created.warnings.join("; ")));
    [video, audio, Some(format!("{}{format} segments", created.segment_count)), warnings]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(", ")
}

/// The folder of a job being made, removed with what's in it (a burn-in
/// track half written) when the job isn't made after all: an error, or its
/// request gone (the server gave up waiting, the player left).
struct Unmade(Vec<PathBuf>);

impl Unmade {
    /// The job is made: its folders stay.
    fn made(mut self) {
        self.0.clear();
    }
}

impl Drop for Unmade {
    fn drop(&mut self) {
        for dir in std::mem::take(&mut self.0) {
            // FFmpeg, killed with the request, may hold a file there a moment longer.
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => {
                    runtime.spawn(async move { remove_dir_with_retry(&dir).await });
                }
                Err(_) => {
                    let _ = std::fs::remove_dir_all(&dir);
                }
            }
        }
    }
}

async fn remove_dir_with_retry(dir: &Path) {
    for attempt in 0..5 {
        match tokio::fs::remove_dir_all(dir).await {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(e) => {
                if attempt == 4 {
                    tracing::warn!("could not remove {}: {e}", dir.display());
                }
                tokio::time::sleep(Duration::from_millis(200 * (attempt + 1))).await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn folders_of_jobs_never_made_go() {
        let dir = crate::testing::tempdir();
        let (made, unmade) = (dir.path().join("made"), dir.path().join("unmade"));
        for job in [&made, &unmade] {
            std::fs::create_dir(job).unwrap();
            std::fs::write(job.join("burn.ass"), "[Script Info]\n").unwrap();
        }
        Unmade(vec![made.clone()]).made();
        // Dropped midway (an error, or the request gone).
        drop(Unmade(vec![unmade.clone()]));
        for _ in 0..50 {
            if !unmade.exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert!(!unmade.exists() && made.join("burn.ass").exists());
    }

    #[test]
    fn parses_segment_list_lines() {
        assert_eq!(parse_list_line("12.ts,48.000000,52.000000"), Some(12));
        assert_eq!(parse_list_line("C:\\tmp\\job\\3.ts,1,2"), Some(3));
        // SynoCommunity's FFmpeg for DSM: the number alone, zero-padded.
        assert_eq!(parse_list_line("000,0.167000,2.919000"), Some(0));
        assert_eq!(parse_list_line("1284,2862.541000,2864.043000"), Some(1284));
        assert_eq!(parse_list_line("index.m3u8"), None);
        assert_eq!(parse_list_line("frame=12,1,2"), None);
        assert_eq!(parse_list_line(""), None);
    }

    /// The log names the tone mapper by the filter in the command: tonemapx
    /// where it stands in for zimg's chain, Quick Sync's scaler too.
    #[test]
    fn the_log_names_the_tone_mapper_that_runs() {
        use pley_transcoder_api::{DynamicRange, Tonemapper, VideoPlan};
        let line = |video: VideoPlan| describe(&JobCreated { video: Some(video), ..Default::default() });
        let cpu = VideoPlan {
            codec_in: "hevc".into(),
            codec_out: "h264".into(),
            dynamic_range_out: Some(DynamicRange::Sdr),
            tonemap: Some(Tonemapper::Zscale),
            ..Default::default()
        };
        assert!(line(cpu.clone()).contains(" tonemap zscale"), "{}", line(cpu.clone()));
        let tonemapx = line(VideoPlan { tonemapx: true, ..cpu.clone() });
        assert!(tonemapx.contains(" tonemap tonemapx") && !tonemapx.contains("zscale"), "{tonemapx}");
        let quick_sync = line(VideoPlan { tonemap: None, tonemap_quick_sync: true, ..cpu });
        assert!(quick_sync.contains(" tonemap vpp_qsv"), "{quick_sync}");
    }

    #[test]
    fn waits_only_for_segments_ahead_of_the_process() {
        let (_exit_tx, exited) = watch::channel(false);
        let p = Proc {
            start: 0,
            end: 20,
            place: Place::Disk,
            started: Instant::now(),
            next: Arc::new(AtomicU32::new(10)),
            lookahead: 3,
            pace: Arc::default(),
            exited,
            kill: None,
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        };
        assert!(!p.will_produce(9), "already passed (pruned or skipped): must restart");
        assert!(p.will_produce(10));
        assert!(p.will_produce(13));
        assert!(!p.will_produce(14), "too far ahead: restart there");
        p.next.store(18, Relaxed);
        assert!(p.will_produce(19));
        assert!(!p.will_produce(20), "outside the process window");
    }

    #[test]
    fn pace_is_measured_over_the_last_seconds() {
        let t = Instant::now();
        let at = |ms: u64| t + Duration::from_millis(ms);
        let mut pace = Pace::default();
        pace.record(at(0), 0);
        pace.record(at(1_000), 30_000);
        assert_eq!(pace.speed(), None, "too short to tell");
        // After a burst of 30 s in a second, twice real time.
        for s in 2..=10 {
            pace.record(at(s * 1_000), 30_000 + (s as i64 - 1) * 2_000);
        }
        let speed = pace.speed().unwrap();
        assert!((speed - 2.0).abs() < 0.001, "the burst is forgotten: {speed}");
        assert_eq!(pace.steady_speed(), None, "too short to tell steadily");
        for s in 11..=30 {
            pace.record(at(s * 1_000), 30_000 + (s as i64 - 1) * 2_000);
        }
        let steady = pace.steady_speed().unwrap();
        assert!((steady - 2.0).abs() < 0.001, "over the last 20 s: {steady}");
    }

    #[test]
    fn a_throttled_process_pauses_far_ahead_of_the_player() {
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), (0..=500).map(|i| i * 2_000).collect());
        job.plan.segment_seconds = 2.0;
        let (_exit_tx, exited) = watch::channel(false);
        let p = Proc {
            start: 0,
            end: 500,
            place: Place::Disk,
            started: Instant::now(),
            next: Arc::new(AtomicU32::new(10)),
            lookahead: 6,
            pace: Arc::default(),
            exited,
            kill: None,
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        };
        let at = |next: u32, asked: u32| {
            p.next.store(next, Relaxed);
            job.last_requested.store(asked, Relaxed);
        };

        // Without throttling it never pauses.
        at(100, 0);
        job.pace_lead(&p);
        assert!(!p.paused());
        assert!(!job.far_ahead(100));
        assert!(!job.yields(100));

        job.plan.throttle = true;
        // While another player waits for a start, it pauses from 20 s ahead.
        at(10, 0);
        assert!(!job.yields(10), "18 s ahead");
        at(11, 0);
        assert!(job.yields(11), "20 s ahead");
        at(11, 11);
        assert!(!job.yields(11), "its own player waits");
        job.runtime.lock().process = Some(ProcessStatus { speed: Some(1.0), ..Default::default() });
        at(40, 0);
        job.pace_lead(&p);
        assert!(!p.paused(), "78 s ahead: on it goes");
        at(47, 0);
        assert!(job.far_ahead(47));
        job.pace_lead(&p);
        assert!(p.paused(), "92 s ahead: paused");
        assert_eq!(job.status().process.unwrap().speed, None, "paused, it has no speed");

        // It stays paused until the player is within a minute of it.
        at(47, 5);
        job.pace_lead(&p);
        assert!(p.paused(), "82 s ahead");
        at(47, 17);
        job.pace_lead(&p);
        assert!(!p.paused(), "58 s ahead: it goes on");
        p.pace.lock().record(Instant::now(), 0);
        assert!(p.set_paused(true));
        assert!(!p.set_paused(true), "once");
        assert!(p.set_paused(false));
        assert!(p.pace.lock().samples.is_empty(), "its speed is measured anew");

        // A request waiting for a segment it is to make keeps it going.
        at(60, 0);
        let _waiting = Waiting::register(&job, 61);
        assert!(!job.far_ahead(60));
        job.pace_lead(&p);
        assert!(!p.paused());
    }

    /// A process of `job` from segment 0, with the speed of its last 4 s at
    /// `out_ms` of video.
    fn going(out_ms: i64, speed: f64) -> (Proc, watch::Sender<bool>) {
        let (exit_tx, exited) = watch::channel(false);
        let pace = Arc::new(Mutex::new(Pace::default()));
        let now = Instant::now();
        pace.lock().record(now.checked_sub(Duration::from_secs(4)).unwrap(), out_ms - (4_000.0 * speed).round() as i64);
        pace.lock().record(now, out_ms);
        let p = Proc {
            start: 0,
            end: 500,
            place: Place::Disk,
            started: now,
            next: Arc::new(AtomicU32::new(10)),
            lookahead: 6,
            pace,
            exited,
            kill: None,
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        };
        (p, exit_tx)
    }

    #[test]
    fn a_process_tells_what_its_preset_makes_while_nothing_else_holds_it_back() {
        use adaptive::Measured::{AtLeast, Exactly};
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), (0..=500).map(|i| i * 2_000).collect());
        job.plan.segment_seconds = 2.0;
        let measured = |job: &Job, out_ms: i64, speed: f64| {
            let (p, _exit) = going(out_ms, speed);
            job.measured(&p).map(|(now, ..)| now)
        };
        // Without throttling, every speed is the computer's.
        assert_eq!(measured(&job, 300_000, 1.0), Some(Exactly(1.0)));
        // Throttled, so is the speed of its first two minutes of video.
        (job.plan.throttle, job.plan.catchup) = (true, true);
        assert_eq!(measured(&job, 60_000, 4.5), Some(Exactly(4.5)));
        assert_eq!(measured(&job, 60_000, 1.0), Some(Exactly(1.0)), "a slow computer's real time");
        // Past them, at the read rate's limit (as much video as time went
        // by, and those two minutes), it is held to real time, or to
        // something more as it gets there (a process that made 12 × real
        // time read 4, then 1.4, on its way to 1): it could make more.
        assert_eq!(measured(&job, 200_000, 1.0), Some(AtLeast(1.0)));
        assert_eq!(measured(&job, 200_000, 2.0), Some(AtLeast(2.0)));
        assert_eq!(measured(&job, 200_000, 1.4), Some(AtLeast(1.4)));
        // Under real time, the computer holds it back.
        assert_eq!(measured(&job, 200_000, 0.7), Some(Exactly(0.7)));
        // Behind the limit (200 s of video after 300 s: a slow computer, or
        // a process that was paused), it is held to twice real time, and
        // anything under that is the computer's.
        let behind = |job: &Job, speed: f64| {
            let (mut p, _exit) = going(200_000, speed);
            p.started = p.started.checked_sub(Duration::from_secs(300)).unwrap();
            job.measured(&p).map(|(now, ..)| now)
        };
        assert_eq!(behind(&job, 1.4), Some(Exactly(1.4)));
        assert_eq!(behind(&job, 1.0), Some(Exactly(1.0)));
        assert_eq!(behind(&job, 2.0), Some(AtLeast(2.0)));
        // An FFmpeg that can't catch up at a rate of its own reads freely
        // there.
        job.plan.catchup = false;
        assert_eq!(behind(&job, 2.0), Some(Exactly(2.0)));
        job.plan.catchup = true;
        // The last seconds before the two minutes end count as past them:
        // FFmpeg has read further than it has written.
        assert_eq!(measured(&job, 115_000, 8.0), Some(AtLeast(8.0)));
        // Of its preset, a burst tells by all of its last 20 s: 4.5 × real
        // time over the last 4, after 10 s at 3.
        let (p, _exit) = going(60_000, 4.5);
        let first = p.pace.lock().samples[0];
        p.pace.lock().samples.push_front((first.0.checked_sub(Duration::from_secs(10)).unwrap(), first.1 - 30_000));
        let (now, of_its_preset, _) = job.measured(&p).unwrap();
        assert_eq!(now, Exactly(4.5));
        assert!(matches!(of_its_preset, Exactly(speed) if (speed - 48.0 / 14.0).abs() < 1e-9), "{of_its_preset:?}");
        // Too young to tell.
        let (p, _exit) = going(60_000, 4.5);
        p.pace.lock().samples.pop_front();
        assert_eq!(job.measured(&p), None);
    }

    /// A process stopped says where it stopped once the segments it listed
    /// are in: one started in its place goes on after them, rather than
    /// writing again a segment that may be served.
    #[tokio::test]
    async fn a_stopped_process_says_where_it_stopped() {
        let (exit_tx, exited) = watch::channel(false);
        let (kill_tx, kill_rx) = oneshot::channel::<()>();
        let next = Arc::new(AtomicU32::new(5));
        let p = Proc {
            start: 0,
            end: 50,
            place: Place::Disk,
            started: Instant::now(),
            next: next.clone(),
            lookahead: 6,
            pace: Arc::default(),
            exited,
            kill: Some(kill_tx),
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        };
        // Segment 5 was listed just before the kill, and read after it.
        tokio::spawn(async move {
            let _ = kill_rx.await;
            next.store(6, Relaxed);
            let _ = exit_tx.send(true);
        });
        assert_eq!(p.stop().await, 6);
    }

    /// What a player has ahead of it early in a process: all that was made
    /// since the process started, less what it can have played, for as long
    /// as it asks for each segment as it comes.
    #[test]
    fn a_player_asking_for_each_segment_as_it_comes_has_what_was_made() {
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), (0..=500).map(|i| i * 2_000).collect());
        job.plan.segment_seconds = 2.0;
        // From segment 0, 3 s ago, 20 segments made: 38 s past its first,
        // of which a player has played 6 s at most.
        let (mut p, _exit) = going(40_000, 8.0);
        p.started = p.started.checked_sub(Duration::from_secs(3)).unwrap();
        let ahead = |p: &Proc, asked: u32| {
            job.last_requested.store(asked, Relaxed);
            job.ahead_of_player(p, 20)
        };
        let has_it_all = |ahead: f64| (ahead - 32.0).abs() < 0.5;
        assert!(has_it_all(ahead(&p, 19)), "the last one made");
        assert!(has_it_all(ahead(&p, 20)), "the one being made");
        assert!(has_it_all(ahead(&p, 21)), "and the one after it, fetched with it");
        assert_eq!(ahead(&p, 22), -6.0, "past those two, a skip forward: that player waits");
        assert_eq!(ahead(&p, 24), -10.0);
        // Long in the process, what is ready past the segment it asked for.
        p.started = p.started.checked_sub(Duration::from_secs(60)).unwrap();
        assert_eq!(ahead(&p, 9), 20.0);
        assert_eq!(ahead(&p, 20), -2.0, "nothing to spare: it waits for the one being made");
    }

    #[test]
    fn a_paused_process_reports_no_speed() {
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), (0..=500).map(|i| i * 2_000).collect());
        (job.plan.segment_seconds, job.plan.throttle) = (2.0, true);
        job.runtime.lock().process = Some(ProcessStatus { speed: Some(3.8), fps: Some(91.0), ..Default::default() });
        let (p, _exit) = going(60_000, 3.8);
        // Paused by the reader of its segments once it is far ahead, and
        // suspended by its task: nothing comes from FFmpeg while it stands
        // still, and its status doesn't go on saying 3.8×.
        p.pause.send_replace(true);
        p.suspended.store(true, Relaxed);
        *job.process.try_lock().unwrap() = Some(p);
        let process = job.status().process.unwrap();
        assert_eq!((process.speed, process.fps), (None, None));
        // What it made before still tells what its preset makes.
        let guard = job.process.try_lock().unwrap();
        let measured = job.measured(guard.as_ref().unwrap()).map(|(_, of_its_preset, _)| of_its_preset);
        assert_eq!(measured, Some(adaptive::Measured::Exactly(3.8)));
        guard.as_ref().unwrap().pause.send_replace(false);
        guard.as_ref().unwrap().suspended.store(false, Relaxed);
        drop(guard);
        assert_eq!(job.status().process.unwrap().speed, Some(3.8));
        // Where a process can't be suspended (macOS), one meant to pause
        // goes on at the read rate, and its status goes on saying so.
        job.process.try_lock().unwrap().as_ref().unwrap().pause.send_replace(true);
        let process = job.status().process.unwrap();
        assert_eq!((process.speed, process.fps), (Some(3.8), Some(91.0)));
    }

    #[test]
    fn seeks_just_past_a_process_restart_it_where_that_is_quicker() {
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), (0..=100).map(|i| i * 2_000).collect());
        job.plan.segment_seconds = 2.0;
        job.plan.throttle = true;
        let (_exit_tx, exited) = watch::channel(false);
        let p = Proc {
            start: 0,
            end: 100,
            place: Place::Disk,
            started: Instant::now(),
            next: Arc::new(AtomicU32::new(70)),
            lookahead: 6,
            pace: Arc::default(),
            exited,
            kill: None,
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        };
        let going = |speed: f64| {
            let at = Instant::now();
            let mut pace = p.pace.lock();
            *pace = Pace::default();
            pace.record(at, 140_000);
            pace.record(at + Duration::from_secs(3), 140_000 + (3_000.0 * speed) as i64);
        };
        going(1.0);
        assert_eq!(job.restart_wait(&p, 72), None, "no restart measured yet");
        job.runtime.lock().start_cost = Some(Duration::from_millis(1_100));
        job.runtime.lock().stop_cost = Some(Duration::from_millis(100));

        // Two segments past the one being made: 2.5 segments of 2 s at real
        // time, against 1.2 s to restart.
        let wait = job.restart_wait(&p, 72).unwrap();
        assert!((wait.as_secs_f64() - 5.0).abs() < 0.001, "{wait:?}");
        // The one being made: half a segment, 1 s, at the read rate.
        assert_eq!(job.restart_wait(&p, 70), None, "no quicker to restart");
        job.runtime.lock().start_cost = Some(Duration::from_millis(500));
        assert!(job.restart_wait(&p, 70).is_some(), "a quick start beats the read rate");
        job.runtime.lock().start_cost = Some(Duration::from_millis(1_100));
        // Held to the read rate, the one after it too: 1.5 segments, 3 s.
        assert!(job.restart_wait(&p, 71).is_some());
        // Where the encoder is what limits it, in its burst (100 s made of
        // 120) or slower than the read rate: a restart skips the segments
        // before, and is quicker only past the one being made and the next,
        // which a player fetching two at once may ask for first.
        p.next.store(50, Relaxed);
        assert!(job.restart_wait(&p, 52).is_some());
        p.next.store(70, Relaxed);
        going(0.7);
        assert!(job.restart_wait(&p, 72).is_some());
        assert_eq!(job.restart_wait(&p, 70), None);
        assert_eq!(job.restart_wait(&p, 71), None, "4.3 s to wait, but a skip passes a segment at least");
        going(8.0);
        assert_eq!(job.restart_wait(&p, 72), None, "0.6 s to wait at 8× real time");
        // Standing still (its input stopped coming): no wait to count.
        going(0.0);
        assert_eq!(job.restart_wait(&p, 72), None);
        going(1.05);
        // (c) A restart costing more than the wait.
        job.runtime.lock().start_cost = Some(Duration::from_secs(6));
        assert_eq!(job.restart_wait(&p, 72), None);
        job.runtime.lock().start_cost = Some(Duration::from_millis(1_100));
        // (d) Another request waits for a segment the process is about to make.
        let other = Waiting::register(&job, 71);
        assert_eq!(job.restart_wait(&p, 72), None);
        drop(other);
        let this = Waiting::register(&job, 72);
        assert!(job.restart_wait(&p, 72).is_some(), "the request itself doesn't count");
        drop(this);
        // Not throttled: the same past the one being made.
        job.plan.throttle = false;
        assert!(job.restart_wait(&p, 72).is_some());
        assert_eq!(job.restart_wait(&p, 70), None);
    }

    #[test]
    fn slots_go_back_however_their_holder_ends() {
        let background = Background::new();
        let slots = Arc::new(Slots::new(&Limits { max_jobs: 2, max_hw_jobs: 1 }, background.clone()));
        assert!(!background.held());
        let (hardware, software) = (slots.take(true).unwrap(), slots.take(true).unwrap());
        assert!(background.held(), "background work waits for transcodes");
        assert_eq!((hardware.hw, software.hw), (true, false));
        assert!(slots.take(false).is_none());
        drop(hardware);
        assert_eq!(slots.counts(), (1, 0));
        drop(software);
        assert_eq!(slots.counts(), (0, 0));
    }

    #[test]
    fn slots_fall_back_to_software() {
        let slots = Slots::new(&Limits { max_jobs: 2, max_hw_jobs: 1 }, Background::new());
        assert_eq!(slots.acquire(true), Some(true));
        assert_eq!(slots.acquire(true), Some(false));
        assert_eq!(slots.acquire(false), None);
        slots.release(true);
        assert_eq!(slots.counts(), (1, 0));
        assert_eq!(slots.acquire(true), Some(true));
        // Releasing more than was taken never underflows.
        let slots = Slots::new(&Limits { max_jobs: 0, max_hw_jobs: 0 }, Background::new());
        slots.release(true);
        assert_eq!(slots.counts(), (0, 0));
        assert_eq!(slots.acquire(true), Some(false), "at least one job, in software");
    }

    /// A job with the given segment boundaries whose segments live in `dir`.
    fn job(dir: &Path, boundaries: Vec<i64>) -> Job {
        let plan = Plan {
            duration_ms: *boundaries.last().unwrap(),
            split_at: boundaries.clone(),
            seek_at: boundaries.clone(),
            boundaries,
            segment_seconds: 4.0,
            video: None,
            audio: None,
            burn: None,
            throttle: false,
            catchup: false,
            warnings: vec![],
            segment_format: Default::default(),
            sound_read_apart: true,
        };
        let job = Job::new(
            "test".into(),
            JobRequest::default(),
            Arc::new(MediaInfo::default()),
            plan,
            dir.join("input.mkv"),
            dir.to_path_buf(),
            0,
        );
        Job { created_at_ms: 0, last_access_ms: AtomicI64::new(0), ..job }
    }

    /// A manager whose FFmpeg "works" but whose binaries are missing.
    fn manager(dir: &Path) -> Arc<JobManager> {
        let ff = Ffmpeg {
            ffmpeg: dir.join("no-ffmpeg"),
            ffprobe: dir.join("no-ffprobe"),
            caps: pley_transcoder_api::Capabilities { ffmpeg_available: true, ..Default::default() },
            segment_times_relative: true,
        };
        manager_with(dir, ff)
    }

    fn manager_with(dir: &Path, ff: Ffmpeg) -> Arc<JobManager> {
        let ff = Arc::new(ff);
        let metrics = Arc::new(Metrics::default());
        let prober = Arc::new(Prober::new(ff.clone(), metrics.clone(), 1));
        let background = Background::new();
        let keyframes = KeyframeStore::new(ff.clone(), metrics.clone(), background.clone(), dir.join("keyframes"));
        let extractor = Arc::new(Extractor::new(ff.clone(), prober.clone(), metrics.clone(), dir.join("subtitles"), 1));
        let limits = Limits { max_jobs: 2, max_hw_jobs: 1 };
        let capabilities = Some(dir.join("capabilities.json"));
        JobManager::new(
            ff,
            prober,
            keyframes,
            extractor,
            metrics,
            dir.join("jobs"),
            None,
            capabilities,
            limits,
            background,
        )
    }

    /// HDR10's static metadata, read from a file's first frames where the
    /// server's media info predates it, is read once a file: later jobs take
    /// it from what was read, until the file changes.
    #[tokio::test]
    async fn a_files_hdr10_metadata_is_read_once_until_it_changes() {
        let dir = tempfile::tempdir().unwrap();
        let mgr = manager(dir.path());
        let input = dir.path().join("film.mkv");
        std::fs::write(&input, b"not really a film").unwrap();
        let mut media = MediaInfo::default();
        media.streams.push(MediaStream { kind: pley_transcoder_api::StreamKind::Video, ..Default::default() });

        // No ffprobe here: nothing read, so nothing remembered, and the
        // next job reads again.
        let read = mgr.with_hdr10_metadata(&input, &media, 0).await;
        assert_eq!(read.video().unwrap().hdr10_metadata, None);
        assert!(mgr.hdr10_metadata.lock().is_empty());
        // Nor where the media info said the metadata is there but not the
        // peak, from before that was read: it stays as it was, unremembered.
        let mut before_peak = media.clone();
        let video = &mut before_peak.streams[0];
        (video.codec, video.dynamic_range, video.hdr10_metadata) =
            ("hevc".into(), Some(pley_transcoder_api::DynamicRange::Hdr10), Some(true));
        let read = mgr.with_hdr10_metadata(&input, &before_peak, 0).await;
        assert_eq!(read, before_peak);
        assert!(mgr.hdr10_metadata.lock().is_empty());
        // What a read said is what the next job gets, unread: the peak too.
        let file = std::fs::metadata(&input).unwrap();
        let said = ((file.len(), file.modified().ok()), (Some(true), Some(4000)));
        mgr.hdr10_metadata.lock().insert((input.clone(), 0), said);
        let again = mgr.with_hdr10_metadata(&input, &media, 0).await;
        assert_eq!(again.video().unwrap().hdr10_metadata, Some(true));
        assert_eq!(again.video().unwrap().hdr10_peak, Some(4000));
        // The file's other video stream is its own: read for itself, and
        // the first left as it was.
        let mut two = media.clone();
        two.streams.push(MediaStream { index: 1, kind: pley_transcoder_api::StreamKind::Video, ..Default::default() });
        let other = mgr.with_hdr10_metadata(&input, &two, 1).await;
        assert_eq!(other, two);
        // A changed file is read again.
        std::fs::write(&input, b"another film, longer than the first").unwrap();
        let changed = mgr.with_hdr10_metadata(&input, &media, 0).await;
        assert_eq!(changed.video().unwrap().hdr10_metadata, None);
        assert_eq!(changed.video().unwrap().hdr10_peak, None);
    }

    #[tokio::test]
    async fn implausible_durations_from_the_server_are_probed_again() {
        use pley_transcoder_api::{AudioRequest, MediaStream, StreamKind};
        let dir = crate::testing::tempdir();
        let input = dir.path().join("song.flac");
        std::fs::write(&input, b"not really audio").unwrap();
        let jobs = manager(dir.path());
        let request = |duration_ms: i64| JobRequest {
            input: input.to_string_lossy().into_owned(),
            media: Some(MediaInfo {
                duration_ms: Some(duration_ms),
                streams: vec![MediaStream {
                    index: 0,
                    kind: StreamKind::Audio,
                    codec: "flac".into(),
                    sample_rate: Some(44_100),
                    ..Default::default()
                }],
                ..Default::default()
            }),
            audio: Some(AudioRequest::default()),
            ..Default::default()
        };
        // A believable duration is used as it is (nothing is produced without
        // ffmpeg, but the job exists).
        let created = jobs.create(request(60_000)).await.unwrap();
        assert_eq!(created.segment_count, 15);
        // 1e12 s would be 250 billion segments: never trusted, the file is
        // probed again (and ffprobe is missing too, which isn't the file's fault).
        let err = jobs.create(request(1_000_000_000_000_000)).await.unwrap_err();
        assert!(matches!(&err, ApiError::Internal(e) if format!("{e:#}").contains("probe failed")), "{err:?}");
        assert_eq!(jobs.list().len(), 1);
    }

    /// A job's start holds even what waits only for starts, while it is
    /// created and until its FFmpeg has made its first segments; background
    /// work waits on while the FFmpeg runs. Needs FFmpeg on the PATH (skipped
    /// otherwise).
    #[tokio::test(flavor = "multi_thread")]
    async fn starting_jobs_hold_background_work() {
        use pley_transcoder_api::{VideoMode, VideoRequest};
        if !crate::testing::has_encoder("libx264") {
            return;
        }
        let dir = crate::testing::tempdir();
        let input = dir.path().join("clip.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=25:duration=30")
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let ff = Ffmpeg {
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            caps: pley_transcoder_api::Capabilities {
                ffmpeg_available: true,
                ffprobe_available: true,
                ..Default::default()
            },
            segment_times_relative: true,
        };
        let jobs = manager_with(dir.path(), ff);
        let background = jobs.background.clone();
        let seen = Arc::new(AtomicBool::new(false));
        let waited = Arc::new(AtomicBool::new(false));
        let watch = tokio::spawn({
            let (background, seen, waited) = (background.clone(), seen.clone(), waited.clone());
            async move {
                loop {
                    if background.starting() {
                        seen.store(true, Relaxed);
                    }
                    if background.waited() {
                        waited.store(true, Relaxed);
                    }
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            }
        });
        let created = jobs
            .create(JobRequest {
                input: input.to_string_lossy().into_owned(),
                video: Some(VideoRequest { mode: VideoMode::Copy, ..Default::default() }),
                segment_seconds: Some(2.0),
                ..Default::default()
            })
            .await
            .unwrap();
        let job = jobs.get(&created.id).unwrap();
        jobs.segment(&job, STARTED_AFTER - 1).await.unwrap();
        watch.abort();
        assert!(seen.load(Relaxed), "held while the job started");
        assert!(waited.load(Relaxed), "its player waited");
        assert!(job.runtime.lock().start_cost.is_some(), "what a restart for a waiting player costs");
        let deadline = Instant::now() + Duration::from_secs(5);
        while background.starting() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!background.starting(), "started once its first segments are out");
        assert!(!background.waited());
        jobs.remove(&created.id).await;
        tokio::time::sleep(background::AFTER_TRANSCODE + Duration::from_millis(100)).await;
        assert!(!background.held(), "free once nothing transcodes");
    }

    /// A hardware encoder that fails before its first segment hands the job
    /// to the software one. Needs FFmpeg on the PATH (skipped otherwise).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_hardware_encoder_that_fails_hands_the_job_to_software() {
        use pley_transcoder_api::{EncoderInfo, HwAccel, VideoRequest};
        if !crate::testing::has_encoder("libx264") {
            return;
        }
        let dir = crate::testing::tempdir();
        let input = dir.path().join("clip.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=25:duration=10")
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let encoder = |name: &str, hardware: bool, accel: HwAccel| EncoderInfo {
            name: name.into(),
            codec: VideoCodec::H264,
            hardware,
            accel,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let ff = Ffmpeg {
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            caps: pley_transcoder_api::Capabilities {
                ffmpeg_available: true,
                ffprobe_available: true,
                // One FFmpeg doesn't know: it fails at once, as a broken
                // driver's would.
                encoders: vec![
                    encoder("h264_pley_broken", true, HwAccel::Amf),
                    encoder("libx264", false, HwAccel::None),
                ],
                ..Default::default()
            },
            segment_times_relative: true,
        };
        let jobs = manager_with(dir.path(), ff);
        let created = jobs
            .create(JobRequest {
                input: input.to_string_lossy().into_owned(),
                video: Some(VideoRequest::default()),
                segment_seconds: Some(2.0),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(created.video.as_ref().and_then(|v| v.encoder.as_deref()), Some("h264_pley_broken"));
        let job = jobs.get(&created.id).unwrap();
        jobs.segment(&job, 0).await.expect("made in software");
        let status = job.status();
        assert_eq!(status.video.as_ref().and_then(|v| v.encoder.as_deref()), Some("libx264"));
        assert!(status.warnings.iter().any(|w| w.contains("hardware encoder failed")), "{:?}", status.warnings);
        assert_eq!(status.process.map(|p| p.hardware), Some(false));
        assert_eq!(jobs.hardware_failures.load(Relaxed), 1);
        jobs.remove(&created.id).await;
    }

    /// HDR10 tone mapped on the CPU by tonemapx comes out SDR: 8-bit H.264
    /// in BT.709. Media info from before probes read HDR10's peak, as the
    /// server keeps it, has the first frames read for it, and tonemapx is
    /// told it. Needs FFmpeg with libx264, libx265 and tonemapx (Pley's
    /// FFmpeg) on the PATH, and is skipped without tonemapx either way.
    #[tokio::test(flavor = "multi_thread")]
    async fn hdr10_tone_mapped_by_tonemapx_comes_out_sdr() {
        use pley_transcoder_api::{EncoderInfo, HwAccel, StreamKind, Tonemapper, VideoRequest};
        if !crate::testing::has_encoder("libx264")
            || !crate::testing::has_encoder("libx265")
            || !crate::testing::has_build_filter("tonemapx")
        {
            return;
        }
        let dir = crate::testing::tempdir();
        let input = dir.path().join("hdr10.mkv");
        // Mastered at 4000 cd/m², its brightest pixel at 1500.
        let x265 = "log-level=error:keyint=25:min-keyint=25:scenecut=0:hdr10=1:repeat-headers=1:colorprim=bt2020:\
                    transfer=smpte2084:colormatrix=bt2020nc:master-display=G(13250,34500)B(7500,3000)R(34000,16000)\
                    WP(15635,16450)L(40000000,50):max-cll=1500,400";
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=640x360:rate=25:duration=6")
            .args(["-c:v", "libx265", "-preset", "ultrafast", "-pix_fmt", "yuv420p10le", "-x265-params", x265])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let x264 = EncoderInfo {
            name: "libx264".into(),
            codec: VideoCodec::H264,
            hardware: false,
            accel: HwAccel::None,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let caps = pley_transcoder_api::Capabilities {
            ffmpeg_available: true,
            ffprobe_available: true,
            encoders: vec![x264],
            tonemappers: vec![Tonemapper::Zscale],
            tonemapx: true,
            ..Default::default()
        };
        let ff = Ffmpeg { ffmpeg: "ffmpeg".into(), ffprobe: "ffprobe".into(), caps, segment_times_relative: true };
        let jobs = manager_with(dir.path(), ff);
        let mut media = (*jobs.prober.probe(&input).await.unwrap()).clone();
        let video = media.streams.iter_mut().find(|s| s.kind == StreamKind::Video).unwrap();
        assert_eq!((video.hdr10_metadata, video.hdr10_peak), (Some(true), Some(1500)), "MaxCLL before the master's");
        video.hdr10_peak = None;
        let created = jobs
            .create(JobRequest {
                input: input.to_string_lossy().into_owned(),
                media: Some(media),
                video: Some(VideoRequest { max_height: Some(360), ..Default::default() }),
                segment_seconds: Some(2.0),
                ..Default::default()
            })
            .await
            .unwrap();
        let plan = created.video.as_ref().unwrap();
        assert_eq!((plan.tonemap, plan.tonemapx), (Some(Tonemapper::Zscale), true));
        let job = jobs.get(&created.id).unwrap();
        let tonemapx = job.plan.video.as_ref().and_then(|v| v.tonemapx);
        assert_eq!(tonemapx.map(|t| (t.peak, t.reshape)), Some((Some(1500), false)));
        let segment = jobs.segment(&job, 0).await.unwrap();
        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-show_entries"])
            .arg("stream=codec_name,pix_fmt,color_transfer,color_primaries,color_space")
            .args(["-of", "csv=p=0"])
            .arg(&segment)
            .output()
            .unwrap();
        let shown = String::from_utf8_lossy(&out.stdout);
        // MPEG-TS lists the stream under its program too.
        assert!(shown.lines().any(|l| l.trim() == "h264,yuv420p,bt709,bt709,bt709"), "{shown}");
        jobs.remove(&created.id).await;
    }

    #[test]
    fn job_files_are_named_by_rendition() {
        for (name, file) in [
            ("master.m3u8", Some(JobFile::Master)),
            ("index.m3u8", Some(JobFile::Playlist(0))),
            ("v2.m3u8", Some(JobFile::Playlist(2))),
            ("12.ts", Some(JobFile::Segment(0, 12, SegmentFormat::Ts))),
            ("v1-12.ts", Some(JobFile::Segment(1, 12, SegmentFormat::Ts))),
            ("12.m4s", Some(JobFile::Segment(0, 12, SegmentFormat::Fmp4))),
            ("v1-12.m4s", Some(JobFile::Segment(1, 12, SegmentFormat::Fmp4))),
            ("init.mp4", Some(JobFile::Init(0))),
            ("v2-init.mp4", Some(JobFile::Init(2))),
            ("v0.m3u8", None),
            ("v0-3.ts", None),
            ("v0-3.m4s", None),
            ("v0-init.mp4", None),
            ("-init.mp4", None),
            ("v-init.mp4", None),
            ("init.ts", None),
            ("init.m4s", None),
            ("12.m4s.p3", None),
            ("12.mp4", None),
            ("v1.ts", None),
            ("v1.m4s", None),
            ("x.m3u8", None),
            ("12.jpg", None),
        ] {
            assert_eq!(JobFile::parse(name), file, "{name}");
        }
    }

    /// A clip FFmpeg makes, and a manager whose only encoder is libx264
    /// (`None` without FFmpeg).
    fn with_ffmpeg(dir: &Path, size: &str) -> Option<(PathBuf, Arc<JobManager>)> {
        use pley_transcoder_api::{EncoderInfo, HwAccel};
        if !crate::testing::has_encoder("libx264") {
            return None;
        }
        let input = dir.join("clip.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg(format!("testsrc2=size={size}:rate=25:duration=10"))
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let x264 = EncoderInfo {
            name: "libx264".into(),
            codec: VideoCodec::H264,
            hardware: false,
            accel: HwAccel::None,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let caps = pley_transcoder_api::Capabilities {
            ffmpeg_available: true,
            ffprobe_available: true,
            encoders: vec![x264],
            ..Default::default()
        };
        let ff = Ffmpeg { ffmpeg: "ffmpeg".into(), ffprobe: "ffprobe".into(), caps, segment_times_relative: true };
        Some((input, manager_with(dir, ff)))
    }

    /// When the first video packet of a segment is shown, in seconds.
    fn first_video_pts(segment: &Path) -> f64 {
        let out = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-select_streams", "v:0", "-read_intervals", "%+#1"])
            .args(["-show_entries", "packet=pts_time", "-of", "csv=p=0"])
            .arg(segment)
            .output()
            .unwrap();
        // "5.400000," (with the packet's side data after it).
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines().next().and_then(|l| l.split(',').next()).and_then(|t| t.trim().parse().ok()).unwrap()
    }

    #[tokio::test]
    async fn a_new_bitrate_remakes_what_the_player_has_not_fetched() {
        use pley_transcoder_api::VideoRequest;
        let dir = crate::testing::tempdir();
        let Some((_, jobs)) = with_ffmpeg(dir.path(), "320x240") else { return };
        // Noise, so that the bitrate asked for is what limits the encoder.
        let input = dir.path().join("noisy.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=1280x720:rate=25:duration=10,noise=alls=60:allf=t+u")
            .args(["-c:v", "libx264", "-preset", "ultrafast", "-g", "25"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        let created = jobs
            .create(JobRequest {
                input: input.to_string_lossy().into_owned(),
                video: Some(VideoRequest { max_bitrate_kbps: Some(6_000), ..Default::default() }),
                segment_seconds: Some(2.0),
                ..Default::default()
            })
            .await
            .unwrap();
        let job = jobs.get(&created.id).unwrap();
        let size = |path: &Path| std::fs::metadata(path).unwrap().len();
        let before: Vec<(u64, f64)> = {
            let mut made = Vec::new();
            for n in 0..5 {
                let path = jobs.segment(&job, n).await.unwrap();
                made.push((size(&path), first_video_pts(&path)));
            }
            made
        };
        // The player has asked for segment 1: from segment 3 on, the stream goes on at 1.5 Mbps.
        job.last_requested.store(1, Relaxed);
        let own = job.plan.video.as_ref().unwrap().bitrate_kbps;
        assert_eq!(job.status().video.unwrap().bitrate_kbps, Some(own));
        assert_eq!(jobs.set_bitrate(&job, 1_500).await.unwrap(), 1_500);
        assert_eq!(job.status().video.unwrap().bitrate_kbps, Some(1_500), "its status says what it makes now");
        // (A process still running restarts at once: segment 3 may be made again already.)
        assert!(job.is_ready(1) && job.is_ready(2), "what the player may be fetching stays");
        assert_eq!(size(&job.segment_path(2)), before[2].0, "and is the same");
        for (n, &(old_size, old_pts)) in before.iter().enumerate().skip(3) {
            let path = jobs.segment(&job, n as u32).await.unwrap();
            assert!(size(&path) * 2 < old_size, "segment {n}: {} bytes, {old_size} before", size(&path));
            // Laid out as before: the player plays on from the same playlist.
            assert!((first_video_pts(&path) - old_pts).abs() < 0.001, "segment {n} starts where it did");
        }
        // Asked again, nothing changes; never above the job's own, nor below 1 Mbps.
        assert_eq!(jobs.set_bitrate(&job, 1_500).await.unwrap(), 1_500);
        assert_eq!(jobs.set_bitrate(&job, 50_000).await.unwrap(), own);
        assert_eq!(jobs.set_bitrate(&job, 10).await.unwrap(), MIN_BITRATE_KBPS);
        jobs.remove(&created.id).await;
    }

    #[tokio::test]
    async fn variants_are_laid_out_alike_and_made_one_at_a_time() {
        use pley_transcoder_api::{VariantRequest, VideoRequest};
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_ffmpeg(dir.path(), "1280x720") else { return };
        let variant =
            |w, h, kbps| VariantRequest { max_width: Some(w), max_height: Some(h), max_bitrate_kbps: Some(kbps) };
        let created = jobs
            .create(JobRequest {
                input: input.to_string_lossy().into_owned(),
                video: Some(VideoRequest::default()),
                segment_seconds: Some(2.0),
                variants: vec![
                    variant(854, 480, 1_200),
                    // No smaller than the one above: left out.
                    variant(1280, 720, 1_000),
                    variant(640, 360, 600),
                ],
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(created.variants, 2);
        let job = jobs.get(&created.id).unwrap();

        // Listed highest first, each with its playlist and its segments' names.
        let master = job.master_playlist();
        let listed: Vec<(&str, &str)> = master
            .lines()
            .zip(master.lines().skip(1))
            .filter(|(info, _)| info.starts_with("#EXT-X-STREAM-INF"))
            .map(|(info, uri)| (info.split("RESOLUTION=").nth(1).unwrap().split(',').next().unwrap(), uri))
            .collect();
        assert_eq!(listed, [("1280x720", "index.m3u8"), ("854x480", "v1.m3u8"), ("640x360", "v2.m3u8")], "{master}");
        let renditions = job.renditions();
        assert!(renditions[1].playlist().contains("\nv1-0.ts\n"));
        assert_eq!(renditions[1].playlist().replace("v1-", ""), job.playlist(), "the same segments");

        // The player starts on the job's own, then moves down a rendition at
        // segment 2: the first stops, and the job tells of the second.
        let (_, top) = jobs.rendition_segment(&job, 0, 1).await.unwrap();
        let (_, lower) = jobs.rendition_segment(&job, 1, 2).await.unwrap();
        assert!(lower.starts_with(dir.path().join("jobs").join(&created.id).join("v1")), "{}", lower.display());
        let status = job.status();
        assert_eq!((status.id.as_str(), status.rendition, status.variants), (created.id.as_str(), 1, 2));
        assert_eq!(status.video.and_then(|v| v.width_out), Some(854));
        let stopped = async {
            while job.process.lock().await.as_ref().is_some_and(Proc::running) {
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(10), stopped).await.expect("the first rendition stops");

        // Seamless: the second's segment 2 starts when the first's would.
        let (_, top_2) = jobs.rendition_segment(&job, 0, 2).await.unwrap();
        assert!((first_video_pts(&lower) - first_video_pts(&top_2)).abs() < 0.001);
        assert!(first_video_pts(&top) < first_video_pts(&top_2));
        assert_eq!(job.status().rendition, 0);
        jobs.remove(&created.id).await;
        assert!(!dir.path().join("jobs").join(&created.id).exists(), "the variants' folders with it");
    }

    #[tokio::test]
    async fn hardware_failing_jobs_have_the_encoders_tested_again() {
        let dir = crate::testing::tempdir();
        let jobs = manager(dir.path());
        let cache = dir.path().join("capabilities.json");
        std::fs::write(&cache, "{}").unwrap();
        for _ in 1..HARDWARE_FAILURES {
            jobs.hardware_failed();
        }
        assert!(cache.exists(), "a job or two: the hardware may be busy");
        jobs.hardware_failed();
        assert!(!cache.exists(), "tested again at the next start");
    }

    #[test]
    fn only_a_hardware_process_failing_before_its_first_segment_hands_over() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000, 12_000]);
        let (metrics, tail) = (Metrics::default(), Mutex::new(VecDeque::new()));
        let exits = |hardware: bool, start: u32, next: u32, killed: bool| {
            job.runtime.lock().process = Some(ProcessStatus { hardware, start_segment: start, ..Default::default() });
            job.on_exit(0, 3, next, Ok(exit(1)), killed, None, &tail, &metrics);
            job.runtime.lock().hardware_failed
        };
        assert!(!exits(true, 1, 1, true), "stopped on purpose");
        assert!(!exits(true, 1, 2, false), "it made segment 1: the encoder works");
        assert!(!exits(false, 1, 1, false), "software");
        assert!(exits(true, 1, 1, false));
    }

    #[test]
    fn playlists_list_every_segment_with_its_length() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_400, 10_500]);
        assert_eq!(
            job.playlist(),
            "#EXTM3U\n#EXT-X-VERSION:3\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n\
             #EXTINF:4.000,\n0.ts\n#EXTINF:4.400,\n1.ts\n#EXTINF:2.100,\n2.ts\n#EXT-X-ENDLIST\n",
            "the target duration covers the longest segment"
        );
    }

    #[test]
    fn segments_become_ready_once() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000, 12_000]);
        job.mark_ready(1, Place::Disk);
        job.mark_ready(1, Place::Disk);
        job.mark_ready(7, Place::Disk);
        assert_eq!(job.ready_count.load(Relaxed), 1, "counted once; out of range ignored");
        assert!(job.is_ready(1) && !job.is_ready(0) && !job.is_ready(7));
        assert_eq!(job.first_ready(0, 3), Some(1));
        assert_eq!(job.first_ready(2, 3), None);
        assert_eq!(job.status().segments_ready, 1);
        assert_eq!(job.segment_path(2), dir.path().join("2.ts"));
        job.record_served(1_000);
        job.record_served(500);
        let status = job.status();
        assert_eq!((status.served_segments, status.served_bytes), (2, 1_500));
    }

    #[tokio::test]
    async fn a_request_going_away_wakes_the_others() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000]);
        let first = Waiting::register(&job, 0);
        // Another request, held back while the first waits.
        let notified = job.notify.notified();
        tokio::pin!(notified);
        notified.as_mut().enable();
        drop(first);
        let woken = tokio::time::timeout(Duration::from_millis(100), notified).await;
        assert!(woken.is_ok(), "it looks again now, not at its next tick");
    }

    #[test]
    fn woken_requests_see_the_process_past_the_finished_segment() {
        use std::task::{Context, Wake, Waker};
        /// Where the process was when the request was woken.
        struct Seen {
            next: Arc<AtomicU32>,
            at_wake: Mutex<Option<u32>>,
        }
        impl Wake for Seen {
            fn wake(self: Arc<Self>) {
                *self.at_wake.lock() = Some(self.next.load(Relaxed));
            }
        }
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000]);
        let next = Arc::new(AtomicU32::new(0));
        let seen = Arc::new(Seen { next: next.clone(), at_wake: Mutex::new(None) });
        let waker = Waker::from(seen.clone());
        let mut notified = std::pin::pin!(job.notify.notified());
        assert!(notified.as_mut().poll(&mut Context::from_waker(&waker)).is_pending());
        segment_written(&job, &next, 0, Place::Disk);
        assert_eq!(*seen.at_wake.lock(), Some(1), "the process had moved on when the request woke");
        assert!(job.is_ready(0));
    }

    #[test]
    fn requests_count_as_waiting_while_they_wait() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000]);
        let first = Waiting::register(&job, 1);
        let second = Waiting::register(&job, 1);
        assert!(job.is_awaited(|n| n == 1));
        drop(first);
        assert!(job.is_awaited(|n| n == 1), "the other request still waits");
        drop(second);
        assert!(!job.is_awaited(|n| n == 1));
    }

    #[cfg(unix)]
    fn exit(code: i32) -> ExitStatus {
        use std::os::unix::process::ExitStatusExt;
        ExitStatus::from_raw(code << 8)
    }

    #[cfg(windows)]
    fn exit(code: u32) -> ExitStatus {
        use std::os::windows::process::ExitStatusExt;
        ExitStatus::from_raw(code)
    }

    #[test]
    fn process_exits_decide_the_job_state() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000]);
        let metrics = Metrics::default();
        let tail = Mutex::new(VecDeque::new());
        job.on_exit(0, 2, 2, Ok(exit(0)), false, None, &tail, &metrics);
        assert_eq!(job.status().state, JobState::Finished, "produced up to the end");
        job.on_exit(0, 1, 1, Ok(exit(0)), false, None, &tail, &metrics);
        assert_eq!(job.status().state, JobState::Idle, "the window ended before the file did");
        job.on_exit(0, 2, 1, Ok(exit(1)), true, None, &tail, &metrics);
        assert_eq!(job.status().state, JobState::Idle, "stopped on purpose is no failure");
        assert_eq!(metrics.process_failures.load(Relaxed), 0);

        // A failure keeps the end of ffmpeg's output.
        tail.lock().extend(["one", "two", "three", "four", "five"].map(String::from));
        job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        let status = job.status();
        assert_eq!(status.state, JobState::Failed);
        assert_eq!(status.last_error.as_deref(), Some("two | three | four | five"));
        job.on_exit(0, 2, 1, Err(std::io::Error::other("gone")), false, None, &Mutex::new(VecDeque::new()), &metrics);
        assert!(job.status().last_error.unwrap().contains("could not be awaited: gone"));
        assert_eq!(metrics.process_failures.load(Relaxed), 2);
        assert_eq!(metrics.jobs_failed.load(Relaxed), 1, "a failing job counts once");
        assert_eq!(job.runtime.lock().failures.get(&1), Some(&2), "failures per start segment");
    }

    #[test]
    fn a_process_stopped_long_ago_leaves_the_running_one_be() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000, 8_000]);
        let (metrics, tail) = (Metrics::default(), Mutex::new(VecDeque::new()));
        {
            let mut rt = job.runtime.lock();
            rt.generation = 2;
            rt.state = JobState::Running;
            rt.process = Some(ProcessStatus { pid: Some(7), ..Default::default() });
        }
        // The first process, which outlived its stop by seconds...
        job.on_exit(1, 2, 1, Ok(exit(1)), true, None, &tail, &metrics);
        let status = job.status();
        assert_eq!((status.state, status.process.and_then(|p| p.pid)), (JobState::Running, Some(7)));
        // ...then the second, the running one.
        job.on_exit(2, 2, 1, Ok(exit(1)), true, None, &tail, &metrics);
        let status = job.status();
        assert_eq!((status.state, status.process), (JobState::Idle, None));
    }

    #[test]
    fn progress_lines_update_the_running_process() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), vec![0, 4_000]);
        let block = |pairs: &[(&str, &str)]| -> HashMap<String, String> {
            pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
        };
        job.update_progress(&block(&[("fps", "50")]), 0, None, true);
        assert!(job.status().process.is_none(), "no process, nothing to update");

        job.runtime.lock().process = Some(ProcessStatus::default());
        job.update_progress(
            &block(&[
                ("frame", "120"),
                ("fps", "48.5"),
                ("speed", " 2.1x"),
                ("bitrate", "3000.5kbits/s"),
                ("out_time_us", "5000000"),
                ("drop_frames", "2"),
            ]),
            12_000,
            None,
            true,
        );
        let p = job.status().process.unwrap();
        assert_eq!((p.frame, p.fps, p.speed, p.bitrate_kbps), (Some(120), Some(48.5), Some(2.1), Some(3000.5)));
        // How fast it went lately wins over FFmpeg's average since it started.
        job.update_progress(&block(&[("speed", "6.2x")]), 12_000, Some(1.0), true);
        assert_eq!(job.status().process.unwrap().speed, Some(1.0));
        assert_eq!((p.out_time_ms, p.drop_frames), (17_000, Some(2)), "absolute media time");
        // The frames a second with it: FFmpeg's 150 at 6.2× are 24.2 for
        // each second of video, whatever it makes now.
        job.update_progress(&block(&[("speed", "6.2x"), ("fps", "150")]), 12_000, Some(2.0), true);
        let p = job.status().process.unwrap();
        assert_eq!((p.speed, p.fps.map(|fps| (fps * 10.0).round())), (Some(2.0), Some(484.0)));
        // Where the video's frame rate is known, by that: a process's first
        // averages gave 19 frames to a second of a 24 fps film.
        assert_eq!(frames_a_second(Some(4.3), Some(24.0), Some((110.0, 5.74))), Some(4.3 * 24.0));
        assert_eq!(frames_a_second(None, Some(24.0), Some((110.0, 5.74))), None, "no speed yet");

        // Once it was paused, FFmpeg's averages count the time it stood
        // still: 0.5× and 12 frames a second of a process that keeps ahead.
        // Nothing is said until its speed is measured again.
        let after_a_pause = block(&[("speed", "0.5x"), ("fps", "12")]);
        job.update_progress(&after_a_pause, 12_000, None, false);
        let p = job.status().process.unwrap();
        assert_eq!((p.speed, p.fps), (None, None));
        job.update_progress(&after_a_pause, 12_000, Some(2.0), false);
        let p = job.status().process.unwrap();
        assert_eq!((p.speed, p.fps), (Some(2.0), Some(48.0)));

        // Values ffmpeg doesn't know yet.
        job.update_progress(
            &block(&[("fps", "0.00"), ("speed", "N/A"), ("bitrate", "N/A"), ("out_time_us", "-9223372036854775807")]),
            12_000,
            None,
            true,
        );
        let p = job.status().process.unwrap();
        assert_eq!((p.fps, p.speed, p.bitrate_kbps), (None, None, None));
        assert_eq!(p.out_time_ms, 17_000, "a negative time keeps the last one");
    }

    #[tokio::test]
    async fn a_gpu_that_cant_decode_is_said_so() {
        let dir = crate::testing::tempdir();
        let job = Arc::new(job(dir.path(), vec![0, 4_000]));
        let tail = Arc::new(Mutex::new(VecDeque::new()));
        let pace = Arc::new(Mutex::new(Pace::default()));
        let stderr: &[u8] = b"frame=1\nprogress=continue\n\
            [hevc @ 000001c1] Failed setup for format vulkan: hwaccel initialisation returned error.\n\
            frame=2\nprogress=continue\n";
        read_progress(job.clone(), stderr, 0, tail.clone(), pace, 0).await;
        assert!(job.runtime.lock().decoded_in_software);
        assert_eq!(job.status().warnings, ["GPU decoding failed, using the CPU"]);
        assert_eq!(tail.lock().len(), 1, "the line is kept for a failure's message too");

        let fine = Arc::new(self::job(dir.path(), vec![0, 4_000]));
        read_progress(fine.clone(), &b"frame=1\nprogress=continue\n"[..], 0, tail, Arc::default(), 0).await;
        assert!(!fine.runtime.lock().decoded_in_software && fine.status().warnings.is_empty());
    }

    #[test]
    fn a_gpu_that_cant_decode_shows_the_cpu_decoding() {
        use pley_transcoder_api::{EncoderInfo, GpuPipeline, HwAccel, MediaStream, StreamKind, VideoRequest};
        let dir = crate::testing::tempdir();
        let nvenc = EncoderInfo {
            name: "h264_nvenc".into(),
            codec: VideoCodec::H264,
            hardware: true,
            accel: HwAccel::Nvenc,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let ff = Ffmpeg {
            ffmpeg: "ffmpeg".into(),
            ffprobe: "ffprobe".into(),
            caps: pley_transcoder_api::Capabilities {
                encoders: vec![nvenc],
                hwaccels: vec!["cuda".into()],
                gpu_pipelines: vec![GpuPipeline {
                    accel: HwAccel::Nvenc,
                    codecs: vec!["h264".into()],
                    ..Default::default()
                }],
                ..Default::default()
            },
            segment_times_relative: true,
        };
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "h264".into(),
            width: Some(1920),
            height: Some(1080),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req =
            JobRequest { input: "/media/movie.mkv".into(), video: Some(VideoRequest::default()), ..Default::default() };
        let mut job = job(dir.path(), vec![0, 4_000, 8_000]);
        job.plan = Plan::build(&req, &media, &ff, None).unwrap();
        job.media = Arc::new(media);
        let shown = |job: &Job| job.status().video.map(|v| (v.decoder, v.pipeline)).unwrap();
        assert_eq!(shown(&job), (Some("cuda".into()), Some("gpu".into())));

        job.decoded_in_software();
        assert_eq!(shown(&job), (Some("cpu".into()), Some("hybrid".into())));
    }

    /// Where FFmpeg decodes on the CPU a video the GPU couldn't (NVIDIA's,
    /// beside a software encode on the automatic preset), what its process
    /// makes is kept under the kind of encode it is there, from the moment
    /// it says so, and the job's next process of that kind starts under it.
    /// A process stopped since changes no other's kind.
    #[tokio::test]
    async fn speeds_made_where_the_gpu_couldnt_decode_are_kept_as_the_cpus() {
        use pley_transcoder_api::{EncoderInfo, HwAccel, MediaStream, StreamKind, VideoRequest};
        let dir = crate::testing::tempdir();
        let ff = || {
            let encoder = |name: &str, accel: HwAccel| EncoderInfo {
                name: name.into(),
                codec: VideoCodec::H264,
                hardware: accel != HwAccel::None,
                accel,
                main10: false,
                low_power: false,
                reorder_frames: None,
            };
            Ffmpeg {
                ffmpeg: dir.path().join("no-ffmpeg"),
                ffprobe: dir.path().join("no-ffprobe"),
                caps: pley_transcoder_api::Capabilities {
                    ffmpeg_available: true,
                    encoders: vec![encoder("h264_nvenc", HwAccel::Nvenc), encoder("libx264", HwAccel::None)],
                    hwaccels: vec!["cuda".into()],
                    ..Default::default()
                },
                segment_times_relative: true,
            }
        };
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "h264".into(),
            width: Some(1920),
            height: Some(1080),
            frame_rate: Some(24.0),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(60_000), streams: vec![video], ..Default::default() };
        let mut req =
            JobRequest { input: "/media/movie.mkv".into(), video: Some(VideoRequest::default()), ..Default::default() };
        req.options.hwaccel = HwAccel::None;
        req.options.preset = Some(adaptive::AUTO.into());
        let plan = Plan::build(&req, &media, &ff(), None).unwrap();
        let v = plan.video.as_ref().unwrap();
        assert_eq!((v.hw_decode.as_deref(), v.encoder.as_ref().map(|e| e.hardware)), (Some("cuda"), Some(false)));
        // On the CPU, it is what a job planned to decode there is.
        let (on_gpu, on_cpu) = (plan.encode_kind(&media), plan.without_gpu_decoding().encode_kind(&media));
        req.options.hardware_decoding = false;
        assert_eq!(on_cpu, Plan::build(&req, &media, &ff(), None).unwrap().encode_kind(&media));
        assert!(on_gpu.is_some() && on_gpu != on_cpu, "{on_gpu:?}");

        let mut job = job(dir.path(), plan.boundaries.clone());
        (job.plan, job.media) = (plan.clone(), Arc::new(media));
        let job = Arc::new(job);
        // Its second process, as started: at `faster`, on the GPU's kind.
        let (kind, kind_on_cpu) = job.encode_kinds(&plan);
        assert_eq!((&kind, &kind_on_cpu), (&on_gpu, &on_cpu));
        {
            let mut rt = job.runtime.lock();
            (rt.generation, rt.kind, rt.kind_on_cpu) = (2, kind, kind_on_cpu);
            rt.state = JobState::Running;
            rt.process = Some(ProcessStatus::default());
            rt.preset = Some((3, Instant::now()));
        }
        let fell_back = |generation: u64| {
            let stderr: &[u8] =
                b"[h264 @ 0x55d0] Failed setup for format cuda: hwaccel initialisation returned error.\n";
            read_progress(job.clone(), stderr, 0, Arc::default(), Arc::default(), generation)
        };
        // Said by the process before it: the job says so, its kind stays.
        fell_back(1).await;
        assert!(job.runtime.lock().decoded_in_software);
        assert_eq!(job.runtime.lock().kind, on_gpu);
        // Said by its own: the CPU's kind from then on, and from the start
        // for the next process of the GPU's.
        fell_back(2).await;
        assert_eq!(job.runtime.lock().kind, on_cpu);
        assert_eq!(job.encode_kinds(&plan), (on_cpu.clone(), on_cpu.clone()));

        // It makes three times real time: learned for the CPU's kind alone.
        let jobs = manager_with(dir.path(), ff());
        jobs.jobs.lock().insert(job.id.clone(), job.clone());
        let pace = Arc::new(Mutex::new(Pace::default()));
        let (now, from) = (Instant::now(), job.plan.boundaries[2]);
        pace.lock().record(now.checked_sub(Duration::from_secs(3)).unwrap(), from);
        pace.lock().record(now, from + 9_000);
        *job.process.lock().await = Some(Proc {
            start: 2,
            end: 10,
            place: Place::Disk,
            started: Instant::now(),
            next: Arc::new(AtomicU32::new(2)),
            lookahead: 3,
            pace,
            exited: watch::channel(false).1,
            kill: None,
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        });
        jobs.adapt().await;
        let speeds = jobs.preset_speeds.lock();
        let at_faster = |kind: &Option<String>| speeds.get(kind.as_ref().unwrap()).and_then(|s| s.expect(3, now));
        assert!(at_faster(&on_cpu).is_some_and(|speed| (speed - 3.0).abs() < 0.01), "{:?}", speeds.keys());
        assert_eq!(at_faster(&on_gpu), None, "{:?}", speeds.keys());
    }

    /// What an Iris Xe passes at start-up on Windows with Pley's FFmpeg:
    /// Quick Sync's encoder, its pipeline and its tone mapping, libplacebo
    /// at the speeds it measures, and OpenCL's tone mapping of Dolby Vision.
    fn iris_xe(dir: &Path) -> Ffmpeg {
        use pley_transcoder_api::{Capabilities, GpuPipeline, HwAccel, TonemapSpeed, Tonemapper};
        let qsv = EncoderInfo {
            name: "h264_qsv".into(),
            codec: VideoCodec::H264,
            hardware: true,
            accel: HwAccel::Qsv,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        Ffmpeg {
            ffmpeg: dir.join("no-ffmpeg"),
            ffprobe: dir.join("no-ffprobe"),
            caps: Capabilities {
                ffmpeg_available: true,
                encoders: vec![qsv],
                hwaccels: vec!["d3d11va".into(), "qsv".into()],
                tonemappers: vec![Tonemapper::Libplacebo, Tonemapper::Zscale],
                gpu_pipelines: vec![GpuPipeline {
                    accel: HwAccel::Qsv,
                    codecs: vec!["hevc10".into()],
                    ..Default::default()
                }],
                qsv_tonemap: true,
                qsv_opencl_dovi: true,
                qsv_opencl_hdr10: true,
                opencl_bt2390: true,
                tonemap_speed: Some(TonemapSpeed { high: 54.0, balanced: 79.0, fast: 118.0 }),
                ..Default::default()
            },
            segment_times_relative: true,
        }
    }

    /// A job making a 4K Dolby Vision video of `profile` (5, or 8.1) at
    /// `fps` 1080p SDR.
    fn dolby_vision_job(dir: &Path, ff: &Ffmpeg, profile: i64, fps: f64) -> Job {
        use pley_transcoder_api::{DynamicRange, StreamKind, VideoRequest};
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "hevc".into(),
            width: Some(3840),
            height: Some(2160),
            bit_depth: Some(10),
            frame_rate: Some(fps),
            dynamic_range: Some(DynamicRange::DolbyVision),
            dv_profile: Some(profile),
            dv_bl_compat: Some(if profile == 5 { 0 } else { 1 }),
            hdr10_metadata: Some(profile != 5),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let video = VideoRequest { max_height: Some(1080), ..Default::default() };
        let req = JobRequest { input: "/media/movie.mkv".into(), video: Some(video), ..Default::default() };
        let mut job = job(dir, vec![0, 4_000, 8_000]);
        job.plan = Plan::build(&req, &media, ff, None).unwrap();
        job.media = Arc::new(media);
        job
    }

    /// libplacebo's share, the GPU decoding, at `fast`.
    const FAST: Share =
        Share { quality: TonemapQuality::Fast, cpu_decode: false, quick_sync: false, base_layer: false, opencl: false };

    /// Dolby Vision that libplacebo tone maps goes to OpenCL, its metadata
    /// still applied, where the GPU falls behind: profile 5 too, which
    /// Quick Sync has no base layer of to tone map. 4K at 60 frames a
    /// second starts there, its whole frames being more than libplacebo
    /// gets in time.
    #[tokio::test]
    async fn dolby_vision_goes_to_opencl_where_the_gpu_falls_behind() {
        use pley_transcoder_api::Tonemapper;
        // Direct3D 11's decoder brings OpenCL the frames.
        if !cfg!(windows) {
            return;
        }
        let dir = crate::testing::tempdir();
        let ff = iris_xe(dir.path());
        let films = [5, 8].map(|profile| dolby_vision_job(dir.path(), &ff, profile, 24.0));
        let sports = [5, 8].map(|profile| dolby_vision_job(dir.path(), &ff, profile, 60.0));
        let jobs = manager_with(dir.path(), ff);
        for job in &sports {
            assert_eq!(jobs.gpu_share(job, true), Some(Share { opencl: true, ..FAST }));
        }
        for job in &films {
            // Alone on the GPU: libplacebo, at its best.
            let share = jobs.gpu_share(job, true).unwrap();
            assert_eq!((share.opencl, share.quick_sync, share.quality), (false, false, TonemapQuality::High));
            let v = job.status().video.unwrap();
            assert_eq!((v.tonemap, v.decoder.as_deref()), (Some(Tonemapper::Libplacebo), Some("d3d11va")));
        }
        // It fell behind even at fast, another program on the GPU, say.
        let need = films[0].plan.tonemap_need(&films[0].media).unwrap();
        jobs.lessons.lock().learn(share::Verdict::GpuBound, FAST, need, Instant::now());
        for job in &films {
            let share = jobs.gpu_share(job, true).unwrap();
            assert_eq!(share, Share { opencl: true, ..FAST });
            assert!(FAST.moves_at_once(share, false));
            job.runtime.lock().share = Some(share);
            let status = job.status();
            let v = status.video.unwrap();
            assert_eq!((v.tonemap, v.tonemap_quick_sync, v.tonemap_quality), (Some(Tonemapper::Opencl), false, None));
            assert_eq!((v.decoder.as_deref(), v.pipeline.as_deref()), (Some("d3d11va"), Some("gpu")));
            assert!(status.warnings.is_empty(), "{:?}", status.warnings);
        }
        // A CPU with no time to spare is relieved the same way.
        let jobs = manager_with(dir.path(), iris_xe(dir.path()));
        jobs.lessons.lock().learn(share::Verdict::CpuBound, FAST, need, Instant::now());
        for job in &films {
            let share = jobs.gpu_share(job, true).unwrap();
            assert_eq!((share.opencl, share.cpu_decode, share.quality), (true, false, TonemapQuality::High));
        }
    }

    /// HDR10 goes to OpenCL from a job's start, alone on the GPU, and
    /// HDR10+ where the GPU falls behind, as Dolby Vision does, before Quick
    /// Sync's own tone mapping: FFmpeg's decoder on Direct3D 11 brings it the
    /// frames in place of Quick Sync's. Where OpenCL failed on it,
    /// libplacebo tone maps HDR10 as planned, and the playback counts against
    /// OpenCL at once, until libplacebo's process fails before its first
    /// segment too; Quick Sync's tone mapping takes
    /// HDR10+ where the GPU falls behind. A job already on libplacebo isn't
    /// moved to OpenCL.
    #[tokio::test]
    async fn hdr10_goes_to_opencl_from_the_start_and_hdr10plus_where_the_gpu_falls_behind() {
        use pley_transcoder_api::{DynamicRange, StreamKind, Tonemapper, VideoRequest};
        if !cfg!(windows) {
            return;
        }
        let dir = crate::testing::tempdir();
        let ff = iris_xe(dir.path());
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "hevc".into(),
            width: Some(3840),
            height: Some(2160),
            bit_depth: Some(10),
            frame_rate: Some(24.0),
            dynamic_range: Some(DynamicRange::Hdr10),
            color_transfer: Some("smpte2084".into()),
            color_primaries: Some("bt2020".into()),
            color_space: Some("bt2020nc".into()),
            hdr10_metadata: Some(true),
            hdr10_peak: Some(1000),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req = JobRequest {
            input: "/media/movie.mkv".into(),
            video: Some(VideoRequest { max_height: Some(1080), ..Default::default() }),
            ..Default::default()
        };
        let mut film = job(dir.path(), vec![0, 4_000, 8_000]);
        film.plan = Plan::build(&req, &media, &ff, None).unwrap();
        film.media = Arc::new(media.clone());
        // And HDR10+, planned before the manager takes `ff`.
        let mut plus = media;
        plus.streams[0].dynamic_range = Some(DynamicRange::Hdr10plus);
        plus.streams[0].hdr10plus = Some(true);
        let plus_plan = Plan::build(&req, &plus, &ff, None).unwrap();
        let mut plus60 = plus.clone();
        plus60.streams[0].frame_rate = Some(60.0);
        let plus60_plan = Plan::build(&req, &plus60, &ff, None).unwrap();
        let jobs = manager_with(dir.path(), ff);

        // HDR10 alone on the GPU: OpenCL from the start, the frames on the GPU.
        let share = jobs.gpu_share(&film, true).unwrap();
        assert!(share.opencl && !share.quick_sync);
        film.runtime.lock().share = Some(share);
        let v = film.status().video.unwrap();
        assert_eq!(
            (v.tonemap, v.decoder.as_deref(), v.pipeline.as_deref()),
            (Some(Tonemapper::Opencl), Some("d3d11va"), Some("gpu"))
        );
        // OpenCL failing on it before its first segment: libplacebo, as planned.
        film.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        film.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        assert!(film.runtime.lock().opencl_failed);
        let share = jobs.gpu_share(&film, true).unwrap();
        assert_eq!((share.opencl, share.quick_sync, share.quality), (false, false, TonemapQuality::High));
        // Counted against OpenCL at once, so that the next jobs don't each
        // try it while this one plays on.
        assert!(jobs.opencl_failed.lock().contains_key(playback_id(&film)));
        // libplacebo failing before its first segment too shows the fault
        // was elsewhere (the decoder, the encoder, the file): the playback no
        // longer counts, nor again as the job goes on.
        film.runtime.lock().share = Some(share);
        film.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        film.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        jobs.opencl_taken_back(&film);
        assert!(jobs.opencl_failed.lock().is_empty());
        assert!(jobs.gpu_share(&film, true).is_none_or(|s| !s.opencl));
        assert!(jobs.opencl_failed.lock().is_empty());

        // An HDR10 job already on libplacebo (a latch ran out, say) stays there.
        let kept = Job { id: "kept".into(), ..job(dir.path(), vec![0, 4_000, 8_000]) };
        let kept = Job { plan: film.plan.clone(), media: film.media.clone(), ..kept };
        kept.runtime.lock().share = Some(Share { opencl: false, ..FAST });
        assert!(!jobs.gpu_share(&kept, true).unwrap().opencl);

        // HDR10+ alone on the GPU: libplacebo, at its best.
        let mut film = job(dir.path(), vec![0, 4_000, 8_000]);
        film.id = "hdr10plus".into();
        film.plan = plus_plan;
        film.media = Arc::new(plus);
        let share = jobs.gpu_share(&film, true).unwrap();
        assert_eq!((share.opencl, share.quick_sync, share.quality), (false, false, TonemapQuality::High));
        let v = film.status().video.unwrap();
        assert_eq!(v.tonemap, Some(Tonemapper::Libplacebo));
        // At 60 frames a second too: libplacebo keeps up with it alone, its
        // frames not counted as Dolby Vision's (`WHOLE_FRAME_SECS_4K`).
        let sixty = Job { id: "hdr10plus-60".into(), ..job(dir.path(), vec![0, 4_000, 8_000]) };
        let sixty = Job { plan: plus60_plan, media: Arc::new(plus60), ..sixty };
        assert!(!jobs.gpu_share(&sixty, true).unwrap().opencl);

        // It fell behind even at fast: OpenCL, the frames on the GPU.
        let need = film.plan.tonemap_need(&film.media).unwrap();
        jobs.lessons.lock().learn(share::Verdict::GpuBound, FAST, need, Instant::now());
        let share = jobs.gpu_share(&film, true).unwrap();
        assert_eq!(share, Share { opencl: true, ..FAST });
        film.runtime.lock().share = Some(share);
        let v = film.status().video.unwrap();
        assert_eq!((v.tonemap, v.tonemap_quick_sync), (Some(Tonemapper::Opencl), false));
        assert_eq!((v.decoder.as_deref(), v.pipeline.as_deref()), (Some("d3d11va"), Some("gpu")));

        // OpenCL failing on it before its first segment: Quick Sync's tone
        // mapping from then on.
        film.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        film.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        assert!(film.runtime.lock().opencl_failed);
        let share = jobs.gpu_share(&film, true).unwrap();
        assert_eq!((share.opencl, share.quick_sync), (false, true));
    }

    /// A job moved to Quick Sync's scaler or to OpenCL leaves libplacebo
    /// nothing to do: the others' quality and moves don't count it, while
    /// it is asked whether to go back with what it would add there.
    #[tokio::test]
    async fn jobs_moved_off_libplacebo_leave_it_room() {
        let dir = crate::testing::tempdir();
        let ff = iris_xe(dir.path());
        let jobs = manager_with(dir.path(), iris_xe(dir.path()));
        let [a, b, c] = [1, 2, 3].map(|n| {
            let job = dolby_vision_job(dir.path(), &ff, 8, 24.0);
            Arc::new(Job { id: format!("film-{n}"), ..job })
        });
        let need = a.plan.tonemap_need(&a.media).expect("libplacebo tone maps it");
        let running = |job: &Arc<Job>, share: Share| {
            let mut rt = job.runtime.lock();
            rt.state = JobState::Running;
            rt.share = Some(share);
            rt.process = Some(ProcessStatus { hardware: true, ..Default::default() });
            drop(rt);
            jobs.jobs.lock().insert(job.id.clone(), job.clone());
        };
        running(&a, FAST);
        running(&b, FAST);
        assert!((jobs.tonemapping_load() - 2.0 * need).abs() < 1e-9);

        // Both fell behind, and moved off libplacebo.
        running(&a, Share { quick_sync: true, ..FAST });
        running(&b, Share { opencl: true, ..FAST });
        assert_eq!(jobs.tonemapping_load(), 0.0);
        // A third gets libplacebo's best, as it would alone.
        let alone = manager_with(dir.path(), iris_xe(dir.path())).gpu_share(&c, true).unwrap();
        assert_eq!(jobs.gpu_share(&c, true).unwrap(), alone);

        // The two fell behind together at fast; one went back to libplacebo.
        jobs.lessons.lock().learn(share::Verdict::GpuBound, FAST, 2.0 * need, Instant::now());
        running(&b, FAST);
        // The other stays off it, which it would fall behind again on...
        let a_share = jobs.gpu_share(&a, true).unwrap();
        assert!(a_share.quick_sync || a_share.opencl, "{a_share:?}");
        // ...and the one back there gets its best quality, as alone.
        assert_eq!(jobs.gpu_share(&b, true).unwrap(), alone);
    }

    /// OpenCL takes its frames from FFmpeg's decoder on the GPU: once that
    /// one failed, Quick Sync takes the base layer as before. A process on
    /// OpenCL that fails before its first segment hands its job back to
    /// libplacebo: not the segment's failure nor the encoder's. After three
    /// such jobs, none goes there.
    #[tokio::test]
    async fn opencl_gives_way_where_it_or_the_gpus_decoder_fails() {
        if !cfg!(windows) {
            return;
        }
        let dir = crate::testing::tempdir();
        let ff = iris_xe(dir.path());
        let [failing, next, p5, other, third, fourth] = [8, 8, 5, 5, 8, 5].map(|profile| {
            let job = dolby_vision_job(dir.path(), &ff, profile, 60.0);
            Job { id: format!("p{profile}-{}", uuid::Uuid::new_v4().simple()), ..job }
        });
        let jobs = manager_with(dir.path(), ff);
        assert!(jobs.gpu_share(&failing, true).unwrap().opencl);
        failing.decoded_in_software();
        for job in [&failing, &next] {
            let share = jobs.gpu_share(job, true).unwrap();
            assert_eq!((share.opencl, share.quick_sync), (false, true), "this job, and the next of its kind");
        }
        let share = jobs.gpu_share(&p5, true).unwrap();
        assert_eq!((share.opencl, share.quick_sync, share.base_layer), (false, false, false), "no base layer");

        // Another transcoder, whose decoder works.
        let jobs = manager_with(dir.path(), iris_xe(dir.path()));
        let share = jobs.gpu_share(&p5, true).unwrap();
        assert!(share.opencl);
        let started = |job: &Job, share: Option<Share>| {
            let mut rt = job.runtime.lock();
            rt.share = share;
            rt.process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        };
        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        started(&p5, Some(share));
        p5.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        assert_eq!(p5.status().state, JobState::Failed);
        {
            let rt = p5.runtime.lock();
            assert!(rt.opencl_failed && !rt.hardware_failed);
            assert_eq!(rt.failures.get(&1), None, "the segment is tried again");
        }
        // libplacebo from here on, for this job, which counts against
        // OpenCL at once.
        let share = jobs.gpu_share(&p5, true).unwrap();
        assert!(!share.opencl);
        assert!(jobs.opencl_failed.lock().contains_key(playback_id(&p5)));
        assert!(jobs.gpu_share(&other, true).unwrap().opencl);
        // Its renditions started since take libplacebo from their start; one
        // already running on OpenCL keeps it.
        let rendition =
            |n: u32| Job { id: format!("{}-v{n}", p5.id), ..dolby_vision_job(dir.path(), &jobs.ff, 5, 60.0) };
        assert!(!jobs.gpu_share(&rendition(1), true).unwrap().opencl);
        let running = rendition(2);
        started(&running, Some(Share { opencl: true, ..FAST }));
        assert!(jobs.gpu_share(&running, true).unwrap().opencl);
        // Failing there too is the encoder's, as before, and so was the
        // first: the playback no longer counts against OpenCL.
        started(&p5, Some(share));
        p5.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        jobs.opencl_taken_back(&p5);
        {
            let rt = p5.runtime.lock();
            assert!(rt.hardware_failed);
            assert_eq!(rt.failures.get(&1), Some(&1));
        }
        assert!(!jobs.opencl_failed.lock().contains_key(playback_id(&p5)));

        // One that made segments before it failed isn't OpenCL's doing.
        started(&other, Some(Share { opencl: true, ..FAST }));
        other.on_exit(0, 2, 2, Ok(exit(1)), false, None, &tail, &metrics);
        {
            let rt = other.runtime.lock();
            assert!(!rt.opencl_failed && !rt.hardware_failed);
            assert_eq!(rt.failures.get(&2), Some(&1));
        }

        // The third playback to fail there, while the others play on with
        // libplacebo, is the last to try.
        for job in [&other, &third, &next] {
            assert!(jobs.gpu_share(job, true).unwrap().opencl);
            started(job, Some(Share { opencl: true, ..FAST }));
            job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
            let share = jobs.gpu_share(job, true).unwrap();
            assert!(!share.opencl);
            started(job, Some(share));
        }
        assert_eq!(jobs.opencl_failed.lock().len(), 3);
        assert!(!jobs.gpu_share(&fourth, true).unwrap().opencl);

        // The three failures hold for half an hour, then OpenCL is tried again.
        let Some(long_ago) = Instant::now().checked_sub(LATCH_HOLDS + Duration::from_secs(1)) else { return };
        jobs.opencl_failed.lock().values_mut().for_each(|at| *at = long_ago);
        assert!(jobs.gpu_share(&fourth, true).unwrap().opencl);
    }

    /// A playback counts against OpenCL once, by the rendition that put it
    /// there: another rendition's failure there, disproved since, doesn't
    /// take it back, and the first's own still can.
    #[tokio::test]
    async fn a_renditions_disproved_failure_leaves_anothers_counted() {
        let dir = crate::testing::tempdir();
        let jobs = manager(dir.path());
        let [first, second] = ["film-v0", "film-v1"].map(|id| Job { id: id.into(), ..job(dir.path(), vec![0, 4_000]) });
        for job in [&first, &second] {
            job.runtime.lock().opencl_failed = true;
            assert!(jobs.opencl_fails(job));
        }
        assert!(first.runtime.lock().opencl_counted && !second.runtime.lock().opencl_counted);
        second.runtime.lock().opencl_disproved = true;
        jobs.opencl_taken_back(&second);
        assert!(jobs.opencl_failed.lock().contains_key("film"));
        first.runtime.lock().opencl_disproved = true;
        jobs.opencl_taken_back(&first);
        assert!(jobs.opencl_failed.lock().is_empty());
    }

    /// Quick Sync's tone mapping, which a job takes after OpenCL failed
    /// where the GPU falls behind, failing before its first segment too
    /// doesn't show OpenCL's failure was elsewhere; libplacebo's does.
    #[tokio::test]
    async fn only_the_planned_tone_mapping_failing_too_disproves_opencls_failure() {
        let dir = crate::testing::tempdir();
        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        for (quick_sync, disproved) in [(true, false), (false, true)] {
            let job = job(dir.path(), vec![0, 4_000, 8_000]);
            {
                let mut rt = job.runtime.lock();
                rt.opencl_failed = true;
                rt.share = Some(Share { quick_sync, ..FAST });
                rt.process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
            }
            job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
            assert_eq!(job.runtime.lock().opencl_disproved, disproved, "on Quick Sync: {quick_sync}");
        }
    }

    /// HDR10 that went to libplacebo after FFmpeg's decoder failed on
    /// OpenCL's route has Quick Sync decode it again, as planned, and no
    /// longer says the CPU decodes it; not once Quick Sync's decoder failed
    /// too, when FFmpeg's decoder takes the video again.
    #[tokio::test]
    async fn the_cpu_decoding_warning_stays_once_quick_syncs_decoder_failed() {
        use pley_transcoder_api::{DynamicRange, StreamKind, VideoRequest};
        if !cfg!(windows) {
            return;
        }
        let dir = crate::testing::tempdir();
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "hevc".into(),
            width: Some(3840),
            height: Some(2160),
            bit_depth: Some(10),
            frame_rate: Some(24.0),
            dynamic_range: Some(DynamicRange::Hdr10),
            color_transfer: Some("smpte2084".into()),
            color_primaries: Some("bt2020".into()),
            color_space: Some("bt2020nc".into()),
            hdr10_metadata: Some(true),
            hdr10_peak: Some(1000),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req = JobRequest {
            input: "/media/movie.mkv".into(),
            video: Some(VideoRequest { max_height: Some(1080), ..Default::default() }),
            ..Default::default()
        };
        let plan = Plan::build(&req, &media, &iris_xe(dir.path()), None).unwrap();
        assert!(plan.opencl_first() && plan.decodes_on_quick_sync());
        for qsv_decode_failed in [false, true] {
            let job = job(dir.path(), vec![0, 4_000, 8_000]);
            job.decoded_in_software();
            let mut rt = job.runtime.lock();
            rt.qsv_decode_failed = qsv_decode_failed;
            rt.decodes_on_quick_sync_again(&plan, Some(FAST));
            assert_eq!(rt.decoded_in_software, qsv_decode_failed);
            assert_eq!(rt.warnings.iter().any(|w| w == GPU_DECODING_FAILED), qsv_decode_failed);
        }
    }

    /// Rockchip's decoder has no software fallback either: a process whose
    /// frames came from it that fails before its first segment leaves the
    /// video to the CPU, without counting against the segment, and the job
    /// says the GPU's decoding failed. A second failure is the encoder's.
    #[tokio::test]
    async fn rockchip_decoder_failing_gives_way_to_the_cpu() {
        use pley_transcoder_api::{Capabilities, GpuPipeline, HwAccel, StreamKind, VideoRequest};
        let dir = crate::testing::tempdir();
        let rkmpp = EncoderInfo {
            name: "h264_rkmpp".into(),
            codec: VideoCodec::H264,
            hardware: true,
            accel: HwAccel::Rkmpp,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let ff = Ffmpeg {
            ffmpeg: dir.path().join("no-ffmpeg"),
            ffprobe: dir.path().join("no-ffprobe"),
            caps: Capabilities {
                ffmpeg_available: true,
                encoders: vec![rkmpp],
                hwaccels: vec!["rkmpp".into()],
                gpu_pipelines: vec![GpuPipeline {
                    accel: HwAccel::Rkmpp,
                    codecs: vec!["h264".into()],
                    to_memory: vec!["h264".into()],
                    ..Default::default()
                }],
                ..Default::default()
            },
            segment_times_relative: true,
        };
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "h264".into(),
            width: Some(1920),
            height: Some(1080),
            frame_rate: Some(25.0),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req = JobRequest {
            input: "/media/movie.mkv".into(),
            video: Some(VideoRequest { max_height: Some(720), ..Default::default() }),
            ..Default::default()
        };
        let mut job = job(dir.path(), vec![0, 4_000, 8_000]);
        job.plan = Plan::build(&req, &media, &ff, None).unwrap();
        job.media = Arc::new(media);
        assert!(job.plan.decodes_on_rkmpp(), "MPP decodes, RGA scales, MPP encodes");
        assert_eq!(job.status().video.unwrap().decoder.as_deref(), Some("rkmpp"));

        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        let started = |job: &Job| {
            job.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        };
        started(&job);
        job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        {
            let rt = job.runtime.lock();
            assert!(rt.rkmpp_decode_failed && rt.decoded_in_software && !rt.hardware_failed && !rt.qsv_decode_failed);
            assert_eq!(rt.failures.get(&1), None, "the segment is tried again");
        }
        let status = job.status();
        assert_eq!(status.warnings, [GPU_DECODING_FAILED]);
        let shown = status.video.unwrap();
        assert_eq!((shown.decoder.as_deref(), shown.pipeline.as_deref()), (Some("cpu"), Some("hybrid")));

        // Failing again with the CPU decoding: the encoder's, the first
        // failure too. The software encoder standing in gets MPP's frames.
        started(&job);
        job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        {
            let rt = job.runtime.lock();
            assert!(rt.hardware_failed && !rt.rkmpp_decode_failed && !rt.decoded_in_software);
            assert_eq!(rt.failures.get(&1), Some(&1));
        }
        assert!(job.status().warnings.is_empty());
    }

    /// HDR tone mapped on the Mali GPU between Rockchip's decoder and
    /// encoder: a process there that fails before its first segment hands
    /// the tone mapping to the CPU, the decoder and encoder kept, without
    /// counting against the segment. Failing again is the decoder's, and so
    /// was the first failure unless the CPU's tone mapping made segments:
    /// OpenCL tone maps the CPU's frames from memory. Then the encoder's,
    /// which clears the decoder's. Three playbacks failing there keep every
    /// job off it, a playback's renditions counting once, and one stops
    /// counting once its failure turns out to be the decoder's.
    #[tokio::test]
    async fn the_mali_gpu_gives_way_to_the_cpu_where_it_fails() {
        use pley_transcoder_api::{
            Capabilities, DynamicRange, GpuPipeline, HwAccel, StreamKind, Tonemapper, VideoRequest,
        };
        let dir = crate::testing::tempdir();
        let rkmpp = EncoderInfo {
            name: "h264_rkmpp".into(),
            codec: VideoCodec::H264,
            hardware: true,
            accel: HwAccel::Rkmpp,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let mali = || Ffmpeg {
            ffmpeg: dir.path().join("no-ffmpeg"),
            ffprobe: dir.path().join("no-ffprobe"),
            caps: Capabilities {
                ffmpeg_available: true,
                encoders: vec![rkmpp.clone()],
                hwaccels: vec!["rkmpp".into()],
                gpu_pipelines: vec![GpuPipeline {
                    accel: HwAccel::Rkmpp,
                    codecs: vec!["hevc10".into()],
                    p010: vec!["hevc10".into()],
                    to_memory: vec!["hevc10".into()],
                    ..Default::default()
                }],
                tonemappers: vec![Tonemapper::Opencl, Tonemapper::Zscale],
                opencl_bt2390: true,
                rkmpp_opencl: true,
                tonemapx: true,
                ..Default::default()
            },
            segment_times_relative: true,
        };
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "hevc".into(),
            width: Some(3840),
            height: Some(2160),
            bit_depth: Some(10),
            dynamic_range: Some(DynamicRange::Hdr10),
            frame_rate: Some(24.0),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req = JobRequest {
            input: "/media/movie.mkv".into(),
            video: Some(VideoRequest { max_height: Some(1080), ..Default::default() }),
            ..Default::default()
        };
        let hdr_job = |id: &str| {
            let mut made = job(dir.path(), vec![0, 4_000, 8_000]);
            made.id = id.to_owned();
            made.plan = Plan::build(&req, &media, &mali(), None).unwrap();
            made.media = Arc::new(media.clone());
            made
        };
        let jobs = manager_with(dir.path(), mali());
        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        // A process starting, off the Mali GPU where it or others failed
        // there, as `JobManager` starts one.
        let started = |job: &Job| {
            let off = jobs.mali_fails(job);
            if off {
                job.warn(MALI_FAILED);
            } else {
                job.runtime.lock().warnings.retain(|w| w != MALI_FAILED);
            }
            let mut rt = job.runtime.lock();
            rt.mali_off = off;
            rt.process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        };
        // It failing before its first segment, as the task waiting on it
        // sees it.
        let failed = |job: &Job| {
            job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
            jobs.mali_taken_back(job);
        };
        let fail = |job: &Job| {
            started(job);
            failed(job);
        };

        let film = hdr_job("film");
        assert!(film.plan.tonemaps_on_mali());
        let shown = film.status().video.unwrap();
        assert_eq!((shown.pipeline.as_deref(), shown.tonemap), (Some("gpu"), Some(Tonemapper::Opencl)));
        fail(&film);
        {
            let rt = film.runtime.lock();
            assert!(rt.mali_failed && !rt.rkmpp_decode_failed && !rt.hardware_failed);
            assert_eq!(rt.failures.get(&1), None, "the segment is tried again");
        }
        // tonemapx from RGA's frames in memory, MPP still decoding; the
        // playback counts against the Mali GPU.
        started(&film);
        assert!(jobs.opencl_failed.lock().contains_key("film"));
        let status = film.status();
        assert_eq!(status.warnings, [MALI_FAILED]);
        let shown = status.video.unwrap();
        assert_eq!(
            (shown.pipeline.as_deref(), shown.decoder.as_deref(), shown.tonemapper_name()),
            (Some("hybrid"), Some("rkmpp"), Some("tonemapx"))
        );
        // Failing there too: the decoder's, and so was the first failure,
        // which no longer counts.
        failed(&film);
        {
            let rt = film.runtime.lock();
            assert!(rt.rkmpp_decode_failed && !rt.mali_failed);
            assert_eq!(rt.failures.get(&1), None);
        }
        assert!(jobs.opencl_failed.lock().is_empty());
        // The CPU decodes, and OpenCL tone maps its frames from memory.
        started(&film);
        let status = film.status();
        assert_eq!(status.warnings, [GPU_DECODING_FAILED]);
        let shown = status.video.unwrap();
        assert_eq!(
            (shown.pipeline.as_deref(), shown.decoder.as_deref(), shown.tonemap),
            (Some("hybrid"), Some("cpu"), Some(Tonemapper::Opencl))
        );
        // Then the encoder's, which the first two were as well.
        failed(&film);
        {
            let rt = film.runtime.lock();
            assert!(rt.hardware_failed && !rt.rkmpp_decode_failed && !rt.mali_failed);
            assert_eq!(rt.failures.get(&1), Some(&1));
        }
        assert!(film.status().warnings.is_empty());

        // Where the CPU's tone mapping made segments (stopped by a seek,
        // here), the Mali GPU's failure was its own: a process failing
        // before its first segment after that is the decoder's alone, and
        // the playback still counts.
        let played = hdr_job("played");
        fail(&played);
        started(&played);
        played.on_exit(0, 2, 2, Ok(exit(1)), true, None, &tail, &metrics);
        jobs.mali_taken_back(&played);
        fail(&played);
        {
            let rt = played.runtime.lock();
            assert!(rt.mali_failed && rt.mali_confirmed && rt.rkmpp_decode_failed);
        }
        assert_eq!(played.status().warnings, [MALI_FAILED, GPU_DECODING_FAILED]);
        assert!(jobs.opencl_failed.lock().contains_key("played"));

        // The film's renditions failing there count as the one playback.
        for variant in ["film-v1", "film-v2"] {
            let variant = hdr_job(variant);
            fail(&variant);
            assert!(jobs.mali_fails(&variant));
        }
        assert_eq!(jobs.opencl_failed.lock().len(), 2);
        // The third playback to fail there is the last to try.
        let other = hdr_job("other");
        assert!(!jobs.mali_fails(&other));
        fail(&other);
        assert!(jobs.mali_fails(&other));
        // A job started while they hold says so.
        let fourth = hdr_job("fourth");
        started(&fourth);
        assert_eq!(fourth.status().warnings, [MALI_FAILED]);
        // One of them turning out to be its decoder's lets jobs back on the
        // Mali GPU, without the warning.
        started(&other);
        failed(&other);
        assert_eq!(jobs.opencl_failed.lock().len(), 2);
        started(&fourth);
        assert!(!fourth.runtime.lock().mali_off && fourth.status().warnings.is_empty());
        // Three again hold for half an hour.
        let fifth = hdr_job("fifth");
        fail(&fifth);
        assert!(jobs.mali_fails(&fifth));
        assert!(jobs.mali_fails(&hdr_job("sixth")));
        let Some(long_ago) = Instant::now().checked_sub(LATCH_HOLDS + Duration::from_secs(1)) else { return };
        jobs.opencl_failed.lock().values_mut().for_each(|at| *at = long_ago);
        assert!(!jobs.mali_fails(&hdr_job("sixth")));
    }

    /// NVIDIA's own tone mapping failing before its first segment is its
    /// own failure, not the encoder's: the next process tone maps on the
    /// CPU, NVENC kept, and the segment is tried again. A second failure
    /// is the encoder's.
    #[tokio::test]
    async fn the_gpus_own_tone_mapping_gives_way_to_the_cpu_where_it_fails() {
        use pley_transcoder_api::{
            Capabilities, DynamicRange, GpuPipeline, HwAccel, StreamKind, Tonemapper, VideoRequest,
        };
        let dir = crate::testing::tempdir();
        let nvenc = EncoderInfo {
            name: "h264_nvenc".into(),
            codec: VideoCodec::H264,
            hardware: true,
            accel: HwAccel::Nvenc,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let ff = Ffmpeg {
            ffmpeg: dir.path().join("no-ffmpeg"),
            ffprobe: dir.path().join("no-ffprobe"),
            caps: Capabilities {
                ffmpeg_available: true,
                encoders: vec![nvenc],
                hwaccels: vec!["cuda".into()],
                gpu_pipelines: vec![GpuPipeline {
                    accel: HwAccel::Nvenc,
                    codecs: vec!["hevc10".into()],
                    ..Default::default()
                }],
                tonemappers: vec![Tonemapper::Zscale],
                tonemapx: true,
                cuda_tonemap: true,
                ffmpeg_version: Some("9.0.2-pley".into()),
                ..Default::default()
            },
            segment_times_relative: true,
        };
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "hevc".into(),
            width: Some(3840),
            height: Some(2160),
            bit_depth: Some(10),
            dynamic_range: Some(DynamicRange::Hdr10),
            hdr10_metadata: Some(true),
            hdr10_peak: Some(1000),
            frame_rate: Some(24.0),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req = JobRequest {
            input: "/media/movie.mkv".into(),
            video: Some(VideoRequest { max_height: Some(1080), ..Default::default() }),
            ..Default::default()
        };
        let mut film = job(dir.path(), vec![0, 4_000, 8_000]);
        film.plan = Plan::build(&req, &media, &ff, None).unwrap();
        film.media = Arc::new(media);
        assert!(film.plan.tonemaps_on_own_gpu());
        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        let fail = |job: &Job| {
            job.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
            job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        };

        fail(&film);
        {
            let rt = film.runtime.lock();
            assert!(rt.own_gpu_failed && !rt.hardware_failed);
            assert_eq!(rt.failures.get(&1), None, "the segment is tried again");
        }
        // tonemapx, still into NVENC.
        let shown = film.status().video.unwrap();
        assert_eq!(
            (shown.tonemapper_name(), shown.encoder.as_deref(), shown.tonemap_cuda),
            (Some("tonemapx"), Some("h264_nvenc"), false)
        );
        // Failing there too: the encoder's.
        fail(&film);
        {
            let rt = film.runtime.lock();
            assert!(rt.hardware_failed);
            assert_eq!(rt.failures.get(&1), Some(&1));
        }

        // Once it made segments, its tone mapping failing isn't its own:
        // the segment counts, as for any process.
        let made = |job: &Job| {
            job.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
            job.on_exit(0, 2, 2, Ok(exit(1)), false, None, &tail, &metrics);
        };
        let mut played = job(dir.path(), vec![0, 4_000, 8_000]);
        (played.plan, played.media) = (film.plan.clone(), film.media.clone());
        made(&played);
        assert!(!played.runtime.lock().own_gpu_failed);
        // Its own subtitles failing is theirs whenever it comes (the first
        // subtitle may come late): the CPU lays them on, NVENC kept.
        let mut ff = ff;
        (ff.caps.cuda_overlay, ff.caps.subtitle_burn_image) = (true, true);
        let mut media = (*film.media).clone();
        media.streams.push(MediaStream {
            index: 1,
            kind: StreamKind::Subtitle,
            codec: "hdmv_pgs_subtitle".into(),
            ..Default::default()
        });
        let req = JobRequest {
            subtitle: Some(pley_transcoder_api::SubtitleBurnRequest { stream_index: Some(1), external_path: None }),
            ..req
        };
        let mut burned = job(dir.path(), vec![0, 4_000, 8_000]);
        burned.plan = Plan::build(&req, &media, &ff, None).unwrap();
        burned.media = Arc::new(media);
        assert!(burned.plan.burns_on_own_gpu());
        made(&burned);
        {
            let rt = burned.runtime.lock();
            assert!(rt.own_gpu_failed && !rt.hardware_failed);
            assert_eq!(rt.failures.get(&2), None, "the segment is tried again");
        }
        let shown = burned.status().video.unwrap();
        assert_eq!((shown.pipeline.as_deref(), shown.encoder.as_deref()), (Some("hybrid"), Some("h264_nvenc")));
    }

    /// Quick Sync's own decoder has no software fallback: a process whose
    /// frames came from it that fails before its first segment hands the
    /// video to FFmpeg's decoder paired with the encoder, without counting
    /// against the segment. A second failure is the encoder's, as before.
    #[tokio::test]
    async fn quick_sync_decoder_failing_gives_way_to_ffmpegs() {
        use pley_transcoder_api::{DynamicRange, StreamKind, VideoRequest};
        let dir = crate::testing::tempdir();
        let ff = iris_xe(dir.path());
        let video = MediaStream {
            kind: StreamKind::Video,
            codec: "hevc".into(),
            width: Some(3840),
            height: Some(2160),
            bit_depth: Some(10),
            pix_fmt: Some("yuv420p10le".into()),
            frame_rate: Some(24.0),
            dynamic_range: Some(DynamicRange::Hdr10),
            hdr10_metadata: Some(true),
            ..Default::default()
        };
        let media = MediaInfo { duration_ms: Some(8_000), streams: vec![video], ..Default::default() };
        let req = JobRequest {
            input: "/media/movie.mkv".into(),
            video: Some(VideoRequest { max_height: Some(1080), ..Default::default() }),
            ..Default::default()
        };
        let mut job = job(dir.path(), vec![0, 4_000, 8_000]);
        job.plan = Plan::build(&req, &media, &ff, None).unwrap();
        job.media = Arc::new(media);
        assert!(job.plan.decodes_on_quick_sync(), "4K HDR10 made 1080p: Quick Sync decodes and scales it");

        let (tail, metrics) = (Mutex::new(VecDeque::new()), Metrics::default());
        let started = |job: &Job| {
            job.runtime.lock().process = Some(ProcessStatus { start_segment: 1, hardware: true, ..Default::default() });
        };
        started(&job);
        job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        {
            let rt = job.runtime.lock();
            assert!(rt.qsv_decode_failed && !rt.hardware_failed);
            assert_eq!(rt.failures.get(&1), None, "the segment is tried again");
        }
        // FFmpeg's decoder from then on, the frames whole to memory.
        let taken = job.plan.without_quick_sync_decoding();
        let v = taken.video.as_ref().unwrap();
        let paired = if cfg!(windows) { Some("d3d11va") } else { None };
        assert_eq!((v.hw_decode.as_deref(), v.gpu_scale), (paired, None));
        assert!(!taken.decodes_on_quick_sync());
        let status = job.status();
        assert!(status.warnings.iter().any(|w| w == QSV_DECODING_FAILED), "{:?}", status.warnings);
        // The status names the decoder that took over: the CPU where FFmpeg
        // has no hardware decoder to pair with the encoder.
        assert_eq!(status.video.unwrap().decoder.as_deref(), Some(paired.unwrap_or("cpu")));
        // Quick Sync takes neither the tone mapping nor the base layer.
        let jobs = manager_with(dir.path(), iris_xe(dir.path()));
        let share = jobs.gpu_share(&job, true).unwrap();
        assert!(!share.quick_sync && !share.base_layer);

        // Failing again: the encoder's.
        started(&job);
        job.on_exit(0, 2, 1, Ok(exit(1)), false, None, &tail, &metrics);
        let rt = job.runtime.lock();
        assert!(rt.hardware_failed);
        assert_eq!(rt.failures.get(&1), Some(&1));
    }

    #[test]
    fn segment_counted_limits_keep_their_length_in_time() {
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), vec![0, 4_000, 8_000]);
        assert_eq!((job.segments_in(LOOKAHEAD), job.segments_in(KEEP_BEHIND)), (3, 90));
        job.plan.segment_seconds = 2.0;
        assert_eq!((job.segments_in(LOOKAHEAD), job.segments_in(KEEP_BEHIND)), (6, 180));
        job.plan.segment_seconds = 10.0;
        assert_eq!((job.segments_in(LOOKAHEAD), job.segments_in(KEEP_BEHIND)), (1, 36));
        job.plan.segment_seconds = 30.0;
        assert_eq!(job.segments_in(LOOKAHEAD), 1, "at least the next one");
    }

    #[test]
    fn segments_far_behind_the_playhead_are_deleted() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), (0..=200).map(|i| i * 4_000).collect());
        for n in [0, 10, 59, 60, 100, 150] {
            std::fs::write(job.segment_path(n), b"ts").unwrap();
            job.mark_ready(n, Place::Disk);
        }
        job.last_requested.store(90, Relaxed);
        job.prune();
        assert_eq!(job.ready_count.load(Relaxed), 6, "nothing is that far behind yet");

        job.last_requested.store(150, Relaxed);
        job.prune();
        for n in [0, 10, 59] {
            assert!(!job.is_ready(n) && !job.segment_path(n).exists(), "segment {n}");
        }
        for n in [60, 100, 150] {
            assert!(job.is_ready(n) && job.segment_path(n).exists(), "segment {n}");
        }
        assert_eq!(job.ready_count.load(Relaxed), 3);
    }

    const GIB: u64 = 1024 * 1024 * 1024;

    /// A computer with 16 GB, half of it its folder in RAM: 4 GB for segments.
    fn roomy() -> Arc<Mutex<memory::Room>> {
        Arc::new(Mutex::new(memory::Room { size: 8 * GIB, free: 8 * GIB, memory: 16 * GIB, available: 12 * GIB }))
    }

    /// A store in `dir` ("shm", made as `/dev/shm` is there) whose room is
    /// `room`'s.
    fn store(dir: &Path, room: Arc<Mutex<memory::Room>>) -> Arc<MemoryStore> {
        let shm = dir.join("shm");
        std::fs::create_dir_all(&shm).unwrap();
        MemoryStore::new(&shm, Box::new(move || Some(*room.lock()))).unwrap()
    }

    /// Job `id` (folder `dir/id` on disk), 4 s segments for 400 of them,
    /// asking for memory in `store`, reckoned to take `want` there.
    fn job_in_memory(dir: &Path, id: &str, store: &Arc<MemoryStore>, want: u64) -> Job {
        let disk = dir.join(id);
        let memory_dir = store.root().join(id);
        std::fs::create_dir_all(&disk).unwrap();
        std::fs::create_dir_all(&memory_dir).unwrap();
        let memory = JobMemory {
            store: store.clone(),
            dir: memory_dir,
            want,
            lease: Mutex::new(None),
            bytes: AtomicU64::new(0),
        };
        Job { id: id.into(), memory: Some(memory), ..job(&disk, (0..=400).map(|i| i * 4_000).collect()) }
    }

    /// Segment `n` of `bytes` made in `place`.
    fn make(job: &Job, n: u32, place: Place, bytes: usize) {
        std::fs::write(job.path_in(place, n), vec![0u8; bytes]).unwrap();
        job.mark_ready(n, place);
    }

    #[test]
    fn segments_go_to_memory_while_it_has_room() {
        let dir = crate::testing::tempdir();
        let store = store(dir.path(), roomy());
        let big = job_in_memory(dir.path(), "big", &store, 3 * GIB);
        let other = job_in_memory(dir.path(), "other", &store, 2 * GIB);
        assert_eq!(big.choose_place(), Place::Memory);
        assert_eq!(big.choose_place(), Place::Memory, "it keeps its reservation");
        assert_eq!(store.reserved(), 3 * GIB);
        assert_eq!(other.choose_place(), Place::Disk, "past the budget: to disk");
        // A job that didn't ask for memory (or isn't throttled) has none.
        assert_eq!(job(dir.path(), vec![0, 4_000]).choose_place(), Place::Disk);

        // Each segment is where its process made it, and is found there.
        make(&big, 0, Place::Memory, 1_000);
        make(&big, 1, Place::Disk, 10);
        assert!(big.segment_path(0).starts_with(store.root()), "{:?}", big.segment_path(0));
        assert_eq!(big.segment_path(1), dir.path().join("big").join("1.ts"));
        let status = big.status();
        assert!(status.in_memory);
        assert_eq!((status.memory_bytes, store.used()), (1_000, 1_000), "segments on disk don't count");

        // The job gone: its reservation and its memory with it.
        big.memory.as_ref().unwrap().release();
        assert_eq!((store.used(), store.reserved()), (0, 0));
        assert_eq!(other.choose_place(), Place::Memory);
    }

    #[test]
    fn segments_in_memory_keep_a_minute_behind_and_three_ahead() {
        let dir = crate::testing::tempdir();
        let store = store(dir.path(), roomy());
        let job = job_in_memory(dir.path(), "job", &store, GIB);
        // 4 s segments: 15 in a minute, 45 in three, 90 in six (on disk).
        let in_memory = [0, 84, 85, 100, 145, 146, 300];
        for n in in_memory {
            make(&job, n, Place::Memory, 100);
        }
        for n in [5, 10, 30] {
            make(&job, n, Place::Disk, 100);
        }
        assert_eq!(store.used(), 700);
        job.last_requested.store(100, Relaxed);
        job.prune();
        for n in [0, 84, 146, 300, 5] {
            assert!(!job.is_ready(n) && !job.path_in(Place::Memory, n).exists(), "segment {n} went");
        }
        assert!(!job.path_in(Place::Disk, 5).exists());
        for n in [85, 100, 145, 10, 30] {
            assert!(job.is_ready(n) && job.segment_path(n).exists(), "segment {n} stayed");
        }
        assert_eq!((store.used(), job.memory.as_ref().unwrap().bytes.load(Relaxed)), (300, 300));
    }

    #[test]
    fn a_segment_half_made_in_memory_goes() {
        let dir = crate::testing::tempdir();
        let store = store(dir.path(), roomy());
        let job = job_in_memory(dir.path(), "job", &store, GIB);
        make(&job, 7, Place::Memory, 100);
        std::fs::write(job.path_in(Place::Memory, 8), b"half").unwrap();
        job.drop_unmade(8, 0);
        job.drop_unmade(7, 0);
        assert!(!job.path_in(Place::Memory, 8).exists());
        assert!(job.path_in(Place::Memory, 7).exists(), "made, it stays");
    }

    #[tokio::test]
    async fn throttled_jobs_asking_for_memory_get_a_folder_in_ram() {
        use pley_transcoder_api::{AudioRequest, MediaStream, StreamKind, TranscodeOptions};
        let dir = crate::testing::tempdir();
        let input = dir.path().join("song.flac");
        std::fs::write(&input, b"not really audio").unwrap();
        let ff = Ffmpeg {
            ffmpeg: dir.path().join("no-ffmpeg"),
            ffprobe: dir.path().join("no-ffprobe"),
            caps: pley_transcoder_api::Capabilities { ffmpeg_available: true, readrate: true, ..Default::default() },
            segment_times_relative: true,
        };
        let jobs = manager_with(dir.path(), ff);
        let store = store(dir.path(), roomy());
        jobs.keep_in_memory(store.clone());
        let request = |options: TranscodeOptions| JobRequest {
            input: input.to_string_lossy().into_owned(),
            media: Some(MediaInfo {
                duration_ms: Some(60_000),
                streams: vec![MediaStream { kind: StreamKind::Audio, codec: "flac".into(), ..Default::default() }],
                ..Default::default()
            }),
            audio: Some(AudioRequest::default()),
            options,
            ..Default::default()
        };
        let made = jobs.create(request(TranscodeOptions::default())).await.unwrap();
        let job = jobs.get(&made.id).unwrap();
        let folder = &job.memory.as_ref().expect("in memory by default").dir;
        assert!(folder.is_dir() && folder.starts_with(store.root()));
        for options in [
            TranscodeOptions { in_memory: false, ..Default::default() },
            // Its lead on the player isn't bounded.
            TranscodeOptions { throttle: false, ..Default::default() },
        ] {
            let other = jobs.create(request(options)).await.unwrap();
            assert!(jobs.get(&other.id).unwrap().memory.is_none());
        }
        let folder = folder.clone();
        jobs.remove(&made.id).await;
        assert!(!folder.exists(), "the folder in RAM goes with the job");
    }

    #[tokio::test]
    async fn memory_running_short_moves_the_job_taking_most_to_disk() {
        let dir = crate::testing::tempdir();
        let room = roomy();
        let store = store(dir.path(), room.clone());
        let mgr = manager(dir.path());
        mgr.keep_in_memory(store.clone());
        let jobs: Vec<Arc<Job>> =
            ["small", "large"].map(|id| Arc::new(job_in_memory(dir.path(), id, &store, GIB))).into();
        for (job, bytes) in jobs.iter().zip([1_000, 5_000]) {
            assert_eq!(job.choose_place(), Place::Memory);
            make(job, 0, Place::Memory, bytes);
            mgr.jobs.lock().insert(job.id.clone(), job.clone());
        }
        assert!(mgr.memory_victim().is_none(), "plenty of room");

        // Something else takes the computer's memory.
        room.lock().available = GIB;
        assert_eq!(mgr.memory_victim().unwrap().id, "large");
        mgr.relieve_memory().await;
        let (small, large) = (&jobs[0], &jobs[1]);
        assert!(!large.status().in_memory && small.status().in_memory);
        assert_eq!(large.choose_place(), Place::Disk, "no room while short");
        assert!(large.segment_path(0).starts_with(store.root()), "what it made stays where it is");
        assert_eq!(mgr.memory_victim().unwrap().id, "small", "one a look");

        room.lock().available = 12 * GIB;
        assert!(mgr.memory_victim().is_none());
        assert_eq!(large.choose_place(), Place::Memory, "room again: the next process goes to memory");
        assert_eq!(mgr.memory_bytes(), 6_000);
    }

    #[test]
    fn fmp4_playlists_name_their_init_and_segments() {
        let dir = crate::testing::tempdir();
        let mut job = job(dir.path(), vec![0, 4_000, 8_400, 10_500]);
        job.plan.segment_format = SegmentFormat::Fmp4;
        assert_eq!(
            job.playlist(),
            "#EXTM3U\n#EXT-X-VERSION:7\n#EXT-X-TARGETDURATION:5\n#EXT-X-MEDIA-SEQUENCE:0\n#EXT-X-PLAYLIST-TYPE:VOD\n\
             #EXT-X-MAP:URI=\"init.mp4\"\n\
             #EXTINF:4.000,\n0.m4s\n#EXTINF:4.400,\n1.m4s\n#EXTINF:2.100,\n2.m4s\n#EXT-X-ENDLIST\n"
        );
        // A variant's: its own init.
        let variant = Job { prefix: "v1-".into(), ..job };
        let playlist = variant.playlist();
        assert!(playlist.contains("#EXT-X-MAP:URI=\"v1-init.mp4\"\n#EXTINF:4.000,\nv1-0.m4s\n"), "{playlist}");
        assert!(playlist.contains("\nv1-2.m4s\n") && !playlist.contains(".ts"), "{playlist}");
    }

    #[test]
    fn an_fmp4_part_half_made_in_memory_goes() {
        let dir = crate::testing::tempdir();
        let store = store(dir.path(), roomy());
        let mut job = job_in_memory(dir.path(), "job", &store, GIB);
        job.plan.segment_format = SegmentFormat::Fmp4;
        assert!(job.path_in(Place::Memory, 8).ends_with("8.m4s"));
        let part = job.part_path(Place::Memory, 8, 3);
        assert!(part.starts_with(store.root()) && part.ends_with("8.m4s.p3"), "{}", part.display());
        std::fs::write(&part, b"half").unwrap();
        // Another process's part is its own.
        let other = job.part_path(Place::Memory, 8, 4);
        std::fs::write(&other, b"half").unwrap();
        job.drop_unmade(8, 3);
        assert!(!part.exists() && other.exists());
    }

    /// 30 s of 320×180 H.264 with B-frames and a keyframe every 2 s, and a
    /// tone in AAC (`sound.mkv`: Matroska, whose Cues are the keyframe index
    /// at once), and a manager whose only encoder is libx264 (`None` without
    /// FFmpeg).
    fn with_sound(dir: &Path) -> Option<(PathBuf, Arc<JobManager>)> {
        let (_, jobs) = with_ffmpeg(dir, "320x180")?;
        let input = dir.join("sound.mkv");
        let made = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i"])
            .arg("testsrc2=size=320x180:rate=25:duration=30")
            .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000:duration=30"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-bf", "2", "-g", "50", "-sc_threshold", "0"])
            .args(["-c:a", "aac"])
            .arg(&input)
            .status()
            .unwrap();
        assert!(made.success());
        Some((input, jobs))
    }

    /// The first segment of a process that starts past the beginning (a
    /// seek, a move to another preset) has its sound start where the one
    /// before it ends, made by a process going on through: no hole for
    /// players to stop at, its sound copied or converted. Needs FFmpeg
    /// (skipped otherwise).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_process_past_the_beginning_leaves_no_hole_in_the_sound() {
        use pley_transcoder_api::{AudioMode, AudioRequest, TranscodeOptions, VideoRequest};
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_sound(dir.path()) else { return };
        let ask = |start_ms: Option<i64>, mode: AudioMode| JobRequest {
            input: input.to_string_lossy().into_owned(),
            video: Some(VideoRequest { mode: VideoMode::Transcode, ..Default::default() }),
            audio: Some(AudioRequest { mode, ..Default::default() }),
            segment_seconds: Some(2.0),
            start_ms,
            options: TranscodeOptions {
                throttle: false,
                in_memory: false,
                preset: Some("veryfast".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        // Where a segment's sound starts and ends (s).
        let sound = |path: &Path| {
            let out = std::process::Command::new("ffprobe")
                .args(["-v", "error", "-select_streams", "a", "-show_entries", "packet=pts_time,duration_time"])
                .args(["-of", "csv=p=0"])
                .arg(path)
                .output()
                .unwrap();
            let packets: Vec<(f64, f64)> = String::from_utf8_lossy(&out.stdout)
                .lines()
                .filter_map(|line| {
                    let mut fields = line.split(',').map(|f| f.trim().parse::<f64>());
                    Some((fields.next()?.ok()?, fields.next()?.ok()?))
                })
                .collect();
            let starts = packets.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
            let ends = packets.iter().map(|p| p.0 + p.1).fold(f64::NEG_INFINITY, f64::max);
            (starts, ends)
        };
        for mode in [AudioMode::Copy, AudioMode::Transcode] {
            let through = jobs.create(ask(None, mode)).await.unwrap();
            let through = jobs.get(&through.id).unwrap();
            let (_, before_ends) = sound(&jobs.segment(&through, 2).await.unwrap());
            let started = jobs.create(ask(Some(6_000), mode)).await.unwrap();
            let started = jobs.get(&started.id).unwrap();
            let (first_starts, _) = sound(&jobs.segment(&started, 3).await.unwrap());
            // It was the video's two frames short (80 ms). Copied, the very
            // next packet; converted, over the last a frame at most, and
            // the encoder's first, silent (1024 samples at 48 kHz: 21 ms
            // each), which players drop.
            let hole = first_starts - before_ends;
            let (least, most) = if mode == AudioMode::Copy { (-0.001, 0.001) } else { (-0.045, 0.001) };
            assert!(hole > least && hole < most, "{mode:?}: {before_ends:.3} to {first_starts:.3}");
            // A process held between two stretches made before (a skip back
            // after a seek, here one segment long) ends its sound where the
            // next segment's starts, however far before its start the seek
            // landed (on this file's keyframe 2 s before).
            let (_, held_ends) = sound(&jobs.segment(&started, 2).await.unwrap());
            let hole = first_starts - held_ends;
            assert!(hole > least && hole < most, "{mode:?}, held: {held_ends:.3} to {first_starts:.3}");
            jobs.remove(&through.id).await;
            jobs.remove(&started.id).await;
        }
    }

    /// fMP4 segments of 2 s of `input`, its video made as `mode` says and
    /// its sound AAC, made at full speed with x264's `veryfast`.
    fn fmp4_request(input: &Path, mode: VideoMode) -> JobRequest {
        use pley_transcoder_api::{AudioRequest, TranscodeOptions, VideoRequest};
        JobRequest {
            input: input.to_string_lossy().into_owned(),
            video: Some(VideoRequest { mode, ..Default::default() }),
            audio: Some(AudioRequest::default()),
            segment_seconds: Some(2.0),
            options: TranscodeOptions { throttle: false, preset: Some("veryfast".into()), ..Default::default() },
            segment_format: SegmentFormat::Fmp4,
            ..Default::default()
        }
    }

    /// The `ftyp` and `moov` of `init`, read.
    async fn read_init(init: &[u8]) -> Init {
        let mut reader = BoxReader::new(init);
        let (ftyp, moov) = (reader.next().await.unwrap().unwrap(), reader.next().await.unwrap().unwrap());
        assert!(reader.next().await.unwrap().is_none(), "nothing but the init");
        Init::parse(&ftyp.bytes, &moov.bytes).unwrap()
    }

    /// The fragments of fMP4 segment `segment`.
    async fn read_fragments_of(init: &Init, segment: &Path) -> Vec<Fragment> {
        let bytes = std::fs::read(segment).unwrap();
        let mut reader = BoxReader::new(bytes.as_slice());
        let mut fragments = Vec::new();
        while let Some(moof) = reader.next().await.unwrap() {
            let mdat = reader.next().await.unwrap().unwrap();
            assert_eq!((moof.kind, mdat.kind), (*b"moof", *b"mdat"), "{}", segment.display());
            fragments.push(Fragment::parse(moof.bytes, mdat.bytes, init).unwrap());
        }
        assert!(!fragments.is_empty(), "{} is empty", segment.display());
        fragments
    }

    /// Each fragment's tracks and their decode times.
    fn decode_times(fragments: &[Fragment]) -> Vec<Vec<(u32, i64)>> {
        fragments.iter().map(|f| f.trafs.iter().map(|t| (t.track, t.tfdt)).collect()).collect()
    }

    /// The video's decode time at the start of a segment and after it.
    fn video_span(init: &Init, fragments: &[Fragment]) -> (i64, i64) {
        let video = init.video.unwrap();
        let trafs: Vec<&crate::fmp4::Traf> =
            fragments.iter().flat_map(|f| f.trafs.iter()).filter(|t| t.track == video).collect();
        let last = trafs.last().unwrap();
        let length: i64 = last.runs.iter().flat_map(|r| r.samples.iter()).map(|s| i64::from(s.duration)).sum();
        (trafs[0].tfdt, last.tfdt + length)
    }

    /// No part files left in `dir`.
    fn no_parts(dir: &Path) {
        let names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.contains(".p"))
            .collect();
        assert!(names.is_empty(), "{names:?}");
    }

    async fn stopped(job: &Job) {
        let stopped = async {
            while job.process.lock().await.as_ref().is_some_and(Proc::running) {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(30), stopped).await.expect("its process stops");
    }

    /// A job whose input is an address ([`crate::source`]) is made as its
    /// file's would be: probed, its keyframes read from the Cues, its video
    /// copied from wherever the player asks. Needs FFmpeg on the PATH
    /// (skipped otherwise).
    #[tokio::test(flavor = "multi_thread")]
    async fn a_job_reads_an_address_as_it_reads_a_file() {
        use pley_transcoder_api::VideoRequest;
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_ffmpeg(dir.path(), "320x180") else { return };
        let served = crate::source::tests::serve(&input).await;
        let copy = |input: String| JobRequest {
            input,
            video: Some(VideoRequest { mode: VideoMode::Copy, ..Default::default() }),
            segment_seconds: Some(2.0),
            ..Default::default()
        };
        let of_file = jobs.create(copy(input.to_string_lossy().into_owned())).await.unwrap();
        let created = jobs.create(copy(served.url.clone())).await.unwrap();
        assert_eq!(created.video.as_ref().map(|v| v.mode), Some(VideoMode::Copy), "{:?}", created.warnings);
        assert_eq!((created.segment_count, created.duration_ms), (of_file.segment_count, of_file.duration_ms));
        let job = jobs.get(&created.id).unwrap();
        // The end first: a range of the address, not all that comes before.
        let last = created.segment_count - 1;
        let segment = jobs.segment(&job, last).await.unwrap();
        assert!((first_video_pts(&segment) - f64::from(last) * 2.0).abs() < 1.5, "{}", first_video_pts(&segment));
        let segment = jobs.segment(&job, 0).await.unwrap();
        assert!(first_video_pts(&segment) < 1.5);
        jobs.remove(&created.id).await;
        jobs.remove(&of_file.id).await;
        // One that answers with no media fails as a file's probe does.
        let nothing = crate::source::tests::serve(&dir.path().join("none.mkv")).await;
        let gone = jobs.create(copy(nothing.url.clone())).await;
        assert!(matches!(gone, Err(ApiError::Failed(_))), "{gone:?}");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fmp4_jobs_serve_an_init_and_segments_that_play_after_it() {
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_sound(dir.path()) else { return };
        let created = jobs.create(fmp4_request(&input, VideoMode::Transcode)).await.unwrap();
        assert_eq!((created.segment_format, created.segment_count), (SegmentFormat::Fmp4, 15));
        let job = jobs.get(&created.id).unwrap();
        // Asked for before its process wrote it: it waits for it.
        let (_, init_path) = jobs.rendition_init(&job, 0).await.unwrap();
        assert_eq!(init_path, job.dir.join("init.mp4"));
        let init_bytes = std::fs::read(&init_path).unwrap();
        let init = read_init(&init_bytes).await;
        let video = init.track(init.video.unwrap()).unwrap().clone();
        let audio = init.tracks.iter().find(|t| t.handler == *b"soun").unwrap().clone();
        assert_eq!((video.format, audio.format), (*b"avc1", *b"mp4a"));

        let mut whole = init_bytes.clone();
        for n in 0..created.segment_count {
            let path = jobs.segment(&job, n).await.unwrap();
            assert_eq!(path, job.dir.join(format!("{n}.m4s")));
            let fragments = read_fragments_of(&init, &path).await;
            // It starts on a keyframe, at its boundary (within a frame).
            let first = &fragments[0];
            let traf = first.trafs.iter().find(|t| t.track == video.id).expect("video first");
            assert_eq!(traf.runs[0].samples[0].flags & 0x0001_0000, 0, "segment {n} starts on a keyframe");
            let shown = first.presentation_start_ms(&init).unwrap();
            assert!((shown - job.plan.boundaries[n as usize]).abs() <= 40, "segment {n} starts at {shown} ms");
            if n == 0 {
                let sound = first.trafs.iter().find(|t| t.track == audio.id).expect("sound from the start");
                assert!(sound.tfdt >= 0, "the encoder's priming is left out: {}", sound.tfdt);
            }
            whole.extend(std::fs::read(&path).unwrap());
        }
        no_parts(&job.dir);

        // The init and the segments one after another play, every frame.
        let joined = dir.path().join("joined.mp4");
        std::fs::write(&joined, &whole).unwrap();
        let decoded = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-v", "error", "-i"])
            .arg(&joined)
            .args(["-f", "null", "-"])
            .output()
            .unwrap();
        assert!(decoded.status.success() && decoded.stderr.is_empty(), "{}", String::from_utf8_lossy(&decoded.stderr));
        let counted = std::process::Command::new("ffprobe")
            .args(["-v", "error", "-count_frames", "-select_streams", "v:0"])
            .args(["-show_entries", "stream=nb_read_frames", "-of", "csv=p=0"])
            .arg(&joined)
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&counted.stdout).trim(), "750");
        jobs.remove(&created.id).await;
    }

    /// A process started again within an fMP4 job (here at segment 12, as
    /// a new bitrate or a seek would) writes the same init as the first,
    /// and its video at the same times: segment 12 follows segment 11. Its
    /// sound, converted from a little before the seek point (and primed
    /// anew), starts within a frame or two of the first process's.
    async fn fmp4_restarts_go_on_where_the_first_process_was(mode: VideoMode) {
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_sound(dir.path()) else { return };
        let created = jobs.create(fmp4_request(&input, mode)).await.unwrap();
        assert_eq!(created.video.as_ref().map(|v| v.mode), Some(mode));
        assert_eq!(created.segment_format, SegmentFormat::Fmp4);
        let job = jobs.get(&created.id).unwrap();
        let count = created.segment_count;
        assert_eq!(count, 15);
        let mut first = Vec::new();
        for n in 0..count {
            first.push(jobs.segment(&job, n).await.unwrap());
        }
        let init_bytes = std::fs::read(job.init_path()).unwrap();
        let init = read_init(&init_bytes).await;
        let mut times = Vec::new();
        for path in &first {
            times.push(decode_times(&read_fragments_of(&init, path).await));
        }
        let (_, eleven_ends) = video_span(&init, &read_fragments_of(&init, &first[11]).await);
        let video = init.video.unwrap();
        let audio = init.tracks.iter().find(|t| t.handler == *b"soun").unwrap();
        let close = |a: &[Vec<(u32, i64)>], b: &[Vec<(u32, i64)>]| {
            a.len() == b.len()
                && a.iter().zip(b).all(|(a, b)| {
                    a.len() == b.len()
                        && a.iter().zip(b).all(|(&(ta, a), &(tb, b))| {
                            ta == tb
                                && match ta {
                                    t if t == video => a == b,
                                    // 50 ms.
                                    _ => (a - b).abs() <= i64::from(audio.timescale) / 20,
                                }
                        })
                })
        };
        stopped(&job).await;
        let restarts = job.status().restarts;

        assert_eq!(job.forget_from(12), 3);
        for n in 12..count {
            let path = jobs.segment(&job, n).await.unwrap();
            let fragments = read_fragments_of(&init, &path).await;
            let again = decode_times(&fragments);
            assert!(close(&again, &times[n as usize]), "segment {n}: {again:?}, first {:?}", times[n as usize]);
            if n == 12 {
                assert_eq!(video_span(&init, &fragments).0, eleven_ends, "segment 12 follows segment 11");
            }
        }
        assert!(job.status().restarts > restarts, "made again by another process");
        assert_eq!(std::fs::read(job.init_path()).unwrap(), init_bytes, "the same init");
        assert!(job.status().warnings.is_empty(), "{:?}", job.status().warnings);
        no_parts(&job.dir);
        jobs.remove(&created.id).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fmp4_transcodes_restarted_go_on_where_they_were() {
        fmp4_restarts_go_on_where_the_first_process_was(VideoMode::Transcode).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fmp4_remuxes_restarted_go_on_where_they_were() {
        fmp4_restarts_go_on_where_the_first_process_was(VideoMode::Copy).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn a_process_writing_another_init_fails_and_the_first_stays() {
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_sound(dir.path()) else { return };
        let created = jobs.create(fmp4_request(&input, VideoMode::Transcode)).await.unwrap();
        let job = jobs.get(&created.id).unwrap();
        jobs.segment(&job, 0).await.unwrap();
        let kept = std::fs::read(job.init_path()).unwrap();
        let encoder = job.init_encoder.lock().clone().expect("recorded with the init");
        assert_eq!(encoder, InitEncoder { hardware: false, stand_in: None, preset: None }, "veryfast, as asked");
        assert!(job.store_init(&kept, 7, &encoder).is_ok(), "the same again: nothing to do");
        let err = job.store_init(b"another encoder's", 7, &encoder).unwrap_err();
        assert!(err.contains("init segment changed"), "{err}");
        assert_eq!(std::fs::read(job.init_path()).unwrap(), kept, "players have it: it stays");

        // Processes whose init isn't the one players have fail at once,
        // twice, and the job says why.
        stopped(&job).await;
        *job.init.lock() = Some(Arc::from(&b"another encoder's"[..]));
        job.forget_from(10);
        let err = jobs.segment(&job, 10).await.unwrap_err();
        assert!(matches!(&err, ApiError::Failed(m) if m.contains("init segment changed")), "{err:?}");
        assert_eq!(
            job.status().last_error.as_deref(),
            Some("the init segment changed after a restart (encoder settings differ)")
        );
        assert!(!job.is_ready(10));
        assert_eq!(std::fs::read(job.init_path()).unwrap(), kept);
        no_parts(&job.dir);
        jobs.remove(&created.id).await;
    }

    #[test]
    fn fmp4_restarts_keep_the_encoder_their_init_was_made_with() {
        let gpu = InitEncoder { hardware: true, stand_in: None, preset: None };
        let x264 = InitEncoder { hardware: false, stand_in: Some("libx264".into()), preset: Some(2) };
        let software = InitEncoder { hardware: false, stand_in: None, preset: Some(3) };
        // (pinned, planned on the GPU, a stand-in, the hardware failed, preset asked, a hardware session).
        let choose = |pinned: Option<&InitEncoder>, failed: bool, preset: Option<usize>, hw_slot: bool| {
            restart_encoder(pinned, true, true, failed, preset, hw_slot)
        };

        // Before an init: the stand-in takes over from a busy or failed GPU.
        assert_eq!(choose(None, false, None, true).unwrap(), (EncoderChoice::Planned, None));
        assert_eq!(choose(None, false, Some(1), false).unwrap(), (EncoderChoice::NoSession, Some(1)));
        assert_eq!(choose(None, true, None, true).unwrap(), (EncoderChoice::Retreat, None));
        let err = restart_encoder(None, true, false, false, None, false).unwrap_err();
        assert!(matches!(err, ApiError::Busy(_)), "{err:?}");

        // Made on the GPU: on the GPU it stays, or nothing.
        assert_eq!(choose(Some(&gpu), false, None, true).unwrap(), (EncoderChoice::Planned, None));
        let err = choose(Some(&gpu), false, None, false).unwrap_err();
        assert!(matches!(&err, ApiError::Busy(m) if m.contains("can't change encoder")), "{err:?}");
        // A failure there (a share asleep, a bad spot after a seek) is
        // tried again on the GPU; failing twice at a segment ends the job.
        assert_eq!(choose(Some(&gpu), true, None, true).unwrap(), (EncoderChoice::Planned, None));
        let err = choose(Some(&gpu), true, None, false).unwrap_err();
        assert!(matches!(&err, ApiError::Busy(m) if m.contains("can't change encoder")), "{err:?}");

        // Made by the stand-in: it stays, with a hardware session free,
        // at its preset whatever is asked.
        assert_eq!(choose(Some(&x264), false, Some(3), true).unwrap(), (EncoderChoice::Kept, Some(2)));
        assert_eq!(choose(Some(&x264), true, None, false).unwrap(), (EncoderChoice::Kept, Some(2)));
        let err = restart_encoder(Some(&x264), true, false, false, None, true).unwrap_err();
        assert!(matches!(err, ApiError::Failed(_)), "{err:?}");

        // A software encode planned: the planned encoder, at the init's preset.
        assert_eq!(
            restart_encoder(Some(&software), false, false, false, Some(0), false).unwrap(),
            (EncoderChoice::Planned, Some(3))
        );
        assert_eq!(
            restart_encoder(None, false, false, false, Some(0), false).unwrap(),
            (EncoderChoice::Planned, Some(0))
        );
    }

    #[tokio::test]
    async fn fmp4_bitrates_stay_as_they_began() {
        let dir = crate::testing::tempdir();
        let jobs = manager(dir.path());
        let mut fmp4 = job(dir.path(), vec![0, 4_000, 8_000]);
        fmp4.plan.segment_format = SegmentFormat::Fmp4;
        let err = jobs.set_bitrate(&Arc::new(fmp4), 2_000).await.unwrap_err();
        assert!(matches!(&err, ApiError::BadRequest(m) if m.contains("fMP4")), "{err:?}");
        // MPEG-TS as before: refused only for video it doesn't convert.
        let err = jobs.set_bitrate(&Arc::new(job(dir.path(), vec![0, 4_000, 8_000])), 2_000).await.unwrap_err();
        assert!(matches!(&err, ApiError::BadRequest(m) if m.contains("isn't converted")), "{err:?}");
    }

    /// A job on the automatic preset, made to look behind its player with
    /// a process that is slow (a stand-in for the real one, stopped): what
    /// `adapt` does with it.
    /// `sought`: a request waits for that segment meanwhile (a seek).
    async fn adapted(format: SegmentFormat, sought: Option<u32>) -> (Option<usize>, Option<usize>) {
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_sound(dir.path()) else { return (None, None) };
        let mut req = fmp4_request(&input, VideoMode::Transcode);
        req.segment_format = format;
        req.options.preset = Some(adaptive::AUTO.into());
        let created = jobs.create(req).await.unwrap();
        let job = jobs.get(&created.id).unwrap();
        jobs.segment(&job, 0).await.unwrap();
        if let Some(p) = job.process.lock().await.take() {
            p.stop().await;
        }
        let pinned = job.init_encoder.lock().as_ref().and_then(|e| e.preset);
        assert_eq!(pinned.is_some(), format == SegmentFormat::Fmp4, "an fMP4 job's preset is its init's");
        // Its exit sender gone: stopping it doesn't wait. In its burst, at
        // half real time over the last 3 s.
        let (_, exited) = watch::channel(false);
        let pace = Arc::new(Mutex::new(Pace::default()));
        let (now, from) = (Instant::now(), job.plan.boundaries[5]);
        pace.lock().record(now.checked_sub(Duration::from_secs(3)).unwrap(), from);
        pace.lock().record(now, from + 1_500);
        *job.process.lock().await = Some(Proc {
            start: 5,
            end: 15,
            place: Place::Disk,
            started: Instant::now(),
            next: Arc::new(AtomicU32::new(5)),
            lookahead: 6,
            pace,
            exited,
            kill: None,
            pause: Arc::new(watch::channel(false).0),
            suspended: Arc::default(),
        });
        job.last_requested.store(5, Relaxed);
        {
            let mut rt = job.runtime.lock();
            rt.state = JobState::Running;
            rt.process = Some(ProcessStatus { speed: Some(0.5), ..Default::default() });
            rt.preset = Some((3, Instant::now().checked_sub(Duration::from_secs(60)).unwrap()));
        }
        let seek = sought.map(|n| Waiting::register(&job, n));
        jobs.adapt().await;
        let after = job.runtime.lock().preset.map(|(i, _)| i);
        if seek.is_some() {
            assert_eq!(job.process.lock().await.as_ref().map(|p| p.start), Some(5), "left for the seek to restart");
        }
        drop(seek);
        if format == SegmentFormat::Fmp4 {
            assert_eq!(job.process.lock().await.as_ref().map(|p| p.start), Some(5), "left alone");
            // Made again later, it is at the init's preset.
            job.process.lock().await.take();
            job.runtime.lock().state = JobState::Idle;
            job.forget_from(6);
            jobs.segment(&job, 6).await.unwrap();
            assert_eq!(job.runtime.lock().preset.map(|(i, _)| i), pinned, "the init's preset");
        }
        jobs.remove(&created.id).await;
        (after, pinned)
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn the_automatic_preset_moves_ts_jobs_only() {
        let (ts, _) = adapted(SegmentFormat::Ts, None).await;
        let (fmp4, _) = adapted(SegmentFormat::Fmp4, None).await;
        if ts.is_none() {
            return;
        }
        assert_eq!(ts, Some(0), "behind its player at half real time: the fastest, at once");
        assert_eq!(fmp4, Some(3), "pinned: where it was");
    }

    /// A request for a segment far from the process (a seek) restarts it
    /// there: a move meanwhile would start a process only to stop it.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_preset_move_leaves_the_process_to_a_seek() {
        let (moved, _) = adapted(SegmentFormat::Ts, Some(40)).await;
        if moved.is_none() {
            return;
        }
        assert_eq!(moved, Some(3), "not moved");
    }

    #[test]
    fn a_request_far_from_the_process_is_a_seek() {
        let dir = crate::testing::tempdir();
        let job = job(dir.path(), (0..=100).map(|i| i * 2_000).collect());
        job.mark_ready(30, Place::Disk);
        // A process at segment 10 makes the next 6 soon.
        let asked = |n| {
            let _waiting = Waiting::register(&job, n);
            job.sought_elsewhere(10, 6)
        };
        assert!(!asked(10) && !asked(16), "it makes them");
        assert!(asked(17) && asked(9) && asked(40), "it doesn't");
        assert!(!asked(30), "made already: it is served as it is");
        assert!(!job.sought_elsewhere(10, 6), "nobody waits");
    }

    /// Each rendition of an fMP4 job has its own init, its segments laid
    /// out as the others', and keeps it as the player moves between them.
    #[tokio::test(flavor = "multi_thread")]
    async fn fmp4_renditions_each_have_their_init() {
        use pley_transcoder_api::VariantRequest;
        let dir = crate::testing::tempdir();
        let Some((input, jobs)) = with_sound(dir.path()) else { return };
        let variant =
            |w, h, kbps| VariantRequest { max_width: Some(w), max_height: Some(h), max_bitrate_kbps: Some(kbps) };
        let mut req = fmp4_request(&input, VideoMode::Transcode);
        req.variants = vec![variant(256, 144, 400), variant(192, 108, 200)];
        let created = jobs.create(req).await.unwrap();
        assert_eq!((created.variants, created.segment_format), (2, SegmentFormat::Fmp4));
        let job = jobs.get(&created.id).unwrap();
        let master = job.master_playlist();
        assert!(master.starts_with("#EXTM3U\n#EXT-X-VERSION:7\n"), "{master}");
        assert!(job.renditions()[2].playlist().contains("#EXT-X-MAP:URI=\"v2-init.mp4\"\n"));

        let mut inits = Vec::new();
        for k in 0..3 {
            let (rendition, path) = jobs.rendition_init(&job, k).await.unwrap();
            let expected =
                if k == 0 { job.dir.join("init.mp4") } else { job.dir.join(format!("v{k}")).join("init.mp4") };
            assert_eq!(path, expected);
            let bytes = std::fs::read(&path).unwrap();
            let init = read_init(&bytes).await;
            for n in 0..created.segment_count {
                let (_, segment) = jobs.rendition_segment(&job, k, n).await.unwrap();
                let first = &read_fragments_of(&init, &segment).await[0];
                let traf = first.trafs.iter().find(|t| Some(t.track) == init.video).expect("video first");
                assert_eq!(traf.runs[0].samples[0].flags & 0x0001_0000, 0, "v{k} {n} starts on a keyframe");
                let shown = first.presentation_start_ms(&init).unwrap();
                let at = rendition.plan.boundaries[n as usize];
                assert_eq!(at, job.plan.boundaries[n as usize], "laid out alike");
                assert!((shown - at).abs() <= 40, "v{k} segment {n} starts at {shown} ms, not {at}");
            }
            inits.push((path, bytes));
        }
        assert!(inits[0].1 != inits[1].1 && inits[1].1 != inits[2].1 && inits[0].1 != inits[2].1, "each its own");

        // Back to the first and down again, from segment 6: each keeps its init.
        for (k, n) in [(0, 6), (2, 7)] {
            job.renditions()[k].forget_from(n);
            jobs.rendition_segment(&job, k, n).await.unwrap();
            assert_eq!(jobs.rendition_init(&job, k).await.unwrap().1, inits[k].0);
        }
        for (path, bytes) in &inits {
            assert_eq!(&std::fs::read(path).unwrap(), bytes, "{}", path.display());
        }
        assert!(job.renditions().iter().all(|r| r.status().warnings.is_empty()));
        jobs.remove(&created.id).await;
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn fmp4_segments_in_memory_are_made_there() {
        use pley_transcoder_api::{EncoderInfo, HwAccel};
        let dir = crate::testing::tempdir();
        let Some((input, _)) = with_sound(dir.path()) else { return };
        // Throttled, as jobs keeping their segments in memory are.
        let x264 = EncoderInfo {
            name: "libx264".into(),
            codec: VideoCodec::H264,
            hardware: false,
            accel: HwAccel::None,
            main10: false,
            low_power: false,
            reorder_frames: None,
        };
        let caps = pley_transcoder_api::Capabilities {
            ffmpeg_available: true,
            ffprobe_available: true,
            readrate: true,
            encoders: vec![x264],
            ..Default::default()
        };
        let ff = Ffmpeg { ffmpeg: "ffmpeg".into(), ffprobe: "ffprobe".into(), caps, segment_times_relative: true };
        let jobs = manager_with(dir.path(), ff);
        let store = store(dir.path(), roomy());
        jobs.keep_in_memory(store.clone());
        let mut req = fmp4_request(&input, VideoMode::Transcode);
        req.options.throttle = true;
        let created = jobs.create(req).await.unwrap();
        let job = jobs.get(&created.id).unwrap();
        let memory_dir = job.memory.as_ref().expect("in memory").dir.clone();
        let path = jobs.segment(&job, 0).await.unwrap();
        assert_eq!(path, memory_dir.join("0.m4s"));
        assert!(job.status().memory_bytes > 0);
        assert!(job.init_path().exists() && !memory_dir.join("init.mp4").exists(), "the init is on disk");
        // Stopped as it makes the next ones: what it was making goes.
        if let Some(p) = job.process.lock().await.take() {
            p.stop().await;
        }
        no_parts(&memory_dir);
        no_parts(&job.dir);
        jobs.remove(&created.id).await;
        assert!(!memory_dir.exists());
    }

    /// The cutter on its own, on what FFmpeg writes for 6 s with keyframes
    /// at 0, 2 and 4 s, for a job of three 2 s segments.
    #[tokio::test]
    async fn fragments_go_in_their_segments_and_outside_the_window_are_left_out() {
        let dir = crate::testing::tempdir();
        if with_ffmpeg(dir.path(), "320x180").is_none() {
            return;
        }
        let out = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=size=320x180:rate=25"])
            .args(["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=48000", "-t", "6"])
            .args(["-c:v", "libx264", "-preset", "veryfast", "-bf", "2", "-sc_threshold", "0"])
            .args(["-force_key_frames", "expr:gte(t,n_forced*2)", "-c:a", "aac", "-avoid_negative_ts", "disabled"])
            .args(["-f", "mp4", "-movflags", crate::plan::FMP4_MOVFLAGS, "-write_tmcd", "0", "pipe:1"])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let stream = out.stdout;

        let background = Background::new();
        let cut = |job: &Arc<Job>, start: u32, end: u32, generation: u64, stream: &[u8]| {
            let made = SegmentsMade {
                job: job.clone(),
                place: Place::Disk,
                next: Arc::new(AtomicU32::new(start)),
                spawned: Instant::now(),
                awaited: false,
                starting: Some(background.start()),
                metrics: Arc::default(),
                pause: Arc::new(watch::channel(false).0),
                count: 0,
            };
            let reason = Arc::new(Mutex::new(None));
            let stream = stream.to_vec();
            async move {
                let encoder = InitEncoder { hardware: false, stand_in: None, preset: None };
                let pending =
                    read_fragments(stream.as_slice(), start, end, generation, encoder, made, reason.clone()).await;
                (pending, reason.lock().take())
            }
        };
        let mut fmp4 = job(dir.path(), vec![0, 2_000, 4_000, 6_000]);
        fmp4.plan.segment_format = SegmentFormat::Fmp4;
        let job = Arc::new(fmp4);

        // A process making segment 1 only (started a keyframe early, and
        // let a keyframe past its end through): the rest is left out.
        let (pending, reason) = cut(&job, 1, 2, 1, &stream).await;
        assert_eq!(reason, None);
        let pending = pending.expect("segment 1, whole once the process ended well");
        assert_eq!((pending.n, pending.part.clone()), (1, dir.path().join("1.m4s.p1")));
        assert!(!job.is_ready(1));
        pending.commit().await.unwrap();
        assert!(job.is_ready(1) && !job.is_ready(0) && !job.is_ready(2));
        let init = read_init(&std::fs::read(job.init_path()).unwrap()).await;
        let fragments = read_fragments_of(&init, &dir.path().join("1.m4s")).await;
        let starts: Vec<_> = fragments.iter().filter_map(|f| f.presentation_start_ms(&init)).collect();
        assert_eq!(starts, [2_000]);
        assert!(!dir.path().join("0.m4s").exists() && !dir.path().join("2.m4s").exists());

        // The whole: segments are made as the next begins, the last at the
        // end, and a process that didn't end well leaves no part behind.
        let (pending, reason) = cut(&job, 0, 3, 2, &stream).await;
        assert_eq!(reason, None);
        assert!(job.is_ready(0), "made once segment 1 began");
        let pending = pending.unwrap();
        assert_eq!(pending.n, 2);
        let part = pending.part.clone();
        pending.discard().await;
        assert!(!part.exists() && !job.is_ready(2));
        no_parts(dir.path());
        let first = read_fragments_of(&init, &dir.path().join("0.m4s")).await;
        let audio = init.tracks.iter().find(|t| t.handler == *b"soun").unwrap().id;
        let sound = first[0].trafs.iter().find(|t| t.track == audio).unwrap();
        assert_eq!(sound.tfdt, 0, "the encoder's priming left out");

        // Output that isn't fMP4, or stops inside a box, stops the process.
        for (broken, why) in [(&b"\0\0\0\x10moofnot an init"[..], "no movie box"), (&stream[..stream.len() - 9], "")] {
            let (pending, reason) = cut(&job, 0, 3, 3, broken).await;
            assert!(pending.is_none());
            assert!(reason.as_deref().is_some_and(|r| r.contains(why)), "{reason:?}");
            no_parts(dir.path());
        }
    }
}

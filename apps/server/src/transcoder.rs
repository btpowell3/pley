//! Client for the pley transcoder (a separate program; see docs/TRANSCODER.md).
//!
//! The server never links or runs FFmpeg itself. In *managed* mode it spawns
//! the `pley-transcoder` executable (found next to the server binary unless
//! configured), reads the announced address, supervises it (restarting with
//! backoff) and forwards its log output. In *external* mode it talks to a
//! transcoder running elsewhere (`transcoder_url`).

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::http::HeaderValue;
use bytes::Bytes;
use parking_lot::{Mutex, RwLock};
use pley_transcoder_api::{
    Announce, BitrateChanged, BitrateRequest, ConversionStatus, CoverRequest, ErrorBody, Fingerprint,
    FingerprintRequest, Frames, FramesRequest, HoldRequest, JobCreated, JobRequest, JobStatus, KeyframesRequest,
    LiveCreated, LiveRequest, LiveStatus, MediaInfo, PrefetchRequest, Prefetched, ProbeRequest,
    SUBTITLES_COMPLETE_HEADER, SubtitleRequest, TOKEN_ENV, ThumbnailRequest, TranscoderInfo, TranscoderStatus,
    TrickplayInfo, TrickplayRequest,
};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::sync::Notify;
use tracing::Level;

use crate::config::Config;
use crate::error::AppError;

#[derive(Debug, thiserror::Error)]
pub enum TranscoderError {
    #[error("the transcoder is not available{}", .0.as_deref().map(|e| format!(": {e}")).unwrap_or_default())]
    Unavailable(Option<String>),
    #[error("{message}")]
    Api { status: u16, code: String, message: String },
    #[error("transcoder request failed: {0}")]
    Http(#[from] reqwest::Error),
}

/// How much of a subtitle track the transcoder answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Extent {
    /// What it has read so far: it goes on reading.
    SoFar,
    Whole,
    /// What could be read of the file before a read error: all there is for
    /// now, and not to be kept, as the file is read again later.
    CutShort,
}

impl Extent {
    /// As an answer's `headers` say it. A transcoder from before partial
    /// answers says nothing: it only answers when done.
    fn of(headers: &reqwest::header::HeaderMap) -> Self {
        let says = |name: &str, value: &[u8]| headers.get(name).is_some_and(|v| v.as_bytes() == value);
        if says(SUBTITLES_COMPLETE_HEADER, b"0") {
            Extent::SoFar
        } else if says("cache-control", b"no-store") {
            Extent::CutShort
        } else {
            Extent::Whole
        }
    }

    /// Whether there is no more to ask for.
    pub fn is_complete(self) -> bool {
        self != Extent::SoFar
    }
}

impl TranscoderError {
    /// The transcoder no longer knows the job (it restarted or expired the
    /// job). Other 404s (segment out of range, missing input) are not this.
    pub fn is_job_gone(&self) -> bool {
        matches!(self, TranscoderError::Api { status: 404, code, .. } if code == "job_not_found")
    }
}

/// Refuses `path`, a file the transcoder is to read, when it is a link that
/// doesn't lead to a file of its kind
/// ([`crate::library::walk::leads_to_its_kind`]): a film or a subtitle file
/// swapped for a link to another kind of file since the scan is read by no
/// transcode, download, frame grab or subtitle copy, whichever asks for it.
/// A file gone (a share asleep) is the transcoder's to tell, as before.
///
/// A `.strm` file is refused too: it is text, which names where its media
/// is. What plays it gives the transcoder the server's own address for that
/// media instead ([`crate::strm::input`]); nothing else reads it.
async fn of_its_kind(path: &str) -> TranscoderResult<()> {
    let named = std::path::PathBuf::from(path);
    if crate::library::walk::is_strm(&named) {
        return Err(TranscoderError::Api {
            status: 404,
            code: "not_found".into(),
            message: "a .strm file's media is read only to play it".into(),
        });
    }
    let astray = tokio::task::spawn_blocking(move || {
        std::fs::symlink_metadata(&named).is_ok_and(|meta| meta.file_type().is_symlink())
            && !crate::library::walk::leads_to_its_kind(&named)
    })
    .await
    .unwrap_or(true);
    if astray {
        return Err(TranscoderError::Api {
            status: 404,
            code: "not_found".into(),
            message: "the file is a link to another kind of file".into(),
        });
    }
    Ok(())
}

/// [`of_its_kind`] for what a job reads: its file, and a subtitle file to burn in.
async fn job_of_its_kind(req: &JobRequest) -> TranscoderResult<()> {
    of_its_kind(&req.input).await?;
    if let Some(path) = req.subtitle.as_ref().and_then(|s| s.external_path.as_deref()) {
        of_its_kind(path).await?;
    }
    Ok(())
}

impl From<TranscoderError> for AppError {
    fn from(err: TranscoderError) -> Self {
        match err {
            // Why it isn't (its binary's path, the last words it said as it
            // went, which name files and accounts) is for the log and the
            // administrators' `/api/transcoder`, not for every client.
            TranscoderError::Unavailable(_) => {
                AppError::Unavailable("the transcoder isn't running: try again in a moment".into())
            }
            TranscoderError::Api { status: 404, message, .. } => AppError::NotFound(message),
            TranscoderError::Api { status: 400, message, .. } => AppError::BadRequest(message),
            TranscoderError::Api { status: 503, message, .. } => AppError::Unavailable(message),
            TranscoderError::Api { status: 504, message, .. } => AppError::Unavailable(message),
            // The file's trouble, not a bug. What ffprobe said names the file,
            // which is for the log.
            TranscoderError::Api { code, message, .. } if code == "unreadable_file" => {
                tracing::warn!("a file can't be played: {message}");
                AppError::BadRequest("this file can't be read: it may be damaged or incomplete".into())
            }
            // Not running, or not answering: a moment's trouble, not a bug.
            TranscoderError::Http(e) if e.is_connect() || e.is_timeout() => {
                AppError::Unavailable("the transcoder is not reachable".into())
            }
            other => AppError::Internal(anyhow::anyhow!(other.to_string())),
        }
    }
}

#[derive(Default)]
struct Node {
    base: Option<String>,
    info: Option<TranscoderInfo>,
    error: Option<String>,
}

pub struct Transcoder {
    http: reqwest::Client,
    token: String,
    managed: Option<ManagedSpec>,
    node: RwLock<Node>,
    ready: Notify,
    started: AtomicBool,
    stopping: AtomicBool,
    stop: Notify,
    supervisor: Mutex<Option<tokio::task::JoinHandle<()>>>,
    /// When each file was last read ahead (see [`Transcoder::prefetch_soon`]).
    prefetched: Mutex<HashMap<String, Instant>>,
}

/// A file is read ahead of a playback at most this often.
const PREFETCH_EVERY: Duration = Duration::from_secs(120);
/// Files remembered as read ahead before the oldest are forgotten.
const PREFETCHES_KEPT: usize = 512;
/// The transcoder's last lines on its error output kept, to say why it
/// went (an error report with its causes takes a few).
const LAST_WORDS: usize = 12;
/// How often background work waiting for transcodes asks again.
pub const TRANSCODING_LOOK: Duration = Duration::from_secs(5);

#[derive(Clone)]
struct ManagedSpec {
    binary: PathBuf,
    args: Vec<OsString>,
}

pub type TranscoderResult<T> = Result<T, TranscoderError>;

// The transcoder is Pley's own, which the server starts, or which its
// administrator set up with the token they share: its answers (segments,
// subtitles, JSON) are read whole, by these three alone.

#[allow(clippy::disallowed_methods)]
async fn whole(resp: reqwest::Response) -> reqwest::Result<Bytes> {
    resp.bytes().await
}

#[allow(clippy::disallowed_methods)]
async fn whole_text(resp: reqwest::Response) -> reqwest::Result<String> {
    resp.text().await
}

#[allow(clippy::disallowed_methods)]
async fn whole_json<T: DeserializeOwned>(resp: reqwest::Response) -> reqwest::Result<T> {
    resp.json().await
}

impl Transcoder {
    pub fn new(config: &Config) -> Arc<Self> {
        let http = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(5))
            .pool_idle_timeout(Duration::from_secs(90))
            .no_proxy()
            .build()
            .expect("http client");
        let (token, managed, base) = match &config.transcoder_url {
            Some(url) => {
                let token = config.transcoder_token.clone().unwrap_or_default();
                if token.is_empty() {
                    tracing::warn!(
                        "the transcoder at {url} is used without a token: anyone who can reach it can use it \
                         (set transcoder_token here and {TOKEN_ENV} there)"
                    );
                }
                (token, None, Some(url.trim_end_matches('/').to_owned()))
            }
            None => {
                let token = crate::auth::new_token();
                let binary = config.transcoder_path.clone().unwrap_or_else(default_transcoder_path);
                let args: Vec<OsString> = vec![
                    "--listen".into(),
                    "127.0.0.1:0".into(),
                    "--announce".into(),
                    "--exit-with-parent".into(),
                    "--work-dir".into(),
                    config.transcode_dir.clone().into_os_string(),
                    "--ffmpeg".into(),
                    config.ffmpeg.clone().into_os_string(),
                    "--ffprobe".into(),
                    config.ffprobe.clone().into_os_string(),
                    "--max-jobs".into(),
                    config.transcoder_max_jobs.to_string().into(),
                ];
                (token, Some(ManagedSpec { binary, args }), None)
            }
        };
        Arc::new(Self {
            http,
            token,
            managed,
            node: RwLock::new(Node { base, ..Default::default() }),
            ready: Notify::new(),
            started: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            stop: Notify::new(),
            supervisor: Mutex::new(None),
            prefetched: Mutex::default(),
        })
    }

    pub fn is_managed(&self) -> bool {
        self.managed.is_some()
    }

    pub fn start(self: &Arc<Self>) {
        self.started.store(true, Ordering::SeqCst);
        let this = self.clone();
        let task = if let Some(spec) = self.managed.clone() {
            tokio::spawn(async move { this.supervise(spec).await })
        } else {
            tokio::spawn(async move { this.watch_external().await })
        };
        *self.supervisor.lock() = Some(task);
    }

    /// Stop supervising; a managed transcoder is asked to exit (it stops its
    /// ffmpeg processes first) and killed only if it does not.
    pub async fn shutdown(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.stop.notify_waiters();
        let task = self.supervisor.lock().take();
        if let Some(task) = task
            && tokio::time::timeout(Duration::from_secs(15), task).await.is_err()
        {
            tracing::warn!("the transcoder supervisor did not stop in time");
        }
    }

    pub fn info(&self) -> Option<TranscoderInfo> {
        self.node.read().info.clone()
    }

    pub fn base_url(&self) -> Option<String> {
        self.node.read().base.clone()
    }

    pub fn last_error(&self) -> Option<String> {
        self.node.read().error.clone()
    }

    pub fn is_available(&self) -> bool {
        self.node.read().info.is_some()
    }

    /// Wait until the transcoder answered `/v1/info` (or the timeout elapses).
    /// Returns immediately when it was never started or failed permanently.
    pub async fn wait_ready(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            let notified = self.ready.notified();
            if self.is_available() {
                return true;
            }
            if !self.started.load(Ordering::SeqCst) || self.last_error().is_some_and(|e| e.contains("not found")) {
                return false;
            }
            let now = Instant::now();
            if now >= deadline {
                return false;
            }
            let _ = tokio::time::timeout(deadline - now, notified).await;
        }
    }

    // ---------------------------------------------------------------- API

    pub async fn probe(&self, path: &str) -> TranscoderResult<MediaInfo> {
        of_its_kind(path).await?;
        let req = ProbeRequest { path: path.to_owned(), urgent: false };
        self.post_json("/v1/probe", &req, Duration::from_secs(150)).await
    }

    /// [`Transcoder::probe`] for someone waiting to play what is probed: it
    /// waits for no playback starting, nor behind a library scan's probes.
    pub async fn probe_now(&self, path: &str) -> TranscoderResult<MediaInfo> {
        of_its_kind(path).await?;
        let req = ProbeRequest { path: path.to_owned(), urgent: true };
        self.post_json("/v1/probe", &req, Duration::from_secs(150)).await
    }

    pub async fn thumbnail(&self, req: &ThumbnailRequest) -> TranscoderResult<Bytes> {
        of_its_kind(&req.path).await?;
        let resp = self.post("/v1/thumbnail", req, Duration::from_secs(90)).await?;
        Ok(whole(resp).await?)
    }

    pub async fn cover(&self, path: &str) -> TranscoderResult<(Bytes, String)> {
        of_its_kind(path).await?;
        let resp = self.post("/v1/cover", &CoverRequest { path: path.to_owned() }, Duration::from_secs(60)).await?;
        let content_type = resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("image/jpeg")
            .to_owned();
        Ok((whole(resp).await?, content_type))
    }

    /// A subtitle track as WebVTT, whole: a subtitle file (`stream_index`
    /// `None`), converted in seconds, or a track of the file. A Matroska
    /// file's usually come in seconds too, read through its Cues; others may
    /// need a pass over the whole file, which the transcoder lets run as long
    /// as the file's size calls for (two hours for 70 GB on a slow share):
    /// the wait for those only ends for a transcoder that stopped answering.
    pub async fn subtitles(&self, path: &str, stream_index: Option<i64>) -> TranscoderResult<String> {
        of_its_kind(path).await?;
        let req = SubtitleRequest { path: path.to_owned(), stream_index, ..Default::default() };
        // A file's conversion ends within the 30 minutes the API gives a request.
        let wait = if stream_index.is_some() { Duration::from_secs(12 * 3600) } else { Duration::from_secs(25 * 60) };
        let resp = self.post("/v1/subtitles", &req, wait).await?;
        Ok(whole_text(resp).await?)
    }

    /// A subtitle track (`stream_index`, or the subtitle file at `path`)
    /// copied into a Matroska file of its own, for players that show
    /// picture subtitles next to an HLS stream. Copying a track out reads
    /// the whole file: it may take as long as a text track's conversion.
    pub async fn subtitle_matroska(&self, path: &str, stream_index: Option<i64>) -> TranscoderResult<Vec<u8>> {
        of_its_kind(path).await?;
        let req = SubtitleRequest { path: path.to_owned(), stream_index, ..Default::default() };
        let resp = self.post("/v1/subtitles/mks", &req, Duration::from_secs(12 * 3600)).await?;
        Ok(whole(resp).await?.to_vec())
    }

    /// Whether the transcoder copies subtitle tracks into files of their
    /// own ([`Transcoder::subtitle_matroska`]); older ones don't.
    pub fn copies_subtitles(&self) -> bool {
        self.info().is_some_and(|info| info.capabilities.subtitle_matroska)
    }

    /// The version of the seek previews the transcoder makes
    /// ([`TrickplayInfo::version`]): 0 from older ones, or before it answered.
    pub fn trickplay_version(&self) -> u32 {
        self.info().map_or(0, |info| info.capabilities.trickplay_version)
    }

    /// The seek-preview sets the transcoder makes at once: 1 from older
    /// ones, or before it answered.
    pub fn trickplay_runs(&self) -> u32 {
        self.info().map_or(1, |info| info.capabilities.trickplay_runs.max(1))
    }

    /// Whether the transcoder answers for a picture track's Matroska with
    /// what it has copied so far ([`Transcoder::subtitle_matroska_so_far`]);
    /// older ones answer only once it is whole.
    pub fn copies_subtitles_partially(&self) -> bool {
        self.info().is_some_and(|info| info.capabilities.subtitle_matroska_partial)
    }

    /// A picture track's Matroska ([`Transcoder::subtitle_matroska`]) as far
    /// as it has been copied, and how far that is: the transcoder
    /// goes on copying after answering, from around `from_ms` (where the
    /// player is) first when this request starts the copy; `media` (the
    /// file's, when the track is in it) spares it a probe. It answers within
    /// seconds (half a minute while the copy waits for a playback starting,
    /// or for a sleeping disk), always with a Matroska file players read.
    pub async fn subtitle_matroska_so_far(
        &self,
        path: &str,
        stream_index: Option<i64>,
        from_ms: Option<i64>,
        media: Option<MediaInfo>,
        rest: bool,
    ) -> TranscoderResult<(Bytes, Extent)> {
        of_its_kind(path).await?;
        let req = SubtitleRequest { path: path.to_owned(), stream_index, partial: true, from_ms, media, rest };
        let resp = self.post("/v1/subtitles/mks", &req, Duration::from_secs(90)).await?;
        let extent = Extent::of(resp.headers());
        Ok((whole(resp).await?, extent))
    }

    /// An embedded track's subtitles as far as they have been pulled out of
    /// the file, and how far that is (the transcoder goes on
    /// pulling them out after answering). The transcoder answers within a
    /// few seconds: with all of them when they are out by then (as a rule
    /// for a Matroska file, read through its Cues), else with those found so
    /// far.
    pub async fn subtitles_so_far(&self, path: &str, stream_index: i64) -> TranscoderResult<(String, Extent)> {
        of_its_kind(path).await?;
        let req = SubtitleRequest {
            path: path.to_owned(),
            stream_index: Some(stream_index),
            partial: true,
            ..Default::default()
        };
        let resp = self.post("/v1/subtitles", &req, Duration::from_secs(60)).await?;
        let extent = Extent::of(resp.headers());
        Ok((whole_text(resp).await?, extent))
    }

    pub async fn request_keyframes(&self, path: &str) -> TranscoderResult<()> {
        of_its_kind(path).await?;
        self.post("/v1/keyframes", &KeyframesRequest { path: path.to_owned() }, Duration::from_secs(30)).await?;
        Ok(())
    }

    /// Read the parts of a file a playback starting at `start_ms` reads first,
    /// so they come from a cache when it does (see docs/TRANSCODER.md). The
    /// transcoder gives up after 10 s, and yields to playbacks.
    /// Keep the transcoder's background work (seek previews, fingerprints,
    /// keyframe scans, probes) waiting for `span`: a direct play is starting,
    /// which the transcoder doesn't see. Transcoders before `/v1/hold` answer
    /// `404`, which changes nothing.
    pub async fn hold_background(&self, span: Duration) -> TranscoderResult<()> {
        let req = HoldRequest { ms: span.as_millis() as u64 };
        self.post("/v1/hold", &req, Duration::from_secs(5)).await?;
        Ok(())
    }

    pub async fn prefetch(&self, path: &str, start_ms: i64) -> TranscoderResult<Prefetched> {
        of_its_kind(path).await?;
        let req = PrefetchRequest { path: path.to_owned(), start_ms: Some(start_ms.max(0)) };
        self.post_json("/v1/prefetch", &req, Duration::from_secs(20)).await
    }

    /// [`Transcoder::prefetch`] in the background, unless the file was read
    /// ahead in the last [`PREFETCH_EVERY`] (or the transcoder isn't there):
    /// for when someone looks like they are about to play it.
    pub fn prefetch_soon(self: &Arc<Self>, path: &str, start_ms: i64) {
        if !self.is_available() || !self.note_prefetch(path, Instant::now()) {
            return;
        }
        let (this, path) = (self.clone(), path.to_owned());
        tokio::spawn(async move {
            match this.prefetch(&path, start_ms).await {
                Ok(done) => tracing::debug!(
                    "read ahead {path} at {start_ms} ms: {} bytes in {} ms{}",
                    done.bytes,
                    done.elapsed_ms,
                    done.skipped.map(|why| format!(" (skipped: {why})")).unwrap_or_default()
                ),
                Err(err) => tracing::debug!("reading ahead {path}: {err}"),
            }
        });
    }

    /// Whether `path` is due a prefetch at `now`, noting it if so.
    fn note_prefetch(&self, path: &str, now: Instant) -> bool {
        let mut done = self.prefetched.lock();
        if done.get(path).is_some_and(|at| now.duration_since(*at) < PREFETCH_EVERY) {
            return false;
        }
        if done.len() >= PREFETCHES_KEPT {
            done.retain(|_, at| now.duration_since(*at) < PREFETCH_EVERY);
            if done.len() >= PREFETCHES_KEPT {
                done.clear();
            }
        }
        done.insert(path.to_owned(), now);
        true
    }

    /// Chromaprint fingerprint of part of a file (intro/credits detection).
    pub async fn fingerprint(&self, req: &FingerprintRequest) -> TranscoderResult<Fingerprint> {
        of_its_kind(&req.path).await?;
        self.post_json("/v1/fingerprint", req, Duration::from_secs(15 * 60)).await
    }

    /// Darkness and contrast of the key frames of part of a video (credits detection).
    pub async fn frames(&self, req: &FramesRequest) -> TranscoderResult<Frames> {
        of_its_kind(&req.path).await?;
        self.post_json("/v1/frames", req, Duration::from_secs(15 * 60)).await
    }

    /// Make (or look up) the seek previews of a video; can take minutes, and
    /// hours paused while something is transcoded. Transcoders that make
    /// several at once bound a set by its file's size and keep a paused
    /// one's work; older ones give a set up after an hour, and lose a paused
    /// one's folder to their clean-up after three.
    pub async fn trickplay(&self, path: &str) -> TranscoderResult<TrickplayInfo> {
        of_its_kind(path).await?;
        let req = TrickplayRequest { path: path.to_owned(), ..Default::default() };
        let bounded = self.info().is_some_and(|info| info.capabilities.trickplay_runs > 0);
        let wait = Duration::from_secs(if bounded { 12 * 3600 } else { 3600 });
        self.post_json("/v1/trickplay", &req, wait).await
    }

    pub async fn trickplay_sheet(&self, id: &str, n: u32) -> TranscoderResult<Bytes> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.get(format!("{base}/v1/trickplay/{id}/{n}.jpg")))
            .timeout(Duration::from_secs(60))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(api_error(resp).await);
        }
        Ok(whole(resp).await?)
    }

    /// A new job. The transcoder may probe the file first, and pull a text
    /// track out of it to burn in, which it gives up on after 20 minutes:
    /// the wait here is longer, so its answer comes through.
    pub async fn create_job(&self, req: &JobRequest) -> TranscoderResult<JobCreated> {
        job_of_its_kind(req).await?;
        self.post_json("/v1/jobs", req, Duration::from_secs(25 * 60)).await
    }

    /// Starts making `req` into one file (a converted download), or finds
    /// the conversion made of it: transcoders with `conversions`.
    pub async fn create_conversion(&self, req: &JobRequest) -> TranscoderResult<ConversionStatus> {
        job_of_its_kind(req).await?;
        self.post_json("/v1/conversions", req, Duration::from_secs(10 * 60)).await
    }

    pub async fn conversion(&self, id: &str) -> TranscoderResult<ConversionStatus> {
        self.get_json(&format!("/v1/conversions/{id}"), Duration::from_secs(10)).await
    }

    /// A conversion's file, from the `range` a download asks for when it
    /// goes on (the caller forwards the body). A range past its end answers
    /// as the transcoder does (416).
    pub async fn conversion_file(&self, id: &str, range: Option<&HeaderValue>) -> TranscoderResult<reqwest::Response> {
        let base = self.base()?;
        let mut req = self.authed(self.http.get(format!("{base}/v1/conversions/{id}/file")));
        if let Some(range) = range {
            req = req.header(reqwest::header::RANGE, range.as_bytes());
        }
        // No overall limit: the file comes as fast as the network takes it.
        let resp = req.send().await?;
        if resp.status().is_success() || resp.status().as_u16() == 416 { Ok(resp) } else { Err(api_error(resp).await) }
    }

    /// Stops a conversion and deletes what it made (gone already is fine).
    pub async fn delete_conversion(&self, id: &str) -> TranscoderResult<()> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.delete(format!("{base}/v1/conversions/{id}")))
            .timeout(Duration::from_secs(20))
            .send()
            .await?;
        if resp.status().is_success() || resp.status().as_u16() == 404 { Ok(()) } else { Err(api_error(resp).await) }
    }

    pub async fn delete_job(&self, id: &str) -> TranscoderResult<()> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.delete(format!("{base}/v1/jobs/{id}")))
            .timeout(Duration::from_secs(20))
            .send()
            .await?;
        if resp.status().is_success() || resp.status().as_u16() == 404 { Ok(()) } else { Err(api_error(resp).await) }
    }

    pub async fn touch_job(&self, id: &str) -> TranscoderResult<()> {
        self.post(&format!("/v1/jobs/{id}/touch"), &serde_json::json!({}), Duration::from_secs(10)).await?;
        Ok(())
    }

    /// Changes a job's video bitrate as it is sent: the bitrate it goes on at.
    pub async fn set_bitrate(&self, id: &str, kbps: u32) -> TranscoderResult<u32> {
        let changed: BitrateChanged = self
            .post_json(
                &format!("/v1/jobs/{id}/bitrate"),
                &BitrateRequest { max_bitrate_kbps: kbps },
                Duration::from_secs(30),
            )
            .await?;
        Ok(changed.bitrate_kbps)
    }

    /// Whether its jobs' bitrate can change as they are sent.
    pub fn live_bitrate(&self) -> bool {
        self.info().is_some_and(|info| info.capabilities.live_bitrate)
    }

    pub async fn job_status(&self, id: &str) -> TranscoderResult<JobStatus> {
        self.get_json(&format!("/v1/jobs/{id}"), Duration::from_secs(10)).await
    }

    pub async fn status(&self) -> TranscoderResult<TranscoderStatus> {
        self.get_json("/v1/status", Duration::from_secs(10)).await
    }

    /// Whether the transcoder is transcoding now: a playback's FFmpeg or a
    /// download being converted. Background work waits until it isn't (the
    /// transcoder pauses its own meanwhile). `false` when it can't say.
    pub async fn transcoding(&self) -> bool {
        self.is_available() && self.status().await.is_ok_and(|s| s.running_processes > 0)
    }

    /// Resolves once the transcoder isn't transcoding (see [`Transcoder::transcoding`]).
    pub async fn not_transcoding(&self) {
        while self.transcoding().await {
            tokio::time::sleep(TRANSCODING_LOOK).await;
        }
    }

    /// The job's media playlist (`index.m3u8`).
    pub async fn playlist(&self, job_id: &str) -> TranscoderResult<String> {
        self.playlist_file(job_id, "index.m3u8").await
    }

    /// The job's `index.m3u8`, or its `master.m3u8` (multivariant, naming
    /// the codecs; transcoders with `hls_master_playlist`).
    pub async fn playlist_file(&self, job_id: &str, name: &str) -> TranscoderResult<String> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.get(format!("{base}/v1/jobs/{job_id}/{name}")))
            .timeout(Duration::from_secs(30))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(api_error(resp).await);
        }
        Ok(whole_text(resp).await?)
    }

    /// Streaming response of MPEG-TS segment `n` (the caller forwards the
    /// body).
    pub async fn segment(&self, job_id: &str, n: u32) -> TranscoderResult<reqwest::Response> {
        self.segment_file(job_id, &format!("{n}.ts")).await
    }

    /// A segment by its name: `12.ts`, or a lower rendition's `v1-12.ts`;
    /// in an fMP4 job `12.m4s`, `v1-12.m4s` and the init segments
    /// `init.mp4`, `v1-init.mp4`. A name in the other format than the job's
    /// answers 404.
    pub async fn segment_file(&self, job_id: &str, name: &str) -> TranscoderResult<reqwest::Response> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.get(format!("{base}/v1/jobs/{job_id}/{name}")))
            .timeout(Duration::from_secs(120))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(api_error(resp).await);
        }
        Ok(resp)
    }

    /// Whether it makes live channels (`/v1/live`).
    pub fn makes_live(&self) -> bool {
        self.info().is_some_and(|info| info.capabilities.live)
    }

    pub async fn create_live(&self, req: &LiveRequest) -> TranscoderResult<LiveCreated> {
        self.post_json("/v1/live", req, Duration::from_secs(20)).await
    }

    /// Sends a live channel's MPEG-TS, `input`, as it comes: answered when
    /// it ends (or the channel is stopped, or fails).
    pub async fn feed_live<S>(&self, id: &str, input: S) -> TranscoderResult<()>
    where
        S: futures::Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static,
    {
        let base = self.base()?;
        // No overall limit: it lasts as long as the channel is watched.
        let resp = self
            .authed(self.http.put(format!("{base}/v1/live/{id}/input")))
            .header(reqwest::header::CONTENT_TYPE, "video/mp2t")
            .body(reqwest::Body::wrap_stream(input))
            .send()
            .await?;
        if resp.status().is_success() { Ok(()) } else { Err(api_error(resp).await) }
    }

    pub async fn live_status(&self, id: &str) -> TranscoderResult<LiveStatus> {
        self.get_json(&format!("/v1/live/{id}"), Duration::from_secs(10)).await
    }

    /// Stops a live channel (gone already is fine).
    pub async fn delete_live(&self, id: &str) -> TranscoderResult<()> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.delete(format!("{base}/v1/live/{id}")))
            .timeout(Duration::from_secs(10))
            .send()
            .await?;
        if resp.status().is_success() || resp.status().as_u16() == 404 { Ok(()) } else { Err(api_error(resp).await) }
    }

    /// A live channel's playlist, which waits for its first segments.
    pub async fn live_playlist(&self, id: &str) -> TranscoderResult<String> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.get(format!("{base}/v1/live/{id}/index.m3u8")))
            .timeout(Duration::from_secs(40))
            .send()
            .await?;
        if !resp.status().is_success() {
            return Err(api_error(resp).await);
        }
        Ok(whole_text(resp).await?)
    }

    /// Streaming response of a live channel's segment (`s12.ts`).
    pub async fn live_segment(&self, id: &str, name: &str) -> TranscoderResult<reqwest::Response> {
        let base = self.base()?;
        let resp = self
            .authed(self.http.get(format!("{base}/v1/live/{id}/{name}")))
            .timeout(Duration::from_secs(30))
            .send()
            .await?;
        if resp.status().is_success() { Ok(resp) } else { Err(api_error(resp).await) }
    }

    fn base(&self) -> TranscoderResult<String> {
        let node = self.node.read();
        node.base.clone().ok_or_else(|| TranscoderError::Unavailable(node.error.clone()))
    }

    fn authed(&self, req: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        if self.token.is_empty() { req } else { req.bearer_auth(&self.token) }
    }

    async fn post<B: Serialize + ?Sized>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> TranscoderResult<reqwest::Response> {
        let base = self.base()?;
        let resp = self.authed(self.http.post(format!("{base}{path}"))).json(body).timeout(timeout).send().await?;
        if resp.status().is_success() { Ok(resp) } else { Err(api_error(resp).await) }
    }

    async fn post_json<B: Serialize + ?Sized, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
        timeout: Duration,
    ) -> TranscoderResult<T> {
        Ok(whole_json(self.post(path, body, timeout).await?).await?)
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str, timeout: Duration) -> TranscoderResult<T> {
        let base = self.base()?;
        let resp = self.authed(self.http.get(format!("{base}{path}"))).timeout(timeout).send().await?;
        if !resp.status().is_success() {
            return Err(api_error(resp).await);
        }
        Ok(whole_json(resp).await?)
    }

    async fn fetch_info(&self, base: &str) -> TranscoderResult<TranscoderInfo> {
        let resp =
            self.authed(self.http.get(format!("{base}/v1/info"))).timeout(Duration::from_secs(10)).send().await?;
        if !resp.status().is_success() {
            return Err(api_error(resp).await);
        }
        Ok(whole_json(resp).await?)
    }

    fn set_available(&self, base: String, info: TranscoderInfo) {
        let mut node = self.node.write();
        node.base = Some(base);
        node.info = Some(info);
        node.error = None;
        drop(node);
        self.ready.notify_waiters();
    }

    fn set_unavailable(&self, error: String) {
        let mut node = self.node.write();
        if self.managed.is_some() {
            node.base = None;
        }
        node.info = None;
        node.error = Some(error);
    }

    // ---------------------------------------------------------- supervision

    async fn watch_external(self: Arc<Self>) {
        let Some(base) = self.base_url() else { return };
        loop {
            match self.fetch_info(&base).await {
                Ok(info) => {
                    if !self.is_available() {
                        tracing::info!("transcoder {} at {base} is available", info.version);
                    }
                    self.set_available(base.clone(), info);
                }
                Err(err) => {
                    if self.is_available() || self.last_error().is_none() {
                        tracing::warn!("transcoder at {base} unavailable: {err}");
                    }
                    self.set_unavailable(err.to_string());
                }
            }
            if !self.sleep_unless_stopped(Duration::from_secs(15)).await {
                return;
            }
        }
    }

    async fn supervise(self: Arc<Self>, spec: ManagedSpec) {
        let mut backoff = Duration::from_secs(1);
        while !self.stopping.load(Ordering::SeqCst) {
            if !spec.binary.is_file() {
                let message = format!("transcoder binary not found at {}", spec.binary.display());
                if self.last_error().as_deref() != Some(message.as_str()) {
                    tracing::error!("{message}; transcoding, probing and thumbnails are unavailable");
                }
                self.set_unavailable(message);
                if !self.sleep_unless_stopped(Duration::from_secs(30)).await {
                    return;
                }
                continue;
            }
            let started = Instant::now();
            match self.run_once(&spec).await {
                Ok(()) => return,
                Err(message) => {
                    tracing::warn!("transcoder stopped: {message}");
                    self.set_unavailable(message);
                }
            }
            if self.stopping.load(Ordering::SeqCst) {
                return;
            }
            if started.elapsed() > Duration::from_secs(60) {
                backoff = Duration::from_secs(1);
            }
            tracing::info!("restarting transcoder in {}s", backoff.as_secs());
            if !self.sleep_unless_stopped(backoff).await {
                return;
            }
            backoff = (backoff * 2).min(Duration::from_secs(30));
        }
    }

    /// Sleep for `duration`; `false` when shutdown started (before or during).
    async fn sleep_unless_stopped(&self, duration: Duration) -> bool {
        let stop = self.stop.notified();
        tokio::pin!(stop);
        stop.as_mut().enable();
        if self.stopping.load(Ordering::SeqCst) {
            return false;
        }
        tokio::select! {
            _ = tokio::time::sleep(duration) => true,
            _ = stop => false,
        }
    }

    /// Run the transcoder until it exits (`Err`) or we are shutting down (`Ok`).
    async fn run_once(&self, spec: &ManagedSpec) -> Result<(), String> {
        let mut cmd = tokio::process::Command::new(&spec.binary);
        cmd.args(&spec.args)
            .env(TOKEN_ENV, &self.token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        cmd.creation_flags(0x0800_0000);
        let mut child = cmd.spawn().map_err(|e| format!("failed to start {}: {e}", spec.binary.display()))?;
        // Keep stdin open: the transcoder shuts down cleanly when it closes
        // (we stopped it, or died).
        let mut stdin = child.stdin.take();
        let stdout = child.stdout.take().ok_or("no stdout")?;
        let stderr = child.stderr.take().ok_or("no stderr")?;

        let said = Arc::new(Mutex::new(VecDeque::new()));
        let reader = tokio::spawn({
            let said = said.clone();
            async move {
                let mut lines = BufReader::new(stderr).lines();
                while let Ok(Some(line)) = lines.next_line().await {
                    forward_log(&line);
                    let mut said = said.lock();
                    if said.len() == LAST_WORDS {
                        said.pop_front();
                    }
                    said.push_back(line);
                }
            }
        });
        // What it said last, once it has all been read (it went).
        let why_gone = |reader: tokio::task::JoinHandle<()>| {
            let said = said.clone();
            async move {
                let _ = tokio::time::timeout(Duration::from_secs(2), reader).await;
                last_words(&said.lock())
            }
        };

        let mut stdout_lines = BufReader::new(stdout).lines();
        // Stopping while it starts (probing ffmpeg and the GPU takes seconds)
        // ends it at once: it has nothing to finish yet.
        let stop = self.stop.notified();
        tokio::pin!(stop);
        stop.as_mut().enable();
        if self.stopping.load(Ordering::SeqCst) {
            return stop_starting(&mut child).await;
        }
        let announce = tokio::select! {
            announce = tokio::time::timeout(Duration::from_secs(120), async {
                while let Ok(Some(line)) = stdout_lines.next_line().await {
                    if let Ok(a) = serde_json::from_str::<Announce>(&line)
                        && a.event == "listening" {
                            return Some(a.addr);
                        }
                }
                None
            }) => announce,
            () = &mut stop => return stop_starting(&mut child).await,
        };
        let addr = match announce {
            Ok(Some(addr)) => addr,
            Ok(None) => {
                let status = child.wait().await.map(|s| s.to_string()).unwrap_or_default();
                let why = why_gone(reader).await;
                return Err(format!("transcoder exited before announcing its address ({status}){why}"));
            }
            Err(_) => return Err("transcoder did not start within 120s".into()),
        };
        let base = format!("http://{addr}");
        let info = tokio::select! {
            info = self.fetch_info(&base) => info,
            () = &mut stop => return stop_starting(&mut child).await,
        };
        match info {
            Ok(info) => {
                tracing::info!(
                    "transcoder {} ({}) ready at {base}: ffmpeg {}, encoders [{}]",
                    info.version,
                    info.license,
                    info.capabilities.ffmpeg_version.as_deref().unwrap_or("not found"),
                    info.capabilities.encoders.iter().map(|e| e.name.as_str()).collect::<Vec<_>>().join(", ")
                );
                self.set_available(base, info);
            }
            Err(err) => return Err(format!("transcoder at {base} did not answer: {err}")),
        }
        tokio::spawn(async move { while let Ok(Some(_)) = stdout_lines.next_line().await {} });

        if self.stopping.load(Ordering::SeqCst) {
            return self.stop_child(&mut child, &mut stdin).await;
        }
        tokio::select! {
            status = child.wait() => {
                let status = status.map(|s| s.to_string()).unwrap_or_default();
                Err(format!("transcoder exited ({status}){}", why_gone(reader).await))
            }
            _ = stop => self.stop_child(&mut child, &mut stdin).await,
        }
    }

    /// Close the transcoder's stdin so it stops its jobs and exits; kill it if
    /// it is still running after a grace period.
    async fn stop_child(
        &self,
        child: &mut tokio::process::Child,
        stdin: &mut Option<tokio::process::ChildStdin>,
    ) -> Result<(), String> {
        drop(stdin.take());
        if tokio::time::timeout(Duration::from_secs(10), child.wait()).await.is_err() {
            tracing::warn!("transcoder did not exit within 10s; killing it");
            let _ = child.start_kill();
            let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
        }
        Ok(())
    }
}

/// Ends a transcoder that hasn't started serving.
async fn stop_starting(child: &mut tokio::process::Child) -> Result<(), String> {
    let _ = child.start_kill();
    let _ = tokio::time::timeout(Duration::from_secs(5), child.wait()).await;
    Ok(())
}

fn default_transcoder_path() -> PathBuf {
    let name = if cfg!(windows) { "pley-transcoder.exe" } else { "pley-transcoder" };
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(name)))
        .unwrap_or_else(|| PathBuf::from(name))
}

/// Re-emit a transcoder log line through our own logger at its level.
fn forward_log(line: &str) {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return;
    }
    match transcoder_line(trimmed) {
        (Level::ERROR, message) => tracing::error!("[transcoder] {message}"),
        (Level::WARN, message) => tracing::warn!("[transcoder] {message}"),
        (Level::INFO, message) => tracing::info!("[transcoder] {message}"),
        (_, message) => tracing::debug!("[transcoder] {message}"),
    }
}

/// How serious a line of the transcoder's is, and what it says.
fn transcoder_line(line: &str) -> (Level, &str) {
    let levels = [
        (" ERROR ", Level::ERROR),
        (" WARN ", Level::WARN),
        (" INFO ", Level::INFO),
        (" DEBUG ", Level::DEBUG),
        (" TRACE ", Level::DEBUG),
    ];
    // The first in the line: a message may have another's name in it.
    let level = levels.iter().filter_map(|(name, level)| Some((line.find(name)?, name.len(), *level))).min();
    match level {
        Some((at, name, level)) => (level, line[at + name..].trim()),
        // `Error: …`: why it couldn't start (or went), as `main` reports it.
        None if line.starts_with("Error:") || line.contains(" panicked at ") => (Level::ERROR, line),
        None => (Level::INFO, line),
    }
}

/// Why a transcoder that went did, from its last lines on its error
/// output, for the error the admin sees: its `Error:` report (with its
/// causes) when it gave one, else its last lines; `""` when it said nothing.
fn last_words(said: &VecDeque<String>) -> String {
    let lines: Vec<&str> = said.iter().map(|line| line.trim()).filter(|line| !line.is_empty()).collect();
    let from = match lines.iter().rposition(|line| line.starts_with("Error:")) {
        Some(report) => report,
        None => lines.len().saturating_sub(3),
    };
    let words = lines[from..].join(" ");
    let words = words.strip_prefix("Error:").map_or(words.as_str(), str::trim_start);
    if words.is_empty() { String::new() } else { format!(": {words}") }
}

async fn api_error(resp: reqwest::Response) -> TranscoderError {
    let status = resp.status().as_u16();
    match whole_json::<ErrorBody>(resp).await {
        Ok(body) => TranscoderError::Api { status, code: body.code, message: body.message },
        Err(_) => {
            TranscoderError::Api { status, code: "http".into(), message: format!("transcoder returned HTTP {status}") }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_the_files_trouble() {
        let failed = |code: &str| {
            let message = "probe failed: ffprobe failed: /films/Noise.mkv: Invalid data found".to_owned();
            AppError::from(TranscoderError::Api { status: 500, code: code.to_owned(), message })
        };
        match failed("unreadable_file") {
            AppError::BadRequest(m) => assert!(m.contains("damaged") && !m.contains("/films"), "{m}"),
            other => panic!("{other:?}"),
        }
        // One that can't be read just now, or an FFmpeg that failed, is the server's.
        for code in ["internal", "ffmpeg_failed"] {
            assert!(matches!(failed(code), AppError::Internal(_)), "{code}");
        }
    }

    #[tokio::test]
    async fn the_transcoder_reads_no_link_to_another_kind_of_file() {
        let dir = tempfile::tempdir().unwrap();
        let film = dir.path().join("Film (2020).mkv");
        std::fs::write(&film, b"film").unwrap();
        let path = |p: &std::path::Path| p.to_string_lossy().into_owned();
        assert!(of_its_kind(&path(&film)).await.is_ok());
        // Gone: the transcoder says so, its own way.
        assert!(of_its_kind(&path(&dir.path().join("gone.mkv"))).await.is_ok());
        #[cfg(unix)]
        {
            std::fs::write(dir.path().join("secrets.db"), b"x").unwrap();
            std::fs::write(dir.path().join("other.mkv"), b"film").unwrap();
            let link = dir.path().join("Link (2020).mkv");
            std::os::unix::fs::symlink(dir.path().join("other.mkv"), &link).unwrap();
            assert!(of_its_kind(&path(&link)).await.is_ok(), "a film's link to a film");
            std::fs::remove_file(&link).unwrap();
            std::os::unix::fs::symlink(dir.path().join("secrets.db"), &link).unwrap();
            let refused = of_its_kind(&path(&link)).await.unwrap_err();
            assert!(matches!(AppError::from(refused), AppError::NotFound(_)));
            let job = JobRequest { input: path(&film), ..Default::default() };
            assert!(job_of_its_kind(&job).await.is_ok());
            let burn =
                pley_transcoder_api::SubtitleBurnRequest { external_path: Some(path(&link)), ..Default::default() };
            let job = JobRequest { input: path(&film), subtitle: Some(burn), ..Default::default() };
            assert!(job_of_its_kind(&job).await.is_err(), "a subtitle file to burn in too");
        }
    }

    #[tokio::test]
    async fn an_unreachable_transcoder_is_unavailable_not_an_internal_error() {
        // Nothing listens on a port just freed.
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let err = reqwest::get(format!("http://127.0.0.1:{port}/v1/jobs")).await.unwrap_err();
        match AppError::from(TranscoderError::Http(err)) {
            AppError::Unavailable(message) => assert!(!message.contains("127.0.0.1"), "{message}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_transcoder_that_goes_says_why() {
        let said = |lines: &[&str]| last_words(&lines.iter().map(|l| (*l).to_owned()).collect());
        assert_eq!(
            said(&[
                "2026-10-27T03:00:00Z  INFO pley-transcoder 1.0 starting",
                "Error: the token must be a secret of at least 16 characters, not an example",
                "",
            ]),
            ": the token must be a secret of at least 16 characters, not an example"
        );
        // With its causes.
        assert_eq!(
            said(&["Error: cannot listen", "", "Caused by:", "    Address in use"]),
            ": cannot listen Caused by: Address in use"
        );
        // No report (a crash): its last lines.
        assert_eq!(said(&["one", "two", "three", "four"]), ": two three four");
        assert_eq!(said(&[]), "");
    }

    #[test]
    fn the_transcoders_lines_keep_their_level() {
        for (line, level, message) in [
            ("2026-12-21T10:00:00.000000Z  INFO listening", Level::INFO, "listening"),
            ("2026-12-21T10:00:00.000000Z  WARN slow: 0.5x", Level::WARN, "slow: 0.5x"),
            ("2026-12-21T10:00:00.000000Z ERROR ffmpeg said INFO twice", Level::ERROR, "ffmpeg said INFO twice"),
            ("2026-12-21T10:00:00.000000Z DEBUG no ERROR here", Level::DEBUG, "no ERROR here"),
            ("Error: the port is taken", Level::ERROR, "Error: the port is taken"),
            ("thread 'main' panicked at src/main.rs:1:1:", Level::ERROR, "thread 'main' panicked at src/main.rs:1:1:"),
            ("anything else", Level::INFO, "anything else"),
        ] {
            assert_eq!(transcoder_line(line), (level, message));
        }
    }

    #[test]
    fn files_are_read_ahead_at_most_every_two_minutes() {
        let transcoder = Transcoder::new(&Config::for_data_dir(std::path::Path::new("unused")));
        let now = Instant::now();
        assert!(transcoder.note_prefetch("a.mkv", now));
        assert!(!transcoder.note_prefetch("a.mkv", now + Duration::from_secs(60)), "read a minute ago");
        assert!(transcoder.note_prefetch("b.mkv", now + Duration::from_secs(60)), "another file");
        assert!(transcoder.note_prefetch("a.mkv", now + PREFETCH_EVERY));
        // Only so many are remembered.
        for n in 0..PREFETCHES_KEPT * 2 {
            assert!(transcoder.note_prefetch(&format!("{n}.mkv"), now));
        }
        assert!(transcoder.prefetched.lock().len() <= PREFETCHES_KEPT);
    }

    #[test]
    fn a_transcoder_that_isnt_running_says_nothing_of_why() {
        let gone = "transcoder exited (exit code: 1): ffmpeg failed at segment 12: /mnt/media/Film (2020).mkv";
        match AppError::from(TranscoderError::Unavailable(Some(gone.into()))) {
            AppError::Unavailable(message) => assert!(!message.contains("/mnt"), "{message}"),
            other => panic!("{other:?}"),
        }
    }
}

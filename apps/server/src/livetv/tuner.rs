//! The connections to IPTV providers: a *tuner* pulls one channel, once,
//! however many watch it, and hands what comes to each of them.
//!
//! - A source plays no more channels at once than its provider allows
//!   (`max_connections`). A channel nobody watches any more is let go after
//!   [`LINGER`], or at once when another channel needs its connection.
//! - Players watch through a *viewer*: an HLS one gets the channel from the
//!   transcoder (one live job per tuner, which every HLS viewer of it reads),
//!   a stream one the provider's MPEG-TS as it comes, from its last video
//!   keyframe. Starting to watch on a device (`client_id`, and the
//!   `<client_id>-stream` its stream reader goes by) ends what that device
//!   watched before, so changing channels on a one-connection account just
//!   works; its reads of one channel's stream opened together both stay
//!   ([`OPENED_TOGETHER`]).
//! - Channels served as HLS by the provider are read segment by segment and
//!   handed on as one MPEG-TS stream, fragmented MP4 made into it ([`fmp4`]),
//!   with the sound of an audio rendition kept apart from the picture put in
//!   ([`audio`]).
//! - A connection that breaks is made again, a few times, while the channel
//!   is watched; one whose HLS playlist stands still counts as broken, and
//!   goes on where it stopped.
//! - Whether a channel played is told ([`Played`]): one the provider gives
//!   nothing for is offline until it plays again.
//! - A recording *holds* its channel's tuner ([`Tuners::record`]): a held
//!   tuner is never let go for want of viewers, never given up for another
//!   channel, and nobody takes its connection over. A recording takes a
//!   connection only from viewers its owner could take it from, never from
//!   another recording.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use bytes::Bytes;
use futures::{Stream, StreamExt};
use parking_lot::Mutex;
use pley_transcoder_api::{HwAccel, LivePlan, LiveRequest, ts};
use serde::Serialize;
use tokio::sync::{broadcast, mpsc};
use tokio_util::sync::CancellationToken;

use super::{ChannelRow, LiveSettings};
use crate::auth::AuthUser;
use crate::error::AppError;
use crate::events::{EventBus, ServerEvent};
use crate::i18n;
use crate::playback::{CommandWindow, Controls, DeviceKind};
use crate::transcoder::Transcoder;
use crate::util::{now, now_ms};

mod audio;
mod fmp4;
mod mpegts;

/// A channel nobody watches is let go this long after the last viewer left
/// (unless its connection is wanted sooner): coming back to it is instant.
const LINGER: Duration = Duration::from_secs(20);
/// An HLS viewer that asked for nothing this long left (players ask for the
/// playlist every few seconds while they play; a paused one too).
const VIEWER_GONE: Duration = Duration::from_secs(45);
/// What the provider last sent, given to whoever joins (from its last video
/// keyframe): a quick start.
const BACKLOG_BYTES: usize = 2 << 20;
/// Chunks a slow reader may fall behind before it skips some.
const CHANNEL_CHUNKS: usize = 2048;
/// Seconds within which a device's readers of one channel's stream were
/// opened together, and both stay: a TV's player opens the stream twice as
/// it starts and keeps either, and a reader ended while its response goes on
/// would leave the channel unwatched. The LG app opens the first as it is
/// given the channel, before its player asks, which may take a while on a
/// slow start. One opened before that is a reader the device left (a TV that
/// slept with its connection open), and the new one takes its place.
const OPENED_TOGETHER: i64 = 30;
/// The provider sending nothing this long breaks the connection (its HLS
/// playlist, longer when its segments are long: [`MediaPlaylist::stall`]).
const STALL: Duration = Duration::from_secs(15);
/// This long without anything, its connection lost meanwhile, is a gap in
/// what the provider sends. An HLS channel comes a segment at a time:
/// longer.
const GAP: Duration = Duration::from_secs(5);
const HLS_GAP: Duration = Duration::from_secs(20);
/// How long a channel whose transcode failed isn't asked to be made again.
const HLS_RETRY: Duration = Duration::from_secs(30);
/// The most of a provider's HLS segment read whole (to put its audio in, or
/// to make it MPEG-TS), and of an initialization section.
const SEGMENT_BYTES: usize = 64 << 20;
const INIT_BYTES: usize = 1 << 20;
/// The pieces a segment read whole is handed on in, as a segment read as it
/// comes is: one piece larger than the backlog would empty it.
const PUSH_BYTES: usize = 64 << 10;
/// How long a provider's HLS playlist and segments may take.
const PLAYLIST_WAIT: Duration = Duration::from_secs(10);
const SEGMENT_WAIT: Duration = Duration::from_secs(20);
/// How long a new connection waits at most for the ones it takes the place
/// of to close, and how long after that, for the provider to have noticed.
const CLOSING_WAIT: Duration = Duration::from_secs(2);
const CLOSED_HEARD: Duration = Duration::from_millis(200);
/// Connection attempts in a row before a channel is given up on.
const ATTEMPTS: u32 = 5;
/// Bytes after which a connection counts as having worked (its failures
/// start again from 0). One served as HLS does with any it goes on with
/// from the one before ([`Place`]).
const WORKED_BYTES: u64 = 4 << 20;

/// What a session's channel is and how it comes (`GET /api/live/sessions/{id}/plan`).
#[derive(Debug, Clone, Serialize)]
pub struct SessionPlan {
    #[serde(flatten)]
    pub plan: LivePlan,
    /// Interlaced video is made progressive (Settings → Live TV): players
    /// leave such a channel to the transcoder rather than play it as sent.
    pub deinterlace: bool,
    /// What the provider sends, kbit/s, of late.
    pub kbps: u64,
}

/// Whether a channel played: it sent something, or the provider gave
/// nothing for it however often it was asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Played {
    pub channel_id: i64,
    pub played: bool,
}

/// How a provider refusing the account (not the channel) begins.
const REFUSED: &str = "the provider refused it";
/// How an HDHomeRun with no tuner free begins: the channel isn't offline.
const NO_TUNER: &str = "no tuner is free";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ViewerKind {
    /// Live HLS from the transcoder.
    Hls,
    /// The provider's MPEG-TS as it is.
    Stream,
}

#[derive(Debug, Clone)]
struct Viewer {
    id: String,
    user_id: i64,
    username: String,
    client_id: Option<String>,
    /// The channel whose tuner it watches: the one asked for, or its copy
    /// on another source that had a connection free.
    channel_id: i64,
    /// The channel asked for, as its player and the user's remotes know it.
    asked_id: i64,
    started_at: i64,
    last_seen: Instant,
    kind: ViewerKind,
    /// Its keyed addresses' key, for a player that can't send the
    /// Authorization header (a TV's own player).
    media_key: Option<String>,
    /// The app sign-in it was started with: the key ends with it.
    app_grant: Option<i64>,
    /// The account is an administrator's (whatever signed it in): whose
    /// connections it may take over.
    admin: bool,
    /// The commands its player obeys from a remote ([`WatchAs::controls`]).
    controls: Controls,
    /// The device it plays on, as the user's remotes show it.
    device: Option<String>,
    /// Which device that is, and what kind ([`WatchAs::device_id`]).
    device_id: String,
    device_kind: DeviceKind,
    /// Commands sent to it lately (remote control).
    commands: CommandWindow,
    /// Its device's volume, 0 to 100, where its player says it (a cast to
    /// a Google Cast device).
    volume: Option<u8>,
    /// Canceled when it is stopped from elsewhere: a stream reader's
    /// response ends, though others still watch the channel.
    stopped: CancellationToken,
    /// The most lines its picture has, where its player asked for fewer
    /// than the channel is made with ([`Tuners::smaller`]).
    max_height: Option<u32>,
    /// The language it is told in ([`WatchAs::language`]).
    language: &'static str,
}

impl Viewer {
    /// Its player is still there: a stream reader while its response is
    /// read, an HLS player while it asks for the playlist.
    fn is_there(&self) -> bool {
        self.kind == ViewerKind::Stream || self.last_seen.elapsed() < VIEWER_GONE
    }

    /// It reads the stream of `session`, an app's watch session: apps ask
    /// to watch as their device and read `stream.ts` as `<device>-stream`.
    fn reads_for(&self, session: &Viewer) -> bool {
        let (Some(reader), Some(device)) = (self.client_id.as_deref(), session.client_id.as_deref()) else {
            return false;
        };
        self.kind == ViewerKind::Stream
            && session.kind == ViewerKind::Hls
            && self.user_id == session.user_id
            && self.channel_id == session.channel_id
            && reader != device
            && device_of(reader) == device
    }
}

/// The most lines a picture has that a player asked to be smaller.
const SMALLER: u32 = 1080;

/// The most lines a live job's picture has: the settings', or fewer where
/// its player asked for them ([`Viewer::max_height`]).
fn job_height(settings: &LiveSettings, asked: Option<u32>) -> Option<u32> {
    match (settings.max_height, asked) {
        (Some(set), Some(asked)) => Some(set.min(asked)),
        (set, asked) => set.or(asked),
    }
}

/// The lines of the picture a channel's job makes, by its plan: its
/// transcode's, or the channel's own when copied (none for radio).
fn lines_made(plan: &LivePlan) -> Option<i64> {
    (plan.video != "none").then_some(plan.out_height.or(plan.height)).flatten()
}

/// Whether viewer `v`'s player is there ([`Viewer::is_there`]): an app's
/// watch session whose stream it reads instead is, while that is read. Its
/// session is the one the player knows, so it stays: remotes list and
/// command it, and a stop reaches the player.
fn is_there(viewers: &HashMap<String, Viewer>, v: &Viewer) -> bool {
    v.is_there() || viewers.values().any(|reader| reader.reads_for(v))
}

/// One of a user's viewers, as their remotes see it (`GET /api/sessions`).
#[derive(Debug, Clone)]
pub struct RemoteViewer {
    pub session_id: String,
    pub user_id: i64,
    pub channel_id: i64,
    pub device: Option<String>,
    pub device_id: String,
    pub device_kind: DeviceKind,
    pub controls: Controls,
    pub started_at: i64,
    /// When its player last asked for the channel (unix ms).
    pub seen_at_ms: i64,
    pub volume: Option<u8>,
}

impl From<&Viewer> for RemoteViewer {
    fn from(v: &Viewer) -> Self {
        Self {
            session_id: v.id.clone(),
            user_id: v.user_id,
            channel_id: v.asked_id,
            device: v.device.clone(),
            device_id: v.device_id.clone(),
            device_kind: v.device_kind,
            controls: v.controls.clone(),
            started_at: v.started_at,
            seen_at_ms: now_ms() - v.last_seen.elapsed().as_millis() as i64,
            volume: v.volume,
        }
    }
}

/// A watching session ended from elsewhere (taken over, or stopped): whose
/// it was, and what its player is told.
#[derive(Debug, Clone)]
struct Ended {
    user_id: i64,
    why: Option<String>,
}

/// The home a take-over happens in, as it is then: the taker's name, and
/// the accounts in the home, whose viewers are told who took their
/// connection.
pub struct InHome {
    pub name: String,
    pub accounts: HashSet<i64>,
}

/// How a channel is watched.
pub struct WatchAs {
    /// The device watching: what it watched before ends.
    pub client_id: Option<String>,
    pub kind: ViewerKind,
    /// Its playlist's address carries a key (a player that can't send the
    /// Authorization header).
    pub keyed: bool,
    /// The account is an administrator's (whatever signed it in).
    pub admin: bool,
    /// Every connection being in use, the channel whose connection to take.
    pub take_over: Option<i64>,
    /// The home, read as the take-over is asked for, when the account is in
    /// it (`None` when it isn't, or nothing is taken over): the viewers it
    /// takes a connection from who are in the home too are told who did.
    pub home: Option<InHome>,
    /// The commands its player obeys from a remote (`player_command`).
    pub controls: Controls,
    /// The device, as the user's remotes show it.
    pub device: Option<String>,
    /// Which device that is ([`crate::api::remote::device_id_of`]); `None`:
    /// the session stands for itself.
    pub device_id: Option<String>,
    /// What kind of device it is ([`crate::api::remote::device_kind_of`]).
    pub device_kind: DeviceKind,
    /// The language its viewer is told in why it ended
    /// ([`crate::i18n::for_user`]).
    pub language: &'static str,
}

/// A connection of a source whose connections are all in use, as someone
/// refused one is told of it.
#[derive(Debug, Clone, Serialize)]
pub struct BusyConnection {
    pub channel_id: i64,
    pub channel_name: String,
    /// Who watches it: named to administrators only.
    pub watchers: Vec<String>,
    /// How many people watch it.
    pub people: usize,
    /// Only the one asking watches it (on another device).
    pub yours: bool,
    /// A recording holds it: nobody takes it over.
    pub recording: bool,
    /// The one asking may take it over (`take_over`): it's theirs, or they
    /// are an administrator and nobody watching it is, and nothing records it.
    pub can_take_over: bool,
}

/// A recording asking for its channel's tuner ([`Tuners::record`]).
pub struct RecordAs<'a> {
    pub recording_id: i64,
    /// Its owner, whose rights say whose connections it may take.
    pub user_id: i64,
    pub username: &'a str,
    /// The owner's account is an administrator's.
    pub admin: bool,
    /// The tuner it read before ([`Held::serial`]), when it reads again.
    pub after: Option<u64>,
}

/// A recording's hold on a tuner, until [`Tuners::unhold`].
pub struct Held {
    /// The channel whose tuner it holds: the one asked for, or a copy.
    pub channel_id: i64,
    /// Which tuner it is ([`RecordAs::after`]).
    pub serial: u64,
    /// What came lately, from its last keyframe: nothing when the same
    /// tuner is read again.
    pub backlog: Vec<Bytes>,
    /// What comes from now on, its own receiver: a reader that falls
    /// behind is told how much it missed.
    pub rx: broadcast::Receiver<Bytes>,
    /// Canceled when an administrator stops the channel or its source.
    pub stopped: CancellationToken,
    /// How many times its connection was lost and had again after a gap
    /// ([`GAP`]).
    pub gaps: Arc<AtomicU32>,
}

/// How many sessions ended from elsewhere are remembered, for their players
/// to be told why (all are forgotten past it).
const ENDED_KEPT: usize = 500;

/// Someone watching, as administrators see it.
#[derive(Debug, Clone, Serialize)]
pub struct ViewerStatus {
    pub session_id: String,
    pub user_id: i64,
    pub username: String,
    pub kind: ViewerKind,
    pub started_at: i64,
}

/// A connection in use, as administrators see it.
#[derive(Debug, Clone, Serialize)]
pub struct TunerStatus {
    pub channel_id: i64,
    pub channel_name: String,
    pub source_id: i64,
    pub source_name: String,
    pub started_at: i64,
    /// The provider is sending.
    pub connected: bool,
    pub error: Option<String>,
    pub bytes_in: u64,
    /// What the provider sends, kbit/s (over the last seconds).
    pub kbps: u64,
    pub viewers: Vec<ViewerStatus>,
    /// How many recordings hold it.
    pub recordings: usize,
    /// Nobody watches or records it: it goes soon.
    pub idle: bool,
    /// What the transcoder makes of it, for HLS viewers.
    pub plan: Option<LivePlan>,
    /// The transcoder makes it now: an HLS player asked for it. Until then
    /// players read it as the provider sends it.
    pub transcoding: bool,
}

/// What a player watches with.
#[derive(Debug, Clone, Serialize)]
pub struct Watching {
    pub session_id: String,
    /// The live HLS playlist (HLS viewers).
    pub url: String,
    pub kind: ViewerKind,
}

struct Feed {
    /// What the provider sent lately, with where its last keyframe starts.
    backlog: ts::Backlog,
    tx: Option<broadcast::Sender<Bytes>>,
}

impl Feed {
    fn new() -> Self {
        Self { backlog: ts::Backlog::new(BACKLOG_BYTES), tx: Some(broadcast::channel(CHANNEL_CHUNKS).0) }
    }

    fn push(&mut self, chunk: &Bytes) {
        self.backlog.push(chunk);
    }

    /// What a new reader is given first: the tables and what came from the
    /// last video keyframe, so the picture starts whole and at once instead
    /// of seconds behind (players skip ahead to catch up: the picture jumps).
    fn start(&self) -> Vec<Bytes> {
        self.backlog.start()
    }
}

/// The device a client id is: players read a channel's stream as
/// `<client_id>-stream`, beside the session asked for as `<client_id>`.
fn device_of(client: &str) -> &str {
    client.strip_suffix("-stream").unwrap_or(client)
}

/// A device asking to watch ([`Tuners::watch`]): `ids`, the channel and its
/// copies; `at`, now (unix seconds).
struct Asked<'a> {
    user_id: i64,
    client: &'a str,
    kind: ViewerKind,
    ids: &'a [i64],
    at: i64,
}

impl Asked<'_> {
    /// Whether viewer `v` ends as this device asks: what it watched before,
    /// and its stream reader of another channel. Its reader of this
    /// channel's stream opened with this one stays ([`OPENED_TOGETHER`]).
    fn ends(&self, v: &Viewer) -> bool {
        let Some(theirs) = v.client_id.as_deref() else { return false };
        if v.user_id != self.user_id {
            return false;
        }
        let this_channel = self.ids.contains(&v.channel_id);
        if self.kind == ViewerKind::Stream
            && v.kind == ViewerKind::Stream
            && this_channel
            && self.at - v.started_at <= OPENED_TOGETHER
        {
            return false;
        }
        theirs == self.client || (device_of(theirs) == device_of(self.client) && !this_channel)
    }
}

/// Who asks for a connection: a viewer's account, or a recording's owner.
struct Taker<'a> {
    id: i64,
    name: &'a str,
    /// The account is an administrator's: whose connections it may take over.
    admin: bool,
}

/// What a viewer whose connection a recording took is told, in their
/// language.
fn taken_for_recording(viewer: &Viewer) -> String {
    i18n::t(viewer.language, "live.takenForRecording")
}

/// What a viewer whose connection `taker` took over to watch `channel` is
/// told, in their language. The taker is named, with the channel, only to their own devices
/// and to someone else in the home when they are in it too (`home`, as it
/// is at the take-over); anyone else learns only that the connection was
/// needed.
fn taken_over_why(viewer: &Viewer, taker: i64, home: Option<&InHome>, channel: &str) -> String {
    if viewer.user_id == taker {
        return i18n::t_with(viewer.language, "live.movedToDevice", &[("channel", channel)]);
    }
    match home {
        Some(home) if home.accounts.contains(&viewer.user_id) => {
            i18n::t_with(viewer.language, "live.takenInHome", &[("channel", channel), ("name", &home.name)])
        }
        _ => i18n::t(viewer.language, "live.takenOver"),
    }
}

struct TunerState {
    connected: bool,
    error: Option<String>,
    bytes_in: u64,
    /// When something came last, and whether its connection was lost since.
    came: Instant,
    broke: bool,
    /// It comes as HLS.
    hls: bool,
    /// Bytes counted at the start of the current rate window.
    rate: (Instant, u64, u64),
    idle_since: Option<Instant>,
    /// The provider was given up on.
    ended: bool,
    /// The transcoder's jobs that failed, why and when, keyed as
    /// [`Tuner::hls`]: not made again for [`HLS_RETRY`] (players that read
    /// the provider's stream keep a tuner long after, and the trouble may
    /// pass: a transcode slot frees). A job made smaller for a player
    /// failing keeps the channel's own job from nobody.
    hls_failed: HashMap<Option<u32>, (String, Instant)>,
    plan: Option<LivePlan>,
    /// A player asked for the transcoder's playlist: it is made now.
    transcoding: bool,
}

impl Default for TunerState {
    fn default() -> Self {
        Self {
            connected: false,
            error: None,
            bytes_in: 0,
            came: Instant::now(),
            broke: false,
            hls: false,
            rate: (Instant::now(), 0, 0),
            idle_since: None,
            ended: false,
            hls_failed: HashMap::new(),
            plan: None,
            transcoding: false,
        }
    }
}

struct Tuner {
    /// Which tuner it is, of all made since the server started: a recording
    /// that joins the one it read before isn't given its backlog again.
    serial: u64,
    channel_id: i64,
    channel_name: String,
    source_id: i64,
    source_name: String,
    url: String,
    user_agent: String,
    /// An HDHomeRun's channel ([`Tune::device`]).
    device: bool,
    started_at: i64,
    feed: Mutex<Feed>,
    state: Mutex<TunerState>,
    /// Connections had again after a while without ([`Held::gaps`]).
    gaps: Arc<AtomicU32>,
    stop: CancellationToken,
    /// Canceled once its connection to the provider is closed.
    gone: CancellationToken,
    /// The transcoder's live jobs, once an HLS viewer came, by the lines
    /// their players asked for ([`Viewer::max_height`]): `None` is the
    /// channel's own, at the size the settings make it when it starts.
    hls: tokio::sync::Mutex<HashMap<Option<u32>, String>>,
    played: mpsc::UnboundedSender<Played>,
}

impl Tuner {
    fn is_live(&self) -> bool {
        !self.stop.is_cancelled() && !self.state.lock().ended
    }

    fn push(&self, chunk: Bytes) {
        {
            let mut state = self.state.lock();
            if state.bytes_in == 0 {
                let _ = self.played.send(Played { channel_id: self.channel_id, played: true });
            }
            state.bytes_in += chunk.len() as u64;
            let gap = if state.hls { HLS_GAP } else { GAP };
            if std::mem::take(&mut state.broke) && state.came.elapsed() >= gap {
                self.gaps.fetch_add(1, Ordering::Relaxed);
            }
            state.came = Instant::now();
            state.connected = true;
            state.error = None;
        }
        let mut feed = self.feed.lock();
        feed.push(&chunk);
        if let Some(tx) = &feed.tx {
            let _ = tx.send(chunk);
        }
    }

    /// What came lately and what comes from now on, as one stream; `None`
    /// once the tuner stopped.
    fn subscribe(&self) -> Option<impl Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static + use<>> {
        let feed = self.feed.lock();
        let rx = feed.tx.as_ref()?.subscribe();
        let backlog = feed.start();
        drop(feed);
        let live = futures::stream::unfold(rx, |mut rx| async move {
            loop {
                match rx.recv().await {
                    Ok(chunk) => return Some((Ok(chunk), rx)),
                    // A reader that fell behind skips what it missed: the
                    // MPEG-TS demuxer finds its way again.
                    Err(broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(broadcast::error::RecvError::Closed) => return None,
                }
            }
        });
        Some(futures::stream::iter(backlog.into_iter().map(Ok)).chain(live))
    }

    fn close(&self) {
        self.stop.cancel();
        self.feed.lock().tx = None;
    }

    fn kbps(&self) -> u64 {
        let mut state = self.state.lock();
        let (since, at_start, last) = state.rate;
        let elapsed = since.elapsed().as_secs_f64();
        if elapsed >= 10.0 {
            let rate = ((state.bytes_in - at_start) as f64 * 8.0 / 1000.0 / elapsed) as u64;
            state.rate = (Instant::now(), state.bytes_in, rate);
            rate
        } else if last == 0 && elapsed > 1.0 {
            ((state.bytes_in - at_start) as f64 * 8.0 / 1000.0 / elapsed) as u64
        } else {
            last
        }
    }
}

/// Whether the provider may still count a connection let go at `at`, `gone`
/// once closed here.
fn may_be_open(gone: &CancellationToken, at: Instant) -> bool {
    !gone.is_cancelled() || at.elapsed() < CLOSED_HEARD
}

pub struct Tuners {
    transcoder: Arc<Transcoder>,
    events: EventBus,
    http: reqwest::Client,
    /// HDHomeRuns' streams: redirects elsewhere aren't followed.
    device_http: reqwest::Client,
    tuners: Mutex<HashMap<i64, Arc<Tuner>>>,
    viewers: Mutex<HashMap<String, Viewer>>,
    /// Decisions to start a tuner, one at a time (they count connections).
    starting: tokio::sync::Mutex<()>,
    /// Recordings holding channels' tuners, by the channel the tuner pulls
    /// ([`Tuners::record`]), each with what an administrator stopping the
    /// channel cancels.
    holds: Mutex<HashMap<i64, HashMap<i64, CancellationToken>>>,
    /// Tuners let go whose connections may not be closed yet, or only just
    /// ([`Tuner::gone`]), by source, with when they were let go: another
    /// waits for them where they are counted.
    closing: Mutex<Vec<(i64, CancellationToken, Instant)>>,
    /// Counts the tuners made ([`Tuner::serial`]).
    made: std::sync::atomic::AtomicU64,
    /// Sessions ended from elsewhere (taken over, or stopped): their
    /// players are told why.
    ended: Mutex<HashMap<String, Ended>>,
    /// Why, by the keyed address's key of those that had one (a TV's own
    /// player asks by the key alone).
    ended_keys: Mutex<Vec<(String, Option<String>)>>,
    played: mpsc::UnboundedSender<Played>,
}

/// What a tuner needs to know of its channel.
pub struct Tune<'a> {
    pub channel: &'a ChannelRow,
    pub source_name: String,
    pub max_connections: i64,
    pub user_agent: String,
    /// The source is an HDHomeRun ([`super::hdhomerun`]): its streams are
    /// MPEG-TS from the device itself, and a `503` means no tuner is free.
    pub device: bool,
}

impl Tuners {
    pub fn new(
        transcoder: Arc<Transcoder>,
        events: EventBus,
        http: reqwest::Client,
        device_http: reqwest::Client,
        played: mpsc::UnboundedSender<Played>,
    ) -> Arc<Self> {
        Arc::new(Self {
            transcoder,
            events,
            http,
            device_http,
            tuners: Mutex::default(),
            viewers: Mutex::default(),
            starting: tokio::sync::Mutex::new(()),
            holds: Mutex::default(),
            closing: Mutex::default(),
            made: std::sync::atomic::AtomicU64::new(0),
            ended: Mutex::default(),
            ended_keys: Mutex::default(),
            played,
        })
    }

    /// Whether any channel of `source_id` is being pulled.
    pub fn source_busy(&self, source_id: i64) -> bool {
        self.tuners.lock().values().any(|t| t.source_id == source_id && t.is_live())
    }

    /// Lets go of channels nobody watches, every few seconds.
    pub fn start(self: &Arc<Self>, stopping: CancellationToken) {
        let this = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            loop {
                tokio::select! {
                    () = stopping.cancelled() => break,
                    _ = tick.tick() => {}
                }
                this.reap();
            }
            let all: Vec<Arc<Tuner>> = this.tuners.lock().drain().map(|(_, t)| t).collect();
            for tuner in all {
                this.stop_tuner(&tuner);
            }
        });
    }

    fn reap(&self) {
        let mut changed = false;
        {
            let mut viewers = self.viewers.lock();
            let gone: Vec<String> = viewers.values().filter(|v| !is_there(&viewers, v)).map(|v| v.id.clone()).collect();
            if !gone.is_empty() {
                let users: Vec<i64> = gone.iter().filter_map(|id| viewers.remove(id)).map(|v| v.user_id).collect();
                changed = true;
                self.events.sessions_changed(users);
            }
        }
        let watched = self.watched();
        let tuners: Vec<Arc<Tuner>> = self.tuners.lock().values().cloned().collect();
        for tuner in tuners {
            let watching = watched.get(&tuner.channel_id).copied().unwrap_or(0);
            let gone = {
                let mut state = tuner.state.lock();
                if watching > 0 {
                    state.idle_since = None;
                    false
                } else {
                    let since = *state.idle_since.get_or_insert_with(Instant::now);
                    state.ended || since.elapsed() >= LINGER
                }
            };
            if gone || tuner.stop.is_cancelled() {
                self.remove_tuner(&tuner);
                changed = true;
            }
        }
        if changed {
            self.events.send(ServerEvent::LiveTunersChanged);
        }
    }

    /// How many watch or record each channel whose tuner is pulled: a
    /// recording's hold counts as one watching.
    fn watched(&self) -> HashMap<i64, usize> {
        let mut watched: HashMap<i64, usize> = self.viewers.lock().values().fold(HashMap::new(), |mut m, v| {
            *m.entry(v.channel_id).or_insert(0) += 1;
            m
        });
        for (channel, holds) in self.holds.lock().iter() {
            *watched.entry(*channel).or_insert(0) += holds.len();
        }
        watched
    }

    /// Whether a recording holds channel `channel_id`'s tuner.
    fn held(&self, channel_id: i64) -> bool {
        self.holds.lock().get(&channel_id).is_some_and(|h| !h.is_empty())
    }

    /// Stops the recordings holding channel `channel_id`'s tuner, as an
    /// administrator stopping it does: their holds go, and each recording
    /// is told by its token.
    fn stop_holds(&self, channel_id: i64) {
        if let Some(holds) = self.holds.lock().remove(&channel_id) {
            for stopped in holds.into_values() {
                stopped.cancel();
            }
        }
    }

    fn remove_tuner(&self, tuner: &Arc<Tuner>) {
        {
            let mut tuners = self.tuners.lock();
            if tuners.get(&tuner.channel_id).is_some_and(|t| Arc::ptr_eq(t, tuner)) {
                tuners.remove(&tuner.channel_id);
            }
        }
        self.stop_tuner(tuner);
    }

    fn stop_tuner(&self, tuner: &Arc<Tuner>) {
        if !tuner.stop.is_cancelled() {
            tracing::info!(channel = tuner.channel_id, name = %tuner.channel_name, "live channel let go");
            let mut closing = self.closing.lock();
            closing.retain(|(_, gone, at)| may_be_open(gone, *at));
            closing.push((tuner.source_id, tuner.gone.clone(), Instant::now()));
        }
        tuner.close();
        let (transcoder, tuner) = (self.transcoder.clone(), tuner.clone());
        tokio::spawn(async move {
            let jobs: Vec<String> = tuner.hls.lock().await.drain().map(|(_, job)| job).collect();
            for job in jobs {
                let _ = transcoder.delete_live(&job).await;
            }
        });
    }

    /// Channels pulled now, by source.
    pub fn in_use(&self) -> HashMap<i64, usize> {
        let mut out = HashMap::new();
        for t in self.tuners.lock().values().filter(|t| t.is_live()) {
            *out.entry(t.source_id).or_insert(0) += 1;
        }
        out
    }

    pub async fn stop_source(&self, source_id: i64) {
        let tuners: Vec<Arc<Tuner>> =
            self.tuners.lock().values().filter(|t| t.source_id == source_id).cloned().collect();
        for t in &tuners {
            self.end_viewers(|v| v.channel_id == t.channel_id);
            self.stop_holds(t.channel_id);
            self.remove_tuner(t);
        }
        if !tuners.is_empty() {
            self.events.send(ServerEvent::LiveTunersChanged);
        }
    }

    pub async fn stop_channel(&self, channel_id: i64) {
        let tuner = self.tuners.lock().get(&channel_id).cloned();
        if let Some(t) = tuner {
            self.end_viewers(|v| v.channel_id == channel_id);
            self.stop_holds(channel_id);
            self.remove_tuner(&t);
            self.events.send(ServerEvent::LiveTunersChanged);
        }
    }

    /// Channel `channel_id` was hidden: who asked for it ends, on its copy
    /// on another source too. Its tuner goes unless it plays for a channel
    /// still shown (it's that one's copy).
    pub fn hide_channel(&self, channel_id: i64) {
        let ended = self.end_viewers(|v| v.asked_id == channel_id);
        let tuner = self.tuners.lock().get(&channel_id).cloned();
        let unwatched = tuner
            .filter(|_| !self.held(channel_id) && !self.viewers.lock().values().any(|v| v.channel_id == channel_id));
        if let Some(t) = &unwatched {
            self.remove_tuner(t);
        }
        if ended || unwatched.is_some() {
            self.events.send(ServerEvent::LiveTunersChanged);
        }
    }

    /// Ends the viewers `which` picks: whether there were any.
    fn end_viewers(&self, which: impl Fn(&Viewer) -> bool) -> bool {
        let mut viewers = self.viewers.lock();
        let mut users = Vec::new();
        viewers.retain(|_, v| {
            let ends = which(v);
            if ends {
                users.push(v.user_id);
            }
            !ends
        });
        let ended = !users.is_empty();
        self.events.sessions_changed(users);
        ended
    }

    /// Starts `user` watching `tune.channel`: through the tuner already
    /// pulling it, or a new one when its source has a connection free.
    /// `keyed`: the HLS playlist's address carries a key of its own instead
    /// of needing the token (docs/API.md, "Keyed URLs").
    ///
    /// `tunes`: the channel asked for, then the same channel on other
    /// sources. A tuner already pulling any of them is joined; else the
    /// first with a connection free is tuned; else the one asked for, as
    /// though it had no copies (taking `take_over`'s connection, or `409`).
    pub async fn watch(
        self: &Arc<Self>,
        user: &AuthUser,
        tunes: &[Tune<'_>],
        how: WatchAs,
    ) -> Result<Watching, AppError> {
        let WatchAs {
            client_id,
            kind,
            keyed,
            admin,
            take_over,
            home,
            controls,
            device,
            device_id,
            device_kind,
            language,
        } = how;
        let ids: Vec<i64> = tunes.iter().map(|t| t.channel.id).collect();
        // What this device watched before ends: its connection is free. Its
        // stream reader of another channel too, though that response may not
        // have closed yet (channels changed quickly would find them all in use).
        // A copy of this channel isn't another channel. A reader of this
        // channel's stream opened just now stays ([`OPENED_TOGETHER`]).
        if let Some(client) = client_id.as_deref().filter(|c| !c.is_empty()) {
            let asked = Asked { user_id: user.id, client, kind, ids: &ids, at: now() };
            self.viewers.lock().retain(|_, v| {
                let ends = asked.ends(v);
                // A reader of this channel replaced ends its response too:
                // one left going would play uncounted, and the channel would
                // stop under it once nobody else watched.
                if ends && v.kind == ViewerKind::Stream && ids.contains(&v.channel_id) {
                    v.stopped.cancel();
                }
                !ends
            });
        }
        let session_id = uuid::Uuid::new_v4().simple().to_string();
        let media_key = (keyed && kind == ViewerKind::Hls).then(crate::playback::new_media_key);
        let url = match &media_key {
            Some(key) => format!("/api/live/media/{key}/index.m3u8"),
            None => format!("/api/live/sessions/{session_id}/index.m3u8"),
        };
        let tuner = {
            let _one = self.starting.lock().await;
            // Not in the match: its guard would live through start_tuner's own lock.
            let pulling = {
                let tuners = self.tuners.lock();
                ids.iter().find_map(|id| tuners.get(id).filter(|t| t.is_live()).cloned())
            };
            let taker = Taker { id: user.id, name: &user.username, admin };
            let tuner = match pulling {
                Some(t) => t,
                None => self.start_any_tuner(&taker, home.as_ref(), tunes, take_over)?,
            };
            // The copy that plays it: its tuner is the viewer's.
            let channel_id = tuner.channel_id;
            // Watching before the lock goes: a take-over, made under it too,
            // then counts this viewer and tells it, where one made between
            // finding the tuner and adding the viewer would miss it.
            self.viewers.lock().insert(
                session_id.clone(),
                Viewer {
                    id: session_id.clone(),
                    user_id: user.id,
                    username: user.username.clone(),
                    client_id,
                    channel_id,
                    asked_id: ids[0],
                    started_at: now(),
                    last_seen: Instant::now(),
                    kind,
                    media_key,
                    app_grant: user.app.as_ref().map(|app| app.grant_id),
                    admin,
                    controls,
                    device,
                    device_id: device_id.unwrap_or_else(|| format!("session-{session_id}")),
                    device_kind,
                    commands: CommandWindow::default(),
                    volume: None,
                    stopped: CancellationToken::new(),
                    max_height: None,
                    language,
                },
            );
            tuner
        };
        tuner.state.lock().idle_since = None;
        self.events.send(ServerEvent::LiveTunersChanged);
        // A new session for the user's remotes, and the one this device
        // watched before gone from them: a change of channel.
        self.events.send(ServerEvent::SessionsChanged { user_id: user.id });
        Ok(Watching { url, session_id, kind })
    }

    /// Holds a tuner for recording `how.recording_id`: the one already
    /// pulling the channel or one of its copies (`tunes`, as for
    /// [`Self::watch`]), else a new one on a connection free, else on a
    /// connection held only by viewers its owner could take it from (they
    /// are told a recording needed it). Never another recording's: `409`
    /// with the connections in use, as a viewer would be told. The hold is
    /// made before the decision's lock goes, so nothing takes it between.
    pub async fn record(self: &Arc<Self>, how: RecordAs<'_>, tunes: &[Tune<'_>]) -> Result<Held, AppError> {
        let ids: Vec<i64> = tunes.iter().map(|t| t.channel.id).collect();
        let taker = Taker { id: how.user_id, name: how.username, admin: how.admin };
        let one = self.starting.lock().await;
        let pulling = {
            let tuners = self.tuners.lock();
            ids.iter().find_map(|id| tuners.get(id).filter(|t| t.is_live()).cloned())
        };
        let tuner = match pulling {
            Some(t) => t,
            None => self.start_for_recording(&taker, tunes)?,
        };
        let (backlog, rx) = {
            let feed = tuner.feed.lock();
            let rx = feed.tx.as_ref().ok_or_else(|| AppError::Unavailable("the channel stopped".into()))?.subscribe();
            // The same tuner read again: what came before was written already.
            let backlog = if how.after == Some(tuner.serial) { Vec::new() } else { feed.start() };
            (backlog, rx)
        };
        let stopped = CancellationToken::new();
        self.holds.lock().entry(tuner.channel_id).or_default().insert(how.recording_id, stopped.clone());
        drop(one);
        tuner.state.lock().idle_since = None;
        tracing::info!(channel = tuner.channel_id, recording = how.recording_id, "live channel held for a recording");
        self.events.send(ServerEvent::LiveTunersChanged);
        Ok(Held { channel_id: tuner.channel_id, serial: tuner.serial, backlog, rx, stopped, gaps: tuner.gaps.clone() })
    }

    /// A tuner for a recording, as [`Self::record`] says.
    fn start_for_recording(self: &Arc<Self>, taker: &Taker<'_>, tunes: &[Tune<'_>]) -> Result<Arc<Tuner>, AppError> {
        let Some(asked) = tunes.first() else {
            return Err(AppError::not_found("no channel to tune"));
        };
        for tune in tunes {
            match self.start_tuner(taker, None, tune, None) {
                Err(AppError::ConflictWith(..)) => continue,
                started => return started,
            }
        }
        for tune in tunes {
            let on_source = self.on_source(tune.channel.source_id);
            if let Some(taken) = on_source.iter().find(|t| self.may_take_over(taker.id, taker.admin, t.channel_id)) {
                self.take_over(taken, taker.name, Some("recording"), taken_for_recording);
                return Ok(self.tune(tune));
            }
        }
        Err(self.all_in_use(taker, asked, &self.on_source(asked.channel.source_id)))
    }

    /// Lets go of recording `recording_id`'s hold on channel `channel_id`'s
    /// tuner ([`Held::channel_id`]): the tuner goes once nobody watches or
    /// records it.
    pub fn unhold(&self, channel_id: i64, recording_id: i64) {
        let released = {
            let mut holds = self.holds.lock();
            let released = holds.get_mut(&channel_id).is_some_and(|h| h.remove(&recording_id).is_some());
            if holds.get(&channel_id).is_some_and(HashMap::is_empty) {
                holds.remove(&channel_id);
            }
            released
        };
        if released {
            self.events.send(ServerEvent::LiveTunersChanged);
        }
    }

    /// Why the session a keyed address's `key` opened ended, when it was
    /// taken over or stopped (`Some(None)`: stopped without a word).
    pub fn ended_by_key(&self, key: &str) -> Option<Option<String>> {
        self.ended_keys.lock().iter().find(|(k, _)| crate::playback::same_key(k, key)).map(|(_, why)| why.clone())
    }

    /// The session a keyed address's `key` opens, who watches in it, the
    /// app sign-in it was started with and its device.
    pub fn by_media_key(&self, key: &str) -> Option<(String, i64, Option<i64>, Option<String>)> {
        self.viewers
            .lock()
            .values()
            .find(|v| v.media_key.as_deref().is_some_and(|k| crate::playback::same_key(k, key)))
            .map(|v| (v.id.clone(), v.user_id, v.app_grant, v.device.clone()))
    }

    /// Tunes the first of `tunes` whose source has a connection free (or one
    /// nobody watches); when none has, the first as [`Self::start_tuner`]
    /// would, taking `take_over`'s connection or saying who holds them.
    fn start_any_tuner(
        self: &Arc<Self>,
        taker: &Taker<'_>,
        home: Option<&InHome>,
        tunes: &[Tune<'_>],
        take_over: Option<i64>,
    ) -> Result<Arc<Tuner>, AppError> {
        let Some((asked, copies)) = tunes.split_first() else {
            return Err(AppError::not_found("no channel to tune"));
        };
        if copies.is_empty() {
            return self.start_tuner(taker, home, asked, take_over);
        }
        for tune in tunes {
            match self.start_tuner(taker, home, tune, None) {
                Err(AppError::ConflictWith(..)) => continue,
                started => return started,
            }
        }
        self.start_tuner(taker, home, asked, take_over)
    }

    /// The tuners of `source_id` pulling now.
    fn on_source(&self, source_id: i64) -> Vec<Arc<Tuner>> {
        self.tuners.lock().values().filter(|t| t.source_id == source_id && t.is_live()).cloned().collect()
    }

    fn start_tuner(
        self: &Arc<Self>,
        taker: &Taker<'_>,
        home: Option<&InHome>,
        tune: &Tune<'_>,
        take_over: Option<i64>,
    ) -> Result<Arc<Tuner>, AppError> {
        let watched = self.watched();
        let on_source: Vec<Arc<Tuner>> = self
            .tuners
            .lock()
            .values()
            .filter(|t| t.source_id == tune.channel.source_id && t.is_live())
            .cloned()
            .collect();
        if tune.max_connections > 0 && on_source.len() as i64 >= tune.max_connections {
            // A channel nobody watches gives its connection up.
            match on_source.iter().find(|t| !watched.contains_key(&t.channel_id)) {
                Some(idle) => self.remove_tuner(idle),
                None => match take_over.and_then(|id| on_source.iter().find(|t| t.channel_id == id)) {
                    Some(held) if self.held(held.channel_id) => {
                        return Err(AppError::forbidden("that channel is being recorded: its connection stays"));
                    }
                    Some(held) if self.may_take_over(taker.id, taker.admin, held.channel_id) => {
                        let channel = tune.channel.display_name();
                        self.take_over(held, taker.name, None, |v| taken_over_why(v, taker.id, home, channel));
                    }
                    Some(_) => {
                        return Err(AppError::forbidden(
                            "someone else watches that channel: only an administrator takes it over, from those who aren't",
                        ));
                    }
                    None => return Err(self.all_in_use(taker, tune, &on_source)),
                },
            }
        }
        Ok(self.tune(tune))
    }

    /// Makes a tuner for `tune` and starts pulling its channel: once the
    /// connections its source had are closed, where all it allows would be
    /// open otherwise. A provider counting two of one, or an HDHomeRun whose
    /// tuner isn't free yet, would refuse it.
    fn tune(&self, tune: &Tune<'_>) -> Arc<Tuner> {
        let tuner = Arc::new(Tuner {
            serial: self.made.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1,
            channel_id: tune.channel.id,
            channel_name: tune.channel.display_name().to_owned(),
            source_id: tune.channel.source_id,
            source_name: tune.source_name.clone(),
            url: tune.channel.stream_url.clone(),
            user_agent: tune.user_agent.clone(),
            device: tune.device,
            started_at: now(),
            feed: Mutex::new(Feed::new()),
            state: Mutex::new(TunerState::default()),
            gaps: Arc::default(),
            stop: CancellationToken::new(),
            gone: CancellationToken::new(),
            hls: tokio::sync::Mutex::default(),
            played: self.played.clone(),
        });
        tracing::info!(channel = tuner.channel_id, name = %tuner.channel_name, source = %tuner.source_name, "live channel tuned");
        let open = self.on_source(tuner.source_id).len();
        self.tuners.lock().insert(tuner.channel_id, tuner.clone());
        let closing: Vec<CancellationToken> = {
            let closing = self.closing.lock();
            closing
                .iter()
                .filter(|(s, gone, at)| *s == tuner.source_id && may_be_open(gone, *at))
                .map(|c| c.1.clone())
                .collect()
        };
        let full = tune.max_connections > 0 && (open + closing.len()) as i64 >= tune.max_connections;
        let http = if tune.device { self.device_http.clone() } else { self.http.clone() };
        let t = tuner.clone();
        tokio::spawn(async move {
            // Said however it ends.
            let _gone = t.gone.clone().drop_guard();
            if full && !closing.is_empty() {
                let closed = async {
                    for gone in &closing {
                        gone.cancelled().await;
                    }
                    // The provider hears of it a moment later.
                    tokio::time::sleep(CLOSED_HEARD).await;
                };
                tokio::select! {
                    _ = tokio::time::timeout(CLOSING_WAIT, closed) => {}
                    () = t.stop.cancelled() => {}
                }
            }
            pull(t, http).await;
        });
        tuner
    }

    /// Whether a user may take channel `channel_id`'s connection over: no
    /// recording holds it, and all who watch it are them, or they are an
    /// administrator and none of those watching it is.
    fn may_take_over(&self, user_id: i64, admin: bool, channel_id: i64) -> bool {
        !self.held(channel_id)
            && self
                .viewers
                .lock()
                .values()
                .filter(|v| v.channel_id == channel_id)
                .all(|v| v.user_id == user_id || (admin && !v.admin))
    }

    /// Ends everyone watching `held`, telling them `why` (their players at
    /// once, through their event streams, with `reason` for apps to word
    /// it), and lets its connection go for `by` to use.
    fn take_over(&self, held: &Arc<Tuner>, by: &str, reason: Option<&'static str>, why: impl Fn(&Viewer) -> String) {
        let told: Vec<(Viewer, String)> = {
            let mut viewers = self.viewers.lock();
            let told: Vec<(Viewer, String)> =
                viewers.values().filter(|v| v.channel_id == held.channel_id).map(|v| (v.clone(), why(v))).collect();
            for (v, why) in &told {
                self.remember_ended(v, Some(why.clone()));
            }
            viewers.retain(|_, v| v.channel_id != held.channel_id);
            told
        };
        tracing::info!(channel = held.channel_id, by = %by, "live channel's connection taken over");
        let users: Vec<i64> = told.iter().map(|(v, _)| v.user_id).collect();
        // Told before the stream stops: a player whose stream breaks off
        // knows why instead of tuning again.
        for (v, message) in told {
            // The channel its player asked for, which it knows the session by.
            self.events.send(ServerEvent::LiveTakenOver {
                user_id: v.user_id,
                session_id: v.id,
                channel_id: v.asked_id,
                message,
                reason,
            });
        }
        self.remove_tuner(held);
        self.events.send(ServerEvent::LiveTunersChanged);
        self.events.sessions_changed(users);
    }

    /// Remembers that `viewer` was ended from elsewhere, and `why`: its
    /// player's next request is told (`410`), by its session or its key.
    fn remember_ended(&self, viewer: &Viewer, why: Option<String>) {
        let mut ended = self.ended.lock();
        if ended.len() > ENDED_KEPT {
            ended.clear();
        }
        ended.insert(viewer.id.clone(), Ended { user_id: viewer.user_id, why: why.clone() });
        if let Some(key) = &viewer.media_key {
            let mut ended_keys = self.ended_keys.lock();
            if ended_keys.len() > ENDED_KEPT {
                ended_keys.clear();
            }
            ended_keys.push((key.clone(), why));
        }
    }

    fn all_in_use(&self, taker: &Taker<'_>, tune: &Tune<'_>, on_source: &[Arc<Tuner>]) -> AppError {
        let (user_id, admin) = (taker.id, taker.admin);
        let held: HashSet<i64> = self.holds.lock().iter().filter(|(_, h)| !h.is_empty()).map(|(c, _)| *c).collect();
        let connections: Vec<BusyConnection> = {
            let viewers = self.viewers.lock();
            on_source
                .iter()
                .map(|t| {
                    let watching: Vec<&Viewer> = viewers.values().filter(|v| v.channel_id == t.channel_id).collect();
                    let mut who: Vec<String> = watching.iter().map(|v| v.username.clone()).collect();
                    // One person on two devices is named once.
                    who.sort_unstable();
                    who.dedup();
                    let recording = held.contains(&t.channel_id);
                    BusyConnection {
                        channel_id: t.channel_id,
                        channel_name: t.channel_name.clone(),
                        people: who.len(),
                        watchers: if admin { who } else { Vec::new() },
                        yours: !watching.is_empty() && watching.iter().all(|v| v.user_id == user_id),
                        recording,
                        can_take_over: !recording
                            && watching.iter().all(|v| v.user_id == user_id || (admin && !v.admin)),
                    }
                })
                .collect()
        };
        let n = tune.max_connections;
        let on = |what: &str, recording: bool| {
            let names: Vec<&str> =
                connections.iter().filter(|c| c.recording == recording).map(|c| c.channel_name.as_str()).collect();
            (!names.is_empty()).then(|| format!("{what} {}", names.join(", ")))
        };
        let message = format!(
            "{} allows {} at once, and {} in use: {}.",
            tune.source_name,
            if n == 1 { "one connection".to_owned() } else { format!("{n} connections") },
            if n == 1 { "it is" } else { "all are" },
            [on("watching", false), on("recording", true)].into_iter().flatten().collect::<Vec<_>>().join("; ")
        );
        AppError::ConflictWith(message, serde_json::json!({ "connections": connections }))
    }

    fn viewer(&self, session_id: &str, user: &AuthUser) -> Result<Viewer, AppError> {
        let mut viewers = self.viewers.lock();
        let Some(v) = viewers.get_mut(session_id).filter(|v| v.user_id == user.id) else {
            return Err(match self.ended.lock().get(session_id) {
                Some(ended) => AppError::SessionStopped(ended.why.clone()),
                None => AppError::SessionStopped(Some("this channel isn't being watched any more".into())),
            });
        };
        v.last_seen = Instant::now();
        Ok(v.clone())
    }

    fn tuner_of(&self, viewer: &Viewer) -> Result<Arc<Tuner>, AppError> {
        self.tuners
            .lock()
            .get(&viewer.channel_id)
            .cloned()
            .ok_or_else(|| AppError::SessionStopped(Some("the channel was stopped".into())))
    }

    pub fn leave(&self, session_id: &str, user: &AuthUser) -> bool {
        let removed = {
            let mut viewers = self.viewers.lock();
            match viewers.get(session_id) {
                Some(v) if v.user_id == user.id || user.is_admin => viewers.remove(session_id),
                _ => None,
            }
        };
        if let Some(viewer) = &removed {
            self.events.send(ServerEvent::LiveTunersChanged);
            self.events.send(ServerEvent::SessionsChanged { user_id: viewer.user_id });
        }
        removed.is_some()
    }

    /// The viewers of `user_id` whose players are still there, for their
    /// remotes: an app's stream reader is its watch session.
    pub fn playing(&self, user_id: i64) -> Vec<RemoteViewer> {
        let viewers = self.viewers.lock();
        let theirs: Vec<&Viewer> = viewers.values().filter(|v| v.user_id == user_id).collect();
        theirs
            .iter()
            .filter(|v| is_there(&viewers, v) && !theirs.iter().any(|session| v.reads_for(session)))
            .map(|v| RemoteViewer::from(*v))
            .collect()
    }

    /// Viewer `session_id`, whoever's it is, while its player is there.
    pub fn present(&self, session_id: &str) -> Option<RemoteViewer> {
        let viewers = self.viewers.lock();
        viewers.get(session_id).filter(|v| is_there(&viewers, v)).map(RemoteViewer::from)
    }

    /// Whether `user_id` has a viewer of `client_id` there: a device's newer
    /// viewer, started as the one before ends.
    pub fn watching_on(&self, user_id: i64, client_id: &str) -> bool {
        let viewers = self.viewers.lock();
        viewers
            .values()
            .any(|v| v.user_id == user_id && v.client_id.as_deref() == Some(client_id) && is_there(&viewers, v))
    }

    /// Counts a remote's command to viewer `session_id`: whether it may go
    /// ([`CommandWindow::take`]), or `None` when the viewer is no longer
    /// there (stopped, taken over or swept since the remote looked it up).
    pub fn take_command(&self, session_id: &str) -> Option<bool> {
        let mut viewers = self.viewers.lock();
        if !viewers.get(session_id).is_some_and(|v| is_there(&viewers, v)) {
            return None;
        }
        viewers.get_mut(session_id).map(|v| v.commands.take())
    }

    /// Keeps viewer `session_id`'s volume, as its player says it: whether it
    /// changed.
    pub fn report_volume(&self, session_id: &str, percent: u8) -> bool {
        let mut viewers = self.viewers.lock();
        let Some(viewer) = viewers.get_mut(session_id) else { return false };
        let changed = viewer.volume != Some(percent);
        viewer.volume = Some(percent);
        changed
    }

    /// Ends viewer `session_id` from elsewhere (`DELETE /api/sessions/{id}`):
    /// `user`'s own, or anyone's for who oversees playback (an administrator,
    /// or one of Pley's own apps allowed `activity` on an administrator's
    /// account: see [`AuthUser::oversees_playback`]). Its player hears
    /// `session_stopped` and its next requests answer `410` with `message`.
    /// `None` when no viewer of that id is known; one ended already is fine.
    /// The stream an app reads for it ends with it.
    pub fn stop(&self, session_id: &str, user: &AuthUser, message: Option<String>) -> Option<Result<(), AppError>> {
        let viewer = {
            let mut viewers = self.viewers.lock();
            match viewers.get(session_id) {
                Some(v) if v.user_id == user.id || user.oversees_playback() => {
                    let viewer = viewers.remove(session_id)?;
                    let readers: Vec<String> =
                        viewers.values().filter(|r| r.reads_for(&viewer)).map(|r| r.id.clone()).collect();
                    for reader in readers.iter().filter_map(|id| viewers.remove(id)) {
                        reader.stopped.cancel();
                        self.remember_ended(&reader, message.clone());
                    }
                    Some(viewer)
                }
                Some(_) => return Some(Err(AppError::forbidden("not your session"))),
                None => None,
            }
        };
        let Some(viewer) = viewer else {
            return self.ended.lock().get(session_id).map(|ended| {
                if ended.user_id == user.id || user.oversees_playback() {
                    Ok(())
                } else {
                    Err(AppError::forbidden("not your session"))
                }
            });
        };
        viewer.stopped.cancel();
        self.remember_ended(&viewer, message.clone());
        tracing::info!(channel = viewer.channel_id, by = %user.username, "live session stopped");
        self.events.send(ServerEvent::SessionStopped {
            user_id: viewer.user_id,
            session_id: viewer.id.clone(),
            message,
            by_admin: viewer.user_id != user.id,
        });
        self.events.send(ServerEvent::LiveTunersChanged);
        self.events.send(ServerEvent::SessionsChanged { user_id: viewer.user_id });
        Some(Ok(()))
    }

    /// The accounts watching now.
    pub fn watchers(&self) -> HashSet<i64> {
        self.viewers.lock().values().map(|v| v.user_id).collect()
    }

    /// Ends everything `user_id` watches, as [`Self::stop`] by an
    /// administrator does; whether that was anything.
    pub fn stop_user(&self, user_id: i64) -> bool {
        let ended: Vec<Viewer> =
            self.viewers.lock().extract_if(|_, v| v.user_id == user_id).map(|(_, viewer)| viewer).collect();
        for viewer in &ended {
            viewer.stopped.cancel();
            self.remember_ended(viewer, None);
            // An app's stream reader is its watch session, which is told.
            if !ended.iter().any(|session| viewer.reads_for(session)) {
                self.events.send(ServerEvent::SessionStopped {
                    user_id,
                    session_id: viewer.id.clone(),
                    message: None,
                    by_admin: true,
                });
            }
        }
        if !ended.is_empty() {
            self.events.send(ServerEvent::LiveTunersChanged);
            self.events.send(ServerEvent::SessionsChanged { user_id });
        }
        !ended.is_empty()
    }

    /// What the transcoder makes of the channel a session watches, once it
    /// has looked at its first moment (starting its live job when there is
    /// none yet, which makes nothing until a player asks for its playlist);
    /// `None` when that takes longer than `wait`. Players that read MPEG-TS
    /// themselves play a channel sent as it is (H.264 and AAC), or one they
    /// decode, straight from `stream.ts`: sooner than its first segments,
    /// and with no transcode.
    pub async fn plan(
        &self,
        session_id: &str,
        user: &AuthUser,
        settings: &LiveSettings,
        hwaccel: HwAccel,
        wait: Duration,
    ) -> Result<Option<SessionPlan>, AppError> {
        let viewer = self.viewer(session_id, user)?;
        let tuner = self.tuner_of(&viewer)?;
        let known = |plan: LivePlan| SessionPlan { plan, deinterlace: settings.deinterlace, kbps: tuner.kbps() };
        // A player that asked for a smaller picture reads a job of its own,
        // which says what it makes (the channel's says its own size).
        if viewer.max_height.is_some() {
            let job = tuner.hls.lock().await.get(&viewer.max_height).cloned();
            if let Some(job) = job
                && let Ok(status) = self.transcoder.live_status(&job).await
                && let Some(plan) = status.plan
            {
                return Ok(Some(known(plan)));
            }
        }
        // Known already (asked again for the player's details): no job for it.
        // Taken out first: `known` locks the tuner's state for its rate.
        let plan = tuner.state.lock().plan.clone();
        if let Some(plan) = plan {
            return Ok(Some(known(plan)));
        }
        let job = self.hls_job(&tuner, settings, hwaccel, viewer.max_height).await?;
        let deadline = Instant::now() + wait;
        loop {
            let plan = tuner.state.lock().plan.clone();
            if let Some(plan) = plan {
                return Ok(Some(known(plan)));
            }
            if let Ok(status) = self.transcoder.live_status(&job).await
                && let Some(plan) = status.plan
            {
                tuner.state.lock().plan = Some(plan.clone());
                return Ok(Some(known(plan)));
            }
            if Instant::now() >= deadline || !tuner.is_live() {
                return Ok(None);
            }
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }

    /// The live playlist of an HLS viewer's channel, the transcoder's job
    /// made when it is the first.
    pub async fn playlist(
        &self,
        session_id: &str,
        user: &AuthUser,
        settings: &LiveSettings,
        hwaccel: HwAccel,
    ) -> Result<String, AppError> {
        let viewer = self.viewer(session_id, user)?;
        let tuner = self.tuner_of(&viewer)?;
        let asked = viewer.max_height;
        for attempt in 0..2 {
            let job = self.hls_job(&tuner, settings, hwaccel, asked).await?;
            match self.transcoder.live_playlist(&job).await {
                Ok(text) => {
                    let started = !std::mem::replace(&mut tuner.state.lock().transcoding, true);
                    // What makes it is settled as it starts: the processor,
                    // with no hardware session free.
                    if started
                        && asked.is_none()
                        && let Ok(status) = self.transcoder.live_status(&job).await
                        && status.plan.is_some()
                    {
                        tuner.state.lock().plan = status.plan;
                    }
                    // A job of its own names its segments as the channel's own
                    // job does: their addresses say which ([`tagged`]).
                    return Ok(if asked.is_some() { tagged(&text, &job) } else { text });
                }
                Err(err) if err.is_job_gone() && attempt == 0 => {
                    // The transcoder restarted, or gave up on it: once more.
                    let mut hls = tuner.hls.lock().await;
                    if hls.get(&asked) == Some(&job) {
                        hls.remove(&asked);
                    }
                }
                Err(err) => {
                    // The job failed (no transcode slot free, say): its reason, not the bare error,
                    // before the feed's end records it too.
                    if let Ok(status) = self.transcoder.live_status(&job).await
                        && let Some(why) = status.error
                        && tuner.state.lock().connected
                    {
                        tuner.state.lock().hls_failed.insert(asked, (why, Instant::now()));
                    }
                    return Err(self.why_not(&tuner, asked, err.into()));
                }
            }
        }
        Err(self.why_not(&tuner, asked, AppError::Unavailable("the channel didn't start".into())))
    }

    /// The error a player of the job for `asked` lines gets: what the
    /// provider did, when it is to blame.
    fn why_not(&self, tuner: &Tuner, asked: Option<u32>, fallback: AppError) -> AppError {
        let state = tuner.state.lock();
        match (&state.error, state.connected, state.hls_failed.get(&asked).map(|(why, _)| why)) {
            (Some(why), false, _) => AppError::Unavailable(format!("{} isn't playing: {why}", tuner.channel_name)),
            (_, _, Some(why)) => AppError::Unavailable(format!("{} can't be shown: {why}", tuner.channel_name)),
            _ => fallback,
        }
    }

    /// The channel's live job for players that asked for at most `asked`
    /// lines (`None`: the channel's own), made when it is the first.
    async fn hls_job(
        &self,
        tuner: &Arc<Tuner>,
        settings: &LiveSettings,
        hwaccel: HwAccel,
        asked: Option<u32>,
    ) -> Result<String, AppError> {
        let mut hls = tuner.hls.lock().await;
        if let Some(job) = hls.get(&asked) {
            return Ok(job.clone());
        }
        {
            let mut state = tuner.state.lock();
            match state.hls_failed.get(&asked) {
                Some((why, at)) if at.elapsed() < HLS_RETRY => {
                    return Err(AppError::Unavailable(format!("{} can't be shown: {why}", tuner.channel_name)));
                }
                // Long enough ago: tried again.
                Some(_) => {
                    state.hls_failed.remove(&asked);
                }
                None => {}
            }
        }
        if !tuner.is_live() {
            return Err(self.why_not(tuner, asked, AppError::Unavailable("the channel stopped".into())));
        }
        if !self.transcoder.is_available() {
            return Err(AppError::Unavailable("the transcoder isn't running".into()));
        }
        if !self.transcoder.makes_live() {
            return Err(AppError::Unavailable("this transcoder doesn't make live channels: update it".into()));
        }
        let created = self
            .transcoder
            .create_live(&LiveRequest {
                label: Some(tuner.channel_name.clone()),
                owner: Some("Live TV".into()),
                deinterlace: settings.deinterlace,
                force_transcode: false,
                max_height: job_height(settings, asked),
                max_bitrate_kbps: None,
                hwaccel,
                window_seconds: Some(settings.timeshift_minutes * 60),
                // Made once an HLS player asks: players that read the
                // provider's stream need only the plan.
                on_demand: true,
            })
            .await?;
        let input = tuner.subscribe().ok_or_else(|| AppError::Unavailable("the channel stopped".into()))?;
        // The channel's own job says what the channel is made into; one made
        // smaller for a player says it to that player alone ([`Tuners::plan`]).
        let own = asked.is_none();
        let (transcoder, t, job) = (self.transcoder.clone(), tuner.clone(), created.id.clone());
        tokio::spawn(async move {
            let result = transcoder.feed_live(&job, input).await;
            if t.stop.is_cancelled() {
                return;
            }
            // The transcoder stopped making it: say why, unless the provider is to blame.
            if let Ok(status) = transcoder.live_status(&job).await {
                // One that failed before it knew the channel says nothing of
                // it: the plan known already (a direct player's details) stays.
                if own && status.plan.is_some() {
                    t.state.lock().plan = status.plan;
                }
                let connected = t.state.lock().connected;
                if let Some(why) = status.error
                    && connected
                {
                    tracing::warn!(channel = t.channel_id, "the transcoder gave up on a live channel: {why}");
                    t.state.lock().hls_failed.insert(asked, (why, Instant::now()));
                }
            } else if let Err(err) = result {
                tracing::warn!(channel = t.channel_id, "sending a live channel to the transcoder failed: {err}");
            }
            let mut hls = t.hls.lock().await;
            if hls.get(&asked) == Some(&job) {
                hls.remove(&asked);
                if hls.is_empty() {
                    t.state.lock().transcoding = false;
                }
            }
        });
        // What it is made into, for the administrators' view, once it is known.
        if own {
            let (transcoder, t, job) = (self.transcoder.clone(), tuner.clone(), created.id.clone());
            tokio::spawn(async move {
                for _ in 0..10 {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    match transcoder.live_status(&job).await {
                        Ok(status) if status.plan.is_some() => {
                            t.state.lock().plan = status.plan;
                            break;
                        }
                        Ok(_) => {}
                        Err(_) => break,
                    }
                }
            });
        }
        hls.insert(asked, created.id.clone());
        Ok(created.id)
    }

    /// The viewer's player can't show the channel's picture as big as it is
    /// made (a browser that can't decode 4K H.264): its picture has at most
    /// [`SMALLER`] lines from now, from a job of its own, while others
    /// watching keep theirs. `false` when its picture is no bigger already,
    /// or isn't known to be (a radio channel has none).
    pub fn smaller(&self, session_id: &str, user: &AuthUser) -> Result<bool, AppError> {
        let viewer = self.viewer(session_id, user)?;
        let tuner = self.tuner_of(&viewer)?;
        let made = tuner.state.lock().plan.as_ref().and_then(lines_made);
        if viewer.max_height.is_some() || !made.is_some_and(|lines| lines > i64::from(SMALLER)) {
            return Ok(false);
        }
        if let Some(v) = self.viewers.lock().get_mut(session_id) {
            v.max_height = Some(SMALLER);
        }
        tracing::info!(
            channel = tuner.channel_id,
            session = session_id,
            "a player asked for the channel at {SMALLER}p"
        );
        Ok(true)
    }

    /// A segment of an HLS viewer's channel.
    pub async fn segment(&self, session_id: &str, user: &AuthUser, name: &str) -> Result<reqwest::Response, AppError> {
        if !is_segment_name(name) {
            return Err(AppError::not_found(format!("no file {name}")));
        }
        let viewer = self.viewer(session_id, user)?;
        let tuner = self.tuner_of(&viewer)?;
        let job = tuner.hls.lock().await.get(&viewer.max_height).cloned();
        let job = job.ok_or_else(|| AppError::not_found("the channel is starting again"))?;
        Ok(self.transcoder.live_segment(&job, name).await?)
    }

    /// The provider's MPEG-TS of a stream viewer's channel, as it comes,
    /// for as long as the response is read.
    pub fn stream(
        self: &Arc<Self>,
        session_id: &str,
        user: &AuthUser,
    ) -> Result<impl Stream<Item = Result<Bytes, std::io::Error>> + Send + 'static + use<>, AppError> {
        let viewer = self.viewer(session_id, user)?;
        // Before anything can fail: a reader whose stream can't be read isn't
        // left counted. After the check that it is the asker's, so a session
        // of someone else's is never ended here.
        let guard = Leaves { tuners: self.clone(), session_id: session_id.to_owned() };
        let tuner = self.tuner_of(&viewer)?;
        let stream = tuner.subscribe().ok_or_else(|| AppError::Unavailable("the channel stopped".into()))?;
        Ok(stream
            .map(move |chunk| {
                let _watching = &guard;
                chunk
            })
            .take_until(viewer.stopped.cancelled_owned()))
    }

    /// The connections in use, for administrators.
    pub async fn status(&self) -> Vec<TunerStatus> {
        let tuners: Vec<Arc<Tuner>> = self.tuners.lock().values().filter(|t| !t.stop.is_cancelled()).cloned().collect();
        let viewers: Vec<Viewer> = self.viewers.lock().values().cloned().collect();
        let holds: HashMap<i64, usize> = self.holds.lock().iter().map(|(c, h)| (*c, h.len())).collect();
        let mut out: Vec<TunerStatus> = tuners
            .iter()
            .map(|t| {
                let watching: Vec<ViewerStatus> = viewers
                    .iter()
                    .filter(|v| v.channel_id == t.channel_id)
                    .map(|v| ViewerStatus {
                        session_id: v.id.clone(),
                        user_id: v.user_id,
                        username: v.username.clone(),
                        kind: v.kind,
                        started_at: v.started_at,
                    })
                    .collect();
                let kbps = t.kbps();
                let recordings = holds.get(&t.channel_id).copied().unwrap_or(0);
                let state = t.state.lock();
                TunerStatus {
                    channel_id: t.channel_id,
                    channel_name: t.channel_name.clone(),
                    source_id: t.source_id,
                    source_name: t.source_name.clone(),
                    started_at: t.started_at,
                    connected: state.connected,
                    // The channel's own job's failure: one made smaller is a player's.
                    error: state.error.clone().or_else(|| state.hls_failed.get(&None).map(|(why, _)| why.clone())),
                    bytes_in: state.bytes_in,
                    kbps,
                    idle: watching.is_empty() && recordings == 0,
                    viewers: watching,
                    recordings,
                    plan: state.plan.clone(),
                    transcoding: state.transcoding,
                }
            })
            .collect();
        out.sort_by_key(|t| (t.source_id, t.started_at));
        out
    }
}

/// Ends a stream viewer when its response is dropped.
struct Leaves {
    tuners: Arc<Tuners>,
    session_id: String,
}

impl Drop for Leaves {
    fn drop(&mut self) {
        let gone = self.tuners.viewers.lock().remove(&self.session_id);
        if let Some(viewer) = gone {
            self.tuners.events.send(ServerEvent::LiveTunersChanged);
            self.tuners.events.send(ServerEvent::SessionsChanged { user_id: viewer.user_id });
        }
    }
}

/// `s{n}.ts`, the transcoder's live segments.
fn is_segment_name(name: &str) -> bool {
    name.strip_prefix('s')
        .and_then(|n| n.strip_suffix(".ts"))
        .is_some_and(|n| !n.is_empty() && n.len() <= 12 && n.bytes().all(|b| b.is_ascii_digit()))
}

/// A playlist whose segments' addresses say which job they come from
/// (`s12.ts?job=…`; the segment route reads the name alone). Every job
/// names its segments from `s0.ts`, and a browser keeps the ones it was
/// sent for a minute: without it, a player moved to a job of its own would
/// be given the other job's segments again from its cache.
fn tagged(playlist: &str, job: &str) -> String {
    let mut out = String::with_capacity(playlist.len() + 512);
    for line in playlist.lines() {
        out.push_str(line);
        if !line.is_empty() && !line.starts_with('#') {
            out.push_str("?job=");
            out.push_str(job);
        }
        out.push('\n');
    }
    out
}

/// Pulls the channel while the tuner lives, connecting again when it breaks.
async fn pull(tuner: Arc<Tuner>, http: reqwest::Client) {
    let mut failures = 0u32;
    let mut refused = false;
    let mut place = Place::default();
    while !tuner.stop.is_cancelled() {
        let before = tuner.state.lock().bytes_in;
        let was_at = place.next;
        let result = tokio::select! {
            result = pull_once(&tuner, &http, &mut place) => result,
            () = tuner.stop.cancelled() => break,
        };
        let got = tuner.state.lock().bytes_in - before;
        if got >= WORKED_BYTES || (got > 0 && place.next > was_at) {
            failures = 0;
        }
        failures += 1;
        let why = match result {
            Ok(()) => "the provider ended the stream".to_owned(),
            Err(why) => why,
        };
        refused = why.starts_with(REFUSED);
        // A device with no tuner free says so: trying again soon won't change it.
        let no_tuner = why.starts_with(NO_TUNER);
        tracing::info!(channel = tuner.channel_id, attempt = failures, "live channel's connection broke: {why}");
        {
            let mut state = tuner.state.lock();
            state.error = Some(why);
            state.connected = false;
            state.broke = state.bytes_in > 0;
        }
        if failures >= ATTEMPTS || no_tuner {
            refused |= no_tuner;
            break;
        }
        let wait = Duration::from_millis(500 * (1 << failures.min(4)));
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = tuner.stop.cancelled() => break,
        }
    }
    let gave_nothing = tuner.state.lock().bytes_in == 0;
    // Nothing ever came for it, and not for want of a connection: offline.
    // Not a tuner's channel: an antenna's signal comes and goes, and with
    // nothing trying its channels again (a try would take a tuner), it would
    // stay hidden for good.
    if gave_nothing && !refused && !tuner.device && !tuner.stop.is_cancelled() {
        let _ = tuner.played.send(Played { channel_id: tuner.channel_id, played: false });
    }
    tuner.state.lock().ended = true;
    tuner.feed.lock().tx = None;
}

/// One connection to the provider, until it ends: `Err` says how it failed.
/// `place` is how far the ones before got.
async fn pull_once(tuner: &Tuner, http: &reqwest::Client, place: &mut Place) -> Result<(), String> {
    let mut req = http.get(&tuner.url);
    if !tuner.user_agent.is_empty() {
        req = req.header(reqwest::header::USER_AGENT, &tuner.user_agent);
    }
    let mut resp = tokio::time::timeout(Duration::from_secs(15), req.send())
        .await
        .map_err(|_| "the provider didn't answer".to_owned())?
        .map_err(|e| super::describe(&e))?;
    let status = resp.status();
    if tuner.device && !status.is_success() {
        let header = resp.headers().get("x-hdhomerun-error").and_then(|v| v.to_str().ok());
        if let Some(why) = super::hdhomerun::no_tuner(header) {
            return Err(format!("{NO_TUNER}: {why}"));
        }
    }
    if !status.is_success() {
        return Err(match status.as_u16() {
            401 | 403 | 458 | 509 => {
                format!("{REFUSED} ({status}): the account's connections may be in use elsewhere, or it expired")
            }
            404 => "the provider doesn't have this channel now (404)".into(),
            _ => format!("the provider answered {status}"),
        });
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let url = resp.url().clone();
    // A tuner sends MPEG-TS: a playlist would send Pley on to addresses elsewhere.
    let playlist_path = url.path().to_ascii_lowercase().ends_with(".m3u8");
    if tuner.device && (content_type.contains("mpegurl") || content_type.contains("text") || playlist_path) {
        return Err("the HDHomeRun didn't send a video stream".to_owned());
    }
    if content_type.contains("mpegurl") || playlist_path {
        let text = read_text(resp).await?;
        return pull_hls(tuner, http, url, text, place, STALL).await;
    }
    let mut first = true;
    loop {
        match tokio::time::timeout(STALL, resp.chunk()).await {
            Ok(Ok(Some(chunk))) => {
                // An HLS playlist served as something else.
                if !tuner.device && std::mem::take(&mut first) && chunk.starts_with(b"#EXTM3U") {
                    let mut text = String::from_utf8_lossy(&chunk).into_owned();
                    text.push_str(&read_text(resp).await?);
                    return pull_hls(tuner, http, url, text, place, STALL).await;
                }
                tuner.push(chunk);
            }
            Ok(Ok(None)) => return Ok(()),
            Ok(Err(e)) => return Err(super::describe(&e)),
            Err(_) => return Err(format!("the provider sent nothing for {} s", STALL.as_secs())),
        }
    }
}

async fn read_text(mut resp: reqwest::Response) -> Result<String, String> {
    // Refused once past the limit, not after all of it has come.
    let read = async {
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| super::describe(&e))? {
            if bytes.len() + chunk.len() > 2 << 20 {
                return Err("the provider's playlist is too large".to_owned());
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    };
    let bytes = tokio::time::timeout(Duration::from_secs(10), read)
        .await
        .map_err(|_| "the provider's playlist didn't come".to_owned())??;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn get_text(tuner: &Tuner, http: &reqwest::Client, url: &url::Url, wait: Duration) -> Result<String, String> {
    let mut req = http.get(url.clone()).timeout(wait);
    if !tuner.user_agent.is_empty() {
        req = req.header(reqwest::header::USER_AGENT, &tuner.user_agent);
    }
    let resp = req.send().await.map_err(|e| super::describe(&e))?;
    if !resp.status().is_success() {
        return Err(format!("the provider answered {} for its playlist", resp.status()));
    }
    read_text(resp).await
}

/// How far a channel served as HLS was read, kept from one connection to
/// the next: what was handed on isn't again.
#[derive(Default)]
struct Place {
    /// The next segment to read.
    next: Option<u64>,
    /// The last one asked for didn't come. It is asked for once more, on the
    /// next connection; it and those after it are then passed over until one
    /// comes, as the provider may never have them.
    failed: bool,
    /// What reads them: the MPEG-TS it makes goes on where it was, or the
    /// packets' counters would tell a demuxer that some were lost.
    segments: Option<Segments>,
}

/// A channel the provider serves as HLS: its media playlist followed,
/// each new segment handed on as it comes. A variant whose audio is a
/// rendition of its own has that rendition's segments put in its own, read
/// alongside them.
///
/// One with nothing new for `stall` stands still, which breaks the
/// connection. It goes on from `place`, so a playlist that still has nothing
/// new brings nothing, and is given up on as any channel that sends nothing.
async fn pull_hls(
    tuner: &Tuner,
    http: &reqwest::Client,
    mut url: url::Url,
    mut text: String,
    place: &mut Place,
    stall: Duration,
) -> Result<(), String> {
    tuner.state.lock().hls = true;
    let mut sound = None;
    if let Some(variant) = best_variant(&text) {
        if let Some(uri) = variant.audio.and_then(|group| audio::rendition(&text, &group)) {
            sound = Some(audio::Rendition::new(url.join(&uri).map_err(|_| BAD_ADDRESS.to_owned())?));
        }
        url = url.join(&variant.uri).map_err(|_| BAD_ADDRESS.to_owned())?;
        let (got, ()) = tokio::join!(get_text(tuner, http, &url, PLAYLIST_WAIT), refresh(&mut sound, tuner, http));
        text = got?;
    }
    let mut playlist = media_playlist(&text)?;
    let remux = place.segments.take().map(|s| s.remux).unwrap_or_default();
    if place.next.is_some_and(|next| !playlist.goes_on_from(next)) {
        *place = Place::default();
    }
    let segments = place.segments.insert(Segments { remux, ..Segments::new(url.clone()) });
    let mut held = false;
    let mut last_new = Instant::now();
    loop {
        // Join a few segments behind the live edge, as players do.
        let first = place.next.unwrap_or_else(|| playlist.last_sequence().saturating_sub(2));
        let mut broke = None;
        for segment in playlist.segments.iter().filter(|s| s.sequence >= first) {
            place.next = Some(segment.sequence);
            let picture = audio::Picture::of(segment, &playlist);
            let read = hand_on(tuner, http, segments, (segment, picture), &mut sound, &mut held).await;
            let failed = std::mem::replace(&mut place.failed, read.is_err());
            broke = read.err();
            if broke.is_some() && !failed {
                break;
            }
            place.next = Some(segment.sequence.saturating_add(1));
            if broke.is_none() {
                last_new = Instant::now();
            } else if last_new.elapsed() >= stall {
                // The provider hangs: the others would take as long each.
                break;
            }
        }
        if let Some(why) = broke {
            return Err(why);
        }
        if playlist.ended {
            return Ok(());
        }
        if last_new.elapsed() >= playlist.stall(stall) {
            return Err(format!("the provider sent nothing new for {} s", last_new.elapsed().as_secs()));
        }
        let wait = Duration::from_secs_f64((playlist.target_duration / 2.0).clamp(1.0, 5.0));
        tokio::time::sleep(wait).await;
        let (got, ()) = tokio::join!(get_text(tuner, http, &url, PLAYLIST_WAIT), refresh(&mut sound, tuner, http));
        playlist = media_playlist(&got?)?;
    }
}

/// Hands on a segment and its place in the playlist, with the sound of the
/// rendition read alongside. `held`: the first was held for its sound.
async fn hand_on(
    tuner: &Tuner,
    http: &reqwest::Client,
    segments: &mut Segments,
    (segment, picture): (&Segment, audio::Picture<'_>),
    sound: &mut Option<audio::Rendition>,
    held: &mut bool,
) -> Result<(), String> {
    match sound.as_mut().filter(|r| r.wanted()) {
        Some(rendition) => {
            let video = segments.read(tuner, http, segment, SEGMENT_BYTES, SEGMENT_WAIT);
            // The audio has about the segment's length: the picture
            // waits for it no longer.
            let started = Instant::now();
            let round = started + Duration::from_secs_f64(segment.duration.clamp(2.0, 10.0));
            let (video, mut audio) = tokio::join!(video, rendition.take(tuner, http, picture, segment.duration, round));
            let video = video?;
            // The transcoder decides from the first moment whether
            // the channel has sound: the first segment waits a
            // little for its own, unless it has sound of its own.
            if !*held {
                *held = true;
                rendition.look(&video);
                let by = started + audio::FIRST_SOUND_WAIT;
                while audio.is_empty() && rendition.late(picture) && Instant::now() < by {
                    tokio::time::sleep(Duration::from_millis(500)).await;
                    rendition.refresh(tuner, http, by).await;
                    audio = rendition.take(tuner, http, picture, 0.0, by).await;
                }
            } else if audio.is_empty() && rendition.unlisted(picture) {
                // Its segment is often listed a moment after the picture's.
                rendition.refresh(tuner, http, round).await;
                audio = rendition.take(tuner, http, picture, 0.0, round).await;
            }
            push_whole(tuner, rendition.join(tuner.channel_id, &video, &audio));
        }
        None if segment.init.is_some() => {
            push_whole(tuner, segments.read(tuner, http, segment, SEGMENT_BYTES, SEGMENT_WAIT).await?);
        }
        None => {
            let url = segments.at(&segment.uri)?;
            let mut coming = get_segment(tuner, http, url, segment.range, SEGMENT_WAIT).await?;
            while let Some(chunk) = coming.chunk().await? {
                tuner.push(chunk);
            }
        }
    }
    Ok(())
}

/// Reads an audio rendition's playlist again, if there is one.
async fn refresh(sound: &mut Option<audio::Rendition>, tuner: &Tuner, http: &reqwest::Client) {
    if let Some(rendition) = sound {
        rendition.refresh(tuner, http, Instant::now() + audio::PLAYLIST_WAIT).await;
    }
}

/// Hands on a segment read whole, in pieces.
fn push_whole(tuner: &Tuner, data: Vec<u8>) {
    let data = Bytes::from(data);
    for at in (0..data.len()).step_by(PUSH_BYTES) {
        tuner.push(data.slice(at..data.len().min(at + PUSH_BYTES)));
    }
}

const BAD_ADDRESS: &str = "the provider's playlist names a bad address";
const BAD_RANGE: &str = "the provider's playlist names bytes that can't be";
const ENCRYPTED: &str = "the provider's stream is encrypted";

async fn get_segment(
    tuner: &Tuner,
    http: &reqwest::Client,
    url: url::Url,
    range: Option<Range>,
    wait: Duration,
) -> Result<Coming, String> {
    let mut req = http.get(url).timeout(wait);
    if !tuner.user_agent.is_empty() {
        req = req.header(reqwest::header::USER_AGENT, &tuner.user_agent);
    }
    if let Some(range) = range {
        req = req.header(reqwest::header::RANGE, format!("bytes={}-{}", range.start, range.start + range.length - 1));
    }
    let resp = req.send().await.map_err(|e| super::describe(&e))?;
    if !resp.status().is_success() {
        return Err(format!("the provider answered {} for a segment", resp.status()));
    }
    // A server that knows no ranges gives the file from its start.
    let whole = resp.status() != reqwest::StatusCode::PARTIAL_CONTENT;
    let skip = range.filter(|_| whole).map_or(0, |r| r.start);
    Ok(Coming { resp, skip, left: range.map_or(u64::MAX, |r| r.length) })
}

/// A segment as it comes: the bytes asked for, whatever else is sent.
struct Coming {
    resp: reqwest::Response,
    skip: u64,
    left: u64,
}

impl Coming {
    async fn chunk(&mut self) -> Result<Option<Bytes>, String> {
        while self.left > 0
            && let Some(mut chunk) = self.resp.chunk().await.map_err(|e| super::describe(&e))?
        {
            let skipped = self.skip.min(chunk.len() as u64);
            self.skip -= skipped;
            chunk = chunk.slice(skipped as usize..);
            chunk.truncate(self.left.min(chunk.len() as u64) as usize);
            self.left -= chunk.len() as u64;
            if !chunk.is_empty() {
                return Ok(Some(chunk));
            }
        }
        Ok(None)
    }

    /// All of it, no larger than `limit`.
    async fn whole(mut self, limit: usize) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        while let Some(chunk) = self.chunk().await? {
            if out.len() + chunk.len() > limit {
                return Err("the provider's segment is too large".into());
            }
            out.extend_from_slice(&chunk);
        }
        Ok(out)
    }
}

/// Why a segment wasn't read.
#[derive(Debug)]
enum Unread {
    /// It didn't come.
    Failed(String),
    /// It came, and can't be read.
    Broken(String),
    /// Nor can the others of its initialization section.
    Never(String),
}

impl From<String> for Unread {
    fn from(why: String) -> Self {
        Self::Failed(why)
    }
}

impl From<Unread> for String {
    fn from(unread: Unread) -> Self {
        match unread {
            Unread::Failed(why) | Unread::Broken(why) | Unread::Never(why) => why,
        }
    }
}

/// Reads a playlist's segments whole, fragmented MP4 as MPEG-TS.
struct Segments {
    /// The playlist's address.
    playlist: url::Url,
    /// The initialization section read last, and where it was.
    init: Option<(Arc<Init>, Kept)>,
    remux: fmp4::Remux,
    /// Sound left out was said in the log (once is enough).
    said_left_out: bool,
}

enum Kept {
    /// Read by the [`fmp4::Remux`].
    Fmp4,
    /// MPEG-TS's: the tables its segments come without.
    Ts(Vec<u8>),
    /// Of segments that can't be read, and why.
    Unreadable(String),
}

impl Segments {
    fn new(playlist: url::Url) -> Self {
        Self { playlist, init: None, remux: fmp4::Remux::default(), said_left_out: false }
    }

    fn at(&self, uri: &str) -> Result<url::Url, String> {
        self.playlist.join(uri).map_err(|_| BAD_ADDRESS.to_owned())
    }

    /// A segment, no larger than `limit` as it comes, within `wait`. Its
    /// initialization section is read beside it when it isn't the last's, or
    /// after a discontinuity: a provider that starts again may put another
    /// at the same address.
    async fn read(
        &mut self,
        tuner: &Tuner,
        http: &reqwest::Client,
        segment: &Segment,
        limit: usize,
        wait: Duration,
    ) -> Result<Vec<u8>, Unread> {
        let get = async |at, range, limit| get_segment(tuner, http, at, range, wait).await?.whole(limit).await;
        let data = get(self.at(&segment.uri)?, segment.range, limit);
        let Some(init) = &segment.init else { return Ok(data.await?) };
        let kept = self.init.take().filter(|(last, _)| last == init && !segment.discontinuity);
        let (data, kept) = match kept {
            Some((_, kept @ Kept::Unreadable(_))) => (Ok(Vec::new()), kept),
            Some((_, kept)) => (data.await, kept),
            None => {
                let (data, read) = tokio::join!(data, get(self.at(&init.uri)?, init.range, INIT_BYTES));
                (data, self.read_init(tuner, read?)?)
            }
        };
        let (_, kept) = self.init.insert((init.clone(), kept));
        let data = data?;
        match kept {
            Kept::Fmp4 => self.remux.segment(&data).map_err(Unread::Broken),
            Kept::Ts(tables) => Ok([tables, &data[..]].concat()),
            Kept::Unreadable(why) => Err(Unread::Never(why.clone())),
        }
    }

    fn read_init(&mut self, tuner: &Tuner, init: Vec<u8>) -> Result<Kept, Unread> {
        if ts::sync(&init) == Some(0) {
            return Ok(Kept::Ts(init));
        }
        match self.remux.init(&init) {
            Err(Unread::Never(why)) => return Ok(Kept::Unreadable(why)),
            read => read?,
        }
        if let Some(name) = self.remux.left_out()
            && !std::mem::replace(&mut self.said_left_out, true)
        {
            tracing::warn!(channel = tuner.channel_id, "a live channel's sound can't be played: it is {name}");
        }
        Ok(Kept::Fmp4)
    }
}

struct MediaPlaylist {
    target_duration: f64,
    segments: Vec<Segment>,
    ended: bool,
}

#[derive(Debug, Clone, PartialEq)]
struct Segment {
    sequence: u64,
    /// Its `#EXTINF`, in seconds.
    duration: f64,
    uri: String,
    range: Option<Range>,
    /// The initialization section it needs (`#EXT-X-MAP`).
    init: Option<Arc<Init>>,
    /// It doesn't go on from the one before (`#EXT-X-DISCONTINUITY`).
    discontinuity: bool,
}

/// Where an initialization section is.
#[derive(Debug, PartialEq)]
struct Init {
    uri: String,
    range: Option<Range>,
}

/// The bytes of a file a segment is.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Range {
    start: u64,
    length: u64,
}

impl Range {
    /// From a playlist's `<length>[@<start>]`; without a start, `after` what
    /// came before.
    fn read(text: &str, after: u64) -> Option<Self> {
        let (length, start) = match text.split_once('@') {
            Some((length, start)) => (length, start.trim().parse().ok()?),
            None => (text, after),
        };
        let length = length.trim().parse().ok().filter(|&n| n > 0)?;
        start.checked_add(length)?;
        Some(Self { start, length })
    }
}

impl MediaPlaylist {
    fn last_sequence(&self) -> u64 {
        self.segments.last().map_or(0, |s| s.sequence)
    }

    /// Whether a new connection goes on from segment `next`: the playlist
    /// has it, or will soon (a provider's servers may be a few segments
    /// apart). Other numbers are those of a stream started again.
    fn goes_on_from(&self, next: u64) -> bool {
        let soon = self.last_sequence().saturating_add(3);
        self.segments.first().is_none_or(|first| (first.sequence..=soon).contains(&next))
    }

    /// How long it may have nothing new, `least` or more: a live playlist
    /// has something within one and a half target durations (RFC 8216,
    /// 6.2.1), and is asked every half of one.
    fn stall(&self, least: Duration) -> Duration {
        least.max(Duration::from_secs_f64(self.target_duration * 2.0))
    }
}

struct Variant {
    uri: String,
    /// The audio group it names (`AUDIO="…"`).
    audio: Option<String>,
}

/// How the codecs begin that aren't handed on: they come in fragmented MP4,
/// and no MPEG-TS that players read carries them. Of pictures AV1, VP9 and
/// Dolby Vision without a picture for other players; of sound Opus, FLAC,
/// AC-4 and xHE-AAC.
const VIDEO_LEFT_OUT: [&str; 5] = ["av01", "vp09", "vp08", "dvh1", "dvhe"];
const AUDIO_LEFT_OUT: [&str; 4] = ["opus", "flac", "ac-4", "mp4a.40.42"];
/// How the codecs of sound begin.
const AUDIO: [&str; 7] = ["mp4a", "ac-3", "ec-3", "ac-4", "opus", "flac", "dts"];

/// How much of a variant in these codecs (`CODECS="…"`) is handed on: whether
/// its picture is, then its sound. One that doesn't say is taken to be.
fn carried(codecs: &str) -> (bool, bool) {
    let codecs = codecs.to_ascii_lowercase();
    let any = |of: &[&str]| codecs.split(',').any(|c| of.iter().any(|start| c.trim().starts_with(start)));
    let sound_only = !codecs.is_empty() && codecs.split(',').all(|c| AUDIO.iter().any(|a| c.trim().starts_with(a)));
    (!sound_only && !any(&VIDEO_LEFT_OUT), !any(&AUDIO_LEFT_OUT))
}

/// The variant with the most bits of a multivariant playlist, of those whose
/// picture and sound are handed on if there are any.
fn best_variant(text: &str) -> Option<Variant> {
    let mut best: Option<((bool, bool, u64), Variant)> = None;
    let mut lines = text.lines().map(str::trim);
    while let Some(line) = lines.next() {
        if let Some(attrs) = line.strip_prefix("#EXT-X-STREAM-INF:") {
            let bandwidth = audio::attribute(attrs, "BANDWIDTH").and_then(|b| b.parse().ok()).unwrap_or(0);
            let codecs = audio::attribute(attrs, "CODECS").unwrap_or_default();
            let (picture, sound) = carried(codecs);
            let rank = (picture, sound, bandwidth);
            if let Some(uri) = lines.by_ref().find(|l| !l.is_empty() && !l.starts_with('#'))
                && best.as_ref().is_none_or(|(b, _)| rank > *b)
            {
                let audio = audio::attribute(attrs, "AUDIO").map(str::to_owned);
                best = Some((rank, Variant { uri: uri.to_owned(), audio }));
            }
        }
    }
    best.map(|(_, variant)| variant)
}

fn media_playlist(text: &str) -> Result<MediaPlaylist, String> {
    let mut sequence = 0u64;
    let mut target_duration = 6.0;
    let (mut segments, mut listed) = (Vec::new(), 0u64);
    let mut ended = false;
    let mut duration = None;
    let (mut init, mut range, mut discontinuity) = (None, None, false);
    // Where the last segment that is part of a file ends in it.
    let mut end: Option<(&str, u64)> = None;
    for line in text.lines().map(str::trim) {
        if let Some(n) = line.strip_prefix("#EXT-X-MEDIA-SEQUENCE:") {
            sequence = n.parse().unwrap_or(0);
        } else if let Some(d) = line.strip_prefix("#EXT-X-TARGETDURATION:") {
            target_duration = seconds(d).unwrap_or(6.0);
        } else if let Some(attrs) = line.strip_prefix("#EXT-X-MAP:") {
            let uri = audio::attribute(attrs, "URI").ok_or(BAD_ADDRESS)?.to_owned();
            let range = match audio::attribute(attrs, "BYTERANGE") {
                Some(range) => Some(Range::read(range, 0).ok_or(BAD_RANGE)?),
                None => None,
            };
            init = Some(Arc::new(Init { uri, range }));
        } else if let Some(text) = line.strip_prefix("#EXT-X-BYTERANGE:") {
            range = Some(text);
        } else if line == "#EXT-X-DISCONTINUITY" {
            discontinuity = true;
        } else if let Some(key) = line.strip_prefix("#EXT-X-KEY:") {
            if !key.contains("METHOD=NONE") {
                return Err(ENCRYPTED.into());
            }
        } else if line.starts_with("#EXT-X-ENDLIST") {
            ended = true;
        } else if let Some(info) = line.strip_prefix("#EXTINF:") {
            duration = Some(info.split(',').next().and_then(seconds).unwrap_or(target_duration));
        } else if !line.is_empty()
            && !line.starts_with('#')
            && let Some(duration) = duration.take()
        {
            let after = end.filter(|&(uri, _)| uri == line).map_or(0, |(_, end)| end);
            let sequence = sequence.saturating_add(listed);
            listed += 1;
            let range = match range.take().map(|text| Range::read(text, after)) {
                // One of bytes that can't be is passed over.
                Some(None) => continue,
                range => range.flatten(),
            };
            end = range.map(|r| (line, r.start + r.length));
            segments.push(Segment {
                sequence,
                duration,
                uri: line.to_owned(),
                range,
                init: init.clone(),
                discontinuity: std::mem::take(&mut discontinuity),
            });
        }
    }
    if segments.is_empty() && !ended {
        return Err(NO_SEGMENTS.into());
    }
    Ok(MediaPlaylist { target_duration, segments, ended })
}

/// Why a media playlist isn't read, when it has no segments (a live one
/// may be so for a moment).
const NO_SEGMENTS: &str = "the provider's playlist has no segments";

/// A playlist's duration: a number of seconds above 0 and no more than ten
/// minutes. Others (NaN, infinite, 0, negative) aren't taken: what they
/// would pace would never end, or never start.
fn seconds(text: &str) -> Option<f64> {
    text.trim().parse::<f64>().ok().filter(|d| d.is_finite() && *d > 0.0 && *d <= 600.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_variant_is_the_one_with_most_bits() {
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=800000,RESOLUTION=640x360\nlow.m3u8\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=5000000,RESOLUTION=1920x1080\nhigh/index.m3u8\n";
        let best = best_variant(text).unwrap();
        assert_eq!((best.uri.as_str(), best.audio), ("high/index.m3u8", None));
        assert!(best_variant("#EXTM3U\n#EXTINF:2,\na.ts\n").is_none());
        // Its audio group, its codecs' commas notwithstanding.
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=8500800,CODECS=\"avc1.64002a,mp4a.40.2\",AUDIO=\"program_audio\"\n\
                    1080p.m3u8\n";
        assert_eq!(best_variant(text).unwrap().audio.as_deref(), Some("program_audio"));
        // One no player of MPEG-TS decodes gives way, unless there is no other.
        let text = "#EXTM3U\n#EXT-X-STREAM-INF:BANDWIDTH=900,CODECS=\"av01.0.08M.08,mp4a.40.2\"\nav1.m3u8\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=500,CODECS=\"hvc1.1.6.L93.B0,mp4a.40.2\"\nhevc.m3u8\n\
                    #EXT-X-STREAM-INF:BANDWIDTH=800,CODECS=\"mp4a.40.2, dvh1.05.06\"\ndv.m3u8\n";
        assert_eq!(best_variant(text).unwrap().uri, "hevc.m3u8");
        assert_eq!(best_variant(&text.replace("hvc1", "vp09")).unwrap().uri, "av1.m3u8");
        // So does one in sound that isn't handed on, but not to one of sound
        // alone.
        let variants = |all: &[(&str, &str)]| {
            let list = all.iter().map(|(codecs, uri)| {
                let bits = 9000 - 100 * uri.len();
                format!("#EXT-X-STREAM-INF:BANDWIDTH={bits},CODECS=\"{codecs}\"\n{uri}\n")
            });
            best_variant(&list.collect::<String>()).unwrap().uri
        };
        assert_eq!(variants(&[("avc1.640028,Opus", "a"), ("avc1.640028,mp4a.40.2", "bb"), ("mp4a.40.2", "ccc")]), "bb");
        assert_eq!(variants(&[("hvc1.1.6,fLaC", "aa"), ("mp4a.40.2", "b")]), "aa");
        assert_eq!(variants(&[("av01.0.08M", "a"), ("mp4a.40.2", "bb")]), "a");
        assert_eq!(variants(&[("mp4a.40.42", "a"), ("mp4a.40.2", "bb")]), "bb");
    }

    #[test]
    fn media_playlists_number_their_segments() {
        let text =
            "#EXTM3U\n#EXT-X-TARGETDURATION:4\n#EXT-X-MEDIA-SEQUENCE:100\n#EXTINF:4.0,\na.ts\n#EXTINF:3.5,\nb.ts\n";
        let p = media_playlist(text).unwrap();
        let segment = |sequence, duration, uri: &str| Segment {
            sequence,
            duration,
            uri: uri.to_owned(),
            range: None,
            init: None,
            discontinuity: false,
        };
        assert_eq!(p.segments, [segment(100, 4.0, "a.ts"), segment(101, 3.5, "b.ts")]);
        assert_eq!((p.target_duration, p.ended, p.last_sequence()), (4.0, false, 101));
        assert!(media_playlist("#EXTM3U\n#EXT-X-KEY:METHOD=AES-128,URI=\"k\"\n#EXTINF:4,\na.ts\n").is_err());
        // Durations that aren't a number of seconds above 0 are the target.
        let text = "#EXTM3U\n#EXT-X-TARGETDURATION:NaN\n#EXTINF:0,\na.ts\n#EXTINF:-3,\nb.ts\n#EXTINF:inf,\nc.ts\n";
        let p = media_playlist(text).unwrap();
        assert_eq!(p.target_duration, 6.0);
        assert!(p.segments.iter().all(|s| s.duration == 6.0));
        assert_eq!(media_playlist("#EXTM3U\n#EXT-X-TARGETDURATION:2\n").err().as_deref(), Some(NO_SEGMENTS));
    }

    #[test]
    fn media_playlists_name_initialization_sections_and_bytes() {
        let text = "#EXTM3U\n#EXT-X-DISCONTINUITY-SEQUENCE:4\n#EXT-X-MAP:URI=\"a.mp4\",BYTERANGE=\"700@20\"\n\
                    #EXTINF:4,\n#EXT-X-BYTERANGE:100@720\nb.mp4\n#EXT-X-BYTERANGE:50\n#EXTINF:4,\nb.mp4\n\
                    #EXT-X-DISCONTINUITY\n#EXT-X-MAP:URI=\"c.mp4\"\n#EXTINF:4,\n1.m4s\n\
                    #EXTINF:4,\n#EXT-X-BYTERANGE:9\n2.m4s\n";
        let segments = media_playlist(text).unwrap().segments;
        let range = |start, length| Some(Range { start, length });
        let (a, c) = (("a.mp4", range(20, 700)), ("c.mp4", None));
        let read: Vec<_> = segments
            .iter()
            .map(|s| (s.init.as_deref().map(|i| (i.uri.as_str(), i.range)), s.range, s.discontinuity))
            .collect();
        // Bytes without a start go on from the segment before, in its file.
        assert_eq!(
            read,
            [
                (Some(a), range(720, 100), false),
                (Some(a), range(820, 50), false),
                (Some(c), None, true),
                (Some(c), range(0, 9), false)
            ]
        );
        // A segment of bytes that can't be is passed over, and counted.
        for bad in ["0", "", "x", "5@", "5@x", "-1@0", "0@0", "2@18446744073709551615"] {
            let text = format!("#EXTM3U\n#EXTINF:4,\n#EXT-X-BYTERANGE:{bad}\na.ts\n#EXTINF:4,\nb.ts\n");
            let segments = media_playlist(&text).unwrap().segments;
            assert_eq!(segments.iter().map(|s| (s.sequence, s.range)).collect::<Vec<_>>(), [(1, None)], "{bad}");
            let text = format!("#EXTM3U\n#EXT-X-MAP:URI=\"a\",BYTERANGE=\"{bad}\"\n#EXTINF:4,\na\n");
            assert_eq!(media_playlist(&text).err().as_deref(), Some(BAD_RANGE), "{bad}");
        }
        assert_eq!(Range::read(" 100 @ 7 ", 0), range(7, 100));
        assert_eq!(media_playlist("#EXTM3U\n#EXT-X-MAP:X=1\n#EXTINF:4,\na\n").err().as_deref(), Some(BAD_ADDRESS));
        // Encrypted, whatever the segments are.
        let text = "#EXTM3U\n#EXT-X-MAP:URI=\"a\"\n#EXT-X-KEY:METHOD=SAMPLE-AES-CTR,URI=\"k\"\n#EXTINF:4,\n1.m4s\n";
        assert_eq!(media_playlist(text).err().as_deref(), Some(ENCRYPTED));
    }

    fn viewer(user_id: i64) -> Viewer {
        Viewer {
            id: "s".into(),
            user_id,
            username: format!("user{user_id}"),
            client_id: None,
            channel_id: 1,
            asked_id: 1,
            started_at: 0,
            last_seen: Instant::now(),
            kind: ViewerKind::Hls,
            media_key: None,
            app_grant: None,
            admin: false,
            controls: Controls::new(),
            device: None,
            device_id: "session-s".into(),
            device_kind: DeviceKind::Other,
            commands: CommandWindow::default(),
            volume: None,
            stopped: CancellationToken::new(),
            max_height: None,
            language: "en",
        }
    }

    #[test]
    fn a_viewer_asking_for_a_smaller_picture_gets_the_fewer_lines() {
        let set = |max_height| LiveSettings { max_height, ..Default::default() };
        assert_eq!(job_height(&set(None), None), None);
        assert_eq!(job_height(&set(Some(1440)), None), Some(1440));
        assert_eq!(job_height(&set(None), Some(SMALLER)), Some(1080));
        assert_eq!(job_height(&set(Some(1440)), Some(SMALLER)), Some(1080));
        assert_eq!(job_height(&set(Some(720)), Some(SMALLER)), Some(720));

        // What the channel's job makes, which a player may ask to be smaller.
        let uhd = LivePlan { height: Some(2160), video: "h264_nvenc".into(), ..Default::default() };
        assert_eq!(lines_made(&LivePlan { out_height: Some(2160), ..uhd.clone() }), Some(2160));
        assert_eq!(lines_made(&LivePlan { out_height: Some(720), ..uhd.clone() }), Some(720));
        assert_eq!(lines_made(&LivePlan { video: "copy".into(), ..uhd.clone() }), Some(2160));
        assert_eq!(lines_made(&LivePlan { height: None, video: "none".into(), ..uhd }), None);
    }

    #[test]
    fn who_took_a_connection_over_is_named_only_in_the_home() {
        // Sam (1) in the home with account 2; account 3 isn't.
        let home = InHome { name: "Sam".into(), accounts: HashSet::from([1, 2]) };
        // Their own other device.
        assert_eq!(taken_over_why(&viewer(1), 1, None, "News"), "Watching moved to News on another device.");
        // Both in the home, as it is at the take-over.
        assert_eq!(
            taken_over_why(&viewer(2), 1, Some(&home), "News"),
            "Sam is watching News now, on the connection this channel used."
        );
        // Either outside it: neither who nor what.
        let anonymous = "Someone else needed this channel's connection to watch another channel.";
        assert_eq!(taken_over_why(&viewer(3), 1, Some(&home), "News"), anonymous);
        assert_eq!(taken_over_why(&viewer(2), 1, None, "News"), anonymous);
    }

    #[test]
    fn a_stream_reader_is_its_device() {
        assert_eq!(device_of("android-1-stream"), "android-1");
        assert_eq!(device_of("android-1"), "android-1");
    }

    #[test]
    fn asking_to_watch_ends_what_the_device_watched_before() {
        let of = |client: &str, kind, channel_id, started_at| Viewer {
            client_id: Some(client.into()),
            kind,
            channel_id,
            started_at,
            ..viewer(1)
        };
        let (stream, hls) = (ViewerKind::Stream, ViewerKind::Hls);
        let ask = |client, kind| Asked { user_id: 1, client, kind, ids: &[1, 7], at: 100 };
        let reader = ask("tv-stream", stream);
        // A reader of this channel opened with this one stays (a TV's player
        // opens the stream twice), also on a copy of it; one opened long
        // before is one the device left.
        assert!(!reader.ends(&of("tv-stream", stream, 1, 100 - OPENED_TOGETHER)));
        assert!(!reader.ends(&of("tv-stream", stream, 7, 95)));
        assert!(reader.ends(&of("tv-stream", stream, 1, 100 - OPENED_TOGETHER - 1)));
        // Its reader of another channel ends however new; the watch session
        // it reads for doesn't, nor another device's, another account's, or
        // one that gave no id.
        assert!(reader.ends(&of("tv-stream", stream, 2, 100)));
        assert!(!reader.ends(&of("tv", hls, 1, 0)));
        assert!(!reader.ends(&of("phone-stream", stream, 2, 0)));
        assert!(!reader.ends(&Viewer { user_id: 2, ..of("tv-stream", stream, 2, 0) }));
        assert!(!reader.ends(&Viewer { client_id: None, ..of("tv-stream", stream, 2, 0) }));
        // A watch session asked again ends the one before and the device's
        // readers of other channels; its reader of this channel stays.
        let session = ask("tv", hls);
        assert!(session.ends(&of("tv", hls, 1, 100)));
        assert!(session.ends(&of("tv-stream", stream, 2, 100)));
        assert!(!session.ends(&of("tv-stream", stream, 1, 0)));
    }

    /// Tuners on a provider that answers nothing (a tuner made stays
    /// pulling, never ending), with what they send.
    async fn tuners() -> (Arc<Tuners>, tokio::sync::broadcast::Receiver<ServerEvent>, String) {
        let dir = crate::testing::tempdir();
        let transcoder = Transcoder::new(&crate::config::Config::for_data_dir(dir.path()));
        let events = EventBus::new();
        let heard = events.subscribe();
        let http = reqwest::Client::builder().build().unwrap();
        let (played, _) = mpsc::unbounded_channel();
        let tuners = Tuners::new(transcoder, events, http.clone(), http, played);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let mut held = Vec::new();
            while let Ok((socket, _)) = listener.accept().await {
                held.push(socket);
            }
        });
        (tuners, heard, url)
    }

    fn channel(id: i64, source_id: i64, url: &str) -> ChannelRow {
        ChannelRow {
            id,
            source_id,
            name: format!("Channel {id}"),
            number: None,
            group_name: String::new(),
            logo_url: String::new(),
            guide_id: String::new(),
            matched_guide_id: None,
            stream_url: url.to_owned(),
            user_agent: None,
            position: id,
            hidden: false,
            custom_name: None,
            custom_number: None,
            custom_guide_id: None,
            offline_since: None,
        }
    }

    fn tune(channel: &ChannelRow, max_connections: i64) -> Tune<'_> {
        Tune { channel, source_name: "Tuner".into(), max_connections, user_agent: String::new(), device: false }
    }

    fn account(id: i64, is_admin: bool) -> AuthUser {
        AuthUser {
            id,
            username: format!("user{id}"),
            is_admin,
            account_admin: is_admin,
            all_libraries: true,
            max_age: None,
            app: None,
            compatibility: None,
            shows_audiobooks: false,
        }
    }

    fn watch_as(admin: bool, take_over: Option<i64>) -> WatchAs {
        WatchAs {
            client_id: None,
            kind: ViewerKind::Hls,
            keyed: false,
            admin,
            take_over,
            home: None,
            controls: Controls::new(),
            device: None,
            device_id: None,
            device_kind: DeviceKind::Other,
            language: "en",
        }
    }

    fn recording(recording_id: i64, user_id: i64, admin: bool) -> RecordAs<'static> {
        RecordAs { recording_id, user_id, username: "owner", admin, after: None }
    }

    #[tokio::test]
    async fn a_held_tuner_is_never_reaped_nor_given_up_for_another_channel() {
        let (tuners, _, url) = tuners().await;
        let (one, two) = (channel(1, 1, &url), channel(2, 1, &url));
        let held = tuners.record(recording(10, 1, true), &[tune(&one, 1)]).await.unwrap();
        assert_eq!(held.channel_id, 1);
        assert_eq!(tuners.status().await[0].recordings, 1);
        // Long unwatched: kept while held.
        let long_ago = Instant::now() - LINGER * 2;
        tuners.tuners.lock()[&1].state.lock().idle_since = Some(long_ago);
        tuners.reap();
        assert_eq!(tuners.in_use().get(&1), Some(&1));
        // Another channel finds the one connection in use, by a recording.
        let refused = tuners.watch(&account(1, true), &[tune(&two, 1)], watch_as(true, Some(1))).await;
        assert!(matches!(refused, Err(AppError::Forbidden(_))), "a recording's connection isn't taken over");
        match tuners.watch(&account(1, true), &[tune(&two, 1)], watch_as(true, None)).await {
            Err(AppError::ConflictWith(_, details)) => {
                assert_eq!(details["connections"][0]["recording"], true);
                assert_eq!(details["connections"][0]["can_take_over"], false);
            }
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("watched on a held connection"),
        }
        // Let go: it goes in time, as any.
        tuners.unhold(1, 10);
        tuners.reap();
        tuners.tuners.lock()[&1].state.lock().idle_since = Some(long_ago);
        tuners.reap();
        assert!(tuners.in_use().is_empty());
    }

    #[tokio::test]
    async fn a_recording_takes_only_the_connections_its_owner_could() {
        let (tuners, mut heard, url) = tuners().await;
        let (one, two) = (channel(1, 1, &url), channel(2, 1, &url));
        // Account 2, not an administrator, watches channel 1 on a one-connection source.
        let french = WatchAs { language: "fr", ..watch_as(false, None) };
        tuners.watch(&account(2, false), &[tune(&one, 1)], french).await.unwrap();
        // Another's recording, not an administrator's, takes nothing.
        let refused = tuners.record(recording(10, 3, false), &[tune(&two, 1)]).await;
        assert!(matches!(refused, Err(AppError::ConflictWith(..))));
        // An administrator's does, and the viewer is told why, in their language.
        let held = tuners.record(recording(11, 1, true), &[tune(&two, 1)]).await.unwrap();
        assert_eq!(held.channel_id, 2);
        let told = loop {
            match heard.try_recv() {
                Ok(ServerEvent::LiveTakenOver { user_id, reason, message, .. }) => break (user_id, reason, message),
                Ok(_) => continue,
                Err(err) => panic!("the viewer wasn't told: {err}"),
            }
        };
        assert_eq!(
            told,
            (2, Some("recording"), "Un enregistrement avait besoin de la connexion de cette chaîne.".into())
        );
        // Never another recording's, an administrator's or not.
        let refused = tuners.record(recording(12, 1, true), &[tune(&one, 1)]).await;
        assert!(matches!(refused, Err(AppError::ConflictWith(..))));
        // A recording of the channel held joins its tuner.
        let joined = tuners.record(recording(13, 3, false), &[tune(&two, 1)]).await.unwrap();
        assert_eq!((joined.channel_id, joined.serial), (2, held.serial));
        assert_eq!(tuners.status().await[0].recordings, 2);
    }

    #[tokio::test]
    async fn a_recording_takes_its_owners_own_viewers_connection_or_a_copys() {
        let (tuners, _, url) = tuners().await;
        let (one, two, copy) = (channel(1, 1, &url), channel(2, 1, &url), channel(3, 2, &url));
        tuners.watch(&account(2, false), &[tune(&one, 1)], watch_as(false, None)).await.unwrap();
        // A copy on a source with a connection free comes first.
        let held = tuners.record(recording(10, 3, false), &[tune(&two, 1), tune(&copy, 1)]).await.unwrap();
        assert_eq!(held.channel_id, 3);
        // The viewer's own recording takes their connection.
        let held = tuners.record(recording(11, 2, false), &[tune(&two, 1)]).await.unwrap();
        assert_eq!(held.channel_id, 2);
        assert!(tuners.playing(2).is_empty());
    }

    /// A provider that counts the streams open at once, as strict ones do:
    /// its address, and the most it saw.
    async fn counting() -> (String, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicUsize>) {
        use std::sync::atomic::{AtomicUsize, Ordering::SeqCst};
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let (open, most, opened) =
            (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", listener.local_addr().unwrap());
        let (seen, count) = (most.clone(), opened.clone());
        tokio::spawn(async move {
            while let Ok((mut socket, _)) = listener.accept().await {
                let (open, most, opened) = (open.clone(), seen.clone(), count.clone());
                tokio::spawn(async move {
                    let mut asked = [0; 1024];
                    let _ = socket.read(&mut asked).await;
                    opened.fetch_add(1, SeqCst);
                    most.fetch_max(open.fetch_add(1, SeqCst) + 1, SeqCst);
                    let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: video/mp2t\r\n\r\n").await;
                    // Open until the other end closes it.
                    while socket.read(&mut asked).await.is_ok_and(|n| n > 0) {}
                    open.fetch_sub(1, SeqCst);
                });
            }
        });
        (url, most, opened)
    }

    #[tokio::test]
    async fn a_connection_taken_over_is_closed_before_the_next_opens() {
        use std::sync::atomic::Ordering::SeqCst;
        let (tuners, _, _) = tuners().await;
        let (url, most, opened) = counting().await;
        let until = async |n: usize| {
            tokio::time::timeout(Duration::from_secs(10), async {
                while opened.load(SeqCst) < n {
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .expect("the channel is pulled");
        };
        let (one, two, three) = (channel(1, 1, &url), channel(2, 1, &url), channel(3, 1, &url));
        tuners.watch(&account(2, false), &[tune(&one, 1)], watch_as(false, None)).await.unwrap();
        until(1).await;
        // An administrator's recording takes the viewer's, and once it's let
        // go, a viewer's channel takes the recording's.
        tuners.record(recording(10, 1, true), &[tune(&two, 1)]).await.unwrap();
        until(2).await;
        tuners.unhold(2, 10);
        tuners.watch(&account(2, false), &[tune(&three, 1)], watch_as(false, None)).await.unwrap();
        until(3).await;
        assert_eq!(most.load(SeqCst), 1, "never two streams on one connection");
        // One closed just now counts as open still: the provider may not have
        // heard. A moment later it doesn't.
        let just_now = CancellationToken::new();
        just_now.cancel();
        assert!(may_be_open(&just_now, Instant::now()));
        assert!(!may_be_open(&just_now, Instant::now() - CLOSED_HEARD * 2));
        assert!(may_be_open(&CancellationToken::new(), Instant::now() - CLOSED_HEARD * 2));
    }

    #[tokio::test]
    async fn stopping_a_held_channel_stops_its_recordings() {
        let (tuners, _, url) = tuners().await;
        let one = channel(1, 1, &url);
        let held = tuners.record(recording(10, 1, true), &[tune(&one, 1)]).await.unwrap();
        tuners.stop_channel(1).await;
        assert!(held.stopped.is_cancelled());
        assert!(!tuners.held(1));
        // Its source stopped, likewise.
        let held = tuners.record(recording(11, 1, true), &[tune(&one, 1)]).await.unwrap();
        tuners.stop_source(1).await;
        assert!(held.stopped.is_cancelled());
        // A rejoin of a tuner read before isn't given its backlog again.
        let first = tuners.record(recording(12, 1, true), &[tune(&one, 1)]).await.unwrap();
        tuners.tuners.lock()[&1].push(Bytes::from_static(&[0x47; 188]));
        let again = RecordAs { after: Some(first.serial), ..recording(12, 1, true) };
        assert!(tuners.record(again, &[tune(&one, 1)]).await.unwrap().backlog.is_empty());
    }

    #[test]
    fn segment_names_are_checked() {
        assert!(is_segment_name("s5.ts"));
        assert!(!is_segment_name("../s5.ts"));
        assert!(!is_segment_name("index.m3u8"));
    }

    #[test]
    fn a_playlist_names_the_job_its_segments_come_from() {
        let text = "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:1.000000,\ns41.ts\n\n#EXTINF:1.000000,\ns42.ts\n";
        assert_eq!(
            tagged(text, "j1"),
            "#EXTM3U\n#EXT-X-MEDIA-SEQUENCE:41\n#EXTINF:1.000000,\ns41.ts?job=j1\n\n#EXTINF:1.000000,\ns42.ts?job=j1\n"
        );
    }

    /// A live playlist of the segments numbered `shown`, 1 s each.
    fn playlist_of(shown: &std::ops::Range<u64>) -> String {
        let segments: String = shown.clone().map(|n| format!("#EXTINF:1,\n{n}.ts\n")).collect();
        format!("#EXTM3U\n#EXT-X-TARGETDURATION:1\n#EXT-X-MEDIA-SEQUENCE:{}\n{segments}", shown.start)
    }

    /// A provider's channel at `path` of `provider`, once it listens.
    async fn channel_of(provider: axum::Router, path: &str) -> (url::Url, Tuner) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url: url::Url = format!("http://{}{path}", listener.local_addr().unwrap()).parse().unwrap();
        tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
        let tuner = Tuner {
            serial: 1,
            channel_id: 1,
            channel_name: "News".into(),
            source_id: 1,
            source_name: "P".into(),
            url: url.to_string(),
            user_agent: String::new(),
            device: false,
            started_at: 0,
            feed: Mutex::new(Feed::new()),
            state: Mutex::default(),
            gaps: Arc::default(),
            stop: CancellationToken::new(),
            gone: CancellationToken::new(),
            hls: tokio::sync::Mutex::default(),
            played: mpsc::unbounded_channel().0,
        };
        (url, tuner)
    }

    #[tokio::test]
    async fn a_playlist_served_as_something_else_is_read_as_one_on_every_connection() {
        use axum::routing::get;

        let playlist = || async { playlist_of(&(0..2)) + "#EXT-X-ENDLIST\n" };
        let provider = axum::Router::new().route("/live", get(playlist)).route("/{segment}", get(|| async { "ts" }));
        let (_, tuner) = channel_of(provider, "/live").await;
        let mut handed_on = tuner.feed.lock().tx.as_ref().unwrap().subscribe();
        let (http, mut place) = (reqwest::Client::new(), Place::default());
        for expected in [vec!["ts", "ts"], vec![]] {
            assert_eq!(pull_once(&tuner, &http, &mut place).await, Ok(()));
            let got: Vec<Bytes> = std::iter::from_fn(|| handed_on.try_recv().ok()).collect();
            assert_eq!(got, expected);
        }
    }

    #[tokio::test]
    async fn a_channel_connected_to_again_and_again_goes_on_with_nothing_twice() {
        use axum::extract::Path;
        use axum::routing::get;

        // Each connection finds one more segment, and ends.
        const CONNECTIONS: u64 = ATTEMPTS as u64 + 2;
        let (asked, read) = (Arc::new(Mutex::new(0)), Arc::new(Mutex::new(Vec::new())));
        let (connection, segment) = (asked.clone(), read.clone());
        let playlist = move || async move {
            let mut asked = connection.lock();
            let first = std::cmp::min(*asked, CONNECTIONS - 1);
            *asked += 1;
            playlist_of(&(first..first + 3)) + "#EXT-X-ENDLIST\n"
        };
        let read_one = move |Path(name): Path<String>| async move {
            segment.lock().push(name);
            "ts"
        };
        let provider = axum::Router::new().route("/live.m3u8", get(playlist)).route("/{segment}", get(read_one));
        let (_, tuner) = channel_of(provider, "/live.m3u8").await;
        let tuner = Arc::new(tuner);
        let pulling = tokio::spawn(pull(tuner.clone(), reqwest::Client::new()));
        // One more, which finds nothing new.
        let enough = async {
            while *asked.lock() <= CONNECTIONS {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), enough).await.expect("it is given up on");
        let expected: Vec<String> = (0..CONNECTIONS + 2).map(|n| format!("{n}.ts")).collect();
        assert_eq!(*read.lock(), expected);
        tuner.stop.cancel();
        pulling.await.unwrap();
    }

    #[tokio::test]
    async fn a_provider_whose_segments_hang_isnt_waited_for_one_after_another() {
        use axum::extract::Path;
        use axum::routing::get;

        let asked = Arc::new(Mutex::new(Vec::new()));
        let segments = asked.clone();
        let hang = move |Path(name): Path<String>| async move {
            segments.lock().push(name);
            tokio::time::sleep(Duration::from_millis(300)).await;
            axum::http::StatusCode::GATEWAY_TIMEOUT
        };
        let provider = axum::Router::new().route("/{segment}", get(hang));
        let (url, tuner) = channel_of(provider, "/live.m3u8").await;
        let (http, mut place) = (reqwest::Client::new(), Place::default());
        for expected in [vec!["2.ts"], vec!["2.ts"], vec!["3.ts"]] {
            let text = playlist_of(&(0..5));
            let read = pull_hls(&tuner, &http, url.clone(), text, &mut place, Duration::from_millis(200)).await;
            assert!(read.is_err());
            assert_eq!(std::mem::take(&mut *asked.lock()), expected);
        }
    }

    #[test]
    fn a_connection_goes_on_from_the_segment_the_last_one_stopped_at() {
        let playlist = media_playlist(&playlist_of(&(100..103))).unwrap();
        let from: Vec<u64> = (95..110).filter(|&next| playlist.goes_on_from(next)).collect();
        assert_eq!(from, [100, 101, 102, 103, 104, 105], "not from long before it, nor from long after");
        let long = media_playlist(&playlist_of(&(100..700))).unwrap();
        assert!(long.goes_on_from(702) && !long.goes_on_from(703), "however long the playlist is");
        assert!(media_playlist("#EXTM3U\n#EXT-X-ENDLIST\n").unwrap().goes_on_from(7), "nothing says otherwise");
        // Long segments come further apart.
        assert_eq!(playlist.stall(STALL), STALL);
        assert_eq!(MediaPlaylist { target_duration: 10.0, ..playlist }.stall(STALL), Duration::from_secs(20));
    }

    #[tokio::test]
    async fn an_hls_playlist_that_stands_still_breaks_the_connection_and_isnt_replayed() {
        use axum::extract::{Path, State};
        use axum::routing::get;

        let shown = Arc::new(Mutex::new(0..0));
        let provider = axum::Router::new()
            .route(
                "/live.m3u8",
                get(|State(shown): State<Arc<Mutex<std::ops::Range<u64>>>>| async move { playlist_of(&shown.lock()) }),
            )
            .route(
                "/{segment}",
                get(|Path(segment): Path<String>| async move {
                    // One the provider never has.
                    if ["2.ts", "4.ts", "5.ts"].contains(&segment.as_str()) {
                        Err(axum::http::StatusCode::NOT_FOUND)
                    } else {
                        Ok(segment)
                    }
                }),
            )
            .with_state(shown.clone());
        let (url, tuner) = channel_of(provider, "/live.m3u8").await;
        let mut handed_on = tuner.feed.lock().tx.as_ref().unwrap().subscribe();
        let (http, mut place) = (reqwest::Client::new(), Place::default());
        // What each connection finds, what the playlist has from then on, and
        // the segments that come of it.
        const FROZEN: &str = "the provider sent nothing new for ";
        const MISSING: &str = "the provider answered 404";
        for (found, then, expected, broke) in [
            (10..13, 11..15, vec!["10.ts", "11.ts", "12.ts", "13.ts", "14.ts"], FROZEN),
            (11..15, 11..15, vec![], FROZEN),
            // The provider started the stream again.
            (0..2, 0..2, vec!["0.ts", "1.ts"], FROZEN),
            // A segment that doesn't come is asked for twice, then passed
            // over, with those after it that don't come either.
            (0..4, 0..4, vec![], MISSING),
            (0..4, 0..5, vec!["3.ts"], MISSING),
            (0..5, 0..5, vec![], MISSING),
            (1..7, 1..7, vec!["6.ts"], FROZEN),
        ] {
            *shown.lock() = then;
            let read = pull_hls(&tuner, &http, url.clone(), playlist_of(&found), &mut place, Duration::from_secs(1));
            let ended = tokio::time::timeout(Duration::from_secs(20), read).await.expect("it is read for ever");
            assert!(ended.as_ref().is_err_and(|why| why.starts_with(broke)), "{found:?}: {ended:?}");
            let got: Vec<Bytes> = std::iter::from_fn(|| handed_on.try_recv().ok()).collect();
            assert_eq!(got, expected, "{found:?}");
        }
    }

    /// A provider's files, each asked for by its name: what was asked for, in
    /// order. One with `ranges` gives the bytes asked for, else all.
    async fn files(files: Vec<(&'static str, Vec<u8>)>, ranges: bool) -> (url::Url, Tuner, Arc<Mutex<Vec<String>>>) {
        use axum::extract::Path;
        use axum::http::{HeaderMap, StatusCode};
        use axum::routing::get;

        let asked = Arc::new(Mutex::new(Vec::new()));
        let (files, log) = (Arc::new(HashMap::<_, _>::from_iter(files)), asked.clone());
        let give = move |Path(name): Path<String>, headers: HeaderMap| async move {
            log.lock().push(name.clone());
            let Some(file) = files.get(name.as_str()) else { return (StatusCode::NOT_FOUND, Vec::new()) };
            let range = headers.get("range").and_then(|r| r.to_str().ok()?.strip_prefix("bytes=")?.split_once('-'));
            match range.filter(|_| ranges) {
                Some((from, to)) => {
                    let (from, to) = (from.parse::<usize>().unwrap(), to.parse::<usize>().unwrap());
                    (StatusCode::PARTIAL_CONTENT, file[from..=to].to_vec())
                }
                None => (StatusCode::OK, file.clone()),
            }
        };
        let (url, tuner) = channel_of(axum::Router::new().route("/{file}", get(give)), "/live.m3u8").await;
        (url, tuner, asked)
    }

    /// All a channel hands on until its playlist ends, and what was asked for
    /// beside playlists.
    async fn handed_on(
        provider: (url::Url, Tuner, Arc<Mutex<Vec<String>>>),
    ) -> (Result<(), String>, Vec<u8>, Vec<String>) {
        let (_, tuner, asked) = provider;
        let mut coming = tuner.feed.lock().tx.as_ref().unwrap().subscribe();
        let ended = pull_once(&tuner, &reqwest::Client::new(), &mut Place::default()).await;
        let stream = std::iter::from_fn(|| coming.try_recv().ok()).collect::<Vec<Bytes>>().concat();
        let asked = asked.lock().iter().filter(|name| !name.ends_with(".m3u8")).cloned().collect();
        (ended, stream, asked)
    }

    /// A fragment at `second` of a picture (track 1) and its sound (track 2),
    /// those `has` names.
    fn m4s(second: u64, has: &[u32]) -> Vec<u8> {
        let frame = [0, 0, 0, 2, 0x65, 0];
        let picture: fmp4::tests::Of = (1, second * 1000, &[(1000, 0x0200_0000, 0, &frame)]);
        let sound: fmp4::tests::Of = (2, second * 48_000, &[(48_000, 0, 0, &[1, 2, 3])]);
        let of: Vec<_> = [picture, sound].into_iter().filter(|t| has.contains(&t.0)).collect();
        fmp4::tests::fragment(&of)
    }

    #[tokio::test]
    async fn fragmented_mp4_is_handed_on_as_mpeg_ts() {
        // Of four segments the last three are read: the second of one
        // initialization section, one of the same address after a
        // discontinuity, and two of another.
        let list = "#EXTM3U\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:1,\n0.m4s\n#EXTINF:1,\n1.m4s\n#EXT-X-DISCONTINUITY\n\
                    #EXTINF:1,\n2.m4s\n#EXT-X-MAP:URI=\"b.mp4\"\n#EXTINF:1,\n3.m4s\n#EXT-X-ENDLIST\n";
        let provider = files(
            vec![
                ("live.m3u8", list.into()),
                ("a.mp4", fmp4::tests::h264_aac()),
                ("b.mp4", fmp4::tests::h264_alone()),
                ("1.m4s", m4s(1, &[1, 2])),
                ("2.m4s", m4s(2, &[1, 2])),
                ("3.m4s", m4s(3, &[1])),
            ],
            true,
        );
        let (ended, stream, mut asked) = handed_on(provider.await).await;
        assert_eq!(ended, Ok(()));
        let (picture, sound) = (0x100, 0x101);
        assert_eq!(
            fmp4::tests::shown(&stream),
            [(picture, 90_000), (sound, 90_000), (picture, 180_000), (sound, 180_000), (picture, 270_000)]
        );
        asked.sort();
        assert_eq!(asked, ["1.m4s", "2.m4s", "3.m4s", "a.mp4", "a.mp4", "b.mp4"]);
    }

    #[tokio::test]
    async fn an_initialization_section_is_read_once_for_all_its_segments() {
        let list = "#EXTM3U\n#EXT-X-MAP:URI=\"all\",BYTERANGE=\"{a}@0\"\n#EXTINF:1,\n#EXT-X-BYTERANGE:{b}@{a}\nall\n\
                    #EXTINF:1,\n#EXT-X-BYTERANGE:{b}\nall\n#EXT-X-ENDLIST\n";
        let (init, segments) = (fmp4::tests::h264_aac(), [m4s(1, &[1, 2]), m4s(2, &[1, 2])]);
        let list = list.replace("{a}", &init.len().to_string()).replace("{b}", &segments[0].len().to_string());
        // A provider that knows no ranges gives the file whole.
        for ranges in [true, false] {
            let all = [&init[..], &segments[0], &segments[1]].concat();
            let provider = files(vec![("live.m3u8", list.clone().into_bytes()), ("all", all)], ranges);
            let (ended, stream, asked) = handed_on(provider.await).await;
            assert_eq!((ended, asked.len()), (Ok(()), 3));
            let times: Vec<_> = fmp4::tests::shown(&stream).iter().map(|s| s.1).collect();
            assert_eq!(times, [90_000, 90_000, 180_000, 180_000]);
        }
    }

    #[tokio::test]
    async fn sound_kept_apart_is_put_in_from_fragmented_mp4_and_mpeg_ts() {
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",URI=\"a.m3u8\"\n\
                      #EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nv.m3u8\n";
        let ts = |init: Vec<u8>, second, has: &[u32]| {
            let mut remux = fmp4::Remux::default();
            remux.init(&init).unwrap();
            remux.segment(&m4s(second, has)).unwrap()
        };
        let (picture, sound) = (fmp4::tests::h264_alone(), fmp4::tests::aac_alone());
        let mp4 = |name| {
            format!("#EXTM3U\n#EXT-X-MAP:URI=\"{name}\"\n#EXTINF:1,\n{name}1\n#EXTINF:1,\n{name}2\n#EXT-X-ENDLIST\n")
        };
        let plain = |name| mp4(name).replacen(&format!("#EXT-X-MAP:URI=\"{name}\"\n"), "", 1);
        for (picture_in_mp4, sound_in_mp4) in [(true, true), (true, false), (false, true)] {
            let mut all = vec![("live.m3u8", master.into()), ("v", picture.clone()), ("a", sound.clone())];
            all.extend(match picture_in_mp4 {
                true => [("v.m3u8", mp4("v").into()), ("v1", m4s(1, &[1])), ("v2", m4s(2, &[1]))],
                false => {
                    let made = |second| ts(picture.clone(), second, &[1]);
                    [("v.m3u8", plain("v").into()), ("v1", made(1)), ("v2", made(2))]
                }
            });
            all.extend(match sound_in_mp4 {
                true => [("a.m3u8", mp4("a").into()), ("a1", m4s(1, &[2])), ("a2", m4s(2, &[2]))],
                false => {
                    let made = |second| ts(sound.clone(), second, &[2]);
                    [("a.m3u8", plain("a").into()), ("a1", made(1)), ("a2", made(2))]
                }
            });
            let (ended, stream, _) = handed_on(files(all, true).await).await;
            assert_eq!(ended, Ok(()));
            let mut shown = fmp4::tests::shown(&stream);
            shown.sort();
            let expected = [(0x100, 90_000), (0x100, 180_000), (0x101, 90_000), (0x101, 180_000)];
            assert_eq!(shown, expected, "in MP4: the picture {picture_in_mp4}, the sound {sound_in_mp4}");
            // The clock is the picture's alone.
            assert_eq!(fmp4::tests::clocks(&stream), [0x100, 0x100]);
        }
    }

    #[tokio::test]
    async fn sound_that_cant_be_read_is_a_gap_as_long_as_it_is() {
        // A segment cut short, an initialization section that is a page, and
        // an advertisement in sound that isn't handed on.
        let master = "#EXTM3U\n#EXT-X-MEDIA:TYPE=AUDIO,GROUP-ID=\"a\",NAME=\"x\",URI=\"a.m3u8\"\n\
                      #EXT-X-STREAM-INF:BANDWIDTH=1,AUDIO=\"a\"\nv.m3u8\n";
        let opus = {
            let mut init = fmp4::tests::aac_alone();
            let at = init.windows(4).position(|w| w == b"mp4a").unwrap();
            init[at..at + 4].copy_from_slice(b"Opus");
            init
        };
        let whole = m4s(1, &[2]);
        for (init, first) in [("good", whole[..whole.len() - 1].to_vec()), ("page", whole.clone()), ("opus", whole)] {
            let list = |of: &str, first: &str| {
                let of = |n: u32, init: &str| format!("#EXT-X-MAP:URI=\"{init}\"\n#EXTINF:1,\n{of}{n}\n");
                let good = if first == "v" { "v" } else { "good" };
                "#EXTM3U\n".to_owned() + &of(1, first) + &of(2, good) + &of(3, good) + "#EXT-X-ENDLIST\n"
            };
            let all = vec![
                ("live.m3u8", master.into()),
                ("v.m3u8", list("v", "v").into()),
                ("a.m3u8", list("a", init).into()),
                ("v", fmp4::tests::h264_alone()),
                ("good", fmp4::tests::aac_alone()),
                ("page", b"<html>try again</html>".to_vec()),
                ("opus", opus.clone()),
                ("v1", m4s(1, &[1])),
                ("v2", m4s(2, &[1])),
                ("v3", m4s(3, &[1])),
                ("a1", first),
                ("a2", m4s(2, &[2])),
                ("a3", m4s(3, &[2])),
            ];
            let (ended, stream, asked) = handed_on(files(all, true).await).await;
            assert_eq!(ended, Ok(()));
            let mut shown = fmp4::tests::shown(&stream);
            shown.sort();
            let picture = [(0x100, 90_000), (0x100, 180_000), (0x100, 270_000)];
            assert_eq!(shown, [&picture[..], &[(0x101, 180_000), (0x101, 270_000)]].concat(), "{init}");
            assert_eq!(asked.iter().filter(|a| *a == "a1").count(), 1, "{init}");
        }
    }

    #[tokio::test]
    async fn a_segment_that_cant_be_read_is_said_and_then_passed_over() {
        let list = "#EXTM3U\n#EXT-X-MAP:URI=\"a.mp4\"\n#EXTINF:1,\n0.m4s\n#EXTINF:1,\n1.m4s\n#EXTINF:1,\n2.m4s\n\
                    #EXT-X-ENDLIST\n";
        let give = |init| {
            let whole = m4s(1, &[1, 2]);
            let cut = whole[..whole.len() - 1].to_vec();
            let segments = [("0.m4s", whole.clone()), ("1.m4s", cut), ("2.m4s", whole)];
            files([("live.m3u8", list.into()), ("a.mp4", init)].into_iter().chain(segments).collect(), true)
        };
        let (_, tuner, _) = give(fmp4::tests::h264_aac()).await;
        let mut coming = tuner.feed.lock().tx.as_ref().unwrap().subscribe();
        let (http, mut place) = (reqwest::Client::new(), Place::default());
        assert!(pull_once(&tuner, &http, &mut place).await.unwrap_err().contains("broken"));
        let before = coming.try_recv().unwrap();
        assert!(coming.try_recv().is_err());
        // The next connection's stream goes on from the last one's.
        assert_eq!(pull_once(&tuner, &http, &mut place).await, Ok(()));
        let stream = [before, coming.try_recv().unwrap()].concat();
        assert_eq!(fmp4::tests::shown(&stream).len(), 4);
        let pictures = stream.as_chunks::<{ ts::PACKET }>().0.iter().filter(|p| p[1] & 0x1f == 1 && p[2] == 0);
        assert_eq!(pictures.map(|p| p[3] & 0x0f).collect::<Vec<_>>(), [0, 1]);
        // Encrypted without its playlist saying so.
        let mut init = fmp4::tests::h264_aac();
        let at = init.windows(4).position(|w| w == b"avc1").unwrap();
        init[at..at + 4].copy_from_slice(b"encv");
        let (ended, stream, _) = handed_on(give(init).await).await;
        assert_eq!((ended, stream.len()), (Err(ENCRYPTED.to_owned()), 0));
    }
}

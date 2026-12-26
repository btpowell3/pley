//! Live TV: channels from M3U playlists, Xtream Codes accounts and
//! HDHomeRun tuners, their guide from XMLTV, watched through this server.
//!
//! The server holds the connections to the provider ([`tuner`]): a channel
//! is pulled once however many watch it, and a source plays no more channels
//! at once than its provider allows (`max_connections`). Players get the
//! channel from the transcoder as live HLS (H.264 and AAC), or as the
//! provider's MPEG-TS untouched (`stream.ts`, for players that read it).
//! Logos and program pictures come through the server too: the web app
//! loads nothing from elsewhere.

pub mod folder;
pub mod hdhomerun;
pub mod m3u;
pub mod paths;
pub mod plan;
pub mod recordings;
mod timeline;
pub mod tuner;
pub mod xmltv;
pub mod xtream;

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use parking_lot::{Mutex, RwLock};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio_util::sync::CancellationToken;

use crate::auth::AuthUser;
use crate::db::Db;
use crate::error::AppError;
use crate::events::{EventBus, ServerEvent};
use crate::transcoder::Transcoder;
use crate::util::now;

use tuner::Played;
pub use tuner::Tuners;

/// The settings table's key for [`LiveSettings`].
const SETTINGS_KEY: &str = "live_tv";
/// A playlist larger than this isn't read (they run to tens of MB with films).
const MAX_PLAYLIST_BYTES: usize = 200 << 20;
/// A guide larger than this isn't read (gzipped ones are counted as they come).
const MAX_GUIDE_BYTES: u64 = 3 << 30;
/// How many guides a source's channels are given by address are read, at
/// most. They're read one after another while every source's reads wait,
/// and hundreds of channels can each have one (epg.pw's are a channel each).
const MAX_OWN_GUIDES: usize = 500;
/// How many failures a source's guide error names before it counts the rest.
const GUIDE_ERRORS_SHOWN: usize = 5;
const MAX_PICTURE_BYTES: usize = 4 << 20;
/// A logo larger than this isn't taken (most are a few KB; a few are photos).
const MAX_LOGO_BYTES: usize = 1 << 20;
/// Logos are kept no larger than this either way: the apps show them small.
const LOGO_SIDE: u32 = 400;
/// A picture is downloaded again once it's this old, when next asked for (a
/// provider changes its logos); one nobody asked for in [`PICTURE_DROP`] is
/// deleted, and the oldest go first once all of them take [`PICTURES_MAX_BYTES`].
const PICTURE_FRESH: Duration = Duration::from_secs(7 * 86_400);
const PICTURE_DROP: Duration = Duration::from_secs(30 * 86_400);
const PICTURES_MAX_BYTES: u64 = 256 << 20;
/// How often the pictures kept are looked over.
const PICTURES_PRUNED_EVERY: Duration = Duration::from_secs(3600);
/// A channel its source stopped listing is forgotten after this long.
const MISSING_KEPT: i64 = 14 * 86_400;
/// Programs kept behind now (the guide shows the past few hours).
const GUIDE_BEHIND: i64 = 6 * 3600;
/// After a failed refresh, the next try waits this long.
const RETRY_AFTER: Duration = Duration::from_secs(30 * 60);
/// A picture that failed to download isn't asked for again for this long.
const PICTURE_RETRY: Duration = Duration::from_secs(3600);
/// Rows inserted per write transaction (the database has one writer).
const BATCH: usize = 2000;
/// The most channels a page of them has.
const MAX_PAGE: usize = 500;
/// How many channels "Recently watched" keeps.
const RECENT: i64 = 24;
/// An offline channel is tried again this long after it last was.
const RECHECK_AFTER: i64 = 6 * 3600;
/// Offline channels tried per source each minute, while it has nothing to pull.
const RECHECKS: i64 = 10;
/// Bytes a channel tried again must send to count as playing.
const PLAYS_BYTES: usize = 188 * 64;
/// Logos fetched from providers each minute ahead of anyone looking, and
/// how many at once: a lineup's logos are on this server within the hour,
/// and a page of channels shows its logos at once.
const LOGOS_AHEAD: usize = 600;
const LOGOS_AT_ONCE: usize = 8;

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    /// Everyone with an account (see [`LiveSettings::age_limited`]).
    #[default]
    Everyone,
    /// The household: accounts in Home (not friends given access).
    Home,
    /// Administrators only.
    Admins,
}

/// Who sees the recordings others asked for (administrators see them all;
/// profiles with an age limit only their own).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SeenBy {
    /// Only those who asked for them.
    Owners,
    /// The household: accounts in Home see one another's.
    #[default]
    Home,
    /// Everyone who watches Live TV.
    Everyone,
}

/// Live TV's settings (administrators', in Settings → Live TV).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LiveSettings {
    pub access: Access,
    /// Profiles with an age limit see Live TV too (channels have no ratings
    /// to hold them to it).
    pub age_limited: bool,
    /// Interlaced channels are made progressive (transcoded) rather than
    /// sent as they are, which players show combed.
    pub deinterlace: bool,
    /// The most lines a transcoded channel has; `None`: as many as it has.
    pub max_height: Option<u32>,
    /// How far back a channel can be paused and rewound, in minutes.
    pub timeshift_minutes: u32,
    /// Channels and guides are read again this often, in hours.
    pub refresh_hours: u32,
    /// Days of guide kept ahead.
    pub guide_days: u32,
    /// Channels that didn't play, and a provider's divider rows ("##### UK
    /// #####"), are left out of the lists.
    pub hide_offline: bool,
    /// People who watch Live TV whatever `access` says, and people who
    /// don't (administrators always do).
    pub allowed_users: Vec<i64>,
    pub denied_users: Vec<i64>,
    /// Recording Live TV is on: a feature in beta, off until an
    /// administrator turns it on.
    pub recording_enabled: bool,
    /// Who may record, of those who may watch (administrators always do).
    pub recording: Access,
    /// Who sees the recordings others asked for.
    pub recordings_seen_by: SeenBy,
    /// The folder recordings go in (an absolute path, in no library's
    /// folder). `None`: Pley's own, `recordings` in its data folder.
    pub recordings_folder: Option<String>,
    /// Seconds recorded before a program starts and after it ends, unless
    /// whoever records it says otherwise.
    pub recordings_padding_before: i64,
    pub recordings_padding_after: i64,
    /// What a recording leaves free on its disk worked out from the disk:
    /// [`AUTO_FREE_SHARE`] of it, within [`AUTO_FREE_LEAST`] and
    /// [`AUTO_FREE_MOST`]. Otherwise `recordings_min_free_gb`.
    pub recordings_min_free_auto: bool,
    /// A recording doesn't start, and stops, with less free on its disk, in
    /// GB, unless that is worked out from the disk.
    pub recordings_min_free_gb: u32,
    /// The most space all recordings take, in GB; 0: as much as the disks
    /// have, leaving what they keep free (Automatic).
    pub recordings_max_gb: u32,
    /// Recordings are deleted this many days after they end; 0: kept.
    pub recordings_keep_days: u32,
    /// The oldest recordings are deleted when a recording needs their room.
    pub recordings_make_room: bool,
}

/// The share of its disk a recording leaves free when that is automatic.
pub const AUTO_FREE_SHARE: u64 = 20; // 1/20th: 5 %
/// The least and the most an automatic free space is, in bytes.
pub const AUTO_FREE_LEAST: u64 = 10 << 30;
pub const AUTO_FREE_MOST: u64 = 100 << 30;

impl LiveSettings {
    /// The bytes a recording leaves free on a disk of `total` bytes (none:
    /// its size unknown).
    pub fn min_free_bytes(&self, total: Option<u64>) -> u64 {
        if self.recordings_min_free_auto {
            total.map_or(AUTO_FREE_LEAST, |total| (total / AUTO_FREE_SHARE).clamp(AUTO_FREE_LEAST, AUTO_FREE_MOST))
        } else {
            u64::from(self.recordings_min_free_gb) << 30
        }
    }

    /// Settings stored before free space could be automatic: automatic when
    /// they kept the default, as chosen otherwise.
    fn from_stored(json: &str) -> Option<Self> {
        let mut settings: Self = serde_json::from_str(json).ok()?;
        let has_auto = serde_json::from_str::<serde_json::Value>(json)
            .ok()
            .is_some_and(|v| v.get("recordings_min_free_auto").is_some());
        if !has_auto {
            settings.recordings_min_free_auto = settings.recordings_min_free_gb == 10;
        }
        Some(settings)
    }
}

impl Default for LiveSettings {
    fn default() -> Self {
        Self {
            access: Access::Everyone,
            age_limited: false,
            deinterlace: true,
            max_height: None,
            timeshift_minutes: 5,
            refresh_hours: 24,
            guide_days: 7,
            hide_offline: true,
            allowed_users: Vec::new(),
            denied_users: Vec::new(),
            recording_enabled: false,
            recording: Access::Admins,
            recordings_seen_by: SeenBy::Home,
            recordings_folder: None,
            recordings_padding_before: recordings::PADDING_BEFORE,
            recordings_padding_after: recordings::PADDING_AFTER,
            recordings_min_free_auto: true,
            recordings_min_free_gb: 10,
            recordings_max_gb: 0,
            recordings_keep_days: 0,
            recordings_make_room: false,
        }
    }
}

impl LiveSettings {
    fn check(&self) -> Result<(), AppError> {
        if !(1..=60).contains(&self.timeshift_minutes) {
            return Err(AppError::bad_request("timeshift_minutes must be between 1 and 60"));
        }
        if !(1..=168).contains(&self.refresh_hours) {
            return Err(AppError::bad_request("refresh_hours must be between 1 and 168"));
        }
        if !(1..=14).contains(&self.guide_days) {
            return Err(AppError::bad_request("guide_days must be between 1 and 14"));
        }
        if self.max_height.is_some_and(|h| !(240..=2160).contains(&h)) {
            return Err(AppError::bad_request("max_height must be between 240 and 2160"));
        }
        if self.recordings_min_free_gb > 100_000 {
            return Err(AppError::bad_request("recordings_min_free_gb must be between 0 and 100,000"));
        }
        if self.recordings_max_gb > 1_000_000 {
            return Err(AppError::bad_request("recordings_max_gb must be between 0 and 1,000,000"));
        }
        if self.recordings_keep_days > 3650 {
            return Err(AppError::bad_request("recordings_keep_days must be between 0 and 3,650"));
        }
        for padding in [self.recordings_padding_before, self.recordings_padding_after] {
            if !(0..=recordings::MAX_PADDING).contains(&padding) {
                return Err(AppError::bad_request("recordings' padding must be between 0 and 3,600 seconds"));
            }
        }
        if let Some(folder) = &self.recordings_folder
            && (folder.len() > 1024 || !std::path::Path::new(folder).is_absolute())
        {
            return Err(AppError::bad_request("recordings_folder must be an absolute path"));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum SourceKind {
    M3u,
    Xtream,
    /// An HDHomeRun tuner on the network ([`hdhomerun`]).
    Hdhomerun,
}

impl SourceKind {
    fn as_str(self) -> &'static str {
        match self {
            SourceKind::M3u => "m3u",
            SourceKind::Xtream => "xtream",
            SourceKind::Hdhomerun => "hdhomerun",
        }
    }
}

/// A source as administrators see it (never its password).
#[derive(Debug, Clone, Serialize)]
pub struct Source {
    pub id: i64,
    /// Its short id, which channel addresses name it by.
    pub uid: String,
    pub name: String,
    pub kind: SourceKind,
    pub url: String,
    pub username: String,
    pub password_set: bool,
    pub guide_url: String,
    pub user_agent: String,
    pub max_connections: i64,
    pub enabled: bool,
    /// Its groups listed A to Z, not in the provider's order.
    pub sort_groups: bool,
    /// Its channels play on another source with it too, which has the same
    /// channel, when its connections are all in use ([`LiveTv::twins`]).
    pub failover: bool,
    pub created_at: i64,
    pub channels_at: Option<i64>,
    pub channels_error: Option<String>,
    pub guide_at: Option<i64>,
    pub guide_error: Option<String>,
    pub account: Option<xtream::Account>,
    /// What an HDHomeRun says it is.
    pub device: Option<hdhomerun::Device>,
    /// Channels it lists now, and of those hidden.
    pub channel_count: i64,
    pub hidden_count: i64,
    /// Channels with a guide.
    pub guided_count: i64,
    /// Connections in use now.
    pub connections_in_use: usize,
    /// Being read now.
    pub refreshing: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SourceInput {
    pub name: String,
    pub kind: SourceKind,
    pub url: String,
    #[serde(default)]
    pub username: String,
    /// `None` keeps the one saved.
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub guide_url: String,
    #[serde(default)]
    pub user_agent: String,
    #[serde(default = "one")]
    pub max_connections: i64,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub sort_groups: bool,
    #[serde(default)]
    pub failover: bool,
}

fn one() -> i64 {
    1
}

fn yes() -> bool {
    true
}

/// What a test of a source's details found.
#[derive(Debug, Clone, Serialize)]
pub struct SourceTest {
    pub channels: usize,
    pub groups: usize,
    pub guide_url: Option<String>,
    pub account: Option<xtream::Account>,
    pub device: Option<hdhomerun::Device>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct SourceRow {
    id: i64,
    uid: String,
    name: String,
    kind: String,
    url: String,
    username: String,
    password: String,
    guide_url: String,
    user_agent: String,
    max_connections: i64,
    enabled: bool,
    sort_groups: bool,
    failover: bool,
    created_at: i64,
    channels_at: Option<i64>,
    channels_error: Option<String>,
    guide_at: Option<i64>,
    guide_error: Option<String>,
    account: Option<String>,
    guide_next: Option<i64>,
}

impl SourceRow {
    fn kind(&self) -> SourceKind {
        match self.kind.as_str() {
            "xtream" => SourceKind::Xtream,
            "hdhomerun" => SourceKind::Hdhomerun,
            _ => SourceKind::M3u,
        }
    }

    /// The guide read for it: its own, an Xtream account's, or an
    /// HDHomeRun's from SiliconDust ([`hdhomerun::GUIDE`], which is read
    /// with the device's key of the moment).
    fn effective_guide_url(&self) -> Option<String> {
        if !self.guide_url.trim().is_empty() {
            return Some(self.guide_url.trim().to_owned());
        }
        match self.kind() {
            SourceKind::Xtream => Some(xtream::guide_url(&xtream::base(&self.url), &self.username, &self.password)),
            SourceKind::Hdhomerun => Some(hdhomerun::GUIDE.to_owned()),
            SourceKind::M3u => None,
        }
    }

    /// Whether its guide is SiliconDust's, which is read once a day at a
    /// time of its own ([`hdhomerun::next_guide_in`]).
    fn silicondust_guide(&self) -> bool {
        self.kind() == SourceKind::Hdhomerun && self.guide_url.trim().is_empty()
    }

    /// What an HDHomeRun said it is, kept in `account`.
    fn device(&self) -> Option<hdhomerun::Device> {
        if self.kind() != SourceKind::Hdhomerun {
            return None;
        }
        self.account.as_deref().and_then(|a| serde_json::from_str(a).ok())
    }
}

/// A program, as apps get it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Program {
    pub channel_id: i64,
    pub start: i64,
    pub stop: i64,
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    pub categories: Vec<String>,
    /// `/api/live/channels/{id}/programs/{start}/image`, when it has one.
    pub image: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    pub is_new: bool,
    pub is_live: bool,
    pub rating: Option<String>,
    /// The asker's recording of it: `scheduled`, `recording`, `waiting` (under
    /// way, but with no connection yet) or `conflict`.
    pub recording: Option<&'static str>,
    /// One of the asker's series records it.
    pub series_rule: bool,
}

/// A channel, as apps get it.
#[derive(Debug, Clone, Serialize)]
pub struct Channel {
    pub id: i64,
    pub source_id: i64,
    /// Its source's short id: `/live/{source_uid}/{id}`.
    pub source_uid: String,
    pub name: String,
    pub number: Option<String>,
    pub group: String,
    /// `/api/live/channels/{id}/logo`, when it has one.
    pub logo: Option<String>,
    pub favorite: bool,
    /// Whether the guide has programs for it.
    pub has_guide: bool,
    pub now: Option<Program>,
    pub next: Option<Program>,
}

/// A channel as administrators see it: as the source has it and as set.
#[derive(Debug, Clone, Serialize)]
pub struct AdminChannel {
    pub id: i64,
    pub source_id: i64,
    pub name: String,
    pub number: Option<String>,
    pub group: String,
    pub logo: Option<String>,
    pub guide_id: String,
    pub hidden: bool,
    pub source_name: String,
    pub source_number: Option<String>,
    pub source_guide_id: String,
    /// The guide's channel of its name, found when it names none.
    pub matched_guide_id: Option<String>,
    pub custom_name: Option<String>,
    pub custom_number: Option<String>,
    pub custom_guide_id: Option<String>,
    pub has_guide: bool,
    /// It didn't play when last tried (since then), or it is a divider row.
    pub offline: bool,
    pub offline_since: Option<i64>,
}

#[derive(Debug, Clone, Deserialize, Default)]
pub struct ChannelPatch {
    #[serde(default)]
    pub hidden: Option<bool>,
    /// `""` clears it (back to the source's).
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub number: Option<String>,
    #[serde(default)]
    pub guide_id: Option<String>,
}

/// The guide for a span of time.
#[derive(Debug, Clone, Serialize)]
pub struct Guide {
    pub from: i64,
    pub to: i64,
    /// Programs by channel id.
    pub programs: HashMap<i64, Vec<Program>>,
}

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct ChannelRow {
    pub id: i64,
    pub source_id: i64,
    name: String,
    number: Option<String>,
    group_name: String,
    logo_url: String,
    guide_id: String,
    matched_guide_id: Option<String>,
    pub stream_url: String,
    user_agent: Option<String>,
    position: i64,
    hidden: bool,
    custom_name: Option<String>,
    custom_number: Option<String>,
    custom_guide_id: Option<String>,
    offline_since: Option<i64>,
}

impl ChannelRow {
    pub fn display_name(&self) -> &str {
        self.custom_name.as_deref().filter(|n| !n.is_empty()).unwrap_or(&self.name)
    }

    /// It didn't play when last tried, or it is a provider's divider row.
    fn offline(&self) -> bool {
        self.offline_since.is_some() || is_divider(self.display_name())
    }

    fn display_number(&self) -> Option<String> {
        self.custom_number.clone().filter(|n| !n.is_empty()).or_else(|| self.number.clone())
    }

    /// The guide's channel it takes its programs from: the one set for it,
    /// else the match found when the guide lacks the source's id, else the
    /// source's id.
    fn guide_key(&self) -> Option<&str> {
        [self.custom_guide_id.as_deref(), self.matched_guide_id.as_deref(), Some(self.guide_id.as_str())]
            .into_iter()
            .flatten()
            .find(|id| !id.is_empty())
    }
}

const CHANNEL_COLUMNS: &str = "c.id, c.source_id, c.name, c.number, c.group_name, c.logo_url, c.guide_id, \
     c.matched_guide_id, c.stream_url, c.user_agent, c.position, c.hidden, c.custom_name, c.custom_number, \
     c.custom_guide_id, c.offline_since";

#[derive(Debug, Clone, sqlx::FromRow)]
struct ProgramRow {
    source_id: i64,
    guide_id: String,
    start: i64,
    stop: i64,
    title: String,
    subtitle: Option<String>,
    description: Option<String>,
    categories: Option<String>,
    image: Option<String>,
    season: Option<i64>,
    episode: Option<i64>,
    is_new: bool,
    is_live: bool,
    rating: Option<String>,
}

impl ProgramRow {
    fn for_channel(&self, channel_id: i64) -> Program {
        Program {
            channel_id,
            start: self.start,
            stop: self.stop,
            title: self.title.clone(),
            subtitle: self.subtitle.clone(),
            description: self.description.clone(),
            categories: self.categories.as_deref().and_then(|c| serde_json::from_str(c).ok()).unwrap_or_default(),
            image: self
                .image
                .as_ref()
                .map(|_| format!("/api/live/channels/{channel_id}/programs/{}/image", self.start)),
            season: self.season,
            episode: self.episode,
            is_new: self.is_new,
            is_live: self.is_live,
            rating: self.rating.clone(),
            recording: None,
            series_rule: false,
        }
    }
}

/// Who asks for a source to be read, which says what happens while it is
/// being read already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Asker {
    /// Reads that fall due: looked at again in a minute.
    Schedule,
    /// An administrator (a source added or changed, Refresh): read once more
    /// after the read under way, channels and guide.
    Admin,
    /// Channels given a guide channel or a name: the guide read once more,
    /// unless the read under way hadn't chosen its channels yet. Not counted
    /// as a try, which would put off reads that fall due.
    ChannelsSet,
}

pub struct LiveTv {
    db: Db,
    events: EventBus,
    settings: RwLock<Arc<LiveSettings>>,
    http: reqwest::Client,
    /// For HDHomeRun tuners: their answers are read where they are, and a
    /// redirect elsewhere isn't followed.
    device_http: reqwest::Client,
    pub tuners: Arc<Tuners>,
    /// Logos and program pictures, kept a while ([`PICTURE_FRESH`]).
    pictures: PathBuf,
    /// Pictures whose download failed lately (by URL).
    failed_pictures: Mutex<HashMap<String, Instant>>,
    /// When the pictures kept were last looked over.
    pictures_pruned: Mutex<Option<Instant>>,
    /// Guides are downloaded here before they are read.
    downloads: PathBuf,
    /// SiliconDust's guide for each HDHomeRun, as last read from SiliconDust
    /// (`<source id>.xml`), read again until it falls due.
    kept_guides: PathBuf,
    /// Where SiliconDust's guide is ([`crate::config::Config::silicondust`]).
    silicondust: Option<String>,
    /// When SiliconDust was last asked for each HDHomeRun's guide, and why
    /// it failed if it did: it isn't asked again within the hour, whatever
    /// asks ([`LiveTv::silicondust_guide`]).
    silicondust_asked: Mutex<HashMap<i64, (Instant, Option<String>)>>,
    /// Sources being read now, and when each was last tried.
    refreshing: Mutex<HashSet<i64>>,
    /// Sources read once more when their read ends, their channels too when
    /// `true`: asked for meanwhile ([`Asker`]). Taken with `refreshing`
    /// locked first.
    again: Mutex<HashMap<i64, bool>>,
    tried: Mutex<HashMap<i64, Instant>>,
    /// When each source's channels' own guides were last read.
    own_read: Mutex<HashMap<i64, Instant>>,
    refresh_lock: tokio::sync::Mutex<()>,
    /// Every channel, in order, read once and kept until something changes:
    /// a lineup runs to tens of thousands, and every page of the apps asks.
    lineup: Mutex<Option<Arc<Lineup>>>,
    /// One reading of the lineup at a time: those asking meanwhile wait for it.
    reading_lineup: tokio::sync::Mutex<()>,
    /// Counts changes, so a lineup read while one happened isn't kept.
    generation: AtomicU64,
    /// Logo addresses fetched ahead (or that failed): not asked for again.
    logos_ahead: Mutex<HashSet<String>>,
    /// What's on, as search finds it, read again a minute later or after a
    /// change (see [`LiveTv::airing_titled`]).
    airing: Mutex<Option<Arc<Airing>>>,
    /// What records, and what is recording ([`recordings`]).
    recorder: recordings::Recorder,
}

/// The programs on (and starting within the minute) when read, their
/// titles folded for search.
struct Airing {
    read_at: i64,
    generation: u64,
    programs: Vec<AiringProgram>,
}

struct AiringProgram {
    source_id: i64,
    guide_id: String,
    start: i64,
    stop: i64,
    /// The title folded (see [`crate::search::text::fold`]).
    title: Box<str>,
}

/// The channels of the enabled sources as they are now, hidden ones too.
pub(crate) struct Lineup {
    rows: Vec<ChannelRow>,
    /// Whether each row is shown: not hidden, and not offline while offline
    /// channels are left out.
    shown: Vec<bool>,
    /// Each channel's name and number in lower case, for finding it.
    names: Vec<String>,
    /// The groups of the channels shown, as lists show them ([`arrange_groups`]).
    groups: Vec<Group>,
    /// The guide's channels (by source) with programs to come, as the
    /// lineup was read: the guide is read again only with a change.
    guided: HashSet<(i64, String)>,
    /// Each source's short id, by source.
    source_uids: HashMap<i64, String>,
    /// The sources whose groups are listed A to Z.
    sorted: HashSet<i64>,
    /// The sources whose channels play on one another's when full.
    failover: HashSet<i64>,
    /// The names as search finds them, made when first searched.
    search: std::sync::OnceLock<crate::search::Names>,
}

impl Lineup {
    fn has_guide(&self, c: &ChannelRow) -> bool {
        c.guide_key().is_some_and(|k| self.guided.contains(&(c.source_id, k.to_owned())))
    }

    /// The channels `search` finds by name (see [`crate::search::Names`]), by id.
    fn find(&self, search: &str) -> HashMap<i64, crate::search::Found> {
        let names = self.search.get_or_init(|| crate::search::Names::new(self.rows.iter().map(|c| c.display_name())));
        names.find(search).into_iter().map(|(i, how)| (self.rows[i].id, how)).collect()
    }
}

impl Lineup {
    fn shown(&self) -> impl Iterator<Item = &ChannelRow> {
        self.rows.iter().zip(&self.shown).filter(|(_, shown)| **shown).map(|(c, _)| c)
    }

    /// The same channel on the other sources ([`LiveTv::twins`]).
    fn twins(&self, channel: &ChannelRow) -> Vec<&ChannelRow> {
        let Some(key) = channel.guide_key() else { return Vec::new() };
        if !self.failover.contains(&channel.source_id) {
            return Vec::new();
        }
        let mut twins: Vec<&ChannelRow> = self
            .rows
            .iter()
            .filter(|c| c.source_id != channel.source_id && self.failover.contains(&c.source_id))
            .filter(|c| c.offline_since.is_none() && c.guide_key() == Some(key))
            .collect();
        twins.sort_by_key(|c| (c.source_id, c.position));
        twins
    }
}

/// Which of the lineup's channels administrators list.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum LineupState {
    #[default]
    All,
    Shown,
    Hidden,
    NoGuide,
    Offline,
}

/// The lineup's channels to list or change: of a source, of a group, in a
/// state, matching a name or a number's beginning.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LineupFilter {
    #[serde(default)]
    pub source_id: Option<i64>,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub state: LineupState,
    #[serde(default)]
    pub q: Option<String>,
}

/// A page of the lineup as administrators see it.
#[derive(Debug, Serialize)]
pub struct AdminPage {
    pub total: usize,
    /// Of `total`, how many are hidden.
    pub hidden: usize,
    pub offset: usize,
    pub channels: Vec<AdminChannel>,
}

/// A group as administrators see it: hidden channels counted too.
#[derive(Debug, Clone, Serialize)]
pub struct AdminGroup {
    #[serde(flatten)]
    pub group: Group,
    pub hidden: usize,
    /// Its channels that don't play (or are divider rows).
    pub offline: usize,
}

/// A group of channels, as the provider names it.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Group {
    pub name: String,
    /// The region its name begins with ("UK" of "UK| Sport"), which
    /// providers with hundreds of groups name them by.
    pub region: Option<String>,
    /// The name without its region ("Sport").
    pub label: String,
    pub count: usize,
}

impl Group {
    fn new(name: &str) -> Self {
        let (region, label) = match split_region(name) {
            Some((region, label)) => (Some(region.to_owned()), label.to_owned()),
            None => (None, name.trim().to_owned()),
        };
        Self { name: name.to_owned(), region, label, count: 0 }
    }
}

/// Which channels to list.
#[derive(Debug, Clone, PartialEq)]
pub enum Category {
    All,
    Favorites,
    /// The ones watched last, newest first.
    Recent,
    Group(String),
}

/// A page of a list of channels.
#[derive(Debug, Serialize)]
pub struct ChannelPage {
    /// How many channels the whole list has.
    pub total: usize,
    pub offset: usize,
    pub channels: Vec<Channel>,
}

/// The groups `user` sees, with how many channels in all and marked.
#[derive(Debug, Serialize)]
pub struct Groups {
    pub total: usize,
    pub favorites: usize,
    pub recent: usize,
    pub groups: Vec<Group>,
}

impl LiveTv {
    pub async fn new(
        db: Db,
        events: EventBus,
        transcoder: Arc<Transcoder>,
        cache_dir: PathBuf,
        silicondust: Option<String>,
        recorder: recordings::Recorder,
    ) -> anyhow::Result<Arc<Self>> {
        let stored: Option<String> = sqlx::query_scalar("SELECT value FROM settings WHERE key = ?")
            .bind(SETTINGS_KEY)
            .fetch_optional(&db.read)
            .await?;
        let settings = stored.as_deref().and_then(LiveSettings::from_stored).unwrap_or_default();
        let http = reqwest::Client::builder()
            .user_agent(concat!("pley/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .build()?;
        let device_http = reqwest::Client::builder()
            .user_agent(concat!("pley/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .redirect(reqwest::redirect::Policy::none())
            .build()?;
        let settings = RwLock::new(Arc::new(settings));
        let (played_tx, played) = tokio::sync::mpsc::unbounded_channel();
        let tuners = Tuners::new(transcoder, events.clone(), http.clone(), device_http.clone(), played_tx);
        let pictures = cache_dir.join("live").join("pictures");
        let downloads = cache_dir.join("live").join("downloads");
        let kept_guides = cache_dir.join("live").join("silicondust");
        let _ = std::fs::remove_dir_all(&downloads);
        let live = Arc::new(Self {
            db,
            events,
            settings,
            http,
            device_http,
            tuners,
            pictures,
            failed_pictures: Mutex::default(),
            pictures_pruned: Mutex::default(),
            downloads,
            kept_guides,
            silicondust,
            silicondust_asked: Mutex::default(),
            refreshing: Mutex::default(),
            again: Mutex::default(),
            tried: Mutex::default(),
            own_read: Mutex::default(),
            refresh_lock: tokio::sync::Mutex::new(()),
            lineup: Mutex::default(),
            reading_lineup: tokio::sync::Mutex::new(()),
            generation: AtomicU64::new(0),
            logos_ahead: Mutex::default(),
            airing: Mutex::default(),
            recorder,
        });
        // Whether channels played, as the tuners find out (until Live TV goes).
        let weak = Arc::downgrade(&live);
        let mut played = played;
        tokio::spawn(async move {
            while let Some(p) = played.recv().await {
                let Some(live) = weak.upgrade() else { break };
                live.mark_played(p).await;
            }
        });
        Ok(live)
    }

    /// Something about the channels changed: they are read again when next
    /// asked for, and the apps are told.
    fn changed(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
        *self.lineup.lock() = None;
        self.events.send(ServerEvent::LiveChannelsChanged);
    }

    pub fn settings(&self) -> Arc<LiveSettings> {
        self.settings.read().clone()
    }

    /// Checks and keeps `settings`.
    pub async fn save_settings(self: &Arc<Self>, mut settings: LiveSettings) -> Result<Arc<LiveSettings>, AppError> {
        settings.recordings_folder = settings.recordings_folder.map(|f| f.trim().to_owned()).filter(|f| !f.is_empty());
        // Pley's own folder named is no folder chosen.
        if settings.recordings_folder.as_deref().map(std::path::Path::new) == Some(self.own_recordings_dir()) {
            settings.recordings_folder = None;
        }
        settings.check()?;
        let _changing = self.changing_folders().await;
        // Made before they're kept: nothing is kept that can't be written.
        self.check_recordings_folder(&settings, &self.settings()).await?;
        self.store_settings(settings).await
    }

    /// Keeps `settings`, checked already, and goes by them.
    pub(crate) async fn store_settings(
        self: &Arc<Self>,
        settings: LiveSettings,
    ) -> Result<Arc<LiveSettings>, AppError> {
        let json = serde_json::to_string(&settings).map_err(|e| AppError::Internal(e.into()))?;
        sqlx::query(
            "INSERT INTO settings (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        )
        .bind(SETTINGS_KEY)
        .bind(json)
        .execute(&self.db.write)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
        let settings = Arc::new(settings);
        let was = std::mem::replace(&mut *self.settings.write(), settings.clone());
        self.changed();
        self.settings_changed(was.recordings_seen_by).await;
        self.recordings_changed();
        self.end_revoked().await;
        Ok(settings)
    }

    /// Ends what the accounts that may no longer watch Live TV are watching:
    /// who may is asked as they start, and a stream goes on for hours.
    pub async fn end_revoked(self: &Arc<Self>) {
        let ending = self.tuners.watchers().into_iter().map(|user_id| self.end_if_revoked(user_id));
        futures::future::join_all(ending).await;
    }

    /// Ends what `user_id` is watching if it may no longer watch Live TV. In a
    /// task of its own: the request that took it may be dropped as this
    /// waits, and nothing would ask again.
    pub async fn end_if_revoked(self: &Arc<Self>, user_id: i64) {
        let this = self.clone();
        let _ = tokio::spawn(async move { this.end_unless_allowed(user_id).await }).await;
    }

    async fn end_unless_allowed(&self, user_id: i64) {
        let may = match AuthUser::load(&self.db, user_id).await {
            Ok(Some(user)) => self.allowed(&user).await,
            // Disabled or deleted.
            Ok(None) => Ok(false),
            Err(err) => Err(err),
        };
        match may {
            Ok(true) => {}
            Ok(false) => {
                if self.tuners.stop_user(user_id) {
                    tracing::info!(user = user_id, "Live TV was taken from an account watching it: stopped");
                }
            }
            Err(err) => tracing::warn!("whether account {user_id} may still watch Live TV isn't known: {err}"),
        }
    }

    /// Whether `user` may watch Live TV: administrators always (whatever
    /// signed them in), the people let in or kept out by name as they were,
    /// and the rest as `access` says.
    pub async fn may_watch(&self, user: &AuthUser) -> bool {
        self.allowed(user).await.unwrap_or(false)
    }

    /// [`Self::may_watch`], or why that isn't known.
    pub(crate) async fn allowed(&self, user: &AuthUser) -> sqlx::Result<bool> {
        let settings = self.settings();
        if user.is_admin || self.account_is_admin(user.id).await {
            return Ok(true);
        }
        if settings.denied_users.contains(&user.id) {
            return Ok(false);
        }
        if settings.allowed_users.contains(&user.id) {
            return Ok(true);
        }
        let age = user.max_age.is_none() || settings.age_limited;
        Ok(match settings.access {
            Access::Admins => false,
            Access::Home => age && self.in_home(user.id).await?,
            Access::Everyone => age,
        })
    }

    pub async fn check_access(&self, user: &AuthUser) -> Result<(), AppError> {
        if self.may_watch(user).await { Ok(()) } else { Err(AppError::forbidden("Live TV isn't open to this account")) }
    }

    /// The account's name (its display name, else its username) when it is
    /// one of the household's (in Home).
    pub async fn home_name(&self, user_id: i64) -> Option<String> {
        sqlx::query_as::<_, (String, Option<String>)>("SELECT username, display_name FROM users WHERE id = ? AND home")
            .bind(user_id)
            .fetch_optional(&self.db.read)
            .await
            .ok()
            .flatten()
            .map(|(username, display)| display.filter(|d| !d.trim().is_empty()).unwrap_or(username))
    }

    /// The home as it is now, when the account is in it: its name, which
    /// the viewers whose connection it takes over are told when they are in
    /// the home too, and the accounts in it.
    pub async fn home_now(&self, user_id: i64) -> Option<tuner::InHome> {
        let name = self.home_name(user_id).await?;
        let accounts = sqlx::query_scalar::<_, i64>("SELECT id FROM users WHERE home")
            .fetch_all(&self.db.read)
            .await
            .ok()?
            .into_iter()
            .collect();
        Some(tuner::InHome { name, accounts })
    }

    /// Whether the account is one of the household's (in Home).
    pub(crate) async fn in_home(&self, user_id: i64) -> sqlx::Result<bool> {
        let home = sqlx::query_scalar::<_, bool>("SELECT home FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(&self.db.read)
            .await?;
        Ok(home.unwrap_or(false))
    }

    /// Reads sources that are due, every minute, until `stopping`.
    pub fn start(self: &Arc<Self>, stopping: CancellationToken) {
        self.tuners.start(stopping.clone());
        self.start_recordings(stopping.clone());
        let this = self.clone();
        tokio::spawn(async move {
            // Leave start-up to the libraries first.
            tokio::select! {
                () = stopping.cancelled() => return,
                () = tokio::time::sleep(Duration::from_secs(20)) => {}
            }
            let mut tick = tokio::time::interval(Duration::from_secs(60));
            tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    () = stopping.cancelled() => break,
                    _ = tick.tick() => {}
                }
                this.refresh_due().await;
            }
        });
    }

    async fn refresh_due(&self) {
        // A lineup changed meanwhile is read again now, not by the next app asking.
        let lineup = self.lineup().await;
        // The sources whose channels have guides of their own, from the lineup kept.
        let own_guided: HashSet<i64> = lineup
            .iter()
            .flat_map(|l| &l.rows)
            .filter(|c| own_guide_address(c).is_some())
            .map(|c| c.source_id)
            .collect();
        let every = i64::from(self.settings().refresh_hours) * 3600;
        let Ok(sources) = self.source_rows().await else { return };
        for source in sources.into_iter().filter(|s| s.enabled) {
            let tried_lately = self.tried.lock().get(&source.id).is_some_and(|t| t.elapsed() < RETRY_AFTER);
            let channels_due = source.channels_at.is_none_or(|t| now() - t >= every);
            let guided = source.effective_guide_url().is_some() || own_guided.contains(&source.id);
            let guide_due = guided
                && if source.silicondust_guide() {
                    source.guide_next.is_none_or(|t| now() >= t)
                } else {
                    source.guide_at.is_none_or(|t| now() - t >= every)
                };
            if (channels_due || guide_due) && !tried_lately {
                self.refresh(source.id, channels_due, true).await;
            }
        }
        let _ = sqlx::query("DELETE FROM live_programs WHERE stop < ?")
            .bind(now() - GUIDE_BEHIND)
            .execute(&self.db.write)
            .await;
        self.recheck_offline().await;
        self.prune_pictures().await;
        self.fetch_logos_ahead().await;
    }

    /// Deletes the pictures nobody asked for lately, then the oldest while
    /// they take more than they may; hourly.
    async fn prune_pictures(&self) {
        {
            let mut last = self.pictures_pruned.lock();
            if last.is_some_and(|t| t.elapsed() < PICTURES_PRUNED_EVERY) {
                return;
            }
            *last = Some(Instant::now());
        }
        let dir = self.pictures.clone();
        let pruned = crate::util::blocking(move || crate::util::prune(&dir, PICTURE_DROP, PICTURES_MAX_BYTES)).await;
        match pruned {
            Ok(0) => {}
            Ok(n) => tracing::info!("{n} live TV pictures let go"),
            Err(err) => tracing::warn!("looking over the live TV pictures failed: {err:#}"),
        }
    }

    /// Fetches the logos of channels shown that nobody has looked at yet,
    /// in the lineup's order, each address once.
    async fn fetch_logos_ahead(&self) {
        let Ok(lineup) = self.lineup().await else { return };
        let urls: Vec<String> = {
            let done = self.logos_ahead.lock();
            let mut seen = HashSet::new();
            lineup
                .shown()
                .map(|c| c.logo_url.as_str())
                .filter(|u| !u.is_empty() && !done.contains(*u) && seen.insert(*u))
                .take(LOGOS_AHEAD)
                .map(str::to_owned)
                .collect()
        };
        futures::StreamExt::for_each_concurrent(futures::stream::iter(urls), LOGOS_AT_ONCE, |url| async move {
            // Kept, or failed and not tried again for a while: either way done.
            let _ = self.picture(&url, true).await;
            self.logos_ahead.lock().insert(url);
        })
        .await;
    }

    /// A channel played, or gave nothing: offline until it plays again.
    async fn mark_played(&self, p: Played) {
        let at = now();
        let query = if p.played {
            sqlx::query(
                "UPDATE live_channels SET offline_since = NULL, offline_checked = NULL \
                 WHERE id = ?1 AND offline_since IS NOT NULL",
            )
        } else {
            sqlx::query(
                "UPDATE live_channels SET offline_since = ?2, offline_checked = ?2 \
                 WHERE id = ?1 AND offline_since IS NULL",
            )
        };
        match query.bind(p.channel_id).bind(at).execute(&self.db.write).await {
            Ok(done) if done.rows_affected() > 0 => {
                tracing::info!(
                    channel = p.channel_id,
                    "live channel {}",
                    if p.played { "plays again" } else { "offline" }
                );
                self.changed();
            }
            Ok(_) => {}
            Err(err) => tracing::warn!(channel = p.channel_id, "a live channel's state wasn't saved: {err}"),
        }
    }

    /// Tries channels that didn't play again, one at a time, on sources
    /// nobody is watching (a try takes one of their connections).
    async fn recheck_offline(&self) {
        let Ok(sources) = self.source_rows().await else { return };
        // A try would take one of an HDHomeRun's tuners, which a recording or
        // another app may need; its channels play again when someone tunes.
        for source in sources.into_iter().filter(|s| s.enabled && s.kind() != SourceKind::Hdhomerun) {
            let sql = format!(
                "SELECT {CHANNEL_COLUMNS} FROM live_channels c WHERE c.source_id = ? AND c.offline_since IS NOT NULL \
                 AND c.missing_since IS NULL AND c.hidden = 0 AND (c.offline_checked IS NULL OR c.offline_checked < ?) \
                 ORDER BY c.offline_checked LIMIT ?"
            );
            let Ok(due) = sqlx::query_as::<_, ChannelRow>(sqlx::AssertSqlSafe(sql.as_str()))
                .bind(source.id)
                .bind(now() - RECHECK_AFTER)
                .bind(RECHECKS)
                .fetch_all(&self.db.read)
                .await
            else {
                continue;
            };
            for channel in due {
                if self.tuners.source_busy(source.id) {
                    break;
                }
                let agent =
                    channel.user_agent.clone().filter(|a| !a.is_empty()).unwrap_or_else(|| source.user_agent.clone());
                if self.plays(&channel.stream_url, &agent).await {
                    self.mark_played(Played { channel_id: channel.id, played: true }).await;
                } else {
                    let _ = sqlx::query("UPDATE live_channels SET offline_checked = ? WHERE id = ?")
                        .bind(now())
                        .bind(channel.id)
                        .execute(&self.db.write)
                        .await;
                }
            }
        }
    }

    /// Whether a channel's stream sends something within a few seconds.
    async fn plays(&self, url: &str, agent: &str) -> bool {
        let tried = async {
            let mut req = self.http.get(url);
            if !agent.is_empty() {
                req = req.header(reqwest::header::USER_AGENT, agent);
            }
            let mut resp = req.send().await.ok()?;
            if !resp.status().is_success() {
                return Some(false);
            }
            let mut got = 0;
            while let Some(chunk) = resp.chunk().await.ok()? {
                got += chunk.len();
                if got >= PLAYS_BYTES {
                    return Some(true);
                }
            }
            // A provider's HLS playlist: short, and it answered.
            Some(got > 0)
        };
        matches!(tokio::time::timeout(Duration::from_secs(15), tried).await, Ok(Some(true)))
    }

    // ------------------------------------------------------------ sources

    /// Whether the account is an administrator's, whatever signed it in.
    pub async fn account_is_admin(&self, user_id: i64) -> bool {
        sqlx::query_scalar::<_, bool>("SELECT is_admin FROM users WHERE id = ?")
            .bind(user_id)
            .fetch_optional(&self.db.read)
            .await
            .ok()
            .flatten()
            .unwrap_or(false)
    }

    /// How many sources are set up.
    pub async fn source_count(&self) -> Result<usize, AppError> {
        Ok(self.source_rows().await.map_err(|e| AppError::Internal(e.into()))?.len())
    }

    /// Each source's short id, by source.
    async fn source_uids(&self) -> Result<HashMap<i64, String>, AppError> {
        Ok(self.lineup().await?.source_uids.clone())
    }

    async fn source_rows(&self) -> sqlx::Result<Vec<SourceRow>> {
        sqlx::query_as("SELECT * FROM live_sources ORDER BY id").fetch_all(&self.db.read).await
    }

    async fn source_row(&self, id: i64) -> Result<SourceRow, AppError> {
        sqlx::query_as("SELECT * FROM live_sources WHERE id = ?")
            .bind(id)
            .fetch_optional(&self.db.read)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .ok_or_else(|| AppError::not_found(format!("live TV source {id} not found")))
    }

    pub async fn sources(&self) -> Result<Vec<Source>, AppError> {
        let rows = self.source_rows().await.map_err(|e| AppError::Internal(e.into()))?;
        let counts: Vec<(i64, i64, i64)> = sqlx::query_as(
            "SELECT source_id, COUNT(*), SUM(hidden) FROM live_channels WHERE missing_since IS NULL GROUP BY source_id",
        )
        .fetch_all(&self.db.read)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
        let guided = self.guided_counts().await?;
        let in_use = self.tuners.in_use();
        let refreshing = self.refreshing.lock().clone();
        Ok(rows
            .into_iter()
            .map(|r| {
                let (count, hidden) =
                    counts.iter().find(|(id, ..)| *id == r.id).map(|(_, c, h)| (*c, *h)).unwrap_or((0, 0));
                Source {
                    kind: r.kind(),
                    account: (r.kind() == SourceKind::Xtream)
                        .then(|| r.account.as_deref().and_then(|a| serde_json::from_str(a).ok()))
                        .flatten(),
                    device: r.device(),
                    password_set: !r.password.is_empty(),
                    channel_count: count,
                    hidden_count: hidden,
                    guided_count: guided.get(&r.id).copied().unwrap_or(0),
                    connections_in_use: in_use.get(&r.id).copied().unwrap_or(0),
                    refreshing: refreshing.contains(&r.id),
                    id: r.id,
                    uid: r.uid,
                    name: r.name,
                    url: r.url,
                    username: r.username,
                    guide_url: r.guide_url,
                    user_agent: r.user_agent,
                    max_connections: r.max_connections,
                    enabled: r.enabled,
                    sort_groups: r.sort_groups,
                    failover: r.failover,
                    created_at: r.created_at,
                    channels_at: r.channels_at,
                    channels_error: r.channels_error,
                    guide_at: r.guide_at,
                    guide_error: r.guide_error,
                }
            })
            .collect())
    }

    /// Channels with programs now or ahead, by source: those people see, as
    /// hiding the many a provider has with no guide leaves the rest to count.
    async fn guided_counts(&self) -> Result<HashMap<i64, i64>, AppError> {
        let lineup = self.lineup().await?;
        let mut out = HashMap::new();
        for c in lineup.rows.iter().filter(|c| !c.hidden && lineup.has_guide(c)) {
            *out.entry(c.source_id).or_insert(0) += 1;
        }
        Ok(out)
    }

    fn check_input(input: &SourceInput) -> Result<(), AppError> {
        if input.name.trim().is_empty() {
            return Err(AppError::bad_request("a source needs a name"));
        }
        if input.kind == SourceKind::Hdhomerun {
            if hdhomerun::base(&input.url).is_none() {
                return Err(AppError::bad_request(
                    "the HDHomeRun's address must be its name or IP address, such as hdhomerun.local or 192.168.1.20",
                ));
            }
        } else {
            let url =
                url::Url::parse(input.url.trim()).map_err(|_| AppError::bad_request("the address isn't a URL"))?;
            if !matches!(url.scheme(), "http" | "https") {
                return Err(AppError::bad_request("the address must start with http:// or https://"));
            }
        }
        if input.kind == SourceKind::Xtream && input.username.trim().is_empty() {
            return Err(AppError::bad_request("an Xtream Codes account needs its user name"));
        }
        if !input.guide_url.trim().is_empty()
            && url::Url::parse(input.guide_url.trim()).is_err_and(|_| !input.guide_url.trim().starts_with('/'))
        {
            return Err(AppError::bad_request("the guide's address isn't a URL"));
        }
        // A file is checked as its refresh will read it, so that the source
        // isn't saved with a guide it never gets.
        if let Some(Err(err)) = guide_file(input.guide_url.trim()) {
            return Err(AppError::bad_request(err.to_string()));
        }
        if !(0..=100).contains(&input.max_connections) {
            return Err(AppError::bad_request("connections must be between 0 (no limit) and 100"));
        }
        Ok(())
    }

    pub async fn add_source(self: &Arc<Self>, input: SourceInput) -> Result<Source, AppError> {
        Self::check_input(&input)?;
        let url = source_url(&input);
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO live_sources (uid, name, kind, url, username, password, guide_url, user_agent, \
             max_connections, enabled, sort_groups, failover, created_at) \
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
        )
        .bind(new_source_uid())
        .bind(input.name.trim())
        .bind(input.kind.as_str())
        .bind(url)
        .bind(input.username.trim())
        .bind(input.password.unwrap_or_default())
        .bind(input.guide_url.trim())
        .bind(input.user_agent.trim())
        .bind(input.max_connections)
        .bind(input.enabled)
        .bind(input.sort_groups)
        .bind(input.failover)
        .bind(now())
        .fetch_one(&self.db.write)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
        self.refresh_soon(id);
        self.source(id).await
    }

    pub async fn update_source(self: &Arc<Self>, id: i64, input: SourceInput) -> Result<Source, AppError> {
        Self::check_input(&input)?;
        let before = self.source_row(id).await?;
        let url = source_url(&input);
        let password = input.password.clone().unwrap_or(before.password.clone());
        let reread = url != before.url
            || input.kind != before.kind()
            || input.username.trim() != before.username
            || password != before.password
            || input.guide_url.trim() != before.guide_url
            || (input.enabled && !before.enabled);
        sqlx::query(
            "UPDATE live_sources SET name = ?, kind = ?, url = ?, username = ?, password = ?, guide_url = ?, \
             user_agent = ?, max_connections = ?, enabled = ?, sort_groups = ?, failover = ? WHERE id = ?",
        )
        .bind(input.name.trim())
        .bind(input.kind.as_str())
        .bind(url)
        .bind(input.username.trim())
        .bind(password)
        .bind(input.guide_url.trim())
        .bind(input.user_agent.trim())
        .bind(input.max_connections)
        .bind(input.enabled)
        .bind(input.sort_groups)
        .bind(input.failover)
        .bind(id)
        .execute(&self.db.write)
        .await
        .map_err(|e| AppError::Internal(e.into()))?;
        // Before its tuners stop: a channel asked for meanwhile finds no copy on it.
        self.changed();
        if !input.enabled {
            self.stop_recordings_of(None, Some(id));
            self.tuners.stop_source(id).await;
        }
        if reread {
            self.refresh_soon(id);
        }
        self.source(id).await
    }

    pub async fn delete_source(&self, id: i64) -> Result<(), AppError> {
        self.stop_recordings_of(None, Some(id));
        self.tuners.stop_source(id).await;
        let _ = tokio::fs::remove_file(self.kept_guides.join(format!("{id}.xml"))).await;
        self.silicondust_asked.lock().remove(&id);
        let done = sqlx::query("DELETE FROM live_sources WHERE id = ?")
            .bind(id)
            .execute(&self.db.write)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        if done.rows_affected() == 0 {
            return Err(AppError::not_found(format!("live TV source {id} not found")));
        }
        self.changed();
        Ok(())
    }

    pub async fn source(&self, id: i64) -> Result<Source, AppError> {
        self.sources()
            .await?
            .into_iter()
            .find(|s| s.id == id)
            .ok_or_else(|| AppError::not_found(format!("live TV source {id} not found")))
    }

    /// Reads a source again in the background, after a read under way.
    pub fn refresh_soon(self: &Arc<Self>, id: i64) {
        let this = self.clone();
        tokio::spawn(async move { this.read_source(id, true, true, Asker::Admin).await });
    }

    /// Reads a source's details without saving them: what an administrator
    /// is about to add.
    pub async fn test_source(&self, input: SourceInput, saved: Option<i64>) -> Result<SourceTest, AppError> {
        Self::check_input(&input)?;
        let password = match (input.password.clone(), saved) {
            (Some(p), _) => p,
            (None, Some(id)) => self.source_row(id).await?.password,
            (None, None) => String::new(),
        };
        let row = SourceRow {
            id: 0,
            uid: String::new(),
            name: input.name.clone(),
            kind: input.kind.as_str().into(),
            url: source_url(&input),
            username: input.username.trim().into(),
            password,
            guide_url: input.guide_url.trim().into(),
            user_agent: input.user_agent.trim().into(),
            max_connections: input.max_connections,
            enabled: true,
            sort_groups: input.sort_groups,
            failover: input.failover,
            created_at: now(),
            channels_at: None,
            channels_error: None,
            guide_at: None,
            guide_error: None,
            account: None,
            guide_next: None,
        };
        let listed = self.list_channels(&row).await.map_err(|e| AppError::BadRequest(format!("{e:#}")))?;
        let groups: HashSet<&str> = listed.entries.iter().map(|e| e.group.as_str()).collect();
        Ok(SourceTest {
            channels: listed.entries.len(),
            groups: groups.len(),
            guide_url: listed.guide_url.or_else(|| row.effective_guide_url()).map(|u| redact(&u, &row.password)),
            account: listed.account,
            device: listed.device,
        })
    }

    /// Reads a source's channels (when `channels`) and its guide (when
    /// `guide`) as they fall due, saying how it went in the source.
    pub async fn refresh(&self, id: i64, channels: bool, guide: bool) {
        self.read_source(id, channels, guide, Asker::Schedule).await;
    }

    /// [`Self::refresh`] for `asker`.
    async fn read_source(&self, id: i64, mut channels: bool, mut guide: bool, asker: Asker) {
        {
            let mut refreshing = self.refreshing.lock();
            if !refreshing.insert(id) {
                match asker {
                    Asker::Schedule => {}
                    Asker::Admin => {
                        self.again.lock().insert(id, true);
                    }
                    Asker::ChannelsSet => {
                        self.again.lock().entry(id).or_insert(false);
                    }
                }
                return;
            }
        }
        if asker != Asker::ChannelsSet {
            self.tried.lock().insert(id, Instant::now());
        }
        self.changed();
        // One source at a time: guides are large.
        let _one = self.refresh_lock.lock().await;
        // Those read once more were asked for.
        let mut scheduled = asker == Asker::Schedule;
        loop {
            self.read_source_once(id, channels, guide, scheduled).await;
            let next = {
                let mut refreshing = self.refreshing.lock();
                let next = self.again.lock().remove(&id);
                if next.is_none() {
                    refreshing.remove(&id);
                }
                next
            };
            let Some(next_channels) = next else { break };
            (channels, guide, scheduled) = (next_channels, true, false);
        }
        self.changed();
    }

    async fn read_source_once(&self, id: i64, channels: bool, guide: bool, scheduled: bool) {
        if channels {
            let result = self.refresh_channels(id).await;
            if let Err(err) = &result {
                tracing::warn!(source = id, "reading the live TV channels failed: {err:#}");
            }
            let _ = sqlx::query("UPDATE live_sources SET channels_error = ? WHERE id = ?")
                .bind(result.err().map(|e| format!("{e:#}")))
                .bind(id)
                .execute(&self.db.write)
                .await;
            self.changed();
        }
        if guide {
            self.read_guide(id, scheduled).await;
        }
    }

    /// Reads a source's guide, saying in the source how it went.
    async fn read_guide(&self, id: i64, scheduled: bool) {
        let result = self.refresh_guide(id, scheduled).await;
        match &result {
            Ok(Some(n)) => tracing::info!(source = id, programs = n, "live TV guide read"),
            Ok(None) => {}
            Err(err) => tracing::warn!(source = id, "reading the live TV guide failed: {err:#}"),
        }
        if let Err(err) = result {
            let _ = sqlx::query("UPDATE live_sources SET guide_error = ? WHERE id = ?")
                .bind(format!("{err:#}"))
                .bind(id)
                .execute(&self.db.write)
                .await;
        }
    }

    /// Reads again the guides of the sources of channels `ids`, given a
    /// guide channel with no programs (when `guide_set`) or a name that
    /// decides their guide channel (when `renamed`). A guide read keeps the
    /// guide channels some channel took then, by guide channel or by name,
    /// so one set by hand since has nothing until the next read. A source
    /// being read now is read once more after it, unless that read hadn't
    /// chosen its channels yet.
    async fn read_guides_wanted(&self, ids: &[i64], guide_set: bool, renamed: bool) -> Result<(), AppError> {
        let ids: HashSet<i64> = ids.iter().copied().collect();
        let lineup = self.lineup().await?;
        // The name decides only for channels given no guide channel by hand,
        // whose playlist's guide channel the guide lacks: none, or one with
        // no programs (see `ChannelRow::guide_key`).
        let by_name = |c: &ChannelRow| {
            c.custom_guide_id.as_deref().is_none_or(str::is_empty)
                && (c.guide_id.is_empty() || !lineup.guided.contains(&(c.source_id, c.guide_id.clone())))
        };
        let unguided: HashSet<i64> = lineup
            .rows
            .iter()
            .filter(|c| ids.contains(&c.id) && ((guide_set && !lineup.has_guide(c)) || (renamed && by_name(c))))
            .map(|c| c.source_id)
            .collect();
        if unguided.is_empty() {
            return Ok(());
        }
        let sources = self.source_rows().await.map_err(|e| AppError::Internal(e.into()))?;
        for source in sources {
            if !source.enabled || !unguided.contains(&source.id) {
                continue;
            }
            self.read_source(source.id, false, true, Asker::ChannelsSet).await;
        }
        Ok(())
    }

    async fn list_channels(&self, source: &SourceRow) -> anyhow::Result<Listed> {
        match source.kind() {
            SourceKind::M3u => {
                let bytes = self.download(&source.url, &source.user_agent, MAX_PLAYLIST_BYTES).await?;
                let text = String::from_utf8_lossy(&bytes);
                if !text.trim_start_matches('\u{feff}').trim_start().starts_with("#EXTM3U") && !text.contains("#EXTINF")
                {
                    bail!("the address doesn't give an M3U playlist");
                }
                let playlist = m3u::parse(&text);
                if playlist.entries.is_empty() {
                    bail!("the playlist lists no channels");
                }
                Ok(Listed { entries: playlist.entries, guide_url: playlist.guide_url, account: None, device: None })
            }
            SourceKind::Xtream => {
                let base = xtream::base(&source.url);
                let get = |action: Option<&'static str>| {
                    let url = xtream::api_url(&base, &source.username, &source.password, action);
                    async move {
                        let bytes = self
                            .download(&url, &source.user_agent, MAX_PLAYLIST_BYTES)
                            .await
                            .map_err(|e| anyhow::anyhow!(redact(&format!("{e:#}"), &source.password)))?;
                        serde_json::from_slice::<serde_json::Value>(&bytes)
                            .context("the server didn't answer as an Xtream Codes server does")
                    }
                };
                let account = xtream::account(&get(None).await?).map_err(|e| anyhow::anyhow!(e))?;
                if !account.status.eq_ignore_ascii_case("active") {
                    bail!("the provider says the account is {}", account.status.to_lowercase());
                }
                let categories = xtream::categories(&get(Some("get_live_categories")).await.unwrap_or_default());
                let streams = xtream::streams(&get(Some("get_live_streams")).await?, &categories);
                if streams.is_empty() {
                    bail!("the account has no live channels");
                }
                let entries = streams
                    .into_iter()
                    .map(|s| m3u::Entry {
                        key: s.id.to_string(),
                        url: xtream::stream_url(&base, &source.username, &source.password, s.id),
                        name: s.name,
                        number: s.number,
                        group: s.category,
                        logo: s.logo,
                        guide_id: s.guide_id,
                        user_agent: None,
                    })
                    .collect();
                Ok(Listed { entries, guide_url: None, account: Some(account), device: None })
            }
            SourceKind::Hdhomerun => {
                let base = hdhomerun::base(&source.url).context("the HDHomeRun's address isn't one")?;
                let found = self.discover(&base).await?;
                let address = hdhomerun::lineup_address(&found, &base);
                let lineup = self.device_json(&address, hdhomerun::MAX_LINEUP_BYTES).await?;
                let entries = hdhomerun::lineup(&lineup, &base, found.own_host.as_deref());
                if entries.is_empty() {
                    bail!("the HDHomeRun has no channels it can play: scan for channels in its own app first");
                }
                Ok(Listed { entries, guide_url: None, account: None, device: Some(found.device) })
            }
        }
    }

    /// What the HDHomeRun at `base` says it is (`discover.json`).
    async fn discover(&self, base: &url::Url) -> anyhow::Result<hdhomerun::Discovered> {
        let url = base.join("discover.json").context("the HDHomeRun's address isn't one")?;
        let json = self.device_json(&url, hdhomerun::MAX_DISCOVER_BYTES).await?;
        hdhomerun::discovered(&json).map_err(|e| anyhow::anyhow!(e))
    }

    /// JSON from an HDHomeRun, read where it is (no redirects) and no
    /// larger than `max`.
    async fn device_json(&self, url: &url::Url, max: usize) -> anyhow::Result<serde_json::Value> {
        let mut resp = self
            .device_http
            .get(url.clone())
            .timeout(Duration::from_secs(20))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("{}", describe(&e)))?;
        if !resp.status().is_success() {
            bail!("the HDHomeRun answered {}", resp.status());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(|e| anyhow::anyhow!("{}", describe(&e)))? {
            anyhow::ensure!(bytes.len() + chunk.len() <= max, "the HDHomeRun's answer is too large");
            bytes.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&bytes).context("the address doesn't answer as an HDHomeRun does")
    }

    async fn refresh_channels(&self, id: i64) -> anyhow::Result<()> {
        let source = self.source_row(id).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        let listed = self.list_channels(&source).await?;
        let at = now();
        let mut tx = self.db.write.begin().await?;
        keep_moved_channels(&mut tx, id, &listed.entries).await?;
        sqlx::query("UPDATE live_channels SET missing_since = COALESCE(missing_since, ?) WHERE source_id = ?")
            .bind(at)
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for (position, e) in listed.entries.iter().enumerate() {
            sqlx::query(
                "INSERT INTO live_channels (source_id, key, name, number, group_name, logo_url, guide_id, stream_url, \
                 user_agent, position) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?) \
                 ON CONFLICT(source_id, key) DO UPDATE SET name = excluded.name, number = excluded.number, \
                 group_name = excluded.group_name, logo_url = excluded.logo_url, \
                 matched_guide_id = CASE WHEN guide_id = excluded.guide_id THEN matched_guide_id END, \
                 guide_id = excluded.guide_id, \
                 offline_since = CASE WHEN stream_url = excluded.stream_url THEN offline_since END, \
                 stream_url = excluded.stream_url, user_agent = excluded.user_agent, position = excluded.position, \
                 missing_since = NULL",
            )
            .bind(id)
            .bind(&e.key)
            .bind(&e.name)
            .bind(&e.number)
            .bind(&e.group)
            .bind(&e.logo)
            .bind(&e.guide_id)
            .bind(&e.url)
            .bind(&e.user_agent)
            .bind(position as i64)
            .execute(&mut *tx)
            .await?;
        }
        sqlx::query("DELETE FROM live_channels WHERE source_id = ? AND missing_since < ?")
            .bind(id)
            .bind(at - MISSING_KEPT)
            .execute(&mut *tx)
            .await?;
        let mut set = String::from("UPDATE live_sources SET channels_at = ?, channels_error = NULL");
        if source.guide_url.is_empty() && listed.guide_url.is_some() {
            set.push_str(", guide_url = ?");
        }
        if listed.account.is_some() || listed.device.is_some() {
            set.push_str(", account = ?");
        }
        // A tuner has as many connections as it has tuners.
        if listed.device.is_some() {
            set.push_str(", max_connections = ?");
        }
        set.push_str(" WHERE id = ?");
        let mut query = sqlx::query(sqlx::AssertSqlSafe(set.as_str())).bind(at);
        if source.guide_url.is_empty()
            && let Some(guide) = &listed.guide_url
        {
            query = query.bind(guide);
        }
        if let Some(account) = &listed.account {
            query = query.bind(serde_json::to_string(account)?);
        } else if let Some(device) = &listed.device {
            query = query.bind(serde_json::to_string(device)?);
        }
        if let Some(device) = &listed.device {
            query = query.bind(device.tuners);
        }
        query.bind(id).execute(&mut *tx).await?;
        tx.commit().await?;
        tracing::info!(source = id, channels = listed.entries.len(), "live TV channels read");
        Ok(())
    }

    /// Reads the source's guide and its channels' own: the number of
    /// programs kept, `None` when it has none. `Err` when the source's guide
    /// can't be read, after its channels' own guides are. `scheduled`: the
    /// read fell due, rather than being asked for.
    async fn refresh_guide(&self, id: i64, scheduled: bool) -> anyhow::Result<Option<usize>> {
        let source = self.source_row(id).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        let main = source.effective_guide_url();
        // Nothing to read: no guide, and no channel given one of its own any
        // more, whose programs and errors go.
        if main.is_none() && !self.has_own_guides(id).await? {
            sqlx::query("DELETE FROM live_programs WHERE source_id = ?").bind(id).execute(&self.db.write).await?;
            sqlx::query("UPDATE live_sources SET guide_error = NULL WHERE id = ?")
                .bind(id)
                .execute(&self.db.write)
                .await?;
            return Ok(None);
        }
        let device = source.kind() == SourceKind::Hdhomerun;
        // The source's guide first: channels are listed once it's here. One
        // that can't be read still leaves its channels' own guides to read.
        let downloaded = match &main {
            Some(_) if source.silicondust_guide() => Some(self.silicondust_guide(&source, scheduled).await),
            Some(url) => Some(self.download_guide(url, &source, "").await),
            None => None,
        };
        // Channels set by hand until now are seen by this read: no guide read
        // after it for them (one asked for by an administrator stays).
        {
            let mut again = self.again.lock();
            if again.get(&id) == Some(&false) {
                again.remove(&id);
            }
        }
        let channels = match self.channel_rows(Some(id), true).await {
            Ok(channels) => channels,
            Err(err) => {
                if let Some(Ok(path)) = &downloaded {
                    let _ = tokio::fs::remove_file(path).await;
                }
                bail!("{err}");
            }
        };
        // Its channels' own guides, as they are now.
        let (own, left_out) = own_guides(&channels);
        let days = i64::from(self.settings().guide_days);
        let (from, to) = (now() - GUIDE_BEHIND, now() + days * 86_400);
        let (mut programs, matches, main_failed) = match downloaded {
            Some(Err(err)) => (Vec::new(), None, Some(err)),
            Some(Ok(path)) => {
                let channels_for_match = channels.clone();
                // A provider with no guide lists its channels and no programs:
                // read as it is, rather than again every half hour for good.
                // Only the source's guide's programs count: its channels' own
                // guides', kept under their addresses, aren't this guide's to lose.
                let keeping = sqlx::query_scalar::<_, String>(
                    "SELECT DISTINCT guide_id FROM live_programs WHERE source_id = ? AND stop > ?",
                )
                .bind(id)
                .bind(now())
                .fetch_all(&self.db.read)
                .await
                .map_or(true, |ids| ids.iter().any(|g| !is_guide_address(g)));
                let read = read_guide_file(path.clone(), from, to, keeping, move |guide_channels, scheduled| {
                    let index = GuideIndex::new(guide_channels, scheduled);
                    let mut wanted = HashSet::new();
                    let mut matches: HashMap<i64, String> = HashMap::new();
                    for c in &channels_for_match {
                        for id in [c.custom_guide_id.as_deref(), Some(c.guide_id.as_str())].into_iter().flatten() {
                            if index.ids.contains(id) {
                                wanted.insert(id.to_owned());
                            }
                        }
                        // Made whether or not a guide channel is set, so that
                        // clearing it falls back to this at once.
                        // A tuner's channel is found by its number (`5.1`) first,
                        // which guides name tuners' channels by, as written:
                        // `2.11` isn't `21.1`. A name that is only its number
                        // isn't compared as a name.
                        let matched = if device {
                            let name = c.display_name();
                            let name = if name == c.guide_id { "" } else { name };
                            index.by_number(&c.guide_id).or_else(|| index.matching(&c.guide_id, name))
                        } else {
                            index.matching(&c.guide_id, c.display_name())
                        };
                        if let Some(id) = matched {
                            matches.insert(c.id, id.to_owned());
                            wanted.insert(id.to_owned());
                        }
                    }
                    (wanted, matches)
                })
                .await;
                let _ = tokio::fs::remove_file(&path).await;
                match read {
                    Ok((guide, _)) if guide.channels.is_empty() => {
                        (Vec::new(), None, Some(anyhow::anyhow!("the guide lists no channels")))
                    }
                    Ok((guide, matches)) => (guide.programs, Some(matches), None),
                    Err(err) => (Vec::new(), None, Some(err)),
                }
            }
            None => (Vec::new(), None, None),
        };
        // A source's guide that keeps failing is tried again every half hour:
        // its channels' own guides, read since its last refresh, wait for
        // their next.
        let every = Duration::from_secs(u64::from(self.settings().refresh_hours) * 3600);
        let own_read_lately = self.own_read.lock().get(&id).is_some_and(|at| at.elapsed() < every);
        let (own, left_out) = match &main_failed {
            Some(_) if scheduled && own_read_lately => (Vec::new(), Vec::new()),
            _ => (own, left_out),
        };
        // The source's guide failed and is all there is to read: as it went.
        let main_failed = match main_failed {
            Some(err) if own.is_empty() => return Err(err),
            failed => failed,
        };
        // Then each channel's own guide: one that can't be read keeps the
        // programs it had, and says why in the source. A guide that can't
        // be read at all is one error, however many channels name it.
        let mut errors: Vec<String> = Vec::new();
        let unread = left_out.iter().map(|address| split_guide_address(address).0).collect::<HashSet<_>>().len();
        match unread {
            0 => {}
            1 => errors
                .push(format!("one more guide of its channels isn't read: a source reads {MAX_OWN_GUIDES} at most")),
            n => errors
                .push(format!("{n} more guides of its channels aren't read: a source reads {MAX_OWN_GUIDES} at most")),
        }
        let mut read: Vec<String> = Vec::new();
        // Those not read keep their programs too.
        let mut failed: Vec<String> = left_out;
        for guide in &own {
            let first = guide.channels.first().map(OwnGuideChannel::name).unwrap_or_default();
            match self.read_own_guide(guide, &source, from, to).await {
                Ok(found) => {
                    for (given, found) in guide.channels.iter().zip(found) {
                        match found {
                            OwnRead::Read(found) => {
                                programs.extend(found);
                                read.push(given.address.clone());
                            }
                            OwnRead::Kept(err) => {
                                errors.push(format!("{}: {err:#}", given.name()));
                                failed.push(given.address.clone());
                            }
                            OwnRead::Cleared(err) => {
                                errors.push(format!("{}: {err:#}", given.name()));
                                read.push(given.address.clone());
                            }
                        }
                    }
                }
                Err(err) => {
                    let others = guide.channels.iter().map(|c| c.channels.len()).sum::<usize>() - 1;
                    errors.push(match others {
                        0 => format!("{first}: {err:#}"),
                        1 => format!("{first} and one other channel: {err:#}"),
                        n => format!("{first} and {n} other channels: {err:#}"),
                    });
                    failed.extend(guide.channels.iter().map(|c| c.address.clone()));
                }
            }
        }
        if !own.is_empty() {
            self.own_read.lock().insert(id, Instant::now());
        }
        if let Some(error) = guide_error(&errors) {
            tracing::warn!(source = id, "reading its channels' own guides failed: {error}");
        }
        // The source's guide's error first.
        let errors: Vec<String> = main_failed.iter().map(|err| format!("{err:#}")).chain(errors).collect();
        let count = programs.len();
        // The old programs go, then the new ones come in batches: the
        // database has one writer, which others wait for meanwhile. When the
        // source's guide failed, its programs stay, and only the channels'
        // own guides read now are replaced.
        let mut tx = self.db.write.begin().await?;
        if main_failed.is_none() {
            let sql = format!(
                "DELETE FROM live_programs WHERE source_id = ? AND guide_id NOT IN ({})",
                std::iter::once("''").chain(failed.iter().map(|_| "?")).collect::<Vec<_>>().join(", ")
            );
            let mut delete = sqlx::query(sqlx::AssertSqlSafe(sql.as_str())).bind(id);
            for address in &failed {
                delete = delete.bind(address);
            }
            delete.execute(&mut *tx).await?;
        } else {
            for address in &read {
                sqlx::query("DELETE FROM live_programs WHERE source_id = ? AND guide_id = ?")
                    .bind(id)
                    .bind(address)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        if let Some(matches) = &matches {
            for c in &channels {
                sqlx::query("UPDATE live_channels SET matched_guide_id = ? WHERE id = ?")
                    .bind(matches.get(&c.id))
                    .bind(c.id)
                    .execute(&mut *tx)
                    .await?;
            }
        }
        tx.commit().await?;
        for batch in programs.chunks(BATCH) {
            let mut tx = self.db.write.begin().await?;
            for p in batch {
                sqlx::query(
                    "INSERT OR REPLACE INTO live_programs (source_id, guide_id, start, stop, title, subtitle, description, \
                     categories, image, season, episode, is_new, is_live, rating, program_key, title_key) \
                     VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                )
                .bind(id)
                .bind(&p.channel)
                .bind(p.start)
                .bind(p.stop)
                .bind(&p.title)
                .bind(&p.subtitle)
                .bind(&p.description)
                .bind((!p.categories.is_empty()).then(|| serde_json::to_string(&p.categories).unwrap_or_default()))
                .bind(&p.image)
                .bind(p.season)
                .bind(p.episode)
                .bind(p.is_new)
                .bind(p.is_live)
                .bind(&p.rating)
                .bind(&p.program_key)
                .bind(plan::fold(&p.title))
                .execute(&mut *tx)
                .await?;
            }
            tx.commit().await?;
        }
        // Whether it marks anything new: one that marks nothing has a series
        // of new episodes record each episode once. One read in part only
        // says it does.
        let marks_new = programs.iter().any(|p| p.is_new);
        if marks_new || (main_failed.is_none() && !programs.is_empty()) {
            sqlx::query("UPDATE live_sources SET guide_marks_new = ? WHERE id = ?")
                .bind(marks_new)
                .bind(id)
                .execute(&self.db.write)
                .await?;
        }
        // A source's guide that failed is read again soon, as it was before
        // channels had guides of their own: its time stays.
        if main_failed.is_some() {
            bail!("{}", guide_error(&errors).unwrap_or_default());
        }
        // When SiliconDust is asked next was set as it was asked
        // ([`Self::silicondust_guide`]); another guide has no such time.
        sqlx::query(
            "UPDATE live_sources SET guide_at = ?, guide_error = ?, guide_next = CASE WHEN ? THEN guide_next END \
             WHERE id = ?",
        )
        .bind(now())
        .bind(guide_error(&errors))
        .bind(source.silicondust_guide())
        .bind(id)
        .execute(&self.db.write)
        .await?;
        Ok(Some(count))
    }

    /// Whether any channel of a source is given a guide by its address.
    async fn has_own_guides(&self, source: i64) -> anyhow::Result<bool> {
        let channels = self.channel_rows(Some(source), true).await.map_err(|e| anyhow::anyhow!("{e}"))?;
        Ok(channels.iter().any(|c| own_guide_address(c).is_some()))
    }

    /// Reads a guide channels were given by its address, once, and finds
    /// each address its channel: the one it names after `#`, else the
    /// guide's only channel, else the one its channels' id or name finds,
    /// when they all find the same one (channels given one address are one
    /// channel). Each address, in `guide.channels`' order, gets its channel's
    /// programs as its own, or why it has none; `Err` when the guide can't
    /// be read at all.
    async fn read_own_guide(
        &self,
        guide: &OwnGuide,
        source: &SourceRow,
        from: i64,
        to: i64,
    ) -> anyhow::Result<Vec<OwnRead>> {
        let path = self.download_guide(&guide.url, source, "").await?;
        // What each address names after `#`, and its channels' ids and names.
        let wanted = guide
            .channels
            .iter()
            .map(|c| {
                let channels = c.channels.iter().map(|ch| (ch.guide_id.clone(), ch.display_name().to_owned()));
                (c.named.clone(), channels.collect::<Vec<_>>())
            })
            .collect::<Vec<_>>();
        // A channel's own guide of nothing clears its programs, as before.
        let read = read_guide_file(path.clone(), from, to, false, move |guide_channels, scheduled| {
            let index = GuideIndex::new(guide_channels, scheduled);
            let find = |id: &str, name: &str| match guide_channels {
                [only] => Some(only.id.clone()),
                _ => index
                    .matching(id, name)
                    .map(str::to_owned)
                    .or_else(|| index.ids.contains(id).then(|| id.to_owned())),
            };
            // `Err`: the channels given the address find different ones.
            let chosen: Vec<Result<Option<String>, ()>> = wanted
                .iter()
                .map(|(named, channels)| match named {
                    Some(named) => Ok(index.ids.contains(named.as_str()).then(|| named.clone())),
                    None => {
                        let found: Vec<Option<String>> = channels.iter().map(|(id, name)| find(id, name)).collect();
                        let same = found.windows(2).all(|pair| pair[0] == pair[1]);
                        if same { Ok(found.into_iter().next().flatten()) } else { Err(()) }
                    }
                })
                .collect();
            (chosen.iter().filter_map(|c| c.clone().ok().flatten()).collect(), chosen)
        })
        .await;
        let _ = tokio::fs::remove_file(&path).await;
        let (read, chosen) = read?;
        Ok(guide
            .channels
            .iter()
            .zip(chosen)
            .map(|(c, chosen)| match (chosen, &c.named) {
                (Ok(Some(chosen)), _) => OwnRead::Read(
                    read.programs
                        .iter()
                        .filter(|p| p.channel == chosen)
                        .map(|p| xmltv::Program { channel: c.address.clone(), ..p.clone() })
                        .collect(),
                ),
                // Whichever it had would be another's.
                (Err(()), _) => OwnRead::Cleared(anyhow::anyhow!(
                    "the guide has {} channels, and the channels given this address don't all find the same one: \
                     name each one's after # at the address's end",
                    read.channels.len()
                )),
                _ if read.channels.is_empty() => OwnRead::Kept(anyhow::anyhow!("the guide lists no channels")),
                (Ok(None), Some(named)) => OwnRead::Kept(anyhow::anyhow!("the guide has no channel {named}")),
                (Ok(None), None) => OwnRead::Kept(anyhow::anyhow!(
                    "the guide has {} channels, and none is this one by its id or name: name one after # at \
                     the address's end",
                    read.channels.len()
                )),
            })
            .collect())
    }

    async fn download(&self, url: &str, user_agent: &str, max: usize) -> anyhow::Result<Vec<u8>> {
        let mut req = self.http.get(url).timeout(Duration::from_secs(120));
        if !user_agent.is_empty() {
            req = req.header(reqwest::header::USER_AGENT, user_agent);
        }
        let mut resp = req.send().await.map_err(|e| anyhow::anyhow!("{}", describe(&e)))?;
        if !resp.status().is_success() {
            bail!("the provider answered {}", resp.status());
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp.chunk().await.map_err(reqwest::Error::without_url)? {
            anyhow::ensure!(bytes.len() + chunk.len() <= max, "the answer is larger than {} MB", max >> 20);
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    /// SiliconDust's guide for an HDHomeRun, in a file to read. SiliconDust
    /// asks apps to read it once a day, at a time of their own: it is asked
    /// when it falls due (`guide_next`, a random 20 to 28 hours after the
    /// last time), or when an administrator asks (`scheduled` false) and it
    /// wasn't asked in the last hour. Otherwise the copy kept from the last
    /// time is read again, so that channels set since find their programs.
    /// Whatever asks, it isn't asked twice within the hour: after a read that
    /// failed, that failure is given again meanwhile. It is read with the key
    /// the device gives just then (the key changes daily), which no error or
    /// log carries.
    async fn silicondust_guide(&self, source: &SourceRow, scheduled: bool) -> anyhow::Result<PathBuf> {
        const HOUR: Duration = Duration::from_secs(3600);
        let kept = self.kept_guides.join(format!("{}.xml", source.id));
        let kept_age =
            tokio::fs::metadata(&kept).await.ok().and_then(|m| m.modified().ok()).and_then(|t| t.elapsed().ok());
        // Asked within the hour, and the error if that failed.
        let lately = self
            .silicondust_asked
            .lock()
            .get(&source.id)
            .filter(|(at, _)| at.elapsed() < HOUR)
            .map(|(_, failed)| failed.clone());
        let ask = lately.is_none()
            && if scheduled {
                source.guide_next.is_none_or(|t| now() >= t)
            } else {
                kept_age.is_none_or(|age| age >= HOUR)
            };
        if !ask {
            tokio::fs::create_dir_all(&self.downloads).await?;
            let path = self.downloads.join(format!("{}.xml", uuid::Uuid::new_v4().simple()));
            if tokio::fs::copy(&kept, &path).await.is_ok() {
                return Ok(path);
            }
            match lately {
                Some(Some(failed)) => bail!("{failed}"),
                Some(None) => bail!("SiliconDust's guide wasn't kept: it is asked for again within the hour"),
                // None kept (the cache was emptied): asked again.
                None => {}
            }
        }
        let asked: anyhow::Result<PathBuf> = async {
            let base = hdhomerun::base(&source.url).context("the HDHomeRun's address isn't one")?;
            let found = self.discover(&base).await?;
            let auth = found.auth.context("the HDHomeRun gave no key to read SiliconDust's guide with")?;
            let guide = self.silicondust.as_deref().context("SiliconDust's guide isn't read here")?;
            let url = hdhomerun::guide_url(guide, &auth).context("SiliconDust's guide address isn't one")?;
            self.download_guide(&url, source, &auth).await
        }
        .await;
        self.silicondust_asked
            .lock()
            .insert(source.id, (Instant::now(), asked.as_ref().err().map(|e| format!("{e:#}"))));
        // Asked again a day on, or in an hour after it failed, whatever the
        // guide turns out to hold.
        let next = now() + if asked.is_ok() { hdhomerun::next_guide_in() } else { 3600 };
        sqlx::query("UPDATE live_sources SET guide_next = ? WHERE id = ?")
            .bind(next)
            .bind(source.id)
            .execute(&self.db.write)
            .await?;
        if let Ok(path) = &asked {
            let _ = tokio::fs::create_dir_all(&self.kept_guides).await;
            if let Err(err) = tokio::fs::copy(path, &kept).await {
                tracing::warn!(source = source.id, "keeping SiliconDust's guide failed: {err}");
            }
        }
        asked
    }

    /// The guide at `url` (or a file on this computer) in a file to read;
    /// `secret`, a key the address carries besides the source's password,
    /// is kept out of errors too.
    async fn download_guide(&self, url: &str, source: &SourceRow, secret: &str) -> anyhow::Result<PathBuf> {
        let hide = |text: String| redact(&redact(&text, &source.password), secret);
        use tokio::io::AsyncWriteExt;
        tokio::fs::create_dir_all(&self.downloads).await?;
        let path = self.downloads.join(format!("{}.xml", uuid::Uuid::new_v4().simple()));
        if let Some(local) = guide_file(url) {
            // Also one a playlist named before playlists' guides had to be
            // web addresses: a file of a guide's size on this computer, not
            // a device or a pipe, which would never end.
            let local = local?;
            let meta =
                tokio::fs::metadata(&local).await.with_context(|| format!("{} can't be read", local.display()))?;
            anyhow::ensure!(meta.is_file(), "{} isn't a file", local.display());
            anyhow::ensure!(meta.len() <= MAX_GUIDE_BYTES, "the guide is larger than {} GB", MAX_GUIDE_BYTES >> 30);
            if let Err(err) = tokio::fs::copy(&local, &path).await {
                let _ = tokio::fs::remove_file(&path).await;
                return Err(err).with_context(|| format!("{} can't be read", local.display()));
            }
            return Ok(path);
        }
        let mut req = self.http.get(url).timeout(Duration::from_secs(15 * 60));
        if !source.user_agent.is_empty() {
            req = req.header(reqwest::header::USER_AGENT, &source.user_agent);
        }
        let mut resp = req.send().await.map_err(|e| anyhow::anyhow!("{}", hide(describe(&e))))?;
        if !resp.status().is_success() {
            bail!("the guide's server answered {}", resp.status());
        }
        let mut file = tokio::fs::File::create(&path).await?;
        let written: anyhow::Result<()> = async {
            let mut written = 0u64;
            while let Some(chunk) = resp.chunk().await.map_err(|e| anyhow::anyhow!("{}", hide(describe(&e))))? {
                written += chunk.len() as u64;
                anyhow::ensure!(written <= MAX_GUIDE_BYTES, "the guide is larger than {} GB", MAX_GUIDE_BYTES >> 30);
                file.write_all(&chunk).await?;
            }
            Ok(file.flush().await?)
        }
        .await;
        // A guide that broke off, or was too large, leaves nothing behind.
        if let Err(err) = written {
            drop(file);
            let _ = tokio::fs::remove_file(&path).await;
            return Err(err);
        }
        Ok(path)
    }

    // ----------------------------------------------------------- channels

    /// Channels of `source` (every source's when `None`) its list has now;
    /// hidden ones too when `hidden`. Enabled sources' only. From the
    /// database: [`Self::lineup`] keeps them.
    pub(crate) async fn channel_rows(&self, source: Option<i64>, hidden: bool) -> Result<Vec<ChannelRow>, AppError> {
        let sql = format!(
            "SELECT {CHANNEL_COLUMNS} FROM live_channels c JOIN live_sources s ON s.id = c.source_id \
             WHERE c.missing_since IS NULL AND s.enabled = 1 AND (?1 IS NULL OR c.source_id = ?1) \
             AND (?2 = 1 OR c.hidden = 0) ORDER BY c.source_id, c.position"
        );
        let mut rows: Vec<ChannelRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(source)
            .bind(hidden)
            .fetch_all(&self.db.read)
            .await
            .map_err(|e| AppError::Internal(e.into()))?;
        sort_channels(&mut rows);
        Ok(rows)
    }

    pub(crate) async fn channel_row(&self, id: i64) -> Result<ChannelRow, AppError> {
        let sql = format!(
            "SELECT {CHANNEL_COLUMNS} FROM live_channels c JOIN live_sources s ON s.id = c.source_id \
             WHERE c.id = ? AND c.missing_since IS NULL AND s.enabled = 1"
        );
        sqlx::query_as(sqlx::AssertSqlSafe(sql.as_str()))
            .bind(id)
            .fetch_optional(&self.db.read)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .ok_or_else(|| AppError::not_found(format!("channel {id} not found")))
    }

    /// The same channel on the other enabled sources, when its own and theirs
    /// have `failover`: their channels with the same guide channel (as
    /// [`ChannelRow::guide_key`] finds it), hidden ones too (an administrator
    /// hides the copies to list a channel once), but not offline ones. A
    /// channel without a guide channel has none. From the lineup kept.
    pub(crate) async fn twins(&self, channel: &ChannelRow) -> Result<Vec<ChannelRow>, AppError> {
        Ok(self.lineup().await?.twins(channel).into_iter().cloned().collect())
    }

    /// The channel's source: its connection limit and user agent.
    pub(crate) async fn source_of(&self, channel: &ChannelRow) -> Result<SourceOf, AppError> {
        let s = self.source_row(channel.source_id).await?;
        let device = s.kind() == SourceKind::Hdhomerun;
        let agent = channel.user_agent.clone().filter(|a| !a.is_empty()).unwrap_or(s.user_agent);
        Ok(SourceOf { name: s.name, max_connections: s.max_connections, user_agent: agent, device })
    }

    async fn favorites(&self, user_id: i64) -> Result<HashSet<i64>, AppError> {
        Ok(sqlx::query_scalar::<_, i64>("SELECT channel_id FROM live_favorites WHERE user_id = ?")
            .bind(user_id)
            .fetch_all(&self.db.read)
            .await
            .map_err(|e| AppError::Internal(e.into()))?
            .into_iter()
            .collect())
    }

    /// The lineup, read again when something changed since it was last.
    pub(crate) async fn lineup(&self) -> Result<Arc<Lineup>, AppError> {
        if let Some(lineup) = self.lineup.lock().clone() {
            return Ok(lineup);
        }
        let _one = self.reading_lineup.lock().await;
        // Read by whoever went first.
        if let Some(lineup) = self.lineup.lock().clone() {
            return Ok(lineup);
        }
        let generation = self.generation.load(Ordering::SeqCst);
        let rows = self.channel_rows(None, true).await?;
        let names = rows.iter().map(|c| c.display_name().to_lowercase()).collect();
        let hide_offline = self.settings().hide_offline;
        let shown: Vec<bool> = rows.iter().map(|c| !c.hidden && !(hide_offline && c.offline())).collect();
        let sources = self.source_rows().await.map_err(|e| AppError::Internal(e.into()))?;
        let sorted: HashSet<i64> = sources.iter().filter(|s| s.sort_groups).map(|s| s.id).collect();
        let failover: HashSet<i64> = sources.iter().filter(|s| s.failover).map(|s| s.id).collect();
        let mut groups: Vec<(i64, Group)> = Vec::new();
        let mut index: HashMap<&str, usize> = HashMap::new();
        for c in rows.iter().zip(&shown).filter(|(c, shown)| **shown && !c.group_name.is_empty()).map(|(c, _)| c) {
            let at = *index.entry(&c.group_name).or_insert_with(|| {
                groups.push((c.source_id, Group::new(&c.group_name)));
                groups.len() - 1
            });
            groups[at].1.count += 1;
        }
        let groups = arrange_groups(groups, |g| &g.name, &sorted);
        let guided =
            sqlx::query_as::<_, (i64, String)>("SELECT DISTINCT source_id, guide_id FROM live_programs WHERE stop > ?")
                .bind(now())
                .fetch_all(&self.db.read)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .into_iter()
                .collect();
        let source_uids = sources.into_iter().map(|s| (s.id, s.uid)).collect();
        let lineup = Arc::new(Lineup {
            rows,
            shown,
            names,
            groups,
            guided,
            source_uids,
            sorted,
            failover,
            search: Default::default(),
        });
        let mut kept = self.lineup.lock();
        // A change while it was read: this one is already out of date.
        if self.generation.load(Ordering::SeqCst) == generation {
            *kept = Some(lineup.clone());
        }
        Ok(lineup)
    }

    /// Programs between `from` and `to` of `channels`, by channel.
    async fn programs_of(
        &self,
        channels: &[&ChannelRow],
        from: i64,
        to: i64,
    ) -> Result<HashMap<i64, Vec<Program>>, AppError> {
        let mut wanted: HashMap<i64, HashSet<&str>> = HashMap::new();
        for c in channels {
            if let Some(key) = c.guide_key() {
                wanted.entry(c.source_id).or_default().insert(key);
            }
        }
        let rows: Vec<ProgramRow> = if wanted.values().map(HashSet::len).sum::<usize>() > 2000 {
            // Most of a lineup: one pass over the time asked for.
            sqlx::query_as("SELECT * FROM live_programs WHERE stop > ? AND start < ? ORDER BY start")
                .bind(from)
                .bind(to)
                .fetch_all(&self.db.read)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
        } else {
            // A page of channels: theirs only, by the table's key.
            let mut rows = Vec::new();
            for (source, keys) in &wanted {
                let keys: Vec<&str> = keys.iter().copied().collect();
                for batch in keys.chunks(500) {
                    let sql = format!(
                        "SELECT * FROM live_programs WHERE source_id = ? AND guide_id IN ({}) AND stop > ? AND start < ? \
                         ORDER BY start",
                        vec!["?"; batch.len()].join(", ")
                    );
                    let mut query = sqlx::query_as::<_, ProgramRow>(sqlx::AssertSqlSafe(sql.as_str())).bind(source);
                    for key in batch {
                        query = query.bind(*key);
                    }
                    rows.extend(
                        query
                            .bind(from)
                            .bind(to)
                            .fetch_all(&self.db.read)
                            .await
                            .map_err(|e| AppError::Internal(e.into()))?,
                    );
                }
            }
            rows
        };
        let mut by_key: HashMap<(i64, &str), Vec<&ProgramRow>> = HashMap::new();
        for r in &rows {
            by_key.entry((r.source_id, r.guide_id.as_str())).or_default().push(r);
        }
        let mut out = HashMap::new();
        for c in channels {
            if let Some(list) = c.guide_key().and_then(|k| by_key.get(&(c.source_id, k))) {
                out.insert(c.id, list.iter().map(|r| r.for_channel(c.id)).collect());
            }
        }
        Ok(out)
    }

    fn channel_out(
        c: &ChannelRow,
        source_uid: &str,
        favorites: &HashSet<i64>,
        programs: Option<&Vec<Program>>,
    ) -> Channel {
        let at = now();
        let mut upcoming = programs.into_iter().flatten().filter(|p| p.stop > at);
        let first = upcoming.next().cloned();
        let (now_on, next) = match first {
            Some(p) if p.start <= at => (Some(p), upcoming.next().cloned()),
            Some(p) => (None, Some(p)),
            None => (None, None),
        };
        Channel {
            id: c.id,
            source_id: c.source_id,
            source_uid: source_uid.to_owned(),
            name: c.display_name().to_owned(),
            number: c.display_number(),
            group: c.group_name.clone(),
            logo: logo_path(c),
            favorite: favorites.contains(&c.id),
            has_guide: programs.is_some_and(|p| !p.is_empty()),
            now: now_on,
            next,
        }
    }

    /// Channels as apps get them, with what's on now and next.
    async fn channels_out(&self, user: &AuthUser, rows: &[&ChannelRow]) -> Result<Vec<Channel>, AppError> {
        let favorites = self.favorites(user.id).await?;
        let mut programs = self.programs_of(rows, now(), now() + 12 * 3600).await?;
        self.mark_recordings(user.id, &mut programs).await?;
        let uids = self.source_uids().await?;
        Ok(rows
            .iter()
            .map(|c| {
                let uid = uids.get(&c.source_id).map_or("", String::as_str);
                Self::channel_out(c, uid, &favorites, programs.get(&c.id))
            })
            .collect())
    }

    /// How many channels are shown.
    pub async fn channel_count(&self) -> Result<usize, AppError> {
        Ok(self.lineup().await?.shown().count())
    }

    /// Every channel `user` sees, with what's on now and next.
    pub async fn channels(&self, user: &AuthUser) -> Result<Vec<Channel>, AppError> {
        let lineup = self.lineup().await?;
        let rows: Vec<&ChannelRow> = lineup.shown().collect();
        self.channels_out(user, &rows).await
    }

    pub async fn channel(&self, user: &AuthUser, id: i64) -> Result<Channel, AppError> {
        let row = self.channel_row(id).await?;
        if row.hidden {
            return Err(AppError::not_found(format!("channel {id} not found")));
        }
        self.channels_out(user, &[&row])
            .await?
            .pop()
            .ok_or_else(|| AppError::not_found(format!("channel {id} not found")))
    }

    /// The channel after channel `id` (`forward`), or before it, in its
    /// group as the guide lists it, round at the group's ends: channel up
    /// and down where no player keeps an order of its own (a cast to a
    /// Google Cast or AirPlay device). `None` when `id` isn't shown, or
    /// is its group's only channel.
    pub async fn beside(&self, id: i64, forward: bool) -> Result<Option<i64>, AppError> {
        let lineup = self.lineup().await?;
        let Some(group) = lineup.shown().find(|c| c.id == id).map(|c| c.group_name.clone()) else {
            return Ok(None);
        };
        let ids: Vec<i64> = lineup.shown().filter(|c| c.group_name == group).map(|c| c.id).collect();
        Ok(beside_in(&ids, id, forward))
    }

    /// The groups `user` sees, and how many channels in all, marked and watched lately.
    pub async fn groups(&self, user: &AuthUser) -> Result<Groups, AppError> {
        let lineup = self.lineup().await?;
        let favorites = self.favorites(user.id).await?;
        let shown: HashSet<i64> = lineup.shown().map(|c| c.id).collect();
        Ok(Groups {
            total: shown.len(),
            favorites: favorites.iter().filter(|id| shown.contains(id)).count(),
            recent: self.recent(user, RECENT).await?.len(),
            groups: lineup.groups.clone(),
        })
    }

    /// A page of the channels of `category` that match `search` (a name, a
    /// number's beginning, or the title of what's on): `limit` from
    /// `offset`, or the page with channel `around` in it.
    pub async fn browse(
        &self,
        user: &AuthUser,
        category: &Category,
        search: &str,
        offset: usize,
        limit: usize,
        around: Option<i64>,
    ) -> Result<ChannelPage, AppError> {
        let lineup = self.lineup().await?;
        let search = search.trim().to_lowercase();
        let airing = if search.is_empty() { HashSet::new() } else { self.airing_titled(&search).await? };
        // By name: as typed, its words in any order, words read as others.
        // On a thread of its own: the first search of a lineup reads its names.
        let found = if search.is_empty() {
            HashMap::new()
        } else {
            let (lineup, search) = (lineup.clone(), search.clone());
            tokio::task::spawn_blocking(move || lineup.find(&search))
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("searching the lineup: {e}")))?
        };
        let by_number_or_airing = |c: &ChannelRow| {
            c.display_number().is_some_and(|n| n.starts_with(&search))
                || c.guide_key().is_some_and(|k| airing.contains(&(c.source_id, k.to_owned())))
        };
        let only_alike = |c: &ChannelRow| {
            matches!(found.get(&c.id), Some(crate::search::Found::Alike(_))) && !by_number_or_airing(c)
        };
        let matches = |i: usize, c: &ChannelRow| {
            search.is_empty()
                || lineup.names[i].contains(&search)
                || found.contains_key(&c.id)
                || by_number_or_airing(c)
        };
        let mut listed: Vec<&ChannelRow> = match category {
            Category::Recent => {
                let by_id: HashMap<i64, usize> = lineup.rows.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
                self.recent(user, RECENT)
                    .await?
                    .into_iter()
                    .filter_map(|id| by_id.get(&id).copied())
                    .filter(|&i| lineup.shown[i] && matches(i, &lineup.rows[i]))
                    .map(|i| &lineup.rows[i])
                    .collect()
            }
            _ => {
                let favorites =
                    if *category == Category::Favorites { self.favorites(user.id).await? } else { HashSet::new() };
                lineup
                    .rows
                    .iter()
                    .enumerate()
                    .filter(|&(i, _)| lineup.shown[i])
                    .filter(|(_, c)| match category {
                        Category::Favorites => favorites.contains(&c.id),
                        Category::Group(name) => c.group_name == *name,
                        _ => true,
                    })
                    .filter(|&(i, c)| matches(i, c))
                    .map(|(_, c)| c)
                    .collect()
            }
        };
        // Names only alike to the search (nothing was found by its words)
        // give way to channels found by number or by what's on.
        if listed.iter().any(|c| !only_alike(c)) {
            listed.retain(|c| !only_alike(c));
        }
        // Found ones come closest first, the lineup's order among equals:
        // by name as typed, then by number or what's on, then by words read
        // as others, then alike; recent ones stay in the order they were watched.
        if !search.is_empty() && *category != Category::Recent {
            use crate::search::Found;
            listed.sort_by_cached_key(|c| {
                let how = match found.get(&c.id) {
                    Some(Found::AsTyped) => (0, std::cmp::Reverse(0)),
                    None => (1, std::cmp::Reverse(0)),
                    Some(Found::Corrected(close)) => (2, *close),
                    Some(Found::Alike(close)) => (3, *close),
                };
                (channel_rank(&search, c.display_name(), c.display_number().as_deref()), how)
            });
        }
        let limit = limit.clamp(1, MAX_PAGE);
        let offset = match around.and_then(|id| listed.iter().position(|c| c.id == id)) {
            Some(at) => at / limit * limit,
            None => offset.min(listed.len()),
        };
        let page = &listed[offset..(offset + limit).min(listed.len())];
        Ok(ChannelPage { total: listed.len(), offset, channels: self.channels_out(user, page).await? })
    }

    /// The guide channels (by source) airing a program whose title has `search` in it.
    /// Titles are compared as search compares names ([`crate::search::text::finds`]):
    /// "lakeside games" finds "Winter Games - Lakeside 2020".
    /// The titles are read and folded once a minute at most, not with every
    /// search: a guide has thousands of channels, and search asks as people type.
    async fn airing_titled(&self, search: &str) -> Result<HashSet<(i64, String)>, AppError> {
        let at = now();
        let generation = self.generation.load(Ordering::SeqCst);
        let kept = self.airing.lock().clone().filter(|a| a.generation == generation && at - a.read_at < 60);
        let airing = match kept {
            Some(airing) => airing,
            None => {
                let rows = sqlx::query_as::<_, (i64, String, i64, i64, String)>(
                    "SELECT source_id, guide_id, start, stop, title FROM live_programs WHERE start <= ? AND stop > ?",
                )
                .bind(at + 60)
                .bind(at)
                .fetch_all(&self.db.read)
                .await
                .map_err(|e| AppError::Internal(e.into()))?;
                let programs = tokio::task::spawn_blocking(move || {
                    rows.into_iter()
                        .map(|(source_id, guide_id, start, stop, title)| AiringProgram {
                            source_id,
                            guide_id,
                            start,
                            stop,
                            title: crate::search::text::fold(&title).into_boxed_str(),
                        })
                        .collect()
                })
                .await
                .map_err(|e| AppError::Internal(anyhow::anyhow!("reading what's on: {e}")))?;
                let airing = Arc::new(Airing { read_at: at, generation, programs });
                *self.airing.lock() = Some(airing.clone());
                airing
            }
        };
        let search = crate::search::text::Finder::new(search);
        Ok(airing
            .programs
            .iter()
            .filter(|p| p.start <= at && p.stop > at && search.finds_folded(&p.title))
            .map(|p| (p.source_id, p.guide_id.clone()))
            .collect())
    }

    /// The channels `user` watched last, newest first.
    pub async fn recent(&self, user: &AuthUser, limit: i64) -> Result<Vec<i64>, AppError> {
        sqlx::query_scalar(
            "SELECT w.channel_id FROM live_watched w JOIN live_channels c ON c.id = w.channel_id \
             WHERE w.user_id = ? AND c.hidden = 0 AND c.missing_since IS NULL ORDER BY w.watched_at DESC LIMIT ?",
        )
        .bind(user.id)
        .bind(limit)
        .fetch_all(&self.db.read)
        .await
        .map_err(|e| AppError::Internal(e.into()))
    }

    pub(crate) async fn watched(&self, user_id: i64, channel_id: i64) {
        let _ = sqlx::query(
            "INSERT INTO live_watched (user_id, channel_id, watched_at) VALUES (?, ?, ?) \
             ON CONFLICT(user_id, channel_id) DO UPDATE SET watched_at = excluded.watched_at",
        )
        .bind(user_id)
        .bind(channel_id)
        .bind(now())
        .execute(&self.db.write)
        .await;
    }

    pub async fn set_favorite(&self, user: &AuthUser, id: i64, favorite: bool) -> Result<(), AppError> {
        self.channel_row(id).await?;
        let query = if favorite {
            sqlx::query("INSERT OR IGNORE INTO live_favorites (user_id, channel_id, added_at) VALUES (?, ?, ?)")
                .bind(user.id)
                .bind(id)
                .bind(now())
        } else {
            sqlx::query("DELETE FROM live_favorites WHERE user_id = ? AND channel_id = ?").bind(user.id).bind(id)
        };
        query.execute(&self.db.write).await.map_err(|e| AppError::Internal(e.into()))?;
        Ok(())
    }

    /// The guide from `from` to `to` (at most two days) for channels `ids`
    /// (every channel `user` sees when `None`).
    pub async fn guide(
        &self,
        user: &AuthUser,
        from: i64,
        to: i64,
        ids: Option<&HashSet<i64>>,
    ) -> Result<Guide, AppError> {
        if to <= from || to - from > 2 * 86_400 {
            return Err(AppError::bad_request("the guide is asked for two days at most, `to` after `from`"));
        }
        let lineup = self.lineup().await?;
        let rows: Vec<&ChannelRow> = lineup.shown().filter(|c| ids.is_none_or(|ids| ids.contains(&c.id))).collect();
        let mut programs = self.programs_of(&rows, from, to).await?;
        self.mark_recordings(user.id, &mut programs).await?;
        Ok(Guide { from, to, programs })
    }

    pub async fn admin_channels(&self, source: Option<i64>) -> Result<Vec<AdminChannel>, AppError> {
        let lineup = self.lineup().await?;
        let rows = lineup.rows.iter().filter(|c| source.is_none_or(|s| c.source_id == s));
        Ok(rows.map(|c| Self::admin_channel(&lineup, c)).collect())
    }

    /// The lineup's channels `filter` keeps (hidden ones too), by index.
    fn admin_matching<'a>(lineup: &'a Lineup, filter: &LineupFilter) -> impl Iterator<Item = &'a ChannelRow> {
        let search = filter.q.as_deref().unwrap_or("").trim().to_lowercase();
        lineup.rows.iter().enumerate().filter_map(move |(i, c)| {
            let keep = filter.source_id.is_none_or(|s| c.source_id == s)
                && filter.group.as_ref().is_none_or(|g| c.group_name == *g)
                && match filter.state {
                    LineupState::All => true,
                    LineupState::Shown => !c.hidden,
                    LineupState::Hidden => c.hidden,
                    LineupState::NoGuide => !lineup.has_guide(c),
                    LineupState::Offline => c.offline(),
                }
                && (search.is_empty()
                    || lineup.names[i].contains(&search)
                    || c.name.to_lowercase().contains(&search)
                    || c.display_number().is_some_and(|n| n.starts_with(&search)));
            keep.then_some(c)
        })
    }

    /// A page of the lineup as administrators see it, `filter` applied.
    pub async fn admin_page(&self, filter: &LineupFilter, offset: usize, limit: usize) -> Result<AdminPage, AppError> {
        let lineup = self.lineup().await?;
        let matching: Vec<&ChannelRow> = Self::admin_matching(&lineup, filter).collect();
        let offset = offset.min(matching.len());
        let end = (offset + limit.clamp(1, MAX_PAGE)).min(matching.len());
        Ok(AdminPage {
            total: matching.len(),
            hidden: matching.iter().filter(|c| c.hidden).count(),
            offset,
            channels: matching[offset..end].iter().map(|c| Self::admin_channel(&lineup, c)).collect(),
        })
    }

    /// The ids of every channel `filter` keeps.
    pub async fn admin_ids(&self, filter: &LineupFilter) -> Result<Vec<i64>, AppError> {
        Ok(Self::admin_matching(&*self.lineup().await?, filter).map(|c| c.id).collect())
    }

    fn admin_channel(lineup: &Lineup, c: &ChannelRow) -> AdminChannel {
        AdminChannel {
            id: c.id,
            source_id: c.source_id,
            name: c.display_name().to_owned(),
            number: c.display_number(),
            group: c.group_name.clone(),
            logo: logo_path(c),
            guide_id: c.guide_key().unwrap_or_default().to_owned(),
            has_guide: lineup.has_guide(c),
            hidden: c.hidden,
            source_name: c.name.clone(),
            source_number: c.number.clone(),
            source_guide_id: c.guide_id.clone(),
            matched_guide_id: c.matched_guide_id.clone(),
            custom_name: c.custom_name.clone(),
            custom_number: c.custom_number.clone(),
            custom_guide_id: c.custom_guide_id.clone(),
            offline: c.offline(),
            offline_since: c.offline_since,
        }
    }

    /// Every group, hidden channels' too, with how many of each are hidden.
    pub async fn admin_groups(&self) -> Result<Vec<AdminGroup>, AppError> {
        let lineup = self.lineup().await?;
        let mut groups: Vec<(i64, AdminGroup)> = Vec::new();
        let mut index: HashMap<&str, usize> = HashMap::new();
        for c in &lineup.rows {
            let at = *index.entry(&c.group_name).or_insert_with(|| {
                groups.push((c.source_id, AdminGroup { group: Group::new(&c.group_name), hidden: 0, offline: 0 }));
                groups.len() - 1
            });
            let group = &mut groups[at].1;
            group.group.count += 1;
            group.hidden += usize::from(c.hidden);
            group.offline += usize::from(c.offline());
        }
        Ok(arrange_groups(groups, |g| &g.group.name, &lineup.sorted))
    }

    /// The channels in groups `names`, hidden ones too.
    pub async fn group_channels(&self, names: &[String]) -> Result<Vec<i64>, AppError> {
        let names: HashSet<&str> = names.iter().map(String::as_str).collect();
        Ok(self.lineup().await?.rows.iter().filter(|c| names.contains(c.group_name.as_str())).map(|c| c.id).collect())
    }

    /// Changes channels `ids` as `patch` says.
    pub async fn patch_channels(self: &Arc<Self>, ids: &[i64], patch: &ChannelPatch) -> Result<(), AppError> {
        if ids.is_empty() {
            return Ok(());
        }
        let clean = |v: &Option<String>| v.as_ref().map(|s| s.trim().to_owned()).map(|s| (!s.is_empty()).then_some(s));
        let (name, number, guide) = (clean(&patch.name), clean(&patch.number), clean(&patch.guide_id));
        let mut sets = Vec::new();
        if patch.hidden.is_some() {
            sets.push("hidden = ?");
        }
        if name.is_some() {
            sets.push("custom_name = ?");
        }
        if number.is_some() {
            sets.push("custom_number = ?");
        }
        if guide.is_some() {
            sets.push("custom_guide_id = ?");
        }
        if sets.is_empty() {
            return Ok(());
        }
        let mut tx = self.db.write.begin().await.map_err(|e| AppError::Internal(e.into()))?;
        // Whole groups run to thousands of channels: hundreds per statement.
        for batch in ids.chunks(500) {
            let sql = format!(
                "UPDATE live_channels SET {} WHERE id IN ({})",
                sets.join(", "),
                vec!["?"; batch.len()].join(", ")
            );
            let mut q = sqlx::query(sqlx::AssertSqlSafe(sql.as_str()));
            if let Some(hidden) = patch.hidden {
                q = q.bind(hidden);
            }
            for value in [&name, &number, &guide].into_iter().flatten() {
                q = q.bind(value.clone());
            }
            for id in batch {
                q = q.bind(id);
            }
            q.execute(&mut *tx).await.map_err(|e| AppError::Internal(e.into()))?;
        }
        tx.commit().await.map_err(|e| AppError::Internal(e.into()))?;
        if patch.hidden == Some(true) {
            for id in ids {
                self.tuners.hide_channel(*id);
            }
        }
        self.changed();
        // A guide channel, or a name the guide may know, that the last read
        // left out: in the background, as the lineup is read again for it.
        if guide.is_some() || name.is_some() {
            let (this, ids, guide_set, renamed) = (self.clone(), ids.to_vec(), guide.is_some(), name.is_some());
            tokio::spawn(async move {
                if let Err(err) = this.read_guides_wanted(&ids, guide_set, renamed).await {
                    tracing::warn!("reading the guides of channels set again failed: {err}");
                }
            });
        }
        Ok(())
    }

    // ----------------------------------------------------------- pictures

    /// A channel's logo, downloaded the first time (and again once a week).
    pub async fn logo(&self, id: i64) -> Result<PathBuf, AppError> {
        let row = self.channel_row(id).await?;
        if row.logo_url.is_empty() {
            return Err(AppError::not_found("the channel has no logo"));
        }
        self.picture(&row.logo_url, true).await
    }

    /// A program's picture, downloaded the first time (and again once a week).
    pub async fn program_image(&self, channel: i64, start: i64) -> Result<PathBuf, AppError> {
        let row = self.channel_row(channel).await?;
        let key = row.guide_key().ok_or_else(|| AppError::not_found("the channel has no guide"))?;
        let url: Option<String> =
            sqlx::query_scalar("SELECT image FROM live_programs WHERE source_id = ? AND guide_id = ? AND start = ?")
                .bind(row.source_id)
                .bind(key)
                .bind(start)
                .fetch_optional(&self.db.read)
                .await
                .map_err(|e| AppError::Internal(e.into()))?
                .flatten();
        self.picture(&url.ok_or_else(|| AppError::not_found("the program has no picture"))?, false).await
    }

    /// The picture at `url`, kept on this server: downloaded the first time
    /// and once [`PICTURE_FRESH`] old (the one kept still served when that
    /// fails). A `logo` is made small enough ([`LOGO_SIDE`]), and light
    /// where it was drawn dark on nothing ([`lightened`]).
    async fn picture(&self, url: &str, logo: bool) -> Result<PathBuf, AppError> {
        // Logos are kept apart from those kept before they were made fit.
        let key = if logo { format!("logo\n{url}") } else { url.to_owned() };
        let hash = hex::encode(&Sha256::digest(key.as_bytes())[..16]);
        let dir = self.pictures.join(&hash[..2]);
        let kept = PICTURE_EXTS.iter().map(|ext| dir.join(format!("{hash}.{ext}"))).find(|p| p.is_file());
        let fresh = |p: &PathBuf| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age < PICTURE_FRESH))
        };
        if let Some(path) = &kept
            && fresh(path)
        {
            return Ok(path.clone());
        }
        if self.failed_pictures.lock().get(url).is_some_and(|t| t.elapsed() < PICTURE_RETRY) {
            return kept.ok_or_else(|| AppError::not_found("the picture can't be downloaded"));
        }
        let fetched = async {
            if !(url.starts_with("http://") || url.starts_with("https://")) {
                bail!("not a web address");
            }
            let bytes = self.download(url, "", if logo { MAX_LOGO_BYTES } else { MAX_PICTURE_BYTES }).await?;
            // SVG isn't served: a picture opened from this server's address
            // must not run scripts there.
            let mut ext = crate::store::picture_ext(&bytes).context("not a picture")?;
            let mut bytes = bytes;
            if logo {
                // One that can't be read here is kept as it came: the apps may.
                let given = bytes.clone();
                if let Ok(Some(png)) = crate::util::blocking(move || made_fit(&given)).await {
                    (bytes, ext) = (png, "png");
                }
            }
            tokio::fs::create_dir_all(&dir).await?;
            let path = dir.join(format!("{hash}.{ext}"));
            let tmp = dir.join(format!(".{hash}.tmp"));
            tokio::fs::write(&tmp, &bytes).await?;
            tokio::fs::rename(&tmp, &path).await?;
            // One kept before in another format goes.
            if let Some(old) = kept.as_ref().filter(|old| **old != path) {
                let _ = tokio::fs::remove_file(old).await;
            }
            Ok::<_, anyhow::Error>(path)
        };
        let failed = match tokio::time::timeout(Duration::from_secs(20), fetched).await {
            Ok(Ok(path)) => return Ok(path),
            Ok(Err(err)) => {
                // Not its address, which may carry the provider's password.
                tracing::debug!("live TV picture not downloaded: {err:#}");
                "the picture can't be downloaded"
            }
            Err(_) => "the picture took too long to download",
        };
        self.failed_pictures.lock().insert(url.to_owned(), Instant::now());
        kept.ok_or_else(|| AppError::not_found(failed))
    }
}

/// What a channel's logo is made into: changed, the apps' copies are
/// asked for again (their addresses change).
const LOGO_MAKING: &str = "2";

/// The address of a channel's logo, if it has one: `?v=` changes with its
/// provider's address and [`LOGO_MAKING`], so apps never keep an old one.
fn logo_path(c: &ChannelRow) -> Option<String> {
    if c.logo_url.is_empty() {
        return None;
    }
    let version = Sha256::digest(format!("{LOGO_MAKING}\n{}", c.logo_url).as_bytes());
    Some(format!("/api/live/channels/{}/logo?v={}", c.id, hex::encode(&version[..4])))
}

/// The formats a picture is kept in.
const PICTURE_EXTS: [&str; 4] = ["png", "jpg", "webp", "gif"];

/// A logo as it's kept, when it isn't as it came: no larger than
/// [`LOGO_SIDE`] either way, and [`lightened`] where it was drawn dark.
fn made_fit(bytes: &[u8]) -> anyhow::Result<Option<Vec<u8>>> {
    let img = crate::images::decode(bytes)?;
    let big = img.width() > LOGO_SIDE || img.height() > LOGO_SIDE;
    let img = if big { img.resize(LOGO_SIDE, LOGO_SIDE, image::imageops::FilterType::Triangle) } else { img };
    let img = match lightened(&img) {
        Some(light) => image::DynamicImage::ImageRgba8(light),
        None if big => img,
        None => return Ok(None),
    };
    let mut png = Vec::new();
    if img.color().has_alpha() {
        img.to_rgba8().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    } else {
        img.to_rgb8().write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)?;
    }
    Ok(Some(png))
}

/// A logo drawn dark on nothing (black lettering, a navy badge) is lost on
/// the apps' dark screens: its lightness is turned around, black becoming
/// white and navy light blue, colors keeping their hue. `None` for any
/// other logo: one on a background of its own already shows.
fn lightened(img: &image::DynamicImage) -> Option<image::RgbaImage> {
    if !img.color().has_alpha() {
        return None;
    }
    let mut rgba = img.to_rgba8();
    // Judged on a small copy: as cheap whatever the logo's size.
    let sample = image::imageops::thumbnail(&rgba, 64, 64);
    let (mut clear, mut solid, mut dark) = (0usize, 0usize, 0usize);
    for p in sample.pixels() {
        match p[3] {
            0..32 => clear += 1,
            32..160 => {}
            _ => {
                solid += 1;
                // Dim and with no bright channel: a strong red isn't dark on black.
                let luma = 0.2126 * f32::from(p[0]) + 0.7152 * f32::from(p[1]) + 0.0722 * f32::from(p[2]);
                if luma < 0.3 * 255.0 && p[0].max(p[1]).max(p[2]) < 140 {
                    dark += 1;
                }
            }
        }
    }
    let total = sample.pixels().len();
    // A tenth of it see-through, and most of what shows dark.
    if clear * 10 < total || solid == 0 || dark * 10 < solid * 7 {
        return None;
    }
    for p in rgba.pixels_mut() {
        // Lightness turned around with hue and saturation kept: each channel
        // moves by 255 − max − min (HSL keeps its chroma).
        let (max, min) = (p[0].max(p[1]).max(p[2]), p[0].min(p[1]).min(p[2]));
        let shift = 255 - i16::from(max) - i16::from(min);
        for c in &mut p.0[..3] {
            *c = (i16::from(*c) + shift).clamp(0, 255) as u8;
        }
    }
    Some(rgba)
}

/// What tuning a channel needs of its source ([`LiveTv::source_of`]).
pub(crate) struct SourceOf {
    pub name: String,
    pub max_connections: i64,
    pub user_agent: String,
    /// An HDHomeRun's ([`hdhomerun`]).
    pub device: bool,
}

struct Listed {
    entries: Vec<m3u::Entry>,
    guide_url: Option<String>,
    account: Option<xtream::Account>,
    device: Option<hdhomerun::Device>,
}

/// Channels in their order: by number where they have one (numerically),
/// then as their sources list them.
fn sort_channels(rows: &mut [ChannelRow]) {
    let key = |c: &ChannelRow| {
        let number = c.display_number().and_then(|n| n.trim().parse::<f64>().ok());
        (number.is_none(), number.unwrap_or(0.0), c.source_id, c.position)
    };
    rows.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
}

/// How closely a channel named `name` answers a search for `search`, best
/// first: its number in full, then by name as titles are
/// ([`crate::search::match_rank`], a region before the name not counting),
/// then those found by their number's beginning or by what's on.
fn channel_rank(search: &str, name: &str, number: Option<&str>) -> u8 {
    if number.is_some_and(|n| n.trim().eq_ignore_ascii_case(search)) {
        return 0;
    }
    if !name.to_lowercase().contains(search) {
        return 4;
    }
    let rank = crate::search::match_rank(search, name);
    split_region(name).map_or(rank, |(_, rest)| rank.min(crate::search::match_rank(search, rest)))
}

/// Groups as every list shows them, in the order they first come in the
/// lineup, each with the source it first comes from. A source that says so
/// (`sort_groups`) has its groups A to Z in the places they take; the
/// others' stay where they are. A to Z reads past a name's leading marks
/// ("|UK| Sport" with "UK| News") and takes numbers as numbers ("Sports 2"
/// before "Sports 10").
fn arrange_groups<T>(groups: Vec<(i64, T)>, name: impl Fn(&T) -> &str, sorted: &HashSet<i64>) -> Vec<T> {
    let mut order: Vec<usize> = (0..groups.len()).collect();
    for source in sorted {
        let places: Vec<usize> = (0..groups.len()).filter(|&at| groups[at].0 == *source).collect();
        let mut by_name = places.clone();
        by_name.sort_by_cached_key(|&at| {
            let name = name(&groups[at].1).trim_start_matches(|c: char| !c.is_alphanumeric());
            (crate::library::parse::natural_key(name), at)
        });
        for (place, at) in places.into_iter().zip(by_name) {
            order[place] = at;
        }
    }
    let mut groups: Vec<Option<T>> = groups.into_iter().map(|(_, group)| Some(group)).collect();
    order.into_iter().filter_map(|at| groups[at].take()).collect()
}

/// A group name's region and the rest, when it begins with one the way
/// providers write them: "UK| Sport", "|UK| Sport", "UK: Sport", "[UK] Sport".
fn split_region(name: &str) -> Option<(&str, &str)> {
    let name = name.trim().trim_start_matches('|').trim_start();
    let (region, rest) = if let Some(inner) = name.strip_prefix('[') {
        inner.split_once(']')?
    } else if let Some(split) = name.split_once('|') {
        split
    } else {
        // A colon only after a short code ("UK:", not "Live: Sport").
        name.split_once(':').filter(|(r, _)| r.len() <= 4 && r.chars().all(|c| c.is_ascii_uppercase()))?
    };
    let (region, rest) = (region.trim(), rest.trim().trim_start_matches(['|', ':', '-']).trim());
    (!region.is_empty() && region.chars().count() <= 16 && !rest.is_empty()).then_some((region, rest))
}

/// A source's address as it is kept: an Xtream server's base, an
/// HDHomeRun's `http://host/`, a playlist's as typed.
fn source_url(input: &SourceInput) -> String {
    match input.kind {
        SourceKind::Xtream => xtream::base(&input.url),
        SourceKind::Hdhomerun => hdhomerun::base(&input.url).map(String::from).unwrap_or_default(),
        SourceKind::M3u => input.url.trim().to_owned(),
    }
}

/// Has the channels of source `id` that are listed at another address now
/// (a playlist names a channel by it: a new password or domain changes them
/// all) go on as the channels they were, with who likes them, what they are
/// set to and the recordings scheduled on them: a new one of the same name,
/// guide id and group as one no longer listed takes its place, in order
/// where several are alike.
async fn keep_moved_channels(tx: &mut sqlx::SqliteConnection, id: i64, listed: &[m3u::Entry]) -> sqlx::Result<()> {
    let known: Vec<(i64, String, String, String, String)> = sqlx::query_as(
        "SELECT id, key, name, guide_id, group_name FROM live_channels WHERE source_id = ? \
         ORDER BY missing_since IS NOT NULL, position",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    let still: HashSet<&str> = listed.iter().map(|e| e.key.as_str()).collect();
    let mut gone: HashMap<(&str, &str, &str), VecDeque<i64>> = HashMap::new();
    for (channel, key, name, guide_id, group) in &known {
        if !still.contains(key.as_str()) {
            gone.entry((name, guide_id, group)).or_default().push_back(*channel);
        }
    }
    if gone.is_empty() {
        return Ok(());
    }
    // One listed twice (an Xtream channel in two groups) is one channel.
    let mut seen: HashSet<&str> = known.iter().map(|(_, key, ..)| key.as_str()).collect();
    for e in listed {
        if !seen.insert(&e.key) {
            continue;
        }
        let alike = gone.get_mut(&(e.name.as_str(), e.guide_id.as_str(), e.group.as_str()));
        if let Some(channel) = alike.and_then(VecDeque::pop_front) {
            sqlx::query("UPDATE live_channels SET key = ? WHERE id = ?")
                .bind(&e.key)
                .bind(channel)
                .execute(&mut *tx)
                .await?;
        }
    }
    Ok(())
}

/// A short id for a new source: six hex digits, like those given to the
/// sources there were before ids.
fn new_source_uid() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..6].to_owned()
}

/// A provider's divider row rather than a channel: a name between runs of
/// marks ("##### UK SPORTS #####", "---- NEWS ----", "★★★ VIP ★★★").
fn is_divider(name: &str) -> bool {
    let name = name.trim();
    name.chars().take_while(|c| "#=*-~_+•●★☆✦━─|".contains(*c)).count() >= 3 || !name.chars().any(char::is_alphanumeric)
}

/// A guide's channels, as a source's channels are looked up in them.
struct GuideIndex<'a> {
    ids: HashSet<&'a str>,
    /// Those with programs in the window read.
    scheduled: &'a HashSet<String>,
    /// By [`loose_id`].
    loose: HashMap<String, &'a str>,
    /// By [`normalize`]d name, one with programs first: a channel found by
    /// its name has nothing to gain from one the guide has empty. Channels
    /// named alike only without their brackets (`ITV (London)`, `ITV
    /// (Granada)`) are a guess, and their name finds none.
    by_name: HashMap<String, &'a str>,
    /// By name as written (case aside), of those with programs: providers
    /// list a channel for each stream, named as the stream is, and two
    /// alike once compared may carry different programs.
    as_written: HashMap<String, &'a str>,
    /// By [`normalize_tagged`] name, of those with programs: a name whose
    /// bracketed words say which channel it is (`BBC One (Scotland)`) finds
    /// the one named with them (`BBC One Scotland`) before the one without.
    tagged: HashMap<String, &'a str>,
}

impl<'a> GuideIndex<'a> {
    fn new(channels: &'a [xmltv::GuideChannel], scheduled: &'a HashSet<String>) -> Self {
        let mut index = GuideIndex {
            ids: HashSet::new(),
            scheduled,
            loose: HashMap::new(),
            by_name: HashMap::new(),
            as_written: HashMap::new(),
            tagged: HashMap::new(),
        };
        let mut ambiguous = HashSet::new();
        for c in channels {
            index.ids.insert(&c.id);
            let loose = loose_id(&c.id);
            if !loose.is_empty() {
                match index.loose.get(&loose) {
                    Some(id) if *id != c.id => {
                        ambiguous.insert(loose);
                    }
                    Some(_) => {}
                    None => {
                        index.loose.insert(loose, &c.id);
                    }
                }
            }
        }
        let (with, without): (Vec<_>, Vec<_>) = channels.iter().partition(|c| scheduled.contains(&c.id));
        // The channels of each name, those with programs first, with their
        // names as [`Brackets::Weigh`] has them.
        let mut named: HashMap<String, Vec<(&'a str, String)>> = HashMap::new();
        for c in with.into_iter().chain(without) {
            for raw in &c.names {
                let name = normalize(raw);
                if name.is_empty() {
                    continue;
                }
                let found = named.entry(name).or_default();
                // Those without programs only where none has them.
                if found.first().is_none_or(|(id, _)| scheduled.contains(*id) == scheduled.contains(&c.id)) {
                    found.push((&c.id, compared_name(raw, Brackets::Weigh)));
                }
            }
            if scheduled.contains(&c.id) {
                // A name of nothing (`###`, an empty one) finds no channel.
                for name in c.names.iter().filter(|n| !normalize(n).is_empty()) {
                    index.as_written.entry(name.trim().to_lowercase()).or_insert(&c.id);
                }
                for name in c.names.iter().map(|n| normalize_tagged(n)).filter(|n| !n.is_empty()) {
                    index.tagged.entry(name).or_insert(&c.id);
                }
            }
        }
        // Named alike only once their brackets are left out (`ITV (London)`,
        // `ITV (Granada)`), two channels are a guess between them, unless one
        // is named without them (`BBC One HD`, beside `BBC One (Scotland)`).
        // A stream's quality (`HD`, `SD`) or [`STREAM_WORDS`] (`[Backup]`) are
        // the same channel.
        index.by_name = named
            .into_iter()
            .filter_map(|(name, found)| {
                let (first, tagged) = found.first()?;
                let one = found.iter().all(|(id, t)| id == first || t == tagged);
                let plain = || found.iter().find(|(_, t)| *t == name).map(|(id, _)| *id);
                if one { Some((name, *first)) } else { plain().map(|id| (name, id)) }
            })
            .collect();
        // Two guide channels written alike would be a guess between them.
        for loose in ambiguous {
            index.loose.remove(&loose);
        }
        index
    }

    /// The guide's channel with programs that a tuner's channel `number`
    /// (`5.1`) is named by, written as it is, when the guide has none under
    /// `number` as an id.
    fn by_number(&self, number: &str) -> Option<&'a str> {
        if self.scheduled.contains(number) {
            return None;
        }
        self.as_written.get(&number.trim().to_lowercase()).copied().filter(|found| *found != number)
    }

    /// The guide's channel for one whose source gives it `id` and `name`,
    /// when the guide has no programs under `id` as it is: `id` written
    /// otherwise (`Kika.de` for `KIKA.de`, `ARD-alpha.de` for
    /// `ARD.alpha.de`), else the channel of its name. One with programs is
    /// taken first: providers list many channels they have none for, under
    /// the ids their streams give.
    fn matching(&self, id: &str, name: &str) -> Option<&'a str> {
        if self.scheduled.contains(id) {
            return None;
        }
        let loose = loose_id(id);
        let by_id = if loose.is_empty() { None } else { self.loose.get(&loose).copied() };
        let by_name = || {
            let written = self.as_written.get(&name.trim().to_lowercase());
            let tagged = || self.tagged.get(&normalize_tagged(name));
            written.or_else(tagged).or_else(|| self.by_name.get(&normalize(name))).copied()
        };
        let found = match by_id {
            Some(found) if self.scheduled.contains(found) => Some(found),
            Some(found) => by_name().or(Some(found)),
            None => by_name(),
        };
        found.filter(|found| *found != id)
    }
}

/// A guide id as compared when it isn't found as it is: lower case, letters
/// and digits only. Sources and guides often write the same id in another
/// case or with other dots and dashes. Between two digits a separator stays,
/// as one dot: `21.1` and `2.11` are different channels.
fn loose_id(id: &str) -> String {
    let mut loose = String::with_capacity(id.len());
    let mut chars = id.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() {
            loose.extend(c.to_lowercase());
        } else if loose.ends_with(|p: char| p.is_ascii_digit()) && chars.peek().is_some_and(|n| n.is_ascii_digit()) {
            loose.push('.');
        }
    }
    loose
}

/// Words saying a stream's quality, not which channel it is: left out of a
/// name wherever they are (`ES| MTV HD`, `Sky Sports F1 1080p 50fps`).
const QUALITY_WORDS: &[&str] = &[
    "uhd", "fhd", "hd", "4k", "8k", "3840p", "2160p", "1080p", "1080i", "720p", "576p", "h264", "h265", "hevc",
    "50fps", "60fps",
];

/// Quality words that are words too (`Raw TV`, `SD Live`): left out only at
/// the end of a name, once the others are.
const LAST_QUALITY_WORDS: &[&str] = &["sd", "raw", "lq", "hq"];

/// Bracketed words that say which feed of a channel it is, not a tag:
/// kept, as numbers and `+` are (`HBO (East)`, `Channel 4 (+1)`).
const FEED_WORDS: &[&str] = &["east", "west", "pacific", "mountain", "central", "atlantic", "north", "south"];

/// Bracketed words saying which of a provider's streams of a channel it is,
/// not which channel: two guide channels named alike but for them
/// (`[Backup]`, `(VIP)`) are one when a name is matched.
const STREAM_WORDS: &[&str] = &["backup", "vip", "alt", "multi"];

/// Words that say more of a stream beside [`STREAM_WORDS`] (`[Multi Audio]`,
/// `(Multi-Sub)`), never alone.
const STREAM_DETAILS: &[&str] = &["audio", "sub", "subs"];

/// Countries and regions as providers write them in brackets (`Sky Sports
/// (UK)`): taken as the region written before a name (`UK| Sky Sports`), so a
/// name in brackets never finds another country's channel either. A closed
/// list, as most bracketed words are tags; `TV`, `FM` and the like are words
/// there, not the countries they could be.
const REGION_CODES: &[&str] = &[
    "uk", "us", "usa", "ca", "mx", "br", "ar", "cl", "co", "pe", "ve", "lat", "de", "at", "ch", "fr", "be", "nl", "lu",
    "es", "pt", "it", "pl", "ro", "gr", "tr", "cy", "ie", "se", "no", "dk", "fi", "is", "cz", "sk", "hu", "hr", "rs",
    "ba", "si", "mk", "al", "bg", "ua", "ru", "lt", "lv", "ee", "exyu", "au", "nz", "za", "ng", "eg", "ma", "dz", "tn",
    "sa", "ae", "qa", "kw", "il", "iq", "ir", "arb", "pk", "in", "bd", "ph", "id", "my", "th", "vn", "cn", "hk", "tw",
    "jp", "kr", "sg",
];

/// A channel name as compared with the guide's: accents and compatibility
/// letters folded (`ᴴᴰ` is `HD`), lower case, bracketed tags (`[LIVE]`,
/// `(backup)`, but not a feed: `(East)`, `(+1)`) and [`QUALITY_WORDS`] left
/// out, then [`LAST_QUALITY_WORDS`] at the end, then letters and digits only,
/// and a trailing quality said or not (`BBCOneHD`). A `+` against a number is
/// the feed that much later (`+1` is `plus1`, never the channel numbered 1),
/// and one ending the name is the word (`AMC+` isn't `AMC`). A region before the name
/// (`ES|`, `UK:`) stays, and one in brackets (`(UK)`, of [`REGION_CODES`])
/// goes before it, so that a name never finds another country's channel. A
/// name of nothing but tags and quality words stays as it is.
fn normalize(name: &str) -> String {
    compared_name(name, Brackets::Drop)
}

/// A channel name as [`normalize`] compares it, but with every bracketed word
/// kept where it is: `BBC One (Scotland)` is `BBC One Scotland`, and only
/// `BBC One` once compared without its tags.
fn normalize_tagged(name: &str) -> String {
    compared_name(name, Brackets::Keep)
}

/// What a compared name keeps of the words in its brackets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Brackets {
    /// A feed's, a shift's and Plus, as [`normalize`] compares a name; a
    /// region goes before the name.
    Drop,
    /// Every one, where it is, as [`normalize_tagged`] compares a name.
    Keep,
    /// Every one but those of [`STREAM_WORDS`] alone (`[Backup 2]`), a
    /// region before the name: as two guide channels named alike once their
    /// brackets are left out are weighed as one channel or two.
    Weigh,
}

fn compared_name(name: &str, brackets: Brackets) -> String {
    use unicode_normalization::UnicodeNormalization;
    use unicode_normalization::char::is_combining_mark;
    // Greek's sigma is written otherwise at a word's end, in small letters only.
    let folded: String = name
        .nfkd()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .map(|c| if c == 'ς' { 'σ' } else { c })
        .collect();
    // A `+` is a word of its own, and with the number it is written against,
    // the channel that much later (`+1`, `+24`).
    let mut spaced = String::with_capacity(folded.len() + 8);
    let mut chars = folded.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '+' if chars.peek().is_some_and(char::is_ascii_digit) => spaced.push_str(" plus"),
            '+' => spaced.push_str(" + "),
            c => spaced.push(c),
        }
    }
    let words = |text: &str| -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty()).map(str::to_owned).collect()
    };
    let (untagged, region) = without_tags(&spaced, brackets);
    let named = words(&untagged);
    let mut kept: Vec<&str> = Vec::new();
    let mut i = 0;
    while i < named.len() {
        // Written as two: `Full HD`, `H.265`.
        let pair = named.get(i + 1).map(|next| format!("{}{next}", named[i]));
        if matches!(pair.as_deref(), Some("fullhd" | "h264" | "h265")) {
            i += 2;
            continue;
        }
        if !QUALITY_WORDS.contains(&named[i].as_str()) {
            kept.push(&named[i]);
        } else if named.get(i + 1).is_some_and(|next| next == "+") {
            // `4K+`: the quality's own.
            i += 1;
        }
        i += 1;
    }
    while kept.last().is_some_and(|w| LAST_QUALITY_WORDS.contains(w)) {
        // `WWE Raw` is a name.
        if kept.ends_with(&["wwe", "raw"]) {
            break;
        }
        kept.pop();
    }
    // A `+` that ends the name is part of it (`AMC+` isn't `AMC`), as the
    // word is (`Sport1+`, `Sport 1 Plus`); within it, it only joins words
    // (`M+ Acción`, `Crime+Investigation`).
    let ends_with_plus = kept.len() > 1 && kept.last() == Some(&"+");
    kept.retain(|w| *w != "+");
    if ends_with_plus {
        kept.push("plus");
    }
    // A region in brackets comes first, as one written before the name does,
    // unless the name begins with it already (`UK: Sky One (UK)`).
    if let Some(region) = region.filter(|r| kept.first() != Some(r)) {
        kept.insert(0, region);
    }
    let mut s = kept.concat();
    if s.is_empty() {
        s = words(&folded).concat().replace('+', "");
    }
    for suffix in ["uhd", "fhd", "hd", "sd", "4k"] {
        if s.len() > suffix.len() + 1 && s.ends_with(suffix) {
            s.truncate(s.len() - suffix.len());
            break;
        }
    }
    s
}

/// `text` without what is between `[` and `]` or `(` and `)`, unless it
/// names a feed (a number alone, a shift such as `+1`, one of [`FEED_WORDS`]);
/// a bracket that isn't closed stays. With the first region in brackets, one
/// of [`REGION_CODES`], taken out of its place. [`Brackets`] says which
/// brackets' words stay where they are instead.
fn without_tags(text: &str, brackets: Brackets) -> (String, Option<&str>) {
    let mut region = None;
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(['[', '(']) {
        let close = if rest[at..].starts_with('[') { ']' } else { ')' };
        out.push_str(&rest[..at]);
        match rest[at..].find(close) {
            Some(end) => {
                let inside = &rest[at + 1..at + end];
                // A number alone (`[2]`), a shift (`(+1)`, by now `plus1`) or a
                // feed word; any other digit is a tag's (`(Backup 1)`, a date).
                let inner = inside.trim();
                let number = |text: &str| !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
                // A shift said with more words (`(+1 hour)`, `(Plus 1)`) is the
                // shift; `(+4K)` isn't one.
                let hours = inner.strip_prefix("plus").map(str::trim_start).and_then(|after| {
                    let digits = after.find(|c: char| !c.is_ascii_digit()).unwrap_or(after.len());
                    let whole = !after[digits..].starts_with(char::is_alphanumeric);
                    (digits > 0 && whole).then(|| &after[..digits])
                });
                let feed =
                    number(inner) || inside.split(|c: char| !c.is_alphanumeric()).any(|w| FEED_WORDS.contains(&w));
                // The word alone, a quality aside (`(Plus)`, `[+ HD]`), but not
                // a quality's own (`(HD+)`, `[4K+]`).
                let words: Vec<&str> =
                    inner.split(|c: char| !c.is_alphanumeric() && c != '+').filter(|w| !w.is_empty()).collect();
                let said: Vec<&str> = words
                    .iter()
                    .enumerate()
                    .filter(|&(i, w)| {
                        let after_quality = i > 0 && QUALITY_WORDS.contains(&words[i - 1]);
                        // `Full HD`, written as two.
                        let full_hd = *w == "full" && words.get(i + 1) == Some(&"hd");
                        !QUALITY_WORDS.contains(w) && !(*w == "+" && after_quality) && !full_hd
                    })
                    .map(|(_, w)| *w)
                    .collect();
                let plus = matches!(said.as_slice(), ["plus" | "+"]);
                if brackets != Brackets::Drop && out.trim_end().ends_with('+') {
                    // A `+` ending the name before its bracket is still the word
                    // (`AMC+ (US)` isn't `AMC (US)`).
                    out.truncate(out.trim_end().len() - 1);
                    out.push_str("plus");
                }
                // Words of a provider's stream alone, and a number or what
                // more they say of it with them.
                let stream = words.iter().any(|w| STREAM_WORDS.contains(w))
                    && words.iter().all(|w| number(w) || STREAM_WORDS.contains(w) || STREAM_DETAILS.contains(w));
                out.push(' ');
                if feed {
                    out.push_str(inside);
                    out.push(' ');
                } else if brackets != Brackets::Keep && region.is_none() && REGION_CODES.contains(&inner) {
                    region = Some(inner);
                } else if brackets == Brackets::Weigh && stream {
                    // Left out: a stream of the channel, as its quality is.
                } else if let Some(hours) = hours {
                    // The shift alone, however it's said (`(+1 hour)`).
                    out.push_str("plus");
                    out.push_str(hours);
                    out.push(' ');
                } else if brackets != Brackets::Drop {
                    out.push_str(inside);
                    out.push(' ');
                } else if plus {
                    // The word, said in brackets: `AMC (Plus)` is `AMC+`.
                    out.push_str("plus ");
                }
                rest = &rest[at + end + 1..];
            }
            None => {
                out.push_str(&rest[at..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    (out, region)
}

/// A guide channels were given by its address: read once, however many
/// name it, for each of them.
#[derive(Debug, Clone)]
struct OwnGuide {
    /// Where it's read from, without a `#…`.
    url: String,
    channels: Vec<OwnGuideChannel>,
}

#[derive(Debug, Clone)]
struct OwnGuideChannel {
    /// The address as given, the key of its programs.
    address: String,
    /// The guide's channel named after `#`.
    named: Option<String>,
    /// The channels given the address, which are one channel.
    channels: Vec<ChannelRow>,
}

impl OwnGuideChannel {
    /// The channel it's named by where it went wrong: its first.
    fn name(&self) -> &str {
        self.channels.first().map(ChannelRow::display_name).unwrap_or_default()
    }
}

/// What a guide read gave an address channels were given.
enum OwnRead {
    /// Its programs, in place of those it had.
    Read(Vec<xmltv::Program>),
    /// None, and why: those it had stay, for the guide may have them again.
    Kept(anyhow::Error),
    /// None, and why: those it had go too.
    Cleared(anyhow::Error),
}

/// The address of a guide of its own `channel` was given, if it was.
fn own_guide_address(channel: &ChannelRow) -> Option<&str> {
    channel.custom_guide_id.as_deref().map(str::trim).filter(|g| is_guide_address(g))
}

/// The guides `channels` were given by their addresses, at most
/// [`MAX_OWN_GUIDES`], and the addresses of those past it, which aren't
/// read.
fn own_guides(channels: &[ChannelRow]) -> (Vec<OwnGuide>, Vec<String>) {
    let mut out: Vec<OwnGuide> = Vec::new();
    let mut left_out = Vec::new();
    for c in channels {
        let Some(address) = own_guide_address(c) else { continue };
        let (url, named) = split_guide_address(address);
        let at = match out.iter().position(|g| g.url == url) {
            Some(at) => at,
            None if out.len() >= MAX_OWN_GUIDES => {
                left_out.push(address.to_owned());
                continue;
            }
            None => {
                out.push(OwnGuide { url: url.to_owned(), channels: Vec::new() });
                out.len() - 1
            }
        };
        match out[at].channels.iter_mut().find(|g| g.address == address) {
            Some(given) => given.channels.push(c.clone()),
            None => {
                out[at].channels.push(OwnGuideChannel { address: address.to_owned(), named, channels: vec![c.clone()] })
            }
        }
    }
    (out, left_out)
}

/// A source's guide error, from what went wrong reading its guides: the
/// first few, then how many more, so many channels' guides gone at once
/// don't make it a page long.
fn guide_error(errors: &[String]) -> Option<String> {
    let mut error = errors.iter().take(GUIDE_ERRORS_SHOWN).cloned().collect::<Vec<_>>().join("; ");
    if errors.len() > GUIDE_ERRORS_SHOWN {
        error.push_str(&format!("; and {} more", errors.len() - GUIDE_ERRORS_SHOWN));
    }
    (!errors.is_empty()).then_some(error)
}

/// A guide address and the channel it names after `#`
/// (`https://iptv-epg.org/files/epg-us.xml.gz#DisneyChannel.us`), as typed
/// or percent-encoded.
fn split_guide_address(address: &str) -> (&str, Option<String>) {
    match address.split_once('#') {
        Some((url, named)) => (url, Some(percent_decoded(named.trim())).filter(|n| !n.is_empty())),
        None => (address, None),
    }
}

fn percent_decoded(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (bytes[i], bytes.get(i + 1).copied().and_then(hex), bytes.get(i + 2).copied().and_then(hex)) {
            (b'%', Some(hi), Some(lo)) => {
                out.push((hi * 16 + lo) as u8);
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_owned())
}

/// A channel's guide given as the address of an XMLTV guide (`https://…`),
/// rather than the id of one of its source's guide's channels. The scheme
/// is in any case, as addresses are (`HTTPS://…` too).
pub(crate) fn is_guide_address(value: &str) -> bool {
    let value = value.trim();
    let web = value
        .split_once("://")
        .is_some_and(|(scheme, _)| scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https"));
    web && url::Url::parse(value).is_ok_and(|u| u.host_str().is_some())
}

/// Reads the XMLTV guide in the file at `path` (gzipped or not) twice: its
/// channels, for `pick` to say which of them to keep programs of (given those
/// with programs in the window), then their programs; with what else `pick`
/// found. With `keeping`, programs it would replace, one that lists channels
/// and no programs is refused; else it is read as a guide of nothing.
async fn read_guide_file<T: Send + 'static>(
    path: PathBuf,
    from: i64,
    to: i64,
    keeping: bool,
    pick: impl FnOnce(&[xmltv::GuideChannel], &HashSet<String>) -> (HashSet<String>, T) + Send + 'static,
) -> anyhow::Result<(xmltv::Guide, T)> {
    crate::util::blocking(move || {
        let open = || -> std::io::Result<Box<dyn std::io::BufRead>> {
            let file = std::fs::File::open(&path)?;
            let mut reader = std::io::BufReader::with_capacity(1 << 20, file);
            let gzipped = std::io::BufRead::fill_buf(&mut reader)?.starts_with(&[0x1f, 0x8b]);
            Ok(if gzipped {
                Box::new(std::io::BufReader::new(flate2::bufread::MultiGzDecoder::new(reader)))
            } else {
                Box::new(reader)
            })
        };
        // Channels with programs now or ahead, as a channel has a guide.
        let listing = xmltv::list(open()?, now(), to).map_err(unreadable_guide)?;
        // A provider's error, or nothing, in place of a guide. One whose
        // `<tv>` came began, and broke off if nothing more did.
        anyhow::ensure!(
            listing.began || !listing.channels.is_empty() || listing.listed_programs > 0,
            "the guide isn't XMLTV"
        );
        // Either would replace the programs the guide had with none, or with
        // those of its first channels only, and look like a good read.
        anyhow::ensure!(
            listing.ended,
            "the guide broke off before its end (channels: {}, programs: {})",
            listing.channels.len(),
            listing.listed_programs
        );
        anyhow::ensure!(
            !keeping || listing.channels.is_empty() || listing.listed_programs > 0,
            "the guide lists no programs"
        );
        let (wanted, found) = pick(&listing.channels, &listing.scheduled);
        let programs = match wanted.is_empty() {
            true => Vec::new(),
            false => xmltv::programs(open()?, from, to, &wanted).map_err(unreadable_guide)?,
        };
        let guide = xmltv::Guide {
            channels: listing.channels,
            programs,
            listed_programs: listing.listed_programs,
            ended: listing.ended,
        };
        Ok((guide, found))
    })
    .await
}

/// Whether the guide `error` stopped broke off: its file ends within an
/// element, or its gzip stream stops short, like one without its `</tv>`.
fn broke_off(error: &quick_xml::Error) -> bool {
    match error {
        quick_xml::Error::Io(io) => io.kind() == std::io::ErrorKind::UnexpectedEof,
        // Each says the guide ended within something it had begun; a `<!`
        // followed by nothing it knows may be another thing.
        quick_xml::Error::Syntax(quick_xml::errors::SyntaxError::InvalidBangMarkup) => false,
        quick_xml::Error::Syntax(_) => true,
        // A program skipped to its end (long over, or not wanted), whose
        // end never came.
        quick_xml::Error::IllFormed(quick_xml::errors::IllFormedError::MissingEndTag(_)) => true,
        _ => false,
    }
}

/// Why a guide couldn't be read: it broke off ([`broke_off`]), its gzip
/// stream is damaged, or it isn't XMLTV.
fn unreadable_guide(error: quick_xml::Error) -> anyhow::Error {
    let reason = match &error {
        _ if broke_off(&error) => "the guide broke off before its end",
        // Damaged on its way (a gzip stream whose data or check is wrong),
        // not a provider's answer of something else.
        quick_xml::Error::Io(_) => "the guide can't be read",
        _ => "the guide isn't XMLTV",
    };
    anyhow::Error::new(error).context(reason)
}

/// The file a guide's address names, when it names one (`/…`, `file://…`)
/// rather than a web address: checked to be on this computer
/// ([`local_guide`]).
fn guide_file(url: &str) -> Option<anyhow::Result<PathBuf>> {
    url.strip_prefix("file://").or_else(|| url.starts_with('/').then_some(url)).map(local_guide)
}

/// The file on this computer `local` names: never one on another computer
/// (`//host/share/…`, `\\host\share\…`), which Windows signs in to, as the
/// account Pley runs as, wherever it is, nor a device (`\\.\…`).
fn local_guide(local: &str) -> anyhow::Result<PathBuf> {
    use std::path::{Component, Prefix};
    let path = PathBuf::from(local);
    // On Windows, `/…` is on the drive Pley runs from.
    anyhow::ensure!(path.has_root(), "the guide's file is named from the top of its drive (/…)");
    // Windows takes any two separators at the start as a share's, `/\host`
    // too, though Rust sees no prefix there.
    let separator = |c: char| c == '/' || c == '\\';
    let mut start = local.chars();
    let share = start.next().is_some_and(separator) && start.next().is_some_and(separator);
    let mut components = path.components();
    let here = !share
        && match components.next() {
            Some(Component::Prefix(prefix)) => matches!(prefix.kind(), Prefix::Disk(_)),
            // `\??\…` is a path Windows passes on as it is, a share's
            // (`\??\UNC\host\share\…`) too.
            _ => components.next() != Some(Component::Normal("??".as_ref())),
        };
    anyhow::ensure!(here, "a guide on another computer is read from its web address (http:// or https://)");
    Ok(path)
}

/// `text` with `secret` (a password in a URL) blanked out.
fn redact(text: &str, secret: &str) -> String {
    if secret.len() < 2 { text.to_owned() } else { text.replace(secret, "••••") }
}

/// What went wrong with a request, in words.
fn describe(e: &reqwest::Error) -> String {
    if e.is_timeout() {
        "the provider didn't answer in time".into()
    } else if e.is_connect() {
        format!("the provider can't be reached ({})", e.url().and_then(|u| u.host_str()).unwrap_or("?"))
    } else {
        // Without the URL, which may carry a password.
        let text = e.to_string();
        match e.url() {
            Some(url) => text.replace(&format!(" ({url})"), "").replace(url.as_str(), "…"),
            None => text,
        }
    }
}

/// The channel after `id` among `ids` (`forward`), or before it, round at
/// the ends; `None` when `id` isn't among them or is alone.
fn beside_in(ids: &[i64], id: i64, forward: bool) -> Option<i64> {
    let at = ids.iter().position(|c| *c == id)?;
    let n = ids.len();
    let next = if forward { (at + 1) % n } else { (at + n - 1) % n };
    (next != at).then(|| ids[next])
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn channels_at_new_addresses_are_the_ones_they_were() {
        use super::{Db, keep_moved_channels, m3u};
        let dir = tempfile::tempdir().unwrap();
        let db = Db::open(&dir.path().join("pley.db")).await.unwrap();
        let insert =
            "INSERT INTO live_sources (id, name, kind, url, uid, created_at) VALUES (1, 'P', 'm3u', 'a', 'u', 0)";
        sqlx::query(insert).execute(&db.write).await.unwrap();
        // Two alike, one that stays, one gone, and one of the same name missing for longer.
        for (id, key, name, missing) in [
            (1, "old/1", "Twin", None),
            (2, "old/2", "Twin", None),
            (3, "same/3", "Stays", None),
            (4, "old/4", "Gone", None),
            (5, "older/1", "Twin", Some(5)),
        ] {
            let insert = "INSERT INTO live_channels (id, source_id, key, name, stream_url, position, missing_since) \
                          VALUES (?1, 1, ?2, ?3, ?2, ?1, ?4)";
            sqlx::query(insert).bind(id).bind(key).bind(name).bind(missing).execute(&db.write).await.unwrap();
        }
        let entry = |key: &str, name: &str| m3u::Entry { key: key.into(), name: name.into(), ..Default::default() };
        // An Xtream account may list a channel twice, in two groups.
        let listed = [
            entry("new/1", "Twin"),
            entry("new/1", "Twin"),
            entry("same/3", "Stays"),
            entry("new/2", "Twin"),
            entry("new/9", "Another"),
        ];
        let mut tx = db.write.begin().await.unwrap();
        keep_moved_channels(&mut tx, 1, &listed).await.unwrap();
        tx.commit().await.unwrap();
        let keys: Vec<String> =
            sqlx::query_scalar("SELECT key FROM live_channels ORDER BY id").fetch_all(&db.read).await.unwrap();
        assert_eq!(keys, ["new/1", "new/2", "same/3", "old/4", "older/1"]);
    }

    #[test]
    fn recording_is_off_on_a_new_server_and_an_updated_one() {
        use super::LiveSettings;
        assert!(!LiveSettings::default().recording_enabled);
        // As a server kept them before Live TV recorded.
        let before = r#"{"access":"everyone","age_limited":false,"deinterlace":true,"max_height":null,
            "timeshift_minutes":5,"refresh_hours":24,"guide_days":7,"hide_offline":true,
            "allowed_users":[],"denied_users":[]}"#;
        let kept = LiveSettings::from_stored(before).expect("the settings kept are read");
        assert!(!kept.recording_enabled && kept.timeshift_minutes == 5);
    }

    #[test]
    fn free_space_is_automatic_unless_chosen() {
        use super::LiveSettings;
        const GB: u64 = 1 << 30;
        let auto = LiveSettings::default();
        assert!(auto.recordings_min_free_auto);
        // 5 % of the disk, within 10 and 100 GB; 10 GB on a disk of no known size.
        assert_eq!(auto.min_free_bytes(Some(1_000 * GB)), 50 * GB);
        assert_eq!(auto.min_free_bytes(Some(100 * GB)), 10 * GB);
        assert_eq!(auto.min_free_bytes(Some(16_000 * GB)), 100 * GB);
        assert_eq!(auto.min_free_bytes(None), 10 * GB);
        let fixed = LiveSettings { recordings_min_free_auto: false, recordings_min_free_gb: 0, ..auto };
        assert_eq!(fixed.min_free_bytes(Some(1_000 * GB)), 0);
        // Stored before it could be automatic: the default kept is
        // automatic, a value chosen stays.
        let stored = |gb: u32| {
            let mut v = serde_json::to_value(LiveSettings::default()).unwrap();
            v.as_object_mut().unwrap().remove("recordings_min_free_auto");
            v["recordings_min_free_gb"] = gb.into();
            LiveSettings::from_stored(&v.to_string()).unwrap()
        };
        assert!(stored(10).recordings_min_free_auto);
        assert!(!stored(20).recordings_min_free_auto);
        let chosen = LiveSettings { recordings_min_free_auto: false, ..LiveSettings::default() };
        assert!(!LiveSettings::from_stored(&serde_json::to_string(&chosen).unwrap()).unwrap().recordings_min_free_auto);
    }

    #[test]
    fn guide_addresses_name_their_channel_after_a_hash() {
        use super::split_guide_address as split;
        assert_eq!(split("https://e.test/us.xml.gz"), ("https://e.test/us.xml.gz", None));
        assert_eq!(
            split("https://e.test/us.xml.gz#DisneyChannel.us"),
            ("https://e.test/us.xml.gz", Some("DisneyChannel.us".into()))
        );
        assert_eq!(
            split("https://e.test/us.xml#The%20Graham%20Norton%20Show").1.as_deref(),
            Some("The Graham Norton Show")
        );
        assert_eq!(split("https://e.test/us.xml#The Graham Norton Show").1.as_deref(), Some("The Graham Norton Show"));
        assert_eq!(split("https://e.test/us.xml#").1, None);
        assert_eq!(split("https://e.test/us.xml#%zz").1.as_deref(), Some("%zz"));
    }

    use super::*;

    #[test]
    fn channel_up_and_down_go_round_their_group() {
        let ids = [4, 9, 2];
        assert_eq!(beside_in(&ids, 9, true), Some(2));
        assert_eq!(beside_in(&ids, 9, false), Some(4));
        // Round at the ends.
        assert_eq!(beside_in(&ids, 2, true), Some(4));
        assert_eq!(beside_in(&ids, 4, false), Some(2));
        // Alone in its group, or not in it.
        assert_eq!(beside_in(&[7], 7, true), None);
        assert_eq!(beside_in(&ids, 5, true), None);
    }

    /// A tuner's channel is found by its number as written: `2.11` isn't
    /// `21.1`, which only a name compared loosely would take it for.
    #[test]
    fn a_tuners_channel_is_found_by_its_number_as_written() {
        let channel = |id: &str, names: &[&str]| xmltv::GuideChannel {
            id: id.into(),
            names: names.iter().map(|n| (*n).into()).collect(),
            icon: None,
        };
        let channels = [channel("us.wtst", &["5.1 WTST", "5.1", "WTST"]), channel("us.k21", &["21.1", "KTWO"])];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.by_number("5.1"), Some("us.wtst"));
        assert_eq!(index.by_number("2.11"), None);
        assert_eq!(index.by_number("21.1"), Some("us.k21"));
        assert_eq!(index.by_number("us.wtst"), None, "an id the guide has needs no match");
    }

    #[test]
    fn a_channel_missing_from_the_guide_is_matched_by_its_id_written_otherwise_then_its_name() {
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        let channels =
            [channel("KIKA.de", "KiKA"), channel("ARD.alpha.de", "ARD alpha"), channel("WDR.de", "WDR Fernsehen")];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        // The guide has the id: nothing to match.
        assert_eq!(index.matching("KIKA.de", "Anything"), None);
        assert_eq!(index.matching("Kika.de", "Anything"), Some("KIKA.de"));
        assert_eq!(index.matching("ARD-alpha.de", "Anything"), Some("ARD.alpha.de"));
        // An id the guide has in no form: the name decides.
        assert_eq!(index.matching("WDRFernsehen.de", "WDR Fernsehen HD"), Some("WDR.de"));
        assert_eq!(index.matching("", "KiKA HD"), Some("KIKA.de"));
        assert_eq!(index.matching("-", "Nothing like it"), None);

        // Digits keep their separator, and ids two channels share in their
        // loose form match neither.
        let channels =
            [channel("2.11", "Two"), channel("SPORT.de", "S1"), channel("Sport.de", "S2"), channel("5-1", "Five")];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.matching("21.1", "Anything"), None);
        assert_eq!(index.matching("2-11", "Anything"), Some("2.11"));
        assert_eq!(index.matching("5.1", "Anything"), Some("5-1"));
        assert_eq!(index.matching("sport.de", "Anything"), None);
    }

    #[test]
    fn a_guide_channel_with_programs_is_matched_before_one_without() {
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        // As a provider lists them: a channel per stream, named as the
        // stream, with programs for some of them only.
        let channels = [
            channel("MTVEsp.sp", "ES| MTV SD"),
            channel("MTV.es", "ES| MTV HD"),
            channel("Discovery.pl", "PL| DISCOVERY HD"),
            channel("Empty.es", "ES| CUATRO"),
            channel("Cuatro.es", "ES| CUATRO [LIVEEVENT]"),
            channel("Loose.es", "ES| LOOSE"),
        ];
        let scheduled: HashSet<String> = ["MTV.es", "Discovery.pl", "Cuatro.es"].into_iter().map(Into::into).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        // Listed with nothing to show: the name finds the one with programs.
        assert_eq!(index.matching("MTVEsp.sp", "ES| MTV ᴴᴰ"), Some("MTV.es"));
        assert_eq!(index.matching("Empty.es", "ES| CUATRO"), Some("Cuatro.es"));
        // With programs: taken as it is.
        assert_eq!(index.matching("MTV.es", "ES| MTV FHD"), None);
        // A name finds no channel of another country's.
        assert_eq!(index.matching("", "PT| DISCOVERY HD"), None);
        assert_eq!(index.matching("", "PL| Discovery HEVC"), Some("Discovery.pl"));
        // Neither the id written otherwise nor a name has programs: the id
        // written otherwise, as before.
        assert_eq!(index.matching("loose.es", "Nothing like it"), Some("Loose.es"));
        assert_eq!(index.matching("Loose.es", "Nothing like it"), None);
        // With nothing else, a name finds one without programs, as a
        // channel's own guide is told it has none now.
        assert_eq!(index.matching("", "ES| Loose"), Some("Loose.es"));
    }

    #[test]
    fn a_match_comes_before_an_id_the_guide_lacks() {
        let row = |custom: Option<&str>, matched: Option<&str>| ChannelRow {
            id: 1,
            source_id: 1,
            name: "KiKA".into(),
            number: None,
            group_name: String::new(),
            logo_url: String::new(),
            guide_id: "Kika.de".into(),
            matched_guide_id: matched.map(Into::into),
            stream_url: String::new(),
            user_agent: None,
            position: 0,
            hidden: false,
            custom_name: None,
            custom_number: None,
            custom_guide_id: custom.map(Into::into),
            offline_since: None,
        };
        assert_eq!(row(None, None).guide_key(), Some("Kika.de"));
        assert_eq!(row(None, Some("KIKA.de")).guide_key(), Some("KIKA.de"));
        assert_eq!(row(Some("kika.example"), Some("KIKA.de")).guide_key(), Some("kika.example"));
        assert_eq!(row(Some(""), Some("KIKA.de")).guide_key(), Some("KIKA.de"));
    }

    #[test]
    fn channels_found_come_closest_first() {
        assert_eq!(channel_rank("101", "Anything", Some("101")), 0);
        assert_eq!(channel_rank("news", "News", Some("7")), 0);
        // A region before the name doesn't count.
        assert_eq!(channel_rank("news", "UK| News", None), 0);
        assert_eq!(channel_rank("news", "UK| News HD", None), 1);
        assert_eq!(channel_rank("news", "World News", None), 2);
        assert_eq!(channel_rank("news", "Newsroom", None), 1);
        assert_eq!(channel_rank("ews", "News", None), 3);
        // Found by its number's beginning or by what's on.
        assert_eq!(channel_rank("10", "Sport", Some("101")), 4);
        assert_eq!(channel_rank("quiz", "Sport", None), 4);
    }

    #[test]
    fn a_local_guide_is_a_file_on_this_computer() {
        for elsewhere in [
            "//host/share/guide.xml",
            r"\\host\share\guide.xml",
            r"\\?\UNC\host\share\guide.xml",
            r"\??\UNC\host\share\guide.xml",
            r"/\host\share\guide.xml",
            r"/??/UNC/host/share/guide.xml",
        ] {
            assert!(local_guide(elsewhere).is_err(), "{elsewhere}");
        }
        assert!(local_guide("guide.xml").is_err(), "nowhere in particular");
        let here = if cfg!(windows) { "C:/guides/guide.xml" } else { "/srv/guides/guide.xml" };
        assert_eq!(local_guide(here).unwrap(), PathBuf::from(here));
        // On Windows, on Pley's own drive.
        assert_eq!(local_guide("/guides/guide.xml").unwrap(), PathBuf::from("/guides/guide.xml"));
        assert!(guide_file("https://p.example/guide.xml").is_none(), "a web address");
        assert_eq!(guide_file("file:///guides/guide.xml").unwrap().unwrap(), PathBuf::from("/guides/guide.xml"));
    }

    /// A source isn't saved with a guide file its refresh would refuse.
    #[test]
    fn a_source_is_saved_only_with_a_guide_it_can_read() {
        let input = |guide: &str| -> SourceInput {
            let source =
                serde_json::json!({"name": "P", "kind": "m3u", "url": "http://p.example/list.m3u", "guide_url": guide});
            serde_json::from_value(source).unwrap()
        };
        for refused in
            ["//host/share/guide.xml", r"\\host\share\guide.xml", "file://host/share/guide.xml", "file://guide.xml"]
        {
            assert!(LiveTv::check_input(&input(refused)).is_err(), "{refused}");
        }
        for taken in ["", "https://p.example/guide.xml.gz", "/guides/guide.xml", "file:///guides/guide.xml"] {
            assert!(LiveTv::check_input(&input(taken)).is_ok(), "{taken}");
        }
    }

    /// A 100×100 logo: `ink` drawn in its middle, on nothing or on `ground`.
    fn logo(ink: [u8; 3], ground: Option<[u8; 3]>) -> image::DynamicImage {
        let mut img = image::RgbaImage::from_pixel(100, 100, image::Rgba([0, 0, 0, 0]));
        for (x, y, p) in img.enumerate_pixels_mut() {
            if (25..75).contains(&x) && (25..75).contains(&y) {
                *p = image::Rgba([ink[0], ink[1], ink[2], 255]);
            } else if let Some(g) = ground {
                *p = image::Rgba([g[0], g[1], g[2], 255]);
            }
        }
        image::DynamicImage::ImageRgba8(img)
    }

    #[test]
    fn dark_logos_on_nothing_are_made_light() {
        let light = lightened(&logo([0, 0, 0], None)).unwrap();
        assert_eq!(light[(50, 50)].0, [255, 255, 255, 255], "black is white");
        assert_eq!(light[(5, 5)][3], 0, "still see-through around it");
        let navy = lightened(&logo([0, 0, 128], None)).unwrap();
        assert_eq!(navy[(50, 50)].0, [127, 127, 255, 255], "navy is light blue: its hue kept");

        assert!(lightened(&logo([230, 230, 230], None)).is_none(), "light already");
        assert!(lightened(&logo([200, 30, 30], None)).is_none(), "colourful");
        assert!(lightened(&logo([0, 0, 0], Some([255, 255, 255]))).is_none(), "on its own background");
        let opaque = image::DynamicImage::ImageRgb8(image::RgbImage::new(10, 10));
        assert!(lightened(&opaque).is_none(), "nothing see-through: a background of its own");
    }

    #[test]
    fn logos_are_kept_small_and_as_they_came_when_they_show() {
        let encode = |img: &image::DynamicImage| {
            let mut out = Vec::new();
            img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
            out
        };
        assert!(made_fit(&encode(&logo([200, 30, 30], None))).unwrap().is_none(), "kept as it came");
        let dark = image::load_from_memory(&made_fit(&encode(&logo([0, 0, 0], None))).unwrap().unwrap()).unwrap();
        assert_eq!(dark.to_rgba8()[(50, 50)].0, [255, 255, 255, 255]);
        let huge =
            image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(2000, 1000, image::Rgba([200, 30, 30, 255])));
        let small = image::load_from_memory(&made_fit(&encode(&huge)).unwrap().unwrap()).unwrap();
        assert_eq!((small.width(), small.height()), (LOGO_SIDE, LOGO_SIDE / 2));
        assert!(made_fit(b"<svg/>").is_err(), "not a picture");
    }

    #[test]
    fn names_match_the_guide_whatever_their_quality() {
        assert_eq!(normalize("BBC One HD"), normalize("bbc one"));
        assert_eq!(normalize("Sky Sports F1 FHD"), "skysportsf1");
        assert_eq!(normalize("HD"), "hd");
        // Quality words and tags wherever they are, and letters folded; the
        // region stays.
        assert_eq!(normalize("UK: BBC One 1080p 50fps"), "ukbbcone");
        assert_eq!(normalize("ES| M.DEPORTES 3 SD [LIVEEVENT]"), "esmdeportes3");
        assert_eq!(normalize("STC| BLIPPI AND FRIENDS ʰᵉᵛᶜ"), "stcblippiandfriends");
        assert_eq!(normalize("NL| Discovery Full HD (backup)"), "nldiscovery");
        assert_eq!(normalize("Sky Cinema H.265"), "skycinema");
        assert_eq!(normalize("Télé Sud"), "telesud");
        assert_ne!(normalize("PT| DISCOVERY HD"), normalize("PL| DISCOVERY HD"));
        assert_ne!(normalize("ESPN Plus"), normalize("ESPN"));
        // A bracket left open stays; one of nothing else too.
        assert_eq!(normalize("Sport (live"), "sportlive");
        assert_eq!(normalize("[HD]"), "hd");
        // A feed in brackets stays: another channel's programs.
        assert_ne!(normalize("HBO (East)"), normalize("HBO (West)"));
        assert_ne!(normalize("Channel 4 (+1)"), normalize("Channel 4 HD"));
        assert_eq!(normalize("US| ABC [2] HD"), "usabc2");
        // Quality words that are words too, only at the end.
        assert_eq!(normalize("Raw TV"), "rawtv");
        assert_eq!(normalize("SD Live HD"), "sdlive");
        assert_eq!(normalize("ES| MTV SD RAW"), "esmtv");
        assert_eq!(redact("http://x/live/me/secret/1.ts", "secret"), "http://x/live/me/••••/1.ts");
    }

    #[test]
    fn a_guide_cut_within_its_file_broke_off() {
        let broke_off = |input: &[u8]| unreadable_guide(xmltv::list(input, 0, 1).unwrap_err()).to_string();
        assert_eq!(broke_off(br#"<tv><channel id="a"/><programme start="2026"#), "the guide broke off before its end");
        assert_eq!(broke_off(b"<tv><!-- the rest"), "the guide broke off before its end");
        assert_eq!(broke_off(b"<tv></channel>"), "the guide isn't XMLTV");
        assert_eq!(broke_off(b"<tv><!x>"), "the guide isn't XMLTV");
        // A gzipped guide whose stream stops short.
        let channels: String =
            (0..200).map(|i| format!(r#"<channel id="c{i}"><display-name>{i}</display-name></channel>"#)).collect();
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gz, format!("<tv>{channels}</tv>").as_bytes()).unwrap();
        let gz = gz.finish().unwrap();
        let cut = std::io::BufReader::new(flate2::bufread::MultiGzDecoder::new(&gz[..gz.len() / 2]));
        let error = unreadable_guide(xmltv::list(cut, 0, 1).unwrap_err());
        assert_eq!(error.to_string(), "the guide broke off before its end", "{error:#}");
        // One whose first block is of no kind deflate has.
        let mut damaged = gz.clone();
        damaged[10] = 0x07;
        let damaged = std::io::BufReader::new(flate2::bufread::MultiGzDecoder::new(&damaged[..]));
        let error = unreadable_guide(xmltv::list(damaged, 0, 1).unwrap_err());
        assert_eq!(error.to_string(), "the guide can't be read", "{error:#}");
    }

    #[test]
    fn names_with_odd_brackets_are_compared() {
        // Nested, crossed, unclosed and empty: what is outside them stays.
        assert_eq!(normalize("Sport [HD (backup)] 1"), "sport1");
        assert_eq!(normalize("Sport (live (HD)) 1"), "sport1");
        assert_eq!(normalize("Sport (HD] 1"), "sport1");
        assert_eq!(normalize("Sport ) HD ( 1"), "sport1");
        assert_eq!(normalize("HBO ()"), "hbo");
        assert_eq!(normalize("HBO [] ( )"), "hbo");
        assert_eq!(normalize("HBO (East"), "hboeast");
        assert_eq!(normalize("HBO East)"), "hboeast");
        // A feed in brackets is the feed said without them, wherever it is.
        for name in ["HBO (East)", "HBO [EAST]", "HBO ((East))", "HBO [(East)]", "HBO (East) HD", "HBO HD (East)"] {
            assert_eq!(normalize(name), normalize("HBO East"), "{name}");
        }
        assert_eq!(normalize("HBO (Pacific)"), normalize("HBO Pacific HD"));
        assert_eq!(normalize("Channel 4 (+1)"), normalize("Channel 4 +1"));
        assert_ne!(normalize("HBO (West)"), normalize("HBO"));
        assert_ne!(normalize("HBO (West)"), normalize("HBO (Pacific)"));
        // Brackets written wide are brackets; other pairs aren't tags.
        assert_eq!(normalize("HBO （West） ＨＤ"), normalize("HBO (West)"));
        assert_eq!(normalize("HBO （backup）"), "hbo");
        assert_eq!(normalize("BBC One {HD}"), "bbcone");
        assert_eq!(normalize("BBC One <backup>"), "bbconebackup");
        // A quality in brackets, with digits or without, goes as outside them.
        for name in
            ["Sky Cinema (1080p)", "Sky Cinema [4K]", "Sky Cinema (UHD/4K)", "Sky Cinema (H.265)", "Sky Cinema [FHD]"]
        {
            assert_eq!(normalize(name), "skycinema", "{name}");
        }
        // Nothing but brackets: nothing to compare.
        for name in ["()", "[]", "[]()", "(((", ")))", "( [ ) ]"] {
            assert_eq!(normalize(name), "", "{name}");
        }
    }

    #[test]
    fn names_of_nothing_or_of_quality_words_alone_are_compared() {
        for name in ["", " ", "\t\n", "|||", "###", "-- ** --", "\u{200b}", "🇬🇧"] {
            assert_eq!(normalize(name), "", "{name:?}");
        }
        // A name of quality words alone stays one, and stays apart from the others.
        let alone =
            ["HD", "FHD", "UHD", "4K", "8K", "SD", "RAW", "LQ", "HQ", "HEVC", "1080p", "H.265", "Full HD", "ᴴᴰ"];
        for name in alone {
            assert!(!normalize(name).is_empty(), "{name}");
        }
        assert_eq!(normalize("HD"), normalize("[HD]"));
        assert_eq!(normalize("HD"), normalize("ᴴᴰ"));
        assert_ne!(normalize("HD"), normalize("SD"));
        assert_ne!(normalize("4K"), normalize("HD"));
        // After a region, only the region is left.
        assert_eq!(normalize("ES| HD"), "es");
        assert_eq!(normalize("ES| SD RAW"), "es");
        // No guide channel is found by a name of nothing.
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        let channels = [channel("a", "()"), channel("b", "###"), channel("c", ""), channel("d", "HD")];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        for name in ["", "()", "[]", "###", "***", " "] {
            assert_eq!(index.matching("", name), None, "{name:?}");
        }
        assert_eq!(index.matching("", "[HD]"), Some("d"));
    }

    #[test]
    fn names_in_other_scripts_and_letters_are_compared() {
        assert_eq!(normalize("Первый канал HD"), normalize("первый канал"));
        assert_eq!(normalize("الجزيرة HD"), normalize("الجزيرة"));
        // Arabic's vowel marks are left out as accents are.
        assert_eq!(normalize("الجَزِيرَة"), normalize("الجزيرة"));
        assert_eq!(normalize("CCTV-1 综合 HD"), "cctv1综合");
        assert_eq!(normalize("ΕΡΤ1 HD"), normalize("ερτ1"));
        assert_eq!(normalize("TRT İZLE"), normalize("trt izle"));
        assert_eq!(normalize("Ａｒｔｅ　ＨＤ"), "arte");
        assert_eq!(normalize("BBC\u{a0}One\u{200b}HD"), "bbcone");
        assert_eq!(normalize("🇬🇧 BBC One ⭐"), "bbcone");
        assert_eq!(normalize("Canal ﬁlm"), "canalfilm");
        assert_eq!(normalize("ČT1 ᴿᴬᵂ"), normalize("CT 1 HEVC"));
        assert_eq!(normalize("Ñandú Señal Ö Å Ø"), "nandusenaloaø");
        // Small letters written above the line are the quality they spell.
        for name in ["MTV ᴴᴰ", "MTV ᶠᴴᴰ", "MTV ᵁᴴᴰ", "MTV ⁴ᴷ", "MTV ʰᵉᵛᶜ", "MTV ᴴᴰ ᴿᴬᵂ"]
        {
            assert_eq!(normalize(name), "mtv", "{name}");
        }
        // A region in another script stays, as one in Latin letters does.
        assert_ne!(normalize("РФ| Первый"), normalize("УКР| Первый"));
    }

    #[test]
    fn very_long_names_are_compared() {
        let long = format!("{} HD", "a".repeat(1_000_000));
        assert_eq!(normalize(&long).len(), 1_000_000);
        assert_eq!(normalize(&format!("{}BBC", "(x)".repeat(200_000))), "bbc");
        assert_eq!(normalize(&format!("BBC{}", "(".repeat(500_000))), "bbc");
        assert_eq!(normalize(&format!("BBC{}", "[(".repeat(250_000))), "bbc");
        assert_eq!(normalize(&format!("BBC{})", "( ".repeat(250_000))), "bbc");
        assert_eq!(normalize(&format!("BBC {}", "HD ".repeat(200_000))), "bbc");
        assert_eq!(normalize(&format!("BBC {}", "(1) ".repeat(100_000))).len(), 3 + 100_000);
        assert_eq!(loose_id(&"A.".repeat(500_000)).len(), 500_000);
    }

    #[test]
    fn a_guide_channel_listed_twice_or_named_as_another_is_matched() {
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        // A channel for each stream under one id, as providers list them.
        let channels = [
            channel("mtv.es", "ES| MTV HD"),
            channel("mtv.es", "ES| MTV SD"),
            channel("one.uk", "UK| Sky One HD"),
            channel("one-sd.uk", "UK| Sky One SD"),
            channel("empty.uk", "UK| Sky Two"),
            channel("two.uk", "UK| Sky Two HD"),
            channel("c4.uk", "Channel 4"),
            channel("c4plus1.uk", "Channel 4 +1"),
            channel("hbo.us", "HBO"),
            channel("hbow.us", "HBO West"),
        ];
        let scheduled: HashSet<String> = channels.iter().map(|c| c.id.clone()).filter(|id| id != "empty.uk").collect();
        let index = GuideIndex::new(&channels, &scheduled);
        // Either name of the one listed twice finds it, and its id written
        // otherwise isn't a guess between two.
        assert_eq!(index.matching("", "ES| MTV SD"), Some("mtv.es"));
        assert_eq!(index.matching("", "ES| MTV FHD"), Some("mtv.es"));
        assert_eq!(index.matching("MTV-ES", "Nothing like it"), Some("mtv.es"));
        assert_eq!(index.matching("mtv.es", "UK| Sky One"), None, "its own id has programs");
        // Two with programs named alike: the first listed.
        assert_eq!(index.matching("", "UK| Sky One"), Some("one.uk"));
        // One without programs listed first: the one with them.
        assert_eq!(index.matching("", "UK| Sky Two"), Some("two.uk"));
        assert_eq!(index.matching("empty.uk", "UK| Sky Two"), Some("two.uk"));
        assert_eq!(index.matching("empty.uk", "Nothing like it"), None, "itself, with nothing to show");
        // A feed finds its own channel, in brackets or not, and never the other.
        assert_eq!(index.matching("", "Channel 4 (+1)"), Some("c4plus1.uk"));
        assert_eq!(index.matching("", "Channel 4 +1 HD"), Some("c4plus1.uk"));
        assert_eq!(index.matching("", "Channel 4 HD"), Some("c4.uk"));
        assert_eq!(index.matching("", "HBO (West) HD"), Some("hbow.us"));
        assert_eq!(index.matching("", "HBO [WEST]"), Some("hbow.us"));
        assert_eq!(index.matching("", "HBO HD [backup]"), Some("hbo.us"));
        assert_eq!(index.matching("", "HBO (Pacific)"), None);
        // A region has to agree, however it is set apart.
        assert_eq!(index.matching("", "UK: Sky One"), Some("one.uk"));
        assert_eq!(index.matching("", "|UK| SKY ONE ᶠᴴᴰ"), Some("one.uk"));
        assert_eq!(index.matching("", "DE| Sky One"), None);
        assert_eq!(index.matching("", "Sky One"), None);
        assert_eq!(index.matching("", "Sky One (UK)"), Some("one.uk"));
        assert_eq!(index.matching("", "Sky One [DE]"), None);
    }

    /// A guide's file as [`read_guide_file`] reads it, every channel kept.
    async fn read_file(bytes: &[u8], from: i64, to: i64) -> anyhow::Result<xmltv::Guide> {
        read_file_keeping(bytes, from, to, true).await
    }

    async fn read_file_keeping(bytes: &[u8], from: i64, to: i64, keeping: bool) -> anyhow::Result<xmltv::Guide> {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("guide.xml");
        std::fs::write(&path, bytes).unwrap();
        let read = read_guide_file(path, from, to, keeping, |channels, _| {
            (channels.iter().map(|c| c.id.clone()).collect(), ())
        });
        read.await.map(|(guide, ())| guide)
    }

    /// A small guide: three channels, then nine programs in the day from
    /// 2026-10-29, three of them long over.
    fn small_guide() -> String {
        let mut xml = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<tv>\n");
        for c in 0..3 {
            xml.push_str(&format!(
                "<channel id=\"c{c}\"><display-name>Channel {c} &amp; Co</display-name></channel>\n"
            ));
        }
        for p in 0..9 {
            let day = if p % 3 == 2 { "20200101" } else { "20261029" };
            xml.push_str(&format!(
                "<programme start=\"{day}{p:02}0000 +0000\" stop=\"{day}{p:02}3000 +0000\" channel=\"c{}\"><title>Show {p}</title>\
                 <desc><![CDATA[About <it>]]></desc><!-- a note --><new/></programme>\n",
                p % 3
            ));
        }
        xml.push_str("</tv>\n");
        xml
    }

    #[tokio::test]
    async fn a_guide_file_cut_anywhere_is_refused() {
        let from = xmltv::parse_time("20261029000000").unwrap();
        let to = from + 86_400;
        let xml = small_guide();
        let whole = read_file(xml.as_bytes(), from, to).await.unwrap();
        assert_eq!((whole.channels.len(), whole.listed_programs, whole.programs.len()), (3, 9, 6));
        let end = xml.find("</tv>").unwrap() + "</tv>".len();
        let began = xml.find("<tv>").unwrap() + "<tv>".len();
        for cut in 0..end {
            let Err(error) = read_file(&xml.as_bytes()[..cut], from, to).await else {
                panic!("cut at {cut} of {end} read as a whole guide")
            };
            // Wherever it was cut once its `<tv>` came: within a tag, a
            // comment, text, or a program skipped as long over.
            let said = error.to_string();
            if cut >= began {
                // Only a `<!` cut short isn't told from markup the reader
                // doesn't know: the reader's own error, not a guide of nothing.
                let unknown_markup = said == "the guide isn't XMLTV" && error.source().is_some();
                assert!(
                    said.starts_with("the guide broke off before its end") || unknown_markup,
                    "cut at {cut}: {error:#}"
                );
            } else {
                assert!(
                    said.starts_with("the guide broke off before its end") || said == "the guide isn't XMLTV",
                    "cut at {cut}: {error:#}"
                );
            }
        }
        // What follows its end doesn't matter.
        for cut in end..=xml.len() {
            let read = read_file(&xml.as_bytes()[..cut], from, to).await.unwrap();
            assert_eq!(read.programs.len(), 6, "cut at {cut}");
        }
    }

    #[tokio::test]
    async fn a_gzipped_guide_file_cut_anywhere_is_refused() {
        let from = xmltv::parse_time("20261029000000").unwrap();
        let to = from + 86_400;
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        std::io::Write::write_all(&mut gz, small_guide().as_bytes()).unwrap();
        let gz = gz.finish().unwrap();
        let whole = read_file(&gz, from, to).await.unwrap();
        assert_eq!((whole.channels.len(), whole.listed_programs, whole.programs.len()), (3, 9, 6));
        for cut in 0..gz.len() {
            match read_file(&gz[..cut], from, to).await {
                // All of the guide came: only the stream's own last bytes didn't.
                Ok(read) => {
                    assert!(gz.len() - cut <= 16, "cut at {cut} of {} read as a whole guide", gz.len());
                    assert_eq!((read.channels.len(), read.listed_programs, read.programs.len()), (3, 9, 6));
                }
                // Not two bytes of it: nothing says it was gzipped, or a guide.
                Err(error) if cut < 2 => assert_eq!(error.to_string(), "the guide isn't XMLTV", "cut at {cut}"),
                Err(error) => {
                    let said = error.to_string();
                    assert!(said.starts_with("the guide broke off before its end"), "cut at {cut}: {error:#}");
                }
            }
        }
    }

    #[tokio::test]
    async fn a_guide_file_of_channels_alone_or_of_nothing_is_told_apart() {
        let from = xmltv::parse_time("20261029000000").unwrap();
        let to = from + 86_400;
        let said = |read: anyhow::Result<xmltv::Guide>| read.unwrap_err().to_string();
        // Channels and not one program: refused, whole as it is.
        let channels = "<tv><channel id=\"a\"><display-name>A</display-name></channel></tv>";
        assert_eq!(said(read_file(channels.as_bytes(), from, to).await), "the guide lists no programs");
        // With no programs to keep, as a provider with no guide: read.
        let read = read_file_keeping(channels.as_bytes(), from, to, false).await.unwrap();
        assert_eq!((read.channels.len(), read.listed_programs, read.programs.len()), (1, 0, 0));
        // Programs, none of them within the days read: a guide gone stale is
        // read, and has nothing to show.
        let stale = "<tv><channel id=\"a\"><display-name>A</display-name></channel>\
                     <programme start=\"20200101000000\" stop=\"20200101010000\" channel=\"a\"><title>Long gone</title></programme></tv>";
        let read = read_file(stale.as_bytes(), from, to).await.unwrap();
        assert_eq!((read.channels.len(), read.listed_programs, read.programs.len()), (1, 1, 0));
        // Nothing in it: read, for its source to say it lists no channels.
        for nothing in ["<tv/>", "<tv></tv>", "<?xml version=\"1.0\"?>\n<tv generator-info-name=\"x\">\n</tv>\n"] {
            let read = read_file(nothing.as_bytes(), from, to).await.unwrap();
            assert!(read.ended && read.channels.is_empty(), "{nothing}");
        }
        // Not a guide at all, whatever came in its place.
        for other in ["", " \n", "<html><body>Not found</body></html>", "\u{1f}", "<?xml version=\"1.0\"?>"] {
            assert_eq!(said(read_file(other.as_bytes(), from, to).await), "the guide isn't XMLTV", "{other:?}");
        }
        // One that began and stopped: it broke off, even before its first channel.
        let began = said(read_file(b"<?xml version=\"1.0\"?><tv><chan", from, to).await);
        assert_eq!(began, "the guide broke off before its end");
        let opened = said(read_file(b"<?xml version=\"1.0\"?>\n<tv generator-info-name=\"x\">\n", from, to).await);
        assert!(opened.starts_with("the guide broke off before its end"), "{opened}");
    }

    #[test]
    fn a_shift_said_with_a_plus_is_not_a_number() {
        // `+1` is the channel an hour later, not the channel numbered 1.
        assert_ne!(normalize("UK| ITV +1 GRANADA"), normalize("UK| ITV 1 Granada FHD"));
        assert_ne!(normalize("Channel 4 +1"), normalize("Channel 41"));
        assert_ne!(normalize("ITV (+1)"), normalize("ITV1 HD"));
        // Said in brackets or not, it is one feed.
        assert_eq!(normalize("Channel 4 (+1)"), normalize("Channel 4 +1 HD"));
        // A number after a + set apart from it is the channel's number.
        assert_eq!(normalize("FR| LIGUE 1+ 1 HD"), normalize("FR| LIGUE1 + 1"));
    }

    #[test]
    fn a_plus_ending_a_name_is_part_of_it() {
        assert_ne!(normalize("US| AMC +"), normalize("US| AMC HD"));
        assert_ne!(normalize("US| BET+"), normalize("US| BET HD"));
        assert_ne!(normalize("US| MGM+ HD"), normalize("US| MGM HD"));
        // Said as a word, it is the same channel.
        assert_eq!(normalize("DE| SPORT 1 PLUS HD"), normalize("DE| SPORT1+ FHD"));
        // Within a name it only joins its words.
        assert_eq!(normalize("ES| M+ ACCIÓN FHD"), normalize("ES| M.ACCION HD"));
        assert_eq!(normalize("BE| CRIME+INVESTIGATION"), normalize("BE| CRIME INVESTIGATION"));
        // In brackets, it is still the word.
        assert_eq!(normalize("US| AMC (Plus)"), normalize("US| AMC+"));
        assert_eq!(normalize("ESPN [+]"), normalize("ESPN Plus"));
        assert_ne!(normalize("AMC (Plus)"), normalize("AMC"));
        assert_eq!(normalize("AMC (Plus HD)"), normalize("AMC+"));
        assert_eq!(normalize("AMC [+ FHD]"), normalize("AMC+"));
        assert_eq!(normalize("AMC (Plus Full HD)"), normalize("AMC+"));
        // A quality's own plus is the quality's.
        assert_eq!(normalize("DE| RTL (HD+)"), normalize("DE| RTL HD"));
        assert_eq!(normalize("Sky Sports [4K+]"), "skysports");
    }

    #[test]
    fn greek_names_are_compared_whatever_their_case() {
        // A capital sigma is a small one wherever it stands in its word.
        assert_eq!(normalize("ΕΛΛΗΝΙΚΟΣ FM"), normalize("Ελληνικός FM"));
    }

    #[tokio::test]
    async fn a_guide_cut_within_a_program_left_out_broke_off() {
        let from = xmltv::parse_time("20261029000000").unwrap();
        // The program is long over, so skipped to its end: which never comes.
        let cut = "<tv><channel id=\"a\"><display-name>A</display-name></channel>\
                   <programme start=\"20200101000000\" stop=\"20200101010000\" channel=\"a\"><title>Long gone</title>";
        let error = read_file(cut.as_bytes(), from, from + 86_400).await.unwrap_err();
        assert!(error.to_string().starts_with("the guide broke off before its end"), "{error:#}");
        // One with programs ahead is left at its title when listed: cut in
        // what follows, where most of a guide's bytes are.
        let ahead = "<tv><channel id=\"a\"><display-name>A</display-name></channel>\
                     <programme start=\"20991231000000\" stop=\"20991231010000\" channel=\"a\"><title>To come</title><desc>About";
        let error = read_file(ahead.as_bytes(), from, i64::MAX / 2).await.unwrap_err();
        assert!(error.to_string().starts_with("the guide broke off before its end"), "{error:#}");
    }

    #[test]
    fn a_name_as_the_guide_writes_it_comes_before_one_only_alike() {
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        // As a provider lists them: a channel for each stream, named as the
        // stream is, each with programs of its own.
        let channels = [
            channel("cuatro.es", "ES| CUATRO"),
            channel("cuatro-event.es", "ES| CUATRO [LIVEEVENT]"),
            channel("kids-4k.fr", "FR| CANAL+ KIDS 4K"),
            channel("kids.fr", "FR| CANAL+ KIDS FHD"),
        ];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.matching("", "ES| CUATRO"), Some("cuatro.es"));
        assert_eq!(index.matching("", "ES| CUATRO [LIVEEVENT]"), Some("cuatro-event.es"));
        assert_eq!(index.matching("", "es| cuatro [liveevent] "), Some("cuatro-event.es"));
        assert_eq!(index.matching("", "FR| CANAL+ KIDS FHD"), Some("kids.fr"));
        // Only alike: the first listed, as before.
        assert_eq!(index.matching("", "ES| CUATRO HD"), Some("cuatro.es"));
        assert_eq!(index.matching("", "FR| CANAL+ KIDS HD"), Some("kids-4k.fr"));
    }

    #[test]
    fn a_region_in_brackets_is_the_region_before_the_name() {
        assert_eq!(normalize("Sky Sports (UK)"), normalize("UK| Sky Sports HD"));
        assert_eq!(normalize("Sky Sports [UK] FHD"), "ukskysports");
        assert_ne!(normalize("Sky Sports (UK)"), normalize("Sky Sports (DE)"));
        assert_ne!(normalize("Sky Sports (UK)"), normalize("Sky Sports"));
        // Said twice, it is said once.
        assert_eq!(normalize("UK: Sky One (UK)"), normalize("UK: Sky One"));
        // Other words in brackets are tags, a country's code within more words too.
        assert_eq!(normalize("Disney (Kids)"), "disney");
        assert_eq!(normalize("Sky News (TV)"), "skynews");
        assert_eq!(normalize("Sky News (UK backup)"), "skynews");
        // A feed comes before a region, which a name of nothing else keeps.
        assert_ne!(normalize("HBO (US) (East)"), normalize("HBO (US)"));
        assert_eq!(normalize("(UK)"), "uk");
    }

    #[test]
    fn raw_after_wwe_is_its_name() {
        assert_ne!(normalize("US| WWE Raw"), normalize("US| WWE HD"));
        assert_eq!(normalize("US| WWE RAW FHD"), normalize("US| WWE Raw"));
        // Anywhere else at a name's end it is the stream's quality.
        assert_eq!(normalize("PL-VIP| AXN RAW"), normalize("PL-VIP| AXN HD"));
        assert_eq!(normalize("ES| MTV HD ᴿᴬᵂ"), "esmtv");
    }

    #[test]
    fn a_name_with_its_bracketed_words_finds_the_channel_named_with_them() {
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        let channels = [
            channel("bbc1.lon", "BBC One"),
            channel("bbc1.scot", "BBC One Scotland"),
            channel("c5.uk", "Channel 5"),
            channel("c5plus1.uk", "Channel 5 +1"),
        ];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.matching("", "BBC One (Scotland)"), Some("bbc1.scot"));
        assert_eq!(index.matching("", "BBC One [Scotland] HD"), Some("bbc1.scot"));
        assert_eq!(index.matching("", "BBC One HD (backup)"), Some("bbc1.lon"));
        // A shift said with more words is the shift.
        assert_eq!(index.matching("", "Channel 5 (+1 hour)"), Some("c5plus1.uk"));
        assert_eq!(index.matching("", "Channel 5 (Plus 1)"), Some("c5plus1.uk"));
        assert_eq!(index.matching("", "Channel 5 (backup)"), Some("c5.uk"));
        assert_eq!(normalize("Channel 5 (+1 hour)"), normalize("Channel 5 +1"));
        assert_eq!(normalize_tagged("BBC One (Scotland)"), normalize("BBC One Scotland"));
        // A feed with the shift keeps both; a quality isn't a shift.
        assert_eq!(normalize("ITV (+1 North)"), normalize("ITV +1 North"));
        assert_eq!(normalize("Sky Cinema (+4K)"), "skycinema");
        // A plus ending the name before its bracket is still the word.
        let channels = [channel("amc.us", "AMC (US)"), channel("amcplus.us", "AMC+ (US)")];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.matching("", "AMC+ [US] HD"), Some("amcplus.us"));
        assert_eq!(index.matching("", "AMC (US) HD"), Some("amc.us"));
    }

    #[test]
    fn channels_named_alike_only_without_their_brackets_are_a_guess() {
        let channel =
            |id: &str, name: &str| xmltv::GuideChannel { id: id.into(), names: vec![name.into()], icon: None };
        let channels = [
            channel("itv.lon", "ITV (London)"),
            channel("itv.wales", "ITV (Wales)"),
            channel("bbc1.hd", "UK| BBC One HD"),
            channel("bbc1.backup", "UK| BBC One [Backup]"),
            channel("one.hd", "UK| Sky One HD"),
            channel("one.sd", "UK| Sky One SD"),
            channel("empty.lon", "Channel 5 (London)"),
            channel("c5.wales", "Channel 5 (Wales)"),
        ];
        let scheduled = channels.iter().map(|c| c.id.clone()).filter(|id| id != "empty.lon").collect();
        let index = GuideIndex::new(&channels, &scheduled);
        // Which region would be a guess; its own name finds it.
        assert_eq!(index.matching("", "ITV (Granada)"), None);
        assert_eq!(index.matching("", "ITV HD"), None);
        assert_eq!(index.matching("", "ITV (Wales) HD"), Some("itv.wales"));
        // One named without brackets is the channel; a quality is the same one.
        assert_eq!(index.matching("", "BBC One (UK)"), Some("bbc1.hd"));
        assert_eq!(index.matching("", "UK| Sky One"), Some("one.hd"));
        // The only one with programs is no guess.
        assert_eq!(index.matching("", "Channel 5 (Granada)"), Some("c5.wales"));
        // A name its brackets don't find reaches the rule: a quality is the same channel.
        assert_eq!(index.tagged.get("ukskyonebackup"), None);
        assert_eq!(index.matching("", "UK| Sky One [Backup]"), Some("one.hd"));

        let channels = [
            channel("bbc1.uk", "BBC One (UK)"),
            channel("bbc1.uk-backup", "BBC One (UK) [Backup]"),
            channel("bbc1.scot", "UK| BBC One (Scotland)"),
            channel("main.vip", "UK| Sky Sports Main Event [VIP]"),
            channel("main.backup", "UK| Sky Sports Main Event [Backup 2]"),
            channel("cuatro.es", "ES| CUATRO [Backup]"),
            channel("cuatro-event.es", "ES| CUATRO [LIVEEVENT]"),
        ];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        // A region in brackets is no tag: the one named with it alone is the channel.
        assert_eq!(index.matching("", "UK| BBC One FHD"), Some("bbc1.uk"));
        // A provider's streams of a channel are one channel.
        assert_eq!(index.matching("", "UK| Sky Sports Main Event HD"), Some("main.vip"));
        // A live event isn't a stream of the channel; a backup is.
        assert_eq!(index.matching("", "ES| CUATRO HD"), Some("cuatro.es"));

        // The one named without brackets is the channel, wherever it's listed.
        let channels = [
            channel("bbc1.scot", "UK| BBC One (Scotland)"),
            channel("bbc1.hd", "UK| BBC One HD"),
            channel("espn.audio", "US| ESPN [Multi Audio]"),
            channel("espn.subs", "US| ESPN (Multi-Sub)"),
            channel("espn.ny", "US| ESPN (New York)"),
            channel("c4.shift", "Channel 4 (+1 hour)"),
            channel("c4.shift-lon", "Channel 4 (+1) (London)"),
        ];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.tagged.get("bbconeuk"), None);
        assert_eq!(index.matching("", "BBC One (UK)"), Some("bbc1.hd"));
        // Streams with more to say of them are streams still.
        assert_eq!(index.matching("", "US| ESPN HD"), Some("espn.audio"));
        // A shift said with more words is the shift alone.
        assert_eq!(index.matching("", "Channel 4 +1"), Some("c4.shift"));

        // A country after the name, in brackets or not, finds the one written the other way.
        let channels = [channel("ss.uk", "Sky Sports UK"), channel("disc.uk", "Discovery (UK)")];
        let scheduled = channels.iter().map(|c| c.id.clone()).collect();
        let index = GuideIndex::new(&channels, &scheduled);
        assert_eq!(index.matching("", "Sky Sports (UK)"), Some("ss.uk"));
        assert_eq!(index.matching("", "Discovery UK"), Some("disc.uk"));
        // A stream's words in brackets written wide are a stream's too.
        assert_eq!(compared_name("BBC One ［Backup］", Brackets::Weigh), compared_name("BBC One", Brackets::Weigh));
    }

    #[test]
    fn a_bracket_holding_a_digit_is_a_tag_unless_a_number_or_a_shift() {
        assert_eq!(normalize("GR| NOVASPORTS 1 (B1)"), normalize("GR| NOVASPORTS 1 HD"));
        assert_eq!(normalize("Sky Sport (Backup 1)"), "skysport");
        assert_eq!(normalize("Sky Sport [VIP 24/7]"), "skysport");
        assert_eq!(normalize("Sky Sport (2026-12-12 11:55:00)"), "skysport");
        assert_eq!(normalize("US (ESPN+ 289) | Football"), "usfootball");
        // A number alone, a shift and a feed stay.
        assert_eq!(normalize("US| ABC [2] HD"), "usabc2");
        assert_ne!(normalize("Channel 4 (+1)"), normalize("Channel 4"));
        assert_ne!(normalize("Sky Cinema (+24)"), normalize("Sky Cinema"));
        assert_ne!(normalize("HBO (West)"), normalize("HBO"));
    }

    #[test]
    fn a_source_can_have_its_groups_a_to_z() {
        let groups = |names: &[(i64, &'static str)]| names.iter().map(|&(s, n)| (s, n)).collect::<Vec<_>>();
        let listed = groups(&[
            (1, "US Sports"),
            (1, "Canada News"),
            (1, "|UK| Sport"),
            (1, "Sports 10"),
            (1, "US News"),
            (1, "sports 2"),
            (2, "Zed"),
            (2, "Alpha"),
        ]);
        assert_eq!(
            arrange_groups(listed.clone(), |n| n, &HashSet::from([1])),
            ["Canada News", "sports 2", "Sports 10", "|UK| Sport", "US News", "US Sports", "Zed", "Alpha"],
            "the first source's A to Z, the second's as its provider gives them"
        );
        assert_eq!(
            arrange_groups(listed.clone(), |n| n, &HashSet::new()),
            listed.iter().map(|(_, n)| *n).collect::<Vec<_>>(),
            "the provider's order"
        );
        // Sources whose channels' numbers interleave keep their groups where
        // the lineup puts them; one sorted sorts its own in their places.
        let mixed = groups(&[(2, "News"), (1, "Zed"), (2, "Films"), (1, "Alpha")]);
        assert_eq!(
            arrange_groups(mixed.clone(), |n| n, &HashSet::new()),
            ["News", "Zed", "Films", "Alpha"],
            "the lineup's order, whatever the sources' ids"
        );
        assert_eq!(arrange_groups(mixed.clone(), |n| n, &HashSet::from([1])), ["News", "Alpha", "Films", "Zed"]);
        assert_eq!(arrange_groups(mixed, |n| n, &HashSet::from([1, 2])), ["Films", "Alpha", "News", "Zed"]);
    }

    #[test]
    fn a_guide_address_is_a_web_address_in_any_case() {
        for address in ["https://e.test/g.xml", "HTTPS://e.test/g.xml", "Http://e.test/g.xml.gz#one.us"] {
            assert!(is_guide_address(address), "{address}");
        }
        for value in ["one.us", "file:///etc/passwd", "FILE:///etc/passwd", "ftp://e.test/g.xml", "https://", "/g.xml"]
        {
            assert!(!is_guide_address(value), "{value}");
        }
    }

    #[test]
    fn a_guide_error_names_the_first_few() {
        assert_eq!(guide_error(&[]), None);
        let errors: Vec<String> = (1..=8).map(|n| format!("Channel {n}: gone")).collect();
        assert_eq!(guide_error(&errors[..2]).as_deref(), Some("Channel 1: gone; Channel 2: gone"));
        let error = guide_error(&errors).unwrap();
        assert!(error.starts_with("Channel 1: gone; ") && error.ends_with("Channel 5: gone; and 3 more"), "{error}");
    }

    #[test]
    fn groups_are_told_by_their_region() {
        assert_eq!(split_region("UK| SPORTS"), Some(("UK", "SPORTS")));
        assert_eq!(split_region("|AR| MBC"), Some(("AR", "MBC")));
        assert_eq!(split_region("GR| ΓΕΝΙΚΆ/GENERAL"), Some(("GR", "ΓΕΝΙΚΆ/GENERAL")));
        assert_eq!(split_region("[DE] Sport"), Some(("DE", "Sport")));
        assert_eq!(split_region("FR: Cinéma"), Some(("FR", "Cinéma")));
        assert_eq!(split_region("Live: Sport"), None);
        assert_eq!(split_region("24/7 SHOWS VIP"), None);
        assert_eq!(split_region("UK|"), None);
        assert_eq!(Group::new("US| ESPN+ PPV").label, "ESPN+ PPV");
        assert_eq!(Group::new("News").region, None);
    }

    #[test]
    fn settings_are_checked() {
        assert!(LiveSettings::default().check().is_ok());
        assert!(LiveSettings { timeshift_minutes: 0, ..Default::default() }.check().is_err());
        assert!(LiveSettings { max_height: Some(100), ..Default::default() }.check().is_err());
    }
}

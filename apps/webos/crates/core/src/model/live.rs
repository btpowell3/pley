//! Live TV: the summary, channels and programs, categories, the guide,
//! watching, and the answers of a source whose connections are all in use.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Control, DeviceKind, is_false, nd, wire_enum};
use crate::recordings::{LiveViews, live_views};

/// `GET /api/live`: whether to show Live TV. `allowed`: it is open to this
/// profile; `available`: and it has channels; `has_recordings`: the profile
/// sees recordings. The rail shows Live TV with either ([`LiveSummary::shown`]).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveSummary {
    #[serde(default, deserialize_with = "nd")]
    pub available: bool,
    #[serde(default, deserialize_with = "nd")]
    pub allowed: bool,
    #[serde(default, deserialize_with = "nd")]
    pub channels: i64,
    /// Sources set up (administrators; 0 for others).
    #[serde(default, deserialize_with = "nd")]
    pub sources: i64,
    /// The channels watched last, newest first.
    #[serde(default, deserialize_with = "nd")]
    pub recent: Vec<i64>,
    /// The profile sees recordings (its own, or those shared with it), recording on or not. A
    /// server from before recordings leaves it out.
    #[serde(default, deserialize_with = "nd")]
    pub has_recordings: bool,
}

impl LiveSummary {
    /// Its views ([`live_views`]).
    pub fn views(&self) -> LiveViews {
        live_views(self.available, self.has_recordings)
    }

    /// Whether Live TV shows: it has channels, or recordings to play.
    pub fn shown(&self) -> bool {
        self.views().shown
    }
}

wire_enum! {
    /// Where a recording is (`LiveRecording.state`).
    pub enum RecordingState or Unknown {
        #[default]
        Scheduled = "scheduled",
        Recording = "recording",
        Done = "done",
        Failed = "failed",
        /// Its file is gone.
        Deleted = "deleted",
        /// Its file isn't where it was.
        Missing = "missing",
        /// A state a newer server added.
        Unknown = "unknown",
    }
}

/// A recording of `GET /api/live/recordings` (docs/API.md, "Recordings"), with the fields the
/// app's Recordings view uses; the others are left out. Times are unix seconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveRecording {
    pub id: i64,
    #[serde(default, deserialize_with = "nd")]
    pub state: RecordingState,
    /// Its item once done: it plays through `/api/items/{id}` and `/api/playback`, and
    /// `/api/items/{id}/images/thumb` is its picture.
    pub item_id: Option<i64>,
    #[serde(default, deserialize_with = "nd")]
    pub title: String,
    pub subtitle: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    /// The program's start, as the guide had it.
    #[serde(default, deserialize_with = "nd")]
    pub start: i64,
    #[serde(default, deserialize_with = "nd")]
    pub channel_name: String,
    /// The guide names it a film.
    #[serde(default, deserialize_with = "nd")]
    pub film: bool,
    /// What the recordings of one show share (its title, folded).
    #[serde(default, deserialize_with = "nd")]
    pub group: String,
    /// Where the profile stopped watching it.
    #[serde(default, deserialize_with = "nd")]
    pub position_ms: i64,
    #[serde(default, deserialize_with = "nd")]
    pub watched: bool,
    /// How long it plays, once done.
    pub duration_ms: Option<i64>,
}

/// A program of the guide. Times are unix seconds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveProgram {
    #[serde(default, deserialize_with = "nd")]
    pub channel_id: i64,
    #[serde(default, deserialize_with = "nd")]
    pub start: i64,
    #[serde(default, deserialize_with = "nd")]
    pub stop: i64,
    #[serde(default, deserialize_with = "nd")]
    pub title: String,
    pub subtitle: Option<String>,
    pub description: Option<String>,
    #[serde(default, deserialize_with = "nd")]
    pub categories: Vec<String>,
    /// The picture's address on the server, when the guide has one.
    pub image: Option<String>,
    pub season: Option<i64>,
    pub episode: Option<i64>,
    #[serde(default, deserialize_with = "nd")]
    pub is_new: bool,
    /// Shown as it happens (a match, the news).
    #[serde(default, deserialize_with = "nd")]
    pub is_live: bool,
    pub rating: Option<String>,
}

impl LiveProgram {
    /// On at `now` (unix seconds).
    pub fn airing_at(&self, now: i64) -> bool {
        self.start <= now && self.stop > now
    }

    /// How far it is at `now`, from 0 to 1.
    pub fn progress_at(&self, now: i64) -> f32 {
        ((now - self.start) as f32 / (self.stop - self.start).max(1) as f32).clamp(0.0, 1.0)
    }

    /// `S2 E14`, or `E14`, when the guide numbers the episode.
    pub fn episode_label(&self) -> Option<String> {
        match (self.season, self.episode) {
            (Some(s), Some(e)) => Some(format!("S{s} E{e}")),
            (None, Some(e)) => Some(format!("E{e}")),
            _ => None,
        }
    }
}

/// A channel of the lineup with what's on now and next.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveChannel {
    pub id: i64,
    #[serde(default, deserialize_with = "nd")]
    pub source_id: i64,
    #[serde(default, deserialize_with = "nd")]
    pub name: String,
    /// A string: `101`, `5.1`.
    pub number: Option<String>,
    #[serde(default, deserialize_with = "nd")]
    pub group: String,
    /// The logo's address on the server.
    pub logo: Option<String>,
    #[serde(default, deserialize_with = "nd")]
    pub favorite: bool,
    /// The guide has programs for it.
    #[serde(default, deserialize_with = "nd")]
    pub has_guide: bool,
    pub now: Option<LiveProgram>,
    pub next: Option<LiveProgram>,
}

impl LiveChannel {
    /// What is on at `now` (unix seconds); none once the listed ones ended.
    pub fn on_at(&self, now: i64) -> Option<&LiveProgram> {
        self.now.as_ref().filter(|p| p.airing_at(now)).or_else(|| self.next.as_ref().filter(|p| p.airing_at(now)))
    }

    /// What comes after [`LiveChannel::on_at`]: `next`, or what was listed as now when it hasn't begun.
    pub fn next_at(&self, now: i64) -> Option<&LiveProgram> {
        let listed = [self.now.as_ref(), self.next.as_ref()];
        match self.on_at(now) {
            None => listed.into_iter().flatten().find(|p| p.start > now),
            Some(on) => listed.into_iter().flatten().find(|p| p.start >= on.stop),
        }
    }
}

/// A group of channels as the provider names it: `region` is the `UK` of `UK| Sport`, `label` the rest.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveGroup {
    #[serde(default, deserialize_with = "nd")]
    pub name: String,
    pub region: Option<String>,
    #[serde(default, deserialize_with = "nd")]
    pub label: String,
    #[serde(default, deserialize_with = "nd")]
    pub count: i64,
}

impl LiveGroup {
    /// The label to show: the label, else the whole name.
    pub fn shown_label(&self) -> &str {
        if self.label.is_empty() { &self.name } else { &self.label }
    }
}

/// `GET /api/live/groups`: the groups in the lineup's order and the counts of the lists.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveGroups {
    #[serde(default, deserialize_with = "nd")]
    pub total: i64,
    #[serde(default, deserialize_with = "nd")]
    pub favorites: i64,
    #[serde(default, deserialize_with = "nd")]
    pub recent: i64,
    #[serde(default, deserialize_with = "nd")]
    pub groups: Vec<LiveGroup>,
}

/// `GET /api/live/browse`: `channels` from `offset` of a list of `total`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveChannelPage {
    #[serde(default, deserialize_with = "nd")]
    pub total: i64,
    #[serde(default, deserialize_with = "nd")]
    pub offset: i64,
    #[serde(default, deserialize_with = "nd")]
    pub channels: Vec<LiveChannel>,
}

/// Which channels a list has (`category` of `GET /api/live/browse`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum LiveCategory {
    #[default]
    All,
    Favorites,
    Recent,
    /// One group's, by its name.
    Group(String),
}

impl LiveCategory {
    /// How it is kept: `all`, `favorites`, `recent` or `group:<name>` (the TV's `pley.live.category`).
    pub fn key(&self) -> String {
        match self {
            LiveCategory::All => "all".into(),
            LiveCategory::Favorites => "favorites".into(),
            LiveCategory::Recent => "recent".into(),
            LiveCategory::Group(name) => format!("group:{name}"),
        }
    }

    /// `category` on the wire.
    pub fn wire(&self) -> &'static str {
        match self {
            LiveCategory::All => "all",
            LiveCategory::Favorites => "favorites",
            LiveCategory::Recent => "recent",
            LiveCategory::Group(_) => "group",
        }
    }

    /// The group's name for `group=`, for a group.
    pub fn group(&self) -> Option<&str> {
        match self {
            LiveCategory::Group(name) => Some(name),
            _ => None,
        }
    }

    /// The category kept as `key`; anything else is All.
    pub fn parse(key: &str) -> LiveCategory {
        match key {
            "favorites" => LiveCategory::Favorites,
            "recent" => LiveCategory::Recent,
            _ => match key.strip_prefix("group:") {
                Some(name) => LiveCategory::Group(name.to_string()),
                None => LiveCategory::All,
            },
        }
    }
}

/// `GET /api/live/guide`: the programs between `from` and `to` (unix seconds), by channel id.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveGuide {
    #[serde(default, deserialize_with = "nd")]
    pub from: i64,
    #[serde(default, deserialize_with = "nd")]
    pub to: i64,
    /// Keyed by channel id (strings on the wire).
    #[serde(default, deserialize_with = "nd")]
    pub programs: BTreeMap<i64, Vec<LiveProgram>>,
}

/// The body of `POST /api/live/channels/{id}/watch`: `client_id` ends what
/// this TV watched before; `keyed_urls` because the TV's player sends no
/// headers; `take_over`, every connection being in use, is the channel whose
/// connection to take; `controls` and `device_kind` as a play request's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WatchRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(default, deserialize_with = "nd", skip_serializing_if = "is_false")]
    pub keyed_urls: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub take_over: Option<i64>,
    #[serde(default, deserialize_with = "nd", skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Control>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device_kind: Option<DeviceKind>,
}

/// `POST /api/live/channels/{id}/watch`'s answer: the live playlist's
/// address (keyed when asked), watched as `session_id` until
/// `DELETE /api/live/sessions/{session}` or 45 s without a request.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveWatching {
    #[serde(default, deserialize_with = "nd")]
    pub session_id: String,
    #[serde(default, deserialize_with = "nd")]
    pub url: String,
    /// `hls`.
    #[serde(default, deserialize_with = "nd")]
    pub kind: String,
    pub channel: Option<LiveChannel>,
}

/// `GET /api/live/sessions/{session}/plan`: what the channel carries and
/// what the transcoder makes of it (`video`: `copy`, `none` or the encoder;
/// `audio`: `copy`, `aac` or `none`), with what the provider sends now.
/// Answers `null` while unknown. An older server leaves out the bit depth,
/// what a transcode makes and `kbps` (0).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LivePlan {
    pub video_codec: Option<String>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    pub frame_rate: Option<f64>,
    #[serde(default, deserialize_with = "nd")]
    pub interlaced: bool,
    /// The provider's video: 8, 10 or 12; none when unknown, taken as 8.
    pub bit_depth: Option<i64>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<i64>,
    #[serde(default, deserialize_with = "nd")]
    pub video: String,
    #[serde(default, deserialize_with = "nd")]
    pub audio: String,
    /// A transcode's lines; none when the video is copied.
    pub out_height: Option<i64>,
    /// A transcode's video bitrate, in kbit/s; none when the video is copied.
    pub video_kbps: Option<i64>,
    /// The server's Deinterlace setting: interlaced video is made progressive; none (taken as
    /// on) from an older server.
    #[serde(default)]
    pub deinterlace: Option<bool>,
    /// What the provider sends now, in kbit/s; 0 at first.
    #[serde(default, deserialize_with = "nd")]
    pub kbps: i64,
}

impl LivePlan {
    /// Its video is interlaced and the server makes it progressive: the server's to convert.
    pub fn made_progressive(&self) -> bool {
        self.interlaced && self.deinterlace != Some(false)
    }

    /// The channel is sent as it is (or without picture or sound).
    pub fn direct(&self) -> bool {
        let as_is = |s: &str| s == "copy" || s == "none";
        as_is(&self.video) && as_is(&self.audio)
    }
}

/// A connection of a source whose connections are all in use (a `409`'s
/// `connections`): the channel it watches, who (named to administrators
/// only), how many, whether only you do, whether a recording holds it (watched
/// or not), and whether you may take it over: never one a recording holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BusyConnection {
    #[serde(default, deserialize_with = "nd")]
    pub channel_id: i64,
    #[serde(default, deserialize_with = "nd")]
    pub channel_name: String,
    #[serde(default, deserialize_with = "nd")]
    pub watchers: Vec<String>,
    #[serde(default, deserialize_with = "nd")]
    pub people: i64,
    #[serde(default, deserialize_with = "nd")]
    pub yours: bool,
    /// A server from before recordings leaves it out.
    #[serde(default, deserialize_with = "nd")]
    pub recording: bool,
    #[serde(default, deserialize_with = "nd")]
    pub can_take_over: bool,
}

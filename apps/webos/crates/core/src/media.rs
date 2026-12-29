//! The player engine: what plays a video or a song for the playback
//! controller. On the TV it is LG's media pipeline (uMediaServer, in
//! `pley-webos`); in the simulator and tests, `pley-player`'s `SimEngine`.
//!
//! The controller owns one engine, sends it commands and drains its events
//! every frame; the engine never calls back.

use pley_base::Rect;

use crate::device::OwnPlayer;
use crate::model::DynamicRange;

/// What kind of address an engine opens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MediaKind {
    /// A video or song stream from `master.m3u8` or `index.m3u8`.
    Hls,
    /// The file as it is (direct play), with `Range` seeks.
    File,
    /// A Live TV channel's sliding HLS window: no end, no seeking back past it.
    LiveHls,
    /// A Live TV channel's MPEG-TS as the provider sends it.
    LiveTs,
}

impl MediaKind {
    /// A Live TV channel.
    pub fn is_live(self) -> bool {
        matches!(self, MediaKind::LiveHls | MediaKind::LiveTs)
    }

    /// An HLS playlist rather than a file.
    pub fn is_hls(self) -> bool {
        matches!(self, MediaKind::Hls | MediaKind::LiveHls)
    }
}

/// The video stream's facts, from the item's details: what LG's pipeline
/// declares as its ceilings for HLS (`adaptiveStreaming`) so it sets the
/// decoder up for the largest picture at once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoFacts {
    /// ffprobe's name (`hevc`); `unknown` for a transcode's output.
    pub codec: String,
    pub width: u32,
    pub height: u32,
    pub frame_rate: Option<f64>,
    pub dynamic_range: DynamicRange,
    pub dv_profile: Option<i64>,
    pub bit_depth: Option<u32>,
}

/// The audio stream's facts: none when the server converts the sound.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioFacts {
    pub codec: String,
    pub channels: Option<u32>,
}

/// What to open.
#[derive(Clone, Debug, PartialEq)]
pub struct LoadRequest {
    /// Absolute and keyed (`/api/media/pley_mk_…/master.m3u8`): LG's pipeline
    /// sends no headers, so the address carries its own key. Never logged.
    pub url: String,
    pub kind: MediaKind,
    /// Where to start, in ms of the file's time (0 for live).
    pub start_ms: u64,
    /// A file's container (`mkv`, `mp4`) or MIME type; none for HLS.
    pub container: Option<String>,
    pub video: Option<VideoFacts>,
    pub audio: Option<AudioFacts>,
    /// Which of a file's audio tracks is to play, as `select_audio` takes it: an engine that can
    /// starts with it. It is asked to switch all the same once it lists them.
    pub audio_ordinal: Option<usize>,
    /// The item's duration, before the engine knows it.
    pub duration_hint_ms: Option<u64>,
    /// Play as soon as it can; false opens it paused (a seek preview kept, a stream prepared).
    pub autoplay: bool,
    /// Let the display follow the video's frame rate, where the device can switch it
    /// ([`crate::Device::matches_frame_rate`]): Settings' choice for a video, never asked of a
    /// live channel or music.
    pub match_frame_rate: bool,
    /// The app's own player is to play it, for what this says of it: the server sends the file as it
    /// is because of what that player adds.
    pub own_player: Option<OwnPlayer>,
}

impl LoadRequest {
    /// A request for `url` of `kind`, from the start, playing at once.
    pub fn new(url: impl Into<String>, kind: MediaKind) -> LoadRequest {
        LoadRequest {
            url: url.into(),
            kind,
            start_ms: 0,
            container: None,
            video: None,
            audio: None,
            audio_ordinal: None,
            duration_hint_ms: None,
            autoplay: true,
            match_frame_rate: false,
            own_player: None,
        }
    }
}

/// One audio track of what plays, in the file's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioTrack {
    /// Its place among the file's audio tracks, from 0: what `select_audio` takes.
    pub ordinal: usize,
    /// ISO 639 as the pipeline says it.
    pub language: Option<String>,
    pub codec: Option<String>,
    pub channels: Option<u32>,
}

/// What an engine tells the controller.
#[derive(Clone, Debug, PartialEq)]
pub enum EngineEvent {
    /// The source is open; its duration once known (none for live).
    Loaded {
        duration_ms: Option<u64>,
    },
    AudioTracks(Vec<AudioTrack>),
    /// The picture's size, rate and range as decoded.
    VideoInfo {
        width: u32,
        height: u32,
        fps: Option<f32>,
        dynamic_range: DynamicRange,
    },
    /// The first picture is on screen: the curtain can go.
    FirstPicture,
    Playing,
    Paused,
    /// Buffering while playing (not a seek), and its end.
    Waiting(bool),
    /// How much is loaded ahead of the position.
    Buffered {
        ahead_ms: u64,
    },
    Ended,
    /// What [`PlayerEngine::queue_next`] or [`PlayerEngine::swap`] was given plays now, without a
    /// gap: positions and events are its own from here on.
    Next,
    /// The sound plays at normal speed alone, whatever [`PlayerEngine::set_rate`] was told before
    /// the engine knew it: it goes to a receiver as it is.
    KeepsSpeed,
    /// The engine failed. `before_first_picture`: the load itself failed.
    Error {
        code: i32,
        message: String,
        before_first_picture: bool,
    },
}

/// What Playback details shows of the engine.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EngineStats {
    /// "webOS media pipeline".
    pub player: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub video_codec: Option<String>,
    pub fps: Option<f32>,
    /// "HDR10", "Dolby Vision"… as the pipeline reports it.
    pub dynamic_range: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<u32>,
    pub bitrate_kbps: Option<u32>,
    pub buffered_ahead_ms: Option<u64>,
    /// Frame counts, when the engine can tell (LG's pipeline can't).
    pub dropped_frames: Option<u64>,
    pub total_frames: Option<u64>,
    /// The most frames dropped one after another since the source opened, when the engine can tell.
    pub longest_drop: Option<u64>,
    /// How fast the TV's whole network receives, in bits per second: the fastest second of the
    /// last ten, where the engine doesn't say how fast its own downloads go. None while unknown,
    /// and from [`PlayerEngine::stats`]: [`PlayerEngine::network_bps`] says it.
    pub network_bps: Option<u64>,
    /// The mode the TV is in and the range it is sent, "3840×2160 at 23.976 Hz · HDR10", when the
    /// engine can tell (LG's pipeline can't).
    pub display: Option<String>,
    /// Who decodes the sound, "Passed through as TrueHD", when the engine can tell (LG's pipeline
    /// can't).
    pub audio_output: Option<String>,
    /// Anything else worth a line: label, value.
    pub extra: Vec<(String, String)>,
}

/// Plays one source at a time.
pub trait PlayerEngine: Send {
    /// Opens `req`, closing what played before.
    fn load(&mut self, req: LoadRequest);
    /// Plays (or goes on playing).
    fn play(&mut self);
    /// Pauses where it is.
    fn pause(&mut self);
    /// Moves to `position_ms` of the file's time.
    fn seek(&mut self, position_ms: u64);
    /// Plays at `rate` with sound; false when the engine can't.
    fn set_rate(&mut self, rate: f32) -> bool;
    /// Whether sound that goes to a receiver as it is plays at other speeds than 1 too. Where it
    /// doesn't, the server converts that sound for them.
    fn speeds_passed_sound(&self) -> bool {
        true
    }
    /// Switches to the file's `ordinal`-th audio track; false when it can't.
    fn select_audio(&mut self, ordinal: usize) -> bool;
    /// Where the picture goes: none for the full screen, or a rectangle in dp
    /// on the 960×540 canvas (the picture moved aside for a panel).
    fn set_video_rect(&mut self, rect: Option<Rect>);
    /// Closes the source; the engine may load again.
    fn unload(&mut self);
    /// Opens `next` behind what plays, to go on into it without a gap ([`EngineEvent::Next`] says
    /// when); none takes the last one back, as `load` and `unload` do. False when the engine can't:
    /// the next source is then loaded once this one ends. Asked with none, it says whether the
    /// engine can at all.
    fn queue_next(&mut self, _next: Option<LoadRequest>) -> bool {
        false
    }
    /// Plays the sound `ms` later than the picture (earlier below 0), for this source and the
    /// next; false when the engine can't.
    fn set_audio_delay(&mut self, _ms: i32) -> bool {
        false
    }
    /// Whether the last picture stays on screen while [`PlayerEngine::load`] opens the next
    /// stream, until that stream's own first picture ([`EngineEvent::FirstPicture`]). Automatic
    /// then moves between qualities both ways (docs/QUALITY.md); on an engine that goes black in
    /// between, as LG's pipeline does, it leaves a stream that plays well alone.
    fn keeps_picture(&self) -> bool {
        false
    }
    /// Goes on with `next`, the same video in another stream, once what plays reaches
    /// `next.start_ms`, a few seconds ahead: what plays plays on until then while `next` opens
    /// beside it, at the speed and the audio delay set. [`EngineEvent::Next`] says when it plays,
    /// then its own `Loaded`, `AudioTracks` and `VideoInfo`. One that can't be opened is let go
    /// without a word, and the player loads it after a while. None takes the last one back, as
    /// `load`, `seek` and `unload` do. False when the engine can't: `next` is loaded instead.
    fn swap(&mut self, _next: Option<LoadRequest>) -> bool {
        false
    }
    /// How fast the player's own downloads come in, in kbps, by its last ones; none while it
    /// can't tell. Asked twice a second while a video plays in Automatic, so it only reads what
    /// the engine knows already.
    fn download_kbps(&self) -> Option<f64> {
        None
    }
    /// The events since the last call, in order.
    fn events(&mut self) -> Vec<EngineEvent>;
    /// Where playing is, in ms of the file's time.
    fn position_ms(&self) -> u64;
    /// Where the player itself last said it is, in ms, with nothing run on past it; none until
    /// it says. Whoever watches for a player that stands still asks this:
    /// [`PlayerEngine::position_ms`] may run on between a pipeline's reports.
    fn reported_ms(&self) -> Option<u64> {
        Some(self.position_ms())
    }
    /// What Playback details shows, but the network's speed.
    fn stats(&self) -> EngineStats;
    /// Whether the source has a picture, as the player lists its streams: false only when it lists
    /// sound and no video, none while it can't say. A picture's size isn't asked: a player may not
    /// give it.
    fn has_video(&self) -> Option<bool> {
        None
    }
    /// How fast the TV's whole network receives ([`EngineStats::network_bps`]), for Info and the
    /// readout alone: it may read a file, so what runs all through playback never asks. None
    /// where it can't tell.
    fn network_bps(&self) -> Option<u64> {
        None
    }
}

/// An engine that plays nothing and says nothing, recording what it was
/// told: for tests and screens that need an engine but no playback.
#[derive(Debug, Default)]
pub struct NullEngine {
    /// Every command, in words (`load http://…`, `seek 1000`…).
    pub commands: Vec<String>,
    position_ms: u64,
}

impl PlayerEngine for NullEngine {
    fn load(&mut self, req: LoadRequest) {
        self.position_ms = req.start_ms;
        self.commands.push(format!("load {:?} {}", req.kind, req.start_ms));
    }

    fn play(&mut self) {
        self.commands.push("play".into());
    }

    fn pause(&mut self) {
        self.commands.push("pause".into());
    }

    fn seek(&mut self, position_ms: u64) {
        self.position_ms = position_ms;
        self.commands.push(format!("seek {position_ms}"));
    }

    fn set_rate(&mut self, rate: f32) -> bool {
        self.commands.push(format!("rate {rate}"));
        true
    }

    fn select_audio(&mut self, ordinal: usize) -> bool {
        self.commands.push(format!("audio {ordinal}"));
        true
    }

    fn set_video_rect(&mut self, rect: Option<Rect>) {
        self.commands.push(format!("rect {rect:?}"));
    }

    fn unload(&mut self) {
        self.commands.push("unload".into());
    }

    fn events(&mut self) -> Vec<EngineEvent> {
        Vec::new()
    }

    fn position_ms(&self) -> u64 {
        self.position_ms
    }

    fn stats(&self) -> EngineStats {
        EngineStats { player: "No player".into(), ..EngineStats::default() }
    }
}

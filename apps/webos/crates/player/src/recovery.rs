//! The recovery ladder (packages/tv/src/player/recovery.ts, the Android
//! app's `Recovery.kt`):
//!
//! - Audio the TV fails to play, in any session: a new session in the same
//!   mode whose capabilities leave that codec out (`refused_audio`), so the
//!   server plays another track as it is or converts this one, the video
//!   untouched; once per codec, never AAC. A remux or a transcode would only
//!   copy the same audio again: the server copies what the capabilities say
//!   plays. LG's pipeline doesn't tell its audio output's failures from its
//!   decoders', so every one counts at once (Android first gives an output
//!   that failed a new session as it was).
//! - Direct play the TV can't decode or open: a remux when the video is
//!   H.264 or HEVC and only the container or the audio failed, else a
//!   transcode; each once.
//! - 404 or 410 ("playback session expired") or an unreadable playlist: a
//!   new session at the position, at most 3 times.
//! - Network errors: a new session, at most 3.
//! - A 12 s stall: a direct play that has data but doesn't move becomes a
//!   transcode; a stream asks the server first; a stream that keeps
//!   stopping gets one new session, a starving one up to 3.
//! - Media that ends where it started, long before its end: a direct play
//!   becomes a transcode, a stream gets one new session, then it fails.
//!
//! Budgets start over after 5 s of playback and on Retry.

use std::collections::VecDeque;

use pley_core::model::{PlaybackMethod, PlaybackMode};
use pley_i18n::t;

/// Why a fallback plays something other than the original: the file didn't
/// play, its audio didn't (another track plays, or the same converted), or
/// it didn't play smoothly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FallbackReason {
    Unplayable,
    AudioUnplayable,
    NotSmooth,
}

/// Why playback gave up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
    Unplayable,
    Stuck,
    Short,
    Stopped,
    Network,
    Engine,
}

/// What went wrong in the TV's player, in the terms recovery decides on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EngineError {
    /// It can't decode or open this: `audio` when the audio failed, `container` when the file did.
    Unsupported {
        audio: bool,
        container: bool,
        detail: String,
    },
    Http {
        status: u16,
        detail: String,
    },
    /// 410: stopped from elsewhere.
    Stopped {
        message: Option<String>,
    },
    Playlist {
        detail: String,
    },
    Network {
        detail: String,
    },
    Other {
        detail: String,
    },
}

/// What recovery decided.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RecoveryAction {
    /// A new session at the position: in `mode` when it names one (a fallback kept for the item).
    NewSession {
        mode: Option<PlaybackMode>,
        reason: Option<FallbackReason>,
    },
    /// Ask the server how its transcode is doing, then call [`Recovery::after_server_check`].
    CheckServer,
    /// The server can't keep up: offer a lower quality, keep playing.
    SuggestLowerQuality,
    Fail {
        failure: Failure,
        detail: Option<String>,
    },
}

/// Playing on this long from where it last started resets the budgets.
pub const RECOVERED_AFTER_MS: i64 = 5_000;
/// New sessions for an expired session or a starving stall.
pub const MAX_RECREATE: u32 = 3;
/// New sessions for network errors.
pub const MAX_NETWORK: u32 = 3;
/// New sessions for a stall with data buffered.
pub const MAX_STUCK: u32 = 1;
/// New sessions for an end that came too soon.
pub const MAX_SHORT: u32 = 1;
/// Videos a remux copies, which the TV takes in another container.
const COPYABLE_VIDEO: [&str; 2] = ["h264", "hevc"];
/// The server's last resort when it converts audio: refusing it would leave nothing to play.
const AAC: &str = "aac";

/// One title's recovery budgets and the fallback it keeps.
#[derive(Clone, Debug, Default)]
pub struct Recovery {
    pub fallback_mode: Option<PlaybackMode>,
    pub fallback_reason: Option<FallbackReason>,
    pub struggle_switched: bool,
    /// Audio codecs (the server's names) this TV failed to play in this item: left out of the
    /// capabilities sent from then on.
    pub refused_audio: Vec<String>,
    remux_tried: bool,
    transcode_tried: bool,
    pub recreate: u32,
    pub network: u32,
    pub stuck: u32,
    pub short: u32,
    played_from: Option<i64>,
}

impl Recovery {
    /// Where playback is now: 5 s played on from where it last (re)started means the trouble is over.
    pub fn on_position(&mut self, position_ms: i64) {
        match self.played_from {
            Some(from) if position_ms >= from => {
                if position_ms - from >= RECOVERED_AFTER_MS {
                    self.recreate = 0;
                    self.network = 0;
                    self.stuck = 0;
                    self.short = 0;
                    self.played_from = Some(position_ms);
                }
            }
            _ => self.played_from = Some(position_ms),
        }
    }

    /// A seek or a new session: progress counts from where it lands.
    pub fn on_jump(&mut self) {
        self.played_from = None;
    }

    /// What to do about `error` in a session played by `method`, of a video in `video_codec` and
    /// audio that reached the TV's pipeline as `audio_codec` (the server's name, one the
    /// capabilities sent list; none when not known).
    pub fn decide(
        &mut self,
        error: &EngineError,
        method: PlaybackMethod,
        video_codec: Option<&str>,
        audio_codec: Option<&str>,
    ) -> RecoveryAction {
        match error {
            EngineError::Unsupported { audio, container, detail } => match self.refuse_audio(*audio, audio_codec) {
                Some(action) => action,
                None => self.fallback(method, video_codec, *audio || *container, detail),
            },
            EngineError::Http { status, detail } => {
                if *status == 404 || *status == 410 {
                    self.expired(detail)
                } else {
                    self.network_error(detail)
                }
            }
            EngineError::Playlist { detail } => self.expired(detail),
            EngineError::Network { detail } => self.network_error(detail),
            EngineError::Stopped { message } => {
                RecoveryAction::Fail { failure: Failure::Stopped, detail: message.clone() }
            }
            EngineError::Other { detail } => {
                RecoveryAction::Fail { failure: Failure::Engine, detail: Some(detail.clone()) }
            }
        }
    }

    /// The audio `codec` failed: refused for the rest of the item, and a new session in the mode
    /// asked for now; none when the ladder's next step is what helps instead (a video failure, a
    /// codec unknown or refused already, AAC).
    fn refuse_audio(&mut self, audio: bool, codec: Option<&str>) -> Option<RecoveryAction> {
        let codec = codec?.to_ascii_lowercase();
        if !audio || codec.is_empty() || codec == AAC || self.refused_audio.contains(&codec) {
            return None;
        }
        self.refused_audio.push(codec);
        self.fallback_reason = Some(FallbackReason::AudioUnplayable);
        Some(RecoveryAction::NewSession { mode: self.fallback_mode, reason: Some(FallbackReason::AudioUnplayable) })
    }

    fn fallback(
        &mut self,
        method: PlaybackMethod,
        video_codec: Option<&str>,
        partial: bool,
        detail: &str,
    ) -> RecoveryAction {
        let codec = video_codec.unwrap_or("").to_ascii_lowercase();
        let copyable = COPYABLE_VIDEO.contains(&codec.as_str());
        if method == PlaybackMethod::Direct && partial && copyable && !self.remux_tried {
            self.remux_tried = true;
            return self.switch_to(PlaybackMode::Remux, FallbackReason::Unplayable);
        }
        if method != PlaybackMethod::Transcode && !self.transcode_tried {
            self.transcode_tried = true;
            return self.switch_to(PlaybackMode::Transcode, FallbackReason::Unplayable);
        }
        RecoveryAction::Fail { failure: Failure::Unplayable, detail: Some(detail.to_string()) }
    }

    fn switch_to(&mut self, mode: PlaybackMode, reason: FallbackReason) -> RecoveryAction {
        self.fallback_mode = Some(mode);
        self.fallback_reason = Some(reason);
        RecoveryAction::NewSession { mode: Some(mode), reason: Some(reason) }
    }

    fn expired(&mut self, detail: &str) -> RecoveryAction {
        if self.recreate < MAX_RECREATE {
            self.recreate += 1;
            return RecoveryAction::NewSession { mode: None, reason: None };
        }
        RecoveryAction::Fail { failure: Failure::Stopped, detail: Some(detail.to_string()) }
    }

    fn network_error(&mut self, detail: &str) -> RecoveryAction {
        if self.network < MAX_NETWORK {
            self.network += 1;
            return RecoveryAction::NewSession { mode: None, reason: None };
        }
        RecoveryAction::Fail { failure: Failure::Network, detail: Some(detail.to_string()) }
    }

    /// Playback stood still for 12 s while meant to play; `starving` when nothing is buffered ahead.
    pub fn on_stall(&mut self, method: PlaybackMethod, starving: bool) -> RecoveryAction {
        if !starving && method == PlaybackMethod::Direct && !self.transcode_tried {
            self.transcode_tried = true;
            return self.switch_to(PlaybackMode::Transcode, FallbackReason::NotSmooth);
        }
        if method != PlaybackMethod::Direct {
            return RecoveryAction::CheckServer;
        }
        self.after_stall(starving)
    }

    /// The server's transcode runs at `speed` (none when it can't say).
    pub fn after_server_check(&mut self, speed: Option<f64>, starving: bool) -> RecoveryAction {
        if speed.is_some_and(|s| s < 1.0) { RecoveryAction::SuggestLowerQuality } else { self.after_stall(starving) }
    }

    fn after_stall(&mut self, starving: bool) -> RecoveryAction {
        if !starving {
            if self.stuck < MAX_STUCK {
                self.stuck += 1;
                return RecoveryAction::NewSession { mode: None, reason: None };
            }
            return RecoveryAction::Fail { failure: Failure::Stuck, detail: None };
        }
        if self.recreate < MAX_RECREATE {
            self.recreate += 1;
            return RecoveryAction::NewSession { mode: None, reason: None };
        }
        RecoveryAction::Fail { failure: Failure::Stopped, detail: None }
    }

    /// The media ended right where it was started, long before its end.
    pub fn on_ended_short(&mut self, method: PlaybackMethod) -> RecoveryAction {
        if method == PlaybackMethod::Direct && !self.transcode_tried {
            self.transcode_tried = true;
            return self.switch_to(PlaybackMode::Transcode, FallbackReason::Unplayable);
        }
        if self.short < MAX_SHORT {
            self.short += 1;
            return RecoveryAction::NewSession { mode: None, reason: None };
        }
        RecoveryAction::Fail { failure: Failure::Short, detail: None }
    }

    /// The decoder drops frames: one switch to a transcode per item; none when it switched already or transcodes.
    pub fn on_struggling(&mut self, method: PlaybackMethod) -> Option<RecoveryAction> {
        if self.struggle_switched || method == PlaybackMethod::Transcode {
            return None;
        }
        self.struggle_switched = true;
        self.transcode_tried = true;
        Some(self.switch_to(PlaybackMode::Transcode, FallbackReason::NotSmooth))
    }

    /// "Play original": the fallback is forgotten.
    pub fn play_original(&mut self) {
        self.fallback_mode = None;
        self.fallback_reason = None;
    }

    /// A quality was picked: the fallback is forgotten.
    pub fn quality_changed(&mut self) {
        self.play_original();
    }

    /// Retry: the budgets start over.
    pub fn retry(&mut self) {
        self.recreate = 0;
        self.network = 0;
        self.stuck = 0;
        self.short = 0;
        self.played_from = None;
    }

    /// Another item: everything starts over.
    pub fn new_item(&mut self) {
        *self = Recovery::default();
    }
}

/// What people read for a failure (the Android app's strings_session.xml).
pub fn failure_text(failure: Failure, detail: Option<&str>) -> String {
    match failure {
        Failure::Unplayable => t!("player.errors.unplayable").into(),
        Failure::Stuck => t!("player.errors.sameSpot").into(),
        Failure::Short => t!("player.errors.endsEarly").into(),
        Failure::Stopped => t!("player.errors.stalled").into(),
        Failure::Network => t!("player.errors.reachHint").into(),
        Failure::Engine => {
            // The TV's own words when it gives any ("PIPELINE_ERROR_DECODE"), not its generic ones.
            let short = detail.unwrap_or("").split(':').next().unwrap_or("").trim();
            if !short.is_empty() && !short.eq_ignore_ascii_case("playback failed") {
                t!("player.errors.playerGaveUpWith", detail = short)
            } else {
                t!("player.errors.playerGaveUp").into()
            }
        }
    }
}

/// Dropped frames, sampled every 2 s while playing (the Android app's
/// `StruggleMeter`): struggling when more than 1 % of the frames of a 10 s
/// window were dropped, or 10 in a row. Counts that go back (a new decoder)
/// restart it.
#[derive(Clone, Debug, Default)]
pub struct StruggleMeter {
    /// When, the frames dropped, all of them, and the most dropped in a row.
    samples: VecDeque<(i64, u64, u64, u64)>,
}

impl StruggleMeter {
    /// The window dropped frames are counted over.
    pub const WINDOW_MS: i64 = 10_000;
    /// More than this share of frames dropped is struggling.
    pub const SHARE: f64 = 0.01;
    /// So are this many in a row.
    pub const RUN: u64 = 10;

    /// A sample of the decoder's counters at `at` ms, `longest` the most frames it dropped in a
    /// row (none when it can't say); whether it struggles now.
    pub fn sample(&mut self, at: i64, dropped: u64, total: u64, longest: Option<u64>) -> bool {
        if self.samples.back().is_some_and(|&(_, d, t, _)| dropped < d || total < t) {
            self.samples.clear();
        }
        let run = longest.unwrap_or(0);
        let before = self.samples.front().map(|s| s.3);
        self.samples.push_back((at, dropped, total, run));
        if run >= Self::RUN && before.is_some_and(|b| run > b) {
            return true;
        }
        while self.samples.len() > 2 && self.samples[1].0 <= at - Self::WINDOW_MS {
            self.samples.pop_front();
        }
        let (first_at, first_dropped, first_total, _) = self.samples[0];
        if at - first_at < Self::WINDOW_MS {
            return false;
        }
        let frames = total.saturating_sub(first_total);
        let drops = dropped.saturating_sub(first_dropped);
        frames > 0 && drops as f64 / frames as f64 > Self::SHARE
    }

    /// A new decoder, a seek or a pause: the next window starts afresh.
    pub fn reset(&mut self) {
        self.samples.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unsupported(audio: bool, container: bool) -> EngineError {
        EngineError::Unsupported { audio, container, detail: "no".into() }
    }

    /// AAC is the server's last resort when it converts: there is nothing to leave out, so the ladder goes on.
    #[test]
    fn direct_play_falls_back_to_a_remux_then_a_transcode() {
        let mut r = Recovery::default();
        let a = r.decide(&unsupported(true, false), PlaybackMethod::Direct, Some("hevc"), Some("aac"));
        assert_eq!(
            a,
            RecoveryAction::NewSession { mode: Some(PlaybackMode::Remux), reason: Some(FallbackReason::Unplayable) }
        );
        let a = r.decide(&unsupported(true, false), PlaybackMethod::Remux, Some("hevc"), Some("aac"));
        assert_eq!(
            a,
            RecoveryAction::NewSession {
                mode: Some(PlaybackMode::Transcode),
                reason: Some(FallbackReason::Unplayable)
            }
        );
        let a = r.decide(&unsupported(true, false), PlaybackMethod::Transcode, Some("hevc"), Some("aac"));
        assert!(matches!(a, RecoveryAction::Fail { failure: Failure::Unplayable, .. }));
        assert!(r.refused_audio.is_empty());
    }

    #[test]
    fn audio_the_tv_fails_to_play_is_refused_at_once_in_the_same_mode_once_per_codec() {
        let mut r = Recovery::default();
        let audio = unsupported(true, false);
        let refused = RecoveryAction::NewSession { mode: None, reason: Some(FallbackReason::AudioUnplayable) };
        assert_eq!(r.decide(&audio, PlaybackMethod::Direct, Some("hevc"), Some("EAC3")), refused);
        assert_eq!(r.refused_audio, ["eac3"]);
        assert_eq!((r.fallback_mode, r.fallback_reason), (None, Some(FallbackReason::AudioUnplayable)));
        // The file's AC-3, which the server played next, fails too: refused as well.
        assert_eq!(r.decide(&audio, PlaybackMethod::Remux, Some("hevc"), Some("ac3")), refused);
        assert_eq!(r.refused_audio, ["eac3", "ac3"]);
        // A codec refused already, AAC, or none known: the ladder as before.
        assert_eq!(
            r.decide(&audio, PlaybackMethod::Remux, Some("hevc"), Some("eac3")),
            RecoveryAction::NewSession {
                mode: Some(PlaybackMode::Transcode),
                reason: Some(FallbackReason::Unplayable)
            }
        );
        assert!(matches!(
            r.decide(&audio, PlaybackMethod::Transcode, Some("hevc"), Some("aac")),
            RecoveryAction::Fail { failure: Failure::Unplayable, .. }
        ));
        assert_eq!(r.refused_audio, ["eac3", "ac3"]);
        assert!(matches!(
            Recovery::default().decide(&audio, PlaybackMethod::Direct, Some("hevc"), None),
            RecoveryAction::NewSession { mode: Some(PlaybackMode::Remux), .. }
        ));
        // A video failure refuses nothing, whatever the audio.
        let mut v = Recovery::default();
        assert!(matches!(
            v.decide(&unsupported(false, false), PlaybackMethod::Direct, Some("h264"), Some("eac3")),
            RecoveryAction::NewSession { mode: Some(PlaybackMode::Transcode), .. }
        ));
        assert!(v.refused_audio.is_empty());
    }

    #[test]
    fn a_refusal_keeps_a_fallbacks_mode() {
        let mut r = Recovery::default();
        r.decide(&unsupported(false, true), PlaybackMethod::Direct, Some("h264"), None);
        assert_eq!(
            r.decide(&unsupported(true, false), PlaybackMethod::Remux, Some("h264"), Some("truehd")),
            RecoveryAction::NewSession {
                mode: Some(PlaybackMode::Remux),
                reason: Some(FallbackReason::AudioUnplayable)
            }
        );
        assert_eq!(r.fallback_mode, Some(PlaybackMode::Remux));
    }

    #[test]
    fn a_new_item_forgets_the_refused_audio_retry_and_another_quality_dont() {
        let mut r = Recovery::default();
        r.decide(&unsupported(true, false), PlaybackMethod::Direct, Some("h264"), Some("eac3"));
        r.retry();
        r.quality_changed();
        assert_eq!(r.refused_audio, ["eac3"]);
        r.new_item();
        assert!(r.refused_audio.is_empty());
    }

    #[test]
    fn a_video_it_cant_decode_goes_straight_to_a_transcode() {
        let mut r = Recovery::default();
        let a = r.decide(&unsupported(false, false), PlaybackMethod::Direct, Some("av1"), None);
        assert_eq!(r.fallback_mode, Some(PlaybackMode::Transcode));
        assert!(matches!(a, RecoveryAction::NewSession { mode: Some(PlaybackMode::Transcode), .. }));
    }

    #[test]
    fn expired_sessions_are_made_again_three_times() {
        let mut r = Recovery::default();
        let gone = EngineError::Http { status: 404, detail: "gone".into() };
        for _ in 0..MAX_RECREATE {
            assert_eq!(
                r.decide(&gone, PlaybackMethod::Transcode, None, None),
                RecoveryAction::NewSession { mode: None, reason: None }
            );
        }
        assert!(matches!(
            r.decide(&gone, PlaybackMethod::Transcode, None, None),
            RecoveryAction::Fail { failure: Failure::Stopped, .. }
        ));
        // Five seconds played on: the budget is back.
        r.on_position(1_000);
        r.on_position(6_000);
        assert_eq!(
            r.decide(&gone, PlaybackMethod::Transcode, None, None),
            RecoveryAction::NewSession { mode: None, reason: None }
        );
    }

    #[test]
    fn network_errors_have_their_own_budget() {
        let mut r = Recovery::default();
        let net = EngineError::Network { detail: "x".into() };
        for _ in 0..MAX_NETWORK {
            assert!(matches!(r.decide(&net, PlaybackMethod::Direct, None, None), RecoveryAction::NewSession { .. }));
        }
        assert!(matches!(
            r.decide(&net, PlaybackMethod::Direct, None, None),
            RecoveryAction::Fail { failure: Failure::Network, .. }
        ));
        r.retry();
        assert!(matches!(r.decide(&net, PlaybackMethod::Direct, None, None), RecoveryAction::NewSession { .. }));
    }

    #[test]
    fn stalls() {
        let mut r = Recovery::default();
        assert_eq!(
            r.on_stall(PlaybackMethod::Direct, false),
            RecoveryAction::NewSession { mode: Some(PlaybackMode::Transcode), reason: Some(FallbackReason::NotSmooth) }
        );
        assert_eq!(r.on_stall(PlaybackMethod::Transcode, false), RecoveryAction::CheckServer);
        assert_eq!(r.after_server_check(Some(0.8), false), RecoveryAction::SuggestLowerQuality);
        assert_eq!(r.after_server_check(Some(1.5), false), RecoveryAction::NewSession { mode: None, reason: None });
        assert!(matches!(r.after_server_check(None, false), RecoveryAction::Fail { failure: Failure::Stuck, .. }));
        for _ in 0..MAX_RECREATE {
            assert!(matches!(r.after_server_check(None, true), RecoveryAction::NewSession { .. }));
        }
        assert!(matches!(r.after_server_check(None, true), RecoveryAction::Fail { failure: Failure::Stopped, .. }));
    }

    #[test]
    fn short_ends() {
        let mut r = Recovery::default();
        assert!(matches!(
            r.on_ended_short(PlaybackMethod::Direct),
            RecoveryAction::NewSession { mode: Some(PlaybackMode::Transcode), .. }
        ));
        assert_eq!(
            r.on_ended_short(PlaybackMethod::Transcode),
            RecoveryAction::NewSession { mode: None, reason: None }
        );
        assert!(matches!(
            r.on_ended_short(PlaybackMethod::Transcode),
            RecoveryAction::Fail { failure: Failure::Short, .. }
        ));
    }

    #[test]
    fn struggling_switches_once() {
        let mut r = Recovery::default();
        assert!(r.on_struggling(PlaybackMethod::Direct).is_some());
        assert!(r.struggle_switched);
        assert!(r.on_struggling(PlaybackMethod::Direct).is_none());
        r.new_item();
        assert!(r.on_struggling(PlaybackMethod::Transcode).is_none());
    }

    #[test]
    fn failure_texts() {
        assert_eq!(
            failure_text(Failure::Engine, Some("PIPELINE_ERROR_DECODE: bad")),
            "The TV's player gave up (PIPELINE_ERROR_DECODE)."
        );
        assert_eq!(failure_text(Failure::Engine, Some("Playback failed")), "The TV's player gave up.");
        assert_eq!(failure_text(Failure::Engine, None), "The TV's player gave up.");
        assert_eq!(failure_text(Failure::Short, None), "This video ends before the point it was to play from.");
    }

    #[test]
    fn over_1_percent_dropped_in_10_s_struggles_and_1_percent_or_less_doesnt() {
        let mut m = StruggleMeter::default();
        assert!(!m.sample(0, 0, 0, None));
        assert!(!m.sample(5_000, 2, 120, None));
        // 240 frames over 10 s, 2 dropped: under 1 %.
        assert!(!m.sample(10_000, 2, 240, None));
        // The next 10 s: 240 frames, 5 dropped.
        assert!(!m.sample(15_000, 4, 360, None));
        assert!(m.sample(20_000, 7, 480, None));
    }

    #[test]
    fn the_struggle_meter_needs_10_s_of_samples() {
        let mut m = StruggleMeter::default();
        assert!(!m.sample(0, 0, 0, None));
        assert!(!m.sample(9_000, 50, 150, None));
        assert!(m.sample(10_000, 50, 160, None));
    }

    #[test]
    fn ten_frames_dropped_in_a_row_struggle_at_once() {
        let mut m = StruggleMeter::default();
        assert!(!m.sample(0, 0, 0, Some(3)));
        assert!(!m.sample(2_000, 9, 60, Some(9)));
        assert!(m.sample(4_000, 19, 120, Some(10)));
        // A run from before counting began is no news.
        m.reset();
        assert!(!m.sample(6_000, 19, 180, Some(10)));
        assert!(!m.sample(8_000, 19, 240, Some(10)));
    }

    #[test]
    fn counts_that_start_over_with_a_new_decoder_start_the_window_over() {
        let mut m = StruggleMeter::default();
        assert!(!m.sample(0, 100, 1_100, None));
        assert!(!m.sample(10_000, 0, 10, None));
        assert!(!m.sample(15_000, 0, 120, None));
        m.reset();
        assert!(!m.sample(20_000, 50, 290, None));
    }
}

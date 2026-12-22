//! The last plays asked for, kept in memory for Settings → Troubleshooting:
//! why each was converted, by which encoder, and what refused or failed.
//! The player shows a play's reasons while it lasts; afterwards, and for a
//! play that never began, only this tells.

use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use pley_transcoder_api::{JobState, JobStatus, VideoMode};
use serde::Serialize;

use crate::error::AppError;
use crate::playback::{Api, DeviceKind, Method, PlaybackRequest};
use crate::transcoder::Transcoder;

/// The plays kept, the oldest forgotten first.
const KEEP: usize = 30;
/// The longest text kept of a failure, in characters.
const MAX_TEXT: usize = 500;
/// How long the transcoder has to say how a play went before its transcode
/// is deleted.
const LAST_WORD: Duration = Duration::from_secs(2);
/// The speed of a play this short, in seconds, says nothing: FFmpeg was
/// still starting.
const STARTING: i64 = 10;

/// One play asked for.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Play {
    pub id: u64,
    /// When, in Unix seconds.
    pub at: i64,
    pub item_id: i64,
    pub title: Option<String>,
    pub user: String,
    pub device: Option<String>,
    pub device_kind: Option<DeviceKind>,
    /// The API that asked: `plex` or `jellyfin` for other apps, `pley` for
    /// Pley's own.
    pub api: &'static str,
    /// The file, as people know it: `MKV · HEVC 3840×2160 Dolby Vision · AC3 5.1`.
    pub media: Option<String>,
    /// How it plays; `None` when it didn't begin.
    pub method: Option<Method>,
    /// Why it isn't played as it is.
    pub reasons: Vec<String>,
    pub encoder: Option<String>,
    pub decoder: Option<String>,
    /// The bitrate the player asked to stay under, in kbps.
    pub max_bitrate: Option<u32>,
    /// How long the answer took.
    pub answered_ms: u64,
    pub failure: Option<Failure>,
    /// The player asks again after its last session failed: why, and its
    /// own name for the error.
    pub after: Option<&'static str>,
    pub player_error: Option<String>,
    /// How fast its transcode goes, 1 being as fast as it plays, and what
    /// FFmpeg failed on: now, or as it was when the play ended.
    pub speed: Option<f64>,
    pub transcode_error: Option<String>,
    /// The transcoder's job, to ask how it goes.
    #[serde(skip)]
    pub job: Option<String>,
}

impl Play {
    fn is_of(&self, job: &str) -> bool {
        self.job.as_deref() == Some(job)
    }

    /// How its transcode goes. The encoder may not be the one it began
    /// with: the processor takes over when the graphics card fails.
    fn goes(&mut self, job: &JobStatus) {
        if let Some(video) = job.video.as_ref().filter(|video| video.mode == VideoMode::Transcode) {
            self.encoder.clone_from(&video.encoder);
            self.decoder.clone_from(&video.decoder);
        }
        self.speed = job.process.as_ref().and_then(|process| process.speed);
        // A job that goes on after a failure still names it.
        self.transcode_error = job.last_error.as_deref().filter(|_| job.state == JobState::Failed).map(cut);
    }
}

/// Why a play didn't begin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Failure {
    /// The error's code in Pley's API, or `left` when the player went away
    /// before it was answered.
    pub code: &'static str,
    pub message: String,
}

#[derive(Default)]
pub struct Plays {
    /// Oldest first.
    list: Mutex<VecDeque<Play>>,
}

impl Plays {
    /// Newest first, with how those among the transcoder's `jobs` go.
    pub fn list(&self, jobs: &[JobStatus]) -> Vec<Play> {
        let mut plays: Vec<Play> = self.list.lock().iter().rev().cloned().collect();
        for play in &mut plays {
            if let Some(job) = jobs.iter().find(|job| play.is_of(&job.id)) {
                play.goes(job);
            }
        }
        plays
    }

    /// Whether any was given to the transcoder.
    pub fn any_transcoded(&self) -> bool {
        self.list.lock().iter().any(|play| play.job.is_some())
    }

    /// Deletes the transcode of a play that ended, and keeps how it went.
    pub async fn end(&self, transcoder: &Transcoder, job: &str) {
        let listed = self.list.lock().iter().any(|play| play.is_of(job));
        if listed && let Ok(Ok(status)) = tokio::time::timeout(LAST_WORD, transcoder.job_status(job)).await {
            self.went(&status, crate::util::now());
        }
        let _ = transcoder.delete_job(job).await;
    }

    fn went(&self, job: &JobStatus, now: i64) {
        if let Some(play) = self.list.lock().iter_mut().find(|play| play.is_of(&job.id)) {
            play.goes(job);
            let began = play.at + (play.answered_ms / 1000) as i64;
            if now - began < STARTING {
                play.speed = None;
            }
        }
    }

    /// The play goes on with another job than the one it had.
    pub fn job_replaced(&self, before: &str, job: &str) {
        if let Some(play) = self.list.lock().iter_mut().find(|play| play.is_of(before)) {
            play.job = Some(job.to_owned());
        }
    }

    /// A play `user` asks for now. It is kept once the answer is dropped,
    /// so one the player gives up on is too.
    pub fn begin(self: &Arc<Self>, user: &str, req: &PlaybackRequest) -> Noted {
        let play = Play {
            at: crate::util::now(),
            item_id: req.item_id,
            user: user.to_owned(),
            api: match req.api {
                Api::Pley => "pley",
                Api::Plex => "plex",
                Api::Jellyfin => "jellyfin",
            },
            max_bitrate: req.max_bitrate,
            after: req.fallback_reason.map(|reason| reason.as_str()),
            player_error: req.player_error.clone(),
            failure: Some(Failure { code: "left", message: String::new() }),
            ..Play::default()
        };
        Noted { plays: self.clone(), play, began: std::time::Instant::now(), kept: true }
    }

    fn push(&self, mut play: Play) {
        let mut list = self.list.lock();
        play.id = list.back().map_or(1, |last| last.id + 1);
        if list.len() == KEEP {
            list.pop_front();
        }
        list.push_back(play);
    }
}

/// A play being answered: see [`Plays::begin`].
pub struct Noted {
    plays: Arc<Plays>,
    play: Play,
    began: std::time::Instant,
    kept: bool,
}

impl Noted {
    /// It begins.
    pub fn plays(&mut self, method: Method) {
        self.play.method = Some(method);
        self.play.failure = None;
    }

    /// It doesn't begin: `err` is what the player is told. What was noted
    /// before says more, and stays.
    pub fn failed(&mut self, err: &AppError) {
        let said = self.play.failure.take().filter(|f| !f.message.is_empty());
        let message = said.map_or_else(|| cut(&format!("{err:#}")), |f| f.message);
        self.play.failure = Some(Failure { code: err.code(), message });
    }

    /// What went wrong in full, which the player may not be told.
    pub fn because(&mut self, why: &str) {
        self.play.failure = Some(Failure { code: "left", message: cut(why) });
    }

    /// Not worth a place in the list: a song played as it is.
    pub fn forget(&mut self) {
        self.kept = false;
    }
}

impl Deref for Noted {
    type Target = Play;

    fn deref(&self) -> &Play {
        &self.play
    }
}

impl DerefMut for Noted {
    fn deref_mut(&mut self) -> &mut Play {
        &mut self.play
    }
}

impl Drop for Noted {
    fn drop(&mut self) {
        if self.kept {
            self.play.answered_ms = self.began.elapsed().as_millis() as u64;
            self.plays.push(std::mem::take(&mut self.play));
        }
    }
}

fn cut(text: &str) -> String {
    match text.char_indices().nth(MAX_TEXT) {
        Some((at, _)) => format!("{}…", &text[..at]),
        None => text.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use pley_transcoder_api::{ProcessStatus, VideoPlan};

    use super::*;

    fn request(item_id: i64) -> PlaybackRequest {
        serde_json::from_value(serde_json::json!({ "item_id": item_id, "fallback_reason": "unplayable" })).unwrap()
    }

    #[test]
    fn the_last_plays_are_kept_with_how_they_went() {
        let plays = Arc::new(Plays::default());
        for id in 1..=KEEP as i64 + 2 {
            plays.begin("ann", &request(id)).plays(Method::Direct);
        }
        let list = plays.list(&[]);
        assert_eq!((list.len(), list[0].item_id, list[KEEP - 1].item_id), (KEEP, KEEP as i64 + 2, 3));
        assert!(list[0].failure.is_none() && list[0].after == Some("unplayable") && list[0].id > list[1].id);

        // Refused: what the player was told, unless more is known.
        plays.begin("ann", &request(1)).failed(&AppError::not_found("no such title"));
        let mut note = plays.begin("ann", &request(1));
        note.because("ffmpeg isn't there");
        note.failed(&AppError::bad_request("this title's file can't be played"));
        drop(note);
        // The player went away before an answer.
        drop(plays.begin("ann", &request(1)));
        // Not kept.
        plays.begin("ann", &request(1)).forget();
        let list = plays.list(&[]);
        let failures: Vec<_> = list[..3].iter().map(|p| p.failure.clone().unwrap()).collect();
        let failure = |code, message: &str| Failure { code, message: message.into() };
        assert_eq!(
            failures,
            [failure("left", ""), failure("bad_request", "ffmpeg isn't there"), failure("not_found", "no such title")]
        );
    }

    fn job(id: &str, encoder: &str, state: JobState) -> JobStatus {
        JobStatus {
            id: id.into(),
            state,
            video: Some(VideoPlan {
                mode: VideoMode::Transcode,
                encoder: Some(encoder.into()),
                ..VideoPlan::default()
            }),
            process: Some(ProcessStatus { speed: Some(0.5), ..ProcessStatus::default() }),
            last_error: Some("the graphics card failed".into()),
            ..JobStatus::default()
        }
    }

    #[test]
    fn a_play_goes_as_its_transcode_does() {
        let plays = Arc::new(Plays::default());
        let mut note = plays.begin("ann", &request(1));
        note.plays(Method::Transcode);
        note.encoder = Some("h264_qsv".into());
        note.job = Some("a".into());
        drop(note);
        let shown = |play: &Play| (play.encoder.clone().unwrap(), play.speed, play.transcode_error.clone());
        let error = || Some("the graphics card failed".to_owned());

        // The processor took over, and it goes on.
        let took_over = job("a", "libx264", JobState::Running);
        assert_eq!(shown(&plays.list(&[took_over])[0]), ("libx264".into(), Some(0.5), None));
        assert_eq!(shown(&plays.list(&[job("b", "x", JobState::Running)])[0]), ("h264_qsv".into(), None, None));

        // Made again by a transcoder that restarted, then it failed: that
        // is kept, but not the speed of a start.
        plays.job_replaced("a", "b");
        let at = plays.list(&[])[0].at;
        plays.went(&job("b", "libx264", JobState::Failed), at + STARTING - 1);
        assert_eq!(shown(&plays.list(&[])[0]), ("libx264".into(), None, error()));
        plays.went(&job("b", "libx264", JobState::Failed), at + STARTING);
        assert_eq!(shown(&plays.list(&[])[0]), ("libx264".into(), Some(0.5), error()));
    }

    #[test]
    fn long_errors_are_cut() {
        assert_eq!(cut("é"), "é");
        assert_eq!(cut(&"é".repeat(MAX_TEXT + 1)), "é".repeat(MAX_TEXT) + "…");
    }
}

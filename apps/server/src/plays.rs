//! The last plays asked for, kept in memory for Settings → Troubleshooting:
//! why each was converted, by which encoder, and what refused or failed.
//! The player shows a play's reasons while it lasts; afterwards, and for a
//! play that never began, only this tells.

use std::collections::VecDeque;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::Serialize;

use crate::error::AppError;
use crate::playback::{Api, DeviceKind, Method, PlaybackRequest};

/// The plays kept, the oldest forgotten first.
const KEEP: usize = 30;
/// The longest text kept of a failure, in characters.
const MAX_TEXT: usize = 500;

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
    /// The transcoder's job, to ask how it goes.
    #[serde(skip)]
    pub job: Option<String>,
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
    /// Newest first.
    pub fn list(&self) -> Vec<Play> {
        self.list.lock().iter().rev().cloned().collect()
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
        let list = plays.list();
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
        let list = plays.list();
        let failures: Vec<_> = list[..3].iter().map(|p| p.failure.clone().unwrap()).collect();
        let failure = |code, message: &str| Failure { code, message: message.into() };
        assert_eq!(
            failures,
            [failure("left", ""), failure("bad_request", "ffmpeg isn't there"), failure("not_found", "no such title")]
        );
    }

    #[test]
    fn long_errors_are_cut() {
        assert_eq!(cut("é"), "é");
        assert_eq!(cut(&"é".repeat(MAX_TEXT + 1)), "é".repeat(MAX_TEXT) + "…");
    }
}

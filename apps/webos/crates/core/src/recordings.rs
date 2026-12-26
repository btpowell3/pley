//! Live TV's Recordings view, the same in every app (`packages/tv/test/fixtures/recordings.json`,
//! which the tests read): which recordings it shows and in which rows, where each plays from, and
//! when Live TV shows at all.
//!
//! Only recordings done with an item play. Recently recorded is the newest 20 by start, the later
//! id first on the same start; Shows group what isn't a film by its group, each titled as its
//! newest recording, its episodes newest first, the shows ordered by their newest; Films are newest
//! first. A recording plays from where it was stopped, unless it was watched.

use std::cmp::Ordering;

use crate::model::{LiveRecording, RecordingState};

/// How many recordings Recently recorded shows.
pub const RECENT_LIMIT: usize = 20;

/// A show's recordings, as its tile and its page show them.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordedShow {
    /// What its recordings share.
    pub group: String,
    /// Its newest recording's title.
    pub title: String,
    /// Its episodes not watched yet.
    pub unwatched: usize,
    /// Its episodes, newest first: the first is the newest, whose picture the tile shows.
    pub episodes: Vec<LiveRecording>,
}

impl RecordedShow {
    /// Its newest recording.
    pub fn latest(&self) -> Option<&LiveRecording> {
        self.episodes.first()
    }

    /// How many episodes it has.
    pub fn count(&self) -> usize {
        self.episodes.len()
    }
}

/// The view's rows, each newest first; a row with nothing in it isn't drawn.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordingRows {
    pub recent: Vec<LiveRecording>,
    pub shows: Vec<RecordedShow>,
    pub films: Vec<LiveRecording>,
}

impl RecordingRows {
    /// The rows of `recordings`, as the server lists them (in any order).
    pub fn of(recordings: &[LiveRecording]) -> RecordingRows {
        let mut playable: Vec<&LiveRecording> = recordings.iter().filter(|r| plays(r)).collect();
        playable.sort_by(|a, b| newest_first(a, b));
        let recent = playable.iter().take(RECENT_LIMIT).map(|r| (*r).clone()).collect();
        let films = playable.iter().filter(|r| r.film).map(|r| (*r).clone()).collect();
        // Newest first throughout, so each show is met first at its newest recording: the shows
        // come in the order of their newest, and each one's episodes newest first.
        let mut shows: Vec<RecordedShow> = Vec::new();
        for r in playable.iter().filter(|r| !r.film) {
            let at = match shows.iter().position(|s| s.group == r.group) {
                Some(at) => at,
                None => {
                    shows.push(RecordedShow {
                        group: r.group.clone(),
                        title: r.title.clone(),
                        ..RecordedShow::default()
                    });
                    shows.len() - 1
                }
            };
            let show = &mut shows[at];
            show.unwatched += usize::from(!r.watched);
            show.episodes.push((*r).clone());
        }
        RecordingRows { recent, shows, films }
    }

    /// Whether nothing plays at all.
    pub fn is_empty(&self) -> bool {
        self.recent.is_empty() && self.shows.is_empty() && self.films.is_empty()
    }

    /// The show of `group`.
    pub fn show(&self, group: &str) -> Option<&RecordedShow> {
        self.shows.iter().find(|s| s.group == group)
    }
}

/// Whether a recording plays: it is done and has its item.
pub fn plays(r: &LiveRecording) -> bool {
    r.state == RecordingState::Done && r.item_id.is_some()
}

/// Where a recording starts, in ms: from the start once watched, else where it was stopped.
pub fn start_ms(r: &LiveRecording) -> u64 {
    if r.watched { 0 } else { r.position_ms.max(0) as u64 }
}

/// The newer first: the later start, then the later id.
pub fn newest_first(a: &LiveRecording, b: &LiveRecording) -> Ordering {
    b.start.cmp(&a.start).then(b.id.cmp(&a.id))
}

/// What Live TV opens on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveOpens {
    /// The view kept for the profile: the guide or the channels.
    Kept,
    /// The recordings, alone.
    Recordings,
}

/// Which of Live TV's views there are, from its summary.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LiveViews {
    /// The rail shows Live TV.
    pub shown: bool,
    /// The guide and the channels, with what they load and the number keys.
    pub channels: bool,
    /// The recordings: there are some, though none may play yet.
    pub recordings: bool,
}

impl LiveViews {
    /// What Live TV opens on; `None` where it doesn't show.
    pub fn opens(&self) -> Option<LiveOpens> {
        match (self.channels, self.recordings) {
            (true, _) => Some(LiveOpens::Kept),
            (false, true) => Some(LiveOpens::Recordings),
            (false, false) => None,
        }
    }
}

/// Live TV's views for a summary that says `available` (it has channels) and `has_recordings`:
/// the guide and the channels with channels, the recordings with recordings (recording is off until
/// an administrator turns it on), each alone without the other; with neither, no Live TV.
pub fn live_views(available: bool, has_recordings: bool) -> LiveViews {
    LiveViews { shown: available || has_recordings, channels: available, recordings: has_recordings }
}

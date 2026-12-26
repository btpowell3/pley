//! Live TV's Recordings view, as in every app: rows of wide tiles under the page's title row,
//! Recently recorded, Shows and Films (`pley_core::recordings`), a row with nothing in it left
//! out. A recording's tile is its picture with its resume line or watched mark, captioned with its
//! title over its episode and episode title, else its episode title, else its channel, its day and
//! when it aired. A show's tile is its newest recording's picture with the count of episodes not
//! watched, captioned with its title over how many episodes it has. OK on a recording plays it from
//! where it was stopped (from the start once watched), never through the item's page, whose actions
//! don't apply to a recording; OK on a show opens its page ([`crate::RecordedShowScreen`]).

use std::hash::{DefaultHasher, Hash, Hasher};

use pley_base::{Icon, ImageRequest, MarkGlyph};
use pley_core::ApiError;
use pley_core::format::{episode_label, format_runtime, format_time_left, progress_fraction};
use pley_core::model::{ImageKind, LiveRecording};
use pley_core::recordings::{RecordedShow, RecordingRows, start_ms};
use pley_i18n::t;
use pley_kit::{ColumnState, Message, MessageStyle, Row, RowColumn, RowState, Section, Tile, TileKind, TileSlot};
use pley_shell::{AppCx, Load, PlayRequest, Resource};
use pley_ui::theme;
use pley_ui::{Group, Id, Ui};

use crate::clock::Clock;

/// The kind of tile the rows show.
pub const KIND: TileKind = TileKind::Landscape;

/// The rows' keys, in their order.
const RECENT: u64 = 1;
const SHOWS: u64 = 2;
const FILMS: u64 = 3;

/// The recordings the profile sees, asked for when a view shows them. A server from before
/// recordings has no such route: it has none.
pub fn resource() -> Resource<Vec<LiveRecording>> {
    Resource::new(None, |api| match api.live_recordings() {
        Err(e) if e.is(404) => Ok(Vec::new()),
        other => other,
    })
}

/// What the view asks of the page.
#[derive(Clone, Debug, PartialEq)]
pub enum RecordingAction {
    Play(PlayRequest),
    /// A show's page, by its group.
    Show(String),
}

/// What the view did this frame.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecordingsOut {
    pub action: Option<RecordingAction>,
    /// Where focus goes into the view: its rows, or the error's Try again.
    pub content: Option<Id>,
    /// Something shows: the rows, the empty state or the error.
    pub settled: bool,
    /// Try again was chosen.
    pub retry: bool,
}

/// The view's list and where it was left.
pub struct Recordings {
    list: Resource<Vec<LiveRecording>>,
    rows: RecordingRows,
    column: ColumnState,
    recent: RowState,
    shows: RowState,
    films: RowState,
    /// Whether focus was in the rows last frame.
    pub focused: bool,
}

impl Default for Recordings {
    fn default() -> Recordings {
        Recordings::new()
    }
}

impl Recordings {
    pub fn new() -> Recordings {
        Recordings {
            list: resource(),
            rows: RecordingRows::default(),
            column: ColumnState::default(),
            recent: RowState::default(),
            shows: RowState::default(),
            films: RowState::default(),
            focused: false,
        }
    }

    /// Asks again the next time the view shows (an event said they changed, a playback ended).
    pub fn reload(&mut self) {
        self.list.invalidate();
    }

    /// Asks again the next time the view shows if the list is older than 30 s.
    pub fn revalidate(&mut self, now: f64) {
        self.list.revalidate(now);
    }

    /// Draws the view under `top` (the title row's foot), asking for the list when it isn't
    /// known.
    pub fn show(&mut self, ui: &mut Ui, cx: &mut AppCx, id: Id, top: f32, clock: &Clock) -> RecordingsOut {
        if self.list.update(cx) {
            self.rows = self.list.value().map(|l| RecordingRows::of(l)).unwrap_or_default();
        }
        let mut out = RecordingsOut::default();
        let failed = match self.list.state() {
            Load::Loading => return out,
            Load::Failed { error, stale: None } => Some(error.clone()),
            _ => None,
        };
        out.settled = true;
        if let Some(e) = failed {
            let retry = id.with("retry");
            let r = failure(ui, retry, top, &e);
            out.content = Some(retry.with("action"));
            out.retry = r;
            self.focused = false;
            return out;
        }
        if self.rows.is_empty() {
            Message::new(MessageStyle::Column { top: top + 24.0 }, t!("livetv.recordings.emptyTitle"))
                .body(t!("livetv.recordings.emptyHint"))
                .show(ui, id.with("empty"));
            self.focused = false;
            return out;
        }
        let rows = &self.rows;
        let height = KIND.row_height(true);
        let mut sections = Vec::with_capacity(3);
        for (key, empty) in
            [(RECENT, rows.recent.is_empty()), (SHOWS, rows.shows.is_empty()), (FILMS, rows.films.is_empty())]
        {
            if !empty {
                sections.push(Section::new(key, height, Some(top)));
            }
        }
        let column_id = id.with("rows");
        let (recent, shows, films) = (&mut self.recent, &mut self.shows, &mut self.films);
        let mut action = None;
        // Down from the page's tabs goes to the newest recording, then to the tile left. The tabs are
        // at the right edge: the tile nearest them is a later one, and the row would slide the newest
        // away.
        let mut group = Group::free();
        if let Some(newest) = rows.recent.first().filter(|_| ui.remembered(id).is_none()) {
            group = group.enter_at(column_id.with(RECENT).with("row").with(newest.id as u64));
        }
        let column = RowColumn::new(top).clip_above(Some(top - theme::ROWS_CLIP_ABOVE));
        let r = ui.group(id, group, |ui| {
            column.show(ui, column_id, &mut self.column, &sections, |ui, i, y| {
                let row_id = column_id.with(sections[i].key).with("row");
                match sections[i].key {
                    RECENT => {
                        let row = Row::new(KIND, y).header(t!("livetv.recordings.recent")).long_press(false);
                        let list = &rows.recent;
                        let r = row.show(
                            ui,
                            row_id,
                            recent,
                            list.len(),
                            |i| list[i].id as u64,
                            |ui, slot| recording_tile(ui, cx, slot, &list[slot.index], clock),
                        );
                        if let Some(i) = r.activated {
                            action = Some(RecordingAction::Play(play(&list[i], cx.now)));
                        }
                    }
                    SHOWS => {
                        let row = Row::new(KIND, y).header(t!("livetv.recordings.shows")).long_press(false);
                        let list = &rows.shows;
                        let r = row.show(
                            ui,
                            row_id,
                            shows,
                            list.len(),
                            |i| key_of(&list[i].group),
                            |ui, slot| show_tile(ui, cx, slot, &list[slot.index]),
                        );
                        if let Some(i) = r.activated {
                            action = Some(RecordingAction::Show(list[i].group.clone()));
                        }
                    }
                    _ => {
                        let row = Row::new(KIND, y).header(t!("livetv.recordings.films")).long_press(false);
                        let list = &rows.films;
                        let r = row.show(
                            ui,
                            row_id,
                            films,
                            list.len(),
                            |i| list[i].id as u64,
                            |ui, slot| recording_tile(ui, cx, slot, &list[slot.index], clock),
                        );
                        if let Some(i) = r.activated {
                            action = Some(RecordingAction::Play(play(&list[i], cx.now)));
                        }
                    }
                }
            })
        });
        self.focused = r.focused.is_some();
        out.action = action;
        out.content = Some(column_id);
        out
    }
}

/// The error with its Try again, from `top`; whether Try again was chosen.
pub fn failure(ui: &mut Ui, id: Id, top: f32, e: &ApiError) -> bool {
    let title = if e.unreachable() { t!("livetv.trouble.offline") } else { t!("livetv.recordings.didntLoad") };
    let body = e.problem();
    let r = Message::new(MessageStyle::Column { top: top + 24.0 }, title)
        .body(&body)
        .action(t!("livetv.page.retry"), Icon::RefreshCw)
        .show(ui, id);
    r.action.is_some_and(|a| a.activated)
}

/// Plays `r` from where it starts, through the player, pressed at `now`.
pub fn play(r: &LiveRecording, now: f64) -> PlayRequest {
    PlayRequest {
        item_id: r.item_id.unwrap_or_default(),
        start_ms: Some(start_ms(r)),
        pressed_at: now,
        ..PlayRequest::default()
    }
}

/// `parts` as one line, those with nothing in them left out.
fn joined(parts: &[&str]) -> String {
    parts.iter().copied().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ")
}

/// The episode a recording is: its number and its episode title, or the one it has; "" with
/// neither. A season alone numbers no episode.
fn episode(r: &LiveRecording) -> String {
    let number = r.episode.map(|e| episode_label(r.season, Some(e))).unwrap_or_default();
    joined(&[&number, r.subtitle.as_deref().map(str::trim).unwrap_or("")])
}

/// Stopped part way, and not watched since: it resumes.
fn resumes(r: &LiveRecording) -> bool {
    r.position_ms > 0 && !r.watched
}

/// The day a recording aired, and the time with neither an episode's number nor an episode title:
/// a news program's two airings of one day would look the same.
fn when(r: &LiveRecording, clock: &Clock) -> String {
    let day = clock.day(r.start);
    if episode(r).is_empty() { joined(&[&day, &clock.time(r.start)]) } else { day }
}

/// What a recording's tile says under its title: its episode and episode title, else its
/// episode title, else its channel and [`when`] it aired.
pub fn caption(r: &LiveRecording, clock: &Clock) -> String {
    let episode = episode(r);
    if episode.is_empty() { joined(&[r.channel_name.trim(), &when(r, clock)]) } else { episode }
}

/// What a recording's tile says on its show's page, whose title is the show's: its episode and
/// episode title (else its title), over its channel, [`when`] it aired and how long it is (or is
/// left). The length is last: a long line is cut at its end, and the day tells apart episodes
/// without a number.
pub fn episode_lines(r: &LiveRecording, clock: &Clock) -> (String, String) {
    let episode = episode(r);
    let title = if episode.is_empty() { r.title.clone() } else { episode };
    let length =
        if resumes(r) { format_time_left(r.position_ms, r.duration_ms) } else { format_runtime(r.duration_ms) };
    (title, joined(&[r.channel_name.trim(), &when(r, clock), &length]))
}

/// A recording's picture at the tile's size: the guide's picture of it, or a frame of it.
fn picture(ui: &Ui, cx: &AppCx, r: &LiveRecording, kind: TileKind) -> Vec<ImageRequest> {
    let px = ui.image_px(kind.size().w);
    r.item_id.and_then(|item| cx.item_image(item, ImageKind::Thumb, None, px)).into_iter().collect()
}

/// The mark on a tile with no picture: a film's, else a show's.
fn mark(r: &LiveRecording) -> MarkGlyph {
    MarkGlyph::for_kind(if r.film { "movie" } else { "episode" })
}

/// A recording's tile in `slot`: its picture, its resume line or watched mark, its title and
/// [`caption`].
fn recording_tile(ui: &mut Ui, cx: &AppCx, slot: &TileSlot, r: &LiveRecording, clock: &Clock) {
    paint_recording(ui, cx, slot, r, clock, || (r.title.clone(), caption(r, clock)));
}

/// A recording's tile in `slot` on its show's page: as in the view, captioned with
/// [`episode_lines`].
pub fn episode_tile(ui: &mut Ui, cx: &AppCx, slot: &TileSlot, r: &LiveRecording, clock: &Clock) {
    paint_recording(ui, cx, slot, r, clock, || episode_lines(r, clock));
}

/// A recording's tile in `slot`, captioned with `lines` (its title and the line under it), made
/// only when it is drawn. A line too long for the tile keeps [`when`] it aired.
fn paint_recording(
    ui: &mut Ui,
    cx: &AppCx,
    slot: &TileSlot,
    r: &LiveRecording,
    clock: &Clock,
    lines: impl FnOnce() -> (String, String),
) {
    let art = picture(ui, cx, r, slot.kind);
    if slot.mode == pley_kit::SlotMode::Prefetch {
        Tile::new(slot.kind, &r.title).art(&art).paint(ui, slot);
        return;
    }
    let (title, line) = lines();
    Tile::new(slot.kind, &title)
        .art(&art)
        .seed(&r.title)
        .subtitle(&line)
        .kept(&format!(" · {}", when(r, clock)))
        .mark(Some(mark(r)))
        .progress(resumes(r).then(|| progress_fraction(r.position_ms, r.duration_ms)))
        .watched(r.watched)
        .paint(ui, slot);
}

/// A show's tile in `slot`: its newest recording's picture, the count of episodes not watched,
/// its title over how many episodes it has.
fn show_tile(ui: &mut Ui, cx: &AppCx, slot: &TileSlot, show: &RecordedShow) {
    let art = show.latest().map(|r| picture(ui, cx, r, slot.kind)).unwrap_or_default();
    let tile = Tile::new(slot.kind, &show.title).art(&art);
    if slot.mode == pley_kit::SlotMode::Prefetch {
        tile.paint(ui, slot);
        return;
    }
    let count = t!("livetv.recordings.episodes", count = show.count());
    tile.subtitle(&count)
        .mark(Some(MarkGlyph::for_kind("show")))
        .unwatched(u32::try_from(show.unwatched).unwrap_or(u32::MAX))
        .watched(show.unwatched == 0)
        .paint(ui, slot);
}

/// A show's key in its row, from its group, so focus follows it as the list changes.
fn key_of(group: &str) -> u64 {
    let mut h = DefaultHasher::new();
    group.hash(&mut h);
    h.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tiles_line_is_its_episode_else_its_episode_title_else_its_channel_day_and_time() {
        let clock = Clock::new(1_700_000_000, 0, true);
        let mut r = LiveRecording {
            title: "Quiz Night".into(),
            season: Some(1),
            episode: Some(2),
            subtitle: Some("Pilot".into()),
            channel_name: "Pley One".into(),
            start: clock.now - 3_600,
            ..LiveRecording::default()
        };
        assert_eq!(caption(&r, &clock), "S1 · E2 · Pilot");
        r.subtitle = None;
        assert_eq!(caption(&r, &clock), "S1 · E2");
        r.season = None;
        assert_eq!(caption(&r, &clock), "E2");
        r.episode = None;
        r.subtitle = Some("The Final".into());
        assert_eq!(caption(&r, &clock), "The Final");
        // A season without an episode's number ("1.." in XMLTV) numbers nothing.
        r.season = Some(2);
        assert_eq!(caption(&r, &clock), "The Final");
        r.subtitle = Some(" ".into());
        assert_eq!(caption(&r, &clock), "Pley One · Today · 21:13");
        // As the guide's clock writes it.
        assert_eq!(caption(&r, &Clock::new(clock.now, 0, false)), "Pley One · Today · 9:13 PM");
        // Another of the same day.
        r.start -= 6 * 3_600;
        assert_eq!(caption(&r, &clock), "Pley One · Today · 15:13");
        r.start -= 86_400;
        assert_eq!(caption(&r, &clock), "Pley One · Yesterday · 15:13");
        r.channel_name = String::new();
        assert_eq!(caption(&r, &clock), "Yesterday · 15:13");
    }

    #[test]
    fn on_its_shows_page_a_tile_is_its_episode_over_its_channel_day_and_length_or_time_left() {
        let clock = Clock::new(1_700_000_000, 0, true);
        let mut r = LiveRecording {
            title: "Quiz Night".into(),
            season: Some(1),
            episode: Some(2),
            subtitle: Some("Pilot".into()),
            channel_name: "Pley One".into(),
            start: clock.now - 3_600,
            duration_ms: Some(30 * 60_000),
            ..LiveRecording::default()
        };
        let lines = |r: &LiveRecording| episode_lines(r, &clock);
        assert_eq!(lines(&r), ("S1 · E2 · Pilot".into(), "Pley One · Today · 30 min".into()));
        // Stopped part way: what is left; watched since: its length again.
        r.position_ms = 10 * 60_000;
        assert_eq!(lines(&r).1, "Pley One · Today · 20 min left");
        r.watched = true;
        assert_eq!(lines(&r).1, "Pley One · Today · 30 min");
        // A season alone numbers no episode.
        r.episode = None;
        assert_eq!(lines(&r).0, "Pilot");
        r.subtitle = None;
        r.duration_ms = None;
        r.start -= 86_400;
        assert_eq!(lines(&r), ("Quiz Night".into(), "Pley One · Yesterday · 21:13".into()));
        r.duration_ms = Some(30 * 60_000);
        assert_eq!(lines(&r).1, "Pley One · Yesterday · 21:13 · 30 min");
    }

    #[test]
    fn a_recording_plays_its_item_from_where_it_was_stopped_unless_watched() {
        let mut r = LiveRecording { id: 3, item_id: Some(42), position_ms: 90_000, ..LiveRecording::default() };
        let req = play(&r, 5.0);
        assert_eq!((req.item_id, req.start_ms, req.pressed_at), (42, Some(90_000), 5.0));
        r.watched = true;
        assert_eq!(play(&r, 5.0).start_ms, Some(0));
    }
}

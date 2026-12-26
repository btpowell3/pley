//! A show's recordings, opened from Live TV's Recordings: the show's title and how many episodes
//! it has, then its episodes newest first as a grid of wide tiles, as a season's episodes show.
//! OK plays one from where it was stopped; Back goes back to the Recordings, and so does the last
//! of them going (deleted in the web app): the page closes.

use pley_base::{Point, TextOpts};
use pley_core::model::LiveRecording;
use pley_core::recordings::{RecordedShow, RecordingRows};
use pley_i18n::t;
use pley_kit::{GridState, PosterGrid, TileKind};
use pley_shell::{AppCx, AppEvent, Chrome, Load, Resource, Screen};
use pley_ui::Ui;
use pley_ui::theme;

use crate::clock::Clock;
use crate::page::CONTENT_TOP;
use crate::recordings::{episode_tile, failure, play, resource};

/// The title row: at the safe area's top, as tall as a button, as on Live TV's page.
const HEADER_TOP: f32 = theme::SAFE_Y;
const HEADER_H: f32 = theme::BUTTON_HEIGHT;
/// The wells' top under the content's top, as the channels' cards have it.
const WELLS_DOWN: f32 = 8.0;

/// A show's recordings.
pub struct RecordedShowScreen {
    group: String,
    list: Resource<Vec<LiveRecording>>,
    show: Option<RecordedShow>,
    grid: GridState,
    hours24: Option<bool>,
    settled: bool,
}

impl RecordedShowScreen {
    /// The page of the show whose recordings share `group`.
    pub fn new(group: String) -> RecordedShowScreen {
        RecordedShowScreen {
            group,
            list: resource(),
            show: None,
            grid: GridState::default(),
            hours24: None,
            settled: false,
        }
    }

    /// The show as listed, once loaded; `None` before, or when it has no recording left.
    pub fn show(&self) -> Option<&RecordedShow> {
        self.show.as_ref()
    }

    /// The list as it came, and the show in it.
    fn load(&mut self, cx: &mut AppCx) {
        if self.list.update(cx) {
            self.show = self.list.value().and_then(|l| RecordingRows::of(l).show(&self.group).cloned());
        }
    }
}

impl Screen for RecordedShowScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        let clock = Clock::read(*self.hours24.get_or_insert_with(|| cx.clock_24h()));
        self.load(cx);
        let failed = match self.list.state() {
            Load::Loading => return,
            Load::Failed { error, stale: None } => Some(error.clone()),
            _ => None,
        };
        self.settled = true;
        let id = ui.id("show");
        if let Some(e) = failed {
            let retry = id.with("retry");
            ui.initial_focus(retry.with("action"));
            if failure(ui, retry, HEADER_TOP, &e) {
                self.list.invalidate();
            }
            return;
        }
        // Its last recording went: the page closes with the next frame.
        let Some(show) = &self.show else { return };

        // The title row: the show's title, and beside it how many episodes it has.
        let title_y = HEADER_TOP + (HEADER_H - theme::PAGE_TITLE.line_height) / 2.0;
        let width = theme::CANVAS_W - theme::GUTTER - theme::SAFE_X;
        let count = t!("livetv.recordings.episodes", count = show.count());
        let count_w = ui.measure(&count, &theme::BODY, &TextOpts::line(width)).w;
        let title_w = (width - count_w - 16.0).max(width / 2.0);
        let drawn = ui.text(
            Point::new(theme::GUTTER, title_y),
            &show.title,
            &theme::PAGE_TITLE,
            &TextOpts::line(title_w),
            theme::fg(),
        );
        let count_y = HEADER_TOP + (HEADER_H - theme::BODY.line_height) / 2.0;
        let count_x = theme::GUTTER + drawn.w + 16.0;
        ui.text(
            Point::new(count_x, count_y),
            &count,
            &theme::BODY,
            &TextOpts::line(width - (count_x - theme::GUTTER)),
            theme::muted(),
        );

        // The episodes.
        let episodes = &show.episodes;
        let grid_id = id.with("episodes");
        let grid =
            PosterGrid::new(TileKind::Episode, CONTENT_TOP + WELLS_DOWN - theme::GRID_CONTENT_TOP).long_press(false);
        let r = grid.show(ui, grid_id, &mut self.grid, episodes.len(), |ui, slot| {
            episode_tile(ui, cx, slot, &episodes[slot.index], &clock)
        });
        ui.initial_focus(grid_id);
        if let Some(i) = r.activated {
            cx.play(play(&episodes[i], cx.now));
        }
    }

    fn event(&mut self, event: &AppEvent, cx: &mut AppCx) {
        match event {
            // Back from the player too: where it was stopped changed.
            AppEvent::RecordingsChanged | AppEvent::Changed | AppEvent::Shown => self.list.invalidate(),
            AppEvent::Visible(true) => {
                self.list.revalidate(cx.now);
                self.hours24 = None;
            }
            _ => {}
        }
    }

    fn gone(&mut self, cx: &mut AppCx) -> bool {
        self.load(cx);
        self.list.fresh() && self.show.is_none()
    }

    fn chrome(&self) -> Chrome {
        Chrome::Rail
    }

    fn takes_focus(&self) -> bool {
        self.settled
    }
}

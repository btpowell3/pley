//! An audiobook (`TvBookScreen.kt`), laid out as an album: its cover faint behind the page; at the
//! left the cover, its series, title, who wrote and reads it, its length and parts, how far the
//! profile is in it, then Play (where it was left, on any device), From the start, Mark as
//! finished and, while it plays, Now playing, and what it is about; at the right its parts, or the
//! chapters of a book in one file, the one playing marked. OK on a part plays the book from it, on
//! a chapter from its start, or pauses and resumes the part playing. Playing opens Now Playing, and
//! Back comes back here.

use pley_base::{Color, Icon, ImageRequest, Point, Rect, TextOpts, TextStyle};
use pley_core::model::{BookQueue, Chapter, ItemDetail, ItemList, ItemSummary};
use pley_core::model::{chapter_at, left_at, parts_of, playable_chapters};
use pley_core::store::snapshot_keys;
use pley_core::{ApiError, Promise};
use pley_i18n::t;
use pley_kit::{Button, List, ListState as ListScroll, RoundButton, TrackLine, backdrop_px, skeleton_block};
use pley_shell::{AppCx, AppEvent, Chrome, Load, Resource, Route, Screen};
use pley_ui::theme::{self, radius};
use pley_ui::{Dir, Dirs, Edge, Group, Ui};

use crate::book_page::{BookPage, RowPlays, book_page};
use crate::books::{BookNow, book_now, play_book};
use crate::player;
use crate::widgets::{FAINT_ART_PX, ListState, art_well, faint_art, list_failure, list_state, message};

/// The page's top, the left column's width and its cover at its largest (`TvBookScreen.kt`).
const TOP: f32 = 40.0;
const COLUMN: f32 = 340.0;
const ART: f32 = 220.0;
/// The cover at its smallest: it gives way so that what the book is about has two lines at least
/// above the screen's edge, where Android's runs off it.
const ART_MIN: f32 = 132.0;
const SUMMARY_LEAST: u16 = 2;
const SUMMARY_LINES: u16 = 6;
/// The faint art's alpha, an album's.
const FAINT: f32 = 0.14;
/// The parts: beside the column, to the right safe edge, the page's top to its bottom.
const LIST_X: f32 = theme::GUTTER + COLUMN + 24.0;
const LIST: Rect = Rect::new(LIST_X, TOP, theme::CANVAS_W - theme::SAFE_X - LIST_X, theme::CANVAS_H - TOP);
/// "Parts" above the lines: 4, its `Tv.Label` line, 4; 12 in.
const HEADING_H: f32 = 4.0 + 18.0 + 4.0;
/// Room after the last line, so it can come up from the screen's bottom edge.
const LIST_END: f32 = 120.0;
/// The bar of how far the book is heard.
const BAR_H: f32 = 4.0;
/// Between the column's words and its buttons.
const BUTTONS_GAP: f32 = 16.0;
/// Nothing shows for this long while the page loads, then its skeleton.
const SKELETON_AFTER: f64 = 0.3;

/// The cover, asked for at the screen's pixels: faint over the page, and in its well.
struct BookArt {
    px: (u32, u32),
    faint: Vec<ImageRequest>,
    cover: Vec<ImageRequest>,
}

/// Where Play goes on, as the server says when it is pressed: the part, and the book's parts.
type GoesOn = (Option<ItemSummary>, Vec<ItemSummary>);

/// A button of the left column, pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Play,
    FromStart,
    Finished(bool),
    NowPlaying,
}

/// Mark as finished (or not) was pressed: shown until the parts the server gives were asked for
/// after it took the mark. An answer asked before would otherwise take it back for a moment.
struct Marked {
    finished: bool,
    /// When the server had taken it.
    taken: Option<f64>,
}

/// An audiobook's page.
pub struct BookScreen {
    id: i64,
    detail: Resource<ItemDetail>,
    children: Resource<ItemList>,
    /// The part Play goes on from, for "Up to Part 3"; Play asks again when it is pressed.
    next: Resource<Option<ItemSummary>>,
    /// The one part of a book in one file, for its chapters.
    only: Option<(i64, Resource<ItemDetail>)>,
    parts: Vec<ItemSummary>,
    chapters: Vec<Chapter>,
    page: BookPage,
    art: Option<BookArt>,
    list: ListScroll,
    /// Play was pressed: where the book goes on is on its way.
    asked: Option<Promise<Result<GoesOn, ApiError>>>,
    /// The mark on its way to the server.
    marking: Option<Promise<Result<(), ApiError>>>,
    marked: Option<Marked>,
    problem: Option<String>,
    since: Option<f64>,
}

/// What `p` came to, once it has.
fn answer_of<T>(p: &mut Promise<Result<T, ApiError>>) -> Option<Result<T, ApiError>> {
    match p.take() {
        Some(a) => Some(a),
        None if p.failed() => Some(Err(ApiError::Unreadable("the request stopped".into()))),
        None => None,
    }
}

impl BookScreen {
    /// The page of audiobook `id`.
    pub fn new(id: i64) -> BookScreen {
        BookScreen {
            id,
            detail: Resource::new(Some(snapshot_keys::item(id)), move |api| api.item(id)),
            children: Resource::new(Some(snapshot_keys::children(id)), move |api| api.children(id)),
            next: Resource::new(Some(snapshot_keys::on_deck(id)), move |api| api.on_deck(id)),
            only: None,
            parts: Vec::new(),
            chapters: Vec::new(),
            page: BookPage::default(),
            art: None,
            list: ListScroll::default(),
            asked: None,
            marking: None,
            marked: None,
            problem: None,
            since: None,
        }
    }

    fn update(&mut self, cx: &mut AppCx) {
        let detail = self.detail.update(cx);
        let parts = self.children.update(cx);
        let next = self.next.update(cx);
        if parts {
            self.take_parts();
            match self.parts[..] {
                [ref only] if self.only.as_ref().is_none_or(|(id, _)| *id != only.id) => {
                    let id = only.id;
                    self.only = Some((id, Resource::new(Some(snapshot_keys::item(id)), move |api| api.item(id))));
                }
                [_] => {}
                _ => self.only = None,
            }
        }
        let only = self.only.as_mut().is_some_and(|(_, r)| r.update(cx));
        if detail {
            self.art = None;
        }
        if parts || only {
            let file = self.only.as_ref().and_then(|(_, r)| r.value()).and_then(|d| d.files.first());
            self.chapters = playable_chapters(file.map_or(&[], |f| &f.chapters));
        }
        if detail || parts || next || only {
            self.write();
        }
        self.collect(cx);
    }

    /// The parts as the server gives them, with the mark it hadn't taken by then.
    fn take_parts(&mut self) {
        self.parts = parts_of(self.children.value().map_or(&[], |l| &l.items));
        if self.marked.as_ref().and_then(|m| m.taken).is_some_and(|t| self.children.answered_since(t)) {
            self.marked = None;
        }
        if let Some(m) = &self.marked {
            for part in &mut self.parts {
                part.user_state.watched = m.finished;
                part.user_state.position_ms = 0;
            }
        }
    }

    /// Works out what the page says.
    fn write(&mut self) {
        let Some(book) = self.detail.value() else { return };
        let next = self.next.value().and_then(Option::as_ref);
        self.page = book_page(book, &self.parts, next, &self.chapters);
    }

    /// Asks the server for everything again.
    fn invalidate(&mut self) {
        self.detail.invalidate();
        self.children.invalidate();
        self.next.invalidate();
        if let Some((_, only)) = &mut self.only {
            only.invalidate();
        }
    }

    /// What was asked when a button was pressed.
    fn collect(&mut self, cx: &mut AppCx) {
        if let Some(answer) = self.asked.as_mut().and_then(answer_of) {
            self.asked = None;
            match (answer, self.detail.value()) {
                (Ok((next, parts)), Some(book)) => {
                    let queue = BookQueue::resumed(book, parts, next.as_ref());
                    self.start(cx, queue);
                }
                (Err(e), _) if !e.cancelled() => self.problem = Some(e.problem()),
                _ => {}
            }
        }
        if let Some(answer) = self.marking.as_mut().and_then(answer_of) {
            self.marking = None;
            match answer {
                Ok(()) => self.marked.iter_mut().for_each(|m| m.taken = Some(cx.now)),
                Err(e) => {
                    self.marked = None;
                    if !e.cancelled() {
                        self.problem = Some(e.problem());
                    }
                }
            }
            // As the server has it now, whatever came of it.
            self.invalidate();
            self.take_parts();
            self.write();
        }
    }

    /// Plays `queue` and opens Now Playing.
    fn start(&mut self, cx: &mut AppCx, queue: Option<BookQueue>) {
        self.problem = None;
        match queue {
            Some(queue) => {
                if play_book(cx, queue) {
                    cx.push(Route::NowPlaying);
                }
            }
            None => self.problem = Some(t!("book.pages.nothingToPlay").into()),
        }
    }

    /// Plays the book from `from_ms` into its part at `at`.
    fn start_at(&mut self, cx: &mut AppCx, at: usize, from_ms: i64) {
        let Some(book) = self.detail.value() else { return };
        let queue = BookQueue::at(book, self.parts.clone(), at, from_ms);
        self.start(cx, queue);
    }

    fn pressed(&mut self, cx: &mut AppCx, press: Press, now: Option<BookNow>) {
        match press {
            // The book in the player plays or pauses; otherwise it goes on where the profile is in
            // it, asked now, so that a book heard elsewhere since goes on from there.
            Press::Play if now.is_some() => toggle(cx),
            Press::Play => {
                if self.asked.is_none() {
                    self.problem = None;
                    let (id, parts) = (self.id, self.parts.clone());
                    self.asked = Some(cx.spawn(move |api| {
                        let next = api.on_deck(id)?;
                        let parts = if parts.is_empty() { parts_of(&api.children(id)?.items) } else { parts };
                        Ok((next, parts))
                    }));
                }
            }
            Press::FromStart => self.start_at(cx, 0, 0),
            Press::Finished(finished) => self.mark(cx, finished),
            Press::NowPlaying => cx.push(Route::NowPlaying),
        }
    }

    /// Every part heard to its end, or none: shown at once, and asked of the server.
    fn mark(&mut self, cx: &mut AppCx, finished: bool) {
        if self.marking.is_some() {
            return;
        }
        self.problem = None;
        let id = self.id;
        self.marking = Some(cx.spawn(move |api| api.set_watched(id, finished)));
        self.marked = Some(Marked { finished, taken: None });
        self.take_parts();
        self.write();
    }

    /// OK on a line.
    fn picked(&mut self, cx: &mut AppCx, plays: RowPlays, now: Option<BookNow>) {
        match (plays, now) {
            (RowPlays::Part { id, .. }, Some(now)) if now.part == id => toggle(cx),
            (RowPlays::Part { at, .. }, _) => {
                let from_ms = self.parts.get(at).map_or(0, left_at);
                self.start_at(cx, at, from_ms);
            }
            // The part playing moves to the chapter, and plays.
            (RowPlays::Chapter(start_ms), Some(_)) => {
                if let Some(m) = player::music(cx) {
                    m.seek_to(start_ms);
                    m.press_play();
                }
            }
            (RowPlays::Chapter(start_ms), None) => self.start_at(cx, 0, start_ms),
        }
    }

    fn pictures(&mut self, ui: &Ui, cx: &AppCx) {
        let px = (backdrop_px(ui).min(FAINT_ART_PX), ui.image_px(ART));
        if self.art.as_ref().is_some_and(|a| a.px == px) {
            return;
        }
        let poster = self.detail.value().and_then(|d| d.poster_url.clone());
        let one = |w: u32| poster.as_deref().and_then(|p| cx.image(p, w)).into_iter().collect();
        self.art = Some(BookArt { px, faint: one(px.0), cover: one(px.1) });
    }

    fn skeleton(&self, ui: &mut Ui, now: f64) {
        let since = self.since.unwrap_or(now);
        if now - since < SKELETON_AFTER {
            ui.repaint_after(since + SKELETON_AFTER - now);
            return;
        }
        skeleton_block(ui, Rect::new(theme::GUTTER, TOP, ART, ART), radius::TILE);
        skeleton_block(ui, Rect::new(theme::GUTTER, TOP + ART + 14.0, 180.0, 22.0), radius::BADGE);
        skeleton_block(ui, Rect::new(theme::GUTTER, TOP + ART + 44.0, 120.0, 16.0), radius::BADGE);
        lines_skeleton(ui);
    }

    fn content(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        self.pictures(ui, cx);
        let Some(art) = self.art.take() else { return };
        let now = book_now(cx).filter(|n| self.parts.iter().any(|p| p.id == n.part));
        faint_art(ui, &art.faint, self.detail.value().map_or("", |d| d.title.as_str()), FAINT);
        let press = self.left(ui, &art.cover, now);
        let picked = self.list(ui, now);
        self.art = Some(art);
        if let Some(press) = press {
            self.pressed(cx, press, now);
        }
        if let Some(plays) = picked {
            self.picked(cx, plays, now);
        }
    }

    /// The left column; the button pressed.
    fn left(&self, ui: &mut Ui, cover: &[ImageRequest], now: Option<BookNow>) -> Option<Press> {
        let book = self.detail.value()?;
        let page = &self.page;
        let x = theme::GUTTER;
        let words = [
            Words::one(&page.kicker, theme::CAPTION, theme::muted(), 0.0),
            Words { lines: 2, ..Words::one(&book.title, theme::TITLE, theme::fg(), 0.0) },
            Words::one(&page.byline, theme::LABEL, theme::fg(), 2.0),
            Words::one(&page.read_by, theme::CAPTION, theme::muted(), 2.0),
            Words::one(&page.meta, theme::CAPTION, theme::muted(), 4.0),
        ];
        let side = art_side(words.iter().map(|w| w.height(ui)).sum(), !page.summary.is_empty());
        let mut y = TOP;
        art_well(ui, Rect::new(x, y, side, side), cover, &book.title, book.kind.mark_glyph(), radius::TILE);
        y += side + 12.0;
        for w in &words {
            y += w.show(ui, x, y);
        }
        if let Some(progress) = &page.progress {
            let bar = Rect::new(x, y + 10.0, COLUMN, BAR_H);
            ui.fill(bar, theme::fg().alpha(0.2), BAR_H / 2.0);
            ui.fill(Rect::new(x, bar.y, COLUMN * progress.fraction, BAR_H), theme::accent(), BAR_H / 2.0);
            y = bar.bottom();
            y += Words::one(&progress.line, theme::CAPTION, theme::muted(), 4.0).show(ui, x, y);
        }
        y += BUTTONS_GAP;
        let press = self.buttons(ui, x, y, now);
        // Under the buttons, and the labels that show under round ones.
        y += theme::BUTTON_HEIGHT + theme::BUTTON_LABEL_ROOM;
        y += Words::one(&page.up_to, theme::CAPTION, theme::muted(), 4.0).show(ui, x, y);
        if let Some(problem) = &self.problem {
            y += Words { lines: 2, ..Words::one(problem, theme::CAPTION, theme::danger(), 8.0) }.show(ui, x, y);
        }
        let room = theme::CANVAS_H - theme::SAFE_Y - y - 12.0;
        let lines = ((room / theme::CAPTION.line_height).floor() as u16).min(SUMMARY_LINES);
        if lines > 0 {
            Words { lines, ..Words::one(&page.summary, theme::CAPTION, theme::fg().alpha(0.8), 12.0) }.show(ui, x, y);
        }
        press
    }

    fn buttons(&self, ui: &mut Ui, x: f32, y: f32, now: Option<BookNow>) -> Option<Press> {
        let page = &self.page;
        let playing = now.is_some_and(|n| n.playing);
        let loading = matches!(list_state(&self.children), ListState::Loading);
        let label = if playing {
            t!("book.actions.pause")
        } else if page.started() || now.is_some() {
            t!("book.actions.resume")
        } else if page.finished {
            t!("book.actions.listenAgain")
        } else {
            t!("book.actions.play")
        };
        let mut press = None;
        let column = ui.id("left");
        ui.group(column, Group::row().edge(Dir::Left, Edge::Out), |ui| {
            let mut bx = x;
            // Not turned off while the book is asked for: focus would leave it for the button beside
            // it, where a second press would act.
            let play = Button::pill(label)
                .icon(if playing { Icon::Pause } else { Icon::Play })
                .enabled(loading || !self.parts.is_empty());
            let play_id = ui.id("play");
            ui.initial_focus(play_id);
            if play.show(ui, play_id, Point::new(bx, y)).activated {
                press = Some(Press::Play);
            }
            bx += play.size(ui).w + theme::BUTTON_GAP;
            let mut round = |ui: &mut Ui, name: &str, icon: Icon, label: &str, on: bool, does: Press| {
                let button = RoundButton::new(icon, label).on_art(false).enabled(on);
                if button.show(ui, ui.id(name), Point::new(bx, y)).activated {
                    press = Some(does);
                }
                bx += button.size().w + theme::BUTTON_GAP;
            };
            if page.started() {
                round(ui, "start", Icon::RotateCcw, t!("book.actions.fromStart"), true, Press::FromStart);
            }
            let (icon, label) = if page.finished {
                (Icon::CircleCheck, t!("book.actions.markUnfinished"))
            } else {
                (Icon::Check, t!("book.actions.markFinished"))
            };
            round(ui, "finished", icon, label, !self.parts.is_empty(), Press::Finished(!page.finished));
            if now.is_some() {
                round(ui, "now", Icon::AudioLines, t!("music.actions.nowPlaying"), true, Press::NowPlaying);
            }
        });
        press
    }

    /// The parts or the chapters; what the line picked plays.
    fn list(&mut self, ui: &mut Ui, now: Option<BookNow>) -> Option<RowPlays> {
        // The chapters of a book in one file come with its part: the list waits to know whether it
        // has any, rather than show the part for a moment.
        let reading = self.only.as_ref().is_some_and(|(_, r)| matches!(r.state(), Load::Loading));
        let failed = match list_state(&self.children) {
            ListState::Loading => {
                lines_skeleton(ui);
                return None;
            }
            ListState::Failed(e) => Some(e.problem()),
            ListState::Ready => None,
        };
        if let Some(problem) = failed {
            if list_failure(ui, LIST.origin(), LIST.w, &problem).activated {
                self.children.invalidate();
            }
            return None;
        }
        if reading {
            lines_skeleton(ui);
            return None;
        }
        let rows = &self.page.rows;
        if rows.is_empty() {
            ui.text(
                LIST.origin(),
                t!("book.pages.nothingToPlay"),
                &theme::BODY,
                &TextOpts::wrap(LIST.w, 3),
                theme::muted(),
            );
            return None;
        }
        let chapters = self.page.chapters();
        let playing = now.is_some_and(|n| n.playing);
        let current = now.and_then(|n| match chapters {
            true => chapter_at(&self.chapters, n.position_ms),
            false => rows.iter().position(|r| matches!(r.plays, RowPlays::Part { id, .. } if id == n.part)),
        });
        if chapters && playing {
            // The line marked moves on with the book, at its fastest within a second or so.
            let next = current.map_or(0, |c| c + 1);
            let left = self.chapters.get(next).zip(now).map(|(c, n)| c.start_ms - n.position_ms);
            if let Some(ms) = left {
                ui.repaint_after((ms as f64 / 3_000.0).max(1.0));
            }
        }
        let heading = if chapters { t!("book.pages.chapters") } else { t!("book.pages.parts") };
        let finished = t!("book.pages.finished");
        let line = |i: usize| {
            let row = &rows[i];
            TrackLine {
                number: &row.number,
                title: &row.title,
                subtitle: matches!(row.plays, RowPlays::Part { heard: true, .. }).then_some(finished),
                duration: &row.time,
                current: current == Some(i),
                playing: current == Some(i) && playing,
                ..TrackLine::default()
            }
        };
        let id = ui.id("rows");
        let last = rows.len() + 1;
        let mut picked = None;
        // The heading, the lines, then room for the last to come up. Focus coming in lands on the
        // one playing, else on the first.
        List::new(LIST).held_stop(Dirs::VERTICAL).enter_at(current.unwrap_or(0) + 1).show(
            ui,
            id,
            &mut self.list,
            rows.len() + 2,
            |_, i| match i {
                0 => HEADING_H,
                i if i == last => LIST_END,
                i => line(i - 1).height(),
            },
            |ui, slot| match slot.index {
                0 => {
                    let at = Point::new(slot.rect.x + 12.0, slot.rect.y + 4.0);
                    ui.text(at, heading, &theme::LABEL, &TextOpts::line(LIST.w - 12.0), theme::subtle());
                }
                i if i == last => {}
                i => {
                    if line(i - 1).show(ui, slot.id, slot.rect).activated {
                        picked = Some(rows[i - 1].plays);
                    }
                }
            },
        );
        picked
    }
}

/// Words of the left column: nothing, and no room, when there are none.
struct Words<'a> {
    text: &'a str,
    style: TextStyle,
    color: Color,
    /// The room above them.
    above: f32,
    lines: u16,
}

impl<'a> Words<'a> {
    fn one(text: &'a str, style: TextStyle, color: Color, above: f32) -> Words<'a> {
        Words { text, style, color, above, lines: 1 }
    }

    fn opts(&self) -> TextOpts {
        if self.lines == 1 { TextOpts::line(COLUMN) } else { TextOpts::wrap(COLUMN, self.lines) }
    }

    fn height(&self, ui: &Ui) -> f32 {
        if self.text.is_empty() { 0.0 } else { self.above + ui.measure(self.text, &self.style, &self.opts()).h }
    }

    /// Draws them under `y`; their height with the room above.
    fn show(&self, ui: &mut Ui, x: f32, y: f32) -> f32 {
        if self.text.is_empty() {
            return 0.0;
        }
        let at = Point::new(x, y + self.above);
        self.above + ui.text(at, self.text, &self.style, &self.opts(), self.color).h
    }
}

/// The cover's side over words `words` tall: whole, less what the column lacks for how far the
/// book is heard and, when it says what it is about, two lines of that. The room is kept whether
/// or not the book is started, so the cover stays as it is when it is marked finished.
fn art_side(words: f32, summary: bool) -> f32 {
    let caption = theme::CAPTION.line_height;
    let progress = 10.0 + BAR_H + 4.0 + caption;
    let buttons = BUTTONS_GAP + theme::BUTTON_HEIGHT + theme::BUTTON_LABEL_ROOM;
    let up_to = 4.0 + caption;
    let about = if summary { 12.0 + SUMMARY_LEAST as f32 * caption } else { 0.0 };
    let room = theme::CANVAS_H - theme::SAFE_Y - TOP - 12.0;
    (room - words - progress - buttons - up_to - about).clamp(ART_MIN, ART)
}

/// The list's lines before they come.
fn lines_skeleton(ui: &mut Ui) {
    for i in 0..8 {
        skeleton_block(ui, Rect::new(LIST.x, LIST.y + 4.0 + i as f32 * 46.0, LIST.w, 36.0), radius::FIELD);
    }
}

/// Plays or pauses what is in the player.
fn toggle(cx: &mut AppCx) {
    if let Some(m) = player::music(cx) {
        m.toggle();
    }
}

impl Screen for BookScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        let now = cx.now;
        self.since.get_or_insert(now);
        self.update(cx);
        let asking = self.detail.asking();
        match self.detail.state() {
            Load::Failed { error, stale: None } if !asking => {
                let (title, body, back) = if error.is(404) {
                    (t!("book.pages.notFound"), t!("music.pages.notFoundBody").to_string(), true)
                } else if error.unreachable() {
                    (t!("music.pages.offline"), error.problem(), false)
                } else {
                    (t!("book.pages.failed"), error.problem(), false)
                };
                let action = if back { t!("music.actions.back") } else { t!("music.actions.retry") };
                if message(ui, title, &body, action).activated {
                    if back {
                        cx.back();
                    } else {
                        self.invalidate();
                    }
                }
            }
            Load::Loading | Load::Failed { stale: None, .. } => self.skeleton(ui, now),
            _ => self.content(ui, cx),
        }
    }

    fn event(&mut self, event: &AppEvent, cx: &mut AppCx) {
        match event {
            AppEvent::Changed => self.invalidate(),
            AppEvent::Shown => {
                // Play was pressed, and the page left before the answer: it won't start now.
                self.asked = None;
                self.detail.revalidate(cx.now);
                self.children.revalidate(cx.now);
                self.next.revalidate(cx.now);
            }
            _ => {}
        }
    }

    fn chrome(&self) -> Chrome {
        Chrome::Rail
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cover_gives_way_to_what_the_book_is_about() {
        // One line of each, and a title of two lines.
        let (short, long) = (99.0, 121.0);
        assert_eq!(art_side(short, false), 220.0);
        let side = art_side(short, true);
        assert!((150.0..200.0).contains(&side), "{side}");
        assert!(art_side(long, true) < side && art_side(long, true) >= ART_MIN);
        assert_eq!(art_side(400.0, true), ART_MIN);
    }
}

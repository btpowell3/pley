//! A library (`TvLibraryScreen.kt`, `TvLibraryControls.kt`, `TvLibraryParts.kt`, `JumpControl.kt`;
//! the TV app's `library.tsx`): its name and tabs; Recommended's rows; the whole library as a grid
//! with its sort, filters and A–Z jump; and its collections.
//!
//! The header is a 44 dp row at y 27: the name at x 96 and the tabs at the right safe edge, 8
//! apart; Up from a tab's content goes to the tab shown. The Library tab has its chips at y 80
//! (Sort, Filter, Unwatched, Genre, Year, the resolution and dynamic range while chosen, then the
//! count where it fits whole; sliding with focus when they don't all fit) and its grid's focused
//! row at y 136;
//! the jump control sits at x 872, level with that row. The view (sort, order, filters) and the
//! tab are kept per server, profile and library, read off the main thread before the page shows
//! (500 ms at most); a row's See all opens its collection, or for a row that is none (a server
//! before collections were rows) the Library tab in its order, kept only once changed.

use std::time::{Duration, Instant};

use pley_base::{Icon, MarkGlyph, Point, Size, TextOpts};
use pley_core::model::{
    CollectionCategories, CollectionGroup, CollectionList, CollectionSummary, Hub, Hubs, Library, LibraryCategory,
    LibraryFilters, LibraryQuery, LibrarySort, RangeFilter, ResolutionFilter, SortOrder, group_by_category,
};
use pley_core::store::{keys, snapshot_keys};
use pley_core::{ApiError, Promise};
use pley_i18n::t;
use pley_kit::{
    Button, ColumnState, GridState, Heading, JumpControl, ListRow, ListState, PosterGrid, Row, RowColumn, RowState,
    Section, SidePanel, Tile, TileKind, Trailing,
};
use pley_shell::{AppCx, AppEvent, Chrome, LibraryTab, Load, Resource, Route, Screen};
use pley_ui::theme;
use pley_ui::{Dir, Dirs, Edge, Group, Id, Tier, Ui, nudge};

use crate::alpha::{AlphaIndex, JUMP_FROM};
use crate::listing::{Listing, WINDOW_ABOVE, WINDOW_ABOVE_LOW};
use crate::parts::{Line, Rest, column_message, failed_title, titled_panel_lines};
use crate::tiles::{Cell, Quality, page_of, requests};
use crate::view::{
    collection_count, collections_label, count_label, default_order, default_view, filtered, fit, opening_tab,
    range_label, resolution_label, see_all_sort, see_all_view, smart_filter_of, sort_label, sorts_for, tab_label,
    tabs_for, unfiltered,
};

/// The header row's top and height.
const HEADER_Y: f32 = theme::SAFE_Y;
const HEADER_H: f32 = 44.0;
/// Between the tabs.
const TAB_GAP: f32 = 8.0;
/// The chips' row, and the Recommended rows' and Collections count's line.
const CHIPS_Y: f32 = theme::HEADER_Y_LIBRARY;
/// Between chips.
const CHIP_GAP: f32 = 10.0;
/// The grid's box: its focused row's wells 14 below, at 136.
const GRID_TOP: f32 = 122.0;
/// Where the Library tab's states start.
const STATE_TOP: f32 = 146.0;
/// Cells shown while the total isn't known (`UNKNOWN_CELLS`), and skeletons while a library's
/// collections come (`SKELETONS`).
const UNKNOWN_CELLS: usize = 18;
/// How long the page waits for its kept view before it shows anyway.
const KEPT_WAIT: f64 = 0.5;
/// Genre and Year chips cut their label at this width.
const CHIP_LABEL_MAX: f32 = 220.0;
/// The least the Genre and Sort chips' labels give way to, for the row to fit.
const CHIP_LABEL_MIN: f32 = 48.0;
/// Between the last chip and the count.
const COUNT_GAP: f32 = 8.0;

/// What this TV kept of a library: its view and its tab.
type Kept = (Option<LibraryQuery>, Option<String>);

/// A library's page.
pub struct LibraryScreen {
    id: i64,
    asked_tab: Option<LibraryTab>,
    see_all: Option<LibrarySort>,
    kept: Option<Promise<Kept>>,
    asked_at: Option<Instant>,
    /// The view and tab kept, once read (or given up on).
    ready: Option<Kept>,
    tab: Option<LibraryTab>,
    /// The tab the page opened on: its content takes the first focus.
    opened: Option<LibraryTab>,
    grid: Option<GridTab>,
    recommended: Option<RecommendedTab>,
    collections: Option<CollectionsTab>,
    /// The libraries couldn't be had: the page says so, with Retry.
    libraries_failed: bool,
}

impl LibraryScreen {
    /// The page of library `id`, on `tab` (else the one it was left on); `sort`: a row's See all.
    pub fn new(id: i64, tab: Option<LibraryTab>, sort: Option<LibrarySort>) -> LibraryScreen {
        LibraryScreen {
            id,
            asked_tab: tab.or(sort.map(|_| LibraryTab::Library)),
            see_all: sort,
            kept: None,
            asked_at: None,
            ready: None,
            tab: None,
            opened: None,
            grid: None,
            recommended: None,
            collections: None,
            libraries_failed: false,
        }
    }

    /// The tab shown, once decided.
    pub fn tab(&self) -> Option<LibraryTab> {
        self.tab
    }

    fn read_kept(&mut self, cx: &mut AppCx) {
        if self.ready.is_some() {
            return;
        }
        let (Some(server), Some(profile)) = (cx.state.server().map(str::to_string), cx.state.profile()) else {
            self.ready = Some((None, None));
            return;
        };
        if self.kept.is_none() {
            let store = cx.store().clone();
            let (view, tab) =
                (keys::library_view(&server, profile, self.id), keys::library_tab(&server, profile, self.id));
            // On the store's thread, behind the views this TV just kept and never behind requests.
            self.kept =
                Some(cx.tasks().spawn_store(move || (store.get::<LibraryQuery>(&view), store.get::<String>(&tab))));
            // The wait is timed from the read, as Android's is, not by frames: a slow frame that
            // asked would otherwise have used it up before the read began.
            self.asked_at = Some(Instant::now());
        }
        if let Some(p) = &mut self.kept
            && let Some(kept) = p.take()
        {
            self.ready = Some(kept);
            self.kept = None;
        } else if self.kept.as_ref().is_some_and(|p| p.failed())
            || self.asked_at.is_some_and(|t| t.elapsed() >= Duration::from_secs_f64(KEPT_WAIT))
        {
            self.ready = Some((None, None));
            self.kept = None;
        }
    }

    fn keep_tab(&self, cx: &mut AppCx, tab: LibraryTab) {
        let (Some(server), Some(profile)) = (cx.state.server(), cx.state.profile()) else { return };
        let (store, key) = (cx.store().clone(), keys::library_tab(server, profile, self.id));
        cx.tasks().detach_store(move || {
            if let Err(e) = store.set(&key, tab.as_str()) {
                log::warn!("library tab not kept: {e}");
            }
        });
    }

    fn show_tab(&mut self, cx: &mut AppCx, tab: LibraryTab) {
        if self.tab != Some(tab) {
            self.tab = Some(tab);
            self.keep_tab(cx, tab);
        }
    }

    /// Draws the header: the name and the tabs, Down from which goes to `down` (the tab's content);
    /// returns the tab chosen.
    fn header(
        &mut self,
        ui: &mut Ui,
        library: &Library,
        tabs: &[LibraryTab],
        shown: LibraryTab,
        down: Id,
    ) -> Option<LibraryTab> {
        let buttons: Vec<Button> =
            tabs.iter().map(|t| Button::tab(tab_label(*t, library.category()), *t == shown)).collect();
        let widths: Vec<f32> = buttons.iter().map(|b| b.size(ui).w).collect();
        let total: f32 = widths.iter().sum::<f32>() + TAB_GAP * (widths.len().saturating_sub(1)) as f32;
        let right = theme::CANVAS_W - theme::SAFE_X;
        let mut x = right - total;
        let name_w = (x - 16.0 - theme::GUTTER).max(40.0);
        let name_y = HEADER_Y + (HEADER_H - theme::PAGE_TITLE.line_height) / 2.0;
        ui.text(
            Point::new(theme::GUTTER, name_y),
            &library.name,
            &theme::PAGE_TITLE,
            &TextOpts::line(name_w),
            theme::fg(),
        );
        let tabs_id = ui.id("tabs");
        let shown_id = tabs_id.with(shown.as_str());
        // Up from the content comes back to the tab shown, not the nearest one; Down goes to the
        // content: the chips, the rows or the grid (`focusProperties { down = contentFocus }`).
        let group = Group::row().enter_at(shown_id).edge(Dir::Right, Edge::Stop).edge(Dir::Down, Edge::To(down));
        let y = HEADER_Y + (HEADER_H - theme::BUTTON_HEIGHT) / 2.0;
        let mut chosen = None;
        ui.group(tabs_id, group, |ui| {
            for ((tab, button), w) in tabs.iter().zip(&buttons).zip(&widths) {
                if button.show(ui, tabs_id.with(tab.as_str()), Point::new(x, y)).activated {
                    chosen = Some(*tab);
                }
                x += w + TAB_GAP;
            }
        });
        chosen
    }
}

impl Screen for LibraryScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        self.libraries_failed = false;
        let Some(libraries) = cx.state.libraries() else {
            // The libraries couldn't be had, with nothing saved (`TvLibraryScreen.kt`'s libraryError).
            if let Some(error) = cx.state.account_error() {
                let problem = error.problem();
                let title = failed_title(error, t!("library.messages.failed"));
                let r = column_message(ui, ui.id("failed"), 140.0, title, &problem, Some(t!("library.retry")));
                self.libraries_failed = true;
                if r.is_some_and(|r| r.activated) {
                    cx.state.load_account();
                }
            }
            return;
        };
        let Some(library) = libraries.iter().find(|l| l.id == self.id).cloned() else {
            column_message(
                ui,
                ui.id("missing"),
                140.0,
                t!("library.messages.missingTitle"),
                t!("library.messages.missingBody"),
                None,
            );
            return;
        };
        self.read_kept(cx);
        let Some((kept_view, kept_tab)) = self.ready.clone() else {
            ui.repaint_after(KEPT_WAIT);
            return;
        };
        let tabs = tabs_for(library.kind);
        let shown = match self.tab {
            Some(t) => t,
            None => {
                let kept = kept_tab.as_deref().and_then(LibraryTab::parse);
                let t = opening_tab(tabs, self.asked_tab, kept, kept_view.is_some());
                self.tab = Some(t);
                self.opened = Some(t);
                t
            }
        };
        let initial = self.opened == Some(shown);
        let tab_id = ui.id("tabs").with(shown.as_str());
        // The header first: the tab's panels draw over it.
        let down = match shown {
            LibraryTab::Library => ui.id("chips").with("sort"),
            LibraryTab::Recommended => ui.id("rows"),
            LibraryTab::Collections => match &self.collections {
                Some(col) if col.has_chip() => ui.id("collection-chips").with("category"),
                _ => ui.id("collections-grid"),
            },
        };
        let chosen_tab = self.header(ui, &library, tabs, shown, down);
        let low = ui.tier() == Tier::Low;
        match shown {
            LibraryTab::Library => {
                let see_all = self.see_all.take();
                let grid = self.grid.get_or_insert_with(|| {
                    // A See all's order is the view until it is changed here; only then is it kept.
                    let view = match see_all {
                        Some(sort) => see_all_view(sort, library.kind),
                        None => fit(kept_view.clone().unwrap_or_else(default_view), library.kind),
                    };
                    GridTab::new(&library, view, low)
                });
                let out = grid.ui(ui, cx, &library, initial, tab_id);
                if let Some(route) = out {
                    cx.push(route);
                }
            }
            LibraryTab::Recommended => {
                let rec = self.recommended.get_or_insert_with(|| RecommendedTab::new(&library));
                match rec.ui(ui, cx, &library, initial, tab_id) {
                    Some(RecommendedOut::Open(route)) => cx.push(route),
                    Some(RecommendedOut::SeeAll(sort)) => {
                        // A row's See all: the Library tab in that row's order, until changed there.
                        let view = see_all_view(sort, library.kind);
                        match &mut self.grid {
                            Some(grid) => grid.set_view(cx, &library, view, false),
                            None => self.see_all = Some(sort),
                        }
                        self.show_tab(cx, LibraryTab::Library);
                    }
                    None => {}
                }
            }
            LibraryTab::Collections => {
                let col = self.collections.get_or_insert_with(|| CollectionsTab::new(library.id));
                if let Some(route) = col.ui(ui, cx, &library, initial, tab_id) {
                    cx.push(route);
                }
            }
        }
        if let Some(tab) = chosen_tab {
            self.show_tab(cx, tab);
        }
    }

    fn back(&mut self, _cx: &mut AppCx) -> bool {
        match self.tab {
            Some(LibraryTab::Library) => self.grid.as_mut().is_some_and(GridTab::close_panel),
            Some(LibraryTab::Collections) => self.collections.as_mut().is_some_and(CollectionsTab::close_panel),
            _ => false,
        }
    }

    fn event(&mut self, event: &AppEvent, cx: &mut AppCx) {
        match event {
            AppEvent::Changed => {
                if let Some(g) = &mut self.grid {
                    g.listing.refresh();
                    g.filters.invalidate();
                }
                if let Some(r) = &mut self.recommended {
                    r.hubs.invalidate();
                }
                if let Some(c) = &mut self.collections {
                    c.invalidate();
                }
            }
            AppEvent::Shown => {
                if let Some(g) = &mut self.grid {
                    g.listing.revalidate(cx.now);
                    g.filters.revalidate(cx.now);
                }
                if let Some(r) = &mut self.recommended {
                    r.hubs.revalidate(cx.now);
                }
                if let Some(c) = &mut self.collections {
                    c.revalidate(cx.now);
                }
            }
            _ => {}
        }
    }

    fn chrome(&self) -> Chrome {
        Chrome::Rail
    }

    fn takes_focus(&self) -> bool {
        self.tab.is_some() || self.libraries_failed
    }

    fn modal(&self) -> bool {
        match self.tab {
            Some(LibraryTab::Library) => self.grid.as_ref().is_some_and(|g| g.panel.is_some()),
            Some(LibraryTab::Collections) => self.collections.as_ref().is_some_and(|c| c.panel_open),
            _ => false,
        }
    }
}

/// A panel of the Library tab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Panel {
    Sort,
    Filter,
    Genre,
    Year,
    Resolution,
    DynamicRange,
}

/// A line of the Filter panel: the "Show" heading and its three choices, Genre and Year, then
/// Resolution and Dynamic range where the library has them to choose (or one is chosen), then
/// Clear filters and Save as… while the view is filtered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FilterLine {
    Show,
    Watched(Option<bool>),
    Panel(Panel),
    Clear,
    SaveAs,
}

/// The Library tab: chips, the grid, the A–Z jump and the panels.
struct GridTab {
    view: LibraryQuery,
    kind: TileKind,
    audio: bool,
    listing: Listing,
    filters: Resource<LibraryFilters>,
    /// The Year panel's labels, worked out when the filters come.
    years: Vec<String>,
    grid: GridState,
    /// Bumped with each view, so a new view's grid starts afresh.
    generation: u64,
    alpha: Option<(u64, AlphaIndex)>,
    letter: usize,
    panel: Option<Panel>,
    /// The panel drawn while it slides out.
    last_panel: Panel,
    panel_list: ListState,
    /// A chip went with its value: Filter takes focus at the next frame.
    focus_filter: bool,
    /// How far the chips slide left: with most filters chosen they are wider than the screen.
    chips_shift: f32,
    rest: Rest,
    window_above: usize,
}

impl GridTab {
    fn new(library: &Library, view: LibraryQuery, low: bool) -> GridTab {
        let audio = library.kind.audio();
        let kind = if audio { TileKind::Square } else { TileKind::LibraryGrid };
        let window_above = if low { WINDOW_ABOVE_LOW } else { WINDOW_ABOVE };
        let id = library.id;
        let filters = Resource::new(Some(snapshot_keys::filters(id)), move |api| {
            if audio { Ok(LibraryFilters::default()) } else { api.library_filters(id) }
        });
        GridTab {
            listing: Listing::new(id, view.clone(), kind, window_above),
            view,
            kind,
            audio,
            filters,
            years: Vec::new(),
            grid: GridState::default(),
            generation: 0,
            alpha: None,
            letter: 0,
            panel: None,
            last_panel: Panel::Sort,
            panel_list: ListState::default(),
            focus_filter: false,
            chips_shift: 0.0,
            rest: Rest::default(),
            window_above,
        }
    }

    /// Lists the library in `view`; kept on the TV when `keep`.
    fn set_view(&mut self, cx: &mut AppCx, library: &Library, view: LibraryQuery, keep: bool) {
        let view = fit(view, library.kind);
        if keep && let (Some(server), Some(profile)) = (cx.state.server(), cx.state.profile()) {
            let (store, key, value) =
                (cx.store().clone(), keys::library_view(server, profile, library.id), view.clone());
            cx.tasks().detach_store(move || {
                if let Err(e) = store.set(&key, &value) {
                    log::warn!("library view not kept: {e}");
                }
            });
        }
        if view == self.view {
            return;
        }
        self.listing = Listing::new(library.id, view.clone(), self.kind, self.window_above);
        self.view = view;
        self.grid = GridState::default();
        self.generation += 1;
        self.alpha = None;
    }

    fn close_panel(&mut self) -> bool {
        self.panel.take().is_some()
    }

    /// Closes the Resolution or Dynamic range panel once chosen in. Cleared, its chip goes, so
    /// focus goes to Filter, where the choice is made again, once the panel has let it go.
    fn close_chooser(&mut self, cleared: bool) {
        self.panel = None;
        self.focus_filter |= cleared;
    }

    fn open_panel(&mut self, panel: Panel, current: usize) {
        self.panel = Some(panel);
        self.last_panel = panel;
        self.panel_list = ListState::at(current);
    }

    /// Draws the tab; returns a page to open.
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx, library: &Library, initial: bool, tab_id: Id) -> Option<Route> {
        let mut open = None;
        if self.filters.update(cx) {
            let years = self.filters.value().map_or(&[][..], |f| f.years.as_slice());
            self.years = years.iter().map(|y| y.to_string()).collect();
        }
        let px = ui.image_px(self.kind.size().w);
        let first = self.grid.index.saturating_sub(PosterGrid::columns_for(self.kind) * 2);
        self.listing.update(cx, first, px);
        let total = self.listing.total();
        let grid_id = ui.id(("grid", self.generation));

        // The A–Z jump: sorted by title, held whole, more than 30 titles.
        let jump = self.view.sort == LibrarySort::Title
            && self.listing.whole()
            && total.is_some_and(|t| t > JUMP_FROM)
            && !self.listing.windowed();
        if jump && self.alpha.as_ref().is_none_or(|(v, _)| *v != self.listing.version()) {
            let index = AlphaIndex::new(self.listing.cells().map(sort_key));
            self.alpha = Some((self.listing.version(), index));
        }
        let jump_id = ui.id("jump");

        // The states, else the grid.
        let message = self.message(total);
        let filtered_view = filtered(&self.view);
        if let Some(state) = message {
            match state {
                State::Failed => {
                    let error = self.listing.error().cloned().unwrap_or(ApiError::SignedOut);
                    let title = failed_title(&error, t!("library.messages.failed"));
                    let retry = Some(t!("library.retry"));
                    let r = column_message(ui, ui.id("state"), STATE_TOP, title, &error.problem(), retry);
                    if r.is_some_and(|r| r.activated) {
                        self.listing.refresh();
                    }
                }
                State::NoMatches => {
                    let (title, body) = (t!("library.messages.noMatchesTitle"), t!("library.messages.noMatchesBody"));
                    let clear = Some(t!("library.panel.clearFilters"));
                    let r = column_message(ui, ui.id("state"), STATE_TOP, title, body, clear);
                    if r.is_some_and(|r| r.activated) {
                        let view = unfiltered(&self.view);
                        self.set_view(cx, library, view, true);
                    }
                }
                State::Empty => {
                    let (title, body) = (t!("library.messages.emptyTitle"), t!("library.messages.emptyBody"));
                    column_message(ui, ui.id("state"), STATE_TOP, title, body, None);
                    if initial {
                        ui.initial_focus(tab_id);
                    }
                }
            }
        } else {
            let len = total.unwrap_or(UNKNOWN_CELLS);
            if initial {
                ui.initial_focus(grid_id.with(0u64));
            }
            let edge = if jump { Edge::To(jump_id) } else { Edge::Stop };
            // A held Right or Up stays in the grid; a press goes on to the jump control or the
            // chips.
            let grid = PosterGrid::new(self.kind, GRID_TOP).right_edge(edge).held_stop(Dirs::RIGHT.union(Dirs::UP));
            let kind = self.kind;
            let listing = &self.listing;
            let r = grid.show(ui, grid_id, &mut self.grid, len, |ui, slot| match listing.at(slot.index) {
                Some(cell) => cell.tile(kind).paint(ui, slot),
                None => Tile::skeleton(kind).paint(ui, slot),
            });
            if let Some(i) = r.activated
                && let Some(cell) = self.listing.at(i)
            {
                open = Some(page_of(&cell.item));
            }
            if let Some(i) = r.actions
                && let Some(cell) = self.listing.at(i)
            {
                cx.tile_actions(cell.item.id, false);
            }
            let focused = r.focused.and_then(|i| self.listing.at(i)).map(|c| &c.item);
            let rested = focused.is_some() && ui.rested();
            self.rest.update(cx, focused, rested);
            if jump && let Some((_, alpha)) = &self.alpha {
                let available = alpha.available();
                let control = JumpControl { available: &available, current: alpha.letter_at(self.grid.index) };
                let group = Group::free().edge(Dir::Left, Edge::To(grid_id)).edge(Dir::Right, Edge::Stop);
                let at = Point::new(pley_kit::JUMP_X, GRID_TOP + theme::GRID_CONTENT_TOP);
                let answer = ui.group(ui.id("jump-group"), group, |ui| control.show(ui, jump_id, at, &mut self.letter));
                if let Some(letter) = answer.chosen {
                    self.grid.focus_to(alpha.jump_target(letter));
                }
            }
        }

        // The chips, then the count.
        self.chips(ui, cx, library, total, filtered_view);

        // The panels: one at a time, sliding out as they close.
        open = open.or(self.panels(ui, cx, library));
        open
    }

    fn message(&self, total: Option<usize>) -> Option<State> {
        if total.is_none() && self.listing.error().is_some() {
            Some(State::Failed)
        } else if total == Some(0) && filtered(&self.view) {
            Some(State::NoMatches)
        } else if total == Some(0) {
            Some(State::Empty)
        } else {
            None
        }
    }

    fn chips(&mut self, ui: &mut Ui, cx: &mut AppCx, library: &Library, total: Option<usize>, filtered_view: bool) {
        let order = self.view.order.unwrap_or(default_order(self.view.sort));
        let sort_icon = if order == SortOrder::Asc { Icon::ArrowUpNarrowWide } else { Icon::ArrowDownWideNarrow };
        let (genres, years) = match self.filters.value() {
            Some(f) => (f.genres.len(), f.years.len()),
            None => (0, 0),
        };
        let year_label = self.view.year.map(|y| y.to_string());
        // Each chip's name, label and button.
        let sort = sort_label(self.view.sort);
        let mut chips: Vec<(&'static str, &str, Button)> = vec![("sort", sort, Button::chip(sort).icon(sort_icon))];
        if !self.audio {
            let filter = t!("library.chips.filter");
            chips.push(("filter", filter, Button::chip(filter).icon(Icon::SlidersHorizontal)));
            let unwatched = t!("library.chips.unwatched");
            chips.push(("unwatched", unwatched, Button::chip(unwatched).selected(self.view.watched == Some(false))));
            if genres > 0 || self.view.genre.is_some() {
                let label = self.view.genre.as_deref().unwrap_or(t!("library.chips.genre"));
                let b = Button::chip(label).selected(self.view.genre.is_some()).max_label_width(CHIP_LABEL_MAX);
                chips.push(("genre", label, b));
            }
            if years > 0 || self.view.year.is_some() {
                let label = year_label.as_deref().unwrap_or(t!("library.chips.year"));
                chips.push(("year", label, Button::chip(label).selected(self.view.year.is_some())));
            }
            // The row has no room for two more choosers: Resolution and Dynamic range are chosen
            // in the Filter panel, and show here only while chosen, named by their value.
            if let Some(r) = self.view.resolution.map(resolution_label) {
                chips.push(("resolution", r, Button::chip(r).selected(true)));
            }
            if let Some(r) = self.view.dynamic_range.map(range_label) {
                chips.push(("range", r, Button::chip(r).selected(true)));
            }
        }
        // With most filters chosen, the genre's name gives way, then the sort's (its panel names
        // it whole), so the row ends within the safe area.
        let right = theme::CANVAS_W - theme::SAFE_X;
        let row_w = chips.iter().map(|(_, _, b)| b.size(ui).w + CHIP_GAP).sum::<f32>() - CHIP_GAP;
        let mut over = theme::GUTTER + row_w - right;
        for yielding in ["genre", "sort"] {
            if over <= 0.0 {
                break;
            }
            let Some((_, label, button)) = chips.iter_mut().find(|(name, _, _)| *name == yielding) else { continue };
            let shown = ui.measure(label, &theme::LABEL, &TextOpts::line(f32::MAX)).w.min(CHIP_LABEL_MAX);
            let cut = (shown - over).max(CHIP_LABEL_MIN).min(shown);
            *button = button.max_label_width(cut);
            over -= shown - cut;
        }
        // Wider than the screen still (a long genre, a year and both qualities chosen), the row
        // slides to keep the focused chip whole between the gutter and the safe area's edge, as
        // Search's recent searches and the other TV apps' chips do; past the gutter, chips go
        // under the rail's fade.
        let chips_id = ui.id("chips");
        let mut places = Vec::with_capacity(chips.len());
        let mut x = theme::GUTTER;
        for (_, _, button) in &chips {
            let w = button.size(ui).w;
            places.push((x, w));
            x += w + CHIP_GAP;
        }
        let end = x - CHIP_GAP;
        let most = (end - right).max(0.0);
        let focused = chips.iter().position(|(name, _, _)| ui.is_focused(chips_id.with(*name)));
        if let Some((x, w)) = focused.map(|i| places[i]) {
            self.chips_shift = nudge(self.chips_shift, x, x + w, theme::GUTTER, right, 0.0, most);
        }
        // Fewer chips (a filter cleared): no further than they need.
        self.chips_shift = self.chips_shift.min(most);
        let shift = ui.scroll(chips_id.with("shift"), self.chips_shift, pley_kit::SCROLL);
        let mut acted: Option<&'static str> = None;
        ui.group(chips_id, Group::row().edge(Dir::Left, Edge::Out).edge(Dir::Right, Edge::Stop), |ui| {
            for ((name, _, button), (x, _)) in chips.iter().zip(&places) {
                if button.show(ui, chips_id.with(*name), Point::new(x - shift, CHIPS_Y)).activated {
                    acted = Some(*name);
                }
            }
        });
        if std::mem::take(&mut self.focus_filter) {
            ui.request_focus(chips_id.with("filter"));
        }
        // The count after the chips, whole or not at all, as in the other TV apps: cut short
        // ("23 of 1,5…") it would say nothing.
        if let Some(total) = total {
            let of = (filtered_view && library.item_count >= total as i64).then_some(library.item_count);
            let text = count_label(total as i64, library.category(), of);
            let room = right - end - COUNT_GAP;
            if ui.measure(&text, &theme::CAPTION, &TextOpts::line(f32::MAX)).w <= room {
                let y = CHIPS_Y + (theme::BUTTON_HEIGHT - theme::CAPTION.line_height) / 2.0;
                let at = Point::new(end + COUNT_GAP - shift, y);
                ui.text(at, &text, &theme::CAPTION, &TextOpts::line(room), theme::muted());
            }
        }
        match acted {
            Some("sort") => {
                let at = sorts_for(library.kind).iter().position(|s| *s == self.view.sort).unwrap_or(0);
                self.open_panel(Panel::Sort, at);
            }
            Some("filter") => self.open_panel(Panel::Filter, self.show_line()),
            Some("unwatched") => {
                let watched = if self.view.watched == Some(false) { None } else { Some(false) };
                let view = LibraryQuery { watched, ..self.view.clone() };
                self.set_view(cx, library, view, true);
            }
            Some("genre") => {
                let at = self.genre_line();
                self.open_panel(Panel::Genre, at);
            }
            Some("year") => {
                let at = self.year_line();
                self.open_panel(Panel::Year, at);
            }
            Some("resolution") => {
                let at = self.resolution_line();
                self.open_panel(Panel::Resolution, at);
            }
            Some("range") => {
                let at = self.range_line();
                self.open_panel(Panel::DynamicRange, at);
            }
            _ => {}
        }
    }

    /// The Filter panel's lines ([`FilterLine`]).
    fn filter_lines(&self) -> Vec<FilterLine> {
        let mut lines = vec![
            FilterLine::Show,
            FilterLine::Watched(None),
            FilterLine::Watched(Some(false)),
            FilterLine::Watched(Some(true)),
            FilterLine::Panel(Panel::Genre),
            FilterLine::Panel(Panel::Year),
        ];
        if !self.resolutions().is_empty() || self.view.resolution.is_some() {
            lines.push(FilterLine::Panel(Panel::Resolution));
        }
        if !self.ranges().is_empty() || self.view.dynamic_range.is_some() {
            lines.push(FilterLine::Panel(Panel::DynamicRange));
        }
        if filtered(&self.view) {
            lines.extend([FilterLine::Clear, FilterLine::SaveAs]);
        }
        lines
    }

    /// The Filter panel's line with the "Show" choice in force (under the fixed title: "Show",
    /// All, Unwatched, Watched, then the filters' rows, Clear filters and Save as…).
    fn show_line(&self) -> usize {
        match self.view.watched {
            None => 1,
            Some(false) => 2,
            Some(true) => 3,
        }
    }

    /// The resolutions the Resolution panel offers: the server's, in its order, but any this app
    /// doesn't know.
    fn resolutions(&self) -> Vec<ResolutionFilter> {
        let offered = self.filters.value().map_or(&[][..], |f| f.resolutions.as_slice());
        offered.iter().copied().filter(|r| *r != ResolutionFilter::Unknown).collect()
    }

    /// The dynamic ranges the Dynamic range panel offers, as [`GridTab::resolutions`].
    fn ranges(&self) -> Vec<RangeFilter> {
        let offered = self.filters.value().map_or(&[][..], |f| f.dynamic_ranges.as_slice());
        offered.iter().copied().filter(|r| *r != RangeFilter::Unknown).collect()
    }

    /// The Resolution panel's line in force: All resolutions, then the resolutions.
    fn resolution_line(&self) -> usize {
        self.view.resolution.and_then(|r| self.resolutions().iter().position(|x| *x == r)).map_or(0, |i| i + 1)
    }

    /// The Dynamic range panel's line in force: All dynamic ranges, then the ranges.
    fn range_line(&self) -> usize {
        self.view.dynamic_range.and_then(|r| self.ranges().iter().position(|x| *x == r)).map_or(0, |i| i + 1)
    }

    /// The Genre panel's line in force: All genres, then the genres.
    fn genre_line(&self) -> usize {
        let genres = self.filters.value().map(|f| f.genres.as_slice()).unwrap_or(&[]);
        self.view.genre.as_ref().and_then(|g| genres.iter().position(|x| x == g)).map_or(0, |i| i + 1)
    }

    /// The Year panel's line in force: All years, then the years.
    fn year_line(&self) -> usize {
        let years = self.filters.value().map(|f| f.years.as_slice()).unwrap_or(&[]);
        self.view.year.and_then(|y| years.iter().position(|x| *x == y)).map_or(0, |i| i + 1)
    }

    /// The line focus opens `panel` on: the choice in force.
    fn initial_line(&self, panel: Panel, library: &Library) -> usize {
        match panel {
            Panel::Sort => sorts_for(library.kind).iter().position(|s| *s == self.view.sort).unwrap_or(0),
            Panel::Filter => self.show_line(),
            Panel::Genre => self.genre_line(),
            Panel::Year => self.year_line(),
            Panel::Resolution => self.resolution_line(),
            Panel::DynamicRange => self.range_line(),
        }
    }

    /// Draws the open panel (or the one sliding out), its title fixed above its lines; returns a
    /// page to open. Its lines are worked out only while it shows.
    fn panels(&mut self, ui: &mut Ui, cx: &mut AppCx, library: &Library) -> Option<Route> {
        let open = self.panel.is_some();
        let panel = self.panel.unwrap_or(self.last_panel);
        let initial = self.initial_line(panel, library);
        let sorts = sorts_for(library.kind);
        let panel_id = ui.id("panel");
        let list_id = ui.id(("panel-list", panel as u8));
        let mut chosen = None;
        let filter_lines = self.filter_lines();
        let (resolutions, ranges) = (self.resolutions(), self.ranges());
        let (view, labels, state) = (&self.view, &self.years, &mut self.panel_list);
        let filters = self.filters.value();
        let genres = filters.map_or(&[][..], |f| f.genres.as_slice());
        let years = filters.map_or(&[][..], |f| f.years.as_slice());
        SidePanel::new().back_closes(false).show(ui, panel_id, open, |ui, area| {
            let order = view.order.unwrap_or(default_order(view.sort));
            let genre_value = view.genre.as_deref().unwrap_or(t!("library.panel.unchosen.genre"));
            let year_value = view.year.map_or_else(|| t!("library.panel.unchosen.year").into(), |y| y.to_string());
            let resolution_value = view.resolution.map_or(t!("library.panel.unchosen.resolution"), resolution_label);
            let range_value = view.dynamic_range.map_or(t!("library.panel.unchosen.dynamicRange"), range_label);
            let mut lines: Vec<Line> = Vec::new();
            let title = match panel {
                Panel::Sort => {
                    for s in sorts {
                        lines.push(Line::Row(ListRow::new(sort_label(*s)).checked(*s == view.sort)));
                    }
                    lines.push(Line::Heading(Heading::Small, t!("library.panel.order")));
                    lines.push(Line::Row(ListRow::new(t!("library.panel.ascending")).checked(order == SortOrder::Asc)));
                    lines.push(Line::Row(
                        ListRow::new(t!("library.panel.descending")).checked(order == SortOrder::Desc),
                    ));
                    t!("library.panel.sortBy")
                }
                Panel::Filter => {
                    for line in &filter_lines {
                        lines.push(match line {
                            FilterLine::Show => Line::Heading(Heading::Small, t!("library.panel.show")),
                            FilterLine::Watched(w) => {
                                let label = match w {
                                    None => t!("library.panel.all"),
                                    Some(false) => t!("library.panel.unwatched"),
                                    Some(true) => t!("library.panel.watched"),
                                };
                                Line::Row(ListRow::new(label).checked(view.watched == *w))
                            }
                            FilterLine::Panel(p) => {
                                let (label, value) = match p {
                                    Panel::Genre => (t!("library.panel.genre"), genre_value),
                                    Panel::Year => (t!("library.panel.year"), year_value.as_str()),
                                    Panel::Resolution => (t!("library.panel.resolution"), resolution_value),
                                    _ => (t!("library.panel.dynamicRange"), range_value),
                                };
                                Line::Row(ListRow::new(label).trailing(Trailing::Value(value)))
                            }
                            FilterLine::Clear => Line::Row(ListRow::new(t!("library.panel.clearFilters"))),
                            FilterLine::SaveAs => Line::Row(ListRow::new(t!("library.panel.saveAs")).icon(Icon::Save)),
                        });
                    }
                    t!("library.panel.filter")
                }
                Panel::Genre => {
                    lines.push(Line::Row(ListRow::new(t!("library.panel.allGenres")).checked(view.genre.is_none())));
                    for g in genres {
                        lines.push(Line::Row(ListRow::new(g).checked(view.genre.as_ref() == Some(g))));
                    }
                    t!("library.panel.genre")
                }
                Panel::Year => {
                    lines.push(Line::Row(ListRow::new(t!("library.panel.allYears")).checked(view.year.is_none())));
                    for (y, label) in years.iter().zip(labels) {
                        lines.push(Line::Row(ListRow::new(label).checked(view.year == Some(*y))));
                    }
                    t!("library.panel.year")
                }
                Panel::Resolution => {
                    let all = ListRow::new(t!("library.panel.allResolutions")).checked(view.resolution.is_none());
                    lines.push(Line::Row(all));
                    for r in &resolutions {
                        let row = ListRow::new(resolution_label(*r)).checked(view.resolution == Some(*r));
                        lines.push(Line::Row(row));
                    }
                    t!("library.panel.resolution")
                }
                Panel::DynamicRange => {
                    let none = view.dynamic_range.is_none();
                    lines.push(Line::Row(ListRow::new(t!("library.panel.allDynamicRanges")).checked(none)));
                    for r in &ranges {
                        lines.push(Line::Row(ListRow::new(range_label(*r)).checked(view.dynamic_range == Some(*r))));
                    }
                    t!("library.panel.dynamicRange")
                }
            };
            chosen = titled_panel_lines(ui, list_id, area, state, title, &lines, Some(initial));
        });
        let chosen = chosen.filter(|_| open)?;
        let view = self.view.clone();
        let mut route = None;
        match panel {
            Panel::Sort => {
                let n = sorts.len();
                let next = if chosen < n {
                    let sort = sorts[chosen];
                    // The sort in force keeps its order (`LibraryViewModel.sortBy`).
                    if sort == view.sort {
                        view
                    } else {
                        LibraryQuery { sort, order: Some(default_order(sort)), ..view }
                    }
                } else if chosen == n + 1 {
                    LibraryQuery { order: Some(SortOrder::Asc), ..view }
                } else {
                    LibraryQuery { order: Some(SortOrder::Desc), ..view }
                };
                self.set_view(cx, library, next, true);
                self.panel = None;
            }
            Panel::Filter => match filter_lines.get(chosen) {
                Some(FilterLine::Watched(watched)) => {
                    self.set_view(cx, library, LibraryQuery { watched: *watched, ..view }, true);
                }
                Some(FilterLine::Panel(sub)) => {
                    let at = self.initial_line(*sub, library);
                    self.open_panel(*sub, at);
                    ui.request_focus(ui.id(("panel-list", *sub as u8)).with(at as u64));
                }
                Some(FilterLine::Clear) => {
                    self.set_view(cx, library, unfiltered(&view), true);
                    self.panel = None;
                }
                Some(FilterLine::SaveAs) => {
                    // Save as…: Save these filters; Back from it lands on the Filter chip.
                    self.panel = None;
                    ui.request_focus(ui.id("chips").with("filter"));
                    let smart = pley_shell::SmartPlaylist { library_id: library.id, filter: smart_filter_of(&view) };
                    route = Some(Route::NewPlaylist { item_ids: Vec::new(), smart: Some(smart) });
                }
                Some(FilterLine::Show) | None => {}
            },
            Panel::Genre => {
                let genres = self.filters.value().map_or(&[][..], |f| f.genres.as_slice());
                let genre = if chosen == 0 { None } else { genres.get(chosen - 1).cloned() };
                self.set_view(cx, library, LibraryQuery { genre, ..view }, true);
                self.panel = None;
            }
            Panel::Year => {
                let years = self.filters.value().map_or(&[][..], |f| f.years.as_slice());
                let year = if chosen == 0 { None } else { years.get(chosen - 1).copied() };
                self.set_view(cx, library, LibraryQuery { year, ..view }, true);
                self.panel = None;
            }
            Panel::Resolution => {
                let resolution = if chosen == 0 { None } else { resolutions.get(chosen - 1).copied() };
                self.set_view(cx, library, LibraryQuery { resolution, ..view }, true);
                self.close_chooser(resolution.is_none());
            }
            Panel::DynamicRange => {
                let dynamic_range = if chosen == 0 { None } else { ranges.get(chosen - 1).copied() };
                self.set_view(cx, library, LibraryQuery { dynamic_range, ..view }, true);
                self.close_chooser(dynamic_range.is_none());
            }
        }
        route
    }
}

/// The Library tab's states.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    Failed,
    NoMatches,
    Empty,
}

/// A tab's content came after focus went to the tab (it had nothing to focus while loading): the
/// first time, focus goes on to `target`, as when the page opens with its content saved.
fn place(ui: &mut Ui, placed: &mut bool, tab: Id, target: Id) {
    if !std::mem::replace(placed, true) && ui.is_focused(tab) {
        ui.request_focus(target);
    }
}

/// What the A–Z reads of a title: its sort title, else its title.
fn sort_key(cell: &Cell) -> &str {
    if cell.item.sort_title.trim().is_empty() { &cell.item.title } else { &cell.item.sort_title }
}

/// What a Recommended row holds.
struct RecRow {
    key: String,
    title: String,
    kind: TileKind,
    cells: Vec<Cell>,
    see_all: Option<SeeAll>,
    /// Its titles can be taken out of it: Continue Watching, and Continue Listening.
    removes: bool,
    /// Where the row is scrolled and focused, kept when the rows come again.
    state: RowState,
}

/// Where a Recommended row's See all goes.
#[derive(Clone, Debug, PartialEq)]
enum SeeAll {
    /// The row's collection (or the merged page of several).
    Open(Route),
    /// The Library tab in this order.
    Sort(LibrarySort),
}

/// A Recommended row's See all: its collections, else the Library tab in the row's order.
fn see_all_of(hub: &Hub) -> Option<SeeAll> {
    Route::of_collections(&hub.collection_ids).map(SeeAll::Open).or_else(|| see_all_sort(&hub.key).map(SeeAll::Sort))
}

/// A collection as a tile shows it.
struct CollectionCell {
    collection: CollectionSummary,
    subtitle: String,
    count: String,
    art: Vec<pley_base::ImageRequest>,
}

impl CollectionCell {
    fn new(cx: &AppCx, collection: CollectionSummary, category: Option<LibraryCategory>, px: u32) -> CollectionCell {
        let art = match (cx.api(), &collection.poster_url) {
            (Some(api), Some(path)) => requests(api, std::slice::from_ref(path), px),
            _ => Vec::new(),
        };
        CollectionCell {
            subtitle: collection_count(collection.item_count, category),
            count: pley_i18n::number(collection.item_count),
            art,
            collection,
        }
    }
}

/// What the Recommended tab asks of the page.
enum RecommendedOut {
    Open(Route),
    SeeAll(LibrarySort),
}

/// The Recommended tab: the library's rows (the collections administrators put there).
struct RecommendedTab {
    hubs: Resource<Hubs>,
    rows: Vec<RecRow>,
    column: ColumnState,
    rest: Rest,
    /// Whether the first tile took focus from the tab once the rows came.
    placed: bool,
}

impl RecommendedTab {
    fn new(library: &Library) -> RecommendedTab {
        let id = library.id;
        RecommendedTab {
            hubs: Resource::new(Some(snapshot_keys::library_hubs(id)), move |api| api.library_hubs(id)),
            rows: Vec::new(),
            column: ColumnState::default(),
            rest: Rest::default(),
            placed: false,
        }
    }

    fn build_rows(&mut self, ui: &Ui, cx: &AppCx, library: &Library) {
        let audio = library.kind.audio();
        let hubs: Vec<Hub> = self.hubs.value().map(|h| h.hubs.clone()).unwrap_or_default();
        let mut states: std::collections::HashMap<String, RowState> =
            self.rows.drain(..).map(|r| (r.key, r.state)).collect();
        self.rows = hubs
            .into_iter()
            .filter(|h| !h.items.is_empty())
            .map(|hub| {
                let (continue_watching, continue_listening) = (hub.continue_watching(), hub.continue_listening());
                let see_all = see_all_of(&hub);
                let kind = if continue_watching {
                    TileKind::Landscape
                } else if audio {
                    TileKind::Square
                } else {
                    TileKind::Poster
                };
                let px = ui.image_px(kind.size().w);
                let cells = match cx.api() {
                    Some(api) => hub.items.into_iter().map(|i| Cell::new(i, api, kind, px, Quality::NONE)).collect(),
                    None => Vec::new(),
                };
                RecRow {
                    see_all,
                    state: states.remove(&hub.key).unwrap_or_default(),
                    key: hub.key,
                    title: hub.title,
                    kind,
                    cells,
                    removes: continue_watching || continue_listening,
                }
            })
            .collect();
    }

    fn ui(
        &mut self,
        ui: &mut Ui,
        cx: &mut AppCx,
        library: &Library,
        initial: bool,
        tab_id: Id,
    ) -> Option<RecommendedOut> {
        if self.hubs.update(cx) {
            self.build_rows(ui, cx, library);
        }
        match self.hubs.state() {
            Load::Loading => {
                // Two still rows of seven posters.
                let pitch = 18.0 + 22.0 + TileKind::Poster.size().h + theme::ROW_GAP;
                for k in 0..2 {
                    pley_kit::skeleton_row(
                        ui,
                        CHIPS_Y + k as f32 * pitch,
                        Size::new(180.0, 18.0),
                        22.0,
                        TileKind::Poster,
                        7,
                    );
                }
                if initial {
                    ui.initial_focus(tab_id);
                }
                return None;
            }
            Load::Failed { error, stale: None } => {
                let title = failed_title(error, t!("library.messages.recommendedFailed"));
                let problem = error.problem();
                let r = column_message(ui, ui.id("state"), CHIPS_Y, title, &problem, Some(t!("library.retry")));
                if r.is_some_and(|r| r.activated) {
                    self.hubs.invalidate();
                }
                return None;
            }
            _ => {}
        }
        if self.rows.is_empty() {
            let title = t!("library.messages.recommendedEmptyTitle");
            column_message(ui, ui.id("state"), CHIPS_Y, title, t!("library.messages.recommendedEmptyBody"), None);
            if initial {
                ui.initial_focus(tab_id);
            }
            return None;
        }
        let sections: Vec<Section> = self
            .rows
            .iter()
            .enumerate()
            .map(|(i, r)| Section::new(i as u64, r.kind.row_height(true), Some(CHIPS_Y)))
            .collect();
        let column_id = ui.id("rows");
        if initial {
            let r = &self.rows[0];
            let target = column_id.with(0u64).with(r.key.as_str()).with(r.cells[0].item.id as u64);
            ui.initial_focus(target);
            place(ui, &mut self.placed, tab_id, target);
        }
        let mut out = None;
        let mut focused_at = None;
        let rows = &mut self.rows;
        RowColumn::new(CHIPS_Y).clip_above(Some(CHIPS_Y - theme::ROWS_CLIP_ABOVE)).show(
            ui,
            column_id,
            &mut self.column,
            &sections,
            |ui, i, top| {
                let Some(row) = rows.get_mut(i) else { return };
                let len = row.cells.len() + row.see_all.is_some() as usize;
                let row_id = ui.id(row.key.as_str());
                let (cells, kind) = (&row.cells, row.kind);
                let r = Row::new(kind, top).header(&row.title).show(
                    ui,
                    row_id,
                    &mut row.state,
                    len,
                    |k| cells.get(k).map_or(u64::MAX, |c| c.item.id as u64),
                    |ui, slot| match cells.get(slot.index) {
                        Some(cell) => cell.tile(kind).paint(ui, slot),
                        None => Tile::see_all(kind, t!("library.seeAll")).paint(ui, slot),
                    },
                );
                if let Some(k) = r.activated {
                    out = match (row.cells.get(k), &row.see_all) {
                        (Some(cell), _) => Some(RecommendedOut::Open(page_of(&cell.item))),
                        (None, Some(SeeAll::Open(route))) => Some(RecommendedOut::Open(route.clone())),
                        (None, Some(SeeAll::Sort(sort))) => Some(RecommendedOut::SeeAll(*sort)),
                        (None, None) => out.take(),
                    };
                }
                if let Some(cell) = r.actions.and_then(|k| row.cells.get(k)) {
                    cx.tile_actions(cell.item.id, row.removes);
                }
                if let Some(k) = r.focused.filter(|k| *k < row.cells.len()) {
                    focused_at = Some((i, k));
                }
            },
        );
        let focused = focused_at.map(|(i, k)| &self.rows[i].cells[k].item);
        let rested = focused.is_some() && ui.rested();
        self.rest.update(cx, focused, rested);
        out
    }
}

/// The Collections tab's filter by category: every one, or one group's (by its id).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CategoryChoice {
    #[default]
    All,
    Is(Option<i64>),
}

impl CategoryChoice {
    fn of(group: &CollectionGroup) -> CategoryChoice {
        CategoryChoice::Is(group.id)
    }
}

/// A group of the Collections tab as it shows: its heading and its collections, by their place in
/// the list.
struct ShownGroup {
    key: u64,
    title: String,
    cells: Vec<usize>,
    state: RowState,
}

/// The Collections tab (the web's `CollectionsTab`): a Category chip with the count, then
/// the library's collections by category in the categories' order: a headed row for
/// each, or one grid without a heading when a single group shows. Skeletons while they come; its
/// messages where the Library tab's are.
struct CollectionsTab {
    list: Resource<CollectionList>,
    /// The server's categories; a server without them (or one that failed) groups every
    /// collection under Other, which shows as one grid.
    categories: Resource<CollectionCategories>,
    cells: Vec<CollectionCell>,
    category: CategoryChoice,
    /// The categories with collections, for the Category panel.
    used: Vec<(CategoryChoice, String)>,
    groups: Vec<ShownGroup>,
    /// The groups need working out again (the list, the categories or a filter changed).
    regroup: bool,
    grid: GridState,
    column: ColumnState,
    panel_open: bool,
    /// Focus goes to the collections on the next frame: the chip that opened the panel is gone.
    focus_collections: bool,
    /// The collections showed as rows last frame.
    rows_shown: bool,
    panel_list: ListState,
}

/// The rows' top on the Collections tab: under the chips, its header where the grid's wells are.
const COLLECTION_ROWS_Y: f32 = GRID_TOP + theme::GRID_CONTENT_TOP;

impl CollectionsTab {
    fn new(library: i64) -> CollectionsTab {
        CollectionsTab {
            list: Resource::new(Some(snapshot_keys::collections(library)), move |api| api.library_collections(library)),
            categories: Resource::new(Some(snapshot_keys::COLLECTION_CATEGORIES.to_string()), |api| {
                api.collection_categories()
            }),
            cells: Vec::new(),
            category: CategoryChoice::All,
            used: Vec::new(),
            groups: Vec::new(),
            regroup: true,
            grid: GridState::default(),
            column: ColumnState::default(),
            panel_open: false,
            focus_collections: false,
            rows_shown: false,
            panel_list: ListState::default(),
        }
    }

    fn close_panel(&mut self) -> bool {
        std::mem::take(&mut self.panel_open)
    }

    /// The Category chip shows when there are categories to choose between, or one is chosen.
    fn has_chip(&self) -> bool {
        self.used.len() > 1 || self.category != CategoryChoice::All
    }

    fn invalidate(&mut self) {
        self.list.invalidate();
        self.categories.invalidate();
    }

    fn revalidate(&mut self, now: f64) {
        self.list.revalidate(now);
        self.categories.revalidate(now);
    }

    fn set_category(&mut self, category: CategoryChoice) {
        if category != self.category {
            self.category = category;
            self.regroup = true;
            self.grid = GridState::default();
            self.column = ColumnState::default();
        }
    }

    /// Works the groups out from the list, the categories and the filter, keeping each row's
    /// place.
    fn work_out_groups(&mut self) {
        self.regroup = false;
        let categories = self.categories.value().map_or(&[][..], |c| c.categories.as_slice());
        let all: Vec<&CollectionSummary> = self.cells.iter().map(|c| &c.collection).collect();
        self.used = group_by_category(all.iter().copied(), categories)
            .iter()
            .map(|g| (CategoryChoice::of(g), g.title.to_string()))
            .collect();
        // A category emptied or deleted since it was chosen filters nothing.
        if !self.used.iter().any(|(c, _)| *c == self.category) {
            self.category = CategoryChoice::All;
        }
        let mut states: std::collections::HashMap<u64, RowState> =
            self.groups.drain(..).map(|g| (g.key, g.state)).collect();
        let index = |c: &CollectionSummary| self.cells.iter().position(|x| x.collection.id == c.id).unwrap_or(0);
        self.groups = group_by_category(all.iter().copied(), categories)
            .into_iter()
            .filter(|g| self.category == CategoryChoice::All || CategoryChoice::of(g) == self.category)
            .map(|g| {
                // The untitled group of a server without categories: past every category's id.
                let key = g.id.map_or(u64::MAX, |id| id as u64);
                ShownGroup {
                    key,
                    title: g.title.to_string(),
                    cells: g.collections.iter().map(|c| index(c)).collect(),
                    state: states.remove(&key).unwrap_or_default(),
                }
            })
            .collect();
    }

    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx, library: &Library, initial: bool, tab_id: Id) -> Option<Route> {
        if self.list.update(cx) {
            let px = ui.image_px(TileKind::LibraryGrid.size().w);
            let list = self.list.value().map_or(&[][..], |c| c.collections.as_slice());
            self.cells =
                list.iter().map(|c| CollectionCell::new(cx, c.clone(), Some(library.category()), px)).collect();
            self.regroup = true;
        }
        if self.categories.update(cx) {
            self.regroup = true;
        }
        // The categories wait for their answer (saved or fresh), unless they can't be had.
        let categories_known = self.categories.value().is_some() || self.categories.error().is_some();
        if self.regroup && categories_known {
            self.work_out_groups();
        }
        if let Load::Failed { error, stale: None } = self.list.state() {
            let title = failed_title(error, t!("library.messages.collectionsFailed"));
            let problem = error.problem();
            let r = column_message(ui, ui.id("state"), STATE_TOP, title, &problem, Some(t!("library.retry")));
            if r.is_some_and(|r| r.activated) {
                self.invalidate();
            }
            return None;
        }
        let known = self.list.value().is_some() && categories_known;
        if known && self.cells.is_empty() {
            let body = if library.category() == LibraryCategory::Shows {
                t!("library.messages.collectionsEmptyShows")
            } else {
                t!("library.messages.collectionsEmptyMovies")
            };
            let title = t!("library.messages.collectionsEmptyTitle");
            column_message(ui, ui.id("state"), STATE_TOP, title, body, None);
            if initial {
                ui.initial_focus(tab_id);
            }
            return None;
        }
        if std::mem::take(&mut self.focus_collections) {
            ui.request_focus(ui.id("collections-grid").with(0u64));
        }
        let count: usize = self.groups.iter().map(|g| g.cells.len()).sum();
        let rows = known && self.groups.len() > 1;
        // Focus on a placeholder, or in a grid the server's changes turned into rows, has no tile
        // there to stay on: it goes to the first row's first collection rather than the nearest.
        let refocus = rows && !self.rows_shown && ui.focused_in(ui.id("collections-grid")).is_some();
        self.rows_shown = rows;
        let open = if rows { self.rows(ui, initial, refocus) } else { self.grid(ui, known, initial) };
        if known {
            self.chips(ui, count);
        }
        open.or(self.panels(ui))
    }

    /// One group: a grid without a heading (skeletons while the list comes).
    fn grid(&mut self, ui: &mut Ui, known: bool, initial: bool) -> Option<Route> {
        let grid_id = ui.id("collections-grid");
        if initial {
            ui.initial_focus(grid_id.with(0u64));
        }
        let cells = &self.cells;
        let shown = self.groups.first().map_or(&[][..], |g| g.cells.as_slice());
        let len = if known { shown.len() } else { UNKNOWN_CELLS };
        // A held Up stays in the grid; the chips take a press of its own.
        let r = PosterGrid::new(TileKind::LibraryGrid, GRID_TOP).long_press(false).held_stop(Dirs::UP).show(
            ui,
            grid_id,
            &mut self.grid,
            len,
            |ui, slot| match shown.get(slot.index).and_then(|i| cells.get(*i)) {
                Some(c) => collection_tile(c, TileKind::LibraryGrid).paint(ui, slot),
                None => Tile::skeleton(TileKind::LibraryGrid).paint(ui, slot),
            },
        );
        let at = r.activated.and_then(|i| shown.get(i)).and_then(|i| cells.get(*i));
        at.map(|c| Route::Collection { id: c.collection.id })
    }

    /// Several groups: a headed row of each, the focused one's header under the chips; `refocus`
    /// moves focus to the first collection.
    fn rows(&mut self, ui: &mut Ui, initial: bool, refocus: bool) -> Option<Route> {
        let height = TileKind::Poster.row_height(true);
        let sections: Vec<Section> =
            self.groups.iter().map(|g| Section::new(g.key, height, Some(COLLECTION_ROWS_Y))).collect();
        let column_id = ui.id("collections-grid");
        let g = &self.groups[0];
        let first = column_id.with(g.key).with("row").with(self.cells[g.cells[0]].collection.id as u64);
        if initial {
            ui.initial_focus(first);
        }
        if refocus {
            ui.request_focus(first);
        }
        let mut open = None;
        let cells = &self.cells;
        let groups = &mut self.groups;
        let clip = Some(COLLECTION_ROWS_Y - theme::ROWS_CLIP_ABOVE);
        // A held Up stays in the rows, as in the grid; the chips take a press of its own.
        RowColumn::new(COLLECTION_ROWS_Y).clip_above(clip).held_stop(Dirs::UP).show(
            ui,
            column_id,
            &mut self.column,
            &sections,
            |ui, i, top| {
                let group = &mut groups[i];
                let header = group.title.as_str();
                let shown = &group.cells;
                let r = Row::new(TileKind::Poster, top).header(header).long_press(false).show(
                    ui,
                    ui.id("row"),
                    &mut group.state,
                    shown.len(),
                    |k| cells[shown[k]].collection.id as u64,
                    |ui, slot| collection_tile(&cells[shown[slot.index]], TileKind::Poster).paint(ui, slot),
                );
                if let Some(k) = r.activated {
                    open = Some(Route::Collection { id: cells[shown[k]].collection.id });
                }
            },
        );
        open
    }

    /// Category (when there are categories to choose between, or one is chosen), then the count.
    fn chips(&mut self, ui: &mut Ui, count: usize) {
        let mut x = theme::GUTTER;
        if self.has_chip() {
            let label = match self.category {
                CategoryChoice::All => t!("library.collections.category"),
                chosen => self.used.iter().find(|(c, _)| *c == chosen).map_or("", |(_, t)| t.as_str()),
            };
            let button = Button::chip(label)
                .icon(Icon::Layers)
                .selected(self.category != CategoryChoice::All)
                .max_label_width(CHIP_LABEL_MAX);
            let chips_id = ui.id("collection-chips");
            let mut acted = false;
            ui.group(chips_id, Group::row().edge(Dir::Left, Edge::Out).edge(Dir::Right, Edge::Stop), |ui| {
                acted = button.show(ui, chips_id.with("category"), Point::new(x, CHIPS_Y)).activated;
            });
            x += button.size(ui).w + COUNT_GAP;
            if acted {
                self.panel_open = true;
                self.panel_list = ListState::at(self.initial_line());
            }
        }
        let text = collections_label(count);
        let room = theme::CANVAS_W - theme::SAFE_X - x;
        if ui.measure(&text, &theme::CAPTION, &TextOpts::line(f32::MAX)).w <= room {
            let y = CHIPS_Y + (theme::BUTTON_HEIGHT - theme::CAPTION.line_height) / 2.0;
            ui.text(Point::new(x, y), &text, &theme::CAPTION, &TextOpts::line(room), theme::muted());
        }
    }

    /// The line in force: All categories, then the categories.
    fn initial_line(&self) -> usize {
        self.used.iter().position(|(c, _)| *c == self.category).map_or(0, |i| i + 1)
    }

    /// Draws the Category panel (or the panel sliding out); a choice closes it.
    fn panels(&mut self, ui: &mut Ui) -> Option<Route> {
        let open = self.panel_open;
        let initial = self.initial_line();
        let list_id = ui.id("collections-panel-list");
        let (category, used, state) = (self.category, &self.used, &mut self.panel_list);
        let mut chosen = None;
        SidePanel::new().back_closes(false).show(ui, ui.id("collections-panel"), open, |ui, area| {
            let all = ListRow::new(t!("library.collections.allCategories"));
            let mut lines = vec![Line::Row(all.checked(category == CategoryChoice::All))];
            for (c, title) in used {
                lines.push(Line::Row(ListRow::new(title).checked(*c == category)));
            }
            let title = t!("library.collections.category");
            chosen = titled_panel_lines(ui, list_id, area, state, title, &lines, Some(initial));
        });
        let chosen = chosen.filter(|_| open)?;
        let category = chosen.checked_sub(1).and_then(|i| self.used.get(i)).map_or(CategoryChoice::All, |u| u.0);
        self.set_category(category);
        self.panel_open = false;
        // All categories, when the server left only one: the chip goes, so focus goes to the
        // collections rather than back to it, once the panel no longer holds it.
        self.focus_collections = !self.has_chip();
        None
    }
}

/// A collection's tile: its title, its size and its picture, the size on the grid's well too. A
/// collection is no library's kind of title: its mark shows play.
fn collection_tile(c: &CollectionCell, kind: TileKind) -> Tile<'_> {
    let tile = Tile::new(kind, &c.collection.title).subtitle(&c.subtitle).art(&c.art).mark(Some(MarkGlyph::DEFAULT));
    if kind == TileKind::LibraryGrid { tile.count(&c.count) } else { tile }
}

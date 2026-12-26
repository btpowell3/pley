//! Home (Android's `TvHome.kt` and `TvHomeParts.kt`; the TV app's `home.tsx`): the hero for the
//! first title of Continue Watching (its backdrop, title, metadata line, summary, Resume and the
//! round buttons) or, as Settings says, for featured titles that take turns ([`crate::banner`]),
//! the server's rows under it, and over the rows the info block of the tile focus
//! rests on while the backdrop crossfades to its art. It draws at once from what was saved (the
//! app's state reads the saved Home before any network) and follows the server's answer; until
//! there is something, it is blank for 300 ms and then a still skeleton.
//!
//! Focus: Resume first. Down goes to the first row, Up from it back to the hero, which comes back
//! on the button it last had. Back in the rows brings the hero back with focus on Resume and opens
//! the rail, whose Right lands on Resume again. The info block and the backdrop follow focus at
//! once: after a press, and where a held key lands, never through each tile the key passes. Once
//! focus has rested 400 ms on a tile, its details come (and the next two tiles'), and the server
//! is asked to read ahead what Play would play. A tile its actions took out of its row (Remove
//! from Continue Watching) leaves focus to its neighbor. With the banner off there is no hero: Home
//! opens on its rows, focus on the first tile, and Back goes to the rail.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use pley_base::{Color, Icon, ImageRequest, Point, Rect, Size, TextOpts, TextStyle};
use pley_core::http::sentence;
use pley_core::model::{Hub, ItemSummary, Library};
use pley_core::store::HomeBanner;
use pley_core::{ApiError, Promise};
use pley_i18n::t;
use pley_kit::{
    Backdrop, BackdropArt, BackdropScrim, BackdropState, BarItem, Button, ColumnState, InfoBlock, Message,
    MessageStyle, MetaLine, RoundButton, Row, RowColumn, RowState, Section, Tile, TileKind, TileSlot, backdrop_px,
    button_bar, prefetch_backdrops, skeleton_block,
};
use pley_shell::{AppCx, AppEvent, Chrome, ERROR_TOAST_SECONDS, PlayRequest, Route, Screen, TOAST_SECONDS};
use pley_ui::theme::{self, radius};
use pley_ui::{Id, Motion, Response, Ui};

use crate::ahead::{Ahead, Wish, answer_of};
use crate::banner::{self, Clock, FEATURED, FEATURED_HEIGHT, Press, TopRated, Turns, dashes_id, featured_of, label_of};
use crate::libraries::collect_orders;
use crate::model::{
    ArtKind, HomeInfo, HomeLook, Play, SKELETON_AFTER, TileText, art_paths, hero_of, home_info, look_of, marked,
    page_of, play_of, row_kind, see_all_of, stand_in, tile_text,
};

/// The hero's height: the first row's header comes 28 below it, at y 384 (`TvHome.kt`
/// `HeroHeight`), and its wide tiles show whole under it.
pub const HERO_HEIGHT: f32 = 356.0;
/// Where the hero's column starts.
const HERO_TOP: f32 = 52.0;
/// The hero's title sits at the bottom of a box this tall (two lines grow it upward).
const HERO_TITLE_BOX: f32 = 72.0;
/// The text column over backdrops: x 96 to 560.
const TEXT_COLUMN: f32 = 464.0;
/// The info block's title sits at the bottom of a box this tall.
const INFO_TITLE_BOX: f32 = 52.0;
/// The metadata line's height.
pub(crate) const META_LINE: f32 = 18.0;
/// The hero's section among the rows.
const HERO_SECTION: u64 = 0;
/// A row's See all tile, among its items' ids.
const SEE_ALL_KEY: u64 = u64::MAX;
/// Continue Watching titles whose details are asked for once Home shows, ahead of a press (it
/// also warms the server's keyframe index for them; `HomeViewModel.PREFETCHED`).
const WARM_CONTINUE_WATCHING: usize = 3;
/// Tiles after the one focus rests on whose details are asked for ahead.
const DETAILS_AHEAD: usize = 2;
/// Frames Back waits for Resume to take focus before the rail opens.
const RAIL_AFTER_FRAMES: u8 = 3;
/// The toast's widest, its padding included.
const TOAST_WIDTH: f32 = 420.0;

/// A tile of a row, worked out once when the rows change: what it says and the pictures it tries.
struct TileModel {
    item: ItemSummary,
    text: TileText,
    art: Vec<ImageRequest>,
    backdrop: BackdropArt,
}

/// A row of Home.
struct RowModel {
    /// Its section among the rows, from the server's key (`continue_watching`, `recently_added:1`).
    section: u64,
    title: String,
    kind: TileKind,
    continue_watching: bool,
    /// Its titles can be taken out of it: Continue Watching, and Continue Listening.
    removes: bool,
    see_all: Option<Route>,
    tiles: Vec<TileModel>,
}

impl RowModel {
    fn len(&self) -> usize {
        self.tiles.len() + usize::from(self.see_all.is_some())
    }

    fn key_of(&self, i: usize) -> u64 {
        self.tiles.get(i).map_or(SEE_ALL_KEY, |t| t.item.id as u64)
    }
}

/// A title the hero shows.
struct Hero {
    tile: TileModel,
    /// Why it is there ("NEW IN MOVIES"), for a featured one; none for Continue Watching's.
    label: Option<String>,
}

/// Home as drawn: the rows and the hero, rebuilt only when what they come from changes.
#[derive(Default)]
struct Model {
    /// The server's rows it was built from, without the marks: an answer that says the same
    /// changes nothing.
    hubs: Vec<Hub>,
    /// The music libraries it was built with (their rows' tiles are square).
    music: Vec<i64>,
    /// The libraries' names it was built with, which the banner's titles say.
    names: Vec<(i64, String)>,
    rows: Vec<RowModel>,
    sections: Vec<Section>,
    /// What the hero shows: the first of Continue Watching alone, or the titles featured, which
    /// take turns; empty with the banner off.
    heroes: Vec<Hero>,
    /// The heroes' items.
    hero_ids: Vec<i64>,
    /// Changes at every build.
    version: u64,
}

impl Model {
    /// Whether the hero's titles are the banner's, rather than Continue Watching's first.
    fn featured(&self) -> bool {
        self.heroes.first().is_some_and(|h| h.label.is_some())
    }

    /// What the page shows before focus is on a tile: the hero's title `at`, else the first tile.
    fn at_rest(&self, at: usize) -> Option<&TileModel> {
        self.heroes.get(at).map(|h| &h.tile).or_else(|| self.rows.first()?.tiles.first())
    }
}

/// What the model was built from: the answers by address and length (a new answer is a new
/// allocation while the old one lives), the marks set here, the server and the screen's scale.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Source {
    generation: u64,
    hubs: Option<(usize, usize)>,
    libraries: Option<(usize, usize)>,
    marks: u64,
    scale: u32,
    banner: HomeBanner,
    top_rated: u64,
}

/// A watched mark set on the hero, shown before the server's rows say so.
struct Mark {
    id: i64,
    watched: bool,
    /// On its way; `None` once the server took it (the mark goes with the next rows).
    request: Option<Promise<Result<(), ApiError>>>,
}

/// A title put on My List or taken off it in the banner, the answer on its way.
struct Listing {
    id: i64,
    on: bool,
    request: Promise<Result<(), ApiError>>,
}

/// A tile, by its row's section and its item.
type TileAt = (u64, i64);

/// The episode a show's Play plays, on its way: tied to the press, it is dropped when Home is left.
struct OnDeck {
    answer: Promise<Result<Option<ItemSummary>, ApiError>>,
    from_start: bool,
    /// When Play was pressed, for the time to the first picture.
    pressed: f64,
}

/// A tile whose actions opened: if they take it out of its row, focus goes to its stand-in.
struct Leaving {
    tile: TileAt,
    stand_in: Option<TileAt>,
}

/// Focus going back to the hero while the rows don't draw it: Back (Resume, then the rail) or the
/// pointer (the button it last had).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ToHero {
    Back,
    Pointer,
}

/// What a press asked for, carried out once the frame is drawn.
enum Intent {
    Open(Route),
    Actions { at: TileAt, removes: bool },
    Play { item: ItemSummary, from_start: bool },
    Watched { item: ItemSummary, watched: bool },
    MyList { id: i64, on: bool },
    Turn(i32),
}

/// What the hero or the info block says, worked out again only when its title, the rows or the
/// facts change.
#[derive(Default)]
struct InfoCache {
    key: Option<(i64, u64, u64)>,
    info: HomeInfo,
}

impl InfoCache {
    fn of(&mut self, item: &ItemSummary, ahead: &Ahead, model: u64) -> &HomeInfo {
        let key = (item.id, model, ahead.version());
        if self.key != Some(key) {
            self.info = home_info(item, ahead.get(item.id));
            self.key = Some(key);
        }
        &self.info
    }
}

/// Home's toast (`TvHomeToast`): at the foot of the page from the gutter, Surface3 with 6 dp
/// corners, its words in `Tv.Label` and Fg whatever they say; 3.5 s, a failure 6 s.
#[derive(Default)]
struct HomeToast {
    text: String,
    at: f64,
    failure: bool,
    live: bool,
}

impl HomeToast {
    fn show(&mut self, text: impl Into<String>, failure: bool, at: f64) {
        *self = HomeToast { text: text.into(), at, failure, live: true };
    }

    fn draw(&mut self, ui: &mut Ui) {
        if !self.live {
            return;
        }
        let age = ui.time() - self.at;
        let duration = if self.failure { ERROR_TOAST_SECONDS } else { TOAST_SECONDS };
        if age >= duration {
            self.live = false;
            return;
        }
        let fade = Motion::REVEAL.duration as f64;
        let alpha = if age < fade {
            Motion::REVEAL.progress(age)
        } else if age > duration - fade {
            ((duration - age) / fade) as f32
        } else {
            1.0
        };
        if age < fade || age > duration - fade {
            ui.request_repaint();
        } else {
            ui.repaint_after(duration - fade - age);
        }
        let layout = ui.layout(&self.text, &theme::LABEL, &TextOpts::wrap(TOAST_WIDTH - 40.0, 3));
        let size = Size::new(layout.size.w + 40.0, layout.size.h + 20.0);
        let at = Point::new(theme::GUTTER, theme::CANVAS_H - theme::SAFE_Y - size.h);
        ui.opacity(alpha.clamp(0.0, 1.0), |ui| {
            ui.fill(Rect::from_origin_size(at, size), theme::surface3(), radius::CONTROL);
            ui.draw_text(Point::new(at.x + 20.0, at.y + 10.0), layout, theme::fg());
        });
    }
}

/// Home.
pub struct HomeScreen {
    model: Model,
    source: Option<Source>,
    /// Compare the answers themselves at the next frame (the page was away while they changed).
    recheck: bool,
    column: ColumnState,
    rows: HashMap<u64, RowState>,
    backdrop: BackdropState,
    /// Focus is in the rows (the info block shows), not on the hero.
    in_rows: bool,
    /// The tile with focus at the last frame.
    focused: Option<TileAt>,
    /// The tile the info block and the backdrop are about: the focused one, but for those a held
    /// key passes.
    about: Option<TileAt>,
    /// The tile focus last rested on.
    rested: Option<TileAt>,
    leaving: Option<Leaving>,
    /// The hero's title was read ahead since focus came to its buttons.
    hero_read: bool,
    ahead: Ahead,
    hero_info: InfoCache,
    about_info: InfoCache,
    toast: HomeToast,
    opened: Option<f64>,
    warmed: bool,
    /// Focus goes back to the hero at the next frame.
    to_hero: Option<ToHero>,
    /// Frames left to wait for Resume to have focus before the rail opens.
    rail_after: u8,
    marks: Vec<Mark>,
    marks_version: u64,
    listings: Vec<Listing>,
    /// Whose turn it is among the banner's titles.
    turns: Turns,
    top_rated: TopRated,
    on_deck: Option<OnDeck>,
    /// The look focus was sent to the rail for (a look with nothing to focus).
    rail_for: Option<HomeLook>,
    look: HomeLook,
    last_pointer: Option<Point>,
}

impl Default for HomeScreen {
    fn default() -> HomeScreen {
        HomeScreen::new()
    }
}

impl HomeScreen {
    /// Home, before its first frame.
    pub fn new() -> HomeScreen {
        HomeScreen {
            model: Model::default(),
            source: None,
            recheck: false,
            column: ColumnState::default(),
            rows: HashMap::new(),
            backdrop: BackdropState::default(),
            in_rows: false,
            focused: None,
            about: None,
            rested: None,
            leaving: None,
            hero_read: false,
            ahead: Ahead::default(),
            hero_info: InfoCache::default(),
            about_info: InfoCache::default(),
            toast: HomeToast::default(),
            opened: None,
            warmed: false,
            to_hero: None,
            rail_after: 0,
            marks: Vec::new(),
            marks_version: 0,
            listings: Vec::new(),
            turns: Turns::default(),
            top_rated: TopRated::default(),
            on_deck: None,
            rail_for: None,
            look: HomeLook::Blank,
            last_pointer: None,
        }
    }

    /// What the page shows now.
    pub fn look(&self) -> HomeLook {
        self.look
    }

    /// Whether focus is in the rows (rather than on the hero).
    pub fn in_rows(&self) -> bool {
        self.in_rows
    }

    /// The focus id of the hero's Resume (or Play) button on the page `page` (the shell's group
    /// of the page).
    pub fn resume_id(page: Id) -> Id {
        hero_id(page).with("play")
    }

    /// The focus id of item `item`'s tile in the row of the server's key `row` on the page `page`.
    pub fn tile_id(page: Id, row: &str, item: i64) -> Id {
        tile_focus(page, (section_key(row), item))
    }

    /// Collects the screen's own answers: details, Play's next episode, marks, library orders.
    fn poll(&mut self, cx: &mut AppCx) {
        self.ahead.poll(cx);
        for l in &self.listings {
            // Details asked for before the press don't know of it.
            self.ahead.set_in_list(l.id, l.on);
        }
        collect_orders(cx);
        if let Some(deck) = self.on_deck.as_mut()
            && let Some(answer) = answer_of(&mut deck.answer)
        {
            let (from_start, pressed) = (deck.from_start, deck.pressed);
            self.on_deck = None;
            match answer {
                Ok(Some(next)) => {
                    cx.play(PlayRequest { from_start, pressed_at: pressed, ..PlayRequest::item(next.id) })
                }
                Ok(None) => self.toast.show(t!("home.nothingToPlay"), false, cx.now),
                Err(e) if e.cancelled() => {}
                Err(e) => self.toast.show(sentence(&e.to_string()), true, cx.now),
            }
        }
        let mut refused = false;
        let mut taken = false;
        let now = cx.now;
        for mark in &mut self.marks {
            let Some(p) = mark.request.as_mut() else { continue };
            let Some(answer) = answer_of(p) else { continue };
            mark.request = None;
            match answer {
                Ok(()) => taken = true,
                Err(e) => {
                    // Put back as the server has it.
                    mark.id = -1;
                    refused = true;
                    if !e.cancelled() {
                        self.toast.show(sentence(&e.to_string()), true, now);
                    }
                }
            }
        }
        if refused {
            self.marks.retain(|m| m.id >= 0);
            self.marks_version += 1;
        }
        let (ahead, toast) = (&mut self.ahead, &mut self.toast);
        self.listings.retain_mut(|l| {
            let Some(answer) = answer_of(&mut l.request) else { return true };
            match answer {
                Ok(()) => taken = true,
                Err(e) => {
                    ahead.set_in_list(l.id, !l.on);
                    if !e.cancelled() {
                        toast.show(sentence(&e.to_string()), true, now);
                    }
                }
            }
            false
        });
        if taken {
            // Home and every page listing the title ask again.
            cx.state.refresh();
        }
    }

    /// Rebuilds the rows when the answers they come from changed.
    fn sync(&mut self, ui: &Ui, cx: &mut AppCx) {
        let hubs = cx.state.home();
        let libraries = cx.state.libraries();
        let source = Source {
            generation: cx.state.generation(),
            hubs: hubs.map(|h| (h.as_ptr() as usize, h.len())),
            libraries: libraries.map(|l| (l.as_ptr() as usize, l.len())),
            marks: self.marks_version,
            scale: ui.scale().to_bits(),
            banner: cx.settings().home_banner,
            top_rated: self.top_rated.version(),
        };
        if self.source == Some(source) && !std::mem::take(&mut self.recheck) {
            return;
        }
        if self.source.is_none_or(|s| s.hubs != source.hubs || s.generation != source.generation) {
            // New rows from the server: the marks it took are in them, unless others are on their way,
            // asked for once the marks were taken.
            let before = self.marks.len();
            let latest = !cx.state.home_on_its_way();
            self.marks.retain(|m| m.request.is_some() || !latest);
            if self.marks.len() != before {
                self.marks_version += 1;
            }
        }
        let source = Source { marks: self.marks_version, ..source };
        let hubs = cx.state.home().unwrap_or(&[]);
        let libraries = cx.state.libraries().unwrap_or(&[]);
        let music = music_ids(libraries);
        let named = |names: &[(i64, String)]| {
            names.len() == libraries.len() && names.iter().zip(libraries).all(|(n, l)| n.0 == l.id && n.1 == l.name)
        };
        // An answer that says what the rows say already (asked again on the way back, a
        // revalidation) leaves them as they are.
        let same =
            self.source.is_some_and(|s| Source { hubs: source.hubs, libraries: source.libraries, ..s } == source)
                && self.model.hubs.as_slice() == hubs
                && self.model.music == music
                && named(&self.model.names);
        self.source = Some(source);
        if !same {
            self.model = build(hubs, libraries, self.top_rated.items(), &self.marks, ui, cx, self.model.version + 1);
            self.turns.settle(&self.model.hero_ids);
        }
    }

    fn rows_ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        let page = ui.scope_id();
        let column_id = rows_id(page);
        let hero_id = hero_id(page);
        let resume_id = hero_id.with("play");
        let Some(at_rest) = self.model.at_rest(self.turns.at()) else { return };
        let banner = !self.model.heroes.is_empty();
        let featured = self.model.featured();

        // Where focus is, as the last frame left it (on the rail it is neither). Without a hero
        // the page is in its rows from the start.
        let on_dashes = ui.is_focused(dashes_id(hero_id));
        let in_hero = ui.focused_in(hero_id).is_some() || on_dashes;
        if in_hero {
            self.in_rows = false;
        } else if !banner || ui.focused_in(column_id).is_some() {
            self.in_rows = true;
        }
        ui.initial_focus(match self.model.rows.first() {
            Some(row) if !banner => tile_focus(page, (row.section, at_rest.item.id)),
            _ => resume_id,
        });
        if self.rail_after > 0 {
            if ui.is_focused(resume_id) {
                // Back from the rows, step two: the hero shows with Resume focused; the rail opens,
                // and its Right comes back to Resume.
                self.rail_after = 0;
                cx.to_rail();
            } else {
                self.rail_after -= 1;
            }
        }
        self.settle_leaving(ui, page);
        // The pointer moving is as a key pressed: the banner's title doesn't go from under it.
        let pointer = ui.pointer();
        let pointer_moved = pointer.is_some() && pointer != self.last_pointer;
        self.last_pointer = pointer;
        if featured {
            self.take_turns(ui, cx, pointer_moved, on_dashes, resume_id);
        }

        // The tile focus is on: the info block and the backdrop follow it at once, with what its row
        // says of it. What costs a request, its details and what it would play, waits until focus
        // rests.
        if !self.in_rows {
            self.about = None;
        } else if !ui.passing()
            && let Some(at) = self.focused.filter(|at| ui.is_focused(tile_focus(page, *at)))
        {
            self.about = Some(at);
        }
        let rested_now = ui.rested();
        if self.in_rows && rested_now && self.focused != self.rested {
            self.rested = self.focused;
            self.on_rest(cx);
        }
        if !in_hero {
            self.hero_read = false;
        } else if rested_now
            && !std::mem::replace(&mut self.hero_read, true)
            && let Some(hero) = self.model.heroes.get(self.turns.at())
        {
            // Focus rests on the hero's buttons: the server gets its title ready to play. Not each
            // one the banner turns to by itself.
            self.ahead.read_ahead(&hero.tile.item, cx);
        }

        let hero = self.model.heroes.get(self.turns.at());
        let Some(at_rest) = self.model.at_rest(self.turns.at()) else { return };
        let hero_info = self.hero_info.of(&at_rest.item, &self.ahead, self.model.version);
        let about = if self.in_rows { self.about.and_then(|at| tile_at(&self.model.rows, at)) } else { None };
        let shown = about.map_or(at_rest, |(row, i)| &row.tiles[i]);
        let scrim = if self.in_rows { BackdropScrim::Rows } else { BackdropScrim::Hero };
        Backdrop::new(scrim).at_once(about.is_some() || (featured && in_hero)).show(
            ui,
            page.with("backdrop"),
            &mut self.backdrop,
            Some(&shown.backdrop),
        );
        if featured && !self.in_rows && !cx.covered {
            // The titles beside the one on: their backdrops are decoded before their turn.
            let n = self.model.heroes.len();
            let art = |i: usize| self.model.heroes[i % n].tile.backdrop.art.as_slice();
            let before = if on_dashes { art(self.turns.at() + n - 1) } else { &[] };
            prefetch_backdrops(ui, &[art(self.turns.at() + 1), before]);
        }
        if self.in_rows
            && !ui.passing()
            && let Some((row, i)) = self.focused.and_then(|at| tile_at(&self.model.rows, at))
        {
            // The focused tile's backdrop and its neighbors' load now: focus may rest on any of
            // them next.
            let art = |i: usize| row.tiles.get(i).map_or(&[][..], |t| t.backdrop.art.as_slice());
            prefetch_backdrops(ui, &[art(i), art(i + 1), i.checked_sub(1).map_or(&[][..], art)]);
        }
        let info = match about {
            Some(_) => self.about_info.of(&shown.item, &self.ahead, self.model.version),
            None => hero_info,
        };
        InfoBlock::show(ui, page.with("info"), self.in_rows, |ui| draw_info(ui, info));

        // The pointer moving up into the hero's place, hidden while focus is in the rows, brings it
        // back on the button it last had.
        if self.in_rows && banner {
            let line = theme::FOCUSED_ROW_HEADER_Y - theme::ROWS_CLIP_ABOVE;
            let left = theme::rail().collapsed;
            let zone = Rect::new(left, 0.0, theme::CANVAS_W - left, line);
            if ui.clickable(page.with("hero-zone"), zone).hovered && pointer_moved {
                // The rows draw the hero's buttons while the first row has focus; further down,
                // they are brought back as Back does.
                if self.column.section <= 1 {
                    ui.request_focus(hero_id);
                } else {
                    self.to_hero = Some(ToHero::Pointer);
                }
            }
        }

        if let Some(to) = self.to_hero.take()
            && let Some(hero) = hero
        {
            // Back from the rows, step one: the page goes to its top with the hero (far down, at
            // once). This pass registers the hero's buttons alone, unseen, so they take focus:
            // drawn, the rows would put the page back where focus was.
            self.column.section = 0;
            self.column.shift = 0.0;
            self.in_rows = false;
            let turns = &mut self.turns;
            ui.clip(Rect::ZERO, |ui| show_hero(ui, hero, hero_info, turns, 0.0, 0.0, hero_id, &mut Vec::new()));
            match to {
                ToHero::Back => {
                    self.rail_after = RAIL_AFTER_FRAMES;
                    ui.request_focus(resume_id);
                }
                ToHero::Pointer => ui.request_focus(hero_id),
            }
            ui.request_repaint();
            return;
        }

        let fade = ui.animate(hero_id.with("fade"), if self.in_rows { 0.0 } else { 1.0 }, Motion::REVEAL);
        let mut intents = Vec::new();
        let mut focused = None;
        let model = &self.model;
        let row_states = &mut self.rows;
        let turns = &mut self.turns;
        // Without a hero the first row is where a focused one goes, under the info block.
        let top = if banner { 0.0 } else { theme::FOCUSED_ROW_HEADER_Y };
        RowColumn::new(top).show(ui, column_id, &mut self.column, &model.sections, |ui, i, top| {
            if let Some(hero) = hero
                && i == 0
            {
                show_hero(ui, hero, hero_info, turns, fade, top, hero_id, &mut intents);
                return;
            }
            let Some(row) = model.rows.get(i - usize::from(banner)) else { return };
            let state = row_states.entry(row.section).or_default();
            let r = Row::new(row.kind, top).header(&row.title).show(
                ui,
                ui.id("row"),
                state,
                row.len(),
                |i| row.key_of(i),
                |ui, slot| paint_tile(ui, row, slot),
            );
            // See all names no title: the info block stays on the tile before it.
            if let Some(t) = r.focused.and_then(|f| row.tiles.get(f)) {
                focused = Some((row.section, t.item.id));
            }
            if let Some(a) = r.activated {
                if let Some(t) = row.tiles.get(a) {
                    intents.push(Intent::Open(page_of(&t.item)));
                } else if let Some(route) = &row.see_all {
                    intents.push(Intent::Open(route.clone()));
                }
            }
            if let Some(t) = r.actions.and_then(|a| row.tiles.get(a)) {
                let at = (row.section, t.item.id);
                intents.push(Intent::Actions { at, removes: row.removes });
            }
        });
        if focused.is_some() {
            if focused != self.focused {
                // The info block and the backdrop follow in the next frame.
                ui.request_repaint();
            }
            self.focused = focused;
        }

        if !self.warmed {
            self.warmed = true;
            for row in self.model.rows.iter().filter(|r| r.continue_watching) {
                for t in row.tiles.iter().take(WARM_CONTINUE_WATCHING) {
                    self.ahead.want(t.item.id, Wish::Ahead, cx);
                }
            }
        }
        if let Some(by) = intents.iter().find_map(|i| if let Intent::Turn(by) = i { Some(*by) } else { None }) {
            self.turns.turn(by, &self.model.hero_ids, cx.now);
            self.hero_read = false;
            if let Some(hero) = self.model.heroes.get(self.turns.at()) {
                ui.announce(hero.tile.text.title.clone());
            }
            ui.request_repaint();
        }
        self.carry_out(intents, cx);
    }

    /// The banner's clock: the next title after 9 s without a key, while the hero is what the
    /// person looks at.
    fn take_turns(&mut self, ui: &mut Ui, cx: &AppCx, pointer_moved: bool, on_dashes: bool, resume: Id) {
        let titles = &self.model.hero_ids;
        if titles.len() < 2 {
            // The dashes went with the last title but one: focus that was on them goes to Play.
            if on_dashes {
                ui.request_focus(resume);
            }
            return;
        }
        let clock = if self.in_rows || ui.reduced_motion() {
            Clock::Stopped
        } else if cx.covered {
            Clock::Waits
        } else if pointer_moved || !ui.keys().is_empty() || !ui.rested() {
            Clock::Restarts
        } else {
            Clock::Runs
        };
        let turned = self.turns.tick(titles, clock, ui);
        // Its buttons may not be the last one's (From start): focus starts again on Play. On the
        // dashes, it stays.
        if turned && ui.focused_in(hero_id(ui.scope_id())).is_some() {
            ui.request_focus(resume);
        }
    }

    /// Focus came to rest on a tile: its details and the next two's, and the server's read-ahead.
    fn on_rest(&mut self, cx: &mut AppCx) {
        let Some((row, i)) = self.rested.and_then(|at| tile_at(&self.model.rows, at)) else { return };
        let item = &row.tiles[i].item;
        self.ahead.read_ahead(item, cx);
        self.ahead.want(item.id, Wish::Rested, cx);
        for t in row.tiles.iter().skip(i + 1).take(DETAILS_AHEAD) {
            self.ahead.want(t.item.id, Wish::Ahead, cx);
        }
    }

    /// A tile whose actions opened: once it is out of its row, its stand-in takes focus; once focus
    /// is elsewhere, nothing more to do.
    fn settle_leaving(&mut self, ui: &mut Ui, page: Id) {
        let Some(leaving) = &self.leaving else { return };
        if tile_at(&self.model.rows, leaving.tile).is_none() {
            match leaving.stand_in.filter(|s| tile_at(&self.model.rows, *s).is_some()) {
                Some(at) => ui.request_focus(tile_focus(page, at)),
                None if self.model.heroes.is_empty() => ui.request_focus(rows_id(page)),
                None => ui.request_focus(hero_id(page)),
            }
            self.leaving = None;
        } else if self.focused != Some(leaving.tile) {
            self.leaving = None;
        }
    }

    fn carry_out(&mut self, intents: Vec<Intent>, cx: &mut AppCx) {
        for intent in intents {
            match intent {
                Intent::Open(route) => {
                    // The person moved on: an episode Play is still waiting for won't start.
                    self.on_deck = None;
                    cx.push(route);
                }
                Intent::Actions { at, removes } => {
                    let ids: Vec<(u64, Vec<i64>)> = self
                        .model
                        .rows
                        .iter()
                        .map(|r| (r.section, r.tiles.iter().map(|t| t.item.id).collect()))
                        .collect();
                    self.on_deck = None;
                    cx.tile_actions(at.1, removes);
                    self.leaving = Some(Leaving { tile: at, stand_in: stand_in(&ids, at.0, at.1) });
                }
                Intent::Play { item, from_start } => match play_of(&item, from_start) {
                    Play::Now(request) => cx.play(request),
                    Play::OnDeck(id) => {
                        if self.on_deck.is_none() {
                            let answer = cx.spawn(move |api| api.on_deck(id));
                            self.on_deck = Some(OnDeck { answer, from_start, pressed: cx.now });
                        }
                    }
                    Play::Open(route) => cx.push(route),
                },
                Intent::Watched { item, watched } => {
                    let id = item.id;
                    self.marks.retain(|m| m.id != id);
                    let request = cx.spawn(move |api| api.set_watched(id, watched));
                    self.marks.push(Mark { id, watched, request: Some(request) });
                    self.marks_version += 1;
                }
                Intent::MyList { id, on } => {
                    self.ahead.set_in_list(id, on);
                    self.listings.retain(|l| l.id != id);
                    let request = cx.spawn(move |api| api.set_in_my_list(id, on));
                    self.listings.push(Listing { id, on, request });
                }
                // Carried out where it is drawn.
                Intent::Turn(_) => {}
            }
        }
    }

    /// Home's notices: what it can't show, with Retry when asking again may help.
    fn notice(&mut self, ui: &mut Ui, cx: &mut AppCx, look: HomeLook) {
        let (title, body, retry) = match look {
            HomeLook::Failed => {
                let error = cx.state.home_error();
                let title = match error {
                    Some(e) if e.unreachable() => t!("home.states.offline"),
                    _ => t!("home.states.failed"),
                };
                (title, error.map(ApiError::problem).unwrap_or_default(), true)
            }
            HomeLook::NoLibraries => (t!("home.states.noLibraries"), t!("home.states.noLibrariesBody").into(), false),
            HomeLook::Scanning => (t!("home.states.scanning"), t!("home.states.scanningBody").into(), false),
            _ => (t!("home.states.empty"), t!("home.states.emptyBody").into(), false),
        };
        let mut message = Message::new(MessageStyle::Page, title).body(&body);
        if retry {
            message = message.action(t!("home.states.retry"), Icon::RefreshCw);
        }
        let r = message.show(ui, ui.id("message"));
        if r.action.is_some_and(|a| a.activated) {
            cx.state.load_home();
            cx.state.load_account();
        }
    }
}

/// The hero's group of buttons on the page `page`.
fn hero_id(page: Id) -> Id {
    page.with("hero")
}

/// The rows' column on the page `page`.
fn rows_id(page: Id) -> Id {
    page.with("rows")
}

/// The focus id of the tile `at` on the page `page`.
fn tile_focus(page: Id, at: TileAt) -> Id {
    rows_id(page).with(at.0).with("row").with(at.1 as u64)
}

/// The tile `at` in `rows` as they are now: its row and its place in it.
fn tile_at(rows: &[RowModel], at: TileAt) -> Option<(&RowModel, usize)> {
    let row = rows.iter().find(|r| r.section == at.0)?;
    let i = row.tiles.iter().position(|t| t.item.id == at.1)?;
    Some((row, i))
}

/// A stable key for a row's section, never the hero's.
fn section_key(key: &str) -> u64 {
    let mut h = DefaultHasher::new();
    key.hash(&mut h);
    h.finish().max(HERO_SECTION + 1)
}

/// The music libraries' ids.
fn music_ids(libraries: &[Library]) -> Vec<i64> {
    libraries.iter().filter(|l| l.kind.audio()).map(|l| l.id).collect()
}

/// Works out the rows and the hero from the server's rows and, for the banner, the `libraries`'
/// `top_rated` titles, with the marks set here applied.
fn build(
    hubs: &[Hub],
    libraries: &[Library],
    top_rated: &[ItemSummary],
    marks: &[Mark],
    ui: &Ui,
    cx: &AppCx,
    version: u64,
) -> Model {
    let music = music_ids(libraries);
    let item_of = |item: &ItemSummary| match marks.iter().find(|m| m.id == item.id) {
        Some(m) => marked(item, m.watched),
        None => item.clone(),
    };
    let backdrop_px = backdrop_px(ui);
    let pictures = |item: &ItemSummary, kind: ArtKind, px: u32| -> Vec<ImageRequest> {
        art_paths(item, kind).iter().filter_map(|p| cx.image(p, px)).collect()
    };
    let tile = |item: ItemSummary, kind: TileKind| {
        let backdrop = pictures(&item, ArtKind::Backdrop, backdrop_px);
        TileModel {
            text: tile_text(&item, kind),
            art: pictures(&item, ArtKind::of_tile(kind), ui.image_px(kind.size().w)),
            backdrop: BackdropArt::new(item.id as u64, backdrop, item.title.clone()),
            item,
        }
    };
    let rows: Vec<RowModel> = hubs
        .iter()
        .filter(|h| !h.items.is_empty())
        .map(|hub| {
            let kind = row_kind(hub, &music);
            RowModel {
                section: section_key(&hub.key),
                title: hub.title.clone(),
                kind,
                continue_watching: hub.continue_watching(),
                removes: hub.continue_watching() || hub.continue_listening(),
                see_all: see_all_of(hub),
                tiles: hub.items.iter().map(|i| tile(item_of(i), kind)).collect(),
            }
        })
        .collect();
    let banner = cx.settings().home_banner;
    let hero = |item: &ItemSummary, label| Hero { tile: tile(item_of(item), TileKind::Landscape), label };
    let mut heroes: Vec<Hero> = Vec::new();
    if banner == HomeBanner::Featured {
        let picks = featured_of(hubs, top_rated, today(), FEATURED);
        heroes.extend(picks.iter().map(|p| hero(p.item, Some(label_of(p, libraries)))));
    }
    // With nothing to feature, the banner shows what is watched next.
    if banner != HomeBanner::Off && heroes.is_empty() {
        heroes.extend(hero_of(hubs).map(|item| hero(item, None)));
    }
    let mut sections = Vec::with_capacity(rows.len() + 1);
    if let Some(hero) = heroes.first() {
        let height = if hero.label.is_some() { FEATURED_HEIGHT } else { HERO_HEIGHT };
        sections.push(Section::hero(HERO_SECTION, height));
    }
    sections.extend(rows.iter().map(|r| Section::row(r.section, r.kind.row_height(true))));
    let hero_ids = heroes.iter().map(|h| h.tile.item.id).collect();
    let names = libraries.iter().map(|l| (l.id, l.name.clone())).collect();
    Model { hubs: hubs.to_vec(), music, names, rows, sections, heroes, hero_ids, version }
}

/// The TV's day, in days since 1970.
fn today() -> i64 {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
    (now + pley_live::utc_offset(now)).div_euclid(86_400)
}

/// Draws a tile of `row` in its slot (or asks for its picture ahead).
fn paint_tile(ui: &mut Ui, row: &RowModel, slot: &TileSlot) {
    match row.tiles.get(slot.index) {
        Some(t) => Tile::new(row.kind, &t.text.title)
            .subtitle(&t.text.subtitle)
            .art(&t.art)
            .mark(Some(t.item.kind.mark_glyph()))
            .progress(t.text.progress)
            .unwatched(t.text.unwatched)
            .watched(t.text.watched)
            .paint(ui, slot),
        None => Tile::see_all(row.kind, t!("home.seeAll")).paint(ui, slot),
    }
}

/// The metadata line of `info` (`TvMetaLine`): the lead, the year, the content rating, the
/// runtime, the rating after its star and the quality badges.
pub(crate) fn meta_line<'a>(info: &'a HomeInfo, lead: &'a str) -> MetaLine<'a> {
    MetaLine::new()
        .lead(lead)
        .text(&info.year)
        .content_rating(&info.content_rating)
        .text(&info.runtime)
        .stars(&info.rating)
        .quality(&info.badges)
}

/// The info block over the rows (`TvInfoBlock`): from y 28, the title at the bottom of a 52 dp box,
/// the metadata line 10 below (an episode's number first), two lines of summary 8 below.
fn draw_info(ui: &mut Ui, info: &HomeInfo) {
    let r = InfoBlock::RECT;
    let title = ui.layout(&info.title, &theme::PAGE_TITLE, &TextOpts::line(r.w));
    let h = title.size.h;
    ui.draw_text(Point::new(r.x, r.y + INFO_TITLE_BOX - h), title, theme::fg());
    let mut y = r.y + INFO_TITLE_BOX + 10.0;
    let line = meta_line(info, &info.context);
    if !line.is_empty() {
        line.show(ui, Point::new(r.x, y), r.w);
        y += META_LINE + 8.0;
    }
    if !info.summary.is_empty() {
        ui.text(Point::new(r.x, y), &info.summary, &theme::BODY, &TextOpts::wrap(r.w, 2), theme::summary());
    }
}

/// Draws `hero` with its top at `top`, as the banner's or as Continue Watching's.
#[allow(clippy::too_many_arguments)]
fn show_hero(
    ui: &mut Ui,
    hero: &Hero,
    info: &HomeInfo,
    turns: &mut Turns,
    fade: f32,
    top: f32,
    id: Id,
    out: &mut Vec<Intent>,
) {
    let Some(label) = &hero.label else { return draw_hero(ui, &hero.tile, info, fade, top, id, out) };
    let item = &hero.tile.item;
    let banner::Asked { press, turn } = turns.show(ui, label, info, fade, top, id);
    out.extend(press.map(|press| match press {
        Press::Play => Intent::Play { item: item.clone(), from_start: false },
        Press::FromStart => Intent::Play { item: item.clone(), from_start: true },
        Press::Info => Intent::Open(page_of(item)),
        Press::MyList => Intent::MyList { id: item.id, on: !info.in_list },
    }));
    out.extend(turn.map(Intent::Turn));
}

/// Draws the hero with its top at `top` (`TvHomeHero`): at x 96 from 52 down, the title at the
/// bottom of a 72 dp box (an episode's show's), the episode's "S2 · E5 · …" 10 below, the
/// metadata line 8 below, the time left 10 below while in progress, three lines of summary 10
/// below, then 20 below Resume (or Play) and the round buttons From start, Info and Watched. A
/// missing piece closes its gap. `fade` is how far it shows: at 0 only its buttons are there, for
/// focus to come back to.
fn draw_hero(ui: &mut Ui, hero: &TileModel, info: &HomeInfo, fade: f32, top: f32, id: Id, out: &mut Vec<Intent>) {
    let item = &hero.item;
    let x = theme::GUTTER;
    let y = if fade > 0.0 {
        ui.opacity(fade, |ui| hero_column(ui, info, top + HERO_TOP, true))
    } else {
        hero_column(ui, info, top + HERO_TOP, false)
    };
    let play = if info.in_progress { t!("home.hero.resume") } else { t!("home.hero.play") };
    let watched = match (item.kind.book(), info.watched) {
        (true, true) => t!("book.actions.markUnfinished"),
        (true, false) => t!("book.actions.markFinished"),
        (false, true) => t!("home.hero.markUnwatched"),
        (false, false) => t!("home.hero.markWatched"),
    };
    let mut items: Vec<(&str, BarItem)> = Vec::with_capacity(4);
    items.push(("play", BarItem::Button(Button::pill(play).icon(Icon::Play))));
    // A book's Play opens its page, which has From the start.
    if info.in_progress && !item.kind.book() {
        items.push(("start", BarItem::Round(RoundButton::new(Icon::RotateCcw, t!("home.hero.fromStart")))));
    }
    items.push(("info", BarItem::Round(RoundButton::new(Icon::Info, t!("home.hero.info")))));
    items.push(("watched", BarItem::Round(RoundButton::new(Icon::CircleCheck, watched))));
    let responses: Vec<Response> = ui.opacity(fade.max(0.0), |ui| button_bar(ui, id, Point::new(x, y), &items));
    for ((key, _), r) in items.iter().zip(&responses) {
        if !r.activated {
            continue;
        }
        out.push(match *key {
            "play" => Intent::Play { item: item.clone(), from_start: false },
            "start" => Intent::Play { item: item.clone(), from_start: true },
            "info" => Intent::Open(page_of(item)),
            _ => Intent::Watched { item: item.clone(), watched: !info.watched },
        });
    }
}

/// The hero's text column from `y` down, drawn or only measured; where its buttons go.
fn hero_column(ui: &mut Ui, info: &HomeInfo, mut y: f32, draw: bool) -> f32 {
    let x = theme::GUTTER;
    let text = |ui: &mut Ui, y: f32, s: &str, style: &TextStyle, opts: TextOpts, color: Color| {
        if draw { ui.text(Point::new(x, y), s, style, &opts, color).h } else { ui.measure(s, style, &opts).h }
    };
    if draw {
        let opts = TextOpts { balance: true, ..TextOpts::wrap(TEXT_COLUMN, 2) };
        let title = ui.layout(&info.title, &theme::HERO_TITLE, &opts);
        let h = title.size.h;
        ui.draw_text(Point::new(x, y + HERO_TITLE_BOX - h), title, theme::fg());
    }
    y += HERO_TITLE_BOX;
    if !info.context.is_empty() {
        y += 10.0;
        y += text(ui, y, &info.context, &theme::TITLE, TextOpts::line(TEXT_COLUMN), theme::fg());
    }
    let line = meta_line(info, "");
    if !line.is_empty() {
        y += 8.0;
        if draw {
            line.show(ui, Point::new(x, y), TEXT_COLUMN);
        }
        y += META_LINE;
    }
    if info.in_progress && !info.time_left.is_empty() {
        y += 10.0;
        y += text(ui, y, &info.time_left, &theme::CAPTION, TextOpts::line(TEXT_COLUMN), theme::fg());
    }
    if !info.summary.is_empty() {
        y += 10.0;
        y += text(ui, y, &info.summary, &theme::BODY_LARGE, TextOpts::wrap(TEXT_COLUMN, 3), theme::summary());
    }
    y + 20.0
}

/// Home while it loads (after 300 ms): still Surface2 blocks where the hero and a wide row go
/// (`TvHomeSkeleton`).
fn draw_skeleton(ui: &mut Ui) {
    let x = theme::GUTTER;
    let bar = radius::BADGE;
    skeleton_block(ui, Rect::new(x, 84.0, 260.0, 38.0), bar);
    skeleton_block(ui, Rect::new(x, 132.0, 210.0, 18.0), bar);
    skeleton_block(ui, Rect::new(x, 168.0, 440.0, 15.0), bar);
    skeleton_block(ui, Rect::new(x, 190.0, 400.0, 15.0), bar);
    skeleton_block(ui, Rect::new(x, 212.0, 260.0, 15.0), bar);
    skeleton_block(ui, Rect::new(x, 250.0, 128.0, theme::BUTTON_HEIGHT), radius::CONTROL);
    skeleton_block(ui, Rect::new(x, 387.0, 180.0, 17.0), bar);
    let tile = TileKind::Landscape;
    for i in 0..4 {
        let at = Rect::new(x + i as f32 * tile.pitch(), 422.0, tile.size().w, tile.size().h);
        skeleton_block(ui, at, radius::TILE);
    }
}

impl Screen for HomeScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        let now = ui.time();
        let opened = *self.opened.get_or_insert(now);
        self.poll(cx);
        if cx.settings().home_banner == HomeBanner::Featured && self.look == HomeLook::Rows {
            self.top_rated.keep_up(cx);
        }
        self.sync(ui, cx);
        let at = self.turns.at();
        if let Some(tile) = self.model.at_rest(at) {
            self.ahead.want(tile.item.id, Wish::Hero, cx);
        }
        if self.model.featured() && !self.in_rows {
            // The others' too, from the next one on: each says all it has as its turn comes.
            let n = self.model.hero_ids.len();
            for i in 1..n {
                self.ahead.want(self.model.hero_ids[(at + i) % n], Wish::Ahead, cx);
            }
        }
        let scanning = !cx.state.scans().is_empty();
        let failed = cx.state.home_error().is_some();
        let rows = self.model.rows.len();
        let mut look = look_of(cx.state.home(), rows, cx.state.libraries(), failed, scanning, now - opened);
        if look == HomeLook::Rows
            && now - opened < SKELETON_AFTER
            && self.model.at_rest(at).is_some_and(|t| !self.ahead.settled(t.item.id))
        {
            // The page is blank a few ms more while the hero's saved details are read, so its
            // buttons don't move down when its summary comes.
            look = HomeLook::Blank;
        }
        self.look = look;
        match look {
            HomeLook::Blank => ui.repaint_after(SKELETON_AFTER - (now - opened)),
            HomeLook::Skeleton => draw_skeleton(ui),
            HomeLook::Rows => self.rows_ui(ui, cx),
            _ => self.notice(ui, cx, look),
        }
        // A look with nothing to focus sends focus to the rail, once.
        if matches!(look, HomeLook::NoLibraries | HomeLook::Scanning | HomeLook::Empty) {
            if self.rail_for != Some(look) {
                self.rail_for = Some(look);
                cx.to_rail();
            }
        } else {
            self.rail_for = None;
        }
        self.toast.draw(ui);
    }

    fn back(&mut self, _cx: &mut AppCx) -> bool {
        // Back from the rows: the hero again with Resume focused, then the rail (`TvHome.kt`'s
        // BackHandler).
        if self.look == HomeLook::Rows && self.in_rows && !self.model.heroes.is_empty() {
            self.to_hero = Some(ToHero::Back);
            return true;
        }
        false
    }

    fn event(&mut self, event: &AppEvent, cx: &mut AppCx) {
        match event {
            AppEvent::Changed => {
                self.ahead.forget();
                self.top_rated.forget();
                self.recheck = true;
            }
            AppEvent::Shown => {
                // Back on top (from a title's page, the player): what is older than 30 s is asked
                // again, and an episode Play was waiting for when Home was left won't start now.
                cx.state.revalidate();
                self.recheck = true;
                self.on_deck = None;
            }
            _ => {}
        }
    }

    fn chrome(&self) -> Chrome {
        Chrome::Rail
    }

    fn takes_focus(&self) -> bool {
        matches!(self.look, HomeLook::Rows | HomeLook::Failed)
    }
}

//! Home's banner of featured titles (Settings → Subtitles and display → Home banner; Android's
//! `featuredOf` in `HomeState.kt`, and `TvHomeHero` and `HeroPager` in `TvHomeParts.kt`): which
//! titles it takes turns showing and why each is there, whose turn it is, and how the hero draws
//! one.
//!
//! A title stays 9 s, from the last key: a press starts its time over. The time runs only while
//! the banner is what the person looks at: not with focus in the rows, under a dialog, on a
//! dimmed screen, on a page that isn't on top or with Reduce motion on (the dashes still turn the
//! titles then). Between two turns a frame is drawn five times a second, for the dash that fills.

use pley_base::{Icon, Key, Point, Rect, TextOpts};
use pley_core::model::{Hub, Hubs, ItemSummary, Library, LibraryKind};
use pley_core::{ApiError, Promise};
use pley_i18n::t;
use pley_kit::{BarItem, Button, RoundButton, button_bar};
use pley_shell::AppCx;
use pley_ui::theme;
use pley_ui::{Dir, Dirs, Easing, Edge, FocusOpts, Group, Id, Motion, Ui};

use crate::ahead::answer_of;
use crate::home::{META_LINE, meta_line};
use crate::model::HomeInfo;

/// How many titles the banner takes turns showing.
pub const FEATURED: usize = 6;
/// One place in this many is a top rated title's: the third and the sixth of six.
const TOP_RATED_EVERY: usize = 3;
/// The libraries asked for their top rated, at most.
const TOP_RATED_LIBRARIES: usize = 6;
/// The top rated are asked for again at most this often, in seconds: a scan says over and over
/// that a library changed.
const TOP_RATED_AGAIN: f64 = 60.0;
/// How long a title stays while no key is pressed, in seconds.
pub const TURN: f64 = 9.0;
/// The dash of the title on fills in steps this far apart: about a pixel each at 1080p.
const FILL_STEP: f64 = 0.2;
/// Frames this far apart mean the page was away (another page, a video, the app hidden): the
/// title's time starts over.
const AWAY: f64 = 1.0;

/// The hero's height while it features titles: the first row's header comes 28 below it, at
/// y 332, and Continue Watching shows whole under it, its two lines of words too.
pub const FEATURED_HEIGHT: f32 = 304.0;
/// Where the column starts: the line saying why a title is there is level with the dashes.
const TOP: f32 = 32.0;
/// The line saying why, with the gap under it.
const LABEL_LINE: f32 = 30.0;
/// The title's bottom without a second line, from the column's start.
const TITLE_BOX: f32 = 72.0;
/// How far that line and a title of one line reach above the box.
const TITLE_RISE: f32 = 2.0;
/// The title's widest and the summary's: wider than the text column, so few titles take two lines.
const TITLE_COLUMN: f32 = 640.0;
const SUMMARY_COLUMN: f32 = 560.0;
/// The time left with the gap above it.
const TIME_LEFT_ROOM: f32 = 27.0;
const SUMMARY_LINES: u16 = 3;
/// The summary's room: three lines and one more, which a title's second line takes from.
const SUMMARY_ROOM: f32 = 88.0;
/// The buttons' top, from the hero's: the same for every title.
const BUTTONS_TOP: f32 = 244.0;

/// The dashes: their box's height, and each one's thickness, length (the title's that is on, the
/// others') and gap; the room at each end, for a chevron.
const DASHES_HEIGHT: f32 = 24.0;
const DASH: f32 = 3.0;
const DASH_LONG: f32 = 28.0;
const DASH_SHORT: f32 = 10.0;
const DASH_GAP: f32 = 6.0;
const DASHES_PADDING: f32 = 6.0;
const CHEVRON_ROOM: f32 = 12.0;
const CHEVRON: f32 = 16.0;
/// The dashes' ink and what is left to fill, at rest and focused.
const INK: (f32, f32) = (0.8, 1.0);
const TRACK: (f32, f32) = (0.3, 0.5);
/// How much the dashes grow with focus, as a pill does.
const DASHES_SCALE: f32 = 0.05;
/// The long dash's glide to the title on: as long as the backdrop takes, so they land together.
const GLIDE: Motion = Motion { low_snaps: true, ..Motion::new(0.300, Easing::FAST_OUT_SLOW_IN) };
/// A title's words fading in once it is on.
const WORDS: Motion = Motion { low_snaps: true, ..Motion::REVEAL };

/// Why a title is featured.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// New in its library.
    New,
    /// On the profile's My List.
    Listed,
    /// One of its library's top rated.
    TopRated,
}

/// A title the banner features.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick<'a> {
    pub item: &'a ItemSummary,
    pub why: Why,
}

/// The titles the banner features, `count` at most (`featuredOf`; `packages/tv`'s fixture
/// `featured.json` pins what is new and My List). Mostly what is new: the unwatched movies and
/// shows with a backdrop, taken in turn from each library's Recently Added, then from My List when
/// those are too few; when all of them were watched, the newest all the same.
///
/// Every third place is a top rated title's not watched yet, while there are some. Which ones
/// depends on the `day` (days since 1970) alone, so the banner shows the same titles all day. The
/// first two places are always the newest, which Home has at once: the top rated come a moment
/// later and never change the title it opens on.
pub fn featured_of<'a>(hubs: &'a [Hub], top_rated: &'a [ItemSummary], day: i64, count: usize) -> Vec<Pick<'a>> {
    let unwatched = |i: &ItemSummary| has_art(i) && !i.user_state.watched;
    let mut newest = pick_newest(hubs, count, unwatched);
    if newest.is_empty() {
        newest = pick_newest(hubs, count, has_art);
    }
    let mut rated: Vec<&ItemSummary> = Vec::new();
    for item in top_rated.iter().filter(|i| unwatched(i)) {
        if !newest.iter().any(|p| p.item.id == item.id) && !rated.iter().any(|r| r.id == item.id) {
            rated.push(item);
        }
    }
    if rated.is_empty() {
        return newest;
    }
    rated.sort_by_key(|i| day_order(i.id, day));
    let (mut fresh, mut rated) = (newest.into_iter().peekable(), rated.into_iter().peekable());
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let its_place = out.len() % TOP_RATED_EVERY == TOP_RATED_EVERY - 1;
        let next = if rated.peek().is_some() && (its_place || fresh.peek().is_none()) {
            rated.next().map(|item| Pick { item, why: Why::TopRated })
        } else {
            fresh.next()
        };
        let Some(next) = next else { break };
        out.push(next);
    }
    out
}

fn has_art(item: &ItemSummary) -> bool {
    item.kind.listable() && item.backdrop_url.as_ref().is_some_and(|b| !b.is_empty())
}

fn pick_newest(hubs: &[Hub], count: usize, wanted: impl Fn(&ItemSummary) -> bool) -> Vec<Pick<'_>> {
    let sources: Vec<Vec<&ItemSummary>> = hubs
        .iter()
        .filter(|h| h.key.starts_with("recently_added"))
        .map(|h| h.items.iter().filter(|i| wanted(i)).collect())
        .collect();
    let longest = sources.iter().map(Vec::len).max().unwrap_or(0);
    let new = (0..longest).flat_map(|i| sources.iter().filter_map(move |s| s.get(i).copied()));
    let listed =
        hubs.iter().find(|h| h.key == "my_list").into_iter().flat_map(|h| h.items.iter().filter(|i| wanted(i)));
    let picks = new.map(|item| Pick { item, why: Why::New }).chain(listed.map(|item| Pick { item, why: Why::Listed }));
    let mut out: Vec<Pick<'_>> = Vec::with_capacity(count);
    for pick in picks {
        if out.len() == count {
            break;
        }
        if !out.iter().any(|p| p.item.id == pick.item.id) {
            out.push(pick);
        }
    }
    out
}

/// Where the title `id` comes among the top rated on `day` (Android's `dayOrder`): an order that
/// looks shuffled, is the same all day, and in which a title's place doesn't depend on which other
/// titles there are (SplitMix64's mixing).
fn day_order(id: i64, day: i64) -> i64 {
    let mut x =
        (id as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add((day as u64).wrapping_mul(0xb4b8_2f3a_5181_f3b5));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (x ^ (x >> 31)) as i64
}

/// The line saying why `pick` is there, in capitals: "NEW IN MOVIES", "ON YOUR LIST", "TOP RATED
/// IN SHOWS"; without its library's name while that isn't known.
pub fn label_of(pick: &Pick, libraries: &[Library]) -> String {
    let library = libraries.iter().find(|l| l.id == pick.item.library_id).map(|l| l.name.as_str());
    let label = match (pick.why, library) {
        (Why::Listed, _) => t!("home.banner.onList").to_string(),
        (Why::New, Some(library)) => t!("home.banner.newIn", library = library),
        (Why::New, None) => t!("home.banner.new").to_string(),
        (Why::TopRated, Some(library)) => t!("home.banner.topRatedIn", library = library),
        (Why::TopRated, None) => t!("home.banner.topRated").to_string(),
    };
    pley_i18n::upper(&label)
}

/// The libraries' top rated titles, which Home's own rows don't have: asked for only while the
/// banner features titles, one library after another in one request's place on the task pool.
#[derive(Default)]
pub struct TopRated {
    items: Vec<ItemSummary>,
    /// Changes when the titles do.
    version: u64,
    /// The sign-in and the libraries they were asked of, and when.
    asked: Option<(u64, Vec<i64>, f64)>,
    stale: bool,
    answer: Option<Promise<Result<Vec<Rated>, ApiError>>>,
}

/// A library's top rated titles; none when they couldn't be had.
type Rated = (i64, Option<Vec<ItemSummary>>);

impl TopRated {
    pub fn items(&self) -> &[ItemSummary] {
        &self.items
    }

    pub fn version(&self) -> u64 {
        self.version
    }

    /// The server's state changed: they are asked for again, the ones known staying meanwhile.
    pub fn forget(&mut self) {
        self.stale = true;
    }

    /// Takes what the libraries gave. One that couldn't be had keeps the titles known, and is
    /// asked again; without any, the banner has what is new alone.
    fn take(&mut self, rated: Vec<Rated>) {
        self.stale |= rated.iter().any(|(_, items)| items.is_none());
        let known = |id: i64| self.items.iter().filter(|i| i.library_id == id).cloned().collect();
        let items: Vec<_> = rated.into_iter().flat_map(|(id, items)| items.unwrap_or_else(|| known(id))).collect();
        if items != self.items {
            self.items = items;
            self.version += 1;
        }
    }

    /// Asks for them when they aren't known, and takes the answer.
    pub fn keep_up(&mut self, cx: &AppCx) {
        if let Some(answer) = self.answer.as_mut().and_then(answer_of) {
            self.answer = None;
            if let Ok(rated) = answer {
                self.take(rated);
            }
        }
        let Some(libraries) = cx.state.libraries() else { return };
        let ids: Vec<i64> = libraries
            .iter()
            .filter(|l| matches!(l.kind, LibraryKind::Movies | LibraryKind::Shows))
            .take(TOP_RATED_LIBRARIES)
            .map(|l| l.id)
            .collect();
        let generation = cx.state.generation();
        let known = match &self.asked {
            Some((g, of, at)) => {
                if *g != generation {
                    // Another profile's: its titles are not to show here.
                    self.items.clear();
                    self.version += 1;
                }
                *g == generation && *of == ids && !(self.stale && cx.now - at >= TOP_RATED_AGAIN)
            }
            None => false,
        };
        if known {
            return;
        }
        self.asked = Some((generation, ids.clone(), cx.now));
        self.stale = false;
        self.answer = Some(cx.spawn(move |api| {
            let mut out = Vec::new();
            for id in ids {
                match api.library_hubs(id) {
                    Ok(Hubs { hubs }) => {
                        let key = format!("top_rated:{id}");
                        let items = hubs.into_iter().filter(|h| h.key == key).flat_map(|h| h.items).collect();
                        out.push((id, Some(items)));
                    }
                    Err(e) if e.cancelled() => return Err(e),
                    Err(e) => {
                        log::debug!("the top rated of library {id} not loaded: {e}");
                        out.push((id, None));
                    }
                }
            }
            Ok(out)
        }));
    }
}

/// What the time of the title on does in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// It runs.
    Runs,
    /// A key was pressed, or the pointer moved: it starts over.
    Restarts,
    /// Something covers the page: it stands, and starts over once that is gone.
    Waits,
    /// The titles don't turn by themselves: with focus in the rows, or with Reduce motion.
    Stopped,
}

/// Whose turn it is among the banner's titles.
#[derive(Default)]
pub struct Turns {
    /// The title on: it stays on, wherever it now is, when the titles change around it.
    on: Option<i64>,
    at: usize,
    of: usize,
    /// When its time started; none while it stands.
    since: Option<f64>,
    /// When the clock was last looked at.
    looked: f64,
    /// How far it is through its time, as its dash shows it.
    run: f32,
    /// Turns made, for each to have a fade and a glide of its own.
    turned: u32,
    /// Where the long dash starts its glide, in titles from the one on.
    glide_from: f32,
    /// How far it still has to go, as last drawn.
    glide: f32,
    /// The title before and how far through its time it was: its dash keeps that as it shortens.
    left: Option<(usize, f32)>,
}

/// What the banner was asked this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Asked {
    pub press: Option<Press>,
    /// The dashes turn to the title after (1) or before (−1).
    pub turn: Option<i32>,
}

/// One of the hero's buttons pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Play,
    FromStart,
    Info,
    MyList,
}

/// The focus id of the dashes of the hero `hero`.
pub fn dashes_id(hero: Id) -> Id {
    hero.with("dashes")
}

impl Turns {
    /// The title on, among those of the last [`Turns::settle`].
    pub fn at(&self) -> usize {
        self.at
    }

    /// The titles are now `ids`: the one on stays on when it is among them.
    pub fn settle(&mut self, ids: &[i64]) {
        self.of = ids.len();
        let kept = self.on.and_then(|on| ids.iter().position(|id| *id == on));
        let at = kept.unwrap_or(self.at % ids.len().max(1));
        if at != self.at {
            self.left = None;
        }
        self.at = at;
        self.on = ids.get(at).copied();
    }

    /// Turns to the title `by` on in `ids`, whose time starts at `now`.
    pub fn turn(&mut self, by: i32, ids: &[i64], now: f64) {
        if ids.is_empty() {
            return;
        }
        self.left = Some((self.at, self.run));
        self.at = (self.at as i32 + by).rem_euclid(ids.len() as i32) as usize;
        self.on = Some(ids[self.at]);
        self.glide_from = self.glide - by as f32;
        self.turned = self.turned.wrapping_add(1);
        self.since = Some(now);
        self.run = 0.0;
    }

    /// Moves the time of the title on, and turns to the next of `ids` once it is up. Whether it
    /// turned.
    pub fn tick(&mut self, ids: &[i64], clock: Clock, ui: &mut Ui) -> bool {
        let now = ui.time();
        let away = now - self.looked > AWAY;
        self.looked = now;
        match clock {
            Clock::Stopped => {
                self.since = None;
                self.run = 1.0;
                return false;
            }
            Clock::Waits => {
                self.since = None;
                return false;
            }
            Clock::Restarts => self.since = None,
            Clock::Runs if away => self.since = None,
            Clock::Runs => {}
        }
        let gone = now - *self.since.get_or_insert(now);
        if gone >= TURN - 1e-6 {
            self.turn(1, ids, now);
            ui.repaint_after(FILL_STEP);
            return true;
        }
        self.run = (gone / TURN) as f32;
        ui.repaint_after(FILL_STEP.min(TURN - gone));
        false
    }

    /// Draws the hero for the title on, its top at `top`: the line saying why it is there
    /// (`label`), the title, the metadata line, the time left while in progress, the summary, then
    /// Play (or Resume), From start, Info and My List; the dashes at the page's top right when
    /// there are several. The buttons are at the same height for every title: a second line of
    /// the title takes its room from the summary's. `fade` is how far it shows: at 0 only what
    /// takes focus is there, for focus to come back to.
    pub fn show(&mut self, ui: &mut Ui, label: &str, info: &HomeInfo, fade: f32, top: f32, id: Id) -> Asked {
        let words = match self.turned {
            0 => 1.0,
            turned => ui.animate_from(id.with(("words", turned)), 0.0, 1.0, WORDS),
        };
        if fade > 0.0 {
            ui.opacity(fade * words, |ui| draw_words(ui, label, info, top + TOP));
        }
        let play = if info.in_progress { t!("home.hero.resume") } else { t!("home.hero.play") };
        let listed = match info.in_list {
            true => RoundButton::new(Icon::BookmarkCheck, t!("item.hero.inMyList")),
            false => RoundButton::new(Icon::BookmarkPlus, t!("item.hero.addToMyList")),
        };
        let mut items: Vec<(&str, Press, BarItem)> = Vec::with_capacity(4);
        items.push(("play", Press::Play, BarItem::Button(Button::pill(play).icon(Icon::Play))));
        if info.in_progress {
            let from_start = RoundButton::new(Icon::RotateCcw, t!("home.hero.fromStart"));
            items.push(("start", Press::FromStart, BarItem::Round(from_start)));
        }
        items.push(("info", Press::Info, BarItem::Round(RoundButton::new(Icon::Info, t!("home.hero.info")))));
        items.push(("list", Press::MyList, BarItem::Round(listed)));
        let bar: Vec<(&str, BarItem)> = items.iter().map(|(key, _, item)| (*key, *item)).collect();
        ui.opacity(fade, |ui| {
            let buttons = button_bar(ui, id, Point::new(theme::GUTTER, top + BUTTONS_TOP), &bar);
            let press = items.iter().zip(&buttons).find(|(_, r)| r.activated).map(|((_, press, _), _)| *press);
            let turn = if self.of > 1 { self.dashes(ui, id, top) } else { None };
            Asked { press, turn }
        })
    }

    /// The dashes, one per title, plain ink with nothing round them: faint but for the one on,
    /// which is longer and fills as its time runs. Focused (Up from the buttons) they brighten
    /// and grow a little, a chevron at each end: Left and Right turn to the title before or after,
    /// OK to the next, and Down goes back to Play.
    fn dashes(&mut self, ui: &mut Ui, hero: Id, top: f32) -> Option<i32> {
        let id = dashes_id(hero);
        let width = DASH_LONG + (DASH_SHORT + DASH_GAP) * (self.of - 1) as f32 + (DASHES_PADDING + CHEVRON_ROOM) * 2.0;
        let rect = Rect::new(theme::CANVAS_W - theme::SAFE_X - width, top + theme::SAFE_Y, width, DASHES_HEIGHT);
        let (at, of) = (self.at + 1, self.of);
        ui.name(id, || t!("home.banner.turns", at = at, total = of));
        let group = Group::row().edge(Dir::Up, Edge::Stop).edge(Dir::Down, Edge::To(hero.with("play")));
        let opts = FocusOpts::default().takes(Dirs::HORIZONTAL);
        let r = ui.group(hero.with("pager"), group, |ui| ui.focusable_with(id, rect, opts));
        let pressed = |key: Key| ui.key_down(key);
        let turn = if r.activated || (r.focused && pressed(Key::Right)) {
            Some(1)
        } else if r.focused && pressed(Key::Left) {
            Some(-1)
        } else {
            None
        };

        let (to, motion) = if r.focused { (1.0, Motion::FOCUS) } else { (0.0, Motion::UNFOCUS) };
        let lit = ui.animate(id.with("lit"), to, motion);
        self.glide = ui.animate_from(id.with(("glide", self.turned)), self.glide_from, 0.0, GLIDE);
        let blend = |(rest, focused): (f32, f32)| rest + (focused - rest) * lit;
        let ink = theme::fg().alpha(blend(INK));
        let track = theme::fg().alpha(blend(TRACK));
        let of = self.of as f32;
        let on = self.at as f32 + self.glide;
        ui.transform(Point::ZERO, 1.0 + DASHES_SCALE * lit, rect.center(), |ui| {
            let mut x = rect.x + CHEVRON_ROOM + DASHES_PADDING;
            let y = rect.y + (rect.h - DASH) / 2.0;
            for i in 0..self.of {
                // How much of the long dash this one is: all of it for the title on, less as the
                // glide passes, the short way round.
                let away = (on - i as f32).rem_euclid(of);
                let weight = (1.0 - away.min(of - away)).max(0.0);
                let w = DASH_SHORT + (DASH_LONG - DASH_SHORT) * weight;
                ui.fill(Rect::new(x, y, w, DASH), track, DASH / 2.0);
                // Never less than a dot: the dash on shows as on from its first moment.
                let filled = |run: f32| Rect::new(x, y, DASH + (w - DASH) * run.clamp(0.0, 1.0), DASH);
                match self.left {
                    _ if i == self.at => ui.fill(filled(self.run), ink, DASH / 2.0),
                    Some((left, run)) if i == left && weight > 0.0 => {
                        ui.fill(filled(run), ink.alpha(weight), DASH / 2.0);
                    }
                    _ => {}
                }
                x += w + DASH_GAP;
            }
            if lit > 0.0 {
                // The chevrons come in from the dashes' side as focus does.
                let middle = CHEVRON_ROOM / 2.0 + DASHES_PADDING * (1.0 - lit);
                let mut chevron = |x: f32, icon: Icon| {
                    let at = Rect::new(x - CHEVRON / 2.0, rect.center().y - CHEVRON / 2.0, CHEVRON, CHEVRON);
                    ui.icon(at, icon, ink.alpha(lit));
                };
                chevron(rect.x + middle, Icon::ChevronLeft);
                chevron(rect.right() - middle, Icon::ChevronRight);
            }
        });
        turn
    }
}

/// The words of a featured title, from `y` down. They end above [`BUTTONS_TOP`] whatever they are.
fn draw_words(ui: &mut Ui, label: &str, info: &HomeInfo, y: f32) {
    let x = theme::GUTTER;
    let opts = TextOpts { balance: true, ..TextOpts::wrap(TITLE_COLUMN, 2) };
    let title = ui.layout(&info.title, &theme::HERO_TITLE, &opts);
    let stack = LABEL_LINE + title.size.h;
    // How far they reach below the title's box: the summary gives that room up.
    let below = (stack - TITLE_BOX - TITLE_RISE).max(0.0);
    let mut y = y + TITLE_BOX + below;
    let style = theme::LABEL.with_tracking(3.0);
    let color = theme::fg().alpha(0.85);
    ui.text(Point::new(x, y - stack), label, &style, &TextOpts::line(TITLE_COLUMN), color);
    let h = title.size.h;
    ui.draw_text(Point::new(x, y - h), title, theme::fg());
    y += 8.0;
    let line = meta_line(info, "");
    if !line.is_empty() {
        line.show(ui, Point::new(x, y), TITLE_COLUMN);
    }
    y += META_LINE + 10.0;
    let mut room = SUMMARY_ROOM - below;
    if info.in_progress && !info.time_left.is_empty() {
        ui.text(Point::new(x, y), &info.time_left, &theme::CAPTION, &TextOpts::line(TITLE_COLUMN), theme::fg());
        y += TIME_LEFT_ROOM;
        room -= TIME_LEFT_ROOM;
    }
    if !info.summary.is_empty() {
        let lines = ((room / theme::BODY_LARGE.line_height) as u16).clamp(1, SUMMARY_LINES);
        let opts = TextOpts::wrap(SUMMARY_COLUMN, lines);
        ui.text(Point::new(x, y), &info.summary, &theme::BODY_LARGE, &opts, theme::summary());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_core::model::ItemKind;
    use pley_ui::testing::{Harness, Step};

    /// The rule every TV app shares.
    const FIXTURE: &str = include_str!("../../../../../../packages/tv/test/fixtures/featured.json");

    fn art(id: i64) -> ItemSummary {
        ItemSummary {
            id,
            library_id: 1,
            kind: ItemKind::Movie,
            title: format!("Title {id}"),
            backdrop_url: Some(format!("/api/items/{id}/images/backdrop")),
            ..ItemSummary::default()
        }
    }

    fn added(items: Vec<ItemSummary>) -> Vec<Hub> {
        vec![Hub { key: "recently_added:1".into(), library_id: Some(1), items, ..Hub::default() }]
    }

    fn ids(picks: &[Pick], why: Why) -> Vec<i64> {
        picks.iter().filter(|p| p.why == why).map(|p| p.item.id).collect()
    }

    #[test]
    fn features_the_newest_and_my_list_as_the_other_tvs_do() {
        let fixture: serde_json::Value = serde_json::from_str(FIXTURE).unwrap();
        for case in fixture["cases"].as_array().unwrap() {
            let name = case["name"].as_str().unwrap();
            let hubs: Vec<Hub> = serde_json::from_value(case["hubs"].clone()).unwrap();
            let count = case["count"].as_u64().map_or(FEATURED, |n| n as usize);
            let picked: Vec<(i64, bool)> =
                featured_of(&hubs, &[], 0, count).iter().map(|p| (p.item.id, p.why == Why::Listed)).collect();
            let expected: Vec<(i64, bool)> = case["featured"]
                .as_array()
                .unwrap()
                .iter()
                .map(|f| (f["id"].as_i64().unwrap(), f["fromList"].as_bool().unwrap()))
                .collect();
            assert_eq!(picked, expected, "{name}");
        }
    }

    #[test]
    fn a_library_out_of_reach_keeps_its_top_rated_titles_and_is_asked_again() {
        let of = |library_id, id| ItemSummary { library_id, ..art(id) };
        let known = |rated: &TopRated| rated.items().iter().map(|i| i.id).collect::<Vec<_>>();
        let mut rated = TopRated::default();
        rated.take(vec![(1, Some(vec![of(1, 10), of(1, 11)])), (2, Some(vec![of(2, 20)]))]);
        assert_eq!((known(&rated), rated.stale), (vec![10, 11, 20], false));
        rated.take(vec![(1, None), (2, Some(vec![of(2, 21)]))]);
        assert_eq!((known(&rated), rated.stale), (vec![10, 11, 21], true));
        let version = rated.version();
        rated.take(vec![(1, None), (2, None)]);
        assert_eq!((known(&rated), rated.version()), (vec![10, 11, 21], version));
    }

    /// Android's `theBannerMixesTopRatedTitlesAmongTheNewestTheSameOnesAllDay`.
    #[test]
    fn mixes_top_rated_titles_among_the_newest_the_same_ones_all_day() {
        let hubs = added((10..16).map(art).collect());
        let mut watched = art(40);
        watched.user_state.watched = true;
        let bare = ItemSummary { backdrop_url: None, ..art(41) };
        let mut rated: Vec<ItemSummary> = (30..40).map(art).chain([art(10), watched, bare]).collect();
        let today = featured_of(&hubs, &rated, 20_000, FEATURED);
        assert_eq!(ids(&today, Why::New), [10, 11, 12, 13]);
        let places: Vec<usize> = (0..today.len()).filter(|i| today[*i].why == Why::TopRated).collect();
        assert_eq!(places, [2, 5]);
        let kept = ids(&today, Why::TopRated);
        assert!(kept.iter().all(|id| (30..40).contains(id)), "{kept:?}");
        // Another day, other ones; the same day, the same, in whatever order they come.
        let other = |day| ids(&featured_of(&hubs, &rated, day, FEATURED), Why::TopRated) != kept;
        assert!((20_001..20_008).any(other));
        rated.reverse();
        assert_eq!(ids(&featured_of(&hubs, &rated, 20_000, FEATURED), Why::TopRated), kept);
        // With little that is new, they fill it up.
        let few = added(vec![art(10)]);
        let whys: Vec<Why> = featured_of(&few, &rated, 20_000, FEATURED).iter().map(|p| p.why).collect();
        assert_eq!(whys, [Why::New, Why::TopRated, Why::TopRated, Why::TopRated, Why::TopRated, Why::TopRated]);
    }

    /// The order Android's `dayOrder` gives, so every TV of a home shows the same top rated titles.
    #[test]
    fn orders_the_top_rated_of_a_day_as_android_does() {
        let mut titles: Vec<i64> = (30..40).collect();
        titles.sort_by_key(|id| day_order(*id, 20_000));
        assert_eq!(titles, [39, 35, 33, 32, 38, 37, 31, 30, 34, 36]);
        assert_eq!(day_order(30, 20_000), 2_612_741_687_809_171_965);
    }

    #[test]
    fn says_why_a_title_is_there_in_capitals() {
        let item = art(1);
        let libraries = [Library { id: 1, name: "Movies".into(), ..Library::default() }];
        let label = |why, libraries: &[Library]| label_of(&Pick { item: &item, why }, libraries);
        assert_eq!(label(Why::New, &libraries), "NEW IN MOVIES");
        assert_eq!(label(Why::New, &[]), "NEW");
        assert_eq!(label(Why::Listed, &libraries), "ON YOUR LIST");
        assert_eq!(label(Why::TopRated, &libraries), "TOP RATED IN MOVIES");
    }

    #[test]
    fn a_title_turns_after_nine_seconds_without_a_key() {
        let titles = [1, 2, 3];
        let mut h = Harness::new();
        let mut turns = Turns::default();
        turns.settle(&titles);
        let mut turned = Vec::new();
        h.idle(&mut |ui| {
            turns.tick(&titles, Clock::Runs, ui);
        });
        h.wait(8.0, &mut |ui| {
            if turns.tick(&titles, Clock::Runs, ui) {
                turned.push(ui.time());
            }
        });
        assert!(turned.is_empty() && turns.run > 0.8);
        // A key: its time starts over.
        h.step(Step::Down(Key::Ok), &mut |ui| {
            turns.tick(&titles, Clock::Restarts, ui);
        });
        assert_eq!(turns.run, 0.0);
        h.wait(9.1, &mut |ui| {
            if turns.tick(&titles, Clock::Runs, ui) {
                turned.push(ui.time());
            }
        });
        assert_eq!(turned.len(), 1);
        assert_eq!(turns.at(), 1);
    }

    #[test]
    fn a_covered_banner_waits_and_one_that_was_away_starts_its_title_over() {
        let titles = [1, 2, 3];
        let mut h = Harness::new();
        let mut turns = Turns::default();
        turns.settle(&titles);
        h.idle(&mut |ui| {
            turns.tick(&titles, Clock::Runs, ui);
        });
        h.wait(4.0, &mut |ui| {
            turns.tick(&titles, Clock::Runs, ui);
        });
        let shown = turns.run;
        // Covered: no frame is asked for, and the dash stays as it is.
        let f = h.idle(&mut |ui| {
            turns.tick(&titles, Clock::Waits, ui);
        });
        assert_eq!((turns.run, f.output.wake_at), (shown, None));
        h.wait(20.0, &mut |ui| {
            turns.tick(&titles, Clock::Waits, ui);
        });
        h.idle(&mut |ui| assert!(!turns.tick(&titles, Clock::Runs, ui), "it turned as soon as it was back"));
        assert_eq!((turns.at(), turns.run), (0, 0.0));
        // In the rows, or with Reduce motion: nothing moves either.
        let f = h.idle(&mut |ui| {
            turns.tick(&titles, Clock::Stopped, ui);
        });
        assert_eq!((turns.run, f.output.wake_at), (1.0, None));
    }

    #[test]
    fn the_title_on_stays_on_when_others_come_around_it() {
        let mut turns = Turns::default();
        turns.settle(&[1, 2, 3]);
        turns.turn(1, &[1, 2, 3], 0.0);
        turns.settle(&[9, 1, 8, 2, 3]);
        assert_eq!(turns.at(), 3);
        // Gone, the one in its place comes on.
        turns.settle(&[9, 1]);
        assert_eq!(turns.at(), 1);
        // From the first back is the last.
        turns.settle(&[9, 1]);
        turns.turn(1, &[9, 1], 0.0);
        turns.turn(-1, &[9, 1], 0.0);
        assert_eq!(turns.at(), 1);
    }
}

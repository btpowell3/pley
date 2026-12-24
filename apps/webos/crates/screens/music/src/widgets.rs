//! The pieces the music pages share (`TvMusicKit.kt`): the art wells, the faint
//! art behind a page, the rating's stars and the page-sized message.

use pley_base::{Icon, ImageRequest, ImageState, MarkGlyph, Point, Priority, Rect, TextOpts};
use pley_core::ApiError;
use pley_core::model::ItemList;
use pley_kit::{Button, first_art, is_inert, placeholder};
use pley_shell::Resource;
use pley_ui::theme;
use pley_ui::{FocusOpts, Id, ImageOpts, Motion, Response, Shown, Ui};

use crate::pages::star_lit;

/// Registers a focusable drawn by this crate, as the kit registers its own: nothing while drawn
/// inert, and one more frame after it is selected, since the page changes in answer after drawing.
pub fn register(ui: &mut Ui, id: Id, rect: Rect, opts: FocusOpts) -> Response {
    if is_inert() {
        return inert_response(id);
    }
    let r = ui.focusable_with(id, rect, opts);
    if r.activated || r.long_pressed || r.menu {
        ui.request_repaint();
    }
    r
}

fn inert_response(id: Id) -> Response {
    Response {
        id,
        focused: false,
        gained: false,
        activated: false,
        clicked: false,
        long_pressed: false,
        menu: false,
        pressed: false,
        hovered: false,
        pointer: None,
    }
}

/// A picture well: the first of `art` that loads, cropped to fill `rect`, over the gradient
/// `seed` picks until it covers it (`Artwork` over a Surface2 box; the music pages give it no
/// title style, so no title is written on the gradient), and Pley's mark with `glyph` on it once no
/// picture will come: the page names what it shows beside it.
pub fn art_well(ui: &mut Ui, rect: Rect, art: &[ImageRequest], seed: &str, glyph: MarkGlyph, corner: f32) {
    let shown = first_art(ui, art, Priority::Visible);
    draw_well(ui, rect, shown, seed, glyph, corner);
}

/// The cover of what plays, the one before giving way to the next as `covers` says.
pub fn cover_well(ui: &mut Ui, rect: Rect, covers: &Covers, corner: f32) {
    let over = covers.under.is_some();
    if let Some(c) = &covers.under {
        art_well(ui, rect, &c.art, &c.seed, c.mark, corner);
    }
    if let Some(c) = covers.top.as_ref().filter(|_| covers.fade > 0.0) {
        let shown = whole(first_art(ui, &c.art, Priority::Visible), over);
        ui.opacity(covers.fade, |ui| draw_well(ui, rect, shown, &c.seed, c.mark, corner));
    }
}

/// `shown` without its own fade where it fades in `over` another cover: the two would add up.
fn whole(shown: Option<Shown>, over: bool) -> Option<Shown> {
    shown.map(|s| {
        let ready = matches!(s.state, ImageState::Ready { .. });
        if over && ready { Shown { opacity: 1.0, ..s } } else { s }
    })
}

fn draw_well(ui: &mut Ui, rect: Rect, shown: Option<Shown>, seed: &str, glyph: MarkGlyph, corner: f32) {
    if shown.is_some_and(|s| s.opaque()) {
        ui.fill(rect, theme::surface2(), corner);
    } else {
        placeholder(ui, rect, seed, "", shown.is_none().then_some(glyph), corner);
    }
    if let Some(s) = shown {
        ui.draw_image(rect, &s, &ImageOpts::cover().rounded(corner));
    }
}

/// A cover, with what its placeholder is drawn from.
#[derive(Clone, Debug, PartialEq)]
pub struct Cover {
    pub art: Vec<ImageRequest>,
    /// What picks the placeholder's gradient.
    pub seed: String,
    /// The glyph of the mark on the placeholder.
    pub mark: MarkGlyph,
}

/// The cover of what plays, as the track changes (`TrackArt.kt`): the cover before stays until the
/// next one has loaded, which then fades in over it, so the art never blinks to an empty box
/// between two tracks (an album's share a cover, and nothing changes). One that can't be had gives
/// way to its placeholder. A track without a cover shows its placeholder at once.
#[derive(Default)]
pub struct Covers {
    /// The cover shown in full until the one on top is in.
    under: Option<Cover>,
    top: Option<Cover>,
    /// How far in the one on top is.
    fade: f32,
    changes: u32,
}

impl Covers {
    /// Heads for `wanted`; call once a frame, before [`cover_well`] or [`faint_covers`] draws it.
    pub fn show(&mut self, ui: &mut Ui, id: Id, wanted: &Cover) {
        // Without a cover, two tracks differ in what their placeholders are drawn from.
        let same = |top: &Cover| if wanted.art.is_empty() { top == wanted } else { top.art == wanted.art };
        if !self.top.as_ref().is_some_and(same) {
            if wanted.art.is_empty() {
                self.under = None;
            } else if let Some(top) = self.top.take().filter(|t| !t.art.is_empty() && self.fade >= 1.0) {
                // One that wasn't in yet gives way to the next, over the same cover as it.
                self.under = Some(top);
            }
            self.top = Some(wanted.clone());
            self.changes = self.changes.wrapping_add(1);
        }
        if self.under.is_none() {
            self.fade = 1.0;
            return;
        }
        let there = first_art(ui, &wanted.art, Priority::Visible)
            .is_none_or(|shown| matches!(shown.state, ImageState::Ready { .. }));
        let goal = if there { 1.0 } else { 0.0 };
        self.fade = ui.animate_from(id.with(("cover", self.changes)), 0.0, goal, Motion::BACKDROP);
        if self.fade >= 1.0 {
            self.under = None;
        }
    }
}

/// The widest the faint art is asked for: drawn at a fifth of its strength, it needs no more (the
/// TV app's `FaintArt` asks for 960 px).
pub const FAINT_ART_PX: u32 = 960;

/// The album art over the whole page at `alpha` (14 % on an album, 20 % on Now Playing),
/// unblurred, fading into Bg from 40 % of the height down (`FaintArt`): the gradient `seed` picks
/// until the picture covers it, never with the mark, and nothing at all without a picture to show.
pub fn faint_art(ui: &mut Ui, art: &[ImageRequest], seed: &str, alpha: f32) {
    if art.is_empty() {
        return;
    }
    let shown = first_art(ui, art, Priority::Visible);
    faint_layer(ui, shown, seed, alpha);
    faint_fade(ui);
}

/// The faint art of what plays, the cover before giving way to the next as `covers` says.
pub fn faint_covers(ui: &mut Ui, covers: &Covers, alpha: f32) {
    let over = covers.under.is_some();
    if let Some(under) = &covers.under {
        let shown = first_art(ui, &under.art, Priority::Visible);
        faint_layer(ui, shown, &under.seed, alpha * (1.0 - covers.fade));
    }
    if let Some(top) = covers.top.as_ref().filter(|t| !t.art.is_empty()) {
        let shown = whole(first_art(ui, &top.art, Priority::Visible), over);
        faint_layer(ui, shown, &top.seed, alpha * covers.fade);
        faint_fade(ui);
    }
}

fn faint_fade(ui: &mut Ui) {
    let full = Rect::new(0.0, 0.0, theme::CANVAS_W, theme::CANVAS_H);
    ui.ramp(full, true, &theme::faint_art_fade());
}

fn faint_layer(ui: &mut Ui, shown: Option<Shown>, seed: &str, alpha: f32) {
    if alpha <= 0.0 {
        return;
    }
    let full = Rect::new(0.0, 0.0, theme::CANVAS_W, theme::CANVAS_H);
    ui.opacity(alpha, |ui| {
        if !shown.as_ref().is_some_and(|s| s.opaque()) {
            placeholder(ui, full, seed, "", None, 0.0);
        }
        if let Some(s) = &shown {
            ui.draw_image(full, s, &ImageOpts::cover());
        }
    });
}

/// A star's side and the gap between stars.
const STAR: f32 = 16.0;
const STAR_GAP: f32 = 2.0;

/// The profile's rating as five 16 dp stars from `at`, lit in Accent, else Surface4.
pub fn stars(ui: &mut Ui, at: Point, rating: i64) {
    for star in 1..=5 {
        let x = at.x + (star - 1) as f32 * (STAR + STAR_GAP);
        let color = if star_lit(rating, star) { theme::accent() } else { theme::surface4() };
        ui.icon(Rect::new(x, at.y, STAR, STAR), Icon::Star, color);
    }
}

/// The most of a message's sentence laid out: it may be the server's own words, of any length.
const MESSAGE_CHARS: usize = 400;
const MESSAGE_LINES: u16 = 4;

/// `body` cut to [`MESSAGE_CHARS`].
fn clipped(body: &str) -> &str {
    body.char_indices().nth(MESSAGE_CHARS).map_or(body, |(end, _)| &body[..end])
}

/// A page-sized message (`MusicMessage`): at x 96, y 60, a title in `Tv.Title`, its sentence in
/// `Tv.Body` Muted 10 below (four lines at most), and one pill 32 below that, which takes the
/// first focus.
pub fn message(ui: &mut Ui, title: &str, body: &str, action: &str) -> Response {
    let width = theme::CANVAS_W - theme::GUTTER - theme::SAFE_X;
    let body = clipped(body);
    let mut y = 60.0;
    y += ui.text(Point::new(theme::GUTTER, y), title, &theme::TITLE, &TextOpts::wrap(width, 2), theme::fg()).h;
    y += 10.0;
    let opts = TextOpts::wrap(width, MESSAGE_LINES);
    y += ui.text(Point::new(theme::GUTTER, y), body, &theme::BODY, &opts, theme::muted()).h;
    y += 10.0 + 12.0 + 10.0;
    let id = ui.id("message");
    ui.initial_focus(id);
    Button::pill(action).show(ui, id, Point::new(theme::GUTTER, y))
}

/// What a page's list (an album's tracks, an artist's albums) shows.
pub enum ListState<'a> {
    /// Its skeleton: nothing came yet, or it is asked for again after Retry.
    Loading,
    /// Why it couldn't come, with Retry.
    Failed(&'a ApiError),
    /// What came, saved or fresh.
    Ready,
}

/// What `list` shows. Android keeps a list that failed loading for good; here it says why and
/// offers Retry, rather than calling it empty.
pub fn list_state(list: &Resource<ItemList>) -> ListState<'_> {
    match (list.value(), list.error()) {
        (Some(_), _) => ListState::Ready,
        (None, Some(e)) if !list.asking() => ListState::Failed(e),
        _ => ListState::Loading,
    }
}

/// A list that couldn't come, in its place at `at`: why, in `Tv.Body` Muted (three lines at
/// most), and Retry 12 below.
pub fn list_failure(ui: &mut Ui, at: Point, width: f32, body: &str) -> Response {
    let h = ui.text(at, clipped(body), &theme::BODY, &TextOpts::wrap(width, 3), theme::muted()).h;
    Button::pill(pley_i18n::t!("music.actions.retry")).show(ui, ui.id("retry"), Point::new(at.x, at.y + h + 12.0))
}

#[cfg(test)]
mod tests {
    use pley_base::{Cmd, ImageId};
    use pley_ui::testing::{Frame, Harness};

    use super::*;

    const WELL: Rect = Rect::new(0.0, 0.0, 300.0, 300.0);

    fn cover(url: &str) -> Cover {
        let art = if url.is_empty() { Vec::new() } else { vec![ImageRequest::new(url, 600)] };
        Cover { art, seed: "Album".into(), mark: MarkGlyph::Music }
    }

    /// The pictures drawn, from the back, each with how far in it is.
    fn pictures(f: &Frame) -> Vec<(ImageId, f32)> {
        let (mut out, mut around) = (Vec::new(), vec![1.0]);
        for c in &f.list.cmds {
            match c {
                Cmd::PushOpacity(o) => around.push(around[around.len() - 1] * o),
                Cmd::PopOpacity => drop(around.pop()),
                Cmd::Image { image, opacity, .. } => out.push((*image, opacity * around[around.len() - 1])),
                _ => {}
            }
        }
        out
    }

    /// Whether a placeholder's gradient is drawn.
    fn placeholder_shows(f: &Frame) -> bool {
        f.list.cmds.iter().any(|c| matches!(c, Cmd::Quad { .. }))
    }

    #[test]
    fn a_cover_stays_until_the_next_one_has_faded_in_over_it() {
        let mut h = Harness::new();
        let mut covers = Covers::default();
        let first = h.images.ready("a", 600, 600, -10.0);
        let mut wanted = cover("a");
        macro_rules! after {
            ($secs:expr) => {{
                let mut draw = |ui: &mut Ui| {
                    covers.show(ui, Id::new("covers"), &wanted);
                    cover_well(ui, WELL, &covers, 8.0);
                };
                h.wait($secs, &mut draw);
                h.idle(&mut draw)
            }};
        }
        assert_eq!(pictures(&after!(0.0)), [(first, 1.0)], "the first cover shows as any picture does");

        // The next one loads: the first stays, and nothing else is drawn.
        wanted = cover("b");
        let f = after!(0.5);
        assert_eq!(pictures(&f), [(first, 1.0)]);
        assert!(!placeholder_shows(&f), "an empty box showed between two covers");
        // It has come: it fades in over the first.
        let second = h.images.ready("b", 600, 600, h.time());
        after!(0.0);
        let f = after!(0.1);
        let shown = pictures(&f);
        assert_eq!(shown[0], (first, 1.0));
        assert!(shown[1].0 == second && shown[1].1 > 0.0 && shown[1].1 < 1.0, "{shown:?}");
        assert!(!placeholder_shows(&f), "a placeholder showed through the fade");
        assert_eq!(pictures(&after!(0.5)), [(second, 1.0)]);

        // One that can't be had gives way to its placeholder.
        wanted = cover("c");
        h.images.fail("c");
        after!(0.0);
        let f = after!(0.5);
        assert!(pictures(&f).is_empty() && placeholder_shows(&f), "the cover of the track before stayed");
        // And a track without a cover to its own, at once.
        wanted = cover("a");
        after!(0.0);
        assert_eq!(pictures(&after!(0.5)), [(first, 1.0)]);
        wanted = cover("");
        let f = after!(0.0);
        assert!(pictures(&f).is_empty() && placeholder_shows(&f));
        // The next without one has a placeholder of its own.
        wanted.seed = "another".into();
        after!(0.0);
        assert_eq!(covers.top.as_ref(), Some(&wanted), "the track before kept its placeholder");
    }

    #[test]
    fn with_reduce_motion_the_next_cover_takes_the_place_of_the_last() {
        let mut h = Harness::new();
        h.state.set_reduced_motion(true);
        let mut covers = Covers::default();
        let first = h.images.ready("a", 600, 600, -10.0);
        let second = h.images.ready("b", 600, 600, 0.0);
        for (url, id) in [("a", first), ("b", second)] {
            let f = h.idle(&mut |ui| {
                covers.show(ui, Id::new("covers"), &cover(url));
                cover_well(ui, WELL, &covers, 8.0);
            });
            assert_eq!(pictures(&f), [(id, 1.0)]);
        }
    }
}

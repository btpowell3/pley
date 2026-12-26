//! Now Playing (`TvNowPlayingScreen.kt`; the TV app's `NowPlayingScreen`): the album art faint
//! behind the page; the cover; the title, "Artist · Album" and a status line; the scrubber with
//! its times; Shuffle, Previous, Play/Pause, Next and Repeat; and the queue, "Up next". A book has
//! the chapter playing for its title, and back 15 seconds, Previous, Play/Pause, Next, forward 30
//! and Speed, as audiobook apps do. As the track changes, the cover stays until the next one fades
//! in over it ([`Covers`]), and the title and the line under it give way to the next track's
//! ([`Words`]).
//! Focus starts on Play/Pause. The scrubber takes Left and Right (10 s) and OK (play or pause);
//! the remote's media keys work anywhere on the page. On an Xbox the music plays on when the page
//! is left; on an LG TV it stops (the shell's `apply`).
//! The shell dims the page after two minutes without a key, as Android's does.

use std::hash::{Hash, Hasher};

use pley_base::{Icon, Key, Point, Rect, Size, TextOpts};
use pley_core::format::format_clock;
use pley_core::model::ItemSummary;
use pley_i18n::t;
use pley_kit::{RoundButton, SCROLL, TrackLine, backdrop_px, look};
use pley_player::music::Repeat;
use pley_player::speed::speed_value;
use pley_shell::{AppCx, Chrome, Screen};
use pley_ui::theme::focus::{self, ControlLook};
use pley_ui::theme::{self, radius};
use pley_ui::{Dir, Dirs, Easing, Edge, FocusOpts, Group, Id, Motion, Ui, nudge};

use crate::pages::{self, QUEUE_LINE, QUEUE_PITCH, SEEK_STEP_MS};
use crate::player::{self, MusicPlayer};
use crate::widgets::{Cover, Covers, FAINT_ART_PX, cover_well, faint_covers, message, register};

/// The cover: 300 dp at (96, 58), 8 dp corners; the column 32 dp to its right, to the safe edge.
const ART: Rect = Rect::new(theme::GUTTER, 58.0, 300.0, 300.0);
const COLUMN_X: f32 = theme::GUTTER + 300.0 + 32.0;
const COLUMN_W: f32 = theme::CANVAS_W - theme::SAFE_X - COLUMN_X;
/// The faint art's alpha on Now Playing.
const FAINT: f32 = 0.2;
/// The status line's box and the text's place in it.
const STATUS_HEIGHT: f32 = 22.0;
/// The scrubber: a 24 dp box with a 4 dp track through its middle; the thumb 10 dp, 12 focused,
/// with a 2 dp AccentBright ring 1 dp clear of it.
const SCRUB_HEIGHT: f32 = 24.0;
const SCRUB_TRACK: f32 = 4.0;
const THUMB: f32 = 10.0;
const THUMB_FOCUSED: f32 = 12.0;
const RING_GAP: f32 = 1.0;
const RING: f32 = 2.0;
/// The controls' row: Play/Pause and the round buttons' labels; the round buttons 16 apart, as far
/// down as puts their middles at its middle (`BESIDE_PLAY`).
const CONTROLS_HEIGHT: f32 = PLAY + theme::BUTTON_LABEL_ROOM;
const CONTROLS_GAP: f32 = 16.0;
const ROUND_DROP: f32 = (PLAY - theme::BUTTON_HEIGHT) / 2.0;
/// Between the cover and a button's label.
const COVER_GAP: f32 = 4.0;
const PLAY: f32 = 56.0;
const PLAY_GLYPH: f32 = 28.0;
/// Queue lines drawn beyond the box's edges.
const QUEUE_OVERSCAN: usize = 3;
/// How far from the line focused last frame the focused line is looked for first.
const FOCUS_NEAR: usize = 3;

/// Play/Pause: Fg 15 %, Accent and OnAccent focused at 1.08, AccentBright pressed.
fn play_look() -> ControlLook {
    ControlLook {
        fill: theme::alpha(theme::fg(), 0.15),
        content: theme::fg(),
        edge: None,
        focus_fill: theme::accent(),
        focus_content: theme::on_accent(),
        pressed_fill: theme::accent_bright(),
        focus_scale: focus::round().focus_scale,
    }
}

/// What the page shows of a track that changes only with the track, or a book's chapter.
struct TrackArt {
    key: TrackKey,
    faint: Cover,
    cover: Cover,
    title: String,
    byline: String,
}

/// The track, the chapter playing (and whether the chapters are read), and the pictures' widths.
type TrackKey = (i64, Option<usize>, u32, u32);

impl TrackArt {
    fn new(cx: &AppCx, track: &ItemSummary, (title, byline): (String, String), key: TrackKey) -> TrackArt {
        let cover = pages::cover_of(track);
        let mark = track.kind.mark_glyph();
        let at = |w: u32, seed: String| Cover {
            art: cover.as_deref().and_then(|p| cx.image(p, w)).into_iter().collect(),
            seed,
            mark,
        };
        TrackArt {
            key,
            faint: at(key.2, title.clone()),
            // The album picks the placeholder's gradient, else the title.
            cover: at(key.3, track.parent_title.clone().unwrap_or_else(|| track.title.clone())),
            title,
            byline,
        }
    }
}

/// How the words change with the track (`TrackChange.kt`): the last one's fade out while the next
/// one's come in from the side it is on in the queue, a tenth of their width; the rest of the
/// column follows the title's height. In place with Reduce motion.
const WORDS_OUT: f32 = 0.140;
const WORDS_IN: f32 = 0.260;
const WORDS_CHANGE: Motion = Motion::new(WORDS_OUT / 2.0 + WORDS_IN, Easing::LINEAR);
const WORDS_SLIDE: f32 = COLUMN_W / 10.0;

/// Where a change of words is `at` seconds in: how far the last words are out and the next ones in,
/// each with its opacity and the share of [`WORDS_SLIDE`] left to go.
fn change_at(at: f32) -> ((f32, f32), (f32, f32)) {
    let out = (at / WORDS_OUT).clamp(0.0, 1.0);
    let slid = (at / WORDS_IN).clamp(0.0, 1.0);
    let seen = ((at - WORDS_OUT / 2.0) / WORDS_IN).clamp(0.0, 1.0);
    ((1.0 - out, out.powi(3)), (seen, (1.0 - slid).powi(3)))
}

/// The title and the line under it, giving way to the next track's.
#[derive(Default)]
struct Words {
    now: Option<(String, String)>,
    /// The words before, while they leave.
    last: Option<(String, String)>,
    /// Where the track (or the chapter) is in the queue: the next one's words come from its side.
    place: (usize, usize),
    forward: bool,
    changes: u32,
}

impl Words {
    /// Draws the words of what is at `place` of the queue from `at` down; the height they take.
    fn show(&mut self, ui: &mut Ui, id: Id, at: Point, place: (usize, usize), title: &str, byline: &str) -> f32 {
        if self.now.as_ref().is_none_or(|(t, b)| t != title || b != byline) {
            self.last = self.now.replace((title.to_owned(), byline.to_owned()));
            // Words that change where they are (a book's chapters come) change in place.
            if self.last.is_none() || self.place == place {
                self.last = None;
            } else {
                self.forward = place >= self.place;
                self.changes = self.changes.wrapping_add(1);
            }
        }
        self.place = place;
        let done = match &self.last {
            Some(_) => ui.animate_from(id.with(("words", self.changes)), 0.0, 1.0, WORDS_CHANGE),
            None => 1.0,
        };
        if done >= 1.0 {
            self.last = None;
        }
        let ((out, left), (seen, to_go)) = change_at(done * WORDS_CHANGE.duration);
        let side = if self.forward { WORDS_SLIDE } else { -WORDS_SLIDE };
        let before = self.last.as_ref().map(|last| {
            ui.opacity(out, |ui| ui.translate(Point::new(-side * left, 0.0), |ui| draw_words(ui, at, last)))
        });
        let Some(now) = &self.now else { return 0.0 };
        let height = ui.opacity(seen, |ui| ui.translate(Point::new(side * to_go, 0.0), |ui| draw_words(ui, at, now)));
        before.map_or(height, |before| height + (before - height) * to_go)
    }
}

/// The title, up to two lines, and the line under it; the height they take.
fn draw_words(ui: &mut Ui, at: Point, (title, byline): &(String, String)) -> f32 {
    let title_opts = TextOpts::wrap(COLUMN_W, 2).balanced();
    let y = ui.text(at, title, &theme::PAGE_TITLE, &title_opts, theme::fg()).h + 4.0;
    let line = Point::new(at.x, at.y + y);
    ui.text(line, byline, &theme::BODY_LARGE, &TextOpts::line(COLUMN_W), theme::muted());
    y + theme::BODY_LARGE.line_height
}

/// What a queue line says, worked out once per queue.
struct QueueText {
    byline: String,
    length: String,
    number: String,
}

/// The Now Playing page.
#[derive(Default)]
pub struct NowPlayingScreen {
    art: Option<TrackArt>,
    faint: Covers,
    cover: Covers,
    words: Words,
    queue: Vec<QueueText>,
    /// The music's version the queue's texts were checked at, and the queue they were made for.
    queue_version: Option<u64>,
    queue_key: u64,
    /// Where the queue is heading: how far its lines are moved up.
    queue_shift: f32,
    /// The track playing and the queue the queue was last brought to: it moves to the track
    /// playing only when that changes (Android's `LaunchedEffect(current)`).
    queue_at: Option<(usize, u64)>,
    /// The queue's line focused last frame.
    queue_focus: Option<usize>,
    /// The times under the scrubber, for the whole seconds they show.
    times: Option<((i64, i64), String, String)>,
}

impl NowPlayingScreen {
    /// The page.
    pub fn new() -> NowPlayingScreen {
        NowPlayingScreen::default()
    }

    fn queue_texts(&mut self, version: u64, list: &[ItemSummary]) {
        if self.queue_version == Some(version) {
            return;
        }
        self.queue_version = Some(version);
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for t in list {
            t.id.hash(&mut h);
        }
        let key = h.finish();
        if key == self.queue_key && self.queue.len() == list.len() {
            return;
        }
        self.queue_key = key;
        self.queue = list
            .iter()
            .enumerate()
            .map(|(i, t)| QueueText {
                byline: pages::byline(t),
                length: pages::track_length(t),
                number: (i + 1).to_string(),
            })
            .collect();
    }

    fn times(&mut self, position: i64, duration: i64) -> (&str, &str) {
        let left = (duration - position).max(0);
        let key = (position / 1000, left / 1000);
        if self.times.as_ref().is_none_or(|t| t.0 != key) {
            self.times = Some((key, format_clock(Some(position)), format!("−{}", format_clock(Some(left)))));
        }
        let (_, played, left) = self.times.as_ref().expect("the times were just made");
        (played, left)
    }
}

impl Screen for NowPlayingScreen {
    fn ui(&mut self, ui: &mut Ui, cx: &mut AppCx) {
        let Some((id, chapter)) = player::music(cx).and_then(|m| m.now_playing()).map(|n| (n.track.id, n.chapter))
        else {
            let (title, body) = (t!("music.nowPlaying.nothingTitle"), t!("music.nowPlaying.nothingBody"));
            if message(ui, title, body, t!("music.actions.back")).activated {
                cx.back();
            }
            return;
        };
        let key = (id, chapter, backdrop_px(ui).min(FAINT_ART_PX), ui.image_px(ART.w));
        if self.art.as_ref().is_none_or(|a| a.key != key) {
            let shown = player::music(cx)
                .and_then(|m| m.now_playing().map(|n| (n.track.clone(), pages::words(&n.track, m.chapter()))));
            self.art = shown.map(|(track, words)| TrackArt::new(cx, &track, words, key));
        }
        let Some(m) = player::music(cx) else { return };
        let Some(n) = m.now_playing() else { return };
        let (index, playing) = (n.index, n.playing);
        self.queue_texts(m.version(), m.list());
        let Some(art) = self.art.take() else { return };

        let changing = ui.id("change");
        self.faint.show(ui, changing.with("faint"), &art.faint);
        faint_covers(ui, &self.faint, FAINT);
        self.cover.show(ui, changing.with("cover"), &art.cover);
        cover_well(ui, ART, &self.cover, radius::DIALOG);

        // The title, the byline and the status line.
        let x = COLUMN_X;
        let mut y = ART.y;
        let place = (index, chapter.unwrap_or(0));
        y += self.words.show(ui, changing, Point::new(x, y), place, &art.title, &art.byline);
        let (status, failed) = m.status();
        if !status.is_empty() {
            let color = if failed { theme::danger() } else { theme::subtle() };
            ui.text(Point::new(x, y + 4.0), &status, &theme::CAPTION, &TextOpts::line(COLUMN_W), color);
        }
        y += STATUS_HEIGHT + 14.0;
        self.art = Some(art);

        // The scrubber and its times.
        let (position, duration, buffered) = (m.position_ms(), m.duration_ms(), m.buffered_ms());
        let scrub = Rect::new(x, y, COLUMN_W, SCRUB_HEIGHT);
        let id = ui.id("scrubber");
        let r = register(ui, id, scrub, FocusOpts::default().takes(Dirs::HORIZONTAL).click_at());
        if r.focused {
            let mut to = None;
            for k in ui.keys().iter().filter(|k| k.pressed) {
                let step = match k.key {
                    Key::Left => -SEEK_STEP_MS,
                    Key::Right => SEEK_STEP_MS,
                    _ => continue,
                };
                to = Some(pages::seek_target(to.unwrap_or(position), step, duration));
            }
            if let Some(to) = to {
                m.seek_to(to);
            }
        }
        if r.activated {
            match r.pointer.filter(|_| r.clicked && duration > 0) {
                // The Magic Remote's click seeks where it points.
                Some(p) => m.seek_to((((p.x - scrub.x) / scrub.w).clamp(0.0, 1.0) as f64 * duration as f64) as i64),
                None => m.toggle(),
            }
        }
        let p = look::focus_progress(ui, id, r.focused);
        scrubber(ui, scrub, position, duration, buffered, p);
        y += SCRUB_HEIGHT + 4.0;
        let (played, left) = self.times(position, duration);
        ui.text(Point::new(x, y), played, &theme::CAPTION, &TextOpts::default(), theme::fg());
        let w = ui.measure(left, &theme::CAPTION, &TextOpts::default()).w;
        ui.text(Point::new(scrub.right() - w, y), left, &theme::CAPTION, &TextOpts::default(), theme::fg());
        y += theme::CAPTION.line_height + 16.0;

        controls(ui, m, Point::new(x, y));
        y += CONTROLS_HEIGHT;

        // The queue.
        if m.list().len() > 1 {
            let up_next = t!("music.nowPlaying.upNext");
            ui.text(Point::new(x + 12.0, y), up_next, &theme::LABEL, &TextOpts::line(COLUMN_W), theme::subtle());
            y += theme::LABEL.line_height + 4.0;
            let view = Rect::new(x, y, COLUMN_W, (theme::CANVAS_H - y).max(QUEUE_PITCH));
            if let Some(i) = self.queue(ui, view, m, index, playing) {
                m.jump_to(i);
            }
        }

        if playing {
            ui.repaint_after(pages::next_second(position));
        }
    }

    fn chrome(&self) -> Chrome {
        Chrome::Rail
    }
}

impl NowPlayingScreen {
    /// The line of the queue `id` holding focus: looked for around last frame's (or the track
    /// playing) first, so a long queue isn't searched every frame.
    fn focused_line(&self, ui: &Ui, id: Id, n: usize, current: usize) -> Option<usize> {
        let f = ui.focused().filter(|_| ui.focused_in(id).is_some())?;
        let last = self.queue_focus.unwrap_or(current).min(n.saturating_sub(1));
        let near = last.saturating_sub(FOCUS_NEAR)..(last + FOCUS_NEAR + 1).min(n);
        near.clone()
            .find(|&i| id.with(i) == f)
            .or_else(|| (0..n).filter(|i| !near.contains(i)).find(|&i| id.with(i) == f))
    }

    /// The queue in `view`: lines at a fixed pitch, only those near the box drawn, so a queue of
    /// hundreds moves as one of ten does. The line OK picked.
    fn queue(&mut self, ui: &mut Ui, view: Rect, m: &MusicPlayer, index: usize, playing: bool) -> Option<usize> {
        let list = m.list();
        let id = ui.id("queue");
        let n = list.len();
        let max = pages::queue_max(n, view.h);
        let focused = self.focused_line(ui, id, n, index);
        self.queue_focus = focused;
        self.queue_shift = match focused {
            // The pointer leaves the queue where it is, but for a line cut off.
            Some(f) if ui.pointer_mode() => {
                let lo = f as f32 * QUEUE_PITCH;
                nudge(self.queue_shift, lo, lo + QUEUE_LINE, 0.0, view.h, 0.0, max)
            }
            Some(f) => pages::queue_shift(f, n, view.h, true),
            None if self.queue_at != Some((index, self.queue_key)) => pages::queue_shift(index, n, view.h, false),
            None => self.queue_shift.min(max),
        };
        self.queue_at = Some((index, self.queue_key));
        let shown = ui.animate(id.with("scroll"), self.queue_shift, SCROLL);

        let first = ((shown / QUEUE_PITCH).floor() as usize).saturating_sub(QUEUE_OVERSCAN);
        let past = (first + (view.h / QUEUE_PITCH).ceil() as usize + 2 * QUEUE_OVERSCAN + 1).min(n);
        let around = focused.map_or(first..first, |f| f.saturating_sub(1)..(f + 2).min(n));
        // Coming back down lands on the line focused last, as Android's `focusRestorer` does, when
        // it is still drawn; else on the track playing.
        let mut group = Group::column();
        let remembered = ui.remembered(id).is_some_and(|r| (first..past).any(|i| id.with(i) == r));
        if !remembered {
            group = group.enter_at(id.with(index.min(n - 1)));
        }
        let mut picked = None;
        ui.clip(view, |ui| {
            ui.group(id, group, |ui| {
                let lines = (first..past).chain(around.filter(|i| *i < first || *i >= past));
                for i in lines {
                    let (t, text) = (&list[i], &self.queue[i]);
                    let rect = Rect::new(view.x, view.y + i as f32 * QUEUE_PITCH - shown, view.w, QUEUE_LINE);
                    let line = TrackLine {
                        number: &text.number,
                        title: &t.title,
                        subtitle: (!text.byline.is_empty()).then_some(text.byline.as_str()),
                        duration: &text.length,
                        current: i == index,
                        playing: i == index && playing,
                        highlighted: false,
                        ..TrackLine::default()
                    };
                    if line.show(ui, id.with(i), rect).activated {
                        picked = Some(i);
                    }
                }
            });
        });
        picked
    }
}

/// The controls, from `at`: Shuffle, Previous, Play/Pause, Next and Repeat; for a book, back 15
/// seconds, Previous, Play/Pause, Next, forward 30 and Speed, each OK taking it to the next speed.
fn controls(ui: &mut Ui, m: &mut MusicPlayer, at: Point) {
    let Some(n) = m.now_playing() else { return };
    let (shuffle, repeat, has_next) = (n.shuffle, n.repeat, n.has_next);
    let (book, pause) = (m.book(), m.shows_pause());
    let row = Group::row().edge(Dir::Left, Edge::Out).edge(Dir::Right, Edge::Stop);
    ui.group(ui.id("controls"), row, |ui| {
        let mut x = at.x;
        let mut round = |ui: &mut Ui, key: &str, b: RoundButton, wide: f32| {
            // The first one's label, longer in some languages, would run over the cover.
            let b = b.on_art(true).label_from(ART.right() + COVER_GAP);
            let r = b.show(ui, ui.id(key), Point::new(x, at.y + ROUND_DROP));
            x += b.size().w + CONTROLS_GAP + wide;
            r.activated
        };
        if book {
            if round(ui, "back", RoundButton::new(Icon::RotateCcw, t!("book.player.back")), 0.0) {
                m.back();
            }
        } else {
            let label = if shuffle { t!("music.actions.shuffleOff") } else { t!("music.actions.shuffle") };
            if round(ui, "shuffle", RoundButton::new(Icon::Shuffle, label).on(shuffle), 0.0) {
                m.set_shuffle(!shuffle);
            }
        }
        // Play/Pause has the room after Previous.
        let previous = RoundButton::new(Icon::SkipBack, t!("music.actions.previous"));
        if round(ui, "previous", previous, PLAY + CONTROLS_GAP) {
            m.previous();
        }
        let play = ui.id("play");
        ui.initial_focus(play);
        let beside = 2.0 * (previous.size().w + CONTROLS_GAP);
        if play_pause(ui, play, Rect::new(at.x + beside, at.y, PLAY, PLAY), pause) {
            m.toggle();
        }
        let next = RoundButton::new(Icon::SkipForward, t!("music.actions.next")).enabled(has_next);
        if round(ui, "next", next, 0.0) {
            m.next();
        }
        if book {
            if round(ui, "forward", RoundButton::new(Icon::RotateCw, t!("book.player.forward")), 0.0) {
                m.forward();
            }
            let label = t!("book.player.speedValue", speed = speed_value(m.book_speed()));
            if round(ui, "speed", RoundButton::new(Icon::Gauge, &label), 0.0) {
                m.next_speed();
            }
        } else {
            // Named for what OK does: the queue repeats, then the track, then nothing.
            let label = match repeat {
                Repeat::Off => t!("music.actions.repeat"),
                Repeat::All => t!("music.actions.repeatOne"),
                Repeat::One => t!("music.actions.repeatOff"),
            };
            let icon = if repeat == Repeat::One { Icon::Repeat1 } else { Icon::Repeat };
            if round(ui, "repeat", RoundButton::new(icon, label).on(repeat != Repeat::Off), 0.0) {
                m.set_repeat(repeat.after());
            }
        }
    });
}

/// The scrubber in `rect`: the track (Fg 25 %), what is loaded (Fg 45 %) and what played (Accent),
/// and the thumb, growing with `focus` (0 to 1) and ringed while focused.
fn scrubber(ui: &mut Ui, rect: Rect, position: i64, duration: i64, buffered: i64, focus: f32) {
    let fraction = |ms: i64| if duration > 0 { (ms as f32 / duration as f32).clamp(0.0, 1.0) } else { 0.0 };
    let track = Rect::new(rect.x, rect.center().y - SCRUB_TRACK / 2.0, rect.w, SCRUB_TRACK);
    let corner = SCRUB_TRACK / 2.0;
    ui.fill(track, theme::alpha(theme::fg(), 0.25), corner);
    let loaded = fraction(buffered);
    if loaded > 0.0 {
        ui.fill(Rect::new(track.x, track.y, track.w * loaded, track.h), theme::alpha(theme::fg(), 0.45), corner);
    }
    let played = fraction(position);
    if played > 0.0 {
        ui.fill(Rect::new(track.x, track.y, track.w * played, track.h), theme::accent(), corner);
    }
    let side = THUMB + (THUMB_FOCUSED - THUMB) * focus;
    let cx = (track.x + track.w * played).clamp(track.x + side / 2.0, track.right() - side / 2.0);
    let centre = Point::new(cx, track.center().y);
    let thumb = Rect::from_origin_size(Point::new(centre.x - side / 2.0, centre.y - side / 2.0), Size::new(side, side));
    ui.fill(thumb, theme::fg(), side / 2.0);
    if focus > 0.0 {
        let reach = THUMB_FOCUSED / 2.0 + RING_GAP + RING / 2.0;
        let ring = Rect::new(centre.x - reach, centre.y - reach, reach * 2.0, reach * 2.0);
        ui.stroke(ring, theme::accent_bright().alpha(focus), reach, RING);
    }
}

/// Play/Pause: a 56 dp circle with a 28 dp glyph (`PlayPause`); true when selected.
fn play_pause(ui: &mut Ui, id: Id, rect: Rect, pause: bool) -> bool {
    // Audio Guidance names it by what it does, as the round buttons beside it are named by their
    // labels.
    ui.name(id, || if pause { t!("music.actions.pause") } else { t!("music.actions.play") }.to_string());
    let r = register(ui, id, rect, FocusOpts::default());
    let s = look::shade(ui, &play_look(), &r);
    ui.transform(Point::ZERO, s.scale, rect.center(), |ui| {
        ui.fill(rect, s.fill, rect.w / 2.0);
        let glyph = rect.place(Size::new(PLAY_GLYPH, PLAY_GLYPH), 0.5, 0.5);
        ui.icon(glyph, if pause { Icon::Pause } else { Icon::Play }, s.content);
    });
    r.activated
}

#[cfg(test)]
mod tests {
    use pley_base::Cmd;
    use pley_ui::testing::Harness;

    use super::*;

    /// The titles drawn and where along x, `secs` into the change to `title`.
    fn drawn(h: &mut Harness, words: &mut Words, secs: f64, place: (usize, usize), title: &str) -> Vec<(String, f32)> {
        let mut draw = |ui: &mut Ui| {
            words.show(ui, Id::new("words"), Point::new(COLUMN_X, 58.0), place, title, "Artist");
        };
        h.idle(&mut draw);
        h.wait(secs, &mut draw);
        let f = h.idle(&mut draw);
        let (mut titles, mut moved) = (Vec::new(), 0.0);
        for c in &f.list.cmds {
            match c {
                Cmd::PushTransform { offset, .. } => moved = offset.x,
                Cmd::PopTransform => moved = 0.0,
                Cmd::Text { layout, origin, .. } if *layout.text != *"Artist" => {
                    titles.push((layout.text.to_string(), origin.x + moved));
                }
                _ => {}
            }
        }
        titles
    }

    #[test]
    fn the_next_tracks_words_come_in_from_its_side() {
        let (mut h, mut words) = (Harness::new(), Words::default());
        let at = |name: &str| (name.to_string(), COLUMN_X);
        assert_eq!(drawn(&mut h, &mut words, 0.0, (0, 0), "One"), [at("One")], "the first words are just there");

        // On to the next: the last one's leave to the left as the next one's come from the right.
        let on = drawn(&mut h, &mut words, 0.1, (1, 0), "Two");
        assert_eq!(on.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(), ["One", "Two"]);
        assert!(on[0].1 < COLUMN_X && on[1].1 > COLUMN_X, "{on:?}");
        assert_eq!(drawn(&mut h, &mut words, 0.5, (1, 0), "Two"), [at("Two")]);
        // Back: the other way.
        let back = drawn(&mut h, &mut words, 0.1, (0, 0), "One");
        assert!(back[0].1 > COLUMN_X && back[1].1 < COLUMN_X, "{back:?}");
        assert_eq!(drawn(&mut h, &mut words, 0.5, (0, 0), "One"), [at("One")]);

        // Words that change where they are change in place, and so does everything with Reduce motion.
        assert_eq!(drawn(&mut h, &mut words, 0.1, (0, 0), "One (live)"), [at("One (live)")]);
        h.state.set_reduced_motion(true);
        assert_eq!(drawn(&mut h, &mut words, 0.0, (1, 0), "Two"), [at("Two")]);
    }
}

//! The frame-rate counter (Settings → Diagnostics → Show frame rate; Android's `FrameRate.kt`): a
//! small box at the top right, over everything, that says every half second while something moves
//! how many frames a second were drawn, how long the longest took and how many were late. The log
//! says the same with the page they were drawn on. Off, it measures and draws nothing.

use pley_base::{Color, Family, Point, Rect, TextOpts, TextStyle, Weight};
use pley_ui::{Ui, theme};

/// How often the counter says something while things move, in seconds.
const WINDOW: f64 = 0.5;
/// At most this many frames in a window is a screen at rest (a cursor's blink): no frame rate.
const MIN_FRAMES: usize = 2;
/// The time a frame has, in seconds: the display shows 60 a second.
const BUDGET: f64 = 1.0 / 60.0;
/// A frame that comes this many budgets after the one before it missed a refresh, whatever its own
/// work took: the GPU was still drawing.
const LATE_AFTER: f64 = 1.5;

/// The box's words: figures keep their place as they change.
const FIGURES: TextStyle = TextStyle {
    family: Family::Mono,
    size: 12.0,
    line_height: 16.0,
    weight: Weight::Medium,
    italic: false,
    tracking: 0.0,
};

/// One window's frames.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Reading {
    frames: usize,
    fps: u32,
    /// The longest a frame's work took, in ms.
    longest: f64,
    late: usize,
}

impl Reading {
    /// The box's text; its units are the same in every language.
    fn label(&self) -> String {
        format!("{} fps  {:.1} ms  {} late", self.fps, self.longest, self.late)
    }

    /// The log's line.
    fn line(&self) -> String {
        format!("fps={} longest={:.1} missed={}", self.fps, self.longest, self.late)
    }

    /// Green with none late, amber with a few (less than one in four), red with more. They are
    /// the counter's own on its own black, not the theme's.
    fn color(&self) -> Color {
        if self.late == 0 {
            Color::rgb(0x4ADE80)
        } else if self.late * 4 < self.frames {
            Color::rgb(0xFBBF24)
        } else {
            Color::rgb(0xF87171)
        }
    }
}

/// Counts frames and draws what they add up to.
#[derive(Default)]
pub struct FrameRate {
    /// When the window's first frame was shown; none while nothing moves.
    since: Option<f64>,
    frames: usize,
    longest: f64,
    late: usize,
    /// How long things moved in the window: the times between frames drawn one after another.
    moving: f64,
    intervals: usize,
    /// When the last frame was shown, if it asked for the next at once.
    moved_at: Option<f64>,
    reading: Option<Reading>,
}

impl FrameRate {
    /// A frame shown at `shown` whose work took `work` seconds; `more`: something still moves, so
    /// the next comes at once. One that nothing moves in (a move that snaps, the box's own new
    /// words) starts no window.
    pub fn add(&mut self, shown: f64, work: f64, more: bool) {
        let before = std::mem::replace(&mut self.moved_at, more.then_some(shown));
        if self.since.is_none() {
            if !more {
                return;
            }
            self.since = Some(shown);
        }
        self.frames += 1;
        self.longest = self.longest.max(work);
        let interval = before.map(|b| shown - b);
        if let Some(i) = interval {
            self.moving += i;
            self.intervals += 1;
        }
        if work > BUDGET || interval.is_some_and(|i| i > BUDGET * LATE_AFTER) {
            self.late += 1;
        }
    }

    /// When the window ends and the box says what it held.
    pub fn due(&self) -> Option<f64> {
        self.since.map(|t| t + WINDOW)
    }

    /// Ends the window once its time is up, before the frame at `now` is drawn: the box then has
    /// its reading, and the log a line with `page`'s name.
    pub fn close(&mut self, now: f64, page: &str) {
        if self.due().is_none_or(|t| now < t) {
            return;
        }
        if self.frames > MIN_FRAMES && self.moving > 0.0 {
            let fps = (self.intervals as f64 / self.moving).round() as u32;
            let reading = Reading { frames: self.frames, fps, longest: self.longest * 1e3, late: self.late };
            log::info!("{} page={page}", reading.line());
            self.reading = Some(reading);
        }
        *self = FrameRate { reading: self.reading, moved_at: self.moved_at, ..FrameRate::default() };
    }

    /// Draws the box in the band above the safe area, where no page has anything.
    pub fn draw(&self, ui: &mut Ui) {
        let (text, color) = match &self.reading {
            Some(r) => (r.label(), r.color()),
            None => ("-- fps".into(), Color::WHITE),
        };
        let words = ui.layout(&text, &FIGURES, &TextOpts::line(400.0));
        let (w, h) = (words.size.w + 16.0, FIGURES.line_height + 6.0);
        let at = Rect::new(theme::CANVAS_W - theme::SAFE_X - w, 3.0, w, h);
        ui.fill(at, Color::BLACK.alpha(0.7), theme::radius::CONTROL);
        ui.draw_text(Point::new(at.x + 8.0, at.y + 3.0), words, color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_base::Cmd;
    use pley_ui::testing::Harness;

    /// `n` frames from `at`, one every `every` seconds, each of `work` seconds.
    fn frames(rate: &mut FrameRate, at: f64, n: usize, every: f64, work: f64) -> f64 {
        for i in 0..n {
            rate.add(at + i as f64 * every, work, true);
        }
        at + n as f64 * every
    }

    #[test]
    fn half_a_second_of_moving_gives_the_rate_the_longest_frame_and_the_late_ones() {
        let mut rate = FrameRate::default();
        let end = frames(&mut rate, 10.0, 30, BUDGET, 0.004);
        assert_eq!(rate.due(), Some(10.5));
        rate.close(10.4, "home");
        assert_eq!(rate.reading, None, "the window isn't over");
        rate.close(end, "home");
        let smooth = rate.reading.unwrap();
        assert_eq!((smooth.fps, smooth.late, smooth.label().as_str()), (60, 0, "60 fps  4.0 ms  0 late"));
        assert_eq!(smooth.line(), "fps=60 longest=4.0 missed=0");
        // The move ends; in the next, long work and a refresh missed whatever the work took are late.
        rate.add(end, 0.004, false);
        rate.add(20.0, 0.004, true);
        rate.add(20.0 + BUDGET, 0.0214, true);
        rate.add(20.0 + 3.0 * BUDGET, 0.004, true);
        rate.close(20.6, "home");
        let slow = rate.reading.unwrap();
        assert_eq!((slow.fps, slow.late, slow.label().as_str()), (40, 2, "40 fps  21.4 ms  2 late"));
    }

    #[test]
    fn a_short_move_counts_only_while_it_moves() {
        let mut rate = FrameRate::default();
        // 150 ms of a focus move, then nothing until the window ends.
        let end = frames(&mut rate, 1.0, 9, BUDGET, 0.003);
        rate.add(end, 0.003, false);
        rate.close(1.5, "library");
        assert_eq!(rate.reading.map(|r| (r.frames, r.fps)), Some((10, 60)));
    }

    #[test]
    fn a_screen_at_rest_has_no_rate_and_asks_for_no_frames() {
        let mut rate = FrameRate::default();
        rate.add(1.0, 0.03, false);
        assert_eq!(rate.due(), None);
        rate.add(2.0, 0.03, true);
        rate.add(2.1, 0.03, false);
        rate.close(2.5, "home");
        assert_eq!((rate.reading, rate.due()), (None, None));
    }

    #[test]
    fn the_color_says_how_many_were_late() {
        let of = |late| Reading { frames: 30, fps: 60, longest: 12.0, late }.color();
        assert_eq!((of(0), of(7), of(8)), (Color::rgb(0x4ADE80), Color::rgb(0xFBBF24), Color::rgb(0xF87171)));
    }

    #[test]
    fn the_box_sits_above_the_safe_area_at_the_right() {
        let frame = Harness::new().idle(&mut |ui| FrameRate::default().draw(ui));
        let Some(Cmd::Fill { rect, .. }) = frame.list.cmds.first() else { panic!("the box is drawn first") };
        assert!(rect.y >= 0.0 && rect.bottom() <= theme::SAFE_Y, "{rect:?}");
        assert_eq!(rect.right(), theme::CANVAS_W - theme::SAFE_X);
    }
}

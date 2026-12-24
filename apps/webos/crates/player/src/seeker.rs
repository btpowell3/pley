//! Seeking with the remote (the Samsung app's `Seeker`, the Android app's
//! `TvSeeker`): each press steps 10 s (media keys 30 s) from where the last
//! press left the target, and the seek happens once, when they settle, so a
//! few presses don't start the server's conversion again for each. A badge
//! sums the presses. A held key scrubs faster the longer it is held (from
//! 20×, doubling every 1.5 s, up to a whole video in 10 s). The scrub moves
//! with every frame rather than with each of the remote's repeats, which come
//! unevenly, so the scrubber glides. When the repeats stop and no key-up
//! comes, the key-up was lost: the scrub ends as though let go.
//!
//! The media keys' jumps go 400 ms after the last ([`SETTLE_MS`]). When Left
//! and Right go is each app's own ([`Seeker::release`]); OK seeks at once on
//! both:
//! - **Xbox**, as on Android TV: they wait for OK, and go by themselves 5 s
//!   after the last key, or after a scrub is let go ([`WAIT_MS`]).
//! - **LG**: 400 ms after the last is let go, a scrub as soon as it is. It is
//!   counted from there because the TV's remote starts repeating a held key
//!   about then, and unevenly.
//!
//! Time comes in (`now`, ms of the app's clock); the screen calls
//! [`Seeker::tick`] each frame and wakes at [`Seeker::next_due`].

use pley_base::{Product, product};
use pley_i18n::t;

/// A press of Left or Right.
pub const STEP_MS: i64 = 10_000;
/// A press of fast-forward or rewind.
pub const MEDIA_STEP_MS: i64 = 30_000;
/// Presses in a row seek once, this long after the last (LG's Left and Right, after it is let go).
pub const SETTLE_MS: i64 = 400;
/// Left and Right's seek goes by itself this long after the last press, waiting for OK until then
/// (on LG, only when the key is never seen let go).
pub const WAIT_MS: i64 = 5_000;
/// The badge goes this long after the last press.
pub const BADGE_MS: i64 = 600;
/// A frame counts at most this much time, so a late frame doesn't jump the scrub.
const MAX_FRAME_GAP_MS: i64 = 100;
/// A held key scrubs on this long after its last repeat; longer, and it was let go unsaid (its
/// key-up lost), so the scrub seeks.
const REPEAT_LAPSE_MS: i64 = 500;
/// The target stays this far before the end.
const END_MARGIN_MS: i64 = 1_000;

/// A held key's speed as it starts, in ms of video per ms held.
const HOLD_START_RATE: f64 = 20.0;
/// A held key's speed doubles this often.
const HOLD_DOUBLES_MS: f64 = 1_500.0;
/// The speed it stops at: at least this, or a whole video in [`FULL_SWEEP_MS`].
const HOLD_TOP_RATE: f64 = 300.0;
/// At its top speed, a whole video goes by in about this long.
const FULL_SWEEP_MS: f64 = 10_000.0;

/// Video ms scrubbed per ms held (`Seeker.RateAt`): smoothly faster the longer it's held, from 20×
/// doubling every 1.5 s, up to a top that grows with the video (300×, or a whole video in 10 s).
pub fn hold_rate(held_ms: i64, duration_ms: i64) -> f64 {
    let top = HOLD_TOP_RATE.max(duration_ms as f64 / FULL_SWEEP_MS);
    (HOLD_START_RATE * 2f64.powf(held_ms.max(0) as f64 / HOLD_DOUBLES_MS)).min(top)
}

/// The remote's seeking: a pending target, the badge and a held key's scrub.
#[derive(Clone, Debug, Default)]
pub struct Seeker {
    /// Where the next seek goes; none when none is pending.
    pub target: Option<i64>,
    /// The presses' sum in a row, for the badge; 0 hides it.
    pub badge_ms: i64,
    /// How far the presses of the pending seek go: a press after the badge went adds to them.
    asked_ms: i64,
    /// A key is held: the target scrubs.
    pub holding: bool,
    hold_start: i64,
    hold_direction: i64,
    last_repeat: i64,
    /// Where the scrub got to in time: it runs on from here each frame.
    scrubbed_to: i64,
    duration_ms: i64,
    settle_at: Option<i64>,
    badge_until: Option<i64>,
}

impl Seeker {
    fn clamp(ms: i64, duration_ms: i64) -> i64 {
        let top = if duration_ms > 0 { (duration_ms - END_MARGIN_MS).max(0) } else { i64::MAX };
        ms.clamp(0, top)
    }

    /// A press at `now`: one step (`direction` ±1) from the pending target, else from the playhead;
    /// the seek goes `wait_ms` after the last press ([`SETTLE_MS`], or [`WAIT_MS`] for a key whose
    /// [`Seeker::release`] says when) unless OK takes it sooner.
    pub fn press(&mut self, now: i64, direction: i64, step_ms: i64, wait_ms: i64, position_ms: i64, duration_ms: i64) {
        if self.target.is_none() && self.badge_until.is_none() {
            self.asked_ms = 0;
        }
        let from = self.target.unwrap_or(position_ms);
        self.target = Some(Self::clamp(from + direction * step_ms, duration_ms));
        self.asked_ms += direction * step_ms;
        self.badge_ms = self.asked_ms;
        self.settle_at = Some(now + wait_ms);
        self.badge_until = Some(now + BADGE_MS);
    }

    /// A repeat of a held key at `now`: no seek until it is let go. The scrub itself runs on
    /// with the frames ([`Seeker::tick`]).
    pub fn repeat(&mut self, now: i64, direction: i64, position_ms: i64, duration_ms: i64) {
        if !self.holding || self.hold_direction != direction {
            self.holding = true;
            self.hold_start = now;
            self.hold_direction = direction;
            self.scrubbed_to = now;
            self.badge_ms = 0;
            self.asked_ms = 0;
            self.badge_until = None;
            self.settle_at = None;
            self.target.get_or_insert(position_ms);
        }
        self.duration_ms = duration_ms;
        self.scrub(now);
        self.last_repeat = now;
    }

    /// Moves a held key's target on to `now`, at the rate for how long it has been held, and no
    /// further than [`REPEAT_LAPSE_MS`] after its last repeat.
    fn scrub(&mut self, now: i64) {
        let until = now.min(self.lapse_at());
        let mut at = self.scrubbed_to;
        while at < until {
            let step = (until - at).min(MAX_FRAME_GAP_MS);
            // The rate at the step's middle: the same distance however the frames fall.
            let advance = hold_rate(at + step / 2 - self.hold_start, self.duration_ms) * step as f64;
            let from = self.target.unwrap_or(0);
            self.target = Some(Self::clamp(from + (self.hold_direction as f64 * advance) as i64, self.duration_ms));
            at += step;
        }
        self.scrubbed_to = self.scrubbed_to.max(until);
    }

    /// When a held key's repeats have lapsed: its key-up was lost.
    fn lapse_at(&self) -> i64 {
        self.last_repeat.max(self.hold_start) + REPEAT_LAPSE_MS
    }

    /// Left or Right let go at `now`. On Xbox a scrub waits for OK where it got to, [`WAIT_MS`] from
    /// now at most, and a press goes on waiting as it did. On LG a scrub seeks at once, and a press
    /// [`SETTLE_MS`] later unless another comes. Whether a key was held.
    pub fn release(&mut self, now: i64) -> bool {
        let held = std::mem::take(&mut self.holding);
        let wait = match product() {
            Product::Xbox if held => WAIT_MS,
            Product::Xbox => return false,
            Product::Lg if held => 0,
            Product::Lg => SETTLE_MS,
        };
        self.settle_at = self.target.map(|_| now + wait);
        held
    }

    /// Forgets the pending seek (Back let it go, or Up Next or an error came).
    pub fn cancel(&mut self) {
        *self = Seeker::default();
    }

    /// Runs what is due at `now`: the seek to make, once its presses settled.
    pub fn tick(&mut self, now: i64) -> Option<i64> {
        if self.holding {
            self.scrub(now);
            if now >= self.lapse_at() {
                self.release(now);
            }
        }
        if self.badge_until.is_some_and(|t| now >= t) {
            self.badge_until = None;
            self.badge_ms = 0;
        }
        if self.settle_at.is_some_and(|t| now >= t) {
            return self.commit();
        }
        None
    }

    /// When [`Seeker::tick`] has something to do next.
    pub fn next_due(&self) -> Option<i64> {
        // A held key's scrub runs with every frame until its repeats lapse.
        if self.holding {
            return Some((self.scrubbed_to + 16).min(self.lapse_at()));
        }
        match (self.settle_at, self.badge_until) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Whether a seek is pending (the controls stay while it is).
    pub fn pending(&self) -> bool {
        self.target.is_some()
    }

    fn commit(&mut self) -> Option<i64> {
        self.settle_at = None;
        self.target.take()
    }
}

/// The badge's text: "−10 s", "+30 s".
pub fn badge_text(ms: i64) -> String {
    let s = (ms.abs() + 500) / 1000;
    if ms < 0 { t!("player.seek.back", seconds = s) } else { t!("player.seek.ahead", seconds = s) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pley_base::product::with_product;

    /// Moves `now` by `ms`, running what falls due on the way, as timers would.
    fn advance(s: &mut Seeker, now: &mut i64, ms: i64, seeks: &mut Vec<i64>) {
        let until = *now + ms;
        while let Some(due) = s.next_due().filter(|d| *d <= until) {
            *now = due.max(*now);
            if let Some(t) = s.tick(*now) {
                seeks.push(t);
            }
        }
        *now = until;
    }

    #[test]
    fn presses_add_up_and_seek_400_ms_after_the_last_is_let_go() {
        let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
        for _ in 0..3 {
            s.press(now, -1, STEP_MS, WAIT_MS, 600_000, 7_200_000);
            advance(&mut s, &mut now, 100, &mut seeks);
            assert!(!s.release(now), "a press, not a hold");
            advance(&mut s, &mut now, SETTLE_MS - 100, &mut seeks);
        }
        assert!(seeks.is_empty(), "presses in a row wait for the last");
        assert_eq!(s.badge_ms, -30_000);
        assert_eq!(badge_text(s.badge_ms), "−30 s");
        assert_eq!(s.target, Some(570_000), "the scrubber shows where it goes");
        advance(&mut s, &mut now, 110, &mut seeks);
        assert_eq!(seeks, [570_000]);
        advance(&mut s, &mut now, 600, &mut seeks);
        assert_eq!(s.badge_ms, 0, "the badge goes");
    }

    #[test]
    fn a_press_held_past_400_ms_doesnt_seek_until_let_go() {
        let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
        s.press(now, 1, STEP_MS, WAIT_MS, 600_000, 7_200_000);
        advance(&mut s, &mut now, 1_000, &mut seeks);
        assert!(seeks.is_empty(), "the key is still down");
        // A key-up never seen: it goes by itself in the end.
        advance(&mut s, &mut now, WAIT_MS - 1_000, &mut seeks);
        assert_eq!(seeks, [610_000]);
    }

    #[test]
    fn on_xbox_a_press_waits_5_s_for_ok_whenever_it_is_let_go() {
        with_product(Product::Xbox, || {
            let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
            for _ in 0..3 {
                s.press(now, 1, STEP_MS, WAIT_MS, 600_000, 7_200_000);
                advance(&mut s, &mut now, 100, &mut seeks);
                assert!(!s.release(now), "a press, not a hold");
                advance(&mut s, &mut now, 3_900, &mut seeks);
            }
            assert!(seeks.is_empty(), "each press starts the wait over");
            assert_eq!(s.target, Some(630_000), "the scrubber shows where it goes");
            assert!(s.pending());
            // The badge had gone between them: the next says how far the seek goes, not this press.
            assert_eq!(s.badge_ms, 0);
            s.press(now, 1, STEP_MS, WAIT_MS, 600_000, 7_200_000);
            assert_eq!(s.badge_ms, 40_000);
            advance(&mut s, &mut now, WAIT_MS - 1, &mut seeks);
            assert!(seeks.is_empty(), "the wait counts from the press");
            advance(&mut s, &mut now, 1, &mut seeks);
            assert_eq!(seeks, [640_000]);
            assert!(!s.pending());
            assert_eq!(s.next_due(), None);
            // The next seek is another: its badge starts anew.
            s.press(now, -1, STEP_MS, WAIT_MS, 640_000, 7_200_000);
            assert_eq!(s.badge_ms, -10_000);
        });
    }

    #[test]
    fn on_xbox_a_scrub_let_go_waits_5_s_where_it_got_to() {
        with_product(Product::Xbox, || {
            let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
            s.press(now, 1, STEP_MS, WAIT_MS, 60_000, 36_000_000);
            for _ in 0..80 {
                advance(&mut s, &mut now, 100, &mut seeks);
                s.repeat(now, 1, 60_000, 36_000_000);
            }
            assert!(seeks.is_empty(), "nothing seeks while the key is held, however long");
            assert!(s.release(now));
            let to = s.target.unwrap();
            advance(&mut s, &mut now, WAIT_MS - 1, &mut seeks);
            assert!(seeks.is_empty(), "let go, it waits for OK");
            assert_eq!(s.target, Some(to), "the scrubber stays where it got to");
            advance(&mut s, &mut now, 1, &mut seeks);
            assert_eq!(seeks, [to]);
        });
    }

    #[test]
    fn on_xbox_a_scrub_whose_key_up_was_lost_waits_as_though_let_go() {
        with_product(Product::Xbox, || {
            let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
            s.repeat(now, 1, 60_000, 3_600_000);
            advance(&mut s, &mut now, REPEAT_LAPSE_MS, &mut seeks);
            assert!(!s.holding);
            let to = s.target.unwrap();
            advance(&mut s, &mut now, WAIT_MS - 1, &mut seeks);
            assert!(seeks.is_empty());
            advance(&mut s, &mut now, 1, &mut seeks);
            assert_eq!(seeks, [to]);
        });
    }

    #[test]
    fn on_xbox_the_media_keys_jumps_still_go_after_400_ms() {
        with_product(Product::Xbox, || {
            let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
            s.press(now, 1, MEDIA_STEP_MS, SETTLE_MS, 600_000, 7_200_000);
            advance(&mut s, &mut now, SETTLE_MS, &mut seeks);
            assert_eq!(seeks, [630_000]);
            // One after Left or Right takes the seek that waits with it.
            s.press(now, -1, STEP_MS, WAIT_MS, 630_000, 7_200_000);
            s.release(now);
            advance(&mut s, &mut now, 1_000, &mut seeks);
            s.press(now, 1, MEDIA_STEP_MS, SETTLE_MS, 630_000, 7_200_000);
            advance(&mut s, &mut now, SETTLE_MS, &mut seeks);
            assert_eq!(seeks, [630_000, 650_000]);
        });
    }

    #[test]
    fn the_media_keys_jumps_seek_400_ms_after_the_last() {
        let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
        s.press(now, 1, MEDIA_STEP_MS, SETTLE_MS, 600_000, 7_200_000);
        advance(&mut s, &mut now, 100, &mut seeks);
        s.press(now, 1, MEDIA_STEP_MS, SETTLE_MS, 600_000, 7_200_000);
        advance(&mut s, &mut now, SETTLE_MS + 10, &mut seeks);
        assert_eq!(seeks, [660_000]);
    }

    #[test]
    fn stays_a_second_short_of_the_end_and_never_before_the_start() {
        let (mut s, mut now, mut seeks) = (Seeker::default(), 0, Vec::new());
        s.press(now, 1, 30_000, SETTLE_MS, 7_190_000, 7_200_000);
        advance(&mut s, &mut now, 500, &mut seeks);
        s.press(now, -1, 30_000, SETTLE_MS, 5_000, 7_200_000);
        advance(&mut s, &mut now, 500, &mut seeks);
        assert_eq!(seeks, [7_199_000, 0]);
    }

    /// How far a key held moves the target from `from` to `to` (ms of holding), repeating every 50 ms.
    fn scrubbed(s: &mut Seeker, from: i64, to: i64) -> i64 {
        let before = s.target.unwrap_or(0);
        let mut t = from + 50;
        while t <= to {
            s.repeat(t, 1, 0, 36_000_000);
            t += 50;
        }
        s.target.unwrap_or(0) - before
    }

    #[test]
    fn a_held_key_scrubs_twice_as_fast_every_1_5_s_and_seeks_when_let_go() {
        let (mut s, mut seeks) = (Seeker::default(), Vec::new());
        s.repeat(0, 1, 60_000, 36_000_000);
        assert!(s.holding);
        s.repeat(50, 1, 60_000, 36_000_000);
        assert_eq!(s.target, Some(60_000 + (20.0 * 2f64.powf(25.0 / 1_500.0) * 50.0) as i64));
        // A second held goes about twice as far as the second 1.5 s before it.
        scrubbed(&mut s, 50, 500);
        let early = scrubbed(&mut s, 500, 1_500);
        scrubbed(&mut s, 1_500, 2_000);
        let later = scrubbed(&mut s, 2_000, 3_000);
        let ratio = later as f64 / early as f64;
        assert!((1.9..=2.1).contains(&ratio), "{ratio}");
        // Let go, it seeks where it got to at once.
        let mut now = 3_000;
        let to = s.target;
        assert!(s.release(now));
        assert!(!s.holding);
        advance(&mut s, &mut now, 1, &mut seeks);
        assert_eq!(seeks, [to.unwrap()]);
        assert!(!s.release(now), "nothing held");
        advance(&mut s, &mut now, 1_000, &mut seeks);
        assert_eq!(seeks.len(), 1, "nothing left to seek");
    }

    #[test]
    fn a_held_key_tops_out_at_a_whole_video_in_10_s_or_300_ms_a_ms() {
        assert_eq!(hold_rate(0, 3_600_000), 20.0);
        assert!((hold_rate(1_500, 3_600_000) - 40.0).abs() < 1e-6);
        assert!((hold_rate(4_500, 3_600_000) - 160.0).abs() < 1e-6);
        // An hour's video: an hour in 10 s, 360 ms of video a ms.
        assert_eq!(hold_rate(20_000, 3_600_000), 360.0);
        // A short one: 300 ms a ms at most.
        assert_eq!(hold_rate(20_000, 600_000), 300.0);
    }

    #[test]
    fn a_held_key_scrubs_on_with_the_frames_and_seeks_when_its_repeats_lapse() {
        let at =
            |held: i64| 60_000 + (1..=held / 10).map(|k| (hold_rate(k * 10 - 5, 3_600_000) * 10.0) as i64).sum::<i64>();
        let mut s = Seeker::default();
        s.repeat(0, 1, 60_000, 3_600_000);
        assert_eq!(s.target, Some(60_000));
        // Frames between the remote's repeats move it on, each as far as its time.
        let mut frames = Vec::new();
        for now in (10..=200).step_by(10) {
            s.tick(now);
            frames.push(s.target.unwrap());
        }
        assert_eq!(s.target, Some(at(200)));
        assert!(frames.windows(2).all(|w| w[1] > w[0]), "it glides: {frames:?}");
        assert!(s.next_due().is_some(), "it asks for the next frame");
        // No repeat or key-up for a second: the key-up was lost. It stops half a second after the
        // last repeat and seeks there, as though let go.
        let stopped = s.tick(1_000).expect("a scrub whose key-up was lost seeks");
        let rate_at_500 = hold_rate(500, 3_600_000) as i64;
        assert!((at(500) - stopped).abs() <= rate_at_500 * 3, "{stopped} near {}", at(500));
        assert!(!s.holding);
        assert_eq!(s.tick(1_200), None, "it seeks once");
        assert_eq!(s.next_due(), None);
        // The other way: it starts again from there, at the starting rate.
        s.repeat(1_300, -1, stopped, 3_600_000);
        for now in (1_310..=1_400).step_by(10) {
            s.tick(now);
        }
        let back = (1..=10).map(|k| (hold_rate(k * 10 - 5, 3_600_000) * 10.0) as i64).sum::<i64>();
        assert_eq!(s.target, Some(stopped - back));
    }
}

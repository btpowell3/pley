//! Where playing is, between two looks at the player.

use std::time::{Duration, Instant};

use pley_demux::{SECOND, Ticks};

/// How long the clock runs on without a new look: a player that is stuck stands still for the
/// controller too.
const RUN_ON: Duration = Duration::from_millis(400);

/// The time shown: the player's own, run on since it was read, or where a jump goes until the
/// player is there.
#[derive(Clone, Debug, Default)]
pub struct Clock {
    /// What the player said last, and when; none before it plays.
    read: Option<(Ticks, Instant)>,
    /// Where a load starts, or a jump goes.
    target: Option<Ticks>,
    /// How fast it runs; 0 while it stands.
    rate: f64,
    end: Option<Ticks>,
}

impl Clock {
    /// A clock that waits at `start`.
    pub fn at(start: Ticks) -> Clock {
        Clock { target: Some(start), ..Clock::default() }
    }

    pub fn ends_at(&mut self, end: Option<Ticks>) {
        self.end = end;
    }

    /// A jump to `to` is on its way.
    pub fn go(&mut self, to: Ticks) {
        self.target = Some(to);
    }

    /// The player is where it was to go.
    pub fn arrived(&mut self) {
        self.target = None;
    }

    /// The player says it is at `position`, running at `rate` (0 when it stands).
    pub fn read(&mut self, position: Ticks, rate: f64, now: Instant) {
        self.read = Some((position, now));
        self.rate = rate;
    }

    /// The player is told to stand still.
    pub fn stop(&mut self, now: Instant) {
        if self.target.is_none() && self.read.is_some() {
            self.read(self.now(now), 0.0, now);
        }
    }

    pub fn now(&self, now: Instant) -> Ticks {
        let at = match (self.target, self.read) {
            (Some(target), _) => target,
            (None, Some((position, when))) => {
                let since = now.saturating_duration_since(when).min(RUN_ON);
                position + (since.as_secs_f64() * self.rate * SECOND as f64) as Ticks
            }
            (None, None) => 0,
        };
        self.end.map_or(at, |end| at.min(end)).max(0)
    }

    /// What the player itself said last, unless it is on its way elsewhere.
    pub fn said(&self) -> Option<Ticks> {
        self.read.filter(|_| self.target.is_none()).map(|(position, _)| position.max(0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_runs_on_between_two_looks_but_not_for_long() {
        let now = Instant::now();
        let mut clock = Clock::at(0);
        clock.arrived();
        clock.read(10 * SECOND, 1.5, now);
        assert_eq!(clock.now(now + Duration::from_millis(100)), 10 * SECOND + SECOND * 15 / 100);
        assert_eq!(clock.now(now + Duration::from_secs(60)), 10 * SECOND + SECOND * 6 / 10);
        assert_eq!(clock.said(), Some(10 * SECOND));
        let mut stopped = clock.clone();
        stopped.stop(now + Duration::from_millis(100));
        assert_eq!(stopped.now(now + Duration::from_secs(60)), 10 * SECOND + SECOND * 15 / 100);
        clock.read(11 * SECOND, 0.0, now);
        assert_eq!(clock.now(now + Duration::from_millis(100)), 11 * SECOND, "paused");
        clock.ends_at(Some(10 * SECOND));
        assert_eq!(clock.now(now), 10 * SECOND);
    }

    #[test]
    fn a_jump_shows_where_it_goes_until_it_is_there() {
        let now = Instant::now();
        let mut clock = Clock::at(30 * SECOND);
        assert_eq!((clock.now(now), clock.said()), (30 * SECOND, None));
        clock.read(0, 1.0, now);
        assert_eq!(clock.now(now), 30 * SECOND);
        clock.arrived();
        clock.go(5 * SECOND);
        clock.read(4 * SECOND, 1.0, now);
        assert_eq!((clock.now(now), clock.said()), (5 * SECOND, None));
        clock.arrived();
        assert_eq!(clock.now(now), 4 * SECOND);
    }
}

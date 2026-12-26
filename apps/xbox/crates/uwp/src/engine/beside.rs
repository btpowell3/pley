//! The next stream of the video that plays, opened beside it ([`PlayerEngine::swap`]).
//!
//! It has a player of its own, silent and unseen, which is started as the first one gets to where
//! the next stream begins. Both play for a moment, and once they are at the same place the sound
//! and the screen go from one to the other: nothing stops, and nothing is heard twice.
//!
//! [`PlayerEngine::swap`]: pley_core::media::PlayerEngine::swap

use pley_demux::{SECOND, Ticks};

use super::feed::Playing;
use super::player::Load;
use super::seat::Seat;
use super::source::Source;

const MS: Ticks = SECOND / 1000;
/// Two players this close are at the same place: less than a picture at 30 a second, and their clocks
/// go in steps of 20 ms.
const CLOSE: Ticks = 30 * MS;
/// Close enough after the last try: a small skip is better than none of it.
const NEAR_ENOUGH: Ticks = 80 * MS;
const TRIES: u32 = 4;
/// How far behind the next one may start before it goes on to where the first one will be.
const LATE: Ticks = 150 * MS;
/// How far ahead of the first one that is: time enough to get there.
const AHEAD: Ticks = SECOND;
/// How long a player takes to start, before one was seen to.
const START: Ticks = 60 * MS;
/// How often both are read, and how many of the first readings don't count: a clock that has just
/// started is off.
const READINGS: usize = 8;
const UNSETTLED: usize = 4;

/// The stream that is to come.
pub struct Beside {
    pub load: Load,
    pub playing: Playing,
    pub source: Option<Source>,
    pub seat: Option<Seat>,
    pub chase: Chase,
}

impl Beside {
    pub fn new(load: Load, start: Option<Ticks>) -> Beside {
        let chase = Chase { lead: start.unwrap_or(START), ..Chase::default() };
        Beside { load, playing: Playing::default(), source: None, seat: None, chase }
    }
}

/// What the next player is to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Wait,
    Play,
    /// Stand at this place instead.
    Jump(Ticks),
    TakeOver,
    /// They don't get together.
    LetGo,
}

/// Brings the next player to where the first one is.
#[derive(Debug, Default)]
pub struct Chase {
    /// Where it stands ready to start; none while it opens or jumps.
    ready: Option<Ticks>,
    /// How long it takes to start, as far as is known.
    lead: Ticks,
    runs: bool,
    /// How far ahead of the first one it was, by the last readings.
    off: Vec<Ticks>,
    tries: u32,
}

impl Chase {
    /// The player stands at `at`.
    pub fn stands(&mut self, at: Ticks) {
        self.ready = Some(at);
        self.off.clear();
        self.runs = false;
    }

    /// How long a player takes to start.
    pub fn lead(&self) -> Ticks {
        self.lead
    }

    /// The first player is at `first`, the next one at `next`, if it runs. Both play at `rate`.
    pub fn step(&mut self, first: Ticks, next: Option<Ticks>, rate: f64) -> Step {
        let Some(at) = self.ready else { return Step::Wait };
        let scaled = |time: Ticks| (time as f64 * rate) as Ticks;
        if !self.runs {
            if first > at + scaled(LATE) {
                return self.jump(first + scaled(AHEAD));
            }
            if first + scaled(self.lead) < at {
                return Step::Wait;
            }
            self.runs = true;
            return Step::Play;
        }
        let Some(next) = next.filter(|next| *next > at) else {
            return if first > at + scaled(2 * SECOND) { self.jump(first + scaled(AHEAD)) } else { Step::Wait };
        };
        self.off.push(next - first);
        if self.off.len() < UNSETTLED + READINGS {
            return Step::Wait;
        }
        let mut off = self.off.split_off(UNSETTLED);
        off.sort_unstable();
        let off = off[READINGS / 2];
        self.tries += 1;
        log::debug!("the next stream is {} ms ahead of the first", off / MS);
        if off.abs() <= CLOSE || self.tries >= TRIES && off.abs() <= NEAR_ENOUGH {
            return Step::TakeOver;
        }
        self.lead = (self.lead - (off as f64 / rate) as Ticks).clamp(0, SECOND / 2);
        self.jump(first + scaled(AHEAD))
    }

    fn jump(&mut self, to: Ticks) -> Step {
        self.ready = None;
        if self.tries >= TRIES { Step::LetGo } else { Step::Jump(to) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays both until something is decided. `start`: how long the next one takes to start.
    fn play(chase: &mut Chase, first: &mut Ticks, start: Ticks, rate: f64) -> Step {
        let mut started = None;
        for _ in 0..1000 {
            *first += (15.0 * MS as f64 * rate) as Ticks;
            let next = started.map(|(when, at)| at + *first - when).filter(|next| *next > chase.ready.unwrap_or(0));
            match chase.step(*first, next, rate) {
                Step::Wait => {}
                Step::Play => started = Some((*first + (start as f64 * rate) as Ticks, chase.ready.unwrap())),
                step => return step,
            }
        }
        panic!("nothing was decided");
    }

    #[test]
    fn one_that_starts_as_fast_as_thought_takes_over_at_once() {
        let mut chase = Chase { lead: 60 * MS, ..Chase::default() };
        assert_eq!(chase.step(0, None, 1.0), Step::Wait, "it opens");
        chase.stands(4 * SECOND);
        let mut first = 0;
        assert_eq!(play(&mut chase, &mut first, 60 * MS, 1.0), Step::TakeOver);
        assert!((4 * SECOND..4 * SECOND + SECOND / 2).contains(&first), "{first}");
    }

    #[test]
    fn one_that_starts_slower_learns_it_and_tries_again() {
        for rate in [0.5, 1.0, 2.0] {
            let mut chase = Chase { lead: 60 * MS, ..Chase::default() };
            chase.stands(4 * SECOND);
            let mut first = 0;
            let Step::Jump(to) = play(&mut chase, &mut first, 200 * MS, rate) else { panic!("at {rate}") };
            assert!(to > first);
            chase.stands(to);
            assert_eq!(play(&mut chase, &mut first, 200 * MS, rate), Step::TakeOver, "at {rate}");
            assert!((chase.lead() - 200 * MS).abs() <= 30 * MS);
        }
    }

    #[test]
    fn one_that_is_ready_too_late_goes_on_ahead() {
        let mut chase = Chase::default();
        chase.stands(4 * SECOND);
        assert_eq!(chase.step(6 * SECOND, None, 1.0), Step::Jump(7 * SECOND));
        assert_eq!(chase.step(8 * SECOND, None, 1.0), Step::Wait);
    }

    #[test]
    fn one_that_never_gets_there_is_let_go() {
        let mut chase = Chase::default();
        let (mut first, mut starts) = (0, [100, 400, 100, 400].into_iter().cycle());
        chase.stands(SECOND);
        loop {
            match play(&mut chase, &mut first, starts.next().unwrap() * MS, 1.0) {
                Step::Jump(to) => chase.stands(to),
                step => return assert_eq!(step, Step::LetGo),
            }
        }
    }
}

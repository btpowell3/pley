//! Where each unit goes. In an unbroken stream its input timing says, to the byte. Real files
//! break: a disc's seamless branches join streams whose counters know nothing of each other, a
//! damaged stretch takes units with it, and a counter that is off by 40,000 samples isn't
//! 40,000 samples of silence. At each break the decoder starts over at a major sync, whose
//! *output timing* says how far ahead of its sound a unit is due; from it and the file's
//! timestamps come the place where the sound goes on.

use crate::mat::{BURST, Frames, SLOT};
use crate::unit::{Format, Major, Unit};

const SECOND_NS: i64 = 1_000_000_000;

/// How far timestamps may be from the sound's own count and still agree with it: files round
/// them to a millisecond, and a disc's branches are cut to the nearest unit.
const IN_STEP_NS: i64 = 2_000_000;
/// How far apart the counters and the timestamps may put a hole and still mean the same one.
const AGREE_NS: i64 = 3_000_000;
/// How late the sound may come after branches that overlap before units are left out to catch up:
/// leaving some out silences everything up to the next major sync, for longer than this.
const LATE_NS: i64 = 40_000_000;
/// The longest hole filled with silence. Past it, a new run of bursts starts.
const HOLE_NS: i64 = 500_000_000;

/// What a digital output is given: 24 units' time of sound.
#[derive(Clone, Copy, Debug)]
pub struct Burst<'a> {
    /// The presentation time of the sound it holds, on the samples' timeline, in nanoseconds.
    /// The first of a run has its first unit's time, and each after it is [`Burst::duration_ns`]
    /// later, except where the file's timestamps move by more than 2 ms and the sound doesn't. The
    /// receiver's own delay isn't counted, nor the 1 to 5 ms a unit waits in it for its turn.
    pub pts_ns: i64,
    /// 20 ms at 48 kHz and its multiples, 21.77 at 44.1.
    pub duration_ns: i64,
    /// The first of a run: after [`Packer::new`] or [`Packer::reset`], where the timestamps jump
    /// by more than half a second, and where the sample rate changes.
    pub first: bool,
    /// [`BURST`] bytes: 16-bit words, big-endian, as 8 channels at [`Format::link_rate`].
    pub data: &'a [u8],
}

/// What has gone through a packer since it was made.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    /// Units written.
    pub written: u64,
    /// Units left out: before a major sync, damaged, or heard already before a break.
    pub dropped: u64,
    /// Breaks the sound was taken up after.
    pub joins: u64,
}

/// Packs a TrueHD track's units into bursts.
pub struct Packer {
    frames: Frames,
    run: Option<Run>,
    /// Units are missing: what follows says nothing to a decoder until the next major sync.
    lost: bool,
    format: Option<Format>,
    substreams: usize,
    counts: Counts,
}

/// A run of bursts being written. Its time is counted in samples at the track's rate, from the
/// moment its first unit is due.
struct Run {
    pace: Pace,
    /// The last unit written: when it was due, by the run's time and by the stream's counter.
    due: i64,
    input: u16,
    /// The next unit: when its sound leaves the decoder, by both.
    out: i64,
    output: u16,
    /// When the run's first sound leaves the decoder, and its timestamp.
    first_out: i64,
    first_ns: i64,
    /// How far the timestamps have moved from the run's time since.
    skew_ns: i64,
}

/// What a sample rate makes of a unit: 40 samples at 48 kHz, 80 at 96, in the same time.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Pace {
    rate: i64,
    base: i64,
}

/// What to do with a major sync after a break.
#[derive(Debug, PartialEq, Eq)]
enum Join {
    /// Its sound goes this many samples after the end of what was written.
    After(i64),
    /// Its sound was heard already before the break: wait for a later one.
    Wait,
    /// Too far away to be the same run.
    Restart,
}

impl Default for Packer {
    fn default() -> Packer {
        Packer::new()
    }
}

impl Packer {
    pub fn new() -> Packer {
        Packer { frames: Frames::new(), run: None, lost: false, format: None, substreams: 0, counts: Counts::default() }
    }

    /// Takes a sample of one or more units, `pts` being its first one's presentation time in units
    /// of 100 ns, and hands each burst it fills to `out`: none or one as a rule, and up to half a
    /// second of them at once after a hole. A burst's bytes are only there during the call.
    pub fn push(&mut self, pts: i64, sample: &[u8], mut out: impl FnMut(Burst<'_>)) {
        let mut rest = sample;
        let mut nth = 0;
        while !rest.is_empty() {
            let Some(unit) = Unit::read(rest, self.substreams) else {
                // Where the next one starts isn't known either.
                self.counts.dropped += 1;
                self.lost = true;
                return;
            };
            rest = &rest[unit.data.len()..];
            if let Some(major) = unit.major {
                self.format = Some(major.format);
                self.substreams = major.substreams;
            }
            let base = self.format.map_or(48_000, |f| f.base_rate());
            let pts_ns = pts.saturating_mul(100).saturating_add(nanoseconds(nth * 40, base.into()));
            nth += 1;
            if self.unit(&unit, pts_ns, &mut out) {
                self.counts.written += 1;
            } else {
                self.counts.dropped += 1;
                self.lost = true;
            }
        }
    }

    /// Hands over the burst being filled, with silence for its rest, at the track's end.
    pub fn finish(&mut self, mut out: impl FnMut(Burst<'_>)) {
        if let Some(run) = self.run.take() {
            self.frames.finish(&mut |index, data| out(run.burst(index, data)));
        }
    }

    /// Forgets the burst being filled and where the sound was, for a seek: the next run starts at
    /// the next major sync.
    pub fn reset(&mut self) {
        self.run = None;
    }

    /// The track's format, as its last major sync said it.
    pub fn format(&self) -> Option<Format> {
        self.format
    }

    pub fn counts(&self) -> Counts {
        self.counts
    }

    /// Writes a unit, unless it has no place: false when it is left out.
    fn unit(&mut self, unit: &Unit, pts_ns: i64, out: &mut impl FnMut(Burst<'_>)) -> bool {
        match unit.major.and_then(|m| Some((m, m.output?))) {
            Some((major, output)) => self.major(unit, &major, output, pts_ns, out),
            None => self.follow(unit, pts_ns, out),
        }
    }

    /// A unit that needs the ones before it: its input counter goes on from the last one's.
    fn follow(&mut self, unit: &Unit, pts_ns: i64, out: &mut impl FnMut(Burst<'_>)) -> bool {
        let Some(run) = self.run.as_ref().filter(|_| !self.lost) else { return false };
        let due = run.due + i64::from(unit.input.wrapping_sub(run.input));
        // A counter that jumped would have the unit after its own sound, or long before it.
        let fits = (0..=run.pace.wait_most()).contains(&(run.out - due))
            && self.frames.late(run.pace.bytes(due)) <= SLOT
            && within(run.jump(pts_ns), HOLE_NS);
        if fits {
            self.write(unit, due, pts_ns, out);
        }
        fits
    }

    /// A unit a decoder can start at, whose sound leaves the decoder at `output`.
    fn major(&mut self, unit: &Unit, major: &Major, output: u16, pts_ns: i64, out: &mut impl FnMut(Burst<'_>)) -> bool {
        let pace = Pace::of(&major.format);
        let wait = i64::from(output.wrapping_sub(unit.input));
        if wait > pace.wait_most() {
            return false;
        }
        let Some(run) = self.run.as_mut().filter(|r| r.pace == pace) else {
            self.start(unit, pace, wait, output, pts_ns, out);
            return true;
        };
        let missing = output.wrapping_sub(run.output);
        let broken = missing != 0 || self.lost;
        let hole = match run.join(missing, broken, pts_ns) {
            Join::After(hole) => hole,
            Join::Wait => return false,
            Join::Restart => {
                self.start(unit, pace, wait, output, pts_ns, out);
                return true;
            }
        };
        run.out += hole;
        run.output = output;
        // After a break a unit may be due before the last one ends, when its stream has them wait
        // longer in the decoder. Its sound then comes later, by whole units, so that all the ones
        // after it are on time too.
        let late = self.frames.late(pace.bytes(run.out - wait));
        if late > if broken { 0 } else { SLOT } {
            run.out += (late + SLOT - 1) / SLOT * pace.unit();
        }
        let due = run.out - wait;
        self.counts.joins += u64::from(broken);
        self.lost = false;
        self.write(unit, due, pts_ns, out);
        true
    }

    /// Starts a run with a unit whose sound comes `wait` samples after it is due.
    fn start(&mut self, unit: &Unit, pace: Pace, wait: i64, output: u16, pts_ns: i64, out: &mut impl FnMut(Burst<'_>)) {
        self.counts.joins += u64::from(self.run.is_some());
        self.finish(&mut *out);
        self.frames.start();
        self.lost = false;
        self.run = Some(Run {
            pace,
            due: 0,
            input: unit.input,
            out: wait,
            output,
            first_out: wait,
            first_ns: pts_ns,
            skew_ns: 0,
        });
        self.write(unit, 0, pts_ns, out);
    }

    /// Writes a unit due at `due`, whose sound is the next.
    fn write(&mut self, unit: &Unit, due: i64, pts_ns: i64, out: &mut impl FnMut(Burst<'_>)) {
        let Some(run) = &mut self.run else { return };
        self.frames.pad(run.pace.bytes(due), &mut |index, data| out(run.burst(index, data)));
        let jump = run.jump(pts_ns);
        if !within(jump, IN_STEP_NS) {
            // Until the run's first burst is out, its start is what moves: a film cut from a longer
            // one can have its first unit's timestamp wrong.
            let moved = if self.frames.index() == 0 { &mut run.first_ns } else { &mut run.skew_ns };
            *moved = moved.saturating_add(jump);
        }
        run.due = due;
        run.input = unit.input;
        run.out += run.pace.unit();
        run.output = run.output.wrapping_add(run.pace.unit() as u16);
        self.frames.put(unit.data, &mut |index, data| out(run.burst(index, data)));
    }
}

impl Run {
    fn burst<'a>(&self, index: i64, data: &'a [u8]) -> Burst<'a> {
        let length = BURST as i64 / SLOT * self.pace.unit();
        let time = nanoseconds(index * length, self.pace.rate);
        Burst {
            pts_ns: self.first_ns.saturating_add(self.skew_ns).saturating_add(time),
            duration_ns: nanoseconds(length, self.pace.rate),
            first: index == 0,
            data,
        }
    }

    /// How far ahead of the run's time `pts_ns` puts the next sound; negative when the run is late.
    fn ahead(&self, pts_ns: i64) -> i64 {
        let time = nanoseconds(self.out - self.first_out, self.pace.rate);
        pts_ns.saturating_sub(self.first_ns.saturating_add(time))
    }

    /// How far `pts_ns` is from where the last timestamps put the next sound.
    fn jump(&self, pts_ns: i64) -> i64 {
        self.ahead(pts_ns).saturating_sub(self.skew_ns)
    }

    /// Where the sound goes on at a major sync whose output counter is `missing` samples past the
    /// next one's; `broken` when it isn't the next one.
    fn join(&self, missing: u16, broken: bool, pts_ns: i64) -> Join {
        let jump = self.jump(pts_ns);
        if !within(jump, HOLE_NS) {
            return Join::Restart;
        }
        if !broken {
            return Join::After(0);
        }
        // The same stream with units lost: the counters say how many to the sample, and the
        // timestamps how many times they went round.
        let jump = self.pace.samples(jump);
        let missing = i64::from(missing);
        let hole = missing + ((jump - missing + (1 << 15)) & !0xFFFF);
        if hole >= 0 && (hole - jump).abs() <= self.pace.samples(AGREE_NS) {
            return Join::After(hole);
        }
        // Another stream: the timestamps alone say. Small differences wait until they add up, and
        // a hole is whole units, as the sound around it is.
        let ahead = self.ahead(pts_ns);
        match ahead {
            _ if !within(ahead, HOLE_NS) => Join::Restart,
            _ if ahead > IN_STEP_NS => {
                let unit = self.pace.unit();
                Join::After((self.pace.samples(ahead) + unit / 2) / unit * unit)
            }
            _ if ahead < -LATE_NS => Join::Wait,
            _ => Join::After(0),
        }
    }
}

impl Pace {
    fn of(format: &Format) -> Pace {
        Pace { rate: format.sample_rate.into(), base: format.base_rate().into() }
    }

    /// A unit's length in samples.
    fn unit(self) -> i64 {
        40 * self.rate / self.base
    }

    /// The bytes of a burst that go by in `samples`.
    fn bytes(self, samples: i64) -> i64 {
        samples * (SLOT / self.unit())
    }

    /// The longest a unit waits in the decoder for its sound: real ones do for up to 5 ms, and a
    /// decoder's memory ends well before this.
    fn wait_most(self) -> i64 {
        self.rate / 10
    }

    /// Samples in `ns`, which is a second at the most.
    fn samples(self, ns: i64) -> i64 {
        ns * self.rate / SECOND_NS
    }
}

/// `samples` at `rate` in nanoseconds.
fn nanoseconds(samples: i64, rate: i64) -> i64 {
    samples.div_euclid(rate) * SECOND_NS + samples.rem_euclid(rate) * SECOND_NS / rate
}

/// Whether `ns` is no further from 0 than `most`.
fn within(ns: i64, most: i64) -> bool {
    (-most..=most).contains(&ns)
}

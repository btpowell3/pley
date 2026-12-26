//! One track's samples between the demuxer and the decoder: those still to come, and a few that
//! went, for a short jump back without the network.

use std::collections::VecDeque;
use std::sync::Arc;

use pley_demux::{SECOND, Sample, Ticks};

/// How far behind the player a jump back needs no network, where the memory allows it.
const BEHIND: Ticks = 15 * SECOND;
/// How much later than its place a sound may start: demuxers start it at or just before.
const SOUND_SLACK: Ticks = SECOND / 5;

/// A sample held. Its bytes are shared with the system, which reads them where they are.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub pts: Ticks,
    pub dts: Option<Ticks>,
    pub duration: Option<Ticks>,
    pub keyframe: bool,
    pub discontinuity: bool,
    pub data: Arc<Vec<u8>>,
}

impl Held {
    pub fn new(sample: Sample) -> Held {
        Held {
            pts: sample.pts,
            dts: sample.dts,
            duration: sample.duration,
            keyframe: sample.keyframe,
            discontinuity: sample.discontinuity,
            data: Arc::new(sample.data),
        }
    }

    fn end(&self) -> Ticks {
        self.pts + self.duration.unwrap_or(0)
    }
}

/// A track's samples, in the order they are decoded.
#[derive(Debug)]
pub struct Queue {
    pub id: u32,
    video: bool,
    samples: VecDeque<Held>,
    /// How many of them went.
    gone: usize,
    bytes_gone: usize,
    bytes_ahead: usize,
    end: Option<Ticks>,
}

impl Queue {
    pub fn new(id: u32, video: bool) -> Queue {
        Queue { id, video, samples: VecDeque::new(), gone: 0, bytes_gone: 0, bytes_ahead: 0, end: None }
    }

    pub fn push(&mut self, sample: Held) {
        self.bytes_ahead += sample.data.len();
        self.end = self.end.max(Some(sample.end()));
        self.samples.push_back(sample);
    }

    /// The next one, which stays held behind the player.
    pub fn pop(&mut self) -> Option<Held> {
        let sample = self.samples.get(self.gone)?.clone();
        self.gone += 1;
        self.bytes_ahead -= sample.data.len();
        self.bytes_gone += sample.data.len();
        Some(sample)
    }

    pub fn clear(&mut self) {
        *self = Queue::new(self.id, self.video);
    }

    /// Gives all that is held again.
    pub fn rewind(&mut self) {
        self.gone = 0;
        self.bytes_ahead += std::mem::take(&mut self.bytes_gone);
    }

    /// Whether nothing is left to give.
    pub fn dry(&self) -> bool {
        self.gone == self.samples.len()
    }

    pub fn bytes(&self) -> usize {
        self.bytes_gone + self.bytes_ahead
    }

    /// Where what is held ends.
    pub fn end(&self) -> Option<Ticks> {
        self.end
    }

    /// The sample to go on from for `to`: the keyframe before it, or the sound there. None when
    /// `to` isn't held.
    fn place(&self, to: Ticks, ended: bool) -> Option<usize> {
        if self.end? <= to && !ended {
            return None;
        }
        if self.video {
            return self.samples.iter().rposition(|s| s.keyframe && s.pts <= to);
        }
        if self.samples.front()?.pts > to + SOUND_SLACK {
            return None;
        }
        // The one that sounds at `to`, and the one before it: some codecs start from it.
        let at = self.samples.partition_point(|s| s.end() <= to);
        Some(at.min(self.samples.len() - 1).saturating_sub(1))
    }

    pub fn holds(&self, to: Ticks, ended: bool) -> bool {
        self.place(to, ended).is_some()
    }

    /// Goes to `to`, when it is held.
    pub fn seek(&mut self, to: Ticks, ended: bool) -> bool {
        let Some(at) = self.place(to, ended) else { return false };
        self.gone = at;
        self.bytes_gone = self.samples.range(..at).map(|s| s.data.len()).sum();
        self.bytes_ahead = self.samples.range(at..).map(|s| s.data.len()).sum();
        true
    }

    /// Lets go of what lies further behind `position` than a short jump back needs, and of more
    /// where what is behind takes over `most` bytes: up to a keyframe, as nothing plays from
    /// between two. Says whether anything went.
    pub fn tidy(&mut self, position: Ticks, most: usize) -> bool {
        let mut went = false;
        loop {
            let start = if self.video {
                self.samples.iter().take(self.gone).skip(1).position(|s| s.keyframe).map(|at| at + 1)
            } else {
                (self.gone > 1).then_some(1)
            };
            let Some(next) = start.and_then(|at| Some((at, self.samples.get(at)?.pts))) else { return went };
            // The player may still be before what it was given last.
            if next.1 > position || next.1 > position - BEHIND && self.bytes_gone <= most {
                return went;
            }
            went = true;
            for sample in self.samples.drain(..next.0) {
                self.bytes_gone -= sample.data.len();
            }
            self.gone -= next.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: Ticks = SECOND / 1000;

    fn sample(ms: i64, keyframe: bool, bytes: usize) -> Held {
        Held {
            pts: ms * MS,
            dts: None,
            duration: Some(40 * MS),
            keyframe,
            discontinuity: false,
            data: Arc::new(vec![0; bytes]),
        }
    }

    /// Ten seconds of a video at 25 frames a second with a keyframe every two, 10 bytes a frame.
    fn video() -> Queue {
        let mut queue = Queue::new(1, true);
        (0..250).for_each(|n| queue.push(sample(n * 40, n % 50 == 0, 10)));
        queue
    }

    #[test]
    fn samples_come_in_order_and_stay_a_while() {
        let mut queue = video();
        assert_eq!((queue.pop().unwrap().pts, queue.pop().unwrap().pts), (0, 40 * MS));
        assert_eq!((queue.bytes(), queue.bytes_gone), (2500, 20));
        assert_eq!(queue.end(), Some(10 * SECOND));
        while queue.pop().is_some() {}
        assert!(queue.dry() && queue.bytes() == 2500);
        queue.rewind();
        assert_eq!((queue.pop().unwrap().pts, queue.bytes()), (0, 2500));
    }

    #[test]
    fn a_video_goes_on_from_the_keyframe_before() {
        let mut queue = video();
        while queue.pop().is_some() {}
        assert!(queue.seek(5 * SECOND, false));
        assert_eq!(queue.pop().unwrap().pts, 4 * SECOND);
        assert!(!queue.seek(10 * SECOND, false), "what comes there isn't held yet");
        assert!(queue.seek(11 * SECOND, true), "past the end is the end");
        assert_eq!(queue.pop().unwrap().pts, 8 * SECOND);
    }

    #[test]
    fn a_picture_before_the_keyframe_in_time_keeps_it_from_starting_there() {
        // Decoded after the keyframe of 80 ms, the frame of 40 ms needs the one before it.
        let mut queue = Queue::new(1, true);
        for (ms, keyframe) in [(0, true), (80, true), (40, false), (120, false)] {
            queue.push(sample(ms, keyframe, 1));
        }
        assert!(queue.seek(50 * MS, false));
        assert_eq!(queue.pop().unwrap().pts, 0);
    }

    #[test]
    fn a_sound_goes_on_from_the_frame_before() {
        let mut queue = Queue::new(2, false);
        (5..100).for_each(|n| queue.push(sample(n * 40, true, 1)));
        assert!(queue.seek(1000 * MS, false));
        assert_eq!(queue.pop().unwrap().pts, 960 * MS);
        assert!(queue.seek(100 * MS, false), "a sound may start a little late");
        assert!(!queue.seek(-100 * MS, false));
        assert!(!Queue::new(2, false).seek(0, false));
    }

    #[test]
    fn what_is_far_behind_goes_by_whole_groups() {
        let mut queue = video();
        while queue.pop().is_some() {}
        queue.tidy(7 * SECOND, 1 << 20);
        assert_eq!(queue.bytes(), 2500, "all of it is near");
        queue.tidy(7 * SECOND, 1000);
        assert_eq!(queue.bytes(), 1000);
        assert!(queue.seek(6 * SECOND, false) && !queue.seek(5 * SECOND, false));

        let mut queue = Queue::new(1, true);
        (0..1000).for_each(|n| queue.push(sample(n * 40, n % 50 == 0, 10)));
        while queue.pop().is_some() {}
        queue.tidy(30 * SECOND, 1 << 20);
        assert!(queue.holds(15 * SECOND, false) && !queue.holds(12 * SECOND, false));
        // The player shows what it was given a while ago.
        queue.tidy(20 * SECOND, 0);
        assert!(queue.holds(20 * SECOND, false));
    }

    #[test]
    fn what_is_to_come_is_never_let_go() {
        let mut queue = video();
        queue.pop();
        queue.tidy(9 * SECOND, 0);
        assert_eq!(queue.bytes(), 2500);
    }
}

//! When pictures are shown that come without a time, as MPEG-TS lets most of them: they come in the
//! order they are decoded in, and their own headers count them in the order they are shown in.

use crate::bits::Bits;
use crate::nal::unescaped;
use crate::{VideoCodec, avc, codecs, hevc};

/// Times are kept in 33 bits, and count 90,000 to a second.
const WRAP: i64 = 1 << 33;
const CLOCK: i64 = 90_000;
/// How far apart two pictures' counts are at most for one to tell the other's time.
const MAX_APART: i64 = 256;

/// How a stream of H.264 or HEVC counts, for its pictures' headers to be read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Count {
    /// The bits of a picture's count; none when pictures are shown as they are decoded, or as good
    /// as that.
    pub bits: Option<usize>,
    /// The bits of the number of its frame, which comes before.
    pub number: usize,
    /// Whether pictures may be fields, and whether each color is coded by itself.
    pub fields: bool,
    pub planes: bool,
}

/// Where a picture belongs among the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shown {
    /// Whether counting starts anew with it, at 0.
    pub anew: bool,
    pub count: Option<i64>,
    /// How many fields it has, and how many the next count is later.
    fields: i64,
    each: i64,
}

impl Default for Shown {
    fn default() -> Shown {
        Shown { anew: false, count: None, fields: 2, each: 2 }
    }
}

/// Reads the counts of a stream's pictures as they come.
#[derive(Default)]
pub(crate) struct Order {
    count: Count,
    /// Of HEVC: the bits before a slice's type, and whether one follows it.
    extra: usize,
    output: bool,
    /// The count the next one is near.
    near: i64,
    /// Whether H.264's frames count by one, not by two as their fields would.
    by_one: bool,
    /// Whether a group of MPEG-2's pictures starts.
    group: bool,
    pub fps: Option<(u32, u32)>,
}

impl Order {
    /// Takes in what comes before a picture.
    pub fn header(&mut self, codec: VideoCodec, unit: &[u8]) {
        let read = match (codec, unit[0]) {
            (VideoCodec::H264, kind) if kind & 0x1F == 7 => avc::read_sequence(unit),
            (VideoCodec::Hevc, kind) if kind >> 1 & 0x3F == 33 => hevc::read_sequence(unit),
            (VideoCodec::Hevc, kind) if kind >> 1 & 0x3F == 34 => {
                let head = unescaped::<16>(unit.get(2..).unwrap_or_default());
                let mut b = Bits::new(&head);
                if let (Some(_), Some(_), Some(flags)) = (b.ue(), b.ue(), b.read(5)) {
                    (self.output, self.extra) = (flags & 8 != 0, flags as usize & 7);
                }
                None
            }
            (VideoCodec::Mpeg2, 0xB3) => {
                self.fps = unit.get(4).and_then(|b| codecs::mpeg2_rate(b & 15));
                None
            }
            (VideoCodec::Mpeg2, 0xB8) => {
                self.group = true;
                None
            }
            _ => None,
        };
        if let Some((picture, count)) = read {
            self.by_one &= self.count == count;
            (self.fps, self.count) = (picture.fps, count);
        }
    }

    /// Where a picture is shown, by its first unit.
    pub fn picture(&mut self, codec: VideoCodec, unit: &[u8]) -> Shown {
        let shown = match codec {
            VideoCodec::H264 => self.h264(unit),
            VideoCodec::Hevc => self.hevc(unit),
            VideoCodec::Mpeg2 => {
                let count = unit.get(1..3).map(|b| i64::from(b[0]) << 2 | i64::from(b[1] >> 6));
                let anew = std::mem::take(&mut self.group);
                count.map(|low| Shown { anew, count: Some(self.whole(low, 10, anew, true)), ..Shown::default() })
            }
            _ => None,
        };
        shown.unwrap_or_default()
    }

    fn h264(&mut self, unit: &[u8]) -> Option<Shown> {
        let Count { bits, number, fields: may_be_fields, planes } = self.count;
        let head = unescaped::<32>(unit.get(1..)?);
        let mut b = Bits::new(&head);
        for _ in 0..3 {
            b.ue()?;
        }
        b.skip(number + if planes { 2 } else { 0 })?;
        let field = may_be_fields && b.flag()?;
        if field {
            b.flag()?;
        }
        let anew = unit[0] & 0x1F == 5;
        if anew {
            b.ue()?;
        }
        let fields = if field { 1 } else { 2 };
        let Some(bits) = bits else { return Some(Shown { fields, ..Shown::default() }) };
        let count = self.whole(b.read(bits)?, bits, anew, unit[0] & 0x60 != 0);
        // Of a frame that is two fields, the one shown first may be the odd one.
        self.by_one |= !may_be_fields && count & 1 == 1;
        Some(Shown { anew, count: Some(count), fields, each: if self.by_one { 2 } else { 1 } })
    }

    fn hevc(&mut self, unit: &[u8]) -> Option<Shown> {
        let head = unescaped::<32>(unit.get(2..)?);
        let mut b = Bits::new(&head);
        let kind = unit[0] >> 1 & 0x3F;
        b.skip(if (16..=23).contains(&kind) { 2 } else { 1 })?;
        b.ue()?;
        b.skip(self.extra)?;
        b.ue()?;
        b.skip(usize::from(self.output) + if self.count.planes { 2 } else { 0 })?;
        let anew = matches!(kind, 19 | 20);
        // Those that others of their own layer don't lean on, and those that lead a keyframe, don't
        // count for the next.
        let counts = unit[1] & 7 == 1 && !matches!(kind, 0 | 2 | 4 | 6..=9 | 10 | 12 | 14);
        let bits = self.count.bits?;
        let low = if anew { 0 } else { b.read(bits)? };
        Some(Shown { anew, count: Some(self.whole(low, bits, anew, counts)), ..Shown::default() })
    }

    /// A count of which the lowest `bits` are said.
    fn whole(&mut self, low: impl Into<i64>, bits: usize, anew: bool, counts: bool) -> i64 {
        let near = if anew { 0 } else { self.near };
        let count = near + nearest(low.into() - near, 1 << bits);
        if counts {
            self.near = count;
        }
        count
    }
}

/// Of the numbers that are `n` but for whole times `around`, the one nearest to 0.
fn nearest(n: i64, around: i64) -> i64 {
    (n + around / 2).rem_euclid(around) - around / 2
}

/// Gives a stream's pictures their times.
#[derive(Default)]
pub(crate) struct Times {
    /// When the last one is shown and decoded, and the last one of all is shown.
    last: Option<(i64, i64)>,
    latest: i64,
    /// A picture's time and its count, which tell the others'.
    known: Option<(i64, i64)>,
    /// When the last one that said so is decoded, and how many fields came since.
    said: Option<(i64, i64)>,
    /// How long so many fields last.
    rate: Option<(i64, i64)>,
}

impl Times {
    /// When a picture is shown and decoded, by what its packet says and what it says itself; none
    /// before the first that says so. `fps` is what the stream's headers say.
    pub fn of(
        &mut self,
        said: Option<(i64, Option<i64>)>,
        shown: Shown,
        fps: Option<(u32, u32)>,
    ) -> Option<(i64, i64)> {
        let count = shown.count;
        let times = if let Some((pts, dts)) = said {
            let dts = dts.unwrap_or(pts);
            if let Some((before, fields)) = self.said {
                let since = (dts - before).rem_euclid(WRAP);
                if (1..CLOCK * fields / 2).contains(&since) {
                    self.rate = Some((since, fields));
                }
            }
            self.said = Some((dts, 0));
            self.known = count.map(|count| (pts, count));
            (pts, dts)
        } else {
            let (time, fields) = self.rate.unwrap_or_else(|| {
                let rate = fps.map(|(n, d)| (CLOCK * i64::from(d), 2 * i64::from(n)));
                rate.filter(|(time, fields)| (1..CLOCK).contains(&(2 * time / fields))).unwrap_or((CLOCK, 50))
            });
            let after = |fields_later: i64| fields_later * time / fields;
            let (pts, dts) = self.last?;
            if shown.anew {
                self.known = Some((self.latest + after(2), 0));
            }
            let by_count = self.known.zip(count).filter(|((_, known), count)| (count - known).abs() < MAX_APART);
            let pts = match by_count {
                Some(((at, known), count)) => at + after((count - known) * shown.each),
                None => pts + after(shown.fields),
            };
            (pts.rem_euclid(WRAP), (dts + after(shown.fields)).rem_euclid(WRAP))
        };
        if let Some((_, fields)) = &mut self.said {
            *fields += shown.fields;
        }
        // A clock that was set anew goes back.
        if !(-CLOCK..=0).contains(&nearest(times.0 - self.latest, WRAP)) {
            self.latest = times.0;
        }
        self.last = Some(times);
        Some(times)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(anew: bool, count: i64) -> Shown {
        Shown { anew, count: Some(count), ..Shown::default() }
    }

    #[test]
    fn times_go_by_the_count() {
        let mut times = Times::default();
        assert_eq!(times.of(None, picture(true, 0), None), None);
        let start = WRAP - 1;
        assert_eq!(times.of(Some((start, Some(start - 7200))), picture(true, 0), None), Some((start, start - 7200)));
        let shown = [(false, 4), (false, 2), (false, 1), (false, 3), (true, 2), (false, 0), (false, 1), (false, 3)];
        let got: Vec<_> = shown.iter().map(|(anew, n)| times.of(None, picture(*anew, *n), None).unwrap()).collect();
        let since = |time: i64| nearest(time - start, WRAP) / 3600;
        assert_eq!(got.iter().map(|(pts, _)| since(*pts)).collect::<Vec<_>>(), [4, 2, 1, 3, 7, 5, 6, 8]);
        assert_eq!(got.iter().map(|(_, dts)| since(*dts)).collect::<Vec<_>>(), [-1, 0, 1, 2, 3, 4, 5, 6]);
    }

    /// The rate is what was measured between two that say their times, whatever the header says.
    #[test]
    fn times_go_by_the_rate_that_was_measured() {
        let mut times = Times::default();
        let fps = Some((60, 1));
        assert_eq!(times.of(Some((0, None)), Shown::default(), fps), Some((0, 0)));
        assert_eq!(times.of(None, Shown::default(), fps), Some((1500, 1500)));
        assert_eq!(times.of(Some((6000, None)), Shown::default(), fps), Some((6000, 6000)));
        assert_eq!(times.of(None, Shown::default(), fps), Some((9000, 9000)));
        assert_eq!(times.of(None, Shown { fields: 1, ..Shown::default() }, fps), Some((10500, 10500)));
    }

    /// H.264 counts fields, but some encoders frames: an odd one tells, unless there may be fields.
    #[test]
    fn frames_that_count_by_one() {
        // Three numbers of a bit each, the frame's of four, whether it is a field, and the count.
        for (fields, slice, each) in [(false, [0x41, 0xE0, 0x20], 2), (true, [0x41, 0xE0, 0x10], 1)] {
            let count = Count { bits: Some(4), number: 4, fields, planes: false };
            let mut order = Order { count, ..Order::default() };
            let shown = order.picture(VideoCodec::H264, &slice);
            assert_eq!(shown, Shown { anew: false, count: Some(1), fields: 2, each });
        }
    }

    #[test]
    fn a_count_goes_on_past_its_bits() {
        let mut order = Order::default();
        let mut whole = |low: i64, counts| order.whole(low, 4, false, counts);
        assert_eq!([whole(6, true), whole(12, true), whole(10, false), whole(2, true)], [6, 12, 10, 18]);
    }
}

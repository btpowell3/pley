//! A track's sample tables, kept as the file writes them (a long film has a million samples),
//! and read one sample after another.

use crate::bits::{Bytes, be32};
use crate::{FAR, SECOND, Ticks, bits};

/// Where samples come from, how large they are and when they are shown.
#[derive(Default)]
pub(crate) struct Table {
    /// Runs of samples of one length.
    pub times: Vec<(u32, u32)>,
    /// Runs of samples shown as much later than decoded.
    pub offsets: Vec<(u32, i32)>,
    /// From which chunk on chunks hold how many samples, of which description.
    pub runs: Vec<(u32, u32, u32)>,
    pub sizes: Sizes,
    pub chunks: Vec<u8>,
    pub wide_chunks: bool,
    /// The keyframes, counted from 1; none when every sample is one.
    pub keys: Option<Vec<u8>>,
}

#[derive(Default)]
pub(crate) struct Sizes {
    /// The size of every sample, when they are all the same.
    pub fixed: u32,
    pub count: u32,
    each: Vec<u8>,
    bits: usize,
}

impl Sizes {
    pub fn of(&self, sample: u32) -> Option<u32> {
        if sample >= self.count {
            return None;
        }
        let n = sample as usize;
        match self.bits {
            0 => Some(self.fixed),
            4 => self.each.get(n / 2).map(|b| u32::from(b >> (4 * (1 - n % 2)) & 15)),
            8 => self.each.get(n).map(|b| u32::from(*b)),
            16 => self.each.get(2 * n..2 * n + 2).map(|b| u32::from(u16::from_be_bytes([b[0], b[1]]))),
            _ => be32(&self.each, 4 * n),
        }
    }
}

impl Table {
    /// Reads one of the boxes of `stbl`. What doesn't fit in it is left out.
    pub fn read(&mut self, name: &[u8; 4], body: &[u8]) {
        let mut b = Bytes::new(body);
        let _ = self.read_box(name, &mut b);
    }

    fn read_box(&mut self, name: &[u8; 4], b: &mut Bytes) -> Option<()> {
        b.skip(4)?;
        match name {
            b"stts" => {
                let count = b.u32()?;
                self.times = pairs(b, count).collect();
            }
            // Offsets are signed whatever the version says: some writers forget to.
            b"ctts" => {
                let count = b.u32()?;
                self.offsets = pairs(b, count).map(|(n, offset)| (n, offset as i32)).collect();
            }
            b"stsc" => {
                let count = b.u32()?;
                let entries = b.rest().as_chunks::<12>().0.iter().take(count as usize);
                self.runs = entries.filter_map(|e| Some((be32(e, 0)?, be32(e, 4)?, be32(e, 8)?))).collect();
            }
            b"stsz" => {
                let (fixed, count) = (b.u32()?, b.u32()?);
                let bits = if fixed == 0 { 32 } else { 0 };
                self.sizes = Sizes { fixed, count, each: Vec::new(), bits };
                self.keep_sizes(b.rest());
            }
            b"stz2" => {
                b.skip(3)?;
                let (bits, count) = (usize::from(b.u8()?), b.u32()?);
                if matches!(bits, 4 | 8 | 16) {
                    self.sizes = Sizes { fixed: 0, count, each: Vec::new(), bits };
                    self.keep_sizes(b.rest());
                }
            }
            b"stco" | b"co64" => {
                let count = b.u32()? as usize;
                self.wide_chunks = name == b"co64";
                let size = if self.wide_chunks { 8 } else { 4 };
                let rest = b.rest();
                self.chunks = rest[..count.saturating_mul(size).min(rest.len() / size * size)].to_vec();
            }
            b"stss" => {
                let count = b.u32()? as usize;
                let rest = b.rest();
                self.keys = Some(rest[..count.saturating_mul(4).min(rest.len() / 4 * 4)].to_vec());
            }
            _ => {}
        }
        Some(())
    }

    fn keep_sizes(&mut self, rest: &[u8]) {
        let sizes = &mut self.sizes;
        if let Some(held) = (rest.len() * 8).checked_div(sizes.bits) {
            sizes.count = sizes.count.min(held.min(u32::MAX as usize) as u32);
            sizes.each = rest[..(sizes.count as usize * sizes.bits).div_ceil(8)].to_vec();
        }
    }

    /// Makes every sample `size` bytes, a frame of plain numbers, whatever the file says: QuickTime
    /// counts a byte for each of the channels' numbers. Whether they are: samples that last longer
    /// than one hold many, and are as large as they say.
    pub fn all_of(&mut self, size: u32) -> bool {
        let single = self.times.iter().all(|(_, length)| *length <= 1);
        if single {
            self.sizes = Sizes { fixed: size, count: self.sizes.count, each: Vec::new(), bits: 0 };
        }
        single
    }

    /// Where the samples end, by the track's clock, when the last is said to be shorter than the
    /// others: the rest of what it decodes to is padding.
    pub fn short_end(&self) -> Option<i64> {
        let [.., (_, usual), (1, last)] = self.times[..] else { return None };
        (last < usual).then(|| self.end())
    }

    /// Where the samples end, by the track's clock.
    pub fn end(&self) -> i64 {
        self.times.iter().fold(0, |end, (count, length)| end.saturating_add(lasting(*count, *length)))
    }

    pub fn chunk_count(&self) -> u32 {
        (self.chunks.len() / if self.wide_chunks { 8 } else { 4 }) as u32
    }

    fn chunk(&self, n: u32) -> Option<u64> {
        if self.wide_chunks {
            let at = n as usize * 8;
            self.chunks.get(at..at + 8).and_then(|b| b.try_into().ok()).map(u64::from_be_bytes)
        } else {
            be32(&self.chunks, n as usize * 4).map(u64::from)
        }
    }

    fn key(&self, n: usize) -> Option<u32> {
        self.keys.as_ref().and_then(|keys| bits::be32(keys, 4 * n)).map(|n| n.wrapping_sub(1))
    }

    /// Whether it says of its samples which are keyframes: some never say so of any.
    pub fn says_keyframes(&self) -> bool {
        self.keys.is_none() || self.key_count() > 0
    }

    fn key_count(&self) -> usize {
        self.keys.as_ref().map_or(0, |keys| keys.len() / 4)
    }

    /// How many keyframes come before sample `sample`.
    fn keys_before(&self, sample: u32) -> usize {
        let (mut low, mut high) = (0, self.key_count());
        while low < high {
            let middle = (low + high) / 2;
            if self.key(middle).is_some_and(|key| key < sample) { low = middle + 1 } else { high = middle }
        }
        low
    }

    /// The keyframe at or before a time of the track's own clock, in the order of decoding; the
    /// sample itself when none is said to be one.
    pub fn keyframe_at(&self, time: i64) -> u32 {
        let mut last = 0u32;
        let mut at = 0i64;
        for (count, length) in &self.times {
            let end = at.saturating_add(lasting(*count, *length));
            if end > time {
                last = last.saturating_add(((time - at).max(0) / i64::from(*length).max(1)) as u32);
                break;
            }
            at = end;
            last = last.saturating_add(*count);
        }
        let last = last.min(self.sizes.count.saturating_sub(1));
        if self.key_count() == 0 {
            return last;
        }
        // Decoded by then, but perhaps shown later. The one after may be shown early. Keyframes
        // are shown in the order they are decoded in.
        let (mut low, mut high) = (0, self.keys_before(last.saturating_add(2)).max(1) - 1);
        while low < high {
            let middle = low + (high - low).div_ceil(2);
            if self.key(middle).is_some_and(|key| self.shown(key) > time) { high = middle - 1 } else { low = middle }
        }
        self.key(low).unwrap_or(0)
    }

    /// When a sample is shown, by the track's clock.
    fn shown(&self, sample: u32) -> i64 {
        let mut left = sample;
        let mut time = 0i64;
        for (count, length) in &self.times {
            let n = left.min(*count);
            time = time.saturating_add(lasting(n, *length));
            left -= n;
            if left == 0 {
                break;
            }
        }
        let mut left = sample;
        for (count, offset) in &self.offsets {
            if left < *count {
                return time.saturating_add(i64::from(*offset));
            }
            left -= count;
        }
        time
    }
}

/// How long a run of `count` samples lasts.
fn lasting(count: u32, length: u32) -> i64 {
    (u64::from(count) * u64::from(length)).min(i64::MAX as u64) as i64
}

fn pairs<'a>(b: &Bytes<'a>, count: u32) -> impl Iterator<Item = (u32, u32)> + use<'a> {
    let entries = b.rest().as_chunks::<8>().0.iter().take(count as usize);
    entries.filter_map(|entry| Some((be32(entry, 0)?, be32(entry, 4)?)))
}

/// A sample's place, by the track's clock.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    pub offset: u64,
    pub size: u32,
    pub dts: i64,
    pub shown: i32,
    pub length: u32,
    pub key: bool,
    pub description: u32,
}

/// Reads a table one sample after another.
#[derive(Clone, Default)]
pub(crate) struct Cursor {
    sample: u32,
    dts: i64,
    /// Where it stands in each list of runs, and how far into the run.
    time: (usize, u32),
    offset: (usize, u32),
    run: usize,
    chunk: u32,
    in_chunk: u32,
    at: u64,
    key: usize,
}

impl Cursor {
    /// A cursor before sample `sample`.
    pub fn at(table: &Table, sample: u32) -> Cursor {
        let mut cursor = Cursor { sample, key: table.keys_before(sample), ..Cursor::default() };
        let mut left = sample;
        while let Some((count, length)) = table.times.get(cursor.time.0) {
            let n = left.min(*count);
            cursor.dts = cursor.dts.saturating_add(lasting(n, *length));
            left -= n;
            if n < *count {
                cursor.time.1 = n;
                break;
            }
            cursor.time.0 += 1;
        }
        let mut left = sample;
        while let Some((count, _)) = table.offsets.get(cursor.offset.0) {
            if left < *count {
                cursor.offset.1 = left;
                break;
            }
            left -= count;
            cursor.offset.0 += 1;
        }
        let mut left = sample;
        while let Some((first, each, _)) = table.runs.get(cursor.run) {
            let first = first.saturating_sub(1).max(cursor.chunk);
            let next = table.runs.get(cursor.run + 1).map_or(table.chunk_count(), |r| r.0.saturating_sub(1));
            let chunks = next.saturating_sub(first);
            if let Some(chunk) = left.checked_div(*each).filter(|chunk| *chunk < chunks) {
                cursor.chunk = first + chunk;
                cursor.in_chunk = left % each;
                break;
            }
            left -= chunks.saturating_mul(*each).min(left);
            cursor.run += 1;
            cursor.chunk = next.max(first);
        }
        let inside = cursor.in_chunk;
        cursor.at = table.chunk(cursor.chunk).unwrap_or(0);
        let before = if table.sizes.bits == 0 {
            u64::from(inside) * u64::from(table.sizes.fixed)
        } else {
            (sample - inside..sample).map(|n| u64::from(table.sizes.of(n).unwrap_or(0))).sum()
        };
        cursor.at = cursor.at.saturating_add(before);
        cursor
    }

    /// The time decoding goes on at.
    pub fn dts(&self) -> i64 {
        self.dts
    }

    /// Goes on at `dts`, in a file whose samples come in fragments.
    pub fn start_at(&mut self, dts: i64) {
        self.dts = dts;
    }

    /// The sample it stands before; none after the last.
    pub fn place(&self, table: &Table) -> Option<Place> {
        let size = table.sizes.of(self.sample)?;
        if self.chunk >= table.chunk_count() {
            return None;
        }
        let (_, _, description) = *table.runs.get(self.run)?;
        Some(Place {
            offset: self.at,
            size,
            dts: self.dts,
            shown: table.offsets.get(self.offset.0).map_or(0, |(_, offset)| *offset),
            length: table.times.get(self.time.0).map_or(0, |(_, length)| *length),
            key: table.keys.is_none() || table.key(self.key) == Some(self.sample),
            description,
        })
    }

    /// The samples left in its chunk, itself counted: they lie one behind the other.
    pub fn left_in_chunk(&self, table: &Table) -> u32 {
        table.runs.get(self.run).map_or(0, |(_, each, _)| each.saturating_sub(self.in_chunk))
    }

    pub fn advance(&mut self, table: &Table) {
        let size = table.sizes.of(self.sample).unwrap_or(0);
        if table.key(self.key) == Some(self.sample) {
            self.key += 1;
        }
        self.sample = self.sample.saturating_add(1);
        self.at = self.at.saturating_add(u64::from(size));
        if let Some((count, length)) = table.times.get(self.time.0) {
            self.dts = self.dts.saturating_add(i64::from(*length));
            step(&mut self.time, *count);
            while table.times.get(self.time.0).is_some_and(|(count, _)| *count == 0) {
                self.time.0 += 1;
            }
        }
        if let Some((count, _)) = table.offsets.get(self.offset.0) {
            step(&mut self.offset, *count);
            while table.offsets.get(self.offset.0).is_some_and(|(count, _)| *count == 0) {
                self.offset.0 += 1;
            }
        }
        let Some((_, each, _)) = table.runs.get(self.run) else { return };
        self.in_chunk += 1;
        if self.in_chunk >= *each {
            self.in_chunk = 0;
            self.chunk += 1;
            while table.runs.get(self.run + 1).is_some_and(|next| self.chunk + 1 >= next.0) {
                self.run += 1;
            }
            self.at = table.chunk(self.chunk).unwrap_or(0);
        }
    }
}

fn step(place: &mut (usize, u32), count: u32) {
    place.1 += 1;
    if place.1 >= count {
        *place = (place.0 + 1, 0);
    }
}

/// A time of a track's clock in ticks.
pub(crate) fn scaled(time: i64, scale: u32) -> Ticks {
    let ticks = i128::from(time) * i128::from(SECOND) / i128::from(scale.max(1));
    ticks.clamp(i128::from(-FAR), i128::from(FAR)) as Ticks
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_be_bytes()).collect()
    }

    fn table() -> Table {
        let mut table = Table::default();
        table.read(b"stts", &words(&[0, 2, 5, 10, 4, 20]));
        table.read(b"ctts", &words(&[0, 3, 1, 20, 4, 0, 4, 10]));
        // Two chunks of three, then of one.
        table.read(b"stsc", &words(&[0, 2, 1, 3, 1, 3, 1, 2]));
        table.read(b"stsz", &words(&[0, 0, 9, 1, 2, 3, 4, 5, 6, 7, 8, 9]));
        table.read(b"stco", &words(&[0, 5, 100, 200, 300, 400, 500]));
        table.read(b"stss", &words(&[0, 3, 1, 4, 8]));
        table
    }

    #[test]
    fn samples_come_one_after_another_from_anywhere() {
        let table = table();
        let mut cursor = Cursor::at(&table, 0);
        let mut all = Vec::new();
        while let Some(place) = cursor.place(&table) {
            all.push(place);
            cursor.advance(&table);
        }
        assert_eq!(all.iter().map(|p| p.offset).collect::<Vec<_>>(), [100, 101, 103, 200, 204, 209, 300, 400, 500]);
        assert_eq!(all.iter().map(|p| p.dts).collect::<Vec<_>>(), [0, 10, 20, 30, 40, 50, 70, 90, 110]);
        assert_eq!(all.iter().map(|p| p.shown).collect::<Vec<_>>(), [20, 0, 0, 0, 0, 10, 10, 10, 10]);
        assert_eq!(all.iter().filter(|p| p.key).map(|p| p.dts).collect::<Vec<_>>(), [0, 30, 90]);
        assert_eq!((all[5].description, all[6].description), (1, 2));
        for (from, place) in all.iter().enumerate() {
            let cursor = Cursor::at(&table, from as u32);
            assert_eq!(cursor.place(&table).as_ref(), Some(place), "from {from}");
        }
        assert_eq!(Cursor::at(&table, 9).place(&table), None);
        assert_eq!(Cursor::at(&table, 900).place(&table), None);
    }

    #[test]
    fn keyframes_by_the_time_they_are_shown() {
        let table = table();
        let at = |time| table.keyframe_at(time);
        assert_eq!([at(0), at(29), at(30), at(89), at(99), at(100), at(5000)], [0, 0, 3, 3, 3, 7, 7]);
        assert_eq!(Table::default().keyframe_at(5), 0);
    }

    #[test]
    fn small_sizes() {
        let mut table = Table::default();
        table.read(b"stz2", &[&words(&[0, 4, 3])[..], &[0x12, 0x30]].concat());
        assert_eq!([0, 1, 2, 3].map(|n| table.sizes.of(n)), [Some(1), Some(2), Some(3), None]);
        table.read(b"stz2", &[&words(&[0, 16, 9])[..], &[0x12, 0x30]].concat());
        assert_eq!([0, 1].map(|n| table.sizes.of(n)), [Some(0x1230), None], "no more than there are");
    }
}

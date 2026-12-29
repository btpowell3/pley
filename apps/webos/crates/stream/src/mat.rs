//! The bytes of a burst: IEC 61937's header, then a MAT frame, which holds TrueHD's units between
//! codes of its own at its start, its middle and its end. A unit that meets a code goes on after
//! it, and one that meets the end goes on in the next burst.

/// A burst's size in bytes, header and the zeros after its frame included: 24 units' time.
pub const BURST: usize = 61_440;

/// The bytes of a burst a unit's time takes.
pub(crate) const SLOT: i64 = 2560;

/// IEC 61937's sync words, its data type (22, MAT) and the frame's length in bytes.
const HEADER: [u8; 8] = [0xF8, 0x72, 0x4E, 0x1F, 0x00, 0x16, 0xEF, 0xF0];
const START: [u8; 20] = [
    0x07, 0x9E, 0x00, 0x03, 0x84, 0x01, 0x01, 0x01, 0x80, 0x00, 0x56, 0xA5, 0x3B, 0xF4, 0x81, 0x83, 0x49, 0x80, 0x77,
    0xE0,
];
const MIDDLE: [u8; 12] = [0xC3, 0xC1, 0x42, 0x49, 0x3B, 0xFA, 0x82, 0x83, 0x49, 0x80, 0x77, 0xE0];
const END: [u8; 16] = [0xC3, 0xC2, 0xC0, 0xC4, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x97, 0x11];

/// Where the units start, and the codes among them.
pub(crate) const DATA_AT: usize = HEADER.len() + START.len();
pub(crate) const MIDDLE_AT: usize = 30_716;
pub(crate) const RESUME_AT: usize = MIDDLE_AT + MIDDLE.len();
pub(crate) const END_AT: usize = 61_416;

/// Where a unit due as a run of bursts starts would go: the start code takes some of its time.
const ORIGIN: i64 = HEADER.len() as i64;

/// A run of bursts, one after another without a break, written front to back. Places in it are
/// in bytes from the first one's start, the codes counted.
pub(crate) struct Frames {
    /// The burst being filled: its codes in place, zeros where nothing was written.
    bytes: Box<[u8]>,
    at: usize,
    index: i64,
}

impl Frames {
    pub fn new() -> Frames {
        let mut bytes = vec![0; BURST].into_boxed_slice();
        bytes[..HEADER.len()].copy_from_slice(&HEADER);
        bytes[HEADER.len()..DATA_AT].copy_from_slice(&START);
        bytes[MIDDLE_AT..RESUME_AT].copy_from_slice(&MIDDLE);
        bytes[END_AT..END_AT + END.len()].copy_from_slice(&END);
        Frames { bytes, at: DATA_AT, index: 0 }
    }

    /// Starts a new run, without what the last burst held.
    pub fn start(&mut self) {
        self.clear();
        self.index = 0;
    }

    /// Which burst of the run is being filled.
    pub fn index(&self) -> i64 {
        self.index
    }

    /// How far past `due` bytes of the run's time the writing already is; negative before it.
    pub fn late(&self, due: i64) -> i64 {
        self.index * BURST as i64 + self.at as i64 - ORIGIN - due
    }

    /// Leaves zeros up to `due`. Each burst this fills goes to `full`, with its place in the run.
    pub fn pad(&mut self, due: i64, full: &mut impl FnMut(i64, &[u8])) {
        while let late @ ..0 = self.late(due) {
            let room = self.room();
            self.advance(usize::try_from(-late).map_or(room, |n| n.min(room)), full);
        }
    }

    /// Writes a unit where the writing is.
    pub fn put(&mut self, mut unit: &[u8], full: &mut impl FnMut(i64, &[u8])) {
        while !unit.is_empty() {
            let (now, rest) = unit.split_at(self.room().min(unit.len()));
            self.bytes[self.at..self.at + now.len()].copy_from_slice(now);
            self.advance(now.len(), full);
            unit = rest;
        }
    }

    /// Fills the burst being written with zeros, when it holds anything.
    pub fn finish(&mut self, full: &mut impl FnMut(i64, &[u8])) {
        if self.at > DATA_AT {
            full(self.index, &self.bytes);
            self.clear();
            self.index += 1;
        }
    }

    /// Bytes up to the next code.
    fn room(&self) -> usize {
        if self.at < MIDDLE_AT { MIDDLE_AT - self.at } else { END_AT - self.at }
    }

    /// Goes on by `count` bytes, no more than [`Frames::room`], and over the code they reach.
    fn advance(&mut self, count: usize, full: &mut impl FnMut(i64, &[u8])) {
        self.at += count;
        if self.at == MIDDLE_AT {
            self.at = RESUME_AT;
        } else if self.at == END_AT {
            self.finish(full);
        }
    }

    fn clear(&mut self) {
        self.bytes[DATA_AT..MIDDLE_AT].fill(0);
        self.bytes[RESUME_AT..END_AT].fill(0);
        self.at = DATA_AT;
    }
}

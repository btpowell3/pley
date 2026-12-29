//! The bits of a NAL unit's payload, read and written, and the emulation prevention bytes between
//! the payload and the stream: a `03` after every two zero bytes that a small byte would follow.

/// Reads bits, first to last. Every read past the end is `None`.
#[derive(Clone)]
pub(crate) struct Reader<'a> {
    data: &'a [u8],
    /// In bits.
    at: usize,
}

impl<'a> Reader<'a> {
    pub fn new(data: &'a [u8]) -> Self {
        Self { data, at: 0 }
    }

    /// How many bits were read.
    pub fn position(&self) -> usize {
        self.at
    }

    pub fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at)
    }

    /// `count` bits, 32 at most.
    pub fn bits(&mut self, count: u32) -> Option<u32> {
        if count > 32 || self.left() < count as usize {
            return None;
        }
        if count == 0 {
            return Some(0);
        }
        // At most 32 bits from any bit of a byte: five bytes hold them.
        let first = self.at / 8;
        let mut window = 0u64;
        for i in 0..5 {
            window = (window << 8) | u64::from(self.data.get(first + i).copied().unwrap_or(0));
        }
        let shift = 40 - (self.at % 8) as u32 - count;
        self.at += count as usize;
        Some(((window >> shift) & ((1u64 << count) - 1)) as u32)
    }

    pub fn flag(&mut self) -> Option<bool> {
        self.bits(1).map(|bit| bit == 1)
    }

    pub fn skip(&mut self, count: usize) -> Option<()> {
        if self.left() < count {
            return None;
        }
        self.at += count;
        Some(())
    }

    /// Unsigned Exp-Golomb, `ue(v)`: up to 2^32 - 2, as the standard has it.
    pub fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.bits(zeros)?)
    }

    /// Unsigned Exp-Golomb that may be `most` at most.
    pub fn ue_up_to(&mut self, most: u32) -> Option<u32> {
        self.ue().filter(|value| *value <= most)
    }

    /// Signed Exp-Golomb, `se(v)`.
    pub fn se(&mut self) -> Option<i32> {
        let code = i64::from(self.ue()?);
        Some(if code % 2 == 1 { (code + 1) / 2 } else { -(code / 2) } as i32)
    }

    /// Goes to the next byte boundary, whatever the bits up to it are.
    pub fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }
}

/// Writes bits, first to last.
#[derive(Clone, Default)]
pub(crate) struct Writer {
    bytes: Vec<u8>,
    /// Bits of the last byte that are taken: 0 when the next bit starts a byte.
    taken: u32,
}

impl Writer {
    pub fn with_capacity(bytes: usize) -> Self {
        Self { bytes: Vec::with_capacity(bytes), taken: 0 }
    }

    /// The low `count` bits of `value`, 32 at most.
    pub fn bits(&mut self, count: u32, value: u32) {
        debug_assert!(count <= 32 && (count == 32 || value >> count == 0), "{value} in {count} bits");
        let mut left = count;
        while left > 0 {
            if self.taken == 0 {
                self.bytes.push(0);
            }
            let room = 8 - self.taken;
            let now = room.min(left);
            let part = (value >> (left - now)) & ((1u32 << now) - 1);
            if let Some(last) = self.bytes.last_mut() {
                *last |= (part << (room - now)) as u8;
            }
            self.taken = (self.taken + now) % 8;
            left -= now;
        }
    }

    pub fn flag(&mut self, flag: bool) {
        self.bits(1, flag.into());
    }

    pub fn ue(&mut self, value: u32) {
        let code = u64::from(value) + 1;
        let length = 64 - code.leading_zeros();
        self.bits(length - 1, 0);
        if length > 32 {
            // Only 2^32 - 1, which the syntax never has.
            self.bits(1, 1);
            self.bits(32, 0);
        } else {
            self.bits(length, code as u32);
        }
    }

    pub fn se(&mut self, value: i32) {
        let value = i64::from(value);
        let code = if value > 0 { 2 * value - 1 } else { -2 * value };
        self.ue(code.min(i64::from(u32::MAX) - 1) as u32);
    }

    /// The next `count` bits of `from`. `None` when it ends before.
    pub fn copy(&mut self, from: &mut Reader, count: usize) -> Option<()> {
        let mut left = count;
        while left > 0 {
            let now = left.min(32) as u32;
            self.bits(now, from.bits(now)?);
            left -= now as usize;
        }
        Some(())
    }

    /// Zero bits up to the next byte boundary.
    pub fn align(&mut self) {
        self.taken = 0;
    }

    /// A one bit, then zeros up to the byte boundary: how payloads and slice headers end.
    pub fn stop(&mut self) {
        self.flag(true);
        self.align();
    }

    pub fn is_aligned(&self) -> bool {
        self.taken == 0
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn into_bytes(self) -> Vec<u8> {
        self.bytes
    }
}

/// The payload of `data` without its emulation prevention bytes: of at most `most` bytes, the start
/// when it is longer. Returns how many bytes of `data` that took.
pub(crate) fn unescape(data: &[u8], most: usize, payload: &mut Vec<u8>) -> usize {
    payload.clear();
    let mut zeros = 0;
    for (i, &byte) in data.iter().enumerate() {
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        if payload.len() == most {
            return i;
        }
        payload.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    data.len()
}

/// How many bytes of `data` hold the first `count` bytes of its payload.
pub(crate) fn escaped_length(data: &[u8], count: usize) -> usize {
    let mut zeros = 0;
    let mut seen = 0;
    for (i, &byte) in data.iter().enumerate() {
        if seen == count {
            return i;
        }
        if zeros >= 2 && byte == 3 {
            zeros = 0;
            continue;
        }
        seen += 1;
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    data.len()
}

/// Appends `payload` with the emulation prevention bytes it needs.
pub(crate) fn escape(payload: &[u8], out: &mut Vec<u8>) {
    out.reserve(payload.len() + payload.len() / 64 + 1);
    let mut zeros = 0;
    for &byte in payload {
        if zeros >= 2 && byte <= 3 {
            out.push(3);
            zeros = 0;
        }
        out.push(byte);
        zeros = if byte == 0 { zeros + 1 } else { 0 };
    }
    if zeros > 0 {
        // A NAL unit never ends in a zero byte.
        out.push(3);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_reads_back() {
        let mut w = Writer::default();
        for value in [0u32, 1, 2, 7, 8, 254, 255, 65_535, 1 << 20, u32::MAX - 1] {
            w.ue(value);
        }
        for value in [0i32, 1, -1, 17, -16_384, i32::MAX, -i32::MAX] {
            w.se(value);
        }
        w.bits(3, 5);
        w.bits(32, 0xDEAD_BEEF);
        w.bits(0, 0);
        w.stop();
        assert!(w.is_aligned());
        let bytes = w.into_bytes();
        let mut r = Reader::new(&bytes);
        for value in [0u32, 1, 2, 7, 8, 254, 255, 65_535, 1 << 20, u32::MAX - 1] {
            assert_eq!(r.ue(), Some(value));
        }
        for value in [0i32, 1, -1, 17, -16_384, i32::MAX, -i32::MAX] {
            assert_eq!(r.se(), Some(value));
        }
        assert_eq!((r.bits(3), r.bits(32), r.bits(0)), (Some(5), Some(0xDEAD_BEEF), Some(0)));
        assert_eq!(r.flag(), Some(true), "the stop bit");
        r.align();
        assert_eq!((r.left(), r.flag(), r.bits(1), r.ue()), (0, None, None, None));
    }

    #[test]
    fn bits_copy_across_byte_boundaries() {
        let source: Vec<u8> = (0..32u8).map(|i| i.wrapping_mul(37)).collect();
        for (skip, count) in [(0, 256), (3, 200), (7, 1), (13, 33)] {
            let mut w = Writer::default();
            w.bits(5, 9);
            let mut r = Reader::new(&source);
            r.skip(skip).unwrap();
            w.copy(&mut r, count).unwrap();
            let (mut a, mut b) = (Reader::new(&source), Reader::new(w.bytes()));
            a.skip(skip).unwrap();
            b.skip(5).unwrap();
            assert!((0..count).all(|_| a.flag() == b.flag()));
        }
        assert_eq!(Writer::default().copy(&mut Reader::new(&source), 257), None);
    }

    #[test]
    fn emulation_prevention_comes_and_goes() {
        let payload = [0, 0, 0, 0, 0, 1, 5, 0, 0, 3, 0, 0, 4, 0, 0];
        let mut stream = Vec::new();
        escape(&payload, &mut stream);
        assert_eq!(stream, [0, 0, 3, 0, 0, 3, 0, 1, 5, 0, 0, 3, 3, 0, 0, 4, 0, 0, 3]);
        let mut back = Vec::new();
        assert_eq!(unescape(&stream, usize::MAX, &mut back), stream.len());
        assert_eq!(back, payload);
        for count in 0..payload.len() {
            let taken = escaped_length(&stream, count);
            unescape(&stream[..taken], usize::MAX, &mut back);
            assert_eq!(back, payload[..count], "{count}");
            unescape(&stream, count, &mut back);
            assert_eq!(back, payload[..count], "{count}");
        }
    }
}

//! Reading bits and big-endian numbers out of bytes that may be cut short: every read says so
//! instead of running past the end.

/// Bits, most significant first, as MPEG's and Dolby's headers are written.
#[derive(Clone)]
pub(crate) struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl<'a> Bits<'a> {
    pub fn new(data: &'a [u8]) -> Bits<'a> {
        Bits { data, at: 0 }
    }

    /// The place of the next bit.
    pub fn position(&self) -> usize {
        self.at
    }

    pub fn left(&self) -> usize {
        (self.data.len() * 8).saturating_sub(self.at)
    }

    pub fn flag(&mut self) -> Option<bool> {
        let byte = *self.data.get(self.at / 8)?;
        let bit = byte >> (7 - self.at % 8) & 1;
        self.at += 1;
        Some(bit == 1)
    }

    /// The next `n` bits (32 at most) as a number.
    pub fn read(&mut self, n: usize) -> Option<u32> {
        debug_assert!(n <= 32);
        if n > self.left() {
            return None;
        }
        let first = self.at / 8;
        let mut window = 0u64;
        for i in 0..8 {
            window = window << 8 | u64::from(self.data.get(first + i).copied().unwrap_or(0));
        }
        self.at += n;
        if n == 0 {
            return Some(0);
        }
        Some((window << ((self.at - n) % 8) >> (64 - n)) as u32)
    }

    pub fn skip(&mut self, n: usize) -> Option<()> {
        if n > self.left() {
            return None;
        }
        self.at += n;
        Some(())
    }

    pub fn align(&mut self) {
        self.at = self.at.div_ceil(8) * 8;
    }

    /// An unsigned Exp-Golomb number.
    pub fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while !self.flag()? {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        Some((1u32 << zeros) - 1 + self.read(zeros)?)
    }

    /// A signed Exp-Golomb number.
    pub fn se(&mut self) -> Option<i32> {
        let n = i64::from(self.ue()?);
        Some(if n % 2 == 0 { -(n / 2) } else { (n + 1) / 2 } as i32)
    }
}

/// Whole bytes, big-endian, as MP4's boxes are written.
#[derive(Clone)]
pub(crate) struct Bytes<'a> {
    data: &'a [u8],
}

impl<'a> Bytes<'a> {
    pub fn new(data: &'a [u8]) -> Bytes<'a> {
        Bytes { data }
    }

    pub fn left(&self) -> usize {
        self.data.len()
    }

    pub fn rest(&self) -> &'a [u8] {
        self.data
    }

    pub fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.data.split_at_checked(n)?;
        self.data = rest;
        Some(taken)
    }

    pub fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }

    pub fn u8(&mut self) -> Option<u8> {
        self.take(1).map(|b| b[0])
    }

    pub fn u16(&mut self) -> Option<u16> {
        self.take(2).map(|b| u16::from_be_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self) -> Option<u32> {
        self.take(4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes)
    }

    pub fn i32(&mut self) -> Option<i32> {
        self.u32().map(|n| n as i32)
    }

    pub fn u64(&mut self) -> Option<u64> {
        self.take(8).and_then(|b| b.try_into().ok()).map(u64::from_be_bytes)
    }
}

pub(crate) fn be32(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_be_bytes)
}

pub(crate) fn le16(data: &[u8], at: usize) -> Option<u16> {
    data.get(at..at + 2).and_then(|b| b.try_into().ok()).map(u16::from_le_bytes)
}

pub(crate) fn le32(data: &[u8], at: usize) -> Option<u32> {
    data.get(at..at + 4).and_then(|b| b.try_into().ok()).map(u32::from_le_bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_come_in_order_and_stop_at_the_end() {
        let mut b = Bits::new(&[0b1010_0101, 0xFF, 0x00, 0x12, 0x34]);
        assert_eq!(b.read(3), Some(0b101));
        assert_eq!(b.read(7), Some(0b0010111));
        assert_eq!(b.flag(), Some(true));
        assert_eq!(b.left(), 29);
        assert_eq!(b.read(29), Some(0x1F00_1234));
        assert_eq!(b.read(1), None);
        assert_eq!(b.flag(), None);
    }

    #[test]
    fn exp_golomb_numbers() {
        // 1, 010, 011, 00100 as unsigned: 0, 1, 2, 3; signed: 0, 1, -1, 2.
        let data = [0b1010_0110, 0b0100_0000];
        let mut b = Bits::new(&data);
        assert_eq!([b.ue(), b.ue(), b.ue(), b.ue()], [Some(0), Some(1), Some(2), Some(3)]);
        let mut b = Bits::new(&data);
        assert_eq!([b.se(), b.se(), b.se(), b.se()], [Some(0), Some(1), Some(-1), Some(2)]);
        assert_eq!(Bits::new(&[0; 8]).ue(), None, "never ends");
    }
}

//! Dolby Vision's metadata read, and its composition computed the long way, both written from ETSI
//! GS CCM 001 (clauses 5.3 and 5.4) for the tests alone.

use super::parse::{self, Bits};

#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Polynomial(Vec<f64>),
    /// The constant, then seven for each order.
    Mmr(Vec<f64>),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Metadata {
    pub smaller: bool,
    pub no_residual: bool,
    pub pivots: [Vec<u64>; 3],
    pub pieces: [Vec<Piece>; 3],
    /// The middle, largest value, step and threshold of each color's residual.
    pub residual: Vec<(f64, f64, f64, f64)>,
    /// The first matrix, from YCbCr to RGB.
    pub matrix: Vec<i64>,
    /// The rest of the display management data: the other matrix, the source's range and size, and
    /// the bytes of the blocks.
    pub display: Vec<u64>,
}

/// Reads a unit of type 62 that carries its own mapping.
pub fn metadata(unit: &[u8]) -> Metadata {
    assert_eq!(parse::kind(unit), 62);
    let (data, _) = parse::payload(unit);
    assert_eq!((data[0], data[data.len() - 1]), (25, 0x80));
    let end = data.len() - 5;
    let mut sum = 0xFFFF_FFFFu32;
    for byte in &data[1..end] {
        for bit in (0..8).rev() {
            let one = (sum >> 31 ^ u32::from(*byte) >> bit) & 1 == 1;
            sum = sum << 1 ^ if one { 0x04C1_1DB7 } else { 0 };
        }
    }
    assert_eq!(sum.to_be_bytes(), data[end..end + 4], "the checksum");
    let b = &mut Bits { data: &data[..end], at: 8 };
    let mut m = Metadata::default();
    assert_eq!(b.u(6), 2);
    b.u(11);
    b.u(4);
    b.u(4);
    assert!(b.flag());
    b.flag();
    assert_eq!(b.u(2), 0);
    let bits = b.ue() as usize;
    b.u(2);
    b.flag();
    assert_eq!((b.ue(), b.ue() & 0xFF, b.ue()), (2, 2, 4), "10, 10 and 12 bits");
    b.flag();
    assert_eq!(b.u(3), 0);
    m.smaller = b.flag();
    m.no_residual = b.flag();
    let with_display = b.flag();
    assert!(!b.flag(), "the mapping of the last one");
    (0..3).for_each(|_| assert_eq!(b.ue(), 0));
    for pivots in &mut m.pivots {
        let count = b.ue() + 2;
        let mut at = 0;
        for _ in 0..count {
            at += b.u(10);
            pivots.push(at);
        }
    }
    if !m.no_residual {
        assert_eq!(b.u(3), 0);
        b.u(20);
    }
    assert_eq!((b.ue(), b.ue()), (0, 0));
    let one = (1u64 << bits) as f64;
    for color in 0..3 {
        for _ in 1..m.pivots[color].len() {
            let signed = |b: &mut Bits| b.se() as f64 + b.u(bits) as f64 / one;
            let piece = if b.ue() == 0 {
                let order = b.ue() + 1;
                assert!(order > 1 || !b.flag());
                Piece::Polynomial((0..=order).map(|_| signed(b)).collect())
            } else {
                let order = b.u(2) + 1;
                Piece::Mmr((0..1 + 7 * order).map(|_| signed(b)).collect())
            };
            m.pieces[color].push(piece);
        }
    }
    if !m.no_residual {
        for _ in 0..3 {
            let middle = b.u(10) as f64;
            let mut unsigned = || b.ue() as f64 + b.u(bits) as f64 / one;
            m.residual.push((middle, unsigned(), unsigned(), unsigned()));
        }
    }
    if with_display {
        (0..3).for_each(|_| assert!(b.ue() < 256));
        m.matrix = (0..9).map(|_| b.u(16) as i64).collect();
        m.display = (0..3).map(|_| b.u(32)).collect();
        m.display.extend((0..9).map(|_| b.u(16)));
        m.display.extend([16, 16, 16, 32, 5, 2, 2, 2, 12, 12, 10].map(|bits| b.u(bits)));
        let blocks = b.ue();
        b.at = b.at.next_multiple_of(8);
        for _ in 0..blocks {
            let length = b.ue();
            m.display.extend([length, b.u(8)]);
            m.display.extend((0..length).map(|_| b.u(8)));
        }
    }
    m
}

impl Metadata {
    /// Clause 5.4.2: a sample bent by its color's curve, from 0 to 1. `colors` are the three samples
    /// at its place, of 1024 values.
    pub fn bend(&self, color: usize, colors: [f64; 3]) -> f64 {
        let limit = |color: usize| {
            let pivots = &self.pivots[color];
            colors[color].clamp(pivots[0] as f64, pivots[pivots.len() - 1] as f64) / 1024.0
        };
        let pivots = &self.pivots[color];
        let last = pivots.len() - 2;
        let index = (0..last).find(|index| colors[color] < pivots[index + 1] as f64).unwrap_or(last);
        match &self.pieces[color][index] {
            Piece::Polynomial(c) => {
                let s = limit(color);
                c[0] + c[1] * s + c.get(2).map_or(0.0, |c| c * s * s)
            }
            Piece::Mmr(c) => {
                let [y, u, v] = [limit(0), limit(1), limit(2)];
                let terms = [y, u, v, y * u, y * v, u * v, y * u * v];
                let mut sum = c[0];
                for (order, c) in c[1..].chunks(7).enumerate() {
                    sum += c.iter().zip(terms).map(|(c, term)| c * term.powi(order as i32 + 1)).sum::<f64>();
                }
                sum
            }
        }
        .clamp(0.0, 65535.0 / 65536.0)
    }

    /// Clause 5.4.3.2: what an enhancement sample adds, from 0 to 1.
    pub fn residue(&self, color: usize, sample: f64) -> f64 {
        let (middle, most, step, threshold) = self.residual[color];
        let distance = sample - middle;
        if distance.abs() < 0.5 {
            // An enlarged picture's samples lie between whole numbers. A stretch of the ramp here
            // keeps the sum of its two sides.
            return distance * 2.0 * threshold;
        }
        (distance.signum() * ((distance.abs() - 0.5) * step + threshold)).clamp(-most, most)
    }
}

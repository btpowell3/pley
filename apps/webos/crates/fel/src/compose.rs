//! The composition: what Dolby Vision's profile 7 makes of the two layers, as a weighted prediction
//! the TV's decoder can compute.
//!
//! Dolby's composer (ETSI GS CCM 001, clause 5.4) bends the base layer with the metadata's curves,
//! `f(base)`, and adds a residual, the enhancement layer's distance from its middle times a step:
//!
//! `finished = f(base) + step × (enhancement − middle)`
//!
//! A decoder's weighted prediction can add the two layers but not bend one. The metadata that goes
//! with the made picture can: a profile 8.1 stream has the same curves. So the residual is added
//! before the bend, enlarged by what the bend takes from it, its slope `f'`:
//!
//! `made = base + step / f' × (enhancement − middle)`
//!
//! and the TV shows `f(made)`, which is close to `f(base) + step × (enhancement − middle)`.
//!
//! The slope is one number for the picture, where the curve has one for each brightness. The curves
//! hardly differ from a straight line, by a few percent, and that share of the residual is what this
//! leaves out. The rest of the error is that the made picture has 10 bits where Dolby's has 12.

use crate::bits::Writer;
use crate::rpu::{Curve, Piece, Residual, Rpu};

/// How the made picture adds the base layer's picture and the enhancement layer's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Weights {
    /// Luma, Cb, Cr.
    colors: [Weight; 3],
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Weight {
    /// In 1/128: 128 is the whole picture.
    enhancement: i32,
    /// Added at the end, in steps of two of the 1024 values.
    offset: i32,
}

/// The weight of a whole picture. The prediction halves the sum of both, so this stands for 1 with a
/// denominator of 64.
const WHOLE: i32 = 2 << DENOMINATOR;
/// The base-2 logarithm of the weights' denominator: the largest that can still double a picture.
const DENOMINATOR: u32 = 6;
/// The largest distance of a weight from the denominator.
const LARGEST: i32 = 127;

/// The slopes a curve may have for a residual to go through it.
const SLOPES: std::ops::RangeInclusive<f64> = 0.2..=4.0;
/// The brightness, in 1/64 of the range, over which a curve's slope is averaged: film's, from black to about
/// 1,000 nits.
const SEEN: std::ops::RangeInclusive<u32> = 4..=48;

impl Weights {
    /// The base layer's picture as it is.
    pub fn base() -> Self {
        Self { colors: [Weight { enhancement: 0, offset: 0 }; 3] }
    }

    /// Both layers' as the metadata says. `None` when it adds no residual to the brightness, or one
    /// that can't be expressed. A color that can't have its residual goes without.
    pub fn both(rpu: &Rpu) -> Option<Self> {
        if (rpu.header.bl_depth, rpu.header.el_depth()) != (10, 10) || rpu.is_minimal() {
            return None;
        }
        let residual = rpu.mapping.residual.as_ref()?;
        let none = Weight { enhancement: 0, offset: 0 };
        let color = |color: usize| Weight::new(rpu, color, &residual[color]);
        let luma = color(0).filter(|luma| luma.enhancement > 0)?;
        Some(Self { colors: [luma, color(1).unwrap_or(none), color(2).unwrap_or(none)] })
    }

    /// As `pred_weight_table`, for one picture in each list: the base layer's, then the other's.
    pub fn write(&self, w: &mut Writer) {
        let one = 1 << DENOMINATOR;
        w.ue(DENOMINATOR);
        w.se(0);
        for base in [true, false] {
            w.bits(2, 0b11);
            for (color, weight) in self.colors.iter().enumerate() {
                let value = if base { WHOLE } else { weight.enhancement };
                // Each list brings half the offset.
                let offset = if base { weight.offset / 2 } else { weight.offset - weight.offset / 2 };
                w.se(value - one);
                if color == 0 {
                    w.se(offset);
                } else {
                    // Chroma offsets are coded as the distance from one that keeps gray gray.
                    w.se(offset - 128 + ((128 * value) >> DENOMINATOR));
                }
            }
        }
    }
}

impl Weight {
    fn new(rpu: &Rpu, color: usize, residual: &Residual) -> Option<Self> {
        let step = residual.slope as f64 / (1i64 << rpu.header.denominator) as f64 * 1024.0;
        let slope = slope(rpu, color).filter(|slope| SLOPES.contains(slope))?;
        let enhancement = (step / slope * f64::from(WHOLE)).round();
        if !(0.0..=f64::from((1 << DENOMINATOR) + LARGEST)).contains(&enhancement) {
            return None;
        }
        let enhancement = enhancement as i32;
        // The middle's share is taken away again, in steps of two values. With a middle of 512, which
        // every film has, it is a multiple of four.
        let offset = -(residual.offset as i32 * enhancement + WHOLE) / (2 * WHOLE);
        (offset >= -2 * LARGEST).then_some(Self { enhancement, offset })
    }
}

/// How steeply a color's curve rises, on average over what films show. `None` when it isn't a number.
fn slope(rpu: &Rpu, color: usize) -> Option<f64> {
    let curve = &rpu.mapping.curves[color];
    let one = (1i64 << rpu.header.denominator) as f64;
    let mut slopes = Vec::with_capacity(48);
    for step in SEEN {
        let at = f64::from(step) / 64.0;
        let bend = |distance: f64| {
            let mut colors = [at, 0.5, 0.5];
            colors[color] += distance;
            bent(curve, one, colors, color)
        };
        slopes.push((bend(1.0 / 128.0) - bend(-1.0 / 128.0)) * 64.0);
    }
    let mean = slopes.iter().sum::<f64>() / slopes.len() as f64;
    mean.is_finite().then_some(mean)
}

/// A curve's value for three colors from 0 to 1.
fn bent(curve: &Curve, one: f64, colors: [f64; 3], color: usize) -> f64 {
    let at = colors[color];
    let piece = curve.pivots.iter().skip(1).take_while(|pivot| f64::from(**pivot) / 1024.0 <= at).count();
    let Some(piece) = curve.pieces.get(piece).or(curve.pieces.last()) else { return f64::NAN };
    match piece {
        Piece::Polynomial(coefficients) => {
            coefficients.iter().rev().fold(0.0, |sum, coefficient| sum * at + *coefficient as f64 / one)
        }
        Piece::Mmr(coefficients) => {
            let [y, u, v] = colors;
            let terms = [y, u, v, y * u, y * v, u * v, y * u * v];
            let mut sum = coefficients[0] as f64;
            let mut powers = terms;
            for order in coefficients[1..].chunks(7) {
                sum += order.iter().zip(powers).map(|(coefficient, term)| *coefficient as f64 * term).sum::<f64>();
                powers.iter_mut().zip(terms).for_each(|(power, term)| *power *= term);
            }
            sum / one
        }
    }
}

//! Dolby TrueHD packed for a receiver: the bursts of IEC 61937 that a digital output carries,
//! made from the access units a film's file holds.
//!
//! TrueHD's rate varies, a digital output's doesn't. Between the two stands MAT (IEC 61937's data
//! type 22): 24 units to a frame, each where its *input timing* puts it, with zeros between them,
//! and one frame to a burst of [`BURST`] bytes, 20 ms of sound. [`Packer`] lays them out:
//!
//! ```
//! # let (samples, mut played) = (Vec::<(i64, Vec<u8>)>::new(), Vec::new());
//! let mut packer = pley_stream::Packer::new();
//! for (pts, data) in &samples {
//!     packer.push(*pts, data, |burst| played.push((burst.pts_ns, burst.data.to_vec())));
//! }
//! // After a seek, before the first sample from the new place.
//! packer.reset();
//! ```
//!
//! What it is given is untrusted: a damaged unit is left out with those that need it, and nothing
//! here grows with the input. It holds one burst, and allocates only when it is made.
//!
//! A unit's layout is from Dolby's "Dolby TrueHD (MLP) high-level bitstream description", a burst's
//! from IEC 61937, and the codes and places in its frame from the bytes FFmpeg's program writes.

mod mat;
mod packer;
mod unit;

pub use mat::BURST;
pub use packer::{Burst, Counts, Packer};
pub use unit::Format;

#[cfg(test)]
mod tests;

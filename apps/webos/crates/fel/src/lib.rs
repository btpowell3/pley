//! Dolby Vision profile 7 with a full enhancement layer, made into two-layer HEVC.
//!
//! A UHD Blu-ray's film has a base layer in 4K, an enhancement layer in 1080p that brings what the
//! base layer's 10 bits and bit rate left out, and metadata. No LG TV decodes that. Their video
//! decoder does take scalable HEVC (H.265, annexes F and H), where a picture may be predicted from its
//! own layer and from a smaller one that the decoder enlarges. [`Converter`] rewrites the film's
//! headers so that the decoder itself adds the two layers. No picture is encoded again.
//!
//! # The stream
//!
//! The enhancement layer is layer 0, the base layer is layer 1. Each frame of the film becomes two
//! access units, each with a picture in both layers:
//!
//! 1. A hidden one ([`Unit::shown`] is false) with the film's own pictures, in decoding order.
//! 2. One that shows, in the order the frames show in: in layer 0 a copy of the frame's picture, and in
//!    layer 1 a small made picture without any detail of its own, the weighted sum of the frame's
//!    picture in both layers. Its metadata is profile 8.1's.
//!
//! The TV then bends the made picture with the metadata's curves, as it does for any profile 8.1
//! stream. The `compose` module says why that comes to what Dolby's composer makes.
//!
//! Before the film, and again after [`Converter::reset_for_seek`], come 40 grey hidden units that get
//! the decoder going. When the enhancement layer has a gap, the frames up to its next keyframe show
//! the base layer alone, in the same stream.
//!
//! # Times
//!
//! Units go to the decoder in the order they come out. A hidden unit has the time of the next one that
//! shows, so times repeat but never go back.
//!
//! # Limits
//!
//! - Only LG's newer decoder ([`Decoder::New`]). It holds eight pictures of the 4K layer. The made
//!   picture takes one, and another has to stay free, or the decoder drops pictures instead of showing
//!   them. A film whose base layer needs more than six at once is refused, which no UHD Blu-ray's does.
//! - The enhancement layer is half the base layer's size, and both have 10 bits.
//! - A minimal enhancement layer adds nothing and is refused ([`Refusal::NotFel`]). [`Plain`] makes
//!   profile 8.1 of such a film, and of any other that is refused.
//! - The enhancement layer's samples lie half a line of the finished picture lower than scalable HEVC
//!   takes for granted. [`Settings::place_enhancement`] says so in the stream. It is off, since a
//!   decoder may not know the field.
//!
//! What comes in isn't trusted: damaged pictures are left out up to the next keyframe, and what goes
//! out stays a stream the decoder can take.

mod bits;
mod cabac;
mod compose;
mod convert;
mod film;
mod form;
mod nal;
mod params;
mod plain;
mod rpu;
mod sei;
mod slice;

pub use convert::{Converter, Counts, Decoder, Refusal, Settings, Unit};
pub use plain::Plain;

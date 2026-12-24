//! What the renderer asks of a graphics API. The TV and the simulator answer
//! with GL ([`crate::GlGpu`]); another platform brings its own.
//!
//! Every pixel is premultiplied, and draws blend as `source + target · (1 −
//! source alpha)` for color and alpha alike, so alpha accumulates as coverage:
//! a half-transparent scrim over an opaque page leaves it opaque, and the video
//! under the interface shows only where the interface is transparent.

use std::fmt;
use std::num::NonZeroU32;

use crate::frame::Vertex;

/// Why the renderer couldn't start.
#[derive(Debug)]
pub struct GfxError(pub String);

impl fmt::Display for GfxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for GfxError {}

/// A picture's texture, by the number the [`Gpu`] that made it knows it by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Texture(pub NonZeroU32);

/// What a draw's quads are filled with, times each vertex's color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fill {
    /// The atlas's coverage.
    Coverage,
    /// A picture.
    Picture(Texture),
    /// A picture times the atlas's coverage.
    PictureMasked(Texture),
}

/// A run of quads drawn alike.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draw {
    pub fill: Fill,
    /// Off, the quads replace what is there: a hole punched for the video.
    pub blend: bool,
    /// The first quad (vertex `4 × first`).
    pub first: u32,
    pub quads: u32,
}

/// A graphics API, used by one thread. Pictures are sampled with linear
/// filtering and clamped edges, without mipmaps: they come at the size they are
/// drawn.
pub trait Gpu {
    /// Makes the atlas: a `side` × `side` texture of coverage, one byte a texel.
    fn make_atlas(&mut self, side: u32) -> Result<(), GfxError>;

    /// Writes the atlas's rows `from..to`, `side` bytes each.
    fn write_atlas(&mut self, side: u32, from: u32, to: u32, rows: &[u8]);

    /// A texture holding premultiplied RGBA pixels; `None` when there is no
    /// memory for it.
    fn make_texture(&mut self, width: u32, height: u32, pixels: &[u8]) -> Option<Texture>;

    /// Frees a texture.
    fn delete_texture(&mut self, texture: Texture);

    /// Has the driver take in textures just made, where one would otherwise put
    /// it off to the first draw that uses them.
    fn warm_up(&mut self, textures: &[Texture]);

    /// The surface's new size in device pixels.
    fn resize(&mut self, width: u32, height: u32);

    /// Starts a frame on a surface filled with the premultiplied `clear`.
    fn begin(&mut self, clear: [f32; 4]);

    /// Draws quads of four vertices each (top-left, top-right, bottom-left,
    /// bottom-right) in order; returns how many draw calls it took.
    fn draw(&mut self, vertices: &[Vertex], draws: &[Draw]) -> usize;
}

/// Vertices as the bytes a vertex buffer takes.
pub fn vertex_bytes(vertices: &[Vertex]) -> &[u8] {
    // SAFETY: `Vertex` is `repr(C)`, plain numbers without padding.
    unsafe { std::slice::from_raw_parts(vertices.as_ptr().cast::<u8>(), std::mem::size_of_val(vertices)) }
}

/// Quads one draw call can address with 16-bit indices.
pub const MAX_QUADS_PER_DRAW: usize = 65536 / 4;

/// The index buffer's content: two triangles for each of
/// [`MAX_QUADS_PER_DRAW`] quads.
pub fn quad_indices() -> Vec<u16> {
    (0..MAX_QUADS_PER_DRAW as u16)
        .flat_map(|q| {
            let v = q * 4;
            [v, v + 1, v + 2, v + 2, v + 1, v + 3]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vertices_and_indices_are_laid_out_as_the_shaders_read_them() {
        assert_eq!(std::mem::size_of::<Vertex>(), 28);
        let v = Vertex { pos: [1.0, 2.0], uv: [3.0, 4.0], mask: [5.0, 6.0], color: [7, 8, 9, 10] };
        let bytes = vertex_bytes(std::slice::from_ref(&v));
        assert_eq!(bytes.len(), 28);
        assert_eq!(bytes[4..8], 2.0f32.to_ne_bytes());
        assert_eq!(bytes[24..], [7, 8, 9, 10]);
        let indices = quad_indices();
        assert_eq!(indices.len(), MAX_QUADS_PER_DRAW * 6);
        assert_eq!(indices[6..12], [4, 5, 6, 6, 5, 7]);
        assert_eq!(indices.last(), Some(&u16::MAX));
    }
}

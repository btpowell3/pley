//! Drawing on Xbox: the screen's swap chain ([`Screen`]), which the window presents, and the
//! renderer's Direct3D 11 backend ([`D3dGpu`]), which draws into it.
//!
//! The interface is a layer of its own over the video. Its swap chain keeps premultiplied alpha
//! and Windows composes it over the video's surface, so the video shows wherever the interface is
//! transparent, at the console's own resolution and in HDR, and never passes through here.

mod gpu;
mod screen;

pub use gpu::D3dGpu;
pub use screen::{Driver, Screen};

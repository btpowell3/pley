//! The console's side of Pley for Xbox: the window and its layers, the controller, the display's
//! modes, what the console plays, and the player. The screens, the player's logic and the frame
//! loop are the LG app's (`apps/webos/crates`), which meet a platform at the traits this crate
//! implements.

mod alarm;
mod caps;
mod controls;
mod device;
mod display;
mod drives;
mod engine;
mod files;
mod fonts;
mod input;
mod narrator;
mod seal;
mod stage;
mod window;

pub use device::XboxDevice;
pub use engine::{Engines, XboxEngine};
pub use narrator::Narrator;
pub use seal::DataProtection;
pub use stage::Picture;
pub use window::{BackLeaves, FirstFrame, Keys, Surface, XboxWindow};

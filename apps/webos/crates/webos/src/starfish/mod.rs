//! The app's own player, an experiment: LG's media pipeline run inside the app and fed by it, for
//! what the TV's own player doesn't play. Dolby Vision profile 7 plays with its full enhancement
//! layer, and TrueHD goes to a receiver as it is.
//!
//! [`read`] reads the file ahead, [`player`] holds the rules and feeds the pipeline, [`sys`] and
//! [`payload`] are LG's side of it, [`layers`] and [`earc`] what is added to the pipeline LG makes
//! ([`catch`]). [`Players`] is the engine the app gets: it gives each file to this player or to
//! the TV's.

mod catch;
mod crash;
mod earc;
mod engine;
mod events;
mod gst;
mod layers;
mod parts;
mod payload;
mod pictures;
mod pipe;
mod player;
mod players;
mod read;
mod sys;

pub use crash::{Open, Starts};
pub use earc::RECEIVER;
pub use engine::{OwnConfig, OwnEngine, finish, sweep};
pub use parts::Parts;
pub use players::{Own, Players};

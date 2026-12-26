//! What the build tasks of Pley's Rust apps share: the workspace as cargo describes it, the
//! licenses of what an app is built from, and the folders its binary may not name. The tasks
//! themselves are Pley for LG TV's (`src/main.rs`) and Pley for Xbox's (`apps/xbox/xtask`).

pub mod args;
pub mod folders;
pub mod licenses;
pub mod workspace;

/// The tasks' result: any error, said in a sentence.
pub type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

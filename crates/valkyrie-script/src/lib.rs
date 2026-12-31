//! Runs game code compiled to Wasm. A module imports nothing: each call gets its input in one
//! buffer and puts out what it did in another (`docs/game-boundary.md`). It runs in a fresh
//! instance with a limit on its instructions and its memory, and if it fails, nothing it did
//! counts and the engine goes on.
#![forbid(unsafe_code)]

mod bytes;
mod game;
mod host;
mod system;

pub use game::ScriptGame;
pub use host::{Budget, Module};
pub use system::SWITCH_OFF_AFTER;

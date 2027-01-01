//! The small types every other crate uses: IDs, 64-bit world positions, the tick clock, named
//! random streams, hashing, errors and the engine's one thread pool. It depends on no other
//! crate of ours and also compiles for Wasm (without the thread pool).
//!
//! # Rules
//!
//! - Nothing here reads a clock, a memory address or unseeded randomness.
//! - The same seed and the same calls give the same values on every PC and every build.
//!
//! # Example
//!
//! ```
//! use valkyrie_core::{Clock, Rng, StableId};
//! use std::time::Duration;
//!
//! let mut clock = Clock::new(60)?;
//! let caught_up = clock.advance(Duration::from_millis(50));
//! assert_eq!(caught_up.steps, 3);
//!
//! let mut wind = Rng::stream(42, "wind");
//! assert_eq!(wind.next_u64(), Rng::stream(42, "wind").next_u64());
//!
//! let id: StableId = "3f2a91c07be4d815".parse()?;
//! assert_eq!(id.to_string(), "3f2a91c07be4d815");
//! # Ok::<(), valkyrie_core::Error>(())
//! ```
#![forbid(unsafe_code)]

pub mod abi;
mod clock;
mod draw;
mod error;
mod hash;
mod id;
mod math;
#[cfg(not(target_arch = "wasm32"))]
mod pool;
mod position;
mod rng;

pub use clock::{CatchUp, Clock, Tick};
pub use draw::{DecalShape, Drawing, Mark};
pub use error::{Error, Result};
pub use hash::{Hasher64, canonical_f32, canonical_f64, hash_str};
pub use id::{IdSource, StableId};
pub use math::{Affine3, EulerRot, Mat3, Mat4, Quat, Vec2, Vec3, Vec4};
#[cfg(not(target_arch = "wasm32"))]
pub use pool::ThreadPool;
pub use position::{Origin, WorldPos};
pub use rng::{Rng, SplitMix64, mix64};

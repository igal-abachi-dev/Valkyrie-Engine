//! What a game imports. A game is a crate built for Wasm: its systems read and write whole
//! columns that the engine copies in and out, one call per system per tick
//! (`docs/game-boundary.md`).
//!
//! A system keeps nothing between calls: all state is in components. There is no clock and no
//! chance but [`Random`].
//!
//! ```
//! use valkyrie_game::{Query, Time, component, game, system};
//!
//! /// Rises for ever.
//! #[component]
//! struct Balloon {
//!     /// How fast.
//!     #[field(units = "m/s", min = 0.0, default = 2.0)]
//!     climb: f32,
//! }
//!
//! /// The part of the engine's `Transform` this game uses.
//! #[component(engine = "Transform")]
//! struct Place {
//!     position: [f64; 3],
//! }
//!
//! #[system]
//! fn rise(balloons: Query<(&Balloon, &mut Place)>, time: Time) {
//!     for (balloon, place) in balloons {
//!         place.position[1] += f64::from(balloon.climb * time.step_seconds);
//!     }
//! }
//!
//! game! {
//!     components: [Balloon],
//!     systems: [rise],
//! }
//!
//! # fn main() {}
//! ```
#![forbid(unsafe_code)]
// Columns are named by the types of a system's parameters.
#![allow(clippy::type_complexity)]

// The macros name this crate by its public name, also here.
extern crate self as valkyrie_game;

mod field;
mod query;
mod run;

pub use field::{Field, Single};
pub use query::{Data, Filter, Query, With, Without};
pub use run::{
    Actions, Bundle, Commands, Draw, Events, GameSystem, IntoRun, Lasting, Log, Param, Random, Time, Tuning, describe,
    export, run,
};
pub use valkyrie_core::{DecalShape, Error, Mark, Result, Rng, StableId, abi};
pub use valkyrie_game_derive::{component, system};

/// The ID of an entity.
pub type Id = StableId;

/// A component of a game, or a view of one of the engine's. Implement it with `#[component]`.
pub trait Component: Copy + Default + 'static {
    /// The name in the engine's registry.
    const NAME: &'static str;
    /// The fields this game uses.
    const FIELDS: &'static [(&'static str, abi::Kind)];

    /// What the engine needs to register it; `None` for a view of an engine component.
    fn define() -> Option<abi::ComponentDef>;
    /// Writes field `field` into `out`.
    fn put(&self, field: usize, out: &mut [u8]);
    /// Sets field `field` from its bytes.
    fn take(&mut self, field: usize, bytes: &[u8]);

    /// [`Component::put`] for a whole column.
    #[doc(hidden)]
    fn put_column(values: &[Self], field: usize, out: &mut [u8]) {
        let size = Self::FIELDS[field].1.size();
        values.iter().zip(out.chunks_exact_mut(size)).for_each(|(value, out)| value.put(field, out));
    }

    /// [`Component::take`] for a whole column.
    #[doc(hidden)]
    fn take_column(values: &mut [Self], field: usize, bytes: &[u8]) {
        let size = Self::FIELDS[field].1.size();
        values.iter_mut().zip(bytes.chunks_exact(size)).for_each(|(value, bytes)| value.take(field, bytes));
    }
}

/// Two things began to touch; sorted by their IDs. Read it in a system after physics.
#[component(engine = "Contact")]
pub struct Contact {
    /// The one with the smaller ID.
    pub a: StableId,
    /// The other one.
    pub b: StableId,
    /// Where they touch.
    pub position: [f64; 3],
    /// A unit vector from `b` to `a`.
    pub normal: [f32; 3],
    /// How hard: the momentum exchanged, in N*s.
    pub impulse: f32,
}

/// Something entered or left a trigger. Read it in a system after physics.
#[component(engine = "TriggerEvent")]
pub struct TriggerEvent {
    /// The trigger.
    pub trigger: StableId,
    /// What moved in or out of it.
    pub other: StableId,
    /// True when it went in, false when it came out.
    pub entered: bool,
}

/// A joint broke. Read it in a system after physics.
#[component(engine = "JointBroke")]
pub struct JointBroke {
    /// The entity of the joint.
    pub joint: StableId,
}

/// What a module holds: its components and its systems. Made by [`game!`].
pub struct Game {
    /// The components it defines.
    pub components: fn() -> Vec<abi::ComponentDef>,
    /// Its systems, in the order listed.
    pub systems: &'static [&'static dyn GameSystem],
}

impl Game {
    /// The description the engine reads when it loads the module.
    pub fn manifest(&self) -> abi::Manifest {
        abi::Manifest { components: (self.components)(), systems: self.systems.iter().map(|s| s.define()).collect() }
    }
}

/// Lists the components and systems of a game and makes the module's exports. Use it once, at
/// the top of the crate; [the crate's example](crate) shows it.
#[macro_export]
macro_rules! game {
    (components: [$($component:ty),* $(,)?], systems: [$($system:ident),* $(,)?] $(,)?) => {
        /// The components and systems of this game.
        pub const GAME: $crate::Game = $crate::Game {
            components: || {
                [$(<$component as $crate::Component>::define()),*].into_iter().flatten().collect()
            },
            systems: &[$(&$system {}),*],
        };

        #[cfg(target_arch = "wasm32")]
        const _: () = {
            #[unsafe(no_mangle)]
            extern "C" fn vk_version() -> u32 {
                $crate::abi::VERSION
            }
            #[unsafe(no_mangle)]
            extern "C" fn vk_buffer(len: u32) -> u32 {
                $crate::export::buffer(len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn vk_describe() -> u64 {
                $crate::export::manifest(&GAME)
            }
            #[unsafe(no_mangle)]
            extern "C" fn vk_run(system: u32, len: u32) -> u64 {
                $crate::export::call(&GAME, system, len)
            }
            #[unsafe(no_mangle)]
            extern "C" fn vk_panic() -> u64 {
                $crate::export::panicked()
            }
        };
    };
}

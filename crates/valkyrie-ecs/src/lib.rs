//! The World and everything that runs on it: components in pages of 1,024 rows, a registry
//! that names them, queries that cannot alias, a scheduler that refuses unclear order, and
//! snapshots with a state hash.
//!
//! # Rules
//!
//! - The World owns the game state. Components are plain data of fixed size; text and lists
//!   live in side stores.
//! - The same seed and the same calls give the same state on any number of threads. Results
//!   must not depend on the order of rows, which depends on history.
//! - Inside a system, entities are made and removed through [`Commands`].
//!
//! # Example
//!
//! ```
//! use valkyrie_ecs::{Component, Query, Schedule, World};
//!
//! /// Where it is.
//! #[derive(Component, Clone, Copy, Default)]
//! struct Position {
//!     /// Metres east.
//!     #[field(units = "m")]
//!     x: f32,
//! }
//!
//! fn drift(mut query: Query<&mut Position>) {
//!     query.par_for_each_page(|mut page| page.iter_mut().for_each(|p| p.x += 1.0));
//! }
//!
//! let mut world = World::new(1);
//! let it = world.spawn((Position { x: 0.0 },))?;
//! let mut schedule = Schedule::new();
//! schedule.add("drift", drift);
//! schedule.run(&mut world)?;
//! assert_eq!(world.get::<Position>(it).unwrap().x, 1.0);
//! assert_eq!(world.clock().tick().0, 1);
//! # Ok::<(), valkyrie_core::Error>(())
//! ```
#![forbid(unsafe_code)]

// The derive names this crate by its public name, also in this crate's own tests.
extern crate self as valkyrie_ecs;

mod commands;
mod component;
mod draw;
mod dynamic;
mod field;
mod inspect;
mod log;
mod query;
mod replay;
mod resource;
mod schedule;
mod snapshot;
mod store;
mod system;
mod table;
mod world;

pub use commands::{Commands, Named};
pub use component::{Component, ComponentId, ComponentInfo, FieldInfo, Registry, nearest};
pub use draw::{DRAWINGS, DRAWN_LINES, Draw, Drawings, View};
pub use dynamic::{
    ComponentSpec, DynAccess, DynColumnAsk, DynPages, DynQuery, DynRun, DynSystem, FieldSpec, Record, Records,
};
pub use field::{Field, FieldKind, Item, Value};
#[doc(hidden)]
pub use field::{column_bytes, column_from_bytes};
pub use log::{LOG_LINES, Level, Log, LogLine, Logs};
pub use query::{Changed, Columns, PageMut, Query, QueryData, QueryFilter, QueryPlan, With, Without};
pub use replay::Recording;
pub use resource::{Events, Resource};
pub use schedule::{Schedule, SystemConfig};
pub use snapshot::{Difference, Snapshot};
pub use store::{List, Marks, Stores, Text};
pub use system::{EventReader, EventWriter, Given, IntoSystem, Random, Res, ResMut, Setup, System, SystemParam, Time};
pub use table::{Entity, PAGE_ROWS};
pub use valkyrie_core::{Hasher64, StableId};
pub use valkyrie_ecs_derive::Component;
pub use world::{Bundle, BundleParts, EntityData, World};

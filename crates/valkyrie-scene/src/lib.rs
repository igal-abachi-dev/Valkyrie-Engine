//! Scenes as text: the `.valk` format, loading into a World and saving back, prefabs, the
//! parent tree, differences, patches and merge.
//!
//! # Rules
//!
//! - The scene file is the source of truth. Load then save gives the same bytes.
//! - Loading creates everything or nothing, and names file, line and field of every mistake.
//! - Entities are created in ID order.
//!
//! # Example
//!
//! ```
//! use valkyrie_ecs::{Component, World};
//! use valkyrie_scene::{Document, Upgrades, load, save};
//! use std::collections::BTreeMap;
//!
//! /// Something heavy.
//! #[derive(Component, Clone, Copy, Default)]
//! struct Body {
//!     /// Weight.
//!     #[field(units = "kg", min = 0.0)]
//!     mass: f32,
//! }
//!
//! let text = "valk 1\n\nentity 3f2a91c07be4d815\n\n  Body.mass = 1200.0\n\n";
//! let mut world = World::new(1);
//! world.register::<Body>()?;
//! let scene = Document::parse("car.valk", text).expect("valid");
//! let no_prefabs = BTreeMap::new();
//! let upgrades = Upgrades::default();
//! load(&mut world, &scene, &no_prefabs, &upgrades).expect("loads");
//! assert_eq!(save(&world, &no_prefabs, &upgrades)?.to_text(), text);
//! # Ok::<(), valkyrie_core::Error>(())
//! ```
#![forbid(unsafe_code)]

mod document;
mod merge;
mod prefab;
mod transform;
mod world;

pub use document::{Block, Document, FORMAT, FileName, Line, PREFAB, Path, Raw};
pub use merge::{Change, Conflict, Merged, Patch, Said, diff, merge};
pub use prefab::{Folder, Override, PARENT, Prefabs, apply, overrides, revert};
pub use transform::{GlobalTransform, Parent, Transform, compose, propagate, register};
pub use world::{Fields, PrefabOrigin, Upgrades, describe, load, save, upgrade, value_of};

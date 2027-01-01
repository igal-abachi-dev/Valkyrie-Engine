//! Cooked art. `valk cook` turns sources (glTF, pictures) into `.vasset` files; a game reads those
//! and nothing else. This crate says what such a file is, how an asset is named and how a game
//! asks for one.
//!
//! **A proposal to be agreed (M7-01).** Nothing reads or cooks assets yet.
//!
//! # Rules
//!
//! - The same sources, settings and importer give the same bytes.
//! - What goes to the graphics card lies in the file as the card takes it: it is read into place,
//!   never converted while the game runs.
//! - Every part starts at a multiple of [`ALIGN`] bytes, so that it can be read without the
//!   operating system's buffer.
//! - The coarsest level of an asset comes first, so that something can be shown while the rest
//!   is on its way.
//! - Loading is for show. What the simulation needs it [requires](Assets::require), and nothing in
//!   a simulation may ask whether something has arrived yet, or two runs would differ.
#![forbid(unsafe_code)]

mod file;
mod id;
mod load;

pub use file::{ALIGN, FORMAT_VERSION, HEAD_LIMIT, Header, Kind, Part, PartData, PartKind, write};
pub use id::{AssetId, AssetRef};
pub use load::{AssetState, Assets, Urgency};

//! Components and helpers the scene tests share.

#![allow(dead_code)]

use std::collections::BTreeMap;
use valkyrie_core::StableId;
use valkyrie_ecs::{Component, List, Text, World};
use valkyrie_scene::{Document, Upgrades, load};

/// Something heavy.
#[derive(Component, Clone, Copy, Debug)]
#[component(version = 2)]
pub struct Body {
    /// Weight.
    #[field(units = "kg", min = 0.0)]
    pub mass: f32,
    /// How much it bounces.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub bounce: f32,
}

impl Default for Body {
    fn default() -> Self {
        Body { mass: 1.0, bounce: 0.5 }
    }
}

/// What is drawn.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct Mesh {
    /// Asset path.
    pub asset: Text,
    /// Material slots.
    #[field(units = "1")]
    pub materials: List<u32>,
    /// Whether it is drawn.
    pub visible: bool,
}

/// A light.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct Light {
    /// Brightness.
    #[field(units = "lm", min = 0.0)]
    pub lumens: f32,
    /// Every number type, for round trips.
    #[field(units = "1")]
    pub whole: [i64; 2],
    /// A large count.
    #[field(units = "1")]
    pub count: u64,
    /// A precise number.
    #[field(units = "1")]
    pub precise: f64,
}

/// It does not move.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct Parked;

/// Floats without a range, for round trips of any value.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct Sample {
    /// Any 32 bits.
    #[field(units = "1")]
    pub single: f32,
    /// Any 64 bits.
    #[field(units = "1")]
    pub double: f64,
}

pub fn id(n: u64) -> StableId {
    StableId::new(n)
}

pub fn world() -> World {
    let mut world = World::new(1);
    world.register::<Body>().unwrap();
    world.register::<Mesh>().unwrap();
    world.register::<Light>().unwrap();
    world.register::<Parked>().unwrap();
    world.register::<Sample>().unwrap();
    valkyrie_scene::register(&mut world).unwrap();
    world
}

pub fn parse(text: &str) -> Document {
    Document::parse("test.valk", text).unwrap_or_else(|e| panic!("{e:?}"))
}

pub fn prefabs(files: &[(&str, &str)]) -> BTreeMap<String, Document> {
    files
        .iter()
        .map(|(name, text)| (name.to_string(), Document::parse(&format!("{name}.valk"), text).unwrap()))
        .collect()
}

pub fn loaded(text: &str, prefabs: &BTreeMap<String, Document>) -> World {
    let mut world = world();
    load(&mut world, &parse(text), prefabs, &Upgrades::default()).unwrap_or_else(|e| panic!("{e:?}"));
    world
}

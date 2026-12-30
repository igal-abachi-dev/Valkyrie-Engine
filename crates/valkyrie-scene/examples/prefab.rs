//! A prefab with overrides: one lamp, placed three times, one of them dimmer.
//!
//! `cargo run --example prefab -p valkyrie-scene`

use std::collections::BTreeMap;
use valkyrie_core::StableId;
use valkyrie_ecs::{Component, World};
use valkyrie_scene::{Document, Upgrades, load, overrides, propagate, register, save};

/// A light.
#[derive(Component, Clone, Copy, Default)]
struct Light {
    /// Brightness.
    #[field(units = "lm", min = 0.0)]
    lumens: f32,
}

const LAMP: &str = "valk 1
entity 00000000000000aa
  Transform.position = [0.0, 0.0, 0.0]
entity 00000000000000bb
  Light.lumens = 900.0
  Parent.entity = @00000000000000aa
  Transform.position = [0.0, 4.0, 0.0]
";

const STREET: &str = "valk 1
entity 0000000000000001
  prefab = \"lamp\"
entity 0000000000000002
  prefab = \"lamp\"
  Transform.position = [15.0, 0.0, 0.0]
entity 0000000000000003
  prefab = \"lamp\"
  Transform.position = [30.0, 0.0, 0.0]
entity 0000000000000003/00000000000000bb
  Light.lumens = 300.0
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let parse = |name: &str, text: &str| Document::parse(name, text).map_err(|mut e| e.remove(0));
    let prefabs = BTreeMap::from([("lamp".to_string(), parse("lamp.valk", LAMP)?)]);
    let street = parse("street.valk", STREET)?;

    let mut world = World::new(1);
    world.register::<Light>()?;
    register(&mut world)?;
    let upgrades = Upgrades::default();
    load(&mut world, &street, &prefabs, &upgrades).map_err(|mut e| e.remove(0))?;
    propagate(&mut world)?;
    println!("{} entities", world.len());
    for found in overrides(&street, &prefabs, StableId::new(3))? {
        println!("override {} {} = {:?}", found.at, found.key, found.value.map(|v| v.to_string()));
    }
    print!("{}", save(&world, &prefabs, &upgrades)?.to_text());
    Ok(())
}

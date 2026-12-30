//! Prefabs: change one and every copy follows, except where it says otherwise.

mod common;

use common::*;
use std::collections::BTreeMap;
use valkyrie_core::StableId;
use valkyrie_ecs::{Value, World};
use valkyrie_scene::{
    Document, GlobalTransform, Path, PrefabOrigin, Raw, Upgrades, apply, load, overrides, propagate, revert, save,
};

const ROOT: u64 = 0xaa;
const BULB: u64 = 0xbb;

/// A street lamp: a post with a bulb 4 m up it.
const LAMP: &str = "valk 1\nuse Body 2\n\
entity 00000000000000aa\n  Body.mass = 80.0\n  Mesh.asset = \"props/post\"\n  Transform.position = [0.0, 0.0, 0.0]\n\
entity 00000000000000bb\n  Light.lumens = 900.0\n  Parent.entity = @00000000000000aa\n  Transform.position = [0.0, 4.0, 0.0]\n";

fn street(extra: &str) -> String {
    format!(
        "valk 1\n\n\
         entity 0000000000000001\n\n  prefab = \"lamp\"\n\n  Transform.position = [10.0, 0.0, 0.0]\n\n\
         entity 0000000000000002\n\n  prefab = \"lamp\"\n\n  Transform.position = [20.0, 0.0, 0.0]\n\n{extra}"
    )
}

/// The bulb of the second lamp is weaker.
const DIM: &str = "entity 0000000000000002/00000000000000bb\n\n  Light.lumens = 300.0\n\n";

fn bulb(copy: u64) -> StableId {
    id(copy).derive(id(BULB))
}

fn lumens(world: &World, copy: u64) -> Value {
    world.field(world.entity(bulb(copy)).unwrap(), "Light", "lumens").unwrap()
}

#[test]
fn changing_the_prefab_changes_every_copy_but_the_overridden_fields() {
    let files = prefabs(&[("lamp", LAMP)]);
    let world = loaded(&street(DIM), &files);
    assert_eq!(world.len(), 4);
    assert_eq!((lumens(&world, 1), lumens(&world, 2)), (Value::F32(900.0), Value::F32(300.0)));
    // IDs inside a copy come from the copy and the prefab, the same on every load.
    assert_eq!(loaded(&street(DIM), &files).state_hash(), world.state_hash());
    let parent = world.field(world.entity(bulb(2)).unwrap(), "Parent", "entity").unwrap();
    assert_eq!(parent, Value::Id(id(2)), "the reference inside the prefab follows the copy");

    let brighter = prefabs(&[("lamp", &LAMP.replace("900.0", "1500.0").replace("80.0", "95.0"))]);
    let world = loaded(&street(DIM), &brighter);
    assert_eq!((lumens(&world, 1), lumens(&world, 2)), (Value::F32(1500.0), Value::F32(300.0)));
    let mass = world.field(world.entity(id(2)).unwrap(), "Body", "mass").unwrap();
    assert_eq!(mass, Value::F32(95.0));
}

#[test]
fn saving_a_world_writes_only_what_differs() {
    let files = prefabs(&[("lamp", LAMP)]);
    let upgrades = Upgrades::default();
    let text = street(DIM).replace("valk 1\n\n", "valk 1\n\nuse Body 2\n\n");
    let mut world = loaded(&text, &files);
    propagate(&mut world).unwrap();
    let global = world.get::<GlobalTransform>(world.entity(bulb(2)).unwrap()).unwrap().position;
    assert_eq!(global, [20.0, 4.0, 0.0]);
    // The position of a copy's root is written in full; nothing else of the prefab is.
    let saved = save(&world, &files, &upgrades).unwrap();
    assert_eq!(saved.to_text(), text);

    // Changes made while running become overrides.
    let first = world.entity(bulb(1)).unwrap();
    world.set_field(first, "Light", "lumens", &Value::F32(10.0)).unwrap();
    world.remove_named(world.entity(id(2)).unwrap(), "Mesh").unwrap();
    world.add_named(world.entity(id(2)).unwrap(), "Parked").unwrap();
    let saved = save(&world, &files, &upgrades).unwrap();
    let at = |copy: u64, inner: &[u64]| {
        let mut ids = vec![id(copy)];
        ids.extend(inner.iter().map(|n| id(*n)));
        saved.entities[&Path(ids)].to_owned()
    };
    assert_eq!(at(1, &[BULB]).value("Light.lumens"), Some(&Raw::Word("10.0".into())));
    assert_eq!(at(1, &[BULB]).lines.len(), 1);
    let second = at(2, &[]);
    assert!(second.lines.contains_key("-Mesh") && second.lines.contains_key("Parked"), "{second:?}");
    // And loading the saved file gives the same World.
    let mut again = loaded(&saved.to_text(), &files);
    propagate(&mut again).unwrap();
    propagate(&mut world).unwrap();
    assert_eq!(again.components_of(again.entity(id(2)).unwrap()), world.components_of(world.entity(id(2)).unwrap()));
    assert_eq!(lumens(&again, 1), Value::F32(10.0));
    assert!(again.get::<PrefabOrigin>(again.entity(bulb(1)).unwrap()).is_some());

    world.despawn(world.entity(bulb(1)).unwrap());
    assert_eq!(save(&world, &files, &upgrades).unwrap_err().code(), "scene.prefab_entity_deleted");
}

#[test]
fn overrides_can_be_listed_applied_and_reverted_one_at_a_time() {
    let files = prefabs(&[("lamp", LAMP)]);
    let mut scene = parse(&street(DIM));
    let found = overrides(&scene, &files, id(2)).unwrap();
    assert_eq!(found.len(), 2);
    let dim = found.iter().find(|o| o.key == "Light.lumens").unwrap();
    assert_eq!(dim.at, Path(vec![id(2), id(BULB)]));
    assert_eq!(dim.value, Some(Raw::Word("300.0".into())));
    assert_eq!(dim.original, Some(Raw::Word("900.0".into())));

    let mut reverted = scene.clone();
    revert(&mut reverted, &dim.at, &dim.key).unwrap();
    assert_eq!(reverted, parse(&street("")), "the empty block is gone too");
    assert_eq!(revert(&mut reverted, &dim.at, &dim.key).unwrap_err().code(), "scene.no_override");
    assert_eq!(revert(&mut reverted, &Path::of(id(2)), "prefab").unwrap_err().code(), "scene.no_override");

    let lamp = apply(&mut scene, &files, &dim.at, &dim.key).unwrap();
    assert_eq!(lamp.entities[&Path::of(id(BULB))].value("Light.lumens"), Some(&Raw::Word("300.0".into())));
    let changed = BTreeMap::from([("lamp".to_string(), lamp)]);
    let world = loaded(&scene.to_text(), &changed);
    assert_eq!((lumens(&world, 1), lumens(&world, 2)), (Value::F32(300.0), Value::F32(300.0)));
    assert_eq!(overrides(&scene, &changed, id(1)).unwrap().len(), 1, "only its position");
}

#[test]
fn prefabs_contain_prefabs_and_overrides_reach_inside_them() {
    // A pair of lamps on one base.
    let pair = "valk 1\n\
        entity 00000000000000cc\n  Parked\n  Transform.position = [0.0, 1.0, 0.0]\n\
        entity 00000000000000dd\n  prefab = \"lamp\"\n  Parent.entity = @00000000000000cc\n\
        entity 00000000000000ee\n  prefab = \"lamp\"\n  Parent.entity = @00000000000000cc\n  Transform.position = [2.0, 0.0, 0.0]\n\
        entity 00000000000000ee/00000000000000bb\n  Light.lumens = 100.0\n";
    let files = prefabs(&[("lamp", LAMP), ("pair", pair)]);
    let text = "valk 1\nentity 0000000000000009\n  prefab = \"pair\"\n\
        entity 0000000000000009/00000000000000dd/00000000000000bb\n  Light.lumens = 50.0\n";
    let mut world = loaded(text, &files);
    assert_eq!(world.len(), 5);
    let root = id(9);
    let left = root.derive(id(0xdd));
    let right = root.derive(id(0xee));
    let left_bulb = root.derive(id(0xdd).derive(id(BULB)));
    let right_bulb = root.derive(id(0xee).derive(id(BULB)));
    let value = |w: &World, who| w.field(w.entity(who).unwrap(), "Light", "lumens").unwrap();
    assert_eq!(value(&world, left_bulb), Value::F32(50.0), "the scene's override");
    assert_eq!(value(&world, right_bulb), Value::F32(100.0), "the pair's override");
    propagate(&mut world).unwrap();
    let place = |w: &World, who| w.get::<GlobalTransform>(w.entity(who).unwrap()).unwrap().position;
    assert_eq!(place(&world, right_bulb), [2.0, 5.0, 0.0]);
    assert_eq!(place(&world, left_bulb), [0.0, 5.0, 0.0]);
    assert!(world.entity(left).is_some() && world.entity(right).is_some());

    let saved = save(&world, &files, &Upgrades::default()).unwrap();
    assert_eq!(saved.entities.len(), 2, "{}", saved.to_text());
}

#[test]
fn mistakes_in_prefabs_are_named() {
    let load_error = |text: &str, files: &BTreeMap<String, Document>| {
        let mut world = world();
        let errors = load(&mut world, &parse(text), files, &Upgrades::default()).unwrap_err();
        assert!(world.is_empty());
        errors[0].clone()
    };
    let one = "valk 1\nentity 0000000000000001\n  prefab = \"a\"\n";
    let circle = prefabs(&[
        ("a", "valk 1\nentity 0000000000000001\n  prefab = \"b\"\n"),
        ("b", "valk 1\nentity 0000000000000001\n  prefab = \"a\"\n"),
    ]);
    assert_eq!(load_error(one, &circle).code(), "scene.prefab_loop");
    let two_roots = prefabs(&[("a", "valk 1\nentity 0000000000000001\n  Parked\nentity 0000000000000002\n  Parked\n")]);
    assert_eq!(load_error(one, &two_roots).code(), "scene.prefab_roots");
    let fine = prefabs(&[("lamp", LAMP)]);
    let missing = load_error("valk 1\nentity 0000000000000001\n  prefab = \"lmp\"\n", &fine);
    assert_eq!((missing.code(), missing.fix(), missing.line()), ("scene.unknown_prefab", "did you mean `lamp`?", 3));
    let stray =
        "valk 1\nentity 0000000000000001\n  prefab = \"lamp\"\nentity 0000000000000001/00000000000000ff\n  Parked\n";
    let error = load_error(stray, &fine);
    assert_eq!((error.code(), error.line()), ("scene.unknown_override", 4));
    let not_a_copy = "valk 1\nentity 0000000000000001\n  -Mesh\n";
    assert_eq!(load_error(not_a_copy, &fine).code(), "scene.not_a_copy");

    let folder = valkyrie_scene::Folder(std::env::temp_dir());
    use valkyrie_scene::Prefabs;
    assert_eq!(folder.prefab("../secrets").unwrap_err().code(), "scene.bad_prefab_path");
    assert_eq!(folder.prefab("c:/x").unwrap_err().code(), "scene.bad_prefab_path");
    assert_eq!(id(ROOT).get(), ROOT);
}

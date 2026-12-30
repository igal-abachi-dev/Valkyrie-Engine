//! Cases a review found: each of these once lost data, reported the wrong place or gave a
//! scene that does not load.

mod common;

use common::*;
use std::collections::BTreeMap;
use valkyrie_core::StableId;
use valkyrie_ecs::{Value, World};
use valkyrie_scene::{
    Document, GlobalTransform, Parent, Path, PrefabOrigin, Raw, Transform, Upgrades, apply, diff, load, merge,
    propagate, save,
};

fn at(x: f64) -> Transform {
    Transform { position: [x, 0.0, 0.0], ..Transform::default() }
}

fn x(world: &World, n: u64) -> f64 {
    world.get::<GlobalTransform>(world.entity(id(n)).unwrap()).unwrap().position[0]
}

#[test]
fn a_node_without_a_transform_passes_moves_on() {
    let mut world = World::new(1);
    world.spawn_with_id(id(1), (at(100.0),)).unwrap();
    world.spawn_with_id(id(2), (Parent { entity: id(1) },)).unwrap();
    world.spawn_with_id(id(3), (at(1.0), Parent { entity: id(2) })).unwrap();
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 101.0);
    world.get_mut::<Transform>(world.entity(id(1)).unwrap()).unwrap().position[0] = 500.0;
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 501.0);

    world.insert(world.entity(id(2)).unwrap(), at(10.0)).unwrap();
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 511.0);
    world.remove::<Transform>(world.entity(id(2)).unwrap());
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 501.0);

    // A loop made only of such nodes is found, not followed for ever.
    world.spawn_with_id(id(4), (Parent { entity: id(5) },)).unwrap();
    world.spawn_with_id(id(5), (Parent { entity: id(4) },)).unwrap();
    assert_eq!(propagate(&mut world).unwrap_err().code(), "scene.parent_loop");
}

const LAMP: &str = "valk 1\n\
use Body 2\n\
entity 00000000000000aa\n  Body.mass = 80.0\n\
entity 00000000000000bb\n  Light.lumens = 9.0\n  Parent.entity = @00000000000000aa\n\
entity 00000000000000cc\n  Parent.entity = @00000000000000aa\n";

fn street(extra: &str) -> String {
    format!(
        "valk 1\nentity 0000000000000001\n  prefab = \"lamp\"\n\
         entity 0000000000000002\n  prefab = \"lamp\"\n{extra}"
    )
}

fn inside(copy: u64, inner: u64) -> StableId {
    id(copy).derive(id(inner))
}

fn value(world: &World, who: StableId, component: &str, field: &str) -> Value {
    world.field(world.entity(who).unwrap(), component, field).unwrap()
}

fn loads(document: &Document, files: &BTreeMap<String, Document>) {
    let mut world = world();
    let text = document.to_text();
    load(&mut world, &parse(&text), files, &Upgrades::default()).unwrap_or_else(|e| panic!("{e:?}\n{text}"));
}

#[test]
fn a_merge_without_conflicts_left_open_gives_a_scene_that_loads() {
    let files = prefabs(&[("lamp", LAMP)]);
    // One side deletes a copy, the other overrides inside it.
    let base = parse(&street(""));
    let ours = parse("valk 1\nentity 0000000000000002\n  prefab = \"lamp\"\n");
    let theirs = parse(&street("entity 0000000000000001/00000000000000bb\n  Light.lumens = 3.0\n"));
    for (a, b) in [(&ours, &theirs), (&theirs, &ours)] {
        let merged = merge(&base, a, b);
        assert_eq!(merged.conflicts.len(), 1, "{:?}", merged.conflicts);
        assert_eq!(merged.conflicts[0].at, Path::of(id(1)));
        loads(&merged.document, &files);
    }

    // One side removes a component, the other adds a field of it.
    let base = parse("valk 1\nentity 0000000000000001\n  Light.lumens = 1.0\n");
    let without = parse("valk 1\nentity 0000000000000001\n  Parked\n");
    let more = parse("valk 1\nentity 0000000000000001\n  Light.count = 2\n  Light.lumens = 1.0\n");
    for (a, b) in [(&without, &more), (&more, &without)] {
        let merged = merge(&base, a, b);
        assert_eq!(merged.conflicts.len(), 1, "{:?}", merged.conflicts);
        let block = &merged.document.entities[&Path::of(id(1))];
        assert!(block.value("Light.lumens").is_some() && block.value("Light.count").is_some(), "{block:?}");
        assert!(block.lines.contains_key("Parked"), "the other edit of that side stays");
    }

    // One side deletes a parent, the other hangs something on it.
    let base = parse("valk 1\nentity 0000000000000001\n  Parked\n");
    let gone = parse("valk 1\n");
    let child = parse(
        "valk 1\nentity 0000000000000001\n  Parked\nentity 0000000000000002\n  Parent.entity = @0000000000000001\n",
    );
    let merged = merge(&base, &gone, &child);
    assert_eq!(merged.conflicts.len(), 1);
    loads(&merged.document, &files);

    // Each side hangs one on the other.
    let two = "valk 1\nentity 0000000000000001\n  Parked\nentity 0000000000000002\n  Parked\n";
    let base = parse(two);
    let ours = parse(&two.replace("0001\n  Parked\n", "0001\n  Parent.entity = @0000000000000002\n"));
    let theirs = parse(&two.replace("0002\n  Parked\n", "0002\n  Parent.entity = @0000000000000001\n"));
    let merged = merge(&base, &ours, &theirs);
    assert_eq!(merged.conflicts.len(), 1, "{:?}", merged.conflicts);
    loads(&merged.document, &files);
}

#[test]
fn patches_check_each_change_and_carry_versions() {
    let base = parse("valk 1\nentity 0000000000000001\n  Body.mass = 1.0\n");
    let new = parse("valk 1\nuse Body 2\nentity 0000000000000001\n  Body.mass = 2.0\n");
    let patch = diff(&base, &new);
    let mut scene = base.clone();
    patch.apply(&mut scene).unwrap();
    assert_eq!(scene, new);

    let empty = parse("valk 1\n");
    let mut broken = diff(&base, &empty);
    broken.changes.extend(diff(&base, &new).changes);
    let mut scene = base.clone();
    assert_eq!(broken.apply(&mut scene).unwrap_err()[0].code(), "scene.stale_patch");
    assert_eq!(scene, base);
}

#[test]
fn applying_an_override_keeps_its_meaning() {
    let files = prefabs(&[("lamp", LAMP)]);
    // A reference inside the copy is written as one inside the prefab.
    let hang = |target: StableId| format!("entity 0000000000000001/00000000000000cc\n  Parent.entity = @{target}\n");
    let mut scene = parse(&street(&hang(inside(1, 0xbb))));
    let part = Path(vec![id(1), id(0xcc)]);
    let lamp = apply(&mut scene, &files, &part, "Parent.entity").unwrap();
    assert_eq!(lamp.entities[&Path::of(id(0xcc))].value("Parent.entity"), Some(&Raw::Id(id(0xbb))));
    let world = loaded(&scene.to_text(), &BTreeMap::from([("lamp".to_string(), lamp)]));
    assert_eq!(value(&world, inside(2, 0xcc), "Parent", "entity"), Value::Id(inside(2, 0xbb)));

    // One that points elsewhere stays an override, and nothing changes.
    let mut scene = parse(&street(&hang(id(2))));
    let before = scene.clone();
    let error = apply(&mut scene, &files, &part, "Parent.entity").unwrap_err();
    assert_eq!((error.code(), &scene), ("scene.points_outside", &before));

    // Applying a removal inside a prefab of prefabs takes the value lines with it.
    let pair = "valk 1\nentity 00000000000000dd\n  Parked\n\
        entity 00000000000000ee\n  prefab = \"lamp\"\n  Parent.entity = @00000000000000dd\n\
        entity 00000000000000ee/00000000000000bb\n  Light.lumens = 100.0\n";
    let both = prefabs(&[("lamp", LAMP), ("pair", pair)]);
    let mut scene = parse(
        "valk 1\nentity 0000000000000009\n  prefab = \"pair\"\n\
         entity 0000000000000009/00000000000000ee/00000000000000bb\n  -Light\n",
    );
    let inner = Path(vec![id(9), id(0xee), id(0xbb)]);
    let pair = apply(&mut scene, &both, &inner, "-Light").unwrap();
    let block = &pair.entities[&Path(vec![id(0xee), id(0xbb)])];
    assert!(block.lines.contains_key("-Light") && block.value("Light.lumens").is_none(), "{block:?}");

    // Data of an older version is not mixed with newer.
    let old = prefabs(&[("lamp", &LAMP.replace("use Body 2\n", "").replace("Body.mass = 80.0", "Body.weight = 7"))]);
    let mut scene = parse("valk 1\nuse Body 2\nentity 0000000000000001\n  prefab = \"lamp\"\n  Body.mass = 50.0\n");
    let error = apply(&mut scene, &old, &Path::of(id(1)), "Body.mass").unwrap_err();
    assert_eq!(error.code(), "scene.upgrade_first");
}

#[test]
fn mistakes_are_placed_in_the_file_that_holds_them() {
    let bad = prefabs(&[("lamp", &LAMP.replace("Light.lumens", "Light.lumen"))]);
    let text = street("entity 0000000000000001/00000000000000bb\n  Light.lumens = 3.0\n");
    let errors = load(&mut world(), &parse(&text), &bad, &Upgrades::default()).unwrap_err();
    assert!(errors.iter().all(|e| (e.file(), e.line()) == ("lamp.valk", 6)), "{errors:?}");

    let files = prefabs(&[("lamp", LAMP)]);
    let typo = street("entity 0000000000000001/00000000000000bb\n  -Lihgt\n");
    let errors = load(&mut world(), &parse(&typo), &files, &Upgrades::default()).unwrap_err();
    assert_eq!((errors[0].code(), errors[0].file(), errors[0].line()), ("ecs.unknown_component", "test.valk", 7));
    assert_eq!(errors[0].fix(), "did you mean `Light`?");

    let computed = "valk 1\nentity 0000000000000001\n  GlobalTransform.position = [1.0, 0.0, 0.0]\n";
    let errors = load(&mut world(), &parse(computed), &files, &Upgrades::default()).unwrap_err();
    assert_eq!(errors[0].code(), "scene.computed_component");
}

#[test]
fn saving_keeps_overrides_and_refuses_what_it_would_lose() {
    let files = prefabs(&[("lamp", &LAMP.replace("Light.lumens = 9.0", "Light.lumens = 9.0\n  Light.precise = 0.0"))]);
    let extra = "entity 0000000000000001/00000000000000bb\n  Light.lumens = 9.0\n  Light.precise = -0.0\n";
    let mut world = loaded(&street(extra), &files);
    let saved = save(&world, &files, &Upgrades::default()).unwrap();
    let block = &saved.entities[&Path(vec![id(1), id(0xbb)])];
    assert_eq!(block.value("Light.lumens"), Some(&Raw::Word("9.0".into())), "equal, and still an override");
    assert_eq!(block.value("Light.precise"), Some(&Raw::Word("-0.0".into())));
    assert_eq!(saved.entities.len(), 3, "{}", saved.to_text());

    // A second entity claiming to be the same part of the copy.
    let part = world.entity(inside(1, 0xbb)).unwrap();
    let origin = *world.get::<PrefabOrigin>(part).unwrap();
    let extra = world.spawn((origin,)).unwrap();
    assert_eq!(save(&world, &files, &Upgrades::default()).unwrap_err().code(), "scene.prefab_duplicate");
    world.despawn(extra);

    world.set_field(part, "Light", "precise", &Value::F64(1.0)).unwrap();
    world.get_mut::<common::Light>(part).unwrap().lumens = -1.0;
    let error = save(&world, &files, &Upgrades::default()).unwrap_err();
    assert_eq!((error.code(), error.entity()), ("ecs.out_of_range", Some(inside(1, 0xbb))));
}

#[test]
fn the_schema_describes_the_components_of_this_crate() {
    let schema = world().registry().schema();
    for name in ["\"Transform\"", "\"GlobalTransform\"", "\"Parent\"", "A unit quaternion"] {
        assert!(schema.contains(name), "{name} in {schema}");
    }
}

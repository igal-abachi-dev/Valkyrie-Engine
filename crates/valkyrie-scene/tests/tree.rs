//! The parent tree: moving things carry their children, fixed things cost nothing.

mod common;

use common::*;
use std::time::Instant;
use valkyrie_ecs::World;
use valkyrie_scene::{GlobalTransform, Parent, Transform, propagate};

fn at(x: f64) -> Transform {
    Transform { position: [x, 0.0, 0.0], ..Transform::default() }
}

fn x(world: &World, n: u64) -> f64 {
    world.get::<GlobalTransform>(world.entity(id(n)).unwrap()).unwrap().position[0]
}

/// 1 <- 2 <- 3, and 4 alone.
fn chain() -> World {
    let mut world = World::new(1);
    world.spawn_with_id(id(3), (at(1.0), Parent { entity: id(2) })).unwrap();
    world.spawn_with_id(id(2), (at(10.0), Parent { entity: id(1) })).unwrap();
    world.spawn_with_id(id(1), (at(100.0),)).unwrap();
    world.spawn_with_id(id(4), (at(5.0),)).unwrap();
    propagate(&mut world).unwrap();
    world
}

#[test]
fn a_moved_parent_carries_the_whole_tree() {
    let mut world = chain();
    assert_eq!([x(&world, 1), x(&world, 2), x(&world, 3), x(&world, 4)], [100.0, 110.0, 111.0, 5.0]);
    world.get_mut::<Transform>(world.entity(id(1)).unwrap()).unwrap().position[0] = 200.0;
    propagate(&mut world).unwrap();
    assert_eq!([x(&world, 2), x(&world, 3)], [210.0, 211.0]);

    // Hanging on something else, and letting go.
    world.insert(world.entity(id(3)).unwrap(), Parent { entity: id(4) }).unwrap();
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 6.0);
    world.remove::<Parent>(world.entity(id(3)).unwrap());
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 1.0);
    world.get_mut::<Transform>(world.entity(id(4)).unwrap()).unwrap().position[0] = 50.0;
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 1.0, "no longer a child");
}

#[test]
fn turning_and_scaling_reach_the_child() {
    let mut world = World::new(1);
    let half = std::f32::consts::FRAC_1_SQRT_2;
    // A quarter turn about up, twice the size.
    let parent = Transform { rotation: [0.0, half, 0.0, half], scale: [2.0; 3], ..at(10.0) };
    world.spawn_with_id(id(1), (parent,)).unwrap();
    world.spawn_with_id(id(2), (at(3.0), Parent { entity: id(1) })).unwrap();
    propagate(&mut world).unwrap();
    let child = *world.get::<GlobalTransform>(world.entity(id(2)).unwrap()).unwrap();
    for (got, want) in child.position.iter().zip([10.0, 0.0, -6.0]) {
        assert!((got - want).abs() < 1e-5, "{:?}", child.position);
    }
    assert_eq!(child.scale, [2.0; 3]);
}

#[test]
fn a_lost_parent_and_a_loop_are_errors() {
    let mut world = chain();
    world.despawn(world.entity(id(1)).unwrap());
    let error = propagate(&mut world).unwrap_err();
    assert_eq!((error.code(), error.entity()), ("scene.missing_parent", Some(id(2))));

    let mut world = chain();
    world.insert(world.entity(id(1)).unwrap(), Parent { entity: id(3) }).unwrap();
    assert_eq!(propagate(&mut world).unwrap_err().code(), "scene.parent_loop");
}

#[test]
fn a_restored_world_is_computed_again() {
    let mut world = chain();
    let snapshot = world.snapshot();
    world.get_mut::<Transform>(world.entity(id(1)).unwrap()).unwrap().position[0] = 7.0;
    propagate(&mut world).unwrap();
    world.restore(&snapshot);
    propagate(&mut world).unwrap();
    assert_eq!(x(&world, 3), 111.0);
}

#[test]
fn forty_thousand_fixed_props_cost_nothing_per_tick() {
    let mut world = World::new(1);
    for n in 0..40_000 {
        world.spawn((at(n as f64), Parked)).unwrap();
    }
    world.spawn_with_id(id(1), (at(0.0),)).unwrap();
    world.spawn_with_id(id(2), (at(1.0), Parent { entity: id(1) })).unwrap();
    propagate(&mut world).unwrap();
    propagate(&mut world).unwrap();
    let before = world.change_stamp();
    let fastest = (0..20)
        .map(|_| {
            let start = Instant::now();
            propagate(&mut world).unwrap();
            start.elapsed()
        })
        .min()
        .unwrap();
    // Nothing is written at all.
    let written = world.query_since::<&GlobalTransform, ()>(0).unwrap().len();
    let changed = world.query_since::<&GlobalTransform, valkyrie_ecs::Changed<GlobalTransform>>(before).unwrap().len();
    assert_eq!((written, changed), (40_002, 0));
    // Printed, not judged: a test must not fail because the PC is busy.
    println!("40,000 fixed props: {fastest:?} per tick");

    // One of them moving costs its page, not the city.
    world.get_mut::<Transform>(world.entity(id(1)).unwrap()).unwrap().position[0] = 3.0;
    let start = Instant::now();
    propagate(&mut world).unwrap();
    println!("one moving: {:?}", start.elapsed());
    assert_eq!(x(&world, 2), 4.0);
}

#[test]
fn props_hanging_on_fixed_groups_are_not_rewritten_either() {
    let mut world = World::new(1);
    for group in 0..100 {
        // Every other group is only a folder, without a place of its own.
        let name = id(1_000_000 + group);
        match group % 2 {
            0 => drop(world.spawn_with_id(name, (at(group as f64),)).unwrap()),
            _ => drop(world.spawn_with_id(name, (Parked,)).unwrap()),
        }
    }
    for n in 0..40_000 {
        world.spawn((at(n as f64), Parent { entity: id(1_000_000 + n % 100) })).unwrap();
    }
    propagate(&mut world).unwrap();
    propagate(&mut world).unwrap();
    let before = world.change_stamp();
    let start = Instant::now();
    propagate(&mut world).unwrap();
    println!("40,000 props in groups: {:?} per tick", start.elapsed());
    let written = world.query_since::<&GlobalTransform, valkyrie_ecs::Changed<GlobalTransform>>(before).unwrap().len();
    assert_eq!(written, 0);
}

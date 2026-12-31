//! The checks of spike 17 on the engine's characters.

mod common;

use common::*;
use valkyrie_ecs::{Entity, World};
use valkyrie_engine::Engine;
use valkyrie_physics::{Character, CharacterControl, CharacterState, RigidBody};
use valkyrie_scene::Transform;

/// The character's capsule: 1.8 m tall, its middle 0.9 m above its feet.
fn person() -> Character {
    Character {
        radius: 0.3,
        half_height: 0.6,
        step_height: 0.3,
        slope_limit: 45f32.to_radians(),
        ..Character::default()
    }
}

const HALF: f64 = 0.9;

/// A character standing with its feet at `feet`.
fn stand(world: &mut World, feet: [f64; 3]) -> valkyrie_core::Result<()> {
    let middle = at([feet[0], feet[1] + HALF + 0.03, feet[2]]);
    world.spawn((middle, person(), CharacterControl::default())).map(drop)
}

fn character(e: &Engine) -> Entity {
    let all = e.world().ids().map(|i| entity(e, i));
    all.into_iter().find(|&i| e.world().get::<Character>(i).is_some()).expect("there is one")
}

fn feet(e: &Engine, it: Entity) -> [f64; 3] {
    let [x, y, z] = position(e, it);
    [x, y - HALF - 0.03, z]
}

/// Walks along x for some ticks and returns the greatest height of the feet on the way.
fn walk(e: &mut Engine, speed: f32, ticks: u32) -> f64 {
    let it = character(e);
    let mut highest = 0.0f64;
    for _ in 0..ticks {
        e.world_mut().get_mut::<CharacterControl>(it).unwrap().walk = [speed, 0.0, 0.0];
        e.tick().unwrap();
        highest = highest.max(feet(e, it)[1]);
    }
    highest
}

/// Eight steps of 20 cm, starting 2 m ahead, at a distance from the world's centre.
fn stairs(far: f64) -> Engine {
    engine(4, move |w| {
        w.spawn((at([far, -1.0, 0.0]), cube([500.0, 1.0, 500.0]), rough()))?;
        for i in 0..8 {
            let height = 0.1 * f64::from(i + 1) as f32 as f64;
            let middle = at([far + 6.0 + f64::from(i) * 0.35, height, 0.0]);
            w.spawn((middle, cube([4.0, height as f32, 2.0])))?;
        }
        stand(w, [far, 0.0, 0.0])
    })
}

#[test]
fn climbs_20_cm_stairs_also_100_km_from_the_centre() {
    let ends: Vec<[f64; 3]> = [0.0, 100_000.0]
        .map(|far| {
            let mut e = stairs(far);
            walk(&mut e, 2.0, 180);
            let [x, y, z] = feet(&e, character(&e));
            [x - far, y, z]
        })
        .into();
    assert!(ends[0][1] > 1.5, "height {} m of 1.6", ends[0][1]);
    let apart = (ends[0][0] - ends[1][0]).abs().max((ends[0][1] - ends[1][1]).abs());
    assert!(apart < 0.01, "100 km out it ends {apart} m elsewhere: {ends:?}");
}

#[test]
fn stops_at_a_60_cm_ledge() {
    let mut e = engine(4, |w| {
        floor(w)?;
        w.spawn((at([3.0, 0.3, 0.0]), cube([1.0, 0.3, 2.0])))?;
        stand(w, [0.0; 3])
    });
    let highest = walk(&mut e, 2.0, 180);
    assert!(highest < 0.35, "got up to {highest} m");
}

#[test]
fn walks_up_a_30_degree_slope_and_not_a_60_degree_one() {
    for degrees in [30.0f32, 60.0] {
        let mut e = engine(4, move |w| {
            floor(w)?;
            let a = f64::from(degrees.to_radians());
            let half = degrees.to_radians() * 0.5;
            let ramp = Transform {
                position: [2.0 + 4.0 * a.cos(), 4.0 * a.sin() - 0.2 * a.cos(), 0.0],
                rotation: [0.0, 0.0, half.sin(), half.cos()],
                ..Transform::default()
            };
            w.spawn((ramp, cube([4.0, 0.2, 2.0])))?;
            stand(w, [0.0; 3])
        });
        let highest = walk(&mut e, 2.0, 180);
        if degrees < 45.0 {
            assert!(highest > 1.2, "up 30 degrees it only got to {highest} m");
        } else {
            assert!(highest < 0.5, "up 60 degrees it got to {highest} m");
        }
    }
}

#[test]
fn jumps_as_high_as_its_speed_says_and_lands() {
    let mut e = engine(4, |w| {
        floor(w)?;
        stand(w, [0.0; 3])
    });
    walk(&mut e, 0.0, 10);
    let it = character(&e);
    e.world_mut().get_mut::<CharacterControl>(it).unwrap().jump = (2.0f32 * 9.81 * 1.2).sqrt();
    let highest = walk(&mut e, 0.0, 120);
    assert!((highest - 1.2).abs() < 0.1, "height {highest} m");
    assert!(get::<CharacterState>(&e, it).grounded && feet(&e, it)[1].abs() < 0.02, "it stands at {:?}", feet(&e, it));
    assert_eq!(get::<CharacterControl>(&e, it).jump, 0.0, "the jump is used up");
}

#[test]
fn walks_off_a_3_m_roof_and_lands() {
    let mut e = engine(4, |w| {
        floor(w)?;
        w.spawn((at([0.0, 1.5, 0.0]), cube([1.0, 1.5, 1.0])))?;
        stand(w, [0.0, 3.0, 0.0])
    });
    walk(&mut e, 2.0, 180);
    let it = character(&e);
    assert!(feet(&e, it)[1] < 0.1 && get::<CharacterState>(&e, it).grounded, "at {:?}", feet(&e, it));
}

#[test]
fn does_not_pass_a_thin_wall_at_70_metres_a_second() {
    let mut e = engine(4, |w| {
        floor(w)?;
        w.spawn((at([10.0, 2.0, 0.0]), cube([0.05, 2.0, 3.0])))?;
        stand(w, [0.0; 3])
    });
    walk(&mut e, 70.0, 60);
    assert!(feet(&e, character(&e))[0] < 10.0, "at {:?}", feet(&e, character(&e)));
}

#[test]
fn rides_a_moving_platform() {
    let mut e = engine(4, |w| {
        let kinematic = RigidBody { kinematic: true, ..loose() };
        w.spawn((at([0.0, 0.5, 0.0]), cube([2.0, 0.2, 2.0]), kinematic))?;
        stand(w, [0.0, 0.7, 0.0])
    });
    let platform = entity(&e, e.world().ids().min().unwrap());
    walk(&mut e, 0.0, 30);
    for _ in 0..180 {
        e.world_mut().get_mut::<Transform>(platform).unwrap().position[0] += 2.0 / 60.0;
        e.tick().unwrap();
    }
    let along = feet(&e, character(&e))[0];
    assert!((along - 6.0).abs() < 0.5, "moved {along} of 6 m");
}

#[test]
fn pushes_a_20_kg_crate() {
    let mut e = engine(4, |w| {
        floor(w)?;
        let heavy = RigidBody { mass: 20.0, ..loose() };
        w.spawn((at([1.5, 0.3, 0.0]), cube([0.3; 3]), heavy, rough()))?;
        stand(w, [0.0; 3])
    });
    walk(&mut e, 2.0, 180);
    let crate_ =
        e.world().ids().map(|i| entity(&e, i)).find(|&i| e.world().get::<RigidBody>(i).is_some()).expect("the crate");
    let moved = position(&e, crate_)[0] - 1.5;
    assert!(moved > 2.0, "the crate moved {moved} m");
    assert!(feet(&e, character(&e))[0] < position(&e, crate_)[0], "the character stays behind it");
}

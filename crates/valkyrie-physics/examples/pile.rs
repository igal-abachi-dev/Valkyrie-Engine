//! Times 5,000 bodies, the arena of spike 2: `cargo xtask bench pile`.
//!
//! Boxes, balls and capsules fall into a walled arena with a slowly turning bar that keeps the
//! pile moving, and a seventh of them are thrown up every ten seconds. 1,800 ticks on 8 threads.
//! `tick` is the whole engine tick; `physics` is the time in the physics systems alone, which is
//! what the spike's step was.
//!
//! The second run has the same bodies asleep on a floor while something flies across the world
//! with the physics origin following it, so that the origin shifts every two kilometres. The
//! last two are crowds of 100 and 1,000 characters, physics time only.

#[path = "../tests/common/mod.rs"]
mod common;

use common::*;
use std::time::Instant;
use valkyrie_core::{Quat, Vec3};
use valkyrie_engine::Engine;
use valkyrie_physics::{CapsuleShape, Character, CharacterControl, PhysicsArea, RigidBody, Sleep, Velocity};
use valkyrie_scene::Transform;

const BODIES: usize = 5000;

/// The mean and the slowest 1 %, in milliseconds, and the slowest of all.
fn summary(mut times: Vec<f64>) -> (f64, f64, f64) {
    times.sort_by(f64::total_cmp);
    (times.iter().sum::<f64>() / times.len() as f64, times[(times.len() - 1) * 99 / 100], times[times.len() - 1])
}

fn hash(i: u64) -> u64 {
    let x = i.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 31)
}

fn arena() -> Engine {
    engine(8, |w| {
        for i in 0..BODIES {
            let (ix, iz, iy) = (i % 25, i / 25 % 25, i / 625);
            let h = hash(i as u64);
            let jitter = |shift: u32| f64::from(((h >> shift) % 100) as u32) * 0.002;
            let position =
                [ix as f64 * 2.0 - 24.0 + jitter(0), iy as f64 * 1.6 + 2.5, iz as f64 * 2.0 - 24.0 + jitter(8)];
            let body = (at(position), RigidBody::default());
            match i % 3 {
                0 => w.spawn((body.0, body.1, cube([0.5, 0.4, 0.6])))?,
                1 => w.spawn((body.0, body.1, ball(0.5)))?,
                _ => {
                    let upright = CapsuleShape { radius: 0.35, half_height: 0.4, ..CapsuleShape::default() };
                    w.spawn((body.0, body.1, upright))?
                }
            };
        }
        w.spawn((at([0.0, -1.0, 0.0]), cube([40.0, 1.0, 40.0])))?;
        for (position, half) in [
            ([-31.0, 10.0, 0.0], [1.0, 10.0, 40.0]),
            ([31.0, 10.0, 0.0], [1.0, 10.0, 40.0]),
            ([0.0, 10.0, -31.0], [40.0, 10.0, 1.0]),
            ([0.0, 10.0, 31.0], [40.0, 10.0, 1.0]),
        ] {
            w.spawn((at(position), cube(half)))?;
        }
        let bar = RigidBody { kinematic: true, ..RigidBody::default() };
        w.spawn((at([0.0, 0.9, 0.0]), cube([24.0, 0.8, 0.5]), bar)).map(drop)
    })
}

/// The kinematic bar, which is turned by hand each tick.
fn bar(e: &Engine) -> valkyrie_ecs::Entity {
    let world = e.world();
    let all = world.ids().map(|i| entity(e, i));
    all.into_iter().find(|&i| world.get::<RigidBody>(i).is_some_and(|b| b.kinematic)).expect("the bar")
}

fn moving_bodies(e: &Engine) -> Vec<valkyrie_ecs::Entity> {
    let world = e.world();
    let mut all: Vec<_> = (world.ids().map(|i| entity(e, i)))
        .filter(|&i| world.get::<RigidBody>(i).is_some_and(|b| !b.kinematic))
        .collect();
    all.sort_unstable();
    all
}

fn timed(e: &mut Engine) -> (f64, f64) {
    let start = Instant::now();
    e.tick().expect("the tick runs");
    let tick = start.elapsed().as_secs_f64() * 1000.0;
    let physics = (e.schedule().timings().iter())
        .filter(|(name, _)| name.starts_with("physics."))
        .map(|(_, time)| time.as_secs_f64() * 1000.0)
        .sum();
    (tick, physics)
}

fn pile() -> [(f64, f64, f64); 2] {
    let mut e = arena();
    e.tick().expect("the tick runs");
    let (bar, bodies) = (bar(&e), moving_bodies(&e));
    let (mut ticks, mut physics) = (Vec::new(), Vec::new());
    for tick in 1..1800u32 {
        let turn = Quat::from_axis_angle(Vec3::Y, tick as f32 * 0.5 / 60.0);
        e.world_mut().get_mut::<Transform>(bar).expect("the bar").rotation = turn.to_array();
        if tick % 600 == 0 {
            let group = (tick / 600) as usize % 7;
            for (i, &body) in bodies.iter().enumerate().skip(group).step_by(7) {
                let linear = [((i % 5) as f32 - 2.0) * 2.0, 12.0, ((i % 3) as f32 - 1.0) * 2.0];
                let world = e.world_mut();
                world.get_mut::<Velocity>(body).expect("moving").linear = linear;
                world.get_mut::<Sleep>(body).expect("moving").asleep = false;
            }
        }
        let (all, own) = timed(&mut e);
        ticks.push(all);
        physics.push(own);
    }
    [summary(ticks), summary(physics)]
}

/// The worst tick in which the origin moved, among 5,000 sleeping bodies.
fn shifting() -> (f64, f64, f64) {
    let mut e = engine(8, |w| {
        w.spawn((at([0.0, -1.0, 0.0]), cube([500.0, 1.0, 500.0])))?;
        for i in 0..BODIES {
            let position = [(i % 100) as f64 * 2.0, 0.5, (i / 100) as f64 * 2.0];
            let asleep = Sleep { asleep: true, time_left: 0.0 };
            w.spawn((at(position), cube([0.5; 3]), RigidBody::default(), asleep))?;
        }
        let velocity = Velocity { linear: [600.0, 0.0, 0.0], ..Velocity::default() };
        let weightless = RigidBody { weightless: true, linear_damping: 0.0, ..loose() };
        let player = w.spawn((at([0.0, 50.0, 0.0]), ball(0.5), weightless, velocity))?;
        w.spawn((at([0.0; 3]), PhysicsArea { follow: id(w, player), ..PhysicsArea::default() })).map(drop)
    });
    e.step(10).expect("the ticks run");
    // 600 m/s passes 2 km every 200 ticks, so 1,200 ticks see the origin move five times.
    summary((0..1200).map(|_| timed(&mut e).0).collect())
}

/// Characters walking to and fro on a flat floor, a metre apart, as in spike 17.
fn crowd(people: u32) -> (f64, f64, f64) {
    let mut e = engine(8, move |w| {
        w.spawn((at([0.0, -1.0, 0.0]), cube([200.0, 1.0, 200.0])))?;
        for i in 0..people {
            let middle = at([f64::from(i % 40) - 20.0, 0.93, f64::from(i / 40) - 12.0]);
            let person = Character { radius: 0.3, half_height: 0.6, ..Character::default() };
            w.spawn((middle, person, CharacterControl::default()))?;
        }
        Ok(())
    });
    e.step(1).expect("the tick runs");
    let all: Vec<_> =
        (e.world().ids().map(|i| entity(&e, i))).filter(|&i| e.world().get::<CharacterControl>(i).is_some()).collect();
    let mut times = Vec::new();
    for tick in 0..600u32 {
        for (i, &person) in all.iter().enumerate() {
            let way = if (tick / 120 + i as u32) % 2 == 0 { 1.5 } else { -1.5 };
            e.world_mut().get_mut::<CharacterControl>(person).expect("walks").walk = [way, 0.0, 0.0];
        }
        times.push(timed(&mut e).1);
    }
    summary(times)
}

fn main() {
    let bench = std::env::args().any(|a| a == "--bench");
    let [tick, physics] = pile();
    let shift = shifting();
    let results = [
        ("tick", tick),
        ("physics", physics),
        ("shifting", shift),
        ("crowd_100", crowd(100)),
        ("crowd_1000", crowd(1000)),
    ];
    for (name, (mean, slow, worst)) in results {
        if bench {
            println!("BENCH {name}_mean ms {mean:.4}");
            println!("BENCH {name}_p99 ms {slow:.4}");
            println!("BENCH {name}_max ms {worst:.4}");
        } else {
            println!("{name}: {mean:.3} ms, slowest 1 % {slow:.3} ms, slowest {worst:.3} ms");
        }
    }
}

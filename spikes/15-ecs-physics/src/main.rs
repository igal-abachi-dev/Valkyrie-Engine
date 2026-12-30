//! What it costs to copy 10,000 PhysX bodies into the engine's own ECS each step.

#[allow(dead_code)]
#[path = "../../01-ecs/own-core/src/ecs.rs"]
mod ecs;

use ecs::{Entity, World};
use rayon::prelude::*;
use std::time::Instant;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct State {
    position: [f32; 3],
    rotation: [f32; 4],
    velocity: [f32; 3],
    id: u32,
}

#[derive(Clone, Copy)]
struct Position([f32; 3]);
#[derive(Clone, Copy)]
struct Rotation([f32; 4]);
#[derive(Clone, Copy)]
struct Velocity([f32; 3]);

unsafe extern "C" {
    fn ep_create(threads: i32);
    fn ep_add(x: f32, y: f32, z: f32, kinematic: i32);
    fn ep_step(dt: f32);
    fn ep_get_one(id: u32, out: *mut State);
    fn ep_get_all(out: *mut State);
    fn ep_get_active(out: *mut State) -> u32;
    fn ep_set_targets(input: *const State, count: u32);
}

/// Body id to the row that holds it. All bodies share one archetype and none are removed
/// here, so the row can be kept; an engine must update it when rows move.
struct Bodies {
    rows: Vec<(u32, u32)>,
    entities: Vec<Entity>,
}

fn store(world: &World, bodies: &Bodies, states: &[State]) {
    let (a, _) = bodies.rows[0];
    let position = world.slice::<Position>(a as usize).get();
    let rotation = world.slice::<Rotation>(a as usize).get();
    let velocity = world.slice::<Velocity>(a as usize).get();
    for s in states {
        let row = bodies.rows[s.id as usize].1 as usize;
        position[row] = Position(s.position);
        rotation[row] = Rotation(s.rotation);
        velocity[row] = Velocity(s.velocity);
    }
}

#[derive(Default)]
struct Times(Vec<f64>);
impl Times {
    fn time<R>(&mut self, f: impl FnOnce() -> R) -> R {
        let t = Instant::now();
        let r = f();
        self.0.push(t.elapsed().as_secs_f64() * 1e3);
        r
    }
    fn report(&mut self) -> String {
        self.0.sort_by(f64::total_cmp);
        let at = |p: f64| self.0[((self.0.len() - 1) as f64 * p) as usize];
        format!("p50={:.3} p99={:.3}", at(0.5), at(0.99))
    }
}

fn main() {
    const MOVING: usize = 10_000;
    const DRIVEN: usize = 500;
    let mut world = World::default();
    let mask = 1u64 << world.register::<Position>() | 1 << world.register::<Rotation>() | 1 << world.register::<Velocity>();
    let mut bodies = Bodies { rows: Vec::new(), entities: Vec::new() };
    unsafe { ep_create(8) };
    // 2,000 short stacks, five boxes each, then 500 kinematic boxes the game moves.
    for i in 0..MOVING + DRIVEN {
        let kinematic = i >= MOVING;
        let (x, y, z) = if kinematic {
            (((i - MOVING) % 50) as f32 * 3.0, 1.0, -20.0 - ((i - MOVING) / 50) as f32 * 3.0)
        } else {
            ((i / 5 % 50) as f32 * 3.0, 0.6 + (i % 5) as f32 * 1.15, (i / 5 / 50) as f32 * 3.0)
        };
        unsafe { ep_add(x, y, z, kinematic as i32) };
        let (e, a, row) = world.spawn(mask);
        world.write(a, row, Position([x, y, z]));
        bodies.rows.push((a as u32, row as u32));
        bodies.entities.push(e);
    }
    assert_eq!(bodies.entities.len(), MOVING + DRIVEN);

    let total = MOVING + DRIVEN;
    let mut states = vec![State::default(); total];
    let mut targets = vec![State { rotation: [0.0, 0.0, 0.0, 1.0], ..Default::default() }; DRIVEN];
    for (phase, steps) in [("falling", 90), ("settling", 150), ("at_rest", 120)] {
        // Let the stacks come to rest between the measured phases.
        if phase == "at_rest" {
            for _ in 0..600 {
                unsafe { ep_step(1.0 / 60.0) };
            }
        }
        let [mut step, mut one, mut many_threads, mut all, mut active, mut write] = std::array::from_fn(|_| Times::default());
        let mut moved = 0;
        for tick in 0..steps {
            for (k, t) in targets.iter_mut().enumerate() {
                let along = (k % 50) as f32 * 3.0 + (tick as f32 * 0.05).sin();
                t.position = [along, 1.0, -20.0 - (k / 50) as f32 * 3.0];
                t.id = (MOVING + k) as u32;
            }
            write.time(|| unsafe { ep_set_targets(targets.as_ptr(), DRIVEN as u32) });
            step.time(|| unsafe { ep_step(1.0 / 60.0) });
            one.time(|| {
                for (id, s) in states.iter_mut().enumerate() {
                    unsafe { ep_get_one(id as u32, s) };
                }
                store(&world, &bodies, &states);
            });
            many_threads.time(|| {
                states.par_chunks_mut(512).enumerate().for_each(|(chunk, out)| {
                    for (i, s) in out.iter_mut().enumerate() {
                        unsafe { ep_get_one((chunk * 512 + i) as u32, s) };
                    }
                });
                store(&world, &bodies, &states);
            });
            all.time(|| {
                unsafe { ep_get_all(states.as_mut_ptr()) };
                store(&world, &bodies, &states);
            });
            moved = active.time(|| {
                let n = unsafe { ep_get_active(states.as_mut_ptr()) } as usize;
                store(&world, &bodies, &states[..n]);
                n
            });
        }
        println!("phase={phase} bodies={total} moved_at_end={moved}");
        println!("  physics_step        ms {}", step.report());
        println!("  call_per_body       ms {}", one.report());
        println!("  call_per_body_8thr  ms {}", many_threads.report());
        println!("  one_call_all        ms {}", all.report());
        println!("  one_call_moved_only ms {}", active.report());
        println!("  set_500_kinematic   ms {}", write.report());
    }
}

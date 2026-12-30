//! Destruction, cloth and drag.
use crate::engines::{BodyDesc, Params, create};
use crate::scene::state_hash;
use std::time::Instant;

const WALL: usize = 12; // bricks along one side
const HIGH: usize = 15;
const BREAK_FORCE: f32 = 60_000.0; // newtons; a brick weighs about 2.5 kN

/// A square building of welded bricks, hit by a 33 t ball at 40 m/s.
fn destruction(name: &str, threads: usize) {
    let mut bodies = Vec::new();
    let mut id = std::collections::HashMap::new();
    // Ring of bricks around a 12x12 footprint, so walls share corner columns.
    let ring: Vec<(usize, usize)> = (0..WALL)
        .map(|x| (x, 0))
        .chain((1..WALL).map(|z| (WALL - 1, z)))
        .chain((0..WALL - 1).rev().map(|x| (x, WALL - 1)))
        .chain((1..WALL - 1).rev().map(|z| (0, z)))
        .collect();
    for y in 0..HIGH {
        for (k, &(x, z)) in ring.iter().enumerate() {
            id.insert((k, y), bodies.len());
            bodies.push(BodyDesc {
                motion: 2,
                half: [0.5, 0.25, 0.5],
                pos: [x as f32, 0.25 + 0.5 * y as f32, z as f32],
                ..Default::default()
            });
        }
    }
    let bricks = bodies.len();
    let ball = bricks;
    bodies.push(BodyDesc { shape: 1, motion: 2, half: [2.0, 0.0, 0.0], pos: [5.5, 2.1, -30.0], ..Default::default() });
    bodies.push(BodyDesc { half: [100.0, 1.0, 100.0], pos: [0.0, -1.0, 0.0], ..Default::default() });

    let mut e = create(name, &bodies, &Params::default(), threads);
    let mut welds = 0;
    for y in 0..HIGH {
        for k in 0..ring.len() {
            e.weld(id[&(k, y)], id[&((k + 1) % ring.len(), y)]);
            welds += 1;
            if y + 1 < HIGH {
                e.weld(id[&(k, y)], id[&(k, y + 1)]);
                welds += 1;
            }
        }
    }
    let mut state = vec![0.0; bodies.len() * 13];
    let (mut broken_at_rest, mut broken, mut total_ms) = (0, 0, 0.0);
    let ticks = 900;
    let mut hash = 0u64;
    for tick in 0..ticks {
        if tick == 180 {
            broken_at_rest = broken;
            e.set_velocity(ball, [0.0, 2.0, 40.0]);
        }
        if tick < 180 {
            e.set_velocity(ball, [0.0, 0.0, 0.0]);
        }
        let t = Instant::now();
        e.step();
        // Let the building settle for 2 s before welds may break.
        if tick >= 120 {
            broken += e.break_welds(BREAK_FORCE);
        }
        total_ms += t.elapsed().as_secs_f64() * 1000.0;
        e.state(&mut state);
        hash = state_hash(&state) ^ hash.rotate_left(1);
    }
    let fallen = (0..bricks)
        .filter(|&i| {
            let p = &state[i * 13..i * 13 + 3];
            (0..3).any(|k| (p[k] - bodies[i].pos[k]).abs() > 0.5)
        })
        .count();
    println!(
        "{name} destruction threads={threads} bricks={bricks} welds={welds} broken_before_hit={broken_at_rest} broken={broken} \
         displaced={fallen} ball_end_z={:.1} mean_ms={:.3} hash={hash:016x}",
        state[ball * 13 + 2],
        total_ms / ticks as f64
    );
}

/// A 10 kg sheet held at its corners catches a 4 kg ball.
fn cloth(name: &str, threads: usize) {
    let (n, spacing) = (33usize, 0.125f32);
    let ball = BodyDesc { shape: 1, motion: 2, half: [0.1, 0.0, 0.0], pos: [0.02, 6.0, 0.01], ..Default::default() };
    let floor = BodyDesc { half: [20.0, 1.0, 20.0], pos: [0.0, -1.0, 0.0], ..Default::default() };
    let mut e = create(name, &[ball, floor], &Params::default(), threads);
    if !e.add_cloth(n, spacing, 3.0) {
        println!("{name} cloth not supported");
        return;
    }
    let mut state = vec![0.0; 2 * 13];
    let (mut total_ms, mut lowest, mut stretch) = (0.0, f32::MAX, 0.0f32);
    for _ in 0..600 {
        let t = Instant::now();
        e.step();
        total_ms += t.elapsed().as_secs_f64() * 1000.0;
        e.state(&mut state);
        lowest = lowest.min(state[1]);
        let p = e.cloth_positions();
        for i in 0..n {
            for j in 0..n - 1 {
                for (a, b) in [(i * n + j, i * n + j + 1), (j * n + i, (j + 1) * n + i)] {
                    let d: f32 = (0..3).map(|k| (p[a][k] - p[b][k]).powi(2)).sum::<f32>().sqrt();
                    stretch = stretch.max(d / spacing - 1.0);
                }
            }
        }
    }
    println!(
        "{name} cloth threads={threads} vertices={} mean_ms={:.3} worst_stretch={:.1}% ball_lowest_y={lowest:.2} ball_end_y={:.2} caught={}",
        n * n,
        total_ms / 600.0,
        stretch * 100.0,
        state[1],
        state[1] > 0.5
    );
}

/// Terminal velocity with the engine's own drag, against v = sqrt(2mg / (rho A Cd)).
fn drag(name: &str) {
    let r = 0.25f32;
    let ball = BodyDesc { shape: 1, motion: 2, half: [r, 0.0, 0.0], pos: [0.0, 5000.0, 0.0], ..Default::default() };
    let mut e = create(name, &[ball], &Params::default(), 1);
    if !e.drag(0) {
        println!("{name} drag not built in");
        return;
    }
    let mut state = vec![0.0; 13];
    for _ in 0..3600 {
        e.drag(0);
        e.step();
    }
    e.state(&mut state);
    let mass = 1000.0 * 4.0 / 3.0 * std::f32::consts::PI * r * r * r;
    let area = std::f32::consts::PI * r * r;
    let truth = |cd: f32| (2.0 * mass * 9.81 / (1.225 * area * cd)).sqrt();
    println!(
        "{name} drag terminal={:.1} m/s textbook(Cd=1.0)={:.1} textbook(sphere Cd=0.47)={:.1}",
        -state[8],
        truth(1.0),
        truth(0.47)
    );
}

pub fn run(name: &str, threads: usize) {
    destruction(name, threads);
    cloth(name, threads);
    drag(name);
}

//! Times 200 cars, as spike 14 did: `cargo xtask bench vehicles`.
//!
//! The cars stand on a flat floor, 20 to a row, brake for a second and then drive with the pedal
//! at 0.4, half of them steering each way. The parked run asks them nothing and times the last
//! 300 of its 600 ticks. `tick` is the whole engine tick; `physics` is the time in the physics
//! systems alone, the vehicles included, which is what the spike's step was.

#[path = "../tests/common/mod.rs"]
mod common;

use common::{Rig, pedals};
use std::time::Instant;
use valkyrie_core::Vec3;
use valkyrie_vehicle::Design;

const CARS: usize = 200;

/// The mean and the slowest 1 %, in milliseconds.
fn summary(mut times: Vec<f64>) -> (f64, f64) {
    times.sort_by(f64::total_cmp);
    (times.iter().sum::<f64>() / times.len() as f64, times[(times.len() - 1) * 99 / 100])
}

/// Times of the whole tick and of the physics systems.
fn run(threads: usize, parked: bool) -> [(f64, f64); 2] {
    let mut r = Rig::new(0.0, threads);
    let car = Design::car();
    for i in 0..CARS {
        r.car(&car, Vec3::new((i % 20) as f32 * 8.0, 0.67, (i / 20) as f32 * 12.0));
    }
    let (mut times, mut physics) = (Vec::with_capacity(600), Vec::with_capacity(600));
    for tick in 0..600 {
        for i in 0..CARS {
            let input = if parked {
                pedals(0.0, 0.0, 0.0)
            } else {
                let (go, brake) = if tick < 60 { (0.0, 1.0) } else { (0.4, 0.0) };
                pedals(go, if i % 2 == 1 { 0.2 } else { -0.2 }, brake)
            };
            r.input(i, input);
        }
        let start = Instant::now();
        r.step();
        if tick >= 300 || !parked {
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            let timings = r.engine.schedule().timings();
            let own = timings.iter().filter(|(name, _)| name.starts_with("physics."));
            physics.push(own.map(|(_, time)| time.as_secs_f64() * 1000.0).sum());
        }
    }
    [summary(times), summary(physics)]
}

fn main() {
    let bench = std::env::args().any(|a| a == "--bench");
    for (name, threads, parked) in
        [("driving_1_thread", 1, false), ("driving_8_threads", 8, false), ("parked_8_threads", 8, true)]
    {
        for (what, (mean, slow)) in ["tick", "physics"].into_iter().zip(run(threads, parked)) {
            if bench {
                println!("BENCH {name}_{what}_mean ms {mean:.4}");
                println!("BENCH {name}_{what}_p99 ms {slow:.4}");
            } else {
                println!("200 cars, {name}, {what}: {mean:.3} ms, slowest 1 % {slow:.3} ms");
            }
        }
    }
}

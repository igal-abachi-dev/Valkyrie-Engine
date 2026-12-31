//! Times the building of spike 13, untouched and hit:
//! `cargo run --release -p valkyrie-physics --example building`.

#[path = "../tests/town/mod.rs"]
mod town;

use std::time::Instant;
use town::*;

fn main() {
    for vehicle in [Vehicle::None, Vehicle::Car, Vehicle::Truck] {
        let mut e = town(8, vehicle);
        e.step(1).unwrap();
        let mut times = Vec::new();
        let mut worst = 0.0f64;
        let ticks = if vehicle == Vehicle::None { 600 } else { 150 };
        for _ in 0..ticks {
            let start = Instant::now();
            e.tick().unwrap();
            times.push(start.elapsed().as_secs_f64() * 1000.0);
            worst = worst.max(stretch(&e));
        }
        times.sort_by(f64::total_cmp);
        if vehicle != Vehicle::None {
            e.step(1200).unwrap();
            let mut rest: Vec<f64> = (0..300)
                .map(|_| {
                    let start = Instant::now();
                    e.tick().unwrap();
                    start.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            rest.sort_by(f64::total_cmp);
            println!("{vehicle:?} 20 s later: tick median {:.3} ms, p99 {:.3} ms", rest[150], rest[297]);
        }
        let (free, all) = loose(&e);
        println!(
            "{vehicle:?}: tick median {:.3} ms, p99 {:.3} ms, max {:.3} ms; welds {} broken {}; loose {free} of {all}; \
             worst ragdoll stretch {:.4} m",
            times[times.len() / 2],
            times[times.len() * 99 / 100],
            times[times.len() - 1],
            welds(&e),
            broken_welds(&e),
            worst,
        );
    }
}

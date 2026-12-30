//! Runs the workload of spike 1.
//!
//! ```text
//! cargo run --release --example workload -- [--threads N] [--ticks N] [--bench]
//!                                           [--record FILE] [--check FILE] [--hash]
//! ```
//!
//! `--record` and `--check` hash the state after every tick; `--check` compares with a file.

mod sim;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use valkyrie_core::ThreadPool;
use valkyrie_ecs::Recording;

fn option(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let bench = args.iter().any(|a| a == "--bench");
    let ticks: usize = option(&args, "--ticks").map_or(Ok(if bench { 600 } else { 1000 }), |v| v.parse())?;
    // The spike's numbers were taken with 16 threads.
    let threads: usize = option(&args, "--threads").map_or(Ok(16), |v| v.parse())?;
    let record = option(&args, "--record").map(PathBuf::from);
    let check = option(&args, "--check").map(PathBuf::from);
    let hashing = record.is_some() || check.is_some() || args.iter().any(|a| a == "--hash");

    let mut world = sim::world(sim::ENTITIES);
    world.use_pool(Arc::new(ThreadPool::new(threads)?));
    let mut schedule = sim::schedule();
    schedule.build(&mut world)?;

    let mut run = Recording::new();
    run.header.insert("scenario".into(), "workload of spike 1".into());
    run.header.insert("entities".into(), sim::ENTITIES.to_string());
    run.header.insert("seed".into(), sim::SEED.to_string());
    let mut times = Vec::with_capacity(ticks);
    let mut hash_times = Vec::new();
    for _ in 0..ticks {
        let start = Instant::now();
        schedule.run(&mut world)?;
        times.push(start.elapsed().as_secs_f64() * 1000.0);
        if hashing || bench {
            let start = Instant::now();
            run.hashes.push(world.state_hash());
            hash_times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }

    // The first 100 ticks are warm-up.
    times.drain(..100.min(times.len() / 2));
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    let p99 = times[(times.len() - 1) * 99 / 100];
    let hash_ms = hash_times.iter().sum::<f64>() / hash_times.len().max(1) as f64;
    let last = world.state_hash();

    if bench {
        let snapshot = world.snapshot();
        let start = Instant::now();
        world.restore(&snapshot);
        let restore = start.elapsed().as_secs_f64() * 1000.0;
        println!("BENCH tick_mean ms {mean:.4}");
        println!("BENCH tick_p99 ms {p99:.4}");
        println!("BENCH state_hash ms {hash_ms:.4}");
        println!("BENCH restore ms {restore:.4}");
        return Ok(());
    }
    println!(
        "threads={threads} ticks={ticks} alive={} mean_ms={mean:.3} p99_ms={p99:.3} hash_ms={hash_ms:.3} last={last:016x}",
        world.len()
    );
    if let Some(path) = record {
        std::fs::write(&path, run.to_text())?;
        println!("recorded {} ticks in {}", run.hashes.len(), path.display());
    }
    if let Some(path) = check {
        let recorded = Recording::parse(&std::fs::read_to_string(&path)?)?;
        if let Some(tick) = recorded.first_difference(&run.hashes) {
            return Err(format!("differs from {} at tick {tick}", path.display()).into());
        }
        let compared = recorded.hashes.len().min(run.hashes.len());
        println!("{compared} ticks match {}", path.display());
    }
    Ok(())
}

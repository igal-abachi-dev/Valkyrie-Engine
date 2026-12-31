//! What it costs to be able to stop game code, on one system over 10,000 entities: not at all,
//! by counting instructions (fuel), or by a clock that another thread advances (epochs). Also
//! what a fresh instance costs, with and without a pool of them.
//!
//! Run on an idle computer:
//! `cargo run --release -p valkyrie-script --example stopping -- path/to/script_test_game.wasm`

use std::time::Instant;
use wasmtime::{Config, Engine, InstanceAllocationStrategy, Linker, Module, PoolingAllocationConfig, Store};

const ROWS: usize = 10_000;
const CALLS: usize = 400;

/// The bytes of one call of the test game's `drive`.
fn input() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(3u64.to_le_bytes());
    out.extend((1.0f32 / 60.0).to_le_bytes());
    (1..=4u64).for_each(|w| out.extend(w.to_le_bytes()));
    out.extend((ROWS as u32).to_le_bytes());
    (1..=ROWS as u64).for_each(|id| out.extend(id.to_le_bytes()));
    (0..ROWS).for_each(|_| out.extend(6.0f32.to_le_bytes()));
    (0..ROWS).for_each(|_| out.extend(0.0f64.to_le_bytes()));
    (0..ROWS).for_each(|_| out.extend(0u64.to_le_bytes()));
    out
}

#[derive(Clone, Copy, PartialEq)]
enum Stop {
    Never,
    Fuel,
    Epoch,
}

/// Microseconds of one call, sorted.
fn measure(wasm: &[u8], stop: Stop, pooled: bool, input: &[u8]) -> wasmtime::Result<Vec<f64>> {
    let mut config = Config::new();
    config.cranelift_nan_canonicalization(true);
    config.consume_fuel(stop == Stop::Fuel);
    config.epoch_interruption(stop == Stop::Epoch);
    if pooled {
        let mut pool = PoolingAllocationConfig::new();
        pool.max_memory_size(64 << 20).total_memories(64).total_core_instances(64);
        config.allocation_strategy(InstanceAllocationStrategy::Pooling(pool));
    }
    let engine = Engine::new(&config)?;
    let pre = Linker::new(&engine).instantiate_pre(&Module::new(&engine, wasm)?)?;
    let mut times = Vec::with_capacity(CALLS);
    for _ in 0..CALLS {
        let start = Instant::now();
        let mut store = Store::new(&engine, ());
        match stop {
            Stop::Fuel => store.set_fuel(1_000_000_000)?,
            Stop::Epoch => store.set_epoch_deadline(1_000_000),
            Stop::Never => {}
        }
        let instance = pre.instantiate(&mut store)?;
        let memory = instance.get_memory(&mut store, "memory").expect("exported");
        let buffer = instance.get_typed_func::<u32, u32>(&mut store, "vk_buffer")?;
        let at = buffer.call(&mut store, input.len() as u32)?;
        memory.write(&mut store, at as usize, input)?;
        let run = instance.get_typed_func::<(u32, u32), u64>(&mut store, "vk_run")?;
        let pair = run.call(&mut store, (0, input.len() as u32))?;
        let (at, length) = ((pair >> 32) as usize, (pair & 0xffff_ffff) as usize);
        let out = memory.data(&store)[at..at + length].to_vec();
        std::hint::black_box(out);
        drop(store);
        times.push(start.elapsed().as_secs_f64() * 1e6);
    }
    times.sort_by(f64::total_cmp);
    Ok(times)
}

fn main() -> wasmtime::Result<()> {
    let path = std::env::args().nth(1).expect("the path of the test game");
    let wasm = std::fs::read(path)?;
    let input = input();
    println!("one call over {ROWS} entities, {} KiB in; typical and slowest 1% of {CALLS}, in µs", input.len() >> 10);
    for pooled in [false, true] {
        for (name, stop) in [("no limit", Stop::Never), ("fuel", Stop::Fuel), ("epoch", Stop::Epoch)] {
            let times = measure(&wasm, stop, pooled, &input)?;
            let pool = if pooled { "pooled" } else { "fresh" };
            println!("{pool:7} {name:9} {:8.1} {:8.1}", times[CALLS / 2], times[CALLS * 99 / 100]);
        }
    }
    Ok(())
}

//! The recorded run in `tests/replays/` must still come out, on 1, 8 and 16 threads. A change
//! that alters results on purpose records it again:
//!
//! `cargo run --release --example workload -- --ticks 10000 --record tests/replays/workload.replay`

#[path = "../examples/workload/sim.rs"]
mod sim;

use std::sync::Arc;
use valkyrie_core::ThreadPool;
use valkyrie_ecs::Recording;

/// The start of the 10,000 ticks; the rest is run by the command above with `--check`.
const TICKS: usize = 40;

#[test]
fn the_recorded_run_comes_out_the_same() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../tests/replays/workload.replay");
    let recorded = Recording::parse(&std::fs::read_to_string(path).expect("the recording")).unwrap();
    assert_eq!(recorded.header["entities"], sim::ENTITIES.to_string());
    assert_eq!(recorded.hashes.len(), 10_000);
    for threads in [1, 8, 16] {
        let mut world = sim::world(sim::ENTITIES);
        world.use_pool(Arc::new(ThreadPool::new(threads).unwrap()));
        let mut schedule = sim::schedule();
        let hashes: Vec<u64> = (0..TICKS)
            .map(|_| {
                schedule.run(&mut world).unwrap();
                world.state_hash()
            })
            .collect();
        assert_eq!(recorded.first_difference(&hashes), None, "on {threads} threads");
        assert_eq!(world.len(), sim::ENTITIES);
    }
}

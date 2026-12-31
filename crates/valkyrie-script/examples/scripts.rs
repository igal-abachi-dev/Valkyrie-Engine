//! What game systems cost in the engine: one simple one over 10,000 entities, and ones with
//! nothing to do, which show what a call costs whatever it does.
//!
//! Run on an idle computer:
//! `cargo run --release -p valkyrie-script --example scripts -- path/to/script_test_game.wasm`

use std::collections::BTreeMap;
use std::sync::Arc;
use valkyrie_core::StableId;
use valkyrie_engine::{Empty, Engine, Settings};
use valkyrie_script::{Budget, Module, ScriptGame};

const ROWS: u64 = 10_000;
const TICKS: usize = 600;

fn main() -> valkyrie_core::Result<()> {
    let path = std::env::args().nth(1).expect("the path of the test game");
    let bytes = std::fs::read(&path).expect("it can be read");
    let module = Arc::new(Module::load(&bytes, Budget::default())?);
    let settings = Settings { threads: 8, ..Settings::default() };
    let mut engine = Engine::start(settings, Arc::new(ScriptGame::new(Arc::new(Empty), module)))?;
    let world = engine.world_mut();
    for id in 1..=ROWS {
        let mut data = Default::default();
        world.set_data(&mut data, "Lift", None)?;
        world.set_data(&mut data, "Height", None)?;
        world.spawn_data(StableId::new(id), &data)?;
    }

    let mut taken: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    for _ in 0..TICKS {
        engine.tick()?;
        for (name, time) in engine.schedule().timings() {
            taken.entry(name.to_string()).or_default().push(time.as_secs_f64() * 1e3);
        }
    }
    println!("{ROWS} entities, {TICKS} ticks; typical and slowest 1%, ms");
    for (name, mut times) in taken {
        times.sort_by(f64::total_cmp);
        if ["rise", "spin", "drive"].contains(&name.as_str()) {
            println!("{name:6} {:6.3} {:6.3}", times[TICKS / 2], times[TICKS * 99 / 100]);
        }
    }
    println!("`rise` has all the entities; `drive` and `spin` have none.");
    Ok(())
}

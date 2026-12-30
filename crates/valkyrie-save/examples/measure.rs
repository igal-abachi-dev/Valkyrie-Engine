//! Times a world-sized save, then kills a saving process many times and checks the file.
//! `cargo run --release --example measure -- <folder>`
//!
//! With `--bench` it only takes the times, in the form `cargo xtask bench` reads.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};
use valkyrie_save::{SaveError, Source, Store};

#[derive(Serialize, Deserialize)]
struct Thing {
    id: u32,
    position: [f32; 3],
    rotation: [f32; 4],
    velocity: [f32; 3],
    health: u16,
    flags: u32,
}

#[derive(Serialize, Deserialize)]
struct World {
    tick: u64,
    things: Vec<Thing>,
}

fn world(count: u32, tick: u64) -> World {
    let mut seed = 1u32;
    let mut next = move || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 8) as f32 * 1e-4
    };
    let things = (0..count)
        .map(|id| Thing {
            id,
            position: [next(), next(), next()],
            rotation: [0.0, 0.0, 0.0, 1.0],
            velocity: [0.0; 3],
            health: 100,
            flags: id % 5,
        })
        .collect();
    World { tick, things }
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("folder"));
    let bench = std::env::args().any(|a| a == "--bench");
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::shared([7; 32]);
    let path = dir.join("world.sav");

    if std::env::var_os("SAVE_FOREVER").is_some() {
        for tick in 1..=u64::MAX {
            store.save(&path, "world", 1, &world(2_000, tick)).unwrap();
        }
    }

    for count in [10_000, 100_000] {
        let w = world(count, 1);
        let (mut encode, mut write, mut load) = (vec![], vec![], vec![]);
        let mut size = 0;
        for _ in 0..15 {
            let t = Instant::now();
            let bytes = store.encode("world", 1, &w).unwrap();
            encode.push(t.elapsed().as_secs_f64() * 1e3);
            size = bytes.len();
            let t = Instant::now();
            store.write(&path, &bytes).unwrap();
            write.push(t.elapsed().as_secs_f64() * 1e3);
            let t = Instant::now();
            let back: World = store.load(&path, "world").unwrap().decode().unwrap();
            load.push(t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(back.things.len(), count as usize);
        }
        let median = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        if bench {
            let thousands = count / 1000;
            for (name, times) in [("encode", &mut encode), ("write", &mut write), ("load", &mut load)] {
                println!("BENCH {name}_{thousands}k ms {:.4}", median(times));
            }
            println!("BENCH file_{thousands}k kb {}", size / 1024);
            continue;
        }
        println!(
            "things={count} file_kb={} encode_ms={:.2} write_ms={:.2} load_ms={:.2}",
            size / 1024,
            median(&mut encode),
            median(&mut write),
            median(&mut load)
        );
    }

    if bench {
        return;
    }
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(dir.join("world.sav.bak"));
    let (mut kills, mut primary, mut backup, mut none, mut bad, mut newest) = (0, 0, 0, 0, 0, 0u64);
    let mut wait = 7u64;
    while kills < 200 {
        let mut child =
            Command::new(std::env::current_exe().unwrap()).arg(&dir).env("SAVE_FOREVER", "1").spawn().unwrap();
        wait = (wait * 31 + 17) % 53;
        std::thread::sleep(Duration::from_millis(5 + wait));
        let _ = child.kill();
        let _ = child.wait();
        kills += 1;
        match store.load(&path, "world") {
            Ok(found) => {
                let w: World = found.decode().unwrap();
                assert_eq!(w.things.len(), 2_000);
                newest = newest.max(w.tick);
                if found.source == Source::Primary { primary += 1 } else { backup += 1 }
            }
            Err(SaveError::Missing) => none += 1,
            Err(e) => {
                println!("unusable after kill {kills}: {e}");
                bad += 1;
            }
        }
    }
    println!(
        "kills={kills} loaded_file={primary} loaded_backup={backup} nothing_saved_yet={none} unusable={bad} highest_tick={newest}"
    );
}

mod accuracy;
mod dynamics;
mod engines;
mod scene;

use engines::*;
use scene::*;
use std::io::Write;
use std::time::Instant;

fn arg(name: &str, default: &str) -> String {
    let a: Vec<String> = std::env::args().collect();
    a.iter().position(|x| x == name).and_then(|i| a.get(i + 1)).cloned().unwrap_or_else(|| default.into())
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn determinism() {
    let engine = arg("--engine", "rapier");
    let threads: usize = arg("--threads", "16").parse().unwrap();
    let ticks: u64 = arg("--ticks", "36000").parse().unwrap();
    let out = arg("--out", "");
    let descs = arena();
    let mut e = create(&engine, &descs, &Params::default(), threads);
    let mut state = vec![0.0; descs.len() * 13];
    let mut file = (!out.is_empty()).then(|| std::io::BufWriter::new(std::fs::File::create(&out).unwrap()));
    let (mut times, mut hash, mut worst_escaped) = (Vec::new(), 0, 0);
    for tick in 0..ticks {
        drive(e.as_mut(), tick);
        let t = Instant::now();
        e.step();
        times.push(ms(t));
        e.state(&mut state);
        hash = state_hash(&state);
        worst_escaped = worst_escaped.max(escaped(&state));
        if let Some(f) = &mut file {
            f.write_all(&hash.to_le_bytes()).unwrap();
        }
    }
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    times.sort_by(f64::total_cmp);
    println!(
        "{engine} threads={threads} ticks={ticks} mean_ms={mean:.3} p99_ms={:.3} escaped={worst_escaped} errors={} final={hash:016x}",
        times[(times.len() - 1) * 99 / 100],
        e.errors()
    );
}

/// Rewind a running world to the middle of a run and play it again, PhysX beside Jolt.
#[cfg(physx)]
fn rollback() {
    let descs = arena();
    let p = Params::default();
    let (warmup, ticks) = (600u64, 300u64);
    let advance = |e: &mut dyn Engine| {
        let mut state = vec![0.0; descs.len() * 13];
        let hashes: Vec<u64> = (warmup..warmup + ticks)
            .map(|tick| {
                drive(e, tick);
                e.step();
                e.state(&mut state);
                state_hash(&state)
            })
            .collect();
        (hashes, state)
    };
    let warm = |e: &mut dyn Engine| {
        for tick in 0..warmup {
            drive(e, tick);
            e.step();
        }
    };
    let report = |engine: &str, what: &str, a: &(Vec<u64>, Vec<f32>), b: &(Vec<u64>, Vec<f32>)| {
        let first = a.0.iter().zip(&b.0).position(|(x, y)| x != y);
        let worst = a.1.chunks_exact(13).zip(b.1.chunks_exact(13))
            .map(|(x, y)| (0..3).map(|k| (x[k] - y[k]).powi(2)).sum::<f32>().sqrt())
            .fold(0.0f32, f32::max);
        match first {
            None => println!("{engine:6} {what:44} exact"),
            Some(t) => println!("{engine:6} {what:44} differs from tick {t}, worst body {worst:.3} m after {ticks} ticks"),
        }
    };
    for engine in ["jolt", "physx"] {
        let make = || (engine == "jolt").then(|| Jolt::new(&descs, &p, 8));
        let make_x = || (engine == "physx").then(|| PhysX::new(&descs, &p, 8));
        let (mut jolt, mut physx) = (make(), make_x());
        let e: &mut dyn Engine = match engine { "jolt" => jolt.as_mut().unwrap(), _ => physx.as_mut().unwrap() };
        warm(e);
        let saved = e.snapshot();
        let original = advance(e);
        let again = if engine == "jolt" {
            let j = jolt.as_mut().unwrap();
            j.restore(&saved);
            advance(j)
        } else {
            let x = physx.as_mut().unwrap();
            x.restore(&saved);
            advance(x)
        };
        report(engine, "rewound in place, against the first run", &original, &again);
        // Two new worlds given the same saved data: do they at least agree with each other?
        let fresh = || {
            if engine == "jolt" {
                let mut j = make().unwrap();
                j.restore(&saved);
                advance(&mut j)
            } else {
                let mut x = make_x().unwrap();
                x.restore(&saved);
                advance(&mut x)
            }
        };
        let (a, b) = (fresh(), fresh());
        report(engine, "new world, against the first run", &original, &a);
        report(engine, "two new worlds, against each other", &a, &b);
    }
}

/// Spike 3: snapshot a running world, replay it in parallel branches.
fn snapshot() {
    let engine = arg("--engine", "rapier");
    let warmup: u64 = arg("--warmup", "600").parse().unwrap();
    let ticks: u64 = arg("--ticks", "300").parse().unwrap();
    let branches: usize = arg("--branches", "20").parse().unwrap();
    let descs = arena();
    let p = Params::default();

    let advance = |e: &mut dyn Engine, from: u64, n: u64| {
        let mut state = vec![0.0; descs.len() * 13];
        (from..from + n)
            .map(|tick| {
                drive(e, tick);
                e.step();
                e.state(&mut state);
                state_hash(&state)
            })
            .collect::<Vec<u64>>()
    };

    // Concrete types are needed to restore, so build each engine by name.
    let mut rapier = (engine == "rapier").then(|| Rapier::new(&descs, &p, 16));
    let mut jolt = (engine == "jolt").then(|| Jolt::new(&descs, &p, 16));
    let mut box3d = (engine == "box3d").then(|| Box3d::new(&descs, &p, 16));
    let original: &mut dyn Engine = match engine.as_str() {
        "rapier" => rapier.as_mut().unwrap(),
        "jolt" => jolt.as_mut().unwrap(),
        _ => box3d.as_mut().unwrap(),
    };
    advance(original, 0, warmup);
    let t = Instant::now();
    let data = original.snapshot();
    let save_ms = ms(t);
    let reference = advance(original, warmup, ticks);

    // Jolt restores into an existing world, so those shells are built up front.
    let t = Instant::now();
    let mut shells: Vec<Jolt> = if engine == "jolt" {
        (0..branches).map(|_| Jolt::new(&descs, &p, 1)).collect()
    } else {
        Vec::new()
    };
    let shell_ms = ms(t) / branches as f64;

    let mut restore_ms = Vec::new();
    let mut worlds: Vec<Box<dyn Engine>> = Vec::new();
    for _ in 0..branches {
        let t = Instant::now();
        let world: Box<dyn Engine> = match engine.as_str() {
            "rapier" => Box::new(Rapier::restore(&data, &rapier.as_ref().unwrap().handles(), 1)),
            "jolt" => {
                let mut j = shells.pop().unwrap();
                j.restore(&data);
                Box::new(j)
            }
            _ => Box::new(Box3d::restore(&data, box3d.as_ref().unwrap(), 1)),
        };
        restore_ms.push(ms(t));
        worlds.push(world);
    }

    let t = Instant::now();
    let results: Vec<Option<usize>> = std::thread::scope(|s| {
        let handles: Vec<_> = worlds
            .iter_mut()
            .map(|w| {
                let (advance, reference) = (&advance, &reference);
                s.spawn(move || {
                    let h = advance(w.as_mut(), warmup, ticks);
                    h.iter().zip(reference).position(|(a, b)| a != b)
                })
            })
            .collect();
        handles.into_iter().map(|h| h.join().unwrap()).collect()
    });
    let replay_s = ms(t) / 1000.0;

    restore_ms.sort_by(f64::total_cmp);
    let diverged: Vec<_> = results.iter().flatten().collect();
    println!(
        "{engine} snapshot_kb={} save_ms={save_ms:.2} restore_median_ms={:.2} restore_worst_ms={:.2} shell_create_ms={shell_ms:.2} \
         branches={branches} exact={}/{branches} first_divergence={:?} replay_wall_s={replay_s:.2}",
        data.len() / 1024,
        restore_ms[restore_ms.len() / 2],
        restore_ms[restore_ms.len() - 1],
        branches - diverged.len(),
        diverged.iter().min(),
    );
}

fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("run") => determinism(),
        Some("snapshot") => snapshot(),
        #[cfg(physx)]
        Some("rollback") => rollback(),
        Some("dynamics") => dynamics::run(&arg("--engine", "jolt"), arg("--threads", "16").parse().unwrap()),
        Some("accuracy") => ["jolt", "box3d", "rapier", "physx"].iter().filter(|e| **e != "physx" || cfg!(physx)).for_each(|e| accuracy::run(e)),
        _ => eprintln!("usage: physics run|snapshot|accuracy"),
    }
}

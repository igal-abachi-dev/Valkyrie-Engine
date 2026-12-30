mod ecs;

use common::*;
use ecs::{Entity, World};
use rayon::prelude::*;
use std::time::Instant;

#[derive(Clone, Copy)]
struct Id(u64);
#[derive(Clone, Copy)]
struct Pos([f32; 3]);
#[derive(Clone, Copy)]
struct Vel([f32; 3]);
#[derive(Clone, Copy)]
struct Health(f32);
#[derive(Clone, Copy)]
struct Life(u32);
#[derive(Clone, Copy)]
struct Burning;

const CHUNK: usize = 1024;

fn spawn(w: &mut World, mask: u64, id: u64) {
    let (p, v, h, l) = spawn_values(id);
    let (_, a, row) = w.spawn(mask);
    w.write(a, row, Id(id));
    w.write(a, row, Pos(p));
    w.write(a, row, Vel(v));
    w.write(a, row, Health(h));
    w.write(a, row, Life(l));
}

fn main() {
    let a = args();
    let pool = rayon::ThreadPoolBuilder::new().num_threads(a.threads).build().unwrap();
    let mut w = World::default();
    let core = 1u64 << w.register::<Id>()
        | 1 << w.register::<Pos>()
        | 1 << w.register::<Vel>()
        | 1 << w.register::<Health>()
        | 1 << w.register::<Life>();
    let burning = 1u64 << w.register::<Burning>();
    for id in 0..TARGET as u64 {
        spawn(&mut w, core, id);
    }

    let mut next_id = TARGET as u64;
    let mut grid = Grid::default();
    let mut points = Vec::new();
    let mut ms = Vec::new();

    pool.install(|| {
        for tick in 0..a.ticks {
            let t = Instant::now();
            let archetypes: Vec<usize> = w.matching(core).collect();

            for &x in &archetypes {
                let (ids, pos, vel) = (w.slice::<Id>(x).get(), w.slice::<Pos>(x).get(), w.slice::<Vel>(x).get());
                (ids.par_chunks(CHUNK), pos.par_chunks(CHUNK), vel.par_chunks_mut(CHUNK))
                    .into_par_iter()
                    .for_each(|(ids, pos, vel)| {
                        for i in 0..ids.len() {
                            steer(ids[i].0, tick, pos[i].0, &mut vel[i].0);
                        }
                    });
            }

            points.clear();
            for &x in &archetypes {
                points.extend(w.slice::<Pos>(x).get().iter().map(|p| p.0));
            }
            grid.build(&points);

            for &x in &archetypes {
                let (pos, vel) = (w.slice::<Pos>(x).get(), w.slice::<Vel>(x).get());
                pos.par_chunks_mut(CHUNK).zip(vel.par_chunks_mut(CHUNK)).for_each(|(pos, vel)| {
                    for (p, v) in pos.iter().zip(vel.iter_mut()) {
                        grid.separate(p.0, &mut v.0);
                    }
                });
                pos.par_chunks_mut(CHUNK).zip(vel.par_chunks_mut(CHUNK)).for_each(|(pos, vel)| {
                    for (p, v) in pos.iter_mut().zip(vel.iter_mut()) {
                        integrate(&mut p.0, &mut v.0);
                    }
                });
                if w.mask(x) & burning != 0 {
                    w.slice::<Health>(x).get().par_iter_mut().with_min_len(CHUNK).for_each(|h| h.0 -= 1.0);
                }
            }

            // Structural changes are collected per chunk and concatenated in chunk
            // order, so the result does not depend on thread count.
            let mut dead: Vec<Entity> = Vec::new();
            let mut flip: Vec<(Entity, bool)> = Vec::new();
            for &x in &archetypes {
                let is_burning = w.mask(x) & burning != 0;
                let (ids, hp, life) = (w.slice::<Id>(x).get(), w.slice::<Health>(x).get(), w.slice::<Life>(x).get());
                let ents = w.entities(x);
                let parts: Vec<(Vec<Entity>, Vec<(Entity, bool)>)> = life
                    .par_chunks_mut(CHUNK)
                    .enumerate()
                    .map(|(n, life)| {
                        let (mut d, mut f) = (Vec::new(), Vec::new());
                        for (k, l) in life.iter_mut().enumerate() {
                            let i = n * CHUNK + k;
                            l.0 = l.0.saturating_sub(1);
                            if l.0 == 0 || hp[i].0 <= 0.0 {
                                d.push(ents[i]);
                            } else if toggles_burning(ids[i].0, tick) {
                                f.push((ents[i], is_burning));
                            }
                        }
                        (d, f)
                    })
                    .collect();
                for (d, f) in parts {
                    dead.extend(d);
                    flip.extend(f);
                }
            }
            let missing = dead.len();
            for e in dead {
                w.despawn(e);
            }
            for (e, on) in flip {
                if on {
                    w.retag(e, 0, burning);
                } else {
                    w.retag(e, burning, 0);
                }
            }
            for id in next_id..next_id + missing as u64 {
                spawn(&mut w, core, id);
            }
            next_id += missing as u64;
            ms.push(t.elapsed().as_secs_f64() * 1000.0);
        }
    });

    let (mut hash, mut alive) = (0u64, 0);
    for x in w.matching(core) {
        let ids = w.slice::<Id>(x).get();
        let pos = w.slice::<Pos>(x).get();
        let vel = w.slice::<Vel>(x).get();
        let hp = w.slice::<Health>(x).get();
        let life = w.slice::<Life>(x).get();
        let b = w.mask(x) & burning != 0;
        for i in 0..ids.len() {
            hash = hash.wrapping_add(entity_hash(ids[i].0, pos[i].0, vel[i].0, hp[i].0, life[i].0, b));
            alive += 1;
        }
    }
    report("own-core", &a, ms, alive, hash);
}

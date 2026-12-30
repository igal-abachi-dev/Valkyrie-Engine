// Systems used by both Bevy variants. `ecs` is bound by the including crate.
use crate::{ecs, ecs_tasks};
use common::*;
use ecs::prelude::*;
use std::sync::Mutex;
use std::time::Instant;

#[derive(Component, Clone, Copy)]
struct Id(u64);
#[derive(Component, Clone, Copy)]
struct Pos([f32; 3]);
#[derive(Component, Clone, Copy)]
struct Vel([f32; 3]);
#[derive(Component, Clone, Copy)]
struct Health(f32);
#[derive(Component, Clone, Copy)]
struct Life(u32);
#[derive(Component)]
struct Burning;

#[derive(Resource)]
struct Sim {
    tick: u64,
    next_id: u64,
    ordered: bool,
}
#[derive(Resource, Default)]
struct Spatial(Grid, Vec<[f32; 3]>);
#[derive(Resource, Default)]
struct Pending {
    dead: Mutex<Vec<(u64, Entity)>>,
    flip: Mutex<Vec<(u64, Entity, bool)>>,
}

fn bundle(id: u64) -> (Id, Pos, Vel, Health, Life) {
    let (p, v, h, l) = spawn_values(id);
    (Id(id), Pos(p), Vel(v), Health(h), Life(l))
}

fn steering(sim: Res<Sim>, mut q: Query<(&Id, &Pos, &mut Vel)>) {
    let tick = sim.tick;
    q.par_iter_mut().for_each(|(id, p, mut v)| steer(id.0, tick, p.0, &mut v.0));
}

fn build_grid(mut s: ResMut<Spatial>, q: Query<&Pos>) {
    let Spatial(grid, points) = &mut *s;
    points.clear();
    points.extend(q.iter().map(|p| p.0));
    grid.build(points);
}

fn separation(s: Res<Spatial>, mut q: Query<(&Pos, &mut Vel)>) {
    q.par_iter_mut().for_each(|(p, mut v)| s.0.separate(p.0, &mut v.0));
}

fn movement(mut q: Query<(&mut Pos, &mut Vel)>) {
    q.par_iter_mut().for_each(|(mut p, mut v)| integrate(&mut p.0, &mut v.0));
}

fn burn(mut q: Query<&mut Health, With<Burning>>) {
    q.par_iter_mut().for_each(|mut h| h.0 -= 1.0);
}

// The "natural" Bevy way: structural changes are recorded from worker threads.
fn expire_natural(cmds: ParallelCommands, mut q: Query<(Entity, &Health, &mut Life)>) {
    q.par_iter_mut().for_each(|(e, h, mut l)| {
        l.0 = l.0.saturating_sub(1);
        if l.0 == 0 || h.0 <= 0.0 {
            cmds.command_scope(|mut c| c.entity(e).despawn());
        }
    });
}

fn status_natural(sim: Res<Sim>, cmds: ParallelCommands, q: Query<(Entity, &Id, &Health, &Life, Has<Burning>)>) {
    let tick = sim.tick;
    q.par_iter().for_each(|(e, id, h, l, burning)| {
        if l.0 > 0 && h.0 > 0.0 && toggles_burning(id.0, tick) {
            cmds.command_scope(|mut c| {
                if burning {
                    c.entity(e).remove::<Burning>();
                } else {
                    c.entity(e).insert(Burning);
                }
            });
        }
    });
}

// The deterministic way: gather, sort by persistent id, then apply.
fn expire_ordered(pending: Res<Pending>, mut q: Query<(Entity, &Id, &Health, &mut Life)>) {
    q.par_iter_mut().for_each(|(e, id, h, mut l)| {
        l.0 = l.0.saturating_sub(1);
        if l.0 == 0 || h.0 <= 0.0 {
            pending.dead.lock().unwrap().push((id.0, e));
        }
    });
}

fn status_ordered(sim: Res<Sim>, pending: Res<Pending>, q: Query<(Entity, &Id, &Health, &Life, Has<Burning>)>) {
    let tick = sim.tick;
    q.par_iter().for_each(|(e, id, h, l, burning)| {
        if l.0 > 0 && h.0 > 0.0 && toggles_burning(id.0, tick) {
            pending.flip.lock().unwrap().push((id.0, e, burning));
        }
    });
}

fn apply_ordered(mut pending: ResMut<Pending>, mut c: Commands) {
    let dead = pending.dead.get_mut().unwrap();
    dead.sort_unstable_by_key(|d| d.0);
    for (_, e) in dead.drain(..) {
        c.entity(e).despawn();
    }
    let flip = pending.flip.get_mut().unwrap();
    flip.sort_unstable_by_key(|f| f.0);
    for (_, e, burning) in flip.drain(..) {
        if burning {
            c.entity(e).remove::<Burning>();
        } else {
            c.entity(e).insert(Burning);
        }
    }
}

fn respawn(mut sim: ResMut<Sim>, alive: Query<(), With<Id>>, mut c: Commands) {
    let missing = TARGET - alive.count();
    let first = sim.next_id;
    sim.next_id += missing as u64;
    c.spawn_batch((first..sim.next_id).map(bundle).collect::<Vec<_>>());
    sim.tick += 1;
}

pub fn run(name: &str) {
    let a = args();
    ecs_tasks::ComputeTaskPool::get_or_init(|| {
        ecs_tasks::TaskPoolBuilder::new().num_threads(a.threads).build()
    });
    let mut world = World::new();
    world.insert_resource(Sim { tick: 0, next_id: TARGET as u64, ordered: a.ordered });
    world.init_resource::<Spatial>();
    world.init_resource::<Pending>();
    world.spawn_batch((0..TARGET as u64).map(bundle).collect::<Vec<_>>());

    let mut schedule = Schedule::default();
    schedule.add_systems((steering, build_grid, separation, movement, burn).chain());
    if world.resource::<Sim>().ordered {
        schedule.add_systems((expire_ordered, status_ordered, apply_ordered, respawn).chain().after(burn));
    } else {
        schedule.add_systems((expire_natural, status_natural, respawn).chain().after(burn));
    }

    let mut ms = Vec::new();
    for _ in 0..a.ticks {
        let t = Instant::now();
        schedule.run(&mut world);
        ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }

    let mut q = world.query::<(&Id, &Pos, &Vel, &Health, &Life, Has<Burning>)>();
    let (mut hash, mut alive) = (0u64, 0);
    for (id, p, v, h, l, b) in q.iter(&world) {
        hash = hash.wrapping_add(entity_hash(id.0, p.0, v.0, h.0, l.0, b));
        alive += 1;
    }
    report(name, &a, ms, alive, hash);
}

//! The workload of spike 1 on the engine: things that steer, push each other apart, burn,
//! die and are replaced. About 1,350 die and 1,000 catch or lose fire every tick.

use valkyrie_core::{Hasher64, StableId, mix64};
use valkyrie_ecs::{Commands, Component, Entity, Query, Res, ResMut, Resource, Schedule, Time, With, World};

/// Entities alive at any time.
pub const ENTITIES: usize = 100_000;
/// The seed of the World.
pub const SEED: u64 = 1;
const DT: f32 = 1.0 / 60.0;
const SIZE: f32 = 200.0;
const CELL: f32 = 2.0;
const GRID: usize = (SIZE / CELL) as usize * 2;
/// Parts of a metre per second in the neighbour sums.
const FIXED: f32 = 1_048_576.0;

/// Where it is.
#[derive(Component, Clone, Copy, Default)]
pub struct Position {
    /// Metres from the centre.
    #[field(units = "m")]
    pub at: [f32; 3],
}

/// How fast it goes.
#[derive(Component, Clone, Copy, Default)]
pub struct Velocity {
    /// Metres per second.
    #[field(units = "m/s")]
    pub by: [f32; 3],
}

/// How hurt it is.
#[derive(Component, Clone, Copy, Default)]
pub struct Health {
    /// Points left.
    #[field(units = "points")]
    pub points: f32,
}

/// How long it has.
#[derive(Component, Clone, Copy, Default)]
pub struct Life {
    /// Ticks left.
    #[field(units = "ticks")]
    pub left: u32,
}

/// It is on fire.
#[derive(Component, Clone, Copy, Default)]
pub struct Burning;

/// Counts what was ever made; each new thing's values come from its number.
#[derive(Clone, Default)]
struct Made(u64);

impl Resource for Made {
    const NAME: &'static str = "Made";
    fn hash(&self, hasher: &mut Hasher64) {
        hasher.write_u64(self.0);
    }
}

/// Who is near whom. Built anew every tick, so it is not part of the state hash.
#[derive(Clone, Default)]
struct Grid {
    start: Vec<u32>,
    items: Vec<[f32; 3]>,
}

impl Resource for Grid {
    const NAME: &'static str = "Grid";
    fn hash(&self, _: &mut Hasher64) {}
}

fn unit(bits: u64) -> f32 {
    (bits & 0xffff) as f32 / 32768.0 - 1.0
}

fn newborn(number: u64) -> (Position, Velocity, Health, Life) {
    let a = mix64(number + 1);
    let b = mix64(a);
    (
        Position { at: [unit(a) * SIZE * 0.5, unit(a >> 16) * 4.0, unit(a >> 32) * SIZE * 0.5] },
        Velocity { by: [unit(b) * 4.0, 0.0, unit(b >> 16) * 4.0] },
        Health { points: 40.0 + (b >> 32 & 63) as f32 },
        // About 74 ticks on average.
        Life { left: 10 + (b >> 40 & 127) as u32 },
    )
}

fn cell_of(p: [f32; 3]) -> (usize, usize) {
    let f = |v: f32| (((v + SIZE) / CELL) as isize).clamp(0, GRID as isize - 1) as usize;
    (f(p[0]), f(p[2]))
}

fn steer(mut query: Query<(StableId, &Position, &mut Velocity)>, time: Time) {
    let tick = time.tick.0;
    query.par_for_each_page(|(ids, positions, mut velocities)| {
        for ((id, p), v) in ids.iter().zip(positions).zip(velocities.iter_mut()) {
            let r = mix64(id.get() ^ tick.wrapping_mul(0xd1b5_4a32_d192_ed03));
            v.by[0] += unit(r) * 0.2 - p.at[0] * 0.001;
            v.by[2] += unit(r >> 16) * 0.2 - p.at[2] * 0.001;
            let speed = (v.by[0] * v.by[0] + v.by[2] * v.by[2]).sqrt();
            if speed > 8.0 {
                v.by[0] *= 8.0 / speed;
                v.by[2] *= 8.0 / speed;
            }
        }
    });
}

/// Sorted by cell. Within a cell the order is that of the rows, which depends on history, so
/// whatever reads it must not care about the order.
fn build_grid(mut query: Query<&Position>, mut grid: ResMut<Grid>) {
    let grid = &mut *grid;
    let mut points = Vec::with_capacity(query.len());
    query.for_each_page(|positions| points.extend(positions.iter().map(|p| p.at)));
    grid.start.clear();
    grid.start.resize(GRID * GRID + 1, 0);
    let cells: Vec<usize> = points
        .iter()
        .map(|&p| {
            let (x, z) = cell_of(p);
            z * GRID + x
        })
        .collect();
    for &cell in &cells {
        grid.start[cell + 1] += 1;
    }
    for i in 1..grid.start.len() {
        grid.start[i] += grid.start[i - 1];
    }
    grid.items.clear();
    grid.items.resize(points.len(), [0.0; 3]);
    let mut next = grid.start.clone();
    for (&point, &cell) in points.iter().zip(&cells) {
        grid.items[next[cell] as usize] = point;
        next[cell] += 1;
    }
}

fn separate(mut query: Query<(&Position, &mut Velocity)>, grid: Res<Grid>) {
    let grid = &*grid;
    query.par_for_each_page(|(positions, mut velocities)| {
        for (p, v) in positions.iter().zip(velocities.iter_mut()) {
            let (cx, cz) = cell_of(p.at);
            // Summed as whole numbers: floats would add up differently in another order.
            let mut push = [0i64; 2];
            for z in cz.saturating_sub(1)..=(cz + 1).min(GRID - 1) {
                for x in cx.saturating_sub(1)..=(cx + 1).min(GRID - 1) {
                    let cell = z * GRID + x;
                    for q in &grid.items[grid.start[cell] as usize..grid.start[cell + 1] as usize] {
                        let (dx, dz) = (p.at[0] - q[0], p.at[2] - q[2]);
                        let d2 = dx * dx + dz * dz;
                        if d2 > 0.0 && d2 < 1.0 {
                            let w = (1.0 - d2) * 0.5;
                            push[0] += (dx * w * FIXED) as i64;
                            push[1] += (dz * w * FIXED) as i64;
                        }
                    }
                }
            }
            v.by[0] += push[0] as f32 / FIXED;
            v.by[2] += push[1] as f32 / FIXED;
        }
    });
}

fn integrate(mut query: Query<(&mut Position, &mut Velocity)>) {
    query.par_for_each_page(|(mut positions, mut velocities)| {
        for (p, v) in positions.iter_mut().zip(velocities.iter_mut()) {
            for k in 0..3 {
                p.at[k] += v.by[k] * DT;
            }
            for k in [0, 2] {
                if p.at[k].abs() > SIZE * 0.5 {
                    v.by[k] = -v.by[k];
                    p.at[k] = p.at[k].clamp(-SIZE * 0.5, SIZE * 0.5);
                }
            }
        }
    });
}

fn burn(mut query: Query<&mut Health, With<Burning>>) {
    query.par_for_each_page(|mut page| page.iter_mut().for_each(|h| h.points -= 1.0));
}

type Aging<'a> = (Entity, StableId, &'a Health, &'a mut Life, Option<&'a Burning>);

fn age(mut query: Query<Aging>, mut commands: Commands, mut made: ResMut<Made>, time: Time) {
    let tick = time.tick.0;
    // Each page lists its own changes; applying them in page order keeps any thread count alike.
    let pages = query.par_map_pages(|(entities, ids, health, mut lives, burning)| {
        let mut dead = Vec::new();
        let mut toggled = Vec::new();
        for (i, life) in lives.iter_mut().enumerate() {
            life.left = life.left.saturating_sub(1);
            if life.left == 0 || health[i].points <= 0.0 {
                dead.push(entities[i]);
            } else if mix64(ids[i].get().wrapping_mul(31) ^ tick) % 100 == 0 {
                toggled.push(entities[i]);
            }
        }
        (dead, toggled, burning.is_some())
    });
    for (dead, toggled, burning) in pages {
        for entity in toggled {
            if burning {
                commands.remove::<Burning>(entity);
            } else {
                commands.insert(entity, Burning);
            }
        }
        for entity in dead {
            commands.despawn(entity);
            commands.spawn(newborn(made.0));
            made.0 += 1;
        }
    }
}

pub fn world(entities: usize) -> World {
    let mut world = World::new(SEED);
    world.insert_resource(Grid::default());
    for number in 0..entities as u64 {
        world.spawn(newborn(number)).expect("a new entity");
    }
    world.insert_resource(Made(entities as u64));
    world.register::<Burning>().expect("one type of this name");
    world
}

pub fn schedule() -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add("steer", steer);
    schedule.add("grid", build_grid);
    schedule.add("separate", separate).after("steer").after("grid");
    schedule.add("integrate", integrate).after("separate");
    schedule.add("burn", burn);
    schedule.add("age", age).after("burn").after("integrate");
    schedule
}

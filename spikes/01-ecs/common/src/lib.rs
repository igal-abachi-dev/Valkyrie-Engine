//! The workload shared by all three ECS variants: the same maths, the same entity
//! churn, the same hash. Only storage, scheduling and structural changes differ.

pub const TARGET: usize = 100_000;
pub const DT: f32 = 1.0 / 60.0;
pub const WORLD: f32 = 200.0;
const CELL: f32 = 2.0;
const GRID: usize = (WORLD / CELL) as usize * 2;

pub fn mix(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

fn unit(x: u64) -> f32 {
    (x & 0xFFFF) as f32 / 32768.0 - 1.0
}

/// Initial state of the entity with persistent id `id`.
pub fn spawn_values(id: u64) -> ([f32; 3], [f32; 3], f32, u32) {
    let a = mix(id);
    let b = mix(a);
    let pos = [unit(a) * WORLD * 0.5, unit(a >> 16) * 4.0, unit(a >> 32) * WORLD * 0.5];
    let vel = [unit(b) * 4.0, 0.0, unit(b >> 16) * 4.0];
    let health = 40.0 + (b >> 32 & 63) as f32;
    let life = 10 + (b >> 40 & 127) as u32; // mean ~74 ticks: ~1,350 deaths per tick
    (pos, vel, health, life)
}

pub fn steer(id: u64, tick: u64, pos: [f32; 3], vel: &mut [f32; 3]) {
    let r = mix(id ^ tick.wrapping_mul(0xD1B5_4A32_D192_ED03));
    vel[0] += unit(r) * 0.2 - pos[0] * 0.001;
    vel[2] += unit(r >> 16) * 0.2 - pos[2] * 0.001;
    let s = (vel[0] * vel[0] + vel[2] * vel[2]).sqrt();
    if s > 8.0 {
        vel[0] *= 8.0 / s;
        vel[2] *= 8.0 / s;
    }
}

pub fn integrate(pos: &mut [f32; 3], vel: &mut [f32; 3]) {
    for k in 0..3 {
        pos[k] += vel[k] * DT;
    }
    for k in [0, 2] {
        if pos[k].abs() > WORLD * 0.5 {
            vel[k] = -vel[k];
            pos[k] = pos[k].clamp(-WORLD * 0.5, WORLD * 0.5);
        }
    }
}

/// Toggle the Burning tag for about 1% of entities per tick (archetype moves).
pub fn toggles_burning(id: u64, tick: u64) -> bool {
    mix(id.wrapping_mul(31) ^ tick) % 100 == 0
}

/// Uniform grid, counting-sorted. Neighbour order follows insertion order, so
/// any nondeterminism in entity iteration order shows up in the results.
#[derive(Default)]
pub struct Grid {
    start: Vec<u32>,
    items: Vec<[f32; 3]>,
    cells: Vec<u32>,
}

fn cell_of(p: [f32; 3]) -> (usize, usize) {
    let f = |v: f32| (((v + WORLD) / CELL) as isize).clamp(0, GRID as isize - 1) as usize;
    (f(p[0]), f(p[2]))
}

impl Grid {
    pub fn build(&mut self, points: &[[f32; 3]]) {
        self.start.clear();
        self.start.resize(GRID * GRID + 1, 0);
        self.cells.clear();
        for &p in points {
            let (x, z) = cell_of(p);
            let c = (z * GRID + x) as u32;
            self.cells.push(c);
            self.start[c as usize + 1] += 1;
        }
        for i in 1..self.start.len() {
            self.start[i] += self.start[i - 1];
        }
        self.items.clear();
        self.items.resize(points.len(), [0.0; 3]);
        let mut next = self.start.clone();
        for (i, &p) in points.iter().enumerate() {
            let c = self.cells[i] as usize;
            self.items[next[c] as usize] = p;
            next[c] += 1;
        }
    }

    pub fn separate(&self, pos: [f32; 3], vel: &mut [f32; 3]) {
        let (cx, cz) = cell_of(pos);
        let mut found = 0;
        for z in cz.saturating_sub(1)..=(cz + 1).min(GRID - 1) {
            for x in cx.saturating_sub(1)..=(cx + 1).min(GRID - 1) {
                let c = z * GRID + x;
                for q in &self.items[self.start[c] as usize..self.start[c + 1] as usize] {
                    let (dx, dz) = (pos[0] - q[0], pos[2] - q[2]);
                    let d2 = dx * dx + dz * dz;
                    if d2 > 0.0 && d2 < 1.0 {
                        let w = (1.0 - d2) * 0.5;
                        vel[0] += dx * w;
                        vel[2] += dz * w;
                        found += 1;
                        if found == 8 {
                            return;
                        }
                    }
                }
            }
        }
    }
}

/// Order-independent hash of one entity, summed over the world.
pub fn entity_hash(id: u64, pos: [f32; 3], vel: [f32; 3], health: f32, life: u32, burning: bool) -> u64 {
    let mut h = mix(id);
    for v in pos.iter().chain(vel.iter()).chain([health].iter()) {
        h = mix(h ^ v.to_bits() as u64);
    }
    mix(h ^ life as u64 ^ ((burning as u64) << 32))
}

pub struct Args {
    pub threads: usize,
    pub ticks: u64,
    pub ordered: bool,
}

pub fn args() -> Args {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let get = |k: &str, d: u64| {
        a.iter().position(|x| x == k).and_then(|i| a.get(i + 1)).and_then(|v| v.parse().ok()).unwrap_or(d)
    };
    Args {
        threads: get("--threads", 16) as usize,
        ticks: get("--ticks", 1000),
        ordered: a.iter().any(|x| x == "--ordered"),
    }
}

/// Print one machine-readable result line. The first 100 ticks are warm-up.
pub fn report(name: &str, a: &Args, mut ms: Vec<f64>, alive: usize, hash: u64) {
    ms.drain(..100.min(ms.len() / 2));
    ms.sort_by(f64::total_cmp);
    let mean = ms.iter().sum::<f64>() / ms.len() as f64;
    let pct = |p: f64| ms[((ms.len() - 1) as f64 * p) as usize];
    println!(
        "{name} threads={} ordered={} alive={alive} mean_ms={mean:.3} p50_ms={:.3} p99_ms={:.3} max_ms={:.3} hash={hash:016x}",
        a.threads, a.ordered, pct(0.5), pct(0.99), pct(1.0)
    );
}

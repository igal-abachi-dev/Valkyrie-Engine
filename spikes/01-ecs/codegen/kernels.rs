// The hot kernels as standalone symbols, so their IR and assembly can be read.
#[path = "../common/src/lib.rs"]
#[allow(dead_code)]
mod common;
use common::{Grid, entity_hash, integrate, steer};

#[unsafe(no_mangle)]
pub fn k_steer(ids: &[u64], tick: u64, pos: &[[f32; 3]], vel: &mut [[f32; 3]]) {
    for i in 0..ids.len() {
        steer(ids[i], tick, pos[i], &mut vel[i]);
    }
}

#[unsafe(no_mangle)]
pub fn k_integrate(pos: &mut [[f32; 3]], vel: &mut [[f32; 3]]) {
    for (p, v) in pos.iter_mut().zip(vel.iter_mut()) {
        integrate(p, v);
    }
}

#[unsafe(no_mangle)]
pub fn k_separate(grid: &Grid, pos: &[[f32; 3]], vel: &mut [[f32; 3]]) {
    for (p, v) in pos.iter().zip(vel.iter_mut()) {
        grid.separate(*p, v);
    }
}

#[unsafe(no_mangle)]
pub fn k_burn(hp: &mut [f32]) {
    for h in hp {
        *h -= 1.0;
    }
}

#[unsafe(no_mangle)]
pub fn k_hash(id: u64, pos: &[f32; 3], vel: &[f32; 3], health: f32, life: u32) -> u64 {
    entity_hash(id, *pos, *vel, health, life, false)
}

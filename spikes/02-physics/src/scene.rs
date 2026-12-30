//! The stress scene. Only +, -, * and / are used, so both platforms build the
//! exact same bodies.
use crate::engines::{BodyDesc, Engine};

pub const DYNAMIC: usize = 5000;

fn hash(i: u64) -> u64 {
    let x = i.wrapping_add(0x9E37_79B9_7F4A_7C15).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^ (x >> 31)
}

fn fixed(half: [f32; 3], pos: [f32; 3]) -> BodyDesc {
    BodyDesc { half, pos, ..Default::default() }
}

/// 5,000 boxes, balls and capsules in a walled arena with a rotating sweeper
/// that keeps the pile moving. Dynamic bodies come first.
pub fn arena() -> Vec<BodyDesc> {
    let mut out = Vec::new();
    for i in 0..DYNAMIC {
        let (ix, iz, iy) = (i % 25, i / 25 % 25, i / 625);
        let h = hash(i as u64);
        let jitter = |shift: u32| ((h >> shift) % 100) as f32 * 0.002;
        let shape = (i % 3) as i32;
        let half = match shape {
            0 => [0.5, 0.4, 0.6],
            1 => [0.5, 0.0, 0.0],
            _ => [0.35, 0.4, 0.0],
        };
        out.push(BodyDesc {
            shape,
            motion: 2,
            half,
            pos: [ix as f32 * 2.0 - 24.0 + jitter(0), iy as f32 * 1.6 + 2.5, iz as f32 * 2.0 - 24.0 + jitter(8)],
            ..Default::default()
        });
    }
    out.push(fixed([40.0, 1.0, 40.0], [0.0, -1.0, 0.0]));
    out.push(fixed([1.0, 10.0, 40.0], [-31.0, 10.0, 0.0]));
    out.push(fixed([1.0, 10.0, 40.0], [31.0, 10.0, 0.0]));
    out.push(fixed([40.0, 10.0, 1.0], [0.0, 10.0, -31.0]));
    out.push(fixed([40.0, 10.0, 1.0], [0.0, 10.0, 31.0]));
    out.push(BodyDesc {
        motion: 1,
        half: [24.0, 0.8, 0.5],
        pos: [0.0, 0.9, 0.0],
        angvel: [0.0, 0.5, 0.0],
        ..Default::default()
    });
    out
}

/// Scripted input: every 10 s, launch one seventh of the bodies.
pub fn drive(e: &mut dyn Engine, tick: u64) {
    if tick == 0 || tick % 600 != 0 {
        return;
    }
    let group = (tick / 600) as usize % 7;
    for i in (group..DYNAMIC).step_by(7) {
        e.set_velocity(i, [((i % 5) as f32 - 2.0) * 2.0, 12.0, ((i % 3) as f32 - 1.0) * 2.0]);
    }
}

/// FNV-1a over the bit patterns of the whole state.
pub fn state_hash(state: &[f32]) -> u64 {
    state
        .iter()
        .fold(0xCBF2_9CE4_8422_2325, |h, f| (h ^ f.to_bits() as u64).wrapping_mul(0x100_0000_01B3))
}

/// Dynamic bodies that are non-finite or have left the arena.
pub fn escaped(state: &[f32]) -> usize {
    state
        .chunks_exact(13)
        .take(DYNAMIC)
        .filter(|s| !s.iter().all(|v| v.is_finite()) || s[0].abs() > 30.5 || s[2].abs() > 30.5 || s[1] < -0.5)
        .count()
}

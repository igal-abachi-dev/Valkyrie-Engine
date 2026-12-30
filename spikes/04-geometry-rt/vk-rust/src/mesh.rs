//! A bumpy cube-sphere cut into patches of 8x8 quads: one patch is one cluster.

use crate::gpu::{Buffer, Gpu};
use ash::vk;

pub const PATCH: usize = 8;
pub const PATCH_VERTICES: usize = (PATCH + 1) * (PATCH + 1);
pub const PATCH_TRIANGLES: usize = PATCH * PATCH * 2;
pub const LOD_PATCHES: [usize; 4] = [8, 4, 2, 1]; // patches per cube face edge

fn triangle_wave(x: f32) -> f32 {
    let t = x - x.floor();
    (t * 4.0 - 2.0).abs() - 1.0
}

fn surface(face: usize, u: f32, v: f32) -> [f32; 3] {
    let p = match face {
        0 => [1.0, u, v],
        1 => [-1.0, v, u],
        2 => [v, 1.0, u],
        3 => [u, -1.0, v],
        4 => [u, v, 1.0],
        _ => [v, u, -1.0],
    };
    let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    let d = [p[0] / l, p[1] / l, p[2] / l];
    let r = 1.0 + 0.12 * triangle_wave(d[0] * 2.0) * triangle_wave(d[1] * 2.0) * triangle_wave(d[2] * 2.0);
    [d[0] * r, d[1] * r, d[2] * r]
}

/// The index pattern every patch shares.
pub fn patch_indices() -> Vec<u8> {
    let mut out = Vec::new();
    for j in 0..PATCH {
        for i in 0..PATCH {
            let a = (j * (PATCH + 1) + i) as u8;
            let (b, c) = (a + 1, a + PATCH as u8 + 1);
            out.extend_from_slice(&[a, b, c, b, c + 1, c]);
        }
    }
    out
}

pub struct Lod {
    pub clusters: usize,
    pub vertices: Buffer,
    pub indices32: Buffer, // for classic builds
    pub indices8: Buffer,  // for cluster builds
}

impl Lod {
    pub fn triangles(&self) -> usize {
        self.clusters * PATCH_TRIANGLES
    }

    pub unsafe fn upload(g: &Gpu, per_edge: usize) -> Lod {
        let mut vertices: Vec<[f32; 3]> = Vec::new();
        for face in 0..6 {
            for pv in 0..per_edge {
                for pu in 0..per_edge {
                    for j in 0..=PATCH {
                        for i in 0..=PATCH {
                            let at = |p: usize, k: usize| -1.0 + 2.0 * (p * PATCH + k) as f32 / (per_edge * PATCH) as f32;
                            vertices.push(surface(face, at(pu, i), at(pv, j)));
                        }
                    }
                }
            }
        }
        let clusters = 6 * per_edge * per_edge;
        let pattern = patch_indices();
        let indices32: Vec<u32> = (0..clusters)
            .flat_map(|c| pattern.iter().map(move |&i| (c * PATCH_VERTICES) as u32 + i as u32))
            .collect();
        let usage = vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
        unsafe {
            Lod {
                clusters,
                vertices: g.upload(&vertices, usage),
                indices32: g.upload(&indices32, usage),
                indices8: g.upload(&pattern, usage),
            }
        }
    }
}

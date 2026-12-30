//! Spike 4, Vulkan from Rust: per-frame acceleration structure updates for
//! objects that change their geometry, classic BLAS builds against
//! VK_NV_cluster_acceleration_structure.

mod gpu;
mod mesh;

use ash::vk;
use gpu::*;
use mesh::*;
use std::time::Instant;

const GRID: usize = 16;
const INSTANCES: usize = GRID * GRID;
const WIDTH: u32 = 1280;
const HEIGHT: u32 = 720;
const FRAMES: usize = 120;

#[repr(C)]
struct Camera {
    eye: [f32; 4],
    right: [f32; 4],
    up: [f32; 4],
    forward: [f32; 4],
    size: [u32; 4],
}

fn camera() -> Camera {
    let norm = |v: [f32; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        [v[0] / l, v[1] / l, v[2] / l]
    };
    let cross = |a: [f32; 3], b: [f32; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let eye = [0.0f32, 22.0, -38.0];
    let f = norm([-eye[0], -eye[1], -eye[2]]);
    let r = norm(cross(f, [0.0, 1.0, 0.0]));
    let u = cross(r, f);
    let (tx, ty) = (0.7f32, 0.7 * HEIGHT as f32 / WIDTH as f32);
    Camera {
        eye: [eye[0], eye[1], eye[2], 0.0],
        right: [r[0] * tx, r[1] * tx, r[2] * tx, 0.0],
        up: [u[0] * ty, u[1] * ty, u[2] * ty, 0.0],
        forward: [f[0], f[1], f[2], 0.0],
        size: [WIDTH, HEIGHT, 0, 0],
    }
}

fn percentile(v: &mut [f64], p: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * p) as usize]
}

fn main() {
    let shader = std::fs::read(concat!(env!("CARGO_MANIFEST_DIR"), "/../shaders/trace.spv")).expect("trace.spv");
    unsafe {
        let g = Gpu::new();
        println!("device: {}", g.name);
        println!(
            "cluster limits: {} triangles, {} vertices",
            g.cluster_props.max_triangles_per_cluster, g.cluster_props.max_vertices_per_cluster
        );
        let lods: Vec<Lod> = LOD_PATCHES.iter().map(|&p| Lod::upload(&g, p)).collect();

        let tracer = Tracer::new(&g, &shader);
        let mut classic_fast_build = Classic::new(&g, &lods, vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_BUILD);
        let mut classic_fast_trace = Classic::new(&g, &lods, vk::BuildAccelerationStructureFlagsKHR::PREFER_FAST_TRACE);
        let mut cluster = Cluster::new(&g, &lods);

        // Every object starts at LOD 1.
        let all: Vec<usize> = (0..INSTANCES).collect();
        let configs: [(usize, usize); 6] = [(2, 0), (10, 0), (20, 0), (41, 0), (81, 0), (160, 2)];
        let modes: [(&str, &mut dyn Path); 3] = [
            ("classic fast-build", &mut classic_fast_build),
            ("classic fast-trace", &mut classic_fast_trace),
            ("cluster (CLAS)", &mut cluster),
        ];
        println!("mode,objects,lod,mtris_per_frame,blas_p50_ms,blas_p99_ms,tlas_p50_ms,total_p99_ms,cpu_record_p50_ms,trace_ms,hits,tsum,idsum");
        for (name, path) in modes {
            for &(k, lod) in &configs {
                // Initial state, outside the measurement.
                for chunk in all.chunks(32) {
                    g.submit(|cmd| path.build(&g, cmd, chunk, 1));
                }
                let (mut blas, mut tlas, mut total, mut record) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                for frame in 0..FRAMES {
                    // A sliding window of K objects changes geometry each frame.
                    let changed: Vec<usize> = (0..k).map(|i| (frame * k + i) % INSTANCES).collect();
                    let mut cpu = 0.0;
                    let t = g.timed(|cmd, stamp| {
                        let start = Instant::now();
                        stamp(0);
                        path.build(&g, cmd, &changed, lod);
                        g.barrier(cmd);
                        stamp(1);
                        path.tlas().build(&g, cmd);
                        g.barrier(cmd);
                        stamp(2);
                        cpu = start.elapsed().as_secs_f64() * 1000.0;
                    });
                    if frame >= 10 {
                        blas.push(t[1] - t[0]);
                        tlas.push(t[2] - t[1]);
                        total.push(t[2] - t[0]);
                        record.push(cpu);
                    }
                }
                // The same final picture on every path: the first K objects at `lod`.
                for chunk in all.chunks(32) {
                    g.submit(|cmd| path.build(&g, cmd, chunk, 1));
                }
                let first: Vec<usize> = (0..k).map(|i| (i * INSTANCES) / k).collect();
                g.submit(|cmd| path.build(&g, cmd, &first, lod));
                g.submit(|cmd| path.tlas().build(&g, cmd));
                let (trace_ms, hits) = tracer.trace(&g, path.tlas(), &camera());
                println!(
                    "{name},{k},{lod},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{:.3},{},{},{}",
                    (k * lods[lod].triangles()) as f64 / 1e6,
                    percentile(&mut blas, 0.5),
                    percentile(&mut blas, 0.99),
                    percentile(&mut tlas, 0.5),
                    percentile(&mut total, 0.99),
                    percentile(&mut record, 0.5),
                    trace_ms,
                    hits[0],
                    hits[1],
                    hits[2]
                );
            }
        }

        // Streaming cost: brand new geometry has to become CLAS once.
        println!("stream,clusters,ktris,clas_build_p50_ms,clas_build_p99_ms");
        for count in [96usize, 384, 1536] {
            let mut ms = Vec::new();
            for _ in 0..60 {
                let t = g.timed(|cmd, stamp| {
                    stamp(0);
                    cluster.stream(&g, cmd, &lods[0], count);
                    g.barrier(cmd);
                    stamp(1);
                });
                ms.push(t[1] - t[0]);
            }
            println!(
                "stream,{count},{},{:.3},{:.3}",
                count * PATCH_TRIANGLES / 1000,
                percentile(&mut ms, 0.5),
                percentile(&mut ms, 0.99)
            );
        }
        println!(
            "memory_mb: classic_slot={:.2} cluster_slot={:.2} clas_all_lods={:.2}",
            classic_fast_build.slot_bytes as f64 / 1e6,
            cluster.slot_bytes as f64 / 1e6,
            cluster.clas_bytes as f64 / 1e6
        );
    }
}

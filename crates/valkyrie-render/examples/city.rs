//! Draws the two views of spike 8 from a spike's city file and says how long each pass took,
//! and whether leaving out hidden clusters changed the picture. A throwaway reader of a
//! throwaway format: M7's asset cooking replaces it.
//!
//! ```text
//! cargo run --release -p valkyrie-render --example city -- [--debug] [--dump FOLDER] [PACK.BIN|CITY.BIN]
//! ```

#[cfg(windows)]
mod city {
    use std::fs::File;
    use std::io::{Read, Seek, SeekFrom};
    use valkyrie_gpu::{Gpu, Settings};
    use valkyrie_render::{Camera, Executor, Geometry, Graph, Instance, MeshId, Meshes, Visibility};

    const SIZE: [u32; 2] = [2560, 1440];
    /// Metres along a side of a chunk; 16 by 16 of them cover 2048 m.
    const CHUNK: f64 = 128.0;
    const ORIGIN: f64 = -1024.0;

    /// One chunk's two forms: where its vertices lie in the file, how many, and its triangles.
    struct Chunk {
        fine: (u64, u32, u32),
        /// Only `city.bin` has one.
        coarse: (u64, u32, u32),
    }

    struct City {
        file: File,
        chunks: Vec<Chunk>,
        /// Bytes a vertex: 20 with texture coordinates, 12 without.
        stride: usize,
    }

    /// `city.bin` of spike 9, or the larger `pack.bin` that spikes 6 and 8 used.
    fn open(path: &str) -> std::io::Result<City> {
        let mut file = File::open(path)?;
        let mut head = [0; 16];
        file.read_exact(&mut head)?;
        let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().expect("four"));
        let long = |bytes: &[u8], at: usize| u64::from_le_bytes(bytes[at..at + 8].try_into().expect("eight"));
        let (stride, head_bytes, entry_bytes) = match word(&head, 0) {
            0x3159_5443 => (20, 32, 32),
            0x314b_5043 => (12, 16, 40),
            other => panic!("{path}: {other:#x} is neither a city nor a pack"),
        };
        file.seek(SeekFrom::Start(head_bytes))?;
        let chunks = (0..word(&head, 4))
            .map(|_| {
                let mut entry = [0; 40];
                file.read_exact(&mut entry[..entry_bytes])?;
                let e = &entry;
                Ok(if stride == 20 {
                    Chunk {
                        fine: (long(e, 0), word(e, 8), word(e, 12)),
                        coarse: (long(e, 16), word(e, 24), word(e, 28)),
                    }
                } else {
                    Chunk { fine: (long(e, 0), word(e, 16), word(e, 20)), coarse: (0, 0, 0) }
                })
            })
            .collect::<std::io::Result<Vec<_>>>()?;
        Ok(City { file, chunks, stride })
    }

    impl City {
        fn mesh(&mut self, meshes: &mut Meshes, (offset, vertices, triangles): (u64, u32, u32)) -> Option<MeshId> {
            if triangles == 0 {
                return None;
            }
            let mut points = vec![0; vertices as usize * self.stride];
            let mut indices = vec![0; triangles as usize * 12];
            self.file.seek(SeekFrom::Start(offset)).expect("seek");
            self.file.read_exact(&mut points).expect("vertices");
            self.file.read_exact(&mut indices).expect("indices");
            if self.stride == 12 {
                let with_uv = |p: &[u8; 12]| p.iter().copied().chain([0; 8]).collect::<Vec<u8>>();
                points = points.as_chunks::<12>().0.iter().flat_map(with_uv).collect();
            }
            let indices: Vec<u32> = indices.as_chunks::<4>().0.iter().map(|b| u32::from_le_bytes(*b)).collect();
            // Wound both ways, so both sides are drawn, as the spike did.
            Some(meshes.add_bytes(&points, &indices, true).expect("a mesh"))
        }
    }

    fn median(mut values: Vec<f64>) -> f64 {
        values.sort_by(f64::total_cmp);
        values.get(values.len() / 2).copied().unwrap_or(0.0)
    }

    struct Drawn {
        /// Milliseconds: the two drawing passes, the pyramid, the motion.
        times: [f64; 3],
        ids: Vec<u8>,
        depth: Vec<u8>,
        clusters: [u32; 2],
    }

    /// Draws from `from` until the card has settled, then one frame from `camera`, and reads it.
    fn draw(
        gpu: &mut Gpu,
        visibility: &mut Visibility,
        geometry: &Geometry,
        [from, camera]: [&Camera; 2],
        instances: &[Instance],
    ) -> valkyrie_core::Result<Drawn> {
        let mut executor = Executor::new();
        visibility.reset_history();
        let mut times: [Vec<f64>; 3] = Default::default();
        for frame in 0..600 {
            gpu.begin_frame()?;
            let mut graph = Graph::new();
            visibility.draw(gpu, &mut graph, geometry, from, SIZE, instances)?;
            executor.run(gpu, graph)?;
            gpu.end_frame()?;
            if frame >= 300 {
                let mut sums = [0.0; 3];
                for pass in gpu.pass_times() {
                    let at = match pass.name.as_str() {
                        "visibility" | "visibility again" => 0,
                        "motion" => 2,
                        _ => 1,
                    };
                    sums[at] += pass.milliseconds;
                }
                times.iter_mut().zip(sums).for_each(|(list, sum)| list.push(sum));
            }
        }
        gpu.begin_frame()?;
        let mut graph = Graph::new();
        visibility.draw(gpu, &mut graph, geometry, camera, SIZE, instances)?;
        executor.run(gpu, graph)?;
        let pictures = visibility.pictures().expect("drawn");
        let ids = gpu.read_texture(pictures.ids)?;
        let depth = gpu.read_texture(pictures.depth)?;
        let counts = gpu.read_buffer(pictures.counts)?;
        gpu.end_frame()?;
        let counts = gpu.take(counts)?;
        let clusters = [0, 4].map(|at| u32::from_le_bytes(counts[at..at + 4].try_into().expect("four")));
        executor.release(gpu)?;

        Ok(Drawn { times: times.map(median), ids: gpu.take(ids)?, depth: gpu.take(depth)?, clusters })
    }

    /// Pixels whose triangle differs, and of those the ones at a different distance too: where
    /// two surfaces lie in one place, which is seen depends on the order of drawing.
    fn differences(a: &Drawn, b: &Drawn) -> (usize, usize) {
        let depth = |d: &Drawn, i: usize| f32::from_le_bytes(d.depth[4 * i..4 * i + 4].try_into().expect("four"));
        let (mut other, mut farther) = (0, 0);
        for (i, (x, y)) in a.ids.as_chunks::<8>().0.iter().zip(b.ids.as_chunks::<8>().0).enumerate() {
            if x != y {
                other += 1;
                let (p, q) = (depth(a, i), depth(b, i));
                if (p - q).abs() > 1e-4 * p.max(q) {
                    farther += 1;
                }
            }
        }
        (other, farther)
    }

    pub fn run() -> valkyrie_core::Result<()> {
        let mut arguments = std::env::args().skip(1);
        let (mut debug, mut dump, mut path) = (false, None, None);
        while let Some(argument) = arguments.next() {
            match argument.as_str() {
                "--debug" => debug = true,
                "--dump" => dump = arguments.next(),
                _ => path = Some(argument),
            }
        }
        let path = path.unwrap_or_else(|| {
            let data = std::env::var("LOCALAPPDATA").unwrap_or_default();
            format!("{data}/valkyrie-spikes/data/pack.bin")
        });
        let mut city = open(&path).unwrap_or_else(|e| panic!("{path}: {e}; spike 6 or 9 makes it"));

        let mut gpu = Gpu::open(&Settings { debug, ..Settings::default() })?;
        let mut visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
        let views = [
            ("street", [251.5, 2.5, -581.4], [272.3, 3.0, -567.4]),
            ("aerial", [357.2, 130.0, -264.9], [477.2, 0.0, -424.9]),
        ];
        println!(
            "view,radius_m,chunks,triangles_M,draw_ms,pyramid_ms,motion_ms,draw_all_ms,coarse_draw_ms,clusters_all,\
             clusters_drawn,clusters_again,pixels_other,pixels_other_distance,after_jump_other,after_jump_distance,after_jump_again,clusters_coarse"
        );
        for (name, eye, target) in views {
            for radius in [350.0_f64, 700.0] {
                let mut meshes = Meshes::new();
                let mut instances = Vec::new();
                for i in 0..city.chunks.len() {
                    let eye: [f64; 3] = eye;
                    let low = [(i % 16) as f64, (i / 16) as f64].map(|n| ORIGIN + n * CHUNK);
                    let away = [eye[0], eye[2]];
                    let gap = [0, 1].map(|a| away[a] - away[a].clamp(low[a], low[a] + CHUNK));
                    if gap[0] * gap[0] + gap[1] * gap[1] > radius * radius {
                        continue;
                    }
                    let Chunk { fine, coarse } = city.chunks[i];
                    let fine = city.mesh(&mut meshes, fine);
                    let coarse = city.mesh(&mut meshes, coarse);
                    if let Some(fine) = fine {
                        let mut instance = Instance::new(fine, [0.0; 3]);
                        instance.coarse = coarse;
                        instances.push(instance);
                    }
                }
                let geometry = Geometry::upload(&mut gpu, &meshes)?;
                let mut camera = Camera::looking_at(eye, target, 2.0 * 0.75_f32.atan().to_degrees());
                camera.near = 0.1;

                visibility.coarse_below = 0.0;
                visibility.occlusion = false;
                let all = draw(&mut gpu, &mut visibility, &geometry, [&camera; 2], &instances)?;
                visibility.occlusion = true;
                let culled = draw(&mut gpu, &mut visibility, &geometry, [&camera; 2], &instances)?;
                // The eye jumps here from 30 m to the side, looking another way: what the frame before
                // left is from somewhere else.
                let there = [eye[0] + 30.0, eye[1] + 5.0, eye[2] - 20.0];
                let other = Camera { fov_degrees: camera.fov_degrees, ..Camera::looking_at(there, eye, 90.0) };
                let jumped = draw(&mut gpu, &mut visibility, &geometry, [&other, &camera], &instances)?;
                visibility.coarse_below = 400.0;
                let coarse = draw(&mut gpu, &mut visibility, &geometry, [&camera; 2], &instances)?;

                let triangles: usize = instances.iter().map(|i| meshes.triangles_of(i.mesh)).sum();
                let (other, farther) = differences(&culled, &all);
                let after_jump = differences(&jumped, &all);
                println!(
                    "{name},{radius},{},{:.1},{:.2},{:.2},{:.2},{:.2},{:.2},{},{},{},{other},{farther},{},{},{},{}",
                    instances.len(),
                    triangles as f64 / 1e6,
                    culled.times[0],
                    culled.times[1],
                    culled.times[2],
                    all.times[0],
                    coarse.times[0],
                    all.clusters[0],
                    culled.clusters[0],
                    culled.clusters[1],
                    after_jump.0,
                    after_jump.1,
                    jumped.clusters[1],
                    coarse.clusters[0] + coarse.clusters[1],
                );
                if let Some(folder) = &dump {
                    std::fs::write(format!("{folder}/{name}-{radius}.ids"), &culled.ids).expect("write");
                    std::fs::write(format!("{folder}/{name}-{radius}.all"), &all.ids).expect("write");
                }
                gpu.wait_idle()?;
                geometry.destroy(&mut gpu)?;
            }
        }
        let said = gpu.messages();
        assert!(said.is_empty(), "the debug layer said: {said:#?}");
        Ok(())
    }
}

fn main() -> valkyrie_core::Result<()> {
    #[cfg(windows)]
    city::run()?;
    Ok(())
}

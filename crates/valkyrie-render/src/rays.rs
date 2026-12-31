//! What rays are traced through: a structure for each mesh, built once, and one of where those
//! stand, built every frame from the instances that are drawn.

use crate::{Camera, Geometry, Graph, Instance, MeshRange, ResourceId, ShaderStruct, Vertex};
use std::collections::BTreeMap;
use valkyrie_core::{Mat3, Result, Vec3};
use valkyrie_gpu::{Accel, AccelInstance, Buffer, BufferDesc, Category, Gpu, State, Triangles};

/// The bits a ray asks for: everything that shadows the sun and is seen in mirrors has the first;
/// what also shadows lamps has the second. What glows would otherwise block its own lamp.
pub(crate) const MASK_ALL: u8 = 1;
pub(crate) const MASK_LAMP: u8 = 2;

/// Triangles whose structures are built in one frame at most; the rest wait, nearest first.
const BUILD_BUDGET: u32 = 250_000;
/// Behind the eye, a thing whose radius over its distance is below this casts nothing one sees.
const SMALL_BEHIND: f32 = 0.02;
/// Nearer than this, even small things behind the eye are kept: they shadow what is in view.
const NEAR_BEHIND: f32 = 40.0;
/// Rays take a mesh's coarse form this much sooner than the camera does.
const COARSER: f32 = 4.0;

/// What the last frame did.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub(crate) struct RayReport {
    /// Instances rays can hit.
    pub placed: usize,
    /// Meshes whose structure was built.
    pub built: usize,
    /// Meshes still waiting for theirs.
    pub waiting: usize,
}

/// What passes read to trace rays.
#[derive(Clone, Copy)]
pub(crate) struct Traced {
    /// The structure of the whole scene.
    pub scene: ResourceId,
    pub accel: Accel,
    /// For each instance, where the triangles rays hit begin in the list of indices.
    pub first: ResourceId,
}

struct Placement {
    number: u32,
    mesh: usize,
    /// The other form of the same thing, used while `mesh` is waiting.
    fallback: Option<usize>,
    rows: [[f32; 4]; 3],
    mask: u8,
}

pub(crate) struct Rays {
    shapes: Vec<Option<Accel>>,
    scene: Option<(Accel, usize)>,
    first: Option<(Buffer, usize)>,
    pub report: RayReport,
}

impl Rays {
    pub fn new() -> Rays {
        Rays { shapes: Vec::new(), scene: None, first: None, report: RayReport::default() }
    }

    /// Adds the pass that brings the structures up to date with `instances`, seen from `camera`.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        gpu: &mut Gpu,
        graph: &mut Graph<'_>,
        geometry: &Geometry,
        camera: &Camera,
        size: [u32; 2],
        coarse_below: f32,
        instances: &[Instance],
    ) -> Result<Traced> {
        let (ranges, vertices, vertex_count, indices) = geometry.traced();
        self.shapes.resize(ranges.len(), None);
        let (right, up, forward) = camera.basis(size[0], size[1]);
        let _ = up;
        let tan_x = right.length();

        let mut placements = Vec::with_capacity(instances.len());
        // For each mesh that has no structure yet, how near its nearest instance is.
        let mut wanted: BTreeMap<usize, f32> = BTreeMap::new();
        for (number, instance) in instances.iter().enumerate() {
            // Drawn lines are only to be looked at.
            if instance.material.unlit && instance.material.glow == [0.0; 3] {
                continue;
            }
            let turned = Mat3::from_quat(instance.rotation);
            let at = [0, 1, 2].map(|i| (instance.position[i] - camera.position[i]) as f32);
            let rows: [[f32; 4]; 3] = [0, 1, 2].map(|i| {
                let row = turned.row(i) * instance.scale;
                [row.x, row.y, row.z, at[i]]
            });
            let scale = instance.scale.abs();
            let largest = scale.x.max(scale.y).max(scale.z);
            let sphere = |mesh: &MeshRange| {
                let local = Vec3::from_array(mesh.centre);
                let centre = Vec3::from_array(rows.map(|r| Vec3::new(r[0], r[1], r[2]).dot(local) + r[3]));
                (centre, mesh.radius * largest)
            };
            let (mut mesh, mut fallback) = (instance.mesh.0 as usize, instance.coarse.map(|c| c.0 as usize));
            let Some(range) = ranges.get(mesh) else { continue };
            let (centre, radius) = sphere(range);
            let away = centre.length();
            if centre.dot(forward) + radius < 0.0 && away > NEAR_BEHIND && radius < SMALL_BEHIND * away {
                continue;
            }
            if let Some(coarse) = fallback {
                let pixels = radius / (away - radius).max(camera.near) / tan_x * size[0] as f32 * 0.5;
                if pixels < coarse_below * COARSER && coarse < ranges.len() {
                    (mesh, fallback) = (coarse, Some(mesh));
                }
            }
            if self.shapes[mesh].is_none() {
                let nearest = wanted.entry(mesh).or_insert(f32::MAX);
                *nearest = nearest.min(away - radius);
            }
            let mask = if instance.material.glow == [0.0; 3] { MASK_ALL | MASK_LAMP } else { MASK_ALL };
            placements.push(Placement { number: number as u32, mesh, fallback, rows, mask });
        }

        // The nearest first, and at least one a frame however large.
        let mut queue: Vec<(usize, f32)> = wanted.into_iter().collect();
        queue.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(&b.0)));
        let mut build = Vec::new();
        let mut spent = 0;
        for &(mesh, _) in &queue {
            let range = ranges[mesh];
            if !build.is_empty() && spent + range.index_count / 3 > BUILD_BUDGET {
                break;
            }
            spent += range.index_count / 3;
            let triangles = Triangles {
                vertices,
                vertex_count,
                stride: Vertex::BYTES as u32,
                indices,
                index_count: range.index_count,
                first_index: range.index_first,
            };
            let shape = gpu.create_triangles_accel("mesh for rays", &triangles)?;
            self.shapes[mesh] = Some(shape);
            build.push(shape);
        }

        let mut scene = Vec::with_capacity(placements.len());
        let mut first = vec![0_u32; instances.len().max(1)];
        for placement in &placements {
            let ready = [Some(placement.mesh), placement.fallback]
                .into_iter()
                .flatten()
                .find_map(|mesh| Some((mesh, self.shapes.get(mesh).copied().flatten()?)));
            let Some((mesh, shape)) = ready else { continue };
            first[placement.number as usize] = ranges[mesh].index_first;
            // Which way a triangle faces does not matter to a ray here: both sides stop it.
            scene.push(AccelInstance { shape, transform: placement.rows, id: placement.number, mask: placement.mask });
        }
        self.report = RayReport { placed: scene.len(), built: build.len(), waiting: queue.len() - build.len() };

        if self.scene.is_none_or(|(_, room)| room < scene.len()) {
            if let Some((old, _)) = self.scene.take() {
                gpu.destroy_accel(old)?;
            }
            let room = scene.len().max(64).next_power_of_two();
            self.scene = Some((gpu.create_instances_accel("ray scene", room as u32)?, room));
        }
        if self.first.is_none_or(|(_, room)| room < first.len()) {
            if let Some((old, _)) = self.first.take() {
                gpu.destroy_buffer(old)?;
            }
            let room = first.len().next_power_of_two();
            let desc = BufferDesc::new("ray triangles", room as u64 * 4, 4).counted_as(Category::Accel);
            self.first = Some((gpu.create_buffer(&desc)?, room));
        }
        let (accel, buffer) = (self.scene.expect("made above").0, self.first.expect("made above").0);
        let bytes: Vec<u8> = first.iter().flat_map(|n| n.to_le_bytes()).collect();
        gpu.write_buffer(buffer, 0, &bytes)?;

        let traced = Traced {
            scene: graph.import("ray scene", accel),
            accel,
            first: graph.import("ray triangles", buffer),
        };
        let vertices = graph.import("vertices", vertices);
        let indices = graph.import("indices", indices);
        let into = traced.scene;
        graph
            .pass("ray structures")
            .reads(vertices, State::ShaderRead)
            .reads(indices, State::ShaderRead)
            .writes(into, State::Storage)
            .run(move |pass| {
                for &shape in &build {
                    pass.commands.build_triangles(shape)?;
                }
                pass.commands.build_instances(accel, &scene)
            });
        Ok(traced)
    }
}

//! What rays are traced through: a structure for each mesh, built once, and one of where those
//! stand, built every frame from the instances that are drawn.

use crate::lights::{AIMED, EmitterRow};
use crate::visibility::in_pieces;
use crate::{Camera, Geometry, Graph, Instance, Material, MeshRange, ResourceId, ShaderStruct, Vertex};
use std::collections::BTreeMap;
use valkyrie_core::{Mat3, Result, Vec3};
use valkyrie_gpu::{Accel, AccelInstance, Buffer, BufferDesc, Category, Gpu, State, Triangles};

/// The bits a ray asks for: everything that shadows the sun and is seen in mirrors has the first;
/// what also shadows lamps has the second. What glows would otherwise block its own lamp.
pub(crate) const MASK_ALL: u8 = 1;
pub(crate) const MASK_LAMP: u8 = 2;
/// What can be seen through, and nothing else.
const MASK_CLEAR: u8 = 4;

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
    /// For each instance, where the triangles rays hit begin in the list of indices, and its
    /// place among those aimed at.
    pub first: ResourceId,
    /// Where shaders find `first`.
    pub first_index: u32,
    /// The glowing things rays are aimed at, and how many.
    pub emitters: ResourceId,
    /// Where shaders find that list.
    pub emitter_index: u32,
    pub emitter_count: u32,
    /// Whether anything in the scene can be seen through.
    pub see_through: bool,
}

struct Placement {
    number: u32,
    mesh: usize,
    /// The other form of the same thing, used while `mesh` is waiting.
    fallback: Option<usize>,
    rows: [[f32; 4]; 3],
    mask: u8,
    holes: bool,
}

/// The box of a glowing thing, from the rows that place it and its mesh's own box.
fn emitter(material: &Material, rows: &[[f32; 4]; 3], middle: [f32; 3], half: [f32; 3], number: u32) -> EmitterRow {
    let at = |p: [f32; 3]| [0, 1, 2].map(|i| (0..3).map(|j| rows[i][j] * p[j]).sum::<f32>() + rows[i][3]);
    // A flat mesh is given a little thickness, so that each side of its box has a direction.
    let side = |j: usize| [0, 1, 2].map(|i| rows[i][j] * half[j].max(1e-4));
    let own = if material.unlit { material.colour } else { [0.0; 3] };
    let [red, green, blue] = [0, 1, 2].map(|i| material.glow[i] + own[i]);
    let (side_x, side_y, side_z) = (side(0), side(1), side(2));
    EmitterRow { middle: at(middle), number, side_x, red, side_y, green, side_z, blue }
}

/// How much light a glowing thing may send to where the eye is.
fn weight_of(row: &EmitterRow) -> f32 {
    let [x, y, z] = [row.side_x, row.side_y, row.side_z].map(Vec3::from_array);
    let area = x.cross(y).length() + y.cross(z).length() + z.cross(x).length();
    let away = Vec3::from_array(row.middle).length_squared().max(1.0);
    (0.2126 * row.red + 0.7152 * row.green + 0.0722 * row.blue) * area / away
}

pub(crate) struct Rays {
    shapes: Vec<Option<Accel>>,
    scene: Option<(Accel, usize)>,
    first: Option<(Buffer, usize)>,
    emitters: Option<Buffer>,
    pub report: RayReport,
}

impl Rays {
    pub fn new() -> Rays {
        Rays { shapes: Vec::new(), scene: None, first: None, emitters: None, report: RayReport::default() }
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

        let shapes = &self.shapes;
        let made = in_pieces(instances.len(), |piece| {
            let mut placements = Vec::with_capacity(piece.len());
            // Glowing things, each with how much it may matter from where the eye is.
            let mut glowing: Vec<(f32, EmitterRow)> = Vec::new();
            // For each mesh that has no structure yet, how near its nearest instance is.
            let mut wanted: BTreeMap<usize, f32> = BTreeMap::new();
            for (number, instance) in piece.clone().zip(&instances[piece]) {
                // Drawn lines are only to be looked at.
                // What can be seen through is not in the visibility buffer and is drawn by its rays.
                if instance.material.unlit && instance.material.glow == [0.0; 3] && instance.material.opacity >= 1.0 {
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
                if shapes[mesh].is_none() {
                    let nearest = wanted.entry(mesh).or_insert(f32::MAX);
                    *nearest = nearest.min(away - radius);
                }
                let mask = match (instance.material.opacity < 1.0, instance.material.glow == [0.0; 3]) {
                    (true, _) => MASK_CLEAR,
                    (false, true) => MASK_ALL | MASK_LAMP,
                    (false, false) => MASK_ALL,
                };
                let holes = instance.material.cutout && instance.material.opacity >= 1.0;
                placements.push(Placement { number: number as u32, mesh, fallback, rows, mask, holes });
                if mask == MASK_ALL {
                    let row = emitter(&instance.material, &rows, range.centre, geometry.halves()[mesh], number as u32);
                    glowing.push((weight_of(&row), row));
                }
            }
            (placements, glowing, wanted)
        });
        let mut placements = Vec::with_capacity(instances.len());
        let mut glowing = Vec::new();
        let mut wanted: BTreeMap<usize, f32> = BTreeMap::new();
        for (placed, glow, want) in made {
            placements.extend(placed);
            glowing.extend(glow);
            for (mesh, away) in want {
                let nearest = wanted.entry(mesh).or_insert(f32::MAX);
                *nearest = nearest.min(away);
            }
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
        let mut first = vec![[0, u32::MAX]; instances.len().max(1)];
        for placement in &placements {
            let ready = [Some(placement.mesh), placement.fallback]
                .into_iter()
                .flatten()
                .find_map(|mesh| Some((mesh, self.shapes.get(mesh).copied().flatten()?)));
            let Some((mesh, shape)) = ready else { continue };
            first[placement.number as usize][0] = ranges[mesh].index_first;
            // Which way a triangle faces does not matter to a ray here: both sides stop it.
            scene.push(AccelInstance {
                shape,
                transform: placement.rows,
                id: placement.number,
                mask: placement.mask,
                holes: placement.holes,
            });
        }
        self.report = RayReport { placed: scene.len(), built: build.len(), waiting: queue.len() - build.len() };

        // Those that matter most are aimed at, among those that rays can hit yet.
        let mut placed = vec![false; instances.len()];
        for at in &scene {
            placed[at.id as usize] = true;
        }
        glowing.retain(|(_, row)| placed[row.number as usize]);
        glowing.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.number.cmp(&b.1.number)));
        glowing.truncate(AIMED);
        let mut emitters = Vec::with_capacity(AIMED * EmitterRow::BYTES);
        for (place, (_, row)) in glowing.iter().enumerate() {
            row.put(&mut emitters);
            first[row.number as usize][1] = place as u32;
        }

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
            let desc = BufferDesc::new("ray triangles", room as u64 * 8, 8).counted_as(Category::Accel);
            self.first = Some((gpu.create_buffer(&desc)?, room));
        }
        let (accel, buffer) = (self.scene.expect("made above").0, self.first.expect("made above").0);
        let mut bytes = Vec::with_capacity(first.len() * 8);
        for number in first.as_flattened() {
            bytes.extend_from_slice(&number.to_le_bytes());
        }
        gpu.write_buffer(buffer, 0, &bytes)?;
        let glow_buffer = match self.emitters {
            Some(buffer) => buffer,
            None => {
                let bytes = (AIMED * EmitterRow::BYTES) as u64;
                let desc = BufferDesc::new("glowing things", bytes, EmitterRow::BYTES as u32);
                *self.emitters.insert(gpu.create_buffer(&desc.counted_as(Category::Accel))?)
            }
        };
        if !emitters.is_empty() {
            gpu.write_buffer(glow_buffer, 0, &emitters)?;
        }

        let traced = Traced {
            scene: graph.import("ray scene", accel),
            first: graph.import("ray triangles", buffer),
            first_index: gpu.read_index(buffer)?,
            emitters: graph.import("glowing things", glow_buffer),
            emitter_index: gpu.read_index(glow_buffer)?,
            emitter_count: glowing.len() as u32,
            see_through: scene.iter().any(|placed| placed.mask == MASK_CLEAR),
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

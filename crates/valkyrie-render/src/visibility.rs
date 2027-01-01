//! The first passes of every picture: which instance and triangle each pixel shows, its depth
//! and how it moved. Clusters outside the view, facing away or hidden are not drawn.

use crate::camera::{Frame, Placed, View};
use crate::{
    Camera, Cluster, Graph, Instance, Material, MeshRange, MeshRecipe, Meshes, ResourceId, ShaderSet, ShaderStruct,
    Vertex,
};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use valkyrie_core::{Error, Mat3, Result, ThreadPool, Vec3};
use valkyrie_gpu::{
    Buffer, BufferDesc, Category, Cull, Format, Gpu, Pipeline, RasterPass, State, Texture, TextureDesc,
};

/// Levels of the depth pyramid there is room for: enough for 16384 pixels.
const LEVELS: usize = 16;
const PYRAMID_NAMES: [&str; LEVELS] = [
    "depth pyramid 0",
    "depth pyramid 1",
    "depth pyramid 2",
    "depth pyramid 3",
    "depth pyramid 4",
    "depth pyramid 5",
    "depth pyramid 6",
    "depth pyramid 7",
    "depth pyramid 8",
    "depth pyramid 9",
    "depth pyramid 10",
    "depth pyramid 11",
    "depth pyramid 12",
    "depth pyramid 13",
    "depth pyramid 14",
    "depth pyramid 15",
];

/// The meshes on the card.
///
/// ```no_run
/// use valkyrie_render::{Geometry, Meshes};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// # let meshes = Meshes::new();
/// let geometry = Geometry::upload(&mut gpu, &meshes)?;
/// geometry.destroy(&mut gpu)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Geometry {
    vertices: Buffer,
    indices: Buffer,
    clusters: Buffer,
    cluster_vertices: Buffer,
    cluster_triangles: Buffer,
    ranges: Vec<MeshRange>,
    /// For each mesh, half the size of the box that holds it.
    halves: Vec<[f32; 3]>,
    vertex_count: u32,
}

/// How many things one job works out: enough that handing it over costs nothing beside it.
pub(crate) const PIECE: usize = 1024;

/// Runs `work` on pieces of `count` things side by side, and gives the results in their order.
pub(crate) fn in_pieces<R: Send>(count: usize, work: impl Fn(Range<usize>) -> R + Send + Sync) -> Vec<R> {
    let pieces = (0..count).step_by(PIECE).map(|first| first..count.min(first + PIECE)).collect();
    ThreadPool::global().map(pieces, work)
}

/// Half the size of the box around the mesh's middle that holds all its clusters' boxes.
fn halves(range: &MeshRange, clusters: &[Cluster]) -> [f32; 3] {
    let middle = Vec3::from_array(range.centre);
    let own = &clusters[range.cluster_first as usize..][..range.cluster_count as usize];
    let reach = |c: &Cluster| (Vec3::from_array(c.centre) - middle).abs() + Vec3::from_array(c.halves);
    own.iter().map(reach).fold(Vec3::ZERO, Vec3::max).to_array()
}

impl Geometry {
    /// The meshes' ranges, the triangles rays are traced against and the lists they name.
    pub(crate) fn traced(&self) -> (&[MeshRange], Buffer, u32, Buffer) {
        (&self.ranges, self.vertices, self.vertex_count, self.indices)
    }

    /// Half the size of the box that holds each mesh.
    pub(crate) fn halves(&self) -> &[[f32; 3]] {
        &self.halves
    }

    /// Copies the meshes to the card. Waits for it, so never inside a frame.
    ///
    /// ```no_run
    /// # fn load(gpu: &mut valkyrie_gpu::Gpu, meshes: &valkyrie_render::Meshes) -> valkyrie_core::Result<()> {
    /// let geometry = valkyrie_render::Geometry::upload(gpu, meshes)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn upload(gpu: &mut Gpu, meshes: &Meshes) -> Result<Geometry> {
        if meshes.indices.is_empty() {
            return Err(Error::new("render.bad_mesh", "there is no triangle to draw", "add a mesh first"));
        }
        let mut make = |name: &str, bytes: &[u8], stride: usize| -> Result<Buffer> {
            let desc = BufferDesc::new(name, bytes.len() as u64, stride as u32).counted_as(Category::Geometry);
            let buffer = gpu.create_buffer(&desc)?;
            gpu.upload(buffer, 0, bytes)?;
            Ok(buffer)
        };
        let words = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let mut clusters = Vec::with_capacity(meshes.clusters.len() * Cluster::BYTES);
        meshes.clusters.iter().for_each(|c| c.put(&mut clusters));
        Ok(Geometry {
            vertices: make("vertices", &meshes.vertices, Vertex::BYTES)?,
            indices: make("indices", &words(&meshes.indices), 4)?,
            clusters: make("clusters", &clusters, Cluster::BYTES)?,
            cluster_vertices: make("cluster vertices", &words(&meshes.cluster_vertices), 4)?,
            cluster_triangles: make("cluster triangles", &words(&meshes.cluster_triangles), 4)?,
            ranges: meshes.ranges.clone(),
            halves: meshes.ranges.iter().map(|range| halves(range, &meshes.clusters)).collect(),
            vertex_count: (meshes.vertices.len() / Vertex::BYTES) as u32,
        })
    }

    /// Frees the memory on the card.
    ///
    /// ```no_run
    /// # fn done(geometry: valkyrie_render::Geometry, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// geometry.destroy(gpu)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn destroy(self, gpu: &mut Gpu) -> Result<()> {
        for buffer in [self.vertices, self.indices, self.clusters, self.cluster_vertices, self.cluster_triangles] {
            gpu.destroy_buffer(buffer)?;
        }
        Ok(())
    }
}

/// What the passes left, on the card. Valid until the next frame draws over it.
///
/// ```no_run
/// # fn read(gpu: &mut valkyrie_gpu::Gpu, pictures: valkyrie_render::Pictures) -> valkyrie_core::Result<()> {
/// let coming = gpu.read_texture(pictures.ids)?;
/// # Ok(())
/// # }
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Pictures {
    /// Two numbers a pixel: 1 + the instance's place in the list given (0 where there is only
    /// sky), and the triangle's number among all meshes.
    pub ids: Texture,
    /// Near divided by the distance along the view; 0 for sky.
    pub depth: Texture,
    /// How many pixels right and down of here the surface was in the frame before.
    pub motion: Texture,
    /// Two numbers: clusters drawn by the first pass and by the second.
    pub counts: Buffer,
}

/// The same, as the graph knows them, for later passes to read.
///
/// ```no_run
/// # fn shade(graph: &mut valkyrie_render::Graph, seen: valkyrie_render::Seen) {
/// graph.pass("shade").reads(seen.ids, valkyrie_gpu::State::ShaderRead).run(|_| Ok(()));
/// # }
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Seen {
    /// See [`Pictures::ids`].
    pub ids: ResourceId,
    /// See [`Pictures::depth`].
    pub depth: ResourceId,
    /// See [`Pictures::motion`].
    pub motion: ResourceId,
    /// The [`Frame`] the passes were given, and what a later pass needs to find a pixel's
    /// triangle: the placed instances, the vertices and the indices.
    pub(crate) frame: ResourceId,
    pub(crate) placed: ResourceId,
    pub(crate) vertices: ResourceId,
    pub(crate) indices: ResourceId,
    /// Where shaders find the instances, the vertices and the indices.
    pub(crate) holes: [u32; 3],
}

/// Which pipeline draws a mesh.
#[derive(Clone, Copy)]
enum Sides {
    Front,
    Both,
    /// Both sides, with holes.
    Cut,
}

struct Sized {
    width: u32,
    height: u32,
    pictures: Pictures,
    pyramids: [Buffer; 2],
    levels: Vec<[u32; 4]>,
}

/// Draws the visibility buffer, frame after frame.
///
/// ```no_run
/// use valkyrie_render::{Camera, Executor, Geometry, Graph, Instance, Meshes, Visibility};
///
/// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
/// # let meshes = Meshes::new();
/// # let mesh: valkyrie_render::MeshId = todo!();
/// let geometry = Geometry::upload(&mut gpu, &meshes)?;
/// let mut visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
/// let mut executor = Executor::new();
/// let camera = Camera::looking_at([0.0, 2.0, 5.0], [0.0; 3], 74.0);
///
/// gpu.begin_frame()?;
/// let mut graph = Graph::new();
/// let placed = [Instance::new(mesh, [0.0; 3])];
/// visibility.draw(&mut gpu, &mut graph, &geometry, &camera, [1280, 720], &placed)?;
/// executor.run(&mut gpu, graph)?;
/// gpu.end_frame()?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Visibility {
    shaders: ShaderSet,
    one_sided: Pipeline,
    two_sided: Pipeline,
    /// Draws both sides and leaves out the holes of cut-out materials.
    cut: Pipeline,
    /// Where shaders find each texture, by its `TextureId`, for the cut-outs.
    pub(crate) maps: Vec<u32>,
    reduce: Pipeline,
    motion: Pipeline,
    frame: Buffer,
    placed: Option<(Buffer, usize)>,
    sized: Option<Sized>,
    /// The eye of the last frame, if the pyramid it left can be used.
    before: Option<(Camera, [f32; 2])>,
    /// How far from the middles of its pixels the next frame looks, in pixels; for upscaling.
    pub(crate) jitter: [f32; 2],
    /// The size the light is worked out at over the size shown; 0 counts as 1.
    pub(crate) sharper: f32,
    now: usize,
    /// Leave out what is hidden.
    pub occlusion: bool,
    materials: Vec<Material>,
    /// Room for the bytes of the things, kept so that a city does not ask for it every frame.
    bytes: Vec<u8>,
    /// An instance whose radius shows as fewer pixels than this is drawn with its coarse mesh.
    pub coarse_below: f32,
    /// Whether to leave out what can be seen through, for a later pass to lay over the light.
    pub(crate) hide_see_through: bool,
}

impl Visibility {
    /// The materials of the instances last drawn, each once, in the order the card knows them by.
    ///
    /// ```no_run
    /// # fn count(visibility: &valkyrie_render::Visibility) {
    /// println!("{} materials in view", visibility.materials().len());
    /// # }
    /// ```
    pub fn materials(&self) -> &[Material] {
        &self.materials
    }

    /// The folder of the engine's shaders.
    pub const SHADERS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/shaders");

    /// Compiles the passes from the shaders in `folder`.
    ///
    /// ```no_run
    /// use valkyrie_render::Visibility;
    ///
    /// let mut gpu = valkyrie_gpu::Gpu::open(&Default::default())?;
    /// let visibility = Visibility::new(&mut gpu, Visibility::SHADERS)?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn new(gpu: &mut Gpu, folder: &str) -> Result<Visibility> {
        let mut shaders = ShaderSet::new(folder)?;
        let recipe = |cull, pixel| MeshRecipe {
            file: "visibility.hlsl",
            amplify: Some("amplify"),
            mesh: "mesh",
            pixel: Some(pixel),
            targets: vec![Format::Rg32Uint],
            depth: Some(Format::Depth32),
            cull,
        };
        let one_sided = shaders.mesh(gpu, "visibility", recipe(Cull::Back, "pixel"))?;
        let two_sided = shaders.mesh(gpu, "visibility, both sides", recipe(Cull::None, "pixel"))?;
        let cut = shaders.mesh(gpu, "visibility, cut out", recipe(Cull::None, "pixel_cut"))?;
        let reduce = shaders.compute(gpu, "depth pyramid", "visibility.hlsl", "reduce")?;
        let motion = shaders.compute(gpu, "motion", "visibility.hlsl", "motion")?;
        let desc = BufferDesc::new("frame", Frame::BYTES as u64, Frame::BYTES as u32);
        let frame = gpu.create_buffer(&desc)?;
        Ok(Visibility {
            shaders,
            one_sided,
            two_sided,
            cut,
            maps: Vec::new(),
            reduce,
            motion,
            frame,
            placed: None,
            sized: None,
            before: None,
            jitter: [0.0; 2],
            sharper: 0.0,
            now: 0,
            occlusion: true,
            materials: Vec::new(),
            bytes: Vec::new(),
            coarse_below: 120.0,
            hide_see_through: false,
        })
    }

    /// Compiles changed shaders again; see [`ShaderSet::reload`].
    ///
    /// ```no_run
    /// # fn frame(visibility: &mut valkyrie_render::Visibility, gpu: &mut valkyrie_gpu::Gpu) -> valkyrie_core::Result<()> {
    /// visibility.reload(gpu)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn reload(&mut self, gpu: &mut Gpu) -> Result<crate::Reloaded> {
        self.shaders.reload(gpu)
    }

    /// Says that the view has nothing to do with the last one, as after the camera jumped.
    ///
    /// ```no_run
    /// # fn cut(visibility: &mut valkyrie_render::Visibility) {
    /// visibility.reset_history();
    /// # }
    /// ```
    pub fn reset_history(&mut self) {
        self.before = None;
    }

    /// The textures of the last [`Visibility::draw`].
    ///
    /// ```no_run
    /// # fn read(visibility: &valkyrie_render::Visibility) {
    /// if let Some(pictures) = visibility.pictures() {
    ///     let ids = pictures.ids;
    /// }
    /// # }
    /// ```
    pub fn pictures(&self) -> Option<Pictures> {
        self.sized.as_ref().map(|s| s.pictures)
    }

    fn resize(&mut self, gpu: &mut Gpu, width: u32, height: u32) -> Result<()> {
        if self.sized.as_ref().is_some_and(|s| s.width == width && s.height == height) {
            return Ok(());
        }
        if let Some(old) = self.sized.take() {
            for texture in [old.pictures.ids, old.pictures.depth, old.pictures.motion] {
                gpu.destroy_texture(texture)?;
            }
            for buffer in [old.pictures.counts, old.pyramids[0], old.pyramids[1]] {
                gpu.destroy_buffer(buffer)?;
            }
        }
        self.before = None;
        let image = |name: &str, format| TextureDesc::new(name, width, height, format);
        let ids = gpu.create_texture(&image("visibility ids", Format::Rg32Uint).target())?;
        let depth = gpu.create_texture(&image("visibility depth", Format::Depth32).target())?;
        let motion = gpu.create_texture(&image("motion", Format::Rg16Float).storage())?;
        let counts = gpu.create_buffer(&BufferDesc::new("cluster counts", 8, 0))?;
        // Each level halves the one below, rounding up, so that every pixel is under a texel.
        let mut levels = Vec::new();
        let (mut w, mut h, mut texels) = (width, height, 0);
        while levels.len() < LEVELS && (levels.is_empty() || w > 1 || h > 1) {
            (w, h) = (w.div_ceil(2), h.div_ceil(2));
            levels.push([texels, w, h, 0]);
            texels += w * h;
        }
        let mut pyramid = || gpu.create_buffer(&BufferDesc::new("depth pyramid", u64::from(texels) * 4, 4));
        let pyramids = [pyramid()?, pyramid()?];
        let pictures = Pictures { ids, depth, motion, counts };
        self.sized = Some(Sized { width, height, pictures, pyramids, levels });
        Ok(())
    }

    /// Adds the passes that draw `instances` as `camera` sees them, at `size` pixels, to the
    /// graph of the frame being recorded.
    ///
    /// ```no_run
    /// # fn frame(v: &mut valkyrie_render::Visibility, gpu: &mut valkyrie_gpu::Gpu, graph: &mut valkyrie_render::Graph, geometry: &valkyrie_render::Geometry, camera: valkyrie_render::Camera) -> valkyrie_core::Result<()> {
    /// let seen = v.draw(gpu, graph, geometry, &camera, [1920, 1080], &[])?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn draw(
        &mut self,
        gpu: &mut Gpu,
        graph: &mut Graph<'_>,
        geometry: &Geometry,
        camera: &Camera,
        size: [u32; 2],
        instances: &[Instance],
    ) -> Result<Seen> {
        let [width, height] = size;
        self.resize(gpu, width, height)?;
        let sized = self.sized.as_ref().expect("made above");
        let (pictures, pyramids, levels) = (sized.pictures, sized.pyramids, sized.levels.clone());

        // Measured from this eye.
        let from_eye = |p: [f64; 3]| Vec3::from_array([0, 1, 2].map(|i| (p[i] - camera.position[i]) as f32));
        let sharper = self.sharper;
        let view_of = |c: &Camera, jitter: [f32; 2]| {
            let (right, up, forward) = c.basis(width, height);
            let with = |v: Vec3, w: f32| [v.x, v.y, v.z, w];
            View {
                eye: with(from_eye(c.position), sharper),
                right: with(right, 2.0 * jitter[0] / width as f32),
                up: with(up, -2.0 * jitter[1] / height as f32),
                forward: with(forward, 0.0),
            }
        };
        let (right, up, forward) = camera.basis(width, height);
        let (tan_x, tan_y) = (right.length(), up.length());
        let (r, u) = (right / tan_x, up / tan_y);
        // Facing inwards: near, left, right, bottom, top.
        let sides = [r + forward * tan_x, forward * tan_x - r, u + forward * tan_y, forward * tan_y - u];
        let mut planes = [[forward.x, forward.y, forward.z, -camera.near]; 5];
        for (plane, side) in planes[1..].iter_mut().zip(sides) {
            let n = side.normalize();
            *plane = [n.x, n.y, n.z, 0.0];
        }

        // A city has tens of thousands of things, so they are worked out in pieces side by side.
        // Each material once, however many things are made of it, in the order they first appear.
        let firsts = in_pieces(instances.len(), |piece| {
            let (mut seen, mut order) = (BTreeSet::new(), Vec::new());
            let mut last = None;
            for instance in &instances[piece] {
                let key = instance.material.key();
                if last.replace(key) != Some(key) && seen.insert(key) {
                    order.push(instance.material);
                }
            }
            order
        });
        self.materials.clear();
        let mut known = BTreeMap::new();
        for material in firsts.into_iter().flatten() {
            if let Entry::Vacant(entry) = known.entry(material.key()) {
                material.check()?;
                entry.insert(self.materials.len() as u32);
                self.materials.push(material);
            }
        }

        let mut placed = std::mem::take(&mut self.bytes);
        placed.resize(instances.len() * Placed::BYTES, 0);
        let (maps, coarse_below, hide_see_through) = (&self.maps, self.coarse_below, self.hide_see_through);
        let pieces: Vec<_> =
            instances.chunks(PIECE).zip(placed.chunks_mut(PIECE * Placed::BYTES)).enumerate().collect();
        let made = ThreadPool::global().map(pieces, |(piece, (things, out))| -> Result<Vec<(u32, u32, Sides)>> {
            let mut bytes = Vec::with_capacity(out.len());
            // Which instances to draw, and whether both sides of their triangles are seen.
            let mut draws = Vec::new();
            let mut last = None;
            for (number, instance) in (piece * PIECE..).zip(things) {
                let range = |id: crate::MeshId| {
                    geometry.ranges.get(id.0 as usize).copied().ok_or_else(|| {
                        let message = "an instance names a mesh that is not in this geometry";
                        Error::new("render.bad_mesh", message, "use the IDs of the meshes uploaded")
                    })
                };
                let mut mesh = range(instance.mesh)?;
                let scale = instance.scale.abs();
                let largest = scale.x.max(scale.y).max(scale.z);
                let rows = |position: [f64; 3], rotation| {
                    let turned = Mat3::from_quat(rotation);
                    let at = from_eye(position);
                    [0, 1, 2].map(|i| {
                        let row = turned.row(i) * instance.scale;
                        [row.x, row.y, row.z, at.to_array()[i]]
                    })
                };
                let now = rows(instance.position, instance.rotation);
                // The sphere around a mesh, as this instance places it.
                let sphere = |mesh: &MeshRange| {
                    let local = Vec3::from_array(mesh.centre);
                    let centre = Vec3::from_array(now.map(|r| Vec3::new(r[0], r[1], r[2]).dot(local) + r[3]));
                    (centre, mesh.radius * largest)
                };
                let (mut centre, mut radius) = sphere(&mesh);
                if let Some(coarse) = instance.coarse {
                    let away = (centre.length() - radius).max(camera.near);
                    if radius / away / tan_x * width as f32 * 0.5 < coarse_below {
                        mesh = range(coarse)?;
                        // It has its own middle and size.
                        (centre, radius) = sphere(&mesh);
                    }
                }
                // Which way a cluster faces is only carried over by a turn and one size for all
                // axes. A mirrored mesh has its front faces wound the other way round.
                let size = instance.scale;
                let mirrored = size.x * size.y * size.z < 0.0;
                let even = size.min_element() > 0.0 && size.max_element() - size.min_element() <= 1e-3 * largest;
                let key = instance.material.key();
                let material = match last.filter(|(before, _)| *before == key) {
                    Some((_, at)) => at,
                    None => known[&key],
                };
                last = Some((key, material));
                let holes = instance.material.cutout && instance.material.opacity >= 1.0;
                let cut = match instance.material.colour_map.filter(|_| holes) {
                    Some(map) => Some(*maps.get(map.0 as usize).ok_or_else(|| {
                        let message = "a cut-out material names a texture that this renderer does not have";
                        Error::new("render.bad_material", message, "give it a texture through `add_texture`")
                    })?),
                    None => None,
                };
                // Most things stand still, and then where they were is where they are.
                let still =
                    instance.previous_position == instance.position && instance.previous_rotation == instance.rotation;
                Placed {
                    rows: now,
                    previous: if still { now } else { rows(instance.previous_position, instance.previous_rotation) },
                    cluster_first: mesh.cluster_first,
                    cluster_count: mesh.cluster_count,
                    largest_scale: largest,
                    // Both sides of a cut-out are seen, so none of its clusters faces wholly away.
                    flags: u32::from(!even) | u32::from(cut.is_some()) << 1,
                    material,
                    variation: instance.variation,
                    cut: cut.unwrap_or(u32::MAX),
                    cut_tile: instance.material.tile,
                }
                .put(&mut bytes);
                // Wholly outside the view: no need to ask cluster by cluster.
                let outside = planes.iter().any(|p| Vec3::new(p[0], p[1], p[2]).dot(centre) + p[3] < -radius);
                let left_out = hide_see_through && instance.material.opacity < 1.0;
                if !outside && !left_out && mesh.cluster_count > 0 {
                    let sides = match cut {
                        Some(_) => Sides::Cut,
                        None if mesh.two_sided || mirrored => Sides::Both,
                        None => Sides::Front,
                    };
                    draws.push((number as u32, mesh.cluster_count.div_ceil(32), sides));
                }
            }
            out.copy_from_slice(&bytes);
            Ok(draws)
        });
        let mut draws = Vec::new();
        for piece in made {
            draws.extend(piece?);
        }

        let needed = instances.len().max(1);
        if self.placed.is_none_or(|(_, room)| room < needed) {
            if let Some((old, _)) = self.placed.take() {
                gpu.destroy_buffer(old)?;
            }
            let room = needed.next_power_of_two();
            let desc = BufferDesc::new("instances", (room * Placed::BYTES) as u64, Placed::BYTES as u32);
            self.placed = Some((gpu.create_buffer(&desc)?, room));
        }
        let instance_buffer = self.placed.expect("made above").0;

        let occlusion = self.occlusion;
        let before = self.before.filter(|_| occlusion);
        self.now = 1 - self.now;
        let (pyramid_now, pyramid_before) = (pyramids[self.now], pyramids[1 - self.now]);
        let mut table = [[0; 4]; LEVELS];
        table[..levels.len()].copy_from_slice(&levels);
        let frame = Frame {
            view: view_of(camera, self.jitter),
            previous: self.before.map_or_else(|| view_of(camera, self.jitter), |(c, j)| view_of(&c, j)),
            planes,
            width,
            height,
            near_plane: camera.near,
            occlusion: u32::from(occlusion),
            has_history: u32::from(before.is_some()),
            pyramid_levels: levels.len() as u32,
            pyramid_now: gpu.read_index(pyramid_now)?,
            pyramid_before: gpu.read_index(pyramid_before)?,
            instances: gpu.read_index(instance_buffer)?,
            clusters: gpu.read_index(geometry.clusters)?,
            cluster_vertices: gpu.read_index(geometry.cluster_vertices)?,
            cluster_triangles: gpu.read_index(geometry.cluster_triangles)?,
            vertices: gpu.read_index(geometry.vertices)?,
            counts: gpu.storage_index(pictures.counts)?,
            indices: gpu.read_index(geometry.indices)?,
            pyramid: table,
        };
        let mut bytes = Vec::with_capacity(Frame::BYTES);
        frame.put(&mut bytes);
        gpu.write_buffer(self.frame, 0, &bytes)?;
        if !placed.is_empty() {
            gpu.write_buffer(instance_buffer, 0, &placed)?;
        }
        self.bytes = placed;
        gpu.write_buffer(pictures.counts, 0, &[0; 8])?;
        self.before = Some((*camera, self.jitter));

        let ids = graph.import("visibility ids", pictures.ids);
        let depth = graph.import("visibility depth", pictures.depth);
        let motion = graph.import("motion", pictures.motion);
        let counts = graph.import("cluster counts", pictures.counts);
        let frame_data = graph.import("frame", self.frame);
        let placed = graph.import("instances", instance_buffer);
        let now = graph.import("depth pyramid", pyramid_now);
        let previous = graph.import("last depth pyramid", pyramid_before);
        let meshes = [
            graph.import("vertices", geometry.vertices),
            graph.import("indices", geometry.indices),
            graph.import("clusters", geometry.clusters),
            graph.import("cluster vertices", geometry.cluster_vertices),
            graph.import("cluster triangles", geometry.cluster_triangles),
        ];
        let (one_sided, two_sided, cut) = (self.one_sided, self.two_sided, self.cut);
        let draws = std::rc::Rc::new(draws);

        let phases: &[(&str, u32)] =
            if occlusion { &[("visibility", 0), ("visibility again", 1)] } else { &[("visibility", 0)] };
        for &(name, phase) in phases {
            let mut pass = graph
                .pass(name)
                .writes(ids, State::Target)
                .writes(depth, State::DepthWrite)
                .writes(counts, State::Storage)
                .reads(frame_data, State::ShaderRead)
                .reads(placed, State::ShaderRead);
            for mesh in meshes {
                pass = pass.reads(mesh, State::ShaderRead);
            }
            if occlusion {
                pass = pass.reads(previous, State::ShaderRead);
            }
            // The second pass judges against what the first one drew.
            if phase == 1 {
                pass = pass.reads(now, State::ShaderRead);
            }
            let draws = draws.clone();
            pass.run(move |pass| {
                let targets = vec![pass.texture(ids)?];
                let depth = Some(pass.texture(depth)?);
                pass.commands.targets(&RasterPass { targets, depth, clear: phase == 0 })?;
                let frame = pass.read_index(frame_data)?;
                for &(instance, groups, drawn) in draws.iter() {
                    let pipeline = match drawn {
                        Sides::Front => one_sided,
                        Sides::Both => two_sided,
                        Sides::Cut => cut,
                    };
                    pass.commands.draw_mesh(pipeline, &[frame, instance, phase], [groups, 1, 1])?;
                }
                Ok(())
            });
            if occlusion {
                for (level, &[_, w, h, _]) in levels.iter().enumerate() {
                    let reduce = self.reduce;
                    let mut pass = graph
                        .pass(PYRAMID_NAMES[level])
                        .writes(now, State::Storage)
                        .reads(frame_data, State::ShaderRead);
                    if level == 0 {
                        pass = pass.reads(depth, State::ShaderRead);
                    }
                    pass.run(move |pass| {
                        let from = if level == 0 { pass.read_index(depth)? } else { 0 };
                        let constants = [pass.read_index(frame_data)?, level as u32, from, pass.storage_index(now)?];
                        pass.commands.dispatch(reduce, &constants, [w.div_ceil(8), h.div_ceil(8), 1])
                    });
                }
            }
        }

        let pipeline = self.motion;
        let [vertices, indices, ..] = meshes;
        graph
            .pass("motion")
            .writes(motion, State::Storage)
            .reads(ids, State::ShaderRead)
            .reads(frame_data, State::ShaderRead)
            .reads(placed, State::ShaderRead)
            .reads(vertices, State::ShaderRead)
            .reads(indices, State::ShaderRead)
            .run(move |pass| {
                let constants = [
                    pass.read_index(frame_data)?,
                    pass.read_index(ids)?,
                    pass.storage_index(motion)?,
                    pass.read_index(indices)?,
                ];
                pass.commands.dispatch(pipeline, &constants, [width.div_ceil(8), height.div_ceil(8), 1])
            });
        let holes =
            [gpu.read_index(instance_buffer)?, gpu.read_index(geometry.vertices)?, gpu.read_index(geometry.indices)?];
        Ok(Seen { ids, depth, motion, frame: frame_data, placed, vertices, indices, holes })
    }
}

//! From the visibility buffer to the lit picture: what each pixel's surface is, then the light
//! that falls on it from the sun, the lamps and all round.

use crate::lights::{self, CELL, GRID, LampRow, Scene, Sky};
use crate::material::{self, MaterialRow};
use crate::rays::Traced;
use crate::{Graph, Lamp, Material, ResourceId, Seen, ShaderSet, ShaderStruct, Sun, TextureId, TextureKind};
use valkyrie_core::{Error, Result, Vec3};
use valkyrie_gpu::{Buffer, BufferDesc, Category, Format, Gpu, Pipeline, State, Texture, TextureDesc};

/// The light from all round until light bounces, beside what comes from straight up.
const AROUND: [f32; 3] = [0.17, 0.21, 0.29];
/// Columns and rows of the sky's picture, and in how many frames all of it is made again.
const DOME: [u32; 2] = [512, 256];
const DOME_FRAMES: u32 = 8;

/// The screen-sized textures, two of each that the next frame reads again.
#[derive(Clone, Copy)]
struct Targets {
    colour: Texture,
    extra: Texture,
    glow: Texture,
    normal: [Texture; 2],
    distance: [Texture; 2],
    history: [Texture; 2],
    sun_light: Texture,
    lamp_light: Texture,
    raw: Texture,
    smooth: Texture,
    /// The light, before it is turned into what a screen shows.
    hdr: Texture,
    picture: Texture,
}

impl Targets {
    fn all(&self) -> [Texture; 15] {
        let [normal, distance, history] = [self.normal, self.distance, self.history];
        [
            self.colour,
            self.extra,
            self.glow,
            normal[0],
            normal[1],
            distance[0],
            distance[1],
            history[0],
            history[1],
            self.sun_light,
            self.lamp_light,
            self.raw,
            self.smooth,
            self.hdr,
            self.picture,
        ]
    }
}

/// A buffer that grows as what it holds does.
#[derive(Default)]
struct Grown(Option<(Buffer, usize)>);

impl Grown {
    /// Writes `bytes`, a list of parts of `stride` bytes, and gives the buffer.
    fn write(&mut self, gpu: &mut Gpu, name: &str, stride: usize, bytes: &[u8]) -> Result<Buffer> {
        let needed = (bytes.len() / stride).max(1);
        if self.0.is_none_or(|(_, room)| room < needed) {
            if let Some((old, _)) = self.0.take() {
                gpu.destroy_buffer(old)?;
            }
            let room = needed.next_power_of_two();
            let desc = BufferDesc::new(name, (room * stride) as u64, stride as u32);
            self.0 = Some((gpu.create_buffer(&desc)?, room));
        }
        let buffer = self.0.expect("made above").0;
        if !bytes.is_empty() {
            gpu.write_buffer(buffer, 0, bytes)?;
        }
        Ok(buffer)
    }
}

/// What lights one frame.
pub(crate) struct Lit<'a> {
    pub sun: Sun,
    pub sky: Sky,
    pub lamps: &'a [Lamp],
    /// Where the eye is, in m.
    pub eye: [f64; 3],
}

/// The textures of materials, and the passes that light a picture.
pub(crate) struct Shading {
    surfaces: Pipeline,
    direct: Pipeline,
    temporal: Pipeline,
    filter: Pipeline,
    composite: Pipeline,
    sky: Pipeline,
    tone: Pipeline,
    dome: Texture,
    textures: Vec<Texture>,
    materials: Grown,
    scene: Grown,
    lamps: Grown,
    cells: Grown,
    cell_lamps: Grown,
    targets: Option<(Targets, [u32; 2])>,
    /// Frames drawn since the history was last thrown away.
    frames: u32,
}

impl Shading {
    pub fn new(gpu: &mut Gpu, folder: &str) -> Result<Shading> {
        let mut shaders = ShaderSet::new(folder)?;
        Ok(Shading {
            surfaces: shaders.compute(gpu, "surfaces", "surfaces.hlsl", "surfaces")?,
            direct: shaders.compute(gpu, "direct light", "direct.hlsl", "direct")?,
            temporal: shaders.compute(gpu, "shadows over time", "direct.hlsl", "shadow_temporal")?,
            filter: shaders.compute(gpu, "shadows over space", "direct.hlsl", "shadow_filter")?,
            composite: shaders.compute(gpu, "composite", "composite.hlsl", "composite")?,
            sky: shaders.compute(gpu, "sky", "sky.hlsl", "sky")?,
            tone: shaders.compute(gpu, "tone", "tone.hlsl", "tone")?,
            dome: gpu.create_texture(&TextureDesc::new("sky", DOME[0], DOME[1], Format::Rgba16Float).storage())?,
            textures: Vec::new(),
            materials: Grown::default(),
            scene: Grown::default(),
            lamps: Grown::default(),
            cells: Grown::default(),
            cell_lamps: Grown::default(),
            targets: None,
            frames: 0,
        })
    }

    pub fn picture(&self) -> Option<Texture> {
        self.targets.map(|t| t.0.picture)
    }

    /// Throws away what earlier frames left, as after a jump to another place or time.
    pub fn forget(&mut self) {
        self.frames = 0;
    }

    /// Puts a texture on the card with all its sizes. Called between frames.
    pub fn add_texture(
        &mut self,
        gpu: &mut Gpu,
        kind: TextureKind,
        width: u32,
        height: u32,
        texels: &[u8],
    ) -> Result<TextureId> {
        let levels = material::levels(kind, width, height, texels)?;
        let format = if kind == TextureKind::Colour { Format::Rgba8Srgb } else { Format::Rgba8 };
        let mut desc = TextureDesc::new("material", width, height, format).mips(levels.len() as u32);
        desc.category = Category::Texture;
        let texture = gpu.create_texture(&desc)?;
        for (mip, (_, _, texels)) in levels.iter().enumerate() {
            // A frame of its own for each size keeps the upload room small.
            gpu.begin_frame()?;
            let wrote = gpu.write_texture_mip(texture, mip as u32, texels);
            let ready = wrote.and_then(|()| gpu.transition(texture, State::ShaderRead));
            gpu.end_frame()?;
            ready?;
        }
        self.textures.push(texture);
        Ok(TextureId(self.textures.len() as u32 - 1))
    }

    /// The rows of the card's table, with each texture named by where shaders find it.
    fn rows(&self, gpu: &Gpu, materials: &[Material]) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(materials.len() * MaterialRow::BYTES);
        for m in materials {
            let map = |id: Option<TextureId>| match id {
                None => Ok(u32::MAX),
                Some(id) => match self.textures.get(id.0 as usize) {
                    Some(&texture) => gpu.read_index(texture),
                    None => {
                        let message = "a material names a texture that this renderer does not have";
                        Err(Error::new("render.bad_material", message, "use the IDs `add_texture` gave"))
                    }
                },
            };
            MaterialRow {
                colour: m.colour,
                roughness: m.roughness,
                glow: m.glow,
                metal: m.metal,
                colour_map: map(m.colour_map)?,
                normal_map: map(m.normal_map)?,
                surface_map: map(m.surface_map)?,
                tile: m.tile,
                vary: m.vary,
                unlit: u32::from(m.unlit),
                waves: m.waves,
            }
            .put(&mut bytes);
        }
        Ok(bytes)
    }

    fn resize(&mut self, gpu: &mut Gpu, size: [u32; 2]) -> Result<Targets> {
        if let Some((targets, of)) = self.targets {
            if of == size {
                return Ok(targets);
            }
            self.targets = None;
            for texture in targets.all() {
                gpu.destroy_texture(texture)?;
            }
        }
        self.forget();
        let mut make =
            |name: &str, format| gpu.create_texture(&TextureDesc::new(name, size[0], size[1], format).storage());
        let targets = Targets {
            colour: make("surface colour", Format::Rgba8)?,
            extra: make("surface extra", Format::Rgba8)?,
            glow: make("surface glow", Format::Rgba16Float)?,
            normal: [make("normal", Format::R32Uint)?, make("other normal", Format::R32Uint)?],
            distance: [make("distance", Format::R32Float)?, make("other distance", Format::R32Float)?],
            history: [make("shadows", Format::Rgba16Float)?, make("other shadows", Format::Rgba16Float)?],
            sun_light: make("sunlight", Format::Rgba16Float)?,
            lamp_light: make("lamplight", Format::Rgba16Float)?,
            raw: make("shadow rays", Format::Rg16Float)?,
            smooth: make("smooth shadows", Format::Rg16Float)?,
            hdr: make("light", Format::Rgba16Float)?,
            picture: make("lit picture", Format::Rgba8)?,
        };
        self.targets = Some((targets, size));
        Ok(targets)
    }

    /// Adds the passes that turn `seen` into a lit picture, and gives it.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        gpu: &mut Gpu,
        graph: &mut Graph<'_>,
        seen: Seen,
        materials: &[Material],
        traced: Traced,
        lit: &Lit<'_>,
        size: [u32; 2],
    ) -> Result<ResourceId> {
        let rows = self.rows(gpu, materials)?;
        let table = self.materials.write(gpu, "materials", MaterialRow::BYTES, &rows)?;
        let targets = self.resize(gpu, size)?;
        let (now, before) = ((self.frames & 1) as usize, (self.frames & 1 ^ 1) as usize);

        let grid = lights::grid(lit.lamps, lit.eye);
        let mut bytes = Vec::with_capacity(grid.lamps.len() * LampRow::BYTES);
        grid.lamps.iter().for_each(|l| l.put(&mut bytes));
        let lamps = self.lamps.write(gpu, "lamps", LampRow::BYTES, &bytes)?;
        let words = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let cells = self.cells.write(gpu, "lamp cells", 8, &words(grid.cells.as_flattened()))?;
        let cell_lamps = self.cell_lamps.write(gpu, "cell lamps", 4, &words(&grid.list))?;

        let sun = Vec3::from_array(lit.sun.towards).normalize_or_zero();
        let wide = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
        let half = GRID as f32 * CELL * 0.5;
        let constants = Scene {
            sun_towards: wide(sun.to_array(), lit.sun.softness.max(0.0)),
            sun_colour: wide(lit.sun.colour, 0.0),
            around: wide(AROUND, 0.0),
            grid: [-half, -half, CELL, GRID as f32],
            frame_index: self.frames,
            has_history: u32::from(self.frames > 0),
            seconds: lit.sky.seconds,
            night: lit.sky.night.clamp(0.0, 1.0),
            clouds: lit.sky.clouds,
            fog: lit.sky.fog.max(0.0),
            eye_world: [wrap(lit.eye[0]), lit.eye[1] as f32, wrap(lit.eye[2]), 0.0],
            dome: gpu.read_index(self.dome)?,
            lamps: gpu.read_index(lamps)?,
            cells: gpu.read_index(cells)?,
            cell_lamps: gpu.read_index(cell_lamps)?,
        };
        let mut bytes = Vec::with_capacity(Scene::BYTES);
        constants.put(&mut bytes);
        let scene = self.scene.write(gpu, "scene", Scene::BYTES, &bytes)?;
        let (first_row, row_step) = if self.frames == 0 { (0, 1) } else { (self.frames % DOME_FRAMES, DOME_FRAMES) };
        self.frames = self.frames.wrapping_add(1);

        let table = graph.import("materials", table);
        let scene = graph.import("scene", scene);
        let lists = [graph.import("lamps", lamps), graph.import("lamp cells", cells)];
        let cell_lamps = graph.import("cell lamps", cell_lamps);
        let mut texture = |name: &str, texture: Texture| graph.import(name, texture);
        let colour = texture("surface colour", targets.colour);
        let extra = texture("surface extra", targets.extra);
        let glow = texture("surface glow", targets.glow);
        let normal = texture("normal", targets.normal[now]);
        let old_normal = texture("normal before", targets.normal[before]);
        let distance = texture("distance", targets.distance[now]);
        let old_distance = texture("distance before", targets.distance[before]);
        let history = texture("shadows", targets.history[now]);
        let old_history = texture("shadows before", targets.history[before]);
        let sun_light = texture("sunlight", targets.sun_light);
        let lamp_light = texture("lamplight", targets.lamp_light);
        let raw = texture("shadow rays", targets.raw);
        let smooth = texture("smooth shadows", targets.smooth);
        let hdr = texture("light", targets.hdr);
        let dome = texture("sky", self.dome);
        let picture = texture("lit picture", targets.picture);
        let sky = self.sky;
        let rows = DOME[1].div_ceil(row_step);
        graph.pass("sky").reads(scene, State::ShaderRead).writes(dome, State::Storage).run(move |pass| {
            let constants = [pass.read_index(scene)?, pass.storage_index(dome)?, first_row, row_step];
            pass.commands.dispatch(sky, &constants, [DOME[0].div_ceil(8), rows.div_ceil(8), 1])
        });
        let groups = [size[0].div_ceil(8), size[1].div_ceil(8), 1];
        let mut add =
            |name: &str, pipeline: Pipeline, reads: &[ResourceId], writes: &[ResourceId], also: &[ResourceId]| {
                add_pass(graph, name, pipeline, groups, reads, writes, also);
            };

        // Each pass is told the resources in the order it names them: what it reads, then what it
        // writes. `also` are those it reaches through `Scene`.
        let reads = [seen.frame, seen.placed, seen.vertices, seen.indices, seen.ids, table, scene];
        let writes = [colour, normal, extra, glow, distance];
        add("surfaces", self.surfaces, &reads, &writes, &[]);

        let also = [lists[0], lists[1], cell_lamps];
        let reads = [seen.frame, scene, distance, normal, colour, extra, traced.scene];
        add("direct light", self.direct, &reads, &[sun_light, lamp_light, raw], &also);

        // The smoothing passes share their list of constants with `direct`.
        let none = seen.frame;
        let reads = [
            seen.frame,
            scene,
            distance,
            normal,
            none,
            none,
            none,
            none,
            none,
            raw,
            seen.motion,
            old_distance,
            old_normal,
            old_history,
        ];
        add("shadows over time", self.temporal, &reads, &[history], &[]);
        let reads =
            [seen.frame, scene, distance, normal, none, none, none, none, none, none, none, none, none, none, history];
        add("shadows over space", self.filter, &reads, &[smooth], &[]);

        let reads = [seen.frame, scene, distance, normal, colour, extra, glow, sun_light, lamp_light, smooth, dome];
        add("composite", self.composite, &reads, &[hdr], &[]);
        add("tone", self.tone, &[hdr], &[picture], &[]);
        Ok(picture)
    }
}

/// A place along an axis, kept small enough to be exact on the card.
fn wrap(metres: f64) -> f32 {
    metres.rem_euclid(4096.0) as f32
}

/// One compute pass over the screen. Its constants are the numbers of `reads` and then of
/// `writes`, in order.
fn add_pass(
    graph: &mut Graph<'_>,
    name: &str,
    pipeline: Pipeline,
    groups: [u32; 3],
    reads: &[ResourceId],
    writes: &[ResourceId],
    also: &[ResourceId],
) {
    let (reads, writes) = (reads.to_vec(), writes.to_vec());
    let mut pass = graph.pass(name);
    for &read in reads.iter().filter(|r| !writes.contains(r)).chain(also) {
        pass = pass.reads(read, State::ShaderRead);
    }
    for &write in &writes {
        pass = pass.writes(write, State::Storage);
    }
    pass.run(move |pass| {
        let mut constants = Vec::with_capacity(reads.len() + writes.len());
        for &read in &reads {
            constants.push(pass.read_index(read)?);
        }
        for &write in &writes {
            constants.push(pass.storage_index(write)?);
        }
        pass.commands.dispatch(pipeline, &constants, groups)
    });
}

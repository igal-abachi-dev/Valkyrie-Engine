//! From the visibility buffer to the lit picture: what each pixel's surface is, then the light
//! that falls on it from the sun, the lamps and all round.

use crate::decals::{self, Decal, DecalRow};
use crate::lights::{self, AIR_REACH, CELL, FOG_VOLUMES, FogRow, FogVolume, GRID, Grade, LampRow, Lens, Scene, Sky};
use crate::material::{self, MaterialRow};
use crate::rays::Traced;
use crate::{Graph, Lamp, Material, ResourceId, Seen, ShaderSet, ShaderStruct, Sun, TextureId, TextureKind};
use valkyrie_core::{Error, Result, Vec3};
use valkyrie_gpu::{Buffer, BufferDesc, Category, Format, Gpu, Pipeline, State, Texture, TextureDesc};

/// Columns and rows of the sky's picture, and in how many frames all of it is made again.
const DOME: [u32; 2] = [512, 256];
const DOME_FRAMES: u32 = 8;
/// The cells thick air is lit in, as `air.hlsli` has them, and the thinnest air that is.
const AIR: [u32; 3] = [160, 90, 48];
const THICK_AIR: f32 = 0.001;
/// Half, quarter and so on: the sizes the glow around bright things is made in.
const BLOOMS: usize = 5;

/// The screen-sized textures, two of each that the next frame reads again.
#[derive(Clone, Copy)]
struct Targets {
    colour: Texture,
    extra: Texture,
    glow: Texture,
    normal: [Texture; 2],
    distance: [Texture; 2],
    history: [Texture; 2],
    counts: [Texture; 2],
    sun_light: Texture,
    lamp_light: Texture,
    raw: Texture,
    smooth: Texture,
    /// Half size: this frame's bounced rays, what has been gathered of them over frames, and two
    /// to smooth it between.
    rays: Texture,
    gathered: [Texture; 2],
    blurred: [Texture; 2],
    /// This frame's mirror rays, and what has been gathered of them.
    mirror_rays: Texture,
    mirrored: [Texture; 2],
    /// The light, before it is turned into what a screen shows, as blurred out of focus and as
    /// smeared by movement.
    hdr: Texture,
    smeared: Texture,
    focused: Texture,
    bloom: [Texture; BLOOMS],
    picture: Texture,
    /// What upscaling has gathered, at the size shown; a pixel each without it.
    resolved: [Texture; 2],
}

impl Targets {
    fn all(&self) -> [Texture; 34] {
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
            self.counts[0],
            self.counts[1],
            self.sun_light,
            self.lamp_light,
            self.raw,
            self.smooth,
            self.rays,
            self.gathered[0],
            self.gathered[1],
            self.blurred[0],
            self.blurred[1],
            self.mirror_rays,
            self.mirrored[0],
            self.mirrored[1],
            self.hdr,
            self.smeared,
            self.focused,
            self.bloom[0],
            self.bloom[1],
            self.bloom[2],
            self.bloom[3],
            self.bloom[4],
            self.picture,
            self.resolved[0],
            self.resolved[1],
        ]
    }
}

/// A buffer that grows as what it holds does.
#[derive(Default)]
struct Grown(Option<(Buffer, usize)>);

impl Grown {
    /// Writes `bytes`, a list of parts of `stride` bytes, and gives the buffer.
    fn write(&mut self, gpu: &mut Gpu, name: &str, stride: usize, bytes: &[u8]) -> Result<Buffer> {
        let buffer = self.room(gpu, name, stride, bytes.len() / stride)?;
        if !bytes.is_empty() {
            gpu.write_buffer(buffer, 0, bytes)?;
        }
        Ok(buffer)
    }

    /// The buffer with room for `parts` parts of `stride` bytes.
    fn room(&mut self, gpu: &mut Gpu, name: &str, stride: usize, parts: usize) -> Result<Buffer> {
        let needed = parts.max(1);
        if self.0.is_none_or(|(_, room)| room < needed) {
            if let Some((old, _)) = self.0.take() {
                gpu.destroy_buffer(old)?;
            }
            let room = needed.next_power_of_two();
            let desc = BufferDesc::new(name, (room * stride) as u64, stride as u32);
            self.0 = Some((gpu.create_buffer(&desc)?, room));
        }
        Ok(self.0.expect("made above").0)
    }
}

/// What lights one frame.
pub(crate) struct Lit<'a> {
    pub sun: Sun,
    pub sky: Sky,
    pub lamps: &'a [Lamp],
    pub decals: &'a [Decal],
    pub fog_volumes: &'a [FogVolume],
    pub lens: Lens,
    pub grade: Grade,
    /// Light by the slow way that the fast one is checked against.
    pub reference: bool,
    /// Where the eye is, in m.
    pub eye: [f64; 3],
    /// The instances from this number on are lines and words drawn over the things.
    pub overlay_from: u32,
}

/// The textures of materials, and the passes that light a picture.
pub(crate) struct Shading {
    surfaces: Pipeline,
    direct: Pipeline,
    temporal: Pipeline,
    filter: Pipeline,
    composite: Pipeline,
    reference: Pipeline,
    composite_reference: Pipeline,
    sum: Grown,
    bounce: Pipeline,
    bounce_temporal: Pipeline,
    bounce_blur: Pipeline,
    mirror: Pipeline,
    mirror_temporal: Pipeline,
    see_through: Pipeline,
    sky: Pipeline,
    air_light: Pipeline,
    air_sum: Pipeline,
    /// The cells of this frame and the last, and their sums from the eye outwards.
    air_cells: [Grown; 2],
    air_sums: Grown,
    /// The number of the last frame that lit the air, whose cells can be blended with.
    air_frame: Option<u32>,
    tone: Pipeline,
    upscale: Pipeline,
    meter_sum: Pipeline,
    meter_adapt: Pipeline,
    bloom_down: Pipeline,
    bloom_up: Pipeline,
    motion_blur: Pipeline,
    focus_blur: Pipeline,
    /// The meter's sum and the eye's exposure, kept from frame to frame.
    meter: Grown,
    exposure: Grown,
    dome: Texture,
    textures: Vec<Texture>,
    materials: Grown,
    scene: Grown,
    lamps: Grown,
    volumes: Grown,
    cells: Grown,
    cell_lamps: Grown,
    decals: Grown,
    decal_cells: Grown,
    decal_list: Grown,
    targets: Option<(Targets, [u32; 5])>,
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
            reference: shaders.compute(gpu, "reference light", "bounce.hlsl", "reference")?,
            composite_reference: shaders.compute(gpu, "reference picture", "composite.hlsl", "composite_reference")?,
            see_through: shaders.compute(gpu, "see through", "clear.hlsl", "see_through")?,
            sum: Grown::default(),
            bounce: shaders.compute(gpu, "bounced rays", "bounce.hlsl", "bounce")?,
            bounce_temporal: shaders.compute(gpu, "bounce over time", "bounce.hlsl", "bounce_temporal")?,
            bounce_blur: shaders.compute(gpu, "bounce over space", "bounce.hlsl", "bounce_blur")?,
            mirror: shaders.compute(gpu, "mirror rays", "bounce.hlsl", "mirror")?,
            mirror_temporal: shaders.compute(gpu, "mirrors over time", "bounce.hlsl", "mirror_temporal")?,
            sky: shaders.compute(gpu, "sky", "sky.hlsl", "sky")?,
            air_light: shaders.compute(gpu, "air light", "air.hlsl", "air_light")?,
            air_sum: shaders.compute(gpu, "air sum", "air.hlsl", "air_sum")?,
            air_cells: Default::default(),
            air_sums: Grown::default(),
            air_frame: None,
            tone: shaders.compute(gpu, "tone", "tone.hlsl", "tone")?,
            upscale: shaders.compute(gpu, "upscale", "upscale.hlsl", "upscale")?,
            meter_sum: shaders.compute(gpu, "meter", "post.hlsl", "meter_sum")?,
            meter_adapt: shaders.compute(gpu, "eye", "post.hlsl", "meter_adapt")?,
            bloom_down: shaders.compute(gpu, "glow down", "post.hlsl", "bloom_down")?,
            bloom_up: shaders.compute(gpu, "glow up", "post.hlsl", "bloom_up")?,
            motion_blur: shaders.compute(gpu, "motion blur", "post.hlsl", "motion_blur")?,
            focus_blur: shaders.compute(gpu, "focus blur", "post.hlsl", "focus_blur")?,
            meter: Grown::default(),
            exposure: Grown::default(),
            dome: gpu.create_texture(&TextureDesc::new("sky", DOME[0], DOME[1], Format::Rgba16Float).storage())?,
            textures: Vec::new(),
            materials: Grown::default(),
            scene: Grown::default(),
            lamps: Grown::default(),
            volumes: Grown::default(),
            cells: Grown::default(),
            cell_lamps: Grown::default(),
            decals: Grown::default(),
            decal_cells: Grown::default(),
            decal_list: Grown::default(),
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
        self.air_frame = None;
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

    /// Where shaders find each texture, in the order of their IDs.
    pub(crate) fn texture_indices(&self, gpu: &Gpu) -> Result<Vec<u32>> {
        self.textures.iter().map(|&texture| gpu.read_index(texture)).collect()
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
                wet: m.wet,
                opacity: m.opacity,
                feather: u32::from(m.feather),
            }
            .put(&mut bytes);
        }
        Ok(bytes)
    }

    /// The textures for light worked out at `size` and shown at `shown`, gathered over frames to
    /// that size if `upscale`.
    fn resize(&mut self, gpu: &mut Gpu, size: [u32; 2], shown: [u32; 2], upscale: bool) -> Result<Targets> {
        let key = [size[0], size[1], shown[0], shown[1], u32::from(upscale)];
        if let Some((targets, of)) = self.targets {
            if of == key {
                return Ok(targets);
            }
            self.targets = None;
            for texture in targets.all() {
                gpu.destroy_texture(texture)?;
            }
        }
        self.forget();
        let mut sized = |name: &str, format, size: [u32; 2]| {
            gpu.create_texture(&TextureDesc::new(name, size[0], size[1], format).storage())
        };
        let half = [size[0].div_ceil(2), size[1].div_ceil(2)];
        let mut bloom = Vec::with_capacity(BLOOMS);
        for level in 0..BLOOMS {
            let of = [(shown[0] >> (level + 1)).max(1), (shown[1] >> (level + 1)).max(1)];
            bloom.push(sized("glow", Format::Rgba16Float, of)?);
        }
        let gathering = if upscale { shown } else { [1, 1] };
        let resolved = [
            sized("upscaled", Format::Rgba16Float, gathering)?,
            sized("other upscaled", Format::Rgba16Float, gathering)?,
        ];
        let smeared = sized("smeared light", Format::Rgba16Float, shown)?;
        let focused = sized("focused light", Format::Rgba16Float, shown)?;
        let picture = sized("lit picture", Format::Rgba8, shown)?;
        let bloom: [Texture; BLOOMS] = std::array::from_fn(|i| bloom[i]);
        let light = Format::Rgba16Float;
        let rays = sized("bounced rays", light, half)?;
        let gathered = [sized("bounce", light, half)?, sized("other bounce", light, half)?];
        let blurred = [sized("smooth bounce", light, half)?, sized("other smooth bounce", light, half)?];
        let mut make = |name: &str, format| sized(name, format, size);
        let targets = Targets {
            colour: make("surface colour", Format::Rgba8)?,
            extra: make("surface extra", Format::Rgba8)?,
            glow: make("surface glow", Format::Rgba16Float)?,
            normal: [make("normal", Format::R32Uint)?, make("other normal", Format::R32Uint)?],
            distance: [make("distance", Format::R32Float)?, make("other distance", Format::R32Float)?],
            history: [make("shadows", Format::Rgba16Float)?, make("other shadows", Format::Rgba16Float)?],
            counts: [make("shadow frames", Format::R32Float)?, make("other shadow frames", Format::R32Float)?],
            sun_light: make("sunlight", Format::Rgba16Float)?,
            lamp_light: make("lamplight", Format::Rgba16Float)?,
            raw: make("shadow rays", Format::Rgba16Float)?,
            smooth: make("smooth shadows", Format::Rgba16Float)?,
            rays,
            gathered,
            blurred,
            mirror_rays: make("mirror rays", Format::Rgba16Float)?,
            mirrored: [make("mirrors", Format::Rgba16Float)?, make("other mirrors", Format::Rgba16Float)?],
            hdr: make("light", Format::Rgba16Float)?,
            smeared,
            focused,
            bloom,
            picture,
            resolved,
        };
        self.targets = Some((targets, key));
        Ok(targets)
    }

    /// Adds the passes from the light to what the screen shows: the eye settles, movement
    /// smears, bright things glow, and the curve of the screen is put on.
    fn end(&self, graph: &mut Graph<'_>, e: &Ending, lens: Lens, first: bool, size: [u32; 2], jitter_moved: [f32; 2]) {
        let scene = e.scene;
        let groups = |of: [u32; 2]| [of[0].div_ceil(8), of[1].div_ceil(8), 1];
        let thousandths = |v: f32| (v.clamp(0.0, 1.0) * 1000.0) as u32;
        let fixed = lens.exposure.map_or(0, |v| v.clamp(0.01, 100.0).to_bits());
        let (pipeline, adapt) = (self.meter_sum, self.meter_adapt);
        let (hdr, meter, exposure) = (e.hdr, e.meter, e.exposure);
        graph.pass("meter").reads(hdr, State::ShaderRead).writes(meter, State::Storage).run(move |pass| {
            let constants = [pass.read_index(hdr)?, 0, pass.storage_index(meter)?];
            pass.commands.dispatch(pipeline, &constants, [8, 5, 1])
        });
        let jump = u32::from(first);
        graph.pass("eye").writes(meter, State::Storage).writes(exposure, State::Storage).run(move |pass| {
            let constants = [0, pass.storage_index(exposure)?, pass.storage_index(meter)?, fixed, jump];
            pass.commands.dispatch(adapt, &constants, [1, 1, 1])
        });

        let mut light = e.hdr;
        if lens.focus > 0.0 && lens.defocus > 0.0 {
            let (from, distance, into, pipeline) = (light, e.distance, e.focused, self.focus_blur);
            let (focus, amount) = (lens.focus.to_bits(), thousandths(lens.defocus));
            let pass = graph.pass("focus blur").reads(from, State::ShaderRead).reads(distance, State::ShaderRead);
            pass.writes(into, State::Storage).run(move |pass| {
                let (from, into, distance) =
                    (pass.read_index(from)?, pass.storage_index(into)?, pass.read_index(distance)?);
                let constants = [from, into, distance, amount, focus];
                pass.commands.dispatch(pipeline, &constants, groups(size))
            });
            light = e.focused;
        }
        if lens.motion_blur > 0.0 {
            let (from, motion, into, pipeline) = (light, e.motion, e.smeared, self.motion_blur);
            let amount = thousandths(lens.motion_blur);
            let pass = graph.pass("motion blur").reads(from, State::ShaderRead).reads(motion, State::ShaderRead);
            pass.writes(into, State::Storage).run(move |pass| {
                let [across, down] = jitter_moved.map(f32::to_bits);
                let (from, into, motion) =
                    (pass.read_index(from)?, pass.storage_index(into)?, pass.read_index(motion)?);
                let constants = [from, into, motion, amount, across, down];
                pass.commands.dispatch(pipeline, &constants, groups(size))
            });
            light = e.smeared;
        }

        let of = |level: usize| [(size[0] >> (level + 1)).max(1), (size[1] >> (level + 1)).max(1)];
        for level in 0..BLOOMS {
            let from = if level == 0 { light } else { e.bloom[level - 1] };
            let (into, pipeline) = (e.bloom[level], self.bloom_down);
            add_pass(graph, "glow down", pipeline, groups(of(level)), &[from], &[into], &[], &[]);
        }
        for level in (0..BLOOMS - 1).rev() {
            let (from, into, pipeline) = (e.bloom[level + 1], e.bloom[level], self.bloom_up);
            add_pass(graph, "glow up", pipeline, groups(of(level)), &[from], &[into], &[], &[]);
        }
        let (bloom, picture, pipeline) = (e.bloom[0], e.picture, self.tone);
        let share = thousandths(lens.bloom);
        let pass = graph.pass("tone").reads(light, State::ShaderRead).reads(bloom, State::ShaderRead);
        let pass = pass.reads(scene, State::ShaderRead).reads(exposure, State::ShaderRead);
        pass.writes(picture, State::Storage).run(move |pass| {
            let constants = [
                pass.read_index(light)?,
                pass.read_index(bloom)?,
                pass.read_index(exposure)?,
                share,
                pass.read_index(scene)?,
                pass.storage_index(picture)?,
            ];
            pass.commands.dispatch(pipeline, &constants, groups(size))
        });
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
        shown: [u32; 2],
        upscale: Option<[f32; 2]>,
    ) -> Result<ResourceId> {
        let rows = self.rows(gpu, materials)?;
        let table = self.materials.write(gpu, "materials", MaterialRow::BYTES, &rows)?;
        let targets = self.resize(gpu, size, shown, upscale.is_some())?;
        let (now, before) = ((self.frames & 1) as usize, (self.frames & 1 ^ 1) as usize);

        let grid = lights::grid(lit.lamps, lit.eye);
        let mut bytes = Vec::with_capacity(grid.lamps.len() * LampRow::BYTES);
        grid.lamps.iter().for_each(|l| l.put(&mut bytes));
        let lamps = self.lamps.write(gpu, "lamps", LampRow::BYTES, &bytes)?;
        let words = |list: &[u32]| list.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<u8>>();
        let cells = self.cells.write(gpu, "lamp cells", 8, &words(grid.cells.as_flattened()))?;
        let cell_lamps = self.cell_lamps.write(gpu, "cell lamps", 4, &words(&grid.list))?;
        let mut laid = decals::grid(lit.decals, lit.eye);
        for (row, map) in laid.rows.iter_mut().zip(&laid.maps) {
            if let Some(id) = map {
                let Some(&texture) = self.textures.get(id.0 as usize) else {
                    let message = "a decal names a texture that this renderer does not have";
                    return Err(Error::new("render.bad_material", message, "use the IDs `add_texture` gave"));
                };
                row.map = gpu.read_index(texture)?;
            }
        }
        let mut bytes = Vec::with_capacity(laid.rows.len() * DecalRow::BYTES);
        laid.rows.iter().for_each(|d| d.put(&mut bytes));
        let decal_rows = self.decals.write(gpu, "decals", DecalRow::BYTES, &bytes)?;
        let decal_cells = self.decal_cells.write(gpu, "decal cells", 8, &words(laid.cells.as_flattened()))?;
        let decal_list = self.decal_list.write(gpu, "decal list", 4, &words(&laid.list))?;

        // Banks of fog, the nearest first, as far as there is room for them. How near is how far
        // to the bank and not to its middle, or a large one that holds the eye would give way to
        // small ones near by.
        let short = |v: &FogVolume| {
            let away = (0..3).map(|i| (v.position[i] - lit.eye[i]).powi(2)).sum::<f64>().sqrt();
            let radius = v.half.iter().map(|h| f64::from(h * h)).sum::<f64>().sqrt();
            (away - radius).max(0.0)
        };
        let mut nearest: Vec<&FogVolume> =
            lit.fog_volumes.iter().filter(|v| v.density > 0.0 && short(v) < AIR_REACH).collect();
        // Those equally near keep the order they came in.
        nearest.sort_by(|a, b| short(a).total_cmp(&short(b)));
        nearest.truncate(FOG_VOLUMES);
        let mut bytes = Vec::with_capacity(nearest.len() * FogRow::BYTES);
        nearest.iter().for_each(|v| v.row(lit.eye).put(&mut bytes));
        let volume_count = nearest.len() as u32;
        let volumes = self.volumes.write(gpu, "fog volumes", FogRow::BYTES, &bytes)?;

        let cells_of_air = (AIR[0] * AIR[1] * AIR[2]) as usize;
        let thick = lit.sky.fog > THICK_AIR || volume_count > 0;
        let air = match thick {
            true => Some([
                self.air_cells[now].room(gpu, "air cells", 16, cells_of_air)?,
                self.air_cells[before].room(gpu, "air cells before", 16, cells_of_air)?,
                self.air_sums.room(gpu, "air sums", 16, cells_of_air)?,
            ]),
            false => None,
        };
        let air_has_before = air.is_some() && self.air_frame.is_some_and(|f| f.wrapping_add(1) == self.frames);

        let sun = Vec3::from_array(lit.sun.towards).normalize_or_zero();
        let wide = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
        let half = GRID as f32 * CELL * 0.5;
        let ([lift, gamma, gain, tint], contrast) = lit.grade.rows();
        let constants = Scene {
            sun_towards: wide(sun.to_array(), lit.sun.softness.max(0.0)),
            sun_colour: wide(lit.sun.colour, 0.0),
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
            decal_grid: {
                let half = decals::GRID as f32 * decals::CELL * 0.5;
                [-half, -half, decals::CELL, decals::GRID as f32]
            },
            decals: gpu.read_index(decal_rows)?,
            decal_cells: gpu.read_index(decal_cells)?,
            decal_list: gpu.read_index(decal_list)?,
            decal_count: laid.rows.len() as u32,
            bands: lit.grade.drawn()[0],
            outline: lit.grade.drawn()[1],
            overlay_from: lit.overlay_from,
            air: match air {
                Some(air) => gpu.read_index(air[2])?,
                None => u32::MAX,
            },
            volumes: gpu.read_index(volumes)?,
            volume_count,
            lift,
            gamma,
            gain,
            tint,
            contrast,
            graded: u32::from(!lit.grade.is_neutral()),
            wetness: lit.sky.wetness.clamp(0.0, 1.0),
            puddles: lit.sky.puddles.clamp(0.0, 1.0),
            rain: lit.sky.rain.clamp(0.0, 1.0),
            emitters: traced.emitter_index,
            emitter_count: traced.emitter_count,
            holes: [seen.holes[0], seen.holes[1], seen.holes[2], traced.first_index],
        };
        let mut bytes = Vec::with_capacity(Scene::BYTES);
        constants.put(&mut bytes);
        let scene = self.scene.write(gpu, "scene", Scene::BYTES, &bytes)?;
        let number = self.frames;
        if air.is_some() {
            self.air_frame = Some(number);
        }
        let sum = match lit.reference {
            true => Some(self.sum.room(gpu, "reference sum", 16, (size[0] * size[1]) as usize)?),
            false => None,
        };
        let (first_row, row_step) = if self.frames == 0 { (0, 1) } else { (self.frames % DOME_FRAMES, DOME_FRAMES) };
        self.frames = self.frames.wrapping_add(1);

        let table = graph.import("materials", table);
        let scene = graph.import("scene", scene);
        let lists = [graph.import("lamps", lamps), graph.import("lamp cells", cells)];
        let cell_lamps = graph.import("cell lamps", cell_lamps);
        let volumes = graph.import("fog volumes", volumes);
        let laid = [
            graph.import("decals", decal_rows),
            graph.import("decal cells", decal_cells),
            graph.import("decal list", decal_list),
        ];
        let air = air.map(|[cells, before, sums]| {
            [graph.import("air cells", cells), graph.import("air cells before", before), graph.import("air sums", sums)]
        });
        let meter = graph.import("meter", self.meter.room(gpu, "meter", 4, 2)?);
        let exposure = graph.import("exposure", self.exposure.room(gpu, "exposure", 4, 1)?);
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
        let counts = texture("shadow frames", targets.counts[now]);
        let old_counts = texture("shadow frames before", targets.counts[before]);
        let raw = texture("shadow rays", targets.raw);
        let smooth = texture("smooth shadows", targets.smooth);
        let rays = texture("bounced rays", targets.rays);
        let gathered = texture("bounce", targets.gathered[now]);
        let old_gathered = texture("bounce before", targets.gathered[before]);
        let blurred =
            [texture("smooth bounce", targets.blurred[0]), texture("other smooth bounce", targets.blurred[1])];
        let mirror_rays = texture("mirror rays", targets.mirror_rays);
        let mirrored = texture("mirrors", targets.mirrored[now]);
        let old_mirrored = texture("mirrors before", targets.mirrored[before]);
        let hdr = texture("light", targets.hdr);
        let dome = texture("sky", self.dome);
        let picture = texture("lit picture", targets.picture);
        let smeared = texture("smeared light", targets.smeared);
        let focused = texture("focused light", targets.focused);
        let bloom = std::array::from_fn(|i| texture("glow", targets.bloom[i]));
        let sky = self.sky;
        let rows = DOME[1].div_ceil(row_step);
        graph.pass("sky").reads(scene, State::ShaderRead).writes(dome, State::Storage).run(move |pass| {
            let constants = [pass.read_index(scene)?, pass.storage_index(dome)?, first_row, row_step];
            pass.commands.dispatch(sky, &constants, [DOME[0].div_ceil(8), rows.div_ceil(8), 1])
        });
        let groups = [size[0].div_ceil(8), size[1].div_ceil(8), 1];
        // What is shown is made from what upscaling gathers, at the size shown.
        let resolved = upscale.map(|_| {
            let into = graph.import("upscaled", targets.resolved[now]);
            (into, graph.import("upscaled before", targets.resolved[before]))
        });
        let ending = Ending {
            hdr: resolved.map_or(hdr, |r| r.0),
            picture,
            smeared,
            focused,
            distance,
            bloom,
            meter,
            exposure,
            motion: seen.motion,
            scene,
        };
        let halves = [size[0].div_ceil(2).div_ceil(8), size[1].div_ceil(2).div_ceil(8), 1];
        let mut add =
            |name: &str, pipeline: Pipeline, reads: &[ResourceId], writes: &[ResourceId], also: &[ResourceId]| {
                add_pass(graph, name, pipeline, groups, reads, writes, also, &[]);
            };

        // Each pass is told the resources in the order it names them: what it reads, then what it
        // writes. `also` are those it reaches through `Scene`.
        let reads = [seen.frame, seen.placed, seen.vertices, seen.indices, seen.ids, table, scene, traced.scene];
        let writes = [colour, normal, extra, glow, distance];
        add("surfaces", self.surfaces, &reads, &writes, &laid);

        // Its rays look into cut-outs, which takes what says where their holes are.
        let cut = [seen.placed, seen.vertices, seen.indices, traced.first];
        let also = [&[lists[0], lists[1], cell_lamps][..], &cut].concat();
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
            old_counts,
        ];
        add("shadows over time", self.temporal, &reads, &[history, counts], &[]);
        let reads = [
            seen.frame, scene, distance, normal, none, none, none, none, none, none, none, none, none, none, none,
            history, counts,
        ];
        add("shadows over space", self.filter, &reads, &[smooth], &[]);

        // The bounce passes share one list of constants: the frame, what is at each pixel and what
        // rays need, then this frame's rays, what was gathered before and what is written.
        let none = seen.frame;
        let shared = [
            seen.frame,
            scene,
            distance,
            normal,
            colour,
            extra,
            seen.motion,
            old_distance,
            old_normal,
            traced.scene,
            seen.placed,
            seen.vertices,
            seen.indices,
            traced.first,
            table,
            dome,
        ];
        let with = |more: &[ResourceId]| [shared.as_slice(), more].concat();
        let gathering = [traced.scene, lists[0], lists[1], cell_lamps, traced.emitters];
        if let Some([cells, cells_before, sums]) = air {
            let reads = [seen.frame, scene, traced.scene, cells_before];
            let groups = [AIR[0].div_ceil(8), AIR[1].div_ceil(8), AIR[2]];
            let also = [&[lists[0], lists[1], cell_lamps, dome, volumes][..], &cut].concat();
            let has_before = [u32::from(air_has_before)];
            add_pass(graph, "air light", self.air_light, groups, &reads, &[cells], &also, &has_before);
            let groups = [AIR[0].div_ceil(8), AIR[1].div_ceil(8), 1];
            add_pass(graph, "air sum", self.air_sum, groups, &[seen.frame, scene, cells], &[sums], &[], &[]);
        }
        let clear_reads = [
            seen.frame,
            scene,
            distance,
            traced.scene,
            seen.placed,
            seen.vertices,
            seen.indices,
            traced.first,
            table,
            dome,
        ];
        // What the picture is put together from reaches the sums through the scene.
        let airy: Vec<ResourceId> = air.iter().map(|a| a[2]).collect();
        if let Some(sum) = sum {
            let sum = graph.import("reference sum", sum);
            let reads = with(&[none, glow]);
            add_pass(graph, "reference light", self.reference, groups, &reads, &[sum], &gathering, &[number]);
            let reads = [seen.frame, scene, distance, normal, colour, extra, glow, none, none, none, dome, sum, none];
            add_pass(graph, "reference picture", self.composite_reference, groups, &reads, &[hdr], &airy, &[]);
            if traced.see_through {
                let pipeline = self.see_through;
                // It reads the lamps of each place and the sums of the air.
                let waits: Vec<ResourceId> = gathering.iter().chain(&airy).copied().collect();
                add_pass(graph, "see through", pipeline, groups, &clear_reads, &[hdr], &waits, &[]);
            }
            self.end(graph, &ending, lit.lens, number == 0, size, [0.0; 2]);
            return Ok(picture);
        }
        add_pass(graph, "bounced rays", self.bounce, halves, &shared, &[rays], &gathering, &[]);
        let reads = with(&[rays, old_gathered]);
        add_pass(graph, "bounce over time", self.bounce_temporal, halves, &reads, &[gathered], &[], &[]);
        // Smoothed three times, each over a wider ring.
        for (step, (from, into)) in
            [(1, (gathered, blurred[0])), (2, (blurred[0], blurred[1])), (4, (blurred[1], blurred[0]))]
        {
            let reads = with(&[none, from]);
            add_pass(graph, "bounce over space", self.bounce_blur, halves, &reads, &[into], &[], &[step]);
        }
        add_pass(graph, "mirror rays", self.mirror, groups, &shared, &[mirror_rays], &gathering, &[]);
        let reads = with(&[mirror_rays, old_mirrored]);
        add_pass(graph, "mirrors over time", self.mirror_temporal, groups, &reads, &[mirrored], &[], &[]);

        let reads = [
            seen.frame, scene, distance, normal, colour, extra, glow, sun_light, lamp_light, smooth, dome, blurred[0],
            mirrored,
        ];
        add_pass(graph, "composite", self.composite, groups, &reads, &[hdr], &airy, &[]);
        if traced.see_through {
            let pipeline = self.see_through;
            // It reads the lamps of each place and the sums of the air.
            let waits: Vec<ResourceId> = gathering.iter().chain(&airy).copied().collect();
            add_pass(graph, "see through", pipeline, groups, &clear_reads, &[hdr], &waits, &[]);
        }
        if let Some((into, old)) = resolved {
            let reads = [seen.frame, hdr, seen.motion, old, distance, old_distance];
            let has_before = [u32::from(number > 0)];
            let groups = [shown[0].div_ceil(8), shown[1].div_ceil(8), 1];
            add_pass(graph, "upscale", self.upscale, groups, &reads, &[into], &[], &has_before);
        }
        let jitter_moved = upscale.unwrap_or_default();
        self.end(graph, &ending, lit.lens, number == 0, shown, jitter_moved);
        Ok(picture)
    }
}

/// What the passes after the light is put together work on.
struct Ending {
    hdr: ResourceId,
    smeared: ResourceId,
    focused: ResourceId,
    distance: ResourceId,
    bloom: [ResourceId; BLOOMS],
    meter: ResourceId,
    exposure: ResourceId,
    motion: ResourceId,
    picture: ResourceId,
    scene: ResourceId,
}

/// A place along an axis, kept small enough to be exact on the card.
fn wrap(metres: f64) -> f32 {
    metres.rem_euclid(4096.0) as f32
}

/// One compute pass over the screen. Its constants are the numbers of `reads`, then of
/// `writes`, then `numbers`, in order. `also` are resources it reaches without a constant.
fn add_pass(
    graph: &mut Graph<'_>,
    name: &str,
    pipeline: Pipeline,
    groups: [u32; 3],
    reads: &[ResourceId],
    writes: &[ResourceId],
    also: &[ResourceId],
    numbers: &[u32],
) {
    let (reads, writes, numbers) = (reads.to_vec(), writes.to_vec(), numbers.to_vec());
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
        constants.extend(&numbers);
        pass.commands.dispatch(pipeline, &constants, groups)
    });
}

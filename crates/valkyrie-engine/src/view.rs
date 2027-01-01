//! What a thing looks like and where the game's eye is, and copying both out of the World for
//! drawing. Real meshes and materials replace [`Model`] with the asset tools of milestone 7.

use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::f32::consts::TAU;
use valkyrie_core::{DecalShape, Drawing, Hasher64, Mark, Mat3, Quat, Result, StableId, Vec3};
use valkyrie_ecs::{Component, DRAWN_LINES, World};
use valkyrie_render::{self as render, Camera, Lamp, Line, Note, Shape, Sky, Snapshot, Sun, Thing};
use valkyrie_scene::GlobalTransform;

/// How an entity with a `Transform` looks.
///
/// ```
/// let model = valkyrie_engine::Model::default();
/// assert_eq!(model.size, [1.0; 3]);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Model {
    /// 0 a box, 1 a ball, 2 an upright cylinder, 3 a level square.
    #[field(units = "1", min = 0.0, max = 3.0)]
    pub shape: u32,
    /// Along the entity's own axes, before its scale.
    #[field(units = "m")]
    pub size: [f32; 3],
    /// Red, green and blue.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub colour: [f32; 3],
}

impl Default for Model {
    fn default() -> Self {
        Model { shape: 0, size: [1.0; 3], colour: [0.8; 3] }
    }
}

/// What a [`Model`] is made of, beside its colour. Without one it is a plain matt surface.
///
/// ```
/// let chalk = valkyrie_engine::Material::default();
/// assert_eq!((chalk.roughness, chalk.metal, chalk.glow), (0.8, 0.0, [0.0; 3]));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Material {
    /// How spread out its reflections are: 0.02 a mirror, 1 chalk.
    #[field(units = "1", min = 0.02, max = 1.0)]
    pub roughness: f32,
    /// 0 for what is not metal, 1 for metal.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub metal: f32,
    /// Light it gives off: red, green and blue; 1 is as bright as a white wall in the sun.
    #[field(units = "1", min = 0.0, max = 1000.0)]
    pub glow: [f32; 3],
    /// How much colour and glow differ from one such thing to the next: windows of a street,
    /// each with `vary` 0.5, are up to half as bright again or half as dim.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub vary: f32,
    /// Water: how high its waves are. 0 is not water. The model's colour is that of the deep;
    /// where something lies close below the surface, it foams.
    #[field(units = "m", min = 0.0, max = 2.0)]
    pub waves: f32,
    /// How wet it is, roof or no roof: darker and smoother, under a clear film.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub wet: f32,
    /// How much of what is behind it hides: 1 is solid; a car window is about 0.3. Below 1 the
    /// thing tints and reflects, casts no shadow, and a lit picture names what is behind it.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub opacity: f32,
}

impl Default for Material {
    fn default() -> Self {
        Material { roughness: 0.8, metal: 0.0, glow: [0.0; 3], vary: 0.0, waves: 0.0, wet: 0.0, opacity: 1.0 }
    }
}

/// A lamp: light that shines from the entity's place, all round or in a cone along the entity's
/// own north (-z). A torch that is a child of a hand or a camera follows it.
///
/// ```
/// let lamp = valkyrie_engine::Light::default();
/// assert_eq!((lamp.strength, lamp.reach), (8.0, 15.0));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Light {
    /// Red, green and blue of its light.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub colour: [f32; 3],
    /// How bright a white wall 1 m away is; 1 is as bright as the sun makes it.
    #[field(units = "1", min = 0.0, max = 10000.0)]
    pub strength: f32,
    /// How far its light goes.
    #[field(units = "m", min = 0.1, max = 100.0)]
    pub reach: f32,
    /// The radius of what glows: larger makes softer shadows.
    #[field(units = "m", min = 0.0, max = 5.0)]
    pub size: f32,
    /// The width of its cone from edge to edge: 360 shines all round.
    #[field(units = "deg", min = 1.0, max = 360.0)]
    pub cone: f32,
    /// How much of the cone's half width fades out towards the edge.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub soft: f32,
    /// How much of its light it can lose at a moment, changing twelve times a second, as a bad
    /// tube or a flame does. The same tick gives the same light.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub flicker: f32,
    /// The seconds of one slow swell from full to dark and back. 0: steady.
    #[field(units = "s", min = 0.0, max = 600.0)]
    pub pulse: f32,
    /// The seconds of one full turn of the cone about the upright line. 0: it stands still.
    #[field(units = "s", min = 0.0, max = 600.0)]
    pub sweep: f32,
}

impl Default for Light {
    fn default() -> Self {
        Light {
            colour: [1.0, 0.83, 0.6],
            strength: 8.0,
            reach: 15.0,
            size: 0.1,
            cone: 360.0,
            soft: 0.2,
            flicker: 0.0,
            pulse: 0.0,
            sweep: 0.0,
        }
    }
}

/// A bank of fog in a box or a ball, which the sun and lamps light. The entity's `Transform`
/// places, turns and sizes it. Of those within 128 m of the eye, the 32 nearest are drawn. It is
/// for show: nothing in the game feels it.
///
/// ```
/// let bank = valkyrie_engine::FogVolume::default();
/// assert_eq!((bank.round, bank.density), (false, 0.1));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct FogVolume {
    /// Half its width, height and depth, before the `Transform`'s scale.
    #[field(units = "m", min = 0.0, max = 1000.0)]
    pub half: [f32; 3],
    /// A ball squeezed to those halves instead of a box.
    pub round: bool,
    /// The share of light lost in each m of it, above what the air has there.
    #[field(units = "1/m", min = 0.0, max = 10.0)]
    pub density: f32,
    /// The share of red, green and blue light it scatters on.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub colour: [f32; 3],
    /// How far in from its edge it takes to be as thick as inside.
    #[field(units = "m", min = 0.0, max = 100.0)]
    pub soft: f32,
    /// How uneven it is; the unevenness drifts slowly, the same way at the same tick.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub churn: f32,
}

impl Default for FogVolume {
    fn default() -> Self {
        let of = render::FogVolume::default();
        FogVolume {
            half: of.half,
            round: of.round,
            density: of.density,
            colour: of.colour,
            soft: of.soft,
            churn: of.churn,
        }
    }
}

/// The time of day and the weather. Of several, the one with the lowest ID counts; without one
/// it is a little after ten in the morning for good.
///
/// ```
/// let day = valkyrie_engine::Daylight::default();
/// assert_eq!((day.hour, day.day_minutes), (10.0, 0.0));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Daylight {
    /// The hour at tick 0: the sun rises at 6, is highest at 12 and sets at 18.
    #[field(units = "h", min = 0.0, max = 24.0)]
    pub hour: f32,
    /// How many minutes of play a whole day takes. 0: the sun stands still.
    #[field(units = "min", min = 0.0, max = 100000.0)]
    pub day_minutes: f32,
    /// How much of the sky clouds cover.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub clouds: f32,
    /// The share of light the air takes in each metre near the ground: 0.0002 a clear day.
    #[field(units = "1/m", min = 0.0, max = 0.1)]
    pub fog: f32,
    /// How wet the weather has made what the sky can see. What has a roof over it stays dry.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub wetness: f32,
    /// How much of the level ground under the sky stands under water.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub puddles: f32,
    /// How hard it rains on the puddles: it rings them. Falling drops are not drawn.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub rain: f32,
}

impl Default for Daylight {
    fn default() -> Self {
        Daylight { hour: 10.0, day_minutes: 0.0, clouds: 0.3, fog: 0.0002, wetness: 0.0, puddles: 0.0, rain: 0.0 }
    }
}

/// The colour and feel a place gives the picture. With no `reach` it holds everywhere; with one,
/// it holds within that far of the entity's place and fades out over `soft` beyond, by where the
/// game's eye is. Those that hold everywhere are laid on first, then the local ones, each in the
/// order of their IDs; a later one takes over by its share. Everything at its default changes
/// nothing.
///
/// ```
/// let grade = valkyrie_engine::Grade::default();
/// assert_eq!((grade.saturation, grade.vignette, grade.reach), (1.0, 0.0, 0.0));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Grade {
    /// Added to the dark and fading out towards white.
    #[field(units = "1", min = -0.5, max = 0.5)]
    pub lift: [f32; 3],
    /// Bends the middle tones: above 1 lighter, below 1 darker.
    #[field(units = "1", min = 0.2, max = 5.0)]
    pub gamma: [f32; 3],
    /// The bright end multiplied.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub gain: [f32; 3],
    /// The light of the scene multiplied before it is made into a picture: white balance.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub tint: [f32; 3],
    /// 0 is grey, 1 as it is.
    #[field(units = "1", min = 0.0, max = 2.0)]
    pub saturation: f32,
    /// How far tones are pushed from a middle grey; 1 as it is.
    #[field(units = "1", min = 0.0, max = 2.0)]
    pub contrast: f32,
    /// How much the corners darken.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub vignette: f32,
    /// How much the picture crawls with grain.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub grain: f32,
    /// How far red and blue part towards the edges.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub fringe: f32,
    /// A cartoon's flat light: its steps are this many stops apart. 0: the light stays smooth.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub bands: f32,
    /// A cartoon's dark lines, this many pixels wide. 0: none.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub outline: f32,
    /// How far from its place it holds; 0: everywhere.
    #[field(units = "m", min = 0.0)]
    pub reach: f32,
    /// Over how far it fades out beyond `reach`.
    #[field(units = "m", min = 0.0)]
    pub soft: f32,
}

impl Default for Grade {
    fn default() -> Self {
        let plain = render::Grade::default();
        Grade {
            lift: plain.lift,
            gamma: plain.gamma,
            gain: plain.gain,
            tint: plain.tint,
            saturation: plain.saturation,
            contrast: plain.contrast,
            vignette: plain.vignette,
            grain: plain.grain,
            fringe: plain.fringe,
            bands: plain.bands,
            outline: plain.outline,
            reach: 0.0,
            soft: 2.0,
        }
    }
}

/// What the eye or the camera does to the light. Of several, the one with the lowest ID counts.
///
/// ```
/// let lens = valkyrie_engine::Lens::default();
/// assert_eq!((lens.exposure, lens.motion_blur), (0.0, 0.0));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Lens {
    /// What the light is multiplied by. 0: it follows how bright the place is.
    #[field(units = "1", min = 0.0, max = 100.0)]
    pub exposure: f32,
    /// How much of a frame's movement a moving thing smears over. 0: nothing smears.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub motion_blur: f32,
    /// How much of the light spreads into a glow around bright things. 0: none does.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub bloom: f32,
    /// How far ahead things are sharp. 0: everything is.
    #[field(units = "m", min = 0.0)]
    pub focus: f32,
    /// How blurred what is nearer or farther than `focus` gets. 0: not at all.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub defocus: f32,
}

impl Default for Lens {
    fn default() -> Self {
        Lens { exposure: 0.0, motion_blur: 0.0, bloom: 0.04, focus: 0.0, defocus: 0.0 }
    }
}

/// The game's eye: at the entity's place, looking along its own north (-z). Of several, the one
/// with the highest priority counts, and of equals the one with the lowest ID.
///
/// ```
/// assert_eq!(valkyrie_engine::Viewpoint::default().fov_degrees, 74.0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Viewpoint {
    /// The angle it sees from left to right.
    #[field(units = "deg", min = 1.0, max = 170.0)]
    pub fov_degrees: f32,
    /// Raise it above the other eyes to cut to this one.
    #[field(units = "1")]
    pub priority: i32,
}

impl Default for Viewpoint {
    fn default() -> Self {
        Viewpoint { fov_degrees: 74.0, priority: 0 }
    }
}

/// The most letters of words one picture draws over the World.
const LETTERS: usize = 4_000;
/// Segments of a drawn circle.
const ROUND: u32 = 24;
/// How thick a patch is drawn, and how far its middle is off the surface, in m.
const PATCH_THICK: f32 = 0.004;
const PATCH_LIFT: f32 = 0.004;

/// Turns drawings into the lines and words of a snapshot, and says how many lines and words were
/// left out for want of room.
pub(crate) fn add_drawings(snapshot: &mut Snapshot, drawings: &[Drawing]) -> u64 {
    let mut left_out = 0;
    let mut letters: usize = snapshot.notes.iter().map(|n| n.text.chars().count()).sum();
    // A line drawn again in the same place takes the new colour, as paint over paint does: of
    // two at one depth the card would keep the first.
    let ends = |from: [f64; 3], to: [f64; 3]| [from.map(f64::to_bits), to.map(f64::to_bits)];
    let mut drawn: BTreeMap<_, usize> =
        snapshot.lines.iter().enumerate().map(|(n, l)| (ends(l.from, l.to), n)).collect();
    for drawing in drawings {
        let colour = drawing.colour;
        let mut line = |from: [f64; 3], to: [f64; 3]| {
            if let Some(&same) = drawn.get(&ends(from, to)) {
                snapshot.lines[same].colour = colour;
            } else if snapshot.lines.len() < DRAWN_LINES {
                drawn.insert(ends(from, to), snapshot.lines.len());
                snapshot.lines.push(Line { from, to, colour });
            } else {
                left_out += 1;
            }
        };
        let plus = |at: [f64; 3], by: Vec3| [0, 1, 2].map(|i| at[i] + f64::from(by[i]));
        match &drawing.mark {
            Mark::Line { from, to } => line(*from, *to),
            Mark::Box { centre, half, turn } => {
                let turn = Quat::from_array(*turn).normalize();
                let corner = |n: u32| {
                    let sign = |bit: u32| if n & bit == 0 { -1.0 } else { 1.0 };
                    plus(*centre, turn * (Vec3::from_array(*half) * Vec3::new(sign(1), sign(2), sign(4))))
                };
                // Two corners share an edge when they differ along one axis.
                for n in 0..8 {
                    for axis in [1, 2, 4] {
                        if n & axis == 0 {
                            line(corner(n), corner(n | axis));
                        }
                    }
                }
            }
            Mark::Sphere { centre, radius } => {
                for (one, other) in [(Vec3::X, Vec3::Y), (Vec3::Y, Vec3::Z), (Vec3::Z, Vec3::X)] {
                    let at = |n: u32| {
                        let angle = n as f32 * std::f32::consts::TAU / ROUND as f32;
                        plus(*centre, (one * angle.cos() + other * angle.sin()) * *radius)
                    };
                    (0..ROUND).for_each(|n| line(at(n), at(n + 1)));
                }
            }
            Mark::Patch { from, to, normal, width, cover } => {
                if let Some(strip) = patch(*from, *to, Vec3::from_array(*normal), *width, *cover, colour) {
                    snapshot.things.push(strip);
                }
            }
            Mark::Decal { at, normal, size, turn, shape, cover } => {
                if let Some(laid) = decal(*at, Vec3::from_array(*normal), *size, *turn, *shape, *cover, colour) {
                    snapshot.decals.push(laid);
                }
            }
            Mark::Text { at, text } => {
                let count = text.chars().count().min(80);
                if letters + count <= LETTERS {
                    letters += count;
                    snapshot.notes.push(Note { at: *at, text: text.clone(), colour });
                } else {
                    left_out += 1;
                }
            }
        }
    }
    // Drawing tells things apart by walking two snapshots in the order of their names, and the
    // names of patches fall anywhere among those of entities.
    snapshot.things.sort_unstable_by_key(|t| t.id);
    snapshot.things.dedup_by_key(|t| t.id);
    left_out
}

/// Copies what drawing needs out of the World as it is, to hand to another thread. The World is
/// not changed.
///
/// ```
/// use valkyrie_engine::{Engine, Settings, snapshot};
///
/// let mut engine = Engine::start(Settings::default(), std::sync::Arc::new(valkyrie_engine::Empty))?;
/// assert!(snapshot(engine.world_mut())?.things.is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn snapshot(world: &mut World) -> Result<Snapshot> {
    Ok(snapshot_and_left_out(world)?.0)
}

/// [`snapshot`], and how many drawings are not in it for want of room.
pub(crate) fn snapshot_and_left_out(world: &mut World) -> Result<(Snapshot, u64)> {
    let mut things = Vec::new();
    world.query::<(StableId, &GlobalTransform, &Model)>()?.for_each_page(|(ids, places, models)| {
        for ((id, place), model) in ids.iter().zip(places).zip(models) {
            let shape = [Shape::Box, Shape::Ball, Shape::Cylinder, Shape::Plane];
            things.push(Thing {
                id: id.get(),
                shape: shape.get(model.shape as usize).copied().unwrap_or_default(),
                position: place.position,
                rotation: Quat::from_array(place.rotation),
                scale: Vec3::from_array(place.scale) * Vec3::from_array(model.size),
                colour: model.colour.map(|c| if c.is_finite() { c.clamp(0.0, 1.0) } else { 0.0 }),
                ..Thing::default()
            });
        }
    });
    // Pages are in the order of their history, not of the IDs.
    things.sort_unstable_by_key(|t| t.id);
    let mut materials_of = world.query::<(StableId, &Material)>()?;
    materials_of.for_each_page(|(ids, materials)| {
        for (id, material) in ids.iter().zip(materials) {
            if let Ok(at) = things.binary_search_by_key(&id.get(), |t| t.id) {
                let Material { roughness, metal, glow, vary, waves, wet, opacity } = *material;
                things[at].material = render::Material {
                    roughness: within(roughness, 0.02, 1.0),
                    metal: within(metal, 0.0, 1.0),
                    glow: glow.map(|g| within(g, 0.0, 1000.0)),
                    vary: within(vary, 0.0, 1.0),
                    waves: within(waves, 0.0, 2.0),
                    wet: within(wet, 0.0, 1.0),
                    opacity: within(opacity, 0.0, 1.0),
                    ..render::Material::default()
                };
            }
        }
    });

    let mut eyes: Vec<((Reverse<i32>, StableId), Camera)> = Vec::new();
    world.query::<(StableId, &GlobalTransform, &Viewpoint)>()?.for_each_page(|(ids, places, views)| {
        for ((id, place), view) in ids.iter().zip(places).zip(views) {
            let forward = Quat::from_array(place.rotation) * Vec3::NEG_Z;
            let camera = Camera { position: place.position, forward, fov_degrees: view.fov_degrees, near: 0.1 };
            eyes.push(((Reverse(view.priority), *id), camera));
        }
    });
    let chosen = eyes.iter().min_by_key(|(order, _)| *order);
    let camera = chosen.map(|(_, camera)| *camera);
    let eye = chosen.map_or(0, |((_, id), _)| id.get());
    let lamps = lamps(world)?;
    let fog_volumes = fog_volumes(world)?;
    let (sun, sky) = heavens(world)?;
    let tick = world.clock().tick().0;
    let lens = lens(world)?;
    let grade = grade(world, camera.map(|c| c.position))?;
    let rest = Snapshot::default();
    let mut snapshot = Snapshot { tick, camera, eye, things, sun, sky, lamps, fog_volumes, lens, grade, ..rest };
    let left_out = world.drawings().dropped() + add_drawings(&mut snapshot, world.drawings().items());
    Ok((snapshot, left_out))
}

/// The renderer's form of a decal mark, its own y along the surface's normal.
fn decal(
    at: [f64; 3],
    normal: Vec3,
    size: f32,
    turn: f32,
    shape: DecalShape,
    cover: f32,
    colour: [f32; 3],
) -> Option<render::Decal> {
    let up = normal.try_normalize()?;
    // Any direction along the surface will do to start from: `turn` says the rest.
    let aside = if up.y.abs() < 0.9 { up.cross(Vec3::Y) } else { up.cross(Vec3::Z) }.try_normalize()?;
    let right = aside * turn.cos() + up.cross(aside) * turn.sin();
    let size = within(size, 0.01, 20.0);
    Some(render::Decal {
        position: at,
        rotation: Quat::from_mat3(Mat3::from_cols(right, up, right.cross(up))),
        size: [size, (size * 0.5).max(0.1), size],
        colour: colour.map(|c| c.clamp(0.0, 1.0)),
        cover: within(cover, 0.0, 1.0),
        roughness: None,
        shape,
        map: None,
    })
}

/// A patch is drawn as a sheet a few millimetres thick, just off the surface it lies on. Its
/// name is made from where it lies, so it keeps it from tick to tick. Like the IDs of entities
/// it is one of 2^64, so that the two meeting is not to be expected.
fn patch(from: [f64; 3], to: [f64; 3], normal: Vec3, width: f32, cover: f32, colour: [f32; 3]) -> Option<Thing> {
    let along = Vec3::from_array([0, 1, 2].map(|i| (to[i] - from[i]) as f32));
    let up = normal.try_normalize()?;
    let flat = along - up * along.dot(up);
    let ahead = flat.try_normalize()?;
    let right = up.cross(ahead);
    let mut name = Hasher64::new();
    from.iter().chain(&to).for_each(|v| name.write_u64(v.to_bits()));
    let lift = f64::from(PATCH_LIFT);
    Some(Thing {
        id: name.finish(),
        shape: Shape::Box,
        position: std::array::from_fn(|i| (from[i] + to[i]) / 2.0 + f64::from(up[i]) * lift),
        rotation: Quat::from_mat3(Mat3::from_cols(right, up, ahead)),
        scale: Vec3::new(width.clamp(0.01, 5.0), PATCH_THICK, flat.length()),
        colour: colour.map(|c| c.clamp(0.0, 1.0)),
        material: render::Material {
            roughness: 0.9,
            opacity: within(cover, 0.0, 1.0),
            feather: cover < 1.0,
            ..render::Material::default()
        },
    })
}

/// A scene file can hold any number; what is drawn stays in range.
fn within(v: f32, low: f32, high: f32) -> f32 {
    if v.is_finite() { v.clamp(low, high) } else { low }
}

/// What the World says about the camera, or what a camera does when it says nothing.
/// The grade where the game's eye is: every `Grade` that reaches there, laid one over the other.
/// Without an eye only those that hold everywhere count.
fn grade(world: &mut World, eye: Option<[f64; 3]>) -> Result<render::Grade> {
    let mut all: Vec<(bool, StableId, Grade)> = Vec::new();
    world.query::<(StableId, &Grade)>()?.for_each_page(|(ids, grades)| {
        all.extend(ids.iter().zip(grades).map(|(id, grade)| (grade.reach > 0.0, *id, *grade)));
    });
    all.sort_by_key(|(local, id, _)| (*local, *id));
    let mut made = render::Grade::default();
    for (local, id, grade) in all {
        let share = if local {
            let place = world.entity(id).and_then(|e| world.get::<GlobalTransform>(e));
            let (Some(place), Some(eye)) = (place, eye) else { continue };
            let away = (0..3).map(|i| (place.position[i] - eye[i]).powi(2)).sum::<f64>().sqrt() as f32;
            let beyond = away - grade.reach;
            if grade.soft > 0.0 { (1.0 - beyond / grade.soft).clamp(0.0, 1.0) } else { f32::from(beyond <= 0.0) }
        } else {
            1.0
        };
        if share <= 0.0 {
            continue;
        }
        let one = |from: f32, to: f32| from + (to - from) * share;
        let three = |from: [f32; 3], to: [f32; 3]| [0, 1, 2].map(|i| one(from[i], to[i]));
        made = render::Grade {
            lift: three(made.lift, grade.lift),
            gamma: three(made.gamma, grade.gamma),
            gain: three(made.gain, grade.gain),
            tint: three(made.tint, grade.tint),
            saturation: one(made.saturation, grade.saturation),
            contrast: one(made.contrast, grade.contrast),
            vignette: one(made.vignette, grade.vignette),
            grain: one(made.grain, grade.grain),
            fringe: one(made.fringe, grade.fringe),
            bands: one(made.bands, grade.bands),
            outline: one(made.outline, grade.outline),
        };
    }
    Ok(made)
}

fn lens(world: &mut World) -> Result<render::Lens> {
    let mut found: Option<(StableId, Lens)> = None;
    world.query::<(StableId, &Lens)>()?.for_each_page(|(ids, lenses)| {
        for (id, lens) in ids.iter().zip(lenses) {
            if found.is_none_or(|(first, _)| *id < first) {
                found = Some((*id, *lens));
            }
        }
    });
    let lens = found.map_or_else(Lens::default, |(_, lens)| lens);
    let share = |value| within(value, 0.0, 1.0);
    let exposure = within(lens.exposure, 0.0, 100.0);
    let exposure = (exposure > 0.0).then_some(exposure);
    let focus = within(lens.focus, 0.0, 100_000.0);
    let (motion_blur, bloom, defocus) = (share(lens.motion_blur), share(lens.bloom), share(lens.defocus));
    Ok(render::Lens { exposure, motion_blur, bloom, focus, defocus })
}

/// How often a flickering lamp changes, in changes a second.
const FLICKERS: f64 = 12.0;

/// How much of its light a flickering lamp keeps at one moment: a different amount for each lamp
/// and each moment, mostly near all of it.
fn flickered(id: StableId, moment: u64, depth: f32) -> f32 {
    let mut hash = Hasher64::new();
    hash.write_u64(id.get());
    hash.write_u64(moment);
    let share = (hash.finish() >> 40) as f32 / (1u32 << 24) as f32;
    1.0 - depth * share * share
}

/// The fog volumes of the World, in the order of their IDs.
fn fog_volumes(world: &mut World) -> Result<Vec<render::FogVolume>> {
    let mut found = Vec::new();
    world.query::<(StableId, &GlobalTransform, &FogVolume)>()?.for_each_page(|(ids, places, volumes)| {
        for ((id, place), volume) in ids.iter().zip(places).zip(volumes) {
            let half = std::array::from_fn(|i| within(volume.half[i] * place.scale[i].abs(), 0.0, 1000.0));
            let bank = render::FogVolume {
                position: place.position,
                rotation: Quat::from_array(place.rotation),
                half,
                round: volume.round,
                density: within(volume.density, 0.0, 10.0),
                colour: volume.colour.map(|c| within(c, 0.0, 1.0)),
                soft: within(volume.soft, 0.0, 100.0),
                churn: within(volume.churn, 0.0, 1.0),
                seed: (id.get() ^ (id.get() >> 32)) as u32,
            };
            found.push((*id, bank));
        }
    });
    found.sort_unstable_by_key(|(id, _)| *id);
    Ok(found.into_iter().map(|(_, bank)| bank).collect())
}

/// The lamps of the World, in the order of their IDs.
fn lamps(world: &mut World) -> Result<Vec<Lamp>> {
    let seconds = world.clock().tick().0 as f64 * f64::from(world.clock().step_seconds());
    let mut lamps = Vec::new();
    world.query::<(StableId, &GlobalTransform, &Light)>()?.for_each_page(|(ids, places, lights)| {
        for ((id, place), light) in ids.iter().zip(places).zip(lights) {
            let mut strength = within(light.strength, 0.0, 10_000.0);
            let flicker = within(light.flicker, 0.0, 1.0);
            if flicker > 0.0 {
                strength *= flickered(*id, (seconds * FLICKERS) as u64, flicker);
            }
            // The share of a turn or a swell that has passed, in f64 so that it stays smooth.
            let round = |period: f32| {
                let period = f64::from(within(period, 0.0, 600.0));
                if period > 0.0 { (seconds / period).fract() as f32 } else { 0.0 }
            };
            strength *= 0.5 + 0.5 * (round(light.pulse) * TAU).cos();
            let turn = Quat::from_rotation_y(round(light.sweep) * TAU);
            let aim = turn * (Quat::from_array(place.rotation) * Vec3::NEG_Z);
            let lamp = Lamp {
                position: place.position,
                colour: light.colour.map(|c| within(c, 0.0, 1.0)),
                strength,
                reach: within(light.reach, 0.1, 100.0),
                size: within(light.size, 0.0, 5.0),
                aim: aim.to_array(),
                cone: if light.cone.is_finite() { light.cone.clamp(1.0, 360.0) } else { 360.0 },
                soft: within(light.soft, 0.0, 1.0),
            };
            lamps.push((*id, lamp));
        }
    });
    lamps.sort_unstable_by_key(|(id, _)| *id);
    Ok(lamps.into_iter().map(|(_, lamp)| lamp).collect())
}

/// Where the sun stands and what the sky is like at this tick.
fn heavens(world: &mut World) -> Result<(Sun, Sky)> {
    let mut days: Vec<(StableId, Daylight)> = Vec::new();
    world.query::<(StableId, &Daylight)>()?.for_each_page(|(ids, of)| {
        days.extend(ids.iter().copied().zip(of.iter().copied()));
    });
    let day = days.into_iter().min_by_key(|(id, _)| *id).map(|(_, day)| day).unwrap_or_default();
    // In f64, so that the sun still moves smoothly after days of play.
    let seconds = world.clock().tick().0 as f64 * f64::from(world.clock().step_seconds());
    let minutes = f64::from(within(day.day_minutes, 0.0, 100_000.0));
    let passed = if minutes > 0.0 { seconds / (minutes * 60.0) * 24.0 } else { 0.0 };
    let hour = (f64::from(within(day.hour, 0.0, 24.0)) + passed).rem_euclid(24.0);
    let (sun, night) = render::daylight(hour as f32);
    // Clouds and waves start again after an hour and more, rather than lose their smoothness.
    let sky = Sky {
        night,
        clouds: within(day.clouds, 0.0, 1.0),
        fog: within(day.fog, 0.0, 0.1),
        seconds: (seconds % 4096.0) as f32,
        wetness: within(day.wetness, 0.0, 1.0),
        puddles: within(day.puddles, 0.0, 1.0),
        rain: within(day.rain, 0.0, 1.0),
    };
    Ok((sun, sky))
}

#[cfg(test)]
mod material_tests {
    use super::*;

    #[test]
    fn a_thing_is_made_of_what_its_entity_says_within_range() {
        let mut world = World::new(0);
        world.register::<GlobalTransform>().unwrap();
        world.register::<Model>().unwrap();
        world.register::<Material>().unwrap();
        world.register::<Viewpoint>().unwrap();
        let plain = world.spawn((GlobalTransform::default(), Model::default())).unwrap();
        let glow = [0.0, 5000.0, f32::NAN];
        let gold = Material { roughness: 0.3, metal: 1.0, glow, vary: 0.5, waves: 9.0, wet: 0.0, opacity: 1.0 };
        let shiny = world.spawn((GlobalTransform::default(), Model::default(), gold)).unwrap();
        let things = snapshot(&mut world).unwrap().things;
        let of = |e| things.iter().find(|t| Some(t.id) == world.id(e).map(StableId::get)).unwrap().material;
        assert_eq!(of(plain), render::Material::default());
        let made = of(shiny);
        assert_eq!((made.roughness, made.metal, made.glow, made.vary), (0.3, 1.0, [0.0, 1000.0, 0.0], 0.5));
        made.check().unwrap();
        assert_eq!(made.waves, 2.0);
    }

    #[test]
    fn lamps_and_the_time_of_day_are_what_the_world_says() {
        let mut world = World::new(0);
        world.register::<GlobalTransform>().unwrap();
        world.register::<Model>().unwrap();
        world.register::<Material>().unwrap();
        world.register::<Viewpoint>().unwrap();
        world.register::<Light>().unwrap();
        world.register::<Daylight>().unwrap();
        world.register::<Lens>().unwrap();
        let bare = snapshot(&mut world).unwrap();
        assert!(bare.lamps.is_empty() && bare.sun.towards[0] > 0.0 && bare.sky.night == 0.0);

        let place = GlobalTransform { position: [3.0, 4.0, 5.0], ..GlobalTransform::default() };
        world.spawn((place, Light { reach: 500.0, ..Light::default() })).unwrap();
        // A day of one minute, from noon: after half a minute of ticks it is midnight.
        world.spawn((Daylight { hour: 12.0, day_minutes: 1.0, ..Daylight::default() },)).unwrap();
        let noon = snapshot(&mut world).unwrap();
        assert_eq!((noon.lamps.len(), noon.lamps[0].position, noon.lamps[0].reach), (1, [3.0, 4.0, 5.0], 100.0));
        assert_eq!(noon.sky.night, 0.0);
        // A lens that says nothing follows the place; 0 also means that.
        assert_eq!((noon.lens.exposure, noon.lens.motion_blur), (None, 0.0));
        world.spawn((Lens { exposure: 2.0, motion_blur: 7.0, bloom: f32::NAN, ..Lens::default() },)).unwrap();
        let set = snapshot(&mut world).unwrap().lens;
        assert_eq!((set.exposure, set.motion_blur, set.bloom), (Some(2.0), 1.0, 0.0));
        for _ in 0..30 * world.clock().rate() {
            world.clock_mut().complete_tick();
        }
        let midnight = snapshot(&mut world).unwrap();
        assert_eq!(midnight.sky.night, 1.0);
        assert!((midnight.sky.seconds - 30.0).abs() < 0.01);
    }

    #[test]
    fn a_fog_volume_takes_its_place_and_size_from_the_transform() {
        let mut world = World::new(1);
        world.register::<GlobalTransform>().unwrap();
        world.register::<Model>().unwrap();
        world.register::<Material>().unwrap();
        world.register::<Viewpoint>().unwrap();
        world.register::<Light>().unwrap();
        world.register::<FogVolume>().unwrap();
        world.register::<Daylight>().unwrap();
        world.register::<Lens>().unwrap();
        let place = GlobalTransform { position: [2.0, 1.0, -5.0], scale: [2.0, 1.0, -3.0], ..Default::default() };
        world.spawn((place, FogVolume { density: 50.0, ..FogVolume::default() })).unwrap();

        let banks = snapshot(&mut world).unwrap().fog_volumes;
        assert_eq!(banks.len(), 1);
        assert_eq!((banks[0].position, banks[0].half), ([2.0, 1.0, -5.0], [6.0, 1.0, 9.0]));
        assert_eq!(banks[0].density, 10.0, "kept in range");
    }

    #[test]
    fn a_lamp_aims_flickers_swells_and_turns_by_the_tick() {
        let mut world = World::new(1);
        world.register::<GlobalTransform>().unwrap();
        world.register::<Model>().unwrap();
        world.register::<Material>().unwrap();
        world.register::<Viewpoint>().unwrap();
        world.register::<Light>().unwrap();
        world.register::<Daylight>().unwrap();
        world.register::<Lens>().unwrap();
        // Turned a quarter to the left, so that its north is the world's west.
        let turned = Quat::from_rotation_y(std::f32::consts::FRAC_PI_2).to_array();
        let place = GlobalTransform { rotation: turned, ..GlobalTransform::default() };
        let torch = Light { cone: 40.0, flicker: 0.8, ..Light::default() };
        world.spawn((place, torch)).unwrap();
        world.spawn((place, Light { pulse: 2.0, ..Light::default() })).unwrap();
        world.spawn((place, Light { sweep: 4.0, cone: 40.0, ..Light::default() })).unwrap();

        let first = snapshot(&mut world).unwrap().lamps;
        assert_eq!((first[0].cone, first[0].soft), (40.0, 0.2));
        assert!((Vec3::from_array(first[0].aim) - Vec3::NEG_X).length() < 1e-5, "{:?}", first[0].aim);
        assert_eq!(first[1].strength, 8.0, "a swell starts full");
        assert_eq!(snapshot(&mut world).unwrap().lamps, first, "the same tick, the same light");

        let mut flickered = Vec::new();
        for _ in 0..world.clock().rate() {
            world.clock_mut().complete_tick();
            flickered.push(snapshot(&mut world).unwrap().lamps[0].strength);
        }
        assert!(flickered.iter().all(|s| (1.5..=8.0).contains(s)), "{flickered:?}");
        assert!(flickered.iter().any(|&s| s < 6.0) && flickered.iter().any(|&s| s > 7.0), "{flickered:?}");

        // After one second, half a swell and a quarter of a turn.
        let later = snapshot(&mut world).unwrap().lamps;
        assert!(later[1].strength < 0.01, "{}", later[1].strength);
        assert!((Vec3::from_array(later[2].aim) - Vec3::Z).length() < 1e-3, "{:?}", later[2].aim);
    }

    #[test]
    fn grades_blend_by_where_the_eye_is() {
        let mut world = World::new(1);
        world.register::<GlobalTransform>().unwrap();
        world.register::<Grade>().unwrap();
        // A cellar 10 m to the east: no colour, fading in over its last 4 m.
        let cellar = Grade { saturation: 0.0, reach: 2.0, soft: 4.0, ..Grade::default() };
        let place = GlobalTransform { position: [10.0, 0.0, 0.0], ..GlobalTransform::default() };
        world.spawn((place, cellar)).unwrap();
        // Spawned after it, and still laid on first: it holds everywhere.
        world.spawn((GlobalTransform::default(), Grade { saturation: 0.8, ..Grade::default() })).unwrap();
        let mut saturation = |eye: Option<[f64; 3]>| grade(&mut world, eye).unwrap().saturation;
        assert_eq!(saturation(Some([0.0; 3])), 0.8, "outside");
        assert_eq!(saturation(Some([9.0, 0.0, 0.0])), 0.0, "inside");
        assert!((saturation(Some([6.0, 0.0, 0.0])) - 0.4).abs() < 1e-6, "half way through the fade");
        assert_eq!(saturation(None), 0.8, "without an eye no place counts");
    }

    #[test]
    fn a_world_without_grades_changes_nothing() {
        let mut world = World::new(1);
        world.register::<Grade>().unwrap();
        assert!(grade(&mut world, Some([0.0; 3])).unwrap().is_neutral());
        world.spawn((Grade::default(),)).unwrap();
        assert!(grade(&mut world, Some([0.0; 3])).unwrap().is_neutral());
    }

    #[test]
    fn a_decal_mark_lies_along_its_surface() {
        let mark = Mark::Decal {
            at: [1.0, 2.0, 3.0],
            normal: [0.0, 0.0, -2.0],
            size: 0.4,
            turn: 0.7,
            shape: DecalShape::Splat,
            cover: 3.0,
        };
        let flat =
            Mark::Decal { at: [0.0; 3], normal: [0.0; 3], size: 1.0, turn: 0.0, shape: DecalShape::Round, cover: 1.0 };
        let drawn = |mark| Drawing { mark, colour: [1.0, 0.0, 0.0], ticks: 1 };
        let mut snapshot = Snapshot::default();
        assert_eq!(add_drawings(&mut snapshot, &[drawn(mark), drawn(flat)]), 0);
        // One with no way to face is left out.
        let [laid] = snapshot.decals.as_slice() else { panic!("one decal") };
        assert!((laid.rotation * Vec3::Y - Vec3::new(0.0, 0.0, -1.0)).length() < 1e-5);
        assert_eq!((laid.position, laid.size, laid.cover), ([1.0, 2.0, 3.0], [0.4, 0.2, 0.4], 1.0));
    }
}

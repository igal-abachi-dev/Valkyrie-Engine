//! What a thing looks like and where the game's eye is, and copying both out of the World for
//! drawing. Real meshes and materials replace [`Model`] with the asset tools of milestone 7.

use std::collections::BTreeMap;
use valkyrie_core::{Drawing, Mark, Quat, Result, StableId, Vec3};
use valkyrie_ecs::{Component, DRAWN_LINES, World};
use valkyrie_render::{self as render, Camera, Line, Note, Shape, Snapshot, Thing};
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
}

impl Default for Material {
    fn default() -> Self {
        Material { roughness: 0.8, metal: 0.0, glow: [0.0; 3], vary: 0.0 }
    }
}

/// The game's eye: at the entity's place, looking along its own north (-z). Of several, the one
/// with the lowest ID counts.
///
/// ```
/// assert_eq!(valkyrie_engine::Viewpoint::default().fov_degrees, 74.0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Viewpoint {
    /// The angle it sees from left to right.
    #[field(units = "deg", min = 1.0, max = 170.0)]
    pub fov_degrees: f32,
}

impl Default for Viewpoint {
    fn default() -> Self {
        Viewpoint { fov_degrees: 74.0 }
    }
}

/// The most letters of words one picture draws over the World.
const LETTERS: usize = 4_000;
/// Segments of a drawn circle.
const ROUND: u32 = 24;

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
    world.query::<(StableId, &Material)>()?.for_each_page(|(ids, materials)| {
        for (id, material) in ids.iter().zip(materials) {
            if let Ok(at) = things.binary_search_by_key(&id.get(), |t| t.id) {
                let Material { roughness, metal, glow, vary } = *material;
                // A scene file can hold any number; what is drawn stays in range.
                let within = |v: f32, low: f32, high: f32| if v.is_finite() { v.clamp(low, high) } else { low };
                things[at].material = render::Material {
                    roughness: within(roughness, 0.02, 1.0),
                    metal: within(metal, 0.0, 1.0),
                    glow: glow.map(|g| within(g, 0.0, 1000.0)),
                    vary: within(vary, 0.0, 1.0),
                    ..render::Material::default()
                };
            }
        }
    });

    let mut eyes: Vec<(StableId, Camera)> = Vec::new();
    world.query::<(StableId, &GlobalTransform, &Viewpoint)>()?.for_each_page(|(ids, places, views)| {
        for ((id, place), view) in ids.iter().zip(places).zip(views) {
            let forward = Quat::from_array(place.rotation) * Vec3::NEG_Z;
            let camera = Camera { position: place.position, forward, fov_degrees: view.fov_degrees, near: 0.1 };
            eyes.push((*id, camera));
        }
    });
    let camera = eyes.iter().min_by_key(|(id, _)| *id).map(|(_, camera)| *camera);
    let mut snapshot = Snapshot { tick: world.clock().tick().0, camera, things, ..Snapshot::default() };
    let left_out = world.drawings().dropped() + add_drawings(&mut snapshot, world.drawings().items());
    Ok((snapshot, left_out))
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
        let gold = Material { roughness: 0.3, metal: 1.0, glow: [0.0, 5000.0, f32::NAN], vary: 0.5 };
        let shiny = world.spawn((GlobalTransform::default(), Model::default(), gold)).unwrap();
        let things = snapshot(&mut world).unwrap().things;
        let of = |e| things.iter().find(|t| Some(t.id) == world.id(e).map(StableId::get)).unwrap().material;
        assert_eq!(of(plain), render::Material::default());
        let made = of(shiny);
        assert_eq!((made.roughness, made.metal, made.glow, made.vary), (0.3, 1.0, [0.0, 1000.0, 0.0], 0.5));
        made.check().unwrap();
    }
}

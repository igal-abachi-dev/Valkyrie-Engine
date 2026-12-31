//! What a thing looks like and where the game's eye is, and copying both out of the World for
//! drawing. Real meshes and materials replace [`Model`] with the asset tools of milestone 7.

use valkyrie_core::{Quat, Result, StableId, Vec3};
use valkyrie_ecs::{Component, World};
use valkyrie_render::{Camera, Shape, Snapshot, Thing};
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
                colour: model.colour,
            });
        }
    });
    // Pages are in the order of their history, not of the IDs.
    things.sort_unstable_by_key(|t| t.id);

    let mut eyes: Vec<(StableId, Camera)> = Vec::new();
    world.query::<(StableId, &GlobalTransform, &Viewpoint)>()?.for_each_page(|(ids, places, views)| {
        for ((id, place), view) in ids.iter().zip(places).zip(views) {
            let forward = Quat::from_array(place.rotation) * Vec3::NEG_Z;
            let camera = Camera { position: place.position, forward, fov_degrees: view.fov_degrees, near: 0.1 };
            eyes.push((*id, camera));
        }
    });
    let camera = eyes.iter().min_by_key(|(id, _)| *id).map(|(_, camera)| *camera);
    Ok(Snapshot { tick: world.clock().tick().0, camera, things })
}

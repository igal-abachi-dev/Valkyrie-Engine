//! Rays that are part of the World, for code that cannot call the physics world itself, such as
//! game code in Wasm: set where to look, and read what was there after the next step.

use crate::query::{self, Ray};
use crate::sync::Cache;
use valkyrie_core::{Quat, Result, StableId, Vec3, WorldPos};
use valkyrie_ecs::{Component, World};
use valkyrie_scene::{Parent, Transform};

/// A ray cast after every physics step from where the entity is, turned with it. Its start
/// is stretched by the entity's `scale` like the rest of it. It passes
/// through the entity's own shape, and through its parent's when it has one.
///
/// ```
/// use valkyrie_physics::RayProbe;
///
/// let ahead = RayProbe::default();
/// assert_eq!((ahead.direction, ahead.max), ([0.0, 0.0, 1.0], 100.0));
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct RayProbe {
    /// Where it starts, from the entity's position, before it is turned.
    #[field(units = "m")]
    pub offset: [f32; 3],
    /// Which way it looks, before it is turned; forward is +z. Any length above 0.
    #[field(units = "1")]
    pub direction: [f32; 3],
    /// How far it looks.
    #[field(units = "m", min = 0.0)]
    pub max: f32,
    /// One bit for each collision layer it sees: bit 3 is layer 3.
    #[field(units = "1")]
    pub layers: u32,
    /// The answer: how far the first thing is, or `max` when there is nothing.
    #[field(units = "m")]
    pub distance: f32,
    /// The answer: what was met, or none.
    pub hit: StableId,
}

impl Default for RayProbe {
    fn default() -> Self {
        RayProbe {
            offset: [0.0; 3],
            direction: [0.0, 0.0, 1.0],
            max: 100.0,
            layers: u32::MAX,
            distance: 100.0,
            hit: StableId::default(),
        }
    }
}

/// The most parents followed, so that a loop of them ends.
const DEPTH: usize = 32;

/// `v` turned by `q`, in 64 bits, since places far from the centre need them.
fn turn(q: Quat, v: [f64; 3]) -> [f64; 3] {
    let [x, y, z, w] = q.to_array().map(f64::from);
    let cross =
        |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let t = cross([x, y, z], v).map(|c| 2.0 * c);
    let u = cross([x, y, z], t);
    std::array::from_fn(|i| v[i] + w * t[i] + u[i])
}

/// Where the point `offset` of the entity is in the world now, and how the entity is turned.
/// The step has just moved the bodies, and the places the scene works out for children are
/// still those of the tick before, so this follows the parents itself.
fn pose(world: &World, mut id: StableId, offset: [f32; 3]) -> (WorldPos, Quat) {
    let (mut at, mut rotation) = (offset.map(f64::from), Quat::IDENTITY);
    for _ in 0..DEPTH {
        let Some(entity) = world.entity(id) else { break };
        let local = world.get::<Transform>(entity).copied().unwrap_or_default();
        let own = Quat::from_array(local.rotation);
        let turned = turn(own, std::array::from_fn(|i| at[i] * f64::from(local.scale[i])));
        at = std::array::from_fn(|i| turned[i] + local.position[i]);
        rotation = own * rotation;
        match world.get::<Parent>(entity) {
            Some(parent) if !parent.entity.is_none() => id = parent.entity,
            _ => break,
        }
    }
    (WorldPos::new(at[0], at[1], at[2]), rotation.normalize())
}

/// Casts every probe and writes its answer; pages whose answers did not change stay as they
/// were.
pub(crate) fn answer(world: &mut World, cache: &mut Cache) -> Result<()> {
    let mut asked: Vec<(StableId, RayProbe)> = Vec::new();
    world.query::<(StableId, &RayProbe)>()?.for_each_page(|(ids, probes)| {
        asked.extend(ids.iter().copied().zip(probes.iter().copied()));
    });
    if asked.is_empty() {
        return Ok(());
    }
    let rays: Vec<Ray> = asked
        .iter()
        .map(|(id, probe)| {
            let (from, rotation) = pose(world, *id, probe.offset);
            let parent = world.entity(*id).and_then(|e| world.get::<Parent>(e)).map(|p| p.entity);
            Ray {
                from,
                direction: (rotation * Vec3::from(probe.direction)).to_array(),
                distance: probe.max,
                ignore: parent.filter(|p| !p.is_none()).unwrap_or(*id),
                layers: probe.layers,
            }
        })
        .collect();
    for ((id, probe), hit) in asked.iter().zip(query::raycasts(cache, &rays)) {
        let (distance, hit) = hit.map_or((probe.max, StableId::default()), |h| (h.distance, h.entity));
        if (distance.to_bits(), hit) == (probe.distance.to_bits(), probe.hit) {
            continue;
        }
        let entity = world.entity(*id).expect("asked a moment ago");
        let stored = world.get_mut::<RayProbe>(entity).expect("asked a moment ago");
        (stored.distance, stored.hit) = (distance, hit);
    }
    Ok(())
}

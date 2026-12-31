//! A small game for physics tests: whatever a test puts in the World, plus the physics systems.

#![allow(dead_code)]

use std::sync::Arc;
use valkyrie_core::{Result, StableId};
use valkyrie_ecs::{Component, Entity, Schedule, World};
use valkyrie_engine::{Engine, Game, Settings};
use valkyrie_physics::{BoxShape, RigidBody, SphereShape, Surface};
use valkyrie_scene::Transform;

type Setup = Box<dyn Fn(&mut World) -> Result<()> + Send + Sync>;

struct Test(Setup);

impl Game for Test {
    fn name(&self) -> &str {
        "physics-test"
    }
    fn register(&self, world: &mut World) -> Result<()> {
        valkyrie_physics::register(world)?;
        (self.0)(world)
    }
    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
    }
}

pub fn engine(threads: usize, setup: impl Fn(&mut World) -> Result<()> + Send + Sync + 'static) -> Engine {
    let settings = Settings { threads, ..Settings::default() };
    Engine::start(settings, Arc::new(Test(Box::new(setup)))).expect("the test world starts")
}

thread_local! {
    static FAR: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Puts the scenes this thread builds from now on that far from the centre along x. `at` adds
/// it and `position` takes it off again, so that a check reads the same numbers either way.
pub fn set_far(distance: f64) {
    FAR.set(distance);
}

/// The distance given to `set_far`, for places that are not set through `at`.
pub fn far() -> f64 {
    FAR.get()
}

pub fn at([x, y, z]: [f64; 3]) -> Transform {
    Transform { position: [x + far(), y, z], ..Transform::default() }
}

pub fn cube(half: [f32; 3]) -> BoxShape {
    BoxShape { half, ..BoxShape::default() }
}

pub fn ball(radius: f32) -> SphereShape {
    SphereShape { radius, ..SphereShape::default() }
}

/// A body without damping, as the spikes measured.
pub fn loose() -> RigidBody {
    RigidBody { angular_damping: 0.0, ..RigidBody::default() }
}

/// Friction 0.5 without bounce, as the spikes measured.
pub fn rough() -> Surface {
    Surface { friction: 0.5, restitution: 0.0 }
}

/// A floor whose top is at height 0.
pub fn floor(world: &mut World) -> Result<Entity> {
    world.spawn((at([0.0, -1.0, 0.0]), cube([500.0, 1.0, 500.0]), rough()))
}

pub fn get<C: Component>(engine: &Engine, entity: Entity) -> C {
    *engine.world().get::<C>(entity).expect("the entity has the component")
}

pub fn id(world: &World, entity: Entity) -> StableId {
    world.id(entity).expect("alive")
}

pub fn position(engine: &Engine, entity: Entity) -> [f64; 3] {
    let [x, y, z] = get::<Transform>(engine, entity).position;
    [x - far(), y, z]
}

pub fn entity(engine: &Engine, id: StableId) -> Entity {
    engine.world().entity(id).expect("still there")
}

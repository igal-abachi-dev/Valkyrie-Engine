//! Physics: bodies, shapes, joints, characters and queries, on PhysX 5 behind a thin C layer.
//!
//! The World owns every value. PhysX holds a copy that is built from the components, brought up
//! to date before game code runs, stepped once a tick, and read back. It can be dropped and
//! built again at any time ([`World::drop_caches`](valkyrie_ecs::World::drop_caches)), which is
//! what a checkpoint does, because PhysX cannot save itself.
//!
//! # Example
//!
//! A thing of several shapes is one body with a shape of its own, and child entities that have a
//! shape and no `RigidBody`: each is one more shape of the body, with its own `Surface` and
//! `CollisionLayers` if it says so. Contacts, triggers and queries name the body. A child with a
//! `Trigger` is a sensor of its own that rides along.
//!
//! ```
//! use std::sync::Arc;
//! use valkyrie_engine::{Engine, Game, Settings};
//! use valkyrie_ecs::{Schedule, World};
//! use valkyrie_physics::{BoxShape, RigidBody};
//! use valkyrie_scene::Transform;
//!
//! struct Drop;
//! impl Game for Drop {
//!     fn name(&self) -> &str {
//!         "drop"
//!     }
//!     fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
//!         valkyrie_physics::register(world)?;
//!         let floor = Transform { position: [0.0, -0.5, 0.0], ..Transform::default() };
//!         world.spawn((floor, BoxShape { half: [10.0, 0.5, 10.0], ..BoxShape::default() }))?;
//!         let high = Transform { position: [0.0, 5.0, 0.0], ..Transform::default() };
//!         world.spawn((high, BoxShape::default(), RigidBody::default()))?;
//!         Ok(())
//!     }
//!     fn systems(&self, schedule: &mut Schedule) {
//!         valkyrie_physics::add_systems(schedule);
//!     }
//! }
//!
//! let mut engine = Engine::start(Settings::default(), Arc::new(Drop))?;
//! engine.step(120)?;
//! let resting = |at: &Transform| (at.position[1] - 0.5).abs() < 0.02;
//! let world = engine.world_mut();
//! let mut found = false;
//! world.query::<(&Transform, &RigidBody)>()?.for_each_page(|(at, _)| found = at.iter().all(resting));
//! assert!(found);
//! # Ok::<(), valkyrie_core::Error>(())
//! ```

// Unsafe code calls PhysX through `ffi`; each use says why it is sound.
#![allow(unsafe_code)]

pub mod breakable;
pub mod camera;
mod character;
mod components;
mod drive;
mod events;
mod ffi;
mod joints;
mod probe;
mod query;
mod scene;
mod sync;
pub mod traversal;
mod views;

pub use components::{
    BoxShape, CapsuleShape, Character, CharacterControl, CharacterMotion, CharacterState, CollisionLayers, GravityArea,
    HeightFieldShape, HullShape, Impulse, LockedAxes, MassProperties, MeshShape, PhysicsArea, RigidBody, Sleep,
    SphereShape, Surface, Trigger, Velocity,
};
pub use drive::{Driver, Driving, GroundHit, Motion, Sweep, SweepShape, add_driver};
pub use events::{Contact, JointBroke, TriggerEvent};
pub use joints::{BallJoint, DistanceJoint, HingeJoint, Joint, JointSpring, Ragdoll, SliderJoint};
pub use probe::RayProbe;
pub use query::{Hit, Probe, Ray};

use std::collections::BTreeMap;
use std::sync::Mutex;
use valkyrie_core::{Hasher64, Result, StableId, WorldPos};
use valkyrie_ecs::{Events, Resource, Schedule, World};
use valkyrie_engine::{InStage, Stage};

/// The physics world of a [`World`], for game code to ask questions of. It is a cache: a copy
/// of the World starts with an empty one.
///
/// Answers are as of the start of the tick: what commands changed before it is included, what
/// this tick's game systems changed is not.
///
/// ```
/// use valkyrie_physics::{Physics, Ray};
///
/// // Before the first step there is nothing to hit.
/// assert_eq!(Physics::default().raycasts(&[Ray::default()]), [None]);
/// ```
#[derive(Default)]
pub struct Physics {
    cache: Mutex<Option<Box<sync::Cache>>>,
    /// By name, so that their order does not depend on who registered first.
    drivers: BTreeMap<&'static str, Driver>,
}

impl Clone for Physics {
    fn clone(&self) -> Self {
        Physics { cache: Mutex::default(), drivers: self.drivers.clone() }
    }
}

impl Resource for Physics {
    const NAME: &'static str = "Physics";

    // Everything that matters is in components.
    fn hash(&self, _: &mut Hasher64) {}

    fn drop_cache(&mut self) -> bool {
        self.cache.get_mut().unwrap_or_else(|e| e.into_inner()).take().is_some()
    }
}

impl Physics {
    fn ask<T>(&self, ask: impl FnOnce(&mut sync::Cache) -> T, otherwise: T) -> T {
        match self.cache.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            Some(cache) => ask(cache),
            None => otherwise,
        }
    }

    /// The first thing each ray meets.
    ///
    /// ```
    /// use valkyrie_physics::Physics;
    ///
    /// assert!(Physics::default().raycasts(&[]).is_empty());
    /// ```
    pub fn raycasts(&self, rays: &[Ray]) -> Vec<Option<Hit>> {
        self.ask(|c| query::raycasts(c, rays), vec![None; rays.len()])
    }

    /// The first thing the shape meets as it is moved along each ray.
    ///
    /// ```
    /// use valkyrie_physics::{Physics, Probe};
    ///
    /// assert!(Physics::default().sweeps(Probe::Sphere { radius: 0.5 }, &[]).is_empty());
    /// ```
    pub fn sweeps(&self, probe: Probe, rays: &[Ray]) -> Vec<Option<Hit>> {
        self.ask(|c| query::sweeps(c, probe, rays), vec![None; rays.len()])
    }

    /// As [`Physics::sweeps`] of one ray, passing through `also` too.
    pub(crate) fn sweep_past(&self, probe: Probe, ray: Ray, also: StableId) -> Option<Hit> {
        self.ask(|c| query::sweep_past(c, probe, ray, also), None)
    }

    /// Everything the shape overlaps at each place, sorted by ID.
    ///
    /// ```
    /// use valkyrie_physics::{Physics, Probe};
    ///
    /// assert!(Physics::default().overlaps(Probe::Sphere { radius: 0.5 }, &[], u32::MAX).is_empty());
    /// ```
    pub fn overlaps(&self, probe: Probe, at: &[WorldPos], layers: u32) -> Vec<Vec<StableId>> {
        self.ask(|c| query::overlaps(c, probe, at, layers), vec![Vec::new(); at.len()])
    }
}

/// Builds a throwaway physics world from `world`, for a question from outside a tick. The
/// World and its own physics world are not touched.
fn scratch<T>(world: &World, ask: impl FnOnce(&mut sync::Cache) -> T) -> Result<T> {
    let mut copy = world.fork();
    let mut cache = sync::Cache::new();
    sync::sync(&mut copy, &mut cache)?;
    Ok(ask(&mut cache))
}

/// The first thing each ray meets in `world` as it is now. For tools and tests; game code uses
/// [`Physics::raycasts`], which does not build anything.
///
/// ```
/// use valkyrie_physics::{Ray, SphereShape};
/// use valkyrie_scene::Transform;
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// world.spawn((Transform::default(), SphereShape::default()))?;
/// let from = valkyrie_core::WorldPos::new(0.0, 5.0, 0.0);
/// let hits = valkyrie_physics::raycasts(&world, &[Ray { from, ..Ray::default() }])?;
/// assert!((hits[0].unwrap().distance - 4.5).abs() < 1e-3);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn raycasts(world: &World, rays: &[Ray]) -> Result<Vec<Option<Hit>>> {
    scratch(world, |c| query::raycasts(c, rays))
}

/// Like [`raycasts`], moving a shape along each ray.
///
/// ```
/// use valkyrie_ecs::World;
/// use valkyrie_physics::Probe;
///
/// let mut world = World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// assert!(valkyrie_physics::sweeps(&world, Probe::Sphere { radius: 1.0 }, &[])?.is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn sweeps(world: &World, probe: Probe, rays: &[Ray]) -> Result<Vec<Option<Hit>>> {
    scratch(world, |c| query::sweeps(c, probe, rays))
}

/// Everything the shape overlaps at each place in `world` as it is now, sorted by ID.
///
/// ```
/// use valkyrie_ecs::World;
/// use valkyrie_physics::Probe;
///
/// let mut world = World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// let found = valkyrie_physics::overlaps(&world, Probe::Sphere { radius: 1.0 }, &[Default::default()], u32::MAX)?;
/// assert!(found[0].is_empty());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn overlaps(world: &World, probe: Probe, at: &[WorldPos], layers: u32) -> Result<Vec<Vec<StableId>>> {
    scratch(world, |c| query::overlaps(c, probe, at, layers))
}

/// Registers the components, the events and [`Physics`]. A game calls it in `Game::register`.
///
/// ```
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// assert!(world.registry().named("RigidBody").is_ok());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn register(world: &mut World) -> Result<()> {
    sync::register_components(world)?;
    views::add(world);
    world.insert_resource(Physics::default());
    world.insert_resource(events::Remembered::default());
    world.insert_resource(Events::<Contact>::default());
    world.insert_resource(Events::<TriggerEvent>::default());
    world.insert_resource(Events::<JointBroke>::default());
    world.publish::<Events<Contact>>()?;
    world.publish::<Events<TriggerEvent>>()?;
    world.publish::<Events<JointBroke>>()?;
    Ok(())
}

fn with_cache(world: &mut World, work: impl FnOnce(&mut World, &mut sync::Cache) -> Result<()>) -> Result<()> {
    let Some(physics) = world.resource_mut::<Physics>() else {
        let fix = "call valkyrie_physics::register in Game::register";
        return Err(valkyrie_core::Error::new("physics.not_registered", "physics is not registered", fix));
    };
    let mut cache = (physics.cache.get_mut().unwrap_or_else(|e| e.into_inner()).take())
        .unwrap_or_else(|| Box::new(sync::Cache::new()));
    let done = work(world, &mut cache);
    if let Some(physics) = world.resource_mut::<Physics>() {
        *physics.cache.get_mut().unwrap_or_else(|e| e.into_inner()) = Some(cache);
    }
    done
}

/// Adds `physics.sync`, which brings PhysX up to date in `Stage::Prepare`, and
/// `physics.step` in `Stage::Physics`. A game calls it in `Game::systems`; its own systems go
/// in a stage, so that their order against these is clear.
///
/// ```
/// use valkyrie_ecs::Schedule;
///
/// valkyrie_physics::add_systems(&mut Schedule::new());
/// ```
pub fn add_systems(schedule: &mut Schedule) {
    schedule
        .add_exclusive("physics.sync", |world| with_cache(world, |w, c| sync::sync(w, c).map(drop)))
        .in_stage(Stage::Prepare);
    schedule
        .add_exclusive("physics.step", |world| {
            let seconds = world.clock().step_seconds();
            let drivers: Vec<Driver> =
                world.resource::<Physics>().map_or_else(Vec::new, |p| p.drivers.values().copied().collect());
            with_cache(world, |w, c| sync::step(w, c, &drivers, seconds))
        })
        .in_stage(Stage::Physics);
}

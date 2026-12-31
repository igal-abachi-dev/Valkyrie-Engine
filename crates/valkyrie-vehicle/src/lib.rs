//! Cars, motorcycles and tracked vehicles. Suspension, tyres, engine, gearbox and balance are
//! worked out here, after Jolt's model (MIT, see `LICENSE-JOLT`), and push a PhysX body.
//!
//! A game registers physics, then vehicles, and adds the physics systems:
//!
//! ```
//! use valkyrie_ecs::{Schedule, World};
//! use valkyrie_scene::Transform;
//! use valkyrie_vehicle::{Design, VehicleInput, spawn};
//!
//! let mut world = World::new(1);
//! valkyrie_physics::register(&mut world)?;
//! valkyrie_vehicle::register(&mut world)?;
//! let mut schedule = Schedule::new();
//! valkyrie_physics::add_systems(&mut schedule);
//!
//! let bike = spawn(&mut world, &Design::motorcycle(), Transform { position: [0.0, 0.7, 0.0], ..Transform::default() })?;
//! world.get_mut::<VehicleInput>(bike).unwrap().throttle = 1.0;
//! # Ok::<(), valkyrie_core::Error>(())
//! ```

mod components;
mod desc;
mod design;
mod drive;
mod model;
mod presets;
mod views;

pub use components::{
    AntiRollBars, Differentials, Gearbox, Handling, LeanControl, RoadWetness, Tracks, Vehicle, VehicleEngine,
    VehicleInput, VehicleState, Wheel, WheelState,
};
pub use design::{Design, spawn};

use valkyrie_core::Result;
use valkyrie_ecs::World;

/// Registers the vehicle components and has vehicles driven inside every physics step. Call
/// `valkyrie_physics::register` first.
///
/// ```
/// let mut world = valkyrie_ecs::World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// valkyrie_vehicle::register(&mut world)?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn register(world: &mut World) -> Result<()> {
    world.add_view("wheels", views::wheels);
    world.register::<Vehicle>()?;
    world.register::<VehicleEngine>()?;
    world.register::<Gearbox>()?;
    world.register::<Differentials>()?;
    world.register::<AntiRollBars>()?;
    world.register::<LeanControl>()?;
    world.register::<Tracks>()?;
    world.register::<VehicleInput>()?;
    world.register::<VehicleState>()?;
    world.register::<Handling>()?;
    world.register::<RoadWetness>()?;
    world.register::<Wheel>()?;
    world.register::<WheelState>()?;
    valkyrie_physics::add_driver(world, "vehicle", drive::drive)
}

/// The two track values for a tracked vehicle steered like a car: `throttle` and `steer` are
/// -1 to 1, right positive. With no throttle it turns on the spot.
///
/// ```
/// assert_eq!(valkyrie_vehicle::tank_tracks(0.0, 1.0), (1.0, -1.0));
/// assert_eq!(valkyrie_vehicle::tank_tracks(1.0, 0.0), (1.0, 1.0));
/// ```
#[must_use]
pub fn tank_tracks(throttle: f32, steer: f32) -> (f32, f32) {
    let (left, right) = (throttle + steer, throttle - steer);
    let most = left.abs().max(right.abs()).max(1.0);
    (left / most, right / most)
}

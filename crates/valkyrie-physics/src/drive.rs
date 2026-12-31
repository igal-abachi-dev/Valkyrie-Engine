//! For code that works out forces itself, as vehicles do. A [`Driver`] runs inside the physics
//! step: after PhysX has been brought up to date with the World, and before it simulates.

use crate::{Physics, ffi, sync};
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::World;

/// Code run inside every physics step, added with [`add_driver`].
///
/// ```
/// use valkyrie_physics::Driver;
///
/// let nothing: Driver = |_world, _driving| Ok(());
/// # let _ = nothing;
/// ```
pub type Driver = fn(&mut World, &mut Driving<'_>) -> Result<()>;

/// Has `driver` run in every physics step. Drivers run in the order of their names, and adding
/// a name again replaces what it had. Physics must be registered first.
///
/// ```
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// valkyrie_physics::add_driver(&mut world, "wind", |_world, _driving| Ok(()))?;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn add_driver(world: &mut World, name: &'static str, driver: Driver) -> Result<()> {
    let Some(physics) = world.resource_mut::<Physics>() else {
        let fix = "call valkyrie_physics::register first";
        return Err(Error::new("physics.not_registered", "physics is not registered", fix));
    };
    physics.drivers.insert(name, driver);
    Ok(())
}

/// How a body moves and how it resists being pushed. Positions are in the body's physics area:
/// add [`Driving::origin`] for the place in the World.
///
/// ```
/// use valkyrie_physics::Motion;
///
/// assert_eq!(Motion::default().inverse_mass, 0.0); // nothing can push it
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Motion {
    /// The centre of mass, in metres.
    pub centre: [f32; 3],
    /// How the body is turned: x, y, z, w.
    pub rotation: [f32; 4],
    /// Speed of the centre of mass, in metres a second.
    pub linear: [f32; 3],
    /// Turning speed, in radians a second.
    pub angular: [f32; 3],
    /// One over the mass in kg; 0 for what nothing can push.
    pub inverse_mass: f32,
    /// One over the resistance to turning, column by column, along the area's axes.
    pub inverse_inertia: [f32; 9],
    /// Whether PhysX has put it to sleep.
    pub asleep: bool,
}

/// The shape a [`Sweep`] moves.
///
/// ```
/// use valkyrie_physics::SweepShape;
///
/// let tyre = SweepShape::Cylinder { radius: 0.3, half_width: 0.1, rotation: [0.0, 0.0, 0.0, 1.0] };
/// # let _ = tyre;
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SweepShape {
    /// A thin ray.
    Ray,
    /// A ball of this radius in metres.
    Sphere {
        /// In metres, above 0.
        radius: f32,
    },
    /// A cylinder lying along its x axis, as a tyre does.
    Cylinder {
        /// In metres, above 0.
        radius: f32,
        /// Half its length in metres, above 0.
        half_width: f32,
        /// How it is turned: x, y, z, w.
        rotation: [f32; 4],
    },
}

/// A shape moved along a line until it meets ground. Positions are in the area of the body that
/// asks.
///
/// ```
/// use valkyrie_physics::{Sweep, SweepShape};
///
/// let down = Sweep {
///     shape: SweepShape::Ray,
///     from: [0.0, 1.0, 0.0],
///     direction: [0.0, -1.0, 0.0],
///     length: 2.0,
///     up: [0.0, 1.0, 0.0],
///     min_up: 0.2,
/// };
/// # let _ = down;
/// ```
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sweep {
    /// What is moved.
    pub shape: SweepShape,
    /// Where it starts.
    pub from: [f32; 3],
    /// Which way; length 1.
    pub direction: [f32; 3],
    /// How far, in metres.
    pub length: f32,
    /// Which way is up, length 1.
    pub up: [f32; 3],
    /// Surfaces whose normal has less than this much of `up`, -1 to 1, are passed over.
    pub min_up: f32,
}

/// The ground a [`Sweep`] met.
///
/// ```
/// use valkyrie_physics::GroundHit;
///
/// assert_eq!(GroundHit::default().distance, 0.0);
/// ```
#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct GroundHit {
    /// What was met.
    pub entity: StableId,
    /// Where.
    pub position: [f32; 3],
    /// The surface's normal there, length 1.
    pub normal: [f32; 3],
    /// How far the shape had moved, in metres.
    pub distance: f32,
    /// The surface's friction, 0 and up.
    pub friction: f32,
}

/// What a [`Driver`] sees of the physics of this step. Reading may be done from several threads
/// at once; changing may not.
pub struct Driving<'a> {
    cache: &'a mut sync::Cache,
    seconds: f32,
}

impl<'a> Driving<'a> {
    pub(crate) fn new(cache: &'a mut sync::Cache, seconds: f32) -> Self {
        Driving { cache, seconds }
    }

    fn body(&self, id: StableId) -> Option<(&sync::Area, i32)> {
        let &(area, handle) = self.cache.bodies.get(&id)?;
        Some((self.cache.areas.get(&area)?, handle))
    }

    /// How long this step is, in seconds.
    ///
    /// ```
    /// use valkyrie_physics::Driving;
    ///
    /// fn half(driving: &Driving<'_>) -> f32 {
    ///     driving.step_seconds() / 2.0
    /// }
    /// ```
    #[must_use]
    pub fn step_seconds(&self) -> f32 {
        self.seconds
    }

    /// The place in the World that the body's area counts from, in metres. `None` when the
    /// entity has no body.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::Driving;
    ///
    /// fn height(driving: &Driving<'_>, id: StableId) -> Option<f64> {
    ///     Some(driving.origin(id)?[1] + f64::from(driving.motion(id)?.centre[1]))
    /// }
    /// ```
    #[must_use]
    pub fn origin(&self, id: StableId) -> Option<[f64; 3]> {
        let at = self.body(id)?.0.origin.position();
        Some([at.x, at.y, at.z])
    }

    /// How the entity's body moves; `None` when it has none.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::Driving;
    ///
    /// fn parked(driving: &Driving<'_>, id: StableId) -> bool {
    ///     driving.motion(id).is_some_and(|m| m.asleep)
    /// }
    /// ```
    #[must_use]
    pub fn motion(&self, id: StableId) -> Option<Motion> {
        let (area, handle) = self.body(id)?;
        let m = area.scene.motion_of(handle);
        Some(Motion {
            centre: m.centre,
            rotation: m.rotation,
            linear: m.linear,
            angular: m.angular,
            inverse_mass: m.inverse_mass,
            inverse_inertia: m.inverse_inertia,
            asleep: m.asleep != 0,
        })
    }

    /// The nearest ground a sweep meets, in the area of the body of `asker`, which it passes
    /// through. Of two surfaces at the same distance, the one with the smaller ID.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::{Driving, Sweep};
    ///
    /// fn on_ground(driving: &Driving<'_>, asker: StableId, down: &Sweep) -> bool {
    ///     driving.sweep(asker, down).is_some()
    /// }
    /// ```
    #[must_use]
    pub fn sweep(&self, asker: StableId, sweep: &Sweep) -> Option<GroundHit> {
        let (area, _) = self.body(asker)?;
        let (kind, radius, half_width, rotation) = match sweep.shape {
            SweepShape::Ray => (ffi::CAST_RAY, 0.0, 0.0, [0.0, 0.0, 0.0, 1.0]),
            SweepShape::Sphere { radius } => (ffi::CAST_SPHERE, radius, 0.0, [0.0, 0.0, 0.0, 1.0]),
            SweepShape::Cylinder { radius, half_width, rotation } => (ffi::CAST_CYLINDER, radius, half_width, rotation),
        };
        let found = area.scene.cast_wheel(&ffi::WheelCast {
            kind,
            radius,
            half_width,
            origin: sweep.from,
            rotation,
            direction: sweep.direction,
            length: sweep.length,
            up: sweep.up,
            min_up: sweep.min_up,
            ignore: asker.get(),
        });
        (found.key != 0).then(|| GroundHit {
            entity: StableId::new(found.key),
            position: found.position,
            normal: found.normal,
            distance: found.distance,
            friction: found.friction,
        })
    }

    /// The gravity the step will give this body, in metres a second a second: none when it is
    /// weightless.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::Driving;
    ///
    /// fn weighs_something(driving: &Driving<'_>, id: StableId) -> bool {
    ///     driving.gravity(id) != [0.0; 3]
    /// }
    /// ```
    #[must_use]
    pub fn gravity(&self, id: StableId) -> [f32; 3] {
        let Some(&(area, handle)) = self.cache.bodies.get(&id) else { return [0.0; 3] };
        self.cache.areas.get(&area).map_or([0.0; 3], |area| area.gravity_of(handle))
    }

    /// Adds to how a body moves and wakes it: `linear` in metres a second, `angular` in radians
    /// a second. Does nothing to what nothing can push.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::Driving;
    ///
    /// fn hop(driving: &mut Driving<'_>, id: StableId) {
    ///     driving.change_velocity(id, [0.0, 3.0, 0.0], [0.0; 3]);
    /// }
    /// ```
    pub fn change_velocity(&mut self, id: StableId, linear: [f32; 3], angular: [f32; 3]) {
        self.on(id, |scene, handle| scene.change_velocity(handle, linear, angular));
    }

    /// Moves a body by so many metres without giving it speed.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::Driving;
    ///
    /// fn lift(driving: &mut Driving<'_>, id: StableId) {
    ///     driving.shift(id, [0.0, 0.01, 0.0]);
    /// }
    /// ```
    pub fn shift(&mut self, id: StableId, by: [f32; 3]) {
        self.on(id, |scene, handle| scene.shift_body(handle, by));
    }

    /// Puts a body to sleep, or wakes it.
    ///
    /// ```
    /// use valkyrie_core::StableId;
    /// use valkyrie_physics::Driving;
    ///
    /// fn park(driving: &mut Driving<'_>, id: StableId) {
    ///     driving.set_asleep(id, true);
    /// }
    /// ```
    pub fn set_asleep(&mut self, id: StableId, asleep: bool) {
        self.on(id, |scene, handle| scene.set_sleep(handle, asleep, if asleep { 0.0 } else { 0.4 }, true));
    }

    fn on(&mut self, id: StableId, change: impl FnOnce(&mut crate::scene::Scene, i32)) {
        if let Some(&(area, handle)) = self.cache.bodies.get(&id)
            && let Some(area) = self.cache.areas.get_mut(&area)
        {
            change(&mut area.scene, handle);
        }
    }
}

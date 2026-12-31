//! Whole vehicles as values, the ready-made ones, and putting one in a World.

use crate::components::*;
use crate::desc::{Curve, VehicleDesc};
use crate::presets;
use valkyrie_core::Result;
use valkyrie_ecs::{Entity, World};
use valkyrie_physics::{BoxShape, MassProperties, RigidBody, Surface};
use valkyrie_scene::{Parent, Transform};

/// Everything a vehicle is made of. Change what you like, then [`spawn`] it.
///
/// ```
/// use valkyrie_vehicle::Design;
///
/// let mut sports = Design::car();
/// sports.engine.max_torque = 700.0;
/// assert_eq!(sports.wheels.len(), 4);
/// ```
#[derive(Clone, Debug)]
pub struct Design {
    /// What kind it is and how its wheels find the ground.
    pub vehicle: Vehicle,
    /// Its engine.
    pub engine: VehicleEngine,
    /// Its gearbox.
    pub gearbox: Gearbox,
    /// How the engine reaches the wheels.
    pub differentials: Differentials,
    /// Its anti-roll bars.
    pub anti_roll: AntiRollBars,
    /// How its tyres share their grip, and what the air takes; all zero for the plain model.
    pub handling: Handling,
    /// Balance, for a motorcycle.
    pub lean: LeanControl,
    /// Tracks, for a tracked vehicle.
    pub tracks: Tracks,
    /// The chassis as a body.
    pub body: RigidBody,
    /// Where its weight sits.
    pub mass: MassProperties,
    /// The box that collides.
    pub chassis: BoxShape,
    /// How the chassis slides over what it hits.
    pub surface: Surface,
    /// The wheels, in the order of their numbers.
    pub wheels: Vec<Wheel>,
}

impl Design {
    /// PhysX's example car: four-wheel drive, 2,014 kg.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::car().wheels.len(), 4);
    /// ```
    #[must_use]
    pub fn car() -> Self {
        from(&presets::car())
    }

    /// The car with anti-roll bars, which leans far less in turns.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::car_with_anti_roll_bars().anti_roll.count, 2);
    /// ```
    #[must_use]
    pub fn car_with_anti_roll_bars() -> Self {
        from(&presets::with_anti_roll(presets::car()))
    }

    /// A front driven hatchback with a twin clutch box, 1,540 kg, after the Hyundai i30 N.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::hot_hatch().gearbox.forward_gears, 8);
    /// ```
    #[must_use]
    pub fn hot_hatch() -> Self {
        from(&presets::hot_hatch())
    }

    /// A rear driven coupe, 1,355 kg, after the Subaru BRZ.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::sport_coupe().differentials.count, 1);
    /// ```
    #[must_use]
    pub fn sport_coupe() -> Self {
        from(&presets::sport_coupe())
    }

    /// An all wheel driven electric saloon, 1,925 kg, after the Tesla Model 3 Performance.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::electric_sedan().gearbox.forward_gears, 1);
    /// ```
    #[must_use]
    pub fn electric_sedan() -> Self {
        from(&presets::electric_sedan())
    }

    /// Jolt's sample motorcycle, 240 kg.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::motorcycle().wheels.len(), 2);
    /// ```
    #[must_use]
    pub fn motorcycle() -> Self {
        from(&presets::motorcycle())
    }

    /// Jolt's sample tank without its turret, 4,000 kg.
    ///
    /// ```
    /// assert_eq!(valkyrie_vehicle::Design::tank().wheels.len(), 18);
    /// ```
    #[must_use]
    pub fn tank() -> Self {
        from(&presets::tank())
    }
}

fn pairs(curve: &Curve) -> ([[f32; 2]; 4], u32) {
    (curve.points, curve.n as u32)
}

fn from(d: &VehicleDesc) -> Design {
    let wheels = (d.wheels[..d.n_wheels as usize].iter().zip(0u32..))
        .map(|(w, number)| {
            let ((longitudinal, longitudinal_points), (lateral, lateral_points)) =
                (pairs(&w.longitudinal), pairs(&w.lateral));
            Wheel {
                number,
                position: w.position,
                suspension_direction: w.suspension_direction,
                steering_axis: w.steering_axis,
                radius: w.radius,
                width: w.width,
                suspension_min: w.suspension_min,
                suspension_max: w.suspension_max,
                preload: w.preload,
                spring_mode: w.spring_mode as u8,
                spring: w.spring,
                damper: w.damper,
                inertia: w.inertia,
                angular_damping: w.angular_damping,
                max_steer: w.max_steer,
                brake_torque: w.brake_torque,
                handbrake_torque: w.handbrake_torque,
                longitudinal,
                longitudinal_points,
                lateral,
                lateral_points,
                track_longitudinal: w.track_longitudinal,
                track_lateral: w.track_lateral,
                wheel_up: w.wheel_up,
                wheel_forward: w.wheel_forward,
                force_point: w.force_point,
                use_force_point: w.use_force_point != 0,
            }
        })
        .collect();
    let (torque, torque_points) = pairs(&d.engine.torque);
    let t = &d.transmission;
    let differential = |i: usize| d.differentials[i];
    let bar = |i: usize| d.anti_roll[i];
    let track = |i: usize| d.tracks[i];
    let members = |i: usize| std::array::from_fn(|k| track(i).wheels[k] as u32);
    Design {
        vehicle: Vehicle {
            kind: d.kind as u8,
            cast: d.cast as u8,
            cast_radius: d.cast_radius,
            max_pitch_roll: d.max_pitch_roll,
            ..Vehicle::default()
        },
        engine: VehicleEngine {
            max_torque: d.engine.max_torque,
            min_rpm: d.engine.min_rpm,
            max_rpm: d.engine.max_rpm,
            inertia: d.engine.inertia,
            angular_damping: d.engine.angular_damping,
            torque,
            torque_points,
        },
        gearbox: Gearbox {
            automatic: t.automatic != 0,
            forward: t.forward,
            forward_gears: t.n_forward as u32,
            reverse: t.reverse,
            reverse_gears: t.n_reverse as u32,
            switch_time: t.switch_time,
            clutch_release_time: t.clutch_release_time,
            switch_latency: t.switch_latency,
            shift_up_rpm: t.shift_up_rpm,
            shift_down_rpm: t.shift_down_rpm,
            clutch_strength: t.clutch_strength,
        },
        differentials: Differentials {
            count: d.n_differentials as u32,
            left: std::array::from_fn(|i| differential(i).left),
            right: std::array::from_fn(|i| differential(i).right),
            ratio: std::array::from_fn(|i| differential(i).ratio),
            split: std::array::from_fn(|i| differential(i).split),
            limited_slip: std::array::from_fn(|i| differential(i).limited_slip),
            torque_ratio: std::array::from_fn(|i| differential(i).torque_ratio),
            centre_limited_slip: d.centre_limited_slip,
        },
        anti_roll: AntiRollBars {
            count: d.n_anti_roll as u32,
            left: std::array::from_fn(|i| bar(i).left),
            right: std::array::from_fn(|i| bar(i).right),
            stiffness: std::array::from_fn(|i| bar(i).stiffness),
        },
        handling: Handling {
            combined: d.handling.combined,
            load_sensitivity: d.handling.load_sensitivity,
            drag_area: d.handling.drag_area,
            downforce_area: d.handling.downforce_area,
            rolling: d.handling.rolling,
            steer_fade: d.handling.steer_fade,
            self_steer: d.handling.self_steer,
            skid_marks: d.handling.skid_marks,
            traction: d.handling.traction,
            stability: d.handling.stability,
            abs: d.handling.abs,
            by_pedal: d.handling.by_pedal,
        },
        lean: LeanControl {
            max_lean: d.lean.max_lean,
            spring: d.lean.spring,
            damping: d.lean.damping,
            integration: d.lean.integration,
            integration_decay: d.lean.integration_decay,
            smoothing: d.lean.smoothing,
        },
        tracks: Tracks {
            inertia: std::array::from_fn(|i| track(i).inertia),
            angular_damping: std::array::from_fn(|i| track(i).angular_damping),
            brake_torque: std::array::from_fn(|i| track(i).brake_torque),
            ratio: std::array::from_fn(|i| track(i).ratio),
            driven_wheel: std::array::from_fn(|i| track(i).driven_wheel as u32),
            count: std::array::from_fn(|i| track(i).n_wheels as u32),
            left: members(0),
            right: members(1),
        },
        // As in the spike: no damping of its own, a slippery shell.
        body: RigidBody { mass: d.mass, angular_damping: 0.0, ..RigidBody::default() },
        mass: MassProperties { centre: [0.0; 3], inertia: d.inertia },
        chassis: BoxShape { half: d.half, offset: d.box_centre },
        surface: Surface { friction: 0.2, restitution: 0.0 },
        wheels,
    }
}

/// Puts a vehicle in the World: the chassis at `at`, and a child entity for each wheel.
/// Returns the chassis.
///
/// ```
/// use valkyrie_ecs::World;
/// use valkyrie_scene::Transform;
/// use valkyrie_vehicle::{Design, VehicleInput, spawn};
///
/// let mut world = World::new(1);
/// valkyrie_physics::register(&mut world)?;
/// valkyrie_vehicle::register(&mut world)?;
/// let car = spawn(&mut world, &Design::car(), Transform { position: [0.0, 1.0, 0.0], ..Transform::default() })?;
/// world.get_mut::<VehicleInput>(car).unwrap().throttle = 0.5;
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn spawn(world: &mut World, design: &Design, at: Transform) -> Result<Entity> {
    let chassis = world.spawn((at, design.chassis, design.surface, design.body, design.mass, design.vehicle))?;
    world.insert(chassis, design.engine)?;
    world.insert(chassis, design.gearbox)?;
    world.insert(chassis, design.differentials)?;
    world.insert(chassis, design.anti_roll)?;
    world.insert(chassis, design.lean)?;
    world.insert(chassis, design.handling)?;
    world.insert(chassis, design.tracks)?;
    world.insert(chassis, VehicleInput::default())?;
    let idle = VehicleState { rpm: design.engine.min_rpm, ..VehicleState::default() };
    world.insert(chassis, idle)?;
    let parent = Parent { entity: world.id(chassis).unwrap_or_default() };
    for wheel in &design.wheels {
        let shown = Transform { position: wheel.position.map(f64::from), ..Transform::default() };
        world.spawn((shown, parent, *wheel, WheelState::default()))?;
    }
    Ok(chassis)
}

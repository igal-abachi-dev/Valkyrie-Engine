//! A vehicle as components: the chassis entity carries these, and each wheel is a child entity.

use valkyrie_core::StableId;
use valkyrie_ecs::Component;

/// What kind of vehicle an entity is. The chassis also needs a `Transform`, a box or hull
/// shape and a dynamic `RigidBody`; its wheels are child entities with a [`Wheel`].
///
/// Axes: y up, z forward, so a vehicle's right is -x.
///
/// ```
/// use valkyrie_vehicle::Vehicle;
///
/// assert_eq!(Vehicle::default().grip, 1.0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Vehicle {
    /// 0: wheeled. 1: motorcycle. 2: tracked.
    #[field(units = "1", min = 0.0, max = 2.0)]
    pub kind: u8,
    /// How wheels find the ground. 0: ray. 1: sphere. 2: cylinder.
    #[field(units = "1", min = 0.0, max = 2.0)]
    pub cast: u8,
    /// Radius of the sphere when `cast` is 1.
    #[field(units = "m", min = 0.0)]
    pub cast_radius: f32,
    /// Pitch and roll beyond this are pushed back; 3.15 or more turns it off.
    #[field(units = "rad", min = 0.0)]
    pub max_pitch_roll: f32,
    /// Multiplies what the tyres can give: 1 is the tyre's own curve.
    #[field(units = "1", min = 0.0)]
    pub grip: f32,
    /// Whether the ground's friction counts, as the geometric mean with the tyre's.
    pub ground_friction: bool,
    /// Gravity of its own, for loops, walls and small planets; all zero for the world's.
    #[field(units = "m/s^2")]
    pub own_gravity: [f32; 3],
    /// Looks for the ground every this many ticks and predicts in between, to save time in
    /// crowds; 1 looks every tick.
    #[field(units = "ticks", min = 0.0)]
    pub check_ground_every: u32,
}

impl Default for Vehicle {
    fn default() -> Self {
        Vehicle {
            kind: 0,
            cast: 0,
            cast_radius: 0.0,
            max_pitch_roll: std::f32::consts::PI,
            grip: 1.0,
            ground_friction: true,
            own_gravity: [0.0; 3],
            check_ground_every: 1,
        }
    }
}

/// The engine of a vehicle.
///
/// ```
/// use valkyrie_vehicle::VehicleEngine;
///
/// assert!(VehicleEngine::default().max_rpm > VehicleEngine::default().min_rpm);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct VehicleEngine {
    /// The most torque it gives.
    #[field(units = "N*m", min = 0.0)]
    pub max_torque: f32,
    /// Idle speed.
    #[field(units = "rev/min", min = 0.0)]
    pub min_rpm: f32,
    /// The limiter.
    #[field(units = "rev/min", min = 0.0)]
    pub max_rpm: f32,
    /// Resistance of the engine to changing speed.
    #[field(units = "kg*m2", min = 0.001)]
    pub inertia: f32,
    /// How fast it slows by itself.
    #[field(units = "1/s", min = 0.0)]
    pub angular_damping: f32,
    /// Torque curve: pairs of speed as a part of `max_rpm` and torque as a part of
    /// `max_torque`, in rising order of speed.
    #[field(units = "1")]
    pub torque: [[f32; 2]; 4],
    /// How many of the pairs are used.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub torque_points: u32,
}

impl Default for VehicleEngine {
    fn default() -> Self {
        VehicleEngine {
            max_torque: 500.0,
            min_rpm: 1000.0,
            max_rpm: 6000.0,
            inertia: 0.5,
            angular_damping: 0.2,
            torque: [[0.0, 0.8], [0.66, 1.0], [1.0, 0.8], [0.0, 0.0]],
            torque_points: 3,
        }
    }
}

/// The gearbox and clutch.
///
/// ```
/// use valkyrie_vehicle::Gearbox;
///
/// assert!(Gearbox::default().automatic);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Gearbox {
    /// Shifts by itself. Otherwise `VehicleInput.gear` and `.clutch` choose.
    pub automatic: bool,
    /// Ratios of the forward gears, first first.
    #[field(units = "1")]
    pub forward: [f32; 8],
    /// How many forward gears there are.
    #[field(units = "1", min = 0.0, max = 8.0)]
    pub forward_gears: u32,
    /// Ratios of the reverse gears, negative.
    #[field(units = "1")]
    pub reverse: [f32; 4],
    /// How many reverse gears there are; 0 means it cannot reverse.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub reverse_gears: u32,
    /// How long a shift takes.
    #[field(units = "s", min = 0.0)]
    pub switch_time: f32,
    /// How long the clutch takes to close after a shift.
    #[field(units = "s", min = 0.001)]
    pub clutch_release_time: f32,
    /// The least time between two shifts.
    #[field(units = "s", min = 0.0)]
    pub switch_latency: f32,
    /// Shifts up above this engine speed.
    #[field(units = "rev/min")]
    pub shift_up_rpm: f32,
    /// Shifts down below this engine speed.
    #[field(units = "rev/min")]
    pub shift_down_rpm: f32,
    /// How hard the clutch pulls engine and wheels together.
    #[field(units = "1", min = 0.0)]
    pub clutch_strength: f32,
}

impl Default for Gearbox {
    fn default() -> Self {
        Gearbox {
            automatic: true,
            forward: [2.66, 1.78, 1.3, 1.0, 0.74, 0.0, 0.0, 0.0],
            forward_gears: 5,
            reverse: [-2.9, 0.0, 0.0, 0.0],
            reverse_gears: 1,
            switch_time: 0.5,
            clutch_release_time: 0.3,
            switch_latency: 0.5,
            shift_up_rpm: 4000.0,
            shift_down_rpm: 2000.0,
            clutch_strength: 10.0,
        }
    }
}

/// How engine torque reaches the wheels: up to four differentials.
///
/// ```
/// use valkyrie_vehicle::Differentials;
///
/// assert_eq!(Differentials::default().count, 0); // nothing is driven
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Differentials {
    /// How many are used.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub count: u32,
    /// The left wheel's number; -1 for none.
    #[field(units = "1")]
    pub left: [i32; 4],
    /// The right wheel's number; -1 for none.
    #[field(units = "1")]
    pub right: [i32; 4],
    /// Final drive ratio.
    #[field(units = "1")]
    pub ratio: [f32; 4],
    /// Part of the torque that goes to the right wheel, 0 to 1.
    #[field(units = "1")]
    pub split: [f32; 4],
    /// Fastest wheel over slowest at which all torque goes to the slower one; very large for
    /// an open differential.
    #[field(units = "1")]
    pub limited_slip: [f32; 4],
    /// This differential's part of the engine's torque, 0 to 1.
    #[field(units = "1")]
    pub torque_ratio: [f32; 4],
    /// The same limit between the differentials.
    #[field(units = "1")]
    pub centre_limited_slip: f32,
}

impl Default for Differentials {
    fn default() -> Self {
        Differentials {
            count: 0,
            left: [-1; 4],
            right: [-1; 4],
            ratio: [3.42; 4],
            split: [0.5; 4],
            limited_slip: [1.4; 4],
            torque_ratio: [1.0; 4],
            centre_limited_slip: 1.4,
        }
    }
}

/// Bars that hold two wheels of an axle level.
///
/// ```
/// use valkyrie_vehicle::AntiRollBars;
///
/// assert_eq!(AntiRollBars::default().count, 0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Default, Debug)]
pub struct AntiRollBars {
    /// How many are used.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub count: u32,
    /// The left wheel's number.
    #[field(units = "1")]
    pub left: [i32; 4],
    /// The right wheel's number.
    #[field(units = "1")]
    pub right: [i32; 4],
    /// Force per metre of difference between the two.
    #[field(units = "N/m", min = 0.0)]
    pub stiffness: [f32; 4],
}

/// How a motorcycle keeps its balance and leans into turns.
///
/// ```
/// use valkyrie_vehicle::LeanControl;
///
/// assert!(LeanControl::default().max_lean > 0.0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct LeanControl {
    /// The furthest it leans.
    #[field(units = "rad", min = 0.0)]
    pub max_lean: f32,
    /// Pull towards the wanted lean.
    #[field(units = "1", min = 0.0)]
    pub spring: f32,
    /// Damping of that pull.
    #[field(units = "1", min = 0.0)]
    pub damping: f32,
    /// Correction of a lasting error.
    #[field(units = "1", min = 0.0)]
    pub integration: f32,
    /// How fast that correction is forgotten in the air.
    #[field(units = "1/s", min = 0.0)]
    pub integration_decay: f32,
    /// Smoothing of the wanted lean, 0 to 1.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub smoothing: f32,
}

impl Default for LeanControl {
    fn default() -> Self {
        LeanControl {
            max_lean: 45f32.to_radians(),
            spring: 5000.0,
            damping: 1000.0,
            integration: 0.0,
            integration_decay: 4.0,
            smoothing: 0.8,
        }
    }
}

/// The two tracks of a tracked vehicle: left first.
///
/// ```
/// use valkyrie_vehicle::Tracks;
///
/// assert_eq!(Tracks::default().count, [0, 0]);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Tracks {
    /// Resistance of a track to changing speed.
    #[field(units = "kg*m2", min = 0.001)]
    pub inertia: [f32; 2],
    /// How fast a track slows by itself.
    #[field(units = "1/s", min = 0.0)]
    pub angular_damping: [f32; 2],
    /// The most braking torque.
    #[field(units = "N*m", min = 0.0)]
    pub brake_torque: [f32; 2],
    /// Gear ratio between the gearbox and the driven wheel.
    #[field(units = "1")]
    pub ratio: [f32; 2],
    /// The number of the driven wheel.
    #[field(units = "1")]
    pub driven_wheel: [u32; 2],
    /// How many wheels each track has.
    #[field(units = "1", min = 0.0, max = 12.0)]
    pub count: [u32; 2],
    /// The numbers of the left track's wheels.
    #[field(units = "1")]
    pub left: [u32; 12],
    /// The numbers of the right track's wheels.
    #[field(units = "1")]
    pub right: [u32; 12],
}

impl Default for Tracks {
    fn default() -> Self {
        Tracks {
            inertia: [10.0; 2],
            angular_damping: [0.5; 2],
            brake_torque: [15000.0; 2],
            ratio: [6.0; 2],
            driven_wheel: [0; 2],
            count: [0; 2],
            left: [0; 12],
            right: [0; 12],
        }
    }
}

/// One wheel, on a child entity of the vehicle. Its `Transform` is written each tick to show
/// where the wheel is.
///
/// ```
/// use valkyrie_vehicle::Wheel;
///
/// assert_eq!(Wheel::default().suspension_direction, [0.0, -1.0, 0.0]);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct Wheel {
    /// Its number in the vehicle, from 0 without gaps. Differentials and tracks name it.
    #[field(units = "1", max = 23.0)]
    pub number: u32,
    /// Where the suspension is fixed, from the chassis entity's position.
    #[field(units = "m")]
    pub position: [f32; 3],
    /// Which way the suspension stretches, length 1.
    #[field(units = "1")]
    pub suspension_direction: [f32; 3],
    /// What it steers about, length 1.
    #[field(units = "1")]
    pub steering_axis: [f32; 3],
    /// Radius of the tyre.
    #[field(units = "m", min = 0.01)]
    pub radius: f32,
    /// Width of the tyre.
    #[field(units = "m", min = 0.01)]
    pub width: f32,
    /// Shortest the suspension gets.
    #[field(units = "m", min = 0.0)]
    pub suspension_min: f32,
    /// Longest the suspension gets.
    #[field(units = "m", min = 0.0)]
    pub suspension_max: f32,
    /// How far the spring is compressed at its longest.
    #[field(units = "m", min = 0.0)]
    pub preload: f32,
    /// 0: `spring` is a frequency in Hz and `damper` a damping ratio. 1: stiffness in N/m and
    /// damping in N*s/m.
    #[field(units = "1", max = 1.0)]
    pub spring_mode: u8,
    /// The spring, as `spring_mode` says.
    #[field(units = "Hz or N/m", min = 0.0)]
    pub spring: f32,
    /// The damper, as `spring_mode` says.
    #[field(units = "1 or N*s/m", min = 0.0)]
    pub damper: f32,
    /// Resistance of the wheel to changing speed.
    #[field(units = "kg*m2", min = 0.001)]
    pub inertia: f32,
    /// How fast it slows by itself.
    #[field(units = "1/s", min = 0.0)]
    pub angular_damping: f32,
    /// The furthest it steers; 0 for a wheel that does not.
    #[field(units = "rad", min = 0.0)]
    pub max_steer: f32,
    /// Torque of the brake at `VehicleInput.brake` 1.
    #[field(units = "N*m", min = 0.0)]
    pub brake_torque: f32,
    /// Torque of the handbrake at 1; 0 for a wheel without one.
    #[field(units = "N*m", min = 0.0)]
    pub handbrake_torque: f32,
    /// Forward friction against slip ratio: pairs in rising order of slip.
    #[field(units = "1")]
    pub longitudinal: [[f32; 2]; 4],
    /// How many pairs of `longitudinal` are used.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub longitudinal_points: u32,
    /// Sideways friction against slip angle in degrees.
    #[field(units = "1")]
    pub lateral: [[f32; 2]; 4],
    /// How many pairs of `lateral` are used.
    #[field(units = "1", min = 0.0, max = 4.0)]
    pub lateral_points: u32,
    /// Forward friction of a wheel in a track.
    #[field(units = "1", min = 0.0)]
    pub track_longitudinal: f32,
    /// Sideways friction of a wheel in a track.
    #[field(units = "1", min = 0.0)]
    pub track_lateral: f32,
    /// The wheel's own up before steering; tilting it gives camber.
    #[field(units = "1")]
    pub wheel_up: [f32; 3],
    /// The wheel's own forward before steering; turning it gives toe.
    #[field(units = "1")]
    pub wheel_forward: [f32; 3],
    /// Where suspension and tyre forces act, from the chassis, when `use_force_point`.
    #[field(units = "m")]
    pub force_point: [f32; 3],
    /// Otherwise they act where the wheel touches the ground.
    pub use_force_point: bool,
}

impl Default for Wheel {
    fn default() -> Self {
        Wheel {
            number: 0,
            position: [0.0; 3],
            suspension_direction: [0.0, -1.0, 0.0],
            steering_axis: [0.0, 1.0, 0.0],
            radius: 0.3,
            width: 0.1,
            suspension_min: 0.3,
            suspension_max: 0.5,
            preload: 0.0,
            spring_mode: 0,
            spring: 1.5,
            damper: 0.5,
            inertia: 0.9,
            angular_damping: 0.2,
            max_steer: 70f32.to_radians(),
            brake_torque: 1500.0,
            handbrake_torque: 4000.0,
            longitudinal: [[0.0, 0.0], [0.06, 1.2], [0.2, 1.0], [0.0, 0.0]],
            longitudinal_points: 3,
            lateral: [[0.0, 0.0], [3.0, 1.2], [20.0, 1.0], [0.0, 0.0]],
            lateral_points: 3,
            track_longitudinal: 4.0,
            track_lateral: 2.0,
            wheel_up: [0.0, 1.0, 0.0],
            wheel_forward: [0.0, 0.0, 1.0],
            force_point: [0.0; 3],
            use_force_point: false,
        }
    }
}

/// What the driver asks. All zero asks nothing. Anything else wakes a parked vehicle.
///
/// Throttle never means reverse and braking never selects it: `reverse` does. A control the
/// vehicle does not have is an error.
///
/// ```
/// use valkyrie_vehicle::VehicleInput;
///
/// let backing_up = VehicleInput { throttle: 0.3, reverse: true, ..VehicleInput::default() };
/// # let _ = backing_up;
/// ```
#[derive(Component, Clone, Copy, PartialEq, Default, Debug)]
pub struct VehicleInput {
    /// The accelerator. Cars and motorcycles.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub throttle: f32,
    /// The brake. All vehicles.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub brake: f32,
    /// Drives backwards. Needs a reverse gear.
    pub reverse: bool,
    /// Right is positive. Cars and motorcycles.
    #[field(units = "1", min = -1.0, max = 1.0)]
    pub steer: f32,
    /// The handbrake. A vehicle without one on any wheel refuses it; a tracked vehicle brakes.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub handbrake: f32,
    /// Drive of the left track, backwards when negative. Tracked vehicles. Opposite signs turn
    /// on the spot; both zero is no drive.
    #[field(units = "1", min = -1.0, max = 1.0)]
    pub left_track: f32,
    /// Drive of the right track.
    #[field(units = "1", min = -1.0, max = 1.0)]
    pub right_track: f32,
    /// The gear of a manual gearbox: -1 reverse, 0 neutral.
    #[field(units = "1")]
    pub gear: i32,
    /// How far the clutch of a manual gearbox is engaged.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub clutch: f32,
}

/// What makes a car behave like a road car: how its tyres share their grip, what the air and
/// the road take from it, and how its gearbox and steering treat the driver. All zero, as here,
/// leaves them as the plain model has them.
///
/// ```
/// use valkyrie_vehicle::Handling;
///
/// assert_eq!(Handling::default().combined, 0.0);
/// ```
/// Motorcycles use all of it but `steer_fade` and `self_steer`. Tracked vehicles use only the air,
/// `rolling`, `stability` and `skid_marks`.
#[derive(Component, Clone, Copy, PartialEq, Default, Debug)]
pub struct Handling {
    /// How much the grip spent driving or braking is taken from turning: 0 none, 1 all of it.
    /// With it, braking or powering hard in a turn lets an end slide.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub combined: f32,
    /// Part of its grip per newton a tyre loses when it carries twice its share of the weight.
    #[field(units = "1", min = 0.0, max = 0.5)]
    pub load_sensitivity: f32,
    /// Drag coefficient times frontal area; it sets the top speed.
    #[field(units = "m2", min = 0.0)]
    pub drag_area: f32,
    /// Lift coefficient times area, pushing down.
    #[field(units = "m2", min = 0.0)]
    pub downforce_area: f32,
    /// Rolling resistance as a part of the weight; 0.012 on a road.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub rolling: f32,
    /// The speed at which full lock turns the wheels half as far; 0: the same at any speed.
    #[field(units = "m/s", min = 0.0)]
    pub steer_fade: f32,
    /// How far the front wheels swing towards where the car is going when it slides, as a loose
    /// steering wheel does: 0 not at all, 1 all the way. It catches a tail that has come round.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub self_steer: f32,
    /// Traction control: how much of the pedal is taken back while a driven tyre spins.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub traction: f32,
    /// Stability control: how strongly the turning is damped while the car slides further out of
    /// line. The handbrake switches it off.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub stability: f32,
    /// Anti-lock brakes: the brake pedal does not lock a wheel. The handbrake still does.
    pub abs: bool,
    /// A sliding tyre leaves a dark mark on the road, which stays 20 s. Only for show.
    pub skid_marks: bool,
    /// The automatic gearbox changes up early under a light foot, holds a gear to the top
    /// under a heavy one, drops a gear when the pedal is floored and matches the revs.
    pub by_pedal: bool,
}

/// Engine, gearbox and balance of a vehicle as they run. The engine writes it.
///
/// ```
/// use valkyrie_vehicle::VehicleState;
///
/// assert_eq!(VehicleState::default().gear, 0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Debug)]
pub struct VehicleState {
    /// Engine speed.
    #[field(units = "rev/min")]
    pub rpm: f32,
    /// The gear: -1 reverse, 0 neutral.
    #[field(units = "1")]
    pub gear: i32,
    /// How far the clutch is engaged, 0 to 1.
    #[field(units = "1")]
    pub clutch: f32,
    /// Time left of a shift.
    #[field(units = "s")]
    pub switch_left: f32,
    /// Time left until the clutch has closed.
    #[field(units = "s")]
    pub release_left: f32,
    /// Time left until it may shift again.
    #[field(units = "s")]
    pub latency_left: f32,
    /// Ticks driven.
    #[field(units = "1")]
    pub steps: u32,
    /// Length of the last tick.
    #[field(units = "s")]
    pub previous_dt: f32,
    /// Speed of each track.
    #[field(units = "rad/s")]
    pub track_velocity: [f32; 2],
    /// The way up a motorcycle leans towards.
    #[field(units = "1")]
    pub target_lean: [f32; 3],
    /// The lasting lean error added up.
    #[field(units = "1")]
    pub lean_integral: f32,
    /// The balancing push already given in this tick.
    #[field(units = "1")]
    pub lean_applied: f32,
    /// How many wheels touch the ground.
    #[field(units = "1")]
    pub wheels_on_ground: u32,
    /// Ticks it has stood still with nothing asked of it; after 60 it is put to sleep.
    #[field(units = "1")]
    pub still: u32,
}

impl Default for VehicleState {
    fn default() -> Self {
        VehicleState {
            rpm: 0.0,
            gear: 0,
            clutch: 1.0,
            switch_left: 0.0,
            release_left: 0.0,
            latency_left: 0.0,
            steps: 0,
            previous_dt: 0.0,
            track_velocity: [0.0; 2],
            target_lean: [0.0, 1.0, 0.0],
            lean_integral: 0.0,
            lean_applied: 0.0,
            wheels_on_ground: 0,
            still: 0,
        }
    }
}

/// A wheel as it runs. The engine writes it.
///
/// ```
/// use valkyrie_vehicle::WheelState;
///
/// assert!(!WheelState::default().on_ground);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Default, Debug)]
pub struct WheelState {
    /// How fast it spins.
    #[field(units = "rad/s")]
    pub angular_velocity: f32,
    /// How far it has turned.
    #[field(units = "rad")]
    pub angle: f32,
    /// How far it is steered; positive turns left.
    #[field(units = "rad")]
    pub steer: f32,
    /// How long the suspension is.
    #[field(units = "m")]
    pub suspension_length: f32,
    /// Whether it touches the ground.
    pub on_ground: bool,
    /// What it stands on.
    pub ground: StableId,
    /// Where it touches.
    #[field(units = "m")]
    pub point: [f64; 3],
    /// The ground's normal there.
    #[field(units = "1")]
    pub normal: [f32; 3],
    /// The tyre's sideways direction there.
    #[field(units = "1")]
    pub lateral: [f32; 3],
    /// The ground's friction.
    #[field(units = "1")]
    pub ground_friction: f32,
    /// Push of the spring in the last tick.
    #[field(units = "N*s")]
    pub suspension_impulse: f32,
    /// Push of the suspension's end stop in the last tick.
    #[field(units = "N*s")]
    pub stop_impulse: f32,
    /// Push of the tyre forwards in the last tick.
    #[field(units = "N*s")]
    pub longitudinal_impulse: f32,
    /// Push of the tyre sideways in the last tick.
    #[field(units = "N*s")]
    pub lateral_impulse: f32,
    /// Slip ratio of the tyre.
    #[field(units = "1")]
    pub longitudinal_slip: f32,
    /// Angle between where the wheel points and where it moves.
    #[field(units = "rad")]
    pub lateral_slip: f32,
}

/// How wet the roads are. Wet ground grips less, for every vehicle: put one on any entity, such as
/// the one that sets the weather. Of several, the wettest counts; with none the roads are dry.
///
/// ```
/// use valkyrie_vehicle::RoadWetness;
///
/// assert_eq!(RoadWetness::default().amount, 0.0);
/// ```
#[derive(Component, Clone, Copy, PartialEq, Default, Debug)]
pub struct RoadWetness {
    /// 0 is dry. 1 is wet through, where a tyre has about 0.7 of its grip: an estimate for road
    /// tyres on wet asphalt.
    #[field(units = "1", min = 0.0, max = 1.0)]
    pub amount: f32,
}

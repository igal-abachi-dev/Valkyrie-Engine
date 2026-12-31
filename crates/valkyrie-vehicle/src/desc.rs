//! What the driving model takes a vehicle to be. Made from components each tick.
//! Axes follow Jolt: y up, z forward, so the car's right is -x. All values are SI.

pub const MAX_WHEELS: usize = 24;
pub const MAX_CURVE: usize = 4;

/// Piecewise linear, held constant beyond its ends.
#[derive(Clone, Copy, Debug)]
pub struct Curve {
    pub n: i32,
    pub points: [[f32; 2]; MAX_CURVE],
}

impl Curve {
    pub fn new(points: &[[f32; 2]]) -> Self {
        let mut c = Curve { n: points.len() as i32, points: [[0.0; 2]; MAX_CURVE] };
        c.points[..points.len()].copy_from_slice(points);
        c
    }

    /// Where the curve is highest: the first such point.
    pub fn peak_at(&self) -> f32 {
        let points = &self.points[..self.n.max(0) as usize];
        points.iter().fold([0.0f32, 0.0], |best, p| if p[1] > best[1] { *p } else { best })[0]
    }

    pub fn value(&self, x: f32) -> f32 {
        let p = &self.points[..self.n as usize];
        if p.is_empty() {
            return 0.0;
        }
        if x <= p[0][0] {
            return p[0][1];
        }
        for w in p.windows(2) {
            if x <= w[1][0] {
                return w[0][1] + (x - w[0][0]) / (w[1][0] - w[0][0]) * (w[1][1] - w[0][1]);
            }
        }
        p[p.len() - 1][1]
    }
}

#[derive(Clone, Copy, Debug)]
pub struct WheelDesc {
    /// Suspension attachment point, relative to the body origin (its centre of mass).
    pub position: [f32; 3],
    pub suspension_direction: [f32; 3],
    pub steering_axis: [f32; 3],
    pub radius: f32,
    pub width: f32,
    pub suspension_min: f32,
    pub suspension_max: f32,
    pub preload: f32,
    /// 0: `spring` is a frequency in Hz and `damper` a damping ratio. 1: stiffness N/m and damping Ns/m.
    pub spring_mode: i32,
    pub spring: f32,
    pub damper: f32,
    pub inertia: f32,
    pub angular_damping: f32,
    pub max_steer: f32,
    pub brake_torque: f32,
    pub handbrake_torque: f32,
    /// Friction against slip ratio (longitudinal) and slip angle in degrees (lateral).
    pub longitudinal: Curve,
    pub lateral: Curve,
    /// Tracked vehicles use fixed friction numbers instead of curves.
    pub track_longitudinal: f32,
    pub track_lateral: f32,
    /// The wheel's own axes before steering. Tilting `wheel_up` gives camber, turning
    /// `wheel_forward` gives toe.
    pub wheel_up: [f32; 3],
    pub wheel_forward: [f32; 3],
    /// Where suspension and tyre forces act on the body, if `use_force_point` is 1.
    /// Otherwise they act where the wheel touches the ground.
    pub force_point: [f32; 3],
    pub use_force_point: i32,
}

impl Default for WheelDesc {
    fn default() -> Self {
        WheelDesc {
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
            longitudinal: Curve::new(&[[0.0, 0.0], [0.06, 1.2], [0.2, 1.0]]),
            lateral: Curve::new(&[[0.0, 0.0], [3.0, 1.2], [20.0, 1.0]]),
            track_longitudinal: 4.0,
            track_lateral: 2.0,
            wheel_up: [0.0, 1.0, 0.0],
            wheel_forward: [0.0, 0.0, 1.0],
            force_point: [0.0; 3],
            use_force_point: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct EngineDesc {
    pub max_torque: f32,
    pub min_rpm: f32,
    pub max_rpm: f32,
    pub inertia: f32,
    pub angular_damping: f32,
    /// Fraction of `max_torque` against rpm / `max_rpm`.
    pub torque: Curve,
}

impl Default for EngineDesc {
    fn default() -> Self {
        EngineDesc {
            max_torque: 500.0,
            min_rpm: 1000.0,
            max_rpm: 6000.0,
            inertia: 0.5,
            angular_damping: 0.2,
            torque: Curve::new(&[[0.0, 0.8], [0.66, 1.0], [1.0, 0.8]]),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TransmissionDesc {
    pub automatic: i32,
    pub n_forward: i32,
    pub forward: [f32; 8],
    pub n_reverse: i32,
    pub reverse: [f32; 4],
    pub switch_time: f32,
    pub clutch_release_time: f32,
    pub switch_latency: f32,
    pub shift_up_rpm: f32,
    pub shift_down_rpm: f32,
    pub clutch_strength: f32,
}

impl TransmissionDesc {
    pub fn gears(&mut self, forward: &[f32], reverse: &[f32]) {
        self.n_forward = forward.len() as i32;
        self.forward[..forward.len()].copy_from_slice(forward);
        self.n_reverse = reverse.len() as i32;
        self.reverse[..reverse.len()].copy_from_slice(reverse);
    }
}

impl Default for TransmissionDesc {
    fn default() -> Self {
        let mut t = TransmissionDesc {
            automatic: 1,
            n_forward: 0,
            forward: [0.0; 8],
            n_reverse: 0,
            reverse: [0.0; 4],
            switch_time: 0.5,
            clutch_release_time: 0.3,
            switch_latency: 0.5,
            shift_up_rpm: 4000.0,
            shift_down_rpm: 2000.0,
            clutch_strength: 10.0,
        };
        t.gears(&[2.66, 1.78, 1.3, 1.0, 0.74], &[-2.9]);
        t
    }
}

#[derive(Clone, Copy, Debug)]
pub struct DifferentialDesc {
    /// Wheel indices; -1 for no wheel on that side.
    pub left: i32,
    pub right: i32,
    pub ratio: f32,
    pub split: f32,
    /// Fastest / slowest wheel speed at which all torque goes to the slower one; f32::MAX for open.
    pub limited_slip: f32,
    pub torque_ratio: f32,
}

impl Default for DifferentialDesc {
    fn default() -> Self {
        DifferentialDesc { left: -1, right: -1, ratio: 3.42, split: 0.5, limited_slip: 1.4, torque_ratio: 1.0 }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct AntiRollBarDesc {
    pub left: i32,
    pub right: i32,
    pub stiffness: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct LeanDesc {
    pub max_lean: f32,
    pub spring: f32,
    pub damping: f32,
    pub integration: f32,
    pub integration_decay: f32,
    pub smoothing: f32,
}

impl Default for LeanDesc {
    fn default() -> Self {
        LeanDesc {
            max_lean: 45f32.to_radians(),
            spring: 5000.0,
            damping: 1000.0,
            integration: 0.0,
            integration_decay: 4.0,
            smoothing: 0.8,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TrackDesc {
    pub inertia: f32,
    pub angular_damping: f32,
    pub brake_torque: f32,
    pub ratio: f32,
    pub driven_wheel: i32,
    pub n_wheels: i32,
    pub wheels: [i32; 12],
}

impl Default for TrackDesc {
    fn default() -> Self {
        TrackDesc {
            inertia: 10.0,
            angular_damping: 0.5,
            brake_torque: 15000.0,
            ratio: 6.0,
            driven_wheel: 0,
            n_wheels: 0,
            wheels: [0; 12],
        }
    }
}

pub const WHEELED: i32 = 0;
pub const MOTORCYCLE: i32 = 1;
pub const TRACKED: i32 = 2;

pub const CAST_RAY: i32 = 0;
pub const CAST_SPHERE: i32 = 1;
pub const CAST_CYLINDER: i32 = 2;

/// What makes a car behave like a road car. All zero leaves the model as the spike had it.
#[derive(Clone, Copy, Debug, Default)]
pub struct HandlingDesc {
    /// How wet the road is, 0 to 1.
    pub wet: f32,
    /// How much the grip spent driving or braking is taken from turning, 0 to 1.
    pub combined: f32,
    /// Part of its grip per newton a tyre loses when it carries twice its share of the weight.
    pub load_sensitivity: f32,
    /// Drag coefficient times frontal area, m^2.
    pub drag_area: f32,
    /// Lift coefficient times area pushing down, m^2.
    pub downforce_area: f32,
    /// Rolling resistance as a part of the weight.
    pub rolling: f32,
    /// Speed in m/s at which full lock steers half as far.
    pub steer_fade: f32,
    /// How far the front wheels follow where the car is going, as a loose steering wheel does.
    pub self_steer: f32,
    /// Eases the pedal while a driven tyre spins, 0 to 1.
    pub traction: f32,
    /// Damps the turning while the car slides further out of line, 0 to 1.
    pub stability: f32,
    /// The pedal does not lock a wheel.
    pub abs: bool,
    /// A sliding tyre leaves a mark on the road. Only for show.
    pub skid_marks: bool,
    /// The automatic gearbox shifts by how hard the pedal is pressed.
    pub by_pedal: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct VehicleDesc {
    pub kind: i32,
    pub mass: f32,
    /// Principal moments about the centre of mass.
    pub inertia: [f32; 3],
    /// Chassis box: half sizes, and its centre relative to the centre of mass.
    pub half: [f32; 3],
    pub box_centre: [f32; 3],
    /// Body pitch and roll beyond this are pushed back; pi or more turns it off.
    pub max_pitch_roll: f32,
    pub n_wheels: i32,
    pub wheels: [WheelDesc; MAX_WHEELS],
    pub engine: EngineDesc,
    pub transmission: TransmissionDesc,
    pub n_differentials: i32,
    pub differentials: [DifferentialDesc; 4],
    /// Limited slip between the differentials.
    pub centre_limited_slip: f32,
    pub n_anti_roll: i32,
    pub anti_roll: [AntiRollBarDesc; 4],
    pub lean: LeanDesc,
    pub tracks: [TrackDesc; 2],
    pub cast: i32,
    pub cast_radius: f32,
    pub handling: HandlingDesc,
}

impl Default for VehicleDesc {
    fn default() -> Self {
        VehicleDesc {
            kind: WHEELED,
            mass: 1500.0,
            inertia: [2500.0, 2700.0, 600.0],
            half: [0.9, 0.5, 2.0],
            box_centre: [0.0; 3],
            max_pitch_roll: std::f32::consts::PI,
            n_wheels: 0,
            wheels: [WheelDesc::default(); MAX_WHEELS],
            engine: EngineDesc::default(),
            transmission: TransmissionDesc::default(),
            n_differentials: 0,
            differentials: [DifferentialDesc::default(); 4],
            centre_limited_slip: 1.4,
            n_anti_roll: 0,
            anti_roll: [AntiRollBarDesc::default(); 4],
            lean: LeanDesc::default(),
            tracks: [TrackDesc::default(); 2],
            cast: CAST_RAY,
            cast_radius: 0.0,
            handling: HandlingDesc::default(),
        }
    }
}

impl VehicleDesc {
    pub fn wheel(&mut self, w: WheelDesc) -> i32 {
        self.wheels[self.n_wheels as usize] = w;
        self.n_wheels += 1;
        self.n_wheels - 1
    }

    pub fn differential(&mut self, d: DifferentialDesc) {
        self.differentials[self.n_differentials as usize] = d;
        self.n_differentials += 1;
    }
}

/// What the driver asks, in the model's own terms.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Input {
    /// -1..1; negative drives backwards with an automatic gearbox.
    pub forward: f32,
    /// -1..1; positive steers right. Cars and motorcycles.
    pub right: f32,
    pub brake: f32,
    pub handbrake: f32,
    /// Tracked vehicles steer by these, -1..1.
    pub left_ratio: f32,
    pub right_ratio: f32,
}

//! The vehicles of spike 14: PhysX's example car, and Jolt's sample motorcycle and tank.

use crate::desc::*;
use valkyrie_core::Vec3;

/// PhysX's four-wheel-drive example car, as in spike 12.
pub fn car() -> VehicleDesc {
    let mut d = VehicleDesc {
        mass: 2014.4,
        inertia: [3200.0, 3414.0, 750.0],
        half: [0.84, 0.65, 2.47],
        box_centre: [0.0, 0.28, -0.224],
        ..Default::default()
    };
    for i in 0..4 {
        let front = i < 2;
        d.wheel(WheelDesc {
            position: [if i % 2 == 1 { -0.795 } else { 0.795 }, -0.108, if front { 1.269 } else { -1.594 }],
            radius: 0.3433,
            width: 0.315,
            suspension_min: 0.0,
            suspension_max: 0.2211,
            spring_mode: 1,
            spring: 32833.3,
            damper: 8528.1,
            inertia: 1.1717,
            // 30 degrees, written as the spike wrote it: the recorded numbers come from this value.
            #[allow(clippy::approx_constant)]
            max_steer: if front { 0.5236 } else { 0.0 },
            brake_torque: 1875.0,
            handbrake_torque: if front { 0.0 } else { 4000.0 },
            longitudinal: Curve::new(&[[0.0, 0.0], [0.23, 1.0], [1.0, 1.0]]),
            lateral: Curve::new(&[[0.0, 0.0], [2.7, 1.0], [90.0, 1.0]]),
            ..Default::default()
        });
    }
    d.engine = EngineDesc {
        max_torque: 500.0,
        min_rpm: 100.0,
        max_rpm: 5730.0,
        inertia: 1.0,
        angular_damping: 0.15,
        torque: Curve::new(&[[0.0, 1.0], [1.0, 1.0]]),
    };
    d.transmission.gears(&[4.0, 2.0, 1.5, 1.1, 1.0], &[-4.0]);
    d.transmission.shift_up_rpm = 3724.0;
    d.transmission.shift_down_rpm = 2865.0;
    for axle in 0..2 {
        d.differential(DifferentialDesc {
            left: axle * 2,
            right: axle * 2 + 1,
            ratio: 4.0,
            torque_ratio: 0.5,
            ..Default::default()
        });
    }
    d
}

pub fn with_anti_roll(mut d: VehicleDesc) -> VehicleDesc {
    d.n_anti_roll = 2;
    d.anti_roll[0] = AntiRollBarDesc { left: 0, right: 1, stiffness: 1000.0 };
    d.anti_roll[1] = AntiRollBarDesc { left: 2, right: 3, stiffness: 1000.0 };
    d
}

/// Jolt's sample motorcycle. Positions are relative to its centre of mass, 0.3 m under the box.
pub fn motorcycle() -> VehicleDesc {
    let mut d = VehicleDesc {
        kind: MOTORCYCLE,
        mass: 240.0,
        inertia: [41.6, 16.0, 32.0],
        half: [0.2, 0.3, 0.4],
        box_centre: [0.0, 0.3, 0.0],
        max_pitch_roll: 60f32.to_radians(),
        cast: CAST_CYLINDER,
        ..Default::default()
    };
    let caster = 30f32.to_radians().tan();
    let fork = Vec3::new(0.0, -1.0, caster).normalize();
    d.wheel(WheelDesc {
        position: [0.0, 0.03, 0.75],
        suspension_direction: fork.to_array(),
        steering_axis: (-fork).to_array(),
        radius: 0.31,
        width: 0.05,
        max_steer: 30f32.to_radians(),
        brake_torque: 500.0,
        ..Default::default()
    });
    d.wheel(WheelDesc {
        position: [0.0, 0.03, -0.75],
        radius: 0.31,
        width: 0.05,
        spring: 2.0,
        max_steer: 0.0,
        brake_torque: 250.0,
        ..Default::default()
    });
    d.engine = EngineDesc { max_torque: 150.0, min_rpm: 1000.0, max_rpm: 10000.0, ..Default::default() };
    d.transmission.gears(&[2.27, 1.63, 1.3, 1.09, 0.96, 0.88], &[-4.0]);
    d.transmission.shift_down_rpm = 2000.0;
    d.transmission.shift_up_rpm = 8000.0;
    d.transmission.clutch_strength = 2.0;
    d.differential(DifferentialDesc { left: -1, right: 1, ratio: 1.93 * 40.0 / 16.0, ..Default::default() });
    d
}

/// Jolt's sample tank, without its turret.
pub fn tank() -> VehicleDesc {
    let mut d = VehicleDesc {
        kind: TRACKED,
        mass: 4000.0,
        inertia: [14987.0, 17507.0, 5187.0],
        half: [1.7, 0.5, 3.2],
        box_centre: [0.0, 0.5, 0.0],
        max_pitch_roll: 60f32.to_radians(),
        ..Default::default()
    };
    let along = [2.95, 2.1, 1.4, 0.7, 0.0, -0.7, -1.4, -2.1, -2.75];
    for t in 0..2usize {
        let mut track = TrackDesc { n_wheels: along.len() as i32, ..Default::default() };
        for (i, &z) in along.iter().enumerate() {
            let end = i == 0 || i == along.len() - 1;
            track.wheels[i] = d.wheel(WheelDesc {
                position: [if t == 0 { 1.7 } else { -1.7 }, if end { 0.5 } else { 0.2 }, z],
                suspension_max: if end { 0.3 } else { 0.5 },
                spring: 1.0,
                ..Default::default()
            });
        }
        track.driven_wheel = track.wheels[along.len() - 1];
        d.tracks[t] = track;
    }
    d.engine = EngineDesc { max_torque: 500.0, min_rpm: 500.0, max_rpm: 4000.0, ..Default::default() };
    d.transmission.gears(&[4.0, 3.0, 2.0, 1.0], &[-4.0, -3.0]);
    d.transmission.shift_down_rpm = 1000.0;
    d.transmission.shift_up_rpm = 3500.0;
    d
}

/// What one road car is, in the figures a maker or a road test publishes, and a few that have
/// to be estimated. SI units, with the gear ratios as the gearbox has them.
struct RoadCar {
    mass: f32,
    /// Part of the weight on the front wheels.
    front: f32,
    wheelbase: f32,
    track: f32,
    /// Height of the centre of mass over the road. Estimated.
    height: f32,
    /// Principal moments: pitch, yaw, roll. Estimated.
    inertia: [f32; 3],
    /// Length, width.
    size: [f32; 2],
    tyre_radius: f32,
    tyre_width: f32,
    torque: f32,
    /// Of the engine and flywheel, kg*m2. Estimated.
    flywheel: f32,
    rpm: [f32; 2],
    curve: [[f32; 2]; 4],
    gears: &'static [f32],
    final_drive: f32,
    /// Part of the torque on the front wheels: 1 front driven, 0 rear driven.
    drive_front: f32,
    limited_slip: f32,
    /// Braking torque of one front and one rear wheel. Set to meet the braking distance.
    brakes: [f32; 2],
    /// Friction of the tyre at its best and sliding, driving and braking, then turning.
    grip: [[f32; 2]; 2],
    shift_time: f32,
    handling: HandlingDesc,
}

fn road_car(car: &RoadCar) -> VehicleDesc {
    let (spring, sag) = (1.8_f32, 9.81 / (std::f32::consts::TAU * 1.8).powi(2));
    let longest = 0.25;
    let [front_z, rear_z] = [car.wheelbase * (1.0 - car.front), -car.wheelbase * car.front];
    let attach = longest - sag + car.tyre_radius - car.height;
    let clearance = 0.14 - car.height;
    let mut d = VehicleDesc {
        mass: car.mass,
        inertia: car.inertia,
        half: [car.size[1] / 2.0, 0.45, car.size[0] / 2.0],
        box_centre: [0.0, clearance + 0.45, (front_z + rear_z) / 2.0],
        handling: car.handling,
        ..Default::default()
    };
    for i in 0..4 {
        let front = i < 2;
        let x = car.track / 2.0;
        let [long, lat] = car.grip;
        d.wheel(WheelDesc {
            position: [if i % 2 == 1 { -x } else { x }, attach, if front { front_z } else { rear_z }],
            radius: car.tyre_radius,
            width: car.tyre_width,
            suspension_min: 0.08,
            suspension_max: longest,
            spring,
            damper: 0.7,
            inertia: 1.2,
            angular_damping: 0.05,
            max_steer: if front { 0.6 } else { 0.0 },
            brake_torque: car.brakes[usize::from(!front)],
            handbrake_torque: if front { 0.0 } else { 3500.0 },
            longitudinal: Curve::new(&[[0.0, 0.0], [0.1, long[0]], [1.0, long[1]]]),
            lateral: Curve::new(&[[0.0, 0.0], [7.0, lat[0]], [35.0, lat[1]]]),
            ..Default::default()
        });
    }
    d.engine = EngineDesc {
        max_torque: car.torque,
        min_rpm: car.rpm[0],
        max_rpm: car.rpm[1],
        inertia: car.flywheel,
        angular_damping: 0.05,
        torque: Curve::new(&car.curve),
    };
    d.transmission.gears(car.gears, &[-car.gears[0]]);
    d.transmission.switch_time = car.shift_time;
    d.transmission.clutch_release_time = car.shift_time.max(0.05);
    d.transmission.switch_latency = 0.3;
    d.transmission.shift_up_rpm = 0.93 * car.rpm[1];
    d.transmission.shift_down_rpm = 0.28 * car.rpm[1];
    for (axle, share) in [car.drive_front, 1.0 - car.drive_front].into_iter().enumerate() {
        if share > 0.0 {
            d.differential(DifferentialDesc {
                left: axle as i32 * 2,
                right: axle as i32 * 2 + 1,
                ratio: car.final_drive,
                torque_ratio: share,
                limited_slip: car.limited_slip,
                ..Default::default()
            });
        }
    }
    d.n_anti_roll = 2;
    d.anti_roll[0] = AntiRollBarDesc { left: 0, right: 1, stiffness: 9000.0 };
    d.anti_roll[1] = AntiRollBarDesc { left: 2, right: 3, stiffness: 7000.0 };
    d
}

/// A front driven hatchback with a twin clutch box, after the Hyundai i30 N with the 8 speed
/// N DCT: 206 kW, 392 N*m, the maker's gear ratios. 0 to 100 km/h in 5.4 s.
pub fn hot_hatch() -> VehicleDesc {
    road_car(&RoadCar {
        mass: 1540.0,
        front: 0.61,
        wheelbase: 2.65,
        track: 1.55,
        height: 0.52,
        inertia: [2400.0, 2600.0, 600.0],
        size: [4.34, 1.80],
        tyre_radius: 0.324,
        tyre_width: 0.235,
        torque: 392.0,
        flywheel: 0.15,
        rpm: [900.0, 6750.0],
        curve: [[0.15, 0.55], [0.31, 1.0], [0.70, 1.0], [1.0, 0.72]],
        // 3rd, 4th, 7th and 8th have their own final drive; here each is brought to the one.
        gears: &[3.714, 2.261, 1.553, 1.158, 0.927, 0.767, 0.627, 0.499],
        final_drive: 3.8,
        drive_front: 1.0,
        limited_slip: 1.3,
        brakes: [2300.0, 1000.0],
        grip: [[1.65, 1.5], [1.25, 1.1]],
        shift_time: 0.08,
        handling: HandlingDesc {
            wet: 0.0,
            combined: 0.8,
            load_sensitivity: 0.12,
            drag_area: 0.72,
            downforce_area: 0.1,
            rolling: 0.012,
            steer_fade: 16.0,
            self_steer: 0.6,
            traction: 0.5,
            stability: 0.5,
            abs: true,
            skid_marks: true,
            by_pedal: true,
        },
    })
}

/// A rear driven coupe, after the 2024 Subaru BRZ with the manual box: 170 kW, 250 N*m, the
/// maker's gear ratios. 0 to 100 km/h in about 6.3 s. Its tail is the easiest to bring round.
pub fn sport_coupe() -> VehicleDesc {
    road_car(&RoadCar {
        mass: 1355.0,
        front: 0.53,
        wheelbase: 2.575,
        track: 1.52,
        height: 0.46,
        inertia: [1900.0, 2100.0, 500.0],
        size: [4.26, 1.78],
        tyre_radius: 0.315,
        tyre_width: 0.215,
        torque: 250.0,
        flywheel: 0.12,
        rpm: [850.0, 7500.0],
        curve: [[0.13, 0.65], [0.3, 0.88], [0.49, 1.0], [1.0, 0.88]],
        gears: &[3.626, 2.189, 1.541, 1.213, 1.0, 0.767],
        final_drive: 4.1,
        drive_front: 0.0,
        limited_slip: 1.5,
        brakes: [1800.0, 1100.0],
        grip: [[1.45, 1.3], [1.18, 1.0]],
        shift_time: 0.12,
        handling: HandlingDesc {
            wet: 0.0,
            combined: 0.85,
            load_sensitivity: 0.12,
            drag_area: 0.56,
            downforce_area: 0.05,
            rolling: 0.012,
            steer_fade: 18.0,
            self_steer: 0.75,
            traction: 0.3,
            stability: 0.2,
            abs: true,
            skid_marks: true,
            by_pedal: true,
        },
    })
}

/// An all wheel driven electric saloon, after the 2024 Tesla Model 3 Performance: 380 kW,
/// 741 N*m, one gear. 0 to 100 km/h in 3.1 s. The reduction is estimated.
pub fn electric_sedan() -> VehicleDesc {
    road_car(&RoadCar {
        mass: 1925.0,
        front: 0.49,
        wheelbase: 2.875,
        track: 1.6,
        height: 0.44,
        inertia: [3100.0, 3300.0, 750.0],
        size: [4.72, 1.85],
        tyre_radius: 0.336,
        tyre_width: 0.255,
        torque: 741.0,
        flywheel: 0.05,
        rpm: [10.0, 19000.0],
        curve: [[0.0, 1.0], [0.26, 1.0], [0.5, 0.52], [1.0, 0.26]],
        gears: &[9.0],
        final_drive: 1.0,
        drive_front: 0.45,
        limited_slip: 1.4,
        brakes: [2700.0, 1400.0],
        grip: [[1.65, 1.5], [1.28, 1.15]],
        shift_time: 0.05,
        handling: HandlingDesc {
            wet: 0.0,
            combined: 0.7,
            load_sensitivity: 0.1,
            drag_area: 0.49,
            downforce_area: 0.05,
            rolling: 0.01,
            steer_fade: 16.0,
            self_steer: 0.6,
            traction: 0.9,
            stability: 0.7,
            abs: true,
            skid_marks: true,
            by_pedal: false,
        },
    })
}

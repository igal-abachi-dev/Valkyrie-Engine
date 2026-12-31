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

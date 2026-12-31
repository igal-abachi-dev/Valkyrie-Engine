//! The driving tests of spike 14, run through the engine's components.
//!
//! The numbers are what this module gives. They were the spike's (`results.txt`, within 2 % of
//! Jolt) until the tyres were given their peak grip at low slip, which stops a wheel spinning
//! one tick and gripping the next. Lines that moved say what the spike had.

mod common;

use common::*;
use valkyrie_core::{Quat, Vec3};
use valkyrie_physics::{HeightFieldShape, MeshShape};
use valkyrie_scene::Transform;
use valkyrie_vehicle::{Design, VehicleInput, VehicleState};

#[test]
fn a_car_keeps_its_driving_numbers() {
    let mut t = Table::default();
    let car = Design::car();
    {
        let mut r = settled(0.0, &car, 0.67);
        let a = r.state(0);
        r.drive(8.0, pedals(0.0, 0.0, 1.0));
        let b = r.state(0);
        t.row("rest: centre of mass height, m", b.position.y, 0.520, 0.005);
        t.row("rest: creep over 8 s, brake on, m", a.position.distance(b.position), 0.000, 0.005);
    }
    {
        let mut r = settled(0.0, &car, 0.67);
        let start = r.state(0);
        let time = r.accelerate(27.78).unwrap_or(-1.0);
        let fast = r.state(0);
        t.row("0 to 100 km/h, s", time, 10.30, 0.05); // spike 8.55
        t.row("sideways wander while accelerating, m", (fast.position.x - start.position.x).abs(), 0.004, 0.05);
        t.row("gear at 100 km/h", fast.gear as f32, 5.0, 0.0); // spike 3
        let (distance, time) = r.stop();
        t.row("braking 100 km/h to stop, m", distance, 48.08, 0.5); // spike 51.8
        t.row("braking 100 km/h to stop, s", time, 3.45, 0.05); // spike 3.72
    }
    {
        let mut r = settled(0.0, &car, 0.67);
        t.row("turn radius at 5 m/s, m", r.circle(5.0, 0.3, 20.0).0, 18.07, 0.2);
    }
    for (what, design, radius, roll) in
        [("plain", Design::car(), 24.4, 7.99), ("anti-roll bars", Design::car_with_anti_roll_bars(), 21.9, 1.04)]
    {
        let mut r = settled(0.0, &design, 0.67);
        r.accelerate(15.0).ok();
        let (got_radius, got_roll) = r.circle(15.0, 0.25, 10.0);
        t.row(&format!("turn at 15 m/s, {what}: radius, m"), got_radius, radius, 0.3);
        t.row(&format!("turn at 15 m/s, {what}: body roll, deg"), got_roll, roll, 0.2);
    }
    {
        let mut r = settled(0.0, &car, 0.67);
        r.accelerate(25.0).ok();
        let velocity = r.state(0).velocity;
        let (mut worst, mut lateral, mut last) = (0.0f32, 0.0f32, velocity.x.atan2(velocity.z));
        for tick in 0..360 {
            r.drive(DT, pedals(0.5, 0.6, 0.0));
            let s = r.state(0);
            worst = worst.max(s.tilt());
            if tick % 30 == 29 {
                let v = s.velocity;
                let now = v.x.atan2(v.z);
                let turned = (now - last).abs().min(std::f32::consts::TAU - (now - last).abs());
                last = now;
                if tick >= 90 {
                    lateral = lateral.max(v.x.hypot(v.z) * turned / 0.5);
                }
            }
        }
        t.row("hard turn at 90 km/h: cornering, m/s2", lateral, 8.4, 0.3);
        t.row("hard turn at 90 km/h: worst tilt, deg", worst, 7.8, 0.3);
    }
    {
        let mut r = settled(0.0, &car, 0.67);
        r.accelerate(15.0).ok();
        let (mut turned, mut last) = (0.0f32, r.state(0).heading());
        for _ in 0..120 {
            r.drive(DT, VehicleInput { handbrake: 1.0, ..pedals(0.0, 1.0, 0.0) });
            let now = r.state(0).heading();
            let step = (now - last + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
            turned += step;
            last = now;
        }
        t.row("handbrake turn from 54 km/h: turned in 2 s, deg", turned.abs().to_degrees(), 77.0, 3.0);
    }
    {
        let mut r = settled(20.0, &car, 0.67);
        let a = r.state(0);
        r.drive(10.0, pedals(0.0, 0.0, 1.0));
        t.row("parked on a 20 deg hill for 10 s: rolled, m", (r.state(0).position.z - a.position.z).abs(), 0.166, 0.03);
        r.drive(20.0, pedals(1.0, 0.0, 0.0));
        t.row("then drives up the hill for 20 s, m", r.state(0).position.z - a.position.z, 128.3, 2.0); // spike 9.4
    }
    {
        let mut design = Design::car();
        design.gearbox.forward = [4.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0];
        design.gearbox.forward_gears = 1;
        design.gearbox.reverse = [-4.0, 0.0, 0.0, 0.0];
        let mut r = settled(20.0, &design, 0.67);
        let a = r.state(0);
        r.drive(8.0, pedals(1.0, 0.0, 0.0));
        t.row("20 deg hill in first gear only, 8 s, m", r.state(0).position.z - a.position.z, 73.69, 1.0); // spike 51.1
    }
    {
        let mut r = settled(0.0, &car, 0.67);
        let a = r.state(0);
        r.drive(5.0, pedals(-1.0, 0.0, 0.0));
        let b = r.state(0);
        t.row("reverse for 5 s: speed, m/s", b.speed(), -13.0, 0.3);
        t.row("reverse for 5 s: gear", b.gear as f32, -1.0, 0.0);
        t.row("reverse for 5 s: distance, m", a.position.z - b.position.z, 46.0, 0.8); // spike 39.6
    }
    {
        let mut design = Design::car();
        design.gearbox.automatic = false;
        let mut r = settled(0.0, &design, 0.67);
        r.drive(3.0, pedals(1.0, 0.0, 0.0));
        t.row("manual gearbox left in neutral: speed, m/s", r.state(0).speed().abs(), 0.0, 0.05);
    }
    for (what, limited, spike) in [("limited slip", true, 10.47), ("open differentials", false, 5.06)] {
        let mut design = Design::car();
        if !limited {
            design.differentials.centre_limited_slip = f32::MAX;
            design.differentials.limited_slip = [f32::MAX; 4];
        }
        let mut r = Rig::new(0.0, 1);
        r.fixed([1.5, 0.05, 200.0], Vec3::new(1.8, -0.045, 190.0), Quat::IDENTITY, 0.01);
        r.car(&design, Vec3::new(0.0, 0.68, 0.0));
        r.drive(2.0, pedals(0.0, 0.0, 1.0));
        r.drive(5.0, pedals(0.5, 0.0, 0.0));
        t.row(&format!("left wheels on ice, {what}: speed after 5 s, m/s"), r.state(0).speed(), spike, 0.3);
    }
    t.check();
}

#[test]
fn kerbs_ramps_and_loose_things_keep_their_numbers() {
    let mut t = Table::default();
    for (what, cast, bump, after) in [("ray", 0, 0.20, 8.51), ("sphere", 1, 0.78, 8.16), ("cylinder", 2, 0.75, 8.22)] {
        let mut design = Design::car();
        design.vehicle.cast = cast;
        design.vehicle.cast_radius = 0.15;
        let mut r = Rig::new(0.0, 1);
        r.fixed([5.0, 0.05, 2.0], Vec3::new(0.0, 0.05, 30.0), Quat::IDENTITY, 1.0);
        r.car(&design, Vec3::new(0.0, 0.67, 0.0));
        r.drive(2.0, pedals(0.0, 0.0, 1.0));
        r.accelerate(10.0).ok();
        assert!(r.state(0).position.z < 36.0, "the run-up passed the kerb");
        let mut worst = 0.0f32;
        while r.state(0).position.z < 36.0 && worst < 100.0 {
            // Held at 36 km/h: a fixed pedal can slow the car, and its nose then meets the kerb.
            let hold = ((10.0 - r.state(0).speed()) * 0.3).clamp(0.0, 0.8);
            r.drive(DT, pedals(hold, 0.0, 0.0));
            worst = worst.max(r.state(0).velocity.y.abs());
            if r.state(0).speed() < 1.0 {
                break;
            }
        }
        t.row(&format!("10 cm kerb, {what} cast: hardest bump, m/s"), worst, bump, 0.15);
        t.row(&format!("10 cm kerb, {what} cast: speed after, m/s"), r.state(0).speed(), after, 0.6);
    }
    {
        let mut r = Rig::new(0.0, 1);
        let angle = 10f32.to_radians();
        let at = Vec3::new(0.0, 6.0 * angle.sin() - 0.2 * angle.cos(), 120.0);
        r.fixed([5.0, 0.2, 6.0], at, Quat::from_rotation_x(-angle), 1.0);
        r.car(&Design::car(), Vec3::new(0.0, 0.67, 0.0));
        r.drive(2.0, pedals(0.0, 0.0, 1.0));
        r.accelerate(20.0).ok();
        let (mut air, mut worst, mut highest) = (0, 0.0f32, 0.0f32);
        for _ in 0..360 {
            r.drive(DT, pedals(0.3, 0.0, 0.0));
            let s = r.state(0);
            air += i32::from(s.wheels_on_ground == 0);
            worst = worst.max(s.tilt());
            highest = highest.max(s.position.y);
        }
        t.row("10 deg ramp at 72 km/h: time in the air, s", air as f32 * DT, 0.97, 0.08);
        t.row("ramp: highest point, m", highest, 3.19, 0.15);
        t.row("ramp: worst tilt, deg", worst, 23.0, 4.0);
        t.row("ramp: wheels down at the end", r.state(0).wheels_on_ground as f32, 4.0, 0.0);
    }
    {
        let mut r = Rig::new(0.0, 1);
        let crate_ = r.loose([0.5; 3], Vec3::new(0.0, 0.5, 20.0), 200.0, 0.6);
        r.car(&Design::car(), Vec3::new(0.0, 0.67, 0.0));
        r.drive(2.0, pedals(0.0, 0.0, 1.0));
        r.drive(7.0, pedals(0.5, 0.0, 0.0));
        t.row("pushing a 200 kg box for 7 s: box moved, m", r.motion(crate_).0.z - 20.0, 25.5, 2.0); // spike 27.1
    }
    {
        let mut r = Rig::new(0.0, 1);
        let slab = r.loose([2.0, 0.25, 4.0], Vec3::new(0.0, 0.25, 0.0), 3000.0, 1.0);
        r.car(&Design::car(), Vec3::new(0.0, 1.18, 0.0));
        r.drive(5.0, pedals(0.0, 0.0, 1.0));
        let (at, velocity, ..) = r.motion(slab);
        t.row("parked on a loose 3 t slab: car height, m", r.state(0).position.y, 0.990, 0.04);
        t.row("parked on a loose 3 t slab: slab speed, m/s", velocity.length(), 0.002, 0.02);
        t.row("parked on a loose 3 t slab: slab moved, m", at.x.hypot(at.z), 0.0, 0.02);
    }
    {
        let mut r = Rig::new(0.0, 1);
        r.fixed([2.0, 1.0, 0.5], Vec3::new(0.0, 1.0, 0.0), Quat::IDENTITY, 1.0);
        r.loose([2.0, 0.25, 4.0], Vec3::new(0.0, 2.25, 0.0), 3000.0, 1.0);
        r.car(&Design::car(), Vec3::new(0.0, 3.19, 0.0));
        r.drive(6.0, pedals(0.0, 0.0, 1.0));
        let parked = r.state(0).position.y;
        r.loose([0.5; 3], Vec3::new(0.0, 8.0, 3.5), 2000.0, 1.0);
        r.drive(4.0, pedals(0.0, 0.0, 1.0));
        let fell = parked - r.state(0).position.y;
        println!("   on a balanced slab that gets hit: fell {fell:.1} m (spike 0.9 m, Jolt 0.7 m)");
        assert!(fell > 0.3, "the car did not move with the slab: {fell} m");
    }
    t.check();
}

#[test]
fn settings_keep_their_numbers() {
    let mut t = Table::default();
    let with = |change: &dyn Fn(&mut Design)| {
        let mut design = Design::car();
        change(&mut design);
        settled(0.0, &design, 0.67)
    };
    {
        let mut r = with(&|d| {
            for wheel in &mut d.wheels[..2] {
                wheel.wheel_forward = (Quat::from_rotation_y(3f32.to_radians()) * Vec3::Z).to_array();
            }
        });
        t.row("front wheels toed 3 deg, no steering: radius, m", r.circle(5.0, 0.0, 15.0).0, 53.9, 1.0);
    }
    {
        let mut r = with(&|d| {
            for (i, wheel) in d.wheels.iter_mut().enumerate() {
                let lean = if i % 2 == 0 { 0.1 } else { -0.1 };
                wheel.wheel_up = (Quat::from_rotation_z(lean) * Vec3::Y).to_array();
            }
        });
        t.row("cambered wheels: 0 to 100 km/h, s", r.accelerate(27.78).unwrap_or(-1.0), 10.30, 0.05); // spike 8.52
    }
    {
        let mut r = with(&|d| {
            for wheel in &mut d.wheels {
                wheel.force_point = [wheel.position[0], 0.0, wheel.position[2]];
                wheel.use_force_point = true;
            }
        });
        r.accelerate(15.0).ok();
        let (radius, roll) = r.circle(15.0, 0.25, 10.0);
        t.row("forces at centre-of-mass height: radius, m", radius, 22.1, 0.3);
        t.row("forces at centre-of-mass height: roll, deg", roll, 0.69, 0.2);
    }
    let change = |r: &mut Rig, f: &dyn Fn(&mut valkyrie_vehicle::Vehicle)| {
        let car = r.cars[0];
        f(r.world().get_mut::<valkyrie_vehicle::Vehicle>(car).expect("a vehicle"));
    };
    {
        let mut r = with(&|_| {});
        change(&mut r, &|v| v.own_gravity = [0.0, -0.4 * G, 0.0]);
        r.drive(4.0, pedals(0.0, 0.0, 1.0));
        t.row("own gravity at 40 %: height, m", r.state(0).position.y, 0.611, 0.01);
        t.row("own gravity at 40 %: 0 to 50 km/h, s", r.accelerate(13.89).unwrap_or(-1.0), 4.35, 0.1); // spike 4.57
    }
    {
        let mut r = with(&|_| {});
        change(&mut r, &|v| v.check_ground_every = 4);
        t.row("ground checked every 4th step: 0 to 100, s", r.accelerate(27.78).unwrap_or(-1.0), 10.30, 0.05); // spike 8.55
        t.row("ground checked every 4th step: braking, m", r.stop().0, 48.08, 0.5); // spike 51.8
    }
    {
        let mut r = with(&|_| {});
        change(&mut r, &|v| v.grip = 0.5);
        r.accelerate(20.0).ok();
        t.row("half grip: braking from 72 km/h, m", r.stop().0, 44.78, 0.5); // spike 47.1
    }
    {
        let mut r = Rig::new(0.0, 1);
        r.fixed([1.5, 0.05, 200.0], Vec3::new(1.8, -0.045, 190.0), Quat::IDENTITY, 0.01);
        r.car(&Design::car(), Vec3::new(0.0, 0.68, 0.0));
        change(&mut r, &|v| v.ground_friction = false);
        r.drive(2.0, pedals(0.0, 0.0, 1.0));
        r.drive(5.0, pedals(0.5, 0.0, 0.0));
        t.row("ice, ground friction ignored: speed after 5 s, m/s", r.state(0).speed(), 10.72, 0.2); // spike 9.3
    }
    t.check();
}

#[test]
fn a_motorcycle_leans_and_stays_up() {
    let mut t = Table::default();
    let design = Design::motorcycle();
    let new = || settled(0.0, &design, 0.85);
    {
        let mut r = new();
        r.drive(8.0, pedals(0.0, 0.0, 1.0));
        t.row("standing still 10 s: lean, deg", r.state(0).tilt(), 3.5, 0.5);
    }
    {
        let mut r = new();
        t.row("0 to 100 km/h, s", r.accelerate(27.78).unwrap_or(-1.0), 7.52, 0.05); // spike 7.87
        t.row("gear at the end", r.state(0).gear as f32, 2.0, 0.0);
        let (distance, time) = r.stop();
        t.row("braking to stop, m", distance, 60.22, 1.0); // spike 62.2
        t.row("braking to stop, s", time, 4.83, 0.1);
        t.row("after braking: lean, deg", r.state(0).tilt(), 6.37, 0.6); // spike 5.5
    }
    for (speed, radius, lean, after) in [(8.0, 5.2, 33.1, 3.5), (16.0, 14.3, 40.4, 3.7)] {
        let mut r = new();
        r.accelerate(speed).ok();
        let (got_radius, got_lean) = r.circle(speed, 0.5, 10.0);
        t.row(&format!("turn at {speed} m/s: radius, m"), got_radius, radius, 0.3);
        t.row(&format!("turn at {speed} m/s: lean, deg"), got_lean, lean, 1.0);
        r.drive(3.0, pedals(0.2, 0.0, 0.0));
        t.row(&format!("turn at {speed} m/s: lean 3 s after, deg"), r.state(0).tilt(), after, 0.6);
    }
    t.check();
}

#[test]
fn a_tank_drives_and_turns() {
    let mut t = Table::default();
    let design = Design::tank();
    let brake = tracks(0.0, 0.0, 1.0);
    let ahead = tracks(1.0, 1.0, 0.0);
    let new = |slope: f32| {
        let mut r = Rig::new(slope, 1);
        r.car(&design, Vec3::new(0.0, 0.9, 0.0));
        r.drive(2.0, tracks(0.0, 0.0, 1.0));
        r
    };
    {
        let mut r = new(0.0);
        let a = r.state(0);
        r.drive(5.0, brake);
        t.row("rest: height, m", r.state(0).position.y, 0.534, 0.01);
        t.row("rest: creep over 5 s, m", a.position.distance(r.state(0).position), 0.0, 0.005);
        r.drive(5.0, ahead);
        t.row("speed after 5 s, m/s", r.state(0).speed(), 14.27, 0.2);
        r.drive(10.0, ahead);
        t.row("speed after 15 s, m/s", r.state(0).speed(), 21.15, 0.2);
        t.row("gear after 15 s", r.state(0).gear as f32, 4.0, 0.0);
        // As the spike's stop, with the brakes of a tracked vehicle.
        let from = r.state(0).position;
        let mut ticks = 0;
        while r.state(0).velocity.length() > 0.5 && ticks < 3600 {
            r.drive(DT, brake);
            ticks += 1;
        }
        t.row("braking to stop, m", r.state(0).position.distance(from), 12.9, 0.4);
        t.row("braking to stop, s", ticks as f32 * DT, 1.20, 0.05);
    }
    for (what, left, rate, speed) in [("turning on the spot", -1.0, 178.5, 0.0), ("one track at 60 %", 0.6, 74.5, 8.9)]
    {
        let mut r = new(0.0);
        r.drive(8.0, tracks(left, 1.0, 0.0));
        let s = r.state(0);
        t.row(&format!("{what}: turn rate, deg/s"), s.angular.y.abs().to_degrees(), rate, 2.0);
        t.row(&format!("{what}: speed, m/s"), s.speed().abs(), speed, 0.2);
    }
    {
        let mut r = new(20.0);
        let a = r.state(0);
        r.drive(8.0, ahead);
        t.row("up a 20 deg hill for 8 s, m", r.state(0).position.z - a.position.z, 57.7, 1.0);
    }
    t.check();
}

fn traffic(threads: usize) -> Vec<u32> {
    let mut r = Rig::new(0.0, threads);
    let car = Design::car();
    for i in 0..200 {
        r.car(&car, Vec3::new((i % 20) as f32 * 8.0, 0.67, (i / 20) as f32 * 12.0));
    }
    for tick in 0..600 {
        for i in 0..200 {
            let (go, brake) = if tick < 60 { (0.0, 1.0) } else { (0.4, 0.0) };
            r.input(i, pedals(go, if i % 2 == 1 { 0.2 } else { -0.2 }, brake));
        }
        r.step();
    }
    (0..200)
        .flat_map(|i| {
            let s = r.state(i);
            [s.position, s.velocity].into_iter().flat_map(|v| v.to_array()).map(f32::to_bits)
        })
        .collect()
}

#[test]
fn two_hundred_cars_end_up_the_same_on_one_and_eight_threads() {
    let one = traffic(1);
    assert!(one == traffic(8), "1 and 8 threads differ");
    assert!(one == traffic(8), "two runs differ");
}

/// Engine speed and gear after each tick of `seconds` of full throttle.
fn launch(r: &mut Rig, seconds: f32) -> Vec<(f32, i32)> {
    let car = r.cars[0];
    (0..(seconds / DT) as usize)
        .map(|_| {
            r.drive(DT, pedals(1.0, 0.0, 0.0));
            let kept = *r.world().get::<VehicleState>(car).expect("a vehicle");
            (kept.rpm, kept.gear)
        })
        .collect()
}

#[test]
fn a_car_shifts_up_at_its_shift_speed() {
    let mut r = settled(0.0, &Design::car(), 0.67);
    let ticks = launch(&mut r, 4.0);
    let highest = ticks.iter().take_while(|t| t.1 == 1).map(|t| t.0).fold(0.0, f32::max);
    assert!(ticks.iter().any(|t| t.1 == 2), "it never left first gear");
    assert!(highest < 3724.0 * 1.05, "it left first gear at {highest} rev/min, not at 3724");
}

#[test]
fn a_car_climbs_a_steep_hill_from_rest() {
    let mut r = settled(20.0, &Design::car(), 0.67);
    let from = r.state(0).position.z;
    launch(&mut r, 20.0);
    let climbed = r.state(0).position.z - from;
    assert!(climbed > 60.0, "{climbed} m in 20 s");
}

#[test]
fn an_engine_stays_under_its_limiter() {
    let mut design = Design::car();
    design.gearbox.forward_gears = 1;
    let mut r = settled(0.0, &design, 0.67);
    let limit = design.engine.max_rpm;
    assert!(launch(&mut r, 8.0).iter().all(|t| t.0 <= limit * 1.0001));
    // The wheels follow the engine: in first gear they cannot turn faster than it lets them.
    let fastest = limit / 60.0 * std::f32::consts::TAU / (design.gearbox.forward[0] * design.differentials.ratio[0]);
    let car = r.cars[0];
    let speed = r.state(0).speed();
    assert!(r.world().get::<VehicleState>(car).is_some());
    assert!(speed <= fastest * design.wheels[0].radius * 1.02, "{speed} m/s with the engine at its limit");
}

/// A road of triangles with its surface at `height(z)`. Its seams lie 0.795 m apart across,
/// which puts the car's wheels exactly on two of them, and 1 m apart along.
fn road(r: &mut Rig, height: impl Fn(f32) -> f32) {
    const ACROSS: u32 = 17;
    const ALONG: u32 = 421;
    let points: Vec<[f32; 3]> = (0..ALONG)
        .flat_map(|row| (0..ACROSS).map(move |column| (row, column)))
        .map(|(row, column)| {
            let z = row as f32 - 10.0;
            [(column as f32 - 8.0) * 0.795, height(z), z]
        })
        .collect();
    let triangles: Vec<u32> = (0..ALONG - 1)
        .flat_map(|row| (0..ACROSS - 1).map(move |column| row * ACROSS + column))
        .flat_map(|at| [at, at + ACROSS, at + 1, at + 1, at + ACROSS, at + ACROSS + 1])
        .collect();
    let world = r.world();
    let mesh =
        MeshShape { points: world.stores_mut().add_list(&points), triangles: world.stores_mut().add_list(&triangles) };
    world.spawn((Transform::default(), mesh)).expect("a road");
}

/// What a road is made of, under the same drive.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Ground {
    /// One box: what the others are held against.
    Box,
    /// The seamed triangle road of [`road`].
    Mesh,
    /// A height field with a point every 0.795 m.
    HeightField,
}

/// The same road as a height field.
fn height_field(r: &mut Rig, height: impl Fn(f32) -> f32) {
    const COLUMNS: u32 = 17;
    const ROWS: u32 = 530;
    const SPACING: f32 = 0.795;
    let heights: Vec<f32> = (0..ROWS)
        .flat_map(|row| (0..COLUMNS).map(move |_| row))
        .map(|row| height(row as f32 * SPACING - 10.0))
        .collect();
    let world = r.world();
    let field = HeightFieldShape {
        columns: COLUMNS,
        rows: ROWS,
        spacing: SPACING,
        heights: world.stores_mut().add_list(&heights),
    };
    let corner = Transform { position: [f64::from(-8.0 * SPACING), 0.0, -10.0], ..Transform::default() };
    world.spawn((corner, field)).expect("a road");
}

/// Drives at 20 m/s along a road and returns the most the car moved up or down against the
/// road's own rise, the ticks on which a wheel was off it, and how far it strayed sideways.
fn along_a_road(design: &Design, ground: Ground, height: impl Fn(f32) -> f32 + Copy) -> (f32, u32, f32) {
    let mut r = Rig::new(0.0, 1);
    // The floor lies 1 m under the road, so that only the road carries the car.
    match ground {
        Ground::Box => {
            r.fixed([7.0, 0.5, 220.0], Vec3::new(0.0, 0.5, 200.0), Quat::IDENTITY, 1.0);
        }
        Ground::Mesh => road(&mut r, move |z| 1.0 + height(z)),
        Ground::HeightField => height_field(&mut r, move |z| 1.0 + height(z)),
    }
    r.car(design, Vec3::new(0.0, 1.67, 0.0));
    r.drive(2.0, pedals(0.0, 0.0, 1.0));
    r.accelerate(20.0).ok();
    let (mut bump, mut lifted, mut strayed) = (0.0f32, 0, 0.0f32);
    for _ in 0..3000 {
        if r.state(0).position.z >= 300.0 {
            break;
        }
        let hold = ((20.0 - r.state(0).speed()) * 0.3).clamp(0.0, 0.8);
        r.drive(DT, pedals(hold, 0.0, 0.0));
        let s = r.state(0);
        let z = s.position.z;
        let rise = (height(z + 0.5) - height(z - 0.5)) * s.velocity.z;
        bump = bump.max((s.velocity.y - rise).abs());
        lifted += u32::from(s.wheels_on_ground < design.wheels.len() as u32);
        strayed = strayed.max(s.position.x.abs());
    }
    assert!(r.state(0).position.z >= 300.0, "it did not get to the end: {}", r.state(0).position.z);
    (bump, lifted, strayed)
}

#[test]
fn wheels_do_not_catch_on_the_seams_of_a_road() {
    let casts = [("ray", 0u8), ("sphere", 1), ("cylinder", 2)];
    for (what, design) in [("car", Design::car()), ("motorcycle", Design::motorcycle())] {
        for (cast, kind) in casts {
            let mut design = design.clone();
            design.vehicle.cast = kind;
            let (floor_bump, _, floor_strayed) = along_a_road(&design, Ground::Box, |_| 0.0);
            for ground in [Ground::Mesh, Ground::HeightField] {
                let (bump, lifted, strayed) = along_a_road(&design, ground, |_| 0.0);
                println!(
                    "{what}, {cast} cast, {ground:?}: bump {bump:.3} (box {floor_bump:.3}) m/s, \
                     lifted {lifted} ticks, strayed {strayed:.3} (box {floor_strayed:.3}) m"
                );
                let fine = bump < floor_bump + 0.05 && lifted == 0 && strayed < floor_strayed + 0.5;
                assert!(fine, "{what}, {cast} cast, {ground:?}: {bump} m/s, {lifted} ticks, {strayed} m");
            }
        }
    }
}

#[test]
fn a_road_that_rises_and_falls_keeps_the_wheels_on_it() {
    // Rises and dips of 30 cm every 60 m.
    let waves = |z: f32| 0.3 * (z * std::f32::consts::TAU / 60.0).sin();
    for ground in [Ground::Mesh, Ground::HeightField] {
        let (bump, lifted, strayed) = along_a_road(&Design::car(), ground, waves);
        println!("waves, {ground:?}: bump {bump:.3} m/s, lifted {lifted} ticks, strayed {strayed:.3} m");
        assert!(bump < 0.6 && lifted == 0 && strayed < 0.5, "{ground:?}: {bump} m/s, {lifted} ticks, {strayed} m");
    }
}

#[test]
fn the_wheels_view_shows_each_wheel_where_it_touches() {
    let mut rig = settled(0.0, &Design::car(), 0.6);
    let hash = rig.world().state_hash();
    let mut drawn = Vec::new();
    rig.world().view("wheels", &mut drawn).unwrap();
    // Each of four: two circles of 24 with a spoke each, the spring and where it touches.
    assert_eq!(drawn.len(), 4 * 52);
    assert!(drawn.iter().all(valkyrie_core::Drawing::finite));
    assert_eq!(rig.world().state_hash(), hash);
}

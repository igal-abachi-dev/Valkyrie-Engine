//! The same driving tests on Jolt's own vehicles and on our module over PhysX.

use glam::{Quat, Vec3};
use vehicle::desc::*;
use vehicle::worlds::{DT, Ours, Reference, Rig};

type Make = fn(Vec3, usize) -> Box<dyn Rig>;
type Rows = Vec<(&'static str, String)>;

const G: f32 = 9.81;

// ---- the three vehicles ----

/// PhysX's four-wheel-drive example car, as in spike 12.
fn car() -> VehicleDesc {
    let mut d = VehicleDesc { mass: 2014.4, inertia: [3200.0, 3414.0, 750.0], half: [0.84, 0.65, 2.47], box_centre: [0.0, 0.28, -0.224], ..Default::default() };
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
            max_steer: if front { 0.5236 } else { 0.0 },
            brake_torque: 1875.0,
            handbrake_torque: if front { 0.0 } else { 4000.0 },
            longitudinal: Curve::new(&[[0.0, 0.0], [0.23, 1.0], [1.0, 1.0]]),
            lateral: Curve::new(&[[0.0, 0.0], [2.7, 1.0], [90.0, 1.0]]),
            ..Default::default()
        });
    }
    d.engine = EngineDesc { max_torque: 500.0, min_rpm: 100.0, max_rpm: 5730.0, inertia: 1.0, angular_damping: 0.15, torque: Curve::new(&[[0.0, 1.0], [1.0, 1.0]]) };
    d.transmission.gears(&[4.0, 2.0, 1.5, 1.1, 1.0], &[-4.0]);
    d.transmission.shift_up_rpm = 3724.0;
    d.transmission.shift_down_rpm = 2865.0;
    for axle in 0..2 {
        d.differential(DifferentialDesc { left: axle * 2, right: axle * 2 + 1, ratio: 4.0, torque_ratio: 0.5, ..Default::default() });
    }
    d
}

fn with_anti_roll(mut d: VehicleDesc) -> VehicleDesc {
    d.n_anti_roll = 2;
    d.anti_roll[0] = AntiRollBarDesc { left: 0, right: 1, stiffness: 1000.0 };
    d.anti_roll[1] = AntiRollBarDesc { left: 2, right: 3, stiffness: 1000.0 };
    d
}

/// Jolt's sample motorcycle. Positions are relative to its centre of mass, 0.3 m under the box.
fn motorcycle() -> VehicleDesc {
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
    d.wheel(WheelDesc { position: [0.0, 0.03, 0.75], suspension_direction: fork.to_array(), steering_axis: (-fork).to_array(), radius: 0.31, width: 0.05, max_steer: 30f32.to_radians(), brake_torque: 500.0, ..Default::default() });
    d.wheel(WheelDesc { position: [0.0, 0.03, -0.75], radius: 0.31, width: 0.05, spring: 2.0, max_steer: 0.0, brake_torque: 250.0, ..Default::default() });
    d.engine = EngineDesc { max_torque: 150.0, min_rpm: 1000.0, max_rpm: 10000.0, ..Default::default() };
    d.transmission.gears(&[2.27, 1.63, 1.3, 1.09, 0.96, 0.88], &[-4.0]);
    d.transmission.shift_down_rpm = 2000.0;
    d.transmission.shift_up_rpm = 8000.0;
    d.transmission.clutch_strength = 2.0;
    d.differential(DifferentialDesc { left: -1, right: 1, ratio: 1.93 * 40.0 / 16.0, ..Default::default() });
    d
}

/// Jolt's sample tank, without its turret.
fn tank() -> VehicleDesc {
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

// ---- helpers ----

fn world(make: Make, slope: f32, threads: usize) -> Box<dyn Rig> {
    let a = slope.to_radians();
    let mut w = make(Vec3::new(0.0, -G * a.cos(), -G * a.sin()), threads);
    w.add_box(Vec3::new(3000.0, 1.0, 3000.0), Vec3::new(0.0, -1.0, 0.0), Quat::IDENTITY, 0.0, 1.0);
    w
}

/// A world with one vehicle that has had two seconds to settle with the brakes on.
fn settled(make: Make, slope: f32, d: &VehicleDesc, height: f32) -> Box<dyn Rig> {
    let mut w = world(make, slope, 1);
    w.add_vehicle(d, Vec3::new(0.0, height, 0.0), Quat::IDENTITY);
    drive(w.as_mut(), 2.0, pedals(0.0, 0.0, 1.0));
    w
}

fn pedals(forward: f32, right: f32, brake: f32) -> Input {
    Input { forward, right, brake, handbrake: 0.0, left_ratio: 1.0, right_ratio: 1.0 }
}

fn drive(w: &mut dyn Rig, seconds: f32, input: Input) {
    for _ in 0..(seconds / DT).round() as usize {
        w.input(0, input);
        w.step();
    }
}

fn position(s: &VehicleState) -> Vec3 {
    s.position.into()
}
fn rotation(s: &VehicleState) -> Quat {
    Quat::from_array(s.rotation).normalize()
}
/// Speed along the vehicle's own forward axis.
fn speed(s: &VehicleState) -> f32 {
    Vec3::from(s.velocity).dot(rotation(s) * Vec3::Z)
}
fn up(s: &VehicleState) -> f32 {
    (rotation(s) * Vec3::Y).y
}
fn tilt(s: &VehicleState) -> f32 {
    up(s).clamp(-1.0, 1.0).acos().to_degrees()
}
fn heading(s: &VehicleState) -> f32 {
    let f = rotation(s) * Vec3::Z;
    f.x.atan2(f.z)
}

/// Full throttle until `target`; seconds taken, or the speed reached after 60 s.
fn accelerate(w: &mut dyn Rig, target: f32) -> Result<f32, f32> {
    for t in 1..=3600 {
        w.input(0, pedals(1.0, 0.0, 0.0));
        w.step();
        if speed(&w.state(0)) >= target {
            return Ok(t as f32 * DT);
        }
    }
    Err(speed(&w.state(0)))
}

fn stop(w: &mut dyn Rig) -> (f32, f32) {
    let from = position(&w.state(0));
    let mut ticks = 0;
    while Vec3::from(w.state(0).velocity).length() > 0.5 && ticks < 3600 {
        drive(w, DT, pedals(0.0, 0.0, 1.0));
        ticks += 1;
    }
    (position(&w.state(0)).distance(from), ticks as f32 * DT)
}

/// Holds a speed and a steering input; returns mean radius, lean or roll in degrees.
fn circle(w: &mut dyn Rig, target: f32, steer: f32, seconds: f32) -> (f32, f32) {
    let (mut v, mut yaw, mut roll, mut n) = (0.0, 0.0, 0.0, 0.0);
    let ticks = (seconds / DT) as usize;
    for t in 0..ticks {
        let error = target - speed(&w.state(0));
        drive(w, DT, pedals((error * 0.3).clamp(0.0, 0.8), steer, if error < -0.5 { 0.2 } else { 0.0 }));
        if t >= ticks - 180 {
            let s = w.state(0);
            v += speed(&s).abs();
            yaw += s.angular_velocity[1].abs();
            roll += tilt(&s);
            n += 1.0;
        }
    }
    (if yaw > 1.0e-3 { v / yaw } else { f32::INFINITY }, roll / n)
}

// ---- car ----

/// Prints a car's progress, to see why a test barely moves.
fn trace(w: &mut dyn Rig, seconds: u32, input: Input, extra: Option<u32>) {
    for second in 1..=seconds {
        drive(w, 1.0, input);
        let s = w.state(0);
        let other = extra.map_or(String::new(), |id| format!(" box z={:.2}", w.body_motion(id).0.z));
        println!("  t={second} z={:.2} y={:.2} v={:.2} rpm={:.0} gear={} ground={}{other}", s.position[2], s.position[1], speed(&s), s.rpm, s.gear, s.wheels_on_ground);
    }
}

fn traces(make: Make) {
    println!(" hill");
    let mut w = settled(make, 20.0, &car(), 0.67);
    drive(w.as_mut(), 10.0, pedals(0.0, 0.0, 1.0));
    trace(w.as_mut(), 5, pedals(1.0, 0.0, 0.0), None);
    println!(" box");
    let mut w = world(make, 0.0, 1);
    let id = w.add_box(Vec3::new(0.5, 0.5, 0.5), Vec3::new(0.0, 0.5, 20.0), Quat::IDENTITY, 200.0, 0.6);
    w.add_vehicle(&car(), Vec3::new(0.0, 0.67, 0.0), Quat::IDENTITY);
    drive(w.as_mut(), 2.0, pedals(0.0, 0.0, 1.0));
    trace(w.as_mut(), 5, pedals(0.5, 0.0, 0.0), Some(id));
}

fn car_tests(make: Make) -> Rows {
    let mut r = Rows::new();
    let c = car();
    {
        let mut w = settled(make, 0.0, &c, 0.67);
        let a = w.state(0);
        drive(w.as_mut(), 8.0, pedals(0.0, 0.0, 1.0));
        let b = w.state(0);
        r.push(("rest: centre of mass height", format!("{:.3} m", b.position[1])));
        r.push(("rest: creep over 8 s, brake on", format!("{:.4} m", position(&a).distance(position(&b)))));
    }
    {
        let mut w = settled(make, 0.0, &c, 0.67);
        let start = w.state(0);
        let t = accelerate(w.as_mut(), 27.78);
        let fast = w.state(0);
        r.push(("0 to 100 km/h", t.map_or_else(|v| format!("not reached, {v:.1} m/s"), |t| format!("{t:.2} s"))));
        r.push(("sideways wander while accelerating", format!("{:.3} m", (fast.position[0] - start.position[0]).abs())));
        r.push(("gear at 100 km/h", format!("{}", fast.gear)));
        let (distance, time) = stop(w.as_mut());
        r.push(("braking 100 km/h to stop", format!("{distance:.1} m in {time:.2} s")));
    }
    {
        let mut w = settled(make, 0.0, &c, 0.67);
        let (radius, _) = circle(w.as_mut(), 5.0, 0.3, 20.0);
        r.push(("turn radius at 5 m/s (no-slip 18.15 m)", format!("{radius:.2} m")));
    }
    for (label, roll_label, d) in [
        ("turn at 15 m/s: radius", "turn at 15 m/s: body roll", car()),
        ("same, anti-roll bars: radius", "same, anti-roll bars: body roll", with_anti_roll(car())),
    ] {
        let mut w = settled(make, 0.0, &d, 0.67);
        accelerate(w.as_mut(), 15.0).ok();
        let (radius, roll) = circle(w.as_mut(), 15.0, 0.25, 10.0);
        r.push((label, format!("{radius:.1} m")));
        r.push((roll_label, format!("{roll:.2} deg")));
    }
    {
        let mut w = settled(make, 0.0, &c, 0.67);
        accelerate(w.as_mut(), 25.0).ok();
        let (mut worst, mut lateral, mut last) = (0.0f32, 0.0f32, heading(&w.state(0)));
        for t in 0..360 {
            drive(w.as_mut(), DT, pedals(0.5, 0.6, 0.0));
            let s = w.state(0);
            worst = worst.max(tilt(&s));
            if t % 30 == 29 {
                let v = Vec3::from(s.velocity);
                let now = v.x.atan2(v.z);
                let turned = (now - last).abs().min(std::f32::consts::TAU - (now - last).abs());
                last = now;
                if t >= 90 {
                    lateral = lateral.max(v.x.hypot(v.z) * turned / 0.5);
                }
            }
        }
        r.push(("hard turn at 90 km/h: cornering", format!("{lateral:.1} m/s2")));
        r.push(("hard turn at 90 km/h: worst tilt", format!("{worst:.1} deg")));
    }
    {
        let mut w = settled(make, 0.0, &c, 0.67);
        accelerate(w.as_mut(), 15.0).ok();
        let before = heading(&w.state(0));
        let mut turned = 0.0f32;
        let mut last = before;
        for _ in 0..120 {
            drive(w.as_mut(), DT, Input { handbrake: 1.0, ..pedals(0.0, 1.0, 0.0) });
            let now = heading(&w.state(0));
            let mut d = now - last;
            if d > std::f32::consts::PI {
                d -= std::f32::consts::TAU;
            }
            if d < -std::f32::consts::PI {
                d += std::f32::consts::TAU;
            }
            turned += d;
            last = now;
        }
        r.push(("handbrake turn from 54 km/h: rotated in 2 s", format!("{:.0} deg", turned.abs().to_degrees())));
    }
    {
        let mut w = settled(make, 20.0, &c, 0.67);
        let a = w.state(0);
        drive(w.as_mut(), 10.0, pedals(0.0, 0.0, 1.0));
        r.push(("parked on a 20 deg hill for 10 s, rolled", format!("{:.3} m", (w.state(0).position[2] - a.position[2]).abs())));
        drive(w.as_mut(), 20.0, pedals(1.0, 0.0, 0.0));
        r.push(("then drives up the hill for 20 s", format!("{:.1} m", w.state(0).position[2] - a.position[2])));
    }
    {
        let mut w = settled(make, 0.0, &c, 0.67);
        let a = w.state(0);
        drive(w.as_mut(), 5.0, pedals(-1.0, 0.0, 0.0));
        let b = w.state(0);
        r.push(("reverse for 5 s: speed, gear", format!("{:.1} m/s, {}", speed(&b), b.gear)));
        r.push(("reverse for 5 s: distance", format!("{:.1} m", a.position[2] - b.position[2])));
    }
    {
        let mut manual = car();
        manual.transmission.automatic = 0;
        let mut w = settled(make, 0.0, &manual, 0.67);
        drive(w.as_mut(), 3.0, pedals(1.0, 0.0, 0.0));
        r.push(("manual gearbox left in neutral: speed", format!("{:.2} m/s", speed(&w.state(0)).abs())));
    }
    // Left wheels on ice: with limited slip the right wheels still pull.
    for (label, limited) in [("left wheels on ice: speed after 5 s, limited slip", true), ("left wheels on ice: speed after 5 s, open", false)] {
        let mut d = car();
        if !limited {
            d.centre_limited_slip = f32::MAX;
            for i in 0..2 {
                d.differentials[i].limited_slip = f32::MAX;
            }
        }
        let mut w = world(make, 0.0, 1);
        w.add_box(Vec3::new(1.5, 0.05, 200.0), Vec3::new(1.8, -0.045, 190.0), Quat::IDENTITY, 0.0, 0.01);
        w.add_vehicle(&d, Vec3::new(0.0, 0.68, 0.0), Quat::IDENTITY);
        drive(w.as_mut(), 2.0, pedals(0.0, 0.0, 1.0));
        drive(w.as_mut(), 5.0, pedals(0.5, 0.0, 0.0));
        r.push((label, format!("{:.1} m/s", speed(&w.state(0)))));
    }
    // A 10 cm kerb at 36 km/h, with each way of finding the ground.
    for (label, cast) in [("10 cm kerb at 36 km/h, ray: hardest bump", CAST_RAY), ("same, sphere cast", CAST_SPHERE), ("same, cylinder cast", CAST_CYLINDER)] {
        let mut d = car();
        d.cast = cast;
        d.cast_radius = 0.15;
        let mut w = world(make, 0.0, 1);
        w.add_box(Vec3::new(5.0, 0.05, 2.0), Vec3::new(0.0, 0.05, 30.0), Quat::IDENTITY, 0.0, 1.0);
        w.add_vehicle(&d, Vec3::new(0.0, 0.67, 0.0), Quat::IDENTITY);
        drive(w.as_mut(), 2.0, pedals(0.0, 0.0, 1.0));
        accelerate(w.as_mut(), 10.0).ok();
        let mut bump = 0.0f32;
        while w.state(0).position[2] < 36.0 && bump < 100.0 {
            drive(w.as_mut(), DT, pedals(0.15, 0.0, 0.0));
            bump = bump.max(w.state(0).velocity[1].abs());
            if speed(&w.state(0)) < 1.0 {
                break;
            }
        }
        let s = w.state(0);
        r.push((label, format!("{bump:.2} m/s up or down, then {:.1} m/s", speed(&s))));
    }
    // A ramp at 72 km/h.
    {
        let mut w = world(make, 0.0, 1);
        let angle = 10f32.to_radians();
        w.add_box(Vec3::new(5.0, 0.2, 6.0), Vec3::new(0.0, 6.0 * angle.sin() - 0.2 * angle.cos(), 60.0), Quat::from_rotation_x(-angle), 0.0, 1.0);
        w.add_vehicle(&car(), Vec3::new(0.0, 0.67, 0.0), Quat::IDENTITY);
        drive(w.as_mut(), 2.0, pedals(0.0, 0.0, 1.0));
        accelerate(w.as_mut(), 20.0).ok();
        let (mut air, mut worst, mut highest) = (0, 0.0f32, 0.0f32);
        for _ in 0..360 {
            drive(w.as_mut(), DT, pedals(0.3, 0.0, 0.0));
            let s = w.state(0);
            air += i32::from(s.wheels_on_ground == 0);
            worst = worst.max(tilt(&s));
            highest = highest.max(s.position[1]);
        }
        r.push(("10 deg ramp at 72 km/h: time in the air", format!("{:.2} s", air as f32 * DT)));
        r.push(("ramp: highest point, worst tilt", format!("{highest:.2} m, {worst:.0} deg")));
        r.push(("ramp: wheels down at the end", format!("{}", w.state(0).wheels_on_ground)));
    }
    // Loose things: push a box, and rest on a loose platform.
    {
        let mut w = world(make, 0.0, 1);
        let crate_id = w.add_box(Vec3::new(0.5, 0.5, 0.5), Vec3::new(0.0, 0.5, 20.0), Quat::IDENTITY, 200.0, 0.6);
        w.add_vehicle(&car(), Vec3::new(0.0, 0.67, 0.0), Quat::IDENTITY);
        drive(w.as_mut(), 2.0, pedals(0.0, 0.0, 1.0));
        drive(w.as_mut(), 7.0, pedals(0.5, 0.0, 0.0));
        r.push(("pushing a 200 kg box for 7 s: box moved", format!("{:.1} m", w.body_motion(crate_id).0.z - 20.0)));
    }
    {
        let mut w = world(make, 0.0, 1);
        let slab = w.add_box(Vec3::new(2.0, 0.25, 4.0), Vec3::new(0.0, 0.25, 0.0), Quat::IDENTITY, 3000.0, 1.0);
        w.add_vehicle(&car(), Vec3::new(0.0, 1.18, 0.0), Quat::IDENTITY);
        drive(w.as_mut(), 5.0, pedals(0.0, 0.0, 1.0));
        let (at, velocity) = w.body_motion(slab);
        r.push(("parked on a loose 3 t slab: car height", format!("{:.3} m", w.state(0).position[1])));
        r.push(("parked on a loose 3 t slab: slab speed", format!("{:.3} m/s, moved {:.3} m", velocity.length(), Vec3::new(at.x, 0.0, at.z).length())));
    }
    r
}

// ---- motorcycle ----

fn motorcycle_tests(make: Make) -> Rows {
    let mut r = Rows::new();
    let m = motorcycle();
    let new = || settled(make, 0.0, &m, 0.85);
    {
        let mut w = new();
        drive(w.as_mut(), 8.0, pedals(0.0, 0.0, 1.0));
        r.push(("standing still 10 s: lean", format!("{:.1} deg", tilt(&w.state(0)))));
    }
    {
        let mut w = new();
        let t = accelerate(w.as_mut(), 27.78);
        r.push(("0 to 100 km/h", t.map_or_else(|v| format!("not reached, {v:.1} m/s"), |t| format!("{t:.2} s"))));
        r.push(("gear at the end", format!("{}", w.state(0).gear)));
        let (distance, time) = stop(w.as_mut());
        r.push(("braking to stop", format!("{distance:.1} m in {time:.2} s")));
        r.push(("after braking: lean", format!("{:.1} deg", tilt(&w.state(0)))));
    }
    for (label_radius, label_lean, v, steer) in [("turn at 8 m/s: radius", "turn at 8 m/s: lean", 8.0, 0.5), ("turn at 16 m/s: radius", "turn at 16 m/s: lean", 16.0, 0.5)] {
        let mut w = new();
        accelerate(w.as_mut(), v).ok();
        let (radius, lean) = circle(w.as_mut(), v, steer, 10.0);
        r.push((label_radius, format!("{radius:.1} m")));
        r.push((label_lean, format!("{lean:.1} deg")));
        drive(w.as_mut(), 3.0, pedals(0.2, 0.0, 0.0));
        r.push(("  lean 3 s after straightening", format!("{:.1} deg", tilt(&w.state(0)))));
    }
    r
}

// ---- tank ----

fn tank_tests(make: Make) -> Rows {
    let mut r = Rows::new();
    let t = tank();
    let new = |slope: f32| settled(make, slope, &t, 0.9);
    {
        let mut w = new(0.0);
        let a = w.state(0);
        drive(w.as_mut(), 5.0, pedals(0.0, 0.0, 1.0));
        r.push(("rest: height", format!("{:.3} m", w.state(0).position[1])));
        r.push(("rest: creep over 5 s", format!("{:.4} m", position(&a).distance(position(&w.state(0))))));
        drive(w.as_mut(), 5.0, pedals(1.0, 0.0, 0.0));
        r.push(("speed after 5 s", format!("{:.2} m/s", speed(&w.state(0)))));
        drive(w.as_mut(), 10.0, pedals(1.0, 0.0, 0.0));
        let s = w.state(0);
        r.push(("speed after 15 s, gear", format!("{:.2} m/s, {}", speed(&s), s.gear)));
        let (distance, time) = stop(w.as_mut());
        r.push(("braking to stop", format!("{distance:.1} m in {time:.2} s")));
    }
    for (label, left, right) in [("turning on the spot: turn rate", -1.0, 1.0), ("gentle turn, one track at 60 %: turn rate", 0.6, 1.0)] {
        let mut w = new(0.0);
        drive(w.as_mut(), 8.0, Input { left_ratio: left, right_ratio: right, ..pedals(1.0, 0.0, 0.0) });
        let s = w.state(0);
        r.push((label, format!("{:.1} deg/s at {:.1} m/s", s.angular_velocity[1].abs().to_degrees(), speed(&s))));
    }
    {
        let mut w = new(20.0);
        let a = w.state(0);
        drive(w.as_mut(), 8.0, pedals(1.0, 0.0, 0.0));
        r.push(("up a 20 deg hill for 8 s", format!("{:.1} m", w.state(0).position[2] - a.position[2])));
    }
    r
}

// ---- traffic ----

fn traffic(make: Make, count: usize, threads: usize, parked: bool) -> (f64, u64) {
    let mut w = world(make, 0.0, threads);
    let c = car();
    for i in 0..count {
        w.add_vehicle(&c, Vec3::new((i % 20) as f32 * 8.0, 0.67, (i / 20) as f32 * 12.0), Quat::IDENTITY);
    }
    let mut total = 0.0;
    for t in 0..600 {
        for i in 0..count {
            let input = if parked {
                pedals(0.0, 0.0, 0.0)
            } else {
                pedals(if t < 60 { 0.0 } else { 0.4 }, if i % 2 == 1 { 0.2 } else { -0.2 }, if t < 60 { 1.0 } else { 0.0 })
            };
            w.input(i, input);
        }
        let begin = std::time::Instant::now();
        w.step();
        if t >= 300 || !parked {
            total += begin.elapsed().as_secs_f64() * 1000.0;
        }
    }
    let mut hash = 0xCBF29CE484222325u64;
    for i in 0..count {
        let s = w.state(i);
        for f in s.position.iter().chain(&s.velocity) {
            hash = (hash ^ u64::from(f.to_bits())).wrapping_mul(0x100000001B3);
        }
    }
    (total / if parked { 300.0 } else { 600.0 }, hash)
}

fn traffic_tests(make: Make) -> Rows {
    let (one, a) = traffic(make, 200, 1, false);
    let (eight, b) = traffic(make, 200, 8, false);
    let (_, c) = traffic(make, 200, 8, false);
    let (parked, _) = traffic(make, 200, 8, true);
    vec![
        ("200 cars driving, per step, 1 thread", format!("{one:.2} ms")),
        ("200 cars driving, per step, 8 threads", format!("{eight:.2} ms")),
        ("200 cars parked, per step, 8 threads", format!("{parked:.3} ms")),
        ("1 and 8 threads, and a rerun, agree", if a == b && b == c { "exactly".into() } else { "NO".into() }),
    ]
}

fn main() {
    let jolt: Make = |g, t| Box::new(Reference::new(g, t));
    let ours: Make = |g, t| Box::new(Ours::new(g, t));
    let only = std::env::args().nth(1);
    if only.as_deref() == Some("trace") {
        println!("Jolt");
        traces(jolt);
        println!("ours");
        traces(ours);
        return;
    }
    let groups: [(&str, fn(Make) -> Rows); 4] = [("car", car_tests), ("motorcycle", motorcycle_tests), ("tracked vehicle", tank_tests), ("traffic", traffic_tests)];
    for (name, tests) in groups {
        if only.as_deref().is_some_and(|o| !name.starts_with(o)) {
            continue;
        }
        let a = tests(jolt);
        let b = tests(ours);
        println!("\n{name:<50} {:<36} ours on PhysX", "Jolt's own");
        for ((label, x), (_, y)) in a.iter().zip(&b) {
            println!("{label:<50} {x:<36} {y}");
        }
    }
}

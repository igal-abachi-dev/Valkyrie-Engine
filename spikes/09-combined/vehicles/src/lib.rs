//! Spike 9's link to the vehicle module (spikes/14-vehicle-module): a C interface over
//! vehicles that live in the PhysX scene spike 9 already runs.
//!
//! Every function must be called while that scene is not simulating.

use glam::{Quat, Vec3};
use std::ffi::c_void;
use vehicle::desc::*;
use vehicle::presets;
use vehicle::worlds::{Ours, Rig};

const CAR: i32 = 0;
const MOTORCYCLE_KIND: i32 = 1;

#[repr(C)]
pub struct VhState {
    position: [f32; 3],
    rotation: [f32; 4],
    velocity: [f32; 3],
    rpm: f32,
    gear: i32,
    wheels_on_ground: i32,
}

#[repr(C)]
pub struct VhWheel {
    position: [f32; 3],
    rotation: [f32; 4],
}

pub struct Host {
    ours: Ours,
    kinds: Vec<i32>,
    /// Each vehicle's pose before the latest step, to draw between two steps.
    previous: Vec<(Vec3, Quat)>,
}

/// The test car, resized to the body spike 9 draws and made 1.5 t.
fn city_car() -> VehicleDesc {
    let mut d = presets::car();
    let lighter = 1500.0 / d.mass;
    d.mass = 1500.0;
    d.inertia = d.inertia.map(|i| i * lighter);
    d.half = [0.9, 0.55, 2.2];
    d.box_centre = [0.0, 0.4, 0.0];
    for i in 0..d.n_wheels as usize {
        let w = &mut d.wheels[i];
        w.position = [0.85 * w.position[0].signum(), -0.108, if i < 2 { 1.45 } else { -1.45 }];
        // The same ride frequency on the lighter body.
        w.spring *= lighter;
        w.damper *= lighter;
    }
    presets::with_anti_roll(d)
}

fn describe(kind: i32) -> VehicleDesc {
    match kind {
        CAR => city_car(),
        MOTORCYCLE_KIND => presets::motorcycle(),
        _ => presets::tank(),
    }
}

fn facing(yaw: f32) -> Quat {
    Quat::from_rotation_y(yaw)
}

impl Host {
    fn pose(&self, car: usize) -> (Vec3, Quat) {
        let s = self.ours.state(car);
        (s.position.into(), Quat::from_array(s.rotation).normalize())
    }

    fn between(&self, car: usize, alpha: f32) -> (Vec3, Quat) {
        let (now_p, now_q) = self.pose(car);
        let (was_p, was_q) = self.previous[car];
        (was_p.lerp(now_p, alpha), was_q.slerp(now_q, alpha))
    }
}

/// # Safety
/// `scene` must be a live `PxScene` with continuous collision enabled.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_create(scene: *mut c_void, threads: i32) -> *mut Host {
    let ours = unsafe { Ours::attach(scene, Vec3::new(0.0, -9.81, 0.0), threads.max(1) as usize) };
    Box::into_raw(Box::new(Host { ours, kinds: Vec::new(), previous: Vec::new() }))
}

/// A fixed box, for walls.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_add_box(h: *mut Host, half: *const [f32; 3], position: *const [f32; 3], rotation: *const [f32; 4], friction: f32) {
    let h = unsafe { &mut *h };
    let (half, position, rotation) = unsafe { (*half, *position, *rotation) };
    h.ours.add_box(half.into(), position.into(), Quat::from_array(rotation), 0.0, friction);
}

/// Adds a vehicle facing `yaw` (0 faces +z, a quarter turn faces +x). Returns its number.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_add(h: *mut Host, kind: i32, position: *const [f32; 3], yaw: f32) -> i32 {
    let h = unsafe { &mut *h };
    let position = Vec3::from(unsafe { *position });
    let car = h.ours.add_vehicle(&describe(kind), position, facing(yaw));
    // The road is the only surface here: grip is the tyre's own.
    h.ours.tyre_friction_only(car);
    h.kinds.push(kind);
    h.previous.push((position, facing(yaw)));
    car as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_place(h: *mut Host, car: i32, position: *const [f32; 3], yaw: f32) {
    let h = unsafe { &mut *h };
    let position = Vec3::from(unsafe { *position });
    h.ours.place(car as usize, position, facing(yaw));
    h.previous[car as usize] = (position, facing(yaw));
}

/// `forward` -1 (reverse) to 1, `right` -1 to 1, `brake` and `handbrake` 0 to 1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_input(h: *mut Host, car: i32, forward: f32, right: f32, brake: f32, handbrake: f32) {
    let h = unsafe { &mut *h };
    let mut input = Input { forward, right, brake, handbrake, left_ratio: 1.0, right_ratio: 1.0 };
    if h.kinds[car as usize] > MOTORCYCLE_KIND {
        // A tank steers with its tracks, and can turn where it stands.
        input.brake = brake.max(handbrake);
        if right != 0.0 {
            let (inner, outer) = if forward == 0.0 { (-1.0, 1.0) } else { (1.0 - 0.7 * right.abs(), 1.0) };
            (input.left_ratio, input.right_ratio) = if right > 0.0 { (outer, inner) } else { (inner, outer) };
            if forward == 0.0 {
                input.forward = 1.0;
                input.brake = 0.0;
            }
        }
    }
    h.ours.input(car as usize, input);
}

/// The vehicles' part of one physics step. The caller steps the scene afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_solve(h: *mut Host, dt: f32) {
    let h = unsafe { &mut *h };
    for car in 0..h.kinds.len() {
        h.previous[car] = h.pose(car);
    }
    h.ours.solve(dt);
}

/// `alpha` 1 is the latest step; less draws between it and the one before.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_state(h: *const Host, car: i32, alpha: f32, out: *mut VhState) {
    let h = unsafe { &*h };
    let car = car as usize;
    let s = h.ours.state(car);
    let (p, q) = h.between(car, alpha);
    unsafe {
        *out = VhState { position: p.to_array(), rotation: q.to_array(), velocity: s.velocity, rpm: s.rpm, gear: s.gear, wheels_on_ground: s.wheels_on_ground };
    }
}

/// Where each wheel is drawn. Its axle is the local x axis. Returns how many were written.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_wheels(h: *const Host, car: i32, alpha: f32, out: *mut VhWheel, most: i32) -> i32 {
    let h = unsafe { &*h };
    let car = car as usize;
    let (p, q) = h.between(car, alpha);
    let v = &h.ours.vehicles[car];
    let n = v.wheels.len().min(most.max(0) as usize);
    for i in 0..n {
        let (w, d) = (&v.wheels[i], &v.desc.wheels[i]);
        let attach = p + q * Vec3::from(d.position);
        let centre = attach + q * Vec3::from(d.suspension_direction).normalize() * w.suspension_length;
        let steer = Quat::from_axis_angle(Vec3::from(d.steering_axis).normalize(), w.steer);
        let rotation = q * steer * Quat::from_rotation_x(w.angle);
        unsafe { out.add(i).write(VhWheel { position: centre.to_array(), rotation: rotation.to_array() }) };
    }
    n as i32
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vh_destroy(h: *mut Host) {
    drop(unsafe { Box::from_raw(h) });
}

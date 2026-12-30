//! Two worlds behind one interface, so every test drives both: our module on PhysX, and
//! Jolt with its own vehicle code.

use crate::desc::*;
use crate::vehicle::{Body, Effects, Ground, Hit, Probe, Vehicle};
use glam::{Mat3, Quat, Vec3};
use rayon::prelude::*;
use std::ffi::c_void;
use std::sync::Arc;

pub const DT: f32 = 1.0 / 60.0;

pub trait Rig {
    /// A fixed box when `mass` is 0, else a loose one. Returns its id.
    fn add_box(&mut self, half: Vec3, position: Vec3, rotation: Quat, mass: f32, friction: f32) -> u32;
    /// Adds the chassis at `position` (its centre of mass) and the vehicle on it. Returns the car's number.
    fn add_vehicle(&mut self, desc: &VehicleDesc, position: Vec3, rotation: Quat) -> usize;
    fn input(&mut self, car: usize, input: Input);
    fn step(&mut self);
    fn state(&self, car: usize) -> VehicleState;
    /// Position and velocity of a body added with `add_box`.
    fn body_motion(&self, id: u32) -> (Vec3, Vec3);
    fn set_gravity(&mut self, car: usize, gravity: Vec3);
    fn check_ground_every(&mut self, car: usize, steps: u32);
    /// A tyre hook that scales the friction limit.
    fn scale_grip(&mut self, car: usize, scale: f32);
    /// A combine function that takes the tyre's friction and ignores the ground's.
    fn tyre_friction_only(&mut self, car: usize);
    /// Time spent so far in our vehicle code and in PhysX's step, if known.
    fn split_ms(&self) -> Option<(f64, f64)> {
        None
    }
}

#[repr(C)]
#[derive(Default)]
struct RawBody {
    centre: [f32; 3],
    rotation: [f32; 4],
    velocity: [f32; 3],
    angular: [f32; 3],
    inverse_mass: f32,
    inverse_inertia: [f32; 9],
}

#[repr(C)]
#[derive(Default)]
struct RawHit {
    body: u32,
    distance: f32,
    point: [f32; 3],
    normal: [f32; 3],
    friction: f32,
}

unsafe extern "C" {
    fn pxw_create(gravity: *const f32, threads: i32) -> *mut c_void;
    fn pxw_destroy(w: *mut c_void);
    fn pxw_add_box(w: *mut c_void, half: *const f32, position: *const f32, rotation: *const f32, centre: *const f32, mass: f32, inertia: *const f32, friction: f32) -> u32;
    fn pxw_body(w: *mut c_void, id: u32, out: *mut RawBody);
    fn pxw_add_velocity(w: *mut c_void, id: u32, v: *const f32, angular: *const f32);
    fn pxw_shift(w: *mut c_void, id: u32, by: *const f32);
    fn pxw_sleeping(w: *mut c_void, id: u32) -> bool;
    fn pxw_sleep(w: *mut c_void, id: u32, asleep: bool);
    fn pxw_awake(w: *mut c_void, id: u32) -> bool;
    fn pxw_cast(w: *const c_void, ignore: u32, shape: i32, radius: f32, half_width: f32, origin: *const f32, rotation: *const f32, direction: *const f32, length: f32, up: *const f32, min_up: f32, out: *mut RawHit) -> bool;
    fn pxw_step(w: *mut c_void, dt: f32);
    fn pxw_attach(scene: *mut c_void) -> *mut c_void;
    fn pxw_ccd(w: *mut c_void, id: u32, on: bool);
    fn pxw_place(w: *mut c_void, id: u32, position: *const f32, rotation: *const f32);
}

#[cfg(not(feature = "hosted"))]
unsafe extern "C" {
    fn jr_create(gravity: *const f32, threads: i32) -> *mut c_void;
    fn jr_destroy(w: *mut c_void);
    fn jr_add_box(w: *mut c_void, half: *const f32, position: *const f32, rotation: *const f32, centre: *const f32, mass: f32, inertia: *const f32, friction: f32) -> u32;
    fn jr_body(w: *mut c_void, id: u32, position: *mut f32, velocity: *mut f32);
    fn jr_add_vehicle(w: *mut c_void, body: u32, desc: *const VehicleDesc);
    fn jr_input(w: *mut c_void, car: i32, input: *const Input);
    fn jr_state(w: *mut c_void, car: i32, out: *mut VehicleState);
    fn jr_step(w: *mut c_void, dt: f32);
    fn jr_set_gravity(w: *mut c_void, car: i32, gravity: *const f32);
    fn jr_check_every(w: *mut c_void, car: i32, steps: i32);
    fn jr_scale_grip(w: *mut c_void, car: i32, scale: f32);
    fn jr_tyre_friction_only(w: *mut c_void, car: i32);
}

pub struct PhysxScene {
    raw: *mut c_void,
    gravity: Vec3,
}

// The vehicle module only reads the scene while solving in parallel, which PhysX allows.
unsafe impl Sync for PhysxScene {}

impl Ground for PhysxScene {
    fn body(&self, id: u32) -> Body {
        let mut b = RawBody::default();
        unsafe { pxw_body(self.raw, id, &mut b) };
        Body {
            centre: b.centre.into(),
            rotation: Quat::from_array(b.rotation),
            velocity: b.velocity.into(),
            angular: b.angular.into(),
            inverse_mass: b.inverse_mass,
            inverse_inertia: Mat3::from_cols_array(&b.inverse_inertia),
        }
    }

    fn cast(&self, ignore: u32, probe: Probe, origin: Vec3, direction: Vec3, length: f32, up: Vec3, min_up: f32) -> Option<Hit> {
        let (shape, radius, half_width, rotation) = match probe {
            Probe::Ray => (0, 0.0, 0.0, Quat::IDENTITY),
            Probe::Sphere { radius } => (1, radius, 0.0, Quat::IDENTITY),
            Probe::Cylinder { radius, half_width, rotation } => (2, radius, half_width, rotation),
        };
        let mut h = RawHit::default();
        let found = unsafe {
            pxw_cast(self.raw, ignore, shape, radius, half_width, origin.to_array().as_ptr(), rotation.to_array().as_ptr(), direction.to_array().as_ptr(), length, up.to_array().as_ptr(), min_up, &mut h)
        };
        found.then(|| Hit { body: h.body, distance: h.distance, point: h.point.into(), normal: h.normal.into(), friction: h.friction })
    }

    fn gravity(&self) -> Vec3 {
        self.gravity
    }
}

/// Our vehicle module on PhysX.
pub struct Ours {
    pub scene: PhysxScene,
    pub vehicles: Vec<Vehicle>,
    calm: Vec<u32>,
    solve_ms: f64,
    physics_ms: f64,
    pool: rayon::ThreadPool,
    /// Switch continuous collision on for fast chassis. Only a host scene allows it.
    ccd: bool,
}

impl Ours {
    pub fn new(gravity: Vec3, threads: usize) -> Self {
        let raw = unsafe { pxw_create(gravity.to_array().as_ptr(), threads as i32) };
        Ours {
            scene: PhysxScene { raw, gravity },
            vehicles: Vec::new(),
            calm: Vec::new(),
            solve_ms: 0.0,
            physics_ms: 0.0,
            pool: rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap(),
            ccd: false,
        }
    }

    /// Put vehicles into a `PxScene` the host runs. The host steps it, after `solve`.
    ///
    /// # Safety
    /// `scene` must be a live `PxScene` with continuous collision enabled that is not
    /// simulating during any call on the returned value.
    pub unsafe fn attach(scene: *mut c_void, gravity: Vec3, threads: usize) -> Self {
        Ours {
            scene: PhysxScene { raw: unsafe { pxw_attach(scene) }, gravity },
            vehicles: Vec::new(),
            calm: Vec::new(),
            solve_ms: 0.0,
            physics_ms: 0.0,
            pool: rayon::ThreadPoolBuilder::new().num_threads(threads).build().unwrap(),
            ccd: true,
        }
    }

    /// Stand a vehicle somewhere else, at rest and with its wheels and engine reset.
    pub fn place(&mut self, car: usize, position: Vec3, rotation: Quat) {
        let v = &mut self.vehicles[car];
        let mut fresh = Vehicle::new(v.desc, v.body);
        fresh.combine_friction = v.combine_friction.clone();
        fresh.tyre_hook = v.tyre_hook.clone();
        *v = fresh;
        unsafe { pxw_place(self.scene.raw, v.body, position.to_array().as_ptr(), rotation.to_array().as_ptr()) };
        self.wake(car);
    }
}

impl Ours {
    fn wake(&mut self, car: usize) {
        let body = self.vehicles[car].body;
        self.calm[car] = 0;
        unsafe {
            if pxw_sleeping(self.scene.raw, body) {
                pxw_sleep(self.scene.raw, body, false);
            }
        }
    }

    /// PhysX wakes a car that something touches, but the wheels are not shapes: a car must
    /// also wake when a loose thing it stands on wakes.
    fn wake_if_ground_moves(&mut self, car: usize) {
        let v = &self.vehicles[car];
        let raw = self.scene.raw;
        if unsafe { pxw_sleeping(raw, v.body) } && v.wheels.iter().filter_map(|w| w.contact).any(|c| unsafe { pxw_awake(raw, c.body) }) {
            self.wake(car);
        }
    }
}

impl Drop for Ours {
    fn drop(&mut self) {
        unsafe { pxw_destroy(self.scene.raw) };
    }
}

impl Rig for Ours {
    fn add_box(&mut self, half: Vec3, position: Vec3, rotation: Quat, mass: f32, friction: f32) -> u32 {
        unsafe {
            pxw_add_box(self.scene.raw, half.to_array().as_ptr(), position.to_array().as_ptr(), rotation.to_array().as_ptr(), [0.0f32; 3].as_ptr(), mass, [0.0f32; 3].as_ptr(), friction)
        }
    }

    fn add_vehicle(&mut self, d: &VehicleDesc, position: Vec3, rotation: Quat) -> usize {
        let id = unsafe {
            pxw_add_box(self.scene.raw, d.half.as_ptr(), position.to_array().as_ptr(), rotation.to_array().as_ptr(), d.box_centre.as_ptr(), d.mass, d.inertia.as_ptr(), 0.2)
        };
        self.vehicles.push(Vehicle::new(*d, id));
        self.calm.push(0);
        self.vehicles.len() - 1
    }

    fn input(&mut self, car: usize, input: Input) {
        let v = &mut self.vehicles[car];
        v.input = input;
        // Brakes alone do not wake a parked car.
        if input.forward != 0.0 {
            self.wake(car);
        }
    }

    fn step(&mut self) {
        self.solve(DT);
        let begin = std::time::Instant::now();
        unsafe { pxw_step(self.scene.raw, DT) };
        self.physics_ms += begin.elapsed().as_secs_f64() * 1000.0;
    }

    fn state(&self, car: usize) -> VehicleState {
        Ours::state_of(self, car)
    }

    fn body_motion(&self, id: u32) -> (Vec3, Vec3) {
        let b = self.scene.body(id);
        (b.centre, b.velocity)
    }

    fn set_gravity(&mut self, car: usize, gravity: Vec3) {
        self.vehicles[car].gravity = Some(gravity);
        self.wake(car);
    }

    fn check_ground_every(&mut self, car: usize, steps: u32) {
        self.vehicles[car].check_ground_every = steps;
    }

    fn scale_grip(&mut self, car: usize, scale: f32) {
        self.vehicles[car].tyre_hook = Some(Arc::new(move |t| {
            (scale * t.friction_long * t.suspension_impulse, scale * t.friction_lat * t.suspension_impulse)
        }));
    }

    fn tyre_friction_only(&mut self, car: usize) {
        self.vehicles[car].combine_friction = Arc::new(|_, long, lat, _, _| (long, lat));
    }

    fn split_ms(&self) -> Option<(f64, f64)> {
        Some((self.solve_ms, self.physics_ms))
    }
}

impl Ours {
    pub fn state_of(&self, car: usize) -> VehicleState {
        let v = &self.vehicles[car];
        let b = self.scene.body(v.body);
        VehicleState {
            position: b.centre.to_array(),
            rotation: b.rotation.to_array(),
            velocity: b.velocity.to_array(),
            angular_velocity: b.angular.to_array(),
            rpm: v.rpm,
            gear: v.gear(),
            wheels_on_ground: v.wheels_on_ground(),
        }
    }

    /// The vehicles' part of a step: read the world, then push the bodies. The world is
    /// stepped afterwards, by `Rig::step` or by the host.
    pub fn solve(&mut self, dt: f32) {
        let begin = std::time::Instant::now();
        for i in 0..self.vehicles.len() {
            self.wake_if_ground_moves(i);
        }
        let scene = &self.scene;
        let effects: Vec<Option<Effects>> = self.pool.install(|| {
            self.vehicles
                .par_iter_mut()
                .map(|v| (!unsafe { pxw_sleeping(scene.raw, v.body) }).then(|| v.step(scene, dt)))
                .collect()
        });
        for (i, e) in effects.into_iter().enumerate() {
            let Some(e) = e else { continue };
            let v = &self.vehicles[i];
            let raw = self.scene.raw;
            unsafe {
                // A parked, motionless car goes to sleep and costs nothing until it is touched or driven.
                let body = self.scene.body(v.body);
                // Still now, and the forces on it would leave it still.
                let after = body.velocity + e.velocity + self.scene.gravity * dt;
                let still = v.idle() && body.velocity.length() < 0.03 && body.angular.length() < 0.03 && after.length() < 0.03;
                self.calm[i] = if still { self.calm[i] + 1 } else { 0 };
                if self.calm[i] > 60 {
                    pxw_sleep(raw, v.body, true);
                    continue;
                }
                pxw_add_velocity(raw, v.body, e.velocity.to_array().as_ptr(), e.angular.to_array().as_ptr());
                if e.shift != Vec3::ZERO {
                    pxw_shift(raw, v.body, e.shift.to_array().as_ptr());
                }
                for (id, dv, dw) in e.ground {
                    pxw_add_velocity(raw, id, dv.to_array().as_ptr(), dw.to_array().as_ptr());
                }
                if self.ccd {
                    pxw_ccd(raw, v.body, body.velocity.length_squared() > 100.0);
                }
            }
        }
        self.solve_ms += begin.elapsed().as_secs_f64() * 1000.0;
    }
}

#[cfg(not(feature = "hosted"))]
/// Jolt with its own vehicle code: the reference.
pub struct Reference {
    raw: *mut c_void,
    cars: usize,
}

#[cfg(not(feature = "hosted"))]
impl Reference {
    pub fn new(gravity: Vec3, threads: usize) -> Self {
        Reference { raw: unsafe { jr_create(gravity.to_array().as_ptr(), threads as i32) }, cars: 0 }
    }
}

#[cfg(not(feature = "hosted"))]
impl Drop for Reference {
    fn drop(&mut self) {
        unsafe { jr_destroy(self.raw) };
    }
}

#[cfg(not(feature = "hosted"))]
impl Rig for Reference {
    fn add_box(&mut self, half: Vec3, position: Vec3, rotation: Quat, mass: f32, friction: f32) -> u32 {
        unsafe {
            jr_add_box(self.raw, half.to_array().as_ptr(), position.to_array().as_ptr(), rotation.to_array().as_ptr(), [0.0f32; 3].as_ptr(), mass, [0.0f32; 3].as_ptr(), friction)
        }
    }

    fn add_vehicle(&mut self, d: &VehicleDesc, position: Vec3, rotation: Quat) -> usize {
        unsafe {
            let id = jr_add_box(self.raw, d.half.as_ptr(), position.to_array().as_ptr(), rotation.to_array().as_ptr(), d.box_centre.as_ptr(), d.mass, d.inertia.as_ptr(), 0.2);
            jr_add_vehicle(self.raw, id, d);
        }
        self.cars += 1;
        self.cars - 1
    }

    fn input(&mut self, car: usize, input: Input) {
        unsafe { jr_input(self.raw, car as i32, &input) };
    }

    fn step(&mut self) {
        unsafe { jr_step(self.raw, DT) };
    }

    fn state(&self, car: usize) -> VehicleState {
        let mut s = VehicleState::default();
        unsafe { jr_state(self.raw, car as i32, &mut s) };
        s
    }

    fn body_motion(&self, id: u32) -> (Vec3, Vec3) {
        let (mut p, mut v) = ([0.0f32; 3], [0.0f32; 3]);
        unsafe { jr_body(self.raw, id, p.as_mut_ptr(), v.as_mut_ptr()) };
        (p.into(), v.into())
    }

    fn set_gravity(&mut self, car: usize, gravity: Vec3) {
        unsafe { jr_set_gravity(self.raw, car as i32, gravity.to_array().as_ptr()) };
    }

    fn check_ground_every(&mut self, car: usize, steps: u32) {
        unsafe { jr_check_every(self.raw, car as i32, steps as i32) };
    }

    fn scale_grip(&mut self, car: usize, scale: f32) {
        unsafe { jr_scale_grip(self.raw, car as i32, scale) };
    }

    fn tyre_friction_only(&mut self, car: usize) {
        unsafe { jr_tyre_friction_only(self.raw, car as i32) };
    }
}

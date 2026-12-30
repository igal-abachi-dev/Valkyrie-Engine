//! Cars, motorcycles and tracked vehicles on top of any rigid body engine.
//!
//! The model follows the vehicle code of Jolt Physics 5.7.0 (Copyright 2021 Jorrit Rouwe,
//! MIT licence, see LICENSE-JOLT). Jolt solves a vehicle inside its own solver; here each
//! step solves suspension and tyres on a copy of the body's velocity and hands the engine
//! only the change. The engine needs no more than the [`Ground`] trait.
//!
//! [`Vehicle::step`] reads the world and changes nothing in it, so vehicles can be solved in
//! parallel. Apply the returned [`Effects`] afterwards, in a fixed order, then step physics.

use crate::desc::*;
use glam::{Mat3, Quat, Vec3};
use std::sync::Arc;

const RPM_PER_RADIAN_PER_SECOND: f32 = 60.0 / std::f32::consts::TAU;
const ITERATIONS: usize = 10;

/// A rigid body as the module sees it. A fixed body has no inverse mass.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub centre: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub angular: Vec3,
    pub inverse_mass: f32,
    pub inverse_inertia: Mat3,
}

impl Body {
    pub const FIXED: Body = Body {
        centre: Vec3::ZERO,
        rotation: Quat::IDENTITY,
        velocity: Vec3::ZERO,
        angular: Vec3::ZERO,
        inverse_mass: 0.0,
        inverse_inertia: Mat3::ZERO,
    };

    pub fn point_velocity(&self, p: Vec3) -> Vec3 {
        self.velocity + self.angular.cross(p - self.centre)
    }

    fn push(&mut self, impulse: Vec3, at: Vec3) {
        self.velocity += impulse * self.inverse_mass;
        self.angular += self.inverse_inertia * (at - self.centre).cross(impulse);
    }

    fn twist(&mut self, impulse: Vec3) {
        self.angular += self.inverse_inertia * impulse;
    }
}

/// The shape swept to find the ground under a wheel.
#[derive(Clone, Copy, Debug)]
pub enum Probe {
    Ray,
    Sphere { radius: f32 },
    Cylinder { radius: f32, half_width: f32, rotation: Quat },
}

#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub body: u32,
    pub distance: f32,
    pub point: Vec3,
    pub normal: Vec3,
    pub friction: f32,
}

/// What the module asks of the physics engine.
pub trait Ground: Sync {
    fn body(&self, id: u32) -> Body;
    /// The nearest surface along `direction` whose normal has at least `min_up` of `up` in it.
    fn cast(&self, ignore: u32, probe: Probe, origin: Vec3, direction: Vec3, length: f32, up: Vec3, min_up: f32) -> Option<Hit>;
    fn gravity(&self) -> Vec3;
}

/// What one step wants changed: the chassis, and the bodies it drove over.
#[derive(Default, Debug)]
pub struct Effects {
    pub velocity: Vec3,
    pub angular: Vec3,
    /// Moves the chassis out of the ground when a suspension has bottomed out.
    pub shift: Vec3,
    pub ground: Vec<(u32, Vec3, Vec3)>,
}

/// One row of the solver: an impulse along a fixed direction at a fixed point.
#[derive(Clone, Copy, Default)]
struct Row {
    active: bool,
    direction: Vec3,
    at: Vec3,
    mass: f32,
    softness: f32,
    bias: f32,
}

impl Row {
    fn new(body: &Body, ground: &Body, at: Vec3, direction: Vec3) -> Row {
        let inverse = |b: &Body| {
            let r = (at - b.centre).cross(direction);
            b.inverse_mass + r.dot(b.inverse_inertia * r)
        };
        let k = inverse(body) + if ground.inverse_mass > 0.0 { inverse(ground) } else { 0.0 };
        Row { active: k > 0.0, direction, at, mass: 1.0 / k, softness: 0.0, bias: 0.0 }
    }

    /// Turns the row into a spring of `stiffness` and `damping`, compressed by `-c`.
    fn soften(&mut self, dt: f32, c: f32, stiffness: f32, damping: f32, extra_bias: f32) {
        let inverse_mass = 1.0 / self.mass;
        self.softness = 1.0 / (dt * (damping + dt * stiffness));
        self.bias = extra_bias + dt * stiffness * self.softness * c;
        self.mass = 1.0 / (inverse_mass + self.softness);
    }

    fn apply(&self, body: &mut Body, ground: &mut Body, impulse: f32) {
        body.push(self.direction * impulse, self.at);
        ground.push(-self.direction * impulse, self.at);
    }

    /// Solves towards zero relative speed, keeping the total impulse within `min..max`.
    fn solve(&self, body: &mut Body, ground: &mut Body, total: &mut f32, min: f32, max: f32) {
        if !self.active {
            return;
        }
        let speed = self.direction.dot(body.point_velocity(self.at) - ground.point_velocity(self.at));
        let new = (*total - self.mass * (speed + self.bias + self.softness * *total)).clamp(min, max);
        let change = new - *total;
        *total = new;
        self.apply(body, ground, change);
    }
}

#[derive(Clone, Copy, Default)]
pub struct Wheel {
    pub angular_velocity: f32,
    pub angle: f32,
    pub steer: f32,
    pub suspension_length: f32,
    pub contact: Option<Contact>,
    pub suspension_impulse: f32,
    pub stop_impulse: f32,
    pub longitudinal_impulse: f32,
    pub lateral_impulse: f32,
    pub longitudinal_slip: f32,
    /// Angle between where the wheel points and where it moves, in radians.
    pub lateral_slip: f32,
    max_lateral: f32,
    friction_long: f32,
    friction_lat: f32,
    brake_impulse: f32,
    anti_roll: f32,
    track: usize,
    ground: usize,
    suspension: Row,
    stop: Row,
    long: Row,
    lat: Row,
}

#[derive(Clone, Copy, Debug)]
pub struct Contact {
    pub body: u32,
    pub point: Vec3,
    pub normal: Vec3,
    pub longitudinal: Vec3,
    pub lateral: Vec3,
    pub ground_velocity: Vec3,
    pub friction: f32,
    plane: f32,
}

/// What a tyre hook is told. It returns the largest forward and sideways impulses allowed.
pub struct TyreState {
    pub wheel: usize,
    pub suspension_impulse: f32,
    pub friction_long: f32,
    pub friction_lat: f32,
    pub slip_ratio: f32,
    pub slip_angle: f32,
    pub dt: f32,
}

/// Arguments: wheel, tyre friction forward and sideways, the ground body, its friction.
pub type CombineFriction = Arc<dyn Fn(usize, f32, f32, u32, f32) -> (f32, f32) + Send + Sync>;
pub type TyreHook = Arc<dyn Fn(&TyreState) -> (f32, f32) + Send + Sync>;

#[derive(Clone)]
struct Transmission {
    gear: i32,
    clutch: f32,
    switch_left: f32,
    release_left: f32,
    latency_left: f32,
}

impl Transmission {
    fn ratio(&self, d: &TransmissionDesc) -> f32 {
        match self.gear {
            0 => 0.0,
            g if g < 0 => d.reverse[(-g - 1) as usize],
            g => d.forward[(g - 1) as usize],
        }
    }

    fn update(&mut self, d: &TransmissionDesc, dt: f32, rpm: f32, forward: f32, can_shift_up: bool) {
        if d.automatic == 0 {
            return;
        }
        let old = self.gear;
        if self.gear == 0 || forward * (self.gear as f32) < 0.0 {
            self.gear = if forward > 0.0 { 1 } else if forward < 0.0 { -1 } else { 0 };
        } else if self.latency_left == 0.0 {
            if can_shift_up && rpm > d.shift_up_rpm {
                if self.gear < 0 {
                    if self.gear > -d.n_reverse {
                        self.gear -= 1;
                    }
                } else if self.gear < d.n_forward {
                    self.gear += 1;
                }
            } else if rpm < d.shift_down_rpm {
                if self.gear < 0 {
                    if self.gear < if forward != 0.0 { -1 } else { 0 } {
                        self.gear += 1;
                    }
                } else if self.gear > i32::from(forward != 0.0) {
                    self.gear -= 1;
                }
            }
        }
        if old != self.gear {
            self.switch_left = if old != 0 { d.switch_time } else { 0.0 };
            self.release_left = d.clutch_release_time;
            self.latency_left = d.switch_latency;
            self.clutch = 0.0;
        } else if self.switch_left > 0.0 {
            self.switch_left = (self.switch_left - dt).max(0.0);
            self.clutch = 0.0;
        } else if self.release_left > 0.0 {
            self.release_left = (self.release_left - dt).max(0.0);
            self.clutch = 1.0 - self.release_left / d.clutch_release_time;
        } else {
            self.clutch = 1.0;
            self.latency_left = (self.latency_left - dt).max(0.0);
        }
    }
}

/// Cloning a vehicle saves its whole state; together with the body's this is enough to rewind it.
#[derive(Clone)]
pub struct Vehicle {
    pub desc: VehicleDesc,
    pub body: u32,
    pub input: Input,
    pub wheels: Vec<Wheel>,
    pub rpm: f32,
    /// Replaces the world's gravity for this vehicle: loops, walls, small planets.
    pub gravity: Option<Vec3>,
    /// Look for the ground every this many steps and predict in between. 0 never looks.
    pub check_ground_every: u32,
    /// How tyre and ground friction combine: the geometric mean unless replaced.
    pub combine_friction: CombineFriction,
    /// Replaces the friction limit of each tyre, for custom tyre models.
    pub tyre_hook: Option<TyreHook>,
    steps: u32,
    transmission: Transmission,
    previous_dt: f32,
    track_velocity: [f32; 2],
    target_lean: Vec3,
    lean_integral: f32,
    lean_applied: f32,
}

impl Vehicle {
    pub fn new(desc: VehicleDesc, body: u32) -> Self {
        let mut wheels = vec![Wheel::default(); desc.n_wheels as usize];
        for (w, d) in wheels.iter_mut().zip(&desc.wheels) {
            w.suspension_length = d.suspension_max;
        }
        if desc.kind == TRACKED {
            for (t, track) in desc.tracks.iter().enumerate() {
                for &w in &track.wheels[..track.n_wheels as usize] {
                    wheels[w as usize].track = t;
                }
            }
        }
        Vehicle {
            body,
            input: Input { left_ratio: 1.0, right_ratio: 1.0, ..Default::default() },
            wheels,
            rpm: desc.engine.min_rpm,
            gravity: None,
            check_ground_every: 1,
            combine_friction: Arc::new(|_, long, lat, _, ground| ((long * ground).sqrt(), (lat * ground).sqrt())),
            tyre_hook: None,
            steps: 0,
            transmission: Transmission { gear: 0, clutch: 1.0, switch_left: 0.0, release_left: 0.0, latency_left: 0.0 },
            previous_dt: 0.0,
            track_velocity: [0.0; 2],
            target_lean: Vec3::Y,
            lean_integral: 0.0,
            lean_applied: 0.0,
            desc,
        }
    }

    pub fn gear(&self) -> i32 {
        self.transmission.gear
    }

    /// For a manual gearbox: the gear (-1 reverse, 0 neutral) and how far the clutch is engaged.
    pub fn shift(&mut self, gear: i32, clutch: f32) {
        self.transmission.gear = gear.clamp(-self.desc.transmission.n_reverse, self.desc.transmission.n_forward);
        self.transmission.clutch = clutch.clamp(0.0, 1.0);
    }

    pub fn wheels_on_ground(&self) -> i32 {
        self.wheels.iter().filter(|w| w.contact.is_some()).count() as i32
    }

    /// Nothing asked of it and nothing turning: the engine may let the body sleep.
    pub fn idle(&self) -> bool {
        self.input.forward == 0.0
            && self.transmission.switch_left == 0.0
            && self.rpm <= 1.01 * self.desc.engine.min_rpm
            && self.wheels.iter().all(|w| w.angular_velocity.abs() <= 10f32.to_radians())
    }

    pub fn step<G: Ground>(&mut self, world: &G, dt: f32) -> Effects {
        let original = world.body(self.body);
        let mut body = original;
        let world_gravity = world.gravity();
        let gravity = self.gravity.unwrap_or(world_gravity);
        let up = (-gravity).normalize_or(Vec3::Y);
        let forward = body.rotation * Vec3::Z;

        self.steer(&body, gravity, up, dt);
        let mut grounds: Vec<(u32, Body, Body)> = Vec::new(); // id, as read, as solved
        self.probe(world, &body, up, &mut grounds);

        for bar in &self.desc.anti_roll[..self.desc.n_anti_roll as usize] {
            let (l, r) = (bar.left as usize, bar.right as usize);
            let both = self.wheels[l].contact.is_some() && self.wheels[r].contact.is_some();
            let impulse = if both { (self.wheels[r].suspension_length - self.wheels[l].suspension_length) * bar.stiffness * dt } else { 0.0 };
            self.wheels[l].anti_roll = -impulse;
            self.wheels[r].anti_roll = impulse;
        }

        if self.desc.kind == TRACKED {
            self.drive_tracks(dt);
        } else {
            self.drive_wheels(&body, dt);
        }

        // The engine will add the world's gravity during its own step, so take that off the result.
        body.velocity += gravity * dt;
        self.build_rows(&body, &grounds, dt);
        let mut fixed = Body::FIXED;

        // Start from last step's impulses, except for drive and brake.
        let ratio = if self.previous_dt > 0.0 { dt / self.previous_dt } else { 0.0 };
        for w in &mut self.wheels {
            w.longitudinal_impulse = 0.0;
            if w.contact.is_none() {
                (w.suspension_impulse, w.stop_impulse, w.lateral_impulse) = (0.0, 0.0, 0.0);
                continue;
            }
            let ground = if w.ground == usize::MAX { &mut fixed } else { &mut grounds[w.ground].2 };
            w.suspension_impulse = if w.suspension.active { w.suspension_impulse * ratio } else { 0.0 };
            w.stop_impulse = if w.stop.active { w.stop_impulse * ratio } else { 0.0 };
            w.lateral_impulse *= ratio;
            w.suspension.apply(&mut body, ground, w.suspension_impulse);
            w.stop.apply(&mut body, ground, w.stop_impulse);
            w.lat.apply(&mut body, ground, w.lateral_impulse);
        }

        // Pitch and roll limit.
        let lean_up = body.rotation * Vec3::Y;
        let limit = self.desc.max_pitch_roll.cos();
        let tilt_axis = up.cross(lean_up).normalize_or_zero();
        let limited = self.desc.max_pitch_roll < std::f32::consts::PI && up.dot(lean_up) < limit && tilt_axis != Vec3::ZERO;
        let mut tilt_impulse = 0.0f32;

        for _ in 0..ITERATIONS {
            for w in &mut self.wheels {
                if w.contact.is_none() {
                    continue;
                }
                let ground = if w.ground == usize::MAX { &mut fixed } else { &mut grounds[w.ground].2 };
                w.suspension.solve(&mut body, ground, &mut w.suspension_impulse, 0.0, f32::MAX);
                w.stop.solve(&mut body, ground, &mut w.stop_impulse, 0.0, f32::MAX);
            }
            if self.desc.kind == TRACKED {
                self.solve_tracks(&mut body, &mut grounds);
            } else {
                self.solve_tyres(&mut body, &mut grounds);
            }
            if limited {
                let k = tilt_axis.dot(body.inverse_inertia * tilt_axis);
                let new = (tilt_impulse + body.angular.dot(tilt_axis) / k).max(0.0);
                body.twist(-tilt_axis * (new - tilt_impulse));
                tilt_impulse = new;
            }
            if self.desc.kind == MOTORCYCLE {
                self.balance(&mut body, forward, dt);
            }
        }

        // A suspension past its shortest length is moved out, without adding speed.
        let mut shift = 0.0f32;
        let mut shift_direction = Vec3::ZERO;
        for (w, d) in self.wheels.iter().zip(&self.desc.wheels) {
            if let Some(c) = w.contact {
                let at = original.centre + original.rotation * Vec3::from(d.position);
                let direction = original.rotation * Vec3::from(d.suspension_direction);
                let error = c.normal.dot(at + direction * d.suspension_min) - c.plane;
                if error < shift {
                    shift = error;
                    shift_direction = c.normal;
                }
            }
        }

        self.previous_dt = dt;
        self.steps = self.steps.wrapping_add(1);
        Effects {
            velocity: body.velocity - world_gravity * dt - original.velocity,
            angular: body.angular - original.angular,
            shift: -0.2 * shift * shift_direction,
            ground: grounds
                .iter()
                .filter(|g| g.2.inverse_mass > 0.0)
                .map(|g| (g.0, g.2.velocity - g.1.velocity, g.2.angular - g.1.angular))
                .collect(),
        }
    }

    /// Where the wheels point before the ground is probed.
    fn steer(&mut self, body: &Body, gravity: Vec3, up: Vec3, dt: f32) {
        if self.desc.kind == TRACKED {
            for (w, t) in self.track_velocity.iter_mut().zip(&self.desc.tracks) {
                *w *= (1.0 - t.angular_damping * dt).max(0.0);
            }
            return;
        }
        if self.desc.kind != MOTORCYCLE {
            for (w, d) in self.wheels.iter_mut().zip(&self.desc.wheels) {
                w.steer = -self.input.right * d.max_steer;
            }
            return;
        }

        // Motorcycle: lean towards the force the wheels carried last step, and limit the steering
        // angle to what that lean can hold at this speed.
        let lean = &self.desc.lean;
        let forward = body.rotation * Vec3::Z;
        let mut target = Vec3::ZERO;
        for w in &self.wheels {
            if let Some(c) = w.contact {
                target += c.normal * (w.suspension_impulse + w.stop_impulse) + c.lateral * w.lateral_impulse;
            }
        }
        let target = target.normalize_or(up);
        self.target_lean = lean.smoothing * self.target_lean + (1.0 - lean.smoothing) * target;
        self.target_lean -= forward * self.target_lean.dot(forward);
        self.target_lean = self.target_lean.normalize_or(up);
        let level = (up - forward * up.dot(forward)).normalize_or(up);
        let angle = -sign(self.target_lean.cross(level).dot(forward)) * acos(self.target_lean.dot(level));
        if angle.abs() > lean.max_lean {
            self.target_lean = Quat::from_axis_angle(forward.normalize(), sign(angle) * lean.max_lean) * level;
        }
        let body_up = body.rotation * Vec3::Y;
        let error = -sign(self.target_lean.cross(body_up).dot(forward)) * acos(self.target_lean.dot(body_up));
        self.lean_integral += error * dt;

        let along = |d: &WheelDesc| (Vec3::from(d.position) + Vec3::from(d.suspension_direction) * d.suspension_max).z;
        let wheels = &self.desc.wheels[..self.wheels.len()];
        let wheelbase = wheels.iter().map(along).fold(f32::MIN, f32::max) - wheels.iter().map(along).fold(f32::MAX, f32::min);
        let factor = wheelbase * lean.max_lean.tan() * gravity.length();
        let speed = body.velocity.dot(forward);
        let speed_squared = speed * speed;
        for (w, d) in self.wheels.iter_mut().zip(&self.desc.wheels) {
            if d.max_steer == 0.0 {
                continue;
            }
            let caster = Vec3::from(d.steering_axis).y;
            let mut steer = self.input.right.abs() * d.max_steer;
            if speed_squared > 1.0e-6 && caster > 1.0e-6 {
                steer = steer.min((factor / (speed_squared * caster)).min(1.0).asin());
            }
            w.steer = -sign(self.input.right) * steer;
        }
        self.lean_applied = 0.0;
    }

    fn balance(&mut self, body: &mut Body, forward: Vec3, dt: f32) {
        let lean = &self.desc.lean;
        let carried = self.wheels.iter().all(|w| w.contact.is_some() && w.suspension_impulse + w.stop_impulse > 0.0);
        if !carried {
            self.lean_integral *= (1.0 - lean.integration_decay * dt).max(0.0);
            return;
        }
        let body_up = body.rotation * Vec3::Y;
        let error = -sign(self.target_lean.cross(body_up).dot(forward)) * acos(self.target_lean.dot(body_up));
        let rate = body.angular.dot(forward);
        let total = (lean.spring * error - lean.damping * rate + lean.integration * self.lean_integral) * dt;
        let before = body.angular;
        body.twist((total - self.lean_applied) * forward);
        self.lean_applied = total;
        // Cancel the sideways push this rotation would have at the contact points.
        let change = body.angular - before;
        let (mut acceleration, mut lambda) = (Vec3::ZERO, 0.0f32);
        for w in &self.wheels {
            if let Some(c) = w.contact {
                let l = w.suspension_impulse + w.stop_impulse;
                lambda += l;
                acceleration += l * change.cross(c.point - body.centre);
            }
        }
        if lambda > 0.0 {
            body.velocity -= acceleration / lambda;
        }
    }

    fn probe<G: Ground>(&mut self, world: &G, body: &Body, up: Vec3, grounds: &mut Vec<(u32, Body, Body)>) {
        let min_up = 80f32.to_radians().cos();
        let cast = self.desc.cast;
        let cast_radius = self.desc.cast_radius;
        for (i, (w, d)) in self.wheels.iter_mut().zip(&self.desc.wheels).enumerate() {
            let at = body.centre + body.rotation * Vec3::from(d.position);
            let direction = body.rotation * Vec3::from(d.suspension_direction);
            let steer = Quat::from_axis_angle(Vec3::from(d.steering_axis).normalize(), w.steer);
            let wheel_up = steer * Vec3::from(d.wheel_up);
            let wheel_forward = steer * Vec3::from(d.wheel_forward);
            let right = wheel_forward.cross(wheel_up).normalize();
            let wheel_forward = wheel_up.cross(right).normalize();
            let (right, wheel_forward) = (body.rotation * right, body.rotation * wheel_forward);

            let (probe, length, offset) = match cast {
                CAST_SPHERE => (Probe::Sphere { radius: cast_radius }, d.suspension_max + d.radius - cast_radius, cast_radius - d.radius),
                CAST_CYLINDER => (
                    Probe::Cylinder { radius: d.radius, half_width: 0.5 * d.width, rotation: Quat::from_rotation_arc(Vec3::X, right) },
                    d.suspension_max,
                    0.0,
                ),
                _ => (Probe::Ray, d.suspension_max + d.radius, -d.radius),
            };
            let every = self.check_ground_every;
            let found = if every != 0 && self.steps.wrapping_add(i as u32) % every == 0 {
                world.cast(self.body, probe, at, direction, length, up, min_up).map(|h| (h, (h.distance + offset).max(0.0)))
            } else {
                // Between checks, take the last surface to go on as a flat plane.
                w.contact.map(|c| {
                    let along = direction.dot(c.normal);
                    let (point, length) = if along < -1.0e-6 {
                        let point = at + (c.point - at).dot(c.normal) / along * direction;
                        (point, ((point - at).dot(direction) - d.radius).clamp(0.0, d.suspension_max))
                    } else {
                        (c.point, d.suspension_max)
                    };
                    (Hit { body: c.body, distance: length, point, normal: c.normal, friction: c.friction }, length)
                })
            };
            w.suspension_length = d.suspension_max;
            w.contact = None;
            w.ground = usize::MAX;
            let Some((hit, length)) = found else {
                continue;
            };
            w.suspension_length = length;

            let ground = world.body(hit.body);
            let velocity = ground.point_velocity(hit.point);
            if ground.inverse_mass > 0.0 {
                w.ground = match grounds.iter().position(|g| g.0 == hit.body) {
                    Some(i) => i,
                    None => {
                        grounds.push((hit.body, ground, ground));
                        grounds.len() - 1
                    }
                };
            }
            let mut longitudinal = hit.normal.cross(right);
            if longitudinal.dot(wheel_forward) < 0.0 {
                longitudinal = -longitudinal;
            }
            let longitudinal = longitudinal.normalize_or(hit.normal.any_orthonormal_vector());
            w.contact = Some(Contact {
                body: hit.body,
                point: hit.point,
                normal: hit.normal,
                longitudinal,
                lateral: longitudinal.cross(hit.normal).normalize(),
                ground_velocity: velocity,
                friction: hit.friction,
                plane: hit.normal.dot(at + w.suspension_length * direction),
            });
        }
    }

    fn build_rows(&mut self, body: &Body, grounds: &[(u32, Body, Body)], dt: f32) {
        for (w, d) in self.wheels.iter_mut().zip(&self.desc.wheels) {
            w.suspension = Row::default();
            w.stop = Row::default();
            let Some(c) = w.contact else { continue };
            let ground = if w.ground == usize::MAX { Body::FIXED } else { grounds[w.ground].1 };
            if d.suspension_max > d.suspension_min {
                let (mut stiffness, mut damping) = (d.spring, d.damper);
                if d.spring_mode == 0 {
                    // Frequency and damping ratio, against the mass this wheel appears to carry.
                    let middle = if d.use_force_point != 0 {
                        Vec3::from(d.force_point)
                    } else {
                        Vec3::from(d.position) + 0.5 * (d.suspension_min + d.suspension_max) * Vec3::from(d.suspension_direction)
                    };
                    let lever = middle.cross(Vec3::NEG_Y);
                    let local = Mat3::from_quat(body.rotation).transpose() * body.inverse_inertia * Mat3::from_quat(body.rotation);
                    let mass = 1.0 / (body.inverse_mass + lever.dot(local * lever));
                    let omega = std::f32::consts::TAU * d.spring;
                    stiffness = mass * omega * omega;
                    damping = 2.0 * mass * d.damper * omega;
                }
                let direction = body.rotation * Vec3::from(d.suspension_direction);
                let cos = direction.dot(-c.normal).max(0.1);
                let compression = w.suspension_length - d.suspension_max - d.preload;
                let mut row = Row::new(body, &ground, force_at(body, d, &c), c.normal);
                row.soften(dt, compression, stiffness / cos, damping / cos, w.anti_roll);
                w.suspension = row;
            }
            if w.suspension_length < d.suspension_min {
                w.stop = Row::new(body, &ground, force_at(body, d, &c), c.normal);
            }
            w.long = Row::new(body, &ground, force_at(body, d, &c), c.longitudinal);
            w.lat = Row::new(body, &ground, force_at(body, d, &c), c.lateral);
        }
    }

    fn drive_wheels(&mut self, body: &Body, dt: f32) {
        let old_rpm = self.rpm;
        let engine = self.desc.engine;

        for (i, (w, d)) in self.wheels.iter_mut().zip(&self.desc.wheels).enumerate() {
            w.angular_velocity *= (1.0 - d.angular_damping * dt).max(0.0);
            w.angle = (w.angle + w.angular_velocity * dt) % std::f32::consts::TAU;
            if let Some(c) = w.contact {
                let mut relative = body.point_velocity(c.point) - c.ground_velocity;
                relative -= c.normal.dot(relative) * c.normal;
                let along = relative.dot(c.longitudinal);
                let along_safe = sign(along) * along.abs().max(1.0e-3);
                w.longitudinal_slip = ((w.angular_velocity * d.radius - along) / along_safe).abs();
                let speed = relative.length();
                let slip_angle = if speed < 1.0e-3 { 0.0 } else { acos(along.abs() / speed) };
                w.lateral_slip = slip_angle;
                let (long, lat) = (d.longitudinal.value(w.longitudinal_slip), d.lateral.value(slip_angle.to_degrees()));
                (w.friction_long, w.friction_lat) = (self.combine_friction)(i, long, lat, c.body, c.friction);
            } else {
                (w.longitudinal_slip, w.lateral_slip, w.friction_long, w.friction_lat) = (0.0, 0.0, 0.0, 0.0);
            }
        }

        let mut throttle = self.input.forward.abs();
        if self.desc.transmission.automatic != 0 {
            throttle *= self.transmission.clutch;
        }
        self.rpm = (self.rpm * (1.0 - engine.angular_damping * dt).max(0.0)).clamp(engine.min_rpm, engine.max_rpm);
        let engine_torque = throttle * engine.max_torque * engine.torque.value(self.rpm / engine.max_rpm);

        // Which differentials turn, and how engine torque splits between them.
        let differentials = &self.desc.differentials[..self.desc.n_differentials as usize];
        let mut driven = [(0usize, 0.0f32, 0.0f32); 4]; // index, speed, share
        let mut n = 0;
        let (mut low, mut high) = (f32::MAX, 0.0f32);
        for (i, d) in differentials.iter().enumerate() {
            let (mut sum, mut count) = (0.0, 0);
            for index in [d.left, d.right] {
                if index >= 0 {
                    sum += self.wheels[index as usize].angular_velocity;
                    count += 1;
                }
            }
            if count > 0 {
                let speed = (sum * d.ratio / count as f32).abs();
                driven[n] = (i, speed, d.torque_ratio);
                n += 1;
                low = low.min(speed);
                high = high.max(speed);
            }
        }
        let driven = &mut driven[..n];
        let limit = self.desc.centre_limited_slip;
        if limit < f32::MAX && high > low {
            let mut factor = [0.0f32; 4];
            let mut sum = 0.0;
            for (f, d) in factor.iter_mut().zip(driven.iter()) {
                *f = (high - d.1) / (high - low);
                sum += *f;
            }
            let alpha = ((high.max(1.0e-3) / low.max(1.0e-3) - 1.0) / (limit - 1.0)).min(1.0);
            for (f, d) in factor.iter().zip(driven.iter_mut()) {
                d.2 = (1.0 - alpha) * d.2 + alpha * f / sum;
            }
        }

        let ratio = self.transmission.ratio(&self.desc.transmission);
        let mut drive = [(0usize, 0.0f32, 0.0f32); 8]; // wheel, clutch ratio, torque share
        let mut n_drive = 0;
        let mut add = |d: (usize, f32, f32)| {
            drive[n_drive] = d;
            n_drive += 1;
        };
        for &(i, _, share) in driven.iter() {
            let d = &differentials[i];
            let clutch_ratio = ratio * d.ratio;
            match (d.left, d.right) {
                (l, r) if l >= 0 && r >= 0 => {
                    let (left, right) = split(d, self.wheels[l as usize].angular_velocity, self.wheels[r as usize].angular_velocity);
                    add((l as usize, clutch_ratio, share * left));
                    add((r as usize, clutch_ratio, share * right));
                }
                (l, _) if l >= 0 => add((l as usize, clutch_ratio, share)),
                (_, r) if r >= 0 => add((r as usize, clutch_ratio, share)),
                _ => {}
            }
        }

        let drive = &drive[..n_drive];
        // Engine and driven wheels are coupled through the clutch: solve them together.
        let mut solved = false;
        if !drive.is_empty() {
            let size = drive.len() + 1;
            let last = size - 1;
            let (mut a, mut b) = ([0.0f32; 81], [0.0f32; 9]);
            let count = drive.len() as f32;
            let strength = if ratio != 0.0 { self.transmission.clutch * self.desc.transmission.clutch_strength } else { 0.0 };
            let engine_dt = dt / engine.inertia;
            let scale = if self.previous_dt > 0.0 { dt / self.previous_dt } else { 0.0 };
            let mut estimated = [0.0f32; 8];
            for (i, &(wheel, clutch_ratio, share)) in drive.iter().enumerate() {
                let (w, d) = (&self.wheels[wheel], &self.desc.wheels[wheel]);
                let s = strength * clutch_ratio;
                let k = dt * s * share / d.inertia;
                for (j, &(_, other_ratio, _)) in drive.iter().enumerate() {
                    a[i * size + j] = k * other_ratio / count;
                }
                a[i * size + i] += 1.0;
                a[i * size + last] = -k;
                let mut impulse = 0.0;
                let brake = self.input.brake * d.brake_torque + self.input.handbrake * d.handbrake_torque;
                if brake > 0.0 {
                    let direction = if w.angular_velocity != 0.0 { sign(w.angular_velocity) } else { sign(ratio) };
                    impulse = direction * dt * brake;
                }
                if w.contact.is_some() {
                    impulse += scale * w.longitudinal_impulse * d.radius;
                }
                estimated[i] = impulse;
                b[i] = w.angular_velocity - impulse / d.inertia;
                a[last * size + i] = -engine_dt * s / count;
            }
            a[last * size + last] = 1.0 + engine_dt * strength;
            b[last] = self.rpm / RPM_PER_RADIAN_PER_SECOND + engine_dt * engine_torque;
            if gauss(&mut a, &mut b, size) {
                for (i, &(wheel, _, _)) in drive.iter().enumerate() {
                    self.wheels[wheel].angular_velocity = b[i] + estimated[i] / self.desc.wheels[wheel].inertia;
                }
                self.rpm = (b[last] * RPM_PER_RADIAN_PER_SECOND).clamp(engine.min_rpm, engine.max_rpm);
                solved = true;
            }
        }
        if !solved {
            self.rpm = (self.rpm + RPM_PER_RADIAN_PER_SECOND * engine_torque * dt / engine.inertia).clamp(engine.min_rpm, engine.max_rpm);
        }

        let slipping = drive.iter().any(|&(w, _, share)| share > 0.0 && (self.wheels[w].contact.is_none() || self.wheels[w].longitudinal_slip > 0.1));
        let can_shift_up = !slipping && self.rpm >= old_rpm;
        self.transmission.update(&self.desc.transmission, dt, self.rpm, self.input.forward, can_shift_up);

        for (w, d) in self.wheels.iter_mut().zip(&self.desc.wheels) {
            w.brake_impulse = 0.0;
            let brake = self.input.brake * d.brake_torque + self.input.handbrake * d.handbrake_torque;
            if brake > 0.0 {
                let to_lock = w.angular_velocity.abs() * d.inertia / dt;
                if brake > to_lock {
                    w.angular_velocity = 0.0;
                    w.brake_impulse = (brake - to_lock) * dt / d.radius;
                } else {
                    w.angular_velocity -= sign(w.angular_velocity) * brake * dt / d.inertia;
                }
            }
        }
    }

    fn solve_tyres(&mut self, body: &mut Body, grounds: &mut [(u32, Body, Body)]) {
        let mut fixed = Body::FIXED;
        for (i, (w, d)) in self.wheels.iter_mut().zip(&self.desc.wheels).enumerate() {
            let Some(c) = w.contact else { continue };
            let ground = if w.ground == usize::MAX { &mut fixed } else { &mut grounds[w.ground].2 };
            let carried = w.suspension_impulse + w.stop_impulse;
            let (max, max_lateral) = match &self.tyre_hook {
                Some(hook) => hook(&TyreState {
                    wheel: i,
                    suspension_impulse: carried,
                    friction_long: w.friction_long,
                    friction_lat: w.friction_lat,
                    slip_ratio: w.longitudinal_slip,
                    slip_angle: w.lateral_slip,
                    dt: self.previous_dt,
                }),
                None => (w.friction_long * carried, w.friction_lat * carried),
            };
            w.max_lateral = max_lateral;
            let along = (body.point_velocity(c.point) - c.ground_velocity).dot(c.longitudinal);
            if w.brake_impulse != 0.0 {
                let brake = w.brake_impulse.min(max);
                let (low, high) = if along >= 0.0 { (-brake, 0.0) } else { (0.0, brake) };
                w.long.solve(body, ground, &mut w.longitudinal_impulse, low, high);
            } else {
                let wanted = (w.angular_velocity - along / d.radius) * d.inertia / d.radius;
                let previous = w.longitudinal_impulse;
                let target = (previous + wanted).clamp(-max, max);
                w.long.solve(body, ground, &mut w.longitudinal_impulse, target, target);
                w.angular_velocity -= (w.longitudinal_impulse - previous) * d.radius / d.inertia;
            }
        }
        for w in &mut self.wheels {
            if w.contact.is_none() {
                continue;
            }
            let ground = if w.ground == usize::MAX { &mut fixed } else { &mut grounds[w.ground].2 };
            w.lat.solve(body, ground, &mut w.lateral_impulse, -w.max_lateral, w.max_lateral);
        }
    }

    /// Both tracks turn together in the ratio the driver asks for.
    fn sync_tracks(&mut self) {
        let (left, right) = (self.input.left_ratio, self.input.right_ratio);
        let (il, ir) = (self.desc.tracks[0].inertia, self.desc.tracks[1].inertia);
        let [wl, wr] = self.track_velocity;
        let difference = left * wr - right * wl;
        if left * right > 0.0 {
            let impulse = difference / (left * ir + right * il);
            self.track_velocity = [wl + impulse * il, wr - impulse * ir];
        } else {
            let impulse = difference / (right * il - left * ir);
            self.track_velocity = [wl + impulse * il, wr + impulse * ir];
        }
    }

    fn drive_tracks(&mut self, dt: f32) {
        // Both ratios zero would divide zero by zero: read it as straight ahead.
        if self.input.left_ratio == 0.0 && self.input.right_ratio == 0.0 {
            (self.input.left_ratio, self.input.right_ratio) = (1.0, 1.0);
        }
        let engine = self.desc.engine;
        let tracks = self.desc.tracks;
        for (i, (w, d)) in self.wheels.iter_mut().zip(&self.desc.wheels).enumerate() {
            w.angular_velocity = self.track_velocity[w.track] * self.desc.wheels[tracks[w.track].driven_wheel as usize].radius / d.radius;
            w.angle = (w.angle + w.angular_velocity * dt) % std::f32::consts::TAU;
            w.brake_impulse = 0.0;
            (w.friction_long, w.friction_lat) = match w.contact {
                Some(c) => (self.combine_friction)(i, d.track_longitudinal, d.track_lateral, c.body, c.friction),
                None => (0.0, 0.0),
            };
        }

        let mut can_apply = false;
        let ratio = self.transmission.ratio(&self.desc.transmission);
        if self.transmission.gear != 0 && self.transmission.clutch > 1.0e-3 {
            let forward = ratio >= 0.0;
            let mut fastest = if forward { f32::MIN } else { f32::MAX };
            for (t, track) in tracks.iter().enumerate() {
                let speed = self.track_velocity[t] * track.ratio;
                fastest = if forward { fastest.max(speed) } else { fastest.min(speed) };
                can_apply |= track.wheels[..track.n_wheels as usize].iter().any(|&w| self.wheels[w as usize].contact.is_some());
            }
            self.rpm = (fastest * ratio * RPM_PER_RADIAN_PER_SECOND).clamp(engine.min_rpm, engine.max_rpm);
        } else {
            self.rpm = (self.rpm * (1.0 - engine.angular_damping * dt).max(0.0)).clamp(engine.min_rpm, engine.max_rpm);
            let throttle = if self.desc.transmission.automatic == 0 { self.input.forward.abs() } else { 0.0 };
            let torque = throttle * engine.max_torque * engine.torque.value(self.rpm / engine.max_rpm);
            self.rpm = (self.rpm + RPM_PER_RADIAN_PER_SECOND * torque * dt / engine.inertia).clamp(engine.min_rpm, engine.max_rpm);
        }
        let can_shift_up = self.input.left_ratio * self.input.right_ratio > 0.0 && can_apply;
        self.transmission.update(&self.desc.transmission, dt, self.rpm, self.input.forward, can_shift_up);

        let ratio = self.transmission.ratio(&self.desc.transmission);
        let torque = self.transmission.clutch * ratio * self.input.forward.abs() * engine.max_torque * engine.torque.value(self.rpm / engine.max_rpm);
        if torque != 0.0 {
            for (t, track) in tracks.iter().enumerate() {
                let steer = if t == 0 { self.input.left_ratio } else { self.input.right_ratio };
                let limit = self.rpm / (ratio * track.ratio * steer * RPM_PER_RADIAN_PER_SECOND) * 1.001;
                let w = &mut self.track_velocity[t];
                if *w * limit < 0.0 || w.abs() < limit.abs() {
                    *w += track.ratio * steer * torque * dt / track.inertia;
                }
            }
        }
        self.sync_tracks();

        for (t, track) in tracks.iter().enumerate() {
            let mut brake = self.input.brake * track.brake_torque;
            if brake <= 0.0 {
                continue;
            }
            let speed = self.track_velocity[t];
            let to_lock = speed.abs() * track.inertia / dt;
            if brake > to_lock {
                self.track_velocity[t] = 0.0;
                brake -= to_lock;
            } else {
                self.track_velocity[t] -= sign(speed) * brake * dt / track.inertia;
                brake = 0.0;
            }
            if brake > 0.0 {
                let members = &track.wheels[..track.n_wheels as usize];
                let radius: f32 = members.iter().filter(|&&w| self.wheels[w as usize].contact.is_some()).map(|&w| self.desc.wheels[w as usize].radius).sum();
                if radius > 0.0 {
                    for &w in members {
                        if self.wheels[w as usize].contact.is_some() {
                            self.wheels[w as usize].brake_impulse = brake / radius * dt;
                        }
                    }
                }
            }
        }
    }

    fn solve_tracks(&mut self, body: &mut Body, grounds: &mut [(u32, Body, Body)]) {
        let mut fixed = Body::FIXED;
        for i in 0..self.wheels.len() {
            let Some(c) = self.wheels[i].contact else { continue };
            let radius = self.desc.wheels[i].radius;
            let t = self.wheels[i].track;
            let inertia = self.desc.tracks[t].inertia;
            let track_velocity = self.track_velocity[t];
            let w = &mut self.wheels[i];
            let ground = if w.ground == usize::MAX { &mut fixed } else { &mut grounds[w.ground].2 };
            let max = w.friction_long * (w.suspension_impulse + w.stop_impulse);
            let along = (body.point_velocity(c.point) - c.ground_velocity).dot(c.longitudinal);
            if w.brake_impulse != 0.0 {
                let brake = w.brake_impulse.min(max);
                let (low, high) = if along >= 0.0 { (-brake, 0.0) } else { (0.0, brake) };
                w.long.solve(body, ground, &mut w.longitudinal_impulse, low, high);
            } else {
                let wanted = (track_velocity - along / radius) * inertia / radius;
                let previous = w.longitudinal_impulse;
                let target = (previous + wanted).clamp(-max, max);
                w.long.solve(body, ground, &mut w.longitudinal_impulse, target, target);
                self.track_velocity[t] -= (w.longitudinal_impulse - previous) * radius / inertia;
                self.sync_tracks();
            }
        }
        for w in &mut self.wheels {
            if w.contact.is_none() {
                continue;
            }
            let ground = if w.ground == usize::MAX { &mut fixed } else { &mut grounds[w.ground].2 };
            let max = w.friction_lat * (w.suspension_impulse + w.stop_impulse);
            w.lat.solve(body, ground, &mut w.lateral_impulse, -max, max);
        }
    }
}

fn force_at(body: &Body, d: &WheelDesc, c: &Contact) -> Vec3 {
    if d.use_force_point != 0 { body.centre + body.rotation * Vec3::from(d.force_point) } else { c.point }
}

/// How one differential divides its torque between its two wheels.
fn split(d: &DifferentialDesc, left: f32, right: f32) -> (f32, f32) {
    let (mut l, mut r) = (1.0 - d.split, d.split);
    if d.limited_slip < f32::MAX {
        let (wl, wr) = (left.abs().max(1.0e-3), right.abs().max(1.0e-3));
        let alpha = ((wl.max(wr) / wl.min(wr) - 1.0) / (d.limited_slip - 1.0)).min(1.0);
        if wl < wr {
            (l, r) = (l * (1.0 - alpha) + alpha, r * (1.0 - alpha));
        } else {
            (l, r) = (l * (1.0 - alpha), r * (1.0 - alpha) + alpha);
        }
    }
    (l, r)
}

fn gauss(a: &mut [f32], b: &mut [f32], n: usize) -> bool {
    for column in 0..n {
        let pivot = (column..n).max_by(|&i, &j| a[i * n + column].abs().total_cmp(&a[j * n + column].abs())).unwrap();
        if a[pivot * n + column] == 0.0 {
            return false;
        }
        for k in 0..n {
            a.swap(column * n + k, pivot * n + k);
        }
        b.swap(column, pivot);
        for row in column + 1..n {
            let f = a[row * n + column] / a[column * n + column];
            for k in column..n {
                a[row * n + k] -= f * a[column * n + k];
            }
            b[row] -= f * b[column];
        }
    }
    for row in (0..n).rev() {
        for k in row + 1..n {
            b[row] -= a[row * n + k] * b[k];
        }
        b[row] /= a[row * n + row];
    }
    true
}

fn sign(x: f32) -> f32 {
    if x < 0.0 { -1.0 } else { 1.0 }
}

fn acos(x: f32) -> f32 {
    x.clamp(-1.0, 1.0).acos()
}

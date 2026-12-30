//! Steers each vehicle at the next waypoint and holds it to the fastest speed from which the
//! corners still ahead, and the stop at the end, can be made. Cars and motorcycles steer by the
//! arc to the point (pure pursuit), tanks by slowing the inner track.
//!
//! The numbers in `Tune` were found by searching over random courses on flat ground.

use crate::Kind;
use glam::{Quat, Vec3};
use vehicle::desc::{Input, VehicleState};

/// A waypoint counts as passed inside this. `main.rs` allows 4 m.
const REACH: f32 = 3.9;

#[derive(Clone, Copy)]
struct Tune {
    /// Sideways acceleration planned for corners to come, and how much faster than that to take them.
    lateral: f32,
    corner: f32,
    /// Sideways acceleration allowed while turning towards the current waypoint.
    lateral_now: f32,
    /// The tightest radius assumed for a corner to come, and for the turn in hand.
    corner_radius: f32,
    near_radius: f32,
    /// Braking planned before corners, and before the last waypoint.
    braking: f32,
    stopping: f32,
    top: f32,
    /// Speed still carried on reaching the last waypoint.
    finish: f32,
    /// How far inside a corner to aim.
    cut: f32,
    /// Throttle and brake per m/s of speed error, and the least brake once braking.
    throttle: f32,
    brake: f32,
    brake_base: f32,
}

#[rustfmt::skip]
const CAR: Tune = Tune {
    lateral: 6.2, corner: 1.5, lateral_now: 8.7, corner_radius: 7.0, near_radius: 5.2,
    braking: 5.9, stopping: 5.0, top: 29.4, finish: 1.75, cut: 3.4,
    throttle: 0.47, brake: 0.7, brake_base: 0.18,
};

#[rustfmt::skip]
const MOTORCYCLE: Tune = Tune {
    lateral: 4.86, corner: 2.16, lateral_now: 10.0, corner_radius: 2.4, near_radius: 5.7,
    braking: 6.0, stopping: 4.76, top: 50.0, finish: 4.5, cut: 3.7,
    throttle: 1.27, brake: 1.08, brake_base: 0.44,
};

#[rustfmt::skip]
const TANK: Tune = Tune {
    lateral: 10.3, corner: 1.12, lateral_now: 19.6, corner_radius: 1.3, near_radius: 1.3,
    braking: 16.0, stopping: 17.5, top: 25.0, finish: 2.8, cut: 1.6,
    throttle: 0.43, brake: 0.31, brake_base: 0.3,
};

pub struct Autopilot {
    kind: Kind,
    points: Vec<Vec3>,
    next: usize,
    t: Tune,
    /// The nearest we have been to the current waypoint, and the steps since that improved.
    closest: f32,
    since_closer: u32,
    /// Going back to a last waypoint that was overshot.
    returning: bool,
}

impl Autopilot {
    /// `waypoints` are on flat ground (y is 0), to be visited in order.
    pub fn new(kind: Kind, waypoints: Vec<Vec3>) -> Self {
        let t = match kind {
            Kind::Car => CAR,
            Kind::Motorcycle => MOTORCYCLE,
            Kind::Tank => TANK,
        };
        Autopilot { kind, points: waypoints, next: 0, t, closest: f32::MAX, since_closer: 0, returning: false }
    }

    /// Called 60 times a second.
    pub fn drive(&mut self, state: &VehicleState) -> Input {
        let at = flat(Vec3::from(state.position));
        if self.next < self.points.len() && at.distance(flat(self.points[self.next])) < REACH {
            self.next += 1;
            (self.closest, self.since_closer) = (f32::MAX, 0);
        }

        // z is forward, so the vehicle's right is -x.
        let rotation = Quat::from_array(state.rotation).normalize();
        let forward = flat(rotation * Vec3::Z).normalize_or(Vec3::Z);
        let right = forward.cross(Vec3::Y);
        let velocity = Vec3::from(state.velocity);
        let speed = velocity.dot(forward);
        let sliding = velocity.dot(right);
        let turning = -state.angular_velocity[1]; // positive to the right

        if self.next >= self.points.len() {
            return self.finish(at, velocity.length(), right, forward);
        }

        let target = flat(self.points[self.next]);
        let distance = at.distance(target);
        if distance < self.closest - 0.5 {
            (self.closest, self.since_closer) = (distance, 0);
        }
        self.since_closer += 1;
        // Circling a waypoint: no nearer to it for a long while.
        let stuck = self.since_closer > 340;

        // Cutting the corner is dropped where it would put the point out of reach of the steering.
        let mut aim = self.aim(at, target) - at;
        if stuck || self.unreachable(aim, right, forward) {
            aim = target - at;
        }
        let bearing = aim.dot(right).atan2(aim.dot(forward));
        let mut limit = self.speed_limit(at, bearing, distance);
        if stuck {
            limit = limit.min(4.2);
        }

        match self.kind {
            Kind::Tank => self.tank(bearing, turning, speed, limit),
            _ => {
                let mut input = self.wheeled(aim, right, forward, turning, speed, limit);
                // A vehicle sliding sideways is let be until its tyres grip again. A motorcycle
                // also steers into the slide, or it can spin until it falls.
                let bike = self.kind == Kind::Motorcycle;
                let most = if bike { 1.0 + 0.08 * speed.abs() } else { 3.0 + 0.2 * speed.abs() };
                if sliding.abs() > most {
                    (input.forward, input.brake) = (0.0, 0.0);
                    if bike {
                        input.right = (sliding.atan2(speed.abs()) / 30f32.to_radians()).clamp(-1.0, 1.0);
                    }
                }
                input
            }
        }
    }

    /// Every waypoint is passed: stay put by the last one, creeping back first if it was overshot.
    fn finish(&mut self, at: Vec3, speed: f32, right: Vec3, forward: Vec3) -> Input {
        let Some(&last) = self.points.last() else { return Input::default() };
        let to = flat(last) - at;
        let distance = to.length();
        if speed < 0.4 && distance > 4.5 {
            self.returning = true;
        }
        if distance < 3.0 {
            self.returning = false;
        }
        if !self.returning {
            return Input { brake: 1.0, handbrake: 1.0, ..Default::default() };
        }
        // Back up if it is behind. The same steering sign brings either end towards it.
        let steer = (8.0 * to.dot(right) / (distance * distance)).clamp(-1.0, 1.0);
        let gear: f32 = if to.dot(forward) < 0.0 { -1.0 } else { 1.0 };
        let mut input = Input { forward: if speed < 3.0 { 0.4 * gear } else { 0.0 }, ..Default::default() };
        if self.kind == Kind::Tank {
            slow_inner_track(&mut input, steer, 0.1);
        } else {
            input.right = steer;
        }
        input
    }

    /// The point to steer for: the waypoint, moved towards the inside of the coming corner.
    fn aim(&self, at: Vec3, target: Vec3) -> Vec3 {
        let Some(&after) = self.points.get(self.next + 1) else { return target };
        let inwards = (flat(after) - target).normalize_or_zero() + (at - target).normalize_or_zero();
        target + inwards.normalize_or_zero() * self.t.cut * inwards.length().min(1.0)
    }

    /// The car's turning circle at full lock has a radius of 5.6 m. A point so far inside it
    /// that the arc never passes within reach cannot be got to by turning towards it.
    fn unreachable(&self, to: Vec3, right: Vec3, forward: Vec3) -> bool {
        self.kind == Kind::Car && (to.dot(right).abs() - 5.6).hypot(to.dot(forward)) < 1.7
    }

    /// The fastest speed from which everything still ahead can be driven.
    fn speed_limit(&self, at: Vec3, bearing: f32, distance: f32) -> f32 {
        let t = self.t;
        let mut limit = t.top;

        // Turning towards the current waypoint: the arc that reaches it must be holdable.
        let sine = if bearing.abs() > std::f32::consts::FRAC_PI_2 { 1.0 } else { bearing.abs().sin() };
        if sine > 0.02 {
            let radius = (distance / (2.0 * sine)).max(t.near_radius);
            limit = limit.min((t.lateral_now * radius).sqrt());
        }

        // Every corner still to come, and the stop at the end.
        let mut from = at;
        let mut along = 0.0;
        for i in self.next..self.points.len() {
            let point = flat(self.points[i]);
            along += from.distance(point);
            let (speed, braking) = match self.points.get(i + 1) {
                None => (t.finish, t.stopping),
                Some(&after) => {
                    // The radius of the widest arc that rounds the corner within reach of it.
                    let turn = (point - from).angle_between(flat(after) - point);
                    let half = (0.5 * turn).cos();
                    let radius = (REACH * half / (1.0 - half).max(1.0e-3)).max(t.corner_radius);
                    (t.corner * (t.lateral * radius).sqrt(), t.braking)
                }
            };
            let room = (along - REACH).max(0.0);
            limit = limit.min((speed * speed + 2.0 * braking * room).sqrt());
            from = point;
        }
        limit
    }

    fn wheeled(&self, aim: Vec3, right: Vec3, forward: Vec3, turning: f32, speed: f32, limit: f32) -> Input {
        let bike = self.kind == Kind::Motorcycle;
        let (wheelbase, max_steer) = if bike { (1.7, 30f32.to_radians()) } else { (2.86, 0.5236) };
        let (side, ahead) = (aim.dot(right), aim.dot(forward));

        // Pure pursuit: the curvature of the arc from here to the point.
        let mut curvature = 2.0 * side / (side * side + ahead * ahead).max(1.0);
        if ahead < 0.0 {
            curvature = if side < 0.0 { -1.0 } else { 1.0 };
        }
        // Drive straight on until there is room to turn.
        if self.unreachable(aim, right, forward) {
            curvature = 0.0;
        }
        let damping = if bike { 0.0074 } else { 0.027 };
        let angle = (wheelbase * curvature).atan() + damping * (curvature.clamp(-0.3, 0.3) * speed - turning);
        let mut input = Input { right: (angle / max_steer).clamp(-1.0, 1.0), ..Default::default() };

        // Full throttle or brake on full lock spins a motorcycle round, so ease both as it steers.
        let lock = input.right.abs();
        let (throttle_most, brake_most) = if bike { (1.0 - 0.18 * lock, 0.7 - 0.11 * lock) } else { (1.0 - 0.035 * lock, 1.0) };
        self.pedals(&mut input, speed, limit, throttle_most, brake_most);
        input
    }

    fn tank(&self, bearing: f32, turning: f32, speed: f32, limit: f32) -> Input {
        let steer = (0.95 * bearing - 0.29 * turning).clamp(-1.0, 1.0);
        let mut input = Input::default();
        slow_inner_track(&mut input, steer, 0.107);
        self.pedals(&mut input, speed, limit, 1.0, 1.0);
        input
    }

    /// Never negative throttle: at speed the automatic gearbox would go straight into reverse.
    fn pedals(&self, input: &mut Input, speed: f32, limit: f32, throttle_most: f32, brake_most: f32) {
        let error = limit - speed;
        if error > -0.5 {
            input.forward = (self.t.throttle * error + 0.2).clamp(0.0, throttle_most);
        } else {
            input.brake = (self.t.brake * -error + self.t.brake_base).min(brake_most);
        }
    }
}

/// Positive `steer` turns right. The inner track keeps at least `least` of the outer one's speed.
fn slow_inner_track(input: &mut Input, steer: f32, least: f32) {
    let inner = (1.0 - steer.abs()).max(least);
    if steer > 0.0 {
        input.right_ratio = inner;
    } else {
        input.left_ratio = inner;
    }
}

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

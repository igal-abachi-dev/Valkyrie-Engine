//! Write the autopilot here. See main.rs for how it is called.

use crate::Kind;
use glam::{Quat, Vec3};
use vehicle::desc::{Input, VehicleState};

fn env(name: &str, default: f32) -> f32 {
    std::env::var(name).ok().and_then(|s| s.parse().ok()).unwrap_or(default)
}

#[derive(Clone, Copy)]
struct Tune {
    lateral: f32,
    lateral_now: f32,
    corner: f32,
    braking: f32,
    stopping: f32,
    top: f32,
    finish: f32,
    cut: f32,
    turn_radius: f32,
    near_radius: f32,
}

pub struct Autopilot {
    kind: Kind,
    points: Vec<Vec3>,
    next: usize,
    t: Tune,
    closest: f32,
    since_closer: u32,
    returning: bool,
}

impl Autopilot {
    /// `waypoints` are on flat ground (y is 0), to be visited in order.
    pub fn new(kind: Kind, waypoints: Vec<Vec3>) -> Self {
        let d: [f32; 10] = match kind {
            Kind::Car => [5.25, 8.7, 2.0, 5.5, 5.5, 31.0, 2.5, 3.7, 4.6, 4.6],
            Kind::Motorcycle => [4.5, 10.0, 2.0, 5.5, 4.0, 28.0, 4.2, 3.7, 5.3, 5.3],
            Kind::Tank => [9.5, 28.0, 1.6, 16.0, 16.0, 25.0, 4.8, 2.9, 1.3, 1.3],
        };
        let t = Tune {
            lateral: env("LAT", d[0]),
            lateral_now: env("LAT2", d[1]),
            corner: env("CR", d[2]),
            braking: env("BRK", d[3]),
            stopping: env("FBRK", d[4]),
            top: env("TOP", d[5]),
            finish: env("FIN", d[6]),
            cut: env("CUT", d[7]),
            turn_radius: env("TR", d[8]),
            near_radius: env("NR", d[9]),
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

        let rotation = Quat::from_array(state.rotation).normalize();
        let forward = flat(rotation * Vec3::Z).normalize_or(Vec3::Z);
        let right = forward.cross(Vec3::Y);
        let velocity = Vec3::from(state.velocity);
        let speed = velocity.dot(forward);
        let sliding = velocity.dot(right);
        let turning = -state.angular_velocity[1]; // positive to the right

        if std::env::var("DEBUG").is_ok() {
            let up = rotation * Vec3::Y;
            eprintln!("{} {:.1},{:.1} v {speed:.1} side {sliding:.1} tilt {:.0}", self.next, at.x, at.z, up.y.clamp(-1.0, 1.0).acos().to_degrees());
        }

        if self.next >= self.points.len() {
            return self.finish(at, velocity.length(), right, forward);
        }

        let target = flat(self.points[self.next]);
        let distance = at.distance(target);
        // Cutting the corner is dropped where it would put the point out of reach of the steering.
        let mut aim = self.aim(at, target) - at;
        let stuck = self.since_closer > (env("STUCK", 5.0) * 60.0) as u32;
        if stuck || self.unreachable(aim, right, forward) {
            aim = target - at;
        }
        let bearing = aim.dot(right).atan2(aim.dot(forward));
        let mut limit = self.speed_limit(at, bearing, distance);

        // Circling a waypoint: no nearer to it for a long while, so slow down and tighten the turn.
        if distance < self.closest - 0.5 {
            (self.closest, self.since_closer) = (distance, 0);
        }
        self.since_closer += 1;
        if stuck {
            limit = limit.min(env("SLOW", 4.0));
        }

        match self.kind {
            Kind::Tank => self.tank(bearing, turning, speed, limit),
            _ => {
                let mut input = self.wheeled(aim, right, forward, turning, speed, limit);
                // A vehicle that is sliding sideways is let be until its tyres grip again.
                if sliding.abs() > env("SLIDE", 3.0) + 0.2 * speed.abs() {
                    (input.forward, input.brake) = (0.0, 0.0);
                }
                input
            }
        }
    }

    /// Every waypoint is passed: stay put near the last one, creeping back first if it was overshot.
    fn finish(&mut self, at: Vec3, speed: f32, right: Vec3, forward: Vec3) -> Input {
        let to = flat(*self.points.last().expect("at least one waypoint")) - at;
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
        // Back up if it is behind; either way the steering that moves us towards it has the same sign.
        let (side, ahead) = (to.dot(right), to.dot(forward));
        let steer = (8.0 * side / (distance * distance)).clamp(-1.0, 1.0);
        let gear: f32 = if ahead < 0.0 { -1.0 } else { 1.0 };
        let mut input = Input { forward: if speed < 3.0 { 0.4 * gear } else { 0.0 }, ..Default::default() };
        if self.kind == Kind::Tank {
            if steer > 0.0 {
                input.right_ratio = (1.0 - steer).max(0.1);
            } else {
                input.left_ratio = (1.0 + steer).max(0.1);
            }
        } else {
            input.right = steer;
        }
        input
    }

    /// A point inside a turning circle cannot be reached by turning towards it.
    fn unreachable(&self, to: Vec3, right: Vec3, forward: Vec3) -> bool {
        let radius = env("TC", if self.kind == Kind::Car { 5.6 } else { 3.0 });
        self.kind != Kind::Tank && (to.dot(right).abs() - radius).hypot(to.dot(forward)) < radius - env("IM", 2.0)
    }

    /// The point to steer for: the waypoint, moved towards the inside of the coming corner.
    fn aim(&self, at: Vec3, target: Vec3) -> Vec3 {
        let Some(&after) = self.points.get(self.next + 1) else { return target };
        let inwards = (flat(after) - target).normalize_or_zero() + (at - target).normalize_or_zero();
        target + inwards.normalize_or_zero() * self.t.cut * inwards.length().min(1.0)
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
                    let turn = (point - from).angle_between(flat(after) - point);
                    let half = (0.5 * turn).cos();
                    let radius = (REACH * half / (1.0 - half).max(1.0e-3)).max(t.turn_radius);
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
        let damping = env("DAMP", if bike { 0.012 } else { 0.027 });
        let angle = (wheelbase * curvature).atan() + damping * (curvature.clamp(-0.3, 0.3) * speed - turning);
        let mut input = Input { right: (angle / max_steer).clamp(-1.0, 1.0), ..Default::default() };

        let error = limit - speed;
        if error > -0.5 {
            // Full throttle on full lock spins the vehicle round.
            let most = 1.0 - env("TS", if bike { 0.4 } else { 0.0 }) * input.right.abs();
            input.forward = (env("TG", 0.6) * error + 0.2).clamp(0.0, most);
        } else {
            let most = if bike { 0.7 - env("BS", 0.3) * input.right.abs() } else { 1.0 };
            input.brake = (env("BG", if bike { 1.0 } else { 0.7 }) * -error + env("BB", if bike { 0.44 } else { 0.27 })).min(most);
        }
        input
    }

    fn tank(&self, bearing: f32, turning: f32, speed: f32, limit: f32) -> Input {
        // Negative steers left. The inner track is slowed, never stopped.
        let steer = (env("KP", 0.95) * bearing - env("KD", 0.27) * turning).clamp(-1.0, 1.0);
        let mut input = Input::default();
        let inner = (1.0 - steer.abs()).max(env("IN", 0.115));
        if steer > 0.0 {
            input.right_ratio = inner;
        } else {
            input.left_ratio = inner;
        }
        let error = limit - speed;
        if error > -0.5 {
            input.forward = (env("TG", 0.6) * error + 0.2).clamp(0.0, 1.0);
        } else {
            input.brake = (env("BG", 0.45) * -error + env("BB", 0.35)).min(1.0);
        }
        input
    }
}

const REACH: f32 = 3.9;

fn flat(v: Vec3) -> Vec3 {
    Vec3::new(v.x, 0.0, v.z)
}

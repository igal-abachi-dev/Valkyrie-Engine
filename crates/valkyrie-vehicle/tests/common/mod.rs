//! A rig for driving tests: one engine, a floor, and short words for what a driver does.

#![allow(dead_code)]

use std::sync::Arc;
use valkyrie_core::{Quat, Result, Vec3};
use valkyrie_ecs::{Entity, Schedule, World};
use valkyrie_engine::{Engine, Game, Settings};
use valkyrie_physics::{BoxShape, GravityArea, RigidBody, Surface, Velocity};
use valkyrie_scene::Transform;
use valkyrie_vehicle::{Design, VehicleInput, VehicleState, Wheel, WheelState, spawn};

pub const G: f32 = 9.81;
pub const DT: f32 = 1.0 / 60.0;

struct Drive;

impl Game for Drive {
    fn name(&self) -> &str {
        "vehicle-test"
    }
    fn register(&self, world: &mut World) -> Result<()> {
        valkyrie_physics::register(world)?;
        valkyrie_vehicle::register(world)
    }
    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
    }
}

/// Where a vehicle is and how it moves.
#[derive(Clone, Copy)]
pub struct State {
    pub position: Vec3,
    pub rotation: Quat,
    pub velocity: Vec3,
    pub angular: Vec3,
    pub gear: i32,
    pub wheels_on_ground: u32,
}

impl State {
    /// Speed along the vehicle's own forward axis.
    pub fn speed(&self) -> f32 {
        self.velocity.dot(self.rotation * Vec3::Z)
    }
    pub fn tilt(&self) -> f32 {
        (self.rotation * Vec3::Y).y.clamp(-1.0, 1.0).acos().to_degrees()
    }
    pub fn heading(&self) -> f32 {
        let forward = self.rotation * Vec3::Z;
        forward.x.atan2(forward.z)
    }
}

/// What the spike's driver gave: forward and right, brake, and the two track ratios.
pub fn pedals(forward: f32, right: f32, brake: f32) -> VehicleInput {
    VehicleInput { throttle: forward.abs(), reverse: forward < 0.0, steer: right, brake, ..VehicleInput::default() }
}

pub fn tracks(left: f32, right: f32, brake: f32) -> VehicleInput {
    VehicleInput { left_track: left, right_track: right, brake, ..VehicleInput::default() }
}

pub struct Rig {
    pub engine: Engine,
    pub cars: Vec<Entity>,
}

impl Rig {
    /// A floor tilted `slope` degrees, made by turning gravity.
    pub fn new(slope: f32, threads: usize) -> Self {
        let settings = Settings { threads, ..Settings::default() };
        let engine = Engine::start(settings, Arc::new(Drive)).expect("the world starts");
        let mut rig = Rig { engine, cars: Vec::new() };
        let a = slope.to_radians();
        let down = GravityArea { acceleration: [0.0, -G * a.cos(), -G * a.sin()], radius: 0.0 };
        rig.world().spawn((Transform::default(), down)).expect("gravity");
        rig.fixed([3000.0, 1.0, 3000.0], Vec3::new(0.0, -1.0, 0.0), Quat::IDENTITY, 1.0);
        rig
    }

    pub fn world(&mut self) -> &mut World {
        self.engine.world_mut()
    }

    pub fn fixed(&mut self, half: [f32; 3], at: Vec3, rotation: Quat, friction: f32) -> Entity {
        let surface = Surface { friction, restitution: 0.0 };
        self.world().spawn((place(at, rotation), BoxShape { half, ..BoxShape::default() }, surface)).expect("a box")
    }

    pub fn loose(&mut self, half: [f32; 3], at: Vec3, mass: f32, friction: f32) -> Entity {
        let entity = self.fixed(half, at, Quat::IDENTITY, friction);
        let body = RigidBody { mass, angular_damping: 0.0, ..RigidBody::default() };
        self.world().insert(entity, body).expect("a body");
        entity
    }

    pub fn car(&mut self, design: &Design, at: Vec3) -> usize {
        let car = spawn(self.world(), design, place(at, Quat::IDENTITY)).expect("a vehicle");
        self.cars.push(car);
        self.cars.len() - 1
    }

    pub fn input(&mut self, car: usize, input: VehicleInput) {
        let entity = self.cars[car];
        *self.world().get_mut::<VehicleInput>(entity).expect("a vehicle") = input;
    }

    pub fn step(&mut self) {
        self.engine.tick().expect("the tick runs");
    }

    pub fn drive(&mut self, seconds: f32, input: VehicleInput) {
        for _ in 0..(seconds / DT).round() as usize {
            self.input(0, input);
            self.step();
        }
    }

    pub fn motion(&self, entity: Entity) -> (Vec3, Vec3, Vec3, Quat) {
        let world = self.engine.world();
        let at = world.get::<Transform>(entity).expect("placed");
        let moving = world.get::<Velocity>(entity).copied().unwrap_or_default();
        let position = Vec3::from_array(at.position.map(|x| x as f32));
        (position, moving.linear.into(), moving.angular.into(), Quat::from_array(at.rotation).normalize())
    }

    pub fn state(&self, car: usize) -> State {
        let entity = self.cars[car];
        let (position, velocity, angular, rotation) = self.motion(entity);
        let kept = self.engine.world().get::<VehicleState>(entity).copied().unwrap_or_default();
        State { position, rotation, velocity, angular, gear: kept.gear, wheels_on_ground: kept.wheels_on_ground }
    }

    pub fn rpm(&self, car: usize) -> f32 {
        self.engine.world().get::<VehicleState>(self.cars[car]).expect("a vehicle").rpm
    }

    /// How fast a wheel spins, in rad/s, by its number.
    pub fn wheel_speed(&mut self, number: u32) -> f32 {
        let mut found = 0.0;
        let mut wheels = self.engine.world_mut().query::<(&Wheel, &WheelState)>().expect("the wheels");
        wheels.for_each_page(|(all, states)| {
            for (wheel, state) in all.iter().zip(states) {
                if wheel.number == number {
                    found = state.angular_velocity;
                }
            }
        });
        found
    }

    /// Full throttle until `target`; seconds taken, or the speed reached after 60 s.
    pub fn accelerate(&mut self, target: f32) -> std::result::Result<f32, f32> {
        for t in 1..=3600 {
            self.input(0, pedals(1.0, 0.0, 0.0));
            self.step();
            if self.state(0).speed() >= target {
                return Ok(t as f32 * DT);
            }
        }
        Err(self.state(0).speed())
    }

    /// Distance and time to stop.
    pub fn stop(&mut self) -> (f32, f32) {
        let from = self.state(0).position;
        let mut ticks = 0;
        while self.state(0).velocity.length() > 0.5 && ticks < 3600 {
            self.drive(DT, pedals(0.0, 0.0, 1.0));
            ticks += 1;
        }
        (self.state(0).position.distance(from), ticks as f32 * DT)
    }

    /// Holds a speed and a steering input; returns mean turn radius and lean or roll in degrees.
    pub fn circle(&mut self, target: f32, steer: f32, seconds: f32) -> (f32, f32) {
        let (mut v, mut yaw, mut roll, mut n) = (0.0, 0.0, 0.0, 0.0);
        let ticks = (seconds / DT) as usize;
        for t in 0..ticks {
            let error = target - self.state(0).speed();
            let brake = if error < -0.5 { 0.2 } else { 0.0 };
            self.drive(DT, pedals((error * 0.3).clamp(0.0, 0.8), steer, brake));
            if t + 180 >= ticks {
                let s = self.state(0);
                v += s.speed().abs();
                yaw += s.angular.y.abs();
                roll += s.tilt();
                n += 1.0;
            }
        }
        (if yaw > 1.0e-3 { v / yaw } else { f32::INFINITY }, roll / n)
    }
}

pub fn place(at: Vec3, rotation: Quat) -> Transform {
    Transform { position: at.to_array().map(f64::from), rotation: rotation.to_array(), ..Transform::default() }
}

/// A rig with one vehicle that has had two seconds to settle with the brakes on.
pub fn settled(slope: f32, design: &Design, height: f32) -> Rig {
    let mut rig = Rig::new(slope, 1);
    rig.car(design, Vec3::new(0.0, height, 0.0));
    rig.drive(2.0, pedals(0.0, 0.0, 1.0));
    rig
}

/// What a test measured beside what was recorded for it.
#[derive(Default)]
pub struct Table(Vec<(String, f32, f32, f32)>);

impl Table {
    /// Within 2 % of the recorded number, or within `slack` when that is more.
    pub fn row(&mut self, what: &str, got: f32, recorded: f32, slack: f32) {
        self.0.push((what.to_owned(), got, recorded, (recorded.abs() * 0.02).max(slack)));
    }

    pub fn check(self) {
        let mut off = 0;
        for (what, got, recorded, most) in &self.0 {
            let fine = (got - recorded).abs() <= *most;
            off += usize::from(!fine);
            println!("{} {what:58} {got:9.3}  recorded {recorded:9.3}", if fine { "  " } else { "!!" });
        }
        assert_eq!(off, 0, "{off} of {} rows differ from the recorded numbers", self.0.len());
    }
}

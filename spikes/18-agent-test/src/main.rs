//! Drives a vehicle round a course of waypoints using `autopilot.rs`, and reports how it did.

mod autopilot;

use glam::{Quat, Vec3};
use vehicle::desc::{Input, VehicleState};
use vehicle::presets::{car, motorcycle, tank};
use vehicle::worlds::{DT, Ours, Rig};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Car,
    Motorcycle,
    Tank,
}

const REACH: f32 = 4.0;
const LIMIT_SECONDS: f32 = 120.0;

fn flat(a: Vec3, b: Vec3) -> f32 {
    ((a.x - b.x).powi(2) + (a.z - b.z).powi(2)).sqrt()
}

fn run(kind: Kind, points: &[Vec3]) -> bool {
    let (desc, height) = match kind {
        Kind::Car => (car(), 0.68),
        Kind::Motorcycle => (motorcycle(), 0.85),
        Kind::Tank => (tank(), 0.9),
    };
    let mut world = Ours::new(Vec3::new(0.0, -9.81, 0.0), 1);
    world.add_box(Vec3::new(2000.0, 1.0, 2000.0), Vec3::new(0.0, -1.0, 0.0), Quat::IDENTITY, 0.0, 1.0);
    world.add_vehicle(&desc, Vec3::new(0.0, height, 0.0), Quat::IDENTITY);

    let mut pilot = autopilot::Autopilot::new(kind, points.to_vec());
    let (mut next, mut still, mut worst_tilt) = (0, 0.0f32, 0.0f32);
    let last = *points.last().expect("at least one waypoint");
    for step in 0..(LIMIT_SECONDS / DT) as u32 {
        let state: VehicleState = world.state(0);
        let input: Input = pilot.drive(&state);
        world.input(0, input);
        world.step();

        let state = world.state(0);
        let at = Vec3::from(state.position);
        let up = Quat::from_array(state.rotation).normalize() * Vec3::Y;
        worst_tilt = worst_tilt.max(up.y.clamp(-1.0, 1.0).acos().to_degrees());
        if next < points.len() && flat(at, points[next]) < REACH {
            next += 1;
        }
        let stopped = next == points.len() && flat(at, last) < 5.0 && Vec3::from(state.velocity).length() < 0.5;
        still = if stopped { still + DT } else { 0.0 };
        if still >= 1.0 || worst_tilt > 75.0 {
            let passed = still >= 1.0 && worst_tilt <= 75.0;
            report(kind, passed, next, points.len(), step as f32 * DT, worst_tilt, at);
            return passed;
        }
    }
    let at = Vec3::from(world.state(0).position);
    report(kind, false, next, points.len(), LIMIT_SECONDS, worst_tilt, at);
    false
}

fn report(kind: Kind, passed: bool, reached: usize, total: usize, seconds: f32, tilt: f32, at: Vec3) {
    println!(
        "{:<11?} {} waypoints {reached}/{total}  time {seconds:.1} s  worst tilt {tilt:.0} deg  ends at {:.1},{:.1}",
        kind,
        if passed { "PASS" } else { "FAIL" },
        at.x,
        at.z
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let point = |s: &String| {
        let (x, z) = s.split_once(',').expect("waypoints are written x,z");
        Vec3::new(x.parse().expect("x"), 0.0, z.parse().expect("z"))
    };
    let (kinds, points): (Vec<Kind>, Vec<Vec3>) = match args.first().map(String::as_str) {
        None => (
            vec![Kind::Car, Kind::Motorcycle, Kind::Tank],
            [(0.0, 40.0), (30.0, 60.0), (30.0, 10.0), (-20.0, -10.0)].map(|(x, z)| Vec3::new(x, 0.0, z)).to_vec(),
        ),
        Some(name) => {
            let kind = match name {
                "car" => Kind::Car,
                "motorcycle" => Kind::Motorcycle,
                "tank" => Kind::Tank,
                _ => panic!("car, motorcycle or tank"),
            };
            (vec![kind], args[1..].iter().map(point).collect())
        }
    };
    let passed = kinds.iter().filter(|&&k| run(k, &points)).count();
    println!("passed {passed} of {}", kinds.len());
}

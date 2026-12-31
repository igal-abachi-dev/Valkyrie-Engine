//! A car drives the same 10 and 100 km from the centre as at it, when the physics origin
//! follows it.

mod common;

use common::*;
use valkyrie_core::{StableId, Vec3};
use valkyrie_physics::PhysicsArea;
use valkyrie_scene::Transform;
use valkyrie_vehicle::Design;

/// Where the car ends up, from where it started, and how fast it goes: two seconds to settle,
/// six of throttle and a turn, three of braking.
fn drive(far: f64) -> ([f64; 3], f32) {
    let mut rig = Rig::new(0.0, 4);
    let at = |x: f64, y: f64, z: f64| Transform { position: [x, y, z], ..Transform::default() };
    let floor = valkyrie_physics::BoxShape { half: [500.0, 1.0, 500.0], ..Default::default() };
    let surface = valkyrie_physics::Surface { friction: 1.0, restitution: 0.0 };
    if far != 0.0 {
        rig.world().spawn((at(far, -1.0, far), floor, surface)).unwrap();
    }
    rig.car(&Design::car(), Vec3::ZERO);
    let car = rig.cars[0];
    rig.world().get_mut::<Transform>(car).unwrap().position = [far, 1.0, far];
    let follow: StableId = rig.world().id(car).unwrap();
    rig.world().spawn((at(far, 0.0, far), PhysicsArea { follow, ..PhysicsArea::default() })).unwrap();
    rig.drive(2.0, pedals(0.0, 0.0, 1.0));
    rig.drive(6.0, pedals(1.0, 0.2, 0.0));
    let speed = rig.state(0).velocity.length();
    rig.drive(3.0, pedals(0.0, 0.0, 1.0));
    let end = rig.engine.world().get::<Transform>(car).unwrap().position;
    ([end[0] - far, end[1], end[2] - far], speed)
}

#[test]
fn a_car_drives_the_same_far_from_the_centre() {
    let (home, speed) = drive(0.0);
    let travelled = home[0].hypot(home[2]);
    assert!(travelled > 20.0 && speed > 5.0, "{travelled} m at {speed} m/s");
    for far in [10_000.0, 100_000.0] {
        let (end, there) = drive(far);
        let apart = (end[0] - home[0]).hypot(end[2] - home[2]);
        assert!(apart < 0.02 * travelled, "at {far} m it ends {apart} m away from where it does at the centre");
        assert!((there - speed).abs() < 0.02 * speed, "at {far} m it does {there} m/s, not {speed}");
        assert!((end[1] - home[1]).abs() < 0.02, "at {far} m it rides at {}, not {}", end[1], home[1]);
    }
}

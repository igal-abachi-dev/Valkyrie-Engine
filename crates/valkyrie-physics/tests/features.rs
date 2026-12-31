//! Joints, gravity, layers, surfaces, shapes and moved bodies do what their fields say.

mod common;

use common::*;
use valkyrie_ecs::{Entity, Events, World};
use valkyrie_engine::Engine;
use valkyrie_physics::{
    CapsuleShape, CollisionLayers, DistanceJoint, GravityArea, HingeJoint, HullShape, Impulse, Joint, JointBroke,
    RigidBody, SliderJoint, Surface, Velocity,
};
use valkyrie_scene::Transform;

const G: f64 = 9.81;

/// Every body, in the order they were made: in a new world that is the order of their handles.
fn bodies(e: &Engine) -> Vec<Entity> {
    let mut all: Vec<Entity> =
        e.world().ids().map(|i| entity(e, i)).filter(|&i| e.world().get::<Transform>(i).is_some()).collect();
    all.sort_unstable();
    all
}

fn weightless() -> RigidBody {
    RigidBody { weightless: true, ..loose() }
}

/// How far around y something is turned, in radians.
fn turned(e: &Engine, it: Entity) -> f32 {
    let q = get::<Transform>(e, it).rotation;
    2.0 * q[1].atan2(q[3])
}

/// A door from x = 0 to 1, hinged to the world at its x = 0 edge.
fn door(w: &mut World, hinge: HingeJoint) -> valkyrie_core::Result<()> {
    let leaf = w.spawn((at([0.5, 1.0, 0.0]), cube([0.5, 1.0, 0.05]), weightless()))?;
    let joint = Joint {
        first: id(w, leaf),
        anchor_first: [-0.5, 0.0, 0.0],
        anchor_second: [0.0, 1.0, 0.0],
        axis: [0.0, 1.0, 0.0],
        ..Joint::default()
    };
    w.spawn((joint, hinge)).map(drop)
}

#[test]
fn a_hinge_motor_turns_the_first_body_the_way_its_speed_says_up_to_the_limit() {
    for speed in [1.0f32, -1.0] {
        let hinge = HingeJoint { lower: -1.0, upper: 1.0, motor_speed: speed, motor_torque: 1.0e5 };
        let mut e = engine(8, move |w| door(w, hinge));
        let leaf = bodies(&e)[0];
        e.step(30).unwrap();
        assert!((turned(&e, leaf) - 0.5 * speed).abs() < 0.05, "at {speed} rad/s it is at {}", turned(&e, leaf));
        e.step(90).unwrap();
        assert!((turned(&e, leaf) - speed).abs() < 0.03, "it should stop at 1 rad, is at {}", turned(&e, leaf));
    }
}

#[test]
fn a_hinge_limit_is_measured_as_the_motor_is() {
    // Only forward of rest: pushed either way, it never leaves 0 to 1.5 by more than a little.
    let hinge = HingeJoint { lower: 0.0, upper: 1.5, ..HingeJoint::default() };
    for spin in [-2.0f32, 2.0] {
        let mut e = engine(8, move |w| door(w, hinge));
        let leaf = bodies(&e)[0];
        let velocity = Velocity { angular: [0.0, spin, 0.0], linear: [0.0, 0.0, -0.5 * spin] };
        e.world_mut().insert(leaf, velocity).unwrap();
        let (mut least, mut most) = (0.0f32, 0.0f32);
        for _ in 0..90 {
            e.tick().unwrap();
            least = least.min(turned(&e, leaf));
            most = most.max(turned(&e, leaf));
        }
        assert!(least > -0.1 && most < 1.6, "pushed at {spin} rad/s it went from {least} to {most}");
        assert!(spin < 0.0 || most > 1.4, "pushed forward it only reached {most}");
    }
}

#[test]
fn a_slider_motor_moves_the_first_body_along_the_axis_up_to_the_limit() {
    let mut e = engine(8, |w| {
        let lift = w.spawn((at([0.0, 1.0, 0.0]), cube([0.5; 3]), loose()))?;
        let joint =
            Joint { first: id(w, lift), anchor_second: [0.0, 1.0, 0.0], axis: [0.0, 1.0, 0.0], ..Joint::default() };
        let slider = SliderJoint { lower: 0.0, upper: 2.0, motor_speed: 1.0, motor_force: 1.0e5 };
        w.spawn((joint, slider)).map(drop)
    });
    let lift = bodies(&e)[0];
    e.step(60).unwrap();
    assert!((position(&e, lift)[1] - 2.0).abs() < 0.05, "after 1 s at {}", position(&e, lift)[1]);
    e.step(120).unwrap();
    assert!((position(&e, lift)[1] - 3.0).abs() < 0.02, "at its limit it is at {}", position(&e, lift)[1]);
}

#[test]
fn a_rope_hangs_slack_and_then_holds() {
    let mut e = engine(8, |w| {
        let weight = w.spawn((at([0.0, 9.0, 0.0]), ball(0.2), loose()))?;
        let joint = Joint { first: id(w, weight), anchor_second: [0.0, 10.0, 0.0], ..Joint::default() };
        w.spawn((joint, DistanceJoint { min: 0.0, max: 3.0 })).map(drop)
    });
    let weight = bodies(&e)[0];
    e.step(10).unwrap();
    let fallen = 9.0 - position(&e, weight)[1];
    let free = 0.5 * G * (10.0f64 / 60.0).powi(2);
    assert!((fallen - free).abs() < 0.03, "slack, it falls freely: {fallen} m, not {free}");
    e.step(300).unwrap();
    assert!((position(&e, weight)[1] - 7.0).abs() < 0.05, "it hangs at {}", position(&e, weight)[1]);
}

#[test]
fn a_joint_breaks_under_more_than_it_bears_and_says_so_once() {
    for (bears, breaks) in [(500.0f32, true), (5000.0, false)] {
        // 100 kg pulls with 981 N.
        let mut e = engine(8, move |w| {
            let weight = w.spawn((at([0.0, 5.0, 0.0]), cube([0.5; 3]), RigidBody { mass: 100.0, ..loose() }))?;
            let joint =
                Joint { first: id(w, weight), anchor_second: [0.0, 5.0, 0.0], break_force: bears, ..Joint::default() };
            w.spawn((joint,)).map(drop)
        });
        let weight = bodies(&e)[0];
        let mut said = 0;
        for _ in 0..60 {
            e.tick().unwrap();
            said += e.world().resource::<Events<JointBroke>>().unwrap().read().len();
        }
        assert_eq!(said, usize::from(breaks), "a joint that bears {bears} N");
        assert_eq!(position(&e, weight)[1] < 4.0, breaks, "at {}", position(&e, weight)[1]);
        let mut broken = false;
        e.world_mut().query::<&Joint>().unwrap().for_each_page(|j| broken = j[0].broken);
        assert_eq!(broken, breaks);
    }
}

#[test]
fn joined_bodies_touch_unless_told_not_to() {
    for (no_contact, rests_at) in [(false, 1.5), (true, 0.5)] {
        let mut e = engine(8, move |w| {
            floor(w)?;
            let low = w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough()))?;
            let high = w.spawn((at([0.0, 2.5, 0.0]), cube([0.5; 3]), loose(), rough()))?;
            let joint = Joint { first: id(w, high), second: id(w, low), no_contact, ..Joint::default() };
            w.spawn((joint, DistanceJoint { min: 0.0, max: 10.0 })).map(drop)
        });
        let high = bodies(&e)[2];
        e.step(180).unwrap();
        assert!((position(&e, high)[1] - rests_at).abs() < 0.05, "it rests at {}", position(&e, high)[1]);
    }
}

#[test]
fn gravity_can_differ_from_place_to_place() {
    let mut e = engine(8, |w| {
        let up = GravityArea { acceleration: [0.0, G as f32, 0.0], radius: 5.0 };
        w.spawn((at([0.0, 0.0, 0.0]), up))?;
        w.spawn((at([0.0, 1.0, 0.0]), ball(0.2), loose()))?;
        w.spawn((at([20.0, 1.0, 0.0]), ball(0.2), loose())).map(drop)
    });
    let (inside, outside) = (bodies(&e)[1], bodies(&e)[2]);
    e.step(30).unwrap();
    let way = 0.5 * G * 0.25;
    assert!((position(&e, inside)[1] - (1.0 + way)).abs() < 0.05, "inside at {}", position(&e, inside)[1]);
    assert!((position(&e, outside)[1] - (1.0 - way)).abs() < 0.05, "outside at {}", position(&e, outside)[1]);
}

#[test]
fn a_layer_that_is_ignored_is_passed_through() {
    let mut e = engine(8, |w| {
        floor(w)?;
        let ghost = CollisionLayers { layer: 3, ignores: 1 };
        w.spawn((at([0.0, 2.0, 0.0]), ball(0.5), loose(), ghost))?;
        let other = CollisionLayers { layer: 3, ignores: 1 << 7 };
        w.spawn((at([3.0, 2.0, 0.0]), ball(0.5), loose(), other)).map(drop)
    });
    let (ghost, solid) = (bodies(&e)[1], bodies(&e)[2]);
    e.step(120).unwrap();
    assert!(position(&e, ghost)[1] < -3.0, "the ghost is at {}", position(&e, ghost)[1]);
    assert!((position(&e, solid)[1] - 0.5).abs() < 0.02, "the other one is at {}", position(&e, solid)[1]);
}

#[test]
fn friction_and_bounce_come_from_the_surface() {
    // A box at 10 m/s stops after v2 / (2 mu g).
    for (friction, expected) in [(0.5f32, 100.0 / G), (0.0, 30.0)] {
        let mut e = engine(8, move |w| {
            let surface = Surface { friction, restitution: 0.0 };
            w.spawn((at([0.0, -1.0, 0.0]), cube([500.0, 1.0, 500.0]), surface))?;
            let velocity = Velocity { linear: [10.0, 0.0, 0.0], ..Velocity::default() };
            w.spawn((at([0.0, 0.25, 0.0]), cube([1.0, 0.25, 1.0]), loose(), surface, velocity)).map(drop)
        });
        let slider = bodies(&e)[1];
        e.step(180).unwrap();
        let way = position(&e, slider)[0];
        assert!((way - expected).abs() < 0.03 * expected, "with friction {friction} it slid {way} m, not {expected}");
    }
    // Falling 2 m and coming back with 0.8 of the speed reaches 0.64 of the height.
    let mut e = engine(8, |w| {
        let springy = Surface { friction: 0.5, restitution: 0.8 };
        w.spawn((at([0.0, -1.0, 0.0]), cube([50.0, 1.0, 50.0]), springy))?;
        w.spawn((at([0.0, 2.5, 0.0]), ball(0.5), RigidBody { angular_damping: 0.0, ..loose() }, springy)).map(drop)
    });
    let it = bodies(&e)[1];
    let (mut bounced, mut highest) = (false, 0.0f64);
    for _ in 0..180 {
        e.tick().unwrap();
        let (height, rising) = (position(&e, it)[1] - 0.5, get::<Velocity>(&e, it).linear[1] > 0.0);
        bounced |= rising;
        if bounced && highest < height {
            highest = height;
        }
    }
    assert!((highest - 1.28).abs() < 0.1, "it came back to {highest} m of 2");
}

#[test]
fn hulls_and_capsules_rest_on_their_outline() {
    let mut e = engine(8, |w| {
        floor(w)?;
        // A pyramid with its point down, resting on nothing but the floor under its base.
        let corners = [[-0.5f32, 0.0, -0.5], [0.5, 0.0, -0.5], [0.5, 0.0, 0.5], [-0.5, 0.0, 0.5], [0.0, 0.8, 0.0]];
        let hull = HullShape { points: w.stores_mut().add_list(&corners) };
        w.spawn((at([0.0, 0.5, 0.0]), hull, loose(), rough()))?;
        let capsule = CapsuleShape { radius: 0.3, half_height: 0.5, ..CapsuleShape::default() };
        let still = RigidBody { angular_damping: 5.0, ..loose() };
        w.spawn((at([5.0, 1.0, 0.0]), capsule, still, rough())).map(drop)
    });
    let (hull, capsule) = (bodies(&e)[1], bodies(&e)[2]);
    e.step(180).unwrap();
    assert!(position(&e, hull)[1].abs() < 0.03, "the pyramid's base is at {}", position(&e, hull)[1]);
    assert!((position(&e, capsule)[1] - 0.8).abs() < 0.03, "the capsule is at {}", position(&e, capsule)[1]);
}

#[test]
fn a_body_moved_by_its_transform_pushes_others() {
    let mut e = engine(8, |w| {
        floor(w)?;
        let hand = RigidBody { kinematic: true, ..loose() };
        w.spawn((at([-2.0, 0.5, 0.0]), cube([0.5; 3]), hand))?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough())).map(drop)
    });
    let (hand, pushed) = (bodies(&e)[1], bodies(&e)[2]);
    for _ in 0..120 {
        e.world_mut().get_mut::<Transform>(hand).unwrap().position[0] += 2.0 / 60.0;
        e.tick().unwrap();
    }
    assert!((position(&e, hand)[0] - 2.0).abs() < 1e-6, "the hand is where it was put");
    assert!(position(&e, pushed)[0] > 2.9, "the box is at {}", position(&e, pushed)[0]);
}

#[test]
fn an_impulse_pushes_through_the_centre_and_an_angular_one_turns() {
    // Far from the scene's centre, where a push applied at the wrong point shows as spin.
    let push = |impulse: Impulse| {
        let mut e = engine(8, |w| {
            // The first shape made sets the scene's centre.
            w.spawn((at([0.0; 3]), cube([0.5; 3])))?;
            w.spawn((at([30.0, 5.0, -20.0]), cube([0.5; 3]), weightless())).map(drop)
        });
        let it = bodies(&e)[1];
        e.step(1).unwrap();
        e.world_mut().insert(it, impulse).unwrap();
        e.step(1).unwrap();
        get::<Velocity>(&e, it)
    };
    let mass = 1000.0f32; // a cube of side 1 m at the default density
    let straight = push(Impulse { linear: [mass, 0.0, 0.0], ..Impulse::default() });
    assert!((straight.linear[0] - 1.0).abs() < 0.01, "{straight:?}");
    assert!(straight.angular.iter().all(|w| w.abs() < 1e-4), "{straight:?}");
    let inertia = mass / 6.0;
    let turning = push(Impulse { angular: [0.0, inertia, 0.0], ..Impulse::default() });
    assert!((turning.angular[1] - 1.0).abs() < 0.02, "{turning:?}");
    assert!(turning.linear.iter().all(|v| v.abs() < 1e-4), "{turning:?}");
}

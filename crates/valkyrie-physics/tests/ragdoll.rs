//! Ragdolls: joints marked `Ragdoll` cannot come apart, and go through everything else the
//! engine does with bodies.

mod common;

use common::*;
use valkyrie_core::{Quat, Vec3};
use valkyrie_ecs::{Entity, World};
use valkyrie_engine::Engine;
use valkyrie_physics::{
    BallJoint, CapsuleShape, HingeJoint, Impulse, Joint, Ragdoll, RigidBody, SliderJoint, Velocity,
};
use valkyrie_scene::Transform;

/// The pieces of a person in the order they are made, and the joint that holds each to its parent.
const TORSO: usize = 0;
const HEAD: usize = 1;
const ARM: usize = 3;

struct Piece {
    name: &'static str,
    /// Where it starts, from the person's feet.
    centre: [f32; 3],
    /// Where its joint to the torso is, from the person's feet.
    joint: [f32; 3],
}

const PIECES: [Piece; 6] = [
    Piece { name: "torso", centre: [0.0, 1.125, 0.0], joint: [0.0; 3] },
    Piece { name: "head", centre: [0.0, 1.545, 0.0], joint: [0.0, 1.42, 0.0] },
    Piece { name: "leg", centre: [-0.1, 0.415, 0.0], joint: [-0.1, 0.83, 0.0] },
    Piece { name: "arm", centre: [-0.23, 1.08, 0.0], joint: [-0.2, 1.36, 0.0] },
    Piece { name: "leg", centre: [0.1, 0.415, 0.0], joint: [0.1, 0.83, 0.0] },
    Piece { name: "arm", centre: [0.23, 1.08, 0.0], joint: [0.2, 1.36, 0.0] },
];

#[derive(Clone, Copy)]
struct Person {
    ragdoll: bool,
    cone: f32,
    body: RigidBody,
}

fn a_ragdoll() -> Person {
    Person { ragdoll: true, cone: 0.0, body: loose() }
}

fn minus(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

/// Six bodies and five ball joints, standing with its feet at `feet`.
fn person(w: &mut World, feet: [f64; 3], it: Person) -> valkyrie_core::Result<()> {
    let mut made: Vec<Entity> = Vec::new();
    for piece in &PIECES {
        let place = at(std::array::from_fn(|i| feet[i] + f64::from(piece.centre[i])));
        let body = it.body;
        made.push(match piece.name {
            "torso" => w.spawn((place, cube([0.17, 0.29, 0.11]), body, rough()))?,
            "head" => w.spawn((place, ball(0.12), body, rough()))?,
            "leg" => w.spawn((place, CapsuleShape { radius: 0.08, half_height: 0.33, ..Default::default() }, body))?,
            _ => w.spawn((place, CapsuleShape { radius: 0.05, half_height: 0.26, ..Default::default() }, body))?,
        });
    }
    for (i, piece) in PIECES.iter().enumerate().skip(1) {
        let joint = Joint {
            first: id(w, made[i]),
            second: id(w, made[TORSO]),
            anchor_first: minus(piece.joint, piece.centre),
            anchor_second: minus(piece.joint, PIECES[TORSO].centre).map(f64::from),
            axis: if i == HEAD { [0.0, 1.0, 0.0] } else { [0.0, -1.0, 0.0] },
            ..Joint::default()
        };
        let marked = w.spawn((joint, BallJoint { cone: it.cone }))?;
        if it.ragdoll {
            w.insert(marked, Ragdoll)?;
        }
    }
    Ok(())
}

/// The bodies, in the order they were made: in a new world that is the order of their handles.
fn bodies(e: &Engine) -> Vec<Entity> {
    let mut all: Vec<Entity> =
        e.world().ids().map(|i| entity(e, i)).filter(|&i| e.world().get::<RigidBody>(i).is_some()).collect();
    all.sort_unstable();
    all
}

fn turn(e: &Engine, it: Entity) -> Quat {
    Quat::from_array(get::<Transform>(e, it).rotation)
}

fn place_on(e: &Engine, it: Entity, anchor: [f32; 3]) -> [f64; 3] {
    let offset = (turn(e, it) * Vec3::from(anchor)).to_array();
    let at = position(e, it);
    std::array::from_fn(|i| at[i] + f64::from(offset[i]))
}

/// How far apart the two sides of the worst joint are.
fn stretch(e: &Engine) -> f64 {
    let mut worst = 0.0f64;
    for i in e.world().ids() {
        let Some(joint) = e.world().get::<Joint>(entity(e, i)) else { continue };
        let a = place_on(e, entity(e, joint.first), joint.anchor_first);
        let b = place_on(e, entity(e, joint.second), joint.anchor_second.map(|x| x as f32));
        let apart: f64 = (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>().sqrt();
        worst = worst.max(apart);
    }
    worst
}

/// A heavy block thrown at the chest of a person standing on a floor.
fn run_over(ragdoll: bool) -> f64 {
    let mut e = engine(8, move |w| {
        floor(w)?;
        person(w, [0.0, 0.0, 0.0], Person { ragdoll, ..a_ragdoll() })?;
        let velocity = Velocity { linear: [0.0, 0.0, 16.7], ..Velocity::default() };
        let block = RigidBody { mass: 2000.0, ..loose() };
        w.spawn((at([0.0, 1.0, -3.0]), cube([0.6, 0.6, 0.6]), block, velocity)).map(drop)
    });
    let mut worst = 0.0f64;
    for _ in 0..60 {
        e.tick().unwrap();
        worst = worst.max(stretch(&e));
    }
    worst
}

#[test]
fn a_ragdoll_hit_hard_does_not_come_apart() {
    let (plain, ragdoll) = (run_over(false), run_over(true));
    assert!(plain > 0.02, "the hit must be hard enough to stretch plain joints: {plain} m");
    assert!(ragdoll < 0.005, "the ragdoll stretched {ragdoll} m");
}

#[test]
fn a_cone_holds_a_limb_near_its_axis() {
    let mut e = engine(8, |w| person(w, [0.0, 5.0, 0.0], Person { cone: 0.5, body: weightless(), ..a_ragdoll() }));
    let all = bodies(&e);
    let spin = Velocity { angular: [0.0, 0.0, 12.0], linear: [3.0, 0.0, 0.0] };
    e.world_mut().insert(all[ARM], spin).unwrap();
    let mut widest = 0.0f32;
    for _ in 0..120 {
        e.tick().unwrap();
        let down = |it| turn(&e, it) * Vec3::from([0.0, -1.0, 0.0]);
        widest = widest.max(down(all[TORSO]).dot(down(all[ARM])).clamp(-1.0, 1.0).acos());
    }
    assert!(widest > 0.4, "it never reached the cone: {widest} rad");
    assert!(widest < 0.65, "it went {widest} rad from the axis");
}

fn weightless() -> RigidBody {
    RigidBody { weightless: true, ..loose() }
}

#[test]
fn a_hinge_in_a_ragdoll_turns_and_stops_as_any_hinge_does() {
    for speed in [1.0f32, -1.0] {
        let mut e = engine(8, move |w| {
            let heavy = RigidBody { mass: 10_000.0, ..weightless() };
            let post = w.spawn((at([-1.0, 1.0, 0.0]), cube([0.2, 1.0, 0.2]), heavy))?;
            let leaf = w.spawn((at([0.5, 1.0, 0.0]), cube([0.5, 1.0, 0.05]), weightless()))?;
            let joint = Joint {
                first: id(w, leaf),
                second: id(w, post),
                anchor_first: [-0.5, 0.0, 0.0],
                anchor_second: [1.0, 0.0, 0.0],
                axis: [0.0, 1.0, 0.0],
                ..Joint::default()
            };
            let hinge = HingeJoint { lower: -1.0, upper: 1.0, motor_speed: speed, motor_torque: 1.0e5 };
            w.spawn((joint, hinge, Ragdoll)).map(drop)
        });
        let all = bodies(&e);
        let between = |e: &Engine| {
            let q = turn(e, all[0]).conjugate() * turn(e, all[1]);
            let q = q.to_array();
            2.0 * q[1].atan2(q[3])
        };
        e.step(30).unwrap();
        assert!((between(&e) - 0.5 * speed).abs() < 0.06, "at {speed} rad/s it is at {}", between(&e));
        e.step(90).unwrap();
        assert!((between(&e) - speed).abs() < 0.05, "it should stop at 1 rad, is at {}", between(&e));
    }
}

/// Six people falling over each other.
fn a_heap(w: &mut World) -> valkyrie_core::Result<()> {
    floor(w)?;
    for i in 0..6 {
        let feet = [f64::from(i % 2) * 0.3, 0.2 + f64::from(i) * 1.8, f64::from(i % 3) * 0.2];
        person(w, feet, Person { cone: 1.2, ..a_ragdoll() })?;
    }
    Ok(())
}

#[test]
fn a_heap_of_ragdolls_is_the_same_on_any_threads_and_after_the_cache_is_dropped() {
    let mut one = engine(1, a_heap);
    let mut eight = engine(8, a_heap);
    for tick in 0..150 {
        one.tick().unwrap();
        eight.tick().unwrap();
        assert_eq!(one.world().state_hash(), eight.world().state_hash(), "tick {tick}");
    }
    assert!(stretch(&eight) < 0.005, "{} m", stretch(&eight));
    assert!(eight.world_mut().drop_caches());
    let mut forks = [eight.fork().unwrap(), eight.fork().unwrap()];
    for tick in 0..200 {
        eight.tick().unwrap();
        for f in &mut forks {
            f.tick().unwrap();
            assert_eq!(f.world().state_hash(), eight.world().state_hash(), "tick {tick} after the checkpoint");
        }
    }
}

#[test]
fn a_ragdoll_built_again_goes_on_moving_as_it_did() {
    let start = || {
        let mut e = engine(8, |w| person(w, [0.0, 5.0, 0.0], Person { body: weightless(), ..a_ragdoll() }));
        let all = bodies(&e);
        let spin = |angular, linear| Velocity { angular, linear };
        e.world_mut().insert(all[TORSO], spin([1.0, 2.0, 0.5], [0.5, 0.2, -0.3])).unwrap();
        e.world_mut().insert(all[ARM], spin([4.0, -1.0, 2.0], [0.5, 0.2, -0.3])).unwrap();
        e.step(10).unwrap();
        e
    };
    let (mut kept, mut rebuilt) = (start(), start());
    assert!(rebuilt.world_mut().drop_caches());
    kept.step(10).unwrap();
    rebuilt.step(10).unwrap();
    for (&a, &b) in bodies(&kept).iter().zip(&bodies(&rebuilt)) {
        let (pa, pb) = (position(&kept, a), position(&rebuilt, b));
        let apart: f64 = (0..3).map(|k| (pa[k] - pb[k]).powi(2)).sum::<f64>().sqrt();
        assert!(apart < 0.01, "a piece ended {apart} m elsewhere");
        let (va, vb) = (get::<Velocity>(&kept, a), get::<Velocity>(&rebuilt, b));
        for k in 0..3 {
            assert!((va.linear[k] - vb.linear[k]).abs() < 0.1, "{:?} against {:?}", va.linear, vb.linear);
            assert!((va.angular[k] - vb.angular[k]).abs() < 0.2, "{:?} against {:?}", va.angular, vb.angular);
        }
    }
}

#[test]
fn a_push_on_one_piece_moves_the_whole_ragdoll() {
    let mut e = engine(8, |w| person(w, [0.0, 5.0, 0.0], Person { body: weightless(), ..a_ragdoll() }));
    e.step(1).unwrap();
    let all = bodies(&e);
    let before = position(&e, all[TORSO]);
    e.world_mut().insert(all[ARM], Impulse { linear: [60.0, 0.0, 0.0], ..Impulse::default() }).unwrap();
    e.step(60).unwrap();
    assert!(position(&e, all[TORSO])[0] > before[0] + 0.3, "{:?}", position(&e, all[TORSO]));
    assert!(stretch(&e) < 0.005);
}

#[test]
fn a_held_ragdoll_is_let_go_by_making_its_pieces_move() {
    let held = RigidBody { kinematic: true, ..loose() };
    let mut e = engine(8, move |w| {
        floor(w)?;
        person(w, [0.0, 0.0, 0.0], Person { body: held, ..a_ragdoll() })
    });
    e.step(30).unwrap();
    let all = bodies(&e);
    assert!((position(&e, all[HEAD])[1] - 1.545).abs() < 1e-6, "held, it stands");
    for &piece in &all {
        e.world_mut().insert(piece, loose()).unwrap();
    }
    // Standing dead upright it could balance, so give its head a push.
    e.world_mut().insert(all[HEAD], Impulse { linear: [0.0, 0.0, 15.0], ..Impulse::default() }).unwrap();
    e.step(120).unwrap();
    assert!(position(&e, all[HEAD])[1] < 0.6, "let go, it falls: {:?}", position(&e, all[HEAD]));
    assert!(stretch(&e) < 0.005);
}

#[test]
fn a_piece_that_goes_leaves_the_rest_together() {
    let mut e = engine(8, |w| {
        floor(w)?;
        person(w, [0.0, 0.0, 0.0], a_ragdoll())
    });
    e.step(10).unwrap();
    let all = bodies(&e);
    let head = id(e.world(), all[HEAD]);
    let joints: Vec<_> =
        (e.world().ids()).filter(|&i| e.world().get::<Joint>(entity(&e, i)).is_some_and(|j| j.first == head)).collect();
    for i in joints {
        let joint = entity(&e, i);
        assert!(e.world_mut().despawn(joint));
    }
    e.step(60).unwrap();
    assert!(stretch(&e) < 0.005);
}

/// Why the physics systems refuse a world.
fn refused(change: impl Fn(&mut World, [Entity; 3]) -> valkyrie_core::Result<()> + Send + Sync + 'static) -> String {
    let mut e = engine(8, move |w| {
        let [a, b, c] = [0.0, 1.0, 2.0].map(|x| w.spawn((at([x, 1.0, 0.0]), ball(0.3), loose())));
        change(w, [a?, b?, c?])
    });
    e.step(1).expect_err("it is refused").code().to_string()
}

fn link(w: &mut World, first: Entity, second: Entity) -> valkyrie_core::Result<Entity> {
    let joint = Joint { first: id(w, first), second: id(w, second), ..Joint::default() };
    w.spawn((joint, Ragdoll))
}

#[test]
fn what_a_ragdoll_cannot_be_is_said() {
    let two_parents = refused(|w, [a, b, c]| {
        link(w, a, b)?;
        link(w, a, c).map(drop)
    });
    assert_eq!(two_parents, "physics.bad_ragdoll");
    let ring = refused(|w, [a, b, c]| {
        link(w, a, b)?;
        link(w, b, c)?;
        link(w, c, a).map(drop)
    });
    assert_eq!(ring, "physics.bad_ragdoll");
    let slides = refused(|w, [a, b, _]| {
        let joint = link(w, a, b)?;
        w.insert(joint, SliderJoint::default()).map(drop)
    });
    assert_eq!(slides, "physics.bad_ragdoll");
    let breaks = refused(|w, [a, b, _]| {
        let joint = Joint { first: id(w, a), second: id(w, b), break_force: 10.0, ..Joint::default() };
        w.spawn((joint, Ragdoll)).map(drop)
    });
    assert_eq!(breaks, "physics.bad_ragdoll");
    let pinned = refused(|w, [a, _, _]| {
        let joint = Joint { first: id(w, a), ..Joint::default() };
        w.spawn((joint, Ragdoll)).map(drop)
    });
    assert_eq!(pinned, "physics.bad_ragdoll");
    let half_held = refused(|w, [a, b, _]| {
        w.insert(a, RigidBody { kinematic: true, ..loose() })?;
        link(w, a, b).map(drop)
    });
    assert_eq!(half_held, "physics.bad_ragdoll");
}

#[test]
fn a_ragdoll_whose_root_has_no_shape_to_speak_of_is_refused_not_fatal() {
    let mut e = engine(1, |w| {
        floor(w)?;
        let flat = valkyrie_physics::HullShape { points: w.stores_mut().add_list(&[[0.0f32; 3]; 3]) };
        let root = w.spawn((at([0.0, 3.0, 0.0]), flat, loose()))?;
        let limb = w.spawn((at([0.0, 4.0, 0.0]), cube([0.2; 3]), loose()))?;
        let (root, limb) = (id(w, root), id(w, limb));
        w.spawn((Joint { first: limb, second: root, ..Joint::default() }, Ragdoll {})).map(drop)
    });
    assert_eq!(e.tick().unwrap_err().code(), "physics.bad_shape");
    // A tool that asks about the same World builds it again, and is told the same.
    let ray = valkyrie_physics::Ray::default();
    assert_eq!(valkyrie_physics::raycasts(e.world(), &[ray]).unwrap_err().code(), "physics.bad_shape");
}

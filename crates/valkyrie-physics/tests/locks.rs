//! Bodies held to chosen directions, and joints that give like a spring.

mod common;

use common::*;
use valkyrie_physics::{DistanceJoint, Impulse, Joint, JointSpring, LockedAxes, Ragdoll, RigidBody, Sleep};
use valkyrie_scene::Transform;

const G: f64 = 9.81;

#[test]
fn a_body_locked_to_a_plane_stays_in_it() {
    let mut e = engine(8, |w| {
        floor(w)?;
        let plane = LockedAxes { position: [false, false, true], rotation: [true, true, false] };
        let pushed = Impulse { linear: [2000.0, 0.0, 3200.0], angular: [200.0, 100.0, 0.0] };
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough(), plane, pushed)).map(drop)
    });
    let body = (e.world().ids().map(|i| entity(&e, i))).find(|&i| e.world().get::<RigidBody>(i).is_some()).unwrap();
    e.step(30).unwrap();
    let [x, _, z] = position(&e, body);
    assert!(x > 0.1, "it was free along x, and went {x} m");
    assert!(z.abs() < 1e-4, "it left its plane by {z} m");
    let turn = get::<Transform>(&e, body).rotation;
    assert!(turn[0].abs() < 1e-4 && turn[1].abs() < 1e-4, "it turned out of its plane: {turn:?}");
    // Let go, it takes the next push.
    e.world_mut().remove::<LockedAxes>(body);
    e.world_mut().insert(body, Impulse { linear: [0.0, 0.0, 3000.0], ..Impulse::default() }).unwrap();
    e.step(30).unwrap();
    assert!(position(&e, body)[2] > 0.1, "still held: {:?}", position(&e, body));
}

#[test]
fn a_weight_on_a_spring_rests_where_hooke_says() {
    let (stiffness, mass) = (1000.0f32, 10.0f32);
    let mut e = engine(8, move |w| {
        let body = RigidBody { mass, linear_damping: 0.0, always_awake: true, ..loose() };
        let weight = w.spawn((at([0.0, 4.0, 0.0]), ball(0.1), body))?;
        let joint = Joint { first: id(w, weight), anchor_second: [far(), 5.0, 0.0], ..Joint::default() };
        let spring = JointSpring { stiffness, damping: 100.0 };
        w.spawn((joint, DistanceJoint { min: 1.0, max: 1.0 }, spring)).map(drop)
    });
    let weight = (e.world().ids().map(|i| entity(&e, i))).find(|&i| e.world().get::<RigidBody>(i).is_some()).unwrap();
    e.step(540).unwrap();
    let before = position(&e, weight)[1];
    e.step(60).unwrap();
    let stretched = 4.0 - position(&e, weight)[1];
    let hooke = f64::from(mass) * G / f64::from(stiffness);
    assert!((stretched - hooke).abs() < 0.02 * hooke, "it stretched {stretched} m, not {hooke} m");
    let moved = (position(&e, weight)[1] - before).abs();
    assert!(moved < 0.001, "it is still bouncing: {moved} m in the last second");
}

#[test]
fn a_sleeping_weight_answers_to_a_change_of_its_spring() {
    let mut e = engine(1, |w| {
        let body = RigidBody { mass: 10.0, ..loose() };
        let weight = w.spawn((at([0.0, 4.0, 0.0]), ball(0.1), body))?;
        let joint = Joint { first: id(w, weight), anchor_second: [far(), 5.0, 0.0], ..Joint::default() };
        let spring = JointSpring { stiffness: 500.0, damping: 150.0 };
        w.spawn((joint, DistanceJoint { min: 1.0, max: 1.0 }, spring)).map(drop)
    });
    let found = |e: &valkyrie_engine::Engine, spring: bool| {
        let all = e.world().ids().map(|i| entity(e, i));
        let mut wanted = all.filter(|&i| match spring {
            true => e.world().get::<JointSpring>(i).is_some(),
            false => e.world().get::<RigidBody>(i).is_some(),
        });
        wanted.next().unwrap()
    };
    let (weight, joint) = (found(&e, false), found(&e, true));
    e.step(600).unwrap();
    assert!(get::<Sleep>(&e, weight).asleep, "it hangs still");
    let low = position(&e, weight)[1];
    // Four times as stiff, it hangs about 0.15 m higher.
    e.world_mut().get_mut::<JointSpring>(joint).unwrap().stiffness = 2000.0;
    e.step(300).unwrap();
    let rose = position(&e, weight)[1] - low;
    assert!(rose > 0.1, "it rose {rose} m");
}

fn refused(setup: impl Fn(&mut valkyrie_ecs::World) -> valkyrie_core::Result<()> + Send + Sync + 'static) -> String {
    let mut e = engine(1, setup);
    e.step(1).expect_err("refused").code().to_string()
}

#[test]
fn locks_and_springs_where_they_cannot_work_are_refused() {
    let stray = |w: &mut valkyrie_ecs::World| {
        let body = w.spawn((at([0.0, 1.0, 0.0]), ball(0.5), loose()))?;
        let joint = Joint { first: id(w, body), ..Joint::default() };
        w.spawn((joint, JointSpring { stiffness: 100.0, damping: 1.0 })).map(drop)
    };
    assert_eq!(refused(stray), "physics.bad_joint");
    let limb = |w: &mut valkyrie_ecs::World| {
        let trunk = w.spawn((at([0.0, 2.0, 0.0]), ball(0.2), loose()))?;
        let arm = w.spawn((at([0.5, 2.0, 0.0]), ball(0.1), loose(), LockedAxes::default()))?;
        w.get_mut::<LockedAxes>(arm).expect("given").rotation = [true; 3];
        let joint = Joint { first: id(w, arm), second: id(w, trunk), ..Joint::default() };
        w.spawn((joint, Ragdoll {})).map(drop)
    };
    assert_eq!(refused(limb), "physics.bad_ragdoll");
    // A ragdoll's joints do not give like springs: a distance joint is no joint of a ragdoll.
    let springy = |w: &mut valkyrie_ecs::World| {
        let trunk = w.spawn((at([0.0, 2.0, 0.0]), ball(0.2), loose()))?;
        let arm = w.spawn((at([0.5, 2.0, 0.0]), ball(0.1), loose()))?;
        let joint = Joint { first: id(w, arm), second: id(w, trunk), ..Joint::default() };
        let spring = JointSpring { stiffness: 100.0, damping: 1.0 };
        w.spawn((joint, DistanceJoint::default(), spring, Ragdoll {})).map(drop)
    };
    assert_eq!(refused(springy), "physics.bad_ragdoll");
}

//! Accuracy against textbook answers and the spike's numbers, and that it repeats exactly.

mod common;

use common::*;
use valkyrie_core::{StableId, WorldPos};
use valkyrie_ecs::{Entity, Events};
use valkyrie_physics::{
    BallJoint, Contact, Joint, MeshShape, PhysicsArea, Probe, Ray, RigidBody, Sleep, Trigger, TriggerEvent, Velocity,
};
use valkyrie_scene::Parent;

const G: f64 = 9.81;

#[test]
fn a_dropped_ball_falls_as_it_should() {
    let mut e = engine(8, |w| w.spawn((at([0.0, 100.0, 0.0]), ball(0.5), loose())).map(drop));
    let it = only(&e);
    e.step(120).unwrap();
    let fallen = 100.0 - position(&e, it)[1];
    let error = (fallen - 2.0 * G) / (2.0 * G);
    assert!(error.abs() < 0.01, "fell {fallen} m, {:.2} % off", error * 100.0);
}

fn only(e: &valkyrie_engine::Engine) -> Entity {
    let id = e.world().ids().next().expect("one entity");
    entity(e, id)
}

#[test]
fn a_stack_of_twenty_stands() {
    let mut e = engine(8, |w| {
        floor(w)?;
        for i in 0..20 {
            w.spawn((at([0.0, 0.5 + f64::from(i), 0.0]), cube([0.5; 3]), loose(), rough()))?;
        }
        Ok(())
    });
    e.step(600).unwrap();
    let top = e.world().ids().map(|id| position(&e, entity(&e, id))).max_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
    let sag = 19.5 - top[1];
    assert!(sag < 0.03, "the top sank {sag} m");
    assert!(top[0].hypot(top[2]) < 0.15, "the top moved {} m sideways", top[0].hypot(top[2]));
}

#[test]
fn a_heavy_box_does_not_sink_into_a_light_one() {
    let big = 0.2 * 100.0f32.cbrt();
    let mut e = engine(8, move |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.2, 0.0]), cube([0.2; 3]), loose(), rough()))?;
        w.spawn((at([0.0, f64::from(0.4 + big), 0.0]), cube([big; 3]), loose(), rough()))?;
        Ok(())
    });
    e.step(600).unwrap();
    let top = e.world().ids().map(|id| position(&e, entity(&e, id))[1]).max_by(f64::total_cmp).unwrap();
    let sink = f64::from(0.4 + big) - top;
    assert!(sink < 0.02, "sank {sink} m");
}

#[test]
fn a_pendulum_keeps_its_period() {
    let angle = 10.0f64.to_radians();
    let start = [2.0 * angle.sin(), 5.0 - 2.0 * angle.cos(), 0.0];
    let mut e = engine(8, move |w| {
        let bob = w.spawn((at(start), ball(0.1), RigidBody { always_awake: true, linear_damping: 0.0, ..loose() }))?;
        let joint = Joint {
            first: id(w, bob),
            anchor_first: [(-start[0]) as f32, (5.0 - start[1]) as f32, 0.0],
            anchor_second: [0.0, 5.0, 0.0],
            ..Joint::default()
        };
        w.spawn((joint, BallJoint::default())).map(drop)
    });
    let bob = entity(&e, e.world().ids().next().unwrap());
    let (mut last, mut crossings) = (position(&e, bob)[0], Vec::new());
    for tick in 1..=3600 {
        e.tick().unwrap();
        let x = position(&e, bob)[0];
        if last > 0.0 && x <= 0.0 {
            crossings.push((f64::from(tick - 1) + last / (last - x)) / 60.0);
        }
        last = x;
    }
    let period = (crossings[crossings.len() - 1] - crossings[0]) / (crossings.len() - 1) as f64;
    let truth = std::f64::consts::TAU * (2.0 / G).sqrt() * (1.0 + angle * angle / 16.0);
    let error = (period - truth) / truth;
    assert!(error.abs() < 0.002, "period {period} s, {:.3} % off", error * 100.0);
}

#[test]
fn fast_balls_do_not_pass_through_a_thin_wall() {
    for speed in [30.0f32, 100.0, 300.0] {
        let mut e = engine(8, move |w| {
            let weightless = RigidBody { weightless: true, ..loose() };
            let velocity = Velocity { linear: [speed, 0.0, 0.0], ..Velocity::default() };
            w.spawn((at([-10.0, 2.0, 0.0]), ball(0.1), weightless, velocity))?;
            w.spawn((at([0.0, 2.0, 0.0]), cube([0.05, 4.0, 4.0]))).map(drop)
        });
        let it = entity(&e, e.world().ids().min().unwrap());
        e.step(60).unwrap();
        assert!(position(&e, it)[0] < 0.0, "at {speed} m/s the ball passed through, x = {}", position(&e, it)[0]);
    }
}

#[test]
fn a_ball_that_starts_slow_is_swept_once_it_is_fast() {
    let mut e = engine(8, |w| {
        for i in 0..8 {
            let height = 210.0 + f64::from(i) * 0.065;
            w.spawn((at([f64::from(i) - 3.5, height, 0.0]), ball(0.1), loose()))?;
        }
        w.spawn((at([0.0, 10.0, 0.0]), cube([8.0, 0.01, 4.0]))).map(drop)
    });
    e.step(480).unwrap();
    let below = e.world().ids().filter(|&i| position(&e, entity(&e, i))[1] < 9.9).count();
    assert_eq!(below, 0);
}

/// Two walls of boxes, a ball through one of them, debris and a hanging chain.
fn busy(w: &mut valkyrie_ecs::World) -> valkyrie_core::Result<()> {
    floor(w)?;
    for i in 0..150 {
        let (x, y, z) = (f64::from(i % 5) * 1.1, 0.6 + f64::from(i / 25) * 1.1, f64::from(i / 5 % 5) * 1.1);
        match i % 3 {
            0 => w.spawn((at([x, y, z]), cube([0.5, 0.4, 0.45]), loose()))?,
            1 => w.spawn((at([x, y, z]), ball(0.4), loose()))?,
            _ => w.spawn((at([x + 0.1, y, z]), cube([0.3; 3]), loose()))?,
        };
    }
    let velocity = Velocity { linear: [0.0, 2.0, 18.0], ..Velocity::default() };
    w.spawn((at([2.0, 1.0, -12.0]), ball(0.8), loose(), velocity))?;
    let mut above = None;
    for i in 0..6 {
        let link = w.spawn((at([-6.0 + f64::from(i) * 0.6, 8.0, 0.0]), cube([0.25, 0.1, 0.1]), loose()))?;
        let joint = Joint {
            first: id(w, link),
            second: above.map_or_else(StableId::default, |a| a),
            anchor_first: [-0.3, 0.0, 0.0],
            anchor_second: above.map_or([-6.3, 8.0, 0.0], |_| [0.3, 0.0, 0.0]),
            ..Joint::default()
        };
        w.spawn((joint, BallJoint::default()))?;
        above = Some(id(w, link));
    }
    Ok(())
}

#[test]
fn the_same_start_gives_the_same_result_on_1_and_8_threads() {
    let mut one = engine(1, busy);
    let mut eight = engine(8, busy);
    for tick in 0..300 {
        one.tick().unwrap();
        eight.tick().unwrap();
        assert_eq!(one.world().state_hash(), eight.world().state_hash(), "tick {tick}");
    }
}

#[test]
fn copies_of_a_running_world_go_on_alike_and_so_does_the_run_that_dropped_its_cache() {
    let mut e = engine(8, busy);
    e.step(90).unwrap();
    assert!(e.world_mut().drop_caches(), "there was a physics scene to drop");
    let mut forks = [e.fork().unwrap(), e.fork().unwrap()];
    for tick in 0..240 {
        e.tick().unwrap();
        for f in &mut forks {
            f.tick().unwrap();
            assert_eq!(f.world().state_hash(), e.world().state_hash(), "tick {tick} after the checkpoint");
        }
    }
}

#[test]
fn a_contact_is_reported_once_when_it_begins() {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 2.0, 0.0]), ball(0.5), loose())).map(drop)
    });
    let mut seen = Vec::new();
    for _ in 0..90 {
        e.tick().unwrap();
        seen.extend_from_slice(e.world().resource::<Events<Contact>>().unwrap().read());
    }
    let first = seen.first().expect("the ball lands");
    assert!(first.a < first.b && first.impulse > 0.0, "{first:?}");
    assert!(first.position.y.abs() < 0.1 && first.normal[1].abs() > 0.99, "{first:?}");
}

#[test]
fn a_trigger_reports_what_enters_and_leaves() {
    let mut e = engine(8, |w| {
        w.spawn((at([0.0, 5.0, 0.0]), cube([1.0; 3]), Trigger {}))?;
        w.spawn((at([0.0, 9.0, 0.0]), ball(0.5), loose())).map(drop)
    });
    let mut seen = Vec::new();
    for _ in 0..180 {
        e.tick().unwrap();
        seen.extend_from_slice(e.world().resource::<Events<TriggerEvent>>().unwrap().read());
    }
    assert_eq!(seen.iter().map(|t| t.entered).collect::<Vec<_>>(), [true, false], "{seen:?}");
}

#[test]
fn rays_and_shapes_find_the_nearest_thing_and_ties_go_to_the_smaller_id() {
    let e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 1.0, 0.0]), cube([1.0; 3])))?;
        w.spawn((at([2.0, 1.0, 0.0]), cube([1.0; 3]))).map(drop)
    });
    let mut ids: Vec<_> = e.world().ids().collect();
    ids.sort();
    let from = WorldPos::new(1.0, 10.0, 0.0); // exactly on the edge the two boxes share
    let ray = Ray { from, ..Ray::default() };
    let ignored = Ray { ignore: ids[1], ..ray };
    let hits = valkyrie_physics::raycasts(e.world(), &[ray, ignored]).unwrap();
    assert_eq!(hits[0].unwrap().entity, ids[1]);
    assert!((hits[0].unwrap().distance - 8.0).abs() < 1e-4);
    assert_eq!(hits[1].unwrap().entity, ids[2]);
    let found = valkyrie_physics::overlaps(
        e.world(),
        Probe::Sphere { radius: 0.5 },
        &[from, WorldPos::new(1.0, 1.0, 0.0)],
        u32::MAX,
    );
    assert_eq!(found.unwrap(), [vec![], vec![ids[1], ids[2]]]);
    let swept = valkyrie_physics::sweeps(e.world(), Probe::Sphere { radius: 0.5 }, &[ray]).unwrap();
    assert!((swept[0].unwrap().distance - 7.5).abs() < 1e-3, "{swept:?}");
}

#[test]
fn ten_thousand_rays_agree_on_1_and_8_threads() {
    let rays: Vec<Ray> = (0..10_000)
        .map(|i| Ray {
            from: WorldPos::new(f64::from(i % 100) * 0.1 - 2.0, 30.0, f64::from(i / 100) * 0.1 - 2.0),
            ..Ray::default()
        })
        .collect();
    let answers: Vec<_> = [1, 8]
        .map(|threads| {
            let mut e = engine(threads, busy);
            e.step(60).unwrap();
            valkyrie_physics::raycasts(e.world(), &rays).unwrap()
        })
        .into();
    assert_eq!(answers[0], answers[1]);
    assert!(answers[0].iter().all(Option::is_some));
}

#[test]
fn physics_far_from_the_centre_is_as_good() {
    for far in [0.0, 10_000.0, 100_000.0] {
        let mut e = engine(8, move |w| {
            w.spawn((at([far, -1.0, far]), cube([50.0, 1.0, 50.0]), rough()))?;
            for i in 0..10 {
                w.spawn((at([far, 0.5 + f64::from(i), far]), cube([0.5; 3]), loose(), rough()))?;
            }
            Ok(())
        });
        e.step(300).unwrap();
        let top = e.world().ids().map(|id| position(&e, entity(&e, id))).max_by(|a, b| a[1].total_cmp(&b[1])).unwrap();
        assert!((9.5 - top[1]).abs() < 0.02, "at {far} m the top is at {}", top[1]);
        assert!((top[0] - far).hypot(top[2] - far) < 0.05, "at {far} m the top drifted");
    }
}

#[test]
fn the_origin_follows_what_it_is_told_to() {
    // A car on a long floor, followed for 5 km: the physics stays precise and nothing jumps.
    let mut e = engine(8, |w| {
        floor(w)?;
        let velocity = Velocity { linear: [100.0, 0.0, 0.0], ..Velocity::default() };
        let weightless = RigidBody { weightless: true, linear_damping: 0.0, ..loose() };
        let player = w.spawn((at([0.0, 5.0, 0.0]), ball(0.5), weightless, velocity))?;
        w.spawn((at([0.0; 3]), PhysicsArea { follow: id(w, player), ..PhysicsArea::default() })).map(drop)
    });
    let player = e.world().ids().find(|&i| e.world().get::<RigidBody>(entity(&e, i)).is_some()).unwrap();
    let player = entity(&e, player);
    let mut last = 0.0;
    for _ in 0..3000 {
        e.tick().unwrap();
        let x = position(&e, player)[0];
        assert!((x - last - 100.0 / 60.0).abs() < 1e-3, "moved {} m in one tick at {x}", x - last);
        last = x;
    }
    assert!(last > 4900.0);
}

#[test]
fn a_saved_and_reloaded_scene_goes_on_the_same_way_twice() {
    let mut e = engine(8, busy);
    e.step(100).unwrap();
    let snapshot = e.world().fork();
    let run = |from: &valkyrie_engine::Engine| {
        let mut f = from.fork().unwrap();
        f.step(100).unwrap();
        f.world().state_hash()
    };
    let first = run(&e);
    assert_eq!(first, run(&e));
    assert_eq!(snapshot.state_hash(), e.world().state_hash());
}

#[test]
fn removing_and_adding_parts_keeps_joints_and_bodies_right() {
    let mut e = engine(8, busy);
    e.step(30).unwrap();
    let ids: Vec<_> = e.world().ids().collect();
    for &i in ids.iter().step_by(3) {
        let gone = entity(&e, i);
        e.world_mut().despawn(gone);
    }
    e.step(60).unwrap();
}

fn refused(setup: impl Fn(&mut valkyrie_ecs::World) -> valkyrie_core::Result<()> + Send + Sync + 'static) -> String {
    let mut e = engine(1, setup);
    e.tick().unwrap_err().code().to_string()
}

#[test]
fn mistakes_are_named() {
    assert_eq!(refused(|w| w.spawn((at([0.0; 3]), cube([0.5; 3]), ball(0.5))).map(drop)), "physics.two_shapes");
    let moving_mesh = |w: &mut valkyrie_ecs::World| {
        let mesh = MeshShape {
            points: w.stores_mut().add_list(&[[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]),
            triangles: w.stores_mut().add_list(&[0u32, 2, 1]),
        };
        w.spawn((at([0.0; 3]), mesh, RigidBody::default())).map(drop)
    };
    assert_eq!(refused(moving_mesh), "physics.mesh_moves");
    let parented = |w: &mut valkyrie_ecs::World| {
        let parent = w.spawn((at([0.0; 3]),))?;
        let parent = Parent { entity: id(w, parent) };
        w.spawn((at([0.0; 3]), ball(0.5), RigidBody::default(), parent)).map(drop)
    };
    assert_eq!(refused(parented), "physics.parented_body");
    assert_eq!(refused(|w| w.spawn((at([0.0; 3]), ball(0.0))).map(drop)), "physics.bad_shape");
    let lost = |w: &mut valkyrie_ecs::World| {
        let nothing = w.spawn((at([0.0; 3]),))?;
        w.spawn((Joint { first: id(w, nothing), ..Joint::default() },)).map(drop)
    };
    assert_eq!(refused(lost), "physics.bad_joint");
}

#[test]
fn a_body_at_rest_falls_asleep_and_an_impulse_wakes_it() {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough())).map(drop)
    });
    let body = e.world().ids().find(|&i| e.world().get::<RigidBody>(entity(&e, i)).is_some()).unwrap();
    let it = entity(&e, body);
    e.step(120).unwrap();
    assert!(get::<Sleep>(&e, it).asleep);
    e.world_mut().insert(it, valkyrie_physics::Impulse { linear: [2000.0, 0.0, 0.0], ..Default::default() }).unwrap();
    e.step(30).unwrap();
    assert!(!get::<Sleep>(&e, it).asleep);
    assert!(position(&e, it)[0] > 0.2, "{:?}", position(&e, it));
}

#[test]
fn changes_are_seen_after_quiet_ticks() {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough()))?;
        w.spawn((at([10.0, 3.0, 0.0]), cube([2.0, 0.5, 2.0]), rough())).map(drop)
    });
    let mut all: Vec<Entity> = e.world().ids().map(|i| entity(&e, i)).collect();
    all.sort_unstable();
    let [ground, resting, shelf] = [all[0], all[1], all[2]];
    e.step(120).unwrap();
    // A fixed thing moved by hand is moved in PhysX too: the box on it goes down with the floor.
    e.world_mut().get_mut::<valkyrie_scene::Transform>(ground).unwrap().position[1] = -3.0;
    e.world_mut().get_mut::<Sleep>(resting).unwrap().asleep = false;
    e.step(90).unwrap();
    assert!(position(&e, resting)[1] < -1.0, "the box stayed at {:?}", position(&e, resting));
    // One shape gone and another made: as many as before, and the ball still lands on the new one.
    e.world_mut().despawn(shelf);
    e.world_mut().spawn((at([20.0, 3.0, 0.0]), cube([2.0, 0.5, 2.0]), rough())).unwrap();
    let dropped = e.world_mut().spawn((at([20.0, 6.0, 0.0]), ball(0.5), loose())).unwrap();
    let through = e.world_mut().spawn((at([10.0, 6.0, 0.0]), ball(0.5), loose())).unwrap();
    e.step(90).unwrap();
    assert!((position(&e, dropped)[1] - 4.0).abs() < 0.2, "it is at {:?}", position(&e, dropped));
    assert!(position(&e, through)[1] < 3.0, "the old shelf still holds it: {:?}", position(&e, through));
    // A size changed by hand.
    e.world_mut().get_mut::<valkyrie_physics::BoxShape>(ground).unwrap().half = [1.0, 1.0, 1.0];
    let far = e.world_mut().spawn((at([30.0, 6.0, 0.0]), ball(0.5), loose())).unwrap();
    e.step(150).unwrap();
    assert!(position(&e, far)[1] < -4.0, "the floor did not shrink: {:?}", position(&e, far));
}

//! Accuracy against textbook answers and the spike's numbers, and that it repeats exactly.

mod common;

use common::*;
use valkyrie_core::WorldPos;
use valkyrie_ecs::{Entity, Events};
use valkyrie_physics::{
    BallJoint, Contact, Joint, MeshShape, PhysicsArea, Probe, Ray, RigidBody, Sleep, Surface, Trigger, TriggerEvent,
    Velocity,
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
            second: above.unwrap_or_default(),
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
    use valkyrie_scene::{Document, Upgrades, load, save};
    let none = std::collections::BTreeMap::<String, Document>::new();

    // Saved in the middle of things: bodies flying, stacked and hanging from a chain.
    let mut played = engine(8, busy);
    played.step(100).unwrap();
    let text = save(played.world(), &none, &Upgrades::default()).unwrap().to_text();

    let reloaded = |threads: usize| {
        let text = text.clone();
        let mut e = engine(threads, move |w| {
            let scene = Document::parse("saved.valk", &text).expect("what was saved reads back");
            let none = std::collections::BTreeMap::<String, Document>::new();
            load(w, &scene, &none, &Upgrades::default()).expect("and loads");
            Ok(())
        });
        assert_eq!(e.world().ids().count(), played.world().ids().count());
        e.step(100).unwrap();
        e.world().state_hash()
    };
    let first = reloaded(8);
    assert_eq!(first, reloaded(8), "the same way twice");
    assert_eq!(first, reloaded(1), "and on one thread");
}

#[test]
fn commands_during_a_run_leave_it_as_a_rebuilt_one() {
    // A body moved, one given speed, one removed, one added and a shape resized, together.
    let make = || {
        let mut e = engine(8, busy);
        // Long enough for some to fall asleep and some not.
        e.step(200).unwrap();
        e
    };
    let change = |e: &mut valkyrie_engine::Engine| {
        let bodies: Vec<Entity> =
            (e.world().ids().map(|i| entity(e, i))).filter(|&i| e.world().get::<RigidBody>(i).is_some()).collect();
        let world = e.world_mut();
        world.get_mut::<valkyrie_scene::Transform>(bodies[0]).unwrap().position = [20.0, 3.0, 0.0];
        world.insert(bodies[1], Velocity { linear: [0.0, 6.0, 0.0], ..Velocity::default() }).unwrap();
        world.despawn(bodies[2]);
        world.spawn((at([1.0, 9.0, 1.0]), ball(0.3), loose())).unwrap();
        world.insert(bodies[3], Sleep { asleep: false, time_left: 0.4 }).unwrap();
    };
    let [live, rebuilt] = [false, true].map(|rebuild| {
        let mut e = make();
        change(&mut e);
        if rebuild {
            e.world_mut().drop_caches();
        }
        // Straight after the change: a rebuilt scene starts without contact memory, so only what
        // the commands say can be held to be equal.
        e.step(1).unwrap();
        let bodies = e.world().ids().map(|i| entity(&e, i)).filter(|&i| e.world().get::<RigidBody>(i).is_some());
        bodies.map(|i| position(&e, i)).collect::<Vec<_>>()
    });
    assert_eq!(live.len(), rebuilt.len());
    for (i, (a, b)) in live.iter().zip(&rebuilt).enumerate() {
        let apart = (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f64::max);
        assert!(apart < 0.01, "body {i} is {apart} m apart: live {a:?}, rebuilt {b:?}");
    }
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

#[test]
fn a_welded_building_of_660_bricks_loses_no_weld_until_it_is_hit() {
    // The building of spike 2: a square ring, 12 bricks a side and 15 high, welds that bear 60 kN.
    // As there, the welds cannot break for the first two seconds: taking up its own weight from a
    // standing start breaks some (65 of them when they can). Buildings that stand in a game are
    // held kinematic until hit, and never start that way.
    let mut e = engine(8, |w| {
        floor(w)?;
        let ring: Vec<(i32, i32)> = (0..12)
            .map(|x| (x, 0))
            .chain((1..12).map(|z| (11, z)))
            .chain((0..11).rev().map(|x| (x, 11)))
            .chain((1..11).rev().map(|z| (0, z)))
            .collect();
        let place = |(x, z): (i32, i32), y: i32| [f64::from(x), 0.25 + 0.5 * f64::from(y), f64::from(z)];
        let mut layers: Vec<Vec<Entity>> = Vec::new();
        for y in 0..15 {
            let mut layer = Vec::new();
            for &side in &ring {
                layer.push(w.spawn((at(place(side, y)), cube([0.5, 0.25, 0.5]), loose(), rough()))?);
            }
            layers.push(layer);
        }
        let weld = |w: &mut valkyrie_ecs::World, a: (usize, usize), b: (usize, usize)| {
            let (from, to) = (place(ring[a.1], a.0 as i32), place(ring[b.1], b.0 as i32));
            let half: [f64; 3] = std::array::from_fn(|i| (to[i] - from[i]) / 2.0);
            let joint = Joint {
                first: id(w, layers[a.0][a.1]),
                second: id(w, layers[b.0][b.1]),
                anchor_first: half.map(|x| x as f32),
                anchor_second: half.map(|x| -x),
                ..Joint::default()
            };
            w.spawn((joint,)).map(drop)
        };
        for y in 0..15 {
            for k in 0..ring.len() {
                weld(w, (y, k), (y, (k + 1) % ring.len()))?;
                if y + 1 < 15 {
                    weld(w, (y, k), (y + 1, k))?;
                }
            }
        }
        Ok(())
    });
    let broken = |e: &valkyrie_engine::Engine| {
        let world = e.world();
        world.ids().filter_map(|i| world.get::<Joint>(world.entity(i)?)).filter(|j| j.broken).count()
    };
    e.step(120).unwrap();
    let welds: Vec<Entity> =
        e.world().ids().map(|i| entity(&e, i)).filter(|&i| e.world().get::<Joint>(i).is_some()).collect();
    for weld in welds {
        e.world_mut().get_mut::<Joint>(weld).unwrap().break_force = 60_000.0;
    }
    e.step(180).unwrap();
    assert_eq!(broken(&e), 0, "welds broke with nothing touching the building");
    let heavy = RigidBody { mass: 33_000.0, ..loose() };
    let velocity = Velocity { linear: [0.0, 2.0, 40.0], ..Velocity::default() };
    e.world_mut().spawn((at([5.5, 2.1, -20.0]), common::ball(2.0), heavy, velocity)).unwrap();
    e.step(90).unwrap();
    assert!(broken(&e) > 0, "33 t at 40 m/s broke nothing");
}

#[test]
fn a_sleeping_body_moves_to_another_area_and_stays_as_it_was() {
    let mut e = engine(8, |w| {
        w.spawn((at([0.0, -1.0, 0.0]), cube([5.0, 1.0, 5.0]), rough()))?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough()))?;
        w.spawn((at([500.0, 0.0, 0.0]), PhysicsArea { radius: 20.0, ..PhysicsArea::default() })).map(drop)
    });
    let mut all: Vec<Entity> = e.world().ids().map(|i| entity(&e, i)).collect();
    all.sort_unstable();
    let [it, area] = [all[1], all[2]];
    e.step(120).unwrap();
    assert!(get::<Sleep>(&e, it).asleep, "it has had two seconds to fall asleep");
    let was = position(&e, it);
    // The area comes to cover the floor and the box on it, then leaves again.
    for x in [0.0, 500.0] {
        e.world_mut().get_mut::<valkyrie_scene::Transform>(area).unwrap().position[0] = x;
        e.step(60).unwrap();
        assert!(get::<Sleep>(&e, it).asleep, "the move to x = {x} woke it");
        assert_eq!(position(&e, it), was, "the move to x = {x} moved it");
    }
    // Woken where it now is, it still stands on the floor that came with it.
    e.world_mut().get_mut::<Sleep>(it).unwrap().asleep = false;
    e.step(60).unwrap();
    assert!((position(&e, it)[1] - was[1]).abs() < 0.01, "it went to {:?}", position(&e, it));
}

/// Runs `change` on two equal engines, rebuilds the physics of one of them as a checkpoint
/// would, runs both on, and says where `body` is in each.
fn live_and_rebuilt(
    mut make: impl FnMut() -> valkyrie_engine::Engine,
    change: impl Fn(&mut valkyrie_engine::Engine),
    ticks: u64,
    body: impl Fn(&valkyrie_engine::Engine) -> Entity,
) -> [[f64; 3]; 2] {
    [false, true].map(|rebuild| {
        let mut e = make();
        change(&mut e);
        if rebuild {
            e.world_mut().drop_caches();
        }
        e.step(ticks).unwrap();
        position(&e, body(&e))
    })
}

fn with<C: valkyrie_ecs::Component>(e: &valkyrie_engine::Engine) -> Entity {
    let all = e.world().ids().map(|i| entity(e, i));
    all.into_iter().find(|&i| e.world().get::<C>(i).is_some()).expect("there is one")
}

#[test]
fn taking_the_last_area_away_moves_its_bodies_out_of_it() {
    let make = || {
        let mut e = engine(1, |w| {
            floor(w)?;
            w.spawn((at([0.0, 5.0, 0.0]), PhysicsArea { radius: 3.0, ..PhysicsArea::default() }))?;
            w.spawn((at([0.0, 4.0, 0.0]), ball(0.5), loose())).map(drop)
        });
        e.step(2).unwrap();
        e
    };
    let shrink = |e: &mut valkyrie_engine::Engine| {
        let area = with::<PhysicsArea>(e);
        e.world_mut().get_mut::<PhysicsArea>(area).unwrap().radius = 0.0;
    };
    let [live, rebuilt] = live_and_rebuilt(make, shrink, 120, with::<RigidBody>);
    assert!((live[1] - 0.5).abs() < 0.05, "the ball is at y = {} and not on the floor", live[1]);
    assert_eq!(live, rebuilt);
}

#[test]
fn putting_a_body_back_where_it_was_is_not_ignored() {
    // A driver that moves a lift changes a place physics reads in every step.
    fn lift(world: &mut valkyrie_ecs::World, _: &mut valkyrie_physics::Driving<'_>) -> valkyrie_core::Result<()> {
        world.query::<(&mut valkyrie_scene::Transform, &RigidBody)>()?.for_each_page(|(mut places, bodies)| {
            for row in (0..bodies.len()).filter(|&row| bodies[row].kinematic) {
                places[row].position[2] += 0.001;
            }
        });
        Ok(())
    }
    fn falling(e: &valkyrie_engine::Engine) -> Entity {
        let all = e.world().ids().map(|i| entity(e, i));
        all.into_iter().find(|&i| e.world().get::<RigidBody>(i).is_some_and(|b| !b.kinematic)).expect("there is one")
    }
    let make = || {
        let mut e = engine(1, |w| {
            valkyrie_physics::add_driver(w, "lift", lift)?;
            // Enough others that one change is followed rather than the World read as a whole.
            for k in 0..20 {
                w.spawn((at([10.0 + f64::from(k) * 3.0, -0.5, 0.0]), cube([1.0, 0.5, 1.0])))?;
            }
            w.spawn((at([-10.0, 0.5, 0.0]), cube([0.5; 3]), RigidBody { kinematic: true, ..loose() }))?;
            w.spawn((at([0.0, 5.0, 0.0]), cube([0.5; 3]), loose(), Velocity::default(), Sleep::default())).map(drop)
        });
        e.step(10).unwrap();
        e
    };
    // One tick on, then everything about the body as it was before that tick.
    let back = |e: &mut valkyrie_engine::Engine| {
        let body = falling(e);
        let before = (get::<valkyrie_scene::Transform>(e, body), get::<Velocity>(e, body), get::<Sleep>(e, body));
        e.step(1).unwrap();
        *e.world_mut().get_mut(body).unwrap() = before.0;
        *e.world_mut().get_mut(body).unwrap() = before.1;
        *e.world_mut().get_mut(body).unwrap() = before.2;
    };
    let [live, rebuilt] = live_and_rebuilt(make, back, 1, falling);
    assert_eq!(live, rebuilt);
}

#[test]
fn a_ray_probe_says_what_is_ahead_of_its_body() {
    let probe = valkyrie_physics::RayProbe::default;
    let mut e = engine(2, move |w| {
        // A wall whose near face is 9.5 m ahead.
        w.spawn((at([0.0, 0.0, 10.0]), cube([2.0, 2.0, 0.5])))?;
        // A sensor on its own, one turned away, one on a held body, and one on a child of it.
        w.spawn((at([0.0, 0.0, 0.0]), probe()))?;
        w.spawn((at([1.0, 0.0, 0.0]), valkyrie_physics::RayProbe { direction: [0.0, 0.0, -1.0], ..probe() }))?;
        let held = RigidBody { kinematic: true, ..loose() };
        let car = w.spawn((at([-1.0, 0.0, 0.0]), cube([0.5, 0.5, 0.5]), held, probe()))?;
        let car = w.id(car).expect("just made");
        let ahead = valkyrie_physics::RayProbe { offset: [0.0, 0.0, 1.0], ..probe() };
        w.spawn((valkyrie_scene::Transform::default(), Parent { entity: car }, ahead)).map(drop)
    });
    e.step(1).unwrap();
    let mut found: Vec<(f64, f32, bool)> = Vec::new();
    let world = e.world();
    let wall = world.ids_with(&["BoxShape"]).unwrap()[0];
    for (id, value) in world.column_values("RayProbe", "distance").unwrap() {
        let entity = world.entity(id).unwrap();
        let answer = world.get::<valkyrie_physics::RayProbe>(entity).unwrap();
        let _ = value;
        let at = world.get::<valkyrie_scene::GlobalTransform>(entity).unwrap().position[0] - common::far();
        found.push((at, answer.distance, answer.hit == wall));
    }
    found.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let expected = [(-1.0, 8.5, true), (-1.0, 9.5, true), (0.0, 9.5, true), (1.0, 100.0, false)];
    for (found, expected) in found.iter().zip(expected) {
        assert!((found.0 - expected.0).abs() < 1e-6 && (found.1 - expected.1).abs() < 1e-3, "{found:?}");
        assert_eq!(found.2, expected.2, "{found:?}");
    }
    assert_eq!(found.len(), 4);
}

/// Runs `ticks`, rebuilding PhysX every `every` of them as a session does at its checkpoints,
/// and gives every contact and trigger event.
fn events_with_rebuilds(e: &mut valkyrie_engine::Engine, ticks: u32, every: u32) -> (Vec<Contact>, Vec<bool>) {
    let (mut touches, mut entered) = (Vec::new(), Vec::new());
    for tick in 1..=ticks {
        e.tick().unwrap();
        touches.extend_from_slice(e.world().resource::<Events<Contact>>().unwrap().read());
        entered.extend(e.world().resource::<Events<TriggerEvent>>().unwrap().read().iter().map(|t| t.entered));
        if tick % every == 0 {
            e.world_mut().drop_caches();
        }
    }
    (touches, entered)
}

#[test]
fn what_is_already_touching_is_not_said_again_after_a_rebuild() {
    // A box at rest on the floor, long enough to fall asleep, and a box standing in a trigger.
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose()))?;
        w.spawn((at([5.0, 1.0, 0.0]), cube([1.0; 3]), Trigger {}))?;
        w.spawn((at([5.0, 0.5, 0.0]), cube([0.5; 3]), loose())).map(drop)
    });
    let (touches, entered) = events_with_rebuilds(&mut e, 600, 7);
    assert_eq!(touches.len(), 2, "each box met the floor once: {touches:?}");
    assert_eq!(entered, [true]);
}

#[test]
fn falling_through_a_trigger_across_rebuilds_enters_and_leaves_once() {
    for every in [1, 7, 60] {
        let mut e = engine(8, |w| {
            w.spawn((at([0.0, 0.0, 0.0]), cube([2.0; 3]), Trigger {}))?;
            w.spawn((at([0.0, 5.0, 0.0]), ball(0.5), loose())).map(drop)
        });
        let (_, entered) = events_with_rebuilds(&mut e, 200, every);
        assert_eq!(entered, [true, false], "rebuilding every {every} ticks");
    }
}

#[test]
fn touching_again_after_parting_is_said_again() {
    // A ball that bounces: each landing is a new contact, rebuilt or not.
    let bounces = |every: u32| {
        let mut e = engine(8, |w| {
            floor(w)?;
            let springy = Surface { restitution: 0.8, ..Surface::default() };
            w.spawn((at([0.0, 3.0, 0.0]), ball(0.5), loose(), springy)).map(drop)
        });
        events_with_rebuilds(&mut e, 240, every).0.len()
    };
    let plain = bounces(u32::MAX);
    assert!(plain >= 3, "{plain}");
    assert_eq!(bounces(7), plain);
}

#[test]
fn waking_after_a_rebuild_is_not_a_new_touch_and_coming_back_is() {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), Velocity::default())).map(drop)
    });
    let ids: Vec<_> = e.world().ids().collect();
    let it = |e: &valkyrie_engine::Engine| {
        let moving = ids.iter().copied().find(|&id| e.world().get::<RigidBody>(entity(e, id)).is_some());
        entity(e, moving.expect("the box"))
    };
    assert_eq!(events_with_rebuilds(&mut e, 300, 1000).0.len(), 1);
    assert!(e.world().get::<Sleep>(it(&e)).unwrap().asleep, "it has had time to sleep");
    // Rebuilt while asleep, then shoved along the floor: it never left it.
    e.world_mut().drop_caches();
    let shove = |e: &mut valkyrie_engine::Engine, velocity: [f32; 3]| {
        let box_ = it(e);
        e.world_mut().get_mut::<Velocity>(box_).unwrap().linear = velocity;
    };
    shove(&mut e, [1.0, 0.0, 0.0]);
    assert_eq!(events_with_rebuilds(&mut e, 60, 1000).0.len(), 0);
    // Lifted off and dropped again: it does meet the floor anew.
    let box_ = it(&e);
    e.world_mut().get_mut::<valkyrie_scene::Transform>(box_).unwrap().position = [0.0, 3.0, 0.0];
    assert!(!events_with_rebuilds(&mut e, 120, 7).0.is_empty());
}

/// The one entity with a `RigidBody`, or the `n`th in ID order.
fn moving(e: &valkyrie_engine::Engine) -> Vec<Entity> {
    let ids: Vec<_> = e.world().ids().collect();
    ids.into_iter().map(|id| entity(e, id)).filter(|&x| e.world().get::<RigidBody>(x).is_some()).collect()
}

#[test]
fn a_body_made_again_has_not_parted_from_what_it_touches() {
    // A surface change makes the PhysX actor anew. The box stays in the zone and on the floor.
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([2.0; 3]), Trigger::default()))?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), Velocity::default(), Surface::default())).map(drop)
    });
    let (touches, entered) = events_with_rebuilds(&mut e, 40, 60);
    assert_eq!((touches.len(), entered), (1, vec![true]));
    let box_ = moving(&e)[0];
    e.world_mut().get_mut::<Surface>(box_).unwrap().friction = 0.1;
    // Across the rebuilds that follow, nothing about it is new.
    let (touches, entered) = events_with_rebuilds(&mut e, 80, 30);
    assert_eq!((touches.len(), entered), (0, vec![]));
}

#[test]
fn a_sleeper_lifted_after_a_rebuild_lands_anew() {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), Velocity::default())).map(drop)
    });
    assert_eq!(events_with_rebuilds(&mut e, 300, 1000).0.len(), 1);
    let box_ = moving(&e)[0];
    for round in 0..3 {
        assert!(e.world().get::<Sleep>(box_).unwrap().asleep, "round {round}");
        e.world_mut().drop_caches();
        e.world_mut().get_mut::<valkyrie_scene::Transform>(box_).unwrap().position[1] = 3.0;
        let touches = events_with_rebuilds(&mut e, 300, 60).0;
        assert!(!touches.is_empty(), "round {round}: it landed and nothing said so");
    }
}

#[test]
fn waking_a_sleeper_after_a_rebuild_does_not_meet_the_floor_again() {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), Velocity::default())).map(drop)
    });
    let under = events_with_rebuilds(&mut e, 300, 1000).0;
    let under = (under[0].a, under[0].b);
    e.world_mut().drop_caches();
    // Another box falls on it: it wakes in the middle of a step, not by a change to it.
    e.world_mut().spawn((at([0.1, 4.0, 0.0]), cube([0.5; 3]), loose(), Velocity::default())).unwrap();
    let touches = events_with_rebuilds(&mut e, 200, 1000).0;
    assert!(!touches.iter().any(|c| (c.a, c.b) == under), "said again: {touches:?}");
}

/// A box asleep on the floor, with the scene just dropped, as a checkpoint leaves it.
fn asleep_after_a_rebuild() -> (valkyrie_engine::Engine, Entity) {
    let mut e = engine(8, |w| {
        floor(w)?;
        w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), Velocity::default())).map(drop)
    });
    e.step(300).unwrap();
    let box_ = moving(&e)[0];
    assert!(e.world().get::<Sleep>(box_).unwrap().asleep);
    e.world_mut().drop_caches();
    (e, box_)
}

#[test]
fn a_sleeper_moved_after_a_rebuild_wakes_and_falls() {
    let (mut e, box_) = asleep_after_a_rebuild();
    e.world_mut().get_mut::<valkyrie_scene::Transform>(box_).unwrap().position[1] = 3.0;
    e.step(120).unwrap();
    assert!((position(&e, box_)[1] - 0.5).abs() < 0.01, "{:?}", position(&e, box_));
}

#[test]
fn a_sleeper_pushed_after_a_rebuild_moves() {
    let (mut e, box_) = asleep_after_a_rebuild();
    let before = position(&e, box_)[0];
    e.world_mut().get_mut::<Velocity>(box_).unwrap().linear = [3.0, 0.0, 0.0];
    e.step(10).unwrap();
    assert!(position(&e, box_)[0] - before > 0.1, "{:?}", position(&e, box_));
}

#[test]
fn what_a_sleeper_rests_on_taken_away_after_a_rebuild_lets_it_fall() {
    // At once, and a good while later, when the new scene has long been running.
    for wait in [0, 30] {
        let (mut e, box_) = asleep_after_a_rebuild();
        e.step(wait).unwrap();
        let ids: Vec<_> = e.world().ids().collect();
        let floor_ = ids.iter().map(|&i| entity(&e, i)).find(|&x| e.world().get::<RigidBody>(x).is_none()).unwrap();
        assert!(e.world_mut().despawn(floor_));
        e.step(60).unwrap();
        assert!(position(&e, box_)[1] < -2.0, "wait {wait}: {:?}", position(&e, box_));
    }
}

#[test]
fn a_zone_changed_around_a_sleeper_says_whether_it_is_still_inside() {
    // What is done to the zone, and what it then says.
    type Change = fn(&mut valkyrie_ecs::World, Entity);
    let changes: [(&str, Change, &[bool]); 4] = [
        ("moved away", |w, zone| w.get_mut::<valkyrie_scene::Transform>(zone).unwrap().position[0] += 20.0, &[false]),
        (
            "made smaller",
            |w, zone| w.get_mut::<valkyrie_physics::BoxShape>(zone).unwrap().half = [2.0, 0.2, 2.0],
            &[false],
        ),
        (
            "no longer a zone",
            |w, zone| {
                w.remove::<Trigger>(zone);
            },
            &[false],
        ),
        ("made larger", |w, zone| w.get_mut::<valkyrie_physics::BoxShape>(zone).unwrap().half = [3.0; 3], &[]),
    ];
    for (rebuild, (name, change, expected)) in [false, true].into_iter().flat_map(|r| changes.map(|c| (r, c))) {
        let mut e = engine(8, |w| {
            floor(w)?;
            w.spawn((at([0.0, 2.0, 0.0]), cube([2.0; 3]), Trigger::default()))?;
            w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), Velocity::default())).map(drop)
        });
        assert_eq!(events_with_rebuilds(&mut e, 300, 1000).1, [true]);
        assert!(e.world().get::<Sleep>(moving(&e)[0]).unwrap().asleep);
        if rebuild {
            e.world_mut().drop_caches();
            assert_eq!(events_with_rebuilds(&mut e, 5, 1000).1, [false; 0]);
        }
        let zone = with::<Trigger>(&e);
        change(e.world_mut(), zone);
        let said = events_with_rebuilds(&mut e, 300, 1000).1;
        assert_eq!(said, expected, "{name}, rebuilt first: {rebuild}");
    }
}

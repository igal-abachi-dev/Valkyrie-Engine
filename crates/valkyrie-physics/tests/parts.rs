//! Bodies of several shapes: a child with a shape and no body of its own is part of the body
//! above it.

mod common;

use common::*;
use valkyrie_ecs::{Entity, Events, World};
use valkyrie_physics::{
    BoxShape, Character, CharacterControl, Contact, Impulse, Joint, MeshShape, RigidBody, Sleep, Trigger, TriggerEvent,
    Velocity,
};
use valkyrie_scene::{Parent, Transform};

const LEGS: [[f64; 3]; 4] = [[0.9, -0.45, 0.5], [-0.9, -0.45, 0.5], [0.9, -0.45, -0.5], [-0.9, -0.45, -0.5]];
/// A top of 0.24 m3 and four legs of 0.008 m3.
const VOLUME: f32 = 0.272;

/// A table: the top is the body, the legs are its children.
fn table(w: &mut World, height: f64, body: RigidBody) -> valkyrie_core::Result<(Entity, Vec<Entity>)> {
    let top = w.spawn((at([0.0, height, 0.0]), cube([1.0, 0.05, 0.6]), body, rough()))?;
    let parent = Parent { entity: id(w, top) };
    let legs = LEGS.map(|leg| {
        let place = Transform { position: leg, ..Transform::default() };
        w.spawn((place, cube([0.05, 0.4, 0.05]), parent)).expect("spawned")
    });
    Ok((top, legs.to_vec()))
}

fn top(engine: &valkyrie_engine::Engine) -> Entity {
    let found = engine.world().ids().map(|i| entity(engine, i));
    found.into_iter().find(|&i| engine.world().get::<RigidBody>(i).is_some()).expect("a body")
}

#[test]
fn a_table_of_five_shapes_stands_on_its_legs() {
    let mut e = engine(8, |w| {
        floor(w)?;
        table(w, 1.5, loose()).map(drop)
    });
    e.step(300).unwrap();
    let body = top(&e);
    let [x, y, z] = position(&e, body);
    assert!((y - 0.85).abs() < 0.01, "the top rests at {y} m, on legs that end 0.85 m below it");
    assert!(x.abs() < 0.02 && z.abs() < 0.02, "it moved sideways to {x}, {z}");
}

#[test]
fn a_body_weighs_the_sum_of_its_parts() {
    let body = RigidBody { weightless: true, linear_damping: 0.0, ..loose() };
    let momentum = VOLUME * body.density;
    let mut e = engine(1, move |w| {
        let (top, _) = table(w, 5.0, body)?;
        w.insert(top, Impulse { linear: [momentum, 0.0, 0.0], ..Impulse::default() }).map(drop)
    });
    e.step(1).unwrap();
    let speed = get::<Velocity>(&e, top(&e)).linear;
    assert!((speed[0] - 1.0).abs() < 0.01, "{momentum} N s moved it at {speed:?} m/s");
}

#[test]
fn a_part_moved_while_running_moves_on_its_body() {
    let mut e = engine(8, |w| {
        floor(w)?;
        // Enough that stays put that only what changed is read.
        for i in 0..30 {
            w.spawn((at([10.0 + f64::from(i), 0.5, 0.0]), cube([0.4; 3])))?;
        }
        table(w, 0.85, loose()).map(drop)
    });
    e.step(120).unwrap();
    // Longer legs: every part that hangs below goes 0.2 m further down.
    let legs: Vec<Entity> =
        (e.world().ids().map(|i| entity(&e, i))).filter(|&i| e.world().get::<Parent>(i).is_some()).collect();
    for leg in legs {
        e.world_mut().get_mut::<Transform>(leg).unwrap().position[1] -= 0.2;
    }
    e.step(2).unwrap();
    let mut fork = e.fork().unwrap();
    for tick in 0..60 {
        e.tick().unwrap();
        fork.tick().unwrap();
        assert_eq!(e.world().state_hash(), fork.world().state_hash(), "tick {tick} against one built anew");
    }
    e.step(180).unwrap();
    let y = position(&e, top(&e))[1];
    assert!((y - 1.05).abs() < 0.02, "on longer legs the top rests at {y} m");
}

#[test]
fn parts_go_on_alike_on_any_number_of_threads_and_after_a_rebuild() {
    let setup = |w: &mut World| {
        floor(w)?;
        for i in 0..6 {
            let (top, _) = table(w, 1.0 + 1.3 * f64::from(i), loose())?;
            w.get_mut::<Transform>(top).expect("placed").position[0] = 0.3 * f64::from(i);
        }
        Ok(())
    };
    let (mut one, mut many) = (engine(1, setup), engine(8, setup));
    for tick in 0..240 {
        one.tick().unwrap();
        many.tick().unwrap();
        assert_eq!(one.world().state_hash(), many.world().state_hash(), "tick {tick}");
    }
    many.world_mut().drop_caches();
    let mut fork = many.fork().unwrap();
    for tick in 0..120 {
        many.tick().unwrap();
        fork.tick().unwrap();
        assert_eq!(many.world().state_hash(), fork.world().state_hash(), "tick {tick} after the rebuild");
    }
}

#[test]
fn feet_lifting_and_landing_do_not_end_the_touch_of_a_body() {
    let mut e = engine(8, |w| {
        floor(w)?;
        table(w, 0.85, loose()).map(drop)
    });
    let (mut seen, mut most) = (Vec::new(), 0.0f32);
    for tick in 0..360 {
        // Rocks it: two feet leave the floor and the other two stay.
        if tick == 90 {
            let body = top(&e);
            let kick = Impulse { angular: [0.0, 0.0, 600.0], ..Impulse::default() };
            e.world_mut().insert(body, kick).unwrap();
        }
        e.tick().unwrap();
        most = most.max(get::<Transform>(&e, top(&e)).rotation[2].abs());
        seen.extend_from_slice(e.world().resource::<Events<Contact>>().unwrap().read());
    }
    assert!(most > 0.04, "its feet did not come off the floor: {most}");
    assert!(get::<Transform>(&e, top(&e)).rotation[2].abs() < 0.005, "it did not come back down");
    assert_eq!(seen.len(), 1, "{seen:?}");
}

#[test]
fn a_body_of_several_shapes_enters_a_zone_once_and_leaves_once() {
    let mut e = engine(8, |w| {
        w.spawn((at([0.0, 3.0, 0.0]), cube([3.0, 0.1, 3.0]), Trigger {}))?;
        table(w, 5.0, loose()).map(drop)
    });
    let mut seen = Vec::new();
    for tick in 0..180 {
        // A scene built anew while the table is in the zone must not say it again.
        if tick == 42 || tick == 50 {
            e.world_mut().drop_caches();
        }
        e.tick().unwrap();
        seen.extend_from_slice(e.world().resource::<Events<TriggerEvent>>().unwrap().read());
    }
    assert_eq!(seen.iter().map(|t| t.entered).collect::<Vec<_>>(), [true, false], "{seen:?}");
}

#[test]
fn a_sleeper_whose_shape_shrinks_wakes_and_falls() {
    // One that has had its scene built anew since it fell asleep, and one that has not.
    for rebuild in [false, true] {
        let mut e = engine(8, |w| {
            floor(w)?;
            w.spawn((at([0.0, 0.5, 0.0]), cube([0.5; 3]), loose(), rough())).map(drop)
        });
        e.step(240).unwrap();
        let body = top(&e);
        assert!(get::<Sleep>(&e, body).asleep, "it lies still");
        if rebuild {
            e.world_mut().drop_caches();
        }
        e.world_mut().get_mut::<BoxShape>(body).unwrap().half = [0.5, 0.1, 0.5];
        e.step(120).unwrap();
        let y = position(&e, body)[1];
        assert!((y - 0.1).abs() < 0.01, "it hangs at {y} m (rebuilt: {rebuild})");
    }
}

/// What a zone has said since the last tick: true for something entering.
fn zone_news(engine: &valkyrie_engine::Engine) -> Vec<bool> {
    engine.world().resource::<Events<TriggerEvent>>().unwrap().read().iter().map(|t| t.entered).collect()
}

/// A weightless body of two balls 2 m apart, the second one a part of it.
fn dumbbell(w: &mut World, x: f64) -> valkyrie_core::Result<Entity> {
    let body = RigidBody { weightless: true, always_awake: true, linear_damping: 0.0, ..loose() };
    let first = w.spawn((at([x, 3.0, 0.0]), ball(0.3), body))?;
    let parent = Parent { entity: id(w, first) };
    let place = Transform { position: [2.0, 0.0, 0.0], ..Transform::default() };
    w.spawn((place, ball(0.3), parent))?;
    Ok(first)
}

#[test]
fn a_body_whose_other_shape_takes_over_has_not_left_the_zone() {
    let mut e = engine(1, |w| {
        w.spawn((at([0.0, 3.0, 0.0]), cube([0.5; 3]), Trigger {}))?;
        dumbbell(w, 0.0).map(drop)
    });
    let mut seen = Vec::new();
    for tick in 0..30 {
        // In one tick the first ball leaves the zone and the second comes to where it was.
        if tick == 10 {
            let body = top(&e);
            e.world_mut().get_mut::<Transform>(body).unwrap().position[0] -= 2.0;
        }
        e.tick().unwrap();
        seen.extend(zone_news(&e));
    }
    assert_eq!(seen, [true]);
}

#[test]
fn a_character_made_anew_inside_a_zone_leaves_it_once_and_forks_alike() {
    let mut e = engine(1, |w| {
        floor(w)?;
        w.spawn((at([0.0, 1.0, 0.0]), cube([1.0; 3]), Trigger {}))?;
        let character = Character { radius: 0.3, half_height: 0.6, ..Character::default() };
        w.spawn((at([0.0, 0.95, 0.0]), character, CharacterControl::default())).map(drop)
    });
    let who = (e.world().ids().map(|i| entity(&e, i))).find(|&i| e.world().get::<Character>(i).is_some()).unwrap();
    let mut seen = Vec::new();
    for _ in 0..30 {
        e.tick().unwrap();
        seen.extend(zone_news(&e));
    }
    // Crouching builds the character anew where it stands.
    e.world_mut().get_mut::<Character>(who).unwrap().half_height = 0.4;
    for _ in 0..30 {
        e.tick().unwrap();
        seen.extend(zone_news(&e));
    }
    let mut fork = e.fork().unwrap();
    e.world_mut().get_mut::<CharacterControl>(who).unwrap().walk = [3.0, 0.0, 0.0];
    let in_fork = entity(&fork, id(e.world(), who));
    fork.world_mut().get_mut::<CharacterControl>(in_fork).unwrap().walk = [3.0, 0.0, 0.0];
    for tick in 0..90 {
        e.tick().unwrap();
        fork.tick().unwrap();
        assert_eq!(zone_news(&e), zone_news(&fork), "tick {tick}");
        assert_eq!(e.world().state_hash(), fork.world().state_hash(), "tick {tick}");
        seen.extend(zone_news(&e));
    }
    assert_eq!(seen, [true, false]);
}

#[test]
fn a_shape_hung_on_a_body_by_changing_its_parent_joins_it() {
    let mut e = engine(1, |w| {
        let body = RigidBody { weightless: true, always_awake: true, linear_damping: 0.0, ..loose() };
        w.spawn((at([0.0, 3.0, 0.0]), ball(0.3), body))?;
        // A plain node, with a shape below it that for now stands still on its own.
        let node = w.spawn((at([1.0, 3.0, 0.0]),))?;
        let parent = Parent { entity: id(w, node) };
        w.spawn((Transform::default(), ball(0.3), parent))?;
        // Enough else that only what changed is read.
        for i in 0..20 {
            w.spawn((at([f64::from(i), 20.0, 0.0]), cube([0.4; 3])))?;
        }
        Ok(())
    });
    e.step(5).unwrap();
    let body = id(e.world(), top(&e));
    let part = (e.world().ids().map(|i| entity(&e, i))).find(|&i| e.world().get::<Parent>(i).is_some()).unwrap();
    e.world_mut().get_mut::<Parent>(part).unwrap().entity = body;
    e.step(2).unwrap();
    let mut fork = e.fork().unwrap();
    let speeds = [&mut e, &mut fork].map(|engine| {
        let body = top(engine);
        engine.world_mut().insert(body, Impulse { linear: [500.0, 0.0, 0.0], ..Impulse::default() }).unwrap();
        engine.step(1).unwrap();
        get::<Velocity>(engine, top(engine)).linear[0]
    });
    assert_eq!(speeds[0], speeds[1], "running and built anew");
}

fn refused(setup: impl Fn(&mut World) -> valkyrie_core::Result<()> + Send + Sync + 'static) -> String {
    let mut e = engine(1, setup);
    e.step(1).expect_err("refused").code().to_string()
}

#[test]
fn parts_that_cannot_work_are_refused() {
    // Children of a body that has no shape of its own.
    let bare = |w: &mut World| {
        let root = w.spawn((at([0.0, 1.0, 0.0]), loose()))?;
        let parent = Parent { entity: id(w, root) };
        w.spawn((Transform::default(), ball(0.5), parent)).map(drop)
    };
    assert_eq!(refused(bare), "physics.no_shape");
    let mesh = |w: &mut World| {
        let (top, _) = table(w, 1.0, loose())?;
        let points = w.stores_mut().add_list(&[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]);
        let triangles = w.stores_mut().add_list(&[0u32, 1, 2]);
        let parent = Parent { entity: id(w, top) };
        w.spawn((Transform::default(), MeshShape { points, triangles }, parent)).map(drop)
    };
    assert_eq!(refused(mesh), "physics.mesh_moves");
    // What acts on a body is put on the body, not on one of its parts.
    let pushed = |w: &mut World| {
        let (_, legs) = table(w, 1.0, loose())?;
        w.insert(legs[0], Impulse { linear: [1.0, 0.0, 0.0], ..Impulse::default() }).map(drop)
    };
    assert_eq!(refused(pushed), "physics.on_a_part");
    let joined = |w: &mut World| {
        let (_, legs) = table(w, 1.0, loose())?;
        w.spawn((Joint { first: id(w, legs[0]), ..Joint::default() },)).map(drop)
    };
    assert_eq!(refused(joined), "physics.on_a_part");
}

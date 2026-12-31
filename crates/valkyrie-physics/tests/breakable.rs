//! Buildings that break: held until hit, let go around the hit, falling without support.

mod common;

use common::*;
use std::sync::Arc;
use valkyrie_core::{Result, StableId};
use valkyrie_ecs::{Entity, Events, Schedule, World};
use valkyrie_engine::{Engine, Game, Settings};
use valkyrie_physics::breakable::{Breakable, Piece};
use valkyrie_physics::{Contact, Impulse, Joint, RigidBody, SphereShape, Velocity, breakable};
use valkyrie_scene::Transform;

type Setup = Box<dyn Fn(&mut World) -> Result<()> + Send + Sync>;

struct Town(Setup);

impl Game for Town {
    fn name(&self) -> &str {
        "breakable-test"
    }
    fn register(&self, world: &mut World) -> Result<()> {
        breakable::register(world)?;
        (self.0)(world)
    }
    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        breakable::add_systems(schedule);
    }
}

fn town(threads: usize, setup: impl Fn(&mut World) -> Result<()> + Send + Sync + 'static) -> Engine {
    let settings = Settings { threads, ..Settings::default() };
    Engine::start(settings, Arc::new(Town(Box::new(setup)))).expect("the town starts")
}

fn held() -> RigidBody {
    RigidBody { kinematic: true, ..loose() }
}

fn building(w: &mut World, it: Breakable) -> Result<StableId> {
    let made = w.spawn((it,))?;
    Ok(id(w, made))
}

fn piece(w: &mut World, of: StableId, position: [f64; 3], half: [f32; 3]) -> Result<Entity> {
    w.spawn((Piece { of }, at(position), cube(half), held(), rough()))
}

/// Holds `first` to `second`, or to the world, where the two places touch.
fn weld(w: &mut World, first: Entity, second: Option<Entity>, strength: f32) -> Result<()> {
    let place = |w: &World, e: Entity| w.get::<Transform>(e).expect("placed").position;
    let a = place(w, first);
    let b = second.map(|s| place(w, s));
    let meet: [f64; 3] = std::array::from_fn(|i| b.map_or(a[i], |b| (a[i] + b[i]) / 2.0));
    let joint = Joint {
        first: id(w, first),
        second: second.map_or_else(StableId::default, |s| id(w, s)),
        anchor_first: std::array::from_fn(|i| (meet[i] - a[i]) as f32),
        anchor_second: std::array::from_fn(|i| meet[i] - b.map_or(0.0, |b| b[i])),
        break_force: strength,
        ..Joint::default()
    };
    w.spawn((joint,)).map(drop)
}

/// A wall 10 bricks long and 4 high, welded together and to the ground.
fn wall(w: &mut World, it: Breakable) -> Result<()> {
    floor(w)?;
    let of = building(w, it)?;
    let mut below: Vec<Entity> = Vec::new();
    for row in 0..4 {
        let mut here = Vec::new();
        for column in 0..10 {
            let position = [f64::from(column) - 4.5, 0.25 + f64::from(row) * 0.5, 0.0];
            let brick = piece(w, of, position, [0.5, 0.25, 0.15])?;
            match below.get(column as usize) {
                Some(&under) => weld(w, brick, Some(under), 20_000.0)?,
                None => weld(w, brick, None, 20_000.0)?,
            }
            if let Some(&left) = here.last() {
                weld(w, brick, Some(left), 20_000.0)?;
            }
            here.push(brick);
        }
        below = here;
    }
    Ok(())
}

/// The pieces in the order they were made.
fn pieces(e: &Engine) -> Vec<Entity> {
    let mut all: Vec<Entity> =
        e.world().ids().map(|i| entity(e, i)).filter(|&i| e.world().get::<Piece>(i).is_some()).collect();
    all.sort_unstable();
    all
}

fn loose_ones(e: &Engine) -> Vec<Entity> {
    pieces(e).into_iter().filter(|&p| !get::<RigidBody>(e, p).kinematic).collect()
}

fn throw(w: &mut World, mass: f32, speed: f32, from: [f64; 3]) -> Result<Entity> {
    let body = RigidBody { mass, ..loose() };
    let velocity = Velocity { linear: [0.0, 0.0, speed], ..Velocity::default() };
    w.spawn((at(from), ball(0.3), body, velocity))
}

#[test]
fn an_untouched_building_stays_held() {
    let mut e = town(8, |w| wall(w, Breakable::default()));
    e.step(120).unwrap();
    assert!(loose_ones(&e).is_empty());
}

#[test]
fn a_hard_hit_lets_go_the_pieces_around_it_before_they_touch() {
    let mut e = town(8, |w| {
        wall(w, Breakable { radius: 1.5, ..Breakable::default() })?;
        throw(w, 300.0, 30.0, [-3.0, 1.0, -6.0]).map(drop)
    });
    let thrown = (e.world().ids()).find(|&i| e.world().get::<SphereShape>(entity(&e, i)).is_some()).unwrap();
    let mut touched = false;
    for tick in 0..60 {
        e.tick().unwrap();
        for contact in e.world().resource::<Events<Contact>>().unwrap().read() {
            let other = match (contact.a == thrown, contact.b == thrown) {
                (true, _) => contact.b,
                (_, true) => contact.a,
                _ => continue,
            };
            let other = entity(&e, other);
            if e.world().get::<Piece>(other).is_some() {
                touched = true;
                let held = get::<RigidBody>(&e, other).kinematic;
                assert!(!held, "it touched a piece that was still held, at tick {tick}");
            }
        }
    }
    assert!(touched);
    let loose = loose_ones(&e);
    assert!(loose.len() >= 4 && loose.len() <= 25, "{} of 40 are loose", loose.len());
    let broken = (e.world().ids()).filter(|&i| e.world().get::<Joint>(entity(&e, i)).is_some_and(|j| j.broken)).count();
    assert!(broken > 0, "no weld broke");
    let far = pieces(&e)[9];
    assert!(get::<RigidBody>(&e, far).kinematic, "the far end is still held");
}

#[test]
fn a_light_slow_thing_bounces_off() {
    let mut e = town(8, |w| {
        wall(w, Breakable::default())?;
        throw(w, 1.0, 8.0, [0.0, 1.0, -2.0]).map(drop)
    });
    e.step(60).unwrap();
    assert!(loose_ones(&e).is_empty());
}

#[test]
fn what_loses_its_support_falls() {
    // A slab on one pillar. A push lets the pillar go and breaks its welds.
    let mut e = town(8, |w| {
        floor(w)?;
        let of = building(w, Breakable { radius: 0.1, ..Breakable::default() })?;
        let pillar = piece(w, of, [0.0, 1.0, 0.0], [0.2, 1.0, 0.2])?;
        let slab = piece(w, of, [0.0, 2.2, 0.0], [1.0, 0.2, 1.0])?;
        weld(w, pillar, None, 1000.0)?;
        weld(w, slab, Some(pillar), 1000.0)
    });
    let [pillar, slab] = [pieces(&e)[0], pieces(&e)[1]];
    e.step(30).unwrap();
    assert!(get::<RigidBody>(&e, slab).kinematic);
    e.world_mut().insert(pillar, Impulse { linear: [4000.0, 0.0, 0.0], ..Impulse::default() }).unwrap();
    e.step(1).unwrap();
    assert!(!get::<RigidBody>(&e, pillar).kinematic, "a pushed piece is let go");
    e.step(30).unwrap();
    assert!(!get::<RigidBody>(&e, slab).kinematic, "nothing carries the slab");
    // The welds took the first push as they broke; this one knocks the pillar away.
    e.world_mut().insert(pillar, Impulse { linear: [4000.0, 0.0, 0.0], ..Impulse::default() }).unwrap();
    e.step(120).unwrap();
    assert!(position(&e, slab)[1] < 1.5, "so it fell: {:?}", position(&e, slab));
}

#[test]
fn a_piece_that_is_not_welded_stands_on_what_is_under_it() {
    let mut e = town(8, |w| {
        floor(w)?;
        let of = building(w, Breakable { radius: 0.1, ..Breakable::default() })?;
        let table = piece(w, of, [0.0, 2.0, 0.0], [1.0, 0.1, 1.0])?;
        weld(w, table, None, 1.0e9)?;
        piece(w, of, [0.0, 2.4, 0.0], [0.3, 0.3, 0.3])?; // a box on the table
        piece(w, of, [3.0, 0.3, 0.0], [0.3, 0.3, 0.3])?; // and one on the ground
        Ok(())
    });
    let [table, on_it, on_ground] = [pieces(&e)[0], pieces(&e)[1], pieces(&e)[2]];
    // Something unrelated breaks, so that support is looked at.
    e.world_mut().insert(on_ground, Impulse { linear: [0.0, 1.0, 0.0], ..Impulse::default() }).unwrap();
    e.step(5).unwrap();
    assert!(get::<RigidBody>(&e, on_it).kinematic, "it rests on the held table");
    e.world_mut().insert(table, Impulse { linear: [1.0, 0.0, 0.0], ..Impulse::default() }).unwrap();
    e.step(2).unwrap();
    assert!(!get::<RigidBody>(&e, table).kinematic);
    assert!(!get::<RigidBody>(&e, on_it).kinematic, "the table under it is no longer held");
}

fn shot_wall(threads: usize, most_loose: u32) -> Engine {
    town(threads, move |w| {
        wall(w, Breakable { most_loose, ..Breakable::default() })?;
        throw(w, 500.0, 40.0, [0.0, 1.0, -5.0]).map(drop)
    })
}

#[test]
fn loose_pieces_are_limited() {
    let mut e = shot_wall(8, 5);
    e.step(90).unwrap();
    assert_eq!(loose_ones(&e).len(), 5);
    assert!(pieces(&e).len() < 40, "the rest were removed");
    e.step(30).unwrap();
}

#[test]
fn a_breaking_wall_is_the_same_on_any_threads_and_after_the_cache_is_dropped() {
    let (mut one, mut eight) = (shot_wall(1, 12), shot_wall(8, 12));
    for tick in 0..60 {
        one.tick().unwrap();
        eight.tick().unwrap();
        assert_eq!(one.world().state_hash(), eight.world().state_hash(), "tick {tick}");
    }
    assert!(eight.world_mut().drop_caches());
    let mut fork = eight.fork().unwrap();
    for tick in 0..120 {
        eight.tick().unwrap();
        fork.tick().unwrap();
        assert_eq!(fork.world().state_hash(), eight.world().state_hash(), "tick {tick} after the checkpoint");
    }
}

/// A slab that rests, without welds, on a fixed pillar. `trigger` puts a trigger volume beside
/// the pillar that reaches up to the slab just as the pillar does.
fn slab_on_a_pillar(trigger: bool) -> (Engine, Entity, Entity) {
    let mut e = town(1, move |w| {
        floor(w)?;
        w.spawn((at([0.0, 1.0, 0.0]), cube([0.5, 1.0, 0.5])))?;
        if trigger {
            w.spawn((at([0.8, 1.0, 0.0]), cube([0.2, 1.0, 0.2]), valkyrie_physics::Trigger {}))?;
        }
        let of = building(w, Breakable::default())?;
        piece(w, of, [0.0, 2.2, 0.0], [1.0, 0.2, 1.0]).map(drop)
    });
    e.step(5).unwrap();
    let slab = pieces(&e)[0];
    let pillar = e
        .world()
        .ids()
        .map(|i| entity(&e, i))
        .find(|&i| e.world().get::<valkyrie_physics::BoxShape>(i).is_some_and(|b| b.half == [0.5, 1.0, 0.5]));
    (e, slab, pillar.expect("there is a pillar"))
}

#[test]
fn a_piece_falls_when_what_it_rested_on_is_taken_away() {
    let (mut e, slab, pillar) = slab_on_a_pillar(false);
    e.world_mut().despawn(pillar);
    e.step(60).unwrap();
    assert!(!get::<RigidBody>(&e, slab).kinematic, "the slab is still held in the air");
    assert!(position(&e, slab)[1] < 1.0, "the slab is at {:?}", position(&e, slab));
}

#[test]
fn a_trigger_volume_carries_nothing() {
    let (mut e, slab, pillar) = slab_on_a_pillar(true);
    e.world_mut().despawn(pillar);
    e.step(60).unwrap();
    assert!(!get::<RigidBody>(&e, slab).kinematic, "the slab rests on a trigger volume");
}

#[test]
fn what_the_limit_removes_carries_nothing_any_more() {
    let mut e = town(1, |w| {
        floor(w)?;
        let of = building(w, Breakable { radius: 0.1, most_loose: 1, ..Breakable::default() })?;
        // A thin post welded to the ground, a slab welded on top of it, and a block far away.
        let post = piece(w, of, [0.0, 1.0, 0.0], [0.1, 1.0, 0.1])?;
        let slab = piece(w, of, [0.0, 2.2, 0.0], [1.0, 0.2, 1.0])?;
        piece(w, of, [8.0, 0.5, 0.0], [0.5; 3])?;
        weld(w, post, None, 1.0e9)?;
        weld(w, slab, Some(post), 1.0e9)
    });
    let all = pieces(&e);
    let (post, slab, block) = (all[0], all[1], all[2]);
    e.step(2).unwrap();
    // Two are pushed loose and one may stay: the smallest, the post, goes.
    for pushed in [post, block] {
        e.world_mut().insert(pushed, Impulse { linear: [1.0, 0.0, 0.0], ..Impulse::default() }).unwrap();
    }
    e.step(60).unwrap();
    assert!(!e.world().is_alive(post), "the limit removed the post");
    assert!(!get::<RigidBody>(&e, slab).kinematic, "the slab is still held in the air");
}

#[test]
fn a_piece_placed_relative_to_its_building_breaks_off_where_it_is() {
    let mut e = town(1, |w| {
        floor(w)?;
        let made = w.spawn((Breakable::default(), at([5.0, 0.0, 0.0])))?;
        let of = id(w, made);
        let brick = piece(w, of, [0.0; 3], [0.5; 3])?;
        *w.get_mut::<Transform>(brick).expect("placed") =
            Transform { position: [0.0, 0.5, 0.0], ..Transform::default() };
        w.insert(brick, valkyrie_scene::Parent { entity: of })?;
        throw(w, 500.0, 20.0, [5.0, 0.5, -3.0]).map(drop)
    });
    let brick = pieces(&e)[0];
    e.step(30).unwrap();
    assert!(!get::<RigidBody>(&e, brick).kinematic, "the ball went through");
    let at = position(&e, brick);
    assert!((at[0] - 5.0).abs() < 1.0 && at[2] > 0.1, "the brick is at {at:?}");
}

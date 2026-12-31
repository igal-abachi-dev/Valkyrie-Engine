//! Camera, rope swing, wall run and ledge grab: the checks of spike 17.

mod common;

use common::{at, cube, entity, far, get, position, set_far};
use std::sync::Arc;
use valkyrie_core::{Result, StableId, WorldPos};
use valkyrie_ecs::{Entity, Schedule, World};
use valkyrie_engine::{Engine, Game, Settings};
use valkyrie_physics::camera::FollowCamera;
use valkyrie_physics::traversal::{LedgeGrab, RopeSwing, WallRun};
use valkyrie_physics::{Character, CharacterControl, CharacterState, Physics, Probe, Ray};
use valkyrie_scene::Transform;

type Setup = Box<dyn Fn(&mut World) -> Result<()> + Send + Sync>;

struct Moves(Setup);

impl Game for Moves {
    fn name(&self) -> &str {
        "moves-test"
    }
    fn register(&self, world: &mut World) -> Result<()> {
        valkyrie_physics::register(world)?;
        valkyrie_physics::traversal::register(world)?;
        valkyrie_physics::camera::register(world)?;
        (self.0)(world)
    }
    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        valkyrie_physics::traversal::add_systems(schedule);
        valkyrie_physics::camera::add_systems(schedule);
    }
}

fn engine(setup: impl Fn(&mut World) -> Result<()> + Send + Sync + 'static) -> Engine {
    let settings = Settings { threads: 4, ..Settings::default() };
    Engine::start(settings, Arc::new(Moves(Box::new(setup)))).expect("the test world starts")
}

const HALF: f64 = 0.93;

fn person() -> Character {
    Character { radius: 0.3, half_height: 0.6, ..Character::default() }
}

/// A character standing with its feet at `feet`, after the floor if there is one.
fn stand(world: &mut World, feet: [f64; 3]) -> Result<Entity> {
    let middle = at([feet[0], feet[1] + HALF, feet[2]]);
    world.spawn((middle, person(), CharacterControl::default(), CharacterState::default()))
}

fn ground(world: &mut World) -> Result<()> {
    world.spawn((at([0.0, -1.0, 0.0]), cube([200.0, 1.0, 200.0]))).map(drop)
}

fn character(e: &Engine) -> Entity {
    let all = e.world().ids().map(|i| entity(e, i));
    all.into_iter().find(|&i| e.world().get::<Character>(i).is_some()).expect("there is one")
}

fn feet(e: &Engine) -> [f64; 3] {
    let [x, y, z] = position(e, character(e));
    [x, y - HALF, z]
}

fn steer(e: &mut Engine, walk: [f32; 3], jump: f32) {
    let it = character(e);
    let control = e.world_mut().get_mut::<CharacterControl>(it).unwrap();
    control.walk = walk;
    if jump > 0.0 {
        control.jump = jump;
    }
}

fn jump_speed() -> f32 {
    (2.0f32 * 9.81 * 1.2).sqrt()
}

/// A rope of 10 m, taken hold of 60 degrees out.
fn swing_scene(wall: bool) -> Engine {
    let angle = 60f64.to_radians();
    let start = [-10.0 * angle.sin(), 14.0 - 10.0 * angle.cos(), 0.0];
    engine(move |w| {
        ground(w)?;
        if wall {
            w.spawn((at([3.0, 5.0, 0.0]), cube([0.05, 5.0, 3.0])))?;
        }
        let person = stand(w, [start[0], start[1] - HALF, 0.0])?;
        let rope = RopeSwing { attached: true, anchor: [far(), 14.0, 0.0], length: 10.0, ..RopeSwing::default() };
        w.insert(person, rope).map(drop)
    })
}

#[test]
fn a_rope_swings_like_a_pendulum() {
    let mut e = swing_scene(false);
    let (mut furthest, mut when, mut fastest, mut longest) = (f64::MIN, 0, 0.0f32, 0.0f64);
    for tick in 1..=300 {
        e.tick().unwrap();
        let [x, y, z] = position(&e, character(&e));
        longest = longest.max((x.powi(2) + (y - 14.0).powi(2) + z.powi(2)).sqrt() - 10.0);
        let v = get::<CharacterState>(&e, character(&e)).velocity;
        fastest = fastest.max(v.iter().map(|x| x * x).sum::<f32>().sqrt());
        if x > furthest {
            (furthest, when) = (x, tick);
        }
    }
    let reached = (furthest / 10.0).min(1.0).asin().to_degrees();
    let half_period = f64::from(when) / 60.0;
    assert!(reached > 57.0, "it reached {reached} of 60 degrees");
    assert!((half_period - 3.40).abs() < 0.15, "half a swing took {half_period} s");
    assert!((fastest - 9.9).abs() < 0.4, "{fastest} m/s at the bottom");
    assert!(longest < 0.05, "the rope stretched {longest} m");
}

#[test]
fn a_swing_is_stopped_by_a_thin_wall_and_letting_go_flies_on() {
    let mut e = swing_scene(true);
    let mut furthest = f64::MIN;
    for _ in 0..300 {
        e.tick().unwrap();
        furthest = furthest.max(position(&e, character(&e))[0]);
    }
    assert!(furthest < 3.0, "it got to x = {furthest}");

    let mut e = swing_scene(false);
    e.step(100).unwrap();
    let it = character(&e);
    let before = get::<CharacterState>(&e, it).velocity;
    assert!(before[0] > 5.0, "swinging forward at {before:?}");
    e.world_mut().get_mut::<RopeSwing>(it).unwrap().attached = false;
    e.step(2).unwrap();
    let after = get::<CharacterState>(&e, it).velocity;
    assert!((after[0] - before[0]).abs() < 0.5, "let go at {before:?}, now {after:?}");
}

struct Flight {
    airtime: f64,
    distance: f64,
    leaving: f64,
    end_z: f64,
    on_wall: f32,
}

/// Runs beside a wall on the +z side that ends at `wall_ends`, and jumps.
fn wall_flight(allowed: bool, wall_ends: f32, jump_off: bool) -> Flight {
    let face = 0.3 + 0.2;
    let mut e = engine(move |w| {
        ground(w)?;
        let half = (wall_ends + 2.0) / 2.0;
        let middle = at([f64::from(wall_ends - 2.0) / 2.0, 4.0, face + 0.25]);
        w.spawn((middle, cube([half, 4.0, 0.25])))?;
        let person = stand(w, [0.0; 3])?;
        if allowed {
            w.insert(person, WallRun::default())?;
        }
        Ok(())
    });
    for _ in 0..10 {
        steer(&mut e, [7.0, 0.0, 0.0], 0.0);
        e.tick().unwrap();
    }
    let start = feet(&e)[0];
    steer(&mut e, [7.0, 0.0, 0.0], jump_speed());
    let mut flight = Flight { airtime: 0.0, distance: 0.0, leaving: 0.0, end_z: 0.0, on_wall: 0.0 };
    for tick in 0..400 {
        let run = e.world().get::<WallRun>(character(&e)).copied().unwrap_or_default();
        let off = jump_off && run.running && run.used > 0.4;
        steer(&mut e, [7.0, 0.0, 0.0], if off { 4.5 } else { 0.0 });
        e.tick().unwrap();
        flight.airtime += 1.0 / 60.0;
        let run = e.world().get::<WallRun>(character(&e)).copied().unwrap_or_default();
        if run.running {
            (flight.leaving, flight.on_wall) = (feet(&e)[1], run.used);
        }
        if tick > 2 && get::<CharacterState>(&e, character(&e)).grounded {
            break;
        }
    }
    (flight.distance, flight.end_z) = (feet(&e)[0] - start, feet(&e)[2]);
    flight
}

#[test]
fn a_wall_run_stays_up_longer_than_a_jump_and_can_be_left() {
    let plain = wall_flight(false, 40.0, false);
    let run = wall_flight(true, 40.0, false);
    let ends = wall_flight(true, 4.0, false);
    let off = wall_flight(true, 40.0, true);
    assert!(run.airtime > plain.airtime + 0.5, "{} s against {} s", run.airtime, plain.airtime);
    assert!(run.distance > plain.distance + 3.0, "{} m against {} m", run.distance, plain.distance);
    assert!(run.leaving > 0.5, "it left the wall {} m up", run.leaving);
    assert!(ends.on_wall < run.on_wall - 0.4 && ends.airtime < run.airtime, "{} s on a short wall", ends.on_wall);
    assert!(off.end_z < -1.0, "jumping off it landed at z = {}", off.end_z);
}

/// Runs at a ledge and jumps; returns the height it ends at.
fn at_ledge(height: f32, depth: f32, ceiling: f32, grab: bool) -> f64 {
    let mut e = engine(move |w| {
        ground(w)?;
        w.spawn((
            at([f64::from(2.0 + depth / 2.0), f64::from(height / 2.0), 0.0]),
            cube([depth / 2.0, height / 2.0, 2.0]),
        ))?;
        if ceiling > 0.0 {
            w.spawn((at([4.0, f64::from(ceiling + 2.0), 0.0]), cube([2.0; 3])))?;
        }
        let person = stand(w, [0.0; 3])?;
        if grab {
            w.insert(person, LedgeGrab::default())?;
        }
        Ok(())
    });
    let mut jumped = false;
    for _ in 0..240 {
        let ready = !jumped && get::<CharacterState>(&e, character(&e)).grounded && feet(&e)[0] > 0.6;
        steer(&mut e, [3.0, 0.0, 0.0], if ready { jump_speed() } else { 0.0 });
        jumped |= ready;
        e.tick().unwrap();
        let climbed = e.world().get::<LedgeGrab>(character(&e)).is_some_and(|g| g.progress > 0.0);
        if climbed {
            for _ in 0..30 {
                steer(&mut e, [3.0, 0.0, 0.0], 0.0);
                e.tick().unwrap();
                if e.world().get::<LedgeGrab>(character(&e)).unwrap().progress == 0.0 {
                    steer(&mut e, [0.0; 3], 0.0);
                    e.step(10).unwrap();
                    return feet(&e)[1];
                }
            }
        }
    }
    feet(&e)[1]
}

#[test]
fn a_ledge_within_reach_is_climbed_and_others_are_not() {
    let near = |found: f64, wanted: f64| (found - wanted).abs() < 0.15;
    let cases = [
        ("2 m by jumping alone", at_ledge(2.0, 2.0, 0.0, false), 0.0),
        ("2 m", at_ledge(2.0, 2.0, 0.0, true), 2.0),
        ("3 m", at_ledge(3.0, 2.0, 0.0, true), 3.0),
        ("4 m, out of reach", at_ledge(4.0, 2.0, 0.0, true), 0.0),
        ("no headroom", at_ledge(2.0, 2.0, 3.0, true), 0.0),
        ("the top of a 10 cm wall", at_ledge(2.0, 0.1, 0.0, true), 0.0),
    ];
    for (what, found, wanted) in cases {
        assert!(near(found, wanted), "{what}: ends at {found} m, wanted {wanted}");
    }
}

/// A walled yard with pillars, a character walking a square in it and a camera turning round.
fn yard(camera: FollowCamera) -> Engine {
    engine(move |w| {
        ground(w)?;
        for side in [-1.0, 1.0] {
            w.spawn((at([0.0, 3.0, 10.0 * side]), cube([10.0, 3.0, 0.2])))?;
            w.spawn((at([10.0 * side, 3.0, 0.0]), cube([0.2, 3.0, 10.0])))?;
        }
        for i in -2..=2 {
            for k in -2..=2 {
                if i != 0 || k != 0 {
                    w.spawn((at([f64::from(i) * 3.5, 2.0, f64::from(k) * 3.5]), cube([0.4, 2.0, 0.4])))?;
                }
            }
        }
        let person = stand(w, [1.7, 0.0, 1.7])?;
        let target = w.id(person).expect("alive");
        w.spawn((Transform::default(), FollowCamera { target, ..camera })).map(drop)
    })
}

fn camera_of(e: &Engine) -> (StableId, Entity) {
    let found = e.world().ids().find(|&i| e.world().get::<FollowCamera>(entity(e, i)).is_some()).expect("a camera");
    (found, entity(e, found))
}

#[test]
fn the_camera_is_never_in_a_wall_and_never_loses_sight() {
    let mut e = yard(FollowCamera::default());
    let (mut inside, mut hidden, mut furthest) = (0, 0, 0.0f32);
    for tick in 0..1800u32 {
        let heading = (tick / 240 % 4) as f32 * std::f32::consts::FRAC_PI_2;
        steer(&mut e, [2.5 * heading.cos(), 0.0, 2.5 * heading.sin()], 0.0);
        let (_, camera) = camera_of(&e);
        e.world_mut().get_mut::<FollowCamera>(camera).unwrap().yaw = tick as f32 * 0.01;
        e.tick().unwrap();
        let state = get::<FollowCamera>(&e, camera);
        furthest = furthest.max(state.length);
        // Where rays and overlaps are asked, places are the world's own.
        let [x, y, z] = get::<Transform>(&e, camera).position;
        let physics = e.world().resource::<Physics>().unwrap();
        let who = e.world().id(character(&e)).unwrap();
        let near = physics.overlaps(Probe::Sphere { radius: 0.2 }, &[WorldPos::new(x, y, z)], u32::MAX);
        inside += usize::from(near[0].iter().any(|&other| other != who));
        let [px, py, pz] = state.looking_at;
        let to = [(x - px) as f32, (y - py) as f32, (z - pz) as f32];
        let distance = to.iter().map(|x| x * x).sum::<f32>().sqrt();
        if distance > 0.01 {
            let ray = Ray { from: WorldPos::new(px, py, pz), direction: to, distance, ignore: who, ..Ray::default() };
            hidden += usize::from(physics.raycasts(&[ray])[0].is_some());
        }
    }
    assert_eq!((inside, hidden), (0, 0), "ticks in a wall and ticks out of sight, of 1800");
    assert!(furthest > 3.5, "it never got further than {furthest} m");
}

#[test]
fn reduced_motion_and_first_person_keep_the_view_still() {
    let lively = FollowCamera { follow: 4.0, widening: 0.05, ..FollowCamera::default() };
    for (camera, lags) in [(lively, true), (FollowCamera { reduced_motion: true, ..lively }, false)] {
        let mut e = yard(camera);
        e.step(30).unwrap();
        for _ in 0..30 {
            steer(&mut e, [2.5, 0.0, 0.0], 0.0);
            e.tick().unwrap();
        }
        let state = get::<FollowCamera>(&e, camera_of(&e).1);
        let behind = get::<Transform>(&e, character(&e)).position[0] - state.looking_at[0];
        assert_eq!(behind > 0.2, lags, "the view is {behind} m behind");
        assert_eq!(state.view_now > state.field_of_view + 0.05, lags, "it looks {} rad wide", state.view_now);
    }
    let mut e = yard(FollowCamera { first_person: true, ..FollowCamera::default() });
    e.step(10).unwrap();
    let eye = position(&e, camera_of(&e).1);
    let body = position(&e, character(&e));
    assert!((eye[1] - body[1] - 0.7).abs() < 0.02 && (eye[0] - body[0]).abs() < 0.02, "the eye is at {eye:?}");
}

#[test]
fn every_check_also_100_km_from_the_centre() {
    set_far(100_000.0);
    a_rope_swings_like_a_pendulum();
    a_swing_is_stopped_by_a_thin_wall_and_letting_go_flies_on();
    a_wall_run_stays_up_longer_than_a_jump_and_can_be_left();
    a_ledge_within_reach_is_climbed_and_others_are_not();
    the_camera_is_never_in_a_wall_and_never_loses_sight();
    reduced_motion_and_first_person_keep_the_view_still();
}

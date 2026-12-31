//! Camera rigs: what each frames, as the game's eye sees it, and that a run repeats.

mod common;

use common::{at, cube, entity, floor, get};
use std::sync::Arc;
use valkyrie_core::{Quat, Result, StableId, Vec3};
use valkyrie_ecs::{Entity, Schedule, World};
use valkyrie_engine::{Engine, Game, Settings, Viewpoint};
use valkyrie_physics::camera::{CameraShot, FollowCamera};
use valkyrie_physics::{Character, CharacterControl};
use valkyrie_scene::{Parent, Transform};

type Setup = Box<dyn Fn(&mut World) -> Result<()> + Send + Sync>;

struct Rigs(Setup);

impl Game for Rigs {
    fn name(&self) -> &str {
        "rigs-test"
    }
    fn register(&self, world: &mut World) -> Result<()> {
        valkyrie_physics::register(world)?;
        valkyrie_physics::camera::register(world)?;
        (self.0)(world)
    }
    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        valkyrie_physics::camera::add_systems(schedule);
    }
}

fn engine(setup: impl Fn(&mut World) -> Result<()> + Send + Sync + 'static) -> Engine {
    let settings = Settings { threads: 2, ..Settings::default() };
    Engine::start(settings, Arc::new(Rigs(Box::new(setup)))).expect("the test world starts")
}

/// A thing to be followed, turned `yaw` to the left of facing +z.
fn mark(w: &mut World, position: [f64; 3], yaw: f32) -> Result<StableId> {
    let turned = Transform { rotation: Quat::from_rotation_y(yaw).to_array(), ..at(position) };
    let made = w.spawn((turned,))?;
    Ok(w.id(made).expect("alive"))
}

fn rig(w: &mut World, camera: FollowCamera) -> Result<()> {
    w.spawn((Transform::default(), Viewpoint::default(), camera)).map(drop)
}

fn the_rig(e: &Engine) -> Entity {
    let all = e.world().ids().map(|i| entity(e, i));
    all.into_iter().find(|&i| e.world().get::<FollowCamera>(i).is_some()).expect("a camera")
}

fn eye(e: &mut Engine) -> Eye {
    let camera = valkyrie_engine::snapshot(e.world_mut()).expect("a snapshot").camera.expect("an eye");
    Eye { position: camera.position, forward: camera.forward, fov_degrees: camera.fov_degrees }
}

/// What the picture would be drawn from.
struct Eye {
    position: [f64; 3],
    forward: Vec3,
    fov_degrees: f32,
}

/// The angle between where the eye looks and the way to a place, in radians.
fn off(camera: &Eye, place: [f64; 3]) -> f32 {
    let to = Vec3::from_array([0, 1, 2].map(|i| (place[i] - camera.position[i]) as f32));
    camera.forward.dot(to.normalize_or(Vec3::Z)).clamp(-1.0, 1.0).acos()
}

#[test]
fn the_eye_looks_at_what_it_follows_as_wide_as_the_rig_says() {
    let mut e = engine(|w| {
        let target = mark(w, [2.0, 1.0, 3.0], 0.0)?;
        rig(w, FollowCamera { target, pitch: 0.0, height: 0.0, ..FollowCamera::default() })
    });
    e.step(5).unwrap();
    let camera = eye(&mut e);
    assert!(off(&camera, [2.0, 1.0, 3.0]) < 0.01, "it looks {} rad past the target", off(&camera, [2.0, 1.0, 3.0]));
    assert!((camera.position[2] - (3.0 - 4.0)).abs() < 0.05, "4 m behind, on the near side: {:?}", camera.position);
    // 1.05 rad from top to bottom on a 16 by 9 picture.
    assert!((camera.fov_degrees - 91.7).abs() < 0.5, "{}", camera.fov_degrees);
}

#[test]
fn a_chase_camera_swings_behind_the_way_its_target_faces() {
    for (faces, offset) in [(1.2_f32, 0.0_f32), (-2.5, 0.0), (0.4, std::f32::consts::PI)] {
        let mut e = engine(move |w| {
            let target = mark(w, [0.0, 1.0, 0.0], faces)?;
            let camera = FollowCamera { target, turn_with: 4.0, heading_offset: offset, ..FollowCamera::default() };
            rig(w, camera)
        });
        e.step(1).unwrap();
        let ahead = Quat::from_rotation_y(faces + offset) * Vec3::Z;
        let at_first = eye(&mut e);
        assert!(at_first.forward.dot(Vec3::new(ahead.x, 0.0, ahead.z)) > 0.9, "behind at once: {faces}");

        // The target turns round; the camera follows within a second or two, not at once.
        let it = e.world().ids().map(|i| entity(&e, i)).find(|&i| e.world().get::<FollowCamera>(i).is_none()).unwrap();
        e.world_mut().get_mut::<Transform>(it).unwrap().rotation = Quat::from_rotation_y(faces + 3.0).to_array();
        e.step(3).unwrap();
        let turned = Quat::from_rotation_y(faces + 3.0 + offset) * Vec3::Z;
        assert!(eye(&mut e).forward.dot(turned) < 0.0, "not at once");
        e.step(120).unwrap();
        assert!(eye(&mut e).forward.dot(turned) > 0.9, "but in the end");
    }
}

#[test]
fn over_the_shoulder_stands_to_one_side_and_not_in_a_wall() {
    let camera = |wall: bool| {
        let mut e = engine(move |w| {
            let target = mark(w, [0.0, 1.0, 0.0], 0.0)?;
            if wall {
                // To the right of a camera that looks towards +z is -x.
                w.spawn((at([-0.8, 1.0, -2.0]), cube([0.2, 2.0, 5.0])))?;
            }
            rig(w, FollowCamera { target, shoulder: 0.9, pitch: 0.0, height: 0.0, ..FollowCamera::default() })
        });
        e.step(10).unwrap();
        eye(&mut e)
    };
    let open = camera(false);
    assert!((open.position[0] + 0.9).abs() < 0.05, "0.9 m to the right: {:?}", open.position);
    assert!(open.forward.z > 0.99, "and still looking ahead");
    let narrow = camera(true);
    // The wall's face is at -0.6 and the camera keeps 0.25 m from it.
    assert!(narrow.position[0] > -0.36 && narrow.position[0] <= 0.0, "{:?}", narrow.position);
}

#[test]
fn two_fighters_are_both_in_view_from_the_side() {
    let mut e = engine(|w| {
        let target = mark(w, [-1.0, 1.0, 0.0], 0.0)?;
        let second = mark(w, [1.0, 1.0, 0.0], 0.0)?;
        rig(w, FollowCamera { target, second, apart: 1.0, pitch: 0.0, height: 0.0, ..FollowCamera::default() })
    });
    let mut last_side = 0.0;
    for wide in [1.0, 3.0, 8.0] {
        let fighters: Vec<Entity> =
            e.world().ids().map(|i| entity(&e, i)).filter(|&i| e.world().get::<FollowCamera>(i).is_none()).collect();
        for (fighter, x) in fighters.iter().zip([-wide, wide]) {
            e.world_mut().get_mut::<Transform>(*fighter).unwrap().position = [x, 1.0, 0.0];
        }
        // It moves out at `ease_out`, 4 m in a second.
        e.step(240).unwrap();
        let camera = eye(&mut e);
        let half = camera.fov_degrees.to_radians() * 0.5;
        for x in [-wide, wide] {
            assert!(off(&camera, [x, 1.0, 0.0]) < half, "a fighter at {x} is out of view");
        }
        assert!(camera.forward.z.abs() > 0.99, "from the side: {:?}", camera.forward);
        assert!(camera.position[2].abs() >= (2.0 * wide).max(4.0) - 0.1, "far enough: {:?}", camera.position);
        // It never jumps to the other side.
        assert!(last_side == 0.0 || camera.position[2].signum() == last_side, "it crossed over");
        last_side = camera.position[2].signum();
    }
}

#[test]
fn a_shake_and_a_kick_die_away_and_reduced_motion_has_neither() {
    let views = |camera: FollowCamera| {
        let mut e = engine(move |w| {
            let target = mark(w, [0.0, 1.0, 0.0], 0.0)?;
            rig(w, FollowCamera { target, pitch: 0.0, ..camera })
        });
        e.step(2).unwrap();
        let still = eye(&mut e);
        let it = the_rig(&e);
        let state = e.world_mut().get_mut::<FollowCamera>(it).unwrap();
        (state.shake, state.kick) = (0.05, 0.2);
        e.step(1).unwrap();
        let hit = eye(&mut e);
        e.step(1).unwrap();
        let next = eye(&mut e);
        e.step(12).unwrap();
        let fallen = eye(&mut e);
        e.step(240).unwrap();
        let settled = eye(&mut e);
        let left = get::<FollowCamera>(&e, it);
        ([still, hit, next, fallen, settled], (left.shake, left.kick), e.world().state_hash())
    };
    let ([still, hit, next, fallen, settled], left, hash) = views(FollowCamera::default());
    assert!(hit.forward.y > 0.1, "kicked upwards: {:?}", hit.forward);
    assert!(hit.position == still.position, "the eye stays where it was");
    assert!(hit.forward != next.forward && fallen.forward.y < hit.forward.y, "it shakes and falls back");
    assert_eq!((settled.forward, left), (still.forward, (0.0, 0.0)));
    assert_eq!(views(FollowCamera::default()).2, hash, "the same run, the same shake");

    let ([still, hit, ..], ..) = views(FollowCamera { reduced_motion: true, ..FollowCamera::default() });
    assert_eq!(hit.forward, still.forward);
}

#[test]
fn a_shot_moves_between_two_places_by_the_tick_and_keeps_looking() {
    let mut e = engine(|w| {
        let target = mark(w, [0.0, 1.0, 5.0], 0.0)?;
        let shot =
            CameraShot { from: [-4.0, 1.0, 0.0], to: [4.0, 3.0, 0.0], target, seconds: 2.0, ..CameraShot::default() };
        w.spawn((Transform::default(), Viewpoint::default(), shot)).map(drop)
    });
    let mut seen = Vec::new();
    for _ in 0..5 {
        e.step(30).unwrap();
        let camera = eye(&mut e);
        assert!(off(&camera, [0.0, 1.0, 5.0]) < 0.01, "it lost its target from {:?}", camera.position);
        seen.push(camera.position[0]);
    }
    assert!(seen[0] > -4.0 && seen[0] < -2.0, "it starts gently: {seen:?}");
    assert!(seen[1].abs() < 0.2, "half way at one second: {seen:?}");
    assert!((seen[3] - 4.0).abs() < 0.01 && seen[4] == 4.0, "and it stays at the end: {seen:?}");
}

#[test]
fn of_several_eyes_the_one_with_the_highest_priority_is_used() {
    let mut e = engine(|w| {
        w.spawn((at([1.0, 0.0, 0.0]), Viewpoint::default()))?;
        w.spawn((at([2.0, 0.0, 0.0]), Viewpoint { priority: 5, ..Viewpoint::default() }))?;
        w.spawn((at([3.0, 0.0, 0.0]), Viewpoint { priority: 5, ..Viewpoint::default() })).map(drop)
    });
    e.step(1).unwrap();
    assert_eq!(eye(&mut e).position[0], 2.0, "the highest, and of equals the lowest ID");
}

/// A standing person, 1.8 m tall with their middle at `position`.
fn person(w: &mut World, position: [f64; 3]) -> Result<StableId> {
    let body = Character { radius: 0.3, half_height: 0.6, ..Character::default() };
    let made = w.spawn((at(position), body, CharacterControl::default()))?;
    Ok(w.id(made).expect("alive"))
}

#[test]
fn two_fighters_at_arms_length_do_not_block_the_side_view() {
    let mut e = engine(|w| {
        floor(w)?;
        let target = person(w, [-0.4, 0.93, 0.0])?;
        let second = person(w, [0.4, 0.93, 0.0])?;
        rig(w, FollowCamera { target, second, height: 0.0, ..FollowCamera::default() })
    });
    e.step(30).unwrap();
    let length = get::<FollowCamera>(&e, the_rig(&e)).length;
    assert!(length > 3.9, "the eye stands back past both of them: {length}");
}

#[test]
fn what_hangs_on_a_parent_is_followed_where_it_is() {
    let mut e = engine(|w| {
        let body = w.spawn((at([100.0, 0.0, 50.0]),))?;
        let parent = w.id(body).expect("alive");
        let head = w.spawn((at([0.0, 1.0, 0.0]), Parent { entity: parent }))?;
        let target = w.id(head).expect("alive");
        w.spawn((Transform::default(), Viewpoint::default(), CameraShot { target, ..CameraShot::default() }))?;
        rig(w, FollowCamera { target, pitch: 0.0, height: 0.0, ..FollowCamera::default() })
    });
    e.step(2).unwrap();
    let it = the_rig(&e);
    assert_eq!(get::<FollowCamera>(&e, it).looking_at, [100.0, 1.0, 50.0]);
    let shot = e.world().ids().map(|i| entity(&e, i)).find(|&i| e.world().get::<CameraShot>(i).is_some()).unwrap();
    let ahead = Quat::from_array(get::<Transform>(&e, shot).rotation) * Vec3::NEG_Z;
    assert!(ahead.z > 0.3 && ahead.x > 0.8, "the shot looks towards (100, 1, 50): {ahead:?}");
}

#[test]
fn a_rig_that_cannot_be_worked_out_is_an_error() {
    type Spoil = fn(&mut World, Entity);
    let cases: [(&str, Spoil); 4] = [
        ("follows itself", |w, it| {
            let id = w.id(it).unwrap();
            w.get_mut::<FollowCamera>(it).unwrap().target = id;
        }),
        ("keeps itself in view", |w, it| {
            let id = w.id(it).unwrap();
            w.get_mut::<FollowCamera>(it).unwrap().second = id;
        }),
        ("a number that is not one", |w, it| w.get_mut::<FollowCamera>(it).unwrap().pitch = f32::NAN),
        ("has a parent", |w, it| {
            let other = w.spawn((at([0.0; 3]),)).unwrap();
            let entity = w.id(other).unwrap();
            w.insert(it, Parent { entity }).unwrap();
        }),
    ];
    for (name, spoil) in cases {
        let mut e = engine(|w| {
            let target = mark(w, [0.0, 1.0, 0.0], 0.0)?;
            rig(w, FollowCamera { target, ..FollowCamera::default() })
        });
        e.step(1).unwrap();
        let it = the_rig(&e);
        spoil(e.world_mut(), it);
        let error = e.step(1).expect_err(name);
        assert_eq!(error.code(), "physics.bad_camera", "{name}: {error}");
    }
}

#[test]
fn a_wide_rig_that_moves_fast_stays_wide() {
    let mut e = engine(|w| {
        let target = mark(w, [0.0, 1.0, 0.0], 0.0)?;
        rig(w, FollowCamera { target, field_of_view: 2.8, widening: 1.0, ..FollowCamera::default() })
    });
    e.step(1).unwrap();
    let fighter = e.world().ids().map(|i| entity(&e, i)).find(|&i| e.world().get::<FollowCamera>(i).is_none()).unwrap();
    for tick in 1..4 {
        e.world_mut().get_mut::<Transform>(fighter).unwrap().position = [0.0, 1.0, f64::from(tick)];
        e.step(1).unwrap();
    }
    let fov = eye(&mut e).fov_degrees;
    assert!(fov > 160.0, "{fov}");
}

/// Chases, watches two from the side and runs a shot, among walls, and says the state at each tick.
fn rigs_run(threads: usize) -> Vec<u64> {
    let settings = Settings { threads, ..Settings::default() };
    let setup: Setup = Box::new(|w| {
        floor(w)?;
        for x in [-6.0, 6.0] {
            w.spawn((at([x, 2.0, -3.0]), cube([0.5, 2.0, 4.0])))?;
        }
        let target = person(w, [-1.0, 0.93, 0.0])?;
        let second = person(w, [1.0, 0.93, 0.0])?;
        rig(w, FollowCamera { target, turn_with: 2.0, follow: 5.0, widening: 0.02, ..FollowCamera::default() })?;
        rig(w, FollowCamera { target, second, shake: 0.1, kick: 0.2, ..FollowCamera::default() })?;
        let shot =
            CameraShot { from: [-4.0, 2.0, 5.0], to: [4.0, 3.0, 5.0], target, seconds: 3.0, ..Default::default() };
        w.spawn((Transform::default(), Viewpoint::default(), shot)).map(drop)
    });
    let mut e = Engine::start(settings, Arc::new(Rigs(setup))).expect("the test world starts");
    let walkers: Vec<Entity> =
        e.world().ids().map(|i| entity(&e, i)).filter(|&i| e.world().get::<Character>(i).is_some()).collect();
    (0..240)
        .map(|tick| {
            let way = if tick < 120 { [-3.0, 0.0, -1.0] } else { [2.0, 0.0, 1.5] };
            e.world_mut().get_mut::<CharacterControl>(walkers[0]).unwrap().walk = way;
            e.step(1).unwrap();
            e.world().state_hash()
        })
        .collect()
}

#[test]
fn every_tick_of_the_rigs_is_the_same_on_one_thread_and_on_eight() {
    let one = rigs_run(1);
    assert_eq!(one, rigs_run(8));
    assert!(one.windows(2).any(|pair| pair[0] != pair[1]), "something happened");
}

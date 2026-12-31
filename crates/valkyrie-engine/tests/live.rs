//! Copying out what to draw, and running a game beside whoever draws it.

use std::sync::Arc;
use std::time::{Duration, Instant};
use valkyrie_ecs::{Query, Schedule, World};
use valkyrie_engine::{Engine, Game, Live, Model, Settings, Viewpoint, snapshot};
use valkyrie_render::Shape;
use valkyrie_scene::Transform;

/// A ball that goes 1 m east every tick, a box, and an eye. Panics at `break_at`.
struct Rolling {
    break_at: u64,
}

impl Game for Rolling {
    fn name(&self) -> &str {
        "rolling"
    }

    fn register(&self, _: &mut World) -> valkyrie_core::Result<()> {
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        let break_at = self.break_at;
        schedule.add("roll", move |mut balls: Query<(&mut Transform, &Model)>, time: valkyrie_ecs::Time| {
            assert!(time.tick.0 != break_at, "broken on purpose");
            balls.for_each_page(|(mut places, models)| {
                for (place, model) in places.iter_mut().zip(models) {
                    if model.shape == 1 {
                        place.position[0] += 1.0;
                    }
                }
            });
        });
    }
}

fn engine(break_at: u64) -> Engine {
    let mut engine = Engine::start(Settings::default(), Arc::new(Rolling { break_at })).unwrap();
    let world = engine.world_mut();
    let eye = Transform { position: [0.0, 2.0, 10.0], ..Transform::default() };
    world.spawn((eye, Viewpoint { fov_degrees: 90.0, ..Viewpoint::default() })).unwrap();
    world.spawn((Transform::default(), Model { shape: 1, size: [2.0; 3], colour: [1.0, 0.0, 0.0] })).unwrap();
    world.spawn((Transform { scale: [3.0, 1.0, 1.0], ..Transform::default() }, Model::default())).unwrap();
    engine
}

#[test]
fn a_snapshot_holds_what_to_draw_in_the_order_of_the_ids() {
    let mut engine = engine(u64::MAX);
    engine.step(2).unwrap();
    let before = engine.world().state_hash();
    let picture = snapshot(engine.world_mut()).unwrap();
    assert_eq!(engine.world().state_hash(), before);
    assert_eq!(picture.tick, 2);
    assert!(picture.things.windows(2).all(|w| w[0].id < w[1].id));
    let ball = picture.things.iter().find(|t| t.shape == Shape::Ball).unwrap();
    assert_eq!((ball.position, ball.scale.to_array()), ([2.0, 0.0, 0.0], [2.0; 3]));
    let box_ = picture.things.iter().find(|t| t.shape == Shape::Box).unwrap();
    assert_eq!(box_.scale.to_array(), [3.0, 1.0, 1.0]);
    let camera = picture.camera.unwrap();
    assert_eq!((camera.position, camera.fov_degrees), ([0.0, 2.0, 10.0], 90.0));
    assert!(camera.forward.distance(valkyrie_core::Vec3::NEG_Z) < 1e-6);
}

fn wait<T>(what: &str, mut until: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(done) = until() {
            return done;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "{what} did not happen");
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn a_running_game_ticks_at_its_rate_and_takes_changes_between_ticks() {
    let started = Instant::now();
    let live = Live::start(engine(u64::MAX), 100).unwrap();
    let (sender, due) = std::sync::mpsc::channel();
    wait("a tick", || live.blend());
    live.send(move |engine, at| {
        sender.send((at, engine.world().clock().tick().0)).unwrap();
    });
    let (due, tick) = due.recv_timeout(Duration::from_secs(10)).unwrap();
    // The picture of that tick is shown once time has passed its due moment.
    let blend = wait("the change to show", || live.blend().filter(|b| b.shown >= due));
    assert!(blend.newer.tick > tick);
    assert!(blend.older.tick + 1 >= blend.newer.tick);
    wait("30 ticks", || (live.pace().0.ticks >= 30).then_some(()));
    // Never faster than asked. A busy PC may be slower, and then says how much.
    let (pace, failed) = live.pace();
    assert!(failed.is_none());
    assert!(pace.ticks as f64 <= started.elapsed().as_secs_f64() * 100.0 + 1.0, "{pace:?}");
    let (engine, _) = live.stop();
    assert!(engine.world().clock().tick().0 >= pace.ticks);
}

#[test]
fn a_tick_that_fails_ends_the_run_and_says_why() {
    let live = Live::start(engine(3), 200).unwrap();
    let failed = wait("the failure", || live.pace().1);
    assert_eq!(failed.code(), "engine.system_panicked");
    let (_, again) = live.stop();
    assert_eq!(again.unwrap().code(), "engine.system_panicked");
}

//! The engine as a game drives it.

use std::sync::Arc;
use valkyrie_ecs::{Component, Query, Schedule, Text, World};
use valkyrie_engine::{Empty, Engine, Game, InStage, Mode, SceneSource, Settings, Stage};

/// Counts up once per tick.
#[derive(Component, Clone, Copy, Default)]
struct Counter {
    /// Ticks seen, then doubled.
    #[field(units = "1")]
    value: u64,
}

struct Counting;

impl Game for Counting {
    fn name(&self) -> &str {
        "counting"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Counter>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        // Added in the "wrong" order: the stages decide.
        schedule
            .add("double", |mut q: Query<&mut Counter>| {
                q.for_each_page(|mut p| p.iter_mut().for_each(|c| c.value *= 2));
            })
            .in_stage(Stage::PostPhysics);
        schedule
            .add("count", |mut q: Query<&mut Counter>| {
                q.for_each_page(|mut p| p.iter_mut().for_each(|c| c.value += 1));
            })
            .in_stage(Stage::Game);
    }
}

const SCENE: &str = "valk 1\n\nentity 0000000000000001\n\n  Counter.value = 0\n\n";

fn counting() -> Engine {
    let scene = SceneSource { name: "a.valk".into(), text: SCENE.into(), ..Default::default() };
    Engine::start(Settings { scene: Some(scene), ..Default::default() }, Arc::new(Counting)).unwrap()
}

fn value(world: &World) -> u64 {
    world.column_values("Counter", "value").unwrap()[0].1.as_f64().unwrap() as u64
}

#[test]
fn an_empty_world_runs_ten_thousand_ticks() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Empty)).unwrap();
    engine.step(10_000).unwrap();
    assert_eq!(engine.world().clock().tick().0, 10_000);
    let (world, failed) = engine.shutdown();
    assert!(failed.is_none() && world.is_empty());
}

#[test]
fn stages_order_systems_and_forks_go_on_alike() {
    let mut engine = counting();
    engine.step(3).unwrap();
    assert_eq!(value(engine.world()), 14);
    let mut fork = engine.fork().unwrap();
    assert_eq!(fork.world().state_hash(), engine.world().state_hash());
    engine.step(5).unwrap();
    fork.step(5).unwrap();
    assert_eq!(fork.world().state_hash(), engine.world().state_hash());
}

#[test]
fn readers_see_only_finished_ticks() {
    let mut engine = counting();
    let reader = engine.reader();
    let before = reader.latest();
    engine.step(1).unwrap();
    assert_eq!((before.tick, value(&before.world)), (0, 0));
    assert_eq!((reader.latest().tick, value(&reader.latest().world)), (1, 2));
}

#[test]
fn the_window_mode_is_there_on_windows_only() {
    let settings = Settings { mode: Mode::Window, ..Default::default() };
    let started = Engine::start(settings, Arc::new(Empty));
    match cfg!(windows) {
        true => assert!(started.is_ok()),
        false => assert_eq!(started.err().unwrap().code(), "engine.no_such_mode"),
    }
}

#[test]
fn run_until_stops_when_told() {
    let mut engine = counting();
    assert_eq!(engine.run_until(100, |w| value(w) >= 6).unwrap(), (2, true));
}

#[cfg(windows)]
#[test]
fn a_pipe_carries_lines_both_ways() {
    use std::io::{BufRead, BufReader, Write};
    let name = format!("test-{}", std::process::id());
    let mut listener = valkyrie_engine::pipe::Listener::bind(&name).unwrap();
    assert_eq!(valkyrie_engine::pipe::Listener::bind(&name).err().unwrap().code(), "engine.pipe_taken");
    let server = std::thread::spawn(move || {
        let pipe = listener.accept().unwrap();
        let mut line = String::new();
        BufReader::new(&pipe).read_line(&mut line).unwrap();
        (&pipe).write_all(format!("got {line}").as_bytes()).unwrap();
    });
    let client = valkyrie_engine::pipe::connect(&name).unwrap();
    (&client).write_all(b"ping\n").unwrap();
    let mut answer = String::new();
    BufReader::new(&client).read_line(&mut answer).unwrap();
    server.join().unwrap();
    assert_eq!(answer, "got ping\n");
}

struct Panics;

impl Game for Panics {
    fn name(&self) -> &str {
        "panics"
    }

    fn register(&self, _: &mut World) -> valkyrie_core::Result<()> {
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        schedule.add("boom", || panic!("on purpose")).in_stage(Stage::Game);
    }
}

#[test]
fn a_panicking_system_is_an_error_not_a_crash() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Panics)).unwrap();
    let error = engine.tick().unwrap_err();
    assert_eq!(error.code(), "engine.system_panicked");
    assert!(error.message().contains("on purpose"), "{}", error.message());
    assert_eq!(engine.tick().unwrap_err().code(), "engine.stopped");
}

#[cfg(windows)]
#[test]
fn a_client_that_leaves_at_once_does_not_end_the_listener() {
    use std::io::{BufRead, BufReader, Write};
    let name = format!("test-leave-{}", std::process::id());
    let mut listener = valkyrie_engine::pipe::Listener::bind(&name).unwrap();
    // Gone before anyone waits for it.
    drop(valkyrie_engine::pipe::connect(&name).unwrap());
    let other = name.clone();
    let client = std::thread::spawn(move || {
        let client = valkyrie_engine::pipe::connect(&other).unwrap();
        (&client).write_all(b"still there\n").unwrap();
        let mut answer = String::new();
        BufReader::new(&client).read_line(&mut answer).unwrap();
        answer
    });
    // Connections that already ended may be handed out; the one that speaks must arrive.
    loop {
        let pipe = listener.accept().expect("the listener goes on");
        let mut line = String::new();
        if BufReader::new(&pipe).read_line(&mut line).unwrap_or(0) > 0 {
            (&pipe).write_all(line.as_bytes()).unwrap();
            break;
        }
    }
    assert_eq!(client.join().unwrap(), "still there\n");
}

/// Counts, then fails later in the same tick.
struct HalfWay;

impl Game for HalfWay {
    fn name(&self) -> &str {
        "half-way"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        Counting.register(world)
    }

    fn systems(&self, schedule: &mut Schedule) {
        Counting.systems(schedule);
        schedule.add("boom", || panic!("on purpose")).in_stage(Stage::Animation);
    }
}

#[test]
fn readers_keep_the_last_whole_tick_after_a_failed_one() {
    let scene = SceneSource { name: "a.valk".into(), text: SCENE.into(), ..Default::default() };
    let mut engine = Engine::start(Settings { scene: Some(scene), ..Default::default() }, Arc::new(HalfWay)).unwrap();
    let reader = engine.reader();
    engine.tick().unwrap_err();
    assert_eq!(value(engine.world()), 2, "the World itself is half way");
    assert_eq!(value(&reader.latest().world), 0);
}

#[test]
fn a_reader_asked_for_after_a_failure_does_not_see_half_a_tick() {
    let scene = SceneSource { name: "a.valk".into(), text: SCENE.into(), ..Default::default() };
    let mut engine = Engine::start(Settings { scene: Some(scene), ..Default::default() }, Arc::new(HalfWay)).unwrap();
    engine.tick().unwrap_err();
    let seen = engine.reader().latest();
    assert!(seen.world.is_empty() || value(&seen.world) == 0);
}

/// Text written anew every tick.
#[derive(Component, Clone, Copy, Default)]
struct Label {
    /// The text.
    text: Text,
}

struct Relabel;

impl Game for Relabel {
    fn name(&self) -> &str {
        "relabel"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Label>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        schedule.add_exclusive("relabel", |world| {
            let tick = world.clock().tick().0;
            let text = world.stores_mut().add_text(&format!("tick {tick}"));
            world.query::<&mut Label>()?.for_each_page(|mut labels| labels.iter_mut().for_each(|l| l.text = text));
            Ok(())
        });
    }
}

#[test]
fn text_nothing_points_to_is_freed_as_the_engine_runs() {
    let mut engine = Engine::start(Settings::default(), Arc::new(Relabel)).expect("starts");
    let entity = engine.world_mut().spawn((Label::default(),)).expect("spawns");
    let mut replay = engine.fork().expect("forks");
    engine.step(1000).expect("runs");
    assert!(engine.world().stores().len() <= 120, "{} texts are kept", engine.world().stores().len());
    // The text in use is still there, and freeing changes nothing that can be compared.
    let kept = engine.world().get::<Label>(entity).expect("labelled").text;
    assert!(engine.world().stores().text(kept).is_some_and(|t| t.starts_with("tick ")));
    replay.step(1000).expect("runs");
    assert_eq!(replay.world().state_hash(), engine.world().state_hash());
}

#[cfg(windows)]
#[test]
fn a_picture_is_taken_of_the_world_as_it_is() {
    use valkyrie_core::{Drawing, Mark};
    use valkyrie_engine::{Model, Shot};
    use valkyrie_scene::Transform;

    let settings = Settings { mode: Mode::Offscreen, ..Default::default() };
    let mut engine = Engine::start(settings, Arc::new(Empty)).unwrap();
    // Nothing yet: sky.
    let empty = engine.capture(&Shot::default()).unwrap();
    assert!(empty.things.is_empty() && empty.capture.ids.iter().all(|&i| i == 0));
    let floor = (Transform::default(), Model { size: [20.0, 0.2, 20.0], ..Model::default() });
    engine.world_mut().spawn(floor).unwrap();
    let post = (Transform { position: [0.0, 1.0, 0.0], ..Transform::default() }, Model::default());
    let post = engine.world_mut().spawn(post).unwrap();
    engine.tick().unwrap();
    let hash = engine.world().state_hash();
    // No viewpoint: looked at from the south and above, with everything in view.
    let photo = engine.capture(&Shot { size: [320, 180], ..Shot::default() }).unwrap();
    assert_eq!(engine.world().state_hash(), hash);
    assert_eq!((photo.tick, photo.things.len(), photo.capture.image.width), (1, 2, 320));
    assert!(photo.camera.position[2] > 5.0 && photo.camera.position[1] > 5.0);
    let (instance, distance) = photo.capture.at(160, 80).expect("the post or the floor");
    let at = photo.camera.point([320, 180], [160, 80], distance);
    assert!(at[0].abs() < 0.6 && at[2].abs() < 1.5, "{at:?}");
    let posts = photo.capture.ids.iter().filter(|&&i| i != 0 && photo.things[i as usize - 1].1[1] == 1.0).count();
    assert!(posts > 20 && instance < 2, "{posts}");
    assert!(photo.things.len() == 2 && engine.world().get::<Model>(post).is_some());

    // A patch across the floor is in the picture and is no thing of the World.
    let mark =
        Mark::Patch { from: [-4.0, 0.1, 3.0], to: [4.0, 0.1, 3.0], normal: [0.0, 1.0, 0.0], width: 2.0, cover: 1.0 };
    engine.world_mut().draw(Drawing { mark, colour: [0.0; 3], ticks: 60 });
    let marked = engine.capture(&Shot { size: [320, 180], ..Shot::default() }).unwrap();
    assert_eq!(marked.things, photo.things);
    let named = |ids: &[u32]| ids.iter().filter(|&&i| i != 0).count();
    assert!(marked.capture.ids.iter().all(|&i| i <= 2));
    assert!(named(&marked.capture.ids) + 100 < named(&photo.capture.ids));
}

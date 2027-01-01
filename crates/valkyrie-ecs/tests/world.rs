//! The World's promises: a million random changes agree with a simple map, snapshots come back
//! exactly, and the hash does not depend on the order of rows.

mod common;

use common::*;
use std::collections::BTreeMap;
use std::time::Instant;
use valkyrie_core::{Rng, StableId};
use valkyrie_ecs::{
    Commands, Component, Entity, EventReader, EventWriter, Events, Log, PAGE_ROWS, Query, Schedule, Value, World,
};

#[derive(Clone, Default, PartialEq, Debug)]
struct Plain {
    position: Option<f32>,
    health: Option<i32>,
    burning: bool,
}

fn check(world: &World, model: &BTreeMap<StableId, (Entity, Plain)>) {
    assert_eq!(world.len(), model.len());
    for (id, (entity, plain)) in model {
        assert_eq!(world.entity(*id), Some(*entity));
        assert_eq!(world.id(*entity), Some(*id));
        assert_eq!(world.get::<Position>(*entity).map(|p| p.at[0]), plain.position, "{id}");
        assert_eq!(world.get::<Health>(*entity).map(|h| h.points), plain.health, "{id}");
        assert_eq!(world.get::<Burning>(*entity).is_some(), plain.burning, "{id}");
    }
}

#[test]
fn a_million_random_operations_match_a_simple_map() {
    let mut rng = Rng::from_seed(9);
    let mut world = World::new(1);
    let mut model: BTreeMap<StableId, (Entity, Plain)> = BTreeMap::new();
    let mut living: Vec<StableId> = Vec::new();
    let mut gone: Vec<Entity> = Vec::new();

    for step in 0..1_000_000u32 {
        // More spawning at first, so that several pages fill and empty again.
        let spawn_share = if step % 200_000 < 100_000 { 30 } else { 8 };
        let choice = rng.range_u32(0, 100);
        if living.is_empty() || choice < spawn_share {
            let plain = Plain {
                position: Some(rng.range_u32(0, 1000) as f32),
                health: (rng.next_u32() & 1 == 0).then(|| rng.range_u32(0, 100) as i32),
                burning: false,
            };
            let entity = world.spawn((Position { at: [plain.position.unwrap(), 0.0, 0.0] },)).unwrap();
            if let Some(points) = plain.health {
                world.insert(entity, Health { points }).unwrap();
            }
            let id = world.id(entity).unwrap();
            model.insert(id, (entity, plain));
            living.push(id);
            continue;
        }
        let index = rng.range_u32(0, living.len() as u32) as usize;
        let id = living[index];
        let (entity, plain) = model.get_mut(&id).unwrap();
        let entity = *entity;
        match rng.range_u32(0, 7) {
            0 => {
                assert!(world.despawn(entity));
                model.remove(&id);
                living.swap_remove(index);
                gone.push(entity);
            }
            1 => {
                world.insert(entity, Burning).unwrap();
                plain.burning = true;
            }
            2 => {
                assert_eq!(world.remove::<Burning>(entity), plain.burning);
                plain.burning = false;
            }
            3 => {
                let points = rng.range_u32(0, 100) as i32;
                world.insert(entity, Health { points }).unwrap();
                plain.health = Some(points);
            }
            4 => {
                assert_eq!(world.remove::<Health>(entity), plain.health.is_some());
                plain.health = None;
            }
            5 => {
                let value = rng.range_u32(0, 1000) as f32;
                if let Some(position) = world.get_mut::<Position>(entity) {
                    position.at[0] = value;
                    plain.position = Some(value);
                }
            }
            _ => {
                if let Some(old) = gone.last() {
                    assert!(!world.despawn(*old), "a handle to something gone must stay dead");
                }
            }
        }
        if step % 100_000 == 0 {
            check(&world, &model);
        }
    }
    check(&world, &model);
    assert!(model.len() > PAGE_ROWS, "the test must cross page boundaries, had {}", model.len());
}

#[test]
fn the_hash_ignores_row_order_and_notices_every_value() {
    let make = |order: &[u64]| {
        let mut world = World::new(3);
        for &n in order {
            world.spawn_with_id(StableId::new(n), (Position { at: [n as f32, 0.0, 0.0] }, Health::default())).unwrap();
        }
        world
    };
    let mut a = make(&[1, 2, 3, 4]);
    let b = make(&[4, 2, 1, 3]);
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.first_difference(&b), None);

    let two = a.entity(StableId::new(2)).unwrap();
    a.get_mut::<Health>(two).unwrap().points = 99;
    assert_ne!(a.state_hash(), b.state_hash());
    let difference = a.first_difference(&b).unwrap();
    assert_eq!(difference.entity, Some(StableId::new(2)));
    assert_eq!(difference.what, "Health.points");
    assert_eq!((difference.left.as_str(), difference.right.as_str()), ("99", "100"));

    // -0 and 0 are one value.
    a.get_mut::<Health>(two).unwrap().points = 100;
    let one = a.entity(StableId::new(1)).unwrap();
    a.get_mut::<Position>(one).unwrap().at[1] = -0.0;
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.first_difference(&b), None);

    a.insert(one, Burning).unwrap();
    assert_eq!(a.first_difference(&b).unwrap().what, "components");
    a.despawn(one);
    assert_eq!(a.first_difference(&b).unwrap().what, "entity");
}

#[test]
fn restore_brings_back_everything_including_handles() {
    let mut world = World::new(4);
    let mut entities = Vec::new();
    for i in 0..3000 {
        entities.push(world.spawn((Position { at: [i as f32; 3] }, Label::default())).unwrap());
    }
    world.set_field(entities[5], "Label", "name", &Value::Text("five".into())).unwrap();
    let hash = world.state_hash();
    let snapshot = world.snapshot();
    let spawned_after = world.spawn((Position::default(),)).unwrap();
    let id_after = world.id(spawned_after).unwrap();

    world.despawn(entities[5]);
    world.get_mut::<Position>(entities[7]).unwrap().at = [9.0; 3];
    world.set_field(entities[8], "Label", "name", &Value::Text("eight".into())).unwrap();
    world.stream("x").next_u64();
    assert_ne!(world.state_hash(), hash);

    world.restore(&snapshot);
    assert_eq!(world.state_hash(), hash);
    assert!(!world.is_alive(spawned_after));
    assert_eq!(world.get::<Position>(entities[7]).unwrap().at, [7.0; 3]);
    assert_eq!(world.field(entities[5], "Label", "name").unwrap(), Value::Text("five".into()));
    // The counter went back too, so the same ID comes again.
    let again = world.spawn((Position::default(),)).unwrap();
    assert_eq!(world.id(again), Some(id_after));
    // The snapshot itself was not touched by what happened since.
    world.restore(&snapshot);
    assert_eq!(world.state_hash(), hash);
}

#[test]
fn a_hundred_thousand_entities_restore_in_under_50_ms() {
    let mut world = World::new(5);
    for i in 0..100_000 {
        world.spawn((Position { at: [i as f32; 3] }, Velocity::default(), Health::default())).unwrap();
    }
    let snapshot = world.snapshot();
    let entities: Vec<Entity> = world.ids().take(1000).map(|id| world.entity(id).unwrap()).collect();
    for entity in entities {
        world.despawn(entity);
    }
    // The fastest of three: this test shares the processor with the others.
    let fastest = (0..3)
        .map(|_| {
            let start = Instant::now();
            world.restore(&snapshot);
            start.elapsed()
        })
        .min()
        .unwrap();
    assert_eq!(world.len(), 100_000);
    println!("restore: {fastest:?}");
    assert!(fastest.as_millis() < 50, "{fastest:?}");
}

#[test]
fn text_and_lists_are_compared_by_content_and_freed_when_unused() {
    let make = |filler: u32| {
        let mut world = World::new(6);
        // Takes up handles, so that equal content gets different ones.
        for i in 0..filler {
            world.stores_mut().add_text(&format!("unused {i}"));
        }
        let it = world.spawn_with_id(StableId::new(1), (Label::default(),)).unwrap();
        world.set_field(it, "Label", "name", &Value::Text("car".into())).unwrap();
        let notes = Value::List(vec![Value::UInt(3), Value::UInt(4)]);
        world.set_field(it, "Label", "notes", &notes).unwrap();
        (world, it)
    };
    let (mut a, it) = make(0);
    let (b, _) = make(5);
    assert_eq!(a.state_hash(), b.state_hash());

    let before = a.stores().len();
    a.set_field(it, "Label", "name", &Value::Text("van".into())).unwrap();
    assert_ne!(a.state_hash(), b.state_hash());
    assert_eq!(a.stores().len(), before + 1, "the old text is still there");
    assert_eq!(a.collect_garbage(), 1);
    assert_eq!(a.field(it, "Label", "name").unwrap(), Value::Text("van".into()));
    assert_eq!(a.field(it, "Label", "notes").unwrap(), Value::List(vec![Value::UInt(3), Value::UInt(4)]));
}

#[test]
fn access_by_name_checks_names_types_and_ranges() {
    let mut world = World::new(7);
    world.register::<Position>().unwrap();
    world.register::<Velocity>().unwrap();
    let it = world.spawn((Health::default(),)).unwrap();

    assert!(world.add_named(it, "Velocity").unwrap());
    assert!(!world.add_named(it, "Velocity").unwrap());
    assert_eq!(world.components_of(it), ["Health", "Velocity"]);
    let by = Value::List(vec![Value::F64(1.5), Value::Int(2), Value::F32(3.0)]);
    world.set_field(it, "Velocity", "by", &by).unwrap();
    assert_eq!(world.get::<Velocity>(it).unwrap().by, [1.5, 2.0, 3.0]);

    let code = |r: valkyrie_core::Result| r.unwrap_err().code();
    let fast = Value::List(vec![Value::F32(101.0), Value::F32(0.0), Value::F32(0.0)]);
    assert_eq!(code(world.set_field(it, "Velocity", "by", &fast)), "ecs.out_of_range");
    assert_eq!(code(world.set_field(it, "Health", "points", &Value::Int(-1))), "ecs.out_of_range");
    assert_eq!(code(world.set_field(it, "Health", "points", &Value::Text("9".into()))), "ecs.wrong_type");
    assert_eq!(code(world.set_field(it, "Helth", "points", &Value::Int(1))), "ecs.unknown_component");
    let error = world.set_field(it, "Health", "point", &Value::Int(1)).unwrap_err();
    assert!(error.fix().contains("points"), "{error}");
    assert_eq!(code(world.set_field(it, "Position", "at", &by)), "ecs.no_such_component");
    assert_eq!(world.get::<Health>(it).unwrap().points, 100, "a refused write changes nothing");

    assert_eq!(world.ids_with(&["Health", "Velocity"]).unwrap(), [world.id(it).unwrap()]);
    assert!(world.ids_with(&["Position"]).unwrap().is_empty());
    assert!(world.remove_named(it, "Velocity").unwrap());
    assert!(!world.remove_named(it, "Velocity").unwrap());
}

#[test]
fn the_schema_has_every_component_with_units_and_docs() {
    let mut world = World::new(8);
    world.register::<Velocity>().unwrap();
    world.register::<Health>().unwrap();
    world.register::<Label>().unwrap();
    world.register::<Burning>().unwrap();
    let schema: serde_json::Value = serde_json::from_str(&world.registry().schema()).unwrap();
    let components = schema["components"].as_object().unwrap();
    assert_eq!(components.keys().collect::<Vec<_>>(), ["Burning", "Health", "Label", "Velocity"]);
    let by = &components["Velocity"]["properties"]["by"];
    assert_eq!(by["x-units"], "m/s");
    assert_eq!(by["items"]["maximum"], 100.0);
    assert_eq!(by["default"], serde_json::json!([0.0, 0.0, 0.0]));
    assert_eq!(by["description"], "Metres per second.");
    assert_eq!(components["Health"]["properties"]["points"]["default"], 100);
    assert_eq!(components["Label"]["x-version"], 2);
    for (name, component) in components {
        assert!(!component["description"].as_str().unwrap().is_empty(), "{name}");
    }
}

#[test]
fn ids_are_unique_and_two_types_cannot_share_a_name() {
    /// Another type with a taken name.
    #[derive(valkyrie_ecs::Component, Clone, Copy, Default)]
    #[component(name = "Health")]
    struct Impostor;

    let mut world = World::new(9);
    world.spawn_with_id(StableId::new(1), (Health::default(),)).unwrap();
    let twice = world.spawn_with_id(StableId::new(1), (Health::default(),)).unwrap_err();
    assert_eq!((twice.code(), twice.entity()), ("ecs.duplicate_id", Some(StableId::new(1))));
    assert_eq!(world.spawn_with_id(StableId::NONE, ()).unwrap_err().code(), "ecs.no_id");
    assert_eq!(world.register::<Impostor>().unwrap_err().code(), "ecs.duplicate_component");
    assert_eq!(world.spawn((Burning, Burning)).unwrap_err().code(), "ecs.component_twice");
}

/// The hash is kept per page and component until something writes there. A write that did not
/// clear it would show here: one world is hashed all the time, its twin only at the end.
#[test]
fn the_kept_page_hashes_never_go_stale() {
    let run = |hash_often: bool| {
        let mut rng = Rng::from_seed(21);
        let mut world = World::new(2);
        let mut living: Vec<Entity> = (0..3000).map(|_| world.spawn((Position::default(),)).unwrap()).collect();
        for step in 0..20_000 {
            let index = rng.range_u32(0, living.len() as u32) as usize;
            let entity = living[index];
            let number = rng.range_u32(0, 1000);
            match rng.range_u32(0, 7) {
                0 => {
                    world.despawn(entity);
                    living[index] = world.spawn((Position::default(), Health::default())).unwrap();
                }
                1 => drop(world.insert(entity, Burning).unwrap()),
                2 => drop(world.remove::<Burning>(entity)),
                3 => drop(world.insert(entity, Health { points: number as i32 }).unwrap()),
                4 => world.get_mut::<Position>(entity).unwrap().at[0] = number as f32,
                5 => drop(world.set_field(entity, "Position", "at", &Value::List(vec![Value::UInt(1); 3]))),
                _ => world.query::<&mut Position>().unwrap().for_each_page(|mut page| {
                    if number < 5 {
                        page[0].at[1] += 1.0;
                    }
                }),
            }
            if hash_often && step % 97 == 0 {
                world.state_hash();
            }
        }
        world.state_hash()
    };
    assert_eq!(run(true), run(false));
}

#[derive(Clone)]
struct Cache;

impl valkyrie_ecs::Resource for Cache {
    const NAME: &'static str = "Cache";
    fn hash(&self, _: &mut valkyrie_ecs::Hasher64) {}
}

#[derive(Clone)]
struct Score(u64);

impl valkyrie_ecs::Resource for Score {
    const NAME: &'static str = "Score";
    fn hash(&self, hasher: &mut valkyrie_ecs::Hasher64) {
        hasher.write_u64(self.0);
    }
}

#[derive(Clone)]
struct Wind(u64);

impl valkyrie_ecs::Resource for Wind {
    const NAME: &'static str = "Wind";
    fn hash(&self, hasher: &mut valkyrie_ecs::Hasher64) {
        hasher.write_u64(self.0);
    }
}

/// A cache made after a snapshot must not make the restored World differ, and neither must the
/// order in which resources were inserted.
#[test]
fn only_resources_with_state_count() {
    let mut world = World::new(1);
    let before = world.snapshot();
    let hash = world.state_hash();
    world.insert_resource(Cache);
    world.insert_resource(Events::<u32>::default());
    assert_eq!(world.state_hash(), hash);
    world.restore(&before);
    assert_eq!(world.state_hash(), hash);

    let mut a = World::new(1);
    a.insert_resource(Score(1));
    a.insert_resource(Wind(2));
    let mut b = World::new(1);
    b.insert_resource(Wind(2));
    b.insert_resource(Cache);
    b.insert_resource(Score(1));
    assert_eq!(a.state_hash(), b.state_hash());
    assert_eq!(a.first_difference(&b), None);
    b.insert_resource(Score(2));
    assert_eq!(a.first_difference(&b).unwrap().what, "resource Score");
    b.insert_resource(Score(1));
    *b.clock_mut() = valkyrie_core::Clock::new(30).unwrap();
    assert_eq!(a.first_difference(&b).unwrap().what, "tick rate");
    assert_ne!(a.state_hash(), b.state_hash());
}

#[test]
fn one_failing_command_does_not_drop_the_rest() {
    fn work(mut commands: Commands) {
        commands.spawn_with_id(StableId::new(1), (Position::default(),));
        commands.spawn_with_id(StableId::new(2), (Position::default(),));
    }
    fn more(mut commands: Commands) {
        commands.spawn_with_id(StableId::new(3), (Position::default(),));
    }
    let mut world = World::new(1);
    world.spawn_with_id(StableId::new(1), (Position::default(),)).unwrap();
    let mut schedule = Schedule::new();
    schedule.add("work", work);
    schedule.add("more", more).after("work");
    let error = schedule.run(&mut world).unwrap_err();
    assert_eq!(error.code(), "ecs.duplicate_id");
    assert_eq!(world.len(), 3);
}

/// `max = 0.1` allows the f32 nearest to 0.1.
#[test]
fn a_float_field_takes_its_own_limit() {
    let mut world = World::new(1);
    let entity = world.spawn((Share::default(),)).unwrap();
    world.set_field(entity, "Share", "part", &Value::F32(0.1)).unwrap();
    let over = world.set_field(entity, "Share", "part", &Value::F32(0.100_001)).unwrap_err();
    assert_eq!(over.code(), "ecs.out_of_range");
    let fields: Vec<&str> =
        world.registry().info(world.registry().named("Share").unwrap()).fields.iter().map(|f| f.name).collect();
    assert_eq!(fields, ["part", "list", "type"]);
}

/// A share of something.
#[derive(Component, Clone, Copy, Default)]
struct Share {
    /// Of one.
    #[field(units = "1", min = 0.0, max = 0.1)]
    part: f32,
    /// More of them.
    #[field(units = "1")]
    list: valkyrie_ecs::List<f32>,
    /// A raw name is written without `r#`.
    #[field(units = "1")]
    r#type: u32,
}

#[test]
fn a_fork_goes_its_own_way_and_the_parts_say_where() {
    let mut world = World::new(4);
    for _ in 0..3000 {
        world.spawn((Position::default(), Health::default())).unwrap();
    }
    let mut branch = world.fork();
    assert_eq!(branch.state_parts(), world.state_parts());
    let id = branch.ids().nth(5).unwrap();
    let entity = branch.entity(id).unwrap();
    let before = branch.change_stamp();
    branch.get_mut::<Health>(entity).unwrap().points = 9;
    assert!(branch.last_write(entity, "Health").unwrap() > before);
    assert!(branch.last_write(entity, "Position").unwrap() <= before);
    let original = world.entity(id).unwrap();
    assert_eq!(world.get::<Health>(original).unwrap().points, Health::default().points);
    let differing: Vec<String> = world
        .state_parts()
        .into_iter()
        .filter(|part| !branch.state_parts().contains(part))
        .map(|(name, _)| name)
        .collect();
    assert_eq!(differing, ["Health"]);
    let memory = world.memory();
    assert!(memory.contains(&("Health", 3000 * std::mem::size_of::<Health>())), "{memory:?}");
}

#[test]
fn logs_and_writers_come_in_schedule_order() {
    fn first(mut log: Log, mut all: Query<&mut Health>) {
        all.for_each_page(|mut page| page[0].points += 1);
        log.info(None, "first");
    }
    fn second(mut log: Log) {
        log.error(&valkyrie_core::Error::new("test.oops", "broke", "mend it"));
    }
    let mut world = World::new(1);
    let entity = world.spawn((Health::default(),)).unwrap();
    let mut schedule = Schedule::new();
    schedule.add("b_second", second);
    schedule.add("a_first", first);
    schedule.run(&mut world).unwrap();
    schedule.run(&mut world).unwrap();
    let said: Vec<(u64, u64, &str, Option<&str>)> =
        world.logs().lines().map(|l| (l.number, l.tick.0, l.system.as_str(), l.code)).collect();
    assert_eq!(
        said,
        [
            (1, 0, "a_first", None),
            (2, 0, "b_second", Some("test.oops")),
            (3, 1, "a_first", None),
            (4, 1, "b_second", Some("test.oops"))
        ]
    );
    let stamp = world.last_write(entity, "Health").unwrap();
    let (system, by_command, tick) = schedule.wrote(stamp).unwrap();
    assert_eq!((system, by_command, tick.0), ("a_first", false, 1));
    assert_eq!(schedule.timings().len(), 2);
}

#[test]
fn reading_events_before_they_are_sent_is_refused() {
    fn send(mut hits: EventWriter<u32>) {
        hits.send(1);
    }
    fn hear(_: EventReader<u32>) {}
    let mut world = World::new(1);
    world.insert_resource(Events::<u32>::default());
    let mut early = Schedule::new();
    early.add("hear", hear).before("send");
    early.add("send", send);
    assert_eq!(early.build(&mut world).unwrap_err().code(), "ecs.event_read_before_sent");
    let mut late = Schedule::new();
    late.add("hear", hear).after("send");
    late.add("send", send);
    late.build(&mut world).unwrap();
}

#[test]
fn skid_marks_never_crowd_out_other_drawings() {
    use valkyrie_core::{Drawing, Mark};
    let mut world = World::new(0);
    let line = Mark::Line { from: [0.0; 3], to: [1.0, 0.0, 0.0] };
    world.draw(Drawing { mark: line.clone(), colour: [1.0; 3], ticks: 60 });
    // Decals are marks on surfaces too, and share the room of the patches.
    let hole = Mark::Decal {
        at: [0.0; 3],
        normal: [0.0, 1.0, 0.0],
        size: 0.1,
        turn: 0.0,
        shape: Default::default(),
        cover: 1.0,
    };
    (0..10_000).for_each(|_| world.draw(Drawing { mark: hole.clone(), colour: [0.0; 3], ticks: 60 }));
    for i in 0..30_000 {
        let at = f64::from(i);
        let mark = Mark::Patch {
            from: [at, 0.0, 0.0],
            to: [at + 1.0, 0.0, 0.0],
            normal: [0.0, 1.0, 0.0],
            width: 0.2,
            cover: 0.5,
        };
        world.draw(Drawing { mark, colour: [0.0; 3], ticks: 60 });
    }
    let drawn = world.drawings();
    assert!(drawn.items().len() > 6_000 && drawn.items().len() < 6_400, "{}", drawn.items().len());
    assert_eq!(drawn.items()[0].mark, line);
    assert!(matches!(drawn.items().last().expect("kept").mark, Mark::Patch { from: [29_999.0, ..], .. }));
    assert_eq!(drawn.dropped(), 0);
}

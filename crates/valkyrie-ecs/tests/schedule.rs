//! Queries and the scheduler: nothing aliases, unclear order is refused, and any number of
//! threads gives the same state.

mod common;

use common::*;
use std::sync::Arc;
use valkyrie_core::{Hasher64, ThreadPool};
use valkyrie_ecs::{
    Changed, Commands, Draw, Entity, EventReader, EventWriter, Events, Query, Random, Res, ResMut, Resource, Schedule,
    Time, With, Without, World,
};

#[derive(Clone, Default)]
struct Tally(u64);

impl Resource for Tally {
    const NAME: &'static str = "Tally";
    fn hash(&self, hasher: &mut Hasher64) {
        hasher.write_u64(self.0);
    }
}

fn movement(mut query: Query<(&mut Position, &Velocity)>, time: Time) {
    query.par_for_each_page(|(mut positions, velocities)| {
        for (p, v) in positions.iter_mut().zip(velocities) {
            for k in 0..3 {
                p.at[k] += v.by[k] * time.step_seconds;
            }
        }
    });
}

fn burn(mut query: Query<&mut Health, With<Burning>>) {
    query.par_for_each_page(|mut page| page.iter_mut().for_each(|h| h.points -= 1));
}

/// Despawns the dead, sets a few alight and replaces the lost: every kind of command.
fn churn(mut query: Query<(Entity, &Health, Option<&Burning>)>, mut commands: Commands, mut random: Random) {
    query.for_each_page(|(entities, health, burning)| {
        for (i, entity) in entities.iter().enumerate() {
            if health[i].points <= 0 {
                commands.despawn(*entity);
                commands.spawn((Position::default(), Velocity { by: [1.0, 0.0, 0.0] }, Health { points: 40 }));
            } else if random.range_u32(0, 100) == 0 {
                match burning {
                    Some(_) => commands.remove::<Burning>(*entity),
                    None => commands.insert(*entity, Burning),
                }
            }
        }
    });
}

fn announce(query: Query<&Burning>, mut events: EventWriter<usize>) {
    events.send(query.len());
}

fn count(events: EventReader<usize>, mut tally: ResMut<Tally>) {
    tally.0 += events.read().iter().sum::<usize>() as u64;
}

fn busy_world(threads: usize) -> World {
    let mut world = World::new(11);
    world.use_pool(Arc::new(ThreadPool::new(threads).unwrap()));
    world.insert_resource(Tally::default());
    world.insert_resource(Events::<usize>::default());
    for i in 0..5000 {
        let health = Health { points: 1 + (i % 37) };
        world.spawn((Position::default(), Velocity { by: [i as f32 % 3.0, 0.0, 0.0] }, health, Burning)).unwrap();
    }
    world
}

fn busy_schedule() -> Schedule {
    let mut schedule = Schedule::new();
    schedule.add("movement", movement);
    schedule.add("burn", burn);
    schedule.add("churn", churn).after("burn");
    schedule.add("announce", announce);
    schedule.add("count", count).after("announce");
    schedule
}

#[test]
fn one_eight_and_sixteen_threads_give_the_same_hash_at_every_tick() {
    let run = |threads: usize| {
        let mut world = busy_world(threads);
        let mut schedule = busy_schedule();
        (0..100)
            .map(|_| {
                schedule.run(&mut world).unwrap();
                world.state_hash()
            })
            .collect::<Vec<_>>()
    };
    let one = run(1);
    assert_eq!(one, run(8));
    assert_eq!(one, run(16));
    assert_eq!(one, run(1), "and the same again");
}

#[test]
fn running_on_from_a_snapshot_gives_the_same_hashes() {
    let mut world = busy_world(8);
    let mut schedule = busy_schedule();
    for _ in 0..20 {
        schedule.run(&mut world).unwrap();
    }
    let snapshot = world.snapshot();
    let mut ahead = || {
        (0..30)
            .map(|_| {
                schedule.run(&mut world).unwrap();
                world.state_hash()
            })
            .collect::<Vec<_>>()
    };
    let first = ahead();
    world.restore(&snapshot);
    let mut again = busy_schedule();
    let second: Vec<u64> = (0..30)
        .map(|_| {
            again.run(&mut world).unwrap();
            world.state_hash()
        })
        .collect();
    assert_eq!(first, second);
}

#[test]
fn two_unordered_writers_refuse_to_start_and_say_how_to_fix_it() {
    let mut world = busy_world(2);
    let mut schedule = Schedule::new();
    schedule.add("movement", movement);
    schedule
        .add("push", |mut q: Query<&mut Position>| q.for_each_page(|mut p| p.iter_mut().for_each(|p| p.at[1] += 1.0)));
    let error = schedule.run(&mut world).unwrap_err();
    assert_eq!(error.code(), "ecs.unordered_systems");
    for part in ["movement", "push", "Position"] {
        assert!(error.message().contains(part), "{error}");
    }
    assert!(error.fix().contains(".before(\"push\")") || error.fix().contains(".before(\"movement\")"), "{error}");
    assert_eq!(world.clock().tick().0, 0, "nothing ran");
}

#[test]
fn order_is_found_through_other_systems_and_filters_keep_systems_apart() {
    let mut world = busy_world(2);
    let mut schedule = Schedule::new();
    schedule.add("a", |_: Query<&mut Position>| {});
    schedule.add("b", |_: Query<&mut Velocity>| {}).after("a");
    // Ordered after `a` only by way of `b`.
    schedule.add("c", |_: Query<&mut Position>| {}).after("b");
    schedule.add("burning", |_: Query<&mut Health, With<Burning>>| {});
    schedule.add("others", |_: Query<&mut Health, Without<Burning>>| {});
    schedule.add("readers", |_: Query<&Label>| {});
    schedule.add("more_readers", |_: Query<&Label>| {});
    schedule.build(&mut world).unwrap();
    let text = schedule.describe(&world);
    assert!(text.contains("group 3"), "{text}");
    assert!(text.contains("c: reads [], writes [Position]"), "{text}");
    assert!(schedule.to_dot().contains("\"a\" -> \"b\""));
}

#[test]
fn mistakes_in_a_schedule_are_named() {
    fn code(schedule: &mut Schedule) -> &'static str {
        schedule.build(&mut busy_world(1)).unwrap_err().code()
    }
    let mut twice = Schedule::new();
    twice.add("a", || {});
    twice.add("a", || {});
    assert_eq!(code(&mut twice), "ecs.duplicate_system");

    let mut unknown = Schedule::new();
    unknown.add("movement", || {});
    unknown.add("b", || {}).after("movment");
    let error = unknown.build(&mut busy_world(1)).unwrap_err();
    assert_eq!(error.code(), "ecs.unknown_system");
    assert!(error.fix().contains("movement"), "{error}");

    let mut cycle = Schedule::new();
    cycle.add("a", || {}).before("b");
    cycle.add("b", || {}).before("a");
    cycle.add("after-the-loop", || {}).after("b");
    let error = cycle.build(&mut busy_world(1)).unwrap_err();
    assert_eq!(error.code(), "ecs.order_cycle");
    assert!(error.to_string().contains("each run before another of them: a, b"), "{error}");
    assert!(!error.to_string().contains("after-the-loop"), "{error}");
    let mut itself = Schedule::new();
    itself.add("a", || {}).before("a");
    assert_eq!(code(&mut itself), "ecs.order_cycle");

    let mut two_views = Schedule::new();
    two_views.add("a", |_: Query<&mut Position>, _: Query<&Position>| {});
    assert_eq!(code(&mut two_views), "ecs.aliasing_queries");
    let mut same = Schedule::new();
    same.add("a", |_: Query<(&mut Position, &Position)>| {});
    assert_eq!(code(&mut same), "ecs.aliasing_query");
    let mut apart = Schedule::new();
    apart.add("a", |_: Query<&mut Position, With<Burning>>, _: Query<&Position, Without<Burning>>| {});
    apart.build(&mut busy_world(1)).unwrap();

    #[derive(Clone)]
    struct Absent;
    impl Resource for Absent {
        const NAME: &'static str = "Absent";
        fn hash(&self, _: &mut Hasher64) {}
    }
    let mut missing = Schedule::new();
    missing.add("a", |_: Res<Absent>| {});
    assert_eq!(code(&mut missing), "ecs.missing_resource");
    let mut twice_taken = Schedule::new();
    twice_taken.add("a", |_: Res<Tally>, _: ResMut<Tally>| {});
    assert_eq!(code(&mut twice_taken), "ecs.aliasing_resource");
}

#[test]
fn commands_wait_for_the_end_of_the_tick() {
    let mut world = World::new(1);
    world.spawn((Health { points: 1 },)).unwrap();
    let mut schedule = Schedule::new();
    schedule.add("first", |mut q: Query<(Entity, &Health)>, mut c: Commands| {
        q.for_each_page(|(entities, _)| {
            for e in entities {
                c.despawn(*e);
                // Despawning twice, and changing what is gone, does nothing.
                c.despawn(*e);
                c.insert(*e, Burning);
            }
        });
    });
    schedule.add("second", |q: Query<&Health>| assert_eq!(q.len(), 1)).after("first");
    schedule.run(&mut world).unwrap();
    assert!(world.is_empty());
}

#[test]
fn a_taken_id_in_a_command_is_an_error() {
    let mut world = World::new(1);
    let it = world.spawn((Health::default(),)).unwrap();
    let id = world.id(it).unwrap();
    let mut schedule = Schedule::new();
    schedule.add("spawn", move |mut c: Commands| c.spawn_with_id(id, (Burning,)));
    assert_eq!(schedule.run(&mut world).unwrap_err().code(), "ecs.duplicate_id");
}

#[test]
fn changed_means_written_since_the_system_last_ran() {
    #[derive(Clone, Default)]
    struct Seen(Vec<usize>);
    impl Resource for Seen {
        const NAME: &'static str = "Seen";
        fn hash(&self, _: &mut Hasher64) {}
    }
    let mut world = World::new(2);
    world.insert_resource(Seen::default());
    let mut entities = Vec::new();
    for _ in 0..3000 {
        entities.push(world.spawn((Position::default(),)).unwrap());
    }
    let mut schedule = Schedule::new();
    // Reads before the writer of the same tick: the write must be seen next tick.
    schedule.add("watch", |q: Query<&Position, Changed<Position>>, mut seen: ResMut<Seen>| seen.0.push(q.len()));
    schedule
        .add("write_one_page", |mut q: Query<&mut Position>, time: Time| {
            let mut page = 0;
            q.for_each_page(|mut positions| {
                if page == 1 && time.tick.0 == 2 {
                    positions[0].at[0] = 1.0;
                }
                // Taking a page without writing to it is not a change.
                page += 1;
            });
        })
        .after("watch");
    for _ in 0..5 {
        schedule.run(&mut world).unwrap();
    }
    assert_eq!(world.resource::<Seen>().unwrap().0, [3000, 0, 0, 1024, 0]);

    // A move to another table is a change there.
    world.insert(entities[0], Burning).unwrap();
    schedule.run(&mut world).unwrap();
    assert!(*world.resource::<Seen>().unwrap().0.last().unwrap() >= 1);

    // So is a restore.
    let snapshot = world.snapshot();
    world.restore(&snapshot);
    schedule.run(&mut world).unwrap();
    assert_eq!(*world.resource::<Seen>().unwrap().0.last().unwrap(), 3000);
}

#[test]
fn queries_find_single_entities_and_parallel_results_keep_page_order() {
    let mut world = World::new(3);
    let mut entities = Vec::new();
    for i in 0..4000 {
        entities.push(world.spawn((Position { at: [i as f32; 3] },)).unwrap());
    }
    let other = world.spawn((Health::default(),)).unwrap();
    let mut query = world.query::<(Entity, &Position)>().unwrap();
    let firsts = query.par_map_pages(|(_, positions)| positions[0].at[0]);
    assert_eq!(firsts, [0.0, 1024.0, 2048.0, 3072.0]);
    let ((_, positions), row) = query.get(entities[2500]).unwrap();
    assert_eq!(positions[row].at[0], 2500.0);
    assert!(query.get(other).is_none());
    assert_eq!(query.len(), 4000);
}

#[test]
fn a_schedule_moved_to_another_world_is_built_again() {
    let mut first = World::new(1);
    let mut second = World::new(1);
    // The same components, registered in the other order.
    second.register::<Velocity>().unwrap();
    let a = first.spawn((Position::default(), Velocity { by: [60.0, 0.0, 0.0] })).unwrap();
    let b = second.spawn((Position::default(), Velocity { by: [60.0, 0.0, 0.0] })).unwrap();
    let mut schedule = Schedule::new();
    schedule.add("movement", movement);
    schedule.run(&mut first).unwrap();
    schedule.run(&mut second).unwrap();
    assert_eq!(first.get::<Position>(a), second.get::<Position>(b));
    assert_eq!(first.state_hash(), second.state_hash());
}

#[test]
fn drawings_stay_as_long_as_asked_in_schedule_order_and_are_no_part_of_the_state() {
    let mut world = World::new(1);
    let mut schedule = Schedule::new();
    schedule.add("first", |mut draw: Draw| draw.text([0.0; 3], "first", [1.0; 3]));
    schedule.add("second", |mut draw: Draw, time: Time| {
        if time.tick.0 == 0 {
            draw.lasting(3).text([0.0; 3], "second", [1.0; 3]);
        }
    });
    let said = |world: &World| {
        let words = world.drawings().items().iter().map(|d| match &d.mark {
            valkyrie_core::Mark::Text { text, .. } => text.clone(),
            other => format!("{other:?}"),
        });
        words.collect::<Vec<_>>()
    };
    let mut hashes = Vec::new();
    let mut seen = Vec::new();
    for _ in 0..4 {
        schedule.run(&mut world).unwrap();
        seen.push(said(&world));
        hashes.push(world.state_hash());
    }
    assert_eq!(seen[0], ["first", "second"]);
    // What stayed comes before what is newly drawn.
    assert_eq!(seen[2], ["second", "first"]);
    assert_eq!(seen[3], ["first"]);
    let mut quiet = World::new(1);
    let mut nothing = Schedule::new();
    nothing.add("first", || {});
    for hash in hashes {
        nothing.run(&mut quiet).unwrap();
        assert_eq!(quiet.state_hash(), hash);
    }
    let mut twice = Schedule::new();
    twice.add("twice", |_: Draw, _: Draw| {});
    assert_eq!(twice.run(&mut World::new(1)).unwrap_err().code(), "ecs.two_draws");
}

#[test]
fn drawings_past_the_limit_are_counted_for_their_tick_and_words_are_cut() {
    let mut world = World::new(1);
    let mut schedule = Schedule::new();
    schedule.add("much", |mut draw: Draw, time: Time| {
        if time.tick.0 == 0 {
            draw.text([0.0; 3], "é".repeat(1 << 20), [1.0; 3]);
            for _ in 0..valkyrie_ecs::DRAWINGS + 6 {
                draw.line([0.0; 3], [1.0; 3], [1.0; 3]);
            }
        }
    });
    schedule.run(&mut world).unwrap();
    assert_eq!((world.drawings().items().len(), world.drawings().dropped()), (valkyrie_ecs::DRAWINGS, 7));
    let valkyrie_core::Mark::Text { text, .. } = &world.drawings().items()[0].mark else { panic!("words") };
    assert_eq!(text.chars().count(), 80);
    // The next tick drew nothing, so none of it was left out.
    schedule.run(&mut world).unwrap();
    assert_eq!(world.drawings().dropped(), 0);
}

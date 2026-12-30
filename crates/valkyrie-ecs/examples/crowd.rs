//! A moving crowd: components, two systems with a stated order, and commands.
//!
//! `cargo run --release --example crowd -p valkyrie-ecs`

use valkyrie_core::{SplitMix64, mix64};
use valkyrie_ecs::{Commands, Component, Entity, Query, Schedule, StableId, Time, World};

/// Where a walker stands.
#[derive(Component, Clone, Copy, Default)]
struct Position {
    /// Metres east and south.
    #[field(units = "m")]
    at: [f32; 2],
}

/// Where a walker is going.
#[derive(Component, Clone, Copy, Default)]
struct Heading {
    /// Metres per second east and south.
    #[field(units = "m/s", min = -3.0, max = 3.0)]
    by: [f32; 2],
}

fn wander(mut walkers: Query<(StableId, &mut Heading)>, time: Time) {
    walkers.par_for_each_page(|(ids, mut headings)| {
        for (id, heading) in ids.iter().zip(headings.iter_mut()) {
            // Numbers from the walker and the tick, so the order of rows does not matter.
            let mut random = SplitMix64(mix64(id.get()) ^ time.tick.0);
            for axis in &mut heading.by {
                let turn = (random.next_u64() % 401) as f32 / 1000.0 - 0.2;
                *axis = (*axis + turn).clamp(-3.0, 3.0);
            }
        }
    });
}

fn walk(mut walkers: Query<(Entity, &mut Position, &Heading)>, mut commands: Commands, time: Time) {
    walkers.for_each_page(|(entities, mut positions, headings)| {
        for ((entity, position), heading) in entities.iter().zip(positions.iter_mut()).zip(headings) {
            position.at[0] += heading.by[0] * time.step_seconds;
            position.at[1] += heading.by[1] * time.step_seconds;
            // Whoever leaves the square is gone at the end of the tick.
            if position.at.iter().any(|v| v.abs() > 20.0) {
                commands.despawn(*entity);
            }
        }
    });
}

fn main() -> Result<(), valkyrie_core::Error> {
    let mut world = World::new(7);
    for _ in 0..10_000 {
        let start = world.stream("start");
        let at = [start.range_f32(-20.0, 20.0), start.range_f32(-20.0, 20.0)];
        world.spawn((Position { at }, Heading::default()))?;
    }
    let mut schedule = Schedule::new();
    schedule.add("wander", wander);
    schedule.add("walk", walk).after("wander");
    schedule.build(&mut world)?;
    print!("{}", schedule.describe(&world));
    for _ in 0..600 {
        schedule.run(&mut world)?;
    }
    println!("after 10 s: {} walkers, state {:016x}", world.len(), world.state_hash());
    Ok(())
}

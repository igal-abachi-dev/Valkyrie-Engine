//! A snapshot and a restore: go back, run again and get the same state; change one thing and
//! see where the two runs part.
//!
//! `cargo run --release --example snapshot -p valkyrie-ecs`

use valkyrie_ecs::{Component, Query, Schedule, Value, World};

/// How much money an account holds.
#[derive(Component, Clone, Copy, Default)]
struct Account {
    /// Whole coins.
    #[field(units = "coins")]
    balance: i64,
}

fn interest(mut accounts: Query<&mut Account>) {
    accounts.for_each_page(|mut page| page.iter_mut().for_each(|a| a.balance += 1 + a.balance / 100));
}

fn main() -> Result<(), valkyrie_core::Error> {
    let mut world = World::new(1);
    for coins in 0..1_000 {
        world.spawn((Account { balance: coins },))?;
    }
    let mut schedule = Schedule::new();
    schedule.add("interest", interest);

    let start = world.snapshot();
    for _ in 0..100 {
        schedule.run(&mut world)?;
    }
    let first = world.state_hash();
    let end = world.snapshot();

    world.restore(&start);
    for _ in 0..100 {
        schedule.run(&mut world)?;
    }
    println!("same again: {}", world.state_hash() == first);

    // A second world from the same snapshot, with one account changed.
    let mut other = World::new(1);
    other.register::<Account>()?;
    other.restore(&end);
    let id = other.ids().nth(10).expect("a thousand accounts");
    let entity = other.entity(id).expect("listed");
    other.set_field(entity, "Account", "balance", &Value::Int(0))?;
    match world.first_difference(&other) {
        Some(difference) => println!("first difference: {difference}"),
        None => println!("no difference"),
    }
    Ok(())
}

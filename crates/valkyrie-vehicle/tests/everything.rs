//! Everything physics does at once, repeated exactly: the building of spike 13 with its truck,
//! a car, a motorcycle and a tank driving in circles, and two people walking.

#[path = "../../valkyrie-physics/tests/town/mod.rs"]
mod town;

use std::sync::Arc;
use valkyrie_core::Result;
use valkyrie_ecs::{Schedule, World};
use valkyrie_engine::{Engine, Game, Settings};
use valkyrie_physics::breakable;
use valkyrie_physics::{Character, CharacterControl};
use valkyrie_scene::Transform;
use valkyrie_vehicle::{Design, VehicleInput, spawn};

struct Everything;

impl Game for Everything {
    fn name(&self) -> &str {
        "everything"
    }

    fn register(&self, world: &mut World) -> Result<()> {
        breakable::register(world)?;
        valkyrie_vehicle::register(world)?;
        town::build(world, town::Vehicle::Truck)?;
        // Vehicles with the pedal and the wheel held still, so that they go round and round.
        for (design, x) in [(Design::car(), 25.0), (Design::motorcycle(), 45.0), (Design::tank(), -35.0)] {
            let place = Transform { position: [x, 1.0, 0.0], ..Transform::default() };
            let it = spawn(world, &design, place)?;
            let input = world.get_mut::<VehicleInput>(it).expect("a vehicle has controls");
            (input.throttle, input.steer) = (0.3, 0.5);
            if x < 0.0 {
                // A tank is driven by its two tracks.
                *input = VehicleInput { left_track: 0.5, right_track: 0.2, ..VehicleInput::default() };
            }
        }
        for (z, walk) in [(9.0, -1.0), (-9.0, 1.0)] {
            let middle = Transform { position: [5.0, 0.93, z], ..Transform::default() };
            let person = Character { radius: 0.3, half_height: 0.6, ..Character::default() };
            let control = CharacterControl { walk: [0.0, 0.0, walk], ..CharacterControl::default() };
            world.spawn((middle, person, control))?;
        }
        Ok(())
    }

    fn systems(&self, schedule: &mut Schedule) {
        valkyrie_physics::add_systems(schedule);
        breakable::add_systems(schedule);
    }
}

fn start(threads: usize) -> Engine {
    let settings = Settings { threads, ..Settings::default() };
    Engine::start(settings, Arc::new(Everything)).expect("the world starts")
}

fn the_same_on_1_and_8_threads(ticks: u32) {
    let (mut one, mut eight) = (start(1), start(8));
    for tick in 0..ticks {
        one.tick().expect("the tick runs");
        eight.tick().expect("the tick runs");
        assert_eq!(one.world().state_hash(), eight.world().state_hash(), "tick {tick}");
    }
}

#[test]
fn the_same_on_1_and_8_threads_for_five_seconds() {
    the_same_on_1_and_8_threads(300);
}

/// Ten minutes of game time: `cargo test --release -p valkyrie-vehicle --test everything -- --ignored`.
#[test]
#[ignore = "takes minutes"]
fn the_same_on_1_and_8_threads_for_36000_ticks() {
    the_same_on_1_and_8_threads(36_000);
}

#[test]
fn twenty_branches_from_one_checkpoint_go_the_same_way() {
    let mut e = start(8);
    // The truck is in the building by now, and pieces are loose.
    e.step(60).expect("the ticks run");
    assert!(town::loose(&e).0 > 0, "nothing has broken yet");
    // A checkpoint rebuilds PhysX from the World, in the run that goes on as in its branches.
    assert!(e.world_mut().drop_caches());
    let from = e.fork().expect("a branch");
    let mut went = Vec::new();
    for _ in 0..90 {
        e.tick().expect("the tick runs");
        went.push(e.world().state_hash());
    }
    for branch in 0..20 {
        let mut e = from.fork().expect("a branch");
        for (tick, &hash) in went.iter().enumerate() {
            e.tick().expect("the tick runs");
            assert_eq!(e.world().state_hash(), hash, "branch {branch} left the run at tick {tick}");
        }
    }
}

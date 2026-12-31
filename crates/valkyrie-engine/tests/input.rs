//! Controls and tunable values are part of the World.

use std::sync::Arc;
use valkyrie_engine::{Empty, Engine, Input, Settings, Tuning};

const INPUT: &str = r#"{"jump": {"docs": "Leave the ground.", "keys": ["Space"], "pad": ["A"]}}"#;
const TUNING: &str = r#"{"height": {"value": 1.5, "min": 0.5, "max": 3.0, "units": "m", "docs": "How high."}}"#;

fn start() -> Engine {
    let settings = Settings { input: Some(INPUT.into()), tuning: Some(TUNING.into()), ..Settings::default() };
    Engine::start(settings, Arc::new(Empty)).expect("it starts")
}

fn input(engine: &Engine) -> &Input {
    engine.world().resource::<Input>().expect("the engine inserts it")
}

#[test]
fn a_press_is_seen_for_one_tick_and_a_release_too() {
    let mut engine = start();
    let mut seen = Vec::new();
    for value in [1.0, 1.0, 1.0, 0.0, 0.0] {
        engine.world_mut().resource_mut::<Input>().expect("there").set("jump", value).unwrap();
        engine.tick().unwrap();
        let input = input(&engine);
        seen.push((input.pressed("jump"), input.released("jump"), input.value("jump")));
    }
    let expected =
        [(true, false, 1.0), (false, false, 1.0), (false, false, 1.0), (false, true, 0.0), (false, false, 0.0)];
    assert_eq!(seen, expected);
}

#[test]
fn what_is_pressed_and_tuned_is_part_of_the_state() {
    let (mut a, mut b) = (start(), start());
    assert_eq!(a.world().state_hash(), b.world().state_hash());
    a.world_mut().resource_mut::<Input>().unwrap().set("jump", 1.0).unwrap();
    assert_ne!(a.world().state_hash(), b.world().state_hash());
    b.world_mut().resource_mut::<Input>().unwrap().set("jump", 1.0).unwrap();
    b.world_mut().resource_mut::<Tuning>().unwrap().set("height", 2.0).unwrap();
    assert_ne!(a.world().state_hash(), b.world().state_hash());
    // A copy carries both.
    let copy = b.fork().unwrap();
    assert_eq!(copy.world().state_hash(), b.world().state_hash());
}

#[test]
fn mistakes_are_named_with_a_way_out() {
    let mut engine = start();
    let world = engine.world_mut();
    let error = world.resource_mut::<Input>().unwrap().set("jmup", 1.0).unwrap_err();
    assert_eq!((error.code(), error.fix()), ("input.no_such_action", "there is: jump"));
    let tuning = world.resource_mut::<Tuning>().unwrap();
    let error = tuning.set("height", 9.0).unwrap_err();
    assert_eq!((error.code(), error.fix()), ("tuning.out_of_range", "give 0.5 to 3"));
    assert_eq!(tuning.get("height"), Some(1.5));
    assert!(tuning.to_json().contains("\"How high.\""));
    assert_eq!(Tuning::from_json(&tuning.to_json()).unwrap().to_json(), tuning.to_json());
}

//! Game code compiled to Wasm runs in the engine, and whatever it does wrong stays with it.

use serde_json::json;
use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, LazyLock};
use valkyrie_control::{Around, Caller, Reload, Session};
use valkyrie_core::Mark as DrawnMark;
use valkyrie_ecs::{Named, StableId, Value, World};
use valkyrie_engine::{Empty, Engine, Settings};
use valkyrie_script::{Budget, Module, SWITCH_OFF_AFTER, ScriptGame};

/// The test game, built once for all the tests.
static GUEST: LazyLock<Vec<u8>> = LazyLock::new(|| guest("guest", &[]));
/// The same after an edit: faster movers with one more field.
static EDITED: LazyLock<Vec<u8>> = LazyLock::new(|| guest("guest-faster", &["--features", "faster"]));

fn guest(folder: &str, more: &[&str]) -> Vec<u8> {
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(folder);
    let built = Command::new(env!("CARGO"))
        .args(["build", "--release", "--offline", "--target", "wasm32-unknown-unknown", "--target-dir"])
        .arg(&target)
        .args(more)
        .current_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/guest"))
        .status()
        .expect("cargo runs");
    assert!(built.success(), "the test game does not build");
    std::fs::read(target.join("wasm32-unknown-unknown/release/script_test_game.wasm")).expect("just built")
}

fn module() -> Arc<Module> {
    let budget = Budget { fuel: 20_000_000, ..Budget::default() };
    Arc::new(Module::load(&GUEST, budget).expect("the test game loads"))
}

fn start(threads: usize) -> Engine {
    let settings = Settings { threads, ..Settings::default() };
    Engine::start(settings, Arc::new(ScriptGame::new(Arc::new(Empty), module()))).expect("it starts")
}

/// An entity with one component, its fields set.
fn spawn(engine: &mut Engine, component: &str, fields: &[(&str, Value)]) -> StableId {
    let fields = fields.iter().map(|(n, v)| (n.to_string(), v.clone())).collect();
    let world = engine.world_mut();
    let mut data = Default::default();
    let named = Named { component: component.into(), fields };
    world.set_data(&mut data, &named.component, None).unwrap();
    for (field, value) in &named.fields {
        world.set_data(&mut data, &named.component, Some((field, value))).unwrap();
    }
    let id = StableId::new(world.len() as u64 + 1);
    world.spawn_data(id, &data).unwrap();
    id
}

fn value(world: &World, id: StableId, component: &str, field: &str) -> Value {
    let all = world.column_values(component, field).unwrap();
    all.into_iter().find(|(e, _)| *e == id).expect("the entity has it").1
}

fn said(world: &World, code: &str) -> Vec<String> {
    let lines = world.logs().lines().filter(|l| l.code == Some(code));
    lines.map(|l| format!("{}: {}", l.system, l.message)).collect()
}

fn count(world: &World, component: &str) -> usize {
    world.column_values(component, "tick").unwrap().len()
}

#[test]
fn game_code_moves_things_logs_draws_and_spawns() {
    let mut engine = start(1);
    let id = spawn(&mut engine, "Mover", &[]);
    engine.step(20).unwrap();
    let world = engine.world();
    let Value::F64(travelled) = value(world, id, "Mover", "travelled") else { panic!("a number") };
    assert!((travelled - 2.0).abs() < 1e-6, "6 m/s for a third of a second, not {travelled}");
    assert_ne!(value(world, id, "Mover", "drawn"), Value::UInt(0));
    assert_eq!(count(world, "Mark"), 2);
    let first = world.logs().lines().next().expect("it said something");
    assert_eq!((first.system.as_str(), first.entity, first.message.as_str()), ("drive", Some(id), "off it goes"));
    // The words drawn at the start for 30 ticks, and the line of the last tick.
    let marks: Vec<&DrawnMark> = world.drawings().items().iter().map(|d| &d.mark).collect();
    assert!(matches!(marks[..], [DrawnMark::Text { .. }, DrawnMark::Line { .. }]), "{marks:?}");
    assert!(matches!(marks[1], DrawnMark::Line { to, .. } if to[0] > 1.8), "{marks:?}");
}

#[test]
fn every_way_of_going_wrong_is_stopped_and_the_rest_goes_on() {
    let cases = [
        ("Spin", "spin", "script.out_of_fuel", "spin"),
        ("Bomb", "bomb", "script.out_of_memory", "64 MiB"),
        ("Crash", "crash", "script.failed", "the crate is missing"),
        ("Deep", "deep", "script.failed", "stack"),
        ("Poison", "poison", "script.bad_value", "Poison.at"),
    ];
    for (component, system, code, words) in cases {
        let mut engine = start(2);
        let mover = spawn(&mut engine, "Mover", &[]);
        let culprit = spawn(&mut engine, component, &[]);
        let before = engine.world().state_hash();
        engine.step(3).expect("the engine goes on");
        let world = engine.world();
        assert_ne!(world.state_hash(), before);
        let Value::F64(travelled) = value(world, mover, "Mover", "travelled") else { panic!("a number") };
        assert!((travelled - 0.3).abs() < 1e-6, "{component}: the other system kept working");
        let lines = said(world, code);
        assert_eq!(
            lines.len(),
            3,
            "{component}: {:?}",
            world.logs().lines().map(|l| (&l.system, l.code, &l.message)).collect::<Vec<_>>()
        );
        assert!(lines[0].starts_with(system) && lines[0].contains(words), "{component}: {}", lines[0]);
        // Nothing the failed calls did was kept.
        assert_eq!(count(world, "Mark"), 0, "{component}");
        if component == "Crash" {
            assert_eq!(value(world, culprit, "Crash", "lived"), Value::UInt(0));
            assert!(lines[0].contains("lib.rs:"), "where it panicked: {}", lines[0]);
        }
        if component == "Poison" {
            assert_eq!(value(world, culprit, "Poison", "at"), Value::F32(0.0));
        }
    }
}

#[test]
fn a_value_outside_its_range_is_not_stored() {
    let mut engine = start(1);
    let tank = spawn(&mut engine, "Overfill", &[]);
    engine.step(3).unwrap();
    // The first call stays within 1.0; each one after it would not.
    assert_eq!(value(engine.world(), tank, "Overfill", "level"), Value::F32(0.75));
    let lines = said(engine.world(), "script.out_of_range");
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("Overfill.level") && lines[0].contains("1.5"), "{}", lines[0]);
    let line = engine.world().logs().lines().find(|l| l.code == Some("script.out_of_range")).unwrap();
    assert_eq!(line.entity, Some(tank), "the log says which entity");
}

#[test]
fn a_system_that_keeps_failing_is_switched_off_at_the_same_tick_every_time() {
    let run = |threads: usize| {
        let mut engine = start(threads);
        spawn(&mut engine, "Mover", &[]);
        let spinner = spawn(&mut engine, "Spin", &[("from", Value::UInt(5))]);
        engine.step(40).unwrap();
        let lines = said(engine.world(), "script.out_of_fuel").len() as u64;
        assert_eq!(lines, SWITCH_OFF_AFTER);
        assert_eq!(said(engine.world(), "script.switched_off").len(), 1);
        (engine, spinner)
    };
    let (one, _) = run(1);
    let (mut eight, spinner) = run(8);
    assert_eq!(one.world().state_hash(), eight.world().state_hash());

    // A copy knows it too.
    let mut copy = eight.fork().unwrap();
    copy.step(5).unwrap();
    eight.step(5).unwrap();
    assert_eq!(copy.world().state_hash(), eight.world().state_hash());
    assert!(said(copy.world(), "script.out_of_fuel").len() as u64 == SWITCH_OFF_AFTER);
    assert!(eight.world().entity(spinner).is_some());
}

#[test]
fn a_module_that_asks_for_anything_is_refused() {
    let cases = [
        (r#"(module (import "env" "clock" (func (result i64))) (memory (export "memory") 1))"#, "import nothing"),
        (r#"(module (memory (export "memory") 1))"#, "vk_version"),
        // Each memory would get the whole budget.
        (r#"(module (memory (export "memory") 1) (memory 1))"#, "multiple memories"),
        // Answers that may differ between processors.
        (
            r#"(module (func (param v128 v128) (result v128) local.get 0 local.get 1 i8x16.relaxed_swizzle)
                (memory (export "memory") 1))"#,
            "relaxed",
        ),
    ];
    for (text, words) in cases {
        let error = Module::load(text.as_bytes(), Budget::default()).map(drop).unwrap_err();
        assert_eq!(error.code(), "script.bad_module");
        assert!(error.message().contains(words), "{}", error.message());
    }
}

fn session(rules: &[serde_json::Value]) -> Session {
    let game = Arc::new(ScriptGame::new(Arc::new(Empty), module()));
    let mut session = Session::new(Settings::default(), game, Vec::new()).expect("it starts");
    for rule in rules {
        tool(&mut session, "rule_add", json!({ "rule": rule }));
    }
    session
}

fn tool(session: &mut Session, name: &str, arguments: serde_json::Value) -> serde_json::Value {
    let mut around = Around { folder: ".".as_ref(), progress: &mut |_, _| true };
    valkyrie_control::call(session, &Caller::local("test"), name, &arguments, &mut around).expect(name)
}

fn put(session: &mut Session, component: &str, from: u64) {
    let fields = json!({ "from": from });
    tool(session, "edit", json!({"commands": [{"op": "spawn", "components": {component: fields}}]}));
}

#[test]
fn a_run_with_stopped_scripts_replays_to_the_same_state() {
    let mut session = session(&[]);
    put(&mut session, "Spin", 3);
    put(&mut session, "Crash", 8);
    tool(&mut session, "step", json!({"ticks": 30}));
    assert_eq!(said(session.world(), "script.out_of_fuel").len() as u64, SWITCH_OFF_AFTER);
    assert_eq!(tool(&mut session, "verify", json!({}))["same"], true);
}

#[test]
fn a_rule_can_be_written_as_game_code() {
    // Whatever a system reports as an error breaks a rule that watches it.
    let mut session = session(&[json!({"name": "crates", "check": "no_errors", "system": "crash"})]);
    put(&mut session, "Spin", 2);
    put(&mut session, "Crash", 5);
    let ran = tool(&mut session, "step", json!({"ticks": 30}));
    assert_eq!(ran["ran"], 6, "{ran}");
    let found = ran["failures"][0]["found"].as_str().expect("what broke");
    assert!(found.contains("the crate is missing"), "{found}");
}

#[test]
fn the_timings_tool_says_what_each_script_used() {
    let mut session = session(&[]);
    tool(&mut session, "step", json!({"ticks": 2}));
    let timings = tool(&mut session, "performance", json!({}));
    let drive = timings["systems"].as_array().expect("a list").iter().find(|s| s["system"] == "drive");
    let bytes = drive.expect("it is there")["memory_bytes"].as_u64().expect("a script's memory");
    assert!((1 << 16..=64 << 20).contains(&bytes), "{bytes}");
}

#[test]
fn code_changed_while_running_keeps_the_state_and_is_in_the_journal() {
    let mut session = session(&[]);
    put(&mut session, "Spin", 0);
    tool(&mut session, "edit", json!({"commands": [{"op": "spawn", "components": {"Mover": {}}}]}));
    tool(&mut session, "step", json!({"ticks": 20}));
    let travelled = |s: &Session| {
        let all = s.world().column_values("Mover", "travelled").unwrap();
        let Value::F64(v) = all[0].1 else { panic!("a number") };
        v
    };
    let before = travelled(&session);
    let old_name = session.engine().game().name().to_string();

    let module = Arc::new(Module::load(&EDITED, Budget::default()).expect("it loads"));
    let next = Arc::new(ScriptGame::new(Arc::new(Empty), module));
    let report = session.reload(&Caller::local("test"), Reload::code(next)).expect("it is taken over");
    assert_eq!(report, ["Mover.best: filled with its default"]);
    assert_eq!(session.world().column_values("Mover", "best").unwrap()[0].1, Value::F64(100.0));
    assert_ne!(session.engine().game().name(), old_name);
    assert_eq!(travelled(&session), before, "nothing was started afresh");
    tool(&mut session, "step", json!({"ticks": 20}));
    // Ten times as fast as before the change.
    assert!((travelled(&session) - (before + 20.0)).abs() < 1e-6, "{before} then {}", travelled(&session));
    // The script that had been switched off runs again, and is stopped again.
    assert_eq!(said(session.world(), "script.switched_off").len(), 2);

    // The journal says when the code changed, and replaying it changes it then.
    assert!(session.journal().to_text().contains("\"reload\""));
    assert_eq!(tool(&mut session, "verify", json!({}))["same"], true);
    let journal = session.journal().to_text();
    assert!(session.replay(&journal).expect("this session has both builds").difference.is_none());
}

#[test]
fn drawing_too_much_does_not_change_what_game_code_does() {
    let mut engine = start(1);
    let id = spawn(&mut engine, "Scribble", &[("lines", Value::UInt(valkyrie_ecs::DRAWINGS as u64 + 500))]);
    engine.step(5).unwrap();
    let world = engine.world();
    assert_eq!(value(world, id, "Scribble", "ran"), Value::UInt(5));
    assert_eq!((world.drawings().items().len(), world.drawings().dropped()), (valkyrie_ecs::DRAWINGS, 500));
}

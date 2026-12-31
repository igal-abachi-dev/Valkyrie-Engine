//! What a review of the first version found: ways in which a session and its replay, its
//! branches or its history could disagree. Each test failed before its fix.

use serde_json::{Value as Json, json};
use std::sync::Arc;
use valkyrie_control::{Around, Caller, Command, Rights, Rule, Session, call};
use valkyrie_ecs::{Component, Query, Random, Schedule, World};
use valkyrie_engine::{Game, InStage, Settings, Stage};
use valkyrie_scene::Transform;

/// Gives light.
#[derive(Component, Clone, Copy, Default)]
struct Lamp {
    /// Power.
    #[field(units = "W", min = 0.0, max = 1000.0)]
    watts: f32,
}

/// Moves on its own.
#[derive(Component, Clone, Copy, Default)]
struct Drift {
    /// Metres per tick along x, plus a little chance.
    #[field(units = "m")]
    step: f64,
}

struct Town;

impl Game for Town {
    fn name(&self) -> &str {
        "town"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Lamp>()?;
        world.register::<Drift>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        schedule
            .add("drift", |mut q: Query<(&Drift, &mut Transform)>, mut rng: Random| {
                q.for_each_page(|(drift, mut transform)| {
                    for (d, t) in drift.iter().zip(transform.iter_mut()) {
                        t.position[0] += d.step + f64::from(rng.unit_f32()) * 0.001;
                    }
                });
            })
            .in_stage(Stage::Game);
    }
}

fn session_with(threads: usize) -> Session {
    Session::new(Settings { seed: 9, threads, ..Settings::default() }, Arc::new(Town), Vec::new()).unwrap()
}

fn session() -> Session {
    session_with(2)
}

fn me() -> Caller {
    Caller::local("me")
}

fn tool(session: &mut Session, caller: &Caller, name: &str, args: Json) -> Result<Json, Vec<String>> {
    let mut yes = |_, _| true;
    let mut around = Around { folder: env!("CARGO_TARGET_TMPDIR").as_ref(), progress: &mut yes };
    call(session, caller, name, &args, &mut around)
        .map_err(|errors| errors.iter().map(|e| e.code().to_string()).collect())
}

fn ok(session: &mut Session, name: &str, args: Json) -> Json {
    tool(session, &me(), name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn spawn(session: &mut Session, components: Json) -> String {
    let done = ok(session, "edit", json!({"commands": [{"op": "spawn", "components": components}]}));
    done["spawned"][0].as_str().unwrap().to_string()
}

fn walker(session: &mut Session) -> String {
    spawn(session, json!({"Drift": {"step": 0.1}, "Transform": {}}))
}

fn set(id: &str, field: &str, value: f64) -> Json {
    json!({"op": "set", "id": id, "field": field, "value": value})
}

fn step(session: &mut Session, ticks: u64) -> Json {
    ok(session, "step", json!({"ticks": ticks}))
}

fn same(session: &mut Session) {
    let verified = ok(session, "verify", json!({}));
    assert_eq!(verified["same"], true, "{verified}");
    // One file per test: they run at the same time.
    let file = format!("{}.json", std::thread::current().name().expect("a test"));
    ok(session, "journal_save", json!({ "path": file }));
    let replayed = ok(session, "replay", json!({ "path": file }));
    assert_eq!(replayed["same"], true, "{replayed}");
}

#[test]
fn a_refused_command_leaves_no_trace() {
    let mut s = session();
    let ids: Vec<String> = (0..3).map(|_| walker(&mut s)).collect();
    let before = s.world().state_hash();
    let add = json!({"op": "add", "id": ids[0], "component": "Lamp", "values": {"watts": -1}});
    assert_eq!(tool(&mut s, &me(), "edit", json!({"commands": [add]})), Err(vec!["ecs.out_of_range".into()]));
    assert_eq!(s.world().state_hash(), before);
    step(&mut s, 5);
    same(&mut s);
}

#[test]
fn a_saved_journal_keeps_every_bit_of_a_number() {
    let mut s = session();
    let numbers = [6.039_200_425_569_941e-13, 5e38, -0.0, 0.1 + 0.2, f64::MIN_POSITIVE, 1e-310];
    for x in numbers {
        spawn(&mut s, json!({"Transform": {"position": [x, 0, 0]}}));
    }
    step(&mut s, 1);
    same(&mut s);
}

#[test]
fn a_branch_gives_the_identities_the_session_would() {
    let mut s = session();
    // After the checkpoint at tick 60, so that a branch has to replay what follows.
    step(&mut s, 60);
    let first = walker(&mut s);
    ok(&mut s, "edit", json!({"commands": [{"op": "despawn", "id": first}]}));
    // A transaction that is thrown away has used an ID too.
    let number = ok(&mut s, "begin", json!({}))["transaction"].clone();
    ok(&mut s, "edit", json!({"commands": [{"op": "spawn"}], "transaction": number}));
    ok(&mut s, "rollback", json!({"transaction": number}));
    step(&mut s, 10);
    let spawn_one = [Command::Spawn { id: None, components: Default::default() }];
    let branch = s.branch(70, &[spawn_one.to_vec()], 1).unwrap();
    s.submit(&me(), "live", &spawn_one).unwrap();
    step(&mut s, 1);
    assert_eq!(branch[0].hash, s.world().state_hash());
    same(&mut s);
}

#[test]
fn a_branch_counts_a_rule_from_when_it_was_added() {
    let mut s = session();
    walker(&mut s);
    step(&mut s, 100);
    let rule = json!({"name": "near", "check": "field", "with": ["Drift"], "field": "Transform.position[0]",
        "compare": "<", "value": 1, "allow_ticks": 50});
    ok(&mut s, "rule_add", json!({"rule": rule}));
    step(&mut s, 30);
    let branch = s.branch(110, &[Vec::new()], 100).unwrap();
    let live = step(&mut s, 100);
    assert_eq!(live["failures"][0]["tick"], 150);
    assert_eq!(branch[0].failures[0].tick, 150);
    // A rule of today is checked in a branch from before it was added.
    let early = s.branch(5, &[Vec::new()], 100).unwrap();
    // The walker passes x = 1 at tick 9, so the 51st failing tick is 59.
    assert_eq!(early[0].failures[0].tick, 59);
    ok(&mut s, "rule_remove", json!({"name": "near"}));
    step(&mut s, 1);
    same(&mut s);
}

#[test]
fn a_failure_checkpoint_shows_the_failure_after_a_refused_command() {
    let mut s = session();
    let ids: Vec<String> = (0..3).map(|_| walker(&mut s)).collect();
    let rule = Rule::from_json(
        s.world(),
        &json!({"name": "near", "check": "field", "with": ["Drift"], "field": "Transform.position[0]",
            "compare": "<", "value": 8}),
    )
    .unwrap();
    s.add_rule(&me(), rule).unwrap();
    step(&mut s, 70);
    let add = json!({"op": "add", "id": ids[0], "component": "Lamp", "values": {"watts": -1}});
    assert!(tool(&mut s, &me(), "edit", json!({"commands": [add]})).is_err());
    let report = step(&mut s, 100);
    let at = report["checkpoint"].as_u64().unwrap();
    let again = s.branch(at, &[Vec::new()], 1).unwrap();
    assert_eq!(again[0].failures.len(), report["failures"].as_array().unwrap().len());
    assert_eq!(format!("{:016x}", again[0].hash), report["hash"].as_str().unwrap());
}

#[test]
fn a_transaction_does_not_overwrite_what_it_did_not_see() {
    let mut s = session();
    let id = spawn(&mut s, json!({"Lamp": {"watts": 5}}));
    let write = |s: &mut Session, watts: f64, transaction: Option<&Json>| {
        let mut args = json!({"commands": [set(&id, "Lamp.watts", watts)]});
        if let Some(number) = transaction {
            args["transaction"] = number.clone();
        }
        ok(s, "edit", args);
    };
    // Writing what is already there is still a write.
    let number = ok(&mut s, "begin", json!({}))["transaction"].clone();
    write(&mut s, 5.0, Some(&number));
    write(&mut s, 7.0, None);
    assert_eq!(tool(&mut s, &me(), "commit", json!({"transaction": number})), Err(vec!["api.conflict".into()]));
    // Changed and changed back is changed.
    let number = ok(&mut s, "begin", json!({}))["transaction"].clone();
    write(&mut s, 9.0, Some(&number));
    write(&mut s, 8.0, None);
    write(&mut s, 7.0, None);
    assert_eq!(tool(&mut s, &me(), "commit", json!({"transaction": number})), Err(vec!["api.conflict".into()]));
}

#[test]
fn a_transaction_may_write_and_then_despawn() {
    let mut s = session();
    let id = spawn(&mut s, json!({"Lamp": {"watts": 5}}));
    let number = ok(&mut s, "begin", json!({}))["transaction"].clone();
    let commands = json!([set(&id, "Lamp.watts", 6.0), {"op": "despawn", "id": id}]);
    ok(&mut s, "edit", json!({"commands": commands, "transaction": number}));
    ok(&mut s, "commit", json!({"transaction": number}));
    assert!(s.world().is_empty());
}

#[test]
fn a_dry_run_sees_what_its_transaction_sees() {
    let mut s = session();
    let number = ok(&mut s, "begin", json!({}))["transaction"].clone();
    let spawn = json!({"commands": [{"op": "spawn", "components": {"Lamp": {}}}], "transaction": number});
    let id = ok(&mut s, "edit", spawn)["spawned"][0].as_str().unwrap().to_string();
    let dry = json!({"commands": [set(&id, "Lamp.watts", 3.0)], "transaction": number, "dry_run": true});
    let answer = ok(&mut s, "edit", dry);
    assert_eq!(answer["errors"], json!([]), "{answer}");
    assert_eq!(answer["would_change"].as_array().unwrap().len(), 1);
}

#[test]
fn history_and_writer_tell_of_undo_and_redo() {
    let mut s = session();
    let id = spawn(&mut s, json!({"Lamp": {"watts": 5}}));
    ok(&mut s, "edit", json!({"commands": [set(&id, "Lamp.watts", 9.0)], "label": "brighter"}));
    step(&mut s, 3);
    let other = Caller { name: "other".into(), rights: Rights::ALL };
    tool(&mut s, &other, "undo", json!({"force": true})).unwrap();
    let history = ok(&mut s, "history", json!({"id": id}));
    let newest = &history["items"][0];
    assert_eq!((&newest["by"], &newest["did"], &newest["tick"]), (&json!("other"), &json!("undo"), &json!(3)));
    assert_eq!((&newest["before"], &newest["after"]), (&json!(9.0), &json!(5.0)));
    let writer = ok(&mut s, "writer", json!({"id": id, "component": "Lamp"}));
    assert_eq!((&writer["by"], &writer["caller"]), (&json!("command"), &json!("other")));
    ok(&mut s, "redo", json!({}));
    assert_eq!(ok(&mut s, "history", json!({"id": id}))["items"][0]["did"], "redo");
    same(&mut s);
}

#[test]
fn the_number_of_threads_changes_nothing() {
    let run = |threads| {
        let mut s = session_with(threads);
        (0..3000).for_each(|_| drop(walker(&mut s)));
        step(&mut s, 20);
        s.world().state_hash()
    };
    assert_eq!(run(1), run(8));
}

#[test]
fn answers_stay_small_however_much_went_wrong() {
    let mut s = session();
    let lamp = |_| json!({"op": "spawn", "components": {"Lamp": {"watts": 600}}});
    ok(&mut s, "edit", json!({"commands": (0..5000).map(lamp).collect::<Vec<_>>()}));
    let rule = json!({"name": "dim", "check": "field", "field": "Lamp.watts", "compare": "<", "value": 500});
    ok(&mut s, "rule_add", json!({"rule": rule}));
    let stepped = step(&mut s, 1);
    assert_eq!(stepped["failures_total"], 5000);
    let rules = ok(&mut s, "rules", json!({}));
    let branched = ok(&mut s, "branch", json!({"ticks": 1, "branches": [[]]}));
    let bad = json!({"op": "despawn", "id": "00000000000000aa"});
    let mut yes = |_, _| true;
    let mut around = Around { folder: ".".as_ref(), progress: &mut yes };
    let args = json!({"commands": vec![bad; 5000]});
    let errors = call(&mut s, &me(), "edit", &args, &mut around).unwrap_err();
    assert!(errors.len() <= 51, "{}", errors.len());
    for answer in [&stepped, &rules, &branched] {
        assert!(answer.to_string().len() < 40_000, "{}", answer.to_string().len());
    }
    // A large scene comes in parts that join up to the whole.
    let (mut text, mut cursor) = (String::new(), None::<String>);
    loop {
        let args = cursor.map_or_else(|| json!({}), |c| json!({ "cursor": c }));
        let part = ok(&mut s, "scene_save", args);
        assert!(part.to_string().len() < 60_000);
        text.push_str(part["scene"].as_str().unwrap());
        cursor = part["next"].as_str().map(String::from);
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(text.matches("Lamp.watts = 600.0").count(), 5000);
}

#[test]
fn files_stay_where_they_belong() {
    let folder = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("files");
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(folder.join(".claude")).unwrap();
    std::fs::write(folder.join("package.json"), "{\"name\":\"mine\"}").unwrap();
    let mut s = session();
    let writer = Caller { name: "w".into(), rights: Rights { read: true, write: true, execute: false } };
    for path in [".claude/settings.json", "package.json", "x.txt:a.json", "../up.json", "sub/.hidden.valk"] {
        for name in ["journal_save", "scene_save"] {
            let mut yes = |_, _| true;
            let mut around = Around { folder: &folder, progress: &mut yes };
            let refused = call(&mut s, &writer, name, &json!({ "path": path }), &mut around);
            assert_eq!(refused.unwrap_err()[0].code(), "api.bad_path", "{name} {path}");
        }
    }
    assert_eq!(std::fs::read_to_string(folder.join("package.json")).unwrap(), "{\"name\":\"mine\"}");
}

#[test]
fn a_scene_read_in_parts_is_never_stitched_from_two_states() {
    let mut s = session();
    let lamp = |_| json!({"op": "spawn", "components": {"Lamp": {"watts": 600}}});
    let done = ok(&mut s, "edit", json!({"commands": (0..2000).map(lamp).collect::<Vec<_>>()}));
    let first = ok(&mut s, "scene_save", json!({}));
    let cursor = first["next"].clone();
    ok(&mut s, "edit", json!({"commands": [set(done["spawned"][0].as_str().unwrap(), "Lamp.watts", 7.0)]}));
    let refused = tool(&mut s, &me(), "scene_save", json!({ "cursor": cursor }));
    assert_eq!(refused, Err(vec!["api.stale".into()]));
}

#[test]
fn errors_are_counted_once_through_call() {
    let mut s = session();
    let bad = json!({"op": "despawn", "id": "00000000000000aa"});
    let mut yes = |_, _| true;
    let mut around = Around { folder: ".".as_ref(), progress: &mut yes };
    let args = json!({"name": "edit", "args": {"commands": vec![bad; 500]}});
    let errors = call(&mut s, &me(), "call", &args, &mut around).unwrap_err();
    assert_eq!(errors.len(), 51);
    assert!(errors[50].message().starts_with("450 more"), "{}", errors[50].message());
}

#[test]
fn many_branches_do_not_make_a_huge_answer() {
    let mut s = session();
    let lamp = |_| json!({"op": "spawn", "components": {"Lamp": {"watts": 600}}});
    ok(&mut s, "edit", json!({"commands": (0..100).map(lamp).collect::<Vec<_>>()}));
    let rule = json!({"name": "dim", "check": "field", "field": "Lamp.watts", "compare": "<", "value": 500});
    ok(&mut s, "rule_add", json!({"rule": rule}));
    let branches = vec![Vec::<Json>::new(); 64];
    let answer = ok(&mut s, "branch", json!({"ticks": 1, "branches": branches}));
    assert!(answer.to_string().len() < 40_000, "{}", answer.to_string().len());
    assert_eq!(answer["branches"][63]["failures_total"], 100);
}

#[test]
fn a_damaged_journal_is_refused_rather_than_followed() {
    let mut s = session();
    ok(&mut s, "edit", json!({"commands": [{"op": "spawn"}]}));
    step(&mut s, 1);
    let journal = s.journal().to_text().replace("{\"ids\":1}", "{\"ids\":18000000000000000000}");
    let refused = s.replay(&journal).unwrap_err();
    assert_eq!(refused[0].code(), "api.bad_journal");
}

//! The door for changes, as agents use it.

use serde_json::{Value as Json, json};
use std::sync::Arc;
use valkyrie_control::{Action, Answer, Around, Caller, Command, Limits, Rights, Rule, Session, Values, call};
use valkyrie_ecs::{Commands, Component, Entity, Log, Query, Random, Schedule, StableId, Time, Value, With, World};
use valkyrie_engine::{Empty, Game, InStage, Settings, Stage};
use valkyrie_scene::{Parent, Raw, Transform};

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
            .add("drift", |mut q: Query<(&Drift, &mut Transform)>, mut rng: Random, mut log: Log| {
                q.for_each_page(|(drift, mut transform)| {
                    for (d, t) in drift.iter().zip(transform.iter_mut()) {
                        t.position[0] += d.step + f64::from(rng.unit_f32()) * 0.001;
                    }
                });
                log.info(None, "drifted");
            })
            .in_stage(Stage::Game);
    }
}

fn actions() -> Vec<Action> {
    vec![Action {
        name: "row_of_lamps",
        purpose: "Spawns lamps in a row.",
        args: &[("count", valkyrie_ecs::FieldKind::U32, "how many")],
        run: Arc::new(|_: &World, args: &Values| {
            let count: u32 = match &args["count"] {
                Raw::Word(w) => w.parse().unwrap_or(0),
                _ => 0,
            };
            let lamp = |i: u32| {
                let mut transform = Values::new();
                transform.insert("position".into(), format!("[{i}, 3, 0]").parse().expect("a list"));
                Command::Spawn {
                    id: None,
                    components: [("Lamp".to_string(), Values::new()), ("Transform".to_string(), transform)].into(),
                }
            };
            Ok((0..count).map(lamp).collect())
        }),
    }]
}

fn session() -> Session {
    Session::new(Settings { seed: 9, ..Settings::default() }, Arc::new(Town), actions()).unwrap()
}

fn tool(session: &mut Session, caller: &Caller, name: &str, args: Json) -> Result<Json, Vec<String>> {
    let mut yes = |_, _| true;
    let mut around = Around { folder: ".".as_ref(), progress: &mut yes };
    call(session, caller, name, &args, &mut around)
        .map_err(|errors| errors.iter().map(|e| e.code().to_string()).collect())
}

fn ok(session: &mut Session, name: &str, args: Json) -> Json {
    tool(session, &Caller::local("me"), name, args).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn watts_of(entity: &Json) -> f64 {
    entity["fields"]["Lamp.watts"].as_f64().expect("a lamp")
}

fn lamps(session: &mut Session, count: u32) -> Vec<String> {
    let call = json!({"op": "call", "name": "row_of_lamps", "args": {"count": count}});
    let done = ok(session, "edit", json!({"commands": [call], "label": "lamps"}));
    done["spawned"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect()
}

#[test]
fn a_command_cannot_claim_an_identity_or_a_right() {
    let mut s = session();
    let reader = Caller { name: "reader".into(), rights: Rights::READ };
    let spawn = json!({"commands": [{"op": "spawn"}]});
    assert_eq!(tool(&mut s, &reader, "edit", spawn.clone()), Err(vec!["api.not_allowed".into()]));
    assert_eq!(tool(&mut s, &reader, "step", json!({})), Err(vec!["api.not_allowed".into()]));
    assert_eq!(
        tool(&mut s, &reader, "call", json!({"name": "edit", "args": spawn})),
        Err(vec!["api.not_allowed".into()])
    );
    for (args, code) in [
        (json!({"commands": [{"op": "spawn", "as": "admin"}]}), "api.bad_command"),
        (json!({"commands": [{"op": "spawn"}], "caller": "admin"}), "api.bad_argument"),
    ] {
        assert_eq!(tool(&mut s, &reader, "edit", args.clone()), Err(vec!["api.not_allowed".into()]));
        assert_eq!(tool(&mut s, &Caller::local("x"), "edit", args), Err(vec![code.into()]));
    }
    assert!(s.world().is_empty());
}

#[test]
fn a_batch_is_all_or_nothing_and_says_every_error() {
    let mut s = session();
    let ids = lamps(&mut s, 2);
    let before = s.world().state_hash();
    let commands = json!([
        {"op": "set", "id": ids[0], "field": "Lamp.watts", "value": 40},
        {"op": "set", "id": ids[0], "field": "Lamp.watts", "value": -1},
        {"op": "despawn", "id": "00000000000000aa"},
    ]);
    let errors = tool(&mut s, &Caller::local("me"), "edit", json!({"commands": commands})).unwrap_err();
    assert_eq!(errors, ["ecs.out_of_range", "api.no_entity"]);
    assert_eq!(s.world().state_hash(), before);
    let dry = ok(&mut s, "edit", json!({"commands": commands, "dry_run": true}));
    assert_eq!(dry["errors"].as_array().unwrap().len(), 2);
    assert_eq!(dry["would_change"].as_array().unwrap().len(), 1);
    assert_eq!(s.world().state_hash(), before);
}

#[test]
fn undo_and_redo_take_one_step_at_a_time() {
    let mut s = session();
    let ids = lamps(&mut s, 3);
    let watts = |s: &mut Session| watts_of(&ok(s, "get", json!({"id": ids[0]})));
    let set = json!({"op": "set", "id": ids[0], "field": "Lamp.watts", "value": 60});
    ok(&mut s, "edit", json!({"commands": [set], "label": "brighter"}));
    let remove = json!({"op": "remove", "id": ids[1], "component": "Lamp"});
    let gone = json!({"op": "despawn", "id": ids[2]});
    ok(&mut s, "edit", json!({"commands": [remove, gone], "label": "tidy"}));
    let after = s.world().state_hash();
    assert_eq!(ok(&mut s, "undo", json!({}))["label"], "tidy");
    assert_eq!(s.world().len(), 3);
    assert_eq!(ok(&mut s, "undo", json!({}))["label"], "brighter");
    assert_eq!(watts(&mut s), 0.0);
    ok(&mut s, "redo", json!({}));
    ok(&mut s, "redo", json!({}));
    assert_eq!(watts(&mut s), 60.0);
    assert_eq!(s.world().state_hash(), after);
    assert_eq!(tool(&mut s, &Caller::local("me"), "redo", json!({})), Err(vec!["api.nothing_there".into()]));
}

#[test]
fn a_transaction_is_seen_only_by_itself_and_refused_when_stale() {
    let mut s = session();
    let ids = lamps(&mut s, 1);
    let (a, b) = (Caller::local("a"), Caller::local("b"));
    let set = |watts| json!({"op": "set", "id": ids[0], "field": "Lamp.watts", "value": watts});
    let n = tool(&mut s, &a, "begin", json!({})).unwrap()["transaction"].as_u64().unwrap();
    tool(&mut s, &a, "edit", json!({"commands": [set(5)], "transaction": n})).unwrap();
    let inside = tool(&mut s, &a, "get", json!({"id": ids[0], "transaction": n})).unwrap();
    let outside = tool(&mut s, &b, "get", json!({"id": ids[0]})).unwrap();
    assert_eq!((watts_of(&inside), watts_of(&outside)), (5.0, 0.0));
    assert_eq!(tool(&mut s, &b, "commit", json!({"transaction": n})), Err(vec!["api.no_transaction".into()]));
    tool(&mut s, &b, "edit", json!({"commands": [set(9)]})).unwrap();
    assert_eq!(tool(&mut s, &a, "commit", json!({"transaction": n})), Err(vec!["api.conflict".into()]));
    assert_eq!(watts_of(&tool(&mut s, &b, "get", json!({"id": ids[0]})).unwrap()), 9.0);
    let stale = json!({"op": "set", "id": ids[0], "field": "Lamp.watts", "value": 1, "expect": 0});
    assert_eq!(tool(&mut s, &a, "edit", json!({"commands": [stale]})), Err(vec!["api.stale".into()]));
    // A spawn inside a transaction keeps its ID when committed.
    let n = tool(&mut s, &a, "begin", json!({})).unwrap()["transaction"].as_u64().unwrap();
    let made = tool(&mut s, &a, "edit", json!({"commands": [{"op": "spawn"}], "transaction": n})).unwrap();
    let id = made["spawned"][0].clone();
    lamps(&mut s, 2);
    tool(&mut s, &a, "commit", json!({"transaction": n})).unwrap();
    tool(&mut s, &a, "get", json!({"id": id})).unwrap();
}

/// Spike 7: eight agents, 300 edits each, on 240 fields. All of them think at once: each
/// reads a value and later writes it back one higher, while the others have written. A write
/// based on an old value is refused and tried again. Nothing may be lost. The spike, with real
/// threads, needed 64 retries.
#[test]
fn eight_agents_lose_no_edit() {
    let mut s = session();
    let ids = lamps(&mut s, 240);
    let mut rng = valkyrie_core::SplitMix64(7);
    let callers: Vec<Caller> = (0..8).map(|a| Caller::local(&format!("agent-{a}"))).collect();
    let read = |s: &mut Session, caller: &Caller, lamp: usize| {
        let found = tool(s, caller, "get", json!({"id": ids[lamp]})).unwrap();
        (lamp, watts_of(&found) as u64)
    };
    let mut holding: Vec<(usize, u64)> = Vec::new();
    for caller in &callers {
        let lamp = (rng.next_u64() % 240) as usize;
        holding.push(read(&mut s, caller, lamp));
    }
    let mut done = [0usize; 8];
    let mut retries = 0;
    while done.iter().any(|d| *d < 300) {
        let agent = (rng.next_u64() % 8) as usize;
        if done[agent] >= 300 {
            continue;
        }
        let (lamp, watts) = holding[agent];
        let set = json!({"op": "set", "id": ids[lamp], "field": "Lamp.watts", "value": watts + 1, "expect": watts});
        let next = match tool(&mut s, &callers[agent], "edit", json!({"commands": [set]})) {
            Ok(_) => {
                done[agent] += 1;
                (rng.next_u64() % 240) as usize
            }
            Err(e) => {
                assert_eq!(e, ["api.stale"]);
                retries += 1;
                lamp
            }
        };
        holding[agent] = read(&mut s, &callers[agent], next);
    }
    let total: f64 = s.world().column_values("Lamp", "watts").unwrap().iter().filter_map(|v| v.1.as_f64()).sum();
    assert_eq!(total, 2400.0);
    println!("retries: {retries}");
    assert!((1..100).contains(&retries), "{retries} retries");
}

#[test]
fn queued_commands_apply_at_the_next_tick_in_order() {
    let run = || {
        let mut s = session();
        let ids = lamps(&mut s, 1);
        let me = Caller::local("me");
        let set = |watts: &str| Command::Set {
            id: ids[0].parse().unwrap(),
            field: "Lamp.watts".into(),
            value: Raw::Word(watts.into()),
            expect: None,
        };
        let first = s.queue(&me, vec![set("1")]).unwrap();
        let second = s.queue(&me, vec![set("2"), set("-4")]).unwrap();
        let third = s.queue(&me, vec![set("3")]).unwrap();
        assert!(s.answers(&me).is_empty());
        s.advance(1, &mut |_, _| true).unwrap();
        let answers = s.answers(&me);
        let said: Vec<(u64, bool)> = answers
            .iter()
            .map(|a| match a {
                Answer::Done(o) => (o.request, true),
                Answer::Refused { request, .. } => (*request, false),
            })
            .collect();
        assert_eq!(said, [(first, true), (second, false), (third, true)]);
        s.world().state_hash()
    };
    assert_eq!(run(), run());
}

#[test]
fn limits_are_per_caller() {
    let mut s = session();
    s.set_limits(Limits { queued: 2, bytes: 200, per_second: 4 });
    let spawn = Command::Spawn { id: None, components: Default::default() };
    let (a, b) = (Caller::local("a"), Caller::local("b"));
    s.queue(&a, vec![spawn.clone(), spawn.clone()]).unwrap();
    assert_eq!(s.queue(&a, vec![spawn.clone()]).unwrap_err().code(), "api.queue_full");
    s.queue(&b, vec![spawn.clone()]).unwrap();
    let big = vec![spawn.clone(); 20];
    assert_eq!(s.queue(&b, big).unwrap_err().code(), "api.too_large");
    let errors = s.submit(&b, "x", &vec![spawn; 4]).unwrap_err();
    assert_eq!(errors[0].code(), "api.too_fast");
}

#[test]
fn a_session_replays_and_twenty_branches_agree() {
    let mut s = session();
    s.set_checkpoint_every(10);
    let ids = lamps(&mut s, 5);
    let drift = json!({"op": "add", "id": ids[0], "component": "Drift", "values": {"step": 0.5}});
    ok(&mut s, "edit", json!({"commands": [drift]}));
    ok(&mut s, "step", json!({"ticks": 25}));
    ok(&mut s, "edit", json!({"commands": [{"op": "despawn", "id": ids[3]}]}));
    ok(&mut s, "undo", json!({}));
    ok(&mut s, "step", json!({"seconds": 0.5}));
    assert_eq!(s.tick(), 55);
    assert_eq!(ok(&mut s, "verify", json!({})), json!({"same": true, "ticks": 55}));
    assert_eq!(ok(&mut s, "verify", json!({"from": 30})), json!({"same": true, "ticks": 25}));
    let journal = s.journal().to_text();
    assert_eq!(s.replay(&journal).unwrap().difference, None);

    let branches: Vec<Vec<Command>> = vec![Vec::new(); 20];
    let results = s.branch(30, &branches, 25).unwrap();
    let here = s.world().state_hash();
    assert!(results.iter().all(|r| r.hash == results[0].hash && r.tick == 55));
    assert_eq!(results[0].hash, here, "a branch with no change ends where the session did");
    assert_eq!(s.world().state_hash(), here);

    let other = journal.replace("\"engine\":\"", "\"engine\":\"0.0.0-");
    assert_eq!(s.replay(&other).unwrap_err()[0].code(), "api.journal_version");
    // A journal that was changed is caught at the tick and part where it matters.
    let tampered = journal.replace("\"step\":\"0.5\"", "\"step\":\"0.25\"");
    assert_ne!(tampered, journal);
    let difference = s.replay(&tampered).unwrap().difference.unwrap();
    assert_eq!(difference.tick, 0);
    assert!(difference.parts.contains(&"Drift".to_string()), "{:?}", difference.parts);
}

#[test]
fn a_broken_rule_stops_the_run_and_leaves_a_checkpoint_that_shows_it_again() {
    let mut s = session();
    let ids = lamps(&mut s, 2);
    let drift = json!({"op": "add", "id": ids[1], "component": "Drift", "values": {"step": 1}});
    ok(&mut s, "edit", json!({"commands": [drift]}));
    ok(
        &mut s,
        "rule_add",
        json!({"rule": {"name": "stay near", "check": "field",
        "with": ["Lamp"], "field": "Transform.position[0]", "compare": "<", "value": 10}}),
    );
    let stopped = ok(&mut s, "step", json!({"ticks": 100}));
    assert_eq!(stopped["failures"][0]["entity"], json!(ids[1]));
    assert_eq!(stopped["failures"][0]["rule"], "stay near");
    let checkpoint = stopped["checkpoint"].as_u64().unwrap();
    assert!(s.checkpoints().contains(&checkpoint));
    let again = ok(&mut s, "branch", json!({"from": checkpoint, "ticks": 5, "branches": [[]]}));
    assert_eq!(again["branches"][0]["failures"][0]["entity"], json!(ids[1]));
    assert_eq!(again["branches"][0]["tick"], json!(checkpoint + 1));
    // From the failure to the entity, its changes and who wrote it.
    let history = ok(&mut s, "history", json!({"id": ids[1]}));
    assert!(history["total"].as_u64().unwrap() >= 2);
    let writer = ok(&mut s, "writer", json!({"id": ids[1], "component": "Transform"}));
    assert_eq!((writer["by"].clone(), writer["system"].clone()), (json!("system"), json!("drift")));
    let writer = ok(&mut s, "writer", json!({"id": ids[1], "component": "Drift"}));
    assert_eq!(writer["by"], "command");
}

#[test]
fn built_in_rules_find_what_they_name() {
    let mut s = session();
    let ids = lamps(&mut s, 2);
    for rule in [
        json!({"name": "finite", "check": "finite"}),
        json!({"name": "inside", "check": "inside_world", "limit": 100}),
        json!({"name": "speed", "check": "speed", "max": 30}),
        json!({"name": "parents", "check": "parents_exist"}),
    ] {
        ok(&mut s, "rule_add", json!({ "rule": rule }));
    }
    assert!(ok(&mut s, "step", json!({"ticks": 3}))["failures"].is_null());
    let far = json!({"op": "set", "id": ids[0], "field": "Transform.position", "value": [200, "NaN", 0]});
    ok(&mut s, "edit", json!({"commands": [far]}));
    let fast = json!({"op": "add", "id": ids[1], "component": "Drift", "values": {"step": 1}});
    ok(&mut s, "edit", json!({"commands": [fast]}));
    let stopped = ok(&mut s, "step", json!({}));
    let rules: Vec<&str> =
        stopped["failures"].as_array().unwrap().iter().map(|f| f["rule"].as_str().unwrap()).collect();
    assert_eq!(rules, ["finite", "inside", "speed"]);
    let rule = Rule::from_json(s.world(), &json!({"name": "x", "check": "finite", "limit": 1}));
    assert_eq!(rule.unwrap_err().code(), "api.bad_rule");
}

#[test]
fn answers_are_paged_and_tools_can_be_found() {
    let mut s = session();
    lamps(&mut s, 120);
    let first = ok(&mut s, "query", json!({"with": ["Lamp"], "fields": ["Lamp.watts"]}));
    assert_eq!((first["items"].as_array().unwrap().len(), first["total"].clone()), (50, json!(120)));
    let last = ok(&mut s, "query", json!({"with": ["Lamp"], "cursor": "100"}));
    assert_eq!(last["items"].as_array().unwrap().len(), 20);
    assert!(last["next"].is_null() && first["next"] == "50");
    let found = ok(&mut s, "tools", json!({"search": "journal"}));
    assert!(found["total"].as_u64().unwrap() >= 2);
    let one = ok(&mut s, "tools", json!({"name": "branch"}));
    assert_eq!(one["items"][0]["arguments"]["required"], json!(["ticks", "branches"]));
    let status = ok(&mut s, "call", json!({"name": "performance"}));
    assert!(status["component_bytes"]["Lamp"].as_u64().unwrap() > 0);
    ok(&mut s, "step", json!({}));
    let logs = ok(&mut s, "logs", json!({"system": "drift"}));
    assert_eq!(logs["items"][0]["message"], "drifted");
    let watch = json!({"name": "w", "with": ["Lamp"], "fields": ["Lamp.watts"]});
    assert_eq!(ok(&mut s, "watch", watch.clone())["total"], 120);
    assert_eq!(ok(&mut s, "watch", watch.clone())["total"], 0);
    let id = first["items"][0]["id"].clone();
    ok(&mut s, "edit", json!({"commands": [{"op": "set", "id": id, "field": "Lamp.watts", "value": 7}]}));
    assert_eq!(ok(&mut s, "watch", watch)["items"][0]["changed"]["Lamp.watts"], 7.0);
    let refused = tool(&mut s, &Caller::local("me"), "scene_save", json!({"path": "../x.valk"}));
    assert_eq!(refused, Err(vec!["api.bad_path".into()]));
    assert!(ok(&mut s, "scene_save", json!({}))["scene"].as_str().unwrap().contains("Lamp.watts = 7"));
    let value = s.world().column_values("Lamp", "watts").unwrap()[0].1.clone();
    assert!(matches!(value, Value::F32(_)));
}

#[test]
fn a_wrong_field_says_which_fields_there_are() {
    let mut s = session();
    lamps(&mut s, 1);
    let mut fix = |field: &str| {
        let mut yes = |_, _| true;
        let mut around = Around { folder: ".".as_ref(), progress: &mut yes };
        let args = json!({"where": [{"field": field, "compare": ">", "value": 0}]});
        let errors = call(&mut s, &Caller::local("me"), "query", &args, &mut around).unwrap_err();
        errors[0].fix().to_string()
    };
    assert_eq!(fix("Lamp.power"), "`Lamp` has: watts");
    assert_eq!(fix("Lamp"), "name a field of it, such as Lamp.watts");
    // To show, a component alone means all its fields.
    let rows = ok(&mut s, "query", json!({"fields": ["Lamp"]}));
    assert_eq!(rows["items"][0]["Lamp.watts"], 0.0);
}

/// Hangs a child on the first lamp at tick 2, or lets what drifts ride on entity 1 at tick 5.
struct Hang {
    ride: bool,
}

impl Game for Hang {
    fn name(&self) -> &str {
        "hang"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Lamp>()?;
        world.register::<Drift>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        fn hang(mut q: Query<StableId, With<Lamp>>, time: Time, mut commands: Commands) {
            if time.tick.0 == 2 {
                q.for_each_page(|ids| {
                    commands.spawn((Transform::default(), Parent { entity: ids[0] }));
                });
            }
        }
        fn ride(mut q: Query<(Entity, &mut Transform), With<Drift>>, time: Time, mut commands: Commands) {
            if time.tick.0 == 5 {
                q.for_each_page(|(entities, mut places)| {
                    places[0].position = [0.0, 1.0, 0.0];
                    commands.insert(entities[0], Parent { entity: StableId::new(1) });
                });
            }
        }
        if self.ride {
            schedule.add("ride", ride).in_stage(Stage::Game);
        } else {
            schedule.add("hang", hang).in_stage(Stage::Game);
        }
    }
}

fn hanging(ride: bool) -> Session {
    Session::new(Settings::default(), Arc::new(Hang { ride }), Vec::new()).unwrap()
}

#[test]
fn a_refused_undo_changes_nothing() {
    let mut s = hanging(false);
    let lamp = json!({"op": "spawn", "components": {"Lamp": {}, "Transform": {}}});
    ok(&mut s, "edit", json!({"commands": [lamp]}));
    ok(&mut s, "step", json!({"ticks": 5}));
    let before = s.world().state_hash();
    // The lamp has a child by now, so taking its spawn back would leave an orphan.
    assert_eq!(tool(&mut s, &Caller::local("me"), "undo", json!({})), Err(vec!["scene.missing_parent".into()]));
    assert_eq!(s.world().state_hash(), before);
    ok(&mut s, "step", json!({"ticks": 5}));
    assert_eq!(ok(&mut s, "verify", json!({}))["same"], true);
}

fn placed(id: &str, x: f64, y: f64, more: Json) -> Json {
    let mut parts = json!({"Transform": {"position": [x, y, 0]}});
    parts.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
    json!({"op": "spawn", "id": id, "components": parts})
}

#[test]
fn rules_about_places_measure_in_the_world_not_from_the_parent() {
    let (car, crate_) = ("0000000000000001", "0000000000000002");

    // Loading a crate onto a car changes its numbers but not its place.
    let mut s = hanging(true);
    let commands = [placed(car, 100.0, 0.0, json!({})), placed(crate_, 100.0, 1.0, json!({"Drift": {}}))];
    ok(&mut s, "edit", json!({ "commands": commands }));
    ok(&mut s, "rule_add", json!({"rule": {"name": "fast", "check": "speed", "max": 20}}));
    assert_eq!(ok(&mut s, "step", json!({"ticks": 10}))["ran"], 10);

    // 900 m from a parent that is itself at 900 m is 1800 m out.
    let mut s = hanging(true);
    let commands = [placed(car, 900.0, 0.0, json!({})), placed(crate_, 900.0, 0.0, json!({"Parent": {"entity": car}}))];
    ok(&mut s, "edit", json!({ "commands": commands }));
    ok(&mut s, "rule_add", json!({"rule": {"name": "in", "check": "inside_world", "limit": 1000}}));
    assert_eq!(ok(&mut s, "step", json!({}))["failures"][0]["entity"], crate_);
}

#[test]
fn input_and_tuning_change_through_commands_and_replay() {
    let settings = Settings {
        input: Some(r#"{"jump": {"keys": ["Space"]}}"#.into()),
        tuning: Some(r#"{"height": {"value": 1.0, "min": 0.0, "max": 2.0, "units": "m", "docs": "How high."}}"#.into()),
        ..Settings::default()
    };
    let mut s = Session::new(settings, Arc::new(Empty), Vec::new()).unwrap();
    ok(&mut s, "step", json!({"ticks": 3}));
    let press = json!({"op": "input", "action": "jump", "value": 1});
    let tune = json!({"op": "tune", "name": "height", "value": 1.5});
    ok(&mut s, "edit", json!({"commands": [press, tune]}));
    ok(&mut s, "step", json!({"ticks": 3}));
    let state = ok(&mut s, "summary", json!({}));
    assert_eq!(state["tuning"]["height"]["value"], 1.5);
    assert_eq!(state["input"]["jump"], 1.0);
    assert_eq!(ok(&mut s, "verify", json!({}))["same"], true);

    // A refused value leaves the rest of its batch undone too.
    let bad = json!({"op": "tune", "name": "height", "value": 5});
    let release = json!({"op": "input", "action": "jump", "value": 0});
    let refused = tool(&mut s, &Caller::local("me"), "edit", json!({"commands": [release, bad]}));
    assert_eq!(refused, Err(vec!["tuning.out_of_range".into()]));
    assert_eq!(ok(&mut s, "summary", json!({}))["input"]["jump"], 1.0);

    // The journal carries the files, so it replays in a session that was given them.
    let journal = s.journal().to_text();
    assert!(journal.contains("How high."), "{journal}");
    assert!(s.replay(&journal).unwrap().difference.is_none());

    let folder = std::env::temp_dir().join(format!("valk-tune-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let mut yes = |_, _| true;
    let mut around = Around { folder: &folder, progress: &mut yes };
    call(&mut s, &Caller::local("me"), "tune_save", &json!({"file": "tuning.json"}), &mut around).unwrap();
    let written = std::fs::read_to_string(folder.join("tuning.json")).unwrap();
    assert!(written.contains("1.5"), "{written}");
    std::fs::remove_dir_all(folder).unwrap();
}

#[test]
fn what_a_player_presses_is_recorded_and_replays() {
    use valkyrie_engine::Playable;
    let settings = Settings { input: Some(r#"{"jump": {"keys": ["Space"]}}"#.into()), ..Settings::default() };
    let mut s = Session::new(settings, Arc::new(Empty), Vec::new()).unwrap();
    assert_eq!((s.rate(), s.bindings()[0].name.as_str()), (60, "jump"));
    for tick in 0..12 {
        if tick == 3 {
            s.press("jump", 1.0).unwrap();
        }
        if tick == 8 {
            s.press("jump", 0.0).unwrap();
        }
        Playable::tick(&mut s).unwrap();
    }
    assert_eq!((s.tick(), Playable::snapshot(&mut s).unwrap().tick), (12, 12));
    assert_eq!(ok(&mut s, "verify", json!({}))["same"], true);
    assert_eq!(s.journal().to_text().matches("\"jump\"").count(), 2, "the press and the release");

    // A press of something the game has no control for stops the play, loudly.
    s.press("fly", 1.0).unwrap();
    assert_eq!(Playable::tick(&mut s).unwrap_err().code(), "input.no_such_action");
}

/// A game whose only system panics, and which can be reloaded.
struct Broken;

impl valkyrie_engine::Game for Broken {
    fn name(&self) -> &str {
        "broken"
    }
    fn register(&self, _: &mut valkyrie_ecs::World) -> valkyrie_core::Result<()> {
        Ok(())
    }
    fn systems(&self, schedule: &mut valkyrie_ecs::Schedule) {
        schedule.add("falls_over", || panic!("on purpose"));
    }
    fn reload(&self, _: &mut valkyrie_ecs::World) -> valkyrie_core::Result<Vec<String>> {
        Ok(Vec::new())
    }
}

#[test]
fn reload_says_when_the_session_has_stopped_and_cannot_go_on() {
    let build: valkyrie_control::Builder = Arc::new(|| Ok(valkyrie_control::Reload::code(Arc::new(Renamed("rolled")))));
    let session = Session::new(Settings::default(), Arc::new(Broken), Vec::new()).unwrap();
    let mut s = session.with_builder(build);
    assert!(tool(&mut s, &Caller::local("me"), "step", json!({})).is_err());
    let done = ok(&mut s, "reload", json!({}));
    assert!(done["stopped"].as_str().unwrap().contains("start the session again"), "{done}");
}

/// A game with one component, whose only field a reload renames.
struct Renamed(&'static str);

impl Renamed {
    fn cart(&self) -> valkyrie_ecs::ComponentSpec {
        let field = valkyrie_ecs::FieldSpec {
            name: self.0.into(),
            docs: "How far.".into(),
            kind: valkyrie_ecs::FieldKind::F64,
            units: "m".into(),
            min: None,
            max: None,
            default: None,
        };
        valkyrie_ecs::ComponentSpec { name: "Cart".into(), version: 1, docs: "A cart.".into(), fields: vec![field] }
    }
}

impl valkyrie_engine::Game for Renamed {
    fn name(&self) -> &str {
        self.0
    }
    fn register(&self, world: &mut valkyrie_ecs::World) -> valkyrie_core::Result<()> {
        world.register_dynamic(&self.cart()).map(drop)
    }
    fn systems(&self, _: &mut valkyrie_ecs::Schedule) {}
    fn reload(&self, world: &mut valkyrie_ecs::World) -> valkyrie_core::Result<Vec<String>> {
        world.change_component(&self.cart())
    }
}

/// A session of the game with `travelled`, a cart in it, then reloaded to `rolled`.
fn renamed_half_way(rule: bool) -> Session {
    let mut s = Session::new(Settings::default(), Arc::new(Renamed("travelled")), Vec::new()).unwrap();
    let cart = json!({"op": "spawn", "components": {"Cart": {"travelled": 1.0}}});
    ok(&mut s, "edit", json!({"commands": [cart]}));
    if rule {
        let sane = json!({"name": "near", "check": "field", "field": "Cart.travelled", "compare": "<", "value": 100.0});
        ok(&mut s, "rule_add", json!({ "rule": sane }));
    }
    ok(&mut s, "step", json!({"ticks": 2}));
    s.reload(&Caller::local("me"), valkyrie_control::Reload::code(Arc::new(Renamed("rolled")))).unwrap();
    s
}

#[test]
fn a_journal_replays_across_a_renamed_field() {
    let mut s = renamed_half_way(false);
    ok(&mut s, "step", json!({"ticks": 2}));
    let journal = s.journal().to_text();
    let report = s.replay(&journal).unwrap();
    assert_eq!((report.ticks, report.difference.is_none()), (4, true));
}

#[test]
fn a_rule_on_a_field_that_is_gone_fails_as_a_rule() {
    let mut s = renamed_half_way(true);
    let done = ok(&mut s, "step", json!({"ticks": 3}));
    assert_eq!(done["ran"], 1, "it stops at the tick that broke the rule: {done}");
    assert_eq!(done["failures"][0]["rule"], "near");
    assert!(done["failures"][0]["found"].as_str().unwrap().contains("travelled"), "{done}");
    // Told once, like any rule, and the run can be repeated.
    assert_eq!(ok(&mut s, "step", json!({"ticks": 2}))["ran"], 2);
    assert_eq!(ok(&mut s, "verify", json!({}))["same"], true);
    let journal = s.journal().to_text();
    assert!(s.replay(&journal).unwrap().difference.is_none());
}

#[test]
fn undo_leaves_another_callers_change_alone_unless_forced() {
    let mut s = session();
    let (alice, bob) = (Caller::local("alice"), Caller::local("bob"));
    let lamp = json!({"op": "spawn", "components": {"Lamp": {}}});
    tool(&mut s, &alice, "edit", json!({"label": "a lamp", "commands": [lamp]})).unwrap();
    let with = s.world().state_hash();
    let refused = Err(vec!["api.others_change".to_string()]);
    assert_eq!(tool(&mut s, &bob, "undo", json!({})), refused);
    assert_eq!(s.world().state_hash(), with);
    assert_eq!(tool(&mut s, &bob, "undo", json!({"force": true})).unwrap()["label"], "a lamp");
    // It is still Alice's change that Bob would make again.
    assert_eq!(tool(&mut s, &bob, "redo", json!({})), refused);
    assert_eq!(tool(&mut s, &alice, "redo", json!({})).unwrap()["label"], "a lamp");
    assert_eq!(s.world().state_hash(), with);
    assert_eq!(s.verify(0).unwrap().difference, None);
}

#[test]
fn restore_goes_back_to_a_tick_and_the_session_goes_on_from_there() {
    let mut s = session();
    let drifting = json!({"op": "spawn", "components": {"Drift": {"step": 0.1}, "Transform": {}}});
    ok(&mut s, "edit", json!({"commands": [drifting.clone()]}));
    ok(&mut s, "step", json!({"ticks": 70}));
    let then = ok(&mut s, "step", json!({"ticks": 25}))["hash"].clone();
    ok(&mut s, "edit", json!({"label": "another", "commands": [drifting]}));
    let later = ok(&mut s, "step", json!({"ticks": 60}))["hash"].clone();

    // To between two checkpoints, with a command given at that very tick.
    let back = ok(&mut s, "restore", json!({"tick": 95}));
    assert_eq!((back["tick"].clone(), s.tick(), s.world().len()), (json!(95), 95, 2));
    assert!(s.checkpoints().iter().all(|&t| t <= 95), "{:?}", s.checkpoints());
    // Going on gives the same ticks as before, and the journal tells of no others.
    assert_eq!(ok(&mut s, "step", json!({"ticks": 60}))["hash"], later);
    assert_eq!(s.verify(0).unwrap().difference, None);
    assert_eq!(s.journal().ticks(), 155);

    // Before the second command: it is gone, and there is nothing of it to take back.
    ok(&mut s, "restore", json!({"tick": 94}));
    assert_eq!(s.world().len(), 1);
    // The same tick 95 as the first time, when the second command was not yet given.
    assert_eq!(ok(&mut s, "step", json!({"ticks": 1}))["hash"], then);
    assert_eq!(s.undo_labels().0.len(), 1);
    assert_eq!(s.verify(0).unwrap().difference, None);

    let ahead = tool(&mut s, &Caller::local("me"), "restore", json!({"tick": 500}));
    assert_eq!(ahead, Err(vec!["api.no_such_tick".to_string()]));
}

#[test]
fn restore_does_not_forget_another_callers_change_unless_forced() {
    let mut s = session();
    let (alice, bob) = (Caller::local("alice"), Caller::local("bob"));
    tool(&mut s, &alice, "step", json!({"ticks": 10})).unwrap();
    let lamp = json!({"op": "spawn", "components": {"Lamp": {}}});
    tool(&mut s, &bob, "edit", json!({"commands": [lamp]})).unwrap();
    tool(&mut s, &alice, "step", json!({"ticks": 10})).unwrap();
    let refused = tool(&mut s, &alice, "restore", json!({"tick": 5}));
    assert_eq!(refused, Err(vec!["api.others_change".to_string()]));
    assert_eq!((s.tick(), s.world().len()), (20, 1));
    // Back to the tick of the change keeps it.
    tool(&mut s, &alice, "restore", json!({"tick": 10})).unwrap();
    assert_eq!(s.world().len(), 1);
    tool(&mut s, &alice, "restore", json!({"tick": 5, "force": true})).unwrap();
    assert_eq!((s.tick(), s.world().len()), (5, 0));
}

/// Panics when there is a lamp of more than 100 W.
struct Fuse;

impl Game for Fuse {
    fn name(&self) -> &str {
        "fuse"
    }

    fn register(&self, world: &mut World) -> valkyrie_core::Result<()> {
        world.register::<Lamp>().map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        let fuse = |mut lamps: Query<&Lamp>| {
            lamps.for_each_page(|page| assert!(page.iter().all(|l| l.watts <= 100.0), "blown"));
        };
        schedule.add("fuse", fuse).in_stage(Stage::Game);
    }
}

#[test]
fn after_a_panic_restore_brings_the_session_back() {
    let mut s = Session::new(Settings::default(), Arc::new(Fuse), Vec::new()).unwrap();
    ok(&mut s, "step", json!({"ticks": 10}));
    let strong = json!({"op": "spawn", "components": {"Lamp": {"watts": 500}}});
    ok(&mut s, "edit", json!({"commands": [strong]}));
    let me = Caller::local("me");
    assert_eq!(tool(&mut s, &me, "step", json!({})), Err(vec!["engine.system_panicked".to_string()]));
    assert_eq!(tool(&mut s, &me, "step", json!({})), Err(vec!["engine.stopped".to_string()]));
    ok(&mut s, "restore", json!({"tick": 9}));
    assert_eq!(ok(&mut s, "step", json!({"ticks": 5}))["ran"], 5);
    assert_eq!(s.world().len(), 0);
    assert_eq!(s.verify(0).unwrap().difference, None);
}

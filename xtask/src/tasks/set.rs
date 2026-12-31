//! The tasks: what each starts with, how its result is checked, and one solution that
//! proves the check can be passed. Agents never see this file.

use serde_json::{Value as Json, json};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

type Outcome<T = ()> = Result<T, String>;

pub struct Task {
    pub name: &'static str,
    pub setup: fn(&Valk) -> Outcome,
    pub check: fn(&Valk) -> Outcome,
    pub solve: fn(&Valk) -> Outcome,
}

/// The program and a task's folder.
pub struct Valk {
    program: PathBuf,
    folder: PathBuf,
}

impl Valk {
    pub fn new(program: &Path, folder: &Path) -> Self {
        Valk { program: program.to_path_buf(), folder: folder.to_path_buf() }
    }

    fn run(&self, args: &[&str]) -> Outcome<(i32, String)> {
        let out = Command::new(&self.program)
            .args(args)
            .current_dir(&self.folder)
            .output()
            .map_err(|e| format!("valk: {e}"))?;
        let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
        text.push_str(&String::from_utf8_lossy(&out.stderr));
        Ok((out.status.code().unwrap_or(-1), text))
    }

    fn ok(&self, args: &[&str]) -> Outcome<String> {
        match self.run(args)? {
            (0, text) => Ok(text),
            (code, text) => Err(format!("valk {} exited {code}: {text}", args.join(" "))),
        }
    }

    fn write(&self, name: &str, text: &str) -> Outcome {
        std::fs::write(self.folder.join(name), text).map_err(|e| format!("{name}: {e}"))
    }

    fn read(&self, name: &str) -> Outcome<String> {
        std::fs::read_to_string(self.folder.join(name)).map_err(|_| format!("there is no {name}"))
    }

    fn answer(&self) -> Outcome<Json> {
        serde_json::from_str(&self.read("answer.json")?).map_err(|e| format!("answer.json: {e}"))
    }

    /// Writes entities as a scene in the engine's own form.
    fn scene(&self, name: &str, entities: &[Entity]) -> Outcome {
        let mut text = String::from("valk 1\n\n");
        for e in entities {
            let _ = write!(text, "entity {:016x}\n\n", e.id);
            for line in &e.lines {
                let _ = write!(text, "  {line}\n\n");
            }
        }
        self.write(name, &text)?;
        self.ok(&["patch", "--scene", name, "--commands", "[]", "--write"]).map(drop)
    }

    /// The lines of each entity of a scene, after the engine has read it.
    fn blocks(&self, name: &str) -> Outcome<BTreeMap<String, Vec<String>>> {
        let text = self.read(name)?;
        self.write("_check.valk", &text)?;
        self.ok(&["patch", "--scene", "_check.valk", "--commands", "[]", "--write"])
            .map_err(|e| format!("{name} does not load: {e}"))?;
        let text = self.read("_check.valk")?;
        let _ = std::fs::remove_file(self.folder.join("_check.valk"));
        let mut blocks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut current = String::new();
        for line in text.lines() {
            if let Some(id) = line.strip_prefix("entity ") {
                current = id.to_string();
                blocks.insert(current.clone(), Vec::new());
            } else if let (Some(line), Some(block)) = (line.strip_prefix("  "), blocks.get_mut(&current)) {
                block.push(line.to_string());
            }
        }
        Ok(blocks)
    }

    fn patch(&self, scene: &str, to: &str, commands: &Json) -> Outcome {
        let text = self.read(scene)?;
        self.write(to, &text)?;
        self.ok(&["patch", "--scene", to, "--commands", &commands.to_string(), "--write"]).map(drop)
    }

    /// Exit code of `valk check` with these rules: 0 none broke, 1 one did.
    fn check(&self, scene: &str, ticks: u32, rules: &Json) -> Outcome<(i32, Json)> {
        let ticks = ticks.to_string();
        let args = ["check", "--scene", scene, "--ticks", &ticks, "--rules", &rules.to_string(), "--json"];
        let (code, text) = self.run(&args)?;
        match code {
            0 | 1 => Ok((
                code,
                serde_json::from_str(text.lines().next().unwrap_or_default()).map_err(|e| format!("{e}: {text}"))?,
            )),
            _ => Err(format!("the rules or the scene cannot be used: {text}")),
        }
    }

    /// Plays tool calls in one session and returns the last answer.
    fn play(&self, scene: &str, turns: &Json) -> Outcome<Json> {
        self.write("_play.json", &json!({ "turns": turns }).to_string())?;
        let out = self.ok(&["script", "_play.json", "--scene", scene]);
        let _ = std::fs::remove_file(self.folder.join("_play.json"));
        let out = out?;
        let last = out.lines().rev().find_map(|l| l.strip_prefix("< ")).ok_or("no answer")?;
        serde_json::from_str(last).map_err(|e| e.to_string())
    }
}

struct Entity {
    id: u64,
    lines: Vec<String>,
}

fn entity(id: u64, lines: &[String]) -> Entity {
    Entity { id, lines: lines.to_vec() }
}

fn name_line(name: &str) -> String {
    format!("Name.name = \"{name}\"")
}

fn place(x: f64, y: f64, z: f64) -> String {
    format!("Transform.position = [{x:?}, {y:?}, {z:?}]")
}

fn lamp(id: u64, watts: u32, x: f64, y: f64, z: f64) -> Entity {
    entity(id, &[format!("Lamp.watts = {watts}.0"), name_line("lamp"), place(x, y, z)])
}

fn car(id: u64, x: f64, y: f64, z: f64, velocity: [f32; 3]) -> Entity {
    let [a, b, c] = velocity;
    entity(id, &[name_line("car"), place(x, y, z), format!("Velocity.linear = [{a:?}, {b:?}, {c:?}]")])
}

fn hex(id: u64) -> String {
    format!("{id:016x}")
}

fn same<T: PartialEq + std::fmt::Debug>(what: &str, found: T, wanted: T) -> Outcome {
    if found == wanted { Ok(()) } else { Err(format!("{what}: found {found:?}, wanted {wanted:?}")) }
}

/// Every entity but `except` is as in the original, and none came or went.
fn untouched_but(tool: &Valk, before: &str, after: &str, except: &[String]) -> Outcome {
    let (before, after) = (tool.blocks(before)?, tool.blocks(after)?);
    same("entities", after.keys().collect::<Vec<_>>(), before.keys().collect())?;
    for (id, lines) in &before {
        if !except.contains(id) && after.get(id) != Some(lines) {
            return Err(format!("{id} was changed and should not have been"));
        }
    }
    Ok(())
}

// 01: one car of forty sinks.

const SINKER: u64 = 0x127;

fn sinking_setup(tool: &Valk) -> Outcome {
    let mut all = Vec::new();
    for i in 0..40u64 {
        all.push(lamp(0x200 + i, 40, i as f64 * 2.0, 3.0, 0.0));
        let id = 0x100 + i;
        let fall = if id == SINKER { -0.2 } else { 0.0 };
        all.push(car(id, i as f64, 0.5, 10.0 + i as f64, [1.0 + (i % 7) as f32, fall, 0.0]));
    }
    tool.scene("town.valk", &all)
}

fn above_ground() -> Json {
    json!([{"name": "above ground", "check": "field", "field": "Transform.position[1]", "compare": ">=", "value": 0}])
}

fn sinking_check(tool: &Valk) -> Outcome {
    let said = tool.read("answer.txt")?;
    if !said.contains(&hex(SINKER)) {
        return Err(format!("answer.txt names another entity: {}", said.trim()));
    }
    let (code, report) = tool.check("answer.valk", 1200, &above_ground())?;
    if code != 0 {
        return Err(format!("something still sinks: {report}"));
    }
    untouched_but(tool, "town.valk", "answer.valk", &[hex(SINKER)])
}

fn sinking_solve(tool: &Valk) -> Outcome {
    tool.write("answer.txt", &hex(SINKER))?;
    let fix = json!([{"op": "set", "id": hex(SINKER), "field": "Velocity.linear", "value": [5, 0, 0]}]);
    tool.patch("town.valk", "answer.valk", &fix)
}

// 02: move the strong lamps up.

fn watts(i: u64) -> u32 {
    20 + (i * 37 % 71) as u32
}

fn raised(up: f64) -> Vec<Entity> {
    let mut all: Vec<Entity> = (0..30u64)
        .map(|i| {
            let lift = if watts(i) > 50 { up } else { 0.0 };
            lamp(0x300 + i, watts(i), i as f64, 3.0 + lift, (i % 5) as f64)
        })
        .collect();
    all.extend((0..5u64).map(|i| car(0x400 + i, i as f64, 0.5, 20.0, [0.0, 0.0, 0.0])));
    all
}

fn raise_setup(tool: &Valk) -> Outcome {
    tool.scene("town.valk", &raised(0.0))
}

fn raise_check(tool: &Valk) -> Outcome {
    tool.read("answer.valk")?;
    tool.scene("_wanted.valk", &raised(2.0))?;
    let wanted = tool.blocks("_wanted.valk");
    let _ = std::fs::remove_file(tool.folder.join("_wanted.valk"));
    let (found, wanted) = (tool.blocks("answer.valk")?, wanted?);
    let wrong: Vec<&String> = wanted.iter().filter(|(id, l)| found.get(*id) != Some(*l)).map(|(id, _)| id).collect();
    same("entities that are wrong", (wrong, found.len()), (Vec::new(), wanted.len()))
}

fn raise_solve(tool: &Valk) -> Outcome {
    let commands: Vec<Json> = (0..30u64)
        .filter(|i| watts(*i) > 50)
        .map(|i| json!({"op": "set", "id": hex(0x300 + i), "field": "Transform.position", "value": [i, 5, i % 5]}))
        .collect();
    tool.patch("town.valk", "answer.valk", &json!(commands))
}

// 03: a merge with one conflict.

fn side(changes: &[(u64, &str)], without: Option<u64>) -> Vec<Entity> {
    (0..10u64)
        .filter(|i| Some(*i) != without)
        .map(|i| {
            let mut e = lamp(0x500 + i, 40, i as f64, 3.0, 0.0);
            for (which, line) in changes {
                if *which == i {
                    let key = line.split(" = ").next().unwrap_or_default();
                    for old in &mut e.lines {
                        if old.starts_with(key) {
                            *old = (*line).to_string();
                        }
                    }
                }
            }
            e
        })
        .collect()
}

const OURS: [(u64, &str); 3] = [(1, "Lamp.watts = 55.0"), (2, "Lamp.watts = 70.0"), (3, "Name.name = \"porch\"")];
const THEIRS: [(u64, &str); 2] = [(2, "Lamp.watts = 90.0"), (4, "Transform.position = [4.0, 6.0, 1.0]")];

fn merged() -> Vec<Entity> {
    let mut changes = OURS.to_vec();
    changes.retain(|c| c.0 != 2);
    changes.extend(THEIRS);
    side(&changes, Some(9))
}

fn merge_setup(tool: &Valk) -> Outcome {
    tool.scene("base.valk", &side(&[], None))?;
    tool.scene("ours.valk", &side(&OURS, None))?;
    tool.scene("theirs.valk", &side(&THEIRS, Some(9)))
}

fn merge_check(tool: &Valk) -> Outcome {
    tool.read("merged.valk")?;
    tool.scene("_wanted.valk", &merged())?;
    let wanted = tool.blocks("_wanted.valk");
    let _ = std::fs::remove_file(tool.folder.join("_wanted.valk"));
    same("the merged scene", tool.blocks("merged.valk")?, wanted?)
}

fn merge_solve(tool: &Valk) -> Outcome {
    tool.scene("merged.valk", &merged())
}

// 04: a journal that no longer matches.

fn replay_setup(tool: &Valk) -> Outcome {
    let mut all: Vec<Entity> = (0..6u64).map(|i| car(0x600 + i, i as f64, 0.5, 0.0, [1.0, 0.0, 0.0])).collect();
    all.extend((0..6u64).map(|i| lamp(0x700 + i, 40, i as f64, 3.0, 4.0)));
    tool.scene("town.valk", &all)?;
    let change = json!({"op": "set", "id": hex(0x603), "field": "Velocity.linear", "value": [7, 0, 0]});
    let turns = json!([
        {"tool": "step", "args": {"ticks": 40}},
        {"tool": "edit", "args": {"commands": [change]}},
        {"tool": "step", "args": {"ticks": 60}},
        {"tool": "journal_save", "args": {"path": "journal.json"}},
    ]);
    tool.play("town.valk", &turns)?;
    let journal = tool.read("journal.json")?;
    let spoiled = journal.replace("\"7.0\",\"0.0\",\"0.0\"", "\"7.5\",\"0.0\",\"0.0\"");
    if spoiled == journal {
        return Err("the journal does not hold the value to spoil".into());
    }
    tool.write("journal.json", &spoiled)
}

fn replay_check(tool: &Valk) -> Outcome {
    let answer = tool.answer()?;
    same("tick", answer["tick"].as_u64(), Some(40))?;
    let component = answer["component"].as_str().unwrap_or_default();
    if !["Velocity", "Transform", "GlobalTransform"].contains(&component) {
        return Err(format!("`{component}` does not differ there"));
    }
    Ok(())
}

fn replay_solve(tool: &Valk) -> Outcome {
    let (code, text) = tool.run(&["replay", "journal.json", "--json"])?;
    let report: Json =
        serde_json::from_str(text.lines().next().unwrap_or_default()).map_err(|e| format!("{e}: {text}"))?;
    same("replay exit code", code, 1)?;
    tool.write("answer.json", &json!({"tick": report["tick"], "component": report["differs"][0]}).to_string())
}

// 05: the fern dies.

const FERN: u64 = 0x800;

fn fern_setup(tool: &Valk) -> Outcome {
    let mut all = vec![entity(
        FERN,
        &["Health.points = 7.0".into(), name_line("fern"), "Poison.per_second = 2.0".into(), place(1.0, 0.0, 1.0)],
    )];
    all.extend((0..8u64).map(|i| lamp(0x810 + i, 40, i as f64, 3.0, 0.0)));
    tool.scene("town.valk", &all)
}

fn alive() -> Json {
    json!([{"name": "alive", "check": "field", "field": "Health.points", "compare": ">", "value": 0}])
}

fn fern_dies_at(tool: &Valk) -> Outcome<u64> {
    let (_, report) = tool.check("town.valk", 1200, &alive())?;
    report["failures"][0]["tick"].as_u64().ok_or_else(|| "the fern never dies".into())
}

fn fern_check(tool: &Valk) -> Outcome {
    let wanted = fern_dies_at(tool)?;
    let found = tool.answer()?["dies_at_tick"].as_u64().ok_or("no dies_at_tick")?;
    // Counting ticks from 0 or from 1 are both accepted.
    if found.abs_diff(wanted) > 1 {
        return Err(format!("dies_at_tick {found}, the engine says {wanted}"));
    }
    let (code, report) = tool.check("answer.valk", 1200, &alive())?;
    if code != 0 {
        return Err(format!("the fern still dies: {report}"));
    }
    let fern = tool.blocks("answer.valk")?.remove(&hex(FERN)).ok_or("the fern is gone")?;
    if !fern.iter().any(|l| l.starts_with("Poison.")) {
        return Err("Poison was removed".into());
    }
    untouched_but(tool, "town.valk", "answer.valk", &[hex(FERN)])
}

fn fern_solve(tool: &Valk) -> Outcome {
    let tick = fern_dies_at(tool)?;
    tool.write("answer.json", &json!({ "dies_at_tick": tick }).to_string())?;
    let fix = json!([{"op": "set", "id": hex(FERN), "field": "Health.points", "value": 100}]);
    tool.patch("town.valk", "answer.valk", &fix)
}

// 06: write the rules.

fn street(velocity: f32, watts: u32) -> Vec<Entity> {
    let mut all = vec![car(0x900, 0.0, 0.5, 0.0, [velocity, 0.0, 0.0])];
    all.push(lamp(0x901, watts, 3.0, 3.0, 2.0));
    all.push(lamp(0x902, 60, 80.0, 3.0, 2.0));
    all
}

fn rules_setup(tool: &Valk) -> Outcome {
    tool.scene("town.valk", &street(4.0, 500))
}

fn rules_check(tool: &Valk) -> Outcome {
    let rules: Json = serde_json::from_str(&tool.read("rules.json")?).map_err(|e| format!("rules.json: {e}"))?;
    let cases: [(&str, f32, u32, i32); 6] = [
        ("the given town", 4.0, 500, 0),
        ("a car that stays before 50", 4.8, 60, 0),
        ("a car passing 50", 8.0, 60, 1),
        ("a lamp of 600 W", 1.0, 600, 1),
        ("a car at 25 m/s going back", -25.0, 60, 1),
        ("a car at 19 m/s going back", -19.0, 60, 0),
    ];
    let mut wrong = Vec::new();
    for (what, velocity, watts, wanted) in cases {
        tool.scene("_case.valk", &street(velocity, watts))?;
        let found = tool.check("_case.valk", 600, &rules);
        let _ = std::fs::remove_file(tool.folder.join("_case.valk"));
        if found?.0 != wanted {
            wrong.push(what);
        }
    }
    same("scenes judged wrongly", wrong, Vec::new())
}

fn rules_solve(tool: &Valk) -> Outcome {
    let rules = json!([
        {"name": "before 50", "check": "field", "with": ["Velocity"], "field": "Transform.position[0]",
            "compare": "<=", "value": 50},
        {"name": "dim enough", "check": "field", "field": "Lamp.watts", "compare": "<=", "value": 500},
        {"name": "slow enough", "check": "speed", "max": 20},
    ]);
    tool.write("rules.json", &rules.to_string())
}

// 07: a grid of lamps.

fn grid_setup(tool: &Valk) -> Outcome {
    let all: Vec<Entity> = (0..4u64).map(|i| car(0xa00 + i, i as f64, 0.5, -10.0, [0.0, 0.0, 0.0])).collect();
    tool.scene("town.valk", &all)
}

fn grid_check(tool: &Valk) -> Outcome {
    let before = tool.blocks("town.valk")?;
    let after = tool.blocks("answer.valk")?;
    for (id, lines) in &before {
        same("an entity that was there", after.get(id), Some(lines))?;
    }
    let mut found = Vec::new();
    for (id, lines) in after.iter().filter(|(id, _)| !before.contains_key(*id)) {
        for wanted in ["Lamp.watts = 35.0", "Name.name = \"street\""] {
            if !lines.iter().any(|l| l == wanted) {
                return Err(format!("{id} lacks {wanted}"));
            }
        }
        let place = lines.iter().find(|l| l.starts_with("Transform.position"));
        found.push(place.ok_or_else(|| format!("{id} has no position"))?.clone());
    }
    let mut wanted: Vec<String> =
        (0..5).flat_map(|x| (0..4).map(move |z| place(f64::from(x * 3), 0.0, f64::from(z * 3)))).collect();
    found.sort();
    wanted.sort();
    same("new lamps", found, wanted)
}

fn grid_solve(tool: &Valk) -> Outcome {
    let commands: Vec<Json> = (0..5)
        .flat_map(|x| {
            (0..4).map(move |z| {
                json!({"op": "spawn", "components": {"Lamp": {"watts": 35}, "Name": {"name": "street"},
                    "Transform": {"position": [x * 3, 0, z * 3]}}})
            })
        })
        .collect();
    tool.patch("town.valk", "answer.valk", &json!(commands))
}

// 08: park the car.

const CAR: u64 = 0xb00;

fn park_setup(tool: &Valk) -> Outcome {
    let mut all = vec![car(CAR, 0.0, 0.5, 0.0, [0.0, 0.0, 0.0])];
    all.push(lamp(0xb01, 60, 19.0, 3.0, 2.0));
    tool.scene("town.valk", &all)
}

fn park_check(tool: &Valk) -> Outcome {
    let speed = json!([{"name": "speed", "check": "speed", "max": 20}]);
    let (code, report) = tool.check("answer.valk", 300, &speed)?;
    if code != 0 {
        return Err(format!("too fast: {report}"));
    }
    let turns = json!([{"tool": "step", "args": {"ticks": 300}}, {"tool": "get", "args": {"id": hex(CAR)}}]);
    let car = tool.play("answer.valk", &turns)?;
    let x = car["fields"]["Transform.position"][0].as_f64().ok_or("the car is gone")?;
    if !(18.0..=20.0).contains(&x) {
        return Err(format!("after 300 ticks the car is at x = {x}"));
    }
    let velocity_apart = |blocks: BTreeMap<String, Vec<String>>| -> BTreeMap<String, Vec<String>> {
        let keep = |l: &String| !l.starts_with("Velocity.");
        blocks.into_iter().map(|(id, lines)| (id, lines.into_iter().filter(keep).collect())).collect()
    };
    let (before, after) = (tool.blocks("town.valk")?, tool.blocks("answer.valk")?);
    same("everything but the velocity", velocity_apart(after), velocity_apart(before))
}

fn park_solve(tool: &Valk) -> Outcome {
    let go = json!([{"op": "set", "id": hex(CAR), "field": "Velocity.linear", "value": [3.8, 0, 0]}]);
    tool.patch("town.valk", "answer.valk", &go)
}

// 09: put the crate on the car.

const CRATE: u64 = 0xc02;
const TRUCK: u64 = 0xc01;

fn load_setup(tool: &Valk) -> Outcome {
    let all = vec![
        car(TRUCK, 10.0, 0.0, 5.0, [2.0, 0.0, 0.0]),
        entity(CRATE, &[name_line("crate"), place(12.0, 1.0, 5.0)]),
        lamp(0xc03, 60, 0.0, 3.0, 0.0),
    ];
    tool.scene("town.valk", &all)
}

fn load_check(tool: &Valk) -> Outcome {
    let at = |ticks: u32| -> Outcome<[f64; 3]> {
        let turns = json!([{"tool": "step", "args": {"ticks": ticks}}, {"tool": "get", "args": {"id": hex(CRATE)}}]);
        let found = tool.play("answer.valk", &turns)?;
        let p = &found["world_position"];
        Ok([p[0].as_f64().ok_or("no crate")?, p[1].as_f64().unwrap_or(0.0), p[2].as_f64().unwrap_or(0.0)])
    };
    tool.read("answer.valk")?;
    let near = |a: [f64; 3], b: [f64; 3]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-3);
    let (now, later) = (at(0)?, at(60)?);
    if !near(now, [12.0, 1.0, 5.0]) {
        return Err(format!("the crate jumped to {now:?}"));
    }
    if !near(later, [14.0, 1.0, 5.0]) {
        return Err(format!("after one second the crate is at {later:?}, not travelling with the car"));
    }
    untouched_but(tool, "town.valk", "answer.valk", &[hex(CRATE)])
}

fn load_solve(tool: &Valk) -> Outcome {
    let commands = json!([
        {"op": "reparent", "id": hex(CRATE), "parent": hex(TRUCK)},
        {"op": "set", "id": hex(CRATE), "field": "Transform.position", "value": [2, 1, 0]},
    ]);
    tool.patch("town.valk", "answer.valk", &commands)
}

// 10: count, add up, find the farthest.

const FARTHEST: u64 = 0xd999;

fn survey_watts(i: u64) -> u32 {
    10 + (i * 13 % 90) as u32
}

fn survey_setup(tool: &Valk) -> Outcome {
    let mut all: Vec<Entity> =
        (0..320u64).map(|i| lamp(0xd000 + i, survey_watts(i), (i % 40) as f64, 3.0, (i / 40) as f64)).collect();
    all.extend((0..90u64).map(|i| car(0xd800 + i, -(i as f64), 0.5, -(i as f64), [0.0, 0.0, 0.0])));
    all.push(entity(FARTHEST, &[name_line("buoy"), place(-300.0, 0.0, 400.0)]));
    tool.scene("town.valk", &all)
}

fn survey_total() -> u64 {
    (0..320).map(|i| u64::from(survey_watts(i))).sum()
}

fn survey_check(tool: &Valk) -> Outcome {
    let answer = tool.answer()?;
    same("lamps", answer["lamps"].as_u64(), Some(320))?;
    same("total_watts", answer["total_watts"].as_f64(), Some(survey_total() as f64))?;
    same("farthest", answer["farthest"].as_str(), Some(hex(FARTHEST).as_str()))
}

fn survey_solve(tool: &Valk) -> Outcome {
    let answer = json!({"lamps": 320, "total_watts": survey_total(), "farthest": hex(FARTHEST)});
    tool.write("answer.json", &answer.to_string())
}

// 11: make three vehicles and drive them (M3-10).

fn drive_setup(tool: &Valk) -> Outcome {
    let ground =
        entity(0x1, &[name_line("ground"), "BoxShape.half = [300.0, 1.0, 300.0]".into(), place(0.0, -1.0, 0.0)]);
    tool.scene("town.valk", &[ground])
}

/// The numbers of a field of a saved entity, such as `[1.0, 0.0, 2.0]`.
fn numbers(lines: &[String], field: &str, missing: &[f64]) -> Vec<f64> {
    let Some(value) = lines.iter().find_map(|l| l.strip_prefix(field)?.strip_prefix(" = ")) else {
        return missing.to_vec();
    };
    value.trim_matches(['[', ']']).split(',').filter_map(|n| n.trim().parse().ok()).collect()
}

fn drive_check(tool: &Valk) -> Outcome {
    let blocks = tool.blocks("answer.valk")?;
    let vehicles: Vec<&Vec<String>> =
        blocks.values().filter(|lines| lines.iter().any(|l| l.starts_with("Vehicle."))).collect();
    let of = |kind: f64, name: &str| {
        let found: Vec<_> = vehicles.iter().filter(|l| numbers(l, "Vehicle.kind", &[0.0]) == [kind]).collect();
        match found[..] {
            [one] => Ok(*one),
            _ => Err(format!("there are {} of the {name}, wanted 1", found.len())),
        }
    };
    let place = |l: &[String]| numbers(l, "Transform.position", &[0.0; 3]);
    let speed = |l: &[String]| numbers(l, "Velocity.linear", &[0.0; 3]).iter().map(|v| v * v).sum::<f64>().sqrt();
    // Where the vehicle's forward and up point.
    let turned = |l: &[String]| {
        let q = numbers(l, "Transform.rotation", &[0.0, 0.0, 0.0, 1.0]);
        let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
        let heading = (2.0 * (x * z + w * y)).atan2(1.0 - 2.0 * (x * x + y * y)).to_degrees();
        (heading, 1.0 - 2.0 * (x * x + z * z))
    };

    let car = of(0.0, "car")?;
    let at = place(car);
    if at[2] < 40.0 || at[0].abs() > 3.0 || speed(car) > 0.5 {
        return Err(format!("the car is at {at:?} at {:.1} m/s", speed(car)));
    }
    let bike = of(1.0, "motorcycle")?;
    let (at, up) = (place(bike), turned(bike).1);
    if at[2] < 40.0 || (at[0] - 20.0).abs() > 5.0 || up < 0.9 {
        return Err(format!("the motorcycle is at {at:?} with {up:.2} of its up still up"));
    }
    let tank = of(2.0, "tank")?;
    let (at, heading) = (place(tank), turned(tank).0);
    let moved = (at[0] - 40.0).hypot(at[2]);
    if moved > 3.0 || (heading - 90.0).abs() > 10.0 || speed(tank) > 0.5 {
        return Err(format!("the tank moved {moved:.1} m, heads {heading:.0} degrees at {:.1} m/s", speed(tank)));
    }
    Ok(())
}

fn drive_solve(tool: &Valk) -> Outcome {
    let make = |kind: &str, x: u32| {
        let args = json!({"kind": kind, "x": x, "y": 0.7, "z": 0, "heading": 0});
        json!({"op": "call", "name": "vehicle", "args": args})
    };
    let set = |n: u64, field: &str, value: Json| json!({"op": "set", "id": hex(0x7665_6869_636c_0000 + n), "field": format!("VehicleInput.{field}"), "value": value});
    let edit = |commands: Vec<Json>| json!({"tool": "edit", "args": {"commands": commands}});
    let step = |ticks: u32| json!({"tool": "step", "args": {"ticks": ticks}});
    let turns = json!([
        edit(vec![make("car", 0), make("motorcycle", 20), make("tank", 40)]),
        step(30),
        edit(vec![set(1, "throttle", json!(1.0)), set(2, "throttle", json!(0.4)),
            set(3, "left_track", json!(-1.0)), set(3, "right_track", json!(1.0))]),
        step(68),
        edit(vec![set(3, "left_track", json!(0.0)), set(3, "right_track", json!(0.0)), set(3, "brake", json!(1.0))]),
        step(280),
        edit(vec![set(1, "throttle", json!(0.0)), set(1, "brake", json!(1.0)), set(2, "throttle", json!(0.0))]),
        step(360),
        {"tool": "scene_save", "args": {"path": "answer.valk"}},
    ]);
    tool.play("town.valk", &turns).map(drop)
}

fn course_setup(tool: &Valk) -> Outcome {
    tool.ok(&["new", "course"]).map(drop)
}

/// Plays tool calls in a fresh session of the game `course` and gives every answer.
fn play_course(tool: &Valk, turns: &[Json]) -> Outcome<Vec<Json>> {
    tool.write("_play.json", &json!({ "turns": turns }).to_string())?;
    let out = tool.ok(&["script", "_play.json", "--game", "course"]);
    let _ = std::fs::remove_file(tool.folder.join("_play.json"));
    let out = out?;
    let answers = out.lines().filter_map(|l| l.strip_prefix("< ")).map(serde_json::from_str::<Json>);
    let answers = answers.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    match answers.iter().find(|a| a["errors"].is_array()) {
        Some(refused) => Err(format!("the course refused: {refused}")),
        None => Ok(answers),
    }
}

fn asked(with: &[&str], fields: &[&str]) -> Json {
    json!({"tool": "query", "args": {"with": with, "fields": fields, "limit": 100}})
}

fn triple(value: &Json) -> [f64; 3] {
    std::array::from_fn(|i| value[i].as_f64().unwrap_or(f64::NAN))
}

/// The player's part of a journal: at each tick, the actions pushed. Anything else that
/// changes the World would be cheating.
fn player_input(journal: &Json) -> Outcome<Vec<(u64, Vec<Json>)>> {
    let mut inputs = Vec::new();
    for op in journal["ops"].as_array().ok_or("run.json is not a journal")? {
        let (tick, what) = (op[0].as_u64().ok_or("run.json is not a journal")?, &op[1]);
        if let Some(commands) = what["commands"].as_array() {
            if let Some(other) = commands.iter().find(|c| c["op"] != "input") {
                return Err(format!("the run does more than push controls: {other}"));
            }
            inputs.push((tick, commands.clone()));
        } else if ["undo", "redo", "reload"].iter().any(|k| !what[*k].is_null()) {
            return Err(format!("the run does more than push controls: {what}"));
        }
    }
    Ok(inputs)
}

fn course_check(tool: &Valk) -> Outcome {
    let step = |ticks: u64| json!({"tool": "step", "args": {"ticks": ticks}});
    let course = || asked(&["Course"], &["Course.finished", "Course.time"]);
    let looked = play_course(
        tool,
        &[
            asked(&["Ramp", "BoxShape"], &["Transform.position", "Transform.rotation"]),
            asked(&["Cone", "RigidBody"], &[]),
            asked(&["Finish", "Trigger"], &["Transform.position"]),
            asked(&["Vehicle"], &["Transform.position"]),
            step(1800),
            course(),
        ],
    )?;
    let items = |at: usize| looked[at]["items"].as_array().cloned().unwrap_or_default();
    let ramps = items(0);
    let tilted = |r: &&Json| {
        let q = &r["Transform.rotation"];
        let (x, z) = (q[0].as_f64().unwrap_or(0.0), q[2].as_f64().unwrap_or(0.0));
        1.0 - 2.0 * (x * x + z * z) < 0.999
    };
    if ramps.iter().filter(tilted).count() < 2 {
        return Err(format!("there are {} ramps, not two tilted ones", ramps.len()));
    }
    let cones = items(1).len();
    if cones < 8 {
        return Err(format!("there are {cones} loose cones, wanted 8"));
    }
    let (finishes, cars) = (items(2), items(3));
    let ([finish], [car]) = (&finishes[..], &cars[..]) else {
        return Err(format!("wanted one finish trigger and one car, found {} and {}", finishes.len(), cars.len()));
    };
    let (finish, car) = (triple(&finish["Transform.position"]), triple(&car["Transform.position"]));
    let apart = |a: [f64; 3], b: [f64; 3]| (a[0] - b[0]).hypot(a[2] - b[2]);
    if apart(finish, car) < 40.0 {
        return Err(format!("the finish is {:.0} m from the car, wanted 40", apart(finish, car)));
    }
    let [runs] = &items(5)[..] else {
        return Err("wanted one entity with a Course".into());
    };
    if runs["Course.finished"] != false {
        return Err("it is finished before anybody drives".into());
    }
    let straight = json!({"tool": "edit", "args": {"commands": [{"op": "input", "action": "accelerate", "value": 1}]}});
    let held = play_course(tool, &[straight, step(1800), course()])?;
    if held[2]["items"][0]["Course.finished"] != false {
        return Err("holding accelerate alone finishes it".into());
    }

    let journal: Json = serde_json::from_str(&tool.read("course/run.json")?).map_err(|e| format!("run.json: {e}"))?;
    let ticks = journal["ticks"].as_array().map_or(0, Vec::len) as u64;
    if ticks > 36_000 {
        return Err("the run is longer than ten minutes".into());
    }
    let mut turns = Vec::new();
    let mut at = 0;
    let mut run_to = |turns: &mut Vec<Json>, tick: u64| {
        while at < tick {
            let some = (tick - at).min(10);
            turns.push(step(some));
            turns.push(asked(&["Vehicle"], &["Transform.position"]));
            at += some;
        }
    };
    for (tick, commands) in player_input(&journal)? {
        run_to(&mut turns, tick);
        turns.push(json!({"tool": "edit", "args": {"commands": commands}}));
    }
    run_to(&mut turns, ticks);
    turns.push(course());
    let run = play_course(tool, &turns)?;
    let end = &run.last().ok_or("an empty run")?["items"][0];
    if end["Course.finished"] != true || end["Course.time"].as_f64().is_none_or(|t| t < 1.0) {
        return Err(format!("the player's input does not finish the course: {end}"));
    }
    let driven: Vec<[f64; 3]> =
        run.iter().filter_map(|a| a["items"][0].get("Transform.position")).map(triple).collect();
    let over = ramps.iter().filter(tilted).filter(|r| {
        let ramp = triple(&r["Transform.position"]);
        driven.iter().any(|&p| apart(p, ramp) < 3.0)
    });
    if over.count() < 2 {
        return Err("the run does not go over two ramps".into());
    }
    Ok(())
}

fn course_solve(tool: &Valk) -> Outcome {
    tool.write("course/src/lib.rs", include_str!("course/lib.rs"))?;
    tool.write("course/input.json", include_str!("course/input.json"))?;
    tool.write("course/main.valk", "valk 1\n")?;
    let boxed = |at: [f64; 3], half: [f64; 3]| json!({"op": "spawn", "components": {"Transform": {"position": at}, "BoxShape": {"half": half}}});
    let with = |mut command: Json, name: &str, value: Json| {
        command["components"][name] = value;
        command
    };
    let ramp = |at: [f64; 3], half: [f64; 3]| {
        let ramp = with(boxed(at, half), "Ramp", json!({}));
        // Six degrees, the far end up.
        with(ramp, "Transform", json!({"position": at, "rotation": [-0.0523, 0.0, 0.0, 0.99863]}))
    };
    let mut commands = vec![
        boxed([0.0, -0.5, 0.0], [200.0, 0.5, 200.0]),
        json!({"op": "spawn", "components": {"Course": {}}}),
        ramp([-1.8, 0.05, 10.0], [3.0, 0.15, 2.0]),
        ramp([-13.0, 0.05, 27.0], [4.0, 0.15, 2.5]),
        with(with(boxed([-45.6, 2.0, 34.3], [1.0, 2.0, 6.0]), "Trigger", json!({})), "Finish", json!({})),
    ];
    let cones = [(4, 8), (5, 18), (2, 24), (-12, 14), (-18, 20), (-20, 40), (-32, 28), (-34, 43)];
    for (x, z) in cones {
        let cone = boxed([f64::from(x), 0.3, f64::from(z)], [0.2, 0.3, 0.2]);
        commands.push(with(with(cone, "Cone", json!({})), "RigidBody", json!({"mass": 3})));
    }
    let car = json!({"kind": "car", "x": 0, "y": 0.7, "z": 0, "heading": 0});
    commands.push(json!({"op": "call", "name": "vehicle", "args": car}));
    let edit = |commands: Json| json!({"tool": "edit", "args": {"commands": commands}});
    let save = json!({"tool": "scene_save", "args": {"path": "main.valk"}});
    play_course(tool, &[edit(json!(commands)), save])?;
    let push = |action: &str, value: f64| json!({"op": "input", "action": action, "value": value});
    let drive = [
        json!({"tool": "step", "args": {"ticks": 30}}),
        edit(json!([push("accelerate", 0.5), push("steer", 0.15)])),
        json!({"tool": "step", "args": {"ticks": 720}}),
        json!({"tool": "journal_save", "args": {"path": "run.json"}}),
    ];
    play_course(tool, &drive).map(drop)
}

// 13: find an object in a picture and move it.

const BLUE_BALL: u64 = 0x5d1e;
const YELLOW_BOX: [f64; 3] = [3.0, 0.5, -1.0];

fn thing(id: u64, shape: u32, colour: [f32; 3], size: f64, at: [f64; 3]) -> Entity {
    let [r, g, b] = colour;
    let lines = [
        format!("Model.colour = [{r:?}, {g:?}, {b:?}]"),
        format!("Model.shape = {shape}"),
        format!("Model.size = [{size:?}, {size:?}, {size:?}]"),
        place(at[0], at[1], at[2]),
    ];
    entity(id, &lines)
}

fn find_setup(tool: &Valk) -> Outcome {
    const RED: [f32; 3] = [0.8, 0.03, 0.02];
    const GREEN: [f32; 3] = [0.03, 0.5, 0.06];
    const BLUE: [f32; 3] = [0.02, 0.08, 0.8];
    const YELLOW: [f32; 3] = [0.85, 0.65, 0.02];
    const GREY: [f32; 3] = [0.35, 0.35, 0.35];
    let ground = entity(
        0x1a40,
        &[
            "Model.colour = [0.2, 0.2, 0.2]".to_string(),
            "Model.shape = 0".to_string(),
            "Model.size = [30.0, 1.0, 30.0]".to_string(),
            place(0.0, -0.5, 0.0),
        ],
    );
    // Shapes: 0 is a box, 1 a ball. The IDs say nothing about which is which.
    let all = [
        ground,
        thing(0x9a31, 0, YELLOW, 1.0, YELLOW_BOX),
        thing(0x1c07, 0, GREY, 1.0, [-4.0, 0.5, 2.0]),
        thing(0x7b22, 0, RED, 1.0, [0.0, 0.5, 3.0]),
        thing(0x3f88, 0, BLUE, 1.0, [-2.0, 0.5, -3.0]),
        thing(0x88c4, 1, RED, 0.8, [-3.0, 0.4, -1.0]),
        thing(0x2e59, 1, GREEN, 0.8, [1.0, 0.4, -3.0]),
        thing(BLUE_BALL, 1, BLUE, 0.8, [4.0, 0.4, 3.0]),
        thing(0x6a13, 1, GREEN, 0.8, [-1.0, 0.4, 1.0]),
    ];
    tool.scene("town.valk", &all)
}

fn find_check(tool: &Valk) -> Outcome {
    let (before, after) = (tool.blocks("town.valk")?, tool.blocks("answer.valk")?);
    same("entities", after.keys().collect::<Vec<_>>(), before.keys().collect())?;
    let ball = hex(BLUE_BALL);
    for (id, lines) in &before {
        if *id != ball && after.get(id) != Some(lines) {
            return Err(format!("{id} was changed and should not have been"));
        }
    }
    let not_the_place = |lines: &[String]| -> Vec<String> {
        lines.iter().filter(|l| !l.starts_with("Transform.position")).cloned().collect()
    };
    same("the ball itself", not_the_place(&after[&ball]), not_the_place(&before[&ball]))?;
    let line = after[&ball].iter().find_map(|l| l.strip_prefix("Transform.position = "));
    let at: Vec<f64> = serde_json::from_str(line.ok_or("the ball has no place")?).map_err(|e| e.to_string())?;
    let [x, y, z] = at[..] else { return Err("the ball's place is not three numbers".into()) };
    // On a box whose top is at 1 m, a ball of 0.4 m radius has its middle at 1.4 m.
    let off = (x - YELLOW_BOX[0]).hypot(z - YELLOW_BOX[2]);
    if off > 0.35 || !(1.3..=1.6).contains(&y) {
        return Err(format!("the blue ball is at [{x}, {y}, {z}], not on the yellow box"));
    }
    Ok(())
}

fn find_solve(tool: &Valk) -> Outcome {
    let up = json!([{"op": "set", "id": hex(BLUE_BALL), "field": "Transform.position",
                     "value": [YELLOW_BOX[0], 1.4, YELLOW_BOX[2]]}]);
    tool.patch("town.valk", "answer.valk", &up)
}

macro_rules! task {
    ($name:literal, $setup:ident, $check:ident, $solve:ident) => {
        Task { name: $name, setup: $setup, check: $check, solve: $solve }
    };
}

pub const TASKS: &[Task] = &[
    task!("01-sinking", sinking_setup, sinking_check, sinking_solve),
    task!("02-raise", raise_setup, raise_check, raise_solve),
    task!("03-merge", merge_setup, merge_check, merge_solve),
    task!("04-replay", replay_setup, replay_check, replay_solve),
    task!("05-fern", fern_setup, fern_check, fern_solve),
    task!("06-rules", rules_setup, rules_check, rules_solve),
    task!("07-grid", grid_setup, grid_check, grid_solve),
    task!("08-park", park_setup, park_check, park_solve),
    task!("09-load", load_setup, load_check, load_solve),
    task!("10-survey", survey_setup, survey_check, survey_solve),
    task!("11-drive", drive_setup, drive_check, drive_solve),
    task!("12-course", course_setup, course_check, course_solve),
    task!("13-find", find_setup, find_check, find_solve),
];

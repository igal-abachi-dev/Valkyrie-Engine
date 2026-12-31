//! `valk` as a program: the command line, MCP, the served session and the merge driver.

use serde_json::{Value as Json, json};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

const VALK: &str = env!("CARGO_BIN_EXE_valk");

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn town() -> String {
    repository().join("tests/conversations/town.valk").to_string_lossy().into_owned()
}

/// An empty folder of this test's own.
fn folder(name: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn valk(folder: &Path, args: &[&str]) -> Output {
    Command::new(VALK).args(args).current_dir(folder).output().unwrap()
}

fn text(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

struct Mcp {
    child: Child,
    output: BufReader<std::process::ChildStdout>,
    next: u64,
}

impl Mcp {
    fn start(folder: &Path, args: &[&str]) -> Mcp {
        let mut child = Command::new(VALK)
            .arg("mcp")
            .args(args)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(child.stdout.take().unwrap());
        Mcp { child, output, next: 0 }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.child.stdin.as_mut().unwrap(), "{line}").unwrap();
    }

    fn read(&mut self) -> Json {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    fn request(&mut self, method: &str, params: Json) -> Json {
        self.next += 1;
        let message = json!({"jsonrpc": "2.0", "id": self.next, "method": method, "params": params});
        self.send(&message.to_string());
        loop {
            let answer = self.read();
            if answer["id"] == json!(self.next) {
                return answer;
            }
        }
    }

    fn tool(&mut self, name: &str, arguments: Json) -> Json {
        self.request("tools/call", json!({"name": name, "arguments": arguments}))["result"].take()
    }
}

impl Drop for Mcp {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// What differs from run to run by its nature.
fn steady(mut value: Json) -> Json {
    if let Some(systems) = value.get_mut("systems").and_then(Json::as_array_mut) {
        systems.iter_mut().for_each(|s| s["ms"] = json!(0));
    }
    value
}

#[test]
fn every_tool_gives_the_same_answer_from_the_command_line_and_mcp() {
    let dir = folder("parity");
    let lamp = "00000000000000a1";
    let set = json!({"op": "set", "id": lamp, "field": "Lamp.watts", "value": 9});
    let calls: Vec<(&str, Json)> = vec![
        ("summary", json!({})),
        ("components", json!({})),
        ("query", json!({"with": ["Lamp"], "fields": ["Lamp.watts"]})),
        ("get", json!({"id": lamp})),
        ("edit", json!({"commands": [set]})),
        ("step", json!({"ticks": 3})),
        ("undo", json!({})),
        ("redo", json!({})),
        ("restore", json!({"tick": 0})),
        ("begin", json!({})),
        ("commit", json!({"transaction": 1})),
        ("rollback", json!({"transaction": 1})),
        ("run_until", json!({"where": [{"field": "Health.points", "compare": "<", "value": 1}], "max_ticks": 100})),
        ("render_capture", json!({"width": 64, "height": 36})),
        ("render_pick", json!({"pixel": [320, 180]})),
        ("rules", json!({})),
        ("reload", json!({})),
        ("tune_save", json!({"file": "tuned.json"})),
        ("rule_add", json!({"rule": {"name": "sane", "check": "finite"}})),
        ("rule_remove", json!({"name": "none"})),
        ("history", json!({})),
        ("writer", json!({"id": lamp, "component": "Lamp"})),
        ("logs", json!({})),
        ("performance", json!({})),
        ("watch", json!({"name": "w", "with": ["Lamp"]})),
        ("verify", json!({})),
        ("journal_save", json!({"path": "j.json"})),
        ("replay", json!({"path": "j.json"})),
        ("branch", json!({"ticks": 2, "branches": [[set]]})),
        ("scene_save", json!({})),
        ("tools", json!({"search": "rule"})),
        ("call", json!({"name": "summary"})),
    ];
    // What has to have happened in a session before a tool has something to work on.
    let before = |tool: &str| -> Vec<(&str, Json)> {
        let edit = ("edit", json!({"commands": [set]}));
        let begin = ("begin", json!({}));
        let staged = ("edit", json!({"commands": [set], "transaction": 1}));
        match tool {
            "undo" | "history" | "writer" => vec![edit],
            "redo" => vec![edit, ("undo", json!({}))],
            "commit" | "rollback" => vec![begin, staged],
            "rule_remove" => vec![("rule_add", json!({"rule": {"name": "none", "check": "finite"}}))],
            "logs" => vec![("step", json!({"ticks": 40}))],
            _ => Vec::new(),
        }
    };
    let named: Vec<&str> = calls.iter().map(|c| c.0).collect();
    let all: Vec<&str> = valkyrie_control::tools().iter().map(|t| t.name).collect();
    assert_eq!(named, all, "every tool is in this test");
    let scene = town();
    for (name, args) in calls {
        // Each way gets a fresh session of the same scene.
        // From the terminal, one session means one script.
        let mut turns: Vec<Json> = before(name).iter().map(|(t, a)| json!({"tool": t, "args": a})).collect();
        turns.push(json!({"tool": name, "args": args}));
        std::fs::write(dir.join("turns.json"), json!({ "turns": turns }).to_string()).unwrap();
        let played = valk(&dir, &["script", "turns.json", "--scene", &scene]);
        let played = text(&played);
        let last = played.lines().rev().find_map(|l| l.strip_prefix("< ")).unwrap_or_else(|| panic!("{name}"));
        let cli: Json = serde_json::from_str(last).unwrap_or_else(|e| panic!("{name}: {e}"));
        let mut mcp = Mcp::start(&dir, &["--scene", &scene]);
        for (tool, arguments) in before(name) {
            assert_eq!(mcp.tool(tool, arguments)["isError"], false, "{name}: {tool} first");
        }
        let answer = mcp.tool(name, args);
        assert_eq!(steady(answer["structuredContent"].clone()), steady(cli.clone()), "{name}");
        assert_eq!(answer["isError"], json!(cli.get("errors").is_some()), "{name}");
    }
}

#[test]
fn mcp_speaks_both_protocols_and_answers_mistakes_as_data() {
    let dir = folder("mcp");
    let scene = town();
    let mut mcp = Mcp::start(&dir, &["--scene", &scene]);
    let hello = mcp.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}}));
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(hello["result"]["serverInfo"]["name"], "valkyrie");
    mcp.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let listed = mcp.request("tools/list", json!({}))["result"]["tools"].as_array().unwrap().clone();
    assert!(listed.len() < valkyrie_control::tools().len(), "only the core tools are listed");
    assert!(listed.iter().all(|t| t["inputSchema"]["type"] == "object"));
    let wrong = mcp.tool("edit", json!({"commands": [{"op": "despawn", "id": "00000000000000ff"}]}));
    assert_eq!(wrong["isError"], true);
    assert_eq!(wrong["structuredContent"]["errors"][0]["code"], "api.no_entity");
    assert!(wrong["structuredContent"]["errors"][0]["fix"].is_string());
    assert_eq!(mcp.request("tools/call", json!({"name": "nothing"}))["error"]["code"], -32602);
    assert_eq!(mcp.request("resources/list", json!({}))["error"]["code"], -32601);
    mcp.send("this is not JSON");
    assert_eq!(mcp.read()["error"]["code"], -32700);
    mcp.send(r#"[{"jsonrpc":"2.0","id":"a","method":"ping"},{"jsonrpc":"2.0","method":"ping"}]"#);
    assert_eq!(mcp.read(), json!([{"jsonrpc": "2.0", "id": "a", "result": {}}]));

    let meta = |version: &str| json!({"_meta": {"io.modelcontextprotocol/protocolVersion": version}});
    let found = mcp.request("server/discover", meta("2026-07-28"));
    assert_eq!(found["result"]["resultType"], "complete");
    assert_eq!(found["result"]["supportedVersions"][0], "2026-07-28");
    assert_eq!(mcp.request("tools/list", meta("2026-07-28"))["result"]["cacheScope"], "public");
    let refused = mcp.request("tools/list", meta("2031-01-01"));
    assert_eq!(
        (refused["error"]["code"].clone(), refused["error"]["data"]["requested"].clone()),
        (json!(-32022), json!("2031-01-01"))
    );
}

#[test]
fn a_long_run_reports_progress_and_can_be_cancelled() {
    let dir = folder("cancel");
    let mut mcp = Mcp::start(&dir, &["--scene", &town()]);
    mcp.send(
        r#"{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"step","arguments":{"ticks":1000000},"_meta":{"progressToken":"p"}}}"#,
    );
    let first = mcp.read();
    assert_eq!(first["method"], "notifications/progress");
    assert_eq!(first["params"]["total"], 1_000_000);
    mcp.send(r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":7}}"#);
    // No answer to the cancelled request; the next one is served, part of the way along.
    let summary = mcp.tool("summary", json!({}));
    let tick = summary["structuredContent"]["tick"].as_u64().unwrap();
    assert!(tick < 1_000_000, "{tick}");
}

#[test]
fn rights_are_what_the_server_was_started_with() {
    let dir = folder("rights");
    let mut mcp = Mcp::start(&dir, &["--scene", &town(), "--allow", "read"]);
    assert_eq!(mcp.tool("summary", json!({}))["isError"], false);
    let refused = mcp.tool("step", json!({"ticks": 1}));
    assert_eq!(refused["structuredContent"]["errors"][0]["code"], "api.not_allowed");
}

struct Served(Child);

impl Drop for Served {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(windows)]
#[test]
fn several_commands_and_an_mcp_client_share_a_served_session() {
    let dir = folder("serve");
    let name = format!("test-valk-{}", std::process::id());
    let mut child = Command::new(VALK)
        .args(["serve", "--name", &name, "--scene", &town()])
        .current_dir(&dir)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut ready = String::new();
    BufReader::new(child.stderr.take().unwrap()).read_line(&mut ready).unwrap();
    let _served = Served(child);
    assert!(ready.contains("serving"), "{ready}");
    let run = |args: &[&str]| {
        let mut all = args.to_vec();
        all.extend(["--connect", &name, "--json"]);
        let output = valk(&dir, &all);
        serde_json::from_str::<Json>(&text(&output)).unwrap_or_else(|e| panic!("{e}: {output:?}"))
    };
    run(&["patch", "--commands", r#"{"op":"set","id":"00000000000000a1","field":"Lamp.watts","value":7}"#]);
    run(&["step", "--ticks", "5"]);
    let mut mcp = Mcp::start(&dir, &["--connect", &name]);
    let got = mcp.tool("get", json!({"id": "00000000000000a1"}));
    assert_eq!(got["structuredContent"]["fields"]["Lamp.watts"], 7.0);
    assert_eq!(run(&["summary"])["tick"], 5);
    run(&["undo"]);
    let got = mcp.tool("get", json!({"id": "00000000000000a1"}));
    assert_eq!(got["structuredContent"]["fields"]["Lamp.watts"], 60.0);

    // A client may give up rights; the server holds it to that.
    let mut reader = Mcp::start(&dir, &["--connect", &name, "--allow", "read"]);
    let refused = reader.tool("step", json!({"ticks": 1}));
    assert_eq!(refused["structuredContent"]["errors"][0]["code"], "api.not_allowed");
    assert_eq!(run(&["step", "--allow", "read"])["errors"][0]["code"], "api.not_allowed");
    assert_eq!(run(&["summary"])["tick"], 5);
    // And the next caller, who gave nothing up, has them all.
    assert_eq!(run(&["step"])["tick"], 6);

    // Clients that come and go at once do not end the session.
    for _ in 0..20 {
        drop(valkyrie_engine::pipe::connect(&name).unwrap());
    }
    assert_eq!(run(&["summary"])["tick"], 6);
}

#[test]
fn exit_codes_a_script_can_rely_on() {
    let dir = folder("codes");
    let scene = town();
    let code = |args: &[&str]| valk(&dir, args).status.code().unwrap();
    assert_eq!(code(&["summary", "--scene", &scene]), 0);
    assert_eq!(code(&["--help"]), 0);
    assert_eq!(code(&["check", "--help"]), 0);
    assert_eq!(code(&["summary", "--scene", "none.valk"]), 2);
    assert_eq!(code(&["nonsense"]), 2);
    assert_eq!(code(&["step", "--tick", "1"]), 2);
    let rule = r#"[{"name":"x","check":"field","field":"Lamp.watts","compare":"<","value":50}]"#;
    assert_eq!(code(&["check", "--scene", &scene, "--ticks", "2", "--rules", rule]), 1);
    assert_eq!(code(&["record", "j.json", "--scene", &scene, "--ticks", "20"]), 0);
    assert_eq!(code(&["replay", "j.json"]), 0);
    let journal = std::fs::read_to_string(dir.join("j.json")).unwrap();
    std::fs::write(dir.join("t.json"), journal.replace("Velocity.linear = [10.0", "Velocity.linear = [11.0")).unwrap();
    assert_eq!(code(&["replay", "t.json"]), 1);
    let fork = code(&["fork", "--scene", &scene, "--at", "5", "--ticks", "5", "--branches", "[[],[]]"]);
    assert_eq!(fork, 0);
    let wrong = r#"{"op":"despawn","id":"00000000000000ff"}"#;
    let branches = format!("[[{wrong}]]");
    assert_eq!(code(&["fork", "--scene", &scene, "--ticks", "1", "--branches", &branches]), 1);
    assert_eq!(code(&["patch", "--scene", &scene, "--dry-run", "--commands", wrong]), 1);
}

#[test]
fn the_merge_driver_merges_what_does_not_clash() {
    let dir = folder("merge");
    let base = std::fs::read_to_string(town()).unwrap();
    let ours = base.replace("Lamp.watts = 60.0", "Lamp.watts = 70.0");
    let theirs = base.replace("Lamp.watts = 40.0", "Lamp.watts = 45.0");
    let clash = base.replace("Lamp.watts = 60.0", "Lamp.watts = 80.0");
    for (name, text) in [("base", &base), ("ours", &ours), ("theirs", &theirs), ("clash", &clash)] {
        std::fs::write(dir.join(name), text).unwrap();
    }
    assert_eq!(valk(&dir, &["merge", "base", "ours", "theirs"]).status.code(), Some(0));
    let merged = std::fs::read_to_string(dir.join("ours")).unwrap();
    assert!(merged.contains("Lamp.watts = 70.0") && merged.contains("Lamp.watts = 45.0"));
    let conflicted = valk(&dir, &["merge", "base", "ours", "clash"]);
    assert_eq!(conflicted.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&conflicted.stderr).contains("Lamp.watts"));
    assert!(text(&valk(&dir, &["merge", "--install"])).contains("merge.valk.driver"));
}

#[test]
fn the_conversations_of_the_interface_play_from_the_terminal() {
    let dir = folder("conversations");
    let from = repository().join("tests/conversations");
    let mut played = 0;
    for entry in std::fs::read_dir(&from).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|x| x == "json") {
            let output = valk(&dir, &["script", &file.to_string_lossy(), "--scene", &town()]);
            assert!(output.status.success(), "{}: {}", file.display(), String::from_utf8_lossy(&output.stderr));
            played += 1;
        }
    }
    assert_eq!(played, 5);
}

/// Changing a component, a tool or an error without its documentation fails here.
/// `VALKYRIE_BLESS=1 cargo test -p valk` writes the pages anew.
#[test]
fn the_generated_reference_is_current() {
    let docs = repository().join("docs/reference");
    let made = folder("reference");
    let out = valk(&made, &["api", "docs", "."]);
    assert!(out.status.success(), "{out:?}");
    for name in ["components.md", "tools.md", "errors.md"] {
        let fresh = std::fs::read_to_string(made.join(name)).unwrap();
        if std::env::var_os("VALKYRIE_BLESS").is_some() {
            std::fs::create_dir_all(&docs).unwrap();
            std::fs::write(docs.join(name), &fresh).unwrap();
        }
        let kept = std::fs::read_to_string(docs.join(name)).unwrap_or_default().replace("\r\n", "\n");
        assert!(kept == fresh, "docs/reference/{name} is out of date: run VALKYRIE_BLESS=1 cargo test -p valk");
    }
    let dump: Json = serde_json::from_slice(&valk(&made, &["api", "dump"]).stdout).unwrap();
    assert!(dump["components"].as_array().unwrap().len() > 8 && dump["tools"].as_array().unwrap().len() > 20);
}

/// Every error code in the source is explained.
#[test]
fn every_error_code_is_documented() {
    let catalogue = std::fs::read_to_string(repository().join("crates/valk/src/errors.rs")).unwrap();
    let mut folders = vec![repository().join("crates")];
    let mut missing = std::collections::BTreeSet::new();
    let mut seen = 0;
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "tests" && n != "target") {
                    folders.push(path);
                }
            } else if path.extension().is_some_and(|x| x == "rs") {
                let mut before = "";
                for part in std::fs::read_to_string(&path).unwrap().split('"') {
                    // The name of a system or a resource, not an error code.
                    let system = ["add_exclusive(", ".add(", "const NAME: &'static str ="]
                        .iter()
                        .any(|s| before.trim_end().ends_with(s));
                    before = part;
                    let Some((area, rest)) = part.split_once('.') else { continue };
                    let code = matches!(
                        area,
                        "api"
                            | "build"
                            | "core"
                            | "ecs"
                            | "engine"
                            | "input"
                            | "physics"
                            | "scene"
                            | "script"
                            | "tuning"
                            | "vehicle"
                    ) && !rest.is_empty()
                        && rest.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
                    if code && !system && !matches!(rest, "rs" | "md" | "valk" | "json" | "exe") {
                        seen += 1;
                        if !catalogue.contains(&format!("(\"{part}\",")) {
                            missing.insert(part.to_string());
                        }
                    }
                }
            }
        }
    }
    assert!(seen > 80, "{seen}");
    assert!(missing.is_empty(), "add to crates/valk/src/errors.rs: {missing:?}");
}

/// Splits a shell line at spaces, keeping '...' together.
fn words(line: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '\'' => quoted = !quoted,
            ' ' if !quoted => out.push(String::new()),
            c => out.last_mut().expect("never empty").push(c),
        }
    }
    out.retain(|w| !w.is_empty());
    out
}

#[test]
fn the_examples_in_the_guides_run() {
    let mut ran = 0;
    for entry in std::fs::read_dir(repository().join("docs/guides")).unwrap() {
        let file = entry.unwrap().path();
        let dir = folder("guides");
        std::fs::copy(town(), dir.join("town.valk")).unwrap();
        for line in std::fs::read_to_string(&file).unwrap().lines() {
            let Some(command) = line.strip_prefix("$ valk ") else { continue };
            let (command, expected) = match command.split_once("  # exit ") {
                Some((command, code)) => (command, code.trim().parse().unwrap()),
                None => (command, 0),
            };
            let args = words(command);
            let args: Vec<&str> = args.iter().map(String::as_str).collect();
            let output = valk(&dir, &args);
            assert_eq!(output.status.code(), Some(expected), "{}: {command}\n{output:?}", file.display());
            ran += 1;
        }
    }
    assert!(ran >= 15, "{ran}");
}

#[test]
fn the_scenes_written_in_the_guides_load() {
    let mut loaded = 0;
    for entry in std::fs::read_dir(repository().join("docs/guides")).unwrap() {
        let text = std::fs::read_to_string(entry.unwrap().path()).unwrap().replace("\r\n", "\n");
        for block in text.split("```valk\n").skip(1) {
            let dir = folder("scenes");
            std::fs::write(dir.join("a.valk"), block.split("```").next().unwrap()).unwrap();
            let output = valk(&dir, &["summary", "--scene", "a.valk"]);
            assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
            loaded += 1;
        }
    }
    assert!(loaded >= 1);
}

/// Each vehicle is made and driven with the commands an agent has: no source, no scene file.
#[test]
fn an_agent_can_make_and_drive_every_vehicle() {
    let dir = folder("vehicles");
    let mut mcp = Mcp::start(&dir, &["--scene", &town()]);
    let ground = json!({"op": "spawn", "components": {
        "Transform": {"position": [0.0, -1.0, 500.0]}, "BoxShape": {"half": [200.0, 1.0, 200.0]}}});
    assert_eq!(mcp.tool("edit", json!({"commands": [ground]}))["isError"], false);
    let kinds = ["car", "car_with_anti_roll_bars", "motorcycle", "tank", "hot_hatch", "sport_coupe", "electric_sedan"];
    let calls: Vec<Json> = (kinds.iter().zip(0..))
        .map(|(kind, i)| {
            let args = json!({"kind": kind, "x": i * 20, "y": 0.7, "z": 400, "heading": 0});
            json!({"op": "call", "name": "vehicle", "args": args})
        })
        .collect();
    let made = mcp.tool("edit", json!({"commands": calls}));
    assert_eq!(made["isError"], false, "{made}");

    let found = |mcp: &mut Mcp| -> Vec<(String, f64)> {
        let query = json!({"with": ["Vehicle"], "fields": ["Transform.position"]});
        let answer = mcp.tool("query", query);
        let entities = answer["structuredContent"]["items"].as_array().unwrap_or_else(|| panic!("{answer}"));
        let place = |e: &Json, axis: usize| e["Transform.position"][axis].as_f64().unwrap();
        // In the order of their kinds: each was put 20 m further along x than the one before.
        let mut entities = entities.clone();
        entities.sort_by(|a, b| place(a, 0).total_cmp(&place(b, 0)));
        entities.iter().map(|e| (e["id"].as_str().unwrap().to_string(), place(e, 2))).collect()
    };
    let before = found(&mut mcp);
    assert_eq!(before.len(), kinds.len());
    let drive: Vec<Json> = (before.iter().zip(kinds))
        .flat_map(|((id, _), kind)| {
            let fields: &[&str] = if kind == "tank" { &["left_track", "right_track"] } else { &["throttle"] };
            fields.iter().map(
                move |field| json!({"op": "set", "id": id, "field": format!("VehicleInput.{field}"), "value": 0.6}),
            )
        })
        .collect();
    assert_eq!(mcp.tool("edit", json!({"commands": drive}))["isError"], false);
    assert_eq!(mcp.tool("step", json!({"seconds": 4}))["isError"], false);
    for ((id, at), (_, was)) in found(&mut mcp).iter().zip(&before) {
        assert!(at - was > 5.0, "{id} drove {} m", at - was);
    }
    // The same commands, replayed, give the same World.
    let verified = mcp.tool("call", json!({"name": "verify"}));
    assert_eq!(verified["isError"], false, "{verified}");

    let wrong = mcp.tool(
        "edit",
        json!({"commands": [
        {"op": "call", "name": "vehicle", "args": {"kind": "boat", "x": 0, "y": 1, "z": 0, "heading": 0}}]}),
    );
    assert_eq!(wrong["structuredContent"]["errors"][0]["code"], "api.bad_argument", "{wrong}");
}

#[test]
fn an_agent_can_ask_the_physics_world_questions() {
    let dir = folder("questions");
    let mut mcp = Mcp::start(&dir, &["--scene", &town()]);
    let block = json!({"op": "spawn", "id": "00000000000000aa", "components": {
        "Transform": {"position": [50.0, 1.0, 0.0]}, "BoxShape": {"half": [1.0, 1.0, 1.0]}}});
    assert_eq!(mcp.tool("edit", json!({"commands": [block]}))["isError"], false);
    let listed = mcp.tool("tools", json!({"search": "ray"}));
    assert!(listed["structuredContent"]["items"].to_string().contains("raycast"), "{listed}");

    let ask = |mcp: &mut Mcp, name: &str, args: Json| mcp.tool("call", json!({"name": name, "args": args}));
    let down = json!({"from": [50.0, 10.0, 0.0], "direction": [0.0, -1.0, 0.0]});
    let miss = json!({"from": [50.0, 10.0, 0.0], "direction": [0.0, 1.0, 0.0]});
    let found = ask(&mut mcp, "raycast", json!({"rays": [down, miss]}));
    let items = &found["structuredContent"]["items"];
    assert_eq!(items[0]["id"], "00000000000000aa", "{found}");
    assert!((items[0]["distance"].as_f64().unwrap() - 8.0).abs() < 1e-3, "{found}");
    assert_eq!(items[1], Json::Null, "{found}");

    let swept = ask(&mut mcp, "sweep", json!({"shape": {"sphere": 0.5}, "rays": [down]}));
    assert!((swept["structuredContent"]["items"][0]["distance"].as_f64().unwrap() - 7.5).abs() < 1e-3, "{swept}");
    let at = json!([[50.0, 1.0, 0.0], [50.0, 30.0, 0.0]]);
    let inside = ask(&mut mcp, "overlap", json!({"shape": {"box": [0.1, 0.1, 0.1]}, "at": at}));
    assert_eq!(inside["structuredContent"]["items"], json!([["00000000000000aa"], []]), "{inside}");

    for (name, args) in [
        ("raycast", json!({"rays": [{"form": [0, 0, 0]}]})),
        ("raycast", json!({})),
        ("sweep", json!({"shape": {"cone": 1}, "rays": []})),
        ("overlap", json!({"shape": {"sphere": -1}, "at": []})),
    ] {
        let refused = ask(&mut mcp, name, args);
        assert_eq!(refused["structuredContent"]["errors"][0]["code"], "api.bad_argument", "{refused}");
    }
}

/// A game made by `valk new`, ready to build without the network.
fn new_game(name: &str) -> PathBuf {
    let dir = folder(name);
    let made = valk(&dir, &["new", "cart"]);
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    dir.join("cart")
}

/// Changes one thing in a game's source.
fn rewrite(game: &Path, from: &str, to: &str) {
    let file = game.join("src/lib.rs");
    let source = std::fs::read_to_string(&file).unwrap();
    assert!(source.contains(from), "{source}");
    std::fs::write(file, source.replace(from, to)).unwrap();
}

/// One tool over MCP, by name for those that are listed and through `call` for the rest.
fn tool(mcp: &mut Mcp, name: &str, args: Json) -> Json {
    let params = match name {
        "reload" | "tune_save" => json!({"name": "call", "arguments": {"name": name, "args": args}}),
        _ => json!({"name": name, "arguments": args}),
    };
    mcp.request("tools/call", params)["result"]["structuredContent"].clone()
}

fn travelled(mcp: &mut Mcp) -> f64 {
    let found = tool(mcp, "query", json!({"with": ["Cart"], "fields": ["Cart.travelled"]}));
    found["items"][0]["Cart.travelled"].as_f64().unwrap_or_else(|| panic!("{found}"))
}

#[test]
fn a_new_game_builds_and_passes_its_own_test() {
    let game = new_game("new-game");
    let ran = Command::new(VALK)
        .args(["script", "test.json", "--game", "."])
        .current_dir(&game)
        .env("CARGO_NET_OFFLINE", "true")
        .output()
        .unwrap();
    assert!(ran.status.success(), "{}{}", text(&ran), String::from_utf8_lossy(&ran.stderr));
    // Never over files that are there.
    let again = valk(game.parent().unwrap(), &["new", "cart"]);
    assert_eq!(again.status.code(), Some(2), "{}", text(&again));
}

#[test]
fn code_changed_in_a_running_session_keeps_the_state() {
    let game = new_game("reload-game");
    let mut mcp = Mcp::start(&game, &["--game", "."]);
    tool(&mut mcp, "edit", json!({"commands": [{"op": "input", "action": "accelerate", "value": 1}]}));
    tool(&mut mcp, "step", json!({"ticks": 60}));
    let before = travelled(&mut mcp);
    assert!((before - 3.0).abs() < 0.01, "{before}");
    assert_eq!(tool(&mut mcp, "reload", json!({}))["reloaded"], false);

    // A build error says where, and the old code keeps running.
    rewrite(&game, "cart.travelled += step;", "cart.travelled += stpe;");
    let refused = tool(&mut mcp, "reload", json!({}));
    assert_eq!(refused["errors"][0]["code"], "build.failed", "{refused}");
    let message = refused["errors"][0]["message"].as_str().unwrap().replace('\\', "/");
    assert!(message.contains("src/lib.rs:"), "{message}");
    tool(&mut mcp, "step", json!({"ticks": 60}));
    assert!((travelled(&mut mcp) - 6.0).abs() < 0.01);

    // Twice as fast from here on; what was travelled stays.
    rewrite(&game, "cart.travelled += stpe;", "cart.travelled += step * 2.0;");
    let started = std::time::Instant::now();
    let reloaded = tool(&mut mcp, "reload", json!({}));
    eprintln!("reload after a one-line change: {:.2} s", started.elapsed().as_secs_f64());
    assert_eq!(reloaded["reloaded"], true, "{reloaded}");
    assert!((travelled(&mut mcp) - 6.0).abs() < 0.01);
    tool(&mut mcp, "step", json!({"ticks": 60}));
    assert!((travelled(&mut mcp) - 12.0).abs() < 0.01);

    // A tuned value holds through a reload, until its file says something new.
    tool(&mut mcp, "edit", json!({"commands": [{"op": "tune", "name": "cart_speed", "value": 6}]}));
    rewrite(&game, "step * 2.0;", "step;");
    tool(&mut mcp, "reload", json!({}));
    assert_eq!(tool(&mut mcp, "summary", json!({}))["tuning"]["cart_speed"]["value"], 6.0);
    assert_eq!(tool(&mut mcp, "tune_save", json!({"file": "tuning.json"}))["saved"], "tuning.json");
    assert!(std::fs::read_to_string(game.join("tuning.json")).unwrap().contains("6.0"));
    assert_eq!(tool(&mut mcp, "verify", json!({}))["same"], true);

    // A file that cannot be read, such as one saved as UTF-16, is not a file that is not there.
    let bindings = std::fs::read_to_string(game.join("input.json")).unwrap();
    let wide: Vec<u8> = "\u{feff}".encode_utf16().chain(bindings.encode_utf16()).flat_map(u16::to_le_bytes).collect();
    std::fs::write(game.join("input.json"), wide).unwrap();
    let refused = tool(&mut mcp, "reload", json!({}));
    assert_eq!(refused["errors"][0]["code"], "input.bad_file", "{refused}");
    assert_eq!(tool(&mut mcp, "summary", json!({}))["tuning"]["cart_speed"]["value"], 6.0);
}

#[test]
fn dev_reloads_when_a_file_changes() {
    let game = new_game("dev-game");
    let name = format!("valk-dev-{}", std::process::id());
    let child = Command::new(VALK)
        .args(["dev", "--game", ".", "--name", &name])
        .current_dir(&game)
        .env("CARGO_NET_OFFLINE", "true")
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut served = Served(child);
    let errors = BufReader::new(served.0.stderr.take().unwrap());
    let (sender, lines) = std::sync::mpsc::channel();
    std::thread::spawn(move || errors.lines().map_while(Result::ok).try_for_each(|line| sender.send(line)));
    let next = || lines.recv_timeout(std::time::Duration::from_secs(120)).expect("`valk dev` said nothing");
    let ready = next();
    assert!(ready.contains("reloading on changes"), "{ready}");

    rewrite(&game, "cart.travelled += step;", "cart.travelled += step * 2.0;");
    let said = next();
    assert!(said.contains("\"reloaded\":true"), "{said}");
}

#[test]
fn the_empty_game_of_the_repository_is_what_new_writes() {
    let made = new_game("same-game");
    let kept = repository().join("games/empty");
    let read = |root: &Path, file: &str| std::fs::read_to_string(root.join(file)).unwrap().replace("\r\n", "\n");
    for file in [".gitignore", "src/lib.rs", "main.valk", "input.json", "tuning.json", "test.json"] {
        assert_eq!(read(&kept, file), read(&made, file), "games/empty/{file}");
    }
    // Their names differ, and how far down the engine is.
    let manifest = |root: &Path| {
        read(root, "Cargo.toml")
            .lines()
            .filter(|l| !l.starts_with("name") && !l.starts_with("valkyrie-game"))
            .collect::<Vec<_>>()
            .join("\n")
    };
    assert_eq!(manifest(&kept), manifest(&made));
}

#[test]
fn the_brake_example_stops_a_car_short_of_a_wall() {
    let game = new_game("brake-game");
    std::fs::write(game.join("src/lib.rs"), include_str!("games/brake.rs")).unwrap();
    std::fs::write(game.join("main.valk"), "valk 1\n").unwrap();
    let mut mcp = Mcp::start(&game, &["--game", "."]);
    let block = |at: [f64; 3], half: [f64; 3]| json!({"op": "spawn", "components": {"Transform": {"position": at}, "BoxShape": {"half": half}}});
    // Ground, and a wall whose near face is 80 m ahead.
    let car = json!({"op": "call", "name": "vehicle", "args": {"kind": "car", "x": 0, "y": 0.7, "z": 0, "heading": 0}});
    let world = [block([0.0, -0.5, 0.0], [50.0, 0.5, 200.0]), block([0.0, 2.0, 81.0], [10.0, 2.0, 1.0]), car];
    let made = tool(&mut mcp, "edit", json!({ "commands": world }));
    let car = made["spawned"][2].as_str().unwrap_or_else(|| panic!("{made}")).to_string();
    let add = |component: &str| json!({"op": "add", "id": car, "component": component, "values": {}});
    let made = tool(&mut mcp, "edit", json!({"commands": [add("Autopilot"), add("RayProbe")]}));
    assert!(made["errors"].is_null(), "{made}");

    let at = |mcp: &mut Mcp| {
        let found =
            tool(mcp, "query", json!({"with": ["Autopilot"], "fields": ["Transform.position", "Velocity.linear"]}));
        let item = &found["items"][0];
        let z = item["Transform.position"][2].as_f64().unwrap_or_else(|| panic!("{found}"));
        (z, item["Velocity.linear"][2].as_f64().unwrap())
    };
    let mut fastest = 0.0f64;
    for _ in 0..24 {
        tool(&mut mcp, "step", json!({"ticks": 30}));
        fastest = fastest.max(at(&mut mcp).1);
    }
    let (z, speed) = at(&mut mcp);
    assert!(fastest > 8.0, "it drove at {fastest} m/s at most");
    assert!(speed.abs() < 0.2, "still {speed} m/s at {z}");
    // Stopped: past halfway, and the car's front clear of the wall.
    assert!(z > 40.0 && z < 77.0, "stopped at {z}");
}

/// The game written out in the guide builds and does what it says.
#[test]
fn the_game_in_the_guide_builds_and_counts() {
    let text = std::fs::read_to_string(repository().join("docs/guides/write-a-game.md")).unwrap().replace("\r\n", "\n");
    let source = text.split("```rust\n").nth(1).and_then(|t| t.split("```").next()).unwrap();
    let game = new_game("guide-game");
    std::fs::write(game.join("src/lib.rs"), source).unwrap();
    std::fs::write(game.join("main.valk"), "valk 1\n").unwrap();
    std::fs::write(game.join("input.json"), r#"{"reset": {}}"#).unwrap();
    let mut mcp = Mcp::start(&game, &["--game", "."]);
    let gate = json!({"op": "spawn", "components": {
        "Gate": {}, "Trigger": {}, "Transform": {"position": [0, 0, 0]}, "BoxShape": {"half": [2, 2, 2]}}});
    // A ball that falls into the gate from above.
    let ball = json!({"op": "spawn", "components": {
        "Transform": {"position": [0, 5, 0]}, "SphereShape": {"radius": 0.5}, "RigidBody": {"mass": 1}}});
    let made = tool(&mut mcp, "edit", json!({"commands": [gate, ball]}));
    assert!(made["errors"].is_null(), "{made}");
    let passes = |mcp: &mut Mcp| {
        tool(mcp, "query", json!({"with": ["Gate"], "fields": ["Gate.passes"]}))["items"][0]["Gate.passes"].clone()
    };
    tool(&mut mcp, "step", json!({"ticks": 120}));
    assert_eq!(passes(&mut mcp), 1);
    tool(&mut mcp, "edit", json!({"commands": [{"op": "input", "action": "reset", "value": 1}]}));
    tool(&mut mcp, "step", json!({"ticks": 1}));
    assert_eq!(passes(&mut mcp), 0);
}

/// The components an entity needs to be seen.
#[cfg(windows)]
fn seen_at(x: f64, size: f64) -> Json {
    json!({"op": "spawn", "components": {
        "Transform": {"position": [x, size / 2.0, 0.0]},
        "Model": {"size": [size, size, size]},
    }})
}

#[cfg(windows)]
#[test]
fn a_session_played_in_a_window_replays_without_one() {
    let dir = folder("play");
    let played =
        valk(&dir, &["play", "--hidden", "--ticks", "20", "--journal", "j.json", "--scene", &town(), "--json"]);
    assert_eq!(played.status.code(), Some(0), "{}", String::from_utf8_lossy(&played.stderr));
    let said: Json = serde_json::from_str(text(&played).trim()).unwrap();
    assert_eq!(said["ticks"], 20);
    assert!(said["frames"].as_u64().unwrap() > 0, "{said}");
    let replayed = valk(&dir, &["replay", "j.json", "--scene", &town(), "--json"]);
    assert_eq!(replayed.status.code(), Some(0), "{}", text(&replayed));
}

/// What cannot be kept is refused before anyone has played: not after.
#[cfg(windows)]
#[test]
fn a_play_that_could_not_be_recorded_does_not_start() {
    let dir = folder("play-refused");
    std::fs::write(dir.join("notes.json"), "{}").unwrap();
    let play = |more: &[&str]| {
        // Ten seconds of game, were it to start.
        let mut args = vec!["play", "--hidden", "--ticks", "600", "--scene"];
        let scene = town();
        args.push(&scene);
        args.extend_from_slice(more);
        let started = std::time::Instant::now();
        let out = valk(&dir, &args);
        assert!(started.elapsed().as_secs() < 8, "{more:?} played first");
        assert_ne!(out.status.code(), Some(0), "{more:?}");
        format!("{}{}", text(&out), String::from_utf8_lossy(&out.stderr))
    };
    assert!(play(&["--journal", "session.txt"]).contains("api.bad_path"));
    assert!(play(&["--journal", "runs/session.json"]).contains("api.file"));
    assert!(play(&["--journal", "notes.json"]).contains("api.bad_path"));
    assert!(play(&["--allow", "read"]).contains("api.not_allowed"));
    assert!(play(&["--connect", "elsewhere"]).contains("--connect"));
    assert_eq!(std::fs::read_to_string(dir.join("notes.json")).unwrap(), "{}");
}

#[cfg(windows)]
#[test]
fn an_agent_gets_a_labelled_picture_and_finds_what_it_shows() {
    let dir = folder("pictures");
    let mut mcp = Mcp::start(&dir, &[]);
    mcp.request("initialize", json!({"protocolVersion": "2025-06-18", "capabilities": {}}));
    tool(&mut mcp, "edit", json!({"commands": [seen_at(-3.0, 2.0), seen_at(3.0, 1.0)]}));
    let view = json!({"from": [0.0, 3.0, 10.0], "to": [0.0, 1.0, 0.0]});

    let answer = mcp.tool("render_capture", view.clone());
    assert_eq!(answer["isError"], false, "{answer}");
    let image = &answer["content"][1];
    assert_eq!((image["type"].as_str(), image["mimeType"].as_str()), (Some("image"), Some("image/png")));
    assert!(image["data"].as_str().unwrap().starts_with("iVBORw0KGgo"));
    let told = &answer["structuredContent"];
    assert!(told.get("png").is_none() && !answer["content"][0]["text"].as_str().unwrap().contains("iVBOR"));
    assert_eq!((told["seen"].as_u64(), told["labels"].as_array().unwrap().len()), (Some(2), 2));

    // Every label names what is really at its pixel.
    for label in told["labels"].as_array().unwrap() {
        let mut args = view.clone();
        args["pixel"] = label["pixel"].clone();
        let at = tool(&mut mcp, "call", json!({"name": "render_pick", "args": args}));
        assert_eq!(at["id"], label["id"], "{label} {at}");
        assert!((at["distance"].as_f64().unwrap() - label["distance"].as_f64().unwrap()).abs() < 0.01);
        assert!((at["point"][0].as_f64().unwrap() - label["position"][0].as_f64().unwrap()).abs() < 1.1, "{at}");
    }
    let sky = tool(&mut mcp, "call", json!({"name": "render_pick", "args": {"pixel": [1, 1]}}));
    assert!(sky["id"].is_null(), "{sky}");

    let saved = tool(
        &mut mcp,
        "render_capture",
        json!({"views": [view, view], "width": 64, "height": 36, "path": "sheet.png"}),
    );
    assert_eq!((saved["width"].as_u64(), saved["height"].as_u64()), (Some(130), Some(36)));
    assert!(std::fs::read(dir.join("sheet.png")).unwrap().starts_with(b"\x89PNG"));
    std::fs::write(dir.join("other.png"), "not ours").unwrap();
    for (args, code) in [
        (json!({"path": "other.png"}), "api.bad_path"),
        (json!({"path": "../out.png"}), "api.bad_path"),
        (json!({"from": [0.0, 1.0, 2.0]}), "api.bad_argument"),
        (json!({"width": 4000}), "api.bad_argument"),
        (json!({"look": "heat"}), "api.bad_argument"),
        (json!({"show": ["colision"]}), "ecs.no_such_view"),
        (json!({"show": [1]}), "api.bad_argument"),
    ] {
        let refused = mcp.tool("render_capture", args);
        assert_eq!(refused["structuredContent"]["errors"][0]["code"], code, "{refused}");
    }

    // What collides instead of what is seen, and views over a picture.
    for args in [json!({"look": "collision"}), json!({"show": ["collision", "wheels"]})] {
        let answer = mcp.tool("render_capture", args);
        assert_eq!(answer["isError"], false, "{answer}");
    }

    // A thing is called by its name, and a picture can be of a tick gone by.
    let door = "00000000000000d0";
    let mut parts = seen_at(0.0, 0.5);
    parts["id"] = json!(door);
    parts["components"]["Name"] = json!({"name": "Red door"});
    parts["components"]["Velocity"] = json!({"linear": [1.0, 0.0, 0.0]});
    tool(&mut mcp, "edit", json!({ "commands": [parts] }));
    tool(&mut mcp, "step", json!({"ticks": 60}));
    let found = |answer: &Json| {
        let labels = answer["structuredContent"]["labels"].as_array().unwrap();
        labels.iter().find(|l| l["id"] == door).unwrap_or_else(|| panic!("{answer}")).clone()
    };
    let now = found(&mcp.tool("render_capture", view.clone()));
    assert_eq!(now["name"], "Red door", "{now}");
    assert!((now["position"][0].as_f64().unwrap() - 1.0).abs() < 0.01, "{now}");
    let mut earlier = view.clone();
    earlier["tick"] = json!(0);
    let before = mcp.tool("render_capture", earlier.clone());
    assert_eq!(before["structuredContent"]["tick"], 0, "{before}");
    assert!(found(&before)["position"][0].as_f64().unwrap().abs() < 0.01, "{before}");
    earlier["pixel"] = found(&before)["pixel"].clone();
    let at = tool(&mut mcp, "call", json!({"name": "render_pick", "args": earlier}));
    assert_eq!((at["id"].as_str(), at["tick"].as_u64()), (Some(door), Some(0)), "{at}");
    // Looking back changes nothing now.
    assert_eq!(found(&mcp.tool("render_capture", view.clone()))["position"], now["position"]);
    let ahead = mcp.tool("render_capture", json!({"tick": 1000}));
    assert_eq!(ahead["structuredContent"]["errors"][0]["code"], "api.no_such_tick", "{ahead}");

    // From the terminal the bytes are not printed.
    let printed = valk(&dir, &["tool", "render_capture", "--json"]);
    assert!(text(&printed).len() < 4000 && !text(&printed).contains("iVBOR"));
    assert!(String::from_utf8_lossy(&printed.stderr).contains("give `path`"));
}

/// A mood is given by name and then changed like anything else.
#[test]
fn an_agent_gives_a_scene_a_look_and_changes_one_value() {
    let dir = folder("looks");
    let scene = repository().join("tests/images/looks.valk");
    let mut mcp = Mcp::start(&dir, &["--scene", scene.to_str().unwrap()]);
    let apply = |mcp: &mut Mcp, recipe: &str| {
        let call = json!({"op": "call", "name": "look", "args": {"recipe": recipe}});
        mcp.tool("edit", json!({"commands": [call]}))
    };
    let fields = |mcp: &mut Mcp| -> Json {
        let mut all = Vec::new();
        for (with, fields) in [
            ("Daylight", ["Daylight.hour", "Daylight.fog"]),
            ("Grade", ["Grade.saturation", "Grade.grain"]),
            ("Lens", ["Lens.focus", "Lens.motion_blur"]),
            ("FollowCamera", ["FollowCamera.distance", "FollowCamera.shoulder"]),
            ("Light", ["Light.colour", "Material.glow"]),
        ] {
            let found = mcp.tool("query", json!({"with": [with], "fields": fields}));
            all.push(found["structuredContent"]["items"].clone());
        }
        Json::Array(all)
    };
    // One look after another leaves nothing of the first: the same as the second alone.
    assert_eq!(apply(&mut mcp, "golden_coast")["isError"], false);
    let alone = fields(&mut mcp);
    let first = apply(&mut mcp, "candle_house");
    assert_eq!(first["isError"], false, "{first}");
    assert_ne!(fields(&mut mcp), alone);
    assert_eq!(apply(&mut mcp, "golden_coast")["isError"], false);
    assert_eq!(fields(&mut mcp), alone);
    // The camera and the lamps did take the recipe: its numbers, not the scene's.
    let close = |found: &Json, wanted: &[f64]| {
        let found: Vec<f64> = match found.as_array() {
            Some(list) => list.iter().filter_map(Json::as_f64).collect(),
            None => found.as_f64().into_iter().collect(),
        };
        found.len() == wanted.len() && found.iter().zip(wanted).all(|(a, b)| (a - b).abs() < 1e-4)
    };
    let camera = &alone[3][0];
    assert!(close(&camera["FollowCamera.distance"], &[5.5]), "{camera}");
    assert!(close(&camera["FollowCamera.shoulder"], &[0.35]), "{camera}");
    let key = &alone[4][0];
    assert!(close(&key["Light.colour"], &[1.0, 0.7, 0.35]), "{key}");
    assert!(close(&key["Material.glow"], &[4.0, 2.8, 1.4]), "{key}");

    let sky = mcp.tool("query", json!({"with": ["Daylight"]}));
    let id = sky["structuredContent"]["items"][0]["id"].clone();
    let change = json!({"op": "set", "id": id, "field": "Daylight.fog", "value": 0.03});
    assert_eq!(mcp.tool("edit", json!({"commands": [change]}))["isError"], false);
    let fog = mcp.tool("query", json!({"with": ["Daylight"], "fields": ["Daylight.fog", "Daylight.hour"]}));
    let item = &fog["structuredContent"]["items"][0];
    assert!((item["Daylight.fog"].as_f64().unwrap() - 0.03).abs() < 1e-6, "{fog}");
    assert!((item["Daylight.hour"].as_f64().unwrap() - 17.3).abs() < 1e-4, "{fog}");

    let every = [
        "torch_woods",
        "grey_town",
        "neon_rain",
        "candle_house",
        "raw_concrete",
        "golden_coast",
        "ink_rain",
        "painted_dream",
        "smoke_front",
    ];
    for recipe in every {
        let done = apply(&mut mcp, recipe);
        assert_eq!(done["isError"], false, "{recipe}: {done}");
    }
    assert_eq!(mcp.tool("step", json!({"ticks": 5}))["isError"], false);
    let verified = mcp.tool("call", json!({"name": "verify"}));
    assert_eq!(verified["isError"], false, "{verified}");

    // A grade with a reach is a place's own and survives, even on the look entity; of the grades
    // that hold everywhere only the recipe's is left.
    let held = mcp.tool("query", json!({"with": ["Grade"]}));
    let held = held["structuredContent"]["items"][0]["id"].clone();
    let local = json!([
        {"op": "set", "id": held, "field": "Grade.reach", "value": 5.0},
        {"op": "set", "id": held, "field": "Grade.saturation", "value": 0.2},
        {"op": "spawn", "id": "00000000000000a1", "components": {"Grade": {"saturation": 1.9}}},
        {"op": "spawn", "id": "00000000000000a2", "components": {"Grade": {"saturation": 1.7}}}]);
    assert_eq!(mcp.tool("edit", json!({"commands": local}))["isError"], false);
    assert_eq!(apply(&mut mcp, "golden_coast")["isError"], false);
    let grades = mcp.tool("query", json!({"with": ["Grade"], "fields": ["Grade.reach", "Grade.saturation"]}));
    let grades = grades["structuredContent"]["items"].as_array().cloned().unwrap_or_default();
    let mut found: Vec<(f64, f64)> = (grades.iter())
        .map(|g| (g["Grade.reach"].as_f64().unwrap(), g["Grade.saturation"].as_f64().unwrap()))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    assert_eq!(found.len(), 2, "{found:?}");
    assert!((found[0].1 - 1.25).abs() < 1e-4 && found[0].0 == 0.0, "{found:?}");
    assert!(found[1].0 == 5.0 && (found[1].1 - 0.2).abs() < 1e-4, "{found:?}");

    let wrong = apply(&mut mcp, "disco");
    assert_eq!(wrong["structuredContent"]["errors"][0]["code"], "api.bad_argument", "{wrong}");
}

/// Each look on the shared scene, against the picture that was accepted for it in `tests/images/`.
/// `cargo xtask pictures --accept` writes them anew.
#[cfg(windows)]
#[test]
fn the_looks_are_as_accepted() {
    use valkyrie_render::{Image, Tolerance, compare};
    let dir = folder("look_pictures");
    let images = repository().join("tests/images");
    let scene = images.join("looks.valk");
    let accept = std::env::var("VALKYRIE_ACCEPT_PICTURES").is_ok_and(|v| v == "1");
    let every = [
        "torch_woods",
        "grey_town",
        "neon_rain",
        "candle_house",
        "raw_concrete",
        "golden_coast",
        "ink_rain",
        "painted_dream",
        "smoke_front",
    ];
    let mut wrong = Vec::new();
    for recipe in every {
        let turns = json!([
            {"tool": "edit", "args": {"commands": [{"op": "call", "name": "look", "args": {"recipe": recipe}}]}},
            {"tool": "step", "args": {"ticks": 30}},
            {"tool": "render_capture", "args": {"width": 640, "height": 360, "labels": 0,
                                                "path": format!("{recipe}.png")}}]);
        let script = dir.join(format!("{recipe}.json"));
        std::fs::write(&script, json!({"title": recipe, "turns": turns}).to_string()).unwrap();
        let run = valk(&dir, &["script", script.to_str().unwrap(), "--scene", scene.to_str().unwrap()]);
        assert!(run.status.success(), "{recipe}: {}{}", text(&run), String::from_utf8_lossy(&run.stderr));
        let read = |path: PathBuf| {
            let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
            Image::from_png(&bytes).unwrap()
        };
        let found = read(dir.join(format!("{recipe}.png")));
        let accepted = images.join(format!("look-{recipe}.png"));
        if accept {
            std::fs::write(&accepted, found.to_png()).unwrap();
        }
        let result = compare(&read(accepted), &found, Tolerance::default()).unwrap();
        if !result.same {
            std::fs::write(dir.join(format!("{recipe}-difference.png")), result.difference.to_png()).unwrap();
            wrong.push(format!("{recipe}: {} of the pixels differ, by up to {}", result.share, result.largest));
        }
    }
    assert!(
        wrong.is_empty(),
        "{wrong:#?}\nthe new pictures and differences are in {}; if meant, `cargo xtask pictures --accept`",
        dir.display()
    );
}

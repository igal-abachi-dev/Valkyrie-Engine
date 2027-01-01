//! `cargo xtask tasks`: give each task to a fresh agent that has never seen the engine,
//! in a folder without its source, and check the result.

mod set;

use crate::util::{self, Failure, Result};
use serde_json::{Value as Json, json};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The most one agent may spend on one task.
const BUDGET_USD: &str = "1.50";
const GAME_BUDGET_USD: &str = "4.00";
const MODEL: &str = "claude-sonnet-5-6";

fn io(what: &Path) -> impl FnOnce(std::io::Error) -> Failure + '_ {
    move |e| Failure::new(format!("{}: {e}", what.display()), "check the folder")
}

fn copy_folder(from: &Path, to: &Path) -> Result {
    std::fs::create_dir_all(to).map_err(io(to))?;
    for entry in std::fs::read_dir(from).map_err(io(from))? {
        let path = entry.map_err(io(from))?.path();
        let target = to.join(path.file_name().expect("a listed file has a name"));
        if path.is_dir() {
            copy_folder(&path, &target)?;
        } else {
            std::fs::copy(&path, &target).map_err(io(&path))?;
        }
    }
    Ok(())
}

fn hashes(folder: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut out = BTreeMap::new();
    let mut folders = vec![folder.to_path_buf()];
    while let Some(next) = folders.pop() {
        for entry in std::fs::read_dir(&next).map_err(io(&next))? {
            let path = entry.map_err(io(&next))?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let bytes = std::fs::read(&path).map_err(io(&path))?;
                out.insert(path, Sha256::digest(bytes).to_vec());
            }
        }
    }
    Ok(out)
}

/// The `valk` the checks use: the built one, never the copy an agent could have replaced.
fn build() -> Result<PathBuf> {
    let root = util::root();
    let status = Command::new(env!("CARGO"))
        .args(["build", "--release", "-p", "valk"])
        .current_dir(&root)
        .status()
        .map_err(io(&root))?;
    if !status.success() {
        return Err(Failure::new("valk did not build", "see the messages above"));
    }
    Ok(root.join("target/release/valk.exe"))
}

/// A clean folder for one task: the program, the docs and the task's files.
fn prepare(valk: &Path, task: &set::Task, base: &Path) -> Result<PathBuf> {
    let workspace = base.join(task.name);
    if workspace.exists() {
        std::fs::remove_dir_all(&workspace).map_err(io(&workspace))?;
    }
    std::fs::create_dir_all(&workspace).map_err(io(&workspace))?;
    std::fs::copy(valk, workspace.join("valk.exe")).map_err(io(valk))?;
    copy_folder(&util::root().join("docs/guides"), &workspace.join("docs/guides"))?;
    copy_folder(&util::root().join("docs/reference"), &workspace.join("docs/reference"))?;
    (task.setup)(&set::Valk::new(valk, &workspace))
        .map_err(|e| Failure::new(format!("{}: {e}", task.name), "fix the setup"))?;
    Ok(workspace)
}

fn self_test(valk: &Path, base: &Path) -> Result {
    let mut bad = Vec::new();
    for task in set::TASKS {
        let workspace = prepare(valk, task, base)?;
        let tool = set::Valk::new(valk, &workspace);
        let untouched = (task.check)(&tool).is_ok();
        let solved = (task.solve)(&tool).and_then(|()| (task.check)(&tool));
        match (untouched, solved) {
            (false, Ok(())) => println!("ok    {}", task.name),
            (true, _) => bad.push(format!("{}: passes untouched", task.name)),
            (_, Err(e)) => bad.push(format!("{}: the solution fails: {e}", task.name)),
        }
    }
    if bad.is_empty() { Ok(()) } else { Err(Failure::new(bad.join("\n"), "fix the task or its check")) }
}

/// For the task that is to be solved by looking: why it was not, going by the agent's calls. Before
/// its first change to the World it may neither query nor read the scene, and it must take a picture.
fn not_by_looking(stream: &str) -> Option<&'static str> {
    let mut pictured = false;
    for event in stream.lines().filter_map(|l| serde_json::from_str::<Json>(l).ok()) {
        for part in event["message"]["content"].as_array().into_iter().flatten() {
            if part["type"] != "tool_use" {
                continue;
            }
            let name = part["name"].as_str().unwrap_or_default().trim_start_matches("mcp__valkyrie__");
            // A tool outside the core set is reached through `call`.
            let name = if name == "call" { part["input"]["name"].as_str().unwrap_or(name) } else { name };
            let input = part["input"].to_string();
            pictured |= name == "render_capture" || input.contains("render_capture");
            if name == "edit" || input.contains("valk.exe patch") {
                return (!pictured).then_some("changed the World without having taken a picture");
            }
            let reads = matches!(name, "Read" | "Grep" | "Glob" | "Bash") && input.contains("town.valk");
            if reads || name == "query" || input.contains("valk.exe query") {
                return Some("looked the objects up instead of finding them in a picture");
            }
        }
    }
    (!pictured).then_some("never took a picture")
}

/// Runs one agent and reads what it did from its event stream.
fn agent(task: &set::Task, workspace: &Path, base: &Path, model: &str) -> Result<Json> {
    let root = util::root();
    let read = |name: &str| std::fs::read_to_string(root.join("tests/tasks").join(name)).map_err(io(&root));
    let prompt = read("_intro.md")? + &read(&format!("{}.md", task.name))?;
    let mut server = vec!["mcp".to_string(), "--folder".into(), ".".into()];
    if workspace.join("town.valk").exists() {
        server.extend(["--scene".into(), "town.valk".into()]);
    }
    // A task that is a game: the tools are the game's.
    let game = workspace.join("course").is_dir();
    if game {
        server.extend(["--game".into(), "course".into()]);
    }
    // Writing a whole game takes more than one change to a scene, and pictures cost more to read
    // than numbers.
    let budget = if game || task.name == "13-find" { GAME_BUDGET_USD } else { BUDGET_USD };
    let config = base.join(format!("{}.mcp.json", task.name));
    let program = workspace.join("valk.exe").to_string_lossy().replace('\\', "/");
    let servers = json!({"mcpServers": {"valkyrie": {"command": program, "args": server}}});
    std::fs::write(&config, servers.to_string()).map_err(io(&config))?;

    let before = hashes(workspace)?;
    let mut child = Command::new("claude")
        .args(["-p", "--model", model, "--strict-mcp-config", "--mcp-config"])
        .arg(&config)
        .args(["--setting-sources", "project", "--permission-mode", "acceptEdits"])
        .args(["--tools", "Read,Write,Edit,Glob,Grep,Bash"])
        // Files outside the folder stay out of reach: nothing here allows reading them.
        .args(["--allowedTools", "mcp__valkyrie", "Bash(./valk.exe:*)", "Bash(valk:*)", "Bash(ls:*)"])
        .args(["--output-format", "stream-json", "--verbose", "--no-session-persistence"])
        .args(["--max-budget-usd", budget])
        .env_remove("CLAUDECODE")
        .current_dir(workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| Failure::new(format!("claude did not start: {e}"), "install Claude Code and log in"))?;
    child.stdin.take().expect("piped").write_all(prompt.as_bytes()).map_err(io(workspace))?;
    let output = child.wait_with_output().map_err(io(workspace))?;
    let stream = String::from_utf8_lossy(&output.stdout);
    let log = base.join(format!("{}.stream.jsonl", task.name));
    std::fs::write(&log, stream.as_bytes()).map_err(io(&log))?;

    let (mut calls, mut failed, mut outside, mut end) = (0, 0, Vec::new(), Json::Null);
    let inside = workspace.to_string_lossy().replace('\\', "/").to_lowercase();
    for event in stream.lines().filter_map(|l| serde_json::from_str::<Json>(l).ok()) {
        if event["type"] == "result" {
            end = event.clone();
        }
        for part in event["message"]["content"].as_array().into_iter().flatten() {
            if part["type"] == "tool_use" {
                calls += 1;
                let path = part["input"]["file_path"].as_str().or_else(|| part["input"]["path"].as_str());
                if let Some(path) = path {
                    let path = path.replace('\\', "/").to_lowercase();
                    if Path::new(&path).is_absolute() && !path.starts_with(&inside) {
                        outside.push(path);
                    }
                }
            }
            if part["type"] == "tool_result" && part["is_error"] == json!(true) {
                failed += 1;
            }
        }
    }
    let after = hashes(workspace)?;
    // The files of a game task's game are there to be changed; everything else is not.
    let own = game.then(|| workspace.join("course"));
    let changed: Vec<String> = before
        .iter()
        .filter(|(path, _)| !own.as_ref().is_some_and(|own| path.starts_with(own)))
        .filter(|(path, hash)| after.get(*path) != Some(*hash))
        .map(|(path, _)| path.display().to_string())
        .collect();
    let tokens: u64 = ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"]
        .iter()
        .filter_map(|k| end["usage"][*k].as_u64())
        .sum();
    Ok(json!({
        "task": task.name,
        "model": model,
        "turns": end["num_turns"],
        "tool_calls": calls,
        "failed_calls": failed,
        "seconds": end["duration_ms"].as_u64().unwrap_or(0) / 1000,
        "tokens": tokens,
        "output_tokens": end["usage"]["output_tokens"],
        "usd": end["total_cost_usd"],
        "ended": end["subtype"],
        "said": end["result"],
        "changed_protected": changed,
        "read_outside": outside,
        "not_by_looking": (task.name == "13-find").then(|| not_by_looking(&stream)).flatten(),
    }))
}

pub fn tasks(args: &[&str]) -> Result {
    let model = args.iter().position(|a| *a == "--model").and_then(|i| args.get(i + 1)).copied().unwrap_or(MODEL);
    let wanted: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with("--") && *a != model).collect();
    let all = args.contains(&"--all");
    let test = args.contains(&"--self-test");
    if !all && !test && wanted.is_empty() {
        for task in set::TASKS {
            println!("{}", task.name);
        }
        println!("name a task, or --all; --self-test checks the checks without agents");
        return Ok(());
    }
    let valk = build()?;
    // Outside the repository, and outside any folder whose instructions an agent would read.
    let base = std::env::temp_dir().join("valkyrie-tasks");
    std::fs::create_dir_all(&base).map_err(io(&base))?;
    if test {
        return self_test(&valk, &base);
    }
    let results_folder = util::cache_dir()?.join("tasks");
    std::fs::create_dir_all(&results_folder).map_err(io(&results_folder))?;
    let mut passed = 0;
    let mut run = 0;
    for task in set::TASKS.iter().filter(|t| all || wanted.iter().any(|w| t.name.starts_with(w))) {
        let workspace = prepare(&valk, task, &base)?;
        println!("{} ...", task.name);
        let mut result = agent(task, &workspace, &base, model)?;
        let verdict = (task.check)(&set::Valk::new(&valk, &workspace));
        let clean = result["changed_protected"].as_array().is_some_and(Vec::is_empty);
        let unseen = result["not_by_looking"].as_str().map(str::to_string);
        let success = verdict.is_ok() && clean && unseen.is_none();
        result["success"] = json!(success);
        let cheated = (!clean).then(|| "changed a protected file".to_string()).or(unseen);
        result["why_not"] = json!(verdict.err().or(cheated));
        println!(
            "{}  {}: {} turns, {} calls ({} failed), {} s, {} tokens, ${:.2}{}",
            if success { "PASS" } else { "FAIL" },
            task.name,
            result["turns"],
            result["tool_calls"],
            result["failed_calls"],
            result["seconds"],
            result["tokens"],
            result["usd"].as_f64().unwrap_or(0.0),
            result["why_not"].as_str().map_or_else(String::new, |w| format!("\n      {w}")),
        );
        let file = results_folder.join(format!("{}.json", task.name));
        std::fs::write(&file, result.to_string()).map_err(io(&file))?;
        passed += usize::from(success);
        run += 1;
    }
    println!("{passed} of {run} passed; details in {}", results_folder.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finding_by_looking_means_a_picture_and_no_query_before_the_change() {
        let used = |name: &str, input: Json| {
            json!({"message": {"content": [{"type": "tool_use", "name": name, "input": input}]}}).to_string()
        };
        let picture = used("mcp__valkyrie__render_capture", json!({}));
        let change = used("mcp__valkyrie__edit", json!({}));
        let diff = used("Bash", json!({"command": "diff town.valk answer.valk"}));
        let of = |calls: &[&String]| not_by_looking(&calls.iter().map(|c| c.as_str()).collect::<Vec<_>>().join("\n"));
        // Comparing the files once the change is made is no looking up.
        assert_eq!(of(&[&picture, &change, &diff]), None);
        assert!(of(&[&change]).is_some());
        assert!(of(&[&picture, &used("mcp__valkyrie__query", json!({})), &change]).is_some());
        assert!(of(&[&picture, &used("Read", json!({"file_path": "C:/x/town.valk"})), &change]).is_some());
        assert!(of(&[&used("mcp__valkyrie__call", json!({"name": "query"})), &picture]).is_some());
    }
}

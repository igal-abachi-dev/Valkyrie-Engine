//! `valk`: run, inspect, change and check a world from a terminal or over MCP.
//!
//! Exit codes, for scripts: 0 done; 1 a check failed (a rule broke, a replay differs, a merge
//! has conflicts); 2 the command could not be carried out.

mod args;
mod backend;
mod docs;
mod errors;
mod game;
mod looks;
mod mcp;
mod project;

use crate::args::Args;
use crate::backend::{Backend, Failed, Local, Remote, Start};
use serde_json::{Map, Value as Json, json};
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use valkyrie_control::Rights;
use valkyrie_engine::Play;

const HELP: &str = "\
valk <command> [--scene FILE | --connect NAME] [--json]

  summary                       what is in the world
  run --seconds N | --ticks N   run, then summarise
  step [--ticks N]              run ticks
  query [--with A,B] [--without C] [--fields X.y,Z.w] [--where JSON] [--ids ...]
  get ID                        everything one entity holds
  patch --commands JSON|@FILE [--label TEXT] [--dry-run] [--write]
  undo | redo                   in a served session
  record OUT.json --ticks N [--commands JSON|@FILE]
  replay FILE.json              exit 1 when it differs
  fork --branches JSON|@FILE --ticks N [--at TICK]
  check --rules JSON|@FILE --ticks N      exit 1 when a rule breaks
  tool NAME [JSON]              any tool; `valk tool tools` lists them
  script FILE                   play a list of tool calls and check the answers
  merge BASE OURS THEIRS        git merge driver for .valk; --install prints the settings
  api dump | api docs FOLDER    every component, tool, action and error code
  serve --name NAME [--allow read,write,execute]     a session over a local pipe
  mcp                           Model Context Protocol on stdin and stdout
  new DIR                       a new game: code, scene, data files, test and notes
  dev --game DIR [--name NAME]  serve a game and reload it when its files change
  play [--size WxH] [--full-screen] [--no-vsync] [--render-scale N] [--journal OUT.json] [--ticks N]
                                play in a window; F1 flies, F11 full screen, Alt+F4 closes

  --game DIR (a game folder in place of the built-in playground), --seed N, --threads N,
  --folder DIR (where tools may read and write files; the game folder unless given)
";

/// Why a command ended.
enum End {
    Done,
    CheckFailed,
}

enum Problem {
    Usage(String),
    Tool(Failed),
}

impl From<String> for Problem {
    fn from(message: String) -> Self {
        Problem::Usage(message)
    }
}

impl From<Failed> for Problem {
    fn from(errors: Failed) -> Self {
        Problem::Tool(errors)
    }
}

fn start(args: &Args) -> Result<Start, String> {
    let rights = match args.get("allow") {
        None => Rights::ALL,
        Some(list) => {
            let mut rights = Rights { read: false, write: false, execute: false };
            for word in list.split(',') {
                match word {
                    "read" => rights.read = true,
                    "write" => rights.write = true,
                    "execute" => rights.execute = true,
                    other => return Err(format!("--allow takes read, write, execute; not {other}")),
                }
            }
            rights
        }
    };
    let game = args.get("game").map(PathBuf::from);
    let folder = args.get("folder").map(PathBuf::from).or_else(|| game.clone()).unwrap_or_else(|| ".".into());
    Ok(Start {
        game,
        scene: args.get("scene").map(PathBuf::from),
        seed: args.number("seed")?.unwrap_or(1),
        threads: args.number("threads")?.unwrap_or(0),
        folder,
        rights,
    })
}

fn backend(args: &Args, start: &Start) -> Result<Box<dyn Backend>, Problem> {
    Ok(match args.get("connect") {
        Some(name) => Box::new(Remote::connect(name, start.rights)?),
        None => Box::new(Local::new(start, "local")?),
    })
}

/// JSON given directly or in a file, as `@FILE`.
fn json_of(text: &str) -> Result<Json, String> {
    let text = match text.strip_prefix('@') {
        Some(file) => std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?,
        None => text.to_string(),
    };
    serde_json::from_str(&text).map_err(|e| format!("not JSON: {e}"))
}

/// Text for people.
fn pretty(value: &Json, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    let small = |v: &Json| !v.is_object() && !v.is_array() || v.to_string().len() <= 60;
    let line = |v: &Json| v.as_str().map_or_else(|| v.to_string(), String::from);
    match value {
        Json::Object(map) => {
            for (key, value) in map {
                if small(value) {
                    out.push_str(&format!("{pad}{key}: {}\n", line(value)));
                } else {
                    out.push_str(&format!("{pad}{key}:\n"));
                    pretty(value, indent + 2, out);
                }
            }
        }
        Json::Array(items) => {
            for item in items {
                match item {
                    Json::Object(map) if item.to_string().len() <= 160 => {
                        let parts: Vec<String> = map.iter().map(|(k, v)| format!("{k}={}", line(v))).collect();
                        out.push_str(&format!("{pad}- {}\n", parts.join("  ")));
                    }
                    Json::Object(_) | Json::Array(_) => {
                        out.push_str(&format!("{pad}-\n"));
                        pretty(item, indent + 2, out);
                    }
                    _ => out.push_str(&format!("{pad}- {}\n", line(item))),
                }
            }
        }
        other => out.push_str(&format!("{pad}{}\n", line(other))),
    }
}

/// Writes to stdout. A pipe that was closed, as by `| head`, is not an error.
fn say(text: &str) {
    let _ = std::io::stdout().write_all(text.as_bytes());
}

/// The bytes of a picture are no use in a terminal: they are left out, with a word on stderr.
fn without_picture(value: &mut Json) {
    if let Some(png) = value.as_object_mut().and_then(|v| v.remove("png")) {
        let bytes = png.as_str().map_or(0, |p| p.len() / 4 * 3);
        eprintln!("the picture of about {bytes} bytes is not printed; give `path` to save it");
    }
}

fn show(args: &Args, value: &Json) {
    let mut value = value.clone();
    without_picture(&mut value);
    let value = &value;
    if args.flag("json") {
        say(&format!("{value}\n"));
    } else {
        let mut out = String::new();
        pretty(value, 0, &mut out);
        say(&out);
    }
}

/// Progress for people, on stderr.
fn progress(done: u64, total: u64) -> bool {
    if total >= 1000 && done.is_multiple_of(total / 10) {
        eprintln!("tick {done} of {total}");
    }
    true
}

/// The arguments of `query` from its options.
fn selection(args: &Args) -> Result<Map<String, Json>, String> {
    let mut out = Map::new();
    for name in ["with", "without", "fields", "ids"] {
        if let Some(list) = args.get(name) {
            out.insert(name.into(), json!(list.split(',').collect::<Vec<_>>()));
        }
    }
    if let Some(conditions) = args.get("where") {
        let conditions = json_of(conditions)?;
        let list = if conditions.is_array() { conditions } else { json!([conditions]) };
        out.insert("where".into(), list);
    }
    if let Some(limit) = args.number::<u64>("limit")? {
        out.insert("limit".into(), json!(limit));
    }
    if let Some(cursor) = args.get("cursor") {
        out.insert("cursor".into(), json!(cursor));
    }
    Ok(out)
}

/// The `commands` of `patch` and `record`: a list, or an object that has one.
fn commands(args: &Args) -> Result<Option<Json>, String> {
    let Some(text) = args.get("commands") else { return Ok(None) };
    let mut json = json_of(text)?;
    if json.is_object() && json.get("commands").is_some() {
        json = json["commands"].take();
    }
    if !json.is_array() {
        json = json!([json]);
    }
    Ok(Some(json))
}

/// The World as scene text, however many parts it comes in. A World that changes between two
/// parts is read again from the start.
fn whole_scene(backend: &mut dyn Backend) -> Result<String, Problem> {
    let mut tries = 0;
    let (mut text, mut cursor) = (String::new(), None::<String>);
    loop {
        let arguments = cursor.take().map_or_else(|| json!({}), |c| json!({ "cursor": c }));
        match backend.call("scene_save", &arguments, &mut progress) {
            Ok(part) => {
                text.push_str(part["scene"].as_str().unwrap_or_default());
                cursor = part["next"].as_str().map(String::from);
                if cursor.is_none() {
                    return Ok(text);
                }
            }
            Err(errors) if tries < 5 && errors.iter().any(|e| e["code"] == "api.stale") => {
                tries += 1;
                text.clear();
            }
            // Never write a scene that is only part of one.
            Err(errors) => return Err(Problem::Tool(errors)),
        }
    }
}

/// `--folder` and a file name for a tool that writes or reads `path`.
fn file_in(args: &Args, path: &str) -> Result<(Start, String), String> {
    let mut begin = start(args)?;
    let path = PathBuf::from(path);
    let name = path.file_name().ok_or("give a file name")?.to_string_lossy().into_owned();
    begin.folder = path.parent().filter(|p| !p.as_os_str().is_empty()).map_or_else(|| ".".into(), PathBuf::from);
    Ok((begin, name))
}

fn one_tool(args: &Args, tool: &str, arguments: Json) -> Result<Json, Problem> {
    let begin = start(args)?;
    Ok(backend(args, &begin)?.call(tool, &arguments, &mut progress)?)
}

fn answer(args: &Args, tool: &str, arguments: Json) -> Result<End, Problem> {
    let value = one_tool(args, tool, arguments)?;
    show(args, &value);
    Ok(if value.get("failures").is_some_and(|f| f.as_array().is_some_and(|f| !f.is_empty())) && tool != "rules" {
        End::CheckFailed
    } else {
        End::Done
    })
}

/// Follows `$2.spawned.0` into the answers of earlier turns.
fn substitute(value: &mut Json, answers: &[Json]) -> Result<(), String> {
    match value {
        Json::String(text) if text.starts_with('$') => {
            let mut parts = text[1..].split('.');
            let turn: usize = parts.next().and_then(|p| p.parse().ok()).ok_or("`$` needs a turn number")?;
            let mut found = answers.get(turn.wrapping_sub(1)).ok_or_else(|| format!("{text}: no such turn yet"))?;
            for part in parts {
                let next = match part.parse::<usize>() {
                    Ok(index) => found.get(index),
                    Err(_) => found.get(part),
                };
                found = next.ok_or_else(|| format!("{text}: the answer has no `{part}`"))?;
            }
            *value = found.clone();
        }
        Json::Array(items) => items.iter_mut().try_for_each(|v| substitute(v, answers))?,
        Json::Object(map) => map.values_mut().try_for_each(|v| substitute(v, answers))?,
        _ => {}
    }
    Ok(())
}

/// Whether `found` has everything `wanted` asks for.
fn includes(found: &Json, wanted: &Json) -> bool {
    match (found, wanted) {
        (Json::Object(found), Json::Object(wanted)) => {
            wanted.iter().all(|(k, v)| found.get(k).is_some_and(|f| includes(f, v)))
        }
        (Json::Array(found), Json::Array(wanted)) => {
            found.len() == wanted.len() && found.iter().zip(wanted).all(|(f, w)| includes(f, w))
        }
        (Json::Number(found), Json::Number(wanted)) => found.as_f64() == wanted.as_f64(),
        (found, wanted) => found == wanted,
    }
}

/// Plays `{"title", "turns": [{"say", "tool", "args", "expect"}]}`.
fn script(args: &Args) -> Result<End, Problem> {
    let file = json_of(&format!("@{}", args.word(1, "a script file")?))?;
    let begin = start(args)?;
    let mut backend = backend(args, &begin)?;
    let mut answers = Vec::new();
    let mut end = End::Done;
    for (i, turn) in file["turns"].as_array().ok_or("a script has `turns`".to_string())?.iter().enumerate() {
        let mut arguments = turn.get("args").cloned().unwrap_or_else(|| json!({}));
        substitute(&mut arguments, &answers)?;
        let tool = turn["tool"].as_str().ok_or("a turn has a `tool`".to_string())?;
        let mut value = match backend.call(tool, &arguments, &mut |_, _| true) {
            Ok(value) => value,
            Err(errors) => json!({ "errors": errors }),
        };
        without_picture(&mut value);
        if let Some(said) = turn["say"].as_str() {
            say(&format!("# {said}\n"));
        }
        say(&format!("> {tool} {arguments}\n< {value}\n"));
        let mut wanted = turn.get("expect").cloned().unwrap_or(Json::Null);
        substitute(&mut wanted, &answers)?;
        if !wanted.is_null() && !includes(&value, &wanted) {
            eprintln!("turn {}: expected {wanted}", i + 1);
            end = End::CheckFailed;
        }
        answers.push(value);
    }
    Ok(end)
}

fn merge(args: &Args) -> Result<End, Problem> {
    if args.flag("install") {
        say("Run these yourself in the repository; valk does not change git.\n\n\
             git config merge.valk.name \"Valkyrie scene merge\"\n\
             git config merge.valk.driver \"valk merge %O %A %B\"\n\n\
             and add this line to .gitattributes:\n\n\
             *.valk merge=valk\n");
        return Ok(End::Done);
    }
    let mut documents = Vec::new();
    for (at, what) in [(1, "the base file"), (2, "our file"), (3, "their file")] {
        let path = args.word(at, what)?;
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let document = valkyrie_scene::Document::parse(path, &text)
            .map_err(|errors| Problem::Tool(errors.iter().map(valkyrie_control::error_json).collect()))?;
        documents.push(document);
    }
    let merged = valkyrie_scene::merge(&documents[0], &documents[1], &documents[2]);
    let ours = args.word(2, "our file")?;
    std::fs::write(ours, merged.document.to_text()).map_err(|e| format!("{ours}: {e}"))?;
    for conflict in &merged.conflicts {
        eprintln!("conflict: {conflict}");
    }
    Ok(if merged.conflicts.is_empty() { End::Done } else { End::CheckFailed })
}

/// Plays in a window until it is closed. With `--journal` what was pressed is kept, and
/// `valk replay` runs it again without any keyboard.
fn play(args: &Args, ticks: Option<u64>) -> Result<End, Problem> {
    if args.get("connect").is_some() {
        return Err("play runs a session of its own; leave --connect out".to_string().into());
    }
    let mut begin = start(args)?;
    // Playing changes the World and runs it, as `edit` and `step` do.
    if !(begin.rights.write && begin.rights.execute) {
        let error = valkyrie_core::Error::new("api.not_allowed", "playing needs write and execute", "allow both");
        return Err(vec![valkyrie_control::error_json(&error)].into());
    }
    let mut options = Play { ticks, ..Play::default() };
    if let Some(size) = args.get("size") {
        let both = size.split_once('x').and_then(|(w, h)| Some([w.parse().ok()?, h.parse().ok()?]));
        options.size = both.ok_or_else(|| format!("--size takes WIDTHxHEIGHT, such as 1920x1080; not {size}"))?;
    }
    options.full_screen = args.flag("full-screen");
    options.wait_for_screen = !args.flag("no-vsync");
    options.hidden = args.flag("hidden");
    if let Some(scale) = args.get("render-scale") {
        let share = scale.parse().ok().filter(|s| (0.25..=1.0).contains(s));
        options.render_scale = Some(
            share.ok_or_else(|| format!("--render-scale takes a share from 0.25 to 1, such as 0.75; not {scale}"))?,
        );
    }
    if let Some(game) = &begin.game {
        let name = game.canonicalize().ok().and_then(|g| Some(g.file_name()?.to_string_lossy().into_owned()));
        options.title = name.unwrap_or(options.title);
    }
    let mut journal = None;
    if let Some(path) = args.get("journal") {
        let (with_folder, name) = file_in(args, path)?;
        begin.folder = with_folder.folder;
        journal = Some((path, name));
    }
    let mut local = Local::new(&begin, "player")?;
    // Written now and again at the end: what cannot be kept is refused before anyone has played.
    let keep = |local: &mut Local| match &journal {
        Some((_, name)) => local.call("journal_save", &json!({ "path": name }), &mut progress).map(Some),
        None => Ok(None),
    };
    keep(&mut local)?;
    let played = valkyrie_engine::play(&mut local.session, &options);
    // A play that failed is the one most worth running again.
    let saved = keep(&mut local)?;
    let played = played.map_err(|e| {
        if let Some((path, _)) = &journal {
            eprintln!("what was played until then is in {path}");
        }
        vec![valkyrie_control::error_json(&e)]
    })?;
    let mut said = json!({"ticks": played.ticks, "frames": played.frames,
        "slowest_frame_ms": (played.slowest_frame.as_secs_f64() * 1e4).round() / 10.0,
        "dropped_ms": (played.dropped.as_secs_f64() * 1e4).round() / 10.0});
    if let Some(saved) = saved {
        said["journal"] = saved;
    }
    show(args, &said);
    Ok(End::Done)
}

fn run(args: &Args) -> Result<End, Problem> {
    let asked = args.words.first().map(String::as_str).filter(|_| !args.flag("help"));
    let Some(command) = asked else {
        say(HELP);
        return Ok(End::Done);
    };
    let ticks = args.number::<u64>("ticks")?;
    let time = || -> Result<Json, String> {
        let mut out = Map::new();
        if let Some(ticks) = ticks {
            out.insert("ticks".into(), json!(ticks));
        }
        if let Some(seconds) = args.number::<f64>("seconds")? {
            out.insert("seconds".into(), json!(seconds));
        }
        Ok(Json::Object(out))
    };
    match command {
        "help" => {
            say(HELP);
            Ok(End::Done)
        }
        "summary" => answer(args, "summary", json!({})),
        "step" => answer(args, "step", time()?),
        "run" => {
            let begin = start(args)?;
            let mut backend = backend(args, &begin)?;
            let ran = backend.call("step", &time()?, &mut progress)?;
            let mut summary = backend.call("summary", &json!({}), &mut progress)?;
            summary["ran"] = ran["ran"].clone();
            show(args, &summary);
            Ok(End::Done)
        }
        "query" => answer(args, "query", Json::Object(selection(args)?)),
        "get" => answer(args, "get", json!({"id": args.word(1, "an entity ID")?})),
        "undo" | "redo" => {
            if args.get("connect").is_none() {
                return Err(format!("{command} needs a served session: --connect NAME").into());
            }
            answer(args, command, json!({}))
        }
        "patch" => {
            let list = commands(args)?.ok_or("give --commands".to_string())?;
            let mut arguments = json!({"commands": list, "dry_run": args.flag("dry-run")});
            if let Some(label) = args.get("label") {
                arguments["label"] = json!(label);
            }
            let begin = start(args)?;
            let mut backend = backend(args, &begin)?;
            let value = backend.call("edit", &arguments, &mut progress)?;
            show(args, &value);
            // A dry run that found errors is a failed check.
            if value["errors"].as_array().is_some_and(|e| !e.is_empty()) {
                return Ok(End::CheckFailed);
            }
            if args.flag("write") && !args.flag("dry-run") {
                let scene = args.get("scene").ok_or("--write needs --scene".to_string())?;
                let text = whole_scene(&mut *backend)?;
                std::fs::write(scene, text).map_err(|e| format!("{scene}: {e}"))?;
                eprintln!("wrote {scene}");
            }
            Ok(End::Done)
        }
        "record" => {
            let (begin, name) = file_in(args, args.word(1, "a file for the journal")?)?;
            let mut backend = backend(args, &begin)?;
            if let Some(list) = commands(args)? {
                backend.call("edit", &json!({ "commands": list }), &mut progress)?;
            }
            backend.call("step", &time()?, &mut progress)?;
            let saved = backend.call("journal_save", &json!({ "path": name }), &mut progress)?;
            show(args, &saved);
            Ok(End::Done)
        }
        "replay" => {
            let (begin, name) = file_in(args, args.word(1, "a journal")?)?;
            let value = backend(args, &begin)?.call("replay", &json!({ "path": name }), &mut progress)?;
            show(args, &value);
            Ok(if value["same"] == json!(true) { End::Done } else { End::CheckFailed })
        }
        "fork" => {
            let branches = json_of(args.get("branches").ok_or("give --branches".to_string())?)?;
            let begin = start(args)?;
            let mut backend = backend(args, &begin)?;
            let mut arguments = json!({"ticks": ticks.unwrap_or(60), "branches": branches});
            if let Some(at) = args.number::<u64>("at")? {
                // A session started here has to get there first.
                if args.get("connect").is_none() {
                    backend.call("step", &json!({ "ticks": at }), &mut progress)?;
                }
                arguments["from"] = json!(at);
            }
            let value = backend.call("branch", &arguments, &mut progress)?;
            show(args, &value);
            let branches = value["branches"].as_array();
            let refused = |b: &Json| b["errors"].as_array().is_some_and(|e| !e.is_empty());
            Ok(if branches.is_some_and(|b| b.iter().any(refused)) { End::CheckFailed } else { End::Done })
        }
        "check" => {
            let rules = json_of(args.get("rules").ok_or("give --rules".to_string())?)?;
            let begin = start(args)?;
            let mut backend = backend(args, &begin)?;
            for rule in rules.as_array().ok_or("--rules is a list".to_string())? {
                backend.call("rule_add", &json!({ "rule": rule }), &mut progress)?;
            }
            let value = backend.call("step", &time()?, &mut progress)?;
            show(args, &value);
            Ok(if value.get("failures").is_some() { End::CheckFailed } else { End::Done })
        }
        "tool" => {
            let arguments = args.words.get(2).map(|t| json_of(t)).transpose()?.unwrap_or_else(|| json!({}));
            answer(args, args.word(1, "a tool name")?, arguments)
        }
        "script" => script(args),
        "merge" => merge(args),
        "api" => match args.word(1, "`dump` or `docs`")? {
            "dump" => {
                say(&format!("{}\n", docs::dump(&start(args)?)?));
                Ok(End::Done)
            }
            "docs" => {
                let folder = PathBuf::from(args.word(2, "a folder")?);
                for (name, text) in docs::reference(&start(args)?)? {
                    std::fs::create_dir_all(&folder).map_err(|e| format!("{}: {e}", folder.display()))?;
                    std::fs::write(folder.join(name), text).map_err(|e| format!("{name}: {e}"))?;
                }
                Ok(End::Done)
            }
            other => Err(format!("api has no `{other}`").into()),
        },
        "serve" | "dev" => {
            let watch = command == "dev";
            let begin = start(args)?;
            let name = match (args.get("name"), &begin.game) {
                (Some(name), _) => name.to_string(),
                (None, Some(game)) if watch => {
                    let game = game.canonicalize().map_err(|e| format!("{}: {e}", game.display()))?;
                    game.file_name().ok_or("give --name".to_string())?.to_string_lossy().into_owned()
                }
                _ => return Err(if watch { "give --game" } else { "give --name" }.to_string().into()),
            };
            if watch && begin.game.is_none() {
                return Err("dev needs --game".to_string().into());
            }
            let doing = if watch { ", reloading on changes" } else { "" };
            backend::serve(&begin, &name, watch, &mut || eprintln!("serving `{name}`{doing}; end with Ctrl+C"))?;
            Ok(End::Done)
        }
        "new" => {
            let folder = PathBuf::from(args.word(1, "a folder")?);
            let files = project::create(&folder).map_err(|e| vec![valkyrie_control::error_json(&e)])?;
            show(args, &json!({"created": folder.to_string_lossy(), "files": files}));
            Ok(End::Done)
        }
        "play" => play(args, ticks),
        "mcp" => {
            let begin = start(args)?;
            let mut backend = backend(args, &begin)?;
            mcp::serve(&mut *backend, mcp::reader(std::io::stdin()), std::io::stdout().lock())
                .map_err(|e| format!("stdout: {e}"))?;
            Ok(End::Done)
        }
        other => Err(format!("there is no command `{other}`; see `valk help`").into()),
    }
}

fn main() -> ExitCode {
    let args = match Args::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(message) => {
            eprintln!("error: {message}\nsee `valk help`");
            return ExitCode::from(2);
        }
    };
    match run(&args) {
        Ok(End::Done) => ExitCode::SUCCESS,
        Ok(End::CheckFailed) => ExitCode::from(1),
        Err(Problem::Usage(message)) => {
            eprintln!("error: {message}");
            ExitCode::from(2)
        }
        Err(Problem::Tool(errors)) => {
            if args.flag("json") {
                say(&format!("{}\n", json!({ "errors": errors })));
            } else {
                for e in &errors {
                    let text = |k: &str| e[k].as_str().unwrap_or_default();
                    let at = e["file"].as_str().map_or_else(String::new, |f| format!(" ({f}:{})", e["line"]));
                    eprintln!("error[{}]: {}{at}\n  fix: {}", text("code"), text("message"), text("fix"));
                }
            }
            ExitCode::from(2)
        }
    }
}

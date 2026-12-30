//! The one list of tools. The command line and MCP are two ways to call these, so nothing is
//! possible in one and not the other.

use crate::command::Command;
use crate::observe;
use crate::query::Select;
use crate::rules::{Failure, Rule};
use crate::session::{Caller, Outcome, Session, change_json};
use crate::value::id_of;
use serde_json::{Map, Value as Json, json};
use std::path::{Component as PathPart, Path, PathBuf};
use valkyrie_core::{Error, StableId};

/// The right a tool needs.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Right {
    /// Looking.
    Read,
    /// Changing.
    Write,
    /// Running.
    Execute,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Int,
    Number,
    Text,
    Bool,
    List,
    Object,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Int => "integer",
            Kind::Number => "number",
            Kind::Text => "string",
            Kind::Bool => "boolean",
            Kind::List => "array",
            Kind::Object => "object",
        }
    }

    fn fits(self, json: &Json) -> bool {
        match self {
            Kind::Int => json.is_u64(),
            Kind::Number => json.is_number(),
            Kind::Text => json.is_string(),
            Kind::Bool => json.is_boolean(),
            Kind::List => json.is_array(),
            Kind::Object => json.is_object(),
        }
    }
}

struct Arg {
    name: &'static str,
    kind: Kind,
    required: bool,
    about: &'static str,
}

const fn arg(name: &'static str, kind: Kind, about: &'static str) -> Arg {
    Arg { name, kind, required: false, about }
}

const fn need(name: &'static str, kind: Kind, about: &'static str) -> Arg {
    Arg { name, kind, required: true, about }
}

struct Def {
    name: &'static str,
    purpose: &'static str,
    right: Right,
    /// Listed from the start; the rest are found with `tools` and run with `call`.
    core: bool,
    /// The answer is a list under `items`, returned a page at a time.
    paged: bool,
    args: &'static [Arg],
}

/// Items in one page when `limit` is not given.
const PAGE: u64 = 50;
/// The most bytes of items in one answer.
const CAP: usize = 24_000;

const TRANSACTION: Arg = arg("transaction", Kind::Int, "look inside this transaction instead");
const WITH: Arg = arg("with", Kind::List, "only entities that have all of these components");
const WITHOUT: Arg = arg("without", Kind::List, "and none of these");
const WHERE: Arg =
    arg("where", Kind::List, "conditions such as {\"field\":\"Health.points\",\"compare\":\"<\",\"value\":1}");
const FIELDS: Arg = arg("fields", Kind::List, "fields to show, such as Transform.position");
const IDS: Arg = arg("ids", Kind::List, "only these entities");

#[rustfmt::skip]
const TOOLS: &[Def] = &[
    Def { name: "summary", right: Right::Read, core: true, paged: false, args: &[],
        purpose: "What is in the World: counts by kind, size, area, tick and hash. Start here." },
    Def { name: "components", right: Right::Read, core: true, paged: true,
        args: &[arg("name", Kind::Text, "one component, with types, units and ranges")],
        purpose: "The components entities can have, with their fields." },
    Def { name: "query", right: Right::Read, core: true, paged: true,
        args: &[WITH, WITHOUT, WHERE, FIELDS, IDS, TRANSACTION],
        purpose: "Entities that match, with the fields asked for." },
    Def { name: "get", right: Right::Read, core: true, paged: false,
        args: &[need("id", Kind::Text, "entity ID"), TRANSACTION],
        purpose: "Everything one entity holds." },
    Def { name: "edit", right: Right::Write, core: true, paged: false,
        args: &[
            need("commands", Kind::List, "each {\"op\": spawn|despawn|set|add|remove|reparent|call, ...}"),
            arg("label", Kind::Text, "what this is for; shown in history and undo"),
            arg("dry_run", Kind::Bool, "report what would happen and every error, change nothing"),
            arg("transaction", Kind::Int, "add to this transaction instead of applying"),
        ],
        purpose: "Change the World: all commands or none, as one undo step. Ops: spawn{components}, \
                  despawn{id}, set{id,field,value,expect?}, add{id,component,values?}, remove{id,component}, \
                  reparent{id,parent}, call{name,args}." },
    Def { name: "step", right: Right::Execute, core: true, paged: false,
        args: &[
            arg("ticks", Kind::Int, "ticks to run; 1 when neither is given"),
            arg("seconds", Kind::Number, "simulated seconds; must be a whole number of ticks"),
        ],
        purpose: "Run the simulation. Stops early when a rule breaks." },
    Def { name: "undo", right: Right::Write, core: true, paged: false, args: &[],
        purpose: "Take back the newest change." },
    Def { name: "redo", right: Right::Write, core: false, paged: false, args: &[],
        purpose: "Make the last undone change again." },
    Def { name: "begin", right: Right::Write, core: false, paged: false,
        args: &[arg("label", Kind::Text, "what the changes are for")],
        purpose: "Start a transaction: changes you can look at before others see them." },
    Def { name: "commit", right: Right::Write, core: false, paged: false,
        args: &[need("transaction", Kind::Int, "from begin")],
        purpose: "Apply a transaction. Refused when something it saw has changed." },
    Def { name: "rollback", right: Right::Write, core: false, paged: false,
        args: &[need("transaction", Kind::Int, "from begin")],
        purpose: "Throw a transaction away." },
    Def { name: "run_until", right: Right::Execute, core: false, paged: false,
        args: &[need("where", Kind::List, "stop when an entity passes all of these"), WITH,
            need("max_ticks", Kind::Int, "give up after this many")],
        purpose: "Run until something is true." },
    Def { name: "rules", right: Right::Read, core: true, paged: true, args: &[],
        purpose: "The rules checked after every tick, and their failures." },
    Def { name: "rule_add", right: Right::Write, core: true, paged: false,
        args: &[need("rule", Kind::Object,
            "{name, check: field|finite|inside_world|parents_exist|speed, allow_ticks?, with?, field, compare, value, limit, max}")],
        purpose: "State something that must always hold; step stops when it breaks." },
    Def { name: "rule_remove", right: Right::Write, core: false, paged: false,
        args: &[need("name", Kind::Text, "the rule")], purpose: "Stop checking a rule." },
    Def { name: "history", right: Right::Read, core: false, paged: true,
        args: &[arg("id", Kind::Text, "only this entity")],
        purpose: "Changes made from outside, newest first, with who and when." },
    Def { name: "writer", right: Right::Read, core: false, paged: false,
        args: &[need("id", Kind::Text, "entity ID"), need("component", Kind::Text, "component name")],
        purpose: "Which system or caller last wrote a component." },
    Def { name: "logs", right: Right::Read, core: true, paged: true,
        args: &[arg("since", Kind::Int, "lines after this number"), arg("level", Kind::Text, "info, warn or error"),
            arg("system", Kind::Text, "one system"), arg("entity", Kind::Text, "one entity"),
            arg("from_tick", Kind::Int, "from this tick on")],
        purpose: "What systems wrote, errors included." },
    Def { name: "performance", right: Right::Read, core: false, paged: false, args: &[],
        purpose: "Milliseconds per system and bytes per component." },
    Def { name: "watch", right: Right::Read, core: false, paged: true,
        args: &[need("name", Kind::Text, "your name for this watch"), WITH, WITHOUT, WHERE, FIELDS, IDS],
        purpose: "What changed in a query's answer since you last asked." },
    Def { name: "verify", right: Right::Execute, core: false, paged: false,
        args: &[arg("from", Kind::Int, "start at the checkpoint before this tick")],
        purpose: "Replay this session and compare the state hash of every tick." },
    Def { name: "journal_save", right: Right::Write, core: false, paged: false,
        args: &[need("path", Kind::Text, "file inside the session folder")],
        purpose: "Write the session's journal to a file." },
    Def { name: "replay", right: Right::Execute, core: false, paged: false,
        args: &[need("path", Kind::Text, "a journal inside the session folder")],
        purpose: "Replay a journal file and name the first tick and part that differ." },
    Def { name: "branch", right: Right::Execute, core: false, paged: false,
        args: &[arg("from", Kind::Int, "tick to fork at; now when not given"), need("ticks", Kind::Int, "ticks each runs"),
            need("branches", Kind::List, "one list of commands per branch")],
        purpose: "Try several changes from the same moment without touching the session." },
    Def { name: "scene_save", right: Right::Write, core: false, paged: false,
        args: &[arg("path", Kind::Text, "file inside the session folder; the text is returned when not given")],
        purpose: "The World as a .valk scene." },
    Def { name: "tools", right: Right::Read, core: true, paged: true,
        args: &[arg("search", Kind::Text, "words to look for"), arg("name", Kind::Text, "one tool, with its arguments")],
        purpose: "Find more tools than the ones listed; run them with call." },
    Def { name: "call", right: Right::Read, core: true, paged: false,
        args: &[need("name", Kind::Text, "tool"), arg("args", Kind::Object, "its arguments")],
        purpose: "Run any tool by name." },
];

/// What a tool is, for listing.
#[derive(Clone, Debug)]
pub struct ToolInfo {
    /// Its name.
    pub name: &'static str,
    /// What it does.
    pub purpose: &'static str,
    /// The right it needs.
    pub right: Right,
    /// Listed from the start.
    pub core: bool,
    /// The JSON schema of its arguments.
    pub input: Json,
}

fn info(def: &Def) -> ToolInfo {
    let mut properties = Map::new();
    for a in def.args {
        properties.insert(a.name.into(), json!({"type": a.kind.name(), "description": a.about}));
    }
    if def.paged {
        properties.insert("limit".into(), json!({"type": "integer", "description": "items per page, 1 to 1000"}));
        properties.insert("cursor".into(), json!({"type": "string", "description": "`next` of the page before"}));
    }
    let required: Vec<&str> = def.args.iter().filter(|a| a.required).map(|a| a.name).collect();
    let input =
        json!({"type": "object", "properties": properties, "required": required, "additionalProperties": false});
    ToolInfo { name: def.name, purpose: def.purpose, right: def.right, core: def.core, input }
}

/// Every tool.
///
/// ```
/// assert!(valkyrie_control::tools().iter().any(|t| t.name == "query" && t.core));
/// ```
pub fn tools() -> Vec<ToolInfo> {
    TOOLS.iter().map(info).collect()
}

/// An error as data.
///
/// ```
/// use valkyrie_core::Error;
///
/// let json = valkyrie_control::error_json(&Error::new("a.b", "broke", "mend it"));
/// assert_eq!(json["code"], "a.b");
/// ```
pub fn error_json(error: &Error) -> Json {
    let mut out = json!({"code": error.code(), "message": error.message(), "fix": error.fix()});
    if let Some(entity) = error.entity() {
        out["entity"] = json!(entity.to_string());
    }
    // For a request that was refused, a line of engine source helps nobody.
    let engine_source = error.code().starts_with("api.") && error.file().ends_with(".rs");
    if !error.file().is_empty() && !engine_source {
        out["file"] = json!(error.file());
        out["line"] = json!(error.line());
    }
    out
}

/// What a call can be told while it runs, and asked.
pub struct Around<'a> {
    /// The only folder tools may read or write files in.
    pub folder: &'a Path,
    /// Told (done, total) while running; false stops the run.
    pub progress: &'a mut dyn FnMut(u64, u64) -> bool,
}

fn bad(message: impl Into<String>, fix: impl Into<String>) -> Error {
    Error::new("api.bad_argument", message, fix)
}

fn check_args(def: &Def, args: &Json) -> Result<(), Error> {
    let tool = def.name;
    let map = args.as_object().ok_or_else(|| bad("arguments must be an object", "give {}"))?;
    for (key, value) in map {
        if def.paged && key == "limit" && value.is_u64() {
            continue;
        }
        if def.paged && key == "cursor" && value.is_string() {
            continue;
        }
        let Some(a) = def.args.iter().find(|a| a.name == key.as_str()) else {
            let names: Vec<&str> = def.args.iter().map(|a| a.name).collect();
            let fix =
                if names.is_empty() { format!("`{tool}` takes none") } else { format!("use {}", names.join(", ")) };
            return Err(bad(format!("`{tool}` has no argument `{key}`"), fix));
        };
        if !a.kind.fits(value) {
            let message = format!("`{key}` of `{tool}` must be of type {}", a.kind.name());
            return Err(bad(message, a.about));
        }
    }
    if let Some(a) = def.args.iter().find(|a| a.required && !map.contains_key(a.name)) {
        return Err(bad(format!("`{tool}` needs `{}`", a.name), a.about));
    }
    Ok(())
}

/// A file inside the session folder, and nowhere else.
fn within(folder: &Path, path: &str) -> Result<PathBuf, Error> {
    let relative = Path::new(path);
    let plain = !path.is_empty() && relative.components().all(|c| matches!(c, PathPart::Normal(_) | PathPart::CurDir));
    let kind = relative.extension().and_then(|e| e.to_str());
    if !plain || !matches!(kind, Some("json" | "valk")) {
        let fix = "give a relative path without `..` that ends in .json or .valk";
        return Err(Error::new("api.bad_path", format!("`{path}` is not allowed"), fix));
    }
    Ok(folder.join(relative))
}

fn file_error(path: &str, error: std::io::Error) -> Error {
    Error::new("api.file", format!("{path}: {error}"), "check that the folder exists and the file can be used")
}

fn outcome(outcome: &Outcome) -> Json {
    outcome.to_json(50)
}

fn failures(list: &[Failure]) -> Vec<Json> {
    list.iter().map(Failure::to_json).collect()
}

/// Calls a tool for `caller`. A failure is every error, each with its code and fix.
///
/// ```
/// use valkyrie_control::{Around, Caller, Session, call};
/// use valkyrie_engine::{Empty, Settings};
/// use std::sync::Arc;
///
/// let mut session = Session::new(Settings::default(), Arc::new(Empty), Vec::new()).unwrap();
/// let mut around = Around { folder: ".".as_ref(), progress: &mut |_, _| true };
/// let answer = call(&mut session, &Caller::local("me"), "summary", &serde_json::json!({}), &mut around);
/// assert_eq!(answer.unwrap()["entities"], 0);
/// ```
pub fn call(
    session: &mut Session,
    caller: &Caller,
    name: &str,
    args: &Json,
    around: &mut Around<'_>,
) -> Result<Json, Vec<Error>> {
    let def = TOOLS.iter().find(|d| d.name == name).ok_or_else(|| {
        let close = valkyrie_ecs::nearest(name, TOOLS.iter().map(|d| d.name));
        let fix = close.map_or_else(|| "list them with tools".into(), |c| format!("did you mean `{c}`?"));
        vec![Error::new("api.no_such_tool", format!("there is no tool `{name}`"), fix)]
    })?;
    let allowed = match def.right {
        Right::Read => caller.rights.read,
        Right::Write => caller.rights.write,
        Right::Execute => caller.rights.execute,
    };
    if !allowed {
        let message = format!("`{}` may not use `{name}`", caller.name);
        return Err(vec![Error::new("api.not_allowed", message, "connect with that right")]);
    }
    check_args(def, args).map_err(|e| vec![e])?;
    let answer = run(session, caller, name, args, around)?;
    Ok(if def.paged { page(answer, args).map_err(|e| vec![e])? } else { answer })
}

/// Cuts `items` to one page and says how to get the rest.
fn page(mut answer: Json, args: &Json) -> Result<Json, Error> {
    let Some(Json::Array(items)) = answer.get_mut("items").map(Json::take) else { return Ok(answer) };
    let limit = args["limit"].as_u64().unwrap_or(PAGE).clamp(1, 1000) as usize;
    let start = match args["cursor"].as_str() {
        Some(cursor) => cursor.parse::<usize>().map_err(|_| bad("that cursor is not valid", "use `next` as given"))?,
        None => 0,
    };
    let total = items.len();
    let mut taken = Vec::new();
    let mut bytes = 0;
    for item in items.into_iter().skip(start).take(limit) {
        bytes += item.to_string().len();
        if bytes > CAP && !taken.is_empty() {
            break;
        }
        taken.push(item);
    }
    let end = start + taken.len();
    answer["items"] = Json::Array(taken);
    answer["total"] = json!(total);
    if end < total {
        answer["next"] = json!(end.to_string());
        answer["cut"] = json!(format!("{} of {total} shown; call again with cursor \"{end}\"", end - start));
    }
    Ok(answer)
}

fn run(
    session: &mut Session,
    caller: &Caller,
    name: &str,
    args: &Json,
    around: &mut Around<'_>,
) -> Result<Json, Vec<Error>> {
    let one = |e: Error| vec![e];
    let text = |key: &str| args[key].as_str().unwrap_or_default();
    let id = |key: &str| -> Result<Option<StableId>, Vec<Error>> {
        args[key].as_str().map(|s| id_of(s).map_err(one)).transpose()
    };
    let number = |key: &str| args[key].as_u64();
    let items = |list: Vec<Json>| json!({"items": list});
    Ok(match name {
        "summary" => observe::summary(session).map_err(one)?,
        "components" => items(observe::components(session.world(), args["name"].as_str()).map_err(one)?),
        "query" => {
            let world = match number("transaction") {
                Some(n) => session.view(caller, n).map_err(one)?,
                None => session.world(),
            };
            let (select, ids) = Select::from_json(world, args).map_err(one)?;
            let rows = select.run(world, ids.as_ref()).map_err(one)?;
            items(
                rows.into_iter()
                    .map(|(id, values)| {
                        let mut row = Map::from_iter([("id".to_string(), json!(id.to_string()))]);
                        row.extend(values);
                        Json::Object(row)
                    })
                    .collect(),
            )
        }
        "get" => {
            let world = match number("transaction") {
                Some(n) => session.view(caller, n).map_err(one)?,
                None => session.world(),
            };
            observe::get(world, id_of(text("id")).map_err(one)?).map_err(one)?
        }
        "edit" => {
            let list = args["commands"].as_array().cloned().unwrap_or_default();
            let transaction = number("transaction");
            let actions = session.actions().to_vec();
            // Field names are checked against the World the commands will meet.
            let world = match transaction {
                Some(n) => session.view(caller, n).map_err(one)?,
                None => session.world(),
            };
            let mut commands = Vec::new();
            let mut errors = Vec::new();
            for (i, json) in list.iter().enumerate() {
                match Command::from_json(world, &actions, json) {
                    Ok(command) => commands.push(command),
                    Err(error) => {
                        let message = format!("command {}: {}", i + 1, error.message());
                        let numbered = Error::new(error.code(), message, error.fix());
                        errors.push(numbered);
                    }
                }
            }
            if !errors.is_empty() {
                return Err(errors);
            }
            if args["dry_run"] == json!(true) {
                let (changes, errors) = session.dry_run(&commands);
                let changes: Vec<Json> = changes.iter().take(50).map(change_json).collect();
                json!({"dry_run": true, "would_change": changes,
                    "errors": errors.iter().map(error_json).collect::<Vec<_>>()})
            } else if let Some(n) = transaction {
                outcome(&session.stage(caller, n, &commands)?)
            } else {
                let label = args["label"].as_str().unwrap_or("edit");
                outcome(&session.submit(caller, label, &commands)?)
            }
        }
        "step" => {
            let rate = f64::from(session.world().clock().rate());
            let ticks = match (number("ticks"), args["seconds"].as_f64()) {
                (Some(_), Some(_)) => return Err(one(bad("give ticks or seconds, not both", "remove one"))),
                (Some(ticks), None) => ticks,
                (None, Some(seconds)) => {
                    let ticks = seconds * rate;
                    if !(ticks >= 0.0 && (ticks - ticks.round()).abs() < 1e-9) {
                        let fix = format!("at {rate} ticks a second, give a multiple of 1/{rate}");
                        return Err(one(bad(format!("{seconds} s is not a whole number of ticks"), fix)));
                    }
                    ticks.round() as u64
                }
                (None, None) => 1,
            };
            report(session, ticks, around)?
        }
        "run_until" => {
            let limit = number("max_ticks").unwrap_or(0).min(MOST_TICKS);
            let (select, _) = Select::from_json(session.world(), args).map_err(one)?;
            let mut ran = 0;
            let mut matched = Vec::new();
            let mut broken = Vec::new();
            while ran < limit && matched.is_empty() && broken.is_empty() && (around.progress)(ran, limit) {
                let step = session.advance(1, &mut |_, _| true).map_err(one)?;
                ran += step.ran;
                broken = step.failures;
                matched = select.run(session.world(), None).map_err(one)?;
            }
            let ids: Vec<String> = matched.iter().take(20).map(|(id, _)| id.to_string()).collect();
            json!({"ran": ran, "tick": session.tick(), "reached": !ids.is_empty(), "matched": ids,
                "failures": failures(&broken)})
        }
        "undo" | "redo" => {
            let turned = if name == "undo" { session.undo(caller)? } else { session.redo(caller)? };
            let mut out = outcome(&turned.1);
            out["label"] = json!(turned.0);
            out
        }
        "begin" => {
            let label = args["label"].as_str().unwrap_or("transaction");
            json!({"transaction": session.begin(caller, label).map_err(one)?})
        }
        "commit" => outcome(&session.commit(caller, number("transaction").unwrap_or(0))?),
        "rollback" => {
            session.rollback(caller, number("transaction").unwrap_or(0)).map_err(one)?;
            json!({"rolled_back": true})
        }
        "rules" => {
            let rules: Vec<Json> = session.rules().iter().map(Rule::to_json).collect();
            json!({"items": rules, "failures": failures(session.failures())})
        }
        "rule_add" => {
            let rule = Rule::from_json(session.world(), &args["rule"]).map_err(one)?;
            session.add_rule(caller, rule.clone()).map_err(one)?;
            json!({"added": rule.to_json()})
        }
        "rule_remove" => {
            session.remove_rule(caller, text("name")).map_err(one)?;
            json!({"removed": text("name")})
        }
        "history" => items(observe::history(session, id("id")?)),
        "writer" => observe::writer(session, id_of(text("id")).map_err(one)?, text("component")).map_err(one)?,
        "logs" => items(observe::logs(
            session.world(),
            number("since").unwrap_or(0),
            args["level"].as_str(),
            args["system"].as_str(),
            id("entity")?,
            number("from_tick").unwrap_or(0),
        )),
        "performance" => observe::performance(session),
        "watch" => {
            let key = (caller.name.clone(), text("name").to_string());
            items(observe::watch(session, key, args).map_err(one)?)
        }
        "verify" => replayed(&session.verify(number("from").unwrap_or(0)).map_err(one)?),
        "journal_save" => {
            let path = within(around.folder, text("path")).map_err(one)?;
            let journal = session.journal();
            std::fs::write(&path, journal.to_text()).map_err(|e| one(file_error(text("path"), e)))?;
            json!({"saved": text("path"), "ticks": journal.ticks()})
        }
        "replay" => {
            let path = within(around.folder, text("path")).map_err(one)?;
            let journal = std::fs::read_to_string(&path).map_err(|e| one(file_error(text("path"), e)))?;
            replayed(&session.replay(&journal)?)
        }
        "branch" => {
            let mut branches = Vec::new();
            for list in args["branches"].as_array().into_iter().flatten() {
                let list = list.as_array().ok_or_else(|| one(bad("each branch is a list", "give [[...], [...]]")))?;
                let commands: Result<Vec<Command>, Error> =
                    list.iter().map(|c| Command::from_json(session.world(), session.actions(), c)).collect();
                branches.push(commands.map_err(one)?);
            }
            if branches.len() > 64 {
                return Err(one(bad("more than 64 branches", "fork fewer at a time")));
            }
            let from = number("from").unwrap_or_else(|| session.tick());
            let ticks = number("ticks").unwrap_or(0).min(MOST_TICKS);
            let results = session.branch(from, &branches, ticks).map_err(one)?;
            let results: Vec<Json> = results
                .iter()
                .map(|r| {
                    json!({"tick": r.tick, "hash": format!("{:016x}", r.hash), "failures": failures(&r.failures),
                        "errors": r.errors.iter().map(error_json).collect::<Vec<_>>()})
                })
                .collect();
            json!({"from": from, "branches": results})
        }
        "scene_save" => {
            let game = session.engine().game().clone();
            let prefabs = session.prefabs().map_err(one)?;
            let scene = valkyrie_scene::save(session.world(), &prefabs, &game.upgrades()).map_err(one)?.to_text();
            match args["path"].as_str() {
                Some(path) => {
                    let file = within(around.folder, path).map_err(one)?;
                    std::fs::write(file, &scene).map_err(|e| one(file_error(path, e)))?;
                    json!({"saved": path})
                }
                None => json!({"scene": scene}),
            }
        }
        "tools" => {
            let words: Vec<String> = text("search").to_lowercase().split_whitespace().map(String::from).collect();
            let found = tools().into_iter().filter(|t| match args["name"].as_str() {
                Some(name) => t.name == name,
                None => {
                    let about = format!("{} {}", t.name, t.purpose).to_lowercase();
                    words.iter().all(|w| about.contains(w.as_str()))
                }
            });
            items(
                found
                    .map(|t| {
                        let mut out = json!({"name": t.name, "purpose": t.purpose});
                        if args["name"].is_string() {
                            out["arguments"] = t.input;
                            out["right"] = json!(format!("{:?}", t.right).to_lowercase());
                        }
                        out
                    })
                    .collect(),
            )
        }
        "call" => {
            let inner = text("name");
            if inner == "call" {
                return Err(one(bad("`call` cannot call itself", "name the tool you want")));
            }
            let args = if args["args"].is_null() { json!({}) } else { args["args"].clone() };
            call(session, caller, inner, &args, around)?
        }
        _ => unreachable!("every tool in the list has an arm"),
    })
}

/// The most ticks one call runs.
const MOST_TICKS: u64 = 1_000_000;

fn report(session: &mut Session, ticks: u64, around: &mut Around<'_>) -> Result<Json, Vec<Error>> {
    if ticks > MOST_TICKS {
        return Err(vec![bad(format!("{ticks} ticks at once"), format!("run at most {MOST_TICKS} per call"))]);
    }
    let report = session.advance(ticks, around.progress).map_err(|e| vec![e])?;
    let mut out = json!({"ran": report.ran, "tick": report.tick, "hash": format!("{:016x}", report.hash)});
    if !report.failures.is_empty() {
        out["failures"] = json!(failures(&report.failures));
        out["checkpoint"] = json!(report.tick - 1);
        out["note"] = json!("stopped: a rule broke. branch from `checkpoint` with 1 tick shows it again");
    }
    if report.cancelled {
        out["cancelled"] = json!(true);
    }
    Ok(out)
}

fn replayed(report: &crate::session::ReplayReport) -> Json {
    match &report.difference {
        None => json!({"same": true, "ticks": report.ticks}),
        Some(d) => json!({"same": false, "ticks": report.ticks, "tick": d.tick, "differs": d.parts}),
    }
}

//! What happened in a session, enough to do it again: how it started, every change with its
//! tick and the state hash after every tick.

use crate::command::Command;
use crate::rules::Rule;
use serde_json::{Map, Value as Json, json};
use std::collections::BTreeMap;
use valkyrie_core::{Error, Result};
use valkyrie_ecs::World;
use valkyrie_engine::SceneSource;

/// The number that changes when a journal can no longer be read.
pub const JOURNAL_FORMAT: u64 = 2;

/// The engine that wrote a journal. A journal is replayed only by the same one, since any
/// change to the engine may change the results.
pub const ENGINE_VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), "+", env!("VALKYRIE_BUILD"));

/// One change to a session, between two ticks.
#[derive(Clone, PartialEq, Debug)]
pub(crate) enum Op {
    Apply {
        by: String,
        label: String,
        commands: Vec<Command>,
    },
    Undo {
        by: String,
    },
    Redo {
        by: String,
    },
    /// How many IDs the session has handed out: a command in the journal carries its ID, so
    /// replaying it does not count one.
    Ids(u64),
    Rule(Rule),
    Unrule(String),
    /// A checkpoint of the running World: what can be built again from it, such as the
    /// physics scene, was dropped. It changes what happens next, so a replay does it too.
    Rebuild,
}

/// The state after one tick.
#[derive(Clone, PartialEq, Debug)]
pub(crate) struct Mark {
    pub hash: u64,
    pub parts: Vec<(String, u64)>,
}

/// Writes fractions as text, which reads back to the same bits. JSON numbers need not.
fn exact(json: &mut Json) {
    match json {
        Json::Number(n) if n.is_f64() => *json = Json::String(n.to_string()),
        Json::Array(items) => items.iter_mut().for_each(exact),
        Json::Object(map) => map.values_mut().for_each(exact),
        _ => {}
    }
}

/// The record of a session.
#[derive(Clone, Debug)]
pub struct Journal {
    /// The game.
    pub game: String,
    /// The seed.
    pub seed: u64,
    /// Ticks per second.
    pub tick_rate: u32,
    /// The scene it started from.
    pub scene: Option<SceneSource>,
    pub(crate) ops: Vec<(u64, Op)>,
    pub(crate) marks: Vec<Mark>,
}

fn bad(what: impl std::fmt::Display) -> Error {
    Error::new("api.bad_journal", format!("the journal cannot be read: {what}"), "record it again")
}

fn hex(value: u64) -> Json {
    Json::String(format!("{value:016x}"))
}

fn unhex(json: &Json) -> Result<u64> {
    json.as_str().and_then(|s| u64::from_str_radix(s, 16).ok()).ok_or_else(|| bad("a hash is not hex"))
}

impl Journal {
    /// Ticks recorded.
    pub fn ticks(&self) -> u64 {
        self.marks.len() as u64
    }

    /// The journal as text.
    pub fn to_text(&self) -> String {
        let scene = self.scene.as_ref().map(|s| json!({"name": s.name, "text": s.text, "prefabs": s.prefabs}));
        let ops: Vec<Json> = self
            .ops
            .iter()
            .map(|(tick, op)| match op {
                Op::Apply { by, label, commands } => {
                    let mut commands: Json = commands.iter().map(Command::to_json).collect();
                    exact(&mut commands);
                    json!([tick, {"by": by, "label": label, "commands": commands}])
                }
                Op::Undo { by } => json!([tick, {"undo": by}]),
                Op::Redo { by } => json!([tick, {"redo": by}]),
                Op::Ids(count) => json!([tick, {"ids": count}]),
                Op::Rule(rule) => json!([tick, {"rule": rule.to_json()}]),
                Op::Unrule(name) => json!([tick, {"unrule": name}]),
                Op::Rebuild => json!([tick, {"rebuild": true}]),
            })
            .collect();
        let ticks: Vec<Json> = self
            .marks
            .iter()
            .map(|m| {
                let parts: Map<String, Json> = m.parts.iter().map(|(n, h)| (n.clone(), hex(*h))).collect();
                json!([hex(m.hash), parts])
            })
            .collect();
        let out = json!({
            "valkyrie_journal": JOURNAL_FORMAT,
            "engine": ENGINE_VERSION,
            "game": self.game,
            "seed": self.seed,
            "tick_rate": self.tick_rate,
            "scene": scene,
            "ops": ops,
            "ticks": ticks,
        });
        out.to_string() + "\n"
    }

    /// Reads a journal. Commands are checked against the components of `world`.
    pub(crate) fn from_text(world: &World, text: &str) -> Result<Journal> {
        let json: Json = serde_json::from_str(text).map_err(bad)?;
        let format = json["valkyrie_journal"].as_u64();
        let engine = json["engine"].as_str().unwrap_or("unknown");
        if format != Some(JOURNAL_FORMAT) || engine != ENGINE_VERSION {
            let message = format!(
                "the journal is from engine {engine}, format {}; this is engine {ENGINE_VERSION}, format \
                 {JOURNAL_FORMAT}",
                format.map_or_else(|| "none".into(), |f| f.to_string())
            );
            let fix = "replay it with the engine that wrote it, or record it again";
            return Err(Error::new("api.journal_version", message, fix));
        }
        let text_of = |j: &Json| j.as_str().map(String::from).ok_or_else(|| bad("a string is missing"));
        let scene = match &json["scene"] {
            Json::Null => None,
            scene => {
                let prefabs = scene["prefabs"].as_object().ok_or_else(|| bad("no prefabs"))?;
                let prefabs: BTreeMap<String, String> =
                    prefabs.iter().map(|(k, v)| Ok((k.clone(), text_of(v)?))).collect::<Result<_>>()?;
                Some(SceneSource { name: text_of(&scene["name"])?, text: text_of(&scene["text"])?, prefabs })
            }
        };
        let list = |j: &Json| j.as_array().cloned().ok_or_else(|| bad("a list is missing"));
        let mut ops = Vec::new();
        for entry in list(&json["ops"])? {
            let tick = entry[0].as_u64().ok_or_else(|| bad("an op has no tick"))?;
            let op = &entry[1];
            let op = if let Some(by) = op["undo"].as_str() {
                Op::Undo { by: by.into() }
            } else if let Some(by) = op["redo"].as_str() {
                Op::Redo { by: by.into() }
            } else if let Some(count) = op["ids"].as_u64() {
                Op::Ids(count)
            } else if op["rebuild"] == true {
                Op::Rebuild
            } else if let Some(name) = op["unrule"].as_str() {
                Op::Unrule(name.into())
            } else if !op["rule"].is_null() {
                Op::Rule(Rule::from_json(world, &op["rule"])?)
            } else {
                Op::Apply {
                    by: text_of(&op["by"])?,
                    label: text_of(&op["label"])?,
                    commands: list(&op["commands"])?
                        .iter()
                        .map(|c| Command::from_json(world, &[], c))
                        .collect::<Result<_>>()?,
                }
            };
            ops.push((tick, op));
        }
        let mut marks = Vec::new();
        for entry in list(&json["ticks"])? {
            let parts = entry[1].as_object().ok_or_else(|| bad("a tick has no parts"))?;
            let parts = parts.iter().map(|(n, h)| Ok((n.clone(), unhex(h)?))).collect::<Result<_>>()?;
            marks.push(Mark { hash: unhex(&entry[0])?, parts });
        }
        Ok(Journal {
            game: text_of(&json["game"])?,
            seed: json["seed"].as_u64().ok_or_else(|| bad("no seed"))?,
            tick_rate: json["tick_rate"].as_u64().and_then(|r| u32::try_from(r).ok()).ok_or_else(|| bad("no rate"))?,
            scene,
            ops,
            marks,
        })
    }
}

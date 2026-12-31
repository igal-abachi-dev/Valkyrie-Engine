//! Commands: the changes anyone outside may ask for.

use crate::value::{field_of, from_json, id_of, to_json};
use serde_json::{Map, Value as Json, json};
use std::collections::BTreeMap;
use std::sync::Arc;
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::{FieldKind, World};
use valkyrie_scene::Raw;

/// Values by field name, as written in a `.valk` file.
pub type Values = BTreeMap<String, Raw>;

/// One change.
///
/// Who asks for it is never part of the command; the connection says that.
///
/// ```
/// use valkyrie_control::Command;
/// use valkyrie_ecs::World;
///
/// let mut world = World::new(1);
/// valkyrie_scene::register(&mut world)?;
/// let json = serde_json::json!({"op": "despawn", "id": "00000000000000ff"});
/// let command = Command::from_json(&world, &[], &json)?;
/// assert_eq!(command.to_json(), json);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, PartialEq, Debug)]
pub enum Command {
    /// Creates an entity with these components. Fields left out have their defaults.
    Spawn {
        /// The ID; the session chooses one when there is none.
        id: Option<StableId>,
        /// Values by component name and field name.
        components: BTreeMap<String, Values>,
    },
    /// Removes an entity, which must have no children.
    Despawn {
        /// The entity.
        id: StableId,
    },
    /// Writes one field.
    Set {
        /// The entity.
        id: StableId,
        /// `Component.field`.
        field: String,
        /// The new value.
        value: Raw,
        /// What the sender read; the command is refused when it is no longer so.
        expect: Option<Raw>,
    },
    /// Adds a component.
    Add {
        /// The entity.
        id: StableId,
        /// The component.
        component: String,
        /// Fields that differ from the default.
        values: Values,
    },
    /// Removes a component.
    Remove {
        /// The entity.
        id: StableId,
        /// The component.
        component: String,
    },
    /// Sets or clears the parent in the transform tree.
    Reparent {
        /// The entity.
        id: StableId,
        /// The new parent, or none.
        parent: Option<StableId>,
    },
    /// Pushes one of the player's controls, which stays until it is pushed again.
    Input {
        /// The action, such as `jump`.
        action: String,
        /// -1 to 1; 0 lets go.
        value: f32,
    },
    /// Changes a value of the game's tuning file, within its range.
    Tune {
        /// The value's name.
        name: String,
        /// The new value, in its unit.
        value: f64,
    },
    /// Runs an action of the game, which turns into commands of the other kinds.
    Call {
        /// The action.
        name: String,
        /// Its arguments.
        args: Values,
    },
}

/// Something the game offers beyond the plain commands. It reads the World and answers with
/// commands, so what it does can be checked, undone and replayed like anything else.
#[derive(Clone)]
pub struct Action {
    /// Its name.
    pub name: &'static str,
    /// What it does, in one line.
    pub purpose: &'static str,
    /// Its arguments: name, type and meaning. All are required.
    pub args: &'static [(&'static str, FieldKind, &'static str)],
    /// Turns arguments into commands. It must be a pure function of the World and arguments.
    pub run: Arc<dyn Fn(&World, &Values) -> Result<Vec<Command>> + Send + Sync>,
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Action({})", self.name)
    }
}

/// Something a game can be asked that the plain tools cannot answer, such as what a ray hits.
/// It only reads the World. `tools` lists it and `call` runs it.
///
/// ```
/// use std::sync::Arc;
/// use valkyrie_control::Question;
///
/// let count = Question {
///     name: "count",
///     purpose: "How many entities there are.",
///     args: &[],
///     answer: Arc::new(|world, _| Ok(serde_json::json!({"entities": world.len()}))),
/// };
/// assert_eq!(count.name, "count");
/// ```
#[derive(Clone)]
pub struct Question {
    /// Its name; not that of a tool.
    pub name: &'static str,
    /// What it answers, in one line.
    pub purpose: &'static str,
    /// Its arguments: name, JSON type (`array`, `object`, `number`, `string` or `boolean`) and
    /// meaning. All are required.
    pub args: &'static [(&'static str, &'static str, &'static str)],
    /// Answers. A list under `items` is returned a page at a time.
    pub answer: Arc<dyn Fn(&World, &Json) -> Result<Json> + Send + Sync>,
}

impl std::fmt::Debug for Question {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Question({})", self.name)
    }
}

fn bad(message: impl Into<String>, fix: impl Into<String>) -> Error {
    Error::new("api.bad_command", message, fix)
}

fn object<'a>(json: &'a Json, what: &str) -> Result<&'a Map<String, Json>> {
    json.as_object().ok_or_else(|| bad(format!("{what} must be an object"), "give {\"name\": value}"))
}

fn values(world: &World, component: &str, json: Option<&Json>) -> Result<Values> {
    let mut out = Values::new();
    world.registry().named(component)?;
    let Some(json) = json else { return Ok(out) };
    for (field, value) in object(json, component)? {
        let key = format!("{component}.{field}");
        let (_, _, kind) = field_of(world, &key)?;
        out.insert(field.clone(), from_json(value, kind)?);
    }
    Ok(out)
}

impl Command {
    /// Reads a command from JSON, checked against the components the World knows and the
    /// actions of the game.
    pub fn from_json(world: &World, actions: &[Action], json: &Json) -> Result<Self> {
        let map = object(json, "a command")?;
        let op = map.get("op").and_then(Json::as_str).ok_or_else(|| {
            bad("a command needs an `op`", "use spawn, despawn, set, add, remove, reparent, input, tune or call")
        })?;
        let allowed: &[&str] = match op {
            "spawn" => &["id", "components"],
            "despawn" => &["id"],
            "set" => &["id", "field", "value", "expect"],
            "add" => &["id", "component", "values"],
            "remove" => &["id", "component"],
            "reparent" => &["id", "parent"],
            "call" => &["name", "args"],
            "input" => &["action", "value"],
            "tune" => &["name", "value"],
            _ => {
                let fix = "use spawn, despawn, set, add, remove, reparent, input, tune or call";
                return Err(bad(format!("there is no command `{op}`"), fix));
            }
        };
        if let Some(extra) = map.keys().find(|k| *k != "op" && !allowed.contains(&k.as_str())) {
            let fix = format!("`{op}` takes {}", allowed.join(", "));
            return Err(bad(format!("`{op}` has no `{extra}`"), fix));
        }
        let text = |key: &str| {
            map.get(key)
                .and_then(Json::as_str)
                .ok_or_else(|| bad(format!("`{op}` needs `{key}` as a string"), format!("add `{key}`")))
        };
        let id = || id_of(text("id")?);
        let number = || {
            // Text too: the journal writes fractions that way, to keep every bit.
            let value = map.get("value").and_then(|v| v.as_f64().or_else(|| v.as_str()?.parse().ok()));
            value.ok_or_else(|| bad(format!("`{op}` needs `value` as a number"), "add `value`"))
        };
        Ok(match op {
            "input" => Command::Input { action: text("action")?.to_string(), value: number()? as f32 },
            "tune" => Command::Tune { name: text("name")?.to_string(), value: number()? },
            "spawn" => {
                let mut components = BTreeMap::new();
                if let Some(json) = map.get("components") {
                    for (name, fields) in object(json, "components")? {
                        components.insert(name.clone(), values(world, name, Some(fields))?);
                    }
                }
                let id = match map.get("id") {
                    Some(_) => Some(id()?),
                    None => None,
                };
                Command::Spawn { id, components }
            }
            "despawn" => Command::Despawn { id: id()? },
            "set" => {
                let field = text("field")?.to_string();
                let (_, _, kind) = field_of(world, &field)?;
                let value = map.get("value").ok_or_else(|| bad("`set` needs a `value`", "add `value`"))?;
                let expect = map.get("expect").map(|e| from_json(e, kind)).transpose()?;
                Command::Set { id: id()?, value: from_json(value, kind)?, field, expect }
            }
            "add" => {
                let component = text("component")?.to_string();
                let values = values(world, &component, map.get("values"))?;
                Command::Add { id: id()?, component, values }
            }
            "remove" => Command::Remove { id: id()?, component: text("component")?.to_string() },
            "reparent" => {
                let parent = match map.get("parent") {
                    None | Some(Json::Null) => None,
                    Some(_) => Some(id_of(text("parent")?)?),
                };
                Command::Reparent { id: id()?, parent }
            }
            _ => {
                let name = text("name")?.to_string();
                let action = actions.iter().find(|a| a.name == name).ok_or_else(|| {
                    let close = valkyrie_ecs::nearest(&name, actions.iter().map(|a| a.name));
                    let fix = close.map_or_else(|| "see the game's actions".into(), |c| format!("did you mean `{c}`?"));
                    Error::new("api.no_such_action", format!("there is no action `{name}`"), fix)
                })?;
                let empty = Map::new();
                let given = map.get("args").map(|a| object(a, "args")).transpose()?.unwrap_or(&empty);
                if let Some(extra) = given.keys().find(|k| !action.args.iter().any(|a| a.0 == k.as_str())) {
                    let fix = format!("see the arguments of `{name}`");
                    return Err(bad(format!("`{name}` has no argument `{extra}`"), fix));
                }
                let mut args = Values::new();
                for (arg, kind, meaning) in action.args {
                    let value = given.get(*arg).ok_or_else(|| {
                        bad(format!("`{name}` needs `{arg}`: {meaning}"), format!("add `{arg}` to args"))
                    })?;
                    args.insert((*arg).to_string(), from_json(value, *kind)?);
                }
                Command::Call { name, args }
            }
        })
    }

    /// The command as JSON, which [`Command::from_json`] reads back.
    pub fn to_json(&self) -> Json {
        let map = |values: &Values| Json::Object(values.iter().map(|(k, v)| (k.clone(), to_json(v))).collect());
        match self {
            Command::Input { action, value } => json!({"op": "input", "action": action, "value": value}),
            Command::Tune { name, value } => json!({"op": "tune", "name": name, "value": value}),
            Command::Spawn { id, components } => {
                let parts: Map<String, Json> = components.iter().map(|(k, v)| (k.clone(), map(v))).collect();
                match id {
                    Some(id) => json!({"op": "spawn", "id": id.to_string(), "components": parts}),
                    None => json!({"op": "spawn", "components": parts}),
                }
            }
            Command::Despawn { id } => json!({"op": "despawn", "id": id.to_string()}),
            Command::Set { id, field, value, expect } => {
                let mut out = json!({"op": "set", "id": id.to_string(), "field": field, "value": to_json(value)});
                if let Some(expect) = expect {
                    out["expect"] = to_json(expect);
                }
                out
            }
            Command::Add { id, component, values } => {
                json!({"op": "add", "id": id.to_string(), "component": component, "values": map(values)})
            }
            Command::Remove { id, component } => {
                json!({"op": "remove", "id": id.to_string(), "component": component})
            }
            Command::Reparent { id, parent } => {
                json!({"op": "reparent", "id": id.to_string(), "parent": parent.map(|p| p.to_string())})
            }
            Command::Call { name, args } => json!({"op": "call", "name": name, "args": map(args)}),
        }
    }
}

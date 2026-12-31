//! Finding out what is in the World, who wrote it, what went wrong and what is slow.

use crate::query::Select;
use crate::session::Session;
use crate::value::to_json;
use serde_json::{Map, Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Result, StableId};
use valkyrie_ecs::{Level, Value, World};
use valkyrie_engine::{Input, Tuning};

/// What a watch saw last time.
pub(crate) type Watched = BTreeMap<StableId, Vec<(String, Json)>>;

/// Counts by kind, size and area: short enough to read in one answer.
pub(crate) fn summary(session: &Session) -> Result<Json> {
    let world = session.world();
    let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
    let mut components: BTreeMap<&str, usize> = BTreeMap::new();
    for id in world.ids() {
        let entity = world.entity(id).expect("just listed");
        let names = world.components_of(entity);
        for name in &names {
            *components.entry(name).or_default() += 1;
        }
        let kind: Vec<&str> = names.into_iter().filter(|n| *n != "GlobalTransform").collect();
        *kinds.entry(kind.join("+")).or_default() += 1;
    }
    let mut kinds: Vec<(String, usize)> = kinds.into_iter().collect();
    kinds.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    let total = kinds.len();
    kinds.truncate(20);
    let mut out = json!({
        "game": session.engine().game().name(),
        "tick": session.tick(),
        "tick_rate": world.clock().rate(),
        "hash": format!("{:016x}", world.state_hash()),
        "entities": world.len(),
        "components": components,
        "kinds": kinds.iter().map(|(k, n)| json!({"components": k, "count": n})).collect::<Vec<_>>(),
        "rules": session.rules().len(),
        "rule_failures": session.failed,
    });
    if let Some(tuning) = world.resource::<Tuning>().filter(|t| !t.values().is_empty()) {
        let entry = |t: &valkyrie_engine::Tunable| json!({"value": t.value, "min": t.min, "max": t.max, "units": t.units, "docs": t.docs});
        out["tuning"] = tuning.values().iter().map(|t| (t.name.clone(), entry(t))).collect::<Map<_, _>>().into();
    }
    if let Some(input) = world.resource::<Input>() {
        let actions = input.actions();
        if !actions.is_empty() {
            out["input"] = actions.into_iter().map(|(n, v)| (n.to_string(), json!(v))).collect::<Map<_, _>>().into();
        }
    }
    if total > 20 {
        out["kinds_cut"] = json!(format!("{} rarer kinds are not listed", total - 20));
    }
    if world.registry().named("Transform").is_ok() {
        let mut low = [f64::INFINITY; 3];
        let mut high = [f64::NEG_INFINITY; 3];
        for (_, value) in world.column_values("Transform", "position")? {
            let Value::List(items) = value else { continue };
            for (i, item) in items.iter().enumerate().take(3) {
                if let Some(v) = item.as_f64().filter(|v| v.is_finite()) {
                    low[i] = low[i].min(v);
                    high[i] = high[i].max(v);
                }
            }
        }
        if low[0] <= high[0] {
            out["area"] = json!({"min": low, "max": high});
        }
    }
    Ok(out)
}

/// Every component with its fields, or one of them.
pub(crate) fn components(world: &World, name: Option<&str>) -> Result<Vec<Json>> {
    let registry = world.registry();
    let names: Vec<&str> = match name {
        Some(name) => vec![registry.info(registry.named(name)?).name],
        None => registry.components().map(|c| c.name).collect(),
    };
    let mut out = Vec::new();
    for component in names {
        let info = registry.info(registry.named(component)?);
        if name.is_none() {
            let fields: Vec<&str> = info.fields.iter().map(|f| f.name).collect();
            out.push(json!({"name": info.name, "about": info.docs.trim(), "fields": fields}));
            continue;
        }
        let fields: Vec<Json> = info
            .fields
            .iter()
            .map(|f| {
                let mut field = Map::new();
                field.insert("name".into(), json!(f.name));
                field.insert("type".into(), json!(format!("{:?}", f.kind)));
                field.insert("about".into(), json!(f.docs.trim()));
                if !f.units.is_empty() {
                    field.insert("units".into(), json!(f.units));
                }
                if let Some(min) = f.min {
                    field.insert("min".into(), json!(min));
                }
                if let Some(max) = f.max {
                    field.insert("max".into(), json!(max));
                }
                Json::Object(field)
            })
            .collect();
        out.push(json!({"name": info.name, "version": info.version, "about": info.docs.trim(), "fields": fields}));
    }
    Ok(out)
}

/// Who last wrote the page that holds an entity's component.
pub(crate) fn writer(session: &Session, id: StableId, component: &str) -> Result<Json> {
    let world = session.world();
    world.registry().named(component)?;
    let entity = world.entity(id).ok_or_else(|| {
        valkyrie_core::Error::new("api.no_entity", format!("there is no entity {id}"), "find it with query")
    })?;
    let Some(stamp) = world.last_write(entity, component) else {
        let fix = "see its components with get";
        let message = format!("the entity has no `{component}`");
        return Err(valkyrie_core::Error::new("api.not_there", message, fix).with_entity(id));
    };
    let note = "writes are tracked per page of 1024 rows, so this may be a neighbour's write";
    if let Some((system, through_commands, tick)) = session.engine().schedule().wrote(stamp) {
        let how = if through_commands { "its queued commands" } else { "the column" };
        return Ok(json!({"by": "system", "system": system, "wrote": how, "tick": tick.0, "note": note}));
    }
    let step = session.history.iter().rev().find(|s| s.stamps.0 < stamp && stamp <= s.stamps.1);
    Ok(match step {
        Some(step) => {
            json!({"by": "command", "caller": step.by, "label": step.label, "tick": step.tick, "note": note})
        }
        None => json!({"by": "engine or scene load", "note": note}),
    })
}

/// The changes made from outside, newest first, to one entity or to all.
pub(crate) fn history(session: &Session, id: Option<StableId>) -> Vec<Json> {
    let mut out = Vec::new();
    for step in session.history.iter().rev() {
        for change in &step.changes {
            let mut entry = crate::session::change_json(change);
            if id.is_some_and(|id| entry["id"] != json!(id.to_string())) {
                continue;
            }
            entry["by"] = json!(step.by);
            entry["label"] = json!(step.label);
            if let Some(did) = step.did {
                entry["did"] = json!(did);
            }
            entry["tick"] = json!(step.tick);
            out.push(entry);
        }
    }
    out
}

/// Lines systems wrote, oldest first.
pub(crate) fn logs(
    world: &World,
    since: u64,
    level: Option<&str>,
    system: Option<&str>,
    entity: Option<StableId>,
    from_tick: u64,
) -> Vec<Json> {
    let rank = |l: &str| match l {
        "error" => Level::Error,
        "warn" => Level::Warn,
        _ => Level::Info,
    };
    let least = level.map_or(Level::Info, rank);
    world
        .logs()
        .lines()
        .filter(|l| l.number > since && l.level >= least && l.tick.0 >= from_tick)
        .filter(|l| system.is_none_or(|s| l.system == s) && entity.is_none_or(|e| l.entity == Some(e)))
        .map(|l| {
            let mut out = json!({
                "number": l.number,
                "tick": l.tick.0,
                "level": format!("{:?}", l.level).to_lowercase(),
                "system": l.system,
                "message": l.message,
            });
            if let Some(entity) = l.entity {
                out["entity"] = json!(entity.to_string());
            }
            if let Some(code) = l.code {
                out["code"] = json!(code);
            }
            out
        })
        .collect()
}

/// Time per system in the last tick, memory per system of game code, and bytes per component.
pub(crate) fn performance(session: &Session) -> Json {
    let schedule = session.engine().schedule();
    let used: BTreeMap<&str, u64> = schedule.system_memory().into_iter().collect();
    let systems: Vec<Json> = schedule
        .timings()
        .into_iter()
        .filter(|(name, _)| !name.starts_with("stage."))
        .map(|(name, took)| {
            let mut out = json!({"system": name, "ms": took.as_secs_f64() * 1000.0});
            if let Some(bytes) = used.get(name) {
                out["memory_bytes"] = json!(bytes);
            }
            out
        })
        .collect();
    let memory: Map<String, Json> =
        session.world().memory().into_iter().map(|(name, bytes)| (name.to_string(), json!(bytes))).collect();
    json!({
        "systems": systems,
        "component_bytes": memory,
        "checkpoints": session.checkpoints().len(),
        "threads": session.engine().threads(),
    })
}

/// What changed in the answers to a query since the last call with the same name.
pub(crate) fn watch(session: &mut Session, key: (String, String), args: &Json) -> Result<Vec<Json>> {
    let world = session.world();
    let (select, ids) = Select::from_json(world, args)?;
    let now: Watched = select.run(world, ids.as_ref())?.into_iter().collect();
    let before = session.watches.remove(&key).unwrap_or_default();
    let mut out = Vec::new();
    let all: BTreeSet<&StableId> = before.keys().chain(now.keys()).collect();
    for id in all {
        let values = |v: &Vec<(String, Json)>| v.iter().cloned().collect::<Map<String, Json>>();
        match (before.get(id), now.get(id)) {
            (None, Some(new)) => out.push(json!({"id": id.to_string(), "appeared": values(new)})),
            (Some(_), None) => out.push(json!({"id": id.to_string(), "gone": true})),
            (Some(old), Some(new)) if old != new => {
                let changed: Map<String, Json> = new.iter().filter(|v| !old.contains(v)).cloned().collect();
                let mut entry = json!({"id": id.to_string(), "changed": changed});
                let removed: Vec<&String> =
                    old.iter().map(|v| &v.0).filter(|k| new.iter().all(|n| n.0 != **k)).collect();
                if !removed.is_empty() {
                    entry["removed"] = json!(removed);
                }
                out.push(entry);
            }
            _ => {}
        }
    }
    session.watches.insert(key, now);
    Ok(out)
}

/// One entity with all it holds.
pub(crate) fn get(world: &World, id: StableId) -> Result<Json> {
    let block = valkyrie_scene::describe(world, id)?;
    let lines: Map<String, Json> = block
        .lines
        .iter()
        .map(|(key, line)| (key.clone(), line.value.as_ref().map_or(Json::Bool(true), to_json)))
        .collect();
    let mut out = json!({"id": id.to_string(), "fields": lines});
    if let Some(entity) = world.entity(id)
        && let Ok(position) = world.field(entity, "GlobalTransform", "position")
    {
        out["world_position"] = to_json(&valkyrie_scene::Raw::from(&position));
    }
    Ok(out)
}

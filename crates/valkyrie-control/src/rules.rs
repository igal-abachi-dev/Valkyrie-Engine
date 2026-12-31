//! Things that must never happen, stated as data and checked after every tick.

use crate::query::Condition;
use crate::value::to_json;
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::{Level, Value, World};
use valkyrie_scene::Raw;

/// What a rule asks of the World.
#[derive(Clone, PartialEq, Debug)]
pub enum Check {
    /// Every entity that has the components passes the condition.
    Field {
        /// Only entities that also have these.
        with: Vec<String>,
        /// What must hold.
        condition: Condition,
    },
    /// No number anywhere is infinite or NaN.
    Finite,
    /// Every position is within this many metres of the origin on each axis.
    InsideWorld {
        /// Metres.
        limit: f64,
    },
    /// Every parent exists.
    ParentsExist,
    /// Nothing moves faster than this.
    Speed {
        /// Metres per second.
        max: f64,
    },
    /// No error is logged. This is how a rule is written as game code: a system that reports
    /// what it finds wrong as an error. A script that fails is an error too.
    NoErrors {
        /// Only the errors of this system; without one, any.
        system: Option<String>,
    },
}

/// A named check.
#[derive(Clone, PartialEq, Debug)]
pub struct Rule {
    /// Its name, unique in a session.
    pub name: String,
    /// What it asks.
    pub check: Check,
    /// For how many ticks in a row it may fail before that counts.
    pub allow_ticks: u32,
}

/// One broken rule.
#[derive(Clone, PartialEq, Debug)]
pub struct Failure {
    /// The rule.
    pub rule: String,
    /// The tick during which it broke.
    pub tick: u64,
    /// The entity that breaks it.
    pub entity: StableId,
    /// The field and the value found.
    pub found: String,
}

impl Failure {
    /// The failure as JSON.
    pub fn to_json(&self) -> Json {
        json!({"rule": self.rule, "tick": self.tick, "entity": self.entity.to_string(), "found": self.found})
    }
}

/// What the checks remember from tick to tick.
#[derive(Clone, Default)]
pub(crate) struct Memory {
    failing: BTreeMap<(String, StableId), u32>,
}

impl Memory {
    /// Starts counting anew for a rule that was added, replaced or removed.
    pub fn forget(&mut self, rule: &str) {
        self.failing.retain(|(name, _), _| name != rule);
    }
}

/// Where everything was before a tick, for the speed rule.
pub(crate) struct Before(BTreeMap<StableId, [f64; 3]>);

impl Rule {
    /// Reads a rule. `check` is `field`, `finite`, `inside_world`, `parents_exist`, `speed` or `no_errors`.
    ///
    /// ```
    /// use valkyrie_control::Rule;
    /// use valkyrie_ecs::World;
    ///
    /// let world = World::new(1);
    /// let json = serde_json::json!({"name": "sane", "check": "finite"});
    /// assert_eq!(Rule::from_json(&world, &json)?.name, "sane");
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn from_json(world: &World, json: &Json) -> Result<Rule> {
        let fix = "give name and check (field, finite, inside_world, parents_exist, speed or no_errors)";
        let bad = |what: &str| Error::new("api.bad_rule", format!("{what}: {json}"), fix);
        let map = json.as_object().ok_or_else(|| bad("a rule is an object"))?;
        let name = map.get("name").and_then(Json::as_str).filter(|n| !n.is_empty());
        let name = name.ok_or_else(|| bad("a rule needs a name"))?.to_string();
        let kind = map.get("check").and_then(Json::as_str).ok_or_else(|| bad("a rule needs a check"))?;
        let allowed: &[&str] = match kind {
            "field" => &["with", "field", "compare", "value"],
            "finite" | "parents_exist" => &[],
            "inside_world" => &["limit"],
            "speed" => &["max"],
            "no_errors" => &["system"],
            _ => return Err(bad("there is no such check")),
        };
        if map.keys().any(|k| !["name", "check", "allow_ticks"].contains(&k.as_str()) && !allowed.contains(&k.as_str()))
        {
            return Err(bad("it has a key this check does not take"));
        }
        let number = |key: &str| map.get(key).and_then(Json::as_f64).ok_or_else(|| bad("a number is missing"));
        let check = match kind {
            "field" => {
                let mut with = Vec::new();
                if let Some(list) = map.get("with") {
                    for item in list.as_array().ok_or_else(|| bad("`with` is a list"))? {
                        let component = item.as_str().ok_or_else(|| bad("`with` holds names"))?;
                        world.registry().named(component)?;
                        with.push(component.to_string());
                    }
                }
                let condition: serde_json::Map<String, Json> = ["field", "compare", "value"]
                    .iter()
                    .filter_map(|k| Some(((*k).to_string(), map.get(*k)?.clone())))
                    .collect();
                Check::Field { with, condition: Condition::from_json(world, &Json::Object(condition))? }
            }
            "finite" => Check::Finite,
            "parents_exist" => Check::ParentsExist,
            "inside_world" => Check::InsideWorld { limit: number("limit")? },
            "speed" => Check::Speed { max: number("max")? },
            _ => {
                let system = map.get("system").map(|s| s.as_str().ok_or_else(|| bad("`system` is a name")));
                Check::NoErrors { system: system.transpose()?.map(str::to_string) }
            }
        };
        let allow = map.get("allow_ticks").map(|a| a.as_u64().ok_or_else(|| bad("allow_ticks is a count")));
        let allow_ticks =
            u32::try_from(allow.transpose()?.unwrap_or(0)).map_err(|_| bad("allow_ticks is too large"))?;
        Ok(Rule { name, check, allow_ticks })
    }

    /// The rule as JSON, which [`Rule::from_json`] reads back.
    pub fn to_json(&self) -> Json {
        let mut out = match &self.check {
            Check::Field { with, condition } => {
                let mut out = condition.to_json();
                out["check"] = json!("field");
                out["with"] = json!(with);
                out
            }
            Check::Finite => json!({"check": "finite"}),
            Check::ParentsExist => json!({"check": "parents_exist"}),
            Check::InsideWorld { limit } => json!({"check": "inside_world", "limit": limit}),
            Check::Speed { max } => json!({"check": "speed", "max": max}),
            Check::NoErrors { system: None } => json!({"check": "no_errors"}),
            Check::NoErrors { system: Some(system) } => json!({"check": "no_errors", "system": system}),
        };
        out["name"] = json!(self.name);
        out["allow_ticks"] = json!(self.allow_ticks);
        out
    }

    /// The entities that break the rule now, with what was found.
    fn broken(&self, world: &World, before: &Before) -> Result<Vec<(StableId, String)>> {
        let mut broken = Vec::new();
        let show = |path: &str, value: &Value| format!("{path} = {}", to_json(&Raw::from(value)));
        match &self.check {
            Check::Field { with, condition } => {
                let mut names: Vec<&str> = with.iter().map(String::as_str).collect();
                names.push(&condition.field.component);
                let take: BTreeSet<StableId> = world.ids_with(&names)?.into_iter().collect();
                for (id, value) in condition.field.column(world)? {
                    if take.contains(&id) && !condition.holds(&value) {
                        broken.push((id, show(&condition.field.to_string(), &value)));
                    }
                }
            }
            Check::Finite => {
                fn finite(value: &Value) -> bool {
                    match value {
                        Value::List(items) => items.iter().all(finite),
                        other => other.as_f64().is_none_or(f64::is_finite),
                    }
                }
                let registry = world.registry();
                for (name, _) in world.memory() {
                    let info = registry.info(registry.named(name)?);
                    for field in info.fields {
                        for (id, value) in world.column_values(name, field.name)? {
                            if !finite(&value) {
                                broken.push((id, show(&format!("{name}.{}", field.name), &value)));
                            }
                        }
                    }
                }
            }
            Check::ParentsExist => {
                if world.registry().named("Parent").is_ok() {
                    for (id, value) in world.column_values("Parent", "entity")? {
                        if let Value::Id(parent) = value
                            && !parent.is_none()
                            && world.entity(parent).is_none()
                        {
                            broken.push((id, format!("Parent.entity = {parent}, which does not exist")));
                        }
                    }
                }
            }
            Check::InsideWorld { limit } => {
                for (id, position) in positions(world)? {
                    if position.iter().any(|p| p.is_nan() || p.abs() > *limit) {
                        broken.push((id, format!("GlobalTransform.position = {position:?}, outside {limit} m")));
                    }
                }
            }
            Check::Speed { max } => {
                let now = positions(world)?;
                let rate = f64::from(world.clock().rate());
                for (id, position) in &now {
                    let Some(before) = before.0.get(id) else { continue };
                    let square: f64 = (0..3).map(|i| (position[i] - before[i]) * (position[i] - before[i])).sum();
                    let speed = square.sqrt() * rate;
                    if speed > *max {
                        broken.push((*id, format!("speed = {speed:.3} m/s, over {max}")));
                    }
                }
            }
            Check::NoErrors { system } => {
                let last = world.clock().tick().0.saturating_sub(1);
                let watched = |name: &str| system.as_deref().is_none_or(|s| s == name);
                let lines = world.logs().lines().rev().take_while(|l| l.tick.0 >= last);
                for line in lines.filter(|l| l.level == Level::Error && watched(&l.system)) {
                    // A line about no entity counts against the entity 0.
                    let id = line.entity.unwrap_or_default();
                    broken.push((id, format!("{}: {}", line.system, line.message)));
                }
                broken.reverse();
            }
        }
        // Each entity once, with the first thing found.
        broken.sort_by_key(|b| b.0);
        broken.dedup_by_key(|b| b.0);
        Ok(broken)
    }
}

/// Places in the world. `Transform` is relative to the parent, and jumps when that changes.
fn positions(world: &World) -> Result<BTreeMap<StableId, [f64; 3]>> {
    if world.registry().named("GlobalTransform").is_err() {
        return Ok(BTreeMap::new());
    }
    let all = world.column_values("GlobalTransform", "position")?;
    Ok(all
        .into_iter()
        .filter_map(|(id, value)| match value {
            Value::List(items) if items.len() == 3 => {
                Some((id, [items[0].as_f64()?, items[1].as_f64()?, items[2].as_f64()?]))
            }
            _ => None,
        })
        .collect())
}

/// Checks every rule after a tick.
pub(crate) fn check(
    rules: &[Rule],
    world: &World,
    before: &Before,
    memory: &mut Memory,
    tick: u64,
) -> Result<Vec<Failure>> {
    let mut failures = Vec::new();
    let mut failing = BTreeMap::new();
    for rule in rules {
        // A rule that can no longer be read, such as one on a field that new code renamed,
        // fails like any other: the tick has run and stays run.
        let broken = rule
            .broken(world, before)
            .unwrap_or_else(|e| vec![(StableId::default(), format!("{}: {}; {}", e.code(), e.message(), e.fix()))]);
        for (entity, found) in broken {
            let key = (rule.name.clone(), entity);
            let ticks = memory.failing.get(&key).copied().unwrap_or(0) + 1;
            failing.insert(key, ticks);
            if ticks == rule.allow_ticks + 1 {
                failures.push(Failure { rule: rule.name.clone(), tick, entity, found });
            }
        }
    }
    memory.failing = failing;
    Ok(failures)
}

/// Takes the positions before a tick, so that a speed rule measures only the simulation's own
/// movement, not an edit from outside.
pub(crate) fn before(rules: &[Rule], world: &World) -> Result<Before> {
    let needed = rules.iter().any(|r| matches!(r.check, Check::Speed { .. }));
    Ok(Before(if needed { positions(world)? } else { BTreeMap::new() }))
}

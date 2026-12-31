//! Asking the World questions: which entities, and what they hold.

use crate::value::{field_of, from_json, id_of, to_json};
use serde_json::{Value as Json, json};
use std::collections::BTreeSet;
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::{FieldKind, Value, World};
use valkyrie_scene::{Raw, value_of};

/// `Component.field`, or one item of an array field: `Transform.position[1]`.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct FieldPath {
    /// The component.
    pub component: String,
    /// The field.
    pub field: String,
    /// Which item of an array or list, counted from 0.
    pub item: Option<usize>,
}

impl std::fmt::Display for FieldPath {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}.{}", self.component, self.field)?;
        self.item.map_or(Ok(()), |i| write!(f, "[{i}]"))
    }
}

impl FieldPath {
    /// Reads a path and checks it against the components; also gives the type it names.
    pub(crate) fn parse(world: &World, text: &str) -> Result<(FieldPath, FieldKind)> {
        let bad = |fix: &str| Error::new("api.bad_field", format!("`{text}` is not a field"), fix);
        let (key, item) = match text.strip_suffix(']').and_then(|t| t.split_once('[')) {
            Some((key, index)) => (key, Some(index.parse::<usize>().map_err(|_| bad("give a number in [ ]"))?)),
            None => (text, None),
        };
        let (component, field, mut kind) = field_of(world, key)?;
        if let Some(index) = item {
            kind = match kind {
                FieldKind::Array(item, n) if index < n => *item,
                FieldKind::List(item) => *item,
                _ => return Err(bad("that field has no such item")),
            };
        }
        Ok((FieldPath { component: component.into(), field: field.into(), item }, kind))
    }

    fn of(&self, value: Value) -> Option<Value> {
        match (self.item, value) {
            (None, value) => Some(value),
            (Some(i), Value::List(mut items)) if i < items.len() => Some(items.swap_remove(i)),
            _ => None,
        }
    }

    /// The value in every entity that has it, in ID order.
    pub(crate) fn column(&self, world: &World) -> Result<Vec<(StableId, Value)>> {
        let all = world.column_values(&self.component, &self.field)?;
        Ok(all.into_iter().filter_map(|(id, v)| Some((id, self.of(v)?))).collect())
    }
}

/// How a value is compared with another.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Compare {
    /// Less than.
    Lt,
    /// At most.
    Le,
    /// Greater than.
    Gt,
    /// At least.
    Ge,
    /// The same.
    Eq,
    /// Not the same.
    Ne,
}

impl Compare {
    const ALL: [(Compare, &'static str); 6] = [
        (Compare::Lt, "<"),
        (Compare::Le, "<="),
        (Compare::Gt, ">"),
        (Compare::Ge, ">="),
        (Compare::Eq, "=="),
        (Compare::Ne, "!="),
    ];
}

/// One test of a field, such as `Transform.position[1] >= 0`.
#[derive(Clone, PartialEq, Debug)]
pub struct Condition {
    /// The field.
    pub field: FieldPath,
    /// The comparison.
    pub compare: Compare,
    /// What it is compared with.
    pub value: Raw,
    kind: FieldKind,
}

impl Condition {
    /// Reads `{"field": ..., "compare": ..., "value": ...}`.
    ///
    /// ```
    /// use valkyrie_control::Condition;
    /// use valkyrie_ecs::World;
    ///
    /// let mut world = World::new(1);
    /// valkyrie_scene::register(&mut world)?;
    /// let json = serde_json::json!({"field": "Transform.position[1]", "compare": ">=", "value": 0});
    /// assert_eq!(Condition::from_json(&world, &json)?.field.item, Some(1));
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn from_json(world: &World, json: &Json) -> Result<Condition> {
        let fix = "give {\"field\": \"Component.field\", \"compare\": \">=\", \"value\": 0}";
        let bad = || Error::new("api.bad_condition", format!("{json} is not a condition"), fix);
        let map = json.as_object().ok_or_else(bad)?;
        if map.keys().any(|k| !["field", "compare", "value"].contains(&k.as_str())) {
            return Err(bad());
        }
        let text = map.get("field").and_then(Json::as_str).ok_or_else(bad)?;
        let (field, kind) = FieldPath::parse(world, text)?;
        let compare = map.get("compare").and_then(Json::as_str).ok_or_else(bad)?;
        let compare = Compare::ALL.iter().find(|c| c.1 == compare).ok_or_else(bad)?.0;
        let value = from_json(map.get("value").ok_or_else(bad)?, kind)?;
        let ordered = !matches!(compare, Compare::Eq | Compare::Ne);
        if ordered && value_of(&value, kind).and_then(|v| v.as_f64()).is_none() {
            return Err(Error::new(
                "api.bad_condition",
                format!("`{text}` is not a number"),
                "compare it with == or !=",
            ));
        }
        Ok(Condition { field, compare, value, kind })
    }

    /// The condition as JSON.
    pub fn to_json(&self) -> Json {
        let compare = Compare::ALL.iter().find(|c| c.0 == self.compare).map_or("==", |c| c.1);
        json!({"field": self.field.to_string(), "compare": compare, "value": to_json(&self.value)})
    }

    /// Whether a value of the field passes.
    pub(crate) fn holds(&self, value: &Value) -> bool {
        match self.compare {
            Compare::Eq => Raw::from(value) == self.value,
            Compare::Ne => Raw::from(value) != self.value,
            compare => {
                let (Some(a), Some(b)) = (value.as_f64(), value_of(&self.value, self.kind).and_then(|v| v.as_f64()))
                else {
                    return false;
                };
                match compare {
                    Compare::Lt => a < b,
                    Compare::Le => a <= b,
                    Compare::Gt => a > b,
                    _ => a >= b,
                }
            }
        }
    }
}

/// Which entities to take and what to show of them.
#[derive(Default, Debug)]
pub(crate) struct Select {
    pub with: Vec<String>,
    pub without: Vec<String>,
    pub filter: Vec<Condition>,
    pub fields: Vec<FieldPath>,
}

fn strings(json: Option<&Json>, what: &str) -> Result<Vec<String>> {
    let Some(json) = json else { return Ok(Vec::new()) };
    let fix = format!("give `{what}` as a list of strings");
    let bad = || Error::new("api.bad_argument", format!("`{what}` is not a list of strings"), fix.clone());
    json.as_array().ok_or_else(bad)?.iter().map(|j| j.as_str().map(String::from).ok_or_else(bad)).collect()
}

impl Select {
    /// Reads `with`, `without`, `where`, `fields` and `ids` from a tool's arguments.
    pub fn from_json(world: &World, args: &Json) -> Result<(Select, Option<BTreeSet<StableId>>)> {
        let mut select = Select { with: strings(args.get("with"), "with")?, ..Select::default() };
        select.without = strings(args.get("without"), "without")?;
        if let Some(list) = args.get("where") {
            let bad = || Error::new("api.bad_argument", "`where` is not a list", "give a list of conditions");
            for condition in list.as_array().ok_or_else(bad)? {
                select.filter.push(Condition::from_json(world, condition)?);
            }
        }
        for field in strings(args.get("fields"), "fields")? {
            // A component alone stands for all its fields.
            match world.registry().named(&field) {
                Ok(id) => {
                    for each in world.registry().info(id).fields {
                        select.fields.push(FieldPath::parse(world, &format!("{field}.{}", each.name))?.0);
                    }
                }
                Err(_) => select.fields.push(FieldPath::parse(world, &field)?.0),
            }
        }
        let ids = match args.get("ids") {
            None => None,
            Some(_) => Some(strings(args.get("ids"), "ids")?.iter().map(|s| id_of(s)).collect::<Result<_>>()?),
        };
        Ok((select, ids))
    }

    /// The matching entities in ID order, each with the asked fields it has.
    pub fn run(&self, world: &World, ids: Option<&BTreeSet<StableId>>) -> Result<Vec<(StableId, Vec<(String, Json)>)>> {
        let mut with: Vec<&str> = self.with.iter().map(String::as_str).collect();
        with.extend(self.filter.iter().map(|c| c.field.component.as_str()));
        let mut matched = world.ids_with(&with)?;
        if let Some(ids) = ids {
            matched.retain(|id| ids.contains(id));
        }
        for component in &self.without {
            let out: BTreeSet<StableId> = world.ids_with(&[component])?.into_iter().collect();
            matched.retain(|id| !out.contains(id));
        }
        for condition in &self.filter {
            let pass: BTreeSet<StableId> = condition
                .field
                .column(world)?
                .into_iter()
                .filter(|(_, v)| condition.holds(v))
                .map(|(id, _)| id)
                .collect();
            matched.retain(|id| pass.contains(id));
        }
        let rows = matched.into_iter().map(|id| {
            let entity = world.entity(id).expect("just listed");
            let values = self.fields.iter().filter_map(|path| {
                let value = world.field(entity, &path.component, &path.field).ok()?;
                Some((path.to_string(), to_json(&Raw::from(&path.of(value)?))))
            });
            (id, values.collect())
        });
        Ok(rows.collect())
    }
}

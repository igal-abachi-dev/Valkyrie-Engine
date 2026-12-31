//! Values between JSON and the written `.valk` form. The type of the field decides how a JSON
//! value is read, so that nothing is guessed.

use serde_json::{Number, Value as Json};
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::{FieldKind, World};
use valkyrie_scene::{Raw, value_of};

fn wrong(json: &Json, kind: FieldKind) -> Error {
    let fix = match kind {
        FieldKind::Bool => "give true or false".to_string(),
        FieldKind::Text => "give a string".to_string(),
        FieldKind::Id => "give an entity ID as a string of 16 hex digits".to_string(),
        FieldKind::F32 | FieldKind::F64 => "give a number, or \"inf\", \"-inf\" or \"NaN\"".to_string(),
        FieldKind::Array(_, n) => format!("give a list of {n} values"),
        FieldKind::List(_) => "give a list".to_string(),
        _ => format!("give a whole number that fits {kind:?}"),
    };
    Error::new("api.wrong_type", format!("{json} does not fit a field of type {kind:?}"), fix)
}

fn read(json: &Json, kind: FieldKind) -> Option<Raw> {
    Some(match (json, kind) {
        (Json::Bool(b), FieldKind::Bool) => Raw::Word(b.to_string()),
        (Json::Number(n), _) => Raw::Word(n.to_string()),
        (Json::String(s), FieldKind::F32 | FieldKind::F64) => Raw::Word(s.clone()),
        (Json::String(s), FieldKind::Text) => Raw::Text(s.clone()),
        (Json::String(s), FieldKind::Id) => Raw::Id(id_of(s).ok()?),
        (Json::Array(items), FieldKind::Array(item, _) | FieldKind::List(item)) => {
            Raw::List(items.iter().map(|j| read(j, *item)).collect::<Option<_>>()?)
        }
        _ => return None,
    })
}

/// Reads a JSON value as a field of this type.
pub(crate) fn from_json(json: &Json, kind: FieldKind) -> Result<Raw> {
    let raw = read(json, kind).ok_or_else(|| wrong(json, kind))?;
    // Goes through the value so that `1` and `1.0` of a float are written alike.
    value_of(&raw, kind).map(|v| Raw::from(&v)).ok_or_else(|| wrong(json, kind))
}

/// A written value as JSON.
pub(crate) fn to_json(raw: &Raw) -> Json {
    match raw {
        Raw::Word(w) if w == "true" => Json::Bool(true),
        Raw::Word(w) if w == "false" => Json::Bool(false),
        Raw::Word(w) => {
            if let Ok(n) = w.parse::<u64>() {
                Json::from(n)
            } else if let Ok(n) = w.parse::<i64>()
                // `-0` is a fraction; as a whole number it would lose its sign.
                && n != 0
            {
                Json::from(n)
            } else {
                let finite = w.parse::<f64>().ok().and_then(Number::from_f64);
                finite.map_or_else(|| Json::String(w.clone()), Json::Number)
            }
        }
        Raw::Text(t) => Json::String(t.clone()),
        Raw::Id(id) => Json::String(id.to_string()),
        Raw::List(items) => Json::Array(items.iter().map(to_json).collect()),
    }
}

/// An entity ID as it is written, with or without `@`.
pub(crate) fn id_of(text: &str) -> Result<StableId> {
    text.strip_prefix('@').unwrap_or(text).parse().map_err(|_| {
        Error::new("api.bad_id", format!("`{text}` is not an entity ID"), "give 16 hex digits, as query shows them")
    })
}

/// The type of `Component.field`, with the component and the field apart.
pub(crate) fn field_of<'a>(world: &World, key: &'a str) -> Result<(&'a str, &'a str, FieldKind)> {
    let Some((component, field)) = key.split_once('.') else {
        let registry = world.registry();
        let example = registry.named(key).ok().and_then(|id| {
            let info = registry.info(id);
            info.fields.first().map(|f| format!("{key}.{}", f.name))
        });
        let fix = match example {
            Some(example) => format!("name a field of it, such as {example}"),
            None => "write the component and the field, such as Transform.position".into(),
        };
        return Err(Error::new("api.bad_field", format!("`{key}` is not a field"), fix));
    };
    let info = world.registry().info(world.registry().named(component)?);
    let kind = info.fields[info.field_index(field)?].kind;
    Ok((component, field, kind))
}

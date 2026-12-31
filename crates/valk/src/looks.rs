//! Look recipes: the light, colour, lens and camera of a mood, applied by `call look` and then
//! changed with `set` like any other values. The recipes are data, in `looks.json`; what each
//! takes after is in `docs/looks.md`.

use serde_json::{Map, Value as Json};
use std::collections::BTreeMap;
use valkyrie_control::{Command, Values};
use valkyrie_ecs::{StableId, Value, World};
use valkyrie_scene::{Raw, describe};

const RECIPES: &str = include_str!("looks.json");

/// The entity a recipe writes the sky, grade and lens to, when the scene has none of its own.
/// The IDs after it are used when it holds a grade with a reach.
const LOOK: u64 = 0x6c6f_6f6b_0000_0001;

fn recipes() -> Map<String, Json> {
    serde_json::from_str(RECIPES).expect("our own file, read by a test")
}

fn values(part: &Json) -> Values {
    let fields = part.as_object().into_iter().flatten();
    fields.map(|(name, value)| (name.clone(), value.to_string().parse::<Raw>().expect("JSON of a value"))).collect()
}

/// Every entity that has the component, with one of its fields, lowest ID first.
fn holders(world: &World, component: &str, field: &str) -> valkyrie_core::Result<Vec<(StableId, Value)>> {
    if world.registry().named(component).is_err() {
        return Ok(Vec::new());
    }
    let mut all = world.column_values(component, field)?;
    all.sort_by_key(|(id, _)| *id);
    Ok(all)
}

/// The commands that give the World the look named `recipe`.
///
/// The sky (`Daylight`), the grade that holds everywhere and the `Lens` are replaced as wholes,
/// so that nothing of an earlier look stays; how long a day takes is kept, and grades with a
/// reach are left alone. Every `FollowCamera`
/// takes the recipe's rig, and lamps named `key`, `fill` or `accent` take its colours, as does
/// their own glow if they have one.
pub fn look(world: &World, args: &Values) -> valkyrie_core::Result<Vec<Command>> {
    let name = match args.get("recipe") {
        Some(Raw::Word(word) | Raw::Text(word)) => word.as_str(),
        _ => "",
    };
    let all = recipes();
    let Some(recipe) = all.get(name) else {
        let known = all.keys().map(String::as_str).collect::<Vec<_>>().join(", ");
        let message = format!("there is no look `{name}`");
        return Err(valkyrie_core::Error::new("api.bad_argument", message, format!("use one of: {known}")));
    };
    let look = StableId::new(LOOK);

    let sky = holders(world, "Daylight", "day_minutes")?.into_iter().next();
    let lens = holders(world, "Lens", "exposure")?.into_iter().next();
    // Grades that hold everywhere are laid on in the order of their IDs, each wholly over the one
    // before: the last is written and the others are taken away. One with a reach is a place's own.
    let grades = holders(world, "Grade", "reach")?;
    let mut everywhere: Vec<StableId> =
        grades.iter().filter(|(_, reach)| reach.as_f64() == Some(0.0)).map(|(id, _)| *id).collect();
    // Without one, the look entity, or the next that has no grade of its own.
    let spare = (LOOK..).map(StableId::new).find(|id| grades.iter().all(|(held, _)| held != id)).unwrap_or(look);
    let parts = [
        ("Daylight", sky.as_ref().map_or(look, |(id, _)| *id)),
        ("Grade", everywhere.pop().unwrap_or(spare)),
        ("Lens", lens.map_or(look, |(id, _)| id)),
    ];

    let mut commands = Vec::new();
    let mut made = Vec::new();
    for (_, id) in parts {
        if world.entity(id).is_none() && !made.contains(&id) {
            let label = Values::from([("name".to_string(), Raw::Text("look".to_string()))]);
            commands.push(Command::Spawn { id: Some(id), components: BTreeMap::from([("Name".to_string(), label)]) });
            made.push(id);
        }
    }
    for (component, id) in parts {
        let mut fields = values(&recipe[component]);
        if component == "Daylight"
            && let Some(minutes) = sky.as_ref().and_then(|(_, minutes)| minutes.as_f64())
        {
            fields.insert("day_minutes".to_string(), Raw::Word(minutes.to_string()));
        }
        let there = describe(world, id).is_ok_and(|d| d.lines.iter().any(|(key, _)| has(key, component)));
        if there {
            commands.push(Command::Remove { id, component: component.to_string() });
        }
        commands.push(Command::Add { id, component: component.to_string(), values: fields });
    }
    for id in everywhere {
        commands.push(Command::Remove { id, component: "Grade".to_string() });
    }

    for (id, _) in holders(world, "FollowCamera", "distance")? {
        for (field, value) in values(&recipe["camera"]) {
            commands.push(Command::Set { id, field: format!("FollowCamera.{field}"), value, expect: None });
        }
    }

    let lamps = values(&recipe["lamps"]);
    let glows: BTreeMap<StableId, f32> =
        holders(world, "Material", "glow")?.into_iter().map(|(id, glow)| (id, brightest(&glow))).collect();
    for (id, _) in holders(world, "Light", "strength")? {
        let lines = describe(world, id)?.lines;
        let named = lines.iter().find(|(key, _)| key.as_str() == "Name.name");
        let colour = match named.and_then(|(_, line)| line.value.as_ref()) {
            Some(Raw::Text(role)) => lamps.get(role),
            _ => None,
        };
        if let Some(value) = colour {
            commands.push(Command::Set { id, field: "Light.colour".to_string(), value: value.clone(), expect: None });
            // A lamp that is itself seen glowing keeps how bright it glows, in the new colour.
            let glow = glows.get(&id).copied().unwrap_or(0.0);
            let parts: Vec<f32> = serde_json::from_str(&value.to_string()).expect("a recipe's colour");
            let strongest = parts.iter().copied().fold(0.0, f32::max);
            if glow > 0.0 && strongest > 0.0 {
                // The hue only: its brightest part stays as bright as before, look after look.
                let tinted = Json::from(parts.iter().map(|part| part / strongest * glow).collect::<Vec<f32>>());
                let tinted = tinted.to_string();
                let value = tinted.parse::<Raw>().expect("JSON of a value");
                commands.push(Command::Set { id, field: "Material.glow".to_string(), value, expect: None });
            }
        }
    }
    Ok(commands)
}

/// The largest of a colour's three numbers.
fn brightest(colour: &Value) -> f32 {
    let Value::List(parts) = colour else { return 0.0 };
    parts.iter().filter_map(Value::as_f64).fold(0.0, f64::max) as f32
}

/// Whether a line of a description is of the component.
fn has(key: &str, component: &str) -> bool {
    key == component || key.strip_prefix(component).is_some_and(|rest| rest.starts_with('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A recipe with a field missing or misspelt would leave part of the mood out.
    #[test]
    fn every_recipe_states_the_same_parts() {
        let all = recipes();
        assert_eq!(all.len(), 9);
        for (name, recipe) in &all {
            let parts: Vec<&str> = recipe.as_object().expect("an object").keys().map(String::as_str).collect();
            assert_eq!(parts, ["Daylight", "Grade", "Lens", "camera", "lamps", "purpose"], "{name}");
            let lamps: Vec<&str> = recipe["lamps"].as_object().expect("lamps").keys().map(String::as_str).collect();
            assert_eq!(lamps, ["accent", "fill", "key"], "{name}");
            let camera = recipe["camera"].as_object().expect("a camera");
            assert_eq!(camera.len(), 6, "{name}");
        }
    }
}

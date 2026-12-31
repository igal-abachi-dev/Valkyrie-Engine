//! Carries a command out on a World and says what changed, in the same terms as a difference
//! between two scenes. Undo is the same changes turned round.

use crate::command::{Action, Command, Values};
use valkyrie_core::{Error, IdSource, Result, StableId};
use valkyrie_ecs::{EntityData, Value, World};
use valkyrie_engine::{Input, Tuning};
use valkyrie_scene::{Block, Change, Path, Raw, describe, value_of};

fn no_engine() -> Error {
    Error::new("api.no_engine_state", "this World has no controls or tuned values", "run it in an engine")
}

/// Components that only the engine writes.
const COMPUTED: [&str; 2] = ["GlobalTransform", "PrefabOrigin"];

fn writable(component: &str) -> Result<()> {
    if COMPUTED.contains(&component) {
        let fix = "change Transform or Parent instead";
        let message = format!("`{component}` is written by the engine only");
        return Err(Error::new("api.computed_component", message, fix));
    }
    Ok(())
}

fn entity(world: &World, id: StableId) -> Result<valkyrie_ecs::Entity> {
    world.entity(id).ok_or_else(|| {
        let fix = "find the entities that exist with query";
        Error::new("api.no_entity", format!("there is no entity {id}"), fix).with_entity(id)
    })
}

fn line(at: StableId, key: &str, before: Option<Option<Raw>>, after: Option<Option<Raw>>) -> Change {
    Change::Line { at: Path::of(at), key: key.to_string(), before, after }
}

fn component_of(key: &str) -> &str {
    key.split_once('.').map_or(key, |(component, _)| component)
}

/// The lines one component of an entity has.
fn lines_of(world: &World, id: StableId, component: &str) -> Result<Vec<(String, Option<Raw>)>> {
    let block = describe(world, id)?;
    Ok(block.lines.into_iter().filter(|(k, _)| component_of(k) == component).map(|(k, l)| (k, l.value)).collect())
}

fn typed(world: &World, component: &str, field: &str, raw: &Raw) -> Result<Value> {
    let info = world.registry().info(world.registry().named(component)?);
    let kind = info.fields[info.field_index(field)?].kind;
    value_of(raw, kind).ok_or_else(|| {
        let fix = format!("give a value of type {kind:?}");
        Error::new("api.wrong_type", format!("{raw} does not fit `{component}.{field}`"), fix)
    })
}

fn set(world: &mut World, id: StableId, component: &str, field: &str, raw: &Raw) -> Result<()> {
    let value = typed(world, component, field, raw)?;
    let entity = entity(world, id)?;
    world.set_field(entity, component, field, &value)
}

/// Creates an entity from the lines of a block.
fn spawn(world: &mut World, id: StableId, block: &Block) -> Result<()> {
    let mut data = EntityData::default();
    for (key, line) in &block.lines {
        match (key.split_once('.'), &line.value) {
            (Some((component, field)), Some(raw)) => {
                let value = typed(world, component, field, raw)?;
                world.set_data(&mut data, component, Some((field, &value)))?;
            }
            _ => world.set_data(&mut data, key, None)?,
        }
    }
    world.spawn_data(id, &data).map(drop)
}

fn children(world: &World, id: StableId) -> Result<Vec<StableId>> {
    let parents = world.column_values("Parent", "entity")?;
    Ok(parents.into_iter().filter(|(_, p)| *p == Value::Id(id)).map(|(child, _)| child).collect())
}

/// What a command turned into: the plain commands that repeat it, and what changed.
#[derive(Default)]
pub(crate) struct Done {
    pub commands: Vec<Command>,
    pub changes: Vec<Change>,
}

/// Carries out one command. When it fails, the World is as it was.
pub(crate) fn apply(world: &mut World, ids: &mut IdSource, actions: &[Action], command: &Command) -> Result<Done> {
    let mut command = command.clone();
    let mut changes = Vec::new();
    match &mut command {
        Command::Call { name, args } => return call(world, ids, actions, name, args),
        // Controls and tuned values are not part of the scene, so there is no change to take
        // back with `undo`.
        Command::Input { action, value } => {
            world.resource_mut::<Input>().ok_or_else(no_engine)?.set(action, *value)?;
        }
        Command::Tune { name, value } => {
            world.resource_mut::<Tuning>().ok_or_else(no_engine)?.set(name, *value)?;
        }
        Command::Spawn { id, components } => {
            let mut block = Block::default();
            for (component, values) in components.iter() {
                writable(component)?;
                world.registry().named(component)?;
                let info = world.registry().info(world.registry().named(component)?);
                if info.fields.is_empty() {
                    block.set(component, None);
                }
                // Every field, so that a component with all defaults is still added.
                let mut scratch = World::new(0);
                for (index, field) in info.fields.iter().enumerate() {
                    let raw = match values.get(field.name) {
                        Some(raw) => raw.clone(),
                        None => match info.default_value(index, scratch.stores_mut()) {
                            Some(value) => Raw::from(&value),
                            None => continue,
                        },
                    };
                    block.set(&format!("{component}.{}", field.name), Some(raw));
                }
                if let Some(unknown) = values.keys().find(|k| info.fields.iter().all(|f| f.name != k.as_str())) {
                    info.field_index(unknown)?;
                }
            }
            let chosen = match *id {
                Some(id) => id,
                None => loop {
                    let next = ids.next_id();
                    if world.entity(next).is_none() {
                        break next;
                    }
                },
            };
            spawn(world, chosen, &block)?;
            *id = Some(chosen);
            changes.push(Change::Add(Path::of(chosen), describe(world, chosen)?));
        }
        Command::Despawn { id } => {
            let target = entity(world, *id)?;
            if let Some(first) = children(world, *id)?.first() {
                let fix = "despawn or reparent the children first";
                let message = format!("{id} is the parent of {first}");
                return Err(Error::new("api.has_children", message, fix).with_entity(*id));
            }
            changes.push(Change::Remove(Path::of(*id), describe(world, *id)?));
            world.despawn(target);
        }
        Command::Set { id, field, value, expect } => {
            let (component, name) = field.split_once('.').unwrap_or((field, ""));
            writable(component)?;
            let target = entity(world, *id)?;
            let before = Raw::from(&world.field(target, component, name)?);
            if let Some(expect) = expect {
                let expected = Raw::from(&typed(world, component, name, expect)?);
                if expected != before {
                    let message = format!("{field} is {before}, not {expected} as expected");
                    let fix = "read the current value and decide again";
                    return Err(Error::new("api.stale", message, fix).with_entity(*id));
                }
            }
            set(world, *id, component, name, value)?;
            let after = Raw::from(&world.field(target, component, name)?);
            if after != before {
                changes.push(line(*id, field, Some(Some(before)), Some(Some(after))));
            }
        }
        Command::Add { id, component, values } => {
            writable(component)?;
            let target = entity(world, *id)?;
            if !world.add_named(target, component)? {
                let message = format!("the entity already has `{component}`");
                let fix = "write its fields with set";
                return Err(Error::new("api.already_there", message, fix).with_entity(*id));
            }
            if let Err(error) = values.iter().try_for_each(|(field, raw)| set(world, *id, component, field, raw)) {
                world.remove_named(target, component)?;
                return Err(error);
            }
            for (key, value) in lines_of(world, *id, component)? {
                changes.push(line(*id, &key, None, Some(value)));
            }
        }
        Command::Remove { id, component } => {
            writable(component)?;
            let target = entity(world, *id)?;
            let before = lines_of(world, *id, component)?;
            if !world.remove_named(target, component)? {
                let message = format!("the entity has no `{component}`");
                return Err(Error::new("api.not_there", message, "see its components with get").with_entity(*id));
            }
            changes.extend(before.into_iter().map(|(key, value)| line(*id, &key, Some(value), None)));
        }
        Command::Reparent { id, parent } => {
            let target = entity(world, *id)?;
            let before = lines_of(world, *id, "Parent")?.pop().map(|l| l.1);
            match parent {
                None => {
                    world.remove_named(target, "Parent")?;
                    if let Some(before) = before {
                        changes.push(line(*id, "Parent.entity", Some(before), None));
                    }
                }
                Some(parent) => {
                    let mut above = Some(*parent);
                    let mut seen = 0;
                    while let Some(at) = above {
                        if at == *id {
                            let message = format!("{parent} is already below {id}");
                            let fix = "choose a parent outside its subtree";
                            return Err(Error::new("api.parent_loop", message, fix).with_entity(*id));
                        }
                        let found = entity(world, at)?;
                        above = match world.field(found, "Parent", "entity") {
                            Ok(Value::Id(next)) if !next.is_none() => Some(next),
                            _ => None,
                        };
                        seen += 1;
                        if seen > world.len() {
                            break;
                        }
                    }
                    world.add_named(target, "Parent")?;
                    world.set_field(target, "Parent", "entity", &Value::Id(*parent))?;
                    let after = Some(Raw::Id(*parent));
                    if before.as_ref() != Some(&after) {
                        changes.push(line(*id, "Parent.entity", before, Some(after)));
                    }
                }
            }
        }
    }
    Ok(Done { commands: vec![command], changes })
}

fn call(world: &mut World, ids: &mut IdSource, actions: &[Action], name: &str, args: &Values) -> Result<Done> {
    let action = actions.iter().find(|a| a.name == name).ok_or_else(|| {
        Error::new("api.no_such_action", format!("there is no action `{name}`"), "see the game's actions")
    })?;
    let mut done = Done::default();
    for command in (action.run)(world, args)? {
        let step = match &command {
            Command::Call { .. } => Err(Error::new(
                "api.nested_call",
                format!("the action `{name}` calls another action"),
                "an action answers with plain commands only",
            )),
            _ => apply(world, ids, actions, &command),
        };
        match step {
            Ok(step) => {
                done.commands.extend(step.commands);
                done.changes.extend(step.changes);
            }
            Err(error) => {
                revert(world, &done.changes)?;
                return Err(error);
            }
        }
    }
    Ok(done)
}

/// The changes that take these back, in the order they happen.
pub(crate) fn inverse(changes: &[Change]) -> Vec<Change> {
    let back = |change: &Change| match change.clone() {
        Change::Add(path, block) => Change::Remove(path, block),
        Change::Remove(path, block) => Change::Add(path, block),
        Change::Line { at, key, before, after } => Change::Line { at, key, before: after, after: before },
        version @ Change::Version { .. } => version,
    };
    changes.iter().rev().map(back).collect()
}

/// Makes the changes again, after they were reverted.
pub(crate) fn redo(world: &mut World, changes: &[Change]) -> Result<()> {
    changes.iter().try_for_each(|change| play(world, change, false))
}

/// Takes the changes back, newest first.
pub(crate) fn revert(world: &mut World, changes: &[Change]) -> Result<()> {
    changes.iter().rev().try_for_each(|change| play(world, change, true))
}

fn play(world: &mut World, change: &Change, back: bool) -> Result<()> {
    match change {
        Change::Add(Path(path), block) | Change::Remove(Path(path), block) => {
            let id = path[0];
            if matches!(change, Change::Add(..)) != back {
                spawn(world, id, block)
            } else {
                let target = entity(world, id)?;
                world.despawn(target);
                Ok(())
            }
        }
        Change::Line { at: Path(path), key, before, after } => {
            let id = path[0];
            let target = entity(world, id)?;
            let component = component_of(key);
            match if back { before } else { after } {
                None => world.remove_named(target, component).map(drop),
                Some(value) => {
                    world.add_named(target, component)?;
                    match (key.split_once('.'), value) {
                        (Some((component, field)), Some(raw)) => set(world, id, component, field, raw),
                        _ => Ok(()),
                    }
                }
            }
        }
        Change::Version { .. } => Ok(()),
    }
}

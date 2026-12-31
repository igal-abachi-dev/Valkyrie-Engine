//! Loading a scene into a World and saving a World as a scene.

use crate::document::{Block, Document, Line, PREFAB, Path, Raw};
use crate::prefab::{Part, Prefabs, component_of, expand, missing_part, remap};
use crate::transform::GlobalTransform;
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Result, StableId};
use valkyrie_ecs::{Component, EntityData, FieldKind, Text, Value, World};

/// Marks an entity that came from a prefab, so that saving writes only what differs.
#[derive(Component, Clone, Copy, Default, Debug)]
pub struct PrefabOrigin {
    /// The prefab's path.
    pub prefab: Text,
    /// The ID of the copy, which is the root's ID.
    pub copy: StableId,
    /// The entity's ID inside the prefab.
    pub inner: StableId,
    /// The keys the copy itself writes, separated by spaces. They stay overrides when their
    /// value happens to equal the prefab's.
    pub overridden: Text,
}

/// The block of one component's values as an upgrade sees them: field name to value, without
/// the component name.
pub type Fields = BTreeMap<String, Raw>;

type Upgrade = Box<dyn Fn(&mut Fields) + Send + Sync>;

/// Functions that bring a component's data from one version to the next. A file says which
/// version it was written with in a `use` line.
///
/// ```
/// use valkyrie_scene::{Raw, Upgrades};
///
/// let mut upgrades = Upgrades::default();
/// // Version 1 called the field `weight`.
/// upgrades.add("Body", 1, |fields| {
///     if let Some(value) = fields.remove("weight") {
///         fields.insert("mass".into(), value);
///     }
/// });
/// ```
#[derive(Default)]
pub struct Upgrades {
    steps: BTreeMap<(String, u32), Upgrade>,
}

impl Upgrades {
    /// Adds the step from version `from` to `from + 1` of a component.
    pub fn add(&mut self, component: &str, from: u32, step: impl Fn(&mut Fields) + Send + Sync + 'static) {
        self.steps.insert((component.to_string(), from), Box::new(step));
    }

    fn upgrade(&self, block: &mut Block, component: &str, from: u32, to: u32) -> Result<()> {
        let prefix = format!("{component}.");
        let line = block.lines.iter().find(|(k, _)| k.starts_with(&prefix)).map_or(block.line, |(_, l)| l.line);
        let mut fields: Fields = BTreeMap::new();
        block.lines.retain(|key, l| match key.strip_prefix(&prefix) {
            Some(field) => {
                fields.insert(field.to_string(), l.value.clone().expect("lines with a dot have a value"));
                false
            }
            None => true,
        });
        for version in from..to {
            let step = self.steps.get(&(component.to_string(), version)).ok_or_else(|| {
                Error::new(
                    "scene.no_upgrade",
                    format!("no upgrade of `{component}` from version {version}"),
                    format!("add it with Upgrades::add, or, if the data is already new, write `use {component} {to}`"),
                )
            })?;
            step(&mut fields);
        }
        for (field, value) in fields {
            block.lines.insert(format!("{prefix}{field}"), Line { value: Some(value), line });
        }
        Ok(())
    }
}

/// Brings the data of one file up to the versions the World's components have now.
///
/// An upgrade also sees the override blocks of prefab copies, which hold only some of the
/// fields, so it must not rely on a field being there.
pub fn upgrade(world: &World, document: &Document, upgrades: &Upgrades) -> std::result::Result<Document, Vec<Error>> {
    let mut out = document.clone();
    let mut errors = Vec::new();
    let file = &document.file.0;
    for (name, &version) in &document.versions {
        match world.registry().named(name).map(|id| world.registry().info(id).version) {
            Ok(current) if version > current => errors.push(
                Error::new(
                    "scene.newer_data",
                    format!("`{name}` version {version} is newer than {current}"),
                    "use a newer game or engine",
                )
                .at(file, 1),
            ),
            Ok(_) => {}
            Err(e) => errors.push(e.at(file, 1)),
        }
    }
    for info in world.registry().components() {
        let written = document.versions.get(info.name).copied().unwrap_or(1);
        if written >= info.version {
            continue;
        }
        for (at, block) in &mut out.entities {
            if block.lines.keys().any(|k| !k.starts_with('-') && component_of(k) == info.name)
                && let Err(e) = upgrades.upgrade(block, info.name, written, info.version)
            {
                errors.push(e.at(file, block.line).with_entity(at.0[0]));
            }
        }
        out.versions.insert(info.name.to_string(), info.version);
    }
    if errors.is_empty() { Ok(out) } else { Err(errors) }
}

/// Prefabs, each brought up to date as it is read.
struct Upgraded<'a> {
    world: &'a World,
    prefabs: &'a dyn Prefabs,
    upgrades: &'a Upgrades,
}

impl Prefabs for Upgraded<'_> {
    fn prefab(&self, path: &str) -> Result<Document> {
        let document = self.prefabs.prefab(path)?;
        upgrade(self.world, &document, self.upgrades).map_err(|mut errors| errors.remove(0))
    }
}

/// Reads a written value as the type of a field; `None` when it does not fit.
///
/// ```
/// use valkyrie_ecs::{FieldKind, Value};
/// use valkyrie_scene::{Raw, value_of};
///
/// assert_eq!(value_of(&Raw::Word("3".into()), FieldKind::U8), Some(Value::UInt(3)));
/// assert_eq!(value_of(&Raw::Word("3".into()), FieldKind::Text), None);
/// ```
pub fn value_of(raw: &Raw, kind: FieldKind) -> Option<Value> {
    fn whole(word: &str) -> Option<Value> {
        word.parse::<u64>().map(Value::UInt).ok().or_else(|| word.parse::<i64>().map(Value::Int).ok())
    }
    // A number too large for the type would silently become infinity.
    fn finite(word: &str, value: f64) -> bool {
        value.is_finite() || word.ends_with("inf") || word == "NaN"
    }
    match (raw, kind) {
        (Raw::Word(w), FieldKind::Bool) => w.parse().ok().map(Value::Bool),
        (
            Raw::Word(w),
            FieldKind::U8
            | FieldKind::U16
            | FieldKind::U32
            | FieldKind::U64
            | FieldKind::I8
            | FieldKind::I16
            | FieldKind::I32
            | FieldKind::I64,
        ) => whole(w),
        (Raw::Word(w), FieldKind::F32) => match w.strip_prefix("nan:0x") {
            Some(bits) => u32::from_str_radix(bits, 16).ok().map(f32::from_bits).filter(|v| v.is_nan()).map(Value::F32),
            None => w.parse::<f32>().ok().filter(|v| finite(w, f64::from(*v))).map(Value::F32),
        },
        (Raw::Word(w), FieldKind::F64) => match w.strip_prefix("nan:0x") {
            Some(bits) => u64::from_str_radix(bits, 16).ok().map(f64::from_bits).filter(|v| v.is_nan()).map(Value::F64),
            None => w.parse::<f64>().ok().filter(|v| finite(w, *v)).map(Value::F64),
        },
        (Raw::Text(t), FieldKind::Text) => Some(Value::Text(t.clone())),
        (Raw::Id(id), FieldKind::Id) => Some(Value::Id(*id)),
        (Raw::List(items), FieldKind::Array(item, n)) if items.len() == n => {
            items.iter().map(|r| value_of(r, *item)).collect::<Option<_>>().map(Value::List)
        }
        (Raw::List(items), FieldKind::List(item)) => {
            items.iter().map(|r| value_of(r, *item)).collect::<Option<_>>().map(Value::List)
        }
        _ => None,
    }
}

/// One entity about to be created.
struct Pending {
    id: StableId,
    block: Block,
    /// Where the block itself is written.
    file: String,
    /// The file of the block's lines, unless `sources` names another.
    lines_file: String,
    sources: BTreeMap<String, String>,
    removals: Vec<(String, String, u32)>,
    origin: Option<Origin>,
}

struct Origin {
    prefab: String,
    copy: StableId,
    inner: StableId,
    overridden: String,
}

impl Pending {
    fn file_of(&self, key: &str) -> &str {
        self.sources.get(key).unwrap_or(&self.lines_file)
    }
}

fn place(error: Error, file: &str, line: u32, id: StableId) -> Error {
    error.at(file, line).with_entity(id)
}

/// The entities a document stands for, with prefabs expanded.
fn flatten(document: &Document, prefabs: &dyn Prefabs, errors: &mut Vec<Error>) -> Vec<Pending> {
    let file = document.file.0.clone();
    let mut out = Vec::new();
    for (at, block) in document.entities.iter().filter(|(at, _)| at.0.len() == 1) {
        let id = at.0[0];
        let Some(name) = block.prefab() else {
            if let Some((key, line)) = block.lines.iter().find(|(k, _)| k.starts_with('-')) {
                let error = Error::new(
                    "scene.not_a_copy",
                    format!("`{key}` removes from nothing"),
                    "only a prefab copy removes components",
                );
                errors.push(place(error, &file, line.line, id));
            }
            out.push(Pending {
                id,
                block: block.clone(),
                file: file.clone(),
                lines_file: file.clone(),
                sources: BTreeMap::new(),
                removals: Vec::new(),
                origin: None,
            });
            continue;
        };
        let parts = match expand(prefabs, name, &mut BTreeSet::new()) {
            Ok(parts) => parts,
            Err(error) => {
                let line = block.lines[PREFAB].line;
                // An error inside the prefab's own file keeps its place there.
                let error = if error.file().ends_with(".valk") { error } else { error.at(&file, line) };
                errors.push(error.with_entity(id));
                continue;
            }
        };
        let new_id = |p: &Part| if p.address.is_empty() { id } else { id.derive(p.inner) };
        let map: BTreeMap<StableId, StableId> = parts.iter().map(|p| (p.inner, new_id(p))).collect();
        let copies: Vec<(&Path, &Block)> = document.entities.iter().filter(|(a, _)| a.0[0] == id).collect();
        for part in &parts {
            let mut entity = part.clone();
            remap(&mut entity.block, &map);
            let over = copies.iter().find(|(a, _)| a.0[1..] == part.address[..]);
            let mut overridden = Vec::new();
            let mut header = part.file.clone();
            if let Some((_, over)) = over {
                entity.lay(over, &file);
                entity.block.line = over.line;
                header.clone_from(&file);
                let own = over.lines.keys().filter(|k| *k != PREFAB && !k.starts_with('-'));
                overridden.extend(own.map(String::as_str));
            }
            entity.block.lines.remove(PREFAB);
            out.push(Pending {
                id: new_id(part),
                block: entity.block,
                file: header,
                lines_file: entity.file,
                sources: entity.sources,
                removals: entity.removals,
                origin: Some(Origin {
                    prefab: name.to_string(),
                    copy: id,
                    inner: part.inner,
                    overridden: overridden.join(" "),
                }),
            });
        }
        for (a, over) in copies {
            if a.0.len() > 1 && !parts.iter().any(|p| p.address == a.0[1..]) {
                errors.push(place(missing_part(a, name), &file, over.line, id));
            }
        }
    }
    for (at, block) in document.entities.iter().filter(|(at, _)| at.0.len() > 1) {
        let is_copy = document.entities.get(&Path::of(at.0[0])).is_some_and(|b| b.prefab().is_some());
        if !is_copy {
            let error = Error::new(
                "scene.not_a_copy",
                format!("`{at}` overrides inside an entity that is no prefab copy"),
                "give that entity a `prefab` line",
            );
            errors.push(place(error, &file, block.line, at.0[0]));
        }
    }
    out
}

/// Turns one block into component values, reporting every mistake.
fn build(world: &mut World, pending: &Pending, errors: &mut Vec<Error>) -> EntityData {
    let mut data = EntityData::default();
    for (component, file, line) in &pending.removals {
        if let Err(error) = world.registry().named(component) {
            errors.push(place(error, file, *line, pending.id));
        }
    }
    for (key, line) in &pending.block.lines {
        let component = component_of(key);
        if key.starts_with('-') {
            continue;
        }
        let result = (|| -> Result<()> {
            if component == GlobalTransform::NAME || component == PrefabOrigin::NAME {
                return Err(Error::new(
                    "scene.computed_component",
                    format!("`{component}` is written by the engine"),
                    "remove the line",
                ));
            }
            let id = world.registry().named(component)?;
            let field = key.split_once('.').map(|(_, f)| f);
            let value = match (field, &line.value) {
                (Some(field), Some(raw)) => {
                    let info = world.registry().info(id);
                    let kind = info.fields[info.field_index(field)?].kind;
                    let value = value_of(raw, kind).ok_or_else(|| {
                        let fix = match kind {
                            FieldKind::Id => "write an entity ID as @ and 16 hex digits, without quotes",
                            _ => "write a value of that type",
                        };
                        Error::new("scene.wrong_type", format!("`{key}`: {raw} is not a {kind:?}"), fix)
                    })?;
                    Some((field, value))
                }
                _ => None,
            };
            world.set_data(&mut data, component, value.as_ref().map(|(f, v)| (*f, v)))
        })();
        if let Err(error) = result {
            errors.push(place(error, pending.file_of(key), line.line, pending.id));
        }
    }
    data
}

fn register_origin(world: &mut World) -> Result<()> {
    world.register::<PrefabOrigin>().map(|_| ())
}

/// Creates the entities of a scene, in ID order. Either all are created or, when anything is
/// wrong, none, and every mistake is reported with its file, line and field.
///
/// The components used in the file must be registered. Text made for a refused scene is freed
/// by the next garbage collection.
pub fn load(
    world: &mut World,
    document: &Document,
    prefabs: &dyn Prefabs,
    upgrades: &Upgrades,
) -> std::result::Result<Vec<StableId>, Vec<Error>> {
    register_origin(world).map_err(|e| vec![e])?;
    let document = upgrade(world, document, upgrades)?;
    let mut errors = Vec::new();
    let mut pending = flatten(&document, &Upgraded { world, prefabs, upgrades }, &mut errors);
    pending.sort_by_key(|p| p.id);

    let mut built = Vec::new();
    for p in &pending {
        built.push(build(world, p, &mut errors));
    }

    // Parents must be in the scene or already in the World, and form no loop.
    let parents: BTreeMap<StableId, (StableId, &Pending)> = pending
        .iter()
        .filter_map(|p| match p.block.value(crate::prefab::PARENT)? {
            Raw::Id(parent) if !parent.is_none() => Some((p.id, (*parent, p))),
            _ => None,
        })
        .collect();
    let ids: BTreeSet<StableId> = pending.iter().map(|p| p.id).collect();
    for (&child, &(parent, p)) in &parents {
        let line = p.block.lines[crate::prefab::PARENT].line;
        if !ids.contains(&parent) && world.entity(parent).is_none() {
            let error = Error::new(
                "scene.missing_parent",
                format!("there is no parent {parent}"),
                "name an entity of the scene",
            );
            errors.push(place(error, p.file_of(crate::prefab::PARENT), line, child));
            continue;
        }
        let mut at = parent;
        let mut seen = BTreeSet::from([child]);
        while let Some(&(next, _)) = parents.get(&at) {
            if !seen.insert(at) {
                break;
            }
            at = next;
        }
        if at == child {
            let error = Error::new("scene.parent_loop", "the parents form a loop", "break the loop of Parent.entity");
            errors.push(place(error, p.file_of(crate::prefab::PARENT), line, child));
        }
    }
    for p in &pending {
        if world.entity(p.id).is_some() {
            let error = Error::new("ecs.duplicate_id", "this ID is already in use", "give every entity its own ID");
            errors.push(place(error, &p.file, p.block.line, p.id));
        }
    }
    if ids.len() != pending.len() {
        errors.push(
            Error::new("ecs.duplicate_id", "two entities have the same ID", "give a copy another ID")
                .at(&document.file.0, 1),
        );
    }
    if !errors.is_empty() {
        errors.sort_by(|a, b| (a.file(), a.line()).cmp(&(b.file(), b.line())));
        return Err(errors);
    }

    for (p, mut data) in pending.iter().zip(built) {
        if let Some(origin) = &p.origin {
            let fields = [
                ("prefab", Value::Text(origin.prefab.clone())),
                ("copy", Value::Id(origin.copy)),
                ("inner", Value::Id(origin.inner)),
                ("overridden", Value::Text(origin.overridden.clone())),
            ];
            for (field, value) in fields {
                world.set_data(&mut data, PrefabOrigin::NAME, Some((field, &value))).map_err(|e| vec![e])?;
            }
        }
        world.spawn_data(p.id, &data).map_err(|e| vec![e])?;
    }
    Ok(pending.iter().map(|p| p.id).collect())
}

/// The lines of an entity's block: every component it has, with every field, as they would be
/// written. `GlobalTransform` is left out, since it is computed from the others. An error when
/// there is no such entity, or it holds a value that could not be loaded again.
///
/// ```
/// use valkyrie_ecs::World;
/// use valkyrie_scene::{Transform, describe, register};
///
/// let mut world = World::new(1);
/// register(&mut world)?;
/// let entity = world.spawn((Transform::default(),))?;
/// let block = describe(&world, world.id(entity).unwrap())?;
/// assert!(block.value("Transform.position").is_some());
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub fn describe(world: &World, id: StableId) -> Result<Block> {
    let Some(entity) = world.entity(id) else {
        let fix = "use the ID of an entity that exists";
        return Err(Error::new("scene.no_entity", format!("there is no entity {id}"), fix).with_entity(id));
    };
    let mut block = Block::default();
    for name in world.components_of(entity) {
        if name == crate::transform::GlobalTransform::NAME {
            continue;
        }
        let info = world.registry().info(world.registry().named(name)?);
        if info.fields.is_empty() {
            block.set(name, None);
        }
        for field in info.fields {
            let value = world.field(entity, name, field.name)?;
            // What could not be loaded again is not written.
            field.check_range(&value).map_err(|e| e.with_entity(id))?;
            block.set(&format!("{name}.{}", field.name), Some(Raw::from(&value)));
        }
    }
    Ok(block)
}

/// What of [`describe`] goes into a file: not the loader's own mark.
fn written(world: &World, id: StableId) -> Result<Block> {
    let mut block = describe(world, id)?;
    block.lines.retain(|key, _| component_of(key) != PrefabOrigin::NAME);
    Ok(block)
}

/// True when two written values mean the same as values of the field: `1` and `1.0` of a float.
fn means_same(world: &World, key: &str, a: &Raw, b: &Raw) -> bool {
    let kind = key.split_once('.').and_then(|(component, field)| {
        let info = world.registry().info(world.registry().named(component).ok()?);
        Some(info.fields[info.field_index(field).ok()?].kind)
    });
    match kind {
        // Compared as written, so that -0.0 is not 0.0.
        Some(kind) => value_of(a, kind).zip(value_of(b, kind)).is_some_and(|(a, b)| Raw::from(&a) == Raw::from(&b)),
        None => a == b,
    }
}

/// What a copy must say so that the prefab's block becomes `now`.
fn difference(world: &World, original: &Block, now: &Block, kept: &str) -> Block {
    let kept: BTreeSet<&str> = kept.split(' ').collect();
    let mut out = Block::default();
    let components = |b: &Block| b.lines.keys().map(|k| component_of(k).to_string()).collect::<BTreeSet<_>>();
    let present = components(now);
    for gone in components(original).difference(&present) {
        out.set(&format!("-{gone}"), None);
    }
    for (key, line) in &now.lines {
        let same = match (original.lines.get(key), &line.value) {
            (Some(Line { value: Some(a), .. }), Some(b)) => means_same(world, key, a, b),
            (Some(Line { value: None, .. }), None) => true,
            (Some(_), _) => false,
            // A field the prefab leaves out has its default.
            (None, Some(value)) => is_default(world, key, value) && components(original).contains(component_of(key)),
            (None, None) => false,
        };
        if !same || kept.contains(key.as_str()) {
            out.lines.insert(key.clone(), line.clone());
        }
    }
    out
}

/// True when `value`, as [`describe`] wrote it, is what a new component holds.
fn is_default(world: &World, key: &str, value: &Raw) -> bool {
    let Some((component, field)) = key.split_once('.') else { return false };
    let mut scratch = World::new(0);
    let default = (|| {
        let info = world.registry().info(world.registry().named(component).ok()?);
        info.default_value(info.field_index(field).ok()?, scratch.stores_mut())
    })();
    default.is_some_and(|d| *value == Raw::from(&d))
}

/// The World as a scene, sorted by ID. Entities from prefabs are written as copies with only
/// what differs; an entity of a prefab that was deleted cannot be written and is an error.
pub fn save(world: &World, prefabs: &dyn Prefabs, upgrades: &Upgrades) -> Result<Document> {
    let prefabs = &Upgraded { world, prefabs, upgrades };
    let mut document = Document::default();
    let mut used = BTreeSet::new();
    // Copy ID to its entities by inner ID, each with the keys it overrides.
    let mut copies: BTreeMap<StableId, (String, BTreeMap<StableId, (StableId, String)>)> = BTreeMap::new();
    for id in world.ids() {
        let entity = world.entity(id).expect("listed");
        used.extend(world.components_of(entity));
        match world.get::<PrefabOrigin>(entity) {
            Some(origin) => {
                let text = |t| world.stores().text(t).unwrap_or_default().to_string();
                let copy = copies.entry(origin.copy).or_insert((text(origin.prefab), BTreeMap::new()));
                if copy.1.insert(origin.inner, (id, text(origin.overridden))).is_some() {
                    return Err(Error::new(
                        "scene.prefab_duplicate",
                        "two entities say they are the same part of a prefab copy",
                        "remove PrefabOrigin from the one that was added",
                    )
                    .with_entity(id));
                }
            }
            None => {
                document.entities.insert(Path::of(id), written(world, id)?);
            }
        }
    }
    for (copy, (name, entities)) in copies {
        let parts = expand(prefabs, &name, &mut BTreeSet::new())?;
        let map: BTreeMap<StableId, StableId> =
            parts.iter().map(|p| (p.inner, if p.address.is_empty() { copy } else { copy.derive(p.inner) })).collect();
        let stray = entities.iter().find(|(inner, (id, _))| map.get(inner) != Some(id));
        if let Some((_, (id, _))) = stray {
            return Err(Error::new(
                "scene.prefab_unknown_entity",
                format!("`{name}` has no such part with this ID"),
                "remove PrefabOrigin to keep it as an ordinary entity, or delete it",
            )
            .with_entity(*id));
        }
        for part in &parts {
            let Some((id, kept)) = entities.get(&part.inner) else {
                return Err(Error::new(
                    "scene.prefab_entity_deleted",
                    format!("a copy of `{name}` lost one of its entities"),
                    "delete the whole copy, or make its entities ordinary by removing PrefabOrigin",
                )
                .with_entity(copy));
            };
            let mut original = part.block.clone();
            remap(&mut original, &map);
            original.lines.remove(PREFAB);
            let mut block = difference(world, &original, &written(world, *id)?, kept);
            if part.address.is_empty() {
                block.set(PREFAB, Some(Raw::Text(name.clone())));
            }
            if part.address.is_empty() || !block.lines.is_empty() {
                let mut at = vec![copy];
                at.extend(&part.address);
                document.entities.insert(Path(at), block);
            }
        }
    }
    for info in world.registry().components() {
        if info.version > 1 && used.contains(info.name) {
            document.versions.insert(info.name.to_string(), info.version);
        }
    }
    Ok(document)
}

//! A prefab is a scene file with one root. A copy names it and stores only what differs.

use crate::document::{Block, Document, PREFAB, Path, Raw};
use std::collections::{BTreeMap, BTreeSet};
use valkyrie_core::{Error, Result, StableId};

/// The line that places an entity in the tree.
pub const PARENT: &str = "Parent.entity";

/// Where prefabs are found by the path written in `prefab = "..."`.
pub trait Prefabs {
    /// The scene file of a prefab.
    fn prefab(&self, path: &str) -> Result<Document>;
}

/// Prefabs held in memory.
impl Prefabs for BTreeMap<String, Document> {
    fn prefab(&self, path: &str) -> Result<Document> {
        self.get(path).cloned().ok_or_else(|| {
            let close = valkyrie_ecs::nearest(path, self.keys().map(String::as_str));
            Error::new(
                "scene.unknown_prefab",
                format!("there is no prefab `{path}`"),
                close.map_or_else(|| "add it".into(), |c| format!("did you mean `{c}`?")),
            )
        })
    }
}

/// Prefabs as files: `props/lamp` is `<folder>/props/lamp.valk`.
pub struct Folder(pub std::path::PathBuf);

impl Prefabs for Folder {
    fn prefab(&self, path: &str) -> Result<Document> {
        let fix = "give a path inside the prefab folder, such as props/lamp";
        let inside = !path.is_empty()
            && !path.contains(['\\', ':'])
            && path.split('/').all(|part| !part.is_empty() && part != "." && part != "..");
        if !inside {
            return Err(Error::new("scene.bad_prefab_path", format!("`{path}` is not a prefab path"), fix));
        }
        let file = self.0.join(format!("{path}.valk"));
        let text = std::fs::read_to_string(&file)
            .map_err(|e| Error::new("scene.unknown_prefab", format!("prefab `{path}`: {e}"), fix))?;
        Document::parse(&format!("{path}.valk"), &text).map_err(|mut errors| errors.remove(0))
    }
}

/// One entity of an expanded prefab.
#[derive(Clone, Debug)]
pub(crate) struct Part {
    /// How overrides address it: empty for the root.
    pub address: Vec<StableId>,
    /// Its ID inside the prefab; the copy's ID and this make its real ID.
    pub inner: StableId,
    /// Its lines, without `prefab` and `-Component`.
    pub block: Block,
    /// The file that defines it.
    pub file: String,
}

/// Component name of a line key.
pub(crate) fn component_of(key: &str) -> &str {
    let key = key.strip_prefix('-').unwrap_or(key);
    key.split_once('.').map_or(key, |(component, _)| component)
}

/// Lays the override lines of a copy over the lines of the prefab.
pub(crate) fn override_block(block: &mut Block, over: &Block) {
    for (key, line) in &over.lines {
        if key == PREFAB {
            continue;
        }
        if let Some(component) = key.strip_prefix('-') {
            block.lines.retain(|k, _| component_of(k) != component);
        } else {
            block.lines.insert(key.clone(), line.clone());
        }
    }
}

fn map_ids(raw: &mut Raw, map: &BTreeMap<StableId, StableId>) {
    match raw {
        Raw::Id(id) => {
            if let Some(new) = map.get(id) {
                *id = *new;
            }
        }
        Raw::List(items) => items.iter_mut().for_each(|item| map_ids(item, map)),
        _ => {}
    }
}

/// Gives every reference to an entity of the prefab its ID in this copy.
pub(crate) fn remap(block: &mut Block, map: &BTreeMap<StableId, StableId>) {
    for line in block.lines.values_mut() {
        if let Some(value) = &mut line.value {
            map_ids(value, map);
        }
    }
}

/// Every entity of the prefab `name`, root first, with nested prefabs expanded.
pub(crate) fn expand(prefabs: &dyn Prefabs, name: &str, open: &mut BTreeSet<String>) -> Result<Vec<Part>> {
    if !open.insert(name.to_string()) {
        return Err(Error::new(
            "scene.prefab_loop",
            format!("prefab `{name}` contains itself"),
            "remove the copy that closes the loop",
        ));
    }
    let document = prefabs.prefab(name)?;
    let file = document.file.0.clone();
    let mut parts: Vec<Part> = Vec::new();
    let mut root = None;

    // Entities of this file first; overrides of nested copies, which have longer paths, after.
    for (at, block) in document.entities.iter().filter(|(at, _)| at.0.len() == 1) {
        let id = at.0[0];
        if block.value(PARENT).is_none() {
            if root.replace(id).is_some() {
                return Err(Error::new(
                    "scene.prefab_roots",
                    format!("prefab `{name}` has more than one entity without a parent"),
                    "give all but one of them a Parent.entity inside the prefab",
                )
                .at(&file, block.line));
            }
        }
        match block.prefab() {
            None => parts.push(Part { address: vec![id], inner: id, block: block.clone(), file: file.clone() }),
            Some(nested) => {
                let inside = expand(prefabs, nested, open)?;
                let map: BTreeMap<StableId, StableId> = inside
                    .iter()
                    .map(|p| (p.inner, if p.address.is_empty() { id } else { id.derive(p.inner) }))
                    .collect();
                for mut part in inside {
                    remap(&mut part.block, &map);
                    if part.address.is_empty() {
                        override_block(&mut part.block, block);
                        part.address = vec![id];
                        part.inner = id;
                    } else {
                        part.address.insert(0, id);
                        part.inner = id.derive(part.inner);
                    }
                    parts.push(part);
                }
            }
        }
    }
    let Some(root) = root else {
        return Err(Error::new(
            "scene.prefab_roots",
            format!("prefab `{name}` has no root"),
            "leave one entity without a Parent",
        )
        .at(&file, 1));
    };
    for (at, block) in document.entities.iter().filter(|(at, _)| at.0.len() > 1) {
        let part =
            parts.iter_mut().find(|p| p.address == at.0).ok_or_else(|| missing_part(at, name).at(&file, block.line))?;
        override_block(&mut part.block, block);
    }
    // The root comes first and has no address.
    let index = parts.iter().position(|p| p.inner == root).expect("the root is among the parts");
    parts.swap(0, index);
    parts[0].address.clear();
    open.remove(name);
    Ok(parts)
}

pub(crate) fn missing_part(at: &Path, prefab: &str) -> Error {
    Error::new(
        "scene.unknown_override",
        format!("`{at}` overrides something that prefab `{prefab}` does not have"),
        "remove the block, or correct the IDs after the `/`",
    )
}

/// One difference between a copy and its prefab.
#[derive(Clone, Debug, PartialEq)]
pub struct Override {
    /// The block that holds it: the copy, or the copy and IDs inside it.
    pub at: Path,
    /// The line's key.
    pub key: String,
    /// What the copy says.
    pub value: Option<Raw>,
    /// What the prefab says for the same key, when it has it.
    pub original: Option<Raw>,
}

fn copy_of<'a>(document: &'a Document, copy: StableId) -> Result<&'a str> {
    document.entities.get(&Path::of(copy)).and_then(Block::prefab).ok_or_else(|| {
        Error::new("scene.not_a_copy", format!("{copy} is not a prefab copy"), "name an entity with a `prefab` line")
    })
}

/// What the copy `copy` changes, in file order. Placement lines such as its position are
/// overrides like any other.
pub fn overrides(document: &Document, prefabs: &dyn Prefabs, copy: StableId) -> Result<Vec<Override>> {
    let name = copy_of(document, copy)?;
    let parts = expand(prefabs, name, &mut BTreeSet::new())?;
    let mut found = Vec::new();
    for (at, block) in document.entities.iter().filter(|(at, _)| at.0[0] == copy) {
        let part = parts.iter().find(|p| p.address == at.0[1..]).ok_or_else(|| missing_part(at, name))?;
        for (key, line) in block.lines.iter().filter(|(key, _)| *key != PREFAB) {
            found.push(Override {
                at: at.clone(),
                key: key.clone(),
                value: line.value.clone(),
                original: part.block.value(key).cloned(),
            });
        }
    }
    Ok(found)
}

fn take(document: &mut Document, at: &Path, key: &str) -> Result<Option<Raw>> {
    let block = document.entities.get_mut(at);
    let line = block.and_then(|b| b.lines.remove(key)).ok_or_else(|| {
        Error::new("scene.no_override", format!("{at} does not override `{key}`"), "list the overrides first")
    })?;
    // A block that only held overrides is not needed when it has none left.
    if at.0.len() > 1 && document.entities[at].lines.is_empty() {
        document.entities.remove(at);
    }
    Ok(line.value)
}

/// Gives the copy the prefab's value again.
pub fn revert(document: &mut Document, at: &Path, key: &str) -> Result<()> {
    if key == PREFAB {
        return Err(Error::new("scene.no_override", "`prefab` is what makes it a copy", "delete the entity instead"));
    }
    take(document, at, key).map(|_| ())
}

/// Moves one override into the prefab, so that every copy gets it. Returns the changed prefab.
pub fn apply(document: &mut Document, prefabs: &dyn Prefabs, at: &Path, key: &str) -> Result<Document> {
    let copy = at.0[0];
    let name = copy_of(document, copy)?.to_string();
    let parts = expand(prefabs, &name, &mut BTreeSet::new())?;
    let part = parts.iter().find(|p| p.address == at.0[1..]).ok_or_else(|| missing_part(at, &name))?;
    let mut prefab = prefabs.prefab(&name)?;
    // In the prefab's own file the root is addressed by its ID.
    let target = if at.0.len() == 1 { Path::of(part.inner) } else { Path(at.0[1..].to_vec()) };
    let value = take(document, at, key)?;
    let block = prefab.entities.entry(target.clone()).or_default();
    match key.strip_prefix('-') {
        // A nested override keeps the removal; the prefab's own block just loses the lines.
        Some(component) if target.0.len() == 1 && block.prefab().is_none() => {
            block.lines.retain(|k, _| component_of(k) != component);
        }
        _ => block.set(key, value),
    }
    Ok(prefab)
}

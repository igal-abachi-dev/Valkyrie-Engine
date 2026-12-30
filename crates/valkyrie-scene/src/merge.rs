//! Differences between scenes, patches that refuse to overwrite what their writer has not
//! seen, and three-way merge by field.

use crate::document::{Block, Document, Line, Path, Raw};
use crate::prefab::{PARENT, component_of};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use valkyrie_core::{Error, StableId};

/// What a line says: absent, present without a value, or present with one.
pub type Said = Option<Option<Raw>>;

fn said(block: Option<&Block>, key: &str) -> Said {
    block?.lines.get(key).map(|l| l.value.clone())
}

fn text(said: &Said) -> String {
    match said {
        None => "absent".into(),
        Some(None) => "present".into(),
        Some(Some(value)) => value.to_string(),
    }
}

/// One change, saying what it expects to find, so that it cannot overwrite unseen work.
#[derive(Clone, PartialEq, Eq, Debug)]
pub enum Change {
    /// A new entity with its lines.
    Add(Path, Block),
    /// An entity gone, with the lines it had.
    Remove(Path, Block),
    /// The `use` line of a component added, changed or removed.
    Version {
        /// The component.
        component: String,
        /// The version it named.
        before: Option<u32>,
        /// The version it names now.
        after: Option<u32>,
    },
    /// One line added, changed or removed.
    Line {
        /// The entity.
        at: Path,
        /// The line's key.
        key: String,
        /// What it said.
        before: Said,
        /// What it says now.
        after: Said,
    },
}

impl fmt::Display for Change {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::Add(at, _) => write!(f, "add entity {at}"),
            Change::Remove(at, _) => write!(f, "remove entity {at}"),
            Change::Version { component, before, after } => {
                write!(f, "use {component}: {before:?} -> {after:?}")
            }
            Change::Line { at, key, before, after } => {
                write!(f, "{at} {key}: {} -> {}", text(before), text(after))
            }
        }
    }
}

/// A list of changes. `revision`, when set, also requires the whole scene to be unchanged.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct Patch {
    /// [`Document::revision`] of the scene the patch was made for.
    pub revision: Option<u64>,
    /// Applied together or not at all.
    pub changes: Vec<Change>,
}

fn union<'a, K: Ord + 'a>(all: impl IntoIterator<Item = &'a K>) -> BTreeSet<&'a K> {
    all.into_iter().collect()
}

/// The changes that turn `from` into `to`, in file order.
///
/// ```
/// use valkyrie_scene::{Document, diff};
///
/// let old = Document::parse("a", "valk 1\nentity 0000000000000001\n  Body.mass = 1.0\n").unwrap();
/// let new = Document::parse("b", "valk 1\nentity 0000000000000001\n  Body.mass = 2.0\n").unwrap();
/// let patch = diff(&old, &new);
/// assert_eq!(patch.changes[0].to_string(), "0000000000000001 Body.mass: 1.0 -> 2.0");
///
/// let mut scene = old.clone();
/// patch.apply(&mut scene).unwrap();
/// assert_eq!(scene, new);
/// // Applying it again would overwrite a value it did not expect.
/// assert_eq!(patch.apply(&mut scene).unwrap_err()[0].code(), "scene.stale_patch");
/// ```
pub fn diff(from: &Document, to: &Document) -> Patch {
    let mut changes = Vec::new();
    for component in union(from.versions.keys().chain(to.versions.keys())) {
        let (before, after) = (from.versions.get(component).copied(), to.versions.get(component).copied());
        if before != after {
            changes.push(Change::Version { component: component.clone(), before, after });
        }
    }
    for at in union(from.entities.keys().chain(to.entities.keys())) {
        match (from.entities.get(at), to.entities.get(at)) {
            (None, Some(new)) => changes.push(Change::Add(at.clone(), new.clone())),
            (Some(old), None) => changes.push(Change::Remove(at.clone(), old.clone())),
            (Some(old), Some(new)) => {
                for key in union(old.lines.keys().chain(new.lines.keys())) {
                    let (before, after) = (said(Some(old), key), said(Some(new), key));
                    if before != after {
                        changes.push(Change::Line { at: at.clone(), key: key.clone(), before, after });
                    }
                }
            }
            (None, None) => unreachable!("the path came from one of the two"),
        }
    }
    Patch { revision: None, changes }
}

fn stale(message: String) -> Error {
    Error::new("scene.stale_patch", message, "read the scene again and make the patch from what it holds now")
}

impl Patch {
    /// Every reason the patch does not fit, with the current values. Changes nothing.
    pub fn check(&self, scene: &Document) -> std::result::Result<(), Vec<Error>> {
        self.applied(scene).map(|_| ())
    }

    /// Applies every change, or none when one does not fit.
    pub fn apply(&self, scene: &mut Document) -> std::result::Result<(), Vec<Error>> {
        *scene = self.applied(scene)?;
        Ok(())
    }

    /// The scene with the changes, each checked against what the ones before it left.
    fn applied(&self, original: &Document) -> std::result::Result<Document, Vec<Error>> {
        let mut scene = original.clone();
        let mut problems = Vec::new();
        if self.revision.is_some_and(|r| r != scene.revision()) {
            problems.push(stale(format!("the scene changed; its revision is now {:016x}", scene.revision())));
        }
        for change in &self.changes {
            match change {
                Change::Add(at, block) => match scene.entities.contains_key(at) {
                    true => problems.push(stale(format!("entity {at} already exists"))),
                    false => drop(scene.entities.insert(at.clone(), block.clone())),
                },
                Change::Remove(at, had) => match scene.entities.get(at) {
                    None => problems.push(stale(format!("entity {at} is already gone"))),
                    Some(now) if now != had => problems.push(stale(format!("entity {at} has changed since"))),
                    Some(_) => drop(scene.entities.remove(at)),
                },
                Change::Version { component, before, after } => {
                    let now = scene.versions.get(component).copied();
                    if now != *before {
                        problems.push(stale(format!("`use {component}` is now {now:?}, not {before:?}")));
                    } else if let Some(version) = after {
                        scene.versions.insert(component.clone(), *version);
                    } else {
                        scene.versions.remove(component);
                    }
                }
                Change::Line { at, key, before, after } => {
                    let Some(block) = scene.entities.get_mut(at) else {
                        problems.push(stale(format!("entity {at} is gone")));
                        continue;
                    };
                    let now = said(Some(block), key);
                    if now != *before {
                        problems.push(stale(format!("{at} {key} is now {}, not {}", text(&now), text(before))));
                    } else if let Some(value) = after {
                        block.lines.insert(key.clone(), Line::new(value.clone()));
                    } else {
                        block.lines.remove(key);
                    }
                }
            }
        }
        if problems.is_empty() { Ok(scene) } else { Err(problems) }
    }
}

/// Something both sides changed differently.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Conflict {
    /// The entity.
    pub at: Path,
    /// The line, or `None` when one side deleted the entity and the other changed it.
    pub key: Option<String>,
    /// What our side says.
    pub ours: Said,
    /// What their side says.
    pub theirs: Said,
}

impl fmt::Display for Conflict {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.key {
            Some(key) => write!(f, "{} {key}: ours {}, theirs {}", self.at, text(&self.ours), text(&self.theirs)),
            None => write!(f, "{}: deleted on one side and changed on the other", self.at),
        }
    }
}

/// The result of [`merge`].
#[derive(Clone, Debug)]
pub struct Merged {
    /// Every change that does not conflict. Where one does, our side.
    pub document: Document,
    /// Empty when the merge is complete.
    pub conflicts: Vec<Conflict>,
}

/// The side that changed, or ours when both did.
fn pick<T: PartialEq + Clone>(base: &T, ours: &T, theirs: &T) -> (T, bool) {
    if ours == theirs || theirs == base {
        (ours.clone(), false)
    } else if ours == base {
        (theirs.clone(), false)
    } else {
        (ours.clone(), true)
    }
}

/// Puts together two sets of changes to `base`, line by line.
pub fn merge(base: &Document, ours: &Document, theirs: &Document) -> Merged {
    let mut document = Document { file: ours.file.clone(), ..Document::default() };
    let mut conflicts = Vec::new();
    for name in union(ours.versions.keys().chain(theirs.versions.keys())) {
        let version = ours.versions.get(name).max(theirs.versions.get(name)).copied();
        document.versions.extend(version.map(|v| (name.clone(), v)));
    }
    let paths = union(base.entities.keys().chain(ours.entities.keys()).chain(theirs.entities.keys()));
    for at in paths {
        let (b, o, t) = (base.entities.get(at), ours.entities.get(at), theirs.entities.get(at));
        let block = match (o, t) {
            (Some(o), Some(t)) => {
                let mut block = Block { line: o.line, ..Block::default() };
                // A component that one side removed and the other changed is settled whole.
                let whole = removed_components(b, o, t);
                for (component, keep, ours_removed) in &whole {
                    let lines = keep.lines.iter().filter(|(k, _)| component_of(k) == component);
                    block.lines.extend(lines.map(|(k, l)| (k.clone(), l.clone())));
                    let word = |removed: bool| if removed { None } else { Some(None) };
                    conflicts.push(Conflict {
                        at: at.clone(),
                        key: Some(component.clone()),
                        ours: word(*ours_removed),
                        theirs: word(!*ours_removed),
                    });
                }
                let settled = |key: &str| whole.iter().any(|(c, _, _)| c == component_of(key));
                for key in union(o.lines.keys().chain(t.lines.keys())).into_iter().filter(|k| !settled(k)) {
                    let (before, mine, other) = (said(b, key), said(Some(o), key), said(Some(t), key));
                    let (value, clash) = pick(&before, &mine, &other);
                    if clash {
                        conflicts.push(Conflict { at: at.clone(), key: Some(key.clone()), ours: mine, theirs: other });
                    }
                    if let Some(value) = value {
                        block.lines.insert(key.clone(), Line::new(value));
                    }
                }
                Some(block)
            }
            // At most one side has the entity.
            _ => {
                let (value, clash) = pick(&b, &o, &t);
                if clash {
                    conflicts.push(Conflict {
                        at: at.clone(),
                        key: None,
                        ours: o.map(|_| None),
                        theirs: t.map(|_| None),
                    });
                    // Keep what was not deleted, so that nothing is lost while it is open.
                    o.or(t).cloned()
                } else {
                    value.cloned()
                }
            }
        };
        if let Some(block) = block {
            document.entities.insert(at.clone(), block);
        }
    }
    keep_needed(base, ours, theirs, &mut document, &mut conflicts);
    Merged { document, conflicts }
}

/// The lines of one component, or of its removal line `-Component`.
fn part<'a>(block: &'a Block, component: &str) -> BTreeMap<&'a String, &'a Option<Raw>> {
    block.lines.iter().filter(|(k, _)| component_of(k) == component).map(|(k, l)| (k, &l.value)).collect()
}

/// Components that one side removed, by deleting their lines or with `-Component`, while the
/// other side changed them: the name, the side to keep and whether ours is the one removing.
fn removed_components<'a>(base: Option<&Block>, ours: &'a Block, theirs: &'a Block) -> Vec<(String, &'a Block, bool)> {
    let names: BTreeSet<&str> =
        base.into_iter().chain([ours, theirs]).flat_map(|b| b.lines.keys().map(|k| component_of(k))).collect();
    let empty = Block::default();
    let base = base.unwrap_or(&empty);
    let mut found = Vec::new();
    for name in names {
        let was = part(base, name);
        let removed = |side: &Block| {
            let now = part(side, name);
            let gone = now.is_empty() && !was.is_empty();
            let minus = now.keys().any(|k| k.starts_with('-')) && !was.keys().any(|k| k.starts_with('-'));
            gone || minus
        };
        let changed = |side: &Block| part(side, name) != was && !removed(side);
        if removed(ours) && changed(theirs) {
            found.push((name.to_string(), theirs, true));
        } else if removed(theirs) && changed(ours) {
            found.push((name.to_string(), ours, false));
        }
    }
    found
}

/// Puts back what one side deleted and the merged scene still needs: the copy of an override
/// block, and the parent of a child. Also breaks a loop of parents made by both sides.
fn keep_needed(
    base: &Document,
    ours: &Document,
    theirs: &Document,
    document: &mut Document,
    conflicts: &mut Vec<Conflict>,
) {
    let conflict = |conflicts: &mut Vec<Conflict>, at: &Path, key: Option<&str>| {
        if !conflicts.iter().any(|c| c.at == *at && c.key.as_deref() == key) {
            let word = |side: &Document| side.entities.get(at).map(|_| None);
            let key = key.map(str::to_string);
            conflicts.push(Conflict { at: at.clone(), key, ours: word(ours), theirs: word(theirs) });
        }
    };
    let parent = |block: &Block| match block.value(PARENT) {
        Some(Raw::Id(id)) if !id.is_none() => Some(*id),
        _ => None,
    };
    loop {
        let needed: Vec<Path> = document
            .entities
            .iter()
            .flat_map(|(at, block)| {
                let copy = (at.0.len() > 1).then(|| Path::of(at.0[0]));
                copy.into_iter().chain(parent(block).map(Path::of))
            })
            // Only what this merge deleted: a parent may live outside the file.
            .filter(|at| !document.entities.contains_key(at) && base.entities.contains_key(at))
            .collect();
        if needed.is_empty() {
            break;
        }
        for at in needed {
            let kept = ours.entities.get(&at).or_else(|| theirs.entities.get(&at)).or_else(|| base.entities.get(&at));
            conflict(conflicts, &at, None);
            document.entities.extend(kept.map(|block| (at.clone(), block.clone())));
        }
    }

    // Our side has no loop, so giving its parents back to the entities of one breaks it.
    let ids: Vec<StableId> = document.entities.keys().filter(|a| a.0.len() == 1).map(|a| a.0[0]).collect();
    for id in ids {
        let mut chain = vec![id];
        while let Some(next) = document.entities.get(&Path::of(chain[chain.len() - 1])).and_then(parent) {
            if let Some(start) = chain.iter().position(|c| *c == next) {
                for member in &chain[start..] {
                    let at = Path::of(*member);
                    let mine = ours.entities.get(&at).and_then(|b| b.lines.get(PARENT)).cloned();
                    let block = document.entities.get_mut(&at).expect("it has a parent");
                    if block.lines.get(PARENT).map(|l| &l.value) != mine.as_ref().map(|l| &l.value) {
                        conflict(conflicts, &at, Some(PARENT));
                        match mine {
                            Some(line) => block.lines.insert(PARENT.to_string(), line),
                            None => block.lines.remove(PARENT),
                        };
                    }
                }
                break;
            }
            chain.push(next);
        }
    }
}

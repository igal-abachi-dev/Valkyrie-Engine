//! Differences between scenes, patches that refuse to overwrite what their writer has not
//! seen, and three-way merge by field.

use crate::document::{Block, Document, Line, Path, Raw};
use std::collections::BTreeSet;
use std::fmt;
use valkyrie_core::Error;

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
        let mut problems = Vec::new();
        if self.revision.is_some_and(|r| r != scene.revision()) {
            problems.push(stale(format!("the scene changed; its revision is now {:016x}", scene.revision())));
        }
        for change in &self.changes {
            match change {
                Change::Add(at, _) => {
                    if scene.entities.contains_key(at) {
                        problems.push(stale(format!("entity {at} already exists")));
                    }
                }
                Change::Remove(at, had) => match scene.entities.get(at) {
                    None => problems.push(stale(format!("entity {at} is already gone"))),
                    Some(now) if now != had => problems.push(stale(format!("entity {at} has changed since"))),
                    Some(_) => {}
                },
                Change::Line { at, key, before, .. } => {
                    let block = scene.entities.get(at);
                    let now = said(block, key);
                    if block.is_none() {
                        problems.push(stale(format!("entity {at} is gone")));
                    } else if now != *before {
                        problems.push(stale(format!("{at} {key} is now {}, not {}", text(&now), text(before))));
                    }
                }
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(problems) }
    }

    /// Applies every change, or none when one does not fit.
    pub fn apply(&self, scene: &mut Document) -> std::result::Result<(), Vec<Error>> {
        self.check(scene)?;
        for change in &self.changes {
            match change {
                Change::Add(at, block) => {
                    scene.entities.insert(at.clone(), block.clone());
                }
                Change::Remove(at, _) => {
                    scene.entities.remove(at);
                }
                Change::Line { at, key, after, .. } => {
                    let block = scene.entities.get_mut(at).expect("checked above");
                    match after {
                        Some(value) => {
                            block.lines.insert(key.clone(), Line::new(value.clone()));
                        }
                        None => {
                            block.lines.remove(key);
                        }
                    }
                }
            }
        }
        Ok(())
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
                for key in union(o.lines.keys().chain(t.lines.keys())) {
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
    Merged { document, conflicts }
}

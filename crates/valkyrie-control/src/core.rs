//! Everything a checkpoint holds, and the one way it changes: an op or a tick. The live
//! session, a replay and a branch all go through here, which is why they agree.

use crate::apply::{self, Done};
use crate::command::{Action, Command};
use crate::journal::Op;
use crate::journal::Reload;
use crate::rules::{self, Failure, Memory, Rule};
use serde_json::Value as Json;
use std::sync::Arc;
use valkyrie_core::{Error, IdSource, Result};
use valkyrie_ecs::World;
use valkyrie_engine::Engine;
use valkyrie_engine::{Input, Tuning};
use valkyrie_scene::Change;

/// The most IDs one op may hand out.
const MOST_IDS: u64 = 1_000_000;

/// One applied transaction, for undo and for history.
pub(crate) struct Step {
    pub label: String,
    pub by: String,
    pub tick: u64,
    pub changes: Vec<Change>,
    /// The World's change stamps before and after, to tell its writes from those of systems.
    pub stamps: (u64, u64),
    /// `undo` or `redo` when this takes an earlier step back or makes it again.
    pub did: Option<&'static str>,
}

pub(crate) struct Core {
    pub engine: Engine,
    pub ids: IdSource,
    pub undo: Vec<Arc<Step>>,
    pub redo: Vec<Arc<Step>>,
    pub rules: Vec<Rule>,
    pub memory: Memory,
    /// The binding and tuning files as last read.
    pub files: (Option<String>, Option<String>),
    /// What the last change of code could not carry over.
    pub reported: Vec<String>,
}

/// Applies commands as one: either all of them, or the World is untouched and every error is
/// returned. They are tried on a copy first: even putting a change back would move rows, and
/// what systems do can depend on the order of rows.
pub(crate) fn batch(
    world: &mut World,
    ids: &mut IdSource,
    actions: &[Action],
    commands: &[Command],
) -> std::result::Result<Done, Vec<Error>> {
    let (_, errors) = try_all(world, &mut { *ids }, actions, commands);
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut all = Done::default();
    for command in commands {
        let done = apply::apply(world, ids, actions, command).map_err(|e| vec![e])?;
        all.commands.extend(done.commands);
        all.changes.extend(done.changes);
    }
    // A parent that is missing or a loop in the tree shows only here.
    if let Err(error) = valkyrie_scene::propagate(world) {
        apply::revert(world, &all.changes).map_err(|e| vec![e])?;
        return Err(vec![error]);
    }
    Ok(all)
}

/// What the commands would do and every error they would give, on a copy.
pub(crate) fn try_all(
    world: &World,
    ids: &mut IdSource,
    actions: &[Action],
    commands: &[Command],
) -> (Done, Vec<Error>) {
    let mut copy = world.fork();
    let mut all = Done::default();
    let mut errors = Vec::new();
    for command in commands {
        match apply::apply(&mut copy, ids, actions, command) {
            Ok(done) => {
                all.commands.extend(done.commands);
                all.changes.extend(done.changes);
            }
            Err(error) => errors.push(error),
        }
    }
    if errors.is_empty() {
        errors.extend(valkyrie_scene::propagate(&mut copy).err());
    }
    (all, errors)
}

impl Core {
    /// New code and data files. Everything that can fail is tried before anything changes.
    fn reload(&mut self, next: &Reload) -> Result<Vec<String>> {
        let input = next.input.as_deref().map(Input::from_json).transpose()?.unwrap_or_default();
        let tuning = next.tuning.as_deref().map(Tuning::from_json).transpose()?.unwrap_or_default();
        let before = self.files.1.as_deref().map(Tuning::from_json).transpose()?.unwrap_or_default();
        let mut report = self.engine.reload(next.game.clone())?;
        let world = self.engine.world_mut();
        if let Some(live) = world.resource_mut::<Tuning>() {
            report.extend(live.adopt(&before, tuning));
        }
        if let Some(live) = world.resource_mut::<Input>() {
            live.adopt(input);
        }
        self.files = (next.input.clone(), next.tuning.clone());
        Ok(report)
    }

    pub fn fork(&self) -> Result<Core> {
        Ok(Core {
            engine: self.engine.fork()?,
            ids: self.ids,
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            rules: self.rules.clone(),
            memory: self.memory.clone(),
            files: self.files.clone(),
            reported: Vec::new(),
        })
    }

    pub fn tick_number(&self) -> u64 {
        self.engine.world().clock().tick().0
    }

    /// Carries out an op. Returns what it did to the World, and the plain commands of it.
    pub fn play(&mut self, actions: &[Action], op: &Op) -> std::result::Result<(Arc<Step>, Vec<Command>), Vec<Error>> {
        let tick = self.tick_number();
        let before = self.engine.world().change_stamp();
        let step = |label: &str, by: &str, changes, stamps, did| {
            Arc::new(Step { label: label.to_string(), by: by.to_string(), tick, changes, stamps, did })
        };
        let nothing = || (step("", "", Vec::new(), (before, before), None), Vec::new());
        match op {
            Op::Written(written) => {
                let read = self.read(written).map_err(|e| vec![e])?;
                self.play(actions, &read)
            }
            Op::Apply { by, label, commands } => {
                let done = batch(self.engine.world_mut(), &mut self.ids, actions, commands)?;
                let stamps = (before, self.engine.world().change_stamp());
                let applied = step(label, by, done.changes, stamps, None);
                if !applied.changes.is_empty() {
                    self.undo.push(applied.clone());
                    self.redo.clear();
                }
                Ok((applied, done.commands))
            }
            Op::Undo { by } | Op::Redo { by } => {
                let back = matches!(op, Op::Undo { .. });
                let did = if back { "undo" } else { "redo" };
                let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
                let Some(original) = from.last().cloned() else {
                    let fix = "there is only something to take back after a change";
                    return Err(vec![Error::new("api.nothing_there", format!("there is nothing to {did}"), fix)]);
                };
                let attempt = |world: &mut World| {
                    if back {
                        apply::revert(world, &original.changes)?;
                    } else {
                        apply::redo(world, &original.changes)?;
                    }
                    valkyrie_scene::propagate(world)
                };
                let world = self.engine.world_mut();
                // Tried on a copy: the entity may be gone since.
                attempt(&mut world.fork()).map_err(|e| vec![e])?;
                attempt(world).map_err(|e| vec![e])?;
                from.pop();
                to.push(original.clone());
                let stamps = (before, self.engine.world().change_stamp());
                let changes = if back { apply::inverse(&original.changes) } else { original.changes.clone() };
                Ok((step(&original.label, by, changes, stamps, Some(did)), Vec::new()))
            }
            Op::Ids(count) => {
                // One request cannot hand out more than a fraction of this.
                if count.saturating_sub(self.ids.state().1) > MOST_IDS {
                    let fix = "record the journal again";
                    let message = "the journal cannot be read: it hands out too many IDs at once";
                    return Err(vec![Error::new("api.bad_journal", message, fix)]);
                }
                while self.ids.state().1 < *count {
                    self.ids.next_id();
                }
                Ok(nothing())
            }
            Op::Reload(next) => {
                self.reported = self.reload(next).map_err(|e| vec![e])?;
                Ok(nothing())
            }
            Op::Rebuild => {
                self.engine.world_mut().drop_caches();
                Ok(nothing())
            }
            Op::Rule(rule) => {
                self.memory.forget(&rule.name);
                self.rules.retain(|r| r.name != rule.name);
                self.rules.push(rule.clone());
                Ok(nothing())
            }
            Op::Unrule(name) => {
                self.memory.forget(name);
                self.rules.retain(|r| &r.name != name);
                Ok(nothing())
            }
        }
    }

    /// An op of a journal file, read with the components there are now.
    fn read(&self, written: &Json) -> Result<Op> {
        let world = self.engine.world();
        if !written["rule"].is_null() {
            return Ok(Op::Rule(Rule::from_json(world, &written["rule"])?));
        }
        let bad = |what: &str| {
            let message = format!("the journal cannot be read: {what}");
            Error::new("api.bad_journal", message, "record the journal again")
        };
        let text = |key: &str| written[key].as_str().map(String::from).ok_or_else(|| bad("a string is missing"));
        let commands = written["commands"].as_array().ok_or_else(|| bad("an op is of no kind"))?;
        let commands = commands.iter().map(|c| Command::from_json(world, &[], c)).collect::<Result<_>>()?;
        Ok(Op::Apply { by: text("by")?, label: text("label")?, commands })
    }

    /// Checks `rules` from here on. A rule that is the same as before keeps counting.
    pub fn use_rules(&mut self, rules: &[Rule]) {
        for rule in rules {
            if !self.rules.contains(rule) {
                self.memory.forget(&rule.name);
            }
        }
        self.rules = rules.to_vec();
    }

    /// Runs one tick and checks the rules.
    pub fn tick(&mut self) -> Result<Vec<Failure>> {
        let tick = self.tick_number();
        let before = rules::before(&self.rules, self.engine.world())?;
        self.engine.tick()?;
        rules::check(&self.rules, self.engine.world(), &before, &mut self.memory, tick)
    }
}

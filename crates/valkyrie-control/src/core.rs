//! Everything a checkpoint holds, and the one way it changes: an op or a tick. The live
//! session, a replay and a branch all go through here, which is why they agree.

use crate::apply::{self, Done};
use crate::command::{Action, Command};
use crate::journal::Op;
use crate::rules::{self, Failure, Memory, Rule};
use std::sync::Arc;
use valkyrie_core::{Error, IdSource, Result};
use valkyrie_ecs::World;
use valkyrie_engine::Engine;
use valkyrie_scene::Change;

/// One applied transaction, for undo and for history.
pub(crate) struct Step {
    pub label: String,
    pub by: String,
    pub tick: u64,
    pub changes: Vec<Change>,
    /// The World's change stamps before and after, to tell its writes from those of systems.
    pub stamps: (u64, u64),
}

pub(crate) struct Core {
    pub engine: Engine,
    pub ids: IdSource,
    pub undo: Vec<Arc<Step>>,
    pub redo: Vec<Arc<Step>>,
    pub rules: Vec<Rule>,
    pub memory: Memory,
}

/// Applies commands as one: either all of them, or the World is untouched and every error is
/// returned. More than one is tried on a copy first, so that a refused batch leaves no trace.
pub(crate) fn batch(
    world: &mut World,
    ids: &mut IdSource,
    actions: &[Action],
    commands: &[Command],
) -> std::result::Result<Done, Vec<Error>> {
    if commands.len() > 1 {
        let (_, errors) = try_all(world, &mut ids.clone(), actions, commands);
        if !errors.is_empty() {
            return Err(errors);
        }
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
    pub fn fork(&self) -> Result<Core> {
        Ok(Core {
            engine: self.engine.fork()?,
            ids: self.ids.clone(),
            undo: self.undo.clone(),
            redo: self.redo.clone(),
            rules: self.rules.clone(),
            memory: self.memory.clone(),
        })
    }

    pub fn tick_number(&self) -> u64 {
        self.engine.world().clock().tick().0
    }

    /// Carries out an op. Returns the step that was applied or taken back.
    pub fn play(&mut self, actions: &[Action], op: &Op) -> std::result::Result<(Arc<Step>, Vec<Command>), Vec<Error>> {
        let tick = self.tick_number();
        let before = self.engine.world().change_stamp();
        match op {
            Op::Apply { by, label, commands } => {
                let done = batch(self.engine.world_mut(), &mut self.ids, actions, commands)?;
                let stamps = (before, self.engine.world().change_stamp());
                let step = Arc::new(Step { label: label.clone(), by: by.clone(), tick, changes: done.changes, stamps });
                if !step.changes.is_empty() {
                    self.undo.push(step.clone());
                    self.redo.clear();
                }
                Ok((step, done.commands))
            }
            Op::Undo | Op::Redo => {
                let back = matches!(op, Op::Undo);
                let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
                let Some(step) = from.last().cloned() else {
                    let what = if back { "undo" } else { "redo" };
                    let fix = "there is only something to take back after a change";
                    return Err(vec![Error::new("api.nothing_there", format!("there is nothing to {what}"), fix)]);
                };
                let world = self.engine.world_mut();
                // Tried on a copy: the entity may be gone since.
                let mut copy = world.fork();
                let attempt = |world: &mut World| {
                    if back { apply::revert(world, &step.changes) } else { apply::redo(world, &step.changes) }
                };
                attempt(&mut copy).map_err(|e| vec![e])?;
                attempt(world).and_then(|()| valkyrie_scene::propagate(world)).map_err(|e| vec![e])?;
                from.pop();
                to.push(step.clone());
                Ok((step, Vec::new()))
            }
        }
    }

    /// Runs one tick and checks the rules.
    pub fn tick(&mut self) -> Result<Vec<Failure>> {
        let tick = self.tick_number();
        rules::prepare(&self.rules, self.engine.world(), &mut self.memory)?;
        self.engine.tick()?;
        rules::check(&self.rules, self.engine.world(), &mut self.memory, tick)
    }
}

//! A module's components and systems, in the World and the schedule like the engine's own.

use crate::bytes::{self, Output};
use crate::host::Module;
use std::sync::Arc;
use valkyrie_core::abi::{ComponentDef, SystemDef};
use valkyrie_core::{Error, Result};
use valkyrie_ecs::{
    ComponentSpec, DynAccess, DynColumnAsk, DynQuery, DynRun, DynSystem, FieldKind, FieldSpec, Level, Schedule, World,
};
use valkyrie_engine::{InStage, Stage};

/// A system that has failed this many ticks running is switched off.
pub const SWITCH_OFF_AFTER: u64 = 10;

fn spec(component: &ComponentDef) -> ComponentSpec {
    let fields = component.fields.iter().map(|f| {
        let kind = FieldKind::from(f.kind);
        FieldSpec {
            name: f.name.clone(),
            docs: f.docs.clone(),
            kind,
            units: f.units.clone(),
            min: f.min,
            max: f.max,
            default: if f.default.is_empty() { None } else { kind.read(&f.default) },
        }
    });
    ComponentSpec {
        name: component.name.clone(),
        version: component.version,
        docs: component.docs.clone(),
        fields: fields.collect(),
    }
}

fn stage(system: &SystemDef) -> Result<Stage> {
    Ok(match system.stage.as_str() {
        "game" => Stage::Game,
        "pre_physics" => Stage::PrePhysics,
        "post_physics" => Stage::PostPhysics,
        "animation" => Stage::Animation,
        other => {
            let message = format!("system `{}` asks for the stage `{other}`", system.name);
            let fix = "use game, pre_physics, post_physics or animation";
            return Err(Error::new("script.bad_module", message, fix));
        }
    })
}

impl Module {
    /// Registers the module's components. With the same module again, or one whose components
    /// only changed their docs, ranges or defaults, the values in the World are untouched; a
    /// changed layout is carried over field by field. Returns what could not be carried over.
    ///
    /// ```no_run
    /// use valkyrie_ecs::World;
    /// use valkyrie_script::{Budget, Module};
    ///
    /// let module = Module::load(&std::fs::read("game.wasm").unwrap(), Budget::default())?;
    /// let mut world = World::new(1);
    /// assert!(module.register(&mut world)?.is_empty());
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn register(&self, world: &mut World) -> Result<Vec<String>> {
        // Refused before anything is registered, so that a bad module leaves no trace.
        self.manifest().systems.iter().try_for_each(|s| stage(s).map(drop))?;
        let mut report = Vec::new();
        for component in &self.manifest().components {
            report.extend(world.change_component(&spec(component))?);
        }
        Ok(report)
    }

    /// Adds the module's systems to a schedule, in their stages and in the order they ask for.
    /// The components they name must be registered before the schedule is built.
    ///
    /// ```no_run
    /// use std::sync::Arc;
    /// use valkyrie_ecs::Schedule;
    /// use valkyrie_script::{Budget, Module};
    ///
    /// let module = Arc::new(Module::load(&std::fs::read("game.wasm").unwrap(), Budget::default())?);
    /// let mut schedule = Schedule::new();
    /// Module::add_systems(&module, &mut schedule);
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn add_systems(module: &Arc<Module>, schedule: &mut Schedule) {
        for (index, system) in module.manifest().systems.iter().enumerate() {
            let mut config = schedule.add_dynamic(&system.name, Scripted { module: module.clone(), index });
            if let Ok(stage) = stage(system) {
                config = config.in_stage(stage);
            }
            for name in &system.after {
                config = config.after(name);
            }
            for name in &system.before {
                config = config.before(name);
            }
        }
    }
}

struct Scripted {
    module: Arc<Module>,
    index: usize,
}

impl DynSystem for Scripted {
    fn access(&self) -> DynAccess {
        let system = &self.module.manifest().systems[self.index];
        let named = |fields: &[(String, valkyrie_core::abi::Kind)]| {
            fields.iter().map(|(name, kind)| (name.clone(), FieldKind::from(*kind))).collect::<Vec<_>>()
        };
        let queries = system.queries.iter().map(|query| DynQuery {
            columns: query
                .columns
                .iter()
                .map(|c| DynColumnAsk { component: c.component.clone(), fields: named(&c.fields), write: c.write })
                .collect(),
            with: query.with.clone(),
            without: query.without.clone(),
        });
        DynAccess {
            queries: queries.collect(),
            records: system.records.iter().map(|r| (r.name.clone(), named(&r.fields))).collect(),
            random: system.random,
            // How many ticks running it has failed: kept in the World, so that a replay and a
            // rebuilt run switch it off at the same tick.
            memory: true,
        }
    }

    fn memory_used(&self) -> Option<u64> {
        Some(self.module.memory_used(&self.module.manifest().systems[self.index].name))
    }

    fn run(&mut self, run: &mut DynRun<'_, '_>) {
        let failed = run.memory.as_deref().copied().unwrap_or(0);
        if failed >= SWITCH_OFF_AFTER {
            return;
        }
        let system = &self.module.manifest().systems[self.index];
        let input = bytes::input(system, run);
        // The entity whose value was refused, when it was one.
        let mut culprit = None;
        let done = self.module.call(self.index, &input).and_then(|out| {
            Output::parse(system, &run.queries, &out).map_err(|e| {
                culprit = e.entity();
                crate::host::Failure { code: e.code(), message: e.message().to_string() }
            })
        });
        let now = match &done {
            Ok(_) => 0,
            Err(_) => failed + 1,
        };
        if let Some(memory) = run.memory.as_deref_mut() {
            *memory = now;
        }
        match done {
            Ok(output) => output.apply(run),
            Err(failure) => {
                run.log(Level::Error, culprit, Some(failure.code), failure.message);
                if now == SWITCH_OFF_AFTER {
                    let message = format!(
                        "switched off after failing {SWITCH_OFF_AFTER} ticks running; mend it and load the game again"
                    );
                    run.log(Level::Error, None, Some("script.switched_off"), message);
                }
            }
        }
    }
}

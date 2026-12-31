//! A game that is partly compiled in and partly loaded.

use crate::host::Module;
use std::sync::Arc;
use valkyrie_core::Result;
use valkyrie_ecs::{Schedule, World};
use valkyrie_engine::Game;
use valkyrie_scene::Upgrades;

/// A compiled game with a module of game code on top of it, such as physics with the rules of
/// one driving course.
pub struct ScriptGame {
    base: Arc<dyn Game>,
    module: Arc<Module>,
    name: String,
}

impl ScriptGame {
    /// The components and systems of `base`, then those of `module`.
    ///
    /// ```no_run
    /// use std::sync::Arc;
    /// use valkyrie_engine::{Empty, Engine, Settings};
    /// use valkyrie_script::{Budget, Module, ScriptGame};
    ///
    /// let module = Arc::new(Module::load(&std::fs::read("game.wasm").unwrap(), Budget::default())?);
    /// let engine = Engine::start(Settings::default(), Arc::new(ScriptGame::new(Arc::new(Empty), module)))?;
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn new(base: Arc<dyn Game>, module: Arc<Module>) -> Self {
        // The module is part of what a journal is a record of.
        let name = format!("{}+{:016x}", base.name(), module.hash());
        ScriptGame { base, module, name }
    }

    /// The module.
    pub fn module(&self) -> &Arc<Module> {
        &self.module
    }
}

impl Game for ScriptGame {
    fn name(&self) -> &str {
        &self.name
    }

    fn register(&self, world: &mut World) -> Result<()> {
        self.base.register(world)?;
        self.module.register(world).map(drop)
    }

    fn systems(&self, schedule: &mut Schedule) {
        self.base.systems(schedule);
        Module::add_systems(&self.module, schedule);
    }

    // Only the module is new: what `base` put in the World stays as it is.
    fn reload(&self, world: &mut World) -> Result<Vec<String>> {
        self.module.register(world)
    }

    fn upgrades(&self) -> Upgrades {
        self.base.upgrades()
    }
}

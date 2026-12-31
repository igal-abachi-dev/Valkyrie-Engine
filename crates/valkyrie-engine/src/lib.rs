//! The engine: starts from settings, runs ticks in a fixed order and publishes each finished
//! state.
//!
//! # One tick
//!
//! 1. Commands from outside are applied by whoever drives the engine, before [`Engine::step`].
//! 2. The systems of the game run, stage by stage ([`Stage`]).
//! 3. What systems queued with `Commands` is applied.
//! 4. Positions of moving things are brought up to date and the state is published.
//!
//! # Example
//!
//! ```
//! use valkyrie_engine::{Empty, Engine, Settings};
//! use std::sync::Arc;
//!
//! let mut engine = Engine::start(Settings::default(), Arc::new(Empty))?;
//! engine.step(10)?;
//! assert_eq!(engine.world().clock().tick().0, 10);
//! # Ok::<(), valkyrie_core::Error>(())
//! ```
#![deny(unsafe_code)]

mod capture;
mod devices;
#[cfg(windows)]
mod input;
mod live;
mod play;
mod tuning;
mod view;
#[cfg(windows)]
mod window;

pub use capture::{Photo, Shot};
pub use input::{ActionState, Binding, Input};
pub use live::{Live, Pace, Ticking};
pub use play::{Play, Playable, Played};
pub use tuning::{Tunable, TunedValue, Tuning};
pub use valkyrie_render::{Camera, Capture, Image, Look, Snapshot};
pub use view::{Daylight, FogVolume, Grade, Lens, Light, Material, Model, Viewpoint, snapshot};
pub mod pipe;

/// Runs a game in a window until it is closed, or until [`Play::ticks`] have run.
///
/// Keys and controller reach the game as its actions, once per tick. F1 flies a free camera
/// (W A S D, Q and E, Shift, and the mouse with its right button), F11 or Alt+Enter covers the
/// screen, Alt+F4 closes. While the window is dragged by its frame, the game waits.
///
/// Errors: `engine.no_window` without a Windows desktop, and whatever the card or a tick gives.
///
/// ```no_run
/// use valkyrie_engine::{Play, Playable, play};
///
/// fn run(session: &mut dyn Playable) -> valkyrie_core::Result<()> {
///     let played = play(session, &Play::default())?;
///     println!("{} ticks, {} pictures", played.ticks, played.frames);
///     Ok(())
/// }
/// ```
pub fn play(game: &mut dyn Playable, options: &Play) -> valkyrie_core::Result<Played> {
    #[cfg(windows)]
    return window::run(game, options);
    #[cfg(not(windows))]
    {
        let _ = (game, options);
        let fix = "run it on a Windows PC, or use the null mode";
        Err(Error::new("engine.no_window", "windows are only made on Windows", fix))
    }
}

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path as FilePath;
use std::sync::{Arc, Mutex};
use valkyrie_core::{Clock, Error, Result, ThreadPool};
use valkyrie_ecs::{Schedule, SystemConfig, World};
use valkyrie_scene::{Document, Prefabs, Upgrades};

/// What the engine draws to.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// Nothing is drawn and no graphics card is needed.
    #[default]
    Null,
    /// Pictures without a window: the card is opened at start, so that a PC without one says
    /// so at once. Ticks run as in `Null`.
    Offscreen,
    /// A window, run with [`play`]. Only on Windows; ticks run as in `Null`.
    Window,
}

/// A scene and the prefabs it uses, held as text so that a run can be repeated elsewhere.
#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct SceneSource {
    /// The file name, for messages.
    pub name: String,
    /// The text of the scene.
    pub text: String,
    /// The text of every prefab it may use, by prefab path such as `props/lamp`.
    pub prefabs: BTreeMap<String, String>,
}

impl SceneSource {
    /// Reads a scene and every `.valk` file under its folder, which it may use as prefabs.
    ///
    /// ```
    /// use valkyrie_engine::SceneSource;
    ///
    /// assert_eq!(SceneSource::read("no/such.valk".as_ref()).unwrap_err().code(), "engine.no_scene");
    /// ```
    pub fn read(path: &FilePath) -> Result<Self> {
        let fail = |e: std::io::Error, at: &FilePath| {
            let fix = "give the path of a .valk file that can be read";
            Error::new("engine.no_scene", format!("{}: {e}", at.display()), fix)
        };
        let text = std::fs::read_to_string(path).map_err(|e| fail(e, path))?;
        let root = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(FilePath::new("."));
        let mut prefabs = BTreeMap::new();
        let mut folders = vec![root.to_path_buf()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(&folder).map_err(|e| fail(e, &folder))? {
                let file = entry.map_err(|e| fail(e, &folder))?.path();
                if file.is_dir() {
                    folders.push(file);
                    continue;
                }
                if file.extension().is_none_or(|x| x != "valk") || file == path {
                    continue;
                }
                let Ok(relative) = file.strip_prefix(root) else { continue };
                let name = relative.with_extension("").to_string_lossy().replace('\\', "/");
                prefabs.insert(name, std::fs::read_to_string(&file).map_err(|e| fail(e, &file))?);
            }
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        Ok(SceneSource { name, text, prefabs })
    }

    fn documents(&self) -> std::result::Result<(Document, BTreeMap<String, Document>), Vec<Error>> {
        let scene = Document::parse(&self.name, &self.text)?;
        let mut prefabs = BTreeMap::new();
        for (name, text) in &self.prefabs {
            // A file under the folder that is not a prefab, such as another scene, is skipped;
            // a scene that uses it then says that the prefab is unknown.
            if let Ok(document) = Document::parse(&format!("{name}.valk"), text) {
                prefabs.insert(name.clone(), document);
            }
        }
        Ok((scene, prefabs))
    }
}

/// How to start.
#[derive(Clone, Debug)]
pub struct Settings {
    /// What to draw to.
    pub mode: Mode,
    /// Ticks per simulated second, 1 to 1000.
    pub tick_rate: u32,
    /// Worker threads; 0 for one per logical processor.
    pub threads: usize,
    /// The seed of every random stream and of entity IDs.
    pub seed: u64,
    /// The scene to load, if any.
    pub scene: Option<SceneSource>,
    /// The text of the game's binding file (see [`Input::from_json`]), if it has one.
    pub input: Option<String>,
    /// The text of the game's tuning file (see [`Tuning::from_json`]), if it has one.
    pub tuning: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { mode: Mode::Null, tick_rate: 60, threads: 0, seed: 1, scene: None, input: None, tuning: None }
    }
}

/// A game: its components, its starting resources and its systems.
pub trait Game: Send + Sync {
    /// Its name, kept in journals so that a replay uses the same game.
    fn name(&self) -> &str;

    /// Registers components and inserts the resources a new World starts with.
    fn register(&self, world: &mut World) -> Result<()>;

    /// Adds the systems. Called again for every fork of the engine.
    fn systems(&self, schedule: &mut Schedule);

    /// Takes over a World that an earlier build of this game has been running: registers what
    /// is new, carries changed components over by field name, and returns what could not be
    /// carried over. Nothing already in the World is started afresh. A game that is compiled
    /// into the program cannot be reloaded.
    fn reload(&self, _: &mut World) -> Result<Vec<String>> {
        let fix = "only game code loaded at run time can be changed while running";
        Err(Error::new("engine.cannot_reload", format!("`{}` cannot be reloaded", self.name()), fix))
    }

    /// The steps that bring old scene data up to date.
    fn upgrades(&self) -> Upgrades {
        Upgrades::default()
    }
}

/// A game with nothing in it.
pub struct Empty;

impl Game for Empty {
    fn name(&self) -> &str {
        "empty"
    }

    fn register(&self, _: &mut World) -> Result<()> {
        Ok(())
    }

    fn systems(&self, _: &mut Schedule) {}
}

/// The named points of a tick, in order.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Stage {
    /// Caches built from the World catch up with it, before game code asks them anything.
    Prepare,
    /// Game code and AI.
    Game,
    /// Vehicles, characters and forces, before physics.
    PrePhysics,
    /// The physics step.
    Physics,
    /// Moved bodies are copied back.
    PostPhysics,
    /// Animation, triggers and positions of moving things.
    Animation,
    /// Cameras follow what has moved.
    Camera,
}

impl Stage {
    /// All stages, in the order they run.
    pub const ALL: [Stage; 7] = [
        Stage::Prepare,
        Stage::Game,
        Stage::PrePhysics,
        Stage::Physics,
        Stage::PostPhysics,
        Stage::Animation,
        Stage::Camera,
    ];

    fn marker(self) -> &'static str {
        match self {
            Stage::Prepare => "stage.prepare",
            Stage::Game => "stage.game",
            Stage::PrePhysics => "stage.pre_physics",
            Stage::Physics => "stage.physics",
            Stage::PostPhysics => "stage.post_physics",
            Stage::Animation => "stage.animation",
            Stage::Camera => "stage.camera",
        }
    }
}

const END: &str = "stage.end";

/// Places a system in a stage.
///
/// ```
/// use valkyrie_engine::{InStage, Stage};
/// use valkyrie_ecs::Schedule;
///
/// let mut schedule = Schedule::new();
/// schedule.add("think", || {}).in_stage(Stage::Game);
/// ```
pub trait InStage {
    /// This system runs within that stage.
    fn in_stage(self, stage: Stage) -> Self;
}

impl InStage for SystemConfig<'_> {
    fn in_stage(self, stage: Stage) -> Self {
        let next = Stage::ALL.iter().position(|s| *s == stage).and_then(|i| Stage::ALL.get(i + 1));
        self.after(stage.marker()).before(next.map_or(END, |s| s.marker()))
    }
}

fn schedule_of(game: &dyn Game) -> Schedule {
    let mut schedule = Schedule::new();
    let mut previous = None;
    for marker in Stage::ALL.iter().map(|s| s.marker()).chain([END]) {
        let config = schedule.add(marker, || {});
        if let Some(previous) = previous {
            config.after(previous);
        }
        previous = Some(marker);
    }
    game.systems(&mut schedule);
    schedule
}

/// The state after a finished tick, for readers on other threads.
pub struct Published {
    /// The tick that will run next.
    pub tick: u64,
    /// A copy of the World as the last tick left it.
    pub world: World,
}

/// Reads the newest finished state. Cheap to clone and to keep on another thread.
#[derive(Clone)]
pub struct Reader(Arc<Mutex<Arc<Published>>>);

impl Reader {
    /// The newest finished state. It does not change once handed out.
    pub fn latest(&self) -> Arc<Published> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// Every this many ticks, text and lists that no component points to are freed.
const COLLECT_EVERY: u64 = 60;

/// A running engine.
pub struct Engine {
    world: World,
    schedule: Schedule,
    game: Arc<dyn Game>,
    pool: Arc<ThreadPool>,
    mode: Mode,
    reader: Option<Reader>,
    failed: Option<Error>,
    #[cfg(windows)]
    darkroom: Option<capture::darkroom::Darkroom>,
}

impl Engine {
    /// Builds the World and the schedule and loads the scene. Every mistake in the scene is in
    /// the errors; the first is returned by `?`.
    pub fn start(settings: Settings, game: Arc<dyn Game>) -> Result<Self> {
        Engine::start_all(settings, game).map_err(|mut errors| errors.remove(0))
    }

    /// Like [`Engine::start`], with every error.
    pub fn start_all(settings: Settings, game: Arc<dyn Game>) -> std::result::Result<Self, Vec<Error>> {
        if settings.mode == Mode::Window && !cfg!(windows) {
            let fix = "use the null or the offscreen mode";
            let message = format!("the {:?} mode is not available", settings.mode);
            return Err(vec![Error::new("engine.no_such_mode", message, fix)]);
        }
        let threads = match settings.threads {
            0 => std::thread::available_parallelism().map_or(1, |n| n.get()).min(256),
            n => n,
        };
        let pool = Arc::new(ThreadPool::new(threads).map_err(|e| vec![e])?);
        let mut world = World::new(settings.seed);
        world.use_pool(pool.clone());
        *world.clock_mut() = Clock::new(settings.tick_rate).map_err(|e| vec![e])?;
        valkyrie_scene::register(&mut world).map_err(|e| vec![e])?;
        let input = settings.input.as_deref().map(Input::from_json).transpose().map_err(|e| vec![e])?;
        let tuning = settings.tuning.as_deref().map(Tuning::from_json).transpose().map_err(|e| vec![e])?;
        world.insert_resource(input.unwrap_or_default());
        world.insert_resource(tuning.unwrap_or_default());
        world.publish::<Input>().map_err(|e| vec![e])?;
        world.publish::<Tuning>().map_err(|e| vec![e])?;
        world.register::<Model>().map_err(|e| vec![e])?;
        world.register::<Viewpoint>().map_err(|e| vec![e])?;
        world.register::<Material>().map_err(|e| vec![e])?;
        world.register::<Light>().map_err(|e| vec![e])?;
        world.register::<FogVolume>().map_err(|e| vec![e])?;
        world.register::<Daylight>().map_err(|e| vec![e])?;
        world.register::<Lens>().map_err(|e| vec![e])?;
        world.register::<Grade>().map_err(|e| vec![e])?;
        game.register(&mut world).map_err(|e| vec![e])?;
        if let Some(source) = &settings.scene {
            let (scene, prefabs) = source.documents()?;
            let prefabs: &dyn Prefabs = &prefabs;
            valkyrie_scene::load(&mut world, &scene, prefabs, &game.upgrades())?;
        }
        valkyrie_scene::propagate(&mut world).map_err(|e| vec![e])?;
        let mut schedule = schedule_of(&*game);
        schedule.build(&mut world).map_err(|e| vec![e])?;
        #[cfg(windows)]
        let darkroom = match settings.mode {
            Mode::Offscreen => Some(capture::darkroom::Darkroom::open().map_err(|e| vec![e])?),
            _ => None,
        };
        Ok(Engine {
            world,
            schedule,
            game,
            pool,
            mode: settings.mode,
            reader: None,
            failed: None,
            #[cfg(windows)]
            darkroom,
        })
    }

    /// Changes the game's code between two ticks. The state stays; only what game code kept
    /// about itself, such as how often a system has failed, starts afresh. Returns what could
    /// not be carried over. When it fails, nothing has changed.
    pub fn reload(&mut self, game: Arc<dyn Game>) -> Result<Vec<String>> {
        // Tried on a copy, so that a build that cannot be taken over leaves no half behind.
        let marks = self.schedule.marks();
        let mut trial = self.world.fork();
        game.reload(&mut trial)?;
        schedule_of(&*game).resume(&mut trial, &marks)?;

        let report = game.reload(&mut self.world)?;
        let mut schedule = schedule_of(&*game);
        schedule.resume(&mut self.world, &marks)?;
        for (system, _) in &marks {
            self.world.forget_system_memory(system);
        }
        self.schedule = schedule;
        self.game = game;
        Ok(report)
    }

    /// A second engine with the same state, to run on without touching this one.
    pub fn fork(&self) -> Result<Self> {
        let mut world = self.world.fork();
        let mut schedule = schedule_of(&*self.game);
        schedule.resume(&mut world, &self.schedule.marks())?;
        Ok(Engine {
            world,
            schedule,
            game: self.game.clone(),
            pool: self.pool.clone(),
            mode: self.mode,
            reader: None,
            failed: self.failed.clone(),
            // A copy for trying things out opens its own card if it ever takes a picture.
            #[cfg(windows)]
            darkroom: None,
        })
    }

    /// Runs one tick. After a tick has failed the engine takes no more, so that nothing builds
    /// on a half-applied state.
    pub fn tick(&mut self) -> Result<()> {
        if let Some(first) = &self.failed {
            let fix = "restore to a tick before the failure, or start again";
            let message = format!("the engine stopped after: {}", first.message());
            return Err(Error::new("engine.stopped", message, fix));
        }
        // A panic in a system must not take the whole session down with it. The World may be
        // half changed afterwards, so the engine stops like after any other failure.
        let (world, schedule) = (&mut self.world, &mut self.schedule);
        let ran = catch_unwind(AssertUnwindSafe(|| {
            // Before the tick: the events of the last one are cleared by it, and nothing else
            // may point at text or a list from outside a component. Counted by the World's
            // clock, so that a replay frees at the same ticks.
            // Before any system: what was just pressed and let go.
            if let Some(input) = world.resource_mut::<Input>() {
                input.sample();
            }
            if world.clock().tick().0.is_multiple_of(COLLECT_EVERY) {
                world.collect_garbage();
            }
            valkyrie_scene::propagate(world)?;
            schedule.run(world)?;
            valkyrie_scene::propagate(world)
        }))
        .unwrap_or_else(|panic| {
            let said = panic.downcast_ref::<&str>().map(|s| (*s).to_string());
            let said = said.or_else(|| panic.downcast_ref::<String>().cloned()).unwrap_or_default();
            let fix = "fix the system, then restore to a tick before this one";
            Err(Error::new("engine.system_panicked", format!("a system panicked: {said}"), fix))
        });
        // A tick that failed is half done, and readers never see one.
        match &ran {
            Ok(()) => self.publish(),
            Err(error) => self.failed = Some(error.clone()),
        }
        ran
    }

    /// Runs `ticks` ticks as fast as they go.
    pub fn step(&mut self, ticks: u64) -> Result<()> {
        (0..ticks).try_for_each(|_| self.tick())
    }

    /// Runs until `done` is true after a tick, or `limit` ticks have run. Returns how many ran
    /// and whether `done` was reached.
    pub fn run_until(&mut self, limit: u64, mut done: impl FnMut(&World) -> bool) -> Result<(u64, bool)> {
        for ran in 1..=limit {
            self.tick()?;
            if done(&self.world) {
                return Ok((ran, true));
            }
        }
        Ok((limit, false))
    }

    /// The state.
    pub fn world(&self) -> &World {
        &self.world
    }

    /// The state, to change between ticks.
    pub fn world_mut(&mut self) -> &mut World {
        &mut self.world
    }

    /// The schedule, for its timings and for who wrote what.
    pub fn schedule(&self) -> &Schedule {
        &self.schedule
    }

    /// The game being run.
    pub fn game(&self) -> &Arc<dyn Game> {
        &self.game
    }

    /// Why the engine takes no more ticks, when one has failed.
    ///
    /// ```
    /// use valkyrie_engine::{Engine, Settings};
    ///
    /// let engine = Engine::start(Settings::default(), std::sync::Arc::new(valkyrie_engine::Empty))?;
    /// assert!(engine.stopped().is_none());
    /// # Ok::<(), valkyrie_core::Error>(())
    /// ```
    pub fn stopped(&self) -> Option<&Error> {
        self.failed.as_ref()
    }

    /// Worker threads.
    pub fn threads(&self) -> usize {
        self.pool.threads()
    }

    /// A reader of finished states. From the first call on, every tick publishes a copy. When
    /// the first call comes after a failed tick there is no whole state left, and the reader
    /// holds an empty World at tick 0.
    pub fn reader(&mut self) -> Reader {
        if self.reader.is_none() {
            let now = match self.failed {
                None => Published { tick: self.world.clock().tick().0, world: self.world.fork() },
                Some(_) => Published { tick: 0, world: World::new(0) },
            };
            self.reader = Some(Reader(Arc::new(Mutex::new(Arc::new(now)))));
        }
        self.reader.clone().expect("made above")
    }

    fn publish(&self) {
        let Some(reader) = &self.reader else { return };
        let now = Arc::new(Published { tick: self.world.clock().tick().0, world: self.world.fork() });
        *reader.0.lock().unwrap_or_else(|e| e.into_inner()) = now;
    }

    /// Ends the run and gives the World, which stays readable after a failure.
    pub fn shutdown(self) -> (World, Option<Error>) {
        (self.world, self.failed)
    }
}

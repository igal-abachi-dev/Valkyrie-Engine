//! What systems say. Lines from systems that run side by side are kept in the order of the
//! schedule, so two runs write the same log.

use crate::resource::Resource;
use crate::system::{Setup, SystemParam};
use crate::world::World;
use std::collections::VecDeque;
use valkyrie_core::{Error, Hasher64, Result, StableId, Tick};

/// The most lines a World keeps; older ones are dropped.
pub const LOG_LINES: usize = 10_000;

/// How much a line matters.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    /// Something happened.
    Info,
    /// Something looks wrong.
    Warn,
    /// Something failed.
    Error,
}

/// One line.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct LogLine {
    /// Counts from 1 over the life of the World; lines can be read "since" a number.
    pub number: u64,
    /// The tick it was written in.
    pub tick: Tick,
    /// How much it matters.
    pub level: Level,
    /// The system that wrote it.
    pub system: String,
    /// The entity it is about.
    pub entity: Option<StableId>,
    /// The code of an error.
    pub code: Option<&'static str>,
    /// What it says.
    pub message: String,
}

/// The log of a World. It is not part of the state hash.
#[derive(Clone, Default)]
pub struct Logs {
    lines: VecDeque<LogLine>,
    written: u64,
}

impl Logs {
    /// The lines kept, oldest first.
    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &LogLine> + ExactSizeIterator {
        self.lines.iter()
    }

    /// The number of the newest line, 0 before the first.
    pub fn newest(&self) -> u64 {
        self.written
    }

    pub(crate) fn push(&mut self, mut line: LogLine) {
        self.written += 1;
        line.number = self.written;
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}

impl Resource for Logs {
    const NAME: &'static str = "Logs";

    fn hash(&self, _: &mut Hasher64) {}
}

/// Lines one system wrote during one tick.
pub(crate) type LogBuffer = Vec<(Level, Option<StableId>, Option<&'static str>, String)>;

/// Writes to the World's log from a system.
///
/// ```
/// use valkyrie_ecs::{Log, Schedule, World};
///
/// fn hello(mut log: Log) {
///     log.info(None, "ran");
/// }
///
/// let mut world = World::new(1);
/// let mut schedule = Schedule::new();
/// schedule.add("hello", hello);
/// schedule.run(&mut world)?;
/// let line = world.logs().lines().next().unwrap();
/// assert_eq!((line.system.as_str(), line.message.as_str()), ("hello", "ran"));
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Log<'w> {
    buffer: &'w mut LogBuffer,
}

impl<'w> Log<'w> {
    pub(crate) fn new(buffer: &'w mut LogBuffer) -> Self {
        Log { buffer }
    }

    /// Notes something.
    pub fn info(&mut self, entity: Option<StableId>, message: impl Into<String>) {
        self.buffer.push((Level::Info, entity, None, message.into()));
    }

    /// Notes something that looks wrong.
    pub fn warn(&mut self, entity: Option<StableId>, message: impl Into<String>) {
        self.buffer.push((Level::Warn, entity, None, message.into()));
    }

    /// Keeps an error as data: its code, message, entity and fix.
    pub fn error(&mut self, error: &Error) {
        let message = format!("{}; {}", error.message(), error.fix());
        self.buffer.push((Level::Error, error.entity(), Some(error.code()), message));
    }
}

impl SystemParam for Log<'_> {
    type Item<'w> = Log<'w>;

    fn setup(setup: &mut Setup<'_>) -> Result<()> {
        setup.take_log()
    }

    fn take<'w>(given: &mut crate::system::Given<'w>) -> Self::Item<'w> {
        Log::new(given.log())
    }
}

impl World {
    /// What systems have written.
    pub fn logs(&self) -> &Logs {
        static EMPTY: std::sync::LazyLock<Logs> = std::sync::LazyLock::new(Logs::default);
        self.resource::<Logs>().unwrap_or(&EMPTY)
    }

    /// Adds a line from outside any system, such as from the engine itself.
    pub fn write_log(&mut self, level: Level, system: &str, entity: Option<StableId>, message: impl Into<String>) {
        if self.resource::<Logs>().is_none() {
            self.insert_resource(Logs::default());
        }
        let tick = self.clock().tick();
        let line =
            LogLine { number: 0, tick, level, system: system.to_string(), entity, code: None, message: message.into() };
        self.resource_mut::<Logs>().expect("inserted above").push(line);
    }
}

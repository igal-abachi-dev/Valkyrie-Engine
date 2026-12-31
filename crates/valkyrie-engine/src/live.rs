//! Runs a game at its own pace on its own thread while another draws it. This is the one place
//! where the engine reads a clock: it decides when ticks run, never what they do.

use crate::Engine;
use crate::view::snapshot;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use valkyrie_core::{Clock, Error, Result};
use valkyrie_ecs::World;
use valkyrie_render::{Blend, Timeline};

/// What a [`Live`] runs: the engine, or something that wraps it, such as a session that records.
pub trait Ticking: Send + 'static {
    /// Runs one tick.
    fn tick(&mut self) -> Result<()>;
    /// The state after it.
    fn state(&mut self) -> &mut World;
}

impl Ticking for Engine {
    fn tick(&mut self) -> Result<()> {
        Engine::tick(self)
    }

    fn state(&mut self) -> &mut World {
        self.world_mut()
    }
}

/// How the running game is keeping up.
///
/// ```
/// let pace = valkyrie_engine::Pace::default();
/// assert_eq!(pace.ticks, 0);
/// ```
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Pace {
    /// Ticks run.
    pub ticks: u64,
    /// The longest a tick and copying its picture out took.
    pub slowest: Duration,
    /// Time given up because the ticks could not keep up: the game ran slow by this much.
    pub dropped: Duration,
}

struct Shared {
    timeline: Timeline,
    pace: Pace,
    failed: Option<Error>,
}

type Command<T> = Box<dyn FnOnce(&mut T, Duration) + Send>;

/// A game running beside whoever draws it.
///
/// ```
/// use std::sync::Arc;
/// use std::time::Duration;
/// use valkyrie_engine::{Empty, Engine, Live, Settings};
///
/// let live = Live::start(Engine::start(Settings::default(), Arc::new(Empty))?, 60)?;
/// while live.blend().is_none() {
///     std::thread::sleep(Duration::from_millis(1));
/// }
/// let (engine, failed) = live.stop();
/// assert!(failed.is_none() && engine.world().clock().tick().0 >= 1);
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
pub struct Live<T: Ticking = Engine> {
    thread: Option<JoinHandle<T>>,
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    commands: Sender<Command<T>>,
    started: Instant,
}

fn lock(shared: &Mutex<Shared>) -> std::sync::MutexGuard<'_, Shared> {
    shared.lock().unwrap_or_else(|e| e.into_inner())
}

impl<T: Ticking> Live<T> {
    /// Starts ticking `game` `rate` times a second, 1 to 1000. A tick that fails ends the
    /// ticking; the picture stays.
    ///
    /// ```no_run
    /// # fn run(engine: valkyrie_engine::Engine) -> valkyrie_core::Result<()> {
    /// let live = valkyrie_engine::Live::start(engine, 60)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn start(game: T, rate: u32) -> Result<Live<T>> {
        let clock = Clock::new(rate)?;
        let step = Duration::from_secs(1) / rate;
        let shared =
            Arc::new(Mutex::new(Shared { timeline: Timeline::new(step), pace: Pace::default(), failed: None }));
        let stop = Arc::new(AtomicBool::new(false));
        let (commands, received) = channel();
        let started = Instant::now();
        let thread = {
            let (shared, stop) = (shared.clone(), stop.clone());
            std::thread::Builder::new()
                .name("simulation".into())
                .spawn(move || run(game, clock, step, started, &shared, &stop, &received))
                .map_err(|e| {
                    let fix = "close other programs; the system refused a thread";
                    Error::new("engine.no_thread", format!("the simulation thread did not start: {e}"), fix)
                })?
        };
        Ok(Live { thread: Some(thread), shared, stop, commands, started })
    }

    /// The two ticks to draw now and how far between them. `None` until the first tick is done.
    ///
    /// ```no_run
    /// # fn draw(live: &valkyrie_engine::Live) {
    /// if let Some(blend) = live.blend() {
    ///     let tick = blend.newer.tick;
    /// }
    /// # }
    /// ```
    pub fn blend(&self) -> Option<Blend> {
        let now = self.started.elapsed();
        lock(&self.shared).timeline.at(now)
    }

    /// Time since it started, on the scale of [`Blend::shown`].
    ///
    /// ```no_run
    /// # fn age(live: &valkyrie_engine::Live) {
    /// let now = live.now();
    /// # }
    /// ```
    pub fn now(&self) -> Duration {
        self.started.elapsed()
    }

    /// Does `change` between two ticks, before the next one. It is told when that tick was due,
    /// which is when [`Blend::shown`] reaches its result.
    ///
    /// ```no_run
    /// # fn press(live: &valkyrie_engine::Live) {
    /// live.send(|engine, _due| {
    ///     let input = engine.world_mut().resource_mut::<valkyrie_engine::Input>();
    ///     let _ = input.map(|i| i.set("jump", 1.0));
    /// });
    /// # }
    /// ```
    pub fn send(&self, change: impl FnOnce(&mut T, Duration) + Send + 'static) {
        // The thread is gone only after a failed tick, which `pace` tells.
        let _ = self.commands.send(Box::new(change));
    }

    /// How it is keeping up, and why it stopped if a tick failed.
    ///
    /// ```no_run
    /// # fn check(live: &valkyrie_engine::Live) {
    /// let (pace, failed) = live.pace();
    /// # }
    /// ```
    pub fn pace(&self) -> (Pace, Option<Error>) {
        let shared = lock(&self.shared);
        (shared.pace, shared.failed.clone())
    }

    /// Stops ticking and gives the game back, with the error if a tick failed.
    ///
    /// ```no_run
    /// # fn end(live: valkyrie_engine::Live) {
    /// let (engine, failed) = live.stop();
    /// # }
    /// ```
    pub fn stop(mut self) -> (T, Option<Error>) {
        self.stop.store(true, Ordering::Relaxed);
        let thread = self.thread.take().expect("only `stop` takes it");
        // A panic in a system is caught by the engine; anything else is a fault of the engine.
        let game = thread.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic));
        let failed = lock(&self.shared).failed.clone();
        (game, failed)
    }
}

impl<T: Ticking> Drop for Live<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn run<T: Ticking>(
    mut game: T,
    mut clock: Clock,
    step: Duration,
    started: Instant,
    shared: &Mutex<Shared>,
    stop: &AtomicBool,
    commands: &Receiver<Command<T>>,
) -> T {
    let mut last = Duration::ZERO;
    // Ticks owed by the clock so far, and time given up: together they say when each was due.
    let (mut ticks, mut dropped) = (0_u32, Duration::ZERO);
    while !stop.load(Ordering::Relaxed) {
        let now = started.elapsed();
        let owed = clock.advance(now - last);
        last = now;
        dropped += owed.dropped;
        for _ in 0..owed.steps {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            ticks = ticks.wrapping_add(1);
            let due = step * ticks + dropped;
            let begun = Instant::now();
            for change in commands.try_iter() {
                change(&mut game, due);
            }
            let made = game.tick().and_then(|()| snapshot(game.state()));
            let done = started.elapsed();
            let mut shared = lock(shared);
            match made {
                Ok(picture) => {
                    shared.pace.ticks += 1;
                    shared.pace.slowest = shared.pace.slowest.max(begun.elapsed());
                    shared.pace.dropped = dropped;
                    shared.timeline.push(Arc::new(picture), due, done);
                }
                Err(error) => {
                    shared.failed = Some(error);
                    return game;
                }
            }
        }
        // Until the next tick is due.
        let next = step * (ticks + 1) + dropped;
        std::thread::sleep(next.saturating_sub(started.elapsed()).min(step));
    }
    game
}

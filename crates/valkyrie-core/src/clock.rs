//! The clock counts whole ticks. Time passed is given to it; it never reads a clock itself.

use crate::Error;
use std::time::Duration;

/// The number of a simulation step, from 0.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Tick(pub u64);

/// What [`Clock::advance`] asks the caller to do.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CatchUp {
    /// Ticks to run now.
    pub steps: u32,
    /// Time thrown away because catching up is capped. Report it: the game ran slow.
    pub dropped: Duration,
}

/// Turns passing time into whole ticks, with integer arithmetic, so that nothing drifts.
///
/// ```
/// use valkyrie_core::Clock;
/// use std::time::Duration;
///
/// let mut clock = Clock::new(100)?;
/// assert_eq!(clock.advance(Duration::from_millis(25)).steps, 2);
/// assert_eq!(clock.advance(Duration::from_millis(5)).steps, 1); // 30 ms in all
/// let late = clock.advance(Duration::from_secs(1));
/// assert_eq!((late.steps, late.dropped), (Clock::MAX_CATCH_UP, Duration::from_millis(920)));
/// # Ok::<(), valkyrie_core::Error>(())
/// ```
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Clock {
    rate: u32,
    tick: Tick,
    // Time not yet turned into ticks, in units of 1 / rate nanoseconds: one tick is 1e9.
    waiting: u128,
}

const UNITS_PER_TICK: u128 = 1_000_000_000;

impl Clock {
    /// Ticks per second when a game does not choose.
    pub const DEFAULT_RATE: u32 = 60;
    /// The most ticks one call of `advance` asks for.
    pub const MAX_CATCH_UP: u32 = 8;

    /// `rate` is in ticks per second, from 1 to 1,000.
    pub fn new(rate: u32) -> Result<Self, Error> {
        if !(1..=1000).contains(&rate) {
            return Err(Error::new(
                "core.bad_tick_rate",
                format!("{rate} ticks per second is not possible"),
                "choose a rate from 1 to 1,000; 60 is the default",
            ));
        }
        Ok(Clock { rate, tick: Tick(0), waiting: 0 })
    }

    /// Ticks per second.
    pub fn rate(&self) -> u32 {
        self.rate
    }

    /// The tick being simulated or about to be.
    pub fn tick(&self) -> Tick {
        self.tick
    }

    /// The length of one tick in seconds.
    pub fn step_seconds(&self) -> f32 {
        1.0 / self.rate as f32
    }

    /// Adds time that has passed and says how many ticks to run.
    pub fn advance(&mut self, elapsed: Duration) -> CatchUp {
        self.waiting += elapsed.as_nanos() * u128::from(self.rate);
        let due = self.waiting / UNITS_PER_TICK;
        let steps = due.min(u128::from(Self::MAX_CATCH_UP));
        let lost = due - steps;
        self.waiting -= due * UNITS_PER_TICK;
        let dropped_ns = lost * UNITS_PER_TICK / u128::from(self.rate);
        CatchUp { steps: steps as u32, dropped: Duration::from_nanos(u64::try_from(dropped_ns).unwrap_or(u64::MAX)) }
    }

    /// Counts a finished tick.
    pub fn complete_tick(&mut self) {
        self.tick.0 += 1;
    }
}

impl Default for Clock {
    fn default() -> Self {
        Clock { rate: Self::DEFAULT_RATE, tick: Tick(0), waiting: 0 }
    }
}

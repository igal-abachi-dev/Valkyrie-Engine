//! One system that does its job, and one for each way game code can go wrong. Each of the bad
//! ones does nothing until an entity with its component is there.

use std::hint::black_box;
use valkyrie_game::{Commands, Draw, Log, Query, Random, StableId, Time, component, game, system};

/// Moves along a line.
#[cfg(not(feature = "faster"))]
#[component]
struct Mover {
    /// How fast.
    #[field(units = "m/s", default = 6.0)]
    speed: f32,
    /// How far it has come.
    #[field(units = "m")]
    travelled: f64,
    /// A number drawn every tick.
    #[field(units = "1")]
    drawn: u64,
}

/// The same after an edit, with a new field.
#[cfg(feature = "faster")]
#[component]
struct Mover {
    /// How fast.
    #[field(units = "m/s", default = 6.0)]
    speed: f32,
    /// How far it has come.
    #[field(units = "m")]
    travelled: f64,
    /// A number drawn every tick.
    #[field(units = "1")]
    drawn: u64,
    /// In the second build only.
    #[field(units = "m", default = 100.0)]
    best: f64,
}

/// Loops for ever.
#[component]
struct Spin {
    /// From which tick.
    #[field(units = "1")]
    from: u64,
}

/// Asks for memory without end.
#[component]
struct Bomb {
    /// From which tick.
    #[field(units = "1")]
    from: u64,
}

/// Writes, then panics.
#[component]
struct Crash {
    /// From which tick.
    #[field(units = "1")]
    from: u64,
    /// Ticks it lived through.
    #[field(units = "1")]
    lived: u64,
}

/// Recurses without end.
#[component]
struct Deep {
    /// From which tick.
    #[field(units = "1")]
    from: u64,
}

/// Writes something that is no number.
#[component]
struct Poison {
    /// Where.
    #[field(units = "m")]
    at: f32,
}

/// Writes more than its field may hold.
#[component]
struct Overfill {
    /// How full.
    #[field(units = "1", max = 1.0)]
    level: f32,
}

#[system]
fn fill(tanks: Query<&mut Overfill>) {
    for tank in tanks {
        tank.level += 0.75;
    }
}

/// Left behind by a mover every tenth tick.
#[component]
struct Mark {
    /// The tick.
    #[field(units = "1")]
    tick: u64,
}

#[system]
fn drive(
    movers: Query<(StableId, &mut Mover)>,
    time: Time,
    mut random: Random,
    mut log: Log,
    mut draw: Draw,
    mut commands: Commands,
) {
    for (id, mover) in movers {
        draw.line([0.0; 3], [mover.travelled, 0.0, 0.0], [1.0, 0.0, 0.0]);
        // Nowhere: left out of the picture.
        draw.line([f64::NAN; 3], [0.0; 3], [1.0, 0.0, 0.0]);
        let boost = if cfg!(feature = "faster") { 10.0 } else { 1.0 };
        mover.travelled += f64::from(mover.speed * boost * time.step_seconds);
        mover.drawn = random.next_u64();
        if time.tick == 0 {
            log.info(Some(id), "off it goes");
            draw.lasting(30).text([0.0, 1.0, 0.0], "off", [1.0; 3]);
        }
        if time.tick % 10 == 9 {
            commands.spawn(Mark { tick: time.tick });
        }
    }
}

/// Draws as many lines as it is told to, and counts that it did.
#[component]
struct Scribble {
    /// How many to draw each tick.
    #[field(units = "1")]
    lines: u32,
    /// How often it has run.
    #[field(units = "1")]
    ran: u32,
}

#[system]
fn scribble(sheets: Query<&mut Scribble>, mut draw: Draw) {
    for sheet in sheets {
        sheet.ran += 1;
        for _ in 0..sheet.lines {
            draw.line([0.0; 3], [1.0; 3], [1.0; 3]);
        }
    }
}

#[system]
fn spin(spinners: Query<&Spin>, time: Time) {
    for spin in spinners {
        while time.tick >= spin.from {
            black_box(0);
        }
    }
}

#[system]
fn bomb(bombs: Query<&Bomb>, time: Time) {
    for bomb in bombs {
        let mut hoard = Vec::new();
        while time.tick >= bomb.from {
            // Reserved and never filled: filling would run out of fuel first.
            hoard.push(Vec::<u8>::with_capacity(1 << 20));
            black_box(&hoard);
        }
    }
}

#[system]
fn crash(crashes: Query<&mut Crash>, time: Time, mut commands: Commands) {
    for crash in crashes {
        crash.lived += 1;
        commands.spawn(Mark { tick: 1000 + time.tick });
        assert!(time.tick < crash.from, "the crate is missing");
    }
}

fn down(depth: u64) -> u64 {
    let here = black_box([depth; 64]);
    if black_box(depth) == u64::MAX { 0 } else { down(depth + 1) + here[7] }
}

#[system]
fn deep(deeps: Query<&mut Deep>, time: Time) {
    for deep in deeps {
        if time.tick >= deep.from {
            deep.from = down(0);
        }
    }
}

#[system]
fn poison(poisons: Query<&mut Poison>, time: Time) {
    for poison in poisons {
        poison.at = black_box(time.tick as f32) / black_box(0.0);
    }
}

/// How fast something rises.
#[component]
struct Lift {
    /// Metres a second.
    #[field(units = "m/s", default = 1.0)]
    rate: f32,
}

/// How high it is.
#[component]
struct Height {
    /// Metres.
    #[field(units = "m")]
    at: f64,
}

/// As simple as a system gets: one column read, one written.
#[system]
fn rise(things: Query<(&Lift, &mut Height)>, time: Time) {
    for (lift, height) in things {
        height.at += f64::from(lift.rate * time.step_seconds);
    }
}

game! {
    components: [Mover, Spin, Bomb, Crash, Deep, Poison, Mark, Lift, Height, Overfill, Scribble],
    systems: [drive, scribble, spin, bomb, crash, deep, poison, rise, fill],
}

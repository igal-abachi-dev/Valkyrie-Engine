# How game code talks to the engine

Version 1 of the boundary (M4-01). **Waiting for the person's review.** Every game depends on it, so say what should change before games exist.

## Four choices everything follows from

1. **The module imports nothing.** All it is given comes in one buffer, and all it does goes out in another. There is no call that could work on one entity at a time, no clock, no files, no network, and nothing that differs between two runs.
2. **Every call gets a fresh instance.** What a module keeps in its own memory is gone at the next call, so all state is in components. Saves, replays, checkpoints and reloads need nothing from the module.
3. **Data is matched by name.** A game names the components and fields it uses, and the engine copies only those. A game does not break when the engine adds a field.
4. **Questions are components.** To ask physics what is ahead, a game reads a `RayProbe` that the engine fills. Nothing is asked in the middle of a system, so snapshots and replays cover it.

## Every call a game can make

| What | In a system's parameters | Copied |
|---|---|---|
| Read columns | `Query<&Velocity>` | in |
| Write columns | `Query<&mut VehicleInput>` | in, and back where a row changed |
| Entity IDs | `Query<(Id, &Transform)>` | in |
| Filters | `Query<&Speed, (With<Player>, Without<Parked>)>` | - |
| Create, delete, add, remove | `Commands` | out, applied at the end of the tick |
| What happened | `Events<TriggerEvent>`, `Events<Contact>`, `Events<JointBroke>` | in |
| Player input | `Actions` | in |
| Random numbers | `Random`, the system's own stream | in and out |
| The tick | `Time` | in |
| Log | `Log` | out |
| Drawing for pictures | `Draw` | out |
| Physics questions | a `RayProbe` component | as any column |
| Tuning values | `Tuning`, from the game's `tuning.json` | in |

Not in version 2, the current one: text and list fields, sending events (systems talk through components), and asking a question whose answer arrives in the same system.

## Components

A game's own component appears in the engine's registry with its units, ranges and docs, exactly like one of the engine's, so scenes, commands and agents can use it:

```rust
/// A car the autopilot drives.
#[component]
struct Autopilot {
    /// The speed it aims for.
    #[field(units = "m/s", min = 0.0, max = 60.0, default = 15.0)]
    cruise: f32,
}
```

A view of an engine component names only the fields the game wants:

```rust
#[component(engine = "Velocity")]
struct Velocity {
    linear: [f32; 3],
}
```

## The brake example of `PLAN.md` 4.7

```rust
#[component(engine = "RayProbe")]
struct Ahead {
    distance: f32,
}

#[system]
fn brake_for_obstacles(cars: Query<(&Autopilot, &Speed, &Ahead, &mut Pedals)>) {
    for (pilot, speed, ahead, pedals) in cars {
        let [x, y, z] = speed.linear;
        let stopping = (x * x + y * y + z * z) / (2.0 * BRAKING);
        let close = ahead.distance - pilot.margin < stopping;
        pedals.throttle = if close { 0.0 } else { pilot.throttle };
        pedals.brake = if close { 1.0 } else { 0.0 };
    }
}
```

`Speed` is a view of `Velocity` and `Pedals` one of `VehicleInput`. The whole game is `crates/valk/tests/games/brake.rs`; a test drives a car with it and checks that it stops short of a wall.

## Changing the code of a running game

`reload`, or `valk dev` on every change of a file, builds the folder again and takes the module over between two ticks. Components stay, matched by field name; what had to be dropped or filled in is reported. `input.json` and `tuning.json` are taken over too: a tuned value keeps what it is now unless its file says something new. A build that fails changes nothing. The journal records each reload, so a replay changes the code at the same tick; replaying needs the builds to be loaded, which is the case in the session that recorded it.

## The driving course game on paper

Components of its own: `Course { time: f32, cones_hit: u32, finished: bool }` on one entity, `Cone { hit: bool }`, `Finish {}` on a trigger.

| System | Reads | Writes |
|---|---|---|
| `drive` | `Actions` | `VehicleInput` of the player's car |
| `clock` | `Time` | `Course.time`, until finished |
| `cones` | `Events<Contact>`, IDs of cones | `Cone.hit`, `Course.cones_hit` |
| `finish` | `Events<TriggerEvent>`, IDs of `Finish` | `Course.finished`, a log line |

Nothing is missing for it, and no system keeps anything between ticks.

## The module

| Export | Does |
|---|---|
| `vk_version() -> u32` | The boundary's version. The engine refuses a module with another one, naming both. |
| `vk_buffer(len) -> ptr` | A place for the engine to write `len` bytes. |
| `vk_describe() -> (ptr, len)` | The components it defines and the systems it has. |
| `vk_run(system, len) -> (ptr, len)` | Runs one system on what is in the buffer. |
| `vk_panic() -> (ptr, len)` | After a crash, the panic's message, file and line. |

`(ptr, len)` is one `u64`, the pointer in the upper half. All numbers are little-endian, columns are arrays of one field each. The layout is written once, in `valkyrie_core::abi`, and both sides use it. A module never writes it by hand: `#[system]`, `#[component]` and `game!` do.

## When a game system fails

Its writes, commands and log lines of that call are dropped, the tick goes on, and an error names the system, the message, and the file and line when the module panicked. A system that fails ten ticks running is switched off until the module is loaded again.

A system is stopped when it has used up its **fuel**, a count of the instructions it may run. Unlike a time limit, fuel stops at the same instruction on every machine, so a replay stops it in the same place without being told.

# Write a game

A game is a folder: Rust code that the engine builds for Wasm, a scene and two data files.

```console
valk new mygame
valk script test.json --game mygame      (run from inside mygame: its own test)
valk dev --game mygame --name mygame     (serve it, and reload whenever a file changes)
valk mcp --game mygame                   (the same tools over MCP)
```

| File | What it is |
|---|---|
| `src/lib.rs` | Components, systems, and the `game!` list |
| `main.valk` | The scene a session starts from. Read at the start of a session, not by `reload` |
| `input.json` | Named controls: `{"steer": {"docs": "...", "keys": ["D"], "negative": ["A"], "pad": ["LeftStickX"]}}` |
| `tuning.json` | Numbers: `{"grip": {"value": 1.0, "min": 0.5, "max": 2.0, "units": "1", "docs": "..."}}` |

Every component of the engine (physics, vehicles) is there for the scene and the code: see the
[component reference](../reference/components.md). `call vehicle` makes a car; `scene_save` with
`{"path": "main.valk"}` writes what you built into the game's scene.

## A whole game

Lamps that light up when something enters their trigger, and count how often.

```rust
//! Lamps that count what passes through them.

use valkyrie_game::{Actions, Events, Id, Log, Query, Time, TriggerEvent, component, game, system};

/// A gate that counts. A component needs a doc comment, and so does each field.
#[component]
struct Gate {
    /// How often something went in.
    #[field(units = "1")]
    passes: u32,
    /// Seconds since something last went in. Numbers need a unit.
    #[field(units = "s", default = 1000.0)]
    since: f32,
}

/// A marker has no fields.
#[component]
struct Loud {}

/// A view of an engine component names only the fields the game wants.
#[component(engine = "Transform")]
struct Place {
    position: [f64; 3],
}

/// Systems run in the stage `game`, before physics, unless they say otherwise.
#[system]
fn age(gates: Query<&mut Gate>, time: Time) {
    for gate in gates {
        gate.since += time.step_seconds;
    }
}

/// Contacts and triggers are known after physics, so read them in `post_physics`.
#[system(stage = "post_physics", after = "age")]
fn count(gates: Query<(Id, &mut Gate, &Place)>, events: Events<TriggerEvent>, mut log: Log) {
    for (id, gate, place) in gates {
        if events.read().iter().any(|e| e.entered && e.trigger == id) {
            gate.passes += 1;
            gate.since = 0.0;
            log.info(Some(id), format!("passed at z = {:.1}", place.position[2]));
        }
    }
}

/// The player's controls, by the names in `input.json`. Two systems that write the same
/// component need an order, here `after`: the engine refuses to guess one.
#[system(after = "age")]
fn reset(gates: Query<&mut Gate>, actions: Actions) {
    if actions.pressed("reset") {
        for gate in gates {
            gate.passes = 0;
        }
    }
}

game! {
    components: [Gate, Loud],
    systems: [age, count, reset],
}
```

A gate in the scene is an entity with `Gate`, `Transform`, a shape such as `BoxShape.half` and the
marker `Trigger`. Without `Trigger` the shape is solid; without `RigidBody` it never moves.

## What a system can ask for

| Parameter | What it gives |
|---|---|
| `Query<&A>`, `Query<(Id, &A, &mut B)>` | A row for each entity that has them all |
| `Query<&A, (With<B>, Without<C>)>` | The same, filtered |
| `Commands` | `spawn`, `despawn`, `insert`, `remove`; done at the end of the tick |
| `Events<TriggerEvent>`, `Events<Contact>`, `Events<JointBroke>` | What happened in physics |
| `Actions` | `value`, `down`, `pressed`, `released` of a named control |
| `Tuning` | `get("name")` from `tuning.json` |
| `Time`, `Random`, `Log` | The tick, chance that replays, and the log |
| `Draw` | `line`, `cuboid`, `sphere`, `text` into pictures; `mark(Mark::Decal { .. }, colour)` lays a bullet hole, splat or painted square on surfaces; `lasting(ticks)` to keep them |

A system keeps nothing between ticks: put it in a component. There is no clock but `Time` and no
chance but `Random`. To ask what is ahead, give an entity a `RayProbe` and read its `distance`.

## Things used many times

A prefab is a `.valk` file with one root, in the game folder or below it. Define a lamp once in
`props/lamp.valk`, then place copies in the scene. A copy says only what differs:

```text
entity 0000000000000001
  prefab = "props/lamp"
  Transform.position = [10.0, 0.0, 0.0]

entity 0000000000000002
  prefab = "props/lamp"
  Transform.position = [20.0, 0.0, 0.0]
```

To change a part of one copy, name it by the copy's ID, a slash and the part's ID in the prefab:

```text
entity 0000000000000002/00000000000000bb
  Light.strength = 3.0
```

## Proving it works

- `edit` with `{"op": "input", "action": "reset", "value": 1}` presses a control, exactly as a
  player would; it stays pressed until it is set to 0.
- `journal_save` writes what was done, and `replay` repeats it and compares every tick.
- A rule with `{"check": "no_errors"}` stops `step` when a system fails.

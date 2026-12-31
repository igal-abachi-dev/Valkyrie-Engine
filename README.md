# Valkyrie Engine

**A 3D game engine for Windows, built for AI agents.** Rust, DirectX 12 Ultimate and PhysX 5.

An agent changes the game, runs it without a window, and gets a clear answer: it works, or this rule broke, at this tick, on this object. People play the result.

[![License: BSD 3-Clause](https://img.shields.io/badge/license-BSD_3--Clause-blue.svg)](LICENSE)
![Platform: Windows 11](https://img.shields.io/badge/platform-Windows_11-0078D4)
![Language: Rust](https://img.shields.io/badge/language-Rust-B7410E)
![Graphics: DirectX 12 Ultimate](https://img.shields.io/badge/graphics-DirectX_12_Ultimate-107C10)

a rust game-engine for windows/xbox with DirectX 12 graphics and PhysX 5 TGS solver physics on cpu, hlsl shaders  , the engine is for AI agents to build games rapidly

DX12 + PhysX 5 gives Valkyrie the exact same low-level hardware ceiling 
as Unreal, Unity, and CryEngine, for AAA games,
while avoiding their massive runtime bloat and editor overhead.

it has:
64-bit world, Fixed 60 Hz steps and Work stealing (rayon) queue scheduling for jobs,
32-bit physics and rendering around a local origin

> **Status (December 2026): in development, not released.** The headless core, the agent tools, physics, vehicles, game code in Wasm and a first renderer work; you can drive in the [demo](#try-the-demo). Asset import, world streaming, animation, sound, menus and multiplayer are not built yet. Where this page describes version 1.0, it says *planned*. [`backlog.md`](backlog.md) has every task and its state.

[Why](#why-valkyrie) · [Features](#features) · [Quick start](#quick-start) · [How agents use it](#how-agents-use-it) · [Architecture](#architecture) · [Performance](#performance) · [Documentation](#documentation) · [Contributing](#contributing)

## Why Valkyrie

Most engines are built around an editor and a person with a mouse. An agent can write code for them, but it struggles to tell whether the game still works. Valkyrie is built around that question.

- **Work is checked, not only written.** The same start and the same commands give the same result. Any run can be recorded, replayed and branched, so a fault can be reproduced and several fixes tried from the same moment.
- **Everything is text or plain data.** Scenes merge in git, one field at a time. No editor is needed.
- **Errors say what to do.** Each has a code, the object, the file and line, and a suggested fix.
- **Realistic light without baking.** Shadows, bounce light and reflections are ray traced while the game runs, on an 8 GB graphics card.

| Part | Choice |
| :--- | :--- |
| Platform | Windows 11 first, Xbox possibly later |
| Engine | Rust, our own ECS core |
| Scripts | Rust compiled to Wasm |
| Graphics | DirectX 12 Ultimate, HLSL shaders |
| Physics | PhysX 5 on the processor |

## Why an AI Agent Would Prefer Valkyrie for Fast, License-Free AAA Game Creation

- **Zero License Royalties or Seat Fees:** Unlike Unreal Engine (5% gross revenue royalty above $1M) or Unity (subscription tiers and runtime/enterprise terms), Valkyrie is completely free to build, fork, and ship without commercial overhead or licensing changes.
- **Much Faster Iteration via Headless Check-and-Replay:** this is the biggest advantage. An AI agent cannot efficiently click through Unreal's Blueprint graphs or Unity's visual Inspector, whereas Valkyrie lets an agent run thousands of headless physics, vehicle, and mission rollouts in minutes with deterministic pass/fail grading.
- **Clean, Frozen Rust + Wasm + HLSL Contracts:** Because Valkyrie enforces POD components, a single Rust-to-Wasm gameplay ABI, and standard HLSL shaders—backed by your `.claude/skills` and `fresh-agent-test` gates—an agent writes deterministic, memory-safe gameplay systems on the first pass instead of fighting C++ header bloat or engine version drift.
- **Built-In AAA Open-World Primitives:** Having DX12 Ultimate mesh shaders, visibility buffer, hybrid `RayQuery` lighting, `f64` world origin shifting, and tuned CPU PhysX 5 TGS out of the box is the base for a Tel Aviv-scale open-world game (streaming and assets are planned) without paying Unreal's memory or compile-time tax.


## Features

| Area | What you get | Today |
|---|---|---|
| **Agents** | MCP server and command line with the same tools, transactions with undo, permissions, labelled screenshots, rules checked at every tick | Works |
| **World** | Fast entity system, 64-bit world positions, prefabs with overrides, `.valk` text scenes with a git merge driver | Works |
| **Game code** | Rust compiled to WebAssembly, sandboxed, reloaded while the game runs, values tuned in a file | Works |
| **Graphics** | Mesh shaders, visibility buffer, ray-traced shadows, bounce light and reflections, clouds, day and night, wet roads and puddles, glass, light in fog, colour grade, lens and camera rigs, [nine looks](#nine-looks) | Works in part: upscaling is not judged in motion; cut-out leaves and fences, decals and path tracing are planned |
| **Physics** | PhysX 5 on the processor, so it works with every graphics card. Breakable buildings, ragdolls, joints and ropes | Works; floating objects are planned |
| **Movement** | Cars, motorcycles and tracked vehicles; characters that walk, climb, swing and run along walls | Works |
| **Saves** | Saves that survive a crash | The save crate works; game code cannot save yet |
| **Worlds** | Streaming, city and landscape recipes, terrain, plants placed by rules, weather | Planned |
| **Game systems** | Animation, navigation, 3D sound, particles, menus and text in left-to-right and right-to-left languages | Planned |
| **Multiplayer** | Server decides, client predicts, only nearby changes are sent | Planned |
| **Shipping** | One command to package a game | Planned |

## Crates:
• valkyrie-core & valkyrie-ecs (+ derive): Complete deterministic POD ECS with event logging (log.rs), deterministic replay (replay.rs), live world inspection (inspect.rs), binary snapshots (snapshot.rs), and interface.txt locks.

• valkyrie-scene: Text-first .valk declarative scene format (document.rs, prefab.rs, merge.rs, transform.rs) with exhaustive negative tests (tests/broken/ for bad headers, unknown components/fields, cycles, and out-of-range values) so AI agents get instant, structured error diagnostics instead of silent crashes.

• valkyrie-control: Full transactional agent control plane (session.rs, command.rs, apply.rs, observe.rs, query.rs, journal.rs, rules.rs, tools.rs) allowing an AI agent to query world state, apply edits, enforce scene rules, and roll back mistakes cleanly.

• valkyrie-physics & valkyrie-vehicle: PhysX 5 behind a thin C layer in `native/` (bodies, joints, ragdolls, breaking, characters, queries), and our own vehicle model with presets and driving aids.

• valkyrie-save: crash-safe save files with a backup.

• valkyrie-engine & valk (CLI + MCP Server): Top-level engine runner (pipe.rs) plus the valk binary (mcp.rs, errors.rs, docs.rs) and full agent evaluation suite

• DX12 GPU & Visibility-Buffer Renderer (valkyrie-gpu + valkyrie-render):
	• valkyrie-gpu wraps native DirectX 12 (device.rs, commands.rs, pipeline.rs, resource.rs, shader.rs, frame.rs) with hardware ray-tracing tests (tests/shaders/rays.hlsl), device-lost recovery (tests/lost.rs), and leak checks (tests/leak.rs).
	• valkyrie-render implements a render graph (graph.rs), visibility-buffer shading (shaders/visibility.hlsl, paint.hlsl), live shader hot-reload (reload.rs), offscreen/headless screenshot capture (offscreen.rs, shot.rs), see-through surfaces, fog, colour grade and lens, and a city benchmark (examples/city.rs).
	
• Sandboxed Gameplay & Game SDK (valkyrie-script, valkyrie-game, valkyrie-game-derive):
	• valkyrie-script provides isolated guest execution (host.rs, system.rs, bytes.rs) with resource/stopping guardrails (examples/stopping.rs).
	• valkyrie-game + derive give agents and developers a clean game boundary (docs/game-boundary.md, docs/guides/write-a-game.md) with ready-to-clone project scaffolding (crates/valk/template/ and games/empty/).



## Try the demo

A car on a block course by the sea, drawn by the engine, with day, sunset, night and rain. Double-click `games\demo\view.cmd` after `cargo xtask setup`; the first start builds the engine, which takes a few minutes. Keys are in [`games/demo/Readme.md`](games/demo/Readme.md).

## Nine looks

An agent gives a scene a mood by name, then changes any value of it:

```json
{"op": "call", "name": "look", "args": {"recipe": "neon_rain"}}
```

These are drawn by the engine, all on the same test scene (`tests/images/looks.valk`), and a test draws them again and compares. A look sets the sky, grade, lens, follow camera and the colour of lamps named `key`, `fill` and `accent`. It does not place lamps or props; rain drops, smoke and sparks wait for particles. See [`docs/looks.md`](docs/looks.md).

| | | |
|---|---|---|
| <img alt="The test scene in the torch_woods look" src="tests/images/look-torch_woods.png" /> | <img alt="The test scene in the grey_town look" src="tests/images/look-grey_town.png" /> | <img alt="The test scene in the neon_rain look" src="tests/images/look-neon_rain.png" /> |
| `torch_woods` | `grey_town` | `neon_rain` |
| <img alt="The test scene in the candle_house look" src="tests/images/look-candle_house.png" /> | <img alt="The test scene in the raw_concrete look" src="tests/images/look-raw_concrete.png" /> | <img alt="The test scene in the golden_coast look" src="tests/images/look-golden_coast.png" /> |
| `candle_house` | `raw_concrete` | `golden_coast` |
| <img alt="The test scene in the ink_rain look" src="tests/images/look-ink_rain.png" /> | <img alt="The test scene in the painted_dream look" src="tests/images/look-painted_dream.png" /> | <img alt="The test scene in the smoke_front look" src="tests/images/look-smoke_front.png" /> |
| `ink_rain` | `painted_dream` | `smoke_front` |

## Example: A street in the Tel Aviv scene at sunset, with cars, trees, crates and long soft shadows...

*These five are from the prototype in `spikes/09-combined`, not yet from the engine.*

<img width="2564" height="1500" alt="image" src="https://github.com/user-attachments/assets/8a2a8259-81ed-4381-972b-afe1355d338f" />

<img width="2564" height="1500" alt="image" src="https://github.com/user-attachments/assets/fae2113a-c37a-4525-853f-3766471fa6b2" />

<img width="2564" height="1500" alt="image" src="https://github.com/user-attachments/assets/1819674c-1a53-4869-94e5-b4aff9baf199" />

<img width="2564" height="1500" alt="image" src="https://github.com/user-attachments/assets/c32c1f80-fcbc-4c85-89d8-43d1228f9e7a" />

<img width="2564" height="1500" alt="image" src="https://github.com/user-attachments/assets/d54e959d-18ce-404a-ade3-7edf3e953df6" />



## Quick start

**You need**

- Windows 11
- A DirectX 12 Ultimate graphics card with 8 GB of memory
- [Rust](https://rustup.rs), Visual Studio Build Tools with the Windows SDK, and [Clang](https://releases.llvm.org)

**Build the engine.** In a copy of this repository:

```sh
cargo xtask setup                 # fetch and build PhysX, once
cargo xtask doctor                # check compilers, Windows SDK and graphics driver
cargo install --path crates/valk
```

**Make a game**

```sh
valk new my-game
cd my-game
valk play --game .                # play it in a window
valk dev --game .                 # serve it to an agent; code changes load while it runs
```

**A scene is text**

```
entity 3f2a91c07be4d815

  Model.size = [4.4, 1.3, 1.9]

  Name.name = "crate"

  RigidBody.mass = 1200.0

  Transform.position = [412.5, 0.0, -88.25]
```

**A system is a Rust function**

```rust
#[system]
fn drive(carts: Query<(&mut Cart, &mut Place)>, actions: Actions, tuning: Tuning, time: Time) {
    let step = f64::from(actions.value("accelerate") * tuning.get("cart_speed") * time.step_seconds);
    for (cart, place) in carts {
        place.position[2] += step;
        cart.travelled += step;
    }
}
```

## How agents use it

Add Valkyrie to any MCP client:

```json
{
  "mcpServers": {
    "valkyrie": { "command": "valk", "args": ["mcp"] }
  }
}
```

The agent then works in a loop:

1. **Look:** ask what is in the world, or take a screenshot with names and positions on it.
2. **Change:** edit scenes and code, or send commands in a transaction that can be undone.
3. **Run:** step the game without a window, faster than real time.
4. **Check:** rules, replays and pictures give a pass or a fail.
5. **Explain:** a failure names the tick, the object and the values, and leaves a checkpoint to start from.

Everything an agent can do is also a command:

| Command | Does |
|---|---|
| `valk play` | Play a game in a window |
| `valk run`, `step` | Run it without a window |
| `valk query`, `get`, `patch`, `undo` | Look at the world and change it |
| `valk record`, `replay`, `fork` | Record a run, repeat it exactly, branch from a checkpoint |
| `valk check` | Test the rules of a game |
| `valk merge` | Merge two changed scenes in git |
| `valk api dump` | Every component, tool and error code as JSON |
| `valk cook`, `valk package` | *Planned:* build assets; make a folder you can send to a player |

## Architecture

```mermaid
flowchart TD
    A[Agent, MCP] --> C
    P[Person, command line] --> C
    N[Player, network] --> C
    C[Commands: permissions, journal, undo] --> W
    G[Game code, Wasm] <--> W
    S[Scenes and prefabs, .valk] <--> W
    W[(World: entities and components)] <--> X[Physics, vehicles, characters]
    W <--> Y[Animation, navigation, sound]
    W --> R[Renderer]
    X --> PX[PhysX 5]
    R --> D[DirectX 12]
```

- **The World owns the game state.** Physics, graphics and game code hold copies that can be rebuilt from it.
- **There is one door for changes.** Agents, people, network players and replays all send commands.
- **There is one way to do each thing,** so an agent has less to guess.

| Folder | Holds |
|---|---|
| `crates/` | The engine, one crate per job; shaders are in `crates/valkyrie-render/shaders/` |
| `native/` | The small C++ layer around PhysX |
| `games/demo` | The driving demo |
| `games/empty` | The smallest game, and the template for new ones |
| `games/telaviv` | *Planned:* the reference game, 2 km of Tel Aviv to walk, drive and break |
| `tests/` | Recorded runs, reference pictures and agent tasks |
| `spikes/` | The experiments behind the design |

## The reference game

*Planned (M8).* A slice of Tel Aviv made from map data and rules, with traffic, people, a marina and buildings that break. It will be the engine's largest test.

| | |
|---|---|
| <img alt="The beach at sunset with umbrellas and palms" src="https://github.com/user-attachments/assets/fae2113a-c37a-4525-853f-3766471fa6b2" /> | <img alt="The marina and its breakwater from above" src="https://github.com/user-attachments/assets/1819674c-1a53-4869-94e5-b4aff9baf199" /> |
| <img alt="The city at night from the sea, with lit windows and street lamps" src="https://github.com/user-attachments/assets/c32c1f80-fcbc-4c85-89d8-43d1228f9e7a" /> | <img alt="Glass towers above the coast at midday" src="https://github.com/user-attachments/assets/d54e959d-18ce-404a-ade3-7edf3e953df6" /> |

<img alt="Two cars and scattered crates at a street corner, next to a building with people in its rooms" src="https://github.com/user-attachments/assets/08209fe5-9397-470d-9a86-681118af537e" />

*Pictures from the prototype in `spikes/09-combined`.*

## Performance

The engine is held to fixed limits on its minimum PC: an RTX 2070 SUPER with 8 GB and a Ryzen 9 5900X, drawing at 1080p and upscaling to 1440p.

| | Limit |
|---|---|
| Frame rate | 60 frames per second |
| Graphics time, typical | 13 ms |
| Graphics time, slowest 1% | 16.6 ms |
| Graphics memory | 6 GB |
| Game logic and physics, per tick | 10 ms |
| Changed game code until it runs | 2 seconds |

How we chose each part, with every measurement and its limits, is in [`spikes.md`](spikes.md). Speed depends on the scene, so measure your own with `cargo xtask bench`.

## What it is not

- **No graphical editor.** Scenes are edited by agents, in a text editor, or by tools you build on the commands.
- **Windows only.** Linux, mobile and consoles are not supported.
- **Not for old graphics cards.** Mesh shaders and ray tracing are required.
- **Not made for 2D games.**

## Documentation

| Read | For |
|---|---|
| [`docs/`](docs) | Guides, and a reference generated from the code |
| [`PLAN.md`](PLAN.md) | Design, reasons and risks |
| [`spikes.md`](spikes.md) | Measurements behind the design |
| [`oss-insights.md`](oss-insights.md) | What we learned from other engines |
| [`backlog.md`](backlog.md) | Work, by milestone |
| [`AGENTS.md`](AGENTS.md) | Rules for people and agents working on the engine |

## Contributing

People and agents follow the same rules, in [`AGENTS.md`](AGENTS.md). In short: take a task from the backlog, write the failing test first, and run

```sh
cargo xtask check
```

before you propose a change. It covers formatting, lints, tests, repeatable results, licences and unsafe code.

Do not submit code copied or translated from Unreal Engine or Unity.

## License

Valkyrie Engine is released under the [BSD 3-Clause License](LICENSE). Your games are yours.

It builds on the work of others:

- [PhysX](https://github.com/NVIDIA-Omniverse/PhysX) by NVIDIA, BSD 3-Clause.
- [Jolt Physics](https://github.com/jrouwe/JoltPhysics) by Jorrit Rouwe, MIT. Our vehicle module follows its vehicle model.
- [OpenStreetMap](https://www.openstreetmap.org/copyright) contributors, ODbL, for the Tel Aviv map data.
- [Poly Haven](https://polyhaven.com), CC0, for textures and models.

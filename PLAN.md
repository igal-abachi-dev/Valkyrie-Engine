# Valkyrie Engine: plan

Written 30 December 2026 from `idea.md` (the vision), `oss-insights.md` (what other engines do) and `spikes.md` (what we measured). Where they disagree, `spikes.md` wins. Section 13 lists what changed from `idea.md`.

**How to read it**

- Sections 2 and 14 are agreed. Details elsewhere may change when a milestone tests them.
- Numbers come from the spikes on one PC: Ryzen 9 5900X, RTX 2070 SUPER 8 GB, Windows 11. "Not tested" means exactly that.
- An agent starting a milestone reads sections 1 to 4, then its own milestone in section 11.
- `backlog.md` breaks the milestones into tasks and subtasks with priorities, dependencies and status.

## 1. What we are building

An open-source engine for large 3D games on Windows 11, built so that AI agents can make games with it. The reference game is a 2 km slice of Tel Aviv that you can walk, drive and break.

**What should make it better than the others**

1. **Checked work, not only fast edits.** An agent changes something, runs the game without a window, and gets a clear pass or fail: same result on replay, rules never broken, picture within tolerance. Unreal 6 already has an MCP server, so MCP alone sets nothing apart. We found no reference engine that offers this loop as one tool.
2. **Everything is text or plain data.** Scenes merge in git. No editor is needed.
3. **Realistic pictures on an 8 GB card,** with ray-traced light and no baking.

**The main risk:** the first point is the least tested. That is why the agent interface is milestone 2 and does not wait for the renderer.

**Not in version 1:** a graphical editor, Linux, mobile, consoles, fluids, neural assets, Gaussian splats, moving objects between servers.

## 2. Agreed decisions

| Part | Choice |
|---|---|
| Platform | Windows 11 first; Xbox possibly later |
| Minimum PC | RTX 2070 SUPER 8 GB, Ryzen 9 5900X, 16 GB RAM |
| Language | Rust, with one small C++ library for PhysX and vendor code |
| Game code | Rust compiled to Wasm |
| Graphics | DirectX 12 Ultimate, HLSL, all graphics calls behind one layer |
| What the camera sees | Mesh shaders and a visibility buffer |
| Lighting | Hybrid by default, path tracing as a higher setting |
| Output | Render at 1080p to 1440p and upscale; native as a setting |
| Frame rate | 30 fps minimum, 60 or more preferred |
| Entity system | Our own small core |
| Physics | PhysX 5.9.1 on the processor: TGS, 8 position and 1 velocity iterations, continuous collision above 10 m/s, push-apart cap 5 m/s, 8 workers |
| Vehicles | Our own module on PhysX |
| Precision | World positions 64-bit in the ECS and saves; everything else 32-bit around a local origin; physics in one or more areas |
| Rewind | Nice to have, not required |
| Order of work | Rust graphics layer first, then passes written fresh on it. The C++ spikes are reference; their HLSL carries over |

**Pinned versions** (used in the spikes): Rust 1.101, Clang 23.1.7, PhysX tag `110.3-omni-and-physx-5.9.1`, `windows` 0.101, `wasmtime` 52.0.1, `glam` 0.34. Upgrade one at a time, with the checks in section 9.

## 3. Architecture

```
   agent (MCP)      person (CLI)      player / network
         \               |               /
          +------ commands, one door ---+        permissions, journal, undo
                         |
   game code (Wasm) -- World (ECS) -- scenes and prefabs (.valk text)
                         |
        +----------------+-----------------+
        |                |                 |
     physics         animation,         published copy of the state
     vehicles        navigation,           |
     characters      audio             renderer -> picture or screenshot
        |                                  |
     PhysX (C++)                       graphics layer (DirectX 12)
```

**Rules that hold everywhere**

1. **The World owns the game state.** PhysX, the graphics card and Wasm hold copies that can be thrown away and rebuilt.
2. **One door for changes from outside.** Agents, the command line, network players and replays all send commands.
3. **Same start and same commands give the same result.** Every system must keep this true.
4. **One way to do each thing.** Agents guess less when there is nothing to choose between.
5. **Fail loudly.** An error has a code, a message, the entity, the file and line, and a suggested fix.

**Three ways to run it:** `null` (no graphics card used), `offscreen` (graphics without a window) and `window`. `idea.md` calls the first two both "headless"; they need separate names.

## 4. Design

### 4.1 World and scheduler

Start from `spikes/01-ecs/own-core` (187 lines, 4.1 ms per tick for 100,000 entities). It proves the speed. It is not yet a usable design:

| The spike | The engine needs |
|---|---|
| At most 64 component types | No fixed limit |
| Components found by Rust type only | A registry with names, units, ranges and docs, exported as JSON Schema |
| Handing out two writable views of the same data is possible | Access checked by the query, so safe code cannot do it |
| Systems called by hand | A scheduler that knows what each system reads and writes |
| No change tracking | A change tick per page and column |

- **Components are plain data** (fixed size, no pointers). Text, lists and handles live in side stores. This makes snapshots, hashing, saving and copying to Wasm simple and fast.
- **Tables are split into pages of 1,024 rows.** The spike already works in blocks of that size. Snapshots can share pages and copy only what changes.
- **Two IDs.** `Entity` is a fast handle for one run. `StableId` is a 64-bit ID that survives save, load, merge and branch. IDs of things spawned during play come from a seeded counter, never from chance.
- **Two systems that touch the same data without a stated order are an error** at startup, not a warning.
- **Creating and deleting is deferred** and applied in a fixed order. Loading a scene creates entities sorted by `StableId`.
- **The clock counts whole ticks.** 60 per second by default; a game may choose another rate, such as 100 for very fast movement. Catching up is capped and dropped time is reported.
- **Random numbers** come from our own seeded generator, one named stream per system.

### 4.2 One tick, one frame

```
tick N   1. apply queued commands, in order
         2. game code and AI
         3. vehicles, characters, forces -> PhysX
         4. PhysX step
         5. copy moved bodies back into the World
         6. animation, triggers, positions of moving things
         7. apply creations and deletions
         8. hash if recording; publish the state
frame    draws from the last two published states, while tick N+1 runs
```

**Overlap from the first day.** Spike 9 waits for the graphics card after every submission. Its "fits 16.6 ms" result counts the slower of processor and graphics card, not their sum: the real time per frame was 18.3 ms at sunset and 19.4 ms at night. The engine reaches 60 fps only if the two run side by side. Measured since (`spikes.md`, M5-06): the two sides do overlap. The delay is not "about a frame" but 60 to 90 ms from press to finished picture at 14 ms of work a side, which still has to be brought down.

### 4.3 Scenes and prefabs

- **Format: `.valk`**, sorted, one field per line, a blank line after every field. It merged as expected in 795 of 800 cases with plain git, and in 800 of 800 with our field-level merge driver.

```
entity 3f2a91c07be4d815

  Body.mass = 1200.0

  Mesh.asset = "cars/sedan"

  Transform.position = [412.5, 0.0, -88.25]
```

- **A prefab is a scene file.** Each copy names it and stores only what differs. Overrides can be listed, applied or reverted one at a time.
- **The tree is components:** a child stores its parent. Things that never move get their final position once, at load. Only moving trees are updated each tick.
- **Large areas are recipes.** Buildings, plants and props come from map data and rules, with the same result every time, not from thousands of saved copies.
- USD and glTF are import formats only. The scene file is the one source of truth.

### 4.4 Commands and agents

- **An agent proposes, the engine decides.** A command is checked for permission, queued, applied at the next tick, and answered by request number. Accepted does not mean done.
- **Identity comes from the connection,** never from the message. Local pipe or stdio first; a network port needs a token.
- **Edits are transactions:** begin, change, commit or roll back. Each gives one undo step and returns what changed.
- **Conflicts are tracked per field.** With 8 agents this caused 64 retries for 2,400 edits; per scene it caused 10,744. Neither lost an update.
- **Each tool declares read, write or execute.** A few tools are shown first and the rest are found by search, so an agent's context stays small. The tool list is in `oss-insights.md`, section 5.
- **The command line and MCP call the same code.** Nothing is possible in only one of them.
- **Screenshots carry labels:** name, `StableId`, position and distance of what is visible, so an agent can act on what it sees.

### 4.5 What "exact replay" means with PhysX

PhysX cannot save a running simulation. This shapes the main feature, so it needs to be clear:

| Case | Exact? |
|---|---|
| Run again from the same start with the same commands | Yes: 36,000 steps, 1 and 16 threads |
| Two worlds newly built from the same saved state | Yes, in a small test |
| Continue a running world from a snapshot, compared with the original | **No:** bodies ended up to 32 m apart |

**Design, measured (`spikes.md`, M3-01):** a checkpoint is a copy of the World, and PhysX is rebuilt from it. Branches from one checkpoint then match each other, which is what trying several fixes side by side needs. Loading a save works the same way. With 2,000 bodies, 20 rebuilds matched each other on 1 and 8 threads, and a rebuild took 4.5 ms.

**Taking a checkpoint rebuilds the running scene too,** so that the run can be replayed from it exactly. A rebuild changes what happens next (1 mm after one tick, metres after ten seconds in a falling pile), so it is part of the run: recorded in the journal, and done again by replay at the same tick.

So everything PhysX needs lives in components (pose, speeds, asleep or awake and time until sleep, broken joints), and bodies are created in `StableId` order. Character controllers keep state of their own and are still to be tested (M3-11).

### 4.6 Physics

- One crate owns PhysX. A thin C interface, no C++ types outside it.
- **Areas:** each is a PhysX scene with its own origin. A game with one player uses one. PhysX's own notes call shifting the origin expensive, so do it rarely (every few kilometres), and tell the character controllers too.
- **PhysX runs its tasks on the engine's thread pool** through `PxCpuDispatcher`. Its own sleeping threads caused slow steps (57 ms) at 16 threads, and yielding threads kept 8 cores busy. Not tested.
- Copy only the bodies that moved: 0.16 ms for 10,000.
- Scripts ask for rays, sweeps and overlaps in batches.
- Moving things use boxes, spheres, capsules and convex hulls. Triangle meshes are for the fixed world only; the asset check enforces it.
- **Buildings are held still until something hits them.** That costs a third to a tenth of simulating them all the time.

### 4.7 Game code

- Games are Rust crates that use `valkyrie-game` and compile to Wasm. A crash or endless loop stops the script, not the engine.
- **Each system declares its columns.** The engine copies them in, calls once, and copies back what was written. For 10,000 entities: 0.023 ms in one call, 0.62 ms with a call per entity.
- **State lives in components,** not in the module's memory, so saves, reloads and replays keep it.
- **A script is stopped by counting its instructions** (Wasmtime's fuel), not by the clock. It stops at the same instruction on every run, so a replay stops it again by itself and nothing is written to the journal. Measured: a call over 10,000 entities takes about 455 µs with fuel or with a clock, and 390 µs with neither.
- **Each call gets a fresh instance,** so a script cannot keep anything between ticks. That has a price: see `spikes.md` section 12.
- Turn on Wasmtime's fixed NaN results and avoid relaxed SIMD, for the same answers on every processor.

```rust
#[system]
fn brake_for_obstacles(cars: Query<(&Route, &Speed, &mut Pedals)>, rays: RayResults) {
    for (route, speed, pedals) in cars {
        let gap = rays.distance(route.probe);
        pedals.brake = if gap < speed.stopping_distance() { 1.0 } else { 0.0 };
    }
}
```

*Shape only; the names will settle in milestone 4.*

### 4.8 Graphics

**The graphics layer** (`valkyrie-gpu`) is the only code that touches DirectX.

- Handles with generations. Memory is freed only once the graphics card has finished with it.
- Resources are reached by index (Shader Model 6.6), as spike 9 does.
- Debug layer clean at all times. Pass names show up in PIX and in our own timings.

**The render graph** (`valkyrie-render`). Each pass states what it reads and writes. The graph orders passes, places barriers and reuses memory. No pass writes a barrier by hand, so agents can work on one pass at a time.

**The frame,** measured in spike 9 at 1440p, sunset:

| Pass | Time | Pass | Time |
|---|---|---|---|
| Skinning | 0.13 ms | Shadow filter | 2.35 ms |
| Ray tracing scene | 0.70 ms | Bounce light, half size | 2.48 ms |
| Mesh shaders, visibility | 0.56 ms | Denoise | 1.98 ms |
| Surfaces, depth pyramid | 1.41 ms | Composite | 1.00 ms |
| Sky and clouds | 0.31 ms | Exposure, bloom | 0.39 ms |
| Direct light | 2.26 ms | Anti-aliasing, upscaling | 1.27 ms |

**The total is 15.0 ms, which is too full.** Transparency, particles, interface, real animation and detailed art are still missing. So on the minimum card the default is 1080p upscaled to 1440p. That took 9.5 ms before materials were added; native 1080p with materials takes 9.8 ms at night.

**Ray tracing structures**
- Ship with ordinary structures first: under 3 ms for up to about 0.5 million changed triangles per frame.
- Write the cluster version against Microsoft's shared API, not NVIDIA's private one. It is in [preview](https://devblogs.microsoft.com/directx/clas-ptlas-preview/) for all RTX cards, Radeon RX 9000 and Intel Arc B. It needs Developer Mode, so treat it as not shippable until it leaves preview. No date is given.
- **One buffer per structure.** Packing several into one large buffer built 20 to 60 times slower.

**Materials are data** for a few fixed shaders. This avoids waiting for shaders to compile during play.

### 4.9 Assets and streaming

- `valk cook` turns sources into `.vasset` files. The key is a hash of input, settings and importer version, so only changed things are rebuilt and the same input gives the same bytes.
- **Target: one changed mesh visible in 2 seconds.** Show a rough version first and refine it in the background.
- **Checks at import:** scale, missing textures, triangle and memory limits, collision shape. A bad asset is refused with a reason.
- The world is cut into 128 m chunks with a coarse version always in memory and detail loaded near the camera. Plain unbuffered file reads were as fast as DirectStorage, so start with those.
- Stay under 6 GB of the card's 8 GB, counted by category.

### 4.10 Saves and networking

- Saving is built (`crates/valkyrie-save`). Above about 70,000 objects, writing out the World takes longer than a frame, so save by region or only what changed.
- Networking: the server decides; the client guesses ahead, and on a mismatch restores positions and speeds and replays the last few frames. Tested in one process only. Exact lockstep between machines is not planned.

## 5. Crates

Few crates, each with one owner at a time. Create a crate when its milestone starts, not before.

| Crate | Does | Starts from | Milestone |
|---|---|---|---|
| `valkyrie-core` | IDs, 64-bit positions, ticks, random numbers, hashing, errors, thread pool | spike 1 | 1 |
| `valkyrie-ecs` | World, queries, scheduler, registry, snapshot, state hash, recordings | spike 1 | 1 |
| `valkyrie-ecs-derive` | `#[derive(Component)]` | new | 1 |
| `valkyrie-scene` | `.valk`, prefabs, tree, diff, patch, merge | spike 7 (`merge.py`) | 1 |
| `valkyrie-control` | Commands, permissions, transactions, journal, replay, rules to check | new; ideas from Tron2WorldEngine | 2 |
| `valk` | The program: command line, MCP server, git merge driver | new | 2 |
| `valkyrie-engine` | Puts the parts together; run modes, window, input | new | 2 |
| `valkyrie-physics` | PhysX, areas, queries, characters, camera collision | spikes 2, 13, 15, 17 | 3 |
| `valkyrie-vehicle` | Cars, motorcycles, tracked vehicles | spike 14 | 3 |
| `valkyrie-script` | Runs Wasm game code; limits and reload | spike 7 (`host`) | 4 |
| `valkyrie-game` | What game code imports | new | 4 |
| `valkyrie-gpu` | DirectX 12 layer | spike 4 (`dx-rust`) | 5 |
| `valkyrie-render` | Render graph, passes, shaders, screenshots, image compare | spikes 5, 8, 9 | 5 |
| `valkyrie-asset` | Reads `.vasset`, streaming, memory limits | spike 6 | 7 |
| `valkyrie-cook` | Importers and checks (tool only) | `build_city.py`, `fetch_assets.py` | 7 |
| `valkyrie-save` | Save files | **built** | done |
| `valkyrie-anim`, `-nav`, `-audio`, `-ui` | One crate each | new | 9 |
| `valkyrie-net` | Replication, prediction | spike 16 | 10 |

**Dependency rules**

- `core` depends on no other crate of ours and also compiles for Wasm. `ecs` depends on `core` and `ecs-derive`. Other engine crates may use them. `ecs` as built needs no unsafe code and forbids it.
- `render` never depends on `physics`, and the reverse. They meet only in `engine`.
- `game` is compiled for Wasm, so it uses `core` only and nothing that needs Windows.
- **Unsafe code is allowed only in** `ecs` (storage), `physics`, `gpu`, `script`, `asset`, `save` and `engine` (Windows calls). Other crates forbid it; a later crate that must call C or Windows is added to this list on purpose. One exception: `game` may write `#[unsafe(no_mangle)]`, and nothing else unsafe, because a Wasm module cannot name its exports without it.
- A third-party crate needs a reason, an accepted licence and a pinned version.

## 6. Repository

```
Valkyrie-Engine/
  Cargo.toml              workspace, shared versions and lints
  rust-toolchain.toml     pinned Rust
  .cargo/config.toml      x86-64-v3 (AVX2), lld-link
  README.md               what version 1.0 is, for people who find the project
  AGENTS.md  CLAUDE.md    rules for agents working on the engine
  .claude/                skills and subagents for Claude Code
  PLAN.md  backlog.md  idea.md  spikes.md  oss-insights.md
  crates/                 section 5
  native/physx/           our C interface and the build script
  shaders/                HLSL, one file per pass, shared headers
  games/
    empty/                the smallest game; the template for new ones
    telaviv/              the reference game: scenes, prefabs, code, recipes
  tests/
    replays/              recorded runs with their hashes
    images/               reference pictures with tolerances
    tasks/                agent tasks with automatic checks
  xtask/                  build, check and measure commands
  docs/                   generated from code, plus short guides
  spikes/                 frozen; reference only
```

Large downloads, PhysX sources and cooked files live outside the repository, as they do now.

**Before anything is pushed to a public repository**

- **`OSS/` must never be uploaded.** It holds Unreal source (its licence does not allow publishing it) and Unity reference code. `.gitignore` excludes it since 30 December 2026; check that before every first push.
- Code in the engine may use ideas from Bevy, Godot and O3DE, and code from them with their notices. Unreal and Unity are for reading only: write notes in our own words, close the source, then design our own.
- Keep `LICENSE-JOLT` with the vehicle module. Credit OpenStreetMap for the map data.

## 7. How agents work on the engine

1. Interfaces come first. A milestone starts with its public types and tests, reviewed by you, before the code behind them.
2. One agent, one crate, one copy of the repository. Changing another crate's public interface is a separate request. **You do all git work by hand after reviewing.** Agents only change files in their folder.
3. **Start with 3 to 5 agents.** This PC has one graphics card and 32 GB of RAM, so builds and picture tests queue. Add more when the checks keep up.
4. Speed is measured one run at a time on an idle PC.
5. Each crate explains itself: purpose, rules, one runnable example. The reference part is generated from the code, because hand-written agent docs go out of date.
6. **Freeze the interfaces after milestone 8,** when a real game has used them, not after the first week.

## 8. Budgets

At 60 fps on the minimum PC. The "today" numbers are from different spikes, so they do not add up to a measured whole.

| Work | Today | Limit |
|---|---|---|
| Graphics card, whole frame | 15.0 ms at 1440p | At the default setting: target 13 ms; slowest 1% never over 16.6 ms |
| Processor, whole tick | 2.6 to 3.1 ms, without AI, audio or scripts | 10 ms |
| Physics with 280 cars | 2.1 ms | 4 ms |
| Scripts | 0.023 ms per 10,000 entities, one simple system | 2 ms in total |
| Graphics memory | 1.8 GB | 6 GB, never more |
| Small code change, rebuild | 0.8 to 2.1 s, one small crate | 5 s |
| Script change until running | 0.32 s compile, 3 ms load, tiny script | 2 s |
| One mesh changed until visible | not measured | 2 s |

## 9. Checks every change must pass

| Check | How | Needs |
|---|---|---|
| Builds, lints, unit tests | `cargo xtask check` | nothing special |
| Same result | Recorded runs on 1 and 8 threads give the same hash at every tick | nothing special |
| Physics still accurate | The table from `spikes.md` section 2, as tests | nothing special |
| Pictures | Day, sunset and night against reference images, within a tolerance | a graphics card |
| Speed | Median of five runs against the last accepted number, plus the two gates below | an idle PC |
| Public interface | A list generated from the code; any change needs approval | nothing special |
| Licences | Reject licences not on the list; reject `OSS/` paths | nothing special |

- **Two gates for graphics time,** in the reference views at the default setting. Median over 13 ms: the change needs your approval. Slowest 1% over 16.6 ms, or memory over 6 GB: it fails, with no exceptions. The first gate is what stops many small changes from using up the space between 13 and 16.6.
- Our timings varied by up to 30% between runs. Measure that spread first, then set the speed limit from it.
- Every run writes a record: settings, seed, version, hardware, values with units, warnings.
- **Worth trying:** Microsoft's software renderer (WARP) could run picture tests without a graphics card. It says nothing about speed.

## 10. Order of milestones

```
0 workspace
|
1 headless core --- 2 agent interface --- 3 physics --- 4 game code --+
|                                                                     |
5 first picture --- 6 full picture --- 7 assets, streaming -----------+
                                                                      |
                                               8 playable slice, interfaces frozen
                                                                      |
                     +----------------------------+-------------------+
                     9 game systems         10 networking      11 scale, hardware
                     +----------------------------+-------------------+
                                                  |
                                             12 release
```

Milestone 5 can start once the types in `valkyrie-core` are settled, so two tracks can run side by side. No dates: nothing we have measured supports one.

## 11. Milestones

### 0. Workspace and checks

**Goal:** one command builds and checks everything from a clean copy.

**Build:** a folder that is safe to put under git, workspace, pinned tools, PhysX build, `xtask`, the save crate moved in.

**Worth knowing**
- Exclude `OSS/` and the other reference folders before the first commit.
- PhysX build recipe: `spikes/02-physics/build.rs`. Add the character sources it skips (see `spikes/17-character/build.sh`).
- Keep fused multiply-add off in C++ (`-ffp-contract=off`), or results can differ between builds.
- Profile-guided optimisation gained Jolt 6 to 7%. Leave it for later; it complicates the build.
- Cache the PhysX library by its settings, so agents do not rebuild it.

**Done when:** a clean copy builds with one command; the 8 save tests pass; five runs of one benchmark have been recorded and their spread is known.

### 1. Headless core

**Goal:** a World that loads a scene, runs, and gives the same result every time.

**Build:** `core`, `ecs`, `scene`.

**Worth knowing**
- `bevy_ecs` is a good reference for change ticks, deferred commands and finding unordered systems (`schedule/`). Bevy has that last check switched off by default; ours is always on and stops the program.
- `bevy_transform` skips trees that did not move. Take the idea.
- `bevy_bsn` is a complete parser for a scene language with error positions. Read it before writing ours.
- Loading must name the file, line and field on error. Corvus tries every type on every entity and hides the failures.
- Deleting moves the last row into the gap, so row order depends on history. Never let results depend on row order between two different worlds.

**Done when**
- The spike 1 workload takes under 8 ms per tick (the spike took 4.1 ms).
- 10,000 ticks give the same hash on 1, 8 and 16 threads.
- Two unordered systems that write the same data refuse to start.
- A scene loaded and saved again is identical byte for byte, and the merge test scores 800 of 800.
- A 100,000-entity snapshot restores in under 50 ms.

### 2. Agent interface

**Goal:** an agent that has never seen the engine can inspect, change, run and check a world.

**Build:** `control`, `valk`, `engine` in `null` mode. Tools for world, scene, history, simulation, tests, logs and timings.

**Worth knowing**
- `Tron2.Core` (in `Simulator-test-main/v8.6/tron2-openclaw-adapter/bridge/Tron2WorldEngine/src`) is a small design of commands, permissions and observation. Do not copy its bridge, which takes the actor's ID from the web address.
- The official Rust MCP library is `rmcp` (3.17.1 today). Start with stdio.
- `bevy_remote` shows a full set of world calls. It lacks transactions, "advance N ticks" and a login.
- `AzCore/DOM` in O3DE is a good model for patches by path.
- Every write returns what changed. Every answer has a size limit.

**Done when**
- Every action works from both the command line and MCP, checked by a test.
- Replaying a journal gives the same hash.
- **Ten small tasks, one fresh agent each:** record how many succeed, tries, time and tokens. Proposed mark: 8 of 10 without reading engine source.

### 3. Physics and movement

**Goal:** things fall, crash, drive and walk, with the same result every time.

**Build:** `physics`, `vehicle`, characters and camera, breakable buildings (pieces cut beforehand and held by welds).

**First, two experiments:** rebuilding PhysX at a checkpoint (section 4.5), and PhysX on our thread pool. Both can change the design.

**Worth knowing**
- Character: `eCONSTRAINED` climbing and the callback that lets it ride moving platforms. Without them it climbs a 60 cm ledge and is left behind by platforms.
- Push loose objects through their centre, or they tip over.
- Contact between welded bricks must be switched on; PhysX turns it off.
- Continuous collision must be switched per body as its speed crosses 10 m/s, and the scene must allow it.
- Ragdoll joints stretched 5 to 12 cm in the truck crash. Try PhysX articulations. PhysX 5.9.1 has no joint projection setting.
- Vehicles: fix the flicker at the rev limiter on hills. Test on real road meshes and kerbs, which is untested.
- **Vehicle controls must not be misread.** A fresh agent driving our vehicles (spike 18) ran into three faults. Fix them when the module becomes a crate (`backlog.md`, M3-10):
  - Negative throttle means reverse. Use separate throttle, brake and reverse.
  - Tanks ignore the handbrake without saying so. What a vehicle can do is worked out from its description, and using a control it lacks is an error.
  - The track controls are unexplained. Name them left and right, explain turning on the spot, and add a helper that steers a tank like a car.
- A tank given all-zero input crashed the spike (fixed there). The default input sets both tracks to 1 and would not have shown it, so test the default and all zeros.
- Gravity is a field the engine applies, so planets and low-gravity rooms work.

**Done when**
- Stack, heavy load, pendulum and fast-ball tests match `spikes.md`.
- 36,000 steps give the same hash on 1 and 8 threads.
- 20 branches from one checkpoint match each other.
- 5,000 bodies take no more than 7.8 ms on 8 threads, and the slowest 1% beat today's 16 ms.
- All checks of spikes 14 and 17 pass, also 100 km from the world's centre.
- Every vehicle preset runs 600 ticks with the default input and with all zeros, without a crash or a NaN.

### 4. Game code

**Goal:** agents write a small game that runs without graphics.

**Build:** `script`, `game`, `games/empty`.

**Worth knowing**
- Limits and reload: `spikes/07-scripts/host`. An endless loop with a 50 ms limit was stopped after 77 ms; aim for a few milliseconds.
- No file or network access unless a game asks for it.
- Tuning values live in data files with allowed ranges and can change while the game runs.
- Game maths as plain functions with tests suits agents, who cannot feel a game.

**Done when**
- 10,000 entities take under 0.1 ms in one simple system.
- A small change runs within 2 s and keeps the game's state.
- Every hostile script from spike 7 is stopped and the engine survives.
- A fresh agent builds a driving course without graphics and proves it can be finished.

### 5. First picture

**Goal:** the city's shapes on screen and in screenshots, from Rust.

**Build:** `gpu`, the render graph, mesh shaders, visibility buffer, `offscreen` and `window` modes, labelled screenshots, image compare.

**Worth knowing**
- `spikes/04-geometry-rt/dx-rust` for the calls; `spikes/08-primary-visibility` for culling and the depth pyramid.
- O3DE's `FrameGraphCompiler.h` explains lifetimes, memory reuse and the trap of sharing memory across queues. Its licence allows reuse.
- `ScriptAutomation` in O3DE is a model for "load, wait, capture, compare".
- Put motion vectors in from the start; upscaling and motion blur need them.
- Processor and graphics card overlap from the first frame (section 4.2).
- The asset tools come later, so load the spike's packed city (`city.bin`, made by `build_city.py`) with a throwaway reader.
- Spike 8 had no cut-out textures, no detail levels and no animation. Those come here and in milestone 6.

**Done when**
- The spike 8 views take no more than 0.7 ms at 1440p.
- Time from frame to frame is close to the slower of the two sides, not their sum.
- The debug layer reports nothing, and 1,000 creations and deletions leak nothing.
- An agent finds and moves an object using only a labelled screenshot.

### 6. Full picture

**Goal:** match spike 9's look and speed in the engine, then make room.

**Build:** surfaces, materials as data, direct light with soft shadows, bounce light, denoising, sky, a sun that moves through the day, fog, exposure, bloom, motion blur, upscaling, transparency, cut-out textures.

**Worth knowing**
- The HLSL in `spikes/09-combined/combined.hlsl` carries over, one file per pass.
- Filter only the noisy part, the share of light that gets through, and keep the light itself sharp.
- Lamp posts must not block their own lamp's shadow rays.
- **Best savings to try, in order:** render fewer pixels; a fixed number of light samples at half size, favouring lights seen last frame; lighting at the same time as other graphics work. The first two are how Unreal limits its cost (`oss-insights.md`, section 9).
- Upscaling was judged on still pictures only. Test it in motion.
- **Unsolved:** native 4K took 860 ms per frame. The log shows 3.1 GB used of 7.2 GB available, which does not support the idea that memory ran out.

**Done when**
- Day, sunset and night at 1440p are no slower than 13.8, 15.0 and 15.1 ms, with pictures within tolerance.
- At the default setting (1080p upscaled to 1440p) the frame takes at most 11 ms with transparency and cut-outs in it. That leaves 2 ms of the 13 ms limit for particles and interface.
- You have looked at it moving and are happy with it.

### 7. Assets and streaming

**Goal:** get art in quickly and cross the city without stalls.

**Build:** `asset`, `cook`, glTF import, texture compression, chunks, memory limits.

**Worth knowing**
- `spikes/06-streaming`: chunk layout, reads aligned to 4,096 bytes, one build per frame.
- **The remaining stalls are unexplained, but there is a lead.** In the flights, 19 of 21 gaps between slow frames are 302 to 387 frames, about every 5 to 6 seconds, and a different step is slow each time. They also happen with a still camera, less regularly. Spike 9 never had one (worst frame 27.6 ms, waiting included). That looks more like something periodic, in that program or on the PC, than like streaming. Record one with PIX and Windows tracing.
- Swap a chunk's detail in place instead of rebuilding it.
- For scale: Unreal took roughly 15 to 20 minutes to import the spike 9 scene, about 3 s per mesh. Part of that was distance fields, which we do not need.
- The `meshopt` and `gltf` crates cover mesh clean-up and reading.

**Done when**
- One changed mesh is visible within 2 s.
- The same input gives the same bytes twice.
- Broken test assets are refused with a useful message.
- A flight at 100 m/s has no frame over 33 ms, no holes, and stays under 6 GB.

### 8. Playable slice

**Goal:** a person walks through Tel Aviv, takes a car, crashes it into a building, saves, quits and loads.

**Build:** `games/telaviv` on the engine alone, with traffic, people, a lived-in building and a day, sunset and night setting. **Everything spike 9 showed is in it, as good or better** (task M8-13).

**Worth knowing**
- `build_city.py` and `fetch_coast.py` make the city. `fleet.h` holds the traffic rules, including what to do with stuck cars.
- Getting in and out of vehicles was never tested.
- People keep spike 9's simple walk, with bending limbs, until milestone 9 brings real animation.
- Trees, lamp posts and some walls have no collision in spike 9.

**Done when**
- 60 fps at 1440p output on the minimum PC, slowest 1% under 16.6 ms, measured from frame to frame.
- Save, load and replay work in the middle of play.
- Fresh agents widen a street and plant trees, add a drivable car, and fix a broken script, all checked automatically.
- Beside spike 9, from the same cameras, nothing is missing or worse.
- You have played it. Then the interfaces are frozen as version 1.

### 9. Game systems

Side by side. Animation, navigation, audio and interface get a crate each; the rest starts inside `render`, `physics` and `asset`. Each begins with one short test that can still change the choice.

| System | First test | Candidate |
|---|---|---|
| Animation | 1,000 characters with blending and foot placement | Our own on `ecs`; `bevy_animation` and O3DE's `MotionMatching` for ideas |
| Navigation | 1,000 walkers; rebuild paths where a building fell | Recast/Detour (C++), or its Rust port `rerecast` |
| Audio | 256 sounds in 3D, muffled by walls | XAudio2, `kira`, or miniaudio as in O3DE |
| Interface, text, translation | A menu and HUD from a file, with Hebrew and English | `taffy` for layout, `parley` for text |
| Particles | One million on the graphics card | Our own passes |
| Terrain and plants | A hill with a road; plants placed by rules and a painted map | Our own; the method is in `spikes.md`, "Ideas to take into the plan" |
| Weather | Rain that wets surfaces and changes tyre grip | Our own |
| Water and floating | A boat on waves; push up at 4 to 8 points | Our own |
| Cloth and cables | Flags and ropes on the processor | Our own; PhysX cloth needs an NVIDIA card |

**Worth knowing:** large crowds need a cheaper method than PhysX's character controller, which took 9 to 12 ms for 1,000. Sound can follow the same numbers as the physics: speed, tension, distance to walls.

**Done when:** each system works in the Tel Aviv game within its share of the budget.

### 10. Networking

**Goal:** four players in the city over a real connection.

**Worth knowing**
- Correcting your own player worked to within 0.1 cm. Other players were off by up to 78 cm at 100 ms delay, so smooth them.
- 300 loose boxes used 33 KB/s and 1,500 used 109 KB/s, uncompressed. Send only what is near and moving.
- Players far apart need separate physics areas. Moving a body from one area to another is untested.
- O3DE's `Multiplayer` gem shows network time and choosing what each player receives.

**Done when:** a one-hour session with added delay and 5% loss stays in step, with an agreed data limit.

### 11. Scale and hardware

- Cluster ray tracing once Microsoft's version leaves preview.
- DLSS, FSR and XeSS through the C++ library.
- Path tracing as the highest setting.
- **AMD and Intel graphics, and Intel processors.** Nothing has run on any of them. Borrow or rent early if possible: a surprise here is expensive.
- Many buildings breaking at once.

**Done when:** the slice runs correctly on at least one AMD and one Intel card, with replay matching between AMD and Intel processors or the difference written down.

### 12. Release

- **Compare with Godot plus a named MCP add-on, Bevy and O3DE** on 10 to 20 tasks: same model, fixed versions, same automatic check. Record success, tries, time and tokens. Publish the losses too.
- Guides, templates and one-command packaging that fails if a shader or asset is missing.
- A legal check of licences, including how we used the Unity reference folder.

**Done when:** a stranger with an agent makes a small game from the documentation alone.

## 12. Biggest risks

| Risk | Why it matters | Found out in |
|---|---|---|
| Agents do not do well with it | It is the reason for the engine | 2 |
| Branches do not match after a PhysX rebuild | Side-by-side fixes and mid-game replays depend on it | 3, first experiment |
| No room left in the graphics frame | Real art, particles and interface still to come | 6 |
| Processor and graphics card do not overlap well | 60 fps depends on it | 5 |
| AMD or Intel cards behave differently | Half the promise is "any modern card" | 11, earlier if possible |
| Too much scope | Engines take years mostly because of the parts in milestone 9 | every milestone: finish the slice first |

**If branches do not match:** fall back to replaying from the start of a short scenario, which is exact today. Jolt, which can save and restore exactly, stays in the spikes as the second option.

## 13. What changed from `idea.md`

| `idea.md` | Plan | Why |
|---|---|---|
| Vulkan first, DirectX second | DirectX 12 only | Windows only; both performed about the same |
| Slang | HLSL | Agreed; one backend |
| Wasm and Luau | Wasm only | About 30 times faster on batched work |
| USD scenes plus RON | `.valk`; USD for import only | One source of truth that merges |
| Jolt, Rapier or Box3D | PhysX on the processor | Your decision after the tests |
| Fluids and soft bodies on the graphics card | Visual effects only, later | Results differ between cards |
| Path tracing everywhere | Hybrid by default | 16.4 ms against 5.0 ms at 1440p for lighting alone |
| MCP as the main difference | The check-and-replay loop | Unreal 6 has MCP |
| "Thousands of ticks per second" | Only for small scenes | 5,000 bodies ran about twice as fast as real time |
| `.vshader` files | `.hlsl` | Tools and models already know it |
| `LumenProbe` in the example | `LightProbe` | Lumen is Epic's name |

## 14. Agreed on 30 December 2026

1. **The agent interface does not wait for the renderer** (milestone 2 before 5 and 6 finish).
2. **Components are plain data only,** with text and lists in side stores. Columns are copied into Wasm and back, not shared.
3. **All game code runs in Wasm.** No second way to write games as native plugins. Calls work on whole columns, not one entity at a time.
4. **Checkpoints rebuild PhysX,** so branches match each other but not the run they came from. Shown in a small test only; milestone 3 tests it properly.
5. **1080p upscaled to 1440p** as the default on the minimum card. Judged on still pictures so far; milestone 6 tests it in motion.
6. **Interfaces frozen after milestone 8,** not earlier.
7. **The marks:** 8 of 10 agent tasks; a 13 ms target for graphics time with a hard limit of 16.6 ms; a hard limit of 6 GB of graphics memory.

# Reference insights and API parity map

Written 2026-12-30 from the source in `OSS/`. This was a targeted read of headers, module layouts and key files, not a full audit. Nothing was built or run. "Not found" means my searches did not find it, not that it cannot exist.

---

## 1. What changes the plan

1. **MCP is no longer a differentiator against Unreal.** The UE6 branch ships an experimental official MCP server, a tool registry and 48 toolset folders, with per-call undo, tool permission levels, a file sandbox and annotated screenshots. `idea.md` calls native MCP "your true differentiator over UE5". That claim should go.
2. **The differentiator still open is the verification loop:** deterministic stepping, state hashing, snapshot, parallel branches and measured fix rates, in one small headless binary under a permissive licence. I found no reference that offers this as one agent-facing API.
3. **Bevy already has much of the base layer for reference:** archetype ECS, reflection with JSON Schema, a remote protocol, meshlet virtual geometry and ray-traced lighting (`bevy_solari`). Spike 1 should test *using Bevy crates*, not only Bevy versus an own core.
4. **The local Corvus is not the engine `idea.md` describes.** It is C++ with EnTT, raylib and OpenGL, its README says "OLD VERSION SOURCE", and I found no Bevy, Luau, MCP or headless mode. The claims "agents build levels from primitives" and "text-only playtesting" are unverified.
5. **Two folders in `OSS/` are not open source.** See section 2 before any agent writes code.

---

## 2. Licences: read this first

| Reference | Licence | What we may do |
|---|---|---|
| bevy-main | MIT or Apache-2.0 | Depend on it, copy with notices |
| godot-master | MIT | Copy with notices (check `thirdparty/` separately) |
| o3de-development | Apache-2.0 or MIT | Copy with notices |
| Corvus-master | MIT | Copy with notices; little worth copying |
| UnrealEngine-ue6-main | Unreal EULA | **Read for reference and design our own, in any language. Do not copy, adapt or translate the code.** The EULA treats adapted code, including a translation into another language, as "Modified Code" under its terms |
| UnityCsReference-master | Unity Reference-Only License | **Project decision: read and learn, design our own. Do not copy, adapt or translate the code.** No modification or redistribution. The licence wording is narrower than this decision; see below |

**Unreal:** reading it to learn how a problem is solved, then designing a better answer of our own, is fine. I found no clause in the EULA against that. The line is adaptation, not only direct copying: a rewrite that closely follows their structure can still count, whatever the language. A simple habit for people and agents: write design notes in our own words (behaviour and trade-offs, no code), then implement from the notes with their source closed.

**Unity:** the [licence](https://unity.com/legal/licenses/unity-reference-only-license) allows use for "the sole purpose of inspecting functionality to understand or improve performance of your games, applications, software, or other content developed with the Unity Engine." The project's decision is to read and learn from it as we do with Unreal, without copying or translating. **Open risk:** that wording does not cover designing another engine, so not copying does not by itself settle it. Raise this in the legal check.

This document describes both at concept level only, and the API names below are our own. This is not legal advice; get it checked before the first public release.

---

## 3. Insights per reference

### 3.1 Bevy (0.20.0-dev)

**Take**
- `bevy_ecs`: archetypes, change detection, deferred command queues, observers, messages, relationships, disabled-entity filtering, parallel schedule.
- Schedule checks for system-order ambiguity and hierarchy problems. Turn these into **errors** in Valkyrie; this covers the ordering bugs Rust does not prevent.
- `bevy_remote` (BRP): query, spawn, despawn, insert, mutate, reparent, resources, events, watch streams, schema discovery, `rpc.discover`, diagnostics, input injection, world summaries, custom methods.
- `bevy_world_serialization`: world to RON, component allow/deny filters, entity remapping.
- `bevy_bsn`: a text scene notation with its own parser. Study it before designing `.valk`.
- `bevy_solari` (includes a path tracer and ReSTIR shaders) and `bevy_pbr/meshlet` (cluster culling, visibility buffer). Start spikes 4 and 5 here. Shaders are WESL, not Slang. Check that wgpu exposes what spike 4 needs before relying on it.

**Gaps we must fill**
- BRP batches run request by request. There is no transaction or rollback.
- Stepping methods are debugger-style and feature-gated, not "advance N ticks".
- No capture method in the BRP list, although the renderer has a screenshot module.
- No authentication found. It binds to localhost by default.
- No physics, navigation, networking or scripting crate.

**Traps in `bevy_ecs` and `bevy_bsn` that shaped milestone 1** (M1-01.3, in our words)
- Change detection is a stamp per system run, not per simulation tick, and each system keeps when it last ran. Otherwise a change made after a system ran in the same tick is missed.
- A row moved by a delete or a new component marks where it lands as changed.
- "Changed" may report too much, so use it only for work that gives the same result again. Stamp a column only when a system takes a writable view of it.
- A spawned entity gets its ID when the command is applied, not when it is asked for.
- Ordering against a system that does not exist is an error, not something ignored.
- Two queries that exclude each other by a filter may write the same component.
- A scene parser must require the end of the file, count lines from 1, refuse duplicates, merge markers and numbers too large for their type, and limit how deep lists nest.

### 3.2 Godot (4.9-dev)

**Take**
- CLI: `--headless`, `--fixed-fps`, `--quit-after`, `--write-movie`. A dummy rendering driver sits behind the server interface.
- `--dump-extension-api-with-docs`: the whole API as machine-readable data. We need `valk api dump` from day one so agents do not guess signatures.
- LSP and debug adapter servers built in.
- Server architecture: rendering, physics, navigation and audio sit behind handle-based interfaces, so backends can be swapped or stubbed.
- Spatial queries: ray, point, shape, motion cast, rest info. Navigation: bake from scene geometry, path query.
- Text scenes with resource UIDs and per-node unique IDs.
- Jolt is vendored. It has `SaveState`/`RestoreState` with a filter, and a cross-platform determinism build flag (I did not see Godot's build enable it). Strong candidate for spikes 2 and 3.

**Note**
- No built-in MCP found. "Godot + MCP" means a third-party addon, so the benchmark must name the addon and pin its version.

### 3.3 O3DE (2.8.0)

**Take**
- `ScriptAutomation` gem: load level, set camera, idle N frames, capture screenshot or render pass, compare to baseline, record GPU pass and CPU frame times. This is the template for our benchmark and regression harness.
- `AzCore/DOM`: path-addressed values with compare and patch. A good model for `scene.apply_patch` and for diffs.
- Prefabs with instances, links and per-instance overrides, plus create, instantiate, detach and duplicate operations.
- Multiplayer gem with network input, network time and replication windows. Study it when netcode starts.
- Editor bindings to Python generated from reflection.

**Avoid (my judgement)**
- The breadth of buses, gems and build layers is costly for an agent to learn. Keep one way to call things.

### 3.4 Unreal Engine 6 (concepts only)

**Agent tooling**
- MCP over HTTP (default port 8000, path `/mcp`) with an Origin allow-list.
- **Tool search is on by default:** the client sees a few list, describe and call tools and loads the rest on demand. Essential once the tool count grows.
- Every tool declares **read, write or execute**, so hosts know what needs confirmation.
- **Each tool call is recorded** and then kept or discarded as one undo entry, grouped by conversation.
- **File sandbox:** enter a named sandbox, list changed files, leave without losing them.
- **Annotated viewport capture:** labels drawn on the image, each with a stable object name, class, pixel position, world position and distance, plus a world-space grid and a label cap. Copy this idea. It links what a vision model sees to what it can edit.
- Capture modes include G-buffer channels and debug visualisations.
- Toolsets for running automated tests, reading performance stats, live code compile and navmesh build.
- Plugins ship agent **skills** (usage instructions) next to their code.

**Runtime**
- Scene Graph: entities and components with a lifecycle (added to scene, begin, simulate, end, removing), events sent up or down the tree, and tags.
- Mass: an ECS with processor dependency solving, command buffers, observers and relations. So "Verse is single-threaded" (not verified here) would not make the whole engine single-threaded. Do not count CPU throughput as a win until it is measured against Mass.
- AutoRTFM: transactional memory for C++ that needs Epic's compiler. Do not try to match it. Snapshot plus command log gives agents what they need at far lower cost.

### 3.5 Unity (7000.0.0b2, C# reference only)

**Ideas**
- Undo groups: collapse into one, revert to a group, atomic scopes.
- Persistent global object IDs that survive save and load.
- Prefab overrides that can be listed, applied or reverted one at a time.
- Several physics scenes, each stepped manually, useful for isolated prediction.
- A readable and replaceable frame loop.
- Asset dependency queries and batched asset editing.

The reference source says little about Unity's agent tooling: I found no MCP code in it.

### 3.6 Corvus

Useful mainly as a list of mistakes to avoid:
- Each component is registered by hand with a macro. We should derive registration.
- Loading tries every registered type on every entity and logs failures at trace level. Our loader must fail loudly, with file, line and field.
- Entities are saved without a persistent ID.

---

## 4. API parity map

**Priority:** P0 = needed for the spikes and the agent loop. P1 = needed for the Tel Aviv slice. P2 = later.
**Seen in:** B Bevy, G Godot, O O3DE, U Unreal, Un Unity. Lists where I saw evidence, not every engine that has it.

### 4.1 Core objects

| Object | Key operations | Seen in | Pri |
|---|---|---|---|
| `Runtime` / `App` | boot(config), headless, add_plugin, run, step(n), shutdown | B G | P0 |
| `World` | spawn, spawn_batch, despawn, clone entity, query, resources | B U | P0 |
| `EntityId` | generational runtime handle | B U | P0 |
| `StableId` | persistent ID, survives save, load, merge and branch | G Un | P0 |
| `Component` | derived schema, defaults, units, ranges, tooltips, required components | B | P0 |
| `TypeRegistry` | lookup by name, JSON Schema export, versioned migration | B G O | P0 |
| `Resource` | get, insert, mutate, remove | B | P0 |
| `Query` | with, without, changed, optional, parallel iterate | B U | P0 |
| `System` / `Schedule` | ordering, fixed tick, ambiguity errors, graph export | B U Un | P0 |
| `Commands` | deferred structural changes, deterministic apply order | B U | P0 |
| `Event` / `Observer` | emit, observe, lifecycle hooks, bubble up/down | B U | P0 |
| `Relationship` | parent/child and custom links, traversal | B U | P0 |
| `Tag` / `Name` / `Disabled` | find, filter, hide without deleting | B U | P0 |

### 4.2 State, edits and verification (where we should lead)

| Capability | Proposed API | Seen in | Pri |
|---|---|---|---|
| Atomic edit | `tx = world.begin(); tx.commit() / tx.rollback()` | U Un G | P0 |
| Undo history | `history.undo(), redo(), group(label)` | G Un U | P0 |
| Snapshot | `world.snapshot() -> Snapshot; world.restore(s)` | Un (editor undo), Jolt (physics only) | P0 |
| Branch | `sim.fork(snapshot, n) -> [Branch]` | not found | P0 |
| State hash | `world.hash(filter) -> u64` | not found | P0 |
| Diff | `diff(a, b) -> Patch` | O | P0 |
| Patch | `scene.apply_patch(patch, expect_revision)` | O | P0 |
| Dry run | `scene.validate_patch(patch) -> [Error]` | not found | P0 |
| Record and replay | `sim.record(); sim.replay(log)` | not checked | P0 |
| Invariants | `sim.assert_invariant(rule)`, checked each tick | not found | P0 |
| File staging | `workspace.sandbox(name), changes(), merge()` | U | P1 |

`expect_revision` makes a stale edit fail instead of overwriting another agent's work. Spike 7 needs it.

### 4.3 Scenes and assets

| Capability | Proposed API | Seen in | Pri |
|---|---|---|---|
| Text scene format | `.valk`, canonical field order, one stable ID per entity | B G | P0 |
| Save and load | `scene.load, save, instantiate, unload` | B G O Un | P0 |
| Component filters on save | `scene.save(filter)` | B | P0 |
| Prefabs | instantiate, nest, list/apply/revert overrides, detach | O Un U | P1 |
| Asset handles | `assets.load(id) -> Handle<T>`, async status | B G | P0 |
| Asset database | find, dependencies, referrers, rename without breaking links | G Un | P1 |
| Import | glTF first, then USD (import only); deterministic `.vasset` output | B G | P1 |
| Hot reload | assets, scripts, shaders, keeping state | B G U | P0 scripts, P1 rest |
| World streaming | cells, load radius, priority, budget | not checked | P1 (spike 6) |

### 4.4 Simulation and gameplay

| Capability | Proposed API | Seen in | Pri |
|---|---|---|---|
| Physics bodies | rigid, static, kinematic; shapes; joints; layers | G O Un | P0 |
| Spatial queries | raycast, shapecast, overlap, point, closest point | G Un B (mesh rays) | P0 |
| Physics state | save, restore, deterministic step | Jolt | P0 |
| Character and vehicle | controller, wheeled vehicle, ragdoll | Jolt, U | P1 |
| Fracture | cluster asset, connectivity graph, break events | not checked | P2 |
| Scripts | Luau modules, instruction and memory limits, state kept on reload | (none reviewed for limits) | P0 (spike 7) |
| Input | named actions, remap, inject for tests | B (inject) | P0 |
| Time | fixed tick, pause, time scale, timers, seeded RNG streams | B | P0 |
| Navigation | bake, incremental rebuild, path query, crowd avoidance | G U Un | P1 |
| Animation | skeleton, clips, blend graph, IK, root motion | B G O | P1 |
| Audio | 3D emitters, listener, buses, events | B G O | P1 |
| UI | layout, text, focus, accessibility | B G | P1 |
| Networking | replication, RPC, input prediction, rollback | G O U | P2, but reserve `StableId`, tick numbers and input logs now |

### 4.5 Rendering and observation

| Capability | Proposed API | Seen in | Pri |
|---|---|---|---|
| Scene objects | Camera, Mesh, Material, Light, Environment | all | P0 |
| Offscreen capture | `render.capture(view, pass, size)` without a window | O U B | P0 |
| Passes | lit, albedo, depth, normal, entity ID, wireframe, collision, navmesh | U O | P0 |
| Annotated capture | labels, `StableId`, pixel and world position, grid | U | P0 |
| Image compare | `render.compare(a, b, tolerance)` | O | P0 |
| Debug draw | lines, boxes, text, timed | B G O | P0 |
| Picking | pixel to entity | B | P0 |
| Virtual geometry | cluster build, streaming, BLAS updates | B (meshlets) | P1 (spike 4) |
| Ray-traced lighting | path tracer reference, ReSTIR, denoiser inputs | B (solari) | P1 (spike 5) |
| GPU capability query | `gpu.features()`, fallback tier | not checked | P0 |

"Null renderer" (no GPU at all) and "offscreen renderer" (GPU, no window) are two different modes. `idea.md` calls both headless. Name them separately.

### 4.6 Diagnostics

| Capability | Proposed API | Seen in | Pri |
|---|---|---|---|
| Structured errors | code, message, entity, file, line, suggested fix | B (codes) | P0 |
| Logs | query by tick, level, system | | P0 |
| Profiler | per system and GPU pass, memory by category, budgets | O U G | P0 |
| Tests | discover, run by filter, status, results | U | P0 |
| World summary | counts by archetype and component, for small agent context | B | P0 |
| Why-changed | which system last wrote this component | B (change location) | P1 |
| API dump | `valk api dump --json --docs` | G B | P0 |

---

## 5. Proposed MCP tool surface

The CLI and MCP must call the same API, so nothing is reachable through only one.

| Group | Read | Write | Execute |
|---|---|---|---|
| `tools` | list, describe | | call |
| `api` / `registry` | schema, dump | | |
| `world` | summary, query_entities, get, watch | spawn, despawn, insert, mutate, reparent | |
| `scene` | diff, validate_patch | apply_patch, save | load |
| `history` | list | undo, redo, begin, commit, rollback | |
| `sim` | status, hash | assert_invariant, snapshot | step, pause, restore, fork, replay |
| `physics` / `nav` | raycast, overlap, path | | bake |
| `render` | list_views, pick | | capture, compare |
| `assets` | find, dependencies | rename | import |
| `script` | list, diagnostics | write | reload |
| `test` / `perf` | results, stats | | run, profile |

Rules:
- Expose few tools up front and load the rest through `tools.list` and `tools.describe`.
- Every write returns the new revision and a diff.
- Paginate and cap every response.
- Bind to localhost, check Origin and require a token. Keep raw code execution off by default.

---

## 6. Corrections to `idea.md`

| Line of thought | Correction |
|---|---|
| MCP is the true differentiator over UE5 and Unity 6 | UE6 has official experimental MCP. Lead with deterministic verification and branching |
| "We'd only have [rollback] at the edit and snapshot level" | That level is now parity, not optional |
| Jolt/Rapier/Box3D "used in Horizon Forbidden West" | That is Jolt only (from background knowledge, not from `OSS/`) |
| Corvus is Bevy + Luau | The local copy is neither |
| `valkyrie::ray::LumenProbe` | Lumen is Epic's name for its lighting system. Use `LightProbe` |
| C++ example uses `Backend::Vulkan14` by mistake | Conflicts with the later "don't lock in Vulkan yet"  |

---

## 7. Suggested order

1. **Contracts:** `StableId`, type registry with schema, `.valk` canonical format, patch, revision. Everything else depends on these.
2. **Headless core:** fixed tick, command buffers, state hash, snapshot, Jolt behind our own interface. Run spikes 1 to 3.
3. **Agent loop:** CLI and MCP, transactions, fork, structured errors, API dump. Run spike 7.
4. **Eyes:** offscreen and annotated capture, image compare.
5. **GPU spikes 4 to 6**, using Bevy's meshlet and Solari code as the starting point.

**Decision to make early:** I lean towards Rust with `bevy_ecs`, `bevy_reflect` and `bevy_tasks` as libraries, not a fork of the whole engine. It saves the most work on P0. It depends on spike 1, on whether Bevy's scheduler and entity allocation stay deterministic across thread counts (spike 2), and on the graphics SDK binding cost you already plan to track.

noted , but i still want make the next gen engine , from first principles , with the spike tests first to know the correct design and direction

**Benchmark:** "clearly beat" needs a number. For each task and engine record success rate, attempts, wall time, tokens and whether the result passes the same automated check. Use the same model, a pinned engine version and a pinned MCP addon. Include Unreal if you want to claim anything against it.

---

## 8. Not verified

- No engine was built, run or benchmarked. No performance claim here is measured.
- Determinism of Bevy, Jolt (in our setup) and Luau is untested.
- World streaming, record/replay and fracture support were not surveyed in any reference.
- Axiom and Onyx are not in `OSS/`.
- Unreal's Verse threading model and cross-server object transfer were not checked.

---

## 9. Rendering performance: what the references do that spike 9 does not

Read on 2026-12-30 from presets and setting descriptions in `OSS/`, to our own design notes. Nothing from Unreal or Unity was built, run or benchmarked, so none of this shows they are faster.

| Idea (our words) | Seen in Unreal | Spike 9 | Worth it for us |
|---|---|---|---|
| Render fewer pixels and rebuild the output resolution from several frames | TSR; history can be kept above output size at the top preset | Native only until the upscaling test | Highest: every per-pixel pass gets cheaper |
| Pick a fixed number of light samples at half resolution, favour lights that were visible last frame, merge rays that would agree, try the depth buffer before tracing | MegaLights: half resolution and 4 samples per low-resolution pixel in the High and Epic presets | One ray per significant lamp at full resolution; faint lamps skipped | High: caps the cost however many lamps there are |
| Cache lighting on surfaces and in probes so bounces and reflections are reused | Lumen | One bounce at half resolution, no cache | High for looks, large job |
| Cap ray structure rebuilds per frame by priority; drop small objects behind the camera from the ray scene | Ray tracing geometry and culling settings | One chunk a frame; every instance stays in the scene (0.7 ms to build) | Medium |
| Run lighting at the same time as graphics work (async compute) | Lumen does by default | One queue, serial | Medium: measure first |
| Continuous cluster detail levels, two-pass occlusion, software raster for tiny triangles | Nanite | Two levels, one pass | Low for now: raster is 0.3 ms |
| Trace clouds at quarter resolution and rebuild | Volumetric render target | Sky dome, an eighth of the rows per frame (0.3 ms) | None: already cheap |

The Unity folder holds C# bindings and editor code only. Its renderer and shaders are not there, so it adds nothing to this table.

## 10. Scheduling ideas from Orion-OS

Orion-OS (BSD-3, ours) has a kernel scheduler for one processor core: priority bands, a cap on consecutive high-priority turns, priority lent to whoever is waited for, and nested processor-time budgets. It has no work stealing and no job graph, so it is not a model for the thread pool. For later:

- Simulation work goes before background work such as streaming, with a burst limit so that background work still moves (M7).
- A thread that waits for tasks runs tasks instead of sleeping (M3-02; sleeping PhysX workers gave 57 ms steps).
- Time budgets per part of a tick, with overruns counted, are for reports (M2-10). Time never decides what is simulated.
- Which cores share a cache may matter on hybrid processors. Measure before doing anything about it.

From the .NET thread pool: our `rayon` pool already has per-worker queues and stealing. .NET grows and shrinks its pool to hide blocked threads, which is too slow for a tick; we block no pool thread and give file and network waits their own. It uses no fibers, and neither do we (PhysX needs full stacks). State that flows along with work, like `ExecutionContext`, would be a hidden input to the simulation: tick and system name are passed explicitly.

From the `dotnet/runtime` sources (MIT; read in summary, the queue file only in part): an idle worker spins about 35 µs (1,024 spins of about 35 ns) before sleeping, because waking costs about 10 µs; parked threads are woken newest first; only one wake request is outstanding at a time; the owner of a queue pushes and pops without a lock and thieves only try the lock; hot fields sit on their own cache lines. To try in M3-02: keep workers spinning between the phases of a PhysX step.

## Jobs, clock and coordinates in Unreal and Unity (read 2026-12-31)

From a `reference-reader` report, in our own words. Read from source, nothing run. Unity's native
half is not in the reference, so much about its jobs and physics is not known.

**What we already do:** fixed tick with a capped catch-up that reports lost time; explicit
before/after order with a named cycle; 64-bit world positions; drawing from two published states.
Neither engine promises the same result engine-wide: it is an optional setting there.

**To take over, when the part is built:**
- The origin a PhysX area or the renderer uses is simulation input: move it only between ticks,
  decided from World state, never from a camera or frame timing. Tell everything that caches
  positions, motion vectors and ray tracing data included (M3, M4).
- Interpolation blends in f64 and then subtracts the origin. Teleport, spawn and origin shift do
  not blend, and nothing is written back to the World (M4).
- Bound how many frames the simulation may be ahead of the renderer (M4).
- Time scale changes the time given to `Clock`, never the step. Say which systems run paused (M4).
- Background work (import, pipeline compiles) gets its own low-priority threads: rayon has no
  priorities. Leave processors free for the main and render threads (M4 to M6).
- Turn on PhysX enhanced determinism in the engine's scenes, as the smoke test does (M3).
- A watchdog that only reports a hung tick.

**To measure before building:** our schedule runs in levels, so a system waits for every system of
the level before it, not only those it depends on. Both engines start a job when its own
prerequisites finish.

**To avoid:** a variable physics step; extrapolating bodies; several physics timing modes;
priorities and standby threads before a measurement asks for them.

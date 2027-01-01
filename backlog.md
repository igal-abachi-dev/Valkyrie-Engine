# Valkyrie Engine: backlog

Made on 30 December 2026 from the milestones in `PLAN.md`. It holds 13 epics, 120 tasks (59 stories, 61 enablers) and 500 subtasks. Where each task stands is in its own table; `valkyrie-save` existed before it.

`PLAN.md` says what we build and why; this file says what to do next. If a task shows that the plan is wrong, change the plan first and then the task. Detail here that is not in `PLAN.md`, including some of the limits, is a proposal: interface reviews and first measurements may change it.

## How to use it

- **IDs:** `M3` is an epic (one per milestone), `M3-04` a task, `M3-04.2` a subtask. IDs never change and are never reused.
- **Story:** something a player, a game maker or an agent can use. **Enabler:** groundwork, an experiment or a check that stories need.
- **Subtask:** the unit of work. One agent, one change, one review.
- **Next task:** take the most urgent task whose dependencies are all Done and whose crate nobody else is working on. Put your name in Owner and set In progress.
- **Order inside a task:** the subtasks' own dependencies. Subtasks without one can be done in any order.
- **Update this file in the same change as the work.** M0-04 adds a check for it.
- **Git is yours.** Agents change files only. You review, commit and push by hand, so one task at a time waits for your commit.

| Field | Values |
|---|---|
| Status | To do, In progress, In review, Blocked (say by what), Done, Dropped (say why) |
| Priority | Critical: others wait for it, or it can change the design. High: the milestone needs it. Medium: should be in. Low: can move to a later milestone |
| Size | S: a few files. M: a good part of one crate. L: split it further before starting. Rough guesses for comparing tasks, not time |
| Review | Automatic: the checks decide. You: it also needs your yes |

### Definition of done, for every subtask

1. `cargo xtask check` passes (once M0-04 exists).
2. New behaviour has a test that fails without it.
3. Public items have a purpose, units, ranges and an example that runs.
4. Errors say what went wrong, where, and how to fix it.
5. The same run on 1 and 8 threads gives the same hash, if the World is involved.
6. No unsafe code outside the crates that `PLAN.md` section 5 allows.
7. No code taken or translated from Unreal or Unity.

**A task is done** when its subtasks are done, its own "Done when" list is true, any number in it was measured on an idle PC and recorded, and you have said yes where Review says You.

## Overview

| Epic | Goal | Priority | Needs | Tasks | Subtasks | Status |
|---|---|---|---|---|---|---|
| **M0** Workspace and checks | One command builds and checks everything from a clean copy. | Critical | none | 6 | 29 | Done |
| **M1** Headless core | A World that loads a scene, runs, and gives the same result every time. | Critical | M0 | 10 | 51 | Done |
| **M2** Agent interface | An agent that has never seen the engine can inspect, change, run and check a world. | Critical | M1 | 12 | 52 | Done |
| **M3** Physics and movement | Things fall, crash, drive and walk, with the same result every time. | Critical | M2 | 14 | 65 | In progress |
| **M4** Game code | Agents write a small game that runs without graphics. | Critical | M3 | 16 | 53 | In progress |
| **M5** First picture | The city's shapes on screen and in screenshots, from Rust. | Critical | M1 | 11 | 48 | In progress |
| **M6** Full picture | Match spike 9's look and speed in the engine, then make room. | High | M5 | 23 | 74 | In progress |
| **M7** Assets and streaming | Get art in quickly and cross the city without stalls. | High | M5 | 9 | 36 | To do |
| **M8** Playable slice | A person walks through Tel Aviv, takes a car, crashes it into a building, saves, quits and loads. | High | M2, M3, M4, M6, M7 | 13 | 66 | In progress |
| **M9** Game systems | The parts every game needs, side by side. Each starts with one short test that can still change the choice. | Medium | M8 | 12 | 55 | To do |
| **M10** Networking | Four players in the city over a real connection. | Medium | M8 | 7 | 23 | To do |
| **M11** Scale and hardware | More cards, more destruction, higher settings. | Medium | M8 | 6 | 19 | To do |
| **M12** Release | A stranger with an agent makes a small game from the documentation alone. | Medium | M9, M10, M11 | 6 | 21 | To do |

**Where to start:** M0-01 is the only task with no dependencies. After milestone 1's core types (M1-02), graphics (M5) can run beside milestones 2 to 4. M11-01, the early look at AMD and Intel cards, can start as soon as M5-07 gives a picture.

**Tasks that need you:** 27 of 123.

- M0-01 make the folder safe for git
- M0-06 working rules for agents, proven on a clean copy
- M1-01 agree the interfaces of the three core crates
- M2-01 agree the command and tool interface
- M2-12 ten tasks for ten fresh agents
- M3-01 experiment: rebuild PhysX at a checkpoint
- M3-03 agree the physics interfaces
- M4-01 agree how game code talks to the engine
- M4-08 a first small game, made by an agent
- M5-01 agree the graphics interfaces
- M6-07 upscaling that holds up in motion
- M6-10 the two gates for graphics time
- M7-01 agree the asset format and interfaces
- M8-09 fresh agents change a real game
- M8-10 freeze the interfaces as version 1
- M9-01 animation
- M9-04 sound
- M9-05 interface, text and translation
- M10-01 agree the network design and pick the transport
- M10-05 other players move smoothly
- M11-01 early look at AMD and Intel graphics
- M11-02 same result on Intel processors
- M12-01 compare with other engines
- M12-04 licence and legal check
- M12-05 a stranger tries it
- M12-06 publish

## M0. Workspace and checks

**Goal:** One command builds and checks everything from a clean copy.

### M0-01 Make the folder safe for git

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | S | repository | - | You | Claude |

**What:** Start version control without ever recording the reference sources or large downloads.

**Watch out:** `OSS/` holds Unreal source, and its licence does not allow publishing it. A file is hard to remove from git history, so exclude first and commit second.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M0-01.1 | Check `.gitignore`: the reference folders, `spikes/.tools/` and `CLAUDE.local.md` are in it since 30 December 2026. Add build output and anything large that is missing. | Critical | - | Done |
| M0-01.2 | Add `.gitattributes`: text stored with LF, binary types marked binary, so hashes and merges agree on every PC. | High | - | Done |
| M0-01.3 | Add `THIRD-PARTY.md`: PhysX, Jolt (`LICENSE-JOLT`), OpenStreetMap and Poly Haven, with what we took from each. | High | - | Done |
| M0-01.4 | List what git would include, by folder and size, without running git. Explain any file over 1 MB. | Critical | M0-01.1, M0-01.2, M0-01.3 | Done |
| M0-01.5 | You review the list, then create the repository and make the first commit in Sourcetree. | Critical | M0-01.4 | Done |

**Done when:**

- `git ls-files` shows no path from an excluded folder.
- You approved the list of files.

### M0-02 Cargo workspace with pinned tools

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | workspace | M0-01 | Automatic | Claude |

**What:** One workspace for `crates/*` and `xtask`, with the same compiler, flags and lints for everyone.

**Watch out:** The spikes are Cargo packages below the root. Cargo refuses to build them unless the root workspace excludes `spikes`. A root `.cargo/config.toml` and `rust-toolchain.toml` also apply inside `spikes/`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M0-02.1 | Root `Cargo.toml`: members, `exclude = ["spikes", "OSS"]`, edition 2024, shared dependency versions from `PLAN.md` section 2, shared lints with unsafe code forbidden by default. | Critical | - | Done |
| M0-02.2 | `rust-toolchain.toml`: Rust 1.101 with `rustfmt`, `clippy` and the `wasm32-unknown-unknown` target. | Critical | - | Done |
| M0-02.3 | `.cargo/config.toml`: `target-cpu=x86-64-v3` and `lld-link` for the Windows target only, not for Wasm. | High | M0-02.1 | Done |
| M0-02.4 | Move `valkyrie-save` in: drop its own `[workspace]` and profile, use the shared versions. | High | M0-02.1 | Done |
| M0-02.5 | Build and run spikes 1 and 14 once to show the new root files did not break them. | Medium | M0-02.3 | Done |

**Done when:**

- `cargo build` works from the root and the 8 save tests pass.
- The two spikes still build and give their recorded results.

### M0-03 Repeatable PhysX build

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `native/physx` | M0-02 | Automatic | Claude |

**What:** Build PhysX 5.9.1 for the processor once, and reuse it until a setting changes.

**Start from:** `spikes/02-physics/build.rs` (sources and flags), `spikes/17-character/build.sh` (the character sources the first one skips).

**Watch out:** Keep fused multiply-add off (`-ffp-contract=off`), or results can differ between builds. PhysX needs C++17; newer standards reject some of it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M0-03.1 | `cargo xtask setup`: fetch tag `110.3-omni-and-physx-5.9.1` to a folder outside the repository and check that it is commit `4f5f477`. | Critical | - | Done |
| M0-03.2 | Compile with Clang 23.1.7: AVX2, no graphics card support, no debugger link, character controller included, static library. | Critical | M0-03.1 | Done |
| M0-03.3 | Cache by a hash of commit, compiler version, flags and file list. Print why a rebuild happens. | High | M0-03.2 | Done |
| M0-03.4 | Add a checked variant (`PX_CHECKED`) that reports wrong use of the PhysX interface, for tests. | Medium | M0-03.2 | Done |
| M0-03.5 | Smoke test: drop 100 boxes for 600 steps twice and compare every position bit for bit. | High | M0-03.2 | Done |

**Done when:**

- A second run of `setup` does no compiling.
- The smoke test passes on both variants.

### M0-04 One command that checks a change

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `xtask` | M0-02 | Automatic | Claude |

**What:** `cargo xtask check` is the gate every change passes. It prints what failed and how to fix it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M0-04.1 | Format, `clippy` with warnings as errors, tests, documentation examples. | Critical | - | Done |
| M0-04.2 | Unsafe allow-list from `PLAN.md` section 5: fail when a crate outside the list uses unsafe code. | High | M0-04.1 | Done |
| M0-04.3 | Licences: allow-list for dependencies, and refuse any path or text that points into `OSS/`. | High | M0-04.1 | Done |
| M0-04.4 | Public interface list per crate, generated from the code. A difference fails until it is approved in the same change. | Medium | M0-04.1 | Done |
| M0-04.5 | `cargo xtask doctor`: check Rust, Clang, Windows SDK, shader compiler, graphics driver and free disk space, with a fix for each. | Medium | - | Done |
| M0-04.6 | Check this file: unique IDs, dependencies that exist, no loops, and no task marked done before its dependencies. | Medium | M0-04.1 | Done |

**Done when:**

- Each check has a test that makes it fail on purpose.
- A full check of an unchanged tree takes under a minute.

### M0-05 Speed measurements that can be trusted

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | Done | M | `xtask` | M0-04 | Automatic | Claude |

**What:** `cargo xtask bench` runs a named benchmark five times, one at a time, and compares it with the last accepted result.

**Start from:** `crates/valkyrie-save/examples/measure.rs` as the first benchmark.

**Watch out:** Spike timings varied by up to 30% between runs. Set limits from the measured spread, not from a guess.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M0-05.1 | Record format (JSON): commit, settings, seed, versions, hardware, values with units, warnings. | High | - | Done |
| M0-05.2 | Runner: refuse to start when the processor or graphics card is busy. Run five times and report median and spread. | High | M0-05.1 | Done |
| M0-05.3 | Accepted results in the repository, one file per benchmark. Accepting a new one is a visible change. | High | M0-05.2 | Done |
| M0-05.4 | Judge a result: slower than the accepted median by more than the known spread fails. | Medium | M0-05.3 | Done |

**Done when:**

- Five runs of the save benchmark are recorded and their spread is known.
- An added 20 ms sleep makes the check fail.

### M0-06 Working rules for agents, proven on a clean copy

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | Done | S | `docs` | M0-03, M0-04, M0-05 | You | Claude |

**What:** A new agent can clone, build, check and find its next task without asking.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M0-06.1 | Compare `AGENTS.md`, `CLAUDE.md` and `.claude/` (written before milestone 0) with the commands that now exist, and fix what differs. Try each skill and subagent once. | High | - | Done |
| M0-06.2 | A crate template: purpose, rules, one runnable example, test layout. | Medium | - | Done |
| M0-06.3 | You clone into an empty folder. An agent there runs `setup` and `check`, and write down every missing step. | High | M0-06.1 | Done |
| M0-06.4 | Hosted checks (build and tests, no graphics card). Only after you decide to publish the repository. | Low | M0-06.3 | Dropped (comes with M12-06, if the repository is published) |

**Done when:**

- A clean clone passes `cargo xtask check` with the documented commands only.

## M1. Headless core

**Goal:** A World that loads a scene, runs, and gives the same result every time.

### M1-01 Agree the interfaces of the three core crates

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `core`, `ecs`, `scene` | M0-06 | You | Claude |

**What:** Public types, function signatures and tests first, so everything after them has something fixed to build on.

**Start from:** `oss-insights.md` sections 4.1 to 4.3, `spikes/01-ecs/own-core/src/ecs.rs`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-01.1 | Write the public types with `todo!()` bodies: entity, IDs, component, registry, query, system, schedule, commands, snapshot, hash, scene, patch. | Critical | - | Done |
| M1-01.2 | Write three short example programs against them: a moving crowd, a prefab with overrides, a snapshot and restore. | High | M1-01.1 | Done |
| M1-01.3 | Read `bevy_ecs` and `bevy_bsn` for traps we have not covered. Note the ideas in our own words. | High | M1-01.1 | Done |
| M1-01.4 | Review with you, change, and accept the interface list. | Critical | M1-01.2, M1-01.3 | Done |

**Done when:**

- The examples compile.
- You approved the interface.

### M1-02 Core types: IDs, positions, clock, random numbers, errors

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-core` | M1-01 | Automatic | Claude |

**What:** Small types every other crate uses. They also compile for Wasm.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-02.1 | `Error`: code, message, entity, file and line, suggested fix. Printable and convertible to JSON. | Critical | - | Done |
| M1-02.2 | `StableId`: 64-bit, written as 16 hex digits. IDs for things spawned in play come from a seeded counter kept in the World. | Critical | - | Done |
| M1-02.3 | `WorldPos`: three 64-bit numbers, with exact conversion to 32-bit relative to an origin and back. | High | - | Done |
| M1-02.4 | `Tick` and `Clock`: whole ticks, 60 per second by default, any rate per game. Catching up is capped and dropped time is reported. | Critical | - | Done |
| M1-02.5 | Random numbers: xoshiro256** seeded with SplitMix64, one stream per name. State can be saved. Test against published reference values. | High | - | Done |
| M1-02.6 | Hashing of plain data by its bits, with one fixed rule for -0 and NaN. | High | - | Done |
| M1-02.7 | One thread pool for the whole engine, sized once at start. Left out of the Wasm build. | High | - | Done |

**Done when:**

- The crate builds for Windows and for Wasm.
- The same seed gives the same first 10,000 numbers on every run.

### M1-03 Component storage and registry

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | L | `valkyrie-ecs` | M1-02 | Automatic | Claude |

**What:** Store components in pages of 1,024 rows, described well enough for agents and tools to read them by name.

**Start from:** `spikes/01-ecs/own-core/src/ecs.rs`.

**Watch out:** The spike allows 64 component types, finds them by Rust type only, and can hand out two writable views of the same data. None of that carries over. Deleting moves the last row into the gap, so row order depends on history.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-03.1 | `#[derive(Component)]` (needs a small helper crate): fixed-size plain data only, with name, units, range, default and docs. | Critical | - | Done |
| M1-03.2 | Registry by stable name, no limit on the number of types, exported as JSON Schema. | Critical | M1-03.1 | Done |
| M1-03.3 | Archetype tables of pages, entities as generational handles, spawn, despawn, add and remove components. | Critical | M1-03.1 | Done |
| M1-03.4 | Change tick per page and column, set only when something is written. | High | M1-03.3 | Done |
| M1-03.5 | Side stores for text, lists and handles. Components hold an index. Unused entries are found and freed in a fixed order. | High | M1-03.3 | Done |
| M1-03.6 | Test the unsafe code with Miri and with random sequences checked against a simple map. The store needs no unsafe code, so only the random sequences apply. | High | M1-03.3 | Done |

**Done when:**

- One million random operations match the simple map.
- Every component in the engine appears in the exported schema with units and docs.

### M1-04 Queries that cannot alias

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-ecs` | M1-03 | Automatic | Claude |

**What:** Typed queries for engine code, and queries by component name for agents and scripts.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-04.1 | Queries over read, write, optional, with, without and changed-since, walking pages in order. | Critical | - | Done |
| M1-04.2 | Refuse a system whose queries could write the same data twice. Safe code must have no way round it. | Critical | M1-04.1 | Done |
| M1-04.3 | Parallel walk by page on the shared thread pool. Results are gathered in page order. | High | M1-04.1 | Done |
| M1-04.4 | Queries by name, returning typed values, used by the command layer and scripts. | High | M1-04.1 | Done |

**Done when:**

- Tests that should not compile, do not compile.
- Parallel and single-threaded walks give identical results.

### M1-05 Scheduler that refuses unclear order

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-ecs` | M1-04 | Automatic | Claude |

**What:** Run systems in parallel where that is safe, and stop at startup where the order is not stated.

**Start from:** `bevy_ecs/src/schedule/` for finding unordered systems. Bevy has the check switched off by default; ours is always on.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-05.1 | Each system declares what it reads and writes, worked out from its queries. Order is stated with before and after. | Critical | - | Done |
| M1-05.2 | Two systems that touch the same data without a stated order: error at startup, naming both systems and the component. | Critical | M1-05.1 | Done |
| M1-05.3 | Run in parallel groups. Single-threaded mode runs the same order. | High | M1-05.1 | Done |
| M1-05.4 | Deferred creation and deletion, applied at fixed points, in system order and then request order. | Critical | M1-05.1 | Done |
| M1-05.5 | Single-value resources and events with a fixed reading order. | High | M1-05.4 | Done |
| M1-05.6 | Print the schedule as text and as a graph, so an agent can see why something ran when it did. | Medium | M1-05.1 | Done |

**Done when:**

- Two unordered writers refuse to start, with a message that says how to fix it.

### M1-06 Snapshot, restore and state hash

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-ecs` | M1-05 | Automatic | Claude |

**What:** Copy the World cheaply, bring it back, and compare two worlds with one number.

**Watch out:** Row order depends on history, so two equal worlds can store rows differently. The hash must not depend on it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-06.1 | Snapshots share pages and copy a page only when it is written. Side stores, resources, clock and random streams are included. | Critical | - | Done |
| M1-06.2 | Restore, including entity handles and the ID counter. | Critical | M1-06.1 | Done |
| M1-06.3 | Hash each entity by `StableId` and combine so that row order does not matter. Hash only pages that changed. | Critical | - | Done |
| M1-06.4 | Find the first difference between two worlds: tick, entity, component, field and both values. | High | M1-06.3 | Done |

**Done when:**

- A 100,000-entity snapshot restores in under 50 ms.
- Running on from a restored snapshot gives the same hashes as the original run.

### M1-07 Read and write `.valk` scenes

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | Done | M | `valkyrie-scene` | M1-03 | Automatic | Claude |

**What:** As an agent, I can read, edit and merge a scene as text.

**Start from:** `valk_spaced` and `parse_valk` in `spikes/07-scripts/merge.py`; `bevy_bsn` for error positions.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-07.1 | Write the format down: sorted by `StableId`, one field per line, a blank line after each field, exact text for numbers. Include a version line. | Critical | - | Done |
| M1-07.2 | Parser that names file, line and field for every mistake, and reports all mistakes at once. | Critical | M1-07.1 | Done |
| M1-07.3 | Writer whose output never depends on memory order. Numbers must read back to the same bits. | Critical | M1-07.1 | Done |
| M1-07.4 | Load creates entities sorted by `StableId`. An unknown component is an error with the nearest known name. | High | M1-07.2 | Done |
| M1-07.5 | Versioned components, with a function that upgrades old data on load. | Medium | M1-07.2 | Done |
| M1-07.6 | Feed the parser random and broken text: it must return errors and never crash. | Medium | M1-07.2 | Done |

**Done when:**

- Load and save gives the same file byte for byte.
- Every broken sample file reports the right line and field.

### M1-08 Prefabs and the parent tree

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-scene` | M1-07 | Automatic | Claude |

**What:** As an agent, I can define a street lamp once, place it a thousand times, and change one copy.

**Start from:** `bevy_transform` skips trees that did not move. Take the idea.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-08.1 | Parent component, with an error for loops and missing parents. | High | - | Done |
| M1-08.2 | Things that never move get their final position once, at load. Moving trees are updated each tick, and only if something moved. | High | M1-08.1 | Done |
| M1-08.3 | A prefab is a scene file. A copy names it and stores only what differs. Prefabs can contain prefabs; loops are refused. | High | - | Done |
| M1-08.4 | List, apply and revert overrides one at a time. | High | M1-08.3 | Done |
| M1-08.5 | IDs inside a copy come from the copy's ID and the ID in the prefab, so they stay the same on every load. | Medium | M1-08.3 | Done |

**Done when:**

- Changing the prefab changes all copies except the overridden fields.
- 40,000 fixed props cost nothing per tick.

### M1-09 Difference, patch and merge

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-scene` | M1-07 | Automatic | Claude |

**What:** As one of several agents, I can change a scene without losing anyone else's work.

**Start from:** `merge_semantic` in `spikes/07-scripts/merge.py`; `AzCore/DOM` in O3DE for patches by path.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-09.1 | Difference between two scenes as a list of changes by entity, component and field. | High | - | Done |
| M1-09.2 | Apply a patch with an expected revision. A stale patch is refused with the current value. | High | M1-09.1 | Done |
| M1-09.3 | Check a patch without applying it. | High | M1-09.1 | Done |
| M1-09.4 | Three-way merge by field. A real conflict is marked with both values. | High | M1-09.1 | Done |
| M1-09.5 | Port the 800 merge cases from the spike as tests. | High | M1-09.4 | Done |

**Done when:**

- 800 of 800 merge cases give the expected scene.

### M1-10 Proof of speed and sameness

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | tests | M1-06, M1-08, M1-09 | Automatic | Claude |

**What:** The tests that every later milestone keeps running.

**Start from:** `spikes/01-ecs/own-core/src/main.rs` for the workload.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M1-10.1 | Port the spike 1 workload: 100,000 entities with heavy creation and deletion. | Critical | - | Done |
| M1-10.2 | Record the hash of every tick for 10,000 ticks and compare 1, 8 and 16 threads. | Critical | M1-10.1 | Done |
| M1-10.3 | Replay file format, and `tests/replays/` with the first recorded run. | High | M1-10.2 | Done |
| M1-10.4 | Add it to `cargo xtask bench` with its measured spread. | High | M1-10.1 | Done |

**Done when:**

- The workload takes under 8 ms per tick (the spike took 4.1 ms).
- 10,000 ticks give the same hash on 1, 8 and 16 threads.

## M2. Agent interface

**Goal:** An agent that has never seen the engine can inspect, change, run and check a world.

### M2-01 Agree the command and tool interface

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `control`, `engine`, `valk` | M1-10 | You | Claude |

**What:** The one door for every change from outside. This is the engine's main promise, so it gets its own review.

**Start from:** `Tron2.Core` in `Simulator-test-main/v8.6/tron2-openclaw-adapter/bridge/Tron2WorldEngine/src`; tool list in `oss-insights.md` section 5.

**Watch out:** Do not copy the Tron2 bridge: it takes the actor's identity from the web address, so any client can act as anyone.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-01.1 | Types for command, permission, request number, result, transaction, journal and tool. | Critical | - | Done |
| M2-01.2 | Write out five complete agent conversations by hand: inspect, edit, run, fail, fix. Change the interface where they feel clumsy. | High | M2-01.1 | Done |
| M2-01.3 | Review with you and accept. | Critical | M2-01.2 | Done |

**Done when:**

- You approved the interface and the five conversations.

### M2-02 Engine that runs without a graphics card

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-engine` | M2-01 | Automatic | Claude |

**What:** Put the core crates together and run ticks in `null` mode.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-02.1 | Start from settings: run mode (`null`, `offscreen`, `window`), tick rate, thread count, scene. Clear error when a mode is not available. | Critical | - | Done |
| M2-02.2 | The tick order from `PLAN.md` section 4.2, with named points where later crates add their systems. | Critical | M2-02.1 | Done |
| M2-02.3 | `step(n)`, run until a condition, and run faster than real time. | High | M2-02.1 | Done |
| M2-02.4 | Publish the finished state after each tick for readers. Readers never see a half-done tick. | High | M2-02.2 | Done |
| M2-02.5 | Clean shutdown, also after an error. | Medium | M2-02.1 | Done |

**Done when:**

- An empty world runs 10,000 ticks in `null` mode on a PC without a usable graphics card.

### M2-03 Command queue with permissions

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-control` | M2-02 | Automatic | Claude |

**What:** An agent proposes; the engine decides, applies the command at the next tick, and answers.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-03.1 | Commands for spawn, despawn, set, add, remove, reparent and call, checked against the registry before they are queued. | Critical | - | Done |
| M2-03.2 | Identity comes from the connection. Each identity has read, write and execute rights. | Critical | M2-03.1 | Done |
| M2-03.3 | Apply in arrival order at the start of a tick. Answer by request number with accepted, done or refused, and what changed. | Critical | M2-03.1 | Done |
| M2-03.4 | Limits per connection: queue length, command size, rate. | High | M2-03.3 | Done |

**Done when:**

- A command cannot claim another identity.
- The same commands in the same ticks give the same hash.

### M2-04 Transactions and undo

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | Done | M | `valkyrie-control` | M2-03 | Automatic | Claude |

**What:** As an agent, I can make several changes as one step, look at the result, and keep it or throw it away.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-04.1 | Begin, commit and roll back. Nothing outside sees a change before commit. | Critical | - | Done |
| M2-04.2 | Revision per field. A commit based on an old value is refused and shows the current one. | Critical | M2-04.1 | Done |
| M2-04.3 | One undo step per transaction, with a label. Undo and redo. | High | M2-04.1 | Done |
| M2-04.4 | Dry run: every error the transaction would cause, without applying it. | High | M2-04.1 | Done |
| M2-04.5 | Port the 8-agent editing test from spike 7. | High | M2-04.2 | Done |

**Done when:**

- Eight agents making 2,400 edits lose none, with about as few retries as the spike (64).

### M2-05 Journal, replay and branches

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | Done | M | `valkyrie-control` | M2-04 | Automatic | Claude |

**What:** As an agent, I can record a failure, replay it exactly, and try several fixes from the same moment.

**Watch out:** Until milestone 3 this covers everything except physics. PhysX cannot save a running simulation; see M3-01.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-05.1 | Journal: start state, seed, engine version, and every command with its tick. | Critical | - | Done |
| M2-05.2 | Replay, checking the hash at every tick. Stop at the first difference and name the component. | Critical | M2-05.1 | Done |
| M2-05.3 | Checkpoints every N ticks, so a replay can start in the middle. | High | M2-05.1 | Done |
| M2-05.4 | Fork N branches from a checkpoint and run them side by side, each with its own changes. | High | M2-05.3 | Done |
| M2-05.5 | Refuse a journal from a different engine version, and say so. | Medium | M2-05.1 | Done |

**Done when:**

- Replaying a journal gives the same hash at every tick.
- 20 branches with no changes all end with the same hash.

### M2-06 Rules that must never break

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-control` | M2-05 | Automatic | Claude |

**What:** As an agent, I can state "no car is below the road" and have it checked at every tick.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-06.1 | Rules as data: a query, a comparison, and how long it may fail. No code needed for common cases. | High | - | Done |
| M2-06.2 | Check after each tick. A failure gives the rule, tick, entity, values and a checkpoint from just before. | High | M2-06.1 | Done |
| M2-06.3 | Built-in rules: finite numbers, inside the world, parents exist, speed limits. | Medium | M2-06.1 | Done |

**Done when:**

- A broken rule stops the run and leaves a checkpoint that reproduces it.

### M2-07 One tool list for the command line and MCP

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-control` | M2-03 | Automatic | Claude |

**What:** Define each tool once. The command line and MCP are two ways to call it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-07.1 | Tool definition: name, purpose, input and output schema, and whether it reads, writes or executes. | Critical | - | Done |
| M2-07.2 | List, describe and search tools. Only a few are shown at first. | High | M2-07.1 | Done |
| M2-07.3 | Page and cap every answer. Say when something was cut and how to get the rest. | High | M2-07.1 | Done |
| M2-07.4 | A test that every tool can be reached both ways and gives the same answer. | High | M2-07.1 | Done |

**Done when:**

- Nothing is possible in only one of the two.

### M2-08 The `valk` command line

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | Done | M | `valk` | M2-07, M2-05 | Automatic | Claude |

**What:** As a person or an agent, I can do everything from a terminal.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-08.1 | `valk run`, `step`, `query`, `get`, `patch`, `undo`, with text for people and JSON for programs. | Critical | - | Done |
| M2-08.2 | `valk record`, `replay`, `fork`, `check`, with exit codes that a script can rely on. | High | M2-08.1 | Done |
| M2-08.3 | `valk merge`, usable as a git merge driver for `.valk`. It prints the git settings to add and does not change git itself. | High | M2-08.1 | Done |
| M2-08.4 | `valk api dump`: every component, tool and error code as JSON. | High | M2-08.1 | Done |
| M2-08.5 | A long-running session that several commands can talk to, over a local pipe. | Medium | M2-08.1 | Done |

**Done when:**

- The five conversations from M2-01 can be played from the terminal.

### M2-09 MCP server

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | Done | M | `valk` | M2-07 | Automatic | Claude |

**What:** As an AI agent, I can connect and use the engine with no setup beyond one command.

**Start from:** `rmcp`, the official Rust library. `bevy_remote` for a full set of world calls.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-09.1 | `valk mcp` over stdio, serving the shared tool list. | Critical | - | Done |
| M2-09.2 | Errors as data with the suggested fix, not as plain text. | High | M2-09.1 | Done |
| M2-09.3 | Long runs report progress and can be cancelled. | High | M2-09.1 | Done |
| M2-09.4 | Local pipe or port for a running game. A port needs a token and listens on this PC only. | Medium | M2-09.1 | Done |

**Done when:**

- A real MCP client lists the tools, edits a world, steps it and reads the result.

### M2-10 Seeing what happens inside

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-control` | M2-07 | Automatic | Claude |

**What:** As an agent, I can find out what is in the world, what went wrong and what is slow.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-10.1 | World summary: counts by kind, size and area, short enough to read in one answer. | High | - | Done |
| M2-10.2 | Logs by tick, level, system and entity. A system's error is kept as data. | High | - | Done |
| M2-10.3 | Time per system and memory per category, as JSON. | High | - | Done |
| M2-10.4 | Watch a query and receive only changes. | Medium | M2-10.1 | Done |
| M2-10.5 | Which system last wrote this component, and at which tick. | Medium | M2-10.1 | Done |

**Done when:**

- From a failed rule, an agent can reach the entity, its recent changes and the system that wrote it.

### M2-11 Documentation written for agents

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `docs` | M2-08, M2-09 | Automatic | Claude |

**What:** No model has seen this engine, so it must explain itself.

**Watch out:** The hand-written agent notes in the Unity prototype already disagreed with its code. Generate what can be generated.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-11.1 | Reference generated from the registry and tool list, checked in `cargo xtask check`. | High | - | Done |
| M2-11.2 | One short guide per job: inspect, edit a scene, run and check, find a bug. | High | - | Done |
| M2-11.3 | Every example runs as a test. | High | M2-11.2 | Done |
| M2-11.4 | Error code pages: cause, example, fix. | Medium | M2-11.1 | Done |

**Done when:**

- Changing a component without its docs fails the check.

### M2-12 Ten tasks for ten fresh agents

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | L | `tests/tasks` | M2-06, M2-10, M2-11 | You | Claude |

**What:** Find out whether agents do well with this engine. It is the biggest risk in the plan.

**Start from:** `spikes/18-agent-test` (task, hidden courses, `grade.py`).

**Watch out:** One agent did one coding task well in the spike. That is not a success rate, and it did not use this interface.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M2-12.1 | Write ten small tasks with automatic checks the agent does not see, such as find the broken entity, move ten lamps, repair a merge, explain a failed replay. | Critical | - | Done |
| M2-12.2 | Runner: a clean copy per agent, protected files checked afterwards. It records success, tries, time and tokens. | High | M2-12.1 | Done |
| M2-12.3 | Try the runner on one task and fix unclear wording. | High | M2-12.2 | Done |
| M2-12.4 | Run one fresh agent per task, after your yes because it uses your token budget. | Critical | M2-12.3 | Done |
| M2-12.5 | Fix what confused them, and write the results into `spikes.md`. | High | M2-12.4 | Done |

**Done when:**

- At least 8 of 10 tasks succeed without reading engine source, or you have decided what to change.

## M3. Physics and movement

**Goal:** Things fall, crash, drive and walk, with the same result every time.

### M3-01 Experiment: rebuild PhysX at a checkpoint

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | experiment | M2-05, M0-03 | You | Claude |

**What:** PhysX cannot save a running simulation. Find out whether rebuilding it from the World gives branches that match each other in a busy scene.

**Start from:** `spikes/02-physics/native/physx_shim.cpp`; the small two-world test recorded in `spikes.md` section 2.

**Watch out:** In the spike, going on from restored positions left bodies up to 32 m from the original run. Matching the original is not expected unless it rebuilds at the same tick too.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-01.1 | Scene with 2,000 bodies: stacks, joints, a vehicle, sleeping bodies, broken welds. Save everything PhysX needs as plain data. | Critical | - | Done |
| M3-01.2 | Destroy and rebuild in `StableId` order, 20 times from one checkpoint. Compare hashes for 600 ticks, on 1 and 8 threads. | Critical | M3-01.1 | Done |
| M3-01.3 | Measure the rebuild time and how big the visible jump is when a running game rebuilds. | High | M3-01.2 | Done |
| M3-01.4 | Let the original run rebuild at every checkpoint too, and check that it then matches. | High | M3-01.2 | Done |
| M3-01.5 | Write down the result and decide with you: keep the design, or replay from the start of short scenarios. | Critical | M3-01.2, M3-01.3, M3-01.4 | Done |

**Done when:**

- A written result with numbers, and `PLAN.md` section 4.5 updated to match.

### M3-02 Experiment: PhysX on the engine's thread pool

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | experiment | M1-02, M0-03 | Automatic | Claude |

**What:** Replace PhysX's own worker threads with ours, through `PxCpuDispatcher`.

**Watch out:** PhysX's sleeping workers had slow steps of 57 ms at 16 threads. Yielding workers fixed that but kept 8 cores busy.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-02.1 | Implement `submitTask` and `getWorkerCount` on the shared pool. | Critical | - | Done |
| M3-02.2 | Time 5,000 bodies on 8 and 16 threads: typical and slowest 1%, and how many cores stay busy. | High | M3-02.1 | Done |
| M3-02.3 | Repeat with other game work running at the same time, as in `spikes/09-combined/physics-compare.sh`. | High | M3-02.1 | Done |
| M3-02.4 | Check that results are identical to PhysX's own workers. | Critical | M3-02.1 | Done |

**Done when:**

- A chosen design with numbers. The slowest 1% beat today's 16 ms on 8 threads.

### M3-03 Agree the physics interfaces

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `physics`, `vehicle` | M3-01, M3-02 | You | Claude |

**What:** Bodies, shapes, joints, areas, queries, characters and vehicles as components and calls.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-03.1 | Public types and example programs. No PhysX type is visible outside the crate. | Critical | - | Done |
| M3-03.2 | List every value PhysX needs to be rebuilt, and check that each one lives in a component. | High | M3-03.1 | Done |
| M3-03.3 | Review with you and accept. | Critical | M3-03.2 | Done |

**Done when:**

- You approved the interface.

### M3-04 Physics crate and its thin C interface

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | L | `valkyrie-physics` | M3-03 | Automatic | Claude |

**What:** The only place that touches PhysX, with the settings we chose.

**Start from:** `spikes/02-physics/native/physx_shim.cpp`, `spikes/13-building/building.h`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-04.1 | C interface with opaque handles, plain structs and error codes. PhysX errors reach our log with the entity's name. | Critical | - | Done |
| M3-04.2 | Agreed settings: TGS, 8 position and 1 velocity iterations, enhanced determinism, push-apart cap 5 m/s. | Critical | M3-04.1 | Done |
| M3-04.3 | Continuous collision switched on for a body as it passes 10 m/s and off again when slow, checked every step. | High | M3-04.2 | Done |
| M3-04.4 | Shapes: box, sphere, capsule, convex hull. Triangle mesh and height field for the fixed world only. | High | M3-04.1 | Done |
| M3-04.5 | Collision layers and materials with friction and bounce, from data. | High | M3-04.1 | Done |
| M3-04.6 | Bodies are created and removed in a fixed order. | High | M3-04.1 | Done |

**Done when:**

- The fast-ball tests pass, including a ball that starts slow and is thrown.

### M3-05 Copy between the World and PhysX

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-physics` | M3-04 | Automatic | Claude |

**What:** The World owns the state. PhysX is a system that reads and writes it.

**Start from:** `spikes/15-ecs-physics/native.cpp` (`getActiveActors`).

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-05.1 | Before the step: forces, speeds and targets for moved objects, in batches. | Critical | - | Done |
| M3-05.2 | After the step: copy only bodies that moved. Store position, rotation, speeds and whether asleep. | Critical | M3-05.1 | Done |
| M3-05.3 | Keep the link from body to entity correct when entities are created, deleted or change components. | High | M3-05.2 | Done |
| M3-05.4 | Contact, trigger and joint-break events in a fixed order. | High | M3-05.2 | Done |
| M3-05.5 | Rebuild all of PhysX from components, as decided in M3-01. | High | M3-05.2 | Done |

**Done when:**

- Copying 10,000 bodies takes under 0.3 ms.
- A saved and reloaded scene continues the same way twice.

**Not met (31 December 2026):** copying 10,000 moving bodies takes about 1.06 ms. Moved to M3-15.1.

### M3-06 Joints, gravity fields and ragdolls

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-physics` | M3-05 | Automatic | Claude |

**What:** As a game maker, I can build doors, ropes, welded walls, low-gravity rooms and falling people.

**Watch out:** PhysX 5.9.1 has no joint projection setting. Raising iterations for one body raises them for everything it touches.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-06.1 | Joints: fixed, hinge, ball, slider, distance, with limits, motors and a breaking force. | High | - | Done |
| M3-06.2 | Keep contact on between welded pieces. PhysX turns it off by default. | High | M3-06.1 | Done |
| M3-06.3 | Gravity as a field the engine applies per body: direction and strength by area. | Medium | - | Done |
| M3-06.4 | Ragdolls with PhysX articulations. Compare the stretch in the truck crash with joints (5 to 12 cm). | High | M3-06.1 | Done |

**Done when:**

- The wall of 660 bricks loses no welds before it is hit.
- Ragdoll stretch is at most 4 cm in the truck crash, or the reason it cannot be is written down.

**Test condition:** in the 660-brick test the welds cannot break for the first two seconds, as in spike 2. When they\ncan, 65 break as the wall takes up its own weight from a standing start (`spikes.md`).

### M3-07 Questions to the physics world

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-physics` | M3-05 | Automatic | Claude |

**What:** As game code, I can ask what is in front of me, thousands of times per tick.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-07.1 | Batches of rays, sweeps and overlaps with layers and entities to ignore. | High | - | Done |
| M3-07.2 | Results in the order asked, whatever the thread count. Ties are broken by `StableId`. | High | M3-07.1 | Done |
| M3-07.3 | The same calls as tools for agents. | Medium | M3-07.1 | Done |

**Done when:**

- 10,000 rays give the same results on 1 and 8 threads, and their time is recorded.

### M3-08 Physics areas and shifting the origin

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | Done | M | `valkyrie-physics` | M3-05 | Automatic | Claude |

**What:** Each area is a PhysX scene with its own origin, so 32-bit physics stays precise far from the centre.

**Watch out:** PhysX calls `shiftOrigin` expensive, and character controllers must be told about it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-08.1 | Area component: origin, bounds, gravity. A small game has exactly one. | High | - | Done |
| M3-08.2 | Shift when the action moves a few kilometres. Measure the cost and spread it if needed. | High | M3-08.1 | Done |
| M3-08.3 | Run the stack, vehicle and character tests at 0, 10 and 100 km. | High | M3-08.2 | Done |
| M3-08.4 | Move a sleeping body from one area to another. Full support belongs to M10-06. | Low | M3-08.1 | Done |

**Done when:**

- Results at 100 km pass the same limits as at the centre.
- Shifting during play causes no frame over 16.6 ms in the test scene.

**Weakly checked:** the frame limit while shifting rests on one measurement (slowest tick 1.3 ms), not on a test.

### M3-09 Cars, motorcycles and tracked vehicles

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | L | `valkyrie-vehicle` | M3-07 | Automatic | Claude |

**What:** As a player, I can drive. The module from spike 14 becomes an engine crate.

**Start from:** `spikes/14-vehicle-module/src` (`vehicle.rs`, `desc.rs`, `presets.rs`). Keep `LICENSE-JOLT` with it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-09.1 | Move the module over. Its `Ground` trait is answered by `valkyrie-physics`; the spike's own C++ goes away. | High | - | Done |
| M3-09.2 | Vehicle state as plain components, so save, replay and branches include gear, engine speed and wheels. | High | M3-09.1 | Done |
| M3-09.3 | Port the comparison with Jolt as tests, using the recorded numbers in `results.txt`. | High | M3-09.1 | Done |
| M3-09.4 | Fix the flicker at the rev limiter on hills. | Medium | M3-09.1 | Done |
| M3-09.5 | Drive over real road meshes: seams between triangles, kerbs, slopes. Wheels must not catch on seams. | High | M3-09.1 | Done |
| M3-09.6 | Check the agent's four reports: car turns wide, weak braking in low gear, motorcycle spins at about 30 m/s, no published figures. | Medium | M3-09.1 | Done |

**Done when:**

- Driving results stay within 2% of the numbers recorded in the tests. They were the spike's table until the flicker was
  fixed (decided by the person, 31 December 2026); the lines that moved say what the spike had.
- 200 cars take no longer than in the spike (0.84 ms on 8 threads), within the known spread.
  Not met: the physics systems take 1.19 ms (tick 1.76 ms). M3-14 carries it.

### M3-10 Vehicle controls that cannot be misread

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `valkyrie-vehicle` | M3-09 | Automatic | Claude |

**What:** As an agent, I can drive any vehicle correctly without reading its source. In spike 18 a fresh agent found the throttle, the tank's handbrake and the track controls surprising or unexplained.

**Start from:** `drive_tracks` and `Input` in `spikes/14-vehicle-module/src`; the findings in `spikes.md` section 11.

**Watch out:** The spike's default input sets both tracks to 1, so a test with only the default input would have missed the tank crash. Test all zeros as well.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-10.1 | New `VehicleInput`: `throttle` 0 to 1, `brake` 0 to 1, `reverse` yes or no, `steer` -1 to 1 with right positive, `handbrake` 0 to 1. Throttle never means reverse, and braking never selects reverse. | High | - | Done |
| M3-10.2 | Tracks: `left_track` and `right_track`, -1 to 1. Opposite signs turn on the spot. Both zero means no drive; the spike reads that as straight ahead. | High | M3-10.1 | Done |
| M3-10.3 | Helper that turns throttle and steer into track values, for simple tank driving. | High | M3-10.2 | Done |
| M3-10.4 | What a vehicle can do (kind of drive, handbrake, reverse, leaning) is worked out from its description, not stored as separate flags that could disagree. | High | M3-10.1 | Done |
| M3-10.5 | Using a control the vehicle lacks gives an error that names the control and the vehicle. Give tanks a working handbrake or say they have none. | High | M3-10.4 | Done |
| M3-10.6 | Regression test: every preset for 600 ticks with the default input, and again with every field zero. No crash, no NaN, and it stays where it is. | Critical | M3-10.2 | Done |
| M3-10.7 | Any non-zero control wakes a parked vehicle, and the docs say so. | Medium | M3-10.1 | Done |
| M3-10.8 | Publish measured figures per preset: turning radius by speed, top speed, stopping distance. Generate them from a test. | Medium | M3-10.4 | Done |

**Done when:**

- The regression test runs in `cargo xtask check`.
- A fresh agent drives all three vehicles from the documentation alone.

**Fresh agent (31 December 2026):** passed task 11, all three vehicles from the documentation alone (`spikes.md`). One run.

### M3-11 Walking, climbing and the camera

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | L | `valkyrie-physics` | M3-07, M3-08 | Automatic | Claude |

**What:** As a player, I can walk, jump, climb, swing and look around without the camera entering walls.

**Start from:** `spikes/17-character/main.cpp`.

**Watch out:** Without `eCONSTRAINED` climbing, a character climbs a 60 cm ledge. Without the ride callback, moving platforms leave it behind.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-11.1 | Character component with both settings, step height, slope limit, own gravity and up direction. | High | - | Done |
| M3-11.2 | Push loose objects through their centre, or they tip over. Limit what a character can climb on. | High | M3-11.1 | Done |
| M3-11.3 | Camera: first and third person, swept sphere against walls, smoothing, field of view, reduced-motion setting. | High | - | Done |
| M3-11.4 | Rope swing, wall run and ledge grab as separate modules that a game can leave out. | Medium | M3-11.1 | Done |
| M3-11.5 | Port all checks of spike 17, with the numbers. | High | M3-11.1 | Done |

**Done when:**

- Every check of spike 17 passes, also 100 km from the centre.

### M3-12 Buildings that break

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-physics` | M3-06 | Automatic | Claude |

**What:** As a player, I can drive a truck through a wall and see the pieces fall.

**Start from:** `spikes/13-building/building.h`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-12.1 | Breakable component: pieces cut beforehand, welds with a breaking force, all from data. | High | - | Done |
| M3-12.2 | Hold a building still until something hits it, then free only the part around the hit. | High | M3-12.1 | Done |
| M3-12.3 | Pieces that lose all support fall. Pieces at rest go back to being cheap. | High | M3-12.2 | Done |
| M3-12.4 | Limit loose pieces per building and remove the smallest first, in a fixed order. | Medium | M3-12.2 | Done |

**Done when:**

- The truck test of spike 13 gives the same broken welds on 1 and 8 threads.
- An untouched building costs nothing measurable per tick.

**Not met (31 December 2026):** the whole tick of an untouched building is 0.51 ms, and one body faster than 0.5 m/s\nanywhere makes the breaking system read every shape in that tick.

### M3-13 Physics checks that run on every change

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | tests | M3-09, M3-11, M3-12 | Automatic | Claude |

**What:** Turn the numbers in `spikes.md` section 2 into tests.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-13.1 | Accuracy table: stack, heavy load, free fall, slide, bounce, pendulum, fast balls, welds. | Critical | - | Done |
| M3-13.2 | 36,000 steps on 1 and 8 threads with a hash at every step. A shorter version runs on every change. | Critical | - | Done |
| M3-13.3 | 20 branches from one checkpoint, with vehicles, characters and a broken building in the scene. | High | M3-13.2 | Done |
| M3-13.4 | Time 5,000 bodies on 8 threads as a benchmark. | High | - | Done |

**Done when:**

- 5,000 bodies take at most 7.8 ms on 8 threads, and the slowest 1% beat 16 ms.
- All hashes match.

**Not met (31 December 2026):** 5,000 bodies took 8.15 ms at best and 9.5 ms with 1.4 cores busy elsewhere (PhysX's own step 7.5 to 8.8 ms). The slowest 1% were under 16 ms in every run. Not yet measured on an idle PC. Moved to M3-15.2.

### M3-14 Vehicles: speed, braking in low gear and the spike's numbers

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `valkyrie-vehicle` | M3-09 | Automatic | - |

**What:** What M3-09 found and did not finish.

**Watch out:** The flicker at the rev limiter must not come back while the numbers are moved.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-14.1 | 200 cars in at most 0.84 ms on 8 threads (1.19 ms at M3-09). The spike worked on its own arrays; the engine reads and writes the World. | High | - | To do |
| M3-14.2 | Braking from low speed: a car at 10 m/s stops at 6.2 m/s2 on average, against 8.1 from 30. Wheels switch between stopped and spinning while the engine drives them through the clutch, as in Jolt's model. | Medium | - | To do |
| M3-14.3 | Bring the fixed model back towards the spike's numbers without the flicker coming back: first the cars' shift points (0 to 100 km/h is 10.3 s, was 8.55 s). | Medium | - | To do |

**Done when:**

- The 200-car benchmark meets 0.84 ms, or the reason it cannot is written down.
- Braking from 10 and from 30 m/s is within 10% of each other.
- The driving numbers that move are recorded, with the old ones.

### M3-15 Physics: the speed targets that are not met

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `valkyrie-physics` | M3-13 | Automatic | - |

**What:** What M3 measured and did not reach. Numbers are from `cargo xtask bench pile` and one-off timing, 31 December 2026, on a PC that was not idle.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-15.1 | Copy 10,000 moving bodies in under 0.3 ms. Now 1.06 ms: 0.43 reading from PhysX, 0.32 writing to the World, 0.12 noting what was written. All on one thread. | High | - | To do |
| M3-15.2 | 5,000 bodies within 7.8 ms on 8 threads. Ours is about 0.6 ms of the total. | High | M3-15.1 | To do |
| M3-15.3 | Cast a batch of rays on several threads: 10,000 take 35 ms on one. Each hit is asked twice, to settle exact ties; keep the rule. | Medium | - | To do |
| M3-15.4 | Crowds: 1,000 characters take 17.6 ms (100 take 0.8 ms). Move them side by side, or use something cheaper than controllers. | Medium | - | To do |
| M3-15.5 | A building nobody touches costs about nothing: now 0.51 ms a tick, and one fast body anywhere reads every shape. Look only near what moves. | Medium | - | To do |

**Done when:**

- Each number is met, or the reason it cannot be is written down.

### M3-16 Objects of several shapes, locked axes and springs

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-physics` | M3-03 | Automatic | Claude |

**What:** As a game maker, I can build a moving thing from several shapes, keep a body in a plane, and hang things on springs. Found while checking that many kinds of games can be built.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M3-16.1 | Child entities with a shape and no `RigidBody` are parts of the body above them. | Critical | - | Done |
| M3-16.2 | `LockedAxes`: stop a body moving along, or turning about, chosen world axes. | High | - | Done |
| M3-16.3 | `JointSpring`: stiffness and damping for a distance joint. | Medium | - | Done |

**Done when:**

- A table of a top and four legs falls and stands as one body that weighs their sum, the same on 1 and 8 threads and after a rebuild.
- A body locked to a plane stays in it after being pushed out of it.
- A weight on a spring comes to rest where Hooke's law says, within 2%.

## M4. Game code

**Goal:** Agents write a small game that runs without graphics.

### M4-01 Agree how game code talks to the engine

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `script`, `game` | M3-03 | You | Claude |

**What:** The boundary between Wasm and the engine is hard to change later, because every game depends on it.

**Watch out:** 10,000 entities took 0.023 ms in one call and 0.62 ms with a call per entity. No call may work on one entity at a time.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-01.1 | List every call a game can make: columns in and out, commands, events, physics questions, random numbers, log. | Critical | - | Done |
| M4-01.2 | Write the driving course game on paper against it, and the brake example from `PLAN.md` section 4.7. | High | M4-01.1 | Done |
| M4-01.3 | Version number for the boundary, checked at load. | High | M4-01.1 | Done |
| M4-01.4 | Review with you and accept. | Critical | M4-01.2 | Done |

**Done when:**

- You approved the interface.

### M4-02 Safe home for Wasm modules

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | M | `valkyrie-script` | M4-01 | Automatic | Claude |

**What:** Load and run game code that may crash, loop forever or ask for too much.

**Start from:** `spikes/07-scripts/host/src/main.rs`.

**Watch out:** Stopping a slow script by the clock differs from run to run. Wasmtime's fuel stops at the same point every time but costs speed. Measure both.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-02.1 | Wasmtime 52.0.1 with memory limit, time limit, fixed NaN results, relaxed SIMD off, and no file or network access. | Critical | - | Done |
| M4-02.2 | A crash or stop ends that system for this tick, throws away its half-done writes, and reports the function and line. | Critical | M4-02.1 | Done |
| M4-02.3 | Compare time limits with fuel. Aim to stop an endless loop within a few milliseconds of its limit. | High | M4-02.1 | Done |
| M4-02.4 | Write every stop into the journal. A replay follows the journal instead of the clock. | Critical | M4-02.2 | Done |
| M4-02.5 | Switch a script off after repeated failures, with a clear message. | High | M4-02.2 | Done |

**Note:** A module's `static` data is not refused (M4-05.2): it cannot be told apart from what Rust itself keeps. Every call starts from a fresh instance, so such state is silently lost.

**Result:** Fuel, not a clock: it stops at the same instruction on every machine, so a replay needs no list of stops in the journal (M4-02.4). Numbers in `spikes.md`, "Game code in the engine".

**Done when:**

- All hostile scripts from spike 7 are stopped and the engine keeps running.
- Replaying a run in which a script was stopped gives the same hashes.

### M4-03 Library that games import

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | Done | L | `valkyrie-game` | M4-01 | Automatic | Claude |

**What:** Rust game code that looks like ordinary systems and works on whole columns underneath.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-03.1 | `#[system]` (needs a small helper crate): writes the list of columns read and written into the module. | Critical | - | Done |
| M4-03.2 | Queries over the copied columns, with the same words as engine queries. | Critical | M4-03.1 | Done |
| M4-03.3 | Spawn, despawn, events and physics questions as batched requests. Answers arrive the next tick or at a named point. | High | M4-03.1 | Done |
| M4-03.4 | Random numbers from the engine's stream, never from chance. No wall clock. | High | M4-03.1 | Done |
| M4-03.5 | Component types defined by a game appear in the registry with schema and docs. | High | M4-03.1 | Done |
| M4-03.6 | Game maths as plain functions with ordinary `cargo test`. | Medium | M4-03.1 | Done |

**Result:** The brake example is `crates/valk/tests/games/brake.rs`; a test drives a car with it. `valkyrie-game` and `core` also build for Linux.

**Done when:**

- The brake example compiles and runs.
- The crate builds with nothing that needs Windows.

### M4-04 Game systems in the schedule

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `valkyrie-script` | M4-02, M4-03 | Automatic | Claude |

**What:** The scheduler treats a Wasm system like any other: it knows what it reads and writes.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-04.1 | Read the module's system list, check it against the registry, and add it to the schedule with the same order rules. | Critical | - | Done |
| M4-04.2 | Copy columns in, call once, copy back only written columns and only changed pages. | Critical | M4-04.1 | Done |
| M4-04.3 | Run independent game systems side by side, each with its own instance. | High | M4-04.2 | Done |
| M4-04.4 | Time and memory per script in the timings tools. | High | M4-04.2 | Done |
| M4-04.5 | Rules that must never break (M2-06) can also be functions in game code. | Medium | M4-04.1 | Done |
| M4-04.6 | Keep a module's instance between calls and reset it. Needs a fixed heap in the game SDK (memory never shrinks), a reset of memory and globals, and a test that kept and new give the same hashes. | Medium | M4-04.2 | To do |

**Result:** The speed line is **not met**: one simple system over 10,000 entities takes 0.43 ms typical and 0.61 ms for the slowest 1% on 8 threads (`spikes.md`). Writing the results back was made faster; what is left is the game code itself, a new instance for every call and copying the data across.

**Done when:**

- 10,000 entities take under 0.1 ms in one simple system.
- 1 and 8 threads give the same hash with scripts running.

### M4-05 Change code while the game runs

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In review | M | `valkyrie-script`, `valk` | M4-04 | Automatic | Claude |

**What:** As an agent, I change a file and see the effect within 2 seconds, with the game where I left it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-05.1 | `valk dev`: watch files, build for Wasm, load the new module between two ticks. | Critical | - | Done |
| M4-05.2 | State lives in components, so it survives. Refuse a module that keeps its own state between ticks where that can be detected. | High | M4-05.1 | Done |
| M4-05.3 | Changed component layout: upgrade by field name, and report what was dropped or filled in. | High | M4-05.1 | Done |
| M4-05.4 | On a build or load error keep the old module, and return the compiler message with file and line. | High | M4-05.1 | Done |
| M4-05.5 | Write the module's hash into the journal at each reload. | High | M4-05.1 | Done |

**Result:** A one-line change was running again in 0.59 to 0.65 s over five runs (debug `valk`, the one-system game of `valk new`, not an idle PC, no slowest 1%: rough, not a claim). `reload` takes code, `input.json` and `tuning.json`, not `main.valk`.

**Done when:**

- A small change runs within 2 s and keeps the game's state.

### M4-06 Values you can tune

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | S | `valkyrie-engine` | M4-03 | Automatic | Claude |

**What:** As a designer or an agent, I can change jump height or grip without touching code.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-06.1 | Values in data files with unit, range and docs. A value outside its range is refused. | High | - | Done |
| M4-06.2 | Change them in a running game through commands, so replay includes the change. | High | M4-06.1 | Done |
| M4-06.3 | Write the current values back to the file. | Medium | M4-06.2 | Done |

**Done when:**

- Changing a value takes effect at the next tick and is in the journal.

### M4-07 Player input

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | Done | M | `valkyrie-engine` | M4-01 | Automatic | Claude |

**What:** As a player, I can use keyboard, mouse or controller. As a test, I can press the same buttons.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-07.1 | Named actions such as "accelerate", bound to keys and sticks in a data file that players can change. | High | - | Done |
| M4-07.2 | Input is sampled once per tick and goes into the journal. | High | M4-07.1 | Done |
| M4-07.3 | Send actions from tools and tests exactly as if a person had pressed them. | High | M4-07.1 | Done |
| M4-07.4 | Read keyboard, mouse and controllers from Windows, in `window` mode only. Handle a controller being unplugged. | Medium | M4-07.1 | Done |

**Result:** M4-07.4 came with the window of M5-08. Tested without devices: what keys and a controller hold becomes actions; keys posted to a hidden window reach the game as presses, and the window's own keys (F1, F11, Alt+Enter) do not; presses in a session are recorded and replay with the same hash. **Not tested:** a real keyboard or controller, and unplugging one.

**Done when:**

- A recorded play session replays with the same hash and no devices connected.

### M4-08 A first small game, made by an agent

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `games/empty`, `valk` | M4-05, M4-06, M4-07, M3-10 | You | Claude |

**What:** Prove the whole loop without graphics: create, code, run, check, finish.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-08.1 | `valk new`: a tiny game with one scene, one system, one test and notes for agents. `games/empty` is its output. | High | - | Done |
| M4-08.2 | Task: build a driving course with ramps and cones, a timer and a finish line. Hidden checks decide whether it can be finished and is not trivial. | High | M4-08.1 | Done |
| M4-08.3 | Run a fresh agent on it, after your yes. Record tries, time and tokens. | High | M4-08.2 | Done |
| M4-08.4 | Fix what confused it. | High | M4-08.3 | Done |

**Result:** Task `tests/tasks/12-course.md` with its hidden check in `xtask`; `cargo xtask tasks --self-test` passes. 
**Agent run (2026-12-31):** `claude-sonnet-5-6`, one try, $4 cap: 208 s, 78 turns, 77 calls of which 9
failed, 2.32 million tokens (mostly cached), $0.89. The hidden check passed. The runner reported a
failure because the agent had changed its own game's files; the runner now allows that. Most failed
calls were the test sandbox refusing chained shell commands; the task's introduction now says so.
**Open:** the agent wrote a scene file and found no way to load it into its running session: there is
`scene_save` and no `scene_load`. It joined files by hand. Adding the tool needs your yes.

**Done when:**

- A fresh agent builds a course and proves it can be finished, without graphics.

### M4-09 Game code can ask physics more

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | S | `physics`, `script`, `game` | M4-03 | Automatic | - |

**What:** As a game maker, I can find what a swing, a blast or a reach would touch. Today game code can only cast rays.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-09.1 | Sweeps of a ball or box, as a component like `RayProbe`. | High | - | To do |
| M4-09.2 | Everything inside a ball or box, as a component with a fixed number of answers, nearest first. | High | M4-09.1 | To do |

**Done when:**

- A game finds what is within 3 m of it, and what a swung box would hit, with the same hash on 1 and 8 threads.

### M4-10 Spawn a prefab while running

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | M | `scene`, `script`, `control` | M4-03 | Automatic | - |

**What:** As a game maker, I write a bullet, an enemy or a pickup once as a prefab and make copies while the game runs.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-10.1 | A command that spawns a prefab by name, with values changed, from agents and from game code. | Critical | - | To do |
| M4-10.2 | Copies are saved, replayed and undone like anything else. | Critical | M4-10.1 | To do |

**Done when:**

- A game spawns 100 copies a second of a prefab with children, and the journal replays to the same hash.

### M4-11 Mouse and pointer

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | S | `engine`, `script`, `game` | M4-07 | Automatic | - |

**What:** As a player, I look and aim with the mouse and click on things. Needed by shooters, strategy and action games.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-11.1 | Mouse movement, buttons and wheel as bindings, with sensitivity; recorded and replayed. | Critical | - | To do |
| M4-11.2 | Where the pointer is, and the ray from the camera through it, for game code. | High | M4-11.1 | To do |
| M4-11.3 | Hide and hold the pointer in a window, and give it back on Escape or losing focus. | High | M4-11.2 | To do |

**Done when:**

- Turning with the mouse and clicking a thing work in a window, and a test does both without one.

### M4-12 Events between a game's own systems

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | S | `script`, `game` | M4-03 | Automatic | - |

**What:** As a game maker, one system says "this was hit for 20" and another answers, without a component made for the purpose.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-12.1 | Declare, send and read events of the game's own, in a fixed order. | High | - | To do |

**Done when:**

- Two systems pass events with the same hash on 1 and 8 threads.

### M4-13 Pause and slow motion

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | S | `core`, `engine`, `control` | M4-03 | Automatic | - |

**What:** As a player, I can pause, and a game can slow time down. The step stays the same length; fewer of them run.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-13.1 | Time scale 0 to 1 as World state that game code and agents set. | High | - | To do |
| M4-13.2 | Say which systems run while paused, such as menus and the camera. | High | M4-13.1 | To do |

**Done when:**

- A paused game keeps its menu and camera working and nothing else changes; the journal replays.

### M4-14 Names, and hiding without deleting

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `ecs`, `scene`, `control` | M4-01 | Automatic | - |

**What:** As an agent or game maker, I find a thing by its name and switch it off for a while.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-14.1 | A name component, shown and searched in every tool. | Medium | - | To do |
| M4-14.2 | Switched off: no system, drawing or physics sees it until it is switched on. | Medium | M4-14.1 | To do |

**Done when:**

- A thing is found by name, switched off and on again, with the same hash on replay.

### M4-15 Change the level while running

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `engine`, `scene`, `script` | M4-03 | Automatic | - |

**What:** As a player, I go from a menu to a match, to the next round and back, and keep what I carry.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-15.1 | Load a scene by name from game code and tools, keeping entities marked to stay. | High | - | To do |
| M4-15.2 | Replay and checkpoints across the change. | High | M4-15.1 | To do |

**Done when:**

- A game changes level twice, keeps the player's numbers, and the journal replays.

### M4-16 Data tables and text for game code

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `script`, `game` | M4-06 | Automatic | - |

**What:** As a game maker, I keep items, weapons, quests and lines of speech in files that game code reads.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M4-16.1 | A table file with typed rows, checked at load and on `reload`. | Medium | - | To do |
| M4-16.2 | Game code reads rows by name, and shows text by name. | Medium | M4-16.1 | To do |

**Done when:**

- A weapon's numbers change on `reload` without a build.

## M5. First picture

**Goal:** The city's shapes on screen and in screenshots, from Rust.

### M5-01 Agree the graphics interfaces

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `gpu`, `render` | M1-02 | You | Claude |

**What:** The graphics layer and the render graph. Every later pass is written against them.

**Watch out:** This milestone can start as soon as `valkyrie-core` is settled, next to milestones 2 to 4.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-01.1 | Types for buffer, texture, pipeline, pass, graph and frame. No DirectX type outside `valkyrie-gpu`. | Critical | - | Done |
| M5-01.2 | Write three passes on paper against it: a compute pass, a mesh shader pass, a ray tracing pass. | High | M5-01.1 | Done |
| M5-01.3 | Read O3DE's `FrameGraphCompiler.h` on lifetimes and memory reuse. Its licence allows using it. | High | M5-01.1 | Done |
| M5-01.4 | Review with you and accept. | Critical | M5-01.2, M5-01.3 | To do |

**Done when:**

- You approved the interface.

**Result:** The interface is `valkyrie-gpu` and `valkyrie-render`; the three passes are tests in `crates/valkyrie-gpu/tests/gpu.rs`. From O3DE: lifetimes come from the passes that use a resource and memory is shared between those that never overlap; we have one queue, so its cross-queue rule is not needed yet. Waits for the person's yes.

### M5-02 Graphics device

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `valkyrie-gpu` | M5-01 | Automatic | Claude |

**What:** Open DirectX 12, check what the card can do, and submit work.

**Start from:** `spikes/04-geometry-rt/dx-rust/src/main.rs`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-02.1 | Pick the card and check mesh shaders, ray tracing 1.1, Shader Model 6.6 and memory. Name what is missing on an unsupported card. | Critical | - | Done |
| M5-02.2 | Queues, command lists, fences, two frames in flight. | Critical | M5-02.1 | Done |
| M5-02.3 | Debug layer on in development and tests. Any message fails the test. | High | M5-02.2 | Done |
| M5-02.4 | A lost device becomes an error with the last passes that ran. | High | M5-02.2 | Done |
| M5-02.5 | Names for passes and resources, visible in PIX. | Medium | M5-02.2 | Done |

**Done when:**

- An empty frame runs 10,000 times with no debug message.

**Result:** 10,000 empty frames with the debug layer on: no message. The queue is one direct queue; compute and copy queues come when lighting moves beside other work (M6). Every device of one program is the same one, so a lost card is lost to all of them.

### M5-03 Graphics memory and handles

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `valkyrie-gpu` | M5-02 | Automatic | Claude |

**What:** Create and free resources safely while the card is still using others.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-03.1 | Handles with generations. An old handle gives an error, never someone else's memory. | Critical | - | Done |
| M5-03.2 | Free memory only once the card has finished the frame that used it. | Critical | M5-03.1 | Done |
| M5-03.3 | Reach resources by index through one large heap. | High | M5-03.1 | Done |
| M5-03.4 | Upload ring and readback without waiting for the card. | High | M5-03.1 | Done |
| M5-03.5 | Memory counted by category, compared with what Windows says is available. | High | M5-03.1 | Done |

**Done when:**

- 1,000 creations and deletions leak nothing.

**Result:** 1,000 buffers and textures made and destroyed while frames use them: nothing left counted, and Windows counts under 64 MiB more. One card only.

### M5-04 Shader build

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | In review | M | `shaders/`, `xtask` | M5-02 | Automatic | Claude |

**What:** HLSL files, one per pass, compiled before the game runs.

**Watch out:** Few fixed shaders with materials as data. Nothing may compile during play.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-04.1 | Compile with DXC to Shader Model 6.6, cached by a hash of source, includes and flags. | High | - | Done |
| M5-04.2 | Shared structures written once in Rust and generated for HLSL. A test compares sizes and offsets. | High | M5-04.1 | Done |
| M5-04.3 | Errors with file and line as data. | High | M5-04.1 | Done |
| M5-04.4 | Reload a changed shader in a running development build. Keep the old one if the new one fails. | Medium | M5-04.1 | Done |

**Done when:**

- One changed shader is rebuilt alone and is live within 2 s.

**Result:** Shaders are compiled when their pipeline is made, at start, and kept under a hash of source, includes, flags and compiler; nothing compiles during play. A changed one was rebuilt alone and live in under 2 s in a test. No step that compiles ahead of shipping yet (milestone 12).

### M5-05 Render graph

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | L | `valkyrie-render` | M5-03 | Automatic | Claude |

**What:** Each pass says what it reads and writes. The graph orders passes, places barriers and reuses memory.

**Start from:** `FrameGraphCompiler.h` in O3DE; the pass list of spike 9 in `PLAN.md` section 4.8.

**Watch out:** Sharing memory between resources used on different queues is a known trap; O3DE's notes explain it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-05.1 | Pass declarations and ordering. Reading something nobody wrote is an error. | Critical | - | Done |
| M5-05.2 | Barriers worked out from the declarations. No pass may place its own. | Critical | M5-05.1 | Done |
| M5-05.3 | Reuse memory between resources whose lifetimes do not overlap. Allow switching it off to find faults. | High | M5-05.1 | Done |
| M5-05.4 | Resources that last from one frame to the next, with a reset when the camera jumps. | High | M5-05.1 | Done |
| M5-05.5 | Time and memory per pass, as data. | High | M5-05.1 | Done |
| M5-05.6 | Print the graph as text and as a picture. | Medium | M5-05.1 | Done |

**Done when:**

- The debug layer reports nothing with reuse on and off, and both give the same picture.

**Result:** Passes run in the order they are declared; reading what no earlier pass wrote is an error. With sharing on and off the results are the same and the debug layer is silent.

### M5-06 Processor and graphics card side by side

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `valkyrie-render`, `engine` | M5-05, M2-02 | Automatic | Claude |

**What:** 60 fps depends on this, and we have not tested it.

**Watch out:** Spike 9 waits for the card every frame: 18.3 ms at sunset, although neither side alone takes that long.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-06.1 | Copy what drawing needs from the published state into a separate frame structure. | Critical | - | Done |
| M5-06.2 | Draw a blend of the last two published states while the next tick runs. | Critical | M5-06.1 | Done |
| M5-06.3 | Measure time from frame to frame, and the delay from input to picture. | Critical | M5-06.2 | Done |
| M5-06.4 | Even pacing, and correct behaviour when either side is late. | High | M5-06.3 | Done |
| M5-06.5 | Shorter delay from key to picture (now 40 to 114 ms): try one frame queued, not two, and blending less far behind; read input as late as possible. Measure each. | High | M5-06.3 | In progress |

**Done when:**

- Time from frame to frame is close to the slower of the two sides, not their sum.

**Delay in `valk play` (2026-12-31):** `valk play` ticks and draws on one thread, not the threaded path
measured below. It held the picture back as if it had to wait for ticks that were already done. How far
the shown time was behind the time the loop read the clock: 22.5 to 34.3 ms, 64.7 ms for the slowest
1% (five runs of the demo, hidden window, 900 ticks each). It now draws one tick behind, 16.7 ms by
construction, so the difference is what was saved. Neither figure holds the time of the tick and the
drawing themselves. Not measured: from key to light on the screen, which needs a camera or PresentMon;
one frame queued on the card instead of two. The threaded path is as before. No test guards the
window loop's own two lines.

**Result:** Frame to frame is the card's work plus about 0.2 ms, whatever a tick costs: 14.5 ms with a 12 ms tick and 14.5 ms of card work, 16.5 ms with a 4 ms tick. Five runs, figures in `spikes.md`. Press to finished picture is 40 to 114 ms, much more than the plan assumed; bringing it down is not done. Without a window.

### M5-07 The city with mesh shaders and a visibility buffer

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In review | L | `valkyrie-render` | M5-04, M5-05 | Automatic | Claude |

**What:** As a player, I see the shapes of the city, correctly hidden behind each other.

**Start from:** `spikes/08-primary-visibility/shaders.hlsl` and `main.cpp`; `amplify` and `mesh` in `spikes/09-combined/combined.hlsl`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-07.1 | Throwaway reader for the spike's packed city (`city.bin`, made by `build_city.py`). The asset tools replace it in milestone 7. | Critical | - | Done |
| M5-07.2 | Clusters of triangles, drawn with mesh shaders into the visibility buffer: instance and triangle per pixel. | Critical | M5-07.1 | Done |
| M5-07.3 | Leave out clusters outside the view, facing away or hidden, using a depth pyramid. Draw again what was wrongly left out. | High | M5-07.2 | Done |
| M5-07.4 | Motion vectors from the start. Upscaling and motion blur need them. | High | M5-07.2 | Done |
| M5-07.5 | Detail levels chosen by size on screen. | High | M5-07.2 | Done |

**Done when:**

- The views of spike 8 take at most 0.7 ms at 1440p.
- With hiding on and off, the pictures are the same except for the pixels where surfaces coincide.

**Result:** Measured on the RTX 2070 SUPER at 2560x1440 on spike 8's own data (`pack.bin`), median of 300 frames, five runs, typical and range. Drawing, both passes: street 350 m 0.18 ms, street 700 m 0.25 (0.24-0.25), aerial 350 m 0.38 (0.38-0.39), aerial 700 m 0.66 (0.65-0.66). Two more costs are not in those figures: the depth pyramid, built twice a frame, 0.23-0.26 ms (spike 8 built it once, 0.09-0.11), and the motion vectors, 0.27-0.35 ms. So aerial 700 m is 0.92 ms with the pyramid; the target was compared with spike 8's drawing column, which also left it out. The slowest 1% was not measured, and other programs held 5.6 GB of the card's memory during the runs.

With leaving-out on and off, a still camera gives the same triangle at every pixel. In the first frame after the eye jumps, the street views differ at 2,609 pixels, all at the same distance: surfaces that lie in one place. The debug layer reports nothing.

The spike city is wound both ways, so it is drawn two-sided, as spike 8 did; leaving out clusters that face away is tested on small meshes only. The reader is in `crates/valkyrie-render/examples/city.rs`.

### M5-08 Window and windowless pictures

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `valkyrie-engine` | M5-06 | Automatic | Claude |

**What:** As a player, I get a window. As an agent, I get pictures without one.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-08.1 | `offscreen` mode: render to a texture of any size, at a chosen tick. | High | - | Done |
| M5-08.2 | `window` mode: resize, full screen, minimise, several monitors, high-DPI. | High | - | Done |
| M5-08.3 | Free camera for looking around. | Medium | M5-08.2 | Done |
| M5-08.4 | Allow drawing without waiting for the monitor, for measuring. | Medium | M5-08.2 | Done |

**Done when:**

- The same tick gives the same picture in both modes, within the tolerance of M5-10.

**Result:** A test draws one tick in a window and without one, at two sizes, and the pixels are equal. `valk play` opens a game in a window; F1 flies a free camera, F11 or Alt+Enter covers the screen, `--no-vsync` draws without waiting. Tested with a window that is never shown, with messages posted to it: keys, mouse drag, losing the focus, close, resize, full screen and back, and 30 ticks on time. **Not tested:** a window a person sees, several monitors, another DPI scaling, minimise, a real keyboard or controller, Alt+F4. While the window is dragged by its frame, the game waits.

### M5-09 Screenshots an agent can act on

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In review | M | `valkyrie-render`, `control` | M5-08, M5-07 | Automatic | Claude |

**What:** As an agent, I take a picture and know which object I am looking at.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-09.1 | Tool `render.capture`: camera, size, tick, and which picture: lit, depth, normal, object, wireframe, collision. | Critical | - | Done |
| M5-09.2 | Labels: name, `StableId`, pixel position, world position, distance. A limit on their number, nearest first. | High | M5-09.1 | Done |
| M5-09.3 | From a pixel to the entity and the point in the world. | High | M5-09.1 | Done |
| M5-09.4 | Contact sheet: several views or ticks in one image. | Medium | M5-09.1 | Done |

**Done when:**

- An agent finds and moves an object using only a labelled screenshot.

**Result so far:** The tools are `render_capture` (tool names cannot hold a dot) and `render_pick`, over MCP and `valk`. A test checks that every label names what is really at its pixel. The collision picture shows the collision shapes instead of the models. Labels carry the entity's `Name.name` where it has one. A picture can be of any tick that has run, and a contact sheet takes several views or ticks.
**Agent run (2026-12-31):** task `13-find`, `claude-sonnet-5-6`, one try: found the blue ball and the
yellow box in pictures, checked each with `render_pick` and moved the ball; it did not read the scene
or query for them. 19 s, 18 turns, 17 calls of which 1 failed (sandbox), 133,000 tokens, $0.09.
Before the run the number tags covered small things; they now sit just above them.

### M5-10 Picture comparison

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | In review | M | `valkyrie-render`, `xtask` | M5-09 | Automatic | Claude |

**What:** Notice when a change alters the picture, and show where.

**Start from:** `ScriptAutomation` in O3DE: load, wait, capture, compare. `spikes/09-combined/compare.py`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-10.1 | Compare two pictures with a tolerance. Return a score, the worst area and a difference picture. | High | - | Done |
| M5-10.2 | Reference pictures in `tests/images/`. Accepting a new one is a visible change. | High | M5-10.1 | Done |
| M5-10.3 | Add it to `cargo xtask check` on a PC with a graphics card. | High | M5-10.1 | Done |
| M5-10.4 | Try Microsoft's software renderer for PCs without one. | Medium | M5-10.1 | Done |

**Done when:**

- A moved wall fails the check. Noise between two equal runs does not.

**Result:** `valkyrie_render::compare` gives the share of differing pixels, the worst square of 32 pixels and a difference picture. Three pictures of `tests/images/room.valk` are references; `cargo xtask check` compares them as one of its tests, and `cargo xtask pictures --accept` writes them anew. A wall moved by a quarter of a metre fails; two equal runs differ in no pixel. Microsoft's software renderer draws all three within the tolerance (about 1 pixel in 100,000 differs, at edges; 16 to 45 ms a picture); the check does not use it. **For you:** the three pictures are new and wait for your yes.

### M5-11 Draw what the physics sees

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | In review | S | `valkyrie-render` | M5-07 | Automatic | Claude |

**What:** As an agent, I can see collision shapes, joints, rays, paths and centres of mass in the picture.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M5-11.1 | Lines, boxes, spheres and text, for one tick or longer, from engine and game code. | Medium | - | Done |
| M5-11.2 | Views for collision shapes, sleeping bodies, joints, areas and vehicle wheels. | Medium | M5-11.1 | Done |

**Done when:**

- A missing collision shape is visible in one screenshot.

**Result so far:** `Draw` in engine systems and in game code draws lines, boxes, balls and words for one tick or longer; none of it is in the World's hash. `render_capture` takes `show` with the views `collision`, `sleep`, `joints`, `areas` and `wheels`, and `look: "collision"` shows only what collides. A test draws two boxes that look alike, one without a shape, and finds an outline round one only. Lines are thin boxes, so what is in front hides them; words are drawn in front of everything. A picture draws at most 20,000 lines and 4,000 letters and says how many it left out. When the shapes of a view need more than that, the largest show as the box around them, so that none goes missing. Rays and paths are drawn by whoever knows them, with `Draw`. Not done: switching views on in the window of `valk play`. A hull of more than 32 points shows as the box around it. A test scene with 127 by 127 points of ground and 300 balls still shows every shape.

## M6. Full picture

**Goal:** Match spike 9's look and speed in the engine, then make room.

### M6-01 Materials as data

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `valkyrie-render` | M5-07 | Automatic | Claude |

**What:** One set of fixed shaders. A material is a row of numbers and textures.

**Start from:** `resolve` and `useSurface` in `spikes/09-combined/combined.hlsl`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-01.1 | Material table: colour, roughness, metal, normal, glow, textures by index, with ranges and docs. | Critical | - | Done |
| M6-01.2 | Turn the visibility buffer into surfaces: position, normal, material, motion. | Critical | M6-01.1 | Done |
| M6-01.3 | Correct texture detail without screen derivatives. | High | M6-01.2 | Done |
| M6-01.4 | Variation per object, such as window light colour and brightness. | Medium | M6-01.1 | Done |

**Done when:**

- A new material needs no new shader.

**Result:** A material is a value: colour, roughness, metal, glow, three textures, tile size, variation and whether it is lit. In the World it is the `Material` component beside `Model` (roughness, metal, glow, vary); textures come from files in M7. Two compute passes replace the old lit look: `surfaces` writes what each pixel is made of, picking the mip from where the next pixels' rays meet the triangle, and `light` lights it with one sun until M6-03. Tests on the card cover a checker texture that blends far away, a normal map, glow, unlit, variation, and a material out of range; the debug layer says nothing. Textures are at most 2048 a side and are uploaded between frames.

### M6-02 Ray tracing scene

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In progress | M | `valkyrie-render` | M6-01 | Automatic | Claude |

**What:** Keep the structures that rays need up to date with a moving world.

**Start from:** `spikes/06-streaming/main.cpp`, `spikes/09-combined/main.cpp`; the `skin` pass.

**Watch out:** Give every structure its own buffer. Packing several into one large buffer built 20 to 60 times slower.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-02.1 | One structure per mesh, and one for the scene, rebuilt every frame. | Critical | - | Done |
| M6-02.2 | Moving and skinned things: bend the mesh, then update its structure. | High | M6-02.1 | To do |
| M6-02.3 | Limit the rebuilds per frame and keep the rest in a queue, nearest first. | High | M6-02.1 | Done |
| M6-02.4 | Leave small things far behind the camera out of the scene. | Medium | M6-02.1 | Done |
| M6-02.5 | Coarser meshes for rays than for the camera, where nobody can tell. | Medium | M6-02.1 | Done |

**Done when:**

- Updates stay under 3 ms with up to 0.5 million changed triangles per frame.

**Open:** skinned meshes (M6-02.2) wait for skinning; moving things are placed anew every frame. The 3 ms limit is not measured.

### M6-03 Direct light with soft shadows

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In progress | M | `valkyrie-render` | M6-02 | Automatic | Claude |

**What:** As a player, I see sun and street lamps with shadows that soften with distance.

**Start from:** `direct`, `shadowTemporal` and `shadowFilter` in `combined.hlsl`.

**Watch out:** Filter only the noisy part, the share of light that gets through. Keep the light itself sharp. A lamp post must not block its own lamp.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-03.1 | Sun and lamps found through a grid, so far lamps cost nothing. | Critical | - | Done |
| M6-03.2 | Shadow rays to a random point on the light, for soft edges. | High | M6-03.1 | Done |
| M6-03.3 | Smooth over time and space, with a reset where something was hidden before. | High | M6-03.2 | Done |
| M6-03.4 | Choose which lamps to follow by their share of the light. | High | M6-03.1 | Done |

**Done when:**

- The night view matches the reference picture within tolerance at spike 9's cost (2.26 and 2.35 ms at sunset).

**Open:** the night view has no accepted reference picture, and its cost is not compared with spike 9 (M6-10).

**Found by a moving test (2026-12-31):** the shadow of a thing that drives was nearly invisible, 226
on floor that reads 109 with the thing at rest and 237 in the sun: each frame counted for 1/24 and
nothing checked the history against what the rays saw. The history is now held within the spread of
the rays around the pixel, and the same floor reads 145. The rest is bounce light from before. Still
pictures lose a little for it: from 45.7 to 44.0 dB at 15 h against the path traced one, and from
38.0 to 37.0 dB at 22 h.

### M6-04 Bounce light and reflections

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In progress | L | `valkyrie-render` | M6-03 | Automatic | Claude |

**What:** As a player, I see rooms and alleys lit by light that bounced, and wet or glass surfaces that reflect.

**Start from:** `bounceHalf`, `temporalHalf`, `atrousHalf` and `composite` in `combined.hlsl`; the tuning notes of `spikes/05-lighting`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-04.1 | Bounce light at half size with rays. | High | - | Done |
| M6-04.2 | Remove noise over time, then over space, without smearing edges. | High | M6-04.1 | Done |
| M6-04.3 | Reflections by roughness: sharp for glass, wide for rough surfaces. | High | M6-04.1 | Done |
| M6-04.4 | A path traced reference picture to compare with, offline only. | Medium | M6-04.1 | Done |

**Done when:**

- The likeness to the path traced reference is no worse than in spike 5.

**Open:** at least 36.5 dB against the path traced picture by day and night, on a small scene of our own, not on spike 5's. Not checked by `engine-reviewer`. Bounce light
and rough mirrors trail behind a fast bright thing for about half a second.

### M6-05 Sky, sun, fog and sea

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In progress | M | `valkyrie-render` | M6-03 | Automatic | Claude |

**What:** As a player, I see a day pass over the city.

**Start from:** `skyUpdate` and the sea code in `combined.hlsl`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-05.1 | Sky with layered moving clouds, stars and moon, updated a part per frame. | High | - | Done |
| M6-05.2 | A sun that moves through the day, driven by the World's clock. | High | M6-05.1 | Done |
| M6-05.3 | Fog by distance and height that takes its colour from the sky. | Medium | M6-05.1 | Done |
| M6-05.4 | Sea surface with waves and foam at the shore, as in spike 9. | Medium | M6-05.1 | Done |

**Done when:**

- Day, sunset and night match their reference pictures. Moving the sun causes no visible jump.

**Open:** no reference pictures of day, sunset and night yet.

### M6-06 Exposure, bloom and motion blur

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In progress | S | `valkyrie-render` | M6-04, M6-05 | Automatic | Claude |

**What:** As a player, my eyes adjust when I leave a tunnel, and lights glow.

**Start from:** `meter`, `bloomDown` and `bloomUp` in `combined.hlsl`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-06.1 | Automatic exposure with limits, and a fixed value for picture tests. | High | - | Done |
| M6-06.2 | Bloom for very bright parts. | Medium | - | Done |
| M6-06.3 | Motion blur from the motion vectors, with a setting to switch it off. | Medium | - | Done |

**Done when:**

- Exposure settles within a second and does not flicker.

**Open:** not checked by `engine-reviewer`.

### M6-07 Upscaling that holds up in motion

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In progress | M | `valkyrie-render` | M6-04, M6-05 | You | Claude |

**What:** As a player on the minimum card, I get 1440p from a 1080p picture without shimmer.

**Start from:** `taa` in `combined.hlsl`; `spikes/09-combined/results-upscale.txt`.

**Watch out:** The spike was judged on still pictures only.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-07.1 | Temporal upscaling from 1080p to 1440p, and from 1440p or 1080p to 4K. | Critical | - | Done |
| M6-07.2 | Moving tests: slow pan along railings, fast turn, car passing, leaves, neon at night. Compare with native frame by frame. | Critical | M6-07.1 | In progress |
| M6-07.3 | Fix ghosting and shimmer by their cause, using motion vectors and what was hidden before. | High | M6-07.2 | In progress |
| M6-07.4 | You look at it moving. | High | M6-07.3 | To do |

**Done when:**

- You accept it as the default.

**Result so far (2026-12-31):** `set_render_scale` on `Offscreen` and `Screen`, and `--render-scale`
for `valk play`. Off unless asked for, so no accepted picture changes by it. Still pictures at 320 x 180
against native: 32.3 dB when only smoothed, 30.9 from three quarters, 28.8 from half. Moving, three
quarters against native frame by frame, worst frame: slow pan 29.8 dB, fast turn 27.7, a car 29.5,
neon at night 26.4. Leaves are not tried: they need M6-08. The pictures are softer than native.
**Cost (2026-12-31):** RTX 2070 SUPER, 577 boxes and 72 lamps, moving eye, drawn to a hidden window
without waiting for the screen, five runs, all passes, typical / slowest 1%, by day: 1440p in full
9.4 / 10.2 ms, from 1080p 6.4 / 7.0 ms; 4K in full 22.0 / 23.7 ms, from 1440p 11.5 / 12.6 ms, from
1080p 7.5 / 8.3 ms. The upscaling pass itself takes 0.4 ms at 1440p and 0.9 ms at 4K. By night each
is within 1 ms of these. A light scene, not Tel Aviv. Timing by reading frames back gives false spikes,
up to six times these, because the card lowers its clock while it waits.

### M6-08 Glass, leaves and fences

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In progress | M | `valkyrie-render` | M6-03 | Automatic | Claude |

**What:** As a player, I see through windows and between leaves.

**Watch out:** No spike drew cut-out textures at this speed, and transparency is untested.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-08.1 | Cut-out textures in the visibility buffer and in shadow rays. Every ray query then needs its loop and an alpha test. Measure the cost of a street with trees. | High | - | Done |
| M6-08.2 | Transparent surfaces with light and shadow, sorted correctly. | High | - | Done |
| M6-08.3 | Glass that reflects and tints. | Medium | M6-08.2 | Done |

**Cut-outs (2026-12-31):** `Material::cutout` in the renderer: texels of the colour map whose fourth
byte is below 128 are holes, for the eye, sun and lamp shadows, mirrors and bounced light. Both sides
are drawn. Smaller sizes of a texture keep the same share solid, and a hole's colour does not bleed
into them. A picture test checks a checker square, laid by the mesh and by size, its shadow from the
sun and from a lamp, and what is named through a hole. Not done: games cannot use it until they
can load textures (M7-04); mirrors and bounced light are not tested; the foam and roof rays still
treat a cut-out as solid; no leaf is lit from behind; the cost is not measured.

**Done when:**

- The street with trees and shop windows stays within the frame limit of M6-10.

**So far (2026-12-31):** what is see-through (`Material.opacity` below 1) is left out of the visibility
buffer, and a pass that sends one ray a pixel lays up to four such things over the finished light, so
nothing has to be sorted. Glass tints, is lit by the sun, the lamps of its place and the sky (a fifth
of the sky under a roof), and reflects its surroundings where it is smooth. Skid marks use it too, with
soft edges. Not done: it casts no shadow; it gets no bounced light; it is not seen in mirrors, wet roads
or bounced light, and what glows and is see-through lights nothing; a lit picture and `render_pick` name what is
behind it; its own movement is not in the motion picture, so glass on a moving car may trail when
upscaled; its cost is not measured.


### M6-09 Make room in the frame

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | L | `valkyrie-render` | M6-04, M6-07, M6-08 | Automatic | - |

**What:** Spike 9 uses 15.0 ms at 1440p, before particles, interface and real art.

**Start from:** `oss-insights.md` section 9, in our own words. Do not open Unreal's source while writing this.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-09.1 | A fixed number of light samples at half size, favouring lights seen in the last frame. | High | - | To do |
| M6-09.2 | Lighting at the same time as other graphics work, on the compute queue. Measure first. | High | - | To do |
| M6-09.3 | Share rays that would give the same answer. | Medium | M6-09.1 | To do |
| M6-09.4 | Keep a cache of light on surfaces for later bounces. Only if the first two are not enough. | Medium | M6-09.1 | To do |
| M6-09.5 | For each: time saved, difference in the picture, keep or drop. Write it down. | High | M6-09.1, M6-09.2 | To do |
| M6-09.6 | Measure the foam ray under every water pixel and the 5 by 5 shadow smoothing. Try no ray far off, where foam cannot be seen, and a 3 by 3 filter. | Medium | - | Done |

**Foam ray and shadow smoothing (M6-09.6, 2026-12-31):** RTX 2070 SUPER, 1440p, sea over the whole
view with blocks standing in it, five runs of 120 frames, typical / slowest 1%. The foam ray costs
0.008 ms of the 0.93 / 1.35 ms surface pass. A 3 by 3 filter with a wider step takes 0.34 / 0.62 ms
against 0.40 / 0.71 ms for 5 by 5, 0.07 ms of a 5.7 ms frame. Both are kept as they are: the saving
does not pay for more noise in shadows. The pictures of the two filters were not compared.

**Many lamps (for M6-09.1, 2026-12-31):** same card, 1440p, night, five runs of 120 frames: the direct
light pass takes 1.5 ms with 72 lamps, 5.1 to 5.6 ms with 400 and 6.5 to 6.8 ms with 1,600, typical;
the whole frame 7.4, 11.3 to 12.1 and 12.9 to 13.4 ms, so from a few hundred lamps the limit is
missed. One ray a pixel is already traced; the cost is adding up to 64 lamps a cell. Skipping the
lamps that do not reach a pixel did not help. To do: sample a few lamps a pixel, which needs a noise
filter for the light itself and a look at it in motion.

**The worst street we could build (2027-01-01):** cut-out leaves, 80 glass panes and 400 lamps in
200 m, at night. At the default setting the card takes 12.6 ms typical and 15.6 for the slowest 1%,
five runs (`cargo xtask bench frame`, view `heavy_night`): under the 13 ms limit, over the 11 ms
below. Every other view takes 9.6 ms or less. Lamp light (3.2 ms) is for M6-09.1. Glass (2.8 ms) was
looked at and lit by the right lamps now, at the same cost.

**Done when:**

- At the default setting the frame takes at most 11 ms with transparency and cut-outs in it.

### M6-10 The two gates for graphics time

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In progress | M | `xtask` | M6-06, M6-09, M0-05 | You | Claude |

**What:** Stop small changes from using up the frame.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-10.1 | Reference views: day, sunset, night, street with trees, and the worst view we can find. | Critical | - | Done |
| M6-10.2 | Over 13 ms at the default setting: needs your approval. Slowest 1% over 16.6 ms or memory over 6 GB: fails. | Critical | M6-10.1 | Done |
| M6-10.3 | Compare with spike 9 at native 1440p. | High | M6-10.1 | Done |
| M6-10.4 | Show in every result which pass grew. | High | M6-10.2 | In review |
| M6-10.5 | You look at all views moving. | High | M6-10.1 | To do |

**Done when:**

- At native 1440p, day, sunset and night are no slower than 13.8, 15.0 and 15.1 ms.
- You are happy with how it looks in motion.

**Result (2027-01-01):** `cargo xtask bench frame` draws spike 9's city from six views and holds the
default setting to the limits; all are met (`spikes.md`). It needs spike 9's `city.bin` and the
textures unpacked by `spike9_textures.py`. At native 1440p day, sunset and night took 11.5, 11.4 and
14.3 ms, but the engine draws less than the spike did, so the first "Done when" line is not shown like
for like. No result is accepted yet (`--accept`, after your yes); until then no pass can be named as
grown. There is no way yet to watch these views moving.

A first demo to look at is in `games/demo` (`view.cmd`): a car on a block course, with 1, 2 and 3 for the hour.

### M6-11 Experiment: why native 4K took 860 ms

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Low | To do | M | experiment | M6-07 | Automatic | - |

**What:** An open fault from spike 9. Shortage of memory does not explain it: the log shows 3.1 GB used of 7.2 GB.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-11.1 | Run the engine at native 4K and see whether it happens here too. | Low | - | To do |
| M6-11.2 | If so, find the pass with per-pass times and PIX. If not, close it. | Low | M6-11.1 | To do |

**Done when:**

- The cause is known, or the fault does not exist in the engine.

### M6-12 Decals

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | In review | S | `valkyrie-render` | M6-03 | Automatic | Claude |

**What:** As a player, I see bullet holes, tyre marks and paint on what is already there.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-12.1 | Flat pictures laid on surfaces in a box, with a limit and a lifetime. | Medium | - | Done |

**Result (2026-12-31):** `Mark::Decal` is a drawing, so games (also in Wasm) lay one with a lifetime,
it shares the 6,000 places of the skid marks, and it stays out of the World's hash. It has a round,
splat or square outline; the renderer's `Decal` can carry a texture. They lie on surfaces that face
them, lit and shadowed as those are. A cell of 2 m takes the last 16, and none are drawn past 64 m.
RTX 2070 SUPER, 1440p, 1,000 splats, five runs of 120 frames, typical time added to the surface
pass: spread over the ground 0.29 ms at 1.2 m and 0.18 ms at 0.3 m; crowded so that every near cell
is full 0.76 and 0.67 ms, which misses the limit. Not done: they are not seen in mirrors or wet
reflections, not on water or glass, stay put when the thing under them moves, and scene files cannot
place them; the processor's share was not measured.

**Done when:**

- 1,000 decals cost under 0.3 ms at 1440p.

### M6-13 Stylised looks

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | In review | M | `valkyrie-render` | M6-03 | Automatic | Claude |

**What:** As a game maker, my game need not look real: flat or banded light, outlines, a colour grade.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-13.1 | Toon light bands and outlines as settings of materials and the lens. | Medium | - | Done |
| M6-13.2 | A colour grading table on the finished picture. | Medium | M6-13.1 | To do |

**Result (2026-12-31):** `Grade::bands` cuts the light on surfaces into flat steps that many stops
apart and `Grade::outline` draws dark lines where one thing ends before another and at sharp turns,
so a place in the World can be drawn flat. They are settings of the grade, for the whole picture, and
not of materials. Picture tests check flat tones, dark edges against what is behind and between faces,
and that drawn lines and words stay as they are. No reference pictures exist yet. The slow reference
picture has neither steps nor lines, and the steps also flatten what a mirror shows. Not done: a colour grading table (13.2), which needs textures from files; lift, gamma,
gain, tint and saturation grade without one. Sky, mirrors and see-through things are not outlined,
and the lines' cost is not measured.

**Done when:**

- The same scene drawn real and drawn flat matches both reference pictures.

### M6-14 More than one view

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `valkyrie-render`, `valkyrie-engine` | M6-03 | Automatic | - |

**What:** As a player, I share a screen, watch a minimap, or see from above with no perspective.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-14.1 | Several viewpoints drawn into parts of the screen. | Medium | - | To do |
| M6-14.2 | An orthographic camera for strategy views and maps. | Medium | M6-14.1 | To do |

**Done when:**

- Two views and a minimap draw in one frame and match their reference picture.

### M6-15 Cone lamps: torches, headlights, spots

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In progress | M | `valkyrie-render`, `valkyrie-engine` | M6-03 | Automatic | Claude |

**What:** As a game maker, I light a scene with a beam that has a direction, a shape and a life of its own.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-15.1 | A direction, inner and outer angle for `Light`, with soft shadows. | Critical | - | Done |
| M6-15.2 | A picture that shapes the beam (the pattern of a torch lens, a window frame). | Medium | M6-15.1 | To do |
| M6-15.3 | Flicker, pulse and sweep as data, the same on every run. | High | M6-15.1 | Done |

**Done when:**

- A torch carried through a dark room lights only its cone and casts shadows, and matches its reference picture.
- Ten cone lamps cost no more than ten lamps do.

### M6-16 Light in the air

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In review | L | `valkyrie-render`, `valkyrie-engine` | M6-15 | Automatic | Claude |

**What:** As a player, I see beams, shafts of sun and banks of fog that lamps light and walls shadow.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-16.1 | Fog lit by the sun and lamps in a coarse grid before the view, with shadows. | Critical | - | Done |
| M6-16.2 | Fog volumes: a box or a ball with its own density and colour. | High | M6-16.1 | Done |
| M6-16.3 | Slow movement of the fog, from a seed and the tick. | Low | M6-16.1 | Done |

**Done when:**

- A torch in fog shows its beam, and a pillar in the beam leaves a dark shaft behind it.
- It costs at most 1.5 ms at the default setting, measured.

**Result (2026-12-31):** a grid of 160 x 90 x 48 cells to 128 m, one shadow ray to the sun and one to a
lamp for each cell, blended over frames. It runs only where the fog is over 0.001 per metre or a volume
is in reach. Measured at 2560 x 1440 on the RTX 2070 SUPER, 72 lamps, five runs, typical / slowest 1%:
no volumes 0.36 / 0.39-0.85 ms; 16 churning volumes 0.83 / 1.05-1.53 ms; 32 churning volumes
1.24-1.32 / 1.74-2.04 ms, so at the cap the slowest frames pass the 1.5 ms limit. 64 cost 2.26 ms,
which is why at most 32 are drawn.
**Review (2026-12-31):** `engine-reviewer` found that a large bank holding the eye could be dropped
for small ones near by, that empty volumes took places, and that fog colour was mixed without
weighing by density. All three are fixed. Measured again after these, the air passes: 0.33 / 0.63 ms
with no volumes, 0.80 / 1.19 ms with 16, 1.30 / 1.80 ms with 32. Done when M6-15 is.

### M6-17 Glowing surfaces and panel lamps

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `valkyrie-render` | M6-04 | Automatic | Claude |

**What:** As a game maker, neon tubes, signs, screens and windows light what is around them.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-17.1 | Glowing surfaces light their surroundings through the bounce pass without sparkle. | High | - | Done |
| M6-17.2 | Tube and rectangle lamps with soft shadows. | Medium | M6-17.1 | To do |

**Done when:**

- A red sign tints the wet street and the wall beside it, close to the picture worked out the slow way.

**Result (2026-12-31):** the bounce pass now aims one ray a pixel at a glowing thing (at most 64 of
them), weighed against the ray by chance so that nothing is counted twice. From a small bright sign,
pixels that flicker between frames fell from 912 to 43 of 230,400, and the picture moved from 34.75
to 35.76 dB against the path-traced one. At 1440p on the RTX 2070 SUPER, five runs, typical /
slowest 1%, with 200 glowing strips: the bounced rays 0.85 / 1.36 ms against 0.38 / 0.72 with none,
the whole frame 9.66 / 10.62 against 9.00 / 10.31 ms. A thin glowing box already lights like a panel
or tube lamp, with soft shadows, at the bounce pass's half resolution; M6-17.2, a lamp of that shape
lit at full resolution, is not built.

### M6-18 Wet surfaces and puddles

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `valkyrie-render`, `valkyrie-engine` | M6-04 | Automatic | Claude |

**What:** As a player, a street after rain reflects its lamps.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-18.1 | A wetness value for materials and for a place: darker, smoother, with a clear film. | High | - | Done |
| M6-18.2 | Puddles from a mask, level and mirror-like, with rain rings from the tick. | Medium | M6-18.1 | Done |

**Done when:**

- The same street dry and wet matches two reference pictures, and lamps show in the puddles.

**Result (2026-12-31):** `wet` on a material; `wetness`, `puddles` and `rain` on `Daylight`. What has
a roof over it stays dry. Dry pictures are as before. At 1440p with 577 boxes on the RTX 2070 SUPER,
five runs, typical / slowest 1%: the surfaces pass 1.66 / 2.28 ms dry and 1.70 / 2.48 ms wet with
puddles, the whole frame 8.99 / 10.26 and 9.65 / 11.26 ms (another build was running for part of
it). The lamp in the puddle and the dry patch under a roof are checked by their pixels; the two
reference pictures wait for your yes. Done when M6-04 is.

### M6-19 Colour grade and lens

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `valkyrie-render`, `valkyrie-engine` | M6-06 | Automatic | Claude |

**What:** As a game maker, I give each place its own colour and camera feel. Everything is off unless asked for.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-19.1 | Lift, gamma, gain, saturation, contrast and tint, blended between places. | High | - | Done |
| M6-19.2 | Vignette, grain and colour fringing. | Medium | M6-19.1 | Done |
| M6-19.3 | Depth of field with a focus distance. | Medium | M6-19.1 | Done |

**Done when:**

- Two grades of one scene differ as set and match their reference pictures.
- With everything off, the picture is bit for bit the one without the pass.

**Result (2026-12-31):** A `Grade` component (everywhere, or within a reach of its place with a
fade, by where the game's eye is) and `focus` and `defocus` on `Lens`. With nothing set the picture
is the one without them. At 1440p on the RTX 2070 SUPER, five runs, typical / slowest 1%: the grade
adds 0.03 / 0.03 ms to the tone pass; depth of field is 1.96 / 2.57 ms, more than the frame has spare
(a half-size pass is not tried; M6-09). Two grades are checked by their effect on the pixels: their
reference pictures wait for your yes. Done when M6-06 is.

### M6-20 Skin, hair, eyes and cloth

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | L | `valkyrie-render` | M6-01 | You | - |

**What:** As a player, faces and clothes look like what they are.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-20.1 | Light under skin. | Medium | - | To do |
| M6-20.2 | Hair cards with a highlight along the strand. | Medium | M6-20.1 | To do |
| M6-20.3 | Eyes with depth and a sharp glint. | Low | M6-20.1 | To do |
| M6-20.4 | Cloth that shines at grazing angles. | Low | M6-20.1 | To do |

**Done when:**

- Test shapes for skin, hair, eyes and cloth match reference pictures in sun and by torch.
- An imported character is judged once M7-03 brings one in.

### M6-21 Effect materials

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `valkyrie-render` | M6-01 | Automatic | - |

**What:** As a game maker, things can dissolve, ripple the view behind them, pulse and carry an outline.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-21.1 | Dissolve by a noise with a glowing edge. | Medium | - | To do |
| M6-21.2 | Bending of what is behind: heat, shields, tears in space. | Medium | M6-21.1 | To do |
| M6-21.3 | Outline and highlight for chosen entities. | Medium | M6-21.1 | To do |

**Done when:**

- Each effect matches its reference picture and is driven by data from the World.

### M6-22 Camera rigs

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | In review | M | `valkyrie-engine`, `valkyrie-physics` | M5-10 | Automatic | Claude |

**What:** As a game maker, I choose how a game is framed without writing camera code.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-22.1 | Over the shoulder and first person, with collision. | Critical | - | Done |
| M6-22.2 | Chase, with a wider view as speed grows; side on for two fighters; from above. | High | M6-22.1 | Done |
| M6-22.3 | Fixed and moving shots, shake and a short kick, all from the tick. | High | M6-22.1 | Done |

**Done when:**

- Each rig is a component, and a replay gives the same camera at every tick.

**Result (2026-12-31):** `FollowCamera` follows, stands over a shoulder, chases behind its target,
frames two from the side, shakes and kicks; `CameraShot` is a fixed or moving shot; `Viewpoint` has a
priority to cut between eyes. They run in a new last stage, `Stage::Camera`, and `valk` games have them.
Fixed on the way: the follow camera looked away from its target through a `Viewpoint`, and its angle of
view never reached the picture. Two equal runs give the same state. Not tried in a window.
**Review (2026-12-31):** `engine-reviewer` found, and these are fixed: the side view jumped into two
fighters closer than 1 m; a target with a parent was followed at its local place; a camera that named
itself ran away; a number that is not one spoiled it in silence; a wide rig that moved fast narrowed
to 1 degree; a cut between eyes was drawn half way. A rig that cannot be worked out is now the error
`physics.bad_camera`. A test compares the state at every tick on 1 and 8 threads. Done when M5-10 is.

### M6-23 Look recipes

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In review | M | `valk`, docs | M6-15, M6-16, M6-18, M6-19, M6-22 | You | Claude |

**What:** As an agent, I give a new game a mood with one command, then change it. See `docs/looks.md`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M6-23.1 | A recipe is data: sun, sky, fog, lamp colours, grade, lens and camera rig. | High | - | Done |
| M6-23.2 | Nine recipes with our own names, each shown on the same test scene. | High | M6-23.1 | Done |

**Done when:**

- An agent applies a recipe by name and changes one value of it.
- Each recipe has an accepted picture.

**Result (2026-12-31):** `call look` in `valk`, with the nine recipes as data in `looks.json`. A test
applies each, changes one value, and checks that a look leaves nothing of the one before. You
accepted the nine pictures; they are `tests/images/look-*.png`, and a test draws each look again and
compares. It stays In review until the tasks it depends on are Done; it should not have been started before that.


## M7. Assets and streaming

**Goal:** Get art in quickly and cross the city without stalls.

### M7-01 Agree the asset format and interfaces

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | In review | M | `asset`, `cook` | M1-07, M5-03 | You | Claude |

**What:** The `.vasset` file, asset IDs, and how loading is asked for.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-01.1 | File layout: header, version, kind, dependencies, and data that can go to the card without changes. Offsets aligned to 4,096 bytes. | Critical | - | Done |
| M7-01.2 | IDs that survive renaming and moving a file. | High | - | Done |
| M7-01.3 | Asking for an asset, its state, and what is shown while it loads. | High | M7-01.1 | Done |
| M7-01.4 | Review with you and accept. | Critical | M7-01.1, M7-01.2, M7-01.3 | In review |

**Proposal (2027-01-01), in `crates/valkyrie-asset`.** Decide three things:

1. **IDs:** 64 bits, made once from the first name and bytes of the source and kept in a small file
   beside it, so a renamed or moved source keeps its ID. The other choice is an ID from the content,
   which changes with every edit.
2. **How a scene names an asset:** `cars/sedan#3f2a91c07be4d815`. The ID decides; the name is for the
   reader and is brought up to date on save. The other choice is the name alone, as `PLAN.md` shows
   it, which breaks when a file moves.
3. **The simulation waits for what it needs** (`require`) and never looks at loading state, so two
   runs cannot differ by how fast the disk was.

The file is read and written and tested; asking for assets is a trait with nothing behind it.
Compressed textures, clusters and collision shapes are not laid out inside their parts yet: M7-03
and M7-04 do that, and they need new dependencies, to be asked for then.

**Done when:**

- You approved the format.

### M7-02 Build only what changed

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | To do | M | `valkyrie-cook` | M7-01 | Automatic | - |

**What:** `valk cook` turns sources into `.vasset` files.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-02.1 | Key: a hash of the source, its settings, its dependencies and the importer's version. | Critical | - | To do |
| M7-02.2 | Run importers side by side. The output never depends on their order. | High | M7-02.1 | To do |
| M7-02.3 | Ask what an asset needs and what needs it. | High | M7-02.1 | To do |
| M7-02.4 | Cache outside the repository, with a size limit. | Medium | M7-02.1 | To do |
| M7-02.5 | Cook everything twice and compare every byte. | High | M7-02.1 | To do |

**Done when:**

- Cooking again without changes does nothing.
- The same input gives the same bytes twice.

### M7-03 Import models from glTF

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | L | `valkyrie-cook` | M7-02 | Automatic | - |

**What:** As an artist or agent, I drop in a glTF file and it is in the game.

**Start from:** Crates `gltf` and `meshopt`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-03.1 | Read meshes, materials, node tree, skeletons and clips. | Critical | - | To do |
| M7-03.2 | Clean the mesh, build clusters and detail levels. | Critical | M7-03.1 | To do |
| M7-03.3 | Collision shapes: boxes, capsules and convex pieces for moving things. A triangle mesh only for the fixed world. | High | M7-03.1 | To do |
| M7-03.4 | A prefab with the model's parts, so it can be placed at once. | High | M7-03.1 | To do |
| M7-03.5 | OpenUSD import. Not needed for this milestone. | Low | M7-03.1 | To do |

**Done when:**

- The 9 models of spike 9 import and look the same.

### M7-04 Import textures

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-cook` | M7-02 | Automatic | - |

**What:** Small textures that look right.

**Start from:** `compress` in `spikes/09-combined/fetch_assets.py`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-04.1 | Compressed formats by use: colour, normal, roughness and metal, glow. | High | - | To do |
| M7-04.2 | Smaller versions made in the right colour space, with cut-outs that keep their coverage. | High | M7-04.1 | To do |
| M7-04.3 | Load the small versions first, and the large ones near the camera. | Medium | M7-04.1 | To do |

**Done when:**

- The 27 materials of spike 9 import and match their pictures within tolerance.

### M7-05 Refuse bad art with a reason

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-cook` | M7-03, M7-04 | Automatic | - |

**What:** As an agent, I learn at import what is wrong with a file, not in the game.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-05.1 | Checks: real-world size, missing textures, broken triangles, limits on triangles and memory, missing collision, names. | High | - | To do |
| M7-05.2 | Errors as data with the suggested fix. Limits come from a file that each game can change. | High | M7-05.1 | To do |
| M7-05.3 | A picture of every imported asset on a grid, with its size. | High | M7-05.1 | To do |
| M7-05.4 | A folder of broken files as tests. | Medium | M7-05.1 | To do |

**Done when:**

- Every broken file is refused with a message that says how to fix it.

### M7-06 Load the world as you move

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | To do | L | `valkyrie-asset` | M7-01, M6-02 | Automatic | - |

**What:** Chunks of 128 m: a coarse version always there, detail near the camera.

**Start from:** `spikes/06-streaming/main.cpp`.

**Watch out:** Plain unbuffered reads were as fast as DirectStorage, so start with them.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-06.1 | Read with aligned, unbuffered, overlapping requests, most urgent first. | Critical | - | To do |
| M7-06.2 | Choose chunks by distance and direction of travel, with a gap between loading and dropping. | Critical | M7-06.1 | To do |
| M7-06.3 | One ray tracing build per frame. Swap a chunk's detail in place, never half ready. | High | M7-06.2 | To do |
| M7-06.4 | Entities and collision of a chunk arrive at a fixed tick that goes into the journal, so replay still matches. | High | M7-06.2 | To do |
| M7-06.5 | Drop requests that are no longer needed. | Medium | M7-06.2 | To do |

**Done when:**

- No holes: the coarse version is always there.
- Two replays of a flight give the same hashes on a fast and a slowed-down disk.

### M7-07 Stay under 6 GB

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | `valkyrie-asset` | M7-06 | Automatic | - |

**What:** Graphics memory with a limit per category and a plan for when it is full.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-07.1 | Limits per category: geometry, textures, ray structures, pictures, spare. | High | - | To do |
| M7-07.2 | When full, lower texture detail first, then far chunks. Never the coarse world. | High | M7-07.1 | To do |
| M7-07.3 | React when Windows gives us less memory, such as when a browser is open. | Medium | M7-07.1 | To do |

**Done when:**

- A flight with half the usual memory finishes without an error, at lower quality.

### M7-08 Experiment: find the stalls

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | experiment | M7-06 | Automatic | - |

**What:** The flights of spike 6 stalled 4 or 5 times, and nobody knows why.

**Watch out:** 19 of 21 gaps between stalls were 302 to 387 frames, about 5 to 6 seconds, with a different step slow each time. Spike 9 never had one. That points away from streaming.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-08.1 | Fly the same route in the engine and see whether it happens here. | High | - | To do |
| M7-08.2 | Record one stall with PIX and Windows tracing: what ran on the PC at that moment? | High | M7-08.1 | To do |
| M7-08.3 | Fix it, or write down what outside the engine causes it. | Medium | M7-08.2 | To do |

**Done when:**

- A flight at 100 m/s has no frame over 33 ms and stays under 6 GB.

### M7-09 See a changed model in two seconds

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valk`, `valkyrie-asset` | M7-03, M7-04, M7-06 | Automatic | - |

**What:** As an artist or agent, I save a file and it changes in the running game.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M7-09.1 | Watch sources, cook the one that changed, swap it between two ticks. | High | - | To do |
| M7-09.2 | Show a rough version first and refine it in the background. | High | M7-09.1 | To do |
| M7-09.3 | Keep the old version if the new one is refused. | High | M7-09.1 | To do |
| M7-09.4 | Measure from saving the file to the changed picture. | Medium | M7-09.1 | To do |

**Done when:**

- One changed mesh is visible within 2 s.

## M8. Playable slice

**Goal:** A person walks through Tel Aviv, takes a car, crashes it into a building, saves, quits and loads.

### M8-01 The city as a recipe

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | L | `games/telaviv`, `cook` | M7-05, M7-06, M1-08 | Automatic | - |

**What:** As an agent, I change a rule or the map data and get the same new city every time.

**Start from:** `spikes/09-combined/build_city.py`, `fetch_coast.py`, `fetch_assets.py`. The map data must credit OpenStreetMap.

**Watch out:** turn latitude and longitude into metres with the WGS84 ellipsoid's radii at the city's latitude. Spike 9 takes
111,320 m per degree of latitude; at Tel Aviv (32.08 deg N) a degree is about 110,890 m, so its city is stretched about 8 m
over 2 km from north to south (and squeezed about 2 m from east to west). Keep the origin's latitude and longitude with the city.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-01.1 | A recipe reads map data and rules, and writes chunks, prefabs and placements through `valk cook`. | Critical | - | To do |
| M8-01.2 | Buildings, roads, pavements, coast, marina and props as in spike 9. | High | M8-01.1 | To do |
| M8-01.3 | Collision for everything solid. Trees, lamp posts and some walls have none in spike 9. | High | M8-01.2 | To do |
| M8-01.4 | Hand-made changes on top of the recipe stay when it runs again. | High | M8-01.1 | To do |
| M8-01.5 | Rules that check it: no building in the road, no prop in the air. | Medium | M8-01.2 | To do |

**Done when:**

- Running the recipe twice gives the same bytes.
- Nothing solid can be walked through on a random walk of one hour.

### M8-02 Traffic

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `games/telaviv` | M8-01, M4-04, M3-10 | Automatic | - |

**What:** As a player, I see cars that keep to the road, stop for each other and react to a crash.

**Start from:** `spikes/09-combined/fleet.h`, including what to do with stuck cars.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-02.1 | Routes and lanes from the map data. | High | - | To do |
| M8-02.2 | Drivers as Wasm game code: follow, brake, turn, give way. | High | M8-02.1 | To do |
| M8-02.3 | Near cars use the vehicle module, far cars move along their route. Switching is not visible. | High | M8-02.1 | To do |
| M8-02.4 | Cars that are stuck or overturned recover or leave, without blinking. | High | M8-02.2 | To do |
| M8-02.5 | Racing lines as splines, for rival drivers and for a route drawn on the road. | Medium | M8-02.1 | To do |

**Done when:**

- 280 cars drive for an hour with none stuck, and physics stays under 4 ms per tick.

### M8-03 People in the streets

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `games/telaviv` | M8-01, M4-04 | Automatic | - |

**What:** As a player, I see people walking and cycling who avoid cars and each other.

**Watch out:** They keep spike 9's simple walk until milestone 9 brings real animation. 1,000 PhysX characters took 9 to 12 ms, so do not use one per person.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-03.1 | Walkers and cyclists on pavements from the map data, moved in batches. | High | - | To do |
| M8-03.2 | They step aside for cars and stop at the road. | High | M8-03.1 | To do |
| M8-03.3 | A person who is hit becomes a ragdoll. | Medium | M8-03.1 | To do |

**Done when:**

- 700 people and 180 cyclists cost under 1 ms per tick.

### M8-04 Walk, get in, drive, get out

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | M | `games/telaviv` | M8-02, M3-11, M4-07 | Automatic | - |

**What:** As a player, I can take any parked car.

**Watch out:** Getting in and out was never tested.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-04.1 | Find the nearest door, move the character in, and hand over the controls and the camera. | Critical | - | To do |
| M8-04.2 | Get out on a free side. Handle no free side, a moving car and an overturned one. | High | M8-04.1 | To do |
| M8-04.3 | Works for car, motorcycle and tank. | High | M8-04.1 | To do |
| M8-04.4 | A bot that gets in and out 1,000 times in random places. | Medium | M8-04.1 | To do |

**Done when:**

- The bot never ends inside a wall, under the ground or stuck.

### M8-05 A building with people in it that can break

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `games/telaviv` | M8-01, M3-12 | Automatic | - |

**What:** As a player, I can drive into a building with offices and homes and see what happens.

**Start from:** `spikes/13-building`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-05.1 | One four-storey building with floors, rooms, furniture and people, on its real lot. | High | - | To do |
| M8-05.2 | It breaks where it is hit, with dust left for milestone 9. | High | M8-05.1 | To do |
| M8-05.3 | A broken building stays broken after leaving and coming back. | Medium | M8-05.1 | To do |

**Done when:**

- A crash at any speed up to 40 m/s keeps the frame within its limit, or the slow part is known.

### M8-06 Save, quit and load

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | M | `valkyrie-save`, `engine` | M3-05, M7-06 | Automatic | - |

**What:** As a player, I carry on exactly where I stopped.

**Start from:** `crates/valkyrie-save` is built: MessagePack, LZ4, a check value and one backup.

**Watch out:** Above about 70,000 objects, writing out the World takes longer than a frame.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-06.1 | Save from a snapshot in the background, so the game never waits. | Critical | - | To do |
| M8-06.2 | Save by region, and only what differs from the cooked world. | High | M8-06.1 | To do |
| M8-06.3 | Load: restore the World, rebuild PhysX, go on. | Critical | M8-06.1 | To do |
| M8-06.4 | Upgrade saves from an older version of the game. | High | M8-06.1 | To do |
| M8-06.5 | A damaged save shows the backup and its age, and never becomes a new game. | High | M8-06.1 | To do |

**Done when:**

- Saving causes no frame over 16.6 ms.
- Two loads of the same save continue with the same hashes.

### M8-07 Settings and time of day

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `games/telaviv`, `engine` | M6-10 | Automatic | - |

**What:** As a player, I choose picture size, quality, controls and time of day.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-07.1 | Settings in a data file: resolution, upscaling, quality, monitor, controls, volume, reduced motion. | High | - | To do |
| M8-07.2 | Pick a good default from the graphics card and its memory. | Medium | M8-07.1 | To do |
| M8-07.3 | A plain overlay for frame time and messages, until milestone 9 brings the real interface. | Medium | M8-07.1 | To do |
| M8-07.4 | Play with a gamepad: sticks, triggers and vibration, bound in the same data file as the keys, and recorded like them. | High | M8-07.1 | To do |

**Done when:**

- Every setting can be changed without a restart, or says that it needs one.

### M8-08 60 fps, measured from frame to frame

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | To do | L | everything | M8-02, M8-03, M8-04, M8-05, M8-06, M8-13 | Automatic | - |

**What:** The whole game within its budget, not each part alone.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-08.1 | A ten-minute recorded session: walk, drive, crash, aerial view, night. | Critical | - | To do |
| M8-08.2 | Measure frame to frame, processor and graphics card apart, and list the ten slowest frames with their cause. | Critical | M8-08.1 | To do |
| M8-08.3 | Fix them in order of cost. | High | M8-08.2 | To do |
| M8-08.4 | Run it for two hours and watch memory. | High | M8-08.1 | To do |

**Done when:**

- 60 fps at 1440p output on the minimum PC, slowest 1% under 16.6 ms.
- Processor tick under 10 ms, physics under 4 ms, scripts under 2 ms.

### M8-09 Fresh agents change a real game

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | `tests/tasks` | M8-08 | You | - |

**What:** The larger version of M2-12, on the full city.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-09.1 | Tasks with hidden checks: widen a street and plant trees, add a drivable car, fix a broken script. | High | - | To do |
| M8-09.2 | Run fresh agents, after your yes, and record success, tries, time and tokens. | High | M8-09.1 | To do |
| M8-09.3 | Fix what stopped them. | High | M8-09.2 | To do |
| M8-09.4 | One command that sets fields on every entity a query finds, so an agent need not list hundreds. | Medium | - | To do |

**Done when:**

- All three tasks are done by fresh agents and pass their checks.

### M8-10 Freeze the interfaces as version 1

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | To do | M | every crate | M8-09, M8-07 | You | - |

**What:** A real game has now used every interface. After this, changing one is a decision, not an accident.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-10.1 | You play the slice and list what bothers you. | Critical | - | To do |
| M8-10.2 | Remove or hide what the game did not need. Settle names. | High | M8-10.1 | To do |
| M8-10.3 | Rules for changes: versions, warnings before removal, upgrade of scenes and saves. | High | M8-10.2 | To do |
| M8-10.4 | Turn on the public interface check for every crate as a hard gate. | Critical | M8-10.3 | To do |

**Done when:**

- You have played it and accepted version 1.

### M8-11 Rough edges the first demo showed

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valk`, `valkyrie-control`, `valkyrie-engine` | M6-01, M2-11 | Automatic | - |

**What:** As an agent making a game, I do not have to work around the engine for everyday things.
Found while building `games/demo` (2026-12-31).

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-11.1 | `call vehicle` gives the car, its wheels and its lamps plain shapes, so that it can be seen. | High | - | To do |
| M8-11.2 | A model has an offset from its entity, as a box shape has. | High | - | To do |
| M8-11.3 | A query and a rule can test one number of a position or another list. | Medium | - | To do |
| M8-11.4 | A game starts and plays while the engine's own code is being changed. | Low | - | To do |
| M8-11.5 | `valk play`, `dev` and `mcp` say in the console what they are doing while they build and load: which step, the compiler's progress and how long it took. No silent wait. | High | - | To do |

**Done when:**

- A fresh agent makes a driving scene without adding any shape to the car by hand.
- A query finds what is north of a line by its position alone.
- While a game's code builds, the console never stays unchanged for more than a few seconds.

### M8-12 Cars that feel real

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | In progress | L | `valkyrie-vehicle`, `valkyrie-engine` | M3-09 | Automatic | Claude |

**What:** As a driver, braking into a turn loosens the car, tyres leave marks, gears can be felt
and each car behaves like its kind. Asked for after driving the demo (2026-12-31).

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-12.1 | Tyres share one budget of grip between driving, braking and turning, and grip less per newton when more heavily loaded. | High | - | Done |
| M8-12.2 | Air drag, downforce and rolling resistance. | High | - | Done |
| M8-12.3 | An automatic gearbox that shifts by how hard the pedal is pressed, quickly, and blips on the way down. | High | - | Done |
| M8-12.4 | Cars made from published figures of real ones, one front, one rear and one all wheel driven, checked against their measured times. | High | M8-12.1, M8-12.2, M8-12.3 | Done |
| M8-12.5 | Skid marks and, later with particles, tyre smoke. Only for show, outside the World's hash. | High | M8-12.1 | Done |
| M8-12.6 | A car that looks like a car. | Medium | - | Done |
| M8-12.7 | Anti-lock brakes, traction and stability control, each switchable. | Medium | M8-12.1 | Done |
| M8-12.8 | Wet and loose ground take grip. | Medium | M8-12.1 | Done |
| M8-12.9 | The kind of ground decides a tyre's marks, dust and drag: tarmac, dirt, gravel, sand. Grip already follows `Surface.friction`. | Medium | M8-12.8 | To do |
| M8-12.10 | A helper that holds a drift, off by default, and a boost shown in a game (an `Impulse` does the push). | Low | M8-12.1 | To do |

**Done when:**

- A rear driven car braked into a turn swings its tail and can be caught.
- Every car's 0 to 100 km/h and 100 to 0 distance is within 10% of its source's.
- The spike's vehicles, which ask for none of this, give the numbers they gave before.

**Aim (2026-12-31):** between an arcade racer and a simulator, light enough for a city full of cars,
for games such as the Tel Aviv slice. Tyre temperature and wear, brake fade, steering wheels and force
feedback are a simulator's concerns and are not planned.

**Result:** 0 to 100 km/h: hatch 5.9 s (maker 5.4), coupe 6.6 s (about 6.3), electric 3.1 s (3.1). 100 to
0: 35.3, 37.5 and 35.6 m; a figure to hold it to was found for the hatch alone (34 m, an estimate).
Each road car braked into a turn swings its tail (13, 35 and 12 degrees) and the coupe is straight again
within 3 s. Traction and stability control cut a coupe's slide under full throttle and lock from 179
degrees to 17. Skid marks are drawings (`Mark::Patch`), so they are not hashed; tyre smoke waits for
particles (M9-06). Tyre grip, inertias and the electric car's reduction are estimates, tuned to the
times. `car`, the motorcycle and the tank give the figures they gave before. The cost
of 200 road cars against 200 plain ones is not measured. Wet roads (`RoadWetness`) lengthen the hatch's
stop from 100 km/h from 35.3 to 49.7 m; the 30% of grip lost is an estimate. Loose ground takes grip
by its own `Surface.friction`. How it feels by hand is the person's to say.

### M8-13 Everything spike 9 showed

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Critical | To do | L | `games/telaviv`, `render` | M8-01, M8-02, M8-03, M8-04, M8-05, M7-03, M7-04, M6-09 | You | - |

**What:** As the person, I see in the engine everything spike 9 drew and did, as good or better.
Nothing is left out (your decision, 2027-01-01).

**Start from:** `spikes/09-combined`: `build_city.py`, `main.cpp`, `combined.hlsl`, `view.cmd`.

**Already covered elsewhere:** buildings, roads, coast and marina (M8-01), 280 cars (M8-02), 700
people and 180 cyclists (M8-03), getting in, driving and getting out of the car, motorcycle and tank
(M8-04), the lived-in building and the truck (M8-05), textures and models (M7-03, M7-04), chunks
loading as you move (M7-06). Sea, sky, clouds, sun, moon, bloom, exposure and upscaling are built (M6).
Below is what no task covered.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M8-13.1 | Fronts of buildings: windows, balcony bands, brick, plaster and painted walls, glass towers, and windows lit at night, each its own colour and brightness. Materials have no glow picture yet. | Critical | - | To do |
| M8-13.2 | Road markings and cycle paths; the shore cut pixel by pixel between sea, sand and earth; foam along breakwaters. | High | - | To do |
| M8-13.3 | The water's edge: piers, sail and motor boats that rise and roll, beach umbrellas, palms along the promenade. | High | - | To do |
| M8-13.4 | Street things: lamp posts, benches, bins, plants, hydrants, barriers, barrels, crates, covered parked cars, tanks and panels on roofs, the fountain. Spike 9's downloaded models, through the importer. | High | - | To do |
| M8-13.5 | Every lamp at night inside the budget: 1,600 street lamps, a headlight on each car, 48 lamps in rooms. The 1,666 street lamps are already in the speed check (9.0 ms at the default setting); headlights and room lamps are not, and lamps crowded together cost far more (M6-09.1). | Critical | - | To do |
| M8-13.6 | People with bodies, 200 of them walking with bending limbs as spike 9's do (M6-02.2 and one walk; blending stays in M9-01). Cars, cycles, motorcycle and tank with their shapes and wheels. | High | - | To do |
| M8-13.7 | The piles of crates that balls hit, and the truck crash on a key, with a key that puts the building back. | High | - | To do |
| M8-13.8 | `games/telaviv/view.cmd` with spike 9's controls: free camera and tour, viewpoints (beach, marina, sea, sky), 1 2 3 for night, sunset and midday, pause, drive, change vehicle, stand it up, picture size and 4K. | High | - | To do |
| M8-13.9 | Still things stay on the card and only what moved is sent: recording a frame of the city under 3 ms. It took 9 to 12 ms for about 45,000 things (M6-10). | Critical | - | To do |
| M8-13.10 | Side by side with spike 9 from the same cameras, still and moving; `cargo xtask bench frame` draws the game's city in place of its stand-in. You look. | Critical | M8-13.1, M8-13.2, M8-13.3, M8-13.4, M8-13.5, M8-13.6, M8-13.7 | To do |

**So far:** 11.6 to 5.9 ms by dropping a needless copy and working the things out over the cores
(2027-01-01). Under 3 ms needs the still things kept on the card.

**Done when:**

- Beside spike 9, from the same cameras, you find nothing missing and nothing worse.
- At native 1440p with everything in, day, sunset and night are no slower than 13.8, 15.0 and 15.1 ms.

## M9. Game systems

**Goal:** The parts every game needs, side by side. Each starts with one short test that can still change the choice.

### M9-01 Animation

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | L | `valkyrie-anim` | M8-10, M7-03 | You | - |

**What:** As a player, I see people walk, turn, climb and fall naturally.

**Start from:** `bevy_animation` and O3DE's `MotionMatching` for ideas.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-01.1 | First test: 1,000 characters with blending and feet on uneven ground. Time on processor and card. | High | - | To do |
| M9-01.2 | Skeleton and clips from glTF, blending, moving by the clip's own motion. | High | M9-01.1 | To do |
| M9-01.3 | A plain-data description of states and transitions that agents can edit and test. | High | M9-01.2 | To do |
| M9-01.4 | Feet and hands reach their target. | High | M9-01.2 | To do |
| M9-01.5 | From animation to ragdoll and back. | Medium | M9-01.2 | To do |
| M9-01.6 | Marks on a clip's frames (a blow starts to hurt, a foot lands, a shot leaves), the same on replay. | High | M9-01.2 | To do |
| M9-01.7 | First test of choosing the next pose by search (motion matching). Only if blending feels stiff. | Low | M9-01.2 | To do |

**Done when:**

- The slice's people and player use it, within the frame budget.

### M9-02 Cheap movement for crowds

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-physics`, `nav` | M8-10 | Automatic | - |

**What:** As a player, I see thousands of people without paying for thousands of physics characters.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-02.1 | First test: 5,000 walkers on a height field or navigation mesh, without PhysX controllers. | High | - | To do |
| M9-02.2 | Switch to the full character near the player. | High | M9-02.1 | To do |
| M9-02.3 | Keep them apart in a fixed order, so replay matches. | Medium | M9-02.1 | To do |
| M9-02.4 | Draw thousands of animated people: poses shared between them, simpler ones far off. | High | M9-02.1 | To do |

**Done when:**

- 5,000 walkers take under 2 ms per tick, or the reachable number is written down.

### M9-03 Finding a way

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-nav` | M8-10 | Automatic | - |

**What:** As a character, I can walk from here to there, also after a building fell across the road.

**Start from:** Recast/Detour (C++) or its Rust port `rerecast`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-03.1 | First test: both on the city, for 1,000 walkers. Compare speed, quality and repeatability, and choose. | High | - | To do |
| M9-03.2 | Build the walkable surface in `valk cook`, per chunk. | High | M9-03.1 | To do |
| M9-03.3 | Rebuild only the tiles where something changed. | High | M9-03.2 | To do |
| M9-03.4 | Links for doors, ladders and jumps. | Medium | M9-03.2 | To do |
| M9-03.5 | Tool and picture that show the surface and a path. | Medium | M9-03.2 | To do |

**Done when:**

- A walker finds a way round a fallen building within a second.

### M9-04 Sound

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-audio` | M8-10 | You | - |

**What:** As a player, I hear where things are, and walls muffle them.

**Start from:** XAudio2, `kira` or miniaudio.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-04.1 | First test: 256 sounds in 3D with walls in between. Processor time, crackles, delay. Choose. | High | - | To do |
| M9-04.2 | Sources, listener, groups, streaming of long files, a limit by importance. | High | M9-04.1 | To do |
| M9-04.3 | Muffling from physics questions, a few per tick. | High | M9-04.2 | To do |
| M9-04.4 | Engine and tyre sounds from the simulation's own numbers. | Medium | M9-04.2 | To do |
| M9-04.5 | Sounds as data for tests: what played, when, how loud. | Medium | M9-04.2 | To do |

**Done when:**

- The slice has traffic, footsteps, crashes and sea, with no crackle in an hour.

### M9-05 Interface, text and translation

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | L | `valkyrie-ui` | M8-10 | You | - |

**What:** As a player, I read menus and signs in my language, from right to left too.

**Start from:** `taffy` for layout, `parley` for text.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-05.1 | First test: a menu and HUD from a file, in Hebrew and English mixed. | High | - | To do |
| M9-05.2 | Layout, text, pictures, focus with controller and keyboard, scaling with the screen. | High | M9-05.1 | To do |
| M9-05.3 | Text by key with one file per language. A missing text fails the check. | High | M9-05.2 | To do |
| M9-05.4 | A tree of the interface that agents can read and click in tests. | High | M9-05.2 | To do |
| M9-05.5 | Text size, contrast and colour settings. | Medium | M9-05.2 | To do |

**Done when:**

- The menu, settings and HUD of the slice use it.

### M9-06 Particles

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `valkyrie-render` | M8-10 | Automatic | - |

**What:** As a player, I see dust, smoke, sparks and splashes.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-06.1 | First test: one million particles on the card, inside the real frame. | Medium | - | To do |
| M9-06.2 | Effects from data files: rate, life, size, colour, forces. | Medium | M9-06.1 | To do |
| M9-06.3 | Lit by the scene, soft where they touch things. | Medium | M9-06.2 | To do |
| M9-06.4 | They never affect play. That keeps replay exact. | Medium | M9-06.2 | To do |
| M9-06.5 | Rain and snow around the camera, with streaks that catch the lamps and rings in puddles. | Medium | M9-06.3 | To do |
| M9-06.6 | Sparks thrown along the direction of a hit, glowing trails behind blades and lights, tracers. | Medium | M9-06.2 | To do |
| M9-06.7 | Tall smoke columns, dust from a blast, drifting petals, leaves and motes. | Medium | M9-06.3 | To do |

**Done when:**

- Dust and smoke in the building crash cost under 1 ms at the default setting.
- A rainy street, a burst of sparks and a smoke column match their reference pictures (see `docs/looks.md`).

### M9-07 Terrain and plants

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | L | `cook`, `render`, `physics` | M8-10 | Automatic | - |

**What:** As a player, I see hills, parks and trees that move in the wind.

**Start from:** Placement by rules and painted maps, as published for Horizon Zero Dawn (`spikes.md`, "Ideas to take into the plan").

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-07.1 | First test: a hill with a road across it, in picture and physics. | Medium | - | To do |
| M9-07.2 | Terrain in chunks with detail levels and blended materials, from a height image or map data. | Medium | M9-07.1 | To do |
| M9-07.3 | Plants placed by rules and a painted map, the same every time. | Medium | M9-07.1 | To do |
| M9-07.4 | Wind, and grass that costs nothing in the ray tracing scene. | Medium | M9-07.3 | To do |

**Done when:**

- A park in the slice, within the frame budget.

### M9-08 Weather

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Low | To do | M | `render`, `physics` | M9-06, M9-04 | Automatic | - |

**What:** As a player, I see rain wet the road, and I feel it in the car.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-08.1 | One weather state in the World, changing slowly, the same on replay. | Low | - | To do |
| M9-08.2 | The weather drives the wet surfaces of M6-18, the rain and snow of M9-06, and wind. | Low | M9-08.1 | To do |
| M9-08.3 | Tyre grip by wetness, with the values in a data file. | Low | M9-08.1 | To do |

**Done when:**

- Braking distance on a wet road follows the data file.

### M9-09 Water and floating

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `physics`, `render` | M8-10 | Automatic | - |

**What:** As a player, I can take a boat from the marina.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-09.1 | First test: a hull pushed up at 4 to 8 points by the height of the waves. | Medium | - | To do |
| M9-09.2 | The same waves in picture and physics, from one formula. | Medium | M9-09.1 | To do |
| M9-09.3 | Drag, engine, steering, and things that sink. | Medium | M9-09.1 | To do |
| M9-09.4 | Swimming. | Low | M9-09.1 | To do |

**Done when:**

- A boat floats level and still in calm water, and gives the same result on replay.

### M9-10 Cloth and cables

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Low | To do | M | `valkyrie-physics` | M8-10 | Automatic | - |

**What:** As a player, I see flags, awnings and cables move.

**Watch out:** PhysX cloth needs an NVIDIA card, so this is our own code on the processor.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-10.1 | First test: 50 flags and 200 cables. Time per tick, and whether a ball falls through. | Low | - | To do |
| M9-10.2 | Wind, attachment points, collision with simple shapes. | Low | M9-10.1 | To do |
| M9-10.3 | Mark what is only for show, so it stays out of the hash. | Low | M9-10.1 | To do |

**Done when:**

- The flags and cables of the slice take under 0.5 ms per tick.

### M9-11 All systems together, inside the budget

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | everything | M9-01, M9-02, M9-03, M9-04, M9-05, M9-06, M9-07 | Automatic | - |

**What:** Each system passed alone. Now all at once.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-11.1 | Give each system its share of the frame and tick, and measure it in the slice. | High | - | To do |
| M9-11.2 | Run the two gates and the ten-minute session of M8-08 again. | High | M9-11.1 | To do |
| M9-11.3 | Replay test with every system switched on. | High | M9-11.1 | To do |

**Done when:**

- The slice still meets every limit in `PLAN.md` section 8.

### M9-12 Damage by material

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | L | `valkyrie-physics`, `valkyrie-render` | M8-10 | You | - |

**What:** As a player, what things are made of shows in how they take a blow: glass cracks and then
shatters, metal dents and bends, wood splinters, rubber gives.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M9-12.1 | A material says how things of it feel and break: friction, bounce, density, what a blow must be to mark or break it, and what then happens. | High | - | To do |
| M9-12.2 | Damage adds up over blows and is part of the World, so a replay breaks the same things. | High | M9-12.1 | To do |
| M9-12.3 | Glass and brittle things break into pieces made beforehand. | High | M9-12.2 | To do |
| M9-12.4 | Metal dents and bends: the mesh is moved where it was hit, and car bodies lose parts. | High | M9-12.2 | To do |
| M9-12.5 | Sounds, sparks, dust and shards by pair of materials. | Medium | M9-12.3 | To do |

**Done when:**

- A ball breaks a window on the second hit and only dents a car door.
- The same recording breaks and dents the same things, to the same hash.

## M10. Networking

**Goal:** Four players in the city over a real connection.

### M10-01 Agree the network design and pick the transport

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | `valkyrie-net` | M8-10 | You | - |

**What:** The server decides. Clients guess ahead and are corrected.

**Watch out:** Fighting and competitive games want rollback, and PhysX cannot roll back. Decide here whether what rolls back gets its own hit detection, or measure what rebuilding costs.

**Start from:** `spikes/16-netcode/main.cpp`; O3DE's `Multiplayer` for network time and choosing what each player receives.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-01.1 | First test: two or three transport libraries over a real connection with added delay and loss. Compare delay, licence and upkeep. | High | - | To do |
| M10-01.2 | Public types: what is replicated, how often, to whom. Ordinary components are marked in the registry. | High | M10-01.1 | To do |
| M10-01.3 | Review with you and accept. | High | M10-01.2 | To do |

**Done when:**

- A chosen transport with numbers, and an accepted interface.

### M10-02 Server and client

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | `valkyrie-net`, `engine` | M10-01 | Automatic | - |

**What:** The same game runs as a server without graphics, as a client, or as both.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-02.1 | Join, leave, lose the connection, come back. | High | - | To do |
| M10-02.2 | Player actions travel as commands, with the identity of the connection. | High | M10-02.1 | To do |
| M10-02.3 | The server checks every action: possible, allowed, not too often. | High | M10-02.1 | To do |
| M10-02.4 | Refuse a client with another game version, with a clear message. | Medium | M10-02.1 | To do |

**Done when:**

- Four processes on one PC play together for ten minutes.

### M10-03 Send only what matters

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | L | `valkyrie-net` | M10-02 | Automatic | - |

**What:** As a player on an ordinary connection, I see everything near me.

**Watch out:** 300 loose boxes used 33 KB/s and 1,500 used 109 KB/s, uncompressed.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-03.1 | Per player: near and moving things first, far things less often, still things not at all. | High | - | To do |
| M10-03.2 | Send differences, with fewer bits for positions and rotations. | High | M10-03.1 | To do |
| M10-03.3 | Entities enter and leave a player's view without flicker. | High | M10-03.1 | To do |
| M10-03.4 | Record what uses the most data. | Medium | M10-03.1 | To do |

**Done when:**

- Data per player stays under a limit we agree after the first measurement.

### M10-04 No delay for your own player

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-net`, `physics` | M10-02 | Automatic | - |

**What:** As a player, my character and car react at once.

**Start from:** Restore and replay in `spikes/16-netcode/main.cpp`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-04.1 | Act at once on the client, and keep the last inputs and states. | High | - | To do |
| M10-04.2 | On a mismatch over 2 cm, restore positions and speeds and simulate the last frames again. | High | M10-04.1 | To do |
| M10-04.3 | Hide small corrections. Show large ones quickly. | High | M10-04.2 | To do |
| M10-04.4 | Measure the cost of simulating again with a full street. | Medium | M10-04.1 | To do |

**Done when:**

- At 100 ms delay your own player stays within 1 cm of the server in ordinary movement.

### M10-05 Other players move smoothly

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valkyrie-net` | M10-03 | You | - |

**What:** As a player, I see others drive and walk without jumps.

**Watch out:** Guessing their input left them up to 78 cm off at 100 ms delay.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-05.1 | Show others slightly in the past, blended between two received states. | High | - | To do |
| M10-05.2 | Collisions between my car and theirs: compare two methods and choose by feel. | High | M10-05.1 | To do |
| M10-05.3 | Carry on sensibly when messages are missing. | Medium | M10-05.1 | To do |

**Done when:**

- You find it smooth at 100 ms delay and 5% loss.

### M10-06 Players far apart

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Medium | To do | M | `valkyrie-physics`, `net` | M10-02, M3-08 | Automatic | - |

**What:** One physics area per group of players, each with its own origin.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-06.1 | Create, join and split areas as players move. | Medium | - | To do |
| M10-06.2 | Move bodies, vehicles and characters between areas without a jump. | Medium | M10-06.1 | To do |
| M10-06.3 | Something standing across the border of two areas. | Medium | M10-06.2 | To do |

**Done when:**

- Two players 50 km apart, then meeting, see no jump over 1 cm.

### M10-07 One hour under bad conditions

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | S | tests | M10-04, M10-05, M10-06 | Automatic | - |

**What:** Prove it holds.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M10-07.1 | Four bots over a real connection with added delay and 5% loss, with players joining and leaving. | High | - | To do |
| M10-07.2 | Compare the clients' worlds with the server's all the time, and record the largest difference. | High | M10-07.1 | To do |

**Done when:**

- One hour in step, within the agreed data limit, with no crash and no growing memory.

## M11. Scale and hardware

**Goal:** More cards, more destruction, higher settings.

### M11-01 Early look at AMD and Intel graphics

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | M | `valkyrie-gpu` | M5-07 | You | - |

**What:** Nothing has run on either. A surprise is cheaper now than after milestone 8, so this can start as soon as there is a picture.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M11-01.1 | Borrow or rent one AMD RX 6000 or newer and one Intel Arc card. You decide how. | High | - | To do |
| M11-01.2 | Run the picture, debug layer and speed checks on both. | High | M11-01.1 | To do |
| M11-01.3 | Fix what is wrong, or record it as a known limit. | High | M11-01.2 | To do |
| M11-01.4 | Repeat after milestone 6 and before release. | Medium | M11-01.2 | To do |

**Done when:**

- The reference pictures match on one AMD and one Intel card, within tolerance.

### M11-02 Same result on Intel processors

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | S | tests | M3-13 | You | - |

**What:** Everything so far ran on one AMD processor.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M11-02.1 | Run the replay tests on an Intel PC and compare every hash. | High | - | To do |
| M11-02.2 | If they differ, find the first component that does and why. | High | M11-02.1 | To do |

**Done when:**

- The hashes match, or the difference is written down and replays say which processor made them.

### M11-03 Cluster structures for ray tracing

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Medium | To do | L | `gpu`, `render` | M8-10 | Automatic | - |

**What:** Keep up when much more geometry changes. In spike 4, heavy changes took 18 to 28 ms with ordinary structures and 0.34 ms with NVIDIA's cluster structures.

**Watch out:** Microsoft's version is a preview: it needs Developer Mode and has no release date. Do not ship on it.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M11-03.1 | Check the state of the preview. Stop here if it has not been released. | Medium | - | To do |
| M11-03.2 | Write it behind the same interface as the ordinary structures, which stay for older cards. | Medium | M11-03.1 | To do |
| M11-03.3 | Compare speed and picture. Rays ran 20 to 45% slower through clusters in spike 4. | Medium | M11-03.2 | To do |

**Done when:**

- The better of the two is chosen per card, by measurement.

### M11-04 DLSS, FSR and XeSS

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `native`, `render` | M8-10 | Automatic | - |

**What:** As a player, I can use my card's own upscaler.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M11-04.1 | One interface for all upscalers, with ours as the default and fallback. | Medium | - | To do |
| M11-04.2 | DLSS, FSR and XeSS through the C++ library, each only where it runs. | Medium | M11-04.1 | To do |
| M11-04.3 | Compare all in motion with the tests of M6-07. | Medium | M11-04.2 | To do |
| M11-04.4 | Check each licence for an open-source engine. You decide. | High | M11-04.2 | To do |

**Done when:**

- Each works on a card that supports it, and its absence is never an error.

### M11-05 Path tracing as the highest setting

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Low | To do | L | `valkyrie-render` | M8-10 | Automatic | - |

**What:** As a player with a fast card, I get the most correct light.

**Start from:** `spikes/05-lighting`.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M11-05.1 | Light reuse over time and neighbours, with several bounces, in the render graph. | Low | - | To do |
| M11-05.2 | Compare with the reference picture and with the hybrid. | Low | M11-05.1 | To do |

**Done when:**

- It looks closer to the reference than the hybrid does, and its cost is recorded.

### M11-06 Many buildings breaking at once

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | Medium | To do | M | `physics`, `render` | M8-05, M8-10 | Automatic | - |

**What:** As a player, I can bring down a street.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M11-06.1 | Test: ten buildings hit within five seconds. Where does the time go? | Medium | - | To do |
| M11-06.2 | Spread the work over ticks in a fixed order, and merge pieces that lie still. | Medium | M11-06.1 | To do |
| M11-06.3 | Update the ray tracing scene within its limit. | Medium | M11-06.1 | To do |
| M11-06.4 | Profile-guided build of PhysX. It gained Jolt 6 to 7% in the spike. | Low | M11-06.1 | To do |

**Done when:**

- The test holds 30 fps at worst on the minimum PC.

## M12. Release

**Goal:** A stranger with an agent makes a small game from the documentation alone.

### M12-01 Compare with other engines

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | L | `tests/tasks` | M9-11 | You | - |

**What:** Find out whether agents really do better here than elsewhere. Publish the losses too.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M12-01.1 | 10 to 20 tasks that every engine can do, with the same automatic check for each. | High | - | To do |
| M12-01.2 | Godot with a named MCP add-on, Bevy and O3DE, at fixed versions. | High | M12-01.1 | To do |
| M12-01.3 | The same model for all. Several runs per task, after your yes to the cost. | High | M12-01.2 | To do |
| M12-01.4 | Success, tries, time and tokens, with the raw data. | High | M12-01.3 | To do |

**Done when:**

- A report that someone else can repeat.

### M12-02 Pack a game

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `valk` | M8-10 | Automatic | - |

**What:** As a game maker, I run one command and get a folder I can send to a friend.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M12-02.1 | `valk package`: program, cooked assets, shaders and licences, and nothing else. | High | - | To do |
| M12-02.2 | Fail when a shader, asset, text or licence is missing. | High | M12-02.1 | To do |
| M12-02.3 | Start it on a clean Windows 11 PC without developer tools. | High | M12-02.1 | To do |
| M12-02.4 | Crash reports kept on the player's PC, with the journal of the last minute. | Medium | M12-02.1 | To do |

**Done when:**

- The slice runs on a PC that never had the engine.

### M12-03 Guides and templates

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Story | High | To do | M | `docs` | M8-10 | Automatic | - |

**What:** As a newcomer, I get from nothing to a small game in a day.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M12-03.1 | Templates: walking, driving, physics puzzle. | High | - | To do |
| M12-03.2 | Guides built on them, with every step run as a test. | High | - | To do |
| M12-03.3 | Pages for people coming from Unity, Unreal, Godot and Bevy: what is different. | Medium | - | To do |

**Done when:**

- Every command in the guides runs in a test.

### M12-04 Licence and legal check

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | Critical | To do | M | repository | M8-10 | You | - |

**What:** Know that everything we publish may be published.

**Watch out:** The Unity folder's licence allows reading it for work with Unity. Using it while designing another engine is an open question for a lawyer.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M12-04.1 | List every dependency, tool, model, texture and map source with its licence. | Critical | - | To do |
| M12-04.2 | Search the code for anything that follows Unreal or Unity source too closely. | Critical | M12-04.1 | To do |
| M12-04.3 | You take the open questions to a lawyer. | High | M12-04.1 | To do |
| M12-04.4 | Show notices and credits in the package and in the game. | High | M12-04.1 | To do |

**Done when:**

- No open question remains, or the part in question is removed.

### M12-05 A stranger tries it

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | S | tests | M12-02, M12-03 | You | - |

**What:** The release test.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M12-05.1 | Find someone who has not seen the project. Give them the documentation and an agent, and no help. | High | - | To do |
| M12-05.2 | Watch where they stop. Fix it and try with another person. | High | M12-05.1 | To do |

**Done when:**

- They finish a small game without asking us anything.

### M12-06 Publish

| Type | Priority | Status | Size | Crate or area | Depends on | Review | Owner |
|---|---|---|---|---|---|---|---|
| Enabler | High | To do | S | repository | M12-01, M12-04, M12-05 | You | - |

**What:** Make the repository public and give it a version.

| Subtask | What to do | Priority | Depends on | Status |
|---|---|---|---|---|
| M12-06.1 | Check the whole git history, not only the latest files, for `OSS/` content, keys and private data. | Critical | - | To do |
| M12-06.2 | Version number, change list, how to report faults and security problems. | High | M12-06.1 | To do |
| M12-06.3 | `README.md` describes version 1.0. Run every command and example in it, replace the prototype pictures, fix claims that are not true, then remove its status line. | High | - | To do |
| M12-06.4 | You publish. | High | M12-06.2, M12-06.3 | To do |

**Done when:**

- The public copy builds from a clean clone.

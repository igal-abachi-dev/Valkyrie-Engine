# Spike results

Written 30 December 2026. Test machine: Ryzen 9 5900X, RTX 2070 SUPER 8 GB, 32 GB RAM, Windows 11, NVMe drive. Code is in `spikes/`, one folder per test.

**Not tested anywhere:** AMD graphics cards, Intel processors, Intel graphics and Snapdragon.

## Summary

| # | Question | Answer | Verdict |
|---|---|---|---|
| 1 | Use Bevy or our own core? | Both are fast enough. Full Bevy rebuilds too slowly | Own core or trimmed Bevy pass |
| 2 | Is physics deterministic? | Yes, in Jolt, Box3D and Rapier | Pass on AMD; Intel untested |
| 3 | Can we snapshot and replay? | Yes, exactly, 20 branches | Pass |
| 4 | Can ray tracing keep up with changing geometry? | Yes, with cluster structures | Pass on NVIDIA; AMD untested |
| 5 | Does a lit night city fit 16.6 ms? | Yes at 1080p; at 1440p with the hybrid | Pass with hybrid |
| 6 | Can we stream at 100 m/s? | Yes, but 4 or 5 stalls per flight | Not yet a strict pass |
| 7 | Can scripts be sandboxed and scenes merged? | Yes | Pass |
| 8 | Rasterise or ray trace what the camera sees? | Rasterise | Extra test |
| 9 | Does it all fit in one frame? | By day at 1440p; night has slower frames above 16.6 ms | Extra test |
| 10 | How do we compare with Unreal 5.9? | At native 1440p our frame takes less graphics time, but Unreal does more in it | Not like for like |

## Proposed decisions

These are recommendations for the plan, not yet agreed unless marked.

| Choice | Proposal | Status |
|---|---|---|
| Platform | Windows 11 and later first; Xbox possibly later | Agreed |
| Scripts | Rust compiled to Wasm, no Luau | Agreed |
| Graphics API | DirectX 12 Ultimate only. Shaders in HLSL, graphics calls behind one layer, so Vulkan stays possible | Agreed |
| Engine language | Rust, with one small C++ library for vendor code and physics | Agreed |
| Primary visibility | Mesh shaders and a visibility buffer | Agreed |
| Lighting | Hybrid as the default, path tracing as a higher setting | Agreed |
| Output | Render at 1080p to 1440p, upscale to 4K, native as a setting | Agreed |
| Frame rate | 30 fps minimum, 60 or more preferred | Agreed |
| Entity system (ECS) | Our own small core | Agreed |
| Vehicles | Our own module on PhysX (`spikes/14-vehicle-module`) | Built |
| Precision | World positions 64-bit in the ECS and saves; physics, rendering and everything else 32-bit around a local origin; physics built as one or more areas | Agreed |
| Physics | PhysX 5.9.1 on the processor: TGS, 8 iterations, continuous collision on fast bodies, push-apart cap 5 m/s | Agreed |

## 1. Entity system

100,000 entities with heavy spawn and despawn, 16 threads, no graphics.

| Variant | Time per tick | Small change rebuild, debug / release |
|---|---|---|
| Own core, C++23 | 3.6 ms | 2.2 s / 2.0 s |
| Own core, Rust | 4.1 ms | 2.1 s / 0.8 s |
| Trimmed Bevy | 5.1 ms (5.9 ms in fixed order) | 3.2 s / 2.0 s |
| Full Bevy | 4.9 ms | 12.3 s / 6.9 s |

- The pass mark was under 8 ms and under 5 s.
- Trimmed Bevy gave the same result on every run only when its systems ran in a fixed order.
- The C++ copy was a single file, so its rebuild time says little about a large project.
- Generated code: Rust kept more bounds checks in indexing loops (152 instructions and 13 branches against 118 and 9 in the neighbour search). Other loops came out shorter.

## 2. Physics determinism and accuracy

**Determinism:** 5,000 bodies for 36,000 ticks (10 minutes), Windows and Linux, 1 and 16 threads. Every comparison matched bit for bit in Jolt, Box3D and Rapier. Three Linux runs were stopped early (at 4,096, 27,648 and 32,768 ticks) and matched up to there.

**Accuracy** (`spikes/02-physics/accuracy.txt`):

| Test | Jolt default | Jolt tuned | Box3D | Rapier |
|---|---|---|---|---|
| Free fall error | 0.83 % | 0.21 % | 0.21 % | 0.21 % |
| Stack of 20 boxes, sag | **collapses** | 0.004 m | 0.11 m | 0.11 m |
| 100:1 heavy load, sink | 0.17 m | 0.002 m | 0.035 m | 0.035 m |
| Fast ball against 10 cm wall | **passes through** | stops | stops | stops |
| Tumbling box, momentum drift | 0.00 % | 0.00 % | **8.4 %** | 0.01 % |

- "Tuned" is 4 collision steps plus continuous collision.
- Cheaper for Jolt: 2 steps fixes the stack (1.5 cm sag), and continuous collision on fast bodies stops them passing through walls.

**Time per step** (5,000 bodies, 1,800 ticks, nothing else running):

| Engine and settings | 1 thread | 8 threads | 16 threads |
|---|---|---|---|
| Box3D | 17.9 ms | 4.0 ms | 3.2 ms |
| Rapier | 19.3 ms | 5.6 ms | 5.3 ms |
| Jolt default | 22.0 ms | 6.3 ms | 5.8 ms |
| Jolt, 2 steps | 38.0 ms | 11.2 ms | 10.5 ms |
| Jolt tuned | 64.1 ms | 22.9 ms | 19.8 ms |

- Rapier passes every accuracy test at its default settings. Jolt needs tuning, and tuned it is the most accurate and about 4 times slower.

**Tuning Rapier** (8 threads; `spikes/02-physics/rapier-stiffness.txt`):

| Setting | Stack sag | Heavy load sink | Time per step |
|---|---|---|---|
| Default (4 iterations) | 10.6 cm | 3.5 cm | 4.9 ms |
| **60 Hz, 8 iterations** | 2.8 cm | 1.4 cm | 6.6 ms |
| 120 Hz, 8 iterations | 0.8 cm | 0.9 cm | 6.7 ms |
| Jolt tuned | 0.4 cm | 0.2 cm | 21.9 ms |

- The times in this table are a second, later run. Box3D took 3.7 ms in it.
- At 60 Hz and 8 iterations, replay stayed exact (20 of 20) and 1 and 16 threads gave the same result.
- **Correction:** the weld counts first reported here were wrong (see the wall test below), so they are removed. The claim that very stiff contacts break walls rested on them and has not been re-tested.

**Speeding up Jolt** (30 December 2026). Your bar: no worse than Rapier at 60 Hz and 8 iterations.

Settings: 2 collision steps, 8 velocity iterations (default 10), 1 position iteration (default 2), continuous collision only for bodies launched above 10 m/s. 5,000 bodies, two runs each (`spikes/02-physics/timings-jolt.txt`, `timings-optimised.txt`):

| Build and settings | 8 threads | 16 threads |
|---|---|---|
| Jolt tuned (old settings), Microsoft compiler | 21.9 ms | 20.9 ms |
| New settings, Microsoft compiler | 11.4 ms | 10.9 ms |
| New settings, Clang with AVX2 | 9.9 to 10.4 ms | 9.8 to 9.9 ms |
| New settings, Clang with AVX2 and profile-guided optimisation | 9.3 to 9.8 ms | 9.1 ms |
| Rapier at 60 Hz, 8 iterations | 6.6 to 7.3 ms | 6.5 to 7.0 ms |

- Link-time optimisation gave no gain. The profile was trained on the timed scene itself, so the 6 to 7% from it is optimistic.
- Results were bit-identical across the Clang, link-time and profile-guided builds.
- Earlier "Jolt" timings in this file were built with the Microsoft compiler and without AVX2.

**Accuracy at these settings** (`jolt-chosen.txt`):

| Test | Jolt | Rapier 60 Hz, 8 | Better |
|---|---|---|---|
| Stack of 20, top sag | 2.4 cm | 2.8 cm | Jolt |
| Stack of 20, sideways drift | 9.3 cm | 0.2 cm | Rapier |
| Heavy load sinking into light box | 1.0 cm | 1.4 cm | Jolt |
| Bounce height error | -0.1% | -0.8% | Jolt |
| Welds broken before the hit (corrected) | 1 | 764 | Jolt |
| Sliding distance error | 0.42% | 0.15% | Rapier |
| Free fall distance error | 0.42% | 0.10% | Rapier |
| Pendulum swing kept after 60 s | 98.7% | 99.7% | Rapier |
| Ball dropped on cloth | Passes through | Caught | Rapier |

Both stop all fast balls, and Jolt replayed 20 of 20 branches exactly, with the same destruction result on 1 and 16 threads.

**Open:**
- Jolt takes about 1.4 times as long as Rapier.
- The engine must switch continuous collision on itself when a body speeds up. The test only does it for bodies that start fast or are launched.
- Jolt's cloth fails at every setting tried. The cause is not found.
- Sleeping is off in these tests. Letting resting bodies sleep should cut the cost in a real game; not measured.

**Against PhysX 5.9.1** (30 December 2026). PhysX was built for the processor only, with the same compiler and profile-guided optimisation as Jolt. Havok was dropped: its full SDK is commercial.

| | Jolt, chosen settings | PhysX, TGS solver, 8 iterations |
|---|---|---|
| Time per step, 8 threads | 10.0 ms | 7.8 ms (6.8 with yielding workers, one run) |
| Time per step, 16 threads | 9.1 to 9.5 ms | 6.8 ms with yielding workers (9.9 sleeping) |
| Slowest 1 % of steps, 16 threads | 11 ms | 11 ms with yielding workers (57 to 59 sleeping) |
| Stack of 20, sag / drift | 2.4 / 9.3 cm | 1.3 / 8.7 cm |
| Heavy load sinking | 1.0 cm | 0.6 cm |
| Bounce height error | -0.1 % | -0.3 % |
| Pendulum swing kept after 60 s | 98.7 % | 100.2 % |
| Fast balls (30 to 300 m/s, and dropped) | all stopped | all stopped |
| Rewind a running world and replay | exact | **no**: bodies ended up to 32 m off |

- With its default solver (PGS), PhysX lets the stack collapse, including at Unity's 6 iterations. It also needs continuous collision switched on, or fast balls pass through.
- **The slow steps** came from PhysX's worker threads going to sleep between tasks. Telling them to yield (`eYIELD_THREAD`) fixed it in three of three runs, with identical results. Yielding threads keep cores busy, and the effect on the rest of a game is **not tested**.
- **Rewind:** PhysX has no call that saves a running simulation. Restoring poses and velocities does not replay the original run. Two new worlds built from the same saved data did match each other exactly, so rebuilding the world at every checkpoint might work; that is **not tested**.
- PhysX gave the same wall result on 1 and 16 threads.
- PhysX cloth is GPU-only, so it was not tested.
- Unreal's Chaos physics is compared below.

**Wall test, corrected.** 660 welded bricks; welds that break before anything touches the wall (of 1,276):

| Engine and settings | Broken early |
|---|---|
| PhysX TGS, 8 iterations | 0 |
| Box3D | 0 |
| Jolt, chosen settings | 1 |
| Jolt tuned | 59 |
| PhysX, default solver | 88 |
| Rapier, default | 705 |
| Rapier, 60 Hz and 8 iterations | 764 |

Two faults in the earlier test are fixed: Jolt's and Rapier's weld forces were read for one internal step as if for the whole step, and PhysX and Box3D switched off contact between welded bricks while the others kept it.

**Against Unreal's Chaos** (30 December 2026, `spikes/11-chaos`). The same scenes built from ordinary Unreal components and ticked at 60 Hz, no window. Chaos comes precompiled with the installed engine, so it did not get our compiler settings.

| Test | Jolt, chosen | PhysX tuned | Chaos default | Chaos tuned |
|---|---|---|---|---|
| Stack of 20, sag / drift | 2.4 / 9.3 cm | 1.3 / 8.7 cm | **collapses** | 1.7 / 25 cm |
| Heavy load sinking | 1.0 cm | 0.6 cm | 14 cm | 0.9 cm |
| Free fall / slide error | 0.4 / 0.4 % | 0.8 / 0.8 % | 0.8 / 0.9 % | 0.8 / 0.9 % |
| Bounce height error | -0.1 % | -0.3 % | -0.7 % | -0.7 % |
| Pendulum period error | +0.05 % | +0.05 % | **+17.6 %** | +0.11 % |
| Pendulum swing kept after 60 s | 98.7 % | 100.2 % | 20 % | **10 %** |
| Fast balls against thin walls | all stopped | all stopped | **pass through** | all stopped |
| Welds broken before the hit (of 1,276) | 1 | 0 | 0 | 0 |
| 660-brick wall, per step | 1.9 ms | 1.9 ms | 5.3 ms | 9.5 ms |

- Default: 8 position and 2 velocity iterations, no continuous collision. With continuous collision on, fast balls stop.
- Tuned: 32 and 8 iterations, continuous collision, and `p.Chaos.Solver.InertiaConditioning.Enabled` off (it adds rotational inertia to small jointed bodies). At 16 and 4 iterations: stack 2.8 / 18 cm, heavy load 1.9 cm, pendulum period +0.6 %.
- Only these settings were tried. Chaos rewind is **not tested**.
- Chaos times include Unreal's own per-object work, which Jolt and PhysX do not pay here, so speed is not like for like.

| 5,000 bodies, mean / slowest 1 % per step | 8 cores | 16 cores |
|---|---|---|
| Chaos default | 40.6 / 48.7 ms | 41.8 / 57.0 ms |
| Chaos at 16 and 4 iterations | 44.9 / 53.8 ms | 43.3 / 50.8 ms |
| Chaos at 32 and 8 iterations | 51.5 / 60.4 ms | 51.6 / 62.4 ms |

One run each. For scale, Jolt and PhysX take 7 to 10 ms on the same scene.

**PhysX inside spike 9** (1,200 crates, 8 physics threads, 1440p flights, `spikes/09-combined/physics-compare.sh`). "Game work" is 16 threads of fixed arithmetic each frame, standing in for the rest of a game.

| | Jolt | PhysX, sleeping threads | PhysX, yielding threads |
|---|---|---|---|
| Physics step, typical | 2.3 to 2.7 ms | 2.2 to 2.3 ms | 1.5 to 1.7 ms |
| Processor cores kept busy, no game work | 1.2 | 1.0 | **8.2** |
| Game work, typical / slowest 1 % | 5.7 to 5.8 / 7.2 to 7.4 ms | 5.7 / 7.6 to 7.7 ms | 5.9 to 6.2 / **9.4 to 10.9 ms** |
| Physics step during game work, slowest 1 % | 5.0 to 5.9 ms | 4.8 to 5.2 ms | 5.7 to 5.9 ms |

- **Do not use yielding threads.** They keep 8 cores busy all the time, delay other work, and lose their speed advantage when the processor is loaded. This replaces the yielding figures in the table above.
- With sleeping threads, the large spikes seen at 16 threads did not appear at 8 threads here. Running PhysX on the engine's own job system would be the proper design and is **not tested**.
- Night frames over 16.6 ms varied too much between runs to compare.

**Vehicles** (`spikes/12-vehicles`). One car (2,014 kg, four-wheel drive, the numbers of PhysX's example) on each engine's own vehicle code. PhysX\* is the same PhysX car with tyre and suspension forces applied at road level, as Jolt does.

| Test | Jolt | PhysX | PhysX\* |
|---|---|---|---|
| 0 to 100 km/h | 8.6 s | 10.6 s | 10.6 s |
| Sideways wander while accelerating | 0.3 cm | 47 cm | 60 cm |
| Braking 100 km/h to stop (grip limit 39 m) | 51.9 m | 40.2 m | 43.6 m |
| Turn radius at 5 m/s (no-slip geometry 18.15 m) | 18.07 m | 19.59 m | 19.29 m |
| Cornering at 90 km/h (grip limit 9.8 m/s2) | 8.4 | **10.4** | 8.7 |
| Rolled in 10 s, parked on a 20 degree hill | 17 cm | **178 cm** | **173 cm** |
| 200 cars per step, 1 thread | 0.94 ms | 1.50 ms | 1.53 ms |
| 200 cars per step, 8 threads | 0.37 ms | 2.05 ms | 2.08 ms |

- Both replay exactly with 1 or 8 threads.
- PhysX's example pushes on the body 29 cm above the road, which shortens braking and lets it corner beyond the grip limit.
- Jolt's longer braking is what equal brake torque on all wheels gives once weight moves forward.
- PhysX at 8 threads: each car's update ran on one thread. PhysX has a multithreaded example that was **not used**.
- One car, untuned, with different tyre models. Hill creep in particular may be a setting.
- From the source trees: Jolt has a motorcycle controller and tracked vehicles. PhysX has a tank drive; no motorcycle code was found.

**Physics decision** (30 December 2026, yours): **PhysX 5.9.1 on the processor.** Rewind is not required. The measurements above and below stay as the record of the comparison.

| Setting | Value |
|---|---|
| Build | Clang with AVX2 (the measured build also used thin LTO and profile-guided optimisation) |
| Solver | TGS, 8 position iterations, 1 velocity iteration |
| Continuous collision | on for bodies faster than 10 m/s, checked every step |
| Push-apart speed cap | 5 m/s |
| Worker threads | sleep when idle; 8 workers (on 16, the slowest 1 % of steps took 57 ms) |

**Where Jolt and PhysX stood** (30 December 2026)

| | Jolt | PhysX |
|---|---|---|
| Accuracy | close | slightly ahead in several tests |
| 5,000 bodies, sleeping threads, 8 threads, typical / slowest 1 % | 10.0 / 12 ms | 7.8 / 16 ms |
| Same, 16 threads | 9.3 / 11 ms | 9.9 / 57 ms |
| Rewind a running world | yes | no (nice to have, not required) |
| Stock vehicles (no longer matters: we have our own) | better out of the box | usable, needs tuning |
| 10-minute run (36,000 steps, 5,000 bodies), 1 and 16 threads | identical at every step, none escaped | identical at every step, 1 body left the test area |

- Vehicle handling is normally written by the game, or by an engine module of its own, so it should weigh little here.
- Done since: a lived-in building with crashes (below), also inside spike 9.
- Done since: our own vehicle module on PhysX (below).

**Our own vehicle module** (`spikes/14-vehicle-module`). Rust code that follows Jolt 5.7.0's vehicle model (MIT, licence included) and runs on PhysX through a small interface. Each test builds the same vehicle twice: on Jolt's own code, and on ours.

| Test | Jolt's own | Ours on PhysX |
|---|---|---|
| Car: 0 to 100 km/h / braking to stop | 8.57 s / 51.9 m | 8.55 s / 51.8 m |
| Car: turn radius / cornering | 18.07 m / 8.4 m/s² | 18.07 m / 8.4 m/s² |
| Car: parked on a 20° hill 10 s, rolled | 0.166 m | 0.166 m |
| Car: 10° ramp, time in the air | 0.92 s | 0.93 s |
| Motorcycle: 0 to 100 km/h | 7.87 s | 7.87 s |
| Motorcycle: lean at 16 m/s | 40.7° | 40.4° |
| Tank: speed after 15 s / turn on the spot | 21.15 m/s / 178°/s | 21.15 m/s / 179°/s |
| 200 cars, per step, 1 thread (with physics) | 0.92 ms | 1.33 ms |
| 200 cars, per step, 8 threads | 0.33 ms | 0.71 ms (ours 0.25, PhysX's own step 0.46) |
| Same result on 1 and 8 threads | yes | yes |

- **Covered:** cars, motorcycles and tracked vehicles; engine, automatic and manual gearbox, differentials with limited slip, anti-roll bars, pitch and roll limit; ray, sphere and cylinder wheel casts; camber, toe, separate force point, own gravity, less frequent ground checks, friction and tyre hooks; saving a vehicle's state; sleeping and waking.
- **Differences left:** wheels find the ground with their axes fixed to y up, z forward. Filtering what wheels can hit is left to the host. On a loose object the car sits about 3 cm lower, because the module cannot see what holds the object up.
- **Slower than Jolt** at 200 cars. Most of the 8-thread gap is PhysX's own step; our vehicle code is not yet optimised.
- **Shared quirk:** at the rev limiter on a hill, wheel speed flips between two states on alternate steps, in Jolt too. Hill speeds differ by about 10 % because of it (46.7 m against 51.1 m in 8 s). Worth fixing in our module.
  Found in M3-09 to be wider than hills: the tyre's grip was taken from the last step's slip, so a wheel that had just rolled had
  almost none, spun for a step and gripped the next. The gearbox never found it both gripping and speeding up, so it held first
  gear to the limiter, and a car climbed 9 m of a 20 degree hill in 20 s. Fixed in `valkyrie-vehicle` by giving a tyre its peak
  grip at any slip below the peak: the car shifts at its set speed and climbs 128 m, and 0 to 100 km/h went from 8.55 to 10.30 s
  because it now shifts where it was told to.
- **Limits of the test:** flat ground, boxes and ramps. Not yet driven by a person or on real road meshes.

**In the engine (M3-09, 31 December 2026).** The module is `valkyrie-vehicle`, on the engine's PhysX layer, state in components.

- **Road meshes:** ray, sphere and cylinder casts over triangle seams, against a box floor as the baseline, and height fields.
  PhysX's convex-core cylinder swept against a triangle mesh found it only now and then, so triangles are swept with a
  48-sided prism, and the normal is taken from the triangle.
- **200 cars**, five runs, 8 threads, 5900X: physics systems 1.19 ms (slowest 1% 1.81), tick 1.76 ms (2.44); 1 thread 2.33 ms
  (3.58). The spike's binary, run again the same day, took about 0.84 ms on 8 threads. Parked: physics 0.38 ms. Not accepted
  as a reference.
- **The agent's four reports from section 11.** "Turns wide": not a fault, 5.4 m at 1 m/s against 5.2 by geometry, and it
  understeers with speed. "Weak braking in low gear": true, 6.21 m/s2 from 10 m/s against 8.09 from 30, open. "The
  motorcycle spins braking at 30 m/s": only with steering held (0.05 and full brake: 65 degrees of lean, 179 of turn);
  straight braking is sound. "No published figures": now in `docs/reference/vehicles.md`, made by a test.

**Our module in spike 9.** All 280 traffic cars now run on the module in PhysX's scene, and you can take over a car, a motorcycle or a tank. Checked without a window, with scripted keys:

- 60 s of traffic: mean 6.5 m/s, typically 0.18 m off the lane, 10 cars put back as stuck, 1 as strayed, 1 as tipped or fallen: none tipped.
- The same state hash with the vehicles on 1 and 8 threads.
- Each of your three vehicles driven at up to 20 building walls: none crossed. The car reached 20, the motorcycle 19, the tank 13.
- Sunset flight at 1440p: physics 2.1 ms against 0.5 ms for the old scripted traffic, typical step. Graphics card time about the same (14.8 and 15.0 ms).
- Traffic drives round crates and balls after 2 s. It is moved ahead when stuck or at a street's end. Walls are left open where a street passes through a building, and trees and lamp posts have no collision.
- Steering and camera in the window have not been tried by a person.

**In spike 9** (sunset flight, 1440p, building at rest): graphics card 14.6 ms with PhysX and 14.9 ms with Jolt, typical frame. In the viewer, B looks at the building, C drives a truck into it, X puts it back. Pieces and people within 6 m of the impact are released whatever their floor, so some upper-floor people slump too.

**PhysX needs one setting changed.** In the building test (`spikes/13-building`), a 2.4 t car hitting welded walls was thrown back faster than it arrived. PhysX does not limit how fast it pushes overlapping bodies apart.

| Push-apart speed cap (TGS, 8 iterations) | Car | Heavy load sinking |
|---|---|---|
| none (PhysX default) | thrown back at about 15 m/s | 0.6 cm |
| 10 m/s (Unity's default) | still bounces back | 0.6 cm |
| **5 m/s (chosen)** | stops in the window | 0.6 cm |
| 3 m/s | stops in the window | 7.2 cm |

Applying gravity every iteration, stabilisation, a bounce threshold and zero velocity iterations made no difference.

**Unity 6's defaults on our tests** (PGS solver, 6 iterations, cap 10 m/s, no continuous collision). Unity's 0.01 m contact offset and 50 Hz step were **not** copied, and speed was not compared.

| Test | Unity preset | Ours (TGS 8, continuous collision on fast bodies, cap 5) |
|---|---|---|
| Stack of 20 boxes | **falls over** | sags 1.3 cm |
| 100:1 heavy load sinking into a light box | 17 cm | 0.6 cm |
| Balls at 30 to 300 m/s against a 10 cm wall | **pass through** | stopped |
| Balls dropped 200 m onto a thin plate | 6 of 8 pass through | 0 of 8 |
| Bounce height error | +3.9 % | -0.3 % |

**A lived-in building** (`spikes/13-building`): four storeys with columns, floors, walls with windows and doors, furniture and 72 people; 1,050 bodies, 1,412 breakable welds, 360 ball joints. A 2.4 t car or a 16 t truck hits it at 60 km/h. "Held" keeps the building still until the vehicle arrives, as a game would; "welded" simulates all of it throughout. 8 threads unless stated.

| | Jolt | PhysX |
|---|---|---|
| Car stops in the window, truck drives through | yes | yes, **only with the push-apart cap** |
| Welds that break with nothing touching (welded) | 0 | 5 |
| Step, welded, typical / slowest 1 % | 2.7 to 3.7 / 4.4 ms | 1.9 to 2.1 / 2.9 ms |
| Step, held, after the hit | 1.2 to 1.3 / 1.7 to 2.1 ms | 1.2 / 1.5 to 2.1 ms |
| Step, welded, 1 thread | 4.0 to 4.5 ms | 5.0 to 5.4 ms |
| Step, held, at rest with sleeping on | 0.01 ms | 0.10 ms |
| Worst stretch in a person's joints, truck | 2 to 4 cm | 5 to 12 cm |
| Same result on 1 and 8 threads | yes | yes |
| Bodies under the ground or flung away | 0 | 0 |

- Both handle this building. PhysX is faster when everything is moving; Jolt keeps jointed people tighter and breaks nothing by itself.
- A game would use "held": it costs a third to a tenth of simulating the whole building.
- People are only boxes and balls with loose joints. Released, they slump: this does not test animation or balance.

**Features Jolt has and Rapier lacks** (from both source trees):

- Full vehicle simulation (engine, gearbox, differential, tracks, motorcycles). Rapier has a simple ray-cast vehicle.
- Gear, pulley, rack and path joints, and a buoyancy helper.
- Skeleton mapping for ragdolls.
- Queries and background loading while the simulation steps. Rapier's step takes exclusive access to the world.
- Double-precision positions with single-precision math. Rapier's 64-bit version is double throughout.

**Project health** (30 December 2026): Rapier is Apache-2.0, 6,600 stars, 103 open and 402 closed issues. Jolt is MIT, 13,900 stars, 9 open and 509 closed issues, and ships in Horizon Forbidden West and Death Stranding 2. Each depends mainly on one author. Rapier's soft bodies arrived in September 2026, and 0.36 cannot load older snapshots.

## 3. Snapshot and replay

Snapshot the 5,000-body world, restore it, and replay 20 branches.

| Engine | Snapshot size | Restore | Exact replays |
|---|---|---|---|
| Jolt | 2.5 MB | 8 ms | 20 of 20 |
| Box3D | 15 MB | 8 ms | 20 of 20 |
| Rapier | 16 MB | 22 to 42 ms | 20 of 20 |

All are under the 50 ms pass mark.

## 4. Geometry and ray tracing

Changing level of detail with ray tracing, in DirectX 12 and Vulkan, C++ and Rust.

| About 4 million changed triangles per frame | Build time, slow frames |
|---|---|
| Classic structures | 18 to 28 ms |
| Cluster structures | 0.34 ms |

- The pass mark was under 3 ms. Classic structures only meet it up to about 0.5 million triangles.
- Rays run 20 to 45 % slower through cluster structures.
- DirectX 12 and Vulkan performed about the same, and so did C++ and Rust.
- The cluster path used NVIDIA's own library. Microsoft has a shared version in [preview](https://devblogs.microsoft.com/directx/clas-ptlas-preview/) for all RTX cards, Radeon RX 9000 and Intel Arc B. It needs Developer Mode and has no release date. The engine should use it once it is final, and keep the classic path for older cards.
- In Rust the NVIDIA declarations were written by hand (143 lines). Larger vendor libraries will cost more.

## 5. Lighting

Night city, 1,000 lights (200 moving), 200 cars. Times are for the graphics card.

| Method | 1080p | 1440p | 4K |
|---|---|---|---|
| Path traced (ReSTIR with bounce light) | 9.0 ms | 16.4 ms (18.1 in slow frames) | about 100 ms or more |
| Improved hybrid | 2.8 ms | 5.0 ms | about 22 ms |

- The hybrid table times are before its last quality change, which adds about 0.7 ms at 1440p.
- Against a reference image with bounce light, the improved hybrid scores as high as the path tracer or higher (higher is closer). The path tracer did not get the same improvements, so it has room to improve too.
- 4K figures were also inflated by graphics memory running short.
- Upscaling (DLSS, FSR, XeSS) is **not tested**.

View it: `spikes\05-lighting\view.cmd` (1 path traced, 2 old hybrid, 3 improved hybrid).

## 6. Streaming

2 km slice, 31 million detail triangles, flown at 100 m/s with uncached reads.

- Slow frames fell from about 108 per flight to 4 or 5 (over 33 ms). 99 % of frames take under 13 to 16 ms.
- No holes and no missing detail. About 2 GB of graphics memory.
- **The fix:** give each chunk's ray tracing structure its own buffer. Building into parts of one large buffer was 20 to 60 times slower. The cause is unknown.
- The remaining stalls also happen with the camera still, so streaming is probably not what causes them. The cause is not found.
- In the flights, 19 of 21 gaps between slow frames are 302 to 387 frames, about every 5 to 6 seconds, with a different step slow each time. That points to something periodic in the program or on the PC. Spike 9 never had one.
- Plain unbuffered reads and DirectStorage performed about the same.

## 7. Scripts and scene files

- Luau and Wasm both stopped every hostile script, and the host survived.
- Wasm ran about 30 times faster than Luau on batched work. Luau reloaded faster.
- Plain `git merge` never produced a wrong scene. The best text layout was sorted, spaced blocks (795 of 800 cases merged as expected). A field-level merge driver got 800 of 800.
- With several agents editing live, tracking changes per field gave the fewest retries and lost no updates.

## 8. Rasterising against ray tracing

Finding what the camera sees, on streamed chunks of 4 to 15 million triangles.

- At 1440p, ray tracing took 1.2 to 2.2 ms. Rasterising with occlusion culling took 0.3 to 0.7 ms.
- The pictures match except where surfaces overlap exactly (up to 5 % of pixels) and about 0.1 % wrongly culled in aerial views.
- No textures with cut-outs, no level of detail and no animation in this test.

## 9. Everything in one frame

The Tel Aviv slice with streaming, Jolt physics (1,200 crates), 700 walking people (200 skinned), 280 cars, 180 cyclists, 40,000 props, mesh shaders, hybrid lighting, sea and moving clouds. It now also has CC0 textures and models from Poly Haven (27 materials, 9 models, 526 placed), block-compressed textures streamed on demand, reflections, extra light bounces, bloom and automatic exposure.

| Run | Graphics card, typical / slowest 1 % | Frames over 16.6 ms |
|---|---|---|
| Day, 1440p | 13.8 / 15.0 ms | 0 of 900 |
| Sunset, 1440p | 15.0 / 16.5 ms | 4 of 900 |
| Night, 1440p | 15.1 / 20.3 ms | 203 of 900 |
| Night, 1080p | 9.8 / 11.1 ms | 0 of 900 |

- **This does not yet mean 60 fps.** The count uses the slower of processor and graphics card, but this program waits for the graphics card every frame. The real time per frame was 16.6 ms by day, 18.3 ms at sunset and 19.4 ms at night. The engine must run the two side by side, which is not tested.
- No frame took over 33 ms. About 1.8 GB of graphics memory, of which textures are under 200 MB.
- **This is still lighter than a real game:** low-polygon buildings, cars and people, no transparency, AI or audio.

**Upscaling** (our own temporal upscaler, measured before the materials were added):

| Output | Typical | Likeness to native at night |
|---|---|---|
| 4K from 1440p | 14.5 ms | 42 dB |
| 4K from 1080p | 10.1 ms | 39 dB |
| 1440p from 1080p | 9.5 ms | 42 dB |

- Measured on still pictures. Quality in motion is **not tested**.
- **Open fault:** native 4K took about 860 ms a frame. Running out of graphics memory was suspected, but the log shows 3.1 GB used of 7.2 GB available, so the cause is unknown.

View it: `spikes\09-combined\view.cmd` (1 night, 2 sunset, 3 midday, V changes viewpoint).

**Three visual fixes from outside feedback** (30 December 2026): the horizon line is gone (the sky and the far sea now fade into one colour), lit windows each have their own lamp colour and brightness, and water foams along the breakwaters (a strip of triangles added to the city data). Checked in still pictures, not in motion. Sunset flight: graphics card 14.7 ms, unchanged.

## 10. Against Unreal 5.9

The spike 9 street, exported mesh for mesh (1.5 million triangles, 75 materials, 211 lamps) into Unreal 5.9. 2560x1440, no upscaling on either side, graphics card time (`spikes/10-unreal/frame-times.txt`).

| Scene | Spike 9, typical / slowest 1 % | Unreal, typical / slowest 1 % |
|---|---|---|
| Day | 13.8 / 15.0 ms | 18.3 / 20.5 ms |
| Sunset | 15.0 / 16.5 ms | 26.2 / 29.0 ms |
| Night | 15.1 / 20.3 ms | 25.3 / 28.2 ms |

The pictures are close in day and sunset; Unreal is brighter and paler. Its night is much darker, possibly from my light or exposure settings.

This does **not** show that our renderer is faster:
- Unreal does more each frame: Lumen's several light bounces and reflections, and soft shadows from all 211 lamps.
- Unreal is normally run with upscaling, which was switched off.
- Spike 9 moves traffic, people, physics and streaming; the Unreal scene is still.
- Unreal ran at a new project's settings. No attempt was made to tune it.

## 11. Gap tests (30 December 2026)

Quick, one-question tests. Each is a single run on this PC, with no window.

### Saving (`crates/valkyrie-save`, the first engine crate)

A Rust port of Helix-Save: MessagePack, LZ4, HMAC-SHA256, one backup. Its files are not compatible with the .NET library's. 8 tests pass.

| World of | File | Serialise (game thread) | Write (background) | Load |
|---|---|---|---|---|
| 10,000 objects | 228 KB | 2.0 ms | 2.6 ms | 2.2 ms |
| 100,000 objects | 2.2 MB | 21 ms | 5.6 ms | 19 ms |

- Above about 70,000 objects, serialising takes longer than a frame at 60 fps, so large worlds need saves split by region or only what changed.
- 200 processes were killed while saving; every time the current file loaded. A power cut was not tested.

Changed from Helix (from reading its code, which was not run):

- A damaged save with no good backup is now an error. Helix's `LoadOrNew` returns an empty one, which the game can then save over the player's file.
- Only a file that still verifies becomes the backup. Helix can move a damaged file over the good backup.
- The repair tool can no longer turn a damaged save into an empty one marked as success.
- The kind of file is a name the game chooses, not the C# type's full name, so renaming a class does not orphan saves.
- The machine key is protected with Windows DPAPI instead of stored bare.


### Copying bodies between PhysX and the ECS (`spikes/15-ecs-physics`)

10,000 dynamic and 500 kinematic bodies, 8 physics threads.

| Per step, typical | Bodies falling | Bodies at rest |
|---|---|---|
| PhysX step itself | 8.3 ms | 0.3 ms |
| Copy every body, one call | 0.18 ms | 0.17 ms |
| Copy every body, one call each | 0.24 ms | 0.17 ms |
| Copy only moved bodies | 0.16 ms | 0.008 ms |
| Set 500 kinematic targets | 0.03 ms | 0.03 ms |

**Result: the boundary is not a cost.** Use PhysX's list of moved bodies. Reading on several threads gained little. Rows were fixed in this test; an engine must update the body-to-row map when entities move.

### Networking: restore and replay (`spikes/16-netcode`)

A server world and a client world in one process: two players, 300 loose boxes, 20 snapshots a second. When the client is more than 2 cm off, it restores positions and velocities and simulates the last frames again.

| Delay | Own player, 99th percentile | Other player, 99th percentile | Re-simulating, 99th percentile |
|---|---|---|---|
| 50 ms | under 0.1 cm | 33 cm | 1.4 ms |
| 100 ms | under 0.1 cm | 78 cm | 3.0 ms |
| 200 ms | 0.1 cm | 177 cm | 4.8 ms |

- **It works, although PhysX cannot save its contact caches.** Restoring with perfect input knowledge leaves the worst body 5 cm off (99th percentile). Without any correction it drifts 17 m.
- The other player's error comes from guessing their input, which no physics engine removes. The game must smooth it.
- Losing 10% of snapshots made little difference.
- 1,500 boxes: 5 ms to re-simulate and 109 KB/s uncompressed (33 KB/s with 300).
- Simplified: no real network, the client's input always reaches the server in time, no joints, and both sides run the same build on one machine.

### Character, camera and traversal (`spikes/17-character`)

PhysX's character controller, with gravity, jumping and the other moves written as engine code.

| Check | PhysX defaults | With two settings |
|---|---|---|
| Stops at a 60 cm ledge (step height 30 cm) | **climbs it** | stops |
| Rides a moving platform | **stays behind** | 5.97 of 6 m |
| Stairs, 30° and 60° slopes, jump, fall, thin wall at 70 m/s | pass | pass |

The settings: `PxCapsuleClimbingMode::eCONSTRAINED`, and a behaviour callback that returns `eCCT_CAN_RIDE_ON_OBJECT`.

- **Pushing** is ours to write. A push at the point of contact tips boxes over; push through the centre.
- **Loose bodies are outside the climbing limit:** a character still climbs a 60 cm crate that does not move away.
- **Camera:** a swept sphere never put the camera in a wall (10.6% of frames at a fixed distance) and costs about 1 µs.
- **Rope swing:** 3.40 s half period, as pendulum theory says; 9.85 m/s at the bottom (theory 9.90); stops at a thin wall.
- **Wall run:** 1.52 s and 10.6 m against 0.98 s and 6.9 m for a plain jump; jumps off and ends with the wall.
- **Ledge grab:** climbs 2 m and 3 m, refuses when there is no headroom, a 10 cm wall top, or 4 m.
- **Crowds, one thread:** 100 characters 0.3 ms; 1,000 characters 9 to 12 ms, or 5 to 6 ms if they pass through each other. Large crowds need a cheaper method.
- Far from the origin only stairs were checked: the same result 100 km out.

These are boxes and straight walls, without animation. Rope wrapping round corners, curved or moving walls and moving ledges were not tried.

### A fresh agent writes game code (`spikes/18-agent-test`)

One AI agent, new to the project, wrote an autopilot that drives a car, a motorcycle and a tank round waypoints, using only the vehicle module's public controls. It could read the module's source. It was then graded on courses it had not seen.

| Vehicle | 8 fixed courses | 400 random courses |
|---|---|---|
| Car | 8 | 400 |
| Motorcycle | 8 | 400 |
| Tank | 8 | 400 |

- It took 53 minutes, 17 builds and about 164,000 tokens, and changed no file it was told to leave alone.
- **What made it work was the fast check.** By its own account it ran the course program over 100,000 times to tune its numbers; my 1,224 graded runs took 14 seconds.
- In its own larger test the car failed 3 of about 2,950 courses by circling a waypoint.
- **Limits:** one agent, one task, one attempt, on flat ground with one grip value. No MCP, no scene editing and no pictures.

**What confused it in our module.** Checked in the code:

- Tanks ignore `handbrake`, and nothing says so.
- Negative `forward` means reverse, not brake.
- Nothing says that track 0 is the left one, or what the track ratios do.

Reported by the agent, not checked: the car turns wider than its wheelbase and steering angle suggest; braking is weaker in low gear; the motorcycle can spin and fall when braking at about 30 m/s; the presets give no turning radius, top speed or stopping distance.

**Fault found while setting this up:** a tank given all-zero input crashed the program. Fixed; the module's driving results are unchanged.

### Not tested

- **Agent tooling (MCP).** An agent has now written working code against one module (below), but the command interface is not built, and one task is not a success rate.
- **Animation, navigation, particles, audio, game UI.** Established libraries exist, so the risk to the design is low. Still unmeasured.

## Ten tasks for fresh agents (31 December 2026, M2-12)

`cargo xtask tasks --all`. Each agent is `claude -p` with `claude-sonnet-5-6`, in a folder holding
`valk.exe`, the guides, the reference and the task's files, with no engine source. It reaches the
engine over MCP and the command line. Checks the agent does not see decide success; one run each.

| Task | Result | Tool calls (failed) | Seconds | Tokens, all | of which written | USD |
|---|---|---|---|---|---|---|
| 01 find and fix the sinking entity | pass | 13 (6) | 25 | 148,810 | 2,103 | 0.13 |
| 02 raise the strong lamps | pass | 11 (2) | 25 | 155,674 | 2,696 | 0.09 |
| 03 merge two scenes, one conflict | pass | 15 (4) | 29 | 193,410 | 3,545 | 0.12 |
| 04 explain a failed replay | pass | 7 (3) | 17 | 139,961 | 1,294 | 0.09 |
| 05 why the plant dies | pass | 9 (3) | 19 | 133,454 | 1,957 | 0.09 |
| 06 write rules that catch exactly this | pass | 37 (15) | 62 | 262,288 | 9,028 | 0.20 |
| 07 add a grid of lamps | pass | 8 (1) | 21 | 132,042 | 2,486 | 0.14 |
| 08 park the car | pass | 12 (1) | 16 | 118,918 | 1,430 | 0.08 |
| 09 load the crate | pass | 12 (1) | 21 | 143,353 | 2,008 | 0.09 |
| 10 survey a world | pass | 8 (1) | 18 | 162,676 | 1,988 | 0.14 |

**10 of 10 passed**, none read outside its folder, none changed a file it was given. Most "failed
calls" are the agent program refusing a shell command, or `valk` exiting 1 for a broken rule, a
differing replay or a merge conflict.

**Confusion that was ours, and fixed:** asking for a whole component (`fields: ["Name"]`) was an
error (three agents); `--help` was an error; no guide showed the `.valk` format, and a bare ID was
answered with "put text in quotes"; a wrong field on `Name` was answered "`Name` has no fields".

**Task 11 (M3-10), same day:** a fresh agent made a car, a motorcycle and a tank and drove all three to their targets from the guides and reference alone: pass, 30 tool calls, 46 seconds, 0.30 USD. One run.

**What this does not show:** the tasks are small, minutes of work at most; one run each is not a
success rate; the same model family wrote the engine, its guides and the tasks; nothing is compared
with another engine. Tasks 01 to 06 ran before the fixes of the M2 review, 07 to 10 after.

## Rebuilding PhysX at a checkpoint (`spikes/19-rebuild`, M3-01)

2,001 bodies and 568 joints: 40 stacks of 20, 20 hanging chains, two welded walls hit by a ball,
500 sleeping boxes, falling debris and a car on four rays. At tick 300 (925 bodies asleep, 24 welds
broken) the scene was read into plain data: pose, speeds, asleep, time left until sleep, and which
joints are broken. PhysX 5.9.1 release library, TGS 8 and 1, enhanced determinism, 8 workers.

| Question | Result |
|---|---|
| 20 scenes rebuilt from one checkpoint, on 1 and 8 threads, 600 ticks | all identical at every tick |
| The same program run five times | identical, except timing |
| Rebuild; reading the state (medians of 20, five runs; PC not otherwise idle) | 4.5 ms; 0.1 ms |
| Rebuilt run against the run that went on | 1 mm after 1 tick, 7 mm after 10, 15 cm after 60, 4.2 m after 600 |
| The running scene rebuilds every 60 or every 300 ticks, then is replayed from its tick-600 checkpoint | identical for 1,200 ticks, also 8 threads against 1 |
| 40 stacks and welded walls after 1,800 ticks with 0, 5 or 29 rebuilds | top boxes within 2 mm in height; 91, 111 and 104 welds broken |

- **The design holds.** Branches from a checkpoint match each other, and a run that rebuilds at
  its checkpoints can be replayed from them exactly.
- **A rebuild is a change to the run, not a neutral reading of it.** Contacts and solver history
  are gone, so from there the run takes another course: nothing visible at first, metres later in
  a falling pile. So a replay must rebuild at the same ticks: a rebuild is recorded like any other
  change. Weld counts differ between the runs for the same reason.
- Rebuilding often delays sleep: at tick 1,800, 1,552 bodies slept with a rebuild every second,
  against 1,746 without.
- Not tested: character controllers (they keep state of their own), moving platforms, several
  areas, and the vehicle module of spike 14.

## What this changes in `idea.md`

- **Drop Vulkan, Linux, SteamOS and io_uring.** Windows 11 only.
- **Drop Luau.** One script runtime.
- **Keep rasterisation for primary visibility.** `idea.md` already plans a visibility buffer and mesh shaders, and the tests support it.
- **Make hybrid lighting a main path,** not only a fallback. Path tracing everywhere does not fit this card at high resolution.
- **Plan ray tracing structures for changing geometry from the start.** Cluster structures are needed, with a classic path for older hardware.
- **Keep gameplay physics on the processor** (agreed). It was deterministic there. The graphics card may only do visual effects that do not affect play, with a processor or no-effect fallback.
- **Shader language: HLSL** (agreed).
- **Keep scene data in a sorted text format.** It merged well in the test, which covered JSON, RON and our own layout, not OpenUSD.

## Outside feedback on the plan (30 December 2026)

A review of `idea.md` from another assistant, checked against these results.

**Answered by you:** games of all types, mainly open world; agents write the Rust game code directly; rendering is probably hybrid.

**Worth taking into the plan**

| Point | Note from our side |
|---|---|
| Physics on the CPU, GPU left for graphics | Already agreed |
| Headless first: boot, inspect, change and test the game with no window | In `idea.md` already; every spike ran this way |
| MCP or JSON-RPC interface over the ECS world | In `idea.md` already; still the least tested idea |
| Fixed physics time step, separate from drawing | Lets tests run faster than real time. How much faster depends on the scene: 5,000 bodies ran only about 2 times faster |
| Run physics tasks on the engine's own job system (a custom PhysX dispatcher) | Not tested. Avoids two sets of worker threads |
| Simple shapes and convex hulls for moving objects; triangle meshes for static world only | Standard practice; make it a rule for agent-generated content |
| Bindless resources (Shader Model 6.6 `ResourceDescriptorHeap`) | Spike 9 already works this way |
| Thin graphics layer, with Xbox needing Microsoft's GDK and its own DirectX 12 variant | Matches the one-layer decision |

**Not taken**

- **Moving PhysX to the GPU.** It needs NVIDIA's CUDA; the review withdraws it later.
- **The `physx-rs` crate.** Embark [archived it](https://github.com/EmbarkStudios/physx-rs) and it wraps PhysX 5.1, while these tests used 5.9.1. Keep our own thin C wrapper.
- **"PhysX TGS" as settled.** PhysX against Jolt is still open.
- **"Rust prevents crashes".** Only in safe Rust: the physics and graphics calls are unsafe code.

## ECS rules taken from how Unity does it (30 December 2026)

Unity's entity system (DOTS) uses its own stateless physics engine or Havok, partly because its PhysX integration works on GameObjects rather than entities. For our design:

1. The ECS owns the game state. Physics is a system that reads and writes components; an entity holds only a handle to its body.
2. PhysX and Jolt keep their own copy of the world, so each step copies data across. Copy only bodies that are awake. **Not yet measured.**
3. Scripts keep their state in components, not in the Wasm module's own memory, so that saves and rewind capture it.
4. Stateless physics makes rewind easy but stacks worse. We stay with PhysX, which is stateful and, as far as found, cannot save and restore its world. If rewind is needed later: restore positions and velocities, simulate the last few frames again, and let the server correct small differences.

## Gaps the plan must cover (30 December 2026)

**Systems no spike has touched:** character animation (blending, inverse kinematics), navigation and crowds, audio, terrain and vegetation, particle effects, game UI and text, input, localisation. (Saving and the basics of networking are now tested: section 11.)

**Tooling for agents.** A graphical editor matters less for agents than for designers, but agents still need:

- every action available from the command line and MCP;
- errors, logs and profiler results as structured data;
- windowless screenshots and automated play tests;
- asset import with automatic checks (scale, missing textures, triangle and memory limits);
- documentation and examples written for agents, because no model has seen this engine before;
- a source of art: free libraries, generators or an artist.

**Scripts must pass data in batches.** For 10,000 entities per tick (spike 7), Wasm took 0.023 ms with one batched call and 0.62 ms with a call per entity.

## Ideas to take into the plan (30 December 2026)

**From published Frostbite and Decima (Guerrilla) talks.** Based on search summaries of the talks, not on the full recordings.

- **Render graph** (Frostbite, GDC 2017): each render pass declares what it reads and writes; the engine orders the passes and reuses memory between them. It suits an 8 GB card, and agents can work on one pass at a time. Our plan does not mention one yet.
- **Placement from rules and maps** (Horizon Zero Dawn, GDC 2017): vegetation is placed while the game runs, from data, and the same input gives the same result. It fits "save the recipe, not the result".
- **Content database with a dependency graph** (Guerrilla tools talks): built to scale to millions of files and to package content the same way every time. Rebuild only what changed.
- **Streaming as a core system** (Guerrilla, "Streaming the World"): design asset loading and memory around it from the start.

**Building with 1 or many agents.**

- Fix the main interfaces first (entity world, render graph, physics world, script interface), then let agents work behind them in separate crates.
- Every change passes automated checks: compile, windowless tests, replay hashes, screenshot comparison and frame-time limits.
- Speed tests need an otherwise idle machine and graphics card, so they queue. Plan test hardware, not only agents.

**Moving from spikes to the engine** (from an outside review, 30 December 2026)

- Build the Rust DirectX 12 layer first, with clear ownership of graphics resources, then write the render passes on it. The C++ spike programs (05, 06, 08, 09) are reference, not code to port. Their HLSL shaders carry over.
- One physics backend in production, PhysX, behind one thin boundary. Jolt stays a reference in the spikes.
- Make the replay (determinism) and image comparisons automatic checks that every change must pass. Image checks need a machine with a graphics card and an agreed tolerance.

## Gaps found by reading a Unity 6 traversal prototype 

**Gaps it shows in our plan**

- **Character on foot.** Walking, jumping, slopes, ledges and wall running. No spike and no document mentions it. PhysX's character controller was tested afterwards: section 11.
- **Camera as a system.** First and third person, collision with walls, field of view, shake, and comfort settings against motion sickness.
- **Large worlds.** It moves everything back near the origin every 2 km, and each system that keeps a position must listen for the move. Better for us: the ECS keeps 64-bit world positions, drawing and physics work relative to a local origin (PhysX has `PxScene::shiftOrigin`). Not tested.
- **Fast movement.** It runs physics at 100 Hz for speeds of 70 m/s. The engine must let a game choose its physics rate and set gravity per body.
- **Scene queries from scripts.** It fires a fan of sphere casts plus line checks along the swing path. Ray, sweep and overlap queries need a batched script interface.
- **Effects a finished renderer has:** fog, motion blur and other post-processing. Motion vectors are also needed by upscalers, so put them in the visibility buffer resolve early.

**Ideas to take**

- Game maths as pure functions over plain data, tested without a scene. It suits agents, who cannot feel a game but can run tests.
- Tuning values in data files with allowed ranges, changed while the game runs.
- Sound driven by the same numbers as the simulation: speed, rope tension, distance to walls.
- One build command that checks for missing shaders and assets and fails loudly.
- Streaming in rings (collision near, detail further, silhouettes far), changing a chunk's level in place instead of rebuilding it. Their rebuild is a listed weak point.
- Generate the agent documentation from the code. Their hand-written `AGENTS.md` already disagrees with the code about the camera's folder and how input is set up.

**A second test game.** Spike 9 tests driving. This game would test the character, the camera, fast streaming, large coordinates and audio. Decided: no second game for now; its swinging, wall running and ledge grabbing were added to the character test (section 11).

## Ideas from Simulator-test-main 

**Take into the plan**

- **Agents propose commands; the engine decides.** A command carries no actor. The engine knows who sent it, checks permission, queues it, applies it at the start of a tick and returns a result by request number. Accepted does not mean done. The same command stream can serve agents, players over the network and replays.
- **Bind identity to the connection.** The adapter's HTTP bridge takes the actor from the address (`/v1/actors/{id}`), so any client can act as any actor, which undoes the engine's own rule.
- **Require a token by default**, or use a pipe instead of a port. The bridge's token is empty unless set.
- **Whole-number ticks are the clock.** Systems run at their own periods, catching up is capped, and dropped time is counted.
- **Own the random generator** (xoshiro256** seeded by SplitMix64, one named stream per system) and write its name into saves and replays.
- **Readers see published copies** of state, updated only on change, not the live world.
- **Errors as data.** The engine prints a failing system's error and carries on; agents need to query it.
- **A record for every test run:** configuration, seed, commit, hardware, values with units, warnings. Compare several runs, not one: our timings varied by up to 30% between runs.
- **Few crates,** with the core depending on nothing outside it (its modular monolith), split further when compile time or size calls for it.

**Positions.** Tron2 uses a 64-bit sector plus a 64-bit offset. Decided: plain 64-bit positions by default, sectors as an option for space games (next section).

**Physics and maths.** Nothing replaces PhysX: `SimplePhysics` moves points in straight lines and circles, and the simulator's models are research toys (cosmology, chemistry, life). The one reusable algorithm is Barnes-Hut gravity between many bodies, only for a space game.

## Is PhysX enough for the games we want? 

**Accuracy.** Enough for games, not for engineering. In our tests: free fall and sliding within 0.8%, bounce 0.3%, pendulum period 0.05%. The weak spots are joints under big impacts and very unequal masses.

| Game | Covered by PhysX and our code | Still ours to write or test |
|---|---|---|
| Open world (GTA-like) | Vehicles, walking and climbing, breakable buildings, ragdolls, shifting the origin | Water, boats and aircraft, cloth; steadier ragdolls; streaming bodies in and out |
| Physics puzzles (Half-Life 2) | Stacks, ropes, hinges, gears, triggers, conveyors (contact changes) | Water and floating, pulleys, the gravity gun |
| Racing | Our vehicle module, fast-body collision | High speed over track-mesh seams and kerbs (untested) |
| Large battles (Battlefield) | Ray casts, breakable welds, terrain height fields, restore-and-replay | Ballistics, explosions, many buildings breaking at once |

**What Jolt had that PhysX on the processor does not**

- **Cloth and soft bodies:** GPU only in PhysX. Jolt's cloth failed our test anyway (section 2), so this is ours to write either way.
- **Buoyancy** helper: ours to write.
- **Pulley and path joints:** custom constraints if a game needs them.
- **Ragdoll skeleton mapping:** comes with our animation system.
- **64-bit positions:** we keep them in the ECS and shift PhysX's origin.
- **Vehicles:** done, `spikes/14-vehicle-module`.

**To improve**

- **Ragdolls stretched 5 to 12 cm** in the truck crash, against 2 to 4 cm with Jolt. Try PhysX articulations, or more iterations for ragdolls only. Untested.
- **Raise iterations per body** for the few that need it instead of for all.

**Gravity.** Worth having as engine code: gravity fields (planets, loops, low-gravity rooms), by switching off scene gravity per body and applying our own force. The vehicle module already takes gravity per vehicle, and PhysX's character controller can change its up direction (not tested). Attraction between many bodies (Barnes-Hut) is only for a space game.

**Large worlds (decided).** Plain 64-bit positions by default: about 1 mm precision out to Neptune's distance. Sectors, as in Tron2, are an option for games that travel between stars.

**Precision (decided).**

| What | Precision | Why |
|---|---|---|
| World positions in the ECS and saves | 64-bit | Precise across large maps and solar systems |
| Physics | 32-bit, relative to a nearby origin | PhysX only works in 32-bit |
| Rendering | 32-bit, relative to the camera | Consumer graphics cards are many times slower at 64-bit |
| Velocities, rotations, meshes, animation | 32-bit | Small or local values |

- At 4 km from the origin, 32-bit is precise to about 0.5 mm, so shifting the origin every few kilometres is enough.
- **Physics is one or more areas, each a PhysX scene with its own origin,** designed in from the start. One origin cannot suit a server whose players are 50 km apart. Unreal does not need this because its physics is 64-bit throughout.
- Shifting the origin (`PxScene::shiftOrigin`), moving bodies between areas and having two areas touch are **not tested**.

**From later feedback, checked**

- PhysX 5.9.1 has no joint projection flag, so it cannot be used to tighten ragdolls.
- Raising iterations for some bodies raises them for every body in contact with them.
- Floating: sample the wave height at 4 to 8 points on a hull and push up at each. Not built.
- Unreal's physics computes in 64-bit (`Chaos/Real.h`); keeping PhysX in 32-bit around a shifted origin is our own choice, not Unreal's pattern.

## PhysX on the engine's thread pool (`spikes/20-dispatcher`, M3-02, 31 December 2026)

The 5,000-body arena of spike 2, 1,800 ticks, five runs of each, one at a time, on a PC using under half a core beforehand. `gw` is milliseconds of other work per tick and thread. Medians of the five runs, in milliseconds.

| Threads | gw | Who runs PhysX's tasks | Step: typical / slowest 1% | Tick: typical / slowest 1% | Busy cores |
|---|---|---|---|---|---|
| 8 | 0 | PhysX, sleeping | 7.21 / 12.71 | 7.21 / 12.71 | 5.6 |
| 8 | 0 | PhysX, yielding | 8.30 / 10.08 | 8.30 / 10.08 | 8.0 |
| 8 | 0 | engine pool, stepping thread waits | **7.04 / 10.07** | 7.04 / 10.07 | 5.6 |
| 8 | 0 | engine pool, stepping thread helps | 8.22 / 10.77 | 8.22 / 10.77 | 5.8 |
| 8 | 2 | PhysX, sleeping | 7.76 / 14.20 | 7.80 / 14.24 | 7.6 |
| 8 | 2 | PhysX, yielding | 8.50 / 10.63 | 8.55 / 10.68 | 10.0 |
| 8 | 2 | engine pool, stepping thread waits | 9.01 / 12.16 | 9.04 / 12.22 | 6.0 |
| 8 | 2 | engine pool, stepping thread helps | 9.69 / 12.65 | 9.72 / 12.68 | 6.2 |
| 16 | 0 | PhysX, sleeping | 8.53 / 73.26 | 8.53 / 73.26 | 8.0 |
| 16 | 0 | PhysX, yielding | 7.05 / 10.71 | 7.05 / 10.71 | 15.9 |
| 16 | 0 | engine pool, stepping thread waits | 7.22 / 13.21 | 7.22 / 13.22 | 10.0 |
| 16 | 2 | PhysX, sleeping | 7.78 / 52.69 | 7.86 / 52.78 | 12.2 |
| 16 | 2 | PhysX, yielding | 7.35 / 10.85 | 7.44 / 10.92 | 18.0 |
| 16 | 2 | engine pool, stepping thread waits | 9.21 / 15.07 | 9.28 / 15.14 | 11.5 |

- All 80 runs ended in the same hash, so the dispatcher changes no result.
- **Chosen: the engine's pool.** The stepping thread waits when it is outside the pool and helps when it is one of its threads. The slowest 1% is 10.1 to 12.2 ms on 8 threads (the target was under 16), there is one set of threads instead of two, and it has no 50 to 70 ms steps at 16 threads.
- **It costs time when other work fills the pool:** 9.0 ms typical against 7.8 with PhysX's own sleeping threads at 8 threads and 2 ms of other work. Yielding workers are faster there, at 10 busy cores.
- The other work is made up (a spin per thread), not real game code.

## Physics in the engine (31 December 2026, M3)

Measured with `cargo xtask bench pile` and one-off timing on the Ryzen 9 5900X, 8 threads, with other programs using about 1.4 cores. **Not an idle PC, so none of these is a reference.**

| What | Result | Target |
|---|---|---|
| 5,000 bodies, physics per tick | 8.15 ms at best, 9.5 ms under load; PhysX's own step 7.5 to 8.8 ms | 7.8 ms |
| Copying 10,000 moving bodies | about 1.06 ms | 0.3 ms |
| 10,000 rays | 35 ms, one thread | none |
| 100 / 1,000 walking characters | 0.8 / 17.6 ms | none |
| Origin shift, 5,000 sleeping bodies | slowest tick 1.3 ms | under 16.6 ms |
| Building of spike 13, untouched / after the crash at rest | 0.51 / 0.55 ms per tick (five runs, processor about 19% busy) | "nothing measurable" |
| 36,000 ticks of building, truck, vehicles and people, 1 and 8 threads | same hash at every tick | same |

**Found on the way:**

- **PhysX's controller managers are not thread safe.** `PxCreateControllerManager` and `release` keep every manager of the process in one unlocked array, so two worlds with characters crashed with an access violation (10 runs in 300 of the character tests). Locked in the shim.
- **A welded structure that starts awake breaks welds in its first ticks** as it takes up its own weight: 65 of the welds of spike 2's building, at 60 kN. The spike did not let welds break for the first 2 s, so its "0 broken early" did not cover this. Buildings held still until hit are not affected.
- **Copying only what changed matters.** Reading the whole World every tick cost 1.8 ms for an untouched building of 1,024 pieces; asking the ECS which pages changed costs 0.3 ms.
- **PhysX crashes on a ragdoll without links.** Adding an articulation whose root could not be made is an access violation. The shim releases it instead.
- **A physics world rebuilt from components exposed three differences** that the replay tests had not: characters were only made in the step, so a query before it missed them; a command putting a body back exactly where it was before a tick was ignored; and removing the last `PhysicsArea` left its bodies in the old scene.
- **PhysX in release accepts absurd values without a word** (a speed of 3e38 m/s is dropped). Cooking failures are reported.

## Game code in the engine (`crates/valkyrie-script`, M4, 31 December 2026)

Ryzen 9 5900X, processor 12 to 24% busy, so not fully idle. Release build.

**Stopping a script.** One call over 10,000 entities (273 KiB in), a fresh instance, typical of 400, five runs: no limit 382 to 394 µs, fuel 453 to 474 µs, epochs (a clock thread) 444 to 483 µs. Fuel costs what a clock costs and stops at the same point every run, so the engine uses fuel. A tight endless loop runs 20 million instructions in 5 ms.

**What a system costs in the engine**, typical of 600 ticks, three runs. These are rough: three runs, no slowest 1% and a PC not idle do not meet our rule for a speed claim.

| | 8 threads | 1 thread | Target |
|---|---|---|---|
| A system with no entities | 0.17 to 0.22 ms | 0.045 ms | |
| One column read, one written, 10,000 entities | 0.67 ms | 0.55 ms | 0.1 ms (M4-04) |

**The target is not met.** Making and dropping a fresh instance is most of an empty call, and on eight threads the calls slow each other down, probably in Windows's memory calls. Wasmtime's pool of instances and a smaller memory reservation did not help (the pool was slower). In an instance kept from the last call, the same work took 130 to 200 µs for a system with 20 bytes an entity. Meeting 0.1 ms needs instances that are kept and reset between calls, which changes the boundary and needs care so that nothing is carried over. Not built.

**Later the same day: writing the results back was a quarter of the call.** A component that the game itself declares is stored by the engine as rows of bytes, and every row written was turned into a value to see that it was one, with an allocation for each array. Only booleans can be anything but a value, so numbers are now copied, and a component of one field in one block. Five runs of each build, one after the other, 8 threads, processor 2% busy at the start:

| 10,000 entities, one column read, one written | Before | After |
|---|---|---|
| Typical (median of five runs) | 0.58 ms | 0.43 ms |
| Slowest 1% | 0.84 ms | 0.61 ms |

The empty system stayed at 0.12 to 0.14 ms. One thread was not measured again. Timers around each step (one run, so only a guide) gave about 230 µs for the game code itself, which includes the first touch of its new memory, 140 µs to make and drop the instance, 70 µs to copy the data in and 55 µs to build the input and read the answer. So a kept instance would take the empty part down, but the data still has to cross, and 0.1 ms is not in reach of this boundary.

## Processor and graphics card side by side (M5-06, 31 December 2026)

A game with 10,000 moving boxes, drawn at 2560x1440 without a window on the RTX 2070 SUPER (driver 610.88), with chosen loads added to each side (`crates/valkyrie-engine/examples/pacing.rs`). Five runs of six seconds each, median run; other programs held 5.6 GB of the card's memory.

| Tick cost | All the card's work | Frame to frame | Slowest 1% | Press to picture | Slowest 1% |
|---|---|---|---|---|---|
| 12 ms | 14.5 ms | 14.5 ms | 15.9 ms | 87 ms | 101 ms |
| 12 ms | 6.3 ms | 6.5 ms | 7.8 ms | 59 ms | 71 ms |
| 4 ms | 16.5 ms | 16.5 ms | 17.7 ms | 83 ms | 100 ms |
| 25 ms | 10.3 ms | 10.4 ms | 11.8 ms | 114 ms | 159 ms |
| 1 ms | 3.3 ms | 3.5 ms | 5.1 ms | 40 ms | 49 ms |

- **The two sides overlap.** A frame takes what the card's work takes, about 0.2 ms more, whatever a tick costs.
- **A tick longer than 16.7 ms slows the game, not the picture:** at 25 ms about 2.7 of 8 seconds were given up.
- **The delay is much more than the "about a frame" the plan assumed.** It is the wait for the next tick, the tick itself, a picture drawn one tick plus the slowest recent tick behind, and two frames queued on the card. Not tried: one frame queued, or blending less far behind.
- "Picture" means the card has finished it. A window and a screen add more, and were not measured.

## The whole frame on spike 9's city (M6-10, 1 January 2027)

`cargo xtask bench frame`: five runs, each flying 600 frames a view after 120 to settle, on the
Ryzen 9 5900X and RTX 2070 SUPER, with no busy-PC warning. Times are the middle value of the runs, in
ms. "Card" is the sum of the passes; "frame" is from one frame to the next, not paced to 60 a second
and with no window.

| View | Card, 1080p to 1440p | Slowest 1% | Frame | Card, native 1440p | Spike 9, native |
|---|---|---|---|---|---|
| Day | 7.6 | 8.6 | 8.3 | 11.5 | 13.8 |
| Sunset | 8.0 | 8.8 | 8.5 | 11.4 | 15.0 |
| Night | 9.6 | 10.9 | 10.2 | 14.3 | 15.1 |
| Roofs at night | 9.2 | 10.3 | 9.7 | 13.4 | - |
| Trees with cut-out leaves | 6.3 | 8.3 | 7.0 | 9.8 | - |
| Heavy night: cut-outs, 80 glass panes, 400 lamps in 200 m | 12.6 | 15.6 | 13.3 | 20.6 | - |

- **Within the limits:** at the default setting the card takes at most 12.6 ms of 13, its slowest 1%
  at most 15.6 of 16.6, and graphics memory is 1.2 GB of 6.
- **The heavy night misses M6-09's 11 ms.** Lamp light takes 3.2 ms of it and the glass 2.8. In the
  glass, taken apart in single runs: its lamps about 0.8 ms, its reflections 0.6, the layers behind
  the first 0.8.
- **Glass was lit by the wrong lamps.** It took the first 16 of a place's list and sent a ray to each.
  It now adds up all of them and sends rays to the 4 strongest, at the same cost.
- **Not the same frame as spike 9's, so "faster" is not shown.** The engine draws less: no procedural
  windows, road markings or lit windows (walls have a window texture), cars and people are plain
  boxes, no skinning or physics, simpler trees, nothing streamed. The spike paced itself to 60 frames a
  second, which can lower the card's clock.
- **The processor limited the frame, and no longer does.** Preparing a frame of this city, about
  45,000 instances, took 9 to 12 ms. It takes about 6 now, 3 in the view with trees: the instance
  list is no longer copied when nothing is drawn over it (2.7 ms), and the instances are worked out in
  pieces on the engine's thread pool. No tick, physics or game code ran beside it.
- The card's own times rose by up to 0.6 ms with that change, every pass alike, for the same work.
  Probably its clock, now that it no longer idles between frames; not proven.
- The largest pass is direct light: 1.5 ms by day and 3.3 ms at night at native 1440p.
- A first, single run was disturbed by other work on the PC: its first five views came out up to
  twice as slow. Only idle runs count.

## Still unknown

1. **Agent success rate on real work.** The main selling point. Ten fresh agents passed ten small tasks (M2-12, above); repeated runs, larger tasks and writing game code are still to do.
2. AMD, Intel and Snapdragon hardware.
3. Upscaling quality in motion, and DLSS, FSR or XeSS.
4. Level of detail for rasterised geometry, transparency and animation.
5. Audio, networking over a real connection, navigation, animation, tools and the content pipeline.
6. The source of the last streaming stalls.

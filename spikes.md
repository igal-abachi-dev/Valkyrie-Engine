# Spike results

Written 30 December 2026. Test machine: Ryzen 9 5900X, RTX 2070 SUPER 8 GB, 32 GB RAM, Windows 11, NVMe drive. Code is in `spikes/`, one folder per test.

**Not tested anywhere:** AMD graphics cards, Intel processors, Intel graphics and Snapdragon.

## Summary

| # | Question | Answer | Verdict |
|---|---|---|---|
| 1 | Use Bevy or our own core? | Both are fast enough. Full Bevy rebuilds too slowly | Own core or trimmed Bevy pass |
| 2 | Is physics deterministic? | Yes, in all three engines | Pass on AMD; Intel untested |
| 3 | Can we snapshot and replay? | Yes, exactly, 20 branches | Pass |
| 4 | Can ray tracing keep up with changing geometry? | Yes, with cluster structures | Pass on NVIDIA; AMD untested |
| 5 | Does a lit night city fit 16.6 ms? | Yes at 1080p; at 1440p with the hybrid | Pass with hybrid |
| 6 | Can we stream at 100 m/s? | Yes, but 4 or 5 stalls per flight | Not yet a strict pass |
| 7 | Can scripts be sandboxed and scenes merged? | Yes | Pass |
| 8 | Rasterise or ray trace what the camera sees? | Rasterise | Extra test |
| 9 | Does it all fit in one frame? | By day at 1440p; night has slower frames above 16.6 ms | Extra test |
| 10 | How do we compare with Unreal 5.9? | Not measured yet | In progress |

## Proposed decisions

These are recommendations for the plan, not yet agreed unless marked.

| Choice | Proposal | Status |
|---|---|---|
| Platform | Windows 11 and later only | Agreed |
| Scripts | Rust compiled to Wasm, no Luau | Agreed |
| Graphics API | DirectX 12 Ultimate only, no Vulkan | Proposed |
| Engine language | Rust, with one small C++ library for vendor code and Jolt | Proposed |
| Primary visibility | Mesh shaders and a visibility buffer | Proposed |
| Lighting | Hybrid as the default, path tracing as a higher setting | Proposed |
| Output | Render at 1080p to 1440p, upscale to 4K, native as a setting | Agreed |
| Frame rate | 30 fps minimum, 60 or more preferred | Agreed |
| Physics | Rapier, with contacts at 60 Hz and 8 solver iterations | Proposed |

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

| Setting | Stack sag | Heavy load sink | Welds broken before the hit (of 1,276) | Time per step |
|---|---|---|---|---|
| Default (4 iterations) | 10.6 cm | 3.5 cm | 48 | 4.9 ms |
| **60 Hz, 8 iterations** | 2.8 cm | 1.4 cm | 13 | 6.6 ms |
| 120 Hz, 8 iterations | 0.8 cm | 0.9 cm | 1,175: the wall collapses by itself | 6.7 ms |
| Jolt tuned | 0.4 cm | 0.2 cm | 0 | 21.9 ms |

- The times in this table are a second, later run. Box3D took 3.7 ms in it.
- At 60 Hz and 8 iterations, replay stayed exact (20 of 20) and 1 and 16 threads gave the same result.
- Very stiff contacts break welded structures, so stiffness cannot be raised freely.

**Features Jolt has and Rapier lacks** (from both source trees):

- Full vehicle simulation (engine, gearbox, differential, tracks, motorcycles). Rapier has a simple ray-cast vehicle.
- Gear, pulley, rack and path joints, and a buoyancy helper.
- Skeleton mapping for ragdolls.
- Queries and background loading while the simulation steps. Rapier's step takes exclusive access to the world.
- Double-precision positions with single-precision math. Rapier's 64-bit version is double throughout.

**Project health** (30 December 2026): Rapier is Apache-2.0, 6,600 stars, 103 open and 402 closed issues. Jolt is MIT, 13,900 stars, 9 open and 509 closed issues, and ships in Horizon Forbidden West and Death Stranding 2. Each depends mainly on one author. Rapier's soft bodies arrived in September 2026, and 0.36 cannot load older snapshots.

**PhysX 5 comparison: still to do.** It is a reference point only; its GPU acceleration works only on NVIDIA.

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
- The cluster path used NVIDIA's own library. DirectX has a cross-vendor version in preview; the engine should move to it when final and keep the classic path for older cards.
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

- No frame took over 33 ms. About 1.8 GB of graphics memory, of which textures are under 200 MB.
- **This is still lighter than a real game:** low-polygon buildings, cars and people, no transparency, AI or audio.

**Upscaling** (our own temporal upscaler, measured before the materials were added):

| Output | Typical | Likeness to native at night |
|---|---|---|
| 4K from 1440p | 14.5 ms | 42 dB |
| 4K from 1080p | 10.1 ms | 39 dB |
| 1440p from 1080p | 9.5 ms | 42 dB |

- Measured on still pictures. Quality in motion is **not tested**.
- **Open fault:** native 4K took about 860 ms a frame. Running out of graphics memory is the suspected cause, unconfirmed.

View it: `spikes\09-combined\view.cmd` (1 night, 2 sunset, 3 midday, V changes viewpoint).

## What this changes in `idea.md`

- **Drop Vulkan, Linux, SteamOS and io_uring.** Windows 11 only.
- **Drop Luau.** One script runtime.
- **Keep rasterisation for primary visibility.** `idea.md` already plans a visibility buffer and mesh shaders, and the tests support it.
- **Make hybrid lighting a main path,** not only a fallback. Path tracing everywhere does not fit this card at high resolution.
- **Plan ray tracing structures for changing geometry from the start.** Cluster structures are needed, with a classic path for older hardware.
- **Keep gameplay physics on the processor.** It was deterministic there.
- **Shader language is still open.** The DirectX tests used HLSL; only the Vulkan geometry test used Slang.
- **Keep scene data in a sorted text format.** It merged well in the test, which covered JSON, RON and our own layout, not OpenUSD.

## Still unknown

1. **Agent success rate.** The main selling point, and nothing tests it yet: give an AI agent real tasks through MCP and count what it completes.
2. AMD, Intel and Snapdragon hardware.
3. Upscaling quality in motion, and DLSS, FSR or XeSS.
4. Level of detail for rasterised geometry, transparency and animation.
5. Audio, networking, navigation, tools and the content pipeline.
6. The source of the last streaming stalls.

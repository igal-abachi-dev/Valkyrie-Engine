---
name: graphics
description: Rules, traps and time budgets for DirectX 12, render passes, HLSL shaders and ray tracing in this engine. Use when writing, changing or debugging anything that draws, or when a picture is wrong or slow.
---

# Graphics in this engine

DirectX 12 Ultimate, Shader Model 6.6, HLSL. Only `valkyrie-gpu` calls DirectX. The pass list and its times are in `PLAN.md` section 4.8; the prototype is `spikes/09-combined` (`combined.hlsl` carries over, `main.cpp` does not).

## Rules

- A pass states what it reads and writes. The render graph places barriers and reuses memory. No pass places its own barrier.
- Resources are reached by index. Memory is freed only after the card has finished with it.
- Materials are data for a few fixed shaders. Nothing compiles during play.
- Processor and graphics card work side by side. Never wait for the card inside a frame.
- The debug layer reports nothing. A message is a failed test.
- Structures shared with HLSL are written once and generated for the other side.

## Traps

- **One buffer per ray tracing structure.** Packing several into one large buffer built 20 to 60 times slower.
- **Filter only the share of light that gets through,** not the lit colour, or textures and edges blur.
- **A lamp post must not block its own lamp.** Leave it out of that ray's mask.
- **Something newly visible has no history.** Stretch this frame smoothly instead of showing blocks or trails.
- **Two surfaces in the same place flicker.** Draw one of them.
- **Rows of a copied texture** must be aligned to 256 bytes.
- **Motion vectors** come from the visibility buffer from the start; upscaling and motion blur need them.
- **Clusters for ray tracing** are a Microsoft preview that needs Developer Mode. Do not ship on it.

## Order in which to save time

1. Draw fewer pixels and upscale.
2. A fixed number of light samples at half size.
3. Lighting on the compute queue, next to other work.

Measure each alone, look at the picture, and write down what it saved and what it cost. See the `measure-speed` skill.

## When the picture is wrong

1. Look at the parts: depth, normal, object, motion, light without texture.
2. Compare with a path traced or native picture of the same tick.
3. Freeze the camera, then the time, then the random pattern. What stops the fault tells you where it is.
4. Switch passes off from the last to the first.

Judge moving things in motion. Our upscaling was only ever judged on still pictures, so that is not proof.

## Limits

At the default setting: 13 ms typical, 16.6 ms for the slowest 1%, 6 GB of memory. Say which pass grew.

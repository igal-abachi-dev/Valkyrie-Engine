---
name: physx
description: PhysX 5.9.1 settings and traps measured in our spikes. Use when writing, changing or debugging physics, vehicles, characters, joints, breakable buildings or the C++ layer around PhysX.
---

# PhysX in this engine

Processor only. Tag `110.3-omni-and-physx-5.9.1`. Only `valkyrie-physics` touches it, through a thin C interface. The full record is `spikes.md` section 2.

## Settings

| Setting | Value | Without it |
|---|---|---|
| Solver | TGS, 8 position and 1 velocity iterations | The default solver lets a stack of 20 boxes fall over |
| `eENABLE_ENHANCED_DETERMINISM` | on | Every replay we tested had it on |
| Continuous collision | `eENABLE_CCD` on the scene, `eDETECT_CCD_CONTACT` in the filter, and on each body while it is faster than 10 m/s | Fast balls pass through walls |
| `setMaxDepenetrationVelocity` | 5 m/s | A car hitting a wall is thrown back at 15 m/s. At 3 m/s heavy loads sink 7 cm |
| `eENABLE_ACTIVE_ACTORS` | on | You would have to copy every body, not only those that moved |
| Workers | the engine's pool, through our own `PxCpuDispatcher`; the stepping thread sleeps outside the pool and helps inside it | PhysX's own sleeping workers took 50 to 70 ms in the slowest 1% on 16 threads |
| Build | Clang, AVX2, C++17, `-ffp-contract=off` | Newer C++ standards reject some PhysX code; contraction can change results |

## Traps

- **Joined bodies do not collide by default.** Set `PxConstraintFlag::eCOLLISION_ENABLED` for welded pieces.
- **A ragdoll without links** crashes `addArticulation`. Release it instead.
- **Capsules lie along x.** Rotate the shape for an upright one.
- **A cylinder (`PxConvexCore`) swept against a triangle mesh finds it only now and then.** Against triangles, sweep a prism
  (`vp_cast_wheel`), take the triangle's normal when the prism's is within one of its sides, and take the middle of the line
  it touches along.
- **Characters** need `PxCapsuleClimbingMode::eCONSTRAINED`, or they climb a 60 cm ledge. They need a behaviour callback returning `eCCT_CAN_RIDE_ON_OBJECT`, or moving platforms leave them behind.
- **Pushing:** push loose objects through their centre, or they tip over.
- **Crowds:** 1,000 character controllers took 9 to 12 ms. Use something cheaper.
- **Controller managers are not thread safe.** PhysX keeps them all in one unlocked list, so making or releasing one crashed (access violation) when two worlds in a process did it at once. The shim locks both calls.
- **No joint projection** in 5.9.1. For ragdolls try articulations. Joints stretched 5 to 12 cm in the truck crash.
- **Raising iterations** for one body raises them for everything it touches.
- **`shiftOrigin`** is documented as expensive, and character controllers must be told about it.
- **No save of a running scene.** Rebuild from components. See the `find-nondeterminism` skill.
- **Cloth and soft bodies** need an NVIDIA card, so we do not use them.
- **Hold buildings still** (kinematic) until something hits them. That costs a third to a tenth of simulating them.
- **Triangle meshes** only for the fixed world. Moving things use boxes, spheres, capsules and convex hulls.

These did not help the car thrown back by the wall: gravity every iteration, stabilisation, bounce threshold, zero velocity iterations.

## Vehicles

Our own module, not PhysX's. It follows Jolt's model, so keep `LICENSE-JOLT` with it. Test every preset with the default input **and** with every field zero: the default sets both tracks to 1 and hides faults.

## Check after a change

Stack of 20 sags about 1.3 cm; 100:1 load sinks about 0.6 cm; pendulum period within 0.05%; no ball from 30 to 300 m/s passes a 10 cm wall; the 660-brick wall loses no weld before it is hit; same hash on 1 and 8 threads.

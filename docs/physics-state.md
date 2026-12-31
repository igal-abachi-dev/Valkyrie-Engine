# What physics is rebuilt from

PhysX cannot save a running simulation, so at a checkpoint it is thrown away and built again from the World, in the run that goes on as in its branches (`PLAN.md` section 4.5). This lists every value that goes into building it. For review with the physics interface (M3-03).

## Kept in components

| For | Components |
|---|---|
| A body's place and size | `Transform`, or `GlobalTransform` when it has a `Parent` |
| Its shape | `BoxShape`, `SphereShape`, `CapsuleShape`, `HullShape`, `MeshShape`, `HeightFieldShape`. Hull points, mesh triangles and heights are lists in the World's stores |
| How it moves | `RigidBody`, `MassProperties`, `Velocity`, `Sleep`, `Impulse` (used and cleared in the step) |
| What it touches | `Surface`, `CollisionLayers`, `Trigger` |
| Joints and ragdolls | `Joint` (with its `broken` flag), `HingeJoint`, `SliderJoint`, `BallJoint`, `DistanceJoint`, `Ragdoll` |
| Areas and gravity | `PhysicsArea`, `GravityArea` |
| Characters | `Character`, `CharacterControl`, `CharacterState`, `CharacterMotion`, `Transform` |
| Moves | `RopeSwing`, `WallRun`, `LedgeGrab` |
| Vehicles | `Vehicle`, `VehicleEngine`, `Gearbox`, `Differentials`, `AntiRollBars`, `LeanControl`, `Tracks`, `Wheel`, `VehicleInput`, `VehicleState`, `WheelState` |
| Buildings | `Breakable`, `Piece` |

## Worked out again, the same way each time

| Value | How |
|---|---|
| The order bodies and joints are made in | By `StableId` |
| Each area's origin | From where the first body in it, or what it follows, is now |
| Which bodies share a ragdoll, and its root | From the joints |
| Vehicle forces and wheel casts | Code, registered by name |

## Lost at a rebuild

These live only in PhysX. A rebuild loses them in every run that rebuilds, so the runs still match each other. They are why a rebuilt run need not match one that never rebuilt.

- Contact caches and the solver's warm start.
- What a character controller remembers between moves, such as what it stands on.
- The velocity PhysX works out for a kinematic body from where it is told to go.

## Not covered by a test of its own

The determinism tests compare whole worlds, after a rebuild, tick by tick. No test checks each row of the first table by itself: a component added later and not copied would show only if a test uses it.

---
name: find-nondeterminism
description: Find out why two runs that should match do not. Use when a state hash or replay differs, a test passes only sometimes, results change with the number of threads, or branches from one checkpoint drift apart.
---

# Find why two runs differ

Do not raise a tolerance and do not rerun until it passes. A difference is a fault with one cause.

## 1. Make it small

Find the shortest run that still differs: fewer ticks, fewer entities, fewer systems. Keep the seed and the commands.

## 2. Narrow it down with pairs of runs

| Compare | If they differ, look for |
|---|---|
| 1 thread with 1 thread | Clock, unseeded random numbers, walking a `HashMap`, memory addresses, uninitialised memory, something left over from the last run |
| 1 thread with 8 threads | Results gathered in the order threads finish, a shared running total, two systems without a stated order |
| Whole run with a run continued from a snapshot | State outside components, different creation order, PhysX's hidden contact data |
| Two compilers or build settings | Fused multiply-add, fast-math, undefined behaviour in C++ |
| Two PCs | Sine, cosine and similar functions from the system library, which may use a different version per processor; code that chooses by processor type |
| Engine with Wasm | A different maths library on each side, unusual NaN values |

## 3. Find the first difference

1. Hash every tick and find the first tick that differs.
2. Hash per component and find the first component, then the entity and field.
3. List the systems that wrote that component in that tick. Switch them off one at a time.

The first difference matters. Everything after it is only a consequence.

## 4. Known facts about PhysX

- It cannot save a running simulation. Continuing from restored positions does **not** match the original run (up to 32 m apart in our test).
- Two worlds built from the same data in the same order did match.
- It matched for 36,000 steps on 1 and 16 threads with `eENABLE_ENHANCED_DETERMINISM` and a fixed creation order.

## 5. Finish

- Fix the cause, not the symptom.
- Add a test that fails without the fix, on 1 and 8 threads.
- If the cause is a pattern others could repeat, add a line to `AGENTS.md` or a check to `xtask`.

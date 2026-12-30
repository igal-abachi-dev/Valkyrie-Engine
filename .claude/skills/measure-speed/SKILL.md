---
name: measure-speed
description: Measure and compare speed so that the numbers can be trusted. Use before stating any timing, comparing two versions or libraries, accepting a benchmark, or judging the frame and memory limits.
---

# Measure speed

Our timings varied by up to 30% between runs, and several early conclusions in the spikes were wrong because of how they were measured. This is what fixed them.

## Before

- Use `cargo xtask bench`: it refuses a busy PC, runs five times and compares with the accepted result in `tests/bench/`. Add a benchmark to `xtask/src/bench.rs` rather than timing by hand.
- One run at a time on an idle PC. Check processor and graphics card load first, and look for browsers, builds, WSL and other agents.
- Same compiler, flags and workload on both sides. Jolt was about a tenth slower only because it had been built with the Microsoft compiler and without AVX2.
- Write down what would change your mind, before you see the numbers.

## During

- Five runs. Report the median and the spread. A difference smaller than the spread is no difference.
- Typical value **and** the slowest 1%. An average hides stutter: PhysX on 16 threads typically took 9.9 ms while its slowest steps took 57 ms.
- Leave out loading and the first frames, and say so.
- Check that both sides did the same work: same hash, same picture, same number of contacts.

## Traps we fell into

| Trap | What to do |
|---|---|
| Taking the slower of processor and graphics time as the frame time | Measure from one frame to the next. Spike 9 "took" 15.0 ms, but a real frame took 18.3 ms |
| Threads that wait by spinning | Count busy cores too. Yielding workers made physics look faster and kept 8 cores busy |
| Profile-guided builds trained on the benchmark itself | Say so. The gain is optimistic |
| Graphics memory nearly full | Record memory used and available |
| Features missing on one side | List them. A faster frame that draws less is not faster |
| Measuring a part alone | Repeat it inside the whole scene before deciding |

## Limits

On the minimum PC, at the default setting (1080p upscaled to 1440p):

- Graphics time: median over 13 ms needs the person's approval. Slowest 1% over 16.6 ms fails.
- Graphics memory over 6 GB fails.
- The rest are in `PLAN.md` section 8.

## Report

Value with unit, median and spread, slowest 1%, runs, settings, commit, hardware, what was not measured. Say "one run" when it was one run.

#!/bin/sh
# Clean step times for the 5,000-body scene: one run at a time, 30 s of
# simulation each. Run on an otherwise idle machine.
P=/c/Users/Admin/AppData/Local/valkyrie-spikes/target/s2-knobs/release/physics.exe
for threads in 8 16 1; do
  for run in box3d rapier jolt jolt:JOLT_STEPS=2 "jolt:JOLT_STEPS=2 JOLT_CAST=1" jolt:JOLT_TUNED=1; do
    engine=${run%%:*}
    knobs=""
    [ "$run" != "$engine" ] && knobs=${run#*:}
    printf '%-32s ' "$run"
    env $knobs $P run --engine $engine --threads $threads --ticks 1800
  done
done

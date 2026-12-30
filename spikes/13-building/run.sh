#!/bin/sh
# One run at a time, on an otherwise idle machine, so the step times mean something.
cd "$(dirname "$0")"
B=C:/Users/Admin/AppData/Local/valkyrie-spikes/target/s13/building.exe
for truck in "" truck; do
for engine in jolt physx; do
    for mode in welded held; do
        for sleep in 0 1; do
            if [ $sleep = 1 ]; then export PHYSICS_SLEEP=1; else unset PHYSICS_SLEEP; fi
            timeout 300 $B $engine $mode 8 $truck || echo "$engine $mode sleep=$sleep FAILED exit=$?"
        done
        unset PHYSICS_SLEEP
        timeout 300 $B $engine $mode 1 $truck || echo "$engine $mode threads=1 FAILED exit=$?"
    done
done
done

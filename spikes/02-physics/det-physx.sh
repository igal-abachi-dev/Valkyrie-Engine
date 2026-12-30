#!/bin/sh
# 10 minutes of simulation (36,000 ticks, 5,000 bodies) for PhysX and Jolt at their chosen
# settings, on Windows: 16 threads twice and 1 thread once. Every tick's state hash is
# compared. These are not timings, so the runs may share the processor.
P=/c/Users/Admin/AppData/Local/valkyrie-spikes/target/s2-both/release/physics.exe
O=C:/Users/Admin/AppData/Local/valkyrie-spikes/det
mkdir -p $O
X="PHYSX_CCD=fast PHYSX_SOLVER=tgs PHYSX_POS=8"
J="JOLT_STEPS=2 JOLT_CAST=fast JOLT_POS=1 JOLT_VEL=8"
run() { # label engine threads settings
    env $4 $P run --engine $2 --threads $3 --ticks 36000 --out $O/$1.hashes
}
run physx-16a physx 16 "$X" &
run physx-1   physx 1  "$X" &
run jolt-16a  jolt  16 "$J" &
run jolt-1    jolt  1  "$J" &
wait
run physx-16b physx 16 "$X" &
run jolt-16b  jolt  16 "$J" &
wait
for e in physx jolt; do
    for other in $e-1 $e-16b; do
        a=$O/$e-16a.hashes; b=$O/$other.hashes
        if cmp -s $a $b && [ "$(stat -c %s $a)" = 288000 ]; then
            echo "$other matches $e-16a on all 36,000 ticks"
        else
            echo "$other DIFFERS from $e-16a, first byte: $(cmp $a $b 2>&1 | head -1)"
        fi
    done
done

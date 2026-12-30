#!/bin/sh
# Jolt and Rapier with stronger build optimisation, on an idle machine.
T=/c/Users/Admin/AppData/Local/valkyrie-spikes/target
J2="JOLT_STEPS=2 JOLT_CAST=fast JOLT_POS=1 JOLT_VEL=8"
R2="RAPIER_HZ=60 RAPIER_ITERS=8"
for round in 1 2; do
    for threads in 8 16; do
        for build in s2-avx2 s2-lto s2-pgo; do
            printf '%-9s ' $build; env $J2 $T/$build/release/physics.exe run --engine jolt --threads $threads --ticks 1800
        done
        for build in s2-avx2 s2-rpgo; do
            printf '%-9s ' $build; env $R2 $T/$build/release/physics.exe run --engine rapier --threads $threads --ticks 1800
        done
    done
done

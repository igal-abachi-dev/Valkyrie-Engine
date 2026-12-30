#!/bin/sh
# Jolt against Rapier on an idle machine: 5,000 bodies, 30 s of simulation each.
# Builds: s2-knobs = Microsoft compiler, s2-clang = Clang, s2-avx2 = Clang with AVX2.
T=/c/Users/Admin/AppData/Local/valkyrie-spikes/target
J2="JOLT_STEPS=2 JOLT_CAST=fast JOLT_POS=1 JOLT_VEL=8"
for threads in 8 16; do
    for build in s2-knobs s2-clang s2-avx2; do
        for k in "JOLT_TUNED=1" "$J2" "JOLT_STEPS=2 JOLT_CAST=fast JOLT_POS=1 JOLT_VEL=12"; do
            printf '%-9s %-62s ' $build "$k"
            env $k timeout 300 $T/$build/release/physics.exe run --engine jolt --threads $threads --ticks 1800
        done
        printf '%-9s %-62s ' $build "RAPIER_HZ=60 RAPIER_ITERS=8"
        env RAPIER_HZ=60 RAPIER_ITERS=8 timeout 300 $T/$build/release/physics.exe run --engine rapier --threads $threads --ticks 1800
    done
done

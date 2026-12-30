#!/bin/sh
# Jolt against PhysX 5.9.1 (and Rapier, Box3D) on an idle machine: 5,000 bodies, 30 s each.
# One build (s2-both): Clang, AVX2, link-time and profile-guided optimisation; the profile
# was trained on Jolt and PhysX alike. Rapier and Box3D get no profile.
P=/c/Users/Admin/AppData/Local/valkyrie-spikes/target/s2-both/release/physics.exe
J="JOLT_STEPS=2 JOLT_CAST=fast JOLT_POS=1 JOLT_VEL=8"
for round in 1 2; do
    for threads in 8 16; do
        for row in "jolt|$J" "physx|PHYSX_CCD=fast PHYSX_SOLVER=tgs PHYSX_POS=8" "physx|PHYSX_CCD=fast" "rapier|RAPIER_HZ=60 RAPIER_ITERS=8" "box3d|X_=1"; do
            e=${row%%|*}; k=${row#*|}
            printf '[%s] ' "$k"; env $k timeout 300 $P run --engine $e --threads $threads --ticks 1800
        done
    done
done

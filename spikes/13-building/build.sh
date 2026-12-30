#!/bin/sh
# Needs the Jolt and PhysX libraries from spike 2 (the s2-both build, with VALK_PHYSX set),
# rebuilt since jolt_link/physx_link were added. Then: sh build.sh && sh run.sh
set -e
cd "$(dirname "$0")"
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
L=$W/llvm-23.1.7/bin
O=$W/target/s13
mkdir -p $O
PHYS=$(dirname "$(ls -t $W/target/s2-both/release/build/physics/*/out/physx_shim.lib | head -1)")
$L/clang++.exe -std=c++23 -O2 -DNDEBUG -march=x86-64-v3 -ffp-contract=off -flto=thin -fms-runtime-lib=dll -D_CRT_SECURE_NO_WARNINGS \
    -fuse-ld=lld main.cpp "$PHYS/jolt_shim.lib" "$PHYS/physx_shim.lib" -o $O/building.exe
echo "built $O/building.exe"

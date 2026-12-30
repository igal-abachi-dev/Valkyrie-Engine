#!/bin/sh
# Needs the PhysX library from spike 2 (the s2-both build). Run from anywhere.
set -e
cd "$(dirname "$0")"
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
L=$W/llvm-23.1.7/bin
PX=$W/thirdparty/physx/physx
O=$W/target/s16
mkdir -p $O
PHYS=$(dirname "$(ls -t $W/target/s2-both/release/build/physics/*/out/physx_shim.lib | head -1)")
$L/clang++.exe -O2 -DNDEBUG -march=x86-64-v3 -ffp-contract=off -flto=thin -fms-runtime-lib=dll -D_CRT_SECURE_NO_WARNINGS -w \
  -std=c++17 -DPX_PHYSX_STATIC_LIB -DDISABLE_CUDA_PHYSX -I $PX/include -fuse-ld=lld main.cpp "$PHYS/physx_shim.lib" -o $O/netcode.exe
$O/netcode.exe

#!/bin/sh
# Needs the PhysX library from spike 2 (the s2-both build). That library leaves the character
# controller out, so it is compiled here. Run from anywhere.
set -e
cd "$(dirname "$0")"
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
L=$W/llvm-23.1.7/bin
PX=$W/thirdparty/physx/physx
O=$W/target/s17
mkdir -p $O
PHYS=$(dirname "$(ls -t $W/target/s2-both/release/build/physics/*/out/physx_shim.lib | head -1)")
FLAGS="-O2 -DNDEBUG -march=x86-64-v3 -ffp-contract=off -flto=thin -fms-runtime-lib=dll -D_CRT_SECURE_NO_WARNINGS -w -std=c++17 -DPX_PHYSX_STATIC_LIB -DDISABLE_CUDA_PHYSX -I $PX/include"
INTERNAL=$(find $PX/source -type d \( -name include -o -name src \) | sed 's/^/-I /' | tr '\n' ' ')
objects=""
for f in main.cpp $PX/source/physxcharacterkinematic/src/*.cpp; do
    obj=$O/$(basename "$f" .cpp).obj
    $L/clang++.exe $FLAGS $INTERNAL -c "$f" -o "$obj"
    objects="$objects $obj"
done
$L/clang++.exe -fuse-ld=lld -flto=thin -fms-runtime-lib=dll $objects "$PHYS/physx_shim.lib" -o $O/character.exe
$O/character.exe

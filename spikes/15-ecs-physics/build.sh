#!/bin/sh
# Needs the PhysX library from spike 2 (the s2-both build). Run from anywhere.
set -e
cd "$(dirname "$0")"
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
L=$W/llvm-23.1.7/bin
export PATH="$HOME/.cargo/bin:$PATH"
export CC=$L/clang-cl.exe CXX=$L/clang-cl.exe AR=$L/llvm-lib.exe
export CFLAGS="-flto=thin" CXXFLAGS="-flto=thin" RUSTFLAGS="-C target-cpu=x86-64-v3 -C linker=$L/lld-link.exe"
export VALK_PHYSX=$W/thirdparty/physx/physx
export PHYS_LIBS=$(dirname "$(ls -t $W/target/s2-both/release/build/physics/*/out/physx_shim.lib | head -1)")
cargo build --release --target-dir $W/target/s15
$W/target/s15/release/ecs-physics.exe

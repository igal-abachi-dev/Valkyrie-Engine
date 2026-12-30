#!/bin/sh
# Needs the Jolt and PhysX libraries from spike 2 (the s2-both build, with VALK_PHYSX set).
set -e
cd "$(dirname "$0")"
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
L=$W/llvm-23.1.7/bin
PX=$W/thirdparty/physx/physx
O=$W/target/s12
mkdir -p $O
PHYS=$(dirname "$(ls -t $W/target/s2-both/release/build/physics/*/out/physx_shim.lib | head -1)")
COMMON="-O2 -DNDEBUG -march=x86-64-v3 -ffp-contract=off -flto=thin -fms-runtime-lib=dll -D_CRT_SECURE_NO_WARNINGS -w"
JOLT="-std=c++23 -DJPH_CROSS_PLATFORM_DETERMINISTIC -DJPH_USE_SSE4_1 -DJPH_USE_SSE4_2 -DJPH_USE_AVX -DJPH_USE_AVX2 -DJPH_USE_F16C -DJPH_USE_LZCNT -DJPH_USE_TZCNT -I ../.tools/jolt"
PHYSX="-std=c++17 -DPX_PHYSX_STATIC_LIB -DDISABLE_CUDA_PHYSX -I $PX/include -I $PX/snippets -I $W/thirdparty/rapidjson/include -I $PX/source/physxvehicle/src"
objects=""
compile() { # source, flags...
    src=$1
    shift
    obj=$O/$(echo "$src" | tr '/:' '__').obj
    $L/clang++.exe $COMMON "$@" -c "$src" -o "$obj"
    objects="$objects $obj"
}
compile main.cpp -std=c++23
compile jolt_car.cpp $JOLT
compile physx_car.cpp $PHYSX
S=$PX/snippets/snippetvehiclecommon
for f in $S/SnippetVehicleHelpers.cpp $S/base/*.cpp $S/enginedrivetrain/*.cpp $S/directdrivetrain/*.cpp $S/physxintegration/*.cpp \
         $S/serialization/*.cpp $PX/source/physxvehicle/src/*/*.cpp; do
    case $f in */pvd/*) continue ;; esac
    compile $f $PHYSX
done
$L/clang++.exe -fuse-ld=lld -flto=thin -fms-runtime-lib=dll $objects "$PHYS/jolt_shim.lib" "$PHYS/physx_shim.lib" -o $O/cars.exe
echo "built $O/cars.exe"

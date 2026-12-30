#!/bin/sh
# Build the city data, the shaders and the program. Run from this folder.
# Needs the Jolt and PhysX libraries from spike 2, built with VALK_PHYSX set.
set -e
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
O=$W/target/s9
mkdir -p $O
[ -f $W/data/city.bin ] || python -I build_city.py $W/data/osm/telaviv.json $W/data/coast/coast.json $W/data/city.bin
DXC="/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxc.exe"
for e in amplify:as_6_6 mesh:ms_6_6 pixel:ps_6_6 reduce:cs_6_6 skin:cs_6_6 resolve:cs_6_6 direct:cs_6_6 bounceHalf:cs_6_6 temporalHalf:cs_6_6 atrousHalf:cs_6_6 composite:cs_6_6 skyUpdate:cs_6_6 shadowTemporal:cs_6_6 shadowFilter:cs_6_6 taa:cs_6_6 frameStart:cs_6_6 meter:cs_6_6 bloomDown:cs_6_6 bloomUp:cs_6_6; do
  "$DXC" -nologo -T ${e#*:} -E ${e%:*} -O3 -Fo $O/${e%:*}.dxil combined.hlsl
done
# Both engines from spike 2's Clang, AVX2, link-time and profile-guided build.
PHYS=$(dirname "$(ls -t $W/target/s2-both/release/build/physics/*/out/physx_shim.lib | head -1)")
$W/llvm-23.1.7/bin/clang++.exe -std=c++23 -O2 -municode -fms-runtime-lib=dll -D_CRT_SECURE_NO_WARNINGS -Wno-missing-designated-field-initializers \
  -Wno-language-extension-token -I ../02-physics/native -fuse-ld=lld -flto=thin main.cpp "$PHYS/jolt_shim.lib" "$PHYS/physx_shim.lib" -ld3d12 -ldxgi -luser32 -o $O/combined.exe

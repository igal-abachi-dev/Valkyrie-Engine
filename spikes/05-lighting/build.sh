#!/bin/sh
# Compile the shaders and the host. Run from this folder.
set -e
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
O=$W/target/s5
mkdir -p $O
DXC="/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxc.exe"
for e in primary restirTemporal restirSpatial indirect temporalFilter atrous hybrid reference composite hybridDirect hybridBounce halfTemporal halfAtrous compositeHybrid referenceGi; do
  "$DXC" -nologo -T cs_6_5 -E $e -O3 -Fo $O/$e.dxil shaders.hlsl
done
$W/llvm-23.1.7/bin/clang++.exe -std=c++23 -O2 -D_CRT_SECURE_NO_WARNINGS -Wno-missing-designated-field-initializers \
  -Wno-language-extension-token -fuse-ld=lld main.cpp -ld3d12 -ldxgi -luser32 -o $O/lighting.exe

#!/bin/sh
# Compile the shader and the host. Run from this folder.
set -e
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
O=$W/target/s6
DS=$W/dstorage-1.4.0/native
mkdir -p $O
"/c/Program Files (x86)/Windows Kits/10/bin/10.0.26100.0/x64/dxc.exe" -nologo -T cs_6_5 -E main -O3 -Fo $O/trace.dxil trace.hlsl
$W/llvm-23.1.7/bin/clang++.exe -std=c++23 -O2 -municode -D_CRT_SECURE_NO_WARNINGS -Wno-missing-designated-field-initializers \
  -Wno-language-extension-token -isystem $DS/include -fuse-ld=lld main.cpp $DS/lib/x64/dstorage.lib -ld3d12 -ldxgi -o $O/stream.exe
cp $DS/bin/x64/dstorage.dll $DS/bin/x64/dstoragecore.dll $O/

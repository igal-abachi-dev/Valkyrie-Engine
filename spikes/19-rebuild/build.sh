#!/bin/sh
# Builds against the library `cargo xtask setup` made. Output goes to the cache folder.
set -e
# Git Bash would take "-FoC:/..." for a list of paths and rewrite it.
export MSYS2_ARG_CONV_EXCL="*"
cd "$(dirname "$0")"
CACHE=$(cygpath -m "${VALKYRIE_CACHE:-$LOCALAPPDATA/valkyrie}")
LIB=$(dirname "$(ls -t "$CACHE"/physx-lib/release-*/physx.lib | head -1)")
CL="${CLANG_CL:-$(cygpath -m "$LOCALAPPDATA")/valkyrie-spikes/llvm-23.1.7/bin/clang-cl.exe}"
OUT="$CACHE/spikes/19-rebuild"
mkdir -p "$OUT"
"$CL" -nologo -O2 -MD -EHsc -std:c++17 -clang:-march=x86-64-v3 -clang:-ffp-contract=off -w \
  -DNDEBUG -DPX_PHYSX_STATIC_LIB -DDISABLE_CUDA_PHYSX -DPX_SUPPORT_GPU_PHYSX=0 -DPX_SUPPORT_PVD=0 \
  -DPX_SUPPORT_OMNI_PVD=0 "@$LIB/includes.rsp" -c "-Fo$OUT/main.obj" main.cpp
"$CL" -nologo -MD -fuse-ld=lld "-Fe$OUT/rebuild.exe" "$OUT/main.obj" "$LIB/physx.lib"
echo "built $OUT/rebuild.exe"

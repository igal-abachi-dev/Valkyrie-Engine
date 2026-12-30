#!/bin/sh
# Copy the module to C: and build it against the installed Unreal Engine.
export MSYS_NO_PATHCONV=1
HERE=$(cd "$(dirname "$0")" && pwd -W)
P=C:/Users/Admin/AppData/Local/valkyrie-spikes/unreal/ChaosTest
UE="C:/Users/Admin/Epic Games/UE_5.9"
mkdir -p "$P"
cp -r "$HERE/ChaosTest.uproject" "$HERE/Source" "$P/"
"$UE/Engine/Build/BatchFiles/Build.bat" ChaosTestEditor Win64 Development "-Project=$P/ChaosTest.uproject" -WaitMutex -NoHotReload

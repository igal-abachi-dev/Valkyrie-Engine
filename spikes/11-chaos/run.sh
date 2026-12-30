#!/bin/sh
# Run one mode without a window: sh run.sh accuracy|destruction|arena [extra switches]
# Results are appended to results.txt beside this script.
export MSYS_NO_PATHCONV=1
HERE=$(cd "$(dirname "$0")" && pwd -W)
P=C:/Users/Admin/AppData/Local/valkyrie-spikes/unreal/ChaosTest
UE="C:/Users/Admin/Epic Games/UE_5.9"
mode=$1
shift
"$UE/Engine/Binaries/Win64/UnrealEditor-Cmd.exe" "$P/ChaosTest.uproject" -run=ChaosBench -mode=$mode \
    "-out=$HERE/results.txt" -nullrhi -unattended -nopause -nosplash -stdout "$@" > "$P/run.log" 2>&1
echo "exit=$?"

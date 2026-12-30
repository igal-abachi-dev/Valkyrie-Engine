#!/bin/sh
# Pictures and frame times from the Unreal levels, without opening a window.
#   sh capture.sh shot Day      -> $OUT/Day.bmp (1920x1080, after 6 s of settling)
#   sh capture.sh time Day      -> $OUT/Day.csv (2560x1440, 1500 frames)
# A third argument sets the render scale in percent (default 100: no upscaling, like spike 9).
export MSYS_NO_PATHCONV=1 # or Git Bash rewrites /Game/... into a Windows path
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
UE="C:/Users/Admin/Epic Games/UE_5.9/Engine/Binaries/Win64/UnrealEditor.exe"
PROJECT=$W/unreal/Spike10/Spike10.uproject
SAVED=$W/unreal/Spike10/Saved
OUT=$W/unreal/results
mode=$1
map=$2
scale=${3:-100}
mkdir -p "$OUT"

common="-game -RenderOffscreen -windowed -ForceRes -unattended -nosplash -nosound"
if [ "$mode" = shot ]; then
    rm -rf "$SAVED/Screenshots"
    "$UE" "$PROJECT" /Game/Maps/$map $common -ResX=1920 -ResY=1080 -benchmark -fps=60 -benchmarkseconds=6 -DumpMovie \
        -ExecCmds="r.ScreenPercentage $scale" -log=shot-$map.log
    last=$(find "$SAVED/Screenshots" -type f -name '*.*' | sort | tail -1)
    [ -n "$last" ] || { echo "no frames written"; exit 1; }
    cp "$last" "$OUT/$map.${last##*.}"
    rm -rf "$SAVED/Screenshots"
    echo "$OUT/$map.${last##*.}"
else
    stamp=$OUT/.started; : > "$stamp"
    "$UE" "$PROJECT" /Game/Maps/$map $common -ResX=2560 -ResY=1440 -csvCaptureFrames=1500 -ExitAfterCsvProfiling -csvGpuStats \
        -ExecCmds="r.ScreenPercentage $scale, r.VSync 0, t.MaxFPS 0" -log=time-$map.log
    # An installed engine writes CSV profiles to the user's engine folder, not the project.
    csv=$(find "$SAVED/Profiling" "C:/Users/Admin/AppData/Local/UnrealEngine/5.9/Saved/Profiling" \
        -type f -name '*.csv' -newer "$stamp" 2>/dev/null | sort | tail -1)
    [ -n "$csv" ] || { echo "no profile written"; exit 1; }
    cp "$csv" "$OUT/$map.csv"
    echo "$OUT/$map.csv"
fi

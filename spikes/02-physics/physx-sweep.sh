#!/bin/sh
# PhysX 5.9.1 (CPU) accuracy under different solver settings, one line per setting.
# Same tests and limits as jolt-sweep.sh.
P=/c/Users/Admin/AppData/Local/valkyrie-spikes/target/s2-physx/release/physics.exe
for k in "$@"; do
    a=$(env $k timeout 500 $P accuracy | grep '^physx')
    d=$(env $k timeout 300 $P dynamics --engine physx --threads 16 | grep destruction)
    get() { echo "$a" | grep "$1" | sed "$2"; }
    echo "[$k] sag/drift=$(get 'stack of 20' 's/.*drift *//') sink=$(get '100:1' 's/.*light box *//; s/ (box.*//') bounce=$(get 'bounce height' 's/.*error *//') walls_passed=$(echo "$a" | grep 'wall' | grep -c 'PASSES') drop=$(get 'dropped' 's/.*plate *//; s/ pass through//') $(echo "$d" | grep -o 'broken_before_hit=[0-9]*')"
done

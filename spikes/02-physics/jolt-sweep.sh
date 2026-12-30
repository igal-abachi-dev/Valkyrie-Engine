#!/bin/sh
# Accuracy of Jolt under different solver settings: one line per setting.
# Targets (Rapier at 60 Hz, 8 iterations): stack sag <= 2.8 cm, heavy load sink <= 1.4 cm,
# welds broken before the hit <= 13, no ball through the wall.
P=/c/Users/Admin/AppData/Local/valkyrie-spikes/target/${BUILD:-s2-avx2}/release/physics.exe
for k in "$@"; do
    a=$(env $k timeout 500 $P accuracy | grep '^jolt')
    d=$(env $k timeout 300 $P dynamics --engine jolt --threads 16 | grep destruction)
    sag=$(echo "$a" | grep 'stack of 20' | sed 's/.*drift *//')
    sink=$(echo "$a" | grep '100:1' | sed 's/.*light box *//; s/ (box.*//')
    bounce=$(echo "$a" | grep 'bounce height' | sed 's/.*error *//')
    through=$(echo "$a" | grep -c 'PASSES THROUGH')
    echo "[$k] sag/drift=$sag sink=$sink bounce=$bounce walls_passed=$through $(echo "$d" | grep -o 'broken_before_hit=[0-9]*')"
done

#!/bin/sh
# Spike 9's 1440p flights with each physics engine, without and with 16 threads of
# stand-in game work. No window. Run on an otherwise idle machine.
W=C:/Users/Admin/AppData/Local/valkyrie-spikes
P=/c/Users/Admin/AppData/Local/valkyrie-spikes/target/s9/combined.exe
mkdir -p $W/data/s9phys physics-runs
for gw in 0 16; do
  for cfg in jolt:default physx:sleep physx:yield; do
    engine=${cfg%:*}; wait=${cfg#*:}
    set -- VALK_PHYSICS=$engine VALK_BRIEF=1
    [ $wait != default ] && set -- "$@" PHYSX_WAIT=$wait
    [ $gw != 0 ] && set -- "$@" VALK_GAMEWORK=$gw
    env "$@" timeout 500 $P bench $W/data/city.bin $W/target/s9 $W/data/s9phys > physics-runs/$engine-$wait-gw$gw.txt 2>&1
    echo "$engine $wait gamework=$gw exit=$?"
  done
done

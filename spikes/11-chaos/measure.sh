#!/bin/sh
# Accuracy at middle settings, then the wall and the 5,000-body timing. Run on an idle machine.
cd "$(dirname "$0")"
rm -f results.txt
T1="-noconditioning -posit=16 -velit=4"
T2="-noconditioning -posit=32 -velit=8"
timeout 400 sh run.sh accuracy -ccd $T1
for a in "" "$T1" "$T2"; do timeout 400 sh run.sh destruction $a; done
for i in 1 2; do
  for cores in 8 16; do
    for a in "" "$T1" "$T2"; do
      echo "corelimit=$cores" >> results.txt
      timeout 600 sh run.sh arena -corelimit=$cores $a
    done
  done
done

#!/bin/zsh
cd /private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/e87542c5-c931-4a7b-b1f0-870146481d09/scratchpad/wt-base
S=/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/e87542c5-c931-4a7b-b1f0-870146481d09/scratchpad
T=$S/timed
for step in opt1:before1 opt2:after1 opt3:cafter1 opt3:cafter2 opt2:after2 opt1:before2; do
  bin=${step%%:*}; arm=${step##*:}
  python3 -I -B scripts/scale-benchmark.py --barnhouse $S/bin41f/$bin --out $T/synth-$arm.json --work $S/timed-work/$arm --sizes 10000,100000 > $T/synth-$arm.log 2>&1
  echo "EXIT $arm $bin $? $(date +%T)" >> $T/status.txt
done
echo DONE >> $T/status.txt

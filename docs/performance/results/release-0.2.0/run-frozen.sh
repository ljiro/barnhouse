#!/bin/zsh
cd /Users/liammorales/Projects/barnhouse
S=/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/68d60d84-b2f1-4ce7-8b68-dde06178b293/scratchpad
for L in ts py go; do
  python3 -I -B scripts/eval-at-parent.py --barnhouse $S/bin/barnhouse-v0.1.0 $S/bin/barnhouse-main-ead5e990197552b24a8dd1639644ee6fea7261dc --clones $S/clones --dataset fixtures/eval/public-$L-frozen.json --budget 2000 8000 --out $S/41l/frozen/frozen-$L --work $S/41l/frozen/work-$L > $S/41l/frozen/log-$L.txt 2>&1
  echo "EXIT $L $?" >> $S/41l/frozen/status.txt
done
echo DONE >> $S/41l/frozen/status.txt

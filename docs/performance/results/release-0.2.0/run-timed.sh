#!/bin/zsh
cd /Users/liammorales/Projects/barnhouse
S=/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/68d60d84-b2f1-4ce7-8b68-dde06178b293/scratchpad
T=$S/41l/timed
B=$S/bin/barnhouse-v0.1.0
M=$S/bin/barnhouse-main-ead5e990197552b24a8dd1639644ee6fea7261dc
run() { # name arm binary label extra...
  name=$1; arm=$2; bin=$3; shift 3
  python3 -I -B scripts/scale-benchmark.py --barnhouse $bin --out $T/$name-$arm.json --work $S/41l/timed-work/$name-$arm "$@" > $T/$name-$arm.log 2>&1
  echo "EXIT $name $arm $?" >> $T/status.txt
}
for w in synth django terraform; do
  case $w in
    synth) X=(--sizes 10000,100000);;
    django) X=(--repo /private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/68d60d84-b2f1-4ce7-8b68-dde06178b293/scratchpad/clones/django --sizes "" --edit-ext .py);;
    terraform) X=(--repo /private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/68d60d84-b2f1-4ce7-8b68-dde06178b293/scratchpad/clones/terraform --sizes "" --edit-ext .go);;
  esac
  run $w before1 $B "${X[@]}"
  run $w after1 $M "${X[@]}"
  run $w after2 $M "${X[@]}"
  run $w before2 $B "${X[@]}"
done
echo DONE >> $T/status.txt

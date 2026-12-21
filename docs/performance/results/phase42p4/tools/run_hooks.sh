#!/bin/sh
# Step 3: arms A (Django .py) then B (Terraform .go); order BEFORE AFTER AFTER BEFORE BEFORE AFTER per repository.
S=/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/f970f893-e290-47cf-9e0a-865be8e6dd2b/scratchpad
OUT=$S/timing/p4/hook
mkdir -p $OUT
cd /Users/liammorales/Projects/barnhouse || exit 2
ORDER="before after after before before after"
run_repo() {
  name=$1; repo=$2; ext=$3
  i=0
  for label in $ORDER; do
    i=$((i+1))
    if [ $label = before ]; then bin=$S/bin/bh-before; else bin=$S/bin/bh-after; fi
    echo "== $name run $i $label $(date +%H:%M:%S) loadavg: $(uptime | sed 's/.*load averages*: //')"
    python3 -I -B scripts/scale-benchmark.py --barnhouse $bin --out $OUT/$name-$i-$label.json --sizes '' --repo $repo --edit-ext $ext --git-state refreshed --samples 90
    echo "   exit=$?"
  done
}
run_repo django $S/bench-cache/django .py
run_repo terraform $S/bench-cache/terraform .go
echo ALL_HOOK_RUNS_DONE

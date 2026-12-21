#!/bin/bash
# 42P6 separate-arm sweep (clerk). Items are RUN:ARM, e.g. 1:A0 2:N.
# CN uses $CNKIB (cache KiB chosen after the first five arms).
set -u
B=/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/f970f893-e290-47cf-9e0a-865be8e6dd2b/scratchpad
BIN=$B/target-42P6/release/barnhouse
DJ=$B/bench-cache/django
OUT=$B/sweep42P6
WORK=$B/work-42P6
SCALE=/Users/liammorales/Projects/barnhouse/scripts/scale-benchmark.py
EXPECT=8a793003ad911d855e2c3718c2e621ddb76ce91dd6ea30e2f476c26ac395054c
mkdir -p "$OUT" "$WORK"

for item in "$@"; do
  run_id=${item%%:*}
  arm=${item#*:}
  case $arm in
    A0) E="" ;;
    C4) E="BARNHOUSE_SQLITE_CACHE_KIB=4096" ;;
    C8) E="BARNHOUSE_SQLITE_CACHE_KIB=8192" ;;
    C16) E="BARNHOUSE_SQLITE_CACHE_KIB=16384" ;;
    N) E="BARNHOUSE_SQLITE_SYNCHRONOUS=NORMAL" ;;
    CN) E="BARNHOUSE_SQLITE_CACHE_KIB=$CNKIB BARNHOUSE_SQLITE_SYNCHRONOUS=NORMAL" ;;
    *) echo "bad arm $arm"; exit 2 ;;
  esac
  tag=r${run_id}-${arm}
  log=$OUT/$tag.log
  sha=$(shasum -a 256 "$BIN" | cut -d' ' -f1)
  if [ "$sha" != "$EXPECT" ]; then echo "SHA MISMATCH before $tag: $sha" | tee -a $log; exit 3; fi
  {
    echo "== $tag  env: [$E]  sha256=$sha"
    echo "uptime before 100k: $(uptime)"
    t0=$(date +%s)
    env $E caffeinate -is python3 -I -B "$SCALE" --barnhouse "$BIN" --out "$OUT/$tag-100k.json" --sizes 100000 --work "$WORK"
    echo "rc=$? wall_100k_s=$(( $(date +%s) - t0 ))"
    echo "uptime before django: $(uptime)"
    t1=$(date +%s)
    env $E caffeinate -is python3 -I -B "$SCALE" --barnhouse "$BIN" --out "$OUT/$tag-django.json" --sizes "" --repo "$DJ" --edit-ext .py --git-state refreshed --samples 90 --work "$WORK"
    echo "rc=$? wall_django_s=$(( $(date +%s) - t1 ))"
    echo "uptime after: $(uptime)"
    sha2=$(shasum -a 256 "$BIN" | cut -d' ' -f1)
    echo "sha256 after=$sha2 $( [ "$sha2" = "$EXPECT" ] && echo OK || echo MISMATCH )"
  } >> "$log" 2>&1
  echo "DONE $tag" >> "$OUT/progress.txt"
done
echo "BATCH DONE $*" >> "$OUT/progress.txt"

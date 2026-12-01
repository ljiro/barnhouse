#!/usr/bin/env bash
# Reproducible baseline: index timings, database size and retrieval quality on
# public TypeScript repositories pinned to fixed commits.
#
# Usage: scripts/benchmark.sh [output-dir]
#   BARNHOUSE=<binary>   use this build (default: cargo build --release)
#   BENCH_CACHE=<dir>    where clones are kept (default: $TMPDIR/barnhouse-bench)
# Needs network access the first time (git clone of the pinned repositories).
# Writes results.json and eval-*.json to the output directory. Numbers describe
# this machine, these commits and this dataset only.
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$repo_root/target/benchmark}"
cache="${BENCH_CACHE:-${TMPDIR:-/tmp}/barnhouse-bench}"
datasets=(public-ts public-ts-holdout)
mkdir -p "$out" "$cache/src"
out="$(cd "$out" && pwd)"

# id url commit
REPOS=(
  "hono https://github.com/honojs/hono.git 717dc17c"
  "zod https://github.com/colinhacks/zod.git d40c3299"
  "ky https://github.com/sindresorhus/ky.git 3541888"
)

if [[ -z "${BARNHOUSE:-}" ]]; then
  cargo build -q --release --manifest-path "$repo_root/Cargo.toml" -p barnhouse-cli
  BARNHOUSE="$repo_root/target/release/barnhouse"
fi
bh() { "$BARNHOUSE" "$@"; }

for spec in "${REPOS[@]}"; do
  read -r id url commit <<<"$spec"
  dir="$cache/src/$id"
  [[ -d "$dir/.git" ]] || git clone -q --filter=blob:none "$url" "$dir"
  git -C "$dir" checkout -q --detach "$commit"
  git -C "$dir" reset -q --hard "$commit"   # only ever touches the benchmark's own clone
done

ws="$(mktemp -d "${TMPDIR:-/tmp}/barnhouse-bench-ws.XXXXXX")"
trap 'rm -rf "$ws"' EXIT
(cd "$ws" && bh init --id bench -q)
for spec in "${REPOS[@]}"; do
  read -r id _ _ <<<"$spec"
  (cd "$ws" && bh repo add "$cache/src/$id" --id "$id" -q)
done

seconds() { # run a command and print its wall-clock seconds
  python3 -I -c 'import subprocess,sys,time; t=time.perf_counter(); subprocess.run(sys.argv[1:],check=True,stdout=subprocess.DEVNULL); print(f"{time.perf_counter()-t:.3f}")' "$@"
}

cold=$(cd "$ws" && seconds "$BARNHOUSE" index -q)
noop=$(cd "$ws" && seconds "$BARNHOUSE" index -q)
edited="$cache/src/hono/src/utils/body.ts"
printf '\n// benchmark edit\n' >> "$edited"
incremental=$(cd "$ws" && seconds "$BARNHOUSE" index -q)
git -C "$cache/src/hono" checkout -q -- src/utils/body.ts
(cd "$ws" && bh index -q)
db_bytes=$(wc -c < "$ws/.barnhouse/state/barnhouse.db" | tr -d ' ')

(cd "$ws" && bh index status --json) > "$out/index-status.json"
for name in "${datasets[@]}"; do
  for budget in 2000 8000; do
    (cd "$ws" && bh eval "$repo_root/fixtures/eval/$name.json" --budget "$budget" --json) \
      > "$out/eval-$name-$budget.json"
  done
done

python3 -I - "$out" "$cold" "$noop" "$incremental" "$db_bytes" "$BARNHOUSE" "$repo_root" <<'PY'
import json, platform, subprocess, sys
out, cold, noop, inc, db, binary, root = sys.argv[1:]
def run(*a):
    try: return subprocess.run(a, capture_output=True, text=True).stdout.strip()
    except OSError: return ""
status = json.load(open(f"{out}/index-status.json"))["data"]
repos = [{"id": s["repository_id"], "files": s["current"]["file_count"],
          "symbols": s["current"]["symbol_count"], "commit": s["current"]["commit_sha"]}
         for s in status if s.get("current")]
evals = {}
for name in ("public-ts", "public-ts-holdout"):
    for b in ("2000", "8000"):
        d = json.load(open(f"{out}/eval-{name}-{b}.json"))["data"]
        evals[f"{name}/{b}"] = {"cases": len(d["cases"]), "barnhouse": d["barnhouse"], "baseline": d["baseline"]}
result = {
    "barnhouse": run(binary, "--version"),
    "barnhouse_commit": run("git", "-C", root, "rev-parse", "--short", "HEAD"),
    "machine": {"os": platform.platform(), "cpu": run("sysctl", "-n", "machdep.cpu.brand_string") or platform.processor(),
                "memory_bytes": run("sysctl", "-n", "hw.memsize")},
    "repositories": repos,
    "index_seconds": {"cold": float(cold), "no_change": float(noop), "one_file_edit": float(inc)},
    "database_bytes": int(db),
    "eval": evals,
}
json.dump(result, open(f"{out}/results.json", "w"), indent=2)
print(json.dumps(result, indent=2))
PY

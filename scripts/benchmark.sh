#!/usr/bin/env bash
# Reproducible benchmark: index timings, database size and retrieval quality on
# public repositories pinned to fixed commits, one workspace per corpus.
#
# Usage: scripts/benchmark.sh [output-dir] [corpus...]
#   corpora: ts (hono, zod, ky), py (click, httpx, flask) and go (gin, chi,
#   cobra); default: all three
#   BARNHOUSE=<binary>   use this build (default: cargo build --release)
#   BENCH_CACHE=<dir>    where clones are kept (default: $TMPDIR/barnhouse-bench)
# Needs network access the first time (git clone of the pinned repositories).
# Writes results.json and eval-*.json to the output directory. Numbers describe
# this machine, these commits and these datasets only.
set -euo pipefail
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
out="${1:-$repo_root/target/benchmark}"
shift || true
corpora=("$@")
[[ ${#corpora[@]} -gt 0 ]] || corpora=(ts py go)
cache="${BENCH_CACHE:-${TMPDIR:-/tmp}/barnhouse-bench}"
mkdir -p "$out" "$cache/src"
out="$(cd "$out" && pwd)"

# corpus: "id url commit" per repository; datasets; file edited for the
# incremental timing.
repos_ts=(
  "hono https://github.com/honojs/hono.git 717dc17c"
  "zod https://github.com/colinhacks/zod.git d40c3299"
  "ky https://github.com/sindresorhus/ky.git 3541888"
)
datasets_ts=(public-ts public-ts-holdout)
edit_ts="hono src/utils/body.ts"
repos_py=(
  "click https://github.com/pallets/click.git 08b803c"
  "httpx https://github.com/encode/httpx.git e347fb5"
  "flask https://github.com/pallets/flask.git 49943b5a"
)
datasets_py=(public-py public-py-holdout)
edit_py="click src/click/core.py"
repos_go=(
  "gin https://github.com/gin-gonic/gin.git eb4d4b52"
  "chi https://github.com/go-chi/chi.git c64ed7d6"
  "cobra https://github.com/spf13/cobra.git adbc8813"
)
datasets_go=(public-go public-go-holdout)
edit_go="gin context.go"

if [[ -z "${BARNHOUSE:-}" ]]; then
  cargo build -q --release --manifest-path "$repo_root/Cargo.toml" -p barnhouse-cli
  BARNHOUSE="$repo_root/target/release/barnhouse"
fi
bh() { "$BARNHOUSE" "$@"; }
seconds() { # run a command and print its wall-clock seconds
  python3 -I -c 'import subprocess,sys,time; t=time.perf_counter(); subprocess.run(sys.argv[1:],check=True,stdout=subprocess.DEVNULL); print(f"{time.perf_counter()-t:.3f}")' "$@"
}

select_corpus() { # bash 3.2 compatible (no name references)
  case "$1" in
    ts) repos=("${repos_ts[@]}"); datasets=("${datasets_ts[@]}"); edit="$edit_ts" ;;
    py) repos=("${repos_py[@]}"); datasets=("${datasets_py[@]}"); edit="$edit_py" ;;
    go) repos=("${repos_go[@]}"); datasets=("${datasets_go[@]}"); edit="$edit_go" ;;
    *) echo "unknown corpus: $1 (ts, py, go)" >&2; exit 2 ;;
  esac
}

workspaces=()
trap 'rm -rf "${workspaces[@]:-}"' EXIT
# 42C8 (ADR 0075): `init` trusts the workspace it creates in the user's trust file.
# Use a private one for this run (builds from before 42C8 ignore the variable).
BARNHOUSE_CONFIG_DIR="$(mktemp -d "${TMPDIR:-/tmp}/barnhouse-bench-config.XXXXXX")"
export BARNHOUSE_CONFIG_DIR
workspaces+=("$BARNHOUSE_CONFIG_DIR")

for corpus in "${corpora[@]}"; do
  select_corpus "$corpus"
  for spec in "${repos[@]}"; do
    read -r id url commit <<<"$spec"
    dir="$cache/src/$id"
    [[ -d "$dir/.git" ]] || git clone -q --filter=blob:none "$url" "$dir"
    git -C "$dir" checkout -q --detach "$commit"
    git -C "$dir" reset -q --hard "$commit"   # only ever touches the benchmark's own clone
  done
  ws="$(mktemp -d "${TMPDIR:-/tmp}/barnhouse-bench-ws.XXXXXX")"
  workspaces+=("$ws")
  (cd "$ws" && bh init --id "bench-$corpus" -q)
  for spec in "${repos[@]}"; do
    read -r id _ _ <<<"$spec"
    (cd "$ws" && bh repo add "$cache/src/$id" --id "$id" -q)
  done
  cold=$(cd "$ws" && seconds "$BARNHOUSE" index -q)
  noop=$(cd "$ws" && seconds "$BARNHOUSE" index -q)
  read -r edit_repo edit_path <<<"$edit"
  printf '\n# benchmark edit\n' >> "$cache/src/$edit_repo/$edit_path"
  incremental=$(cd "$ws" && seconds "$BARNHOUSE" index -q)
  git -C "$cache/src/$edit_repo" checkout -q -- "$edit_path"
  (cd "$ws" && bh index -q)
  db_bytes=$(wc -c < "$ws/.barnhouse/state/barnhouse.db" | tr -d ' ')
  (cd "$ws" && bh index status --json) > "$out/index-status-$corpus.json"
  printf '{"cold": %s, "no_change": %s, "one_file_edit": %s, "database_bytes": %s}\n' \
    "$cold" "$noop" "$incremental" "$db_bytes" > "$out/index-$corpus.json"
  for name in "${datasets[@]}"; do
    for budget in 2000 8000; do
      (cd "$ws" && bh eval "$repo_root/fixtures/eval/$name.json" --budget "$budget" --json) \
        > "$out/eval-$name-$budget.json"
    done
  done
done

python3 -I - "$out" "$BARNHOUSE" "$repo_root" "${corpora[@]}" <<'PY'
import glob, json, os, platform, subprocess, sys
out, binary, root, *corpora = sys.argv[1:]
def run(*a):
    try: return subprocess.run(a, capture_output=True, text=True).stdout.strip()
    except OSError: return ""
result = {
    "barnhouse": run(binary, "--version"),
    "barnhouse_commit": run("git", "-C", root, "rev-parse", "--short", "HEAD"),
    "machine": {"os": platform.platform(), "cpu": run("sysctl", "-n", "machdep.cpu.brand_string") or platform.processor(),
                "memory_bytes": run("sysctl", "-n", "hw.memsize")},
    "corpora": {},
}
for corpus in corpora:
    status = json.load(open(f"{out}/index-status-{corpus}.json"))["data"]
    index = json.load(open(f"{out}/index-{corpus}.json"))
    evals = {}
    for path in sorted(glob.glob(f"{out}/eval-*.json")):
        name = os.path.basename(path)[len("eval-"):-len(".json")]
        dataset, budget = name.rsplit("-", 1)
        if not dataset.startswith("public-" + corpus):
            continue
        d = json.load(open(path))["data"]
        evals[f"{dataset}/{budget}"] = {"cases": len(d["cases"]), "barnhouse": d["barnhouse"], "baseline": d["baseline"]}
    result["corpora"][corpus] = {
        "repositories": [{"id": s["repository_id"], "files": s["current"]["file_count"],
                          "symbols": s["current"]["symbol_count"], "commit": s["current"]["commit_sha"]}
                         for s in status if s.get("current")],
        "index_seconds": {k: index[k] for k in ("cold", "no_change", "one_file_edit")},
        "database_bytes": index["database_bytes"],
        "eval": evals,
    }
json.dump(result, open(f"{out}/results.json", "w"), indent=2)
print(json.dumps(result, indent=2))
PY

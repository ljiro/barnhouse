#!/usr/bin/env bash
# Regenerate fixtures/databases/schema-v<N>-sample.db with the current build.
# Produces a small but realistic database (workspace, two repositories, one
# index snapshot each) used to test migrations against real prior schemas.
# Usage: scripts/generate-db-fixture.sh <schema-version>
set -euo pipefail
version="${1:?schema version required (e.g. 3)}"
repo_root="$(cd "$(dirname "$0")/.." && pwd)"
out="$repo_root/fixtures/databases/schema-v${version}-sample.db"
[[ -e "$out" ]] && { echo "$out exists; delete it first to regenerate" >&2; exit 1; }

cargo build -q --manifest-path "$repo_root/Cargo.toml" -p barnhouse-cli
bin="$repo_root/target/debug/barnhouse"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
# 42C8 (ADR 0075): keep `init` out of the user's trust file.
export BARNHOUSE_CONFIG_DIR="$work/trust"

g() { git -C "$1" -c user.name=Fixture -c user.email=fixture@example.invalid -c init.defaultBranch=main -c commit.gpgsign=false "${@:2}"; }
mkrepo() {
  mkdir -p "$work/ws/$1/src"
  printf '%s\n' "$2" > "$work/ws/$1/src/index.ts"
  printf '# %s\n' "$1" > "$work/ws/$1/README.md"
  g "$work/ws/$1" init -q && g "$work/ws/$1" add -A && g "$work/ws/$1" commit -q -m init
}

mkdir -p "$work/ws"
(cd "$work/ws" && "$bin" init --id fixture --name "Fixture Workspace" -q)
mkrepo backend "import { User } from '@fixture/shared';
export class UserService { find(id: string): User | undefined { return undefined; } }
app.get('/api/users/:id', (req, res) => res.json({}));"
mkrepo shared "export interface User { id: string; name: string }"
# A Python module with a call (schema v10+ stores call sites).
printf 'def total(xs):\n    return add(xs)\n\n\ndef add(xs):\n    return xs\n' > "$work/ws/backend/report.py"
g "$work/ws/backend" add -A && g "$work/ws/backend" commit -q -m "add report"
(cd "$work/ws" && "$bin" repo add backend -q && "$bin" repo add shared -q && "$bin" index -q)
# Engineering memory (schema v5+): an approved observed memory and a proposal.
if "$bin" memory --help >/dev/null 2>&1; then
  (cd "$work/ws" && "$bin" memory propose -q --type architecture_decision \
      --title "User type lives in shared" --content "Repositories import User from @fixture/shared." \
      --category observed --source "shared:src/index.ts#User" --repo shared --approve &&
    "$bin" memory propose -q --type known_bug --title "find returns undefined" \
      --content "UserService.find always returns undefined." --repo backend)
fi
# A stored context packet (schema v6+).
if "$bin" context --help >/dev/null 2>&1; then
  (cd "$work/ws" && "$bin" context compile -q "Fix UserService.find for missing users" --budget 1500)
fi
# A task with a checkpoint and a hook-reported session (schema v7+).
if "$bin" task --help >/dev/null 2>&1; then
  (cd "$work/ws" && "$bin" task create -q "Handle missing users" --repo backend --start &&
    "$bin" task checkpoint -q --summary "find returns undefined for unknown ids" --next "Return a typed error" &&
    printf '{"session_id":"fixture-session","cwd":"%s","hook_event_name":"PostToolUse","tool_name":"Edit","tool_input":{"file_path":"%s"}}' \
      "$work/ws/backend" "$work/ws/backend/src/index.ts" | "$bin" hooks claude-code run)
fi

# Edit-time context given to a session (schema v12+): the approved memory
# citing shared:src/index.ts, before an edit of that file.
if "$bin" context file --help >/dev/null 2>&1; then
  printf '{"session_id":"fixture-session","cwd":"%s","hook_event_name":"PreToolUse","tool_name":"Edit","tool_input":{"file_path":"%s"}}' \
    "$work/ws/shared" "$work/ws/shared/src/index.ts" | "$bin" hooks claude-code run >/dev/null
fi
# The client process of a hook-reported session (schema v13+).
if grep -q session_processes "$repo_root/crates/barnhouse-database/src/migrations.rs"; then
  printf '{"session_id":"fixture-session","cwd":"%s","hook_event_name":"SessionStart","source":"resume"}' \
    "$work/ws/backend" | "$bin" hooks claude-code run >/dev/null
fi
# A path left in the refresh queue (schema v11+): a zero budget queues only.
if "$bin" index refresh --help >/dev/null 2>&1; then
  (cd "$work/ws" && "$bin" index refresh -q backend:README.md --budget-ms 0)
fi

db="$work/ws/.barnhouse/state/barnhouse.db"
root="$(cd "$work/ws" && pwd -P)"
# Neutral paths so the fixture carries no machine-specific locations.
sqlite3 "$db" "UPDATE workspaces SET root_path = replace(root_path, '$root', '/fixture/ws');
               UPDATE repositories SET path = replace(path, '$root', '/fixture/ws');"
sqlite3 "$db" "VACUUM INTO '$out'"
actual="$(sqlite3 "$out" 'SELECT MAX(version) FROM schema_migrations')"
[[ "$actual" == "$version" ]] || { rm -f "$out"; echo "built schema v$actual, expected v$version" >&2; exit 1; }
echo "wrote $out"

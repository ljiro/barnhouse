#!/bin/sh
# Seed a workspace with memories, a task with checkpoints, two sessions and
# hook-reported edits, for `scripts/mcp-result-sizes.py` (task and memory
# calls). Usage: seed-agent-workspace.sh BARNHOUSE WORKSPACE REPO_ID FILE...
# FILE are repository-relative paths the edits are reported for.
set -eu
B=$1; WS=$2; REPO=$3; shift 3
bh() { "$B" -w "$WS" "$@"; }

bh memory propose --type architecture_decision --repo "$REPO" --approve \
    --title "Routers share one matcher interface" \
    --content "Every router implements match() and add(); hono-base never reaches into router internals." \
    --category learned --source "$REPO:src/router.ts" >/dev/null
bh memory propose --type known_bug --repo "$REPO" --approve \
    --title "Trailing slash handling differs per router" \
    --content "RegExpRouter and TrieRouter disagree on /a/ versus /a; see the router tests before changing either." \
    --category learned --source "$REPO:src/router.ts:1-20" --note "found while reading tests" >/dev/null
bh memory propose --type repository_convention --repo "$REPO" \
    --title "Proposed: tests live beside sources" \
    --content "Unit tests sit next to the module they cover as *.test.ts." >/dev/null

bh task create --start --repo "$REPO" "Speed up router matching" \
    --description "Profile the routers and remove allocations on the hot path." >/dev/null
bh task checkpoint --summary "Profiled the three routers; the trie allocates per segment." \
    --next "Prototype a segment cache" --next "Re-run the router benchmarks" >/dev/null
bh task checkpoint --summary "Segment cache prototype passes the router tests." \
    --next "Measure with the benchmark suite" --next "Write the changelog entry" >/dev/null
bh task create "Document the router API" >/dev/null

paths=$(for f in "$@"; do printf '"%s",' "$REPO:$f"; done | sed 's/,$//')
now=$(date -u +%Y-%m-%dT%H:%M:%SZ)
for sid in s1 s2; do
    printf '{"schema_version":1,"event_type":"SESSION_STARTED","session_id":"%s","client":{"kind":"claude-code"},"occurred_at":"%s","payload":{}}' "$sid" "$now" | bh events ingest >/dev/null
    printf '{"schema_version":1,"event_type":"FILES_MODIFIED","session_id":"%s","client":{"kind":"claude-code"},"occurred_at":"%s","payload":{"paths":[%s],"tool":"Edit"}}' "$sid" "$now" "$paths" | bh events ingest >/dev/null
done

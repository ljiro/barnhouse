# ADR 0028: Denser after-edit context

- Status: accepted
- Date: 2026-12-03

## Context

After an edit, the hook listed each dependent on its own line with the
repository, full path, line and relationship repeated
(`- cs:services/auth/crypto.py:19 imports core/settings.py`). Lists for
widely imported files reached the 3,000-character cap and were cut, and a
session editing many files received a full list for every one (token
efficiency audit).

## Decision

1. **Grouped by directory**: one line per directory, relationships named
   once, files with their lines:
   `- backend:src/ — imports: server.ts:1; calls UserService.find: server.ts:3 (handle) inferred`.
   The JSON (`barnhouse context file --json`, `barnhouse_file_context`) is
   unchanged.
2. **Per-session cap**: a session gets full dependents lists for its first
   12 edited files; after that, each edit gets one line with the count and
   `barnhouse impact <file>`. Counted from the session's delivery records
   (`AgentStore::count_delivered`). Memories are not capped.

Not decided here: replacing the importer list with a count when an edit
changes no exported definition (roadmap 23e). Whether such importers matter
needs a replay of real commits, which the edit-context benchmark does not
do yet.

## Consequences

`scripts/edit-context-benchmark.py`, Phase 23c → 23d:

| Corpus | Median after-edit text | Largest | Co-change recall |
|---|---|---|---|
| TypeScript (hono, zod, ky) | 427 → 258 chars | 3,000 (capped) → 771 | 0.152 → 0.152 |
| Python (click, httpx, flask) | 587 → 312 chars | 2,885 → 1,501 | 0.37 → 0.37 |

Hook latency is unchanged (PostToolUse median 102 ms with edit-time context
on). Lists that used to be cut at the cap now fit whole.

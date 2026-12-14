# Phase 39 — Access, cost and docs: task pointers

Proposed 2026-12-11, approved 2026-12-12 (tasks; the roadmap's four decisions are not). 39a done: [report](../../performance/phase39a-hook-profile-2026-12-12.md). Roadmap:
[ROADMAP.md § Phase 39](../../architecture/ROADMAP_HISTORY.md#phase-39--access-cost-and-docs).
Shared rules: [Phase 37 README](../phase-37/README.md#rules-every-task-inherits-also-in-claudemd)
(worktrees, gate, concurrency test, migrations, no pushes).

Every performance task measures with `scripts/scale-benchmark.py --sizes
10000,100000`, each binary twice in the order before, after, after, before,
with nothing else running, and compares **every** metric. Tasks that touch
indexing or search also run `eval-at-parent.py` with and without
`--incremental` (scores must be identical, ADR 0034). None of this measures
agent task success.

| Task | Title | Agent size | Depends on | Overlaps |
|---|---|---|---|---|
| 39a | Profile the after-edit hook; add post-commit, RSS and startup metrics | Sonnet | — | `scripts/scale-benchmark.py` |
| 39b | Subagent-aware deliveries (`agent_id`) | Sonnet | — | `barnhouse-claude-code`, `edit_context.rs`, migration |
| 39c | Git call hygiene (bounded wait, one status per index, cache test) | Sonnet | 39a for timing | `barnhouse-repositories`, `index.rs` |
| 39d | Fixed per-hook costs (one connection, one config) | Sonnet | 39a | `agent.rs`, `edit_context.rs`, `index.rs` |
| 39e | Cache Git's hidden-change flags by index fingerprint | Sonnet | 39a | `index.rs`, `barnhouse-repositories` |
| 39f | Full walks change the file list in place | Opus-level design first | 39a | `pipeline.rs`, `index_store.rs` |
| 39g | Page cache for index connections | Haiku | 39a | `store.rs` |
| 39h | Database size breakdown, then shrink | Sonnet | — | migration if adopted |
| 39i | Hook text as facts | Haiku | — | `edit_context.rs` text only |
| 39j | MCP results under 50,000 characters | Haiku | — | `barnhouse-mcp` |
| 39k | Docs: ADR index, config reference, upgrade guide; `ui` help; diag env var | Haiku/Sonnet | — | docs, `cli.rs`, `diag.rs` |

Order: 39a alone first (it sets the numbers everyone else compares
against). Then in parallel where files do not overlap: 39b, 39h, 39i, 39j,
39k. 39c–39g touch the hook and index paths and run one at a time, each
benchmarked on an idle machine. 39b and 39f add migrations: never two
migrations on parallel branches.

## Briefs

- **39a.** Time each step of the after-edit hook at 100,000 files (p50 of
  ≥ 90 hooks, as in 38c-1): Git calls, database opens, ingest, refresh,
  sync, dependents query, delivery write. Add to `scale-benchmark.py`: the
  first after-edit hook and first search after a commit; peak RSS per
  command (`/usr/bin/time -l`); an async Read hook (startup alone). Output:
  a profile report in `docs/performance/` and a rebased baseline.
- **39b.** Read `agent_id`/`agent_type` from hook input; key deliveries and
  the "already delivered" check on (session, agent); record the agent on
  activity rows. Migration adds a nullable column (absent = main agent).
  Tests: parent and subagent each get the context once; old payloads
  without the fields behave as today. Concurrency test 30× (touches the
  delivery write). Report tokens per subagent session (more by design).
- **39c.** (1) `wait_timeout` after the kill in `barnhouse-repositories/src/lib.rs:251`
  instead of an unbounded `wait`; test with a fake slow Git. (2) Reuse the
  first `git status` in `index` for `verifiable` (`index.rs:1287`).
  (3) In a fresh `cp -R` of a 100,000-file repo, time `GIT_OPTIONAL_LOCKS=0
  git status` twice, then plain `git status`, then `barnhouse repo list`;
  document the result. No writes to Git's index.
- **39d.** Hook mode: open one read-write connection per process and pass
  it down; load config once; take remotes and default branch from the
  stored repository row (refreshed by `index`/`repo`). Keep ADR 0053's
  one-transaction rule and its retry loop.
- **39e.** Cache the results of the attributes `ls-files`, `git var -l`
  and `ls-files -v` keyed on `.git/index` (blake3 of the file, avoids
  racy mtime) plus the attribute files' stats, in a workspace cache file
  written atomically. Measure only if 39a shows these calls matter.
- **39f.** Design note first (as 38c): diff a walk against the baseline
  and use `refresh` for small changes; full rewrite above a threshold.
  Journal and previous-state rules must hold for walks.
- **39g.** Profile cold index at 100,000; then `PRAGMA cache_size` on index
  and walk connections only. Report RSS next to time.
- **39h.** `dbstat` (or `sqlite3_analyzer`) on a copy of the 100,000-file
  database; report the top tables and indexes. Propose a change only for
  the largest, with its migration cost on a 100,000-file database.
- **39i.** Rewrite the Stop nudge, before-edit and SessionStart texts as
  statements of fact; keep `one_line` for untrusted text and keep
  `edit-context-benchmark.py` co-change recall. No offline effect claim.
- **39j.** Run `scripts/mcp-result-sizes.py` at budgets up to the MCP
  maximum and with `expand`; count results over 50,000 characters. If any:
  cap or declare `_meta["anthropic/maxResultSizeChars"]` (verify in the
  Claude Code MCP docs first). Test both result eras.
- **39k.** `docs/decisions/README.md` (number, title, status, phase for
  0001–0059); `docs/guides/configuration.md` with a test or script that
  checks it against `schemas/config.v1.schema.json`; `docs/guides/upgrading.md`
  (0.1.0 → 0.2.0, drawn from the CHANGELOG upgrade notes); `ui` help text
  lists view 8 Graph; `BARNHOUSE_DIAG_MIN_MS` read in one place and applied
  to the index-lock records too (or document why not).

Not tasks (need the user's explicit yes): the four decisions listed in the
roadmap section, and anything that writes to a user's Git repository or
agent settings.

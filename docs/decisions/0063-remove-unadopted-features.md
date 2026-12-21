# ADR 0063: Remove measured, never-adopted opt-in features

- Status: implemented (0.2.0); keys accepted and ignored, no migration
- Date: 2026-12-14
- Phase: 40 (roadmap decision 4, approved 2026-12-14)

## Decision

Remove six retrieval features that were built as opt-in, measured, and never
turned on by default. None changes a packet with default settings, so the
removal changes no default output (checked below).

| Key | Built in | Evidence it was not adopted |
|---|---|---|
| `[context] similar_commits` | [0035](0035-similar-past-commits.md) (in 0.1.0) | Better on tuning and held-out sets, no significant pooled change on the frozen sets; about +340 tokens per packet at 8,000 |
| `[context.ranking] change_frequency` | [0051](0051-change-frequency-prior.md) | Frozen recall@10 +0.030 at 2,000 (p = 0.026), no change at 8,000, MRR -0.04 at both, +9% tokens at 8,000; not confirmed |
| `[context] similar_commits_gate` | [0036](0036-one-pass-selection-and-retrieval-experiments.md) | No measured gain; only meaningful with `similar_commits` |
| `[context] test_links` | 0036 | No measured gain |
| `[context] centred_snippets` | [0043](0043-centred-snippets-and-shown-lines.md) | No significant change |
| `[context.ranking] agent_access` | [0056](0056-agent-access-prior.md) | Not measurable offline; no real activity logs to replay; no benefit shown |

`one_pass_selection`, `early_stop`, `memory_index`, `prompt_time` and
`session_end_nudge` stay: they are defaults or product features, not
experiments.

## What was removed

- **Code**: `context/snippet.rs`, `context/test_links.rs`, `context/history.rs`
  (similar-commit fusion, history gate, change-frequency normalisation); the
  scoring fields `change_frequency` and `agent_access` of `ScoreWeights` and
  `ScoreBreakdown` (they were already left out of stored packets when 0);
  `ContextStore::agent_access` and `database/src/access_prior.rs`; the
  `HistoryStore` port, `database/src/history_store.rs`, `domain/src/history.rs`;
  `sync_history` and its helpers in `application/src/index.rs` (so
  `barnhouse index` and the refresh paths no longer run `git log`);
  `GitInspector::recent_commits` with `CommitLogRequest`, `CommitRecord`,
  `COMMIT_PATHS_MAX` and `repositories/src/log.rs`. Nothing else used
  `recent_commits`.
- **Scripts**: `scripts/access-prior-replay.py`. Benchmark scripts and result
  files under `docs/performance/` stay as the record.
- **Tests** of those features. The concurrency test that re-read history
  while a commit landed now checks that the index ends at the new commit.

## Configuration compatibility

Config structs use `deny_unknown_fields`, so deleting a field would make an
existing `config.toml` fail to load. The six keys stay in the schema as
deprecated (`"deprecated": true`, described as "Removed in 0.2.0 (ADR 0063):
accepted and ignored") and are not serialised when they hold their old
default (false / 0), so a rewritten config no longer carries them. A key set
to a non-default value loads, is ignored, and produces the warning
`removed in 0.2.0, ignored: delete this line (see ADR 0063)` in `doctor`,
`config show` and workspace status, as for `orchestration`. Out-of-range
values of the two weights are no longer validated, since nothing reads them.
The JSON schema and `docs/guides/configuration.md` were regenerated.

## Data

No migration. The history tables of migration 0015 (`history_state`,
`history_commits`, `history_commit_files`, `history_fts`) and their indexes
(0019) stay; existing rows are neither read nor updated, and `db maintain`
still compacts them. A future migration may drop them once the release has
shipped; until then a rollback to 0.1.0 still finds the schema it expects.

**Measured 2026-12-21 (42P5).** On the Django benchmark database upgraded from 0.1.0 (default configuration), the history objects take 40,960
bytes, 0.050% of the database (81,932,288 bytes); with `context.similar_commits = true` they take 1,314,816 bytes (1.575%). Both are below
the rule's thresholds (5% or 10 MB), so no migration is written for them alone; they go with the next migration needed for another reason.
Report: `docs/performance/phase42p5-history-tables-2026-12-21.md`.

## Evidence the default output is unchanged

Built a release binary at `c4ffe1f` ("before") and one at the removal
("after"), both run with default configuration against a hono clone at
`717dc17c` (plus zod) with `context compile --no-store`:

- The first 20 tasks of `fixtures/eval/public-ts.json` at 2,000 and 8,000
  tokens, in Markdown and `--json`, plus six extra calls (`--repo`,
  `--no-code`, `--no-dependencies`, `--seed`, `--no-memories`, 4,000 tokens):
  92 outputs, **0 differ** after removing the footer packet id and, in JSON,
  the packet id and `created_at`. Both binaries ran on one index; separate
  fresh indexes differ only in snapshot ids.
- A unit test (`removed_keys_leave_packets_unchanged`) sets all removed keys
  and compares the packet with the default one; a config test checks that
  each key loads, warns, round-trips and is silent when set to its old
  default.

## What is not known

- No retrieval measurement was repeated; the claim is only that defaults
  produce the same packets. Users who set `similar_commits = true` lose its
  ranking effect on upgrade (it was not confirmed to help).
- Agent task success was never measured for any of these features.

## Consequences

- About 5,000 fewer lines of code, tests and scripts, one fewer Git subprocess per index, and no
  stored commit text maintained.
- Configurations that set the keys keep loading; the CHANGELOG lists the
  removal and the unused tables.

# Performance

Published measurements:

- [Baseline, 2026-12-01](baseline-2026-12-01.md): indexing time, database size
  and retrieval quality on three public TypeScript repositories (60 tasks from
  real commits). Barnhouse currently retrieves the right files **less often**
  than a grep-style baseline; see the report for why. (0.1.0 era; see [release-0.2.0-vs-0.1.0-2026-12-15.md](release-0.2.0-vs-0.1.0-2026-12-15.md) for current numbers)

- [Retrieval quality, Phase 11](retrieval-2026-12-01.md): before and after
  on the same tasks plus a held-out set; now above the grep baseline on MRR
  and recall@10 at an 8,000-token budget, still below it on recall at 2,000.

- [Python and call graphs, Phase 12](python-2026-12-02.md): Python corpus
  (click, httpx, flask) before and after native Python parsing; TypeScript
  regression check.

- [Always-fresh index, Phase 13](freshness-2026-12-02.md): time for a
  hook-reported edit to reach search and trace, query cost of the freshness
  check, concurrent hooks and interrupted refreshes.

- [Edit-time context, Phase 14](edit-context-2026-12-02.md): how often the
  after-edit dependents name the other files a real commit changed, text
  size, hook latency (offline; agent outcomes not measured).

- [Token efficiency audit and Phase 22](token-efficiency-2026-12-03.md):
  where packets, MCP results and hook injections spend tokens; real
  (`o200k_base`) packet sizes before and after honest accounting.

- [Honest evaluation, Phase 26](honest-eval-2026-12-04.md): every task at
  its parent commit with paired intervals; Phases 22–25 re-measured; frozen
  held-out sets. **Supersedes the absolute retrieval numbers of earlier
  reports**, which were measured at a commit containing each change.

- [Similar past commits, Phase 29a](similar-commits-2026-12-04.md):
  ranking files changed by past commits whose messages match the task.
  Better on tuning and held-out sets; no significant pooled change on the
  frozen sets (TypeScript better); off by default.

- [Agent-access prior, Phase 37d](agent-access-2026-12-11.md)
- [Retrieval experiments, Phase 29](phase29-retrieval-2026-12-08.md):
  one-pass selection raises MRR on the frozen sets (now default), at the cost
  of fewer signature lines; per-repository history statistics, test links and
  the generic-query gate did not help.

- [Go, Phase 19](go-2026-12-03.md): Go corpus (gin, chi, cobra) before and
  after native Go parsing; TypeScript and Python regression check.

- [Live-agent A/B pilots, Phase 27](live-ab-2026-12-05.md): headless Claude
  Code on bug fixes with and without Barnhouse. Both pilots hit a ceiling
  (36/36 passed, no Barnhouse tool calls), so no result on agent success yet;
  edit-time context did reach the model.

- [0.2.0 against 0.1.0, Phase 41l](release-0.2.0-vs-0.1.0-2026-12-15.md): frozen retrieval sets, hot paths on four workloads, the upgrade
  path, known costs and the verdict by the rule written beforehand (raw files in `results/release-0.2.0/`; candidate timings in
  `results/phase-41-timed/`).

- [Phase 41c timings](results/phase-41-timed/) (raw JSON, two runs per arm, no separate report; decisions in
  [ROADMAP_HISTORY](../architecture/ROADMAP_HISTORY.md#phase-41--finish-verify-narrow)): 39g page cache (`39g-*`, dropped), 41a
  attribute-limited freshness (`41a-filter-*` and `41a-control-*`, kept; [ADR 0066](../decisions/0066-attribute-limited-freshness.md)), 41b restricted
  discovery (`41b-part2-*` kept) and parallel walk (`41b-part1-*`, dropped).

- [Real-repository `search`, Phase 41e](phase41e-real-search-2026-12-18.md): why `search` takes 154 ms on Django and 76 ms on Terraform
  against 32 ms on a 10,000-file synthetic tree: one `git status` (stale index stat data, untracked scan of thousands of directories);
  breakdown, Git's untracked cache measured (33 / 27 ms), two candidate tasks (raw files in `results/phase41e/`).

- [Phase 41d step 1: share of `build_graph` in the Python/Go after-edit hook](phase41d-build-graph-share-2026-12-18.md): 4.5% on Django
  (13 of 285 ms), 40% on Terraform (70 of 173 ms); under the 0.5 rule written first, so 41d is dropped (raw files and the temporary timing patch in
  `results/phase41d/`).

- [Phase 40 results](phase40-results-2026-12-14.md): agent ergonomics, lean output and hot paths, before
  (`c8fea25`) and after on synthetic 10,000/100,000-file trees, Django and Terraform; the 40j bisect that
  found a dropped foreign-key index (fixed by migration 0022); cold index +15–24% as the standing cost.

- [Affected tests and documentation files (35d leftover)](affected-tests-docs-2026-12-10.md), 2026-12-10.
- [Edit hook latency, Phase 34a](hook-latency-2026-12-08.md), 2026-12-08.
- [Lookup indexes and the slow first open (Phase 38d)](lookup-indexes-2026-12-11.md), 2026-12-11.
- [Phase 30b–c: affected tests and users of removed code](result-contracts-2026-12-08.md), 2026-12-08.
- [Phase 35 measurements: centred snippets and session repeat share](phase35-snippets-session-2026-12-09.md), 2026-12-09.
- [Phase 35c measurements: early stop](phase35c-early-stop-2026-12-09.md), 2026-12-09.
- [Phase 39a: where the after-edit hook spends its time](phase39a-hook-profile-2026-12-12.md), 2026-12-12.
- [Phase 39b: deliveries per agent](phase39b-subagent-deliveries-2026-12-12.md), 2026-12-12.
- [Phase 39c: Git call hygiene](phase39c-git-calls-2026-12-13.md), 2026-12-13.
- [Phase 39d: the edit refresh keeps the stored remote and default branch](phase39d-hook-fixed-costs-2026-12-13.md), 2026-12-13.
- [Phase 39e: Git's index-derived flags kept between processes](phase39e-flag-cache-2026-12-13.md), 2026-12-13.
- [Phase 39f: full walks change the file list in place](phase39f-in-place-walk-2026-12-13.md), 2026-12-13.
- [Phase 39h: what the database is made of](database-size-2026-12-12.md), 2026-12-12.
- [Phase 39j: MCP results against Claude Code's 50,000-character limit](mcp-result-limits-2026-12-12.md), 2026-12-12.
- [Phase 40h: Python, Go and busy-workspace benchmark workloads](phase40h-workloads-2026-12-14.md), 2026-12-14.
- [Phase 41e-C2 timed: `search` without the untracked scan (ADR 0069)](phase41e-c2-timed-2026-12-18.md), 2026-12-18.
- [Task 41f: cold-index cost of migration 0021's indexes, and the cold-index memory](phase41f-cold-index-2026-12-18.md), 2026-12-18.
- [Scale after Phase 28](scale-2026-12-08.md), 2026-12-08.
- [Dirty queries and one `git status` (Phase 34d)](scale-2026-12-09-dirty.md), 2026-12-09.
- [Context compile at scale (Phase 34c)](scale-2026-12-09.md), 2026-12-09.
- [Refresh without copying the file list (Phase 38c-2)](scale-2026-12-11.md), 2026-12-11.

Reproduce with `scripts/benchmark.sh`, `scripts/freshness-benchmark.py`,
`scripts/edit-context-benchmark.py`, `scripts/packet-tokens.py`,
`scripts/mcp-result-sizes.py`, `scripts/mcp-result-limits.py`, `scripts/eval-at-parent.py` and
`scripts/compare-evals.py`, `scripts/scale-benchmark.py` ([scale baseline](scale-2026-12-07.md))
(raw results in `results/`), and `scripts/live-ab.py` (runs paid headless
Claude Code sessions; results go to its `--out` directory). No other
performance claims are made.

## Memory and throughput controls in place (indexing)

- Bounded worker pool (`indexing.max_parallel_parsers`) and bounded channels.
- At most one file's bytes per worker; files above `indexing.max_file_size_bytes`
  are stream-hashed, never loaded or parsed.
- Syntax trees are dropped immediately after extraction; source text is not stored.
- Unchanged files (same size and mtime, outside a 2 s racy window) are not read.
- Writes are batched (256 entries per transaction) with prepared statements.

## Known memory cost

The change-detection baseline holds one small record per file of the
repository being indexed.

## Retrieval evaluation

`barnhouse eval <dataset.json>` measures packet quality against a grep-style
baseline on your own labeled tasks (see docs/api/cli.md). Datasets can be built
from real Git history with `scripts/generate-eval-dataset.py`. Results describe
the dataset and machine they were run on.

## Timing protocol (paired runs; 42P2 ruling, 2026-12-20)

Per-run p50s of one binary can fall into two modes (about 175 and 290 ms on Terraform) because machine state lasts for a whole run, so two single-arm runs cannot be compared. The protocol:

1. **Pairing.** When both arms share a schema, use `scripts/paired-bench.py`: one clone indexed once, the binaries alternating inside every sample, with the order reversed every sample (B A, A B, B A, ...), and the starting binary rotating per run (40 samples per binary per command per run). It first checks that every binary opens the shared workspace and that the outputs match (only the packet's top-level `id`, `created_at` and `parent_id` may be masked; any other volatile path counts as a difference). When a migration separates the arms, use separate workspaces in ABBA order. Hooks mutate the repository, so they stay as separate-arm runs. `--impact LABEL=PATH#QUALIFIED` (repeatable) adds the command `impact_LABEL` (`impact app:PATH#QUALIFIED --depth 1 --json`) to the same protocol.
2. **Five runs per arm**, under `caffeinate -is`, with nothing else building or benchmarking; the script records the load average at the start of each run. `paired-bench.py` strips every `BARNHOUSE_*` variable from the environment; `scale-benchmark.py` strips only `BARNHOUSE_WORKSPACE` and `BARNHOUSE_LOG`.
3. **Warm-up.** 5 untimed calls of each command per binary after `index` and before sampling (`paired-bench.py --warmup 5`; `scale-benchmark.py` does the same in its query scenarios).
4. **Decision for paired runs.** For each command and run r, let d_r = AFTER p50 − BEFORE p50 from the same run. Let D be the median of
   d_r. Let S be the paired spread, max−min of d_r. Let M be the median of the BEFORE per-run p50s. Read a task rule's "spread" as S, not
   as the spread of absolute p50s. A command **improves** if all N runs have d_r < 0, |D| > S, and |D| > the rule's floor (default 2%) × M.
   It **worsens** under the same three conditions with d_r > 0. Anything else is **no change**. The median per-sample ratio, and the
   max−min of absolute p50s ("machine-state spread"), are diagnostics only.
5. **Validity gate for paired runs** (replaces the 20% absolute-spread gate). The brief names, before measuring, a negative-control
   command that the change does not touch (default `search` for graph or trace changes). The run is valid only if (a) outputs are
   identical across binaries (allow-listed masks only), and (b) the control's |D| ≤ max(1% × its M, 1 ms) and its d_r are not all one
   sign. If the change touches every timed command, the brief names a different control or calls the architect before measuring. If the
   run is invalid, stop and call the architect. 42P8: `paired-bench.py` prints, per command and per binary against the first one: d_r (ms
   and % of that run's BEFORE p50), D, S, M, the count of runs faster and slower, the verdict, and, with `--control NAME`, the control
   check (ok / FAIL with the reason). It writes the same fields to `summary.json` under `paired`, and keeps the old gate only as the
   diagnostic `machine_state_spread_pct`.
6. **Separate-arm runs** (a migration between the arms; hooks) keep the old rule and the 20% absolute-spread gate. If the gate trips,
   call the architect.

*History.* Items 4–6 replace the first version of this protocol (which judged paired runs by the spread of absolute per-run p50s and
dropped 42P2 when that gate tripped). The architect amended it on 2026-12-20 after seeing the 42P2 re-run, openly: see "Architect ruling
on the paired re-run" in `docs/tasks/phase-42/42P2-go-module-rows.md`.

## To do

Larger fixtures, peak memory, files/s and symbols/s, more languages once
indexed, and agent A/B tasks that the agent cannot solve from memory (Phase 27).

# 42P4 half-narrow Python impact: timing under the architect's ruling (2026-12-21)

Clerk report. Timing lane only; nothing else built or benchmarked during the runs (reviewers read only). Task:
`docs/tasks/phase-42/42P4-half-narrow.md` (Parts 1 and 3, and `## Architect ruling on the timing protocol (2026-12-21)`, steps 1–7).
Raw files: `docs/performance/results/phase42p4/` (copies; the scratchpad originals are named in each section).

**Verdict (step 6): KEEP.** Arm A keeps, arm B does not fail, arms C and D do not fail (`mixed` not required: classification
below), the control check is ok, and tests 1–6 are green on `e012767`. Nothing was rerun; no escalation band was hit.

**Part 1 (Go, step 7): ESCALATE.** Post-42P2 `build_graph` is 26.5% and 26.7% of the Terraform hook p50 (band 20–30%). The
rule says escalate with the numbers; the architect decides. Not measured: see the end.

## Binaries

| Arm | Path | Commit | sha256 (checked before timing) |
|---|---|---|---|
| BEFORE | `$SCRATCH/bin/bh-before` | `fca1284` | `bc2e4f5563fd79ec7f7c23b65d2c2bc7834b67eb17175047338c4c2536e9600b` |
| AFTER | `$SCRATCH/bin/bh-after` | `e012767` | `b57672918e6bd235af2294a38714a7ac733fd82c6d0465a0d7e35d2cbb160811` |
| Instrumented (Part 1 only) | `$SCRATCH/target-42P4-go/release/barnhouse` | 42P4 Part 1 patch, scratch worktree `wt-42P4-go` (base commit not re-checked by me) | `8ea8d19fb9e5ecbec2147e8797995599528ba16023bbc5baf141bc70353562a5` (matches the brief) |

`$SCRATCH` = `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/f970f893-e290-47cf-9e0a-865be8e6dd2b/scratchpad`
(the brief's scratchpad; it differs from the session's own scratchpad, and the brief's path is the one used).

Step 1: `just before-binary fca1284 $SCRATCH/bin/bh-before` and `just before-binary e012767 $SCRATCH/bin/bh-after` built, exit 0 (log
`results/phase42p4/logs/build.log`). `just same-binary` printed the two different shas and "different binaries".

Step 2 clones (full clones): `django` `git rev-parse HEAD` = `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd` (matches);
`terraform` = `ff79b3b490ca06ec4acc0003212f46a0e89c9008` (matches). Log: `logs/clone.log`. No retry needed.

Test gate before timing (step 3 requirement), on `e012767` in worktree `$SCRATCH/wt-e012767` (target `$SCRATCH/target-p4-tests`):
`native::tests::half_narrow_runs_and_never_fills_the_call_cache`, `half_narrow_falls_back_to_the_full_index`,
`half_narrow_impact_is_byte_identical_to_the_full_index`, `half_narrow_matches_on_an_incrementally_updated_index` (4 passed);
`python::tests::symbol_name_is_the_last_qualified_segment`, `ecma::tests::symbol_name_is_the_last_qualified_segment` (passed; the name
invariant, test 5). Log: `logs/tests-e012767.log`. Verdict-time tests 1–6, `cargo test --workspace` (exit 0, 0 failures across all
crates) plus `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1` once: `logs/tests-workspace.log`.

## Arm C/D classification (recorded before timing, step 4)

Arm D symbol (orchestrator's choice, checked by me with `git grep` in the pinned Django clone, HEAD `56b3b1bf02`):
- `git grep -nw "def resolve_lookup_value"` → `django/db/models/sql/query.py:1305:    def resolve_lookup_value(self, value, can_reuse, allow_joins, summarize=False):` (exactly 1).
- `git grep -nF "resolve_lookup_value(" -- '*.py'` → `query.py:1305` (the def), `query.py:1317` and `query.py:1553` (2 call sites, both `.py`).
- `git grep -lw resolve_lookup_value -- '*.js' | wc -l` → 0.

Arm C classification: `git grep -lE '\.get\(' -- '*.js' | wc -l` → **5** (nonzero). So arm C is the mixed-caller fallback case, and
the `mixed` command was **not** added.

Note on the discarded selection attempts: my own first symbol-search scripts used `git grep -w` and `\b`, which do not match word
boundaries in this git grep, so their counts were wrong and they produced false candidates. They were stopped at the orchestrator's
instruction and their output is not used. The Python check of five false candidates (`_path`, `contains`, `date`, `tag`, `title`)
is in `logs/arm-d-candidates-python-check.out`; none meets the criteria (2–5 definitions, or 5 to 965 call sites), which confirms
the choice was not made from that search.

## Load (uptime / `vm.loadavg` at each run start)

- Hook runs (1-min load at start): Django run1 BEFORE 3.03, run2 AFTER 2.45, run3 AFTER 2.09, run4 BEFORE 1.83, run5 BEFORE 2.33,
  run6 AFTER 1.89; Terraform run1 BEFORE 2.11, run2 AFTER 1.63, run3 AFTER 1.53, (runs 4–6: see `logs/hook-runs.log`).
- Paired runs, start of each run (1-min): 1.72, 1.86, 1.50, 1.60, 1.23.
- Part 1 Go runs (from `uptime`): 6.68, 4.51, 3.88. This is higher than the other lanes: see the note at the end.

## Step 3: hooks, arms A and B

Command (each run, `caffeinate -is`, order BEFORE AFTER AFTER BEFORE BEFORE AFTER per repository; all 6 Django, then all 6 Terraform):

```
python3 -I -B scripts/scale-benchmark.py --barnhouse <bin> --out <file>.json --sizes '' --repo <clone> --edit-ext <ext> --git-state refreshed --samples 90
```

Script: `tools/run_hooks.sh`. Raw: `hook/*.json`, log `logs/hook-runs.log`.

Per-run `after_edit` p50 (ms), from each run's JSON:

| Repo | BEFORE runs (1, 4, 5) | AFTER runs (2, 3, 6) |
|---|---|---|
| Django `.py` (arm A) | 290.2, 291.4, 290.9 | 111.3, 110.6, 111.2 |
| Terraform `.go` (arm B) | 140.5, 140.0, 139.9 | 138.3, 140.2, 138.5 |

Arithmetic (`tools/arm_ab.py`, output `hook/arm-ab.out`):

- Django (arm A): mB = 290.83, S_B = 1.20 (max−min of BEFORE p50s). mA = 111.03. mB − mA = **179.80 ms (61.8% of mB)**.
  Keep threshold = max(S_B 1.20, 1.2 ms, 5% × mB = 14.54) = 14.54 ms; 179.80 > 14.54 → **keeps**. Escalation band 3.3%×mB = 9.60 ≤ diff < 14.54: not hit.
- Terraform (arm B): mB = 140.13, S_B = 0.60. mA = 139.00. mA − mB = −1.13 ms. Fail threshold = max(S_B 0.60, 2% × mB = 2.80) = 2.80;
  −1.13 is not > 2.80 → **does not fail**. (Arm B's AFTER spread is 1.9 ms, larger than the difference; the difference is within noise.
  As the ruling says, arm B guards the shared path and does not test the half path.)

Gates (20% range of the per-run p50s, median-relative): Django BEFORE 0.4%, AFTER 0.6%; Terraform BEFORE 0.4%, AFTER 1.4%. All ok, no run invalid.

Hook output checks (`hooks.after_edit.with_output`, `hooks.pre_edit.with_output`, `hooks.stderr_count`):
- Django: after_edit with_output = 28 in all 6 runs; pre_edit = 0 in all 6 runs; stderr_count = 0 in all runs.
- Terraform: after_edit with_output = 54 in all 6 runs; pre_edit = 0 in all 6 runs; stderr_count = 0 in all runs.
- **Reading of the wording:** the ruling says "`after_edit.with_output` and `pre_edit.with_output` must be equal in all 6 runs". Read literally
  as pre equal to after, it can never hold (0 vs 28 or 54), so I applied it as "each field constant across the 6 runs of a repository",
  which both fields are. Flagged for the architect; the verdict above uses this reading. Byte identity of the text rests on tests 1–4, not on
  this check.

## Step 4: `impact`, arms C and D (paired)

Self-test first: `python3 -I -B scripts/paired-bench.py --selftest` → all checks ok, "selftest: passed", exit 0 (`--impact` parse check included).

Command (run once, `caffeinate -is`, background, log `paired/run.log`; exit 0):

```
python3 -I -B scripts/paired-bench.py --barnhouse $SCRATCH/bin/bh-before --barnhouse $SCRATCH/bin/bh-after --repo $SCRATCH/bench-cache/django --target django/db/models/query.py --impact common=django/db/models/query.py#QuerySet.get --impact rare=django/db/models/sql/query.py#Query.resolve_lookup_value --samples 40 --warmup 5 --runs 5 --control search --floor-pct 2 --out $SCRATCH/timing/p4/paired
```

Raw: `paired/run-1.json` … `run-5.json`, `paired/summary.json`, `paired/run.log`. Copies in `results/phase42p4/paired/`.

Outputs identical across binaries after the allow-listed masks in `trace` and `context_compile` (`$.data.created_at`, `$.data.id`), and
identical for `search`, `memory_search`, `impact_common` and `impact_rare`. No `paired-bench` error, no invalid output.

Per-command paired result (AFTER − BEFORE, ms; floor 2% × M):

| Command | d_r (5 runs) | D | S | M | Verdict (floor 2%) | Rule |
|---|---|---|---|---|---|---|
| `impact_common` (`QuerySet.get`) | +4.61, +3.87, +3.78, +4.89, +3.97 | +3.97 (+1.0%) | 1.11 | 414.7 | no change | C: does not fail |
| `impact_rare` (`Query.resolve_lookup_value`) | −180.03, −178.50, −179.40, −179.37, −179.34 | −179.37 (−43.3% of M 413.8) | 1.53 | 413.8 | improves | D: does not fail |
| `search` (control) | −0.22, +0.86, +0.14, +0.05, +0.13 | +0.13 | 1.08 | 159.3 | no change | control |
| `trace` | +0.07, +0.24, −0.21, −0.22, −0.12 | −0.12 | 0.46 | 234.6 | no change | diagnostic |
| `context_compile` | −0.08, +0.06, −0.39, −0.33, −0.42 | −0.33 | 0.48 | 242.5 | no change | diagnostic |
| `memory_search` | −0.10, +0.02, +0.00, −0.08, +0.02 | +0.00 | 0.12 | 4.7 | no change | diagnostic |

Control check: `search` |D| = 0.13 ms ≤ max(1% × 159.3 = 1.59, 1 ms) = 1.59 ms, and its d_r are not all one sign → **ok**.

Arithmetic for C: worsens needs all 5 d_r > 0 (true), D > S (3.97 > 1.11, true), **and** D > 2% × M = 8.29 ms (3.97 ≤ 8.29, false) → verdict
no change → **does not fail**. The common-name query is nevertheless about 4 ms (≈1%) slower in all 5 runs. This is below the
rule's floor and is reported, not explained.

Arithmetic for D: the rare-name query is 179 ms faster (−43%) in all 5 runs, so it improves; not required.

## Step 6: verdict

- Arm A keeps (61.8% improvement, step 3): **yes**. Arm B does not fail: **yes**. C and D do not fail (`impact_common` no change,
  `impact_rare` improves; `mixed` not required): **yes**. Control `search` ok: **yes**. Tests 1–6 green on `e012767`: **yes**
  (tests 1–4 targeted, 5 name invariant, 6 `cargo test --workspace` plus the concurrency test once).
- Escalation band and invalid conditions: none (clone SHAs match; hook gates pass; with_output read as above; paired exit 0).

**KEEP** (`e012767` stays). No DROP was applied. No commit was made and the board was not edited, per the brief.

## Step 7: Part 1, Go `build_graph` after 42P2 (attribution)

Instrumented binary `8ea8d19f…62` (sha checked). Commands (`caffeinate -is`, sequential; `tools/go_extract.py`, raw `go/*.json`,
log `go/go-runs.log`, extraction `go/extract.out`):

```
python3 -I -B scripts/scale-benchmark.py --barnhouse $SCRATCH/target-42P4-go/release/barnhouse --out <file> --sizes '' --repo <clone> --edit-ext <ext> --git-state refreshed --samples 90 --profile
```

Terraform `.go` run 1 and run 2, Django `.py` run 1 (diagnostic only).

| Span / value (p50 ms unless noted) | Terraform run 1 | Terraform run 2 | Django run 1 (diagnostic) |
|---|---|---|---|
| `after_edit` hook p50 | 143.3 | 142.2 | 110.7 |
| `build_graph` | 38.04 | 37.95 | 13.22 |
| `graph.go_modules` | 0.94 | 0.93 | (not on Python path) |
| `graph.resolve` | 36.80 | 36.77 | 4.62 |
| `graph.read_files_imports` | 12.02 | 11.95 | 10.52 |
| `refresh` | 62.46 | 62.64 | 70.44 |
| `impact.total` | 70.38 | 70.00 | 32.41 |
| `COUNT graph.resolve_edges` (mean) | 126,827 | 126,827 | 0 |
| `with_output` / `stderr_count` | 54 / 0 | 54 / 0 | 28 / 0 |
| **build_graph share of hook p50** | **26.5%** | **26.7%** | 11.9% |

How the share was computed: `build_graph` p50 from the `after_edit_profile` of the same run, divided by that run's `after_edit.p50_ms`
(×100). The span p50 and the hook p50 are different statistics over the same 90 samples; the ratio is the number the rule names.

Part 1's rule (written before measuring): ≥30% → write a Go task; 20–30% → **escalate with the numbers**; <20% → record and close.
Terraform runs fall in **20–30%**, so the result is ESCALATE. The Django diagnostic (11.9%) is for information only; the rule is written for
Terraform.

Attribution of the Django after-edit hook (step 5, folded into this run; instrumented build; `impact.narrow` appears in place of the
call index path). This run is the instrumented build, not the AFTER binary. I checked only that `e012767` is an ancestor of `main` (`4368080`);
I did not verify the instrumented binary's base commit, so the numbers are close to, not identical with, `bh-after`: `after_edit` p50 110.7 ms against AFTER's 111.03 ms mean. Spans (p50 ms): `refresh` 70.44 (of which
`git status --porcelain=v2 --branch` 59.45, `git rev-parse` 3.32, `git var -l` 4.88); `impact.total` 32.41 (`impact.narrow` 23.96,
`build_graph` 13.22 of which `graph.read_files_imports` 10.52 and `graph.resolve` 4.62); `db.open`, config <1.

## Not measured

- Common-name cost on the **mixed** fallback path beyond arm C (arm C is the fallback case; its +4 ms is the only datum).
- TS/JS benefit (TS/JS keys are always on the full path by design of this change; no timing).
- Go edits that change a function (the full call index for Go); Part 1 measures the Go build graph only, not the Go call index.
- Clippy and `cargo fmt --check` on `e012767` were **not** run by me (the verdict used tests only; the brief's gate includes them).
- Byte identity of hook text beyond tests 1–4 (the hook timing does not prove it, per the ruling).
- Attribution on the exact AFTER binary (the Django profile is from the instrumented build).
- Machine state: the Part 1 Go runs started at load 6.68 (1-min), higher than the other lanes (≤3.0 at the start of each hook or paired run). The
  Terraform runs' p50s (142–143 ms) agree with each other, and the Django diagnostic is outside the rule, but the Go share was measured under
  higher load and the architect should weigh that.
- No `docs/tasks/BOARD.md` edit, no commit, no ADR, no `changelog.d` fragment.

## Worktrees and scratch

- `$SCRATCH/wt-e012767` (worktree at `e012767`, used for tests) remains; I could not remove it because `git worktree remove` is
  denied to the clerk. Remove it after review (`git worktree remove $SCRATCH/wt-e012767`).
- The `before-binary` recipe removed its own worktrees (the shell guard allowed the recipe's internal cleanup).

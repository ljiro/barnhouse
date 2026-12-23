# 42P9 timing: partial report (stopped by user order)

**Verdict: NO VERDICT.** Arm G (paired Go) did not finish (3 of 5 runs). The user ordered a stop, so the rule was not applied to the full set. Arms A and B are complete. The mechanical numbers are below for the architect.

## Binaries (plain release, separate target dirs, `just same-binary`: "different binaries")
- BEFORE `f37d875` (worktree `$S/wt-before-42P9`): `$S/bin/bh-before-f37d875`, sha256 `e9ecd2f32ba8ef5a0ed4d6be886ce932e0558b6ed45959f3f203500396d45407`
- AFTER `e7337e3` (worktree `$S/wt-42P9`): `$S/bin/bh-after-e7337e3`, sha256 `8f217435c85217a515a18ba74450b7e6f24dd41a19b6d9f6009a6da0aacc7db7`
- Re-checked sha256 before timing: unchanged.
- `$S` = `/private/tmp/claude-501/-Users-liammorales-Projects-barnhouse/36bba44f-ccc1-462f-af3f-5d378bf35a9a/scratchpad`

## Clones (full, pins checked)
- Django `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`: `$S/bench-cache/django-full2` (HEAD = pin, clean).
- Terraform `ff79b3b490ca06ec4acc0003212f46a0e89c9008`: `$S/bench-cache/terraform-full5` (detached at pin, clean).

## Load gate
The driver `$S/42P9-timing/run-all.sh` waited until the 1-min load was ≤ 3.0 before each hook run. Start loads (log `$S/42P9-timing/run-all.log`): 2.70, 2.73, 2.98, 2.80, 3.00, 2.91 (Django runs 1–6); 2.79, 2.77, 2.97, 2.98, 2.81, 2.83 (Terraform runs 7–12). The paired run started at 2.77, but its third internal run began at a 1-min load of 3.9 (see below).

## Hook arms (scale-benchmark, `--samples 90`, `--git-state refreshed`, `--sizes ''`)
Order: BEFORE AFTER AFTER BEFORE BEFORE AFTER. Per-run `hooks.after_edit.p50_ms`:

| Arm | BEFORE runs (p50 ms) | AFTER runs (p50 ms) |
|---|---|---|
| A Django `.py` | 120.2 (run 1), 120.1 (run 4), 119.9 (run 5) | 121.7 (run 2), 118.1 (run 3), 118.4 (run 6) |
| B Terraform `.go` | 151.2 (run 7), 150.7 (run 10), 151.3 (run 11) | 118.8 (run 8), 116.1 (run 9), 118.2 (run 12) |

Derived numbers (script `$S/42P9-timing/rule.py`, summary `$S/42P9-timing/hook-summary.json`):
- Arm A: mB = 120.07, mA = 119.40, S_B = 0.3, mB − mA = 0.67 ms. Keep threshold max(0.3, 1.2, 5%×mB = 6.00) = 6.00 ms, so arm A does not keep. The guard "fails iff mA − mB > max(S_B, 2%×mB)" is not tripped.
- Arm B: mB = 151.07, mA = 117.70, S_B = 0.6, mB − mA = 33.37 ms. Keep threshold max(0.6, 1.2, 5%×mB = 7.55) = 7.55 ms, so arm B keeps. Escalation band (3.3–5%) not hit. The upper-bound check (≤ 36.8 + S_B = 37.4 ms) is not tripped (33.37 ms). The guard "fails iff mA − mB > max(S_B, 2%×mB)" is not tripped.
- Gates: BEFORE/AFTER range as % of median: Arm A 0.25% / 3.04%; Arm B 0.40% / 2.28% (all ≤ 20%). `after_edit.with_output` constant: A = 28, B = 54. `pre_edit.with_output` constant: 0. `stderr_count` = 0 in all 12 runs. Each binary's sha256 constant per label; head constant per repository. No gate tripped.

JSON paths: `$S/42P9-timing/hook-armA-{1..6}-{BEFORE|AFTER}.json` and `$S/42P9-timing/hook-armB-{7..12}-{BEFORE|AFTER}.json`. Logs: `$S/42P9-timing/hook-*.log` and `.err`.

## Arm G (paired, `--control search`, `--impact go=internal/configs/parser_file_matcher.go#MatchQueryFiles`, target `internal/configs/parser_file_matcher.go`)
- Symbol check: `MatchQueryFiles` has one definition (`internal/configs/parser_file_matcher.go:147`) and one caller in another package (`internal/configs/configload/loader.go:96`).
- `impact app:internal/configs/parser_file_matcher.go#MatchQueryFiles --depth 1 --json`: exit 0 on both binaries, outputs byte-identical (`$S/42P9-timing/impact-check-*.json`).
- Partial runs (`$S/42P9-timing/paired-go/run-{1,2,3}.json`). Identity across binaries: trace, context_compile, search, memory_search, impact_go all True in runs 1–3. Self-identity: context_compile differs only at `$.data.id` and `$.data.created_at` (allowed masks).
  - Run 1 p50 BEFORE/AFTER: trace 264.35 / 229.68; context_compile 276.18 / 241.64; search 157.81 / 157.81; impact_go 423.20 / 387.51.
  - Run 2: trace 216.64 / 181.92; context_compile 228.18 / 193.46; search 108.90 / 109.07; impact_go 378.81 / 340.44.
  - Run 3: trace 143.84 / 109.30; context_compile 155.27 / 120.97; search 38.24 / 38.36; impact_go 306.72 / 268.24.
  - Run 3 started at a 1-min load of 3.9 (above the gate), and runs 1–2 at 2.77 and 2.84. This is a gate breach for paired run 3.
- Not done: runs 4 and 5, so no paired statistic (D, S, verdict) and no control verdict. The full `paired-go/summary.json` does not exist.

## Stop
At the user's order, I killed my own processes (driver, `paired-bench.py`, its `caffeinate` wrapper and its `impact` child). Nothing of mine is running. Nothing was deleted.

## Not measured / not done
- TypeScript (not timed by design).
- Arm G runs 4 and 5 and its paired statistic.
- The optional `go-graph.patch` diagnostic (`graph.resolve` span).
- Tests 1–4 (goldens, fresh == incremental, existing tests, gate, concurrency test): not run by me. KEEP also requires them to be green.
- Attribution: unmeasured.

## Protocol deviations to note
- Clones: full-clone transfers stalled or failed (Django: two stalled attempts before a clean retry; Terraform: three failed attempts, then `terraform-full5` succeeded). The clone method was still full.
- The Terraform clone is on `main` before my detach; I detached it at the pin and checked the tree is clean.
- Shell guards blocked `rm`, so partial clones and `$S/wt-*` worktrees remain. Nothing was deleted.

## Cleanup for the orchestrator (I did not delete)
- Partial clones: `$S/bench-cache/django`, `$S/bench-cache/django-full`, `$S/bench-cache/terraform`, `$S/bench-cache/terraform-full`, `$S/bench-cache/terraform-full2`, `$S/bench-cache/terraform-full3`, `$S/bench-cache/terraform-full4`(if present).
- Worktrees: `$S/wt-42P9` and `$S/wt-before-42P9` (`git worktree remove` is denied to me).
- Check workspace: `$S/42P9-timing/check-repo`, `$S/42P9-timing/check-ws`.

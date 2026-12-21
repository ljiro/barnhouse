# 42Q4 Git port timing (2026-12-20 run, written 2026-12-21)

Task: `docs/tasks/phase-42/42Q4-run-bounded.md`, section "Architect ruling on the timing protocol (2026-12-20)". The rule was written
before any measurement; this report applies it unchanged. The run was stopped by the user while the clerk was analysing; every benchmark
run had finished. This report was written by the orchestrator from the raw files, which are in `docs/performance/results/phase42q4/`.

**Verdict: KEEP the Git port (`b078930`).** All three checks pass, the control is valid, and the outputs are identical. Nothing in
this run measures a gain; the port is kept because it is not slower, and because it removes the unbounded `gh` reap and EPIPE
(a robustness fix, not a speed claim).

## Binaries

| Arm | Build | sha256 |
|---|---|---|
| BEFORE (`barnhouse-before-42Q4`) | `79739f7` (merge-base of the task branch) | `292590686dc94ea417afeb2bdce5358bf3b21d207f6a73dfd77b358cd816621c` |
| AFTER (`barnhouse-after-42Q4`) | the 42Q4 code; **the exact commit was not recorded** | `40233a70ae90d4f55389276133b587850c51ca94d6b3981a88e055c8ccc611b9` |

Caveats:
- The BEFORE sha equals the `barnhouse-p2-after` binary of the 42P2 re-run (`8a2cf00`): a docs-and-tests commit on top (`79739f7`)
  gives the same binary, as expected.
- The AFTER commit is not in any log. `phase-42-42Q4` is based on `79739f7`, so the AFTER binary was most likely built from that
  branch's tip (`4a5053f`; its code equals `b078930` on `main`). If it had been built from `main`, 42U2 and 42U4 (completions, hint
  lines) would be in it too; none of them is on the timed paths, but I could not rule it out because the scratchpad with the binaries
  was wiped before this report. Treat the AFTER commit as "the 42Q4 code, unverified".

## 1. Shim proof (ruling item 1): holds

A `git` shim first on `PATH` appends its arguments to a log, then execs the real Git (`control-run.log`, `control-shim-git.log`).

| Step | Log lines |
|---|---|
| 5 × `memory search --json <stem>` per binary (10 runs, all exit 0) | **0** (`LOG_AFTER_CONTROL lines=0`) |
| then one `search` | 4 (`status --porcelain=v2`, `ls-files … .gitattributes`, `var -l`, `ls-files -v`) |

The control spawns no Git; `search` does. The control is a valid binary-wide-offset detector for a Git-runner change.

## 2. `search`, paired (Terraform, 5 runs × 40 samples, 5 warm-ups, floor 2%, `--control memory_search`)

`scripts/paired-bench.py`, `paired-run.log`, `paired-summary.json`. Outputs identical for all four commands in all 5 runs
(`context_compile` differs from itself only in the allow-listed `created_at` and `id`).

| Command | d_r (ms), runs 1–5 | D | S | M | faster / slower | Verdict |
|---|---|---|---|---|---|---|
| `search` | −0.04, +0.02, −0.05, +0.04, −0.02 | −0.02 | 0.09 | 153.6 | 3 / 2 | **no change** |
| `memory_search` (control) | +0.04, +0.02, −0.04, +0.02, −0.03 | +0.02 | 0.08 | 4.84 | 2 / 3 | no change; **control ok** |
| `trace` (diagnostic) | −0.46, −0.81, −0.79, −0.91, −0.87 | −0.81 | 0.45 | 258.8 | 5 / 0 | no change |
| `context_compile` (diagnostic) | −0.07, −0.80, −0.32, −0.30, −0.87 | −0.32 | 0.80 | 268.7 | 5 / 0 | no change |

Rule: the port fails on `search` iff the verdict is `worsens`. It is `no change`, D is −0.02 ms (0.01% of M): **pass**.

The run-level bimodality is still there (absolute `search` p50 per run: 153.9, 57.6, 154.5, 153.6, 45.9 ms, 71% machine-state spread),
and `memory_search` stayed at 4.8 ms. This is why the paired difference, not the absolute p50, decides. Load average at the start of the
runs: 4.1–4.6.

## 3. After-edit hook, separate arms (3 runs per arm, order B A A B B A, 30 hook samples per run)

`hook-*.json`, `hook-stats.txt`, `hook-run.log`. Threshold: mean_A − mean_B must not exceed max(2% × mean_B, max−min of the B p50s).

| Repo | B p50s (ms) | A p50s (ms) | mean B | mean A | mean A − mean B | Threshold | Result |
|---|---|---|---|---|---|---|---|
| Terraform (`.go`) | 142.9, 144.4, 144.0 | 142.2, 142.8, 142.4 | 143.77 | 142.47 | −1.30 (−0.90%) | 2.88 | pass |
| Django (`.py`) | 297.6, 297.3, 298.2 | 295.5, 296.5, 297.0 | 297.70 | 296.33 | −1.37 (−0.46%) | 5.95 | pass |

Validity (item 6): the B p50 ranges are 1.04% (Terraform) and 0.30% (Django) of their medians, far below 20%. The 20% gate did not
trip. The `with_output` text of the hook is identical across arms on both repositories. p95 is also flat (Terraform 155–158 ms,
Django 310–323 ms; the A arm's Django p95 is 322 ms in two runs against 311–314 ms for B, which is a tail difference the rule does not
cover; with 30 samples per run it is not distinguishable from noise, but it is noted).

## 4. Verdict

| Check | Result |
|---|---|
| `search`, Terraform, paired | pass (no change) |
| Hook, Terraform | pass (−0.9%) |
| Hook, Django | pass (−0.5%) |
| Control valid, outputs identical, B spread under 20% | yes |

**KEEP `b078930`.** The measured effect is zero within noise: "not slower" is the only performance claim. The hook is 1–2 ms faster in
both arms of both repositories, which is below the rule's threshold and must not be reported as a gain.

## Not measured

- Windows and Linux; the port's behaviour under a process that holds a pipe open (see the ROADMAP follow-ups from the security review).
- The AFTER binary's exact commit (above).

# 42P9 Go import fan-out: timing and tests (2026-12-24)

Task: `docs/tasks/phase-42/42P9-go-import-fanout.md`. Timing was done by the clerk on 2026-12-23 (partial: the user stopped arm G after three of
five runs); the architect ruled on arm G on 2026-12-24; the tests below were run on the rebased branch.

**Verdict: KEEP.** Arm B keeps (−33.37 ms against a threshold of 7.55 ms), arms A and G are not tripped, and tests 1–4 are green. Nothing was
rerun and no escalation band was hit.

## Binaries

Plain release builds in separate target directories; `just same-binary` printed "different binaries"; sha256 re-checked before timing.

| Arm | Build commit | sha256 |
|---|---|---|
| BEFORE | `f37d875` | `e9ecd2f32ba8ef5a0ed4d6be886ce932e0558b6ed45959f3f203500396d45407` |
| AFTER | `e7337e3` | `8f217435c85217a515a18ba74450b7e6f24dd41a19b6d9f6009a6da0aacc7db7` |

The branch was rebased onto `main` after timing, so its commits now have other ids (the goldens commit is `7403248` and the change commit
`1a6d0a8`). The timed binaries were not rebuilt from the rebased commits. The rebase brought in other `main` work (between `e7337e3` and the
rebased head, `crates/barnhouse-domain/src/ports/store.rs` also differs); its effect on timing was not measured.

Clones (full): Django `56b3b1bf02099ec86c6a4ef7ed17dd674689cedd`, Terraform `ff79b3b490ca06ec4acc0003212f46a0e89c9008`, both checked and clean.

## Load gate

Every hook run started at a 1-min load ≤ 3.0 (Django runs 2.70, 2.73, 2.98, 2.80, 3.00, 2.91; Terraform runs 2.79, 2.77, 2.97, 2.98, 2.81,
2.83). Paired runs 1 and 2 started at 2.77 and 2.84; run 3 started at 3.9, a breach, so it is excluded.

## Hook arms (`scale-benchmark.py --sizes '' --edit-ext <ext> --git-state refreshed --samples 90`, order BEFORE AFTER AFTER BEFORE BEFORE AFTER)

Per-run `after_edit` p50, ms:

| Arm | BEFORE runs | AFTER runs | mB | mA | S_B | mB − mA | Threshold |
|---|---|---|---|---|---|---|---|
| B: Terraform `.go` | 151.2, 150.7, 151.3 | 118.8, 116.1, 118.2 | 151.07 | 117.70 | 0.6 | **33.37 (22%)** | max(0.6, 1.2, 5% × mB) = 7.55 |
| A: Django `.py` (guard) | 120.2, 120.1, 119.9 | 121.7, 118.1, 118.4 | 120.07 | 119.40 | 0.3 | 0.67 | fails only if mA − mB > max(0.3, 2% × mB) |

- Arm B keeps. The upper-bound check (saving ≤ 36.8 ms + S_B = 37.4 ms) holds, and the escalation band (3.3–5%) is not hit. The measured
  saving is 91% of the 36.8 ms `graph.resolve` span, a larger share than the 10–18 ms estimate in the brief.
- Arm A: not tripped (AFTER is not slower).
- Gates: BEFORE and AFTER p50 ranges are at most 3.04% of their median (limit 20%); `after_edit.with_output` constant (Django 28,
  Terraform 54); `pre_edit.with_output` 0; `stderr_count` 0 in all 12 runs; sha256 constant per label; clone heads constant. None tripped.

## Arm G (paired Go `impact`, `--control search`, `--impact go=internal/configs/parser_file_matcher.go#MatchQueryFiles`, 40 samples, 5 warm-up)

`MatchQueryFiles` has one definition and one caller in another package. `impact … --depth 1 --json` exits 0 on both binaries with
byte-identical output. Only three of five runs were done.

| Run | `impact_go` p50 BEFORE / AFTER, ms | `trace` | `search` control |
|---|---|---|---|
| 1 (load 2.77) | 423.20 / 387.51 | 264.35 / 229.68 | 157.81 / 157.81 |
| 2 (load 2.84) | 378.81 / 340.44 | 216.64 / 181.92 | 108.90 / 109.07 |
| 3 (load 3.9, excluded) | 306.72 / 268.24 | 143.84 / 109.30 | 38.24 / 38.36 |

**Architect's ruling (2026-12-24): arm G is not tripped, no rerun.** The rule fails arm G only on a `worsens` verdict, and
`scripts/paired-bench.py` returns `worsens` only if all five runs are slower. Two valid runs are faster, so it cannot happen. Outputs are
identical across binaries (trace, context_compile, search, memory_search, impact_go) and the control is flat. There is no paired statistic,
so this report does **not** claim that Go `impact` improved: *guard not tripped (2 valid runs of 5; improvement unmeasured)*.

## Tests (rebased branch; the full gate and the concurrency runs are on `1a6d0a8`; the later comment-only commit `2189aba` was re-checked with `cargo fmt --check`, clippy and `cargo test -p barnhouse-knowledge`, 60 passed)

| Check | Result |
|---|---|
| Goldens (graph dumps, `importers`, `trace`, `analyze_impact`, hook text) on the change commit | green; golden files untouched between the goldens commit and the change commit (`git diff 7403248 1a6d0a8 -- '*goldens*'` is empty) |
| Fresh == incremental (`go_fan_out_goldens_are_the_same_on_an_incrementally_updated_index`) | green |
| Existing Go, Python and TypeScript `impact`, `trace` and `importers` tests | green; edited only by a closure type annotation (`Rc<ImportRow>`) and one extra key (`backend_version`) in the strip list of `half_narrow_matches_on_an_incrementally_updated_index`, which passes without it (checked) |
| `cargo fmt --all -- --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace` | 923 passed, 0 failed, 2 ignored (36 test binaries) |
| `cargo test -p barnhouse-cli --locked --test concurrency -- --test-threads=1`, 5 runs | 9 passed, 0 failed each run |

## Not measured

- The TypeScript hook (same change, not timed by design).
- The `graph.resolve` span after the change (the optional `go-graph.patch` diagnostic was not run).
- Go `impact` improvement (arm G has two valid runs and no statistic).
- Any benefit to an agent's task success; offline timings do not measure it.
- Attribution of the 33 ms (fewer row clones, fewer key allocations, cheaper drop at exit).
- The rebased commits themselves were not timed; the binaries came from the pre-rebase build commits.

## Protocol deviations

- Full-clone transfers stalled or failed several times (Django twice, Terraform three times) before a clean full clone succeeded.
- The hook arms' loads are logged by the driver; the benchmark JSON itself has `loadavg: null`.
- Raw JSON of the timing runs is in the clerk's scratchpad (`42P9-timing/`), not checked in.

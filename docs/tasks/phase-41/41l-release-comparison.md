# 41l — Is 0.2.0 better than 0.1.0?

Model: **Haiku** for the measurement runs, **Sonnet** for the upgrade test, **Opus** (orchestrator) for the verdict. Size M. Migration: none.
ADR: none, unless the verdict changes a default. Read [TEMPLATE.md](../TEMPLATE.md) first.

## Why

`v0.1.0` is `d5bc06c` (2026-12-07). `main` is 258 commits ahead and adds:
- migrations 0016–0022, which an upgrade applies in sequence
- config version 2
- removal of opt-in features that 0.1.0 had (`similar_commits` among them, ADR 0063)
- Phases 39 and 40

Every comparison so far was against `c8fea25`, which is just before Phase 40, never against the release users have. This task decides whether
0.2.0 is better on every offline measure, so the release decision rests on evidence. Agent task success cannot be measured offline; the
report must say so.

## Premise check

- `git tag -l v0.1.0` resolves to `d5bc06c`.
- `cargo build --release --locked` works at that tag in its own worktree and target directory.
- The 0.1.0 binary indexes the pinned clones, so the scripts work with it.
- If the scripts' arguments changed since 0.1.0 (the CLI and `eval` flags), list what differs and use what both binaries accept.

## Decision rule (fixed before measuring)

0.2.0 is **"better"** only if all of these hold:
1. **Retrieval.** On the frozen sets (`public-{ts,py,go}-frozen.json`) at 2,000 and 8,000 tokens, no metric is significantly worse.
   `compare-evals.py` decides: p < 0.05 with the interval excluding 0.
2. **Hot paths.** The after-edit hook, `search` and `context compile` (clean and dirty), and the first search after a commit are no slower beyond
   noise. The workloads are synthetic 10,000 and 100,000 files, Django (`--edit-ext .py`) and Terraform (`--edit-ext .go`). "Noise" means both
   arms' run-to-run spread and 2%.
3. **Upgrade path.** A 0.1.0 workspace with a 100,000-file index and a 0.1.0 `config.toml`, opened by `main`:
   - every migration applies, and a pre-migration backup exists
   - queries answer afterwards
   - `barnhouse config migrate --dry-run` shows the version-2 change, and the version-1 file still loads
   - the migration's wall time and the backup size are reported
4. **Known costs** are listed in the report for the user to accept:
   - cold index slower (Phase 40: +15–24%)
   - database larger (+2.3%)
   - the opt-in features removed since 0.1.0

   Anything else that regresses makes the verdict **"not better"** until it is explained.

**Verdicts:**
- **"better"**: all four hold with no costs beyond the listed ones.
- **"better with listed costs"**: all four hold, and the costs in 4 are present.
- **"not better"**: any of 1–3 fails, or an unlisted regression appears. Name the failing items.

## Steps

1. **Binaries** (Haiku):
   - `v0.1.0` and the current `main`, as release builds in separate worktrees and target directories under the scratchpad, copied to
     `<scratchpad>/bin/barnhouse-v0.1.0` and `barnhouse-main-<sha>`.
   - Their `shasum` values must differ.
2. **Frozen sets** (Haiku; CPU-heavy, nothing else running):
   - `scripts/eval-at-parent.py --barnhouse V010 MAIN --clones <scratchpad>/clones --dataset <set> --budget 2000 8000 --out ...`
   - Run once per language. Blobless clones fail transiently: rerun with `--resume`.
   - Then `scripts/compare-evals.py`, and keep its output verbatim.
3. **Timing lane** (Haiku): `scripts/scale-benchmark.py` for each workload, order v0.1.0, main, main, v0.1.0, then
   `scripts/phase40-compare-timed.py`. The workloads are:
   - `--sizes 10000,100000`
   - `--repo <clones>/django --sizes "" --edit-ext .py`
   - `--repo <clones>/terraform --sizes "" --edit-ext .go`
4. **Output size** (Haiku), old against new binary:
   - `scripts/packet-tokens.py` on hono (2,000 and 8,000 tokens)
   - `scripts/tool-list-sizes.py`
   - `scripts/edit-context-benchmark.py` (text size and co-change recall)
5. **Upgrade test** (Sonnet):
   1. Create a 100,000-file workspace with the v0.1.0 binary (the synthetic generator in `scale-benchmark.py`) and a v1 `config.toml`.
   2. Run one `barnhouse index` with `main`. Time it, and note the backup that appears.
   3. Run `search` and `context compile`.
   4. Run `config migrate --dry-run`, then with `--yes`.

   Record each command's output. Also follow `docs/guides/upgrading.md` literally and note every step that is wrong or missing.
6. **Report** (Opus): `docs/performance/release-0.2.0-vs-0.1.0-<date>.md`.
   - The verdict line first, then one table per rule, then the known costs and what was not measured.
   - Copy the raw files to `docs/performance/results/release-0.2.0/`.
   - Update [BOARD.md](../BOARD.md) for 41l and rel-0.2.0.

## Done when

- The report is written with its verdict.
- The raw results are committed.
- Upgrade-guide fixes, if any, are made as a separate docs commit.
- No code changes: findings go on the board as new tasks.

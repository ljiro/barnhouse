# ADR 0036: One-pass selection, and the other Phase 29 experiments

> **Correction (2026-12-09, [ADR 0043](0043-centred-snippets-and-shown-lines.md)):** the snippet metric here
> counted a symbol's whole line range, not the lines shown. Its rates are
> upper bounds and its differences have not been re-measured.

- Status: accepted
- Date: 2026-12-08
- Phase: 29

## Context

Phase 29 listed test-to-source links, deciding files and symbols in one pass,
and tuning; ADR 0035 left generic maintenance queries, per-repository history
statistics and the memory-versus-code shift open. ADR 0032 made a symbol that
covers its file take the larger of each feature, with files decided after all
symbols.

## Decision

1. **One-pass selection is the default** (`[context] one_pass_selection`,
   `false` restores the previous selection). A file's best symbol takes the
   file's evidence, with the two relevances combined as independent signals
   (`1 - (1 - a)(1 - b)`); files and symbols are then decided in one ranked
   pass. A file whose best symbol did not fit may be taken, and is dropped
   again if a smaller symbol of it follows.
2. **Test-to-source links** (`test_links`, default off): the five strongest
   matched test files add up to two source files each, by name convention
   (`x.test.ts`, `x_test.go`, `test_x.py`), at half the test's score.
3. **Generic-query gate** (`similar_commits_gate`, default off): a
   repository's history counts only if some task word that is not a
   maintenance word ("bump", "typo", "deps" …) matches one of its commits
   but at most `max(10, 10%)` of them.
4. **History scoring is unchanged** (BM25 pooled over all repositories).
   Scoring with per-repository term rarity was built and rejected: it was
   worse than BM25 and had no term-frequency or length normalisation. The
   cross-repository coupling of ADR 0035 therefore remains.
5. No constant was changed.
6. `scripts/eval-at-parent.py --seed-memories K` measures the
   memory-versus-code shift. Nothing corrects it.

## Measurements

Method of ADR 0033; full tables in the
[report](../performance/phase29-retrieval-2026-12-08.md). The frozen sets
were run once, with the binary, arms and decision rule written down first.
Rule: one-pass becomes the default only if pooled MRR is better at both
budgets and recall@10, MRR and snippet hit are worse at neither.

- **Frozen (178 tasks), one-pass against the old selection**: MRR
  0.550 → 0.621 at 2,000 and 0.553 → 0.624 at 8,000 (+0.071, p < 0.001);
  recall@10 +0.020 (p = 0.065, no change); tokens unchanged. The rule is met.
- Held-out alone did not show the MRR gain (+0.023 and +0.015, not
  significant); tuning did (+0.053 and +0.052).
- Test links and the gate changed almost nothing, so neither went to the
  frozen sets.

## Consequences

- Packets choose and order items differently from 0.1.0.
- **Fewer signature lines** (not part of the rule): over the 360 tuning and
  held-out task texts at the pinned commits, 7.65 against 9.21 per packet at
  2,000 tokens (3.24 / 4.58 at 1,000; 0.27 / 0.42 at 8,000), and 0.6–0.9
  distinct files fewer at 1,000–2,000 (0.1 or less elsewhere). Whether
  agents miss them is not measured.
- With `similar_commits` on, one-pass showed no measurable change (tuning).
  Its effect with seeded memories or `memory_index` is not measured.
- A file's combined relevance can exceed either signal; ADR 0032's rule that
  covering never ranks a file lower still holds.
- Task texts are commit subjects. Offline retrieval benchmarks do not
  measure agent task success.

## Not done

Change-frequency prior; general feature-weight tuning; per-repository or
per-language history weighting; correcting the memory-versus-code shift;
per-repository BM25 statistics.

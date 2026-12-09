# ADR 0044: End a packet at a sharp score drop

- Status: implemented, opt-in; effect unmeasured
- Date: 2026-12-09
- Phase: 35 (35c)

## Context

A packet fills its budget with the highest-ranked items that fit
([ADR 0032](0032-covering-symbols-keep-their-files-rank.md), [ADR 0036](0036-one-pass-selection-and-retrieval-experiments.md)).
At 8,000 tokens the candidate caps bind before the budget, so the tail often
holds items far weaker than the head. Those cost tokens in every call.

## Decision

`[context] early_stop` (bool, default **off**). With it on, after selection
and outlining, the final item list (mandatory first, then by descending
weighted score) is cut as follows:

- the first 5 items (`EARLY_STOP_MIN_ITEMS`) are always kept;
- mandatory items are always kept;
- from the sixth item on, the list ends before the first non-mandatory item
  whose score is below 0.6 (`EARLY_STOP_RATIO`) of the previous item's score.
  That item and all after it become exclusions with reason
  `early stop: score dropped sharply`, and the packet's token estimate drops
  by their cost.

The two parameters are constants, not settings: a gradual decline never
stops the list, only a sharp step does. `early_stop_len` in
`barnhouse-context::select` is a pure function of the scores, so the result
is deterministic; the cut only removes a tail, so output above the footer
for the kept items is unchanged between compiles (prompt caching). Costs are
still estimated on rendered items, and `fit_rendered` runs afterwards.

With the setting off, no code of the rule runs and packets are byte-identical
to before.

## Results

**Unmeasured.** Unit tests cover the rule (gradual decline, sharp drop,
drop inside the minimum, mandatory items, determinism) and an end-to-end
packet (off has no early-stop exclusions; on is a prefix of off, deterministic,
keeps at least the minimum). No retrieval or token benchmark has been run. It
may lose recall: items after a drop can still be the changed files. It ships
off until `scripts/eval-at-parent.py` and `scripts/compare-evals.py` on the
frozen sets (ADR 0033) show no recall loss. Agent task success is not
measured by any of this.

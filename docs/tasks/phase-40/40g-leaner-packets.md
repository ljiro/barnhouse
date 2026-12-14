# 40g — Leaner packets

Agent: **Sonnet**. Size M. No migration. After 40a (same file). Read
[README](README.md) first.

Files: `crates/barnhouse-context/src/render.rs` (Markdown), and the
per-item estimate in `crates/barnhouse-application/src/context.rs`
(grep `estimate_text`, `render_item`, `fit_rendered`).

## Invariants

- Output above the footer is byte-identical across compiles of an unchanged
  index (existing test in `context_tests.rs`; keep it passing, add cases).
- The packet stays within its budget (`fit_rendered`).
- Freed budget lets more items in, so **selection can change**: measure
  retrieval. Decision rule (write it before measuring): pooled tuning +
  held-out `eval-at-parent.py` at 2,000 and 8,000 tokens, compared with
  `compare-evals.py`; ship by default only if no metric gets worse
  (p < 0.05 with the interval excluding 0); otherwise put the item behind
  `[context] compact_render` (default off) and report it. Do not run the
  frozen sets.

## Items (one commit each)

1. **"Not included" line.** ``"- `barnhouse context explain` (or `expand`) with the packet id below lists all of them"``
   (after 40a it names the MCP tool). Move to the heading:
   ``## Not included (N) — barnhouse_context_explain lists them`` and print
   over-budget keys without the `symbol:`/`file:` prefix. Constant text only.
2. **Signature-only lines under their file.** Outline lines
   (`"- {} — {summary}"` with `location()` = `repo:path:12-40`, under
   `## Also relevant …`) repeat the path. Group them by file as the Code
   section does; under an existing `### repo:path` heading write
   `- L12-40 function add — add(…) (signature only)`.
3. **One repository, prefix once.** When every item is from one
   repository, write `Repository: hono` once near the top and drop `hono:`
   from headings and locations. Several repositories: unchanged.
4. **Per-item freshness.** Items get ` (dirty)`/` (stale)` when the item's
   freshness is not fresh, but freshness is per repository and the packet
   already warns once per repository. Drop the per-item mark when it equals
   that repository's warning.
5. **Task title.** `"# Context: {}", p.request.task.trim()` echoes up to
   4,000 chars the agent just sent. Cap at 100 chars with `…` (the
   `shorten` helpers in `barnhouse-application` are private and that crate
   is not a dependency of `barnhouse-context`: write a small helper in
   `render.rs` that cuts on a `char` boundary). The frame reserves `estimate_text(task)`;
   reserve the shortened text instead. The eval tasks are short commit
   subjects, so the eval will understate this: say so.

## Measure

- `scripts/packet-tokens.py WORKSPACE fixtures/eval/public-ts.json OLD NEW`
  (and py, go) at 2,000 and 8,000: real tokens per packet.
- Retrieval as in the decision rule. Store raw JSON under
  `docs/performance/results/`.

## Check

Gate (README). If a config key is added:
`BARNHOUSE_UPDATE_SCHEMAS=1 cargo test -p barnhouse-config` and the
configuration reference test. CHANGELOG.

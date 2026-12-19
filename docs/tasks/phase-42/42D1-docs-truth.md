# 42D1 — Docs truth pass

Model: **Haiku** (`clerk`). Size S. Docs only. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.
You make no judgement calls: if a statement's truth is not settled by the sources named here, list it in the report instead of editing it.

## Task
1. **`docs/performance/README.md` index.** List every file in `docs/performance/` (not `results/`). For each one the README does not link,
   add a row in the matching section: file link, date, one-line subject taken from the report's first heading. Do not rewrite existing rows.
   If the README's opening "Baseline" text describes 0.1.0-era numbers as current, add "(0.1.0 era; see
   release-0.2.0-vs-0.1.0-2026-12-15.md for current numbers)" after it. Do not change the numbers.
2. **`docs/guides/upgrading.md`.** It says 0.2.0 is unreleased (`grep -n "unreleased" docs/guides/upgrading.md`). 0.2.0 was tagged
   2026-12-18 (`git tag -l v0.2.0`). Change it to "released 2026-12-18 (tag `v0.2.0`)".
3. **`docs/architecture/IMPLEMENTATION_STATUS.md`.** `grep -n "0071\|41h" docs/architecture/IMPLEMENTATION_STATUS.md`. If ADR 0071 or 41h
   is missing, add one line: "41h grouping-aware packet estimates: not adopted (ADR 0071)".
4. **Link check:** every relative Markdown link in `docs/architecture/ROADMAP.md`, `docs/tasks/BOARD.md`, `docs/tasks/phase-42/*.md` and
   `docs/performance/README.md` points to an existing file. Report broken links; fix only those whose target has an obvious unique match
   (same file name elsewhere in `docs/`).

## Done when
One commit "Docs truth pass (42D1)". Your board row is `committed`. Report: rows added, lines changed, broken links found and fixed or left.

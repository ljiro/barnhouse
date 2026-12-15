# 41l decision rule (copied verbatim from docs/tasks/phase-41/41l-release-comparison.md, written before measuring)

0.2.0 is "better" only if all of these hold:
1. Retrieval. On the frozen sets (public-{ts,py,go}-frozen.json) at 2,000 and 8,000 tokens, no metric is significantly worse.
   compare-evals.py decides: p < 0.05 with the interval excluding 0.
2. Hot paths. The after-edit hook, `search` and `context compile` (clean and dirty), and the first search after a commit are no slower
   beyond noise. The workloads are synthetic 10,000 and 100,000 files, Django (--edit-ext .py) and Terraform (--edit-ext .go).
   "Noise" means both arms' run-to-run spread and 2%.
3. Upgrade path. A 0.1.0 workspace with a 100,000-file index and a 0.1.0 config.toml, opened by main:
   - every migration applies, and a pre-migration backup exists
   - queries answer afterwards
   - `barnhouse config migrate --dry-run` shows the version-2 change, and the version-1 file still loads
   - the migration's wall time and the backup size are reported
4. Known costs are listed in the report for the user to accept:
   - cold index slower (Phase 40: +15-24%)
   - database larger (+2.3%)
   - the opt-in features removed since 0.1.0
   Anything else that regresses makes the verdict "not better" until it is explained.

Verdicts:
- "better": all four hold with no costs beyond the listed ones.
- "better with listed costs": all four hold, and the costs in 4 are present.
- "not better": any of 1-3 fails, or an unlisted regression appears. Name the failing items.

Clerk-run scope for this session: steps 1-4 only (binaries, frozen sets, timing lane, output size). Step 5 (upgrade test) and step 6
(report, verdict) are the orchestrator's. This file applies no verdict; it only tabulates.

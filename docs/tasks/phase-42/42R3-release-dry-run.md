# 42R3 — Prove the release workflow end to end without releasing

Model: **Sonnet** (`implementer`) for the workflow change; the orchestrator triggers the run **with the user's OK** and the `ci-watcher`
(Haiku) reports it. Size S. Depends on 42R1 (done). Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
42R1 rewrote `.github/workflows/release.yml`:
- `fail-fast: false`;
- `macos-15`;
- `workflow_dispatch` with a `tag` input;
- a lookup that refuses when a release or draft exists;
- `actions/checkout@v7`, `upload-artifact@v7`, `download-artifact@v8`;
- `persist-credentials: false`, `GH_REPO`.

None of this has run on GitHub. The next real tag would be the first test, which is the wrong moment to find a typo.

A plain `gh workflow run release.yml -f tag=v0.2.0` covers only part of it:
- it **does** exercise the build job (all four targets, the tag regex, the version check, the macOS label, the artifact upload);
- the release job then **stops at the lookup** ("already published"), so the artifact download (v8, `merge-multiple`), `SHA256SUMS`, the
  Homebrew formula and the create step never run.

## Task
1. Add a boolean `workflow_dispatch` input `dry_run` (default `false`). When `true`:
   - the lookup step **reports** what it found instead of failing;
   - the `Checksums and Homebrew formula` step runs;
   - the `gh release create` step is **skipped** (`if: ${{ !inputs.dry_run }}`);
   - the `dist/` directory is uploaded as a workflow artifact `release-dry-run-<tag>`.

   A tag push behaves exactly as today: `inputs.dry_run` is null on push, so treat null as false. Check the expression on both triggers.
2. Document the dry run in `docs/operations/releasing.md`: "before tagging a new version, run a dry run of the previous tag".
3. Validate the YAML (Ruby), and re-read every `if:` for the push path.

## The run (orchestrator, after merge and push; **ask the user first**, because it starts four runner jobs)
1. `gh workflow run release.yml -f tag=v0.2.0 -f dry_run=true`
2. `ci-watcher` report. Expected:
   - all four targets green;
   - the lookup prints that v0.2.0 is published;
   - the formula step passes;
   - the create step is skipped;
   - the artifact `release-dry-run-v0.2.0` holds four tarballs, `SHA256SUMS` and `barnhouse.rb`.
3. Download the artifact into the scratchpad. Check that `shasum -a 256 -c SHA256SUMS` passes, and that `barnhouse.rb` names v0.2.0 and the
   four sums.
4. Record the build-job durations: they show whether `timeout-minutes: 45` has headroom.

## Still not covered
Creating a draft, and detecting a draft by its tag name. That happens on the next real tag; the `ci-watcher` checks it then.

## Done when
The workflow change is merged; the run report is in the board row; there is no changelog fragment.

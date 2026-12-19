# 42R1 — Release workflow survives missing runners

Model: **Sonnet** (`implementer`). Size S. Migration: none. ADR: none. Read [TEMPLATE.md](../TEMPLATE.md) and [README.md](README.md) first.

## Why
The `v0.2.0` tag run (Actions run `50318252787`) failed on both macOS jobs with "The job was not acquired by Runner of type hosted even
after multiple attempts". `fail-fast: true` in `.github/workflows/release.yml` cancels the rest of the matrix, and `release` has
`needs: build`, so no draft was created. A rerun of the failed jobs on 2026-12-19 succeeded. Today, recovering means a person reruns the jobs by hand.

## Premise check (first)
1. `grep -n "fail-fast\|macos-latest\|needs: build\|on:" .github/workflows/release.yml`. All four must be present as described.
2. Check the current GitHub-hosted runner labels for Apple silicon and Intel macOS (GitHub docs, "GitHub-hosted runners"). Note the dates you
   read them. If `macos-latest` is still the only Apple-silicon label, keep it and say so.

## Task
1. `fail-fast: false` on the build matrix, plus `timeout-minutes: 45` on the build job and `timeout-minutes: 10` on the release job.
2. Pin macOS to an explicit label (for example `macos-15`) instead of `macos-latest`. Keep the x86_64 build cross-compiled on Apple silicon.
3. Add `workflow_dispatch` with a required `tag` input. When run by hand, check out that tag (`ref: ${{ inputs.tag }}`) and use it as `TAG`.
   The existing tag/version check must still run. The release job must refuse to run if **any** release for the tag already exists, draft or published.
   Detect it with `gh release list --limit 200 --json tagName,isDraft` (it includes drafts for a token with write access), **not** with
   `gh release view "$TAG"`: a draft has no tag bound yet, and on 2026-12-19 `gh release view v0.2.0` printed "release not found" while the
   v0.2.0 draft existed. Brief corrected 2026-12-19 after review: the earlier "update the draft with `--clobber`" path cannot be relied on, so a
   draft is a reason to stop with a message that says to delete the draft first.
4. Do **not** publish a partial release. If any target fails, the release job does not run (keep `needs: build`). The improvement is that
   the remaining targets finish and upload their artifacts, so a rerun of only the failed jobs completes it.
5. Bump `actions/checkout`, `actions/upload-artifact` and `actions/download-artifact` to their current major versions that run on Node 24
   (check the tags on GitHub and write the versions you chose in the commit message).
6. Update the comment at the top of the file, and `docs/operations/` (or wherever releasing is documented; `grep -rn "release.yml" docs`)
   with the rerun and `workflow_dispatch` recovery steps.

## Correctness bar
- `actionlint` if available (`brew list actionlint` or `go run github.com/rhysd/actionlint/cmd/actionlint@latest`). Otherwise
  `python3 -I -B -c "import yaml,sys; yaml.safe_load(open(sys.argv[1]))" .github/workflows/release.yml`. Report which one you ran.
- You cannot run the workflow: **do not push and do not trigger it**. Say in the report that it is untested on GitHub.

## Done when
- One commit; `changelog.d/42R1.md` is not needed (not user-visible).
- Your board row is `committed`. Report: the runner labels and action versions chosen (with the date you read the docs), and what is untested.

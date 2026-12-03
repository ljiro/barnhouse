# ADR 0019: Checking changes against team knowledge

- Status: accepted
- Date: 2026-12-03

## Context

Approved memories and the workspace map were only consulted when someone
asked. A change could contradict a recorded constraint, or break another
repository's use of an endpoint, without anyone looking. CI has no Barnhouse
database, but memories can now be exported as files (ADR 0017).

## Decision

1. **`barnhouse check [--base REV]`** compares each registered repository's
   working tree with the fork point from `REV` (`git merge-base HEAD REV`, as
   a pull request does; the revision itself for unrelated histories), or with
   HEAD without a base. Untracked files count as added. Git runs read-only
   with fixed argument vectors; revision names that look like options,
   ranges or paths are refused, and `--end-of-options` is passed.
2. **Findings per changed file:**
   - approved memories citing the file, or a symbol defined in it without a
     path (database, plus memory files from `--memories DIR`, treated as
     approved because they are committed and reviewed; the same lineage is
     reported once). Each says whether the cited file's content still matches
     the recorded hash, changed, or was deleted;
   - for modified and deleted files: code in other repositories importing the
     file, calling up to 50 symbols defined in it, or sending HTTP requests to
     its routes (the same lookup as edit-time context, ADR 0016).
3. **Severity from the memory type**: constraints and API contracts high;
   decisions, conventions and known bugs medium; learnings low; consumers
   medium.
4. **Report-only.** Exit 0 with findings; `--fail-on SEVERITY` exits 15 when
   a finding is at least that severe. A repository that cannot be compared
   is reported and exits 10. Output as text, JSON or Markdown (for a CI job
   summary).
5. Bounded: 2,000 changed files per repository, consumers for 200 files per
   run, 50 memories per file.

## Consequences

- On this repository with its ADRs captured and approved, comparing 48
  changed files produced 2 findings, both ADRs cited by the memories made
  from them: captured memories cite their documents, so `check` becomes
  useful as memories cite code.
- Consumers need the other repositories registered and indexed; in a
  single-repository CI job they are skipped.
- The GitHub Actions example builds Barnhouse from source and has not been
  run on GitHub.

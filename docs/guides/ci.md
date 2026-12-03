# Checking changes in CI

`barnhouse check` reports what a change touches that the team decided or
that other repositories depend on ([ADR 0019](../decisions/0019-check.md)):

- approved memories citing a changed file (or a symbol defined in it), and
  whether the cited file changed or was deleted since the memory recorded it;
- code in other registered repositories that imports the file, calls its
  symbols or sends requests to its routes.

It only reports. Add `--fail-on high|medium|low` to make findings at or above
that severity fail the command (exit code 15).

| Severity | From |
|---|---|
| high | technical constraints, API contracts |
| medium | architecture decisions, repository and package conventions, known bugs, consumers in other repositories |
| low | implementation learnings, task outcomes, operational knowledge |

## Locally

```sh
barnhouse check                    # uncommitted changes against HEAD
barnhouse check --base main        # everything since your branch forked from main
barnhouse check --base main --fail-on high --json
```

## GitHub Actions

CI has no Barnhouse database, so commit your approved memories with
`barnhouse memory export --dir .barnhouse-memories` (see
[getting started](getting-started.md#5-record-engineering-memory)) and let
`check` read them with `--memories`. Register the checkout with the same
repository id the memories use. Consumers in other repositories need those
repositories checked out and registered too; with a single checkout, pass
`--no-consumers`.

```yaml
name: barnhouse-check
on: pull_request

permissions:
  contents: read

jobs:
  check:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0  # the base branch is needed for the fork point
      - uses: dtolnay/rust-toolchain@stable
      - name: Install Barnhouse
        run: cargo install --locked --git https://github.com/ljiro/barnhouse barnhouse-cli
      - name: Check against approved memories
        env:
          BASE: ${{ github.base_ref }}
          REPO_ID: backend  # the repository id used in your memory files
        run: |
          ws="$RUNNER_TEMP/barnhouse"
          mkdir -p "$ws" && cd "$ws"
          barnhouse init --id ci -q
          barnhouse repo add "$GITHUB_WORKSPACE" --id "$REPO_ID" -q
          barnhouse index -q
          barnhouse check --base "origin/$BASE" \
            --memories "$GITHUB_WORKSPACE/.barnhouse-memories" \
            --no-consumers --markdown --fail-on high | tee -a "$GITHUB_STEP_SUMMARY"
```

GitHub runs `bash -eo pipefail`, so the step fails when `check` exits 15,
after the report has been written to the job summary. The base branch name is
passed through `env` rather than interpolated into the script.

This workflow has not been run on GitHub yet; building Barnhouse from source
takes several minutes until release binaries exist (Phase 18).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Report written (findings may exist) |
| 10 | A repository could not be compared (e.g. unknown base) |
| 15 | A finding at or above `--fail-on` |

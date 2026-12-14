# 41c — Time the candidates: 39g, 41a, 41b

Agent: **Haiku**. Size S. **Measurement only: no code.** Read [README](README.md) first. This must be the **only** thing running on the machine.
Before starting, check that `pgrep -fl "cargo|rustc"` prints nothing.

## Binaries

Build each candidate as a release binary in its own worktree and target dir (`cargo build --release --locked`), then copy it to `<scratchpad>/bin/`:

| Name | Source |
|---|---|
| `main` | `main` at the commit the candidates are based on (`git merge-base main <branch>`) |
| `39g` | branch `phase-39g`, commit `6ac2af1`: 32 MiB page cache on index connections |
| `41a` | the 41a branch head (attribute-limited freshness) |
| `41b-part2`, `41b-part1` | the two 41b commits |

Print `shasum -a 256` for all of them. They must all differ.

## Runs

For each candidate X, in this order: `main`, X, X, `main`. Each run is
`caffeinate -is python3 -I -B scripts/scale-benchmark.py --barnhouse BIN --out DIR/NAME-<before1|after1|after2|before2>.json` with the workload below.

| Candidate | Workload flags | Decision rule (copy into the report **before** running) |
|---|---|---|
| 39g | `--sizes 10000,100000` | Adopt only if `cold_index_s` improves beyond spread and 2%, and nothing else worsens beyond noise. Report the `cold_index_rss_bytes` growth. |
| 41a | `--sizes 10000,100000 --gitattributes-filter` (option added by 41a; read its help) and, as a control, `--sizes 10000` without it | Adopt if `clean.search`, `dirty.search` or `hooks.after_edit` improves with the filter attribute. Without the attribute, nothing may change beyond noise. |
| 41b-part2 | `--sizes 10000,100000` and `--repo <scratchpad>/clones/django --sizes "" --edit-ext .py` | Adopt if `hooks.after_edit` or `dirty.search` improves, and nothing else worsens. |
| 41b-part1 | `--sizes 10000,100000` | Adopt if `noop_index_s` or `after_commit.first_search` improves, and `cold_index_s` does not worsen. |

A run at `--sizes 10000,100000` takes about 2.3 minutes. The whole plan is about one hour.

## Report

- `python3 -I -B scripts/phase40-compare-timed.py DIR NAME` output for each candidate, verbatim.
- For each candidate: the decision and the deciding numbers.
- Copy the raw JSON to `docs/performance/results/phase-41-timed/` in a commit ("Add Phase 41 timed candidate results").
- The orchestrator writes the report and merges what is adopted.

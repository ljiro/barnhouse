# Edit hook latency, Phase 34a (2026-12-08)

`scripts/scale-benchmark.py`, 30 samples, Apple silicon (10 CPUs), macOS,
`caffeinate -is`. Before: `83ef94d`'s code. Raw results:
`results/2026-12-08-phase34a-scale-*.json` (the `head` field names the
checkout, not the binary).

Hook times, p50 / p95 in ms:

| Build | Pre-edit 10k | After-edit 10k | Pre-edit 100k | After-edit 100k |
|---|---|---|---|---|
| Before | 6.6 / 7.0 | 103 / 109 | 13 / 16 | 668 / 679 |
| **Status reused (adopted)** | 6.3 / 6.9 | **87 / 93** | 13 / 15 | **548 / 563** |
| Status reused + deferred checkpoints (not adopted) | 17 / 29 | 111 / 141 | 23 / 39 | 528 / 565 |

- **Adopted:** the hook runs `git status` once. Co-change recall (TypeScript
  0.152, Python 0.370) and the hook's text are unchanged.
- **Target (p95 under 500 ms at 100k) not met:** 563 ms.
- **Deferred checkpoints:** hook processes left the WAL until 64 MiB. In
  300 consecutive edits at 100k the log stayed bounded (~90 MB on disk) and
  after-edit was 530 / 546 ms. The table's run shows the cost: every later
  hook process re-reads the log when it opens the database, so pre-edit
  hooks got ~10 ms slower and after-edit at 10k got slower overall. A 16 MiB
  threshold kept the log at 30 MB but was ~25 ms slower per edit at 100k.
- **What remains:** mostly the refresh copying the unchanged snapshot rows
  inside SQLite, which grows with the repository. Removing it needs a
  different snapshot layout (a migration).

Timings are from one synthetic tree on one machine. They say nothing about
agent task success.

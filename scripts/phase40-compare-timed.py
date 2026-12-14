#!/usr/bin/env python3
"""Compare before/after scale-benchmark JSON (two runs per arm).

Usage: phase40-compare-timed.py DIR NAME [NAME...]
  DIR holds NAME-before1.json, NAME-before2.json, NAME-after1.json, NAME-after2.json
  (the order before, after, after, before); prints Markdown tables.

Per metric: mean of the two runs per arm, each arm's spread (|run1-run2|),
and the after/before change. A change counts only if its magnitude exceeds
both arms' spread; otherwise "within noise".
"""
import json, sys

OUT = sys.argv[1]
names = sys.argv[2:]


def flat(o, pre=""):
    r = {}
    if isinstance(o, dict):
        for k, v in o.items():
            r.update(flat(v, f"{pre}{k}."))
    elif isinstance(o, (int, float)) and not isinstance(o, bool):
        r[pre[:-1]] = float(o)
    return r


def load(n, label):
    return flat(json.load(open(f"{OUT}/{n}-{label}.json")))


SKIP = ("max_ms", "runs", "samples", "cpus", "wal_bytes", "dirty_files", "tracked_files",
        "source_files", "stderr_count", "activity_seed_s", "edit_candidates",
        "activity_rows_seeded", "activity_rows_before")
KEEP = ("p50_ms", "p95_ms", "cold_index_s", "noop_index_s", "database_bytes", "rss",
        "first_after_edit_ms", "activity_rows_after", "after_commit")

for n in names:
    b1, b2, a1, a2 = (load(n, x) for x in ("before1", "before2", "after1", "after2"))
    print(f"\n### {n}\n")
    print("| metric | before (mean of 2) | after (mean of 2) | change | verdict |")
    print("|---|---|---|---|---|")
    for k in sorted(b1):
        if any(k.endswith(s) for s in SKIP):
            continue
        if not any(t in k for t in KEEP):
            continue
        if k not in a1 or k not in b2 or k not in a2:
            continue
        bm = (b1[k] + b2[k]) / 2
        am = (a1[k] + a2[k]) / 2
        sb, sa = abs(b1[k] - b2[k]), abs(a1[k] - a2[k])
        d = am - bm
        pct = (d / bm * 100) if bm else 0.0
        if abs(d) <= max(sb, sa, 1e-9) or abs(pct) < 2:
            v = "within noise"
        else:
            v = "faster/smaller" if d < 0 else "SLOWER/LARGER"
        unit = k.split(".")[-1]
        print(f"| {k} | {bm:.4g} | {am:.4g} | {d:+.4g} ({pct:+.1f}%) | {v} (spread b {sb:.3g}, a {sa:.3g}) |")

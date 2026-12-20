#!/usr/bin/env python3
"""The generic before/after comparer for scale-benchmark JSON (name kept: reports link to it).

Usage:
  phase40-compare-timed.py --before F [F...] --after F [F...] [--name NAME]
  phase40-compare-timed.py DIR NAME [NAME...]
    (legacy: DIR holds NAME-before1.json, -before2, -after1, -after2)

Per metric: mean of the runs per arm (any number per arm), each arm's spread
(max - min; |run1-run2| for two runs), and the after/before change. A change
counts only if its magnitude exceeds both arms' spread; otherwise "within
noise". p50_ms and p95_ms rows are printed side by side per metric.

Refuses (exit 2) when both arms record the same `binary_sha256`: that is the
same binary measured twice. Files without the field are allowed, with a warning.
"""
import argparse, json, sys


def flat(o, pre=""):
    r = {}
    if isinstance(o, dict):
        for k, v in o.items():
            r.update(flat(v, f"{pre}{k}."))
    elif isinstance(o, (int, float)) and not isinstance(o, bool):
        r[pre[:-1]] = float(o)
    return r


SKIP = ("max_ms", "runs", "samples", "cpus", "wal_bytes", "dirty_files", "tracked_files",
        "source_files", "stderr_count", "activity_seed_s", "edit_candidates",
        "activity_rows_seeded", "activity_rows_before")
KEEP = ("p50_ms", "p95_ms", "cold_index_s", "noop_index_", "database_bytes", "rss",
        "first_after_edit_ms", "activity_rows_after", "after_commit")


def load_arm(paths):
    docs = [json.load(open(p)) for p in paths]
    shas = {d.get("binary_sha256") for d in docs}
    return [flat(d) for d in docs], shas


def check_binaries(before_shas, after_shas, label):
    missing = None in before_shas or None in after_shas
    if missing:
        print(f"warning: {label}: some result files have no binary_sha256 (older harness); "
              "cannot verify the arms used different binaries", file=sys.stderr)
    both = (before_shas & after_shas) - {None}
    if both:
        print(f"error: {label}: before and after record the same binary_sha256 "
              f"({', '.join(sorted(both))}); refusing to compare a binary with itself", file=sys.stderr)
        sys.exit(2)


def compare(name, before, after):
    print(f"\n### {name}\n")
    print(f"| metric | before (mean of {len(before)}) | after (mean of {len(after)}) | change | verdict |")
    print("|---|---|---|---|---|")
    for k in sorted(before[0]):
        if any(k.endswith(s) for s in SKIP):
            continue
        if not any(t in k for t in KEEP):
            continue
        if any(k not in r for r in before + after):
            continue
        bv, av = [r[k] for r in before], [r[k] for r in after]
        bm, am = sum(bv) / len(bv), sum(av) / len(av)
        sb, sa = max(bv) - min(bv), max(av) - min(av)
        d = am - bm
        pct = (d / bm * 100) if bm else 0.0
        if abs(d) <= max(sb, sa, 1e-9) or abs(pct) < 2:
            v = "within noise"
        else:
            v = "faster/smaller" if d < 0 else "SLOWER/LARGER"
        print(f"| {k} | {bm:.4g} | {am:.4g} | {d:+.4g} ({pct:+.1f}%) | {v} (spread b {sb:.3g}, a {sa:.3g}) |")


def main():
    if len(sys.argv) > 1 and not sys.argv[1].startswith("-"):
        out, names = sys.argv[1], sys.argv[2:]
        for n in names:
            b, bs = load_arm([f"{out}/{n}-before1.json", f"{out}/{n}-before2.json"])
            a, as_ = load_arm([f"{out}/{n}-after1.json", f"{out}/{n}-after2.json"])
            check_binaries(bs, as_, n)
            compare(n, b, a)
        return
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--before", nargs="+", required=True, metavar="FILE")
    ap.add_argument("--after", nargs="+", required=True, metavar="FILE")
    ap.add_argument("--name", default="comparison")
    args = ap.parse_args()
    b, bs = load_arm(args.before)
    a, as_ = load_arm(args.after)
    check_binaries(bs, as_, args.name)
    compare(args.name, b, a)


main()

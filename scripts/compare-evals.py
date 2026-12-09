#!/usr/bin/env python3
"""Compare evaluation runs (Phase 26).

Reads per-task results from `scripts/eval-at-parent.py` and prints, per
metric, each run's mean with a 95% paired-bootstrap interval, and for every
later run its paired difference against the first: the mean difference,
its interval, how many tasks went up and down, and an exact-style paired
sign-flip permutation p-value. A difference counts as "better" or "worse"
only when p < 0.05 and the interval excludes 0; otherwise "no change".
With several metrics and runs, some false verdicts at the 5% level are
expected.

Runs are paired by task id; tasks missing from any run are left out (and
counted). Deterministic: each metric uses its own fixed seed.

Usage: compare-evals.py RUN.json [RUN.json ...] [--system barnhouse|baseline]
                        [--resamples N] [--by-repo]
"""

import argparse
import json
import random

METRICS = ["recall_at_10", "reciprocal_rank", "precision_at_5", "snippet_hit", "shown_coverage", "estimated_tokens"]
# Only in runs made with `eval-at-parent.py --seed-memories`; counts, so a
# significant difference is reported as "higher" or "lower".
SHIFT_METRICS = ["memory_items", "code_items", "memories_in_top10",
                 # Only in runs made with `session-benchmark.py`.
                 "session_recall", "session_tokens", "repeat_share"]


def quantile(sorted_values, q):
    """Linear interpolation between order statistics."""
    pos = q * (len(sorted_values) - 1)
    lo = int(pos)
    hi = min(lo + 1, len(sorted_values) - 1)
    return sorted_values[lo] + (sorted_values[hi] - sorted_values[lo]) * (pos - lo)


def interval(samples):
    s = sorted(samples)
    return quantile(s, 0.025), quantile(s, 0.975)


def bootstrap_means(columns, resamples, rng):
    """Means of the same resampled task indices for every column (paired)."""
    n = len(columns[0])
    out = [[] for _ in columns]
    for _ in range(resamples):
        idx = [rng.randrange(n) for _ in range(n)]
        for col, acc in zip(columns, out):
            acc.append(sum(col[i] for i in idx) / n)
    return out


def signflip_p(diffs, resamples, rng):
    """Two-sided paired permutation test of mean difference 0."""
    nonzero = [d for d in diffs if d]
    if not nonzero:
        return 1.0
    observed = abs(sum(nonzero))
    hits = 0
    for _ in range(resamples):
        s = sum(d if rng.random() < 0.5 else -d for d in nonzero)
        if abs(s) >= observed - 1e-12:
            hits += 1
    return (hits + 1) / (resamples + 1)


def report(label, ids, by_id, system, resamples):
    print(f"\n{label}: {len(ids)} paired tasks, system {system}")
    shift = [m for m in SHIFT_METRICS if ids and all(m in r[ids[0]][system] for r in by_id)]
    for metric in METRICS + shift:
        cols = []
        for m in by_id:
            col = [m[t][system].get(metric) for t in ids]
            if any(v is None for v in col):
                break
            cols.append([float(v) for v in col])
        if len(cols) != len(by_id) or not ids:
            print(f"{metric:16} (missing in some run; left out)")
            continue
        rng = random.Random(f"26:{metric}:{label}")
        means = [sum(c) / len(c) for c in cols]
        boot = bootstrap_means(cols, resamples, rng)
        parts = [f"{m:.3f} [{lo:.3f}, {hi:.3f}]" for m, (lo, hi) in zip(means, map(interval, boot))]
        print(f"{metric:16} " + "  |  ".join(parts))
        for j in range(1, len(cols)):
            diffs = [y - x for x, y in zip(cols[0], cols[j])]
            lo, hi = interval([y - x for x, y in zip(boot[0], boot[j])])
            p = signflip_p(diffs, resamples, rng)
            up = sum(1 for d in diffs if d > 0)
            down = sum(1 for d in diffs if d < 0)
            if p >= 0.05 or lo <= 0 <= hi:
                verdict = "no change"
            elif metric == "estimated_tokens":
                verdict = "fewer tokens" if hi < 0 else "more tokens"
            elif metric in SHIFT_METRICS:
                verdict = "higher" if lo > 0 else "lower"
            else:
                verdict = "better" if lo > 0 else "worse"
            print(f"{'':16} run {j} - run 0: {means[j] - means[0]:+.3f} [{lo:+.3f}, {hi:+.3f}] "
                  f"up {up} down {down} p={p:.3f} {verdict}")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("runs", nargs="+")
    ap.add_argument("--system", default="barnhouse")
    ap.add_argument("--resamples", type=int, default=10_000)
    ap.add_argument("--by-repo", action="store_true")
    a = ap.parse_args()
    runs = [json.load(open(p)) for p in a.runs]
    by_id = [{c["id"]: c for c in r["cases"]} for r in runs]
    all_ids = set().union(*(set(m) for m in by_id))
    ids = sorted(set.intersection(*(set(m) for m in by_id)))
    for i, (path, r) in enumerate(zip(a.runs, runs)):
        print(f"run {i}: {path}: {r.get('barnhouse', '?')} sha256 {str(r.get('binary_sha256', '?'))[:12]}, "
              f"dataset {r.get('dataset')}, budget {r.get('budget')}, {len(r['cases'])} tasks")
    for key in ("dataset", "budget", "method", "dataset_sha256"):
        values = {json.dumps(r.get(key)) for r in runs}
        if len(values) > 1:
            print(f"WARNING: runs differ in {key}: {', '.join(sorted(values))}")
    if not ids:
        raise SystemExit("no task is present in every run")
    for key in ("workspace_repos",):
        values = {json.dumps(r.get(key)) for r in runs}
        if len(values) > 1:
            print(f"WARNING: runs differ in {key}: results are not comparable")
    if len(ids) < len(all_ids):
        print(f"NOTE: {len(all_ids) - len(ids)} task(s) not present in every run were left out")
    print(f"seeded per metric; {a.resamples} resamples; verdict needs p < 0.05 and an interval excluding 0")
    report("all", ids, by_id, a.system, a.resamples)
    if a.by_repo:
        for repo in sorted({t.rsplit("-", 1)[0] for t in ids}):
            report(repo, [t for t in ids if t.rsplit("-", 1)[0] == repo], by_id, a.system, a.resamples)


if __name__ == "__main__":
    main()

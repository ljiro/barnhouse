#!/usr/bin/env python3
"""Paired A/B timing of read commands on one shared index (Phase 42, task 42P7; ADR 0033's protocol for timing).

Usage: python3 -I -B scripts/paired-bench.py --barnhouse BEFORE --barnhouse AFTER [--barnhouse ...]
           --repo CLONE --target FILE --samples N --warmup 5 --runs R --out DIR [--git-state refreshed|fresh]

Use it whenever the binaries share a schema (no migration between them). Per run: clone --repo (`git clone --no-hardlinks`),
`git status` once (refreshed state), create ONE workspace and index it ONCE with the first binary, check that every binary
opens that workspace without a schema problem (`doctor --json`), compare each command's stdout between the binaries
(byte-identical, recorded per command; where the first binary's output differs from itself between two calls, the differing JSON
paths are recorded in `masked_keys`; only the packet's `id`, `created_at` and `parent_id` (`$.x` or `$.data.x`) may be masked, any other differing path makes
`identical` false and is printed; a path present in only one of the two outputs is a real difference), run --warmup untimed calls of each command per binary, then time --samples
samples per command, alternating the binaries inside every sample with the order reversed every sample (B A, A B, B A ... = B A A B B A; the
starting binary rotates per run). Commands: `trace app:<target> --direction incoming --depth 3 --json`, `context compile "change how <word> works"
--json` and `search <word> --json`, where <word> is the target's file stem.

Writes one JSON per run (`run-<k>.json`) into --out and prints a summary: per binary and command the per-run p50s, their
mean and spread (max-min), the validity gate (spread > 20% of the median of the per-run p50s => invalid) and the median
per-sample ratio against the first binary (diagnostic only). `context compile` writes a packet row and an event per call, so alternation spreads that WAL growth and checkpoint cost
across the binaries. The validity gate is computed for every arm; the decision uses the BEFORE arm's. The environment strips
every `BARNHOUSE_*` variable (scale-benchmark.py strips only BARNHOUSE_WORKSPACE and BARNHOUSE_LOG). Exits 2 when two binaries have the same sha256, when a binary
cannot open the shared workspace, or on bad arguments. Hooks mutate the repository: time them as separate-arm runs instead.
Run under `caffeinate -is` with nothing else building or benchmarking. Smoke runs are not measurements.
"""
import argparse
import hashlib
import json
import math
import os
import shutil
import statistics
import subprocess
import sys
import time

GATE = 0.20  # spread over the median of per-run p50s above which a binary's series is invalid


def environment():
    """Same as scale-benchmark.py: no user or system Git config, no inherited redirections."""
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("GIT_") and not k.startswith("BARNHOUSE_")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
    return env


ENV = environment()


def die(message, code=2):
    print(f"paired-bench: {message}", file=sys.stderr)
    raise SystemExit(code)


def run(cwd, *args):
    """Returns (seconds, stdout)."""
    t = time.perf_counter()
    p = subprocess.run(args, cwd=cwd, env=ENV, capture_output=True, text=True)
    elapsed = time.perf_counter() - t
    if p.returncode != 0:
        die(f"{' '.join(args)} failed: {(p.stderr or p.stdout)[:500]}", 1)
    return elapsed, p.stdout


def nearest_rank(xs, q):
    xs = sorted(xs)
    return xs[max(0, math.ceil(q * len(xs)) - 1)]


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


# Packet fields that change on every compile: top level of the packet, which the CLI wraps in a `data` envelope.
ALLOWED_MASKS = tuple(f"{prefix}.{field}" for prefix in ("$", "$.data") for field in ("id", "created_at", "parent_id"))


def differing_paths(a, b, path="$", found=None):
    """JSON paths (list indices kept) whose values differ between two outputs; a path present in only one is marked."""
    found = [] if found is None else found
    if isinstance(a, dict) and isinstance(b, dict):
        for k in sorted(a.keys() | b.keys()):
            if k not in a or k not in b:
                found.append(f"{path}.{k} (in one run only)")
            else:
                differing_paths(a[k], b[k], f"{path}.{k}", found)
    elif isinstance(a, list) and isinstance(b, list):
        if len(a) != len(b):
            found.append(f"{path} (length {len(a)} vs {len(b)})")
        for i, (x, y) in enumerate(zip(a, b)):
            differing_paths(x, y, f"{path}[{i}]", found)
    elif a != b or type(a) is not type(b):
        found.append(path)
    return found


def masked(value, paths):
    """Remove the exact (index-free) dotted paths from a JSON object."""
    for path in paths:
        keys = path[2:].split(".")
        node = value
        for k in keys[:-1]:
            node = node.get(k) if isinstance(node, dict) else None
        if isinstance(node, dict):
            node.pop(keys[-1], None)
    return value


def commands(binary, target, word):
    return {
        "trace": [binary, "trace", f"app:{target}", "--direction", "incoming", "--depth", "3", "--json"],
        "context_compile": [binary, "context", "compile", f"change how {word} works", "--json"],
        "search": [binary, "search", word, "--json"],
    }


def check_schema(binaries, ws):
    """Every binary must open the shared workspace and agree on the schema version."""
    versions = {}
    for b in binaries:
        p = subprocess.run([b, "doctor", "--json"], cwd=ws, env=ENV, capture_output=True, text=True)
        try:
            doc = json.loads(p.stdout)
            checks = {c["id"]: c for c in doc["data"]["checks"]}
        except (ValueError, KeyError, TypeError):
            die(f"{b}: `doctor --json` gave no usable report (exit {p.returncode}): {(p.stderr or p.stdout)[:300]}")
        bad = [c for c in checks.values() if c["id"].startswith("database.") and c["status"] != "pass"]
        if p.returncode != 0 or bad:
            detail = "; ".join(f"{c['id']}: {c['detail']}" for c in bad) or f"exit {p.returncode}"
            die(f"{b} reports a database problem on the shared workspace ({detail}). "
                "The binaries do not share a schema: use separate workspaces in ABBA order instead.")
        versions[b] = checks.get("database.schema", {}).get("detail", "?")
    if len(set(versions.values())) != 1:
        die(f"binaries disagree on the schema: {versions}")
    return next(iter(versions.values()))


def one_run(args, binaries, run_index, work):
    shutil.rmtree(work, ignore_errors=True)
    repo, ws = os.path.join(work, "repo"), os.path.join(work, "ws")
    os.makedirs(ws)
    run(None, "git", "clone", "-q", "--no-hardlinks", "--", args.repo, repo)
    if args.git_state == "refreshed":
        run(repo, "git", "status", "--porcelain")
    if not os.path.isfile(os.path.join(repo, args.target)):
        die(f"{args.target} not found in the clone")
    load = os.getloadavg()
    first = binaries[0]
    run(ws, first, "init", "--id", "scale", "-q")
    run(ws, first, "repo", "add", repo, "--id", "app", "-q")
    run(ws, first, "index", "-q")
    schema = check_schema(binaries, ws)
    word = os.path.splitext(os.path.basename(args.target))[0]
    cmds = {b: commands(b, args.target, word) for b in binaries}
    names = list(cmds[first])
    identical, self_identical, masked_keys = {}, {}, {}
    for name in names:
        base = run(ws, *cmds[first][name])[1]
        outs = [base] + [run(ws, *cmds[b][name])[1] for b in binaries[1:]]
        again = run(ws, *cmds[first][name])[1]  # the first binary against itself: is the output deterministic at all?
        self_identical[name] = again == base
        if self_identical[name]:
            identical[name] = all(o == base for o in outs)
        else:  # compare with the allow-listed volatile top-level fields removed; any other volatile path is a real difference
            try:
                paths = differing_paths(json.loads(base), json.loads(again))
            except ValueError:
                paths = ["<stdout is not JSON>"]
            masked_keys[name] = paths
            rejected = [p for p in paths if p not in ALLOWED_MASKS]
            if rejected:
                print(f"paired-bench: {name}: output of {os.path.basename(first)} differs from itself at paths outside "
                      f"{', '.join(ALLOWED_MASKS)}: {', '.join(rejected)}; not comparable, identical=false", file=sys.stderr)
                identical[name] = False
            else:
                identical[name] = all(masked(json.loads(o), paths) == masked(json.loads(base), paths) for o in outs)
    for name in names:
        for b in binaries:
            for _ in range(args.warmup):
                run(ws, *cmds[b][name])
    n = len(binaries)
    times = {b: {name: [] for name in names} for b in binaries}
    for name in names:
        for s in range(args.samples):
            for j in range(n):
                b = binaries[(run_index + s + j) % n]  # rotate the start by run and by sample
                times[b][name].append(run(ws, *cmds[b][name])[0] * 1000)
    shutil.rmtree(work, ignore_errors=True)
    return {"run": run_index + 1, "loadavg": list(load), "schema": schema, "identical": identical,
            "self_identical": self_identical, "masked_keys": masked_keys,
            "order_start": os.path.basename(binaries[run_index % n]),
            "binaries": [{
                "path": b, "sha256": sha256(b),
                "results": {name: {"p50_ms": round(statistics.median(times[b][name]), 2),
                                   "p95_ms": round(nearest_rank(times[b][name], 0.95), 2),
                                   "samples_ms": [round(x, 2) for x in times[b][name]]} for name in names},
            } for b in binaries]}


def report(docs, binaries):
    names = list(docs[0]["binaries"][0]["results"])
    summary = {}
    print(f"\n{'binary':<28}{'command':<17}{'per-run p50 ms':<44}{'mean':>8}{'spread':>8}{'%med':>6}  gate")
    for bi, b in enumerate(binaries):
        for name in names:
            p50s = [d["binaries"][bi]["results"][name]["p50_ms"] for d in docs]
            med = statistics.median(p50s)
            spread = max(p50s) - min(p50s)
            invalid = bool(med) and spread > GATE * med
            ratios = []
            for d in docs:
                a = d["binaries"][0]["results"][name]["samples_ms"]
                c = d["binaries"][bi]["results"][name]["samples_ms"]
                ratios += [y / x for x, y in zip(a, c) if x > 0]
            ratio = statistics.median(ratios) if ratios else None
            summary.setdefault(os.path.basename(b), {})[name] = {
                "per_run_p50_ms": p50s, "mean_ms": round(statistics.mean(p50s), 2), "spread_ms": round(spread, 2),
                "spread_pct_of_median": round(100 * spread / med, 1) if med else None, "invalid": invalid,
                "median_sample_ratio_vs_first": round(ratio, 4) if ratio else None}
            print(f"{os.path.basename(b)[:27]:<28}{name:<17}{', '.join(f'{x:.1f}' for x in p50s):<44}"
                  f"{statistics.mean(p50s):>8.1f}{spread:>8.1f}{100 * spread / med if med else 0:>6.1f}  "
                  f"{'INVALID' if invalid else 'ok'}   ratio vs first (diagnostic): "
                  f"{'n/a' if ratio is None else format(ratio, '.3f')}")
    print("\nidentical stdout between binaries (allow-listed volatile packet fields removed where one binary differs from itself): " + ", ".join(
        f"{name}={all(d['identical'][name] for d in docs)}"
        + ("" if all(d['self_identical'][name] for d in docs) else f" (differing paths: {', '.join(docs[0]['masked_keys'][name])})")
        for name in names))
    print("load average at the start of each run: " + "; ".join(
        f"run {d['run']}: " + " ".join(f"{x:.2f}" for x in d["loadavg"]) for d in docs))
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--barnhouse", action="append", required=True, metavar="BINARY",
                        help="repeatable; first indexes the workspace; 2 or more")
    parser.add_argument("--repo", required=True, metavar="CLONE", help="local clone to copy for each run")
    parser.add_argument("--target", required=True, metavar="FILE", help="repo-relative file to trace; its stem is the query word")
    parser.add_argument("--samples", type=int, default=40, help="timed samples per binary per command per run")
    parser.add_argument("--warmup", type=int, default=5, help="untimed calls per command per binary")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--out", required=True, metavar="DIR")
    parser.add_argument("--git-state", choices=["refreshed", "fresh"], default="refreshed")
    args = parser.parse_args()
    binaries = [os.path.abspath(b) for b in args.barnhouse]
    if len(binaries) < 2:
        die("need at least two --barnhouse binaries")
    for b in binaries:
        if not os.access(b, os.X_OK):
            die(f"{b} is not an executable file")
    shas = [sha256(b) for b in binaries]
    if len(set(shas)) != len(shas):
        die("two binaries have the same sha256; a comparison of a binary with itself measures nothing")
    if min(args.samples, args.runs) < 1 or args.warmup < 0:
        die("--samples and --runs must be at least 1 and --warmup at least 0")
    args.repo = os.path.abspath(args.repo)
    out = os.path.abspath(args.out)
    os.makedirs(out, exist_ok=True)
    docs = []
    for k in range(args.runs):
        doc = one_run(args, binaries, k, os.path.join(out, "work"))
        doc.update(target=args.target, repo=args.repo, samples=args.samples, warmup=args.warmup, git_state=args.git_state)
        json.dump(doc, open(os.path.join(out, f"run-{k + 1}.json"), "w"), indent=2)
        docs.append(doc)
        print(f"run {k + 1}/{args.runs} done (start {doc['order_start']}, identical {doc['identical']})", file=sys.stderr)
    summary = report(docs, binaries)
    json.dump({"binaries": [{"path": b, "sha256": s} for b, s in zip(binaries, shas)], "gate": GATE, "summary": summary},
              open(os.path.join(out, "summary.json"), "w"), indent=2)


if __name__ == "__main__":
    main()

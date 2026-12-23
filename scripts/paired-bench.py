#!/usr/bin/env python3
"""Paired A/B timing of read commands on one shared index (Phase 42, task 42P7; ADR 0033's protocol for timing).

Usage: python3 -I -B scripts/paired-bench.py --barnhouse BEFORE --barnhouse AFTER [--barnhouse ...]
           --repo CLONE --target FILE --samples N --warmup 5 --runs R --out DIR [--git-state refreshed|fresh]
           [--control search|trace|context_compile|memory_search] [--floor-pct 2]
            [--impact LABEL=PATH#QUALIFIED ...]
       python3 -I -B scripts/paired-bench.py --selftest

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
mean and spread (max-min), the machine-state spread (diagnostic only: max-min of the BEFORE per-run p50s as % of their median) and the median
per-sample ratio against the first binary (diagnostic only). Then, per command and per binary against the FIRST one (the BEFORE), the paired
statistic of the timing protocol (docs/performance/README.md, items 4 and 5): d_r = this binary's per-run p50 minus the BEFORE's from the
same run (ms and % of the BEFORE's p50), D = median of d_r, S = max-min of d_r, M = median of the BEFORE per-run p50s, runs faster/slower,
and the verdict: `improves` if all N runs have d_r < 0, |D| > S and |D| > --floor-pct % of M; `worsens` under the same three conditions
with d_r > 0; else `no change`. The control check (--control, default `search`) is `ok` only if outputs are identical across binaries for
every command and the control's |D| <= max(1% of its M, 1 ms) with d_r not all one sign; otherwise `CONTROL: FAIL (reason)` (exit code stays 0:
the clerk reports it and stops). Everything is also written to summary.json under `paired`. --selftest checks the statistic on fixed inputs
(including the 42P2 data) and exits non-zero on a mismatch. `context compile` writes a packet row and an event per call, so alternation spreads that WAL growth and checkpoint cost
across the binaries. The environment strips
every `BARNHOUSE_*` variable (scale-benchmark.py strips only BARNHOUSE_WORKSPACE and BARNHOUSE_LOG). Exits 2 when two binaries have the same sha256, when a binary
cannot open the shared workspace, or on bad arguments. Hooks mutate the repository: time them as separate-arm runs instead.
Run under `caffeinate -is` with nothing else building or benchmarking. Smoke runs are not measurements.
"""
import atexit
import tempfile
import argparse
import hashlib
import json
import math
import os
import re
import shutil
import statistics
import subprocess
import sys
import time

# 42C8 (ADR 0075): `barnhouse init` trusts the workspace it creates in the user's trust
# file. Point every Barnhouse subprocess of this script at a private one instead.
# Binaries from before 42C8 ignore the variable.
CONFIG_DIR = tempfile.mkdtemp(prefix="barnhouse-config-")
atexit.register(shutil.rmtree, CONFIG_DIR, True)

CONTROL_REL = 0.01  # the control's |D| may be at most this share of its M ...
CONTROL_ABS_MS = 1.0  # ... or this many ms, whichever is larger


def environment():
    """Same as scale-benchmark.py: no user or system Git config, no inherited redirections."""
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("GIT_") and not k.startswith("BARNHOUSE_")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z",
               BARNHOUSE_CONFIG_DIR=CONFIG_DIR)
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


def parse_impact(value):
    """`LABEL=PATH#QUALIFIED` -> (label, spec); raises ValueError. LABEL is [a-z0-9_]+ and the spec contains `#` (42P4 ruling)."""
    label, sep, spec = value.partition("=")
    if not sep or not re.fullmatch(r"[a-z0-9_]+", label):
        raise ValueError(f"--impact {value!r}: expected LABEL=PATH#QUALIFIED with LABEL matching [a-z0-9_]+")
    path, hash_, qualified = spec.partition("#")
    if not path or not hash_ or not qualified:
        raise ValueError(f"--impact {value!r}: the value after `=` must be PATH#QUALIFIED")
    return label, spec


def commands(binary, target, word, impacts=()):
    cmds = {
        "trace": [binary, "trace", f"app:{target}", "--direction", "incoming", "--depth", "3", "--json"],
        "context_compile": [binary, "context", "compile", f"change how {word} works", "--json"],
        "search": [binary, "search", word, "--json"],
        # Spawns no Git: process start + config + SQLite open (the control for changes to Git calls; 42Q4 ruling).
        "memory_search": [binary, "memory", "search", word, "--json"],
    }
    for label, spec in impacts:
        cmds[f"impact_{label}"] = [binary, "impact", f"app:{spec}", "--depth", "1", "--json"]
    return cmds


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
    cmds = {b: commands(b, args.target, word, args.impacts) for b in binaries}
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


def paired_stats(before_runs, after_runs, floor_pct=2.0):
    """Paired statistic of the timing protocol, item 4. Inputs: per-run p50s (ms) of the BEFORE and of another binary, same runs."""
    d = [round(a - b, 4) for b, a in zip(before_runs, after_runs)]
    pct = [100 * x / b if b else None for x, b in zip(d, before_runs)]
    big_d, spread, m = statistics.median(d), max(d) - min(d), statistics.median(before_runs)
    faster, slower = sum(x < 0 for x in d), sum(x > 0 for x in d)
    strong = abs(big_d) > spread and abs(big_d) > floor_pct / 100 * m
    verdict = "improves" if faster == len(d) and strong else "worsens" if slower == len(d) and strong else "no change"
    return {"d_ms": d, "d_pct_of_before": [None if x is None else round(x, 2) for x in pct], "D_ms": round(big_d, 3),
            "S_ms": round(spread, 3), "M_ms": round(m, 2), "faster_runs": faster, "slower_runs": slower, "verdict": verdict}


def control_check(stat, outputs_identical):
    """Item 5: (valid, reason) for one binary's statistic on the control command."""
    reasons = []
    if not outputs_identical:
        reasons.append("outputs differ between binaries")
    limit = max(CONTROL_REL * stat["M_ms"], CONTROL_ABS_MS)
    if abs(stat["D_ms"]) > limit:
        reasons.append(f"control |D| {abs(stat['D_ms']):.2f} ms > {limit:.2f} ms")
    if stat["faster_runs"] == len(stat["d_ms"]) or stat["slower_runs"] == len(stat["d_ms"]):
        reasons.append("control d_r all one sign")
    return not reasons, "; ".join(reasons)


def selftest():
    before = [277.9, 173.0, 296.5, 181.1, 305.3]
    steady = [100.0] * 5
    cases = [  # name, before, d, expected verdict
        ("42P2 trace", before, [-34.70, -34.71, -34.50, -34.32, -34.66], "improves"),
        ("42P2 control search", [100.0, 98.0, 101.0, 99.0, 100.5], [-0.05, 0.01, 0.14, -0.02, -0.09], "no change"),
        ("all positive", steady, [10.0, 10.5, 10.2, 9.9, 10.1], "worsens"),
        ("mixed signs", steady, [-10.0, 10.0, -9.0, 11.0, -10.0], "no change"),
        ("|D| < S", steady, [-5.0, -5.0, -9.0, -2.0, -14.0], "no change"),
        ("|D| < 2% of M", steady, [-1.0, -1.1, -0.9, -1.0, -1.05], "no change"),
    ]
    bad = 0
    for name, b, d, want in cases:
        st = paired_stats(b, [x + y for x, y in zip(b, d)], 2.0)
        ok = st["verdict"] == want
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}: verdict {st['verdict']} (want {want}); D {st['D_ms']} S {st['S_ms']} M {st['M_ms']} "
              f"faster {st['faster_runs']} slower {st['slower_runs']}")
    cb = [100.0, 98.0, 101.0, 99.0, 100.5]
    st = paired_stats(cb, [x + y for x, y in zip(cb, [-0.05, 0.01, 0.14, -0.02, -0.09])])
    for name, stat, ident, want in [("control 42P2 search, identical", st, True, True),
                                    ("control 42P2 search, outputs differ", st, False, False),
                                    ("control all one sign", paired_stats(cb, [x + 0.1 for x in cb]), True, False),
                                    ("control |D| too large", paired_stats(cb, [x + y for x, y in zip(cb, [-3.0, 3.0, 3.1, -2.9, 3.0])]), True, False)]:
        valid, why = control_check(stat, ident)
        ok = valid == want
        bad += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {name}: valid {valid} (want {want}){' - ' + why if why else ''}")
    parsed = parse_impact("common=django/db/models/query.py#QuerySet.get")
    ok = parsed == ("common", "django/db/models/query.py#QuerySet.get")
    argv = commands("B", "t.py", "t", [parsed])["impact_common"]
    ok = ok and argv == ["B", "impact", "app:django/db/models/query.py#QuerySet.get", "--depth", "1", "--json"]
    ok = ok and list(commands("B", "t.py", "t")) == ["trace", "context_compile", "search", "memory_search"]
    for badval in ("Bad=a.py#X", "x=a.py", "=a.py#X", "a.py#X"):
        try:
            parse_impact(badval)
            ok = False
        except ValueError:
            pass
    bad += not ok
    print(f"{'ok  ' if ok else 'FAIL'} --impact parse check")
    print("selftest: " + ("FAILED" if bad else "passed"))
    return 1 if bad else 0


def report(docs, binaries, control, floor_pct):
    names = list(docs[0]["binaries"][0]["results"])
    summary = {}
    print(f"\n{'binary':<28}{'command':<17}{'per-run p50 ms':<44}{'mean':>8}{'spread':>8}{'%med':>6}")
    for bi, b in enumerate(binaries):
        for name in names:
            p50s = [d["binaries"][bi]["results"][name]["p50_ms"] for d in docs]
            med = statistics.median(p50s)
            spread = max(p50s) - min(p50s)
            ratios = []
            for d in docs:
                a = d["binaries"][0]["results"][name]["samples_ms"]
                c = d["binaries"][bi]["results"][name]["samples_ms"]
                ratios += [y / x for x, y in zip(a, c) if x > 0]
            ratio = statistics.median(ratios) if ratios else None
            summary.setdefault(os.path.basename(b), {})[name] = {
                "per_run_p50_ms": p50s, "mean_ms": round(statistics.mean(p50s), 2), "spread_ms": round(spread, 2),
                "machine_state_spread_pct": round(100 * spread / med, 1) if med else None,
                "median_sample_ratio_vs_first": round(ratio, 4) if ratio else None}
            print(f"{os.path.basename(b)[:27]:<28}{name:<17}{', '.join(f'{x:.1f}' for x in p50s):<44}"
                  f"{statistics.mean(p50s):>8.1f}{spread:>8.1f}{100 * spread / med if med else 0:>6.1f}  "
                  f"ratio vs first (diagnostic): {'n/a' if ratio is None else format(ratio, '.3f')}")
    print("(%med = machine_state_spread_pct: max-min of the absolute per-run p50s as % of their median; for the first binary it is the BEFORE's; diagnostic only)")
    identical = {name: all(d["identical"][name] for d in docs) for name in names}
    paired = {"floor_pct": floor_pct, "control": {"command": control}, "binaries": {}}
    print(f"\npaired against {os.path.basename(binaries[0])} (d_r = binary p50 - BEFORE p50 in the same run; floor {floor_pct}% of M)")
    for bi in range(1, len(binaries)):
        key = os.path.basename(binaries[bi])
        paired["binaries"][key] = {}
        for name in names:
            st = paired_stats([d["binaries"][0]["results"][name]["p50_ms"] for d in docs],
                              [d["binaries"][bi]["results"][name]["p50_ms"] for d in docs], floor_pct)
            paired["binaries"][key][name] = st
            dr = ", ".join(f"{x:+.2f} ({'n/a' if p is None else format(p, '+.1f')}%)" for x, p in zip(st["d_ms"], st["d_pct_of_before"]))
            print(f"{key[:27]}  {name}: d_r ms (%): {dr}\n    D {st['D_ms']:+.2f} ms  S {st['S_ms']:.2f} ms  M {st['M_ms']:.1f} ms  "
                  f"faster {st['faster_runs']} slower {st['slower_runs']} of {len(docs)}  VERDICT: {st['verdict']}")
    reasons = []
    for key, per in paired["binaries"].items():
        ok, why = control_check(per[control], all(identical.values()))
        if not ok:
            reasons.append(f"{key}: {why}")
    if not reasons and not all(identical.values()):
        reasons.append("outputs differ between binaries")
    valid = not reasons
    paired["control"].update(valid=valid, reason="; ".join(reasons))
    print(f"\ncontrol ({control}): ok" if valid else f"\nCONTROL: FAIL ({'; '.join(reasons)}) -- RUN IS INVALID: DO NOT USE THE VERDICTS; REPORT TO THE ARCHITECT")
    print("\nidentical stdout between binaries (allow-listed volatile packet fields removed where one binary differs from itself): " + ", ".join(
        f"{name}={all(d['identical'][name] for d in docs)}"
        + ("" if all(d['self_identical'][name] for d in docs) else f" (differing paths: {', '.join(docs[0]['masked_keys'][name])})")
        for name in names))
    print("load average at the start of each run: " + "; ".join(
        f"run {d['run']}: " + " ".join(f"{x:.2f}" for x in d["loadavg"]) for d in docs))
    return summary, paired


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--barnhouse", action="append", metavar="BINARY",
                        help="repeatable; first indexes the workspace; 2 or more")
    parser.add_argument("--repo", metavar="CLONE", help="local clone to copy for each run")
    parser.add_argument("--target", metavar="FILE", help="repo-relative file to trace; its stem is the query word")
    parser.add_argument("--samples", type=int, default=40, help="timed samples per binary per command per run")
    parser.add_argument("--warmup", type=int, default=5, help="untimed calls per command per binary")
    parser.add_argument("--runs", type=int, default=5)
    parser.add_argument("--out", metavar="DIR")
    parser.add_argument("--control", default="search", metavar="NAME", help="negative-control command the change does not touch: trace, context_compile, search or memory_search (default search; memory_search spawns no Git)")
    parser.add_argument("--impact", action="append", default=[], metavar="LABEL=PATH#QUALIFIED",
                        help="repeatable; adds the command impact_LABEL = `impact app:PATH#QUALIFIED --depth 1 --json`")
    parser.add_argument("--floor-pct", type=float, default=2.0, help="improves/worsens needs |D| above this %% of M (default 2)")
    parser.add_argument("--selftest", action="store_true", help="check the paired statistic on fixed inputs and exit")
    parser.add_argument("--git-state", choices=["refreshed", "fresh"], default="refreshed")
    args = parser.parse_args()
    if args.selftest:
        raise SystemExit(selftest())
    if not (args.barnhouse and args.repo and args.target and args.out):
        die("--barnhouse, --repo, --target and --out are required")
    if args.control not in ("trace", "context_compile", "search", "memory_search"):
        die(f"unknown --control {args.control!r}: use trace, context_compile, search or memory_search")
    if args.floor_pct < 0:
        die("--floor-pct must not be negative")
    args.impacts = []
    for value in args.impact:
        try:
            label, spec = parse_impact(value)
        except ValueError as e:
            die(str(e))
        if any(label == seen for seen, _ in args.impacts):
            die(f"--impact label {label!r} given twice")
        args.impacts.append((label, spec))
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
    summary, paired = report(docs, binaries, args.control, args.floor_pct)
    json.dump({"binaries": [{"path": b, "sha256": s} for b, s in zip(binaries, shas)], "summary": summary, "paired": paired},
              open(os.path.join(out, "summary.json"), "w"), indent=2)


if __name__ == "__main__":
    main()

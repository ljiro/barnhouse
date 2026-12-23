#!/usr/bin/env python3
"""Measure how quickly edits reach the index (Phase 13).

Usage: python3 -I scripts/freshness-benchmark.py BARNHOUSE_BINARY CLONES_DIR OUT_JSON

CLONES_DIR holds the pinned benchmark clones made by scripts/benchmark.sh
(hono, zod, ky). Files are edited in place and restored afterwards with
`git checkout -- <path>` and removal of files this script created; nothing
else in the clones is touched.

Measures, on one workspace with the three repositories:
  query_overhead   search latency with indexing.auto_refresh on vs off (clean tree)
  hook_edit        Claude Code PostToolUse hook latency after an edit, then
                   whether search and trace see the edit with auto_refresh off
                   (so only the hook could have indexed it)
  unhooked_edit    first query after an edit made without a hook
  concurrent       N hooks at once on N files: lost updates
  interrupted      `index refresh` killed mid-run: consistency afterwards
"""

import atexit
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

# 42C8 (ADR 0075): `barnhouse init` trusts the workspace it creates in the user's trust
# file. Point every Barnhouse subprocess of this script at a private one instead.
# Binaries from before 42C8 ignore the variable.
CONFIG_DIR = tempfile.mkdtemp(prefix="barnhouse-config-")
atexit.register(shutil.rmtree, CONFIG_DIR, True)
os.environ["BARNHOUSE_CONFIG_DIR"] = CONFIG_DIR

BIN, CLONES, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
REPOS = ["hono", "zod", "ky"]
EDIT_FILE = ("hono", "src/hono.ts")


def run(ws, *args, stdin=None, check=True):
    p = subprocess.run([BIN, *args], cwd=ws, input=stdin, capture_output=True, text=True)
    if check and p.returncode != 0:
        raise SystemExit(f"barnhouse {' '.join(args)} failed: {p.stderr}")
    return p


def timed(fn):
    t = time.perf_counter()
    r = fn()
    return time.perf_counter() - t, r


def data(p):
    return json.loads(p.stdout)["data"]


def set_auto_refresh(ws, on):
    path = os.path.join(ws, ".barnhouse/config.toml")
    text = open(path).read()
    a, b = ("false", "true") if on else ("true", "false")
    open(path, "w").write(text.replace(f"auto_refresh = {a}", f"auto_refresh = {b}"))


def found(ws, symbol):
    items = data(run(ws, "search", symbol, "--json"))["items"]
    return any(symbol in (i.get("title") or "") or symbol in json.dumps(i) for i in items)


def hook(ws, repo, rel):
    path = os.path.join(CLONES, repo, rel)
    event = {"session_id": "bench", "cwd": os.path.join(CLONES, repo),
             "hook_event_name": "PostToolUse", "tool_name": "Edit",
             "tool_input": {"file_path": path}}
    return subprocess.Popen([BIN, "hooks", "claude-code", "run", "--workspace", ws], cwd=ws,
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, text=True), json.dumps(event)


def append(repo, rel, text):
    with open(os.path.join(CLONES, repo, rel), "a") as f:
        f.write(text)


def restore(repo, rels):
    subprocess.run(["git", "-C", os.path.join(CLONES, repo), "checkout", "-q", "--", *rels], check=True)


def summary(xs):
    xs = sorted(xs)
    return {"runs": len(xs), "median_ms": round(statistics.median(xs) * 1000, 1),
            "max_ms": round(xs[-1] * 1000, 1)}


def main():
    ws = tempfile.mkdtemp(prefix="barnhouse-fresh-")
    result = {"barnhouse": run(ws, "--version").stdout.strip()}
    try:
        run(ws, "init", "--id", "fresh", "-q")
        for r in REPOS:
            run(ws, "repo", "add", os.path.join(CLONES, r), "--id", r, "-q")
        run(ws, "index", "-q")
        files = {r: data(run(ws, "index", "status", r, "--json"))[0]["current"]["file_count"] for r in REPOS}
        result["files"] = files

        # Query overhead on a clean tree.
        overhead = {}
        for on in (False, True):
            set_auto_refresh(ws, on)
            run(ws, "search", "Router", "-q")  # warm caches
            overhead["auto_refresh_on" if on else "auto_refresh_off"] = summary(
                [timed(lambda: run(ws, "search", "Router", "-q"))[0] for _ in range(15)])
        result["query_overhead"] = overhead

        # Hook-reported edits; verify with auto_refresh off.
        repo, rel = EDIT_FILE
        set_auto_refresh(ws, True)
        hook_times, visible = [], []
        for i in range(10):
            append(repo, rel, f"\nfunction bhCallee{i}() {{}}\nexport function bhCaller{i}() {{ bhCallee{i}() }}\n")
            proc, event = hook(ws, repo, rel)
            t, _ = timed(lambda: proc.communicate(event))
            hook_times.append(t)
            set_auto_refresh(ws, False)
            trace = data(run(ws, "trace", f"{repo}:{rel}#bhCaller{i}", "--json"))
            calls = [e for e in trace.get("steps", []) if "bhCallee" in json.dumps(e)]
            visible.append(found(ws, f"bhCaller{i}") and bool(calls))
            set_auto_refresh(ws, True)
        restore(repo, [rel])
        result["hook_edit"] = {**summary(hook_times), "visible_to_search_and_trace": sum(visible),
                               "edits": len(visible)}

        # Edits without hooks: the first query refreshes.
        query_times, seen = [], 0
        for i in range(10):
            append(repo, rel, f"\nexport function bhUnhooked{i}() {{}}\n")
            t, p = timed(lambda: run(ws, "search", f"bhUnhooked{i}", "--json"))
            query_times.append(t)
            seen += any(f"bhUnhooked{i}" in json.dumps(x) for x in data(p)["items"])
        restore(repo, [rel])
        unhooked = summary(query_times)
        unhooked["visible"] = seen
        result["unhooked_edit"] = unhooked

        # Concurrent hooks on different files: no lost updates.
        targets = [(r, p) for r in REPOS for p in subprocess.run(
            ["git", "-C", os.path.join(CLONES, r), "ls-files", "*.ts"],
            capture_output=True, text=True, check=True).stdout.split()[:8]]
        rounds = []
        for round_ in range(3):
            for n, (r, p) in enumerate(targets):
                append(r, p, f"\nexport function bhConcurrent{round_}x{n}() {{}}\n")
            procs = [hook(ws, r, p) for r, p in targets]
            t0 = time.perf_counter()
            for proc, event in procs:
                proc.stdin.write(event)
                proc.stdin.close()
            errors = []
            for proc, _ in procs:
                proc.wait()
                err = proc.stderr.read().strip()
                if err:
                    errors.append(err)
            elapsed = time.perf_counter() - t0
            set_auto_refresh(ws, False)
            missing = [n for n in range(len(targets)) if not found(ws, f"bhConcurrent{round_}x{n}")]
            queued = sum(s["queued"] for s in data(run(ws, "index", "status", "--json")))
            set_auto_refresh(ws, True)
            rounds.append({"hooks": len(targets), "wall_ms": round(elapsed * 1000, 1),
                           "lost": len(missing), "queued_after": queued,
                           "hook_errors": errors})
        for r in REPOS:
            restore(r, [p for rr, p in targets if rr == r])
        result["concurrent"] = rounds

        # Interrupted refresh: kill -9 mid-run, then check consistency.
        set_auto_refresh(ws, False)
        many = subprocess.run(["git", "-C", os.path.join(CLONES, "hono"), "ls-files", "src/**/*.ts"],
                              capture_output=True, text=True, check=True).stdout.split()[:200]
        for n, p in enumerate(many):
            append("hono", p, f"\nexport function bhKilled{n}() {{}}\n")
        before = data(run(ws, "index", "status", "hono", "--json"))[0]["current"]["id"]
        proc = subprocess.Popen([BIN, "index", "refresh", "-q", *[f"hono:{p}" for p in many]], cwd=ws)
        time.sleep(0.05)
        proc.kill()
        proc.wait()
        st = data(run(ws, "index", "status", "hono", "--json"))[0]
        doctor = run(ws, "doctor", "--json", check=False)
        doctor_ok = doctor.returncode == 0
        after = run(ws, "index", "refresh", "--json")
        complete = all(found(ws, f"bhKilled{n}") for n in (0, len(many) // 2, len(many) - 1))
        restore("hono", many)
        set_auto_refresh(ws, True)
        result["interrupted"] = {
            "paths": len(many),
            "snapshot_switched_before_kill": st["current"]["id"] != before,
            "queued_after_kill": st["queued"],
            "doctor_ok": doctor_ok,
            "resumed_outcome": [r["outcome"] for r in data(after)["repositories"]],
            "all_visible_after_resume": complete,
        }
        run(ws, "index", "-q")
    finally:
        shutil.rmtree(ws, ignore_errors=True)
    json.dump(result, open(OUT, "w"), indent=2)
    print(json.dumps(result, indent=2))


main()

#!/usr/bin/env python3
"""Measure edit-time context offline (Phase 14).

Usage: python3 -I scripts/edit-context-benchmark.py BARNHOUSE_BINARY CLONES_DIR OUT_JSON

CLONES_DIR holds the pinned benchmark clones made by scripts/benchmark.sh
(hono, zod, ky; click, httpx, flask). One workspace per corpus.

Without a live agent, this measures what the hooks would add, not whether
agents use it:

  co_change   For each Phase 10 task whose commit changed two or more files:
              treat the first changed file as the one being edited, and check
              how many of the *other* files changed in that commit appear in
              its after-edit dependents (`barnhouse context file`). Reports
              recall over those files, tasks with at least one hit, and the
              size of the text an agent would receive.
  hooks       Latency of the PreToolUse / PostToolUse hook processes with
              context.edit_time on and off, deduplication (second delivery
              empty) and one activity entry per delivery.

Files are edited in place for the hook timing and restored with
`git checkout -- <path>`.
"""

import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

BIN, CLONES, OUT = sys.argv[1], sys.argv[2], sys.argv[3]
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CORPORA = {
    "ts": (["hono", "zod", "ky"], ["public-ts", "public-ts-holdout"]),
    "py": (["click", "httpx", "flask"], ["public-py", "public-py-holdout"]),
}
AFTER_EDIT_CHARS = 3000  # cap used by the hook


def run(ws, *args, stdin=None, check=True):
    p = subprocess.run([BIN, *args], cwd=ws, input=stdin, capture_output=True, text=True)
    if check and p.returncode != 0:
        raise SystemExit(f"barnhouse {' '.join(args)} failed: {p.stderr}")
    return p


def summary(xs):
    xs = sorted(xs)
    return {"runs": len(xs), "median_ms": round(statistics.median(xs) * 1000, 1),
            "max_ms": round(xs[-1] * 1000, 1)}


def is_test(path):
    name = os.path.basename(path)
    return "test" in path.split("/")[0:2] or name.startswith("test_") or ".test." in name or ".spec." in name \
        or "/tests/" in f"/{path}" or "/__tests__/" in path


def workspace(repos):
    ws = tempfile.mkdtemp(prefix="barnhouse-ctx-")
    run(ws, "init", "--id", "ctx", "-q")
    for r in repos:
        run(ws, "repo", "add", os.path.join(CLONES, r), "--id", r, "-q")
    run(ws, "index", "-q")
    return ws


def co_change(ws, datasets):
    tasks = hits = files = found = 0
    sizes, times, dependents = [], [], []
    for name in datasets:
        for case in json.load(open(os.path.join(ROOT, "fixtures/eval", f"{name}.json")))["cases"]:
            rel = case["relevant"]
            if len(rel) < 2:
                continue
            # The edited file: the first non-test file (else the first file).
            seed = next((r for r in rel if not is_test(r.split(":", 1)[1])), rel[0])
            others = {r for r in rel if r != seed}
            t = time.perf_counter()
            p = run(ws, "context", "file", seed, "--json", check=False)
            times.append(time.perf_counter() - t)
            if p.returncode != 0:
                continue
            d = json.loads(p.stdout)["data"]
            deps = {f"{x['repository_id']}:{x['path']}" for x in d["dependents"]}
            text = run(ws, "context", "file", seed).stdout
            tasks += 1
            files += len(others)
            n = len(others & deps)
            found += n
            hits += n > 0
            dependents.append(len(d["dependents"]))
            sizes.append(min(len(text), AFTER_EDIT_CHARS))
    return {
        "tasks": tasks,
        "co_changed_files": files,
        "co_changed_files_named": found,
        "recall": round(found / files, 3) if files else None,
        "tasks_with_a_hit": hits,
        "dependents_per_task_median": statistics.median(dependents) if dependents else 0,
        "after_edit_chars_median": statistics.median(sizes) if sizes else 0,
        "after_edit_chars_max": max(sizes) if sizes else 0,
        "context_file_latency": summary(times),
    }


def set_context(ws, setting):
    path = os.path.join(ws, ".barnhouse/config.toml")
    text = open(path).read()
    if "[context]" in text:
        text = text.split("\n[context]")[0]
    open(path, "w").write(f"{text}\n[context]\n{setting}\n")


def hook(ws, event):
    t = time.perf_counter()
    p = subprocess.run([BIN, "hooks", "claude-code", "run", "--workspace", ws],
                       input=json.dumps(event), capture_output=True, text=True)
    return time.perf_counter() - t, p.stdout


def hooks(ws):
    repo, rel = "hono", "src/hono-base.ts"
    path = os.path.join(CLONES, repo, rel)
    result = {}
    for on in (False, True):
        set_context(ws, f"edit_time = {'true' if on else 'false'}")
        pre_t, post_t, outputs = [], [], 0
        for i in range(10):
            session = f"bench-{on}-{i}"
            pre = {"session_id": session, "cwd": os.path.join(CLONES, repo), "hook_event_name": "PreToolUse",
                   "tool_name": "Edit", "tool_input": {"file_path": path}}
            t, out = hook(ws, pre)
            pre_t.append(t)
            with open(path, "a") as f:
                f.write(f"\nexport const bhCtx{i} = {i}\n")
            post = dict(pre, hook_event_name="PostToolUse")
            t, out = hook(ws, post)
            post_t.append(t)
            outputs += bool(out.strip())
            # Same session, same dependents: nothing new.
            _, again = hook(ws, post)
            if again.strip():
                result.setdefault("repeated_deliveries", 0)
                result["repeated_deliveries"] = result.get("repeated_deliveries", 0) + 1
            subprocess.run(["git", "-C", os.path.join(CLONES, repo), "checkout", "-q", "--", rel], check=True)
        result["edit_time_on" if on else "edit_time_off"] = {
            "pre_tool_use": summary(pre_t), "post_tool_use": summary(post_t),
            "post_edit_deliveries": outputs}
    result.setdefault("repeated_deliveries", 0)
    log = json.loads(run(ws, "activity", "--limit", "500", "--json").stdout)["data"]
    result["activity_after_edit_entries"] = sum(
        1 for e in log if e.get("kind") == "context_injected" and e.get("tool") == "after edit")
    return result


def main():
    result = {"barnhouse": run(ROOT, "--version").stdout.strip()}
    for corpus, (repos, datasets) in CORPORA.items():
        ws = workspace(repos)
        try:
            result[corpus] = {"co_change": co_change(ws, datasets)}
            if corpus == "ts":
                result[corpus]["hooks"] = hooks(ws)
        finally:
            shutil.rmtree(ws, ignore_errors=True)
    json.dump(result, open(OUT, "w"), indent=2)
    print(json.dumps(result, indent=2))


main()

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

Commit replay (Phase 30):

  python3 -I scripts/edit-context-benchmark.py --replay BARNHOUSE_BINARY \
      CLONES_DIR OUT_JSON [--commits N] [--repos a,b]

For the last N non-merge commits before each clone's pinned HEAD (ts, py and
go corpora) that change two or more files including source: index the parent,
apply one non-test source file's change, run the PostToolUse hook, and score
which of the commit's other changed files (those existing at the parent) are
among the file's dependents. Cases are split by whether the file's exported
declarations changed (a regex reading, not the index) and whether it removed
or renamed a declaration. It also reports the co-change rate of listed
importers (the 23e threshold) and, with `impact --tests`, the run-everything
rate of each whole commit and the recall of the tests a commit changed when
only its other changes are applied. Changed tests are a proxy for affected
tests: unchanged tests may be affected, and changed ones need not be.
Replay works on copies of the clones; it needs blobs (network for blobless
clones).

Without --replay, files are edited in place for the hook timing and restored with
`git checkout -- <path>`.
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
import re

# 42C8 (ADR 0075): `barnhouse init` trusts the workspace it creates in the user's trust
# file. Point every Barnhouse subprocess of this script at a private one instead.
# Binaries from before 42C8 ignore the variable.
CONFIG_DIR = tempfile.mkdtemp(prefix="barnhouse-config-")
atexit.register(shutil.rmtree, CONFIG_DIR, True)
os.environ["BARNHOUSE_CONFIG_DIR"] = CONFIG_DIR

REPLAY = "--replay" in sys.argv
ARGS = [a for a in sys.argv[1:] if a != "--replay"]


def option(name, default):
    if name not in ARGS:
        return default
    i = ARGS.index(name)
    value = ARGS[i + 1]
    del ARGS[i:i + 2]
    return value


COMMITS = int(option("--commits", 60))
ONLY = option("--repos", "")
BIN, CLONES, OUT = os.path.abspath(ARGS[0]), os.path.abspath(ARGS[1]), ARGS[2]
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


# --- commit replay -----------------------------------------------------------

SOURCE = (".ts", ".tsx", ".js", ".jsx", ".mjs", ".cjs", ".py", ".go")
REPLAY_REPOS = ["hono", "zod", "ky", "click", "httpx", "flask", "gin", "chi", "cobra"]
FILES_PER_COMMIT = 5
NOT_NAMES = {"if", "for", "while", "switch", "catch", "function", "return", "constructor", "super"}


def git(repo, *args, binary=False):
    p = subprocess.run(["git", "-C", repo, "-c", "core.hooksPath=/dev/null", *args],
                       capture_output=True, text=not binary)
    if p.returncode != 0:
        raise SystemExit(f"git {' '.join(args)} failed in {repo}: {p.stderr}")
    return p.stdout


def declarations(path, text):
    """(names declared, exported declaration headers), read with regexes."""
    names, exported = set(), set()
    if path.endswith(".go"):
        for m in re.finditer(r"^(?:func\s+(?:\([^)]*\)\s*)?|type\s+)([A-Za-z_]\w*)[^{\n]*", text, re.M):
            names.add(m[1])
            if m[1][0].isupper():
                exported.add(" ".join(m[0].split()))
        for m in re.finditer(r"^(?:var|const)\s+([A-Za-z_]\w*)", text, re.M):
            names.add(m[1])
            if m[1][0].isupper():
                exported.add(m[1])
    elif path.endswith(".py"):
        for m in re.finditer(r"^[ \t]*(?:async\s+)?(?:def|class)\s+(\w+)(\s*\([^)]*\))?[^:\n]*", text, re.M):
            names.add(m[1])
            if not m[1].startswith("_") or m[1].startswith("__"):
                exported.add(" ".join(m[0].split()))
        for m in re.finditer(r"^([A-Za-z_]\w*)\s*(?::[^=\n]+)?=(?!=)", text, re.M):
            names.add(m[1])
            if not m[1].startswith("_"):
                exported.add(m[1])
    else:
        decl = r"^(export\s+)?(?:default\s+)?(?:declare\s+)?(?:abstract\s+)?(?:async\s+)?" \
               r"(function\*?|class|interface|type|enum|const|let|var)\s+([A-Za-z_$][\w$]*)"
        for m in re.finditer(decl, text, re.M):
            names.add(m[3])
            if m[1]:
                # The header: up to the body (or the line's end for values).
                rest = text[m.start():m.start() + 600]
                end = re.search(r"\{|=>|\n\n" if m[2] in ("function", "function*", "class") else r"\n", rest)
                exported.add(" ".join(rest[: end.start() if end else len(rest)].split()))
        for m in re.finditer(r"^export\s*(?:type\s*)?(\{[^}]*\}|\*)[^\n;]*|^(?:module\.)?exports\b[^\n]*", text, re.M):
            exported.add(" ".join(m[0].split()))
        method = r"^[ \t]+(?:(?:public|private|protected|static|async|override|readonly|get|set)\s+)*" \
                 r"([A-Za-z_$#][\w$]*)\s*(?:<[^>\n]*>)?\([^;\n]*\)\s*(?::[^{;\n]+)?\{"
        for m in re.finditer(method, text, re.M):
            if m[1] not in NOT_NAMES:
                names.add(m[1])
    return names, exported


def commits_of(repo):
    """(sha, [(status, path)]) of recent commits changing 2+ files with source."""
    out, found = git(repo, "log", "--no-merges", "--format=%H", "-n", str(COMMITS * 8)), []
    for sha in out.split():
        if len(found) >= COMMITS:
            break
        fields = git(repo, "diff-tree", "-r", "--no-renames", "--name-status", "-z",
                     "--no-commit-id", sha).split("\0")
        changes = list(zip(fields[0::2], fields[1::2]))
        if 2 <= len(changes) <= 30 and any(
                st == "M" and p.endswith(SOURCE) and not is_test_file(p) for st, p in changes):
            found.append((sha, changes))
    return found


def is_test_file(path):
    return is_test(path) or path.endswith("_test.go") or path.endswith("_test.py") \
        or re.search(r"(^|/)(test|tests|__tests__|spec|e2e|testdata|test-d)/|\.test-d\.", path) is not None


def apply(work, sha, changes):
    for status, path in changes:
        if status == "D":
            try:
                os.remove(os.path.join(work, path))
            except FileNotFoundError:
                pass
        else:
            target = os.path.join(work, path)
            os.makedirs(os.path.dirname(target), exist_ok=True)
            with open(target, "wb") as f:
                f.write(git(work, "cat-file", "blob", f"{sha}:{path}", binary=True))


def restore(work):
    git(work, "checkout", "-q", "-f", "--", ".")
    git(work, "clean", "-qfd")


def affected(ws, repo):
    p = run(ws, "impact", "--tests", repo, "--json", check=False)
    if p.returncode != 0:
        return None  # a "before" binary without the feature
    return json.loads(p.stdout)["data"]["repositories"][0]


def replay_repo(repo, scratch):
    work = os.path.join(scratch, repo)
    subprocess.run(["cp", "-cR" if sys.platform == "darwin" else "-R",
                    os.path.join(CLONES, repo), work], check=True)
    restore(work)
    commits = commits_of(work)
    ws = os.path.join(scratch, f"ws-{repo}")
    os.mkdir(ws)
    run(ws, "init", "--id", "replay", "-q")
    run(ws, "repo", "add", work, "--id", repo, "-q")
    set_context(ws, "edit_time = true")
    cases, tests = [], []
    for n, (sha, changes) in enumerate(commits):
        restore(work)
        git(work, "checkout", "-q", "-f", f"{sha}^")
        run(ws, "index", "-q")
        existing = {p for st, p in changes if st != "A"}
        seeds = [p for st, p in changes if st == "M" and p.endswith(SOURCE) and not is_test_file(p)]
        for path in seeds[:FILES_PER_COMMIT]:
            old = git(work, "cat-file", "blob", f"{sha}^:{path}", binary=True).decode("utf-8", "replace")
            new = git(work, "cat-file", "blob", f"{sha}:{path}", binary=True).decode("utf-8", "replace")
            (old_names, old_exports), (new_names, new_exports) = declarations(path, old), declarations(path, new)
            apply(work, sha, [("M", path)])
            event = {"session_id": f"replay-{n}-{len(cases)}", "cwd": work,
                     "hook_event_name": "PostToolUse", "tool_name": "Edit",
                     "tool_input": {"file_path": os.path.join(work, path)}}
            seconds, out = hook(ws, event)
            d = json.loads(run(ws, "context", "file", f"{repo}:{path}", "--json").stdout)["data"]
            listed = {x["path"] for x in d["dependents"] if x["repository_id"] == repo}
            importers = {x["path"] for x in d["dependents"]
                         if x["repository_id"] == repo and x["relationship"] == "imports"}
            others = existing - {path}
            cases.append({
                "repo": repo, "commit": sha[:10], "path": path,
                "exports_changed": old_exports != new_exports,
                "removed_or_renamed": bool(old_names - new_names),
                "others": len(others), "named": len(others & listed),
                "listed": len(listed), "importers": len(importers),
                "importers_co_changed": len(importers & others),
                "hook_ms": round(seconds * 1000, 1), "hook_chars": len(out),
            })
            restore(work)
            run(ws, "index", "-q")
        # Affected tests of the whole commit, then without its test changes.
        apply(work, sha, changes)
        whole = affected(ws, repo)
        restore(work)
        if whole is None:
            continue
        wanted = {p for st, p in changes if st == "M" and p.endswith(SOURCE) and is_test_file(p)}
        rest = [(st, p) for st, p in changes if not is_test_file(p)]
        case = {"repo": repo, "commit": sha[:10], "run_everything": whole["run_everything"],
                "tests_listed": len(whole["tests"])}
        if wanted and rest:
            run(ws, "index", "-q")
            apply(work, sha, rest)
            part = affected(ws, repo)
            restore(work)
            case.update(changed_tests=len(wanted), part_run_everything=bool(part["run_everything"]),
                        found=len(wanted & set(part["tests"])))
        tests.append(case)
    return cases, tests


def percentile(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(round(q * (len(xs) - 1))))] if xs else None


def ratio(a, b):
    return round(a / b, 3) if b else None


def score(cases):
    total = lambda key: sum(c[key] for c in cases)
    return {"cases": len(cases), "co_changed_files": total("others"),
            "co_changed_files_named": total("named"), "recall": ratio(total("named"), total("others")),
            "listed": total("listed"), "precision": ratio(total("named"), total("listed")),
            "importers_listed": total("importers"),
            "importers_co_changed": total("importers_co_changed"),
            "importer_co_change_rate": ratio(total("importers_co_changed"), total("importers")),
            "hook_p50_ms": percentile([c["hook_ms"] for c in cases], 0.5),
            "hook_p95_ms": percentile([c["hook_ms"] for c in cases], 0.95),
            "hook_chars_median": statistics.median([c["hook_chars"] for c in cases]) if cases else None}


def reason_kind(reason):
    m = re.match(r"^(.*?) ((?:was|is) .*)$", reason)
    return f"{os.path.splitext(m[1])[1] or os.path.basename(m[1])} {m[2]}" if m else reason


def score_tests(tests):
    if not tests:
        return None
    reasons = {}
    for t in tests:
        for r in {reason_kind(r) for r in t["run_everything"] if not r.startswith("and ")}:
            reasons[r] = reasons.get(r, 0) + 1
    proxy = [t for t in tests if "changed_tests" in t]
    answered = [t for t in proxy if not t["part_run_everything"]]
    whole = sum(bool(t["run_everything"]) for t in tests)
    docs = sum(bool(t["run_everything"]) and all(
        reason_kind(r).startswith((".md ", ".mdx ", ".rst ", ".txt ")) and "deleted" not in r
        for r in t["run_everything"]) for t in tests)
    return {"commits": len(tests), "run_everything": whole, "run_everything_only_for_docs": docs,
            "run_everything_rate": ratio(whole, len(tests)), "reasons": reasons,
            "proxy_commits": len(proxy), "proxy_run_everything": len(proxy) - len(answered),
            "answered_changed_tests": sum(t["changed_tests"] for t in answered),
            "answered_found": sum(t["found"] for t in answered),
            "answered_recall": ratio(sum(t["found"] for t in answered),
                                     sum(t["changed_tests"] for t in answered))}


def replay():
    cases, tests = [], []
    scratch = os.path.realpath(tempfile.mkdtemp(prefix="barnhouse-replay-"))
    try:
        for repo in ONLY.split(",") if ONLY else REPLAY_REPOS:
            c, t = replay_repo(repo, scratch)
            cases += c
            tests += t
            print(repo, len(c), "cases", file=sys.stderr, flush=True)
            shutil.rmtree(os.path.join(scratch, repo))
    finally:
        shutil.rmtree(scratch, ignore_errors=True)
    result = {
        "barnhouse": run(ROOT, "--version").stdout.strip(),
        "all": score(cases),
        "exports_changed": score([c for c in cases if c["exports_changed"]]),
        "exports_unchanged": score([c for c in cases if not c["exports_changed"]]),
        "removed_or_renamed": score([c for c in cases if c["removed_or_renamed"]]),
        "per_repo": {r: score([c for c in cases if c["repo"] == r]) for r in {c["repo"] for c in cases}},
        "affected_tests": score_tests(tests),
        "cases": cases,
        "test_cases": tests,
    }
    json.dump(result, open(OUT, "w"), indent=1)
    print(json.dumps({k: v for k, v in result.items() if k not in ("cases", "test_cases", "per_repo")}, indent=2))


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


replay() if REPLAY else main()

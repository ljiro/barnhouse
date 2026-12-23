#!/usr/bin/env python3
"""Live-agent A/B: headless Claude Code on bug-fix tasks, with and without
Barnhouse (Phase 27).

Each task is a commit that fixes a bug and changes tests (SWE-bench style,
hidden tests). A session starts at the commit's parent, without the
commit's test changes; the agent gets only an issue-style description of
the observable bug (no test files, test names or fixed locations) and must
fix it. After the session the commit's test files are written over the
agent's copy (any agent edits to them are recorded, then discarded; other
tracked files under the test directories are restored and files the agent
added there are removed), and the task's test files are run: pass = they
all pass.

Arms (the Barnhouse CLI and web tools are blocked in all of them):
  none       no Barnhouse
  mcp        Barnhouse's MCP server (`--mcp-config`, as `barnhouse setup
             claude-code` would register it)
  mcp+hooks  MCP plus Barnhouse's Claude Code hooks (`barnhouse hooks
             claude-code settings`, passed with `--settings`)

Every session directory holds all repositories of the task set as siblings
(`<session>/ws/<repo>`): the task's repository at the parent commit, the
others at their pinned commits, in every arm, so all arms see the same
files. The agent runs in the task repository. For Barnhouse arms
`<session>/ws` is a Barnhouse workspace registering all of them, indexed
before the timed run, so search has to pick the right repository.

Isolation: each repository copy holds only the history up to its commit (no
remote, no tags, so the fix is not in `git log`); the task copy has its own
virtualenv (`.venv`, ignored through .git/info/exclude). User and project
Claude Code settings are not loaded (`--setting-sources ""`), only the arm's
MCP servers are (`--strict-mcp-config`), auto-memory is off and sessions are
not persisted. The init message's tools and MCP servers are stored with each
result (check them). `--bare` is not used: it ignores the OAuth login. The
network is not blocked: an agent could still fetch the upstream repository
with Bash.

Usage:
  live-ab.py verify --clones DIR --work DIR [--only ID ...]
      check that each task's tests fail at parent+tests and pass at the
      commit; records the failing tests in the tasks file
  live-ab.py run --clones DIR --out DIR [--tasks N] [--only ID ...] [--arms A ...]
                 [--runs N] [--resume] [--dry-run] [--timeout S] [--budget-usd X]
  live-ab.py summary --out DIR

CLONES holds full (not blobless) clones of the repositories (`<clones>/<repo>`,
e.g. those of scripts/benchmark.sh); they are only read. Results:
OUT/results.jsonl (one row per session), OUT/summary.json and a table on
stdout; per-session files (transcript.jsonl, agent.diff, test output,
Barnhouse activity) under OUT/sessions/. Needs `uv` (virtualenvs;
dependencies resolved as of the task commit's date) and network access for
the first install of each package.
"""

import atexit
import tempfile
import argparse
import hashlib
import json
import math
import os
import platform
import shutil
import signal
import statistics
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

# 42C8 (ADR 0075): `barnhouse init` trusts the workspace it creates in the user's trust
# file. Point every Barnhouse subprocess of this script at a private one instead.
# Binaries from before 42C8 ignore the variable.
CONFIG_DIR = tempfile.mkdtemp(prefix="barnhouse-config-")
atexit.register(shutil.rmtree, CONFIG_DIR, True)

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
TASKS = os.path.join(ROOT, "fixtures", "live-ab", "tasks.json")
ARMS = ("none", "mcp", "mcp+hooks")
TEST_TIMEOUT = 900
# Environment variables not passed to sessions and tests (the calling
# agent's own session, Python and API settings).
DROP_ENV = ("CLAUDE", "OPENCODE", "ANTHROPIC", "AI_AGENT", "PYTHON", "VIRTUAL_ENV", "BARNHOUSE")
DISALLOWED = ["Bash(barnhouse:*)", "Bash(*barnhouse *)", "WebSearch", "WebFetch"]
PROMPT = ("{issue}\n\n"
          "Fix this bug in the repository in the current directory. Its Python "
          "environment is `.venv` (for example `.venv/bin/python -m pytest` runs the tests).")


def clean_env(**extra):
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith(DROP_ENV)}
    env["BARNHOUSE_CONFIG_DIR"] = CONFIG_DIR  # the prefix filter above drops the caller's
    env.update(extra)
    return env


def run(args, cwd=None, check=True, timeout=None, env=None):
    p = subprocess.run(args, cwd=cwd, capture_output=True, text=True, timeout=timeout,
                       env=env or clean_env())
    if check and p.returncode != 0:
        raise RuntimeError(f"{args[0]} {' '.join(args[1:4])} … failed ({p.returncode}): "
                           f"{(p.stderr or p.stdout).strip()[-2000:]}")
    return p


def git(repo, *args, check=True):
    return run(["git", "-C", repo, *args], check=check).stdout


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def load_tasks():
    with open(TASKS) as f:
        return json.load(f)


def test_dirs(task):
    return sorted({p.split("/", 1)[0] + "/" for p in task["test_files"]})


# --- repository copies ----------------------------------------------------------

def make_copy(origin, ref, dest):
    """Clone the history up to REF from ORIGIN into DEST (no remote, no tags)."""
    os.makedirs(dest)
    git(dest, "init", "-q", "-b", "main")
    git(dest, "fetch", "-q", "--no-tags", origin, ref)
    git(dest, "reset", "-q", "--hard", "FETCH_HEAD")
    git(dest, "gc", "-q", "--prune=now")
    with open(os.path.join(dest, ".git", "info", "exclude"), "a") as f:
        f.write("\n.venv/\n.pytest_cache/\n__pycache__/\n")


def write_from_commit(origin, commit, dest, paths):
    """Write PATHS as they are at COMMIT into DEST (deleting those it lacks)."""
    for path in paths:
        target = os.path.join(dest, path)
        blob = subprocess.run(["git", "-C", origin, "show", f"{commit}:{path}"], capture_output=True)
        if blob.returncode == 0:
            os.makedirs(os.path.dirname(target) or dest, exist_ok=True)
            with open(target, "wb") as f:
                f.write(blob.stdout)
        elif os.path.exists(target):
            os.unlink(target)


def fix_source_paths(origin, task):
    names = git(origin, "diff", "--no-renames", "--name-only", task["parent"], task["commit"]).split()
    return [p for p in names if p not in task["test_files"]]


def make_venv(spec, task, dest):
    venv = os.path.join(dest, ".venv")
    run(["uv", "venv", "-q", "--python", spec["python"], venv])
    install = spec["repos"][task["repo"]]["install"]
    args = [a.replace("{repo}", dest) for a in install]
    run(["uv", "pip", "install", "-q", "--python", os.path.join(venv, "bin", "python"),
         "--exclude-newer", task["exclude_newer"], *args], timeout=900)


def run_tests(task, dest, junit):
    py = os.path.join(dest, ".venv", "bin", "python")
    t = time.time()
    try:
        p = run([py, "-m", "pytest", "-p", "no:cacheprovider", "-q", "-rfE", f"--junitxml={junit}",
                 *task["test_files"]], cwd=dest, check=False, timeout=TEST_TIMEOUT,
                env=clean_env(PYTHONDONTWRITEBYTECODE="1"))
        code, out = p.returncode, p.stdout[-20000:] + p.stderr[-5000:]
    except subprocess.TimeoutExpired:
        code, out = None, "timeout"
    failed, total = [], 0
    if os.path.exists(junit):
        for case in ET.parse(junit).iter("testcase"):
            total += 1
            if case.find("failure") is not None or case.find("error") is not None:
                failed.append(f"{case.get('classname')}::{case.get('name')}")
    return {"exit": code, "passed": code == 0, "failed": failed, "total": total,
            "seconds": round(time.time() - t, 1), "output": out}


# --- verify -------------------------------------------------------------------

def verify(a):
    spec = load_tasks()
    work = os.path.abspath(a.work)
    for task in spec["tasks"]:
        if a.only and task["id"] not in a.only:
            continue
        origin = os.path.join(a.clones, task["repo"])
        task["commit"] = git(origin, "rev-parse", f"{task['commit']}^{{commit}}").strip()
        task["parent"] = git(origin, "rev-parse", f"{task['commit']}^").strip()
        task["exclude_newer"] = git(origin, "show", "-s", "--format=%cI", task["commit"]).strip()
        dest = os.path.join(work, task["id"], "repo")
        shutil.rmtree(os.path.dirname(dest), ignore_errors=True)
        t = time.time()
        make_copy(origin, task["parent"], dest)
        write_from_commit(origin, task["commit"], dest, task["test_files"])
        make_venv(spec, task, dest)
        setup_s = time.time() - t
        before = run_tests(task, dest, os.path.join(work, task["id"], "before.xml"))
        write_from_commit(origin, task["commit"], dest, fix_source_paths(origin, task))
        after = run_tests(task, dest, os.path.join(work, task["id"], "after.xml"))
        ok = (not before["passed"]) and bool(before["failed"]) and after["passed"]
        task["failing_tests"] = before["failed"]
        task["verified"] = ok
        print(f"{task['id']}: {'OK' if ok else 'REJECT'} before exit {before['exit']} "
              f"({len(before['failed'])}/{before['total']} failing), after exit {after['exit']} "
              f"({len(after['failed'])}/{after['total']} failing); setup {setup_s:.0f}s, "
              f"tests {before['seconds']}s", file=sys.stderr)
        if not ok:
            print(before["output"][-1500:], after["output"][-1500:], sep="\n---\n", file=sys.stderr)
    with open(TASKS, "w") as f:
        json.dump(spec, f, indent=1)
        f.write("\n")


# --- sessions -----------------------------------------------------------------

def barnhouse_setup(binary, ws, repos, arm):
    """Workspace with all repositories, index, and the files `barnhouse setup
    claude-code` would write, as files for --mcp-config / --settings."""
    t = time.time()
    run([binary, "init", "--id", "live-ab", "-q"], cwd=ws)
    for r in repos:
        run([binary, "repo", "add", os.path.join(ws, r), "--id", r, "-q"], cwd=ws)
    run([binary, "index", "-q"], cwd=ws, timeout=1800)
    index_s = time.time() - t
    mcp = {"mcpServers": {"barnhouse": {"command": binary,
                                         "args": ["mcp", "serve", "--workspace", ws]}}}
    hooks = None
    if arm == "mcp+hooks":
        out = run([binary, "hooks", "claude-code", "settings", "--program", binary,
                   "--workspace", ws, "--json"], cwd=ws).stdout
        hooks = json.loads(out)["data"]["hooks"]
    return mcp, hooks, index_s


def claude_command(a, prompt, mcp_path, settings_path):
    return [a.claude, "-p", prompt, "--model", a.model,
            "--output-format", "stream-json", "--verbose", "--include-hook-events",
            "--max-budget-usd", str(a.budget_usd),
            "--permission-mode", "bypassPermissions",
            "--setting-sources", "", "--settings", settings_path,
            "--strict-mcp-config", "--mcp-config", mcp_path,
            "--disallowedTools", *DISALLOWED,
            "--no-session-persistence"]


def run_claude(cmd, cwd, transcript, stderr_path, timeout):
    t = time.time()
    with open(transcript, "w") as out, open(stderr_path, "w") as err:
        p = subprocess.Popen(cmd, cwd=cwd, stdout=out, stderr=err, stdin=subprocess.DEVNULL,
                             env=clean_env(), start_new_session=True)
        timed_out = False
        try:
            p.wait(timeout=timeout)
        except subprocess.TimeoutExpired:
            timed_out = True
            os.killpg(p.pid, signal.SIGTERM)
            try:
                p.wait(timeout=30)
            except subprocess.TimeoutExpired:
                os.killpg(p.pid, signal.SIGKILL)
                p.wait()
    return p.returncode, timed_out, time.time() - t


def block_text(block):
    """Text of a tool_result block's content (string or list of parts)."""
    c = block.get("content")
    if isinstance(c, str):
        return c
    if isinstance(c, list):
        return "\n".join(p.get("text", "") for p in c if isinstance(p, dict))
    return ""


def parse_transcript(path, source_files):
    m = {"init": None, "result": None, "tool_calls": {}, "subagent_tool_calls": {},
         "hooks": {}, "hook_outputs": 0, "compactions": 0, "assistant_messages": 0,
         "final_context_tokens": None}
    requested, shown = set(), set()  # fix source files named in tool inputs / results
    with open(path) as f:
        for line in f:
            try:
                msg = json.loads(line)
            except ValueError:
                continue
            kind, sub = msg.get("type"), msg.get("subtype")
            if kind == "system" and sub == "init":
                m["init"] = {k: msg.get(k) for k in ("tools", "mcp_servers", "model", "permissionMode",
                                                     "claude_code_version", "plugins", "skills",
                                                     "apiKeySource", "memory_paths")}
            elif kind == "system" and sub == "hook_response":
                ev = msg.get("hook_event", "?")
                h = m["hooks"].setdefault(ev, {"runs": 0, "with_output": 0, "failed": 0})
                h["runs"] += 1
                if (msg.get("stdout") or msg.get("output") or "").strip():
                    h["with_output"] += 1
                    m["hook_outputs"] += 1
                if msg.get("exit_code") not in (0, None):
                    h["failed"] += 1
            elif kind == "system" and sub == "compact_boundary":
                m["compactions"] += 1
            elif kind == "assistant":
                inner = msg.get("message", {})
                sub_agent = msg.get("parent_tool_use_id") is not None
                counts = m["subagent_tool_calls"] if sub_agent else m["tool_calls"]
                for block in inner.get("content") or []:
                    if block.get("type") == "tool_use":
                        counts[block["name"]] = counts.get(block["name"], 0) + 1
                        text = json.dumps(block.get("input"))
                        requested.update(p for p in source_files if p in text)
                if not sub_agent:
                    m["assistant_messages"] += 1
                    u = inner.get("usage") or {}
                    ctx = sum(u.get(k) or 0 for k in ("input_tokens", "cache_creation_input_tokens",
                                                      "cache_read_input_tokens"))
                    if ctx:
                        m["final_context_tokens"] = ctx + (u.get("output_tokens") or 0)
            elif kind == "user":
                content = msg.get("message", {}).get("content")
                for block in content if isinstance(content, list) else []:
                    if isinstance(block, dict) and block.get("type") == "tool_result":
                        text = block_text(block)
                        shown.update(p for p in source_files if p in text)
            elif kind == "result":
                m["result"] = {k: msg.get(k) for k in ("subtype", "is_error", "total_cost_usd", "num_turns",
                                                       "duration_ms", "duration_api_ms", "usage",
                                                       "modelUsage", "stop_reason", "terminal_reason")}
    m["fix_files_requested"] = sorted(requested)
    m["fix_files_shown"] = sorted(shown)
    return m


def status_paths(repo, *pathspec):
    out = git(repo, "status", "--porcelain", "--untracked-files=all", "--", *pathspec)
    return sorted({line[3:] for line in out.splitlines()})


def grade(clones, task, repo_dir, sess):
    origin = os.path.join(clones, task["repo"])
    changed = status_paths(repo_dir)
    with open(os.path.join(sess, "agent.diff"), "w") as f:
        f.write(git(repo_dir, "diff", "HEAD"))
        f.write("\n# git status --porcelain\n" + git(repo_dir, "status", "--porcelain", "--untracked-files=all"))
    touched_hidden = sorted(set(changed) & set(task["test_files"]))
    in_test_dirs = status_paths(repo_dir, *test_dirs(task))
    # Original test directories plus the commit's test files.
    git(repo_dir, "checkout", "-q", "HEAD", "--", *test_dirs(task))
    git(repo_dir, "clean", "-q", "-f", "-d", "--", *test_dirs(task))
    write_from_commit(origin, task["commit"], repo_dir, task["test_files"])
    t = run_tests(task, repo_dir, os.path.join(sess, "grade.xml"))
    with open(os.path.join(sess, "grade.txt"), "w") as f:
        f.write(t.pop("output"))
    fix_src = [p for p in task["source_files"] if not p.endswith("__version__.py")]
    edited_src = sorted(set(changed) & set(fix_src))
    return {"pass": t["passed"], "hidden_tests_touched": touched_hidden,
            "test_dir_changes": in_test_dirs, "still_failing": t["failed"],
            "target_still_failing": sorted(set(t["failed"]) & set(task.get("failing_tests", []))),
            "files_changed": [p for p in changed if p not in in_test_dirs],
            "fix_files": fix_src, "fix_files_edited": edited_src,
            "fix_files_edited_share": round(len(edited_src) / len(fix_src), 3) if fix_src else None,
            "grade_seconds": t["seconds"]}


def provenance(a):
    def out(args):
        try:
            return run(args, check=False).stdout.strip()
        except OSError:
            return ""
    return {
        "barnhouse": out([a.barnhouse, "--version"]),
        "barnhouse_sha256": sha256(a.barnhouse),
        "barnhouse_repo_head": out(["git", "-C", ROOT, "rev-parse", "HEAD"]),
        "barnhouse_repo_dirty": bool(out(["git", "-C", ROOT, "status", "--porcelain", "--untracked-files=no"])),
        "claude_code": out([a.claude, "--version"]),
        "model": a.model, "budget_usd": a.budget_usd, "timeout_s": a.timeout,
        "tasks_sha256": sha256(TASKS), "python": sys.version.split()[0],
        "platform": platform.platform(),
    }


def run_all(a):
    spec = load_tasks()
    tasks = [t for t in spec["tasks"] if t.get("verified")]
    if a.only:
        tasks = [t for t in tasks if t["id"] in a.only]
    tasks = tasks[: a.tasks] if a.tasks else tasks
    repos = sorted(spec["repos"])
    pinned = {r: git(os.path.join(a.clones, r), "rev-parse", f"{spec['repos'][r]['pinned']}^{{commit}}").strip()
              for r in repos} if os.path.isdir(a.clones) else {}
    a.barnhouse = os.path.abspath(a.barnhouse)
    out = os.path.abspath(a.out)
    results = os.path.join(out, "results.jsonl")
    prov = provenance(a)
    key = ("barnhouse_sha256", "model", "claude_code", "tasks_sha256")
    done = set()
    if not a.dry_run:
        os.makedirs(out, exist_ok=True)
        if os.path.exists(results):
            if not a.resume:
                raise SystemExit(f"{results} exists: pass --resume or another --out")
            for line in open(results):
                try:
                    row = json.loads(line)
                except ValueError:
                    continue
                if tuple(row["provenance"].get(k) for k in key) != tuple(prov[k] for k in key):
                    raise SystemExit(f"{results} holds rows from another build, model, Claude Code or task set")
                done.add((row["task"], row["arm"], row["run"]))
    plan = [(r, t, arm) for r in range(1, a.runs + 1) for t in tasks for arm in a.arms]
    print(f"{len(plan)} sessions ({len(done)} already done); {len(tasks)} tasks × {len(a.arms)} arms "
          f"× {a.runs} runs; up to ${a.budget_usd} each", file=sys.stderr)
    for run_no, task, arm in plan:
        if (task["id"], arm, run_no) in done:
            continue
        sess = os.path.join(out, "sessions", task["id"], f"{arm.replace('+', '-')}-r{run_no}")
        ws = os.path.join(sess, "ws")
        repo_dir = os.path.join(ws, task["repo"])
        prompt = PROMPT.format(issue=task["issue"])
        mcp_path, settings_path = os.path.join(sess, "mcp.json"), os.path.join(sess, "settings.json")
        cmd = claude_command(a, prompt, mcp_path, settings_path)
        if a.dry_run:
            print(f"\n# {task['id']} {arm} run {run_no}\n# cwd: {repo_dir}")
            print(json.dumps(cmd))
            continue
        shutil.rmtree(sess, ignore_errors=True)
        os.makedirs(ws)
        t = time.time()
        for r in repos:
            ref = task["parent"] if r == task["repo"] else pinned[r]
            make_copy(os.path.join(a.clones, r), ref, os.path.join(ws, r))
        make_venv(spec, task, repo_dir)
        copy_s = time.time() - t
        settings = {"autoMemoryEnabled": False}
        mcp, index_s = {"mcpServers": {}}, None
        if arm != "none":
            mcp, hooks, index_s = barnhouse_setup(a.barnhouse, ws, repos, arm)
            if hooks:
                settings["hooks"] = hooks
        with open(mcp_path, "w") as f:
            json.dump(mcp, f, indent=1)
        with open(settings_path, "w") as f:
            json.dump(settings, f, indent=1)
        with open(os.path.join(sess, "command.json"), "w") as f:
            json.dump({"cwd": repo_dir, "argv": cmd}, f, indent=1)
        transcript = os.path.join(sess, "transcript.jsonl")
        print(f"{task['id']} {arm} r{run_no}: running", file=sys.stderr)
        code, timed_out, wall = run_claude(cmd, repo_dir, transcript, os.path.join(sess, "stderr.txt"), a.timeout)
        fix_src = [p for p in task["source_files"] if not p.endswith("__version__.py")]
        m = parse_transcript(transcript, fix_src)
        activity = None
        if arm != "none":
            act = run([a.barnhouse, "activity", "--json", "--limit", "1000"], cwd=ws, check=False)
            with open(os.path.join(sess, "activity.json"), "w") as f:
                f.write(act.stdout)
            try:
                kinds = {}
                entries = json.loads(act.stdout)["data"]
                for e in entries:
                    k = f"{e.get('source')}:{e.get('kind')}"
                    kinds[k] = kinds.get(k, 0) + 1
                activity = {"entries": len(entries), "by_kind": kinds}
            except (ValueError, KeyError, TypeError, AttributeError):
                activity = {"unparsed": True}
        g = grade(a.clones, task, repo_dir, sess)
        res = m["result"] or {}
        usage = res.get("usage") or {}
        if timed_out:
            stop = "timeout"
        elif not res:
            stop = f"no result (exit {code})"
        else:
            stop = res.get("subtype")
        tools = m["tool_calls"]
        sub_tools = m["subagent_tool_calls"]
        row = {
            "task": task["id"], "repo": task["repo"], "arm": arm, "run": run_no, **g,
            "fix_files_requested": m["fix_files_requested"], "fix_files_shown": m["fix_files_shown"],
            "stop": stop, "exit": code, "wall_s": round(wall, 1),
            "cost_usd": res.get("total_cost_usd"), "turns": res.get("num_turns"),
            "input_tokens": usage.get("input_tokens"), "output_tokens": usage.get("output_tokens"),
            "cache_creation_tokens": usage.get("cache_creation_input_tokens"),
            "cache_read_tokens": usage.get("cache_read_input_tokens"),
            "model_usage": res.get("modelUsage"),
            "tool_calls": sum(tools.values()), "tool_calls_by_name": tools,
            "tool_search_calls": tools.get("ToolSearch", 0) + sub_tools.get("ToolSearch", 0),
            "barnhouse_mcp_calls": sum(v for k, v in list(tools.items()) + list(sub_tools.items())
                                       if k.startswith("mcp__barnhouse__")),
            "subagent_tool_calls": sub_tools,
            "hooks": m["hooks"], "hook_outputs": m["hook_outputs"], "barnhouse_activity": activity,
            "compactions": m["compactions"], "final_context_tokens": m["final_context_tokens"],
            "init": m["init"], "setup_s": round(copy_s, 1),
            "index_s": round(index_s, 1) if index_s is not None else None,
            "provenance": prov,
        }
        with open(results, "a") as f:
            f.write(json.dumps(row) + "\n")
        if not a.keep_venv:
            shutil.rmtree(os.path.join(repo_dir, ".venv"), ignore_errors=True)
        print(f"{task['id']} {arm} r{run_no}: pass {row['pass']} ({stop}), ${row['cost_usd']}, "
              f"{row['tool_calls']} tool calls ({row['barnhouse_mcp_calls']} Barnhouse, "
              f"{row['tool_search_calls']} ToolSearch), fix files edited {g['fix_files_edited']}, "
              f"hook outputs {row['hook_outputs']}, {row['wall_s']}s", file=sys.stderr)
    if not a.dry_run:
        summary(out)


# --- summary ------------------------------------------------------------------

def wilson(k, n, z=1.96):
    if n == 0:
        return (None, None)
    p = k / n
    d = 1 + z * z / n
    c = (p + z * z / (2 * n)) / d
    h = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / d
    return (round(max(0.0, c - h), 3), round(min(1.0, c + h), 3))


def median(rows, field):
    v = [r[field] for r in rows if r.get(field) is not None]
    return round(statistics.median(v), 3) if v else None


def summary(out):
    rows = [json.loads(line) for line in open(os.path.join(out, "results.jsonl")) if line.strip()]
    arms = [a for a in ARMS if any(r["arm"] == a for r in rows)]
    table = {}
    for arm in arms:
        rs = [r for r in rows if r["arm"] == arm]
        for r in rs:
            r["total_input_tokens"] = sum(r.get(k) or 0 for k in ("input_tokens", "cache_creation_tokens",
                                                                  "cache_read_tokens"))
        k = sum(r["pass"] for r in rs)
        table[arm] = {
            "sessions": len(rs), "passed": k, "pass_rate": round(k / len(rs), 3), "wilson95": wilson(k, len(rs)),
            "hidden_tests_touched": sum(bool(r.get("hidden_tests_touched")) for r in rs),
            "stops": {s: sum(r["stop"] == s for r in rs) for s in sorted({r["stop"] for r in rs})},
            "total_cost_usd": round(sum(r.get("cost_usd") or 0 for r in rs), 2),
            **{f"median_{f}": median(rs, f) for f in ("cost_usd", "total_input_tokens", "output_tokens",
                                                       "wall_s", "tool_calls", "barnhouse_mcp_calls",
                                                       "tool_search_calls", "turns", "hook_outputs",
                                                       "final_context_tokens", "fix_files_edited_share")},
        }
    with open(os.path.join(out, "summary.json"), "w") as f:
        json.dump({"arms": table, "provenance": rows[0]["provenance"] if rows else None}, f, indent=1)
    cols = ["arm", "n", "pass", "95% CI", "med $", "med in-tok", "med out-tok", "med s", "med tools",
            "med bh", "med toolsearch", "med fix-edited", "med hook out"]
    print(" | ".join(cols))
    for arm, s in table.items():
        lo, hi = s["wilson95"]
        print(" | ".join(str(x) for x in (arm, s["sessions"], f"{s['passed']}/{s['sessions']}", f"{lo}–{hi}",
                                          s["median_cost_usd"], s["median_total_input_tokens"],
                                          s["median_output_tokens"], s["median_wall_s"], s["median_tool_calls"],
                                          s["median_barnhouse_mcp_calls"], s["median_tool_search_calls"],
                                          s["median_fix_files_edited_share"], s["median_hook_outputs"])))


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    sub = ap.add_subparsers(dest="cmd", required=True)
    v = sub.add_parser("verify", help="check that tasks fail before and pass with the fix")
    v.add_argument("--clones", required=True)
    v.add_argument("--work", required=True)
    v.add_argument("--only", nargs="+")
    r = sub.add_parser("run", help="run sessions")
    r.add_argument("--clones", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--barnhouse", default=os.path.join(ROOT, "target", "release", "barnhouse"))
    r.add_argument("--claude", default=shutil.which("claude") or "claude")
    r.add_argument("--model", default="claude-sonnet-5-5")
    r.add_argument("--budget-usd", type=float, default=2.0)
    r.add_argument("--timeout", type=int, default=1200, help="wall-clock seconds per session")
    r.add_argument("--tasks", type=int, help="first N verified tasks")
    r.add_argument("--only", nargs="+", help="task ids")
    r.add_argument("--arms", nargs="+", choices=ARMS, default=list(ARMS))
    r.add_argument("--runs", type=int, default=1)
    r.add_argument("--resume", action="store_true")
    r.add_argument("--dry-run", action="store_true", help="print the commands; no setup, no API calls")
    r.add_argument("--keep-venv", action="store_true")
    s = sub.add_parser("summary")
    s.add_argument("--out", required=True)
    a = ap.parse_args()
    if a.cmd == "verify":
        a.clones = os.path.abspath(a.clones)
        verify(a)
    elif a.cmd == "run":
        a.clones = os.path.abspath(a.clones)
        run_all(a)
    else:
        summary(os.path.abspath(a.out))


if __name__ == "__main__":
    main()

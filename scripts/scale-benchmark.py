#!/usr/bin/env python3
"""Measure how indexing, queries and hooks scale with repository size.

Usage: python3 -I scripts/scale-benchmark.py --barnhouse BINARY --out OUT_JSON
           [--sizes 10000,50000,100000,200000] [--repo PATH] [--work DIR]
           [--samples 30] [--profile] [--edit-ext .py] [--activity-rows N]
           [--gitattributes-filter]

For each size (a number of files) a deterministic TypeScript tree with imports
between files is generated, committed and indexed in a fresh workspace. --repo
adds a real repository, measured on a local clone of its committed HEAD (the
original is only read); pass --sizes "" to measure only that.

  index    Cold index (one run), no-op index (median of 3), database and WAL
           size afterwards.
  queries  `search` and `context compile` p50/p95, on a clean tree and on a
           dirty one (some files modified, one changed again before each
           sample, so there is always something not yet indexed).
  hooks    PreToolUse and PostToolUse (after-edit) hook process p50/p95. The
           file really changes between the two. New session per sample. Also
           the first after-edit hook (after an index, nothing warm) and an
           async-style PostToolUse `Read` hook (recorded only: start-up plus
           one small write; `hooks.read`).
  commit   After a real commit: the first `search` and the second, p50 of 5
           rounds (`after_commit`).
  rss      Peak resident set size of one run of each command, from
           `/usr/bin/time -l` (macOS and BSD; `rss` is omitted elsewhere).
  ext      --edit-ext EXT (e.g. `.py`, `.go`): the files that queries and hooks
           sample, and that the after-edit hook edits, are only those ending in
           EXT (default: every source file). Needed for real Python/Go
           repositories, whose hook cost is the per-language import resolution
           (`edit_extension`, `edit_candidates` in the result).
  activity --activity-rows N (default 0): after the index and before any hook,
           insert N rows into the `activity` table in the shape the hooks write
           (recent timestamps, so only the per-workspace cap prunes them;
           `activity_rows_seeded`, `activity_seed_s`, `activity_rows_after`).
           Barnhouse's default cap is 50,000 rows, so N = 50000 means every
           hook that records activity also prunes the excess.
  attributes  --gitattributes-filter (default off): the synthetic trees also
           get a committed `.gitattributes` with `*.dat filter=lfs diff=lfs
           merge=lfs -text` and size/100 tracked `.dat` files, as in a Git LFS
           repository. Before ADR 0066 every file of such a tree was
           compared with the working tree on each query and hook
           (`gitattributes_filter`, `dat_files` in the result).
  profile  With --profile and a binary built with the Phase 39a profiling
           patch (`BH_PROF=1` prints `PROF` lines on stderr), the per-step
           time of each hook: p50 over the samples of the summed time per
           label, and the mean number of calls (`hooks.*_profile`; `COUNT` lines: mean per label in `hooks.*_profile_counts`).

Pinned real repositories for the Phase 40h baseline (make a full local clone,
with no `--filter`, and check out the commit; `--repo` then clones that
directory again with `git clone --no-hardlinks`, which carries over the full
history and objects). `--git-state refreshed` (default) runs `git status
--porcelain` once after that clone to refresh the stale index stat data and
records its wall time as `repository.git_refresh_ms`; `fresh` skips it.
The results JSON records `binary_path`, `binary_sha256` and `git_state`.
Pinned commits:
  Python  django/django        56b3b1bf02099ec86c6a4ef7ed17dd674689cedd (2,943 .py)
  Go      hashicorp/terraform  ff79b3b490ca06ec4acc0003212f46a0e89c9008 (2,095 .go)

Times are whole-process wall clock, including start-up. Each size gets its own
directory under --work (default: the system temp directory), removed
afterwards. OUT_JSON is rewritten after every size.
"""

import atexit
import argparse
import hashlib
import json
import math
import os
import platform
import random
import shutil
import sqlite3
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

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
VERBS = ["load", "save", "parse", "render", "validate", "merge", "resolve", "format"]
NOUNS = ["User", "Session", "Order", "Invoice", "Route", "Config", "Token", "Report", "Cache", "Queue"]
SOURCE_EXTENSIONS = (".ts", ".tsx", ".js", ".jsx", ".py", ".go", ".rs", ".java")
DIRTY_FILES = 10
REPO_ID = "app"


def environment():
    """No user or system Git config, and no inherited redirections."""
    env = {k: v for k, v in os.environ.items()
           if not k.startswith("GIT_") and k not in ("BARNHOUSE_WORKSPACE", "BARNHOUSE_LOG")}
    env.update(GIT_CONFIG_GLOBAL=os.devnull, GIT_CONFIG_NOSYSTEM="1",
               GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z",
               BARNHOUSE_CONFIG_DIR=CONFIG_DIR)
    return env


ENV = environment()
QUERY_WARMUP = 5  # untimed calls of each query command before sampling (42P7)
PROFILE = False
GIT_STATE = "refreshed"
GIT_REFRESH_MS = None
EDIT_EXT = None
ACTIVITY_ROWS = 0
GITATTRIBUTES_FILTER = False
DAT_FILES = {}
TIME = "/usr/bin/time" if platform.system() in ("Darwin", "FreeBSD") and os.path.exists("/usr/bin/time") else None


def git(cwd, *args):
    p = subprocess.run(["git", "-c", "user.name=T", "-c", "user.email=t@example.invalid",
                        "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false",
                        "-c", "gc.auto=0", "-c", "maintenance.auto=false", *args],
                       cwd=cwd, env=ENV, capture_output=True, text=True)
    if p.returncode != 0:
        raise SystemExit(f"git {' '.join(args)} failed: {p.stderr}")
    return p.stdout


def run(binary, cwd, *args, stdin=None):
    """Run barnhouse; returns (seconds, stdout, stderr)."""
    env = dict(ENV, BH_PROF="1") if PROFILE else ENV
    t = time.perf_counter()
    p = subprocess.run([binary, *args], cwd=cwd, env=env, input=stdin, capture_output=True, text=True)
    elapsed = time.perf_counter() - t
    if p.returncode != 0:
        raise SystemExit(f"barnhouse {' '.join(args)} failed: {p.stderr or p.stdout}")
    return elapsed, p.stdout, p.stderr


def run_rss(binary, cwd, *args, stdin=None):
    """Run under `time -l`: (seconds, peak resident set size in bytes or None)."""
    if not TIME:
        return run(binary, cwd, *args, stdin=stdin)[0], None
    t = time.perf_counter()
    p = subprocess.run([TIME, "-l", binary, *args], cwd=cwd, env=ENV, input=stdin, capture_output=True, text=True)
    elapsed = time.perf_counter() - t
    if p.returncode != 0:
        raise SystemExit(f"barnhouse {' '.join(args)} failed: {p.stderr or p.stdout}")
    for line in p.stderr.splitlines():
        parts = line.split()
        if line.rstrip().endswith("maximum resident set size") and parts and parts[0].isdigit():
            return elapsed, int(parts[0])
    return elapsed, None


def peak_rss(binary, cwd, *args, stdin=None):
    return run_rss(binary, cwd, *args, stdin=stdin)[1]


def profile_lines(err):
    """Split barnhouse's stderr into (profile records, everything else, counts).

    `COUNT<TAB>label<TAB>n` lines are counts, not times: they go into the
    third element (a list of (label, n)) and never into the ms records or the
    rest (so not into `stderr_count`)."""
    records, rest, counts = [], [], []
    for line in err.splitlines():
        if line.startswith("COUNT\t"):
            _, label, n = line.split("\t")
            counts.append((label, float(n)))
        elif line.startswith("PROF\t"):
            _, depth, label, ms = line.split("\t")
            records.append((int(depth), label, float(ms)))
        elif line.strip():
            rest.append(line)
    return records, "\n".join(rest), counts


def nearest_rank(xs, q):
    xs = sorted(xs)
    return xs[math.ceil(q * len(xs)) - 1]


class Counts:
    """Mean per label of `COUNT` lines, over the runs that printed one."""

    def __init__(self):
        self.values = {}

    def add(self, counts):
        for label, n in counts:
            self.values.setdefault(label, []).append(n)

    def report(self):
        return {label: round(statistics.mean(v), 2) for label, v in self.values.items()}


class Profile:
    """Per-label time over many runs: p50 of the per-run sum, mean calls."""

    def __init__(self):
        self.runs, self.order, self.depth = [], [], {}

    def add(self, records):
        run = {}
        for depth, label, ms in records:
            if label not in self.depth:
                self.depth[label] = depth
            total, calls = run.get(label, (0.0, 0))
            run[label] = (total + ms, calls + 1)
        self.runs.append(run)

    def report(self):
        labels = {}
        for run in self.runs:
            for label in run:
                labels.setdefault(label, None)
        rows = []
        for label in labels:
            sums = [run.get(label, (0.0, 0))[0] for run in self.runs]
            calls = [run.get(label, (0.0, 0))[1] for run in self.runs]
            rows.append({"label": label, "depth": self.depth[label],
                         "p50_ms": round(statistics.median(sums), 2),
                         "p95_ms": round(nearest_rank(sums, 0.95), 2),
                         "mean_calls": round(statistics.mean(calls), 2),
                         "runs_with": sum(1 for c in calls if c)})
        return rows


def symbol(i):
    return f"{VERBS[i % len(VERBS)]}{NOUNS[i // len(VERBS) % len(NOUNS)]}{i}"


def module(i):
    return f"src/d{i // 100:04d}/m{i:06d}.ts"


def generate(repo, size):
    """Write `size` modules, each importing up to three earlier ones."""
    rng = random.Random(size)
    for i in range(size):
        if i % 100 == 0:
            os.makedirs(os.path.join(repo, os.path.dirname(module(i))), exist_ok=True)
        # One import from nearby, up to two from anywhere before.
        deps = set()
        if i:
            deps.add(rng.randrange(max(0, i - 50), i))
            deps.update(rng.randrange(i) for _ in range(rng.randrange(3)))
        deps = sorted(deps)
        lines = [f'import {{ {symbol(d)} }} from "../d{d // 100:04d}/m{d:06d}";' for d in deps]
        calls = " + ".join(["input"] + [f"{symbol(d)}(input)" for d in deps])
        name = symbol(i)
        title = name[0].upper() + name[1:]
        lines += [
            "",
            f"export interface {title}Options {{ limit: number; label: string }}",
            "",
            f"/** {VERBS[i % len(VERBS)].title()}s the {NOUNS[i // len(VERBS) % len(NOUNS)].lower()} record. */",
            f"export function {name}(input: number): number {{",
            f"  return {calls};",
            "}",
            "",
            f"export class {title}Service {{",
            f"  run(options: {title}Options): number {{",
            f"    return {name}(options.limit);",
            "  }",
            "}",
        ]
        with open(os.path.join(repo, module(i)), "w", newline="\n") as f:
            f.write("\n".join(lines) + "\n")


def spread(items, n):
    """`n` items evenly spread over `items`, repeating if there are fewer."""
    return [items[k * len(items) // n % len(items)] if len(items) >= n else items[k % len(items)]
            for k in range(n)]


class Editor:
    """Appends a line no earlier edit wrote, so every edit changes the file."""

    def __init__(self, repo):
        self.repo, self.count, self.edited = repo, 0, set()

    def edit(self, rel):
        self.count += 1
        n = self.count
        if rel.endswith((".ts", ".tsx", ".js", ".jsx")):
            line = f"export const bhScale{n} = {n};"
        elif rel.endswith(".py"):
            line = f"bh_scale_{n} = {n}"
        else:
            line = f"// bh scale {n}"
        with open(os.path.join(self.repo, rel), "a", newline="\n") as f:
            f.write(f"\n{line}\n")
        self.edited.add(rel)

    def restore(self):
        edited = sorted(self.edited)
        for start in range(0, len(edited), 100):
            git(self.repo, "checkout", "-q", "--", *edited[start:start + 100])
        self.edited.clear()


def summary(xs):
    xs = sorted(xs)
    return {"runs": len(xs), "p50_ms": round(statistics.median(xs) * 1000, 1),
            "p95_ms": round(xs[math.ceil(0.95 * len(xs)) - 1] * 1000, 1),
            "max_ms": round(xs[-1] * 1000, 1)}


def queries(binary, ws, words, editor=None, dirty=()):
    """Search and compile latency; with `editor`, change a file before each sample."""
    result = {}
    commands = {"search": lambda w: ("search", w, "--json"),
                "context_compile": lambda w: ("context", "compile", f"change how {w} works", "--json")}
    for name, command in commands.items():
        for k in range(QUERY_WARMUP):  # untimed; no edits, so the dirty case starts from the same state
            run(binary, ws, *command(words[k % len(words)]))
        times = []
        for k, word in enumerate(words):
            if editor:
                editor.edit(dirty[k % len(dirty)])
            times.append(run(binary, ws, *command(word))[0])
        result[name] = dict(summary(times), warmup=QUERY_WARMUP)
    return result


def hook_command(binary, ws):
    return ("hooks", "claude-code", "run", "--workspace", ws)


def hooks(binary, ws, repo, files, editor):
    pre_times, post_times, read_times, warnings = [], [], [], []
    pre_outputs = post_outputs = 0
    profiles = {"pre_edit": Profile(), "after_edit": Profile(), "read": Profile()}
    counts = {"pre_edit": Counts(), "after_edit": Counts(), "read": Counts()}

    def hook(event, kind):
        elapsed, out, err = run(binary, repo, *hook_command(binary, ws), stdin=json.dumps(event))
        records, err, count_lines = profile_lines(err)
        if records:
            profiles[kind].add(records)
        counts[kind].add(count_lines)
        # Hooks always exit 0; problems show only on stderr.
        if err.strip():
            warnings.append(err.strip()[:300])
        return elapsed, bool(out.strip())

    def event(k, rel, name, tool="Edit"):
        return {"session_id": f"scale-{k}", "cwd": repo, "hook_event_name": name,
                "tool_name": tool, "tool_input": {"file_path": os.path.join(repo, rel)}}

    for k, rel in enumerate(files):
        t, out = hook(event(k, rel, "PreToolUse"), "pre_edit")
        pre_times.append(t)
        pre_outputs += out
        editor.edit(rel)
        t, out = hook(event(k, rel, "PostToolUse"), "after_edit")
        post_times.append(t)
        post_outputs += out
    # Recorded-only hook: start-up, workspace lookup and one small write.
    for k, rel in enumerate(files):
        t, _ = hook(event(f"read-{k}", rel, "PostToolUse", "Read"), "read")
        read_times.append(t)
    result = {"pre_edit": dict(summary(pre_times), with_output=pre_outputs),
              "after_edit": dict(summary(post_times), with_output=post_outputs),
              "first_after_edit_ms": round(post_times[0] * 1000, 1),
              "read": summary(read_times),
              "stderr_count": len(warnings), "stderr_examples": warnings[:3]}
    if PROFILE:
        for kind, profile in profiles.items():
            result[f"{kind}_profile"] = profile.report()
            if counts[kind].values:
                result[f"{kind}_profile_counts"] = counts[kind].report()
    return result


def after_commit(binary, ws, repo, sources, editor, rounds=5):
    """First and second `search` after a commit that changed one file."""
    first, second = [], []
    for k, rel in enumerate(spread(sources, rounds)):
        editor.edit(rel)
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", f"Change {k}")
        editor.edited.clear()
        word = os.path.basename(rel).split(".")[0] or "main"
        first.append(run(binary, ws, "search", word, "--json")[0])
        second.append(run(binary, ws, "search", word, "--json")[0])
    return {"first_search": summary(first), "second_search": summary(second)}


def rss(binary, ws, repo, rel, noop_word):
    """Peak resident set size, one run per command (bytes)."""
    if not TIME:
        return None
    event = {"session_id": "rss", "cwd": repo, "hook_event_name": "PreToolUse",
             "tool_name": "Edit", "tool_input": {"file_path": os.path.join(repo, rel)}}
    hook = hook_command(binary, ws)
    return {
        "noop_index": peak_rss(binary, ws, "index", "-q"),
        "search": peak_rss(binary, ws, "search", noop_word, "--json"),
        "context_compile": peak_rss(binary, ws, "context", "compile", f"change how {noop_word} works", "--json"),
        "pre_edit_hook": peak_rss(binary, repo, *hook, stdin=json.dumps(event)),
        "read_hook": peak_rss(binary, repo, *hook,
                              stdin=json.dumps(dict(event, hook_event_name="PostToolUse", tool_name="Read"))),
        "version": peak_rss(binary, ws, "--version"),
    }


def size_of(path):
    return os.path.getsize(path) if os.path.exists(path) else 0


def measure(binary, ws, repo):
    """Index and measure the committed repository at `repo`, inside `ws`."""
    tracked = git(repo, "ls-files", "-z").split("\0")
    sources = sorted(p for p in tracked if p.endswith(SOURCE_EXTENSIONS)
                     and os.path.isfile(os.path.join(repo, p)) and not os.path.islink(os.path.join(repo, p)))
    if not sources:
        raise SystemExit("no source files to edit")
    candidates = [p for p in sources if p.endswith(EDIT_EXT)] if EDIT_EXT else sources
    if not candidates:
        raise SystemExit(f"no tracked {EDIT_EXT} files to edit")

    run(binary, ws, "init", "--id", "scale", "-q")
    run(binary, ws, "repo", "add", REPO_ID, "--id", REPO_ID, "-q")
    # The cold index runs under `time -l` (a few milliseconds of overhead on a
    # run of seconds) so its peak memory is measured without a second index.
    cold, cold_rss = run_rss(binary, ws, "index", "-q")
    noop = [run(binary, ws, "index", "-q")[0] for _ in range(3)]
    db = os.path.join(ws, ".barnhouse", "state", "barnhouse.db")
    result = {"tracked_files": len([p for p in tracked if p]), "source_files": len(sources),
              "cold_index_s": round(cold, 2), "cold_index_rss_bytes": cold_rss, "noop_index_s": round(statistics.median(noop), 3),
              "noop_index_p95_s": round(nearest_rank(noop, 0.95), 3),
              "database_bytes": size_of(db), "wal_bytes": size_of(db + "-wal")}
    if EDIT_EXT:
        result["edit_extension"] = EDIT_EXT
        result["edit_candidates"] = len(candidates)

    return result, sources, candidates


def database(ws):
    return os.path.join(ws, ".barnhouse", "state", "barnhouse.db")


def activity_count(ws):
    conn = sqlite3.connect(database(ws))
    try:
        return conn.execute("SELECT COUNT(*) FROM activity").fetchone()[0]
    finally:
        conn.close()


def seed_activity(ws, n):
    """Insert `n` activity rows shaped like the hooks' (migration 0008).

    Timestamps are the last `n` seconds, so retention (14 days) prunes nothing
    and only the entry cap does. No session or task: both are optional.
    """
    t = time.perf_counter()
    conn = sqlite3.connect(database(ws))
    try:
        rows = conn.execute("SELECT id FROM workspaces").fetchall()
        if len(rows) != 1:
            raise SystemExit(f"expected one workspace row, found {len(rows)}")
        workspace = rows[0][0]
        now = time.time()
        kinds = [("hook", "file_read", "claude-code", "Read"), ("hook", "file_edit", "claude-code", "Edit"),
                 ("mcp", "tool_call", "mcp", "search"), ("hook", "context_injected", "claude-code", None)]
        batch = []
        for i in range(n):
            source, kind, actor, tool = kinds[i % len(kinds)]
            when = time.strftime("%Y-%m-%dT%H:%M:%S+00:00", time.gmtime(now - (n - i)))
            batch.append((workspace, when, source, kind, actor, tool, f"src/seed/file{i % 997}.ts",
                          None, 1 if kind == "tool_call" else None, 5 if kind == "tool_call" else None))
        with conn:
            conn.executemany(
                "INSERT INTO activity (workspace_id, occurred_at, source, kind, actor, tool, target,"
                " summary, result_count, duration_ms) VALUES (?,?,?,?,?,?,?,?,?,?)", batch)
        count = conn.execute("SELECT COUNT(*) FROM activity").fetchone()[0]
    finally:
        conn.close()
    return {"activity_rows_seeded": n, "activity_seed_s": round(time.perf_counter() - t, 2),
            "activity_rows_before": count}


def scenario(binary, work, label, samples, populate, synthetic):
    ws = os.path.realpath(tempfile.mkdtemp(prefix=f"barnhouse-scale-{label}-", dir=work))
    try:
        repo = os.path.join(ws, REPO_ID)
        populate(repo)
        result, sources, candidates = measure(binary, ws, repo)
        picked = spread(candidates, samples)
        # Synthetic modules define a known symbol; otherwise query by file stem.
        words = [symbol(int(os.path.basename(p)[1:7])) if synthetic else
                 os.path.basename(p).split(".")[0] or "main" for p in picked]
        editor = Editor(repo)

        result["clean"] = queries(binary, ws, words)
        dirty = spread(candidates, min(DIRTY_FILES, len(candidates)))
        for rel in dirty:
            editor.edit(rel)
        result["dirty"] = dict(queries(binary, ws, words, editor, dirty), dirty_files=len(dirty))

        editor.restore()
        run(binary, ws, "index", "-q")
        if ACTIVITY_ROWS:
            result.update(seed_activity(ws, ACTIVITY_ROWS))
        result["hooks"] = hooks(binary, ws, repo, picked, editor)
        result["rss_bytes"] = rss(binary, ws, repo, picked[0], words[0])
        # Commit the hook edits so the index is behind a real commit.
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", "Hook edits")
        editor.edited.clear()
        result["after_commit"] = after_commit(binary, ws, repo, candidates, editor)
        if ACTIVITY_ROWS:
            result["activity_rows_after"] = activity_count(ws)
        return result
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def generate_lfs_like(repo, size):
    """`.gitattributes` with an LFS filter line and size/100 `.dat` files."""
    with open(os.path.join(repo, ".gitattributes"), "w", newline="\n") as f:
        f.write("*.dat filter=lfs diff=lfs merge=lfs -text\n")
    count = max(1, size // 100)
    os.makedirs(os.path.join(repo, "data"), exist_ok=True)
    for i in range(count):
        with open(os.path.join(repo, "data", f"blob{i:06d}.dat"), "w", newline="\n") as f:
            f.write(f"data {i}\n")
    return count


def synthetic_repo(size):
    def populate(repo):
        os.makedirs(repo)
        generate(repo, size)
        if GITATTRIBUTES_FILTER:
            DAT_FILES[size] = generate_lfs_like(repo, size)
        git(repo, "init", "-q")
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", "Generate modules")
    return populate


def cloned_repo(source):
    def populate(repo):
        global GIT_REFRESH_MS
        git(None, "clone", "-q", "--no-hardlinks", "--", source, repo)
        if GIT_STATE == "refreshed":
            start = time.perf_counter()
            git(repo, "status", "--porcelain")
            GIT_REFRESH_MS = round((time.perf_counter() - start) * 1000, 1)
    return populate


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--barnhouse", required=True, metavar="BINARY")
    parser.add_argument("--out", required=True, metavar="FILE")
    parser.add_argument("--sizes", default="10000,50000,100000,200000", help="files per synthetic tree")
    parser.add_argument("--repo", metavar="PATH", help="also measure a local clone of this repository")
    parser.add_argument("--work", metavar="DIR", help="where to create the temporary workspaces")
    parser.add_argument("--samples", type=int, default=30)
    parser.add_argument("--profile", action="store_true",
                        help="binary has the 39a profiling patch: record per-step hook times")
    parser.add_argument("--edit-ext", metavar="EXT",
                        help="sample and edit only source files ending in EXT (e.g. .py, .go)")
    parser.add_argument("--gitattributes-filter", action="store_true",
                        help="add `*.dat filter=lfs` and tracked .dat files to the synthetic trees")
    parser.add_argument("--activity-rows", type=int, default=0, metavar="N",
                        help="seed N rows into the activity table before the hooks run")
    parser.add_argument("--git-state", choices=("fresh", "refreshed"), default="refreshed",
                        help="refreshed (default): run `git status --porcelain` once after cloning --repo "
                             "to refresh stale index stat data; fresh: leave the clone as cloned")
    args = parser.parse_args()
    global GIT_STATE, PROFILE, EDIT_EXT, ACTIVITY_ROWS, GITATTRIBUTES_FILTER
    GITATTRIBUTES_FILTER = args.gitattributes_filter
    GIT_STATE = args.git_state
    PROFILE = args.profile
    EDIT_EXT = args.edit_ext
    ACTIVITY_ROWS = args.activity_rows
    if ACTIVITY_ROWS < 0:
        parser.error("--activity-rows must not be negative")
    if EDIT_EXT and EDIT_EXT not in SOURCE_EXTENSIONS:
        parser.error(f"--edit-ext must be one of {', '.join(SOURCE_EXTENSIONS)}")
    sizes = [int(s) for s in args.sizes.split(",") if s.strip()]
    if args.samples < 1 or any(s < 1 for s in sizes):
        parser.error("--samples and --sizes must be positive")
    if not sizes and not args.repo:
        parser.error("nothing to measure")
    binary = os.path.abspath(args.barnhouse)
    work = os.path.abspath(args.work) if args.work else None
    if work:
        os.makedirs(work, exist_ok=True)

    with open(binary, "rb") as f:
        binary_sha256 = hashlib.sha256(f.read()).hexdigest()
    result = {"barnhouse": run(binary, ROOT, "--version")[1].strip(),
              "head": git(ROOT, "rev-parse", "HEAD").strip(),
              "binary_path": binary, "binary_sha256": binary_sha256, "git_state": args.git_state,
              "platform": platform.platform(), "machine": platform.machine(),
              "cpus": os.cpu_count(), "samples": args.samples, "sizes": {}}
    if EDIT_EXT:
        result["edit_ext"] = EDIT_EXT
    if ACTIVITY_ROWS:
        result["activity_rows"] = ACTIVITY_ROWS
    if GITATTRIBUTES_FILTER:
        result["gitattributes_filter"] = True

    def save():
        with open(args.out, "w") as f:
            json.dump(result, f, indent=2)
            f.write("\n")

    for size in sizes:
        print(f"== {size} files", file=sys.stderr, flush=True)
        result["sizes"][str(size)] = scenario(binary, work, str(size), args.samples,
                                              synthetic_repo(size), synthetic=True)
        if GITATTRIBUTES_FILTER:
            result["sizes"][str(size)]["dat_files"] = DAT_FILES[size]
        save()
    if args.repo:
        source = os.path.abspath(args.repo)
        print("== repository", file=sys.stderr, flush=True)
        measured = scenario(binary, work, "repo", args.samples, cloned_repo(source), synthetic=False)
        result["repository"] = dict(name=os.path.basename(source),
                                    head=git(source, "rev-parse", "HEAD").strip(), **measured)
        if GIT_REFRESH_MS is not None:
            result["repository"]["git_refresh_ms"] = GIT_REFRESH_MS
        save()
    print(json.dumps(result, indent=2))


main()

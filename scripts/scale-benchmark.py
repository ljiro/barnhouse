#!/usr/bin/env python3
"""Measure how indexing, queries and hooks scale with repository size.

Usage: python3 -I scripts/scale-benchmark.py --barnhouse BINARY --out OUT_JSON
           [--sizes 10000,50000,100000,200000] [--repo PATH] [--work DIR]
           [--samples 30]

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
           file really changes between the two. New session per sample.

Times are whole-process wall clock, including start-up. Each size gets its own
directory under --work (default: the system temp directory), removed
afterwards. OUT_JSON is rewritten after every size.
"""

import argparse
import json
import math
import os
import platform
import random
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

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
               GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z")
    return env


ENV = environment()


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
    t = time.perf_counter()
    p = subprocess.run([binary, *args], cwd=cwd, env=ENV, input=stdin, capture_output=True, text=True)
    elapsed = time.perf_counter() - t
    if p.returncode != 0:
        raise SystemExit(f"barnhouse {' '.join(args)} failed: {p.stderr or p.stdout}")
    return elapsed, p.stdout, p.stderr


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
        times = []
        for k, word in enumerate(words):
            if editor:
                editor.edit(dirty[k % len(dirty)])
            times.append(run(binary, ws, *command(word))[0])
        result[name] = summary(times)
    return result


def hooks(binary, ws, repo, files, editor):
    pre_times, post_times, warnings = [], [], []
    pre_outputs = post_outputs = 0

    def hook(event):
        elapsed, out, err = run(binary, repo, "hooks", "claude-code", "run", "--workspace", ws,
                                stdin=json.dumps(event))
        # Hooks always exit 0; problems show only on stderr.
        if err.strip():
            warnings.append(err.strip()[:300])
        return elapsed, bool(out.strip())

    for k, rel in enumerate(files):
        pre = {"session_id": f"scale-{k}", "cwd": repo, "hook_event_name": "PreToolUse",
               "tool_name": "Edit", "tool_input": {"file_path": os.path.join(repo, rel)}}
        t, out = hook(pre)
        pre_times.append(t)
        pre_outputs += out
        editor.edit(rel)
        t, out = hook(dict(pre, hook_event_name="PostToolUse"))
        post_times.append(t)
        post_outputs += out
    return {"pre_edit": dict(summary(pre_times), with_output=pre_outputs),
            "after_edit": dict(summary(post_times), with_output=post_outputs),
            "stderr_count": len(warnings), "stderr_examples": warnings[:3]}


def size_of(path):
    return os.path.getsize(path) if os.path.exists(path) else 0


def measure(binary, ws, repo):
    """Index and measure the committed repository at `repo`, inside `ws`."""
    tracked = git(repo, "ls-files", "-z").split("\0")
    sources = sorted(p for p in tracked if p.endswith(SOURCE_EXTENSIONS)
                     and os.path.isfile(os.path.join(repo, p)) and not os.path.islink(os.path.join(repo, p)))
    if not sources:
        raise SystemExit("no source files to edit")

    run(binary, ws, "init", "--id", "scale", "-q")
    run(binary, ws, "repo", "add", REPO_ID, "--id", REPO_ID, "-q")
    cold = run(binary, ws, "index", "-q")[0]
    noop = [run(binary, ws, "index", "-q")[0] for _ in range(3)]
    db = os.path.join(ws, ".barnhouse", "state", "barnhouse.db")
    result = {"tracked_files": len([p for p in tracked if p]), "source_files": len(sources),
              "cold_index_s": round(cold, 2), "noop_index_s": round(statistics.median(noop), 3),
              "database_bytes": size_of(db), "wal_bytes": size_of(db + "-wal")}

    return result, sources


def scenario(binary, work, label, samples, populate, synthetic):
    ws = os.path.realpath(tempfile.mkdtemp(prefix=f"barnhouse-scale-{label}-", dir=work))
    try:
        repo = os.path.join(ws, REPO_ID)
        populate(repo)
        result, sources = measure(binary, ws, repo)
        picked = spread(sources, samples)
        # Synthetic modules define a known symbol; otherwise query by file stem.
        words = [symbol(int(os.path.basename(p)[1:7])) if synthetic else
                 os.path.basename(p).split(".")[0] or "main" for p in picked]
        editor = Editor(repo)

        result["clean"] = queries(binary, ws, words)
        dirty = spread(sources, min(DIRTY_FILES, len(sources)))
        for rel in dirty:
            editor.edit(rel)
        result["dirty"] = dict(queries(binary, ws, words, editor, dirty), dirty_files=len(dirty))

        editor.restore()
        run(binary, ws, "index", "-q")
        result["hooks"] = hooks(binary, ws, repo, picked, editor)
        return result
    finally:
        shutil.rmtree(ws, ignore_errors=True)


def synthetic_repo(size):
    def populate(repo):
        os.makedirs(repo)
        generate(repo, size)
        git(repo, "init", "-q")
        git(repo, "add", "-A")
        git(repo, "commit", "-q", "-m", "Generate modules")
    return populate


def cloned_repo(source):
    def populate(repo):
        git(None, "clone", "-q", "--no-hardlinks", "--", source, repo)
    return populate


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--barnhouse", required=True, metavar="BINARY")
    parser.add_argument("--out", required=True, metavar="FILE")
    parser.add_argument("--sizes", default="10000,50000,100000,200000", help="files per synthetic tree")
    parser.add_argument("--repo", metavar="PATH", help="also measure a local clone of this repository")
    parser.add_argument("--work", metavar="DIR", help="where to create the temporary workspaces")
    parser.add_argument("--samples", type=int, default=30)
    args = parser.parse_args()
    sizes = [int(s) for s in args.sizes.split(",") if s.strip()]
    if args.samples < 1 or any(s < 1 for s in sizes):
        parser.error("--samples and --sizes must be positive")
    if not sizes and not args.repo:
        parser.error("nothing to measure")
    binary = os.path.abspath(args.barnhouse)
    work = os.path.abspath(args.work) if args.work else None
    if work:
        os.makedirs(work, exist_ok=True)

    result = {"barnhouse": run(binary, ROOT, "--version")[1].strip(),
              "head": git(ROOT, "rev-parse", "HEAD").strip(),
              "platform": platform.platform(), "machine": platform.machine(),
              "cpus": os.cpu_count(), "samples": args.samples, "sizes": {}}

    def save():
        with open(args.out, "w") as f:
            json.dump(result, f, indent=2)
            f.write("\n")

    for size in sizes:
        print(f"== {size} files", file=sys.stderr, flush=True)
        result["sizes"][str(size)] = scenario(binary, work, str(size), args.samples,
                                              synthetic_repo(size), synthetic=True)
        save()
    if args.repo:
        source = os.path.abspath(args.repo)
        print("== repository", file=sys.stderr, flush=True)
        measured = scenario(binary, work, "repo", args.samples, cloned_repo(source), synthetic=False)
        result["repository"] = dict(name=os.path.basename(source),
                                    head=git(source, "rev-parse", "HEAD").strip(), **measured)
        save()
    print(json.dumps(result, indent=2))


main()

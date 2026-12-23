#!/usr/bin/env python3
"""Evaluate retrieval with each task at its parent commit (Phase 26).

`barnhouse eval` scores every task against one pinned index, which already
contains each task's change, so the change's own new names can match the
task. Here each task is scored with its repository checked out at the
task commit's parent and re-indexed (incrementally), so neither Barnhouse
nor the grep baseline can see the change.

Per task and binary it records, for Barnhouse and the baseline, recall@10,
reciprocal rank, precision@5 and estimated tokens (from `barnhouse eval` on
that one task), and for Barnhouse `snippet_hit`: whether the packet shows
(in a snippet, not a signature-only line) a line the commit changed in a
relevant file, and `shown_coverage`: the share of those changed lines it
shows. A relevant file the commit deleted or renamed counts as changed
throughout for the hit and is left out of the share (a task with only
such files has share 0 in every run). Before ADR 0043,
`snippet_hit` used the symbol's whole line range, shown or not, so older
results are higher and not comparable.

Relevant files the commit added do not exist at the parent and cannot be
found by any system: they are dropped (so recall here is not comparable
with `barnhouse eval` at the pinned commit), and a task left with none is
skipped. Both are counted.

Each task is indexed from scratch by default, so a task's numbers do not
depend on the tasks before it. Builds before ADR 0034 rank differently in
an incrementally updated index (full-text statistics counted the previous
snapshot's file versions); from ADR 0034 on, `--incremental` (one index per
binary, faster) should score identically, which `--verify-fresh K` checks
on K tasks.

`--seed-memories K` stores K approved memories before scoring each task:
non-binding implementation learnings (never mandatory) made of the task's
own words, so they compete with code for the packet. Nothing of the
commit's change is used. Rows then also record `memory_items`, `code_items`
and `memories_in_top10` (by packet rank), the memory-versus-code shift.

Several binaries can be compared on the same checkouts in one pass, and
several budgets scored from one index. Results depend on which repositories
the workspace holds (all repositories of the dataset; recorded as
`workspace_repos`): runs on a subset of a dataset are not comparable with
full runs. Other repositories stay at their pinned (later) commit; they
only add distractors, the same for every system.

Usage:
  eval-at-parent.py --barnhouse BIN [BIN ...] --clones DIR --dataset FILE --budget N [N ...]
                    --out PREFIX [--work DIR] [--resume] [--incremental [--verify-fresh K]]
                    [--config-append FILE] [--seed-memories K]

`--config-append FILE` appends FILE's text to every new workspace's
config.toml (e.g. `[context]` with a setting to compare); run once with and
once without, under different --out prefixes.

Writes PREFIX.<label>.<budget>.json per binary and budget (label: the
binary's file name), and PREFIX.<label>.<budget>.partial.jsonl while
running; `--resume` skips tasks already there (rows from another build of
the same name are refused).

CLONES holds one clone per repository (`<clones>/<repo-id>`), checked out at
the pinned commit (as made by `scripts/benchmark.sh`); it is never
modified: each repository is cloned again into WORK (default: a temporary
directory, removed afterwards), from the same public URL with CLONES'
objects copied in. Blobs missing from a blobless clone are fetched from the
public repository while running.
"""

import atexit
import argparse
import hashlib
import json
import os
import platform
import re
import shutil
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

HUNK = re.compile(r"^@@ -(\d+)(?:,(\d+))? \+\d+(?:,\d+)? @@", re.M)
WHOLE_FILE = [(1, 10**9)]
GAP = re.compile(r"^… lines (\d+)–(\d+) not shown$")


def git(repo, *args, check=True):
    return subprocess.run(
        ["git", "-C", repo, *args], capture_output=True, text=True, check=check
    ).stdout


def sha256(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


class Barnhouse:
    # Text appended to each new workspace's config.toml (--config-append).
    config_append = ""

    def __init__(self, binary, ws):
        self.binary, self.ws = binary, ws
        self.label = os.path.basename(binary)
        # Builds before Phase 26 have no `context compile --no-store`; they
        # store the packet (same content, the database just grows).
        help_text = subprocess.run([binary, "context", "compile", "--help"],
                                   capture_output=True, text=True).stdout
        self.no_store = "--no-store" in help_text

    def run(self, *args, ws=None):
        p = subprocess.run([self.binary, *args], cwd=ws or self.ws, capture_output=True, text=True)
        if p.returncode != 0:
            raise RuntimeError(f"{self.label} {' '.join(args)} failed ({p.returncode}): {p.stderr.strip()}")
        return p.stdout

    def setup(self, src, repos, ws=None):
        ws = ws or self.ws
        if os.path.isdir(os.path.join(ws, ".barnhouse")):
            return
        os.makedirs(ws, exist_ok=True)
        self.run("init", "--id", "eval-parent", "-q", ws=ws)
        if self.config_append:
            with open(os.path.join(ws, ".barnhouse", "config.toml"), "a") as f:
                f.write("\n" + self.config_append + "\n")
        for r in repos:
            self.run("repo", "add", os.path.join(src, r), "--id", r, "-q", ws=ws)


def changed_lines(repo, parent, commit, path):
    """Line ranges of `path` at `parent` that the commit changed. A pure
    insertion counts as the line it follows; a file the commit deleted or
    renamed away counts as changed throughout."""
    status = git(repo, "diff", "--no-color", "--no-ext-diff", "-M", "--name-status",
                 parent, commit, "--", path).split()
    # A pathspec of the old path cannot pair a rename: it shows as deleted.
    if status and status[0][0] == "D":
        return WHOLE_FILE
    diff = git(repo, "diff", "--no-color", "--no-ext-diff", "-U0", parent, commit, "--", path)
    ranges = []
    for m in HUNK.finditer(diff):
        start = max(int(m.group(1)), 1)
        count = int(m.group(2)) if m.group(2) is not None else 1
        ranges.append((start, start + max(count, 1) - 1))
    return ranges


def shown_lines(item):
    """File lines whose text a packet item actually shows. A snippet starts
    at `evidence.lines[0]`; "lines a–b not shown" markers skip a range. (The
    evidence range itself is the whole symbol, not what is shown.)"""
    e = item.get("evidence")
    if item.get("outline") or not item.get("snippet") or not e or not e.get("lines"):
        return set()
    n, shown = e["lines"][0], set()
    for line in item["snippet"].split("\n"):
        gap = GAP.match(line)
        if gap:
            n = int(gap.group(2)) + 1
        else:
            shown.add(n)
            n += 1
    return shown


def shown_by_file(packet):
    out = {}
    for item in packet["items"]:
        lines = shown_lines(item)
        if lines:
            e = item["evidence"]
            out.setdefault(f"{e['repository_id']}:{e.get('path')}", set()).update(lines)
    return out


def coverage(shown, relevant_ranges):
    """(snippet_hit, shown_coverage): whether any changed line is shown, and
    the share of changed lines shown. Deleted or renamed files count for the
    hit but not for the share (they have no line list)."""
    hit, total, covered = False, 0, 0
    for ref, ranges in relevant_ranges.items():
        lines = shown.get(ref, set())
        hit = hit or any(lo <= n <= hi for n in lines for lo, hi in ranges)
        if ranges != WHOLE_FILE:
            changed = {n for lo, hi in ranges for n in range(lo, hi + 1)}
            total += len(changed)
            covered += len(changed & lines)
    return hit, covered / total if total else 0.0


def metrics(s):
    return {k: s[k] for k in ("recall_at_10", "reciprocal_rank", "precision_at_5", "estimated_tokens")}


def seed_memories(bh, task, count):
    """K deterministic approved memories sharing about half the task's words."""
    words = re.findall(r"[A-Za-z_][A-Za-z0-9_]{2,}", task)
    if not words:
        return
    for i in range(count):
        chosen = [w for j, w in enumerate(words) if (i + j) % 2 == 0] or words[:1]
        text = " ".join(chosen)
        bh.run("memory", "propose", "--type", "implementation_learning",
               f"--title=Learning {i + 1}: {text[:80]}",
               f"--content=Note from earlier work about {text}.", "--approve", "-q")


def memory_shift(packet):
    items = sorted(packet["items"], key=lambda i: i["rank"])
    memories = sum(1 for i in items if i["kind"] == "memory")
    return {"memory_items": memories, "code_items": len(items) - memories,
            "memories_in_top10": sum(1 for i in items[:10] if i["kind"] == "memory")}


def describe(b):
    """The progress line of one scored task."""
    return (f"recall@10 {b['recall_at_10']:.2f} rr {b['reciprocal_rank']:.2f} "
            f"snippet {b['snippet_hit']}")


def score(bh, case, relevant, ranges, budget, seeded=False):
    one = dict(case, relevant=relevant)
    with tempfile.NamedTemporaryFile("w", suffix=".json", delete=False) as f:
        json.dump({"version": 1, "cases": [one]}, f)
        path = f.name
    try:
        t = time.time()
        ev = json.loads(bh.run("eval", path, "--budget", str(budget), "--json"))
        eval_s = time.time() - t
    finally:
        os.unlink(path)
    row = ev["data"]["cases"][0]
    args = ["context", "compile", case["task"], "--budget", str(budget), "--json"]
    if bh.no_store:
        args.append("--no-store")
    for r in case.get("repositories", []):
        args += ["--repo", r]
    packet = json.loads(bh.run(*args))["data"]
    b = metrics(row["barnhouse"])
    b["snippet_hit"], b["shown_coverage"] = coverage(shown_by_file(packet), ranges)
    b["packet_estimate"] = packet["estimated_tokens"]
    if seeded:
        b.update(memory_shift(packet))
    return {"barnhouse": b, "baseline": metrics(row["baseline"]),
            "ranked": row["barnhouse"]["ranked"], "eval_seconds": round(eval_s, 3)}


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    ap.add_argument("--barnhouse", nargs="+", required=True)
    ap.add_argument("--clones", required=True)
    ap.add_argument("--dataset", required=True)
    ap.add_argument("--budget", type=int, nargs="+", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--work")
    ap.add_argument("--resume", action="store_true")
    ap.add_argument("--incremental", action="store_true")
    ap.add_argument("--verify-fresh", type=int, default=0)
    ap.add_argument("--config-append", help="file whose text is appended to every new workspace's "
                    "config.toml (e.g. a [context] table); recorded in the results")
    ap.add_argument("--seed-memories", type=int, default=0, metavar="K",
                    help="store K approved memories built from each task's words before scoring it")
    a = ap.parse_args()
    if a.seed_memories and a.incremental:
        raise SystemExit("--seed-memories needs fresh indexes")
    if a.config_append:
        Barnhouse.config_append = open(a.config_append).read().strip()
    if a.verify_fresh and not a.incremental:
        raise SystemExit("--verify-fresh applies to --incremental runs")
    if a.incremental and a.resume:
        raise SystemExit("--resume needs fresh indexes: an incremental index depends on earlier tasks")
    started = time.time()
    binaries = [os.path.abspath(b) for b in a.barnhouse]
    labels = [os.path.basename(b) for b in binaries]
    if len(set(labels)) != len(labels):
        raise SystemExit("binaries need distinct file names (they label the outputs)")
    hashes = {l: sha256(b) for l, b in zip(labels, binaries)}
    dataset_sha = sha256(a.dataset)
    cases = sorted(json.load(open(a.dataset))["cases"], key=lambda c: c["id"])
    repos = sorted({c["id"].rsplit("-", 1)[0] for c in cases})

    work = a.work or tempfile.mkdtemp(prefix="barnhouse-eval-parent-")
    try:
        run_all(a, binaries, labels, hashes, dataset_sha, cases, repos, work, started)
    finally:
        if not a.work:
            shutil.rmtree(work, ignore_errors=True)


def run_all(a, binaries, labels, hashes, dataset_sha, cases, repos, work, started):
    src = os.path.join(work, "src")
    os.makedirs(src, exist_ok=True)
    pinned = {}
    for r in repos:
        origin = os.path.join(a.clones, r)
        pinned[r] = git(origin, "rev-parse", "HEAD").strip()
        dest = os.path.join(src, r)
        if not os.path.isdir(dest):
            url = git(origin, "remote", "get-url", "origin").strip()
            subprocess.run(
                ["git", "clone", "-q", "--no-checkout", "--filter=blob:none",
                 "--reference-if-able", origin, "--dissociate", url, dest],
                check=True,
            )
    bhs = [Barnhouse(b, os.path.join(work, f"ws-{hashes[l][:12]}")) for b, l in zip(binaries, labels)]

    runs = [(l, b) for l in labels for b in a.budget]
    done = {run: {} for run in runs}
    partial = {run: f"{a.out}.{run[0]}.{run[1]}.partial.jsonl" for run in runs}
    for run in runs:
        if a.resume and os.path.exists(partial[run]):
            for line in open(partial[run]):
                try:
                    row = json.loads(line)
                except ValueError:
                    continue  # a line cut short by an interrupted run
                key = (row.get("binary_sha256"), row.get("dataset_sha256"))
                if key != (hashes[run[0]], dataset_sha):
                    raise SystemExit(f"{partial[run]} holds rows from another build or dataset")
                done[run][row["id"]] = row
        elif os.path.exists(partial[run]):
            os.unlink(partial[run])

    skipped, dropped, fresh_checks = [], 0, []
    try:
        for r in repos:
            git(os.path.join(src, r), "checkout", "-q", "--detach", "--force", pinned[r])
        current = dict(pinned)
        step = max(1, len(cases) // max(a.verify_fresh, 1))
        for n, case in enumerate(cases):
            repo_id, short = case["id"].rsplit("-", 1)
            repo = os.path.join(src, repo_id)
            commit = git(repo, "rev-parse", f"{short}^{{commit}}").strip()
            parent = git(repo, "rev-parse", f"{commit}^").strip()

            relevant, ranges = [], {}
            for ref in case["relevant"]:
                r, path = ref.split(":", 1)
                exists = subprocess.run(
                    ["git", "-C", os.path.join(src, r), "cat-file", "-e", f"{parent}:{path}"],
                    capture_output=True,
                ).returncode == 0
                if not exists:
                    dropped += 1
                    continue
                relevant.append(ref)
            if not relevant:
                skipped.append(case["id"])
                continue
            if all(case["id"] in done[run] for run in runs):
                continue
            for ref in relevant:
                r, path = ref.split(":", 1)
                ranges[ref] = changed_lines(os.path.join(src, r), parent, commit, path)

            for r in repos:  # every other repository back at its pinned commit
                target = parent if r == repo_id else pinned[r]
                if current[r] != target:
                    git(os.path.join(src, r), "checkout", "-q", "--detach", "--force", target)
                    current[r] = target

            for bh in bhs:
                if all(case["id"] in done[(bh.label, b)] for b in a.budget):
                    continue
                if not a.incremental:
                    shutil.rmtree(bh.ws, ignore_errors=True)
                    if os.path.exists(bh.ws):
                        raise SystemExit(f"could not remove {bh.ws}")
                bh.setup(src, repos)
                # Incremental runs: check spread-out tasks (the first index
                # of a workspace is fresh anyway) against a fresh index.
                verify = a.incremental and n > 0 and n % step == 0
                fresh = None
                t = time.time()
                bh.run("index", "-q")
                index_s = time.time() - t
                seed_memories(bh, case["task"], a.seed_memories)
                for budget in a.budget:
                    if case["id"] in done[(bh.label, budget)]:
                        continue
                    row = {"id": case["id"], "commit": commit, "parent": parent,
                           "relevant": relevant, **score(bh, case, relevant, ranges, budget, a.seed_memories > 0),
                           "index_seconds": round(index_s, 3), "binary_sha256": hashes[bh.label],
                           "dataset_sha256": dataset_sha}
                    if verify:
                        if fresh is None:
                            fresh = os.path.join(work, f"fresh-{bh.label}")
                            shutil.rmtree(fresh, ignore_errors=True)
                            bh.setup(src, repos, ws=fresh)
                            bh.run("index", "-q", ws=fresh)
                        other = score(Barnhouse(bh.binary, fresh), case, relevant, ranges, budget)
                        same = other["ranked"] == row["ranked"] and other["barnhouse"] == row["barnhouse"]
                        fresh_checks.append({"id": case["id"], "binary": bh.label,
                                             "budget": budget, "same": same})
                    done[(bh.label, budget)][case["id"]] = row
                    with open(partial[(bh.label, budget)], "a") as f:
                        f.write(json.dumps(row) + "\n")
                    print(f"{bh.label} {budget} {case['id']}: {describe(row['barnhouse'])}",
                          file=sys.stderr)
                if fresh is not None:
                    shutil.rmtree(fresh, ignore_errors=True)
    finally:
        for r in repos:
            git(os.path.join(src, r), "checkout", "-q", "--detach", "--force", pinned[r], check=False)

    meta = {
        "method": ("each task at its parent commit, "
                   + ("re-indexed incrementally" if a.incremental else "indexed from scratch")
                   + "; relevant files added by the commit dropped; other repositories at their pinned commits"),
        "dataset": os.path.basename(a.dataset), "dataset_sha256": sha256(a.dataset),
        "config_append": Barnhouse.config_append,
        "seed_memories": a.seed_memories,
        "workspace_repos": repos, "pinned": pinned, "skipped": skipped,
        "dropped_relevant": dropped, "fresh_index_checks": fresh_checks,
        "git": git(".", "--version").strip(), "python": sys.version.split()[0],
        "platform": platform.platform(),
        "session_seconds": round(time.time() - started, 1),
    }
    for bh in bhs:
        version = subprocess.run([bh.binary, "--version"], capture_output=True, text=True).stdout.strip()
        for budget in a.budget:
            rows = done[(bh.label, budget)]
            chosen = [rows[c["id"]] for c in cases if c["id"] in rows]
            out = dict(meta, barnhouse=version, binary=bh.label, binary_sha256=hashes[bh.label],
                       budget=budget, cases=chosen,
                       measured_seconds=round(sum(c["index_seconds"] + c["eval_seconds"] for c in chosen), 1))
            with open(f"{a.out}.{bh.label}.{budget}.json", "w") as f:
                json.dump(out, f, indent=1)
    if any(not c["same"] for c in fresh_checks):
        print("WARNING: an incremental index scored differently from a fresh one", file=sys.stderr)


if __name__ == "__main__":
    main()

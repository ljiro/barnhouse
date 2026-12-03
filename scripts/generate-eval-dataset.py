#!/usr/bin/env python3
"""Build a retrieval evaluation dataset from real Git history.

Each case is one recent commit: the task is the commit subject (conventional
prefix and PR number removed), and the relevant files are the source files it
changed that still exist at the pinned commit. Releases, merges, docs, CI,
dependency and test-only commits are skipped.

Usage: python3 -I scripts/generate-eval-dataset.py <repo-id>=<path>[@<commit>] ... [--per-repo N] [--skip N]
(--skip N ignores the N most recent qualifying commits per repository, e.g. to
build a held-out set that does not overlap a first one.)
Writes the dataset JSON (barnhouse eval format, version 1) to stdout.
Labels are evaluated at the pinned commit, after the change, so they measure
how well files can be found for a described change, not prediction of a
future edit.
"""

import json
import re
import subprocess
import sys

SOURCE = re.compile(r"\.(ts|tsx|js|jsx|mjs|cjs|mts|cts|py|go)$")
NOT_SOURCE = re.compile(
    r"(^|/)(test|tests|__tests__|e2e|bench|benchmarks|docs?|examples?|scripts|fixtures?)/"
    r"|\.(test|spec|bench)\.[a-z]+$|\.d\.ts$"
    r"|(^|/)(test_[^/]*|[^/]*_test|conftest)\.py$"
    r"|_test\.go$|(^|/)(testdata|vendor)/"
)
SKIP_SUBJECT = re.compile(
    r"^(v?\d+\.\d+|merge|release|bump|chore|ci|build|docs?|test|style|deps?|revert)\b",
    re.IGNORECASE,
)
PREFIX = re.compile(r"^(fix|feat|perf|refactor)(\(([^)]*)\))?!?:\s*", re.IGNORECASE)
PR = re.compile(r"\s*\(#\d+\)\s*$")


def git(path, *args):
    return subprocess.run(
        ["git", "-C", path, *args], check=True, capture_output=True, text=True
    ).stdout


def task_text(subject):
    m = PREFIX.match(subject)
    text = subject
    if m:
        scope = m.group(3)
        rest = subject[m.end():]
        text = f"{scope}: {rest}" if scope else rest
    return PR.sub("", text).strip()


def cases(repo_id, path, commit, per_repo, skip=0):
    existing = set(git(path, "ls-files", "--", ".").splitlines()) if commit is None else set(
        git(path, "ls-tree", "-r", "--name-only", commit).splitlines()
    )
    log = git(
        path, "log", commit or "HEAD", "--no-merges", "-n", "600",
        "--format=%x01%H%x00%s", "--name-only",
    )
    out = []
    skipped = 0
    for block in log.split("\x01")[1:]:
        head, _, names = block.partition("\n")
        sha, _, subject = head.partition("\x00")
        if SKIP_SUBJECT.match(subject.strip()):
            continue
        files = [f for f in names.split("\n") if f.strip()]
        source = [f for f in files if SOURCE.search(f) and not NOT_SOURCE.search(f)]
        if not 1 <= len(source) <= 4 or any(f not in existing for f in source):
            continue
        task = task_text(subject)
        if len(task.split()) < 4:
            continue
        if skipped < skip:
            skipped += 1
            continue
        out.append({
            "id": f"{repo_id}-{sha[:8]}",
            "task": task,
            "repositories": [],
            "relevant": [f"{repo_id}:{f}" for f in source],
        })
        if len(out) >= per_repo:
            break
    return out


def main(argv):
    per_repo = 20
    skip = 0
    specs = []
    it = iter(argv)
    for a in it:
        if a == "--per-repo":
            per_repo = int(next(it))
        elif a == "--skip":
            skip = int(next(it))
        else:
            specs.append(a)
    if not specs:
        sys.exit(__doc__)
    all_cases = []
    for spec in specs:
        repo_id, _, rest = spec.partition("=")
        path, _, commit = rest.partition("@")
        all_cases.extend(cases(repo_id, path, commit or None, per_repo, skip))
    json.dump({"version": 1, "cases": all_cases}, sys.stdout, indent=2)
    sys.stdout.write("\n")


if __name__ == "__main__":
    main(sys.argv[1:])

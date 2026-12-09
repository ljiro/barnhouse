#!/usr/bin/env python3
"""Tokens, recall and repetition over a short session of related queries.

Each task of an evaluation dataset becomes four `context compile` calls on
one index of the task's parent commit:

1. the task;
2. the identifiers it names (its longest words when it names none);
3. "change <file>", seeded with the first file of query 1's packet;
4. "tests for <identifiers>".

Per task it records, over the whole session: `session_tokens` (rendered
Markdown counted with `o200k_base`), `session_estimate` (`ceil(chars /
3.5)`), `session_recall` (relevant files in any packet), `first_recall`
(in query 1's packet), `snippet_hit` and `shown_coverage` (changed lines
shown by any packet), and `repeat_share`: tokens of code (and memory text)
that an earlier packet of the session had already shown identically, as a
share of `session_tokens`. That is the most that replacing repeats with
one-line references could save; `repeated_items` / `shown_items` count
them.

The follow-up queries are made up from the task, not taken from an agent:
this does not show how agents query, whether they would use a reference,
what compaction drops, or whether they succeed more often. `o200k_base` is
not Claude's tokenizer, which counts more.

Usage: as eval-at-parent.py, whose checkout and index loop it reuses:
  session-benchmark.py --barnhouse BIN --clones DIR --dataset FILE --budget N [N ...] --out PREFIX
Needs `pip install tiktoken`. Compare two runs with compare-evals.py.
"""

import importlib.util
import json
import math
import os
import re
import sys
import time

import tiktoken

ENCODING = tiktoken.get_encoding("o200k_base")


def load_eval():
    path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "eval-at-parent.py")
    spec = importlib.util.spec_from_file_location("eval_at_parent", path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


EVAL = load_eval()


def tokens(text):
    return len(ENCODING.encode(text, disallowed_special=()))


def identifiers(task):
    words = re.findall(r"[A-Za-z_][A-Za-z0-9_.]*[A-Za-z0-9_]", task)
    named = [w for w in words if w not in ("e.g", "i.e")
             and ("_" in w or "." in w or any(c.isupper() for c in w[1:]))]
    named += [w for w in re.findall(r"`([^`]+)`", task) if w not in named]
    return " ".join(dict.fromkeys(named or sorted(words, key=len, reverse=True)[:3]))


def compile_both(bh, case, task, budget, seed=None):
    args = ["context", "compile", task, "--budget", str(budget), "--no-store"]
    for r in case.get("repositories", []):
        args += ["--repo", r]
    if seed:
        args += ["--seed", seed]
    return bh.run(*args), json.loads(bh.run(*args, "--json"))["data"]


def files_of(packet):
    out = []
    for item in sorted(packet["items"], key=lambda i: i["rank"]):
        e = item.get("evidence")
        if e and e.get("path"):
            ref = f"{e['repository_id']}:{e['path']}"
            if ref not in out:
                out.append(ref)
    return out


def session(bh, case, relevant, ranges, budget, seeded=False):
    started = time.time()
    names = identifiers(case["task"])
    markdown, first = compile_both(bh, case, case["task"], budget)
    calls = [(markdown, first), compile_both(bh, case, names, budget)]
    top = next(iter(files_of(first)), None)
    stem = os.path.basename(top.split(":", 1)[1]) if top else names
    calls.append(compile_both(bh, case, f"change {stem}", budget, top))
    calls.append(compile_both(bh, case, f"tests for {names}", budget))

    total, estimate, repeated_tokens, shown_items, repeated_items = 0, 0, 0, 0, 0
    seen, found, shown = set(), set(), {}
    for markdown, packet in calls:
        total += tokens(markdown)
        estimate += math.ceil(len(markdown) / 3.5)
        found.update(files_of(packet))
        for ref, lines in EVAL.shown_by_file(packet).items():
            shown.setdefault(ref, set()).update(lines)
        this_call = []
        for item in packet["items"]:
            memory = item.get("memory") or {}
            text = None if item.get("outline") else item.get("snippet") or memory.get("content")
            if not text:
                continue
            shown_items += 1
            if (item["key"], text) in seen:
                repeated_items += 1
                repeated_tokens += tokens(text)
            this_call.append((item["key"], text))
        seen.update(this_call)
    hit, share = EVAL.coverage(shown, ranges)
    recall = lambda files: sum(r in files for r in relevant) / len(relevant)
    return {
        "barnhouse": {
            "session_tokens": total, "session_estimate": estimate,
            "session_recall": recall(found), "first_recall": recall(set(files_of(first))),
            "snippet_hit": hit, "shown_coverage": share,
            "repeat_share": repeated_tokens / total if total else 0.0,
            "repeated_tokens": repeated_tokens,
            "shown_items": shown_items, "repeated_items": repeated_items,
        },
        "baseline": {}, "ranked": [], "eval_seconds": round(time.time() - started, 3),
    }


def describe(b):
    return (f"recall {b['session_recall']:.2f} tokens {b['session_tokens']} "
            f"repeat {b['repeat_share']:.2f}")


if __name__ == "__main__":
    if len(sys.argv) < 2 or sys.argv[1] in ("-h", "--help"):
        print(__doc__)
        sys.exit(0)
    EVAL.score, EVAL.describe = session, describe
    EVAL.main()

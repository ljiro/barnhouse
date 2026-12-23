#!/usr/bin/env python3
"""Claude's token counts for the text Barnhouse puts in front of an agent (33a).

Renders a fixed corpus from the public benchmark repositories (packets at
2,000 and 8,000 tokens, file context, MCP search results as text and JSON,
the tool list and server instructions) and counts it with Anthropic's free
`/v1/messages/count_tokens` endpoint. Reports characters per token by kind
and model, and how many packets exceed their budget in real tokens.

Usage:
  claude-tokens.py --barnhouse BIN --clones DIR --out FILE [--models ID ...]
  claude-tokens.py --barnhouse BIN --clones DIR --out FILE --dry-run

Counting SENDS THE RENDERED TEXT to api.anthropic.com and needs
ANTHROPIC_API_KEY. Only clones whose HEAD is a pinned public benchmark commit
are accepted. `--dry-run` renders the corpus and sends nothing.
DIR holds the clones made by scripts/benchmark.sh.
"""

import atexit
import shutil
import argparse
import json
import math
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request

# 42C8 (ADR 0075): `barnhouse init` trusts the workspace it creates in the user's trust
# file. Point every Barnhouse subprocess of this script at a private one instead.
# Binaries from before 42C8 ignore the variable.
CONFIG_DIR = tempfile.mkdtemp(prefix="barnhouse-config-")
atexit.register(shutil.rmtree, CONFIG_DIR, True)
os.environ["BARNHOUSE_CONFIG_DIR"] = CONFIG_DIR

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
API = "https://api.anthropic.com/v1/messages/count_tokens"
# The public repositories at the commits scripts/benchmark.sh pins.
CORPORA = {
    "ts": {"hono": "717dc17c", "zod": "d40c3299", "ky": "3541888"},
    "py": {"click": "08b803c", "httpx": "e347fb5", "flask": "49943b5a"},
    "go": {"gin": "eb4d4b52", "chi": "c64ed7d6", "cobra": "adbc8813"},
}
# One model per tokenizer generation.
MODELS = ["claude-haiku-4-5-20251001", "claude-sonnet-5-5"]
BUDGETS = (2000, 8000)


def run(args, cwd, stdin=None):
    p = subprocess.run(args, cwd=cwd, input=stdin, capture_output=True, text=True)
    if p.returncode != 0:
        sys.exit(f"{' '.join(args)} failed: {p.stderr}")
    return p.stdout


def mcp(binary, ws, calls):
    """The `initialize` and `tools/list` results, then one result per call."""
    requests = [
        {"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "token-probe", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
    ]
    requests += [{"jsonrpc": "2.0", "id": 100 + i, "method": "tools/call",
                  "params": {"name": name, "arguments": arguments}}
                 for i, (name, arguments) in enumerate(calls)]
    out = run([binary, "mcp", "serve"], ws, "".join(json.dumps(r) + "\n" for r in requests))
    results = {r["id"]: r.get("result") for r in map(json.loads, out.splitlines()) if "id" in r}
    return results[0], results[1], [results[100 + i] for i in range(len(calls))]


def render(binary, clones, tasks):
    """Corpus items `{kind, language, budget?, text}` and the tool list."""
    items, tools = [], None
    for language, repos in CORPORA.items():
        for repo, sha in repos.items():
            head = run(["git", "-C", os.path.join(clones, repo), "rev-parse", "HEAD"], ".")
            if not head.startswith(sha):
                sys.exit(f"{repo} is not at the pinned public commit {sha}: refusing to use it")
        with tempfile.TemporaryDirectory(prefix="barnhouse-tokens-") as ws:
            run([binary, "init", "--id", "tokens", "-q"], ws)
            for repo in repos:
                run([binary, "repo", "add", os.path.join(clones, repo), "--id", repo, "-q"], ws)
            run([binary, "index", "-q"], ws)
            with open(os.path.join(ROOT, "fixtures/eval", f"public-{language}.json")) as f:
                cases = json.load(f)["cases"][:tasks]

            def add(kind, text, **extra):
                if text.strip():
                    items.append({"kind": kind, "language": language, "text": text, **extra})

            for case in cases:
                for budget in BUDGETS:
                    add("packet", run([binary, "context", "compile", case["task"],
                                       "--budget", str(budget)], ws), budget=budget)
            calls = []
            for case in cases:
                # The longest word of the task is a query that usually hits.
                words = "".join(c if c.isalnum() or c == "_" else " " for c in case["task"])
                calls.append(("barnhouse_search", {"query": max(words.split(), key=len)}))
                calls.append(("barnhouse_file_context", {"path": case["relevant"][0]}))
            initialize, listed, results = mcp(binary, ws, calls)
            for (name, _), result in zip(calls, results):
                if not result or result.get("isError"):
                    continue
                kind = name.removeprefix("barnhouse_")
                add(f"{kind}_text", "".join(b.get("text", "") for b in result["content"]))
                if kind == "search" and result.get("structuredContent"):
                    add("search_json",
                        json.dumps(result["structuredContent"], separators=(",", ":")))
            if tools is None:
                tools = [{"name": t["name"], "description": t.get("description", ""),
                          "input_schema": t["inputSchema"]} for t in listed["tools"]]
                add("instructions", initialize.get("instructions", ""))
    return items, tools


def count(model, key, text, tools=None):
    body = {"model": model, "messages": [{"role": "user", "content": text}]}
    if tools:
        body["tools"] = tools
    request = urllib.request.Request(API, json.dumps(body).encode(), {
        "x-api-key": key, "anthropic-version": "2023-06-01", "content-type": "application/json"})
    for attempt in range(6):
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return json.load(response)["input_tokens"]
        except urllib.error.HTTPError as e:
            if e.code not in (429, 500, 529) or attempt == 5:
                sys.exit(f"count_tokens: HTTP {e.code}: {e.read().decode(errors='replace')}")
            time.sleep(2 ** attempt)


def estimate(text):
    return math.ceil(len(text) / 3.5)


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--barnhouse", required=True, type=os.path.abspath)
    parser.add_argument("--clones", required=True, type=os.path.abspath)
    parser.add_argument("--out", required=True)
    parser.add_argument("--models", nargs="+", default=MODELS)
    parser.add_argument("--tasks", type=int, default=10, help="tasks per language")
    parser.add_argument("--dry-run", action="store_true", help="render only; send nothing")
    args = parser.parse_args()
    key = os.environ.get("ANTHROPIC_API_KEY")
    if not args.dry_run and not key:
        sys.exit("ANTHROPIC_API_KEY is not set (or use --dry-run)")

    items, tools = render(args.barnhouse, args.clones, args.tasks)
    tool_text = json.dumps(tools, separators=(",", ":"))
    rows = [{**{k: v for k, v in i.items() if k != "text"}, "chars": len(i["text"]),
             "estimate": estimate(i["text"]), "tokens": {}} for i in items]
    tool_row = {"kind": "tools_list", "chars": len(tool_text),
                "estimate": estimate(tool_text), "tokens": {}}
    if not args.dry_run:
        for model in args.models:
            # What the request costs beyond its text.
            overhead = count(model, key, "x") - 1
            for item, row in zip(items, rows):
                row["tokens"][model] = count(model, key, item["text"]) - overhead
            tool_row["tokens"][model] = count(model, key, "x", tools) - overhead - 1

    rows.append(tool_row)
    head = run(["git", "rev-parse", "HEAD"], ROOT).strip()
    with open(args.out, "w") as f:
        json.dump({"head": head, "tasks_per_language": args.tasks,
                   "models": [] if args.dry_run else args.models, "items": rows}, f, indent=1)

    print(f"{'kind':20} {'items':>5} {'chars':>9} {'estimate':>9}  chars/token by model")
    for kind in sorted({r["kind"] for r in rows}):
        group = [r for r in rows if r["kind"] == kind]
        chars = sum(r["chars"] for r in group)
        ratios = "  ".join(f"{m}={chars / sum(r['tokens'][m] for r in group):.2f}"
                           for m in group[0]["tokens"])
        print(f"{kind:20} {len(group):>5} {chars:>9} {sum(r['estimate'] for r in group):>9}  {ratios}")
    for model in [] if args.dry_run else args.models:
        for budget in BUDGETS:
            group = [r for r in rows if r.get("budget") == budget]
            over = [r["tokens"][model] / budget for r in group if r["tokens"][model] > budget]
            print(f"{model} packets at {budget}: {len(over)}/{len(group)} over budget"
                  + (f", worst {max(over) - 1:+.0%}" if over else ""))


if __name__ == "__main__":
    main()

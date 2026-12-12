#!/usr/bin/env python3
"""Which MCP results are large enough for Claude Code to save to a file?

Claude Code saves a successful text result over 50,000 characters to a file
(unless the tool declares `_meta["anthropic/maxResultSizeChars"]`, ceiling
500,000; docs read 2026-12-12), and refuses results over MAX_MCP_OUTPUT_TOKENS
(25,000 tokens by default). This drives `barnhouse mcp serve` over stdio with
the largest arguments the tools accept and prints the characters of each
result's text content and of `structuredContent`. Calls are chained so that
`context_explain` and `context_expand` get a real packet id.

Usage: mcp-result-limits.py BARNHOUSE WORKSPACE --repo ID --file PATH
           [--symbol REPO:PATH#NAME] [--query WORD] [--task TEXT]
  --repo/--file/--symbol name a hub of the indexed repositories (a file many
  others import); --query is a word that matches many symbols. Packets are
  stored in the workspace (as any `context compile` does): use a scratch one.
"""

import argparse
import json
import re
import subprocess

BIG = 999_999_999
LIMIT = 50_000


def main() -> None:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("barnhouse")
    ap.add_argument("workspace")
    ap.add_argument("--repo", required=True)
    ap.add_argument("--file", required=True, help="path of a hub file inside --repo")
    ap.add_argument("--symbol", help="REPO:PATH#NAME of a hub symbol (default: none)")
    ap.add_argument("--query", default="e", help="a word matching many symbols")
    ap.add_argument("--task", default="refactor the router and validator types across the whole project")
    a = ap.parse_args()

    p = subprocess.Popen([a.barnhouse, "mcp", "serve"], cwd=a.workspace, stdin=subprocess.PIPE,
                         stdout=subprocess.PIPE, text=True)
    n = [0]

    def rpc(method, params=None, notify=False):
        msg = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            msg["params"] = params
        if not notify:
            n[0] += 1
            msg["id"] = n[0]
        p.stdin.write(json.dumps(msg) + "\n")
        p.stdin.flush()
        while not notify:
            r = json.loads(p.stdout.readline())
            if r.get("id") == n[0]:
                return r

    rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                       "clientInfo": {"name": "limits-probe", "version": "1"}})
    rpc("notifications/initialized", notify=True)

    over = []

    def call(label, name, args):
        r = rpc("tools/call", {"name": "barnhouse_" + name, "arguments": args})["result"]
        text = "".join(b.get("text", "") for b in r.get("content", []))
        structured = r.get("structuredContent")
        sc = len(json.dumps(structured, separators=(",", ":"))) if structured is not None else 0
        flag = "ERROR" if r.get("isError") else ("OVER 50,000" if len(text) > LIMIT else "")
        if flag == "OVER 50,000":
            over.append(label)
        print(f"{label:48} text {len(text):>8}  structured {sc:>8}  {flag}")
        if r.get("isError"):
            print("    ", text[:160])
        return text, structured

    hub = f"{a.repo}:{a.file}"
    call("workspace_map", "workspace_map", {})
    call("status index", "status", {"about": "index"})
    call("search limit 200", "search", {"query": a.query, "limit": 200, "max_tokens": BIG})
    call("search files limit 200", "search", {"query": a.query, "limit": 200, "files": True, "max_tokens": BIG})
    targets = [hub] + ([a.symbol] if a.symbol else [])
    for t in targets:
        for direction in ("incoming", "both"):
            call(f"trace {direction} depth 5 limit 200 {t[-24:]}", "trace",
                 {"targets": [t], "direction": direction, "depth": 5, "limit": 200, "max_tokens": BIG})
    call("file_context hub", "file_context", {"path": hub, "max_tokens": BIG})
    call("memory_search limit 200", "memory_search", {"limit": 200})
    packet = first = None
    for budget in (2000, 4000, 8000, 20000):
        text, structured = call(f"context_compile budget {budget}", "context_compile",
                                {"task": a.task, "token_budget": budget})
        packet = (structured or {}).get("packet_id") or (
            (m := re.search(r"[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}", text)) and m.group(0))
        first = first or packet
        if packet:
            call(f"context_explain of the {budget} packet", "context_explain", {"packet_id": packet})
    if first:
        call("context_expand (2000 packet, default)", "context_expand", {"packet_id": first})
    print()
    print(f"{len(over)} call(s) over {LIMIT:,} text characters" + (": " + "; ".join(over) if over else ""))


if __name__ == "__main__":
    main()

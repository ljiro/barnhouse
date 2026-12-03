#!/usr/bin/env python3
"""Sizes of MCP tool results and of the tool list, as an agent receives them.

Drives `barnhouse mcp serve` over stdio in an indexed workspace with a fixed
set of calls and prints, per call, the characters of the text content and of
`structuredContent` (compact JSON), plus `o200k_base` tokens of the text when
tiktoken is installed. Claude's tokenizer is not public and counts more.

Usage: mcp-result-sizes.py BARNHOUSE WORKSPACE CALLS.json
CALLS.json: [{"name": "barnhouse_search_symbols", "arguments": {...}}, ...]
"""

import json
import subprocess
import sys

try:
    import tiktoken

    ENC = tiktoken.get_encoding("o200k_base")
except ImportError:  # sizes in characters only
    ENC = None


def tokens(text: str) -> str:
    return str(len(ENC.encode(text))) if ENC else "-"


def main() -> None:
    binary, ws, calls_path = sys.argv[1:]
    calls = json.load(open(calls_path))
    requests = [
        {"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "size-probe", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
    ]
    for i, c in enumerate(calls):
        requests.append({"jsonrpc": "2.0", "id": 100 + i, "method": "tools/call",
                         "params": {"name": c["name"], "arguments": c.get("arguments", {})}})
    out = subprocess.run([binary, "mcp", "serve"], cwd=ws, check=True, capture_output=True, text=True,
                         input="\n".join(json.dumps(r) for r in requests) + "\n").stdout
    responses = {r["id"]: r for r in map(json.loads, out.splitlines()) if "id" in r}

    tools = responses[1]["result"]["tools"]
    visible = json.dumps([{k: t[k] for k in ("name", "description", "inputSchema") if k in t}
                          for t in tools], separators=(",", ":"))
    print(f"{'tools/list':42} {len(tools)} tools, model-visible {len(visible)} chars, {tokens(visible)} tokens")
    print(f"{'call':42} {'text chars':>10} {'text tok':>9} {'structured chars':>17}")
    for i, c in enumerate(calls):
        r = responses[100 + i]["result"]
        text = "".join(b.get("text", "") for b in r["content"])
        structured = json.dumps(r.get("structuredContent"), separators=(",", ":"))
        label = c["name"].removeprefix("barnhouse_") + (" (error)" if r.get("isError") else "")
        print(f"{label:42} {len(text):>10} {tokens(text):>9} {len(structured):>17}")


if __name__ == "__main__":
    main()

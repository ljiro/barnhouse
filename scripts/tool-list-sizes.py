#!/usr/bin/env python3
"""Per-tool size of what an MCP client receives in tools/list, plus the server instructions.

Usage: tool-list-sizes.py BARNHOUSE [WORKSPACE]
Model-visible fields only (name, description, inputSchema), compact JSON.
`o200k_base` tokens when tiktoken is installed; Claude's tokenizer counts more.
"""
import json, os, subprocess, sys

try:
    import tiktoken
    ENC = tiktoken.get_encoding("o200k_base")
except ImportError:
    ENC = None

def tok(s): return len(ENC.encode(s)) if ENC else 0

def main():
    binary = sys.argv[1]
    ws = os.path.abspath(sys.argv[2] if len(sys.argv) > 2 else ".")
    reqs = [
        {"jsonrpc": "2.0", "id": 0, "method": "initialize", "params": {
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "size-probe", "version": "1"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 1, "method": "tools/list", "params": {}},
    ]
    out = subprocess.run([binary, "--workspace", ws, "mcp", "serve"], cwd=ws, check=True, capture_output=True, text=True,
                         input="\n".join(map(json.dumps, reqs)) + "\n").stdout
    resp = {r["id"]: r for r in map(json.loads, out.splitlines()) if "id" in r}
    ins = resp[0]["result"]["instructions"]
    print(f"{'item':36} {'desc ch':>8} {'schema ch':>9} {'total ch':>9} {'tokens':>7}")
    tc = tt = 0
    for t in resp[1]["result"]["tools"]:
        v = {k: t[k] for k in ("name", "description", "inputSchema") if k in t}
        s = json.dumps(v, separators=(",", ":"))
        sch = json.dumps(t.get("inputSchema"), separators=(",", ":"))
        print(f"{t['name']:36} {len(t.get('description','')):>8} {len(sch):>9} {len(s):>9} {tok(s):>7}"
              + ("  alwaysLoad" if t.get("_meta", {}).get("anthropic/alwaysLoad") else ""))
        tc += len(s); tt += tok(s)
    print(f"{'tools total':36} {'':>8} {'':>9} {tc:>9} {tt:>7}")
    print(f"{'server instructions':36} {'':>8} {'':>9} {len(ins):>9} {tok(ins):>7}")
    print(f"{'all':36} {'':>8} {'':>9} {tc+len(ins):>9} {tt+tok(ins):>7}")

main()

import subprocess, json, sys
binary, ws = sys.argv[1], sys.argv[2]
msgs = [{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}},
        {"jsonrpc":"2.0","method":"notifications/initialized"},
        {"jsonrpc":"2.0","id":2,"method":"tools/list"}]
p = subprocess.run([binary,"mcp","serve","--workspace",ws], input="\n".join(json.dumps(m) for m in msgs)+"\n", capture_output=True, text=True, timeout=60)
for line in p.stdout.splitlines():
    r = json.loads(line)
    if r.get("id") == 2:
        print(sorted(t["name"] for t in r["result"]["tools"]))
if p.returncode: print(p.stderr[:300])

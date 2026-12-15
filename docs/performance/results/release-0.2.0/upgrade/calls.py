import subprocess, json, sys
binary, ws = sys.argv[1], sys.argv[2]
calls = [("barnhouse_workspace_overview",{}),("barnhouse_repository_list",{}),("barnhouse_repository_status",{}),("barnhouse_index_status",{}),("barnhouse_backend_status",{}),
 ("barnhouse_search_symbols",{"query":"loadUser560"}),("barnhouse_search_files",{"query":"m000560"}),("barnhouse_lookup_symbol",{"qualified_name":"loadUser560"}),
 ("barnhouse_dependency_trace",{"target":"src/d0005/m000560.ts"}),("barnhouse_impact_analysis",{"target":"src/d0005/m000560.ts"}),("barnhouse_task_start",{"title":"x"}),
 ("barnhouse_status",{}),("barnhouse_search",{"query":"loadUser560"}),("barnhouse_trace",{"target":"app:src/d0005/m000560.ts"})]
msgs = [{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"1"}}},
        {"jsonrpc":"2.0","method":"notifications/initialized"}]
for i,(n,a) in enumerate(calls):
    msgs.append({"jsonrpc":"2.0","id":10+i,"method":"tools/call","params":{"name":n,"arguments":a}})
p = subprocess.run([binary,"mcp","serve","--workspace",ws], input="\n".join(json.dumps(m) for m in msgs)+"\n", capture_output=True, text=True, timeout=120)
for line in p.stdout.splitlines():
    r = json.loads(line)
    i = r.get("id",0)-10
    if 0 <= i < len(calls):
        if "error" in r: out = "ERROR %s %s" % (r["error"]["code"], r["error"]["message"][:80])
        else: out = "ok isError=%s %s" % (r["result"].get("isError"), json.dumps(r["result"].get("content",[{}])[0].get("text",""))[:70])
        print(f"{calls[i][0]:32s} {out}")

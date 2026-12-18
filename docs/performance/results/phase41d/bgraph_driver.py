"""Paired per-hook measurement: whole-process time vs BGRAPH stderr lines (41d step 1).
Usage: python3 -I -B bgraph_driver.py BINARY SCRIPT REPO EXT OUT.json [samples]"""
import json, os, re, shutil, statistics, sys, tempfile
binary, script, repo_src, ext, out = sys.argv[1:6]
samples = int(sys.argv[6]) if len(sys.argv) > 6 else 30
src = open(script).read()
assert src.rstrip().endswith("\nmain()")
src = src.rstrip()[: -len("main()")]
ns = {"__file__": script, "__name__": "sb"}
exec(compile(src, script, "exec"), ns)
ns["EDIT_EXT"] = ext
ns["ENV"] = dict(ns["ENV"], BH_BGRAPH="1")
run, git, measure, spread, Editor = (ns[k] for k in ("run", "git", "measure", "spread", "Editor"))
ws = os.path.realpath(tempfile.mkdtemp(prefix="bh41d-", dir=os.environ["TMPDIR_41D"]))
try:
    repo = os.path.join(ws, "app")
    git(None, "clone", "-q", "--no-hardlinks", "--", repo_src, repo)
    result, sources, candidates = measure(binary, ws, repo)
    picked = spread(candidates, samples)
    editor = Editor(repo)
    git(repo, "status", "--porcelain")  # refresh stale stat data, as the canonical workload's git checkout does
    run(binary, ws, "index", "-q")
    rx = re.compile(r"BGRAPH build_ms=([\d.]+) reading_ms=([\d.]+)")
    def event(k, rel, name, tool="Edit"):
        return {"session_id": f"d-{k}", "cwd": repo, "hook_event_name": name, "tool_name": tool,
                "tool_input": {"file_path": os.path.join(repo, rel)}}
    def hook(ev):
        t, o, e = run(binary, repo, "hooks", "claude-code", "run", "--workspace", ws, stdin=json.dumps(ev))
        m = rx.findall(e)
        return {"wall_ms": t * 1000, "calls": len(m), "build_ms": sum(float(a) for a, b in m),
                "reading_ms": sum(float(b) for a, b in m), "other_stderr": rx.sub("", e).strip()[:200]}
    rows = {"pre": [], "after": []}
    for k, rel in enumerate(picked):
        rows["pre"].append(hook(event(k, rel, "PreToolUse")))
        editor.edit(rel)
        rows["after"].append(hook(event(k, rel, "PostToolUse")))
    def agg(rs):
        p = lambda key: round(statistics.median(r[key] for r in rs), 2)
        return {"n": len(rs), "wall_p50": p("wall_ms"), "build_p50": p("build_ms"), "reading_p50": p("reading_ms"),
                "mean_calls": round(statistics.mean(r["calls"] for r in rs), 2),
                "ratio_build_p50_over_wall_p50": round(p("build_ms") / p("wall_ms"), 3),
                "ratio_reading": round(p("reading_ms") / p("wall_ms"), 3),
                "median_of_paired_ratio": round(statistics.median(r["build_ms"] / r["wall_ms"] for r in rs), 3)}
    json.dump({"repo": repo_src, "ext": ext, "candidates": len(candidates), "pre": agg(rows["pre"]),
               "after": agg(rows["after"]), "rows": rows}, open(out, "w"), indent=1)
    print(json.dumps({"pre": agg(rows["pre"]), "after": agg(rows["after"])}, indent=1))
finally:
    shutil.rmtree(ws, ignore_errors=True)

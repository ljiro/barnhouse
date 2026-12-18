"""41e-C2 timing driver. Usage: python3 -I -B drive.py HARNESS BEFORE AFTER OUT_DIR WORK (django SRC | terraform SRC | synthetic)

Uses scale-benchmark.py's own functions unchanged (exec of its source without the final main() call):
git(), run(), measure(), spread(), summary(), cloned_repo(), synthetic_repo(), peak_rss().
One workspace per repository, indexed once with BEFORE; both binaries then search the same workspace in the
order before, after, after, before, so every arm sees the same index stat state.
"""
import json, os, shutil, statistics, sys, tempfile

harness, before, after, out_dir, work, kind = sys.argv[1:7]
src = sys.argv[7] if len(sys.argv) > 7 else None
text = open(harness).read()
assert text.rstrip().endswith("\nmain()")
text = text.rstrip()[: -len("main()")]
ns = {"__name__": "scale_benchmark", "__file__": os.path.abspath(harness)}
exec(compile(text, harness, "exec"), ns)

ns["EDIT_EXT"] = {"django": ".py", "terraform": ".go"}.get(kind)
ws = os.path.realpath(tempfile.mkdtemp(prefix=f"c2-{kind}-", dir=work))
repo = os.path.join(ws, ns["REPO_ID"])
synthetic = kind == "synthetic"
if synthetic:
    ns["synthetic_repo"](10000)(repo)
else:
    ns["cloned_repo"](os.path.abspath(src))(repo)
result, sources, candidates = ns["measure"](before, ws, repo)
picked = ns["spread"](candidates, 30)
words = [ns["symbol"](int(os.path.basename(p)[1:7])) if synthetic else
         os.path.basename(p).split(".")[0] or "main" for p in picked]
ARMS = [("before1", before), ("after1", after), ("after2", after), ("before2", before)]


def one_arm(binary):
    times, sizes = [], []
    for w in words:
        t, out, _ = ns["run"](binary, ws, "search", w, "--json")
        times.append(t)
        sizes.append(len(out))
    r = ns["summary"](times)
    r["per_word_ms"] = [round(t * 1000, 1) for t in times]
    r["result_bytes_total"] = sum(sizes)
    return r


def racy_count():
    # entries Git re-compares: count `git status` refresh work via trace2 perf (read only, no index write)
    import subprocess
    env = dict(ns["ENV"], GIT_OPTIONAL_LOCKS="0", GIT_TRACE2_PERF=os.path.join(work, "trace.txt"))
    open(env["GIT_TRACE2_PERF"], "w").close()
    subprocess.run(["git", "-c", "core.fsmonitor=false", "status", "--porcelain=v2", "--branch", "-z",
                    "--untracked-files=normal"], cwd=repo, env=env, capture_output=True)
    lines = [l.strip() for l in open(env["GIT_TRACE2_PERF"]) if "region_leave" in l and "label:refresh" in l]
    return lines


def condition(name):
    cond = {"refresh_region_seconds": racy_count(), "arms": {}}
    for label, binary in ARMS:
        cond["arms"][label] = one_arm(binary)
        print(f"{kind} {name} {label}: p50 {cond['arms'][label]['p50_ms']} ms", file=sys.stderr, flush=True)
    cond["rss_search_bytes"] = {
        "before": [ns["peak_rss"](before, ws, "search", words[0], "--json") for _ in range(5)],
        "after": [ns["peak_rss"](after, ws, "search", words[0], "--json") for _ in range(5)]}
    return cond


out = {"kind": kind, "tracked_files": result["tracked_files"], "words": words,
       "binaries": {"before": before, "after": after}, "conditions": {}}
os.makedirs(out_dir, exist_ok=True)
path = os.path.join(out_dir, f"{kind}.json")


def save():
    with open(path, "w") as f:
        json.dump(out, f, indent=2)
        f.write("\n")


out["conditions"]["stale"] = condition("stale")
save()
if not synthetic:
    ns["git"](repo, "status", "--short")  # one plain `git status` (may rewrite the index stat data)
    out["conditions"]["refreshed"] = condition("refreshed")
    save()
shutil.rmtree(ws, ignore_errors=True)
print(json.dumps({k: {a: v["arms"][a]["p50_ms"] for a in v["arms"]} for k, v in out["conditions"].items()}))

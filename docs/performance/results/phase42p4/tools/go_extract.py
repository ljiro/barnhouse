import json, sys

G = sys.argv[1]
files = [("terraform .go run1", f"{G}/terraform-go-run1.json"),
         ("terraform .go run2", f"{G}/terraform-go-run2.json"),
         ("django .py run1 (diagnostic)", f"{G}/django-py-run1.json")]
rows = []
for name, f in files:
    d = json.load(open(f))
    h = d["repository"]["hooks"]
    prof = {p["label"]: p for p in h["after_edit_profile"]}
    ae = h["after_edit"]["p50_ms"]
    bg = prof["build_graph"]["p50_ms"]
    gm = prof.get("graph.go_modules", {}).get("p50_ms")
    gr = prof.get("graph.resolve", {}).get("p50_ms")
    rfi = prof.get("graph.read_files_imports", {}).get("p50_ms")
    rf = prof.get("refresh", {}).get("p50_ms")
    im = prof.get("impact.total", {}).get("p50_ms")
    cnt = h.get("after_edit_profile_counts", {})
    print(f"== {name}  file={f.rsplit('/',1)[1]}  head={d['repository']['head'][:10]}  binary_sha={d['binary_sha256'][:16]}")
    print(f"   after_edit p50 = {ae} ms  p95 = {h['after_edit']['p95_ms']}  with_output = {h['after_edit']['with_output']}  stderr_count = {h['stderr_count']}")
    print(f"   build_graph p50 = {bg} ms (depth {prof['build_graph']['depth']})")
    print(f"   graph.go_modules p50 = {gm} ms ; graph.resolve p50 = {gr} ms (sum {round((gm or 0)+(gr or 0),2)})")
    print(f"   graph.read_files_imports p50 = {rfi} ms ; refresh p50 = {rf} ms ; impact.total p50 = {im} ms")
    print(f"   COUNT graph.resolve_edges (mean per run) = {cnt}")
    share = bg / ae * 100
    print(f"   build_graph share of hook p50 = {bg} / {ae} = {share:.1f}%")
    rows.append((name, share))
print()
for name, share in rows:
    if share >= 30:
        band = ">=30%: the architect writes a separate Go task (likely the fan-out clones)"
    elif share >= 20:
        band = "20-30%: escalate with the numbers"
    else:
        band = "<20%: record and close"
    print(f"Part 1 band for {name}: {share:.1f}% -> {band}")

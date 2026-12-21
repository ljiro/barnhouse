import json, statistics, sys, glob

D = sys.argv[1]
out = {}
for repo in ("django", "terraform"):
    rows = {"before": [], "after": []}
    for f in sorted(glob.glob(f"{D}/{repo}-*.json")):
        label = f.rsplit("-", 1)[1].split(".")[0]
        d = json.load(open(f))
        h = d["repository"]["hooks"]
        rows[label].append({
            "file": f.rsplit("/", 1)[1],
            "after_p50": h["after_edit"]["p50_ms"],
            "after_p95": h["after_edit"]["p95_ms"],
            "after_with_output": h["after_edit"]["with_output"],
            "pre_with_output": h["pre_edit"]["with_output"],
            "stderr_count": h["stderr_count"],
            "binary_sha": d["binary_sha256"][:16],
        })
    out[repo] = rows

    print(f"\n### {repo}")
    for label in ("before", "after"):
        for r in rows[label]:
            print(f"  {r['file']:28s} after p50={r['after_p50']:7.1f} p95={r['after_p95']:6.1f} "
                  f"after_with_output={r['after_with_output']} pre_with_output={r['pre_with_output']} "
                  f"stderr={r['stderr_count']} sha={r['binary_sha']}")
    b = [r["after_p50"] for r in rows["before"]]
    a = [r["after_p50"] for r in rows["after"]]
    mb, ma = statistics.mean(b), statistics.mean(a)
    sb = max(b) - min(b)
    print(f"  BEFORE p50s={b} mean mB={mb:.2f} S_B={sb:.2f}")
    print(f"  AFTER  p50s={a} mean mA={ma:.2f} S_A={max(a)-min(a):.2f}")
    for lab, vals, m in (("BEFORE", b, mb), ("AFTER", a, ma)):
        med = statistics.median(vals)
        rng = (max(vals) - min(vals)) / med * 100
        print(f"  gate {lab}: range {max(vals)-min(vals):.2f} ms = {rng:.1f}% of median {med:.2f} -> {'TRIPS (invalid)' if rng > 20 else 'ok'}")
    wo_b = {r["after_with_output"] for r in rows["before"]} | {r["pre_with_output"] for r in rows["before"]}
    wo_a = {r["after_with_output"] for r in rows["after"]} | {r["pre_with_output"] for r in rows["after"]}
    allwo = [r["after_with_output"] for r in rows["before"] + rows["after"]] + [r["pre_with_output"] for r in rows["before"] + rows["after"]]
    print(f"  with_output values (after & pre, all 6 runs): {sorted(set(allwo))}  -> {'equal' if len(set(allwo)) == 1 else 'MISMATCH (invalid)'}")
    se = [r["stderr_count"] for r in rows["before"] + rows["after"]]
    print(f"  stderr_count all runs: {sorted(set(se))} -> {'0 (ok)' if set(se) == {0} else 'NONZERO (invalid)'}")
    diff = mb - ma
    print(f"  arithmetic: mB - mA = {diff:.2f} ms ({diff/mb*100:.2f}% of mB)")
    if repo == "django":
        thr = max(sb, 1.2, 0.05 * mb)
        print(f"  ARM A keep threshold max(S_B={sb:.2f}, 1.2, 5%*mB={0.05*mb:.2f}) = {thr:.2f}; keep if mB-mA > thr: {diff > thr}")
        print(f"  ARM A escalation band: 3.3%*mB={0.033*mb:.2f} <= diff < 5%*mB={0.05*mb:.2f}: {0.033*mb <= diff < 0.05*mb}")
    else:
        thr = max(sb, 0.02 * mb)
        print(f"  ARM B fails iff mA-mB > max(S_B={sb:.2f}, 2%*mB={0.02*mb:.2f}) = {thr:.2f}: mA-mB={-diff:.2f} -> {'FAILS' if -diff > thr else 'does not fail'}")

json.dump(out, open(f"{D}/summary-arms-ab.json", "w"), indent=2)

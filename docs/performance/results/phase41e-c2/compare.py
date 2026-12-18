"""Apply the 41e-C2 decision rule to out/*.json. Usage: python3 -I -B compare.py OUT_DIR"""
import json, statistics, sys

d = sys.argv[1]
rows, verdicts = [], {}
for kind in ("django", "terraform", "synthetic"):
    o = json.load(open(f"{d}/{kind}.json"))
    for cond, c in o["conditions"].items():
        a = {k: v["p50_ms"] for k, v in c["arms"].items()}
        b = (a["before1"] + a["before2"]) / 2
        f = (a["after1"] + a["after2"]) / 2
        sb, sa = abs(a["before1"] - a["before2"]), abs(a["after1"] - a["after2"])
        delta = b - f
        pct = delta / b * 100
        if kind == "synthetic":
            ok = (f - b) <= max(sb, sa, 0.02 * b)
            rule = "no regression" if ok else "REGRESSED"
        else:
            ok = pct >= 20 and delta > max(sb, sa)
            rule = "pass" if ok else "fail"
        verdicts[(kind, cond)] = ok
        rss = c["rss_search_bytes"]
        rows.append((kind, cond, a, b, f, sb, sa, delta, pct, rule,
                     statistics.median(rss["before"]) / 1e6, statistics.median(rss["after"]) / 1e6))
print("| repo | condition | before1 | after1 | after2 | before2 | before mean | after mean | spread b / a | change | rule | RSS before / after (MB) |")
print("|---|---|---|---|---|---|---|---|---|---|---|---|")
for k, c, a, b, f, sb, sa, dl, p, r, rb, ra in rows:
    print(f"| {k} | {c} | {a['before1']} | {a['after1']} | {a['after2']} | {a['before2']} | {b:.1f} | {f:.1f} | {sb:.1f} / {sa:.1f} | {-dl:+.1f} ms ({-p:+.1f}%) | {r} | {rb:.1f} / {ra:.1f} |")
print()
print("KEEP" if all(verdicts.values()) else "NO GAIN (at least one rule part failed)", verdicts)

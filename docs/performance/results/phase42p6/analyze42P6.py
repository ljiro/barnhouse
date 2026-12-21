#!/usr/bin/env python3 -I
# 42P6 analysis (clerk): per-run tables, per-arm means, A0 spread, decision rule.
# Usage: python3 -I -B analyze42P6.py <sweep_dir> [CN_KIB]
import glob
import json
import os
import re
import sys

SWEEP = sys.argv[1]
CN_KIB = sys.argv[2] if len(sys.argv) > 2 else None
ARMS = ["A0", "C4", "C8", "C16", "N"] + (["CN"] if CN_KIB else [])
LABEL = {"A0": "A0 default", "C4": "C4 4096 KiB", "C8": "C8 8192 KiB", "C16": "C16 16384 KiB",
         "N": "N synchronous=NORMAL", "CN": f"CN {CN_KIB} KiB + NORMAL" if CN_KIB else "CN"}

# metric -> (json path under the workload, scale, higher_is_worse=True, group)
# path prefix for 100k is "sizes.100000."; for Django it is "repository."
M100 = [
    ("cold_index_s", "sizes.100000.cold_index_s", 1, "rule-cold"),
    ("cold_rss_MB", "sizes.100000.cold_index_rss_bytes", 1e-6, "rule-rss"),
    ("noop_index_s", "sizes.100000.noop_index_s", 1, "other"),
    ("noop_rss_MB", "sizes.100000.rss_bytes.noop_index", 1e-6, "rule-rss"),
    ("search_clean_p50", "sizes.100000.clean.search.p50_ms", 1, "other"),
    ("search_dirty_p50", "sizes.100000.dirty.search.p50_ms", 1, "other"),
    ("ctx_clean_p50", "sizes.100000.clean.context_compile.p50_ms", 1, "other"),
    ("ctx_dirty_p50", "sizes.100000.dirty.context_compile.p50_ms", 1, "other"),
    ("pre_edit_p50", "sizes.100000.hooks.pre_edit.p50_ms", 1, "other"),
    ("after_edit_p50", "sizes.100000.hooks.after_edit.p50_ms", 1, "rule-hook"),
    ("after_commit_first_p50", "sizes.100000.after_commit.first_search.p50_ms", 1, "other"),
    ("rss_search_MB", "sizes.100000.rss_bytes.search", 1e-6, "other"),
    ("rss_ctx_MB", "sizes.100000.rss_bytes.context_compile", 1e-6, "other"),
]
MDJ = [
    ("cold_index_s", "repository.cold_index_s", 1, "other"),
    ("cold_rss_MB", "repository.cold_index_rss_bytes", 1e-6, "other"),
    ("noop_index_s", "repository.noop_index_s", 1, "other"),
    ("noop_rss_MB", "repository.rss_bytes.noop_index", 1e-6, "other"),
    ("search_clean_p50", "repository.clean.search.p50_ms", 1, "other"),
    ("search_dirty_p50", "repository.dirty.search.p50_ms", 1, "other"),
    ("ctx_clean_p50", "repository.clean.context_compile.p50_ms", 1, "other"),
    ("ctx_dirty_p50", "repository.dirty.context_compile.p50_ms", 1, "other"),
    ("pre_edit_p50", "repository.hooks.pre_edit.p50_ms", 1, "other"),
    ("after_edit_p50", "repository.hooks.after_edit.p50_ms", 1, "rule-hook"),
    ("after_commit_first_p50", "repository.after_commit.first_search.p50_ms", 1, "other"),
    ("rss_search_MB", "repository.rss_bytes.search", 1e-6, "other"),
    ("rss_ctx_MB", "repository.rss_bytes.context_compile", 1e-6, "other"),
]


def get(d, path):
    for k in path.split("."):
        d = d[k]
    return d


def collect():
    """{arm: {run: {'100k': json, 'dj': json}}}"""
    out = {}
    for f in sorted(glob.glob(os.path.join(SWEEP, "r*-*-*.json"))):
        m = re.match(r"r(\d+)-([A-Z0-9]+)-(100k|django)\.json$", os.path.basename(f))
        if not m:
            continue
        run, arm, kind = int(m.group(1)), m.group(2), m.group(3)
        key = "100k" if kind == "100k" else "dj"
        out.setdefault(arm, {}).setdefault(run, {})[key] = json.load(open(f))
    return out


def values(data, arm, metrics, workload):
    """{metric: [per-run values in run order]} for an arm."""
    res = {name: [] for name, *_ in metrics}
    runs = data.get(arm, {})
    for run in sorted(runs):
        if workload not in runs[run]:
            continue
        j = runs[run][workload]
        for name, path, scale, _ in metrics:
            res[name].append((run, get(j, path) * scale))
    return res


def mean(xs):
    return sum(xs) / len(xs) if xs else float("nan")


def main():
    data = collect()
    report = []
    summary = {"arms": {}, "verdicts": {}}
    for wl, metrics, title in (("100k", M100, "100,000-file synthetic (scale-benchmark --sizes 100000)"),
                               ("dj", MDJ, "Django after-edit (--repo django --edit-ext .py --samples 90)")):
        vals = {a: values(data, a, metrics, wl) for a in ARMS if a in data}
        report.append(f"\n## {title}\n")
        report.append("Per-run values (run number in brackets), then arm mean. Spread = max-min over the A0 runs; "
                      "A0 spread % = spread / A0 mean.\n")
        hdr = "| metric | " + " | ".join(LABEL[a] for a in ARMS if a in vals) + " | A0 spread % |"
        report.append(hdr)
        report.append("|" + "---|" * (2 + len([a for a in ARMS if a in vals])))
        means = {}
        for name, _, _, grp in metrics:
            cells = []
            for a in ARMS:
                if a not in vals:
                    continue
                pr = vals[a][name]
                means.setdefault(name, {})[a] = mean([v for _, v in pr])
                cells.append(f"{mean([v for _, v in pr]):.3f} [" + ", ".join(f"r{r}:{v:.3f}" for r, v in pr) + "]")
            a0 = [v for _, v in vals.get("A0", {}).get(name, [])]
            spread_pct = (max(a0) - min(a0)) / mean(a0) * 100 if len(a0) > 1 else float("nan")
            report.append(f"| {name} | " + " | ".join(cells) + f" | {spread_pct:.1f} |")
        summary.setdefault("means", {})[wl] = means
        summary.setdefault("a0_spread_pct", {})[wl] = {
            n: ((max(v for _, v in vals["A0"][n]) - min(v for _, v in vals["A0"][n])) / mean([v for _, v in vals["A0"][n]]) * 100)
            for n, *_ in metrics if "A0" in vals and len(vals["A0"][n]) > 1}

    # ---- decision rule ------------------------------------------------------
    def pct(new, base):
        return (new - base) / base * 100

    lines = ["\n## Arithmetic against thresholds (means of the arm's runs; A0 = all A0 runs)\n"]
    a0m = summary["means"]
    gate = []
    for wl in ("100k", "dj"):
        for name, s in summary["a0_spread_pct"].get(wl, {}).items():
            if s > 20:
                gate.append(f"{wl}:{name} A0 spread {s:.1f}% > 20%")
    lines.append("A0 validity gate (20% spread on each metric, protocol item 6): " +
                 ("TRIPPED: " + "; ".join(gate) if gate else "passed for all metrics"))

    def base(wl, name):
        return a0m[wl][name]["A0"]

    def near(v, thr, higher_good):
        # within 1.5x of the threshold (ratio of values)
        return thr / 1.5 <= v <= thr * 1.5

    for a in ARMS:
        if a == "A0" or a not in a0m["100k"].get("cold_index_s", {}):
            continue
        lines.append(f"\n### {LABEL[a]}\n")
        # cache rule (applies to cache arms only)
        if a in ("C4", "C8", "C16", "CN"):
            cold_impr = (base("100k", "cold_index_s") - a0m["100k"]["cold_index_s"][a]) / base("100k", "cold_index_s") * 100
            rss_n = pct(a0m["100k"]["noop_rss_MB"][a], base("100k", "noop_rss_MB"))
            rss_c = pct(a0m["100k"]["cold_rss_MB"][a], base("100k", "cold_rss_MB"))
            lines.append(f"- cold index improvement (100k): {cold_impr:+.1f}% (need >= 8%)"
                         f"{' NEAR' if near(cold_impr, 8, True) else ''}")
            lines.append(f"- no-op index RSS growth (100k): {rss_n:+.1f}% (need <= 10%)"
                         f"{' NEAR' if near(rss_n, 10, False) else ''}")
            lines.append(f"- cold RSS growth (100k): {rss_c:+.1f}% (need <= 10%)"
                         f"{' NEAR' if near(rss_c, 10, False) else ''}")
            worse = []
            for wl in ("100k", "dj"):
                for name, _, _, grp in (M100 if wl == "100k" else MDJ):
                    if name in ("cold_index_s", "noop_rss_MB", "cold_rss_MB"):
                        continue
                    b = base(wl, name)
                    arm_v = a0m[wl][name][a]
                    s_abs = summary["a0_spread_pct"].get(wl, {}).get(name, 0.0) / 100 * b
                    if arm_v - b > s_abs + 0.02 * b:
                        worse.append(f"{wl}:{name} {pct(arm_v, b):+.1f}%")
            lines.append("- other metrics worse beyond A0 spread + 2%: " + ("; ".join(worse) if worse else "none"))
            ok = cold_impr >= 8 and rss_n <= 10 and rss_c <= 10 and not worse
            lines.append(f"- verdict by rule: {'ADOPT (rule met)' if ok else 'REJECT (rule not met)'}"
                         + ("  [NEAR-THRESHOLD on a metric above]" if any([
                             near(cold_impr, 8, True), near(rss_n, 10, False), near(rss_c, 10, False)]) and ok is False else ""))
            summary["verdicts"][a] = "ADOPT" if ok else "REJECT"
        if a in ("N", "CN"):
            h100 = pct(a0m["100k"]["after_edit_p50"][a], base("100k", "after_edit_p50"))
            hdj = pct(a0m["dj"]["after_edit_p50"][a], base("dj", "after_edit_p50"))
            lines.append(f"- after-edit p50 change: 100k {h100:+.1f}%, Django {hdj:+.1f}% (need <= -5% at 100k or Django)"
                         f"{' NEAR' if near(-h100, 5, True) or near(-hdj, 5, True) else ''}")
            worse = []
            for wl in ("100k", "dj"):
                for name, _, _, grp in (M100 if wl == "100k" else MDJ):
                    b = base(wl, name)
                    arm_v = a0m[wl][name][a]
                    s_abs = summary["a0_spread_pct"].get(wl, {}).get(name, 0.0) / 100 * b
                    if arm_v - b > s_abs + 0.02 * b:
                        worse.append(f"{wl}:{name} {pct(arm_v, b):+.1f}%")
            lines.append("- 'nothing gets worse' (beyond spread + 2%): " + ("; ".join(worse) if worse else "none"))
            hook_ok = h100 <= -5 or hdj <= -5
            if hook_ok and not worse:
                v = "NEEDS-USER (hook threshold met, nothing worse; durability trade-off is the user's call)"
            elif hook_ok:
                v = "REJECT (hook met but something worse)"
            else:
                v = "REJECT (hook threshold not met)"
            lines.append(f"- verdict by rule: {v}")
            summary["verdicts"][a] = v

    report.extend(lines)
    print("\n".join(report))
    with open(os.path.join(SWEEP, "analysis-summary.json"), "w") as fh:
        json.dump(summary, fh, indent=1, default=str)


if __name__ == "__main__":
    main()

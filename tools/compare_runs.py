#!/usr/bin/env python3
"""Per-test before/after comparison of two benchmark result sets (shard CSVs from tools/benchmark.py).

Usage: compare_runs.py --before 'dirA/**/shard_*.csv' --after 'dirB/**/shard_*.csv' [--markdown out.md]
Prints totals (valid, n, WA, utilization, max time, peak memory), W/T/L and every changed test.
"""

import argparse
import csv
import glob
import sys


def load(pattern: str) -> dict:
    rows = {}
    for p in glob.glob(pattern, recursive=True):
        with open(p, newline="", encoding="utf-8") as fp:
            for r in csv.DictReader(fp):
                rows[r["file"]] = r
    return rows


def summary(rows: dict, names) -> dict:
    rs = [rows[n] for n in names]
    ok = [r for r in rs if r["valid"] in ("True", "true", "1")]
    mem = [float(r["peak_mb"]) for r in rs if r.get("peak_mb")]
    return {
        "valid": f"{len(ok)}/{len(rs)}",
        "n": sum(int(r["n"]) for r in ok),
        "wa": sum(float(r["waste_area"]) for r in rs),
        "util": sum(float(r["utilization"]) for r in rs) / max(len(rs), 1),
        "tmax": max((float(r["elapsed_sec"]) for r in rs), default=0.0),
        "mem": f"{max(mem):.0f}" if mem else "-",
    }


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--before", required=True)
    ap.add_argument("--after", required=True)
    ap.add_argument("--markdown", default=None)
    a = ap.parse_args()
    b, c = load(a.before), load(a.after)
    names = sorted(set(b) & set(c))
    if not names:
        print("no common tests", file=sys.stderr)
        return 1
    sb, sc = summary(b, names), summary(c, names)
    w = t = l = 0
    changed = []
    for n in names:
        d = int(c[n]["n"]) - int(b[n]["n"])
        w, t, l = w + (d > 0), t + (d == 0), l + (d < 0)
        if d or c[n]["valid"] != b[n]["valid"]:
            changed.append((n, b[n], c[n], d))
    lines = [
        f"| Run | Valid | Total n | Total WA (mm²) | Mean util | Max time (s) | Max peak mem (MB) |",
        "|---|---:|---:|---:|---:|---:|---:|",
    ]
    for label, s in (("before", sb), ("after", sc)):
        lines.append(
            f"| {label} | {s['valid']} | {s['n']:,} | {s['wa']:,.0f} | {s['util']*100:.2f}% | {s['tmax']:.2f} | {s['mem']} |"
        )
    lines += ["", f"Tests: {len(names)} | W/T/L (n): {w}/{t}/{l} | Δn = {sc['n'] - sb['n']:+,}", ""]
    if changed:
        lines += ["| Test | n before | n after | Δ | util before | util after | time after | mem after |",
                  "|---|---:|---:|---:|---:|---:|---:|---:|"]
        for n, rb, rc, d in changed:
            lines.append(
                f"| {n} | {rb['n']} | {rc['n']} | {d:+d} | {float(rb['utilization'])*100:.2f}% | "
                f"{float(rc['utilization'])*100:.2f}% | {float(rc['elapsed_sec']):.1f} | {rc.get('peak_mb', '-')} |"
            )
    text = "\n".join(lines)
    print(text)
    if a.markdown:
        with open(a.markdown, "w", encoding="utf-8") as fp:
            fp.write(text + "\n")
    return 0


if __name__ == "__main__":
    sys.exit(main())

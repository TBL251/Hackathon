#!/usr/bin/env python3
"""Solve rate of Stage 2 `n + 1` levels versus the best seed's overhang past the sheet.

Reads solver trace logs (`FABRIC_NEST_TRACE=1`, CI artifacts `*.trace.log`), pairs each
`[trace] seed_vars n=… cand0_mx=…` with the `[trace] level n=… solved=…` outcome, and reports
the solve rate by overhang in % of L and in set lengths (`overhang × n`).

Usage:
  python tools/seed_gap.py --traces <dir> [<dir> ...] [--inputs train holdout] [--csv out.csv]
"""
import argparse
import collections
import glob
import json
import os
import re

RX_SEED = re.compile(r"\[trace\] seed_vars n=(\d+) .*?cand0_mx=([\d.]+|NaN)")
RX_LVL = re.compile(r"\[trace\] level n=(\d+) epoch=\d+ solved=(true|false).*?winner=(\S+)")


def overhang_rows(trace_dirs, input_dirs):
    inputs = {}
    for d in input_dirs:
        for f in glob.glob(os.path.join(d, "*.json")):
            inputs[os.path.basename(f)] = f
    rows, seen = [], set()
    for root in trace_dirs:
        for tf in sorted(glob.glob(os.path.join(root, "**", "*.trace.log"), recursive=True)):
            name = os.path.basename(tf).replace(".trace.log", ".json")
            if name in seen or name not in inputs:
                continue
            seen.add(name)
            length = json.load(open(inputs[name], encoding="utf-8"))["L"]
            seeds, solved, winner = {}, collections.defaultdict(bool), {}
            for line in open(tf, encoding="utf-8", errors="replace"):
                m = RX_SEED.search(line)
                if m and m.group(2) != "NaN":
                    seeds.setdefault(int(m.group(1)), float(m.group(2)))
                m = RX_LVL.search(line)
                if m and m.group(2) == "true":
                    solved[int(m.group(1))] = True
                    winner[int(m.group(1))] = m.group(3)
            for n, mx in seeds.items():
                ov = mx / length - 1.0
                rows.append(dict(file=name, n=n, cand0_mx=mx, L=length, overhang=ov, sets=ov * n,
                                 solved=solved[n], winner=winner.get(n, "-")))
    return rows, len(seen)


def table(rows, key, bins, fmt):
    print(f"{'bin':>14} {'levels':>7} {'solved':>7} {'rate':>6}")
    for lo, hi in bins:
        sel = [r for r in rows if lo < r[key] <= hi]
        s = sum(r["solved"] for r in sel)
        print(f"{fmt(lo, hi):>14} {len(sel):7} {s:7} {(s / len(sel) if sel else 0):6.0%}")


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--traces", nargs="+", required=True)
    ap.add_argument("--inputs", nargs="+", default=["train", "holdout"])
    ap.add_argument("--csv")
    a = ap.parse_args()
    rows, n_files = overhang_rows(a.traces, a.inputs)
    print(f"files with traces: {n_files}, levels with a seed: {len(rows)}")
    print("\nby overhang, % of L")
    table(rows, "overhang", [(-9, 0), (0, .005), (.005, .01), (.01, .015), (.015, .02), (.02, .03), (.03, .05), (.05, 9)],
          lambda lo, hi: "<=0 (fits)" if lo < -1 else f">{lo:.0%}" if hi > 1 else f"{lo:.1%}..{hi:.1%}")
    print("\nby overhang, set lengths (overhang x n)")
    table(rows, "sets", [(-99, 0), (0, .1), (.1, .2), (.2, .3), (.3, .5), (.5, .8), (.8, 1.2), (1.2, 99)],
          lambda lo, hi: "<=0 (fits)" if lo < -1 else f">{lo}" if hi > 50 else f"{lo}..{hi}")
    print("\nwinners of solved levels:", dict(collections.Counter(r["winner"] for r in rows if r["solved"]).most_common()))
    if a.csv:
        with open(a.csv, "w", encoding="utf-8", newline="") as fh:
            fh.write("file,n,cand0_mx,L,overhang,sets,solved,winner\n")
            for r in sorted(rows, key=lambda r: (r["file"], r["n"])):
                fh.write(f"{r['file']},{r['n']},{r['cand0_mx']:.1f},{r['L']},{r['overhang']:.5f},{r['sets']:.4f},"
                         f"{r['solved']},{r['winner']}\n")


if __name__ == "__main__":
    main()

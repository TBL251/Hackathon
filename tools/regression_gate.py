#!/usr/bin/env python3
"""Per-stratum non-regression gate against tools/oracle_baseline.csv.

Reads benchmark CSVs (columns: file, valid, n, ...) produced by tools/benchmark.py, compares each test's `n`
with a reference column of the baseline (default `v9_n`) and prints Win/Tie/Loss and net delta per stratum.
Exits 1 when any invalid result is found, when a stratum listed in --strict-strata has a negative net delta,
or (with --require-total-nonneg) when the overall net delta is negative.
"""

import argparse
import csv
import glob
import sys
from collections import OrderedDict
from pathlib import Path

STRATA = ["low75", "mid75_80", "mid80_85", "pcs650", "dense85"]


def load_results(pattern: str) -> dict:
    out = {}
    for path in sorted(glob.glob(pattern)):
        with open(path, newline="", encoding="utf-8") as fp:
            for r in csv.DictReader(fp):
                out[r["file"]] = r
    return out


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--csv-glob", required=True)
    ap.add_argument("--baseline", type=Path, default=Path("tools/oracle_baseline.csv"))
    ap.add_argument("--ref", default="v9_n", help="baseline column to compare against (v7_n, v9_n, v10_n, oracle_n)")
    ap.add_argument(
        "--ref-csv",
        type=Path,
        default=None,
        help="optional CSV (file + --ref column) with same-runner reference values; tests missing from it are skipped",
    )
    ap.add_argument("--strict-strata", default="", help="comma list of strata whose net delta must be >= 0")
    ap.add_argument("--require-total-nonneg", action="store_true")
    ap.add_argument("--markdown", type=Path, default=None, help="optional markdown output path")
    args = ap.parse_args()

    base = {}
    with args.baseline.open(newline="", encoding="utf-8") as fp:
        for r in csv.DictReader(fp):
            base[r["file"]] = r
    ref_vals = None
    if args.ref_csv:
        with args.ref_csv.open(newline="", encoding="utf-8") as fp:
            ref_vals = {r["file"]: r[args.ref] for r in csv.DictReader(fp) if r.get(args.ref)}
    res = load_results(args.csv_glob)
    if not res:
        print(f"no result rows matched {args.csv_glob}", file=sys.stderr)
        return 1

    stats = OrderedDict((s, {"tests": 0, "win": 0, "tie": 0, "loss": 0, "delta": 0, "ref": 0, "cur": 0}) for s in STRATA)
    total = {"tests": 0, "win": 0, "tie": 0, "loss": 0, "delta": 0, "ref": 0, "cur": 0}
    invalid = []
    losses = []
    for fn, r in sorted(res.items()):
        if fn not in base:
            continue
        b = base[fn]
        if ref_vals is not None and fn not in ref_vals:
            continue
        if r.get("valid") not in ("True", "true", "1"):
            invalid.append(fn)
        cur = int(r["n"]) if r.get("valid") in ("True", "true", "1") else 0
        raw = ref_vals.get(fn) if ref_vals is not None else b.get(args.ref)
        if not raw:
            continue
        ref = int(raw)
        d = cur - ref
        for bucket in (stats[b["strat"]], total):
            bucket["tests"] += 1
            bucket["ref"] += ref
            bucket["cur"] += cur
            bucket["delta"] += d
            bucket["win" if d > 0 else "loss" if d < 0 else "tie"] += 1
        if d < 0:
            losses.append((d, fn, b["strat"], ref, cur))

    lines = [
        f"## Regression gate vs `{args.ref}` ({total['tests']} tests)",
        "",
        "| Stratum | Tests | Ref | Current | dn | W / T / L |",
        "|---|---:|---:|---:|---:|---:|",
    ]
    for s, v in list(stats.items()) + [("TOTAL", total)]:
        if v["tests"] == 0:
            continue
        lines.append(f"| `{s}` | {v['tests']} | {v['ref']} | {v['cur']} | {v['delta']:+d} | {v['win']} / {v['tie']} / {v['loss']} |")
    if losses:
        lines += ["", "Losses:", ""]
        for d, fn, s, ref, cur in sorted(losses)[:40]:
            lines.append(f"- `{fn}` ({s}): {ref} -> {cur} ({d:+d})")
    if invalid:
        lines += ["", f"INVALID results: {', '.join(invalid)}"]
    text = "\n".join(lines)
    print(text)
    if args.markdown:
        args.markdown.write_text(text + "\n", encoding="utf-8")

    failed = bool(invalid)
    for s in [x for x in args.strict_strata.split(",") if x]:
        if stats.get(s, {}).get("tests", 0) and stats[s]["delta"] < 0:
            print(f"GATE FAIL: stratum {s} net delta {stats[s]['delta']:+d} < 0", file=sys.stderr)
            failed = True
    if args.require_total_nonneg and total["delta"] < 0:
        print(f"GATE FAIL: total net delta {total['delta']:+d} < 0", file=sys.stderr)
        failed = True
    return 1 if failed else 0


if __name__ == "__main__":
    raise SystemExit(main())

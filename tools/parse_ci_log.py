#!/usr/bin/env python3
"""Turns a GitHub Actions benchmark log into the bench CSV used by stat_gate.py.

Get the log with:  gh run view <run_id> --log > raw.txt
Then:              python tools/parse_ci_log.py raw.txt bench/<dir>/<subset>_<sha>_r<k>.csv

Only lines of the `Benchmark (...)` shard jobs are read (the quick-verify stress lines are skipped).
Output columns: file,valid,n,waste_area,utilization,elapsed_sec,peak_mb
(valid = True/False, utilization as a fraction with 4 decimals). A file seen twice keeps its last line.
"""
import csv
import re
import sys

RX = re.compile(r"\] ([\w.-]+\.json): (OK|FAIL) \| n=(\d+) \| WA=([\d.]+) \| util=([\d.]+)% \| ([\d.]+)s(?: \| (\d+) MB)?")


def parse_lines(lines):
    rows = {}
    for line in lines:
        if not line.startswith("Benchmark ("):
            continue
        m = RX.search(line)
        if m:
            f, ok, n, wa, util, t, mb = m.groups()
            rows[f] = [f, "True" if ok == "OK" else "False", n, wa, f"{float(util) / 100:.4f}", t, mb or ""]
    return [rows[k] for k in sorted(rows)]


def self_check():
    sample = [
        "Benchmark (strat120) Shard 1/20\tRun\t2026-12-20T00:00:00Z [3/6] set_000000.json: OK | n=32 | WA=1.50 | util=83.64% | 105.01s | 180 MB",
        "Build, Unit Tests, Networkless Run & 52 Stress Suite\tRun\tx [1/52] stress_00.json: OK | n=468 | WA=1.0 | util=90.76% | 3.01s | 64 MB",
        "Benchmark (strat120) Shard 2/20\tRun\tx [1/6] set_000001.json: FAIL | n=0 | WA=9000000.00 | util=0.00% | 0.50s",
    ]
    got = parse_lines(sample)
    assert got == [
        ["set_000000.json", "True", "32", "1.50", "0.8364", "105.01", "180"],
        ["set_000001.json", "False", "0", "9000000.00", "0.0000", "0.50", ""],
    ], got


def main():
    if len(sys.argv) == 2 and sys.argv[1] == "--self-check":
        self_check()
        print("ok")
        return
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    with open(sys.argv[1], encoding="utf-8", errors="replace") as fh:
        rows = parse_lines(fh)
    with open(sys.argv[2], "w", newline="") as fh:
        w = csv.writer(fh)
        w.writerow(["file", "valid", "n", "waste_area", "utilization", "elapsed_sec", "peak_mb"])
        w.writerows(rows)
    print(f"{sys.argv[2]}: {len(rows)} files")


if __name__ == "__main__":
    main()

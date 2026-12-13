#!/usr/bin/env python3
"""Builds tools/oracle_baseline.csv: per-test n of V7, v7v9 (V9 full) and V10 plus stratum labels.

Strata (used by `floor_report.py --select strat120` and `regression_gate.py`):
  dense85  : u7 >= 0.85
  pcs650   : pcs7 > 650 (and u7 < 0.85)
  low75    : u7 < 0.75
  mid75_80 : 0.75 <= u7 < 0.80
  mid80_85 : 0.80 <= u7 < 0.85
where pcs7 = v7_n * pieces_per_set and u7 = v7_n * set_area / (L * W).
"""

import argparse
import csv
import json
import math
from pathlib import Path


def poly_area(verts) -> float:
    m = len(verts)
    return 0.5 * abs(
        sum(verts[i][0] * verts[(i + 1) % m][1] - verts[(i + 1) % m][0] * verts[i][1] for i in range(m))
    )


def count_sets(sol_path: Path) -> int:
    d = json.loads(sol_path.read_text(encoding="utf-8"))
    return len({p["set_id"] for p in d.get("placements", [])})


def stratum(u7: float, pcs7: int) -> str:
    if u7 >= 0.85:
        return "dense85"
    if pcs7 > 650:
        return "pcs650"
    if u7 < 0.75:
        return "low75"
    if u7 < 0.80:
        return "mid75_80"
    return "mid80_85"


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--train-dir", type=Path, default=Path("train"))
    ap.add_argument("--v7-json", type=Path, required=True)
    ap.add_argument("--v9-json", type=Path, required=True)
    ap.add_argument("--v10-json", type=Path, required=True)
    ap.add_argument("--out", type=Path, default=Path("tools/oracle_baseline.csv"))
    args = ap.parse_args()

    rows = []
    for prob in sorted(args.train_dir.glob("set_*.json")):
        d = json.loads(prob.read_text(encoding="utf-8"))
        lw = float(d["L"]) * float(d["W"])
        pps = sum(int(p["quantity"]) for p in d["pieces"])
        set_area = sum(
            int(p["quantity"])
            * (math.pi * float(p["radius"]) ** 2 if "radius" in p else poly_area(p["vertices"]))
            for p in d["pieces"]
        )
        v7 = count_sets(args.v7_json / prob.name)
        v9 = count_sets(args.v9_json / prob.name)
        v10 = count_sets(args.v10_json / prob.name)
        u7 = v7 * set_area / lw
        pcs7 = v7 * pps
        rows.append(
            {
                "file": prob.name,
                "types": len(d["pieces"]),
                "pieces_per_set": pps,
                "set_area": f"{set_area:.4f}",
                "v7_n": v7,
                "v9_n": v9,
                "v10_n": v10,
                "oracle_n": max(v7, v9, v10),
                "pcs7": pcs7,
                "u7": f"{u7:.6f}",
                "strat": stratum(u7, pcs7),
            }
        )

    with args.out.open("w", newline="", encoding="utf-8") as fp:
        w = csv.DictWriter(fp, fieldnames=list(rows[0].keys()))
        w.writeheader()
        w.writerows(rows)
    tot = {k: sum(int(r[k]) for r in rows) for k in ("v7_n", "v9_n", "v10_n", "oracle_n")}
    print(f"wrote {len(rows)} rows -> {args.out} | totals {tot}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())

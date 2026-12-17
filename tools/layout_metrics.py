#!/usr/bin/env python3
"""Geometric layout-defect metrics (plan_v13_5 M-E), exact on polygons (shapely), not on a pixel grid.

Per solution file:
  drop_last25        density of the first 75% of [0, used_max_x] minus density of the last 25%   (S1)
  min_window         lowest density among 20 equal windows over [0, used_max_x]                     (S2)
  edge_band_drop     density of the middle band minus the worse of the two 40 mm edge bands          (S3)
  max_edge_gap       median (over x in [0, 0.8 used_max_x]) empty run from the worse edge, in mm      (S3)
  bounded_void_r_max largest inscribed radius of a void inside the core not open to the right, in mm (S4)
  frontier_void_sets free area open to the right frontier inside [0, used_max_x], in set areas        (S6)
  arc_hstack_rate    share of long curved pieces whose chord (longest hull edge) is horizontal      (S0)

Usage: layout_metrics.py --input-dir train --sol-dir output_web/v13.4/v10_full_results/json --csv out.csv
"""
import argparse
import csv
import json
import math
import os
import statistics
import sys
from multiprocessing import Pool
from pathlib import Path

import shapely
from shapely.geometry import LineString, Point, Polygon, box
from shapely.ops import unary_union
from shapely.strtree import STRtree

GAP = 1.0
K = 20
EDGE = 40.0


def _arc_specs(prob):
    """Piece ids that are long curved arcs: solidity < 0.5, aspect >= 2, length >= 180 mm."""
    out = set()
    for p in prob["pieces"]:
        if "vertices" not in p:
            continue
        g = Polygon(p["vertices"])
        hull = g.convex_hull
        mrr = g.minimum_rotated_rectangle
        xs, ys = mrr.exterior.coords.xy
        e1 = math.dist((xs[0], ys[0]), (xs[1], ys[1]))
        e2 = math.dist((xs[1], ys[1]), (xs[2], ys[2]))
        long_e, short_e = max(e1, e2), max(min(e1, e2), 1e-9)
        if hull.area > 0 and g.area / hull.area < 0.5 and long_e / short_e >= 2.0 and long_e >= 180.0:
            out.add(p["id"])
    return out


def _chord_is_horizontal(poly):
    c = list(poly.convex_hull.exterior.coords)
    a, b = max(zip(c, c[1:]), key=lambda e: math.dist(*e))
    ang = abs(math.degrees(math.atan2(b[1] - a[1], b[0] - a[0]))) % 180.0
    return min(ang, 180.0 - ang) < 45.0


def metrics(args):
    sol_path, prob_path = args
    prob = json.loads(Path(prob_path).read_text(encoding="utf-8"))
    sol = json.loads(Path(sol_path).read_text(encoding="utf-8"))["placements"]
    L, W = float(prob["L"]), float(prob["W"])
    radius = {p["id"]: p["radius"] for p in prob["pieces"] if "radius" in p}
    set_area = sum(
        p["quantity"] * (math.pi * p["radius"] ** 2 if "radius" in p else Polygon(p["vertices"]).area)
        for p in prob["pieces"]
    )
    geoms = [
        Polygon(pl["vertices"]) if "vertices" in pl else Point(pl["center"]).buffer(radius[pl["piece_id"]], 64)
        for pl in sol
    ]
    row = {"file": Path(sol_path).name, "pieces": len(geoms)}
    if not geoms:
        return row
    umx = max(g.bounds[2] for g in geoms)
    tree = STRtree(geoms)

    def dens(b):
        return sum(geoms[i].intersection(b).area for i in tree.query(b)) / b.area

    step = umx / K
    prof = [dens(box(k * step, 0, (k + 1) * step, W)) for k in range(K)]
    row["drop_last25"] = round(sum(prof[:15]) / 15 - sum(prof[15:]) / 5, 4)
    row["min_window"] = round(min(prof), 4)
    row["min_window_k"] = prof.index(min(prof))
    mid = dens(box(0, EDGE, umx, W - EDGE))
    row["edge_band_drop"] = round(mid - min(dens(box(0, 0, umx, EDGE)), dens(box(0, W - EDGE, umx, W))), 4)

    bot, top = [], []
    for i in range(int(0.8 * umx / 10.0)):
        x = 5.0 + 10.0 * i
        line = LineString([(x, 0.0), (x, W)])
        lo, hi = W, 0.0
        for j in tree.query(line):
            seg = geoms[j].intersection(line)
            if not seg.is_empty:
                lo, hi = min(lo, seg.bounds[1]), max(hi, seg.bounds[3])
        bot.append(lo)
        top.append(W - hi)
    # Median per edge, then the worse edge: a corridor running along one edge, not scattered per-x gaps.
    row["max_edge_gap"] = round(max(statistics.median(bot), statistics.median(top)), 1) if bot else 0.0

    free = box(0, 0, umx, W).difference(unary_union([g.buffer(GAP, quad_segs=2) for g in geoms]))
    r_max, frontier = 0.0, 0.0
    for h in getattr(free, "geoms", [free]):
        if h.is_empty or h.area < 1.0:
            continue
        if h.bounds[2] >= umx - 1e-6:
            frontier += h.area
        elif h.area >= 100.0:
            r_max = max(r_max, shapely.maximum_inscribed_circle(h, tolerance=0.5).length)
    row["bounded_void_r_max"] = round(r_max + GAP, 1) if r_max > 0 else 0.0  # body-region radius -> free space
    row["frontier_void_sets"] = round(frontier / set_area, 3) if set_area > 0 else 0.0

    arcs = _arc_specs(prob)
    arc_polys = [g for g, pl in zip(geoms, sol) if pl["piece_id"] in arcs]
    row["arc_pieces"] = len(arc_polys)
    row["arc_hstack_rate"] = round(sum(map(_chord_is_horizontal, arc_polys)) / len(arc_polys), 3) if arc_polys else ""
    return row


def main():
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("--input-dir", type=Path, required=True)
    ap.add_argument("--sol-dir", type=Path, required=True)
    ap.add_argument("--csv", type=Path, required=True)
    ap.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) - 1))
    a = ap.parse_args()
    rows = compute(a.input_dir, a.sol_dir, a.jobs)
    if not rows:
        sys.exit("no matching solution/input pairs")
    keys = list(dict.fromkeys(k for r in rows for k in r))
    with a.csv.open("w", newline="") as fp:
        w = csv.DictWriter(fp, fieldnames=keys)
        w.writeheader()
        w.writerows(rows)
    for line in summary_lines(rows):
        print(line)


def compute(input_dir: Path, sol_dir: Path, jobs: int) -> list[dict]:
    pairs = [(str(s), str(input_dir / s.name)) for s in sorted(sol_dir.glob("*.json")) if (input_dir / s.name).exists()]
    if not pairs:
        return []
    with Pool(jobs) as pool:
        return pool.map(metrics, pairs, chunksize=4)


def summary_lines(rows: list[dict]) -> list[str]:
    rows = [r for r in rows if "drop_last25" in r]
    if not rows:
        return ["no measurable layouts"]

    def med(k):
        return statistics.median(float(r[k]) for r in rows)

    arc_rows = [r for r in rows if r.get("arc_hstack_rate") != ""]
    out = [
        f"files={len(rows)} | drop_last25 mean={statistics.mean(r['drop_last25'] for r in rows):.4f} "
        f"(>=0.10: {sum(r['drop_last25'] >= 0.10 for r in rows)}) | min_window in last 25%: "
        f"{sum(r['min_window_k'] >= 15 for r in rows)} | min_window<0.60: {sum(r['min_window'] < 0.60 for r in rows)}",
        f"edge_band_drop median={med('edge_band_drop'):.4f} | max_edge_gap>=30mm: "
        f"{sum(r['max_edge_gap'] >= 30 for r in rows)} | void R median={med('bounded_void_r_max'):.1f} mm "
        f"(>=50: {sum(r['bounded_void_r_max'] >= 50 for r in rows)}) | frontier_void_sets>=1: "
        f"{sum(r['frontier_void_sets'] >= 1 for r in rows)}",
    ]
    if arc_rows:
        out.append(f"arc files={len(arc_rows)} | arc_hstack_rate mean={statistics.mean(r['arc_hstack_rate'] for r in arc_rows):.3f} "
                   f"| H_stack-majority files={sum(r['arc_hstack_rate'] > 0.5 for r in arc_rows)}")
    return out


if __name__ == "__main__":
    main()

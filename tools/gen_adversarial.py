#!/usr/bin/env python3
"""Generate adversarial / edge-case tests (hidden-test simulation) in adversarial_tests/.

Every case stays inside the contest limits (L=6000, W=1500, <= 30 types, <= 40 pieces/set, 3..256 CCW
simple vertices, integer radii) and is checked with the stress-suite validator. Targets what stress_tests/
does not: extreme set counts (memory/time), slivers, exact-fit boundaries, dense collinear/micro-edge
noise, spirals and 256-vertex-heavy sets.
"""

import math
import random
import json
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from gen_stress_tests import L, W, ensure_ccw_positive, rect, star_poly, comb_poly, validate_problem  # noqa: E402


def spiral(turns: float, r0: float, gap: float, thick: float, m: int):
    """Thick Archimedean spiral strip as one simple polygon (m vertices total)."""
    half = m // 2
    outer, inner = [], []
    for i in range(half):
        t = turns * 2 * math.pi * i / (half - 1)
        r = r0 + gap * t / (2 * math.pi)
        outer.append((math.cos(t) * (r + thick), math.sin(t) * (r + thick)))
        inner.append((math.cos(t) * r, math.sin(t) * r))
    return ensure_ccw_positive(outer + inner[::-1])


def collinear_rect(w: float, h: float, per_edge: int):
    pts = []
    for (x0, y0), (x1, y1) in [((0, 0), (w, 0)), ((w, 0), (w, h)), ((w, h), (0, h)), ((0, h), (0, 0))]:
        for k in range(per_edge):
            pts.append((x0 + (x1 - x0) * k / per_edge, y0 + (y1 - y0) * k / per_edge))
    return ensure_ccw_positive(pts)


def micro_edge_blob(r: float, m: int, seed: int):
    """Near-circle with alternating normal and 1e-5 mm edges (noisy digitised outline)."""
    rng = random.Random(seed)
    pts = []
    for i in range(m // 2):
        t = 2 * math.pi * i / (m // 2)
        rr = r * (1 + 0.04 * rng.uniform(-1, 1))
        x, y = math.cos(t) * rr, math.sin(t) * rr
        pts.append((x, y))
        pts.append((x + 1e-5 * -math.sin(t), y + 1e-5 * math.cos(t)))
    return ensure_ccw_positive(pts)


def random_star(seed: int, k: int, r_out: float, r_in_frac: float):
    rng = random.Random(seed)
    pts = []
    for i in range(2 * k):
        t = math.pi * i / k + rng.uniform(-0.15, 0.15) * math.pi / k
        r = r_out * rng.uniform(0.8, 1.0) if i % 2 == 0 else r_out * r_in_frac * rng.uniform(0.7, 1.0)
        pts.append((math.cos(t) * r, math.sin(t) * r))
    return ensure_ccw_positive(pts)


def build_cases():
    c = []
    # Extreme set counts: memory / time / output-size pressure (hundreds of thousands of pieces).
    c.append(("00_micro_squares_3mm_x40", [{"id": "SQ3", "quantity": 40, "vertices": rect(3, 3)}]))
    c.append(("01_micro_circles_r1_x40", [{"id": "C1", "quantity": 40, "radius": 1}]))
    c.append(("02_micro_triangles_mixed", [
        {"id": "T2", "quantity": 30, "vertices": ensure_ccw_positive([(0, 0), (2, 0), (0, 2)])},
        {"id": "R8", "quantity": 10, "vertices": rect(8, 5)},
    ]))
    c.append(("03_one_micro_piece", [{"id": "P1", "quantity": 1, "vertices": rect(1, 1)}]))
    # Slivers and exact-fit boundaries.
    c.append(("04_full_length_slivers_5998x2", [{"id": "S", "quantity": 1, "vertices": rect(5998, 2)}]))
    c.append(("05_width_slivers_1498x3_x10", [{"id": "S", "quantity": 10, "vertices": rect(1498, 3)}]))
    c.append(("06_exact_full_sheet_6000x1500", [{"id": "F", "quantity": 1, "vertices": rect(6000, 1500)}]))
    c.append(("07_full_sheet_plus_one_tiny_n0", [
        {"id": "F", "quantity": 1, "vertices": rect(6000, 1500)},
        {"id": "T", "quantity": 1, "vertices": rect(1, 1)},
    ]))
    c.append(("08_two_halves_7495_exact_gap", [{"id": "H", "quantity": 2, "vertices": rect(5999, 749.5)}]))
    c.append(("09_diagonal_only_needle_6150x4", [{"id": "N", "quantity": 1, "vertices": rect(6150, 4)}]))
    c.append(("10_circle_r750_x2_exact_width", [{"id": "C", "quantity": 2, "radius": 750}]))
    # Hard geometry.
    c.append(("11_single_giant_comb_n1", [{"id": "COMB", "quantity": 1, "vertices": comb_poly(5900, 1400, 60, 20)}]))
    c.append(("12_spiral_256v_x4", [{"id": "SP", "quantity": 4, "vertices": spiral(3.0, 30, 45, 12, 256)}]))
    c.append(("13_collinear_dense_rects", [
        {"id": "CR1", "quantity": 6, "vertices": collinear_rect(400, 300, 64)},
        {"id": "CR2", "quantity": 6, "vertices": collinear_rect(250, 120, 40)},
    ]))
    c.append(("14_micro_edge_noisy_blobs", [
        {"id": "B1", "quantity": 4, "vertices": micro_edge_blob(140, 256, 1)},
        {"id": "B2", "quantity": 4, "vertices": micro_edge_blob(90, 200, 2)},
    ]))
    c.append(("15_30_types_40_random_stars", [
        {"id": f"ST{i:02d}", "quantity": 2 if i < 10 else 1,
         "vertices": random_star(100 + i, 5 + i % 7, 60 + 7 * i, 0.35 + 0.02 * (i % 10))}
        for i in range(30)
    ]))
    c.append(("16_heavy_256v_x40", [
        {"id": f"G{i}", "quantity": 10, "vertices": star_poly(128, 90 + 10 * i, 70 + 10 * i, 3.0 * i)}
        for i in range(4)
    ]))
    c.append(("17_huge_plus_micro_mix", [
        {"id": "BIG", "quantity": 1, "vertices": rect(4500, 900)},
        {"id": "DOT", "quantity": 39, "radius": 6},
    ]))
    c.append(("18_long_thin_mix_with_circles", [
        {"id": "ROD", "quantity": 4, "vertices": rect(2900, 18)},
        {"id": "C", "quantity": 8, "radius": 12},
    ]))
    c.append(("19_extreme_aspect_triangles", [
        {"id": "TA", "quantity": 6, "vertices": ensure_ccw_positive([(0, 0), (1400, 0), (0, 9)])},
        {"id": "TB", "quantity": 6, "vertices": ensure_ccw_positive([(0, 0), (900, 0), (450, 30)])},
    ]))
    return c


def main():
    out = Path(__file__).resolve().parent.parent / "adversarial_tests"
    out.mkdir(parents=True, exist_ok=True)
    cases = build_cases()
    for name, pieces in cases:
        prob = {"L": L, "W": W, "pieces": pieces}
        validate_problem(prob, name)
        (out / f"adv_{name}.json").write_text(json.dumps(prob, separators=(",", ":")), encoding="utf-8")
    print(f"Generated and validated {len(cases)} adversarial tests in {out}")


if __name__ == "__main__":
    main()

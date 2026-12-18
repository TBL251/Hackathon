#!/usr/bin/env python3
"""Generate the 40-file `exam_edge_tests/` suite (plan v13.6 B3).

Covers the exam limits that `train/` does not reach (30 types / 40 pieces / 256 vertices / circles),
on the exam sheet 6000 x 1500, g = 1. Deterministic (fixed seed), validated with
`gen_stress_tests.validate_problem`. Groups, 10 files each:
  A  20-30 piece types, 30-40 pieces per set, concave polygons
  B  polygons with 128-256 vertices
  C  concave polygons + circles (radius 5-180 mm)
  D  garment-like: nested L / U / C, crosses, thin strips (aspect 1:15)
"""

import json
import math
import random
from pathlib import Path

from gen_stress_tests import (
    L,
    W,
    ensure_ccw_positive,
    l_shape,
    rect,
    rotate_pts,
    signed_area,
    star_poly,
    t_shape,
    u_shape,
    validate_problem,
    wavy_gear,
)

MAX_DIM = 1400.0  # every piece fits the 1500 mm width in any orientation
MAX_SET_FRACTION = 0.6  # at least one set fits the sheet by area


def radial_poly(rng: random.Random, n: int, r: float, jitter: float):
    """Star-shaped (hence simple) polygon: one jittered angle per sector, radius in [r*(1-jitter), r]."""
    angs = [(k + rng.uniform(0, 0.8)) * 2 * math.pi / n for k in range(n)]
    return ensure_ccw_positive([(math.cos(a) * r * rng.uniform(1 - jitter, 1), math.sin(a) * r * rng.uniform(1 - jitter, 1)) for a in angs])


def cross_shape(w: float, t: float):
    a, b = 0.5 * (w - t), 0.5 * (w + t)
    return ensure_ccw_positive(
        [(a, 0), (b, 0), (b, a), (w, a), (w, b), (b, b), (b, w), (a, w), (a, b), (0, b), (0, a), (a, a)]
    )


def concave(rng: random.Random, s: float):
    k = rng.randrange(5)
    if k == 0:
        return l_shape(s, s * rng.uniform(0.6, 1.4), s * rng.uniform(0.2, 0.4))
    if k == 1:
        return u_shape(s, s * rng.uniform(0.5, 1.2), s * rng.uniform(0.15, 0.3))
    if k == 2:
        return t_shape(s, s * rng.uniform(0.6, 1.2), s * rng.uniform(0.25, 0.4), s * rng.uniform(0.2, 0.35))
    if k == 3:
        return star_poly(rng.randint(4, 8), 0.5 * s, 0.5 * s * rng.uniform(0.45, 0.75), rng.uniform(0, 30))
    return radial_poly(rng, rng.randint(8, 40), 0.5 * s, 0.45)


def split_qty(rng: random.Random, types: int, total: int):
    q = [1] * types
    for _ in range(total - types):
        q[rng.randrange(types)] += 1
    return q


def poly_area(p):
    return math.pi * p["radius"] ** 2 if "radius" in p else signed_area(p["vertices"])


def group_a(rng, i):
    types = rng.randint(20, 30)
    total = rng.randint(max(30, types), 40)
    q = split_qty(rng, types, total)
    return [
        {"id": f"A{k}", "quantity": q[k], "vertices": concave(rng, rng.uniform(60, 320)) if rng.random() < 0.7 else rect(rng.uniform(40, 400), rng.uniform(40, 300))}
        for k in range(types)
    ]


def group_b(rng, i):
    types = rng.randint(6, 12)
    q = split_qty(rng, types, rng.randint(max(10, types), 30))
    out = []
    for k in range(types):
        n = rng.randint(128, 256)
        r = rng.uniform(60, 330)
        if rng.random() < 0.5:
            v = wavy_gear(n, r, r * rng.uniform(0.05, 0.25), rng.randint(3, 12))
        else:
            v = radial_poly(rng, n, r, 0.3)
        out.append({"id": f"B{k}", "quantity": q[k], "vertices": v})
    return out


def group_c(rng, i):
    types = rng.randint(8, 16)
    q = split_qty(rng, types, rng.randint(max(12, types), 36))
    out = []
    for k in range(types):
        if k % 2 == 0:
            out.append({"id": f"C{k}", "quantity": q[k], "radius": rng.randint(5, 180)})
        else:
            out.append({"id": f"P{k}", "quantity": q[k], "vertices": concave(rng, rng.uniform(80, 380))})
    return out


def group_d(rng, i):
    types = rng.randint(8, 16)
    q = split_qty(rng, types, rng.randint(max(12, types), 36))
    out = []
    for k in range(types):
        kind = k % 5
        s = rng.uniform(150, 600)
        if kind == 0:
            v = l_shape(s, s * rng.uniform(1.0, 2.0), s * rng.uniform(0.15, 0.3))
        elif kind == 1:
            v = u_shape(s, s * rng.uniform(0.8, 1.6), s * rng.uniform(0.12, 0.25))
        elif kind == 2:  # C = U opening sideways
            v = rotate_pts(u_shape(s, s * rng.uniform(0.8, 1.4), s * rng.uniform(0.12, 0.25)), 90)
        elif kind == 3:
            v = cross_shape(s, s * rng.uniform(0.2, 0.4))
        else:  # thin strip, aspect 1:15
            t = rng.uniform(25, 90)
            v = rect(15 * t, t)
        out.append({"id": f"D{k}", "quantity": q[k], "vertices": v})
    return out


def fits(pieces) -> bool:
    try:
        validate_problem({"L": L, "W": W, "pieces": pieces}, "candidate")
    except AssertionError:
        return False
    for p in pieces:
        if "radius" in p:
            if 2 * p["radius"] > MAX_DIM:
                return False
            continue
        xs = [x for x, _ in p["vertices"]]
        ys = [y for _, y in p["vertices"]]
        if max(max(xs) - min(xs), max(ys) - min(ys)) > MAX_DIM:
            return False
    return sum(poly_area(p) * p["quantity"] for p in pieces) <= MAX_SET_FRACTION * L * W


def build_all():
    out = []
    for tag, fn in (("A_types", group_a), ("B_hiverts", group_b), ("C_circles", group_c), ("D_garment", group_d)):
        rng = random.Random(f"exam_edge_{tag}")
        for i in range(10):
            pieces = fn(rng, i)
            while not fits(pieces):
                pieces = fn(rng, i)
            out.append((f"edge_{tag}_{i:02d}", pieces))
    return out


def main():
    root = Path(__file__).resolve().parent.parent
    out_dir = root / "exam_edge_tests"
    out_dir.mkdir(parents=True, exist_ok=True)
    cases = build_all()
    assert len(cases) == 40
    for name, pieces in cases:
        prob = {"L": L, "W": W, "pieces": pieces}
        validate_problem(prob, name)
        tq = sum(p["quantity"] for p in pieces)
        if name.startswith("edge_A"):
            assert 20 <= len(pieces) <= 30 and 30 <= tq <= 40, name
        if name.startswith("edge_B"):
            assert all(128 <= len(p["vertices"]) <= 256 for p in pieces), name
        (out_dir / f"{name}.json").write_text(json.dumps(prob, separators=(",", ":")), encoding="utf-8")
    print(f"Generated and validated {len(cases)} exam-edge tests in {out_dir}")


if __name__ == "__main__":
    main()

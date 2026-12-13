#!/usr/bin/env python3
"""Deterministic generator for 150 unseen hidden-distribution holdout tests (`holdout/`).

Strictly enforces all official IT Hackathon 2026 input guarantees:
- Arbitrary integer L, W (not hardcoded to 6000 x 1500)
- Simple CCW polygons (3..256 vertices, max 6 decimals, positive area, no self-intersection)
- Integer circle radii >= 1
- Pure rigid SO(2) initial rotations (never mirrored) + valid scale/remix transforms
"""

import argparse
import json
import math
import random
from pathlib import Path


def r6(v: float) -> float:
    val = round(float(v), 6)
    return 0.0 if val == 0.0 else val


def signed_area(pts) -> float:
    n = len(pts)
    s = 0.0
    for i in range(n):
        x1, y1 = pts[i]
        x2, y2 = pts[(i + 1) % n]
        s += x1 * y2 - x2 * y1
    return 0.5 * s


def seg_intersect(a1, a2, b1, b2) -> bool:
    def cross(o, a, b):
        return (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])

    def on_seg(p, a, b):
        return (
            min(a[0], b[0]) - 1e-9 <= p[0] <= max(a[0], b[0]) + 1e-9
            and min(a[1], b[1]) - 1e-9 <= p[1] <= max(a[1], b[1]) + 1e-9
            and abs(cross(a, b, p)) <= 1e-8
        )

    o1 = cross(a1, a2, b1)
    o2 = cross(a1, a2, b2)
    o3 = cross(b1, b2, a1)
    o4 = cross(b1, b2, a2)
    if ((o1 > 1e-9 and o2 < -1e-9) or (o1 < -1e-9 and o2 > 1e-9)) and (
        (o3 > 1e-9 and o4 < -1e-9) or (o3 < -1e-9 and o4 > 1e-9)
    ):
        return True
    return on_seg(b1, a1, a2) or on_seg(b2, a1, a2) or on_seg(a1, b1, b2) or on_seg(a2, b1, b2)


def clean_and_normalize_ccw(pts):
    min_x = min(p[0] for p in pts)
    min_y = min(p[1] for p in pts)
    shifted = [[r6(x - min_x), r6(y - min_y)] for x, y in pts]
    dedup = []
    for p in shifted:
        if not dedup or math.hypot(p[0] - dedup[-1][0], p[1] - dedup[-1][1]) > 1e-4:
            dedup.append(p)
    if len(dedup) >= 2 and math.hypot(dedup[0][0] - dedup[-1][0], dedup[0][1] - dedup[-1][1]) <= 1e-4:
        dedup.pop()
    if len(dedup) < 3:
        return None
    if signed_area(dedup) < 0:
        dedup.reverse()
    if signed_area(dedup) <= 1.0:
        return None
    return dedup


def transform_poly_so2(verts, scale_x: float, scale_y: float, rot_deg: float):
    assert scale_x > 0 and scale_y > 0, "positive scales preserve orientation without mirroring"
    rad = math.radians(rot_deg)
    c, s = math.cos(rad), math.sin(rad)
    pts = []
    for x, y in verts:
        sx, sy = x * scale_x, y * scale_y
        pts.append((c * sx - s * sy, s * sx + c * sy))
    return clean_and_normalize_ccw(pts)


def is_simple_polygon(vs) -> bool:
    m = len(vs)
    if m < 3 or m > 256 or signed_area(vs) <= 1.0:
        return False
    for i in range(m):
        a1, a2 = vs[i], vs[(i + 1) % m]
        if math.hypot(a2[0] - a1[0], a2[1] - a1[1]) <= 1e-5:
            return False
        for j in range(i + 2, m):
            if i == 0 and j == m - 1:
                continue
            b1, b2 = vs[j], vs[(j + 1) % m]
            if seg_intersect(a1, a2, b1, b2):
                return False
    return True


def fits_in_sheet_some_angle(piece: dict, length: int, width: int) -> bool:
    if "radius" in piece:
        d = 2 * piece["radius"]
        return d <= length and d <= width
    vs = piece["vertices"]
    for deg in range(0, 180, 10):
        rad = math.radians(deg)
        c, s = math.cos(rad), math.sin(rad)
        xs = [c * x - s * y for x, y in vs]
        ys = [s * x + c * y for x, y in vs]
        if (max(xs) - min(xs)) <= length - 2.0 and (max(ys) - min(ys)) <= width - 2.0:
            return True
    return False


def validate_holdout_problem(prob: dict, name: str):
    length, width = prob["L"], prob["W"]
    assert isinstance(length, int) and isinstance(width, int) and length >= 500 and width >= 300, name
    pcs = prob["pieces"]
    assert 1 <= len(pcs) <= 30, f"{name}: types={len(pcs)}"
    tot_q = sum(p["quantity"] for p in pcs)
    assert 1 <= tot_q <= 40, f"{name}: total_q={tot_q}"
    ids = set()
    for p in pcs:
        assert p["id"] not in ids, f"{name}: dup id"
        ids.add(p["id"])
        assert isinstance(p["quantity"], int) and p["quantity"] >= 1, name
        assert fits_in_sheet_some_angle(p, length, width), f"{name}: piece {p['id']} too large for {length}x{width}"
        if "radius" in p:
            assert "vertices" not in p and isinstance(p["radius"], int) and p["radius"] >= 1, name
        else:
            assert is_simple_polygon(p["vertices"]), f"{name}: invalid polygon {p['id']}"


def synth_u_shape(w: float, h: float, t: float, rot_deg: float):
    raw = [(0, 0), (w, 0), (w, h), (w - t, h), (w - t, t), (t, t), (t, h), (0, h)]
    return transform_poly_so2(raw, 1.0, 1.0, rot_deg)


def synth_hourglass(w: float, h: float, waist_frac: float, rot_deg: float):
    inset = 0.5 * h * (1.0 - waist_frac)
    raw = [
        (0, 0), (w * 0.22, 0), (w * 0.50, inset), (w * 0.78, 0), (w, 0),
        (w, h), (w * 0.78, h), (w * 0.50, h - inset), (w * 0.22, h), (0, h),
    ]
    return transform_poly_so2(raw, 1.0, 1.0, rot_deg)


def generate_all(train_dir: Path, out_dir: Path, seed: int = 20261213):
    rng = random.Random(seed)
    train_files = sorted(train_dir.glob("set_*.json"))
    if len(train_files) < 100:
        raise RuntimeError(f"expected train/ dataset at {train_dir}")

    # Sample pool of real polygon specs across spaced train files
    donor_sets = [json.loads(train_files[i].read_text(encoding="utf-8")) for i in range(3, len(train_files), 7)]
    all_polys = []
    for ds in donor_sets:
        for p in ds["pieces"]:
            if "vertices" in p:
                a = abs(signed_area(p["vertices"]))
                all_polys.append((a, p["vertices"]))

    large_pool = [v for a, v in all_polys if a >= 32_000.0]
    med_pool = [v for a, v in all_polys if 7_000.0 <= a < 32_000.0]
    small_pool = [v for a, v in all_polys if a < 7_000.0]

    sheet_dims = [
        (4500, 1100), (5000, 1200), (4200, 1350), (3600, 1500), (6000, 1800),
        (7200, 1650), (8000, 2000), (5400, 2100), (9000, 1450), (6800, 1300),
        (3200, 1600), (7600, 1550),
    ]

    def pick_rotated_poly(pool, sx: float, sy: float, L: int, W: int):
        for _ in range(40):
            vs = rng.choice(pool)
            ang = rng.uniform(0.0, 360.0)
            cand = transform_poly_so2(vs, sx, sy, ang)
            if cand and is_simple_polygon(cand) and fits_in_sheet_some_angle({"vertices": cand}, L, W):
                return cand
        return None

    cases = []

    # Group 1 (000..034): 35 varied L x W sheets with remixed + randomly pre-rotated garment contours
    for idx in range(35):
        L, W = sheet_dims[idx % len(sheet_dims)]
        donor = rng.choice(donor_sets)
        w_scale = min(1.0, (W / 1500.0) * 0.96)
        pcs = []
        for k, p in enumerate(donor["pieces"]):
            if "vertices" not in p:
                continue
            cand = transform_poly_so2(p["vertices"], w_scale, w_scale, rng.uniform(0.0, 360.0))
            if cand and is_simple_polygon(cand) and fits_in_sheet_some_angle({"vertices": cand}, L, W):
                pcs.append({"id": f"H{k:02d}", "quantity": int(p["quantity"]), "vertices": cand})
        if len(pcs) >= 4:
            cases.append((f"holdout_{idx:03d}_varied_lw", {"L": L, "W": W, "pieces": pcs}))

    # Group 2 (035..064): 30 anisotropically scaled garment contours near row-cliff aspect ratios
    for idx in range(35, 65):
        L, W = rng.choice([(5500, 1400), (6400, 1600), (4800, 1250), (7000, 1750), (6000, 1500)])
        n_types = rng.randint(6, 12)
        pcs = []
        rem_q = 36
        for t in range(n_types):
            pool = large_pool if t < n_types // 2 else (med_pool if t < (3 * n_types) // 4 else small_pool)
            sx = rng.uniform(0.76, 1.18) * min(1.05, W / 1500.0)
            sy = sx * rng.uniform(0.86, 1.14)
            cand = pick_rotated_poly(pool, sx, sy, L, W)
            if cand:
                q = rng.randint(1, min(4, max(1, rem_q - (n_types - t))))
                rem_q -= q
                pcs.append({"id": f"S{t:02d}", "quantity": q, "vertices": cand})
        cases.append((f"holdout_{idx:03d}_scaled_aniso", {"L": L, "W": W, "pieces": pcs}))

    # Group 3 (065..094): 30 low-n high-type sets (13..22 types, <= 38 pieces/set) across varied L x W
    for idx in range(65, 95):
        L, W = rng.choice([(4600, 1500), (5200, 1600), (6000, 1500), (5800, 1400), (4200, 1450)])
        n_types = rng.randint(13, 22)
        pcs = []
        rem_q = 38
        sc = min(1.0, (W / 1500.0) * 0.94)
        for t in range(n_types):
            pool = large_pool if t < (n_types * 3) // 5 else (med_pool if t < (n_types * 4) // 5 else small_pool)
            cand = pick_rotated_poly(pool, sc, sc, L, W)
            if cand:
                max_q = 2 if t < n_types // 2 else 3
                q = rng.randint(1, min(max_q, max(1, rem_q - (n_types - t))))
                rem_q -= q
                pcs.append({"id": f"M{t:02d}", "quantity": q, "vertices": cand})
        cases.append((f"holdout_{idx:03d}_low_n_many_types", {"L": L, "W": W, "pieces": pcs}))

    # Group 4 (095..124): 30 hybrid garment polygons + integer-radius circles (buttons, patches, round pockets)
    for idx in range(95, 125):
        L, W = rng.choice([(6000, 1500), (5000, 1300), (6600, 1700), (4400, 1200), (7500, 1500)])
        sc = min(1.0, (W / 1500.0) * 0.95)
        n_poly = rng.randint(4, 8)
        n_circ = rng.randint(2, 4)
        pcs = []
        rem_q = 36
        for t in range(n_poly):
            pool = large_pool if t < (n_poly + 1) // 2 else med_pool
            cand = pick_rotated_poly(pool, sc, sc, L, W)
            if cand:
                q = rng.randint(2, min(4, max(2, rem_q - (n_poly - t + n_circ * 2))))
                rem_q -= q
                pcs.append({"id": f"GP{t:02d}", "quantity": q, "vertices": cand})
        for c in range(n_circ):
            rad = rng.choice([8, 12, 18, 25, 36, 48, 65, 85, 110])
            if 2 * rad <= min(L, W) - 20 and rem_q >= (n_circ - c):
                q = rng.randint(1, min(5, max(1, rem_q - (n_circ - c - 1))))
                rem_q -= q
                pcs.append({"id": f"GC{c:02d}", "quantity": q, "radius": int(rad)})
        cases.append((f"holdout_{idx:03d}_garment_circles", {"L": L, "W": W, "pieces": pcs}))

    # Group 5 (125..149): 25 deep-concave hourglass + U-cavity + narrow strip co-tiling stress sets
    for idx in range(125, 150):
        L, W = rng.choice([(6000, 1500), (5400, 1350), (6800, 1700), (4800, 1600), (7200, 1440)])
        sc = W / 1500.0
        hg1 = synth_hourglass(440.0 * sc, 195.0 * sc, rng.uniform(0.46, 0.62), rng.uniform(0.0, 180.0))
        hg2 = synth_hourglass(390.0 * sc, 170.0 * sc, rng.uniform(0.48, 0.64), rng.uniform(0.0, 180.0))
        u1 = synth_u_shape(280.0 * sc, 230.0 * sc, 46.0 * sc, rng.uniform(0.0, 180.0))
        strip = transform_poly_so2(
            [(0, 0), (260.0 * sc, 0), (260.0 * sc, 34.0 * sc), (0, 34.0 * sc)],
            1.0,
            1.0,
            rng.uniform(0.0, 180.0),
        )
        pcs = [
            {"id": "HG_MAIN", "quantity": 3, "vertices": hg1},
            {"id": "HG_SEC", "quantity": 2, "vertices": hg2},
            {"id": "U_YOKE", "quantity": 2, "vertices": u1},
            {"id": "WAIST_BAR", "quantity": 4, "vertices": strip},
            {"id": "BTN_R", "quantity": 4, "radius": max(6, int(round(22 * sc)))},
        ]
        extra = pick_rotated_poly(small_pool, min(1.0, sc), min(1.0, sc), L, W)
        if extra:
            pcs.append({"id": "TAB_S", "quantity": 3, "vertices": extra})
        cases.append((f"holdout_{idx:03d}_concave_cotile", {"L": L, "W": W, "pieces": pcs}))

    assert len(cases) == 150, f"expected 150 holdout tests, got {len(cases)}"
    out_dir.mkdir(parents=True, exist_ok=True)
    for old in out_dir.glob("*.json"):
        old.unlink()

    for name, prob in cases:
        validate_holdout_problem(prob, name)
        (out_dir / f"{name}.json").write_text(json.dumps(prob, separators=(",", ":")), encoding="utf-8")

    print(f"Generated and validated {len(cases)} holdout tests in {out_dir}")


def main():
    root = Path(__file__).resolve().parent.parent
    ap = argparse.ArgumentParser(description="Generate 150 hidden-distribution holdout tests")
    ap.add_argument("--train-dir", type=Path, default=root / "train")
    ap.add_argument("--out-dir", type=Path, default=root / "holdout")
    ap.add_argument("--seed", type=int, default=20261213)
    args = ap.parse_args()
    generate_all(args.train_dir, args.out_dir, args.seed)


if __name__ == "__main__":
    main()

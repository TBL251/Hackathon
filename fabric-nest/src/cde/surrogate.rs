use crate::cde::{MAX_PART_VERTS, MAX_SURR_PARTS};
use crate::geom::decompose::decompose_outer_convex_polygons_for_nfp;
use crate::geom::distance::{point_in_polygon, point_segment_dist_sq};
use crate::geom::nfp::dilate_convex_ccw_outer;
use crate::geom::offset::convex_hull;
use crate::geom::{clean_collinear, polygon_signed_area, Vec2};

/// Compiled `f64` concave outer-enclosing convex cover around a piece's local pivot `(0, 0)`.
/// Guarantees:
/// 1. Every part is strictly CCW convex with `3..=MAX_PART_VERTS` vertices.
/// 2. `P_local (+) B(0, half_gap + CDE_FLOAT_PAD_MM) <= Union(parts)`.
/// 3. Concave pockets (waists, collars, L-shapes, curved 85v sleeves) remain open between parts
///    instead of falling back to a single bloated convex hull.
#[derive(Clone, Debug)]
pub struct ConcaveSurrogate {
    /// Undilated collinear-cleaned CCW local vertices around `(0, 0)` (exact polygon contour for Layer 4).
    pub raw_local: Vec<Vec2>,
    /// Outer-dilated, vertex-capped CCW convex parts (`1..=MAX_SURR_PARTS`, each `<= MAX_PART_VERTS` vertices).
    pub dilated_parts: Vec<Vec<Vec2>>,
    /// Exact radial clearance guaranteed per piece (`half_gap + CDE_FLOAT_PAD_MM`).
    pub expand_radius: f64,
}

impl ConcaveSurrogate {
    /// Compiles a simple polygon (already shifted relative to its pivot `(0, 0)`) into an audited
    /// concave outer-enclosing surrogate for cut gap `safe_gap` and sheet-scaled `float_pad`.
    pub fn compile_polygon(local_pts: &[Vec2], safe_gap: f64, float_pad: f64) -> Self {
        let expand_radius = 0.5 * safe_gap.max(0.0) + float_pad.max(0.0);
        let mut raw_local = clean_collinear(local_pts, 1e-9);
        if raw_local.len() < 3 {
            raw_local = local_pts.to_vec();
        }
        if polygon_signed_area(&raw_local) < 0.0 {
            raw_local.reverse();
        }

        // Decompose into outer-enclosing convex polygons; if budget remains in `MAX_SURR_PARTS`,
        // split high-vertex curved convex lobes across their balanced diagonal before tangent capping
        // so curved arcs stay tight instead of growing large tangent ears.
        let mut base_parts =
            decompose_outer_convex_polygons_for_nfp(&raw_local, MAX_SURR_PARTS, 14);
        split_high_vert_convex_lobes(&mut base_parts, MAX_SURR_PARTS, MAX_PART_VERTS);

        let mut dilated_parts = Vec::with_capacity(base_parts.len().max(1));
        for part in &base_parts {
            let mut ccw = part.clone();
            if polygon_signed_area(&ccw) < 0.0 {
                ccw.reverse();
            }
            let dilated = dilate_convex_ccw_outer(&ccw, expand_radius);
            let mut capped = outer_cap_convex_strict(&dilated, MAX_PART_VERTS);
            if polygon_signed_area(&capped) < 0.0 {
                capped.reverse();
            }
            if capped.len() >= 3 && is_ccw_convex_capped(&capped) {
                dilated_parts.push(capped);
            }
        }

        // Exact `f64` union-level self-audit at compile time: verify every original vertex and midpoint
        // lies inside `Union(dilated_parts)` with >= `expand_radius - 6e-4` clearance to the union exterior.
        let min_req = (expand_radius - 6e-4).max(0.0);
        if dilated_parts.is_empty()
            || !audit_union_cover_encloses(local_pts, &dilated_parts, min_req)
        {
            let mut hull = convex_hull(local_pts);
            if polygon_signed_area(&hull) < 0.0 {
                hull.reverse();
            }
            let dilated = dilate_convex_ccw_outer(&hull, expand_radius + 5e-4);
            let mut capped = outer_cap_convex_strict(&dilated, MAX_PART_VERTS);
            if polygon_signed_area(&capped) < 0.0 {
                capped.reverse();
            }
            dilated_parts.clear();
            dilated_parts.push(capped);
        }

        Self {
            raw_local,
            dilated_parts,
            expand_radius,
        }
    }
}

/// Splits convex parts with `> target_verts` vertices across their balanced chord `0 .. m/2` (0 area bloat!)
/// whenever `parts.len() < max_parts`.
fn split_high_vert_convex_lobes(
    parts: &mut Vec<Vec<Vec2>>,
    max_parts: usize,
    target_verts: usize,
) {
    while parts.len() < max_parts {
        let Some((idx, _)) = parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.len() > target_verts + 1)
            .max_by_key(|(_, p)| p.len())
        else {
            break;
        };
        let poly = parts.swap_remove(idx);
        let m = poly.len();
        let mid = m / 2;
        let mut p1 = Vec::with_capacity(mid + 1);
        p1.extend_from_slice(&poly[0..=mid]);
        let mut p2 = Vec::with_capacity(m - mid + 1);
        p2.extend_from_slice(&poly[mid..m]);
        p2.push(poly[0]);
        if p1.len() >= 3 && polygon_signed_area(&p1).abs() > 1e-9 {
            parts.push(p1);
        }
        if p2.len() >= 3 && polygon_signed_area(&p2).abs() > 1e-9 {
            parts.push(p2);
        }
    }
}

/// Uncapped strictly outer-enclosing convex vertex reducer (`C <= C_capped`, guaranteed `len <= max_verts`).
/// Unlike `outer_cap_convex_vertices` (which stops early at `4%` area delta and leaves `> 8` vertices),
/// by Pigeonhole Principle on exterior angles (`sum = 2*pi`, `m >= 5 => min adjacent pair <= 4*pi/5 < pi`),
/// at least one adjacent tangent intersection always converges until `len <= max_verts.max(4)`.
fn outer_cap_convex_strict(poly_ccw: &[Vec2], max_verts: usize) -> Vec<Vec2> {
    let cap = max_verts.max(4);
    let mut cur = clean_collinear(poly_ccw, 1e-9);
    if cur.len() < 3 {
        cur = poly_ccw.to_vec();
    }
    if polygon_signed_area(&cur) < 0.0 {
        cur.reverse();
    }
    if cur.len() <= cap {
        return cur;
    }

    while cur.len() > cap {
        let m = cur.len();
        let mut best: Option<(f64, usize, Vec2)> = None;
        for i in 0..m {
            let p0 = cur[(i + m - 1) % m];
            let p1 = cur[i];
            let p2 = cur[(i + 1) % m];
            let p3 = cur[(i + 2) % m];
            let r = p1 - p0;
            let s = p2 - p3;
            let rxs = r.cross(s);
            if rxs >= -1e-9 {
                continue;
            }
            let qp = p3 - p0;
            let t = qp.cross(s) / rxs;
            let u = qp.cross(r) / rxs;
            if t < 1.0 - 1e-6 || u < 1.0 - 1e-6 {
                continue;
            }
            let q = p0 + r * t;
            let extra = 0.5 * (q - p1).cross(p2 - p1).abs();
            if best.is_none_or(|(be, _, _)| extra < be) {
                best = Some((extra, i, q));
            }
        }
        let Some((_, idx, q)) = best else {
            // Degenerate bounding box fallback (100% outer-enclosing in <= 4 vertices)
            let mut min_x = f64::INFINITY;
            let mut min_y = f64::INFINITY;
            let mut max_x = f64::NEG_INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for &p in &cur {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
            return vec![
                Vec2::new(min_x, min_y),
                Vec2::new(max_x, min_y),
                Vec2::new(max_x, max_y),
                Vec2::new(min_x, max_y),
            ];
        };
        if idx == m - 1 {
            cur[m - 1] = q;
            cur.remove(0);
        } else {
            cur[idx] = q;
            cur.remove(idx + 1);
        }
    }
    cur
}

fn is_ccw_convex_capped(pts: &[Vec2]) -> bool {
    let n = pts.len();
    if n < 3 || n > MAX_PART_VERTS {
        return false;
    }
    for i in 0..n {
        let a = pts[i];
        let b = pts[(i + 1) % n];
        let c = pts[(i + 2) % n];
        if (b - a).norm_sq() <= 1e-18 {
            return false;
        }
        let scale = ((b - a).norm() * (c - b).norm()).max(1.0);
        if (b - a).cross(c - b) < -1e-6 * scale {
            return false;
        }
    }
    true
}

/// Verifies that every vertex and edge midpoint of `orig` lies inside `Union(cover)` with distance
/// `>= min_clearance` to the exterior boundary of `Union(cover)`.
fn audit_union_cover_encloses(orig: &[Vec2], cover: &[Vec<Vec2>], min_clearance: f64) -> bool {
    let n = orig.len();
    if n == 0 || cover.is_empty() {
        return false;
    }
    let min_sq = min_clearance * min_clearance;

    let check_pt = |p: Vec2| -> bool {
        let mut inside_any = false;
        for part in cover {
            if point_in_polygon(p, part) {
                inside_any = true;
                // Fast path: already >= min_clearance inside this single convex part
                let m = part.len();
                let mut single_ok = true;
                for k in 0..m {
                    if point_segment_dist_sq(p, part[k], part[(k + 1) % m]) < min_sq {
                        single_ok = false;
                        break;
                    }
                }
                if single_ok {
                    return true;
                }
            }
        }
        if !inside_any {
            return false;
        }
        // Union boundary check: any point `q` on a part edge within `< min_clearance` of `p`
        // must itself be covered by the interior of another part in `cover`.
        for (pi, part) in cover.iter().enumerate() {
            let m = part.len();
            for k in 0..m {
                let a = part[k];
                let b = part[(k + 1) % m];
                let ab = b - a;
                let l2 = ab.norm_sq();
                let t = if l2 > 1e-24 {
                    ((p - a).dot(ab) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let closest = a + ab * t;
                if p.dist_sq(closest) < min_sq {
                    // Push slightly outward along part's outward normal to test if `closest` is on the true union exterior
                    let len = l2.sqrt().max(1e-12);
                    let out_n = Vec2::new(ab.y / len, -ab.x / len);
                    let probe = closest + out_n * 1e-4;
                    let covered_by_neighbor = cover
                        .iter()
                        .enumerate()
                        .any(|(qj, other)| qj != pi && point_in_polygon(probe, other));
                    if !covered_by_neighbor {
                        return false;
                    }
                }
            }
        }
        true
    };

    for i in 0..n {
        let a = orig[i];
        let b = orig[(i + 1) % n];
        if !check_pt(a) || !check_pt((a + b) * 0.5) {
            return false;
        }
    }
    true
}

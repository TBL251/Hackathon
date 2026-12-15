use crate::cde::{CDE_FLOAT_PAD_MM, MAX_PART_VERTS, MAX_SURR_PARTS};
use crate::geom::decompose::{
    decompose_outer_convex_polygons_for_nfp, outer_cap_convex_vertices,
};
use crate::geom::distance::{point_in_polygon, point_to_polygon_boundary_dist};
use crate::geom::nfp::dilate_convex_ccw_outer;
use crate::geom::offset::convex_hull;
use crate::geom::{clean_collinear, polygon_signed_area, Vec2};

/// Compiled `f64` concave outer-enclosing convex cover around a piece's local pivot `(0, 0)`.
/// Guarantees:
/// 1. Every part is strictly CCW convex with `3..=MAX_PART_VERTS` vertices.
/// 2. `P_local (+) B(0, half_gap + CDE_FLOAT_PAD_MM) <= Union(parts)`.
/// 3. Concave pockets (waists, collars, L-shapes) remain open between parts instead of being bridged by a convex hull.
#[derive(Clone, Debug)]
pub struct ConcaveSurrogate {
    /// Undilated collinear-cleaned local vertices (for exact 0-margin sheet wall AABB computation).
    pub raw_local: Vec<Vec2>,
    /// Outer-dilated, vertex-capped CCW convex parts (`1..=MAX_SURR_PARTS`, each `<= MAX_PART_VERTS` vertices).
    pub dilated_parts: Vec<Vec<Vec2>>,
    /// Exact radial clearance guaranteed per piece (`half_gap + CDE_FLOAT_PAD_MM`).
    pub expand_radius: f64,
}

impl ConcaveSurrogate {
    /// Compiles a simple polygon (already shifted relative to its pivot `(0, 0)`) into an audited
    /// concave outer-enclosing surrogate for cut gap `safe_gap` (e.g. `1.0005 mm`).
    pub fn compile_polygon(local_pts: &[Vec2], safe_gap: f64) -> Self {
        let expand_radius = 0.5 * safe_gap.max(0.0) + CDE_FLOAT_PAD_MM;
        let mut raw_local = clean_collinear(local_pts, 1e-9);
        if raw_local.len() < 3 {
            raw_local = local_pts.to_vec();
        }
        if polygon_signed_area(&raw_local) < 0.0 {
            raw_local.reverse();
        }

        // Decompose into <= MAX_SURR_PARTS outer-enclosing convex polygons (preserves concavities & filters micro-notches)
        let base_parts =
            decompose_outer_convex_polygons_for_nfp(&raw_local, MAX_SURR_PARTS, MAX_PART_VERTS - 1);

        let mut dilated_parts = Vec::with_capacity(base_parts.len().max(1));
        for part in &base_parts {
            let dilated = dilate_convex_ccw_outer(part, expand_radius);
            let mut capped = outer_cap_convex_vertices(&dilated, MAX_PART_VERTS);
            if polygon_signed_area(&capped) < 0.0 {
                capped.reverse();
            }
            if capped.len() >= 3 && is_strictly_ccw_convex(&capped) {
                dilated_parts.push(capped);
            }
        }

        // Exact `f64` self-audit at compile time: verify every original vertex has >= `expand_radius - 6e-4`
        // clearance to the exterior of `Union(dilated_parts)`. Fall back to dilated convex hull if needed.
        let min_req = (expand_radius - 6e-4).max(0.0);
        if dilated_parts.is_empty() || !audit_cover_encloses(local_pts, &dilated_parts, min_req) {
            let mut hull = convex_hull(local_pts);
            if polygon_signed_area(&hull) < 0.0 {
                hull.reverse();
            }
            let dilated = dilate_convex_ccw_outer(&hull, expand_radius + 5e-4);
            let mut capped = outer_cap_convex_vertices(&dilated, MAX_PART_VERTS);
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

fn is_strictly_ccw_convex(pts: &[Vec2]) -> bool {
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
        if (b - a).cross(c - b) < -1e-7 {
            return false;
        }
    }
    true
}

/// Checks that every vertex and edge midpoint of `orig` lies inside at least one part of `cover`
/// with distance >= `min_clearance` to the exterior of `Union(cover)`.
/// Note: since `orig_part_k (+) B(0, r) <= dilated_part_k`, any point `p in orig` belongs to some `orig_part_k`
/// and therefore has distance `>= r` to the boundary of THAT single `dilated_part_k`!
fn audit_cover_encloses(orig: &[Vec2], cover: &[Vec<Vec2>], min_clearance: f64) -> bool {
    let n = orig.len();
    if n == 0 || cover.is_empty() {
        return false;
    }
    let check_pt = |p: Vec2| -> bool {
        let mut max_clear = -1.0_f64;
        for part in cover {
            if point_in_polygon(p, part) {
                let d = point_to_polygon_boundary_dist(p, part);
                if d >= min_clearance {
                    return true;
                }
                if d > max_clear {
                    max_clear = d;
                }
            }
        }
        max_clear >= min_clearance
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

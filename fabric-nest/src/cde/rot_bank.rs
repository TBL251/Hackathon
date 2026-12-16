use std::f64::consts::TAU;

use crate::cde::surrogate::ConcaveSurrogate;
use crate::cde::{MAX_CDE_POLES, MAX_PART_VERTS, MAX_SURR_PARTS};
use crate::geom::distance::{point_segment_dist_sq, segment_segment_dist_sq};
use crate::geom::poles::PolesSoa;
use crate::geom::{Aabb, Vec2};
use crate::model::{RotationPolicy, Shape};
use crate::solver::PreparedProblem;

/// Outward rounding epsilon applied when quantizing `f64` bounds to `f32`
/// (`6000 * 2^-23 ~ 7.15e-4 mm`, so `1e-3 mm` strictly dominates `f32` ULP across the whole sheet).
pub const F32_OUTER_EPS: f32 = 1.0e-3;

pub const BANK_STACK_TEMP: u8 = 0;
pub const BANK_PIECE: u8 = 1;
pub const BANK_DEFECT: u8 = 2;
pub const BANK_CUSTOM: u8 = 3;

#[derive(Copy, Clone, Debug, Default)]
pub struct Vec2f {
    pub x: f32,
    pub y: f32,
}

impl Vec2f {
    #[inline]
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

#[derive(Copy, Clone, Debug)]
pub struct Aabbf {
    pub min_x: f32,
    pub min_y: f32,
    pub max_x: f32,
    pub max_y: f32,
}

impl Default for Aabbf {
    fn default() -> Self {
        Self::EMPTY
    }
}

impl Aabbf {
    pub const EMPTY: Self = Self {
        min_x: f32::INFINITY,
        min_y: f32::INFINITY,
        max_x: f32::NEG_INFINITY,
        max_y: f32::NEG_INFINITY,
    };

    #[inline]
    pub fn from_f64_outer(b: Aabb) -> Self {
        Self {
            min_x: (b.min_x as f32) - F32_OUTER_EPS,
            min_y: (b.min_y as f32) - F32_OUTER_EPS,
            max_x: (b.max_x as f32) + F32_OUTER_EPS,
            max_y: (b.max_y as f32) + F32_OUTER_EPS,
        }
    }

    #[inline]
    pub fn union(self, rhs: Self) -> Self {
        Self {
            min_x: self.min_x.min(rhs.min_x),
            min_y: self.min_y.min(rhs.min_y),
            max_x: self.max_x.max(rhs.max_x),
            max_y: self.max_y.max(rhs.max_y),
        }
    }

    #[inline]
    pub fn shifted(self, dx: f32, dy: f32) -> Self {
        Self {
            min_x: self.min_x + dx,
            min_y: self.min_y + dy,
            max_x: self.max_x + dx,
            max_y: self.max_y + dy,
        }
    }

    #[inline]
    pub fn intersects(self, rhs: Self) -> bool {
        self.min_x <= rhs.max_x
            && self.max_x >= rhs.min_x
            && self.min_y <= rhs.max_y
            && self.max_y >= rhs.min_y
    }

    #[inline]
    pub fn intersects_shifted(self, rhs: Self, dx: f32, dy: f32) -> bool {
        self.min_x <= rhs.max_x + dx
            && self.max_x >= rhs.min_x + dx
            && self.min_y <= rhs.max_y + dy
            && self.max_y >= rhs.min_y + dy
    }

    #[inline]
    pub fn intersects_expanded_shifted(self, pad: f32, rhs: Self, dx: f32, dy: f32) -> bool {
        self.min_x - pad <= rhs.max_x + dx
            && self.max_x + pad >= rhs.min_x + dx
            && self.min_y - pad <= rhs.max_y + dy
            && self.max_y + pad >= rhs.min_y + dy
    }

    #[inline]
    pub fn encloses_shifted(self, inner: Self, dx: f32, dy: f32, eps: f32) -> bool {
        inner.min_x + dx >= self.min_x - eps
            && inner.max_x + dx <= self.max_x + eps
            && inner.min_y + dy >= self.min_y - eps
            && inner.max_y + dy <= self.max_y + eps
    }

    #[inline]
    pub fn min_dist_sq_shifted(self, rhs: Self, dx: f32, dy: f32) -> f32 {
        let rx0 = rhs.min_x + dx;
        let rx1 = rhs.max_x + dx;
        let ry0 = rhs.min_y + dy;
        let ry1 = rhs.max_y + dy;
        let gx = if self.max_x < rx0 {
            rx0 - self.max_x
        } else if rx1 < self.min_x {
            self.min_x - rx1
        } else {
            0.0
        };
        let gy = if self.max_y < ry0 {
            ry0 - self.max_y
        } else if ry1 < self.min_y {
            self.min_y - ry1
        } else {
            0.0
        };
        gx * gx + gy * gy
    }
}

/// Adaptive contiguous edge-chain AABB (`ceil(n_verts / 6)` chunks per polygon rotation) stored in flat arrays.
#[derive(Copy, Clone, Debug, Default)]
pub struct EdgeChunkf {
    pub start: u16,
    pub end: u16,
    pub aabb: Aabbf,
}

#[inline]
pub fn num_exact_chunks(n_verts: usize) -> usize {
    if n_verts < 3 {
        0
    } else {
        n_verts.div_ceil(6).max(1)
    }
}

/// Appends closed rotated `f32` vertex ring (`n + 1` items, `verts[n] == verts[0]`) and outer-padded `EdgeChunkf`s
/// into flat storage, returning `(verts_start, verts_len, chunks_start, chunks_len)`.
pub fn populate_exact_rotated_slices(
    raw_local: &[Vec2],
    sin: f64,
    cos: f64,
    verts_out: &mut Vec<Vec2f>,
    chunks_out: &mut Vec<EdgeChunkf>,
) -> (u32, u16, u32, u16) {
    let n = raw_local.len();
    if n < 3 {
        return (0, 0, 0, 0);
    }
    let nc = num_exact_chunks(n);
    let vs = verts_out.len();
    let cs = chunks_out.len();
    verts_out.resize(vs + n + 1, Vec2f::default());
    chunks_out.resize(cs + nc, EdgeChunkf::default());
    overwrite_exact_rotated_slices(
        raw_local,
        sin,
        cos,
        &mut verts_out[vs..vs + n + 1],
        &mut chunks_out[cs..cs + nc],
    );
    (vs as u32, n as u16, cs as u32, nc as u16)
}

/// Overwrites an existing `(n + 1, nc)` slice pair in-place with zero heap allocations.
#[inline]
pub fn overwrite_exact_rotated_slices(
    raw_local: &[Vec2],
    sin: f64,
    cos: f64,
    verts_dst: &mut [Vec2f],
    chunks_dst: &mut [EdgeChunkf],
) {
    let n = raw_local.len();
    if n < 3 {
        return;
    }
    for (i, &p) in raw_local.iter().enumerate() {
        let rx = cos * p.x - sin * p.y;
        let ry = sin * p.x + cos * p.y;
        verts_dst[i] = Vec2f::new(rx as f32, ry as f32);
    }
    verts_dst[n] = verts_dst[0];

    let nc = chunks_dst.len();
    for (c, slot) in chunks_dst.iter_mut().enumerate() {
        let s = (n * c) / nc;
        let e = (n * (c + 1)) / nc;
        let mut b64 = Aabb::EMPTY;
        for i in s..e {
            let p1 = raw_local[i];
            let p2 = raw_local[(i + 1) % n];
            let r1x = cos * p1.x - sin * p1.y;
            let r1y = sin * p1.x + cos * p1.y;
            let r2x = cos * p2.x - sin * p2.y;
            let r2y = sin * p2.x + cos * p2.y;
            b64.min_x = b64.min_x.min(r1x.min(r2x));
            b64.min_y = b64.min_y.min(r1y.min(r2y));
            b64.max_x = b64.max_x.max(r1x.max(r2x));
            b64.max_y = b64.max_y.max(r1y.max(r2y));
        }
        *slot = EdgeChunkf {
            start: s as u16,
            end: e as u16,
            aabb: Aabbf::from_f64_outer(b64),
        };
    }
}

/// Register-resident `f32` pre-rotated convex surrogate part (`<= 8` vertices) with precomputed SAT normals.
#[derive(Copy, Clone, Debug, Default)]
pub struct ConvexPartf {
    pub aabb: Aabbf,
    pub len: u8,
    pub vx: [f32; MAX_PART_VERTS],
    pub vy: [f32; MAX_PART_VERTS],
    pub nx: [f32; MAX_PART_VERTS],
    pub ny: [f32; MAX_PART_VERTS],
    pub c_max: [f32; MAX_PART_VERTS],
}

impl ConvexPartf {
    pub fn from_rotated_f64(pts: &[Vec2], sin: f64, cos: f64) -> Self {
        let m = pts.len().min(MAX_PART_VERTS);
        let mut rot = [Vec2::ZERO; MAX_PART_VERTS];
        let mut aabb64 = Aabb::EMPTY;
        for (i, &p) in pts.iter().take(m).enumerate() {
            let rp = Vec2::new(cos * p.x - sin * p.y, sin * p.x + cos * p.y);
            rot[i] = rp;
            aabb64.min_x = aabb64.min_x.min(rp.x);
            aabb64.min_y = aabb64.min_y.min(rp.y);
            aabb64.max_x = aabb64.max_x.max(rp.x);
            aabb64.max_y = aabb64.max_y.max(rp.y);
        }

        let mut out = Self {
            aabb: Aabbf::from_f64_outer(aabb64),
            len: m as u8,
            ..Self::default()
        };
        for i in 0..m {
            out.vx[i] = rot[i].x as f32;
            out.vy[i] = rot[i].y as f32;
        }
        for i in 0..m {
            let e = rot[(i + 1) % m] - rot[i];
            let l = e.norm().max(1e-12);
            let ux = (e.y / l) as f32;
            let uy = (-e.x / l) as f32;
            out.nx[i] = ux;
            out.ny[i] = uy;
            let mut mx = f32::NEG_INFINITY;
            for k in 0..m {
                let pr = ux * out.vx[k] + uy * out.vy[k];
                if pr > mx {
                    mx = pr;
                }
            }
            out.c_max[i] = mx + F32_OUTER_EPS;
        }
        out
    }
}

/// Exact Minimum Translation Vector (MTV) SAT penetration depth between `a` at `(0,0)` and `b` shifted by `(dx, dy)`.
/// Returns `0.0` iff disjoint (early-exits on the first separating axis in ~5-12 ns).
#[inline]
pub fn convex_part_sat_depth(a: &ConvexPartf, b: &ConvexPartf, dx: f32, dy: f32) -> f32 {
    convex_part_sat_axis(a, b, dx, dy).0
}

/// Returns `(mtv_depth, unit_nx, unit_ny)` where `(unit_nx, unit_ny)` points from `a` toward `b` (`(dx, dy)`).
#[inline]
pub fn convex_part_sat_axis(a: &ConvexPartf, b: &ConvexPartf, dx: f32, dy: f32) -> (f32, f32, f32) {
    if !a.aabb.intersects_shifted(b.aabb, dx, dy) {
        return (0.0, 0.0, 0.0);
    }
    let na = a.len as usize;
    let nb = b.len as usize;
    let mut min_ov = f32::INFINITY;
    let mut best_nx = 1.0f32;
    let mut best_ny = 0.0f32;

    for i in 0..na {
        let ux = a.nx[i];
        let uy = a.ny[i];
        let mut min_b = f32::INFINITY;
        for k in 0..nb {
            let p = ux * b.vx[k] + uy * b.vy[k];
            if p < min_b {
                min_b = p;
            }
        }
        let ov = a.c_max[i] - (min_b + ux * dx + uy * dy);
        if ov <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        if ov < min_ov {
            min_ov = ov;
            best_nx = ux;
            best_ny = uy;
        }
    }

    for j in 0..nb {
        let ux = b.nx[j];
        let uy = b.ny[j];
        let mut min_a = f32::INFINITY;
        for k in 0..na {
            let p = ux * a.vx[k] + uy * a.vy[k];
            if p < min_a {
                min_a = p;
            }
        }
        let ov = b.c_max[j] - (min_a - (ux * dx + uy * dy));
        if ov <= 0.0 {
            return (0.0, 0.0, 0.0);
        }
        if ov < min_ov {
            min_ov = ov;
            best_nx = -ux;
            best_ny = -uy;
        }
    }

    (min_ov, best_nx, best_ny)
}

/// Exact radial overlap depth between convex surrogate `part` at `(0,0)` and an exact circle of dilated
/// radius `r_surr` centered at `(cx, cy)`. Never polygon-approximates the circle.
#[inline]
pub fn convex_part_circle_depth(part: &ConvexPartf, cx: f32, cy: f32, r_surr: f32) -> f32 {
    if cx + r_surr < part.aabb.min_x
        || cx - r_surr > part.aabb.max_x
        || cy + r_surr < part.aabb.min_y
        || cy - r_surr > part.aabb.max_y
    {
        return 0.0;
    }
    let n = part.len as usize;
    let mut max_s = f32::NEG_INFINITY;
    for i in 0..n {
        let s = (part.nx[i] * cx + part.ny[i] * cy) - part.c_max[i];
        if s >= r_surr {
            return 0.0;
        }
        if s > max_s {
            max_s = s;
        }
    }
    if max_s <= 0.0 {
        return r_surr - max_s;
    }

    let r2 = r_surr * r_surr;
    let mut min_d2 = f32::INFINITY;
    for i in 0..n {
        let ax = part.vx[i];
        let ay = part.vy[i];
        let bx = part.vx[(i + 1) % n];
        let by = part.vy[(i + 1) % n];
        let abx = bx - ax;
        let aby = by - ay;
        let l2 = abx * abx + aby * aby;
        let t = if l2 > 1e-12 {
            (((cx - ax) * abx + (cy - ay) * aby) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let qx = ax + t * abx;
        let qy = ay + t * aby;
        let d2 = (cx - qx) * (cx - qx) + (cy - qy) * (cy - qy);
        if d2 < min_d2 {
            min_d2 = d2;
        }
    }
    if min_d2 >= r2 {
        0.0
    } else {
        r_surr - min_d2.sqrt()
    }
}

/// Stack-friendly pre-rotated piece representation (`0` heap allocations!).
#[derive(Copy, Clone, Debug)]
pub struct RotEntry {
    pub theta_rad: f64,
    pub sin_th: f64,
    pub cos_th: f64,
    pub circle_raw_r: f64,
    pub safe_gap: f64,
    /// Undilated exact rotated AABB (padded by `F32_OUTER_EPS`) for zero-waste sheet wall contact.
    pub raw_aabb: Aabbf,
    /// Union AABB of all dilated surrogate parts (or dilated circle).
    pub surr_aabb: Aabbf,
    pub is_circle: bool,
    pub bank_kind: u8,
    pub spec_idx: u16,
    pub owner_layout_uid: u32,
    pub verts_start: u32,
    pub verts_len: u16,
    pub chunks_start: u32,
    pub chunks_len: u16,
    /// For circles: `radius + half_gap + CDE_FLOAT_PAD_MM` (`f32` outer-rounded).
    pub circle_surr_r: f32,
    pub n_poles: u8,
    pub pole_x: [f32; MAX_CDE_POLES],
    pub pole_y: [f32; MAX_CDE_POLES],
    /// Pole radius + `half_gap` (so `d(c_a, c_b) < r_a + r_b` => guaranteed deep overlap).
    pub pole_r: [f32; MAX_CDE_POLES],
    pub n_parts: u8,
    pub parts: [ConvexPartf; MAX_SURR_PARTS],
}

impl RotEntry {
    pub fn build_circle(spec_idx: u16, radius: f64, safe_gap: f64, float_pad: f64) -> Self {
        let r_raw = (radius as f32) + F32_OUTER_EPS;
        let r_surr =
            ((radius + 0.5 * safe_gap.max(0.0) + float_pad.max(0.0)) as f32) + F32_OUTER_EPS;
        let r_pole = ((radius + 0.5 * safe_gap.max(0.0)) as f32) - F32_OUTER_EPS;
        let mut pole_r = [0.0f32; MAX_CDE_POLES];
        pole_r[0] = r_pole.max(0.0);
        Self {
            theta_rad: 0.0,
            sin_th: 0.0,
            cos_th: 1.0,
            circle_raw_r: radius,
            safe_gap,
            raw_aabb: Aabbf {
                min_x: -r_raw,
                min_y: -r_raw,
                max_x: r_raw,
                max_y: r_raw,
            },
            surr_aabb: Aabbf {
                min_x: -r_surr,
                min_y: -r_surr,
                max_x: r_surr,
                max_y: r_surr,
            },
            is_circle: true,
            bank_kind: BANK_PIECE,
            spec_idx,
            owner_layout_uid: 0,
            verts_start: 0,
            verts_len: 0,
            chunks_start: 0,
            chunks_len: 0,
            circle_surr_r: r_surr,
            n_poles: 1,
            pole_x: [0.0; MAX_CDE_POLES],
            pole_y: [0.0; MAX_CDE_POLES],
            pole_r,
            n_parts: 0,
            parts: [ConvexPartf::default(); MAX_SURR_PARTS],
        }
    }

    pub fn build_polygon(
        spec_idx: u16,
        bank_kind: u8,
        surr: &ConcaveSurrogate,
        local_poles: &PolesSoa,
        safe_gap: f64,
        theta: f64,
    ) -> Self {
        let theta_norm = theta.rem_euclid(TAU);
        let (sin, cos) = theta_norm.sin_cos();
        let mut raw64 = Aabb::EMPTY;
        for &p in &surr.raw_local {
            let rx = cos * p.x - sin * p.y;
            let ry = sin * p.x + cos * p.y;
            raw64.min_x = raw64.min_x.min(rx);
            raw64.min_y = raw64.min_y.min(ry);
            raw64.max_x = raw64.max_x.max(rx);
            raw64.max_y = raw64.max_y.max(ry);
        }

        let mut parts = [ConvexPartf::default(); MAX_SURR_PARTS];
        let mut surr_aabb = Aabbf::EMPTY;
        let np = surr.dilated_parts.len().min(MAX_SURR_PARTS);
        for (i, dp) in surr.dilated_parts.iter().take(np).enumerate() {
            let cp = ConvexPartf::from_rotated_f64(dp, sin, cos);
            surr_aabb = surr_aabb.union(cp.aabb);
            parts[i] = cp;
        }

        let mut pole_x = [0.0f32; MAX_CDE_POLES];
        let mut pole_y = [0.0f32; MAX_CDE_POLES];
        let mut pole_r = [0.0f32; MAX_CDE_POLES];
        let half_g = 0.5 * safe_gap.max(0.0);
        let k_poles = local_poles.len().min(MAX_CDE_POLES);
        for i in 0..k_poles {
            let lx = local_poles.xs[i];
            let ly = local_poles.ys[i];
            pole_x[i] = (cos * lx - sin * ly) as f32;
            pole_y[i] = (sin * lx + cos * ly) as f32;
            pole_r[i] = ((local_poles.rs[i] + half_g) as f32 - F32_OUTER_EPS).max(0.0);
        }

        Self {
            theta_rad: theta_norm,
            sin_th: sin,
            cos_th: cos,
            circle_raw_r: 0.0,
            safe_gap,
            raw_aabb: Aabbf::from_f64_outer(raw64),
            surr_aabb,
            is_circle: false,
            bank_kind,
            spec_idx,
            owner_layout_uid: 0,
            verts_start: 0,
            verts_len: 0,
            chunks_start: 0,
            chunks_len: 0,
            circle_surr_r: 0.0,
            n_poles: k_poles as u8,
            pole_x,
            pole_y,
            pole_r,
            n_parts: np as u8,
            parts,
        }
    }
}

/// Zero-heap register view binding a `RotEntry` to its flat exact rotated slices + `f64` local contour.
#[derive(Copy, Clone, Debug)]
pub struct ExactShapeRef<'a> {
    pub entry: &'a RotEntry,
    pub verts: &'a [Vec2f],
    pub chunks: &'a [EdgeChunkf],
    pub raw_local: &'a [Vec2],
}

/// Exact pairwise contact descriptor used by 3-DOF Dual-QP Compaction/Separation and Normal Slide.
#[derive(Copy, Clone, Debug, Default)]
pub struct PairContact {
    /// Contact point on `A` relative to `A`'s pivot `(0, 0)`.
    pub rel_a: Vec2f,
    /// Contact point on `B` relative to `B`'s pivot `(0, 0)`.
    pub rel_b: Vec2f,
    /// Unit separating normal pointing from `A` toward `B`.
    pub nx: f32,
    pub ny: f32,
    /// Signed clearance `exact_dist - safe_gap` (`>= 0` feasible, `< 0` overlapping by `-signed_gap`).
    pub signed_gap: f32,
}

#[inline]
fn rot_pt64(p: Vec2, sin: f64, cos: f64) -> Vec2 {
    Vec2::new(cos * p.x - sin * p.y, sin * p.x + cos * p.y)
}

/// Inclusive `f64` point-in-polygon check on `poly_local` rotated by `(sin, cos)` and shifted by `shift`.
#[inline]
fn point_in_rotated_local(
    pt: Vec2,
    poly_local: &[Vec2],
    sin: f64,
    cos: f64,
    shift: Vec2,
) -> bool {
    let n = poly_local.len();
    if n < 3 {
        return false;
    }
    // Transform `pt` back into `poly_local`'s unrotated frame (`R^T * (pt - shift)`) -> 2 flops instead of `2*n`!
    let d = pt - shift;
    let lx = cos * d.x + sin * d.y;
    let ly = -sin * d.x + cos * d.y;
    let lp = Vec2::new(lx, ly);

    let mut inside = false;
    for i in 0..n {
        let a = poly_local[i];
        let b = poly_local[(i + 1) % n];
        if point_segment_dist_sq(lp, a, b) <= 1e-20 {
            return true;
        }
        if (a.y > lp.y) != (b.y > lp.y) {
            let x_int = a.x + (lp.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if lp.x < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

/// Exact Layer-4 polygon-circle distance up to `cutoff` (`0.0` if overlapping/nested, `>= cutoff` if disjoint by `>= cutoff`).
#[inline]
fn exact_poly_circle_dist_upto<const BOOL_ONLY: bool>(
    poly: &ExactShapeRef<'_>,
    center: Vec2,
    radius: f64,
    cutoff: f64,
) -> f64 {
    let n = poly.raw_local.len();
    if n < 3 {
        return cutoff + 1.0;
    }
    let p0 = rot_pt64(poly.raw_local[0], poly.entry.sin_th, poly.entry.cos_th);
    if p0.dist_sq(center) <= radius * radius {
        return 0.0;
    }
    if point_in_rotated_local(
        center,
        poly.raw_local,
        poly.entry.sin_th,
        poly.entry.cos_th,
        Vec2::ZERO,
    ) {
        return 0.0;
    }

    // Transform `center` into `poly`'s unrotated frame (`distance` is invariant under rigid rotation!)
    let lc = Vec2::new(
        poly.entry.cos_th * center.x + poly.entry.sin_th * center.y,
        -poly.entry.sin_th * center.x + poly.entry.cos_th * center.y,
    );
    let r_plus_cut = radius + cutoff;
    let max_d2 = r_plus_cut * r_plus_cut;
    let r_sq = radius * radius;
    let mut min_d2 = max_d2;

    if !poly.chunks.is_empty() {
        let cx = center.x as f32;
        let cy = center.y as f32;
        let rad_f = (r_plus_cut as f32) + 4.0 * F32_OUTER_EPS;
        let cbox = Aabbf {
            min_x: cx - rad_f,
            min_y: cy - rad_f,
            max_x: cx + rad_f,
            max_y: cy + rad_f,
        };
        for ch in poly.chunks {
            if !ch.aabb.intersects(cbox) {
                continue;
            }
            for i in (ch.start as usize)..(ch.end as usize) {
                let d2 = point_segment_dist_sq(lc, poly.raw_local[i], poly.raw_local[(i + 1) % n]);
                if d2 <= r_sq {
                    return 0.0;
                }
                if d2 < min_d2 {
                    min_d2 = d2;
                    if BOOL_ONLY {
                        return (d2.sqrt() - radius).max(0.0);
                    }
                }
            }
        }
    } else {
        for i in 0..n {
            let d2 = point_segment_dist_sq(lc, poly.raw_local[i], poly.raw_local[(i + 1) % n]);
            if d2 <= r_sq {
                return 0.0;
            }
            if d2 < min_d2 {
                min_d2 = d2;
                if BOOL_ONLY {
                    return (d2.sqrt() - radius).max(0.0);
                }
            }
        }
    }

    if min_d2 >= max_d2 {
        cutoff + 1.0
    } else {
        (min_d2.sqrt() - radius).max(0.0)
    }
}

/// Exact Layer-4 polygon-polygon distance up to `cutoff` (`0.0` if intersecting/nested, `>= cutoff` if disjoint by `>= cutoff`).
/// Uses adaptive `ceil(n/6)` `EdgeChunkf` AABB pruning + `f32` segment AABB filter + exact `f64` segment evaluation.
#[inline]
fn exact_poly_poly_dist_upto<const BOOL_ONLY: bool>(
    a: &ExactShapeRef<'_>,
    b: &ExactShapeRef<'_>,
    dx64: f64,
    dy64: f64,
    cutoff: f64,
) -> f64 {
    let na = a.raw_local.len();
    let nb = b.raw_local.len();
    if na < 3 || nb < 3 {
        return cutoff + 1.0;
    }

    let dx = dx64 as f32;
    let dy = dy64 as f32;
    let shift64 = Vec2::new(dx64, dy64);
    let cut_sq = cutoff * cutoff;
    let mut min_d2 = cut_sq;

    let sin_a = a.entry.sin_th;
    let cos_a = a.entry.cos_th;
    let sin_b = b.entry.sin_th;
    let cos_b = b.entry.cos_th;

    if !a.chunks.is_empty()
        && !b.chunks.is_empty()
        && a.verts.len() > na
        && b.verts.len() > nb
    {
        let mut cut_f = (cutoff as f32) + 4.0 * F32_OUTER_EPS;
        let mut cut_f_sq = cut_f * cut_f;

        for ca in a.chunks {
            for cb in b.chunks {
                if ca.aabb.min_dist_sq_shifted(cb.aabb, dx, dy) >= cut_f_sq {
                    continue;
                }
                let cb_min_x = cb.aabb.min_x + dx;
                let cb_max_x = cb.aabb.max_x + dx;
                let cb_min_y = cb.aabb.min_y + dy;
                let cb_max_y = cb.aabb.max_y + dy;

                for i in (ca.start as usize)..(ca.end as usize) {
                    let av1 = a.verts[i];
                    let av2 = a.verts[i + 1];
                    let ax_min = av1.x.min(av2.x);
                    let ax_max = av1.x.max(av2.x);
                    let cdx = if ax_max < cb_min_x {
                        cb_min_x - ax_max
                    } else if cb_max_x < ax_min {
                        ax_min - cb_max_x
                    } else {
                        0.0
                    };
                    if cdx >= cut_f {
                        continue;
                    }
                    let ay_min = av1.y.min(av2.y);
                    let ay_max = av1.y.max(av2.y);
                    let cdy = if ay_max < cb_min_y {
                        cb_min_y - ay_max
                    } else if cb_max_y < ay_min {
                        ay_min - cb_max_y
                    } else {
                        0.0
                    };
                    if cdx * cdx + cdy * cdy >= cut_f_sq {
                        continue;
                    }

                    let mut a64_ready = false;
                    let mut a1_64 = Vec2::ZERO;
                    let mut a2_64 = Vec2::ZERO;

                    for j in (cb.start as usize)..(cb.end as usize) {
                        let bv1 = b.verts[j];
                        let bv2 = b.verts[j + 1];
                        let bx_min = bv1.x.min(bv2.x) + dx;
                        let bx_max = bv1.x.max(bv2.x) + dx;
                        let sdx = if ax_max < bx_min {
                            bx_min - ax_max
                        } else if bx_max < ax_min {
                            ax_min - bx_max
                        } else {
                            0.0
                        };
                        if sdx >= cut_f {
                            continue;
                        }
                        let by_min = bv1.y.min(bv2.y) + dy;
                        let by_max = bv1.y.max(bv2.y) + dy;
                        let sdy = if ay_max < by_min {
                            by_min - ay_max
                        } else if by_max < ay_min {
                            ay_min - by_max
                        } else {
                            0.0
                        };
                        if sdx * sdx + sdy * sdy >= cut_f_sq {
                            continue;
                        }

                        if !a64_ready {
                            a1_64 = rot_pt64(a.raw_local[i], sin_a, cos_a);
                            a2_64 = rot_pt64(a.raw_local[(i + 1) % na], sin_a, cos_a);
                            a64_ready = true;
                        }
                        let b1_64 = rot_pt64(b.raw_local[j], sin_b, cos_b) + shift64;
                        let b2_64 = rot_pt64(b.raw_local[(j + 1) % nb], sin_b, cos_b) + shift64;
                        let d2 = segment_segment_dist_sq(a1_64, a2_64, b1_64, b2_64);
                        if d2 == 0.0 {
                            return 0.0;
                        }
                        if d2 < min_d2 {
                            min_d2 = d2;
                            if BOOL_ONLY {
                                return d2.sqrt();
                            }
                            cut_f = (min_d2.sqrt() as f32) + 4.0 * F32_OUTER_EPS;
                            cut_f_sq = cut_f * cut_f;
                        }
                    }
                }
            }
        }
    } else {
        for i in 0..na {
            let a1 = rot_pt64(a.raw_local[i], sin_a, cos_a);
            let a2 = rot_pt64(a.raw_local[(i + 1) % na], sin_a, cos_a);
            for j in 0..nb {
                let b1 = rot_pt64(b.raw_local[j], sin_b, cos_b) + shift64;
                let b2 = rot_pt64(b.raw_local[(j + 1) % nb], sin_b, cos_b) + shift64;
                let d2 = segment_segment_dist_sq(a1, a2, b1, b2);
                if d2 == 0.0 {
                    return 0.0;
                }
                if d2 < min_d2 {
                    min_d2 = d2;
                    if BOOL_ONLY {
                        return d2.sqrt();
                    }
                }
            }
        }
    }

    // Strict containment check (with zero edge crossings, B can lie inside A iff B's raw AABB lies inside A's raw AABB)
    let eps = 3.0 * F32_OUTER_EPS;
    if a.entry.raw_aabb.encloses_shifted(b.entry.raw_aabb, dx, dy, eps) {
        let b0 = rot_pt64(b.raw_local[0], sin_b, cos_b) + shift64;
        if point_in_rotated_local(b0, a.raw_local, sin_a, cos_a, Vec2::ZERO) {
            return 0.0;
        }
    }
    if b.entry.raw_aabb.shifted(dx, dy).encloses_shifted(a.entry.raw_aabb, 0.0, 0.0, eps) {
        let a0 = rot_pt64(a.raw_local[0], sin_a, cos_a);
        if point_in_rotated_local(a0, b.raw_local, sin_b, cos_b, shift64) {
            return 0.0;
        }
    }

    if min_d2 >= cut_sq {
        cutoff + 1.0
    } else {
        min_d2.sqrt()
    }
}

/// Core 4-Layer Exact-CDE evaluator (`0.000 mm` bloat, `0%` false negatives, `0%` false positives):
/// - Layer 1: `surr_aabb` + `raw_aabb` (`~3 ns`)
/// - Layer 2: Multi-part `ConvexPartf` SAT outer-cover safe-accept (`~12 ns`)
/// - Layer 3: `PolesSoa` medial-axis interior balls fail-fast (`~12 ns`)
/// - Layer 4: Adaptive `ceil(n/6)` `EdgeChunkf` + exact `f64` boundary distance (`~120 ns`, ONLY in narrow pocket/contact zone)
#[inline]
pub fn exact_shapes_eval<const BOOL_ONLY: bool>(
    a: &ExactShapeRef<'_>,
    b: &ExactShapeRef<'_>,
    dx64: f64,
    dy64: f64,
) -> f32 {
    let dx = dx64 as f32;
    let dy = dy64 as f32;
    if !a.entry.surr_aabb.intersects_shifted(b.entry.surr_aabb, dx, dy) {
        return 0.0;
    }
    let safe_gap = a.entry.safe_gap.max(b.entry.safe_gap);

    match (a.entry.is_circle, b.entry.is_circle) {
        (true, true) => {
            let req = a.entry.circle_raw_r + b.entry.circle_raw_r + safe_gap;
            let d2 = dx64 * dx64 + dy64 * dy64;
            if d2 >= req * req {
                0.0
            } else if BOOL_ONLY {
                1.0
            } else {
                let pen = (req - d2.sqrt()) as f32;
                (pen * (1.2 + 0.05 * pen)).max(1e-5)
            }
        }
        (false, true) => {
            let pad = (safe_gap as f32) + 2.0 * F32_OUTER_EPS;
            if !a
                .entry
                .raw_aabb
                .intersects_expanded_shifted(pad, b.entry.raw_aabb, dx, dy)
            {
                return 0.0;
            }
            let mut max_sat = 0.0f32;
            for i in 0..(a.entry.n_parts as usize) {
                let d = convex_part_circle_depth(&a.entry.parts[i], dx, dy, b.entry.circle_surr_r);
                if d > max_sat {
                    max_sat = d;
                }
            }
            if max_sat <= 0.0 {
                return 0.0;
            }
            let mut pole_sum = 0.0f32;
            let br = b.entry.pole_r[0];
            for i in 0..(a.entry.n_poles as usize) {
                let rx = dx - a.entry.pole_x[i];
                let ry = dy - a.entry.pole_y[i];
                let tr = a.entry.pole_r[i] + br;
                let d2 = rx * rx + ry * ry;
                if d2 < tr * tr {
                    if BOOL_ONLY {
                        return 1.0;
                    }
                    pole_sum += tr - d2.sqrt();
                }
            }
            if pole_sum > 0.0 {
                return 0.85 * pole_sum + max_sat * (1.15 + 0.04 * max_sat);
            }
            let dist = exact_poly_circle_dist_upto::<BOOL_ONLY>(
                a,
                Vec2::new(dx64, dy64),
                b.entry.circle_raw_r,
                safe_gap,
            );
            if dist >= safe_gap {
                0.0
            } else if BOOL_ONLY {
                1.0
            } else {
                let pen = if dist > 0.0 {
                    ((safe_gap - dist) as f32).max(1e-5)
                } else {
                    (safe_gap as f32) + 0.75 * (max_sat - 0.8 * (safe_gap as f32)).max(0.02)
                };
                (pen * (1.2 + 0.05 * pen)).max(1e-5)
            }
        }
        (true, false) => exact_shapes_eval::<BOOL_ONLY>(b, a, -dx64, -dy64),
        (false, false) => {
            let pad = (safe_gap as f32) + 2.0 * F32_OUTER_EPS;
            if !a
                .entry
                .raw_aabb
                .intersects_expanded_shifted(pad, b.entry.raw_aabb, dx, dy)
            {
                return 0.0;
            }
            // Layer 2: Multi-part convex surrogate outer-cover SAT (~10 ns disjoint exit)
            let mut max_sat = 0.0f32;
            let na = a.entry.n_parts as usize;
            let nb = b.entry.n_parts as usize;
            for i in 0..na {
                let ca = &a.entry.parts[i];
                for j in 0..nb {
                    let sat = convex_part_sat_depth(ca, &b.entry.parts[j], dx, dy);
                    if sat > max_sat {
                        max_sat = sat;
                    }
                }
            }
            if max_sat <= 0.0 {
                return 0.0;
            }

            // Layer 3: Medial-axis interior balls (~12 ns deep-overlap exit, 0% false positives)
            let mut pole_sum = 0.0f32;
            let pa = a.entry.n_poles as usize;
            let pb = b.entry.n_poles as usize;
            for i in 0..pa {
                let ax = a.entry.pole_x[i];
                let ay = a.entry.pole_y[i];
                let ar = a.entry.pole_r[i];
                for j in 0..pb {
                    let rx = (b.entry.pole_x[j] + dx) - ax;
                    let ry = (b.entry.pole_y[j] + dy) - ay;
                    let tr = ar + b.entry.pole_r[j];
                    let d2 = rx * rx + ry * ry;
                    if d2 < tr * tr {
                        if BOOL_ONLY {
                            return 1.0;
                        }
                        pole_sum += tr - d2.sqrt();
                    }
                }
            }
            if pole_sum > 0.0 {
                return 0.85 * pole_sum + max_sat * (1.15 + 0.04 * max_sat);
            }

            // Layer 4: Exact chunked polygon-polygon distance (0.000 mm bloat!)
            let dist = exact_poly_poly_dist_upto::<BOOL_ONLY>(a, b, dx64, dy64, safe_gap);
            if dist >= safe_gap {
                0.0
            } else if BOOL_ONLY {
                1.0
            } else {
                let pen = if dist > 0.0 {
                    ((safe_gap - dist) as f32).max(1e-5)
                } else {
                    (safe_gap as f32) + 0.75 * (max_sat - 0.8 * (safe_gap as f32)).max(0.02)
                };
                (pen * (1.15 + 0.04 * pen)).max(1e-5)
            }
        }
    }
}

#[inline]
pub fn shapes_collide(a: &ExactShapeRef<'_>, b: &ExactShapeRef<'_>, dx64: f64, dy64: f64) -> bool {
    exact_shapes_eval::<true>(a, b, dx64, dy64) > 0.0
}

#[inline]
pub fn shapes_pair_loss(a: &ExactShapeRef<'_>, b: &ExactShapeRef<'_>, dx64: f64, dy64: f64) -> f32 {
    exact_shapes_eval::<false>(a, b, dx64, dy64)
}

#[inline]
fn closest_pts_on_segments(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> (f64, Vec2, Vec2) {
    let d2 = segment_segment_dist_sq(a1, a2, b1, b2);
    if d2 == 0.0 {
        return (0.0, (a1 + a2) * 0.5, (b1 + b2) * 0.5);
    }
    let proj_on = |p: Vec2, s0: Vec2, s1: Vec2| -> (f64, Vec2) {
        let ab = s1 - s0;
        let l2 = ab.norm_sq();
        if l2 <= 1e-28 {
            return (p.dist_sq(s0), s0);
        }
        let t = ((p - s0).dot(ab) / l2).clamp(0.0, 1.0);
        let q = s0 + ab * t;
        (p.dist_sq(q), q)
    };

    let (d_a1, qb1) = proj_on(a1, b1, b2);
    let mut best = (d_a1, a1, qb1);
    let (d_a2, qb2) = proj_on(a2, b1, b2);
    if d_a2 < best.0 {
        best = (d_a2, a2, qb2);
    }
    let (d_b1, qa1) = proj_on(b1, a1, a2);
    if d_b1 < best.0 {
        best = (d_b1, qa1, b1);
    }
    let (d_b2, qa2) = proj_on(b2, a1, a2);
    if d_b2 < best.0 {
        best = (d_b2, qa2, b2);
    }
    best
}

fn insert_contact_dedup(
    out: &mut [PairContact; 3],
    count: &mut usize,
    cand: PairContact,
) {
    let cand_tau = cand.rel_a.x * cand.ny - cand.rel_a.y * cand.nx;
    for slot in out.iter_mut().take(*count) {
        let dot = slot.nx * cand.nx + slot.ny * cand.ny;
        let slot_tau = slot.rel_a.x * slot.ny - slot.rel_a.y * slot.nx;
        if dot > 0.906 && (slot_tau - cand_tau).abs() < 18.0 {
            if cand.signed_gap < slot.signed_gap {
                *slot = cand;
            }
            return;
        }
    }
    if *count < 3 {
        out[*count] = cand;
        *count += 1;
    } else {
        let mut worst_i = 0usize;
        for k in 1..3 {
            if out[k].signed_gap > out[worst_i].signed_gap {
                worst_i = k;
            }
        }
        if cand.signed_gap < out[worst_i].signed_gap {
            out[worst_i] = cand;
        }
    }
}

/// Extracts up to `3` independent exact separating half-plane contacts (`< horizon` mm) between `a` at `(0,0)`
/// and `b` at `(dx64, dy64)` with zero heap allocations. Preserves opposite-end contacts on flush flat edges
/// so 3-DOF rotational QP cannot tilt an edge into a corner.
pub fn collect_pair_contacts(
    a: &ExactShapeRef<'_>,
    b: &ExactShapeRef<'_>,
    dx64: f64,
    dy64: f64,
    horizon: f64,
    out: &mut [PairContact; 3],
) -> usize {
    let dx = dx64 as f32;
    let dy = dy64 as f32;
    let safe_gap = a.entry.safe_gap.max(b.entry.safe_gap);
    let max_reach = safe_gap + horizon.max(0.0);
    let pad = (max_reach as f32) + 4.0 * F32_OUTER_EPS;
    if !a
        .entry
        .raw_aabb
        .intersects_expanded_shifted(pad, b.entry.raw_aabb, dx, dy)
    {
        return 0;
    }

    match (a.entry.is_circle, b.entry.is_circle) {
        (true, true) => {
            let d = dx64.hypot(dy64);
            let exact_dist = d - (a.entry.circle_raw_r + b.entry.circle_raw_r);
            if exact_dist > max_reach {
                return 0;
            }
            let (nx, ny) = if d > 1e-9 {
                ((dx64 / d) as f32, (dy64 / d) as f32)
            } else {
                (1.0, 0.0)
            };
            let ra = a.entry.circle_raw_r as f32;
            let rb = b.entry.circle_raw_r as f32;
            out[0] = PairContact {
                rel_a: Vec2f::new(nx * ra, ny * ra),
                rel_b: Vec2f::new(-nx * rb, -ny * rb),
                nx,
                ny,
                signed_gap: (exact_dist - safe_gap) as f32,
            };
            1
        }
        (false, true) => {
            let na = a.raw_local.len();
            if na < 3 {
                return 0;
            }
            let center = Vec2::new(dx64, dy64);
            let r = b.entry.circle_raw_r;
            let sin_a = a.entry.sin_th;
            let cos_a = a.entry.cos_th;
            let mut count = 0usize;

            if point_in_rotated_local(center, a.raw_local, sin_a, cos_a, Vec2::ZERO) {
                let d = dx.hypot(dy).max(1e-4);
                let (nx, ny) = if dx.abs() + dy.abs() > 1e-4 {
                    (dx / d, dy / d)
                } else {
                    (1.0, 0.0)
                };
                out[0] = PairContact {
                    rel_a: Vec2f::new(dx, dy),
                    rel_b: Vec2f::new(-nx * (r as f32), -ny * (r as f32)),
                    nx,
                    ny,
                    signed_gap: -((r + safe_gap) as f32),
                };
                return 1;
            }

            let max_c_d2 = (r + max_reach) * (r + max_reach);
            for i in 0..na {
                let a1 = rot_pt64(a.raw_local[i], sin_a, cos_a);
                let a2 = rot_pt64(a.raw_local[(i + 1) % na], sin_a, cos_a);
                let ab = a2 - a1;
                let l2 = ab.norm_sq();
                let t = if l2 > 1e-28 {
                    ((center - a1).dot(ab) / l2).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let qa = a1 + ab * t;
                let d2 = center.dist_sq(qa);
                if d2 > max_c_d2 {
                    continue;
                }
                let d = d2.sqrt();
                let (nx, ny) = if d > 1e-9 {
                    (((center.x - qa.x) / d) as f32, ((center.y - qa.y) / d) as f32)
                } else {
                    let el = l2.sqrt().max(1e-9);
                    ((ab.y / el) as f32, (-ab.x / el) as f32)
                };
                let signed_gap = ((d - r) - safe_gap) as f32;
                insert_contact_dedup(
                    out,
                    &mut count,
                    PairContact {
                        rel_a: Vec2f::new(qa.x as f32, qa.y as f32),
                        rel_b: Vec2f::new(-nx * (r as f32), -ny * (r as f32)),
                        nx,
                        ny,
                        signed_gap,
                    },
                );
            }
            count
        }
        (true, false) => {
            let mut rev = [PairContact::default(); 3];
            let n = collect_pair_contacts(b, a, -dx64, -dy64, horizon, &mut rev);
            for k in 0..n {
                out[k] = PairContact {
                    rel_a: rev[k].rel_b,
                    rel_b: rev[k].rel_a,
                    nx: -rev[k].nx,
                    ny: -rev[k].ny,
                    signed_gap: rev[k].signed_gap,
                };
            }
            n
        }
        (false, false) => {
            let na = a.raw_local.len();
            let nb = b.raw_local.len();
            if na < 3 || nb < 3 {
                return 0;
            }
            let shift64 = Vec2::new(dx64, dy64);
            let sin_a = a.entry.sin_th;
            let cos_a = a.entry.cos_th;
            let sin_b = b.entry.sin_th;
            let cos_b = b.entry.cos_th;

            // Check if deeply overlapping (`exact_dist == 0`): extract separating SAT axes from overlapping ConvexPartf pairs
            let dist0 = exact_poly_poly_dist_upto::<true>(a, b, dx64, dy64, 1e-5);
            let mut count = 0usize;
            if dist0 <= 1e-5 {
                for ia in 0..(a.entry.n_parts as usize) {
                    let ca = &a.entry.parts[ia];
                    for jb in 0..(b.entry.n_parts as usize) {
                        let cb = &b.entry.parts[jb];
                        let (ov, nx, ny) = convex_part_sat_axis(ca, cb, dx, dy);
                        if ov <= 0.0 {
                            continue;
                        }
                        // Support vertices along `n` on `ca` and `-n` on `cb`
                        let mut best_a = Vec2f::new(ca.vx[0], ca.vy[0]);
                        let mut max_pa = f32::NEG_INFINITY;
                        for k in 0..(ca.len as usize) {
                            let p = ca.vx[k] * nx + ca.vy[k] * ny;
                            if p > max_pa {
                                max_pa = p;
                                best_a = Vec2f::new(ca.vx[k], ca.vy[k]);
                            }
                        }
                        let mut best_b = Vec2f::new(cb.vx[0], cb.vy[0]);
                        let mut min_pb = f32::INFINITY;
                        for k in 0..(cb.len as usize) {
                            let p = cb.vx[k] * nx + cb.vy[k] * ny;
                            if p < min_pb {
                                min_pb = p;
                                best_b = Vec2f::new(cb.vx[k], cb.vy[k]);
                            }
                        }
                        insert_contact_dedup(
                            out,
                            &mut count,
                            PairContact {
                                rel_a: best_a,
                                rel_b: best_b,
                                nx,
                                ny,
                                signed_gap: -ov.max(0.02),
                            },
                        );
                    }
                }
                if count > 0 {
                    return count;
                }
            }

            // Separated boundary contacts (`0 < exact_dist <= max_reach`) accelerated by `EdgeChunkf`
            let cut_f = (max_reach as f32) + 4.0 * F32_OUTER_EPS;
            let cut_f_sq = cut_f * cut_f;
            let max_d2 = max_reach * max_reach;

            if !a.chunks.is_empty() && !b.chunks.is_empty() {
                for ca in a.chunks {
                    for cb in b.chunks {
                        if ca.aabb.min_dist_sq_shifted(cb.aabb, dx, dy) > cut_f_sq {
                            continue;
                        }
                        let mut best_chunk: Option<(f64, Vec2, Vec2, Vec2)> = None;
                        for i in (ca.start as usize)..(ca.end as usize) {
                            let a1 = rot_pt64(a.raw_local[i], sin_a, cos_a);
                            let a2 = rot_pt64(a.raw_local[(i + 1) % na], sin_a, cos_a);
                            let ea = a2 - a1;
                            for j in (cb.start as usize)..(cb.end as usize) {
                                let b1 = rot_pt64(b.raw_local[j], sin_b, cos_b) + shift64;
                                let b2 = rot_pt64(b.raw_local[(j + 1) % nb], sin_b, cos_b) + shift64;
                                let (d2, qa, qb) = closest_pts_on_segments(a1, a2, b1, b2);
                                if d2 <= max_d2
                                    && best_chunk.as_ref().is_none_or(|(bd, _, _, _)| d2 < *bd)
                                {
                                    best_chunk = Some((d2, qa, qb, ea));
                                }
                            }
                        }
                        if let Some((d2, qa, qb, ea)) = best_chunk {
                            let d = d2.sqrt();
                            let (nx, ny) = if d > 1e-8 {
                                (((qb.x - qa.x) / d) as f32, ((qb.y - qa.y) / d) as f32)
                            } else {
                                let el = ea.norm().max(1e-9);
                                ((ea.y / el) as f32, (-ea.x / el) as f32)
                            };
                            insert_contact_dedup(
                                out,
                                &mut count,
                                PairContact {
                                    rel_a: Vec2f::new(qa.x as f32, qa.y as f32),
                                    rel_b: Vec2f::new((qb.x - dx64) as f32, (qb.y - dy64) as f32),
                                    nx,
                                    ny,
                                    signed_gap: (d - safe_gap) as f32,
                                },
                            );
                        }
                    }
                }
            }
            count
        }
    }
}

/// Precompiled piece geometry + `RotationBank` (`1` entry for circles, `<= 96` entries for polygons),
/// backed by flat contiguous `exact_verts_flat` and `exact_chunks_flat` arrays (`0` heap allocations in `RotEntry`).
#[derive(Clone, Debug)]
pub struct CompiledPiece {
    pub spec_idx: usize,
    pub pivot: Vec2,
    pub area: f64,
    pub bounding_radius: f32,
    pub is_circle: bool,
    pub is_discrete_rot: bool,
    pub circle_radius: f64,
    pub safe_gap: f64,
    pub surrogate: Option<ConcaveSurrogate>,
    pub local_poles: PolesSoa,
    pub rot_bank: Vec<RotEntry>,
    pub exact_verts_flat: Vec<Vec2f>,
    pub exact_chunks_flat: Vec<EdgeChunkf>,
}

impl CompiledPiece {
    pub fn compile(
        prep: &PreparedProblem,
        spec_idx: usize,
        safe_gap: f64,
        float_pad: f64,
        uniform_bins: usize,
    ) -> Self {
        let pp = &prep.pieces[spec_idx];
        let spec = &prep.problem.pieces[spec_idx];
        match &spec.shape {
            Shape::Circle { radius } => {
                let entry = RotEntry::build_circle(spec_idx as u16, *radius, safe_gap, float_pad);
                Self {
                    spec_idx,
                    pivot: pp.pivot,
                    area: pp.area,
                    bounding_radius: entry.circle_surr_r,
                    is_circle: true,
                    is_discrete_rot: true,
                    circle_radius: *radius,
                    safe_gap,
                    surrogate: None,
                    local_poles: pp.poles.clone(),
                    rot_bank: vec![entry],
                    exact_verts_flat: Vec::new(),
                    exact_chunks_flat: Vec::new(),
                }
            }
            Shape::Polygon { .. } => {
                let local_pts: Vec<Vec2> = pp.clean_poly.iter().map(|&v| v - pp.pivot).collect();
                let mut local_poles = pp.poles.clone();
                for i in 0..local_poles.len() {
                    local_poles.xs[i] -= pp.pivot.x;
                    local_poles.ys[i] -= pp.pivot.y;
                }
                let surr = ConcaveSurrogate::compile_polygon(&local_pts, safe_gap, float_pad);

                let mut angles: Vec<f64> = Vec::with_capacity(uniform_bins + 32);
                let push_uniq = |list: &mut Vec<f64>, raw: f64| {
                    let a = raw.rem_euclid(TAU);
                    if !list.iter().any(|&e| {
                        let d = (e - a).abs();
                        d < 0.012 || (TAU - d) < 0.012
                    }) {
                        list.push(a);
                    }
                };

                let mut is_discrete_rot = false;
                match prep.problem.constraints.effective_rotation_for(spec_idx) {
                    RotationPolicy::AllowedAnglesRad(allowed) if !allowed.is_empty() => {
                        is_discrete_rot = true;
                        for &a in allowed {
                            push_uniq(&mut angles, a);
                        }
                    }
                    _ => {
                        for &a in &[
                            0.0,
                            std::f64::consts::FRAC_PI_2,
                            std::f64::consts::PI,
                            3.0 * std::f64::consts::FRAC_PI_2,
                        ] {
                            push_uniq(&mut angles, a);
                        }
                        if let Some(sp) = &pp.self_pair {
                            push_uniq(&mut angles, sp.base_theta);
                            push_uniq(&mut angles, sp.partner_theta);
                        }
                        for &a in &pp.continuous_pair_angles {
                            push_uniq(&mut angles, a);
                        }
                        for &a in &pp.candidate_angles {
                            push_uniq(&mut angles, a);
                        }
                        let bins = uniform_bins.max(16);
                        for k in 0..bins {
                            push_uniq(&mut angles, TAU * (k as f64) / (bins as f64));
                        }
                    }
                }
                if angles.is_empty() {
                    angles.push(0.0);
                }

                let nv = surr.raw_local.len();
                let nc = num_exact_chunks(nv);
                let mut exact_verts_flat = Vec::with_capacity(angles.len() * (nv + 1));
                let mut exact_chunks_flat = Vec::with_capacity(angles.len() * nc);
                let mut rot_bank = Vec::with_capacity(angles.len());

                for ang in angles {
                    let mut entry = RotEntry::build_polygon(
                        spec_idx as u16,
                        BANK_PIECE,
                        &surr,
                        &local_poles,
                        safe_gap,
                        ang,
                    );
                    let (vs, vl, cs, cl) = populate_exact_rotated_slices(
                        &surr.raw_local,
                        entry.sin_th,
                        entry.cos_th,
                        &mut exact_verts_flat,
                        &mut exact_chunks_flat,
                    );
                    entry.verts_start = vs;
                    entry.verts_len = vl;
                    entry.chunks_start = cs;
                    entry.chunks_len = cl;
                    rot_bank.push(entry);
                }

                Self {
                    spec_idx,
                    pivot: pp.pivot,
                    area: pp.area,
                    bounding_radius: (pp.bounding_radius + surr.expand_radius) as f32
                        + F32_OUTER_EPS,
                    is_circle: false,
                    is_discrete_rot,
                    circle_radius: 0.0,
                    safe_gap,
                    surrogate: Some(surr),
                    local_poles,
                    rot_bank,
                    exact_verts_flat,
                    exact_chunks_flat,
                }
            }
        }
    }

    #[inline]
    pub fn raw_local_slice(&self) -> &[Vec2] {
        match &self.surrogate {
            Some(s) => &s.raw_local,
            None => &[],
        }
    }

    #[inline]
    pub fn shape_ref_rot(&self, rot_idx: usize) -> ExactShapeRef<'_> {
        let entry = &self.rot_bank[rot_idx];
        if self.is_circle || entry.verts_len == 0 {
            ExactShapeRef {
                entry,
                verts: &[],
                chunks: &[],
                raw_local: &[],
            }
        } else {
            let vs = entry.verts_start as usize;
            let vl = entry.verts_len as usize;
            let cs = entry.chunks_start as usize;
            let cl = entry.chunks_len as usize;
            ExactShapeRef {
                entry,
                verts: &self.exact_verts_flat[vs..vs + vl + 1],
                chunks: &self.exact_chunks_flat[cs..cs + cl],
                raw_local: self.raw_local_slice(),
            }
        }
    }

    /// Builds a stack-allocated `RotEntry` for an arbitrary continuous angle `theta_rad` (`0` heap allocations).
    #[inline]
    pub fn entry_at_angle(&self, theta_rad: f64) -> RotEntry {
        if self.is_circle {
            return self.rot_bank[0];
        }
        let surr = self.surrogate.as_ref().expect("polygon has surrogate");
        RotEntry::build_polygon(
            self.spec_idx as u16,
            BANK_STACK_TEMP,
            surr,
            &self.local_poles,
            self.safe_gap,
            theta_rad,
        )
    }

    /// Finds the nearest pre-baked rotation index in `rot_bank` to `theta_rad`.
    #[inline]
    pub fn nearest_rot_idx(&self, theta_rad: f64) -> u16 {
        if self.rot_bank.len() <= 1 {
            return 0;
        }
        let t = theta_rad.rem_euclid(TAU);
        let mut best_i = 0usize;
        let mut best_d = f64::INFINITY;
        for (i, e) in self.rot_bank.iter().enumerate() {
            let diff = (e.theta_rad - t).abs();
            let d = diff.min(TAU - diff);
            if d < best_d {
                best_d = d;
                best_i = i;
            }
        }
        best_i as u16
    }
}

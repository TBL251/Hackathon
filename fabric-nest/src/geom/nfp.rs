use std::collections::HashMap;
use std::f64::consts::{PI, TAU};
use std::sync::{Arc, RwLock};

use crate::geom::{clean_collinear, polygon_signed_area, Aabb, Vec2};
use crate::model::Shape;
use crate::solver::{PlacedInstance, PreparedProblem};
use crate::spatial::SpatialIndex;

const ANG_BINS_U32: u32 = 6_283_184;
const ANG_BINS_F64: f64 = 6_283_184.0;
const MAX_BEVEL_STEP_RAD: f64 = PI / 6.0; // 30 deg -> max corner excess <= 0.0353 * gap

#[inline]
pub fn quantize_nfp_angle(is_circle: bool, theta: f64) -> (u32, f64) {
    if is_circle {
        return (0, 0.0);
    }
    let t = theta.rem_euclid(TAU);
    let q = ((t / TAU) * ANG_BINS_F64).round() as u32 % ANG_BINS_U32;
    let snapped = (q as f64 / ANG_BINS_F64) * TAU;
    (q, snapped)
}

#[inline]
fn rotate_vec(v: Vec2, sin: f64, cos: f64) -> Vec2 {
    Vec2::new(cos * v.x - sin * v.y, sin * v.x + cos * v.y)
}

#[inline]
fn interp_monotone_chain_x(chain: &[Vec2], dy: f64, take_max: bool) -> f64 {
    if chain.is_empty() {
        return 0.0;
    }
    if dy <= chain[0].y {
        return chain[0].x;
    }
    let last = chain[chain.len() - 1];
    if dy >= last.y {
        return last.x;
    }
    for seg in chain.windows(2) {
        let a = seg[0];
        let b = seg[1];
        let span_y = b.y - a.y;
        if span_y.abs() <= 1e-12 {
            if (dy - a.y).abs() <= 1e-9 {
                return if take_max { a.x.max(b.x) } else { a.x.min(b.x) };
            }
            continue;
        }
        if dy >= a.y && dy <= b.y {
            let t = (dy - a.y) / span_y;
            return a.x + t * (b.x - a.x);
        }
    }
    last.x
}

/// Outer-beveled CCW convex polygon representing one part of a gap-safe NFP (`M_0 (+) D(0, r)`).
#[derive(Clone, Debug)]
pub struct ConvexNfpPart {
    pub verts_ccw: Vec<Vec2>,
    pub aabb: Aabb,
    /// Monotone Y-ascending left boundary (`y_min -> y_max`, minimum `x`).
    pub left_chain: Vec<Vec2>,
    /// Monotone Y-ascending right boundary (`y_min -> y_max`, maximum `x`).
    pub right_chain: Vec<Vec2>,
}

impl ConvexNfpPart {
    pub fn from_ccw(mut verts_ccw: Vec<Vec2>) -> Option<Self> {
        verts_ccw = clean_collinear(&verts_ccw, 1e-9);
        let k = verts_ccw.len();
        if k < 3 {
            return None;
        }
        if polygon_signed_area(&verts_ccw) < 0.0 {
            verts_ccw.reverse();
        }
        let aabb = Aabb::from_points(&verts_ccw);

        let mut bot_left = 0usize;
        let mut bot_right = 0usize;
        let mut top_left = 0usize;
        let mut top_right = 0usize;
        for (i, &p) in verts_ccw.iter().enumerate().skip(1) {
            if (p.y, p.x) < (verts_ccw[bot_left].y, verts_ccw[bot_left].x) {
                bot_left = i;
            }
            if p.y < verts_ccw[bot_right].y
                || (p.y == verts_ccw[bot_right].y && p.x > verts_ccw[bot_right].x)
            {
                bot_right = i;
            }
            if p.y > verts_ccw[top_left].y
                || (p.y == verts_ccw[top_left].y && p.x < verts_ccw[top_left].x)
            {
                top_left = i;
            }
            if (p.y, p.x) > (verts_ccw[top_right].y, verts_ccw[top_right].x) {
                top_right = i;
            }
        }

        // CCW walk from `bot_right` to `top_right` ascends the right boundary
        let mut right_chain = Vec::with_capacity(k / 2 + 2);
        let mut cur = bot_right;
        for _ in 0..=k {
            let p = verts_ccw[cur];
            if right_chain.last().is_none_or(|prev: &Vec2| p.y >= prev.y - 1e-12) {
                right_chain.push(p);
            }
            if cur == top_right {
                break;
            }
            cur = (cur + 1) % k;
        }

        // CW walk from `bot_left` to `top_left` ascends the left boundary
        let mut left_chain = Vec::with_capacity(k / 2 + 2);
        let mut cur_l = bot_left;
        for _ in 0..=k {
            let p = verts_ccw[cur_l];
            if left_chain.last().is_none_or(|prev: &Vec2| p.y >= prev.y - 1e-12) {
                left_chain.push(p);
            }
            if cur_l == top_left {
                break;
            }
            cur_l = (cur_l + k - 1) % k;
        }

        Some(Self {
            verts_ccw,
            aabb,
            left_chain,
            right_chain,
        })
    }

    /// Open horizontal forbidden interval `(x_enter, x_exit)` at `dy = piv_b.y - piv_a.y`.
    /// Grazing contact at `dy == min_y` or `dy == max_y` is permitted because `verts_ccw` already encloses `safe_gap`.
    #[inline]
    pub fn forbidden_x_at_y(&self, dy: f64) -> Option<(f64, f64)> {
        const EPS_Y: f64 = 1e-9;
        if dy <= self.aabb.min_y + EPS_Y || dy >= self.aabb.max_y - EPS_Y {
            return None;
        }
        let xl = interp_monotone_chain_x(&self.left_chain, dy, false);
        let xr = interp_monotone_chain_x(&self.right_chain, dy, true);
        if xr > xl + 1e-9 {
            Some((xl, xr))
        } else {
            None
        }
    }

    /// Returns `true` iff `pt` lies strictly inside this outer-dilated NFP polygon (`> 1e-8 mm` inside every edge).
    #[inline]
    pub fn contains_interior(&self, pt: Vec2) -> bool {
        if !self.aabb.contains_point(pt) {
            return false;
        }
        let n = self.verts_ccw.len();
        for i in 0..n {
            let a = self.verts_ccw[i];
            let b = self.verts_ccw[(i + 1) % n];
            let e = b - a;
            if e.cross(pt - a) <= 1e-8 * e.norm().max(1.0) {
                return false;
            }
        }
        true
    }
}

#[derive(Clone, Debug)]
pub struct DecomposedNfp {
    pub parts: Vec<ConvexNfpPart>,
    pub full_aabb: Aabb,
}

impl DecomposedNfp {
    #[inline]
    pub fn contains_interior(&self, delta: Vec2) -> bool {
        self.full_aabb.contains_point(delta)
            && self.parts.iter().any(|p| p.contains_interior(delta))
    }
}

/// Linear-time Minkowski sum `P (+) Q` of two CCW convex polygons.
pub fn minkowski_sum_convex_ccw(p: &[Vec2], q: &[Vec2]) -> Vec<Vec2> {
    let n = p.len();
    let m = q.len();
    if n == 0 || m == 0 {
        return Vec::new();
    }
    let lowest_idx = |poly: &[Vec2]| -> usize {
        let mut idx = 0usize;
        for (i, v) in poly.iter().enumerate().skip(1) {
            if v.y < poly[idx].y || (v.y == poly[idx].y && v.x < poly[idx].x) {
                idx = i;
            }
        }
        idx
    };
    let i0 = lowest_idx(p);
    let j0 = lowest_idx(q);

    let edge_angles = |poly: &[Vec2], start: usize| -> Vec<f64> {
        let len = poly.len();
        let mut angs = Vec::with_capacity(len);
        for k in 0..len {
            let e = poly[(start + k + 1) % len] - poly[(start + k) % len];
            let mut a = e.y.atan2(e.x);
            if k == 0 && e.y.abs() <= 1e-13 && e.x >= 0.0 {
                a = 0.0;
            } else if a < 0.0 {
                a += TAU;
            }
            if let Some(&prev) = angs.last() {
                if a < prev {
                    a = prev;
                }
            }
            angs.push(a);
        }
        angs
    };
    let ang_p = edge_angles(p, i0);
    let ang_q = edge_angles(q, j0);

    let mut out = Vec::with_capacity(n + m);
    let mut i = 0usize;
    let mut j = 0usize;
    while i < n || j < m {
        out.push(p[(i0 + i) % n] + q[(j0 + j) % m]);
        if i == n {
            j += 1;
        } else if j == m {
            i += 1;
        } else {
            let ap = ang_p[i];
            let aq = ang_q[j];
            if (ap - aq).abs() <= 1e-11 {
                i += 1;
                j += 1;
            } else if ap < aq {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    out
}

/// Closed-form outer-circumscribed polygon dilation enclosing `poly (+) D(0, radius)` with ZERO gap under-approximation.
pub fn dilate_convex_ccw_outer(poly: &[Vec2], radius: f64) -> Vec<Vec2> {
    let clean = clean_collinear(poly, 1e-9);
    let k = clean.len();
    if k < 3 || radius <= 0.0 {
        return clean;
    }
    let mut normals = Vec::with_capacity(k);
    for i in 0..k {
        let e = clean[(i + 1) % k] - clean[i];
        let len = e.norm().max(1e-12);
        // Outward normal of CCW edge `(e.x, e.y)` is `(e.y, -e.x) / len`
        normals.push((-e.x / len).atan2(e.y / len));
    }
    let max_step = if radius <= 2.5 {
        std::f64::consts::FRAC_PI_4
    } else {
        MAX_BEVEL_STEP_RAD
    };
    let mut out = Vec::with_capacity(k * 3);
    for i in 0..k {
        let a0 = normals[(i + k - 1) % k];
        let a1 = normals[i];
        let mut da = (a1 - a0).rem_euclid(TAU);
        if da > PI + 1e-6 {
            da = 0.0;
        }
        let steps = ((da / max_step).ceil() as usize).max(1);
        let step_ang = da / (steps as f64);
        let r_circum = radius / (0.5 * step_ang).cos().max(0.5);
        let v = clean[i];
        for s in 0..steps {
            let ang = a0 + ((s as f64) + 0.5) * step_ang;
            let (sn, cs) = ang.sin_cos();
            out.push(Vec2::new(v.x + r_circum * cs, v.y + r_circum * sn));
        }
    }
    out
}

fn regular_outer_ngon(radius: f64, sides: usize) -> Vec<Vec2> {
    let m = sides.max(8);
    let half = PI / (m as f64);
    let r_circum = radius / half.cos();
    let mut out = Vec::with_capacity(m);
    for s in 0..m {
        let ang = TAU * ((s as f64) / (m as f64));
        let (sn, cs) = ang.sin_cos();
        out.push(Vec2::new(r_circum * cs, r_circum * sn));
    }
    out
}

/// Builds an outer-beveled gap-safe `DecomposedNfp` for fixed piece `spec_a` at `theta_a` and moving `spec_b` at `theta_b`.
pub fn build_decomposed_nfp(
    prep: &PreparedProblem,
    spec_a: usize,
    theta_a: f64,
    spec_b: usize,
    theta_b: f64,
    safe_gap: f64,
    ang_quant_pad: f64,
) -> DecomposedNfp {
    let pa = &prep.pieces[spec_a];
    let pb = &prep.pieces[spec_b];
    let g = safe_gap.max(0.0) + ang_quant_pad + 3e-4;
    let (sa, ca) = theta_a.sin_cos();
    let (sb, cb) = theta_b.sin_cos();

    let mut parts = Vec::new();
    let mut full_aabb = Aabb::EMPTY;

    match (
        &prep.problem.pieces[spec_a].shape,
        &prep.problem.pieces[spec_b].shape,
    ) {
        (Shape::Polygon { .. }, Shape::Polygon { .. }) => {
            let rot_a: Vec<Vec<Vec2>> = pa
                .convex_parts_local
                .iter()
                .map(|part| part.iter().map(|&v| rotate_vec(v, sa, ca)).collect())
                .collect();
            // Negate rotated `B` (`-R(theta_b) * C_b`), which preserves CCW orientation since det(-I) = +1
            let neg_rot_b: Vec<Vec<Vec2>> = pb
                .convex_parts_local
                .iter()
                .map(|part| {
                    part.iter()
                        .map(|&v| {
                            let r = rotate_vec(v, sb, cb);
                            Vec2::new(-r.x, -r.y)
                        })
                        .collect()
                })
                .collect();

            parts.reserve(rot_a.len() * neg_rot_b.len());
            for ca_pts in &rot_a {
                for nb_pts in &neg_rot_b {
                    let m0 = minkowski_sum_convex_ccw(ca_pts, nb_pts);
                    let outer = dilate_convex_ccw_outer(&m0, g);
                    if let Some(cpart) = ConvexNfpPart::from_ccw(outer) {
                        full_aabb = full_aabb.union(cpart.aabb);
                        parts.push(cpart);
                    }
                }
            }
        }
        (Shape::Polygon { .. }, Shape::Circle { radius: rb }) => {
            let r_tot = *rb + g;
            parts.reserve(pa.convex_parts_local.len());
            for part in &pa.convex_parts_local {
                let rot_part: Vec<Vec2> = part.iter().map(|&v| rotate_vec(v, sa, ca)).collect();
                let outer = dilate_convex_ccw_outer(&rot_part, r_tot);
                if let Some(cpart) = ConvexNfpPart::from_ccw(outer) {
                    full_aabb = full_aabb.union(cpart.aabb);
                    parts.push(cpart);
                }
            }
        }
        (Shape::Circle { radius: ra }, Shape::Polygon { .. }) => {
            let r_tot = *ra + g;
            parts.reserve(pb.convex_parts_local.len());
            for part in &pb.convex_parts_local {
                let neg_part: Vec<Vec2> = part
                    .iter()
                    .map(|&v| {
                        let r = rotate_vec(v, sb, cb);
                        Vec2::new(-r.x, -r.y)
                    })
                    .collect();
                let outer = dilate_convex_ccw_outer(&neg_part, r_tot);
                if let Some(cpart) = ConvexNfpPart::from_ccw(outer) {
                    full_aabb = full_aabb.union(cpart.aabb);
                    parts.push(cpart);
                }
            }
        }
        (Shape::Circle { radius: ra }, Shape::Circle { radius: rb }) => {
            let r_tot = *ra + *rb + g;
            let outer = regular_outer_ngon(r_tot, 24);
            if let Some(cpart) = ConvexNfpPart::from_ccw(outer) {
                full_aabb = cpart.aabb;
                parts.push(cpart);
            }
        }
    }

    DecomposedNfp { parts, full_aabb }
}

#[derive(Copy, Clone, Hash, PartialEq, Eq, Debug)]
pub struct NfpKey {
    pub spec_a: u16,
    pub spec_b: u16,
    pub ang_a_q: u32,
    pub ang_b_q: u32,
    pub gap_um: u32,
}

const NFP_CACHE_MAX_BYTES: usize = 64 << 20; // Hard 64 MiB cap across two generations (32 MiB per gen)

struct NfpGenStore {
    gen0: HashMap<NfpKey, Arc<DecomposedNfp>>,
    gen1: HashMap<NfpKey, Arc<DecomposedNfp>>,
    gen0_bytes: usize,
}

impl DecomposedNfp {
    #[inline]
    pub fn approx_heap_bytes(&self) -> usize {
        let mut bytes = std::mem::size_of::<Self>() + self.parts.capacity() * std::mem::size_of::<ConvexNfpPart>();
        for p in &self.parts {
            bytes += (p.verts_ccw.capacity() + p.left_chain.capacity() + p.right_chain.capacity())
                * std::mem::size_of::<Vec2>();
        }
        bytes
    }
}

/// Thread-safe two-generation byte-bounded cache of gap-safe `DecomposedNfp`s.
pub struct NfpCache {
    store: RwLock<NfpGenStore>,
    max_entries: usize,
    max_bytes: usize,
}

impl Default for NfpCache {
    fn default() -> Self {
        Self::new(8_192)
    }
}

impl NfpCache {
    pub fn new(max_entries: usize) -> Self {
        Self::with_limits(max_entries, NFP_CACHE_MAX_BYTES)
    }

    pub fn with_limits(max_entries: usize, max_bytes: usize) -> Self {
        let cap = max_entries.max(64);
        let half = (cap / 2).max(32);
        Self {
            store: RwLock::new(NfpGenStore {
                gen0: HashMap::with_capacity(half.min(1_024)),
                gen1: HashMap::new(),
                gen0_bytes: 0,
            }),
            max_entries: cap,
            max_bytes: max_bytes.max(1 << 20),
        }
    }

    pub fn approx_bytes(&self) -> usize {
        if let Ok(g) = self.store.read() {
            let g1: usize = g.gen1.values().map(|v| v.approx_heap_bytes()).sum();
            g.gen0_bytes + g1
        } else {
            0
        }
    }

    pub fn get_or_compute(
        &self,
        prep: &PreparedProblem,
        spec_a: usize,
        theta_a: f64,
        spec_b: usize,
        theta_b: f64,
        safe_gap: f64,
    ) -> Arc<DecomposedNfp> {
        let is_ca = matches!(prep.problem.pieces[spec_a].shape, Shape::Circle { .. });
        let is_cb = matches!(prep.problem.pieces[spec_b].shape, Shape::Circle { .. });
        let (qa, snap_a) = quantize_nfp_angle(is_ca, theta_a);
        let (qb, snap_b) = quantize_nfp_angle(is_cb, theta_b);
        let gap_um = (safe_gap.max(0.0) * 1_000.0).ceil() as u32;
        let key = NfpKey {
            spec_a: spec_a as u16,
            spec_b: spec_b as u16,
            ang_a_q: qa,
            ang_b_q: qb,
            gap_um,
        };

        if let Ok(guard) = self.store.read() {
            if let Some(hit) = guard.gen0.get(&key).or_else(|| guard.gen1.get(&key)) {
                return Arc::clone(hit);
            }
        }

        // Max angular bin half-width `PI / ANG_BINS_F64 ~ 5e-7 rad` -> `< 0.001 mm` conservative pad
        let half_bin = PI / ANG_BINS_F64;
        let quant_pad = half_bin
            * ((if is_ca { 0.0 } else { prep.pieces[spec_a].bounding_radius })
                + (if is_cb { 0.0 } else { prep.pieces[spec_b].bounding_radius }));
        let gap_eff = (gap_um as f64) * 1e-3;
        let built = Arc::new(build_decomposed_nfp(
            prep, spec_a, snap_a, spec_b, snap_b, gap_eff, quant_pad,
        ));
        let entry_bytes = built.approx_heap_bytes() + 64;

        if let Ok(mut wguard) = self.store.write() {
            if let Some(existing) = wguard.gen0.get(&key) {
                return Arc::clone(existing);
            }
            if let Some(existing) = wguard.gen1.remove(&key) {
                wguard.gen0_bytes += existing.approx_heap_bytes() + 64;
                wguard.gen0.insert(key, Arc::clone(&existing));
                return existing;
            }
            let half_entries = (self.max_entries / 2).max(32);
            let half_bytes = self.max_bytes / 2;
            if wguard.gen0.len() >= half_entries || wguard.gen0_bytes + entry_bytes > half_bytes {
                let promoted = std::mem::replace(
                    &mut wguard.gen0,
                    HashMap::with_capacity(half_entries.min(1_024)),
                );
                wguard.gen1 = promoted;
                wguard.gen0_bytes = 0;
            }
            wguard.gen0_bytes += entry_bytes;
            wguard.gen0.insert(key, Arc::clone(&built));
        }
        built
    }
}

/// Exact 1D horizontal ray solver returning the minimum feasible `piv_b.x in [x_min, x_max]` at `piv_b.y = piv_b_y`.
/// `b_local_aabb` is the AABB of `B(moving_theta)` relative to `piv_b = (0, 0)`.
#[allow(clippy::too_many_arguments)]
pub fn leftmost_feasible_x_nfp(
    prep: &PreparedProblem,
    nfp_cache: &NfpCache,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    moving_spec: usize,
    moving_theta: f64,
    b_local_aabb: Aabb,
    piv_b_y: f64,
    x_min: f64,
    x_max: f64,
    safe_gap: f64,
    scratch_cands: &mut Vec<usize>,
    scratch_intervals: &mut Vec<(f64, f64)>,
) -> Option<f64> {
    if x_min > x_max + 1e-9 {
        return None;
    }
    let x_max_eff = x_max.max(x_min);
    if placed.is_empty() {
        return Some(x_min);
    }

    let pad = safe_gap + 0.08;
    let swept = Aabb {
        min_x: x_min + b_local_aabb.min_x - pad,
        max_x: x_max_eff + b_local_aabb.max_x + pad,
        min_y: piv_b_y + b_local_aabb.min_y - pad,
        max_y: piv_b_y + b_local_aabb.max_y + pad,
    };
    grid.query(swept, usize::MAX, scratch_cands);
    if scratch_cands.is_empty() {
        return Some(x_min);
    }

    scratch_intervals.clear();
    let by_lo = piv_b_y + b_local_aabb.min_y - pad;
    let by_hi = piv_b_y + b_local_aabb.max_y + pad;

    for &nid in scratch_cands.iter() {
        let obs = &placed[nid];
        if obs.aabb.max_y < by_lo || obs.aabb.min_y > by_hi {
            continue;
        }
        let nfp = nfp_cache.get_or_compute(
            prep,
            obs.spec_idx,
            obs.tf.theta,
            moving_spec,
            moving_theta,
            safe_gap,
        );
        let dy = piv_b_y - obs.world_center.y;
        if dy <= nfp.full_aabb.min_y + 1e-9 || dy >= nfp.full_aabb.max_y - 1e-9 {
            continue;
        }
        let ox = obs.world_center.x;
        if ox + nfp.full_aabb.max_x <= x_min + 1e-9 || ox + nfp.full_aabb.min_x >= x_max_eff + 1.0 {
            continue;
        }
        for part in &nfp.parts {
            if let Some((xl, xr)) = part.forbidden_x_at_y(dy) {
                let lo = ox + xl;
                let hi = ox + xr;
                if hi > x_min + 1e-9 && lo <= x_max_eff + 1.0 {
                    scratch_intervals.push((lo, hi));
                }
            }
        }
    }

    if scratch_intervals.is_empty() {
        return Some(x_min);
    }
    scratch_intervals.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

    let mut cur_x = x_min;
    for &(lo, hi) in scratch_intervals.iter() {
        if lo > cur_x + 1e-9 {
            break;
        }
        if hi > cur_x {
            cur_x = hi;
            if cur_x > x_max_eff {
                return None;
            }
        }
    }
    if cur_x <= x_max_eff {
        Some(cur_x)
    } else {
        None
    }
}

/// Collects exact NFP vertical tangency `piv_b.y` coordinates (`[y_min, y_max]`) against obstacles in `[x_lo, x_hi]`.
#[allow(clippy::too_many_arguments)]
pub fn collect_nfp_contact_ys(
    prep: &PreparedProblem,
    nfp_cache: &NfpCache,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    moving_spec: usize,
    moving_theta: f64,
    b_local_aabb: Aabb,
    x_lo: f64,
    x_hi: f64,
    y_min: f64,
    y_max: f64,
    safe_gap: f64,
    max_ys: usize,
    scratch_cands: &mut Vec<usize>,
    out_ys: &mut Vec<f64>,
) {
    if placed.is_empty() || y_min > y_max || max_ys == 0 {
        return;
    }
    let pad = safe_gap + 0.1;
    let qbox = Aabb {
        min_x: x_lo + b_local_aabb.min_x - pad,
        max_x: x_hi + b_local_aabb.max_x + pad,
        min_y: 0.0,
        max_y: prep.problem.width,
    };
    grid.query(qbox, 48, scratch_cands);
    for &nid in scratch_cands.iter() {
        if out_ys.len() >= max_ys {
            break;
        }
        let obs = &placed[nid];
        let nfp = nfp_cache.get_or_compute(
            prep,
            obs.spec_idx,
            obs.tf.theta,
            moving_spec,
            moving_theta,
            safe_gap,
        );
        let oy = obs.world_center.y;
        for cand_y in [oy + nfp.full_aabb.min_y - 1e-5, oy + nfp.full_aabb.max_y + 1e-5] {
            if cand_y >= y_min
                && cand_y <= y_max
                && !out_ys.iter().any(|&e| (e - cand_y).abs() <= 0.75)
            {
                out_ys.push(cand_y);
            }
        }
        if nfp.parts.len() > 1 {
            for part in nfp.parts.iter().take(4) {
                for cand_y in [oy + part.aabb.min_y - 1e-5, oy + part.aabb.max_y + 1e-5] {
                    if cand_y >= y_min
                        && cand_y <= y_max
                        && !out_ys.iter().any(|&e| (e - cand_y).abs() <= 0.75)
                    {
                        out_ys.push(cand_y);
                        if out_ys.len() >= max_ys {
                            break;
                        }
                    }
                }
            }
        }
    }
}

#[inline]
fn segment_intersect_point(a1: Vec2, a2: Vec2, b1: Vec2, b2: Vec2) -> Option<Vec2> {
    let r = a2 - a1;
    let s = b2 - b1;
    let denom = r.cross(s);
    if denom.abs() <= 1e-12 {
        return None;
    }
    let qp = b1 - a1;
    let t = qp.cross(s) / denom;
    let u = qp.cross(r) / denom;
    if (-1e-9..=1.0 + 1e-9).contains(&t) && (-1e-9..=1.0 + 1e-9).contains(&u) {
        Some(a1 + r * t.clamp(0.0, 1.0))
    } else {
        None
    }
}

fn push_ifp_segment_crossings(p1: Vec2, p2: Vec2, ifp: Aabb, out: &mut Vec<Vec2>) {
    let dx = p2.x - p1.x;
    if dx.abs() > 1e-12 {
        for bx in [ifp.min_x, ifp.max_x] {
            let t = (bx - p1.x) / dx;
            if (0.0..=1.0).contains(&t) {
                let y = p1.y + t * (p2.y - p1.y);
                if y >= ifp.min_y - 1e-7 && y <= ifp.max_y + 1e-7 {
                    out.push(Vec2::new(bx, y.clamp(ifp.min_y, ifp.max_y)));
                }
            }
        }
    }
    let dy = p2.y - p1.y;
    if dy.abs() > 1e-12 {
        for by in [ifp.min_y, ifp.max_y] {
            let t = (by - p1.y) / dy;
            if (0.0..=1.0).contains(&t) {
                let x = p1.x + t * (p2.x - p1.x);
                if x >= ifp.min_x - 1e-7 && x <= ifp.max_x + 1e-7 {
                    out.push(Vec2::new(x.clamp(ifp.min_x, ifp.max_x), by));
                }
            }
        }
    }
}

/// Generates valid 2D orbital contact pivot positions `piv_b` inside `region` (world region box for shape `B`)
/// against `obs_indices` in `placed`, ordered bottom-leftmost first (`(x, y)`).
#[allow(clippy::too_many_arguments)]
pub fn collect_orbital_contacts_2d(
    prep: &PreparedProblem,
    nfp_cache: &NfpCache,
    placed: &[PlacedInstance],
    obs_indices: &[usize],
    moving_spec: usize,
    moving_theta: f64,
    b_local_aabb: Aabb,
    region: Aabb,
    safe_gap: f64,
    max_candidates: usize,
    out: &mut Vec<Vec2>,
) {
    out.clear();
    if max_candidates == 0 {
        return;
    }
    let ifp = Aabb {
        min_x: region.min_x - b_local_aabb.min_x,
        max_x: region.max_x - b_local_aabb.max_x,
        min_y: region.min_y - b_local_aabb.min_y,
        max_y: region.max_y - b_local_aabb.max_y,
    };
    if ifp.min_x > ifp.max_x + 1e-9 || ifp.min_y > ifp.max_y + 1e-9 {
        return;
    }
    let ifp_clamped = Aabb {
        min_x: ifp.min_x,
        max_x: ifp.max_x.max(ifp.min_x),
        min_y: ifp.min_y,
        max_y: ifp.max_y.max(ifp.min_y),
    };

    let ifp_exp = ifp_clamped.expanded(0.5);
    let mut active: Vec<(Vec2, Arc<DecomposedNfp>, Aabb)> = Vec::with_capacity(obs_indices.len());
    for &oid in obs_indices {
        let obs = &placed[oid];
        let nfp = nfp_cache.get_or_compute(
            prep,
            obs.spec_idx,
            obs.tf.theta,
            moving_spec,
            moving_theta,
            safe_gap,
        );
        let c = obs.world_center;
        let world_nfp_box = Aabb {
            min_x: c.x + nfp.full_aabb.min_x,
            max_x: c.x + nfp.full_aabb.max_x,
            min_y: c.y + nfp.full_aabb.min_y,
            max_y: c.y + nfp.full_aabb.max_y,
        };
        if world_nfp_box.intersects(ifp_exp) {
            active.push((c, nfp, world_nfp_box));
        }
    }

    let mut raw = Vec::with_capacity(64 + active.len() * 16);
    raw.push(Vec2::new(ifp_clamped.min_x, ifp_clamped.min_y));
    raw.push(Vec2::new(ifp_clamped.min_x, ifp_clamped.max_y));
    raw.push(Vec2::new(ifp_clamped.max_x, ifp_clamped.min_y));
    raw.push(Vec2::new(ifp_clamped.max_x, ifp_clamped.max_y));

    for (c, nfp, _) in &active {
        for part in &nfp.parts {
            let nv = part.verts_ccw.len();
            for i in 0..nv {
                let p1 = *c + part.verts_ccw[i];
                let p2 = *c + part.verts_ccw[(i + 1) % nv];
                if ifp_clamped.contains_point(p1) {
                    raw.push(p1);
                }
                push_ifp_segment_crossings(p1, p2, ifp_clamped, &mut raw);
            }
        }
    }

    // Pairwise edge intersections across up to 14 relevant obstacles with hard segment-pair budget
    let pair_lim = active.len().min(14);
    let mut seg_checks = 0usize;
    const MAX_SEG_CHECKS: usize = 90_000;
    'pair_outer: for i in 0..pair_lim {
        let (ci, nfpi, box_i) = &active[i];
        for (cj, nfpj, box_j) in active.iter().take(pair_lim).skip(i + 1) {
            if !box_i.intersects(*box_j) {
                continue;
            }
            for pi in &nfpi.parts {
                let bi = Aabb {
                    min_x: ci.x + pi.aabb.min_x,
                    max_x: ci.x + pi.aabb.max_x,
                    min_y: ci.y + pi.aabb.min_y,
                    max_y: ci.y + pi.aabb.max_y,
                };
                if !bi.intersects(ifp_exp) || !bi.intersects(*box_j) {
                    continue;
                }
                for pj in &nfpj.parts {
                    let bj = Aabb {
                        min_x: cj.x + pj.aabb.min_x,
                        max_x: cj.x + pj.aabb.max_x,
                        min_y: cj.y + pj.aabb.min_y,
                        max_y: cj.y + pj.aabb.max_y,
                    };
                    if !bi.intersects(bj) || !bj.intersects(ifp_exp) {
                        continue;
                    }
                    let ni = pi.verts_ccw.len();
                    let nj = pj.verts_ccw.len();
                    seg_checks += ni * nj;
                    for ei in 0..ni {
                        let a1 = *ci + pi.verts_ccw[ei];
                        let a2 = *ci + pi.verts_ccw[(ei + 1) % ni];
                        for ej in 0..nj {
                            let b1 = *cj + pj.verts_ccw[ej];
                            let b2 = *cj + pj.verts_ccw[(ej + 1) % nj];
                            if let Some(pt) = segment_intersect_point(a1, a2, b1, b2) {
                                if ifp_clamped.contains_point(pt) {
                                    raw.push(pt);
                                }
                            }
                        }
                    }
                    if seg_checks >= MAX_SEG_CHECKS {
                        break 'pair_outer;
                    }
                }
            }
        }
    }

    // Killer-obstacle fast interior filter
    let mut last_killer = 0usize;
    let mut valid = Vec::with_capacity(raw.len().min(128));
    'cand_loop: for pt in raw {
        if !active.is_empty() {
            let (kc, knfp, kbox) = &active[last_killer];
            if kbox.contains_point(pt) && knfp.contains_interior(pt - *kc) {
                continue;
            }
            for (idx, (c, nfp, wbox)) in active.iter().enumerate() {
                if idx == last_killer || !wbox.contains_point(pt) {
                    continue;
                }
                if nfp.contains_interior(pt - *c) {
                    last_killer = idx;
                    continue 'cand_loop;
                }
            }
        }
        valid.push(pt);
    }

    valid.sort_unstable_by(|a, b| a.x.total_cmp(&b.x).then_with(|| a.y.total_cmp(&b.y)));
    for pt in valid {
        if !out.iter().any(|&e| e.dist_sq(pt) <= 0.0225) {
            out.push(pt);
            if out.len() >= max_candidates {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::RigidTransform;
    use crate::io::read_problem_str;
    use crate::solver::{build_instance, exact_instances_dist};
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    #[test]
    fn outer_beveled_nfp_has_zero_false_negatives_on_concave_and_circle_pairs() {
        let json = r#"{
            "L": 2000, "W": 1000,
            "pieces": [
                {"id": "L_CONCAVE", "quantity": 2, "vertices": [
                    [0,0],[120,0],[120,42],[48,42],[48,130],[0,130]
                ]},
                {"id": "U_BAY", "quantity": 2, "vertices": [
                    [0,0],[140,0],[140,100],[105,100],[105,34],[35,34],[35,100],[0,100]
                ]},
                {"id": "CIRC", "quantity": 2, "radius": 24}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob);
        let cache = NfpCache::new(512);
        let mut rng = StdRng::seed_from_u64(2026_1214);
        let safe_gap = 1.001;
        let req_gap = 1.0;

        // 200 continuous-angle trials across Polygon-Polygon, Polygon-Circle, Circle-Polygon, Circle-Circle
        for _ in 0..200 {
            let sa = rng.gen_range(0..3);
            let sb = rng.gen_range(0..3);
            let ta = rng.gen_range(0.0..TAU);
            let tb = rng.gen_range(0.0..TAU);

            let piv_a = Vec2::new(400.0, 400.0);
            let inst_a = build_instance(
                &prep,
                sa,
                1,
                RigidTransform::around_pivot(ta, prep.pieces[sa].pivot, piv_a),
            );
            let proto_b = build_instance(
                &prep,
                sb,
                1,
                RigidTransform::around_pivot(tb, prep.pieces[sb].pivot, Vec2::ZERO),
            );

            let nfp = cache.get_or_compute(&prep, sa, ta, sb, tb, safe_gap);

            // 1. Every outer NFP vertex `piv_a + v` must have exact Euclidean clearance >= `req_gap`
            for part in &nfp.parts {
                for &v in &part.verts_ccw {
                    if !nfp.contains_interior(v) {
                        let inst_b = build_instance(
                            &prep,
                            sb,
                            1,
                            RigidTransform::around_pivot(tb, prep.pieces[sb].pivot, piv_a + v),
                        );
                        let d = exact_instances_dist(&inst_a, &inst_b, &prep);
                        assert!(
                            d >= req_gap - 1e-6,
                            "NFP vertex false negative on ({sa},{sb}): dist={d:.6} < {req_gap}"
                        );
                    }
                }
            }

            // 2. 1D ray query `leftmost_feasible_x_nfp` must place `B` directly in valid contact without gap violation
            let placed = vec![inst_a];
            let mut grid = SpatialIndex::new(2000.0, 1000.0, 120.0, 8);
            grid.upsert(0, placed[0].aabb);
            let mut cands = Vec::new();
            let mut ivals = Vec::new();
            for dy in [-60.0, -20.0, 0.0, 25.0, 55.0] {
                let py = piv_a.y + dy;
                if let Some(best_x) = leftmost_feasible_x_nfp(
                    &prep,
                    &cache,
                    &placed,
                    &mut grid,
                    sb,
                    tb,
                    proto_b.aabb,
                    py,
                    150.0,
                    900.0,
                    safe_gap,
                    &mut cands,
                    &mut ivals,
                ) {
                    let inst_b = build_instance(
                        &prep,
                        sb,
                        1,
                        RigidTransform::around_pivot(
                            tb,
                            prep.pieces[sb].pivot,
                            Vec2::new(best_x, py),
                        ),
                    );
                    let d = exact_instances_dist(&placed[0], &inst_b, &prep);
                    assert!(
                        d >= req_gap - 1e-6,
                        "1D NFP ray false negative at dy={dy}: dist={d:.6}"
                    );
                }
            }

            // 3. 2D orbital contact points against `placed` must all satisfy exact clearance >= `req_gap`
            let mut contacts = Vec::new();
            collect_orbital_contacts_2d(
                &prep,
                &cache,
                &placed,
                &[0],
                sb,
                tb,
                proto_b.aabb,
                Aabb {
                    min_x: 100.0,
                    min_y: 100.0,
                    max_x: 900.0,
                    max_y: 900.0,
                },
                safe_gap,
                32,
                &mut contacts,
            );
            assert!(!contacts.is_empty());
            for pt in contacts {
                let inst_b = build_instance(
                    &prep,
                    sb,
                    1,
                    RigidTransform::around_pivot(tb, prep.pieces[sb].pivot, pt),
                );
                let d = exact_instances_dist(&placed[0], &inst_b, &prep);
                assert!(
                    d >= req_gap - 1e-6,
                    "2D orbital contact false negative: dist={d:.6}"
                );
            }
        }
    }
}

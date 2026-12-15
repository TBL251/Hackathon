use std::f64::consts::TAU;

use crate::cde::surrogate::ConcaveSurrogate;
use crate::cde::{CDE_FLOAT_PAD_MM, MAX_CDE_POLES, MAX_PART_VERTS, MAX_SURR_PARTS};
use crate::geom::poles::PolesSoa;
use crate::geom::{Aabb, Vec2};
use crate::model::{RotationPolicy, Shape};
use crate::solver::PreparedProblem;

/// Outward rounding epsilon applied when quantizing `f64` bounds to `f32`
/// (`6000 * 2^-23 ~ 7.15e-4 mm`, so `1e-3 mm` strictly dominates `f32` ULP across the whole sheet).
const F32_OUTER_EPS: f32 = 1.0e-3;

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
    if !a.aabb.intersects_shifted(b.aabb, dx, dy) {
        return 0.0;
    }
    let na = a.len as usize;
    let nb = b.len as usize;
    let mut min_ov = f32::INFINITY;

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
            return 0.0;
        }
        if ov < min_ov {
            min_ov = ov;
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
            return 0.0;
        }
        if ov < min_ov {
            min_ov = ov;
        }
    }

    min_ov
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
    /// Undilated exact rotated AABB (padded by `F32_OUTER_EPS`) for zero-waste sheet wall contact.
    pub raw_aabb: Aabbf,
    /// Union AABB of all dilated surrogate parts (or dilated circle).
    pub surr_aabb: Aabbf,
    pub is_circle: bool,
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
    pub fn build_circle(radius: f64, safe_gap: f64) -> Self {
        let r_raw = (radius as f32) + F32_OUTER_EPS;
        let r_surr = ((radius + 0.5 * safe_gap.max(0.0) + CDE_FLOAT_PAD_MM) as f32) + F32_OUTER_EPS;
        let r_pole = ((radius + 0.5 * safe_gap.max(0.0)) as f32) - F32_OUTER_EPS;
        let mut pole_r = [0.0f32; MAX_CDE_POLES];
        pole_r[0] = r_pole.max(0.0);
        Self {
            theta_rad: 0.0,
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
        surr: &ConcaveSurrogate,
        local_poles: &PolesSoa,
        safe_gap: f64,
        theta: f64,
    ) -> Self {
        let (sin, cos) = theta.sin_cos();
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
            theta_rad: theta.rem_euclid(TAU),
            raw_aabb: Aabbf::from_f64_outer(raw64),
            surr_aabb,
            is_circle: false,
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

/// Fast pairwise collision check (`true` iff surrogates overlap).
#[inline]
pub fn entries_collide(a: &RotEntry, b: &RotEntry, dx: f32, dy: f32) -> bool {
    if !a.surr_aabb.intersects_shifted(b.surr_aabb, dx, dy) {
        return false;
    }
    match (a.is_circle, b.is_circle) {
        (true, true) => {
            let r = a.circle_surr_r + b.circle_surr_r;
            dx * dx + dy * dy < r * r
        }
        (false, true) => {
            for i in 0..(a.n_parts as usize) {
                if convex_part_circle_depth(&a.parts[i], dx, dy, b.circle_surr_r) > 0.0 {
                    return true;
                }
            }
            false
        }
        (true, false) => {
            for j in 0..(b.n_parts as usize) {
                if convex_part_circle_depth(&b.parts[j], -dx, -dy, a.circle_surr_r) > 0.0 {
                    return true;
                }
            }
            false
        }
        (false, false) => {
            // Fail-fast pole check (strictly interior balls): instant true on deep overlap
            let pa = a.n_poles as usize;
            let pb = b.n_poles as usize;
            for i in 0..pa {
                let ax = a.pole_x[i];
                let ay = a.pole_y[i];
                let ar = a.pole_r[i];
                for j in 0..pb {
                    let rx = (b.pole_x[j] + dx) - ax;
                    let ry = (b.pole_y[j] + dy) - ay;
                    let tr = ar + b.pole_r[j];
                    if rx * rx + ry * ry < tr * tr {
                        return true;
                    }
                }
            }
            let na = a.n_parts as usize;
            let nb = b.n_parts as usize;
            for i in 0..na {
                let ca = &a.parts[i];
                for j in 0..nb {
                    if convex_part_sat_depth(ca, &b.parts[j], dx, dy) > 0.0 {
                        return true;
                    }
                }
            }
            false
        }
    }
}

/// Fast smooth pairwise overlap loss (`0.0` iff `entries_collide == false`, strictly monotonic in overlap).
#[inline]
pub fn entries_pair_loss(a: &RotEntry, b: &RotEntry, dx: f32, dy: f32) -> f32 {
    if !a.surr_aabb.intersects_shifted(b.surr_aabb, dx, dy) {
        return 0.0;
    }
    match (a.is_circle, b.is_circle) {
        (true, true) => {
            let r = a.circle_surr_r + b.circle_surr_r;
            let d2 = dx * dx + dy * dy;
            if d2 >= r * r {
                0.0
            } else {
                let pen = r - d2.sqrt();
                pen * (1.2 + 0.05 * pen)
            }
        }
        (false, true) => {
            let mut max_d = 0.0f32;
            for i in 0..(a.n_parts as usize) {
                let d = convex_part_circle_depth(&a.parts[i], dx, dy, b.circle_surr_r);
                if d > max_d {
                    max_d = d;
                }
            }
            if max_d <= 0.0 {
                0.0
            } else {
                max_d * (1.2 + 0.05 * max_d)
            }
        }
        (true, false) => {
            let mut max_d = 0.0f32;
            for j in 0..(b.n_parts as usize) {
                let d = convex_part_circle_depth(&b.parts[j], -dx, -dy, a.circle_surr_r);
                if d > max_d {
                    max_d = d;
                }
            }
            if max_d <= 0.0 {
                0.0
            } else {
                max_d * (1.2 + 0.05 * max_d)
            }
        }
        (false, false) => {
            // Compute convex-part SAT first: each part has a tight sub-AABB + 1-axis early exit (~5 ns when disjoint).
            // Since every pole lies strictly inside the shape (`Poles <= Shape <= Surrogate`), `max_sat == 0`
            // mathematically guarantees `pole_sum == 0`, skipping the `8x8` pole loop on all non-colliding neighbors!
            let mut max_sat = 0.0f32;
            let na = a.n_parts as usize;
            let nb = b.n_parts as usize;
            for i in 0..na {
                let ca = &a.parts[i];
                for j in 0..nb {
                    let sat = convex_part_sat_depth(ca, &b.parts[j], dx, dy);
                    if sat > max_sat {
                        max_sat = sat;
                    }
                }
            }
            if max_sat <= 0.0 {
                return 0.0;
            }

            let mut pole_sum = 0.0f32;
            let pa = a.n_poles as usize;
            let pb = b.n_poles as usize;
            for i in 0..pa {
                let ax = a.pole_x[i];
                let ay = a.pole_y[i];
                let ar = a.pole_r[i];
                for j in 0..pb {
                    let rx = (b.pole_x[j] + dx) - ax;
                    let ry = (b.pole_y[j] + dy) - ay;
                    let tr = ar + b.pole_r[j];
                    let d2 = rx * rx + ry * ry;
                    if d2 < tr * tr {
                        pole_sum += tr - d2.sqrt();
                    }
                }
            }
            0.85 * pole_sum + max_sat * (1.15 + 0.04 * max_sat)
        }
    }
}

/// Precompiled piece geometry + `RotationBank` (`1` entry for circles, `<= 96` entries for polygons).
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
}

impl CompiledPiece {
    pub fn compile(prep: &PreparedProblem, spec_idx: usize, safe_gap: f64, uniform_bins: usize) -> Self {
        let pp = &prep.pieces[spec_idx];
        let spec = &prep.problem.pieces[spec_idx];
        match &spec.shape {
            Shape::Circle { radius } => {
                let entry = RotEntry::build_circle(*radius, safe_gap);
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
                }
            }
            Shape::Polygon { .. } => {
                let local_pts: Vec<Vec2> = pp.clean_poly.iter().map(|&v| v - pp.pivot).collect();
                let mut local_poles = pp.poles.clone();
                for i in 0..local_poles.len() {
                    local_poles.xs[i] -= pp.pivot.x;
                    local_poles.ys[i] -= pp.pivot.y;
                }
                let surr = ConcaveSurrogate::compile_polygon(&local_pts, safe_gap);

                // Assemble deduplicated angle schedule: priority mating/hull angles first, then uniform grid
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
                        // Priority 1: exact orthogonal + hull-edge + continuous NFP mating angles
                        for &a in &[0.0, std::f64::consts::FRAC_PI_2, std::f64::consts::PI, 3.0 * std::f64::consts::FRAC_PI_2] {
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
                        // Priority 2: uniform angular coverage across [0, 2pi)
                        let bins = uniform_bins.max(16);
                        for k in 0..bins {
                            push_uniq(&mut angles, TAU * (k as f64) / (bins as f64));
                        }
                    }
                }
                if angles.is_empty() {
                    angles.push(0.0);
                }

                let rot_bank: Vec<RotEntry> = angles
                    .into_iter()
                    .map(|ang| RotEntry::build_polygon(&surr, &local_poles, safe_gap, ang))
                    .collect();

                Self {
                    spec_idx,
                    pivot: pp.pivot,
                    area: pp.area,
                    bounding_radius: (pp.bounding_radius + surr.expand_radius) as f32 + F32_OUTER_EPS,
                    is_circle: false,
                    is_discrete_rot,
                    circle_radius: 0.0,
                    safe_gap,
                    surrogate: Some(surr),
                    local_poles,
                    rot_bank,
                }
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
        RotEntry::build_polygon(surr, &self.local_poles, self.safe_gap, theta_rad)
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

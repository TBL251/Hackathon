use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::geom::distance::{
    circle_inside_sheet, point_in_polygon, point_to_polygon_boundary_dist, polygon_inside_sheet,
    polygon_polygon_dist,
};
use crate::geom::{Aabb, RigidTransform, Vec2};
use crate::model::{RotationPolicy, Shape};
use crate::solver::{
    build_instance, chunk_pair_clear_dx, instance_inside_sheet, instances_violate_gap,
    layout_used_max_x, translate_instance, PlacedInstance, PreparedProblem,
};
use crate::spatial::SpatialIndex;

#[derive(Clone, Debug)]
pub struct CoTileSlot {
    pub guest_spec: usize,
    /// Guest instance(s) embedded inside one `(u, v)` fundamental domain with zero period expansion.
    pub guest_protos: Vec<PlacedInstance>,
}

#[derive(Clone, Debug)]
pub struct LatticeCell {
    pub spec_idx: usize,
    /// 1 (single) or 2 (`theta` + `theta + PI`) prototypes normalized so combined AABB min = (0, 0).
    pub members: Vec<PlacedInstance>,
    pub comb_w: f64,
    pub comb_h: f64,
    /// Primary rightward-leaning period (`u.x > 0`, either `u.y == 0` for horizontal rows or sheared for vertical cols).
    pub u: Vec2,
    /// Secondary upward-leaning period (`v.y > 0`, either sheared for horizontal rows or `v.x == 0` for vertical cols).
    pub v: Vec2,
    pub bulk_density: f64,
    pub strip_density: f64,
    pub top_shelf_h: f64,
    pub co_guests: Vec<CoTileSlot>,
}

impl LatticeCell {
    #[inline]
    pub fn is_flat_orthogonal(&self) -> bool {
        self.v.x.abs() <= 1e-3 && self.u.y.abs() <= 1e-3
    }
}

#[inline]
fn angle_allowed(prep: &PreparedProblem, theta: f64) -> bool {
    match &prep.problem.constraints.rotation {
        RotationPolicy::Continuous => true,
        RotationPolicy::AllowedAnglesRad(angs) => angs.iter().any(|&a| {
            let d = (a - theta).abs().rem_euclid(TAU);
            d <= 1e-3 || (TAU - d) <= 1e-3
        }),
    }
}

#[inline]
fn groups_violate(
    a: &[PlacedInstance],
    b: &[PlacedInstance],
    delta_b: Vec2,
    prep: &PreparedProblem,
    safe_gap: f64,
) -> bool {
    for ia in a {
        let exp = ia.aabb.expanded(safe_gap);
        for ib in b {
            let shifted_box = Aabb {
                min_x: ib.aabb.min_x + delta_b.x,
                min_y: ib.aabb.min_y + delta_b.y,
                max_x: ib.aabb.max_x + delta_b.x,
                max_y: ib.aabb.max_y + delta_b.y,
            };
            if !exp.intersects(shifted_box) {
                continue;
            }
            let tb = translate_instance(ib, 0, delta_b);
            if instances_violate_gap(ia, &tb, prep, safe_gap) {
                return true;
            }
        }
    }
    false
}

/// Monotonically slides `group_b` from `hi` down toward `lo` along `dir` to find outer contact + bisection.
fn min_clear_shift(
    group_a: &[PlacedInstance],
    group_b: &[PlacedInstance],
    dir: Vec2,
    lo: f64,
    hi: f64,
    prep: &PreparedProblem,
    safe_gap: f64,
) -> Option<f64> {
    if hi < lo || groups_violate(group_a, group_b, dir * hi, prep, safe_gap) {
        return None;
    }
    const STEPS: usize = 16;
    let mut last_good = hi;
    let mut first_bad = None;
    for k in 1..=STEPS {
        let t = hi - (hi - lo) * (k as f64 / STEPS as f64);
        if groups_violate(group_a, group_b, dir * t, prep, safe_gap) {
            first_bad = Some(t);
            break;
        }
        last_good = t;
    }
    let Some(mut bad) = first_bad else {
        return Some(last_good);
    };
    let mut good = last_good;
    for _ in 0..13 {
        let mid = 0.5 * (bad + good);
        if groups_violate(group_a, group_b, dir * mid, prep, safe_gap) {
            bad = mid;
        } else {
            good = mid;
        }
    }
    Some(good)
}

/// Exact `O(cols)` finite-band simulator across `[y_lo, y_hi]`:
/// - When `discrete_cols == true` (known exact piece count `need`, e.g. lane planning): uses `div_ceil` integer columns.
/// - When `discrete_cols == false` (cell ranking before `n` is known): uses smooth fractional columns `(need as f64) / avg_per_col`
///   so arbitrary `est_copies % per_col` modulo noise never discards high-density cells (preserving `set_000020` 34-set cells!),
///   while still charging `(comb_w - u.x)` tilt overhang, `(active_rows - 1) * |v.x|` row shear, AND `u.y != 0` alternating-column clipping!
fn simulate_finite_band_impl(
    cell: &LatticeCell,
    need: usize,
    y_lo: f64,
    y_hi: f64,
    discrete_cols: bool,
) -> (f64, f64, f64) {
    let h_avail = (y_hi - y_lo).max(1.0);
    if need == 0 || cell.u.x <= 1e-3 || cell.v.y <= 1e-3 || cell.comb_h > h_avail + 1e-4 {
        return (f64::INFINITY, 0.0, 0.0);
    }
    let m_cnt = cell.members.len().max(1);
    let det = cell.u.cross(cell.v).abs().max(1.0);
    let avg_member_area = (cell.bulk_density * det) / (m_cnt as f64);

    if cell.u.y.abs() <= 1e-9 {
        let vy = cell.v.y;
        let top_m = cell
            .members
            .iter()
            .map(|m| m.aabb.max_y)
            .fold(0.0_f64, f64::max);
        let est_r = ((h_avail / vy).floor() as isize).max(0);
        let mut phases = [0.0_f64; 6];
        for (p, slot) in phases.iter_mut().enumerate().take(4) {
            *slot = y_lo + 1e-5 + vy * (p as f64 / 4.0);
        }
        phases[4] = y_lo - cell.members[0].aabb.min_y + 1e-5;
        phases[5] = (y_hi - 1e-5 - top_m - (est_r as f64) * vy).rem_euclid(vy) + y_lo;
        let j_hi = ((h_avail / vy).ceil() as isize) + 2;

        let mut best_per_col = 0usize;
        let mut best_active_rows = 1usize;
        for &oy in &phases {
            let mut cnt = 0usize;
            let mut j_first: Option<isize> = None;
            let mut j_last: isize = 0;
            for j in -2..=j_hi {
                let dy = oy + (j as f64) * vy;
                let mut any_in_j = false;
                for m in &cell.members {
                    if m.aabb.min_y + dy >= y_lo - 1e-6 && m.aabb.max_y + dy <= y_hi + 1e-6 {
                        cnt += 1;
                        any_in_j = true;
                    }
                }
                if any_in_j {
                    if j_first.is_none() {
                        j_first = Some(j);
                    }
                    j_last = j;
                }
            }
            if cnt > best_per_col {
                best_per_col = cnt;
                best_active_rows = j_first.map_or(1, |jf| (j_last - jf + 1).max(1) as usize);
            }
        }
        if best_per_col == 0 {
            return (f64::INFINITY, 0.0, 0.0);
        }
        let cols_f = if discrete_cols {
            need.div_ceil(best_per_col).max(1) as f64
        } else {
            ((need as f64) / (best_per_col as f64)).max(1.0)
        };
        let shear_overhang = ((best_active_rows.saturating_sub(1)) as f64) * cell.v.x.abs();
        let x_span = (cols_f - 1.0).max(0.0) * cell.u.x + cell.comb_w + shear_overhang;
        let dens = ((need as f64) * avg_member_area) / (x_span * h_avail).max(1.0);
        (x_span, dens, best_per_col as f64)
    } else {
        let vy = cell.v.y;
        let j_hi = ((h_avail / vy).ceil() as isize) + 2;
        let mut best_avg_col = 0.0_f64;
        let mut best_disc_cols = usize::MAX;
        for p in 0..6 {
            let oy0 = y_lo + 1e-5 + vy * (p as f64 / 6.0);
            let mut sum8 = 0usize;
            let mut acc_need = 0usize;
            let mut cols_need = 0usize;
            for col in 0..16usize {
                let oy = y_lo + ((oy0 - y_lo) + (col as f64) * cell.u.y).rem_euclid(vy);
                let mut c_here = 0usize;
                for j in -2..=j_hi {
                    let dy = oy + (j as f64) * vy;
                    for m in &cell.members {
                        if m.aabb.min_y + dy >= y_lo - 1e-6 && m.aabb.max_y + dy <= y_hi + 1e-6 {
                            c_here += 1;
                        }
                    }
                }
                if col < 8 {
                    sum8 += c_here;
                }
                if acc_need < need {
                    acc_need += c_here;
                    cols_need += 1;
                }
            }
            let avg8 = (sum8 as f64) / 8.0;
            if avg8 > 0.0 {
                let disc_c = if acc_need >= need {
                    cols_need.max(1)
                } else {
                    16 + (((need - acc_need) as f64) / avg8).ceil() as usize
                };
                if avg8 > best_avg_col + 1e-6
                    || ((avg8 - best_avg_col).abs() <= 1e-6 && disc_c < best_disc_cols)
                {
                    best_avg_col = avg8;
                    best_disc_cols = disc_c;
                }
            }
        }
        if best_avg_col <= 0.0 {
            return (f64::INFINITY, 0.0, 0.0);
        }
        let cols_f = if discrete_cols {
            best_disc_cols as f64
        } else {
            ((need as f64) / best_avg_col).max(1.0)
        };
        let avg_rows = (best_avg_col / (m_cnt as f64)).max(1.0);
        let shear_overhang = (avg_rows - 1.0).max(0.0) * cell.v.x.abs();
        let x_span = (cols_f - 1.0).max(0.0) * cell.u.x + cell.comb_w + shear_overhang;
        let dens = ((need as f64) * avg_member_area) / (x_span * h_avail).max(1.0);
        (x_span, dens, best_avg_col)
    }
}

#[inline]
fn simulate_exact_finite_band(
    cell: &LatticeCell,
    need: usize,
    y_lo: f64,
    y_hi: f64,
) -> (f64, f64, f64) {
    simulate_finite_band_impl(cell, need, y_lo, y_hi, true)
}

#[inline]
fn overhang_adjusted_strip_density(
    cell: &LatticeCell,
    est_copies: usize,
    sheet_w: f64,
    margin: f64,
) -> f64 {
    simulate_finite_band_impl(cell, est_copies.max(3), margin, sheet_w - margin, false).1
}

#[inline]
fn finite_band_dx_per_piece(
    cell: &LatticeCell,
    est_copies: usize,
    sheet_w: f64,
    margin: f64,
) -> f64 {
    let n_cop = est_copies.max(2);
    let x_span =
        simulate_finite_band_impl(cell, n_cop, margin, sheet_w - margin, false).0;
    if x_span.is_finite() {
        x_span / (n_cop as f64)
    } else {
        1e9
    }
}

fn normalize_cluster(mut members: Vec<PlacedInstance>) -> (Vec<PlacedInstance>, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for m in &members {
        min_x = min_x.min(m.aabb.min_x);
        min_y = min_y.min(m.aabb.min_y);
        max_x = max_x.max(m.aabb.max_x);
        max_y = max_y.max(m.aabb.max_y);
    }
    let shift = Vec2::new(-min_x, -min_y);
    for m in &mut members {
        *m = translate_instance(m, 0, shift);
    }
    (members, (max_x - min_x).max(1e-3), (max_y - min_y).max(1e-3))
}

/// Exact Cramer-window neighbor proof: guarantees EVERY subset of lattice sites has pairwise gap >= `safe_gap`.
fn verify_lattice_basis(
    members: &[PlacedInstance],
    comb_w: f64,
    comb_h: f64,
    u: Vec2,
    v: Vec2,
    prep: &PreparedProblem,
    safe_gap: f64,
) -> bool {
    let det = u.cross(v).abs();
    if !det.is_finite() || det < 1.0 {
        return false;
    }
    if members.len() == 2 && instances_violate_gap(&members[0], &members[1], prep, safe_gap) {
        return false;
    }
    let diam = comb_w.hypot(comb_h) + safe_gap + 1.0;
    let i_max = ((diam * v.norm()) / det).ceil() as isize + 1;
    let j_max = ((diam * u.norm()) / det).ceil() as isize + 1;
    if i_max > 14 || j_max > 14 {
        return false;
    }
    let diam_sq = diam * diam;
    for j in 0..=j_max {
        let i_start = if j == 0 { 1 } else { -i_max };
        for i in i_start..=i_max {
            let delta = u * (i as f64) + v * (j as f64);
            if delta.norm_sq() > diam_sq {
                continue;
            }
            if groups_violate(members, members, delta, prep, safe_gap) {
                return false;
            }
        }
    }
    true
}

fn eval_strip_metrics(
    members: &[PlacedInstance],
    comb_w: f64,
    u: Vec2,
    v: Vec2,
    member_areas: &[f64],
    sheet_w: f64,
    margin: f64,
) -> (f64, f64) {
    let w_avail = sheet_w - 2.0 * margin;
    if w_avail <= 1.0 || u.x <= 1e-3 || v.y <= 1e-3 {
        return (0.0, sheet_w);
    }
    let overhang_pen = 0.16 * (comb_w - u.x).max(0.0);
    let eff_ux = u.x + overhang_pen;
    if u.y.abs() <= 1e-9 {
        // Horizontal rows (`u = (ux, 0)`): exact per-column area across y-phases
        let mut best_area = 0.0_f64;
        let mut best_top = 0.0_f64;
        let mut phases = [0.0_f64; 10];
        for (p, slot) in phases.iter_mut().enumerate().take(8) {
            *slot = margin + v.y * (p as f64 / 8.0);
        }
        phases[8] = margin - members[0].aabb.min_y + 1e-5;
        let top_m = members
            .iter()
            .map(|m| m.aabb.max_y)
            .fold(0.0_f64, f64::max);
        let est_rows = ((w_avail / v.y).floor() as isize).max(0);
        phases[9] = (sheet_w - margin - 1e-5 - top_m - (est_rows as f64) * v.y).rem_euclid(v.y) + margin;

        let j_hi = ((sheet_w / v.y).ceil() as isize) + 2;
        for &oy in &phases {
            let mut a_sum = 0.0_f64;
            let mut max_y = 0.0_f64;
            for j in -2..=j_hi {
                let dy = oy + (j as f64) * v.y;
                for (mi, m) in members.iter().enumerate() {
                    let y0 = m.aabb.min_y + dy;
                    let y1 = m.aabb.max_y + dy;
                    if y0 >= margin && y1 <= sheet_w - margin {
                        a_sum += member_areas[mi];
                        if y1 > max_y {
                            max_y = y1;
                        }
                    }
                }
            }
            if a_sum > best_area + 1e-6 || ((a_sum - best_area).abs() <= 1e-6 && max_y < best_top) {
                best_area = a_sum;
                best_top = max_y;
            }
        }
        let sd = best_area / (eff_ux * sheet_w);
        let shelf = if best_area > 0.0 {
            (sheet_w - best_top).max(0.0)
        } else {
            sheet_w
        };
        (sd, shelf)
    } else {
        // Vertical columns (`v = (0, vy)`, `u = (ux, uy)`): average over 8 consecutive columns
        let j_hi = ((sheet_w / v.y).ceil() as isize) + 2;
        let mut best_sum = 0.0_f64;
        let mut best_top = 0.0_f64;
        for p in 0..6 {
            let oy0 = margin + v.y * (p as f64 / 6.0);
            let mut sum = 0.0_f64;
            let mut max_y = 0.0_f64;
            for col in 0..8 {
                let oy = (oy0 + (col as f64) * u.y).rem_euclid(v.y);
                for j in -2..=j_hi {
                    let dy = oy + (j as f64) * v.y;
                    for (mi, m) in members.iter().enumerate() {
                        let y0 = m.aabb.min_y + dy;
                        let y1 = m.aabb.max_y + dy;
                        if y0 >= margin && y1 <= sheet_w - margin {
                            sum += member_areas[mi];
                            if y1 > max_y {
                                max_y = y1;
                            }
                        }
                    }
                }
            }
            if sum > best_sum {
                best_sum = sum;
                best_top = max_y;
            }
        }
        let avg_area = best_sum / 8.0;
        let sd = avg_area / (eff_ux * sheet_w);
        (sd, (sheet_w - best_top).max(0.0))
    }
}

fn fit_lattice_cell(
    spec_idx: usize,
    members: Vec<PlacedInstance>,
    comb_w: f64,
    comb_h: f64,
    horizontal_rows: bool,
    prep: &PreparedProblem,
    safe_gap: f64,
) -> Option<LatticeCell> {
    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    if members
        .iter()
        .all(|m| m.aabb.width() + 2.0 * margin > sheet_l || m.aabb.height() + 2.0 * margin > sheet_w)
    {
        return None;
    }

    let (mut u, mut v) = if horizontal_rows {
        let ux = min_clear_shift(
            &members,
            &members,
            Vec2::new(1.0, 0.0),
            1.0,
            comb_w + safe_gap + 0.6,
            prep,
            safe_gap,
        )?;
        let mut row_obs = Vec::with_capacity(members.len() * 5);
        for k in -2..=2isize {
            let d = Vec2::new((k as f64) * ux, 0.0);
            for m in &members {
                row_obs.push(translate_instance(m, 0, d));
            }
        }
        let mut best_vy: Option<(f64, f64)> = None;
        let mut shifted = Vec::with_capacity(members.len());
        // Test zero shear (`s = 6 -> vx = 0.0`) FIRST; `fit_flat_zero_shear_cell` also preserves the pure
        // `vx = 0` cell separately whenever shear shrinks `vy` (e.g. unlocking 7th odd row on `set_000052`).
        for s in [6usize, 5, 7, 4, 8, 3, 9, 2, 10, 1, 11, 0] {
            let vx = ux * (s as f64 / 12.0) - 0.5 * ux;
            shifted.clear();
            for m in &members {
                shifted.push(translate_instance(m, 0, Vec2::new(vx, 0.0)));
            }
            if let Some(vy) = min_clear_shift(
                &row_obs,
                &shifted,
                Vec2::new(0.0, 1.0),
                1.0,
                comb_h + safe_gap + 0.6,
                prep,
                safe_gap,
            ) {
                if best_vy.is_none_or(|(_, by)| vy + 0.02 < by) {
                    best_vy = Some((vx, vy));
                }
            }
        }
        let (mut bvx, mut bvy) = best_vy?;
        for delta in [-ux / 24.0, ux / 24.0] {
            let vx = (bvx + delta + 0.5 * ux).rem_euclid(ux) - 0.5 * ux;
            shifted.clear();
            for m in &members {
                shifted.push(translate_instance(m, 0, Vec2::new(vx, 0.0)));
            }
            if let Some(vy) = min_clear_shift(
                &row_obs,
                &shifted,
                Vec2::new(0.0, 1.0),
                1.0,
                bvy + 2.0,
                prep,
                safe_gap,
            ) {
                if vy < bvy {
                    bvx = vx;
                    bvy = vy;
                }
            }
        }
        (Vec2::new(ux, 0.0), Vec2::new(bvx, bvy))
    } else {
        let vy = min_clear_shift(
            &members,
            &members,
            Vec2::new(0.0, 1.0),
            1.0,
            comb_h + safe_gap + 0.6,
            prep,
            safe_gap,
        )?;
        let mut col_obs = Vec::with_capacity(members.len() * 5);
        for k in -2..=2isize {
            let d = Vec2::new(0.0, (k as f64) * vy);
            for m in &members {
                col_obs.push(translate_instance(m, 0, d));
            }
        }
        let mut best_ux: Option<(f64, f64)> = None;
        let mut shifted = Vec::with_capacity(members.len());
        for s in [6usize, 5, 7, 4, 8, 3, 9, 2, 10, 1, 11, 0] {
            let uy = vy * (s as f64 / 12.0) - 0.5 * vy;
            shifted.clear();
            for m in &members {
                shifted.push(translate_instance(m, 0, Vec2::new(0.0, uy)));
            }
            if let Some(ux) = min_clear_shift(
                &col_obs,
                &shifted,
                Vec2::new(1.0, 0.0),
                1.0,
                comb_w + safe_gap + 0.6,
                prep,
                safe_gap,
            ) {
                if best_ux.is_none_or(|(bx, _)| ux + 0.02 < bx) {
                    best_ux = Some((ux, uy));
                }
            }
        }
        let (mut bux, mut buy) = best_ux?;
        for delta in [-vy / 24.0, vy / 24.0] {
            let uy = (buy + delta + 0.5 * vy).rem_euclid(vy) - 0.5 * vy;
            shifted.clear();
            for m in &members {
                shifted.push(translate_instance(m, 0, Vec2::new(0.0, uy)));
            }
            if let Some(ux) = min_clear_shift(
                &col_obs,
                &shifted,
                Vec2::new(1.0, 0.0),
                1.0,
                bux + 2.0,
                prep,
                safe_gap,
            ) {
                if ux < bux {
                    bux = ux;
                    buy = uy;
                }
            }
        }
        (Vec2::new(bux, buy), Vec2::new(0.0, vy))
    };

    if !verify_lattice_basis(&members, comb_w, comb_h, u, v, prep, safe_gap) {
        // Single tiny safety pad retry in case a k = 3 diagonal grazing edge was 0.01 mm shy
        if horizontal_rows {
            u.x += 0.15;
            v.y += 0.35;
        } else {
            u.x += 0.35;
            v.y += 0.15;
        }
        if !verify_lattice_basis(&members, comb_w, comb_h, u, v, prep, safe_gap) {
            return None;
        }
    }

    let det = u.cross(v).abs();
    let member_areas: Vec<f64> = members.iter().map(|m| prep.pieces[m.spec_idx].area).collect();
    let cluster_area: f64 = member_areas.iter().sum();
    let bulk_density = cluster_area / det;
    let (strip_density, top_shelf_h) =
        eval_strip_metrics(&members, comb_w, u, v, &member_areas, sheet_w, margin);
    if strip_density <= 1e-6 {
        return None;
    }

    Some(LatticeCell {
        spec_idx,
        members,
        comb_w,
        comb_h,
        u,
        v,
        bulk_density,
        strip_density,
        top_shelf_h,
        co_guests: Vec::new(),
    })
}

/// Strictly zero-shear orthogonal lattice cell (`u = (ux, 0), v = (0, vy)`) so flat-seam MBR candidates
/// are always synthesized alongside sheared valley candidates.
fn fit_flat_zero_shear_cell(
    spec_idx: usize,
    members: Vec<PlacedInstance>,
    comb_w: f64,
    comb_h: f64,
    prep: &PreparedProblem,
    safe_gap: f64,
) -> Option<LatticeCell> {
    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    if members
        .iter()
        .all(|m| m.aabb.width() + 2.0 * margin > sheet_l || m.aabb.height() + 2.0 * margin > sheet_w)
    {
        return None;
    }
    let ux = min_clear_shift(
        &members,
        &members,
        Vec2::new(1.0, 0.0),
        1.0,
        comb_w + safe_gap + 0.6,
        prep,
        safe_gap,
    )?;
    let mut row_obs = Vec::with_capacity(members.len() * 3);
    for k in -1..=1isize {
        let d = Vec2::new((k as f64) * ux, 0.0);
        for m in &members {
            row_obs.push(translate_instance(m, 0, d));
        }
    }
    let vy = min_clear_shift(
        &row_obs,
        &members,
        Vec2::new(0.0, 1.0),
        1.0,
        comb_h + safe_gap + 0.6,
        prep,
        safe_gap,
    )?;
    let mut u = Vec2::new(ux, 0.0);
    let mut v = Vec2::new(0.0, vy);
    if !verify_lattice_basis(&members, comb_w, comb_h, u, v, prep, safe_gap) {
        u.x += 0.20;
        v.y += 0.25;
        if !verify_lattice_basis(&members, comb_w, comb_h, u, v, prep, safe_gap) {
            return None;
        }
    }
    let member_areas: Vec<f64> = members.iter().map(|m| prep.pieces[m.spec_idx].area).collect();
    let cluster_area: f64 = member_areas.iter().sum();
    let bulk_density = cluster_area / (u.x * v.y).max(1.0);
    let (strip_density, top_shelf_h) =
        eval_strip_metrics(&members, comb_w, u, v, &member_areas, sheet_w, margin);
    if strip_density <= 1e-6 {
        return None;
    }
    Some(LatticeCell {
        spec_idx,
        members,
        comb_w,
        comb_h,
        u,
        v,
        bulk_density,
        strip_density,
        top_shelf_h,
        co_guests: Vec::new(),
    })
}

fn evaluate_angle_cells(
    prep: &PreparedProblem,
    spec_idx: usize,
    theta: f64,
    safe_gap: f64,
    radial_phase: Option<f64>,
    deadline: Instant,
    out: &mut Vec<LatticeCell>,
) {
    if Instant::now() >= deadline {
        return;
    }
    let pp = &prep.pieces[spec_idx];
    let sheet_w = prep.problem.width;
    let p0_raw = build_instance(
        prep,
        spec_idx,
        0,
        RigidTransform::around_pivot(theta, pp.pivot, Vec2::ZERO),
    );
    let (single_m, sw, sh) = normalize_cluster(vec![p0_raw]);

    // 1. Single-piece lattice (horizontal rows + pure flat zero-shear + vertical columns)
    if let Some(c) = fit_lattice_cell(spec_idx, single_m.clone(), sw, sh, true, prep, safe_gap) {
        let was_sheared = !c.is_flat_orthogonal();
        out.push(c);
        if was_sheared {
            if let Some(cf) = fit_flat_zero_shear_cell(spec_idx, single_m.clone(), sw, sh, prep, safe_gap) {
                out.push(cf);
            }
        }
    }
    if Instant::now() >= deadline {
        return;
    }
    if sh * 2.0 + safe_gap <= sheet_w {
        if let Some(c) = fit_lattice_cell(spec_idx, single_m.clone(), sw, sh, false, prep, safe_gap)
        {
            out.push(c);
        }
    }
    if Instant::now() >= deadline {
        return;
    }

    // 2. Double-piece 180-deg lattice (`theta` + `theta + PI`, pure rotation, never mirrored!)
    // By 180-deg Euclidean symmetry, `ux(p1) == ux(p0)` and `vy(p1) == vy(p0)` identically, so `p1` can nest
    // directly into the valley BETWEEN `p0` and `p0 + ux0` (or `p0 + vy0`) for ZERO extra row/col period!
    let partner_theta = (theta + PI).rem_euclid(TAU);
    if !angle_allowed(prep, partner_theta) {
        return;
    }
    let p1_raw = build_instance(
        prep,
        spec_idx,
        0,
        RigidTransform::around_pivot(partner_theta, pp.pivot, Vec2::ZERO),
    );
    let (p1_vec, w1, h1) = normalize_cluster(vec![p1_raw]);
    let p0 = &single_m[0];
    let p1_base = &p1_vec[0];

    // 2a. Compact flat-seam single-pair docking (tracks both min box-area AND min orthogonal span!)
    let mut best_v_box: Option<(f64, PlacedInstance)> = None;
    let mut best_v_hspan: Option<(f64, PlacedInstance)> = None;
    for i in 0..13 {
        let frac = (i as f64 / 12.0) - 0.5;
        let dx = 0.5 * (sw - w1) + frac * 0.88 * sw;
        let p1_dx = [translate_instance(p1_base, 0, Vec2::new(dx, 0.0))];
        if let Some(dy) = min_clear_shift(
            &single_m,
            &p1_dx,
            Vec2::new(0.0, 1.0),
            -0.82 * h1,
            sh + safe_gap + 0.5,
            prep,
            safe_gap,
        ) {
            let placed_p1 = translate_instance(&p1_dx[0], 0, Vec2::new(0.0, dy));
            let comb = p0.aabb.union(placed_p1.aabb);
            if comb.height() <= sheet_w - 2e-4 {
                let box_area = comb.width() * comb.height();
                let h_span = comb.height();
                if best_v_box.as_ref().is_none_or(|(ba, _)| box_area < *ba) {
                    best_v_box = Some((box_area, placed_p1.clone()));
                }
                if best_v_hspan.as_ref().is_none_or(|(bh, _)| h_span < *bh) {
                    best_v_hspan = Some((h_span, placed_p1));
                }
            }
        }
    }
    let mut brick_v_dx = f64::NAN;
    for cand_opt in [best_v_box, best_v_hspan] {
        if let Some((_, partner)) = cand_opt {
            if brick_v_dx.is_finite() && (partner.aabb.min_x - brick_v_dx).abs() < 4.0 {
                continue;
            }
            brick_v_dx = partner.aabb.min_x;
            let (cm, cw, ch) = normalize_cluster(vec![p0.clone(), partner]);
            if let Some(c) = fit_lattice_cell(spec_idx, cm.clone(), cw, ch, true, prep, safe_gap) {
                let was_sheared = !c.is_flat_orthogonal();
                out.push(c);
                if was_sheared {
                    if let Some(cf) = fit_flat_zero_shear_cell(spec_idx, cm.clone(), cw, ch, prep, safe_gap) {
                        out.push(cf);
                    }
                }
            }
            if ch <= sheet_w - 2e-4 {
                if let Some(c) = fit_lattice_cell(spec_idx, cm, cw, ch, false, prep, safe_gap) {
                    out.push(c);
                }
            }
        }
    }

    let mut best_h_box: Option<(f64, PlacedInstance)> = None;
    let mut best_h_wspan: Option<(f64, PlacedInstance)> = None;
    for i in 0..13 {
        let frac = (i as f64 / 12.0) - 0.5;
        let dy = 0.5 * (sh - h1) + frac * 0.88 * sh;
        let p1_dy = [translate_instance(p1_base, 0, Vec2::new(0.0, dy))];
        if let Some(dx) = min_clear_shift(
            &single_m,
            &p1_dy,
            Vec2::new(1.0, 0.0),
            -0.82 * w1,
            sw + safe_gap + 0.5,
            prep,
            safe_gap,
        ) {
            let placed_p1 = translate_instance(&p1_dy[0], 0, Vec2::new(dx, 0.0));
            let comb = p0.aabb.union(placed_p1.aabb);
            if comb.height() <= sheet_w - 2e-4 {
                let box_area = comb.width() * comb.height();
                let w_span = comb.width();
                if best_h_box.as_ref().is_none_or(|(ba, _)| box_area < *ba) {
                    best_h_box = Some((box_area, placed_p1.clone()));
                }
                if best_h_wspan.as_ref().is_none_or(|(bw, _)| w_span < *bw) {
                    best_h_wspan = Some((w_span, placed_p1));
                }
            }
        }
    }
    let mut brick_h_dy = f64::NAN;
    for cand_opt in [best_h_box, best_h_wspan] {
        if let Some((_, partner)) = cand_opt {
            if brick_h_dy.is_finite() && (partner.aabb.min_y - brick_h_dy).abs() < 4.0 {
                continue;
            }
            brick_h_dy = partner.aabb.min_y;
            let (cm, cw, ch) = normalize_cluster(vec![p0.clone(), partner]);
            if let Some(c) = fit_lattice_cell(spec_idx, cm.clone(), cw, ch, true, prep, safe_gap) {
                let was_sheared = !c.is_flat_orthogonal();
                out.push(c);
                if was_sheared {
                    if let Some(cf) = fit_flat_zero_shear_cell(spec_idx, cm.clone(), cw, ch, prep, safe_gap) {
                        out.push(cf);
                    }
                }
            }
            if ch <= sheet_w - 2e-4 {
                if let Some(c) = fit_lattice_cell(spec_idx, cm, cw, ch, false, prep, safe_gap) {
                    out.push(c);
                }
            }
        }
    }

    // 2b. Valley-interlocked horizontal rows: drop `p1` onto `[p0 - ux0, p0, p0 + ux0]` across `dx in [-0.5*ux0, 0.5*ux0)`
    // Unlocks extra row in `W = 1500` when tapered crotch/ankle valleys nest deeper than a single brick!
    if let Some(ux0) = min_clear_shift(
        &single_m,
        &single_m,
        Vec2::new(1.0, 0.0),
        1.0,
        sw + safe_gap + 0.6,
        prep,
        safe_gap,
    ) {
        let row3 = [
            translate_instance(p0, 0, Vec2::new(-ux0, 0.0)),
            p0.clone(),
            translate_instance(p0, 0, Vec2::new(ux0, 0.0)),
        ];
        let mut best_valley_v: Option<(f64, PlacedInstance)> = None;
        for i in 0..12 {
            let dx = ux0 * (i as f64 / 12.0) - 0.5 * ux0;
            let p1_dx = [translate_instance(p1_base, 0, Vec2::new(dx, 0.0))];
            if let Some(dy) = min_clear_shift(
                &row3,
                &p1_dx,
                Vec2::new(0.0, 1.0),
                -0.88 * h1,
                sh + safe_gap + 0.5,
                prep,
                safe_gap,
            ) {
                let placed_p1 = translate_instance(&p1_dx[0], 0, Vec2::new(0.0, dy));
                let comb = p0.aabb.union(placed_p1.aabb);
                if comb.height() <= sheet_w - 2e-4 {
                    let h_span = comb.height();
                    if best_valley_v.as_ref().is_none_or(|(bh, _)| h_span < *bh) {
                        best_valley_v = Some((h_span, placed_p1));
                    }
                }
            }
        }
        if let Some((_, partner)) = best_valley_v {
            if !brick_v_dx.is_finite() || (partner.aabb.min_x - brick_v_dx).abs() > 6.0 {
                let (cm, cw, ch) = normalize_cluster(vec![p0.clone(), partner]);
                if let Some(c) = fit_lattice_cell(spec_idx, cm, cw, ch, true, prep, safe_gap) {
                    out.push(c);
                }
            }
        }
    }

    // 2c. Valley-interlocked vertical columns: slide `p1` horizontally onto `[p0 - vy0, p0, p0 + vy0]`
    // Unlocks tighter column pitch for tall curved/tapered garment panels spanning W = 1500 mm!
    if sh <= sheet_w - 2e-4 {
        if let Some(vy0) = min_clear_shift(
            &single_m,
            &single_m,
            Vec2::new(0.0, 1.0),
            1.0,
            sh + safe_gap + 0.6,
            prep,
            safe_gap,
        ) {
            let col3 = [
                translate_instance(p0, 0, Vec2::new(0.0, -vy0)),
                p0.clone(),
                translate_instance(p0, 0, Vec2::new(0.0, vy0)),
            ];
            let mut best_valley_h: Option<(f64, PlacedInstance)> = None;
            for i in 0..12 {
                let dy = vy0 * (i as f64 / 12.0) - 0.5 * vy0;
                let p1_dy = [translate_instance(p1_base, 0, Vec2::new(0.0, dy))];
                if let Some(dx) = min_clear_shift(
                    &col3,
                    &p1_dy,
                    Vec2::new(1.0, 0.0),
                    -0.88 * w1,
                    sw + safe_gap + 0.5,
                    prep,
                    safe_gap,
                ) {
                    let placed_p1 = translate_instance(&p1_dy[0], 0, Vec2::new(dx, 0.0));
                    let comb = p0.aabb.union(placed_p1.aabb);
                    if comb.height() <= sheet_w - 2e-4 {
                        let w_span = comb.width();
                        if best_valley_h.as_ref().is_none_or(|(bw, _)| w_span < *bw) {
                            best_valley_h = Some((w_span, placed_p1));
                        }
                    }
                }
            }
            if let Some((_, partner)) = best_valley_h {
                let (cm, cw, ch) = normalize_cluster(vec![p0.clone(), partner]);
                if let Some(c) = fit_lattice_cell(spec_idx, cm, cw, ch, false, prep, safe_gap) {
                    out.push(c);
                }
            }
        }
    }

    // 2d. Radial-Symmetry Phase-Shifted Interlocking (`theta` + `theta + PI/k`) for even-pointed
    // stars (8-point star -> 22.5 deg) and wavy gears (12 waves -> 15 deg) where 180 deg maps teeth onto teeth.
    if let Some(phase) = radial_phase {
        if Instant::now() < deadline {
            let ph_theta = (theta + phase).rem_euclid(TAU);
            if angle_allowed(prep, ph_theta) {
                let p_ph_raw = build_instance(
                    prep,
                    spec_idx,
                    0,
                    RigidTransform::around_pivot(ph_theta, pp.pivot, Vec2::ZERO),
                );
                let (p_ph_vec, wp, hp) = normalize_cluster(vec![p_ph_raw]);
                let p_ph = &p_ph_vec[0];
                let mut best_ph_v: Option<(f64, PlacedInstance)> = None;
                for i in 0..7 {
                    let frac = (i as f64 / 6.0) - 0.5;
                    let dx = 0.5 * (sw - wp) + frac * 0.65 * sw;
                    let cand = [translate_instance(p_ph, 0, Vec2::new(dx, 0.0))];
                    if let Some(dy) = min_clear_shift(
                        &single_m,
                        &cand,
                        Vec2::new(0.0, 1.0),
                        -0.65 * hp,
                        sh + safe_gap + 0.5,
                        prep,
                        safe_gap,
                    ) {
                        let placed_p = translate_instance(&cand[0], 0, Vec2::new(0.0, dy));
                        let comb = p0.aabb.union(placed_p.aabb);
                        if comb.height() <= sheet_w - 2e-4 {
                            let ba = comb.width() * comb.height();
                            if best_ph_v.as_ref().is_none_or(|(b, _)| ba < *b) {
                                best_ph_v = Some((ba, placed_p));
                            }
                        }
                    }
                }
                if let Some((_, partner)) = best_ph_v {
                    let (cm, cw, ch) = normalize_cluster(vec![p0.clone(), partner]);
                    if let Some(c) = fit_lattice_cell(spec_idx, cm.clone(), cw, ch, true, prep, safe_gap) {
                        out.push(c);
                    }
                    if ch <= sheet_w * 0.65 && Instant::now() < deadline {
                        if let Some(c) = fit_lattice_cell(spec_idx, cm, cw, ch, false, prep, safe_gap) {
                            out.push(c);
                        }
                    }
                }
            }
        }
    }
}

/// Detects curved-arc pieces (e.g. curved waistbands / collars):
/// `area / convex_hull_area < 0.72 && hull_aspect > 3.5` (or 0-deg parallel `self_pair` with concave arc aspect).
/// Returns the local chord angle (longest convex-hull diameter direction) in radians.
pub(crate) fn detect_curved_arc_chord(prep: &PreparedProblem, spec_idx: usize) -> Option<f64> {
    let pp = &prep.pieces[spec_idx];
    if pp.clean_poly.len() < 5 {
        return None;
    }
    let hull = crate::geom::offset::convex_hull(&pp.clean_poly);
    if hull.len() < 3 {
        return None;
    }
    let hull_area = crate::geom::polygon_area(&hull);
    if hull_area <= 1.0 {
        return None;
    }
    let solidity = pp.area / hull_area;

    // Prefer the single longest convex-hull edge when it dominates all other hull edges (`> 2.6x`):
    // on every curved collar / horseshoe, that bridge edge is the exact symmetric mouth chord between
    // the two tips (`0.0 deg` skew), whereas longest diameter skews ~7 deg diagonally to the outer corner.
    let mut top_edge_len = 0.0_f64;
    let mut second_edge_len = 0.0_f64;
    let mut top_edge_vec = Vec2::new(1.0, 0.0);
    for i in 0..hull.len() {
        let e = hull[(i + 1) % hull.len()] - hull[i];
        let elen = e.norm_sq().sqrt();
        if elen > top_edge_len {
            second_edge_len = top_edge_len;
            top_edge_len = elen;
            top_edge_vec = e;
        } else if elen > second_edge_len {
            second_edge_len = elen;
        }
    }

    // Longest hull diameter = span & fallback chord axis
    let mut best_d2 = 0.0_f64;
    let mut diam_vec = Vec2::new(1.0, 0.0);
    for i in 0..hull.len() {
        for j in (i + 1)..hull.len() {
            let d = hull[j] - hull[i];
            let d2 = d.norm_sq();
            if d2 > best_d2 {
                best_d2 = d2;
                diam_vec = d;
            }
        }
    }
    let diam_len = best_d2.sqrt();
    if diam_len <= 1e-3 {
        return None;
    }
    let chord_vec = if top_edge_len > second_edge_len * 2.6 && top_edge_len > 1e-3 {
        top_edge_vec
    } else {
        diam_vec
    };
    let chord_len = chord_vec.norm_sq().sqrt().max(1e-3);
    let ux = chord_vec.x / chord_len;
    let uy = chord_vec.y / chord_len;
    let mut min_p = f64::INFINITY;
    let mut max_p = f64::NEG_INFINITY;
    for &v in &hull {
        let proj = -uy * v.x + ux * v.y;
        min_p = min_p.min(proj);
        max_p = max_p.max(proj);
    }
    let chord_thick = (max_p - min_p).max(1e-3);
    let aspect = diam_len / chord_thick;
    let bbox_fill = pp.area / (diam_len * chord_thick).max(1.0);

    let is_0deg_self_pair = pp.self_pair.as_ref().is_some_and(|sp| {
        let d = (sp.partner_theta - sp.base_theta).abs().rem_euclid(TAU);
        d < 0.14 || (TAU - d) < 0.14
    });

    if (solidity < 0.76 && aspect > 2.4)
        || (bbox_fill < 0.44 && aspect > 2.1 && pp.clean_poly.len() >= 8)
        || (is_0deg_self_pair && solidity < 0.82 && aspect > 2.3)
    {
        Some(chord_vec.y.atan2(chord_vec.x))
    } else {
        None
    }
}

/// Evaluates specialized unidirectional 1-member `(((((((` cells for a curved arc:
/// locks 1 single orientation (never 180°-flipped `()` hollow pairs) with chord vertical along W
/// (`u = (dx_min, 0)`) AND chord horizontal along L (`v = (0, dy_min)` stacked `C` column).
fn evaluate_curved_arc_cells(
    prep: &PreparedProblem,
    spec_idx: usize,
    chord_angle: f64,
    safe_gap: f64,
    deadline: Instant,
) -> Vec<LatticeCell> {
    let pp = &prep.pieces[spec_idx];
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);
    let mut thetas: Vec<f64> = Vec::with_capacity(24);
    let push_ang = |list: &mut Vec<f64>, raw: f64| {
        let t = raw.rem_euclid(TAU);
        if angle_allowed(prep, t)
            && !list.iter().any(|&e| {
                let d = (e - t).abs().rem_euclid(TAU);
                d < 0.008 || (TAU - d) < 0.008
            })
        {
            list.push(t);
        }
    };

    if continuous {
        let theta_v = (FRAC_PI_2 - chord_angle).rem_euclid(TAU);
        let theta_h = (-chord_angle).rem_euclid(TAU);
        for base in [theta_v, theta_v + PI, theta_h, theta_h + PI] {
            for deg in [0.0_f64, -1.8, 1.8, -4.5, 4.5, -8.5, 8.5] {
                push_ang(&mut thetas, base + deg.to_radians());
            }
        }
        if let Some(sp) = &pp.self_pair {
            push_ang(&mut thetas, sp.base_theta);
            push_ang(&mut thetas, sp.base_theta + FRAC_PI_2);
        }
    } else if let RotationPolicy::AllowedAnglesRad(angs) = &prep.problem.constraints.rotation {
        for &a in angs {
            push_ang(&mut thetas, a);
        }
    }

    let mut out = Vec::with_capacity(thetas.len() * 2);
    for theta in thetas {
        if Instant::now() >= deadline {
            break;
        }
        let p0_raw = build_instance(
            prep,
            spec_idx,
            0,
            RigidTransform::around_pivot(theta, pp.pivot, Vec2::ZERO),
        );
        let (single_m, sw, sh) = normalize_cluster(vec![p0_raw]);
        // 1. Horizontal rows (`u = (dx_min, 0)`): vertical chord `(((((((` running along +x
        if let Some(c) = fit_lattice_cell(spec_idx, single_m.clone(), sw, sh, true, prep, safe_gap) {
            out.push(c);
        }
        // 2. Vertical column (`v = (0, dy_min)`): horizontal chord stacked `C` column along +y
        if sh <= prep.problem.width - 2e-4 {
            if let Some(c) = fit_lattice_cell(spec_idx, single_m, sw, sh, false, prep, safe_gap) {
                out.push(c);
            }
        }
    }
    out
}

/// Single-selection wrapper (V10 extended selection rules with `k` cells).
pub fn best_cells_for_spec(
    prep: &PreparedProblem,
    spec_idx: usize,
    k: usize,
    deadline: Instant,
) -> Vec<LatticeCell> {
    best_cells_for_spec_multi(prep, spec_idx, &[CellSelection { k, extended: true }], deadline)
        .pop()
        .unwrap_or_default()
}

/// One top-K selection request over the shared synthesized candidate pool of a spec.
#[derive(Clone, Copy, Debug)]
pub struct CellSelection {
    pub k: usize,
    /// `false` = V9 classic quotas (lead 2, MBR slots `0..4`, strip `3k/4`, pair at slot 4);
    /// `true` = V10 extended quotas (lead 4, true-MBR slots `4..6`, strip `7k/10`, pair at slot 6).
    pub extended: bool,
}

/// Synthesizes the candidate cell pool of `spec_idx` ONCE and returns one selection per request in `sels`.
pub fn best_cells_for_spec_multi(
    prep: &PreparedProblem,
    spec_idx: usize,
    sels: &[CellSelection],
    deadline: Instant,
) -> Vec<Vec<LatticeCell>> {
    let empty = || vec![Vec::new(); sels.len()];
    let spec = &prep.problem.pieces[spec_idx];
    if prep.n_max_strict * spec.quantity <= 1 || Instant::now() >= deadline {
        return empty();
    }
    let safe_gap = prep.s1_gap;
    let pp = &prep.pieces[spec_idx];
    let set_area = prep.problem.set_area().max(1.0);
    let curved_chord = detect_curved_arc_chord(prep, spec_idx);
    let min_gate = if curved_chord.is_some() {
        (set_area * 0.003).min(900.0)
    } else {
        (set_area * 0.015).min(2400.0)
    };
    let max_pa = prep.pieces.iter().map(|p| p.area).fold(0.0_f64, f64::max);
    if max_pa >= min_gate && pp.area * (spec.quantity as f64) < min_gate {
        return empty();
    }
    let is_secondary = max_pa >= min_gate && pp.area * (spec.quantity as f64) < set_area * 0.055;

    // Specialized unidirectional 1-member `(((((((` / stacked-`C` LatticeCell for curved arcs
    if let Some(chord_angle) = curved_chord {
        let arc_pool =
            evaluate_curved_arc_cells(prep, spec_idx, chord_angle, safe_gap, deadline);
        if !arc_pool.is_empty() {
          return sels.iter().map(|sel| {
            let k = sel.k;
            let mut arc_cells = arc_pool.clone();
            let mut selected = Vec::with_capacity(k);
            let same_cell = |p: &LatticeCell, c: &LatticeCell| {
                (p.u.x - c.u.x).abs() < 2.0 && (p.v.y - c.v.y).abs() < 2.0
            };
            if sel.extended {
                // C2 (P2-S0): rank by overhang-adjusted density and interleave modes, so the best row cell
                // AND the best stacked cell both sit in `selected[0..2]` (the ext `try_indices` cap reaches `0..4`).
                let est_copies = ((prep.n_max_strict * 4 / 5).max(4)) * spec.quantity.max(1);
                let sheet_w = prep.problem.width;
                let mut scored: Vec<(f64, LatticeCell)> = arc_cells
                    .drain(..)
                    .map(|c| (overhang_adjusted_strip_density(&c, est_copies, sheet_w, 1e-4), c))
                    .collect();
                scored.sort_by(|a, b| crate::geom::cmp_f64_desc(a.0, b.0));
                arc_cells = scored.into_iter().map(|(_, c)| c).collect();
                let quota = (k / 2).max(2);
                let mut lists: [Vec<&LatticeCell>; 2] = [Vec::new(), Vec::new()];
                for c in &arc_cells {
                    let m = usize::from(c.u.y.abs() > 1e-9);
                    if lists[m].len() < quota && !lists[m].iter().any(|p| same_cell(p, c)) {
                        lists[m].push(c);
                    }
                }
                let first = arc_cells.first().map_or(0, |c| usize::from(c.u.y.abs() > 1e-9));
                for i in 0..quota {
                    for m in [first, 1 - first] {
                        if let Some(c) = lists[m].get(i) {
                            if selected.len() < k && !selected.iter().any(|p| same_cell(p, c)) {
                                selected.push((*c).clone());
                            }
                        }
                    }
                }
            } else {
                // Keep top horizontal-row `(((((((` cells AND top vertical-column stacked-`C` cells (classic, golden)
                arc_cells
                    .sort_by(|a, b| crate::geom::cmp_f64_desc(a.strip_density, b.strip_density));
                for want_horiz in [true, false] {
                    let mut picked_mode = 0usize;
                    for c in &arc_cells {
                        let is_h = c.u.y.abs() <= 1e-9;
                        if is_h != want_horiz {
                            continue;
                        }
                        if !selected.iter().any(|p| same_cell(p, c)) {
                            selected.push(c.clone());
                            picked_mode += 1;
                            if picked_mode >= (k / 2).max(2) || selected.len() >= k {
                                break;
                            }
                        }
                    }
                }
            }
            arc_cells
                .sort_by(|a, b| crate::geom::cmp_f64_desc(a.bulk_density, b.bulk_density));
            for c in &arc_cells {
                if selected.len() >= k {
                    break;
                }
                if !selected.iter().any(|p: &LatticeCell| {
                    (p.u.x - c.u.x).abs() < 2.0 && (p.v.y - c.v.y).abs() < 2.0
                }) {
                    selected.push(c.clone());
                }
            }
            selected
          }).collect();
        }
    }

    if let Shape::Circle { radius } = &spec.shape {
        let p0 = build_instance(
            prep,
            spec_idx,
            0,
            RigidTransform::around_pivot(0.0, Vec2::ZERO, Vec2::new(*radius, *radius)),
        );
        let (members, cw, ch) = normalize_cluster(vec![p0]);
        // +1e-6 prevents 1-ULP cancellation (`r - (r + d) < d`) in `PolesSoa::violates_gap`
        let d = 2.0 * (*radius) + safe_gap + 1e-6;
        let h_hex = d * 0.866_025_403_784_438_7;
        let bases = [
            (Vec2::new(d, 0.0), Vec2::new(0.5 * d, h_hex)),
            (Vec2::new(h_hex, 0.5 * d), Vec2::new(0.0, d)),
            (Vec2::new(d, 0.0), Vec2::new(0.0, d)),
        ];
        let mut cells = Vec::new();
        for (u, v) in bases {
            if verify_lattice_basis(&members, cw, ch, u, v, prep, safe_gap) {
                let det = u.cross(v).abs();
                let bulk_density = pp.area / det;
                let (strip_density, top_shelf_h) =
                    eval_strip_metrics(&members, cw, u, v, &[pp.area], prep.problem.width, 1e-4);
                if strip_density > 1e-6 {
                    cells.push(LatticeCell {
                        spec_idx,
                        members: members.clone(),
                        comb_w: cw,
                        comb_h: ch,
                        u,
                        v,
                        bulk_density,
                        strip_density,
                        top_shelf_h,
                        co_guests: Vec::new(),
                    });
                }
            }
        }
        cells.sort_by(|a, b| crate::geom::cmp_f64_desc(a.strip_density, b.strip_density));
        return sels
            .iter()
            .map(|sel| {
                let mut c = cells.clone();
                c.truncate(sel.k);
                c
            })
            .collect();
    }

    // Collect deduplicated candidate angles in [0, PI) under Continuous, or exact allowed angles
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);
    let mut thetas: Vec<f64> = Vec::with_capacity(48);
    let push_theta = |list: &mut Vec<f64>, raw: f64, period: f64, tol: f64| {
        let t = raw.rem_euclid(period);
        if !list.iter().any(|&e| {
            let d = (e - t).abs();
            d <= tol || (period - d) <= tol
        }) {
            list.push(t);
        }
    };

    if continuous {
        if let Some(sp) = &pp.self_pair {
            push_theta(&mut thetas, sp.base_theta, PI, 0.022);
            push_theta(&mut thetas, sp.base_theta + FRAC_PI_2, PI, 0.022);
        }
        for &a in &pp.candidate_angles {
            push_theta(&mut thetas, a, PI, 0.022);
        }
        let grid_steps = if pp.clean_poly.len() > 140 {
            10
        } else if is_secondary {
            14
        } else if pp.clean_poly.len() > 64 {
            22
        } else {
            30
        };
        for s in 0..grid_steps {
            push_theta(&mut thetas, PI * (s as f64 / grid_steps as f64), PI, 0.028);
        }
    } else if let RotationPolicy::AllowedAnglesRad(angs) = &prep.problem.constraints.rotation {
        for &a in angs {
            push_theta(&mut thetas, a, TAU, 0.01);
        }
    }

    let radial_phase = if continuous {
        crate::solver::pair::detect_radial_interlock_phase(&pp.clean_poly, pp.area, pp.pivot)
    } else {
        None
    };

    let mut all_cells = Vec::with_capacity(thetas.len() * 3);
    for &th in &thetas {
        if Instant::now() >= deadline {
            break;
        }
        evaluate_angle_cells(prep, spec_idx, th, safe_gap, radial_phase, deadline, &mut all_cells);
    }

    let est_copies = ((prep.n_max_strict * 4 / 5).max(4)) * spec.quantity.max(1);
    let sheet_w = prep.problem.width;

    // Row-Cliff Angle Snapping + Fine Strip Polish:
    // Targets both top overhang-adjusted strip winners AND cells within 24% of unlocking +1 extra row in W = 1500 mm!
    if continuous && !is_secondary && !all_cells.is_empty() && Instant::now() < deadline {
        all_cells.sort_by(|a, b| {
            crate::geom::cmp_f64_desc(
                overhang_adjusted_strip_density(a, est_copies, sheet_w, 1e-4),
                overhang_adjusted_strip_density(b, est_copies, sheet_w, 1e-4),
            )
        });
        let mut refine_seeds: Vec<f64> = Vec::with_capacity(4);
        for c in &all_cells {
            let th0 = c.members[0].tf.theta.rem_euclid(PI);
            if !refine_seeds.iter().any(|&e| (e - th0).abs() < 0.05) {
                refine_seeds.push(th0);
                if refine_seeds.len() >= 2 {
                    break;
                }
            }
        }
        // Also add up to 2 cliff-edge angles close to fitting one additional vertical row
        for c in &all_cells {
            if c.top_shelf_h > 1.0 && (c.v.y - c.top_shelf_h) <= 0.24 * c.v.y {
                let th0 = c.members[0].tf.theta.rem_euclid(PI);
                if !refine_seeds.iter().any(|&e| (e - th0).abs() < 0.04) {
                    refine_seeds.push(th0);
                    if refine_seeds.len() >= 4 {
                        break;
                    }
                }
            }
        }
        for base_th in refine_seeds {
            for deg in [-2.6_f64, -1.6, -0.8, 0.8, 1.6, 2.6] {
                if Instant::now() >= deadline {
                    break;
                }
                let th = (base_th + deg.to_radians()).rem_euclid(PI);
                evaluate_angle_cells(prep, spec_idx, th, safe_gap, radial_phase, deadline, &mut all_cells);
            }
        }
    }

    if all_cells.is_empty() {
        return empty();
    }
    let pool = all_cells;
    sels.iter()
        .map(|sel| {
            if sel.extended {
                select_cells_extended_v10(pp, pool.clone(), sel.k, est_copies, sheet_w)
            } else {
                select_cells_classic_v9(pp, pool.clone(), sel.k, est_copies, sheet_w)
            }
        })
        .collect()
}

/// `row_cliff`-collapsing distinctness test shared by both selectors.
fn cell_is_distinct(cand: &LatticeCell, picked: &[LatticeCell], sheet_w: f64) -> bool {
    let rows_in_w = |c: &LatticeCell| -> usize {
        (((sheet_w - 2e-4 - c.comb_h).max(0.0) / c.v.y.max(1.0)).floor() as usize) + 1
    };
    let cand_rows = rows_in_w(cand);
    let cand_th = cand.members[0].tf.theta;
    let cand_horiz = cand.u.y.abs() <= 1e-9;
    !picked.iter().any(|p| {
        let same_dims = p.members.len() == cand.members.len()
            && (p.u.x - cand.u.x).abs() < 2.5
            && (p.v.y - cand.v.y).abs() < 2.5
            && (p.comb_w - cand.comb_w).abs() < 8.0;
        let same_family = p.members.len() == cand.members.len()
            && (p.u.y.abs() <= 1e-9) == cand_horiz
            && rows_in_w(p) == cand_rows
            && (p.members[0].tf.theta - cand_th).sin().abs() < 0.085
            && p.is_flat_orthogonal() == cand.is_flat_orthogonal();
        same_dims || same_family
    })
}

/// V9 (`64be715`) classic top-K selection, kept bit-exact for lattice variants `0..FIRST_EXT_VARIANT`.
fn select_cells_classic_v9(
    pp: &crate::solver::PreparedPiece,
    mut all_cells: Vec<LatticeCell>,
    k: usize,
    est_copies: usize,
    sheet_w: f64,
) -> Vec<LatticeCell> {
    let is_distinct = |c: &LatticeCell, sel: &[LatticeCell]| cell_is_distinct(c, sel, sheet_w);
    let mut selected = Vec::with_capacity(k);
    let strip_key = |c: &LatticeCell| -> f64 {
        let horiz_bonus = if c.u.y.abs() <= 1e-9 { 2e-5 } else { 0.0 };
        let flat_bonus = if c.is_flat_orthogonal() { 4e-5 } else { 0.0 };
        overhang_adjusted_strip_density(c, est_copies, sheet_w, 1e-4) + horiz_bonus + flat_bonus
            - (c.members.len() as f64) * 5e-5
    };
    all_cells.sort_by(|a, b| strip_key(b).total_cmp(&strip_key(a)));

    let lead_quota = 2.min(k);
    for c in &all_cells {
        if selected.len() >= lead_quota {
            break;
        }
        if is_distinct(c, &selected) {
            selected.push(c.clone());
        }
    }

    // Reserve dedicated early slots (within `0..4`) for flat-seam MBR Horizontal & MBR Vertical cells
    if k >= 4 && !pp.candidate_angles.is_empty() {
        let mbr_h = pp.candidate_angles[0];
        let mbr_v = (mbr_h + FRAC_PI_2).rem_euclid(PI);
        for target_ax in [mbr_h, mbr_v] {
            if selected.len() >= 4 {
                break;
            }
            let already_has_ax = selected.iter().any(|p| {
                p.is_flat_orthogonal() && (p.members[0].tf.theta - target_ax).sin().abs() <= 0.12
            });
            if !already_has_ax {
                if let Some(flat_mbr) = all_cells.iter().find(|c| {
                    c.is_flat_orthogonal()
                        && (c.members[0].tf.theta - target_ax).sin().abs() <= 0.12
                        && is_distinct(c, &selected)
                }) {
                    selected.push(flat_mbr.clone());
                } else if let Some(orth_any) = all_cells.iter().find(|c| {
                    (c.members[0].tf.theta - target_ax).sin().abs() <= 0.20
                        && is_distinct(c, &selected)
                }) {
                    selected.push(orth_any.clone());
                }
            }
        }
    }

    let strip_quota = ((k * 3) / 4).max(selected.len()).min(k);
    for c in &all_cells {
        if selected.len() >= strip_quota {
            break;
        }
        if is_distinct(c, &selected) {
            selected.push(c.clone());
        }
    }

    let bulk_key = |c: &LatticeCell| -> f64 { c.bulk_density - (c.members.len() as f64) * 5e-5 };
    all_cells.sort_by(|a, b| bulk_key(b).total_cmp(&bulk_key(a)));
    for c in &all_cells {
        if selected.len() >= k {
            break;
        }
        if is_distinct(c, &selected) {
            selected.push(c.clone());
        }
    }

    // Complementary 2-member pair orientation at middle slot `4` (V9 placement)
    if k >= 6 && selected.len() >= 5 {
        for want_upright in [true, false] {
            let has_orient_pair = selected
                .iter()
                .any(|p| p.members.len() == 2 && (p.comb_h > p.comb_w) == want_upright);
            if !has_orient_pair {
                if let Some(pair_c) = all_cells.iter().find(|c| {
                    c.members.len() == 2
                        && (c.comb_h > c.comb_w) == want_upright
                        && is_distinct(c, &selected)
                }) {
                    selected.insert(4, pair_c.clone());
                    break;
                }
            }
        }
    }
    selected
}

/// V10 extended top-K selection (lead 4, true-MBR orthogonal slots `4..6`, pair at slot 6).
fn select_cells_extended_v10(
    pp: &crate::solver::PreparedPiece,
    mut all_cells: Vec<LatticeCell>,
    k: usize,
    est_copies: usize,
    sheet_w: f64,
) -> Vec<LatticeCell> {
    let is_distinct = |c: &LatticeCell, sel: &[LatticeCell]| cell_is_distinct(c, sel, sheet_w);

    let mut selected = Vec::with_capacity(k);
    let strip_key = |c: &LatticeCell| -> f64 {
        let horiz_bonus = if c.u.y.abs() <= 1e-9 { 2e-5 } else { 0.0 };
        let flat_bonus = if c.is_flat_orthogonal() { 4e-5 } else { 0.0 };
        overhang_adjusted_strip_density(c, est_copies, sheet_w, 1e-4) + horiz_bonus + flat_bonus
            - (c.members.len() as f64) * 5e-5
    };
    all_cells.sort_by(|a, b| strip_key(b).total_cmp(&strip_key(a)));

    let lead_quota = 4.min(k);
    for c in &all_cells {
        if selected.len() >= lead_quota {
            break;
        }
        if is_distinct(c, &selected) {
            selected.push(c.clone());
        }
    }

    // Reserve dedicated orthogonal slots (`4..6`) using the true minimum-bounding-rectangle horizontal & vertical axes
    if k >= 6 && !pp.candidate_angles.is_empty() {
        let true_mbr_h = all_cells
            .iter()
            .filter(|c| c.members.len() == 1)
            .min_by(|a, b| (a.comb_w * a.comb_h).total_cmp(&(b.comb_w * b.comb_h)))
            .map(|c| {
                let th = c.members[0].tf.theta.rem_euclid(PI);
                if c.comb_w >= c.comb_h {
                    th
                } else {
                    (th + FRAC_PI_2).rem_euclid(PI)
                }
            })
            .unwrap_or_else(|| pp.candidate_angles[0].rem_euclid(PI));
        let true_mbr_v = (true_mbr_h + FRAC_PI_2).rem_euclid(PI);
        for target_ax in [true_mbr_h, true_mbr_v] {
            if selected.len() >= 6 {
                break;
            }
            let already_has_ax = selected.iter().any(|p| {
                p.is_flat_orthogonal() && (p.members[0].tf.theta - target_ax).sin().abs() <= 0.12
            });
            if !already_has_ax {
                if let Some(flat_mbr) = all_cells.iter().find(|c| {
                    c.is_flat_orthogonal()
                        && (c.members[0].tf.theta - target_ax).sin().abs() <= 0.12
                        && is_distinct(c, &selected)
                }) {
                    selected.push(flat_mbr.clone());
                } else if let Some(orth_any) = all_cells.iter().find(|c| {
                    (c.members[0].tf.theta - target_ax).sin().abs() <= 0.20
                        && is_distinct(c, &selected)
                }) {
                    selected.push(orth_any.clone());
                }
            }
        }
    }

    let strip_quota = ((k * 7) / 10).max(selected.len()).min(k);
    for c in &all_cells {
        if selected.len() >= strip_quota {
            break;
        }
        if is_distinct(c, &selected) {
            selected.push(c.clone());
        }
    }

    let bulk_key = |c: &LatticeCell| -> f64 { c.bulk_density - (c.members.len() as f64) * 5e-5 };
    all_cells.sort_by(|a, b| bulk_key(b).total_cmp(&bulk_key(a)));
    for c in &all_cells {
        if selected.len() >= k {
            break;
        }
        if is_distinct(c, &selected) {
            selected.push(c.clone());
        }
    }

    // Insert the complementary 2-member pair orientation at middle slot `6` (never touching `0..4` top strip slots
    // or `len-3..len` `prefer_bulk_cell` tail slots needed by `set_000020`!) so `find_self_orthogonal_lane_split`
    // always sees both upright and horizontal 2-member pair cells!
    if k >= 7 && selected.len() >= 7 {
        for want_upright in [true, false] {
            let has_orient_pair = selected
                .iter()
                .any(|p| p.members.len() == 2 && (p.comb_h > p.comb_w) == want_upright);
            if !has_orient_pair {
                if let Some(pair_c) = all_cells.iter().find(|c| {
                    c.members.len() == 2
                        && (c.comb_h > c.comb_w) == want_upright
                        && is_distinct(c, &selected)
                }) {
                    selected.insert(6, pair_c.clone());
                    if selected.len() > k + 1 {
                        selected.remove(7);
                    }
                    break;
                }
            }
        }
    }
    selected
}

/// Discovers zero-period co-tiling guest slots (`CoTileSlot`) inside the inter-row / intra-pair oval
/// cavities of concave `LatticeCell`s without expanding `(u, v)` by even `0.01 mm`.
fn attach_zero_period_co_guests(
    prep: &PreparedProblem,
    cells: &mut [Vec<LatticeCell>],
    deadline: Instant,
    ext: bool,
) {
    if prep.pieces.len() < 2 || Instant::now() >= deadline {
        return;
    }
    let safe_gap = prep.s1_gap;
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);

    let mut guest_specs: Vec<usize> = (0..prep.pieces.len())
        .filter(|&g| prep.problem.pieces[g].quantity > 0 && prep.pieces[g].area <= 38_000.0)
        .collect();
    if guest_specs.is_empty() {
        return;
    }
    guest_specs.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));

    // Prebuild AABB-centered rotated prototypes for each candidate guest spec
    let mut guest_protos: Vec<Vec<(PlacedInstance, f64)>> = vec![Vec::new(); prep.pieces.len()];
    for &g_idx in &guest_specs {
        let gp = &prep.pieces[g_idx];
        let mut angs: Vec<f64> = Vec::with_capacity(6);
        let push_a = |list: &mut Vec<f64>, raw: f64| {
            if list.len() >= 6 {
                return;
            }
            let t = raw.rem_euclid(TAU);
            if angle_allowed(prep, t)
                && !list.iter().any(|&e| {
                    let d = (e - t).abs().rem_euclid(TAU);
                    d < 0.02 || (TAU - d) < 0.02
                })
            {
                list.push(t);
            }
        };
        if matches!(prep.problem.pieces[g_idx].shape, Shape::Circle { .. }) {
            push_a(&mut angs, 0.0);
        } else {
            if let Some(&a0) = gp.candidate_angles.first() {
                push_a(&mut angs, a0);
                if continuous {
                    push_a(&mut angs, a0 + PI);
                    push_a(&mut angs, a0 + FRAC_PI_2);
                    push_a(&mut angs, a0 + PI + FRAC_PI_2);
                }
            }
            for &a in gp.candidate_angles.iter().take(6) {
                push_a(&mut angs, a);
            }
        }
        let mut list = Vec::with_capacity(angs.len());
        for th in angs {
            let raw = build_instance(
                prep,
                g_idx,
                0,
                RigidTransform::around_pivot(th, gp.pivot, Vec2::ZERO),
            );
            let cx = 0.5 * (raw.aabb.min_x + raw.aabb.max_x);
            let cy = 0.5 * (raw.aabb.min_y + raw.aabb.max_y);
            let centered = translate_instance(&raw, 0, Vec2::new(-cx, -cy));
            let min_dim = centered.aabb.width().min(centered.aabb.height());
            list.push((centered, min_dim));
        }
        guest_protos[g_idx] = list;
    }

    const NEIGHBORS_8: [(isize, isize); 8] = [
        (-1, 0),
        (1, 0),
        (0, -1),
        (0, 1),
        (-1, -1),
        (1, -1),
        (-1, 1),
        (1, 1),
    ];

    cells
        .par_iter_mut()
        .enumerate()
        .for_each(|(h_idx, cell_list)| {
            if prep.pieces[h_idx].area < 12_000.0 || Instant::now() >= deadline {
                return;
            }
            for cell in cell_list.iter_mut() {
                if Instant::now() >= deadline || cell.bulk_density >= 0.91 {
                    continue;
                }
                let det = cell.u.cross(cell.v).abs();
                let cluster_area: f64 = cell
                    .members
                    .iter()
                    .map(|m| prep.pieces[m.spec_idx].area)
                    .sum();
                let void_budget = (det - cluster_area).max(0.0);
                if void_budget < 650.0 {
                    continue;
                }

                // 3x3 periodic ring of host obstacles around fundamental domain
                let mut ring_a = Vec::with_capacity(cell.members.len() * 9);
                for j in -1..=1isize {
                    for i in -1..=1isize {
                        let d = cell.u * (i as f64) + cell.v * (j as f64);
                        for m in &cell.members {
                            ring_a.push(translate_instance(m, 0, d));
                        }
                    }
                }

                // Sample fundamental + inter-row domain to locate deep oval void centers
                let dom_w = cell.u.x.max(cell.comb_w);
                let dom_h = (cell.v.y + 0.45 * cell.comb_h).max(cell.comb_h);
                let mut raw_samples = Vec::with_capacity(88);
                raw_samples.push(Vec2::new(0.5 * cell.comb_w, 0.5 * cell.comb_h));
                raw_samples.push(Vec2::new(
                    0.5 * cell.comb_w + 0.5 * cell.v.x,
                    cell.v.y,
                ));
                raw_samples.push(Vec2::new(
                    cell.u.x,
                    0.5 * cell.comb_h + 0.5 * cell.u.y,
                ));
                for gy in 0..9 {
                    let py = dom_h * ((gy as f64 + 0.5) / 9.0);
                    for gx in 0..9 {
                        let px = dom_w * ((gx as f64 + 0.5) / 9.0);
                        raw_samples.push(Vec2::new(px, py));
                    }
                }

                let mut scored_pts: Vec<(f64, Vec2)> = Vec::with_capacity(32);
                'pt_eval: for pt in raw_samples {
                    let mut min_clr = f64::INFINITY;
                    for obs in &ring_a {
                        let eb = obs.aabb.expanded(min_clr);
                        if pt.x < eb.min_x || pt.x > eb.max_x || pt.y < eb.min_y || pt.y > eb.max_y {
                            continue;
                        }
                        let d = match &prep.problem.pieces[obs.spec_idx].shape {
                            Shape::Polygon { .. } => {
                                if pt.x >= obs.aabb.min_x
                                    && pt.x <= obs.aabb.max_x
                                    && pt.y >= obs.aabb.min_y
                                    && pt.y <= obs.aabb.max_y
                                    && point_in_polygon(pt, &obs.world_poly)
                                {
                                    continue 'pt_eval;
                                }
                                point_to_polygon_boundary_dist(pt, &obs.world_poly)
                            }
                            Shape::Circle { radius } => {
                                let cd = pt.dist(obs.world_center) - *radius;
                                if cd <= 0.0 {
                                    continue 'pt_eval;
                                }
                                cd
                            }
                        };
                        if d < min_clr {
                            min_clr = d;
                            if min_clr < safe_gap + 2.5 {
                                continue 'pt_eval;
                            }
                        }
                    }
                    if min_clr.is_finite() && min_clr >= safe_gap + 2.5 {
                        scored_pts.push((min_clr, pt));
                    }
                }
                if scored_pts.is_empty() {
                    continue;
                }
                scored_pts.sort_by(|a, b| b.0.total_cmp(&a.0));
                let mut peaks: Vec<(f64, Vec2)> = Vec::with_capacity(4);
                for (clr, pt) in scored_pts {
                    let duplicate_periodic = peaks.iter().any(|&(_, q)| {
                        NEIGHBORS_8
                            .iter()
                            .chain(std::iter::once(&(0, 0)))
                            .any(|&(ni, nj)| {
                                let qp = q + cell.u * (ni as f64) + cell.v * (nj as f64);
                                qp.dist_sq(pt) < 34.0 * 34.0
                            })
                    });
                    if !duplicate_periodic {
                        peaks.push((clr, pt));
                        if peaks.len() >= 4 {
                            break;
                        }
                    }
                }

                for &g_idx in &guest_specs {
                    if g_idx == h_idx
                        || prep.pieces[g_idx].area > void_budget * 0.84
                        || Instant::now() >= deadline
                    {
                        continue;
                    }
                    let mut local_aligned: Vec<(PlacedInstance, f64)> = Vec::new();
                    if ext
                        && continuous
                        && !matches!(prep.problem.pieces[g_idx].shape, Shape::Circle { .. })
                        && !guest_protos[g_idx].is_empty()
                    {
                        let base_g_th = guest_protos[g_idx][0].0.tf.theta;
                        let u_ang = cell.u.y.atan2(cell.u.x);
                        let v_ang = cell.v.y.atan2(cell.v.x);
                        for ax in [u_ang, u_ang + PI, v_ang, v_ang + PI] {
                            let th = (base_g_th + ax).rem_euclid(TAU);
                            if angle_allowed(prep, th)
                                && !guest_protos[g_idx].iter().any(|(p, _)| {
                                    let d = (p.tf.theta - th).abs().rem_euclid(TAU);
                                    d < 0.035 || (TAU - d) < 0.035
                                })
                                && !local_aligned.iter().any(|(p, _)| {
                                    let d = (p.tf.theta - th).abs().rem_euclid(TAU);
                                    d < 0.035 || (TAU - d) < 0.035
                                })
                            {
                                let gp = &prep.pieces[g_idx];
                                let raw = build_instance(
                                    prep,
                                    g_idx,
                                    0,
                                    RigidTransform::around_pivot(th, gp.pivot, Vec2::ZERO),
                                );
                                let cx = 0.5 * (raw.aabb.min_x + raw.aabb.max_x);
                                let cy = 0.5 * (raw.aabb.min_y + raw.aabb.max_y);
                                let centered = translate_instance(&raw, 0, Vec2::new(-cx, -cy));
                                let md = centered.aabb.width().min(centered.aabb.height());
                                local_aligned.push((centered, md));
                            }
                        }
                    }
                    let protos = &guest_protos[g_idx];
                    let max_slots = if peaks.len() >= 2
                        && prep.pieces[g_idx].area * 2.0 <= void_budget * 0.80
                    {
                        2usize
                    } else {
                        1usize
                    };
                    let mut accepted: Vec<PlacedInstance> = Vec::new();
                    for &(p_clr, p_pt) in &peaks {
                        if accepted.len() >= max_slots {
                            break;
                        }
                        let mut placed_here: Option<PlacedInstance> = None;
                        'proto_try: for (proto, min_dim) in protos.iter().chain(local_aligned.iter()) {
                            if *min_dim > p_clr * 2.9 + 38.0 {
                                continue;
                            }
                            for &(ox, oy) in &[
                                (0.0_f64, 0.0_f64),
                                (-12.0, 0.0),
                                (12.0, 0.0),
                                (0.0, -8.0),
                                (0.0, 8.0),
                                (-24.0, 0.0),
                                (24.0, 0.0),
                            ] {
                                let cand = translate_instance(proto, 0, p_pt + Vec2::new(ox, oy));
                                let cand_slice = std::slice::from_ref(&cand);
                                if groups_violate(&ring_a, cand_slice, Vec2::ZERO, prep, safe_gap) {
                                    continue;
                                }
                                if !accepted.is_empty()
                                    && groups_violate(&accepted, cand_slice, Vec2::ZERO, prep, safe_gap)
                                {
                                    continue;
                                }
                                let periodic_clash = NEIGHBORS_8.iter().any(|&(ni, nj)| {
                                    let d = cell.u * (ni as f64) + cell.v * (nj as f64);
                                    groups_violate(cand_slice, cand_slice, d, prep, safe_gap)
                                        || (!accepted.is_empty()
                                            && groups_violate(&accepted, cand_slice, d, prep, safe_gap))
                                });
                                if !periodic_clash {
                                    placed_here = Some(cand);
                                    break 'proto_try;
                                }
                            }
                        }
                        if let Some(inst) = placed_here {
                            accepted.push(inst);
                        }
                    }
                    if !accepted.is_empty() {
                        cell.co_guests.push(CoTileSlot {
                            guest_spec: g_idx,
                            guest_protos: accepted,
                        });
                        if cell.co_guests.len() >= 4 {
                            break;
                        }
                    }
                }
                // W1 Row-Preserving Elastic Co-Tiling:
                // When zero-period co-tiling missed a slender guest only because the inter-row oval was 3..22 mm
                // too tight vertically, absorb unused top margin `W - (comb_h + (rows - 1) * v.y)` into `v.y`
                // without losing a single row in `W` or expanding `u.x`!
                if ext
                    && cell.co_guests.is_empty()
                    && cell.u.y.abs() <= 1e-9
                    && cell.bulk_density < 0.85
                    && Instant::now() < deadline
                {
                    let sheet_w = prep.problem.width;
                    let w_avail = sheet_w - 2e-4;
                    if cell.comb_h <= w_avail && cell.v.y > 1.0 {
                        let rows = (((w_avail - cell.comb_h) / cell.v.y).floor() as usize) + 1;
                        if rows >= 2 {
                            let top_slack =
                                w_avail - (cell.comb_h + ((rows - 1) as f64) * cell.v.y);
                            let dv_max = ((top_slack - 1.2) / ((rows - 1) as f64)).min(24.0);
                            if dv_max >= 3.5 {
                                let new_v = Vec2::new(cell.v.x, cell.v.y + dv_max * 0.88);
                                let mut ring_el = Vec::with_capacity(cell.members.len() * 9);
                                for j in -1..=1isize {
                                    for i in -1..=1isize {
                                        let d = cell.u * (i as f64) + new_v * (j as f64);
                                        for m in &cell.members {
                                            ring_el.push(translate_instance(m, 0, d));
                                        }
                                    }
                                }
                                let mid_pt = Vec2::new(
                                    0.5 * cell.comb_w + 0.5 * new_v.x,
                                    0.5 * (cell.comb_h + new_v.y),
                                );
                                let h_qty = prep.problem.pieces[h_idx].quantity.max(1);
                                'el_guest: for &g_idx in &guest_specs {
                                    let g_qty = prep.problem.pieces[g_idx].quantity;
                                    if g_idx == h_idx
                                        || g_qty == 0
                                        || prep.pieces[g_idx].area > void_budget * 0.92
                                        || g_qty * cell.members.len() < h_qty
                                    {
                                        continue;
                                    }
                                    for (proto, _) in &guest_protos[g_idx] {
                                        for &(ox, oy) in &[
                                            (0.0_f64, 0.0_f64),
                                            (0.0, 0.5 * (new_v.y - cell.comb_h)),
                                            (-16.0, 0.0),
                                            (16.0, 0.0),
                                            (0.0, -10.0),
                                            (0.0, 10.0),
                                        ] {
                                            let cand = translate_instance(
                                                proto,
                                                0,
                                                mid_pt + Vec2::new(ox, oy),
                                            );
                                            let cs = std::slice::from_ref(&cand);
                                            if groups_violate(&ring_el, cs, Vec2::ZERO, prep, safe_gap)
                                            {
                                                continue;
                                            }
                                            let clash = NEIGHBORS_8.iter().any(|&(ni, nj)| {
                                                let d =
                                                    cell.u * (ni as f64) + new_v * (nj as f64);
                                                groups_violate(cs, cs, d, prep, safe_gap)
                                            });
                                            if !clash {
                                                cell.v = new_v;
                                                cell.bulk_density = cluster_area
                                                    / cell.u.cross(new_v).abs().max(1.0);
                                                cell.top_shelf_h = (w_avail
                                                    - (cell.comb_h
                                                        + ((rows - 1) as f64) * new_v.y))
                                                    .max(0.0);
                                                cell.co_guests.push(CoTileSlot {
                                                    guest_spec: g_idx,
                                                    guest_protos: vec![cand],
                                                });
                                                break 'el_guest;
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        });
}

/// First lattice variant index that runs on the V10 `extended` cell set (variants `0..22` are V9 classic).
pub const FIRST_EXT_VARIANT: usize = 22;

/// Two independent lattice cell sets synthesized from ONE shared candidate pool per spec:
/// - `classic`: V9 (`64be715`) selection (k = 8) + V9 zero-period co-guests. Never mutated by V10 features.
/// - `extended`: V10 selection (k = 10) + V10 co-guests incl. row-preserving elastic co-tiling (on its own copies).
///
/// `Deref` yields `classic`, so every helper that only needs "the" cells keeps V9 behaviour.
#[derive(Clone, Debug, Default)]
pub struct LatticeCellSets {
    pub classic: Vec<Vec<LatticeCell>>,
    pub extended: Vec<Vec<LatticeCell>>,
}

impl std::ops::Deref for LatticeCellSets {
    type Target = [Vec<LatticeCell>];
    fn deref(&self) -> &Self::Target {
        &self.classic
    }
}

impl LatticeCellSets {
    /// Cells a given lattice variant must run on.
    pub fn for_variant(&self, variant: usize) -> &[Vec<LatticeCell>] {
        if variant % NUM_LATTICE_VARIANTS >= FIRST_EXT_VARIANT && self.has_extended() {
            &self.extended
        } else {
            &self.classic
        }
    }

    /// Cells for non-lattice consumers (Stage 1D/1E skyline & jostle, excavation seeds): V10 cells on small
    /// instances (`total_pieces <= 450`, where V10 beat v7v9 by `+20` sets), V9 cells on large ones.
    pub fn for_aux(&self, total_pieces: usize) -> &[Vec<LatticeCell>] {
        if total_pieces <= 450 && self.has_extended() {
            &self.extended
        } else {
            &self.classic
        }
    }

    pub fn has_extended(&self) -> bool {
        self.extended.iter().any(|c| !c.is_empty())
    }

    pub fn is_empty(&self) -> bool {
        self.classic.iter().all(|c| c.is_empty()) && !self.has_extended()
    }
}

/// Convenience wrapper: splits `deadline` between classic (V9 budget shape) and extended cell work.
pub fn compute_all_lattice_cells(prep: &PreparedProblem, deadline: Instant) -> LatticeCellSets {
    let now = Instant::now();
    let rem = deadline.saturating_duration_since(now).as_secs_f64();
    let ext_share = Duration::from_secs_f64((rem * 0.10).clamp(0.03, 0.40));
    let classic_dl = deadline.checked_sub(ext_share).unwrap_or(deadline).max(now);
    compute_lattice_cell_sets(prep, classic_dl, deadline, true)
}

/// Synthesizes candidate pools once, then builds the classic set by `classic_deadline` (V9 co-guest reserve
/// `16%` clamped `0.04..0.48 s`) and the extended set by `ext_deadline` (skipped when `want_extended == false`).
pub fn compute_lattice_cell_sets(
    prep: &PreparedProblem,
    classic_deadline: Instant,
    ext_deadline: Instant,
    want_extended: bool,
) -> LatticeCellSets {
    let now = Instant::now();
    let rem = classic_deadline.saturating_duration_since(now).as_secs_f64();
    let co_reserve = Duration::from_secs_f64((rem * 0.16).clamp(0.04, 0.48));
    let synth_dl = classic_deadline
        .checked_sub(co_reserve)
        .unwrap_or(classic_deadline)
        .max(now);
    let sels: Vec<CellSelection> = if want_extended {
        vec![
            CellSelection { k: 8, extended: false },
            CellSelection { k: 10, extended: true },
        ]
    } else {
        vec![CellSelection { k: 8, extended: false }]
    };
    let per_spec: Vec<Vec<Vec<LatticeCell>>> = (0..prep.pieces.len())
        .into_par_iter()
        .map(|spec_idx| best_cells_for_spec_multi(prep, spec_idx, &sels, synth_dl))
        .collect();
    let mut classic: Vec<Vec<LatticeCell>> = Vec::with_capacity(per_spec.len());
    let mut extended: Vec<Vec<LatticeCell>> = Vec::with_capacity(per_spec.len());
    for mut v in per_spec {
        if want_extended {
            extended.push(v.pop().unwrap_or_default());
        }
        classic.push(v.pop().unwrap_or_default());
    }
    attach_zero_period_co_guests(prep, &mut classic, classic_deadline, false);
    if want_extended && Instant::now() < ext_deadline {
        attach_zero_period_co_guests(prep, &mut extended, ext_deadline, true);
    } else {
        extended.clear();
    }
    LatticeCellSets { classic, extended }
}

#[inline]
fn instance_inside_sheet_len(
    inst: &PlacedInstance,
    prep: &PreparedProblem,
    sheet_len: f64,
    margin: f64,
    safe_gap: f64,
) -> bool {
    let w = prep.problem.width;
    let ok_box = match &prep.problem.pieces[inst.spec_idx].shape {
        Shape::Polygon { .. } => {
            inst.aabb.min_x >= margin
                && inst.aabb.min_y >= margin
                && inst.aabb.max_x <= sheet_len - margin
                && inst.aabb.max_y <= w - margin
                && polygon_inside_sheet(&inst.world_poly, sheet_len, w, -margin)
        }
        Shape::Circle { radius } => {
            circle_inside_sheet(inst.world_center, *radius, sheet_len, w, -margin)
        }
    };
    if !ok_box {
        return false;
    }
    for dz in &prep.problem.constraints.defect_zones {
        let d = match &prep.problem.pieces[inst.spec_idx].shape {
            Shape::Polygon { .. } => polygon_polygon_dist(&inst.world_poly, dz),
            Shape::Circle { radius } => {
                crate::geom::distance::polygon_circle_dist(dz, inst.world_center, *radius)
            }
        };
        if d < safe_gap {
            return false;
        }
    }
    true
}

#[inline]
fn clear_against_placed(
    cand: &PlacedInstance,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    prep: &PreparedProblem,
    safe_gap: f64,
) -> bool {
    grid.query(cand.aabb.expanded(safe_gap), usize::MAX, cands);
    for &nid in cands.iter() {
        if instances_violate_gap(cand, &placed[nid], prep, safe_gap) {
            return false;
        }
    }
    true
}

/// Enumerates up to `need` valid sites of `cell` starting from `(ox, oy)` inside `[0, max_sheet_len] x [y_lo, y_hi]`
/// that do not collide with `placed` (earlier bands). Self-clearance within the band is guaranteed by `cell`.
#[allow(clippy::too_many_arguments)]
fn collect_lattice_sites_in_y_window(
    prep: &PreparedProblem,
    cell: &LatticeCell,
    ox: f64,
    oy: f64,
    y_lo: f64,
    y_hi: f64,
    need: usize,
    max_sheet_len: f64,
    margin: f64,
    safe_gap: f64,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    out_sites: &mut Vec<PlacedInstance>,
    deadline: Instant,
) {
    out_sites.clear();
    if y_hi <= y_lo + 1.0 || need == 0 {
        return;
    }
    let placed_empty = placed.is_empty();
    let fast_circle_box_ok = placed_empty
        && prep.problem.constraints.defect_zones.is_empty()
        && matches!(
            prep.problem.pieces[cell.spec_idx].shape,
            Shape::Circle { .. }
        );
    let y_span = y_hi - y_lo;
    if cell.u.y.abs() <= 1e-9 {
        // Horizontal rows: `u = (ux, 0)`, `v = (vx, vy)`
        let j_min = ((y_lo - cell.comb_h - oy) / cell.v.y).floor() as isize - 1;
        let j_max = ((y_hi - oy) / cell.v.y).ceil() as isize + 1;
        let n_rows = (j_max - j_min + 1).max(1) as usize;
        let stop_cap = need + n_rows * cell.members.len() * 2 + 4;

        let max_steps = ((max_sheet_len + cell.comb_w * 2.0) / cell.u.x).ceil() as isize + 4;
        for step in 0..max_steps {
            if (step & 7) == 0 && Instant::now() >= deadline {
                break;
            }
            let mut any_in_range = false;
            for j in j_min..=j_max {
                let dy = oy + (j as f64) * cell.v.y;
                if dy + cell.comb_h < y_lo || dy > y_hi {
                    continue;
                }
                let i0 = ((-cell.comb_w - ox - (j as f64) * cell.v.x) / cell.u.x).floor() as isize;
                let i = i0 + step;
                let dx = ox + (i as f64) * cell.u.x + (j as f64) * cell.v.x;
                if dx <= max_sheet_len {
                    any_in_range = true;
                }
                if dx + cell.comb_w < margin || dx > max_sheet_len - margin {
                    continue;
                }
                let delta = Vec2::new(dx, dy);
                for m in &cell.members {
                    let bx0 = m.aabb.min_x + dx;
                    let bx1 = m.aabb.max_x + dx;
                    let by0 = m.aabb.min_y + dy;
                    let by1 = m.aabb.max_y + dy;
                    if bx0 < margin
                        || by0 < y_lo
                        || bx1 > max_sheet_len - margin
                        || by1 > y_hi
                    {
                        continue;
                    }
                    let cand = translate_instance(m, 0, delta);
                    if fast_circle_box_ok
                        || (instance_inside_sheet_len(&cand, prep, max_sheet_len, margin, safe_gap)
                            && (placed_empty
                                || clear_against_placed(&cand, placed, grid, cands, prep, safe_gap)))
                    {
                        out_sites.push(cand);
                    }
                }
            }
            if !any_in_range || out_sites.len() >= stop_cap {
                break;
            }
        }
    } else {
        // Vertical columns: `v = (0, vy)`, `u = (ux, uy)`
        let i_min = ((-cell.comb_w - ox) / cell.u.x).floor() as isize - 1;
        let i_max = ((max_sheet_len - ox) / cell.u.x).ceil() as isize + 1;
        let rows_est = ((y_span / cell.v.y).ceil() as usize).max(1);
        let stop_cap = need + rows_est * cell.members.len() * 2 + 4;

        for (step, i) in (i_min..=i_max).enumerate() {
            if (step & 7) == 0 && Instant::now() >= deadline {
                break;
            }
            let dx = ox + (i as f64) * cell.u.x;
            if dx + cell.comb_w < margin {
                continue;
            }
            if dx > max_sheet_len - margin {
                break;
            }
            let base_y = oy + (i as f64) * cell.u.y;
            let j_min = ((y_lo - cell.comb_h - base_y) / cell.v.y).floor() as isize - 1;
            let j_max = ((y_hi - base_y) / cell.v.y).ceil() as isize + 1;
            for j in j_min..=j_max {
                let dy = base_y + (j as f64) * cell.v.y;
                if dy + cell.comb_h < y_lo || dy > y_hi {
                    continue;
                }
                let delta = Vec2::new(dx, dy);
                for m in &cell.members {
                    if m.aabb.min_x + dx < margin
                        || m.aabb.min_y + dy < y_lo
                        || m.aabb.max_x + dx > max_sheet_len - margin
                        || m.aabb.max_y + dy > y_hi
                    {
                        continue;
                    }
                    let cand = translate_instance(m, 0, delta);
                    if fast_circle_box_ok
                        || (instance_inside_sheet_len(&cand, prep, max_sheet_len, margin, safe_gap)
                            && (placed_empty
                                || clear_against_placed(&cand, placed, grid, cands, prep, safe_gap)))
                    {
                        out_sites.push(cand);
                    }
                }
            }
            if out_sites.len() >= stop_cap {
                break;
            }
        }
    }

    out_sites.sort_by(|a, b| {
        crate::geom::cmp_f64_asc(a.aabb.max_x, b.aabb.max_x)
            .then_with(|| crate::geom::cmp_f64_asc(a.aabb.min_y, b.aabb.min_y))
    });
    if out_sites.len() > need {
        out_sites.truncate(need);
    }
}

/// Slides a newly poured band rigidly along `-x` until exact `safe_gap` contact with `placed`
/// (and any `extra_obs`, e.g. the unslid sibling body part) or `x = margin`.
#[allow(clippy::too_many_arguments)]
fn slide_band_left(
    prep: &PreparedProblem,
    band: &mut [PlacedInstance],
    placed: &[PlacedInstance],
    extra_obs: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    max_slide: f64,
    margin: f64,
    safe_gap: f64,
    deadline: Instant,
) {
    if band.is_empty() || Instant::now() >= deadline {
        return;
    }
    let min_bx = band
        .iter()
        .map(|b| b.aabb.min_x)
        .fold(f64::INFINITY, f64::min);
    let hi_lim = (min_bx - margin - 1e-6).max(0.0).min(max_slide);
    if hi_lim <= 0.05 {
        return;
    }
    if placed.is_empty()
        && extra_obs.is_empty()
        && prep.problem.constraints.defect_zones.is_empty()
    {
        let shift = Vec2::new(-hi_lim, 0.0);
        for b in band.iter_mut() {
            *b = translate_instance(b, b.set_id, shift);
        }
        return;
    }

    let can_shift = |s: f64, grid: &mut SpatialIndex, cands: &mut Vec<usize>| -> bool {
        let delta = Vec2::new(-s, 0.0);
        for b in band.iter() {
            let moved = translate_instance(b, b.set_id, delta);
            if moved.aabb.min_x < margin
                || !instance_inside_sheet_len(&moved, prep, f64::INFINITY, margin, safe_gap)
                || !clear_against_placed(&moved, placed, grid, cands, prep, safe_gap)
            {
                return false;
            }
            if !extra_obs.is_empty() {
                let exp = moved.aabb.expanded(safe_gap);
                for ob in extra_obs {
                    if exp.intersects(ob.aabb) && instances_violate_gap(&moved, ob, prep, safe_gap)
                    {
                        return false;
                    }
                }
            }
        }
        true
    };

    const STEPS: usize = 10;
    let mut best_s = 0.0_f64;
    let mut bad_s = None;
    for k in 1..=STEPS {
        if Instant::now() >= deadline {
            break;
        }
        let s = hi_lim * (k as f64 / STEPS as f64);
        if can_shift(s, grid, cands) {
            best_s = s;
        } else {
            bad_s = Some(s);
            break;
        }
    }
    if let Some(mut hi) = bad_s {
        let mut lo = best_s;
        for _ in 0..8 {
            if Instant::now() >= deadline {
                break;
            }
            let mid = 0.5 * (lo + hi);
            if can_shift(mid, grid, cands) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        best_s = lo;
    }
    if best_s > 1e-3 {
        let delta = Vec2::new(-best_s, 0.0);
        for b in band.iter_mut() {
            *b = translate_instance(b, b.set_id, delta);
        }
    }
}

/// Slides each horizontal row cluster of `band` independently in `-x` into staircase cavities
/// of `placed` while preserving `safe_gap` against sibling rows of `band`.
#[allow(clippy::too_many_arguments)]
fn slide_rows_into_seam(
    prep: &PreparedProblem,
    band: &mut [PlacedInstance],
    placed: &[PlacedInstance],
    row_pitch_y: f64,
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    max_slide: f64,
    margin: f64,
    safe_gap: f64,
    deadline: Instant,
) {
    if band.len() <= 1 || placed.is_empty() || max_slide <= 1.0 || Instant::now() >= deadline {
        return;
    }
    let pitch = row_pitch_y.max(25.0);
    let base_y = band
        .iter()
        .map(|b| b.aabb.min_y)
        .fold(f64::INFINITY, f64::min);
    let row_ids: Vec<isize> = band
        .iter()
        .map(|b| (((b.aabb.min_y + b.aabb.max_y) * 0.5 - base_y) / pitch).round() as isize)
        .collect();
    let mut unique_rows = row_ids.clone();
    unique_rows.sort_unstable();
    unique_rows.dedup();
    if unique_rows.len() <= 1 || unique_rows.len() > 24 {
        return;
    }

    let mut row_idx_buf = Vec::with_capacity(band.len());
    for &rid in &unique_rows {
        if Instant::now() >= deadline {
            break;
        }
        row_idx_buf.clear();
        let mut min_rx = f64::INFINITY;
        for (idx, &r) in row_ids.iter().enumerate() {
            if r == rid {
                row_idx_buf.push(idx);
                min_rx = min_rx.min(band[idx].aabb.min_x);
            }
        }
        let hi_lim = (min_rx - margin - 1e-6).max(0.0).min(max_slide);
        if hi_lim <= 1.0 {
            continue;
        }

        let can_shift_row = |s: f64,
                             band_ref: &[PlacedInstance],
                             grid: &mut SpatialIndex,
                             cands: &mut Vec<usize>|
         -> bool {
            let delta = Vec2::new(-s, 0.0);
            for &idx in &row_idx_buf {
                let moved = translate_instance(&band_ref[idx], band_ref[idx].set_id, delta);
                if moved.aabb.min_x < margin
                    || !instance_inside_sheet_len(&moved, prep, f64::INFINITY, margin, safe_gap)
                    || !clear_against_placed(&moved, placed, grid, cands, prep, safe_gap)
                {
                    return false;
                }
                let exp = moved.aabb.expanded(safe_gap);
                for (oidx, ob) in band_ref.iter().enumerate() {
                    if row_ids[oidx] == rid {
                        continue;
                    }
                    if exp.intersects(ob.aabb) && instances_violate_gap(&moved, ob, prep, safe_gap)
                    {
                        return false;
                    }
                }
            }
            true
        };

        const RSTEPS: usize = 8;
        let mut best_s = 0.0_f64;
        let mut bad_s = None;
        for k in 1..=RSTEPS {
            let s = hi_lim * (k as f64 / RSTEPS as f64);
            if can_shift_row(s, band, grid, cands) {
                best_s = s;
            } else {
                bad_s = Some(s);
                break;
            }
        }
        if let Some(mut hi) = bad_s {
            let mut lo = best_s;
            for _ in 0..6 {
                let mid = 0.5 * (lo + hi);
                if can_shift_row(mid, band, grid, cands) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            best_s = lo;
        }
        if best_s > 0.5 {
            let delta = Vec2::new(-best_s, 0.0);
            for &idx in &row_idx_buf {
                band[idx] = translate_instance(&band[idx], band[idx].set_id, delta);
            }
        }
    }
}

fn build_tuck_protos_for_spec(
    prep: &PreparedProblem,
    spec_idx: usize,
    max_sheet_len: f64,
) -> Vec<PlacedInstance> {
    let pp = &prep.pieces[spec_idx];
    let w = prep.problem.width;
    let pad = 1e-4 + 5e-4;
    let is_small = pp.area < 7500.0;
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);
    let max_ang = if matches!(prep.problem.pieces[spec_idx].shape, Shape::Circle { .. }) {
        1usize
    } else if is_small {
        8usize
    } else {
        14usize
    };

    let mut angles: Vec<f64> = Vec::with_capacity(max_ang);
    let push_ang = |list: &mut Vec<f64>, raw: f64, cap: usize| {
        if list.len() >= cap {
            return;
        }
        let a = raw.rem_euclid(TAU);
        if angle_allowed(prep, a)
            && !list.iter().any(|&b| {
                let d = (a - b).abs().rem_euclid(TAU);
                d < 0.015 || (TAU - d) < 0.015
            })
        {
            list.push(a);
        }
    };

    if let Some(sp) = &pp.self_pair {
        push_ang(&mut angles, sp.base_theta, max_ang);
        push_ang(&mut angles, sp.partner_theta, max_ang);
        if continuous {
            // Include orthogonal +90 / +270 deg rotations for 90-deg Tail Morphing & top-shelf tucking
            push_ang(&mut angles, sp.base_theta + FRAC_PI_2, max_ang);
            push_ang(&mut angles, sp.base_theta + PI + FRAC_PI_2, max_ang);
        }
    }
    if let Some(&a0) = pp.candidate_angles.first() {
        if continuous {
            push_ang(&mut angles, a0, max_ang);
            push_ang(&mut angles, a0 + FRAC_PI_2, max_ang);
            push_ang(&mut angles, a0 + PI, max_ang);
            push_ang(&mut angles, a0 + PI + FRAC_PI_2, max_ang);
        }
    }
    for &a in &pp.candidate_angles {
        if angles.len() >= max_ang {
            break;
        }
        push_ang(&mut angles, a, max_ang);
    }

    let mut protos = Vec::with_capacity(angles.len());
    for theta in angles {
        let proto = build_instance(
            prep,
            spec_idx,
            0,
            RigidTransform::around_pivot(theta, pp.pivot, Vec2::ZERO),
        );
        if proto.aabb.width() + 2.0 * pad <= max_sheet_len && proto.aabb.height() + 2.0 * pad <= w {
            protos.push(proto);
        }
    }
    protos
}

/// Free-angle leftmost placement across `[start_x0, max_sheet_len] x [0, W]` using prebuilt rotated prototypes.
#[allow(clippy::too_many_arguments)]
fn tuck_piece_leftmost(
    prep: &PreparedProblem,
    protos: &[PlacedInstance],
    set_id: usize,
    start_x0: f64,
    max_sheet_len: f64,
    shelf_ys: &[f64],
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
) -> Option<PlacedInstance> {
    if protos.is_empty() {
        return None;
    }
    let spec_idx = protos[0].spec_idx;
    let is_small = prep.pieces[spec_idx].area < 7500.0;
    let w = prep.problem.width;
    let margin = 1e-4;
    let pad = margin + 5e-4;
    let safe_gap = prep.s1_gap;

    #[allow(clippy::type_complexity)]
    let mut best_cand: Option<(f64, f64, usize, f64, f64, f64, f64, f64)> = None;

    for (p_idx, proto) in protos.iter().enumerate() {
        let pw = proto.aabb.width();
        let ph = proto.aabb.height();
        let off_x = -proto.aabb.min_x + pad;
        let off_y = -proto.aabb.min_y + pad;
        let max_x0 = (max_sheet_len - pw - 2.0 * pad).max(0.0);
        let max_y0 = (w - ph - 2.0 * pad).max(0.0);

        let y_steps = if is_small { 28usize } else { 32usize };
        let flush_tol = ((max_y0 / (y_steps as f64)) * 0.95).max(42.0);
        let mut cand_ys: Vec<f64> = Vec::with_capacity(y_steps + 24);
        let push_y = |list: &mut Vec<f64>, val: f64, tol: f64| {
            if val >= 0.0 && val <= max_y0 && !list.iter().any(|&e| (e - val).abs() <= tol) {
                list.push(val);
            }
        };
        push_y(&mut cand_ys, 0.0, 0.5);
        push_y(&mut cand_ys, max_y0, 0.5);
        for &sy in shelf_ys {
            push_y(&mut cand_ys, sy + safe_gap - margin + 5e-4, 1.8);
        }
        for yi in 1..y_steps {
            let yg = max_y0 * (yi as f64) / (y_steps as f64);
            push_y(&mut cand_ys, yg, 2.5);
        }

        let mut cand_buf = proto.clone();
        for &y0 in &cand_ys {
            let cy = y0 + off_y;
            let mut x0 = start_x0.min(max_x0);
            let mut feasible: Option<(f64, f64)> = None;

            for _ in 0..220 {
                if x0 > max_x0 {
                    break;
                }
                if let Some((best_score, _, _, _, _, _, _, _)) = &best_cand {
                    if x0 + pw >= *best_score + 24.0 {
                        break;
                    }
                }
                crate::solver::translate_instance_into(proto, set_id, Vec2::new(x0 + off_x, cy), &mut cand_buf);
                let cand = &cand_buf;
                if !instance_inside_sheet_len(cand, prep, max_sheet_len, margin, safe_gap) {
                    break;
                }
                grid.query(cand.aabb.expanded(safe_gap), usize::MAX, cands);
                let mut next_jump_x: Option<f64> = None;
                let mut flush_up: Option<f64> = None;
                let mut flush_dn: Option<f64> = None;
                for &nid in cands.iter() {
                    if instances_violate_gap(cand, &placed[nid], prep, safe_gap) {
                        let jump = chunk_pair_clear_dx(cand, &placed[nid], safe_gap) + 0.08;
                        next_jump_x =
                            Some(next_jump_x.map_or(x0 + jump, |cur: f64| cur.max(x0 + jump)));
                        let yu = placed[nid].aabb.max_y + safe_gap - margin + 5e-4;
                        if yu >= 0.0 && yu <= max_y0 && (yu - y0).abs() <= flush_tol {
                            flush_up = Some(yu);
                        }
                        let yd = placed[nid].aabb.min_y - ph - safe_gap - margin - 5e-4;
                        if yd >= 0.0 && yd <= max_y0 && (yd - y0).abs() <= flush_tol {
                            flush_dn = Some(yd);
                        }
                    }
                }
                if let Some(nx) = next_jump_x {
                    for fy in [flush_up, flush_dn].into_iter().flatten() {
                        let fc =
                            translate_instance(proto, set_id, Vec2::new(x0 + off_x, fy + off_y));
                        if instance_inside_sheet_len(&fc, prep, max_sheet_len, margin, safe_gap)
                            && clear_against_placed(&fc, placed, grid, cands, prep, safe_gap)
                        {
                            feasible = Some((x0, fy));
                            break;
                        }
                    }
                    if feasible.is_some() {
                        break;
                    }
                    x0 = nx;
                } else {
                    feasible = Some((x0, y0));
                    break;
                }
            }

            let Some((vx0, vy0)) = feasible else {
                continue;
            };

            // Quick backward -x pocket walk
            let mut hi_x = vx0;
            let mut lo_x = vx0;
            let mut hit = false;
            let mut step = 20.0_f64;
            for _ in 0..4 {
                let tx = (hi_x - step).max(0.0);
                if tx >= hi_x - 1e-4 {
                    break;
                }
                let test = translate_instance(proto, set_id, Vec2::new(tx + off_x, vy0 + off_y));
                if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
                    && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
                {
                    hi_x = tx;
                    step *= 2.2;
                } else {
                    lo_x = tx;
                    hit = true;
                    break;
                }
            }
            if hit {
                for _ in 0..4 {
                    let mid = 0.5 * (lo_x + hi_x);
                    let test =
                        translate_instance(proto, set_id, Vec2::new(mid + off_x, vy0 + off_y));
                    if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
                        && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
                    {
                        hi_x = mid;
                    } else {
                        lo_x = mid;
                    }
                }
            }

            let score_x = hi_x + pw;
            let wall_dist = vy0.min((max_y0 - vy0).max(0.0));
            if best_cand
                .as_ref()
                .is_none_or(|(bs, bw, _, _, _, _, _, _)| (score_x, wall_dist) < (*bs, *bw))
            {
                best_cand = Some((score_x, wall_dist, p_idx, hi_x, vy0, off_x, off_y, max_y0));
            }
        }
    }

    let (_, _, win_p, mut hi_x, mut cur_y, off_x, off_y, max_y0) = best_cand?;
    let proto = &protos[win_p];
    // Fine settle toward nearest Y wall (top ceiling if in upper shelf, bottom floor otherwise), then -x
    let toward_top = cur_y > 0.65 * max_y0;
    let mut bad_y = if toward_top { max_y0 } else { 0.0 };
    let mut hit_y = false;
    let mut y_step = 18.0_f64;
    for _ in 0..6 {
        let ty = if toward_top {
            (cur_y + y_step).min(max_y0)
        } else {
            (cur_y - y_step).max(0.0)
        };
        if (ty - cur_y).abs() <= 1e-5 {
            break;
        }
        let test = translate_instance(proto, set_id, Vec2::new(hi_x + off_x, ty + off_y));
        if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
            && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
        {
            cur_y = ty;
            y_step *= 1.8;
        } else {
            bad_y = ty;
            hit_y = true;
            break;
        }
    }
    if hit_y {
        for _ in 0..5 {
            let mid = 0.5 * (cur_y + bad_y);
            let test = translate_instance(proto, set_id, Vec2::new(hi_x + off_x, mid + off_y));
            if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
                && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
            {
                cur_y = mid;
            } else {
                bad_y = mid;
            }
        }
    }

    let mut lo_x = (hi_x - 24.0).max(0.0);
    for _ in 0..5 {
        let mid = 0.5 * (lo_x + hi_x);
        let test = translate_instance(proto, set_id, Vec2::new(mid + off_x, cur_y + off_y));
        if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
            && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
        {
            hi_x = mid;
        } else {
            lo_x = mid;
        }
    }

    let final_inst = translate_instance(proto, set_id, Vec2::new(hi_x + off_x, cur_y + off_y));
    if instance_inside_sheet_len(&final_inst, prep, max_sheet_len, margin, safe_gap)
        && clear_against_placed(&final_inst, placed, grid, cands, prep, safe_gap)
    {
        Some(final_inst)
    } else {
        None
    }
}

/// Exact 1D-ray + NFP Y-tangency leftmost pocket tucker (`10..25x` faster than stepping `tuck_piece_leftmost`,
/// and penetrates enclosed leftward concave cavities past blocking arms). Used on all extended variants (`>= 22`).
#[allow(clippy::too_many_arguments)]
fn tuck_piece_leftmost_nfp(
    prep: &PreparedProblem,
    protos: &[PlacedInstance],
    set_id: usize,
    start_x0: f64,
    max_sheet_len: f64,
    shelf_ys: &[f64],
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    nfp_intervals: &mut Vec<(f64, f64)>,
) -> Option<PlacedInstance> {
    if protos.is_empty() {
        return None;
    }
    let spec_idx = protos[0].spec_idx;
    let is_small = prep.pieces[spec_idx].area < prep.scale.small_piece_area.max(7500.0);
    let w = prep.problem.width;
    let margin = 1e-4;
    let pad = margin + 5e-4;
    let safe_gap = prep.s1_gap;
    let cur_used_x = layout_used_max_x(placed);

    #[allow(clippy::type_complexity)]
    let mut best_cand: Option<(f64, f64, usize, f64, f64, f64, f64, f64)> = None;
    let mut contact_piv_ys: Vec<f64> = Vec::with_capacity(24);

    for (p_idx, proto) in protos.iter().enumerate() {
        let pw = proto.aabb.width();
        let ph = proto.aabb.height();
        let off_x = -proto.aabb.min_x + pad;
        let off_y = -proto.aabb.min_y + pad;
        let max_x0 = (max_sheet_len - pw - 2.0 * pad).max(0.0);
        let max_y0 = (w - ph - 2.0 * pad).max(0.0);
        let x0_lo = start_x0.min(max_x0);

        let y_steps = if is_small { 30usize } else { 34usize };
        let mut cand_ys: Vec<f64> = Vec::with_capacity(y_steps + 32);
        let push_y = |list: &mut Vec<f64>, val: f64, tol: f64| {
            if val >= 0.0 && val <= max_y0 && !list.iter().any(|&e| (e - val).abs() <= tol) {
                list.push(val);
            }
        };
        push_y(&mut cand_ys, 0.0, 0.4);
        push_y(&mut cand_ys, max_y0, 0.4);
        for &sy in shelf_ys {
            push_y(&mut cand_ys, sy + safe_gap - margin + 5e-4, 1.4);
        }

        // Inject exact NFP vertical contact lines (including inner concave part ledges!) near the active frontier
        contact_piv_ys.clear();
        let scan_x_hi = best_cand
            .as_ref()
            .map_or(cur_used_x.max(pw * 2.0).min(max_x0), |b| (b.0 - pw + 24.0).clamp(x0_lo, max_x0));
        crate::geom::nfp::collect_nfp_contact_ys(
            prep,
            &prep.nfp_cache,
            placed,
            grid,
            spec_idx,
            proto.tf.theta,
            proto.aabb,
            x0_lo,
            scan_x_hi,
            off_y,
            max_y0 + off_y,
            safe_gap,
            20,
            cands,
            &mut contact_piv_ys,
        );
        for &py in &contact_piv_ys {
            push_y(&mut cand_ys, (py - off_y).clamp(0.0, max_y0), 0.75);
        }
        for yi in 1..y_steps {
            let yg = max_y0 * (yi as f64) / (y_steps as f64);
            push_y(&mut cand_ys, yg, 2.2);
        }

        for &y0 in &cand_ys {
            let x_cap_x0 = if let Some((best_score, _, _, _, _, _, _, _)) = &best_cand {
                (*best_score - pw + 18.0).min(max_x0)
            } else {
                max_x0
            };
            if x0_lo > x_cap_x0 {
                break;
            }
            let piv_y = y0 + off_y;
            let Some(piv_x) = crate::geom::nfp::leftmost_feasible_x_nfp(
                prep,
                &prep.nfp_cache,
                placed,
                grid,
                spec_idx,
                proto.tf.theta,
                proto.aabb,
                piv_y,
                x0_lo + off_x,
                x_cap_x0 + off_x,
                safe_gap,
                cands,
                nfp_intervals,
            ) else {
                continue;
            };
            let vx0 = (piv_x - off_x).max(x0_lo);
            let score_x = vx0 + pw;
            let wall_dist = y0.min((max_y0 - y0).max(0.0));
            if best_cand
                .as_ref()
                .is_none_or(|(bs, bw, _, _, _, _, _, _)| (score_x, wall_dist) < (*bs, *bw))
            {
                best_cand = Some((score_x, wall_dist, p_idx, vx0, y0, off_x, off_y, max_y0));
            }
        }
    }

    let (_, _, win_p, mut hi_x, mut cur_y, off_x, off_y, max_y0) = best_cand?;
    let proto = &protos[win_p];

    // Fine settle toward nearest Y wall, then exact 1D NFP re-snap at settled `cur_y`
    let toward_top = cur_y > 0.65 * max_y0;
    let mut bad_y = if toward_top { max_y0 } else { 0.0 };
    let mut hit_y = false;
    let mut y_step = 18.0_f64;
    for _ in 0..6 {
        let ty = if toward_top {
            (cur_y + y_step).min(max_y0)
        } else {
            (cur_y - y_step).max(0.0)
        };
        if (ty - cur_y).abs() <= 1e-5 {
            break;
        }
        let test = translate_instance(proto, set_id, Vec2::new(hi_x + off_x, ty + off_y));
        if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
            && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
        {
            cur_y = ty;
            y_step *= 1.8;
        } else {
            bad_y = ty;
            hit_y = true;
            break;
        }
    }
    if hit_y {
        for _ in 0..5 {
            let mid = 0.5 * (cur_y + bad_y);
            let test = translate_instance(proto, set_id, Vec2::new(hi_x + off_x, mid + off_y));
            if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
                && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
            {
                cur_y = mid;
            } else {
                bad_y = mid;
            }
        }
    }

    if let Some(piv_x) = crate::geom::nfp::leftmost_feasible_x_nfp(
        prep,
        &prep.nfp_cache,
        placed,
        grid,
        spec_idx,
        proto.tf.theta,
        proto.aabb,
        cur_y + off_y,
        start_x0 + off_x,
        hi_x + off_x,
        safe_gap,
        cands,
        nfp_intervals,
    ) {
        let cand_x = (piv_x - off_x).max(start_x0);
        if cand_x < hi_x {
            let test = translate_instance(proto, set_id, Vec2::new(cand_x + off_x, cur_y + off_y));
            if instance_inside_sheet_len(&test, prep, max_sheet_len, margin, safe_gap)
                && clear_against_placed(&test, placed, grid, cands, prep, safe_gap)
            {
                hi_x = cand_x;
            }
        }
    }

    let final_inst = translate_instance(proto, set_id, Vec2::new(hi_x + off_x, cur_y + off_y));
    if instance_inside_sheet_len(&final_inst, prep, max_sheet_len, margin, safe_gap)
        && clear_against_placed(&final_inst, placed, grid, cands, prep, safe_gap)
    {
        Some(final_inst)
    } else {
        // Fallback to classic tucker on the ultra-rare chance an outer-bevel corner skipped a sub-0.035 mm squeeze
        tuck_piece_leftmost(
            prep,
            protos,
            set_id,
            start_x0,
            max_sheet_len,
            shelf_ys,
            placed,
            grid,
            cands,
        )
    }
}

/// Builds a verified multi-member composite lattice cell from `h_idx` and all recursively
/// pocket-nested guests (`C_OUTER -> C_MID -> CORE`, `U_BIG + C_IN`, `STAR8 + 2*C_FILL`, or L/R pairs)
/// whose quantities are exact integer multiples (`1..=pocket_slots.len()`) of `h_idx`'s quantity.
/// Returns `(best_cell, included_specs)` where each entry in `included_specs` is `(spec_idx, count_per_host)`.
fn build_composite_pocket_lattice_cell(
    prep: &PreparedProblem,
    h_idx: usize,
    consumed: &[bool],
    is_arc_spec: &[bool],
    safe_gap: f64,
) -> Option<(LatticeCell, Vec<(usize, usize)>)> {
    let q_h = prep.problem.pieces[h_idx].quantity.max(1);
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);

    // Find first direct guest to anchor `host_theta`
    let first_pm = (0..prep.pieces.len()).find_map(|g| {
        if consumed[g] || is_arc_spec[g] {
            return None;
        }
        let pm = prep.pieces[g].pocket_mate.as_ref()?;
        if pm.host_spec != h_idx {
            return None;
        }
        let q_g = prep.problem.pieces[g].quantity;
        if q_g == 0 || !q_g.is_multiple_of(q_h) {
            return None;
        }
        let mult = q_g / q_h;
        let max_s = prep.pieces[g].pocket_slots.len().max(1);
        if mult >= 1 && mult <= max_s {
            Some(pm.clone())
        } else {
            None
        }
    })?;

    let hp = &prep.pieces[h_idx];
    let host_inst = build_instance(
        prep,
        h_idx,
        0,
        RigidTransform::around_pivot(first_pm.host_theta, hp.pivot, Vec2::ZERO),
    );

    let mut members: Vec<PlacedInstance> = vec![host_inst];
    let mut included_specs: Vec<(usize, usize)> = vec![(h_idx, 1)];
    let mut in_cluster = vec![false; prep.pieces.len()];
    in_cluster[h_idx] = true;

    // BFS over cluster members so multi-level Russian-doll chains (`C_OUTER -> C_MID -> CORE`)
    // and multi-cavity guests (`STAR8 -> 2 * C_FILL`) are assembled into one rigid composite cell.
    let mut cursor = 0usize;
    while cursor < members.len() && members.len() < 12 {
        let parent_spec = members[cursor].spec_idx;
        let parent_center = members[cursor].world_center;
        let parent_theta = members[cursor].tf.theta;
        cursor += 1;

        for g in 0..prep.pieces.len() {
            if consumed[g] || in_cluster[g] || is_arc_spec[g] {
                continue;
            }
            let Some(pm0) = &prep.pieces[g].pocket_mate else {
                continue;
            };
            if pm0.host_spec != parent_spec {
                continue;
            }
            let q_g = prep.problem.pieces[g].quantity;
            if q_g == 0 || !q_g.is_multiple_of(q_h) {
                continue;
            }
            let mult = q_g / q_h;
            let slots = if !prep.pieces[g].pocket_slots.is_empty() {
                &prep.pieces[g].pocket_slots[..]
            } else {
                std::slice::from_ref(pm0)
            };
            if mult == 0 || mult > slots.len() {
                continue;
            }

            let gp = &prep.pieces[g];
            let mut staged: Vec<PlacedInstance> = Vec::with_capacity(mult);
            let mut all_ok = true;
            for pm in slots.iter().take(mult) {
                let d_theta = (parent_theta - pm.host_theta).rem_euclid(TAU);
                if !continuous && d_theta > 0.02 && (TAU - d_theta) > 0.02 {
                    all_ok = false;
                    break;
                }
                let (s, c) = d_theta.sin_cos();
                let rot_off = Vec2::new(
                    c * pm.rel_offset.x - s * pm.rel_offset.y,
                    s * pm.rel_offset.x + c * pm.rel_offset.y,
                );
                let g_theta = (pm.guest_theta + d_theta).rem_euclid(TAU);
                if !angle_allowed(prep, g_theta) {
                    all_ok = false;
                    break;
                }
                let g_inst = build_instance(
                    prep,
                    g,
                    0,
                    RigidTransform::around_pivot(g_theta, gp.pivot, parent_center + rot_off),
                );
                let clashes = members
                    .iter()
                    .chain(staged.iter())
                    .any(|m| instances_violate_gap(m, &g_inst, prep, safe_gap));
                if clashes {
                    all_ok = false;
                    break;
                }
                staged.push(g_inst);
            }
            if all_ok && staged.len() == mult {
                in_cluster[g] = true;
                included_specs.push((g, mult));
                members.extend(staged);
            }
        }
    }

    if included_specs.len() < 2 {
        return None;
    }

    let (norm_members, cw, ch) = normalize_cluster(members);
    if ch > prep.problem.width - 2e-4 {
        return None;
    }
    let c_h = fit_lattice_cell(h_idx, norm_members.clone(), cw, ch, true, prep, safe_gap);
    let c_v = if ch <= prep.problem.width * 0.65 {
        fit_lattice_cell(h_idx, norm_members, cw, ch, false, prep, safe_gap)
    } else {
        None
    };
    let best = match (c_h, c_v) {
        (Some(a), Some(b)) => {
            if a.strip_density >= b.strip_density {
                Some(a)
            } else {
                Some(b)
            }
        }
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }?;
    Some((best, included_specs))
}

/// Finds a complementary horizontal lane split `[margin, split_y]` + `[split_y + safe_gap, W - margin]`
/// pairing `spec_a` (bottom lane) with `spec_b` (top lane) to eliminate 150-250 mm lateral waste strips.
/// Returns `Some((cell_a_idx, cell_b_idx, split_y, combined_fill))` if it beats solo fill by >= 4%.
fn find_best_horizontal_lane_split(
    cells_a: &[LatticeCell],
    cells_b: &[LatticeCell],
    w: f64,
    margin: f64,
    safe_gap: f64,
    prefer_alt: usize,
) -> Option<(usize, usize, f64, f64)> {
    let w_avail = w - 2.0 * margin;
    if w_avail <= 10.0 || cells_a.is_empty() || cells_b.is_empty() {
        return None;
    }
    let ref_a = cells_a.iter().find(|c| c.u.y.abs() <= 1e-9).unwrap_or(&cells_a[0]);
    let ref_b = cells_b.iter().find(|c| c.u.y.abs() <= 1e-9).unwrap_or(&cells_b[0]);
    let baseline_dens = 0.5 * (ref_a.strip_density + ref_b.strip_density);

    let mut cands: Vec<(f64, usize, usize, f64)> = Vec::new();
    for (ia, ca) in cells_a.iter().take(8).enumerate() {
        if ca.u.y.abs() > 1e-9 || ca.v.y <= 1.0 || ca.comb_h >= w_avail - safe_gap - 30.0 {
            continue;
        }
        // Solid area per unit X of 1 row of `ca` (`det = u.x * v.y` since `u.y == 0`)
        let row_solid_h_a = ca.bulk_density * ca.v.y;
        let max_ra = (((w_avail - ca.comb_h) / ca.v.y).floor() as usize + 1).clamp(1, 14);
        for (ib, cb) in cells_b.iter().take(8).enumerate() {
            if cb.u.y.abs() > 1e-9 || cb.v.y <= 1.0 || cb.comb_h >= w_avail - safe_gap - 30.0 {
                continue;
            }
            let row_solid_h_b = cb.bulk_density * cb.v.y;
            for ra in 1..=max_ra {
                let ha = ((ra - 1) as f64) * ca.v.y + ca.comb_h;
                let rem_w = w_avail - ha - safe_gap - 0.5;
                if rem_w < cb.comb_h {
                    break;
                }
                let rb = (((rem_w - cb.comb_h) / cb.v.y).floor() as usize) + 1;
                let hb = ((rb - 1) as f64) * cb.v.y + cb.comb_h;
                let span_fill = (ha + hb) / w_avail;
                let true_dens =
                    ((ra as f64) * row_solid_h_a + (rb as f64) * row_solid_h_b) / w_avail;
                if span_fill >= 0.89 && true_dens > baseline_dens + 0.028 {
                    let split_y = margin + ha + 0.25;
                    cands.push((true_dens, ia, ib, split_y));
                }
            }
        }
    }
    if cands.is_empty() {
        return None;
    }
    cands.sort_by(|a, b| crate::geom::cmp_f64_desc(a.0, b.0));
    let pick = prefer_alt % cands.len().min(3);
    let (fill, ia, ib, split_y) = cands[pick];
    Some((ia, ib, split_y, fill))
}

pub const NUM_LATTICE_VARIANTS: usize = 32;

#[inline]
fn est_lane_band_x(cell: &LatticeCell, need: usize, lane_h: f64) -> f64 {
    simulate_exact_finite_band(cell, need, 0.0, lane_h.max(1.0)).0
}

/// Builds a verified 2-panel `LatticeCell` from a chiral/complementary `PeerPairTemplate (spec_a, spec_b)`
/// across horizontal and upright (`+90 deg`) rigid rotations.
fn build_peer_pair_lattice_cell(
    prep: &PreparedProblem,
    pp: &crate::solver::pair::PeerPairTemplate,
    pair_need: usize,
    y_hi: f64,
    margin: f64,
    safe_gap: f64,
) -> Option<LatticeCell> {
    let pa = &prep.pieces[pp.spec_a];
    let pb = &prep.pieces[pp.spec_b];
    let ia0 = build_instance(
        prep,
        pp.spec_a,
        0,
        RigidTransform::around_pivot(pp.theta_a, pa.pivot, Vec2::ZERO),
    );
    let ib0 = build_instance(
        prep,
        pp.spec_b,
        0,
        RigidTransform::around_pivot(pp.theta_b, pb.pivot, pp.offset_b),
    );
    if instances_violate_gap(&ia0, &ib0, prep, safe_gap) {
        return None;
    }

    let mut best: Option<(f64, LatticeCell)> = None;
    for rot in [0.0_f64, FRAC_PI_2] {
        let th_a = (pp.theta_a + rot).rem_euclid(TAU);
        let th_b = (pp.theta_b + rot).rem_euclid(TAU);
        if !angle_allowed(prep, th_a) || !angle_allowed(prep, th_b) {
            continue;
        }
        let (s, c) = rot.sin_cos();
        let wa = ia0.tf.apply(pa.pivot);
        let wb = ib0.tf.apply(pb.pivot);
        let ra = Vec2::new(c * wa.x - s * wa.y, s * wa.x + c * wa.y);
        let rb = Vec2::new(c * wb.x - s * wb.y, s * wb.x + c * wb.y);
        let ia = build_instance(prep, pp.spec_a, 0, RigidTransform::around_pivot(th_a, pa.pivot, ra));
        let ib = build_instance(prep, pp.spec_b, 0, RigidTransform::around_pivot(th_b, pb.pivot, rb));
        let (cm, cw, ch) = normalize_cluster(vec![ia, ib]);
        if ch > y_hi - margin {
            continue;
        }
        for cand_opt in [
            fit_flat_zero_shear_cell(pp.spec_a, cm.clone(), cw, ch, prep, safe_gap),
            fit_lattice_cell(pp.spec_a, cm, cw, ch, true, prep, safe_gap),
        ] {
            if let Some(cell) = cand_opt {
                let (_, dens, _) =
                    simulate_exact_finite_band(&cell, (2 * pair_need).max(4), margin, y_hi);
                if dens > 0.0 && best.as_ref().is_none_or(|(bd, _)| dens > *bd) {
                    best = Some((dens, cell));
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

/// Finite-copy 2-or-3-lane horizontal superband planner for `y in [margin, y_hi]`:
/// Eliminates single-column fragmentation on `n <= 10, types >= 10` by comparing actual finite X-span
/// (`max_lane_x + spill_x`) against the sum of solo band X-spans (`solo_x_a + solo_x_b [+ solo_x_c]`).
#[allow(clippy::too_many_arguments)]
fn find_finite_multi_lane_superband(
    cells: &[Vec<LatticeCell>],
    spec_a: usize,
    rem_a: usize,
    candidates: &[usize],
    rem_counts: &[usize],
    y_hi: f64,
    margin: f64,
    safe_gap: f64,
    low_n_mode: bool,
    pure_orth: bool,
    ext: bool,
) -> Option<Vec<(usize, usize, f64, f64)>> {
    let w_avail = y_hi - margin;
    if w_avail <= 120.0 || rem_a == 0 || cells[spec_a].is_empty() {
        return None;
    }
    let solo_x_of = |sp: usize, rem: usize| -> f64 {
        cells[sp]
            .iter()
            .take(4)
            .filter(|c| !pure_orth || c.is_flat_orthogonal())
            .map(|c| est_lane_band_x(c, rem, w_avail))
            .fold(f64::INFINITY, f64::min)
    };
    let solo_a = solo_x_of(spec_a, rem_a);
    if !solo_a.is_finite() {
        return None;
    }

    let mut best_plan: Option<(f64, Vec<(usize, usize, f64, f64)>)> = None;

    for (ia, ca) in cells[spec_a].iter().take(if ext { 7 } else { 6 }).enumerate() {
        let uy_pad_a = if ext && low_n_mode && ca.u.y.abs() <= 0.36 * ca.v.y {
            ca.u.y.abs()
        } else if ca.u.y.abs() <= 1e-9 {
            0.0
        } else {
            continue;
        };
        if ca.v.y <= 1.0
            || (pure_orth && !ca.is_flat_orthogonal())
            || ca.comb_h + uy_pad_a >= w_avail - safe_gap - 40.0
        {
            continue;
        }
        let max_ra = (((w_avail - ca.comb_h - uy_pad_a) / ca.v.y).floor() as usize + 1).clamp(1, 12);
        for ra in 1..=max_ra {
            let ha = ((ra - 1) as f64) * ca.v.y + ca.comb_h + uy_pad_a;
            let rem_h1 = w_avail - ha - safe_gap - 0.5;
            if rem_h1 < 45.0 {
                break;
            }
            let xa = est_lane_band_x(ca, rem_a, ha + 0.25);
            let y1 = margin + ha + 0.25;

            for (pos_b, &spec_b) in candidates.iter().enumerate() {
                let rem_b = rem_counts[spec_b];
                if rem_b == 0 || cells[spec_b].is_empty() {
                    continue;
                }
                let solo_b = solo_x_of(spec_b, rem_b);
                if !solo_b.is_finite() {
                    continue;
                }
                for (ib, cb) in cells[spec_b].iter().take(if ext { 7 } else { 6 }).enumerate() {
                    let uy_pad_b = if ext && low_n_mode && cb.u.y.abs() <= 0.36 * cb.v.y {
                        cb.u.y.abs()
                    } else if cb.u.y.abs() <= 1e-9 {
                        0.0
                    } else {
                        continue;
                    };
                    if cb.v.y <= 1.0
                        || (pure_orth && !cb.is_flat_orthogonal())
                        || cb.comb_h + uy_pad_b > rem_h1
                    {
                        continue;
                    }
                    let max_rb = (((rem_h1 - cb.comb_h - uy_pad_b) / cb.v.y).floor() as usize + 1)
                        .clamp(1, 12);

                    // 1) 2-Lane evaluation (maximizing rows of B in `rem_h1`)
                    {
                        let rb = max_rb;
                        let hb = ((rb - 1) as f64) * cb.v.y + cb.comb_h + uy_pad_b;
                        let span_fill = (ha + hb) / w_avail;
                        let xb = est_lane_band_x(cb, rem_b, hb + 0.25);
                        let max_x = xa.max(xb);
                        let min_x = xa.min(xb).max(1.0);
                        let saved_x = (solo_a + solo_b) - (max_x + 0.30 * (max_x - min_x));
                        let min_fill = if low_n_mode { 0.82 } else { 0.89 };
                        if span_fill >= min_fill
                            && max_x <= min_x * (if low_n_mode { 1.75 } else { 1.42 })
                            && saved_x > (solo_a + solo_b) * (if low_n_mode { 0.08 } else { 0.14 })
                        {
                            let score = saved_x + span_fill * 120.0;
                            if best_plan.as_ref().is_none_or(|(bs, _)| score > *bs) {
                                best_plan = Some((
                                    score,
                                    vec![
                                        (spec_a, ia, margin, y1),
                                        (spec_b, ib, y1 + safe_gap, y_hi),
                                    ],
                                ));
                            }
                        }
                    }

                    // 2) 3-Lane Superband evaluation (`low_n_mode` only: stacks 3 specs across `W`)
                    if low_n_mode && candidates.len() >= 2 {
                        for rb in 1..=max_rb.min(4) {
                            let hb = ((rb - 1) as f64) * cb.v.y + cb.comb_h + uy_pad_b;
                            let rem_h2 = rem_h1 - hb - safe_gap - 0.5;
                            if rem_h2 < 55.0 {
                                break;
                            }
                            let xb = est_lane_band_x(cb, rem_b, hb + 0.25);
                            if xa.max(xb) > xa.min(xb).max(1.0) * 1.65 {
                                continue;
                            }
                            let y2 = y1 + safe_gap + hb + 0.25;
                            for &spec_c in candidates.iter().skip(pos_b + 1).take(6) {
                                let rem_c = rem_counts[spec_c];
                                if rem_c == 0 || cells[spec_c].is_empty() {
                                    continue;
                                }
                                let solo_c = solo_x_of(spec_c, rem_c);
                                if !solo_c.is_finite() {
                                    continue;
                                }
                                for (ic, cc) in cells[spec_c].iter().take(if ext { 5 } else { 4 }).enumerate() {
                                    let uy_pad_c = if ext && cc.u.y.abs() <= 0.36 * cc.v.y {
                                        cc.u.y.abs()
                                    } else if cc.u.y.abs() <= 1e-9 {
                                        0.0
                                    } else {
                                        continue;
                                    };
                                    if cc.v.y <= 1.0
                                        || (pure_orth && !cc.is_flat_orthogonal())
                                        || cc.comb_h + uy_pad_c > rem_h2
                                    {
                                        continue;
                                    }
                                    let rc = (((rem_h2 - cc.comb_h - uy_pad_c) / cc.v.y).floor()
                                        as usize)
                                        + 1;
                                    let hc = ((rc - 1) as f64) * cc.v.y + cc.comb_h + uy_pad_c;
                                    let span_fill = (ha + hb + hc) / w_avail;
                                    if span_fill < 0.85 {
                                        continue;
                                    }
                                    let xc = est_lane_band_x(cc, rem_c, hc + 0.25);
                                    let max_x = xa.max(xb).max(xc);
                                    let min_x = xa.min(xb).min(xc).max(1.0);
                                    let solo_sum = solo_a + solo_b + solo_c;
                                    let saved_x = solo_sum - (max_x + 0.35 * (max_x - min_x));
                                    if max_x <= min_x * 1.75 && saved_x > solo_sum * 0.14 {
                                        let score = saved_x + span_fill * 150.0;
                                        if best_plan.as_ref().is_none_or(|(bs, _)| score > *bs) {
                                            best_plan = Some((
                                                score,
                                                vec![
                                                    (spec_a, ia, margin, y1),
                                                    (spec_b, ib, y1 + safe_gap, y2),
                                                    (spec_c, ic, y2 + safe_gap, y_hi),
                                                ],
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    best_plan.map(|(_, lanes)| lanes)
}

const SEAM_BINS: usize = 16;

fn compute_right_frontier_profile(
    placed: &[PlacedInstance],
    y_lo: f64,
    y_hi: f64,
) -> [f64; SEAM_BINS] {
    let mut prof = [0.0_f64; SEAM_BINS];
    let span = (y_hi - y_lo).max(1.0);
    for inst in placed {
        if inst.aabb.max_y <= y_lo || inst.aabb.min_y >= y_hi {
            continue;
        }
        let b0 = (((inst.aabb.min_y - y_lo) / span * (SEAM_BINS as f64)).floor() as isize)
            .clamp(0, SEAM_BINS as isize - 1) as usize;
        let b1 = (((inst.aabb.max_y - y_lo) / span * (SEAM_BINS as f64)).floor() as isize)
            .clamp(0, SEAM_BINS as isize - 1) as usize;
        for slot in &mut prof[b0..=b1] {
            if inst.aabb.max_x > *slot {
                *slot = inst.aabb.max_x;
            }
        }
    }
    prof
}

/// Scores a candidate poured band by projected post-slide right frontier (`0.58 * max_x + 0.42 * mean_x`)
/// plus inter-band seam mismatch penalty against `prev_prof` (penalizing V-shaped opposite-tilt voids!).
fn score_candidate_band_profile(
    sites: &[PlacedInstance],
    prev_prof: &[f64; SEAM_BINS],
    ux: f64,
    y_lo: f64,
    y_hi: f64,
    safe_gap: f64,
    ext: bool,
) -> f64 {
    let mut left_x = [f64::INFINITY; SEAM_BINS];
    let mut right_x = [0.0_f64; SEAM_BINS];
    let mut raw_max_x = 0.0_f64;
    let span = (y_hi - y_lo).max(1.0);
    let prev_max = prev_prof.iter().copied().fold(0.0_f64, f64::max);

    for inst in sites {
        raw_max_x = raw_max_x.max(inst.aabb.max_x);
        let b0 = (((inst.aabb.min_y - y_lo) / span * (SEAM_BINS as f64)).floor() as isize)
            .clamp(0, SEAM_BINS as isize - 1) as usize;
        let b1 = (((inst.aabb.max_y - y_lo) / span * (SEAM_BINS as f64)).floor() as isize)
            .clamp(0, SEAM_BINS as isize - 1) as usize;
        for b in b0..=b1 {
            // Only count main seam body (`max_x > prev_max + 15`) when estimating rigid leftward contact
            if prev_max <= 50.0 || inst.aabb.max_x > prev_max + 15.0 {
                left_x[b] = left_x[b].min(inst.aabb.min_x);
            }
            right_x[b] = right_x[b].max(inst.aabb.max_x);
        }
    }

    let mut est_slide = ux * 1.25;
    let mut active_bins = 0usize;
    for b in 0..SEAM_BINS {
        if left_x[b].is_finite() {
            active_bins += 1;
            let clear = (left_x[b] - prev_prof[b] - safe_gap).max(0.0);
            if clear < est_slide {
                est_slide = clear;
            }
        }
    }
    if active_bins == 0 {
        est_slide = 0.0;
    }

    let proj_max_x = (raw_max_x - est_slide).max(prev_max);
    let mut sum_right = 0.0_f64;
    let mut sum_seam_gap = 0.0_f64;
    let mut max_seam_gap = 0.0_f64;
    for b in 0..SEAM_BINS {
        let rx = if right_x[b] > 0.0 {
            (right_x[b] - est_slide).max(prev_prof[b])
        } else {
            prev_prof[b]
        };
        sum_right += rx;
        if prev_max > 50.0 && left_x[b].is_finite() {
            let g = ((left_x[b] - est_slide) - prev_prof[b] - safe_gap).max(0.0);
            sum_seam_gap += g;
            if g > max_seam_gap {
                max_seam_gap = g;
            }
        }
    }
    let mean_right_x = sum_right / (SEAM_BINS as f64);
    let mean_seam_void = if active_bins > 0 {
        sum_seam_gap / (active_bins as f64)
    } else {
        0.0
    };
    // Penalize both average seam gap and deep opposite-slope V-wedge peak (`max_seam_gap > 140 mm`)
    if !ext {
        // V9 classic band score
        return 0.58 * proj_max_x + 0.42 * mean_right_x + 0.36 * mean_seam_void;
    }
    let wedge_pen = (max_seam_gap - 140.0).max(0.0) * 0.16;
    0.58 * proj_max_x + 0.42 * mean_right_x + 0.42 * mean_seam_void + wedge_pen
}

/// Stamps verified zero-period `CoTileSlot` guests into the exact post-slide cell sites of a committed host band.
#[allow(clippy::too_many_arguments)]
fn pour_band_co_guests(
    prep: &PreparedProblem,
    cell: &LatticeCell,
    band_start_idx: usize,
    band_end_idx: usize,
    n_sets: usize,
    max_sheet_len: f64,
    margin: f64,
    safe_gap: f64,
    consumed: &[bool],
    placed_by_spec: &mut [usize],
    placed: &mut Vec<PlacedInstance>,
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    deadline: Instant,
) {
    if cell.co_guests.is_empty() || band_start_idx >= band_end_idx || Instant::now() >= deadline {
        return;
    }
    let has_demand = cell.co_guests.iter().any(|s| {
        let g = s.guest_spec;
        !consumed[g] && placed_by_spec[g] < n_sets * prep.problem.pieces[g].quantity
    });
    if !has_demand {
        return;
    }
    let m0 = &cell.members[0];
    let proto_theta = m0.tf.theta;
    let proto_min = Vec2::new(m0.aabb.min_x, m0.aabb.min_y);

    let mut site_deltas = Vec::with_capacity(band_end_idx - band_start_idx);
    for inst in &placed[band_start_idx..band_end_idx] {
        if inst.spec_idx != cell.spec_idx {
            continue;
        }
        let dth = inst.tf.theta - proto_theta;
        if dth.cos() > 0.9994 && dth.sin().abs() < 0.035 {
            site_deltas.push(Vec2::new(
                inst.aabb.min_x - proto_min.x,
                inst.aabb.min_y - proto_min.y,
            ));
        }
    }

    const NUDGES: [(f64, f64); 5] = [(0.0, 0.0), (0.0, -3.5), (0.0, 3.5), (-4.5, 0.0), (4.5, 0.0)];
    for delta in site_deltas {
        if Instant::now() >= deadline {
            break;
        }
        for slot in &cell.co_guests {
            let g_sp = slot.guest_spec;
            let q_g = prep.problem.pieces[g_sp].quantity;
            let g_need = n_sets * q_g;
            if consumed[g_sp] || placed_by_spec[g_sp] >= g_need {
                continue;
            }
            for gp in &slot.guest_protos {
                if placed_by_spec[g_sp] >= g_need {
                    break;
                }
                for &(nx, ny) in &NUDGES {
                    let mut g_cand = translate_instance(gp, 0, delta + Vec2::new(nx, ny));
                    if instance_inside_sheet_len(&g_cand, prep, max_sheet_len, margin, safe_gap)
                        && clear_against_placed(&g_cand, placed, grid, cands, prep, safe_gap)
                    {
                        g_cand.set_id = (placed_by_spec[g_sp] / q_g.max(1)) + 1;
                        placed_by_spec[g_sp] += 1;
                        let id = placed.len();
                        grid.upsert(id, g_cand.aabb);
                        placed.push(g_cand);
                        break;
                    }
                }
            }
        }
    }
}

/// Discovers a 2-tier Self-Orthogonal Horizontal Split for a single `spec_idx` (`need` copies):
/// Pours `quota_lo` copies using `spec_cells[ia]` in `[y_lo, split_y]` and `need - quota_lo` copies
/// using `spec_cells[ib]` directly on top in `[split_y + safe_gap, y_hi]` across the same X-span,
/// sealing the `180..490 mm` dead roof corridor above upright garment bands when it saves `> 32 mm` of X.
fn find_self_orthogonal_lane_split(
    spec_cells: &[LatticeCell],
    need: usize,
    y_lo: f64,
    y_hi: f64,
    safe_gap: f64,
    pure_orthogonal_only: bool,
    mix_margin: f64,
) -> Option<(usize, usize, f64, usize)> {
    if need < 6 || spec_cells.len() < 2 || y_hi - y_lo < 400.0 {
        return None;
    }
    let mut best_solo_x = f64::INFINITY;
    for c in spec_cells {
        if pure_orthogonal_only && !c.is_flat_orthogonal() {
            continue;
        }
        let (sx, _, _) = simulate_exact_finite_band(c, need, y_lo, y_hi);
        if sx < best_solo_x {
            best_solo_x = sx;
        }
    }
    if !best_solo_x.is_finite() {
        return None;
    }

    let mut best_mix: Option<(f64, usize, usize, f64, usize)> = None;
    let n_c = spec_cells.len().min(7);
    for ia in 0..n_c {
        let ca = &spec_cells[ia];
        if (pure_orthogonal_only && !ca.is_flat_orthogonal())
            || ca.v.y <= 1e-3
            || ca.u.x <= 1e-3
            || ca.comb_h > y_hi - y_lo - 80.0
        {
            continue;
        }
        let max_ra = (((y_hi - y_lo - ca.comb_h) / ca.v.y).floor() as usize) + 1;
        for ra in 1..=max_ra.min(6) {
            let h_a = ca.comb_h + ((ra - 1) as f64) * ca.v.y + 0.5;
            let split_y = y_lo + h_a;
            let rem_h = y_hi - (split_y + safe_gap);
            if rem_h < 75.0 {
                break;
            }
            let (_, _, per_col_a_f) = simulate_exact_finite_band(ca, need, y_lo, split_y);
            let per_col_a = (per_col_a_f.round() as usize).max(1);
            let max_cols_a = need.div_ceil(per_col_a).max(1);
            if max_cols_a > 42 {
                continue;
            }

            for ib in 0..n_c {
                if ib == ia {
                    continue;
                }
                let cb = &spec_cells[ib];
                if (pure_orthogonal_only && !cb.is_flat_orthogonal())
                    || cb.comb_h > rem_h
                    || cb.u.x <= 1e-3
                {
                    continue;
                }
                let (_, _, per_col_b_f) =
                    simulate_exact_finite_band(cb, need, split_y + safe_gap, y_hi);
                if per_col_b_f < 0.95 {
                    continue;
                }

                for cols_a in 1..max_cols_a {
                    let quota_a = (cols_a * per_col_a).min(need - 1);
                    let quota_b = need - quota_a;
                    let (xa, _, _) = simulate_exact_finite_band(ca, quota_a, y_lo, split_y);
                    let (xb, _, _) =
                        simulate_exact_finite_band(cb, quota_b, split_y + safe_gap, y_hi);
                    let mix_x = xa.max(xb);
                    if mix_x + mix_margin < best_solo_x
                        && best_mix.as_ref().is_none_or(|(bx, _, _, _, _)| mix_x + 0.5 < *bx)
                    {
                        best_mix = Some((mix_x, ia, ib, split_y, quota_a));
                    }
                }
            }
        }
    }
    best_mix.map(|(_, ia, ib, sy, qa)| (ia, ib, sy, qa))
}

/// Packs `n_sets` complete sets on `[0, max_sheet_len] x [0, W]` using Lattice Site Masking for major types
/// followed by free-angle shelf/pocket/tail tucking for minor types and end-of-band stragglers.
pub fn pack_lattice_for_n(
    prep: &PreparedProblem,
    cell_sets: &LatticeCellSets,
    n_sets: usize,
    max_sheet_len: f64,
    variant: usize,
    abort_flag: Option<&AtomicBool>,
    deadline: Instant,
) -> Option<Vec<PlacedInstance>> {
    // V11: variants `0..FIRST_EXT_VARIANT` replay V9 exactly on the classic cells with V9 parameters;
    // variants `FIRST_EXT_VARIANT..` run V10 logic on the extended cells.
    let cells: &[Vec<LatticeCell>] = cell_sets.for_variant(variant);
    let ext = variant % NUM_LATTICE_VARIANTS >= FIRST_EXT_VARIANT;
    if n_sets == 0 || cells.len() != prep.pieces.len() || Instant::now() >= deadline {
        return None;
    }
    if abort_flag.is_some_and(|f| f.load(Ordering::Relaxed)) {
        return None;
    }

    let raw_var = variant % NUM_LATTICE_VARIANTS;
    let is_v9_crystal_regime = matches!(raw_var, 16..=22 | 24..=27 | 31);
    let is_cotile_priority = matches!(raw_var, 15 | 23 | 24);
    let is_w2_superblock_regime = matches!(raw_var, 25 | 26);
    let is_w4_seam_roof_regime = raw_var == 27;
    let v_mod = match raw_var {
        0..=15 => raw_var,
        16 => 2,
        17 | 31 => 4,
        18 => 6,
        19 => 9,
        20 => 11,
        21 => 14,
        22 => 13, // W5: Pure-Orthogonal + CrystalCore + Reserved Roof
        23 => 15, // W1: Full-band Elastic Co-Tiling priority
        24 => 15, // W1: CrystalCore + Elastic Co-Tiling priority
        25 => 11, // W2: Multi-lane Superband + CrystalCore for fragmented sets
        26 => 4,  // W2: SuperColumn + Dual-Lane for medium/low-n multi-type sets
        28 => 0,  // V12 NFP-tucked main descending-area regime
        29 => 1,  // V12 NFP-tucked pure-orthogonal regime
        30 => 8,  // V12 NFP-tucked dual-lane regime
        _ => 12,  // W4: Strict Seam-Slope Alignment + Wide Pre-Reserved Roof Corridor + CrystalCore
    };
    let total_pieces = n_sets * prep.pieces_per_set;
    let set_area = prep.problem.set_area().max(1.0);
    let w = prep.problem.width;
    let w_scale = (w / 1500.0).clamp(0.45, 2.50);
    let max_piece_area = prep
        .pieces
        .iter()
        .map(|p| p.area)
        .fold(0.0_f64, f64::max);
    let area_gate = if v_mod % 3 == 2 {
        (set_area * 0.015).min(2500.0 * w_scale * w_scale)
    } else {
        (set_area * 0.030).clamp(2200.0 * w_scale * w_scale, 8800.0 * w_scale * w_scale)
    };
    let all_small = max_piece_area < area_gate;

    // Pure-Orthogonal Flat-Seam MBR branch (`v_mod in [1, 3, 13]` including V10 `variant 22`):
    // prevents diagonal shear from wiping out V6-style upright/horizontal flat-seam solutions!
    let pure_orthogonal_only = matches!(v_mod, 1 | 3 | 13);
    let avg_copies_per_spec = total_pieces / prep.pieces.len().max(1);
    let low_n_fragmented = (n_sets <= 10 && prep.pieces.len() >= 10)
        || (is_w2_superblock_regime && (avg_copies_per_spec < 18 || (n_sets <= 16 && prep.pieces.len() >= 10)));

    let has_multi_q_major = (0..prep.pieces.len()).any(|s| {
        let q = prep.problem.pieces[s].quantity;
        q >= 2 && !cells[s].is_empty() && prep.pieces[s].area * (q as f64) >= area_gate
    });
    let tuck_q1_panels = has_multi_q_major && matches!(v_mod, 3 | 7 | 10);

    // Orientation-invariant horizontal ribbon cell detection for Continuous Roof Corridor
    // (catches waistbands/plackets even when `cells[s][0]` is upright or `q >= 2`!)
    let mut roof_cell_idx: Vec<Option<(usize, f64)>> = vec![None; prep.pieces.len()];
    let mut harvest_cell_idx: Vec<Option<(usize, f64)>> = vec![None; prep.pieces.len()];
    let mut is_arc_spec = vec![false; prep.pieces.len()];
    let mut lattice_specs = Vec::new();
    let mut arc_specs = Vec::new();
    for s in 0..prep.pieces.len() {
        let q = prep.problem.pieces[s].quantity;
        if q == 0 {
            continue;
        }
        let curved = detect_curved_arc_chord(prep, s).is_some();
        is_arc_spec[s] = curved;
        if !cells[s].is_empty() {
            let mut best_rc: Option<(usize, f64)> = None;
            let mut best_hc: Option<(usize, f64)> = None;
            for (ci, c) in cells[s].iter().enumerate() {
                if c.u.y.abs() <= 1e-9
                    && (!pure_orthogonal_only || c.is_flat_orthogonal() || curved)
                {
                    let (rc_h, rc_ar_curved, rc_ar_flat, hc_h) = if ext {
                        (215.0, 1.85, 2.15, 250.0)
                    } else {
                        (205.0, 2.0, 2.25, 245.0)
                    };
                    if c.comb_h <= rc_h * w_scale
                        && c.comb_w >= c.comb_h * (if curved { rc_ar_curved } else { rc_ar_flat })
                        && best_rc.is_none_or(|(_, bh)| c.comb_h < bh)
                    {
                        best_rc = Some((ci, c.comb_h));
                    }
                    if c.comb_h <= hc_h * w_scale && best_hc.is_none_or(|(_, bh)| c.comb_h < bh) {
                        best_hc = Some((ci, c.comb_h));
                    }
                }
            }
            roof_cell_idx[s] = best_rc;
            harvest_cell_idx[s] = best_hc;
        }

        let is_lat = !cells[s].is_empty()
            && n_sets * q >= 3
            && !(tuck_q1_panels && q == 1 && !curved)
            && (all_small
                || prep.pieces[s].area * (q as f64) >= area_gate
                || (curved && prep.pieces[s].area * (q as f64) >= set_area * 0.003));
        if is_lat {
            if curved {
                arc_specs.push(s);
            } else {
                lattice_specs.push(s);
            }
        }
    }
    if lattice_specs.is_empty() && arc_specs.is_empty() {
        return None;
    }

    let safe_gap = prep.s1_gap;
    let margin = 1e-4;

    // Pre-Reserved Continuous Roof Corridor (`v_mod in [12, 13, 14]` + V10 `variant 27`):
    // Reserves `[w - margin - h_roof, w - margin]` across the entire sheet for slender strips/waistbands
    // when non-slender major panels remain for the lower body!
    let want_reserved_roof = matches!(v_mod, 12 | 13 | 14) || is_w4_seam_roof_regime;
    let roof_h_cap = if is_w4_seam_roof_regime {
        215.0 * w_scale
    } else {
        180.0 * w_scale
    };
    let mut reserved_roof_specs: Vec<usize> = Vec::new();
    let mut y_body_hi = w - margin;
    if want_reserved_roof {
        let non_roof_majors = lattice_specs
            .iter()
            .filter(|&&s| roof_cell_idx[s].is_none_or(|(_, h)| h > roof_h_cap))
            .count();
        if non_roof_majors >= 1 {
            let mut max_rh = 0.0_f64;
            for &s in lattice_specs.iter().chain(arc_specs.iter()) {
                if let Some((_, rh)) = roof_cell_idx[s] {
                    if rh <= roof_h_cap {
                        reserved_roof_specs.push(s);
                        max_rh = max_rh.max(rh);
                    }
                }
            }
            // Also include smaller slender tuck strips (`q * n_sets >= 3`) that have a horizontal cell
            for s in 0..prep.pieces.len() {
                if !reserved_roof_specs.contains(&s)
                    && !lattice_specs.contains(&s)
                    && !arc_specs.contains(&s)
                {
                    if let Some((_, rh)) = roof_cell_idx[s] {
                        if rh <= roof_h_cap {
                            reserved_roof_specs.push(s);
                            max_rh = max_rh.max(rh);
                        }
                    }
                }
            }
            if !reserved_roof_specs.is_empty()
                && max_rh >= 12.0 * w_scale
                && max_rh <= w * (if is_w4_seam_roof_regime { 0.25 } else { 0.22 })
            {
                let cand_y_hi = w - margin - max_rh - safe_gap - 1.0;
                let all_majors_fit = lattice_specs.iter().all(|&s| {
                    reserved_roof_specs.contains(&s)
                        || cells[s].iter().any(|c| c.comb_h <= cand_y_hi - margin)
                });
                if all_majors_fit {
                    y_body_hi = cand_y_hi;
                    lattice_specs.retain(|s| !reserved_roof_specs.contains(s));
                    arc_specs.retain(|s| !reserved_roof_specs.contains(s));
                } else {
                    reserved_roof_specs.clear();
                }
            } else {
                reserved_roof_specs.clear();
            }
        }
    }

    // Order main lattice bands across 7 deterministic structural criteria (zero blind hash shuffles!)
    match v_mod {
        0 | 1 | 6 | 8 | 12 | 13 => {
            lattice_specs.sort_by(|&a, &b| {
                let ta = prep.pieces[a].area * (prep.problem.pieces[a].quantity as f64);
                let tb = prep.pieces[b].area * (prep.problem.pieces[b].quantity as f64);
                tb.total_cmp(&ta)
            });
        }
        2 | 10 => {
            // Shelf-donor bands (`85..440 mm` scaled top remainder) first so later strips/panels harvest their roof!
            let s_lo = 85.0 * w_scale;
            let s_hi = 440.0 * w_scale;
            lattice_specs.sort_by(|&a, &b| {
                let sa = cells[a][0].top_shelf_h;
                let sb = cells[b][0].top_shelf_h;
                let da = usize::from((s_lo..=s_hi).contains(&sa));
                let db = usize::from((s_lo..=s_hi).contains(&sb));
                db.cmp(&da)
                    .then_with(|| prep.pieces[b].area.total_cmp(&prep.pieces[a].area))
            });
        }
        3 => {
            // Ascending major area -> largest panel last so its tail stragglers morph 90 deg at the right edge
            lattice_specs.sort_by(|&a, &b| prep.pieces[a].area.total_cmp(&prep.pieces[b].area));
        }
        4 | 5 => {
            // Highest finite-band overhang-adjusted strip density first
            lattice_specs.sort_by(|&a, &b| {
                let ca = n_sets * prep.problem.pieces[a].quantity.max(1);
                let cb = n_sets * prep.problem.pieces[b].quantity.max(1);
                let da = overhang_adjusted_strip_density(&cells[a][0], ca, w, margin);
                let db = overhang_adjusted_strip_density(&cells[b][0], cb, w, margin);
                db.total_cmp(&da)
            });
        }
        7 | 9 | 11 | 14 => {
            // Highest finite-band X efficiency (`area / finite_band_dx_per_piece`), non-roof panels before roof strips
            lattice_specs.sort_by(|&a, &b| {
                let ra = usize::from(roof_cell_idx[a].is_some());
                let rb = usize::from(roof_cell_idx[b].is_some());
                let ca = n_sets * prep.problem.pieces[a].quantity.max(1);
                let cb = n_sets * prep.problem.pieces[b].quantity.max(1);
                let eff_a = prep.pieces[a].area
                    / finite_band_dx_per_piece(&cells[a][0], ca, w, margin).max(1.0);
                let eff_b = prep.pieces[b].area
                    / finite_band_dx_per_piece(&cells[b][0], cb, w, margin).max(1.0);
                ra.cmp(&rb).then_with(|| eff_b.total_cmp(&eff_a))
            });
        }
        _ => {
            // `v_mod == 15`: Co-tile rich host panels FIRST so hourglass bands pour at `x = 0` and
            // swallow waistbands/plackets into their ovals before those strips ever form separate bands!
            lattice_specs.sort_by(|&a, &b| {
                let co_a: f64 = cells[a]
                    .first()
                    .and_then(|c| c.co_guests.first())
                    .map_or(0.0, |g| prep.pieces[g.guest_spec].area * (g.guest_protos.len() as f64));
                let co_b: f64 = cells[b]
                    .first()
                    .and_then(|c| c.co_guests.first())
                    .map_or(0.0, |g| prep.pieces[g.guest_spec].area * (g.guest_protos.len() as f64));
                let ka = prep.pieces[a].area * (prep.problem.pieces[a].quantity as f64) + co_a * 2.5;
                let kb = prep.pieces[b].area * (prep.problem.pieces[b].quantity as f64) + co_b * 2.5;
                kb.total_cmp(&ka)
            });
        }
    }

    arc_specs.sort_by(|&a, &b| {
        let ta = prep.pieces[a].area * (prep.problem.pieces[a].quantity as f64);
        let tb = prep.pieces[b].area * (prep.problem.pieces[b].quantity as f64);
        tb.total_cmp(&ta)
    });
    lattice_specs.extend(arc_specs);

    let trim_stragglers = v_mod % 2 == 1 || v_mod >= 9;
    let prefer_bulk_cell = v_mod == 5;
    // Variants `0..16` preserve 100% of classic V7 lattice regimes (protecting high-n crystal sets),
    // while `16..22` run V9 CrystalCore full-column truncation + chiral PeerPair bands + Skyline completion!
    // Keep `0..16` 100% pure untouched V7 classic regimes (`set_000020`, `set_000000`, `set_000134`, `set_000347`),
    // while `16..22` activate the full V9 CrystalCore + PeerPair + WideRoofHarvest + SelfOrthCap pipeline!
    let crystal_core_mode = is_v9_crystal_regime;
    let use_peer_pair_bands = is_v9_crystal_regime;
    let use_wide_roof_harvest = is_v9_crystal_regime;
    let use_self_orth_cap = is_v9_crystal_regime;
    let use_dual_lanes = matches!(v_mod, 8..=11 | 14)
        || is_w2_superblock_regime
        || is_w4_seam_roof_regime
        || (low_n_fragmented && (matches!(v_mod, 4 | 7 | 15) || (ext && v_mod == 13)));
    let use_hetero_pairs = matches!(v_mod, 6 | 10) || (v_mod == 15 && raw_var == 15);
    if use_hetero_pairs {
        let mut depth = vec![0usize; prep.pieces.len()];
        for (s, slot) in depth.iter_mut().enumerate() {
            let mut d = 0usize;
            let mut cur = s;
            while let Some(pm) = &prep.pieces[cur].pocket_mate {
                d += 1;
                cur = pm.host_spec;
                if d > prep.pieces.len() {
                    break;
                }
            }
            *slot = d;
        }
        lattice_specs.sort_by_key(|&s| depth[s]);
    }

    let mut placed: Vec<PlacedInstance> =
        if total_pieces > LATTICE_SEQ_PIECES && lattice_specs.len() <= 1 {
            Vec::new()
        } else {
            Vec::with_capacity(total_pieces)
        };
    let mut placed_by_spec = vec![0usize; prep.pieces.len()];
    let mut consumed = vec![false; prep.pieces.len()];
    let mut grid = SpatialIndex::new(max_sheet_len + 200.0, w, 120.0, total_pieces + 8);
    let mut cands = Vec::with_capacity(64);
    let mut shelf_ys: Vec<f64> = Vec::with_capacity(16);
    let mut trial_sites = Vec::new();

    for (band_pos, &spec_idx) in lattice_specs.iter().enumerate() {
        let q = prep.problem.pieces[spec_idx].quantity;
        let full_need = n_sets * q;
        if consumed[spec_idx] || placed_by_spec[spec_idx] >= full_need {
            consumed[spec_idx] = true;
            continue;
        }
        if Instant::now() >= deadline
            || abort_flag.is_some_and(|f| f.load(Ordering::Relaxed))
        {
            return None;
        }
        let mut prev_max_x = layout_used_max_x(&placed);

        // Natural Continuous Roof-Corridor Harvest:
        // Before pouring a slender/arc spec as a new vertical X-band past `prev_max_x`, harvest any open
        // horizontal corridor `[0, prev_max_x] x [y_corridor, y_body_hi]` above floor-anchored major bands!
        if prev_max_x > 360.0 {
            let roof_cand = roof_cell_idx[spec_idx].or(if use_wide_roof_harvest {
                harvest_cell_idx[spec_idx]
            } else {
                None
            });
            if let Some((rc_idx, rh)) = roof_cand {
                let rem_now = full_need - placed_by_spec[spec_idx];
                let corridor_lo = (y_body_hi - (rh * 3.2 + 24.0)).max(w * 0.58);
                if y_body_hi - corridor_lo >= rh + 1.0 {
                    let rcell = &cells[spec_idx][rc_idx];
                    let top_oy =
                        (y_body_hi - 1e-5 - rcell.comb_h).max(corridor_lo + 1e-5);
                    collect_lattice_sites_in_y_window(
                        prep,
                        rcell,
                        margin,
                        top_oy,
                        corridor_lo,
                        y_body_hi,
                        rem_now,
                        prev_max_x,
                        margin,
                        safe_gap,
                        &placed,
                        &mut grid,
                        &mut cands,
                        &mut trial_sites,
                        deadline,
                    );
                    if !trial_sites.is_empty() {
                        let mut roof_ribbon = std::mem::take(&mut trial_sites);
                        slide_band_left(
                            prep,
                            &mut roof_ribbon,
                            &placed,
                            &[],
                            &mut grid,
                            &mut cands,
                            rcell.u.x * 0.85,
                            margin,
                            safe_gap,
                            deadline,
                        );
                        for mut inst in roof_ribbon {
                            if placed_by_spec[spec_idx] >= full_need {
                                break;
                            }
                            inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                            placed_by_spec[spec_idx] += 1;
                            let id = placed.len();
                            grid.upsert(id, inst.aabb);
                            placed.push(inst);
                        }
                        if placed_by_spec[spec_idx] >= full_need {
                            consumed[spec_idx] = true;
                            continue;
                        }
                        prev_max_x = layout_used_max_x(&placed);
                    }
                }
            }
        }

        let mut need = full_need - placed_by_spec[spec_idx];

        // Option A0: V9 Chiral / Complementary Peer-Panel Super-Band `(spec_idx + partner)`
        if use_peer_pair_bands && !is_arc_spec[spec_idx] && !prep.peer_pairs.is_empty() {
            let solo_dens_a = cells[spec_idx]
                .first()
                .map_or(0.0, |c| simulate_exact_finite_band(c, need, margin, y_body_hi).1);
            let mut best_peer: Option<(f64, usize, LatticeCell, usize)> = None;
            for pp in &prep.peer_pairs {
                let other = if pp.spec_a == spec_idx {
                    pp.spec_b
                } else if pp.spec_b == spec_idx {
                    pp.spec_a
                } else {
                    continue;
                };
                if consumed[other]
                    || is_arc_spec[other]
                    || reserved_roof_specs.contains(&other)
                {
                    continue;
                }
                let rem_other = (n_sets * prep.problem.pieces[other].quantity)
                    .saturating_sub(placed_by_spec[other]);
                let pair_need = need.min(rem_other);
                if pair_need < 2 {
                    continue;
                }
                let solo_dens_b = cells[other]
                    .first()
                    .map_or(0.0, |c| simulate_exact_finite_band(c, rem_other, margin, y_body_hi).1);
                if let Some(pcell) =
                    build_peer_pair_lattice_cell(prep, pp, pair_need, y_body_hi, margin, safe_gap)
                {
                    let (_, p_dens, _) =
                        simulate_exact_finite_band(&pcell, 2 * pair_need, margin, y_body_hi);
                    let base_avg = 0.5 * (solo_dens_a + solo_dens_b);
                    if p_dens > base_avg + 0.024
                        && best_peer.as_ref().is_none_or(|(bd, _, _, _)| p_dens > *bd)
                    {
                        best_peer = Some((p_dens, other, pcell, pair_need));
                    }
                }
            }
            if let Some((_, other, pcell, pair_need)) = best_peer {
                let ox_p = if prev_max_x > 1.0 {
                    (prev_max_x + safe_gap + 0.5).rem_euclid(pcell.u.x.max(1.0))
                } else {
                    margin
                };
                collect_lattice_sites_in_y_window(
                    prep,
                    &pcell,
                    ox_p,
                    margin + 1e-5,
                    margin,
                    y_body_hi,
                    2 * pair_need,
                    max_sheet_len,
                    margin,
                    safe_gap,
                    &placed,
                    &mut grid,
                    &mut cands,
                    &mut trial_sites,
                    deadline,
                );
                let mut ca = 0usize;
                let mut cb = 0usize;
                let mut p_band = Vec::with_capacity(trial_sites.len());
                for inst in trial_sites.drain(..) {
                    if inst.spec_idx == spec_idx && ca < pair_need {
                        ca += 1;
                        p_band.push(inst);
                    } else if inst.spec_idx == other && cb < pair_need {
                        cb += 1;
                        p_band.push(inst);
                    }
                }
                let matched_pairs = ca.min(cb);
                if matched_pairs >= 2 {
                    let mut ka = 0usize;
                    let mut kb = 0usize;
                    p_band.retain(|inst| {
                        if inst.spec_idx == spec_idx && ka < matched_pairs {
                            ka += 1;
                            true
                        } else if inst.spec_idx == other && kb < matched_pairs {
                            kb += 1;
                            true
                        } else {
                            false
                        }
                    });
                    // In CrystalCore mode, trim any sparse trailing partial column off the peer band
                    if crystal_core_mode && p_band.len() >= 6 {
                        let b_min = p_band.iter().map(|x| x.aabb.min_x).fold(f64::INFINITY, f64::min);
                        let b_max = p_band.iter().map(|x| x.aabb.max_x).fold(0.0_f64, f64::max);
                        let col_w = pcell.u.x.max(1.0);
                        if b_max - b_min > col_w * 1.35 {
                            let cut_x = b_max - col_w * 0.72;
                            let tail_cnt = p_band.iter().filter(|x| x.aabb.max_x > cut_x).count();
                            let est_cols = (((b_max - b_min) / col_w).round() as usize).max(2);
                            let full_per_col = (p_band.len() - tail_cnt) / (est_cols - 1).max(1);
                            if tail_cnt > 0
                                && p_band.len() > tail_cnt + 2
                                && (tail_cnt as f64) < (full_per_col as f64) * 0.72
                            {
                                p_band.retain(|x| x.aabb.max_x <= cut_x);
                            }
                        }
                    }
                    slide_band_left(
                        prep,
                        &mut p_band,
                        &placed,
                        &[],
                        &mut grid,
                        &mut cands,
                        pcell.u.x * 1.30,
                        margin,
                        safe_gap,
                        deadline,
                    );
                    for mut inst in p_band {
                        let sp = inst.spec_idx;
                        let q_sp = prep.problem.pieces[sp].quantity.max(1);
                        let lim = n_sets * q_sp;
                        if placed_by_spec[sp] < lim {
                            inst.set_id = (placed_by_spec[sp] / q_sp) + 1;
                            placed_by_spec[sp] += 1;
                            let id = placed.len();
                            grid.upsert(id, inst.aabb);
                            placed.push(inst);
                        }
                    }
                    let rem_other_after = (n_sets * prep.problem.pieces[other].quantity)
                        .saturating_sub(placed_by_spec[other]);
                    let other_col_cap = cells[other]
                        .first()
                        .map_or(999.0, |c| simulate_exact_finite_band(c, rem_other_after.max(1), margin, y_body_hi).2);
                    if rem_other_after == 0
                        || (crystal_core_mode && (rem_other_after as f64) < other_col_cap * 0.78)
                    {
                        consumed[other] = true;
                    }
                    if placed_by_spec[spec_idx] >= full_need {
                        consumed[spec_idx] = true;
                        continue;
                    }
                    need = full_need - placed_by_spec[spec_idx];
                    prev_max_x = layout_used_max_x(&placed);
                }
            }
        }

        // In CrystalCore mode, defer sub-column low-count specs (`need` fills < 58% of a single column,
        // e.g. 5 copies of `piece8` stopping at `y = 962/1500` on `set_000659`!) directly to `strip_pack`
        // so multiple low-count panels share full-height mixed columns instead of half-empty solo columns!
        if crystal_core_mode && !is_arc_spec[spec_idx] {
            if let Some(c0) = cells[spec_idx].first() {
                let (_, solo_dens, avg_per_col) =
                    simulate_exact_finite_band(c0, need, margin, y_body_hi);
                if (need as f64) < avg_per_col * 0.80 && solo_dens < 0.56 {
                    consumed[spec_idx] = true;
                    continue;
                }
            }
        }

        // Option A: Composite Pocket / Russian-Doll / Multi-Cavity / L-R Hetero Band
        if use_hetero_pairs && !is_arc_spec[spec_idx] && placed_by_spec[spec_idx] == 0 {
            if let Some((hcell, included_specs)) = build_composite_pocket_lattice_cell(
                prep,
                spec_idx,
                &consumed,
                &is_arc_spec,
                safe_gap,
            ) {
                if included_specs.iter().all(|&(sp, _)| {
                    !reserved_roof_specs.contains(&sp)
                        && placed_by_spec[sp] < n_sets * prep.problem.pieces[sp].quantity
                }) && hcell.comb_h <= y_body_hi - margin
                {
                    let total_need: usize = included_specs
                        .iter()
                        .map(|&(s, _)| (n_sets * prep.problem.pieces[s].quantity) - placed_by_spec[s])
                        .sum();
                    let ox = if prev_max_x > 1.0 {
                        (prev_max_x + safe_gap + 0.5).rem_euclid(hcell.u.x.max(1.0))
                    } else {
                        margin
                    };
                    collect_lattice_sites_in_y_window(
                        prep,
                        &hcell,
                        ox,
                        margin + 1e-5,
                        margin,
                        y_body_hi,
                        total_need,
                        max_sheet_len,
                        margin,
                        safe_gap,
                        &placed,
                        &mut grid,
                        &mut cands,
                        &mut trial_sites,
                        deadline,
                    );
                    let mut counts = vec![0usize; prep.pieces.len()];
                    let mut h_band = Vec::with_capacity(trial_sites.len());
                    for inst in trial_sites.drain(..) {
                        let sp = inst.spec_idx;
                        let sp_rem =
                            (n_sets * prep.problem.pieces[sp].quantity) - placed_by_spec[sp];
                        if counts[sp] < sp_rem {
                            counts[sp] += 1;
                            h_band.push(inst);
                        }
                    }
                    let all_ok = included_specs.iter().all(|&(sp, _)| {
                        let sp_rem =
                            (n_sets * prep.problem.pieces[sp].quantity) - placed_by_spec[sp];
                        let max_def = (sp_rem / 4).clamp(1, 6);
                        counts[sp] + max_def >= sp_rem
                    });
                    if all_ok {
                        slide_band_left(
                            prep,
                            &mut h_band,
                            &placed,
                            &[],
                            &mut grid,
                            &mut cands,
                            hcell.u.x * 1.25,
                            margin,
                            safe_gap,
                            deadline,
                        );
                        let mut band_top_y = 0.0_f64;
                        for mut inst in h_band {
                            let sp = inst.spec_idx;
                            let q_sp = prep.problem.pieces[sp].quantity.max(1);
                            inst.set_id = (placed_by_spec[sp] / q_sp) + 1;
                            placed_by_spec[sp] += 1;
                            band_top_y = band_top_y.max(inst.aabb.max_y);
                            let id = placed.len();
                            grid.upsert(id, inst.aabb);
                            placed.push(inst);
                        }
                        if band_top_y > 50.0 && band_top_y < y_body_hi - 30.0 {
                            shelf_ys.push(band_top_y);
                        }
                        for &(sp, _) in &included_specs {
                            consumed[sp] = true;
                        }
                        continue;
                    }
                }
            }
        }

        // Option B0: V9 Self-Orthogonal 2-Lane Roof Cap (`spec_idx` upright lower body + `spec_idx` horizontal roof cap!)
        if use_self_orth_cap && !is_arc_spec[spec_idx] && need >= 6 {
            if let Some((ia, ib, split_y, quota_lo)) = find_self_orthogonal_lane_split(
                &cells[spec_idx],
                need,
                margin,
                y_body_hi,
                safe_gap,
                pure_orthogonal_only,
                if ext { 20.0 } else { 32.0 },
            ) {
                let cell_lo = &cells[spec_idx][ia];
                let cell_hi = &cells[spec_idx][ib];
                let ox_lo = if prev_max_x > 1.0 {
                    (prev_max_x + safe_gap + 0.5).rem_euclid(cell_lo.u.x.max(1.0))
                } else {
                    margin
                };
                let ox_hi = if prev_max_x > 1.0 {
                    (prev_max_x + safe_gap + 0.5).rem_euclid(cell_hi.u.x.max(1.0))
                } else {
                    margin
                };
                let mut batch_lo = Vec::new();
                collect_lattice_sites_in_y_window(
                    prep,
                    cell_lo,
                    ox_lo,
                    margin + 1e-4,
                    margin,
                    split_y,
                    quota_lo,
                    max_sheet_len,
                    margin,
                    safe_gap,
                    &placed,
                    &mut grid,
                    &mut cands,
                    &mut batch_lo,
                    deadline,
                );
                let quota_hi = need.saturating_sub(batch_lo.len());
                let mut batch_hi = Vec::new();
                if !batch_lo.is_empty() && quota_hi > 0 {
                    collect_lattice_sites_in_y_window(
                        prep,
                        cell_hi,
                        ox_hi,
                        split_y + safe_gap + 1e-4,
                        split_y + safe_gap,
                        y_body_hi,
                        quota_hi,
                        max_sheet_len,
                        margin,
                        safe_gap,
                        &placed,
                        &mut grid,
                        &mut cands,
                        &mut batch_hi,
                        deadline,
                    );
                }
                if !batch_lo.is_empty()
                    && !batch_hi.is_empty()
                    && batch_lo.len() + batch_hi.len() + 3 >= need
                {
                    slide_band_left(
                        prep,
                        &mut batch_lo,
                        &placed,
                        &batch_hi,
                        &mut grid,
                        &mut cands,
                        cell_lo.u.x * 1.25,
                        margin,
                        safe_gap,
                        deadline,
                    );
                    let s_lo = placed.len();
                    for mut inst in batch_lo {
                        if placed_by_spec[spec_idx] >= full_need {
                            break;
                        }
                        inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                        placed_by_spec[spec_idx] += 1;
                        let id = placed.len();
                        grid.upsert(id, inst.aabb);
                        placed.push(inst);
                    }
                    let e_lo = placed.len();
                    slide_band_left(
                        prep,
                        &mut batch_hi,
                        &placed,
                        &[],
                        &mut grid,
                        &mut cands,
                        cell_hi.u.x * 1.25,
                        margin,
                        safe_gap,
                        deadline,
                    );
                    let s_hi = placed.len();
                    for mut inst in batch_hi {
                        if placed_by_spec[spec_idx] >= full_need {
                            break;
                        }
                        inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                        placed_by_spec[spec_idx] += 1;
                        let id = placed.len();
                        grid.upsert(id, inst.aabb);
                        placed.push(inst);
                    }
                    let e_hi = placed.len();
                    pour_band_co_guests(
                        prep,
                        cell_lo,
                        s_lo,
                        e_lo,
                        n_sets,
                        max_sheet_len,
                        margin,
                        safe_gap,
                        &consumed,
                        &mut placed_by_spec,
                        &mut placed,
                        &mut grid,
                        &mut cands,
                        deadline,
                    );
                    pour_band_co_guests(
                        prep,
                        cell_hi,
                        s_hi,
                        e_hi,
                        n_sets,
                        max_sheet_len,
                        margin,
                        safe_gap,
                        &consumed,
                        &mut placed_by_spec,
                        &mut placed,
                        &mut grid,
                        &mut cands,
                        deadline,
                    );
                    if !crystal_core_mode && placed_by_spec[spec_idx] < full_need {
                        let rem_s = full_need - placed_by_spec[spec_idx];
                        let cur_mx = layout_used_max_x(&placed);
                        let ox_s = (cur_mx + safe_gap + 0.5).rem_euclid(cell_lo.u.x.max(1.0));
                        collect_lattice_sites_in_y_window(
                            prep,
                            cell_lo,
                            ox_s,
                            margin + 1e-5,
                            margin,
                            y_body_hi,
                            rem_s,
                            max_sheet_len,
                            margin,
                            safe_gap,
                            &placed,
                            &mut grid,
                            &mut cands,
                            &mut trial_sites,
                            deadline,
                        );
                        let mut spill = std::mem::take(&mut trial_sites);
                        slide_band_left(
                            prep,
                            &mut spill,
                            &placed,
                            &[],
                            &mut grid,
                            &mut cands,
                            cell_lo.u.x * 1.25,
                            margin,
                            safe_gap,
                            deadline,
                        );
                        for mut inst in spill {
                            if placed_by_spec[spec_idx] >= full_need {
                                break;
                            }
                            inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                            placed_by_spec[spec_idx] += 1;
                            let id = placed.len();
                            grid.upsert(id, inst.aabb);
                            placed.push(inst);
                        }
                    }
                    consumed[spec_idx] = true;
                    continue;
                }
            }
        }

        // Option B: 2-Lane & 3-Lane Horizontal Superbands (including Low-`n` Finite Super-Columns!)
        if use_dual_lanes && !is_arc_spec[spec_idx] {
            let rem_counts: Vec<usize> = (0..prep.pieces.len())
                .map(|s| (n_sets * prep.problem.pieces[s].quantity).saturating_sub(placed_by_spec[s]))
                .collect();
            let avail_partners: Vec<usize> = lattice_specs
                .iter()
                .skip(band_pos + 1)
                .copied()
                .filter(|&o| !consumed[o] && !is_arc_spec[o] && rem_counts[o] > 0 && !cells[o].is_empty())
                .collect();

            // Prefer classic 2D solid-density split when `y_body_hi == w - margin` and not low-n superband mode;
            // fall back to (or prioritize on `low_n_fragmented || v_mod == 11`) finite 2-or-3-lane superbands!
            let mut lane_plan: Option<Vec<(usize, usize, f64, f64)>> = None;
            let try_low_n_first = low_n_fragmented || v_mod == 11 || reserved_roof_specs.len() > 0;
            if try_low_n_first {
                lane_plan = find_finite_multi_lane_superband(
                    cells,
                    spec_idx,
                    need,
                    &avail_partners,
                    &rem_counts,
                    y_body_hi,
                    margin,
                    safe_gap,
                    low_n_fragmented || v_mod == 11,
                    pure_orthogonal_only,
                    ext,
                );
            }
            if lane_plan.is_none() && (y_body_hi - (w - margin)).abs() < 1.0 {
                let mut best_p2: Option<(f64, usize, usize, usize, f64)> = None;
                for &other in &avail_partners {
                    if let Some((ia, ib, split_y, fill)) = find_best_horizontal_lane_split(
                        &cells[spec_idx],
                        &cells[other],
                        w,
                        margin,
                        safe_gap,
                        v_mod.saturating_sub(8),
                    ) {
                        if (!pure_orthogonal_only
                            || (cells[spec_idx][ia].is_flat_orthogonal()
                                && cells[other][ib].is_flat_orthogonal()))
                            && best_p2.as_ref().is_none_or(|(bf, _, _, _, _)| fill > *bf)
                        {
                            best_p2 = Some((fill, other, ia, ib, split_y));
                        }
                    }
                }
                if let Some((_, other, ia, ib, split_y)) = best_p2 {
                    lane_plan = Some(vec![
                        (spec_idx, ia, margin, split_y),
                        (other, ib, split_y + safe_gap, y_body_hi),
                    ]);
                }
            }
            if lane_plan.is_none() && !try_low_n_first {
                lane_plan = find_finite_multi_lane_superband(
                    cells,
                    spec_idx,
                    need,
                    &avail_partners,
                    &rem_counts,
                    y_body_hi,
                    margin,
                    safe_gap,
                    false,
                    pure_orthogonal_only,
                    ext,
                );
            }

            if let Some(lanes) = lane_plan {
                let mut lane_batches: Vec<(usize, usize, Vec<PlacedInstance>)> =
                    Vec::with_capacity(lanes.len());
                let mut all_non_empty = true;
                for &(sp_l, ci_l, y_lo_l, y_hi_l) in &lanes {
                    let cell_l = &cells[sp_l][ci_l];
                    let rem_l = (n_sets * prep.problem.pieces[sp_l].quantity)
                        .saturating_sub(placed_by_spec[sp_l]);
                    let ox_l = if prev_max_x > 1.0 {
                        (prev_max_x + safe_gap + 0.5).rem_euclid(cell_l.u.x.max(1.0))
                    } else {
                        margin
                    };
                    let mut batch = Vec::new();
                    collect_lattice_sites_in_y_window(
                        prep,
                        cell_l,
                        ox_l,
                        y_lo_l + 1e-4,
                        y_lo_l,
                        y_hi_l,
                        rem_l,
                        max_sheet_len,
                        margin,
                        safe_gap,
                        &placed,
                        &mut grid,
                        &mut cands,
                        &mut batch,
                        deadline,
                    );
                    if batch.is_empty() {
                        all_non_empty = false;
                        break;
                    }
                    lane_batches.push((sp_l, ci_l, batch));
                }

                if all_non_empty {
                    let mut lane_ranges: Vec<(usize, usize, usize, usize)> =
                        Vec::with_capacity(lane_batches.len());
                    for idx_l in 0..lane_batches.len() {
                        let (sp_l, ci_l, mut batch) = std::mem::take(&mut lane_batches[idx_l]);
                        let mut sibling_obs = Vec::new();
                        for (_, _, other_batch) in lane_batches.iter().skip(idx_l + 1) {
                            sibling_obs.extend(other_batch.iter().cloned());
                        }
                        let cell_l = &cells[sp_l][ci_l];
                        slide_band_left(
                            prep,
                            &mut batch,
                            &placed,
                            &sibling_obs,
                            &mut grid,
                            &mut cands,
                            cell_l.u.x * 1.25,
                            margin,
                            safe_gap,
                            deadline,
                        );
                        let q_l = prep.problem.pieces[sp_l].quantity.max(1);
                        let full_l = n_sets * q_l;
                        let start_idx = placed.len();
                        for mut inst in batch {
                            if placed_by_spec[sp_l] >= full_l {
                                break;
                            }
                            inst.set_id = (placed_by_spec[sp_l] / q_l) + 1;
                            placed_by_spec[sp_l] += 1;
                            let id = placed.len();
                            grid.upsert(id, inst.aabb);
                            placed.push(inst);
                        }
                        let end_idx = placed.len();
                        lane_ranges.push((sp_l, ci_l, start_idx, end_idx));
                    }
                    for &(sp_l, ci_l, s_idx, e_idx) in &lane_ranges {
                        pour_band_co_guests(
                            prep,
                            &cells[sp_l][ci_l],
                            s_idx,
                            e_idx,
                            n_sets,
                            max_sheet_len,
                            margin,
                            safe_gap,
                            &consumed,
                            &mut placed_by_spec,
                            &mut placed,
                            &mut grid,
                            &mut cands,
                            deadline,
                        );
                    }
                    // Spill remaining copies of any lane spec into `[margin, y_body_hi]` right after the superband
                    for &(sp_l, ci_l, _, _) in &lanes {
                        let q_l = prep.problem.pieces[sp_l].quantity.max(1);
                        let full_l = n_sets * q_l;
                        if placed_by_spec[sp_l] < full_l {
                            let rem_l = full_l - placed_by_spec[sp_l];
                            let cell_r = &cells[sp_l][ci_l.min(cells[sp_l].len() - 1)];
                            let cur_mx = layout_used_max_x(&placed);
                            let ox_r = (cur_mx + safe_gap + 0.5).rem_euclid(cell_r.u.x.max(1.0));
                            collect_lattice_sites_in_y_window(
                                prep,
                                cell_r,
                                ox_r,
                                margin + 1e-5,
                                margin,
                                y_body_hi,
                                rem_l,
                                max_sheet_len,
                                margin,
                                safe_gap,
                                &placed,
                                &mut grid,
                                &mut cands,
                                &mut trial_sites,
                                deadline,
                            );
                            let mut spill = std::mem::take(&mut trial_sites);
                            slide_band_left(
                                prep,
                                &mut spill,
                                &placed,
                                &[],
                                &mut grid,
                                &mut cands,
                                cell_r.u.x * 1.25,
                                margin,
                                safe_gap,
                                deadline,
                            );
                            let s_idx = placed.len();
                            for mut inst in spill {
                                if placed_by_spec[sp_l] >= full_l {
                                    break;
                                }
                                inst.set_id = (placed_by_spec[sp_l] / q_l) + 1;
                                placed_by_spec[sp_l] += 1;
                                let id = placed.len();
                                grid.upsert(id, inst.aabb);
                                placed.push(inst);
                            }
                            let e_idx = placed.len();
                            pour_band_co_guests(
                                prep,
                                cell_r,
                                s_idx,
                                e_idx,
                                n_sets,
                                max_sheet_len,
                                margin,
                                safe_gap,
                                &consumed,
                                &mut placed_by_spec,
                                &mut placed,
                                &mut grid,
                                &mut cands,
                                deadline,
                            );
                        }
                        consumed[sp_l] = true;
                    }
                    continue;
                }
            }
        }

        consumed[spec_idx] = true;
        let prev_prof = compute_right_frontier_profile(&placed, margin, y_body_hi);
        let mut best_band: Option<(f64, usize, usize, Vec<PlacedInstance>, f64, f64, f64)> = None;

        // Evaluate top strip cells PLUS dedicated flat-orthogonal Horizontal/Vertical MBR cells (and co-tiled cells!)
        let has_any_flat = cells[spec_idx]
            .iter()
            .any(|c| c.is_flat_orthogonal() && c.comb_h <= y_body_hi - margin);
        let n_avail = cells[spec_idx].len();
        let mut try_indices: Vec<usize> = Vec::with_capacity(7);
        if !ext {
            // V9 classic: first 3 (`pcs > 650`) or 4 cells, reversed under `prefer_bulk_cell`
            let max_cells_try = n_avail.min(if total_pieces > 650 { 3 } else { 4 });
            for ci in 0..max_cells_try {
                try_indices.push(if prefer_bulk_cell && n_avail > 1 {
                    (n_avail - 1 - ci) % n_avail
                } else {
                    ci
                });
            }
        } else if pure_orthogonal_only && has_any_flat {
            for (idx_c, c) in cells[spec_idx].iter().enumerate() {
                if c.is_flat_orthogonal() && c.comb_h <= y_body_hi - margin {
                    try_indices.push(idx_c);
                    if try_indices.len() >= 5 {
                        break;
                    }
                }
            }
        } else {
            let base_cap = n_avail.min(if total_pieces > 650 { 4 } else { 5 });
            for ci in 0..base_cap {
                let pick_idx = if prefer_bulk_cell && n_avail > 1 {
                    (n_avail - 1 - ci) % n_avail
                } else {
                    ci
                };
                if !try_indices.contains(&pick_idx) {
                    try_indices.push(pick_idx);
                }
            }
            // Guarantee flat-orthogonal MBR orientations (and co-tile-rich cells on co-tile variants) are never skipped!
            for (idx_c, c) in cells[spec_idx].iter().enumerate() {
                if try_indices.len() >= 7 {
                    break;
                }
                let want_extra = (c.is_flat_orthogonal() && c.comb_h <= y_body_hi - margin)
                    || (is_cotile_priority && !c.co_guests.is_empty());
                if want_extra && !try_indices.contains(&idx_c) {
                    try_indices.push(idx_c);
                }
            }
            // C2: an arc spec always tries its best row cell AND best stacked cell, even under `prefer_bulk_cell`.
            if is_arc_spec[spec_idx] {
                for stacked in [false, true] {
                    let mode_of = |i: usize| cells[spec_idx][i].u.y.abs() > 1e-9;
                    if !try_indices.iter().any(|&i| mode_of(i) == stacked) {
                        if let Some(i) = (0..n_avail).find(|&i| mode_of(i) == stacked) {
                            try_indices.push(i);
                        }
                    }
                }
            }
        }
        let is_huge_mono_circle = placed.is_empty()
            && need >= 4000
            && prep.pieces.len() == 1
            && prep.problem.constraints.defect_zones.is_empty()
            && matches!(prep.problem.pieces[spec_idx].shape, Shape::Circle { .. });
        if total_pieces > LATTICE_SEQ_PIECES || is_huge_mono_circle {
            try_indices.truncate(1);
        }
        for &pick_idx in &try_indices {
            let cell = &cells[spec_idx][pick_idx];
            if cell.comb_h > y_body_hi - margin {
                continue;
            }
            if pure_orthogonal_only && has_any_flat && !cell.is_flat_orthogonal() && !is_arc_spec[spec_idx] {
                continue;
            }
            let ux = cell.u.x.max(1.0);
            let vy = cell.v.y.max(1.0);
            let cell_theta = cell.members[0].tf.theta;

            let seam_ox = if prev_max_x > 1.0 {
                (prev_max_x + safe_gap + 0.5).rem_euclid(ux)
            } else {
                margin
            };
            let x_phases = [
                seam_ox,
                (seam_ox + 0.33 * ux).rem_euclid(ux),
                (seam_ox + 0.67 * ux).rem_euclid(ux),
            ];
            let top_m = cell
                .members
                .iter()
                .map(|m| m.aabb.max_y)
                .fold(0.0_f64, f64::max);
            let est_rows = (((y_body_hi - margin) / vy).floor() as isize).max(0);
            let top_oy =
                (y_body_hi - 1e-5 - top_m - (est_rows as f64) * vy).rem_euclid(vy) + margin;
            // Keep bands floor-anchored first so vertical remainder corridors stay continuous across bands!
            let y_phases = [
                margin + 1e-5,
                margin + 0.35 * vy,
                margin + 0.70 * vy,
                top_oy,
            ];

            let is_first_circle = placed.is_empty()
                && need >= 4000
                && prep.problem.constraints.defect_zones.is_empty()
                && matches!(prep.problem.pieces[spec_idx].shape, Shape::Circle { .. });
            let (n_xp, n_yp) = if total_pieces > LATTICE_SEQ_PIECES || is_first_circle {
                (1usize, 1usize)
            } else {
                (
                    if ux < 90.0 { 2 } else { 3 },
                    if vy < 90.0 { 2 } else { 3 },
                )
            };
            for &ox in &x_phases[..n_xp] {
                for &oy in &y_phases[..n_yp] {
                    collect_lattice_sites_in_y_window(
                        prep,
                        cell,
                        ox,
                        oy,
                        margin,
                        y_body_hi,
                        need,
                        max_sheet_len,
                        margin,
                        safe_gap,
                        &placed,
                        &mut grid,
                        &mut cands,
                        &mut trial_sites,
                        deadline,
                    );
                    if trial_sites.is_empty() {
                        continue;
                    }
                    let got = trial_sites.len();
                    let max_defer = (need / 4).clamp(1, 7);
                    if got + max_defer < need {
                        continue;
                    }
                    // Score by 16-slice right frontier + inter-band seam compatibility (and discount co-tile bonus!)
                    let mut band_cost = score_candidate_band_profile(
                        &trial_sites,
                        &prev_prof,
                        ux,
                        margin,
                        y_body_hi,
                        safe_gap,
                        ext,
                    );
                    if is_w4_seam_roof_regime && prev_max_x > 50.0 {
                        // Extra penalty on opposite-slope V-valleys in W4 strict-seam regime
                        let extra_seam = score_candidate_band_profile(
                            &trial_sites,
                            &prev_prof,
                            ux,
                            margin,
                            y_body_hi,
                            safe_gap,
                            ext,
                        ) - layout_used_max_x(&trial_sites).max(prev_max_x);
                        if extra_seam > 0.0 {
                            band_cost += 0.35 * extra_seam;
                        }
                    }
                    if !ext {
                        // V9 classic co-tile discount: first guest only, weight 0.45
                        if let Some(co0) = cell.co_guests.first() {
                            let g_sp = co0.guest_spec;
                            let g_rem = (n_sets * prep.problem.pieces[g_sp].quantity)
                                .saturating_sub(placed_by_spec[g_sp]);
                            if !consumed[g_sp] && g_rem > 0 {
                                let est_co = g_rem
                                    .min((got / cell.members.len().max(1)) * co0.guest_protos.len());
                                let saved_strip_x = ((est_co as f64) * prep.pieces[g_sp].area)
                                    / (w.max(1.0) * 0.78);
                                band_cost -= 0.45 * saved_strip_x;
                            }
                        }
                    } else if !cell.co_guests.is_empty() {
                        let host_sites = got / cell.members.len().max(1);
                        let mut total_saved_x = 0.0_f64;
                        for co in &cell.co_guests {
                            let g_sp = co.guest_spec;
                            let g_rem = (n_sets * prep.problem.pieces[g_sp].quantity)
                                .saturating_sub(placed_by_spec[g_sp]);
                            if !consumed[g_sp] && g_rem > 0 {
                                let est_co = g_rem.min(host_sites * co.guest_protos.len());
                                total_saved_x += ((est_co as f64) * prep.pieces[g_sp].area)
                                    / (w.max(1.0) * 0.78);
                            }
                        }
                        let co_weight = if is_cotile_priority { 0.88 } else { 0.48 };
                        band_cost -= co_weight * total_saved_x;
                    }
                    let better = match &best_band {
                        None => true,
                        Some((b_cost, b_got, _, _, _, _, _)) => {
                            got > *b_got || (got == *b_got && band_cost + 0.4 < *b_cost)
                        }
                    };
                    if better {
                        let saved_sites = if n_xp == 1 && n_yp == 1 && try_indices.len() == 1 {
                            std::mem::take(&mut trial_sites)
                        } else {
                            trial_sites.clone()
                        };
                        best_band = Some((
                            band_cost,
                            got,
                            pick_idx,
                            saved_sites,
                            ux,
                            vy,
                            cell_theta,
                        ));
                    }
                }
            }
        }

        let (_, _, win_cell_idx, mut band_insts, band_ux, band_vy, band_theta) = best_band.take()?;
        let orig_full_len = band_insts.len();

        // V9 CrystalCore Full-Column Truncation:
        // Whenever a multi-column crystal band ends in a sparse trailing partial column (`< 74%` of full-column
        // occupancy, e.g. `2/3` on `set_000119` or `3/11`, `4/10` across 4 consecutive bands on `set_000968`!),
        // trim off the partial column so the crystal core stays razor-flat at 80%-89% density and route all
        // remainder pieces together into `strip_pack::pack_remainders_skyline`!
        let mut crystal_trimmed = false;
        if crystal_core_mode && !is_arc_spec[spec_idx] && band_insts.len() >= 4 {
            let b_min = band_insts
                .iter()
                .map(|x| x.aabb.min_x)
                .fold(f64::INFINITY, f64::min);
            let b_max = band_insts
                .iter()
                .map(|x| x.aabb.max_x)
                .fold(0.0_f64, f64::max);
            let col_w = band_ux.max(1.0);
            if b_max - b_min > col_w * 1.32 {
                let cut_x = b_max - col_w * 0.72;
                let tail_cnt = band_insts.iter().filter(|x| x.aabb.max_x > cut_x).count();
                let left_cnt = band_insts.len().saturating_sub(tail_cnt);
                let left_span = (cut_x - b_min).max(col_w);
                let left_cols = ((left_span / col_w).round() as usize).max(1);
                let avg_full_col = (left_cnt as f64) / (left_cols as f64);
                if tail_cnt > 0
                    && left_cnt >= 2
                    && (tail_cnt as f64) < avg_full_col * 0.74
                {
                    band_insts.retain(|x| x.aabb.max_x <= cut_x);
                    crystal_trimmed = true;
                }
            }
        }

        // Classic partial-column straggler trim + 90-deg Tail Morphing trigger (on non-CrystalCore regimes)
        let trim_all_cols = v_mod % 3 == 1 || v_mod >= 9;
        if !crystal_trimmed && (trim_stragglers || trim_all_cols) && band_insts.len() == need && need >= 5 {
            let max_r = if trim_all_cols {
                (need / 4).clamp(2, 7).min(need - 2)
            } else {
                3usize.min(need - 2)
            };
            let jump_thresh = if trim_all_cols {
                (0.42 * band_ux).max(105.0)
            } else {
                (0.52 * band_ux).max(140.0)
            };
            for r in (1..=max_r).rev() {
                let tail_x = band_insts[need - 1].aabb.max_x;
                let prev_x = band_insts[need - 1 - r].aabb.max_x;
                if tail_x - prev_x > jump_thresh
                    && (trim_all_cols
                        || tail_x > max_sheet_len - 720.0
                        || band_pos + 1 == lattice_specs.len())
                {
                    band_insts.truncate(need - r);
                    break;
                }
            }
        }

        let mut band_top_y = 0.0_f64;
        let placed_cnt = band_insts.len();
        let (mut shelf_part, mut body_part) = if prev_max_x > 50.0 {
            let mut sp = Vec::new();
            let mut bp = Vec::with_capacity(placed_cnt);
            for inst in band_insts {
                if inst.aabb.max_x <= prev_max_x + 15.0 {
                    sp.push(inst);
                } else {
                    bp.push(inst);
                }
            }
            (sp, bp)
        } else {
            (Vec::new(), band_insts)
        };

        let band_start_idx = placed.len();
        if !shelf_part.is_empty() {
            slide_band_left(
                prep,
                &mut shelf_part,
                &placed,
                &body_part,
                &mut grid,
                &mut cands,
                band_ux * 1.25,
                margin,
                safe_gap,
                deadline,
            );
            for mut inst in shelf_part {
                if placed_by_spec[spec_idx] >= full_need {
                    break;
                }
                inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                placed_by_spec[spec_idx] += 1;
                band_top_y = band_top_y.max(inst.aabb.max_y);
                let id = placed.len();
                grid.upsert(id, inst.aabb);
                placed.push(inst);
            }
        }

        slide_band_left(
            prep,
            &mut body_part,
            &placed,
            &[],
            &mut grid,
            &mut cands,
            band_ux * 1.35,
            margin,
            safe_gap,
            deadline,
        );
        if !pure_orthogonal_only && v_mod >= 4 && !placed.is_empty() {
            slide_rows_into_seam(
                prep,
                &mut body_part,
                &placed,
                band_vy,
                &mut grid,
                &mut cands,
                band_ux * 1.25,
                margin,
                safe_gap,
                deadline,
            );
        }
        let skip_final_huge_grid = (total_pieces > LATTICE_SEQ_PIECES
            || (total_pieces >= 4000 && placed.len() + body_part.len() == total_pieces && reserved_roof_specs.is_empty()))
            && band_pos + 1 == lattice_specs.len()
            && placed_by_spec[spec_idx] + body_part.len() >= full_need
            && cells[spec_idx][win_cell_idx].co_guests.is_empty()
            && (placed_cnt == full_need);
        let mut body_end_x = prev_max_x;
        if skip_final_huge_grid && placed.is_empty() {
            let keep = full_need.saturating_sub(placed_by_spec[spec_idx]).min(body_part.len());
            body_part.truncate(keep);
            for inst in &mut body_part {
                inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                placed_by_spec[spec_idx] += 1;
                band_top_y = band_top_y.max(inst.aabb.max_y);
                body_end_x = body_end_x.max(inst.aabb.max_x);
            }
            placed = body_part;
        } else {
            for mut inst in body_part {
                if placed_by_spec[spec_idx] >= full_need {
                    break;
                }
                inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                placed_by_spec[spec_idx] += 1;
                band_top_y = band_top_y.max(inst.aabb.max_y);
                body_end_x = body_end_x.max(inst.aabb.max_x);
                if !skip_final_huge_grid {
                    let id = placed.len();
                    grid.upsert(id, inst.aabb);
                }
                placed.push(inst);
            }
        }
        let band_end_idx = placed.len();

        // Stamp zero-period co-tiled guests directly into the oval voids of this committed host band!
        pour_band_co_guests(
            prep,
            &cells[spec_idx][win_cell_idx],
            band_start_idx,
            band_end_idx,
            n_sets,
            max_sheet_len,
            margin,
            safe_gap,
            &consumed,
            &mut placed_by_spec,
            &mut placed,
            &mut grid,
            &mut cands,
            deadline,
        );

        if band_top_y > 50.0 && band_top_y < y_body_hi - 25.0 {
            shelf_ys.push(band_top_y);
        }
        // Record inter-row oval centerlines so post-band tuckers also snap directly into any remaining ovals
        if band_vy >= 95.0 {
            let mut ry = margin + band_vy;
            while ry < band_top_y - 25.0 && shelf_ys.len() < 20 {
                shelf_ys.push(ry);
                ry += band_vy;
            }
        }

        // 90-deg Orthogonal Tail Morphing on trimmed remainder stragglers (skip in CrystalCore mode so remainders
        // combine across multiple specs in `pack_remainders_skyline` rather than forming solo partial caps!)
        if !crystal_core_mode
            && placed_by_spec[spec_idx] < full_need
            && orig_full_len == need
            && !is_arc_spec[spec_idx]
        {
            let rem_tail = full_need - placed_by_spec[spec_idx];
            if let Some(orth_cell) = cells[spec_idx].iter().find(|c| {
                c.comb_h <= y_body_hi - margin
                    && (c.members[0].tf.theta - band_theta).sin().abs() >= 0.65
            }) {
                let ox_orth = (body_end_x + safe_gap + 0.5).rem_euclid(orth_cell.u.x.max(1.0));
                collect_lattice_sites_in_y_window(
                    prep,
                    orth_cell,
                    ox_orth,
                    margin + 1e-5,
                    margin,
                    y_body_hi,
                    rem_tail,
                    max_sheet_len,
                    margin,
                    safe_gap,
                    &placed,
                    &mut grid,
                    &mut cands,
                    &mut trial_sites,
                    deadline,
                );
                if trial_sites.len() == rem_tail {
                    let mut cap_insts = std::mem::take(&mut trial_sites);
                    slide_band_left(
                        prep,
                        &mut cap_insts,
                        &placed,
                        &[],
                        &mut grid,
                        &mut cands,
                        orth_cell.u.x * 1.35,
                        margin,
                        safe_gap,
                        deadline,
                    );
                    let cap_end_x = layout_used_max_x(&cap_insts);
                    if cap_end_x <= body_end_x + band_ux * 0.58 {
                        for mut inst in cap_insts {
                            if placed_by_spec[spec_idx] >= full_need {
                                break;
                            }
                            inst.set_id = (placed_by_spec[spec_idx] / q.max(1)) + 1;
                            placed_by_spec[spec_idx] += 1;
                            let id = placed.len();
                            grid.upsert(id, inst.aabb);
                            placed.push(inst);
                        }
                    }
                }
            }
        }
    }

    // Pour Pre-Reserved Continuous Roof-Corridor Ribbons across `[margin, max_sheet_len] x [y_body_hi + safe_gap, w - margin]`
    if !reserved_roof_specs.is_empty() {
        reserved_roof_specs
            .sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));
        let roof_lo = (y_body_hi + safe_gap).min(w - margin - 2.0);
        if roof_lo < w - margin - 8.0 {
            shelf_ys.push(roof_lo);
        }
        let mut roof_cursor_x = margin;
        for &r_spec in &reserved_roof_specs {
            let q_r = prep.problem.pieces[r_spec].quantity;
            let full_r = n_sets * q_r;
            if placed_by_spec[r_spec] >= full_r {
                consumed[r_spec] = true;
                continue;
            }
            if let Some((rc_idx, _)) = roof_cell_idx[r_spec] {
                let rcell = &cells[r_spec][rc_idx];
                let rem_r = full_r - placed_by_spec[r_spec];
                let ox_r = if roof_cursor_x > 1.0 {
                    (roof_cursor_x + safe_gap + 0.5).rem_euclid(rcell.u.x.max(1.0))
                } else {
                    margin
                };
                let oy_r = (w - margin - 1e-5 - rcell.comb_h).max(roof_lo + 1e-5);
                collect_lattice_sites_in_y_window(
                    prep,
                    rcell,
                    ox_r,
                    oy_r,
                    (roof_lo - 40.0).max(margin),
                    w - margin,
                    rem_r,
                    max_sheet_len,
                    margin,
                    safe_gap,
                    &placed,
                    &mut grid,
                    &mut cands,
                    &mut trial_sites,
                    deadline,
                );
                if !trial_sites.is_empty() {
                    let mut ribbon = std::mem::take(&mut trial_sites);
                    slide_band_left(
                        prep,
                        &mut ribbon,
                        &placed,
                        &[],
                        &mut grid,
                        &mut cands,
                        rcell.u.x * 1.25,
                        margin,
                        safe_gap,
                        deadline,
                    );
                    for mut inst in ribbon {
                        if placed_by_spec[r_spec] >= full_r {
                            break;
                        }
                        roof_cursor_x = roof_cursor_x.max(inst.aabb.max_x);
                        inst.set_id = (placed_by_spec[r_spec] / q_r.max(1)) + 1;
                        placed_by_spec[r_spec] += 1;
                        let id = placed.len();
                        grid.upsert(id, inst.aabb);
                        placed.push(inst);
                    }
                }
            }
            consumed[r_spec] = true;
        }
    }

    // Primary V9 Completion on CrystalCore regimes: pack all deferred/truncated major & medium panels,
    // curved-arc stacks, and chiral PeerPairs together via Continuous Exact-Contour Skyline BLF,
    // leaving small filler buttons (`< 7,500 mm^2`) for the ultra-fast leftmost tucker right below!
    if crystal_core_mode
        && placed.len() < total_pieces
        && abort_flag.is_none_or(|f| !f.load(Ordering::Relaxed))
        && Instant::now() < deadline
    {
        if !crate::solver::strip_pack::pack_remainders_skyline(
            prep,
            cells,
            n_sets,
            max_sheet_len,
            safe_gap,
            &mut placed_by_spec,
            &mut placed,
            &mut grid,
            v_mod,
            !ext,
            deadline,
        ) {
            return None;
        }
    }

    // Fast single-piece leftmost tucker for remaining small buttons/tabs (and classic full-band regimes)
    let mut deferred_items: Vec<(usize, usize)> = Vec::new();
    for sp in 0..prep.pieces.len() {
        let q = prep.problem.pieces[sp].quantity;
        if q == 0 {
            continue;
        }
        let full_need = n_sets * q;
        for copy_idx in placed_by_spec[sp]..full_need {
            deferred_items.push((sp, (copy_idx / q) + 1));
        }
    }
    deferred_items.sort_by(|a, b| {
        prep.pieces[b.0]
            .area
            .total_cmp(&prep.pieces[a.0].area)
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut tuck_protos: Vec<Option<Vec<PlacedInstance>>> = vec![None; prep.pieces.len()];
    let mut nfp_intervals: Vec<(f64, f64)> = Vec::with_capacity(64);
    let use_nfp_tucker = ext && prep.problem.constraints.defect_zones.is_empty();

    for (k_idx, (spec_idx, set_id)) in deferred_items.into_iter().enumerate() {
        if (k_idx & 3) == 0
            && (Instant::now() >= deadline
                || abort_flag.is_some_and(|f| f.load(Ordering::Relaxed)))
        {
            return None;
        }
        let protos = tuck_protos[spec_idx]
            .get_or_insert_with(|| build_tuck_protos_for_spec(prep, spec_idx, max_sheet_len));
        // Always scan from `x = 0.0` (eliminating the monotonic `start_x0_by_spec` lockout that skipped left ovals!)
        let inst = if use_nfp_tucker {
            tuck_piece_leftmost_nfp(
                prep,
                protos,
                set_id,
                0.0,
                max_sheet_len,
                &shelf_ys,
                &placed,
                &mut grid,
                &mut cands,
                &mut nfp_intervals,
            )?
        } else {
            tuck_piece_leftmost(
                prep,
                protos,
                set_id,
                0.0,
                max_sheet_len,
                &shelf_ys,
                &placed,
                &mut grid,
                &mut cands,
            )?
        };
        if !instance_inside_sheet_len(&inst, prep, max_sheet_len, margin, safe_gap) {
            return None;
        }
        let id = placed.len();
        grid.upsert(id, inst.aabb);
        placed.push(inst);
    }

    if placed.len() == total_pieces {
        if (max_sheet_len - prep.problem.length).abs() <= 1e-6
            && !placed.iter().all(|i| instance_inside_sheet(i, prep, margin))
        {
            return None;
        }
        Some(placed)
    } else {
        None
    }
}

fn try_variants_for_n(
    prep: &PreparedProblem,
    cells: &LatticeCellSets,
    n_sets: usize,
    num_variants: usize,
    deadline: Instant,
) -> Option<Vec<PlacedInstance>> {
    if Instant::now() >= deadline {
        return None;
    }
    let sheet_l = prep.problem.length;
    let found = AtomicBool::new(false);
    let abort_ref = if prep.scale.norm_pieces(n_sets * prep.pieces_per_set) > 700.0 {
        Some(&found)
    } else {
        None
    };

    // V11: V9 10-probe portfolio (`PROBES_10`) and V9 full set `0..22`; V10 extended variants are appended
    // only on small instances (`<= 650` normalized pieces) where their extra cost cannot starve the V9 search.
    const PROBES_10: [usize; 10] = [0, 1, 4, 6, 8, 11, 12, 15, 17, 21];
    const EXT_PROBES: [usize; 3] = [22, 24, 25];
    let with_ext =
        prep.scale.norm_pieces(n_sets * prep.pieces_per_set) <= 650.0 && cells.has_extended();
    let mut variant_list: Vec<usize> = if num_variants == PROBES_10.len() {
        PROBES_10.to_vec()
    } else {
        (0..num_variants.min(FIRST_EXT_VARIANT)).collect()
    };
    if with_ext {
        if num_variants == PROBES_10.len() {
            variant_list.extend_from_slice(&EXT_PROBES);
        } else {
            variant_list.extend(FIRST_EXT_VARIANT..num_variants.max(FIRST_EXT_VARIANT));
        }
    }

    let pack = |v: usize| {
        let res = pack_lattice_for_n(prep, cells, n_sets, sheet_l, v, abort_ref, deadline);
        if res.is_some() {
            found.store(true, Ordering::Relaxed);
        }
        res.map(|lay| (v, lay))
    };
    let cands: Vec<(usize, Vec<PlacedInstance>)> = if n_sets * prep.pieces_per_set > LATTICE_SEQ_PIECES {
        // Huge probe: one layout in memory at a time; first fit wins.
        variant_list.into_iter().find_map(pack).into_iter().collect()
    } else {
        variant_list.into_par_iter().filter_map(pack).collect()
    };

    let n_fit = cands.len();
    let best = cands.into_iter().min_by(|(va, a), (vb, b)| {
        layout_used_max_x(a)
            .total_cmp(&layout_used_max_x(b))
            .then_with(|| va.cmp(vb))
    });
    if crate::cde::trace_enabled() {
        if let Some((v, _)) = &best {
            eprintln!("[trace] s1c_var n={} var={} with_ext={} fits={}", n_sets, v, with_ext, n_fit);
        }
    }
    best.map(|(_, lay)| lay)
}

/// Largest instance count one Stage 1C lattice probe may pack.
pub const LATTICE_MAX_PIECES: usize = 1_000_000;
/// Above this instance count lattice variants run one at a time (peak memory ~1 layout instead of ~threads).
pub const LATTICE_SEQ_PIECES: usize = 100_000;

/// Searches for the highest valid `n` (with minimum `used_max_x`) across V8's 16 orthogonalized lattice regimes.
pub fn solve_from_cells(
    prep: &PreparedProblem,
    cells: &LatticeCellSets,
    deadline: Instant,
) -> Vec<PlacedInstance> {
    if prep.n_max_strict == 0
        || cells.is_empty()
        || cells.iter().all(|c| c.is_empty())
        || Instant::now() >= deadline
    {
        return Vec::new();
    }

    let set_area = prep.problem.set_area().max(1.0);
    let mut weighted_inv = 0.0_f64;
    let mut covered_area = 0.0_f64;
    for (s, pp) in prep.pieces.iter().enumerate() {
        if let Some(c0) = cells[s].first() {
            let a = pp.area * (prep.problem.pieces[s].quantity as f64);
            weighted_inv += a / c0.strip_density.max(0.04);
            covered_area += a;
        }
    }
    let est_dens = if weighted_inv > 1e-6 {
        (covered_area / weighted_inv).clamp(0.04, 0.94)
    } else {
        0.68
    };
    // Memory/time guard for micro pieces (10^5..10^6 per sheet): every probe packs `n * pieces_per_set`
    // instances in parallel per variant, so cap the searched `n` (no train/holdout test comes near the cap).
    let n_cap = (LATTICE_MAX_PIECES / prep.pieces_per_set.max(1)).clamp(1, prep.n_max_strict);
    let n_est = (((prep.problem.sheet_area() * est_dens * 0.94) / set_area).floor() as usize)
        .clamp(1, n_cap);

    let sheet_l = prep.problem.length;
    let probe_vars = 10usize;
    let full_vars = NUM_LATTICE_VARIANTS;
    let mut best_n = 0usize;
    let mut best_layout = Vec::new();

    if let Some(lay) = try_variants_for_n(prep, cells, n_est, probe_vars, deadline) {
        let ux = layout_used_max_x(&lay);
        best_n = n_est;
        best_layout = lay;
        let mut lo = n_est + 1;
        // `max(lo).min(cap)`, not `clamp(lo, cap)`: clamp panics when `n_est` already sits at the cap.
        let mut hi = (((n_est as f64) * (sheet_l * 1.055) / ux.max(100.0)).ceil() as usize)
            .max(lo)
            .min(n_cap);
        while lo <= hi && Instant::now() < deadline {
            let mid = lo + (hi - lo) / 2;
            if let Some(higher) = try_variants_for_n(prep, cells, mid, probe_vars, deadline) {
                best_n = mid;
                best_layout = higher;
                lo = mid + 1;
                if mid == hi && hi < n_cap {
                    hi = (hi + 2).min(n_cap);
                }
            } else {
                hi = mid - 1;
            }
        }
    } else {
        let mut lo = 1usize;
        let mut hi = n_est.saturating_sub(1);
        while lo <= hi && Instant::now() < deadline {
            let mid = lo + (hi - lo) / 2;
            if let Some(lay) = try_variants_for_n(prep, cells, mid, probe_vars, deadline) {
                best_n = mid;
                best_layout = lay;
                lo = mid + 1;
            } else {
                if mid == 0 {
                    break;
                }
                hi = mid - 1;
            }
        }
    }

    if best_n > 0 && Instant::now() < deadline {
        while best_n < n_cap && Instant::now() < deadline {
            if let Some(higher) = try_variants_for_n(prep, cells, best_n + 1, full_vars, deadline) {
                best_n += 1;
                best_layout = higher;
                continue;
            }
            if (best_n + 1) * prep.pieces_per_set <= LATTICE_SEQ_PIECES
                && Instant::now() + Duration::from_millis(420) < deadline
            {
                let probe_dl = (Instant::now() + Duration::from_millis(220)).min(deadline);
                let near_cand = [0usize, 1, 3, 4, 8, 9, 11, 12, 13, 15]
                    .into_par_iter()
                    .filter_map(|v| {
                        let insts = pack_lattice_for_n(
                            prep,
                            cells,
                            best_n + 1,
                            sheet_l + 36.0,
                            v,
                            None,
                            probe_dl,
                        )?;
                        let mx = layout_used_max_x(&insts);
                        if mx.is_finite() && mx <= sheet_l + 36.0 {
                            Some((mx, insts))
                        } else {
                            None
                        }
                    })
                    .min_by(|a, b| crate::geom::cmp_f64_asc(a.0, b.0));
                if let Some((_, cand)) = near_cand {
                    if let Some((rep_insts, _)) = crate::solver::sparrow::repair_near_valid_layout(
                        prep,
                        &cand,
                        best_n + 1,
                        Duration::from_millis(350),
                        deadline,
                    ) {
                        best_n += 1;
                        best_layout = rep_insts;
                        continue;
                    }
                }
            }
            break;
        }
        if Instant::now() < deadline {
            if let Some(tighter) = try_variants_for_n(prep, cells, best_n, full_vars, deadline) {
                if best_layout.is_empty()
                    || layout_used_max_x(&tighter) < layout_used_max_x(&best_layout)
                {
                    best_layout = tighter;
                }
            }
        }
    }

    best_layout
}

/// W5 Mandatory Pure-Orthogonal Safety Branch:
/// Evaluates only zero-shear flat-orthogonal `0°/90°` MBR variants (`[1, 3, 13, 22]`) at `floor_n` and `floor_n + 1..`
/// so diagonal tilt/shear can never regress against clean orthogonal V6-style layouts.
pub fn solve_pure_orthogonal_floor(
    prep: &PreparedProblem,
    cells: &LatticeCellSets,
    floor_n: usize,
    deadline: Instant,
) -> Option<Vec<PlacedInstance>> {
    if prep.n_max_strict == 0 || cells.is_empty() || Instant::now() >= deadline {
        return None;
    }
    const ORTH_VARS: [usize; 4] = [1, 3, 13, 22];
    let sheet_l = prep.problem.length;
    let eval_orth = |n_try: usize, dl: Instant| -> Option<Vec<PlacedInstance>> {
        if n_try == 0 || n_try > prep.n_max_strict || Instant::now() >= dl {
            return None;
        }
        ORTH_VARS
            .into_par_iter()
            .filter_map(|v| pack_lattice_for_n(prep, cells, n_try, sheet_l, v, None, dl))
            .min_by(|a, b| layout_used_max_x(a).total_cmp(&layout_used_max_x(b)))
    };

    let mut cur_n = floor_n.max(1).min(prep.n_max_strict);
    let mut best = eval_orth(cur_n, deadline);
    while cur_n < prep.n_max_strict && Instant::now() < deadline {
        if let Some(higher) = eval_orth(cur_n + 1, deadline) {
            cur_n += 1;
            best = Some(higher);
        } else {
            break;
        }
    }
    best
}

/// Combined Stage 1C entry point (backwards-compatible wrapper over `compute_all_lattice_cells` + `solve_from_cells`).
pub fn build_and_solve_lattice(
    prep: &PreparedProblem,
    deadline: Instant,
) -> (LatticeCellSets, Vec<PlacedInstance>) {
    let now = Instant::now();
    if prep.n_max_strict == 0 || now >= deadline {
        return (LatticeCellSets::default(), Vec::new());
    }
    let max_copies = prep
        .problem
        .pieces
        .iter()
        .map(|p| p.quantity * prep.n_max_strict)
        .max()
        .unwrap_or(0);
    if max_copies < 3 {
        return (LatticeCellSets::default(), Vec::new());
    }

    let rem = deadline.saturating_duration_since(now);
    let cell_deadline = (now + Duration::from_secs_f64((rem.as_secs_f64() * 0.42).clamp(0.10, 4.50)))
        .min(deadline);
    let cells = compute_all_lattice_cells(prep, cell_deadline);
    let best_layout = solve_from_cells(prep, &cells, deadline);
    (cells, best_layout)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem_str;
    use crate::solver::{exact_instances_dist, instances_to_solution, STAGE1_SAFE_GAP};
    use crate::verifier::verify_solution;

    #[test]
    fn rectangle_lattice_cell_matches_theoretical_gap_period() {
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [{"id": "R", "quantity": 4, "vertices": [[0,0],[100,0],[100,50],[0,50]]}]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob);
        let cells = best_cells_for_spec(&prep, 0, 4, Instant::now() + Duration::from_secs(2));
        assert!(!cells.is_empty());
        let best_bulk = cells
            .iter()
            .filter(|c| c.bulk_density.is_finite())
            .max_by(|a, b| crate::geom::cmp_f64_asc(a.bulk_density, b.bulk_density))
            .unwrap();
        let expected_dens = (100.0 * 50.0) / (101.001 * 51.001);
        assert!(
            (best_bulk.bulk_density - expected_dens).abs() < 4e-3,
            "got bulk_density={}, expected ~{}",
            best_bulk.bulk_density,
            expected_dens
        );
    }

    #[test]
    fn concave_l_and_trapezoid_cells_satisfy_5x5_window_clearance_and_180_gain() {
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "L", "quantity": 4, "vertices": [[0,0],[160,0],[160,55],[55,55],[55,150],[0,150]]},
                {"id": "T", "quantity": 4, "vertices": [[0,0],[220,0],[160,120],[40,120]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob);
        for spec_idx in 0..2 {
            let cells =
                best_cells_for_spec(&prep, spec_idx, 5, Instant::now() + Duration::from_secs(2));
            assert!(!cells.is_empty());
            for c in &cells {
                for j in -2..=2isize {
                    for i in -2..=2isize {
                        let d = c.u * (i as f64) + c.v * (j as f64);
                        for (ma_idx, ma) in c.members.iter().enumerate() {
                            for (mb_idx, mb) in c.members.iter().enumerate() {
                                if i == 0 && j == 0 && ma_idx == mb_idx {
                                    continue;
                                }
                                let tb = translate_instance(mb, 0, d);
                                let dist = exact_instances_dist(ma, &tb, &prep);
                                assert!(
                                    dist >= STAGE1_SAFE_GAP - 1e-4,
                                    "spec {} neighbor ({},{}) pair ({},{}) dist {} < 1.001",
                                    spec_idx,
                                    i,
                                    j,
                                    ma_idx,
                                    mb_idx,
                                    dist
                                );
                            }
                        }
                    }
                }
            }
            if spec_idx == 1 {
                // Tapered trapezoid double-lattice (2 members) beats single-piece AABB density (15600 / (221*121) = 0.583)
                let max_dens = cells
                    .iter()
                    .map(|c| c.bulk_density)
                    .fold(0.0_f64, f64::max);
                assert!(max_dens > 0.80, "trapezoid double-lattice density {} <= 0.80", max_dens);
            }
        }
    }

    #[test]
    fn solve_lattice_bands_produces_100_percent_verified_complete_sets() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train")
            .join("set_000000.json");
        let raw = std::fs::read_to_string(&path).unwrap();
        let prob = read_problem_str(&raw).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let (_cells, insts) =
            build_and_solve_lattice(&prep, Instant::now() + Duration::from_secs(12));
        assert!(!insts.is_empty());
        let sol = instances_to_solution(&prep, &insts);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid, "verifier errors: {:?}", rep.errors);
        assert!(rep.n >= 20, "expected >= 20 valid sets on set_000000, got {}", rep.n);
    }

    #[test]
    fn solve_lattice_bands_set_000020_produces_valid_33_sets() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train")
            .join("set_000020.json");
        if !path.exists() {
            return;
        }
        let raw = std::fs::read_to_string(&path).unwrap();
        let prob = read_problem_str(&raw).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        // Own rayon pool so a neighbour test cannot starve this time-bounded search (shared global pool).
        let pool = rayon::ThreadPoolBuilder::new().num_threads(4).build().unwrap();
        let (_cells, insts) =
            pool.install(|| build_and_solve_lattice(&prep, Instant::now() + Duration::from_secs(12)));
        assert!(!insts.is_empty());
        let sol = instances_to_solution(&prep, &insts);
        let rep = verify_solution(&prob, &sol);
        assert!(
            rep.valid,
            "stage1c lattice on set_000020 must have zero gap violations, errors: {:?}",
            rep.errors
        );
        assert!(
            rep.n >= 33,
            "expected >= 33 valid sets on set_000020 from Stage 1C lattice, got {}",
            rep.n
        );
    }

    #[test]
    fn slide_band_left_respects_extra_obs_preventing_shelf_body_collision() {
        // Synthetic regression for shelf_part sliding left into body_part:
        // body piece spans x=[300, 620], y=[100, 200]; shelf piece sits to its right in x=[450, 560], y=[100, 200]
        // (no — disjoint at s=0: body is x=[300, 440], y=[100, 200] + a long arm reaching x=620,
        //  while shelf is x=[442, 542], y=[100, 200] so shelf.max_x < body.max_x!).
        // Sliding shelf_part left without checking body_part as extra_obs would crash shelf into body!
        let json = r#"{
            "L": 2000, "W": 800,
            "pieces": [
                {"id": "L_BODY", "quantity": 1, "vertices": [[0,0],[320,0],[320,40],[140,40],[140,140],[0,140]]},
                {"id": "SHELF", "quantity": 1, "vertices": [[0,0],[100,0],[100,80],[0,80]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let safe_gap = STAGE1_SAFE_GAP;
        let margin = 1e-4;

        let body_inst = build_instance(&prep, 0, 1, RigidTransform::new(0.0, 300.0, 100.0));
        // Placed right inside the L_BODY notch at x=[442, 542], y=[142, 222]: clear at s=0, max_x=542 < body.max_x=620
        let shelf_inst = build_instance(&prep, 1, 1, RigidTransform::new(0.0, 442.0, 142.0));
        assert!(
            !instances_violate_gap(&body_inst, &shelf_inst, &prep, safe_gap),
            "initial placement must be valid"
        );

        let mut shelf_part = vec![shelf_inst];
        let body_part = vec![body_inst];
        let placed: Vec<PlacedInstance> = Vec::new();
        let mut grid = SpatialIndex::new(2200.0, 800.0, 120.0, 8);
        let mut cands = Vec::new();

        slide_band_left(
            &prep,
            &mut shelf_part,
            &placed,
            &body_part,
            &mut grid,
            &mut cands,
            300.0,
            margin,
            safe_gap,
            Instant::now() + Duration::from_secs(2),
        );

        let dist = exact_instances_dist(&shelf_part[0], &body_part[0], &prep);
        assert!(
            dist >= safe_gap - 1e-4,
            "shelf_part slid into body_part! dist={dist:.6} < {safe_gap}"
        );
    }

    #[test]
    fn slide_band_left_respects_defect_zones_when_placed_is_empty() {
        let json = r#"{
            "L": 2000, "W": 800,
            "pieces": [
                {"id": "R", "quantity": 1, "vertices": [[0,0],[100,0],[100,100],[0,100]]}
            ]
        }"#;
        let mut prob = read_problem_str(json).unwrap();
        // Defect zone blocking x=[50, 150], y=[0, 400]
        prob.constraints.defect_zones.push(vec![
            Vec2::new(50.0, 0.0),
            Vec2::new(150.0, 0.0),
            Vec2::new(150.0, 400.0),
            Vec2::new(50.0, 400.0),
        ]);
        let prep = PreparedProblem::new(prob);
        let safe_gap = STAGE1_SAFE_GAP;
        let margin = 1e-4;

        // First band starts safely to the right of the defect zone at x=[260, 360], y=[100, 200]
        let inst = build_instance(&prep, 0, 1, RigidTransform::new(0.0, 260.0, 100.0));
        let mut band = vec![inst];
        let placed: Vec<PlacedInstance> = Vec::new();
        let mut grid = SpatialIndex::new(2200.0, 800.0, 120.0, 8);
        let mut cands = Vec::new();

        slide_band_left(
            &prep,
            &mut band,
            &placed,
            &[],
            &mut grid,
            &mut cands,
            300.0,
            margin,
            safe_gap,
            Instant::now() + Duration::from_secs(2),
        );

        let d_dz = polygon_polygon_dist(&band[0].world_poly, &prep.problem.constraints.defect_zones[0]);
        assert!(
            d_dz >= safe_gap - 1e-4,
            "first band slid into defect zone! dist={d_dz:.6} < {safe_gap}"
        );
        assert!(
            band[0].aabb.min_x >= 150.0 + safe_gap - 1e-3 && band[0].aabb.min_x < 160.0,
            "expected band to stop near x=151.001, got min_x={:.4}",
            band[0].aabb.min_x
        );
    }

    #[test]
    fn dual_lane_horizontal_split_closes_lateral_waste_strip() {
        // Piece A (450 x 225): solo 6 rows = 1350 mm (150 mm waste strip)
        // Piece B (450 x 175): solo 8 rows = 1400 mm (100 mm waste strip)
        // Dual lane: 5 rows of A (1129 mm) + 2 rows of B (351 mm) = 1481 mm (~98.7% width fill!)
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "A", "quantity": 5, "vertices": [[0,0],[450,0],[450,225],[0,225]]},
                {"id": "B", "quantity": 2, "vertices": [[0,0],[450,0],[450,175],[0,175]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let dl = Instant::now() + Duration::from_secs(5);
        let cells = compute_all_lattice_cells(&prep, dl);
        assert!(!cells[0].is_empty() && !cells[1].is_empty());
        let split = find_best_horizontal_lane_split(&cells[0], &cells[1], 1500.0, 1e-4, 1.001, 0);
        assert!(split.is_some(), "expected complementary dual-lane W-split");
        let packed = pack_lattice_for_n(&prep, &cells, 12, 6000.0, 8, None, dl)
            .expect("variant 8 dual-lane should pack 12 sets cleanly");
        let sol = instances_to_solution(&prep, &packed);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.n == 12, "errors: {:?}", rep.errors);
    }

    #[test]
    fn curved_arc_locks_unidirectional_nested_lattice_and_packs_at_tail() {
        // Curved waistband arc: ~380 mm chord, ~32 mm thickness, ~75 mm bow -> solidity < 0.72, aspect > 3.5
        // Unidirectional `(((((((` nesting must keep 1-member cells with tight step (~34-42 mm, NOT ~75+ mm)!
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "BODY", "quantity": 2, "vertices": [[0,0],[420,0],[420,240],[0,240]]},
                {"id": "ARC", "quantity": 4, "vertices": [
                    [0,0],[95,48],[190,68],[285,48],[380,0],
                    [365,-28],[280,14],[190,34],[100,14],[15,-28]
                ]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        assert!(
            detect_curved_arc_chord(&prep, 1).is_some(),
            "ARC should be detected as a curved arc"
        );
        let dl = Instant::now() + Duration::from_secs(5);
        let cells = compute_all_lattice_cells(&prep, dl);
        assert!(!cells[1].is_empty());
        // All cells for ARC must be 1-member unidirectional (never 180-deg hollow `()` pair)
        assert!(cells[1].iter().all(|c| c.members.len() == 1));
        // Must find tight step <= 48 mm (either u.x <= 48 for `(((((((` or v.y <= 48 for stacked `C`)
        let min_step = cells[1]
            .iter()
            .map(|c| c.u.x.min(c.v.y))
            .fold(f64::INFINITY, f64::min);
        assert!(
            min_step < 48.0,
            "expected tight unidirectional arc nesting step < 48 mm, got {min_step:.2}"
        );
        let packed = pack_lattice_for_n(&prep, &cells, 12, 6000.0, 0, None, dl)
            .expect("should pack 12 sets with ARC pure block at tail");
        let sol = instances_to_solution(&prep, &packed);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.n == 12, "errors: {:?}", rep.errors);
    }

    #[test]
    fn extended_arc_selection_puts_both_modes_in_first_two_slots() {
        // C2 (P2-S0): extended selection must expose the best row cell AND best stacked cell at `[0..2]`.
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "BODY", "quantity": 2, "vertices": [[0,0],[420,0],[420,240],[0,240]]},
                {"id": "ARC", "quantity": 4, "vertices": [
                    [0,0],[95,48],[190,68],[285,48],[380,0],
                    [365,-28],[280,14],[190,34],[100,14],[15,-28]
                ]}
            ]
        }"#;
        let prep = PreparedProblem::new(read_problem_str(json).unwrap());
        let dl = Instant::now() + Duration::from_secs(5);
        let sels = [CellSelection { k: 8, extended: false }, CellSelection { k: 10, extended: true }];
        let out = best_cells_for_spec_multi(&prep, 1, &sels, dl);
        let ext = &out[1];
        let modes = |cs: &[LatticeCell]| -> (bool, bool) {
            (cs.iter().any(|c| c.u.y.abs() <= 1e-9), cs.iter().any(|c| c.u.y.abs() > 1e-9))
        };
        assert!(modes(ext) == (true, true), "pool must hold both arc modes for this test");
        assert_eq!(modes(&ext[..2]), (true, true), "both modes must sit in extended[0..2]");
    }

    #[test]
    fn slide_rows_into_seam_nests_independent_rows_into_staircase_pockets() {
        let json = r#"{
            "L": 2000, "W": 800,
            "pieces": [
                {"id": "R", "quantity": 2, "vertices": [[0,0],[200,0],[200,140],[0,140]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob);
        let safe_gap = STAGE1_SAFE_GAP;
        let margin = 1e-4;

        // Placed staircase: bottom row reaches x=420, top row only reaches x=210
        let p_bot = build_instance(&prep, 0, 1, RigidTransform::new(0.0, 220.0, 10.0));
        let p_top = build_instance(&prep, 0, 1, RigidTransform::new(0.0, 10.0, 200.0));
        let placed = vec![p_bot, p_top];
        let mut grid = SpatialIndex::new(2200.0, 800.0, 120.0, 8);
        for (i, inst) in placed.iter().enumerate() {
            grid.upsert(i, inst.aabb);
        }
        let mut cands = Vec::new();

        // New band starts aligned at x=425 on both rows
        let mut band = vec![
            build_instance(&prep, 0, 2, RigidTransform::new(0.0, 425.0, 10.0)),
            build_instance(&prep, 0, 2, RigidTransform::new(0.0, 425.0, 200.0)),
        ];
        slide_rows_into_seam(
            &prep,
            &mut band,
            &placed,
            190.0,
            &mut grid,
            &mut cands,
            250.0,
            margin,
            safe_gap,
            Instant::now() + Duration::from_secs(2),
        );

        // Bottom row stays >= 421.001, while top row slides deep left into the x=211.001 pocket!
        assert!(band[0].aabb.min_x >= 420.0 + safe_gap - 1e-3);
        assert!(
            band[1].aabb.min_x < 230.0 && band[1].aabb.min_x >= 210.0 + safe_gap - 1e-3,
            "expected top row to nest into staircase pocket (~211 mm), got {:.3}",
            band[1].aabb.min_x
        );
        assert!(exact_instances_dist(&band[0], &band[1], &prep) >= safe_gap - 1e-4);
    }

    #[test]
    fn co_tiling_embeds_guest_in_inter_row_oval_with_zero_period_growth() {
        // Realistic flat-waisted hourglass panel (440 x 220 flared ends, 220 mm wide x 55 mm deep waist bay ->
        // 110 mm tall x 220+ mm wide inter-row oval!) paired with a 220 x 34 mm strip (`q_host = 2, q_guest = 1`).
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "HOURGLASS", "quantity": 2, "vertices": [
                    [0,0],[40,0],[110,55],[330,55],[400,0],[440,0],
                    [440,220],[400,220],[330,165],[110,165],[40,220],[0,220]
                ]},
                {"id": "STRIP", "quantity": 1, "vertices": [[0,0],[220,0],[220,34],[0,34]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let dl = Instant::now() + Duration::from_secs(5);
        let cells = compute_all_lattice_cells(&prep, dl);
        assert!(
            cells[0]
                .iter()
                .any(|c| c.co_guests.iter().any(|g| g.guest_spec == 1)),
            "expected HOURGLASS cell to discover zero-period CoTileSlot for STRIP"
        );

        // Solo 8 sets of HOURGLASS (16 copies, 6 rows/col -> 3 cols * ~441 mm = ~1325 mm):
        // With zero-period co-tiling, all 8 STRIP copies sit inside the inter-row ovals for 0 extra band length!
        let packed = pack_lattice_for_n(&prep, &cells, 8, 6000.0, 15, None, dl)
            .expect("co-tiled variant 15 must pack 8 sets");
        let sol = instances_to_solution(&prep, &packed);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.n == 8, "verifier errors: {:?}", rep.errors);
        let max_x = layout_used_max_x(&packed);
        assert!(
            max_x < 1380.0,
            "expected STRIP copies absorbed inside HOURGLASS ovals (< 1380 mm), got max_x={max_x:.1}"
        );
    }

    #[test]
    fn orthogonal_mbr_cells_preserved_against_row_cliff_crowding() {
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "PANEL", "quantity": 3, "vertices": [
                    [0,0],[485,8],[478,218],[12,212]
                ]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob);
        let cells = best_cells_for_spec(&prep, 0, 8, Instant::now() + Duration::from_secs(4));
        assert!(cells.len() >= 4);
        let top4 = &cells[..4];
        let has_horiz_flat = top4
            .iter()
            .any(|c| c.is_flat_orthogonal() && c.comb_w > c.comb_h);
        let has_vert_flat = top4
            .iter()
            .any(|c| c.is_flat_orthogonal() && c.comb_h > c.comb_w);
        assert!(
            has_horiz_flat && has_vert_flat,
            "expected both horizontal and vertical flat-seam MBR cells in top-4 slots"
        );
    }

    #[test]
    fn exact_finite_band_penalizes_alternating_uy_column_clipping() {
        // Atomic 468 x 329 cluster (`vy = 330.5`): Col 0 (`y = 0`) fits 4 clusters (`0..1320.5 <= 1500`),
        // whereas `u.y = +269.1 mm` shifts Col 1 to `y = 269.1`, clipping the 4th cluster (`1260.6 + 329 = 1589.6 > 1500`)
        // down to 3 clusters (4, 3, 4, 3 = 14 in 4 cols -> requires 5 cols for 16 clusters!).
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "P", "quantity": 4, "vertices": [[0,0],[468,0],[468,329],[0,329]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob);
        let m0 = build_instance(&prep, 0, 0, RigidTransform::new(0.0, 0.0, 0.0));
        let flat_cell = LatticeCell {
            spec_idx: 0,
            members: vec![m0],
            comb_w: 468.0,
            comb_h: 329.0,
            u: Vec2::new(469.5, 0.0),
            v: Vec2::new(0.0, 330.5),
            bulk_density: (468.0 * 329.0) / (469.5 * 330.5),
            strip_density: 0.88,
            top_shelf_h: 178.0,
            co_guests: Vec::new(),
        };
        let sheared_uy_cell = LatticeCell {
            u: Vec2::new(462.5, 165.0),
            ..flat_cell.clone()
        };
        let (x_flat, d_flat, _) = simulate_exact_finite_band(&flat_cell, 16, 1e-4, 1500.0 - 1e-4);
        let (x_shear, d_shear, _) =
            simulate_exact_finite_band(&sheared_uy_cell, 16, 1e-4, 1500.0 - 1e-4);
        assert!(
            x_flat + 300.0 < x_shear && d_flat > d_shear + 0.08,
            "flat 4-col span ({x_flat:.1}, dens={d_flat:.3}) must beat uy-clipped 5-col span ({x_shear:.1}, dens={d_shear:.3})"
        );
    }

    #[test]
    fn self_orthogonal_roof_cap_shrinks_upright_band_x_span() {
        // 505 x 190 panel (`W / hi = 2.97`): solo upright fits 2 rows (1010/1500 -> 16 cols = 3064 mm),
        // solo horizontal fits 7 rows (1339/1500 -> 5 cols = 2532 mm), whereas 2 upright rows + 2 horizontal
        // roof-cap rows (1395/1500 = 93% height fill!) packs all 32 copies in ~2300 mm!
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "SLEEVE", "quantity": 4, "vertices": [[0,0],[505,0],[505,190],[0,190]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let dl = Instant::now() + Duration::from_secs(4);
        let cells = compute_all_lattice_cells(&prep, dl);
        assert!(
            find_self_orthogonal_lane_split(&cells[0], 32, 1e-4, 1500.0 - 1e-4, 1.001, false, 20.0)
                .is_some(),
            "must discover 2-upright + 2-horizontal self-orthogonal split for 505x190 panel"
        );
        let packed = pack_lattice_for_n(&prep, &cells, 8, 6000.0, 17, None, dl)
            .expect("variant 17 must pack 8 sets with self-orthogonal roof cap");
        let sol = instances_to_solution(&prep, &packed);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.n == 8, "errs={:?}", rep.errors);
        let mx = layout_used_max_x(&packed);
        assert!(
            mx < 2360.0,
            "expected self-orthogonal cap X-span < 2360 mm (vs 2532 mm solo), got {mx:.1}"
        );
    }

    #[test]
    fn v10_generalizes_arbitrary_sheet_dims_with_circles_and_elastic_cotiling() {
        // Non-6000x1500 sheet (4200 x 1150) with concave hourglass host, slender strip co-guest, and integer circle
        let json = r#"{
            "L": 4200, "W": 1150,
            "pieces": [
                {"id": "HG", "quantity": 2, "vertices": [
                    [0,0],[90,0],[190,48],[290,0],[380,0],
                    [380,170],[290,170],[190,122],[90,170],[0,170]
                ]},
                {"id": "BAR", "quantity": 2, "vertices": [[0,0],[170,0],[170,32],[0,32]]},
                {"id": "BTN", "quantity": 3, "radius": 18}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let dl = Instant::now() + Duration::from_secs(4);
        let cells = compute_all_lattice_cells(&prep, dl);
        assert!(
            cells[0].iter().any(|c| !c.co_guests.is_empty()),
            "expected elastic/zero-period co-tiling to embed guest inside hourglass oval"
        );
        let packed = solve_from_cells(&prep, &cells, dl);
        assert!(!packed.is_empty(), "must pack valid sets on 4200x1150 sheet");
        let sol = instances_to_solution(&prep, &packed);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.n >= 12, "expected valid n >= 12, got n={} errs={:?}", rep.n, rep.errors);
    }

    #[test]
    fn hex_micro_circles_pack_near_theoretical_cap_quickly() {
        // Scaled-down micro-circle stress test (r = 1, gap = 1 -> hex pitch 3 mm, max theoretical ~40.3%)
        // On 600 x 150 sheet (90,000 mm^2), hex lattice fits ~199 x 57 = 11,343 circles -> 283 sets of 40!
        let json = r#"{"L": 600, "W": 150, "pieces": [{"id": "C1", "quantity": 40, "radius": 1}]}"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        // Isolated pool so sibling tests never starve the deadline
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        let packed = pool.install(|| {
            let dl = Instant::now() + Duration::from_secs(4);
            let cells = compute_all_lattice_cells(&prep, dl);
            solve_from_cells(&prep, &cells, dl)
        });
        let sol = instances_to_solution(&prep, &packed);
        let rep = verify_solution(&prob, &sol);
        assert!(
            rep.valid && rep.n >= 270,
            "expected >= 270 valid hex micro-circle sets on 600x150, got n={} errs={:?}",
            rep.n,
            rep.errors
        );
    }
}

#[cfg(test)]
mod v11_classic_golden {
    use super::*;
    use std::time::{Duration, Instant};

    /// `layout_used_max_x` of `pack_lattice_for_n(.., max_len = 7200, variant)` for variants `0..22`, recorded on
    /// V9 commit `64be715` (v7v9). `-1` = no layout. The V11 classic cell set must replay V9 bit-exactly.
    const GOLDEN: [(&str, usize, [f64; 22]); 4] = [
        ("set_000114", 34, [5827.682, 5872.044, 5840.241, 6096.033, 5841.527, 6288.529, 6178.654, 5894.997, 7188.297, 7169.526, 6394.577, 7058.712, 7182.114, 7182.114, 7182.114, 6191.981, 5877.074, 5766.437, 6148.011, 6625.567, 6226.592, 7182.114]),
        ("set_000547", 29, [6761.349, 6754.322, 6999.283, 7137.43, 6572.523, 7065.414, 6759.446, 6970.358, 6802.932, 6892.336, 7065.403, 6883.958, 7066.568, 7066.568, 7066.568, 6747.978, 6936.271, 6813.792, 6815.683, 6829.222, 6853.842, 7066.568]),
        ("set_000020", 34, [6050.301, 6100.045, 6040.113, 6197.499, 6181.232, 6120.842, 6397.973, 6188.747, 7151.851, 6965.93, 6963.827, 6173.248, 7195.344, 7195.344, 7195.344, 6519.922, 6165.14, 6111.088, 6571.078, 6120.572, 6152.695, 7195.344]),
        ("set_000424", 29, [6055.649, 6176.822, 6190.487, 6107.822, 6065.475, 6312.979, 6212.426, 6052.233, 7190.334, 7104.56, 7124.136, 7164.146, 7190.334, 7190.334, 7190.334, 6224.054, 6165.17, 6049.834, 6255.312, 7104.56, 7170.328, 7190.334]),
    ];

    #[test]
    #[ignore = "slow (~6 min): run with `cargo test --release -- --ignored classic_variants_match_v9_golden`"]
    fn classic_variants_match_v9_golden() {
        let mut mismatches = Vec::new();
        for (name, n, golden) in GOLDEN {
            let path = std::path::PathBuf::from(format!("../train/{name}.json"));
            if !path.exists() {
                eprintln!("skipping {name}: train data not present");
                continue;
            }
            let prob = crate::io::read_problem(&path).unwrap();
            let prep = PreparedProblem::new_with_deadline(prob, Instant::now() + Duration::from_secs(60));
            let cells = compute_all_lattice_cells(&prep, Instant::now() + Duration::from_secs(120));
            for v in 0..FIRST_EXT_VARIANT {
                let got = pack_lattice_for_n(&prep, &cells, n, 7200.0, v, None, Instant::now() + Duration::from_secs(120))
                    .map(|x| (layout_used_max_x(&x) * 1000.0).round() / 1000.0)
                    .unwrap_or(-1.0);
                if (got - golden[v]).abs() > 1e-3 {
                    mismatches.push(format!("{name} n={n} v{v}: got {got} want {}", golden[v]));
                }
            }
        }
        assert!(mismatches.is_empty(), "classic path diverged from V9:\n{}", mismatches.join("\n"));
    }

    /// Diagnostic: `PROBE_SETS=set_000247:31:35,...` prints `used_max_x` of every variant for each `n` in range
    /// (`PROBE_MAXLEN` overrides the 7200 mm strip, `PROBE_VTIME=1` prints per-variant times).
    #[test]
    #[ignore = "diagnostic only"]
    fn probe_variant_ladder() {
        use rayon::prelude::*;
        let spec = std::env::var("PROBE_SETS").unwrap_or_default();
        let max_len: f64 = std::env::var("PROBE_MAXLEN").ok().and_then(|s| s.parse().ok()).unwrap_or(7200.0);
        for item in spec.split(',').filter(|s| !s.is_empty()) {
            let parts: Vec<&str> = item.split(':').collect();
            let (name, lo, hi) = (parts[0], parts[1].parse::<usize>().unwrap(), parts[2].parse::<usize>().unwrap());
            let prob = crate::io::read_problem(std::path::Path::new(&format!("../train/{name}.json"))).unwrap();
            let prep = PreparedProblem::new_with_deadline(prob, Instant::now() + Duration::from_secs(60));
            let cells = compute_all_lattice_cells(&prep, Instant::now() + Duration::from_secs(120));
            for n in lo..=hi {
                let t1 = Instant::now();
                let res: Vec<(usize, f64)> = (0..NUM_LATTICE_VARIANTS)
                    .into_par_iter()
                    .map(|v| {
                        let tv = Instant::now();
                        let got = pack_lattice_for_n(&prep, &cells, n, max_len, v, None, Instant::now() + Duration::from_secs(60))
                            .map(|x| layout_used_max_x(&x))
                            .unwrap_or(-1.0);
                        if std::env::var_os("PROBE_VTIME").is_some() {
                            eprintln!("    {name} n={n} v{v}: {got:.1} in {:.2}s", tv.elapsed().as_secs_f64());
                        }
                        (v, got)
                    })
                    .collect();
                let best = res.iter().filter(|r| r.1 > 0.0).min_by(|a, b| a.1.total_cmp(&b.1));
                let fits: Vec<usize> = res.iter().filter(|r| r.1 > 0.0 && r.1 <= prep.problem.length).map(|r| r.0).collect();
                eprintln!("{name} n={n} best={best:?} fits={fits:?} ({:.1}s)", t1.elapsed().as_secs_f64());
            }
        }
    }

    #[test]
    fn elastic_cotile_never_mutates_classic_cells() {
        let path = std::path::PathBuf::from("../train/set_000114.json");
        if !path.exists() {
            return;
        }
        let prob = crate::io::read_problem(&path).unwrap();
        let prep = PreparedProblem::new_with_deadline(prob, Instant::now() + Duration::from_secs(60));
        let sets = compute_all_lattice_cells(&prep, Instant::now() + Duration::from_secs(120));
        let classic_only = compute_lattice_cell_sets(
            &prep,
            Instant::now() + Duration::from_secs(120),
            Instant::now() + Duration::from_secs(120),
            false,
        );
        assert!(sets.has_extended());
        assert_eq!(sets.classic.len(), classic_only.classic.len());
        for (a, b) in sets.classic.iter().zip(classic_only.classic.iter()) {
            assert_eq!(a.len(), b.len());
            for (ca, cb) in a.iter().zip(b.iter()) {
                assert_eq!(ca.v.y.to_bits(), cb.v.y.to_bits(), "classic cell v.y mutated");
                assert_eq!(ca.co_guests.len(), cb.co_guests.len());
            }
        }
    }
}

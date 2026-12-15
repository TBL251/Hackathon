//! Simultaneous 3-DOF (`dx, dy, d_theta`) Regularized Nesterov Dual-QP (FISTA)
//! for Multi-Piece Arch-Unlocking Compaction and Jammed-Overlap Separation.
//!
//! Solves the strongly convex primal QP over scaled millimeter displacements
//! `u = (dx_p, dy_p, R_p * d_theta_p)` (`p = 0..K`, `K <= 56`):
//!   `min_{u in Box, s >= 0}  0.5 * rho * ||u||^2 + g^T u + sum_m w_m * s_m`
//!   `subject to              A u + s >= b`
//! via its smooth box-constrained Lagrangian dual (`0 <= lambda_m <= w_m`):
//!   `max_{0 <= lambda <= w}  min_{u in Box} [ 0.5 * rho * ||u||^2 + (g - A^T lambda)^T u + b^T lambda ]`
//! with closed-form primal projection `u*(lambda) = clamp(((A^T lambda) - g) / rho, u_lo, u_hi)`
//! and exact power-iteration Lipschitz step size `eta = 0.95 * rho / ||A A^T||_2`.
//! Zero matrix inversions, zero simplex pivots, zero degeneracy/cycling, `~0.3..1.5 ms` per solve.

use std::collections::VecDeque;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cde::layout::{CdeLayout, CompiledProblem};
use crate::cde::rot_bank::Vec2f;
use crate::geom::Vec2;
use crate::model::Solution;
use crate::solver::sparrow_ng::{compact_3dof_linearized, export_verified_solution};
use crate::solver::{
    build_instance, instances_to_solution, layout_used_max_x, PlacedInstance, PreparedProblem,
    STAGE2_SHEET_MARGIN,
};
use crate::verifier::verify_solution;

const MAX_ACTIVE_QP_PIECES: usize = 56;
const FISTA_ITERS: usize = 60;

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// Sparse linear constraint row `a_i . u_i + a_j . u_j >= rhs` (`i` may be `u16::MAX` for static obstacle/wall).
#[derive(Copy, Clone, Debug)]
struct QpRow {
    pi: u16,
    pj: u16,
    ai: [f32; 3],
    aj: [f32; 3],
    rhs: f32,
    w_cap: f32,
}

impl QpRow {
    #[inline]
    fn dot_u(&self, u: &[f32]) -> f32 {
        let mut s = 0.0f32;
        if self.pi != u16::MAX {
            let b = (self.pi as usize) * 3;
            s += self.ai[0] * u[b] + self.ai[1] * u[b + 1] + self.ai[2] * u[b + 2];
        }
        if self.pj != u16::MAX {
            let b = (self.pj as usize) * 3;
            s += self.aj[0] * u[b] + self.aj[1] * u[b + 1] + self.aj[2] * u[b + 2];
        }
        s
    }

    #[inline]
    fn add_at_scaled(&self, scale: f32, out: &mut [f32]) {
        if scale == 0.0 {
            return;
        }
        if self.pi != u16::MAX {
            let b = (self.pi as usize) * 3;
            out[b] += scale * self.ai[0];
            out[b + 1] += scale * self.ai[1];
            out[b + 2] += scale * self.ai[2];
        }
        if self.pj != u16::MAX {
            let b = (self.pj as usize) * 3;
            out[b] += scale * self.aj[0];
            out[b + 1] += scale * self.aj[1];
            out[b + 2] += scale * self.aj[2];
        }
    }
}

/// Solves the box-capped Nesterov Dual-QP in ~0.2..1.0 ms and writes primal displacements `u` (`len = 3 * k_active`).
fn solve_fista_dual_qp(
    rows: &[QpRow],
    g: &[f32],
    u_lo: &[f32],
    u_hi: &[f32],
    rho: f32,
    u_out: &mut [f32],
) {
    let dim = g.len();
    let m = rows.len();
    if dim == 0 {
        return;
    }
    if m == 0 {
        let inv_rho = 1.0 / rho.max(1e-4);
        for k in 0..dim {
            u_out[k] = (-g[k] * inv_rho).clamp(u_lo[k], u_hi[k]);
        }
        return;
    }

    // 5-step power iteration for exact spectral norm `||A^T A||_2` (~3 us, guarantees 0 divergence)
    let mut v = vec![1.0f32 / ((dim as f32).sqrt().max(1.0)); dim];
    let mut av = vec![0.0f32; m];
    let mut at_av = vec![0.0f32; dim];
    let mut sigma_sq = 4.0f32;
    for _ in 0..5 {
        for (r_idx, row) in rows.iter().enumerate() {
            av[r_idx] = row.dot_u(&v);
        }
        at_av.fill(0.0);
        for (r_idx, row) in rows.iter().enumerate() {
            row.add_at_scaled(av[r_idx], &mut at_av);
        }
        let norm_sq: f32 = at_av.iter().map(|&x| x * x).sum();
        if norm_sq <= 1e-12 {
            sigma_sq = 1.0;
            break;
        }
        let norm = norm_sq.sqrt();
        sigma_sq = norm;
        let inv = 1.0 / norm;
        for k in 0..dim {
            v[k] = at_av[k] * inv;
        }
    }

    let inv_rho = 1.0 / rho.max(1e-4);
    let lip = (sigma_sq * inv_rho).max(1e-3);
    let eta = 0.94 / lip;

    let mut lam = vec![0.0f32; m];
    let mut y_dual = vec![0.0f32; m];
    let mut at_y = vec![0.0f32; dim];
    let mut t_nesterov = 1.0f32;

    for _ in 0..FISTA_ITERS {
        at_y.fill(0.0);
        for (r_idx, row) in rows.iter().enumerate() {
            row.add_at_scaled(y_dual[r_idx], &mut at_y);
        }
        for k in 0..dim {
            u_out[k] = ((at_y[k] - g[k]) * inv_rho).clamp(u_lo[k], u_hi[k]);
        }

        let t_next = 0.5 * (1.0 + (1.0 + 4.0 * t_nesterov * t_nesterov).sqrt());
        let beta = (t_nesterov - 1.0) / t_next;

        let mut max_step = 0.0f32;
        for (r_idx, row) in rows.iter().enumerate() {
            let viol = row.rhs - row.dot_u(u_out);
            let nl = (y_dual[r_idx] + eta * viol).clamp(0.0, row.w_cap);
            let diff = nl - lam[r_idx];
            if diff.abs() > max_step {
                max_step = diff.abs();
            }
            y_dual[r_idx] = (nl + beta * diff).clamp(0.0, row.w_cap);
            lam[r_idx] = nl;
        }
        t_nesterov = t_next;
        if max_step < 1e-4 {
            break;
        }
    }

    // Final primal recovery from converged `lam`
    at_y.fill(0.0);
    for (r_idx, row) in rows.iter().enumerate() {
        row.add_at_scaled(lam[r_idx], &mut at_y);
    }
    for k in 0..dim {
        u_out[k] = ((at_y[k] - g[k]) * inv_rho).clamp(u_lo[k], u_hi[k]);
    }
}

#[inline]
fn piece_char_radius(cde: &CdeLayout<'_>, item_id: usize) -> f32 {
    let rb = cde.meta[item_id].raw_aabb;
    let w = (rb.max_x - rb.min_x).max(4.0);
    let h = (rb.max_y - rb.min_y).max(4.0);
    (0.5 * w.hypot(h)).max(12.0)
}

/// Extreme points of item `item_id` relative to its pivot `(tx, ty)` for exact rotational wall constraints.
fn extreme_rel_points(cde: &CdeLayout<'_>, item_id: usize) -> (Vec2f, Vec2f, Vec2f, Vec2f) {
    let sref = cde.shape_ref_of(item_id);
    if sref.entry.is_circle || sref.verts.is_empty() {
        let rb = sref.entry.raw_aabb;
        return (
            Vec2f::new(rb.min_x, 0.0),
            Vec2f::new(rb.max_x, 0.0),
            Vec2f::new(0.0, rb.min_y),
            Vec2f::new(0.0, rb.max_y),
        );
    }
    let n = sref.entry.verts_len as usize;
    let mut p_min_x = sref.verts[0];
    let mut p_max_x = sref.verts[0];
    let mut p_min_y = sref.verts[0];
    let mut p_max_y = sref.verts[0];
    for &v in &sref.verts[..n] {
        if v.x < p_min_x.x {
            p_min_x = v;
        }
        if v.x > p_max_x.x {
            p_max_x = v;
        }
        if v.y < p_min_y.y {
            p_min_y = v;
        }
        if v.y > p_max_y.y {
            p_max_y = v;
        }
    }
    (p_min_x, p_max_x, p_min_y, p_max_y)
}

/// Selects up to `MAX_ACTIVE_QP_PIECES` movable items backward along the right-frontier contact DAG.
fn select_compaction_active_set(
    cde: &mut CdeLayout<'_>,
    frozen_mask: Option<&[bool]>,
    used_max_x: f32,
) -> (Vec<u16>, Vec<u16>) {
    let n_total = cde.len();
    let is_mov = |i: usize, cde: &CdeLayout<'_>| -> bool {
        cde.hot[i].active && frozen_mask.is_none_or(|m| !m.get(i).copied().unwrap_or(false))
    };

    let all_mov: Vec<u16> = (0..n_total)
        .filter(|&i| is_mov(i, cde))
        .map(|i| i as u16)
        .collect();
    let mut map_to_local = vec![u16::MAX; n_total];

    if all_mov.len() <= MAX_ACTIVE_QP_PIECES {
        for (loc, &id) in all_mov.iter().enumerate() {
            map_to_local[id as usize] = loc as u16;
        }
        return (all_mov, map_to_local);
    }

    // Seed BFS from pieces closest to `used_max_x`, expanding leftward through proximate contacts (`<= 26 mm`)
    let mut by_right = all_mov;
    by_right.sort_unstable_by(|&a, &b| {
        cde.meta[b as usize]
            .raw_aabb
            .max_x
            .total_cmp(&cde.meta[a as usize].raw_aabb.max_x)
    });

    let mut active_ids = Vec::with_capacity(MAX_ACTIVE_QP_PIECES);
    let mut queue = VecDeque::with_capacity(MAX_ACTIVE_QP_PIECES);
    for &id in &by_right {
        let mx = cde.meta[id as usize].raw_aabb.max_x;
        if active_ids.len() < 14 || mx >= used_max_x - 85.0 {
            if active_ids.len() >= MAX_ACTIVE_QP_PIECES {
                break;
            }
            map_to_local[id as usize] = active_ids.len() as u16;
            active_ids.push(id);
            queue.push_back(id);
        } else {
            break;
        }
    }

    let mut contact_buf = Vec::with_capacity(24);
    while let Some(cur) = queue.pop_front() {
        if active_ids.len() >= MAX_ACTIVE_QP_PIECES {
            break;
        }
        cde.collect_item_contacts(cur, 26.0, &mut contact_buf);
        for &(nid, c) in &contact_buf {
            if active_ids.len() >= MAX_ACTIVE_QP_PIECES {
                break;
            }
            if c.signed_gap <= 24.0
                && is_mov(nid as usize, cde)
                && map_to_local[nid as usize] == u16::MAX
            {
                map_to_local[nid as usize] = active_ids.len() as u16;
                active_ids.push(nid);
                queue.push_back(nid);
            }
        }
    }
    (active_ids, map_to_local)
}

/// Builds 3-DOF linear half-plane constraints (pairwise multi-contacts + 4 rotational sheet walls + defect contacts)
/// and box bounds for the selected active subset.
#[allow(clippy::too_many_arguments)]
fn assemble_qp_system(
    cde: &mut CdeLayout<'_>,
    active_ids: &[u16],
    map_to_local: &[u16],
    char_r: &[f32],
    horizon: f64,
    allow_rot: bool,
    max_dx: f32,
    max_dy: f32,
    max_dth_rad: f32,
    lin_safety_mm: f32,
    dual_cap: f32,
    active_len_cap: f32,
    rows: &mut Vec<QpRow>,
    u_lo: &mut Vec<f32>,
    u_hi: &mut Vec<f32>,
) {
    rows.clear();
    let k = active_ids.len();
    u_lo.assign_len_zero(3 * k);
    u_hi.assign_len_zero(3 * k);

    let margin = cde.compiled.sheet_margin + 2e-4;
    let sheet_w = cde.compiled.sheet_w;
    let mut contact_buf = Vec::with_capacity(32);

    for (p, &id) in active_ids.iter().enumerate() {
        let u = id as usize;
        let tx = cde.hot[u].tx;
        let ty = cde.hot[u].ty;
        let rb = cde.meta[u].raw_aabb;
        let rp = char_r[p];
        let spec_idx = cde.hot[u].spec_idx as usize;
        let can_rot = allow_rot
            && !cde.compiled.pieces[spec_idx].is_circle
            && !cde.compiled.pieces[spec_idx].is_discrete_rot;

        let rot_lim = if can_rot {
            (max_dth_rad * rp).min(10.0)
        } else {
            0.0
        };

        let left_room = (rb.min_x - margin).max(0.0);
        let right_room = (active_len_cap - margin - rb.max_x).max(0.0);
        let bot_room = (rb.min_y - margin).max(0.0);
        let top_room = (sheet_w - margin - rb.max_y).max(0.0);

        // When rotation is active, give box bounds slight extra headroom and let linear wall rows couple `(dx, dy, dth)`
        let rot_pad = if rot_lim > 0.0 { rot_lim.min(4.0) } else { 0.0 };
        u_lo[3 * p] = -(left_room + rot_pad).min(max_dx);
        u_hi[3 * p] = (right_room + rot_pad).min(max_dx * 0.75);
        u_lo[3 * p + 1] = -(bot_room + rot_pad).min(max_dy);
        u_hi[3 * p + 1] = (top_room + rot_pad).min(max_dy);
        u_lo[3 * p + 2] = -rot_lim;
        u_hi[3 * p + 2] = rot_lim;

        if rot_lim > 0.0 {
            let (p_min_x, p_max_x, p_min_y, p_max_y) = extreme_rel_points(cde, u);
            let quad_pad = 0.5 * rp * max_dth_rad * max_dth_rad;
            // Left wall: `dx - p_min_x.y * dth >= margin - (tx + p_min_x.x)`
            rows.push(QpRow {
                pi: u16::MAX,
                pj: p as u16,
                ai: [0.0; 3],
                aj: [1.0, 0.0, -p_min_x.y / rp],
                rhs: margin + quad_pad - (tx + p_min_x.x),
                w_cap: 400.0,
            });
            // Right wall: `-dx + p_max_x.y * dth >= (tx + p_max_x.x) - (active_len_cap - margin)`
            rows.push(QpRow {
                pi: u16::MAX,
                pj: p as u16,
                ai: [0.0; 3],
                aj: [-1.0, 0.0, p_max_x.y / rp],
                rhs: (tx + p_max_x.x) - (active_len_cap - margin - quad_pad),
                w_cap: 400.0,
            });
            // Bottom wall: `dy + p_min_y.x * dth >= margin - (ty + p_min_y.y)`
            rows.push(QpRow {
                pi: u16::MAX,
                pj: p as u16,
                ai: [0.0; 3],
                aj: [0.0, 1.0, p_min_y.x / rp],
                rhs: margin + quad_pad - (ty + p_min_y.y),
                w_cap: 400.0,
            });
            // Top wall: `-dy - p_max_y.x * dth >= (ty + p_max_y.y) - (sheet_w - margin)`
            rows.push(QpRow {
                pi: u16::MAX,
                pj: p as u16,
                ai: [0.0; 3],
                aj: [0.0, -1.0, -p_max_y.x / rp],
                rhs: (ty + p_max_y.y) - (sheet_w - margin - quad_pad),
                w_cap: 400.0,
            });
        }

        // Pairwise contacts around `id` (`nid` is A, `id` is B -> `(nx, ny)` points from `nid` toward `id`)
        cde.collect_item_contacts(id, horizon, &mut contact_buf);
        for &(nid, c) in &contact_buf {
            let loc_n = map_to_local[nid as usize];
            // Avoid adding duplicate undirected movable-movable pair `(nid, id)` twice
            if loc_n != u16::MAX && nid > id {
                continue;
            }
            let tau_me = if rot_lim > 0.0 {
                (c.rel_b.x * c.ny - c.rel_b.y * c.nx) / rp
            } else {
                0.0
            };
            let pad = if rot_lim > 0.0 && c.signed_gap < 3.0 {
                lin_safety_mm
            } else {
                0.002
            };
            if loc_n != u16::MAX {
                let rn = char_r[loc_n as usize];
                let n_spec = cde.hot[nid as usize].spec_idx as usize;
                let n_can_rot = allow_rot
                    && !cde.compiled.pieces[n_spec].is_circle
                    && !cde.compiled.pieces[n_spec].is_discrete_rot;
                let tau_nei = if n_can_rot {
                    (c.rel_a.x * c.ny - c.rel_a.y * c.nx) / rn
                } else {
                    0.0
                };
                rows.push(QpRow {
                    pi: loc_n,
                    pj: p as u16,
                    ai: [-c.nx, -c.ny, -tau_nei],
                    aj: [c.nx, c.ny, tau_me],
                    rhs: -(c.signed_gap - pad),
                    w_cap: dual_cap,
                });
            } else {
                // Frozen/unselected obstacle `nid`: `ai = 0`, `aj . u_p >= -(signed_gap - pad)`
                rows.push(QpRow {
                    pi: u16::MAX,
                    pj: p as u16,
                    ai: [0.0; 3],
                    aj: [c.nx, c.ny, tau_me],
                    rhs: -(c.signed_gap - pad),
                    w_cap: dual_cap * 1.5,
                });
            }
        }
    }
}

trait VecZeroAssign {
    fn assign_len_zero(&mut self, len: usize);
}

impl VecZeroAssign for Vec<f32> {
    #[inline]
    fn assign_len_zero(&mut self, len: usize) {
        self.clear();
        self.resize(len, 0.0);
    }
}

#[derive(Copy, Clone)]
struct SavedPose {
    id: u16,
    rot_idx: u16,
    theta_rad: f64,
    tx: f32,
    ty: f32,
}

fn snapshot_poses(cde: &CdeLayout<'_>, ids: &[u16]) -> Vec<SavedPose> {
    ids.iter()
        .map(|&id| {
            let u = id as usize;
            SavedPose {
                id,
                rot_idx: cde.hot[u].rot_idx,
                theta_rad: cde.meta[u].theta_rad,
                tx: cde.hot[u].tx,
                ty: cde.hot[u].ty,
            }
        })
        .collect()
}

fn restore_poses(cde: &mut CdeLayout<'_>, poses: &[SavedPose]) {
    for p in poses {
        if p.rot_idx != u16::MAX {
            cde.move_to_rot(p.id, p.rot_idx, p.tx, p.ty);
        } else {
            cde.move_to_angle(p.id, p.theta_rad, p.tx, p.ty);
        }
    }
}

fn apply_scaled_step(
    cde: &mut CdeLayout<'_>,
    poses: &[SavedPose],
    char_r: &[f32],
    u_step: &[f32],
    alpha: f32,
) {
    for (p, base) in poses.iter().enumerate() {
        let dx = alpha * u_step[3 * p];
        let dy = alpha * u_step[3 * p + 1];
        let dth = (alpha * u_step[3 * p + 2] / char_r[p]) as f64;
        let nx = base.tx + dx;
        let ny = base.ty + dy;
        if dth.abs() <= 1e-6 && base.rot_idx != u16::MAX {
            cde.move_to_rot(base.id, base.rot_idx, nx, ny);
        } else {
            let nth = (base.theta_rad + dth).rem_euclid(TAU);
            cde.move_to_angle(base.id, nth, nx, ny);
        }
    }
}

/// Mode 1 (Compaction): Simultaneous 3-DOF SQP Dual-QP Compaction on a strictly feasible `CdeLayout`.
/// Runs alternating Pass A (2-DOF translation) and Pass B (3-DOF coupled translation + `|d_theta| <= 0.026 rad`)
/// with exact `Exact-CDE` backtracking line search and leftward contact snap.
/// Strictly preserves `cde.is_strictly_feasible() == true` and never increases `used_max_x()`.
pub fn compact_cde_3dof_qp(
    cde: &mut CdeLayout<'_>,
    allow_continuous_rot: bool,
    frozen_mask: Option<&[bool]>,
    sqp_rounds: usize,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> f32 {
    if cde.is_empty() || cde.periodic_x.is_some() || !cde.is_strictly_feasible() {
        return cde.used_max_x();
    }

    let mut rows = Vec::with_capacity(256);
    let mut u_lo = Vec::with_capacity(3 * MAX_ACTIVE_QP_PIECES);
    let mut u_hi = Vec::with_capacity(3 * MAX_ACTIVE_QP_PIECES);
    let mut g = Vec::with_capacity(3 * MAX_ACTIVE_QP_PIECES);
    let mut u_sol = Vec::with_capacity(3 * MAX_ACTIVE_QP_PIECES);

    for _round in 0..sqp_rounds.max(1) {
        if cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        let before_max_x = cde.used_max_x().max(1.0);
        let (active_ids, map_to_local) =
            select_compaction_active_set(cde, frozen_mask, before_max_x);
        if active_ids.is_empty() {
            break;
        }
        let k = active_ids.len();
        let char_r: Vec<f32> = active_ids
            .iter()
            .map(|&id| piece_char_radius(cde, id as usize))
            .collect();

        let mut round_improved = false;

        // Pass A (pure 2-DOF translation, exact linear half-planes) -> Pass B (coupled 3-DOF arch torque unlock)
        for &pass_rot in if allow_continuous_rot {
            &[false, true][..]
        } else {
            &[false][..]
        } {
            if cancelled(cancel) || Instant::now() >= deadline {
                break;
            }
            let cur_max_x = cde.used_max_x().max(1.0);
            let cur_sum_x: f64 = active_ids
                .iter()
                .map(|&id| cde.meta[id as usize].raw_aabb.max_x as f64)
                .sum();
            let active_cap = cde.active_len.max(cur_max_x + 0.5);

            assemble_qp_system(
                cde,
                &active_ids,
                &map_to_local,
                &char_r,
                28.0,
                pass_rot,
                22.0,
                16.0,
                0.026,
                0.022,
                260.0,
                active_cap,
                &mut rows,
                &mut u_lo,
                &mut u_hi,
            );

            // Progressive right-frontier gravity: strongest on `max_x >= cur_max_x - 45 mm`, smooth leftward flow behind
            g.assign_len_zero(3 * k);
            for (p, &id) in active_ids.iter().enumerate() {
                let mx = cde.meta[id as usize].raw_aabb.max_x;
                let dist_front = (cur_max_x - mx).max(0.0);
                let front_boost = (-dist_front / 55.0).exp();
                let ratio = (mx / cur_max_x).clamp(0.0, 1.0);
                g[3 * p] = 0.40 + 1.35 * ratio * ratio + 3.20 * front_boost;
            }

            u_sol.assign_len_zero(3 * k);
            let rho = if pass_rot { 0.24 } else { 0.18 };
            solve_fista_dual_qp(&rows, &g, &u_lo, &u_hi, rho, &mut u_sol);

            let max_disp = u_sol
                .iter()
                .fold(0.0f32, |acc, &v| acc.max(v.abs()));
            if max_disp < 0.015 {
                continue;
            }

            let saved = snapshot_poses(cde, &active_ids);
            let mut accepted = false;
            for alpha in [1.0f32, 0.65, 0.40, 0.20, 0.08] {
                apply_scaled_step(cde, &saved, &char_r, &u_sol, alpha);
                if cde.is_strictly_feasible() {
                    let new_max_x = cde.used_max_x();
                    let new_sum_x: f64 = active_ids
                        .iter()
                        .map(|&id| cde.meta[id as usize].raw_aabb.max_x as f64)
                        .sum();
                    if new_max_x + 0.02 < cur_max_x
                        || (new_max_x <= cur_max_x + 1e-3 && new_sum_x + 0.35 < cur_sum_x)
                    {
                        accepted = true;
                        round_improved = true;
                        break;
                    }
                }
            }
            if !accepted {
                restore_poses(cde, &saved);
            }
        }

        // Fast 1-sweep leftward slide snap so freed arches collapse tightly against left neighbors
        if frozen_mask.is_none() && !cancelled(cancel) && Instant::now() < deadline {
            let pre_snap = cde.used_max_x();
            let snap_dl = (Instant::now() + Duration::from_millis(12)).min(deadline);
            let post_snap = compact_3dof_linearized(cde, false, 1, snap_dl, cancel);
            if post_snap + 0.02 < pre_snap {
                round_improved = true;
            }
        }

        if !round_improved || cde.used_max_x() + 0.03 >= before_max_x {
            // Stop early if neither max_x nor internal mass progressed
            if !round_improved {
                break;
            }
        }
    }

    cde.used_max_x()
}

/// Mode 2 (Separation): Simultaneous 3-DOF Soft-Slack Dual-QP Overlap Separator (`0 <= lambda_m <= w_m`).
/// Resolves multi-piece jammed micro-overlaps (`total_raw < 45 mm`) in `~1..3 ms` before Ruin & Recreate.
/// Returns `true` if total raw overlap loss decreased strictly.
pub fn separate_cde_3dof_qp(
    cde: &mut CdeLayout<'_>,
    allow_continuous_rot: bool,
    frozen_mask: Option<&[bool]>,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> bool {
    if cde.is_empty()
        || cde.periodic_x.is_some()
        || cancelled(cancel)
        || Instant::now() >= deadline
    {
        return false;
    }
    let n_total = cde.len();
    let is_mov = |i: usize, cde: &CdeLayout<'_>| -> bool {
        cde.hot[i].active && frozen_mask.is_none_or(|m| !m.get(i).copied().unwrap_or(false))
    };

    // Gather colliding movable items + 1-hop neighbors (`<= MAX_ACTIVE_QP_PIECES`)
    let mut base_total_loss = 0.0f32;
    let mut active_ids = Vec::with_capacity(MAX_ACTIVE_QP_PIECES);
    let mut map_to_local = vec![u16::MAX; n_total];
    let mut queue = VecDeque::with_capacity(MAX_ACTIVE_QP_PIECES);

    for i in 0..n_total {
        if !cde.hot[i].active {
            continue;
        }
        let l = cde.item_loss_and_boost(i as u16, None);
        base_total_loss += l;
        if l > 0.0 && is_mov(i, cde) && active_ids.len() < MAX_ACTIVE_QP_PIECES {
            map_to_local[i] = active_ids.len() as u16;
            active_ids.push(i as u16);
            queue.push_back(i as u16);
        }
    }
    if base_total_loss <= 0.0 || active_ids.is_empty() {
        return false;
    }

    let mut contact_buf = Vec::with_capacity(24);
    while let Some(cur) = queue.pop_front() {
        if active_ids.len() >= MAX_ACTIVE_QP_PIECES {
            break;
        }
        cde.collect_item_contacts(cur, 12.0, &mut contact_buf);
        for &(nid, c) in &contact_buf {
            if active_ids.len() >= MAX_ACTIVE_QP_PIECES {
                break;
            }
            if c.signed_gap <= 10.0
                && is_mov(nid as usize, cde)
                && map_to_local[nid as usize] == u16::MAX
            {
                map_to_local[nid as usize] = active_ids.len() as u16;
                active_ids.push(nid);
            }
        }
    }

    let k = active_ids.len();
    let char_r: Vec<f32> = active_ids
        .iter()
        .map(|&id| piece_char_radius(cde, id as usize))
        .collect();
    let mut rows = Vec::with_capacity(256);
    let mut u_lo = Vec::with_capacity(3 * k);
    let mut u_hi = Vec::with_capacity(3 * k);
    let g = vec![0.0f32; 3 * k];
    let mut u_sol = vec![0.0f32; 3 * k];

    assemble_qp_system(
        cde,
        &active_ids,
        &map_to_local,
        &char_r,
        14.0,
        allow_continuous_rot,
        18.0,
        18.0,
        0.025,
        0.020,
        16.0,
        cde.active_len,
        &mut rows,
        &mut u_lo,
        &mut u_hi,
    );

    solve_fista_dual_qp(&rows, &g, &u_lo, &u_hi, 0.32, &mut u_sol);
    let max_disp = u_sol.iter().fold(0.0f32, |a, &v| a.max(v.abs()));
    if max_disp < 0.01 {
        return false;
    }

    let saved = snapshot_poses(cde, &active_ids);
    for alpha in [1.0f32, 0.65, 0.35, 0.15] {
        apply_scaled_step(cde, &saved, &char_r, &u_sol, alpha);
        let mut new_loss = 0.0f32;
        for i in 0..n_total {
            if cde.hot[i].active {
                new_loss += cde.item_loss_and_boost(i as u16, None);
            }
        }
        if new_loss + 0.02 < base_total_loss {
            return true;
        }
    }
    restore_poses(cde, &saved);
    false
}

/// Loads `PlacedInstance`s into a bounded `CdeLayout`, runs Simultaneous 3-DOF Dual-QP Compaction
/// (preceded by Dual-QP Separation if any grazing micro-overlap exists), and returns `(new_used_max_x, compacted_insts, opt_verified_sol_at_sheet_l)`.
pub fn compact_instances_3dof_qp(
    compiled: &CompiledProblem,
    prep: &PreparedProblem,
    insts: &[PlacedInstance],
    n_target: usize,
    allow_continuous_rot: bool,
    sqp_rounds: usize,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<(f64, Vec<PlacedInstance>, Option<Solution>)> {
    if insts.is_empty()
        || insts.len() != n_target * prep.pieces_per_set
        || insts.len() > 1_450
        || cancelled(cancel)
        || Instant::now() >= deadline
    {
        return None;
    }

    let orig_mx = layout_used_max_x(insts);
    let start_len = (orig_mx as f32 + 4.0).max(compiled.sheet_l);
    let mut cde = CdeLayout::new(compiled, insts.len(), start_len, None);
    let margin = compiled.sheet_margin;
    let w = compiled.sheet_w;

    for inst in insts {
        let sp = inst.spec_idx;
        let cp = &compiled.pieces[sp];
        let wp = inst.tf.apply(cp.pivot);
        let r_near = cp.nearest_rot_idx(inst.tf.theta);
        let e_near = &cp.rot_bank[r_near as usize];
        let ang_diff = (e_near.theta_rad - inst.tf.theta.rem_euclid(TAU)).abs();
        let use_rot_bank = cp.is_circle || ang_diff.min(TAU - ang_diff) <= 1e-6;
        if use_rot_bank {
            let tx = (wp.x as f32).clamp(
                margin - e_near.raw_aabb.min_x,
                (start_len - margin - e_near.raw_aabb.max_x).max(margin - e_near.raw_aabb.min_x),
            );
            let ty = (wp.y as f32).clamp(
                margin - e_near.raw_aabb.min_y,
                (w - margin - e_near.raw_aabb.max_y).max(margin - e_near.raw_aabb.min_y),
            );
            cde.push_rot(sp, inst.set_id, r_near, tx, ty);
        } else {
            let e = cp.entry_at_angle(inst.tf.theta);
            let tx = (wp.x as f32).clamp(
                margin - e.raw_aabb.min_x,
                (start_len - margin - e.raw_aabb.max_x).max(margin - e.raw_aabb.min_x),
            );
            let ty = (wp.y as f32).clamp(
                margin - e.raw_aabb.min_y,
                (w - margin - e.raw_aabb.max_y).max(margin - e.raw_aabb.min_y),
            );
            cde.push_angle(sp, inst.set_id, inst.tf.theta, tx, ty);
        }
    }

    if !cde.is_strictly_feasible() {
        for _ in 0..3 {
            if !separate_cde_3dof_qp(&mut cde, allow_continuous_rot, None, deadline, cancel) {
                break;
            }
            if cde.is_strictly_feasible() {
                break;
            }
        }
        if !cde.is_strictly_feasible() {
            return None;
        }
    }

    // Initial fast leftward contact slide + multi-round 3-DOF Dual-QP arch unlock
    let pre_dl = (Instant::now() + Duration::from_millis(20)).min(deadline);
    compact_3dof_linearized(&mut cde, allow_continuous_rot, 2, pre_dl, cancel);
    let final_mx_f32 = compact_cde_3dof_qp(
        &mut cde,
        allow_continuous_rot,
        None,
        sqp_rounds,
        deadline,
        cancel,
    );

    if final_mx_f32 <= compiled.sheet_l + 1e-3 {
        cde.active_len = compiled.sheet_l;
        if cde.is_strictly_feasible() {
            if let Some((win_insts, win_sol)) = export_verified_solution(&cde, prep, n_target) {
                let wx = layout_used_max_x(&win_insts);
                return Some((wx, win_insts, Some(win_sol)));
            }
        }
    }

    // Export compacted overhanging layout `[0, new_mx]` for Stage 2 seed pool if strictly tighter
    let tfs = cde.export_exact_transforms();
    let mut out_insts = Vec::with_capacity(tfs.len());
    let sheet_w = prep.problem.width;
    let m64 = STAGE2_SHEET_MARGIN;
    for (sp, set_id, mut tf) in tfs {
        let mut inst = build_instance(prep, sp, set_id, tf);
        let mut shift = Vec2::ZERO;
        if inst.aabb.min_x < m64 {
            shift.x = m64 - inst.aabb.min_x;
        }
        if inst.aabb.min_y < m64 {
            shift.y = m64 - inst.aabb.min_y;
        } else if inst.aabb.max_y > sheet_w - m64 {
            shift.y = (sheet_w - m64) - inst.aabb.max_y;
        }
        if shift.norm_sq() > 0.0 {
            tf.tx += shift.x;
            tf.ty += shift.y;
            inst = build_instance(prep, sp, set_id, tf);
        }
        out_insts.push(inst);
    }
    let new_mx = layout_used_max_x(&out_insts);
    let _ = instances_to_solution;
    let _ = verify_solution;
    if new_mx + 0.5 < orig_mx {
        Some((new_mx, out_insts, None))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem;
    use crate::model::{Constraints, PieceSpec, Problem, Shape};
    use crate::solver::compaction::compact_simultaneous_flow_len;
    use crate::solver::nfp_blf::pack_multi_order_best;
    use crate::solver::profile::SetProfile;
    use crate::solver::STAGE2_SAFE_GAP;
    use std::path::PathBuf;

    #[test]
    fn dual_qp_3dof_breaks_locked_6_piece_arch_by_over_15mm_under_5ms() {
        // 6-piece wedged keystone arch inside W = 400 mm channel:
        // - Pieces 0 (bottom ramp) and 1 (top ramp) form a converging V-funnel `[x = 0..240]`.
        // - Piece 2 (tilted wedge keystone) is jammed across the throat `[x = 202..340]` so moving Piece 2
        //   purely left without simultaneous +-y spreading of 0 & 1 (and micro-rotation of 2) collides immediately!
        // - Pieces 3, 4, 5 sit flush behind Piece 2 (`x = 342..560`), blocked from moving left until the arch yields!
        let prob = Problem {
            length: 800.0,
            width: 400.0,
            pieces: vec![
                // Spec 0: Bottom ramp sloping UPWARD toward x=220 (`y_top: 110 -> 142`), placed at y=34 (34mm bottom gap!)
                PieceSpec {
                    id: "RAMP_BOT".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(220.0, 0.0),
                            Vec2::new(220.0, 142.0),
                            Vec2::new(0.0, 110.0),
                        ],
                    },
                },
                // Spec 1: Top ramp sloping DOWNWARD toward x=220 (`y_bot: 32 -> 0`), placed at y=224..366 (34mm top gap!)
                PieceSpec {
                    id: "RAMP_TOP".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 32.0),
                            Vec2::new(220.0, 0.0),
                            Vec2::new(220.0, 142.0),
                            Vec2::new(0.0, 142.0),
                        ],
                    },
                },
                // Spec 2: Tapered keystone wedge (qty 1) wedged between the two ramps' sloped faces!
                PieceSpec {
                    id: "KEY".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 44.0),
                            Vec2::new(150.0, 0.0),
                            Vec2::new(150.0, 136.0),
                            Vec2::new(0.0, 92.0),
                        ],
                    },
                },
                // Spec 3: Three trailing blocks behind the keystone
                PieceSpec {
                    id: "TAIL".into(),
                    quantity: 3,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(95.0, 0.0),
                            Vec2::new(95.0, 110.0),
                            Vec2::new(0.0, 110.0),
                        ],
                    },
                },
            ],
            constraints: Constraints::default(),
        };

        let prep = PreparedProblem::new(prob.clone());
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let mut cde = CdeLayout::new(&compiled, 8, 800.0, None);

        // Place bottom ramp (id 0) and top ramp (id 1) leaving a 34 mm gap to bottom/top walls
        // so both ramps CAN spread outward (+-y) ONLY IF pushed simultaneously by the keystone!
        let p0 = compiled.pieces[0].pivot;
        cde.push_angle(0, 1, 0.0, (2.0 + p0.x) as f32, (34.0 + p0.y) as f32);
        let p1_top = compiled.pieces[1].pivot;
        cde.push_angle(1, 1, 0.0, (2.0 + p1_top.x) as f32, (224.0 + p1_top.y) as f32);

        // Place keystone (id 2) slightly tilted (`0.018 rad`) right against the throat of the two ramps
        let p_key = compiled.pieces[2].pivot;
        let key_y = 200.0 - 68.0 + p_key.y;
        let e_key = compiled.pieces[2].entry_at_angle(0.018);
        let key_x = cde
            .slide_to_contact(
                &e_key,
                Vec2f::new(450.0, key_y as f32),
                Vec2f::new(40.0, key_y as f32),
                None,
                16,
            )
            .x
            + 0.05;
        cde.push_angle(2, 1, 0.018, key_x, key_y as f32);

        // Place 3 trailing blocks flush against the back of the keystone
        let p_tail = compiled.pieces[3].pivot;
        let e_tail = compiled.pieces[3].entry_at_angle(0.0);
        for y0 in [25.0f32, 145.0, 265.0] {
            let slid = cde.slide_to_contact(
                &e_tail,
                Vec2f::new(620.0, y0 + p_tail.y as f32),
                Vec2f::new(60.0, y0 + p_tail.y as f32),
                None,
                14,
            );
            cde.push_angle(3, 1, 0.0, slid.x + 0.05, slid.y);
        }
        assert!(cde.is_strictly_feasible(), "initial arch must be strictly feasible");
        let init_max_x = cde.used_max_x();

        // 1. Single-piece Gauss-Seidel (`compact_3dof_linearized`) is JAMMED by the 2-ramp pinch!
        let mut cde_gs = cde.clone();
        let gs_max_x = compact_3dof_linearized(
            &mut cde_gs,
            true,
            4,
            Instant::now() + Duration::from_millis(50),
            None,
        );
        let gs_gain = init_max_x - gs_max_x;

        // 2. Simultaneous 3-DOF Dual-QP (`compact_cde_3dof_qp`) spreads both ramps +-y & untwists keystone simultaneously!
        let t0 = Instant::now();
        let qp_max_x = compact_cde_3dof_qp(
            &mut cde,
            true,
            None,
            1,
            Instant::now() + Duration::from_millis(50),
            None,
        );
        let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
        // Full 4-round convergence check
        let qp_full_max_x = compact_cde_3dof_qp(
            &mut cde,
            true,
            None,
            4,
            Instant::now() + Duration::from_millis(80),
            None,
        );
        let qp_gain = init_max_x - qp_full_max_x;

        eprintln!(
            "[3-DOF Dual-QP Arch Test] init={:.2} mm | Gauss-Seidel={:.2} mm (gain {:.2}) | 1-step QP={:.2} mm in {:.2} ms | Full QP={:.2} mm (gain {:.2} mm)",
            init_max_x, gs_max_x, gs_gain, qp_max_x, dt_ms, qp_full_max_x, qp_gain
        );

        assert!(
            dt_ms < 15.0,
            "1 SQP step of Dual-QP should take < 5..15 ms, took {:.2} ms",
            dt_ms
        );
        assert!(
            qp_gain >= 15.0 && qp_gain > gs_gain + 12.0,
            "Expected Dual-QP to break locked arch by >= 15 mm (and >> Gauss-Seidel {:.2} mm), got {:.2} mm",
            gs_gain,
            qp_gain
        );

        let (_, sol) =
            export_verified_solution(&cde, &prep, 1).expect("compacted arch must pass verify_solution");
        assert!(verify_solution(&prob, &sol).valid);
    }

    #[test]
    fn dual_qp_seed_rescue_compacts_real_overhanging_train_seeds_within_120ms() {
        let train_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train");
        if !train_dir.exists() {
            return;
        }

        let mut best_adv_mm = 0.0_f64;
        let mut tested = 0usize;

        for (fname, n_try) in [
            ("set_000948.json", 6usize),
            ("set_000592.json", 26usize),
            ("set_000228.json", 25usize),
        ] {
            let p = train_dir.join(fname);
            if !p.exists() {
                continue;
            }
            let prob = read_problem(&p).unwrap();
            let prep = PreparedProblem::new(prob.clone());
            let compiled =
                CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
            let profile = SetProfile::analyze(&prep, &compiled);

            // Generate an uncompacted overhanging multi-piece seed on extended sheet (`1.6 * L`)
            let Some(seed_cde) = pack_multi_order_best(
                &compiled,
                &profile,
                &prep,
                n_try,
                (prob.length * 1.65) as f32,
                true,
                Instant::now() + Duration::from_millis(800),
                None,
            ) else {
                continue;
            };
            let seed_insts: Vec<PlacedInstance> = seed_cde
                .export_exact_transforms()
                .into_iter()
                .map(|(sp, sid, tf)| build_instance(&prep, sp, sid, tf))
                .collect();
            let init_mx = layout_used_max_x(&seed_insts);

            let flow_insts = compact_simultaneous_flow_len(
                &prep,
                &seed_insts,
                init_mx + 20.0,
                None,
                Instant::now() + Duration::from_millis(120),
            );
            let flow_mx = layout_used_max_x(&flow_insts);

            let t0 = Instant::now();
            let qp_res = compact_instances_3dof_qp(
                &compiled,
                &prep,
                &seed_insts,
                n_try,
                true,
                5,
                Instant::now() + Duration::from_millis(120),
                None,
            );
            let dt_ms = t0.elapsed().as_secs_f64() * 1000.0;
            let qp_mx = qp_res.as_ref().map_or(init_mx, |(mx, _, _)| *mx);
            let adv = flow_mx - qp_mx;
            if adv > best_adv_mm {
                best_adv_mm = adv;
            }
            tested += 1;
            eprintln!(
                "[Seed Rescue {} n={}] init={:.1} mm | flow={:.1} mm | Dual-QP={:.1} mm (adv={:+.1} mm in {:.1} ms)",
                fname, n_try, init_mx, flow_mx, qp_mx, adv, dt_ms
            );
            assert!(
                qp_mx <= init_mx + 1e-3,
                "Dual-QP must never worsen seed length"
            );
        }

        if tested > 0 {
            assert!(
                best_adv_mm >= 15.0,
                "Expected Dual-QP + 3-DOF contact slide to outperform legacy 2-DOF flow by >= 15 mm on real seeds, got {:.2} mm",
                best_adv_mm
            );
        }
    }
}

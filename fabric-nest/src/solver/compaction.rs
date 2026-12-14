//! Phase 4 (`compaction.rs`): Simultaneous Multi-Piece Separating-Axis Flow Compaction,
//! Tight-Contact Critical-Arch Keystone Torque Relaxation, and 2D NFP Cluster LNS.
//! - `compact_simultaneous_flow`: builds exact convex-part separating half-planes
//!   `n_x * (dx_j - dx_i) + n_y * (dy_j - dy_i) >= -slack` across proximate neighbors (`<= 44 mm`),
//!   solves 24 sweeps of Projected Block Gauss-Seidel under right-weighted leftward gravity
//!   (coupling `-x` compression with automatic diagonal `+-y` shear!), and verifies `0.0` overlap
//!   via backtracking line search + 1D NFP horizontal polish.
//! - `unlock_critical_arch_keystones`: extracts degree-`>= 3` load-bearing arch keystones on the
//!   tight-contact DAG (`x = 0 -> used_max_x`) and applies joint continuous `(x, y, theta)` local
//!   torque relaxation on `(keystone + contact neighbors)` followed by `compact_simultaneous_flow`.
//! - `ruin_and_recreate_nfp_cluster`: excises `14..36` connected pieces around an interior void or
//!   right-frontier jam and repacks the cavity via 2D NFP orbital contacts (`collect_orbital_contacts_2d`).

use std::collections::VecDeque;
use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use rand::rngs::StdRng;
use rand::Rng;

use crate::geom::nfp::{collect_orbital_contacts_2d, leftmost_feasible_x_nfp};
use crate::geom::{Aabb, RigidTransform, Vec2};
use crate::model::{RotationPolicy, Shape};
use crate::solver::{
    build_instance, instance_inside_sheet, instances_violate_gap, layout_used_max_x,
    translate_instance, PlacedInstance, PreparedProblem, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN,
};
use crate::spatial::SpatialIndex;

#[inline]
fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

#[inline]
fn closest_point_on_seg(p: Vec2, a: Vec2, b: Vec2) -> Vec2 {
    let ab = b - a;
    let l2 = ab.norm_sq();
    if l2 <= 1e-24 {
        return a;
    }
    let t = ((p - a).dot(ab) / l2).clamp(0.0, 1.0);
    a + ab * t
}

fn closest_point_on_poly_boundary(p: Vec2, poly: &[Vec2]) -> Vec2 {
    let n = poly.len();
    let mut best_pt = poly[0];
    let mut best_d2 = f64::INFINITY;
    for i in 0..n {
        let q = closest_point_on_seg(p, poly[i], poly[(i + 1) % n]);
        let d2 = p.dist_sq(q);
        if d2 < best_d2 {
            best_d2 = d2;
            best_pt = q;
        }
    }
    best_pt
}

/// Closest point pair `(qa on ca, qb on cb)` between two disjoint CCW convex polygon boundaries.
fn closest_points_convex_pair(ca: &[Vec2], cb: &[Vec2]) -> (Vec2, Vec2, f64) {
    let na = ca.len();
    let nb = cb.len();
    let mut best_a = ca[0];
    let mut best_b = cb[0];
    let mut best_d2 = f64::INFINITY;

    for &pa in ca {
        for j in 0..nb {
            let qb = closest_point_on_seg(pa, cb[j], cb[(j + 1) % nb]);
            let d2 = pa.dist_sq(qb);
            if d2 < best_d2 {
                best_d2 = d2;
                best_a = pa;
                best_b = qb;
            }
        }
    }
    for &pb in cb {
        for i in 0..na {
            let qa = closest_point_on_seg(pb, ca[i], ca[(i + 1) % na]);
            let d2 = qa.dist_sq(pb);
            if d2 < best_d2 {
                best_d2 = d2;
                best_a = qa;
                best_b = pb;
            }
        }
    }
    (best_a, best_b, best_d2.sqrt())
}

#[derive(Copy, Clone, Debug)]
struct SepHalfPlane {
    i: u32,
    j: u32,
    nx: f64,
    ny: f64,
    slack: f64,
}

#[inline]
fn rot_vec(v: Vec2, sin: f64, cos: f64) -> Vec2 {
    Vec2::new(cos * v.x - sin * v.y, sin * v.x + cos * v.y)
}

/// Builds world-space rotated convex parts + AABBs for each polygon instance so convex-part separating
/// hyperplanes are globally exact under pure translation.
fn build_world_convex_parts(
    prep: &PreparedProblem,
    insts: &[PlacedInstance],
) -> Vec<Vec<(Aabb, Vec<Vec2>)>> {
    insts
        .iter()
        .map(|inst| {
            let pp = &prep.pieces[inst.spec_idx];
            if pp.convex_parts_local.is_empty() {
                return Vec::new();
            }
            let (sn, cs) = inst.tf.theta.sin_cos();
            let c = inst.world_center;
            pp.convex_parts_local
                .iter()
                .map(|part| {
                    let pts: Vec<Vec2> = part.iter().map(|&v| c + rot_vec(v, sn, cs)).collect();
                    let bx = Aabb::from_points(&pts);
                    (bx, pts)
                })
                .collect()
        })
        .collect()
}

/// Appends exact separating half-plane constraints `n . (dp_j - dp_i) >= -slack` (`i < j`)
/// for all convex-part / circle pairs within `reach` mm.
fn collect_separating_half_planes(
    prep: &PreparedProblem,
    insts: &[PlacedInstance],
    world_parts: &[Vec<(Aabb, Vec<Vec2>)>],
    grid: &mut SpatialIndex,
    reach: f64,
    safe_gap: f64,
    scratch_cands: &mut Vec<usize>,
    out: &mut Vec<SepHalfPlane>,
) {
    out.clear();
    let cutoff = safe_gap + reach;
    for i in 0..insts.len() {
        let ia = &insts[i];
        grid.query(ia.aabb.expanded(cutoff), usize::MAX, scratch_cands);
        for &j in scratch_cands.iter() {
            if j <= i {
                continue;
            }
            let ib = &insts[j];
            if !ia.aabb.expanded(cutoff).intersects(ib.aabb) {
                continue;
            }
            match (
                &prep.problem.pieces[ia.spec_idx].shape,
                &prep.problem.pieces[ib.spec_idx].shape,
            ) {
                (Shape::Polygon { .. }, Shape::Polygon { .. }) => {
                    for (ba, pa) in &world_parts[i] {
                        let ba_exp = ba.expanded(cutoff);
                        if !ba_exp.intersects(ib.aabb) {
                            continue;
                        }
                        for (bb, pb) in &world_parts[j] {
                            if !ba_exp.intersects(*bb) {
                                continue;
                            }
                            let (qa, qb, dist) = closest_points_convex_pair(pa, pb);
                            if dist <= cutoff {
                                let d = qb - qa;
                                let len = d.norm();
                                let n = if len > 1e-9 {
                                    d * (1.0 / len)
                                } else {
                                    let cc = ib.world_center - ia.world_center;
                                    let cl = cc.norm().max(1e-9);
                                    cc * (1.0 / cl)
                                };
                                out.push(SepHalfPlane {
                                    i: i as u32,
                                    j: j as u32,
                                    nx: n.x,
                                    ny: n.y,
                                    slack: (dist - safe_gap).max(-0.04),
                                });
                            }
                        }
                    }
                }
                (Shape::Polygon { .. }, Shape::Circle { radius: rb }) => {
                    let c_b = ib.world_center;
                    for (ba, pa) in &world_parts[i] {
                        if !ba.expanded(cutoff + *rb).contains_point(c_b) {
                            continue;
                        }
                        let qa = closest_point_on_poly_boundary(c_b, pa);
                        let d = c_b - qa;
                        let len = d.norm();
                        let surf_dist = len - *rb;
                        if surf_dist <= cutoff && len > 1e-9 {
                            out.push(SepHalfPlane {
                                i: i as u32,
                                j: j as u32,
                                nx: d.x / len,
                                ny: d.y / len,
                                slack: (surf_dist - safe_gap).max(-0.04),
                            });
                        }
                    }
                }
                (Shape::Circle { radius: ra }, Shape::Polygon { .. }) => {
                    let c_a = ia.world_center;
                    for (bb, pb) in &world_parts[j] {
                        if !bb.expanded(cutoff + *ra).contains_point(c_a) {
                            continue;
                        }
                        let qb = closest_point_on_poly_boundary(c_a, pb);
                        let d = qb - c_a;
                        let len = d.norm();
                        let surf_dist = len - *ra;
                        if surf_dist <= cutoff && len > 1e-9 {
                            out.push(SepHalfPlane {
                                i: i as u32,
                                j: j as u32,
                                nx: d.x / len,
                                ny: d.y / len,
                                slack: (surf_dist - safe_gap).max(-0.04),
                            });
                        }
                    }
                }
                (Shape::Circle { radius: ra }, Shape::Circle { radius: rb }) => {
                    let d = ib.world_center - ia.world_center;
                    let len = d.norm();
                    let surf_dist = len - *ra - *rb;
                    if surf_dist <= cutoff && len > 1e-9 {
                        out.push(SepHalfPlane {
                            i: i as u32,
                            j: j as u32,
                            nx: d.x / len,
                            ny: d.y / len,
                            slack: (surf_dist - safe_gap).max(-0.04),
                        });
                    }
                }
            }
        }
    }
}

fn layout_is_strictly_valid_len(
    prep: &PreparedProblem,
    cand: &[PlacedInstance],
    active_l: f64,
    grid: &mut SpatialIndex,
    scratch: &mut Vec<usize>,
    margin: f64,
    safe_gap: f64,
) -> bool {
    let sheet_w = prep.problem.width;
    let check_defects = active_l <= prep.problem.length + 1e-9;
    grid.clear(cand.len() + 8);
    for (i, inst) in cand.iter().enumerate() {
        if inst.aabb.min_x < margin
            || inst.aabb.max_x > active_l - margin
            || inst.aabb.min_y < margin
            || inst.aabb.max_y > sheet_w - margin
        {
            return false;
        }
        if check_defects && !instance_inside_sheet(inst, prep, margin) {
            return false;
        }
        grid.query(inst.aabb.expanded(safe_gap), usize::MAX, scratch);
        for &j in scratch.iter() {
            if instances_violate_gap(inst, &cand[j], prep, safe_gap) {
                return false;
            }
        }
        grid.upsert(i, inst.aabb);
    }
    true
}

/// Fast left-to-right 1D NFP horizontal ray polish keeping exact `0.0` overlap inside `[0, active_l]`.
pub fn polish_leftward_nfp_rays_len(
    prep: &PreparedProblem,
    insts: &mut [PlacedInstance],
    active_l: f64,
    safe_gap: f64,
) {
    if insts.is_empty() || !prep.problem.constraints.defect_zones.is_empty() {
        return;
    }
    let sheet_l = active_l.max(prep.problem.length);
    let sheet_w = prep.problem.width;
    let margin = STAGE2_SHEET_MARGIN;
    let pad = margin + 2e-4;

    let mut order: Vec<usize> = (0..insts.len()).collect();
    order.sort_by(|&a, &b| insts[a].aabb.min_x.total_cmp(&insts[b].aabb.min_x));

    let mut grid = SpatialIndex::new(sheet_l + 200.0, sheet_w, 120.0, insts.len() + 8);
    for (idx, inst) in insts.iter().enumerate() {
        grid.upsert(idx, inst.aabb);
    }
    let mut cands = Vec::with_capacity(64);
    let mut ivs = Vec::with_capacity(64);

    for idx in order {
        let cur = &insts[idx];
        let local_box = Aabb {
            min_x: cur.aabb.min_x - cur.world_center.x,
            max_x: cur.aabb.max_x - cur.world_center.x,
            min_y: cur.aabb.min_y - cur.world_center.y,
            max_y: cur.aabb.max_y - cur.world_center.y,
        };
        let x_min = -local_box.min_x + pad;
        let cur_cx = cur.world_center.x;
        if cur_cx <= x_min + 1e-4 {
            continue;
        }

        // Query excluding `idx` itself by temporarily removing `idx` from broadphase
        grid.remove(idx);
        let opt_nx = leftmost_feasible_x_nfp(
            prep,
            &prep.nfp_cache,
            insts,
            &mut grid,
            cur.spec_idx,
            cur.tf.theta,
            local_box,
            cur.world_center.y,
            x_min,
            cur_cx,
            safe_gap,
            &mut cands,
            &mut ivs,
        );
        if let Some(nx) = opt_nx {
            if nx + 1e-4 < cur_cx {
                let moved = translate_instance(cur, cur.set_id, Vec2::new(nx - cur_cx, 0.0));
                if moved.aabb.min_x >= margin
                    && moved.aabb.max_x <= active_l - margin
                    && moved.aabb.min_y >= margin
                    && moved.aabb.max_y <= sheet_w - margin
                {
                    grid.query(moved.aabb.expanded(safe_gap), usize::MAX, &mut cands);
                    if cands
                        .iter()
                        .all(|&oid| oid == idx || !instances_violate_gap(&moved, &insts[oid], prep, safe_gap))
                    {
                        insts[idx] = moved;
                    }
                }
            }
        }
        grid.upsert(idx, insts[idx].aabb);
    }
}

/// Fast left-to-right 1D NFP horizontal ray polish keeping exact `0.0` overlap inside `[0, L]`.
pub fn polish_leftward_nfp_rays(
    prep: &PreparedProblem,
    insts: &mut [PlacedInstance],
    safe_gap: f64,
) {
    polish_leftward_nfp_rays_len(prep, insts, prep.problem.length, safe_gap);
}

/// Simultaneous Multi-Piece Separating-Axis Flow Compaction inside `[0, L] x [0, W]`.
pub fn compact_simultaneous_flow(
    prep: &PreparedProblem,
    insts: &[PlacedInstance],
    cancel: Option<&AtomicBool>,
    deadline: Instant,
) -> Vec<PlacedInstance> {
    compact_simultaneous_flow_len(prep, insts, prep.problem.length, cancel, deadline)
}

/// Simultaneous Multi-Piece Separating-Axis Flow Compaction inside `[0, active_sheet_l] x [0, W]`:
/// Solves coupled `(-x, +-y)` displacements across all pieces simultaneously so diagonal wedges
/// slide past one another into inter-row gaps while strictly preserving `0.0` overlap.
pub fn compact_simultaneous_flow_len(
    prep: &PreparedProblem,
    insts: &[PlacedInstance],
    active_sheet_l: f64,
    cancel: Option<&AtomicBool>,
    deadline: Instant,
) -> Vec<PlacedInstance> {
    let n = insts.len();
    if n == 0
        || n > 1_800
        || is_cancelled(cancel)
        || Instant::now() >= deadline
        || !prep.problem.constraints.defect_zones.is_empty()
    {
        return insts.to_vec();
    }

    let sheet_l = active_sheet_l.max(10.0);
    let sheet_w = prep.problem.width;
    let margin = STAGE2_SHEET_MARGIN;
    let safe_gap = STAGE2_SAFE_GAP;
    // Reach 44 mm > 2 * sqrt(16.5^2 + 11.0^2) = 39.66 mm guarantees unconstrained pairs cannot collide
    let reach = 44.0_f64;
    let tau_x = 16.5_f64;
    let tau_y = 11.0_f64;

    let mut cur = insts.to_vec();
    let mut grid = SpatialIndex::new(sheet_l + 240.0, sheet_w, 120.0, n + 8);
    let mut scratch_cands = Vec::with_capacity(64);
    if !layout_is_strictly_valid_len(
        prep,
        &cur,
        sheet_l,
        &mut grid,
        &mut scratch_cands,
        margin,
        safe_gap,
    ) {
        return cur;
    }

    polish_leftward_nfp_rays_len(prep, &mut cur, sheet_l, safe_gap);

    let mut planes: Vec<SepHalfPlane> = Vec::with_capacity(n * 8);
    let mut dx = vec![0.0_f64; n];
    let mut dy = vec![0.0_f64; n];
    let mut dx_lo = vec![0.0_f64; n];
    let mut dx_hi = vec![0.0_f64; n];
    let mut dy_lo = vec![0.0_f64; n];
    let mut dy_hi = vec![0.0_f64; n];
    let mut grav_w = vec![1.0_f64; n];

    for _outer in 0..3 {
        if is_cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        let used_x = layout_used_max_x(&cur).max(1.0);
        let sum_x_before: f64 = cur.iter().map(|i| i.world_center.x).sum();

        grid.clear(n + 8);
        for (idx, inst) in cur.iter().enumerate() {
            grid.upsert(idx, inst.aabb);
            dx[idx] = 0.0;
            dy[idx] = 0.0;
            dx_lo[idx] = (-tau_x).max(margin + 1e-5 - inst.aabb.min_x).min(0.0);
            dx_hi[idx] = tau_x.min(sheet_l - margin - 1e-5 - inst.aabb.max_x).max(0.0);
            dy_lo[idx] = (-tau_y).max(margin + 1e-5 - inst.aabb.min_y).min(0.0);
            dy_hi[idx] = tau_y.min(sheet_w - margin - 1e-5 - inst.aabb.max_y).max(0.0);
            let frac = (inst.aabb.max_x / used_x).clamp(0.0, 1.0);
            grav_w[idx] = 0.65 + 1.85 * frac * frac;
        }

        let world_parts = build_world_convex_parts(prep, &cur);
        collect_separating_half_planes(
            prep,
            &cur,
            &world_parts,
            &mut grid,
            reach,
            safe_gap + 0.03,
            &mut scratch_cands,
            &mut planes,
        );

        // 22 sweeps of Projected Block Gauss-Seidel with leftward gravity + 10 pure-feasibility projection sweeps
        for sw in 0..32 {
            if sw < 22 {
                let g_step = 1.15 * (1.0 - (sw as f64 / 26.0));
                for i in 0..n {
                    dx[i] = (dx[i] - g_step * grav_w[i]).clamp(dx_lo[i], dx_hi[i]);
                    dy[i] = (dy[i] * 0.97).clamp(dy_lo[i], dy_hi[i]);
                }
            }

            if sw % 2 == 0 {
                for p in &planes {
                    let i = p.i as usize;
                    let j = p.j as usize;
                    let v = p.nx * (dx[j] - dx[i]) + p.ny * (dy[j] - dy[i]) + p.slack;
                    if v < 0.0 {
                        let imp = -0.52 * v;
                        let ix = (dx[i] - imp * p.nx).clamp(dx_lo[i], dx_hi[i]);
                        let iy = (dy[i] - imp * p.ny).clamp(dy_lo[i], dy_hi[i]);
                        let rem = -(p.nx * (dx[j] - ix) + p.ny * (dy[j] - iy) + p.slack);
                        dx[i] = ix;
                        dy[i] = iy;
                        if rem > 0.0 {
                            let imp_j = 1.01 * rem;
                            dx[j] = (dx[j] + imp_j * p.nx).clamp(dx_lo[j], dx_hi[j]);
                            dy[j] = (dy[j] + imp_j * p.ny).clamp(dy_lo[j], dy_hi[j]);
                        }
                    }
                }
            } else {
                for p in planes.iter().rev() {
                    let i = p.i as usize;
                    let j = p.j as usize;
                    let v = p.nx * (dx[j] - dx[i]) + p.ny * (dy[j] - dy[i]) + p.slack;
                    if v < 0.0 {
                        let imp = -0.52 * v;
                        let jx = (dx[j] + imp * p.nx).clamp(dx_lo[j], dx_hi[j]);
                        let jy = (dy[j] + imp * p.ny).clamp(dy_lo[j], dy_hi[j]);
                        let rem = -(p.nx * (jx - dx[i]) + p.ny * (jy - dy[i]) + p.slack);
                        dx[j] = jx;
                        dy[j] = jy;
                        if rem > 0.0 {
                            let imp_i = 1.01 * rem;
                            dx[i] = (dx[i] - imp_i * p.nx).clamp(dx_lo[i], dx_hi[i]);
                            dy[i] = (dy[i] - imp_i * p.ny).clamp(dy_lo[i], dy_hi[i]);
                        }
                    }
                }
            }
        }

        // Exact validity-preserving backtracking line search
        let mut accepted = false;
        for lam in [1.0_f64, 0.72, 0.48, 0.28, 0.14] {
            let trial: Vec<PlacedInstance> = cur
                .iter()
                .enumerate()
                .map(|(i, inst)| {
                    translate_instance(inst, inst.set_id, Vec2::new(lam * dx[i], lam * dy[i]))
                })
                .collect();
            let new_used = layout_used_max_x(&trial);
            let new_sum_x: f64 = trial.iter().map(|i| i.world_center.x).sum();
            if (new_used <= used_x + 1e-4 && new_sum_x + 0.5 < sum_x_before)
                || new_used + 0.05 < used_x
            {
                if layout_is_strictly_valid_len(
                    prep,
                    &trial,
                    sheet_l,
                    &mut grid,
                    &mut scratch_cands,
                    margin,
                    safe_gap,
                ) {
                    cur = trial;
                    polish_leftward_nfp_rays_len(prep, &mut cur, sheet_l, safe_gap);
                    accepted = true;
                    break;
                }
            }
        }
        if !accepted {
            break;
        }
    }

    cur
}

/// Traces the Tight-Contact Critical Graph (`slack <= 0.30 mm`) from `x = 0` to `used_max_x`,
/// unlocks degree-`>= 3` load-bearing arch keystones via joint continuous `(x, y, theta)` torque
/// relaxation with their contact neighbors, and cascades unlocked slack via `compact_simultaneous_flow`.
pub fn unlock_critical_arch_keystones(
    prep: &PreparedProblem,
    insts: &mut Vec<PlacedInstance>,
    rng: &mut StdRng,
    cancel: Option<&AtomicBool>,
    deadline: Instant,
) -> bool {
    let n = insts.len();
    if n < 4
        || n > 900
        || is_cancelled(cancel)
        || Instant::now() >= deadline
        || !matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous)
        || !prep.problem.constraints.defect_zones.is_empty()
    {
        return false;
    }

    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let margin = STAGE2_SHEET_MARGIN;
    let safe_gap = STAGE2_SAFE_GAP;
    let orig_max_x = layout_used_max_x(insts);

    let mut grid = SpatialIndex::new(sheet_l + 240.0, sheet_w, 120.0, n + 8);
    for (idx, inst) in insts.iter().enumerate() {
        grid.upsert(idx, inst.aabb);
    }
    let mut scratch_cands = Vec::with_capacity(64);
    let world_parts = build_world_convex_parts(prep, insts);
    let mut planes = Vec::with_capacity(n * 4);
    collect_separating_half_planes(
        prep,
        insts,
        &world_parts,
        &mut grid,
        2.5,
        safe_gap,
        &mut scratch_cands,
        &mut planes,
    );

    // Build undirected tight-contact adjacency (`slack <= 0.35 mm`)
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n];
    for p in &planes {
        if p.slack <= 0.35 {
            let u = p.i as usize;
            let v = p.j as usize;
            if !adj[u].contains(&v) {
                adj[u].push(v);
                adj[v].push(u);
            }
        }
    }

    // Forward BFS from left wall (`min_x <= margin + 2.0`) & backward BFS from right frontier (`max_x >= orig_max_x - 16.0`)
    let mut from_left = vec![false; n];
    let mut from_right = vec![false; n];
    let mut q = VecDeque::with_capacity(n);

    for (i, inst) in insts.iter().enumerate() {
        if inst.aabb.min_x <= margin + 2.0 {
            from_left[i] = true;
            q.push_back(i);
        }
    }
    while let Some(u) = q.pop_front() {
        let ux = insts[u].world_center.x;
        for &v in &adj[u] {
            if !from_left[v] && insts[v].world_center.x + 35.0 >= ux {
                from_left[v] = true;
                q.push_back(v);
            }
        }
    }

    for (i, inst) in insts.iter().enumerate() {
        if inst.aabb.max_x >= orig_max_x - 16.0 {
            from_right[i] = true;
            q.push_back(i);
        }
    }
    while let Some(u) = q.pop_front() {
        let ux = insts[u].world_center.x;
        for &v in &adj[u] {
            if !from_right[v] && insts[v].world_center.x <= ux + 35.0 {
                from_right[v] = true;
                q.push_back(v);
            }
        }
    }

    let mut keystones: Vec<(usize, usize)> = (0..n)
        .filter(|&i| from_left[i] && from_right[i] && adj[i].len() >= 2)
        .map(|i| (adj[i].len(), i))
        .collect();
    if keystones.is_empty() {
        return false;
    }
    keystones.sort_by(|a, b| b.0.cmp(&a.0));
    keystones.truncate(5);

    let mut any_unlocked = false;
    let mut is_group = vec![false; n];
    let mut ivs = Vec::with_capacity(48);

    for &(_, k_idx) in &keystones {
        if is_cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        let mut group = Vec::with_capacity(5);
        group.push(k_idx);
        for &nb in adj[k_idx].iter().take(4) {
            group.push(nb);
        }
        for &g in &group {
            is_group[g] = true;
        }

        grid.clear(n + 8);
        for (i, inst) in insts.iter().enumerate() {
            if !is_group[i] {
                grid.upsert(i, inst.aabb);
            }
        }

        let base_group: Vec<PlacedInstance> = group.iter().map(|&g| insts[g].clone()).collect();
        let base_score: f64 = base_group
            .iter()
            .map(|i| i.world_center.x + 0.35 * i.aabb.max_x)
            .sum();
        let mut best_group = base_group.clone();
        let mut best_score = base_score;

        for step in 0..28 {
            let rot_scale = if step < 14 { 0.38 } else { 0.12 }; // ~22 deg -> ~7 deg
            let mut trial_group = best_group.clone();
            let mut all_ok = true;

            for m_pos in 0..trial_group.len() {
                let cur_m = &trial_group[m_pos];
                let dth = if m_pos == 0 {
                    rng.gen_range(-rot_scale..rot_scale)
                } else {
                    rng.gen_range(-0.5 * rot_scale..0.5 * rot_scale)
                };
                let dy = rng.gen_range(-8.0..8.0);
                let new_th = (cur_m.tf.theta + dth).rem_euclid(TAU);
                let pp = &prep.pieces[cur_m.spec_idx];
                let proto = build_instance(
                    prep,
                    cur_m.spec_idx,
                    cur_m.set_id,
                    RigidTransform::around_pivot(new_th, pp.pivot, Vec2::ZERO),
                );
                let pad = margin + 2e-4;
                let y_lo = -proto.aabb.min_y + pad;
                let y_hi = (sheet_w - pad - proto.aabb.max_y).max(y_lo);
                if proto.aabb.height() + 2.0 * pad > sheet_w {
                    all_ok = false;
                    break;
                }
                let py = (cur_m.world_center.y + dy).clamp(y_lo, y_hi);
                let x_min = -proto.aabb.min_x + pad;
                let x_max = (cur_m.world_center.x + 6.0).min(sheet_l - pad - proto.aabb.max_x);
                if x_min > x_max {
                    all_ok = false;
                    break;
                }

                // 1D NFP ray against frozen layout
                let Some(mut px) = leftmost_feasible_x_nfp(
                    prep,
                    &prep.nfp_cache,
                    insts,
                    &mut grid,
                    cur_m.spec_idx,
                    new_th,
                    proto.aabb,
                    py,
                    x_min,
                    x_max,
                    safe_gap,
                    &mut scratch_cands,
                    &mut ivs,
                ) else {
                    all_ok = false;
                    break;
                };

                // Also push past earlier members `0..m_pos` of `trial_group` using exact NFP intervals
                for prev_m in trial_group.iter().take(m_pos) {
                    let nfp = prep.nfp_cache.get_or_compute(
                        prep,
                        prev_m.spec_idx,
                        prev_m.tf.theta,
                        cur_m.spec_idx,
                        new_th,
                        safe_gap,
                    );
                    let rdy = py - prev_m.world_center.y;
                    for part in &nfp.parts {
                        if let Some((xl, xr)) = part.forbidden_x_at_y(rdy) {
                            let lo = prev_m.world_center.x + xl;
                            let hi = prev_m.world_center.x + xr;
                            if px > lo - 1e-7 && px < hi {
                                px = hi;
                            }
                        }
                    }
                }
                if px > x_max {
                    all_ok = false;
                    break;
                }

                let cand = translate_instance(&proto, cur_m.set_id, Vec2::new(px, py));
                if !instance_inside_sheet(&cand, prep, margin) {
                    all_ok = false;
                    break;
                }
                grid.query(cand.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
                let frozen_ok = scratch_cands
                    .iter()
                    .all(|&oid| is_group[oid] || !instances_violate_gap(&cand, &insts[oid], prep, safe_gap));
                let group_ok = trial_group
                    .iter()
                    .take(m_pos)
                    .all(|pm| !instances_violate_gap(&cand, pm, prep, safe_gap));
                if !frozen_ok || !group_ok {
                    all_ok = false;
                    break;
                }
                trial_group[m_pos] = cand;
            }

            if all_ok {
                let sc: f64 = trial_group
                    .iter()
                    .map(|i| i.world_center.x + 0.35 * i.aabb.max_x)
                    .sum();
                if sc + 0.25 < best_score {
                    best_score = sc;
                    best_group = trial_group;
                }
            }
        }

        for &g in &group {
            is_group[g] = false;
        }
        if best_score + 0.25 < base_score {
            for (pos, &g) in group.iter().enumerate() {
                insts[g] = best_group[pos].clone();
            }
            any_unlocked = true;
        }
    }

    if any_unlocked && Instant::now() < deadline {
        *insts = compact_simultaneous_flow(prep, insts, cancel, deadline);
    }
    any_unlocked || layout_used_max_x(insts) + 0.05 < orig_max_x
}

/// Excises `cluster_size` (`12..36`) pieces closest to `focus_pt` and repacks the cavity via
/// 2D NFP orbital contacts + continuous tangent angles, returning a valid layout if improved.
pub fn ruin_and_recreate_nfp_cluster(
    prep: &PreparedProblem,
    insts: &[PlacedInstance],
    active_len: f64,
    cluster_size: usize,
    focus_pt: Vec2,
    rng: &mut StdRng,
    cancel: Option<&AtomicBool>,
    deadline: Instant,
) -> Option<Vec<PlacedInstance>> {
    let n = insts.len();
    if n < 6
        || cluster_size < 3
        || is_cancelled(cancel)
        || Instant::now() >= deadline
        || !prep.problem.constraints.defect_zones.is_empty()
    {
        return None;
    }

    let k = cluster_size.min(n * 3 / 5).clamp(3, 36);
    let mut by_dist: Vec<(f64, usize)> = insts
        .iter()
        .enumerate()
        .map(|(i, inst)| (inst.world_center.dist_sq(focus_pt), i))
        .collect();
    by_dist.sort_by(|a, b| a.0.total_cmp(&b.0));

    let mut excised_mask = vec![false; n];
    let mut excised: Vec<(f64, usize, usize, f64)> = Vec::with_capacity(k);
    let mut cav_box = Aabb::EMPTY;
    for &(_, idx) in by_dist.iter().take(k) {
        excised_mask[idx] = true;
        cav_box = cav_box.union(insts[idx].aabb);
        let s = insts[idx].spec_idx;
        let prio = prep.pieces[s].area * rng.gen_range(0.88..1.12);
        excised.push((prio, s, insts[idx].set_id, insts[idx].tf.theta));
    }

    let sheet_w = prep.problem.width;
    let max_len = active_len.min(prep.problem.length);
    let margin = STAGE2_SHEET_MARGIN;
    let pad = margin + 3e-4;
    let safe_gap = STAGE2_SAFE_GAP;
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);

    let mut placed: Vec<PlacedInstance> = Vec::with_capacity(n);
    let mut grid = SpatialIndex::new(max_len + 200.0, sheet_w, 120.0, n + 8);
    for (i, inst) in insts.iter().enumerate() {
        if !excised_mask[i] {
            let id = placed.len();
            grid.upsert(id, inst.aabb);
            placed.push(inst.clone());
        }
    }

    // Order excised pieces deterministically by pre-jittered area descending
    excised.sort_by(|a, b| b.0.total_cmp(&a.0));

    let mut scratch_cands = Vec::with_capacity(64);
    let mut scratch_ivs = Vec::with_capacity(64);
    let mut contacts = Vec::with_capacity(36);

    for (_, spec_idx, set_id, orig_th) in excised {
        if is_cancelled(cancel) || Instant::now() >= deadline {
            return None;
        }
        let pp = &prep.pieces[spec_idx];
        let mut angs = Vec::with_capacity(7);
        angs.push(orig_th);
        if continuous {
            angs.push((orig_th + rng.gen_range(-0.12..0.12)).rem_euclid(TAU));
            for &ca in pp.continuous_pair_angles.iter().take(2) {
                if !angs.iter().any(|&e| (e - ca).abs() < 0.03) {
                    angs.push(ca);
                }
            }
        }
        for &a in pp.candidate_angles.iter().take(4) {
            if angs.len() >= 7 {
                break;
            }
            if !angs.iter().any(|&e| (e - a).abs() < 0.03) {
                angs.push(a);
            }
        }

        let mut best_cand: Option<(f64, PlacedInstance)> = None;
        for &th in &angs {
            if Instant::now() >= deadline {
                return None;
            }
            let proto = build_instance(
                prep,
                spec_idx,
                set_id,
                RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
            );
            if proto.aabb.width() + 2.0 * pad > max_len || proto.aabb.height() + 2.0 * pad > sheet_w
            {
                continue;
            }
            let reach_pad = proto.aabb.width().max(proto.aabb.height()) + 75.0;
            let region = Aabb {
                min_x: (cav_box.min_x - 45.0).max(pad),
                min_y: (cav_box.min_y - reach_pad).max(pad),
                max_x: (cav_box.max_x + reach_pad).min(max_len - pad),
                max_y: (cav_box.max_y + reach_pad).min(sheet_w - pad),
            };
            grid.query(region.expanded(safe_gap + 2.0), usize::MAX, &mut scratch_cands);
            let mut obs_snap = scratch_cands.clone();
            if obs_snap.len() > 18 {
                obs_snap.sort_by(|&a, &b| {
                    placed[a]
                        .world_center
                        .dist_sq(focus_pt)
                        .total_cmp(&placed[b].world_center.dist_sq(focus_pt))
                });
                obs_snap.truncate(18);
            }
            collect_orbital_contacts_2d(
                prep,
                &prep.nfp_cache,
                &placed,
                &obs_snap,
                spec_idx,
                th,
                proto.aabb,
                region,
                safe_gap,
                16,
                &mut contacts,
            );

            for &pt in &contacts {
                let mut px = pt.x;
                let x_min = -proto.aabb.min_x + pad;
                if let Some(nx) = leftmost_feasible_x_nfp(
                    prep,
                    &prep.nfp_cache,
                    &placed,
                    &mut grid,
                    spec_idx,
                    th,
                    proto.aabb,
                    pt.y,
                    x_min,
                    px,
                    safe_gap,
                    &mut scratch_cands,
                    &mut scratch_ivs,
                ) {
                    px = nx;
                }
                let cand = translate_instance(&proto, set_id, Vec2::new(px, pt.y));
                if cand.aabb.min_x < margin
                    || cand.aabb.max_x > max_len - margin
                    || cand.aabb.min_y < margin
                    || cand.aabb.max_y > sheet_w - margin
                {
                    continue;
                }
                grid.query(cand.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
                if scratch_cands
                    .iter()
                    .all(|&oid| !instances_violate_gap(&cand, &placed[oid], prep, safe_gap))
                {
                    let wall_d = (cand.aabb.min_y - margin)
                        .min((sheet_w - margin - cand.aabb.max_y).max(0.0));
                    let score = cand.aabb.max_x + 0.04 * cand.world_center.x + 0.015 * wall_d;
                    if best_cand.as_ref().is_none_or(|(bs, _)| score < *bs) {
                        best_cand = Some((score, cand));
                    }
                }
            }
        }

        let Some((_, win_inst)) = best_cand else {
            return None;
        };
        let id = placed.len();
        grid.upsert(id, win_inst.aabb);
        placed.push(win_inst);
    }

    if placed.len() == n {
        polish_leftward_nfp_rays(prep, &mut placed, safe_gap);
        Some(placed)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem_str;
    use crate::solver::instances_to_solution;
    use crate::verifier::verify_solution;

    #[test]
    fn simultaneous_flow_unlocks_diagonal_wedge_jam_where_single_piece_x_stalls() {
        // Two left-facing diagonal triangles forming a V-pocket `(y = 0..100, y = 84..184)`
        // and a right wedge whose tip sits slightly off-center at `y = 95`, touching the upper triangle's
        // slanted hypotenuse so pure `-x` motion (dy = 0) moves `0.0 mm`, whereas coupled `(-dx, -dy)` slides
        // down the hypotenuse deep into the V-pocket!
        let json = r#"{
            "L": 600, "W": 220,
            "pieces": [
                {"id": "BASE_TRI", "quantity": 2, "vertices": [[0,0],[120,0],[20,90]]},
                {"id": "NOSE", "quantity": 1, "vertices": [[0,40],[110,0],[110,80]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());

        // Place two BASE_TRIs vertically separated at left, and NOSE jammed against upper BASE_TRI's slant
        let t_bot = build_instance(&prep, 0, 1, RigidTransform::new(0.0, 1.0, 2.0));
        let t_top = build_instance(&prep, 0, 1, RigidTransform::new(0.0, 1.0, 118.0));
        // Upper triangle has bottom edge y = 118 (`x in [1, 121]`); NOSE at y_shift = 42 puts its top slope grazing (121, 118)!
        let nose = build_instance(&prep, 1, 1, RigidTransform::new(0.0, 118.0, 46.0));
        // Snap NOSE purely in `-x` (dy = 0) first so 1D `-x` alone is 100% exhausted!
        let mut init = vec![t_bot, t_top, nose];
        polish_leftward_nfp_rays(&prep, &mut init, STAGE2_SAFE_GAP);
        let x_after_1d_only = init[2].aabb.max_x;

        let flowed = compact_simultaneous_flow(
            &prep,
            &init,
            None,
            Instant::now() + std::time::Duration::from_secs(3),
        );
        let x_after_flow = layout_used_max_x(&flowed);
        let sol = instances_to_solution(&prep, &flowed);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.n == 1, "flowed layout must stay 100% valid: {:?}", rep.errors);
        assert!(
            x_after_flow + 8.0 < x_after_1d_only,
            "expected coupled (-dx, -dy) simultaneous flow to slide wedge >= 8 mm past 1D-jammed x={x_after_1d_only:.2}, got {x_after_flow:.2}"
        );
    }
}

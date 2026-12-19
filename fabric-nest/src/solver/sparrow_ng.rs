use std::f64::consts::TAU;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::cde::layout::{CdeLayout, CompiledProblem, FastGls};
use crate::cde::rot_bank::Vec2f;
use crate::geom::Vec2;
use crate::model::Solution;
use crate::solver::nfp_blf::{
    inject_fillers_into_cavities, pack_multi_order_best, place_single_ifp_blf,
};
use crate::solver::profile::{PieceRole, SetProfile};
use crate::solver::{
    build_instance, instances_to_solution, PlacedInstance, PreparedProblem, STAGE2_SHEET_MARGIN,
};
use crate::verifier::verify_solution;

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

#[inline]
fn safe_clamp(val: f32, lo: f32, hi: f32) -> f32 {
    if lo <= hi {
        val.clamp(lo, hi)
    } else {
        0.5 * (lo + hi)
    }
}

/// Simultaneous-style 3-DOF (`dx, dy, d_theta`) multi-piece Gauss-Seidel compaction on a strictly feasible
/// `CdeLayout`. Combines leftward contact sliding, diagonal `+-y` shear sliding, and coupled micro-rotations
/// (`+-0.9 deg`, `+-2.5 deg`) to unlock arches while preserving `0.0` collision at every step.
pub fn compact_3dof_linearized(
    cde: &mut CdeLayout<'_>,
    allow_continuous_rot: bool,
    sweeps: usize,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> f32 {
    if cde.is_empty() || cde.periodic_x.is_some() {
        return cde.used_max_x();
    }
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;
    let mut order: Vec<u16> = (0..cde.len() as u16)
        .filter(|&i| cde.hot[i as usize].active)
        .collect();

    for sw in 0..sweeps {
        if cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        // Sort left-to-right so leftmost pieces settle first and open room for right neighbors
        order.sort_unstable_by(|&a, &b| {
            cde.meta[a as usize]
                .raw_aabb
                .min_x
                .total_cmp(&cde.meta[b as usize].raw_aabb.min_x)
        });

        let mut total_gain = 0.0f32;
        for &id in &order {
            let u = id as usize;
            let cur_tx = cde.hot[u].tx;
            let cur_ty = cde.hot[u].ty;
            let entry = *cde.entry_of(u);
            let min_tx = margin - entry.raw_aabb.min_x;

            // 1. Direct leftward slide-to-contact
            let mut best_pos = if cur_tx > min_tx + 0.02 {
                cde.slide_to_contact(
                    &entry,
                    Vec2f::new(cur_tx, cur_ty),
                    Vec2f::new((cur_tx - 160.0).max(min_tx), cur_ty),
                    Some(id),
                    7,
                )
            } else {
                Vec2f::new(cur_tx, cur_ty)
            };

            // 2. Coupled diagonal shear (`-x` + `+-y`) to slide down/up inclined ramps
            let lo_y = margin - entry.raw_aabb.min_y;
            let hi_y = (w - margin) - entry.raw_aabb.max_y;
            if lo_y <= hi_y {
                for dy_dir in [-26.0f32, 26.0f32] {
                    let target_y = safe_clamp(best_pos.y + dy_dir, lo_y, hi_y);
                    let target_x = (best_pos.x - 42.0).max(min_tx);
                    let diag = cde.slide_to_contact(
                        &entry,
                        best_pos,
                        Vec2f::new(target_x, target_y),
                        Some(id),
                        6,
                    );
                    if diag.x + 0.01 < best_pos.x {
                        best_pos = diag;
                    }
                }
            }

            if (best_pos.x - cur_tx).abs() > 1e-3 || (best_pos.y - cur_ty).abs() > 1e-3 {
                total_gain += (cur_tx - best_pos.x).max(0.0);
                let rot_idx = cde.hot[u].rot_idx;
                if rot_idx != u16::MAX {
                    cde.move_to_rot(id, rot_idx, best_pos.x, best_pos.y);
                } else {
                    let th = cde.meta[u].theta_rad;
                    cde.move_to_angle(id, th, best_pos.x, best_pos.y);
                }
            }

            // 3. Coupled 3-DOF micro-rotation torque unlock (`d_theta` + leftward slide) on even sweeps
            let spec_idx = cde.hot[u].spec_idx as usize;
            if allow_continuous_rot
                && sw % 2 == 0
                && !cde.compiled.pieces[spec_idx].is_circle
                && !cde.compiled.pieces[spec_idx].is_discrete_rot
            {
                let base_th = cde.meta[u].theta_rad;
                let bx = cde.hot[u].tx;
                let by = cde.hot[u].ty;
                let cur_right = cde.meta[u].raw_aabb.max_x;
                for &d_ang in &[-0.022_f64, 0.022, -0.055, 0.055] {
                    let cand_th = (base_th + d_ang).rem_euclid(TAU);
                    let cand_e = cde.compiled.pieces[spec_idx].entry_at_angle(cand_th);
                    let clo_y = margin - cand_e.raw_aabb.min_y;
                    let chi_y = (w - margin) - cand_e.raw_aabb.max_y;
                    if clo_y > chi_y {
                        continue;
                    }
                    let cy = safe_clamp(by, clo_y, chi_y);
                    let cx_min = margin - cand_e.raw_aabb.min_x;
                    let cx = bx.max(cx_min);
                    if !cde.collides_entry(&cand_e, cx, cy, Some(id)) {
                        let slid = cde.slide_to_contact(
                            &cand_e,
                            Vec2f::new(cx, cy),
                            Vec2f::new((cx - 32.0).max(cx_min), cy),
                            Some(id),
                            5,
                        );
                        if slid.x + cand_e.raw_aabb.max_x + 0.08 < cur_right {
                            total_gain += cur_right - (slid.x + cand_e.raw_aabb.max_x);
                            cde.move_to_angle(id, cand_th, slid.x, slid.y);
                            break;
                        }
                    }
                }
            }
        }
        if total_gain < 0.05 {
            break;
        }
    }
    cde.used_max_x()
}

/// Converts a strictly feasible `CdeLayout` (`active_len <= sheet_l`) into exact `f64` `PlacedInstance`s
/// and verifies 100% contest compliance via `verify_solution`.
pub fn export_verified_solution(
    cde: &CdeLayout<'_>,
    prep: &PreparedProblem,
    expected_n: usize,
) -> Option<(Vec<PlacedInstance>, Solution)> {
    let tfs = cde.export_exact_transforms();
    if tfs.len() != expected_n * prep.pieces_per_set {
        return None;
    }
    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let margin = STAGE2_SHEET_MARGIN;
    let mut insts = Vec::with_capacity(tfs.len());

    for (spec_idx, set_id, mut tf) in tfs {
        let mut inst = build_instance(prep, spec_idx, set_id, tf);
        // Clamp any micro `f32 -> f64` boundary grazing (`<= 2e-3 mm`) strictly inside `[margin, L-margin] x [margin, W-margin]`
        let mut shift = Vec2::ZERO;
        if inst.aabb.min_x < margin {
            shift.x = margin - inst.aabb.min_x;
        } else if inst.aabb.max_x > sheet_l - margin {
            shift.x = (sheet_l - margin) - inst.aabb.max_x;
        }
        if inst.aabb.min_y < margin {
            shift.y = margin - inst.aabb.min_y;
        } else if inst.aabb.max_y > sheet_w - margin {
            shift.y = (sheet_w - margin) - inst.aabb.max_y;
        }
        if shift.norm_sq() > 0.0 {
            tf.tx += shift.x;
            tf.ty += shift.y;
            inst = build_instance(prep, spec_idx, set_id, tf);
        }
        insts.push(inst);
    }

    let sol = instances_to_solution(prep, &insts);
    let rep = verify_solution(&prep.problem, &sol);
    if rep.valid && rep.n == expected_n {
        Some((insts, sol))
    } else {
        None
    }
}

/// Largest boundary loss of a frozen item that `optimize_cde_strip` ignores (~0.004 mm past `sheet_margin`).
const FROZEN_EDGE_EPS: f32 = 0.01;

/// Boundary loss of frozen item `i` when it is a micro edge graze (seed pieces flush with the sheet edge, f32
/// rounding); 0 otherwise. Frozen items cannot fix it, so it would block success forever (report v13.5 §16).
fn frozen_edge_residue(cde: &CdeLayout<'_>, i: usize) -> f32 {
    let e = *cde.entry_of(i);
    let b = cde.boundary_and_defect_loss(&e, cde.hot[i].tx, cde.hot[i].ty);
    if b <= FROZEN_EDGE_EPS {
        b
    } else {
        0.0
    }
}

/// `is_strictly_feasible`, except frozen items may keep a micro edge graze; `export_verified_solution` clamps it
/// and `verify_solution` stays the final gate.
fn feasible_mod_frozen_edge(cde: &mut CdeLayout<'_>, frozen_mask: Option<&[bool]>) -> bool {
    let Some(mask) = frozen_mask else {
        return cde.is_strictly_feasible();
    };
    for i in 0..cde.len() {
        if !cde.hot[i].active {
            continue;
        }
        let residue = if mask.get(i).copied().unwrap_or(false) {
            frozen_edge_residue(cde, i)
        } else {
            0.0
        };
        let collides = if residue > 0.0 {
            cde.item_loss_and_boost(i as u16, None) > residue
        } else {
            let e = *cde.entry_of(i);
            let (tx, ty) = (cde.hot[i].tx, cde.hot[i].ty);
            cde.collides_entry(&e, tx, ty, Some(i as u16))
        };
        if collides {
            return false;
        }
    }
    true
}

/// Core `Sparrow-NG` optimizer on an arbitrary `CdeLayout` (supports bounded sheets, periodic X-cylinders,
/// frozen crystal cores via `frozen_mask`, Macro-only skeletons, and full heterogeneous sets).
/// Returns `true` as soon as a strictly collision-free state is achieved at `cde.active_len <= target_len`.
#[allow(clippy::too_many_arguments)]
pub fn optimize_cde_strip(
    cde: &mut CdeLayout<'_>,
    profile: &SetProfile,
    prep: &PreparedProblem,
    frozen_mask: Option<&[bool]>,
    target_len: f32,
    compression_mode: bool,
    seed: u64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> bool {
    let n_items = cde.len();
    if n_items == 0 {
        return true;
    }
    let is_movable = |cde: &CdeLayout<'_>, i: usize| -> bool {
        cde.hot[i].active && frozen_mask.is_none_or(|m| !m.get(i).copied().unwrap_or(false))
    };

    let mut rng = StdRng::seed_from_u64(seed);
    let mut gls = FastGls::new();
    let mut stall_age = vec![0u16; n_items];
    let mut item_loss = vec![0.0f32; n_items];
    let est_sets = (n_items / prep.pieces_per_set.max(1)).max(1);
    let is_frozen_crystal_band = frozen_mask.is_some()
        && profile.classify_group(est_sets) == crate::solver::profile::SetGroup::CrystalBand;
    let allow_cont = !profile.is_discrete_rot;

    let margin = cde.compiled.sheet_margin;

    let mut best_feasible_snap: Option<(f32, Vec<(u16, u16, f64, f32, f32)>)> = None;
    let snapshot_state = |cde: &CdeLayout<'_>| -> Vec<(u16, u16, f64, f32, f32)> {
        (0..cde.len())
            .map(|i| {
                (
                    cde.hot[i].rot_idx,
                    cde.hot[i].custom_slot,
                    cde.meta[i].theta_rad,
                    cde.hot[i].tx,
                    cde.hot[i].ty,
                )
            })
            .collect()
    };
    let restore_state = |cde: &mut CdeLayout<'_>, snap: &[(u16, u16, f64, f32, f32)]| {
        for (i, &(r_idx, _, th, tx, ty)) in snap.iter().enumerate() {
            if !cde.hot[i].active {
                continue;
            }
            if r_idx != u16::MAX {
                cde.move_to_rot(i as u16, r_idx, tx, ty);
            } else {
                cde.move_to_angle(i as u16, th, tx, ty);
            }
        }
    };

    let shrink_layout_to = |cde: &mut CdeLayout<'_>, new_len: f32| {
        let old_len = cde.active_len.max(new_len + 1e-3);
        cde.active_len = new_len;
        if let Some(_p) = cde.periodic_x {
            let ratio = new_len / old_len;
            cde.periodic_x = Some(new_len);
            for i in 0..cde.len() {
                if !is_movable(cde, i) {
                    continue;
                }
                let nx = cde.hot[i].tx * ratio;
                let ny = cde.hot[i].ty;
                let r = cde.hot[i].rot_idx;
                if r != u16::MAX {
                    cde.move_to_rot(i as u16, r, nx, ny);
                } else {
                    cde.move_to_angle(i as u16, cde.meta[i].theta_rad, nx, ny);
                }
            }
        } else {
            // Tail push + gentle rightmost 35% proportional squeeze (preserves left interlocking cores!)
            let tail_start = new_len * 0.65;
            for i in 0..cde.len() {
                if !cde.hot[i].active || frozen_mask.is_some_and(|m| m.get(i).copied().unwrap_or(false)) {
                    continue;
                }
                let rb_min = cde.meta[i].raw_aabb.min_x - cde.hot[i].tx;
                let rb_max = cde.meta[i].raw_aabb.max_x - cde.hot[i].tx;
                let lo_x = margin - rb_min;
                let hi_x = (new_len - margin) - rb_max;
                if lo_x > hi_x {
                    continue;
                }
                let mut nx = cde.hot[i].tx;
                if nx > tail_start && old_len > tail_start + 1.0 {
                    let frac = ((nx - tail_start) / (old_len - tail_start)).clamp(0.0, 1.0);
                    nx = tail_start + frac * (new_len - tail_start).max(0.0);
                }
                nx = nx.clamp(lo_x, hi_x);
                if (nx - cde.hot[i].tx).abs() > 1e-4 {
                    let ny = cde.hot[i].ty;
                    let r = cde.hot[i].rot_idx;
                    if r != u16::MAX {
                        cde.move_to_rot(i as u16, r, nx, ny);
                    } else {
                        cde.move_to_angle(i as u16, cde.meta[i].theta_rad, nx, ny);
                    }
                }
            }
        }
    };

    let mut sweeps_since_drop = 0u32;
    let mut min_sweep_loss = f32::INFINITY;
    let mut outer_iter = 0u32;

    while !cancelled(cancel) && Instant::now() < deadline {
        outer_iter += 1;

        // Refresh per-item raw losses + boost GLS weights on colliding pairs
        let mut total_raw = 0.0f32;
        let mut colliding_ids: Vec<u16> = Vec::with_capacity(64);
        let boost_delta = if sweeps_since_drop > 6 { 0.55 } else { 0.28 };
        for i in 0..n_items {
            if !cde.hot[i].active {
                item_loss[i] = 0.0;
                continue;
            }
            let mut l = cde.item_loss_and_boost(i as u16, Some((&mut gls, boost_delta)));
            if l > 0.0 && !is_movable(cde, i) {
                l = (l - frozen_edge_residue(cde, i)).max(0.0);
            }
            item_loss[i] = l;
            if l > 0.0 {
                total_raw += l;
                stall_age[i] = stall_age[i].saturating_add(1);
                if is_movable(cde, i) {
                    colliding_ids.push(i as u16);
                }
            } else {
                stall_age[i] = 0;
            }
        }

        // Strict feasibility reached at current `active_len`!
        if total_raw == 0.0 && feasible_mod_frozen_edge(cde, frozen_mask) {
            if cde.periodic_x.is_none() {
                if frozen_mask.is_none() {
                    compact_3dof_linearized(
                        cde,
                        allow_cont,
                        3,
                        (Instant::now() + Duration::from_millis(24)).min(deadline),
                        cancel,
                    );
                }
                if !is_frozen_crystal_band {
                    crate::solver::qp_compact::compact_cde_3dof_qp(
                        cde,
                        allow_cont,
                        frozen_mask,
                        3,
                        (Instant::now() + Duration::from_millis(28)).min(deadline),
                        cancel,
                    );
                }
                let tight_used = cde.used_max_x();
                if tight_used < cde.active_len {
                    cde.active_len = tight_used.max(target_len);
                }
            }

            let achieved = cde.active_len;
            if best_feasible_snap.as_ref().is_none_or(|(bl, _)| achieved < *bl) {
                best_feasible_snap = Some((achieved, snapshot_state(cde)));
            }
            if achieved <= target_len + 1e-3 {
                cde.active_len = target_len;
                if feasible_mod_frozen_edge(cde, frozen_mask) {
                    return true;
                }
            }

            // Shrink `active_len` toward `target_len`
            let excess = cde.active_len - target_len;
            let step_pct = if compression_mode {
                0.0025
            } else if excess <= 0.004 * target_len {
                0.0040
            } else {
                0.0135
            };
            let next_len = if excess <= 0.003 * target_len {
                target_len
            } else {
                (cde.active_len * (1.0 - step_pct)).max(target_len)
            };
            shrink_layout_to(cde, next_len);
            gls.decay(0.65);
            sweeps_since_drop = 0;
            min_sweep_loss = f32::INFINITY;
            continue;
        }

        if total_raw + 0.05 < min_sweep_loss {
            min_sweep_loss = total_raw;
            sweeps_since_drop = 0;
        } else {
            sweeps_since_drop += 1;
        }

        if outer_iter.is_multiple_of(8) {
            gls.decay(0.84);
        }

        // Simultaneous 3-DOF Dual-QP Overlap Separation when jammed in shallow micro-overlap (`< 45 mm`)
        if !is_frozen_crystal_band
            && (sweeps_since_drop == 14 || sweeps_since_drop == 21)
            && total_raw < 45.0
            && !colliding_ids.is_empty()
            && cde.periodic_x.is_none()
        {
            let sep_dl = (Instant::now() + Duration::from_millis(14)).min(deadline);
            if crate::solver::qp_compact::separate_cde_3dof_qp(
                cde,
                allow_cont,
                frozen_mask,
                sep_dl,
                cancel,
            ) {
                continue;
            }
        }

        // Windowed Ruin & Recreate + Breathing when jammed for 22+ sweeps
        if sweeps_since_drop >= 22 && !colliding_ids.is_empty() {
            if sweeps_since_drop >= 46 {
                // Breathing: restore best feasible snapshot (if close), expand +0.35%, and disrupt bottleneck window
                if let Some((bf_len, ref snap)) = best_feasible_snap {
                    if bf_len <= cde.active_len * 1.03 {
                        restore_state(cde, snap);
                        let breath_len = (bf_len * 1.0035).max(target_len);
                        cde.active_len = breath_len;
                        if cde.periodic_x.is_some() {
                            cde.periodic_x = Some(breath_len);
                        }
                    }
                }
                gls.clear();
                sweeps_since_drop = 0;
                min_sweep_loss = f32::INFINITY;
            } else if let Some(&pivot_id) = colliding_ids
                .iter()
                .max_by(|&&a, &&b| item_loss[a as usize].total_cmp(&item_loss[b as usize]))
            {
                // Ruin & Recreate 10..22 movable pieces around worst colliding hotspot
                let hx = cde.hot[pivot_id as usize].tx;
                let hy = cde.hot[pivot_id as usize].ty;

                let mut near: Vec<(f32, u16)> = (0..n_items)
                    .filter(|&i| is_movable(cde, i))
                    .map(|i| {
                        let dx = cde.hot[i].tx - hx;
                        let dy = cde.hot[i].ty - hy;
                        (dx * dx + dy * dy, i as u16)
                    })
                    .collect();
                near.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let k_ruin = (n_items / 7).clamp(8, 22).min(near.len());
                let mut ruined: Vec<u16> = near.into_iter().take(k_ruin).map(|x| x.1).collect();
                for &id in &ruined {
                    cde.set_active(id, false);
                }
                // Re-insert largest / bottleneck pieces first into lowest-loss spots
                ruined.sort_by(|&a, &b| {
                    let sa = cde.hot[a as usize].spec_idx as usize;
                    let sb = cde.hot[b as usize].spec_idx as usize;
                    prep.pieces[sb].area.total_cmp(&prep.pieces[sa].area)
                });
                for id in ruined {
                    let u = id as usize;
                    let sp = cde.hot[u].spec_idx as usize;
                    let (best_r, best_x, best_y) =
                        sample_best_reinsertion(cde, profile, sp, id, &gls, &mut rng);
                    cde.set_active(id, true);
                    cde.move_to_rot(id, best_r, best_x, best_y);
                }
                sweeps_since_drop = 8;
            }
        }

        if colliding_ids.is_empty() {
            break;
        }

        // Focus Sampling sweep: visit up to `min(colliding.len() * 2, 36)` colliding items weighted by `loss * persistence`
        let moves_this_sweep = (colliding_ids.len() * 2).clamp(6, 36);
        for _ in 0..moves_this_sweep {
            if cancelled(cancel) || Instant::now() >= deadline {
                break;
            }
            let id = pick_focused_colliding(&colliding_ids, &item_loss, &stall_age, &mut rng);
            let u = id as usize;
            let sp = cde.hot[u].spec_idx as usize;
            let cur_w_loss = if cde.hot[u].rot_idx != u16::MAX {
                cde.eval_rot(sp, cde.hot[u].rot_idx, cde.hot[u].tx, cde.hot[u].ty, Some(id), Some(&gls))
            } else {
                cde.eval_continuous(sp, cde.meta[u].theta_rad, cde.hot[u].tx, cde.hot[u].ty, Some(id), Some(&gls))
            };
            if cur_w_loss == 0.0 {
                continue;
            }

            move_single_item_sparrow(
                cde,
                profile,
                id,
                cur_w_loss,
                stall_age[u],
                !compression_mode,
                allow_cont,
                &gls,
                &mut rng,
            );
        }
    }

    if let Some((bf_len, ref snap)) = best_feasible_snap {
        restore_state(cde, snap);
        cde.active_len = bf_len;
        if cde.periodic_x.is_some() {
            cde.periodic_x = Some(bf_len);
        }
        bf_len <= target_len + 1e-3 && feasible_mod_frozen_edge(cde, frozen_mask)
    } else {
        false
    }
}

fn pick_focused_colliding(
    colliding: &[u16],
    item_loss: &[f32],
    stall_age: &[u16],
    rng: &mut StdRng,
) -> u16 {
    if colliding.len() == 1 {
        return colliding[0];
    }
    // 3-way tournament selection weighted by `loss * (1 + 0.15 * stall_age)` (zero allocation, O(1))
    let mut best_id = colliding[rng.gen_range(0..colliding.len())];
    let score = |id: u16| -> f32 {
        let u = id as usize;
        item_loss[u] * (1.0 + 0.15 * (stall_age[u].min(40) as f32))
    };
    let mut best_s = score(best_id);
    for _ in 0..2 {
        let cand = colliding[rng.gen_range(0..colliding.len())];
        let s = score(cand);
        if s > best_s {
            best_s = s;
            best_id = cand;
        }
    }
    best_id
}

fn sample_best_reinsertion(
    cde: &mut CdeLayout<'_>,
    profile: &SetProfile,
    spec_idx: usize,
    item_id: u16,
    gls: &FastGls,
    rng: &mut StdRng,
) -> (u16, f32, f32) {
    let cp_len = cde.compiled.pieces[spec_idx].rot_bank.len();
    let margin = cde.compiled.sheet_margin;
    let mut best = (0u16, cde.hot[item_id as usize].tx, cde.hot[item_id as usize].ty);
    let mut best_loss = f32::INFINITY;

    for probe in 0..14 {
        let r_idx = if probe < profile.preferred_rots[spec_idx].len().min(8) {
            profile.preferred_rots[spec_idx][probe]
        } else {
            rng.gen_range(0..cp_len) as u16
        };
        let raw_b = cde.compiled.pieces[spec_idx].rot_bank[r_idx as usize].raw_aabb;
        let Some(pt) = cde.qt.sample_open_cavity(raw_b, cde.active_len, margin, rng) else {
            continue;
        };
        let mut x = pt.x;
        let mut y = pt.y;
        let l = cde.eval_rot(spec_idx, r_idx, x, y, Some(item_id), Some(gls));
        if l == 0.0 && cde.periodic_x.is_none() {
            let entry = cde.compiled.pieces[spec_idx].rot_bank[r_idx as usize];
            let min_x = margin - entry.raw_aabb.min_x;
            let slid = cde.slide_to_contact(
                &entry,
                Vec2f::new(x, y),
                Vec2f::new((x - 90.0).max(min_x), y),
                Some(item_id),
                5,
            );
            x = slid.x;
            y = slid.y;
        }
        if l < best_loss {
            best_loss = l;
            best = (r_idx, x, y);
            if l == 0.0 {
                break;
            }
        }
    }
    best
}

/// Samples a 2-wall concave pocket corner or outer wall contact next to a random active item.
fn sample_neighbor_pocket_or_wall(
    cde: &CdeLayout<'_>,
    mov_entry: &crate::cde::rot_bank::RotEntry,
    ignore_id: u16,
    rng: &mut StdRng,
) -> Option<Vec2f> {
    let n_all = cde.len();
    if n_all <= 1 {
        return None;
    }
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;
    let lo_y = margin - mov_entry.raw_aabb.min_y;
    let hi_y = (w - margin) - mov_entry.raw_aabb.max_y;
    if lo_y > hi_y {
        return None;
    }
    let (lo_x, hi_x) = if cde.periodic_x.is_none() {
        let lx = margin - mov_entry.raw_aabb.min_x;
        let hx = (cde.active_len - margin) - mov_entry.raw_aabb.max_x;
        if lx > hx {
            return None;
        }
        (lx, hx)
    } else {
        (0.0, cde.active_len)
    };

    for _ in 0..4 {
        let nid = rng.gen_range(0..n_all);
        if nid == ignore_id as usize || !cde.hot[nid].active {
            continue;
        }
        let nh = &cde.hot[nid];
        let ne = cde.entry_of(nid);
        if !ne.is_circle && ne.n_parts >= 2 && rng.gen_bool(0.70) {
            // 2-wall concave pocket intersection between two distinct convex parts of `nid`!
            let np = ne.n_parts as usize;
            let pa = rng.gen_range(0..np);
            let pb = (pa + 1 + rng.gen_range(0..(np - 1))) % np;
            let ba = ne.parts[pa].aabb.shifted(nh.tx, nh.ty);
            let bb = ne.parts[pb].aabb.shifted(nh.tx, nh.ty);
            let cx = if rng.gen_bool(0.5) {
                ba.max_x - mov_entry.surr_aabb.min_x + 0.04
            } else {
                ba.min_x - mov_entry.surr_aabb.max_x - 0.04
            };
            let cy = if rng.gen_bool(0.5) {
                bb.max_y - mov_entry.surr_aabb.min_y + 0.04
            } else {
                bb.min_y - mov_entry.surr_aabb.max_y - 0.04
            };
            return Some(Vec2f::new(cx.clamp(lo_x, hi_x), cy.clamp(lo_y, hi_y)));
        }
        // Outer wall flush contact + sheet corner snap
        let cx = match rng.gen_range(0..3) {
            0 => lo_x,
            1 => nh.surr_aabb.max_x - mov_entry.surr_aabb.min_x + 0.04,
            _ => nh.surr_aabb.min_x - mov_entry.surr_aabb.max_x - 0.04,
        };
        let cy = match rng.gen_range(0..4) {
            0 => lo_y,
            1 => hi_y,
            2 => nh.surr_aabb.max_y - mov_entry.surr_aabb.min_y + 0.04,
            _ => nh.surr_aabb.min_y - mov_entry.surr_aabb.max_y - 0.04,
        };
        return Some(Vec2f::new(cx.clamp(lo_x, hi_x), cy.clamp(lo_y, hi_y)));
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn move_single_item_sparrow(
    cde: &mut CdeLayout<'_>,
    profile: &SetProfile,
    id: u16,
    cur_w_loss: f32,
    item_stall_age: u16,
    allow_global_jump: bool,
    allow_cont_rot: bool,
    gls: &FastGls,
    rng: &mut StdRng,
) {
    let u = id as usize;
    let sp = cde.hot[u].spec_idx as usize;
    let cur_tx = cde.hot[u].tx;
    let cur_ty = cde.hot[u].ty;
    let was_custom = cde.hot[u].rot_idx == u16::MAX;
    let orig_th = cde.meta[u].theta_rad;
    let cur_rot = if !was_custom {
        cde.hot[u].rot_idx
    } else {
        cde.compiled.pieces[sp].nearest_rot_idx(orig_th)
    };
    let n_rots = cde.compiled.pieces[sp].rot_bank.len();
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;

    // Evaluate distinct non-current candidates (`best_other`) so stalled pieces ALWAYS escape local traps!
    let mut best_other: Option<(u16, f32, f32, f32)> = None;
    let record_cand = |bo: &mut Option<(u16, f32, f32, f32)>, r_idx: u16, x: f32, y: f32, l: f32| {
        let distinct = r_idx != cur_rot || (x - cur_tx).abs() + (y - cur_ty).abs() > 3.0;
        if distinct && bo.is_none_or(|b| l < b.3) {
            *bo = Some((r_idx, x, y, l));
        }
    };

    // 1. Global Quadtree open-cavity jumps + 2-wall concave neighbor pocket jumps + Slide-to-Contact
    if allow_global_jump {
        for p in 0..12 {
            let r_idx = if p < 6 && p < profile.preferred_rots[sp].len() {
                profile.preferred_rots[sp][p]
            } else {
                rng.gen_range(0..n_rots) as u16
            };
            let entry = cde.compiled.pieces[sp].rot_bank[r_idx as usize];
            let pt_opt = if p % 2 == 1 {
                sample_neighbor_pocket_or_wall(cde, &entry, id, rng)
            } else {
                cde.qt
                    .sample_open_cavity(entry.raw_aabb, cde.active_len, margin, rng)
            };
            let Some(pt) = pt_opt else {
                continue;
            };
            let mut x = pt.x;
            let mut y = pt.y;
            let l = cde.eval_entry(&entry, x, y, Some(id), Some(gls));
            if l == 0.0 && cde.periodic_x.is_none() {
                let min_x = margin - entry.raw_aabb.min_x;
                let slid = cde.slide_to_contact(
                    &entry,
                    Vec2f::new(x, y),
                    Vec2f::new((x - 80.0).max(min_x), y),
                    Some(id),
                    5,
                );
                x = slid.x;
                y = slid.y;
            }
            record_cand(&mut best_other, r_idx, x, y, l);
            if l == 0.0 {
                break;
            }
        }
    }

    // 2. Local neighborhood multi-angle probes
    if best_other.is_none_or(|b| b.3 > 0.0) {
        for p in 0..8 {
            let r_idx = if p == 0 {
                cur_rot
            } else if p <= 4 && (p - 1) < profile.preferred_rots[sp].len() {
                profile.preferred_rots[sp][p - 1]
            } else {
                rng.gen_range(0..n_rots) as u16
            };
            let raw_b = cde.compiled.pieces[sp].rot_bank[r_idx as usize].raw_aabb;
            let lo_y = margin - raw_b.min_y;
            let hi_y = (w - margin) - raw_b.max_y;
            if lo_y > hi_y {
                continue;
            }
            let dx = rng.gen_range(-42.0f32..=42.0f32);
            let dy = rng.gen_range(-42.0f32..=42.0f32);
            let mut x = cur_tx + dx;
            let y = (cur_ty + dy).clamp(lo_y, hi_y);
            if cde.periodic_x.is_none() {
                let lo = margin - raw_b.min_x;
                let hi = (cde.active_len - margin) - raw_b.max_x;
                if lo > hi {
                    continue;
                }
                x = x.clamp(lo, hi);
            }
            let l = cde.eval_rot(sp, r_idx, x, y, Some(id), Some(gls));
            record_cand(&mut best_other, r_idx, x, y, l);
            if l == 0.0 {
                break;
            }
        }
    }

    // Seed local coordinate descent from `best_other` when it improves OR when item is stalled (`>= 3` sweeps)
    let force_escape = item_stall_age >= 3;
    let (mut br, mut bx, mut by, mut bl) = match best_other {
        Some((or, ox, oy, ol)) if ol < cur_w_loss || force_escape => (or, ox, oy, ol),
        _ => (cur_rot, cur_tx, cur_ty, cur_w_loss),
    };
    let piece_diag = (cde.compiled.pieces[sp].bounding_radius * 2.0).max(1.0);
    let s0 = (piece_diag * 0.07).clamp(0.4, 16.0);
    let steps = [s0, s0 * 0.28, s0 * 0.07, (s0 * 0.015).max(0.05)];
    for &step in &steps {
        if bl == 0.0 {
            break;
        }
        let raw_b = cde.compiled.pieces[sp].rot_bank[br as usize].raw_aabb;
        let lo_y = margin - raw_b.min_y;
        let hi_y = (w - margin) - raw_b.max_y;
        if lo_y <= hi_y {
            for &(ux, uy) in &[
                (-1.0f32, 0.0f32),
                (1.0, 0.0),
                (0.0, -1.0),
                (0.0, 1.0),
                (-0.707, -0.707),
                (-0.707, 0.707),
                (0.707, -0.707),
                (0.707, 0.707),
            ] {
                let mut nx = bx + ux * step;
                let ny = safe_clamp(by + uy * step, lo_y, hi_y);
                if cde.periodic_x.is_none() {
                    let lo_x = margin - raw_b.min_x;
                    let hi_x = (cde.active_len - margin) - raw_b.max_x;
                    if lo_x > hi_x {
                        continue;
                    }
                    nx = safe_clamp(nx, lo_x, hi_x);
                }
                let l = cde.eval_rot(sp, br, nx, ny, Some(id), Some(gls));
                if l < bl {
                    bx = nx;
                    by = ny;
                    bl = l;
                    if bl == 0.0 {
                        break;
                    }
                }
            }
        }
        if bl > 0.0 && n_rots > 1 && step >= s0 * 0.06 {
            for &nr in &[
                ((br as usize + 1) % n_rots) as u16,
                ((br as usize + n_rots - 1) % n_rots) as u16,
            ] {
                let nb = cde.compiled.pieces[sp].rot_bank[nr as usize].raw_aabb;
                let nlo_y = margin - nb.min_y;
                let nhi_y = (w - margin) - nb.max_y;
                if nlo_y > nhi_y {
                    continue;
                }
                let ny = safe_clamp(by, nlo_y, nhi_y);
                let mut nx = bx;
                if cde.periodic_x.is_none() {
                    let lo_x = margin - nb.min_x;
                    let hi_x = (cde.active_len - margin) - nb.max_x;
                    if lo_x > hi_x {
                        continue;
                    }
                    nx = safe_clamp(nx, lo_x, hi_x);
                }
                let l = cde.eval_rot(sp, nr, nx, ny, Some(id), Some(gls));
                if l < bl {
                    br = nr;
                    bx = nx;
                    by = ny;
                    bl = l;
                }
            }
        }
    }

    // 3b. Exact Normal-Guided Escape & Edge-Tangent Glide (uses Exact-CDE multi-contacts `< 2 mm`)
    let mut normal_hint = (0.0f32, 0.0f32, 0.0f32); // (ux, uy, max_pen)
    if bl > 0.0 && bl < 24.0 {
        cde.move_to_rot(id, br, bx, by);
        let mut cbuf = Vec::with_capacity(16);
        cde.collect_item_contacts(id, 1.5, &mut cbuf);
        let mut vx = 0.0f32;
        let mut vy = 0.0f32;
        let mut max_pen = 0.0f32;
        for &(_, c) in &cbuf {
            if c.signed_gap < 0.0 {
                let pen = -c.signed_gap;
                vx += pen * c.nx;
                vy += pen * c.ny;
                if pen > max_pen {
                    max_pen = pen;
                }
            }
        }
        let vlen = vx.hypot(vy);
        if vlen > 1e-4 {
            let ux = vx / vlen;
            let uy = vy / vlen;
            normal_hint = (ux, uy, max_pen);
            let tx_dir = -uy;
            let ty_dir = ux;
            let raw_b = cde.compiled.pieces[sp].rot_bank[br as usize].raw_aabb;
            let lo_y = margin - raw_b.min_y;
            let hi_y = (w - margin) - raw_b.max_y;
            if lo_y <= hi_y {
                let esc = (max_pen + 0.025).clamp(0.04, 14.0);
                let glide = (max_pen * 1.75).clamp(0.30, 7.5);
                for &(dx_try, dy_try) in &[
                    (ux * esc, uy * esc),
                    (ux * (esc * 1.45), uy * (esc * 1.45)),
                    ((0.30 * ux + 0.95 * tx_dir) * glide, (0.30 * uy + 0.95 * ty_dir) * glide),
                    ((0.30 * ux - 0.95 * tx_dir) * glide, (0.30 * uy - 0.95 * ty_dir) * glide),
                ] {
                    let mut nx = bx + dx_try;
                    let ny = safe_clamp(by + dy_try, lo_y, hi_y);
                    if cde.periodic_x.is_none() {
                        let lo_x = margin - raw_b.min_x;
                        let hi_x = (cde.active_len - margin) - raw_b.max_x;
                        if lo_x > hi_x {
                            continue;
                        }
                        nx = safe_clamp(nx, lo_x, hi_x);
                    }
                    let l = cde.eval_rot(sp, br, nx, ny, Some(id), Some(gls));
                    if l < bl {
                        bx = nx;
                        by = ny;
                        bl = l;
                        if bl == 0.0 {
                            break;
                        }
                    }
                }
            }
        }
    }

    // 4. Fine continuous-angle micro-polish + 6-step Golden-Section angular bracket (`< 0.15 deg` precision!)
    let cont_loss_cap = if profile.concave_area_share >= 0.75 {
        14.0
    } else {
        7.5
    };
    if bl > 0.0
        && bl < cont_loss_cap
        && allow_cont_rot
        && !cde.compiled.pieces[sp].is_circle
        && !cde.compiled.pieces[sp].is_discrete_rot
    {
        let base_th = if cur_rot == br && cde.hot[u].rot_idx == u16::MAX {
            cde.meta[u].theta_rad
        } else {
            cde.compiled.pieces[sp].rot_bank[br as usize].theta_rad
        };
        let nudge = (piece_diag * 0.01).clamp(0.20, 3.8);
        let (n_ux, n_uy, n_pen) = normal_hint;
        let esc_n = (n_pen + 0.03).clamp(0.15, nudge);
        let offsets = [
            (0.0f32, 0.0f32),
            (n_ux * esc_n, n_uy * esc_n),
            (-nudge, 0.0),
            (nudge, 0.0),
            (0.0, -nudge),
            (0.0, nudge),
        ];

        let eval_angle_with_nudges =
            |cde: &mut CdeLayout<'_>, raw_th: f64, cx: f32, cy: f32| -> (f32, f32, f32) {
                let th = raw_th.rem_euclid(TAU);
                let e = cde.compiled.pieces[sp].entry_at_angle(th);
                let elo_y = margin - e.raw_aabb.min_y;
                let ehi_y = (w - margin) - e.raw_aabb.max_y;
                if elo_y > ehi_y {
                    return (f32::INFINITY, cx, cy);
                }
                let (lo_x, hi_x) = if cde.periodic_x.is_none() {
                    let lx = margin - e.raw_aabb.min_x;
                    let hx = (cde.active_len - margin) - e.raw_aabb.max_x;
                    if lx > hx {
                        return (f32::INFINITY, cx, cy);
                    }
                    (lx, hx)
                } else {
                    (f32::NEG_INFINITY, f32::INFINITY)
                };
                let mut best_l = f32::INFINITY;
                let mut best_xy = (cx, cy);
                for &(ox, oy) in &offsets {
                    if ox == 0.0 && oy == 0.0 && best_l < f32::INFINITY {
                        // `(0, 0)` is always index 0; skip if normal_hint was `(0, 0)` duplicate
                        continue;
                    }
                    let ny = safe_clamp(cy + oy, elo_y, ehi_y);
                    let nx = if cde.periodic_x.is_none() {
                        safe_clamp(cx + ox, lo_x, hi_x)
                    } else {
                        cx + ox
                    };
                    let l = cde.eval_entry(&e, nx, ny, Some(id), Some(gls));
                    if l < best_l {
                        best_l = l;
                        best_xy = (nx, ny);
                        if l == 0.0 {
                            break;
                        }
                    }
                }
                (best_l, best_xy.0, best_xy.1)
            };

        let mut best_cont: Option<(f64, f32, f32, f32)> = None;
        let mut seed_th = base_th;
        for &d_rad in &[-0.050_f64, 0.050, -0.025, 0.025, -0.009, 0.009] {
            let (l, nx, ny) = eval_angle_with_nudges(cde, base_th + d_rad, bx, by);
            if l < bl && best_cont.as_ref().is_none_or(|c| l < c.3) {
                seed_th = base_th + d_rad;
                best_cont = Some((seed_th.rem_euclid(TAU), nx, ny, l));
                if l == 0.0 {
                    break;
                }
            }
        }

        // 6-step Golden-Section search on `[seed_th - 0.028, seed_th + 0.028]` when still slightly colliding
        if best_cont.as_ref().is_none_or(|c| c.3 > 0.0) {
            const INV_PHI: f64 = 0.618_033_988_749_894_9;
            let (cx0, cy0) = best_cont.map_or((bx, by), |c| (c.1, c.2));
            let mut a = seed_th - 0.032;
            let mut b = seed_th + 0.032;
            let mut x1 = b - INV_PHI * (b - a);
            let mut x2 = a + INV_PHI * (b - a);
            let mut r1 = eval_angle_with_nudges(cde, x1, cx0, cy0);
            let mut r2 = eval_angle_with_nudges(cde, x2, cx0, cy0);

            for &(th_c, (lc, nxc, nyc)) in &[(x1, r1), (x2, r2)] {
                if lc < bl && best_cont.as_ref().is_none_or(|c| lc < c.3) {
                    best_cont = Some((th_c.rem_euclid(TAU), nxc, nyc, lc));
                }
            }

            for _ in 0..6 {
                if best_cont.as_ref().is_some_and(|c| c.3 == 0.0) {
                    break;
                }
                if r1.0 <= r2.0 {
                    b = x2;
                    x2 = x1;
                    r2 = r1;
                    x1 = b - INV_PHI * (b - a);
                    r1 = eval_angle_with_nudges(cde, x1, cx0, cy0);
                    if r1.0 < bl && best_cont.as_ref().is_none_or(|c| r1.0 < c.3) {
                        best_cont = Some((x1.rem_euclid(TAU), r1.1, r1.2, r1.0));
                    }
                } else {
                    a = x1;
                    x1 = x2;
                    r1 = r2;
                    x2 = a + INV_PHI * (b - a);
                    r2 = eval_angle_with_nudges(cde, x2, cx0, cy0);
                    if r2.0 < bl && best_cont.as_ref().is_none_or(|c| r2.0 < c.3) {
                        best_cont = Some((x2.rem_euclid(TAU), r2.1, r2.2, r2.0));
                    }
                }
            }
        }

        if let Some((th, nx, ny, _)) = best_cont {
            cde.move_to_angle(id, th, nx, ny);
            return;
        }
    }

    // Always accept when improved OR when forced escape triggered on a stalled colliding item
    if bl < cur_w_loss || force_escape {
        cde.move_to_rot(id, br, bx, by);
    } else if was_custom {
        cde.move_to_angle(id, orig_th, cur_tx, cur_ty);
    } else {
        cde.move_to_rot(id, cur_rot, cur_tx, cur_ty);
    }
}

/// Solves `n_target` complete sets inside `[0, sheet_l] x [0, sheet_w]` using either a warm-start
/// extended crystal seed (`<= 1.12 * L`) or the adaptive `Macro-First IFP/NFP BLF -> Sparrow-NG -> Cavity Filler -> 3-DOF` pipeline.
#[allow(clippy::too_many_arguments)]
pub fn solve_level_sparrow_ng(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    warm_seed: Option<&[PlacedInstance]>,
    n_target: usize,
    seed: u64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<(Vec<PlacedInstance>, Solution)> {
    if n_target == 0 || cancelled(cancel) || Instant::now() >= deadline {
        return None;
    }
    let sheet_l = compiled.sheet_l;
    let pps = prep.pieces_per_set.max(1);

    // Warm-start path: if Stage 2 already has an extended `n_target` crystal/jostle seed within `1.12 * L`
    // (e.g. `6,328.8 mm` on `set_000948`!), load it directly instead of rebuilding cold BLF from scratch!
    if let Some(ws) = warm_seed {
        if ws.len() == n_target * pps {
            let ws_max_x = ws
                .iter()
                .map(|i| i.aabb.max_x as f32)
                .fold(sheet_l, f32::max);
            if ws_max_x <= sheet_l * 1.12 {
                let mut warm_cde =
                    crate::solver::excavate::instances_to_cde(compiled, ws, ws_max_x.max(sheet_l));
                compact_3dof_linearized(
                    &mut warm_cde,
                    !profile.is_discrete_rot,
                    8,
                    (Instant::now() + Duration::from_millis(120)).min(deadline),
                    cancel,
                );
                if warm_cde.used_max_x() <= sheet_l && warm_cde.is_strictly_feasible() {
                    warm_cde.active_len = sheet_l;
                    if let Some(res) = export_verified_solution(&warm_cde, prep, n_target) {
                        return Some(res);
                    }
                }
                // Enter `optimize_cde_strip` strictly feasible at `warm_cde.used_max_x()` so iteration 1
                // captures `best_feasible_snap` and shrinks `6,176 -> 6,093 -> 6,000 mm` smoothly via `shrink_layout_to` + Breathing!
                warm_cde.active_len = warm_cde.used_max_x().max(sheet_l);
                if optimize_cde_strip(
                    &mut warm_cde,
                    profile,
                    prep,
                    None,
                    sheet_l,
                    false,
                    seed,
                    deadline,
                    cancel,
                ) {
                    return export_verified_solution(&warm_cde, prep, n_target);
                }
                return None;
            }
        }
    }

    let rem_secs = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
    let blf_dl = (Instant::now() + Duration::from_secs_f64((rem_secs * 0.16).clamp(0.05, 1.40)))
        .min(deadline);

    // Stage A: Hierarchical Macro-First when the set carries small fillers/corridors (`996/1000` train sets!)
    let use_macro_split =
        (profile.has_fillers || profile.has_corridors) && n_target * prep.pieces_per_set >= 24;
    let try_hetero_beam = profile.num_types >= 6
        && profile.top2_share <= 0.44
        && n_target * prep.pieces_per_set <= 420
        && compiled.defects.is_empty();

    let mut cde = if use_macro_split {
        let beam_opt = if try_hetero_beam {
            let beam_dl = (Instant::now()
                + Duration::from_secs_f64((rem_secs * 0.08).clamp(0.04, 0.70)))
            .min(blf_dl);
            crate::solver::hetero_beam::build_hetero_nfp_beam_seed(
                compiled,
                profile,
                prep,
                n_target,
                sheet_l * 1.32,
                false,
                beam_dl,
                cancel,
            )
        } else {
            None
        };
        let blf_opt = pack_multi_order_best(
            compiled,
            profile,
            prep,
            n_target,
            sheet_l * 1.32,
            false,
            blf_dl,
            cancel,
        );
        let mut macro_cde = match (beam_opt, blf_opt) {
            (Some(b), Some(m)) => {
                if b.used_max_x() < m.used_max_x() {
                    b
                } else {
                    m
                }
            }
            (Some(b), None) => b,
            (None, Some(m)) => m,
            (None, None) => build_random_initial_cde(compiled, profile, prep, n_target, false, seed),
        };

        // Adaptive macro target scaled by `filler_area_share` so 25..40 small/medium fillers fit cleanly inside `[0, sheet_l]`
        let macro_dl = (Instant::now()
            + Duration::from_secs_f64(
                deadline.saturating_duration_since(Instant::now()).as_secs_f64() * 0.56,
            ))
        .min(deadline);
        let macro_ratio = (1.0 - 0.55 * profile.filler_area_share).clamp(0.90, 0.992) as f32;
        let macro_target = sheet_l * macro_ratio;
        if macro_cde.used_max_x() > macro_target || !macro_cde.is_strictly_feasible() {
            macro_cde.active_len = macro_cde.used_max_x().max(macro_target);
            optimize_cde_strip(
                &mut macro_cde,
                profile,
                prep,
                None,
                macro_target,
                false,
                seed ^ 0x9E37_79B9,
                macro_dl,
                cancel,
            );
        }
        compact_3dof_linearized(
            &mut macro_cde,
            !profile.is_discrete_rot,
            6,
            (Instant::now() + Duration::from_millis(90)).min(deadline),
            cancel,
        );

        // Inject all CorridorStrips + CavityFillers into interior cavities (allowing temporary overflow up to 1.25 * L)
        macro_cde.active_len = sheet_l * 1.25;
        let mut fillers = Vec::new();
        for set_id in 1..=n_target {
            for (s, sp) in prep.problem.pieces.iter().enumerate() {
                if profile.roles[s] != PieceRole::MacroSkeleton {
                    for _ in 0..sp.quantity {
                        fillers.push((s, set_id));
                    }
                }
            }
        }
        if cancelled(cancel) || Instant::now() >= deadline {
            return None;
        }
        let inj_dl = (Instant::now() + Duration::from_millis(850)).min(deadline);
        if !inject_fillers_into_cavities(&mut macro_cde, profile, prep, &fillers, inj_dl, cancel) {
            if cancelled(cancel) || Instant::now() >= deadline {
                return None;
            }
            // Any leftover filler that exceeded 1.25 * L is dropped inside [0, sheet_l] for Sparrow-NG to separate
            let mut rng = StdRng::seed_from_u64(seed ^ 0x517C_C1B7);
            let target_count = n_target * prep.pieces_per_set;
            let mut placed_counts = vec![vec![0usize; prep.pieces.len()]; n_target + 1];
            for (h, m) in macro_cde.hot.iter().zip(macro_cde.meta.iter()) {
                if h.active && m.set_id <= n_target {
                    placed_counts[m.set_id][h.spec_idx as usize] += 1;
                }
            }
            macro_cde.active_len = sheet_l * 1.08;
            for set_id in 1..=n_target {
                for (s, sp) in prep.problem.pieces.iter().enumerate() {
                    while placed_counts[set_id][s] < sp.quantity {
                        if cancelled(cancel) || Instant::now() >= deadline {
                            return None;
                        }
                        placed_counts[set_id][s] += 1;
                        let placed_blf = if Instant::now() < inj_dl {
                            place_single_ifp_blf(&mut macro_cde, profile, s, set_id, 0.0, 4).is_some()
                        } else {
                            false
                        };
                        if !placed_blf {
                            let r = profile.preferred_rots[s][0];
                            let rb = compiled.pieces[s].rot_bank[r as usize].raw_aabb;
                            let pt = macro_cde
                                .qt
                                .sample_open_cavity(rb, sheet_l, compiled.sheet_margin, &mut rng)
                                .unwrap_or(Vec2f::new(sheet_l * 0.5, compiled.sheet_w * 0.5));
                            macro_cde.push_rot(s, set_id, r, pt.x, pt.y);
                        }
                    }
                }
            }
            debug_assert_eq!(macro_cde.len(), target_count);
        }
        macro_cde
    } else {
        let beam_opt = if try_hetero_beam {
            let beam_dl = (Instant::now()
                + Duration::from_secs_f64((rem_secs * 0.08).clamp(0.04, 0.70)))
            .min(blf_dl);
            crate::solver::hetero_beam::build_hetero_nfp_beam_seed(
                compiled,
                profile,
                prep,
                n_target,
                sheet_l * 1.32,
                true,
                beam_dl,
                cancel,
            )
        } else {
            None
        };
        let blf_opt = pack_multi_order_best(
            compiled,
            profile,
            prep,
            n_target,
            sheet_l * 1.32,
            true,
            blf_dl,
            cancel,
        );
        match (beam_opt, blf_opt) {
            (Some(b), Some(m)) => {
                if b.used_max_x() < m.used_max_x() {
                    b
                } else {
                    m
                }
            }
            (Some(b), None) => b,
            (None, Some(m)) => m,
            (None, None) => build_random_initial_cde(compiled, profile, prep, n_target, true, seed),
        }
    };

    // Instant win check if IFP+NFP BLF + Cavity Injection already landed <= sheet_l!
    if cde.used_max_x() <= sheet_l && cde.is_strictly_feasible() {
        cde.active_len = sheet_l;
        if let Some(res) = export_verified_solution(&cde, prep, n_target) {
            return Some(res);
        }
    }

    // Stage B: Full-set joint Sparrow-NG Exploration + Breathing + 3-DOF Compaction down to `sheet_l`
    cde.active_len = cde.used_max_x().clamp(sheet_l, sheet_l * 1.22);
    if optimize_cde_strip(
        &mut cde,
        profile,
        prep,
        None,
        sheet_l,
        false,
        seed,
        deadline,
        cancel,
    ) {
        export_verified_solution(&cde, prep, n_target)
    } else {
        None
    }
}

/// Finals Strip-Packing Mode (`ObjectiveMode::MinStripLength { fixed_n }`):
/// Finds a valid `fixed_n`-set layout and continuously compresses `used_max_x` until `deadline`.
pub fn minimize_strip_length_for_fixed_n(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    fixed_n: usize,
    seed: u64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<(Vec<PlacedInstance>, Solution)> {
    if fixed_n == 0 || cancelled(cancel) || Instant::now() >= deadline {
        return None;
    }
    let sheet_l = compiled.sheet_l;
    let init_dl = (Instant::now()
        + Duration::from_secs_f64(
            deadline.saturating_duration_since(Instant::now()).as_secs_f64() * 0.45,
        ))
    .min(deadline);
    let (best_insts, best_sol) =
        solve_level_sparrow_ng(compiled, profile, prep, None, fixed_n, seed, init_dl, cancel)?;

    let mut cde = crate::solver::excavate::instances_to_cde(compiled, &best_insts, sheet_l);
    compact_3dof_linearized(&mut cde, !profile.is_discrete_rot, 8, deadline, cancel);
    let mut best_out = export_verified_solution(&cde, prep, fixed_n)
        .unwrap_or((best_insts, best_sol));
    let mut cur_len = cde.used_max_x().min(sheet_l);

    let min_theoretical = ((fixed_n as f64 * prep.problem.set_area()) / (compiled.sheet_w as f64)) as f32;
    let mut step = 0u64;
    while !cancelled(cancel) && Instant::now() + Duration::from_millis(40) < deadline {
        step += 1;
        let target = (cur_len * 0.975).max(min_theoretical);
        if target + 0.5 >= cur_len {
            break;
        }
        let rem = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
        let slice = (Instant::now() + Duration::from_secs_f64((rem * 0.45).clamp(0.15, 2.5)))
            .min(deadline);
        let mut trial = cde.clone();
        if optimize_cde_strip(
            &mut trial,
            profile,
            prep,
            None,
            target,
            true,
            seed ^ (step * 0x9E37_79B9),
            slice,
            cancel,
        ) {
            compact_3dof_linearized(&mut trial, !profile.is_discrete_rot, 6, deadline, cancel);
            if let Some(ver) = export_verified_solution(&trial, prep, fixed_n) {
                cur_len = trial.used_max_x().min(target);
                cde = trial;
                best_out = ver;
                continue;
            }
        }
        break;
    }
    Some(best_out)
}

fn build_random_initial_cde<'p>(
    compiled: &'p CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    n_target: usize,
    include_fillers: bool,
    seed: u64,
) -> CdeLayout<'p> {
    let mut rng = StdRng::seed_from_u64(seed);
    let active_l = compiled.sheet_l * 1.12;
    let mut cde = CdeLayout::new(compiled, n_target * prep.pieces_per_set, active_l, None);
    let margin = compiled.sheet_margin;
    for set_id in 1..=n_target {
        for (s, sp) in prep.problem.pieces.iter().enumerate() {
            if !include_fillers && profile.roles[s] != PieceRole::MacroSkeleton {
                continue;
            }
            for _ in 0..sp.quantity {
                let r = profile.preferred_rots[s][0];
                let rb = compiled.pieces[s].rot_bank[r as usize].raw_aabb;
                let pt = cde
                    .qt
                    .sample_open_cavity(rb, active_l, margin, &mut rng)
                    .unwrap_or(Vec2f::new(active_l * 0.5, compiled.sheet_w * 0.5));
                cde.push_rot(s, set_id, r, pt.x, pt.y);
            }
        }
    }
    cde
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Constraints, PieceSpec, Problem, Shape};
    use crate::solver::STAGE2_SAFE_GAP;

    #[test]
    fn ifp_nfp_blf_packs_rectangles_tightly_and_sparrow_ng_solves_concave_interlock() {
        // 1. Exact rectangle corner-snap test (`rect_area_share = 1.0`): 9 sets of 3 rectangles at 90% density
        let rect_prob = Problem {
            length: 1000.0,
            width: 300.0,
            pieces: vec![PieceSpec {
                id: "R".into(),
                quantity: 3,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(100.0, 0.0),
                        Vec2::new(100.0, 99.0),
                        Vec2::new(0.0, 99.0),
                    ],
                },
            }],
            constraints: Constraints::default(),
        };
        let prep_r = PreparedProblem::new(rect_prob);
        let comp_r = CompiledProblem::compile(&prep_r, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let prof_r = SetProfile::analyze(&prep_r, &comp_r);
        assert!(prof_r.rect_area_share >= 0.95);
        let res_r = solve_level_sparrow_ng(
            &comp_r,
            &prof_r,
            &prep_r,
            None,
            9,
            42,
            Instant::now() + Duration::from_secs(2),
            None,
        );
        assert!(res_r.is_some(), "IFP+NFP BLF should pack 9x3 rectangles cleanly");

        // 2. Concave L-shape + small pocket filler test (`Macro-First + Cavity Filler + Sparrow-NG`) above 84%
        // L-shape area = 200*150 - 130*100 = 30,000 - 13,000 = 17,000; filler square 90x120 = 10,800 -> set = 27,800
        // Sheet 630 x 310 = 195,300 -> n = 6 sets = 166,800 / 195,300 = 85.4% utilization!
        let l_prob = Problem {
            length: 630.0,
            width: 310.0,
            pieces: vec![
                PieceSpec {
                    id: "L_MAIN".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(200.0, 0.0),
                            Vec2::new(200.0, 50.0),
                            Vec2::new(70.0, 50.0),
                            Vec2::new(70.0, 150.0),
                            Vec2::new(0.0, 150.0),
                        ],
                    },
                },
                PieceSpec {
                    id: "POCKET".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(122.0, 0.0),
                            Vec2::new(122.0, 92.0),
                            Vec2::new(0.0, 92.0),
                        ],
                    },
                },
            ],
            constraints: Constraints::default(),
        };
        let prep_l = PreparedProblem::new(l_prob);
        let comp_l = CompiledProblem::compile(&prep_l, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let prof_l = SetProfile::analyze(&prep_l, &comp_l);
        let solved = (0..4).any(|s| {
            solve_level_sparrow_ng(
                &comp_l,
                &prof_l,
                &prep_l,
                None,
                6,
                100 + s * 37,
                Instant::now() + Duration::from_millis(2800),
                None,
            )
            .is_some()
        });
        assert!(
            solved,
            "Full Sparrow-NG pipeline must interlock 6 concave L + pocket sets at >85% utilization"
        );
        // Also prove pure from-scratch Sparrow-NG separation (from scrambled random coordinates!) solves 6 sets!
        let from_scratch_solved = (0..4).any(|s| {
            let mut raw_cde = build_random_initial_cde(&comp_l, &prof_l, &prep_l, 6, true, 777 + s * 97);
            raw_cde.active_len = 630.0;
            optimize_cde_strip(
                &mut raw_cde,
                &prof_l,
                &prep_l,
                None,
                630.0,
                false,
                777 + s * 97,
                Instant::now() + Duration::from_millis(2500),
                None,
            ) && export_verified_solution(&raw_cde, &prep_l, 6).is_some()
        });
        assert!(
            from_scratch_solved,
            "From-scratch Sparrow-NG separation must unlock 6 scrambled L+pocket sets at >85% utilization"
        );
    }

    #[test]
    fn exact_normal_slide_and_golden_angle_threads_85v_polygon_through_1_005mm_corridor() {
        // Construct an 86-vertex smooth curved blade (`220 x 40 mm`) placed between two fixed inclined walls
        // tilted at `23.7 deg` (`0.413643 rad` — strictly mid-way between 64-bin `rot_bank` angles `0.3927` and `0.4909`!)
        // with corridor width `40.0 + 2 * 1.005 = 42.010 mm` (`1.005 mm` exact gap on each side!).
        // Neither 64-bin discrete `rot_bank` nor 8-compass-axis steps can solve this without Exact-CDE (`0 mm` bloat)
        // + Normal-Guided Slide + Golden-Section continuous-angle refinement!
        let mut blade_verts = Vec::with_capacity(86);
        // 43 vertices along bottom slightly-convex spline (`y in [0.0..0.35]`), 43 along top (`y in [39.65..40.0]`)
        for k in 0..43 {
            let t = (k as f64) / 42.0;
            let x = t * 220.0;
            let bow = 0.35 * (1.0 - (2.0 * t - 1.0).powi(2));
            blade_verts.push(Vec2::new(x, 0.35 - bow));
        }
        for k in (0..43).rev() {
            let t = (k as f64) / 42.0;
            let x = t * 220.0;
            let bow = 0.35 * (1.0 - (2.0 * t - 1.0).powi(2));
            blade_verts.push(Vec2::new(x, 39.65 + bow));
        }
        assert_eq!(blade_verts.len(), 86);

        let wall_verts = vec![
            Vec2::new(0.0, 0.0),
            Vec2::new(260.0, 0.0),
            Vec2::new(260.0, 45.0),
            Vec2::new(0.0, 45.0),
        ];

        let prob = Problem {
            length: 500.0,
            width: 400.0,
            pieces: vec![
                PieceSpec {
                    id: "WALL".into(),
                    quantity: 2,
                    shape: Shape::Polygon {
                        vertices: wall_verts,
                    },
                },
                PieceSpec {
                    id: "BLADE_86V".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: blade_verts,
                    },
                },
            ],
            constraints: Constraints::default(),
        };

        let prep = PreparedProblem::new(prob.clone());
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);

        let alpha = 0.413_643_f64; // 23.700 deg (mid-bin!)
        let (sn, cs) = alpha.sin_cos();
        let nx = -sn;
        let ny = cs;

        let mut cde = CdeLayout::new(&compiled, 4, 500.0, None);
        let base_cx = 250.0_f64;
        let base_cy = 200.0_f64;
        // Center-to-center spacing along normal: half_wall (22.5) + gap (1.005) + half_blade (20.0) = 43.505 mm
        let sep = 22.5 + 1.005 + 20.0;
        cde.push_angle(
            0,
            1,
            alpha,
            (base_cx - nx * sep) as f32,
            (base_cy - ny * sep) as f32,
        );
        cde.push_angle(
            0,
            1,
            alpha,
            (base_cx + nx * sep) as f32,
            (base_cy + ny * sep) as f32,
        );

        // Perturb the 86v blade by +1.9 mm into the upper wall and +0.024 rad off-angle so it starts colliding!
        cde.push_angle(
            1,
            1,
            alpha + 0.024,
            (base_cx + nx * 1.9) as f32,
            (base_cy + ny * 1.9) as f32,
        );
        assert!(
            !cde.is_strictly_feasible(),
            "perturbed 86v blade must start colliding inside the 1.005mm corridor"
        );

        let frozen = [true, true, false];
        let ok = optimize_cde_strip(
            &mut cde,
            &profile,
            &prep,
            Some(&frozen),
            500.0,
            false,
            2026,
            Instant::now() + Duration::from_millis(250),
            None,
        );
        assert!(
            ok && cde.is_strictly_feasible(),
            "Normal-guided slide + Golden-Section continuous angle must thread 86v blade into 1.005mm corridor!"
        );
        let (_, sol) =
            export_verified_solution(&cde, &prep, 1).expect("corridor solution must pass verify_solution");
        assert!(verify_solution(&prob, &sol).valid);
    }
}

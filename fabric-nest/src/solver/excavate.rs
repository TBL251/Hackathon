use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::SeedableRng;

use crate::cde::layout::{CdeLayout, CompiledProblem};
use crate::cde::rot_bank::Vec2f;
use crate::model::Solution;
use crate::solver::nfp_blf::place_single_ifp_blf;
use crate::solver::profile::SetProfile;
use crate::solver::sparrow_ng::{
    compact_3dof_linearized, export_verified_solution, optimize_cde_strip,
};
use crate::solver::{PlacedInstance, PreparedProblem};

/// Trace only: prints why an excavation attempt stalled (colliders, how many sit in the frozen core, their x range).
#[allow(clippy::too_many_arguments)]
fn trace_stall(
    cde: &mut CdeLayout<'_>,
    frozen_mask: &[bool],
    phase: &str,
    n_target: usize,
    freed: usize,
    max_excavate: usize,
    tail_cut_x: f32,
    min_repack_x: f32,
) {
    if !crate::cde::trace_enabled() {
        return;
    }
    let (mut c, mut c_frozen, mut loss, mut c_bound, mut c_ff) = (0usize, 0usize, 0.0f64, 0usize, 0usize);
    let (mut b_sum, mut b_max, mut c_bound_big) = (0.0f64, 0.0f32, 0usize);
    // Density the free pieces need inside the sheet area the frozen core leaves them (`free_density` > ~0.86 = hopeless).
    let (mut a_frozen, mut a_free) = (0.0f64, 0.0f64);
    for i in 0..cde.len() {
        if cde.hot[i].active {
            let a = cde.compiled.pieces[cde.hot[i].spec_idx as usize].area;
            if frozen_mask.get(i).copied().unwrap_or(false) { a_frozen += a } else { a_free += a }
        }
    }
    let free_density = a_free / (f64::from(cde.compiled.sheet_l) * f64::from(cde.compiled.sheet_w) - a_frozen).max(1.0);
    let (mut xlo, mut xhi) = (f32::INFINITY, f32::NEG_INFINITY);
    for i in 0..cde.len() {
        let l = cde.item_loss_and_boost(i as u16, None);
        if l > 0.0 {
            c += 1;
            loss += f64::from(l);
            let fz = frozen_mask.get(i).copied().unwrap_or(false);
            c_frozen += usize::from(fz);
            let e = *cde.entry_of(i);
            let b = cde.boundary_and_defect_loss(&e, cde.hot[i].tx, cde.hot[i].ty);
            c_bound += usize::from(b > 0.0);
            c_bound_big += usize::from(b > 0.01);
            b_sum += f64::from(b);
            b_max = b_max.max(b);
            // Frozen piece with pair loss only: its overlap partner sits in the frozen core too, or the seed itself overlaps.
            c_ff += usize::from(fz && b <= 0.0);
            xlo = xlo.min(cde.meta[i].raw_aabb.min_x);
            xhi = xhi.max(cde.meta[i].raw_aabb.max_x);
        }
    }
    eprintln!(
        "[trace] excavate stall n={} phase={} active_len={:.1} used_max_x={:.1} freed={}/{} tail_cut_x={:.0} min_repack_x={:.0} colliders={} frozen_colliders={} boundary={} (>0.01: {}, sum={:.4}, max={:.4}) frozen_pair={} loss={:.3} coll_x=[{:.0},{:.0}] free_density={:.3} total_util={:.3}",
        n_target, phase, cde.active_len, cde.used_max_x(), freed, max_excavate, tail_cut_x, min_repack_x, c, c_frozen, c_bound, c_bound_big, b_sum, b_max, c_ff, loss, xlo, xhi, free_density,
        (a_free + a_frozen) / (f64::from(cde.compiled.sheet_l) * f64::from(cde.compiled.sheet_w))
    );
}

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// Converts an existing `PlacedInstance` slice into a `CdeLayout`, sharing pre-baked `rot_bank` entries
/// whenever `theta` matches within `1e-6 rad` (keeping frozen crystal bands L2-cache resident) and preserving
/// exact continuous angles otherwise.
pub fn instances_to_cde<'p>(
    compiled: &'p CompiledProblem,
    insts: &[PlacedInstance],
    active_len: f32,
) -> CdeLayout<'p> {
    let mut cde = CdeLayout::new(compiled, insts.len() + 48, active_len, None);
    for inst in insts {
        let sp = inst.spec_idx;
        let cp = &compiled.pieces[sp];
        let tx = inst.world_center.x as f32;
        let ty = inst.world_center.y as f32;
        let r_near = cp.nearest_rot_idx(inst.tf.theta);
        let e_near = &cp.rot_bank[r_near as usize];
        let diff = (e_near.theta_rad - inst.tf.theta.rem_euclid(std::f64::consts::TAU)).abs();
        if cp.is_circle || diff.min(std::f64::consts::TAU - diff) <= 1e-6 {
            cde.push_rot(sp, inst.set_id, r_near, tx, ty);
        } else {
            cde.push_angle(sp, inst.set_id, inst.tf.theta, tx, ty);
        }
    }
    cde
}

/// Breaks monochromatic band column-quantization & V-seam waste on medium/high-`n` layouts:
/// - Freezes high-density crystal band interiors (`85..90%` of pieces on `UltraDense650`).
/// - Excavates 1 (or 2 on `>= 650` pieces) lowest-density interior V-seam trenches + the rightmost tail
///   with all widths scaled proportionally to `sheet_l` so arbitrary `holdout` / `adversarial` `L x W` work cleanly.
/// - Accepts EITHER an extended `n_target`-set lattice seed (`used_max_x <= 1.11 * L`) OR a valid `(n_target - 1)`-set layout!
#[allow(clippy::too_many_arguments)]
pub fn excavate_seams_and_tail_for_n(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    seed_insts: &[PlacedInstance],
    n_target: usize,
    seed: u64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
    publish_compressed_prev: Option<&(dyn Fn(Vec<PlacedInstance>) + Sync)>,
    report_shrink_progress: Option<&(dyn Fn(f64) + Sync)>,
) -> Option<(Vec<PlacedInstance>, Solution)> {
    if seed_insts.is_empty()
        || n_target == 0
        || cancelled(cancel)
        || Instant::now() >= deadline
    {
        return None;
    }

    let pps = prep.pieces_per_set.max(1);
    let seed_sets = seed_insts.len() / pps;
    if seed_sets + 1 < n_target || seed_sets > n_target {
        return None;
    }

    let sheet_l = compiled.sheet_l;
    let sheet_w = compiled.sheet_w;
    let margin = compiled.sheet_margin;
    let init_max_x = seed_insts
        .iter()
        .map(|i| i.aabb.max_x as f32)
        .fold(sheet_l, f32::max);
    if seed_sets == n_target && init_max_x > sheet_l * 1.11 {
        return None;
    }

    let mut cde = instances_to_cde(compiled, seed_insts, init_max_x.max(sheet_l));

    // If starting from a valid `(n_target - 1)` layout, run a quick 3-DOF compaction sweep first to pull slack rightward
    // and publish any verified improvement back to `LevelShared::shortest_prev` so sibling workers inherit it!
    if seed_sets + 1 == n_target {
        let before_x = cde.used_max_x();
        compact_3dof_linearized(
            &mut cde,
            !profile.is_discrete_rot,
            5,
            (Instant::now() + Duration::from_millis(85)).min(deadline),
            cancel,
        );
        if let Some(pub_fn) = publish_compressed_prev {
            if cde.used_max_x() + 0.25 < before_x && cde.used_max_x() <= sheet_l {
                if let Some((comp_insts, _)) = export_verified_solution(&cde, prep, seed_sets) {
                    pub_fn(comp_insts);
                }
            }
        }
    }
    if cancelled(cancel) || Instant::now() >= deadline {
        return None;
    }

    // Locate 1 (or 2 on `UltraDense650` >= 650 pieces) lowest-density interior V-seam X-coordinates in `[0.15 * L, 0.80 * L]`
    let total_target_pcs = n_target * pps;
    let bins = 28usize;
    let bin_w = ((sheet_l * 0.82) / (bins as f32)).max(1.0);
    let mut bin_area = vec![0.0f64; bins];
    for i in 0..cde.len() {
        let cx = cde.hot[i].tx;
        let b = ((cx / bin_w).floor() as isize).clamp(0, (bins - 1) as isize) as usize;
        bin_area[b] += compiled.pieces[cde.hot[i].spec_idx as usize].area;
    }
    let mut seam_bin1 = bins / 2;
    let mut min_bin_a = f64::INFINITY;
    for (b, &a) in bin_area.iter().enumerate().take(bins - 2).skip(3) {
        if a < min_bin_a {
            min_bin_a = a;
            seam_bin1 = b;
        }
    }
    let seam_x1 = ((seam_bin1 as f32) + 0.5) * bin_w;
    let seam_x2: Option<f32> = if total_target_pcs >= 650 {
        let mut best2: Option<(f64, usize)> = None;
        for (b, &a) in bin_area.iter().enumerate().take(bins - 2).skip(3) {
            if b.abs_diff(seam_bin1) >= 4 && best2.is_none_or(|x| a < x.0) {
                best2 = Some((a, b));
            }
        }
        best2.map(|(_, b)| ((b as f32) + 0.5) * bin_w)
    } else {
        None
    };

    // Sheet-proportional excavation radii (safe across all `L x W`, from 300 mm micro sheets to 6,000+ mm rolls)
    let seam_half_w = if total_target_pcs >= 650 {
        (sheet_l * 0.027).clamp(18.0, 175.0)
    } else {
        (sheet_l * 0.032).clamp(20.0, 215.0)
    };
    let tail_span = (sheet_l * 0.125).clamp(80.0, 780.0);
    let tail_cut_x = (sheet_l - tail_span).max(sheet_l * 0.68);

    // Score candidates for excavation (higher score = closer to right tail or V-seam trench)
    let mut cands_to_free: Vec<(f32, usize)> = (0..cde.len())
        .filter_map(|i| {
            let max_x = cde.meta[i].raw_aabb.max_x;
            let cx = cde.hot[i].tx;
            let d_seam1 = (cx - seam_x1).abs();
            let d_seam = match seam_x2 {
                Some(sx2) => d_seam1.min((cx - sx2).abs()),
                None => d_seam1,
            };
            if max_x >= sheet_l - (sheet_l * 0.0015).clamp(1.0, 10.0) {
                Some((10_000.0 + max_x, i))
            } else if max_x >= tail_cut_x {
                Some((5_000.0 + max_x, i))
            } else if d_seam <= seam_half_w {
                Some((2_000.0 + (seam_half_w - d_seam), i))
            } else {
                None
            }
        })
        .collect();
    cands_to_free.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));

    // Cap excavated pieces so total movable stays in the high-speed Fast-CDE sweet spot (`24..88` on 650+, `24..96` standard)
    let extra_needed = (n_target - seed_sets) * pps;
    let cap_budget = if total_target_pcs >= 650 { 88usize } else { 96usize };
    let max_excavate = cap_budget.saturating_sub(extra_needed).max(22);
    let freed = cands_to_free.len().min(max_excavate);
    let mut frozen_mask = vec![true; cde.len()];
    let mut excavated_ids: Vec<u16> = Vec::new();
    for &(_, idx) in cands_to_free.iter().take(max_excavate) {
        frozen_mask[idx] = false;
        excavated_ids.push(idx as u16);
    }

    let mut rng = StdRng::seed_from_u64(seed ^ 0xCAFE_BABE);

    // Deactivate overhanging/excavated pieces & re-tuck them + any missing `n_target` pieces directly into
    // `[seam_x - 240, sheet_l]` so `Sparrow-NG` works straight at `sheet_l` instead of multi-step shrinking!
    let start_len = if seed_sets == n_target && init_max_x <= sheet_l * 1.055 {
        sheet_l
    } else if seed_sets == n_target {
        (init_max_x * 0.985).clamp(sheet_l, sheet_l * 1.035)
    } else {
        sheet_l
    };
    cde.active_len = start_len;
    let earliest_seam = match seam_x2 {
        Some(sx2) => seam_x1.min(sx2),
        None => seam_x1,
    };
    let min_repack_x = (earliest_seam - seam_half_w - (sheet_l * 0.008).clamp(5.0, 45.0)).max(0.0);

    if seed_sets == n_target {
        // Re-tuck any unfrozen pieces overhanging `start_len` directly into the excavated seam & tail cavities!
        let mut over_ids: Vec<u16> = excavated_ids
            .iter()
            .copied()
            .filter(|&id| cde.meta[id as usize].raw_aabb.max_x > start_len - margin)
            .collect();
        for &id in &over_ids {
            cde.set_active(id, false);
        }
        over_ids.sort_by(|&a, &b| {
            let sa = cde.hot[a as usize].spec_idx as usize;
            let sb = cde.hot[b as usize].spec_idx as usize;
            prep.pieces[sb].area.total_cmp(&prep.pieces[sa].area)
        });
        for id in over_ids {
            if cancelled(cancel) || Instant::now() >= deadline {
                return None;
            }
            let u = id as usize;
            let sp = cde.hot[u].spec_idx as usize;
            let cur_r = if cde.hot[u].rot_idx != u16::MAX {
                cde.hot[u].rot_idx
            } else {
                compiled.pieces[sp].nearest_rot_idx(cde.meta[u].theta_rad)
            };
            let rb = compiled.pieces[sp].rot_bank[cur_r as usize].raw_aabb;
            let pt = cde
                .qt
                .sample_open_cavity(rb, start_len, margin, &mut rng)
                .unwrap_or(Vec2f::new(start_len * 0.85, sheet_w * 0.5));
            cde.set_active(id, true);
            cde.move_to_rot(id, cur_r, pt.x, pt.y);
        }
    } else if seed_sets + 1 == n_target {
        for &id in &excavated_ids {
            cde.set_active(id, false);
        }
        // Sort excavated pieces largest-first and re-place inside `[min_repack_x, start_len]`
        excavated_ids.sort_by(|&a, &b| {
            let sa = cde.hot[a as usize].spec_idx as usize;
            let sb = cde.hot[b as usize].spec_idx as usize;
            prep.pieces[sb].area.total_cmp(&prep.pieces[sa].area)
        });
        for id in excavated_ids {
            if cancelled(cancel) || Instant::now() >= deadline {
                return None;
            }
            let u = id as usize;
            let sp = cde.hot[u].spec_idx as usize;
            cde.set_active(id, true);
            let r = profile.preferred_rots[sp][0];
            let rb = compiled.pieces[sp].rot_bank[r as usize].raw_aabb;
            if let Some(pt) = cde.qt.sample_open_cavity(rb, start_len, margin, &mut rng) {
                let lo_cx = (margin - rb.min_x).max(min_repack_x - rb.min_x);
                let hi_cx = (start_len - margin) - rb.max_x;
                let cx = if lo_cx <= hi_cx {
                    pt.x.clamp(lo_cx, hi_cx)
                } else {
                    pt.x
                };
                cde.move_to_rot(id, r, cx, pt.y);
            }
        }
        // Append all pieces of the new set `n_target` with strict deadline check!
        let blf_cap = (Instant::now() + Duration::from_millis(650)).min(deadline);
        let mut new_specs: Vec<usize> = Vec::with_capacity(pps);
        for (s, sp) in prep.problem.pieces.iter().enumerate() {
            for _ in 0..sp.quantity {
                new_specs.push(s);
            }
        }
        new_specs.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));
        for s in new_specs {
            if cancelled(cancel) || Instant::now() >= deadline {
                return None;
            }
            let placed = if Instant::now() < blf_cap {
                place_single_ifp_blf(&mut cde, profile, s, n_target, min_repack_x, 8).is_some()
            } else {
                false
            };
            if !placed {
                let r = profile.preferred_rots[s][0];
                let rb = compiled.pieces[s].rot_bank[r as usize].raw_aabb;
                let pt = cde
                    .qt
                    .sample_open_cavity(rb, start_len, margin, &mut rng)
                    .unwrap_or(Vec2f::new(sheet_l * 0.88, sheet_w * 0.5));
                cde.push_rot(s, n_target, r, pt.x, pt.y);
            }
            frozen_mask.push(false);
        }
    }

    if cde.used_max_x() <= sheet_l && cde.is_strictly_feasible() {
        cde.active_len = sheet_l;
        if let Some(res) = export_verified_solution(&cde, prep, n_target) {
            return Some(res);
        }
    }

    trace_stall(&mut cde, &frozen_mask, "p0", n_target, freed, max_excavate, tail_cut_x, min_repack_x);
    // Phase 1: Optimize only the unfrozen seam + tail subproblem (`75%` of budget)
    let rem_s = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
    let sub_dl = (Instant::now() + Duration::from_secs_f64(rem_s * 0.72)).min(deadline);
    if optimize_cde_strip(
        &mut cde,
        profile,
        prep,
        Some(&frozen_mask),
        sheet_l,
        false,
        seed ^ 0xDEAD_BEEF,
        sub_dl,
        cancel,
    ) {
        if let Some(res) = export_verified_solution(&cde, prep, n_target) {
            return Some(res);
        }
    }

    trace_stall(&mut cde, &frozen_mask, "p1", n_target, freed, max_excavate, tail_cut_x, min_repack_x);
    if cde.active_len <= sheet_l * 1.045 {
        if let Some(rep_fn) = report_shrink_progress {
            rep_fn(cde.active_len as f64);
        }
    }

    // Phase 2: Unfreeze crystal cores for final global 3-DOF compaction + compression squeeze if within 2.5% of `sheet_l`
    if cde.active_len <= sheet_l * 1.025 && Instant::now() < deadline {
        if optimize_cde_strip(
            &mut cde,
            profile,
            prep,
            None,
            sheet_l,
            true,
            seed ^ 0xF00D_CAFE,
            deadline,
            cancel,
        ) {
            compact_3dof_linearized(
                &mut cde,
                !profile.is_discrete_rot,
                5,
                deadline,
                cancel,
            );
            if let Some(res) = export_verified_solution(&cde, prep, n_target) {
                return Some(res);
            }
        }
        trace_stall(&mut cde, &frozen_mask, "p2", n_target, freed, max_excavate, tail_cut_x, min_repack_x);
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::{RigidTransform, Vec2};
    use crate::model::{Constraints, PieceSpec, Problem, Shape};
    use crate::solver::{build_instance, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN};

    #[test]
    fn seam_and_tail_excavation_recovers_extra_set_from_gapped_bands() {
        // Construct a 5-set layout on a 900 x 300 sheet with an artificial 140 mm interior V-seam gap at x=[320..460]
        // plus a 110 mm right tail (total wasted gap = 250 mm, enough for set #6 which needs ~145 mm!)
        let prob = Problem {
            length: 900.0,
            width: 300.0,
            pieces: vec![
                PieceSpec {
                    id: "P1".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(135.0, 0.0),
                            Vec2::new(135.0, 140.0),
                            Vec2::new(0.0, 140.0),
                        ],
                    },
                },
                PieceSpec {
                    id: "P2".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(135.0, 0.0),
                            Vec2::new(135.0, 140.0),
                            Vec2::new(0.0, 140.0),
                        ],
                    },
                },
            ],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);

        // Place 5 sets: sets 1..=2 tightly at x=2, 142; leave big interior gap [280..500]; sets 3..=5 at x=500, 640, 755
        let xs = [2.0, 142.0, 500.0, 640.0, 760.0];
        let mut seed_insts = Vec::new();
        for (idx, &x) in xs.iter().enumerate() {
            let set_id = idx + 1;
            seed_insts.push(build_instance(&prep, 0, set_id, RigidTransform::new(0.0, x, 2.0)));
            seed_insts.push(build_instance(&prep, 1, set_id, RigidTransform::new(0.0, x, 150.0)));
        }

        let res = excavate_seams_and_tail_for_n(
            &compiled,
            &profile,
            &prep,
            &seed_insts,
            6,
            99,
            Instant::now() + Duration::from_secs(3),
            None,
            None,
            None,
        );
        assert!(
            res.is_some(),
            "Seam & Tail Excavation must harvest interior band gap + tail slack to fit set #6"
        );
    }

    #[test]
    fn small_sheet_600x250_scaled_excavation_and_expired_deadline_never_overrun_or_panic() {
        let prob = Problem {
            length: 600.0,
            width: 250.0,
            pieces: vec![PieceSpec {
                id: "S".into(),
                quantity: 2,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(75.0, 0.0),
                        Vec2::new(75.0, 95.0),
                        Vec2::new(0.0, 95.0),
                    ],
                },
            }],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);
        let mut seed_insts = Vec::new();
        for (idx, &x) in [2.0, 90.0, 260.0, 360.0].iter().enumerate() {
            seed_insts.push(build_instance(&prep, 0, idx + 1, RigidTransform::new(0.0, x, 2.0)));
            seed_insts.push(build_instance(&prep, 0, idx + 1, RigidTransform::new(0.0, x, 110.0)));
        }
        // 1. Expired deadline must abort in < 50 ms
        let t0 = Instant::now();
        let expired = excavate_seams_and_tail_for_n(
            &compiled,
            &profile,
            &prep,
            &seed_insts,
            5,
            7,
            Instant::now(),
            None,
            None,
            None,
        );
        assert!(expired.is_none());
        assert!(t0.elapsed() < Duration::from_millis(50));

        // 2. Small 600x250 sheet must pack set #5 cleanly with proportional seam/tail widths
        let ok = excavate_seams_and_tail_for_n(
            &compiled,
            &profile,
            &prep,
            &seed_insts,
            5,
            7,
            Instant::now() + Duration::from_millis(1200),
            None,
            None,
            None,
        );
        assert!(ok.is_some(), "600x250 scaled excavation must pack set #5 without panic");
    }

    #[test]
    fn frozen_micro_edge_graze_does_not_block_subproblem_success() {
        // C0 (report v13.5 §16): a verified seed piece flush with the sheet edge grazes `sheet_margin` in f32 and,
        // being frozen, used to keep `total_raw > 0` forever.
        let prob = Problem {
            length: 600.0,
            width: 250.0,
            pieces: vec![PieceSpec {
                id: "S".into(),
                quantity: 2,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(75.0, 0.0),
                        Vec2::new(75.0, 95.0),
                        Vec2::new(0.0, 95.0),
                    ],
                },
            }],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);
        let insts = vec![
            build_instance(&prep, 0, 1, RigidTransform::new(0.0, 2.0, 2.0)),
            build_instance(&prep, 0, 1, RigidTransform::new(0.0, 2.0, 110.0)),
            build_instance(&prep, 0, 2, RigidTransform::new(0.0, 40.0, 2.0)), // overlaps item 0
            build_instance(&prep, 0, 2, RigidTransform::new(0.0, 300.0, 2.0)),
        ];
        let mut cde = instances_to_cde(&compiled, &insts, 600.0);
        // Push frozen item 0 to graze the left edge by 0.001 mm.
        let shift = cde.meta[0].raw_aabb.min_x - (compiled.sheet_margin - 0.001);
        let (r, tx, ty) = (cde.hot[0].rot_idx, cde.hot[0].tx - shift, cde.hot[0].ty);
        if r == u16::MAX {
            let th = cde.meta[0].theta_rad;
            cde.move_to_angle(0, th, tx, ty);
        } else {
            cde.move_to_rot(0, r, tx, ty);
        }
        assert!(!cde.is_strictly_feasible(), "fixture must start with the frozen edge graze");
        let frozen = [true, true, false, false];
        let ok = optimize_cde_strip(
            &mut cde,
            &profile,
            &prep,
            Some(&frozen),
            600.0,
            false,
            5,
            Instant::now() + Duration::from_secs(2),
            None,
        );
        assert!(ok, "micro edge graze on a frozen item must not block success");
        assert!(export_verified_solution(&cde, &prep, 2).is_some(), "verifier must accept the clamped export");
    }
}

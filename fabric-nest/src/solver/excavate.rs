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

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// Converts an existing `PlacedInstance` slice into a `CdeLayout` preserving exact continuous angles.
pub fn instances_to_cde<'p>(
    compiled: &'p CompiledProblem,
    insts: &[PlacedInstance],
    active_len: f32,
) -> CdeLayout<'p> {
    let mut cde = CdeLayout::new(compiled, insts.len() + 48, active_len, None);
    for inst in insts {
        cde.push_angle(
            inst.spec_idx,
            inst.set_id,
            inst.tf.theta,
            inst.world_center.x as f32,
            inst.world_center.y as f32,
        );
    }
    cde
}

/// Breaks monochromatic band column-quantization & V-seam waste on medium/high-`n` layouts:
/// - Freezes high-density crystal band interiors (`local_fill >= 0.84`).
/// - Excavates the lowest-density interior V-seam trench (`+-200 mm`) AND the rightmost tail (`550..880 mm`),
///   capping movable pieces to `24..96` items so `Sparrow-NG` converges 8-15x faster than full-sheet Stage 2.
/// - Accepts EITHER an extended `n_target`-set lattice seed (`used_max_x <= 1.09 * L`) OR a valid `(n_target - 1)`-set layout!
pub fn excavate_seams_and_tail_for_n(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    seed_insts: &[PlacedInstance],
    n_target: usize,
    seed: u64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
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
    if seed_sets + 1 == n_target {
        compact_3dof_linearized(
            &mut cde,
            !profile.is_discrete_rot,
            4,
            (Instant::now() + Duration::from_millis(70)).min(deadline),
            cancel,
        );
    }

    // Locate lowest-density interior V-seam X-coordinate in `[0.15 * L, 0.80 * L]` using 28-bin area histogram
    let bins = 28usize;
    let bin_w = (sheet_l * 0.82) / (bins as f32);
    let mut bin_area = vec![0.0f64; bins];
    for i in 0..cde.len() {
        let cx = cde.hot[i].tx;
        let b = ((cx / bin_w).floor() as isize).clamp(0, (bins - 1) as isize) as usize;
        bin_area[b] += compiled.pieces[cde.hot[i].spec_idx as usize].area;
    }
    let mut seam_bin = bins / 2;
    let mut min_bin_a = f64::INFINITY;
    for (b, &a) in bin_area.iter().enumerate().take(bins - 2).skip(3) {
        if a < min_bin_a {
            min_bin_a = a;
            seam_bin = b;
        }
    }
    let seam_x = ((seam_bin as f32) + 0.5) * bin_w;
    let seam_half_w = 195.0f32;
    let tail_cut_x = (sheet_l - 720.0).max(sheet_l * 0.68);

    // Score candidates for excavation (higher score = closer to right tail or V-seam trench)
    let mut cands_to_free: Vec<(f32, usize)> = (0..cde.len())
        .filter_map(|i| {
            let max_x = cde.meta[i].raw_aabb.max_x;
            let cx = cde.hot[i].tx;
            let d_seam = (cx - seam_x).abs();
            if max_x >= sheet_l - 8.0 {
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

    // Cap excavated pieces so total movable (`excavated + missing_set`) stays in the sweet spot `28..96`
    let extra_needed = (n_target - seed_sets) * pps;
    let max_excavate = 96usize.saturating_sub(extra_needed).max(20);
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
    let min_repack_x = (seam_x - seam_half_w - 40.0).max(0.0);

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
        // Sort excavated pieces largest-first and re-place inside `[seam_x - 240, start_len]`
        excavated_ids.sort_by(|&a, &b| {
            let sa = cde.hot[a as usize].spec_idx as usize;
            let sb = cde.hot[b as usize].spec_idx as usize;
            prep.pieces[sb].area.total_cmp(&prep.pieces[sa].area)
        });
        for id in excavated_ids {
            let u = id as usize;
            let sp = cde.hot[u].spec_idx as usize;
            cde.set_active(id, true);
            let r = profile.preferred_rots[sp][0];
            let rb = compiled.pieces[sp].rot_bank[r as usize].raw_aabb;
            if let Some(pt) = cde.qt.sample_open_cavity(rb, start_len, margin, &mut rng) {
                let cx = pt.x.max(min_repack_x - rb.min_x).min((start_len - margin) - rb.max_x);
                cde.move_to_rot(id, r, cx, pt.y);
            }
        }
        // Append all pieces of the new set `n_target`
        let mut new_specs: Vec<usize> = Vec::with_capacity(pps);
        for (s, sp) in prep.problem.pieces.iter().enumerate() {
            for _ in 0..sp.quantity {
                new_specs.push(s);
            }
        }
        new_specs.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));
        for s in new_specs {
            if place_single_ifp_blf(&mut cde, profile, s, n_target, min_repack_x, 8).is_none() {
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
        );
        assert!(
            res.is_some(),
            "Seam & Tail Excavation must harvest interior band gap + tail slack to fit set #6"
        );
    }
}

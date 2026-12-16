use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::cde::layout::{CdeLayout, CompiledProblem};
use crate::cde::rot_bank::Vec2f;
use crate::model::Solution;
use crate::solver::nfp_blf::{inject_fillers_into_cavities, place_single_ifp_blf};
use crate::solver::profile::{PieceRole, SetProfile};
use crate::solver::sparrow_ng::{
    compact_3dof_linearized, export_verified_solution, optimize_cde_strip,
};
use crate::solver::{PlacedInstance, PreparedProblem};

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// Solves `n_target` complete sets by packing `k in {1, 2, 3, 4}` complete sets onto a seamless
/// periodic X-cylinder (`x mod P`, zero vertical band walls!) using `Sparrow-NG`, unrolling `reps = n_target / k`
/// copies at the minimum-clipping phase, freezing all interior replicas, and packing only the boundary-clipped
/// pieces + `n_target % k` remainder sets into the open ends.
pub fn solve_periodic_cylinder_for_n(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    n_target: usize,
    seed: u64,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<(Vec<PlacedInstance>, Solution)> {
    if n_target < 3
        || !compiled.defects.is_empty()
        || cancelled(cancel)
        || Instant::now() >= deadline
    {
        return None;
    }

    // Rank candidate block sizes `k in {1, 2, 3, 4}` where `n_target / k >= 2` and `k * pps <= 120`
    let mut k_cands: Vec<usize> = (1..=4)
        .filter(|&k| {
            n_target / k >= 2 && prep.scale.norm_pieces(k * prep.pieces_per_set) <= 125.0
        })
        .collect();
    // Prefer `k` that divides `n_target` evenly or leaves smallest remainder, and `k >= 2` so pieces interlock across sets
    k_cands.sort_by_key(|&k| {
        let rem = n_target % k;
        let k_bonus = if k >= 2 { 0usize } else { 1 };
        (rem, k_bonus, usize::MAX - k)
    });
    k_cands.truncate(2);
    if k_cands.is_empty() {
        return None;
    }

    let sheet_l = compiled.sheet_l;
    let sheet_w = compiled.sheet_w;
    let margin = compiled.sheet_margin;
    let n_k = k_cands.len();

    for (ki, &k) in k_cands.iter().enumerate() {
        if cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        let rem_total = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
        let slice_dl = if ki + 1 < n_k {
            Instant::now() + Duration::from_secs_f64(rem_total * 0.55)
        } else {
            deadline
        };

        let reps = n_target / k;
        let rem_sets = n_target % k;
        // Target period `P`: reserve proportional length for `rem_sets` plus a modest unroll seam margin
        let seam_reserve = (compiled.pieces[profile.dominant_spec].bounding_radius * 0.55)
            .clamp(35.0, 190.0);
        let usable_for_cyl = sheet_l * ((k * reps) as f32 / (n_target as f32)) - seam_reserve;
        let p_target = (usable_for_cyl / (reps as f32)).max(120.0);
        let p_init = (p_target * 1.18).min(sheet_l * 0.75).max(p_target + 20.0);

        // Build `k`-set periodic cylinder layout (Macro-first when fillers exist!)
        let cyl_dl = (Instant::now()
            + Duration::from_secs_f64(
                slice_dl.saturating_duration_since(Instant::now()).as_secs_f64() * 0.55,
            ))
        .min(slice_dl);

        let mut rng = StdRng::seed_from_u64(seed ^ ((k as u64) * 0x9E37_79B9));
        let mut cyl = CdeLayout::new(compiled, k * prep.pieces_per_set, p_init, Some(p_init));
        for set_id in 1..=k {
            for (s, sp) in prep.problem.pieces.iter().enumerate() {
                if profile.has_fillers && profile.roles[s] == PieceRole::CavityFiller {
                    continue;
                }
                for _ in 0..sp.quantity {
                    let r = profile.preferred_rots[s][0];
                    let rb = compiled.pieces[s].rot_bank[r as usize].raw_aabb;
                    let lo_y = margin - rb.min_y;
                    let hi_y = (sheet_w - margin) - rb.max_y;
                    if lo_y > hi_y {
                        continue;
                    }
                    let tx = rng.gen_range(0.0..p_init);
                    let ty = rng.gen_range(lo_y..=hi_y);
                    cyl.push_rot(s, set_id, r, tx, ty);
                }
            }
        }

        // Compress periodic cylinder toward `p_target`
        optimize_cde_strip(
            &mut cyl,
            profile,
            prep,
            None,
            p_target,
            false,
            seed ^ 0xA5A5_5A5A ^ (k as u64),
            cyl_dl,
            cancel,
        );
        if !cyl.is_strictly_feasible() {
            continue;
        }
        let p_achieved = cyl.active_len;
        if p_achieved * (reps as f32) > sheet_l * 1.04 {
            continue;
        }

        // Choose cyclic cut phase `phi in [0, P)` minimizing total area of pieces straddling the cut line `x = phi`
        let best_phi = find_min_cut_phase(&cyl, p_achieved);

        // Unroll `reps` copies onto a bounded sheet `CdeLayout`
        let mut sheet = CdeLayout::new(compiled, n_target * prep.pieces_per_set, sheet_l, None);
        let mut frozen_mask: Vec<bool> = Vec::with_capacity(n_target * prep.pieces_per_set);
        let mut loose_items: Vec<(usize, usize, u16, f32)> = Vec::new(); // (spec_idx, set_id, rot_hint, y_hint)

        // Track placed counts per `(set_id, spec_idx)` so every set `1..=n_target` is 100% complete
        let mut placed_counts = vec![vec![0usize; prep.pieces.len()]; n_target + 1];

        for rep_idx in 0..reps {
            let base_set = rep_idx * k;
            let x_offset = (rep_idx as f32) * p_achieved;
            for i in 0..cyl.len() {
                let h = &cyl.hot[i];
                let m = &cyl.meta[i];
                let sp = h.spec_idx as usize;
                let set_id = base_set + m.set_id;
                let entry = cyl.entry_of(i);
                let rel_x = (h.tx - best_phi).rem_euclid(p_achieved);
                let world_tx = x_offset + rel_x;
                let min_x = world_tx + entry.raw_aabb.min_x;
                let max_x = world_tx + entry.raw_aabb.max_x;
                // Straddles cyclic cut (`rel_x + max_x > P` or `rel_x + min_x < 0` on outer ends) or overflows sheet_l
                let straddles_cut = (rep_idx == 0 && rel_x + entry.raw_aabb.min_x < margin)
                    || (rep_idx + 1 == reps && rel_x + entry.raw_aabb.max_x > p_achieved)
                    || min_x < margin
                    || max_x > sheet_l - margin;

                let r_hint = if h.rot_idx != u16::MAX {
                    h.rot_idx
                } else {
                    compiled.pieces[sp].nearest_rot_idx(m.theta_rad)
                };

                if !straddles_cut && !sheet.collides_entry(entry, world_tx, h.ty, None) {
                    if h.rot_idx != u16::MAX {
                        sheet.push_rot(sp, set_id, h.rot_idx, world_tx, h.ty);
                    } else {
                        sheet.push_angle(sp, set_id, m.theta_rad, world_tx, h.ty);
                    }
                    frozen_mask.push(true);
                    placed_counts[set_id][sp] += 1;
                } else {
                    loose_items.push((sp, set_id, r_hint, h.ty));
                    placed_counts[set_id][sp] += 1;
                }
            }
        }

        // Queue all deferred CavityFillers across `1..=reps*k` plus all pieces of remainder sets `(reps*k + 1)..=n_target`
        let mut filler_queue: Vec<(usize, usize)> = Vec::new();
        for set_id in 1..=n_target {
            for (s, sp) in prep.problem.pieces.iter().enumerate() {
                while placed_counts[set_id][s] < sp.quantity {
                    placed_counts[set_id][s] += 1;
                    if profile.roles[s] == PieceRole::CavityFiller {
                        filler_queue.push((s, set_id));
                    } else {
                        loose_items.push((
                            s,
                            set_id,
                            profile.preferred_rots[s][0],
                            sheet_w * 0.5,
                        ));
                    }
                }
            }
        }
        let _ = rem_sets;

        // Place loose macro/boundary items via IFP+NFP BLF (allowing temporary tail slack up to `1.08 * sheet_l`)
        sheet.active_len = sheet_l * 1.08;
        loose_items.sort_by(|a, b| prep.pieces[b.0].area.total_cmp(&prep.pieces[a.0].area));
        for (sp, set_id, r_hint, _y_hint) in loose_items {
            if cancelled(cancel) || Instant::now() >= slice_dl {
                break;
            }
            if place_single_ifp_blf(&mut sheet, profile, sp, set_id, 0.0, 8).is_none() {
                let rb = compiled.pieces[sp].rot_bank[r_hint as usize].raw_aabb;
                let pt = sheet
                    .qt
                    .sample_open_cavity(rb, sheet.active_len, margin, &mut rng)
                    .unwrap_or(Vec2f::new(sheet_l * 0.85, sheet_w * 0.5));
                sheet.push_rot(sp, set_id, r_hint, pt.x, pt.y);
            }
            frozen_mask.push(false);
        }
        if cancelled(cancel) || Instant::now() >= slice_dl {
            continue;
        }

        // Inject small fillers into open cavities across the whole unrolled sheet
        for (sp, set_id) in filler_queue {
            if cancelled(cancel) || Instant::now() >= slice_dl {
                break;
            }
            if !inject_fillers_into_cavities(
                &mut sheet,
                profile,
                prep,
                &[(sp, set_id)],
                slice_dl,
                cancel,
            ) {
                let r = profile.preferred_rots[sp][0];
                let rb = compiled.pieces[sp].rot_bank[r as usize].raw_aabb;
                let pt = sheet
                    .qt
                    .sample_open_cavity(rb, sheet.active_len, margin, &mut rng)
                    .unwrap_or(Vec2f::new(sheet_l * 0.5, sheet_w * 0.5));
                sheet.push_rot(sp, set_id, r, pt.x, pt.y);
            }
            frozen_mask.push(false);
        }

        if sheet.used_max_x() <= sheet_l && sheet.is_strictly_feasible() {
            sheet.active_len = sheet_l;
            if let Some(res) = export_verified_solution(&sheet, prep, n_target) {
                return Some(res);
            }
        }

        // Phase 1: Optimize only the unfrozen seam/remainder/filler pieces (`15..60` items -> blazing fast!)
        sheet.active_len = sheet.used_max_x().clamp(sheet_l, sheet_l * 1.08);
        let frozen_dl = (Instant::now()
            + Duration::from_secs_f64(
                slice_dl.saturating_duration_since(Instant::now()).as_secs_f64() * 0.65,
            ))
        .min(slice_dl);
        if optimize_cde_strip(
            &mut sheet,
            profile,
            prep,
            Some(&frozen_mask),
            sheet_l,
            false,
            seed ^ 0x1357_9BDF,
            frozen_dl,
            cancel,
        ) {
            if let Some(res) = export_verified_solution(&sheet, prep, n_target) {
                return Some(res);
            }
        }

        // Phase 2: Unfreeze all pieces for global 3-DOF compaction + final squeeze if close
        if sheet.active_len <= sheet_l * 1.035 && Instant::now() < slice_dl {
            if optimize_cde_strip(
                &mut sheet,
                profile,
                prep,
                None,
                sheet_l,
                true,
                seed ^ 0x2468_ACE0,
                slice_dl,
                cancel,
            ) {
                compact_3dof_linearized(
                    &mut sheet,
                    !profile.is_discrete_rot,
                    6,
                    slice_dl,
                    cancel,
                );
                if let Some(res) = export_verified_solution(&sheet, prep, n_target) {
                    return Some(res);
                }
            }
        }
    }

    None
}

fn find_min_cut_phase(cyl: &CdeLayout<'_>, period: f32) -> f32 {
    let steps = 36usize;
    let mut best_phi = 0.0f32;
    let mut best_cut_area = f64::INFINITY;
    for s in 0..steps {
        let phi = period * (s as f32) / (steps as f32);
        let mut cut_area = 0.0_f64;
        for i in 0..cyl.len() {
            let h = &cyl.hot[i];
            let entry = cyl.entry_of(i);
            let rel_x = (h.tx - phi).rem_euclid(period);
            if rel_x + entry.raw_aabb.min_x < 0.0 || rel_x + entry.raw_aabb.max_x > period {
                cut_area += cyl.compiled.pieces[h.spec_idx as usize].area;
            }
        }
        if cut_area < best_cut_area {
            best_cut_area = cut_area;
            best_phi = phi;
        }
    }
    best_phi
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::Vec2;
    use crate::model::{Constraints, PieceSpec, Problem, Shape};
    use crate::solver::{STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN};

    #[test]
    fn periodic_cylinder_interlocks_multi_type_sets_and_unrolls_validly() {
        let prob = Problem {
            length: 1320.0,
            width: 310.0,
            pieces: vec![
                PieceSpec {
                    id: "A_L".into(),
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
                    id: "B_BLK".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(115.0, 0.0),
                            Vec2::new(115.0, 88.0),
                            Vec2::new(0.0, 88.0),
                        ],
                    },
                },
                PieceSpec {
                    id: "C_TAB".into(),
                    quantity: 2,
                    shape: Shape::Circle { radius: 14.0 },
                },
            ],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);
        let res = solve_periodic_cylinder_for_n(
            &compiled,
            &profile,
            &prep,
            10,
            2026,
            Instant::now() + Duration::from_secs(4),
            None,
        );
        assert!(
            res.is_some(),
            "Periodic k-Set Cylinder must solve 10 heterogeneous L + block + circle sets validly"
        );
    }
}

//! Heterogeneous Exact-NFP Orbital Beam Search (`hetero_beam.rs`):
//! Stage-2-only (`0 ms` Stage 1 cost) width-`B` (`B = 5`) constructive beam search for multi-type
//! concave garment kits (`num_types >= 8 && top2_area_share <= 0.40`).
//!
//! Instead of greedy 1-piece horizontal Y-ray BLF or monochromatic lattice bands, maintains `B = 5`
//! diverse partial `CdeLayout` states, branches each heterogeneous `MacroSkeleton` piece across its
//! top rotations at exact 2D NFP orbital pocket vertices (`collect_orbital_contacts_2d`), filters
//! every candidate with 4-layer `Exact-CDE` (`0.000 mm` bloat), and scores states by:
//!   `used_max_x + 0.35 * (AabbArea - PlacedArea) / W - 2.2 * contact_bonus`
//! before pouring `CorridorStrip` and `CavityFiller` pieces into the open interior pockets.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::cde::layout::{CdeLayout, CompiledProblem};
use crate::cde::rot_bank::{Aabbf, PairContact, Vec2f};
use crate::geom::{Aabb, RigidTransform, Vec2};
use crate::geom::nfp::collect_orbital_contacts_2d;
use crate::solver::nfp_blf::place_single_ifp_blf;
use crate::solver::profile::{PieceRole, SetProfile};
use crate::solver::qp_compact::compact_cde_3dof_qp;
use crate::solver::{build_instance, PlacedInstance, PreparedProblem};

const BEAM_WIDTH: usize = 5;
const MAX_FRONTIER_OBS: usize = 16;

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

#[derive(Clone)]
struct BeamState<'p> {
    cde: CdeLayout<'p>,
    placed_insts: Vec<PlacedInstance>,
    union_aabb: Aabbf,
    placed_area: f64,
    contact_bonus: f32,
    score: f32,
    last_ty: f32,
}

impl<'p> BeamState<'p> {
    fn new(compiled: &'p CompiledProblem, expected_items: usize, max_len: f32) -> Self {
        Self {
            cde: CdeLayout::new(compiled, expected_items, max_len, None),
            placed_insts: Vec::with_capacity(expected_items),
            union_aabb: Aabbf::EMPTY,
            placed_area: 0.0,
            contact_bonus: 0.0,
            score: 0.0,
            last_ty: 0.0,
        }
    }

    #[inline]
    fn compute_score(&self) -> f32 {
        let used_x = self.cde.used_max_x();
        if self.cde.is_empty() {
            return 0.0;
        }
        let bw = (self.union_aabb.max_x - self.union_aabb.min_x).max(1.0) as f64;
        let bh = (self.union_aabb.max_y - self.union_aabb.min_y).max(1.0) as f64;
        let void_area = (bw * bh - self.placed_area).max(0.0);
        let sheet_w = (self.cde.compiled.sheet_w as f64).max(1.0);
        used_x + (0.35 * void_area / sheet_w) as f32 - 2.2 * self.contact_bonus
    }
}

/// Counts tight wall + neighbor contacts (`signed_gap <= 2.2 mm`) at `(tx, ty)` for `id`.
fn measure_tight_contact_bonus(
    cde: &mut CdeLayout<'_>,
    id: u16,
    contact_buf: &mut Vec<(u16, PairContact)>,
) -> f32 {
    let u = id as usize;
    let rb = cde.meta[u].raw_aabb;
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;
    let mut bonus = 0.0f32;
    if rb.min_x <= margin + 1.5 {
        bonus += 1.1;
    }
    if rb.min_y <= margin + 1.5 || rb.max_y >= w - margin - 1.5 {
        bonus += 1.0;
    }
    cde.collect_item_contacts(id, 2.5, contact_buf);
    let mut touched_neighbors = 0u32;
    let mut last_nid = u16::MAX;
    for &(nid, c) in contact_buf.iter() {
        if c.signed_gap <= 2.2 && nid != last_nid {
            last_nid = nid;
            touched_neighbors += 1;
            bonus += 1.35;
            if touched_neighbors >= 4 {
                break;
            }
        }
    }
    bonus
}

/// Builds a heterogeneous interleaved Macro queue + trailing Corridor/Filler queue for `n_sets`.
fn build_hetero_queues(
    prep: &PreparedProblem,
    profile: &SetProfile,
    n_sets: usize,
    include_fillers_at_end: bool,
) -> (Vec<(usize, usize)>, Vec<(usize, usize)>) {
    // Sort non-filler specs by `area / solidity^0.6` descending so large concave hosts place first,
    // immediately followed by complementary medium partners within each 2-set mini-batch.
    let mut macro_specs: Vec<usize> = (0..prep.pieces.len())
        .filter(|&s| {
            prep.problem.pieces[s].quantity > 0 && profile.roles[s] == PieceRole::MacroSkeleton
        })
        .collect();
    let mut tail_specs: Vec<usize> = (0..prep.pieces.len())
        .filter(|&s| {
            prep.problem.pieces[s].quantity > 0 && profile.roles[s] != PieceRole::MacroSkeleton
        })
        .collect();

    if macro_specs.is_empty() {
        // Fallback if all pieces were classified small/corridor
        macro_specs = (0..prep.pieces.len())
            .filter(|&s| prep.problem.pieces[s].quantity > 0)
            .collect();
        tail_specs.clear();
    }

    let host_priority = |s: usize| -> f64 {
        let a = prep.pieces[s].area;
        let hull_a = crate::geom::polygon_area(&crate::geom::offset::convex_hull(
            &prep.pieces[s].clean_poly,
        ))
        .max(a);
        let sol = (a / hull_a.max(1.0)).clamp(0.25, 1.0);
        a / sol.powf(0.6)
    };
    macro_specs.sort_by(|&a, &b| host_priority(b).total_cmp(&host_priority(a)));
    tail_specs.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));

    let mut macro_queue = Vec::with_capacity(n_sets * prep.pieces_per_set);
    // Group in 2-set mini-batches so complementary left/right or self-pair orientations interlock
    let mut set_cursor = 1usize;
    while set_cursor <= n_sets {
        let batch_end = (set_cursor + 1).min(n_sets);
        for &s in &macro_specs {
            let q = prep.problem.pieces[s].quantity;
            for sid in set_cursor..=batch_end {
                for _ in 0..q {
                    macro_queue.push((s, sid));
                }
            }
        }
        set_cursor = batch_end + 1;
    }

    let mut filler_queue = Vec::new();
    if include_fillers_at_end {
        for &s in &tail_specs {
            let q = prep.problem.pieces[s].quantity;
            for sid in 1..=n_sets {
                for _ in 0..q {
                    filler_queue.push((s, sid));
                }
            }
        }
    }
    (macro_queue, filler_queue)
}

/// Runs width-`B` (`B = 5`) Exact-NFP Orbital Beam Search on `n_sets` inside `[0, max_len] x [0, sheet_w]`.
/// When `include_fillers` is `false`, packs only `MacroSkeleton` pieces (for `Sparrow-NG` Stage A macro split);
/// when `true`, pours `CorridorStrip` and `CavityFiller` pieces into open pockets and runs 3-DOF Dual-QP compaction.
pub fn build_hetero_nfp_beam_seed<'p>(
    compiled: &'p CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    n_sets: usize,
    max_len: f32,
    include_fillers: bool,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<CdeLayout<'p>> {
    if n_sets == 0 || cancelled(cancel) || Instant::now() >= deadline {
        return None;
    }

    let expected_items = n_sets * prep.pieces_per_set;
    let (macro_queue, filler_queue) = build_hetero_queues(prep, profile, n_sets, include_fillers);
    if macro_queue.is_empty() {
        return None;
    }

    let sheet_w = compiled.sheet_w;
    let margin = compiled.sheet_margin;
    let safe_gap = compiled.safe_gap;

    let mut beam: Vec<BeamState<'p>> = vec![BeamState::new(compiled, expected_items, max_len)];
    let mut orbital_pts: Vec<Vec2> = Vec::with_capacity(32);
    let mut obs_indices: Vec<usize> = Vec::with_capacity(MAX_FRONTIER_OBS);
    let mut contact_buf: Vec<(u16, PairContact)> = Vec::with_capacity(24);

    let total_macro_steps = macro_queue.len();

    for (step_idx, &(spec_idx, set_id)) in macro_queue.iter().enumerate() {
        if cancelled(cancel) || Instant::now() >= deadline {
            return None;
        }
        // Dynamically narrow beam width after 52 macro pieces on huge sets so total runtime stays <= 1.1s
        let cur_beam_cap = if step_idx < 52 { BEAM_WIDTH } else { 2 };
        if beam.len() > cur_beam_cap {
            beam.truncate(cur_beam_cap);
        }
        let max_rots = if step_idx < 52 { 4usize } else { 2usize };
        let rots: Vec<u16> = profile.preferred_rots[spec_idx]
            .iter()
            .copied()
            .take(max_rots)
            .collect();

        let cp = &compiled.pieces[spec_idx];
        let mut next_beam: Vec<BeamState<'p>> = Vec::with_capacity(cur_beam_cap * 3);

        for parent in &beam {
            let cur_used_x = parent.cde.used_max_x();
            // Select up to `MAX_FRONTIER_OBS` rightmost/cavity obstacles for 2D NFP orbital contact generation
            obs_indices.clear();
            let n_placed = parent.placed_insts.len();
            if n_placed <= MAX_FRONTIER_OBS {
                obs_indices.extend(0..n_placed);
            } else {
                let mut ranked_obs: Vec<usize> = (0..n_placed).collect();
                ranked_obs.sort_unstable_by(|&a, &b| {
                    parent.placed_insts[b]
                        .aabb
                        .max_x
                        .total_cmp(&parent.placed_insts[a].aabb.max_x)
                });
                obs_indices.extend(ranked_obs.into_iter().take(MAX_FRONTIER_OBS));
            }

            // Collect top 2 distinct `(cand_score, rot_idx, tx, ty)` placements for this parent
            let mut best_cands: Vec<(f32, u16, f32, f32)> = Vec::with_capacity(4);

            for &rot_idx in &rots {
                if cancelled(cancel) || Instant::now() >= deadline {
                    break;
                }
                let entry = &cp.rot_bank[rot_idx as usize];
                let pw = entry.raw_aabb.max_x - entry.raw_aabb.min_x;
                let lo_x = margin - entry.raw_aabb.min_x;
                let hi_x = (max_len - margin) - entry.raw_aabb.max_x;
                let lo_y = margin - entry.raw_aabb.min_y;
                let hi_y = (sheet_w - margin) - entry.raw_aabb.max_y;
                if lo_x > hi_x || lo_y > hi_y {
                    continue;
                }

                let b_local_aabb = Aabb {
                    min_x: entry.raw_aabb.min_x as f64,
                    max_x: entry.raw_aabb.max_x as f64,
                    min_y: entry.raw_aabb.min_y as f64,
                    max_y: entry.raw_aabb.max_y as f64,
                };
                let region_hi_x = (cur_used_x + pw + 35.0).min(max_len - margin) as f64;
                let region = Aabb {
                    min_x: margin as f64,
                    max_x: region_hi_x.max(margin as f64 + 1.0),
                    min_y: margin as f64,
                    max_y: (sheet_w - margin) as f64,
                };

                collect_orbital_contacts_2d(
                    prep,
                    &prep.nfp_cache,
                    &parent.placed_insts,
                    &obs_indices,
                    spec_idx,
                    entry.theta_rad,
                    b_local_aabb,
                    region,
                    safe_gap,
                    16,
                    &mut orbital_pts,
                );

                // Also append bottom-right & top-right frontier anchor points so beam never runs dry
                let fx = (cur_used_x + 1.2 - entry.raw_aabb.min_x).clamp(lo_x, hi_x);
                orbital_pts.push(Vec2::new(fx as f64, lo_y as f64));
                orbital_pts.push(Vec2::new(fx as f64, hi_y as f64));

                let mut probe_cde = parent.cde.clone();
                let mut accepted_for_rot = 0usize;
                for &pt in &orbital_pts {
                    let raw_tx = (pt.x as f32).clamp(lo_x, hi_x);
                    let raw_ty = (pt.y as f32).clamp(lo_y, hi_y);
                    // Allow tiny 0.08 mm outward nudge if exact NFP vertex grazes a 3rd obstacle
                    let (mut tx, mut ty) = if !probe_cde.collides_entry(entry, raw_tx, raw_ty, None) {
                        (raw_tx, raw_ty)
                    } else if raw_tx + 0.15 <= hi_x
                        && !probe_cde.collides_entry(entry, raw_tx + 0.15, raw_ty, None)
                    {
                        (raw_tx + 0.15, raw_ty)
                    } else {
                        continue;
                    };

                    // Exact-CDE leftward + nearest-wall corner snap
                    let slid_x = probe_cde.slide_to_contact(
                        entry,
                        Vec2f::new(tx, ty),
                        Vec2f::new((tx - 48.0).max(lo_x), ty),
                        None,
                        5,
                    );
                    tx = slid_x.x;
                    let wall_y = if ty - lo_y <= hi_y - ty {
                        (ty - 18.0).max(lo_y)
                    } else {
                        (ty + 18.0).min(hi_y)
                    };
                    let slid_y = probe_cde.slide_to_contact(
                        entry,
                        Vec2f::new(tx, ty),
                        Vec2f::new(tx, wall_y),
                        None,
                        4,
                    );
                    ty = slid_y.y;

                    if best_cands
                        .iter()
                        .any(|&(_, r0, x0, y0)| r0 == rot_idx && (x0 - tx).abs() + (y0 - ty).abs() < 4.0)
                    {
                        continue;
                    }

                    // Quick proxy evaluation before committing child state
                    let cand_box = entry.raw_aabb.shifted(tx, ty);
                    let new_u = parent.union_aabb.union(cand_box);
                    let new_max_x = cur_used_x.max(cand_box.max_x);
                    let new_area = parent.placed_area + cp.area;
                    let void_pen = (((new_u.max_x - new_u.min_x).max(1.0) as f64)
                        * ((new_u.max_y - new_u.min_y).max(1.0) as f64)
                        - new_area)
                        .max(0.0)
                        / (sheet_w as f64).max(1.0);
                    let proxy = new_max_x + 0.35 * (void_pen as f32) + 0.04 * cand_box.max_x;

                    best_cands.push((proxy, rot_idx, tx, ty));
                    accepted_for_rot += 1;
                    if accepted_for_rot >= 3 {
                        break;
                    }
                }
            }

            best_cands.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

            let mut branched = 0usize;
            for &(_, rot_idx, tx, ty) in &best_cands {
                if branched >= 2 {
                    break;
                }
                let mut child = parent.clone();
                let id = child.cde.push_rot(spec_idx, set_id, rot_idx, tx, ty);
                let c_bonus = measure_tight_contact_bonus(&mut child.cde, id, &mut contact_buf);
                child.union_aabb = child.union_aabb.union(child.cde.meta[id as usize].raw_aabb);
                child.placed_area += cp.area;
                child.contact_bonus += c_bonus;
                child.last_ty = ty;
                let theta = cp.rot_bank[rot_idx as usize].theta_rad;
                let tf = RigidTransform::around_pivot(
                    theta,
                    cp.pivot,
                    Vec2::new(tx as f64, ty as f64),
                );
                child.placed_insts.push(build_instance(prep, spec_idx, set_id, tf));
                child.score = child.compute_score();
                next_beam.push(child);
                branched += 1;
            }

            // Fallback to IFP-BLF if orbital points hit full capacity at current frontier
            if branched == 0 {
                let mut child = parent.clone();
                if let Some(id) = place_single_ifp_blf(&mut child.cde, profile, spec_idx, set_id, 0.0, 6) {
                    let u = id as usize;
                    let tx = child.cde.hot[u].tx;
                    let ty = child.cde.hot[u].ty;
                    let theta = child.cde.meta[u].theta_rad;
                    let c_bonus = measure_tight_contact_bonus(&mut child.cde, id, &mut contact_buf);
                    child.union_aabb = child.union_aabb.union(child.cde.meta[u].raw_aabb);
                    child.placed_area += cp.area;
                    child.contact_bonus += c_bonus;
                    child.last_ty = ty;
                    let tf = RigidTransform::around_pivot(
                        theta,
                        cp.pivot,
                        Vec2::new(tx as f64, ty as f64),
                    );
                    child.placed_insts.push(build_instance(prep, spec_idx, set_id, tf));
                    child.score = child.compute_score();
                    next_beam.push(child);
                }
            }
        }

        if next_beam.is_empty() {
            return None;
        }
        next_beam.sort_unstable_by(|a, b| a.score.total_cmp(&b.score));

        // Keep top `cur_beam_cap` diverse states
        beam.clear();
        for cand in next_beam {
            let is_dup = beam.iter().any(|b| {
                (b.cde.used_max_x() - cand.cde.used_max_x()).abs() < 1.5
                    && (b.last_ty - cand.last_ty).abs() < 6.0
                    && (b.contact_bonus - cand.contact_bonus).abs() < 0.8
            });
            if !is_dup {
                beam.push(cand);
                if beam.len() >= cur_beam_cap {
                    break;
                }
            }
        }
        let _ = total_macro_steps;
    }

    // Pour trailing `CorridorStrip` + `CavityFiller` pieces into the top surviving beam state(s)
    let mut best_final: Option<CdeLayout<'p>> = None;
    for mut node in beam.into_iter().take(2) {
        if cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        let mut all_ok = true;
        for &(f_spec, f_set) in &filler_queue {
            if place_single_ifp_blf(&mut node.cde, profile, f_spec, f_set, 0.0, 6).is_none() {
                all_ok = false;
                break;
            }
        }
        if !all_ok {
            continue;
        }
        if !profile.is_discrete_rot && Instant::now() + Duration::from_millis(18) < deadline {
            let qp_dl = (Instant::now() + Duration::from_millis(24)).min(deadline);
            compact_cde_3dof_qp(&mut node.cde, true, None, 2, qp_dl, cancel);
        }
        if node.cde.is_strictly_feasible()
            && best_final
                .as_ref()
                .is_none_or(|b| node.cde.used_max_x() < b.used_max_x())
        {
            best_final = Some(node.cde);
        }
    }

    best_final
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Constraints, PieceSpec, Problem, Shape};
    use crate::solver::nfp_blf::pack_sets_blf;
    use crate::solver::profile::OrderingKind;
    use crate::solver::sparrow_ng::export_verified_solution;
    use crate::solver::{STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN};
    use crate::verifier::verify_solution;

    #[test]
    fn hetero_nfp_beam_outperforms_monochromatic_blf_by_over_3_percent_on_concave_multi_type_kit() {
        // 6-type concave heterogeneous garment kit (U-collar, L-front, L-back, tapered sleeve, gore wedge, pocket filler)
        // across `n = 4` complete sets inside a `W = 520 mm` roll: monochromatic spec-by-spec BLF leaves open U/L bays
        // until fillers arrive too late, whereas Hetero-NFP Beam interlocks complementary macros via 2D NFP orbital pockets!
        let prob = Problem {
            length: 3000.0,
            width: 520.0,
            pieces: vec![
                // 0: Deep U-collar (`200 x 190` with `120 x 125` open central bay)
                PieceSpec {
                    id: "U_COLLAR".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(200.0, 0.0),
                            Vec2::new(200.0, 190.0),
                            Vec2::new(160.0, 190.0),
                            Vec2::new(160.0, 55.0),
                            Vec2::new(40.0, 55.0),
                            Vec2::new(40.0, 190.0),
                            Vec2::new(0.0, 190.0),
                        ],
                    },
                },
                // 1: Large L-bodice (`240 x 210` with `155 x 135` concave step)
                PieceSpec {
                    id: "L_BODICE".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(240.0, 0.0),
                            Vec2::new(240.0, 75.0),
                            Vec2::new(85.0, 75.0),
                            Vec2::new(85.0, 210.0),
                            Vec2::new(0.0, 210.0),
                        ],
                    },
                },
                // 2: Medium yoke panel (`112 x 118` — fits right inside U_COLLAR's `120 x 125` bay via NFP orbital contact!)
                PieceSpec {
                    id: "YOKE".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(112.0, 0.0),
                            Vec2::new(106.0, 118.0),
                            Vec2::new(6.0, 118.0),
                        ],
                    },
                },
                // 3: Medium placket block (`144 x 124` — nests right inside L_BODICE's `155 x 135` step!)
                PieceSpec {
                    id: "PLACKET".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(144.0, 0.0),
                            Vec2::new(144.0, 124.0),
                            Vec2::new(0.0, 112.0),
                        ],
                    },
                },
                // 4: Tapered sleeve trapezoid
                PieceSpec {
                    id: "SLEEVE".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(210.0, 18.0),
                            Vec2::new(210.0, 132.0),
                            Vec2::new(0.0, 150.0),
                        ],
                    },
                },
                // 5: Small pocket gusset filler (`qty 2`)
                PieceSpec {
                    id: "GUSSET".into(),
                    quantity: 2,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(58.0, 0.0),
                            Vec2::new(58.0, 48.0),
                            Vec2::new(0.0, 48.0),
                        ],
                    },
                },
            ],
            constraints: Constraints::default(),
        };

        let prep = PreparedProblem::new(prob.clone());
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);
        let n_sets = 4usize;

        // Baseline: Monochromatic spec-by-spec BLF (`OrderingKind::AreaDesc`)
        let mono_cde = pack_sets_blf(
            &compiled,
            &profile,
            &prep,
            n_sets,
            3000.0,
            OrderingKind::AreaDesc,
            false,
            true,
            Instant::now() + Duration::from_secs(2),
            None,
        )
        .expect("monochromatic BLF must pack 4 sets in 3000 mm");
        let mono_len = mono_cde.used_max_x();

        // Hetero-NFP Beam Search (`B = 5`)
        let beam_cde = build_hetero_nfp_beam_seed(
            &compiled,
            &profile,
            &prep,
            n_sets,
            3000.0,
            true,
            Instant::now() + Duration::from_secs(2),
            None,
        )
        .expect("Hetero-NFP Beam must pack 4 sets in 3000 mm");
        let beam_len = beam_cde.used_max_x();

        let mono_density = (n_sets as f64 * prob.set_area()) / ((mono_len as f64) * prob.width);
        let beam_density = (n_sets as f64 * prob.set_area()) / ((beam_len as f64) * prob.width);
        let rel_gain_pct = ((beam_density - mono_density) / mono_density) * 100.0;

        eprintln!(
            "[Hetero-NFP Beam Test] MonoBLF={:.1} mm ({:.2}%) | HeteroBeam={:.1} mm ({:.2}%) | Relative Density Gain={:+.2}%",
            mono_len,
            mono_density * 100.0,
            beam_len,
            beam_density * 100.0,
            rel_gain_pct
        );

        assert!(
            rel_gain_pct >= 3.0,
            "Expected Hetero-NFP Beam strip density >= +3.0% over monochromatic BLF, got {:+.2}% (mono {:.1} mm vs beam {:.1} mm)",
            rel_gain_pct,
            mono_len,
            beam_len
        );

        let (_, sol) = export_verified_solution(&beam_cde, &prep, n_sets)
            .expect("Hetero-NFP Beam layout must pass verify_solution");
        assert!(verify_solution(&prob, &sol).valid);
    }
}

//! Phase 3 (`super_tile.rs`): Multi-Type `Super-Tile` Solvers for Low/Medium-`n` High-Type Sets
//! - Topology A (`solve_toroidal_periodic_tiling`): `k in {1, 2, 3}` complete sets packed on a periodic
//!   X-cylinder of circumference `P` (zero artificial flat seam wall inside the period!), compressed via
//!   toroidal continuous coordinate/angle descent + GLS, unrolled at the minimum-clipping cyclic phase,
//!   with boundary-straddling & remainder pieces repacked via 2D NFP orbital contacts.
//! - Topology B (`solve_super_column_cover`): Multi-type full-height `Super-Column` generation using
//!   `MacroCluster`s + 2D NFP orbital contacts, 6-round subgradient Lagrangian Reduced-Cost Pricing,
//!   bounded integer Branch-and-Bound set cover, and `0 / 180 deg` rigid column seam interlocking via 1D NFP rays.

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};

use crate::geom::nfp::{collect_orbital_contacts_2d, leftmost_feasible_x_nfp};
use crate::geom::{Aabb, RigidTransform, Vec2};
use crate::model::RotationPolicy;
use crate::solver::loss::{raw_pair_loss, GlsWeights};
use crate::solver::{
    build_instance, instance_inside_sheet, instances_violate_gap, layout_used_max_x,
    translate_instance, update_instance_in_place, PlacedInstance, PreparedProblem, WorkBudget,
    STAGE2_SHEET_MARGIN,
};
use crate::spatial::SpatialIndex;

#[inline]
fn is_cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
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

/// Collects up to `cap` distinct candidate angles for `spec_idx`, prioritizing V12 continuous tangent-locked angles.
fn collect_piece_angles(prep: &PreparedProblem, spec_idx: usize, cap: usize) -> Vec<f64> {
    let pp = &prep.pieces[spec_idx];
    let mut out = Vec::with_capacity(cap);
    let push_uniq = |list: &mut Vec<f64>, raw: f64| {
        if list.len() >= cap {
            return;
        }
        let a = raw.rem_euclid(TAU);
        if angle_allowed(prep, a)
            && !list.iter().any(|&e| {
                let d = (e - a).abs().rem_euclid(TAU);
                d < 0.025 || (TAU - d) < 0.025
            })
        {
            list.push(a);
        }
    };
    for &a in &pp.continuous_pair_angles {
        push_uniq(&mut out, a);
    }
    if let Some(sp) = &pp.self_pair {
        push_uniq(&mut out, sp.base_theta);
        push_uniq(&mut out, sp.partner_theta);
    }
    if let Some(pm) = &pp.pocket_mate {
        push_uniq(&mut out, pm.guest_theta);
    }
    for &a in &pp.candidate_angles {
        push_uniq(&mut out, a);
    }
    if out.is_empty() {
        out.push(0.0);
    }
    out
}

#[inline]
fn y_wall_loss(inst: &PlacedInstance, sheet_w: f64) -> f64 {
    let margin = STAGE2_SHEET_MARGIN;
    let mut over = 0.0;
    if inst.aabb.min_y < margin {
        over += margin - inst.aabb.min_y;
    }
    if inst.aabb.max_y > sheet_w - margin {
        over += inst.aabb.max_y - (sheet_w - margin);
    }
    if over > 0.0 {
        over * (2.6 + 0.04 * over)
    } else {
        0.0
    }
}

#[inline]
fn toroidal_pair_loss(
    a: &PlacedInstance,
    b: &PlacedInstance,
    pitch: f64,
    prep: &PreparedProblem,
) -> f64 {
    let exp_a = a.aabb.expanded(prep.s2_gap);
    let mut sum = 0.0;
    for m in [-1isize, 0, 1] {
        let shift_x = (m as f64) * pitch;
        let sb = Aabb {
            min_x: b.aabb.min_x + shift_x,
            max_x: b.aabb.max_x + shift_x,
            min_y: b.aabb.min_y,
            max_y: b.aabb.max_y,
        };
        if !exp_a.intersects(sb) {
            continue;
        }
        if m == 0 {
            sum += raw_pair_loss(a, b, prep);
        } else {
            let tb = translate_instance(b, b.set_id, Vec2::new(shift_x, 0.0));
            sum += raw_pair_loss(a, &tb, prep);
        }
    }
    sum
}

fn toroidal_single_loss(
    idx: usize,
    cand: &PlacedInstance,
    insts: &[PlacedInstance],
    pitch: f64,
    sheet_w: f64,
    gls: &GlsWeights,
    prep: &PreparedProblem,
) -> f64 {
    let mut loss = y_wall_loss(cand, sheet_w);
    if cand.aabb.width() + prep.s2_gap >= pitch {
        let wrap_self = translate_instance(cand, cand.set_id, Vec2::new(pitch, 0.0));
        loss += raw_pair_loss(cand, &wrap_self, prep) * 2.0;
    }
    for (j, other) in insts.iter().enumerate() {
        if j == idx {
            continue;
        }
        let pl = toroidal_pair_loss(cand, other, pitch, prep);
        if pl > 0.0 {
            loss += gls.get(idx, j) * pl;
        }
    }
    loss
}

fn toroidal_total_loss(
    insts: &[PlacedInstance],
    pitch: f64,
    sheet_w: f64,
    gls: &GlsWeights,
    prep: &PreparedProblem,
) -> f64 {
    let mut total = 0.0;
    for (i, a) in insts.iter().enumerate() {
        total += y_wall_loss(a, sheet_w);
        if a.aabb.width() + prep.s2_gap >= pitch {
            let wrap_self = translate_instance(a, a.set_id, Vec2::new(pitch, 0.0));
            total += raw_pair_loss(a, &wrap_self, prep) * 2.0;
        }
        for (j, b) in insts.iter().enumerate().skip(i + 1) {
            let pl = toroidal_pair_loss(a, b, pitch, prep);
            if pl > 0.0 {
                total += gls.get(i, j) * pl;
            }
        }
    }
    total
}

/// Initializes `k` complete sets on the periodic X-cylinder `[0, pitch) x [0, W]`,
/// seeding compatible `MacroCluster`s first and placing remaining pieces at minimum-toroidal-loss sites.
fn init_toroidal_unit_cell(
    prep: &PreparedProblem,
    k: usize,
    pitch: f64,
    rng: &mut StdRng,
) -> Vec<PlacedInstance> {
    let sheet_w = prep.problem.width;
    let margin = STAGE2_SHEET_MARGIN + 5e-4;
    let mut rem: Vec<usize> = prep
        .problem
        .pieces
        .iter()
        .map(|p| p.quantity * k)
        .collect();
    let total_m = k * prep.pieces_per_set;
    let mut insts: Vec<PlacedInstance> = Vec::with_capacity(total_m);
    let gls = GlsWeights::new();

    // 1. Seed up to `k` disjoint high-fill MacroClusters if available
    for mc in prep.macro_clusters.iter().take(4) {
        while insts.len() + mc.members.len() <= total_m {
            let mut needed = vec![0usize; prep.pieces.len()];
            for m in &mc.members {
                needed[m.spec_idx] += 1;
            }
            if needed.iter().enumerate().any(|(s, &cnt)| cnt > rem[s]) {
                break;
            }
            if mc.comb_h + 2.0 * margin > sheet_w || mc.comb_w >= pitch * 0.96 {
                break;
            }
            let mut best_pos = Vec2::new(rng.gen_range(0.0..pitch), margin);
            let mut best_l = f64::INFINITY;
            for gx in 0..8 {
                let px = pitch * ((gx as f64 + rng.gen_range(0.1..0.9)) / 8.0);
                for gy in 0..5 {
                    let max_y0 = (sheet_w - mc.comb_h - margin).max(margin);
                    let py = if gy == 0 {
                        margin
                    } else if gy == 4 {
                        max_y0
                    } else {
                        margin + (max_y0 - margin) * (gy as f64 / 4.0)
                    };
                    let base = Vec2::new(px, py);
                    let mut cl = 0.0;
                    for m in &mc.members {
                        let piv = Vec2::new((base.x + m.offset.x).rem_euclid(pitch), base.y + m.offset.y);
                        let cand = build_instance(
                            prep,
                            m.spec_idx,
                            1,
                            RigidTransform::around_pivot(m.theta, prep.pieces[m.spec_idx].pivot, piv),
                        );
                        cl += toroidal_single_loss(usize::MAX, &cand, &insts, pitch, sheet_w, &gls, prep);
                    }
                    if cl < best_l {
                        best_l = cl;
                        best_pos = base;
                        if best_l == 0.0 {
                            break;
                        }
                    }
                }
                if best_l == 0.0 {
                    break;
                }
            }
            if best_l > 80.0 && !insts.is_empty() {
                break;
            }
            for m in &mc.members {
                rem[m.spec_idx] -= 1;
                let piv = Vec2::new(
                    (best_pos.x + m.offset.x).rem_euclid(pitch),
                    best_pos.y + m.offset.y,
                );
                insts.push(build_instance(
                    prep,
                    m.spec_idx,
                    1,
                    RigidTransform::around_pivot(m.theta, prep.pieces[m.spec_idx].pivot, piv),
                ));
            }
        }
    }

    // 2. Place remaining individual pieces sorted by area descending (with slight tie jitter)
    let mut items: Vec<usize> = Vec::with_capacity(total_m.saturating_sub(insts.len()));
    for (s, &cnt) in rem.iter().enumerate() {
        for _ in 0..cnt {
            items.push(s);
        }
    }
    items.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));

    for spec_idx in items {
        let angs = collect_piece_angles(prep, spec_idx, 6);
        let pp = &prep.pieces[spec_idx];
        let mut best_cand: Option<(f64, PlacedInstance)> = None;

        for &th in &angs {
            let proto = build_instance(
                prep,
                spec_idx,
                1,
                RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
            );
            if proto.aabb.height() + 2.0 * margin > sheet_w {
                continue;
            }
            let y_lo = -proto.aabb.min_y + margin;
            let y_hi = (sheet_w - margin - proto.aabb.max_y).max(y_lo);

            for gx in 0..10 {
                let px = pitch * ((gx as f64 + rng.gen_range(0.05..0.95)) / 10.0);
                for gy in 0..6 {
                    let py = if gy == 0 {
                        y_lo
                    } else if gy == 5 {
                        y_hi
                    } else {
                        y_lo + (y_hi - y_lo) * (gy as f64 / 5.0)
                    };
                    let cand = translate_instance(&proto, 1, Vec2::new(px, py));
                    let l = toroidal_single_loss(
                        usize::MAX,
                        &cand,
                        &insts,
                        pitch,
                        sheet_w,
                        &gls,
                        prep,
                    );
                    if best_cand.as_ref().is_none_or(|(bl, _)| l < *bl) {
                        best_cand = Some((l, cand));
                    }
                }
            }
        }
        if let Some((_, win)) = best_cand {
            insts.push(win);
        } else {
            let th0 = angs[0];
            insts.push(build_instance(
                prep,
                spec_idx,
                1,
                RigidTransform::around_pivot(
                    th0,
                    pp.pivot,
                    Vec2::new(rng.gen_range(0.0..pitch), 0.5 * sheet_w),
                ),
            ));
        }
    }

    // Assign valid per-spec set IDs `1..=k`
    let mut seen_by_spec = vec![0usize; prep.pieces.len()];
    for inst in &mut insts {
        let q = prep.problem.pieces[inst.spec_idx].quantity.max(1);
        inst.set_id = (seen_by_spec[inst.spec_idx] / q) + 1;
        seen_by_spec[inst.spec_idx] += 1;
    }
    insts
}

/// Packs `rem_items` (`(spec_idx, set_id)`) onto `[0, max_len] x [0, W]` around `placed` using
/// 2D NFP orbital contacts + 1D NFP horizontal ray sweeps.
fn repack_remainder_items_nfp(
    prep: &PreparedProblem,
    placed: &mut Vec<PlacedInstance>,
    rem_items: &[(usize, usize)],
    max_len: f64,
    budget: &mut WorkBudget,
    cancel: Option<&AtomicBool>,
) -> bool {
    if rem_items.is_empty() {
        return true;
    }
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let pad = margin + 5e-4;
    let safe_gap = prep.s1_gap;
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);

    let mut grid = SpatialIndex::new(
        max_len + 200.0,
        sheet_w,
        120.0,
        placed.len() + rem_items.len() + 8,
    );
    for (idx, inst) in placed.iter().enumerate() {
        grid.upsert(idx, inst.aabb);
    }

    let mut ordered = rem_items.to_vec();
    ordered.sort_by(|a, b| {
        prep.pieces[b.0]
            .area
            .total_cmp(&prep.pieces[a.0].area)
            .then_with(|| a.1.cmp(&b.1))
    });

    let mut scratch_cands = Vec::with_capacity(64);
    let mut scratch_ivs = Vec::with_capacity(64);
    let mut contact_pts = Vec::with_capacity(48);
    let mut contact_ys = Vec::with_capacity(24);
    let has_defects = !prep.problem.constraints.defect_zones.is_empty();

    for (spec_idx, set_id) in ordered {
        if is_cancelled(cancel) || !budget.consume(8) {
            return false;
        }
        let mut angs = collect_piece_angles(prep, spec_idx, 10);
        if continuous && angs.len() < 10 {
            let a0 = angs[0];
            for rot in [FRAC_PI_2, PI, PI + FRAC_PI_2] {
                let r = (a0 + rot).rem_euclid(TAU);
                if !angs.iter().any(|&e| {
                    let d = (e - r).abs().rem_euclid(TAU);
                    d < 0.025 || (TAU - d) < 0.025
                }) {
                    angs.push(r);
                }
            }
        }
        let pp = &prep.pieces[spec_idx];
        let cur_max_x = layout_used_max_x(placed);
        let mut best_inst: Option<(f64, f64, PlacedInstance)> = None;

        for &th in &angs {
            let proto = build_instance(
                prep,
                spec_idx,
                set_id,
                RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
            );
            let pw = proto.aabb.width();
            let ph = proto.aabb.height();
            if pw + 2.0 * pad > max_len || ph + 2.0 * pad > sheet_w {
                continue;
            }
            let piv_x_min = -proto.aabb.min_x + pad;
            let piv_x_max = (max_len - pad - proto.aabb.max_x).max(piv_x_min);
            let piv_y_min = -proto.aabb.min_y + pad;
            let piv_y_max = (sheet_w - pad - proto.aabb.max_y).max(piv_y_min);

            // A) 2D NFP orbital contacts near the frontier & left boundary pockets
            if !has_defects && placed.len() <= 420 {
                let search_x_hi = best_inst
                    .as_ref()
                    .map_or((cur_max_x + pw + 40.0).min(max_len - pad), |b| {
                        (b.0 + 12.0).min(max_len - pad)
                    });
                let region = Aabb {
                    min_x: pad,
                    min_y: pad,
                    max_x: search_x_hi.max(pad + pw),
                    max_y: sheet_w - pad,
                };
                grid.query(region.expanded(safe_gap + 2.0), 36, &mut scratch_cands);
                let obs_snap: Vec<usize> = scratch_cands.clone();
                collect_orbital_contacts_2d(
                    prep,
                    &prep.nfp_cache,
                    placed,
                    &obs_snap,
                    spec_idx,
                    th,
                    proto.aabb,
                    region,
                    safe_gap,
                    24,
                    &mut contact_pts,
                );
                for &pt in &contact_pts {
                    let max_x_pt = pt.x + proto.aabb.max_x;
                    if best_inst.as_ref().is_some_and(|b| max_x_pt > b.0 + 1.0) {
                        break;
                    }
                    let cand = translate_instance(&proto, set_id, pt);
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
                        .all(|&nid| !instances_violate_gap(&cand, &placed[nid], prep, safe_gap))
                    {
                        let wall_d = (cand.aabb.min_y - margin)
                            .min((sheet_w - margin - cand.aabb.max_y).max(0.0));
                        if best_inst
                            .as_ref()
                            .is_none_or(|(bx, bw, _)| (max_x_pt, wall_d) < (*bx, *bw))
                        {
                            best_inst = Some((max_x_pt, wall_d, cand));
                        }
                    }
                }
            }

            // B) 1D horizontal NFP ray scan across Y-tangency lines + uniform Y grid
            contact_ys.clear();
            contact_ys.push(piv_y_min);
            contact_ys.push(piv_y_max);
            if !has_defects {
                crate::geom::nfp::collect_nfp_contact_ys(
                    prep,
                    &prep.nfp_cache,
                    placed,
                    &mut grid,
                    spec_idx,
                    th,
                    proto.aabb,
                    piv_x_min,
                    best_inst
                        .as_ref()
                        .map_or(piv_x_max, |b| (b.0 - proto.aabb.max_x + 12.0).min(piv_x_max)),
                    piv_y_min,
                    piv_y_max,
                    safe_gap,
                    16,
                    &mut scratch_cands,
                    &mut contact_ys,
                );
            }
            for yi in 1..22 {
                let py = piv_y_min + (piv_y_max - piv_y_min) * (yi as f64 / 22.0);
                if !contact_ys.iter().any(|&e| (e - py).abs() <= 1.5) {
                    contact_ys.push(py);
                }
            }

            for &py in &contact_ys {
                let x_cap = best_inst
                    .as_ref()
                    .map_or(piv_x_max, |b| (b.0 - proto.aabb.max_x + 4.0).min(piv_x_max));
                if piv_x_min > x_cap {
                    break;
                }
                let Some(px) = leftmost_feasible_x_nfp(
                    prep,
                    &prep.nfp_cache,
                    placed,
                    &mut grid,
                    spec_idx,
                    th,
                    proto.aabb,
                    py,
                    piv_x_min,
                    x_cap,
                    safe_gap,
                    &mut scratch_cands,
                    &mut scratch_ivs,
                ) else {
                    continue;
                };
                let cand = translate_instance(&proto, set_id, Vec2::new(px, py));
                if has_defects && !instance_inside_sheet(&cand, prep, margin) {
                    continue;
                }
                grid.query(cand.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
                if scratch_cands
                    .iter()
                    .all(|&nid| !instances_violate_gap(&cand, &placed[nid], prep, safe_gap))
                {
                    let max_x_c = cand.aabb.max_x;
                    let wall_d =
                        (cand.aabb.min_y - margin).min((sheet_w - margin - cand.aabb.max_y).max(0.0));
                    if best_inst
                        .as_ref()
                        .is_none_or(|(bx, bw, _)| (max_x_c, wall_d) < (*bx, *bw))
                    {
                        best_inst = Some((max_x_c, wall_d, cand));
                    }
                }
            }
        }

        let Some((_, _, win_inst)) = best_inst else {
            return false;
        };
        let id = placed.len();
        grid.upsert(id, win_inst.aabb);
        placed.push(win_inst);
    }
    true
}

/// Topology A: Toroidal Periodic Unit Cell (`k in {1, 2, 3}` sets on an X-cylinder of pitch `P`)
/// with continuous toroidal pitch compression and NFP boundary/remainder repacking onto `[0, L] x [0, W]`.
pub fn solve_toroidal_periodic_tiling(
    prep: &PreparedProblem,
    target_floor_n: usize,
    seed: u64,
    budget: &mut WorkBudget,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<PlacedInstance>> {
    if prep.n_max_strict == 0
        || prep.pieces_per_set == 0
        || prep.pieces_per_set > 48
        || is_cancelled(cancel)
        || budget.exhausted()
    {
        return None;
    }

    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let set_area = prep.problem.set_area().max(1.0);
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);
    let mut rng = StdRng::seed_from_u64(seed ^ 0x517C_C1B7_2722_0A95);

    let mut ks = Vec::with_capacity(3);
    if prep.n_max_strict >= 2 && prep.pieces_per_set <= 44 {
        ks.push(1usize);
    }
    if prep.n_max_strict >= 4 && prep.pieces_per_set <= 28 && 2.0 * set_area < 0.72 * sheet_l * sheet_w {
        ks.push(2usize);
    }
    if prep.n_max_strict >= 6 && prep.pieces_per_set <= 16 && 3.0 * set_area < 0.65 * sheet_l * sheet_w {
        ks.push(3usize);
    }
    let tr = crate::cde::trace_enabled();
    if ks.is_empty() {
        if tr {
            eprintln!("[trace] toroidal exit=no_k pps={} n_max={}", prep.pieces_per_set, prep.n_max_strict);
        }
        return None;
    }
    let t_tor = Instant::now();

    let mut best_torus: Option<(f64, usize, f64, Vec<PlacedInstance>)> = None;

    for &k in &ks {
        if is_cancelled(cancel) || !budget.consume(40) {
            break;
        }
        let min_pitch = ((k as f64) * set_area) / (0.94 * sheet_w.max(1.0));
        let mut pitch = (((k as f64) * set_area) / (0.74 * sheet_w.max(1.0)))
            .clamp(min_pitch * 1.05, sheet_l * 0.92);
        let mut insts = init_toroidal_unit_cell(prep, k, pitch, &mut rng);
        let mut gls = GlsWeights::new();
        let mut scratch = insts[0].clone();

        let mut best_k_valid: Option<(f64, Vec<PlacedInstance>)> = None;
        let max_sweeps = if insts.len() <= 24 { 150usize } else { 95usize };
        let pitch0 = pitch;
        let mut sweeps_done = 0usize;
        let mut last_loss = f64::NAN;

        for sweep in 0..max_sweeps {
            if is_cancelled(cancel) || !budget.consume(insts.len() as i64) {
                break;
            }
            sweeps_done = sweep + 1;
            let cur_tot = toroidal_total_loss(&insts, pitch, sheet_w, &gls, prep);
            last_loss = cur_tot;
            if cur_tot <= 1e-12 {
                best_k_valid = Some((pitch, insts.clone()));
                if pitch <= min_pitch * 1.005 {
                    break;
                }
                // Compress cylinder circumference `P <- 0.990 * P` and scale pivot X coordinates proportionally
                let factor = 0.990_f64;
                pitch = (pitch * factor).max(min_pitch);
                for inst in &mut insts {
                    let old_c = inst.world_center;
                    let new_cx = (old_c.x * factor).rem_euclid(pitch);
                    let pp = &prep.pieces[inst.spec_idx];
                    let tf = RigidTransform::around_pivot(
                        inst.tf.theta,
                        pp.pivot,
                        Vec2::new(new_cx, old_c.y),
                    );
                    update_instance_in_place(inst, prep, inst.spec_idx, inst.set_id, tf);
                }
                gls.reset();
                continue;
            }

            // Continuous coordinate + angle descent on colliding cylinder instances
            let step_xy = if sweep % 3 == 0 { 14.0 } else { 3.5 };
            let step_th = if sweep % 3 == 0 { 0.085 } else { 0.022 };
            for i in 0..insts.len() {
                let base_l =
                    toroidal_single_loss(i, &insts[i], &insts, pitch, sheet_w, &gls, prep);
                if base_l <= 1e-12 {
                    continue;
                }
                let spec_idx = insts[i].spec_idx;
                let set_id = insts[i].set_id;
                let pivot = prep.pieces[spec_idx].pivot;
                let mut best_c = insts[i].world_center;
                let mut best_th = insts[i].tf.theta;
                let mut cur_l = base_l;

                for &(dx, dy, dth) in &[
                    (-step_xy, 0.0, 0.0),
                    (step_xy, 0.0, 0.0),
                    (0.0, -step_xy, 0.0),
                    (0.0, step_xy, 0.0),
                    (-0.5 * step_xy, -0.5 * step_xy, 0.0),
                    (0.5 * step_xy, 0.5 * step_xy, 0.0),
                    (0.0, 0.0, -step_th),
                    (0.0, 0.0, step_th),
                ] {
                    if dth != 0.0 && !continuous {
                        continue;
                    }
                    let th_try = (best_th + dth).rem_euclid(TAU);
                    let c_try = Vec2::new(
                        (best_c.x + dx).rem_euclid(pitch),
                        (best_c.y + dy).clamp(STAGE2_SHEET_MARGIN, sheet_w - STAGE2_SHEET_MARGIN),
                    );
                    let tf = RigidTransform::around_pivot(th_try, pivot, c_try);
                    update_instance_in_place(&mut scratch, prep, spec_idx, set_id, tf);
                    let nl = toroidal_single_loss(
                        i, &scratch, &insts, pitch, sheet_w, &gls, prep,
                    );
                    if nl + 1e-12 < cur_l {
                        cur_l = nl;
                        best_c = c_try;
                        best_th = th_try;
                    }
                }

                // Periodic random jump if stuck in deep overlap
                if cur_l >= base_l - 1e-6 && (sweep + i) % 5 == 0 {
                    let angs = collect_piece_angles(prep, spec_idx, 5);
                    let th_j = angs[rng.gen_range(0..angs.len())];
                    let c_j = Vec2::new(
                        rng.gen_range(0.0..pitch),
                        rng.gen_range(0.12 * sheet_w..0.88 * sheet_w),
                    );
                    let tf = RigidTransform::around_pivot(th_j, pivot, c_j);
                    update_instance_in_place(&mut scratch, prep, spec_idx, set_id, tf);
                    let jl = toroidal_single_loss(
                        i, &scratch, &insts, pitch, sheet_w, &gls, prep,
                    );
                    if jl < cur_l {
                        cur_l = jl;
                        best_c = c_j;
                        best_th = th_j;
                    }
                }

                if cur_l < base_l {
                    let tf = RigidTransform::around_pivot(best_th, pivot, best_c);
                    update_instance_in_place(&mut insts[i], prep, spec_idx, set_id, tf);
                }
            }

            // Update GLS weights every 6 sweeps on active cylinder collisions
            if sweep % 6 == 5 {
                gls.decay(0.85);
                for i in 0..insts.len() {
                    for j in (i + 1)..insts.len() {
                        if toroidal_pair_loss(&insts[i], &insts[j], pitch, prep) > 0.0 {
                            gls.boost(i, j, 0.75);
                        }
                    }
                }
            }
        }

        if tr {
            eprintln!(
                "[trace] toroidal k={} insts={} pitch0={:.0} min_pitch={:.0} sweeps={}/{} last_loss={:.1} valid_pitch={} t={}ms",
                k,
                insts.len(),
                pitch0,
                min_pitch,
                sweeps_done,
                max_sweeps,
                last_loss,
                best_k_valid.as_ref().map_or("-".to_string(), |(vp, _)| format!("{vp:.0}")),
                t_tor.elapsed().as_millis()
            );
        }
        if let Some((vp, v_insts)) = best_k_valid {
            let cyl_dens = ((k as f64) * set_area) / (vp * sheet_w.max(1.0));
            if best_torus
                .as_ref()
                .is_none_or(|(bd, _, _, _)| cyl_dens > *bd)
            {
                best_torus = Some((cyl_dens, k, vp, v_insts));
            }
        }
    }

    let Some((_, k_win, pitch_win, unit_cell)) = best_torus else {
        if tr {
            eprintln!("[trace] toroidal exit=no_valid_torus t={}ms", t_tor.elapsed().as_millis());
        }
        return None;
    };

    // Choose optimal cyclic cut phase `phase_x in [0, pitch_win)` minimizing boundary-straddling area at `x = 0`
    let mut best_phase = 0.0_f64;
    let mut best_straddle_area = f64::INFINITY;
    for p in 0..16 {
        let ph = pitch_win * (p as f64 / 16.0);
        let mut straddle = 0.0;
        for inst in &unit_cell {
            let cx = (inst.world_center.x + ph).rem_euclid(pitch_win);
            let dx = cx - inst.world_center.x;
            if inst.aabb.min_x + dx < STAGE2_SHEET_MARGIN
                || inst.aabb.max_x + dx > pitch_win
            {
                // Pieces crossing the cut line `x = 0` (or `x = pitch_win`) are clipped ONLY at the ends of `[0, L]`
                if inst.aabb.min_x + dx < STAGE2_SHEET_MARGIN {
                    straddle += prep.pieces[inst.spec_idx].area;
                }
            }
        }
        if straddle < best_straddle_area {
            best_straddle_area = straddle;
            best_phase = ph;
        }
    }

    let mut phased_unit: Vec<PlacedInstance> = unit_cell
        .iter()
        .map(|inst| {
            let cx = (inst.world_center.x + best_phase).rem_euclid(pitch_win);
            let pp = &prep.pieces[inst.spec_idx];
            build_instance(
                prep,
                inst.spec_idx,
                inst.set_id,
                RigidTransform::around_pivot(
                    inst.tf.theta,
                    pp.pivot,
                    Vec2::new(cx, inst.world_center.y),
                ),
            )
        })
        .collect();
    let min_ux = phased_unit
        .iter()
        .map(|i| i.aabb.min_x)
        .fold(f64::INFINITY, f64::min);
    let base_shift = STAGE2_SHEET_MARGIN + 5e-4 - min_ux.min(0.0);
    for inst in &mut phased_unit {
        *inst = translate_instance(inst, inst.set_id, Vec2::new(base_shift, 0.0));
    }

    let est_max_n = (((sheet_l / pitch_win).floor() as usize + 1) * k_win)
        .clamp(target_floor_n.max(1), prep.n_max_strict);
    let lo_try = target_floor_n.max(1);

    let mut best_unrolled: Option<Vec<PlacedInstance>> = None;
    let mut unroll_tries = 0usize;
    let mut last_rem = 0usize;

    for n_try in (lo_try..=est_max_n).rev() {
        if is_cancelled(cancel) || !budget.consume(30) {
            break;
        }
        unroll_tries += 1;
        if best_unrolled
            .as_ref()
            .is_some_and(|b| b.len() / prep.pieces_per_set > n_try)
        {
            break;
        }

        let copies = (n_try / k_win).min(((sheet_l / pitch_win).ceil() as usize).max(1));
        let mut core: Vec<PlacedInstance> = Vec::with_capacity(n_try * prep.pieces_per_set);
        let mut placed_counts = vec![0usize; prep.pieces.len()];
        let margin = 1e-4;

        for c in 0..copies {
            let sx = (c as f64) * pitch_win;
            for u in &phased_unit {
                let lim = n_try * prep.problem.pieces[u.spec_idx].quantity;
                if placed_counts[u.spec_idx] >= lim {
                    continue;
                }
                let cand = translate_instance(u, 1, Vec2::new(sx, 0.0));
                if instance_inside_sheet(&cand, prep, margin) {
                    let q = prep.problem.pieces[u.spec_idx].quantity.max(1);
                    let mut tagged = cand;
                    tagged.set_id = (placed_counts[u.spec_idx] / q) + 1;
                    placed_counts[u.spec_idx] += 1;
                    core.push(tagged);
                }
            }
        }

        // Rigidly slide the valid unrolled periodic core flush against `x = margin + 5e-4`
        if !core.is_empty() && prep.problem.constraints.defect_zones.is_empty() {
            let core_min_x = core
                .iter()
                .map(|i| i.aabb.min_x)
                .fold(f64::INFINITY, f64::min);
            if core_min_x > margin + 1e-3 {
                let shift = margin + 5e-4 - core_min_x;
                for inst in &mut core {
                    *inst = translate_instance(inst, inst.set_id, Vec2::new(shift, 0.0));
                }
            }
        }

        let mut rem_items: Vec<(usize, usize)> = Vec::new();
        for sp in 0..prep.pieces.len() {
            let q = prep.problem.pieces[sp].quantity;
            let full = n_try * q;
            for copy_idx in placed_counts[sp]..full {
                rem_items.push((sp, (copy_idx / q.max(1)) + 1));
            }
        }

        last_rem = rem_items.len();
        let mut exact_fit = core.clone();
        if repack_remainder_items_nfp(prep, &mut exact_fit, &rem_items, sheet_l, budget, cancel)
            && exact_fit.len() == n_try * prep.pieces_per_set
        {
            best_unrolled = Some(exact_fit);
            break;
        }

        // Near-fit boundary polish: allow `+28 mm` overhang and repair via 200 ms Sparrow squeeze
        if rem_items.len() <= 16 && n_try > target_floor_n {
            let mut near_fit = core;
            if repack_remainder_items_nfp(
                prep,
                &mut near_fit,
                &rem_items,
                sheet_l + 28.0,
                budget,
                cancel,
            ) && near_fit.len() == n_try * prep.pieces_per_set
            {
                let dl = Instant::now() + Duration::from_millis(220);
                if let Some((rep_insts, _)) = crate::solver::sparrow::repair_near_valid_layout(
                    prep,
                    &near_fit,
                    n_try,
                    Duration::from_millis(200),
                    dl,
                ) {
                    best_unrolled = Some(rep_insts);
                    break;
                }
            }
        }
    }

    if tr {
        eprintln!(
            "[trace] toroidal unroll k={} pitch={:.0} n_range={}..={} tries={} last_rem={} result={} t={}ms",
            k_win,
            pitch_win,
            lo_try,
            est_max_n,
            unroll_tries,
            last_rem,
            best_unrolled.as_ref().map_or(0, |b| b.len() / prep.pieces_per_set),
            t_tor.elapsed().as_millis()
        );
    }
    best_unrolled
}

#[derive(Clone)]
struct SuperColumn {
    insts: Vec<PlacedInstance>,
    counts: Vec<usize>,
    width: f64,
    area_sum: f64,
}

/// Builds one full-height (`W`) multi-type vertical `SuperColumn` guided by Lagrangian dual multipliers `dual_pi`.
fn build_single_super_column(
    prep: &PreparedProblem,
    dual_pi: &[f64],
    demand_cap: &[usize],
    anchor_choice: usize,
    width_mult: f64,
    budget: &mut WorkBudget,
) -> Option<SuperColumn> {
    if !budget.consume(18) {
        return None;
    }
    let n_specs = prep.pieces.len();
    let sheet_w = prep.problem.width;
    let sheet_l = prep.problem.length;
    let margin = 1e-4;
    let pad = margin + 5e-4;
    let safe_gap = prep.s1_gap;

    let mut counts = vec![0usize; n_specs];
    let mut insts: Vec<PlacedInstance> = Vec::with_capacity(24);
    let mut area_sum = 0.0;

    // Rank specs by `dual_pi[s] / area[s]` descending
    let mut spec_order: Vec<usize> = (0..n_specs).filter(|&s| demand_cap[s] > 0).collect();
    if spec_order.is_empty() {
        return None;
    }
    spec_order.sort_by(|&a, &b| {
        let ra = dual_pi[a] / prep.pieces[a].area.max(1.0);
        let rb = dual_pi[b] / prep.pieces[b].area.max(1.0);
        rb.total_cmp(&ra)
    });

    // Seed column bottom-left with a MacroCluster (on even rounds when available) or prioritized anchor spec
    let mut col_w_target = 0.0_f64;
    if !prep.macro_clusters.is_empty() && anchor_choice < prep.macro_clusters.len() {
        let mc = &prep.macro_clusters[anchor_choice];
        let mut need = vec![0usize; n_specs];
        for m in &mc.members {
            need[m.spec_idx] += 1;
        }
        if mc.comb_h + 2.0 * pad <= sheet_w
            && mc.comb_w + 2.0 * pad <= sheet_l
            && need.iter().enumerate().all(|(s, &c)| c <= demand_cap[s])
        {
            for m in &mc.members {
                counts[m.spec_idx] += 1;
                area_sum += prep.pieces[m.spec_idx].area;
                let piv = Vec2::new(pad + m.offset.x, pad + m.offset.y);
                insts.push(build_instance(
                    prep,
                    m.spec_idx,
                    1,
                    RigidTransform::around_pivot(m.theta, prep.pieces[m.spec_idx].pivot, piv),
                ));
            }
            col_w_target = (mc.comb_w * width_mult).clamp(mc.comb_w + 2.0, sheet_l * 0.48);
        }
    }

    if insts.is_empty() {
        let anchor_s = spec_order[anchor_choice % spec_order.len()];
        let angs = collect_piece_angles(prep, anchor_s, 6);
        let pp = &prep.pieces[anchor_s];
        let mut best_a: Option<(f64, PlacedInstance)> = None;
        for &th in &angs {
            let p = build_instance(
                prep,
                anchor_s,
                1,
                RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
            );
            if p.aabb.height() + 2.0 * pad <= sheet_w && p.aabb.width() + 2.0 * pad <= sheet_l {
                // Prefer narrow-X upright orientation as column spine
                let score = p.aabb.width() + 0.15 * p.aabb.height();
                if best_a.as_ref().is_none_or(|(bs, _)| score < *bs) {
                    let placed_p = translate_instance(
                        &p,
                        1,
                        Vec2::new(-p.aabb.min_x + pad, -p.aabb.min_y + pad),
                    );
                    best_a = Some((score, placed_p));
                }
            }
        }
        let (_, win_a) = best_a?;
        let aw = win_a.aabb.width();
        counts[anchor_s] += 1;
        area_sum += prep.pieces[anchor_s].area;
        insts.push(win_a);
        col_w_target = (aw * width_mult).clamp(aw + 4.0, sheet_l * 0.45);
    }

    let mut obs_indices: Vec<usize> = (0..insts.len()).collect();
    let mut contacts = Vec::with_capacity(32);

    // Greedily fill vertical column `[pad, pad + col_w_target] x [pad, sheet_w - pad]` via 2D NFP orbital contacts
    for _step in 0..26 {
        if !budget.consume(4) {
            break;
        }
        let cur_w = insts
            .iter()
            .map(|i| i.aabb.max_x - pad)
            .fold(1.0_f64, f64::max);
        let region = Aabb {
            min_x: pad,
            min_y: pad,
            max_x: (pad + col_w_target.max(cur_w * 1.06)).min(sheet_l - pad),
            max_y: sheet_w - pad,
        };

        let mut best_add: Option<(f64, usize, PlacedInstance)> = None;
        for &s in spec_order.iter().take(8) {
            if counts[s] >= demand_cap[s] {
                continue;
            }
            let angs = collect_piece_angles(prep, s, 4);
            let pp = &prep.pieces[s];
            for &th in &angs {
                let proto = build_instance(
                    prep,
                    s,
                    1,
                    RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
                );
                if proto.aabb.width() > region.width() || proto.aabb.height() > region.height() {
                    continue;
                }
                collect_orbital_contacts_2d(
                    prep,
                    &prep.nfp_cache,
                    &insts,
                    &obs_indices,
                    s,
                    th,
                    proto.aabb,
                    region,
                    safe_gap,
                    14,
                    &mut contacts,
                );
                for &pt in contacts.iter().take(6) {
                    let cand = translate_instance(&proto, 1, pt);
                    if cand.aabb.min_x < margin
                        || cand.aabb.max_x > region.max_x + 1e-4
                        || cand.aabb.min_y < margin
                        || cand.aabb.max_y > sheet_w - margin
                    {
                        continue;
                    }
                    if insts
                        .iter()
                        .any(|obs| instances_violate_gap(&cand, obs, prep, safe_gap))
                    {
                        continue;
                    }
                    let new_w = cur_w.max(cand.aabb.max_x - pad);
                    let dw = (new_w - cur_w).max(0.0);
                    // Reduced-cost marginal value: dual reward minus column width expansion and height penalty
                    let score = dual_pi[s] - 1.25 * dw - 0.008 * cand.aabb.min_y;
                    if best_add.as_ref().is_none_or(|(bs, _, _)| score > *bs) {
                        best_add = Some((score, s, cand));
                    }
                }
            }
        }

        let Some((_, win_s, win_cand)) = best_add else {
            break;
        };
        counts[win_s] += 1;
        area_sum += prep.pieces[win_s].area;
        obs_indices.push(insts.len());
        insts.push(win_cand);
    }

    let min_x = insts
        .iter()
        .map(|i| i.aabb.min_x)
        .fold(f64::INFINITY, f64::min);
    let max_x = insts
        .iter()
        .map(|i| i.aabb.max_x)
        .fold(0.0_f64, f64::max);
    if min_x > pad + 1e-4 {
        let shift = Vec2::new(pad - min_x, 0.0);
        for inst in &mut insts {
            *inst = translate_instance(inst, 1, shift);
        }
    }
    let width = (max_x - min_x).max(1.0);
    let col_density = area_sum / (width * sheet_w.max(1.0));
    if col_density < 0.75 {
        return None;
    }

    Some(SuperColumn {
        insts,
        counts,
        width,
        area_sum,
    })
}

/// Bounded integer Branch-and-Bound selecting `z_r >= 0` copies of each `SuperColumn`
/// (`sum z_r d_{r,s} <= D_s`) to minimize total estimated sheet length `sum z_r w_r + rem_area / (0.76 * W)`.
fn select_columns_branch_and_bound(
    cols: &[SuperColumn],
    demand: &[usize],
    piece_areas: &[f64],
    sheet_w: f64,
    sheet_l: f64,
) -> Vec<(usize, usize)> {
    if cols.is_empty() {
        return Vec::new();
    }
    let total_area: f64 = demand
        .iter()
        .enumerate()
        .map(|(s, &d)| (d as f64) * piece_areas[s])
        .sum();
    let rem_rate_est = 0.76 * sheet_w.max(1.0);
    let rem_rate_lb = 0.93 * sheet_w.max(1.0);

    let mut order: Vec<usize> = (0..cols.len()).collect();
    order.sort_by(|&a, &b| {
        let da = cols[a].area_sum / cols[a].width.max(1.0);
        let db = cols[b].area_sum / cols[b].width.max(1.0);
        db.total_cmp(&da)
    });
    order.truncate(36);

    let mut best_cost = total_area / rem_rate_est;
    let mut best_pick: Vec<(usize, usize)> = Vec::new();
    let mut cur_pick: Vec<(usize, usize)> = Vec::with_capacity(order.len());
    let mut rem_d = demand.to_vec();
    let mut nodes = 0usize;

    #[allow(clippy::too_many_arguments)]
    fn dfs(
        pos: usize,
        order: &[usize],
        cols: &[SuperColumn],
        rem_d: &mut [usize],
        cur_w: f64,
        rem_area: f64,
        rem_rate_est: f64,
        rem_rate_lb: f64,
        sheet_l: f64,
        cur_pick: &mut Vec<(usize, usize)>,
        best_cost: &mut f64,
        best_pick: &mut Vec<(usize, usize)>,
        nodes: &mut usize,
    ) {
        *nodes += 1;
        let est = cur_w + rem_area / rem_rate_est;
        if est < *best_cost {
            *best_cost = est;
            *best_pick = cur_pick.clone();
        }
        if pos >= order.len() || *nodes >= 3_200 || rem_area <= 1.0 {
            return;
        }
        let lb = cur_w + rem_area / rem_rate_lb;
        if lb >= *best_cost - 0.5 || cur_w >= sheet_l {
            return;
        }

        let cid = order[pos];
        let col = &cols[cid];
        let mut max_z = ((sheet_l - cur_w) / col.width.max(1.0)).floor() as usize;
        for (s, &cnt) in col.counts.iter().enumerate() {
            if cnt > 0 {
                max_z = max_z.min(rem_d[s] / cnt);
            }
        }
        max_z = max_z.min(12);

        for z in (0..=max_z).rev() {
            if *nodes >= 3_200 {
                break;
            }
            if z > 0 {
                for (s, &cnt) in col.counts.iter().enumerate() {
                    rem_d[s] -= z * cnt;
                }
                cur_pick.push((cid, z));
            }
            dfs(
                pos + 1,
                order,
                cols,
                rem_d,
                cur_w + (z as f64) * col.width,
                (rem_area - (z as f64) * col.area_sum).max(0.0),
                rem_rate_est,
                rem_rate_lb,
                sheet_l,
                cur_pick,
                best_cost,
                best_pick,
                nodes,
            );
            if z > 0 {
                cur_pick.pop();
                for (s, &cnt) in col.counts.iter().enumerate() {
                    rem_d[s] += z * cnt;
                }
            }
        }
    }

    dfs(
        0,
        &order,
        cols,
        &mut rem_d,
        0.0,
        total_area,
        rem_rate_est,
        rem_rate_lb,
        sheet_l * 1.04,
        &mut cur_pick,
        &mut best_cost,
        &mut best_pick,
        &mut nodes,
    );
    best_pick
}

/// Rotates an entire `SuperColumn` rigidly by `180 deg` (`det = +1`, zero reflection!) around its center `(cx, W/2)`
/// so adjacent tapered columns interlock upside-down like a zipper.
fn rotate_column_180_rigid(prep: &PreparedProblem, col: &SuperColumn) -> Option<Vec<PlacedInstance>> {
    let sheet_w = prep.problem.width;
    let min_x = col
        .insts
        .iter()
        .map(|i| i.aabb.min_x)
        .fold(f64::INFINITY, f64::min);
    let max_x = col
        .insts
        .iter()
        .map(|i| i.aabb.max_x)
        .fold(0.0_f64, f64::max);
    let sum_x = min_x + max_x;
    let mut out = Vec::with_capacity(col.insts.len());
    for inst in &col.insts {
        let new_th = (inst.tf.theta + PI).rem_euclid(TAU);
        if !angle_allowed(prep, new_th) {
            return None;
        }
        let new_piv = Vec2::new(sum_x - inst.world_center.x, sheet_w - inst.world_center.y);
        let pp = &prep.pieces[inst.spec_idx];
        out.push(build_instance(
            prep,
            inst.spec_idx,
            1,
            RigidTransform::around_pivot(new_th, pp.pivot, new_piv),
        ));
    }
    Some(out)
}

/// Ray-casts horizontally from `+inf` (`start_x`, strictly to the right of `placed`) leftward along `y = piv_b_y`,
/// returning the rightmost 1D NFP barrier `>= x_min` so a rigid column slides flush without jumping across obstacles.
#[allow(clippy::too_many_arguments)]
fn rightmost_nfp_barrier_x(
    prep: &PreparedProblem,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    moving_spec: usize,
    moving_theta: f64,
    b_local_aabb: Aabb,
    piv_b_y: f64,
    x_min: f64,
    start_x: f64,
    safe_gap: f64,
    scratch_cands: &mut Vec<usize>,
) -> f64 {
    if placed.is_empty() {
        return x_min;
    }
    let pad = safe_gap + 0.08;
    let swept = Aabb {
        min_x: x_min + b_local_aabb.min_x - pad,
        max_x: start_x.max(x_min) + b_local_aabb.max_x + pad,
        min_y: piv_b_y + b_local_aabb.min_y - pad,
        max_y: piv_b_y + b_local_aabb.max_y + pad,
    };
    grid.query(swept, usize::MAX, scratch_cands);
    let mut barrier = x_min;
    let by_lo = piv_b_y + b_local_aabb.min_y - pad;
    let by_hi = piv_b_y + b_local_aabb.max_y + pad;

    for &nid in scratch_cands.iter() {
        let obs = &placed[nid];
        if obs.aabb.max_y < by_lo || obs.aabb.min_y > by_hi {
            continue;
        }
        let nfp = prep.nfp_cache.get_or_compute(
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
        if ox + nfp.full_aabb.max_x <= barrier {
            continue;
        }
        for part in &nfp.parts {
            if let Some((_, xr)) = part.forbidden_x_at_y(dy) {
                let hi = ox + xr;
                if hi > barrier {
                    barrier = hi;
                }
            }
        }
    }
    barrier
}

/// Topology B: Multi-type `Super-Column` Lagrangian Reduced-Cost Pricing + Integer Branch-and-Bound Set Cover
/// with `0 / 180 deg` rigid column seam interlocking via 1D NFP horizontal rays.
pub fn solve_super_column_cover(
    prep: &PreparedProblem,
    target_floor_n: usize,
    budget: &mut WorkBudget,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<PlacedInstance>> {
    let n_specs = prep.pieces.len();
    if prep.n_max_strict == 0
        || n_specs < 3
        || !prep.problem.constraints.defect_zones.is_empty()
        || is_cancelled(cancel)
        || budget.exhausted()
    {
        return None;
    }

    let n_goal = (target_floor_n + 1).min(prep.n_max_strict);
    if n_goal == 0 || n_goal > 24 || n_goal * prep.pieces_per_set > 560 {
        return None;
    }

    let sheet_w = prep.problem.width;
    let sheet_l = prep.problem.length;
    let margin = 1e-4;
    let pad = margin + 5e-4;
    let safe_gap = prep.s1_gap;

    let demand: Vec<usize> = prep
        .problem
        .pieces
        .iter()
        .map(|p| p.quantity * n_goal)
        .collect();
    let piece_areas: Vec<f64> = prep.pieces.iter().map(|p| p.area).collect();
    let mut dual_pi: Vec<f64> = piece_areas
        .iter()
        .map(|&a| a / (0.84 * sheet_w.max(1.0)))
        .collect();

    let mut pool: Vec<SuperColumn> = Vec::with_capacity(72);
    let width_mults = [1.04_f64, 1.22, 1.45];

    // 6 rounds of subgradient Lagrangian Reduced-Cost Pricing
    for round in 0..6 {
        if is_cancelled(cancel) || budget.exhausted() {
            break;
        }
        let anchors_this_round = 12usize;
        for a_idx in 0..anchors_this_round {
            let wm = width_mults[(round + a_idx) % width_mults.len()];
            let Some(col) =
                build_single_super_column(prep, &dual_pi, &demand, a_idx + round * 2, wm, budget)
            else {
                continue;
            };
            // Deduplicate identical demand vectors, keeping shortest width
            if let Some(existing) = pool.iter_mut().find(|c| c.counts == col.counts) {
                if col.width < existing.width {
                    *existing = col;
                }
            } else {
                pool.push(col);
            }
        }
        if pool.is_empty() {
            continue;
        }

        // Greedy trial cover to compute unmet subgradient and boost dual prices on hard-to-pack specs
        let picked = select_columns_branch_and_bound(&pool, &demand, &piece_areas, sheet_w, sheet_l);
        let mut covered = vec![0usize; n_specs];
        for &(cid, z) in &picked {
            for s in 0..n_specs {
                covered[s] += z * pool[cid].counts[s];
            }
        }
        for s in 0..n_specs {
            if demand[s] > 0 {
                let unmet_frac = (demand[s].saturating_sub(covered[s]) as f64) / (demand[s] as f64);
                let step = 1.0 + 0.24 * (unmet_frac - 0.12);
                let lo_pi = piece_areas[s] / (1.06 * sheet_w.max(1.0));
                let hi_pi = piece_areas[s] / (0.50 * sheet_w.max(1.0));
                dual_pi[s] = (dual_pi[s] * step).clamp(lo_pi, hi_pi);
            }
        }
    }

    if pool.is_empty() || is_cancelled(cancel) {
        return None;
    }

    let picked = select_columns_branch_and_bound(&pool, &demand, &piece_areas, sheet_w, sheet_l);
    if picked.is_empty() {
        return None;
    }

    // Materialize chosen columns left-to-right, testing `0 deg` vs `180 deg` rigid rotation at each seam
    // and sliding each column flush into the previous column's jagged contour via 1D NFP rays!
    let mut placed: Vec<PlacedInstance> = Vec::with_capacity(n_goal * prep.pieces_per_set);
    let mut grid = SpatialIndex::new(
        sheet_l + 240.0,
        sheet_w,
        120.0,
        n_goal * prep.pieces_per_set + 8,
    );
    let mut placed_counts = vec![0usize; n_specs];
    let mut scratch_cands = Vec::with_capacity(64);
    let mut scratch_ivs = Vec::with_capacity(64);

    let mut col_seq: Vec<usize> = Vec::new();
    for &(cid, z) in &picked {
        for _ in 0..z {
            col_seq.push(cid);
        }
    }
    // Place widest/tallest-area columns first so jagged cavities face rightward for narrower columns
    col_seq.sort_by(|&a, &b| pool[b].area_sum.total_cmp(&pool[a].area_sum));

    for (seq_idx, cid) in col_seq.into_iter().enumerate() {
        if is_cancelled(cancel) {
            return None;
        }
        let col = &pool[cid];
        let cur_max_x = layout_used_max_x(&placed);

        let mut variants = vec![col.insts.clone()];
        if seq_idx % 2 == 1 || cur_max_x > 10.0 {
            if let Some(rot180) = rotate_column_180_rigid(prep, col) {
                variants.push(rot180);
            }
        }

        let mut best_slid: Option<(f64, Vec<PlacedInstance>)> = None;
        for var_insts in variants {
            let vmin_x = var_insts
                .iter()
                .map(|i| i.aabb.min_x)
                .fold(f64::INFINITY, f64::min);
            let start_shift = (cur_max_x + safe_gap + 2.0) - vmin_x;
            let shifted: Vec<PlacedInstance> = var_insts
                .into_iter()
                .map(|i| translate_instance(&i, 1, Vec2::new(start_shift, 0.0)))
                .collect();

            // Exact rigid column slide distance from `+inf` leftward up to the rightmost 1D NFP barrier
            let mut max_rigid_slide = f64::INFINITY;
            for b in &shifted {
                let proto_min_x = b.aabb.min_x - b.world_center.x;
                let proto_max_x = b.aabb.max_x - b.world_center.x;
                let proto_box = Aabb {
                    min_x: proto_min_x,
                    max_x: proto_max_x,
                    min_y: b.aabb.min_y - b.world_center.y,
                    max_y: b.aabb.max_y - b.world_center.y,
                };
                let x_min = -proto_min_x + pad;
                let bx = rightmost_nfp_barrier_x(
                    prep,
                    &placed,
                    &mut grid,
                    b.spec_idx,
                    b.tf.theta,
                    proto_box,
                    b.world_center.y,
                    x_min,
                    b.world_center.x,
                    safe_gap,
                    &mut scratch_cands,
                );
                max_rigid_slide = max_rigid_slide.min((b.world_center.x - bx).max(0.0));
            }
            let slide = if max_rigid_slide.is_finite() {
                max_rigid_slide
            } else {
                0.0
            };
            let mut slid: Vec<PlacedInstance> = shifted
                .iter()
                .map(|i| translate_instance(i, 1, Vec2::new(-slide, 0.0)))
                .collect();
            let valid_rigid = slid.iter().all(|b| {
                if b.aabb.min_x < margin
                    || b.aabb.min_y < margin
                    || b.aabb.max_y > sheet_w - margin
                {
                    return false;
                }
                grid.query(b.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
                scratch_cands
                    .iter()
                    .all(|&nid| !instances_violate_gap(b, &placed[nid], prep, safe_gap))
            });
            if !valid_rigid {
                slid = shifted;
            }
            let end_x = layout_used_max_x(&slid);
            if best_slid.as_ref().is_none_or(|(bx, _)| end_x < *bx) {
                best_slid = Some((end_x, slid));
            }
        }

        let (_, mut win_col) = best_slid?;
        // Individual left-to-right 1D NFP settle of each column member into the seam pockets!
        win_col.sort_by(|a, b| a.aabb.min_x.total_cmp(&b.aabb.min_x));
        for mut inst in win_col {
            if placed_counts[inst.spec_idx] >= demand[inst.spec_idx] {
                continue;
            }
            let proto_box = Aabb {
                min_x: inst.aabb.min_x - inst.world_center.x,
                max_x: inst.aabb.max_x - inst.world_center.x,
                min_y: inst.aabb.min_y - inst.world_center.y,
                max_y: inst.aabb.max_y - inst.world_center.y,
            };
            let x_min = -proto_box.min_x + pad;
            if let Some(nx) = leftmost_feasible_x_nfp(
                prep,
                &prep.nfp_cache,
                &placed,
                &mut grid,
                inst.spec_idx,
                inst.tf.theta,
                proto_box,
                inst.world_center.y,
                x_min,
                inst.world_center.x,
                safe_gap,
                &mut scratch_cands,
                &mut scratch_ivs,
            ) {
                if nx < inst.world_center.x {
                    let cand = translate_instance(
                        &inst,
                        1,
                        Vec2::new(nx - inst.world_center.x, 0.0),
                    );
                    grid.query(cand.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
                    if cand.aabb.min_x >= margin
                        && scratch_cands
                            .iter()
                            .all(|&nid| !instances_violate_gap(&cand, &placed[nid], prep, safe_gap))
                    {
                        inst = cand;
                    }
                }
            }
            // Guarantee `inst` itself is 100% gap-free against all previously committed `placed` pieces
            grid.query(inst.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
            let inst_ok = inst.aabb.min_x >= margin
                && inst.aabb.min_y >= margin
                && inst.aabb.max_y <= sheet_w - margin
                && scratch_cands
                    .iter()
                    .all(|&nid| !instances_violate_gap(&inst, &placed[nid], prep, safe_gap));
            if !inst_ok {
                let bx = rightmost_nfp_barrier_x(
                    prep,
                    &placed,
                    &mut grid,
                    inst.spec_idx,
                    inst.tf.theta,
                    proto_box,
                    inst.world_center.y,
                    x_min,
                    layout_used_max_x(&placed) + inst.aabb.width() + safe_gap + 2.0,
                    safe_gap,
                    &mut scratch_cands,
                );
                inst = translate_instance(&inst, 1, Vec2::new(bx - inst.world_center.x, 0.0));
                grid.query(inst.aabb.expanded(safe_gap), usize::MAX, &mut scratch_cands);
                if inst.aabb.min_x < margin
                    || scratch_cands
                        .iter()
                        .any(|&nid| instances_violate_gap(&inst, &placed[nid], prep, safe_gap))
                {
                    return None;
                }
            }
            if inst.aabb.max_x > sheet_l + 32.0 {
                return None;
            }
            let q = prep.problem.pieces[inst.spec_idx].quantity.max(1);
            inst.set_id = (placed_counts[inst.spec_idx] / q) + 1;
            placed_counts[inst.spec_idx] += 1;
            let id = placed.len();
            grid.upsert(id, inst.aabb);
            placed.push(inst);
        }
    }

    let mut rem_items: Vec<(usize, usize)> = Vec::new();
    for s in 0..n_specs {
        let q = prep.problem.pieces[s].quantity.max(1);
        for copy_idx in placed_counts[s]..demand[s] {
            rem_items.push((s, (copy_idx / q) + 1));
        }
    }

    let mut exact = placed.clone();
    if repack_remainder_items_nfp(prep, &mut exact, &rem_items, sheet_l, budget, cancel)
        && exact.len() == n_goal * prep.pieces_per_set
        && layout_used_max_x(&exact) <= sheet_l - margin
    {
        return Some(exact);
    }

    if rem_items.len() <= 18
        && repack_remainder_items_nfp(
            prep,
            &mut placed,
            &rem_items,
            sheet_l + 32.0,
            budget,
            cancel,
        )
        && placed.len() == n_goal * prep.pieces_per_set
    {
        let dl = Instant::now() + Duration::from_millis(240);
        if let Some((rep_insts, _)) = crate::solver::sparrow::repair_near_valid_layout(
            prep,
            &placed,
            n_goal,
            Duration::from_millis(220),
            dl,
        ) {
            return Some(rep_insts);
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem_str;
    use crate::solver::instances_to_solution;
    use crate::verifier::verify_solution;

    #[test]
    fn toroidal_and_super_column_pack_multi_type_concave_garment_kit_validly() {
        let json = r#"{
            "L": 2400, "W": 900,
            "pieces": [
                {"id": "BODICE_L", "quantity": 1, "vertices": [
                    [0,0],[340,0],[340,120],[140,130],[130,280],[0,280]
                ]},
                {"id": "BODICE_R", "quantity": 1, "vertices": [
                    [0,0],[340,0],[340,280],[210,280],[200,130],[0,120]
                ]},
                {"id": "SLEEVE", "quantity": 2, "vertices": [
                    [0,25],[260,0],[260,165],[0,140]
                ]},
                {"id": "COLLAR", "quantity": 1, "vertices": [
                    [0,0],[220,0],[220,46],[0,46]
                ]},
                {"id": "CUFF", "quantity": 2, "vertices": [
                    [0,0],[95,0],[95,55],[0,55]
                ]},
                {"id": "PATCH", "quantity": 2, "radius": 24}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());

        let mut b1 = WorkBudget::new(50_000, Instant::now() + Duration::from_secs(4), None);
        let tor = solve_toroidal_periodic_tiling(&prep, 1, 2026, &mut b1, None)
            .expect("toroidal periodic tiling must pack valid sets");
        let sol_tor = instances_to_solution(&prep, &tor);
        let rep_tor = verify_solution(&prob, &sol_tor);
        assert!(
            rep_tor.valid && rep_tor.n >= 5,
            "expected valid toroidal n >= 5, got n={} errs={:?}",
            rep_tor.n,
            rep_tor.errors
        );

        let mut b2 = WorkBudget::new(50_000, Instant::now() + Duration::from_secs(4), None);
        let col = solve_super_column_cover(&prep, rep_tor.n.saturating_sub(1), &mut b2, None)
            .expect("super-column cover must pack valid sets");
        let sol_col = instances_to_solution(&prep, &col);
        let rep_col = verify_solution(&prob, &sol_col);
        assert!(
            rep_col.valid && rep_col.n >= 5,
            "expected valid super-column n >= 5, got n={} errs={:?}",
            rep_col.n,
            rep_col.errors
        );
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::cde::layout::{CdeLayout, CompiledProblem};
use crate::cde::rot_bank::{Aabbf, RotEntry, Vec2f};
use crate::solver::profile::{
    OrderingKind, PieceRole, SetProfile, SoftCluster, ALL_ORDERINGS,
};
use crate::solver::PreparedProblem;

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

#[derive(Clone, Debug)]
enum PackTask {
    Single { spec_idx: usize, set_id: usize },
    Cluster { cluster_idx: usize, set_id: usize },
}

/// Computes the leftmost collision-free X coordinate `tx in [x_lo, x_hi]` at fixed `ty` for `entry`,
/// jumping across colliding surrogate convex parts and sliding into open concave bays.
fn leftmost_x_at_y(
    cde: &mut CdeLayout<'_>,
    entry: &RotEntry,
    ty: f32,
    x_lo: f32,
    x_hi: f32,
) -> Option<f32> {
    if x_lo > x_hi {
        return None;
    }
    let y_min = entry.surr_aabb.min_y + ty;
    let y_max = entry.surr_aabb.max_y + ty;

    if !cde.collides_entry(entry, x_lo, ty, None) {
        return Some(x_lo);
    }

    // Collect candidate right-edge jump points from active items overlapping `[y_min, y_max]`
    let mut jumps: Vec<f32> = Vec::with_capacity(24);
    for i in 0..cde.hot.len() {
        let h = &cde.hot[i];
        if !h.active || h.surr_aabb.max_y < y_min || h.surr_aabb.min_y > y_max {
            continue;
        }
        let obs_e = cde.entry_of(i);
        if obs_e.is_circle || obs_e.n_parts <= 1 {
            let jx = h.surr_aabb.max_x - entry.surr_aabb.min_x + 0.02;
            if jx >= x_lo && jx <= x_hi {
                jumps.push(jx);
            }
        } else {
            // Concave multi-part obstacle: emit individual convex-part right boundaries so pieces enter concave waists!
            for p in 0..(obs_e.n_parts as usize) {
                let pb = obs_e.parts[p].aabb.shifted(h.tx, h.ty);
                if pb.max_y >= y_min && pb.min_y <= y_max {
                    let jx = pb.max_x - entry.surr_aabb.min_x + 0.02;
                    if jx >= x_lo && jx <= x_hi {
                        jumps.push(jx);
                    }
                }
            }
        }
    }
    // Also jump past permanent Finals defect zones if present
    for d in &cde.compiled.defects {
        if d.surr_aabb.max_y >= y_min && d.surr_aabb.min_y <= y_max {
            let jx = d.surr_aabb.max_x - entry.surr_aabb.min_x + 0.02;
            if jx >= x_lo && jx <= x_hi {
                jumps.push(jx);
            }
        }
    }

    jumps.sort_unstable_by(|a, b| a.total_cmp(b));
    for jx in jumps {
        if !cde.collides_entry(entry, jx, ty, None) {
            // Slide back leftward into exact concave pocket contact
            let back = (jx - 65.0).max(x_lo);
            let snapped = cde.slide_to_contact(
                entry,
                Vec2f::new(jx, ty),
                Vec2f::new(back, ty),
                None,
                7,
            );
            return Some(snapped.x);
        }
    }
    None
}

/// Collects deduplicated IFP wall + neighbor-tangency Y coordinates inside `[lo_y, hi_y]`.
fn collect_candidate_ys(
    cde: &CdeLayout<'_>,
    raw_aabb: Aabbf,
    surr_aabb: Aabbf,
    role: PieceRole,
    x_hint_max: f32,
    out_ys: &mut Vec<f32>,
) {
    out_ys.clear();
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;
    let lo_y = margin - raw_aabb.min_y;
    let hi_y = (w - margin) - raw_aabb.max_y;
    if lo_y > hi_y {
        return;
    }

    let push_y = |list: &mut Vec<f32>, y: f32| {
        if y >= lo_y && y <= hi_y && !list.iter().any(|&e| (e - y).abs() < 1.2) {
            list.push(y);
        }
    };

    // 1. Exact IFP bottom & top sheet wall contacts
    push_y(out_ys, lo_y);
    push_y(out_ys, hi_y);
    if role != PieceRole::CorridorStrip {
        push_y(out_ys, 0.5 * (lo_y + hi_y));
    }

    // 2. Neighbor top/bottom tangency contacts & concave sub-part pocket floors/ceilings
    let step = (cde.hot.len() / 64).max(1);
    for i in (0..cde.hot.len()).step_by(step) {
        let h = &cde.hot[i];
        if !h.active || h.surr_aabb.min_x > x_hint_max {
            continue;
        }
        push_y(out_ys, h.surr_aabb.max_y - surr_aabb.min_y + 0.02);
        push_y(out_ys, h.surr_aabb.min_y - surr_aabb.max_y - 0.02);
        let obs_e = cde.entry_of(i);
        if !obs_e.is_circle && obs_e.n_parts > 1 {
            for p in 0..(obs_e.n_parts as usize) {
                let pb = obs_e.parts[p].aabb.shifted(h.tx, h.ty);
                push_y(out_ys, pb.max_y - surr_aabb.min_y + 0.02);
                push_y(out_ys, pb.min_y - surr_aabb.max_y - 0.02);
            }
        }
        push_y(out_ys, h.ty);
        if out_ys.len() >= 36 {
            break;
        }
    }

    // Uniform 7-lane fallback so interior pockets are never missed
    for k in 1..7 {
        let frac = (k as f32) / 7.0;
        push_y(out_ys, lo_y + frac * (hi_y - lo_y));
    }
}

/// Places a single piece into `cde` inside `[min_region_x, cde.active_len]` using IFP + NFP-style
/// concave-part tangency rays and corner-snap contact sliding. Returns placed item id if feasible.
pub fn place_single_ifp_blf(
    cde: &mut CdeLayout<'_>,
    profile: &SetProfile,
    spec_idx: usize,
    set_id: usize,
    min_region_x: f32,
    max_rots: usize,
) -> Option<u16> {
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;
    let role = profile.roles[spec_idx];
    let rots: Vec<u16> = profile.preferred_rots[spec_idx]
        .iter()
        .copied()
        .take(max_rots.max(1))
        .collect();

    let cur_used = cde.used_max_x().max(200.0);
    let mut best: Option<(f32, u16, f32, f32)> = None; // (score, rot_idx, tx, ty)
    let mut ys = Vec::with_capacity(36);

    for rot_idx in rots {
        let entry = cde.compiled.pieces[spec_idx].rot_bank[rot_idx as usize];
        let x_lo = (margin - entry.raw_aabb.min_x).max(min_region_x - entry.raw_aabb.min_x);
        let x_hi_cap = (cde.active_len - margin) - entry.raw_aabb.max_x;
        if x_lo > x_hi_cap {
            continue;
        }
        // Prune search past best X already found
        let x_hi = match best {
            Some((bs, _, _, _)) => x_hi_cap.min(bs + 120.0 - entry.raw_aabb.min_x),
            None => x_hi_cap,
        };
        if x_lo > x_hi {
            continue;
        }

        collect_candidate_ys(
            cde,
            entry.raw_aabb,
            entry.surr_aabb,
            role,
            cur_used + 350.0,
            &mut ys,
        );

        for &ty in &ys {
            if let Some(tx) = leftmost_x_at_y(cde, &entry, ty, x_lo, x_hi) {
                // Corner-snap vertical settle toward nearest sheet wall (locks 95-99% rectangle/corner fits!)
                let wall_target_y = if ty - (margin - entry.raw_aabb.min_y)
                    <= ((w - margin) - entry.raw_aabb.max_y) - ty
                {
                    (ty - 28.0).max(margin - entry.raw_aabb.min_y)
                } else {
                    (ty + 28.0).min((w - margin) - entry.raw_aabb.max_y)
                };
                let settled = cde.slide_to_contact(
                    &entry,
                    Vec2f::new(tx, ty),
                    Vec2f::new(tx, wall_target_y),
                    None,
                    5,
                );
                let left_edge = settled.x + entry.raw_aabb.min_x;
                let right_edge = settled.x + entry.raw_aabb.max_x;
                let bot_edge = settled.y + entry.raw_aabb.min_y;
                let top_edge = settled.y + entry.raw_aabb.max_y;

                // Corridor strips get strong reward for hugging top/bottom 180 mm corridors inside existing `cur_used`!
                let mut score = 0.72 * left_edge + 0.28 * right_edge + 0.004 * bot_edge;
                if role == PieceRole::CorridorStrip
                    && right_edge <= cur_used + 20.0
                    && (top_edge >= w - 185.0 || bot_edge <= 185.0)
                {
                    score -= 220.0;
                } else if role == PieceRole::CavityFiller && right_edge <= cur_used {
                    score -= 150.0;
                }

                if best.is_none_or(|(bs, _, _, _)| score < bs) {
                    best = Some((score, rot_idx, settled.x, settled.y));
                }
            }
        }
    }

    best.map(|(_, rot_idx, tx, ty)| cde.push_rot(spec_idx, set_id, rot_idx, tx, ty))
}

/// Places a pre-validated `SoftCluster` compound motif as a unit if a tight spot exists inside `cde.active_len`.
fn place_soft_cluster_blf(
    cde: &mut CdeLayout<'_>,
    cluster: &SoftCluster,
    set_id: usize,
) -> bool {
    let margin = cde.compiled.sheet_margin;
    let w = cde.compiled.sheet_w;
    let rb = cluster.raw_aabb;
    let x_lo = margin - rb.min_x;
    let x_hi = (cde.active_len - margin) - rb.max_x;
    let lo_y = margin - rb.min_y;
    let hi_y = (w - margin) - rb.max_y;
    if x_lo > x_hi || lo_y > hi_y {
        return false;
    }

    let cluster_fits = |cde: &mut CdeLayout<'_>, ax: f32, ay: f32| -> bool {
        for m in &cluster.members {
            let entry = cde.compiled.pieces[m.spec_idx as usize].rot_bank[m.rot_idx as usize];
            if cde.collides_entry(&entry, ax + m.dx, ay + m.dy, None) {
                return false;
            }
        }
        true
    };

    let mut best: Option<(f32, f32, f32)> = None;
    for lane in 0..=8 {
        let frac = (lane as f32) / 8.0;
        let ay = lo_y + frac * (hi_y - lo_y);
        // Coarse X scan + binary slide to leftmost valid anchor
        let step_x = ((rb.max_x - rb.min_x) * 0.35).clamp(18.0, 95.0);
        let lim_x = best.map(|(bx, _, _)| bx).unwrap_or(x_hi);
        let mut probe_x = x_lo;
        while probe_x <= lim_x {
            if cluster_fits(cde, probe_x, ay) {
                let mut lo = (probe_x - step_x).max(x_lo);
                let mut hi = probe_x;
                if cluster_fits(cde, lo, ay) {
                    hi = lo;
                } else {
                    for _ in 0..7 {
                        let mid = 0.5 * (lo + hi);
                        if cluster_fits(cde, mid, ay) {
                            hi = mid;
                        } else {
                            lo = mid;
                        }
                    }
                }
                if best.is_none_or(|(bx, _, _)| hi < bx) {
                    best = Some((hi, hi, ay));
                }
                break;
            }
            probe_x += step_x;
        }
    }

    if let Some((_, ax, ay)) = best {
        for m in &cluster.members {
            cde.push_rot(m.spec_idx as usize, set_id, m.rot_idx, ax + m.dx, ay + m.dy);
        }
        true
    } else {
        false
    }
}

/// Injects all `CorridorStrip` and `CavityFiller` pieces into residual pockets of an already-packed
/// `MacroSkeleton` layout. Returns `true` if every piece fit strictly inside `cde.active_len`.
pub fn inject_fillers_into_cavities(
    cde: &mut CdeLayout<'_>,
    profile: &SetProfile,
    prep: &PreparedProblem,
    filler_items: &[(usize, usize)], // (spec_idx, set_id)
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> bool {
    let mut ordered = filler_items.to_vec();
    // Place CorridorStrips first (to claim top/bottom corridors), then CavityFillers largest-first
    ordered.sort_by(|&(sa, _), &(sb, _)| {
        let ca = profile.roles[sa] == PieceRole::CorridorStrip;
        let cb = profile.roles[sb] == PieceRole::CorridorStrip;
        cb.cmp(&ca)
            .then_with(|| prep.pieces[sb].area.total_cmp(&prep.pieces[sa].area))
    });

    for &(spec_idx, set_id) in &ordered {
        if cancelled(cancel) || Instant::now() >= deadline {
            return false;
        }
        if place_single_ifp_blf(cde, profile, spec_idx, set_id, 0.0, 8).is_none() {
            return false;
        }
    }
    true
}

/// Packs `n_sets` complete sets (or Macro-only skeleton when `include_fillers == false`) using `kind`
/// ordering and optional `SoftCluster` pre-mating inside `[0, max_strip_len]`.
pub fn pack_sets_blf<'p>(
    compiled: &'p CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    n_sets: usize,
    max_strip_len: f32,
    kind: OrderingKind,
    use_clusters: bool,
    include_fillers: bool,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<CdeLayout<'p>> {
    let expected = n_sets * prep.pieces_per_set;
    let mut cde = CdeLayout::new(compiled, expected, max_strip_len, None);
    let mut tasks: Vec<PackTask> = Vec::with_capacity(expected);
    let mut deferred_fillers: Vec<(usize, usize)> = Vec::new();

    for set_id in 1..=n_sets {
        let mut rem: Vec<usize> = prep.problem.pieces.iter().map(|p| p.quantity).collect();
        for s in 0..prep.pieces.len() {
            if profile.roles[s] != PieceRole::MacroSkeleton {
                if include_fillers {
                    for _ in 0..rem[s] {
                        deferred_fillers.push((s, set_id));
                    }
                }
                rem[s] = 0;
            }
        }

        if use_clusters {
            for (ci, cl) in profile.soft_clusters.iter().enumerate() {
                loop {
                    // Check if `rem` has enough copies for every member of `cl`
                    let mut can_take = true;
                    for m in &cl.members {
                        let need = cl
                            .members
                            .iter()
                            .filter(|x| x.spec_idx == m.spec_idx)
                            .count();
                        if rem[m.spec_idx as usize] < need {
                            can_take = false;
                            break;
                        }
                    }
                    if !can_take {
                        break;
                    }
                    for m in &cl.members {
                        rem[m.spec_idx as usize] -= 1;
                    }
                    tasks.push(PackTask::Cluster {
                        cluster_idx: ci,
                        set_id,
                    });
                }
            }
        }

        for (s, &q) in rem.iter().enumerate() {
            for _ in 0..q {
                tasks.push(PackTask::Single {
                    spec_idx: s,
                    set_id,
                });
            }
        }
    }

    tasks.sort_by(|a, b| {
        let score = |t: &PackTask| -> f64 {
            match *t {
                PackTask::Single { spec_idx, .. } => profile.piece_priority(prep, spec_idx, kind),
                PackTask::Cluster { cluster_idx, .. } => {
                    let cl = &profile.soft_clusters[cluster_idx];
                    let s0 = cl.members[0].spec_idx as usize;
                    if kind == OrderingKind::DominantAnchorFirst && s0 == profile.dominant_spec {
                        cl.total_area * 100.0 + 1e9
                    } else {
                        cl.total_area * 1.15
                    }
                }
            }
        };
        score(b).total_cmp(&score(a))
    });

    let max_rots = if profile.rect_area_share >= 0.60 { 4 } else { 10 };
    for task in tasks {
        if cancelled(cancel) || Instant::now() >= deadline {
            return None;
        }
        match task {
            PackTask::Single { spec_idx, set_id } => {
                place_single_ifp_blf(&mut cde, profile, spec_idx, set_id, 0.0, max_rots)?;
            }
            PackTask::Cluster {
                cluster_idx,
                set_id,
            } => {
                let cl = &profile.soft_clusters[cluster_idx];
                if !place_soft_cluster_blf(&mut cde, cl, set_id) {
                    // Dissolve immediately into single pieces if compound box didn't fit remaining strip
                    for m in &cl.members {
                        place_single_ifp_blf(
                            &mut cde,
                            profile,
                            m.spec_idx as usize,
                            set_id,
                            0.0,
                            max_rots,
                        )?;
                    }
                }
            }
        }
    }

    if include_fillers
        && !deferred_fillers.is_empty()
        && !inject_fillers_into_cavities(
            &mut cde,
            profile,
            prep,
            &deferred_fillers,
            deadline,
            cancel,
        )
    {
        return None;
    }

    Some(cde)
}

/// Evaluates the 4 `OrderingKind` portfolios (with & without Soft-Locked Clusters) and returns the
/// shortest strictly feasible `CdeLayout` for `n_sets`.
pub fn pack_multi_order_best<'p>(
    compiled: &'p CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    n_sets: usize,
    max_strip_len: f32,
    include_fillers: bool,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<CdeLayout<'p>> {
    let mut best: Option<(f32, CdeLayout<'p>)> = None;
    let try_clusters: &[bool] = if profile.soft_clusters.is_empty() {
        &[false]
    } else {
        &[true, false]
    };

    for &use_cl in try_clusters {
        for &kind in &ALL_ORDERINGS {
            if cancelled(cancel) || Instant::now() >= deadline {
                break;
            }
            let cap_len = best
                .as_ref()
                .map(|(bl, _)| (*bl + 15.0).min(max_strip_len))
                .unwrap_or(max_strip_len);
            if let Some(cand) = pack_sets_blf(
                compiled,
                profile,
                prep,
                n_sets,
                cap_len,
                kind,
                use_cl,
                include_fillers,
                deadline,
                cancel,
            ) {
                let ux = cand.used_max_x();
                if best.as_ref().is_none_or(|(bl, _)| ux < *bl) {
                    best = Some((ux, cand));
                }
            }
        }
    }
    best.map(|(_, c)| c)
}

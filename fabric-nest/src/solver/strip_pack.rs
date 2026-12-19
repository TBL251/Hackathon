//! V9 Continuous Exact-Contour Skyline Bottom-Left-Fill & Bidirectional Jostle Strip Packer (`strip_pack.rs`):
//! - Pre-docks curved arcs into nested `ArcStack` macro-bricks (raising bounding-box fill from ~32% to 74%-82%)
//! - Pre-docks chiral left/right garment panels (`PeerPairTemplate`) and 180-deg `SelfPair`s into high-fill bricks
//! - Places bricks in continuous `(x, y)` space via `SpatialIndex` + `EdgeChunk` jumps + exact bisection (no 6 mm bitset)
//! - Runs Bidirectional Left-Right Jostle oscillation + Simulated Annealing / Late-Acceptance over brick sequences

use std::f64::consts::{FRAC_PI_2, PI, TAU};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use rand::rngs::StdRng;
use rand::{Rng, SeedableRng};
use rayon::prelude::*;

use crate::geom::distance::{
    circle_inside_sheet, polygon_circle_dist, polygon_inside_sheet, polygon_polygon_dist,
};
use crate::geom::{RigidTransform, Vec2};
use crate::model::{RotationPolicy, Shape};
use crate::solver::lattice::{detect_curved_arc_chord, LatticeCell};
use crate::solver::{
    build_instance, chunk_pair_clear_dx, instances_violate_gap, layout_used_max_x,
    translate_instance, PlacedInstance, PreparedProblem,
};
use crate::spatial::SpatialIndex;

const SKY_BINS: usize = 150;
const PROF_BINS: usize = 16;

#[derive(Clone, Debug)]
pub(crate) struct BrickOrient {
    pub members: Vec<PlacedInstance>,
    pub w: f64,
    pub h: f64,
    pub left_prof: [f64; PROF_BINS],
    pub right_prof: [f64; PROF_BINS],
}

#[derive(Clone, Debug)]
pub(crate) struct MacroBrick {
    pub orients: Vec<BrickOrient>,
    pub solid_area: f64,
    pub fill: f64,
    pub max_dim: f64,
    pub min_w: f64,
    pub is_small: bool,
}

#[inline]
fn angle_allowed_sp(prep: &PreparedProblem, theta: f64) -> bool {
    match &prep.problem.constraints.rotation {
        RotationPolicy::Continuous => true,
        RotationPolicy::AllowedAnglesRad(angs) => angs.iter().any(|&a| {
            let d = (a - theta).abs().rem_euclid(TAU);
            d <= 1e-3 || (TAU - d) <= 1e-3
        }),
    }
}

#[inline]
fn inside_sheet_len(
    inst: &PlacedInstance,
    prep: &PreparedProblem,
    max_len: f64,
    margin: f64,
    safe_gap: f64,
) -> bool {
    let w = prep.problem.width;
    let ok = match &prep.problem.pieces[inst.spec_idx].shape {
        Shape::Polygon { .. } => {
            inst.aabb.min_x >= margin
                && inst.aabb.min_y >= margin
                && inst.aabb.max_x <= max_len - margin
                && inst.aabb.max_y <= w - margin
                && polygon_inside_sheet(&inst.world_poly, max_len, w, -margin)
        }
        Shape::Circle { radius } => {
            circle_inside_sheet(inst.world_center, *radius, max_len, w, -margin)
        }
    };
    if !ok {
        return false;
    }
    for dz in &prep.problem.constraints.defect_zones {
        let d = match &prep.problem.pieces[inst.spec_idx].shape {
            Shape::Polygon { .. } => polygon_polygon_dist(&inst.world_poly, dz),
            Shape::Circle { radius } => polygon_circle_dist(dz, inst.world_center, *radius),
        };
        if d < safe_gap {
            return false;
        }
    }
    true
}

#[inline]
fn chunk_pair_clear_neg_dx(cand: &PlacedInstance, obs: &PlacedInstance, min_gap: f64) -> f64 {
    let nc = cand.num_chunks as usize;
    let no = obs.num_chunks as usize;
    if nc > 0 && no > 0 {
        let mut req_dx = 0.0_f64;
        for co in &obs.edge_chunks[..no] {
            let oy0 = co.aabb.min_y - min_gap;
            let oy1 = co.aabb.max_y + min_gap;
            for cc in &cand.edge_chunks[..nc] {
                if cc.aabb.max_y < oy0 || cc.aabb.min_y > oy1 {
                    continue;
                }
                if cc.aabb.max_x + min_gap >= co.aabb.min_x
                    && cc.aabb.min_x <= co.aabb.max_x + min_gap
                {
                    let dx = cc.aabb.max_x - co.aabb.min_x + min_gap;
                    if dx > req_dx {
                        req_dx = dx;
                    }
                }
            }
        }
        if req_dx > 0.0 {
            return req_dx.max(0.25);
        }
    }
    (cand.aabb.max_x - obs.aabb.min_x + min_gap).max(0.25)
}

fn make_brick_orient(mut members: Vec<PlacedInstance>, sheet_w: f64, margin: f64) -> Option<BrickOrient> {
    if members.is_empty() {
        return None;
    }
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
    let w = (max_x - min_x).max(1e-3);
    let h = (max_y - min_y).max(1e-3);
    if h + 2.0 * margin > sheet_w {
        return None;
    }
    let shift = Vec2::new(-min_x, -min_y);
    for m in &mut members {
        *m = translate_instance(m, 0, shift);
    }

    let mut left_prof = [w; PROF_BINS];
    let mut right_prof = [0.0_f64; PROF_BINS];
    for m in &members {
        let nc = m.num_chunks as usize;
        if nc > 0 {
            for ch in &m.edge_chunks[..nc] {
                let b0 = (((ch.aabb.min_y / h) * (PROF_BINS as f64)).floor() as isize)
                    .clamp(0, PROF_BINS as isize - 1) as usize;
                let b1 = (((ch.aabb.max_y / h) * (PROF_BINS as f64)).floor() as isize)
                    .clamp(0, PROF_BINS as isize - 1) as usize;
                for b in b0..=b1 {
                    left_prof[b] = left_prof[b].min(ch.aabb.min_x);
                    right_prof[b] = right_prof[b].max(ch.aabb.max_x);
                }
            }
        } else {
            let b0 = (((m.aabb.min_y / h) * (PROF_BINS as f64)).floor() as isize)
                .clamp(0, PROF_BINS as isize - 1) as usize;
            let b1 = (((m.aabb.max_y / h) * (PROF_BINS as f64)).floor() as isize)
                .clamp(0, PROF_BINS as isize - 1) as usize;
            for b in b0..=b1 {
                left_prof[b] = left_prof[b].min(m.aabb.min_x);
                right_prof[b] = right_prof[b].max(m.aabb.max_x);
            }
        }
    }
    for b in 0..PROF_BINS {
        if left_prof[b] > right_prof[b] {
            left_prof[b] = 0.0;
            right_prof[b] = w;
        }
    }

    Some(BrickOrient {
        members,
        w,
        h,
        left_prof,
        right_prof,
    })
}

/// Rigidly rotates an entire multi-piece cluster around the origin by `rot_rad` (pure `SO(2)` rotation,
/// never mirroring) and normalizes it into a `BrickOrient` if every member angle is permitted and fits `W`.
fn rotate_cluster_orient(
    prep: &PreparedProblem,
    base_members: &[PlacedInstance],
    rot_rad: f64,
    sheet_w: f64,
    margin: f64,
) -> Option<BrickOrient> {
    let (s, c) = rot_rad.sin_cos();
    let mut rotated = Vec::with_capacity(base_members.len());
    for m in base_members {
        let new_theta = (m.tf.theta + rot_rad).rem_euclid(TAU);
        if !angle_allowed_sp(prep, new_theta) {
            return None;
        }
        let piv = prep.pieces[m.spec_idx].pivot;
        let world_piv = m.tf.apply(piv);
        let rot_piv = Vec2::new(c * world_piv.x - s * world_piv.y, s * world_piv.x + c * world_piv.y);
        let ntf = RigidTransform::around_pivot(new_theta, piv, rot_piv);
        rotated.push(build_instance(prep, m.spec_idx, 0, ntf));
    }
    make_brick_orient(rotated, sheet_w, margin)
}

thread_local! {
    static CLASSIC_BRICKS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// RAII guard that switches brick finalization / placement on the current thread to the V9 (`64be715`) rules
/// while a classic lattice variant runs `pack_remainders_skyline`.
struct ClassicBrickGuard {
    prev: bool,
}

impl ClassicBrickGuard {
    fn set(on: bool) -> Self {
        let prev = CLASSIC_BRICKS.with(|c| c.replace(on));
        Self { prev }
    }
}

impl Drop for ClassicBrickGuard {
    fn drop(&mut self) {
        let prev = self.prev;
        CLASSIC_BRICKS.with(|c| c.set(prev));
    }
}

#[inline]
fn classic_bricks_active() -> bool {
    CLASSIC_BRICKS.with(|c| c.get())
}

fn finalize_macro_brick(prep: &PreparedProblem, mut orients: Vec<BrickOrient>) -> Option<MacroBrick> {
    if orients.is_empty() {
        return None;
    }
    let solid_area: f64 = orients[0]
        .members
        .iter()
        .map(|m| prep.pieces[m.spec_idx].area)
        .sum();
    // Deduplicate identical bounding dimensions & member angles (and 180-deg duplicates of solid rectangles)
    let mut uniq: Vec<BrickOrient> = Vec::with_capacity(orients.len());
    for o in orients.drain(..) {
        let is_rect = solid_area / (o.w * o.h).max(1.0) >= 0.96;
        let dup = uniq.iter().any(|u| {
            let same_box = (u.w - o.w).abs() < 0.6 && (u.h - o.h).abs() < 0.6;
            if !same_box {
                return false;
            }
            if is_rect {
                return true;
            }
            let dth = (u.members[0].tf.theta - o.members[0].tf.theta)
                .abs()
                .rem_euclid(TAU);
            dth < 0.02 || (TAU - dth) < 0.02
        });
        if !dup {
            uniq.push(o);
        }
    }
    let best_box = uniq
        .iter()
        .map(|o| (o.w * o.h).max(1.0))
        .fold(f64::INFINITY, f64::min);
    let max_dim = uniq
        .iter()
        .map(|o| o.w.max(o.h))
        .fold(0.0_f64, f64::max);
    let min_w = uniq
        .iter()
        .map(|o| o.w)
        .fold(f64::INFINITY, f64::min);
    let small_thresh = if classic_bricks_active() {
        9_000.0
    } else {
        (prep.problem.set_area() * 0.02).clamp(1500.0, 9500.0)
    };
    let is_small = solid_area < small_thresh && uniq[0].members.len() == 1;
    Some(MacroBrick {
        orients: uniq,
        solid_area,
        fill: (solid_area / best_box).min(1.0),
        max_dim,
        min_w,
        is_small,
    })
}

/// Builds a nested `m`-piece curved-arc `MacroBrick` (`(((((((` spoon stack rotated to its tightest MBR),
/// lifting curved collar/waistband bounding-box fill from ~32% to 72%-82%.
pub(crate) fn build_arc_stack_brick(
    prep: &PreparedProblem,
    spec_idx: usize,
    count: usize,
    safe_gap: f64,
) -> Option<MacroBrick> {
    if count < 2 {
        return None;
    }
    let chord_ang = detect_curved_arc_chord(prep, spec_idx)?;
    let pp = &prep.pieces[spec_idx];
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);

    let base_th = (FRAC_PI_2 - chord_ang).rem_euclid(TAU);
    if !angle_allowed_sp(prep, base_th) {
        return None;
    }
    let p0 = build_instance(
        prep,
        spec_idx,
        0,
        RigidTransform::around_pivot(base_th, pp.pivot, Vec2::ZERO),
    );
    let w0 = p0.aabb.width().max(1.0);
    let mut hi = w0 + safe_gap + 0.5;
    if instances_violate_gap(
        &p0,
        &translate_instance(&p0, 0, Vec2::new(hi, 0.0)),
        prep,
        safe_gap,
    ) {
        return None;
    }
    // Monotone coarse step down from `hi` toward `1.0` so concave arcs never tunnel past outer arc
    let mut last_good = hi;
    let mut first_bad = None;
    for k in 1..=20 {
        let t = hi - (hi - 1.0) * (k as f64 / 20.0);
        let p_shift = translate_instance(&p0, 0, Vec2::new(t, 0.0));
        if instances_violate_gap(&p0, &p_shift, prep, safe_gap) {
            first_bad = Some(t);
            break;
        }
        last_good = t;
    }
    if let Some(mut bad) = first_bad {
        let mut good = last_good;
        for _ in 0..13 {
            let mid = 0.5 * (bad + good);
            let p_shift = translate_instance(&p0, 0, Vec2::new(mid, 0.0));
            if instances_violate_gap(&p0, &p_shift, prep, safe_gap) {
                bad = mid;
            } else {
                good = mid;
            }
        }
        hi = good;
    } else {
        hi = last_good;
    }
    let dx_step = hi + 0.02;

    let mut stack = Vec::with_capacity(count);
    for i in 0..count {
        let cand = translate_instance(&p0, 0, Vec2::new((i as f64) * dx_step, 0.0));
        for prev in &stack {
            if instances_violate_gap(prev, &cand, prep, safe_gap) {
                return None;
            }
        }
        stack.push(cand);
    }

    let mut orients = Vec::with_capacity(6);
    if continuous {
        // Find minimum-area bounding box rotation of the entire `count`-arc spoon stack (10-deg coarse + 1.25-deg fine)
        let mut best_ang = 0.0_f64;
        let mut best_area = f64::INFINITY;
        for step in 0..18 {
            let ang = PI * (step as f64 / 18.0);
            if let Some(o) = rotate_cluster_orient(prep, &stack, ang, sheet_w * 4.0, margin) {
                let area = o.w * o.h;
                if area < best_area {
                    best_area = area;
                    best_ang = ang;
                }
            }
        }
        let coarse_best = best_ang;
        for fine in -4..=4isize {
            if fine == 0 {
                continue;
            }
            let ang = (coarse_best + (fine as f64) * 1.25_f64.to_radians()).rem_euclid(PI);
            if let Some(o) = rotate_cluster_orient(prep, &stack, ang, sheet_w * 4.0, margin) {
                let area = o.w * o.h;
                if area < best_area {
                    best_area = area;
                    best_ang = ang;
                }
            }
        }
        for k in 0..4 {
            let ang = best_ang + (k as f64) * FRAC_PI_2;
            if let Some(o) = rotate_cluster_orient(prep, &stack, ang, sheet_w, margin) {
                orients.push(o);
            }
        }
    }
    for k in 0..4 {
        let ang = (k as f64) * FRAC_PI_2;
        if let Some(o) = rotate_cluster_orient(prep, &stack, ang, sheet_w, margin) {
            orients.push(o);
        }
    }
    finalize_macro_brick(prep, orients)
}

fn build_peer_pair_brick(
    prep: &PreparedProblem,
    pair_idx: usize,
    rem: &mut [usize],
    allow_guest: bool,
    safe_gap: f64,
) -> Option<(MacroBrick, Option<usize>)> {
    let pp = &prep.peer_pairs[pair_idx];
    let pa = &prep.pieces[pp.spec_a];
    let pb = &prep.pieces[pp.spec_b];
    let ia = build_instance(
        prep,
        pp.spec_a,
        0,
        RigidTransform::around_pivot(pp.theta_a, pa.pivot, Vec2::ZERO),
    );
    let ib = build_instance(
        prep,
        pp.spec_b,
        0,
        RigidTransform::around_pivot(pp.theta_b, pb.pivot, pp.offset_b),
    );
    if instances_violate_gap(&ia, &ib, prep, safe_gap) {
        return None;
    }
    let mut base = vec![ia, ib];
    let mut embedded_guest: Option<usize> = None;

    // Try embedding one small unconsumed guest strictly inside the `(A + B)` hollow bounding-box cavity
    // with zero bounding-box expansion (`Russian-Doll` chiral triad).
    if allow_guest && pp.combined_fill < 0.92 {
        let comb = base[0].aabb.union(base[1].aabb);
        let max_g_area = 0.28 * (pa.area + pb.area);
        let mut guest_specs: Vec<usize> = (0..prep.pieces.len())
            .filter(|&g| {
                g != pp.spec_a
                    && g != pp.spec_b
                    && rem[g] > 0
                    && prep.pieces[g].area <= max_g_area
            })
            .collect();
        guest_specs.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));

        'guest_search: for gs in guest_specs {
            let gp = &prep.pieces[gs];
            let mut g_angs = Vec::with_capacity(4);
            if let Some(&a0) = gp.candidate_angles.first() {
                g_angs.push(a0);
                if matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous) {
                    g_angs.push((a0 + FRAC_PI_2).rem_euclid(TAU));
                }
            }
            for &g_th in &g_angs {
                let proto = build_instance(
                    prep,
                    gs,
                    0,
                    RigidTransform::around_pivot(g_th, gp.pivot, Vec2::ZERO),
                );
                let gw = proto.aabb.width();
                let gh = proto.aabb.height();
                if gw + 2.0 > comb.width() || gh + 2.0 > comb.height() {
                    continue;
                }
                let x_lo = comb.min_x + 1.0 - proto.aabb.min_x;
                let x_hi = comb.max_x - 1.0 - proto.aabb.max_x;
                let y_lo = comb.min_y + 1.0 - proto.aabb.min_y;
                let y_hi = comb.max_y - 1.0 - proto.aabb.max_y;
                if x_hi < x_lo || y_hi < y_lo {
                    continue;
                }
                for ix in 0..=8usize {
                    let dx = x_lo + (ix as f64 / 8.0) * (x_hi - x_lo);
                    for iy in 0..=15usize {
                        let dy = y_lo + (iy as f64 / 15.0) * (y_hi - y_lo);
                        let cand = translate_instance(&proto, 0, Vec2::new(dx, dy));
                        if !instances_violate_gap(&base[0], &cand, prep, safe_gap)
                            && !instances_violate_gap(&base[1], &cand, prep, safe_gap)
                        {
                            base.push(cand);
                            embedded_guest = Some(gs);
                            break 'guest_search;
                        }
                    }
                }
            }
        }
    }

    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let mut orients = Vec::with_capacity(4);
    for k in 0..4 {
        if let Some(o) = rotate_cluster_orient(prep, &base, (k as f64) * FRAC_PI_2, sheet_w, margin)
        {
            orients.push(o);
        }
    }
    finalize_macro_brick(prep, orients).map(|b| (b, embedded_guest))
}

fn build_self_pair_brick(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    spec_idx: usize,
    rem: &mut [usize],
    allow_co_guest: bool,
    safe_gap: f64,
) -> Option<MacroBrick> {
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let mut base_members: Option<Vec<PlacedInstance>> = None;
    let mut best_fill = 0.0_f64;
    let mut chosen_guest: Option<usize> = None;

    if spec_idx < cells.len() {
        for c in cells[spec_idx].iter().take(6) {
            if c.members.len() == 2
                && c.members[0].spec_idx == spec_idx
                && c.members[1].spec_idx == spec_idx
                && !instances_violate_gap(&c.members[0], &c.members[1], prep, safe_gap)
            {
                let mut m = c.members.clone();
                let mut cand_guest: Option<usize> = None;
                if allow_co_guest {
                    for slot in &c.co_guests {
                        let gs = slot.guest_spec;
                        if gs != spec_idx && rem[gs] > 0 {
                            if let Some(gp) = slot.guest_protos.first() {
                                if gp.aabb.min_x >= -2.0
                                    && gp.aabb.min_y >= -2.0
                                    && gp.aabb.max_x <= c.comb_w + 2.0
                                    && gp.aabb.max_y <= c.comb_h + 2.0
                                    && m.iter().all(|h| !instances_violate_gap(h, gp, prep, safe_gap))
                                {
                                    m.push(gp.clone());
                                    cand_guest = Some(gs);
                                    break;
                                }
                            }
                        }
                    }
                }
                let box_a = m.iter().fold(m[0].aabb, |acc, x| acc.union(x.aabb));
                let solid: f64 = m.iter().map(|x| prep.pieces[x.spec_idx].area).sum();
                let fill = solid / (box_a.width() * box_a.height()).max(1.0)
                    + if cand_guest.is_some() { 0.02 } else { 0.0 };
                if fill > best_fill {
                    best_fill = fill;
                    base_members = Some(m);
                    chosen_guest = cand_guest;
                }
                if allow_co_guest && cand_guest.is_some() {
                    break;
                }
            }
        }
    }

    // Always evaluate `pp.self_pair` alongside periodic 2-member cells because `pp.self_pair`
    // directly minimizes isolated 2-piece bounding-box area (`0.82..0.89` fill vs staggered periodic cells)!
    if let Some(sp) = &prep.pieces[spec_idx].self_pair {
        let piv = prep.pieces[spec_idx].pivot;
        let ia = build_instance(
            prep,
            spec_idx,
            0,
            RigidTransform::around_pivot(sp.base_theta, piv, Vec2::ZERO),
        );
        let ib = build_instance(
            prep,
            spec_idx,
            0,
            RigidTransform::around_pivot(sp.partner_theta, piv, sp.rel_offset),
        );
        if !instances_violate_gap(&ia, &ib, prep, safe_gap) {
            let box_sp = ia.aabb.union(ib.aabb);
            let sp_fill = (2.0 * prep.pieces[spec_idx].area)
                / (box_sp.width() * box_sp.height()).max(1.0);
            if sp_fill > best_fill {
                best_fill = sp_fill;
                base_members = Some(vec![ia, ib]);
                chosen_guest = None;
            }
        }
    }
    let _ = best_fill;

    let base = base_members?;
    let mut orients = Vec::with_capacity(4);
    for k in 0..4 {
        if let Some(o) = rotate_cluster_orient(prep, &base, (k as f64) * FRAC_PI_2, sheet_w, margin)
        {
            orients.push(o);
        }
    }
    let brick = finalize_macro_brick(prep, orients)?;
    if let Some(gs) = chosen_guest {
        rem[gs] = rem[gs].saturating_sub(1);
    }
    Some(brick)
}

fn build_singleton_brick(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    spec_idx: usize,
) -> Option<MacroBrick> {
    let pp = &prep.pieces[spec_idx];
    let sheet_w = prep.problem.width;
    let sheet_l = prep.problem.length;
    let margin = 1e-4;
    let continuous = matches!(prep.problem.constraints.rotation, RotationPolicy::Continuous);
    let is_circle = matches!(prep.problem.pieces[spec_idx].shape, Shape::Circle { .. });

    let mut angles: Vec<f64> = Vec::with_capacity(10);
    let push_a = |list: &mut Vec<f64>, a: f64| {
        let t = a.rem_euclid(TAU);
        if angle_allowed_sp(prep, t)
            && !list.iter().any(|&b| {
                let d = (b - t).abs().rem_euclid(TAU);
                d < 0.018 || (TAU - d) < 0.018
            })
        {
            list.push(t);
        }
    };

    if is_circle {
        push_a(&mut angles, 0.0);
    } else {
        // Always include all 4 orthogonal MBR angles `(a0, a0+PI, a0+PI/2, a0+3*PI/2)` first so consecutive
        // singletons in a column can alternate `0°` and `180°` and slide deep into concave sleeve/crotch valleys!
        if let Some(&a0) = pp.candidate_angles.first() {
            push_a(&mut angles, a0);
            if continuous {
                push_a(&mut angles, a0 + PI);
                push_a(&mut angles, a0 + FRAC_PI_2);
                push_a(&mut angles, a0 + PI + FRAC_PI_2);
            }
        }
        for &a in pp.candidate_angles.iter().take(6) {
            push_a(&mut angles, a);
            if continuous && angles.len() < 8 {
                push_a(&mut angles, a + PI);
            }
        }
        if spec_idx < cells.len() {
            for c in cells[spec_idx].iter().take(4) {
                for m in &c.members {
                    if m.spec_idx == spec_idx {
                        push_a(&mut angles, m.tf.theta);
                        if continuous {
                            push_a(&mut angles, m.tf.theta + PI);
                            push_a(&mut angles, m.tf.theta + FRAC_PI_2);
                        }
                    }
                }
            }
        }
        if let Some(sp) = &pp.self_pair {
            push_a(&mut angles, sp.base_theta);
            push_a(&mut angles, sp.partner_theta);
            if continuous {
                push_a(&mut angles, sp.base_theta + FRAC_PI_2);
                push_a(&mut angles, sp.partner_theta + FRAC_PI_2);
            }
        }
        angles.truncate(8);
    }

    let mut orients = Vec::with_capacity(angles.len());
    for th in angles {
        let inst = build_instance(
            prep,
            spec_idx,
            0,
            RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
        );
        if inst.aabb.width() + 2.0 * margin <= sheet_l * 1.25 {
            if let Some(o) = make_brick_orient(vec![inst], sheet_w, margin) {
                orients.push(o);
            }
        }
    }
    finalize_macro_brick(prep, orients)
}

/// W2 Heterogeneous Full-Height Column Superblock merger (`mode == 3`):
/// Combines 2 or 3 compatible-width upright bricks (`h_1 + h_2 [+ h_3] ≈ 0.90..1.00 * W`) with exact `-y`
/// contour contact so tall `> W/3` panels pair with `< W/3` panels instead of leaving 30% dead roof.
fn merge_full_height_supercolumns(
    prep: &PreparedProblem,
    bricks: Vec<MacroBrick>,
    safe_gap: f64,
) -> Vec<MacroBrick> {
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let mut cand_upright: Vec<(usize, usize, f64, f64)> = Vec::new();
    for (bi, b) in bricks.iter().enumerate() {
        if b.is_small {
            continue;
        }
        let mut best_oi: Option<(f64, usize, f64, f64)> = None;
        for (oi, o) in b.orients.iter().enumerate() {
            if o.h >= sheet_w * 0.20 && o.h <= sheet_w * 0.76 && o.h >= o.w * 0.70 {
                let eff = b.solid_area / (o.w * o.h).max(1.0);
                if best_oi.is_none_or(|(be, _, _, _)| eff > be) {
                    best_oi = Some((eff, oi, o.w, o.h));
                }
            }
        }
        if let Some((_, oi, w, h)) = best_oi {
            cand_upright.push((bi, oi, w, h));
        }
    }
    if cand_upright.len() < 2 {
        return bricks;
    }
    cand_upright.sort_by(|a, b| b.3.total_cmp(&a.3));

    let dock_stack = |indices: &[(usize, usize, f64, f64)]| -> Option<MacroBrick> {
        let first_o = &bricks[indices[0].0].orients[indices[0].1];
        let mut acc: Vec<PlacedInstance> = first_o.members.clone();
        let mut col_w = first_o.w;
        let mut col_top = first_o.h;
        for &(bi, oi, tw, th) in &indices[1..] {
            let tier = &bricks[bi].orients[oi];
            let base_dx = 0.5 * (col_w - tw);
            let mut best_pos: Option<(f64, Vec2)> = None;
            for &tweak_x in &[0.0_f64, -10.0, 10.0] {
                let dx = (base_dx + tweak_x).max(-24.0);
                let hi_y = col_top + safe_gap + 0.4;
                if hi_y + th > sheet_w + 32.0 {
                    continue;
                }
                let violates_at = |dy: f64| -> bool {
                    let d = Vec2::new(dx, dy);
                    tier.members.iter().any(|tm| {
                        let shifted = translate_instance(tm, 0, d);
                        acc.iter()
                            .any(|am| instances_violate_gap(am, &shifted, prep, safe_gap))
                    })
                };
                if violates_at(hi_y) {
                    continue;
                }
                let mut good = hi_y;
                let mut bad = (col_top - 0.38 * th).max(0.0);
                if !violates_at(bad) {
                    good = bad;
                } else {
                    for _ in 0..9 {
                        let mid = 0.5 * (bad + good);
                        if violates_at(mid) {
                            bad = mid;
                        } else {
                            good = mid;
                        }
                    }
                }
                let cand_top = col_top.max(good + th);
                let cand_min_x = 0.0_f64.min(dx);
                let cand_max_x = col_w.max(dx + tw);
                let box_a = (cand_max_x - cand_min_x) * cand_top;
                if cand_top + 2.0 * margin <= sheet_w
                    && best_pos.is_none_or(|(ba, _)| box_a < ba)
                {
                    best_pos = Some((box_a, Vec2::new(dx, good)));
                }
            }
            let (_, win_d) = best_pos?;
            for tm in &tier.members {
                acc.push(translate_instance(tm, 0, win_d));
            }
            let min_x = acc.iter().map(|m| m.aabb.min_x).fold(f64::INFINITY, f64::min);
            let max_x = acc.iter().map(|m| m.aabb.max_x).fold(f64::NEG_INFINITY, f64::max);
            col_top = acc.iter().map(|m| m.aabb.max_y).fold(0.0_f64, f64::max)
                - acc.iter().map(|m| m.aabb.min_y).fold(0.0_f64, f64::min);
            col_w = (max_x - min_x).max(1.0);
        }
        if col_top < sheet_w * 0.87 {
            return None;
        }
        let mut orients = Vec::with_capacity(2);
        if let Some(o0) = make_brick_orient(acc.clone(), sheet_w, margin) {
            orients.push(o0);
        }
        if let Some(o_pi) = rotate_cluster_orient(prep, &acc, PI, sheet_w, margin) {
            orients.push(o_pi);
        }
        finalize_macro_brick(prep, orients)
    };

    let max_w_diff = (sheet_w * 0.065).clamp(55.0, 115.0);
    let mut used = vec![false; bricks.len()];
    let mut out: Vec<MacroBrick> = Vec::with_capacity(bricks.len());

    for a in 0..cand_upright.len() {
        let ia = cand_upright[a];
        if used[ia.0] {
            continue;
        }
        let mut best_group: Option<(f64, Vec<usize>, MacroBrick)> = None;

        // Try 2-tier and 3-tier full-height column combinations
        for b in (a + 1)..cand_upright.len() {
            let ib = cand_upright[b];
            if used[ib.0] || (ia.2 - ib.2).abs() > max_w_diff {
                continue;
            }
            let h2 = ia.3 + ib.3;
            if h2 >= sheet_w * 0.88 && h2 <= sheet_w * 1.07 {
                if let Some(mb) = dock_stack(&[ia, ib]) {
                    let sc = mb.fill + 0.25 * (mb.orients[0].h / sheet_w);
                    if best_group.as_ref().is_none_or(|(bs, _, _)| sc > *bs) {
                        best_group = Some((sc, vec![ia.0, ib.0], mb));
                    }
                }
            }
            if h2 < sheet_w * 0.82 {
                for item_c in cand_upright.iter().skip(b + 1) {
                    let ic = *item_c;
                    if used[ic.0]
                        || (ia.2 - ic.2).abs() > max_w_diff
                        || (ib.2 - ic.2).abs() > max_w_diff
                    {
                        continue;
                    }
                    let h3 = h2 + ic.3;
                    if h3 >= sheet_w * 0.89 && h3 <= sheet_w * 1.09 {
                        if let Some(mb) = dock_stack(&[ia, ib, ic]) {
                            let sc = mb.fill + 0.28 * (mb.orients[0].h / sheet_w);
                            if best_group.as_ref().is_none_or(|(bs, _, _)| sc > *bs) {
                                best_group = Some((sc, vec![ia.0, ib.0, ic.0], mb));
                            }
                            break;
                        }
                    }
                }
            }
            if best_group.as_ref().is_some_and(|(bs, _, _)| *bs >= 1.02) {
                break;
            }
        }

        if let Some((_, members_bi, super_mb)) = best_group {
            for bi in members_bi {
                used[bi] = true;
            }
            out.push(super_mb);
        }
    }

    for (bi, b) in bricks.into_iter().enumerate() {
        if !used[bi] {
            out.push(b);
        }
    }
    out
}

/// Decomposes a per-spec demand vector `demand[0..M]` into high-density `MacroBrick`s:
/// - `mode == 0`: `ArcStack` -> Chiral `PeerPair` -> `180° SelfPair` (+ oval guest) -> `Single`
/// - `mode == 1`: `ArcStack` -> `180° SelfPair` -> Chiral `PeerPair` on odd remainders -> `Single`
/// - `mode == 2`: `ArcStack` -> Pure `Single`s (maximum fine-grained pocket flexibility)
/// - `mode == 3`: `ArcStack` -> `PeerPair` + `SelfPair` -> W2 Full-Height `SuperColumn` 2/3-tier blocks
pub(crate) fn decompose_demand_into_bricks(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    demand: &[usize],
    mode: usize,
    safe_gap: f64,
) -> Vec<MacroBrick> {
    let base_mode = if mode == 3 { 0 } else { mode % 3 };
    let mut rem = demand.to_vec();
    let mut bricks: Vec<MacroBrick> = Vec::new();
    let singleton_cache: Vec<Option<MacroBrick>> = (0..prep.pieces.len())
        .map(|s| {
            if rem[s] > 0 {
                build_singleton_brick(prep, cells, s)
            } else {
                None
            }
        })
        .collect();

    // 1. Bundle curved collars/waistbands (`fill < 0.45`) into compact nested spoon stacks (`3..=6` arcs)
    for s in 0..prep.pieces.len() {
        while rem[s] >= 3 {
            let chunk = if rem[s] >= 10 {
                6
            } else if rem[s] >= 8 {
                4
            } else {
                rem[s].min(6)
            };
            if let Some(arc_b) = build_arc_stack_brick(prep, s, chunk, safe_gap) {
                bricks.push(arc_b);
                rem[s] -= chunk;
            } else {
                break;
            }
        }
    }

    let sheet_w = prep.problem.width;
    let fits_tier_height = |mb: &MacroBrick| -> bool {
        mode != 3
            || mb
                .orients
                .iter()
                .any(|o| o.h >= sheet_w * 0.20 && o.h <= sheet_w * 0.49 && o.h >= o.w * 0.70)
    };

    if base_mode == 0 {
        // Chiral PeerPair first (`piece1 + piece13`, left/right garment mates + optional Russian-Doll pocket guest!)
        for pidx in 0..prep.peer_pairs.len() {
            let sa = prep.peer_pairs[pidx].spec_a;
            let sb = prep.peer_pairs[pidx].spec_b;
            while rem[sa] > 0 && rem[sb] > 0 {
                let pairs_avail = rem[sa].min(rem[sb]);
                if let Some((pb, guest_opt)) = build_peer_pair_brick(prep, pidx, &mut rem, true, safe_gap) {
                    if !fits_tier_height(&pb) {
                        break;
                    }
                    let batch = match guest_opt {
                        Some(gs) => pairs_avail.min(rem[gs]).max(1),
                        None => pairs_avail,
                    };
                    let actual = if let Some(gs) = guest_opt {
                        batch.min(rem[gs])
                    } else {
                        batch
                    };
                    if actual == 0 {
                        break;
                    }
                    for _ in 0..actual {
                        bricks.push(pb.clone());
                    }
                    rem[sa] -= actual;
                    rem[sb] -= actual;
                    if let Some(gs) = guest_opt {
                        rem[gs] -= actual;
                    } else {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
    }

    if base_mode != 2 {
        // 180-deg SelfPair bricks (+ optional zero-period oval CoTileSlot guest)
        let mut order: Vec<usize> = (0..prep.pieces.len()).filter(|&s| rem[s] >= 2).collect();
        order.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));
        for s in order {
            while rem[s] >= 2 {
                let rem_snap = rem.clone();
                if let Some(sb) = build_self_pair_brick(prep, cells, s, &mut rem, true, safe_gap) {
                    if !fits_tier_height(&sb) {
                        rem = rem_snap;
                        break;
                    }
                    rem[s] -= 2;
                    bricks.push(sb);
                } else {
                    break;
                }
            }
        }
    }

    if base_mode == 1 {
        // Pair up odd `1` remainders across distinct chiral/complementary panels!
        for pidx in 0..prep.peer_pairs.len() {
            let sa = prep.peer_pairs[pidx].spec_a;
            let sb = prep.peer_pairs[pidx].spec_b;
            while rem[sa] > 0 && rem[sb] > 0 {
                if let Some((pb, guest_opt)) = build_peer_pair_brick(prep, pidx, &mut rem, true, safe_gap) {
                    if let Some(gs) = guest_opt {
                        if rem[gs] == 0 {
                            break;
                        }
                        rem[gs] -= 1;
                    }
                    bricks.push(pb);
                    rem[sa] -= 1;
                    rem[sb] -= 1;
                } else {
                    break;
                }
            }
        }
    }

    // Remaining singletons
    for s in 0..prep.pieces.len() {
        if rem[s] > 0 {
            if let Some(ref sb) = singleton_cache[s] {
                for _ in 0..rem[s] {
                    bricks.push(sb.clone());
                }
            }
        }
    }

    if mode == 3 {
        merge_full_height_supercolumns(prep, bricks, safe_gap)
    } else {
        bricks
    }
}

fn update_skyline_left(skyline_x: &mut [f64; SKY_BINS], inst: &PlacedInstance, sheet_w: f64) {
    let bin_h = (sheet_w / (SKY_BINS as f64)).max(1.0);
    let nc = inst.num_chunks as usize;
    if nc > 0 {
        for ch in &inst.edge_chunks[..nc] {
            let b0 = ((ch.aabb.min_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                as usize;
            let b1 = ((ch.aabb.max_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                as usize;
            for slot in &mut skyline_x[b0..=b1] {
                if ch.aabb.max_x > *slot {
                    *slot = ch.aabb.max_x;
                }
            }
        }
    } else {
        let b0 = ((inst.aabb.min_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
            as usize;
        let b1 = ((inst.aabb.max_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
            as usize;
        for slot in &mut skyline_x[b0..=b1] {
            if inst.aabb.max_x > *slot {
                *slot = inst.aabb.max_x;
            }
        }
    }
}

fn update_skyline_right(skyline_x: &mut [f64; SKY_BINS], inst: &PlacedInstance, sheet_w: f64) {
    let bin_h = (sheet_w / (SKY_BINS as f64)).max(1.0);
    let nc = inst.num_chunks as usize;
    if nc > 0 {
        for ch in &inst.edge_chunks[..nc] {
            let b0 = ((ch.aabb.min_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                as usize;
            let b1 = ((ch.aabb.max_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                as usize;
            for slot in &mut skyline_x[b0..=b1] {
                if ch.aabb.min_x < *slot {
                    *slot = ch.aabb.min_x;
                }
            }
        }
    } else {
        let b0 = ((inst.aabb.min_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
            as usize;
        let b1 = ((inst.aabb.max_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
            as usize;
        for slot in &mut skyline_x[b0..=b1] {
            if inst.aabb.min_x < *slot {
                *slot = inst.aabb.min_x;
            }
        }
    }
}

fn collect_skyline_y_anchors(
    skyline_x: &[f64; SKY_BINS],
    bh: f64,
    sheet_w: f64,
    margin: f64,
    safe_gap: f64,
    flip_y: bool,
    is_small: bool,
    out_ys: &mut Vec<f64>,
) {
    out_ys.clear();
    let max_y = (sheet_w - margin - bh).max(margin);
    let dedup = if is_small { 1.8 } else { 3.5 };
    let push_y = |list: &mut Vec<f64>, y: f64| {
        if y >= margin - 1e-6
            && y <= max_y + 1e-6
            && !list.iter().any(|&e| (e - y).abs() < dedup)
        {
            list.push(y.clamp(margin, max_y));
        }
    };

    if flip_y {
        push_y(out_ys, max_y);
        push_y(out_ys, margin);
    } else {
        push_y(out_ys, margin);
        push_y(out_ys, max_y);
    }

    let bin_h = sheet_w / (SKY_BINS as f64);
    for b in 1..SKY_BINS {
        if (skyline_x[b] - skyline_x[b - 1]).abs() > 5.5 {
            let y_edge = (b as f64) * bin_h;
            push_y(out_ys, y_edge + safe_gap);
            push_y(out_ys, y_edge - safe_gap - bh);
            if out_ys.len() >= 18 {
                break;
            }
        }
    }

    let steps = if is_small { 20usize } else { 7usize };
    for k in 1..steps {
        let frac = if flip_y {
            1.0 - (k as f64 / steps as f64)
        } else {
            k as f64 / steps as f64
        };
        push_y(out_ys, margin + frac * (max_y - margin));
    }
    out_ys.truncate(if is_small { 32 } else { 24 });
}

#[inline]
fn orient_clear_at(
    prep: &PreparedProblem,
    orient: &BrickOrient,
    delta: Vec2,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    max_len: f64,
    margin: f64,
    safe_gap: f64,
) -> Result<(), f64> {
    let mut jump = 0.0_f64;
    for m in &orient.members {
        let cand = translate_instance(m, 0, delta);
        if !inside_sheet_len(&cand, prep, max_len, margin, safe_gap) {
            return Err((max_len + 10.0).max(1.0));
        }
        grid.query(cand.aabb.expanded(safe_gap), usize::MAX, cands);
        for &oid in cands.iter() {
            if instances_violate_gap(&cand, &placed[oid], prep, safe_gap) {
                let dx = chunk_pair_clear_dx(&cand, &placed[oid], safe_gap);
                if dx > jump {
                    jump = dx;
                }
            }
        }
    }
    if jump > 0.0 {
        Err(jump)
    } else {
        Ok(())
    }
}

#[inline]
fn orient_clear_at_right(
    prep: &PreparedProblem,
    orient: &BrickOrient,
    delta: Vec2,
    placed: &[PlacedInstance],
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    max_len: f64,
    margin: f64,
    safe_gap: f64,
) -> Result<(), f64> {
    let mut jump = 0.0_f64;
    for m in &orient.members {
        let cand = translate_instance(m, 0, delta);
        if !inside_sheet_len(&cand, prep, max_len, margin, safe_gap) {
            return Err((max_len + 10.0).max(1.0));
        }
        grid.query(cand.aabb.expanded(safe_gap), usize::MAX, cands);
        for &oid in cands.iter() {
            if instances_violate_gap(&cand, &placed[oid], prep, safe_gap) {
                let dx = chunk_pair_clear_neg_dx(&cand, &placed[oid], safe_gap);
                if dx > jump {
                    jump = dx;
                }
            }
        }
    }
    if jump > 0.0 {
        Err(jump)
    } else {
        Ok(())
    }
}

/// Places a single `MacroBrick` under Left-Gravity (`-x` toward `x_floor`, then `±y` corner settle, then `-x`)
/// minimizing Skyline envelope expansion and trapped inter-piece voids.
#[allow(clippy::too_many_arguments)]
fn place_brick_left_gravity(
    prep: &PreparedProblem,
    brick: &MacroBrick,
    orient_bias: usize,
    flip_y: bool,
    deep_cavity_scan: bool,
    x_floor: f64,
    max_len: f64,
    cur_max_x: f64,
    skyline_x: &mut [f64; SKY_BINS],
    placed: &mut Vec<PlacedInstance>,
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    ys_buf: &mut Vec<f64>,
    safe_gap: f64,
) -> bool {
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let bin_h = (sheet_w / (SKY_BINS as f64)).max(1.0);
    let mut best_choice: Option<(f64, usize, Vec2)> = None;

    for (oi, orient) in brick.orients.iter().enumerate() {
        if orient.w + 2.0 * margin > max_len || orient.h + 2.0 * margin > sheet_w {
            continue;
        }
        let max_px = max_len - margin - orient.w;
        if x_floor > max_px + 1e-6 {
            continue;
        }
        collect_skyline_y_anchors(
            skyline_x,
            orient.h,
            sheet_w,
            margin,
            safe_gap,
            flip_y,
            brick.is_small,
            ys_buf,
        );

        let orient_pen = if orient_bias == 1 && orient.w > orient.h * 1.15 {
            16.0 // Upright-column bias
        } else if orient_bias == 2 && orient.h > orient.w * 1.15 {
            16.0 // Horizontal-stack bias
        } else {
            0.0
        };

        for &y0 in ys_buf.iter() {
            let b0 = ((y0 / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1) as usize;
            let b1 = (((y0 + orient.h) / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                as usize;
            let mut min_sky = f64::INFINITY;
            for &sx in &skyline_x[b0..=b1] {
                if sx < min_sky {
                    min_sky = sx;
                }
            }
            let mut x = if deep_cavity_scan || brick.is_small {
                x_floor.max(margin)
            } else {
                (min_sky - orient.w * 0.95).max(x_floor).max(margin)
            };

            let mut prev_bad_x: Option<f64> = None;
            let mut valid_x: Option<f64> = None;
            for _ in 0..48 {
                if x > max_px + 1e-7 {
                    break;
                }
                if let Some((best_sc, _, _)) = &best_choice {
                    let lb_new_max = cur_max_x.max(x + orient.w);
                    if 0.62 * lb_new_max + 0.38 * (x + orient.w) - 42.0 > *best_sc {
                        break;
                    }
                }
                match orient_clear_at(
                    prep,
                    orient,
                    Vec2::new(x, y0),
                    placed,
                    grid,
                    cands,
                    max_len,
                    margin,
                    safe_gap,
                ) {
                    Ok(()) => {
                        valid_x = Some(x);
                        break;
                    }
                    Err(jump) => {
                        prev_bad_x = Some(x);
                        x += jump.max(0.4);
                    }
                }
            }
            let Some(mut fx) = valid_x else {
                continue;
            };

            // Bisect `-x` back toward `prev_bad_x` (or `x_floor`) for tight polygon contact
            let mut bad_lo = prev_bad_x.unwrap_or_else(|| (fx - 18.0).max(x_floor).max(margin));
            if bad_lo + 0.12 < fx {
                if orient_clear_at(
                    prep,
                    orient,
                    Vec2::new(bad_lo, y0),
                    placed,
                    grid,
                    cands,
                    max_len,
                    margin,
                    safe_gap,
                )
                .is_ok()
                {
                    fx = bad_lo;
                } else {
                    for _ in 0..7 {
                        let mid = 0.5 * (bad_lo + fx);
                        if orient_clear_at(
                            prep,
                            orient,
                            Vec2::new(mid, y0),
                            placed,
                            grid,
                            cands,
                            max_len,
                            margin,
                            safe_gap,
                        )
                        .is_ok()
                        {
                            fx = mid;
                        } else {
                            bad_lo = mid;
                        }
                    }
                }
            }

            // Fast contour settle: concave bricks (`fill < 0.90`) slide up to 52 mm into sleeve/crotch valleys,
            // while near-rectangular bricks (`fill >= 0.90`) use a 3-step 10 mm corner settle for maximum throughput!
            let mut fy = y0;
            let y_sgn = if flip_y { 1.0 } else { -1.0 };
            let max_py = (sheet_w - margin - orient.h).max(margin);
            let y_steps: &[f64] = if brick.fill < 0.90 {
                &[36.0, 12.0, 3.5, 0.6]
            } else {
                &[8.0, 2.0, 0.4]
            };
            for &step in y_steps {
                let try_y = (fy + y_sgn * step).clamp(margin, max_py);
                if (try_y - fy).abs() > 1e-4
                    && orient_clear_at(
                        prep,
                        orient,
                        Vec2::new(fx, try_y),
                        placed,
                        grid,
                        cands,
                        max_len,
                        margin,
                        safe_gap,
                    )
                    .is_ok()
                {
                    fy = try_y;
                }
            }
            if brick.fill < 0.88 && !classic_bricks_active() {
                for &(dx, dy) in &[(-14.0_f64, 11.0_f64), (-6.0, 5.0), (10.0, 9.0)] {
                    let tx = (fx + dx).clamp(x_floor.max(margin), max_px);
                    let ty = (fy + y_sgn * dy).clamp(margin, max_py);
                    if ((tx - fx).abs() > 1e-4 || (ty - fy).abs() > 1e-4)
                        && orient_clear_at(
                            prep,
                            orient,
                            Vec2::new(tx, ty),
                            placed,
                            grid,
                            cands,
                            max_len,
                            margin,
                            safe_gap,
                        )
                        .is_ok()
                    {
                        fx = tx;
                        fy = ty;
                    }
                }
            }
            let x_steps: &[f64] = if brick.fill < 0.90 {
                &[18.0, 5.0, 1.0, 0.25]
            } else {
                &[4.0, 1.0, 0.25]
            };
            for &step in x_steps {
                let try_x = (fx - step).max(x_floor).max(margin);
                if fx - try_x > 1e-4
                    && orient_clear_at(
                        prep,
                        orient,
                        Vec2::new(try_x, fy),
                        placed,
                        grid,
                        cands,
                        max_len,
                        margin,
                        safe_gap,
                    )
                    .is_ok()
                {
                    fx = try_x;
                }
            }

            let brick_max_x = fx + orient.w;
            let new_global_max = cur_max_x.max(brick_max_x);
            let mut void_sum = 0.0_f64;
            for p in 0..PROF_BINS {
                let sample_y = fy + orient.h * ((p as f64 + 0.5) / (PROF_BINS as f64));
                let sb = ((sample_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                    as usize;
                let gap_x = (fx + orient.left_prof[p] - skyline_x[sb] - safe_gap).max(0.0);
                void_sum += gap_x.min(260.0);
            }
            let mean_void = void_sum / (PROF_BINS as f64);

            let top_rem = (sheet_w - margin) - (fy + orient.h);
            let bot_rem = fy - margin;
            let mut flush_bonus = 0.0_f64;
            if bot_rem <= 2.0 || top_rem <= 2.0 {
                flush_bonus += 18.0;
            }
            let rem_wall = if flip_y { bot_rem } else { top_rem };
            if rem_wall <= 10.0 {
                flush_bonus += 22.0; // Cleanly seals column to sheet edge (including settled 1494/1500 caps!)
            } else if !brick.is_small && rem_wall > 28.0 && rem_wall < 105.0 {
                flush_bonus -= 24.0; // Avoid leaving unusable 30..105 mm edge slivers
            }

            let score = 0.62 * new_global_max + 0.38 * brick_max_x + 0.24 * mean_void + orient_pen
                - flush_bonus;
            if best_choice.as_ref().is_none_or(|(bs, _, _)| score < *bs) {
                best_choice = Some((score, oi, Vec2::new(fx, fy)));
            }
        }
    }

    let Some((_, win_oi, win_pos)) = best_choice else {
        return false;
    };
    let orient = &brick.orients[win_oi];
    for m in &orient.members {
        let inst = translate_instance(m, 0, win_pos);
        update_skyline_left(skyline_x, &inst, sheet_w);
        let id = placed.len();
        grid.upsert(id, inst.aabb);
        placed.push(inst);
    }
    true
}

/// Right-Gravity placement (`+x` toward `wall_x`) for the backward pass of Bidirectional Jostle:
/// pure translation (zero reflection/flipping), locking cantilevered right-tail bricks flush against `wall_x`.
#[allow(clippy::too_many_arguments)]
fn place_brick_right_gravity(
    prep: &PreparedProblem,
    brick: &MacroBrick,
    flip_y: bool,
    wall_x: f64,
    cur_min_x: f64,
    right_sky: &mut [f64; SKY_BINS],
    placed: &mut Vec<PlacedInstance>,
    grid: &mut SpatialIndex,
    cands: &mut Vec<usize>,
    ys_buf: &mut Vec<f64>,
    safe_gap: f64,
) -> bool {
    let sheet_w = prep.problem.width;
    let margin = 1e-4;
    let bin_h = (sheet_w / (SKY_BINS as f64)).max(1.0);
    let mut best_choice: Option<(f64, usize, Vec2)> = None;

    for (oi, orient) in brick.orients.iter().enumerate() {
        if orient.w + 2.0 * margin > wall_x || orient.h + 2.0 * margin > sheet_w {
            continue;
        }
        let max_px = wall_x - margin - orient.w;
        collect_skyline_y_anchors(
            right_sky,
            orient.h,
            sheet_w,
            margin,
            safe_gap,
            flip_y,
            brick.is_small,
            ys_buf,
        );

        for &y0 in ys_buf.iter() {
            let b0 = ((y0 / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1) as usize;
            let b1 = (((y0 + orient.h) / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                as usize;
            let mut max_sky = 0.0_f64;
            for &sx in &right_sky[b0..=b1] {
                if sx > max_sky {
                    max_sky = sx;
                }
            }
            let mut x = if brick.is_small {
                max_px
            } else {
                (max_sky - orient.w * 0.05).min(max_px).max(margin)
            };

            let mut prev_bad_x: Option<f64> = None;
            let mut valid_x: Option<f64> = None;
            for _ in 0..48 {
                if x < margin - 1e-7 {
                    break;
                }
                match orient_clear_at_right(
                    prep,
                    orient,
                    Vec2::new(x, y0),
                    placed,
                    grid,
                    cands,
                    wall_x,
                    margin,
                    safe_gap,
                ) {
                    Ok(()) => {
                        valid_x = Some(x);
                        break;
                    }
                    Err(jump) => {
                        prev_bad_x = Some(x);
                        x -= jump.max(0.4);
                    }
                }
            }
            let Some(mut fx) = valid_x else {
                continue;
            };

            let mut bad_hi = prev_bad_x.unwrap_or_else(|| (fx + 18.0).min(max_px));
            if fx + 0.12 < bad_hi {
                if orient_clear_at_right(
                    prep,
                    orient,
                    Vec2::new(bad_hi, y0),
                    placed,
                    grid,
                    cands,
                    wall_x,
                    margin,
                    safe_gap,
                )
                .is_ok()
                {
                    fx = bad_hi;
                } else {
                    for _ in 0..7 {
                        let mid = 0.5 * (fx + bad_hi);
                        if orient_clear_at_right(
                            prep,
                            orient,
                            Vec2::new(mid, y0),
                            placed,
                            grid,
                            cands,
                            wall_x,
                            margin,
                            safe_gap,
                        )
                        .is_ok()
                        {
                            fx = mid;
                        } else {
                            bad_hi = mid;
                        }
                    }
                }
            }

            let brick_min_x = fx;
            let new_global_min = cur_min_x.min(brick_min_x);
            let mut void_sum = 0.0_f64;
            for p in 0..PROF_BINS {
                let sample_y = y0 + orient.h * ((p as f64 + 0.5) / (PROF_BINS as f64));
                let sb = ((sample_y / bin_h).floor() as isize).clamp(0, SKY_BINS as isize - 1)
                    as usize;
                let gap_x = (right_sky[sb] - (fx + orient.right_prof[p]) - safe_gap).max(0.0);
                void_sum += gap_x.min(260.0);
            }
            let mean_void = void_sum / (PROF_BINS as f64);
            let score =
                0.62 * (wall_x - new_global_min) + 0.38 * (wall_x - brick_min_x) + 0.24 * mean_void;
            if best_choice.as_ref().is_none_or(|(bs, _, _)| score < *bs) {
                best_choice = Some((score, oi, Vec2::new(fx, y0)));
            }
        }
    }

    let Some((_, win_oi, win_pos)) = best_choice else {
        return false;
    };
    let orient = &brick.orients[win_oi];
    for m in &orient.members {
        let inst = translate_instance(m, 0, win_pos);
        update_skyline_right(right_sky, &inst, sheet_w);
        let id = placed.len();
        grid.upsert(id, inst.aabb);
        placed.push(inst);
    }
    true
}

fn assign_canonical_set_ids(prep: &PreparedProblem, n_sets: usize, insts: &mut [PlacedInstance]) -> bool {
    let mut counts = vec![0usize; prep.pieces.len()];
    for inst in insts.iter_mut() {
        let s = inst.spec_idx;
        let q = prep.problem.pieces[s].quantity;
        if q == 0 {
            return false;
        }
        inst.set_id = (counts[s] / q) + 1;
        counts[s] += 1;
    }
    for (s, &c) in counts.iter().enumerate() {
        if c != n_sets * prep.problem.pieces[s].quantity {
            return false;
        }
    }
    true
}

/// Completes a partial crystal-core layout (`placed` + `placed_by_spec`) for `n_sets` inside `[0, max_sheet_len]`
/// by packing all remaining panels, truncated stragglers, curved-arc stacks, and small filler pieces via
/// exact continuous-contour Skyline BLF.
#[allow(clippy::too_many_arguments)]
pub fn pack_remainders_skyline(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    n_sets: usize,
    max_sheet_len: f64,
    safe_gap: f64,
    placed_by_spec: &mut [usize],
    placed: &mut Vec<PlacedInstance>,
    grid: &mut SpatialIndex,
    variant_hint: usize,
    classic: bool,
    deadline: Instant,
) -> bool {
    // V11: classic lattice variants replay the V9 (`64be715`) brick rules on this thread
    let _classic_guard = ClassicBrickGuard::set(classic);
    let mut demand = vec![0usize; prep.pieces.len()];
    let mut total_rem = 0usize;
    for s in 0..prep.pieces.len() {
        let is_panel_or_arc =
            prep.pieces[s].area >= 7_500.0 || detect_curved_arc_chord(prep, s).is_some();
        if is_panel_or_arc {
            let full = n_sets * prep.problem.pieces[s].quantity;
            demand[s] = full.saturating_sub(placed_by_spec[s]);
            total_rem += demand[s];
        }
    }
    if total_rem == 0 {
        return true;
    }
    if Instant::now() >= deadline {
        return false;
    }

    let sheet_w = prep.problem.width;
    let mut base_sky = [0.0_f64; SKY_BINS];
    let mut base_max_x = 0.0_f64;
    for inst in placed.iter() {
        update_skyline_left(&mut base_sky, inst, sheet_w);
        if inst.aabb.max_x > base_max_x {
            base_max_x = inst.aabb.max_x;
        }
    }

    let base_len = placed.len();
    let total_cap = base_len + total_rem + 16;
    let max_tries = if classic {
        if total_rem > 52 { 2usize } else { 3usize }
    } else if total_rem > 52 {
        2usize
    } else if total_rem >= 6 {
        4usize
    } else {
        3usize
    };
    // Always include `decomp_mode = 2` (singletons) alongside paired & full-height SuperColumn (`3`) bricks
    let modes: [usize; 4] = if classic {
        [variant_hint % 2, 2usize, (variant_hint + 1) % 2, 2usize]
    } else {
        [variant_hint % 2, 2usize, 3usize, (variant_hint + 1) % 2]
    };
    let mut best_attempt: Option<(f64, Vec<PlacedInstance>)> = None;
    let mut cands = Vec::with_capacity(64);
    let mut ys_buf = Vec::with_capacity(28);

    for (try_idx, &decomp_mode) in modes.iter().take(max_tries).enumerate() {
        if try_idx > 0 && Instant::now() >= deadline {
            break;
        }
        let raw_bricks = decompose_demand_into_bricks(prep, cells, &demand, decomp_mode, safe_gap);
        let bricks: Vec<MacroBrick> = if (variant_hint + try_idx) % 2 == 1 {
            build_proportional_interleaved_order(&raw_bricks)
                .into_iter()
                .map(|idx| raw_bricks[idx].clone())
                .collect()
        } else {
            let mut b = raw_bricks;
            b.sort_by(|a, c| {
                a.is_small
                    .cmp(&c.is_small)
                    .then_with(|| match (variant_hint + try_idx) % 3 {
                        0 => c.solid_area.total_cmp(&a.solid_area),
                        1 => c.max_dim.total_cmp(&a.max_dim),
                        _ => (c.solid_area + c.min_w * 190.0)
                            .total_cmp(&(a.solid_area + a.min_w * 190.0)),
                    })
            });
            b
        };

        let mut trial_placed = placed.clone();
        trial_placed.reserve(total_rem);
        let mut trial_grid = SpatialIndex::new(max_sheet_len + 200.0, sheet_w, 120.0, total_cap);
        for (idx, inst) in trial_placed.iter().enumerate() {
            trial_grid.upsert(idx, inst.aabb);
        }
        let mut sky = base_sky;
        let mut cur_mx = base_max_x;
        let orient_bias = (variant_hint + try_idx) % 3;
        let flip_y = (variant_hint + try_idx) % 2 == 1;
        let mut all_ok = true;

        for (bi, brick) in bricks.iter().enumerate() {
            if (bi & 7) == 0 && Instant::now() >= deadline {
                all_ok = false;
                break;
            }
            if !place_brick_left_gravity(
                prep,
                brick,
                orient_bias,
                flip_y ^ (bi % 4 == 3),
                true,
                1e-4,
                max_sheet_len,
                cur_mx,
                &mut sky,
                &mut trial_placed,
                &mut trial_grid,
                &mut cands,
                &mut ys_buf,
                safe_gap,
            ) {
                all_ok = false;
                break;
            }
            for inst in &trial_placed[(trial_placed.len() - brick.orients[0].members.len())..] {
                if inst.aabb.max_x > cur_mx {
                    cur_mx = inst.aabb.max_x;
                }
            }
        }

        if all_ok {
            if best_attempt.as_ref().is_none_or(|(bmx, _)| cur_mx < *bmx) {
                best_attempt = Some((cur_mx, trial_placed));
            }
            if cur_mx <= base_max_x + 40.0 || try_idx >= 1 {
                break;
            }
        }
    }

    let Some((_, mut won_placed)) = best_attempt else {
        return false;
    };
    let full_cap = (n_sets * prep.pieces_per_set).max(won_placed.len()) + 32;
    grid.clear(full_cap);
    for (idx, inst) in won_placed.iter_mut().enumerate() {
        if idx >= base_len {
            let s = inst.spec_idx;
            let q = prep.problem.pieces[s].quantity.max(1);
            inst.set_id = (placed_by_spec[s] / q) + 1;
            placed_by_spec[s] += 1;
        }
        grid.upsert(idx, inst.aabb);
    }
    *placed = won_placed;
    true
}

/// W3 Excavated Right-Frontier + Interior-Cavity Mixed-Set Subproblem Solver:
/// Freezes `base_insts` strictly inside `x <= cut_x`, harvests left interior cavities (`x < cut_x`) with small
/// pieces of `(excavated_tail + 1 new set)`, and repacks the remaining mixed frontier pool into `[0, ext_cap]`.
pub(crate) fn build_excavated_frontier_seed(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    base_insts: &[PlacedInstance],
    ext_cap: f64,
    safe_gap: f64,
    deadline: Instant,
) -> Option<(f64, Vec<PlacedInstance>)> {
    if base_insts.is_empty() || prep.pieces_per_set == 0 || Instant::now() >= deadline {
        return None;
    }
    let cur_n = base_insts.len() / prep.pieces_per_set;
    let n_target = cur_n + 1;
    if cur_n == 0 || n_target > prep.n_max_strict {
        return None;
    }
    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let used_mx = layout_used_max_x(base_insts);
    if used_mx <= sheet_l * 0.35 {
        return None;
    }

    let found_in_sheet = AtomicBool::new(false);
    let tr = crate::cde::trace_enabled();
    let t_fn = Instant::now();
    let ms = |t: Instant| t.duration_since(t_fn).as_millis();
    let results: Vec<(f64, Vec<PlacedInstance>)> = (0..6usize)
        .into_par_iter()
        .filter_map(|cfg_id| {
            if Instant::now() >= deadline || found_in_sheet.load(Ordering::Relaxed) {
                return None;
            }
            let t_cfg = Instant::now();
            let depth_frac = match cfg_id / 2 {
                0 => 0.14,
                1 => 0.22,
                _ => 0.32,
            };
            let cut_x = (used_mx - depth_frac * sheet_l)
                .clamp(sheet_l * 0.28, (used_mx - 120.0).max(sheet_l * 0.28));
            let mut fixed_left = Vec::with_capacity(base_insts.len());
            let mut pool_demand: Vec<usize> =
                prep.problem.pieces.iter().map(|p| p.quantity).collect();
            for inst in base_insts {
                if inst.aabb.max_x <= cut_x {
                    fixed_left.push(inst.clone());
                } else {
                    pool_demand[inst.spec_idx] += 1;
                }
            }

            let decomp_mode = match cfg_id % 4 {
                0 => 0,
                1 => 3,
                2 => 2,
                _ => 1,
            };
            let bricks =
                decompose_demand_into_bricks(prep, cells, &pool_demand, decomp_mode, safe_gap);
            if bricks.is_empty() {
                return None;
            }

            let total_cap = n_target * prep.pieces_per_set + 16;
            let mut base_grid = SpatialIndex::new(ext_cap + 200.0, sheet_w, 120.0, total_cap);
            let mut base_sky = [0.0_f64; SKY_BINS];
            for (idx, inst) in fixed_left.iter().enumerate() {
                base_grid.upsert(idx, inst.aabb);
                update_skyline_left(&mut base_sky, inst, sheet_w);
            }

            // Pre-harvest open interior ovals/pockets in `x <= cut_x` with small fillers at zero X cost
            let mut cands = Vec::with_capacity(64);
            let mut ys_buf = Vec::with_capacity(28);
            let mut deferred_large: Vec<usize> = Vec::with_capacity(bricks.len());
            let mut deferred_small: Vec<usize> = Vec::new();
            for (bi, b) in bricks.iter().enumerate() {
                // V11: the pre-harvest pass scans the whole frozen layout per brick (1,500+ pieces on dense
                // instances), so it must honour the deadline too (V10 overran a 3 s budget by 15 s here).
                if Instant::now() >= deadline || found_in_sheet.load(Ordering::Relaxed) {
                    return None;
                }
                if b.is_small {
                    if !place_brick_left_gravity(
                        prep,
                        b,
                        0,
                        cfg_id % 2 == 1,
                        true,
                        1e-4,
                        cut_x,
                        cut_x,
                        &mut base_sky,
                        &mut fixed_left,
                        &mut base_grid,
                        &mut cands,
                        &mut ys_buf,
                        safe_gap,
                    ) {
                        deferred_small.push(bi);
                    }
                } else {
                    deferred_large.push(bi);
                }
            }

            deferred_large.sort_by(|&a, &b| {
                if cfg_id % 2 == 0 {
                    bricks[b].solid_area.total_cmp(&bricks[a].solid_area)
                } else {
                    (bricks[b].solid_area + bricks[b].min_w * 190.0)
                        .total_cmp(&(bricks[a].solid_area + bricks[a].min_w * 190.0))
                }
            });
            let num_large = deferred_large.len();
            let num_small_def = deferred_small.len();
            let mut seq = deferred_large;
            seq.extend(deferred_small);
            let biases = vec![(cfg_id % 3) as u8; bricks.len()];
            let x_floor_large = (cut_x - 340.0).max(1e-4);
            // Trace only: microseconds spent placing small vs large bricks across all eval_seq calls.
            let t_small = std::cell::Cell::new(0u128);
            let t_large = std::cell::Cell::new(0u128);

            let eval_seq = |ord: &[usize],
                            bs: &[u8],
                            cap_l: f64,
                            flip: bool|
             -> Option<(f64, Vec<PlacedInstance>, Vec<(usize, f64)>)> {
                let mut placed = fixed_left.clone();
                placed.reserve( prep.pieces_per_set * 2);
                let mut grid = base_grid.clone();
                let mut sky = base_sky;
                let mut cur_mx = layout_used_max_x(&placed);
                let mut lc = Vec::with_capacity(64);
                let mut ly = Vec::with_capacity(28);
                let mut b_maxs = Vec::with_capacity(ord.len());
                for (st, &bi) in ord.iter().enumerate() {
                    if Instant::now() >= deadline {
                        return None;
                    }
                    let b = &bricks[bi];
                    // Small bricks here already failed the pre-harvest scan of [0, cut_x]; rescanning the core wastes jumps.
                    let xf = x_floor_large;
                    let prev_cnt = placed.len();
                    let t_b = Instant::now();
                    let ok = place_brick_left_gravity(
                        prep,
                        b,
                        bs[bi] as usize,
                        flip ^ (st % 4 == 3),
                        b.is_small || st + 6 >= ord.len(),
                        xf,
                        cap_l,
                        cur_mx,
                        &mut sky,
                        &mut placed,
                        &mut grid,
                        &mut lc,
                        &mut ly,
                        safe_gap,
                    );
                    let cell = if b.is_small { &t_small } else { &t_large };
                    cell.set(cell.get() + t_b.elapsed().as_micros());
                    if !ok {
                        return None;
                    }
                    let mut bmx = 0.0_f64;
                    for inst in &placed[prev_cnt..] {
                        if inst.aabb.max_x > bmx {
                            bmx = inst.aabb.max_x;
                        }
                    }
                    if bmx > cur_mx {
                        cur_mx = bmx;
                    }
                    b_maxs.push((bi, bmx));
                }
                Some((cur_mx, placed, b_maxs))
            };

            let t_harv = Instant::now();
            let first = eval_seq(&seq, &biases, ext_cap, cfg_id % 2 == 1);
            if tr {
                eprintln!(
                    "[trace] exc_cfg n={} cfg={} start={} harvest_end={} first_end={} first_ok={} large={} small_def={}",
                    n_target, cfg_id, ms(t_cfg), ms(t_harv), ms(Instant::now()), first.is_some(), num_large, num_small_def
                );
            }
            let (mut best_mx, mut best_placed, mut cur_bmax) = first?;
            if best_mx <= sheet_l {
                found_in_sheet.store(true, Ordering::Relaxed);
            }

            let mut rng = StdRng::seed_from_u64(
                0xA57F_91E3_4C2B_1107_u64
                    .wrapping_add((n_target as u64) * 7919)
                    .wrapping_add((cfg_id as u64) * 65537),
            );
            let mut cur_seq = seq;
            let mut cur_bs = biases;
            let mut cur_mx = best_mx;
            let mut iters_done = 0usize;
            for it in 0..22usize {
                if Instant::now() >= deadline
                    || found_in_sheet.load(Ordering::Relaxed)
                    || num_large < 2
                {
                    break;
                }
                let mut cand_seq = cur_seq.clone();
                let mut cand_bs = cur_bs.clone();
                if it % 3 != 2 {
                    if let Some(&(bot_bi, _)) = cur_bmax
                        .iter()
                        .filter(|&&(bi, _)| !bricks[bi].is_small)
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                    {
                        if let Some(pos) = cand_seq[..num_large].iter().position(|&x| x == bot_bi) {
                            if pos > 0 {
                                let tgt = pos - rng.gen_range(1..=pos.min(6));
                                let v = cand_seq.remove(pos);
                                cand_seq.insert(tgt, v);
                                cand_bs[bot_bi] = (cand_bs[bot_bi] + 1) % 3;
                            }
                        }
                    }
                } else {
                    let a = rng.gen_range(0..num_large);
                    let b = rng.gen_range(0..num_large);
                    cand_seq.swap(a, b);
                    let c = cand_seq[rng.gen_range(0..num_large)];
                    cand_bs[c] = rng.gen_range(0..3);
                }
                let cap_l = (best_mx + 45.0).min(ext_cap);
                iters_done += 1;
                if let Some((nmx, npl, nbmax)) = eval_seq(&cand_seq, &cand_bs, cap_l, it % 2 == 1) {
                    if nmx < cur_mx + 14.0 {
                        cur_mx = nmx;
                        cur_seq = cand_seq;
                        cur_bs = cand_bs;
                        cur_bmax = nbmax;
                    }
                    if nmx + 0.2 < best_mx {
                        best_mx = nmx;
                        best_placed = npl;
                        if best_mx <= sheet_l {
                            found_in_sheet.store(true, Ordering::Relaxed);
                            break;
                        }
                    }
                }
            }
            if tr {
                eprintln!(
                    "[trace] exc_cfg_end n={} cfg={} iters={} end={} best_mx={:.0} small_ms={} large_ms={}",
                    n_target, cfg_id, iters_done, ms(Instant::now()), best_mx,
                    t_small.get() / 1000, t_large.get() / 1000
                );
            }

            if !assign_canonical_set_ids(prep, n_target, &mut best_placed) {
                return None;
            }
            Some((best_mx, best_placed))
        })
        .collect();

    if tr {
        let mut mxs: Vec<f64> = results.iter().map(|r| r.0).collect();
        mxs.sort_by(|a, b| a.total_cmp(b));
        eprintln!(
            "[trace] exc_frontier n={} pieces={} cfgs_ok={}/6 deadline_hit={} mx={:?}",
            n_target,
            base_insts.len(),
            results.len(),
            Instant::now() >= deadline,
            mxs.iter().map(|m| m.round() as i64).collect::<Vec<_>>()
        );
    }
    results.into_iter().min_by(|a, b| a.0.total_cmp(&b.0))
}

/// Appends `+1` (or `+2`) complete mixed sets onto a valid `cur_n`-set layout using continuous-contour
/// Skyline BLF + Chiral `PeerPair` & `180° SelfPair` macro-bricks + W3 Frontier Excavation.
pub fn append_sets_skyline(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    base_insts: &[PlacedInstance],
    deadline: Instant,
) -> Option<Vec<PlacedInstance>> {
    if base_insts.is_empty() || prep.pieces_per_set == 0 || Instant::now() >= deadline {
        return None;
    }
    let mut cur_insts = base_insts.to_vec();
    let mut cur_n = cur_insts.len() / prep.pieces_per_set;
    if cur_n == 0 || cur_n >= prep.n_max_strict {
        return None;
    }

    let l = prep.problem.length;
    let w = prep.problem.width;
    let set_area = prep.problem.set_area().max(1.0);
    let one_set_demand: Vec<usize> = prep.problem.pieces.iter().map(|p| p.quantity).collect();
    let mut gained_any = false;

    while cur_n < prep.n_max_strict && Instant::now() < deadline {
        let used_mx = layout_used_max_x(&cur_insts);
        let used_solid = (cur_n as f64) * set_area;
        let total_free = (l * w - used_solid).max(0.0);
        if total_free < set_area * 1.012 {
            break;
        }

        let mut base_sky = [0.0_f64; SKY_BINS];
        for inst in &cur_insts {
            update_skyline_left(&mut base_sky, inst, w);
        }
        let next_set_id = cur_n + 1;
        let total_cap = cur_insts.len() + prep.pieces_per_set + 16;
        let found = AtomicBool::new(false);
        let rem_t = deadline.saturating_duration_since(Instant::now());
        // V11: on large layouts (> 650 pieces, where V9 beat V10) pass 1 keeps the whole V9 budget and the
        // V10 excavation pass only gets whatever pass 1 leaves unused.
        let pass1_dl = if cur_insts.len() > 650 {
            deadline
        } else {
            (Instant::now() + Duration::from_secs_f64((rem_t.as_secs_f64() * 0.42).clamp(0.08, 0.85)))
                .min(deadline)
        };

        let winners: Vec<(f64, Vec<PlacedInstance>)> = (0..8usize)
            .into_par_iter()
            .filter_map(|strat| {
                if Instant::now() >= pass1_dl || found.load(Ordering::Relaxed) {
                    return None;
                }
                let decomp_mode = if strat >= 6 { 3 } else { strat % 3 };
                let mut bricks = decompose_demand_into_bricks(
                    prep,
                    cells,
                    &one_set_demand,
                    decomp_mode,
                    prep.s1_gap,
                );
                let small_first = strat >= 6;
                bricks.sort_by(|a, b| {
                    let ord_sm = if small_first {
                        b.is_small.cmp(&a.is_small)
                    } else {
                        a.is_small.cmp(&b.is_small)
                    };
                    ord_sm.then_with(|| match (strat / 2) % 3 {
                        0 => (b.solid_area + b.min_w * 210.0)
                            .total_cmp(&(a.solid_area + a.min_w * 210.0)),
                        1 => b.max_dim.total_cmp(&a.max_dim),
                        _ => b.solid_area.total_cmp(&a.solid_area),
                    })
                });

                let mut placed = cur_insts.clone();
                placed.reserve(prep.pieces_per_set);
                let mut grid = SpatialIndex::new(l + 100.0, w, 120.0, total_cap);
                for (idx, inst) in placed.iter().enumerate() {
                    grid.upsert(idx, inst.aabb);
                }
                let mut sky = base_sky;
                let mut cur_mx = used_mx;
                let mut cands = Vec::with_capacity(64);
                let mut ys_buf = Vec::with_capacity(28);
                let orient_bias = match strat {
                    0 | 3 | 6 => 1,
                    1 | 4 => 2,
                    _ => 0,
                };
                let flip_y = strat % 2 == 1;
                let base_count = cur_insts.len();

                for (bi, brick) in bricks.iter().enumerate() {
                    if (bi & 3) == 0
                        && (Instant::now() >= pass1_dl || found.load(Ordering::Relaxed))
                    {
                        return None;
                    }
                    let x_floor = if !brick.is_small && (3..6).contains(&strat) && used_mx > 520.0 {
                        (used_mx - 480.0).max(1e-4)
                    } else {
                        1e-4
                    };
                    let prev_len = placed.len();
                    if !place_brick_left_gravity(
                        prep,
                        brick,
                        orient_bias,
                        flip_y,
                        true,
                        x_floor,
                        l,
                        cur_mx,
                        &mut sky,
                        &mut placed,
                        &mut grid,
                        &mut cands,
                        &mut ys_buf,
                        prep.s1_gap,
                    ) {
                        return None;
                    }
                    for inst in &mut placed[prev_len..] {
                        inst.set_id = next_set_id;
                        if inst.aabb.max_x > cur_mx {
                            cur_mx = inst.aabb.max_x;
                        }
                    }
                }

                let mut got = vec![0usize; prep.pieces.len()];
                for inst in &placed[base_count..] {
                    got[inst.spec_idx] += 1;
                }
                if got != one_set_demand {
                    return None;
                }
                found.store(true, Ordering::Relaxed);
                Some((cur_mx, placed))
            })
            .collect();

        if let Some((_, best_layout)) = winners.into_iter().min_by(|a, b| a.0.total_cmp(&b.0)) {
            cur_insts = best_layout;
            cur_n += 1;
            gained_any = true;
            continue;
        }

        // Pass 2 (W3): Excavate right frontier + interior cavities when free area >= 0.85 * set_area
        let tail_area = (l - used_mx).max(0.0) * w;
        if (tail_area >= set_area * 0.65 || total_free >= set_area * 1.12)
            && Instant::now() + Duration::from_millis(75) < deadline
        {
            if let Some((mx, exc_layout)) = build_excavated_frontier_seed(
                prep,
                cells,
                &cur_insts,
                l,
                prep.s1_gap,
                deadline,
            ) {
                if mx <= l {
                    cur_insts = exc_layout;
                    cur_n += 1;
                    gained_any = true;
                    continue;
                }
            }
        }
        break;
    }

    if gained_any {
        Some(cur_insts)
    } else {
        None
    }
}

/// Runs one Left-Gravity decode of `bricks[order]` onto `[0, max_len]`, returning `(used_max_x, placed, brick_spans)`
/// where `brick_spans[k] = (min_x, max_x)` of the `k`-th placed brick in `order`.
#[allow(clippy::type_complexity)]
fn decode_bricks_left(
    prep: &PreparedProblem,
    bricks: &[MacroBrick],
    order: &[usize],
    orient_biases: &[u8],
    flip_y: bool,
    max_len: f64,
    total_pieces: usize,
    safe_gap: f64,
    deadline: Instant,
) -> Option<(f64, Vec<PlacedInstance>, Vec<(usize, f64, f64)>)> {
    let sheet_w = prep.problem.width;
    let mut placed = Vec::with_capacity(total_pieces);
    let mut grid = SpatialIndex::new(max_len + 200.0, sheet_w, 120.0, total_pieces + 16);
    let mut sky = [0.0_f64; SKY_BINS];
    let mut cands = Vec::with_capacity(64);
    let mut ys_buf = Vec::with_capacity(28);
    let mut spans = Vec::with_capacity(order.len());
    let mut cur_mx = 0.0_f64;

    for (step, &b_idx) in order.iter().enumerate() {
        if (step & 15) == 0 && Instant::now() >= deadline {
            return None;
        }
        let brick = &bricks[b_idx];
        let prev_len = placed.len();
        let deep = brick.is_small || step + 8 >= order.len();
        if !place_brick_left_gravity(
            prep,
            brick,
            orient_biases[b_idx] as usize,
            flip_y ^ (step % 5 == 4),
            deep,
            1e-4,
            max_len,
            cur_mx,
            &mut sky,
            &mut placed,
            &mut grid,
            &mut cands,
            &mut ys_buf,
            safe_gap,
        ) {
            return None;
        }
        let mut b_min_x = f64::INFINITY;
        let mut b_max_x = 0.0_f64;
        for inst in &placed[prev_len..] {
            b_min_x = b_min_x.min(inst.aabb.min_x);
            b_max_x = b_max_x.max(inst.aabb.max_x);
        }
        if b_max_x > cur_mx {
            cur_mx = b_max_x;
        }
        spans.push((b_idx, b_min_x, b_max_x));
    }
    Some((cur_mx, placed, spans))
}

/// Runs one Bidirectional Jostle Cycle (`Left -> Right against L_cur -> Re-order by +min_x -> Left`),
/// compacting loose right-tail cantilevers into tight flat columns without ever violating `safe_gap`.
fn jostle_oscillate_once(
    prep: &PreparedProblem,
    bricks: &[MacroBrick],
    prev_spans: &[(usize, f64, f64)],
    orient_biases: &[u8],
    wall_x: f64,
    total_pieces: usize,
    safe_gap: f64,
    deadline: Instant,
) -> Option<(f64, Vec<PlacedInstance>, Vec<usize>, Vec<(usize, f64, f64)>)> {
    if Instant::now() >= deadline {
        return None;
    }
    // 1. Sort non-small bricks by `max_x` DESCENDING for Right-Gravity push against `wall_x`
    let mut right_order: Vec<(usize, f64)> = prev_spans
        .iter()
        .map(|&(bi, _, mx)| (bi, if bricks[bi].is_small { -1.0 } else { mx }))
        .collect();
    right_order.sort_by(|a, b| b.1.total_cmp(&a.1));

    let sheet_w = prep.problem.width;
    let r_cap = (wall_x * 1.08).max(wall_x + 120.0);
    let mut r_placed = Vec::with_capacity(total_pieces);
    let mut r_grid = SpatialIndex::new(r_cap + 200.0, sheet_w, 120.0, total_pieces + 16);
    let mut r_sky = [r_cap; SKY_BINS];
    let mut cands = Vec::with_capacity(64);
    let mut ys_buf = Vec::with_capacity(28);
    let mut r_min_by_brick = vec![0.0_f64; bricks.len()];
    let mut cur_min_x = r_cap;

    for (step, &(b_idx, _)) in right_order.iter().enumerate() {
        if (step & 15) == 0 && Instant::now() >= deadline {
            return None;
        }
        let prev_len = r_placed.len();
        if !place_brick_right_gravity(
            prep,
            &bricks[b_idx],
            step % 2 == 1,
            r_cap,
            cur_min_x,
            &mut r_sky,
            &mut r_placed,
            &mut r_grid,
            &mut cands,
            &mut ys_buf,
            safe_gap,
        ) {
            return None;
        }
        let mut b_min = f64::INFINITY;
        for inst in &r_placed[prev_len..] {
            b_min = b_min.min(inst.aabb.min_x);
        }
        if b_min < cur_min_x {
            cur_min_x = b_min;
        }
        r_min_by_brick[b_idx] = b_min;
    }

    // 2. Sort non-small bricks by `min_x` ASCENDING from the Right-Gravity layout and pack Left!
    let mut new_order: Vec<usize> = (0..bricks.len()).collect();
    new_order.sort_by(|&a, &b| {
        bricks[a]
            .is_small
            .cmp(&bricks[b].is_small)
            .then_with(|| r_min_by_brick[a].total_cmp(&r_min_by_brick[b]))
    });

    let (new_mx, l_placed, l_spans) = decode_bricks_left(
        prep,
        bricks,
        &new_order,
        orient_biases,
        false,
        r_cap,
        total_pieces,
        safe_gap,
        deadline,
    )?;
    Some((new_mx, l_placed, new_order, l_spans))
}

/// Proportionally interleaves distinct non-small brick classes (set-by-set Bresenham ratio)
/// so tall panels and medium panels co-populate full-height mixed columns (`k1*h1 + k2*h2 ≈ W`),
/// placing small cavity fillers at the end.
fn build_proportional_interleaved_order(bricks: &[MacroBrick]) -> Vec<usize> {
    let mut buckets: Vec<(i64, usize, f64, Vec<usize>)> = Vec::new();
    let mut small_ids: Vec<usize> = Vec::new();
    for (idx, b) in bricks.iter().enumerate() {
        if b.is_small {
            small_ids.push(idx);
            continue;
        }
        let lead_spec = b.orients[0].members[0].spec_idx;
        let area_key = (b.solid_area * 0.1).round() as i64;
        if let Some(slot) = buckets
            .iter_mut()
            .find(|x| x.0 == area_key && x.1 == lead_spec)
        {
            slot.3.push(idx);
        } else {
            buckets.push((area_key, lead_spec, b.solid_area, vec![idx]));
        }
    }
    buckets.sort_by(|a, b| b.2.total_cmp(&a.2));
    small_ids.sort_by(|&a, &b| bricks[b].solid_area.total_cmp(&bricks[a].solid_area));

    let init_lens: Vec<f64> = buckets.iter().map(|b| (b.3.len() as f64).max(1.0)).collect();
    let total_non_small: usize = buckets.iter().map(|b| b.3.len()).sum();
    let mut out = Vec::with_capacity(bricks.len());
    for _ in 0..total_non_small {
        let mut best_bi = 0usize;
        let mut best_ratio = -1.0_f64;
        for (bi, b) in buckets.iter().enumerate() {
            if !b.3.is_empty() {
                let r = (b.3.len() as f64) / init_lens[bi];
                if r > best_ratio + 1e-9 {
                    best_ratio = r;
                    best_bi = bi;
                }
            }
        }
        if let Some(id) = buckets[best_bi].3.pop() {
            out.push(id);
        }
    }
    out.extend(small_ids);
    out
}

/// Searches for `n_target` complete sets on `[0, ext_length]` across all Rayon threads using
/// MacroBrick Skyline BLF + Bidirectional Left-Right Jostle + Bottleneck-First Sequence Mutation.
/// Returns up to `8` shortest strictly-feasible (`0.0` overlap) layouts sorted by `used_max_x`.
pub fn solve_extended_jostle_seeds(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    n_target: usize,
    ext_length: f64,
    deadline: Instant,
) -> Vec<(f64, Vec<PlacedInstance>)> {
    if n_target == 0 || n_target > prep.n_max_strict || Instant::now() >= deadline {
        return Vec::new();
    }
    let total_pieces = n_target * prep.pieces_per_set;
    if total_pieces == 0 || total_pieces > 900 {
        return Vec::new();
    }

    let demand: Vec<usize> = prep
        .problem
        .pieces
        .iter()
        .map(|p| n_target * p.quantity)
        .collect();
    let sheet_l = prep.problem.length;
    let found_in_sheet = AtomicBool::new(false);
    let global_best_bits = AtomicU64::new(f64::INFINITY.to_bits());
    let collected: Mutex<Vec<(f64, Vec<PlacedInstance>)>> = Mutex::new(Vec::with_capacity(12));

    let n_workers = rayon::current_num_threads().clamp(4, 12);
    (0..n_workers).into_par_iter().for_each(|w_id| {
        if Instant::now() >= deadline || found_in_sheet.load(Ordering::Relaxed) {
            return;
        }
        let decomp_mode = w_id % 4;
        let bricks =
            decompose_demand_into_bricks(prep, cells, &demand, decomp_mode, prep.s1_gap);
        if bricks.is_empty() {
            return;
        }
        let num_large = bricks.iter().filter(|b| !b.is_small).count();
        let mut order: Vec<usize> = if w_id % 2 == 1 {
            build_proportional_interleaved_order(&bricks)
        } else {
            let mut v: Vec<usize> = (0..bricks.len()).collect();
            v.sort_by(|&a, &b| {
                bricks[a]
                    .is_small
                    .cmp(&bricks[b].is_small)
                    .then_with(|| match (w_id / 2) % 3 {
                        0 => bricks[b].solid_area.total_cmp(&bricks[a].solid_area),
                        1 => (bricks[b].solid_area * bricks[b].fill)
                            .total_cmp(&(bricks[a].solid_area * bricks[a].fill)),
                        _ => (bricks[b].solid_area + bricks[b].min_w * 200.0)
                            .total_cmp(&(bricks[a].solid_area + bricks[a].min_w * 200.0)),
                    })
            });
            v
        };

        let mut orient_biases = vec![(w_id % 3) as u8; bricks.len()];
        let mut rng = StdRng::seed_from_u64(
            0xD1B5_4A32_D192_ED03_u64
                .wrapping_add((n_target as u64) * 9973)
                .wrapping_add((w_id as u64) * 131_071),
        );

        let Some((mut best_mx, mut best_insts, mut cur_spans)) = decode_bricks_left(
            prep,
            &bricks,
            &order,
            &orient_biases,
            w_id % 2 == 1,
            ext_length,
            total_pieces,
            prep.s1_gap,
            deadline,
        ) else {
            return;
        };

        let record_layout = |mx: f64, mut layout: Vec<PlacedInstance>| {
            if !assign_canonical_set_ids(prep, n_target, &mut layout) {
                return;
            }
            if mx <= sheet_l {
                found_in_sheet.store(true, Ordering::Relaxed);
            }
            let mut prev = global_best_bits.load(Ordering::Relaxed);
            while mx < f64::from_bits(prev) {
                match global_best_bits.compare_exchange_weak(
                    prev,
                    mx.to_bits(),
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break,
                    Err(act) => prev = act,
                }
            }
            let mut guard = collected
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if !guard.iter().any(|(emx, _)| (emx - mx).abs() < 0.35) {
                guard.push((mx, layout));
                guard.sort_by(|a, b| a.0.total_cmp(&b.0));
                if guard.len() > 8 {
                    guard.truncate(8);
                }
            }
        };

        record_layout(best_mx, best_insts.clone());
        if found_in_sheet.load(Ordering::Relaxed) {
            return;
        }

        // Run up to 3 Bidirectional Left-Right Jostle oscillations on initial order
        for _ in 0..3 {
            if Instant::now() >= deadline || found_in_sheet.load(Ordering::Relaxed) {
                return;
            }
            if let Some((jmx, jinsts, jorder, jspans)) = jostle_oscillate_once(
                prep,
                &bricks,
                &cur_spans,
                &orient_biases,
                best_mx,
                total_pieces,
                prep.s1_gap,
                deadline,
            ) {
                if jmx + 0.5 < best_mx {
                    best_mx = jmx;
                    best_insts = jinsts;
                    order = jorder;
                    cur_spans = jspans;
                    record_layout(best_mx, best_insts.clone());
                    if found_in_sheet.load(Ordering::Relaxed) {
                        return;
                    }
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        // Bottleneck-First & Late-Acceptance Sequence + Orientation Search
        let mut cur_order = order.clone();
        let mut cur_biases = orient_biases.clone();
        let mut cur_mx = best_mx;
        let mut iter = 0usize;
        while Instant::now() < deadline && !found_in_sheet.load(Ordering::Relaxed) && num_large >= 2
        {
            iter += 1;
            let mut cand_order = cur_order.clone();
            let mut cand_biases = cur_biases.clone();

            if iter % 3 != 0 && !cur_spans.is_empty() {
                // Bottleneck-First: find rightmost non-small brick and move it earlier in sequence!
                if let Some((bottleneck_bi, _, _)) = cur_spans
                    .iter()
                    .copied()
                    .filter(|&(bi, _, _)| !bricks[bi].is_small)
                    .max_by(|a, b| a.2.total_cmp(&b.2))
                {
                    if let Some(pos) = cand_order[..num_large]
                        .iter()
                        .position(|&x| x == bottleneck_bi)
                    {
                        if pos > 0 {
                            let jump_back = rng.gen_range(1..=pos.min(10));
                            let target_pos = pos - jump_back;
                            let val = cand_order.remove(pos);
                            cand_order.insert(target_pos, val);
                            cand_biases[bottleneck_bi] = (cand_biases[bottleneck_bi] + 1) % 3;
                        }
                    }
                }
            } else {
                let a = rng.gen_range(0..num_large);
                let b = rng.gen_range(0..num_large);
                cand_order.swap(a, b);
                let c = cand_order[rng.gen_range(0..num_large)];
                cand_biases[c] = rng.gen_range(0..3);
            }

            let cap_len = (best_mx + 65.0).min(ext_length);
            if let Some((mut nmx, mut ninsts, mut nspans)) = decode_bricks_left(
                prep,
                &bricks,
                &cand_order,
                &cand_biases,
                iter % 4 == 2,
                cap_len,
                total_pieces,
                prep.s1_gap,
                deadline,
            ) {
                if nmx <= best_mx + 22.0 && Instant::now() < deadline {
                    if let Some((jmx, jinsts, jorder, jspans)) = jostle_oscillate_once(
                        prep,
                        &bricks,
                        &nspans,
                        &cand_biases,
                        nmx,
                        total_pieces,
                        prep.s1_gap,
                        deadline,
                    ) {
                        if jmx < nmx {
                            nmx = jmx;
                            ninsts = jinsts;
                            cand_order = jorder;
                            nspans = jspans;
                        }
                    }
                }
                // Late-Acceptance acceptance within +18 mm of `cur_mx`
                if nmx < cur_mx + 18.0 {
                    cur_mx = nmx;
                    cur_order = cand_order;
                    cur_biases = cand_biases;
                    cur_spans = nspans;
                }
                if nmx + 0.25 < best_mx {
                    best_mx = nmx;
                    best_insts = ninsts;
                    orient_biases = cur_biases.clone();
                    record_layout(best_mx, best_insts.clone());
                }
            }
        }
        let _ = orient_biases;
    });

    let mut out = collected
        .into_inner()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// Stage 1E solver: climbs `n` upward from `floor_n` using `solve_extended_jostle_seeds`
/// whenever a strictly feasible layout fits within `[0, L]`.
pub fn solve_jostle_metaheuristic(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    floor_n: usize,
    _seed: u64,
    deadline: Instant,
) -> Option<Vec<PlacedInstance>> {
    if prep.n_max_strict == 0 || Instant::now() >= deadline {
        return None;
    }
    let sheet_l = prep.problem.length;
    let mut best_win: Option<Vec<PlacedInstance>> = None;
    let mut target_n = if floor_n == 0 {
        ((prep.problem.sheet_area() * 0.68 / prep.problem.set_area().max(1.0)).floor() as usize)
            .clamp(1, prep.n_max_strict)
    } else {
        (floor_n + 1).min(prep.n_max_strict)
    };

    // Also allow finding a much shorter `floor_n` layout if `target_n` is tight and `floor_n <= 16`
    while target_n <= prep.n_max_strict && Instant::now() + Duration::from_millis(80) < deadline {
        if target_n * prep.pieces_per_set > 850 {
            break;
        }
        let rem = deadline.saturating_duration_since(Instant::now());
        let step_dl = if target_n == floor_n + 1 {
            deadline
        } else {
            (Instant::now() + Duration::from_secs_f64((rem.as_secs_f64() * 0.65).max(0.25)))
                .min(deadline)
        };
        let seeds = solve_extended_jostle_seeds(prep, cells, target_n, sheet_l * 1.14, step_dl);
        if let Some((mx, insts)) = seeds.into_iter().next() {
            if mx <= sheet_l {
                best_win = Some(insts);
                if target_n == prep.n_max_strict {
                    break;
                }
                let proj_n =
                    (((target_n as f64) * (sheet_l / mx.max(1.0)) * 0.985).floor() as usize)
                        .min(prep.n_max_strict);
                target_n = proj_n.max(target_n + 1);
                continue;
            }
        }
        break;
    }
    best_win
}

/// Repacks a vacated subset of pieces `(piece_idx, spec_idx, set_id)` inside `[x_lo, active_length] x [0, W]`
/// against `fixed_obs` using paired `(A+B)` / `180°` macro-bricks and continuous Skyline BLF.
/// Returns `Some(Vec<(piece_idx, PlacedInstance)>)` only when ALL vacated pieces fit with zero overlap!
#[allow(clippy::too_many_arguments)]
pub fn recreate_window_skyline(
    prep: &PreparedProblem,
    cells: &[Vec<LatticeCell>],
    fixed_obs: &[PlacedInstance],
    ruined_items: &[(usize, usize, usize)], // `(state_idx, spec_idx, set_id)`
    x_lo: f64,
    active_length: f64,
    safe_gap: f64,
    variant_seed: usize,
    deadline: Instant,
) -> Option<Vec<(usize, PlacedInstance)>> {
    if ruined_items.is_empty() || Instant::now() >= deadline {
        return None;
    }
    let sheet_w = prep.problem.width;
    let mut demand = vec![0usize; prep.pieces.len()];
    let mut buckets: Vec<Vec<(usize, usize)>> = vec![Vec::new(); prep.pieces.len()];
    for &(st_idx, sp, sid) in ruined_items {
        demand[sp] += 1;
        buckets[sp].push((st_idx, sid));
    }

    let mut bricks =
        decompose_demand_into_bricks(prep, cells, &demand, variant_seed % 3, safe_gap);
    bricks.sort_by(|a, b| {
        a.is_small
            .cmp(&b.is_small)
            .then_with(|| match variant_seed % 2 {
                0 => b.solid_area.total_cmp(&a.solid_area),
                _ => b.max_dim.total_cmp(&a.max_dim),
            })
    });

    let total_cap = fixed_obs.len() + ruined_items.len() + 16;
    let mut placed = fixed_obs.to_vec();
    placed.reserve(ruined_items.len());
    let mut grid = SpatialIndex::new(active_length + 200.0, sheet_w, 120.0, total_cap);
    let mut sky = [x_lo.max(0.0); SKY_BINS];
    let mut cur_mx = x_lo.max(0.0);
    for (idx, inst) in placed.iter().enumerate() {
        grid.upsert(idx, inst.aabb);
        if inst.aabb.min_x <= active_length {
            update_skyline_left(&mut sky, inst, sheet_w);
            if inst.aabb.max_x > cur_mx {
                cur_mx = inst.aabb.max_x;
            }
        }
    }

    let mut cands = Vec::with_capacity(64);
    let mut ys_buf = Vec::with_capacity(28);
    let base_len = fixed_obs.len();
    let x_start = x_lo.max(1e-4);

    for (bi, brick) in bricks.iter().enumerate() {
        if (bi & 7) == 0 && Instant::now() >= deadline {
            return None;
        }
        if !place_brick_left_gravity(
            prep,
            brick,
            variant_seed % 3,
            (variant_seed + bi) % 2 == 1,
            true,
            x_start,
            active_length,
            cur_mx,
            &mut sky,
            &mut placed,
            &mut grid,
            &mut cands,
            &mut ys_buf,
            safe_gap,
        ) {
            return None;
        }
        for inst in &placed[(placed.len() - brick.orients[0].members.len())..] {
            if inst.aabb.max_x > cur_mx {
                cur_mx = inst.aabb.max_x;
            }
        }
    }

    let mut reassigned = Vec::with_capacity(ruined_items.len());
    for mut inst in placed.into_iter().skip(base_len) {
        let (st_idx, orig_sid) = buckets[inst.spec_idx].pop()?;
        inst.set_id = orig_sid;
        reassigned.push((st_idx, inst));
    }
    if reassigned.len() != ruined_items.len() {
        return None;
    }
    Some(reassigned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem_str;
    use crate::solver::instances_to_solution;
    use crate::solver::lattice::compute_all_lattice_cells;
    use crate::verifier::verify_solution;

    #[test]
    fn arc_stack_doubles_curved_collar_bounding_box_fill() {
        // Curved C-collar (`320 mm` chord, `24 mm` band thickness, `65 mm` arch sag -> solo fill ~ 0.30)
        let mut verts = Vec::new();
        let n = 20usize;
        for i in 0..=n {
            let t = i as f64 / n as f64;
            verts.push([320.0 * t, 65.0 * 4.0 * t * (1.0 - t)]);
        }
        for i in (0..=n).rev() {
            let t = i as f64 / n as f64;
            verts.push([320.0 * t, 65.0 * 4.0 * t * (1.0 - t) + 24.0]);
        }
        let prob_json = serde_json::json!({
            "L": 6000,
            "W": 1500,
            "pieces": [{"id": "COLLAR", "quantity": 6, "vertices": verts}]
        })
        .to_string();
        let prob = read_problem_str(&prob_json).unwrap();
        let prep = PreparedProblem::new(prob);
        let brick = build_arc_stack_brick(&prep, 0, 6, 1.001)
            .expect("must bundle 6 curved collars into nested spoon brick");
        assert!(
            brick.fill > 0.62,
            "expected nested 6-collar stack fill > 0.62 (vs ~0.30 solo), got {:.3}",
            brick.fill
        );
    }

    #[test]
    fn skyline_jostle_packs_chiral_and_multi_type_garment_sets_compactly() {
        // Multi-type chiral garment problem (`L_LEG`, mirror `R_LEG`, `BODICE`, `POCKET`)
        let json = r#"{
            "L": 6000, "W": 1500,
            "pieces": [
                {"id": "L_LEG", "quantity": 2, "vertices": [[0,0],[320,0],[320,114],[122,122],[114,300],[0,300]]},
                {"id": "R_LEG", "quantity": 2, "vertices": [[0,0],[114,0],[122,178],[320,186],[320,300],[0,300]]},
                {"id": "BODICE", "quantity": 2, "vertices": [[0,0],[420,0],[420,170],[0,170]]},
                {"id": "POCKET", "quantity": 2, "vertices": [[0,0],[80,0],[80,65],[0,65]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        assert!(
            !prep.peer_pairs.is_empty(),
            "must discover chiral L_LEG + R_LEG peer pair"
        );
        let cells = compute_all_lattice_cells(&prep, Instant::now() + Duration::from_secs(1));
        let insts = solve_jostle_metaheuristic(
            &prep,
            &cells,
            0,
            42,
            Instant::now() + Duration::from_secs(5),
        )
        .expect("jostle metaheuristic must produce valid multi-set layout");
        let sol = instances_to_solution(&prep, &insts);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid && rep.utilization > 0.80, "util={:.3} errs={:?}", rep.utilization, rep.errors);
    }

    #[test]
    fn supercolumn_and_excavated_frontier_pack_tall_mixed_set() {
        // Tall 525 mm (> W/3) + two 478 mm panels merge into 1483/1500 mm 3-tier SuperColumn (`mode == 3`),
        // and frontier excavation completes +1 extra set from a modulo-trapped layout.
        let json = r#"{
            "L": 3600, "W": 1500,
            "pieces": [
                {"id": "TALL", "quantity": 2, "vertices": [[0,0],[525,0],[525,180],[0,180]]},
                {"id": "SHORT", "quantity": 4, "vertices": [[0,0],[478,0],[478,180],[0,180]]},
                {"id": "TAB", "quantity": 2, "vertices": [[0,0],[45,0],[45,28],[0,28]]}
            ]
        }"#;
        let prob = read_problem_str(json).unwrap();
        let prep = PreparedProblem::new(prob.clone());
        let dl = Instant::now() + Duration::from_secs(4);
        let cells = compute_all_lattice_cells(&prep, dl);
        let demand = [4usize, 8, 4];
        let bricks3 = decompose_demand_into_bricks(&prep, &cells, &demand, 3, 1.001);
        assert!(
            bricks3.iter().any(|b| b.orients.iter().any(|o| o.h >= 1380.0)),
            "mode 3 must merge 525 + 478 + 478 tiers into full-height >=1380 mm SuperColumn"
        );
        let seeds = solve_extended_jostle_seeds(&prep, &cells, 6, 3600.0, dl);
        let (_, base6) = seeds.into_iter().next().expect("must pack 6 sets");
        assert!(
            build_excavated_frontier_seed(&prep, &cells, &base6, 3600.0, 1.001, Instant::now()).is_none(),
            "expired deadline must return None"
        );
        let (mx7, lay7) = build_excavated_frontier_seed(&prep, &cells, &base6, 3600.0, 1.001, dl)
            .expect("excavated frontier must synthesize 7-set layout");
        assert!(mx7 <= 3600.0, "expected 7 sets inside 3600 mm, got {mx7:.1}");
        let sol7 = instances_to_solution(&prep, &lay7);
        let rep7 = verify_solution(&prob, &sol7);
        assert!(rep7.valid && rep7.n == 7, "errs={:?}", rep7.errors);
    }
}

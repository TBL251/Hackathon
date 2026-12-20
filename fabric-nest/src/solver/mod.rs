//! Main two-stage solver orchestrator (`solver/mod.rs`):
//! - Preprocessing & instant `n = 0` feasibility gate
//! - 4-Level Fail-Fast collision engine (AABB -> Poles SoA -> Outer Surrogate <= 24v -> Exact f64)
//! - Stage 1 (0.5-4s): Parallel Periodic Interlocking Strip Tiling + Global Multi-Set Constructive
//! - Stage 2 (up to soft limit 105s): Lock-free multi-threaded Sparrow Portfolio + Conservative Early Stopping

pub mod compaction;
pub mod constructive;
pub mod cylinder;
pub mod excavate;
pub mod hetero_beam;
pub mod lattice;
pub mod loss;
pub mod nfp_blf;
pub mod pair;
pub mod profile;
pub mod qp_compact;
pub mod router;
pub mod sparrow;
pub mod sparrow_ng;
pub mod strip_pack;
pub mod strip_pack_v9;
pub mod super_tile;
pub mod tiling;

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rayon::prelude::*;

use crate::geom::decompose::{decompose_outer_convex_polygons_for_nfp, triangulate_polygon};
use crate::geom::nfp::NfpCache;
use crate::geom::distance::{
    build_edge_chunks, circle_circle_dist, circle_inside_sheet, polygon_circle_dist,
    polygon_inside_sheet, polygon_polygon_dist, polygon_polygon_dist_chunked_upto, EdgeChunk,
    MAX_EDGE_CHUNKS,
};
use crate::geom::offset::{build_outer_surrogate, convex_hull, strict_upper_bound_n};
use crate::geom::poles::{compute_poles, PolesSoa};
use crate::geom::{clean_collinear, polygon_area, polygon_centroid, Aabb, RigidTransform, Vec2};
use crate::model::{ObjectiveMode, Placement, Problem, RotationPolicy, Shape, Solution};
use crate::solver::pair::{
    compute_candidate_angles, discover_continuous_macro_clusters, discover_hetero_mate,
    discover_pair_pocket_mate, discover_peer_panel_pair, discover_pocket_mates,
    discover_self_pairs, MacroClusterTemplate, PeerPairTemplate, PocketMateTemplate,
    SelfPairTemplate,
};
use crate::verifier::verify_solution;

#[cfg(test)]
pub const STAGE1_SAFE_GAP: f64 = 1.001;
#[cfg(test)]
pub const STAGE2_SAFE_GAP: f64 = 1.0005;
pub const STAGE2_SHEET_MARGIN: f64 = 1e-4;

#[derive(Clone, Debug)]
pub struct SolveConfig {
    pub time_limit_secs: f64,
    pub seed: u64,
    /// `false` (default, V11+): Stage 2 never gives up on a stalled `n + 1` level before the deadline; it restarts
    /// the level with fresh RNG seeds and rotated lattice seeds. `true` restores V7-V10 stagnation early stop.
    pub early_stop: bool,
    /// Cooperative cancellation flag set by the CLI watchdog on hard timeout so `--dir` mode never leaks threads.
    pub cancel: Option<Arc<AtomicBool>>,
    /// Monotonic solver invocation epoch (`0` = auto-assign) isolating `BEST_SNAPSHOT` across sequential `--dir` runs.
    pub run_epoch: u64,
}

impl SolveConfig {
    #[inline]
    pub fn is_cancelled(&self) -> bool {
        self.cancel
            .as_ref()
            .is_some_and(|c| c.load(Ordering::Relaxed))
    }
}

impl Default for SolveConfig {
    fn default() -> Self {
        Self {
            time_limit_secs: crate::DEFAULT_TIME_LIMIT_SECS,
            seed: 2026_1211,
            early_stop: false,
            cancel: None,
            run_epoch: 0,
        }
    }
}

/// Deterministic work-unit counter decoupling Stage 1 / seed synthesis from cloud VM CPU jitter,
/// backed by a generous emergency wall-clock deadline and cooperative cancellation check.
pub struct WorkBudget {
    remaining: i64,
    emergency_dl: Instant,
    cancel: Option<Arc<AtomicBool>>,
    checks: u32,
}

impl WorkBudget {
    pub fn new(units: i64, emergency_dl: Instant, cancel: Option<Arc<AtomicBool>>) -> Self {
        Self {
            remaining: units.max(1),
            emergency_dl,
            cancel,
            checks: 0,
        }
    }

    #[inline]
    pub fn consume(&mut self, units: i64) -> bool {
        self.remaining -= units.max(0);
        if self.remaining <= 0 {
            return false;
        }
        self.checks = self.checks.wrapping_add(1);
        if (self.checks & 7) == 1 {
            if self
                .cancel
                .as_ref()
                .is_some_and(|c| c.load(Ordering::Relaxed))
                || Instant::now() >= self.emergency_dl
            {
                self.remaining = 0;
                return false;
            }
        }
        true
    }

    #[inline]
    pub fn exhausted(&mut self) -> bool {
        !self.consume(0)
    }
}

/// Dimensionless scale-normalized geometric parameters adapting area/grid thresholds across arbitrary `L x W` sheets.
// shortcut: area_ratio không phân biệt tấm có tỷ lệ L/W cực đoan (18000×500 vẫn cho area_ratio = 1); nâng cấp theo aspect_ratio nếu holdout varied_lw hồi quy
#[derive(Copy, Clone, Debug)]
pub struct ScaleProfile {
    pub sheet_area: f64,
    pub area_ratio: f64,
    pub char_len: f64,
    pub mean_piece_area: f64,
    pub w_scale: f64,
    pub host_min_area: f64,
    pub guest_max_area: f64,
    pub small_piece_area: f64,
    pub adaptive_bitset_cell: f64,
}

impl ScaleProfile {
    pub fn from_problem(problem: &Problem) -> Self {
        let sheet_area = problem.sheet_area().max(1.0);
        // Floor at 0.55 (smallest real garment roll 4500x1100) so miniature toy test sheets don't inflate density 20x.
        let area_ratio = (sheet_area / 9_000_000.0).clamp(0.55, 16.0);
        let pps = problem.pieces_per_set().max(1) as f64;
        let set_area = problem.set_area().max(1.0);
        let mean_piece_area = set_area / pps;
        let char_len = mean_piece_area.sqrt().max(1.0);
        let w_scale = (problem.width / 1500.0).clamp(0.15, 8.0);
        Self {
            sheet_area,
            area_ratio,
            char_len,
            mean_piece_area,
            w_scale,
            host_min_area: (sheet_area * (12_000.0 / 9_000_000.0)).min(mean_piece_area * 0.65),
            guest_max_area: (sheet_area * (38_000.0 / 9_000_000.0)).max(mean_piece_area * 1.35),
            small_piece_area: (sheet_area * (7_500.0 / 9_000_000.0)).min(mean_piece_area * 0.45),
            adaptive_bitset_cell: (problem.width / 250.0).max(0.5),
        }
    }

    #[inline]
    pub fn norm_pieces(&self, total_pieces: usize) -> f64 {
        (total_pieces as f64) / self.area_ratio
    }

    #[inline]
    pub fn norm_sets(&self, n_sets: usize) -> f64 {
        (n_sets as f64) / self.area_ratio
    }
}

/// Geometric problem regime routing Stage 1 and Stage 2 budgets between concave multi-type interlock
/// (`Super-Tile` + `NFP Cluster LNS` + `Keystone Torque`) and high-piece crystal bands (`NFP Variant Ladder`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum ProblemRegime {
    /// Low-`n` / high-type / concave interlock (`n_est <= 15`, or `specs >= 11 && n_est <= 18`, or `mean_solidity < 0.855 && n_est <= 20`).
    ConcaveFragmented,
    /// High-piece crystal lattice (`n_est * pps >= 500` or `n_est >= 26`).
    HighPieceCrystal,
    /// Medium-`n` balanced garment kits.
    Balanced,
}

#[derive(Clone, Debug)]
pub struct SolveOutcome {
    pub solution: Solution,
    pub n: usize,
    pub n_stage1: usize,
    pub n_max_strict: usize,
    pub waste_area: f64,
    pub utilization: f64,
    pub elapsed_secs: f64,
}

pub struct PreparedPiece {
    pub spec_idx: usize,
    pub area: f64,
    pub pivot: Vec2,
    pub bounding_radius: f64,
    pub clean_poly: Vec<Vec2>,
    pub convex_parts_local: Vec<Vec<Vec2>>,
    pub triangles: Vec<[Vec2; 3]>,
    pub tri_aabbs: Vec<Aabb>,
    pub outer_surrogate: Option<Vec<Vec2>>,
    pub poles: PolesSoa,
    pub candidate_angles: Vec<f64>,
    pub continuous_pair_angles: Vec<f64>,
    pub self_pair: Option<SelfPairTemplate>,
    pub pocket_mate: Option<PocketMateTemplate>,
    /// Multi-cavity pocket slots on the same host (e.g. 2+ circles in a star's valleys).
    /// When non-empty, `pocket_slots[0]` matches `pocket_mate`.
    pub pocket_slots: Vec<PocketMateTemplate>,
}

pub struct PreparedProblem {
    pub problem: Problem,
    pub pieces: Vec<PreparedPiece>,
    pub pieces_per_set: usize,
    pub n_max_strict: usize,
    pub s1_gap: f64,
    pub s2_gap: f64,
    pub peer_pairs: Vec<PeerPairTemplate>,
    pub macro_clusters: Vec<MacroClusterTemplate>,
    pub scale: ScaleProfile,
    pub regime: ProblemRegime,
    pub mean_solidity: f64,
    pub nfp_cache: NfpCache,
}

impl PreparedProblem {
    pub fn new(problem: Problem) -> Self {
        Self::new_with_deadline(problem, Instant::now() + Duration::from_secs(2))
    }

    pub fn new_with_deadline(problem: Problem, prep_deadline: Instant) -> Self {
        let n_max_strict = strict_upper_bound_n(&problem);
        let pieces_per_set = problem.pieces_per_set();
        let sheet_l = problem.length;
        let sheet_w = problem.width;
        let base_gap = problem.constraints.gap.max(0.0);
        let s1_gap = base_gap + 0.001;
        let s2_gap = base_gap + 0.0005;
        let continuous_rot = matches!(problem.constraints.rotation, RotationPolicy::Continuous)
            && problem.constraints.piece_rotations.iter().all(|r| {
                r.as_ref()
                    .is_none_or(|p| matches!(p, RotationPolicy::Continuous))
            });

        let pieces = problem
            .pieces
            .par_iter()
            .enumerate()
            .map(|(spec_idx, spec)| {
                let area = spec.shape.area();
                let candidate_angles = match problem.constraints.effective_rotation_for(spec_idx) {
                    RotationPolicy::AllowedAnglesRad(angs) if !angs.is_empty() => angs.clone(),
                    _ => compute_candidate_angles(&spec.shape, sheet_l, sheet_w, 16),
                };
                let poles = compute_poles(&spec.shape, 8);

                match &spec.shape {
                    Shape::Circle { radius } => PreparedPiece {
                        spec_idx,
                        area,
                        pivot: Vec2::ZERO,
                        bounding_radius: *radius,
                        clean_poly: Vec::new(),
                        convex_parts_local: Vec::new(),
                        triangles: Vec::new(),
                        tri_aabbs: Vec::new(),
                        outer_surrogate: None,
                        poles,
                        candidate_angles,
                        continuous_pair_angles: Vec::new(),
                        self_pair: None,
                        pocket_mate: None,
                        pocket_slots: Vec::new(),
                    },
                    Shape::Polygon { vertices } => {
                        let mut clean_poly = clean_collinear(vertices, 1e-8);
                        if crate::geom::polygon_signed_area(&clean_poly) < 0.0 {
                            clean_poly.reverse();
                        }
                        let pivot = polygon_centroid(&clean_poly);
                        let bounding_radius = clean_poly
                            .iter()
                            .map(|v| v.dist(pivot))
                            .fold(1.0_f64, f64::max);
                        let triangles = triangulate_polygon(&clean_poly);
                        let convex_parts_local: Vec<Vec<Vec2>> =
                            decompose_outer_convex_polygons_for_nfp(&clean_poly, 7, 16)
                                .into_iter()
                                .map(|part| part.into_iter().map(|v| v - pivot).collect())
                                .collect();
                        let tri_aabbs: Vec<Aabb> = triangles
                            .iter()
                            .map(|t| Aabb {
                                min_x: t[0].x.min(t[1].x).min(t[2].x),
                                min_y: t[0].y.min(t[1].y).min(t[2].y),
                                max_x: t[0].x.max(t[1].x).max(t[2].x),
                                max_y: t[0].y.max(t[1].y).max(t[2].y),
                            })
                            .collect();
                        let outer_surrogate = if clean_poly.len() > 28 {
                            Some(build_outer_surrogate(&clean_poly, 0.5 * s1_gap, 24))
                        } else {
                            None
                        };
                        let self_pair = if spec.quantity >= 2 || n_max_strict >= 2 {
                            discover_self_pairs(
                                spec_idx,
                                &clean_poly,
                                area,
                                pivot,
                                &candidate_angles,
                                sheet_l,
                                sheet_w,
                                continuous_rot,
                                s1_gap,
                                prep_deadline,
                            )
                        } else {
                            None
                        };
                        PreparedPiece {
                            spec_idx,
                            area,
                            pivot,
                            bounding_radius,
                            clean_poly,
                            convex_parts_local,
                            triangles,
                            tri_aabbs,
                            outer_surrogate,
                            poles,
                            candidate_angles,
                            continuous_pair_angles: Vec::new(),
                            self_pair,
                            pocket_mate: None,
                            pocket_slots: Vec::new(),
                        }
                    }
                }
            })
            .collect::<Vec<_>>();

        // Discover asymmetric pocket mates (`Conv(Host) \ Host`) for pieces fitting inside concave cavities,
        // supporting multi-cavity hosts (stars/combs/U-frames), solid inserts larger than thin frames
        // (e.g. solid rect inside U-frame), and acyclic multi-level Russian-doll nesting (`CORE -> C_MID -> C_OUTER`).
        let mut pieces = pieces;
        let mut host_slots: Vec<usize> = problem
            .pieces
            .iter()
            .enumerate()
            .map(|(i, p)| {
                if !pieces[i].clean_poly.is_empty() {
                    let hull = crate::geom::offset::convex_hull(&pieces[i].clean_poly);
                    let ha = crate::geom::polygon_area(&hull);
                    let solidity = if ha > 1e-6 { pieces[i].area / ha } else { 1.0 };
                    if solidity < 0.72 {
                        p.quantity * 4
                    } else if pieces[i].area >= 18_000.0 {
                        p.quantity * 2
                    } else {
                        p.quantity
                    }
                } else {
                    p.quantity
                }
            })
            .collect();
        let mut host_claimed: Vec<Vec<(f64, Vec2, f64)>> = vec![Vec::new(); pieces.len()];
        let mut guest_order: Vec<usize> = (0..pieces.len()).collect();
        guest_order.sort_by(|&a, &b| crate::geom::cmp_f64_desc(pieces[a].area, pieces[b].area));
        let creates_cycle = |h_idx: usize, g_idx: usize, pcs: &[PreparedPiece]| -> bool {
            let mut cur = h_idx;
            for _ in 0..pcs.len() {
                if cur == g_idx {
                    return true;
                }
                if let Some(pm) = &pcs[cur].pocket_mate {
                    cur = pm.host_spec;
                } else {
                    return false;
                }
            }
            true
        };
        let now_after_self = Instant::now();
        let rem_prep = prep_deadline.saturating_duration_since(now_after_self);
        let pocket_deadline = (now_after_self
            + Duration::from_secs_f64((rem_prep.as_secs_f64() * 0.72).max(0.04)))
        .min(prep_deadline);

        for &g_idx in &guest_order {
            if Instant::now() >= pocket_deadline {
                break;
            }
            let g_rad = pieces[g_idx].bounding_radius;
            let mut best_pms: (f64, Vec<PocketMateTemplate>) = (0.0, Vec::new());
            for h_idx in 0..pieces.len() {
                if h_idx == g_idx
                    || host_slots[h_idx] == 0
                    || pieces[h_idx].clean_poly.is_empty()
                    || creates_cycle(h_idx, g_idx, &pieces)
                {
                    continue;
                }
                let h_qty = problem.pieces[h_idx].quantity.max(1);
                let g_qty = problem.pieces[g_idx].quantity.max(1);
                let want_slots = g_qty.div_ceil(h_qty).clamp(1, 4);
                let mut cand_slots = discover_pocket_mates(
                    h_idx,
                    &pieces[h_idx].clean_poly,
                    pieces[h_idx].area,
                    pieces[h_idx].pivot,
                    &pieces[h_idx].candidate_angles,
                    g_idx,
                    &problem.pieces[g_idx].shape,
                    &pieces[g_idx].clean_poly,
                    pieces[g_idx].area,
                    pieces[g_idx].pivot,
                    &pieces[g_idx].candidate_angles,
                    want_slots,
                    s1_gap,
                    pocket_deadline,
                );
                if cand_slots.is_empty() {
                    if let Some(sp) = pieces[h_idx].self_pair.as_ref() {
                        if host_slots[h_idx] >= 2 || n_max_strict >= 2 {
                            if let Some(pm) = discover_pair_pocket_mate(
                                h_idx,
                                &pieces[h_idx].clean_poly,
                                pieces[h_idx].pivot,
                                sp,
                                g_idx,
                                &problem.pieces[g_idx].shape,
                                &pieces[g_idx].clean_poly,
                                pieces[g_idx].area,
                                pieces[g_idx].pivot,
                                &pieces[g_idx].candidate_angles,
                                s1_gap,
                                pocket_deadline,
                            ) {
                                cand_slots.push(pm);
                            }
                        }
                    }
                }
                // Filter out any slot clashing with already-claimed guests on this host
                cand_slots.retain(|pm| {
                    !host_claimed[h_idx].iter().any(|&(cth, coff, crad)| {
                        let dth = (cth - pm.host_theta).abs().rem_euclid(std::f64::consts::TAU);
                        let same_th = dth < 0.03 || (std::f64::consts::TAU - dth) < 0.03;
                        same_th && coff.dist(pm.rel_offset) < (crad + g_rad) * 0.72 + s1_gap
                    })
                });
                if !cand_slots.is_empty() {
                    let total_saved: f64 = cand_slots.iter().map(|pm| pm.saved_area).sum();
                    if total_saved > best_pms.0 {
                        best_pms = (total_saved, cand_slots);
                    }
                }
            }
            if !best_pms.1.is_empty() {
                let slots = best_pms.1;
                let h_spec = slots[0].host_spec;
                let consume = problem.pieces[g_idx].quantity.min(host_slots[h_spec]);
                host_slots[h_spec] = host_slots[h_spec].saturating_sub(consume);
                for pm in &slots {
                    host_claimed[h_spec].push((pm.host_theta, pm.rel_offset, g_rad));
                }
                pieces[g_idx].pocket_mate = Some(slots[0].clone());
                pieces[g_idx].pocket_slots = slots;
            }
        }

        // 2. Discover heterogeneous complementary pairs (e.g. left/right trouser panels with quantity == 1)
        // for any polygon without a pocket_mate or strong self_pair, respecting descending-area placement order.
        let mut guest_used = vec![false; pieces.len()];
        for (idx, p) in pieces.iter().enumerate() {
            if let Some(pm) = &p.pocket_mate {
                guest_used[idx] = true;
                guest_used[pm.host_spec] = true;
            }
        }
        for rank_pos in 1..guest_order.len() {
            if Instant::now() >= prep_deadline {
                break;
            }
            let g_idx = guest_order[rank_pos];
            if guest_used[g_idx]
                || pieces[g_idx].clean_poly.is_empty()
                || pieces[g_idx]
                    .self_pair
                    .as_ref()
                    .is_some_and(|sp| sp.efficiency_gain > 0.11 && problem.pieces[g_idx].quantity >= 2)
            {
                continue;
            }
            let mut best_hm: Option<PocketMateTemplate> = None;
            for &h_idx in &guest_order[..rank_pos] {
                if h_idx == g_idx || host_slots[h_idx] == 0 || pieces[h_idx].clean_poly.is_empty() {
                    continue;
                }
                // If host already forms a near-rectangular >85%-fill 180-deg self-pair, don't disrupt its grid rows with a hetero mate
                if pieces[h_idx].self_pair.as_ref().is_some_and(|sp| {
                    let comb_a = (sp.combined_aabb.width() * sp.combined_aabb.height()).max(1e-6);
                    (2.0 * pieces[h_idx].area) / comb_a > 0.85
                }) {
                    continue;
                }
                if let Some(hm) = discover_hetero_mate(
                    h_idx,
                    &pieces[h_idx].clean_poly,
                    pieces[h_idx].area,
                    pieces[h_idx].pivot,
                    &pieces[h_idx].candidate_angles,
                    g_idx,
                    &pieces[g_idx].clean_poly,
                    pieces[g_idx].area,
                    pieces[g_idx].pivot,
                    &pieces[g_idx].candidate_angles,
                    sheet_w,
                    s1_gap,
                    prep_deadline,
                ) {
                    if best_hm.as_ref().is_none_or(|b| hm.saved_area > b.saved_area) {
                        best_hm = Some(hm);
                    }
                }
            }
            if let Some(hm) = best_hm {
                let consume = problem.pieces[g_idx].quantity.min(host_slots[hm.host_spec]);
                host_slots[hm.host_spec] = host_slots[hm.host_spec].saturating_sub(consume);
                guest_used[g_idx] = true;
                pieces[g_idx].pocket_slots = vec![hm.clone()];
                pieces[g_idx].pocket_mate = Some(hm);
            }
        }

        // 3. Discover chiral left/right & complementary peer-panel pairs `(spec_a, spec_b)` in parallel
        // across all major/medium polygon specs (regardless of whether `quantity >= 2`).
        let set_area = problem.set_area().max(1.0);
        let peer_cands: Vec<usize> = guest_order
            .iter()
            .copied()
            .filter(|&s| {
                !pieces[s].clean_poly.is_empty()
                    && problem.pieces[s].quantity > 0
                    && pieces[s].area >= (set_area * 0.012).min(4500.0)
            })
            .take(14)
            .collect();
        let mut pair_jobs: Vec<(usize, usize)> = Vec::new();
        for i in 0..peer_cands.len() {
            for j in (i + 1)..peer_cands.len() {
                let sa = peer_cands[i];
                let sb = peer_cands[j];
                let ratio = pieces[sb].area / pieces[sa].area.max(1.0);
                if (0.40..=2.50).contains(&ratio) {
                    pair_jobs.push((sa, sb));
                }
            }
        }
        let peer_deadline = prep_deadline.max(Instant::now() + Duration::from_millis(65));
        let mut peer_pairs: Vec<PeerPairTemplate> = pair_jobs
            .par_iter()
            .filter_map(|&(sa, sb)| {
                discover_peer_panel_pair(
                    sa,
                    &pieces[sa].clean_poly,
                    pieces[sa].area,
                    pieces[sa].pivot,
                    &pieces[sa].candidate_angles,
                    sb,
                    &pieces[sb].clean_poly,
                    pieces[sb].area,
                    pieces[sb].pivot,
                    &pieces[sb].candidate_angles,
                    sheet_w,
                    continuous_rot,
                    s1_gap,
                    peer_deadline,
                )
            })
            .collect();
        peer_pairs.sort_by(|a, b| {
            let wa = (a.combined_fill + 0.45 * a.fill_gain)
                * (pieces[a.spec_a].area + pieces[a.spec_b].area);
            let wb = (b.combined_fill + 0.45 * b.fill_gain)
                * (pieces[b.spec_a].area + pieces[b.spec_b].area);
            wb.total_cmp(&wa)
        });

        let scale = ScaleProfile::from_problem(&problem);
        let mut weighted_sol_num = 0.0_f64;
        let mut weighted_sol_den = 0.0_f64;
        for (s_idx, pp) in pieces.iter().enumerate() {
            let qty = problem.pieces[s_idx].quantity.max(1) as f64;
            let w_area = pp.area * qty;
            let sol = if pp.clean_poly.len() >= 3 {
                let ha = polygon_area(&convex_hull(&pp.clean_poly)).max(pp.area);
                (pp.area / ha.max(1e-6)).clamp(0.1, 1.0)
            } else {
                1.0
            };
            weighted_sol_num += w_area * sol;
            weighted_sol_den += w_area;
        }
        let mean_solidity = if weighted_sol_den > 0.0 {
            weighted_sol_num / weighted_sol_den
        } else {
            1.0
        };
        let n_est = ((problem.sheet_area() * 0.82) / problem.set_area().max(1.0)).floor() as usize;
        let n_est_norm = scale.norm_sets(n_est);
        let regime = if n_est_norm <= 15.0
            || (pieces.len() >= 11 && n_est_norm <= 18.0)
            || (mean_solidity < 0.855 && n_est_norm <= 20.0)
        {
            ProblemRegime::ConcaveFragmented
        } else if scale.norm_pieces(n_est * pieces_per_set) >= 500.0 || n_est_norm >= 26.0 {
            ProblemRegime::HighPieceCrystal
        } else {
            ProblemRegime::Balanced
        };
        let nfp_cache = NfpCache::new(8_192);
        let mut prep = Self {
            problem,
            pieces,
            pieces_per_set,
            n_max_strict,
            s1_gap,
            s2_gap,
            peer_pairs,
            macro_clusters: Vec::new(),
            scale,
            regime,
            mean_solidity,
            nfp_cache,
        };
        let mc_dl = Instant::now() + Duration::from_millis(75);
        let mut mc_budget = WorkBudget::new(3_200, mc_dl, None);
        let (macro_clusters, extra_angs) =
            discover_continuous_macro_clusters(&prep, &mut mc_budget);
        for (s, angs) in extra_angs.into_iter().enumerate() {
            prep.pieces[s].continuous_pair_angles = angs;
        }
        prep.macro_clusters = macro_clusters;
        prep
    }
}

#[derive(Clone, Debug)]
pub struct PlacedInstance {
    pub spec_idx: usize,
    pub set_id: usize,
    pub tf: RigidTransform,
    pub aabb: Aabb,
    pub world_center: Vec2,
    pub world_poles: PolesSoa,
    pub world_outer: Vec<Vec2>,
    pub world_poly: Vec<Vec2>,
    pub edge_chunks: [EdgeChunk; MAX_EDGE_CHUNKS],
    pub num_chunks: u8,
}

pub fn build_instance(
    prep: &PreparedProblem,
    spec_idx: usize,
    set_id: usize,
    tf: RigidTransform,
) -> PlacedInstance {
    debug_assert!(
        tf.tx.is_finite()
            && tf.ty.is_finite()
            && tf.theta.is_finite()
            && tf.cos.is_finite()
            && tf.sin.is_finite()
    );
    let pp = &prep.pieces[spec_idx];
    let mut inst = PlacedInstance {
        spec_idx,
        set_id,
        tf,
        aabb: Aabb::EMPTY,
        world_center: Vec2::ZERO,
        world_poles: PolesSoa::default(),
        world_outer: Vec::with_capacity(pp.outer_surrogate.as_ref().map_or(0, |o| o.len())),
        world_poly: Vec::with_capacity(pp.clean_poly.len()),
        edge_chunks: [EdgeChunk::default(); MAX_EDGE_CHUNKS],
        num_chunks: 0,
    };
    update_instance_in_place(&mut inst, prep, spec_idx, set_id, tf);
    inst
}

/// Zero-allocation in-place geometry transform update for hot inner loops.
/// Triangles are no longer transformed here (computed lazily only when `d == 0.0`).
#[inline]
pub fn update_instance_in_place(
    inst: &mut PlacedInstance,
    prep: &PreparedProblem,
    spec_idx: usize,
    set_id: usize,
    tf: RigidTransform,
) {
    debug_assert!(
        tf.tx.is_finite()
            && tf.ty.is_finite()
            && tf.theta.is_finite()
            && tf.cos.is_finite()
            && tf.sin.is_finite()
    );
    let pp = &prep.pieces[spec_idx];
    inst.spec_idx = spec_idx;
    inst.set_id = set_id;
    inst.tf = tf;
    pp.poles.transform_into(tf, &mut inst.world_poles);

    match &prep.problem.pieces[spec_idx].shape {
        Shape::Circle { radius } => {
            let c = tf.apply(Vec2::ZERO);
            inst.world_center = c;
            inst.aabb = Aabb::from_circle(c, *radius);
            inst.world_outer.clear();
            inst.world_poly.clear();
            inst.num_chunks = 0;
        }
        Shape::Polygon { .. } => {
            inst.world_center = tf.apply(pp.pivot);
            tf.apply_into(&pp.clean_poly, &mut inst.world_poly);
            inst.aabb = Aabb::from_points(&inst.world_poly);
            inst.num_chunks = build_edge_chunks(&inst.world_poly, &mut inst.edge_chunks) as u8;
            if let Some(outer) = &pp.outer_surrogate {
                tf.apply_into(outer, &mut inst.world_outer);
            } else {
                inst.world_outer.clear();
            }
        }
    }
}

/// Fast pure-translation clone from a zero-centered prototype (skips trigonometry).
pub fn translate_instance(proto: &PlacedInstance, set_id: usize, delta: Vec2) -> PlacedInstance {
    let mut out = proto.clone();
    out.set_id = set_id;
    out.tf.tx += delta.x;
    out.tf.ty += delta.y;
    out.aabb.min_x += delta.x;
    out.aabb.max_x += delta.x;
    out.aabb.min_y += delta.y;
    out.aabb.max_y += delta.y;
    out.world_center = out.world_center + delta;
    for x in &mut out.world_poles.xs {
        *x += delta.x;
    }
    for y in &mut out.world_poles.ys {
        *y += delta.y;
    }
    for v in &mut out.world_outer {
        *v = *v + delta;
    }
    for v in &mut out.world_poly {
        *v = *v + delta;
    }
    for c in &mut out.edge_chunks[..(out.num_chunks as usize)] {
        c.aabb.min_x += delta.x;
        c.aabb.max_x += delta.x;
        c.aabb.min_y += delta.y;
        c.aabb.max_y += delta.y;
    }
    out
}

/// Allocation-free `translate_instance` into a reused buffer (bit-identical arithmetic: `proto + delta`).
pub fn translate_instance_into(proto: &PlacedInstance, set_id: usize, delta: Vec2, out: &mut PlacedInstance) {
    out.spec_idx = proto.spec_idx;
    out.set_id = set_id;
    out.tf = proto.tf;
    out.tf.tx += delta.x;
    out.tf.ty += delta.y;
    out.aabb = proto.aabb;
    out.aabb.min_x += delta.x;
    out.aabb.max_x += delta.x;
    out.aabb.min_y += delta.y;
    out.aabb.max_y += delta.y;
    out.world_center = proto.world_center + delta;
    out.world_poles.xs.clear();
    out.world_poles.xs.extend(proto.world_poles.xs.iter().map(|&x| x + delta.x));
    out.world_poles.ys.clear();
    out.world_poles.ys.extend(proto.world_poles.ys.iter().map(|&y| y + delta.y));
    out.world_poles.rs.clear();
    out.world_poles.rs.extend_from_slice(&proto.world_poles.rs);
    out.world_outer.clear();
    out.world_outer.extend(proto.world_outer.iter().map(|&v| v + delta));
    out.world_poly.clear();
    out.world_poly.extend(proto.world_poly.iter().map(|&v| v + delta));
    out.edge_chunks = proto.edge_chunks;
    out.num_chunks = proto.num_chunks;
    for c in &mut out.edge_chunks[..(out.num_chunks as usize)] {
        c.aabb.min_x += delta.x;
        c.aabb.max_x += delta.x;
        c.aabb.min_y += delta.y;
        c.aabb.max_y += delta.y;
    }
}

#[inline]
pub fn instance_inside_sheet(inst: &PlacedInstance, prep: &PreparedProblem, margin: f64) -> bool {
    let l = prep.problem.length;
    let w = prep.problem.width;
    let ok_box = match &prep.problem.pieces[inst.spec_idx].shape {
        Shape::Polygon { .. } => {
            inst.aabb.min_x >= margin
                && inst.aabb.min_y >= margin
                && inst.aabb.max_x <= l - margin
                && inst.aabb.max_y <= w - margin
                && polygon_inside_sheet(&inst.world_poly, l, w, -margin)
        }
        Shape::Circle { radius } => circle_inside_sheet(inst.world_center, *radius, l, w, -margin),
    };
    if !ok_box {
        return false;
    }
    for dz in &prep.problem.constraints.defect_zones {
        let d = match &prep.problem.pieces[inst.spec_idx].shape {
            Shape::Polygon { .. } => polygon_polygon_dist(&inst.world_poly, dz),
            Shape::Circle { radius } => polygon_circle_dist(dz, inst.world_center, *radius),
        };
        if d < prep.s1_gap {
            return false;
        }
    }
    true
}

/// Level-3 Outer Surrogate fast safe-accept check (each outer surrogate encloses its polygon + `0.5 * s1_gap`).
#[inline]
pub fn outer_surrogates_disjoint(
    a: &PlacedInstance,
    b: &PlacedInstance,
    prep: &PreparedProblem,
) -> bool {
    if a.world_outer.is_empty() && b.world_outer.is_empty() {
        return false;
    }
    let half_gap = 0.5 * prep.s1_gap;
    match (
        &prep.problem.pieces[a.spec_idx].shape,
        &prep.problem.pieces[b.spec_idx].shape,
    ) {
        (Shape::Polygon { .. }, Shape::Polygon { .. }) => {
            let pa = if !a.world_outer.is_empty() {
                &a.world_outer
            } else {
                &a.world_poly
            };
            let pb = if !b.world_outer.is_empty() {
                &b.world_outer
            } else {
                &b.world_poly
            };
            let need = if !a.world_outer.is_empty() && !b.world_outer.is_empty() {
                0.0
            } else {
                half_gap
            };
            polygon_polygon_dist(pa, pb) > need
        }
        (Shape::Polygon { .. }, Shape::Circle { radius }) => {
            !a.world_outer.is_empty()
                && polygon_circle_dist(&a.world_outer, b.world_center, radius + half_gap) > 0.0
        }
        (Shape::Circle { radius }, Shape::Polygon { .. }) => {
            !b.world_outer.is_empty()
                && polygon_circle_dist(&b.world_outer, a.world_center, radius + half_gap) > 0.0
        }
        _ => false,
    }
}

#[inline]
pub fn exact_instances_dist(
    a: &PlacedInstance,
    b: &PlacedInstance,
    prep: &PreparedProblem,
) -> f64 {
    exact_instances_dist_upto(a, b, prep, f64::INFINITY)
}

/// Exact distance when it is `< cutoff`, otherwise some value `>= cutoff` (cheaper in dense layouts).
#[inline]
pub fn exact_instances_dist_upto(
    a: &PlacedInstance,
    b: &PlacedInstance,
    prep: &PreparedProblem,
    cutoff: f64,
) -> f64 {
    match (
        &prep.problem.pieces[a.spec_idx].shape,
        &prep.problem.pieces[b.spec_idx].shape,
    ) {
        (Shape::Polygon { .. }, Shape::Polygon { .. }) => polygon_polygon_dist_chunked_upto(
            &a.world_poly,
            &a.edge_chunks[..(a.num_chunks as usize)],
            &b.world_poly,
            &b.edge_chunks[..(b.num_chunks as usize)],
            cutoff,
        ),
        (Shape::Polygon { .. }, Shape::Circle { radius }) => {
            polygon_circle_dist(&a.world_poly, b.world_center, *radius)
        }
        (Shape::Circle { radius }, Shape::Polygon { .. }) => {
            polygon_circle_dist(&b.world_poly, a.world_center, *radius)
        }
        (Shape::Circle { radius: r1 }, Shape::Circle { radius: r2 }) => {
            circle_circle_dist(a.world_center, *r1, b.world_center, *r2)
        }
    }
}

/// Computes a tight forward `+x` step when `cand` violates `min_gap` against `obs`,
/// using Y-overlapping `EdgeChunk` pairs instead of full `obs.aabb.max_x - cand.aabb.min_x`
/// so L-shapes, curved waistbands, and tapered legs never jump over deep concave pockets.
#[inline]
pub fn chunk_pair_clear_dx(cand: &PlacedInstance, obs: &PlacedInstance, min_gap: f64) -> f64 {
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
                if cc.aabb.min_x <= co.aabb.max_x + min_gap
                    && cc.aabb.max_x + min_gap >= co.aabb.min_x
                {
                    let dx = co.aabb.max_x - cc.aabb.min_x + min_gap;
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
    (obs.aabb.max_x - cand.aabb.min_x + min_gap).max(0.25)
}

/// 4-Level Fail-Fast boolean collision test:
/// 1. AABB -> 2. Medial-Axis Poles SoA -> 3. Outer Surrogate <= 24v -> 4. Exact f64 vector distance.
#[inline]
pub fn instances_violate_gap(
    a: &PlacedInstance,
    b: &PlacedInstance,
    prep: &PreparedProblem,
    min_gap: f64,
) -> bool {
    if !a.aabb.expanded(min_gap).intersects(b.aabb) {
        return false;
    }
    if a.world_poles.violates_gap(&b.world_poles, min_gap) {
        return true;
    }
    exact_instances_dist_upto(a, b, prep, min_gap) < min_gap
}

/// Converts internal `PlacedInstance` list into an exact 10-decimal rounded `Solution`
/// preserving original input vertex counts & ordering, renumbering `set_id` consecutively `1..=n`.
pub fn instances_to_solution(prep: &PreparedProblem, instances: &[PlacedInstance]) -> Solution {
    if instances.is_empty() {
        return Solution::empty();
    }
    let tf_finite = |i: &PlacedInstance| {
        i.tf.tx.is_finite()
            && i.tf.ty.is_finite()
            && i.tf.theta.is_finite()
            && i.tf.cos.is_finite()
            && i.tf.sin.is_finite()
    };
    let mut set_ids: Vec<usize> = instances
        .iter()
        .filter(|i| tf_finite(i))
        .map(|i| i.set_id)
        .collect();
    set_ids.sort_unstable();
    set_ids.dedup();

    let mut placements = Vec::with_capacity(instances.len());
    for inst in instances {
        if !tf_finite(inst) {
            continue;
        }
        let canonical_set = set_ids.binary_search(&inst.set_id).unwrap_or(0) + 1;
        let spec = &prep.problem.pieces[inst.spec_idx];
        placements.push(Placement::from_transform_rounded(
            canonical_set,
            spec,
            inst.tf,
        ));
    }
    Solution { placements }
}

#[inline]
pub(crate) fn layout_used_max_x(instances: &[PlacedInstance]) -> f64 {
    instances.iter().map(|i| i.aabb.max_x).fold(0.0_f64, f64::max)
}

/// Epoch-scoped anytime snapshot of the best VERIFIED solution of the active `solve_problem` call;
/// `main`'s watchdog writes it on hard timeout or panic, while stale epochs from prior `--dir` files are ignored.
static ACTIVE_RUN_EPOCH: AtomicU64 = AtomicU64::new(0);
static BEST_SNAPSHOT: std::sync::Mutex<(u64, Option<(usize, Solution)>)> =
    std::sync::Mutex::new((0, None));

fn snapshot_guard() -> std::sync::MutexGuard<'static, (u64, Option<(usize, Solution)>)> {
    BEST_SNAPSHOT.lock().unwrap_or_else(|e| e.into_inner())
}

/// Allocates a fresh monotonic run epoch and clears any prior snapshot.
pub fn begin_run_epoch() -> u64 {
    let ep = ACTIVE_RUN_EPOCH
        .fetch_add(1, Ordering::SeqCst)
        .wrapping_add(1)
        .max(1);
    let mut g = snapshot_guard();
    *g = (ep, None);
    ep
}

/// Records `sol` (already verified valid with `n` sets) if it belongs to the active epoch and beats the current snapshot.
/// Clones `Solution` outside the mutex so a concurrent panic hook never contends on a large allocation.
pub fn publish_best(n: usize, sol: &Solution) {
    let active = ACTIVE_RUN_EPOCH.load(Ordering::Relaxed);
    {
        let g = snapshot_guard();
        if g.0 != active || !g.1.as_ref().is_none_or(|(bn, _)| n > *bn) {
            return;
        }
    }
    let cloned = sol.clone();
    let mut g = snapshot_guard();
    if g.0 == active && g.1.as_ref().is_none_or(|(bn, _)| n > *bn) {
        g.1 = Some((n, cloned));
    }
}

/// Non-destructively clones the best verified solution published for `epoch` (`epoch > 0`),
/// leaving `BEST_SNAPSHOT` intact for the panic hook and CLI watchdog.
/// Returns `None` when `epoch == 0` so un-epoched library calls never read snapshots from other runs.
pub fn peek_best_snapshot_for(epoch: u64) -> Option<(usize, Solution)> {
    if epoch == 0 {
        return None;
    }
    let g = snapshot_guard();
    if g.0 == epoch {
        g.1.clone()
    } else {
        None
    }
}

/// Takes the best verified solution published for `epoch` (or any current epoch when `epoch == 0`).
pub fn take_best_snapshot_for(epoch: u64) -> Option<(usize, Solution)> {
    let mut g = snapshot_guard();
    if epoch == 0 || g.0 == epoch {
        g.1.take()
    } else {
        None
    }
}

pub fn take_best_snapshot() -> Option<(usize, Solution)> {
    take_best_snapshot_for(0)
}

/// Non-blocking epoch-checked variant for the panic hook (retries briefly if a short swap holds the lock).
pub fn try_take_best_snapshot_for(epoch: u64) -> Option<(usize, Solution)> {
    let take_if = |g: &mut (u64, Option<(usize, Solution)>)| {
        if epoch == 0 || g.0 == epoch {
            g.1.take()
        } else {
            None
        }
    };
    for attempt in 0..10 {
        match BEST_SNAPSHOT.try_lock() {
            Ok(mut g) => return take_if(&mut g),
            Err(std::sync::TryLockError::Poisoned(e)) => return take_if(&mut e.into_inner()),
            Err(std::sync::TryLockError::WouldBlock) => {
                if attempt < 9 {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
        }
    }
    None
}

pub fn try_take_best_snapshot() -> Option<(usize, Solution)> {
    try_take_best_snapshot_for(0)
}

fn solution_used_max_x(problem: &Problem, sol: &Solution) -> f64 {
    sol.placements
        .iter()
        .map(|pl| match &pl.shape {
            crate::model::PlacedShape::Polygon { vertices } => {
                vertices.iter().map(|v| v.x).fold(0.0_f64, f64::max)
            }
            crate::model::PlacedShape::Circle { center } => {
                let r = problem
                    .pieces
                    .iter()
                    .find(|p| p.id == pl.piece_id)
                    .and_then(|p| match p.shape {
                        Shape::Circle { radius } => Some(radius),
                        _ => None,
                    })
                    .unwrap_or(0.0);
                center.x + r
            }
        })
        .fold(0.0_f64, f64::max)
}

/// Verifies each candidate and returns the valid solution with maximal `n` (tie-broken by shorter `used_max_x`).
pub fn select_final(
    problem: &Problem,
    cands: Vec<Solution>,
) -> (Solution, crate::verifier::VerifyReport) {
    let t_sf = Instant::now();
    let mut verified_cands = 0usize;
    let mut best: Option<(Solution, crate::verifier::VerifyReport, f64)> = None;
    for cand in cands {
        if best
            .as_ref()
            .is_some_and(|(bsol, _, _)| bsol.placements == cand.placements)
        {
            continue;
        }
        verified_cands += 1;
        let rep = verify_solution(problem, &cand);
        if !rep.valid {
            continue;
        }
        let max_x = if rep.n == 0 {
            0.0
        } else {
            solution_used_max_x(problem, &cand)
        };
        let better = match &best {
            None => true,
            Some((_, brep, bmax_x)) => {
                rep.n > brep.n || (rep.n == brep.n && max_x + 1e-9 < *bmax_x)
            }
        };
        if better {
            best = Some((cand, rep, max_x));
        }
    }
    let out = if let Some((sol, rep, _)) = best {
        (sol, rep)
    } else {
        eprintln!("warning: no valid candidate; writing empty solution");
        (
            Solution::empty(),
            crate::verifier::VerifyReport {
                valid: true,
                n: 0,
                waste_area: problem.sheet_area(),
                utilization: 0.0,
                errors: Vec::new(),
            },
        )
    };
    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!(
            "[trace] post_solve select_final verified_cands={} n={} pieces={} t_select_final={:.3}s",
            verified_cands,
            out.1.n,
            out.0.placements.len(),
            t_sf.elapsed().as_secs_f64()
        );
    }
    out
}

/// Exact zero-margin (`margin = 0`), exact-gap (`gap`, without `+0.001 mm` padding) cardinal packing pass.
/// Unlocks zero-slack boundary problems (`6000x1500` full sheet, `749.5 + 1.0 + 749.5 = 1500.0`, `r = 750` circles)
/// in `< 1 ms`, gated strictly through `verify_solution`.
fn solve_zero_slack_exact(prep: &PreparedProblem) -> Option<Vec<PlacedInstance>> {
    if prep.n_max_strict == 0
        || prep.pieces_per_set == 0
        || prep.pieces_per_set > 64
        || !prep.problem.constraints.defect_zones.is_empty()
    {
        return None;
    }
    let sheet_l = prep.problem.length;
    let sheet_w = prep.problem.width;
    let gap = prep.problem.constraints.gap.max(0.0);
    let tol = 1e-7;

    let angle_ok = |theta: f64| -> bool {
        match &prep.problem.constraints.rotation {
            RotationPolicy::Continuous => true,
            RotationPolicy::AllowedAnglesRad(angs) => angs.iter().any(|&a| {
                let d = (a - theta).abs().rem_euclid(std::f64::consts::TAU);
                d <= 1e-4 || (std::f64::consts::TAU - d) <= 1e-4
            }),
        }
    };

    let mut spec_protos: Vec<Vec<(PlacedInstance, f64, f64)>> =
        Vec::with_capacity(prep.pieces.len());
    for (spec_idx, pp) in prep.pieces.iter().enumerate() {
        if prep.problem.pieces[spec_idx].quantity == 0 {
            spec_protos.push(Vec::new());
            continue;
        }
        let mut list = Vec::with_capacity(4);
        match &prep.problem.pieces[spec_idx].shape {
            Shape::Circle { radius } => {
                let r = *radius;
                let d = 2.0 * r;
                if d <= sheet_l + tol && d <= sheet_w + tol {
                    let inst = build_instance(prep, spec_idx, 1, RigidTransform::new(0.0, r, r));
                    list.push((inst, d, d));
                }
            }
            Shape::Polygon { .. } => {
                for &th in &[
                    0.0_f64,
                    std::f64::consts::FRAC_PI_2,
                    std::f64::consts::PI,
                    3.0 * std::f64::consts::FRAC_PI_2,
                ] {
                    if !angle_ok(th) {
                        continue;
                    }
                    let raw = if th == 0.0 {
                        build_instance(prep, spec_idx, 1, RigidTransform::new(0.0, 0.0, 0.0))
                    } else {
                        build_instance(
                            prep,
                            spec_idx,
                            1,
                            RigidTransform::around_pivot(th, pp.pivot, Vec2::ZERO),
                        )
                    };
                    let pw = raw.aabb.width();
                    let ph = raw.aabb.height();
                    if pw <= sheet_l + tol && ph <= sheet_w + tol {
                        let norm = translate_instance(
                            &raw,
                            1,
                            Vec2::new(-raw.aabb.min_x, -raw.aabb.min_y),
                        );
                        if !list
                            .iter()
                            .any(|(_, w0, h0): &(_, f64, f64)| (w0 - pw).abs() < 1e-5 && (h0 - ph).abs() < 1e-5)
                        {
                            list.push((norm, pw, ph));
                        }
                    }
                }
            }
        }
        if list.is_empty() {
            return None;
        }
        spec_protos.push(list);
    }

    let mut order: Vec<usize> = (0..prep.pieces.len())
        .filter(|&s| prep.problem.pieces[s].quantity > 0)
        .collect();
    order.sort_by(|&a, &b| prep.pieces[b].area.total_cmp(&prep.pieces[a].area));

    let try_pack_n = |n_try: usize, by_columns: bool| -> Option<Vec<PlacedInstance>> {
        let mut out = Vec::with_capacity(n_try * prep.pieces_per_set);
        if by_columns {
            let mut cur_x = 0.0_f64;
            for &s in &order {
                let qty = prep.problem.pieces[s].quantity;
                let need = n_try * qty;
                let mut best_choice: Option<(usize, usize, usize, f64)> = None;
                for (pi, &(_, pw, ph)) in spec_protos[s].iter().enumerate() {
                    if ph > sheet_w + tol {
                        continue;
                    }
                    let rows = (((sheet_w + gap + tol) / (ph + gap)).floor() as usize).max(1);
                    if (rows as f64) * ph + ((rows.saturating_sub(1)) as f64) * gap > sheet_w + tol {
                        continue;
                    }
                    let cols = need.div_ceil(rows);
                    let span_x = (cols as f64) * pw + ((cols.saturating_sub(1)) as f64) * gap;
                    if cur_x + span_x <= sheet_l + tol
                        && best_choice.is_none_or(|(_, _, _, bs)| span_x < bs)
                    {
                        best_choice = Some((pi, rows, cols, span_x));
                    }
                }
                let (pi, rows, _cols, span_x) = best_choice?;
                let (ref proto, pw, ph) = spec_protos[s][pi];
                for k in 0..need {
                    let c = k / rows;
                    let r = k % rows;
                    let dx = cur_x + (c as f64) * (pw + gap);
                    let dy = (r as f64) * (ph + gap);
                    let set_id = (k / qty) + 1;
                    out.push(translate_instance(proto, set_id, Vec2::new(dx, dy)));
                }
                cur_x += span_x + gap;
            }
        } else {
            let mut cur_y = 0.0_f64;
            for &s in &order {
                let qty = prep.problem.pieces[s].quantity;
                let need = n_try * qty;
                let mut best_choice: Option<(usize, usize, usize, f64)> = None;
                for (pi, &(_, pw, ph)) in spec_protos[s].iter().enumerate() {
                    if pw > sheet_l + tol {
                        continue;
                    }
                    let cols = (((sheet_l + gap + tol) / (pw + gap)).floor() as usize).max(1);
                    if (cols as f64) * pw + ((cols.saturating_sub(1)) as f64) * gap > sheet_l + tol {
                        continue;
                    }
                    let rows = need.div_ceil(cols);
                    let span_y = (rows as f64) * ph + ((rows.saturating_sub(1)) as f64) * gap;
                    if cur_y + span_y <= sheet_w + tol
                        && best_choice.is_none_or(|(_, _, _, bs)| span_y < bs)
                    {
                        best_choice = Some((pi, rows, cols, span_y));
                    }
                }
                let (pi, _rows, cols, span_y) = best_choice?;
                let (ref proto, pw, ph) = spec_protos[s][pi];
                for k in 0..need {
                    let r = k / cols;
                    let c = k % cols;
                    let dx = (c as f64) * (pw + gap);
                    let dy = cur_y + (r as f64) * (ph + gap);
                    let set_id = (k / qty) + 1;
                    out.push(translate_instance(proto, set_id, Vec2::new(dx, dy)));
                }
                cur_y += span_y + gap;
            }
        }
        Some(out)
    };

    let pack_either = |n_try: usize| -> Option<Vec<PlacedInstance>> {
        match (try_pack_n(n_try, true), try_pack_n(n_try, false)) {
            (Some(a), Some(b)) => {
                if layout_used_max_x(&a) <= layout_used_max_x(&b) {
                    Some(a)
                } else {
                    Some(b)
                }
            }
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    };

    let n_cap = prep.n_max_strict.min(2048);
    let mut best = pack_either(1)?;
    let mut lo = 2usize;
    let mut hi = n_cap;
    while lo <= hi {
        let mid = lo + (hi - lo) / 2;
        if let Some(cand) = pack_either(mid) {
            best = cand;
            lo = mid + 1;
        } else {
            hi = mid - 1;
        }
    }
    if verify_zero_slack_tight(prep, &best) {
        Some(best)
    } else {
        None
    }
}

/// Requires zero-slack boundary candidates to pass verification at `epsilon / 10`
/// so 10-decimal rounding leaves a safety buffer against the official checker.
fn verify_zero_slack_tight(prep: &PreparedProblem, insts: &[PlacedInstance]) -> bool {
    let sol = instances_to_solution(prep, insts);
    let mut strict_prob = prep.problem.clone();
    strict_prob.constraints.epsilon *= 0.1;
    let rep = verify_solution(&strict_prob, &sol);
    rep.valid && rep.n > 0
}

/// Stage-0 identity candidate (WP8.1): tests whether placing 1 set at its exact input coordinates
/// (`RigidTransform::identity()`) already forms a valid solution inside the sheet.
fn try_identity_coordinates_stage0(prep: &PreparedProblem) -> Option<Vec<PlacedInstance>> {
    if prep.n_max_strict == 0
        || prep.pieces_per_set == 0
        || prep.pieces_per_set > 128
        || prep.problem.pieces.iter().any(|p| p.quantity != 1)
    {
        return None;
    }
    for spec_idx in 0..prep.pieces.len() {
        if let RotationPolicy::AllowedAnglesRad(angs) =
            prep.problem.constraints.effective_rotation_for(spec_idx)
        {
            let zero_ok = angs.is_empty()
                || angs.iter().any(|&a| {
                    let d = a.abs().rem_euclid(std::f64::consts::TAU);
                    d <= 1e-4 || (std::f64::consts::TAU - d) <= 1e-4
                });
            if !zero_ok {
                return None;
            }
        }
    }
    let insts: Vec<PlacedInstance> = (0..prep.pieces.len())
        .map(|spec_idx| build_instance(prep, spec_idx, 1, RigidTransform::identity()))
        .collect();
    if verify_zero_slack_tight(prep, &insts) {
        Some(insts)
    } else {
        None
    }
}

/// Full end-to-end two-stage solver with mandatory Exact Vector Verifier gate before returning.
pub fn solve_problem(problem: &Problem, cfg: &SolveConfig) -> SolveOutcome {
    let start = Instant::now();
    if cfg.run_epoch != 0 {
        ACTIVE_RUN_EPOCH.store(cfg.run_epoch, Ordering::SeqCst);
        *snapshot_guard() = (cfg.run_epoch, None);
    } else {
        let _ = begin_run_epoch();
    }
    if cfg.is_cancelled() {
        let rep = verify_solution(problem, &Solution::empty());
        return SolveOutcome {
            solution: Solution::empty(),
            n: 0,
            n_stage1: 0,
            n_max_strict: 0,
            waste_area: rep.waste_area,
            utilization: 0.0,
            elapsed_secs: start.elapsed().as_secs_f64(),
        };
    }
    // Guard the official 120s hard exam cutoff (< 110s soft cap) so final verification + JSON output never overrun 120s
    let safe_secs = if cfg.time_limit_secs > 109.0 && cfg.time_limit_secs <= 120.5 {
        109.0
    } else {
        cfg.time_limit_secs.max(0.2)
    };
    let soft_budget = Duration::from_secs_f64(safe_secs);
    let deadline = start + soft_budget;
    let num_threads = rayon::current_num_threads().max(1);
    let thread_scale = (8.0 / (num_threads as f64)).clamp(0.65, 2.20);
    // On full-budget runs (>= 25s), raise Stage 1 prep/cell emergency ceilings so fixed candidate sweeps
    // finish 100% deterministically across cloud VM speed fluctuations instead of truncating mid-loop.
    let prep_max = if safe_secs >= 25.0 { 6.50 } else { 2.60 };
    let prep_cap =
        Duration::from_secs_f64((safe_secs * 0.12 * thread_scale).clamp(0.14, prep_max));
    let prep =
        PreparedProblem::new_with_deadline(problem.clone(), (start + prep_cap).min(deadline));
    if prep.n_max_strict == 0 || cfg.is_cancelled() {
        let rep = verify_solution(problem, &Solution::empty());
        return SolveOutcome {
            solution: Solution::empty(),
            n: 0,
            n_stage1: 0,
            n_max_strict: 0,
            waste_area: rep.waste_area,
            utilization: 0.0,
            elapsed_secs: start.elapsed().as_secs_f64(),
        };
    }

    let mut best_sol = Solution::empty();
    let mut best_s1_rep: Option<crate::verifier::VerifyReport> = None;
    let mut best_insts: Vec<PlacedInstance> = Vec::new();
    let mut best_n = 0usize;
    let mut best_published_n = 0usize;
    let mut best_used_max_x = f64::INFINITY;

    // Measured WP-A2 post-solve upper bound: ~4.24 us/piece verify + ~0.85 us/piece JSON write (~5.1 us/piece).
    // Reserve post-solve time dynamically from `best_n` once > 10k pieces are placed (0 on all standard sheets).
    let post_solve_deadline = |cur_best_n: usize| -> Instant {
        let actual_pcs = cur_best_n.saturating_mul(prep.pieces_per_set).min(1_000_000);
        if actual_pcs <= 10_000 {
            deadline
        } else {
            let reserve = ((actual_pcs as f64) * 5.1e-6)
                .min(0.4 * safe_secs)
                .min(5.0);
            deadline
                .checked_sub(Duration::from_secs_f64(reserve))
                .unwrap_or(start)
        }
    };

    let mut consider_stage1_cand = |cand: Vec<PlacedInstance>,
                                    best_n: &mut usize,
                                    best_used_max_x: &mut f64,
                                    best_sol: &mut Solution,
                                    best_s1_rep: &mut Option<crate::verifier::VerifyReport>,
                                    best_insts: &mut Vec<PlacedInstance>| {
        if cand.is_empty() || cfg.is_cancelled() {
            return;
        }
        let n_cand = cand.len() / prep.pieces_per_set;
        let cand_max_x = layout_used_max_x(&cand);
        if n_cand > *best_n || (n_cand == *best_n && cand_max_x + 1e-3 < *best_used_max_x) {
            let is_huge_cand = cand.len() > lattice::LATTICE_SEQ_PIECES;
            let sol = instances_to_solution(&prep, &cand);
            if is_huge_cand {
                // Free ~1.2 GB of `Vec<PlacedInstance>` BEFORE `verify_solution` builds verification rings.
                // All downstream Stage 1/2 phases skip `huge(best_n)`, so `best_insts` is never read again.
                drop(cand);
                best_insts.clear();
                best_insts.shrink_to_fit();
                let rep = verify_solution(problem, &sol);
                if rep.valid
                    && (rep.n > *best_n
                        || (rep.n == *best_n && cand_max_x + 1e-3 < *best_used_max_x))
                {
                    *best_n = rep.n;
                    *best_used_max_x = cand_max_x;
                    if rep.n > best_published_n {
                        best_published_n = rep.n;
                        publish_best(rep.n, &sol);
                    }
                    *best_sol = sol;
                    *best_s1_rep = Some(rep);
                }
                return;
            }
            let rep = verify_solution(problem, &sol);
            if !rep.valid && std::env::var_os("FABRIC_NEST_TRACE").is_some() {
                eprintln!(
                    "[trace] stage1 REJECTED n={} err={:?}",
                    n_cand,
                    rep.errors.first()
                );
            }
            if rep.valid
                && (rep.n > *best_n || (rep.n == *best_n && cand_max_x + 1e-3 < *best_used_max_x))
            {
                *best_n = rep.n;
                *best_used_max_x = cand_max_x;
                if rep.n > best_published_n {
                    best_published_n = rep.n;
                    publish_best(rep.n, &sol);
                }
                *best_sol = sol;
                *best_s1_rep = Some(rep);
                *best_insts = cand;
            } else if !rep.valid {
                // Repair instead of Reject: try short local Sparrow repair (350 ms) on near-valid Stage 1 layouts
                if let Some((rep_insts, rep_sol)) = sparrow::repair_near_valid_layout(
                    &prep,
                    &cand,
                    n_cand,
                    Duration::from_millis(350),
                    deadline,
                ) {
                    let rep_max_x = layout_used_max_x(&rep_insts);
                    if n_cand > *best_n
                        || (n_cand == *best_n && rep_max_x + 1e-3 < *best_used_max_x)
                    {
                        if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
                            eprintln!(
                                "[trace] stage1 REPAIRED n={} used_max_x={:.1}",
                                n_cand, rep_max_x
                            );
                        }
                        *best_n = n_cand;
                        *best_used_max_x = rep_max_x;
                        if n_cand > best_published_n {
                            best_published_n = n_cand;
                            publish_best(n_cand, &rep_sol);
                        }
                        *best_sol = rep_sol;
                        *best_s1_rep = None;
                        *best_insts = rep_insts;
                    }
                }
            }
        }
    };

    // --- STAGE 0: Fast Exact Zero-Slack Boundary & Layer-0 Fast-Paths (< 15-450 ms) ---
    let eff_stage2_gap = prep.s2_gap;
    let rot_bank_steps = if problem.pieces.len() <= 16 && profile::quick_concave_share(&prep) >= 0.84 {
        96
    } else {
        64
    };
    let compiled = crate::cde::layout::CompiledProblem::compile(
        &prep,
        eff_stage2_gap,
        STAGE2_SHEET_MARGIN,
        rot_bank_steps,
    );
    let set_profile = profile::SetProfile::analyze(&prep, &compiled);

    // Finals Strip-Minimization Objective (`ObjectiveMode::MinStripLength { fixed_n }`)
    if let ObjectiveMode::MinStripLength { fixed_n } = problem.constraints.objective {
        let target_n = fixed_n.min(prep.n_max_strict);
        if target_n > 0 {
            if let Some((_insts, sol)) = sparrow_ng::minimize_strip_length_for_fixed_n(
                &compiled,
                &set_profile,
                &prep,
                target_n,
                cfg.seed,
                deadline,
                cfg.cancel.as_deref(),
            ) {
                let (safe_sol, rep) = select_final(problem, vec![sol]);
                if rep.valid && rep.n == target_n {
                    publish_best(rep.n, &safe_sol);
                    return SolveOutcome {
                        solution: safe_sol,
                        n: rep.n,
                        n_stage1: rep.n,
                        n_max_strict: prep.n_max_strict,
                        waste_area: rep.waste_area,
                        utilization: rep.utilization,
                        elapsed_secs: start.elapsed().as_secs_f64(),
                    };
                }
            }
        }
    }

    // Per-piece grainline overrides or weighted-bundle objective route through Fast-CDE + Sparrow-NG;
    // arbitrary kerf `gap` now runs through the full parameterized Stage 1 + Stage 2 pipeline.
    let custom_finals_geom = !problem.constraints.piece_rotations.is_empty()
        || matches!(
            problem.constraints.objective,
            ObjectiveMode::MaxWeightedBundles { .. }
        );
    if custom_finals_geom {
        let probe_dl = (Instant::now() + Duration::from_millis(650)).min(deadline);
        if let Some(blf_cand) = router::try_fast_cde_blf_probe(
            &compiled,
            &set_profile,
            &prep,
            0,
            probe_dl,
            cfg.cancel.as_deref(),
        ) {
            consider_stage1_cand(
                blf_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
        let n_s1 = best_n;
        let s1_sol = best_sol.clone();
        let num_thr = rayon::current_num_threads().clamp(1, 32);
        while !cfg.is_cancelled()
            && best_n < prep.n_max_strict
            && Instant::now() + Duration::from_millis(60) < deadline
        {
            let n_target = best_n + 1;
            let stop_lvl = AtomicBool::new(false);
            let bandit = router::BanditLevelState::new(
                &set_profile,
                n_target,
                false,
                !compiled.defects.is_empty(),
            );
            let win_slot = std::sync::Mutex::new(None);
            (0..num_thr).into_par_iter().for_each(|w_id| {
                let s = cfg
                    .seed
                    .wrapping_add((n_target as u64) * 0x9E37_79B9)
                    .wrapping_add(w_id as u64 * 7919);
                if let Some((_arm, insts, sol)) = router::run_v13_bandit_worker(
                    &compiled,
                    &set_profile,
                    &prep,
                    &bandit,
                    router::BanditSharedBridge::default(),
                    &best_insts,
                    &[],
                    n_target,
                    0,
                    w_id,
                    s,
                    deadline,
                    &stop_lvl,
                    cfg.cancel.as_deref(),
                ) {
                    let mut g = win_slot
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    if g.is_none() {
                        *g = Some((insts, sol));
                    }
                    stop_lvl.store(true, Ordering::Release);
                }
            });
            let Some((new_insts, new_sol)) = win_slot
                .into_inner()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
            else {
                break;
            };
            publish_best(n_target, &new_sol);
            best_insts = new_insts;
            best_sol = new_sol;
            best_n = n_target;
        }
        let mut final_cands = vec![best_sol, s1_sol];
        if let Some((_, snap)) = peek_best_snapshot_for(cfg.run_epoch) {
            final_cands.push(snap);
        }
        let (safe_sol, final_rep) = select_final(problem, final_cands);
        return SolveOutcome {
            solution: safe_sol,
            n: final_rep.n,
            n_stage1: n_s1,
            n_max_strict: prep.n_max_strict,
            waste_area: final_rep.waste_area,
            utilization: final_rep.utilization,
            elapsed_secs: start.elapsed().as_secs_f64(),
        };
    }

    if let Some(id_cand) = try_identity_coordinates_stage0(&prep) {
        consider_stage1_cand(
            id_cand,
            &mut best_n,
            &mut best_used_max_x,
            &mut best_sol,
            &mut best_s1_rep,
            &mut best_insts,
        );
    }
    if best_n < prep.n_max_strict {
        if let Some(exact_cand) = solve_zero_slack_exact(&prep) {
            consider_stage1_cand(
                exact_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }
    if best_n < prep.n_max_strict && !cfg.is_cancelled() {
        if let Some((hex_n, hex_max_x, hex_sol, hex_insts)) =
            router::try_pure_uniform_circle_hex_fastpath_solution(&prep, cfg.cancel.as_deref())
        {
            if !hex_insts.is_empty() {
                consider_stage1_cand(
                    hex_insts,
                    &mut best_n,
                    &mut best_used_max_x,
                    &mut best_sol,
                    &mut best_s1_rep,
                    &mut best_insts,
                );
            } else if hex_n > best_n || (hex_n == best_n && hex_max_x + 1e-3 < best_used_max_x) {
                best_insts.clear();
                best_insts.shrink_to_fit();
                let rep = verify_solution(problem, &hex_sol);
                if rep.valid
                    && (rep.n > best_n || (rep.n == best_n && hex_max_x + 1e-3 < best_used_max_x))
                {
                    if rep.n > best_n {
                        publish_best(rep.n, &hex_sol);
                    }
                    best_n = rep.n;
                    best_used_max_x = hex_max_x;
                    best_sol = hex_sol;
                    best_s1_rep = Some(rep);
                }
            }
        }
    }
    if best_n < prep.n_max_strict && !cfg.is_cancelled() {
        let diag_dl = (Instant::now() + Duration::from_millis(650)).min(post_solve_deadline(best_n));
        if let Some(diag_cand) = router::try_diagonal_needle_fastpath(
            &compiled,
            &set_profile,
            &prep,
            diag_dl,
            cfg.cancel.as_deref(),
        ) {
            consider_stage1_cand(
                diag_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }
    if best_n < prep.n_max_strict && !cfg.is_cancelled() {
        let blf_dl = (Instant::now() + Duration::from_millis(450)).min(post_solve_deadline(best_n));
        if let Some(blf_cand) = router::try_fast_cde_blf_probe(
            &compiled,
            &set_profile,
            &prep,
            best_n,
            blf_dl,
            cfg.cancel.as_deref(),
        ) {
            consider_stage1_cand(
                blf_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }

    // --- STAGE 1C: Dedicated Uncontested Lattice Cell Synthesis + Multi-Band V7 Nesting ---
    // Running 1C with full Rayon threads before 1A prevents 4-vCPU starvation where 1C timed out mid-angle-sweep.
    let now_s1c = Instant::now();
    // Stage marks for the `[trace] stage1_timing` summary: 1C, 1E, 1A, 1A-pro, 1B, 1D, end of Stage 1, end of Stage 2.
    let mut tm = [0.0f64; 8];
    tm[0] = start.elapsed().as_secs_f64();
    let cell_max = if safe_secs >= 25.0 { 12.0 } else { 7.20 };
    let cell_cap =
        Duration::from_secs_f64((safe_secs * 0.11 * thread_scale).clamp(0.20, cell_max));
    // V11: classic (V9) cells keep the exact V9 budget; V10 extended cells get their own extra slice
    let ext_extra = Duration::from_secs_f64((cell_cap.as_secs_f64() * 0.12).clamp(0.05, 1.10));
    let classic_cell_dl = (now_s1c + cell_cap).min(deadline);
    let lattice_cells = if best_n * prep.pieces_per_set >= lattice::LATTICE_MAX_PIECES {
        lattice::LatticeCellSets::default()
    } else {
        lattice::compute_lattice_cell_sets(
            &prep,
            classic_cell_dl,
            (classic_cell_dl + ext_extra).min(deadline),
            true,
        )
    };
    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!(
            "[trace] stage1c cells classic={} extended={} at {:.2}s",
            lattice_cells.classic.iter().map(|c| c.len()).sum::<usize>(),
            lattice_cells.extended.iter().map(|c| c.len()).sum::<usize>(),
            start.elapsed().as_secs_f64()
        );
    }
    if !cfg.is_cancelled() && best_n * prep.pieces_per_set < lattice::LATTICE_MAX_PIECES {
        let now_lat_pack = Instant::now();
        let pack_max = if safe_secs >= 25.0 {
            if prep.regime == ProblemRegime::HighPieceCrystal {
                12.60
            } else {
                11.50
            }
        } else {
            8.20
        };
        let lat_pack_cap =
            Duration::from_secs_f64((safe_secs * 0.14 * thread_scale).clamp(0.25, pack_max));
        let lattice_cand = lattice::solve_from_cells(
            &prep,
            &lattice_cells,
            (now_lat_pack + lat_pack_cap).min(deadline),
        );
        if std::env::var_os("FABRIC_NEST_TRACE").is_some() && !lattice_cand.is_empty() {
            eprintln!(
                "[trace] stage1c lattice n={} used_max_x={:.1} at {:.2}s",
                lattice_cand.len() / prep.pieces_per_set.max(1),
                layout_used_max_x(&lattice_cand),
                start.elapsed().as_secs_f64()
            );
        }
        consider_stage1_cand(
            lattice_cand,
            &mut best_n,
            &mut best_used_max_x,
            &mut best_sol,
            &mut best_s1_rep,
            &mut best_insts,
        );
    }

    // --- STAGE 1C-ORTH (W5): Dedicated Pure-Orthogonal Flat-Seam Safety Floor ---
    // Guarantees zero-shear 0/90-deg MBR variants are always evaluated head-to-head against tilted bands.
    let now_orth = Instant::now();
    let eff_dl = post_solve_deadline(best_n);
    if !cfg.is_cancelled()
        && best_n < prep.n_max_strict
        && prep.scale.norm_pieces(best_n * prep.pieces_per_set) <= 650.0
        && now_orth + Duration::from_millis(120) < eff_dl
    {
        let orth_cap = Duration::from_secs_f64((safe_secs * 0.035 * thread_scale).clamp(0.15, 2.20));
        if let Some(orth_cand) = lattice::solve_pure_orthogonal_floor(
            &prep,
            &lattice_cells,
            best_n,
            (now_orth + orth_cap).min(eff_dl),
        ) {
            consider_stage1_cand(
                orth_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }

    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!("[trace] reach {} at {:.2}s (best_n={})", "STAGE 1E:", start.elapsed().as_secs_f64(), best_n);
    }
    tm[1] = start.elapsed().as_secs_f64();
    // --- STAGE 1E: Continuous Exact-Contour Skyline + Bidirectional Jostle Metaheuristic ---
    // Targets multi-type / low-to-medium-`n` garment sets (`n <= 20` or `util < 83%`) where mixed
    // chiral/self-pair bricks & left-right Jostle oscillation eliminate inter-band boundary tax.
    let cur_util_after_1c = ((best_n as f64) * problem.set_area()) / problem.sheet_area().max(1.0);
    let now_s1e = Instant::now();
    let eff_dl = post_solve_deadline(best_n);
    if !cfg.is_cancelled()
        && best_n < prep.n_max_strict
        && prep.scale.norm_pieces(best_n * prep.pieces_per_set) <= 490.0
        && prep.regime != ProblemRegime::HighPieceCrystal
        && (prep.scale.norm_sets(best_n) <= 18.0 || cur_util_after_1c < 0.80)
        && now_s1e + Duration::from_millis(160) < eff_dl
    {
        let jostle_frac = if prep.scale.norm_sets(best_n) <= 10.0 && problem.pieces.len() >= 10 {
            0.22
        } else {
            0.14
        };
        let jostle_cap =
            Duration::from_secs_f64((safe_secs * jostle_frac * thread_scale).clamp(0.35, 5.40));
        if let Some(jostle_cand) = strip_pack::solve_jostle_metaheuristic(
            &prep,
            lattice_cells.for_aux(best_n * prep.pieces_per_set),
            best_n,
            cfg.seed,
            (now_s1e + jostle_cap).min(eff_dl),
        ) {
            if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
                eprintln!(
                    "[trace] stage1e jostle n={} used_max_x={:.1}",
                    jostle_cand.len() / prep.pieces_per_set.max(1),
                    layout_used_max_x(&jostle_cand)
                );
            }
            consider_stage1_cand(
                jostle_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }

    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!("[trace] reach {} at {:.2}s (best_n={})", "STAGE 1A:", start.elapsed().as_secs_f64(), best_n);
    }
    tm[2] = start.elapsed().as_secs_f64();
    // --- STAGE 1A: Parallel Periodic Strip Tiling (skip when 1C already locked dense multi-set bands) ---
    let cur_util = ((best_n as f64) * problem.set_area()) / problem.sheet_area().max(1.0);
    // Soft cap on total Stage 1 wall-clock AFTER 1C and 1E finish untouched: when 1C+1E already consumed >= 22%
    // of total time (e.g. 22s on 105s 4-vCPU runs like set_000948), trim auxiliary 1A/1B/1D probes to <= 0.8s each
    // so Stage 2 recovers 8..10s of deep search budget.
    let stage1_soft_cap = start + Duration::from_secs_f64((safe_secs * 0.22).clamp(1.5, 22.0));
    let cap_aux_s1 = |raw: Duration, cur_best_n: usize, now: Instant| -> Duration {
        if cur_best_n > 0 && now >= stage1_soft_cap {
            raw.min(Duration::from_millis(800))
        } else {
            raw
        }
    };
    let now_s1a = Instant::now();
    let eff_dl = post_solve_deadline(best_n);
    let skip_s1a = best_n >= 10 && cur_util >= 0.815;
    // Huge layouts (micro pieces, > `LATTICE_SEQ_PIECES` instances): stages 1A/1B/1D and Stage 2 scale with the
    // instance count, overrun their caps and multiply peak memory while adding ~0 sets; the lattice result stands.
    let huge = |n: usize| n * prep.pieces_per_set > lattice::LATTICE_SEQ_PIECES;
    if !cfg.is_cancelled()
        && best_n < prep.n_max_strict
        && !skip_s1a
        && !huge(best_n)
        && (best_n < 3 || cur_util < 0.855)
        && now_s1a + Duration::from_millis(100) < eff_dl
    {
        let s1a_cap = cap_aux_s1(
            Duration::from_secs_f64((safe_secs * 0.08 * thread_scale).clamp(0.20, 2.40)),
            best_n,
            now_s1a,
        );
        let tiling_deadline = (now_s1a + s1a_cap).min(eff_dl);
        let tiling_candidates: Vec<Vec<PlacedInstance>> = [0usize, 1, 2, 3]
            .par_iter()
            .map(|&stride| tiling::solve_periodic_tiling(&prep, stride, tiling_deadline))
            .collect();
        for cand in tiling_candidates {
            consider_stage1_cand(
                cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }

    // --- STAGE 1A-PRO: Multi-Type Toroidal Periodic Unit Cell & Super-Column Set-Cover ---
    // Dynamically routed to `ConcaveFragmented` & low-`n` sub-79.5% sets while preserving full Stage 2 on `HighPieceCrystal`.
    let cur_util_pro = ((best_n as f64) * problem.set_area()) / problem.sheet_area().max(1.0);
    let now_pro = Instant::now();
    tm[3] = start.elapsed().as_secs_f64();
    let eff_dl = post_solve_deadline(best_n);
    let pro_n_cap = if prep.regime == ProblemRegime::ConcaveFragmented {
        15.0
    } else {
        13.0
    };
    let pro_util_cap = if prep.regime == ProblemRegime::ConcaveFragmented {
        0.798
    } else {
        0.785
    };
    if !cfg.is_cancelled()
        && best_n < prep.n_max_strict
        && !huge(best_n)
        && prep.scale.norm_sets(best_n) <= pro_n_cap
        && cur_util_pro < pro_util_cap
        && now_pro + Duration::from_millis(240) < eff_dl
    {
        let pro_frac = if prep.regime == ProblemRegime::ConcaveFragmented {
            0.12
        } else {
            0.07
        };
        let pro_cap = cap_aux_s1(
            Duration::from_secs_f64((safe_secs * pro_frac * thread_scale).clamp(0.25, 2.75)),
            best_n,
            now_pro,
        );
        let pro_dl = (now_pro + pro_cap).min(eff_dl);
        let mut sc_budget = WorkBudget::new(28_000, pro_dl, cfg.cancel.clone());
        let t_sc = Instant::now();
        if let Some(sc_cand) = super_tile::solve_super_column_cover(
            &prep,
            best_n,
            &mut sc_budget,
            cfg.cancel.as_deref(),
        ) {
            if crate::cde::trace_enabled() {
                eprintln!(
                    "[trace] s1a_pro super_column n={} used_max_x={:.1}",
                    sc_cand.len() / prep.pieces_per_set.max(1),
                    layout_used_max_x(&sc_cand)
                );
            }
            consider_stage1_cand(
                sc_cand,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
        if crate::cde::trace_enabled() {
            eprintln!(
                "[trace] s1a_pro super_column_ms={} pro_cap_ms={} tor_time_left_ms={}",
                t_sc.elapsed().as_millis(),
                pro_cap.as_millis(),
                pro_dl.saturating_duration_since(Instant::now()).as_millis()
            );
        }
        if !cfg.is_cancelled() && best_n < prep.n_max_strict && Instant::now() < pro_dl {
            let tor_cands: Vec<Vec<PlacedInstance>> = [0u64, 1]
                .par_iter()
                .filter_map(|&s_off| {
                    let mut tb = WorkBudget::new(32_000, pro_dl, cfg.cancel.clone());
                    super_tile::solve_toroidal_periodic_tiling(
                        &prep,
                        best_n,
                        cfg.seed.wrapping_add(s_off * 7_919),
                        &mut tb,
                        cfg.cancel.as_deref(),
                    )
                })
                .collect();
            for cand in tor_cands {
                if crate::cde::trace_enabled() {
                    eprintln!(
                        "[trace] s1a_pro toroidal n={} used_max_x={:.1}",
                        cand.len() / prep.pieces_per_set.max(1),
                        layout_used_max_x(&cand)
                    );
                }
                consider_stage1_cand(
                    cand,
                    &mut best_n,
                    &mut best_used_max_x,
                    &mut best_sol,
                    &mut best_s1_rep,
                    &mut best_insts,
                );
            }
        }
    }

    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!("[trace] reach {} at {:.2}s (best_n={})", "STAGE 1B:", start.elapsed().as_secs_f64(), best_n);
    }
    tm[4] = start.elapsed().as_secs_f64();
    // --- STAGE 1B: Parallel Global Multi-Set Constructive Packing (boosted on ConcaveFragmented sets!) ---
    let now_after_tiling = Instant::now();
    let eff_dl = post_solve_deadline(best_n);
    let low_n_high_types = (prep.scale.norm_sets(best_n) <= 9.0 && problem.pieces.len() >= 10)
        || (prep.regime == ProblemRegime::ConcaveFragmented && prep.scale.norm_sets(best_n) <= 13.0);
    if !cfg.is_cancelled()
        && best_n < prep.n_max_strict
        && (best_n == 0 || !huge(best_n))
        && now_after_tiling + Duration::from_millis(120) < eff_dl
    {
        let raw_s1b_cap = if low_n_high_types {
            Duration::from_secs_f64((safe_secs * 0.24 * thread_scale).clamp(0.95, 4.4))
        } else if best_n >= 3 && safe_secs >= 8.0 {
            Duration::from_secs_f64((safe_secs * 0.14).clamp(0.75, 2.2))
        } else {
            Duration::from_secs_f64((safe_secs * 0.30).clamp(0.65, 3.8))
        };
        let s1b_cap = cap_aux_s1(raw_s1b_cap, best_n, now_after_tiling);
        let s1_deadline = (now_after_tiling + s1b_cap).min(eff_dl);
        let s1b_floor = best_n.saturating_sub(1);
        let probe_floor = if best_n > 0
            && (low_n_high_types
                || prep.scale.norm_pieces(best_n * prep.pieces_per_set) <= 650.0
                    && best_used_max_x > problem.length * 0.88
                || best_used_max_x > problem.length * 0.95)
        {
            s1b_floor
        } else {
            best_n
        };
        if let Some(glob_insts) =
            constructive::solve_global_constructive(&prep, probe_floor, s1_deadline)
        {
            consider_stage1_cand(
                glob_insts,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }

    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!("[trace] reach {} at {:.2}s (best_n={})", "STAGE 1D:", start.elapsed().as_secs_f64(), best_n);
    }
    tm[5] = start.elapsed().as_secs_f64();
    // --- STAGE 1D: Exact Mixed-Set Tail-Box, Frontier Excavation & Large-Cavity Appender ---
    let now_tail = Instant::now();
    let eff_dl = post_solve_deadline(best_n);
    if !cfg.is_cancelled()
        && best_n > 0
        && best_n < prep.n_max_strict
        && !huge(best_n)
        && now_tail + Duration::from_millis(120) < eff_dl
    {
        let free_ratio = (problem.sheet_area() - (best_n as f64) * problem.set_area())
            / problem.set_area().max(1.0);
        let tail_frac = if free_ratio >= 0.85 { 0.085 } else { 0.05 };
        let tail_cap = cap_aux_s1(
            Duration::from_secs_f64((safe_secs * tail_frac * thread_scale).clamp(0.25, 3.20)),
            best_n,
            now_tail,
        );
        if let Some(appended) = constructive::try_append_sets_into_tail_and_cavities(
            &prep,
            lattice_cells.for_aux(best_n * prep.pieces_per_set),
            &best_insts,
            (now_tail + tail_cap).min(eff_dl),
        ) {
            consider_stage1_cand(
                appended,
                &mut best_n,
                &mut best_used_max_x,
                &mut best_sol,
                &mut best_s1_rep,
                &mut best_insts,
            );
        }
    }

    let n_stage1 = best_n;
    tm[6] = start.elapsed().as_secs_f64();
    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        eprintln!(
            "[trace] stage1 n={} (n_max_strict={}, used_max_x={:.1}) at {:.2}s",
            n_stage1,
            prep.n_max_strict,
            if best_used_max_x.is_finite() { best_used_max_x } else { 0.0 },
            start.elapsed().as_secs_f64()
        );
    }

    // --- STAGE 2: Multi-threaded Sparrow Overlap Minimization + Strip-Shrink + Periodic Block + LatticeSeed ---
    let is_huge = huge(best_n);
    let s1_sol = if !is_huge {
        Some(best_sol.clone())
    } else {
        None
    };
    let s2_dl = post_solve_deadline(best_n);
    if !cfg.is_cancelled()
        && best_n < prep.n_max_strict
        && !is_huge
        && Instant::now() + Duration::from_millis(80) < s2_dl
    {
        let (s2_sol, _s2_n) = sparrow::run_stage2_portfolio(
            &prep,
            &compiled,
            &set_profile,
            &lattice_cells,
            best_insts,
            best_sol,
            best_n,
            cfg.seed,
            cfg.early_stop,
            cfg.cancel.as_ref(),
            s2_dl,
        );
        best_sol = s2_sol;
    }
    tm[7] = start.elapsed().as_secs_f64();

    // Final independent safety audit: fall back to verified Stage 1 or snapshot rather than returning empty.
    // On `is_huge` runs, Stage 2 is skipped so `best_sol` is unmodified since Stage 1 verified it (`best_s1_rep`);
    // reusing that report avoids a redundant ~4.1s re-verification of 1M pieces that triggered the CLI watchdog.
    let (safe_sol, final_rep) = if is_huge {
        let t_sf = Instant::now();
        let (rep, reused) = match best_s1_rep {
            Some(cached) if cached.valid && cached.n == best_n => (cached, true),
            _ => (verify_solution(problem, &best_sol), false),
        };
        if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
            eprintln!(
                "[trace] post_solve select_final verified_cands={} (is_huge) n={} pieces={} t_select_final={:.3}s",
                if reused { 0 } else { 1 },
                rep.n,
                best_sol.placements.len(),
                t_sf.elapsed().as_secs_f64()
            );
        }
        if rep.valid {
            (best_sol, rep)
        } else {
            let mut cands = Vec::new();
            if let Some((_, snap)) = peek_best_snapshot_for(cfg.run_epoch) {
                cands.push(snap);
            }
            select_final(problem, cands)
        }
    } else {
        let mut final_cands = Vec::with_capacity(3);
        final_cands.push(best_sol);
        if let Some(s1) = s1_sol {
            final_cands.push(s1);
        }
        if let Some((_, snap)) = peek_best_snapshot_for(cfg.run_epoch) {
            final_cands.push(snap);
        }
        select_final(problem, final_cands)
    };

    if std::env::var_os("FABRIC_NEST_TRACE").is_some() {
        let total = start.elapsed().as_secs_f64();
        eprintln!(
            "[trace] stage1_timing pre={:.2} 1C={:.2} 1E={:.2} 1A={:.2} 1A-pro={:.2} 1B={:.2} 1D={:.2} S2={:.2} final={:.2} total={:.2}",
            tm[0],
            tm[1] - tm[0],
            tm[2] - tm[1],
            tm[3] - tm[2],
            tm[4] - tm[3],
            tm[5] - tm[4],
            tm[6] - tm[5],
            tm[7] - tm[6],
            total - tm[7],
            total
        );
    }

    SolveOutcome {
        solution: safe_sol,
        n: final_rep.n,
        n_stage1,
        n_max_strict: prep.n_max_strict,
        waste_area: final_rep.waste_area,
        utilization: final_rep.utilization,
        elapsed_secs: start.elapsed().as_secs_f64(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem_str;

    #[test]
    fn solves_n0_diagonal_n1_and_circle_polygon_sets_with_100_percent_validity() {
        // 1. Impossible piece -> instant n = 0
        let p_n0 = read_problem_str(
            r#"{"L": 6000, "W": 1500, "pieces": [{"id": "C_BIG", "quantity": 1, "radius": 751}]}"#,
        )
        .unwrap();
        let out0 = solve_problem(
            &p_n0,
            &SolveConfig {
                time_limit_secs: 2.0,
                seed: 1,
                ..SolveConfig::default()
            },
        );
        assert_eq!(out0.n, 0);
        assert!(out0.elapsed_secs < 0.05);

        // 2. Diagonal 6040 x 80 beam inside 6000 x 1500 -> n = 1!
        let p_diag = read_problem_str(
            r#"{"L": 6000, "W": 1500, "pieces": [
              {"id": "BEAM", "quantity": 1, "vertices": [[0,0],[6040,0],[6040,80],[0,80]]}
            ]}"#,
        )
        .unwrap();
        let out_diag = solve_problem(
            &p_diag,
            &SolveConfig {
                time_limit_secs: 4.0,
                seed: 7,
                ..SolveConfig::default()
            },
        );
        assert!(out_diag.n >= 1, "expected >= 1 diagonal beam, got {}", out_diag.n);
        assert!(verify_solution(&p_diag, &out_diag.solution).valid);

        // 3. Official R1 + C1 example -> high n, 100% valid
        let p_spec = read_problem_str(
            r#"{"L": 6000, "W": 1500, "pieces": [
              {"id": "R1", "quantity": 2, "vertices": [[0,0],[60,0],[60,80],[0,80]]},
              {"id": "C1", "quantity": 1, "radius": 50}
            ]}"#,
        )
        .unwrap();
        let out_spec = solve_problem(
            &p_spec,
            &SolveConfig {
                time_limit_secs: 2.5,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        assert!(out_spec.n >= 350, "expected >= 350 sets, got {}", out_spec.n);
        assert!(verify_solution(&p_spec, &out_spec.solution).valid);
    }

    #[test]
    fn zero_slack_exact_solves_full_sheet_two_halves_and_exact_width_circles() {
        // 1. adv_06: Exact 6000 x 1500 full sheet -> n = 1, 100% utilization
        let p_full = read_problem_str(
            r#"{"L":6000,"W":1500,"pieces":[{"id":"F","quantity":1,"vertices":[[0,0],[6000,0],[6000,1500],[0,1500]]}]}"#,
        )
        .unwrap();
        let o_full = solve_problem(
            &p_full,
            &SolveConfig {
                time_limit_secs: 1.0,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        assert_eq!(o_full.n, 1);
        assert!(verify_solution(&p_full, &o_full.solution).valid);

        // 2. adv_08: Two 5999 x 749.5 halves with exact 1.0 mm gap in W = 1500 -> n = 1
        let p_halves = read_problem_str(
            r#"{"L":6000,"W":1500,"pieces":[{"id":"H","quantity":2,"vertices":[[0,0],[5999,0],[5999,749.5],[0,749.5]]}]}"#,
        )
        .unwrap();
        let o_halves = solve_problem(
            &p_halves,
            &SolveConfig {
                time_limit_secs: 1.0,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        assert_eq!(o_halves.n, 1);
        assert!(verify_solution(&p_halves, &o_halves.solution).valid);

        // 3. adv_10: Two r = 750 circles (diameter 1500 == W) -> n = 1, n_max_strict = 1, instant exit!
        let p_circ = read_problem_str(
            r#"{"L":6000,"W":1500,"pieces":[{"id":"C","quantity":2,"radius":750}]}"#,
        )
        .unwrap();
        let o_circ = solve_problem(
            &p_circ,
            &SolveConfig {
                time_limit_secs: 5.0,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        assert_eq!(o_circ.n, 1);
        assert_eq!(o_circ.n_max_strict, 1);
        assert!(o_circ.elapsed_secs < 0.5, "expected instant exit on adv_10, took {:.2}s", o_circ.elapsed_secs);
        assert!(verify_solution(&p_circ, &o_circ.solution).valid);

        // 4. Multi-piece pre-arranged zero-slack interlocking kit solved by Stage-0 identity candidate
        let p_id = read_problem_str(
            r#"{"L":200,"W":100,"gap":1.0,"pieces":[
                {"id":"LEFT_L","quantity":1,"vertices":[[0,0],[120,0],[120,49.5],[60,49.5],[60,100],[0,100]]},
                {"id":"RIGHT_L","quantity":1,"vertices":[[61,50.5],[200,50.5],[200,100],[61,100]]}
            ]}"#,
        )
        .unwrap();
        let o_id = solve_problem(
            &p_id,
            &SolveConfig {
                time_limit_secs: 0.3,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        assert!(o_id.n >= 1);
        assert!(verify_solution(&p_id, &o_id.solution).valid);
    }

    #[test]
    fn full_budget_run_still_finishes_before_deadline() {
        // Mixed concave L + circle set whose strict upper bound is far out of reach, so V11 Stage 2 keeps
        // restarting the `n + 1` level until the deadline instead of stopping early: it must still end on time.
        let prob = read_problem_str(
            r#"{"L": 900, "W": 400, "pieces": [
                {"id": "L1", "quantity": 2, "vertices": [[0,0],[120,0],[120,40],[40,40],[40,110],[0,110]]},
                {"id": "C1", "quantity": 1, "radius": 33}
            ]}"#,
        )
        .unwrap();
        // Own rayon pool: tests share the global pool, and a neighbour test holding it would delay this run's
        // parallel sections past the deadline (production runs one problem per process).
        let pool = rayon::ThreadPoolBuilder::new().num_threads(2).build().unwrap();
        for early_stop in [false, true] {
            let out = pool.install(|| {
                solve_problem(
                    &prob,
                    &SolveConfig {
                        time_limit_secs: 6.0,
                        seed: 5,
                        early_stop,
                        ..SolveConfig::default()
                    },
                )
            });
            assert!(out.n >= 1, "early_stop={early_stop}: expected n >= 1");
            assert!(
                out.elapsed_secs <= 6.5,
                "early_stop={early_stop}: overran 6 s budget: {:.2}s",
                out.elapsed_secs
            );
            assert!(verify_solution(&prob, &out.solution).valid);
        }
    }

    #[test]
    fn problem_regime_classifies_concave_kit_and_high_piece_crystal() {
        let p_concave = read_problem_str(
            r#"{"L": 2400, "W": 900, "pieces": [
                {"id": "L1", "quantity": 2, "vertices": [[0,0],[340,0],[340,80],[90,80],[90,260],[0,260]]},
                {"id": "L2", "quantity": 2, "vertices": [[0,0],[280,0],[280,70],[80,70],[80,220],[0,220]]}
            ]}"#,
        )
        .unwrap();
        let prep_c = PreparedProblem::new(p_concave);
        assert_eq!(prep_c.regime, ProblemRegime::ConcaveFragmented);
        assert!(prep_c.mean_solidity < 0.70);

        let p_crystal = read_problem_str(
            r#"{"L": 6000, "W": 1500, "pieces": [
                {"id": "R1", "quantity": 20, "vertices": [[0,0],[110,0],[110,80],[0,80]]}
            ]}"#,
        )
        .unwrap();
        let prep_h = PreparedProblem::new(p_crystal);
        assert_eq!(prep_h.regime, ProblemRegime::HighPieceCrystal);
        assert!(prep_h.mean_solidity > 0.99);
    }

    #[test]
    fn stage1_soft_cap_respects_time_limit_and_preserves_nonzero_pack() {
        let prob = read_problem_str(
            r#"{"L": 1800, "W": 900, "pieces": [
                {"id": "A", "quantity": 2, "vertices": [[0,0],[320,0],[320,90],[90,90],[90,240],[0,240]]},
                {"id": "B", "quantity": 3, "vertices": [[0,0],[180,0],[180,140],[0,140]]}
            ]}"#,
        )
        .unwrap();
        let out = solve_problem(
            &prob,
            &SolveConfig {
                time_limit_secs: 2.4,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        assert!(out.n >= 2);
        assert!(out.elapsed_secs <= 3.0, "elapsed={:.2}s", out.elapsed_secs);
        assert!(verify_solution(&prob, &out.solution).valid);
    }

    #[test]
    fn select_final_prefers_valid_over_invalid() {
        let prob = read_problem_str(
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#,
        )
        .unwrap();
        // Candidate 1 has n = 2 sets but overlapping circles (dist = 10 < 41 mm -> invalid).
        let invalid_n2 = crate::io::read_solution_str(
            r#"{"placements":[
                {"set_id":1,"piece_id":"C","center":[50,50]},
                {"set_id":2,"piece_id":"C","center":[60,50]}
            ]}"#,
        )
        .unwrap();
        // Candidate 2 is valid with n = 1.
        let valid_n1 = crate::io::read_solution_str(
            r#"{"placements":[{"set_id":1,"piece_id":"C","center":[50,50]}]}"#,
        )
        .unwrap();

        let (chosen, rep) = select_final(&prob, vec![invalid_n2, valid_n1.clone()]);
        assert!(rep.valid);
        assert_eq!(rep.n, 1);
        assert_eq!(chosen.placements, valid_n1.placements);
    }

    #[test]
    fn select_final_tie_prefers_shorter() {
        let prob = read_problem_str(
            r#"{"L": 500, "W": 300, "pieces": [{"id": "C", "quantity": 1, "radius": 20}]}"#,
        )
        .unwrap();
        let long_sol = crate::io::read_solution_str(
            r#"{"placements":[{"set_id":1,"piece_id":"C","center":[300,50]}]}"#,
        )
        .unwrap();
        let short_sol = crate::io::read_solution_str(
            r#"{"placements":[{"set_id":1,"piece_id":"C","center":[40,50]}]}"#,
        )
        .unwrap();

        let (chosen, rep) = select_final(&prob, vec![long_sol, short_sol.clone()]);
        assert!(rep.valid && rep.n == 1);
        assert_eq!(chosen.placements, short_sol.placements);
    }

    #[test]
    fn peek_does_not_clear_snapshot() {
        let ep = begin_run_epoch();
        let sol = crate::io::read_solution_str(
            r#"{"placements":[{"set_id":1,"piece_id":"C","center":[40,50]}]}"#,
        )
        .unwrap();
        let sentinel_n = usize::MAX - 7;
        publish_best(sentinel_n, &sol);

        let p1 = peek_best_snapshot_for(ep);
        let p2 = peek_best_snapshot_for(ep);
        let t1 = take_best_snapshot_for(ep);
        let after = peek_best_snapshot_for(ep);

        assert_eq!(p1.as_ref().map(|(n, _)| *n), Some(sentinel_n));
        assert_eq!(p2.as_ref().map(|(n, _)| *n), Some(sentinel_n));
        assert_eq!(t1.as_ref().map(|(n, _)| *n), Some(sentinel_n));
        assert!(after.is_none());
    }

    #[test]
    fn clockwise_input_polygon_normalizes_derived_geometry_and_preserves_procrustes_order() {
        // Concave L-shape supplied in CW vertex order: derived `clean_poly` must be CCW,
        // while output placements preserve exact CW vertex ordering for Procrustes verification.
        let cw_json = r#"{"L": 600, "W": 300, "pieces": [
            {"id": "CW_L", "quantity": 2, "vertices": [[0,0],[0,110],[40,110],[40,40],[120,40],[120,0]]}
        ]}"#;
        let prob = read_problem_str(cw_json).unwrap();
        if let Shape::Polygon { vertices } = &prob.pieces[0].shape {
            assert!(crate::geom::polygon_signed_area(vertices) < 0.0);
        }
        let prep = PreparedProblem::new(prob.clone());
        assert!(crate::geom::polygon_signed_area(&prep.pieces[0].clean_poly) > 0.0);

        let out = solve_problem(
            &prob,
            &SolveConfig {
                time_limit_secs: 0.8,
                seed: 42,
                ..SolveConfig::default()
            },
        );
        let rep = verify_solution(&prob, &out.solution);
        assert!(rep.valid, "CW verification failed: {:?}", rep.errors);
        assert!(rep.n >= 5, "expected >= 5 CW sets packed cleanly, got {}", rep.n);
    }

    #[test]
    fn full_pipeline_solves_non_1mm_gaps_validly_across_small_and_large_kerf() {
        // Includes a 32-vertex polygon (exercising `outer_surrogate` with `0.5 * s1_gap`),
        // a concave L-panel, and a circle across gap in {0.0, 0.2, 2.5, 5.0}.
        let mut poly32 = Vec::with_capacity(32);
        for k in 0..32 {
            let a = std::f64::consts::TAU * (k as f64) / 32.0;
            let r = if k % 4 == 0 { 42.0 } else { 50.0 };
            poly32.push(format!("[{:.3},{:.3}]", 55.0 + r * a.cos(), 55.0 + r * a.sin()));
        }
        let poly32_str = poly32.join(",");
        for gap in [0.0, 0.2, 2.5, 5.0] {
            let raw = format!(
                r#"{{"L": 900, "W": 360, "gap": {gap}, "pieces": [
                    {{"id": "STAR32", "quantity": 1, "vertices": [{poly32_str}]}},
                    {{"id": "L_CONC", "quantity": 2, "vertices": [[0,0],[120,0],[120,35],[35,35],[35,100],[0,100]]}},
                    {{"id": "BTN", "quantity": 2, "radius": 18}}
                ]}}"#
            );
            let prob = read_problem_str(&raw).unwrap();
            let out = solve_problem(
                &prob,
                &SolveConfig {
                    time_limit_secs: 0.9,
                    seed: 42,
                    ..SolveConfig::default()
                },
            );
            let rep = verify_solution(&prob, &out.solution);
            assert!(rep.valid, "gap={gap} invalid: {:?}", rep.errors);
            assert!(rep.n >= 4, "gap={gap} expected n >= 4 through full pipeline, got {}", rep.n);
        }
    }

    #[test]
    fn scale_profile_normalizes_thresholds_across_sheet_sizes() {
        let std_prob = read_problem_str(
            r#"{"L": 6000, "W": 1500, "pieces": [{"id": "R", "quantity": 25, "vertices": [[0,0],[80,0],[80,60],[0,60]]}]}"#,
        )
        .unwrap();
        let sp_std = ScaleProfile::from_problem(&std_prob);
        assert_eq!(sp_std.area_ratio, 1.0);
        assert_eq!(sp_std.norm_pieces(650), 650.0);
        assert_eq!(sp_std.norm_sets(18), 18.0);

        let small_roll = read_problem_str(
            r#"{"L": 4500, "W": 1100, "pieces": [{"id": "R", "quantity": 25, "vertices": [[0,0],[80,0],[80,60],[0,60]]}]}"#,
        )
        .unwrap();
        let sp_small = ScaleProfile::from_problem(&small_roll);
        assert!((sp_small.area_ratio - 0.55).abs() < 1e-12);
        // 11 sets on 4500x1100 (0.55x area) corresponds to 20 sets on 6000x1500 (> 12 -> not GiantMacroLowN).
        assert!((sp_small.norm_sets(11) - 20.0).abs() < 1e-9);

        let double_roll = read_problem_str(
            r#"{"L": 9000, "W": 2000, "pieces": [{"id": "R", "quantity": 25, "vertices": [[0,0],[80,0],[80,60],[0,60]]}]}"#,
        )
        .unwrap();
        let sp_big = ScaleProfile::from_problem(&double_roll);
        assert!((sp_big.area_ratio - 2.0).abs() < 1e-12);
        assert!((sp_big.norm_pieces(1300) - 650.0).abs() < 1e-9);
    }
}

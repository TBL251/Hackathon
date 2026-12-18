use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::cde::layout::{CdeLayout, CompiledProblem};
use crate::cde::trace_enabled;
use crate::geom::{RigidTransform, Vec2};
use crate::model::{Placement, RotationPolicy, Shape, Solution};
use crate::solver::cylinder::solve_periodic_cylinder_for_n;
use crate::solver::excavate::excavate_seams_and_tail_for_n;
use crate::solver::nfp_blf::{pack_multi_order_best, place_single_ifp_blf};
use crate::solver::profile::{SetGroup, SetProfile};
use crate::solver::sparrow_ng::{
    compact_3dof_linearized, export_verified_solution, solve_level_sparrow_ng,
};
use crate::solver::{
    build_instance, instances_to_solution, PlacedInstance, PreparedProblem, STAGE2_SHEET_MARGIN,
};
use crate::verifier::verify_solution;

/// Hard instance ceiling matching `lattice::LATTICE_MAX_PIECES` so micro-circle fast-paths stay memory-bounded.
const FASTPATH_MAX_INSTANCES: usize = 1_000_000;

#[inline]
fn cancelled(cancel: Option<&AtomicBool>) -> bool {
    cancel.is_some_and(|c| c.load(Ordering::Relaxed))
}

/// Layer-0 Fast-Path A: Exact Hexagonal Staggered Circle Packer for pure single-type circle problems
/// (e.g. `r = 1 mm` micro-circles where general lattice row-clamping leaves 70% of theoretical hex capacity unused).
/// When `need > LATTICE_SEQ_PIECES` (`> 100k` circles, e.g. `adv_01` 1M circles), emits `Solution` directly
/// without allocating `1.4 GB` of `Vec<PlacedInstance>`.
pub fn try_pure_uniform_circle_hex_fastpath_solution(
    prep: &PreparedProblem,
    cancel: Option<&AtomicBool>,
) -> Option<(usize, f64, Solution, Vec<PlacedInstance>)> {
    if prep.pieces.len() != 1
        || !prep.problem.constraints.defect_zones.is_empty()
        || cancelled(cancel)
    {
        return None;
    }
    let qty = prep.problem.pieces[0].quantity;
    if qty == 0 {
        return None;
    }
    let Shape::Circle { radius } = prep.problem.pieces[0].shape else {
        return None;
    };
    let r = radius;
    let l = prep.problem.length;
    let w = prep.problem.width;
    let margin = STAGE2_SHEET_MARGIN;
    if 2.0 * r > l - 2.0 * margin || 2.0 * r > w - 2.0 * margin {
        return None;
    }

    let pitch = 2.0 * r + prep.problem.constraints.gap.max(0.0) + 1e-4;
    let row_step = pitch * 0.866_025_403_784_438_6; // sqrt(3)/2

    let count_hex = |along_x: bool| -> usize {
        let (major_span, minor_span) = if along_x { (l, w) } else { (w, l) };
        let usable_minor = (minor_span - 2.0 * (r + margin)).max(-1.0);
        if usable_minor < 0.0 {
            return 0;
        }
        let n_rows = ((usable_minor / row_step).floor() as usize) + 1;
        let usable_major = (major_span - 2.0 * (r + margin)).max(-1.0);
        if usable_major < 0.0 {
            return 0;
        }
        let even_cols = ((usable_major / pitch).floor() as usize) + 1;
        let odd_cols = if usable_major >= 0.5 * pitch {
            (((usable_major - 0.5 * pitch) / pitch).floor() as usize) + 1
        } else {
            0
        };
        let n_even = n_rows.div_ceil(2);
        let n_odd = n_rows / 2;
        n_even * even_cols + n_odd * odd_cols
    };

    let cap_x = count_hex(true);
    let cap_y = count_hex(false);
    let along_x = cap_x >= cap_y;
    let max_circles = cap_x.max(cap_y).min(FASTPATH_MAX_INSTANCES);
    let n_sets = (max_circles / qty).min(prep.n_max_strict);
    if n_sets == 0 {
        return None;
    }

    let need = n_sets * qty;
    let (major_span, minor_span) = if along_x { (l, w) } else { (w, l) };
    let usable_minor = (minor_span - 2.0 * (r + margin)).max(0.0);
    let n_rows = ((usable_minor / row_step).floor() as usize) + 1;

    let mut coords: Vec<(f64, f64)> = Vec::with_capacity(max_circles.min(need + n_rows * 2));
    if along_x {
        let max_cols = (((major_span - 2.0 * (r + margin)) / pitch).floor() as usize) + 1;
        'outer_x: for col in 0..max_cols {
            for row in 0..n_rows {
                let shift = if row % 2 == 1 { 0.5 * pitch } else { 0.0 };
                let cx = r + margin + (col as f64) * pitch + shift;
                let cy = r + margin + (row as f64) * row_step;
                if cx + r <= l - margin && cy + r <= w - margin {
                    coords.push((cx, cy));
                    if coords.len() >= need {
                        break 'outer_x;
                    }
                }
            }
        }
    } else {
        for col_row in 0..n_rows {
            let cx = r + margin + (col_row as f64) * row_step;
            if cx + r > l - margin {
                break;
            }
            let shift = if col_row % 2 == 1 { 0.5 * pitch } else { 0.0 };
            let mut row_k = 0usize;
            loop {
                let cy = r + margin + (row_k as f64) * pitch + shift;
                if cy + r > w - margin {
                    break;
                }
                coords.push((cx, cy));
                if coords.len() >= need {
                    break;
                }
                row_k += 1;
            }
            if coords.len() >= need {
                break;
            }
        }
    }
    if coords.len() < need {
        return None;
    }

    let used_max_x = coords
        .iter()
        .take(need)
        .map(|&(cx, _)| cx + r)
        .fold(0.0_f64, f64::max);

    if need > crate::solver::lattice::LATTICE_SEQ_PIECES {
        let spec = &prep.problem.pieces[0];
        let mut placements = Vec::with_capacity(need);
        for (idx, &(cx, cy)) in coords.iter().take(need).enumerate() {
            let set_id = (idx / qty) + 1;
            placements.push(Placement::from_transform_rounded(
                set_id,
                spec,
                RigidTransform::new(0.0, cx, cy),
            ));
        }
        drop(coords);
        return Some((n_sets, used_max_x, Solution { placements }, Vec::new()));
    }

    let mut out = Vec::with_capacity(need);
    for (idx, &(cx, cy)) in coords.iter().take(need).enumerate() {
        let set_id = (idx / qty) + 1;
        out.push(build_instance(
            prep,
            0,
            set_id,
            RigidTransform::new(0.0, cx, cy),
        ));
    }
    let sol = instances_to_solution(prep, &out);
    Some((n_sets, used_max_x, sol, out))
}

pub fn try_pure_uniform_circle_hex_fastpath(
    prep: &PreparedProblem,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<PlacedInstance>> {
    let (n_sets, _, sol, insts) = try_pure_uniform_circle_hex_fastpath_solution(prep, cancel)?;
    if !insts.is_empty() {
        return Some(insts);
    }
    let qty = prep.problem.pieces[0].quantity.max(1);
    let mut out = Vec::with_capacity(n_sets * qty);
    for (idx, pl) in sol.placements.iter().enumerate() {
        if let crate::model::PlacedShape::Circle { center } = pl.shape {
            out.push(build_instance(
                prep,
                0,
                (idx / qty) + 1,
                RigidTransform::new(0.0, center.x, center.y),
            ));
        }
    }
    Some(out)
}

/// Layer-0 Fast-Path B: Sheet-Spanning Diagonal Beam / Needle Tiler (`max_dim > sheet_w`, e.g. `6150 x 4 mm` needles).
/// Finds the exact feasible diagonal angle window around the sheet diagonal, stacks parallel needles tightly
/// along the valid translation corridor, and tucks any secondary small pieces into the two open triangular corners.
pub fn try_diagonal_needle_fastpath(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<PlacedInstance>> {
    if profile.max_dim_over_w <= 1.002
        || !compiled.defects.is_empty()
        || profile.is_discrete_rot
        || cancelled(cancel)
    {
        return None;
    }

    let sheet_l = compiled.sheet_l;
    let sheet_w = compiled.sheet_w;
    let margin = compiled.sheet_margin;

    // Identify the primary oversized needle spec
    let needle_spec = (0..prep.pieces.len()).max_by(|&a, &b| {
        prep.pieces[a]
            .bounding_radius
            .total_cmp(&prep.pieces[b].bounding_radius)
    })?;
    if compiled.pieces[needle_spec].is_circle {
        return None;
    }

    // Fine angle sweep around both sheet diagonals (`atan2(W, L)` and `PI - atan2(W, L)` aligned to longest hull edge)
    let base_angs = &prep.pieces[needle_spec].candidate_angles;
    let mut best_cde: Option<(usize, CdeLayout<'_>)> = None;

    for &cand_base in base_angs.iter().take(6) {
        if cancelled(cancel) || Instant::now() >= deadline {
            break;
        }
        for step_mrad in (-18i32..=18).step_by(2) {
            let theta = (cand_base + (step_mrad as f64) * 0.001).rem_euclid(std::f64::consts::TAU);
            let entry = compiled.pieces[needle_spec].entry_at_angle(theta);
            let rw = entry.raw_aabb.max_x - entry.raw_aabb.min_x;
            let rh = entry.raw_aabb.max_y - entry.raw_aabb.min_y;
            if rw > sheet_l - 2.0 * margin || rh > sheet_w - 2.0 * margin {
                continue;
            }

            // Valid translation rectangle `[lo_x..hi_x] x [lo_y..hi_y]` for the needle pivot
            let lo_x = margin - entry.raw_aabb.min_x;
            let hi_x = (sheet_l - margin) - entry.raw_aabb.max_x;
            let lo_y = margin - entry.raw_aabb.min_y;
            let hi_y = (sheet_w - margin) - entry.raw_aabb.max_y;
            if lo_x > hi_x || lo_y > hi_y {
                continue;
            }

            // Greedy 2D corner-to-corner parallel stacking inside `[lo_x..hi_x] x [lo_y..hi_y]`
            let mut needle_pivots: Vec<(f32, f32)> = Vec::new();
            let mut cde = CdeLayout::new(compiled, 256, sheet_l, None);
            // Walk diagonally across the feasible box `(lo_x, hi_y) -> (hi_x, lo_y)` and `(lo_x, lo_y) -> (hi_x, hi_y)`
            let nx_steps = 48usize;
            let ny_steps = 48usize;
            for ix in 0..=nx_steps {
                let fx = if nx_steps > 0 {
                    (ix as f32) / (nx_steps as f32)
                } else {
                    0.0
                };
                let px = lo_x + fx * (hi_x - lo_x);
                for iy in 0..=ny_steps {
                    let fy = if ny_steps > 0 {
                        (iy as f32) / (ny_steps as f32)
                    } else {
                        0.0
                    };
                    let py = lo_y + fy * (hi_y - lo_y);
                    if !cde.collides_entry(&entry, px, py, None) {
                        cde.push_angle(needle_spec, 1, theta, px, py);
                        needle_pivots.push((px, py));
                    }
                }
            }

            let needle_qty = prep.problem.pieces[needle_spec].quantity.max(1);
            let max_n = (needle_pivots.len() / needle_qty).min(prep.n_max_strict);
            if max_n == 0 || best_cde.as_ref().is_some_and(|(bn, _)| max_n <= *bn) {
                continue;
            }

            // Rebuild clean `max_n` complete sets (assigning proper `set_id` + packing any secondary specs into open corners)
            let mut full_cde =
                CdeLayout::new(compiled, max_n * prep.pieces_per_set, sheet_l, None);
            for (k, &(px, py)) in needle_pivots.iter().take(max_n * needle_qty).enumerate() {
                let set_id = (k / needle_qty) + 1;
                full_cde.push_angle(needle_spec, set_id, theta, px, py);
            }
            let mut all_secondary_ok = true;
            'sec: for set_id in 1..=max_n {
                for (s, sp) in prep.problem.pieces.iter().enumerate() {
                    if s == needle_spec {
                        continue;
                    }
                    for _ in 0..sp.quantity {
                        if place_single_ifp_blf(&mut full_cde, profile, s, set_id, 0.0, 8)
                            .is_none()
                        {
                            all_secondary_ok = false;
                            break 'sec;
                        }
                    }
                }
            }
            if all_secondary_ok && full_cde.is_strictly_feasible() {
                best_cde = Some((max_n, full_cde));
            }
        }
    }

    let (best_n, cde) = best_cde?;
    export_verified_solution(&cde, prep, best_n).map(|(insts, _)| insts)
}

/// Layer-0 / Pre-Stage1 Fast-CDE Quick Probe (`<= 450 ms`):
/// Immediately solves rectangular corner-snap sets (`rect_area_share >= 0.55`), Finals defect-zone problems,
/// and small heterogeneous sets (`n_est <= 10`) using `IFP+NFP Multi-Order BLF + 3-DOF Compaction`.
pub fn try_fast_cde_blf_probe(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    floor_n: usize,
    deadline: Instant,
    cancel: Option<&AtomicBool>,
) -> Option<Vec<PlacedInstance>> {
    if cancelled(cancel) || Instant::now() >= deadline {
        return None;
    }
    let should_probe = !compiled.defects.is_empty()
        || profile.rect_area_share >= 0.72
        || (compiled.safe_gap - 1.0005).abs() > 1e-4;
    if !should_probe {
        return None;
    }

    let sheet_l = compiled.sheet_l;
    let mut best_insts: Option<Vec<PlacedInstance>> = None;
    let mut n_try = floor_n.max(1);
    let cap_n = prep.n_max_strict.min(48);

    while n_try <= cap_n && !cancelled(cancel) && Instant::now() < deadline {
        let Some(mut cde) = pack_multi_order_best(
            compiled,
            profile,
            prep,
            n_try,
            sheet_l,
            true,
            deadline,
            cancel,
        ) else {
            break;
        };
        compact_3dof_linearized(
            &mut cde,
            !profile.is_discrete_rot,
            4,
            deadline,
            cancel,
        );
        if cde.used_max_x() <= sheet_l && cde.is_strictly_feasible() {
            if let Some((insts, _)) = export_verified_solution(&cde, prep, n_try) {
                best_insts = Some(insts);
                n_try += 1;
                continue;
            }
        }
        break;
    }
    best_insts
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum BanditArm {
    SparrowNgFreeForm = 0,
    PeriodicCylinder = 1,
    SeamTailExcavate = 2,
}

impl BanditArm {
    pub fn name(self) -> &'static str {
        match self {
            Self::SparrowNgFreeForm => "SparrowNG",
            Self::PeriodicCylinder => "PeriodicCylinder",
            Self::SeamTailExcavate => "SeamExcavate",
        }
    }
}

/// Two-way progress & compressed-layout bridge between V13 `Fast-CDE` workers and Stage 2 `LevelShared`.
#[derive(Clone, Copy, Default)]
pub struct BanditSharedBridge<'a> {
    pub fetch_shortest_prev: Option<&'a (dyn Fn() -> Option<Vec<PlacedInstance>> + Sync)>,
    pub publish_shortest_prev: Option<&'a (dyn Fn(Vec<PlacedInstance>) + Sync)>,
    pub report_shrink_progress: Option<&'a (dyn Fn(f64) + Sync)>,
}

/// Lock-free shared Bandit scoreboard across worker threads for a single `n_target` level.
pub struct BanditLevelState {
    pulls: [AtomicU32; 3],
    /// Best progress score (`10_000` * progress ratio in `[0.5..1.0]`) per arm.
    best_score_bp: [AtomicU64; 3],
}

impl BanditLevelState {
    pub fn new(profile: &SetProfile, n_target: usize, has_close_crystal: bool, has_defects: bool) -> Self {
        let group = profile.classify_group(n_target);
        let (p_sparrow, p_cyl, p_exc) = match group {
            SetGroup::FinalsOrSpecial => (9600u64, 1000, if has_close_crystal { 8200 } else { 7000 }),
            SetGroup::GiantMacroLowN => (
                9500,
                if !has_defects && n_target >= 4 { 8600 } else { 1000 },
                if has_close_crystal { 8900 } else { 7400 },
            ),
            SetGroup::CrystalBand | SetGroup::UltraDense650 => {
                // Pure crystal band & 650+ ultra-dense: Seam & Tail Excavation + Warm Sparrow-NG lead; Cylinder disabled!
                (8600, 0, 9700)
            }
            SetGroup::DeepConcave => (
                8900,
                if (6..=18).contains(&n_target) { 9400 } else { 1000 },
                if has_close_crystal { 9300 } else { 8300 },
            ),
            SetGroup::BalancedHetero => (
                8800,
                if (6..=16).contains(&n_target) && !has_close_crystal {
                    8500
                } else {
                    1000
                },
                if has_close_crystal { 9500 } else { 8600 },
            ),
        };

        Self {
            pulls: [AtomicU32::new(0), AtomicU32::new(0), AtomicU32::new(0)],
            best_score_bp: [
                AtomicU64::new(p_sparrow),
                AtomicU64::new(p_cyl),
                AtomicU64::new(p_exc),
            ],
        }
    }

    pub fn select_arm(
        &self,
        profile: &SetProfile,
        worker_id: usize,
        round: u32,
        n_target: usize,
        has_prev_or_seed: bool,
        has_defects: bool,
    ) -> BanditArm {
        let group = profile.classify_group(n_target);
        let total_pcs = n_target * profile.pieces_per_set;
        let allow_cyl = !has_defects
            && (4..=18).contains(&n_target)
            && total_pcs <= 420
            && !matches!(
                group,
                SetGroup::FinalsOrSpecial | SetGroup::CrystalBand | SetGroup::UltraDense650
            );
        let allow_exc = has_prev_or_seed && n_target >= 2;

        // First round dispatches directly to each group's highest-yield specialized engine!
        if round == 0 {
            return match group {
                SetGroup::CrystalBand | SetGroup::UltraDense650 if allow_exc => {
                    BanditArm::SeamTailExcavate
                }
                SetGroup::GiantMacroLowN => {
                    if worker_id <= 1 || !allow_exc {
                        BanditArm::SparrowNgFreeForm
                    } else {
                        BanditArm::SeamTailExcavate
                    }
                }
                SetGroup::DeepConcave => {
                    if allow_cyl && worker_id.is_multiple_of(2) {
                        BanditArm::PeriodicCylinder
                    } else if allow_exc {
                        BanditArm::SeamTailExcavate
                    } else {
                        BanditArm::SparrowNgFreeForm
                    }
                }
                SetGroup::BalancedHetero => {
                    if allow_exc && worker_id <= 2 {
                        BanditArm::SeamTailExcavate
                    } else {
                        BanditArm::SparrowNgFreeForm
                    }
                }
                _ => BanditArm::SparrowNgFreeForm,
            };
        }

        // UCB-style selection combining best measured score + exploration bonus
        let total_pulls = (self.pulls[0].load(Ordering::Relaxed)
            + self.pulls[1].load(Ordering::Relaxed)
            + self.pulls[2].load(Ordering::Relaxed))
        .max(1) as f64;

        let mut best_arm = BanditArm::SparrowNgFreeForm;
        let mut best_ucb = f64::NEG_INFINITY;
        for (idx, arm) in [
            BanditArm::SparrowNgFreeForm,
            BanditArm::PeriodicCylinder,
            BanditArm::SeamTailExcavate,
        ]
        .into_iter()
        .enumerate()
        {
            if arm == BanditArm::PeriodicCylinder && !allow_cyl {
                continue;
            }
            if arm == BanditArm::SeamTailExcavate && !allow_exc {
                continue;
            }
            let n_i = self.pulls[idx].load(Ordering::Relaxed) as f64;
            let base = (self.best_score_bp[idx].load(Ordering::Relaxed) as f64) / 10_000.0;
            let ucb = base + 0.14 * (total_pulls.ln() / (n_i + 1.0)).sqrt();
            if ucb > best_ucb {
                best_ucb = ucb;
                best_arm = arm;
            }
        }
        best_arm
    }

    pub fn record_outcome(&self, arm: BanditArm, won: bool) {
        let idx = arm as usize;
        self.pulls[idx].fetch_add(1, Ordering::Relaxed);
        if won {
            self.best_score_bp[idx].store(10_000, Ordering::Relaxed);
        } else {
            // Slight decay on failed pull so sibling arms get rotated in
            let cur = self.best_score_bp[idx].load(Ordering::Relaxed);
            self.best_score_bp[idx].store((cur * 97) / 100, Ordering::Relaxed);
        }
    }
}

/// Runs deep epoch-synchronized V13 `Fast-CDE` engines (`Sparrow-NG` with warm-start, `Periodic k-Set Cylinder`,
/// `2-Seam & Tail Excavation`) on one worker thread until `stop_flag` (`epoch_stop` / `found_valid`) triggers or `deadline` expires.
#[allow(clippy::too_many_arguments)]
pub fn run_v13_bandit_worker(
    compiled: &CompiledProblem,
    profile: &SetProfile,
    prep: &PreparedProblem,
    bandit: &BanditLevelState,
    bridge: BanditSharedBridge<'_>,
    prev_layout: &[PlacedInstance],
    lattice_seeds: &[(f64, Vec<PlacedInstance>)],
    n_target: usize,
    epoch: u64,
    worker_id: usize,
    base_seed: u64,
    deadline: Instant,
    stop_flag: &AtomicBool,
    global_cancel: Option<&AtomicBool>,
) -> Option<(BanditArm, Vec<PlacedInstance>, Solution)> {
    let has_defects = !compiled.defects.is_empty();
    let has_prev_or_seed = !prev_layout.is_empty() || !lattice_seeds.is_empty();
    let group = profile.classify_group(n_target);
    let mut round = 0u32;
    let should_abort = || {
        stop_flag.load(Ordering::Relaxed)
            || global_cancel.is_some_and(|c| c.load(Ordering::Relaxed))
    };

    while !should_abort() && Instant::now() + Duration::from_millis(60) < deadline {
        let rem = deadline.saturating_duration_since(Instant::now()).as_secs_f64();
        let arm = bandit.select_arm(
            profile,
            worker_id,
            round,
            n_target,
            has_prev_or_seed,
            has_defects,
        );
        // Deep uninterrupted slices (`14..24s`, or `8.5s` focused probe for PeriodicCylinder) so 300..900-piece layouts converge!
        let slice_secs = if arm == BanditArm::PeriodicCylinder {
            (rem * 0.40).clamp(5.0, 9.0).min(rem)
        } else if rem <= 18.0 {
            rem
        } else {
            (rem * 0.62).clamp(14.0, 24.0)
        };
        let slice_dl = (Instant::now() + Duration::from_secs_f64(slice_secs)).min(deadline);
        let seed = base_seed
            ^ ((worker_id as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15))
            ^ ((round as u64 + 1).wrapping_mul(0xBF58_476D_1CE4_E5B9));

        let res = match arm {
            BanditArm::SparrowNgFreeForm => {
                // On even rounds (and worker_id <= 1 on GiantMacroLowN), warm-start from tightest extended crystal seed (`<= 1.12 * L`)!
                let warm_cap = if group == SetGroup::GiantMacroLowN {
                    prep.problem.length * 1.12
                } else {
                    prep.problem.length * 1.095
                };
                let use_warm = round.is_multiple_of(2)
                    && !(group == SetGroup::GiantMacroLowN && worker_id >= 3);
                let warm_seed = if use_warm && !lattice_seeds.is_empty() {
                    let idx = ((epoch as usize) + (round as usize / 2)) % lattice_seeds.len();
                    lattice_seeds
                        .get(idx)
                        .filter(|(mx, _)| *mx <= warm_cap)
                        .map(|(_, s)| s.as_slice())
                } else {
                    None
                };
                solve_level_sparrow_ng(
                    compiled,
                    profile,
                    prep,
                    warm_seed,
                    n_target,
                    seed,
                    slice_dl,
                    Some(stop_flag),
                )
            }
            BanditArm::PeriodicCylinder => solve_periodic_cylinder_for_n(
                compiled,
                profile,
                prep,
                n_target,
                seed,
                slice_dl,
                Some(stop_flag),
            ),
            BanditArm::SeamTailExcavate => {
                // Pull freshest compressed `(n_target - 1)` layout from `LevelShared::shortest_prev` if Compress improved it!
                let live_prev = bridge.fetch_shortest_prev.and_then(|f| f());
                let eff_prev: &[PlacedInstance] = live_prev.as_deref().unwrap_or(prev_layout);
                let seed_idx = if lattice_seeds.is_empty() {
                    0
                } else {
                    ((epoch as usize) + (round as usize)) % lattice_seeds.len()
                };
                let ext_seed = lattice_seeds
                    .get(seed_idx)
                    .filter(|(mx, _)| *mx <= prep.problem.length * 1.10);
                let chosen_seed: &[PlacedInstance] = match (ext_seed, eff_prev.is_empty()) {
                    (Some((_, s)), _) if round.is_multiple_of(2) || eff_prev.is_empty() => {
                        s.as_slice()
                    }
                    (_, false) => eff_prev,
                    (Some((_, s)), true) => s.as_slice(),
                    _ => &[],
                };
                excavate_seams_and_tail_for_n(
                    compiled,
                    profile,
                    prep,
                    chosen_seed,
                    n_target,
                    seed,
                    slice_dl,
                    Some(stop_flag),
                    bridge.publish_shortest_prev,
                    bridge.report_shrink_progress,
                )
            }
        };

        bandit.record_outcome(arm, res.is_some());
        if let Some((insts, sol)) = res {
            if trace_enabled() {
                eprintln!(
                    "[trace] v13_bandit WIN n={} arm={} worker={} round={}",
                    n_target,
                    arm.name(),
                    worker_id,
                    round
                );
            }
            return Some((arm, insts, sol));
        }
        round += 1;
    }
    None
}

/// Decides whether Stage 2 worker `w_id` (out of `num_workers`) should run V13.2's specialized `Exact-CDE` engine
/// while strictly preserving 4/4 V12 workers in `epoch == 0` when a tight crystal seed (`<= 1.065 * L`) exists on 4-vCPU CI.
#[allow(clippy::too_many_arguments)]
pub fn should_route_worker_to_v13_bandit(
    profile: &SetProfile,
    w_id: usize,
    num_workers: usize,
    n_target: usize,
    epoch: u64,
    has_lattice_seed: bool,
    has_very_close_crystal: bool,
    prev_len: f64,
    sheet_l: f64,
) -> bool {
    let group = profile.classify_group(n_target);
    if group == SetGroup::FinalsOrSpecial {
        // Without defect zones keep V12 slots (incl. the `StripShrink` band) even when no lattice seed exists:
        // Sparrow-NG alone stalls on sheet-length beams (`stress_36`: 4 sets at 0 evals/s vs 8 with V12, P2-D1).
        let all_bandit = !has_lattice_seed && profile.defect_area_ratio > 0.0;
        return if num_workers <= 5 {
            w_id > 0 || all_bandit
        } else if has_lattice_seed || all_bandit {
            w_id % 5 != 0 || all_bandit
        } else {
            w_id % 5 == 1 || w_id % 5 == 4
        };
    }
    if num_workers == 1 {
        return epoch > 0 || !has_very_close_crystal;
    }
    if num_workers <= 5 {
        let _ = (prev_len, sheet_l);
        if w_id != 1 {
            return false;
        }
        // 4-vCPU Superset Guard: when a tight crystal lattice seed (`<= 1.048 * L`) is present on
        // `SetGroup::CrystalBand`, keep 4/4 V12 workers (`LatticeSeed` + `2x StripShrink` + `Compress`) in `epoch == 0`
        // and rotate `w_id == 1` to V13.2 in `epoch >= 1` on full-budget runs when V12 stalls.
        // All other groups (`BalancedHetero`, `UltraDense650`, `GiantMacroLowN`, `DeepConcave`) run V13.2 on `w_id == 1` from `epoch == 0`.
        if epoch == 0 && has_very_close_crystal && group == SetGroup::CrystalBand {
            return false;
        }
        return true;
    }

    // Contest / desktop multi-core (`num_workers >= 6`): never steal the top `Compress` worker slot(s)!
    let reserved_compress = if num_workers >= 12 { 2 } else { 1 };
    if w_id + reserved_compress >= num_workers {
        return false;
    }
    let _ = RotationPolicy::Continuous;
    let _ = Vec2::ZERO;
    let _ = instances_to_solution;
    let _ = verify_solution;
    match group {
        SetGroup::CrystalBand => w_id % 3 == 1,
        SetGroup::UltraDense650 => w_id % 5 == 1 || w_id % 5 == 3,
        SetGroup::GiantMacroLowN | SetGroup::DeepConcave => w_id % 2 == 1,
        SetGroup::BalancedHetero | SetGroup::FinalsOrSpecial => w_id % 5 == 1 || w_id % 5 == 4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Constraints, PieceSpec, Problem};
    use crate::solver::STAGE2_SAFE_GAP;

    #[test]
    fn layer0_pure_circle_hex_fastpath_packs_micro_circles_near_hex_limit() {
        // 300 x 120 sheet, r=1, gap=1 -> pitch ~3 mm, row_step ~2.6 mm -> ~100 x 46 = ~4,600 circles -> >= 110 sets of 40!
        let prob = Problem {
            length: 300.0,
            width: 120.0,
            pieces: vec![PieceSpec {
                id: "C".into(),
                quantity: 40,
                shape: Shape::Circle { radius: 1.0 },
            }],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob.clone());
        let insts =
            try_pure_uniform_circle_hex_fastpath(&prep, None).expect("hex fast-path must fire");
        let sol = instances_to_solution(&prep, &insts);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid, "errs={:?}", rep.errors);
        assert!(rep.n >= 110, "expected >= 110 hex sets, got {}", rep.n);
    }

    #[test]
    fn layer0_diagonal_needle_fastpath_packs_multiple_6150mm_needles_in_6000x1500() {
        let prob = Problem {
            length: 6000.0,
            width: 1500.0,
            pieces: vec![PieceSpec {
                id: "NEEDLE".into(),
                quantity: 1,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(6150.0, 0.0),
                        Vec2::new(6150.0, 4.0),
                        Vec2::new(0.0, 4.0),
                    ],
                },
            }],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob.clone());
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);
        let insts = try_diagonal_needle_fastpath(
            &compiled,
            &profile,
            &prep,
            Instant::now() + Duration::from_secs(3),
            None,
        )
        .expect("diagonal needle fast-path must solve 6150x4 in 6000x1500");
        let sol = instances_to_solution(&prep, &insts);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid, "errs={:?}", rep.errors);
        assert!(
            rep.n >= 10,
            "expected >= 10 parallel diagonal needles in fast-path, got {}",
            rep.n
        );
    }

    #[test]
    fn epoch_stop_terminates_bandit_worker_under_200ms() {
        let prob = Problem {
            length: 500.0,
            width: 300.0,
            pieces: vec![PieceSpec {
                id: "IMP".into(),
                quantity: 4,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(220.0, 0.0),
                        Vec2::new(220.0, 140.0),
                        Vec2::new(0.0, 140.0),
                    ],
                },
            }],
            constraints: Constraints::default(),
        };
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let profile = SetProfile::analyze(&prep, &compiled);
        let bandit = BanditLevelState::new(&profile, 3, false, false);
        let epoch_stop = std::sync::Arc::new(AtomicBool::new(false));
        let stop_clone = std::sync::Arc::clone(&epoch_stop);
        let t0 = Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(80));
            stop_clone.store(true, Ordering::Release);
        });
        let res = run_v13_bandit_worker(
            &compiled,
            &profile,
            &prep,
            &bandit,
            BanditSharedBridge::default(),
            &[],
            &[],
            3,
            0,
            1,
            42,
            Instant::now() + Duration::from_secs(10),
            &epoch_stop,
            None,
        );
        let elapsed = t0.elapsed();
        assert!(res.is_none());
        assert!(
            elapsed < Duration::from_millis(280),
            "bandit worker must exit <200ms after epoch_stop triggers (total elapsed {:?})",
            elapsed
        );
    }
}

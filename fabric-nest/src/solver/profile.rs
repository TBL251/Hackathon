use std::f64::consts::{FRAC_PI_2, PI, TAU};

use crate::cde::layout::CompiledProblem;
use crate::cde::rot_bank::Aabbf;
use crate::geom::offset::convex_hull;
use crate::geom::{polygon_area, Aabb, Vec2};
use crate::model::{RotationPolicy, Shape};
use crate::solver::PreparedProblem;

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum PieceRole {
    /// Load-bearing structural pieces (~88% cumulative set area) packed first.
    MacroSkeleton,
    /// Elongated narrow strips (`aspect >= 3.5`, thin width) prioritized into top/bottom sheet boundary corridors.
    CorridorStrip,
    /// Small accessory pieces & small mixed-set circles injected into residual interior cavities at ~0 strip cost.
    CavityFiller,
}

/// Pure-geometry 5-archetype classifier (plus Finals/Special override) driving V13.1 per-group pipelines.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum SetGroup {
    FinalsOrSpecial,
    GiantMacroLowN,
    CrystalBand,
    UltraDense650,
    DeepConcave,
    BalancedHetero,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum OrderingKind {
    AreaDesc,
    SpanDesc,
    DifficultyDesc,
    DominantAnchorFirst,
}

pub const ALL_ORDERINGS: [OrderingKind; 4] = [
    OrderingKind::AreaDesc,
    OrderingKind::SpanDesc,
    OrderingKind::DifficultyDesc,
    OrderingKind::DominantAnchorFirst,
];

#[derive(Copy, Clone, Debug)]
pub struct SoftClusterMember {
    pub spec_idx: u16,
    pub rot_idx: u16,
    /// Pivot offset relative to the cluster anchor `(0, 0)`.
    pub dx: f32,
    pub dy: f32,
}

/// Pre-validated Fast-CDE collision-free compound motif (2..4 pieces: curved-arc spoon stack, `180°` self-pair,
/// or heterogeneous `MacroCluster`). Stays grouped during initial seed / early Exploration and dissolves into
/// independent pieces during Compression / Excavation so right tails never jam.
#[derive(Clone, Debug)]
pub struct SoftCluster {
    pub members: Vec<SoftClusterMember>,
    pub raw_aabb: Aabbf,
    pub total_area: f64,
    pub fill_ratio: f64,
}

/// Five-dimension geometric fingerprint & per-set placement strategy profile (`< 2 ms`, zero filename dependency).
#[derive(Clone, Debug)]
pub struct SetProfile {
    pub num_types: usize,
    pub pieces_per_set: usize,
    pub scale: crate::solver::ScaleProfile,
    pub set_area: f64,
    pub u_per_set: f64,
    pub n_est: usize,
    pub max_dim_over_w: f64,
    pub size_ratio: f64,
    pub top1_share: f64,
    pub top2_share: f64,
    pub dominant_spec: usize,
    pub area_entropy: f64,
    pub weighted_solidity: f64,
    pub concave_area_share: f64,
    pub filler_area_share: f64,
    pub arc_area_share: f64,
    pub strip_area_share: f64,
    pub rect_area_share: f64,
    pub circle_area_share: f64,
    pub mixed_circle_poly: bool,
    pub pure_circles: bool,
    pub qty2_share: f64,
    pub defect_area_ratio: f64,
    pub is_discrete_rot: bool,
    pub roles: Vec<PieceRole>,
    pub has_fillers: bool,
    pub has_corridors: bool,
    /// Per-piece-type priority rotation indices into `CompiledPiece::rot_bank`.
    pub preferred_rots: Vec<Vec<u16>>,
    /// Ranked collision-free soft clusters available for one set.
    pub soft_clusters: Vec<SoftCluster>,
}

fn min_mbr_dims(pts: &[Vec2]) -> (f64, f64, f64) {
    let hull = convex_hull(pts);
    if hull.len() < 3 {
        let b = Aabb::from_points(pts);
        let w = b.width().max(1e-6);
        let h = b.height().max(1e-6);
        return (w.max(h), w.min(h), w * h);
    }
    let m = hull.len();
    let stride = (m / 24).max(1);
    let mut best_a = f64::INFINITY;
    let mut best_lw = (1.0, 1.0);
    for i in (0..m).step_by(stride) {
        let e = hull[(i + 1) % m] - hull[i];
        let l = e.norm();
        if l <= 1e-9 {
            continue;
        }
        let ux = e.x / l;
        let uy = e.y / l;
        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for &p in &hull {
            let u = p.x * ux + p.y * uy;
            let v = -p.x * uy + p.y * ux;
            min_u = min_u.min(u);
            max_u = max_u.max(u);
            min_v = min_v.min(v);
            max_v = max_v.max(v);
        }
        let du = (max_u - min_u).max(1e-6);
        let dv = (max_v - min_v).max(1e-6);
        if du * dv < best_a {
            best_a = du * dv;
            best_lw = (du.max(dv), du.min(dv));
        }
    }
    (best_lw.0, best_lw.1, best_a)
}

impl SetProfile {
    pub fn analyze(prep: &PreparedProblem, compiled: &CompiledProblem) -> Self {
        let prob = &prep.problem;
        let num_types = prob.pieces.len();
        let pieces_per_set = prep.pieces_per_set.max(1);
        let set_area = prob.set_area().max(1.0);
        let sheet_area = prob.sheet_area().max(1.0);
        let sheet_w = prob.width.max(1.0);
        let u_per_set = set_area / sheet_area;
        let n_est = ((0.835 / u_per_set).floor() as usize)
            .clamp(1, prep.n_max_strict.max(1));

        let mut max_single_a = 0.0_f64;
        let mut min_single_a = f64::INFINITY;
        let mut max_dim = 0.0_f64;
        let mut hull_sum = 0.0_f64;
        let mut concave_area = 0.0_f64;
        let mut arc_area = 0.0_f64;
        let mut strip_area = 0.0_f64;
        let mut rect_area = 0.0_f64;
        let mut circ_area = 0.0_f64;
        let mut qty2_area = 0.0_f64;
        let mut n_circ_types = 0usize;
        let mut n_poly_types = 0usize;

        let mut spec_dims: Vec<(f64, f64, f64, f64)> = Vec::with_capacity(num_types); // (bl, bw, sol, fill_mbr)
        let mut type_shares: Vec<(f64, usize)> = Vec::with_capacity(num_types);

        for (i, sp) in prob.pieces.iter().enumerate() {
            let a = prep.pieces[i].area.max(1e-6);
            let q = sp.quantity as f64;
            let tot = a * q;
            max_single_a = max_single_a.max(a);
            min_single_a = min_single_a.min(a);
            type_shares.push((tot / set_area, i));
            if sp.quantity == 2 || sp.quantity == 4 {
                qty2_area += tot;
            }

            match &sp.shape {
                Shape::Circle { radius } => {
                    n_circ_types += 1;
                    let d = 2.0 * radius;
                    max_dim = max_dim.max(d);
                    hull_sum += tot;
                    circ_area += tot;
                    spec_dims.push((d, d, 1.0, PI * 0.25));
                }
                Shape::Polygon { vertices } => {
                    n_poly_types += 1;
                    let hull = convex_hull(vertices);
                    let ha = polygon_area(&hull).max(a);
                    let sol = (a / ha).clamp(0.05, 1.0);
                    let (bl, bw, mbr_a) = min_mbr_dims(vertices);
                    let aspect = bl / bw.max(1e-6);
                    let fill_mbr = (a / mbr_a.max(a)).clamp(0.05, 1.0);
                    max_dim = max_dim.max(bl);
                    hull_sum += ha * q;
                    if sol < 0.90 {
                        concave_area += tot;
                    }
                    if sol < 0.65 && aspect > 2.5 {
                        arc_area += tot;
                    }
                    if aspect >= 3.5 {
                        strip_area += tot;
                    }
                    if fill_mbr >= 0.92 {
                        rect_area += tot;
                    }
                    spec_dims.push((bl, bw, sol, fill_mbr));
                }
            }
        }

        type_shares.sort_by(|a, b| b.0.total_cmp(&a.0));
        let top1_share = type_shares.first().map(|x| x.0).unwrap_or(1.0);
        let dominant_spec = type_shares.first().map(|x| x.1).unwrap_or(0);
        let top2_share = type_shares.iter().take(2).map(|x| x.0).sum();
        let area_entropy: f64 = type_shares
            .iter()
            .filter(|(p, _)| *p > 1e-9)
            .map(|(p, _)| -p * p.ln())
            .sum();

        let mixed_circle_poly = n_circ_types > 0 && n_poly_types > 0;
        let pure_circles = n_circ_types > 0 && n_poly_types == 0;

        // Dimension 2: Dynamic 3-tier role stratification (`MacroSkeleton` / `CorridorStrip` / `CavityFiller`)
        let mut roles = vec![PieceRole::MacroSkeleton; num_types];
        let mut ranked_specs: Vec<usize> = (0..num_types).collect();
        ranked_specs.sort_by(|&a, &b| {
            // In mixed circle+polygon sets, small circles are ideal residual cavity fillers
            let ca = matches!(prob.pieces[a].shape, Shape::Circle { .. })
                && mixed_circle_poly
                && prep.pieces[a].area <= 0.22 * max_single_a;
            let cb = matches!(prob.pieces[b].shape, Shape::Circle { .. })
                && mixed_circle_poly
                && prep.pieces[b].area <= 0.22 * max_single_a;
            ca.cmp(&cb)
                .then_with(|| prep.pieces[b].area.total_cmp(&prep.pieces[a].area))
        });

        let min_macro_types = if num_types <= 2 {
            num_types
        } else {
            ((num_types as f64 * 0.30).ceil() as usize).max(2)
        };
        let mut cum_share = 0.0_f64;
        let mut macro_types = 0usize;
        for &s in &ranked_specs {
            let a = prep.pieces[s].area;
            let share = (a * (prob.pieces[s].quantity as f64)) / set_area;
            let (bl, bw, _, _) = spec_dims[s];
            let aspect = bl / bw.max(1e-6);
            let is_small_mixed_circle = mixed_circle_poly
                && matches!(prob.pieces[s].shape, Shape::Circle { .. })
                && a <= 0.22 * max_single_a;

            if num_types >= 5
                && !matches!(prob.pieces[s].shape, Shape::Circle { .. })
                && aspect >= 3.5
                && bw <= 0.15 * sheet_w
                && a <= 0.32 * max_single_a
                && macro_types >= 2
            {
                roles[s] = PieceRole::CorridorStrip;
            } else if !is_small_mixed_circle
                && (cum_share < 0.88 || macro_types < min_macro_types)
                && a >= 0.04 * max_single_a
            {
                roles[s] = PieceRole::MacroSkeleton;
                macro_types += 1;
            } else {
                roles[s] = PieceRole::CavityFiller;
            }
            cum_share += share;
        }
        let has_fillers = roles.contains(&PieceRole::CavityFiller);
        let has_corridors = roles.contains(&PieceRole::CorridorStrip);
        let filler_area: f64 = (0..num_types)
            .filter(|&s| roles[s] != PieceRole::MacroSkeleton)
            .map(|s| prep.pieces[s].area * (prob.pieces[s].quantity as f64))
            .sum();
        let filler_area_share = (filler_area / set_area).clamp(0.0, 0.85);
        let concave_area_share = (concave_area / set_area).clamp(0.0, 1.0);

        let rect_area_share = rect_area / set_area;
        let strip_area_share = strip_area / set_area;
        let arc_area_share = arc_area / set_area;
        let is_discrete_rot = matches!(
            prob.constraints.rotation,
            RotationPolicy::AllowedAnglesRad(ref v) if !v.is_empty()
        ) || prob
            .constraints
            .piece_rotations
            .iter()
            .any(|opt| matches!(opt, Some(RotationPolicy::AllowedAnglesRad(v)) if !v.is_empty()));

        // Dimension 3: Per-set preferred rotation indices into `CompiledPiece::rot_bank`
        let mut preferred_rots: Vec<Vec<u16>> = Vec::with_capacity(num_types);
        for s in 0..num_types {
            let cp = &compiled.pieces[s];
            if cp.is_circle || cp.rot_bank.len() <= 1 {
                preferred_rots.push(vec![0]);
                continue;
            }
            let (_, _, sol, fill_mbr) = spec_dims[s];
            let mut scored: Vec<(f64, u16)> = cp
                .rot_bank
                .iter()
                .enumerate()
                .map(|(ri, entry)| {
                    let rw = (entry.raw_aabb.max_x - entry.raw_aabb.min_x).max(1.0) as f64;
                    let rh = (entry.raw_aabb.max_y - entry.raw_aabb.min_y).max(1.0) as f64;
                    let box_fill = (cp.area / (rw * rh)).clamp(0.0, 1.0);
                    let mut score = box_fill;
                    // Corridor strips strongly prefer horizontal alignment (`rw > rh`) to hug top/bottom walls
                    if roles[s] == PieceRole::CorridorStrip && rw > rh {
                        score += 0.35;
                    }
                    // Rect-heavy / high-fill pieces strongly prefer tight MBR orthogonal alignments
                    if (rect_area_share >= 0.58 || fill_mbr >= 0.93) && box_fill >= fill_mbr * 0.97 {
                        score += 0.30;
                    }
                    // Strip-heavy sets favor axis-aligned orientations
                    if strip_area_share >= 0.25 {
                        let rem90 = entry.theta_rad.rem_euclid(FRAC_PI_2);
                        if rem90 < 0.03 || (FRAC_PI_2 - rem90) < 0.03 {
                            score += 0.18;
                        }
                    }
                    // Concave pieces preserve early slots (which hold exact NFP mating & self-pair angles)
                    if sol < 0.86 && ri < 12 {
                        score += 0.16;
                    }
                    (score, ri as u16)
                })
                .collect();
            scored.sort_by(|a, b| b.0.total_cmp(&a.0));
            let keep = if rect_area_share >= 0.65 && fill_mbr >= 0.94 {
                4
            } else {
                16
            };
            let mut list: Vec<u16> = scored.into_iter().take(keep).map(|x| x.1).collect();
            // For CrystalBand low-spec sets (`num_types <= 8`), promote antipodal 180-degree partner right after top angle
            if num_types <= 8 && !list.is_empty() && cp.rot_bank.len() >= 8 {
                let th0 = cp.rot_bank[list[0] as usize].theta_rad;
                let anti = cp.nearest_rot_idx((th0 + PI).rem_euclid(TAU));
                if anti != list[0] {
                    list.retain(|&r| r != anti);
                    list.insert(1, anti);
                }
            }
            // Always ensure index 0..min(4, len) are present
            for base in 0..(cp.rot_bank.len().min(4) as u16) {
                if !list.contains(&base) {
                    list.push(base);
                }
            }
            preferred_rots.push(list);
        }

        // Synthesize Fast-CDE verified Soft-Locked Clusters (arc spoon stacks, 180° self-pairs, MacroClusters)
        let soft_clusters =
            build_verified_soft_clusters(prep, compiled, &spec_dims, &roles);

        let defect_area: f64 = prob
            .constraints
            .defect_zones
            .iter()
            .filter(|dz| dz.len() >= 3)
            .map(|dz| polygon_area(dz))
            .sum();

        Self {
            num_types,
            pieces_per_set,
            scale: prep.scale,
            set_area,
            u_per_set,
            n_est,
            max_dim_over_w: max_dim / sheet_w,
            size_ratio: max_single_a / min_single_a.max(1.0),
            top1_share,
            top2_share,
            dominant_spec,
            area_entropy,
            weighted_solidity: (set_area / hull_sum.max(set_area)).clamp(0.05, 1.0),
            concave_area_share,
            filler_area_share,
            arc_area_share,
            strip_area_share,
            rect_area_share,
            circle_area_share: circ_area / set_area,
            mixed_circle_poly,
            pure_circles,
            qty2_share: qty2_area / set_area,
            defect_area_ratio: defect_area / sheet_area,
            is_discrete_rot,
            roles,
            has_fillers,
            has_corridors,
            preferred_rots,
            soft_clusters,
        }
    }

    /// Computes ordering priority score for `spec_idx` under `kind` (higher = placed earlier).
    #[inline]
    pub fn piece_priority(&self, prep: &PreparedProblem, spec_idx: usize, kind: OrderingKind) -> f64 {
        let pp = &prep.pieces[spec_idx];
        match kind {
            OrderingKind::AreaDesc => pp.area,
            OrderingKind::SpanDesc => pp.bounding_radius * pp.bounding_radius * 2.0 + 0.15 * pp.area,
            OrderingKind::DifficultyDesc => {
                let perim = if pp.clean_poly.len() >= 3 {
                    let n = pp.clean_poly.len();
                    (0..n)
                        .map(|i| pp.clean_poly[i].dist(pp.clean_poly[(i + 1) % n]))
                        .sum::<f64>()
                } else {
                    TAU * pp.bounding_radius
                };
                perim * pp.area.powf(0.65)
            }
            OrderingKind::DominantAnchorFirst => {
                if spec_idx == self.dominant_spec {
                    pp.area * 100.0 + 1e9
                } else {
                    pp.area
                }
            }
        }
    }

    #[inline]
    pub fn classify_group(&self, n_target: usize) -> SetGroup {
        let n_norm = self.scale.norm_sets(n_target);
        if self.defect_area_ratio > 0.0 || self.pure_circles || self.rect_area_share >= 0.68 {
            SetGroup::FinalsOrSpecial
        } else if n_norm <= 12.0 {
            SetGroup::GiantMacroLowN
        } else if self.num_types <= 8 && n_norm >= 18.0 {
            SetGroup::CrystalBand
        } else if self.scale.norm_pieces(n_target * self.pieces_per_set) >= 650.0 {
            SetGroup::UltraDense650
        } else if self.concave_area_share >= 0.85 {
            SetGroup::DeepConcave
        } else {
            SetGroup::BalancedHetero
        }
    }
}

/// Fast pre-compile check (`< 0.1 ms`) for whether a problem warrants a 96-angle (`3.75°`) RotationBank.
pub fn quick_concave_share(prep: &PreparedProblem) -> f64 {
    let set_area = prep.problem.set_area().max(1.0);
    let mut conc = 0.0_f64;
    for (i, sp) in prep.problem.pieces.iter().enumerate() {
        if let Shape::Polygon { vertices } = &sp.shape {
            let a = prep.pieces[i].area.max(1e-6);
            let ha = polygon_area(&convex_hull(vertices)).max(a);
            if a / ha < 0.90 {
                conc += a * (sp.quantity as f64);
            }
        }
    }
    (conc / set_area).clamp(0.0, 1.0)
}

fn try_make_cluster(
    compiled: &CompiledProblem,
    raw_members: &[(usize, u16, f32, f32)],
) -> Option<SoftCluster> {
    if raw_members.len() < 2 {
        return None;
    }
    // Verify 100% pairwise Fast-CDE non-collision and fits sheet height W
    let mut union_raw = Aabbf::EMPTY;
    let mut tot_area = 0.0_f64;
    for i in 0..raw_members.len() {
        let (si, ri, xi, yi) = raw_members[i];
        let ei = &compiled.pieces[si].rot_bank[ri as usize];
        union_raw = union_raw.union(ei.raw_aabb.shifted(xi, yi));
        tot_area += compiled.pieces[si].area;
        for &(sj, rj, xj, yj) in raw_members.iter().skip(i + 1) {
            if compiled.piece_rot_collide(si, ri as usize, sj, rj as usize, xj - xi, yj - yi) {
                return None;
            }
        }
    }
    let cw = (union_raw.max_x - union_raw.min_x).max(1.0);
    let ch = (union_raw.max_y - union_raw.min_y).max(1.0);
    if ch > compiled.sheet_w - 2.0 * compiled.sheet_margin
        || cw > compiled.sheet_l - 2.0 * compiled.sheet_margin
    {
        return None;
    }
    // Normalize anchor so member 0 sits at `(0, 0)`
    let (s0, r0, x0, y0) = raw_members[0];
    let mut members = Vec::with_capacity(raw_members.len());
    let mut norm_raw = Aabbf::EMPTY;
    for &(s, r, x, y) in raw_members {
        let dx = x - x0;
        let dy = y - y0;
        let e = &compiled.pieces[s].rot_bank[r as usize];
        norm_raw = norm_raw.union(e.raw_aabb.shifted(dx, dy));
        members.push(SoftClusterMember {
            spec_idx: s as u16,
            rot_idx: r,
            dx,
            dy,
        });
    }
    let _ = (s0, r0);
    let fill_ratio = tot_area / ((cw as f64) * (ch as f64));
    Some(SoftCluster {
        members,
        raw_aabb: norm_raw,
        total_area: tot_area,
        fill_ratio,
    })
}

fn build_verified_soft_clusters(
    prep: &PreparedProblem,
    compiled: &CompiledProblem,
    spec_dims: &[(f64, f64, f64, f64)],
    roles: &[PieceRole],
) -> Vec<SoftCluster> {
    let mut out: Vec<SoftCluster> = Vec::new();

    // 1. Curved-arc nested spoon stacks (`sol < 0.68 && aspect > 2.3 && qty >= 2`): slide 2..=min(4, qty) copies into tight stack
    for (s, sp) in prep.problem.pieces.iter().enumerate() {
        if roles[s] == PieceRole::CavityFiller || sp.quantity < 2 || compiled.pieces[s].is_circle {
            continue;
        }
        let (_, _, sol, _) = spec_dims[s];
        if sol >= 0.70 {
            continue;
        }
        let k_copies = sp.quantity.min(4);
        let cp = &compiled.pieces[s];
        let mut best_arc: Option<SoftCluster> = None;
        for ri in 0..cp.rot_bank.len().min(8) {
            let entry = &cp.rot_bank[ri];
            let ew = entry.raw_aabb.max_x - entry.raw_aabb.min_x;
            let eh = entry.raw_aabb.max_y - entry.raw_aabb.min_y;
            // Keep exact 0.7071f32 diagonal probe direction so cluster discovery stays bit-identical.
            #[allow(clippy::approx_constant)]
            let diag_dirs = [(1.0f32, 0.0f32), (0.0, 1.0), (0.7071, 0.7071), (0.7071, -0.7071)];
            for &(ux, uy) in &diag_dirs {
                // Binary search minimum non-colliding translation step along `(ux, uy)`
                let max_d = ew.hypot(eh) + 2.0;
                if compiled.piece_rot_collide(s, ri, s, ri, ux * max_d, uy * max_d) {
                    continue;
                }
                let mut lo = 0.5f32;
                let mut hi = max_d;
                for _ in 0..14 {
                    let mid = 0.5 * (lo + hi);
                    if compiled.piece_rot_collide(s, ri, s, ri, ux * mid, uy * mid) {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                let step = hi + 0.02;
                let raw_members: Vec<(usize, u16, f32, f32)> = (0..k_copies)
                    .map(|c| (s, ri as u16, ux * step * (c as f32), uy * step * (c as f32)))
                    .collect();
                if let Some(cl) = try_make_cluster(compiled, &raw_members) {
                    let solo_fill = (cp.area / ((ew.max(1.0) as f64) * (eh.max(1.0) as f64))).max(0.05);
                    if cl.fill_ratio > solo_fill * 1.18
                        && best_arc
                            .as_ref()
                            .is_none_or(|b| cl.fill_ratio > b.fill_ratio)
                    {
                        best_arc = Some(cl);
                    }
                }
            }
        }
        if let Some(arc_cl) = best_arc {
            out.push(arc_cl);
        }
    }

    // 2. 180-degree self-interlocking pairs from `PreparedPiece::self_pair`
    for (s, pp) in prep.pieces.iter().enumerate() {
        if roles[s] == PieceRole::CavityFiller || prep.problem.pieces[s].quantity < 2 {
            continue;
        }
        let Some(sp) = &pp.self_pair else { continue };
        if sp.efficiency_gain < 0.04 {
            continue;
        }
        let cp = &compiled.pieces[s];
        let r0 = cp.nearest_rot_idx(sp.base_theta);
        let r1 = cp.nearest_rot_idx(sp.partner_theta);
        // Nudge along `rel_offset` if nearest discretized angle needed a sub-mm clearance tweak
        let ox = sp.rel_offset.x as f32;
        let oy = sp.rel_offset.y as f32;
        for scale in [1.0f32, 1.004, 1.012, 1.025] {
            let raw = [(s, r0, 0.0, 0.0), (s, r1, ox * scale, oy * scale)];
            if let Some(cl) = try_make_cluster(compiled, &raw) {
                out.push(cl);
                break;
            }
        }
    }

    // 3. Multi-type continuous tangent-locked `MacroClusterTemplate`s from `PreparedProblem`
    for mc in prep.macro_clusters.iter().take(8) {
        if mc.fill_gain < 0.04 || mc.members.len() < 2 {
            continue;
        }
        if mc
            .members
            .iter()
            .any(|m| roles[m.spec_idx] == PieceRole::CavityFiller)
        {
            continue;
        }
        let cx = mc.members[0].offset.x as f32;
        let cy = mc.members[0].offset.y as f32;
        for scale in [1.0f32, 1.005, 1.015] {
            let raw: Vec<(usize, u16, f32, f32)> = mc
                .members
                .iter()
                .map(|m| {
                    let r = compiled.pieces[m.spec_idx].nearest_rot_idx(m.theta);
                    (
                        m.spec_idx,
                        r,
                        ((m.offset.x as f32) - cx) * scale,
                        ((m.offset.y as f32) - cy) * scale,
                    )
                })
                .collect();
            if let Some(cl) = try_make_cluster(compiled, &raw) {
                out.push(cl);
                break;
            }
        }
    }

    out.sort_by(|a, b| {
        (b.fill_ratio * b.total_area.sqrt())
            .total_cmp(&(a.fill_ratio * a.total_area.sqrt()))
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem;
    use crate::solver::{STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN};
    use std::path::Path;

    #[test]
    fn set_group_classifies_five_representative_svg_sets() {
        let cases = [
            ("../train/set_000000.json", 32usize, SetGroup::CrystalBand),
            ("../train/set_000434.json", 11usize, SetGroup::GiantMacroLowN),
            ("../train/set_000707.json", 36usize, SetGroup::UltraDense650),
            ("../train/set_000704.json", 30usize, SetGroup::DeepConcave),
            ("../train/set_000023.json", 25usize, SetGroup::BalancedHetero),
        ];
        for (rel, n_target, expected) in cases {
            let p = Path::new(env!("CARGO_MANIFEST_DIR")).join(rel);
            if !p.exists() {
                continue;
            }
            let prob = read_problem(&p).expect("read train problem");
            let prep = PreparedProblem::new(prob);
            let comp = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
            let prof = SetProfile::analyze(&prep, &comp);
            assert_eq!(
                prof.classify_group(n_target),
                expected,
                "unexpected SetGroup for {rel} at n_target={n_target}"
            );
        }
    }
}

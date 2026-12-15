use std::collections::HashMap;

use crate::cde::quadtree::HazardQuadtree;
use crate::cde::rot_bank::{
    entries_collide, entries_pair_loss, Aabbf, CompiledPiece, RotEntry, Vec2f,
};
use crate::cde::surrogate::ConcaveSurrogate;
use crate::geom::poles::PolesSoa;
use crate::geom::{RigidTransform, Vec2};
use crate::solver::PreparedProblem;

/// Sparse `f32` Guided Local Search pairwise weights (`1.0` default, L1-cache resident).
#[derive(Clone, Debug, Default)]
pub struct FastGls {
    boosted: HashMap<u32, f32>,
}

#[inline]
fn pair_key_u32(a: u16, b: u16) -> u32 {
    let (lo, hi) = if a < b { (a, b) } else { (b, a) };
    ((lo as u32) << 16) | (hi as u32)
}

impl FastGls {
    pub fn new() -> Self {
        Self {
            boosted: HashMap::with_capacity(256),
        }
    }

    #[inline]
    pub fn get(&self, a: u16, b: u16) -> f32 {
        if self.boosted.is_empty() {
            return 1.0;
        }
        self.boosted.get(&pair_key_u32(a, b)).copied().unwrap_or(1.0)
    }

    #[inline]
    pub fn boost(&mut self, a: u16, b: u16, delta: f32) {
        let e = self.boosted.entry(pair_key_u32(a, b)).or_insert(1.0);
        *e = (*e + delta).min(20.0);
    }

    pub fn decay(&mut self, factor: f32) {
        self.boosted.retain(|_, w| {
            *w = 1.0 + (*w - 1.0) * factor;
            *w > 1.02
        });
    }

    pub fn clear(&mut self) {
        self.boosted.clear();
    }
}

/// Precompiled problem bundle shared across all worker threads (`Send + Sync`).
#[derive(Clone, Debug)]
pub struct CompiledProblem {
    pub sheet_l: f32,
    pub sheet_w: f32,
    pub sheet_margin: f32,
    pub safe_gap: f64,
    pub pieces: Vec<CompiledPiece>,
    /// Permanent Finals `defect_zones` compiled as static dilated obstacles at `(0, 0)`.
    pub defects: Vec<RotEntry>,
}

impl CompiledProblem {
    pub fn compile(prep: &PreparedProblem, safe_gap: f64, sheet_margin: f64, uniform_bins: usize) -> Self {
        let pieces: Vec<CompiledPiece> = (0..prep.pieces.len())
            .map(|idx| CompiledPiece::compile(prep, idx, safe_gap, uniform_bins))
            .collect();

        let empty_poles = PolesSoa::default();
        let defects: Vec<RotEntry> = prep
            .problem
            .constraints
            .defect_zones
            .iter()
            .filter(|dz| dz.len() >= 3)
            .map(|dz| {
                let surr = ConcaveSurrogate::compile_polygon(dz, safe_gap);
                RotEntry::build_polygon(&surr, &empty_poles, safe_gap, 0.0)
            })
            .collect();

        Self {
            sheet_l: prep.problem.length as f32,
            sheet_w: prep.problem.width as f32,
            sheet_margin: sheet_margin as f32,
            safe_gap,
            pieces,
            defects,
        }
    }
}

const CUSTOM_ROT_SENTINEL: u16 = u16::MAX;

/// Compact 32-byte hot item record kept contiguous in L1/L2 cache.
#[derive(Copy, Clone, Debug)]
pub struct PlacedHot {
    pub spec_idx: u16,
    /// Index into `CompiledPiece::rot_bank`, or `CUSTOM_ROT_SENTINEL` when holding a continuous angle override.
    pub rot_idx: u16,
    pub custom_slot: u16,
    pub active: bool,
    pub tx: f32,
    pub ty: f32,
    pub surr_aabb: Aabbf,
}

#[derive(Copy, Clone, Debug)]
pub struct PlacedMeta {
    pub set_id: usize,
    pub theta_rad: f64,
    pub raw_aabb: Aabbf,
}

/// High-throughput Collision Detection & Proxy-Loss Layout (`200k - 2M+` probes/sec/thread).
/// Supports both bounded sheets (`periodic_x = None`) and seamless periodic X-cylinders (`periodic_x = Some(P)`).
#[derive(Clone, Debug)]
pub struct CdeLayout<'p> {
    pub compiled: &'p CompiledProblem,
    pub hot: Vec<PlacedHot>,
    pub meta: Vec<PlacedMeta>,
    custom_entries: Vec<RotEntry>,
    pub qt: HazardQuadtree,
    pub active_len: f32,
    pub periodic_x: Option<f32>,
    scratch_ids: Vec<u16>,
}

impl<'p> CdeLayout<'p> {
    pub fn new(
        compiled: &'p CompiledProblem,
        expected_items: usize,
        active_len: f32,
        periodic_x: Option<f32>,
    ) -> Self {
        let max_span = (compiled.sheet_l * 1.40).max(active_len * 1.15).max(200.0);
        let mut qt = HazardQuadtree::new(max_span, compiled.sheet_w, expected_items.max(64));
        for d in &compiled.defects {
            qt.stamp_defect_aabb(d.surr_aabb);
        }
        Self {
            compiled,
            hot: Vec::with_capacity(expected_items),
            meta: Vec::with_capacity(expected_items),
            custom_entries: Vec::new(),
            qt,
            active_len,
            periodic_x,
            scratch_ids: Vec::with_capacity(64),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.hot.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hot.is_empty()
    }

    #[inline]
    pub fn entry_of(&self, item_id: usize) -> &RotEntry {
        let h = &self.hot[item_id];
        if h.rot_idx == CUSTOM_ROT_SENTINEL {
            &self.custom_entries[h.custom_slot as usize]
        } else {
            &self.compiled.pieces[h.spec_idx as usize].rot_bank[h.rot_idx as usize]
        }
    }

    /// Relative X displacement `tx_b - tx_a`, wrapped onto `[-P/2, P/2]` in periodic cylinder mode.
    #[inline]
    fn rel_dx(&self, tx_a: f32, tx_b: f32) -> f32 {
        let raw = tx_b - tx_a;
        if let Some(p) = self.periodic_x {
            raw - p * (raw / p).round()
        } else {
            raw
        }
    }

    #[inline]
    pub fn normalize_x(&self, tx: f32) -> f32 {
        if let Some(p) = self.periodic_x {
            tx.rem_euclid(p)
        } else {
            tx
        }
    }

    /// Boundary + permanent defect loss (`0.0` iff piece lies strictly inside sheet walls and outside all `defect_zones`).
    #[inline]
    pub fn boundary_and_defect_loss(&self, entry: &RotEntry, tx: f32, ty: f32) -> f32 {
        let margin = self.compiled.sheet_margin;
        let w = self.compiled.sheet_w;
        let rb = entry.raw_aabb;

        let mut over = 0.0f32;
        if self.periodic_x.is_none() {
            if rb.min_x + tx < margin {
                over += margin - (rb.min_x + tx);
            }
            if rb.max_x + tx > self.active_len - margin {
                over += (rb.max_x + tx) - (self.active_len - margin);
            }
        }
        if rb.min_y + ty < margin {
            over += margin - (rb.min_y + ty);
        }
        if rb.max_y + ty > w - margin {
            over += (rb.max_y + ty) - (w - margin);
        }

        let mut loss = if over > 0.0 {
            over * (2.6 + 0.05 * over)
        } else {
            0.0
        };

        if !self.compiled.defects.is_empty() {
            for d in &self.compiled.defects {
                loss += 2.5 * entries_pair_loss(d, entry, tx, ty);
            }
        }
        loss
    }

    #[inline]
    pub fn violates_boundary_or_defects(&self, entry: &RotEntry, tx: f32, ty: f32) -> bool {
        let margin = self.compiled.sheet_margin;
        let w = self.compiled.sheet_w;
        let rb = entry.raw_aabb;
        if self.periodic_x.is_none()
            && (rb.min_x + tx < margin || rb.max_x + tx > self.active_len - margin)
        {
            return true;
        }
        if rb.min_y + ty < margin || rb.max_y + ty > w - margin {
            return true;
        }
        for d in &self.compiled.defects {
            if entries_collide(d, entry, tx, ty) {
                return true;
            }
        }
        false
    }

    /// Inserts a piece using a pre-baked `rot_idx` from `CompiledPiece::rot_bank`.
    pub fn push_rot(&mut self, spec_idx: usize, set_id: usize, rot_idx: u16, tx: f32, ty: f32) -> u16 {
        let tx = self.normalize_x(tx);
        let entry = &self.compiled.pieces[spec_idx].rot_bank[rot_idx as usize];
        let surr_aabb = entry.surr_aabb.shifted(tx, ty);
        let raw_aabb = entry.raw_aabb.shifted(tx, ty);
        let id = self.hot.len() as u16;
        self.hot.push(PlacedHot {
            spec_idx: spec_idx as u16,
            rot_idx,
            custom_slot: 0,
            active: true,
            tx,
            ty,
            surr_aabb,
        });
        self.meta.push(PlacedMeta {
            set_id,
            theta_rad: entry.theta_rad,
            raw_aabb,
        });
        self.qt.insert(id, surr_aabb, self.periodic_x);
        id
    }

    /// Inserts a piece at an arbitrary continuous angle `theta_rad`.
    pub fn push_angle(&mut self, spec_idx: usize, set_id: usize, theta_rad: f64, tx: f32, ty: f32) -> u16 {
        let tx = self.normalize_x(tx);
        let cp = &self.compiled.pieces[spec_idx];
        if cp.is_circle {
            return self.push_rot(spec_idx, set_id, 0, tx, ty);
        }
        let entry = cp.entry_at_angle(theta_rad);
        let surr_aabb = entry.surr_aabb.shifted(tx, ty);
        let raw_aabb = entry.raw_aabb.shifted(tx, ty);
        let slot = self.custom_entries.len() as u16;
        self.custom_entries.push(entry);
        let id = self.hot.len() as u16;
        self.hot.push(PlacedHot {
            spec_idx: spec_idx as u16,
            rot_idx: CUSTOM_ROT_SENTINEL,
            custom_slot: slot,
            active: true,
            tx,
            ty,
            surr_aabb,
        });
        self.meta.push(PlacedMeta {
            set_id,
            theta_rad,
            raw_aabb,
        });
        self.qt.insert(id, surr_aabb, self.periodic_x);
        id
    }

    /// Temporarily deactivates or reactivates an item in O(1) (used by `Ruin & Recreate` and `SeamExcavate`).
    pub fn set_active(&mut self, id: u16, active: bool) {
        let u = id as usize;
        if self.hot[u].active == active {
            return;
        }
        let b = self.hot[u].surr_aabb;
        self.hot[u].active = active;
        if active {
            self.qt.insert(id, b, self.periodic_x);
        } else {
            self.qt.remove(id, b, self.periodic_x);
        }
    }

    /// Moves an active item to a pre-baked `(rot_idx, tx, ty)` with incremental `< 200 ns` Quadtree update.
    #[inline]
    pub fn move_to_rot(&mut self, id: u16, rot_idx: u16, tx: f32, ty: f32) {
        let u = id as usize;
        let tx = self.normalize_x(tx);
        let spec_idx = self.hot[u].spec_idx as usize;
        let entry = &self.compiled.pieces[spec_idx].rot_bank[rot_idx as usize];
        let old_b = self.hot[u].surr_aabb;
        let new_b = entry.surr_aabb.shifted(tx, ty);
        self.hot[u].rot_idx = rot_idx;
        self.hot[u].tx = tx;
        self.hot[u].ty = ty;
        self.hot[u].surr_aabb = new_b;
        self.meta[u].theta_rad = entry.theta_rad;
        self.meta[u].raw_aabb = entry.raw_aabb.shifted(tx, ty);
        if self.hot[u].active {
            self.qt.move_item(id, old_b, new_b, self.periodic_x);
        }
    }

    /// Moves an active item to an arbitrary continuous angle `(theta_rad, tx, ty)`.
    #[inline]
    pub fn move_to_angle(&mut self, id: u16, theta_rad: f64, tx: f32, ty: f32) {
        let u = id as usize;
        let spec_idx = self.hot[u].spec_idx as usize;
        if self.compiled.pieces[spec_idx].is_circle {
            self.move_to_rot(id, 0, tx, ty);
            return;
        }
        let tx = self.normalize_x(tx);
        let entry = self.compiled.pieces[spec_idx].entry_at_angle(theta_rad);
        let old_b = self.hot[u].surr_aabb;
        let new_b = entry.surr_aabb.shifted(tx, ty);
        if self.hot[u].rot_idx == CUSTOM_ROT_SENTINEL {
            let slot = self.hot[u].custom_slot as usize;
            self.custom_entries[slot] = entry;
        } else {
            let slot = self.custom_entries.len() as u16;
            self.custom_entries.push(entry);
            self.hot[u].rot_idx = CUSTOM_ROT_SENTINEL;
            self.hot[u].custom_slot = slot;
        }
        self.hot[u].tx = tx;
        self.hot[u].ty = ty;
        self.hot[u].surr_aabb = new_b;
        self.meta[u].theta_rad = theta_rad;
        self.meta[u].raw_aabb = entry.raw_aabb.shifted(tx, ty);
        if self.hot[u].active {
            self.qt.move_item(id, old_b, new_b, self.periodic_x);
        }
    }

    /// Fail-fast binary feasibility check (`true` iff candidate collides with walls, defects, or any active neighbor).
    #[inline]
    pub fn collides_entry(
        &mut self,
        entry: &RotEntry,
        tx: f32,
        ty: f32,
        ignore_id: Option<u16>,
    ) -> bool {
        let tx = self.normalize_x(tx);
        if self.violates_boundary_or_defects(entry, tx, ty) {
            return true;
        }
        let world_b = entry.surr_aabb.shifted(tx, ty);
        let mut cands = std::mem::take(&mut self.scratch_ids);
        self.qt.query(world_b, self.periodic_x, ignore_id, &mut cands);
        let mut hit = false;
        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx = self.rel_dx(nh.tx, tx);
            let dy = ty - nh.ty;
            let n_entry = self.entry_of(nid as usize);
            if entries_collide(n_entry, entry, dx, dy) {
                hit = true;
                break;
            }
        }
        self.scratch_ids = cands;
        hit
    }

    /// Evaluates GLS-weighted proxy loss for `entry` at `(tx, ty)`.
    /// **Soundness invariant:** returns `0.0` IF AND ONLY IF strictly inside walls, outside defects,
    /// and every active neighbor's surrogate is strictly disjoint (`=> exact f64 distance >= safe_gap`).
    #[inline]
    pub fn eval_entry(
        &mut self,
        entry: &RotEntry,
        tx: f32,
        ty: f32,
        ignore_id: Option<u16>,
        gls: Option<&FastGls>,
    ) -> f32 {
        let tx = self.normalize_x(tx);
        let mut total = self.boundary_and_defect_loss(entry, tx, ty);
        let world_b = entry.surr_aabb.shifted(tx, ty);
        let mut cands = std::mem::take(&mut self.scratch_ids);
        self.qt.query(world_b, self.periodic_x, ignore_id, &mut cands);

        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx = self.rel_dx(nh.tx, tx);
            let dy = ty - nh.ty;
            let n_entry = self.entry_of(nid as usize);
            let raw = entries_pair_loss(n_entry, entry, dx, dy);
            if raw > 0.0 {
                let w = match (gls, ignore_id) {
                    (Some(g), Some(me)) => g.get(me, nid),
                    _ => 1.0,
                };
                total += w * raw;
            }
        }
        self.scratch_ids = cands;
        total
    }

    #[inline]
    pub fn eval_rot(
        &mut self,
        spec_idx: usize,
        rot_idx: u16,
        tx: f32,
        ty: f32,
        ignore_id: Option<u16>,
        gls: Option<&FastGls>,
    ) -> f32 {
        let compiled = self.compiled;
        let entry = &compiled.pieces[spec_idx].rot_bank[rot_idx as usize];
        self.eval_entry(entry, tx, ty, ignore_id, gls)
    }

    #[inline]
    pub fn collides_rot(
        &mut self,
        spec_idx: usize,
        rot_idx: u16,
        tx: f32,
        ty: f32,
        ignore_id: Option<u16>,
    ) -> bool {
        let compiled = self.compiled;
        let entry = &compiled.pieces[spec_idx].rot_bank[rot_idx as usize];
        self.collides_entry(entry, tx, ty, ignore_id)
    }

    #[inline]
    pub fn eval_continuous(
        &mut self,
        spec_idx: usize,
        theta_rad: f64,
        tx: f32,
        ty: f32,
        ignore_id: Option<u16>,
        gls: Option<&FastGls>,
    ) -> f32 {
        let entry = self.compiled.pieces[spec_idx].entry_at_angle(theta_rad);
        self.eval_entry(&entry, tx, ty, ignore_id, gls)
    }

    /// 1-step binary-searched Slide-to-Contact from a feasible point `start` toward `target`:
    /// returns the furthest strictly collision-free position along `[start, target]`.
    pub fn slide_to_contact(
        &mut self,
        entry: &RotEntry,
        start: Vec2f,
        target: Vec2f,
        ignore_id: Option<u16>,
        bisections: usize,
    ) -> Vec2f {
        if !self.collides_entry(entry, target.x, target.y, ignore_id) {
            return target;
        }
        let mut lo = 0.0f32;
        let mut hi = 1.0f32;
        let mut best = start;
        for _ in 0..bisections.max(4) {
            let mid = 0.5 * (lo + hi);
            let mx = start.x + (target.x - start.x) * mid;
            let my = start.y + (target.y - start.y) * mid;
            if !self.collides_entry(entry, mx, my, ignore_id) {
                best = Vec2f::new(mx, my);
                lo = mid;
            } else {
                hi = mid;
            }
        }
        best
    }

    /// Computes unweighted raw loss of item `id` and optionally boosts GLS weights on all colliding pairs.
    pub fn item_loss_and_boost(&mut self, id: u16, mut gls_boost: Option<(&mut FastGls, f32)>) -> f32 {
        let u = id as usize;
        if !self.hot[u].active {
            return 0.0;
        }
        let tx = self.hot[u].tx;
        let ty = self.hot[u].ty;
        let entry = *self.entry_of(u);
        let mut total = self.boundary_and_defect_loss(&entry, tx, ty);
        let world_b = self.hot[u].surr_aabb;
        let mut cands = std::mem::take(&mut self.scratch_ids);
        self.qt.query(world_b, self.periodic_x, Some(id), &mut cands);

        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx = self.rel_dx(nh.tx, tx);
            let dy = ty - nh.ty;
            let n_entry = self.entry_of(nid as usize);
            let raw = entries_pair_loss(n_entry, &entry, dx, dy);
            if raw > 0.0 {
                total += raw;
                if let Some((ref mut g, delta)) = gls_boost {
                    g.boost(id, nid, delta);
                }
            }
        }
        self.scratch_ids = cands;
        total
    }

    /// Returns `true` iff every active item has zero boundary, defect, and pairwise collision.
    pub fn is_strictly_feasible(&mut self) -> bool {
        for i in 0..self.hot.len() {
            if !self.hot[i].active {
                continue;
            }
            let entry = *self.entry_of(i);
            let tx = self.hot[i].tx;
            let ty = self.hot[i].ty;
            if self.collides_entry(&entry, tx, ty, Some(i as u16)) {
                return false;
            }
        }
        true
    }

    /// Maximum `raw_aabb.max_x` across all active items.
    pub fn used_max_x(&self) -> f32 {
        self.hot
            .iter()
            .zip(self.meta.iter())
            .filter(|(h, _)| h.active)
            .map(|(_, m)| m.raw_aabb.max_x)
            .fold(0.0f32, f32::max)
    }

    /// Exports all active items to exact `f64` `(spec_idx, set_id, RigidTransform)` tuples
    /// ready for `build_instance`, 3-DOF `f64` micro-polish, and `verify_solution`.
    pub fn export_exact_transforms(&self) -> Vec<(usize, usize, RigidTransform)> {
        let mut out = Vec::with_capacity(self.hot.len());
        for (h, m) in self.hot.iter().zip(self.meta.iter()) {
            if !h.active {
                continue;
            }
            let spec_idx = h.spec_idx as usize;
            let piv = self.compiled.pieces[spec_idx].pivot;
            let world_piv = Vec2::new(h.tx as f64, h.ty as f64);
            let tf = RigidTransform::around_pivot(m.theta_rad, piv, world_piv);
            out.push((spec_idx, m.set_id, tf));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::io::read_problem;
    use crate::model::{Constraints, PieceSpec, Problem, Shape};
    use crate::solver::loss::LayoutState;
    use crate::solver::{
        build_instance, instances_to_solution, instances_violate_gap, STAGE2_SAFE_GAP,
        STAGE2_SHEET_MARGIN,
    };
    use crate::verifier::verify_solution;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    use std::fs;
    use std::path::PathBuf;
    use std::time::Instant;

    #[test]
    fn concave_surrogate_is_100_percent_sound_on_200_real_train_polygons_incl_micro_edges() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train");
        if !root.exists() {
            return;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        files.sort();

        let mut rng = StdRng::seed_from_u64(2026_1215);
        let mut total_polys_checked = 0usize;
        let mut micro_edge_polys = 0usize;
        let mut zero_loss_pairs_verified = 0usize;

        for path in files.iter().step_by(35) {
            let prob = read_problem(path).unwrap();
            for sp in &prob.pieces {
                if let Shape::Polygon { vertices } = &sp.shape {
                    total_polys_checked += 1;
                    let has_micro = (0..vertices.len()).any(|i| {
                        vertices[i].dist(vertices[(i + 1) % vertices.len()]) < 0.1
                    });
                    if has_micro {
                        micro_edge_polys += 1;
                    }
                }
            }

            let prep = PreparedProblem::new(prob);
            let compiled =
                CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);

            for _ in 0..800 {
                let sa = rng.gen_range(0..prep.pieces.len());
                let sb = rng.gen_range(0..prep.pieces.len());
                let ra = rng.gen_range(0..compiled.pieces[sa].rot_bank.len()) as u16;
                let rb = rng.gen_range(0..compiled.pieces[sb].rot_bank.len()) as u16;
                let ea = &compiled.pieces[sa].rot_bank[ra as usize];
                let eb = &compiled.pieces[sb].rot_bank[rb as usize];

                // Sample right around the tight contact / near-gap zone!
                let span = (compiled.pieces[sa].bounding_radius
                    + compiled.pieces[sb].bounding_radius)
                    * 1.05;
                let tx_a = 2000.0f32;
                let ty_a = 750.0f32;
                let tx_b = tx_a + rng.gen_range(-span..=span);
                let ty_b = ty_a + rng.gen_range(-span..=span);

                let collides = entries_collide(ea, eb, tx_b - tx_a, ty_b - ty_a);
                let loss = entries_pair_loss(ea, eb, tx_b - tx_a, ty_b - ty_a);
                assert_eq!(
                    collides,
                    loss > 0.0,
                    "collides and loss>0 must agree identically"
                );

                if !collides {
                    let tfa = RigidTransform::around_pivot(
                        ea.theta_rad,
                        compiled.pieces[sa].pivot,
                        Vec2::new(tx_a as f64, ty_a as f64),
                    );
                    let tfb = RigidTransform::around_pivot(
                        eb.theta_rad,
                        compiled.pieces[sb].pivot,
                        Vec2::new(tx_b as f64, ty_b as f64),
                    );
                    let ia = build_instance(&prep, sa, 1, tfa);
                    let ib = build_instance(&prep, sb, 1, tfb);
                    assert!(
                        !instances_violate_gap(&ia, &ib, &prep, 1.0 - 1e-6),
                        "FALSE NEGATIVE on {} specs ({}, {}): Fast-CDE reported 0 collision while exact f64 distance < 1.0 mm!",
                        path.display(),
                        sa,
                        sb
                    );
                    zero_loss_pairs_verified += 1;
                }
            }
            if total_polys_checked >= 240 {
                break;
            }
        }

        assert!(
            total_polys_checked >= 200,
            "expected >= 200 real train polygons, checked {total_polys_checked}"
        );
        assert!(
            micro_edge_polys >= 5,
            "expected micro-edge (<0.1mm) polygons in sample, got {micro_edge_polys}"
        );
        assert!(zero_loss_pairs_verified >= 3_000);
    }

    #[test]
    fn exact_circles_and_defect_zones_verify_cleanly() {
        let prob = Problem {
            length: 1000.0,
            width: 500.0,
            pieces: vec![
                PieceSpec {
                    id: "C1".into(),
                    quantity: 1,
                    shape: Shape::Circle { radius: 40.0 },
                },
                PieceSpec {
                    id: "L1".into(),
                    quantity: 1,
                    shape: Shape::Polygon {
                        vertices: vec![
                            Vec2::new(0.0, 0.0),
                            Vec2::new(120.0, 0.0),
                            Vec2::new(120.0, 35.0),
                            Vec2::new(35.0, 35.0),
                            Vec2::new(35.0, 120.0),
                            Vec2::new(0.0, 120.0),
                        ],
                    },
                },
            ],
            constraints: Constraints {
                defect_zones: vec![vec![
                    Vec2::new(200.0, 200.0),
                    Vec2::new(260.0, 200.0),
                    Vec2::new(260.0, 260.0),
                    Vec2::new(200.0, 260.0),
                ]],
                ..Constraints::default()
            },
        };
        let prep = PreparedProblem::new(prob.clone());
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);
        let mut cde = CdeLayout::new(&compiled, 16, 1000.0, None);

        // Place L-piece near origin; verify circle can nest RIGHT INSIDE the concave pocket of L1!
        cde.push_rot(1, 1, 0, 50.0, 50.0);
        // Circle placed inside L1's open pocket `(90, 90)` should NOT collide (proving surrogate is concave, not convex!)
        let pocket_loss = cde.eval_rot(0, 0, 95.0, 95.0, None, None);
        assert_eq!(
            pocket_loss, 0.0,
            "Circle must fit inside L-shape's concave pocket without false convex-hull collision!"
        );
        cde.push_rot(0, 1, 0, 95.0, 95.0);

        // Placing circle overlapping defect zone [200..260] x [200..260] must produce positive loss
        let defect_loss = cde.eval_rot(0, 0, 230.0, 230.0, None, None);
        assert!(defect_loss > 0.0, "Defect zone must block placement");

        assert!(cde.is_strictly_feasible());
        let exact_insts: Vec<_> = cde
            .export_exact_transforms()
            .into_iter()
            .map(|(sp, set_id, tf)| build_instance(&prep, sp, set_id, tf))
            .collect();
        let sol = instances_to_solution(&prep, &exact_insts);
        let rep = verify_solution(&prob, &sol);
        assert!(rep.valid, "Verifier failed: {:?}", rep.errors);
        assert_eq!(rep.n, 1);
    }

    #[test]
    fn fast_cde_achieves_over_20x_speedup_vs_legacy_loss_on_dense_garment_layout() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train");
        if !root.exists() {
            return;
        }
        // Pick a real garment file rich in 60..96-vertex concave polygons without hardcoding any test ID
        let mut chosen: Option<Problem> = None;
        let mut files: Vec<PathBuf> = fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        files.sort();
        for p in files.iter().take(25) {
            let pr = read_problem(p).unwrap();
            let high_v = pr
                .pieces
                .iter()
                .filter(|s| matches!(&s.shape, Shape::Polygon { vertices } if vertices.len() >= 60))
                .count();
            if high_v >= 4 {
                chosen = Some(pr);
                break;
            }
        }
        let prob = chosen.expect("found garment problem with >=4 60+ vertex pieces");
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);

        // Build an identical dense 240-piece colliding/near-contact layout in both Legacy LayoutState and Fast-CDE
        let mut rng = StdRng::seed_from_u64(42);
        let n_items = 240usize;
        let mut legacy_insts = Vec::with_capacity(n_items);
        let mut cde = CdeLayout::new(&compiled, n_items, 6000.0, None);

        for i in 0..n_items {
            let sp = i % prep.pieces.len();
            let r_idx = rng.gen_range(0..compiled.pieces[sp].rot_bank.len()) as u16;
            let theta = compiled.pieces[sp].rot_bank[r_idx as usize].theta_rad;
            let tx = rng.gen_range(250.0f32..5750.0f32);
            let ty = rng.gen_range(200.0f32..1300.0f32);
            cde.push_rot(sp, 1, r_idx, tx, ty);
            let tf = RigidTransform::around_pivot(
                theta,
                compiled.pieces[sp].pivot,
                Vec2::new(tx as f64, ty as f64),
            );
            legacy_insts.push(build_instance(&prep, sp, 1, tf));
        }
        let mut legacy_state = LayoutState::new(&prep, legacy_insts, 6000.0);
        let fast_gls = FastGls::new();

        // Pre-generate 20,000 realistic local + global candidate probes
        let n_probes = 20_000usize;
        let mut probes = Vec::with_capacity(n_probes);
        for k in 0..n_probes {
            let item_id = k % n_items;
            let sp = item_id % prep.pieces.len();
            let r_idx = rng.gen_range(0..compiled.pieces[sp].rot_bank.len()) as u16;
            let theta = compiled.pieces[sp].rot_bank[r_idx as usize].theta_rad;
            let tx = if k % 4 == 0 {
                rng.gen_range(250.0f32..5750.0f32)
            } else {
                (cde.hot[item_id].tx + rng.gen_range(-45.0f32..45.0f32)).clamp(200.0, 5800.0)
            };
            let ty = if k % 4 == 0 {
                rng.gen_range(200.0f32..1300.0f32)
            } else {
                (cde.hot[item_id].ty + rng.gen_range(-45.0f32..45.0f32)).clamp(150.0, 1350.0)
            };
            probes.push((item_id, sp, r_idx, theta, tx, ty));
        }

        // Interleave 3 rounds so concurrent test threads share identical CPU load across both timers
        let mut dt_leg = 0.0f64;
        let mut dt_cde = 0.0f64;
        let mut sink_leg = 0.0f64;
        let mut sink_cde = 0.0f32;
        for _ in 0..3 {
            let t_leg = Instant::now();
            for &(item_id, sp, _, theta, tx, ty) in &probes {
                let tf = RigidTransform::around_pivot(
                    theta,
                    compiled.pieces[sp].pivot,
                    Vec2::new(tx as f64, ty as f64),
                );
                sink_leg += legacy_state.eval_piece_at(&prep, item_id, tf).0;
            }
            dt_leg += t_leg.elapsed().as_secs_f64();

            let t_cde = Instant::now();
            for &(item_id, sp, r_idx, _, tx, ty) in &probes {
                sink_cde += cde.eval_rot(sp, r_idx, tx, ty, Some(item_id as u16), Some(&fast_gls));
            }
            dt_cde += t_cde.elapsed().as_secs_f64();
        }
        let total_probes = (n_probes * 3) as f64;
        let leg_rate = total_probes / dt_leg.max(1e-9);
        let cde_rate = total_probes / dt_cde.max(1e-9);
        let speedup = cde_rate / leg_rate;
        eprintln!(
            "[Fast-CDE Bench] Legacy={:.0} probes/s | Fast-CDE={:.0} probes/s | Speedup={:.1}x (sinks: {:.1}, {:.1})",
            leg_rate, cde_rate, speedup, sink_leg, sink_cde
        );
        assert!(
            speedup >= 20.0,
            "Expected Fast-CDE speedup >= 20x over legacy loss.rs, measured {:.2}x (legacy {:.0}/s vs cde {:.0}/s)",
            speedup,
            leg_rate,
            cde_rate
        );
    }
}

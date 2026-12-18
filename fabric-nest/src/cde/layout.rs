use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};

use crate::cde::quadtree::HazardQuadtree;
use crate::cde::rot_bank::{
    collect_pair_contacts, num_exact_chunks, overwrite_exact_rotated_slices,
    populate_exact_rotated_slices, shapes_collide, shapes_pair_loss, Aabbf, CompiledPiece,
    EdgeChunkf, ExactShapeRef, PairContact, RotEntry, Vec2f, BANK_CUSTOM, BANK_DEFECT, BANK_PIECE,
    BANK_STACK_TEMP, F32_OUTER_EPS,
};
use crate::cde::surrogate::ConcaveSurrogate;
use crate::geom::poles::PolesSoa;
use crate::geom::{RigidTransform, Vec2};
use crate::solver::PreparedProblem;

thread_local! {
    /// Per-thread `eval_rot` count; Stage 2 reads the delta around a V13 bandit worker for trace telemetry.
    pub static EVAL_ROT_COUNT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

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
    pub float_pad: f64,
    pub pieces: Vec<CompiledPiece>,
    /// Permanent Finals `defect_zones` compiled as static obstacles at `(0, 0)` with exact flat slices.
    pub defects: Vec<RotEntry>,
    pub defect_raw_locals: Vec<Vec<Vec2>>,
    pub defect_verts_flat: Vec<Vec2f>,
    pub defect_chunks_flat: Vec<EdgeChunkf>,
}

impl CompiledProblem {
    pub fn compile(
        prep: &PreparedProblem,
        safe_gap: f64,
        sheet_margin: f64,
        uniform_bins: usize,
    ) -> Self {
        let float_pad =
            crate::cde::cde_float_pad_for_sheet(prep.problem.length, prep.problem.width);
        let pieces: Vec<CompiledPiece> = (0..prep.pieces.len())
            .map(|idx| CompiledPiece::compile(prep, idx, safe_gap, float_pad, uniform_bins))
            .collect();

        let empty_poles = PolesSoa::default();
        let mut defects = Vec::new();
        let mut defect_raw_locals = Vec::new();
        let mut defect_verts_flat = Vec::new();
        let mut defect_chunks_flat = Vec::new();

        for dz in prep
            .problem
            .constraints
            .defect_zones
            .iter()
            .filter(|dz| dz.len() >= 3)
        {
            let def_idx = defects.len() as u16;
            let surr = ConcaveSurrogate::compile_polygon(dz, safe_gap, float_pad);
            let mut entry =
                RotEntry::build_polygon(def_idx, BANK_DEFECT, &surr, &empty_poles, safe_gap, 0.0);
            let (vs, vl, cs, cl) = populate_exact_rotated_slices(
                &surr.raw_local,
                entry.sin_th,
                entry.cos_th,
                &mut defect_verts_flat,
                &mut defect_chunks_flat,
            );
            entry.verts_start = vs;
            entry.verts_len = vl;
            entry.chunks_start = cs;
            entry.chunks_len = cl;
            defect_raw_locals.push(surr.raw_local);
            defects.push(entry);
        }

        Self {
            sheet_l: prep.problem.length as f32,
            sheet_w: prep.problem.width as f32,
            sheet_margin: sheet_margin as f32,
            safe_gap,
            float_pad,
            pieces,
            defects,
            defect_raw_locals,
            defect_verts_flat,
            defect_chunks_flat,
        }
    }

    #[inline]
    pub fn defect_shape_ref(&self, def_idx: usize) -> ExactShapeRef<'_> {
        let entry = &self.defects[def_idx];
        let vs = entry.verts_start as usize;
        let vl = entry.verts_len as usize;
        let cs = entry.chunks_start as usize;
        let cl = entry.chunks_len as usize;
        ExactShapeRef {
            entry,
            verts: if vl > 0 {
                &self.defect_verts_flat[vs..vs + vl + 1]
            } else {
                &[]
            },
            chunks: if cl > 0 {
                &self.defect_chunks_flat[cs..cs + cl]
            } else {
                &[]
            },
            raw_local: &self.defect_raw_locals[def_idx],
        }
    }

    #[inline]
    pub fn piece_rot_collide(
        &self,
        si: usize,
        ri: usize,
        sj: usize,
        rj: usize,
        dx: f32,
        dy: f32,
    ) -> bool {
        let a = self.pieces[si].shape_ref_rot(ri);
        let b = self.pieces[sj].shape_ref_rot(rj);
        shapes_collide(&a, &b, dx as f64, dy as f64)
    }
}

const CUSTOM_ROT_SENTINEL: u16 = u16::MAX;
static NEXT_LAYOUT_UID: AtomicU32 = AtomicU32::new(1);

#[inline]
fn alloc_layout_uid() -> u32 {
    NEXT_LAYOUT_UID
        .fetch_add(1, Ordering::Relaxed)
        .wrapping_add(1)
        .max(1)
}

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

/// High-throughput Exact-CDE Collision Detection & Proxy-Loss Layout (`0.000 mm` bloat, `0` hot-loop heap allocs).
/// Supports both bounded sheets (`periodic_x = None`) and seamless periodic X-cylinders (`periodic_x = Some(P)`).
#[derive(Debug)]
pub struct CdeLayout<'p> {
    pub compiled: &'p CompiledProblem,
    layout_uid: u32,
    pub hot: Vec<PlacedHot>,
    pub meta: Vec<PlacedMeta>,
    custom_entries: Vec<RotEntry>,
    custom_verts_flat: Vec<Vec2f>,
    custom_chunks_flat: Vec<EdgeChunkf>,
    pub qt: HazardQuadtree,
    pub active_len: f32,
    pub periodic_x: Option<f32>,
    scratch_ids: Vec<u16>,
    scratch_cand_verts: Vec<Vec2f>,
    scratch_cand_chunks: Vec<EdgeChunkf>,
}

impl<'p> Clone for CdeLayout<'p> {
    fn clone(&self) -> Self {
        let new_uid = alloc_layout_uid();
        let mut custom_entries = self.custom_entries.clone();
        for e in &mut custom_entries {
            e.owner_layout_uid = new_uid;
        }
        Self {
            compiled: self.compiled,
            layout_uid: new_uid,
            hot: self.hot.clone(),
            meta: self.meta.clone(),
            custom_entries,
            custom_verts_flat: self.custom_verts_flat.clone(),
            custom_chunks_flat: self.custom_chunks_flat.clone(),
            qt: self.qt.clone(),
            active_len: self.active_len,
            periodic_x: self.periodic_x,
            scratch_ids: Vec::with_capacity(self.scratch_ids.capacity().max(64)),
            scratch_cand_verts: Vec::with_capacity(self.scratch_cand_verts.capacity()),
            scratch_cand_chunks: Vec::with_capacity(self.scratch_cand_chunks.capacity()),
        }
    }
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
        let max_v = compiled
            .pieces
            .iter()
            .map(|p| p.raw_local_slice().len())
            .max()
            .unwrap_or(64);
        Self {
            compiled,
            layout_uid: alloc_layout_uid(),
            hot: Vec::with_capacity(expected_items),
            meta: Vec::with_capacity(expected_items),
            custom_entries: Vec::new(),
            custom_verts_flat: Vec::new(),
            custom_chunks_flat: Vec::new(),
            qt,
            active_len,
            periodic_x,
            scratch_ids: Vec::with_capacity(64),
            scratch_cand_verts: Vec::with_capacity(max_v + 2),
            scratch_cand_chunks: Vec::with_capacity(num_exact_chunks(max_v) + 2),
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

    #[inline]
    pub fn shape_ref_of(&self, item_id: usize) -> ExactShapeRef<'_> {
        let h = &self.hot[item_id];
        let cp = &self.compiled.pieces[h.spec_idx as usize];
        if h.rot_idx == CUSTOM_ROT_SENTINEL {
            let entry = &self.custom_entries[h.custom_slot as usize];
            if entry.is_circle || entry.verts_len == 0 {
                ExactShapeRef {
                    entry,
                    verts: &[],
                    chunks: &[],
                    raw_local: &[],
                }
            } else {
                let vs = entry.verts_start as usize;
                let vl = entry.verts_len as usize;
                let cs = entry.chunks_start as usize;
                let cl = entry.chunks_len as usize;
                ExactShapeRef {
                    entry,
                    verts: &self.custom_verts_flat[vs..vs + vl + 1],
                    chunks: &self.custom_chunks_flat[cs..cs + cl],
                    raw_local: cp.raw_local_slice(),
                }
            }
        } else {
            cp.shape_ref_rot(h.rot_idx as usize)
        }
    }

    #[inline]
    fn prepare_entry_scratch(&mut self, entry: &RotEntry) {
        let needs_scratch = !entry.is_circle
            && (entry.bank_kind == BANK_STACK_TEMP
                || (entry.bank_kind == BANK_CUSTOM && entry.owner_layout_uid != self.layout_uid));
        if !needs_scratch {
            return;
        }
        let raw = self.compiled.pieces[entry.spec_idx as usize].raw_local_slice();
        let nv = raw.len();
        if nv < 3 {
            self.scratch_cand_verts.clear();
            self.scratch_cand_chunks.clear();
            return;
        }
        let nc = num_exact_chunks(nv);
        self.scratch_cand_verts.resize(nv + 1, Vec2f::default());
        self.scratch_cand_chunks.resize(nc, EdgeChunkf::default());
        overwrite_exact_rotated_slices(
            raw,
            entry.sin_th,
            entry.cos_th,
            &mut self.scratch_cand_verts,
            &mut self.scratch_cand_chunks,
        );
    }

    #[inline]
    fn resolve_entry_ref<'a>(
        compiled: &'a CompiledProblem,
        layout_uid: u32,
        custom_verts_flat: &'a [Vec2f],
        custom_chunks_flat: &'a [EdgeChunkf],
        scratch_v: &'a [Vec2f],
        scratch_c: &'a [EdgeChunkf],
        entry: &'a RotEntry,
    ) -> ExactShapeRef<'a> {
        if entry.is_circle {
            return ExactShapeRef {
                entry,
                verts: &[],
                chunks: &[],
                raw_local: &[],
            };
        }
        match entry.bank_kind {
            BANK_PIECE => {
                let cp = &compiled.pieces[entry.spec_idx as usize];
                let vs = entry.verts_start as usize;
                let vl = entry.verts_len as usize;
                let cs = entry.chunks_start as usize;
                let cl = entry.chunks_len as usize;
                ExactShapeRef {
                    entry,
                    verts: &cp.exact_verts_flat[vs..vs + vl + 1],
                    chunks: &cp.exact_chunks_flat[cs..cs + cl],
                    raw_local: cp.raw_local_slice(),
                }
            }
            BANK_CUSTOM
                if entry.owner_layout_uid == layout_uid
                    && (entry.verts_start as usize) + (entry.verts_len as usize)
                        < custom_verts_flat.len()
                    && (entry.chunks_start as usize) + (entry.chunks_len as usize)
                        <= custom_chunks_flat.len() =>
            {
                let cp = &compiled.pieces[entry.spec_idx as usize];
                let vs = entry.verts_start as usize;
                let vl = entry.verts_len as usize;
                let cs = entry.chunks_start as usize;
                let cl = entry.chunks_len as usize;
                ExactShapeRef {
                    entry,
                    verts: &custom_verts_flat[vs..vs + vl + 1],
                    chunks: &custom_chunks_flat[cs..cs + cl],
                    raw_local: cp.raw_local_slice(),
                }
            }
            BANK_DEFECT => compiled.defect_shape_ref(entry.spec_idx as usize),
            _ => {
                let cp = &compiled.pieces[entry.spec_idx as usize];
                ExactShapeRef {
                    entry,
                    verts: scratch_v,
                    chunks: scratch_c,
                    raw_local: cp.raw_local_slice(),
                }
            }
        }
    }

    /// Exact `f64` relative X displacement `tx_b - tx_a`, wrapped onto `[-P/2, P/2]` in periodic cylinder mode.
    #[inline]
    pub fn rel_dx_f64(&self, tx_a: f32, tx_b: f32) -> f64 {
        let raw = (tx_b as f64) - (tx_a as f64);
        if let Some(p) = self.periodic_x {
            let p64 = p as f64;
            raw - p64 * (raw / p64).round()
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
            let s_cand = Self::resolve_entry_ref(
                self.compiled,
                self.layout_uid,
                &self.custom_verts_flat,
                &self.custom_chunks_flat,
                &[],
                &[],
                entry,
            );
            for di in 0..self.compiled.defects.len() {
                let s_def = self.compiled.defect_shape_ref(di);
                loss += 2.5 * shapes_pair_loss(&s_def, &s_cand, tx as f64, ty as f64);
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
        if !self.compiled.defects.is_empty() {
            let s_cand = Self::resolve_entry_ref(
                self.compiled,
                self.layout_uid,
                &self.custom_verts_flat,
                &self.custom_chunks_flat,
                &[],
                &[],
                entry,
            );
            for di in 0..self.compiled.defects.len() {
                let s_def = self.compiled.defect_shape_ref(di);
                if shapes_collide(&s_def, &s_cand, tx as f64, ty as f64) {
                    return true;
                }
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
        let mut entry = cp.entry_at_angle(theta_rad);
        entry.bank_kind = BANK_CUSTOM;
        entry.owner_layout_uid = self.layout_uid;
        let (vs, vl, cs, cl) = populate_exact_rotated_slices(
            cp.raw_local_slice(),
            entry.sin_th,
            entry.cos_th,
            &mut self.custom_verts_flat,
            &mut self.custom_chunks_flat,
        );
        entry.verts_start = vs;
        entry.verts_len = vl;
        entry.chunks_start = cs;
        entry.chunks_len = cl;

        let surr_aabb = entry.surr_aabb.shifted(tx, ty);
        let raw_aabb = entry.raw_aabb.shifted(tx, ty);
        let theta_norm = entry.theta_rad;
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
            theta_rad: theta_norm,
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

    /// Moves an active item to an arbitrary continuous angle `(theta_rad, tx, ty)` (overwrites custom slices in-place).
    #[inline]
    pub fn move_to_angle(&mut self, id: u16, theta_rad: f64, tx: f32, ty: f32) {
        let u = id as usize;
        let spec_idx = self.hot[u].spec_idx as usize;
        let cp = &self.compiled.pieces[spec_idx];
        if cp.is_circle {
            self.move_to_rot(id, 0, tx, ty);
            return;
        }
        let tx = self.normalize_x(tx);
        let mut entry = cp.entry_at_angle(theta_rad);
        entry.bank_kind = BANK_CUSTOM;
        entry.owner_layout_uid = self.layout_uid;
        let old_b = self.hot[u].surr_aabb;
        let new_b = entry.surr_aabb.shifted(tx, ty);

        if self.hot[u].rot_idx == CUSTOM_ROT_SENTINEL {
            let slot = self.hot[u].custom_slot as usize;
            let prev = self.custom_entries[slot];
            let vs = prev.verts_start as usize;
            let vl = prev.verts_len as usize;
            let cs = prev.chunks_start as usize;
            let cl = prev.chunks_len as usize;
            overwrite_exact_rotated_slices(
                cp.raw_local_slice(),
                entry.sin_th,
                entry.cos_th,
                &mut self.custom_verts_flat[vs..vs + vl + 1],
                &mut self.custom_chunks_flat[cs..cs + cl],
            );
            entry.verts_start = prev.verts_start;
            entry.verts_len = prev.verts_len;
            entry.chunks_start = prev.chunks_start;
            entry.chunks_len = prev.chunks_len;
            self.custom_entries[slot] = entry;
        } else {
            let (vs, vl, cs, cl) = populate_exact_rotated_slices(
                cp.raw_local_slice(),
                entry.sin_th,
                entry.cos_th,
                &mut self.custom_verts_flat,
                &mut self.custom_chunks_flat,
            );
            entry.verts_start = vs;
            entry.verts_len = vl;
            entry.chunks_start = cs;
            entry.chunks_len = cl;
            let slot = self.custom_entries.len() as u16;
            self.custom_entries.push(entry);
            self.hot[u].rot_idx = CUSTOM_ROT_SENTINEL;
            self.hot[u].custom_slot = slot;
        }
        self.hot[u].tx = tx;
        self.hot[u].ty = ty;
        self.hot[u].surr_aabb = new_b;
        self.meta[u].theta_rad = entry.theta_rad;
        self.meta[u].raw_aabb = entry.raw_aabb.shifted(tx, ty);
        if self.hot[u].active {
            self.qt.move_item(id, old_b, new_b, self.periodic_x);
        }
    }

    /// Fail-fast binary feasibility check (`true` iff candidate violates walls, defects, or `safe_gap` with any active neighbor).
    #[inline]
    pub fn collides_entry(
        &mut self,
        entry: &RotEntry,
        tx: f32,
        ty: f32,
        ignore_id: Option<u16>,
    ) -> bool {
        let tx = self.normalize_x(tx);
        self.prepare_entry_scratch(entry);
        if self.violates_boundary_or_defects(entry, tx, ty) {
            return true;
        }
        let world_b = entry.surr_aabb.shifted(tx, ty);
        let mut cands = std::mem::take(&mut self.scratch_ids);
        self.qt.query(world_b, self.periodic_x, ignore_id, &mut cands);

        let s_cand = Self::resolve_entry_ref(
            self.compiled,
            self.layout_uid,
            &self.custom_verts_flat,
            &self.custom_chunks_flat,
            &self.scratch_cand_verts,
            &self.scratch_cand_chunks,
            entry,
        );
        let mut hit = false;
        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx64 = self.rel_dx_f64(nh.tx, tx);
            let dy64 = (ty as f64) - (nh.ty as f64);
            let s_nei = self.shape_ref_of(nid as usize);
            if shapes_collide(&s_nei, &s_cand, dx64, dy64) {
                hit = true;
                break;
            }
        }
        self.scratch_ids = cands;
        hit
    }

    /// Evaluates GLS-weighted Exact-CDE loss for `entry` at `(tx, ty)`.
    /// **Exact soundness & zero-bloat invariant:** returns `0.0` IF AND ONLY IF strictly inside walls,
    /// outside defects, and every active neighbor has exact Euclidean clearance `>= safe_gap` (`0.000 mm` bloat!).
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
        self.prepare_entry_scratch(entry);
        let mut total = self.boundary_and_defect_loss(entry, tx, ty);
        let world_b = entry.surr_aabb.shifted(tx, ty);
        let mut cands = std::mem::take(&mut self.scratch_ids);
        self.qt.query(world_b, self.periodic_x, ignore_id, &mut cands);

        let s_cand = Self::resolve_entry_ref(
            self.compiled,
            self.layout_uid,
            &self.custom_verts_flat,
            &self.custom_chunks_flat,
            &self.scratch_cand_verts,
            &self.scratch_cand_chunks,
            entry,
        );
        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx64 = self.rel_dx_f64(nh.tx, tx);
            let dy64 = (ty as f64) - (nh.ty as f64);
            let s_nei = self.shape_ref_of(nid as usize);
            let raw = shapes_pair_loss(&s_nei, &s_cand, dx64, dy64);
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
        EVAL_ROT_COUNT.with(|c| c.set(c.get() + 1));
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

    /// Collects up to `3` exact separating half-plane contacts per nearby active neighbor within `horizon` mm
    /// around item `id` (with `nid` as `A` and `id` as `B`, so `(nx, ny)` points from `nid` toward `id`).
    pub fn collect_item_contacts(
        &mut self,
        id: u16,
        horizon: f64,
        out: &mut Vec<(u16, PairContact)>,
    ) {
        out.clear();
        let u = id as usize;
        if !self.hot[u].active {
            return;
        }
        let tx = self.hot[u].tx;
        let ty = self.hot[u].ty;
        let pad = (self.compiled.safe_gap + horizon.max(0.0)) as f32 + 4.0 * F32_OUTER_EPS;
        let rb = self.meta[u].raw_aabb;
        let qbox = Aabbf {
            min_x: rb.min_x - pad,
            min_y: rb.min_y - pad,
            max_x: rb.max_x + pad,
            max_y: rb.max_y + pad,
        };
        let mut cands = std::mem::take(&mut self.scratch_ids);
        self.qt.query(qbox, self.periodic_x, Some(id), &mut cands);

        let s_me = self.shape_ref_of(u);
        let mut pair_buf = [PairContact::default(); 3];
        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx64 = self.rel_dx_f64(nh.tx, tx);
            let dy64 = (ty as f64) - (nh.ty as f64);
            let s_nei = self.shape_ref_of(nid as usize);
            let k = collect_pair_contacts(&s_nei, &s_me, dx64, dy64, horizon, &mut pair_buf);
            for c in pair_buf.iter().take(k) {
                out.push((nid, *c));
            }
        }
        self.scratch_ids = cands;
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

        let s_me = self.shape_ref_of(u);
        for &nid in &cands {
            let nh = &self.hot[nid as usize];
            if !nh.active {
                continue;
            }
            let dx64 = self.rel_dx_f64(nh.tx, tx);
            let dy64 = (ty as f64) - (nh.ty as f64);
            let s_nei = self.shape_ref_of(nid as usize);
            let raw = shapes_pair_loss(&s_nei, &s_me, dx64, dy64);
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
        build_instance, exact_instances_dist, instances_to_solution, instances_violate_gap,
        STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN,
    };
    use crate::verifier::verify_solution;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    use std::fs;
    use std::path::PathBuf;
    use std::time::Instant;

    #[test]
    fn exact_cde_is_100_percent_sound_and_zero_bloat_on_300_real_85v_and_256v_polygons() {
        let root_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .to_path_buf();
        let train_dir = root_dir.join("train");
        if !train_dir.exists() {
            return;
        }
        let mut files: Vec<PathBuf> = fs::read_dir(&train_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        files.sort();

        // Collect >= 35 train files + 256-vertex adversarial files (`adv_12`, `adv_16`)
        let mut sample_paths: Vec<PathBuf> = files.into_iter().step_by(24).collect();
        let adv_dir = root_dir.join("adversarial_tests");
        for adv_name in ["adv_12_spiral_256v_x4.json", "adv_16_heavy_256v_x40.json"] {
            let p = adv_dir.join(adv_name);
            if p.exists() {
                sample_paths.push(p);
            }
        }

        let mut rng = StdRng::seed_from_u64(2026_1215);
        let mut total_polys_checked = 0usize;
        let mut high_vert_85_checked = 0usize;
        let mut heavy_256_checked = 0usize;
        let mut zero_loss_pairs_verified = 0usize;
        let mut razor_gap_checks = 0usize;

        for path in &sample_paths {
            let prob = read_problem(path).unwrap();
            for sp in &prob.pieces {
                if let Shape::Polygon { vertices } = &sp.shape {
                    total_polys_checked += 1;
                    if vertices.len() >= 80 {
                        high_vert_85_checked += 1;
                    }
                    if vertices.len() >= 200 {
                        heavy_256_checked += 1;
                    }
                }
            }

            let prep = PreparedProblem::new(prob);
            let compiled =
                CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);

            // 1. Random near-contact soundness + zero-false-positive audit
            for _ in 0..350 {
                let sa = rng.gen_range(0..prep.pieces.len());
                let sb = rng.gen_range(0..prep.pieces.len());
                let ra = rng.gen_range(0..compiled.pieces[sa].rot_bank.len());
                let rb = rng.gen_range(0..compiled.pieces[sb].rot_bank.len());
                let sha = compiled.pieces[sa].shape_ref_rot(ra);
                let shb = compiled.pieces[sb].shape_ref_rot(rb);

                let span = (compiled.pieces[sa].bounding_radius
                    + compiled.pieces[sb].bounding_radius)
                    * 1.05;
                let tx_a = 2000.0f32;
                let ty_a = 750.0f32;
                let tx_b = tx_a + rng.gen_range(-span..=span);
                let ty_b = ty_a + rng.gen_range(-span..=span);
                let dx64 = (tx_b as f64) - (tx_a as f64);
                let dy64 = (ty_b as f64) - (ty_a as f64);

                let collides = shapes_collide(&sha, &shb, dx64, dy64);
                let loss = shapes_pair_loss(&sha, &shb, dx64, dy64);
                assert_eq!(
                    collides,
                    loss > 0.0,
                    "shapes_collide and shapes_pair_loss>0 must agree identically"
                );

                let tfa = RigidTransform::around_pivot(
                    sha.entry.theta_rad,
                    compiled.pieces[sa].pivot,
                    Vec2::new(tx_a as f64, ty_a as f64),
                );
                let tfb = RigidTransform::around_pivot(
                    shb.entry.theta_rad,
                    compiled.pieces[sb].pivot,
                    Vec2::new(tx_b as f64, ty_b as f64),
                );
                let ia = build_instance(&prep, sa, 1, tfa);
                let ib = build_instance(&prep, sb, 1, tfb);
                let exact_d = exact_instances_dist(&ia, &ib, &prep);

                if !collides {
                    assert!(
                        !instances_violate_gap(&ia, &ib, &prep, 1.0 - 1e-6),
                        "FALSE NEGATIVE on {} specs ({}, {}): Exact-CDE reported 0 while exact f64 dist = {:.6} mm!",
                        path.display(),
                        sa,
                        sb,
                        exact_d
                    );
                    zero_loss_pairs_verified += 1;
                } else {
                    assert!(
                        exact_d < STAGE2_SAFE_GAP + 1e-4,
                        "FALSE POSITIVE (bloat!) on {} specs ({}, {}): Exact-CDE reported collision at exact f64 dist = {:.6} mm (> {:.4} mm)!",
                        path.display(),
                        sa,
                        sb,
                        exact_d,
                        STAGE2_SAFE_GAP
                    );
                }
            }

            // 2. Razor-thin 1.002 mm (`0.0` loss) vs 0.998 mm (`> 0.0` loss) bisection probe on highest-vertex piece
            if let Some((hi_sp, _)) = prep
                .pieces
                .iter()
                .enumerate()
                .filter(|(_, p)| p.clean_poly.len() >= 20)
                .max_by_key(|(_, p)| p.clean_poly.len())
            {
                let sha = compiled.pieces[hi_sp].shape_ref_rot(0);
                let r_idx_b = (compiled.pieces[hi_sp].rot_bank.len() / 2).max(0);
                let shb = compiled.pieces[hi_sp].shape_ref_rot(r_idx_b);
                let piv = compiled.pieces[hi_sp].pivot;
                let tfa = RigidTransform::around_pivot(sha.entry.theta_rad, piv, Vec2::ZERO);
                let ia = build_instance(&prep, hi_sp, 1, tfa);

                let dist_at = |x: f64| -> f64 {
                    let tfb =
                        RigidTransform::around_pivot(shb.entry.theta_rad, piv, Vec2::new(x, 0.0));
                    let ib = build_instance(&prep, hi_sp, 1, tfb);
                    exact_instances_dist(&ia, &ib, &prep)
                };

                // Binary search exact `f64` distance = 1.0020 mm along +X
                let mut lo = 0.0_f64;
                let mut hi = (compiled.pieces[hi_sp].bounding_radius as f64) * 2.5 + 10.0;
                if dist_at(lo) == 0.0 && dist_at(hi) > 2.0 {
                    for _ in 0..46 {
                        let mid = 0.5 * (lo + hi);
                        if dist_at(mid) < 1.0020 {
                            lo = mid;
                        } else {
                            hi = mid;
                        }
                    }
                    let x_clear = hi;
                    let d_clear = dist_at(x_clear);
                    if (d_clear - 1.0020).abs() < 4e-4 {
                        assert_eq!(
                            shapes_pair_loss(&sha, &shb, x_clear, 0.0),
                            0.0,
                            "Expected 0.0 loss at exact gap {:.5} mm (> 1.0005 mm) on {}",
                            d_clear,
                            path.display()
                        );
                        assert!(!shapes_collide(&sha, &shb, x_clear, 0.0));
                        razor_gap_checks += 1;
                    }

                    // Binary search exact `f64` distance = 0.9980 mm along +X
                    let mut lo2 = 0.0_f64;
                    let mut hi2 = x_clear;
                    for _ in 0..46 {
                        let mid = 0.5 * (lo2 + hi2);
                        if dist_at(mid) < 0.9980 {
                            lo2 = mid;
                        } else {
                            hi2 = mid;
                        }
                    }
                    let x_hit = lo2;
                    let d_hit = dist_at(x_hit);
                    if d_hit < 0.9990 {
                        assert!(
                            shapes_pair_loss(&sha, &shb, x_hit, 0.0) > 0.0,
                            "Expected > 0.0 loss at exact gap {:.5} mm (< 1.0005 mm) on {}",
                            d_hit,
                            path.display()
                        );
                        assert!(shapes_collide(&sha, &shb, x_hit, 0.0));
                    }
                }
            }

            if total_polys_checked >= 360 && heavy_256_checked >= 2 {
                break;
            }
        }

        assert!(
            total_polys_checked >= 300,
            "expected >= 300 real polygons, checked {total_polys_checked}"
        );
        assert!(
            high_vert_85_checked >= 15,
            "expected >= 15 80+ vertex curved polygons, got {high_vert_85_checked}"
        );
        assert!(
            razor_gap_checks >= 20,
            "expected >= 20 razor 1.002mm/0.998mm checks, got {razor_gap_checks}"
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

        cde.push_rot(1, 1, 0, 50.0, 50.0);
        let pocket_loss = cde.eval_rot(0, 0, 95.0, 95.0, None, None);
        assert_eq!(
            pocket_loss, 0.0,
            "Circle must fit inside L-shape's concave pocket without false convex-hull collision!"
        );
        cde.push_rot(0, 1, 0, 95.0, 95.0);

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
    fn foreign_custom_rot_entry_across_two_cde_layouts_never_panics_and_matches_exact() {
        // Regression test for `cylinder.rs` unrolling: `cyl_cde.entry_of(i)` (`BANK_CUSTOM` with `verts_start > 0`)
        // passed into a separate `sheet_cde` whose `custom_verts_flat` is empty!
        let prob = Problem {
            length: 800.0,
            width: 400.0,
            pieces: vec![PieceSpec {
                id: "L_CYL".into(),
                quantity: 2,
                shape: Shape::Polygon {
                    vertices: vec![
                        Vec2::new(0.0, 0.0),
                        Vec2::new(130.0, 0.0),
                        Vec2::new(130.0, 40.0),
                        Vec2::new(40.0, 40.0),
                        Vec2::new(40.0, 130.0),
                        Vec2::new(0.0, 130.0),
                    ],
                },
            }],
            constraints: Constraints {
                defect_zones: vec![vec![
                    Vec2::new(500.0, 50.0),
                    Vec2::new(560.0, 50.0),
                    Vec2::new(560.0, 110.0),
                    Vec2::new(500.0, 110.0),
                ]],
                ..Constraints::default()
            },
        };
        let prep = PreparedProblem::new(prob);
        let compiled = CompiledProblem::compile(&prep, STAGE2_SAFE_GAP, STAGE2_SHEET_MARGIN, 64);

        let mut cyl_cde = CdeLayout::new(&compiled, 8, 400.0, Some(400.0));
        cyl_cde.push_angle(0, 1, 0.371, 100.0, 100.0);
        cyl_cde.push_angle(0, 1, 1.113, 250.0, 220.0);
        let foreign_entry = *cyl_cde.entry_of(1);
        assert_eq!(foreign_entry.bank_kind, BANK_CUSTOM);
        assert!(foreign_entry.verts_start > 0);

        let mut sheet_cde = CdeLayout::new(&compiled, 8, 800.0, None);
        sheet_cde.push_rot(0, 1, 0, 120.0, 120.0);
        // `sheet_cde.custom_verts_flat` is EMPTY (len == 0), while `foreign_entry.verts_start > 0`!
        let hit_near = sheet_cde.collides_entry(&foreign_entry, 125.0, 125.0, None);
        let loss_near = sheet_cde.eval_entry(&foreign_entry, 125.0, 125.0, None, None);
        assert!(hit_near && loss_near > 0.0);

        let hit_clear = sheet_cde.collides_entry(&foreign_entry, 320.0, 220.0, None);
        let loss_clear = sheet_cde.eval_entry(&foreign_entry, 320.0, 220.0, None, None);
        assert!(!hit_clear && loss_clear == 0.0);

        // Also test defect collision path (`&self` without scratch) with foreign `BANK_CUSTOM`
        assert!(sheet_cde.violates_boundary_or_defects(&foreign_entry, 520.0, 80.0));
        assert!(sheet_cde.boundary_and_defect_loss(&foreign_entry, 520.0, 80.0) > 0.0);
    }

    #[test]
    fn exact_cde_achieves_over_8x_speedup_vs_legacy_loss_on_500_piece_dense_garment_layout() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("train");
        if !root.exists() {
            return;
        }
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

        let mut rng = StdRng::seed_from_u64(42);
        let n_items = 500usize;
        let mut legacy_insts = Vec::with_capacity(n_items);
        let mut cde = CdeLayout::new(&compiled, n_items, 6000.0, None);

        for i in 0..n_items {
            let sp = i % prep.pieces.len();
            let r_idx = rng.gen_range(0..compiled.pieces[sp].rot_bank.len()) as u16;
            let theta = compiled.pieces[sp].rot_bank[r_idx as usize].theta_rad;
            let tx = rng.gen_range(200.0f32..5800.0f32);
            let ty = rng.gen_range(150.0f32..1350.0f32);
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

        let n_probes = 15_000usize;
        let mut probes = Vec::with_capacity(n_probes);
        for k in 0..n_probes {
            let item_id = k % n_items;
            let sp = item_id % prep.pieces.len();
            let r_idx = rng.gen_range(0..compiled.pieces[sp].rot_bank.len()) as u16;
            let theta = compiled.pieces[sp].rot_bank[r_idx as usize].theta_rad;
            let tx = if k % 4 == 0 {
                rng.gen_range(200.0f32..5800.0f32)
            } else {
                (cde.hot[item_id].tx + rng.gen_range(-45.0f32..45.0f32)).clamp(180.0, 5820.0)
            };
            let ty = if k % 4 == 0 {
                rng.gen_range(150.0f32..1350.0f32)
            } else {
                (cde.hot[item_id].ty + rng.gen_range(-45.0f32..45.0f32)).clamp(140.0, 1360.0)
            };
            probes.push((item_id, sp, r_idx, theta, tx, ty));
        }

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
            "[Exact-CDE 500p Bench] Legacy={:.0} probes/s | Exact-CDE={:.0} probes/s | Speedup={:.1}x (sinks: {:.1}, {:.1})",
            leg_rate, cde_rate, speedup, sink_leg, sink_cde
        );
        assert!(
            speedup >= 8.0,
            "Expected Exact-CDE speedup >= 8x over legacy loss.rs on 500-piece dense layout, measured {:.2}x (legacy {:.0}/s vs cde {:.0}/s)",
            speedup,
            leg_rate,
            cde_rate
        );
    }
}

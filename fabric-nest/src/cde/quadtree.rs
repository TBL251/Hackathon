use rand::rngs::StdRng;
use rand::Rng;

use crate::cde::rot_bank::{Aabbf, Vec2f};

const NX: usize = 64;
const NY: usize = 16;
const NUM_CELLS: usize = NX * NY; // 1024
const INLINE_CAP: usize = 12;

#[derive(Clone, Debug)]
struct CellBucket {
    len: u8,
    inline: [u16; INLINE_CAP],
    overflow: Vec<u16>,
}

impl Default for CellBucket {
    fn default() -> Self {
        Self {
            len: 0,
            inline: [0; INLINE_CAP],
            overflow: Vec::new(),
        }
    }
}

impl CellBucket {
    #[inline]
    fn clear(&mut self) {
        self.len = 0;
        self.overflow.clear();
    }

    #[inline]
    fn push(&mut self, id: u16) {
        let l = self.len as usize;
        if l < INLINE_CAP {
            self.inline[l] = id;
            self.len += 1;
        } else {
            self.overflow.push(id);
        }
    }

    #[inline]
    fn remove(&mut self, id: u16) -> bool {
        let l = self.len as usize;
        for i in 0..l {
            if self.inline[i] == id {
                if let Some(popped) = self.overflow.pop() {
                    self.inline[i] = popped;
                } else {
                    self.inline[i] = self.inline[l - 1];
                    self.len -= 1;
                }
                return true;
            }
        }
        if let Some(pos) = self.overflow.iter().position(|&x| x == id) {
            self.overflow.swap_remove(pos);
            return true;
        }
        false
    }

    #[inline]
    fn total_len(&self) -> usize {
        (self.len as usize) + self.overflow.len()
    }
}

/// Combined O(1) inline broadphase grid + L1-resident 4-level Mipmap Hazard Quadtree Pyramid (`2.7 KB`).
/// Supports both standard bounded strips and periodic X-cylinders (`periodic_x = Some(P)`).
#[derive(Clone, Debug)]
pub struct HazardQuadtree {
    span_x: f32,
    span_y: f32,
    inv_cx: f32,
    inv_cy: f32,
    cells: Vec<CellBucket>,
    /// Permanent defect count per leaf cell (`> 0` if a Finals `defect_zone` overlaps this cell).
    defect_leaf: [u8; NUM_CELLS],
    /// Level 0 (64x16): total active pieces + permanent defects in each leaf.
    occ0: [u16; NUM_CELLS],
    /// Level 1 (32x8): number of non-empty 2x2 children in `occ0`.
    occ1: [u8; 256],
    /// Level 2 (16x4): number of non-empty 2x2 children in `occ1`.
    occ2: [u8; 64],
    /// Level 3 (8x2): number of non-empty 2x2 children in `occ2`.
    occ3: [u8; 16],
    stamp_gen: u32,
    seen_stamp: Vec<u32>,
}

impl HazardQuadtree {
    pub fn new(max_x_span: f32, sheet_w: f32, max_items: usize) -> Self {
        let sx = max_x_span.max(100.0);
        let sy = sheet_w.max(10.0);
        Self {
            span_x: sx,
            span_y: sy,
            inv_cx: (NX as f32) / sx,
            inv_cy: (NY as f32) / sy,
            cells: (0..NUM_CELLS).map(|_| CellBucket::default()).collect(),
            defect_leaf: [0; NUM_CELLS],
            occ0: [0; NUM_CELLS],
            occ1: [0; 256],
            occ2: [0; 64],
            occ3: [0; 16],
            stamp_gen: 1,
            seen_stamp: vec![0; max_items.max(64)],
        }
    }

    pub fn ensure_item_capacity(&mut self, cap: usize) {
        if self.seen_stamp.len() < cap {
            self.seen_stamp.resize(cap, 0);
        }
    }

    pub fn clear_items(&mut self) {
        for c in &mut self.cells {
            c.clear();
        }
        self.occ0 = [0; NUM_CELLS];
        self.occ1 = [0; 256];
        self.occ2 = [0; 64];
        self.occ3 = [0; 16];
        for idx in 0..NUM_CELLS {
            if self.defect_leaf[idx] > 0 {
                let ix = idx & (NX - 1);
                let iy = idx >> 6;
                self.inc_leaf(ix, iy);
            }
        }
    }

    /// Stamps a permanent Finals `defect_zone` AABB into the hazard pyramid.
    pub fn stamp_defect_aabb(&mut self, b: Aabbf) {
        let (x0, x1, y0, y1) = self.clamp_range(b);
        for iy in y0..=y1 {
            for ix in x0..=x1 {
                let idx = (iy << 6) | ix;
                if self.defect_leaf[idx] == 0 {
                    self.defect_leaf[idx] = 1;
                    self.inc_leaf(ix, iy);
                }
            }
        }
    }

    #[inline]
    fn inc_leaf(&mut self, ix: usize, iy: usize) {
        let i0 = (iy << 6) | ix;
        let prev0 = self.occ0[i0];
        self.occ0[i0] = prev0.saturating_add(1);
        if prev0 == 0 {
            let i1 = ((iy >> 1) << 5) | (ix >> 1);
            let prev1 = self.occ1[i1];
            self.occ1[i1] = prev1 + 1;
            if prev1 == 0 {
                let i2 = ((iy >> 2) << 4) | (ix >> 2);
                let prev2 = self.occ2[i2];
                self.occ2[i2] = prev2 + 1;
                if prev2 == 0 {
                    let i3 = ((iy >> 3) << 3) | (ix >> 3);
                    self.occ3[i3] += 1;
                }
            }
        }
    }

    #[inline]
    fn dec_leaf(&mut self, ix: usize, iy: usize) {
        let i0 = (iy << 6) | ix;
        debug_assert!(self.occ0[i0] > 0);
        self.occ0[i0] -= 1;
        if self.occ0[i0] == 0 {
            let i1 = ((iy >> 1) << 5) | (ix >> 1);
            self.occ1[i1] -= 1;
            if self.occ1[i1] == 0 {
                let i2 = ((iy >> 2) << 4) | (ix >> 2);
                self.occ2[i2] -= 1;
                if self.occ2[i2] == 0 {
                    let i3 = ((iy >> 3) << 3) | (ix >> 3);
                    self.occ3[i3] -= 1;
                }
            }
        }
    }

    #[inline]
    fn clamp_range(&self, b: Aabbf) -> (usize, usize, usize, usize) {
        let x0 = ((b.min_x * self.inv_cx).floor() as isize).clamp(0, (NX - 1) as isize) as usize;
        let x1 = ((b.max_x * self.inv_cx).floor() as isize).clamp(0, (NX - 1) as isize) as usize;
        let y0 = ((b.min_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let y1 = ((b.max_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        (x0, x1.max(x0), y0, y1.max(y0))
    }

    #[inline]
    fn for_each_cell_x<F: FnMut(usize)>(
        &self,
        min_x: f32,
        max_x: f32,
        periodic_x: Option<f32>,
        mut f: F,
    ) {
        if let Some(p) = periodic_x {
            if max_x - min_x >= p {
                let max_ix = ((p * self.inv_cx).ceil() as usize).clamp(1, NX) - 1;
                for ix in 0..=max_ix {
                    f(ix);
                }
                return;
            }
            let p_cells = ((p * self.inv_cx).ceil() as usize).clamp(1, NX);
            let w0 = min_x.rem_euclid(p);
            let w1 = max_x.rem_euclid(p);
            let ix0 = ((w0 * self.inv_cx).floor() as usize).min(p_cells - 1);
            let ix1 = ((w1 * self.inv_cx).floor() as usize).min(p_cells - 1);
            if w0 <= w1 {
                for ix in ix0..=ix1 {
                    f(ix);
                }
            } else {
                for ix in ix0..p_cells {
                    f(ix);
                }
                if ix1 < ix0 {
                    for ix in 0..=ix1 {
                        f(ix);
                    }
                }
            }
        } else {
            let x0 = ((min_x * self.inv_cx).floor() as isize).clamp(0, (NX - 1) as isize) as usize;
            let x1 = ((max_x * self.inv_cx).floor() as isize).clamp(0, (NX - 1) as isize) as usize;
            for ix in x0..=x1.max(x0) {
                f(ix);
            }
        }
    }

    #[inline]
    pub fn insert(&mut self, id: u16, b: Aabbf, periodic_x: Option<f32>) {
        self.ensure_item_capacity((id as usize) + 1);
        if periodic_x.is_none() {
            let (x0, x1, y0, y1) = self.clamp_range(b);
            for iy in y0..=y1 {
                let row = iy << 6;
                for ix in x0..=x1 {
                    let idx = row | ix;
                    let was_empty = self.cells[idx].total_len() == 0 && self.defect_leaf[idx] == 0;
                    self.cells[idx].push(id);
                    if was_empty {
                        self.inc_leaf(ix, iy);
                    } else {
                        self.occ0[idx] = self.occ0[idx].saturating_add(1);
                    }
                }
            }
            return;
        }
        let y0 = ((b.min_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let y1 = ((b.max_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let mut xs = [0usize; NX];
        let mut nx = 0usize;
        self.for_each_cell_x(b.min_x, b.max_x, periodic_x, |ix| {
            xs[nx] = ix;
            nx += 1;
        });
        for iy in y0..=y1.max(y0) {
            for &ix in &xs[..nx] {
                let idx = (iy << 6) | ix;
                let was_empty = self.cells[idx].total_len() == 0 && self.defect_leaf[idx] == 0;
                self.cells[idx].push(id);
                if was_empty {
                    self.inc_leaf(ix, iy);
                } else {
                    self.occ0[idx] = self.occ0[idx].saturating_add(1);
                }
            }
        }
    }

    #[inline]
    pub fn remove(&mut self, id: u16, b: Aabbf, periodic_x: Option<f32>) {
        if periodic_x.is_none() {
            let (x0, x1, y0, y1) = self.clamp_range(b);
            for iy in y0..=y1 {
                let row = iy << 6;
                for ix in x0..=x1 {
                    let idx = row | ix;
                    if self.cells[idx].remove(id) {
                        self.dec_leaf(ix, iy);
                    }
                }
            }
            return;
        }
        let y0 = ((b.min_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let y1 = ((b.max_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let mut xs = [0usize; NX];
        let mut nx = 0usize;
        self.for_each_cell_x(b.min_x, b.max_x, periodic_x, |ix| {
            xs[nx] = ix;
            nx += 1;
        });
        for iy in y0..=y1.max(y0) {
            for &ix in &xs[..nx] {
                let idx = (iy << 6) | ix;
                if self.cells[idx].remove(id) {
                    self.dec_leaf(ix, iy);
                }
            }
        }
    }

    #[inline]
    pub fn move_item(&mut self, id: u16, old_b: Aabbf, new_b: Aabbf, periodic_x: Option<f32>) {
        if periodic_x.is_none() {
            let r0 = self.clamp_range(old_b);
            let r1 = self.clamp_range(new_b);
            if r0 == r1 {
                return;
            }
        }
        self.remove(id, old_b, periodic_x);
        self.insert(id, new_b, periodic_x);
    }

    /// O(1) hierarchical mipmap check: returns `true` when every cell overlapping `b` is 100% empty
    /// (zero pieces AND zero permanent defect zones), allowing instant O(1) feasibility early-accept.
    #[inline]
    pub fn is_region_clear(&self, b: Aabbf, periodic_x: Option<f32>) -> bool {
        if periodic_x.is_some() {
            return false;
        }
        let (x0, x1, y0, y1) = self.clamp_range(b);
        if (x0 >> 2) == (x1 >> 2) && (y0 >> 2) == (y1 >> 2) {
            return self.occ2[((y0 >> 2) << 4) | (x0 >> 2)] == 0;
        }
        for by in (y0 >> 1)..=(y1 >> 1) {
            let row = by << 5;
            for bx in (x0 >> 1)..=(x1 >> 1) {
                if self.occ1[row | bx] != 0 {
                    return false;
                }
            }
        }
        true
    }

    /// Collects deduplicated candidate item indices overlapping `b` (excluding `ignore_id`).
    #[inline]
    pub fn query(
        &mut self,
        b: Aabbf,
        periodic_x: Option<f32>,
        ignore_id: Option<u16>,
        out: &mut Vec<u16>,
    ) {
        out.clear();
        if periodic_x.is_none() {
            let (x0, x1, y0, y1) = self.clamp_range(b);
            if (x0 >> 2) == (x1 >> 2)
                && (y0 >> 2) == (y1 >> 2)
                && self.occ2[((y0 >> 2) << 4) | (x0 >> 2)] == 0
            {
                return;
            }
            self.stamp_gen = self.stamp_gen.wrapping_add(1);
            if self.stamp_gen == 0 {
                self.seen_stamp.fill(0);
                self.stamp_gen = 1;
            }
            let stamp = self.stamp_gen;
            if let Some(ig) = ignore_id {
                let u = ig as usize;
                if u < self.seen_stamp.len() {
                    self.seen_stamp[u] = stamp;
                }
            }
            for iy in y0..=y1 {
                let row = iy << 6;
                for ix in x0..=x1 {
                    let idx = row | ix;
                    if self.occ0[idx] == 0 {
                        continue;
                    }
                    let bucket = &self.cells[idx];
                    let l = bucket.len as usize;
                    for k in 0..l {
                        let id = bucket.inline[k];
                        let u = id as usize;
                        if self.seen_stamp[u] != stamp {
                            self.seen_stamp[u] = stamp;
                            out.push(id);
                        }
                    }
                    for &id in &bucket.overflow {
                        let u = id as usize;
                        if self.seen_stamp[u] != stamp {
                            self.seen_stamp[u] = stamp;
                            out.push(id);
                        }
                    }
                }
            }
            return;
        }

        self.stamp_gen = self.stamp_gen.wrapping_add(1);
        if self.stamp_gen == 0 {
            self.seen_stamp.fill(0);
            self.stamp_gen = 1;
        }
        let stamp = self.stamp_gen;
        if let Some(ig) = ignore_id {
            let u = ig as usize;
            if u < self.seen_stamp.len() {
                self.seen_stamp[u] = stamp;
            }
        }

        let y0 = ((b.min_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let y1 = ((b.max_y * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
        let mut xs = [0usize; NX];
        let mut nx = 0usize;
        self.for_each_cell_x(b.min_x, b.max_x, periodic_x, |ix| {
            xs[nx] = ix;
            nx += 1;
        });

        for iy in y0..=y1.max(y0) {
            let row = iy << 6;
            for &ix in &xs[..nx] {
                let bucket = &self.cells[row | ix];
                let l = bucket.len as usize;
                for k in 0..l {
                    let id = bucket.inline[k];
                    let u = id as usize;
                    if self.seen_stamp[u] != stamp {
                        self.seen_stamp[u] = stamp;
                        out.push(id);
                    }
                }
                for &id in &bucket.overflow {
                    let u = id as usize;
                    if self.seen_stamp[u] != stamp {
                        self.seen_stamp[u] = stamp;
                        out.push(id);
                    }
                }
            }
        }
    }

    /// Samples an open/low-hazard pivot `(tx, ty)` clamped inside `[margin, active_len - margin] x [margin, W - margin]`
    /// for a rotated piece with `raw_aabb`, walking the Quadtree pyramid toward empty cavities.
    pub fn sample_open_cavity(
        &self,
        raw_aabb: Aabbf,
        active_len: f32,
        margin: f32,
        rng: &mut StdRng,
    ) -> Option<Vec2f> {
        let lo_x = margin - raw_aabb.min_x;
        let hi_x = (active_len - margin) - raw_aabb.max_x;
        let lo_y = margin - raw_aabb.min_y;
        let hi_y = (self.span_y - margin) - raw_aabb.max_y;
        if lo_x > hi_x || lo_y > hi_y {
            return None;
        }

        // Evaluate 6 candidate blocks at Level 1 (32x8) inside valid range and pick lowest occupancy
        let cell_w = self.span_x / (NX as f32);
        let cell_h = self.span_y / (NY as f32);
        let mut best_pt = Vec2f::new(
            rng.gen_range(lo_x..=hi_x.max(lo_x)),
            rng.gen_range(lo_y..=hi_y.max(lo_y)),
        );
        let mut best_occ = u32::MAX;

        for _ in 0..6 {
            let px = rng.gen_range(lo_x..=hi_x.max(lo_x));
            let py = rng.gen_range(lo_y..=hi_y.max(lo_y));
            let ix = ((px * self.inv_cx).floor() as isize).clamp(0, (NX - 1) as isize) as usize;
            let iy = ((py * self.inv_cy).floor() as isize).clamp(0, (NY - 1) as isize) as usize;
            let leaf = (iy << 6) | ix;
            if self.defect_leaf[leaf] > 0 {
                continue;
            }
            let b1 = ((iy >> 1) << 5) | (ix >> 1);
            let score = (self.occ0[leaf] as u32) * 4 + (self.occ1[b1] as u32);
            if score < best_occ {
                best_occ = score;
                // Jitter within leaf cell while keeping rotated raw_aabb strictly inside sheet
                let jx = (px + rng.gen_range(-0.45 * cell_w..=0.45 * cell_w)).clamp(lo_x, hi_x);
                let jy = (py + rng.gen_range(-0.45 * cell_h..=0.45 * cell_h)).clamp(lo_y, hi_y);
                best_pt = Vec2f::new(jx, jy);
                if score == 0 {
                    break;
                }
            }
        }
        Some(best_pt)
    }

    /// Finds the X-center of the lowest-occupancy interior band `[0, active_len]` of width ~`band_w`
    /// (used by `Ruin & Recreate` and `Seam & Tail Excavation` to target low-density V-seams).
    pub fn sparsest_interior_x(&self, active_len: f32, band_w: f32) -> f32 {
        let max_ix = ((active_len * self.inv_cx).floor() as isize).clamp(1, (NX - 1) as isize) as usize;
        let cell_w = self.span_x / (NX as f32);
        let span_cells = ((band_w / cell_w).round() as usize).clamp(1, max_ix);
        let mut best_col = 0usize;
        let mut best_sum = u32::MAX;
        for start in 0..=max_ix.saturating_sub(span_cells) {
            let mut sum = 0u32;
            for ix in start..(start + span_cells) {
                for iy in 0..NY {
                    sum += self.occ0[(iy << 6) | ix] as u32;
                }
            }
            if sum < best_sum {
                best_sum = sum;
                best_col = start;
            }
        }
        ((best_col as f32) + 0.5 * (span_cells as f32)) * cell_w
    }
}

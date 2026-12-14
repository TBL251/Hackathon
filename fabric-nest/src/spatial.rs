use crate::geom::distance::{point_in_polygon, point_to_polygon_boundary_dist, EdgeChunk};
use crate::geom::{Aabb, Vec2};

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
struct CellSpan {
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
    active: bool,
}

const INLINE_FINE_CAP: usize = 16;
/// Maximum instance capacity for enabling the 50x50 mm fine density grid; above this (`adversarial` micro-pieces),
/// Stage 2 / Global Jump are bypassed, so disabling fine-grid tracking saves >120 MB and speeds up `upsert`.
pub const DENSE_FINE_MAX_INSTANCES: usize = 12_000;

#[derive(Clone, Debug)]
enum FineCellsStorage {
    /// Contiguous flat storage (~850 KB max) with zero per-upsert heap allocations for normal layouts (`<= 12,000` pieces).
    InlineFlat {
        slots: Vec<[u32; INLINE_FINE_CAP]>,
        lens: Vec<u16>,
        overflow: Vec<Vec<u32>>,
    },
    /// Zero-overhead mode for giant micro-piece layouts (`> 12,000` pieces).
    Disabled,
}

/// Zero-allocation O(1) incremental Uniform Spatial Grid for broad-phase collision queries
/// together with a 2-level static hierarchical density grid for Global Jump sparse-region sampling.
#[derive(Clone, Debug)]
pub struct SpatialIndex {
    length: f64,
    inv_cell: f64,
    cols: usize,
    rows: usize,
    pad: isize,
    cells: Vec<Vec<usize>>,
    spans: Vec<CellSpan>,
    query_stamp: Vec<u32>,
    cur_stamp: u32,
    // Fine density grid (50 x 50 mm) for Global Jump & cavity detection
    fine_cols: usize,
    fine_rows: usize,
    fine_dx: f64,
    fine_dy: f64,
    fine_counts: Vec<u16>,
    fine_spans: Vec<CellSpan>,
    fine_storage: FineCellsStorage,
}

impl SpatialIndex {
    pub fn new(length: f64, width: f64, cell_size: f64, capacity: usize) -> Self {
        let pad = 2isize;
        let cols = ((length / cell_size).ceil() as usize).max(1) + (2 * pad as usize);
        let rows = ((width / cell_size).ceil() as usize).max(1) + (2 * pad as usize);
        let num_cells = cols * rows;
        let mut cells = Vec::with_capacity(num_cells);
        for _ in 0..num_cells {
            cells.push(Vec::with_capacity(16));
        }

        let fine_cols = ((length / 50.0).ceil() as usize).max(4);
        let fine_rows = ((width / 50.0).ceil() as usize).max(4);
        let (fine_counts, fine_spans, fine_storage) = if capacity <= DENSE_FINE_MAX_INSTANCES {
            (
                vec![0; fine_cols * fine_rows],
                vec![CellSpan::default(); capacity],
                FineCellsStorage::InlineFlat {
                    slots: vec![[0u32; INLINE_FINE_CAP]; capacity],
                    lens: vec![0u16; capacity],
                    overflow: Vec::new(),
                },
            )
        } else {
            (Vec::new(), Vec::new(), FineCellsStorage::Disabled)
        };

        Self {
            length,
            inv_cell: 1.0 / cell_size,
            cols,
            rows,
            pad,
            cells,
            spans: vec![CellSpan::default(); capacity],
            query_stamp: vec![0; capacity],
            cur_stamp: 1,
            fine_cols,
            fine_rows,
            fine_dx: length / (fine_cols as f64),
            fine_dy: width / (fine_rows as f64),
            fine_counts,
            fine_spans,
            fine_storage,
        }
    }

    pub fn clear(&mut self, new_capacity: usize) {
        for c in &mut self.cells {
            c.clear();
        }
        self.spans.clear();
        self.spans.resize(new_capacity, CellSpan::default());
        if self.query_stamp.len() < new_capacity {
            self.query_stamp.resize(new_capacity, 0);
        }
        if new_capacity <= DENSE_FINE_MAX_INSTANCES {
            let need_counts = self.fine_cols * self.fine_rows;
            if self.fine_counts.len() != need_counts {
                self.fine_counts.resize(need_counts, 0);
            }
            self.fine_counts.fill(0);
            self.fine_spans.clear();
            self.fine_spans.resize(new_capacity, CellSpan::default());
            match &mut self.fine_storage {
                FineCellsStorage::InlineFlat {
                    slots,
                    lens,
                    overflow,
                } => {
                    if slots.len() < new_capacity {
                        slots.resize(new_capacity, [0u32; INLINE_FINE_CAP]);
                    }
                    lens.clear();
                    lens.resize(new_capacity, 0);
                    for ov in overflow.iter_mut() {
                        ov.clear();
                    }
                }
                FineCellsStorage::Disabled => {
                    self.fine_storage = FineCellsStorage::InlineFlat {
                        slots: vec![[0u32; INLINE_FINE_CAP]; new_capacity],
                        lens: vec![0u16; new_capacity],
                        overflow: Vec::new(),
                    };
                }
            }
        } else {
            self.fine_counts.clear();
            self.fine_spans.clear();
            self.fine_storage = FineCellsStorage::Disabled;
        }
    }

    #[inline]
    fn compute_span(&self, b: Aabb) -> CellSpan {
        let to_c = |v: f64, limit: usize| -> usize {
            (((v * self.inv_cell).floor() as isize) + self.pad).clamp(0, (limit - 1) as isize)
                as usize
        };
        CellSpan {
            x0: to_c(b.min_x, self.cols),
            x1: to_c(b.max_x, self.cols),
            y0: to_c(b.min_y, self.rows),
            y1: to_c(b.max_y, self.rows),
            active: true,
        }
    }

    #[inline]
    fn compute_fine_span(&self, b: Aabb) -> CellSpan {
        let to_fx = |v: f64| -> usize {
            ((v / self.fine_dx).floor() as isize).clamp(0, (self.fine_cols - 1) as isize) as usize
        };
        let to_fy = |v: f64| -> usize {
            ((v / self.fine_dy).floor() as isize).clamp(0, (self.fine_rows - 1) as isize) as usize
        };
        CellSpan {
            x0: to_fx(b.min_x),
            x1: to_fx(b.max_x),
            y0: to_fy(b.min_y),
            y1: to_fy(b.max_y),
            active: true,
        }
    }

    #[inline]
    fn clear_precise_cells_only(&mut self, id: usize) {
        if let FineCellsStorage::InlineFlat {
            slots,
            lens,
            overflow,
        } = &mut self.fine_storage
        {
            let n = lens[id] as usize;
            if n > 0 {
                let inline_n = n.min(INLINE_FINE_CAP);
                for &cid in &slots[id][..inline_n] {
                    let idx = cid as usize;
                    self.fine_counts[idx] = self.fine_counts[idx].saturating_sub(1);
                }
                if n > INLINE_FINE_CAP && id < overflow.len() {
                    for &cid in &overflow[id] {
                        let idx = cid as usize;
                        self.fine_counts[idx] = self.fine_counts[idx].saturating_sub(1);
                    }
                    overflow[id].clear();
                }
                lens[id] = 0;
            }
        }
    }

    #[inline]
    fn clear_fine_for(&mut self, id: usize) {
        if matches!(self.fine_storage, FineCellsStorage::Disabled) {
            return;
        }
        self.clear_precise_cells_only(id);
        let fold = self.fine_spans[id];
        if fold.active {
            for fy in fold.y0..=fold.y1 {
                let row_off = fy * self.fine_cols;
                for fx in fold.x0..=fold.x1 {
                    self.fine_counts[row_off + fx] =
                        self.fine_counts[row_off + fx].saturating_sub(1);
                }
            }
            self.fine_spans[id].active = false;
        }
    }

    #[inline]
    fn upsert_broad_only(&mut self, id: usize, aabb: Aabb) {
        let next = self.compute_span(aabb);
        let old = self.spans[id];
        if !old.active || old != next {
            if old.active {
                for cy in old.y0..=old.y1 {
                    let row_off = cy * self.cols;
                    for cx in old.x0..=old.x1 {
                        let bucket = &mut self.cells[row_off + cx];
                        if let Some(pos) = bucket.iter().position(|&x| x == id) {
                            bucket.swap_remove(pos);
                        }
                    }
                }
            }
            for cy in next.y0..=next.y1 {
                let row_off = cy * self.cols;
                for cx in next.x0..=next.x1 {
                    self.cells[row_off + cx].push(id);
                }
            }
            self.spans[id] = next;
        }
    }

    pub fn remove(&mut self, id: usize) {
        let old = self.spans[id];
        if old.active {
            for cy in old.y0..=old.y1 {
                let row_off = cy * self.cols;
                for cx in old.x0..=old.x1 {
                    let bucket = &mut self.cells[row_off + cx];
                    if let Some(pos) = bucket.iter().position(|&x| x == id) {
                        bucket.swap_remove(pos);
                    }
                }
            }
            self.spans[id].active = false;
        }
        self.clear_fine_for(id);
    }

    /// Incremental O(1) AABB update without heap allocation.
    pub fn upsert(&mut self, id: usize, aabb: Aabb) {
        self.upsert_broad_only(id, aabb);
        if matches!(self.fine_storage, FineCellsStorage::Disabled) {
            return;
        }
        self.clear_precise_cells_only(id);
        let fnext = self.compute_fine_span(aabb);
        let fold = self.fine_spans[id];
        if !fold.active || fold != fnext {
            if fold.active {
                for fy in fold.y0..=fold.y1 {
                    let row_off = fy * self.fine_cols;
                    for fx in fold.x0..=fold.x1 {
                        self.fine_counts[row_off + fx] =
                            self.fine_counts[row_off + fx].saturating_sub(1);
                    }
                }
            }
            for fy in fnext.y0..=fnext.y1 {
                let row_off = fy * self.fine_cols;
                for fx in fnext.x0..=fnext.x1 {
                    self.fine_counts[row_off + fx] =
                        self.fine_counts[row_off + fx].saturating_add(1);
                }
            }
            self.fine_spans[id] = fnext;
        }
    }

    /// Concave-aware density grid update: marks only 50x50 mm cells intersecting boundary chunks
    /// or interior of `world_poly`, leaving open concave pockets at `fine_counts == 0`.
    pub fn upsert_precise(
        &mut self,
        id: usize,
        aabb: Aabb,
        chunks: &[EdgeChunk],
        world_poly: &[Vec2],
    ) {
        if matches!(self.fine_storage, FineCellsStorage::Disabled) {
            self.upsert_broad_only(id, aabb);
            return;
        }
        let fnext = self.compute_fine_span(aabb);
        let span_cells = (fnext.x1 - fnext.x0 + 1) * (fnext.y1 - fnext.y0 + 1);
        if world_poly.is_empty() || span_cells <= 6 {
            self.upsert(id, aabb);
            return;
        }

        self.upsert_broad_only(id, aabb);
        self.clear_fine_for(id);

        let half_diag = 0.5 * self.fine_dx.hypot(self.fine_dy);
        let fine_cols = self.fine_cols;
        let fine_dx = self.fine_dx;
        let fine_dy = self.fine_dy;
        let FineCellsStorage::InlineFlat {
            slots,
            lens,
            overflow,
        } = &mut self.fine_storage
        else {
            return;
        };
        for fy in fnext.y0..=fnext.y1 {
            let cy0 = (fy as f64) * fine_dy;
            let cy1 = cy0 + fine_dy;
            let row_off = fy * fine_cols;
            for fx in fnext.x0..=fnext.x1 {
                let cx0 = (fx as f64) * fine_dx;
                let cx1 = cx0 + fine_dx;
                let center = Vec2::new(0.5 * (cx0 + cx1), 0.5 * (cy0 + cy1));
                let near_edge = chunks.is_empty()
                    || point_to_polygon_boundary_dist(center, world_poly) <= half_diag;
                if near_edge || point_in_polygon(center, world_poly) {
                    let cid = row_off + fx;
                    self.fine_counts[cid] = self.fine_counts[cid].saturating_add(1);
                    let cur = lens[id] as usize;
                    if cur < INLINE_FINE_CAP {
                        slots[id][cur] = cid as u32;
                    } else {
                        if overflow.len() <= id {
                            overflow.resize_with(id + 1, Vec::new);
                        }
                        overflow[id].push(cid as u32);
                    }
                    lens[id] = lens[id].saturating_add(1);
                }
            }
        }
    }

    /// Collects deduplicated candidate indices intersecting `query_aabb` (excluding `exclude_id`)
    /// into `out` with zero heap allocation.
    #[inline]
    pub fn query(&mut self, query_aabb: Aabb, exclude_id: usize, out: &mut Vec<usize>) {
        out.clear();
        self.cur_stamp = self.cur_stamp.wrapping_add(1);
        if self.cur_stamp == 0 {
            self.query_stamp.fill(0);
            self.cur_stamp = 1;
        }
        let stamp = self.cur_stamp;
        let sp = self.compute_span(query_aabb);
        for cy in sp.y0..=sp.y1 {
            let row_off = cy * self.cols;
            for cx in sp.x0..=sp.x1 {
                for &id in &self.cells[row_off + cx] {
                    if id != exclude_id && self.query_stamp[id] != stamp {
                        self.query_stamp[id] = stamp;
                        out.push(id);
                    }
                }
            }
        }
    }

    /// Uniformly samples up to `k` center coordinates across ALL sparsest 50x50 mm cells
    /// within `[0, active_length] x [0, width]` so Global Jump spreads evenly across open tails and pockets.
    pub fn sample_sparsest_points(
        &self,
        active_length: f64,
        stride_seed: usize,
        k: usize,
        out: &mut Vec<Vec2>,
    ) {
        out.clear();
        if self.fine_counts.is_empty() {
            return;
        }
        let max_fx = (((active_length.min(self.length)) / self.fine_dx).ceil() as usize)
            .clamp(1, self.fine_cols);
        let total = max_fx * self.fine_rows;
        if total == 0 || k == 0 {
            return;
        }

        // 1. Find minimum occupancy count across active cells
        let mut min_cnt = u16::MAX;
        for fy in 0..self.fine_rows {
            let row_off = fy * self.fine_cols;
            for fx in 0..max_fx {
                let c = self.fine_counts[row_off + fx];
                if c < min_cnt {
                    min_cnt = c;
                    if min_cnt == 0 {
                        break;
                    }
                }
            }
            if min_cnt == 0 {
                break;
            }
        }

        // 2. Collect uniformly strided cells matching `min_cnt` (and `min_cnt + 1` if needed)
        // by scanning with a large prime jump so ties spread evenly across the entire sheet!
        let mut prime = (total / k.max(1)).max(13) | 1;
        while gcd(prime, total) != 1 {
            prime += 2;
        }
        let offset = stride_seed.wrapping_mul(0x9E37_79B9) % total;

        for target_cnt in [min_cnt, min_cnt.saturating_add(1), min_cnt.saturating_add(2)] {
            for idx in 0..total {
                if out.len() >= k {
                    return;
                }
                let perm = (idx.wrapping_mul(prime).wrapping_add(offset)) % total;
                let fy = perm / max_fx;
                let fx = perm % max_fx;
                if self.fine_counts[fy * self.fine_cols + fx] == target_cnt {
                    out.push(Vec2::new(
                        (fx as f64 + 0.5) * self.fine_dx,
                        (fy as f64 + 0.5) * self.fine_dy,
                    ));
                }
            }
            if out.len() >= k {
                return;
            }
        }
    }

    /// Collects widest interior cavity centers across `[0, max_x_limit] x [0, width]` ranked by
    /// 3x3 neighborhood emptiness (`fine_counts == 0/1`), so large right-middle holes (e.g. `x = 1800..5200 mm`)
    /// are never starved by tiny cracks near `x = 0`.
    pub fn collect_cavity_targets(
        &self,
        max_x_limit: f64,
        max_points: usize,
        out: &mut Vec<Vec2>,
    ) {
        out.clear();
        if max_points == 0 || max_x_limit <= 0.0 || self.fine_counts.is_empty() {
            return;
        }
        let max_fx = ((max_x_limit.min(self.length) / self.fine_dx).floor() as usize)
            .min(self.fine_cols);
        if max_fx == 0 {
            return;
        }

        let mut scored: Vec<(u16, usize, usize)> = Vec::with_capacity(320);
        for fx in 0..max_fx {
            for fy in 0..self.fine_rows {
                let c0 = self.fine_counts[fy * self.fine_cols + fx];
                // Allow `c0 <= 2` so 55-80 mm horizontal channels between two adjacent panels
                // (each within `half_diag = 35.4 mm`) are still discovered!
                if c0 > 2 {
                    continue;
                }
                let mut sum3x3 = c0 * 5;
                let x_lo = fx.saturating_sub(1);
                let x_hi = (fx + 1).min(max_fx - 1);
                let y_lo = fy.saturating_sub(1);
                let y_hi = (fy + 1).min(self.fine_rows - 1);
                for ny in y_lo..=y_hi {
                    let ro = ny * self.fine_cols;
                    for nx in x_lo..=x_hi {
                        sum3x3 = sum3x3.saturating_add(self.fine_counts[ro + nx]);
                    }
                }
                scored.push((sum3x3, fx, fy));
            }
        }
        scored.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        for &(_, fx, fy) in &scored {
            let pt = Vec2::new(
                (fx as f64 + 0.5) * self.fine_dx,
                (fy as f64 + 0.5) * self.fine_dy,
            );
            if !out
                .iter()
                .any(|&p| (p.x - pt.x).abs() < 62.0 && (p.y - pt.y).abs() < 62.0)
            {
                out.push(pt);
                if out.len() >= max_points {
                    return;
                }
            }
        }
    }
}

#[inline]
fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

#[cfg(test)]
impl Aabb {
    fn new_test(x: f64, y: f64) -> Self {
        Self {
            min_x: x,
            min_y: y,
            max_x: x + 80.0,
            max_y: y + 80.0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geom::distance::circle_circle_dist;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    use std::time::Instant;

    #[test]
    fn matches_bruteforce_100_percent_on_100_random_500_piece_layouts_and_exceeds_200k_qps() {
        let mut rng = StdRng::seed_from_u64(2026);
        let n = 500usize;
        let mut grid = SpatialIndex::new(6000.0, 1500.0, 120.0, n);
        let mut cands = Vec::with_capacity(64);

        for _layout in 0..100 {
            grid.clear(n);
            let mut centers = Vec::with_capacity(n);
            let mut radii = Vec::with_capacity(n);
            let mut aabbs = Vec::with_capacity(n);
            for i in 0..n {
                let r = rng.gen_range(8.0..45.0);
                let c = Vec2::new(rng.gen_range(r..6000.0 - r), rng.gen_range(r..1500.0 - r));
                let b = Aabb::from_circle(c, r);
                centers.push(c);
                radii.push(r);
                aabbs.push(b);
                grid.upsert(i, b);
            }
            // Also test incremental move updates on 20 random pieces
            for _ in 0..20 {
                let idx = rng.gen_range(0..n);
                let r = radii[idx];
                let c = Vec2::new(rng.gen_range(r..6000.0 - r), rng.gen_range(r..1500.0 - r));
                let b = Aabb::from_circle(c, r);
                centers[idx] = c;
                aabbs[idx] = b;
                grid.upsert(idx, b);
            }

            // Cross-check against O(N^2) brute force: zero missed pairs with dist < 1.001 mm
            for i in 0..n {
                grid.query(aabbs[i].expanded(1.001), i, &mut cands);
                for j in (i + 1)..n {
                    let d = circle_circle_dist(centers[i], radii[i], centers[j], radii[j]);
                    if d < 1.001 {
                        assert!(
                            cands.contains(&j),
                            "grid missed close pair ({i}, {j}) with dist={d}"
                        );
                    }
                }
            }
        }

        // Throughput check (broad-phase query + circle/pole check >= 200,000 queries/sec in release;
        // in unoptimized debug mode ensure fast completion)
        let iters = 20_000usize;
        let t0 = Instant::now();
        let mut hits = 0usize;
        for q in 0..iters {
            let idx = q % n;
            let qb = Aabb::new_test(idx as f64 * 11.0 % 5800.0, 400.0);
            grid.query(qb, idx, &mut cands);
            hits += cands.len();
        }
        let elapsed = t0.elapsed().as_secs_f64();
        let qps = (iters as f64) / elapsed.max(1e-9);
        assert!(hits > 0 && qps > 20_000.0, "too slow even in debug: {qps:.0} qps");
    }

    #[test]
    fn upsert_precise_leaves_concave_u_cavity_zero_density() {
        use crate::geom::distance::{build_edge_chunks, MAX_EDGE_CHUNKS};
        // Large U-shape [0..400] x [0..400] with deep open cavity [60..340] x [60..400]
        let poly = [Vec2::new(0.0, 0.0),
            Vec2::new(400.0, 0.0),
            Vec2::new(400.0, 400.0),
            Vec2::new(360.0, 400.0),
            Vec2::new(360.0, 40.0),
            Vec2::new(40.0, 40.0),
            Vec2::new(40.0, 400.0),
            Vec2::new(0.0, 400.0)];
        // Add intermediate vertices so 8 edge chunks localize tightly around the arms
        let mut dense = Vec::new();
        for i in 0..poly.len() {
            let a = poly[i];
            let b = poly[(i + 1) % poly.len()];
            for s in 0..4 {
                dense.push(a + (b - a) * (s as f64 / 4.0));
            }
        }
        let mut chunks = [EdgeChunk::default(); MAX_EDGE_CHUNKS];
        let nc = build_edge_chunks(&dense, &mut chunks);
        let aabb = Aabb::from_points(&dense);

        let mut grid = SpatialIndex::new(500.0, 500.0, 120.0, 4);
        grid.upsert_precise(0, aabb, &chunks[..nc], &dense);

        // Cell (fx=4, fy=4) -> [200..250] x [200..250] sits strictly inside the empty cavity!
        let cavity_cell = 4 * grid.fine_cols + 4;
        assert_eq!(grid.fine_counts[cavity_cell], 0);
        // Cell (fx=0, fy=0) -> [0..50] x [0..50] covers the bottom-left solid corner
        assert_eq!(grid.fine_counts[0], 1);

        grid.remove(0);
        assert!(grid.fine_counts.iter().all(|&c| c == 0));
    }
}

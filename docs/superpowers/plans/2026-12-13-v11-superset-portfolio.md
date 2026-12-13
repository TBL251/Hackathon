# V11 "Superset Portfolio" Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Đưa `fabric-nest` lên mức `>= max(V9, V10)` trên từng phân khúc của 1.000 test `train/` (mốc Oracle per-test `max(v7v9, V10) = 18.851` bộ), rồi vượt mốc đó bằng cách tận dụng trọn ngân sách thời gian — không bài nào được tụt so với `v7v9`.

**Architecture:** V10 thua vì sửa *tại chỗ* những thành phần dùng chung (bộ chọn cell, co-tiling ghi đè cell gốc, trọng số chấm dải, số cell thử mỗi dải) nên 22 biến thể V7/V9 cũng bị đổi hành vi. V11 tách hai bộ cell — `classic` (bit-exact V9: k=8, quota V9, co-guest V9) và `extended` (V10: k=10, slot trực giao, elastic co-tiling trên **bản sao**) — biến thể `0..=21` chạy trên `classic` với tham số V9, biến thể `22..=27` chạy trên `extended` với tham số V10. Mọi tính năng mới chỉ được *thêm ứng viên* cho verifier chọn, không bao giờ *thay* đầu vào chung. Sau đó Stage 2 không còn dừng sớm: thời gian dư được dùng để khởi động lại mức `n+1` với hạt giống khác.

**Tech Stack:** Rust 2021 (`rayon`, `rand`, `serde_json`), Python 3 (tools), GitHub Actions 20 shard (runner 4 vCPU, `--time-limit 105`, `--seed 42`).

**Spec:** [`E:\dowload\v10_benchmark_audit_report.md`](../../../../dowload/v10_benchmark_audit_report.md) (báo cáo kiểm toán V10) + đề thi `02 - Đề thi IT Hackathon 2026.docx`.

## Global Constraints

- Ràng buộc đề: xoay tự do `[0, 2π)`, **không lật**; khe `g = 1 mm` giữa mọi cặp mảnh (kể cả cùng bộ), chạm mép vải được phép; chỉ tính bộ đủ mọi loại đúng `quantity`; mỗi đỉnh nộp lệch bản khớp `<= 1e-6 mm`; `< 120 s`/test.
- Mọi nghiệm phải qua `verify_solution` trước khi ghi đè `best_sol` (giữ nguyên cổng cuối `solve_problem`).
- Không nhận diện test theo tên/băm/kích thước; không truy cập mạng khi chạy (CI `compliance` job giữ nguyên).
- Không đổi `STAGE1_SAFE_GAP`, `STAGE2_SAFE_GAP`, 10 chữ số thập phân khi xuất.
- Ngân sách mềm mặc định giữ `105 s` (`DEFAULT_TIME_LIMIT_SECS`).
- `cargo test --release` sạch cảnh báo dưới `RUSTFLAGS="-D warnings"`.

## Quyết định chính (đã chốt)

1. **Thời gian không phải mục tiêu tối ưu thứ hai thực tế.** Đề xếp hạng theo *tổng* WA, chỉ dùng thời gian khi hai tổng lệch `< 0,01 mm²` — gần như không xảy ra. Vì vậy dừng sớm vì "stagnation" chỉ có hại. V11 mặc định chạy tới deadline; cờ `--early-stop` giữ lại hành vi cũ nếu BTC công bố cách chấm thời gian khác.
2. **Không vá từng hằng số V10 mà tách hai đường cell.** Đường `classic` phải tái tạo V9 bit-exact (kiểm bằng golden test so với commit `64be715`).
3. **`strip_pack.rs` (Stage 1E, seed jostle) giữ bản V10**: Stage 1E chỉ chạy khi `pcs <= 520`, đúng phân khúc V10 thắng (`+20` bộ trước v7v9 ở `pcs <= 450`, `36W/0L` trước V7 ở `u7 < 75%`).

## Dữ liệu nền (từ 3.000 JSON kết quả)

| Tầng (`strat`) | Số bài | v7v9 | V10 | `max(v9, v10)` |
|---|---:|---:|---:|---:|
| `low75` (`u7 < 75%`, `pcs7 <= 650`) | 85 | 854 | 873 | 875 |
| `mid75_80` | 383 | 5.714 | 5.689 | 5.735 |
| `mid80_85` | 368 | 7.425 | 7.393 | 7.445 |
| `pcs650` (`pcs7 > 650`, `u7 < 85%`) | 84 | 2.448 | 2.389 | 2.451 |
| `dense85` (`u7 >= 85%`) | 80 | 2.340 | 2.318 | 2.345 |
| **Tổng** | 1.000 | **18.781** | 18.662 | **18.851** |

Chẩn đoán trực tiếp `set_000114` (4 luồng, 105 s): V9 Stage 1 = 33, Stage 2 giải `n=34` **tức thì bằng lattice seed** rồi `n=35` sau 16 s, sau đó *tự dừng ở 73,75 s*; V10 Stage 1 = 32, kẹt ở `n=33` suốt 86 s. Hạt giống lattice của Stage 2 là đòn bẩy chính, và V10 làm hỏng nó.

## Review Focus

1. Bài `pcs > 650` có `n_est` lớn: hai bộ cell không được làm Stage 1C vượt trần `lat_pack_cap` — test `stage1c_budget_respected_on_large_instance`.
2. Elastic co-tiling không được sửa cell của bộ `classic` — test `elastic_cotile_never_mutates_classic_cells`.
3. Không dừng sớm nhưng vẫn phải dừng trước deadline: thời gian chạy tối đa `<= time_limit + 0,5 s` trên stress test — test `full_budget_run_still_finishes_before_deadline`.
4. Tấm vải khác `6000 x 1500` (holdout `varied_lw`) và hình tròn: đường `classic` dùng hằng V9 vốn viết cho `W = 1500` — phải vẫn hợp lệ 100% trên 52 `stress_tests` + 150 `holdout`.
5. `n_max_strict` đã đạt: vẫn phải dừng ngay (không đốt thời gian vô ích).

---

### Task 1: Baseline Oracle, tầng `strat120` và cổng chặn hồi quy

**Files:**
- Create: `tools/oracle_baseline.csv` (cột `file,types,pieces_per_set,set_area,v7_n,v9_n,v10_n,oracle_n,pcs7,u7,strat`)
- Create: `tools/regression_gate.py`
- Modify: `tools/floor_report.py` (thêm `--select strat120`)
- Modify: `.github/workflows/ci_and_benchmark.yml` (thêm lựa chọn `strat120`, bước gọi `regression_gate.py`)

**Interfaces:**
- Produces: `python tools/regression_gate.py --csv-glob <glob> --baseline tools/oracle_baseline.csv [--ref v9_n] [--strict-strata pcs650,dense85]` → in bảng W/T/L & Δn theo tầng; exit 1 nếu tầng trong `--strict-strata` có Δn tổng `< 0` so với `--ref`.
- `strat120` = 24 bài mỗi tầng × 5 tầng, chọn tất định: sắp theo `(v10_n - v9_n)` tăng dần rồi lấy xen kẽ đều (giữ cả bài V10 thua nặng nhất lẫn bài V10 thắng).

- [ ] Step 1: Sinh `oracle_baseline.csv` từ `output_web/*/json` (đếm `set_id` khác nhau), kiểm tổng `v7=18638, v9=18781, v10=18662, oracle(max 3)=18881`.
- [ ] Step 2: Viết `regression_gate.py`; chạy với CSV giả = chính `v10_n` → phải in `pcs650: Δ=-59` và exit 1 khi `--strict-strata pcs650`.
- [ ] Step 3: Thêm `strat120` vào `floor_report.py --select`; kiểm đúng 120 file, 24/tầng.
- [ ] Step 4: Commit.

### Task 2: Hai bộ cell `classic`/`extended` (đường V9 bit-exact)

**Files:**
- Modify: `fabric-nest/src/solver/lattice.rs`
- Modify: `fabric-nest/src/solver/mod.rs`, `sparrow.rs`, `constructive.rs`, `strip_pack.rs` (chỉ đổi kiểu tham số)

**Interfaces:**
- Produces:
  - `pub struct LatticeCellSets { pub classic: Vec<Vec<LatticeCell>>, pub extended: Vec<Vec<LatticeCell>> }` với `impl Deref<Target = [Vec<LatticeCell>]>` trả `classic` (mọi hàm cũ nhận `&[Vec<LatticeCell>]` vẫn dùng được).
  - `impl LatticeCellSets { pub fn for_variant(&self, v: usize) -> &[Vec<LatticeCell>] }` → `extended` khi `v % NUM_LATTICE_VARIANTS >= FIRST_EXT_VARIANT (=22)` và `extended` không rỗng, ngược lại `classic`.
  - `pub fn compute_all_lattice_cells(prep, deadline) -> LatticeCellSets`.
  - `pub fn pack_lattice_for_n(prep, cells: &LatticeCellSets, n_sets, max_len, variant, abort, deadline)`.
- Tổng hợp `all_cells` **một lần** mỗi loại mảnh; hai bộ chọn: `select_classic_v9(all, k=8)` (quota V9: lead 2, slot MBR 0..4, strip `3k/4`, chèn cặp ở slot 4) và `select_extended_v10(all, k=10)`.
- `attach_zero_period_co_guests(prep, cells, deadline, ext: bool)`: `ext=false` = logic V9 (không `local_aligned`, không elastic); `ext=true` = logic V10, elastic co-tiling chỉ đẩy vào `extended`.
- Cờ `ext = raw_var >= 22` gác mọi điểm V10 đã đổi trong `pack_lattice_for_n` và hàm con: `try_indices` (V9: 3 cell nếu `pcs > 650`, ngược lại 4), ngưỡng `best_rc/best_hc` (205/2.25/2.0/245), `use_dual_lanes` (không thêm 13), chi phí co-guest (chỉ guest đầu, 0.45), `score_candidate_band_profile` (0.36, không `wedge_pen`), `find_self_orthogonal_lane_split` (`+32`), `find_finite_multi_lane_superband` (`take(6)/take(4)`, không `uy_pad`).
- `constructive.rs` `BitsetSheet::new`: trả lại công thức V9 `cell = (width / 250).max(2.0)`.

- [ ] Step 1: Golden test — trong worktree `64be715`, ghi `layout_used_max_x` của `pack_lattice_for_n` cho `(set_000114, n=34)`, `(set_000547, n=29)`, `(set_000020, n=34)` × biến thể `{0,4,8,12,15,17,21}` với deadline 30 s; lưu thành hằng trong test `classic_variants_match_v9_golden`.
- [ ] Step 2: Chạy test → FAIL trên HEAD V10 (ít nhất một giá trị lệch).
- [ ] Step 3: Hiện thực `LatticeCellSets`, hai bộ chọn, cờ `ext`.
- [ ] Step 4: Test golden PASS; thêm `elastic_cotile_never_mutates_classic_cells` (mọi cell `classic` có `co_guests` ⊆ kết quả V9-logic); toàn bộ `cargo test --release` PASS.
- [ ] Step 5: Commit.

### Task 3: Gác quy mô cho biến thể mở rộng và ngân sách Stage 1C

**Files:** Modify `fabric-nest/src/solver/lattice.rs`, `fabric-nest/src/solver/mod.rs`

**Interfaces:**
- `try_variants_for_n`: probe = `PROBES_10` của V9 `[0,1,4,6,8,11,12,15,17,21]` + `[22,24,25]` chỉ khi `n_sets * pieces_per_set <= 650`.
- `solve_from_cells` vòng `best_n + 1`: biến thể `0..22` trước; `22..28` chỉ khi `pcs <= 650` hoặc còn `>= 35%` ngân sách.
- `compute_all_lattice_cells`: `co_reserve` V9 `(rem*0.16).clamp(0.04,0.48)` cho `classic`; phần `extended` (chọn + co-guest V10 + elastic) chạy sau, trần `(rem*0.10).clamp(0.03,0.40)`, bỏ qua nếu `n_max_strict * pieces_per_set > 900`.

- [ ] Step 1: Test `stage1c_budget_respected_on_large_instance` (`set_000926`, 1088 mảnh): `compute_all_lattice_cells + solve_from_cells` xong trong `cell_cap + lat_pack_cap + 0,3 s`.
- [ ] Step 2: Hiện thực; PASS; commit.

### Task 4: Hạt giống Stage 2 không tranh ngân sách

**Files:** Modify `fabric-nest/src/solver/sparrow.rs` (`run_stage2_portfolio`)

- Lattice seed: chạy biến thể `0..22` (classic) trước với deadline V9 `lat_seed_dl`; biến thể `22..28` chỉ chạy nếu chưa thắng và `pcs <= 650`, deadline = phần còn lại của `lat_seed_dl` + 20% seed budget.
- `solve_extended_jostle_seeds` chạy **trước** `build_excavated_frontier_seed`, nhận đủ deadline V9; excavation chỉ dùng thời gian còn lại của `seed_deadline` (không cắt 45%).

- [ ] Step 1: A/B cục bộ 4 luồng, 105 s trên `set_000114, 000491, 000768, 000791, 000948`: V11 `n >= v9_n` cả 5.
- [ ] Step 2: Commit.

### Task 5: Dùng trọn ngân sách — khởi động lại mức thay vì dừng

**Files:** Modify `fabric-nest/src/solver/sparrow.rs`, `fabric-nest/src/solver/mod.rs` (`SolveConfig::early_stop: bool`), `fabric-nest/src/main.rs` (`--early-stop`)

**Interfaces:**
- `LevelShared::should_stop()` khi `!early_stop`: chỉ `true` nếu `found_valid` hoặc hết `hard_deadline` hoặc đạt mốc *restart* (`elapsed >= restart_at`).
- `run_stage2_portfolio`: khi mức `n_target` hết lượt mà chưa thắng và còn `>= 6 s`, lặp lại mức với `epoch += 1` → seed RNG mới `base_seed ^ epoch * 0xD1B5_4A32_D192_ED03`, xoay vòng `assign_worker_kind(w_id + epoch, ..)`, và cấp `lattice_seeds` theo thứ tự khác (seed thứ `epoch % len` lên đầu). Mốc restart = `max(stagnation_window_ms, 12 s)`.
- `n_max_strict` đạt → dừng ngay (giữ nguyên).

- [ ] Step 1: Test `full_budget_run_still_finishes_before_deadline` (stress test, `time_limit=6`): `elapsed <= 6.5 s`, hợp lệ.
- [ ] Step 2: Hiện thực; `cargo test` PASS; commit.

### Task 6: Kiểm chứng và phát hành V11.0

- [ ] Step 1: `cargo test --release` (`-D warnings`), 52 `stress_tests` hợp lệ.
- [ ] Step 2: Đẩy nhánh `feat/v11-superset-portfolio`, chạy CI `strat120` (105 s). Cổng: `regression_gate.py --ref v9_n --strict-strata pcs650,dense85` PASS và tổng Δn vs `v9_n` `>= 0`.
- [ ] Step 3: Chạy CI `holdout` (150 test) — `150/150` hợp lệ.
- [ ] Step 4: Chạy CI `full` 1.000 test; cập nhật `tasks/plan.md`, `tasks/todo.md`, `README.md` bằng số đo thật.

### Task 7 (Giai đoạn 2 — đột phá, sau khi V11.0 qua cổng): Thang `n` cho Stage 1C và đa hạt giống

- Stage 1C hiện tìm nhị phân trên `n` với giả định đơn điệu; thực tế lattice không đơn điệu (`set_000114`: Stage 1C ra 31 nhưng seed `n=34` hợp lệ ngay ở `L`). Thay bằng **thang song song**: thử `n ∈ [n_est, n_max_strict]` từ trên xuống với probe biến thể nhanh, dừng ở `n` hợp lệ cao nhất; rồi `repair_near_valid_layout` cho ứng viên tràn `<= 60 mm`.
- Stage 2 seed cho `n_target` và `n_target + 1` song song; nếu `n_target + 1` hợp lệ ngay → nhảy hai bậc.
- Cổng: như Task 6 trên `strat120`, Δn tổng phải `> 0` so với V11.0.

## Chỉ số mục tiêu

| Mốc | Tổng bộ | Ghi chú |
|---|---:|---|
| v7v9 (hiện tốt nhất 1 bản) | 18.781 | |
| V11.0 (Task 1–6) | `>= 18.800` | Không tầng nào tụt so với v9 |
| Oracle `max(v9, v10)` | 18.851 | Đích của Task 2–4 |
| V11.1 (Task 7) | `> 18.881` | Vượt Oracle 3 phiên bản |

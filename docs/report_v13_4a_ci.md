# Báo cáo kết quả kiểm thử v13.4a-rc (GitHub Actions CI + đối chiếu nội bộ)

> **Đính chính (plan_v13_5 P1-E, 2026-12-18).** Xem [report_v13_4_full_test_defects.md](report_v13_4_full_test_defects.md) §2.
> - Mọi so sánh thắng/thua ở đây chỉ dựa trên **1 lượt chạy**. Nhiễu cùng seed khoảng 25 file / 1.000 (lệch ±1). Không đọc ±1 từng file là "tụt thật" hoặc "thắng thật" khi chưa có `stat_gate` ≥ 3 lượt.
> - `stress_36` (4 bộ) **không phải hồi quy của v13.4**. Theo M-C: v13.2 (`2054139`) cũng ra 4/4/4; lỗi có từ `dc43f80` (V13); `00b9e83` (V12) ra 7, `f648d8d` (V11.3) ra 8/8/7.
> - §3.3: 3/120 là **cận dưới** của nhiễu (2 lượt, cùng seed, cùng loại VM). Không thay được M6.
> - §4: `holdout` / `stress` / `adversarial` được so với **V11.3_CI**, không phải V13_CI, nên không quy được cho v13.4. `stress_00` đóng góp +32/+40, `adv_01` đóng góp +17.001/+17.388. Tổng `n` của `adversarial` bị `adv_03` lấn át.
> - `summary.md` ghi `time_limit=<=120s`; thực tế là 105 s.


- Đối tượng: nhánh `feat/v13.4`, HEAD `f0a5e76` (8 commit trên nền `feat/v13.3` @ `5c5a857`, tổng 26 commit trên v13.2 @ `2054139`).
- Ngày lập báo cáo: 2026-12-17.
- Môi trường đo CI: GitHub Actions `ubuntu-latest` (4 vCPU, `RUSTFLAGS="-C target-cpu=x86-64-v3"`, `--time-limit 105 --seed 42`, chia 20 shard song song).
- Nguồn dữ liệu: 5 lượt chạy GitHub Actions hoàn tất 100% (115/115 job `success`, 1.342 lượt chạy solver ở 105 s) kết hợp kết quả xác minh WP-A2/A3/A4/A5/A6 trên máy cục bộ 12 luồng.

---

## 1. Kết luận nhanh

| Hạng mục | Kết quả | Ghi chú |
|---|---|---|
| Tuân thủ tĩnh & lint | Đạt | 0 network crate, 0 test-ID literal, 0 `partial_cmp`, `clippy::unwrap_used = 0` (trần CI mới = 0), 0 lỗi clippy |
| Test Rust & golden V9 trên CI | Đạt | 90 lib + 6 bin + 1 `degenerate_fuzz` + 15 `finals_constraints` (`--test-threads=2`, `-D warnings`); `classic_variants_match_v9_golden` đạt trùng bit (273,00 s) |
| Chạy cách ly mạng `unshare -n` | 5/5 VALID | Qua cả `train` và 4 nhóm `holdout` |
| Độ đúng hình học toàn bộ 5 bộ CI (105 s) | **1.342 / 1.342 VALID (100%)** | 0 lỗi verifier, 0 panic, 0 file bị watchdog cắt |
| Thời gian chạy tối đa (mọi bộ ở 105 s) | **105,31 s** | Giảm từ 109,09 s của V13_CI; **0/1.342 file vượt `TL + 1 s`** (`106 s`), kể cả `adv_03` (8,09 s) |
| Full `train` (1.000 file) trên CI | **18.759 bộ** (cao nhất lịch sử CI) | +58 so với V9_CI, +23 so với V11.3_CI, +14 so với V13_CI; 597 file đạt `>= 80%` (tăng từ 589) |
| `holdout` / `stress` / `adversarial` (105 s) | **2.125** / **1.707** / **1.051.472** | Tăng lần lượt +7, +40 và +17.388 bộ so với V11.3_CI |
| Trạng thái cổng `v13.4a` | **Đạt toàn bộ cổng CI; còn bước đo trên máy thi** | Chưa chạy đối chứng 3 lượt với `2054139` trên máy thi 20 luồng (M1/M2), đa gap đa lượt (M3), M6 và M7 (`--early-stop`) |

---

## 2. Tổng hợp 5 lượt chạy GitHub Actions (`f0a5e76`)

| Bộ test | Run ID | Trạng thái (jobs) | Hợp lệ | Tổng `n` | Util TB | `>= 80%` | Thời gian TB / Max | Đỉnh RAM |
|---|---|---|---:|---:|---:|---:|---|---:|
| `strat120` (push) | [49957722045](https://github.com/TBL251/Hackathon/actions/runs/49957722045) | 23/23 `success` | 120/120 | 2.508 | 81,32% | 81/120 | 105,04 s / 105,26 s | 284 MB |
| `full` (`train/`) | [49957745936](https://github.com/TBL251/Hackathon/actions/runs/49957745936) | 23/23 `success` | 1.000/1.000 | **18.759** | 80,70% | 597/1.000 | 105,04 s / 105,31 s | 304 MB |
| `holdout` | [49957729938](https://github.com/TBL251/Hackathon/actions/runs/49957729938) | 23/23 `success` | 150/150 | 2.125 | 77,77% | 47/150 | 105,02 s / 105,26 s | 302 MB |
| `stress` | [49957735641](https://github.com/TBL251/Hackathon/actions/runs/49957735641) | 23/23 `success` | 52/52 | 1.707 | 77,25% (81,98% khi `n > 0`) | 37/52 | 86,85 s / 105,10 s | 269 MB |
| `adversarial` | [49957740677](https://github.com/TBL251/Hackathon/actions/runs/49957740677) | 23/23 `success` | 20/20 | 1.051.472 | 56,91% (59,90% khi `n > 0`) | 4/20 | 44,26 s / 105,26 s | 1.529 MB |

Bước `quick-verify` trên CI cũng xác nhận thêm 52/52 `stress_tests` ở `--time-limit 3` đạt `total_n = 1.672`, `avg_time = 2,58 s`, `max_time = 3,18 s`, `max_mem = 72 MB`.

---

## 3. So sánh `full` (1.000 file `train/`) với các mốc lịch sử

### 3.1 Tiến độ tổng thể trên 1.000 file

| Phiên bản | Tổng `n` | Hiệu suất TB | File `< 80%` | v13.4a-rc thắng / hòa / thua | Chênh lệch (v13.4a-rc − mốc) | G1 | G2 | G3 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| V6 | 17.927 | 77,19% | 779 | — | +832 | 7.605 | 6.042 | 4.280 |
| V7 | 18.638 | 80,10% | 484 | 169 / 780 / 51 | +121 | 7.903 | 6.275 | 4.460 |
| V9_CI (cùng CI 4-vCPU) | 18.701 | 80,49% | 426 | 71 / 915 / 14 | **+58** | 7.932 | 6.302 | 4.467 |
| V11.1_CI | 18.740 | 80,65% | 409 | 35 / 947 / 18 | **+19** | 7.941 | 6.317 | 4.482 |
| V11.3_CI | 18.736 | 80,61% | 415 | 41 / 941 / 18 | **+23** | 7.944 | 6.313 | 4.479 |
| V13_CI (`output_web/v13`) | 18.745 | 80,63% | 411 | 26 / 962 / 12 | **+14** | 7.950 | 6.312 | 4.483 |
| **v13.4a-rc (`f0a5e76` CI)** | **18.759** | **80,70%** | **403** | — | **0** | **7.951** | **6.320** | **4.488** |
| V9 (audit, máy khác) | 18.781 | 80,65% | 406 | 86 / 813 / 101 | −22 | 7.952 | 6.309 | 4.520 |
| Oracle (max V7/V9/V10) | 18.881 | 81,12% | 359 | 21 / 843 / 136 | −122 | 7.999 | 6.347 | 4.535 |
| Cận diện tích `n_gap` | 22.147 | 95,89% | 0 | — | −3.388 | 9.430 | 7.548 | 5.169 |

Ghi nhận chính:
- Đây là lần đầu tiên trên cùng hạ tầng CI 4-vCPU, bản mới có tín hiệu vượt V13_CI (1 lượt, kiểm định dấu p ≈ 0,017; chưa qua `stat_gate`) (`+14`, `26W / 12L`, mọi thắng/thua đều đúng `±1` bộ; dương trên cả ba nhóm G1 `+1`, G2 `+8`, G3 `+5`) và giảm số file `< 80%` xuống còn **403** (trong đó 14 file ở trần lượng tử hóa bất khả thi `below_infeasible`, 389 file `below_reachable`).
- Thời gian tối đa trên 1.000 file giảm từ `109,09 s` (V13_CI) xuống `105,31 s` (trung bình `105,04 s`). Đỉnh RAM trên `train` là `304 MB` (trung bình `186 MB`, giảm so với `198 MB` của V13_CI nhưng thấp hơn nhiều ngưỡng cảnh báo `2 GB`).

### 3.2 Cổng hồi quy theo tầng (`strat120` và `full`)

So với `v9ci_n` (cổng chặn CI chính thức, yêu cầu dương trên `pcs650`, `dense85` và tổng không âm):

| Tầng (`stratum`) | `strat120` (120 file) vs `v9ci_n` | `full` (1.000 file) vs `v9ci_n` | `full` vs `v11_1ci_n` | `full` vs `v9_n` (audit) | `full` vs `oracle_n` |
|---|---:|---:|---:|---:|---:|
| `low75` | +2 (2W / 0L) | +4 (5W / 1L) | +0 (1W / 1L) | **+24** (25W / 1L) | **+3** (5W / 2L) |
| `mid75_80` | +1 (1W / 0L) | +20 (24W / 5L) | +7 (12W / 7L) | −3 (28W / 31L) | −25 (10W / 35L) |
| `mid80_85` | +4 (5W / 1L) | +15 (21W / 6L) | +6 (14W / 8L) | −8 (21W / 27L) | −39 (5W / 42L) |
| `pcs650` | +5 (5W / 0L) | +11 (13W / 2L) | +3 (4W / 1L) | **−33** (5W / 33L) | **−39** (1W / 35L) |
| `dense85` | +7 (7W / 0L) | +8 (8W / 0L) | +3 (4W / 1L) | −2 (7W / 9L) | −22 (0W / 22L) |
| **Tổng** | **+19 (20W / 1L)** | **+58 (71W / 14L)** | **+19 (35W / 18L)** | **−22 (86W / 101L)** | **−122 (21W / 136L)** |

Đáng chú ý trên `strat120`: so với `V13_CI`, v13.4a-rc thắng **4 / hòa 116 / thua 0** (`2.508` vs `2.504`).

### 3.3 Độ nhiễu thực tế giữa hai lần chạy cùng commit ở 105 s (tín hiệu sớm cho M6 / A1)

Do cả `strat120` (run `49957722045`) và `full` (run `49957745936`) đều chạy cùng commit `f0a5e76` ở `--time-limit 105 --seed 42`, ta có sẵn một phép đo nhiễu lặp trực tiếp trên 120 file chung:
- **117/120 file (97,5%) cho `n` giống hệt nhau.**
- Chỉ **3/120 file** lệch nhau đúng `±1` bộ (`set_000175`: 15 vs 16; `set_000564`: 31 vs 30; `set_000584`: 27 vs 26), tổng ròng `+1` (`2.508` vs `2.507`), tổng trị tuyệt đối độ lệch = `3`, `max |Δn| = 1`, trung bình `|Δn| = 0,025` bộ/file (thấp hơn rất xa ngưỡng kích hoạt A1 là `>= 1,0` bộ/file).
- Kết quả này xác nhận quyết định của `plan_v13_4.md` rev 2 khi hạ WP-A1 xuống có điều kiện thay vì sửa vội ở Pha A.

---

## 4. Kết quả `holdout`, `stress` và `adversarial` (105 s)

### 4.1 `holdout` (150 file — đánh giá gián tiếp WP4 và WP9)

| Nhóm `holdout` | Số file | Tổng `n` | So với V11.3_CI | TB `n_gap − n` | Util TB (Min) | `>= 80%` |
|---|---:|---:|---|---:|---:|---:|
| `concave_cotile` | 25 | 395 | +0 (0W / 0L) | 2,88 | 80,46% (78,26%) | 15/25 |
| `garment_circles` | 30 | 384 | **+4** (5W / 1L) | 2,60 | 78,98% (71,99%) | 12/30 |
| `low_n_many_types` | 30 | 208 | +0 (1W / 1L) | 1,93 | 72,70% (62,69%) | 1/30 |
| `scaled_aniso` | 30 | 422 | +0 (1W / 1L) | 3,23 | 77,55% (72,26%) | 4/30 |
| `varied_lw` | 35 | 716 | **+3** (4W / 1L) | 3,97 | 79,35% (64,57%) | 15/35 |
| **Tổng** | **150** | **2.125** | **+7 (11W / 4L)** | **3,00** | **77,77% (62,69%)** | **47/150** |

- Hai nhóm chịu tác động định tuyến trực tiếp từ WP4/WP9 (`varied_lw` và `scaled_aniso`, 65 file) đạt tổng **+3 bộ (`5W / 2L`)** so với V11.3_CI, không có dấu hiệu hồi quy.
- Toàn bộ 4 file thua trên `holdout` đều chỉ mất `−1` bộ (`holdout_033`, `holdout_044`, `holdout_080`, `holdout_102`), trong khi 11 file thắng đều tăng `+1`.
- Nhóm `low_n_many_types` ở 105 s chỉ đạt `1/30` file `>= 80%` (`util` TB `72,70%`), nhưng `n_gap − n` trung bình là `1,93` bộ (thấp nhất trong 5 nhóm do hiệu ứng rời rạc hóa khi `n` nhỏ).

### 4.2 `stress` (52 file)

- Tổng `n = 1.707`, tăng **+40 bộ** so với V11.3_CI (`1.667`, `8W / 43T / 1L`), `util` trung bình `81,98%` (trên các ca khả thi `n > 0`), `max_t = 105,10 s`, `max_mb = 269 MB`.
- Các điểm tăng lớn: `stress_00_spec_example_r1_c1` (`437 -> 469`, `+32`), `stress_37_high_n_70_plus_small_sets` (`114 -> 117`, `+3`), `stress_45_exact_1mm_vertical_stack_749p5` (`8 -> 10`, `+2`, `99,77%`), `stress_13_comb_wide_slots` (`37 -> 39`, `+2`).
- **Một điểm hồi quy cần điều tra:** `stress_36_n1_diagonal_long_beam.json` giảm từ `7 -> 4` (`−3`, `util = 21,48%`) so với V11.3_CI (ngược lại `adv_09_diagonal_only_needle_6150x4` lại tăng mạnh từ `7 -> 25`).

### 4.3 `adversarial` (20 file — xác minh WP8 và WP-A2 trên CI)

| File | V11.3_CI (`n`) | v13.4a-rc (`n`) | Chênh lệch | Thời gian (105 s) | RAM (V11.3 -> v13.4a-rc) |
|---|---:|---:|---:|---:|---:|
| `adv_00_micro_squares_3mm_x40` | 13.749 | **14.071** | +322 | 16,51 s | 1.707 -> 1.060 MB |
| `adv_01_micro_circles_r1_x40` | 7.999 | **25.000** | +17.001 | 2,43 s | 1.733 -> **245 MB** |
| `adv_02_micro_triangles_mixed` | 11.565 | 11.565 | 0 | 16,57 s | 806 -> 630 MB |
| `adv_03_one_micro_piece` | 1.000.000 | **1.000.000** | 0 | **8,09 s** | 2.112 -> **1.529 MB** |
| `adv_04_full_length_slivers_5998x2` | 478 | **500** | +22 | 0,09 s | 19 -> 17 MB |
| `adv_05_width_slivers_1498x3_x10` | 147 | **150** | +3 | 0,35 s | 37 -> 17 MB |
| `adv_06_exact_full_sheet_6000x1500` | 0 | **1** | +1 | 0,00 s | 17 -> 17 MB |
| `adv_07_full_sheet_plus_one_tiny_n0` | 0 | 0 | 0 | 0,00 s | 17 -> 16 MB |
| `adv_08_two_halves_7495_exact_gap` | 0 | **1** | +1 | 0,02 s | 17 -> 17 MB |
| `adv_09_diagonal_only_needle_6150x4` | 7 | **25** | +18 | 105,01 s | 17 -> 16 MB |
| `adv_10_circle_r750_x2_exact_width` | 0 | **1** | +1 | 0,00 s | 16 -> 16 MB |
| `adv_18_long_thin_mix_with_circles` | 20 | **39** | +19 | 105,01 s | 17 -> 20 MB |
| 8 file còn lại (`adv_11..17, 19`) | không đổi | không đổi | 0 | 0,06–105,26 s | 16–298 MB |
| **Tổng (20 file)** | **1.034.084** | **1.051.472** | **+17.388 (0 thua)** | **max 105,26 s** | **max 1.529 MB** |

Hiệu quả trực tiếp của WP-A2 và WP8 trên CI:
- `adv_06/08/10` đạt đúng `1/1/1` trong `0,00–0,02 s`.
- `adv_03` hoàn tất toàn bộ 1.000.000 mảnh trong `8,09 s` (0 watchdog), đỉnh RAM giảm từ `2.112 MB` xuống `1.529 MB` (dưới ngưỡng kích hoạt B2 mặc định `2 GB`).
- `adv_00`–`adv_03` không có bất kỳ file nào giảm `n`; `adv_01` tăng `+17.001` bộ và giảm RAM 7 lần (`1.733 -> 245 MB`).

---

## 5. Phân tích dư địa tối ưu cho v13.4b (M5 theo `n_gap − n` và nhóm)

| Nhóm `SolverGroup` (1.000 file `train`) | Số file | Tổng `n` | Tổng `n_gap − n` (TB/file) | vs V13_CI | vs V9_CI | vs V9 (audit) | vs Oracle | Util TB | `< 80%` |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `BalancedHetero` | 421 | 7.735 | 1.419 (3,37) | +9 | +27 | −6 | −39 | 81,12% | 150 |
| `CrystalBand` | 153 | 4.013 | 712 (4,65) | +1 | +9 | −4 | −27 | 82,16% | 33 |
| `DeepConcave` | 45 | 813 | 162 (3,60) | +0 | +5 | −3 | −7 | 79,96% | 24 |
| `GiantMacroLowN` | 257 | 2.528 | 534 (2,08) | +2 | +2 | **+25** | **+0** | 77,88% | 187 |
| `UltraDense650` | 124 | 3.670 | 561 (4,52) | +2 | +15 | **−34** | **−49** | 83,60% | 9 |

Phát hiện nổi bật từ bảng M5 (khác với giả định trước đó dựa trên `util`):
1. **`UltraDense650` / tầng `pcs650` là nút thắt lớn nhất để vượt V9 (audit) và thu hồi Oracle:** riêng 124 file `UltraDense650` (trùng mạnh với G3) gánh tới **−34** trên tổng `−22` so với V9 audit (và **−49** trên tổng `−122` so với Oracle). Các ca thua nặng nhất đều nằm ở `pcs650`: `set_000547` (`29 -> 26`, −3), `set_000797` (`33 -> 31`, −2), `set_000823` (`34 -> 32`, −2), `set_000926` (`34 -> 32`, −2). Tuy nhiên phần lớn khoảng cách −34 này nhiều khả năng đến từ chênh lệch phần cứng (CI 4-vCPU vs máy V9 nhiều luồng hơn — trên cùng CI 4-vCPU, `UltraDense650` thực tế **thắng V9_CI +15 bộ**). Cần xác nhận bằng chạy V9 trên máy thi 20 luồng.
2. **`GiantMacroLowN` đã đạt ngang Oracle (`+0`) và vượt V9 audit tới `+25`:** dù có 187 file `< 80%`, `n_gap − n` trung bình chỉ `2,08` bộ và bản mới đã vượt xa V9 ở nhóm này.
3. **`BalancedHetero` (421 file) và `CrystalBand` (153 file)** còn dư địa Oracle lớn thứ hai (`−39` và `−27` bộ) kèm `n_gap − n` trung bình cao (`3,37` và `4,65` bộ/file).

---

## 6. Đánh giá các nhánh có điều kiện và việc còn thiếu trước khi tag `v13.4a`

### 6.1 Trạng thái nhánh có điều kiện theo kết quả CI hiện có

| Nhánh | Tín hiệu từ CI | Quyết định tạm thời |
|---|---|---|
| **A1** (khóa tất định + cửa sổ gom) | Nhiễu cùng commit trên 120 file chỉ `3/120` file lệch `±1` (TB `0,025` << `1,0`) | **Chưa kích hoạt**; chờ xác nhận bằng M6 (5 lượt ở 105 s, kèm 2 file có `piece_rotations`) |
| **B1** (deadline vòng trong Stage 1C/1E) | `max_t = 105,31 s` trên toàn bộ 1.342 file ở 105 s, 0 file vượt `106 s`, 0 watchdog | **Không kích hoạt** trừ khi M4 trên máy thi phát hiện `t_stage1 > 0,6 · TL` |
| **B2** (RAM vi mảnh) | Đỉnh RAM toàn bộ CI là `1.529 MB` (`adv_03`), dưới ngưỡng mặc định `2 GB` | **Chưa kích hoạt**; chỉ làm nếu giới hạn RAM máy chấm `< 3 GB` |
| **B3** (đơn điệu theo gap) | Chưa chạy M3 (`hard45` × 4 mức gap × 3 lượt) | **Chờ M3** |
| **O6** (dừng sớm) | Mọi file `train`/`holdout` trên CI vẫn dùng hết `105,04 s`; chưa đo `--early-stop` (M7) | **Chờ M4 + M7** |
| **Điều tra thêm** | `stress_36_n1_diagonal_long_beam` tụt `7 -> 4` so với V11.3_CI | Kiểm tra nguyên nhân trong `try_diagonal_needle_fastpath` / Stage 1C ở v13.4b |

### 6.2 Các bước còn thiếu để đóng trọn Definition of Done `v13.4a`

Kết quả GitHub Actions ở trên chạy trên 4-vCPU `ubuntu-latest` và không bật `FABRIC_NEST_TRACE=1`, nên **chưa thay thế hoàn toàn Pha M trên máy thi 20 luồng**. Để chính thức gắn tag `v13.4a`, cần hoàn tất 4 hạng mục còn lại:

1. **M1 + M2 trên máy thi 20 luồng:** build `2054139` (v13.2) và `f0a5e76` (`v13.4a-rc`), chạy `strat120` × 3 + `holdout`/`stress` × 1 + `adversarial` × 3 ở 105 s (bật `FABRIC_NEST_TRACE=1`), sau đó chạy `tools/stat_gate.py` để chốt cổng không hồi quy R1 và R2.
2. **M3 (đa gap đa lượt):** chạy `hard45` × `{0,2; 0,5; 1,5; 3,0}` × 3 lượt ở 30 s để xác nhận 0 file vi phạm đơn điệu theo `max(1, spread)` (đóng R3).
3. **M4 + M7 (chính sách thời gian):** chạy `trace_digest.py` và `time_policy_report.py --time-limit 105` trên trace của M1, cộng thêm 1 lượt `strat120` với `--early-stop` để chốt O6.
4. **M6 (độ lệch 10 file × 5 lượt ở 105 s, gồm 2 file có `piece_rotations`):** chốt chính thức có kích hoạt A1 hay không.

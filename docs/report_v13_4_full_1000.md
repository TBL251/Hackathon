# Báo cáo đánh giá chi tiết bộ 1.000 test `v13.4` (`output_web/v13.4/v10_full_results`)

> **Đính chính (plan_v13_5 P1-E, 2026-12-18).** Xem [report_v13_4_full_test_defects.md](report_v13_4_full_test_defects.md) §2.
> - Mọi so sánh thắng/thua ở đây chỉ dựa trên **1 lượt chạy**. Nhiễu cùng seed khoảng 25 file / 1.000 (lệch ±1). Không đọc ±1 từng file là "tụt thật" hoặc "thắng thật" khi chưa có `stat_gate` ≥ 3 lượt.
> - `stress_36` (4 bộ) **không phải hồi quy của v13.4**. Theo M-C: v13.2 (`2054139`) cũng ra 4/4/4; lỗi có từ `dc43f80` (V13); `00b9e83` (V12) ra 7, `f648d8d` (V11.3) ra 8/8/7.
> - §4.2 / §5.3: `set_000926` (32) và `set_000709` (27) **bằng V13_CI**, nên v13.4 không làm tụt. `set_000584` tự lệch 27/26 ngay trong cùng commit. Chỉ `set_000797` thua V13_CI (32 → 31, nằm trong nhiễu).
> - §4.1 "Cơ chế 1": đuôi dài là hệ quả của việc thiếu 1 bộ, không phải nguyên nhân (mật độ lõi nhóm thua 82,36% so với nhóm còn lại 82,45%).
> - `WA` đã sửa thành `1.736.947.779,89 mm²`.


- Dữ liệu kiểm định: [output_web/v13.4/v10_full_results/](file:///E:/Hackathon/output_web/v13.4/v10_full_results/summary.md) (`1.000` file JSON, `1.000` ảnh SVG, `summary.md` và 4 bảng cổng hồi quy).
- Phiên bản & môi trường sinh dữ liệu: nhánh `feat/v13.4` @ `f0a5e76`, GitHub Actions `ubuntu-latest` (4 vCPU, `x86-64-v3`), `--time-limit 105 --seed 42`, chia 20 shard.
- Kiểm định độc lập cục bộ: chạy `fabric-nest.exe --verify-only --dir train output_web\v13.4\v10_full_results\json` trực tiếp trên 1.000 file đã tải xuống; phân tích hình học trực tiếp trên toàn bộ 442.475 mảnh đã xếp và đối chiếu bố cục với các kho lưu trữ 1.000 test cũ (`v13`, `v10-full-results` [V11.1], `results_1000_Hackathon-v7v9` [V9 audit]).

---

## 1. Xác minh toàn vẹn dữ liệu và tổng quan chỉ số

| Chỉ số | Kết quả `v13.4` (1.000 file) | Ghi chú đối chiếu |
|---|---:|---|
| Số file JSON / SVG đầy đủ | `1.000` / `1.000` | Không thiếu file, không file rỗng |
| Kiểm định hình học độc lập cục bộ (`--verify-only`) | **1.000 / 1.000 VALID** (`0` lỗi, `21,21 s`) | Khớp 100% báo cáo CI |
| Tổng số bộ hoàn chỉnh (`total_n`) | **18.759 bộ** (`442.475` mảnh) | Cao nhất lịch sử chạy trên CI 4-vCPU |
| Tổng diện tích vải thừa (`WA`) | `1.736.947.779,89 mm²` | Trung bình `1.736.948 mm²` / tấm (`19,30%`) |
| Hiệu suất sử dụng vải (`util`) | TB **80,70%** \| Trung vị **81,05%** \| Min `65,49%` \| P90 `84,83%` \| Max `89,47%` | Vượt V13_CI (`80,63%`) và V9 audit (`80,65%`) về hiệu suất trung bình |
| Mật độ phần lõi (`[0, used_max_x]`) | TB **82,44%** \| Trung vị **82,39%** \| P90 `85,87%` \| Max `89,70%` | Cao hơn `util` toàn tấm `1,74` điểm phần trăm |
| Số file đạt sàn `>= 80%` | **597 / 1.000** (`87` file `>= 85%`) | Tăng +8 file so với V13_CI (`589`), +12 so với V11.3_CI (`585`) |
| Số file dưới `80%` | **403 / 1.000** (`389` `below_reachable`, `14` `below_infeasible`) | `383/389` file `below_reachable` chỉ cần **+1 bộ** để qua mốc `80%` |
| Thời gian chạy / Đỉnh RAM (CI 4-vCPU) | TB `105,04 s` \| Max **`105,31 s`** \| RAM TB `186 MB` \| Max `304 MB` | Giảm trần thời gian từ `109,09 s` (V13_CI), `0` file vượt `106 s` |

---

## 2. So sánh lịch sử các phiên bản trên 1.000 file `train/`

| Phiên bản | Tổng `n` | Util TB | `< 80%` | `v13.4` thắng / hòa / thua | Chênh lệch (`v13.4 − mốc`) | G1 (360) | G2 (460) | G3 (180) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| V6 | 17.927 | 77,19% | 779 | — | +832 | 7.605 | 6.042 | 4.280 |
| V7 | 18.638 | 80,10% | 484 | 169 / 780 / 51 | +121 | 7.903 | 6.275 | 4.460 |
| V9_CI (cùng CI 4-vCPU) | 18.701 | 80,49% | 426 | 71 / 915 / 14 | **+58** | 7.932 | 6.302 | 4.467 |
| V11.1_CI (`v10-full-results`) | 18.740 | 80,65% | 409 | 35 / 947 / 18 | **+19** | 7.941 | 6.317 | 4.482 |
| V11.3_CI | 18.736 | 80,61% | 415 | 41 / 941 / 18 | **+23** | 7.944 | 6.313 | 4.479 |
| V13_CI (`output_web/v13`) | 18.745 | 80,63% | 411 | 26 / 962 / 12 | **+14** | 7.950 | 6.312 | 4.483 |
| **`v13.4` CI (`f0a5e76`)** | **18.759** | **80,70%** | **403** | — | **0** | **7.951** | **6.320** | **4.488** |
| V9 audit (`results_1000_Hackathon-v7v9`) | 18.781 | 80,65% | 406 | 86 / 813 / 101 | −22 | 7.952 | 6.309 | 4.520 |
| Oracle (`max(V7, V9, V10)`) | 18.881 | 81,12% | 359 | 21 / 843 / 136 | −122 | 7.999 | 6.347 | 4.535 |
| Cận diện tích có khe (`n_gap`) | 22.147 | 95,89% | 0 | — | −3.388 | 9.430 | 7.548 | 5.169 |

### Đối chiếu chất lượng tie-break (`used_max_x`) giữa `v13.4` và `v13`

Trên **962 file hòa số bộ `n`** giữa `v13.4` và `v13`:
- `132` file của `v13.4` ngắn hơn (`used_max_x` giảm `> 0,5 mm`), `727` file giữ nguyên, `103` file dài hơn (`> 0,5 mm`); trung bình chiều dài giảm `−0,23 mm`.
- Toàn bộ 26 file thắng và 12 file thua so với `v13` đều có biên độ đúng `±1` bộ (không có ca sụp đổ sâu).

### Phân rã theo 5 tầng (`Stratum`)

| Tầng | Số file | `v13.4` vs `V9_CI` | `v13.4` vs `V11.1_CI` | `v13.4` vs `V9_audit` | `v13.4` vs `Oracle` |
|---|---:|---:|---:|---:|---:|
| `low75` | 85 | +4 (5W / 1L) | +0 (1W / 1L) | **+24** (25W / 1L) | **+3** (5W / 2L) |
| `mid75_80` | 383 | +20 (24W / 5L) | +7 (12W / 7L) | −3 (28W / 31L) | −25 (10W / 35L) |
| `mid80_85` | 368 | +15 (21W / 6L) | +6 (14W / 8L) | −8 (21W / 27L) | −39 (5W / 42L) |
| `pcs650` | 84 | **+11** (13W / 2L) | +3 (4W / 1L) | **−33** (5W / 33L) | **−39** (1W / 35L) |
| `dense85` | 80 | **+8** (8W / 0L) | +3 (4W / 1L) | −2 (7W / 9L) | −22 (0W / 22L) |
| **Tổng** | **1.000** | **+58 (71W / 14L)** | **+19 (35W / 18L)** | **−22 (86W / 101L)** | **−122 (21W / 136L)** |

---

## 3. Giải phẫu hình học 1.000 bố cục (`WA`, khoảng trống nội tại và đuôi phải)

### 3.1 Cơ cấu vải thừa trên toàn bộ 1.000 tấm

- Tổng diện tích vải thừa: `1.736.947.779,89 mm²` (`100%`)
  - Khoảng trống giữa các mảnh bên trong `[0, used_max_x]`: **`1.546.037.891,29 mm²` (`89,01%`)**
  - Dải đuôi phải chưa dùng `[used_max_x, 6000]`: **`190.909.884,59 mm²` (`10,99%`)**
- Chiều dài sử dụng `used_max_x`: trung bình `5.872,7 mm`, trung vị `5.908,8 mm`, nhỏ nhất `5.214,8 mm`.
- Độ rộng đuôi phải `tail_slack = 6000 − used_max_x`: trung bình `127,3 mm`, trung vị `91,2 mm`; có **101 file** còn dư `> 300 mm` và **13 file** còn dư `> 500 mm`.
- Tỷ lệ đuôi so với chiều dài trung bình 1 bộ (`tail_ratio = tail_slack / (used_max_x / n)`):
  - `>= 0,50×` một bộ: **272 file**
  - `>= 0,70×` một bộ: **111 file**
  - `>= 0,85×` một bộ: **43 file**
  - `>= 1,00×` một bộ: **11 file** (dư hẳn hơn chiều dài trung bình của 1 bộ hoàn chỉnh nhưng chưa nhét được bộ `n + 1`).

### 3.2 Phân bố hiệu suất và cấu trúc 403 file dưới 80%

| Khoảng `util` | Số file | Tỷ lệ |
|---|---:|---:|
| `< 70%` | 4 | 0,4% |
| `70% – 75%` | 45 | 4,5% |
| `75% – 78%` | 146 | 14,6% |
| `78% – 80%` | 208 | 20,8% |
| `80% – 82%` | 231 | 23,1% |
| `82% – 85%` | 279 | 27,9% |
| `>= 85%` | 87 | 8,7% |

Trong **403 file `< 80%`**:
- **14 file bất khả thi (`below_infeasible`)**: cần mật độ `> 88,5%` mới đủ số bộ nguyên qua mốc `80%` (ví dụ `set_000948` cần `91,69%`, `set_000230` cần `91,63%`).
- **389 file khả thi (`below_reachable`)**:
  - **383 file** chỉ cần đúng **+1 bộ** là vượt `80%` (`5` file cần +2 bộ, `1` file cần +3 bộ).
  - Trong 389 file này, có **54 file** đã được Oracle chứng minh đạt `>= 80%` (`41` file từng đạt ở V9 audit).

### 3.3 Phân rã hình học theo 5 nhóm `SolverGroup`

| Nhóm | Số file | Util TB | Mật độ lõi TB | Đuôi phải TB | Tỷ trọng thừa đuôi / lõi | Ca suýt vừa (`tail_ratio >= 0,70`) | `n_gap − n` TB | vs V9_CI | vs V9_audit | vs Oracle |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|---:|
| `BalancedHetero` | 421 | 81,12% | 82,67% | 111,9 mm | 9,9% / 90,1% | **45** | 3,37 | +27 | −6 | **−39** |
| `CrystalBand` | 153 | 82,16% | 83,32% | 83,9 mm | 7,8% / 92,2% | 25 | 4,65 | +9 | −4 | −27 |
| `DeepConcave` | 45 | 79,96% | 81,50% | 112,6 mm | 9,4% / 90,6% | 3 | 3,60 | +5 | −3 | −7 |
| `GiantMacroLowN` | 257 | 77,88% | 80,71% | **210,9 mm** | **15,9%** / 84,1% | 25 | 2,08 | +2 | **+25** | **+0** |
| `UltraDense650` | 124 | 83,60% | 84,52% | 65,0 mm | 6,6% / 93,4% | 13 | 4,52 | +15 | **−34** | **−49** |

---

## 4. Chẩn đoán nguyên nhân của 136 file thua Oracle (`−143` bộ gộp)

So sánh trực tiếp hình học 1.000 bố cục của `v13.4` với kho `v7v9` (`18.781` bộ) và `tools/ci_reference_full.csv` cho thấy 136 file thua Oracle tách rõ thành **3 cơ chế khác nhau**:

### 4.1 Cơ chế 1 — Nghẽn nhét bộ cuối vào đuôi phải (40 file, 42 bộ, `tail_ratio >= 0,70`)

Đây là nhóm dư địa dễ thu hồi nhất vì phần lõi của `v13.4` **đã nén chặt hơn hoặc ngang bằng V9**, nhưng giai đoạn nối đuôi / Tầng 2 không đưa thêm được bộ `n + 1` vào khoảng trống sẵn có ở bên phải:

| File | Nhóm | `v13.4`: `n`, `used_max_x`, đuôi phải, mật độ lõi | Kho `v7v9` / Oracle | Nhận xét hình học |
|---|---|---|---:|---|
| `set_000439.json` | `UltraDense650` | `n=21`, `5.702,8 mm`, dư **`297,2 mm` (`1,09×`)**, lõi **`87,31%`** | `n=22`, `5.995,3 mm`, lõi `87,01%` | Lõi `v13.4` đặc hơn V9 nhưng bỏ trống 1,09× bộ ở đuôi |
| `set_000481.json` | `BalancedHetero` | `n=14`, `5.571,4 mm`, dư **`428,6 mm` (`1,08×`)**, lõi **`82,91%`** | `n=15`, `6.000,0 mm`, lõi `82,49%` | Lõi `v13.4` đặc hơn V9; thêm 1 bộ vượt `80%` (`76,99% -> 82,49%`) |
| `set_000309.json` | `CrystalBand` | `n=24`, `5.739,7 mm`, dư **`260,3 mm` (`1,09×`)**, lõi `84,83%` | Oracle `25` (`v7v9=24`) | Thừa 1,09× bộ ở đuôi phải |
| `set_000226.json` | `CrystalBand` | `n=30`, `5.790,5 mm`, dư **`209,5 mm` (`1,09×`)**, lõi `86,60%` | Oracle `31` (`v7v9=30`) | Thừa 1,09× bộ ở đuôi phải |
| `set_000691.json` | `BalancedHetero` | `n=18`, `5.670,1 mm`, dư **`329,9 mm` (`1,05×`)**, lõi `86,17%` | Oracle `19` (`v7v9=18`) | Lõi hơn V9 `+3,4%`, dư `330 mm` |
| `set_000741.json` | `GiantMacroLowN` | `n=12`, `5.532,3 mm`, dư **`467,7 mm` (`1,01×`)**, lõi `84,23%` | Oracle `13` (`v7v9=12`) | Thêm 1 bộ nhảy `77,66% -> 84,14%` |
| `set_000926.json` | `UltraDense650` | `n=32`, `5.824,9 mm`, dư **`175,1 mm` (`0,96×`)**, lõi `84,37%` | `v7v9=34` (lõi `88,23%`), `V11.3_CI=33` | Vừa thiếu mật độ lõi, vừa bỏ trống `0,96×` bộ ở đuôi |

### 4.2 Cơ chế 2 — Thiếu thông lượng trên `UltraDense650` / `pcs650` ở máy CI 4-vCPU (47 file `tail_ratio < 0,35` + 49 file `0,35–0,70`)

Đối chiếu 6 file thua đậm nhất so với `V9_audit` (`−2` đến `−3` bộ) cho thấy yếu tố phần cứng đóng vai trò quyết định:

| File | Nhóm | `V7` | `V9_CI` (4 vCPU) | `V11.1_CI` | `V11.3_CI` | **`v13.4` CI** | `V9_audit` (máy mạnh) | Mật độ lõi `v13.4` vs `v7v9` |
|---|---|---:|---:|---:|---:|---:|---:|---|
| `set_000547.json` | `UltraDense650` | 26 | 26 | 26 | 26 | **26** | 29 | `76,30%` vs `85,62%` |
| `set_000926.json` | `UltraDense650` | 32 | 32 | 32 | 33 | **32** | 34 | `84,37%` vs `88,23%` |
| `set_000797.json` | `UltraDense650` | 31 | 32 | 32 | 32 | **31** | 33 | `81,45%` vs `84,70%` |
| `set_000584.json` | `BalancedHetero` | 27 | 26 | 26 | 26 | **26** | 28 | `79,27%` vs `83,57%` |
| `set_000709.json` | `DeepConcave` | 27 | 27 | 28 | 28 | **27** | 29 | `82,78%` vs `87,97%` |
| `set_000823.json` | `UltraDense650` | 32 | 31 | 32 | 32 | **32** | 34 | `79,09%` vs `83,72%` |

Nhận định tách biến:
- Trên 4/6 file (`set_000547`, `set_000584`, `set_000823` và phần lớn `pcs650`), **cả `V9_CI` lẫn mọi bản CI 4-vCPU đều kẹt ở cùng mức thấp** (`26`, `26`, `31–32`), còn `V9_audit` đạt cao hơn nhờ máy nhiều luồng chạy nhiều vòng tìm kiếm hơn. Trên cùng phần cứng CI 4-vCPU, `v13.4` thực tế **thắng `V9_CI` +11 bộ** ở `pcs650` và **+15 bộ** ở `UltraDense650`.
- Tuy vậy, `set_000797` (`32 -> 31`), `set_000709` (`28 -> 27`) và `set_000926` (`33 -> 32`) là các ca tụt `−1` thực sự ngay trên cùng CI 4-vCPU so với `V11.3_CI`, nên cần ưu tiên mổ xẻ log trace.

### 4.3 Danh sách 12 file dễ đẩy qua sàn 80% nhất (nhu cầu +1 bộ, `tail_ratio >= 0,90`)

Các file dưới đây đang dưới `80%`, chỉ cần thêm đúng 1 bộ và đang còn trống `>= 90%` chiều dài một bộ ở đuôi phải:

| File | Nhóm | `n` hiện tại (Oracle) | `util` -> `util(+1)` | `used_max_x` | Đuôi phải (`tail_ratio`) |
|---|---|---:|---|---:|---:|
| `set_000481.json` | `BalancedHetero` | 14 (15) | `76,99% -> 82,49%` | `5.571,4 mm` | `428,6 mm` (`1,08×`) |
| `set_000119.json` | `BalancedHetero` | 15 (15) | `78,53% -> 83,76%` | `5.614,7 mm` | `385,3 mm` (`1,03×`) |
| `set_000741.json` | `GiantMacroLowN` | 12 (13) | `77,66% -> 84,14%` | `5.532,3 mm` | `467,7 mm` (`1,01×`) |
| `set_000837.json` | `BalancedHetero` | 17 (17) | `78,75% -> 83,38%` | `5.663,7 mm` | `336,3 mm` (`1,01×`) |
| `set_000315.json` | `BalancedHetero` | 16 (16) | `78,58% -> 83,49%` | `5.644,7 mm` | `355,3 mm` (`1,01×`) |
| `set_000850.json` | `BalancedHetero` | 13 (14) | `77,38% -> 83,34%` | `5.574,9 mm` | `425,1 mm` (`0,99×`) |
| `set_000706.json` | `GiantMacroLowN` | 9 (9) | `72,22% -> 80,24%` | `5.423,1 mm` | `576,9 mm` (`0,96×`) |
| `set_000467.json` | `BalancedHetero` | 16 (17) | `76,77% -> 81,57%` | `5.676,1 mm` | `323,9 mm` (`0,91×`) |
| `set_000304.json` | `BalancedHetero` | 15 (15) | `77,41% -> 82,57%` | `5.657,0 mm` | `343,0 mm` (`0,91×`) |
| `set_000900.json` | `BalancedHetero` | 16 (16) | `78,16% -> 83,05%` | `5.677,7 mm` | `322,3 mm` (`0,91×`) |
| `set_000298.json` | `BalancedHetero` | 15 (16) | `77,60% -> 82,77%` | `5.658,3 mm` | `341,7 mm` (`0,91×`) |
| `set_000434.json` | `GiantMacroLowN` | 10 (10) | `77,00% -> 84,70%` | `5.504,0 mm` | `496,0 mm` (`0,90×`) |

---

## 5. Đề xuất hành động ưu tiên cho `v13.4b` từ bằng chứng 1.000 bố cục

1. **Đóng Pha M trên máy thi 20 luồng trước khi sửa thuật toán:** xác nhận mức tăng thực tế trên `pcs650` / `UltraDense650` khi có đủ 20 luồng (`set_000547`, `set_000823`, `set_000584`), chạy `stat_gate` đối chứng `2054139`, đa gap M3 và `--early-stop` M7 để gắn tag `v13.4a`.
2. **Đánh thẳng vào Cơ chế 1 (40 file thua Oracle + 111 file có `tail_ratio >= 0,70`):** ưu tiên tăng cường nén dịch trái cục bộ vùng biên phải + đào khe đuôi phải (`excavate.rs` / `tail_evacuation` / `Stage 1D`) khi `tail_ratio >= 0,70`. Riêng việc giải phóng nhóm 40 file này có thể thu hồi ngay một phần lớn dư địa Oracle và đẩy hàng chục file trong `BalancedHetero` / `GiantMacroLowN` vượt mốc `80%`.
3. **Điều tra 12 ca thua `V13_CI` (`−1` mỗi file) và 3 ca tụt so với `V11.3_CI` (`set_000797`, `set_000709`, `set_000926`):** so sánh trace Stage 1 / Stage 2 để xem thay đổi ngân sách hay phân bổ worker nào làm mất nhịp nén cuối.
4. **Không dồn công vào `GiantMacroLowN` chỉ vì `util` thấp:** dữ liệu cho thấy nhóm này đã đạt `0` thua ròng so với Oracle và `+25` so với V9 audit; phần `15,9%` thừa đuôi chủ yếu do kích thước 1 bộ lớn (`n` nhỏ) và nên hưởng lợi gián tiếp từ cải thiện nén đuôi phải ở mục 2.

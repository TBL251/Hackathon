# Báo cáo tình trạng project `fabric-nest` (v13.5, `feat/v13.5` @ `a33484d`)

- *Sửa lần 6 (2026-12-19):* thêm §15, kết quả plan v13.6 Phase B (telemetry, `stage1_timing`, bộ `exam_edge`).
- *Sửa lần 5 (2026-12-19):* thêm §14, kết quả CI của plan v13.6 Phase A (`06faa12`): bản vá deadline `TailFrontier` đạt cổng; cập nhật §0, §11, §13.
- Ngày: 2026-12-18. *Sửa lần 3 (cùng ngày), theo bản đánh giá thứ ba:* §12 bước 7 dùng `strat120` × 3 cộng 1 lượt full `≥ 18.809` (mốc full chỉ có 1 lượt); thêm bảng quyết định ở cuối §12 (người dùng đã chốt: hướng 1 cho 1b, ngưỡng `+50`).
- *Sửa lần 2 (cùng ngày), theo bản đánh giá thứ hai:* sửa câu về `L × W` ở §1a / §1b theo đúng mục "Giới hạn" của đề; thêm cấu trúc 2 engine ở §7; thêm đề xuất ngưỡng số cho bước chạy máy 20 luồng ở §12.
- *Sửa lần 1 (cùng ngày), theo bản đánh giá độc lập:* thêm luật thi theo đề gốc (§1a), lỗi tràn deadline của `TailFrontier` (§4.4), kiểm 9 file dao động (§4.5), `holdout` / D4 (§3.1), tie-break thời gian, phân biệt Vòng loại và Chung kết (§1b), vệ sinh project (§11). Mọi khẳng định của bản đánh giá đã được kiểm lại trên code, CSV và file đề; các chỗ lệch được ghi rõ.
- Phạm vi: toàn bộ số liệu đo được tới thời điểm này, so sánh với các phiên bản trước (V6 → v13.4a-rc → các commit v13.5).
- Báo cáo chi tiết từng bước đo: [report_v13_5_p0.md](report_v13_5_p0.md). Plan: [plan_v13_5.md](plan_v13_5.md) rev 4. Số liệu full 1.000 file của v13.4: [report_v13_4_full_1000.md](report_v13_4_full_1000.md), [report_v13_4a_ci.md](report_v13_4a_ci.md).

---

## 0. Tóm tắt

| Câu hỏi | Trả lời ngắn |
|---|---|
| Bản tốt nhất đã đo đủ 1.000 file | **v13.4a-rc (`f0a5e76`)**: 18.759 bộ, util TB 80,70%, 403 file `< 80%`, 1.000/1.000 VALID, max 105,31 s, RAM max 304 MB. |
| v13.5 đã chạy full 1.000 file chưa | **Chưa.** Mọi so sánh v13.5 hiện dựa trên `strat120` (120 file × 3 lượt), `pcs650_arc` (46 file × 3 lượt) và `stress` / `adversarial`. |
| v13.5 có tốt hơn v13.4a-rc trên `strat120` không | **Ngang nhau.** `f0a5e76` → `7d5374c`: `D = 0` (`B = 3`); `f0a5e76` → `a33484d`: `D = −1` (`B = 3`). Không thụt lùi, cũng chưa tăng vượt nhiễu. |
| v13.5 tốt hơn ở đâu | **D1 (`stress_36`)**: 4 → 8 bộ trên 4 luồng (cục bộ, TL 10–30 s) ở `722c09f` và `7d5374c`; trên CI (3 s/file) 4 → 6. Tổng 52 file `stress` ở 3 s: 1.662 → 1.674 (`7d5374c`). Độ bền: chế độ `--dir`, công cụ đo hình học, trace theo worker. |
| v13.4 so với V9 trên cùng CI | **v13.4 hơn có ý nghĩa thống kê:** `strat120` `D = +14 > B = 11`, 15 file thắng / 1 thua. Full 1.000 file: +58 bộ (18.759 so với 18.701). |
| Khoảng cách tới mục tiêu | Mục tiêu sau P4: ≥ 18.880 (bằng Oracle). Còn thiếu **121 bộ** so với 18.759. Chưa có số full mới. Lưu ý: Oracle gộp nhiễu dương khi lấy max qua 3 bản, nên đây là mốc lạc quan (§10). *(Đính chính §27: kho V9 audit chạy trên cùng GitHub CI, không có lợi thế phần cứng.)* |
| Lỗi mới phát hiện | **`TailFrontier` tràn deadline** (từ `7d5374c`): số lượt `> 105,2 s` trên `strat120` tăng từ 2/360 lên 61/360 (`7d5374c`) và 68/360 (`a33484d`); trên `pcs650_arc` từ 1/138 lên 60/138. Gốc: worker chỉ kiểm `should_stop()` 32 vòng/lần; `smart_insert_set_into_layout` không kiểm deadline trong vòng quét góc (§4.4). **Đã sửa ở `78de7d2`** (sửa lần 5): còn 1/360 và 1/138 (§14). |
| Điểm yếu ngoài `train/` | `holdout` (150 file, L/W thay đổi, có mảnh tròn): util TB 77,77%, chỉ 47/150 file `≥ 80%`. Nhóm `low_n_many_types` (D4): 1/30 file `≥ 80%`, util TB 72,70% (§3.1). v13.5 chưa đo lại `holdout`. |
| Hướng đi của v13.5 | 4 commit đổi solver (`722c09f`, `7d5374c`, `3d0b1a1`, `a33484d`) chưa tăng `strat120`. Các đầu mục sinh điểm (BT1 bước 2, P2-S0, P2-S3, P2-S5) chưa làm. |
| Việc đang chờ quyết định | Lớp 1b (`a33484d`) làm `stress_36` giảm 8 → 7 ổn định (4 luồng). Đề xuất: bỏ bảo vệ `Compress` cho riêng nhóm `FinalsOrSpecial`, gộp chung commit với bản vá deadline `TailFrontier` (§8, §12). |

---

## 1. Cách đo

| Thứ | Giá trị |
|---|---|
| Đề | `train/` 1.000 file (tấm 6.000 × 1.500 mm); `holdout/` 150 file (L/W thay đổi); `stress_tests/` 52 file; `adversarial_tests/` 20 file |
| Tập con | `strat120`: 120 file phân tầng (`low75`, `mid75_80`, `mid80_85`, `pcs650`, `dense85`, mỗi tầng 24 file). `pcs650_arc`: 46 file `pcs650` có mảnh vòng cung. |
| Máy | GitHub CI: 4 vCPU (`RAYON_NUM_THREADS=4`). Máy cục bộ: Windows 12 luồng. Máy thi: 20 luồng (chưa chạy theo §8 mục 3 của báo cáo P0). |
| Thời gian | `--time-limit 105` trên `strat120`, `pcs650_arc`, `full`. Bước kiểm nhanh `stress` trong mỗi lần push: 3 s/file. |
| Chỉ số | `n` = số bộ hoàn chỉnh (mục tiêu chính); `util` = hiệu suất vải; `WA` = diện tích thừa; thời gian; đỉnh RAM; hợp lệ theo `--verify-only`. |
| Kiểm định | `tools/stat_gate.py`. `D` = trung vị chênh tổng `n` giữa các cặp lượt; `B = max(B_pair, B_var, B_boot)` = ngưỡng nhiễu; FAIL khi `D < −B` hoặc sign test âm có ý nghĩa. `k+` / `k-` = số file tăng / giảm theo trung vị 3 lượt. |
| Nhiễu đã biết | Cùng seed, khoảng 25 / 1.000 file lệch ±1 giữa các lượt (đua song song ở Stage 2). Trên `strat120`, `B` từ 3 đến 11 tùy bản. |

---

## 1a. Luật thi theo đề gốc (`02 - Đề thi IT Hackathon 2026.docx`)

| Mục | Đề gốc | Ảnh hưởng tới project |
|---|---|---|
| Tấm vải | Mục "Giới hạn" ghi **`L = 6000 mm, W = 1500 mm`**. JSON vẫn truyền `L`, `W` (số nguyên) trong từng file, và đề có câu "các file đầu vào khác dùng khác đường viền hoặc khác khoảng giá trị". *(Sửa lần 2: bản trước ghi sai rằng đề không cố định kích thước tấm.)* | Vòng loại theo giới hạn là 6.000 × 1.500. Hỗ trợ `L × W` khác (`holdout` có 29 cặp) là dự phòng cho Chung kết hoặc file ngoài giới hạn. Các ngưỡng 650 / 540 / 0,88 `L` đã chuẩn hóa một phần qua `ScaleProfile`. |
| Khe cắt | `g = 1 mm` cố định, không ghi trong file; không áp dụng giữa mảnh và mép vải | Đúng với `s1_gap` / `s2_gap` hiện tại |
| Mảnh | Đa giác đơn 3–256 đỉnh, CCW, có thể lõm, không lỗ; hoặc hình tròn bán kính nguyên `≥ 1`. Một bộ tối đa 30 loại và 40 mảnh. | Xem dải dữ liệu thật ở bảng dưới |
| Xoay / lật | Xoay bất kỳ trong `[0, 2π)`; **không được lật**. Ảnh gương là một loại mảnh riêng. | Đúng với `RotationPolicy::Continuous`, `allow_flip = false` |
| Kiểm hợp lệ | Checker khớp xoay + dời, sai số `ε = 10⁻⁶ mm`; khe `≥ g − ε`; mảnh nằm trong `[−ε, L + ε] × [−ε, W + ε]`. Khuyên in tọa độ ít nhất 9 chữ số thập phân. | `verifier.rs` đối chiếu cùng luật |
| Thời gian | **Tối đa 2 phút mỗi bộ test.** Bộ không hợp lệ hoặc quá 2 phút: `WA = L × W` (tức `n = 0`), vẫn cộng vào tổng. | TL nội bộ 105 s chừa 15 s. Lỗi tràn deadline ở §4.4 làm giảm khoảng chừa này. |
| Xếp hạng | Tổng `WA` nhỏ nhất thắng. Hai tổng `WA` chênh dưới 0,01 mm² coi như bằng nhau, khi đó **chạy nhanh hơn thắng**. Cách đo thời gian sẽ công bố sau. | Hiện mọi file chạy hết khoảng 105 s. `--early-stop` (dừng Stage 2 khi bế tắc) có trong `main.rs`, mặc định tắt, chưa đo trong v13.5. |
| RAM | Đề không ghi giới hạn RAM bằng con số. | Không phải ràng buộc chấm. Đỉnh RAM v13.4a-rc: 304 MB (`train`), 1.529 MB (`adversarial`). |
| Dữ liệu mẫu | File mẫu: 6–16 loại mảnh, 8–40 mảnh/bộ, 4–96 đỉnh. Đề ghi: "Các file đầu vào khác dùng khác đường viền hoặc khác khoảng giá trị." | Bộ chấm có thể ra ngoài dải `train/`, tới 30 loại, 256 đỉnh, hình tròn. |

Dải dữ liệu thật trong repo (đếm lại từ JSON):

| Tập | File | Loại mảnh / bộ | Mảnh / bộ | Đỉnh / đa giác | Loại mảnh tròn | Số cặp `L × W` |
|---|---:|---|---|---|---:|---:|
| `train` | 1.000 | 6–16 | 9–40 | 4–96 | 0 | 1 |
| `holdout` | 150 | 6–22 | 10–37 | 4–96 | 112 | 29 |
| `stress_tests` | 52 | 1–30 | 1–40 | 3–256 | 35 | 1 |
| `adversarial_tests` | 20 | 1–30 | 1–40 | 3–256 | 4 | 1 |

- Bản đánh giá ghi `holdout` có 17–30 loại mảnh và đa giác 256 đỉnh; số đếm thực tế là **tối đa 22 loại và 96 đỉnh**.
- Ca 23–30 loại và ca 256 đỉnh chỉ có trong `stress` / `adversarial`, là các tập tổng hợp nhỏ. Chưa có tập lớn nào mô phỏng dải này.

## 1b. Vòng loại và Vòng Chung kết

- Đề gốc: sản phẩm Chung kết **bắt buộc kế thừa** sản phẩm Vòng loại. Phần "phát triển thêm" sẽ được công bố trước Chung kết. Đề cũng ghi checker và công cụ vẽ SVG được công bố trên trang web cuộc thi, và bộ test sẽ được dùng để chấm điểm sau khi vào Vòng Chung kết (câu này đọc được theo nhiều nghĩa; nên hỏi lại Ban tổ chức).
- Các tính năng dưới đây là chuẩn bị trước cho Chung kết, **không chặn Vòng loại**. Trạng thái lấy từ `fabric-nest/ARCHITECTURE.md` §2 và đã đối chiếu có mặt trong `model.rs` / `io.rs`; v13.5 không đo lại.

| Tính năng | Trạng thái | Cần cho |
|---|---|---|
| `defect_zones` (vùng lỗi) | Đọc JSON, né lỗi ở Stage 1, Stage 2, Fast-CDE và `verifier` | Chung kết (nếu đề có) |
| `gap` tùy biến | Chạy toàn pipeline | Chung kết (nếu đề có) |
| `L × W` bất kỳ | Ngưỡng chuẩn hóa theo `ScaleProfile` | Dự phòng. Giới hạn Vòng loại là 6.000 × 1.500, nhưng JSON vẫn truyền `L`, `W` theo file. |
| `allowed_angles_deg` / `piece_rotations` | Toàn cục: toàn pipeline; theo từng mảnh: chỉ nhánh `Fast-CDE + Sparrow-NG` | Chung kết (nếu đề có) |
| `objective` (`min_strip_length`, `max_weighted_bundles`) | Đọc JSON. `min_strip_length` chạy được. `max_weighted_bundles` chưa dùng trọng số. | Chung kết (nếu đề có) |
| `allow_flip` | `verifier` kiểm được phản xạ; solver **chưa** sinh biến thể lật | Chung kết (nếu đề có); Vòng loại cấm lật |

---

## 2. Dòng phiên bản

| Bản | Commit solver | Ghi chú |
|---|---|---|
| V6 | `0f5c308` | Còn nhánh xoay vòng `ci + variant + band_pos`, `k = 6` |
| V7 | `ec7c92c` | `k = 8` |
| V9 | `57dca4e` (run full CI dựng từ `aa80def`, solver giống hệt) | Đã mất nhánh xoay vòng |
| V11.1 / V11.3 | `f648d8d` (V11.3, ứng viên) | |
| V12 | `d62f1bb` … `00b9e83` | |
| V13 | `dc43f80` | Thêm router V13 bandit → sinh lỗi D1 |
| v13.2 | `2054139` | |
| **v13.4a-rc** | **`f0a5e76`** | Mốc so sánh chính của v13.5 |
| v13.5 P0/P1 | `155e160`, `6ff63ee` | Độ bền `--dir`, công cụ đo, CI; không đổi solver |
| v13.5 P2-D1 | `722c09f` | Sửa gốc D1 |
| v13.5 BT1 bước 1 | `7d5374c` | `TailFrontier` có slot trên ≤ 5 worker |
| v13.5 Lớp 1a | `3d0b1a1` | Gom chia slot Stage 2 về `plan_stage2_roster`; không đổi hành vi |
| v13.5 Lớp 1b | `a33484d` | Bandit không lấy slot lõi V12; **chờ quyết định** |

---

## 3. Full 1.000 file `train/` (mốc lịch sử, CI 4 vCPU)

Chưa có số của v13.5. Bảng dưới là số đã chốt ở các báo cáo v13.4.

| Phiên bản | Tổng `n` | Util TB | File `< 80%` | v13.4 thắng / hòa / thua | v13.4 − mốc | G1 (360) | G2 (460) | G3 (180) |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| V6 | 17.927 | 77,19% | 779 | — | +832 | 7.605 | 6.042 | 4.280 |
| V7 | 18.638 | 80,10% | 484 | 169 / 780 / 51 | +121 | 7.903 | 6.275 | 4.460 |
| V9_CI | 18.701 | 80,49% | 426 | 71 / 915 / 14 | +58 | 7.932 | 6.302 | 4.467 |
| V11.1_CI | 18.740 | 80,65% | 409 | 35 / 947 / 18 | +19 | 7.941 | 6.317 | 4.482 |
| V11.3_CI | 18.736 | 80,61% | 415 | 41 / 941 / 18 | +23 | 7.944 | 6.313 | 4.479 |
| V13_CI | 18.745 | 80,63% | 411 | 26 / 962 / 12 | +14 | 7.950 | 6.312 | 4.483 |
| **v13.4a-rc (`f0a5e76`)** | **18.759** | **80,70%** | **403** | — | 0 | **7.951** | **6.320** | **4.488** |
| V9 audit (`3f0deb9`, repo `Hackathon-v7v9`, cùng GitHub CI; xem §27) | 18.781 | 80,65% | 406 | 86 / 813 / 101 | −22 | 7.952 | 6.309 | 4.520 |
| Oracle (`max(V7, V9, V10)` từng file) | 18.881 | 81,12% | 359 | 21 / 843 / 136 | −122 | 7.999 | 6.347 | 4.535 |
| Cận diện tích có khe `n_gap` | 22.147 | 95,89% | 0 | — | −3.388 | 9.430 | 7.548 | 5.169 |

Chi tiết v13.4a-rc trên full (run `49957745936`):

| Chỉ số | Giá trị |
|---|---|
| Mảnh đã xếp | 442.475 |
| `WA` | 1.736.947.779,89 mm² (TB 1.736.948 mm² / tấm, 19,30%) |
| Util | TB 80,70%; trung vị 81,05%; min 65,49%; P90 84,83%; max 89,47% |
| Mật độ lõi `[0, used_max_x]` | TB 82,44%; trung vị 82,39% |
| File `≥ 80%` / `≥ 85%` | 597 / 87 |
| File `< 80%` | 403 (389 còn với tới, 14 không thể); 383/389 chỉ cần +1 bộ |
| Thời gian | TB 105,04 s; max 105,31 s; 0 file vượt 106 s |
| RAM | TB 186 MB; max 304 MB |

Các tập khác của v13.4a-rc trên CI:

| Tập | Run | Hợp lệ | Tổng `n` | Util TB | `≥ 80%` | Thời gian TB / max | RAM max |
|---|---|---:|---:|---:|---:|---|---:|
| `strat120` | `49957722045` | 120/120 | 2.508 | 81,32% | 81/120 | 105,04 / 105,26 s | 284 MB |
| `holdout` | `49957729938` | 150/150 | 2.125 | 77,77% | 47/150 | 105,02 / 105,26 s | 302 MB |
| `stress` | `49957735641` | 52/52 | 1.707 | 77,25% | 37/52 | 86,85 / 105,10 s | 269 MB |
| `adversarial` | `49957740677` | 20/20 | 1.051.472 | 56,91% | 4/20 | 44,26 / 105,26 s | 1.529 MB |

### 3.1 `holdout` theo nhóm (v13.4a-rc, run `49957729938`, 1 lượt)

| Nhóm | File | Tổng `n` | So với V11.3_CI | TB `n_gap − n` | Util TB (min) | `≥ 80%` |
|---|---:|---:|---|---:|---|---:|
| `concave_cotile` | 25 | 395 | +0 (0W / 0L) | 2,88 | 80,46% (78,26%) | 15/25 |
| `garment_circles` | 30 | 384 | +4 (5W / 1L) | 2,60 | 78,98% (71,99%) | 12/30 |
| **`low_n_many_types`** (D4) | 30 | 208 | +0 (1W / 1L) | 1,93 | **72,70% (62,69%)** | **1/30** |
| `scaled_aniso` | 30 | 422 | +0 (1W / 1L) | 3,23 | 77,55% (72,26%) | 4/30 |
| `varied_lw` | 35 | 716 | +3 (4W / 1L) | 3,97 | 79,35% (64,57%) | 15/35 |
| **Tổng** | **150** | **2.125** | **+7 (11W / 4L)** | **3,00** | **77,77% (62,69%)** | **47/150** |

- So với `train` (util TB 80,70%, 59,7% file `≥ 80%`), `holdout` thấp hơn 2,9 điểm util và chỉ 31,3% file `≥ 80%`.
- `low_n_many_types`: `n` nhỏ nên mỗi bộ chiếm nhiều phần trăm util. Khoảng cách tới cận `n_gap` thấp nhất (1,93 bộ), nhưng util thấp nhất.
- `holdout` chỉ có 1 lượt cho v13.4a-rc và **chưa có lượt nào cho v13.5**. Plan v13.5 §1 quy tắc 5 yêu cầu đo `holdout` cho mỗi việc P2 / P4.

---

## 4. `strat120` trên CI (TL 105 s, 3 lượt mỗi bản)

### 4.1 Tổng quan

| Bản | File | Σ `n` từng lượt | Σ trung vị 3 lượt | Util TB (trung vị) | File `≥ 80%` | File dao động giữa 3 lượt | Hợp lệ | Thời gian max (s) |
|---|---:|---|---:|---:|---:|---:|---:|---:|
| V9 `57dca4e` | 120 | 2.495 / 2.487 / 2.498 | 2.495 | 80,97% | 75 | 16 | 360/360 | 105,09 |
| v13.2 `2054139` | 120 | 2.506 / 2.506 / 2.507 | 2.506 | 81,29% | 79 | 3 | 360/360 | 105,26 |
| **v13.4a-rc `f0a5e76`** | 120 | 2.508 / 2.508 / 2.507 | **2.509** | 81,36% | 81 | 4 | 360/360 | 105,27 |
| P2-D1 `722c09f` | 120 | 2.506 / 2.505 / 2.509 | 2.506 | 81,27% | 80 | 6 | 360/360 | 105,37 |
| BT1-1 `7d5374c` | 120 | 2.510 / 2.507 / 2.510 | **2.509** | 81,37% | 81 | 4 | 360/360 | 105,45 |
| L1b `a33484d` | 120 | 2.507 / 2.508 / 2.512 | 2.508 | 81,33% | 81 | 9 | 360/360 | 105,59 |

### 4.2 Theo tầng (Σ trung vị 3 lượt)

| Bản | `low75` | `mid75_80` | `mid80_85` | `pcs650` | `dense85` |
|---|---:|---:|---:|---:|---:|
| V9 `57dca4e` | 237 | 374 | 511 | 704 | 669 |
| v13.2 `2054139` | 239 | 375 | 513 | 708 | 671 |
| v13.4a-rc `f0a5e76` | 239 | 375 | 514 | **710** | 671 |
| P2-D1 `722c09f` | 238 | 375 | 514 | 708 | 671 |
| BT1-1 `7d5374c` | 239 | 375 | 514 | 709 | **672** |
| L1b `a33484d` | 238 | 375 | 514 | 709 | **672** |

Theo nhóm hình học (G1 / G2 / G3 trong `analysis_v13_2/groups.csv`):

| Bản | G1 | G2 | G3 |
|---|---:|---:|---:|
| V9 `57dca4e` | 941 | 642 | 912 |
| v13.2 `2054139` | 947 | 645 | 914 |
| v13.4a-rc `f0a5e76` | 948 | 646 | 915 |
| P2-D1 `722c09f` | 948 | 644 | 914 |
| BT1-1 `7d5374c` | 948 | 646 | 915 |
| L1b `a33484d` | 948 | 645 | 915 |

### 4.3 Kiểm định `stat_gate`

| Before → After | `D` | `B` (`B_pair` / `B_var` / `B_boot`) | `k+` / `k-` | Kết quả |
|---|---:|---|---|---|
| V9 `57dca4e` → v13.4a-rc `f0a5e76` | **+14** | 11 (11 / 5,03 / 7) | 15 / 1 | PASS, **tăng vượt nhiễu** |
| v13.2 `2054139` → v13.4a-rc `f0a5e76` | +3 | 3 (1 / 2 / 3) | 3 / 0 | PASS, bằng ngưỡng nhiễu |
| v13.4a-rc `f0a5e76` → P2-D1 `722c09f` | −3 | 3 (1 / 2,31 / 3) | 0 / 3 | PASS, trong nhiễu |
| P2-D1 `722c09f` → BT1-1 `7d5374c` | +3 | 4 (4 / 2,83 / 4) | 3 / 0 | PASS, trong nhiễu |
| BT1-1 `7d5374c` → L1b `a33484d` | −1 | 3 (3 / 2,31 / 3) | 0 / 1 | PASS, trong nhiễu |
| v13.4a-rc `f0a5e76` → BT1-1 `7d5374c` | 0 | 3 | 1 / 1 | PASS, ngang |
| v13.4a-rc `f0a5e76` → L1b `a33484d` | −1 | 3 | 1 / 2 | PASS, ngang |
| V9 `57dca4e` → L1b `a33484d` | **+13** | 11 | 14 / 1 | PASS, **tăng vượt nhiễu** |

Thắng / hòa / thua từng file so với v13.4a-rc (trung vị 3 lượt):

| Bản | Thắng | Hòa | Thua |
|---|---:|---:|---:|
| V9 `57dca4e` | 1 | 104 | 15 |
| v13.2 `2054139` | 0 | 117 | 3 |
| P2-D1 `722c09f` | 0 | 117 | 3 |
| BT1-1 `7d5374c` | 1 | 118 | 1 |
| L1b `a33484d` | 1 | 117 | 2 |

**Đọc kết quả.**
1. Trên `strat120`, các commit v13.5 dao động ±3 quanh v13.4a-rc, luôn trong nhiễu. Chưa có cải tiến nào trên tập này.
2. Điều này đúng với thiết kế: `722c09f` sửa nhánh `FinalsOrSpecial` (ít bài trong `strat120`), `7d5374c` chỉ đổi slot `w2` trên ≤ 5 worker, `3d0b1a1` không đổi hành vi, `a33484d` trên 4 luồng chỉ đổi nhóm `FinalsOrSpecial`.
3. Khoảng cách với V9 vẫn giữ: v13.5 hiện tại (`a33484d`) hơn V9 `D = +13 > B = 11`.
4. ~~Thời gian max tăng dần 105,27 → 105,59 s, vẫn dưới luật TL + 1 s.~~ *(Sửa lần 1)* Thời gian max vẫn dưới luật TL + 1 s, nhưng phân bố đã đổi hẳn từ `7d5374c`: đây là lỗi tràn deadline thật của `TailFrontier` (§4.4).

### 4.4 Lỗi tràn deadline của `TailFrontier` (từ `7d5374c`)

Đếm lại từ cột `elapsed_sec` trong CSV:

| Bản | Tập (số lượt) | `> 105,2 s` | `> 105,3 s` | p90 | max |
|---|---|---:|---:|---:|---:|
| v13.4a-rc `f0a5e76` | `strat120` (360) | 2 | 0 | 105,08 s | 105,27 s |
| P2-D1 `722c09f` | `strat120` (360) | 1 | 1 | 105,09 s | 105,37 s |
| **BT1-1 `7d5374c`** | `strat120` (360) | **61** | **22** | 105,26 s | 105,45 s |
| L1b `a33484d` | `strat120` (360) | **68** | **27** | 105,27 s | 105,59 s |
| v13.4a-rc `f0a5e76` | `pcs650_arc` (138) | 1 | 0 | 105,10 s | 105,24 s |
| **BT1-1 `7d5374c`** | `pcs650_arc` (138) | **60** | **28** | 105,36 s | 105,62 s |

- Lượt chậm gần như toàn là bài lớn, đúng vùng mà `7d5374c` mở `TailFrontier` ở `w2` (khi `JostleLns` không áp dụng, tức `> 540` mảnh):
  - `strat120`, `7d5374c`: 57/61 lượt `> 105,2 s` có tổng mảnh `n × mảnh/bộ > 540`;
  - `strat120`, `a33484d`: 65/68;
  - `pcs650_arc`, `7d5374c`: 60/60.
- **Gốc trong code** (`sparrow.rs`, đã kiểm trên `a33484d`):
  - `run_tail_frontier_worker` (`:4521`): vòng tối ưu chỉ kiểm `if (iter & 31) == 0 && shared.should_stop()` (`:4572`), nghĩa là 32 vòng nặng mới kiểm deadline một lần. Mỗi vòng gồm global jump, coordinate descent, simplex và bước GLS.
  - Mỗi lần restart gọi `init_smart_in_sheet` → `smart_insert_set_into_layout` (`:4329`). Hàm này:
    - chạy `LayoutState::new` và `recompute_all_losses` (`:4372`) trước lần kiểm deadline đầu tiên (`:4380`);
    - không kiểm deadline trong vòng quét góc × điểm ứng viên;
    - khi hết giờ vẫn chạy lại `recompute_all_losses` (`:4390`) trước khi trả về.
  - Đính chính bản đánh giá: `try_elastic_cavity_evacuate_one` (`:3003`) cũng chỉ kiểm 32 bước/lần. Hàm này có từ trước `7d5374c` và không làm tăng số lượt chậm, nên không phải gốc của lỗi này.
- **Mức độ:**
  - Trên CI (đa giác 4–96 đỉnh), lố khoảng 0,2–0,5 s so với p90 cũ, còn cách mốc cứng 120 s khoảng 14 s.
  - Rủi ro tăng ở đề có đa giác tới 256 đỉnh hoặc máy chấm bị tải, vì một vòng nặng kéo dài hơn.
  - Theo luật, quá 2 phút thì `n = 0`. Nên vá trước khi tăng TL nội bộ.
- **Giả thuyết, chưa kiểm:** trên 12 luồng, `TailFrontier` có slot ở mọi nhóm (`slot < 18..22`). Điều này có thể giải thích việc Stage 2 trả quyền trễ 0,5–0,8 s ở bài M-F 67.690 mảnh ([report_v13_5_p0.md](report_v13_5_p0.md) §5).
- **Cách vá:** kiểm `should_stop()` mỗi vòng ở `:4572`; kiểm deadline trong vòng quét của `smart_insert_set_into_layout`; bỏ `recompute_all_losses` khi thoát vì hết giờ. Chưa sửa, sẽ gộp với bản sửa 1b (§12).

### 4.5 Chín file dao động ở `a33484d` không do Lớp 1b

`n` từng lượt (r0 / r1 / r2):

| File | Mảnh / bộ | `f0a5e76` | `722c09f` | `7d5374c` | `a33484d` |
|---|---:|---|---|---|---|
| `set_000000` | 12 | 32/32/32 | 32/32/32 | 32/32/32 | 32/**31**/32 |
| `set_000175` | 32 | 15/16/16 | 15/15/16 | 16/15/16 | 15/16/15 |
| `set_000229` | 21 | 28/28/28 | 28/28/28 | 29/28/28 | 28/28/29 |
| `set_000387` | 21 | 14/14/14 | 14/14/15 | 14/14/14 | 15/14/14 |
| `set_000439` | 37 | 21/21/21 | 21/21/21 | **22/22/22** | 21/22/22 |
| `set_000564` | 27 | 31/31/30 | 31/30/30 | 30/30/30 | 30/30/31 |
| `set_000584` | 23 | 27/27/26 | 27/27/28 | 27/26/27 | 26/27/27 |
| `set_000823` | 29 | 32/32/32 | 32/32/32 | 32/32/33 | 32/32/33 |
| `set_000989` | 24 | 17/17/17 | 17/17/17 | 17/17/17 | 17/17/**18** |

- Trên 4 luồng, `a33484d` chỉ đổi roster của `FinalsOrSpecial`; không file nào ở đây đổi code chạy so với `7d5374c`.
- `175`, `564`, `584` dao động từ `f0a5e76`; `387` từ `722c09f`.
- `229`, `823` bắt đầu dao động từ `7d5374c`.
- `439` (bài D2) tăng 21 → 22 nhờ `TailFrontier`.
- Chỉ `000` và `989` mới lệch ở `a33484d`, mỗi file 1/3 lượt.
- **Kết luận:** đây là nhiễu nền của chạy song song (D5), cộng với các bài lớn mà `TailFrontier` vừa đẩy sát ngưỡng `n + 1`.

---

## 5. `pcs650_arc` trên CI (46 file, TL 105 s, 3 lượt)

| Bản | Σ `n` từng lượt | Σ trung vị | Util TB | File `≥ 80%` | Dao động | Dòng FAIL | Thời gian max |
|---|---|---:|---:|---:|---:|---:|---:|
| V6 `0f5c308` | 1.286 / 1.281 / 1.281 | 1.282 | — | — | 17 | 0 | 105,0 s |
| `5fc68b0` (V9 chiral, panic `spatial.rs:148`) | 1.140 / 1.055 / 1.078 | 1.075 | — | — | 11 | **20** | 105,6 s |
| v13.4a-rc `f0a5e76` | 1.297 / 1.294 / 1.294 | 1.294 | 81,63% | 36 | 4 | 0 | 105,24 s |
| BT1-1 `7d5374c` | 1.301 / 1.296 / 1.294 | **1.295** | 81,70% | 36 | 7 | 0 | 105,62 s |

| Before → After | `D` | `B` | `k+` / `k-` | Kết quả |
|---|---:|---:|---|---|
| v13.4a-rc → V6 | −12 | 4 | 6 / 16 | **FAIL**: V6 kém có ý nghĩa (p = 0,026) |
| v13.4a-rc → BT1-1 `7d5374c` | +1 | 4 | 3 / 2 | PASS, trong nhiễu |

Chỉ số hình học (`tools/layout_metrics.py`, lượt 1):

| Chỉ số | V6 `0f5c308` (trung vị / TB) | v13.4a-rc (trung vị / TB) |
|---|---|---|
| `arc_hstack_rate` | 0,000 / 0,055 | 0,041 / 0,073 |
| `drop_last25` | 0,116 / 0,130 | 0,124 / 0,129 |
| `bounded_void_r_max` (mm) | 44,2 / 49,0 | 40,8 / 44,0 |

---

## 6. `stress` và lỗi D1 (`stress_36_n1_diagonal_long_beam`)

### 6.1 `stress_36` qua các bản

| Bản | `n` | Điều kiện đo |
|---|---|---|
| V11.3 `f648d8d` | 8 / 8 / 7 | Cục bộ, TL 105 s |
| V12 `d62f1bb`, `7446997`, `0a9ec05` | 8, 8, 8 | Cục bộ, TL 105 s |
| V12 `00b9e83` | 7 | Cục bộ, TL 105 s, 1 lượt |
| V13 `dc43f80` | **4 / 4 / 4** | Cục bộ, TL 105 s (lỗi D1 bắt đầu) |
| v13.2 `2054139` | 4 / 4 / 4 | Cục bộ, TL 105 s |
| v13.4a-rc `f0a5e76` | 4 / 4 / 4 | Cục bộ, TL 105 s |
| P2-D1 `722c09f` | **8** | 4 luồng TL 10 s; 12 luồng TL 10 s và TL 105 s |
| BT1-1 `7d5374c` | **8 / 8 / 8 / 8**; TL 30 s: 8 / 8 | 4 luồng, TL 10 s |
| L1b `a33484d` | 7 / 8 / 7 / 7; TL 30 s: **7 / 7** | 4 luồng, TL 10 s (thụt lùi ổn định, §8) |

### 6.2 Bước kiểm nhanh 52 file `stress` trên CI (3 s/file, mỗi lần push)

| Bản | Run | Σ `n` | `stress_36` |
|---|---|---:|---:|
| v13.4a-rc (`c5aa7f7`, cùng solver `f0a5e76`) | `50138447924` | 1.662 | 4 |
| P2-D1 `722c09f` | `50203580016` | 1.666 | 6 |
| BT1-1 `7d5374c` | `50233531080` | **1.674** | 6 |
| L1b `a33484d` | `50248910545` | 1.669 | 6 |

Ở 3 s, cả `7d5374c` và `a33484d` đều đạt 6. Thụt lùi của 1b chỉ thấy khi có đủ thời gian (TL ≥ 10 s).

### 6.3 A/B cục bộ 72 file `stress` + `adversarial` (4 luồng, TL 10 s)

| So sánh | Hợp lệ | File khác nhau | Ghi chú |
|---|---|---|---|
| `6ff63ee` → `722c09f` | 72/72 | `stress_36` 4 → 8, `stress_16` +1, `adv_09` +1 | `adv_02` 11.565 ↔ 3.996 trên **cả hai** bản: Stage 1 không tất định |
| `7d5374c` → `a33484d` | 72/72 | `stress_36` 8 → 7, `stress_16` 19 → 20, `stress_28` 19 → 18 | Chạy lại 3 lượt: `stress_16`, `stress_28` là nhiễu; `stress_36` thụt thật |

---

## 7. Thay đổi của v13.5 theo commit

| Commit | Mã việc | Thay đổi | Kết quả đo |
|---|---|---|---|
| `155e160` | P1-C1, M-E, P1-V | `--dir`: từ chối thư mục ra trùng thư mục vào, xóa file ra cũ, timeout tiến trình con. `tools/layout_metrics.py` (S0–S4, S6). `render_svg.py` đúng tỷ lệ, vạch `used_max_x`. CI: bước `--dir`, input `solver_ref`, tập `pcs650_arc`. | 10/10 test bin; `layout_metrics.py` khớp số độc lập trên 1.000 nghiệm (§3 báo cáo P0) |
| `6ff63ee` | P1 | `layout_metrics.py` vào job `aggregate-report` (cài `shapely`); baseline `strat120` 3 lượt cho V9 / v13.2 / v13.4 | Run `50181682168` in mục "Layout geometry", 36 file mảnh cong |
| `722c09f` | P2-D1 | `FinalsOrSpecial` không vùng lỗi, không lattice: chỉ `w % 5 ∈ {1, 4}` sang bandit (≥ 6 worker); giữ `w0` cho V12 (≤ 5 worker). Trace theo worker. | `stress_36` 4 → 8; `strat120` `D = −3`, `B = 3` (PASS) |
| `7d5374c` | BT1 bước 1 | Bỏ nhánh `w2 = LatticeSeed` lặp lại; `w2` rơi xuống `TailFrontier` | `strat120` `D = +3`, `B = 4`; `pcs650_arc` `D = +1`, `B = 4`; `709` 27 → 28 cục bộ |
| `3d0b1a1` | Lớp 1a | `plan_stage2_roster` là nơi duy nhất chia slot Stage 2; router nhận `group` / `has_defects`; trace `roster`; test snapshot 140 tổ hợp | Không đổi hành vi (snapshot khớp); 117 test pass |
| `a33484d` | Lớp 1b | Bandit không lấy slot `Compress`, `LatticeSeed` đầu, `StripShrink` đầu (khi không lattice); bỏ `reserved_compress`; 1 worker chạy V12 ở epoch 0; test bất biến | `strat120` `D = −1`, `B = 3` (PASS); `stress_36` 8 → 7 (4 luồng) |

Code thay đổi từ `f0a5e76` tới `a33484d` (solver, tools, CI): 8 file, +888 / −90 dòng. Toàn bộ `fabric-nest/src/` có 47.351 dòng Rust; riêng `solver/` khoảng 36.900 dòng.

**Cấu trúc 2 engine song song ở Stage 2** *(sửa lần 2)*. Đây là lý do việc chia slot tĩnh liên tục va chạm (D1, Lớp 1b):

| Phần | File chính (số dòng) | Vai trò |
|---|---|---|
| Stage 1 (dùng chung) | `lattice.rs` (6.541), `strip_pack.rs` (2.954), `strip_pack_v9.rs` (2.314) | Lưới 32 biến thể, xếp dải; sinh hạt giống cho Stage 2 |
| Stage 2, engine V12 | `sparrow.rs` (5.864) | 8 loại worker (`StripShrink`, `LatticeSeed`, `JostleLns`, `TailFrontier`, `Compress`, …), loss GLS trên `LayoutState` |
| Stage 2, engine V13 | `router.rs` (872), `sparrow_ng.rs` (1.699), `cde/` (3.896) | Bandit với các tay SparrowNG / PeriodicCylinder / SeamTailExcavate, chạy trên Exact-CDE riêng |

- Hai engine chạy cùng lúc trong một level. `plan_stage2_roster` chia worker cho hai bên theo nhóm bài (`SetGroup`) và số luồng.
- Hai engine dùng hai bộ dựng trạng thái và hai cơ chế đếm khác nhau (bandit không đếm `shared.evals`).
- Mỗi luật chia slot tĩnh chỉ đúng cho một phần các bài: D1 xuất hiện khi V13 lấy hết slot; `stress_36` tụt khi Lớp 1b trả một slot về `Compress` của V12.

---

## 8. Chia slot Stage 2 (Lớp 1) và vấn đề đang chờ quyết định

Roster 4 luồng (CI), `base_n = 20`, `prev_len = 0,9 L`. Chữ cái: `B` bandit V13, `S` StripShrink, `L` LatticeSeed, `J` JostleLns, `C` Compress, `T` TailFrontier.

| Nhóm | Lattice | `f0a5e76` / `722c09f` | `7d5374c` / `3d0b1a1` | `a33484d` |
|---|---|---|---|---|
| 5 nhóm thường | không | `SBJC` | `SBJC` | `SBJC` |
| 5 nhóm thường | có | `LBJC` (riêng `CrystalBand` epoch 0: `LSJC`) | như trái | như trái |
| `FinalsOrSpecial`, không vùng lỗi | không | `BBBB` (`f0a5e76`) → `SBBB` (`722c09f`) | `SBBB` | **`SBBC`** |
| `FinalsOrSpecial`, không vùng lỗi | có | `LBBB` | `LBBB` | **`LBBC`** |
| `FinalsOrSpecial`, có vùng lỗi | không | `BBBB` | `BBBB` | `BBBB` |

Khi `w2` không chạy `JostleLns` hay `PeriodicBlock` (ví dụ bài > 540 mảnh, không phải `CrystalBand`), `w2` là `LatticeSeed` lặp lại ở `f0a5e76` / `722c09f`, rồi đổi thành `TailFrontier` từ `7d5374c`.

**Vấn đề của 1b:**
- `stress_36` thuộc `FinalsOrSpecial`, không lattice.
- Ở `7d5374c`, mức `n = 8` được giải sau 1,44 s, nhờ 3 worker bandit.
- Ở `a33484d`, `w3` là `Compress`. Thanh chéo dài gần bằng tấm nên `Compress` chỉ rút 5.998 → 5.994 mm, không worker nào giải được `n = 8` trong 9,4 s.
- Bất biến "luôn giữ `Compress` khi `base_n ≥ 4`" của lộ trình 4 lớp mâu thuẫn với bài D1.

**Ba hướng:**
1. Bỏ bảo vệ `Compress` cho riêng `FinalsOrSpecial` (khuyên dùng; nhóm này về `SBBB` / `LBBB`, 5 nhóm khác giữ bất biến).
2. Chỉ bảo vệ `Compress` khi layout còn rút ngắn được (luật mới, cần A/B riêng).
3. Giữ `a33484d`, chấp nhận `stress_36` = 7.

Ở 8 / 12 / 20 luồng, 1b đổi thêm một số slot (bảng §7f của báo cáo P0). CI chỉ có 4 luồng nên chưa đo được các thay đổi này.

---

## 9. Chất lượng code và test

| Hạng mục | Tình trạng |
|---|---|
| Test | 118 test chạy, 2 `ignored`, tất cả pass khi chạy tuần tự (`--test-threads=1`). |
| Test nhạy tải (có từ trước v13.5) | `parses_all_1000_train_files_under_2_seconds`, `stage1_soft_cap_respects_time_limit...`, `achieves_over_90_percent_utilization...`, `solve_lattice_bands_set_000020...` có thể fail khi chạy song song dưới tải; pass khi chạy tuần tự. |
| Golden | `classic_variants_match_v9_golden` (biến thể 0..21) giữ trùng bit. |
| Test mới v13.5 | `dir_mode_creates_missing_output_dir`, `dir_mode_timed_out_child_fails_with_empty_fallback`, `stage2_roster_matches_snapshot`, `stage2_roster_keeps_core_v12_slots`. |
| Hợp lệ | Mọi lượt CI đo trong báo cáo này: 0 dòng FAIL. Mọi A/B cục bộ: 72/72 hợp lệ. |
| Thời gian | Max trên CI: 105,59 s (`strat120`, `a33484d`); 105,62 s (`pcs650_arc`, `7d5374c`). Dưới luật TL + 1 s, nhưng số lượt `> 105,2 s` tăng mạnh từ `7d5374c` (lỗi `TailFrontier`, §4.4). |
| `cargo fmt` | Repo chưa sạch `fmt` từ trước (ví dụ `cde/layout.rs`); v13.5 không chạy `fmt` toàn bộ để tránh diff lớn. |
| Bài lớn (M-F) | 67.690 mảnh: tổng 104,9–105,7 s; verify khoảng 1,1 µs/mảnh. Chưa đo 100k mảnh và trên CI. |

---

## 10. Đối chiếu mục tiêu plan v13.5 (§0)

| Chỉ số | v13.4a-rc | Mục tiêu sau P2 | Mục tiêu sau P4 | Hiện tại (v13.5) |
|---|---:|---:|---:|---|
| Tổng `n` full 1.000 | 18.759 | ≥ 18.800 | ≥ 18.880 | **Chưa đo.** `strat120` ngang v13.4a-rc. |
| File `< 80%` | 403 | ≤ 385 | ≤ 350 | Chưa đo full. `strat120`: 39 file `< 80%` (bằng v13.4a-rc). |
| `stress_36` | 4 | ≥ 8 | ≥ 8 | **Đạt 8** ở `722c09f` / `7d5374c` (4 luồng cục bộ); 7 ở `a33484d`. CI 3 s: 6. |
| Thua V13_CI vượt nhiễu | chưa đo | 0 | 0 | Chưa đo full. |
| `drop_last25` TB | 6,3 điểm | ≤ 5,0 | ≤ 3,5 | Chưa đo lại (cần full). |
| File có khe mép ≥ 30 mm | 35 | ≤ 15 | ≤ 10 | Chưa đo lại; P2-S3 chưa làm. |
| Lệch `n` giữa 2 lượt cùng seed | khoảng 2,5% | đo | 0 | `strat120`: 3–16 / 120 file dao động giữa 3 lượt (2,5–13%); Lớp 3 chưa làm. |
| *(Thêm, sửa lần 1)* `holdout` tổng `n` / file `≥ 80%` | 2.125 / 47 | không có trong plan | không có trong plan | Chưa đo v13.5. Đề xuất đưa `holdout` (nhất là `low_n_many_types`) vào cổng đo của mọi bản sửa thuật toán lớn. |
| *(Thêm)* Số lượt `> 105,2 s` | 2 / 360 (`strat120`) | không có trong plan | không có trong plan | **68 / 360** (`a33484d`): lỗi §4.4 |
| *(Thêm)* Thời gian TB (tie-break) | 105,04 s | không có trong plan | không có trong plan | Không đổi. `--early-stop` chưa đo. |

**Về mốc 18.880 (sửa lần 1).**
- Oracle là `max(V7, V9, V10)` lấy từng file, nên gộp nhiễu dương ±1 khi lấy max qua 3 bản. *(Đính chính §27: 18.781 và 18.701 là hai commit V9 khác nhau, cùng chạy trên GitHub CI; không phải chênh lệch phần cứng.)*
- Chưa đo trên cùng code `f0a5e76` thì 4 vCPU thua 20 luồng bao nhiêu bộ. M-D (12 luồng, 18 file) cho thấy 4/7 file D2 tăng 1 bộ.
- Vì vậy, dùng 18.880 trên CI 4 vCPU làm điều kiện "đột phá" có thể đặt kỳ vọng quá cao. Nên tách mục tiêu cho CI 4 vCPU khỏi mục tiêu cho máy thi 20 luồng sau khi đo được độ chênh phần cứng.
- `7d5374c` chỉ đổi nhánh ≤ 5 worker, nên **không có tác dụng trên máy thi 20 luồng**. Ngược lại, `a33484d` đổi roster ở 12 / 20 luồng nhưng chưa đo lượt nào ở các mức đó.

---

## 11. Khuyết điểm còn mở

| Mã | Mô tả | Trạng thái |
|---|---|---|
| D2 / S6 | Hạt giống `n+1` dài hơn tấm 0,06–3% nhưng Stage 2 không nén được (`926`: +3,7 mm; `792`: +14,3 mm) | BT1 bước 1 xong; bước 2 (nới ngưỡng 650 cho `build_excavated_frontier_seed`, nâng `excavate.rs`) chưa làm |
| D3 | Thua kho V9 audit 22 bộ | Kho V9 audit là `3f0deb9` trên cùng GitHub CI (§27), nên chênh lệch là do thuật toán, không do phần cứng |
| D5 | Đua song song ở Stage 2: worker khóa trước thắng | Lớp 3 chưa làm |
| S0 | Mảnh cong `H_stack` trong extended `22..31` | P2-S0 chưa làm |
| S3a / S3b | Dải trần mảnh cong; khe mép khớp `W` | Chưa làm |
| S5 | Khuôn lặp | Chưa làm |
| Ngân sách Stage 1 | `stage1_soft_cap` (22%) chỉ cắt probe 1A / 1B / 1D, không giới hạn `1C + 1E` | Lớp 2 chưa làm |
| `adv_02` | Stage 1 không tất định (11.565 ↔ 3.996) | Chưa sửa |
| Nguồn kho `V9_audit` | Chưa xác nhận commit sinh ra | Chưa làm |
| P1-V | Ảnh SVG mới chưa soi bằng mắt | Chưa làm |
| **Deadline `TailFrontier`** *(sửa lần 1)* | Kiểm `should_stop()` 32 vòng/lần; `smart_insert_set_into_layout` không kiểm deadline trong vòng quét (§4.4) | **Đã sửa (`78de7d2`, §14).** Còn 1 lượt `pcs650_arc` 105,68 s (`set_000169`, lặp lại 2 lượt kia ở 105,06 / 105,04 s) |
| **D4 `low_n_many_types`** *(sửa lần 1)* | `holdout`: 1/30 file `≥ 80%`, util TB 72,70% (§3.1) | Chưa có việc nào trong v13.5 nhắm vào nhóm này |
| Bài ngoài dải `train/` *(sửa lần 1)* | Đề chấm có thể có tới 30 loại, 256 đỉnh, hình tròn. Repo chỉ có `stress` / `adversarial` (72 file tổng hợp) cho dải này. | Chưa có tập đo lớn cho dải này |
| Lõi tối ưu bị kẹt *(sửa lần 1)* | `926`: hạt giống `n+1` dư 3,7 mm, chạy 80–91 s ở 180–300 nghìn lượt/s vẫn không nén được. Chưa phân tích vì sao local search kẹt (thiếu bước dịch cụm / xoay lớn, hay bước lưới của `loss.rs` / coordinate descent). | Chưa điều tra |
| Tie-break thời gian *(sửa lần 1)* | Mọi file chạy khoảng 105 s, kể cả file đã bế tắc từ sớm. Nếu tổng `WA` bằng đội khác thì thua về thời gian. | `--early-stop` có sẵn, chưa đo |
| Chia slot tĩnh *(sửa lần 1)* | Bảng luật tĩnh theo nhóm không bao được mọi bài (1b tụt `stress_36`). Hướng gốc: worker như `Compress` tự nhường CPU khi không rút thêm được chiều dài sau vài giây. | Ghi nhận; chưa làm |
| Vệ sinh project *(sửa lần 1; sửa lần 4: exe)* | `fabric-nest/target/release/fabric-nest.exe` được track **có chủ đích** từ `a4fc5b1` (`.gitignore:5`, `CONTRIBUTING.md:67`); lỗi thật là build cục bộ ghi đè file này, nên build thử nghiệm phải dùng `CARGO_TARGET_DIR` riêng (plan v13.6 A4). 4 test nhạy tải fail khi chạy song song mặc định (CI dùng `--test-threads=2`). Các thư mục `analysis_v13_2/`, `analysis_v13_4_svg/`, `best_layouts_svg/` và một số tài liệu cũ (`docs/plan_v13_3.md`, `docs/report_v13_3*.md`, …) chưa track; ba thư mục trên đã vào `.gitignore` ở plan v13.6 A4 (`out_*`, `ab_in` đã ignore từ trước). | A4 xong phần `.gitignore` và `CONTRIBUTING.md`; tài liệu cũ chưa xử lý |

---

## 12. Bước tiếp theo

*(Sửa lần 1: đổi thứ tự theo bản đánh giá độc lập. Lộ trình 4 lớp cũ để Lớp 2 / Lớp 3 trước các việc sinh điểm; bản đánh giá đề xuất rút gọn hai lớp này.)*

1. **Một commit gọn, chặn hai lỗi:**
   - sửa Lớp 1b theo hướng 1 (bỏ bảo vệ `Compress` cho riêng `FinalsOrSpecial`, để `stress_36` về 8);
   - vá deadline `TailFrontier` (§4.4), để số lượt `> 105,2 s` về mức của `f0a5e76`.

   Cổng: `strat120` × 3 và `pcs650_arc` × 3 (`stat_gate` cùng đếm lượt chậm), `stress_36` cục bộ 4 luồng.
2. **Rút gọn Lớp 2:**
   - Trace đã in mốc từng stage (`[trace] reach STAGE …`). Chỉ cần thêm 1 dòng tóm tắt thời gian `1C / 1E / 1A / 1B / 1D / S2` nếu thiếu.
   - Chưa viết lại `Stage1Budget`.
3. **Hoãn Lớp 3 (chọn nghiệm tất định)**, trừ khi nhiễu chặn việc đọc A/B.
4. **Đi thẳng vào việc sinh điểm** có tác dụng ở cả 4 và 20 luồng; mỗi việc 1 commit + `stat_gate` 3 lượt:
   - BT1 bước 2 (nới ngưỡng 650 của `build_excavated_frontier_seed`, nâng `excavate.rs`);
   - P2-S0;
   - P2-S3b / S3a;
   - P2-S5.
5. **Đưa `holdout` vào cổng đo** của mọi bản sửa thuật toán lớn. Theo dõi riêng `low_n_many_types` và các bài có mảnh tròn.
6. **Đo `--early-stop`** cho tie-break thời gian: tổng `n` có đổi không, và tiết kiệm bao nhiêu giây.
7. **Full 1.000 file + `holdout` + `stress` trên CI.** Chỉ chạy máy 20 luồng khi full CI có **cải thiện đột phá** (theo §8 mục 3 của báo cáo P0). Mốc "đột phá" cần tính tới độ chênh phần cứng (§10).

   *Đề xuất ngưỡng số (sửa lần 3; chờ người dùng chốt, vì §8 mục 3 của báo cáo P0 là quyết định của người dùng):*
   - `strat120` × 3 lượt: `stat_gate` PASS với `D > B` so với baseline 3 lượt đã có;
   - **1 lượt full** 1.000 file trên CI đạt **`≥ +50` bộ** so với 18.759, tức **`≥ 18.809`** (vùng chắc chắn vượt nhiễu, xem cơ sở bên dưới);
   - `holdout` không âm;
   - không file nào vượt 2 phút.

   Không dùng `stat_gate` trên full: mốc `f0a5e76` mới có 1 lượt full (`49957745936`). Muốn có `stat_gate` full phải chạy thêm 5 lượt (2 cho mốc, 3 cho bản mới). Ngưỡng `+30` (18.789) chỉ dùng được nếu chấp nhận chạy đủ 3 lượt full mỗi bên.

   Cơ sở của con số 30:
   - Trên `strat120`, `B` từ 3 đến 11 (§4.3).
   - Nhân với `√(1.000 / 120) ≈ 2,9`, ngưỡng nhiễu ước cho full là khoảng 9–32 bộ.
   - Vì vậy `+30` nằm ở mép trên của nhiễu, còn `+50` (18.809) vượt chắc chắn.
   - Cách nhân này là ước lượng: nhiễu thật của full chỉ biết khi chạy 3 lượt full.

**Quyết định của người dùng** *(sửa lần 3; người dùng đã chốt 2026-12-18)*:

| # | Câu hỏi | Quyết định |
|---|---|---|
| a | Sửa Lớp 1b theo hướng 1 (bỏ bảo vệ `Compress` cho riêng `FinalsOrSpecial`), gộp chung commit với bản vá deadline `TailFrontier`? | **Đồng ý** (§8, §4.4) |
| b | Ngưỡng mở khóa chạy máy 20 luồng: `+30` (cần 3 lượt full mỗi bên) hay `+50` (1 lượt full + `strat120` × 3)? | **`+50`**: `strat120` × 3 `D > B` và 1 lượt full `≥ 18.809`, `holdout` không âm, không file nào quá 2 phút |

---

## 14. Kết quả plan v13.6 Phase A (`06faa12`) *(sửa lần 5)*

Commit: `78de7d2` (A1 + A2: vá deadline `TailFrontier`, bỏ bảo vệ `Compress` cho `FinalsOrSpecial`), `faf1209` (A3: CI báo lượt chậm, bước `stress_36` TL 10 s, input `early_stop`), `06faa12` (A4). Đo trên CI, so với `7d5374c`.

| Cổng (plan v13.6 §A1+A2) | Ngưỡng | `7d5374c` | `06faa12` | Đạt |
|---|---|---|---|---|
| `strat120` × 3: `stat_gate` | PASS | — | **PASS**, `D = −2`, `B = 3`, `k+ / k− = 0 / 2` | Có |
| `strat120`: lượt `> 105,2 s` | `≤ 5/360` | 61/360 | **1/360** (`set_000731`, 105,22 s) | Có |
| `strat120`: max thời gian | `≤ 105,45 s` | 105,45 s | **105,22 s** | Có |
| `pcs650_arc` × 3: lượt `> 105,2 s` | `≤ 3/138` | 60/138 | **1/138** | Có |
| `pcs650_arc`: `stat_gate` | không âm | — | PASS, `D = +1`, `B = 7` (1 file cờ thua: `set_000926` 33 → 32) | Có |
| VALID | 100% | 360 + 138 | 360/360 + 138/138 | Có |

- Tổng `strat120` 3 lượt: 2.507 / 2.511 / 2.505 (`7d5374c`: 2.510 / 2.507 / 2.510). Tổng `pcs650_arc`: 1.297 / 1.297 / 1.294 (`7d5374c`: 1.301 / 1.296 / 1.294).
- Dòng "Time overrun" mới trong báo cáo aggregate: `strat120` p90 105,09 s, `>TL+0,5 s` = 0/120 cả 3 lượt; `pcs650_arc` 1 lượt có `1/46 >TL+0,5 s` (cảnh báo).
- **Lượt chậm còn lại:** `set_000169` (`pcs650_arc`) 105,68 s ở 1 lượt; 2 lượt kia 105,06 / 105,04 s; `7d5374c` 105,35 / 105,10 / 105,18 s. Vẫn dưới 120 s của đề, nhưng chưa rõ do runner hay còn một đường thiếu kiểm deadline.
- **`stress_36` trên CI chưa về 8:** bước TL 10 s báo `n = 7` (cảnh báo `< 8`); `stress` 3 s cho `n = 5` (`a33484d`: 6, `7d5374c`: 6). Cục bộ 4 luồng TL 10 s vẫn 8 / 8 / 8. Runner 4 vCPU chậm hơn máy cục bộ; chưa có mốc TL 10 s CI của bản cũ để so. Tổng 52 file `stress` 3 s: 1.663 (`a33484d`: 1.669, `7d5374c`: 1.674, `f0a5e76`: 1.662).

Kết luận: cổng Phase A đạt. Hai điểm mở: lượt 105,68 s của `set_000169` và `stress_36` trên CI.

---

## 15. Kết quả plan v13.6 Phase B (`ef16d1d` … `b69a37f`) *(sửa lần 6)*

Commit: `ef16d1d` (B1: `winner=` và `evals_v13/s` trong dòng `[trace] level`), `18e1eba` (B2: dòng `[trace] stage1_timing`), `effdfaa` (B3: `tools/gen_exam_edge_suite.py`, `exam_edge_tests/`, `--select exam_edge`, input CI `trace`), `b69a37f` (B1 sửa: gắn nhãn level thắng ngay từ hạt giống, in `group=`). Chỉ thêm trace và bộ đề; không đổi tìm kiếm. `cargo test --release -- --test-threads=2`: 118 pass.

Đo trên CI (4 vCPU, TL 105 s, `strat120`, run có trace `50368237402`). Plan ghi B1 đo cục bộ TL 30 s; đo trên CI ở TL 105 s thay thế, sát điều kiện thi hơn.

**Kết quả không đổi do trace:** 4 lượt `strat120` (`effdfaa` × 2, `b69a37f` × 2) có tổng 2.508 / 2.509 / 2.509 / 2.508 (`06faa12`: 2.505–2.511), 480/480 VALID, max 105,23 s, `>TL+0,5 s` = 0. `stress_36` (TL 10 s) vẫn `n = 7`; `stress` 3 s: 1.668.

### 15.1 Ai thắng level ở Stage 2 (B1)

225 level trên 120 file, giải được 28.

| Worker | BalancedHetero | CrystalBand | GiantMacroLowN | UltraDense650 | Tổng | Tỷ lệ |
|---|---:|---:|---:|---:|---:|---:|
| `Seed:Direct` (hạt giống vừa tấm, trước khi chạy worker) | 2 | 1 | 0 | 10 | 13 | 46,4% |
| `LatticeSeed` | 3 | 1 | 5 | 0 | 9 | 32,1% |
| `Compress` | 0 | 1 | 1 | 0 | 2 | 7,1% |
| `TailFrontier` | 0 | 0 | 0 | 2 | 2 | 7,1% |
| `JostleLns` | 1 | 0 | 0 | 0 | 1 | 3,6% |
| `StripShrink` | 0 | 1 | 0 | 0 | 1 | 3,6% |
| `V13Bandit` | 0 | 0 | 0 | 0 | 0 | 0% |

| Nhóm | Level | Giải được | Giây Stage 2 | Trung vị `evals/s` V12 | Trung vị `evals_v13/s` | Level có bandit chạy |
|---|---:|---:|---:|---:|---:|---:|
| BalancedHetero | 65 | 6 | 3.119 | 81.773 | 99.593 | 63 |
| CrystalBand | 39 | 4 | 1.193 | 87.615 | 88.769 | 22 |
| DeepConcave | 6 | 0 | 504 | 78.001 | 98.752 | 6 |
| GiantMacroLowN | 45 | 6 | 2.024 | 76.399 | 103.200 | 44 |
| UltraDense650 | 70 | 12 | 3.193 | 85.402 | 92.372 | 60 |

Nhận xét:
- 22/28 level thắng nhờ hạt giống (`Seed:Direct` + `LatticeSeed`). Worker tìm kiếm cục bộ chỉ thắng 6 level.
- Bandit V13 chạy ở 195/225 level, khoảng 90–100 nghìn `eval_rot`/s, nhưng **không thắng level nào** trên 4 vCPU. `evals_v13/s` đếm `eval_rot`, không so 1:1 với `evals/s` của V12.
- Số liệu này là đầu vào cho C0 (vì sao nén kẹt) và cho việc xét lại số slot bandit (Pha E). Chưa đổi gì.

### 15.2 Thời gian Stage 1 trên 4 vCPU (B2)

| Đoạn | Trung vị (s) | P90 (s) | Max (s) |
|---|---:|---:|---:|
| pre | 0,19 | 0,29 | 0,42 |
| 1C | 14,36 | 16,19 | 17,07 |
| 1E | 0,00 | 5,43 | 5,54 |
| 1A | 1,45 | 2,06 | 2,41 |
| 1A-pro | 0,00 | 2,79 | 2,92 |
| 1B | 1,42 | 2,21 | 2,47 |
| 1D | 0,81 | 3,21 | 3,23 |
| S2 | 84,56 | 88,82 | 93,25 |
| final | 0,02 | 0,04 | 0,06 |

- Stage 1 dùng khoảng 18–20 s (trung vị), trong đó 1C chiếm khoảng 14 s. `stage1_soft_cap` (22%) đang giữ 1A / 1B / 1D ở mức 1–3 s.
- Không đoạn nào ăn quá nửa thời gian; E3 (viết lại ngân sách Stage 1) chưa cần, trừ khi C cho thấy Stage 2 thiếu giờ.

### 15.3 Bộ `exam_edge` (B3)

40 file, tấm `6000 × 1500`, `g = 1`; run `50358645935`, TL 105 s: **40/40 VALID, max 105,17 s, 0 lượt `> 106 s`** (đạt nghiệm thu). Mốc:

| Nhóm | Nội dung | Tổng `n` | Util TB | `n` thấp nhất | RAM max |
|---|---|---:|---:|---:|---:|
| A | 20–30 loại, 30–40 mảnh/bộ, lõm | 88 | 75,83% | 7 | 241 MB |
| B | 128–256 đỉnh | 22 | 58,02% | 1 | 224 MB |
| C | lõm + tròn `r = 5–180` | 90 | 74,07% | 5 | 191 MB |
| D | L / U / C, chữ thập, dải 1:15 | 30 | 56,65% | 1 | 105 MB |

Util của nhóm B và D thấp một phần do hình sinh ngẫu nhiên (bộ lớn, khó lồng), nên chỉ dùng làm mốc so giữa các bản, không so với `train/`.

---

## 16. Kết quả plan v13.6 C0: vì sao nén bị kẹt *(sửa lần 7)*

**Cách đo:**
- 5 file `926`, `792`, `709`, `547`, `119`; chạy cục bộ, 4 luồng, TL 30 s, `FABRIC_NEST_TRACE=1`. Log ở `bench/v13_6_c0/`.
- Trace mới, chỉ in khi bật trace:
  - Dòng `level` thêm `min_loss` (loss nhỏ nhất của worker V12 trên tấm), cùng số mảnh còn va chạm, x nhỏ nhất của chúng và worker đạt mức đó.
  - Dòng `excavate stall` in sau mỗi pha của `excavate_seams_and_tail_for_n`. Đây là arm `V13Bandit:SeamTailExcavate`, và là nơi duy nhất gọi hàm này. Các mốc:
    - `p0`: sau khi giải phóng và đặt lại mảnh;
    - `p1`: sau khi tối ưu vùng giải phóng;
    - `p2`: sau khi mở băng toàn bộ.

### 16.1 Số liệu

| File | Level | `min_loss` V12 (mảnh va chạm, x từ) | Excavate `p1`: va chạm / đóng băng lấn biên / loss | Excavate `p2`: va chạm |
|---|---:|---|---|---:|
| `926` | 33 | 666,9 (40, x ≥ 2677) `Compress` | 243–316 / 127–186 / 6.213–7.775 | 295 |
| `792` | 31 | 75,0 (97, x ≥ 0) `Compress` | 193 / 115 / 6.173 | 631 |
| `709` | 28 | 5.137,7 (73) `Compress` | **172 / 172 / 0,349**; lần 2: 309 / 178 / 9.324 | 456 |
| `547` | 27 | 2.650,1 (70, x ≥ 4147) `Compress` | 214 / 112 / 4.228 | 613 |
| `119` | 16 | 48,3 (10, x ≥ 5233) `Compress` | 122 / 67 / 15.673 | 188 |

- Không file nào thêm được bộ. Kết quả TL 30 s bằng hoặc thấp hơn CI TL 105 s.
- Một lượt chạy `119` đầu tiên kéo dài 3 giờ đồng hồ (log ghi `S2 = 10.801 s`). Lượt đó bị loại khỏi bảng. Stage 1 của lượt đó bình thường, nên khả năng cao là máy ngủ giữa chừng.

### 16.2 Kết luận

1. **Chặn chính: mảnh đóng băng lấn biên rất nhỏ làm phase 1 không bao giờ được chấp nhận.**
   - Trong seed (đã verify đúng), 67–186 mảnh nằm sát mép tấm, lấn `sheet_margin = 1e-4` khoảng 0,002 mm. Tổng loss biên chỉ 0,08–0,35, mỗi mảnh tối đa 0,0054.
   - `optimize_cde_strip` chỉ coi là thành công khi `total_raw == 0.0` và `is_strictly_feasible()` (`sparrow_ng.rs:354`). Mảnh đóng băng thì không được di chuyển, nên phase 1 không bao giờ thắng.
   - Bằng chứng: `709` lần 1 có `p1` với `frozen_pair = 0`. Mọi va chạm cặp đã được gỡ; phần loss còn lại 0,349 hoàn toàn đến từ 172 mảnh đóng băng lấn biên. Lời giải `n = 28` (hiện 27) đã bị loại oan.
   - Điều này khớp với B1: `V13Bandit` 0/28 level thắng, dù chạy ở 195/225 level.
2. **Mở băng các mảnh lấn biên thì tệ hơn.** Thử trên `709` và `547`, mỗi file 2 seed (`bench/v13_6_c0/*_unfreeze_edge.log`):
   - 170+ mảnh rải khắp mép tấm bị đem ra tối ưu lại; `free_density` tăng từ 0,18–0,30 lên 0,42–0,60.
   - Loss `p1` tăng lên 23.877–40.836.
   - Vì vậy không chọn cách này.
3. **Phase 2 (mở băng toàn bộ) phá lõi.**
   - Số mảnh va chạm tăng 1,2–3,3 lần so với `p1`, chủ yếu là cặp mảnh đóng băng va nhau (`frozen_pair` 122–565).
   - Không có lần nào phase 2 gần thành công.
4. **`cap_budget` không phải chặn đầu tiên.**
   - Trên các file 650+ mảnh, số mảnh giải phóng luôn chạm trần (88/88; ít hơn khi bộ mới đã chiếm phần lớn trần).
   - Nhưng `709` vẫn gỡ hết va chạm cặp với trần 88. Nới `cap_budget` hay đổi `tail_span` trước khi sửa chặn 1 thì không đo được tác dụng.
5. **Worker V12:**
   - Tiến gần nhất là `Compress`. `792` đạt loss 75 với 97 mảnh; `119` đạt loss 48 với 10 mảnh, tất cả ở đuôi (x ≥ 5233).
   - Các file `926`, `709`, `547` còn xa (loss 667–5.138).
   - `TailFrontier` chỉ dẫn đầu ở 1 lượt (`547`, lần đo đầu).

### 16.3 Tham số cho C1b (thay cho giả thuyết cũ ở plan §4 C0)

- **C1b-1 (ưu tiên):** trong `optimize_cde_strip`, không tính loss biên của mảnh đóng băng nhỏ hơn một ngưỡng (ví dụ `≤ 0,01` mỗi mảnh) vào điều kiện thành công. Để `export_verified_solution`, verifier chính xác f64, quyết định.
   - Cách khác: đẩy mảnh seed vào trong một đoạn bằng độ lấn ngay khi chuyển sang CDE (`instances_to_cde`). Nhưng đoạn đẩy (~0,002 mm) lớn hơn khoảng dư khe hở giữa `STAGE1_SAFE_GAP` và `STAGE2_SAFE_GAP` (0,0005 mm), nên dễ sinh va chạm cặp mới.
- **C1b-2:** bỏ phase 2 của `excavate` hoặc thu ngắn nó, dồn thời gian cho thêm vòng `p1` với seed khác.
- **Hoãn:** nới `cap_budget`, đổi `tail_span` hay `x_c`. Chỉ làm lại sau khi đo C1b-1.
- **Rủi ro cần kiểm khi sửa:** `optimize_cde_strip` có 11 chỗ gọi. Chỗ nào truyền `frozen_mask` cũng có thể bị cùng chặn này. Ngưỡng mới phải giữ `verify_solution` là cổng cuối.

---

## 17. Kết quả plan v13.6 C1b-1 (`b48a450`) *(sửa lần 8)*

Sửa: trong `optimize_cde_strip` (`sparrow_ng.rs`), phần lấn biên rất nhỏ (loss ≤ 0,01 mỗi mảnh) của mảnh đóng băng không chặn điều kiện thành công nữa. `export_verified_solution` vẫn kẹp phần lấn và chạy `verify_solution` (f64) làm cổng cuối. Có 1 unit test mới; test này fail trên code cũ và pass với bản sửa.

Đo trên CI, so với `06faa12` (`bench/v13_6_a/`). Từ `06faa12` tới `7b7f29f` solver chỉ thêm trace, nên mốc so được.

| Cổng (plan v13.6 §C1) | Ngưỡng | `06faa12` | `b48a450` | Đạt |
|---|---|---|---|---|
| `pcs650_arc` × 3: `stat_gate` | `D > B` | — | PASS, `D = +2`, `B = 3`, `k+ / k− = 2 / 0` | **Không** |
| `strat120` × 3: `stat_gate` | không âm | — | PASS, `D = +1`, `B = 6`, `k+ / k− = 2 / 1` | Có |
| `strat120`: lượt `> 105,2 s` | `≤ 5/360` | 1/360 | **0/360** (max 105,18 s) | Có |
| `pcs650_arc`: lượt `> 105,2 s` | `≤ 3/138` | 1/138 | **0/138** (max 105,15 s) | Có |
| VALID | 100% | 360 + 138 | 360/360 + 138/138 | Có |
| `drop_last25` | giảm | — | chưa đo (CI không bật trace) | — |

- Tổng `strat120` 3 lượt: 2.511 / 2.508 / 2.508 (`06faa12`: 2.507 / 2.511 / 2.505). Tổng `pcs650_arc`: 1.296 / 1.298 / 1.297 (`06faa12`: 1.297 / 1.297 / 1.294).
- File đổi trung vị: `strat120` `set_000175` 15 → 16, `set_000584` 26 → 27, `set_000439` 22 → 21; `pcs650_arc` `set_000719` 26 → 27, `set_000797` 31 → 32. Mức này nằm trong nhiễu.
- `stress` 3 s: 52/52 VALID, Σ `n` = 1.665, `stress_36` = 6. Bước `stress_36` TL 10 s: `n = 7` (vẫn cảnh báo `< 8`, như `06faa12`).
- Cục bộ (5 file C0, TL 30 s, 4 luồng): `n` giữ nguyên 32 / 30 / 27 / 26 / 15. Phase 1 vẫn còn va chạm thật giữa các mảnh được giải phóng (loss 4.210–14.865). Ca `709` gỡ sạch va chạm ở C0 không lặp lại.

Kết luận: C1b-1 trung tính, không âm. Giữ bản sửa vì nó gỡ một chặn có thật (§16.2 điểm 1) mà không tốn thời gian. Chặn tiếp theo là va chạm thật trong vùng giải phóng. Theo luật dừng của plan (§C1, tối đa 2 vòng chỉnh), bước sau là C1b-2.

---

## 18. Kết quả plan v13.6 C1b-2 (`1ffddaa`) *(sửa lần 9)*

Sửa: bỏ phase 2 (tối ưu toàn bộ, không đóng băng) của `excavate_seams_and_tail_for_n`. Hàm trả về ngay sau phase 1; phần còn lại của slice chuyển cho vòng bandit kế tiếp với seed mới. Cục bộ (5 file C0, TL 30 s, 4 luồng): số vòng phase 1 tăng từ 1 lên 2–3 mỗi file, `n` giữ nguyên 32 / 30 / 27 / 26 / 15, không có lần thắng bandit.

Đo trên CI, so với `b48a450` (§17) và `06faa12` (§14).

| Cổng (plan v13.6 §C1) | Ngưỡng | so với `b48a450` | so với `06faa12` | Đạt |
|---|---|---|---|---|
| `pcs650_arc` × 3: `stat_gate` | `D > B` | PASS, `D = −1`, `B = 3`, `k+ / k− = 1 / 2` | PASS, `D = +1`, `B = 3` | **Không** |
| `strat120` × 3: `stat_gate` | không âm | PASS, `D = 0`, `B = 3`, `k+ / k− = 1 / 1` | PASS, `D = +1`, `B = 6` | Có |
| `strat120`: lượt `> 105,2 s` | `≤ 5/360` | 3/360 (`set_000694` 105,21 s, `set_000364` 105,27 s, `set_000820` 105,28 s) | | Có |
| `pcs650_arc`: lượt `> 105,2 s` | `≤ 3/138` | 0/138 (max 105,17 s) | | Có |
| VALID | 100% | 360/360 + 138/138 | | Có |

- Tổng `strat120` 3 lượt: 2.509 / 2.506 / 2.509 (`b48a450`: 2.511 / 2.508 / 2.508). Tổng `pcs650_arc`: 1.295 / 1.300 / 1.298 (`b48a450`: 1.296 / 1.298 / 1.297).
- File đổi trung vị so với `b48a450`: `strat120` `set_000175` 16 → 15, `set_000439` 21 → 22; `pcs650_arc` `set_000926` 32 → 33, `set_000214` 23 → 22, `set_000719` 27 → 26. Đây là các file dao động ±1 qua các bản, mức nhiễu.
- `stress` 3 s: 52/52 VALID, Σ `n` = 1.663, `stress_36` = 6. Bước `stress_36` TL 10 s: `n = 7`.

Kết luận: C1b-2 trung tính. Giữ, vì code ngắn hơn và không âm so với `06faa12`. Sau 2 vòng C1b (C1b-1, C1b-2), `pcs650_arc` chưa đạt `D > B` và `strat120` không dương. Chặn còn lại nằm trong phase 1: va chạm thật giữa các mảnh được giải phóng không gỡ được trong một slice. Theo luật dừng của plan, còn C1a (nới `total_pieces <= 650`), sau đó chuyển sang C2.

---

## 19. Kết quả plan v13.6 C1a (`426544d`) *(sửa lần 10)*

Sửa: `build_excavated_frontier_seed` chạy tới `total_pieces <= 1_450` (trước là `<= 650`, `sparrow.rs:1384`), bằng trần của khối biến thể ext ngay phía trên. Không cần thêm kiểm deadline trong `eval_seq`: hàm đã kiểm ở mỗi brick (`strip_pack.rs:1967`). Test `supercolumn_and_excavated_frontier_pack_tall_mixed_set` có thêm assert: deadline đã hết thì trả `None`. Cục bộ TL 10 s, 4 luồng: `set_000169` (1.155 mảnh) 10,02 s; `set_000926` (1.088 mảnh) 10,03–10,22 s qua 4 lượt; `set_000808` (1.000 mảnh) 10,08 s.

Đo trên CI, so với `1ffddaa` (§18) và `06faa12` (§14).

| Cổng (plan v13.6 §C1) | Ngưỡng | so với `1ffddaa` | so với `06faa12` | Đạt |
|---|---|---|---|---|
| `pcs650_arc` × 3: `stat_gate` | `D > B` | PASS, `D = +5`, `B = 5`, `k+ / k− = 5 / 0` | PASS, **`D = +6`, `B = 3`**, `k+ / k− = 7 / 1` | Có so với `06faa12`; sát ngưỡng so với `1ffddaa` (`D = B`) |
| `strat120` × 3: `stat_gate` | không âm | PASS, `D = 0`, `B = 4` | PASS, `D = +1`, `B = 6` | Có |
| `strat120`: lượt `> 105,2 s` | `≤ 5/360` | 3/360 (`set_000175` 105,28 s, `set_000460` 105,21 s, `set_000955` 105,31 s) | | Có |
| `pcs650_arc`: lượt `> 105,2 s` | `≤ 3/138` | 2/138 (`set_000998`, `set_000648`, cùng 105,22 s) | | Có |
| VALID | 100% | 360/360 + 138/138 | | Có |

- Tổng `pcs650_arc` 3 lượt: **1.301 / 1.303 / 1.302** (`1ffddaa`: 1.295 / 1.300 / 1.298; `06faa12`: 1.297 / 1.297 / 1.294). Cả 3 lượt đều cao hơn mọi lượt của hai bản trước.
- File tăng trung vị so với `1ffddaa`: `set_000317` 32 → 33, `set_000719` 26 → 27, `set_000725` 33 → 34, `set_000945` 33 → 34, `set_000998` 20 → 21. Không file nào giảm.
- Tổng `strat120`: 2.507 / 2.511 / 2.509 (`1ffddaa`: 2.509 / 2.506 / 2.509). File đổi: `set_000945` 33 → 34, `set_000584` 27 → 26.
- `stress` 3 s: 52/52 VALID, Σ `n` = 1.673 (`1ffddaa`: 1.663), `stress_36` = 6. Bước `stress_36` TL 10 s: `n = 7`.

Kết luận: C1a là bước đầu tiên của v13.6 tăng điểm rõ trên `pcs650_arc` (+5 đến +6 bộ trên 46 file, không file nào giảm). Giữ. Ngưỡng đột phá (+50, `strat120` `D > B`) chưa đạt: `strat120` vẫn trung tính. Nhánh C1 đã xong theo plan; bước sau là C2.

---

## 20. Kết quả plan v13.6 C2 (`34eb17d`) *(sửa lần 11)*

Sửa (`lattice.rs`, chỉ nhánh extended):
- `best_cells_for_spec_multi`, nhánh mảnh cong: khi `sel.extended`, xếp `arc_cells` theo `overhang_adjusted_strip_density` và xen kẽ ô theo hàng (`u.y = 0`) với ô chồng cột (`u.y ≠ 0`), nên ô tốt nhất của mỗi kiểu nằm trong `[0..2]`. Code cũ đẩy `k/2` ô theo hàng lên đầu, nên `try_indices` ext (`0..4`) không thử tới ô chồng cột.
- `try_indices` nhánh ext: mảnh cong luôn có ít nhất 1 ô mỗi kiểu, kể cả khi `prefer_bulk_cell` đảo thứ tự.
- Classic (`0..21`) giữ nguyên: `classic_variants_match_v9_golden` pass (314 s).
- Test mới `extended_arc_selection_puts_both_modes_in_first_two_slots`: fail trên logic cũ, pass với bản sửa.
- Cục bộ TL 30 s, 4 luồng: `547` 27, `584` 27, `709` 28, `797` 32, `823` 31, `926` 32 (lẫn tác dụng của C1a).

Đo trên CI, so với `426544d` (§19) và `06faa12` (§14).

| Cổng | Ngưỡng | so với `426544d` | so với `06faa12` | Đạt |
|---|---|---|---|---|
| `strat120` × 3: `stat_gate` | tăng vượt nhiễu | PASS, `D = +2`, `B = 4`, `k+ / k− = 2 / 0` | PASS, `D = +3`, `B = 6` | **Không** (trong nhiễu) |
| `pcs650_arc` × 3: `stat_gate` | không âm | PASS, `D = −1`, `B = 4`, `k+ / k− = 0 / 1` | PASS, **`D = +5`, `B = 3`** | Có (trong nhiễu) |
| `strat120`: lượt `> 105,2 s` | `≤ 5/360` | 3/360 (`set_000724` 105,32 s, `set_000275` 105,27 s, `set_000393` 105,23 s) | | Có |
| `pcs650_arc`: lượt `> 105,2 s` | `≤ 3/138` | 1/138 (`set_000423` 105,24 s) | | Có |
| VALID | 100% | 360/360 + 138/138 | | Có |

- Tổng `strat120` 3 lượt: 2.509 / 2.512 / 2.511 (`426544d`: 2.507 / 2.511 / 2.509). Tổng `pcs650_arc`: 1.300 / 1.301 / 1.300 (`426544d`: 1.301 / 1.303 / 1.302).
- File đổi trung vị so với `426544d`: `strat120` `set_000175` 15 → 16, `set_000584` 26 → 27; `pcs650_arc` `set_000998` 21 → 20. Cả ba là file dao động ±1 qua các bản (§17, §18).
- `stress` 3 s: 52/52 VALID, Σ `n` = 1.668, `stress_36` = 6. Bước `stress_36` TL 10 s: `n = 7`.
- `arc_hstack_rate` và `drop_last25`: đo bằng `tools/layout_metrics.py` trên JSON lời giải tải từ artifact `bench-shard-*` của 12 run (3 lượt × 2 bộ × 2 bản). CSV ở `bench/v13_6_c2/layout_metrics/`.

  | Bộ | Số file mảnh cong | `arc_hstack_rate` TB `426544d` → `34eb17d` | Lượt có tỷ lệ > 0,5 | Lượt có tỷ lệ > 0 | `drop_last25` TB (lượt ≥ 0,10) |
  |---|---:|---|---|---|---|
  | `strat120` | 36 | 0,192 → 0,184 | 12/108 → 11/108 | 87 → 86 | 0,0603 (82/360) → 0,0593 (77/360) |
  | `pcs650_arc` | 46 | 0,081 → 0,077 | 2/138 → 2/138 | 99 → 93 | 0,1173 (88/138) → 0,1230 (97/138) |

  Chỉ 1 file đổi trung bình tỷ lệ ≥ 0,1: `set_000584` 0,64 → 0,43 (`strat120`). Lời giải cuối gần như không đổi cách xếp mảnh cong: C2 có đưa ô chồng cột vào tập thử ở biến thể ext, nhưng lời giải thắng không dùng chúng.

Kết luận: C2 trung tính, và `arc_hstack_rate` xác nhận nó gần như không chạm lời giải cuối. Mức tăng `pcs650_arc` so với `06faa12` (`D = +5`) đến từ C1a. Giữ C2 vì không âm và không đổi golden. Lý do có thể: biến thể ext `22..31` hiếm khi là nguồn của lời giải thắng (chỉ chạy khi chưa có seed lattice vừa `L`, §plan P2-S0 mục 6), hoặc Stage 2 xếp lại mảnh cong. Chưa kiểm nguồn thắng theo biến thể. Bước sau theo plan là C3.

---

## 21. Nguồn thắng theo biến thể lattice (`dd29c40`, trace) *(sửa lần 12)*

Mục đích: xem các biến thể ext `22..31` (nơi C2 và C3 sửa) có tạo ra lời giải thắng hay không. `dd29c40` chỉ thêm 2 dòng trace, không đổi hành vi:
- `s1c_var`: biến thể thắng ở mỗi lần thử `n` của Stage 1C, và lần thử đó có chạy biến thể ext không (`with_ext`).
- `seed_vars`: ở mỗi level Stage 2, biến thể lattice tốt nhất, biến thể ext tốt nhất, và độ dài `cand0` (seed ngắn nhất, kể cả seed không phải lattice).

Đo trên CI, TL 105 s, 1 lượt có trace: `strat120` run `50497249503`, `pcs650_arc` run `50497257909`. Tổng hợp bằng `bench/v13_6_src/win_src.py`; CSV từng file ở `bench/v13_6_src/`.

| | `strat120` (120 file) | trong đó 36 file mảnh cong | `pcs650_arc` (46 file, đều có mảnh cong) |
|---|---|---|---|
| Stage 1 thắng bởi Stage 1C (lattice) | 97 | 29 | 29 |
| Stage 1C có chạy biến thể ext | 91 | 27 | **8** |
| Stage 1C: biến thể thắng là ext | **17** | **3** (`set_000912` var 24, `set_000760` var 26, `set_000989` var 22) | **0** |
| Level Stage 2 giải được | 30 | 6 | 25 |
| ... trong đó `Seed:Direct` / `LatticeSeed` | 15 / 7 | 3 / 1 | 10 / 10 |
| Nguồn seed của các thắng đó | lattice classic 19, không phải lattice 3, **ext 0** | classic 3, không phải lattice 1 | classic 15, không phải lattice 5, **ext 0** |

Cách xếp nguồn seed: `cand0` ngắn hơn biến thể lattice tốt nhất thì là seed không phải lattice (jostle, excavated-frontier hoặc QP); ngược lại xếp theo chỉ số biến thể tốt nhất. Với `LatticeSeed`, worker chọn seed xoay vòng trong `lattice_seeds`, nên nguồn chỉ là gần đúng.

Kết luận:
1. **Biến thể ext chỉ thắng ở Stage 1C, trên bài nhỏ.** Stage 1C chỉ thêm ext khi `norm_pieces ≤ 650` (`lattice.rs:5686`). Vì vậy trên `pcs650_arc` chỉ 8/46 file có chạy ext, và không file nào thắng bằng ext.
2. **Ở Stage 2, ext không tạo ra level thắng nào** trên cả 2 bộ. Seed thắng đều là lattice classic hoặc seed không phải lattice.
3. Vì vậy C2 chỉ có thể chạm 3/36 file mảnh cong của `strat120`, và không chạm file nào của `pcs650_arc`. Điều này khớp với `D` trong nhiễu và `arc_hstack_rate` không đổi (§20).
4. **C3 cũng chỉ sửa nhánh extended**, nên sẽ có cùng giới hạn. Muốn C2/C3 có tác dụng trên `pcs650`, phải cho biến thể ext chạy ở Stage 1C khi `norm_pieces > 650`, hoặc cho chúng chạy sớm hơn ở Stage 2. Cả hai đều tốn thời gian của biến thể classic, nên cần đo riêng.

---

## 22. C1a sâu: ngân sách seed excavated-frontier (`830b378`, `89d5a8a`) *(sửa lần 13)*

**Chẩn đoán (trace cục bộ, TL 105 s, 4 luồng, 5 file C1a làm tăng: `317`, `725`, `945`, `547`, `214`):**
- `830b378` thêm trace `exc_frontier` (số cấu hình `cut_x` xong trên 6, có chạm deadline không, độ dài từng cấu hình) và thêm `js_mx`, `exc_mx`, `exc_ms` vào dòng `seed_vars`.
- Ở Stage 2, seed này được 14% `seed_budget`, khoảng 755 ms trên 4 luồng. Cả 5 file đều dùng hết ngân sách (`deadline_hit=true`) và chỉ 1–4/6 cấu hình kịp xong. Tức là seed bị cắt vì hết giờ, không phải vì hết cấu hình.
- `js_mx=NaN` ở cả 5 file: jostle không chạy (cần `n ≤ 20` và `≤ 760` mảnh, `sparrow.rs:1231`). Vậy seed "không phải lattice" ở §21 chính là excavated-frontier.
- Seed này là `cand0` ở 4/5 file, ngắn hơn biến thể lattice tốt nhất 50–310 mm. 2 level thắng (`945` `Seed:Direct`, `214` `LatticeSeed`) đều khởi từ nó.
- `qp_tail_extra` chỉ được thêm vào `lattice_seeds` sau dòng trace (`sparrow.rs:1529`), nên `cand0` lúc trace không phải seed QP.

**Sửa (`89d5a8a`):** `exc_dl` từ 14% lên 30% `seed_budget` (khoảng 1,6 s). Cục bộ, seed ngắn hơn ở 4/5 file (`725` 6.303 → 6.145 mm, `547` 6.266 → 6.234, `317` 6.070 → 6.050, `214` 6.032 → 6.024; `945` ở `n = 35` dài hơn, 6.151 → 6.202). `n` cục bộ không đổi. Vẫn chỉ 2–4/6 cấu hình kịp xong.

**Đo trên CI** (so với `34eb17d` ở §20; `dd29c40` và `830b378` chỉ thêm trace):

| Cổng | Ngưỡng | so với `34eb17d` | so với `426544d` (C1a) | so với `06faa12` | Đạt |
|---|---|---|---|---|---|
| `pcs650_arc` × 3: `stat_gate` | `D > B` | PASS, `D = +4`, `B = 4`, `k+ / k− = 5 / 1` | `D = +3`, `B = 4` | **`D = +9`, `B = 3`**, `k+ / k− = 9 / 0` | Sát ngưỡng so với bản trước (`D = B`); có so với `06faa12` |
| `strat120` × 3: `stat_gate` | không âm | PASS, `D = +1`, `B = 3` | `D = +3`, `B = 4` | `D = +4`, `B = 6` | Có |
| `strat120`: lượt `> 105,2 s` | `≤ 5/360` | 2/360 (`set_000564` 105,22 s, `set_000729` 105,25 s) | | | Có |
| `pcs650_arc`: lượt `> 105,2 s` | `≤ 3/138` | 1/138 (`set_000423` 105,22 s) | | | Có |
| VALID | 100% | 360/360 + 138/138 | | | Có |

- Tổng `pcs650_arc` 3 lượt: **1.306 / 1.306 / 1.304** (`34eb17d`: 1.300 / 1.301 / 1.300; `06faa12`: 1.297 / 1.297 / 1.294). Cả 3 lượt cao hơn mọi lượt của các bản trước.
- File đổi trung vị so với `34eb17d`: `pcs650_arc` tăng `214` 22 → 23, `250` 34 → 35, `375` 25 → 26, `547` 26 → 27, `648` 20 → 21; giảm `719` 27 → 26. `strat120`: `564` 30 → 31.
- Tổng `strat120`: 2.511 / 2.512 / 2.510 (`34eb17d`: 2.509 / 2.512 / 2.511).
- `stress` 3 s: 52/52 VALID, Σ `n` = 1.667, `stress_36` = 6. Bước `stress_36` TL 10 s: `n = 7`.
- Run `50505371387` báo `failure` chỉ vì shard 15 không upload được artifact (`ECONNRESET`); 46/46 dòng benchmark đủ.

Kết luận: giữ. Từ `06faa12`, nhánh C1a (nới trần + ngân sách) đã đưa `pcs650_arc` lên `+9` bộ trên 46 file, không file nào giảm trung vị. `strat120` vẫn chỉ `+1` đến `+4`, trong nhiễu. Ngưỡng đột phá (+50) chưa đạt. Chặn còn lại: vẫn chỉ 2–4/6 cấu hình `cut_x` xong trong 1,6 s. Bước sau trong nhánh này là cho các cấu hình xong nhanh hơn (ví dụ bớt vòng tìm kiếm cục bộ 22 lượt, hoặc ưu tiên chạy cấu hình cắt sâu), thay vì tăng ngân sách thêm.

---

## 23. C1a sâu: cấu hình `cut_x` (`d6e00c1`, `3b6f05a`, revert `2f395ea`) *(sửa lần 14)*

**Bản 2 pha (không commit):** chạy pre-harvest và lần xếp đầu cho cả 6 cấu hình trước, rồi mới tìm kiếm cục bộ trên số cấu hình bằng số luồng. Cục bộ (5 file, TL 105 s, 4 luồng): số cấu hình xong tăng (`945`, `547` 6/6), nhưng seed lẫn lộn (`725` dài hơn 66 mm, `547` dài hơn 29 mm, `945` ngắn hơn 51 mm), `n` không đổi. Bỏ, không chạy CI.

**Trace (`d6e00c1`, giữ):** mỗi cấu hình ghi `exc_cfg` (lúc pre-harvest xong, lúc xếp đầu xong, số mảnh lớn và số mảnh nhỏ bị hoãn) và `exc_cfg_end` (số vòng tìm kiếm cục bộ, `small_ms` / `large_ms` = thời gian xếp mảnh nhỏ / lớn qua mọi lần `eval_seq`).
- Phần lớn cấu hình có `small_def = 0`: thời gian nằm hết ở mảnh lớn.
- Cấu hình còn mảnh nhỏ bị hoãn (thường cfg 1, 2, 3, 5) tốn nhiều ở mảnh nhỏ (`317` cfg1: 777 ms nhỏ / 536 ms lớn; `725` cfg3: 493 / 933), và pre-harvest của chúng chậm (550–1.630 ms).

**Thử `3b6f05a`:** trong `eval_seq`, mảnh nhỏ bị hoãn bắt đầu từ `x_floor_large` thay vì `1e-4` (chúng đã không vừa `[0, cut_x]` lúc pre-harvest). Cục bộ: `317` 32 → 33, `725` 33 → 34 (seed 6.145 → 6.047 mm, 2/6 → 4/6 cấu hình xong), 3 file còn lại không đổi.

**Đo trên CI** (so với `89d5a8a`, §22):

| Cổng | Ngưỡng | Kết quả | Đạt |
|---|---|---|---|
| `strat120` × 3: `stat_gate` | không âm | PASS, `D = −2`, `B = 3`; thua ổn định `564` 31 → 30 (×3) | Trong nhiễu, nghiêng âm |
| `pcs650_arc` × 3: `stat_gate` | `D > B` | PASS, `D = 0`, `B = 4`, `k+ / k− = 1 / 1`; `725` 34 → 33 (×3) | Không |
| Lượt `> 110 s` | | 0/360 + 0/138, lâu nhất 105,24 s | Có |
| VALID | 100% | 360/360 + 138/138 | Có |

- Tổng `strat120`: 2.508 / 2.508 / 2.508 (`89d5a8a`: 2.511 / 2.512 / 2.510). Tổng `pcs650_arc`: 1.305 / 1.305 / 1.306 (`89d5a8a`: 1.306 / 1.306 / 1.304).
- `725` trên CI đã đạt 34 ở `89d5a8a`; tín hiệu cục bộ (4 luồng) không chuyển sang CI.
- `stress_36` TL 10 s: `n = 7`.

Kết luận: revert `3b6f05a` (`2f395ea`), giữ trace. Đóng nhánh C1a: từ `f0a5e76` đã lời trên `pcs650_arc` (§19, §22); các thay đổi cấu hình `cut_x` sau đó không vượt nhiễu. Bước sau: E2, rồi C4.

---

## 24. D1 `adv_02`, mốc `holdout` trước C4 và full 1.000 file (`cca6613`) *(sửa lần 15)*

`cca6613` có mã solver giống `89d5a8a` (chỉ thêm trace).

**D1: `adv_02_micro_triangles_mixed`**

| Bản, cấu hình | Lượt | Kết quả |
|---|---|---|
| `cca6613`, TL 105, 4 luồng | 5 | 5/5 đạt 11.565 (18,2–22,9 s) |
| `cca6613`, TL 105, 12 luồng | 3 | 3/3 đạt 11.565 (16,6 s) |
| `cca6613`, TL 3–25, 1 / 2 / 4 luồng | 13 | 13/13 đạt 11.565 |
| `cca6613`, TL 10, 12 luồng | 15 | 1 lượt 3.997 |
| `722c09f`, TL 10, 12 luồng | 18 | 1 lượt 3.997 |
| CI `adversarial`, TL 105 | 1 | **11.565** (17,8 s); `adv_09` = 26 |

- Không phải bất định thật mà là đua với deadline. Ở TL 10, hạn đóng gói lattice của 1C là `safe_secs × 0,14 × thread_scale`, khoảng 1,35 s. Lần đóng gói đầu với 462.600 mảnh mất khoảng 1,2 s. Khi lỡ hạn, `solve_from_cells` không thử thêm biến thể nào, và Stage 1A dự phòng chỉ cho 3.997.
- Ở TL 105, hạn này là 11,5 s, dư gần 10 lần. Không sửa mã.
- Phát hiện phụ: ở 4 luồng với TL ≤ 10, solver chạy quá giờ (TL 5 mất 8,55 s; TL 10 mất 11,9–13,5 s), vì 14 ô `extended` không tôn trọng deadline. Ở TL 105 không lượt nào vượt (tối đa 105,26 s). Chưa sửa.

**Mốc `holdout` trước C4**

| Bản | Tổng `n` | File `≥ 80%` | `low_n_many_types` `≥ 80%` | Util TB `low_n_many_types` | Lâu nhất |
|---|---:|---:|---:|---:|---:|
| `f0a5e76` | 2.125 | 47 | 1/30 | 72,70% | 105,26 s |
| `cca6613` r1 | 2.125 | 47 | 0/30 | 72,36% | 105,16 s |
| `cca6613` r2 | 2.126 | 49 | 2/30 | 73,04% | 105,17 s |

150/150 VALID ở cả 3 lượt. Cổng `holdout` không âm đã đạt.

**Full 1.000 file** (`cca6613` so với `f0a5e76`, mỗi bên 1 lượt): **18.775** so với 18.759, `+16` (29 thắng / 12 thua), 1.000/1.000 VALID, lâu nhất 105,26 s, 0 file `> 106 s`. Ngưỡng §6 (`≥ 18.809`) còn thiếu 34.

| `solver_group` | File | Tăng ròng | Thắng / thua | Còn kém Oracle (bộ / file) |
|---|---:|---:|---|---|
| UltraDense650 | 124 | **+12** | **13 / 1** | 40 / 36 |
| BalancedHetero | 421 | +4 | 10 / 6 | 50 / 49 |
| CrystalBand | 153 | +2 | 5 / 2 | 26 / 25 |
| DeepConcave | 45 | −2 | 1 / 3 | 9 / 9 |
| GiantMacroLowN | 257 | 0 | 0 / 0 | 5 / 5 (hơn Oracle 5 bộ ở 5 file khác) |

- Lợi thật chỉ ở UltraDense650 (nhánh C1a): 11/12 file thắng thuộc tầng `pcs650`. Ở các nhóm khác, thắng / thua gần đều, 11/12 file thua là bài `≤ 650` mảnh, mỗi file mất 1 bộ: nhiễu.
- GiantMacroLowN đứng yên và ngang Oracle, nên C4 không thêm điểm trên full. Giá trị của C4 là độ bền trên `holdout/low_n_many_types`.
- UltraDense650 kém V9 audit (`3f0deb9`) 22 bộ. *(Đính chính §27: V9 audit chạy trên cùng GitHub CI, nên khoảng chênh này là thật.)*
- Phần còn kém Oracle (106 bộ) rải ở khoảng 120 file, mỗi file 1 bộ. Oracle là max của 3 phiên bản ở mỗi file nên bị nhiễu đẩy lên.

Kết luận: bỏ E2 (không có điều kiện kích hoạt). Làm C4 (S5) vì độ bền `holdout`, không vì ngưỡng +50.

---

## 25. C4 (S5 + D4) trên `holdout/low_n_many_types`: đóng *(sửa lần 16)*

**Chẩn đoán** (4 file util thấp nhất: `073`, `082`, `071`, `086`; TL 105 s, 4 luồng, `cca6613`):
- Nghiệm của nhóm này đến từ lattice 1C. Stage 2 thử `n + 1` trong 70–87 s và thất bại (`min_loss` 247–3.967, 30–108 mảnh va chạm).
- Seed tốt nhất cho `n + 1` dài hơn L 1,5–6% (`073`: 4.263 mm, L = 4.200; `086`: 5.367 mm, L = 5.200).
- 25/30 file sẽ vượt 80% nếu thêm được 1 bộ.

**S5 không áp dụng được** (trace mới: `s1a_pro`, `toroidal`):
- `solve_super_column_cover` chạy 2.786–2.812 ms, vượt `pro_cap` (2.750 ms), rồi trả `None` ở 4/4 file. `solve_toroidal_periodic_tiling` còn 0 ms nên không bao giờ được gọi.
- Thử cho super-column 50% ngân sách (chỉ cục bộ): super-column vẫn `None`; toroidal thất bại 8/8 lượt (`k = 1`, 30–37 mảnh trên trụ, 95/95 vòng quét, `last_loss` 331–6.360). Không có chu vi hợp lệ nào, ngay ở mật độ xuất phát 74%. Lỗi do cấu trúc (chỉ dịch 8 hướng cộng nhảy ngẫu nhiên), không do ngân sách.
- Vì không có khối tuần hoàn nào, nén sau khi lặp khối (S5) không có gì để nén.

**D4 không có lợi** (thử cục bộ, không commit): giữ các mảnh lớn của seed tốt nhất đã nằm trong tấm, NFP-repack phần còn lại (`repack_remainder_items_nfp`), nối thành seed cuối danh sách.
- Ngưỡng 5% diện tích bộ (theo plan) bỏ ra khoảng 150 mảnh và không xếp xong trong 3 s (khoảng 16 ms mỗi mảnh). Ngưỡng 2,5% xếp xong ở 3/4 file.
- Seed ngắn hơn 1–82 mm (`082` 4.526 → 4.444; `071` 4.787 → 4.718; `086` 5.367 → 5.366) nhưng vẫn dài hơn L 2,6–5,8%.
- `n` không đổi ở cả 4 file. `min_loss` cuối: `073` 247 → 247, `082` 3.967 → 4.663, `071` 1.982 → 1.962, `086` 768 → 1.857.

Kết luận: đóng C4, không đổi solver. Cổng `holdout` không âm đã đạt (§24). Giữ trace `s1a_pro` (`solver/mod.rs`) và lý do thoát của toroidal (`super_tile.rs`). Việc nhỏ còn lại nếu cần: bỏ qua 1A-pro khi `≥ 10` loại mảnh và `n ≤ 12` để Stage 2 có thêm khoảng 2,8 s; phải kiểm `strat120` vì GiantMacroLowN của `train` có thể thắng nhờ super-column.

---

## 26. Ngưỡng giải được của Stage 2 theo độ dư seed (`168ed5c`, trace) *(sửa lần 17)*

**Câu hỏi:** trần điểm nằm ở đâu? Với mỗi level `n + 1` ở Stage 2, đo độ dư của seed tốt nhất (`cand0_mx`, dòng `seed_vars`) so với chiều dài tấm L, rồi xem level đó có giải được không.

**Dữ liệu:** CI `strat120` (run `50582980853`) và `pcs650_arc` (run `50582983506`), TL 105 s, `trace=true`; 155 bộ test, 210 level có seed. Công cụ: `tools/seed_gap.py`; số liệu từng level: `bench/v13_6_seedgap/seed_gap_168ed5c.csv`.

| Độ dư seed (% L) | Level | Giải được | Tỉ lệ |
|---|---:|---:|---:|
| `≤ 0` (seed đã vừa) | 27 | 27 | 100% |
| 0–0,5% | 15 | 13 | 87% |
| 0,5–1% | 19 | 5 | 26% |
| 1–1,5% | 22 | 10 | 45% |
| 1,5–2% | 12 | 1 | 8% |
| `≥ 2%` | 115 | 0 | **0%** |

| Độ dư seed (chiều dài một bộ = độ dư × n) | Level | Giải được | Tỉ lệ |
|---|---:|---:|---:|
| 0–0,1 | 14 | 13 | 93% |
| 0,1–0,2 | 16 | 8 | 50% |
| 0,2–0,3 | 13 | 3 | 23% |
| 0,3–0,5 | 37 | 5 | 14% |
| `≥ 0,5` | 103 | 0 | **0%** |

- Đo theo chiều dài một bộ cho đường cong đơn điệu; đo theo % L thì không, vì 1% L bằng 0,1 bộ khi `n = 10` nhưng 0,35 bộ khi `n = 35`.
- Stage 2 (khoảng 80 s, 4 vCPU) chỉ rút được khoảng 0,1–0,3 chiều dài một bộ. Không level nào có seed dư `≥ 0,5` bộ được giải.
- Lần thử `n + 1` cuối cùng của 154/155 bộ test thất bại với seed dư: `≤ 0,3` bộ ở 19 bộ test (12%), 0,3–0,5 bộ ở 32 (21%), `≥ 0,5` bộ ở 103 (67%).
- Nguồn thắng của 66 level giải được: `Seed:Direct` 27, `LatticeSeed` 15, `Compress` 5, `V13Bandit:SeamTailExcavate` 4, `TailFrontier` 3, `JostleLns` 1, `StripShrink` 1.
- Nguồn của seed tốt nhất (210 level): biến thể lattice 141 (67%), seed đào rỗng 69 (33%), jostle 0. Theo nhóm: UltraDense650 lattice 71 / đào rỗng 38; BalancedHetero 29 / 15; GiantMacroLowN 22 / 12; CrystalBand 15 / 2; DeepConcave 4 / 2.

**Kết luận:** trần điểm nằm ở chất lượng seed `n + 1`, không ở Stage 2. Hai phần ba bộ test cách ngưỡng `≥ 0,5` bộ, nơi mọi thay đổi chỉ ở Stage 2 (roster, bandit, tinh chỉnh GLS) không thể tạo điểm. Độ dư seed tính theo chiều dài một bộ trở thành thước đo nhanh cho mọi thay đổi về seed, không cần đợi `n` đổi. Plan v13.6.1 đổi ưu tiên theo kết quả này.

Giới hạn: mẫu nghiêng về nhóm dày đặc (85/210 level là UltraDense650); 1 lượt chạy; các khoảng có 12–16 level còn dao động lớn.

---

## 27. So với repo `Hackathon-v7v9` (`3f0deb9`) và đính chính "lợi thế phần cứng" *(sửa lần 18)*

**Đính chính.** Kho "V9 audit" (18.781 bộ, `output_web/results_1000_Hackathon-v7v9`, cột `v9_n` của `tools/oracle_baseline.csv`) là lượt CI `49089080198` của repo `trinhhao-ui/Hackathon-v7v9`, commit `3f0deb9`, chạy GitHub Actions `ubuntu-latest`, TL 105, seed 42: khớp 1000/1000 bộ với `v9_n`. Đây **cùng loại máy** với CI của mình. Mức "V9_CI 18.701" là một commit V9 khác. Mọi chỗ ghi "V9 audit chạy máy khác", "lợi thế phần cứng", "cùng mã V9 chênh 80 bộ" là sai, gồm: `report_v13_4a_ci.md:60`, `report_v13_4_full_test_defects.md:30, 87, 90–94, 278`, `report_v13_5_p0.md:208`, và các dòng đã sửa tại chỗ trong báo cáo này (bảng §2, §10, §11 D3, §24) và `report_v13_6_issues.md` C4.

**`3f0deb9` là gì:** gốc chung `42aae49` (V7, 13/12/2026) cộng 3 commit: `15627fd` (rút gọn đa giác Visvalingam–Whyatt, đánh giá cặp thô, nén nhiều worker), `23422b6` (CI), `3f0deb9` (cặp mảnh đối xứng V9, skyline jostle, tail-box appender; `lattice.rs` +307 dòng). Nhánh `feat/v13.5` đi thêm 117 commit từ cùng gốc.

**Full 1.000 bộ, cùng GitHub CI** (`3f0deb9` 1 lượt, `cca6613` 1 lượt):

| Nhóm | Bộ test | `cca6613` | `3f0deb9` | `3f0deb9` hơn | Thắng `3f0deb9` / `cca6613` | Thời gian TB `cca6613` / `3f0deb9` |
|---|---:|---:|---:|---:|---|---|
| UltraDense650 | 124 | 3.682 | 3.704 | **+22** | 31 / 13 | 105,1 / 77,9 s |
| DeepConcave | 45 | 811 | 816 | +5 | 8 / 3 | 105,0 / 71,9 s |
| BalancedHetero | 421 | 7.739 | 7.741 | +2 | 38 / 37 | 105,1 / 72,2 s |
| CrystalBand | 153 | 4.015 | 4.017 | +2 | 16 / 15 | 105,0 / 76,3 s |
| GiantMacroLowN | 257 | 2.528 | 2.503 | −25 | 2 / 27 | 105,1 / 60,0 s |
| **Tổng** | 1.000 | **18.775** | **18.781** | +6 | | 105,05 / 70,4 s |

- Bộ test `< 80%`: 398 (`cca6613`) so với 406. 100% VALID cả hai; `3f0deb9` lâu nhất 105,09 s.
- `3f0deb9` dừng sớm khi bế tắc: 494 bộ test xong dưới 60 s, trong đó 425 cho cùng `n` với `cca6613`, nên thắng tie-break thời gian ở các bộ đó.
- Nhánh mới hơn của họ (`0348a9b`, `feat/v12-superset-sota`, run `49323307774`): 18.752, thua `main` của họ 29 bộ.

**Vì sao `3f0deb9` thắng nhóm dày đặc** (chạy cục bộ TL 105, 4 luồng, seed 42, 6 bộ test `3f0deb9` thắng):

| Bộ test | `3f0deb9`: lattice 1C | `3f0deb9`: `n` cuối (thời gian) | `cca6613`: lattice 1C (thời gian 1C) | `cca6613`: Stage 1 → `n` cuối |
|---|---|---|---|---|
| `set_000823` | **34** (5.990,7 mm, 8,7 s) | 34 (72,4 s) | 30 (5.745,2 mm, 13,4 s) | 31 → 33 |
| `set_000926` | **34** (7,0 s) | 34 (88,0 s) | 31 (13,5 s) | 31 → 33 |
| `set_000719` | **28** (5,8 s) | 28 | 27 (14,5 s) | 27 → 27 |
| `set_000547` | **29** (6,0 s) | 29 | 25 (13,5 s) | 27 → 27 |
| `set_000308` | **35** (5,4 s) | 35 (52,6 s) | 33 (13,4 s) | 34 → 34 |
| `set_000070` | **36** (4,3 s) | 36 (50,2 s) | 35 (13,6 s) | 35 → 35 |

- Ở cả 6 bộ test, **lattice 1C của `3f0deb9` một mình đã đạt `n` cuối cùng**, cao hơn lattice của `cca6613` 1–4 bộ, trong một nửa thời gian. Stage 2 của `3f0deb9` không thêm bộ nào ở 6 bộ test này.
- Stage 2 của `cca6613` gỡ lại được 0–2 bộ nhưng không bắt kịp.
- Tốc độ GLS (`evals/s`) của `3f0deb9`: 220.000–390.000; `cca6613`: 100.000–290.000 trên cùng bộ test (rút gọn đa giác VW có thể là một nguyên nhân; chưa đo riêng).

**Kết luận.** Khoảng chênh ở nhóm dày đặc nằm ở **lattice 1C**, khớp với §26 (lattice là nguồn seed tốt nhất ở 67% level). Lattice của nhánh `feat/v13.5` (biến thể classic khóa theo golden V9, cộng biến thể extended) dựng kém hơn lattice của `3f0deb9` trên các bộ này. Bước tiếp theo cần làm: so sánh `lattice.rs` của `3f0deb9` với nhánh hiện tại (ô lưới được chọn, thứ tự biến thể, cách ghép cặp đối xứng) và đo lattice 1C của cả hai trên 124 bộ UltraDense650.

Giới hạn: 6 bộ test, 1 lượt cục bộ mỗi bản; số full mỗi bản 1 lượt.

---

## 13. Nguồn số liệu

| Dữ liệu | Nguồn |
|---|---|
| Full 1.000, `holdout`, `stress`, `adversarial` v13.4a-rc | Run `49957745936`, `49957729938`, `49957735641`, `49957740677`; [report_v13_4a_ci.md](report_v13_4a_ci.md) |
| V9_CI full | Run `49149553345` (build `aa80def`) |
| `strat120` V9 / v13.2 / v13.4a-rc | `bench/v13_5_baseline/strat120_{57dca4e,2054139,f0a5e76}_r{0,1,2}.csv` |
| `strat120` `722c09f` | Run `50203592912`, `50203605055`, `50203617011`; `bench/v13_5_d1/` |
| `strat120` `7d5374c` | Run `50233544204`, `50233555975`, `50233566416`; `bench/v13_5_bt1/` |
| `strat120` `a33484d` | Run `50248923387`, `50248948384`, `50248972477`; `bench/v13_5_l1/` |
| `pcs650_arc` v13.4a-rc | Run `50138554362`, `50138567482`, `50138580544`; `bench/v13_5_baseline/pcs650_arc_f0a5e76_r*.csv` |
| `pcs650_arc` `7d5374c` | Run `50233578368`, `50233589161`, `50233600812`; `bench/v13_5_bt1/` |
| `strat120` / `pcs650_arc` `06faa12` (v13.6 A) | Run push `50337021625`, `50337068748`, `50337094367` / `50337122794`, `50337149103`, `50337175632`; `bench/v13_6_a/` |
| v13.6 B (trace, `exam_edge`) | Run `50358619203`, `50358630782`, `50358645935`, `50368223032`, `50368237402`; `bench/v13_6_b/` |
| v13.6 C0 (chẩn đoán nén kẹt) | Cục bộ 4 luồng, TL 30 s; `bench/v13_6_c0/` |
| `strat120` / `pcs650_arc` `b48a450` (v13.6 C1b-1) | Run push `50453228437`, `50453229045`, `50453233541` / `50453237309`, `50453240813`, `50453244567`; `bench/v13_6_c1b1/` |
| `strat120` / `pcs650_arc` `1ffddaa` (v13.6 C1b-2) | Run push `50460995772`, `50460996028`, `50461005177` / `50461013508`, `50461021986`, `50461030196`; `bench/v13_6_c1b2/` |
| `strat120` / `pcs650_arc` `426544d` (v13.6 C1a) | Run push `50469087646`, `50469090399`, `50469101759` / `50469112309`, `50469123064`, `50469135983`; `bench/v13_6_c1a/` |
| `strat120` / `pcs650_arc` `34eb17d` (v13.6 C2) | Run push `50477466310`, `50477466899`, `50477474702` / `50477482701`, `50477490570`, `50477498518`; `bench/v13_6_c2/` |
| Nguồn thắng theo biến thể (`dd29c40`, trace) | Run `50497249503` (`strat120`), `50497257909` (`pcs650_arc`); `bench/v13_6_src/` |
| `strat120` / `pcs650_arc` `89d5a8a` (C1a sâu) | Run push `50505353394`, `50505353437`, `50505362203` / `50505371387`, `50505380099`, `50505388485`; `bench/v13_6_c1ap/` |
| `strat120` / `pcs650_arc` `3b6f05a` (cấu hình `cut_x`) | Run push `50539337836`, `50539350127`, `50539353254` / `50539356321`, `50539359577`, `50539363076`; `bench/v13_6_c1ax/` |
| `holdout` × 2, `full`, `adversarial` `cca6613`; mốc `f0a5e76` | Run `50558188535`, `50558191150` (`holdout`), `50558193826` (`full`), `50558196297` (`adversarial`); mốc `49957729938`, `49957745936`; `bench/v13_6_pre_c4/` |
| Ngưỡng độ dư seed `168ed5c` (trace) | Run `50582980853` (`strat120`), `50582983506` (`pcs650_arc`); `tools/seed_gap.py`; `bench/v13_6_seedgap/` |
| Repo `Hackathon-v7v9` (`3f0deb9`, `0348a9b`) | Run `49089080198`, `49323307774` (repo `trinhhao-ui/Hackathon-v7v9`); `bench/v7v9_ref/`; 6 bộ test chạy cục bộ |
| `pcs650_arc` V6 / `5fc68b0` | Run `50138472988` … `50138538398` ([report_v13_5_p0.md](report_v13_5_p0.md) §7) |
| `stress` 3 s | Run push `50138447924`, `50203580016`, `50233531080`, `50248910545` |
| Lệnh kiểm định | `PYTHONIOENCODING=utf-8 python tools/stat_gate.py --before-glob '<before>' --after-glob '<after>'` |

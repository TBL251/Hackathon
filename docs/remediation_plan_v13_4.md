# Kế hoạch và báo cáo chi tiết sửa khuyết điểm sau full test `v13.4a-rc`

- Ngày lập: 2026-12-17
- Mốc cơ sở: nhánh `feat/v13.4` @ `f0a5e76`
- Trạng thái: chỉ là báo cáo kỹ thuật và kế hoạch sửa lỗi, chưa chỉnh sửa mã nguồn.
- Tài liệu đầu vào: [report_v13_4_full_test_defects.md](report_v13_4_full_test_defects.md), [report_v13_4_svg_visual.md](report_v13_4_svg_visual.md), [report_v13_4_full_1000.md](report_v13_4_full_1000.md), [report_v13_4a_ci.md](report_v13_4a_ci.md) và kết quả kiểm chứng trực tiếp trên 1.000 ảnh SVG + mã nguồn `fabric-nest/src/`.

---

## 1. Tổng hợp toàn bộ khuyết điểm và lộ trình sửa theo pha

Mọi khuyết điểm từ full test và kiểm định 1.000 ảnh SVG được gom thành 10 hạng mục độc lập, xếp theo 4 pha để tách rõ việc chặn lỗi phát hành `v13.4a` (P0), thu hồi số bộ trên solver (P1), xử lý điểm yếu mãn tính/tái lập (P2) và chuẩn hóa công cụ đo/hiển thị (P3).

| Mã việc | Khuyết điểm xử lý | Vị trí mã nguồn / tài liệu | Pha | Mức ưu tiên | Công ước lượng |
|---|---|---|---|---|---|
| F1 | D1: `stress_36_n1_diagonal_long_beam` tụt `8 -> 7 -> 4` | [router.rs](file:///e:/Hackathon/fabric-nest/src/solver/router.rs#L201-L310) | P0 (chặn tag `v13.4a`) | Rất cao | 0,5 ngày |
| F2 | C1: `--dir` giữ file cũ khi tiến trình con chết đột ngột và thiếu timeout ở tiến trình cha | [main.rs](file:///e:/Hackathon/fabric-nest/src/main.rs#L350-L418) | P0 (chặn tag `v13.4a`) | Cao | 0,5 ngày |
| F3 | C2: Dự trữ `post_solve_deadline` thiếu cho dải `10k–100k` mảnh khi `select_final` verify 3 ứng viên | [mod.rs](file:///e:/Hackathon/fabric-nest/src/solver/mod.rs#L1149-L1182), [mod.rs](file:///e:/Hackathon/fabric-nest/src/solver/mod.rs#L1515-L1526) | P0 (chặn tag `v13.4a`) | Cao | 0,5 ngày |
| F4 | C3, C4, E1–E6: Hoàn tất đo cổng `v13.4a` trên máy 20 luồng và đính chính 3 báo cáo | [report_v13_4_full_1000.md](report_v13_4_full_1000.md), [report_v13_4a_ci.md](report_v13_4a_ci.md), [report_v13_4_full_test_defects.md](report_v13_4_full_test_defects.md) | P0 (chặn tag `v13.4a`) | Rất cao | 1 ngày |
| F5 | S0 + S1 + D3: Mảnh vòng cung bị cắt chỉ số `H_stack` trong `lattice.rs` (312 bài mảnh cong, `pcs650`) | [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L1150-L1285), [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L4974-L5016) | P1 (`v13.4b`) | Rất cao | 1 ngày |
| F6 | S3: Rải mảnh vòng cung lên dải trần (`set_000339`) và hở mép ngang liên tục `>= 30 mm` (`set_000239`) | [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L4006-L4045), [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L5444-L5466) | P1 (`v13.4b`) | Cao | 1 ngày |
| F7 | D2 + S6 + S2: Đuôi phải trống `>= 1` bộ (`11` file), biên phải răng cưa (`26` file), khe chuyển vùng (`150` file) | [constructive.rs](file:///e:/Hackathon/fabric-nest/src/solver/constructive.rs), [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs), [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs) | P2 (`v13.4b/c`) | Trung bình-Cao | 2 ngày |
| F8 | D4 + S5: Nhóm `n` nhỏ nhiều loại mảnh (`GiantMacroLowN`, `low_n_many_types`) và khuôn bộ lặp cứng (`230`, `340`) | [super_tile.rs](file:///e:/Hackathon/fabric-nest/src/solver/super_tile.rs), [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs) | P2 (`v13.4c`) | Trung bình | 2 ngày |
| F9 | D5: Không tất định `3/120` file khi cố định `--seed 42` do đua giữa các worker Stage 2 | [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs#L39-L46), [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs#L1144-L1175), [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs#L1467-L1471) | P2 (`v13.4c`) | Trung bình | 1 ngày |
| F10 | K7 + Giám sát tự động: Sửa lỗi hiển thị `render_svg.py` và bổ sung 6 chỉ số hình học `1 mm/px` vào `floor_report.py` | [render_svg.py](file:///e:/Hackathon/tools/render_svg.py), [floor_report.py](file:///e:/Hackathon/tools/floor_report.py) | P3 (song song) | Trung bình | 0,5 ngày |

Quy tắc bắt buộc khi triển khai:
- Mỗi hạng mục F1–F10 tách thành 1 commit độc lập, kèm unit test hoặc self-check xác nhận trước và sau khi sửa.
- Mọi thay đổi solver (F1, F5, F6, F7, F8) phải vượt qua `tools/regression_gate.py` và `tools/stat_gate.py` trên ít nhất 3 lượt chạy A/B cùng máy, không suy giảm tổng `n` trên `train`, `holdout`, `stress` và `adversarial`.
- Không phân nhánh theo tên file hoặc hằng số riêng của tập `train`.

---

## 2. Pha P0: Khắc phục các lỗi chặn gắn tag `v13.4a`

### F1. Sửa hồi quy `stress_36_n1_diagonal_long_beam` (`8 -> 7 -> 4`)

Nguyên nhân gốc đã xác minh trực tiếp bằng chạy `FABRIC_NEST_TRACE=1` trên [stress_36_n1_diagonal_long_beam.json](file:///e:/Hackathon/stress_tests/stress_36_n1_diagonal_long_beam.json) và đọc [router.rs](file:///e:/Hackathon/fabric-nest/src/solver/router.rs#L230-L281):
- Đầu vào là thanh chữ nhật `6040 × 80 mm` trên tấm `6000 × 1500 mm`. Khi xoay góc `theta`, bao ngoài có kích thước `rw = 6040 cos(theta) + 80 sin(theta)` và `rh = 6040 sin(theta) + 80 cos(theta)`.
- Để lọt chiều dài `L = 6000`, góc tối thiểu cần thiết là `theta_min ≈ 7,4°` (`0,129 rad`). Tại `theta = 7,5°`, chiều cao bao ngoài chỉ là `rh ≈ 868 mm`, chừa khoảng dịch dọc `632 mm`. Với bước dọc `(80 + 1,0) / cos(7,5°) ≈ 81,7 mm`, xếp song song được đúng `1 + floor(632 / 81,7) = 8` thanh.
- Tuy nhiên [router.rs](file:///e:/Hackathon/fabric-nest/src/solver/router.rs#L234-L239) chỉ quét `step_mrad in (-18..=18).step_by(2)` (`±1,03°`) quanh `candidate_angles` (gồm góc đường chéo tấm `atan2(1500, 6000) = 14,04°`). Ở vùng `13°..15°`, `rh ≈ 1437 mm` nên chỉ nhét nổi `1–3` thanh (`stage1` dừng ở `best_n = 3`, `SparrowNG` kéo thêm được lên `4` rồi kẹt hết giờ ở `n = 5`).
- Ngược lại, `adv_09` (`6150 × 4 mm`) thắng `25` bộ vì `acos(6000 / 6150) = 12,68°` rơi sát cửa sổ `14,04° ± 1,03°`. Hai ca đi ngược chiều nhau có cùng một nguyên nhân hình học.

Thiết kế sửa trong [router.rs](file:///e:/Hackathon/fabric-nest/src/solver/router.rs#L230-L285):
1. Tính chính xác góc trục dài `alpha` và bề rộng/dài bao ngoài `(len, wid)` của `needle_spec` từ hình chữ nhật bao nhỏ nhất.
2. Giải trực tiếp khoảng góc khả thi `[theta_lo, theta_hi]` sao cho `len * cos(phi) + wid * sin(phi) <= sheet_l - 2*margin` và `len * sin(phi) + wid * cos(phi) <= sheet_w - 2*margin` (cho cả hai hướng nghiêng `+phi` và `PI - phi`), rồi lấy mẫu dày ưu tiên gần `theta_lo` (nơi `rh` nhỏ nhất và khoảng xếp song song lớn nhất) bên cạnh cửa sổ quanh `atan2(W, L)`.
3. Thay vòng quét lưới thô `48 × 48` bằng phép xếp song song giải tích dọc theo pháp tuyến của thanh (hoặc chạy song song với lưới `48 × 48` và lấy phương án đặt được nhiều thanh hơn): đặt thanh đầu sát góc `(lo_x, lo_y)`, sau đó dịch từng bước tối thiểu dọc `(0, dy_min)` hoặc `(dx_min, dy_min)` qua `collides_entry` kèm tìm kiếm nhị phân để chạm sát khe `safe_gap`.
4. Kiểm thử:
   - Thêm unit test trong `router.rs` cho thanh `6040 × 80` trên tấm `6000 × 1500` yêu cầu `try_diagonal_needle_fastpath` đạt `n >= 8` trong `< 50 ms`, và giữ `adv_09` (`6150 × 4`) đạt `n >= 25`.
   - Chạy lại toàn bộ `stress_tests/` và `adversarial_tests/` với `--verify-only`.

---

### F2. Vá hai lỗ hổng cách ly tiến trình con `--dir` (C1)

Vị trí: [main.rs](file:///e:/Hackathon/fabric-nest/src/main.rs#L350-L418).

Hai lỗi hiện hữu:
- Giữ nghiệm cũ khi tiến trình con chết bất thường (OOM-kill, tràn stack): dòng `403` chỉ ghi `Solution::empty()` nếu `read_solution(&out_path).is_err()`. Nếu `out_dir` đã có file hợp lệ từ lần chạy trước, nghiệm cũ bị giữ lại âm thầm.
- Tiến trình cha chờ vô hạn tại `Command::status()` (dòng `359`): nếu tiến trình con kẹt I/O hoặc watchdog không thoát được, cả lô `--dir` bị treo.

Thiết kế sửa trong [main.rs](file:///e:/Hackathon/fabric-nest/src/main.rs#L350-L418):
1. Trong `run_dir_solve_with`: trước khi gọi `runner(&in_path, &out_path)`, xóa file đích cũ nếu tồn tại (`let _ = fs::remove_file(&out_path);`) hoặc truyền file tạm cùng thư mục rồi đổi tên nguyên tử chỉ khi tiến trình con trả `success`. Cách xóa trước đơn giản nhất, đảm bảo tiến trình con chết đột ngột luôn rơi vào nhánh `read_solution(&out_path).is_err()` và ghi `Solution::empty()`.
2. Trong `spawn_child_solve`: thay `Command::status()` bằng `Command::spawn()`, vòng lặp `try_wait()` mỗi `50 ms` với hạn chót cha `parent_timeout = Duration::from_secs_f64(cli.time_limit + 15.0)` (tối thiểu `20 s`). *Đính chính (v13.5): trường đúng là `cli.time_limit` (`main.rs:24`), không có `time_limit_secs`.* Nếu vượt hạn chót, gọi `let _ = child.kill(); let _ = child.wait();`, in lỗi rõ vào `stderr` và trả `false`.
3. Kiểm thử:
   - Bổ sung 2 unit test trong `main.rs`: (a) `out_dir` chứa sẵn file hợp lệ `n = 5`, runner giả lập trả `false` mà không ghi đè -> xác nhận file ra bị ghi đè thành nghiệm rỗng `n = 0`; (b) tiến trình con ngủ vượt timeout -> xác nhận cha ngắt tiến trình con và trả `ExitCode::FAILURE` đúng hạn.
   - Bổ sung 1 bước CI chạy `fabric-nest --dir` trên tập `strat120` (hoặc tập con 20 file) vào `.github/workflows/ci_and_benchmark.yml`.

---

### F3. Đảm bảo dự trữ `post_solve_deadline` cho dải `10k–100k` mảnh (C2)

Vị trí: [mod.rs](file:///e:/Hackathon/fabric-nest/src/solver/mod.rs#L1149-L1182) và [mod.rs](file:///e:/Hackathon/fabric-nest/src/solver/mod.rs#L1515-L1526).

Nguyên nhân: `post_solve_deadline` dự trữ `5,1 µs × mảnh` (đủ cho 1 lần verify + 1 lần ghi JSON), nhưng với bài `10k < mảnh <= 100k` (không rơi vào nhánh `is_huge`), `select_final` vẫn verify lại tới 3 ứng viên (`best_sol`, `s1_sol`, `snapshot`), cộng thêm `reconcile_with_snapshot`, đẩy tổng thời gian hậu kỳ lên `~1,36–1,78 s` trong khi phần dự trữ ở 100k mảnh chỉ có `0,51 s`.

Thiết kế sửa (chọn cách ít code nhất, mở rộng trực tiếp cơ chế WP-A2.3 đã có):
1. Cho phép `select_final` nhận kèm `Option<VerifyReport>` đã kiểm định cho từng ứng viên (hoặc bỏ qua verify lại đối với ứng viên đã có `best_s1_rep` hợp lệ khớp `placements` khi `actual_pcs > 10_000`), giảm số lần verify ở cuối từ `3` xuống tối đa `1`.
2. Đồng thời nâng hằng số dự trữ ở [mod.rs](file:///e:/Hackathon/fabric-nest/src/solver/mod.rs#L1520) cho dải `10_000 < actual_pcs <= LATTICE_SEQ_PIECES` từ `5.1e-6` lên `10.0e-6` (đủ dự phòng cho 1 lần verify ứng viên mới + 1 lần `reconcile_with_snapshot` + ghi JSON, trần vẫn giữ `min(0.4 * safe_secs, 5.0)`).
3. Kiểm thử:
   - Sinh 1 bài kiểm thử tổng hợp cỡ `60.000–80.000` mảnh (`n * pieces_per_set` trong dải `10k–100k`) chạy hết giờ `TL = 105 s` với `FABRIC_NEST_TRACE=1`, đo trực tiếp `t_select_final + t_reconcile + t_write` và xác nhận `total_elapsed <= TL + 0,5 s`.

---

### F4. Hoàn tất đo cổng `v13.4a` và đính chính số liệu 3 báo cáo (C3, C4, E1–E6)

1. Đo cổng đúng định nghĩa trên máy thi 20 luồng với `FABRIC_NEST_TRACE=1`:
   - M1/M2: A/B `3` lượt giữa `2054139` và `f0a5e76` (+ bản vá F1–F3) trên `strat120`, chạy `tools/stat_gate.py`.
   - M3: chạy đa gap qua `tools/gen_gap_variants.py`.
   - M6: `10` file × `5` lượt để đo độ lệch thực tế.
   - M7: kiểm tra `--early-stop`.
   - Đối chứng D3/S0: chạy thêm `0f5c308` trên 84 file `pcs650` × 3 lượt trên cùng máy 20 luồng (tách hoàn toàn tác động phần cứng khỏi lỗi S0).
2. Sửa các sai sót ghi chép đã phát hiện:
   - Trong [report_v13_4_full_1000.md](report_v13_4_full_1000.md) và [report_v13_4a_ci.md](report_v13_4a_ci.md): sửa tổng `WA` thành `1.736.947.779,89 mm²` (E5), sửa câu mâu thuẫn RAM `186 MB` vs `198 MB` và provenance `TL = 105 s` (E6), đổi mốc so sánh của `holdout`/`stress`/`adversarial` sang `V13_CI` và tách riêng từng file (E4), hạ giọng khẳng định vượt trội 1 lượt (E1, E2, E3).
   - Trong [report_v13_4_full_test_defects.md](report_v13_4_full_test_defects.md): (a) sửa dòng 243 vì `-70` là tổng 312 bài mảnh cong còn `-55/-57` là tập con 134 bài lật `H_stack -> V_row`, hai số khớp nhau; (b) ghi chú rõ ở dòng 254 và dòng 257 rằng các số từ báo cáo độc lập (`87,2% -> 81,6%`, `R p50 = 49,8 mm`, `497` file `>= 100 mm`, `85` file `>= 150 mm`) đo ở lưới `3 mm/px` bị lấp khe `1 mm` gây phồng giả, cần dùng số `1 mm/px` làm mốc cứng. *Đính chính (v13.5): đo trên lưới chỉ sai đáng kể ở **từng file** (`760`: lưới 74,4 mm, đa giác 27,9 mm). Phân bố toàn tập chỉ lệch 7–15% (`R` trung vị: đa giác 48,6 mm, lưới 49,8 mm). Mốc cứng là số đo chính xác trên đa giác (`tools/layout_metrics.py`, shapely), không phải lưới `1 mm/px`.*

---

## 3. Pha P1: Thu hồi số bộ lớn nhất trên tập 1.000 bài (`v13.4b`)

### F5. Sửa lỗi cắt chỉ số `H_stack` và thứ tự đánh giá mảnh vòng cung (S0 + S1 + D3)

Vị trí: [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L1150-L1190), [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L1242-L1286), [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L4974-L5016).

Tóm tắt lỗi đã xác minh trong mã nguồn:
- `evaluate_curved_arc_cells` (`lattice.rs:1152`) duyệt 14 góc `theta_v` và `theta_v + PI` trước 14 góc `theta_h` và `theta_h + PI`. Khi ngân sách tổng hợp ô chặt, vòng lặp chạm `deadline` trước khi đánh giá `theta_h`.
- `best_cells_for_spec_multi` (`lattice.rs:1251-1270`) sắp `arc_cells` bằng `strip_density` thô (không phạt phần trượt xiên `vx` ở hai đầu hàng như `overhang_adjusted_strip_density`), rồi đẩy `k/2` (`4` hoặc `5`) ô `V_row` (`want_horiz = true`) lên đầu mảng `selected[0..k/2]` trước `H_stack` (`want_horiz = false`).
- Tại `lattice.rs:4976-5015`, `try_indices` chỉ duyệt `0..3` hoặc `0..4` (`!ext`) và `0..4` hoặc `0..5` (`ext`), nên `21/22` biến thể (`v_mod != 5`) không bao giờ thử tới `H_stack` ở chỉ số `4` và `5`. Vòng bảo vệ `is_flat_orthogonal()` (dòng `5010`) cũng bỏ qua đa số ô `H_stack` vì cột đứng có trượt `u.y != 0`.

Thiết kế sửa tối giản (3 thay đổi nhỏ, giữ nguyên hoàn toàn nhánh mảnh thường):
1. Trong `evaluate_curved_arc_cells` (`lattice.rs:1150-1156`): đổi vòng tạo `thetas` để đẩy trước 4 góc gốc không nhiễu `[theta_h, theta_h + PI, theta_v, theta_v + PI]` rồi mới tới các góc nhiễu `[-1.8, 1.8, -4.5, 4.5, -8.5, 8.5]`. Nhờ đó cả `H_stack` lẫn `V_row` chuẩn đều được tính ngay ở 4 lượt đầu, không bị `deadline` cắt mất.
2. Trong `best_cells_for_spec_multi` (`lattice.rs:1251-1284`):
   - Xếp hạng `arc_cells` bằng `overhang_adjusted_strip_density(c, est_copies, sheet_w, 1e-4)` (đã có sẵn trong `lattice.rs`) để trừ đúng tổn thất tam giác đầu/cuối của hàng xiên `V_row`.
   - Gom riêng danh sách `top_h` (`H_stack`, `u.y.abs() > 1e-9` hoặc dây cung ngang xếp theo `+y`) và `top_v` (`V_row`), sau đó xen kẽ `[best_overall, best_other_mode, next_0, next_1, ...]` thay vì dồn hết `V_row` lên đầu. Khi đó cả `H_stack` tốt nhất và `V_row` tốt nhất luôn nằm chắc trong 2 vị trí `selected[0..2]`.
3. Trong vòng xây `try_indices` (`lattice.rs:5005-5015`): với `is_arc_spec[spec_idx]`, luôn đảm bảo ít nhất 1 ô `want_horiz == false` (`H_stack`) và 1 ô `want_horiz == true` (`V_row`) có mặt trong `try_indices` (cả khi `total_pieces > 650`).

Kiểm thử và xác nhận A/B:
- Unit test trong `lattice.rs`: tạo đa giác vòng cung 90 đỉnh (`solidity ~ 0,42`, dài `~300 mm`), gọi `best_cells_for_spec_multi` với `k = 8` và `k = 10`, khẳng định `selected[..3]` luôn chứa cả ô `V_row` lẫn ô `H_stack`.
- Chạy A/B 3 lượt trên cùng máy cho 312 bài mảnh cong và 84 bài `pcs650` (đặc biệt 6 ca `set_000547`, `584`, `709`, `797`, `823`, `926`), đo biến thiên `total_n`, `arc_hstack_rate` và `drop_last25`.

---

### F6. Chặn rải mảnh cong lên dải trần và giảm dải mép trống (S3)

Vị trí: [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L4006-L4045) và [lattice.rs](file:///e:/Hackathon/fabric-nest/src/solver/lattice.rs#L5444-L5466).

Nguyên nhân đã xác minh trong mã nguồn:
- Cơ chế S3b (`set_000339`, `util = 73,2%`, thua `v13` `-1` bộ): dòng `4015` ghép `lattice_specs.iter().chain(arc_specs.iter())` vào `reserved_roof_specs`. Khi một mảnh cong có chiều cao bao `rh <= roof_h_cap`, `y_body_hi` bị trừ đi `max_rh + safe_gap + 1.0` (tới `180–330 mm`), làm khối thân chính mất trọn 1 hàng ngang (`6 -> 5` hàng) để đổi lấy một dải trần mảnh cong thưa (`~40%` phủ).
- Cơ chế S3a (`35` file hở mép liên tục `>= 30 mm`, nặng nhất `set_000239` hở `96 mm` suốt `2,6 m`): lưới thân chính chốt ở cấu hình `rows * vy <= W - 50 mm` mà không kích hoạt làn phụ ngang (`dual_lane`) hoặc đổi số hàng.

Thiết kế sửa:
1. Tại `lattice.rs:4015`: không tự động đưa `arc_specs` vào `reserved_roof_specs`. Chỉ cho phép một `arc_spec` dùng dải trần nếu việc giảm `y_body_hi` xuống `cand_y_hi` không làm giảm số hàng nguyên (`floor(y / vy)`) của bất kỳ mảnh chính nào trong `lattice_specs`.
2. Khi một `lattice_specs` chính để lại khoảng trống mép `top_shelf_h >= 45 mm` trên dải dài hơn `40%` tấm, ưu tiên thử thêm phương án `dual_lane_horizontal_split` dùng phần `top_shelf_h` để đặt dải mảnh phụ có chiều cao `<= top_shelf_h - safe_gap` (tránh tình trạng `set_000239` chỉ nhét 550 mm đầu rồi bỏ trống 2.600 mm phía sau).
3. Kiểm thử:
   - Chạy kiểm chứng trước/sau trên `set_000339`, `set_000239`, `set_000728`, `set_000831`, `set_000087` và toàn bộ 35 bài có `max_edge_gap >= 30 mm`.
   - Chạy `regression_gate.py` trên `strat120` để đảm bảo không làm giảm các bài đang hưởng lợi từ dải trần thẳng (`waistbands`/`plackets` đặc).

---

## 4. Pha P2: Xử lý điểm yếu mãn tính và tính tái lập (`v13.4b/c`)

### F7. Cải thiện tỷ lệ tìm nghiệm `n + 1` khi dư đuôi phải hoặc biên răng cưa sâu (D2, S6, S2)

Cần thực hiện bước chẩn đoán trước khi sửa:
- Đọc log `FABRIC_NEST_TRACE=1` từ bước F4 trên 7 file D2 (`set_000481`, `119`, `741`, `487`, `837`, `315`, `439`) và 5 file biên răng cưa nặng nhất (`set_000792`, `087`, `760`, `482`, `674`) để xác định chính xác Stage 1D không thử được tổ hợp xoay `90°` hay Stage 2 (SparrowNG) kẹt ở bước co giãn `n + 1`.

Hướng sửa theo hai mũi nhọn:
1. Bổ sung pha ghép bộ cuối xoay trực giao vào `tail_box_appender` ([constructive.rs](file:///e:/Hackathon/fabric-nest/src/solver/constructive.rs#L2530)) *(đính chính v13.5: dòng 2530 là test `tail_box_appender_packs_mixed_rotated_set_into_right_slack`; hàm thật là `try_append_sets_into_tail_and_cavities`, `constructive.rs:452`)*: khi `L - used_max_x >= 0,70 * (used_max_x / n)` (111 bài) hoặc biên phải răng cưa `frontier_void_sets >= 0,50` (26 bài), trích hộp tự do bên phải `[used_max_x - lookback, L] × [0, W]` (gồm cả phần răng cưa đang lõm) và thử xếp 1 bộ hoàn chỉnh với góc xoay trực giao `90°` so với hướng lưới chính (tái hiện đúng cách `v7v9` thắng `set_000481`).
2. Giảm khe chuyển vùng S2 (`150` file có khe sụt `>= 10` điểm % giữa lõi, nặng nhất `set_000056` sụt `29,7` điểm %): trong Stage 1C (`pack_lattice_for_n`), cộng chi phí khe nối ước lượng giữa hai dải kế tiếp (dựa trên hình học biên phải thực tế của dải trước thay vì một đường thẳng `prev_max_x`) và cho phép dải sau dịch trái ăn vào biên răng cưa của dải trước bằng `SpatialIndex` đã có.

Tiêu chí nghiệm thu: giải thêm được `>= 3/7` bài trong nhóm D2 và giảm tỷ lệ `frontier_void_sets >= 0,50` mà không làm tăng tổng thời gian Stage 1 quá `15%`.

---

### F8. Cải thiện nhóm `n` nhỏ nhiều loại mảnh và xóa lỗ lặp cứng ở siêu khối (D4, S5)

Vị trí: [super_tile.rs](file:///e:/Hackathon/fabric-nest/src/solver/super_tile.rs) và [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs).

Hai khuyết điểm quan sát trên ảnh SVG:
- Nhân bản khuôn khối cứng (`set_000230` chép 6 khối 1-bộ, `set_000340` chép 4 khối 4-bộ): mọi hốc trong khối gốc bị lặp nguyên `k` lần. Riêng `set_000230`, bước nhét mảnh nhỏ sau nhân bản dồn toàn bộ mảnh nhỏ của bộ 3–6 sang lấp hốc của bộ 1–2, bỏ trống nguyên hốc cùng vị trí ở bộ 4–6.
- Nhóm `GiantMacroLowN` (`187/257` bài `< 80%`) và holdout `low_n_many_types` (`29/30` bài `< 80%`) có kích thước mỗi bộ lớn, thiếu rất ít chiều dài là mất trọn `+1` bộ (`+5` đến `+10` điểm `util`).

Hướng sửa:
1. Sau khi nhân bản chu kỳ trong `super_tile.rs`, mở khóa ranh giới giữa các khối bản sao và chạy một pha dịch trái liên khối (inter-tile compaction) để hai khối kế tiếp ăn khớp lồi-lõm vào nhau thay vì tách bằng đường thẳng bao chữ nhật.
2. Khi dùng nghiệm siêu khối làm hạt giống cho Stage 2 ở bài `n <= 12`, giữ lại các mảng lớn nhưng giải phóng các mảnh nhỏ (`area < 5% set_area`) để SparrowNG phân bổ đều vào các hốc trên toàn bộ tấm thay vì dồn một đầu.
3. Đo trên cả `train` (`GiantMacroLowN`) lẫn `holdout` (`low_n_many_types`) để chắc chắn cải thiện tổng quát, không học tủ tập `train`.

---

### F9. Kiểm soát tính không tất định ở Stage 2 khi cố định `--seed` (D5)

Vị trí: [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs#L39-L46), [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs#L1144-L1175), [sparrow.rs](file:///e:/Hackathon/fabric-nest/src/solver/sparrow.rs#L1467-L1471).

Nguyên nhân: nhiều worker song song dùng `Instant::now()` để ngắt vòng lặp và cùng đua cờ `found_valid` / `epoch_stop` / `fit_found`. Thứ tự worker về đích phụ thuộc lịch chạy OS, gây lệch `±1` bộ trên `3/120` file (`~25/1.000` file) dù cùng commit và cùng `--seed 42`.

Thiết kế sửa (không làm chậm đường chạy thi đấu):
1. Trong `lat_seed_pack` (`sparrow.rs:1144-1175`): vẫn chạy song song các biến thể, nhưng khi gom `cands` luôn sắp xếp theo `(used_max_x, variant_id)` để thứ tự hạt giống truyền xuống Stage 2 không phụ thuộc thứ tự hoàn tất luồng.
2. Thêm cờ CLI tùy chọn `--deterministic` (mặc định tắt để giữ nguyên tốc độ thi đấu theo wall-clock): khi bật, tắt ngắt sớm bất đồng bộ theo `found_valid` giữa chừng vòng lặp và chạy theo ngân sách số vòng đánh giá cố định (thay vì `Instant::now()`), rồi chọn nghiệm thắng theo `(n desc, used_max_x asc, worker_id asc)`.
3. Giữ nguyên quy trình `stat_gate` (`>= 3` lượt) cho mọi đánh giá benchmark ở chế độ mặc định.

---

## 5. Pha P3: Nâng cấp công cụ hiển thị SVG và đo tự động (K7 + Giám sát)

### F10. Sửa `tools/render_svg.py` và thêm 6 chỉ số hình học `1 mm/px` vào `tools/floor_report.py`

1. Sửa [render_svg.py](file:///e:/Hackathon/tools/render_svg.py#L9-L60):
   - Sửa chiều cao khung hình thành `height = round(1600 * vh / vw)` (`416` cho tấm `6000 × 1500` thay vì `440`) để loại bỏ sai tỷ lệ khung hình ở `1.000/1.000` file.
   - Nâng `font-size="48"` (hiển thị `~12,6 px` ở chiều rộng `1600 px`, đọc được rõ ở zoom `100%`), nâng `pad = 80.0` cho dải tiêu đề, và thêm `util=XX.XX% | used_max_x=XXXX.X mm` ngay trên dòng tiêu đề.
   - Nâng `stroke-width="1.8"` để nét biên đủ rõ (`~0,5 px` không mất nét).
   - Kẻ vạch dọc màu đỏ đứt nét tại `x = used_max_x` và ghi nhãn chiều dài đuôi trống `tail = XXX mm`.
   - Xử lý `15.179` cặp va chạm màu khác bộ liền kề (`742` file): thêm tham số `--color-by {set,piece,graph}` (mặc định tô màu đồ thị kề theo `set_id` hoặc tô theo `piece_id` khi soi cấu trúc lưới).
   - Nếu xuất ảnh chẩn đoán đưa vào tài liệu trong repo, lưu vào `docs/images/` hoặc `analysis_v13_4_svg/` (không trỏ đường dẫn tuyệt đối ngoài repo).

2. Bổ sung 6 chỉ số hình học tự động vào [floor_report.py](file:///e:/Hackathon/tools/floor_report.py) (chạy trên JSON nghiệm ở độ phân giải `1 mm/px`, tránh sai số bịt khe `1 mm` của lưới `3 mm/px`; *đính chính v13.5: đã làm bằng phép đo chính xác trên đa giác, không dùng lưới, xem `tools/layout_metrics.py`*):
   - `arc_hstack_rate`: tỷ lệ bài mảnh cong dùng chế độ cột chồng ngang `H_stack` (theo dõi trực tiếp S0).
   - `drop_last25`: hiệu mật độ phủ giữa `75%` đầu và `25%` cuối của `[0, used_max_x]` (theo dõi S1).
   - `min_window`: mật độ nhỏ nhất trong 20 cửa sổ dọc trục X và `max_seam_dip` trong lõi (theo dõi S2).
   - `edge_band_drop` (dải 40 mm mép trên/dưới so với lõi) và `max_edge_gap` (độ hở liên tục trung vị dọc `[0, 80% used_max_x]`, theo dõi S3).
   - `bounded_void_r_max`: bán kính đường tròn nội tiếp lớn nhất trong lõi ở `1 mm/px` (tách rõ 2 số: `R_no_right` chặn 4 biên nhưng cho phép chạm mép trên/dưới và `R_strict_interior` kín hoàn toàn, theo dõi S4).

---

## 6. Thứ tự thực hiện và cổng kiểm duyệt

```mermaid
flowchart LR
  P0A["F1: router.rs stress_36"] --> P0D["F4: Đo cổng 20 luồng + sửa 3 báo cáo"]
  P0B["F2: main.rs --dir timeout & xóa file cũ"] --> P0D
  P0C["F3: mod.rs dự trữ 10k-100k"] --> P0D
  P0D --> GATEA["Chốt tag v13.4a"]
  GATEA --> P1A["F5: lattice.rs sửa H_stack + A/B 312 bài cong"]
  GATEA --> P1B["F6: lattice.rs sửa dải trần & mép ngang"]
  P1A --> GATEB["Chốt tag v13.4b"]
  P1B --> GATEB
  GATEB --> P2A["F7: đuôi phải & khe nối"]
  GATEB --> P2B["F8: low_n & siêu khối"]
  GATEB --> P2C["F9: --deterministic Stage 2"]
  P0D -. song song .-> P3["F10: render_svg.py & floor_report.py 1 mm/px"]
```

Tiêu chí đóng từng mốc:
- Mốc `v13.4a`: hoàn tất F1–F4; `stress_36 >= 8`, `adv_09 >= 25`, `0` file vượt `TL + 1 s` kể cả bài tổng hợp `60k–80k` mảnh, `--dir` pass trên CI, `stat_gate` 3 lượt trên máy 20 luồng không âm so với `2054139`.
- Mốc `v13.4b`: hoàn tất F5–F6 + F10; `arc_hstack_rate` phục hồi trên 312 bài mảnh cong, thu hồi đáng kể trên `pcs650` (xác nhận qua A/B 3 lượt cùng máy), giảm số bài `< 80%` và `max_edge_gap >= 30 mm` mà không hồi quy trên `holdout`/`stress`/`adversarial`.
- Mốc `v13.4c`: hoàn tất F7–F9; thu hồi thêm các ca `tail_ratio >= 1,0`, nâng hiệu suất nhóm `GiantMacroLowN` / `low_n_many_types`, và có chế độ `--deterministic` tái lập `0/120` lệch.

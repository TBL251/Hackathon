# Kết quả thực thi plan v13.5: P0 (đo nền) và P1 (phần làm được trên máy cục bộ)

- Ngày: 2026-12-18.
- Cơ sở: `feat/v13.4` @ `f0a5e76`. Code và công cụ ở commit `155e160`, tài liệu ở `c5aa7f7`, cả hai trên `feat/v13.5`. Các phần §7, §8 và đính chính (sửa lần 1) được thêm sau hai commit đó.
- *Sửa lần 1 (2026-12-18), theo bản đánh giá độc lập:* sửa nhãn `0f5c308` thành V6; chạy lại M-A bằng `stat_gate.py`; hạ trạng thái các mục chưa đủ tiêu chí đóng của plan.
- *Sửa lần 3 (2026-12-18):* đồng bộ với [report_v13_5_status.md](report_v13_5_status.md) (sửa lần 1): ghi lỗi tràn deadline của `TailFrontier`, cập nhật dòng M-D ở §1, §8 mục 4 và mục 8–9.
- Máy đo: máy cục bộ Windows, 12 luồng. Khác CI (4 vCPU) và máy thi (20 luồng).
- Plan: [plan_v13_5.md](plan_v13_5.md) rev 4.

## 1. Trạng thái

| Việc | Trạng thái | Kết quả chính |
|---|---|---|
| **P1-C1** `--dir` | **Xong** (sửa lần 2) | Từ chối khi thư mục ra trùng thư mục vào; xóa file ra cũ trước khi chạy; tiến trình cha có timeout. 10/10 test bin qua, gồm 2 test mới: `dir_mode_creates_missing_output_dir` và `dir_mode_timed_out_child_fails_with_empty_fallback` (con bị `wait_with_timeout` giết → `ExitCode::FAILURE` + nghiệm rỗng). **Lệch plan có chủ đích:** bước CI chạy 10 file `train` ở TL 3 s thay cho 20 file `strat120` ở TL 10 s. Bước này kiểm cô lập tiến trình con và verify, TL không đổi kết quả kiểm; bản theo plan tốn thêm khoảng 3 phút mỗi push. |
| **M-E** bộ đo | **Xong** (sửa lần 2) | `tools/layout_metrics.py` tự kiểm khớp (§3). `floor_report.py --report --sol-dir` in mục "Layout geometry" đủ 6 chỉ số; job `aggregate-report` của CI đã truyền `--sol-dir` và cài `shapely` (thiếu `shapely` thì mục này ghi "skipped", không chặn CI). |
| **M-C** bisect D1 | **Xong**, còn 2 việc nhỏ | Lỗi có từ `dc43f80` (V13). **Không phải hồi quy của v13.4** (§4). Chưa xác nhận SHA của V11.3_CI qua lịch sử workflow; `00b9e83` mới đo 1 lượt. |
| **M-F** đo C2 | **Đóng theo luật TL + 1 s**, có giới hạn | Bài 67.690 mảnh: tổng 104,9–105,7 s. **Không làm P1-C2.** Chưa đo ở 100k mảnh, chưa đo trên CI 4 vCPU (§5). |
| **M-D** trace | **Xong một phần** (18/138 file) | Stage 2 có hạt giống `n+1` rất gần `L` nhưng nén không xong (§6). **Thiếu:** `strat120`; số epoch Stage 2; worker thắng. Chỉ 1 lượt, 12 luồng. *(Sửa lần 3)* Trace theo worker trên 4 luồng đã làm ở §7c: `TailFrontier` / `SmartInSheet` không chạy trên ≤ 5 worker; `TailFrontier` được bật ở `7d5374c` (§7d). |
| **P1-V** `render_svg.py` | **Xong** (sửa lần 2) | Khung đúng tỷ lệ; tiêu đề 48; ghi `util`, `used_max_x`, `tail`; vạch `used_max_x`; nét 1,8. **Màu:** mảnh của một bộ trải gần hết tấm (bbox trung vị 5.835/6.000 mm), nên tô màu đồ thị kề theo bộ không giải được. Đã đổi sang mỗi bộ một màu riêng (hue bước góc vàng, 3 mức sáng): 60 bộ đầu không trùng màu nào. Chưa soi lại ảnh bằng mắt. |
| **P1-E** đính chính | **Xong** (sửa lần 2) | `report_v13_4_full_1000.md`, `report_v13_4a_ci.md` (gồm câu RAM dòng 66), `remediation_plan_v13_4.md` (3 chỗ: `cli.time_limit`; mốc đo `R` trên đa giác; link `constructive.rs#L2530` là test, hàm thật `try_append_sets_into_tail_and_cavities`). Sửa bằng ghi chú đính chính ngay tại chỗ. |
| CI | **Xong**, đã chạy | Thêm bước `--dir` (10 file, TL 3); input `solver_ref` (build commit cũ để A/B); tập `pcs650_arc` (46 file). Run push `50138447924` xanh, gồm cả bước `--dir`. |
| **M-A** (CI + máy 20 luồng) | **CI đã chạy, thiết kế sai mốc**; máy 20 luồng **hoãn** | `0f5c308` là **V6**, không phải V9. V9 thật (`57dca4e`) cũng đã mất nhánh xoay vòng. Vì vậy M-A trên CI không trả lời được câu hỏi về S0 (§7). Phần chạy local hoãn theo §8 mục 3. |
| **M-B** (cổng v13.4a) | **Hoãn** | Cần máy 20 luồng (46 h máy). Chỉ chạy local khi chạy full trên GitHub CI có cải thiện đột phá (§8 mục 3). |

## 2. File đã đổi

| Commit | File | Thay đổi |
|---|---|---|
| `155e160` | `fabric-nest/src/main.rs` | P1-C1: `wait_with_timeout`; kiểm `canonicalize` sau `create_dir_all`; xóa file ra cũ; thêm 2 test, mở rộng 1 test |
| `155e160` | `tools/layout_metrics.py` (mới) | 7 chỉ số đo trên đa giác: S0, S1, S2, S3, S4, S6 |
| `155e160` | `tools/subset_pcs650_arc.txt` (mới) | 46 file `pcs650` có mảnh vòng cung |
| `155e160` | `tools/floor_report.py` | Thêm `--select pcs650_arc` |
| `155e160` | `tools/render_svg.py` | P1-V |
| `155e160` | `.github/workflows/ci_and_benchmark.yml` | Bước `--dir`; input `solver_ref`; lựa chọn `pcs650_arc` |
| `c5aa7f7` | `docs/report_v13_4_full_1000.md`, `docs/report_v13_4a_ci.md` | P1-E |
| `c5aa7f7` | `docs/plan_v13_5.md`, `docs/report_v13_5_p0.md`, `docs/report_v13_4_full_test_defects.md` | Plan rev 4, báo cáo này, báo cáo khuyết điểm (sửa lần 4) |
| `c5aa7f7` | `docs/plan_v13_4.md`, `docs/remediation_plan_v13_4.md`, `docs/report_v13_4_svg_visual.md` | Tài liệu của người khác, commit nguyên trạng |

`layout_metrics.py` đã nối vào CI ở `6ff63ee`: job `aggregate-report` cài `shapely`, rồi gọi `floor_report.py --sol-dir` để in mục hình học S0–S4.

## 3. M-E: tự kiểm bộ đo trên 1.000 nghiệm `v13.4`

| Chỉ số | `layout_metrics.py` | Mốc so sánh |
|---|---:|---:|
| `drop_last25` trung bình / số file ≥ 0,10 | 0,0629 / 209 | 0,063 / 209 (report §6) |
| Số file có cửa sổ thưa nhất nằm ở 1/4 cuối | 884 | 884 |
| `min_window < 0,60` | 292 | 292 |
| `bounded_void_r_max` trung vị / số file ≥ 50 mm | 48,6 / 461 | 48,6 / 461 |
| `frontier_void_sets ≥ 1` | 62 | 62 |
| Bài có mảnh cong | 312 | 312 (độc lập) |
| `max_edge_gap ≥ 30` / `≥ 50` mm | 38 / 9 | 35 / 8 (độc lập); `239` đo được 95,3 mm, độc lập ghi 96 |

Thời gian: khoảng 2 phút cho 1.000 file trên 11 tiến trình.

## 4. M-C: D1 (`stress_36_n1_diagonal_long_beam`)

| Commit | Bản | `n` (105 s) |
|---|---|---|
| `f648d8d` | V11.3 (ứng viên; **chưa** đối chiếu SHA với lịch sử workflow của V11.3_CI) | 8 / 8 / 7 |
| `d62f1bb`, `7446997`, `0a9ec05` | V12 | 8, 8, 8 |
| `00b9e83` | V12 (commit cuối trước V13) | 7 (1 lượt) |
| **`dc43f80`** | **V13** | **4 / 4 / 4** |
| `2054139` | v13.2 | 4 / 4 / 4 |
| `f0a5e76` | v13.4a-rc | 4 / 4 / 4 |

- **Kết luận:**
  - D1 có từ commit lớn `dc43f80` (V13).
  - **D1 không chặn cổng `v13.4a`**, vì v13.2 cũng chỉ ra 4.
- **Trace cho thấy chỗ hỏng:**
  - Ở cả hai bản, Stage 1 đều ra 3.
  - Ở `00b9e83`, Stage 2 nâng 4 → 8 trong khoảng 0,7 s (`evals/s` từ 0,05 đến 7,2 triệu), rồi dừng ở `n = 9`.
  - Ở `f0a5e76`, Stage 2 lên 4 ngay lập tức, rồi kẹt ở `n = 5` suốt 104,7 s với **`evals/s = 0`**.

  Nghĩa là trên bài này, các worker Stage 2 của V13 **không chạy vòng đánh giá nào**. Ở bài bình thường thì không như vậy: bài M-F có khoảng 10–30 nghìn lượt/s, 18 file M-D có khoảng 120–300 nghìn lượt/s.
- **Hệ quả cho P2-D1:**
  - Gốc nằm ở Stage 2 của V13, khi gặp mảnh dài hơn tấm: worker có thể không dựng được trạng thái hoặc bị gán sai loại.
  - Sửa cửa sổ góc của đường tắt chỉ là phần phụ.
  - Bước tiếp theo cần sửa code: thêm trace theo loại worker (`assign_worker_kind`, `sparrow.rs:1585`) để biết worker nào đang chạy mà không đánh giá.

## 5. M-F: C2 (dải 10k–100k mảnh)

Đề: `mf_70k.json`, gồm 5 loại mảnh nhỏ không đều, mỗi loại 1 mảnh trong 1 bộ. Nghiệm 13.538 bộ = 67.690 mảnh, đều VALID.

| Lượt | `t_select_final` | `t_reconcile` | `t_write` | `total_elapsed` |
|---|---:|---:|---:|---:|
| 1 | 0,151 s | 0,008 s | 0,053 s | 105,18 s |
| 2 | 0,149 s | 0,008 s | 0,053 s | 105,69 s |
| 3 | 0,152 s | 0,007 s | 0,053 s | 104,93 s |

- `select_final` verify 2 ứng viên mất khoảng 0,15 s, tức khoảng **1,1 µs/mảnh mỗi lần verify**. Con số này nhỏ hơn khoảng 4 lần hằng số 4,24 µs/mảnh mà WP-A2 đã giả định. Rủi ro C2 trên lý thuyết đã bị đánh giá quá cao.
- Theo quy tắc của plan, **C2 đóng, không sửa P1-C2**.
- Lượt 2 vượt TL 0,69 s, vẫn dưới mốc +1 s. Nguyên nhân không nằm ở hậu kỳ (hậu kỳ tổng khoảng 0,21 s), nên Stage 2 đã trả quyền muộn hơn `post_solve_deadline` khoảng 0,5–0,8 s.
- **Giới hạn của phép đo (sửa lần 1):**
  - `mf_70k.json` nằm ở scratchpad, không có trong repo, nên không tái lập được.
  - Đo ở 67.690 mảnh, chưa tới trần 100.000. Mảnh là đa giác nhỏ, ít đỉnh.
  - Đo trên máy cục bộ 12 luồng với 2 ứng viên verify. Chưa đo trên CI 4 vCPU.
  - Vì vậy C2 đóng **theo luật của plan**, không phải đóng hoàn toàn. Nếu Chung kết có đề trên 70k mảnh thì cần đo lại.

## 6. M-D: trace 18 file trọng điểm (`f0a5e76`, 12 luồng, 1 lượt)

| File | Nhóm | CI 4 vCPU | **12 luồng** | Stage 1 xong lúc | Hạt giống `n+1` (`ladder best`) | Vượt `L` |
|---|---|---:|---:|---:|---:|---:|
| `481` | D2 | 14 | **15** | 21,1 s | 6.154,7 → 15 đạt | +2,6% |
| `741` | D2 | 12 | **13** | 21,1 s | 6.097,6 → 13 đạt | +1,6% |
| `487` | D2 | 12 | **13** | 23,6 s | 6.084,5 → 13 đạt | +1,4% |
| `837` | D2 | 17 | **18** | 15,7 s | 6.028,7 → 18 đạt | +0,5% |
| `119` | D2 | 15 | 15 | 16,3 s | 6.042,4, không nén được | +0,7% |
| `315` | D2 | 16 | 16 | 16,9 s | 6.181,7, không nén được | +3,0% |
| `439` | D2 | 21 | 21 | 14,4 s | 6.124,9, không nén được | +2,1% |
| `926` | S1 / `pcs650` | 32 | 32 | 16,7 s | `n = 33`: **6.003,7**, không nén được | **+0,06%** |
| `792` | răng cưa | 30 | 30 | 13,6 s | **6.014,3**, không nén được | **+0,24%** |
| `482` | răng cưa | 29 | 29 | 17,5 s | 6.074,1, không nén được | +1,2% |
| `709` | S1 / `pcs650` | 27 | 27 | 17,6 s | 6.134,9, không nén được | +2,2% |
| `797` | S1 / `pcs650` | 31 | 31 | 13,5 s | 6.134,1, không nén được | +2,2% |
| `547` | S1 / `pcs650` | 26 | 26 | 15,5 s | 6.185,7, không nén được | +3,1% |
| `087`, `760`, `674`, `339`, `239` | S2 / S3 | — | bằng CI | 8,9–15,9 s | 6.165–6.334, không nén được | +2,8–5,6% |

Đọc kết quả. Đây là 1 lượt; nhiễu khoảng 2,5% số file, nên 4/7 file cùng tăng là vượt nhiễu.
1. **D2 có một phần do phần cứng.** Ở 12 luồng, 4/7 file D2 tăng thêm 1 bộ (`481`, `741`, `487`, `837`). Các file này có hạt giống `n+1` chỉ dài hơn `L` 0,5–2,6%.
2. **Nhóm `pcs650` nặng nhất (`709`, `797`, `547`, `926`) không tăng ở 12 luồng.** Giả thuyết "chỉ do phần cứng" của D3 yếu đi, nhưng chưa bị bác: 12 luồng vẫn khác 20 luồng. M-A trên máy 20 luồng vẫn cần chạy.
3. **Nút thắt là bước nén `n+1`, không phải bước sinh hạt giống.**
   - `926` có hạt giống chỉ dài hơn tấm **3,7 mm**, `792` hơn **14,3 mm**. Stage 2 vẫn không nén nổi sau 80–91 s, với khoảng 180–300 nghìn lượt/s.
   - Phần chồng lấn khi ép mấy mm cuối nằm ở biên phải. Đây đúng là bài toán cục bộ mà **BT1 nhắm tới**: khóa lõi, chỉ giải lại vùng phải. Ưu tiên BT1 nâng lên ngang P2-S0.
4. **Stage 1 chiếm 9–24 s** (9–23% ngân sách). Đây là dư địa cho BT3.

## 7. M-A bước 1: 46 file `pcs650_arc` trên CI (3 build × 3 lượt, TL 105 s)

Mỗi build có 3 run:

| Build | Run |
|---|---|
| `0f5c308` | `50138472988`, `50138485270`, `50138499241` |
| `5fc68b0` | `50138514361`, `50138527401`, `50138538398` |
| `f0a5e76` | `50138554362`, `50138567482`, `50138580544` |

Số `n` lấy từ log, vì shard lỗi thì không upload artifact. Mỗi file lấy trung vị 3 lượt. Kiểm định là sign test hai phía.

| Build | Σ trung vị `n` | Σ từng lượt | Dòng FAIL | Thời gian p50 / max | File dao động giữa 3 lượt |
|---|---|---|---|---|---|
| `0f5c308` (**V6**) | 1.282 | 1.286 / 1.281 / 1.281 | 0 | 98,2 / 105,0 s | 17 |
| `5fc68b0` | 1.075 | 1.140 / 1.055 / 1.078 | **20** | 83,0 / 105,6 s | 11 |
| `f0a5e76` (v13.4) | **1.294** | 1.297 / 1.294 / 1.294 | 0 | 105,1 / 105,2 s | **4** |

| So sánh | Tập file | Bên trái hơn / kém | Σ chênh | p |
|---|---|---|---|---|
| `0f5c308` vs `f0a5e76` | 46 | 6 / **16** | **−12** | 0,052 |
| `0f5c308` vs `5fc68b0` | 38 (bỏ 8 file `5fc68b0` FAIL) | 18 / 2 | +23 | < 0,001 |
| `5fc68b0` vs `f0a5e76` | 38 | 0 / 26 | −31 | < 0,001 |

Metric hình học từ `tools/layout_metrics.py`, lượt 1 của mỗi build, 46 file:

| Metric | `0f5c308` (trung vị / TB) | `f0a5e76` (trung vị / TB) |
|---|---|---|
| `arc_hstack_rate` | 0,000 / 0,055 | 0,041 / 0,073 |
| `drop_last25` | 0,116 / 0,130 | 0,124 / 0,129 |
| `bounded_void_r_max` (mm) | 44,2 / 49,0 | 40,8 / 44,0 |

Kiểm định lại bằng `tools/stat_gate.py` (sửa lần 1). Trước đây mình dùng sign test hai phía tự viết, cho p = 0,052. `stat_gate` cho kết quả sau:

| Before → After | `D` | `B` (`B_pair` / `B_var` / `B_boot`) | `k+` / `k-` | p một phía | Kết quả |
|---|---|---|---|---|---|
| `f0a5e76` → `0f5c308` | −12 | 4 (3 / 3,06 / 4) | 6 / 16 | 0,026 | **FAIL**: V6 kém v13.4 có ý nghĩa |

Đọc kết quả (sửa lần 1; bản trước gọi nhầm `0f5c308` là V9):
1. **`0f5c308` là V6, không phải V9.**
   - Thứ tự trong `git log`: `0f5c308` (12/12) < `027aff2` (V7) < `5fc68b0` (V9 chiral) < … < `57dca4e`.
   - Solver cuối của V9 là `57dca4e`. Commit `64be715` chỉ đổi tài liệu. Giữa `57dca4e` và V10 (`214e1c3`) không có commit solver nào khác.
   - Run `49094183560` build `57dca4e` (`headSha`), nhưng đây là run kiểm chứng 45 bộ (22 bộ khó cộng 25 bộ phân tầng, theo `64be715:tasks/todo.md`). **Không phải** run 1.000 file cho ra con số `V9_CI = 18.701`. Run 1.000 file đó là `49149553345` (xem §7b).
   - Nhãn sai này có từ `plan_v13_5.md` §3 M-A. Plan đã yêu cầu tra lịch sử workflow để chốt SHA của V9_CI, nhưng mình chưa làm bước đó.
2. **Kết quả mới, lấy từ code: V9 thật cũng không có nhánh xoay vòng.**
   - `git log -S'ci + variant + band_pos'` chỉ trả về `a4fc5b1` (thêm) và `5fc68b0` (bỏ).
   - Đếm trên từng commit: `0f5c308`, `027aff2`, `ec7c92c` có nhánh này; `5fc68b0` và `57dca4e` không có.
   - Hệ quả: **S0, theo nghĩa "mất nhánh xoay vòng", nhiều khả năng không giải thích được D3** (v13.4 thua kho `v7v9`). **Điều kiện:** chỉ đúng **nếu** kho `v7v9` sinh từ `57dca4e`. Tên kho có cả `v7`, mà V7 (`ec7c92c`) vẫn còn nhánh xoay vòng. Nguồn của kho chưa xác nhận (§8 mục 3).
   - Ngoài ra, `k = 8` có từ V7: `ec7c92c:lattice.rs:1210` và `57dca4e:lattice.rs:1800` đều gọi `best_cells_for_spec(prep, spec_idx, 8, …)`. V6 (`0f5c308:lattice.rs:1086`) dùng `6`. Báo cáo khuyết điểm ghi "`k = 8/10` có từ `dd90e29`" chỉ đúng với `k = 10` của extended.
   - Nếu V9 xếp được nhiều `H_stack` hơn thì phải do đường khác. `build_arc_stack_brick` vẫn còn trong `f0a5e76` (`strip_pack.rs` và `strip_pack_v9.rs`), nên lý do không phải hàm bị xóa. Lý do có thể là tần suất thắng hoặc ngân sách của nhánh đó, hoặc số luồng. Đây mới là **giả thuyết**, chưa đo.
3. **M-A trên CI chỉ cho thấy:** V6 (còn nhánh xoay vòng, `k = 6`) kém v13.4 với `D = −12`, p = 0,026. Phép so này lẫn mọi thay đổi từ V6 tới v13.4, nên **không tách được S0**.
4. **Nhánh `5fc68b0` không dùng được.**
   - Panic ở `spatial.rs:148` ("index out of bounds: the len is 548 but the index is 548"). Lỗi tái hiện trên máy cục bộ với `set_000195`; 8/46 file ra `n = 0`.
   - Diff `0f5c308..5fc68b0` dài 6.453 dòng, qua 6 file solver.
5. **`arc_hstack_rate` chỉ đo 1 lượt mỗi build** (V6 0,055 so với v13.4 0,073). Chỉ dùng làm tham khảo.
6. **Quyết định:**
   - Chưa đủ căn cứ để hạ hay nâng P2-S0.
   - Muốn đo S0 thì làm A/B trực tiếp: bản vá `try_indices` / `H_stack` đặt trên nền `f0a5e76`, so với `f0a5e76`, trên 312 bài mảnh cong, 3 lượt, dùng `stat_gate`. Không dùng commit lịch sử.
   - Muốn đo D3 (phần cứng) thì chạy `57dca4e` và `f0a5e76` trên máy 20 luồng, **không chạy `0f5c308`**.
   - BT1 vẫn ưu tiên cao theo §6. Tuy vậy, M-D còn thiếu trace `run_tail_frontier_worker` / `smart_insert_set_into_layout`.

## 7b. Mốc đối chứng `strat120` trên GitHub CI (sửa lần 2)

Mỗi build 3 lượt, TL 105 s, runner 4 vCPU. Với lượt `full`, chỉ lấy 120 file `strat120`. Mọi lượt đều 120/120 OK, thời gian tối đa 105,0–105,3 s. Hai run V9 `50157448408`, `50157470552` báo `failure` chỉ vì bước "Enforce V11 per-stratum non-regression gate" của job aggregate, khi so 1 lượt V9 với mốc V9 cũ. Dữ liệu shard vẫn đủ.

| Build | Run | Σ `n` từng lượt |
|---|---|---|
| `f0a5e76` (v13.4) | `49957722045`, `50138447924` (`c5aa7f7`, cùng solver), `49957745936` (`full`) | 2.508 / 2.508 / 2.507 |
| `2054139` (v13.2) | `49726268564`, `49726294206` (`full`), `50157511208` | 2.506 / 2.506 / 2.507 |
| `57dca4e` (V9) | `50157448408`, `50157470552`, `50157491002` | 2.495 / 2.487 / 2.498 |
| V9 cũ (`aa80def`, cùng solver `57dca4e`) | `49141407088`, `49149553345` (`full`) | 2.489 / 2.494 |

Kết quả `tools/stat_gate.py`:

| Before → After | `D` | `B` | `k+` / `k-` | Kết luận |
|---|---|---|---|---|
| V9 `57dca4e` → v13.4 `f0a5e76` | **+14** | 11 | 15 / 1 | **v13.4 hơn V9 vượt nhiễu** (`D > B`; p một phía cho phía tăng ≈ 0,0003). Dương ở mọi tầng: `pcs650` +6 (6/0), `mid80_85` +3, `low75` +2, `dense85` +2, `mid75_80` +1. Chỉ `set_000229` thua 1. |
| v13.2 `2054139` → v13.4 `f0a5e76` | +3 | 3 | 3 / 0 | Không âm. Chưa vượt nhiễu (`D = B`). |
| V9 cũ → V9 mới | +3,5 | 7 | 11 / 4 | Trong nhiễu. Runner CI ổn định giữa 12/12 và 18/12. |

Đọc kết quả:
1. **Trên CI 4 vCPU, v13.4 đã hơn V9 thật có ý nghĩa thống kê**, kể cả tầng `pcs650` (+6, 6/0). Vậy khoảng thua kho `v7v9` (D3) không xuất hiện khi chạy cùng phần cứng. Giả thuyết "phần cứng" của D3 mạnh lên.
2. **Mọi chỗ trong tài liệu ghi "−33 bộ `pcs650` so với V9" đều so với kho audit chạy trên máy khác.** Không được đọc con số này là hồi quy solver.
3. **v13.4 so với v13.2:** không âm (+3), đạt điều kiện "`strat120` × 3 lượt không âm" của cổng `v13.4a` trên CI. Cổng chính thức vẫn đo trên máy 20 luồng (M-B), và việc đó đang hoãn.
4. **Baseline 3 lượt** lưu ở `bench/v13_5_baseline/strat120_<sha>_r{0,1,2}.csv` cho `f0a5e76`, `2054139`, `57dca4e` (dựng từ log của các run trên; cột `peak_mb` để 0). Đây là mốc cho mọi bản vá solver sau này: `python tools/stat_gate.py --before-glob 'bench/v13_5_baseline/strat120_f0a5e76_r*.csv' --after-glob '<run mới>'`.
5. **V9_CI 1.000 file** là run `49149553345`, build từ `aa80def` (solver giống hệt `57dca4e`, diff 0 dòng).

## 7c. P2-D1: sửa gốc D1 (`722c09f`) và trace theo worker

**Gốc D1.** Từ `dc43f80` (V13), Stage 2 hỏi `should_route_worker_to_v13_bandit` (`router.rs`) trước khi gán `WorkerKind`.
- `stress_36` thuộc nhóm `FinalsOrSpecial` (nhiều hình chữ nhật) và không có hạt giống lattice.
- Với điều kiện cũ `w_id > 0 || !has_lattice_seed`, **cả 12/12 worker** bị đưa sang `V13Bandit`. Bandit chỉ chạy SparrowNG. SparrowNG kẹt với thanh dài bằng tấm và không đếm `evals`, nên trace báo `evals/s = 0`.
- Worker V12 `StripShrink` (worker đã giải bài này ở V12) không còn chạy.

**Sửa.**
- Chỉ đưa toàn bộ worker sang bandit khi có vùng lỗi (`defect_area_ratio > 0`).
- Nếu không có vùng lỗi và không có hạt giống lattice:
  - ≤ 5 worker: giữ `w0` cho V12;
  - ≥ 6 worker: chỉ `w % 5 ∈ {1, 4}` sang bandit, để giữ dải slot `StripShrink`.
- Trường hợp có hạt giống lattice hoặc có vùng lỗi: không đổi.
- Thêm trace theo worker (`kind`, thời gian chạy) dưới `FABRIC_NEST_TRACE`.

**A/B cục bộ** so với `6ff63ee`: 72 file `stress` + `adversarial`, TL 10 s. Mọi file hợp lệ, không file nào giảm do bản sửa.

| Luồng | `stress_36` | Khác |
|---|---|---|
| 4 | 4 → **8** | `stress_16` +1, `adv_09` +1 |
| 12 | 4 → **8** (TL 105 s cũng 8) | `adv_09` +1 |

- `adv_02` (11.565 ↔ 3.996) là nhiễu. Stage 1 của bài này không tất định trên **cả hai** binary và dừng ở Stage 1, chưa vào Stage 2. Đây là khuyết điểm riêng, chưa sửa.
- `stress_44` (57 → 55) là nhiễu: bài này thuộc `CrystalBand`, không đi qua nhánh đã sửa.

**`stat_gate` trên CI** (`strat120` × 3, run `50203592912`, `50203605055`, `50203617011`; tổng 2.506 / 2.505 / 2.509), so với `f0a5e76`:

| `D` | `B` | `k+` / `k-` | p | Kết quả |
|---|---|---|---|---|
| −3 | 3 | 0 / 3 | 0,125 | **PASS**, trong nhiễu |

- Ba file giảm 1 bộ ở trung vị: `147`, `175`, `564`.
- Cả ba đều có hạt giống lattice (`w0 = LatticeSeed`), nên không đi qua nhánh đã sửa. Đây là nhiễu.
- `strat120` không đo được lợi ích của D1, vì không chứa bài dầm dài hơn tấm. Phép đo này chỉ chứng minh bản sửa không thụt lùi.
- CSV lưu ở `bench/v13_5_d1/strat120_722c09f_r{0,1,2}.csv`. **Đây là baseline mới cho bước BT1.**

**Trace M-D** (4 luồng như CI, TL 30 s) trên 7 file D2 (`481`, `741`, `487`, `837`, `119`, `315`, `439`) và 4 file S1 (`926`, `709`, `797`, `547`):
- Trên cả 11 file, Stage 2 chỉ chạy 4 loại worker: `LatticeSeed` (`w0`, đôi khi cả `w2`), `V13Bandit` (`w1`), `JostleLns` (`w2`) và `Compress` (`w3`).
- **`TailFrontier` (`run_tail_frontier_worker`) và `SmartInSheet` (`smart_insert_set_into_layout`) không chạy lần nào.**
  - Ở nhánh ≤ 5 worker của `assign_worker_kind`, `TailFrontier` chỉ nằm ở nhánh `_`.
  - Nhánh đó không bao giờ tới được khi `w3` đã là `Compress` (`base_n ≥ 4`).
- Hệ quả cho BT1:
  - Trên CI, cơ chế "giải lại vùng phải" có sẵn duy nhất đang chạy là nhánh `SeamTailExcavate` trong `V13Bandit` (1 worker).
  - Trước khi nới ngưỡng 650, nên thử cho `TailFrontier` một slot trên máy ≤ 5 worker, vì code đã có sẵn nhưng đang không chạy.

## 7d. BT1 bước 1: slot `TailFrontier` trên ≤ 5 worker (`7d5374c`)

**Sửa.** Ở nhánh ≤ 5 worker của `assign_worker_kind`, bỏ nhánh `2 if use_lat => LatticeSeed`. Nhánh này lặp lại `LatticeSeed` của `w0`, nên `w2` nay rơi xuống `TailFrontier`.
- Trace cục bộ (4 luồng, TL 30 s, 1 lượt): `TailFrontier` đã chạy trên `926`, `709`, `797`, `547`.
- `709` tăng 27 → 28; ba file còn lại bằng nhau.
- File D2 có `JostleLns` ở `w2` không bị ảnh hưởng.

**`stat_gate` trên CI** (TL 105 s, 3 lượt mỗi bên; mọi file OK; `tmax` 105,45 s / 105,62 s). *(Sửa lần 3)* `tmax` dưới TL + 1 s nhưng số lượt `> 105,2 s` tăng từ 2/360 lên 61/360 (`strat120`) và từ 1/138 lên 60/138 (`pcs650_arc`): lỗi tràn deadline của `TailFrontier`, xem [report_v13_5_status.md](report_v13_5_status.md) §4.4.

| Tập | Run | Tổng | Mốc so sánh | `D` | `B` | `k+` / `k-` | Kết quả |
|---|---|---|---|---|---|---|---|
| `strat120` | `50233544204`, `50233555975`, `50233566416` | 2.510 / 2.507 / 2.510 | `722c09f` (2.506 / 2.505 / 2.509) | **+3** | 4 | 3 / 0 | PASS, lợi trong nhiễu |
| `pcs650_arc` | `50233578368`, `50233589161`, `50233600812` | 1.301 / 1.296 / 1.294 | `f0a5e76` (1.297 / 1.294 / 1.294) | +1 | 4 | 3 / 2 | PASS, trong nhiễu |

- Theo tầng `strat120`: `low75`, `pcs650`, `dense85` mỗi tầng +1; không tầng nào giảm.
- `pcs650_arc` so với `f0a5e76` (v13.4), không phải `722c09f`, vì chưa có lượt `pcs650_arc` nào của `722c09f`.
- **Giữ bản sửa.** Không thụt lùi, xu hướng dương, nhưng chưa vượt ngưỡng nhiễu.
- CSV: `bench/v13_5_bt1/{strat120,pcs650_arc}_7d5374c_r{0,1,2}.csv`; mốc `pcs650_arc` ở `bench/v13_5_baseline/pcs650_arc_f0a5e76_r{0,1,2}.csv`.

## 7e. Lớp 1a: gom chia slot Stage 2 về `plan_stage2_roster` (giữ nguyên hành vi)

- `plan_stage2_roster(&RosterCtx) -> Vec<Stage2Slot>` (`sparrow.rs`) là chỗ duy nhất quyết định mọi slot: hỏi router V13 trước, rồi mới gán `WorkerKind`.
- `should_route_worker_to_v13_bandit` nay nhận `group` và `has_defects` thay vì `SetProfile`, nên roster là hàm thuần, test được.
- Trace mới `[trace] roster n=… epoch=… group=…: [...]` in cả roster đầu mỗi level/epoch.
- Test `stage2_roster_matches_snapshot` khóa 140 tổ hợp (`num_workers` ∈ {1, 4, 8, 12, 20} × 6 nhóm × có/không lattice × có/không defect × epoch 0/1). Đây là ảnh chụp hành vi **hiện tại**. Lớp 1b sẽ sửa snapshot có chủ đích.

**Xung đột slot thấy trong snapshot** (cố định `base_n = 20`, `prev_len = 0,9 L`; chữ cái: `B` bandit, `S` StripShrink, `L` LatticeSeed, `J` JostleLns, `C` Compress, `T` TailFrontier):

| Luồng | Trường hợp | Roster | Lỗi |
|---|---|---|---|
| 4 | 5 nhóm thường, có lattice | `LBJC` | Không còn `StripShrink` (trừ `CrystalBand` epoch 0: `LSJC`) |
| 4 | `FinalsOrSpecial`, không defect | `SBBB` / `LBBB` | Bandit chiếm cả `Compress` (`w3`) |
| 8 | `FinalsOrSpecial`, có lattice | `TBBBBSBB` | Mất `Compress` |
| 12 | `FinalsOrSpecial`, mọi trường hợp | `…B` ở slot cuối | Mất `Compress` |
| 20 | `FinalsOrSpecial`, mọi trường hợp | `…B` ở slot cuối | Mất `Compress` |
| 1 | 5 nhóm thường, epoch ≥ 1 hoặc không lattice | `B` | Không còn worker V12 nào |

- Router giữ `Compress` theo `reserved_compress` (1 slot; 2 khi ≥ 12 luồng). `assign_worker_kind` dùng công thức `n_compress` khác (theo `prev_len`, `regime`). Hai công thức này lệch nhau. Ví dụ: 12 luồng, `BalancedHetero` giữ 2 slot khỏi bandit nhưng chỉ 1 slot là `Compress`.
- Hai khẳng định còn lại của lộ trình đã kiểm trong code:
  - `stage1_soft_cap` (`mod.rs:2002`) chỉ cắt các probe 1A/1B/1D còn ≤ 0,8 s; không có trần cho `1C + 1E`.
  - Bandit ghi `winner` theo kiểu "ai khóa trước thì thắng" (`sparrow.rs`, khối `shared.winner.lock()`).
- Chưa A/B trên CI, vì 1a không đổi hành vi. A/B `strat120` × 3 sẽ chạy sau Lớp 1b.

## 7f. Lớp 1b: bandit không được lấy slot lõi của V12

**Sửa** (`plan_stage2_roster`, `should_route_worker_to_v13_bandit`):
- Roster tính `WorkerKind` của mọi slot trước. Sau đó bandit chỉ lấy những slot router xin mà **không được bảo vệ**.
- Slot được bảo vệ:
  - mọi slot `Compress` (chỉ còn một công thức: `n_compress` trong `assign_worker_kind`);
  - `LatticeSeed` đầu tiên;
  - `StripShrink` đầu tiên khi không có hạt giống lattice.
- Router bỏ `reserved_compress` (công thức `Compress` thứ hai).
- 1 worker: epoch 0 luôn chạy V12 (`TailFrontier`); bandit từ epoch 1. Trước đây bandit chạy ngay từ epoch 0 khi không có tinh thể rất gần.
- Bài có vùng lỗi (`defect_area_ratio > 0`): giữ nguyên cách chia của router. Worker V12 trong `sparrow.rs` không đọc vùng lỗi.
- Router vẫn chọn slot bằng phép chia dư. 1b chỉ thêm lớp bảo vệ, chưa thay bằng danh sách ưu tiên đầy đủ.

**Test bất biến** `stage2_roster_keeps_core_v12_slots`:
- Quét `num_workers` ∈ {1, 4, 8, 12, 20} × 6 nhóm × lattice × epoch × `base_n` ∈ {2, 6, 20} × `prev_len` ∈ {0,83; 0,9; 0,98} L, bỏ các ca có vùng lỗi.
- Các bất biến được kiểm:
  - không roster nào toàn bandit (1 worker: epoch 0);
  - số slot `Compress` đúng bằng số `assign_worker_kind` lập;
  - có ít nhất 1 `Compress` khi `base_n ≥ 4` và ≥ 6 worker;
  - có `LatticeSeed` khi có lattice, có `StripShrink` khi không có lattice;
  - trên 4 và 20 luồng luôn có slot bandit, trừ guard `CrystalBand` epoch 0 trên 4 luồng.

**Thay đổi roster** (snapshot `base_n = 20`, `prev_len = 0,9 L`):

| Luồng | Thay đổi |
|---|---|
| 1 | 5 nhóm thường, không lattice, epoch 0: `B` → `T` |
| 4 (CI) | Chỉ `FinalsOrSpecial`: `SBBB` → `SBBC`, `LBBB` → `LBBC` |
| 8 | `FinalsOrSpecial` có lattice `TBBBBSBB` → `TBBBBSLC`. Một số nhóm không lattice trả slot `w4` từ `B` về `S`. |
| 12 / 20 | `FinalsOrSpecial` lấy lại `Compress`. Một số slot `L`/`S` đầu tiên trả về V12. Mỗi bên 1 slot đổi sang bandit, vì router không còn giữ 2 slot cuối: `CrystalBand` 12 luồng `w10`, `UltraDense650` 20 luồng `w18`. |

- Trên CI 4 luồng, chỉ bài `FinalsOrSpecial` không có vùng lỗi đổi hành vi. `strat120` có ít bài loại này, nên A/B `strat120` chủ yếu kiểm không thụt lùi.
- Các thay đổi ở 8/12/20 luồng chưa đo được trên CI.

**Kết quả `a33484d`:**

| Phép đo | Kết quả |
|---|---|
| CI `strat120` × 3 (`50248923387`, `50248948384`, `50248972477`) | Tổng 2.507 / 2.508 / 2.512; 120/120 OK; `tmax` 105,59 s |
| `stat_gate` so với `7d5374c` | **PASS**, `D = −1`, `B = 3`, `k+`/`k-` 0/1 |
| CI stress 52 file, 3 s/file (run push `50248910545`) | `stress_36` = 6, bằng `7d5374c` |
| Cục bộ 72 file `stress` + `adversarial`, 4 luồng, TL 10 s | Mọi file hợp lệ. Lệch ±1 ở `stress_16` và `stress_28` là nhiễu (chạy lại 3 lượt chồng nhau). |
| `stress_36`, 4 luồng | **Thụt lùi ổn định.** `7d5374c`: TL 10 s 8/8/8/8, TL 30 s 8/8. `a33484d`: TL 10 s 7/8/7/7, TL 30 s 7/7. |

- **Gốc `stress_36`:**
  - Roster 4 luồng đổi `SBBB` → `SBBC`.
  - Ở `7d5374c`, mức `n = 8` được giải sau 1,44 s, nhờ có 3 worker bandit.
  - Ở `a33484d`, `w3 = Compress` chỉ rút chiều dài 5.998 → 5.994. Thanh chéo dài gần bằng tấm nên không rút được; không worker nào giải được `n = 8` trong 9,4 s.
- **Kết luận:**
  - Bất biến "luôn giữ `Compress` khi `base_n ≥ 4`" mâu thuẫn với bài D1.
  - `Compress` chỉ có ích khi layout còn rút ngắn được.
  - Cần chọn hướng trước khi sang Lớp 2.
- CSV: `bench/v13_5_l1/strat120_a33484d_r{0,1,2}.csv`.

## 8. Việc còn lại cần người dùng quyết định

1. ~~Commit và push~~: xong (`155e160`, `c5aa7f7` trên `feat/v13.5`).
2. ~~M-A bước 1 trên CI~~: xong (§7).
3. **Hoãn chạy local / máy thật 20 luồng (M-A 20 luồng và M-B):** chỉ chạy local khi bản mới **chạy full trên GitHub CI** (1.000 file) và đạt **cải thiện đột phá** so với các bản đã chạy trên GitHub CI (mốc `v13.4a-rc` 18.759, `V9_CI` 18.701 ở run `49149553345`; tham chiếu mốc đột phá ở `plan_v13_5.md` §0). Không chạy local khi mới chỉ đo `strat120` hoặc khi mức cải thiện trên full CI chưa đột phá. Khi chạy M-A 20 luồng sau này, dùng `57dca4e` (solver cuối của V9), **không chạy `0f5c308`** (§7b). Còn chưa xác nhận commit sinh kho `V9_audit` (`output_web/results_1000_Hackathon-v7v9`). Theo §7b, v13.4 đã hơn V9 trên CI (`D = +14 > B = 11`).
4. **A/B S0:** cần sửa code solver (vá `try_indices` / `H_stack` trên extended `22..31`). *(Sửa lần 3)* Nền A/B nay là commit mới nhất trên `feat/v13.5`, không còn là `f0a5e76`. Thứ tự việc theo [report_v13_5_status.md](report_v13_5_status.md) §12.
5. ~~Bổ sung M-D (trace theo worker)~~: xong cho 7 file D2 và 4 file S1 (§7c). Chưa trace toàn bộ `strat120`.
6. ~~Hoàn tất P1~~: xong (sửa lần 2).
7. ~~P2-D1~~: xong (`722c09f`, §7c). `stress_36` 4 → 8; `strat120` PASS (`D = −3`, `B = 3`).
8. ~~BT1 bước 1~~: xong (`7d5374c`, §7d). `strat120` `D = +3` (`B = 4`). Bước tiếp theo đổi theo lộ trình 4 lớp: gom chia slot Stage 2 (Lớp 1), khóa ngân sách Stage 1 (Lớp 2), khóa chọn nghiệm (Lớp 3), rồi mới tới BT1 bước 2 và P2-S0/S3 (Lớp 4). *(Sửa lần 3)* `7d5374c` gây lỗi tràn deadline `TailFrontier`, chưa vá.
9. **Lớp 1a / 1b** (`3d0b1a1`, `a33484d`, §7e–§7f): 1b làm `stress_36` 8 → 7. Thứ tự việc tiếp theo đã đổi theo bản đánh giá độc lập: sửa 1b hướng 1 + vá deadline `TailFrontier` trong 1 commit, rút gọn Lớp 2 / Lớp 3, rồi đi thẳng vào việc sinh điểm ([report_v13_5_status.md](report_v13_5_status.md) §12).

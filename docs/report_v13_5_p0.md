# Kết quả thực thi plan v13.5: P0 (đo nền) và P1 (phần làm được trên máy cục bộ)

- Ngày: 2026-12-18.
- Cơ sở: `feat/v13.4` @ `f0a5e76`. Các thay đổi đang nằm trong working tree, **chưa commit**.
- Máy đo: máy cục bộ Windows, 12 luồng. Khác CI (4 vCPU) và máy thi (20 luồng).
- Plan: [plan_v13_5.md](plan_v13_5.md) rev 4.

## 1. Trạng thái

| Việc | Trạng thái | Kết quả chính |
|---|---|---|
| **P1-C1** `--dir` | **Xong** (code + test) | Từ chối khi thư mục ra trùng thư mục vào; xóa file ra cũ trước khi chạy; tiến trình cha có timeout. 8/8 test bin qua. Chạy thử end-to-end 3 file đều VALID. `--dir A A/.` báo lỗi, file đề nguyên vẹn. |
| **M-E** bộ đo | **Xong** (`tools/layout_metrics.py`) | Tự kiểm trên `v13.4` khớp report §6 và báo cáo độc lập (§3). |
| **M-C** bisect D1 | **Xong** | Lỗi có từ `dc43f80` (V13). **Không phải hồi quy của v13.4** (§4). |
| **M-F** đo C2 | **Xong**: C2 đóng | Bài 67.690 mảnh: tổng 104,9–105,7 s ≤ TL + 1 s. **Không làm P1-C2.** (§5) |
| **M-D** trace | **Xong** trên 18 file | Stage 2 có hạt giống `n+1` rất gần `L` nhưng nén không xong (§6). |
| **P1-V** `render_svg.py` | **Xong** | Khung đúng tỷ lệ; tiêu đề 48 (khoảng 12,6 px); ghi `util`, `used_max_x`, `tail`; có vạch `used_max_x`; nét viền 1,8. **Chưa sửa** trùng màu giữa các bộ kề nhau. |
| **P1-E** đính chính | **Xong** | Thêm khối đính chính vào `report_v13_4_full_1000.md` và `report_v13_4a_ci.md`; sửa `WA`, câu "vượt rõ" và câu RAM. |
| CI | **Đã sửa workflow**, chưa chạy | Thêm bước `--dir` (10 file, TL 3); input `solver_ref` (build commit cũ để A/B); tập `pcs650_arc` (46 file). |
| **M-A** (CI + máy 20 luồng) | **Chờ** | Cần push nhánh và dispatch workflow. Cần máy 20 luồng. |
| **M-B** (cổng v13.4a) | **Chờ** | Cần máy 20 luồng (46 h máy). |

## 2. File đã đổi

| File | Thay đổi |
|---|---|
| `fabric-nest/src/main.rs` | P1-C1: `wait_with_timeout`; kiểm `canonicalize` sau `create_dir_all`; xóa file ra cũ; thêm 2 test, mở rộng 1 test |
| `tools/layout_metrics.py` (mới) | 7 chỉ số đo trên đa giác: S0, S1, S2, S3, S4, S6 |
| `tools/subset_pcs650_arc.txt` (mới) | 46 file `pcs650` có mảnh vòng cung |
| `tools/floor_report.py` | Thêm `--select pcs650_arc` |
| `tools/render_svg.py` | P1-V |
| `.github/workflows/ci_and_benchmark.yml` | Bước `--dir`; input `solver_ref`; lựa chọn `pcs650_arc` |
| `docs/report_v13_4_full_1000.md`, `docs/report_v13_4a_ci.md` | P1-E |

`layout_metrics.py` chưa nối vào CI vì cần `shapely`. Muốn nối thì thêm `pip install shapely` vào job `aggregate-report`.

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
| `f648d8d` | V11.3 (ứng viên) | 8 / 8 / 7 |
| `d62f1bb`, `7446997`, `0a9ec05` | V12 | 8, 8, 8 |
| `00b9e83` | V12 (commit cuối trước V13) | 7 |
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
- Lượt 2 vượt TL 0,69 s, vẫn dưới mốc +1 s. Nguyên nhân không nằm ở hậu kỳ (hậu kỳ tổng khoảng 0,21 s).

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

## 7. Việc còn lại cần người dùng quyết định

1. **Commit P1-C1 và các công cụ P0** lên một nhánh, ví dụ `feat/v13.5`. Chưa commit.
2. **M-A bước 1 trên CI:**
   - Cần push nhánh.
   - Sau đó dispatch workflow 3 lần với `subset = pcs650_arc`, `solver_ref` lần lượt là SHA đầy đủ của `0f5c308`, `5fc68b0`, `f0a5e76`.
   - Mỗi build cần chạy 3 lượt, tức 9 lần dispatch, mỗi lần khoảng 40 phút.
   - Đây là hành động ra bên ngoài (push, chạy CI), nên cần bạn đồng ý.
3. **M-A trên máy 20 luồng và M-B:** cần truy cập máy thi.

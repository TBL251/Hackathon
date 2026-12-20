# Báo cáo vấn đề tồn tại của phiên bản hiện tại (v13.6, `168ed5c`)

Ngày lập: 20/12/2026. Nguồn: số liệu CI và trace cục bộ trong `docs/report_v13_5_status.md` §17–§25, `bench/v13_6_*`, và kiểm tra trực tiếp mã nguồn, repo.

## Tóm tắt

| Mức | Số vấn đề | Vấn đề chính |
|---|---:|---|
| Nghiêm trọng | 2 | File `fabric-nest.exe` trong git là bản v13.2; chưa đạt ngưỡng mở máy thi (full thiếu 34 bộ) |
| Cao | 5 | Lợi chỉ ở nhóm dày đặc; nhóm ít bộ nhiều loại kẹt; 1A-pro lãng phí giờ; nhánh C1a bão hòa |
| Trung bình | 7 | Quá giờ ở TL ngắn; đua deadline `adv_02`; chưa đo trên máy thi; test nhạy thời gian |
| Đo lường, quy trình | 5 | Mốc 1 lượt; công cụ và dữ liệu phân tích nằm ngoài git |
| Kiến trúc, mã | 3 | Ngưỡng gắn với tấm 6000×1500; mục tiêu có trọng số đi đường riêng |
| Repo, tài liệu | 4 | Nhánh hơn `main` 124 commit; tài liệu ghi phiên bản cũ |

Số liệu hiện tại (CI 4 vCPU, TL 105 s): full 1.000 bộ **18.775** (util 80,75%, 398 bộ `< 80%`), `holdout` 2.125–2.126, `strat120` 2.510–2.512, `pcs650_arc` 1.304–1.306; 100% VALID; lâu nhất 105,26 s.

---

## A. Nghiêm trọng

### A1. Binary trong git không khớp mã nguồn
- `fabric-nest/target/release/fabric-nest.exe` được theo dõi có chủ ý (`.gitignore:5`, `CONTRIBUTING.md:69`), nhưng lần cập nhật cuối là commit `2054139` (16/12/2026, **v13.2**). Mã nguồn đã ở v13.6.
- Ai chạy file exe có sẵn trong repo (README mục "Cách 2", máy thi, người chấm) sẽ chạy bản cũ, không có các cải tiến từ v13.3 đến v13.6.
- File exe trong thư mục làm việc là bản build cục bộ (đang `M`), theo luật đội không được commit.
- **Hướng xử lý:** đội build bản chính thức bằng toolchain `stable-x86_64-pc-windows-gnu`, chạy test, rồi mới commit binary.

### A2. Chưa đạt ngưỡng mở máy thi 20 luồng (plan v13.6 §6)

| Cổng | Ngưỡng | Hiện tại | Đạt |
|---|---|---|---|
| Full 1.000 bộ | `≥ 18.809` (+50 so với `f0a5e76`) | 18.775 (+16) | Không, thiếu 34 |
| `strat120` × 3 so với `f0a5e76` | `D > B` | `D = +2`, `B = 3` | Không |
| `holdout` | không âm | 2.125 / 2.126 so với 2.125 | Có |
| `adversarial` | `adv_02 ≥ 11.565`, `adv_09 ≥ 25` | 11.565, 26 | Có |
| Thời gian | 0 bộ `> 106 s` | lâu nhất 105,26 s | Có |

- Các mục còn lại trong plan (C5, E1–E4) đều có điều kiện kích hoạt; chưa mục nào có cơ sở hứa thêm 34 bộ.

## B. Cao (chất lượng lời giải)

### B1. Phần tăng chỉ đến từ một nhóm
- So với `f0a5e76` trên full: UltraDense650 +12 (thắng 13 / thua 1); BalancedHetero +4 (10 / 6), CrystalBand +2 (5 / 2), DeepConcave −2 (1 / 3), GiantMacroLowN 0 (0 / 0). Các nhóm khác dao động trong nhiễu.
- Còn kém Oracle (max V7/V9/V10 theo từng bộ) 106 bộ, rải ở khoảng 124 bộ test, mỗi bộ 1 bộ: UltraDense650 40 bộ / 36 bộ test, BalancedHetero 50 / 49, CrystalBand 26 / 25, DeepConcave 9 / 9.

### B2. Nhóm ít bộ, nhiều loại mảnh (`holdout/low_n_many_types`) kẹt
- 0–2/30 bộ test đạt `≥ 80%`, util trung bình 72–73%. 25/30 bộ sẽ vượt 80% nếu thêm được 1 bộ.
- Seed tốt nhất cho `n + 1` dài hơn L 1,5–6% (`073`: 4.263 mm, L = 4.200; `086`: 5.367 mm, L = 5.200). Stage 2 dừng với 30–107 mảnh còn va chạm.
- Đã thử và loại: S5 (không có khối tuần hoàn để nén), D4 (refill mảnh nhỏ: seed ngắn hơn 1–82 mm nhưng `n` không đổi).

### B3. 1A-pro lãng phí khoảng 2,8 s mỗi bộ ở nhóm trên
- `solve_super_column_cover` chạy 2.786–2.812 ms, vượt `pro_cap` (2.750 ms), rồi trả `None` (4/4 bộ test đo). `solve_toroidal_periodic_tiling` còn 0 ms nên không được gọi.
- Khi được cho thời gian, toroidal thất bại 8/8 lượt: 95/95 vòng quét vẫn còn chồng lấn ngay ở mật độ xuất phát 74%. Lỗi do cấu trúc thuật toán (chỉ dịch 8 hướng và nhảy ngẫu nhiên).

### B4. Nhánh đào rỗng đuôi tấm (C1a) đã bão hòa
- Bản 2 pha (chạy pre-harvest cho cả 6 cấu hình trước): seed lẫn lộn, không chạy CI.
- `3b6f05a` (mảnh nhỏ bị hoãn không quét lại lõi): cục bộ `+2`, CI `strat120 D = −2`, thua ổn định `set_000564` 31 → 30 và `set_000725` 34 → 33; đã revert.
- Nút thắt còn lại: một lần `eval_seq` mất 150–650 ms trên bài khoảng 700 mảnh, chỉ 1–5 vòng tìm kiếm cục bộ vừa trong ngân sách.

### B5. Một số vai worker ở Stage 2 ít đóng góp
- Sau C1b, `V13Bandit` thắng 2/55 level, `StripShrink` 1/55. Slot của chúng có thể dùng tốt hơn, nhưng chưa có số liệu đủ để sửa roster (E2 chưa có điều kiện kích hoạt).

## C. Trung bình (thời gian, độ bền)

### C1. Quá giờ ở giới hạn thời gian ngắn (4 luồng)
- `adv_02`: TL 5 chạy 8,55 s; TL 10 chạy 11,9–13,5 s. Nguyên nhân (đọc mã, chưa đo trace): `pack_lattice_for_n` chỉ kiểm deadline ở đầu hàm (`lattice.rs:3908`), một probe 462.600 mảnh chạy liền 1–2 s; hạn đóng gói 1C nhân `thread_scale = 8 / số luồng` (`mod.rs:1485`), nên ở 4 luồng tìm nhị phân chạy nhiều probe hơn.
- Ở TL 105 không vi phạm (tối đa 105,26 s). Rủi ro nếu máy chấm dùng TL ngắn hơn hoặc đo thời gian khác.

### C2. `adv_02` đua deadline ở Stage 1C
- TL 10, 12 luồng: 1/15 lượt (bản hiện tại) và 1/18 lượt (`722c09f`) chỉ được 3.997 thay vì 11.565.
- Lần đóng gói lattice đầu (462.600 mảnh) mất khoảng 1,2 s so với hạn khoảng 1,35 s; lỡ hạn thì `solve_from_cells` không thử biến thể khác, Stage 1A dự phòng chỉ cho 3.997.
- TL 105 (hạn 11,5 s) và CI: 11.565 ở mọi lượt đo.

### C3. Hiệu năng bất thường theo số luồng
- `adv_02` Stage 1C: 4 luồng mất 17 s (TL 105), 2 luồng khoảng 9 s, 12 luồng 3,3 s. 4 luồng chậm hơn 2 luồng chưa được giải thích.

### C4. Chưa đo trên phần cứng thi *(sửa sau báo cáo §27)*
- Bản trước ghi "cùng mã V9 chênh 80 bộ do phần cứng" là **sai**: 18.781 là `3f0deb9` (repo `Hackathon-v7v9`) chạy trên GitHub CI, 18.701 là một commit V9 khác cũng trên CI. Chưa có bằng chứng nào về chênh lệch do phần cứng.
- So với `3f0deb9` trên cùng CI: tổng +6 cho `3f0deb9` (trong nhiễu), nhưng UltraDense650 +22 và thời gian trung bình 70,4 s so với 105,05 s (báo cáo §27).
- Chưa chạy máy 20 luồng (luật đội: chỉ chạy khi CI đạt ngưỡng), nên chưa biết điểm thật trên phần cứng thi.

### C5. `stress_36` trên CI
- TL 10 s cho `n = 7`, dưới mốc 8. Plan §6 ghi `stress_36 ≥ 8` nhưng không ghi TL áp dụng.

### C6. Seed đào rỗng ở Stage 1 có thể vượt hạn
- `train/set_000214`: một lần gọi ở Stage 1 chạy 2.556 ms; chưa đối chiếu với hạn của Stage 1 tại thời điểm đó. Tổng thời gian vẫn 105,2 s.

### C7. Test nhạy thời gian không ổn định khi chạy song song
- Với số luồng test mặc định, mỗi lượt có 1–2 test khác nhau fail (`parses_all_1000_train_files_under_2_seconds`, `epoch_stop_terminates_bandit_worker_under_200ms`, `achieves_over_90_percent_utilization_on_interlocking_l_and_rect_sets`); chạy riêng hoặc `--test-threads=4` thì pass. CI dùng `--test-threads=2` nên tránh được.

## D. Đo lường và quy trình

1. **Mốc full chỉ 1 lượt mỗi bên.** Biên nhiễu (±8–14 bộ khi so 2 lượt) ước gián tiếp từ `strat120` 3 lượt, giả định các bộ test dao động độc lập.
2. **Mốc `holdout` của `f0a5e76` chỉ 1 lượt.**
3. **Công cụ đổi log CI sang CSV không có trong repo.** Script nằm ở scratchpad và đã mất một lần, phải viết lại.
4. **Dữ liệu phân tích cần cho công cụ nằm ngoài git.** `tools/stat_gate.py` mặc định đọc `analysis_v13_2/groups.csv` (bị ignore): clone sạch không có bảng theo nhóm G0–G3. Nhiều báo cáo dẫn tới `output_web/` (5,5 GB, ignore), không tái lập được trên máy khác.
5. **Trạng thái CI dễ gây nhầm.** Run `50558196297` (`adversarial`) báo `failure` chỉ vì bước tổng hợp bị hủy; 20/20 kết quả vẫn đủ.

## E. Kiến trúc và mã

1. **Ngưỡng gắn với tấm 6000 × 1500.** Còn 17 chỗ dùng hằng `650.0`, `490.0`, `0.88 *` trong `solver/`. `ScaleProfile` đã chuẩn hóa một phần; `holdout` (L, W thay đổi) không âm, nên rủi ro ở mức vừa nếu đề Chung kết đổi kích thước tấm.
2. **Khe cắt đã tham số hóa nhưng chưa kiểm trọn đường.** `s1_gap` / `s2_gap` (= gap + 0,001 / + 0,0005) dùng ở khoảng 120 chỗ; hằng `STAGE1_SAFE_GAP` / `STAGE2_SAFE_GAP` vẫn còn (chủ yếu trong test). Chưa có lượt kiểm `gap ≠ 1` trên toàn bộ `strat120`.
3. **Mục tiêu có trọng số (`MaxWeightedBundles`) và xoay theo từng mảnh** đi đường riêng Fast-CDE + Sparrow-NG (`solver/mod.rs:1666`), không qua pipeline chính hai tầng; với một loại bộ như đề hiện tại, trọng số chưa có ý nghĩa.

## F. Repo và tài liệu

1. **Nhánh `feat/v13.5` hơn `main` 124 commit**, chưa có PR, chưa merge. `main` dừng ở `a4fc5b1` (12/12/2026).
2. **Tài liệu ghi phiên bản cũ.** `fabric-nest/ARCHITECTURE.md` ghi "bản v13.4"; README ghi v13.3 ở cây thư mục và lệnh mẫu (`README.md:37`, `:44`, `:225`).
3. **File chưa vào git.** 6 file Markdown (plan/report v13.2–v13.3) và 6 ảnh trong `docs/images/`; thay đổi `.gitignore` (thêm `/local_out/`) chưa commit.
4. **Dung lượng cục bộ.** `fabric-nest/target_dev/` 180 MB (bộ đệm build), `output_web/` 5,5 GB.

---

## Thứ tự xử lý đề nghị

1. A1: build và commit binary chính thức từ mã v13.6 (sau khi đội duyệt).
2. D3, D4: đưa script parse log CI vào `tools/`; đưa `groups.csv` (nhỏ) vào git hoặc cho `stat_gate.py` tự tính nhóm.
3. F2: cập nhật README và ARCHITECTURE.md lên v13.6.
4. B3: bỏ qua 1A-pro khi `≥ 10` loại mảnh và `n ≤ 12` (thêm khoảng 2,8 s cho Stage 2), kiểm `strat120` × 3.
5. C1, C2: cho probe lattice tôn trọng deadline bên trong vòng xếp; cho `solve_from_cells` một lần thử dự phòng khi probe đầu lỡ hạn. Chi tiết: [plan_v13_6_1.md](plan_v13_6_1.md).
6. A2: quyết định giữ ngưỡng +50 hay chạy đủ 3 lượt full mỗi bên để dùng ngưỡng +30.

# Plan v13.5: khắc phục dứt điểm khuyết điểm sau full test v13.4 và hướng đột phá

- Ngày lập: 2026-12-17.
- Mốc cơ sở: `feat/v13.4` @ `f0a5e76` (v13.4a-rc).
- Đầu vào:
  - [report_v13_4_full_test_defects.md](report_v13_4_full_test_defects.md) (sửa lần 4): D1–D5, E1–E6, C1–C5, S0–S6.
  - [remediation_plan_v13_4.md](remediation_plan_v13_4.md): các việc F1–F10. Các điểm sai đã được sửa trong plan này, xem §10.
  - [plan_v13_4.md](plan_v13_4.md) rev 3: kế thừa quy tắc cổng, Pha M và `stat_gate`.
- **Phạm vi: đây chỉ là plan, không sửa code.** Mọi tên hàm và số dòng đã kiểm trên `f0a5e76`.

---

## 0. Tóm tắt

**Khắc phục dứt điểm** nghĩa là đạt đủ 4 điều:
1. Mọi khuyết điểm đã biết đều được đóng bằng số đo, hoặc được chứng minh là không phải lỗi.
2. Không còn hồi quy nào lớn hơn nhiễu.
3. Kết quả tái lập được.
4. Mỗi lần full test tự phát hiện lại được các lỗi này. Không cần ai soi ảnh bằng mắt.

Lộ trình có 5 pha, đi theo thứ tự. Mỗi pha có cổng số rõ ràng:

| Pha | Bản | Nội dung | Có đổi chất lượng nghiệm không |
|---|---|---|---|
| **P0. Đo nền** | (không tag) | Đo đủ để quyết định, chưa sửa gì: A/B 3 commit, bisect D1, trace, bộ đo tự động S0–S4. | Không |
| **P1. Đóng rc** | `v13.4a` | Chỉ sửa độ bền: `--dir` (C1), dự trữ hậu kỳ nếu đo thấy vượt (C2), đính chính báo cáo (E1–E6). | Không |
| **P2. Sửa lỗi solver** | `v13.5a` | S0 mảnh cong, D1 dầm chéo, S3 dải trần và mép, S5 khuôn lặp, D2/S6 đuôi phải. | Có, mỗi việc 1 commit, qua A/B |
| **P3. Tái lập** | `v13.5b` | D5: chọn nghiệm tất định. Làm có điều kiện theo M6. | Không, hoặc nằm trong nhiễu |
| **P4. Đột phá** | `v13.6` | Giải lại vùng phải với lõi giữ nguyên (BT1), lưới khớp khổ vải (BT2), xếp lại thứ tự biến thể và dồn giờ (BT3), mảnh cong ghép hốc (BT4). | Có, mỗi hướng có tiêu chí dừng |

Mục tiêu số so với v13.4a-rc trên CI (1.000 file `train`, trung vị 3 lượt):

| Chỉ số | v13.4a-rc | Sau P2 (`v13.5a`) | Sau P4 (`v13.6`) |
|---|---:|---:|---:|
| Tổng `n` | 18.759 | ≥ 18.800 | ≥ 18.880 (bằng Oracle) |
| File `< 80%` | 403 | ≤ 385 | ≤ 350 |
| `stress_36` | 4 | ≥ 8 | ≥ 8 |
| Thua V13_CI vượt nhiễu (`stat_gate`) | chưa đo | 0 | 0 |
| `drop_last25` trung bình | 6,3 điểm | ≤ 5,0 | ≤ 3,5 |
| Số file có khe mép liên tục ≥ 30 mm | 35 | ≤ 15 | ≤ 10 |
| Lệch `n` giữa 2 lượt cùng seed | khoảng 2,5% số file | đo | 0 (chế độ `--deterministic`) |

Đặt mục tiêu ngang Oracle vì Oracle là mức các bản cũ đã đạt được thật. Cận `n_gap` (22.147) không dùng được làm mục tiêu.

---

## 1. Quy tắc chung (bắt buộc cho mọi pha)

1. **Đo trước, sửa sau.** Không sửa khuyết điểm nào chưa có số đo nguyên nhân từ P0. Bài học: C2 và D1 đều có giả thuyết hợp lý, nhưng D1 hóa ra có thêm hồi quy ở luồng chung.
2. **Một khuyết điểm, một commit**, kèm test hoặc tự kiểm (assert). Commit ghi mã khuyết điểm, ví dụ `fix(v13.5): S0 ...`.
3. **Cổng A/B:**
   - Mọi thay đổi solver chạy 3 lượt trên cùng máy, so với commit cha.
   - Dùng `tools/stat_gate.py` (`B = max(B_pair, B_var, B_boot)`, kiểm định dấu).
   - Bộ đo: tập con liên quan cộng `strat120`. Toàn bộ `train`, `holdout`, `stress`, `adversarial` thì chạy khi chốt pha.
4. **Golden (`classic_variants_match_v9_golden`) phải giữ trùng bit.**
   - Biến thể classic `0..21` (`FIRST_EXT_VARIANT = 22`, `lattice.rs:2086`) được golden khóa. Danh sách `GOLDEN` gồm `set_000020`, `114`, `424`, `547`; trong đó `547` có mảnh cong.
   - Vì vậy mọi sửa đổi về chọn ô lưới chỉ áp dụng cho biến thể extended `22..31`, hoặc cho biến thể mới.
   - Muốn đổi biến thể classic thì phải có quyết định riêng để lấy lại golden. Quyết định đó phải có A/B chứng minh lợi, và phải cập nhật `README` / `ARCHITECTURE.md`.
5. **Không phân nhánh theo tên file hay hằng số riêng của `train`.** Mỗi việc trong P2 và P4 phải đo thêm trên `holdout`.
6. **Không so ±1 từng file với dữ liệu 1 lượt.** Nhiễu cùng seed khoảng 25 file / 1.000 (D5).

---

## 2. Bảng khuyết điểm và việc xử lý

| Khuyết điểm | Việc | Pha | Đóng khi |
|---|---|---|---|
| C3, D3, E1–E3 (cổng chưa đo; nguyên nhân `pcs650` chưa rõ) | M-A, M-B (§3) | P0 | Có `stat_gate` 3 lượt và kết quả tách 3 giả thuyết D3 |
| D1 (`stress_36` 8 → 4) | M-C bisect, rồi P2-D1 | P0, P2 | `stress_36 ≥ 8` qua đường tắt, **và** biết commit làm hỏng luồng chung |
| C4 (không có trace) | M-D | P0 | Có trace cho toàn bộ `strat120` và các tập con S0, S1, D2 |
| S0–S4 không tự đo được | M-E (bộ đo) | P0 | `floor_report.py` in đủ 6 chỉ số |
| C1 (`--dir`) | P1-C1 | P1 | 2 test mới và 1 bước CI `--dir` qua |
| C2 (dải 10k–100k mảnh) | M-F, rồi P1-C2 nếu cần | P0, P1 | Bài tổng hợp 60–80k mảnh có `total_elapsed ≤ TL + 1 s` |
| E4–E6, sai số trong các báo cáo | P1-E | P1 | Đã sửa 3 báo cáo |
| C5 (RAM 1,53 GB) | Hỏi BTC giới hạn RAM | P1 | Có câu trả lời. Chỉ làm B2 nếu giới hạn < 3 GB |
| S0 (`H_stack` bị cắt) | P2-S0 | P2 | A/B có lợi trên 312 bài mảnh cong, không thua nhóm nào |
| S3b (mảnh cong bị đẩy lên dải trần) | P2-S3b | P2 | `339` và các bài cùng cơ chế không mất hàng thân |
| S3a (số hàng không khớp `W`) | P2-S3a, rồi BT2 | P2, P4 | Số file có khe mép ≥ 30 mm giảm như §0 |
| S5 (khuôn lặp) | P2-S5 | P2 | `230` và `340` không còn hốc lặp. A/B nhóm `n ≤ 12` không âm |
| D2, S6 (`n+1` thất bại khi đuôi còn ≥ 1 bộ) | P2-D2, rồi BT1 | P2, P4 | ≥ 3/7 file D2 tăng 1 bộ, qua A/B |
| S1 (1/4 bên phải thưa) | BT1 (sau khi P0 tách xong S0 và S1) | P4 | `drop_last25` giảm như §0 |
| S2 (khe nối giữa các vùng lưới) | BT1 / BT3 | P4 | `min_window` P10 tăng ≥ 3 điểm |
| D4 (`n` nhỏ, nhiều loại mảnh) | P2-S5, BT1 | P2, P4 | `low_n_many_types` (holdout) có ≥ 4/30 file ≥ 80% |
| D5 (không tất định) | P3 | P3 | Có điều kiện theo M6 (§6) |
| K7 (lỗi hiển thị ảnh SVG) | P1-V | P1 | `render_svg.py` đã sửa |

---

## 3. P0: Đo nền (không sửa solver)

Mục đích: mọi quyết định ở P2 và P4 phải có dữ liệu. Chỉ chạy binary có sẵn và viết script đo trong `tools/`. Các script này không phải solver.

### M-A. A/B tách 3 giả thuyết của D3 (phần cứng, S0, S1)

Chạy theo **phễu 2 bước** để không tiêu nhiều giờ máy trước khi biết nên đi hướng nào (rev 2).

- **Bước 1 (bắt buộc):**
  - Tập bài: 46 file `pcs650` có mảnh cong.
  - Build: `0f5c308` (V9: còn `H_stack` và nhánh xoay vòng, `k = 6`), `5fc68b0` (vừa bỏ nhánh xoay vòng), `f0a5e76`.
  - 3 lượt × 3 build: 46 × 9 × 105 s ≈ 12 h CPU, khoảng 36 phút đồng hồ trên CI 20 shard.
  - Cùng tập bài trên máy thi 20 luồng, 2 build (`0f5c308`, `f0a5e76`): khoảng 8 h.
- **Bước 2 (chỉ làm khi bước 1 chưa rõ):**
  - Tín hiệu chưa rõ nghĩa là `stat_gate` không phân biệt được các build.
  - Mở rộng ra khoảng 350 file (84 `pcs650` cộng 312 bài mảnh cong), thêm build `2054139`.
- **Đọc kết quả:**

| Kết quả | Kết luận |
|---|---|
| `0f5c308` ≈ `f0a5e76` trên CI, nhưng `0f5c308` cao hơn trên máy 20 luồng | Phần cứng là chính. S0 xuống ưu tiên trung bình. |
| `0f5c308` > `5fc68b0` trên cùng máy | Nhánh xoay vòng (S0) có tác dụng. P2-S0 ưu tiên cao. |
| Cả hai đều không | D3 nằm ở S1, tức bước xếp vùng phải. BT1 ưu tiên cao. |

- Đồng thời ghi lại V9_CI đã chạy commit nào (lấy từ lịch sử workflow).

### M-B. Cổng v13.4a (kế thừa M1, M2, M3, M6, M7 của rev 3)

- **M1/M2:** `2054139` so với `f0a5e76` trên `strat120` × 3 lượt cộng `holdout` / `stress` × 1. Bật `FABRIC_NEST_TRACE=1`, chạy `stat_gate`.
- **M3:** đa gap trên `hard45` × `{0,2; 0,5; 1,5; 3,0}` × 3 lượt ở 30 s.
- **M6:** 10 file × 5 lượt ở 105 s, gồm 2 file có `piece_rotations`.
- **M7:** 1 lượt `strat120` với `--early-stop`.

### M-C. Bisect D1

1. Chạy `stress_36` × 3 lượt trên `2054139` và `f0a5e76`.
   - Nếu `2054139` cũng ra 4: đây không phải hồi quy của v13.4, nên không chặn tag `v13.4a`. D1 chuyển sang P2.
2. Bisect trong khoảng V11.3 → `dc43f80` (V13, commit thêm `try_diagonal_needle_fastpath`) với tiêu chí "luồng chung đạt ≥ 7".
   - **Chốt mốc V11.3 trước khi bisect (rev 4).** Repo không có tag V11.3. Commit `fa74b84` chỉ là commit tài liệu (báo cáo V11.3, `[skip ci]`), và commit cha `be6e989` là commit công cụ.
   - Commit solver gần nhất trước báo cáo là `f648d8d` (`feat(robust): anytime watchdog ...`, ngày 2026-12-14). Đây là ứng viên cho V11.3.
   - Đối chiếu với lịch sử workflow của V11.3_CI để xác nhận SHA. Sau đó chạy `stress_36` × 3 lượt trên commit đó, phải ra lại `n = 7`. Không ra lại 7 thì chưa được bisect.
   - Đường tắt chỉ có từ `dc43f80`. Ở các commit có đường tắt, đọc trace để tách số thanh do đường tắt và do Stage 1/2 tạo ra.
3. Kết quả cần có: commit làm luồng chung tụt, và stage nào gây ra.

### M-D. Trace

Chạy `FABRIC_NEST_TRACE=1` trên `f0a5e76` cho các tập:
- `strat120`;
- 7 file D2 (`481`, `119`, `741`, `487`, `837`, `315`, `439`);
- 4 file S1 nặng (`709`, `926`, `797`, `547`);
- 5 file răng cưa (`792`, `087`, `760`, `482`, `674`);
- `339`, `239`.

Đầu ra (dùng `trace_digest.py` có sẵn):
- thời gian từng stage;
- Stage 2 đã thử `n_target` mấy epoch;
- `lattice_seeds` dài bao nhiêu (`mx / L`);
- worker nào thắng.

Câu hỏi cần trả lời trước P2-D2 và BT1: với 7 file D2, Stage 2 có hạt giống nào ≤ `1,05 L` không? Thời gian bị dồn vào đâu?

### M-E. Bộ đo tự động (`tools/floor_report.py`, đo trên đa giác)

Thêm 6 chỉ số. Cách đo lấy theo `analysis_v13_4_svg/svg_audit.py` và `svg_zones.py`, tính chính xác trên đa giác (shapely), **không đo trên lưới pixel**. Đo trên lưới làm sai từng file: `760` đo lưới 74,4 mm, đo đa giác 27,9 mm.

| Chỉ số | Theo dõi | Cách tính |
|---|---|---|
| `arc_hstack_rate` | S0 | Với mảnh cong (`solidity < 0,5`, tỷ lệ cạnh ≥ 2, dài ≥ 180 mm): tỷ lệ có dây cung gần ngang |
| `drop_last25` | S1 | Mật độ 75% đầu trừ mật độ 25% cuối của `[0, used_max_x]` |
| `min_window` | S2 | Mật độ nhỏ nhất trong 20 cửa sổ |
| `edge_band_drop`, `max_edge_gap` | S3 | Dải 40 mm ở mép so với phần giữa; khe trống liên tục tính từ mép |
| `bounded_void_r_max` | S4 | Bán kính nội tiếp lớn nhất trên các lỗ trong lõi (không tính lỗ nối ra biên phải), cộng 1 mm |
| `frontier_void_sets` | S6 | Diện tích trống sát biên phải, chia cho diện tích 1 bộ |

Tự kiểm: chạy trên `output_web/v13.4` phải ra lại đúng các số trong report §6. Ví dụ: `drop_last25` trung bình 0,063; 884 file có cửa sổ thưa nhất ở 1/4 cuối; R trung vị 48,6 mm.

### M-F. Đo C2

- Sinh 1 bài 60–80k mảnh mà Stage 2 chạy hết giờ (dùng `gen_stress_tests.py` hoặc `gen_adversarial.py`).
- Chạy 105 s × 3 lượt với trace, đọc `t_select_final`, `t_reconcile`, `t_write`.
- Nếu `total_elapsed ≤ TL + 1 s`: đóng C2, không sửa.

### Ước lượng thời gian máy

- Một lượt 1 file mất khoảng 105 s.

| Việc | Giờ máy | Ghi chú |
|---|---:|---|
| M-A bước 1 | 46 × 3 × 3 × 105 s ≈ 12 h | CI 20 shard: khoảng 36 phút đồng hồ |
| M-A bước 1, máy 20 luồng | 46 × 3 × 2 × 105 s ≈ 8 h | |
| M-A bước 2 (nếu cần) | khoảng 122 h | CI 20 shard: khoảng 6 h đồng hồ |
| M-B | ≈ 46 h | Như rev 3 |
| M-C | ≈ 0,5 h | Mỗi commit × 3 lượt |
| M-D | ≈ 4 h | |
| M-F | < 1 h | |

**Tổng: khoảng 1–1,5 ngày đồng hồ** khi M-A dừng ở bước 1 và chạy song song CI với máy 20 luồng. M-B (46 h) là phần dài nhất. Không ước lượng "1 ngày" như `remediation_plan_v13_4.md`.

---

## 4. P1: Đóng `v13.4a` (chỉ sửa độ bền)

### P1-C1. `--dir`, vá 2 lỗ hổng (`main.rs:350-418`)

0. **Chặn trường hợp thư mục vào và thư mục ra là một** (rev 2). Ví dụ `--dir A A`, hoặc hai đường dẫn khác nhau nhưng trỏ cùng chỗ.
   - **Kiểm sau khi tạo thư mục ra (rev 3).** Đặt kiểm tra trong `run_dir_solve_with`, ngay sau `fs::create_dir_all(out_dir)` (`main.rs:389`). Lúc này mới so `fs::canonicalize(in_dir)` với `fs::canonicalize(out_dir)`. Nếu trùng thì báo lỗi và trả `FAILURE`.
   - **Không so lúc phân tích tham số CLI.** Khi đó thư mục ra có thể chưa tồn tại, nên `canonicalize` sẽ trả `NotFound`, và lệnh bình thường `--dir input new_output` sẽ bị báo lỗi oan.
   - Trước mỗi lần gọi `remove_file`, kiểm thêm `canonicalize(in_path) != canonicalize(out_path)`. Kiểm này bắt được cả symlink trỏ tới file đề.
   - Test thêm: `--dir input new_output` với thư mục ra chưa tồn tại phải chạy bình thường.
   - Lý do: ngay cả **code hiện tại** cũng ghi đè file đề bằng file nghiệm khi chạy `--dir A A`. Bước 1 bên dưới còn xóa file đề trước khi tiến trình con kịp đọc.
   - Test: `--dir A A` phải báo lỗi và không xóa hay ghi đè file nào trong `A`.
1. **Xóa file đích trước khi chạy tiến trình con.** Gọi `fs::remove_file(&out_path)` và bỏ qua lỗi `NotFound`. Chỉ làm sau khi đã qua kiểm tra ở bước 0. Khi tiến trình con chết mà không ghi gì, cha sẽ vào nhánh `read_solution(...).is_err()` và ghi `Solution::empty()`.
2. **Thêm timeout ở tiến trình cha.** Dùng `Command::spawn()` rồi vòng `try_wait()` mỗi 50 ms. Hạn là `cli.time_limit + 15 s`, tối thiểu 20 s. Trường đúng là `cli.time_limit` (`main.rs:24`), không phải `time_limit_secs`. Quá hạn thì gọi `kill()`, rồi `wait()`, và trả `false`.
3. **Test:**
   - (a) Thư mục ra có sẵn nghiệm `n = 5` và runner giả trả `false`: file phải thành nghiệm rỗng. Dùng `run_dir_solve_with` có sẵn.
   - (b) Tiến trình con ngủ quá hạn: cha phải dừng nó và trả `FAILURE`. Đặt sau một hàm runner có thể thay thế, không dùng `cfg(debug_assertions)`.
4. **CI:** thêm 1 bước chạy `fabric-nest --dir` trên 20 file `strat120` ở TL 10, rồi chạy `--verify-only --dir`.

### P1-C2. Chỉ làm nếu M-F đo thấy vượt TL + 1 s

Chọn 1 trong 2 cách, theo số đo:
- (a) `select_final` dùng lại `VerifyReport` đã có. `s1_sol` dùng `best_s1_rep`. Snapshot đã được verify trước khi publish (commit `3657767`). Như vậy chỉ còn verify tối đa 1 ứng viên.
- (b) Nâng hệ số dự trữ cho dải `10k < mảnh ≤ 100k`.

Không làm cả hai cùng lúc. Nghiệm thu: bài M-F đạt `total_elapsed ≤ TL + 0,5 s`.

### P1-E. Sửa báo cáo

- `report_v13_4_full_1000.md` và `report_v13_4a_ci.md`: sửa E1–E6 theo bảng §2 của báo cáo khuyết điểm.
- `remediation_plan_v13_4.md`: sửa 3 chỗ sai nêu ở §10.

### P1-V. `render_svg.py` (K7)

- `height = round(1600 * vh / vw)`, tức 416.
- Chữ tiêu đề đủ lớn để đọc, ghi thêm `util` và `used_max_x`.
- Vẽ vạch đỏ ở `used_max_x`.
- Tô màu tránh trùng giữa hai bộ kề nhau.
- Không đổi định dạng JSON.

### Cổng `v13.4a`

1. Gồm M-B (`stat_gate` 3 lượt so với `2054139`, không âm) và P1-C1. Gồm P1-C2 nếu M-F cho thấy cần.
2. 0 file vượt `TL + 1 s` trên toàn bộ tập test, kể cả bài M-F.
3. **Không** đặt điều kiện `stress_36 ≥ 8` vào cổng này, trừ khi M-C chứng minh đây là hồi quy của v13.4 so với `2054139`.

---

## 5. P2: Sửa lỗi solver (`v13.5a`)

Thứ tự trong P2 phụ thuộc kết quả M-A. Mặc định là: P2-S0, P2-D1, P2-S3b, P2-S5, P2-S3a, P2-D2.

### P2-S0. Mảnh cong: đưa `H_stack` vào tập ô được thử

**Vị trí:**
- `lattice.rs:1149-1156`: `evaluate_curved_arc_cells`, thứ tự sinh các góc `θ`.
- `lattice.rs:1251-1284`: `best_cells_for_spec_multi`, nhánh mảnh cong.
- `lattice.rs:4976-5015`: `try_indices`.

**Thiết kế (giữ golden):**
1. Chỉ đổi danh sách được chọn với `CellSelection { extended: true }` (`k = 10`). Danh sách `extended: false` (`k = 8`, golden) giữ nguyên.
   - Biến thể `22..31` dùng danh sách extended qua `LatticeCellSets::for_variant` (`lattice.rs:2108`).
   - **Lưu ý:** `for_aux` (`lattice.rs:2118`) cũng đưa danh sách extended cho Stage 1D/1E khi `total_pieces ≤ 450`. Vì vậy A/B phải tính cả ảnh hưởng lên Stage 1D/1E.
   - Hiện nhánh mảnh cong (`lattice.rs:1246`) **bỏ qua `sel.extended`** và chỉ dùng `sel.k`. Phải thêm điều kiện theo `sel.extended` để không chạm danh sách classic.
2. Trong danh sách extended:
   - Xếp hạng chung bằng `overhang_adjusted_strip_density` (`lattice.rs:275`, đã có sẵn).
   - Xen kẽ `[tốt nhất chung, tốt nhất của kiểu còn lại, ...]`, để `H_stack` tốt nhất và `V_row` tốt nhất luôn nằm trong `selected[0..2]`.
3. Trong `try_indices` của nhánh `ext`: với mảnh cong, bảo đảm có ít nhất 1 ô `H_stack` và 1 ô `V_row`, kể cả khi `total_pieces > 650`.
4. **Không đổi thứ tự sinh góc trong `evaluate_curved_arc_cells`** (rev 2).
   - Hàm này tạo **một `arc_pool` dùng chung** cho cả danh sách classic lẫn extended (`lattice.rs:1243-1245`). Đổi thứ tự hoặc điểm cắt `deadline` sẽ đổi luôn danh sách classic, và có thể làm gãy golden.
   - Chỉ xem xét lại khi M-D cho thấy `deadline` thực sự cắt mất `θ_h`. Khi đó phải tách việc sinh góc riêng cho danh sách extended.
5. **Biến cần cho xếp hạng mới:** `est_copies` và `sheet_w` đang được khai báo ở `lattice.rs:1391-1392`, **sau** nhánh mảnh cong (`lattice.rs:1242`). Muốn dùng `overhang_adjusted_strip_density` trong nhánh này thì phải đưa hai biến lên trước.
6. **Giới hạn tác động trên `pcs650`** (ghi để đặt kỳ vọng đúng):
   - `for_aux` trả danh sách classic khi `total_pieces > 450`. Vì vậy trên `pcs650`, P2-S0 chỉ có tác dụng qua các biến thể `22..31`.
   - Các biến thể này ở Stage 2 chỉ được thêm 25% `seed_budget`, và chỉ khi chưa có hạt giống lattice nào vừa `L` (`sparrow.rs:1263-1274`, điều kiện `!already_won_lat`).
   - Nếu A/B chỉ ra lợi nhỏ, cần đo thêm phương án cho biến thể `22..31` chạy sớm hơn hoặc lâu hơn. Việc này nối sang BT3.

**Test:**
- Unit test với một mảnh vòng cung tổng hợp: `selected[..2]` của danh sách extended chứa cả hai kiểu.
- Test golden vẫn qua.

**A/B:** 312 bài mảnh cong cộng `strat120`, 3 lượt.
- Nghiệm thu: tổng `n` tăng vượt nhiễu, `arc_hstack_rate` tăng, không tầng nào âm.
- **Nếu chỉ dùng extended mà không đạt:** đưa ra quyết định riêng về việc lấy lại golden cho biến thể classic. Quyết định này cần A/B riêng.

### P2-D1. Dầm và kim dài hơn tấm (`router.rs:201-310`)

1. **Theo M-C:** nếu tìm được commit làm hỏng luồng chung thì sửa ở commit/stage đó trước. Đó mới là gốc.
2. **Đường tắt:**
   - Giải trực tiếp khoảng góc khả thi `[θ_lo, θ_hi]` từ hai điều kiện: `len·cos φ + wid·sin φ ≤ L − 2m` và `len·sin φ + wid·cos φ ≤ W − 2m`. Xét cả hai hướng nghiêng.
   - Lấy mẫu dày gần `θ_lo`, nơi thanh chiếm ít chiều cao nhất nên xếp chồng được nhiều thanh nhất. Vẫn giữ cửa sổ quanh `atan2(W, L)`.
   - Xếp chồng theo pháp tuyến của thanh bằng tính toán trực tiếp. Dùng `collides_entry` cùng tìm kiếm nhị phân để tới sát khe an toàn.
3. **Test:**
   - Dầm `6040 × 80` trên tấm `6000 × 1500` đạt ≥ 8 thanh trong < 50 ms.
   - Kim `6150 × 4` vẫn đạt ≥ 25.
   - Toàn bộ `stress` và `adversarial` đều hợp lệ, không file nào giảm.

### P2-S3b. Không cho mảnh cong chiếm dải trần làm mất hàng thân (`lattice.rs:4006-4045`)

- Ở `lattice.rs:4015`, mảnh cong chỉ được vào `reserved_roof_specs` khi điều kiện sau đúng: sau khi `y_body_hi` bị hạ, số hàng nguyên `floor(y / v_y)` của **mọi** mảnh chính trong `lattice_specs` không giảm.
- Áp dụng cho biến thể extended trước, với cùng quy tắc golden như P2-S0.
- **A/B:**
  - `339` và các bài có mảnh cong trên dải trần (dùng `arc_hstack_rate` và `edge_band_drop` để lọc);
  - cộng `strat120`, để chắc không làm hại các bài có dải trần thẳng, đặc (cạp, nẹp).

### P2-S5. Khuôn lặp (`super_tile.rs`)

1. Sau khi chép khối theo chu kỳ, chạy một bước nén dịch trái giữa các khối, để khối sau lồng vào chỗ lõm của khối trước. Dùng `compact_valid_layout_left` (`sparrow.rs:371`) với ranh giới giữa các khối được mở.
2. Khi nghiệm khuôn lặp làm hạt giống cho Stage 2 ở bài `n ≤ 12`: giữ cố định các mảnh lớn, thả các mảnh có diện tích < 5% diện tích bộ cho Stage 2 phân bố lại.
3. **A/B:** nhóm `n ≤ 12` trên `train` cộng `low_n_many_types` (`holdout`), để kiểm khả năng tổng quát.

### P2-S3a. Số hàng lưới khớp `W` (đơn giản; bản đầy đủ là BT2)

- Với 35 file có `max_edge_gap ≥ 30 mm`, M-D cho biết `rows · v_y` của ô thắng.
- Nếu phần dư `W − rows · v_y ≥ 30 mm` thì thử thêm 2 ứng viên:
  - pha dịch `±v_y/2`;
  - ô cùng hướng nhưng `v_y` nhỏ hơn mà vẫn hợp lệ, để vừa thêm 1 hàng.
- Chỉ thêm ứng viên vào danh sách extended, không thay ứng viên cũ.

### P2-D2. `n+1` khi đuôi còn ≥ 1 bộ

- **Điều kiện tiên quyết:** M-D trả lời được 3 câu: Stage 2 có hạt giống `n+1` dài ≤ `1,05 L` không? Đường dồn trái của `tail_frontier_worker` và `smart_insert_set_into_layout` (`sparrow.rs:4430`, `:4238`) có chạy không? Nếu có, nó thua ở đâu?
- **Hướng sửa, chọn theo M-D:**
  - (a) Nếu không có hạt giống gần `L`: Stage 1D (`constructive::try_append_sets_into_tail_and_cavities`, gọi ở `mod.rs:2188`) thử bộ `n+1` với các hướng vuông góc với lưới chính, trong hộp `[used_max_x − lookback, L] × [0, W]`.
  - (b) Nếu có hạt giống nhưng nén không tới: chuyển sang BT1 (giải lại vùng phải).
- **Nghiệm thu:** ≥ 3/7 file D2 tăng 1 bộ (trung vị 3 lượt), `strat120` không âm.

### Cổng `v13.5a`

1. Từng việc qua A/B riêng.
2. Bản tổng hợp: chạy toàn bộ 1.000 `train`, `holdout`, `stress`, `adversarial` × 3 lượt. `stat_gate` không âm so với `v13.4a` ở mọi tầng và mọi nhóm.
3. Golden qua.
4. Đạt các mục tiêu ở cột "Sau P2" của §0.

---

## 6. P3: Tái lập (`v13.5b`, có điều kiện)

- **Điều kiện kích hoạt** (theo M6):
  - tỷ lệ file lệch ≥ 2% giữa các lượt cùng seed; **hoặc**
  - BTC yêu cầu tái lập kết quả khi chấm lại.
- **Thiết kế** (kế thừa WP-A1 của rev 3):
  - Trong `run_stage2_portfolio`, gom tất cả nghiệm hợp lệ trong một cửa sổ, thay cho cơ chế "ai xong trước thắng" ở `try_publish_valid` (`sparrow.rs:283`).
  - Chọn nghiệm theo khóa `(n giảm dần, used_max_x tăng dần, worker_id tăng dần)`.
  - Trong `lat_seed_pack` (`sparrow.rs:1145`), sắp xếp ứng viên theo `(used_max_x, variant_id)`.
- **Cờ `--deterministic`:** mặc định tắt. Khi bật, dùng ngân sách theo số vòng lặp thay cho `Instant::now()`. Chỉ dùng để tái lập, vì không giảm nhiễu khi chạy theo đồng hồ lúc thi.
- **Nghiệm thu:**
  - Chế độ `--deterministic`: 0/120 file lệch giữa 2 lượt.
  - Chế độ mặc định: `stat_gate` không âm.

---

## 7. P4: Hướng đột phá (`v13.6`, chỉ làm sau khi `v13.5a` qua cổng)

Mỗi hướng có đủ 5 phần: giả thuyết, dữ liệu ủng hộ, thiết kế, nghiệm thu, và **tiêu chí dừng** để không đốt thời gian.

### BT1. Giữ nguyên lõi, giải lại vùng phải (Zone LNS)

- **Giả thuyết:** S1 và D2 là cùng một lỗi. Lõi bên trái đã đặc (khoảng 84%). Phần mất bộ nằm ở vùng phải, nơi Stage 2 phải nén lại **toàn bộ** bố cục `n+1`. Bài toán lớn nên mỗi giây chạy được ít vòng.
- **Dữ liệu ủng hộ:**
  - 884/1.000 file có cửa sổ thưa nhất nằm trong 1/4 cuối.
  - Ở 4 file `pcs650` nặng nhất, nếu nâng mật độ vùng phải lên bằng lõi thì thu được 1,68–2,04 bộ, khớp đúng khoảng thiếu so với Oracle.
  - 54 file có phần hụt ≥ 1 bộ. 111 file có `tail_ratio ≥ 0,7`.
- **Bước 0 (rev 2), làm trước khi viết thêm code:** code đã có 4 cơ chế gần với BT1. Phải dùng trace M-D để biết vì sao chúng chưa giải được S1/D2, và ưu tiên nâng cấp hoặc nới ngưỡng các cơ chế này thay vì viết trùng:

  | Cơ chế có sẵn | Vị trí | Giới hạn hiện tại |
  |---|---|---|
  | `run_tail_frontier_worker` | `sparrow.rs:4430` | Cần đo xem có chạy ở 7 file D2 và 4 file S1 không |
  | Nhánh bandit `SeamTailExcavate` | `router.rs:384`, `:476`; dùng hạt giống `lattice_seeds[0]` (`sparrow.rs:1306`) | Phụ thuộc hạt giống lattice tốt nhất |
  | Active-Subproblem (khoảng 14–24 mảnh động, phần còn lại khóa cố định) | `sparrow.rs:2880` | Chỉ xử lý cục bộ quanh một hốc |
  | `strip_pack::build_excavated_frontier_seed` | gọi ở `sparrow.rs:1276-1287` | **Chặn cứng ở `total_pieces ≤ 650`**, nên bỏ qua đúng tầng `pcs650` |

  - **Nhánh rẻ (làm trước):**
    - Nới ngưỡng 650 của `build_excavated_frontier_seed` (ví dụ lên 1.450, giống ngưỡng của biến thể extended).
    - Tăng ngân sách 14% `seed_budget` cho các bài có `drop_last25 ≥ 5`.
    - Chạy A/B trên 46 file `pcs650` có mảnh cong và 4 file S1.
    - **Rev 3: giữ kiểm tra `deadline` ở vòng pre-harvest** (`strip_pack.rs:1910-1911`). Bản V10 từng vượt ngân sách 3 s thêm 15 s ở chỗ này. Thêm test: bài khoảng 1.400 mảnh phải tôn trọng `exc_dl` với sai lệch ≤ 0,2 s.
  - **Nhánh nâng cấp `excavate.rs` (làm thứ hai, rev 3):**
    - Cơ chế khóa lõi và giải lại vùng phải **đã có sẵn**: `tail_span = 0,125·L`, kẹp trong `[80, 780]` (`excavate.rs:153`); `cap_budget = 88` khi bài ≥ 650 mảnh, còn lại 96 (`:181`); tối ưu với `Some(&frozen_mask)` qua `optimize_cde_strip` (`sparrow_ng.rs:215`, gọi ở `excavate.rs:317`).
    - Việc gán lại `set_id` theo số đếm cũng đã có: `assign_canonical_set_ids` (`strip_pack.rs:1650`).
    - Hướng nâng cấp: cho `tail_span` chạy theo điểm cắt `x_c` ở thiết kế bên dưới thay vì cố định 12,5% `L`, và nới `cap_budget` theo số mảnh của vùng.
    - Chỉ làm sau khi nhánh rẻ không đạt.
    - Câu "Fast-CDE nhanh hơn `separate_loop`" **chưa có số đo**. Phải đo số vòng/giây của cả hai trên 4 file S1 trước khi chọn.
  - **Chỉ viết worker mới (phần dưới) khi** cả nhánh rẻ lẫn nhánh `excavate.rs` không đạt nghiệm thu, **và** trace cho thấy các cơ chế có sẵn bị giới hạn về cấu trúc, không phải về ngưỡng hay ngân sách.
- **Thiết kế (worker mới, nếu cần):**
  1. Từ nghiệm tốt nhất ở mức `n`, tìm điểm cắt `x_c`: là điểm đầu của đoạn liên tục có mật độ thấp nhất trong 40% cuối, sao cho phần hụt diện tích trong `[x_c, L]` ≥ 1 bộ.
  2. Lấy ra mọi mảnh có trọng tâm > `x_c`. Gom chúng thành một **kho mảnh theo loại**, rồi thêm 1 bộ đầy đủ.
     - Cách này hợp lệ vì các mảnh cùng loại giống hệt nhau, nên `set_id` có thể gán lại theo số đếm của từng loại. Lattice đã làm vậy: `inst.set_id = placed_by_spec / q + 1` (`lattice.rs:4245`).
     - **Phải gán lại `set_id` theo số đếm sau khi giải xong vùng.** `instances_to_solution` (`mod.rs:~1000`) chỉ nén dãy `set_id` cho liên tục, không gom lại thành bộ đủ.
     - Tự kiểm: số bộ đủ sau khi gán lại phải bằng `min` theo loại của `count / quantity`.
  3. Giải kho mảnh này trong hộp `[x_c, L] × [0, W]`. Các mảnh lõi là vật cản cố định, sát mép trái của hộp.
     - Dùng bộ tối ưu nhanh hơn theo số đo ở nhánh `excavate.rs`: `optimize_cde_strip` với `frozen_mask`, hoặc `separate_loop` (`sparrow.rs:1998`). Bài toán chỉ bằng 20–35% số mảnh, nên mỗi giây chạy được nhiều vòng hơn. Gán lại `set_id` bằng `assign_canonical_set_ids`.
  4. Chạy BT1 như **một loại worker mới** trong `run_stage2_portfolio`. Không thay worker cũ. Chỉ bật khi `drop_last25 ≥ 5` điểm hoặc `tail_ratio ≥ 0,7`. Giới hạn 30% thời gian Stage 2.
- **Nghiệm thu:**
  - Tập 165 file (54 hụt ≥ 1 bộ, cộng 111 file `tail_ratio ≥ 0,7`, bỏ trùng), 3 lượt: tổng `n` ≥ +15, `stat_gate` dương.
  - `strat120`, `holdout` không âm.
  - `drop_last25` trung bình giảm ≥ 1,5 điểm.
- **Tiêu chí dừng:** nhánh rẻ và worker mới, sau tổng cộng 2 vòng chỉnh, mà tập 165 file vẫn đạt < +5 thì bỏ BT1 và chuyển thời gian sang BT3.

### BT2. Lưới khớp khổ vải và dải mép (W-aware lattice)

- **Giả thuyết:** S3a là do chọn ô lưới theo mật độ dải (`strip_density`), mà không tính phần dư `W − rows · v_y`.
- **Dữ liệu:** 913 file có mép kém phần giữa ≥ 10 điểm. 35 file có khe liên tục ≥ 30 mm. Riêng `239` hở 96 mm, dài 2,6 m, bằng 1,38 bộ.
- **Thiết kế:**
  1. Xếp hạng ô theo `mật độ hiệu dụng = diện tích mảnh / (L_dải × W)`, có tính phần dư mép. Không xếp hạng theo mật độ một hàng.
  2. Nếu phần dư ≥ 30 mm: sinh một dải mép từ các loại mảnh có chiều cao ≤ phần dư trừ khe. Xếp dải này bằng strip packing 1 chiều, và trừ số lượng tương ứng khỏi khối thân.
- **Nghiệm thu:** số file có khe mép ≥ 30 mm ≤ 10. Trung vị `edge_band_drop` giảm ≥ 3 điểm. Tổng `n` không âm.
- **Tiêu chí dừng:** tổng `n` không tăng sau A/B. Giữ phần (1) nếu nó trung tính và giúp giảm `max_edge_gap`.

### BT3. Xếp lại thứ tự biến thể lattice và dồn thời gian

- **Giả thuyết:** 32 biến thể × nhiều ô tốn phần lớn ngân sách Stage 1. Biến thể thắng tập trung theo `SetGroup`. Mọi file đều chạy hết 105 s, kể cả khi `n` không đổi từ rất sớm.
- **Thiết kế:**
  1. Từ trace của M-D và các lần chạy full test, lập bảng `SetGroup` → tần suất thắng của từng biến thể. Chạy các biến thể hay thắng trước. Không bỏ biến thể nào; chỉ đổi thứ tự và ngân sách.
  2. Dùng phần thời gian tiết kiệm được cho BT1 và Stage 2.
  3. Dừng sớm khi `n = n_max_strict`, theo kết quả M7.
- **Chống học tủ:** bảng tần suất lập trên `train`, nghiệm thu trên `holdout` và `stress`. Không có bảng theo từng file.
- **Nghiệm thu:** `holdout` không âm và `train` dương, qua `stat_gate`.
- **Tiêu chí dừng:** `holdout` âm vượt nhiễu.

### BT4. Mảnh cong lấp hốc của mảnh chính

- **Giả thuyết:** sau P2-S0, mảnh cong vẫn được xếp thành dải riêng, và có thể lấp được một phần hốc.
- **Kỳ vọng thấp** (rev 2):
  - Con số 48,6 mm là trung vị của **hốc lớn nhất trên cả tấm**. Hốc này thường nằm ở mép hoặc ở khe nối giữa các vùng lưới, không nằm trong một ô lưới cơ sở `(u, v)`.
  - Mảnh vòng cung dài 180–330 mm khó lọt vào `co_guests` của một ô đơn.
  - BT4 chỉ đáng làm khi còn thời gian sau BT1–BT3.
- **Thiết kế:** mở rộng cơ chế `co_guests` đã có. Đưa mảnh cong vào danh sách khách lấp hốc của ô lưới mảnh chính, khi `bounded_void_r_max` của ô đó ≥ kích thước bao của mảnh cong.
- **Nghiệm thu:** tập 312 bài mảnh cong dương, và `bounded_void_r_max` trung vị giảm.
- **Tiêu chí dừng:** không tăng `n` sau 1 vòng.

### Thứ tự trong P4

1. BT1 làm trước, vì có nhiều dữ liệu ủng hộ nhất.
2. BT2 và BT3 làm song song, vì sửa ở hai chỗ khác nhau trong code.
3. BT4 làm cuối, và có thể bỏ (kỳ vọng thấp).

Mỗi hướng đi trên 1 nhánh riêng. Chỉ merge những hướng đã qua cổng.

---

## 8. Lịch và phụ thuộc

```mermaid
flowchart LR
  P0["P0 Đo nền<br/>M-A..M-F (~1–1,5 ngày máy)"] --> P1["P1 Đóng v13.4a<br/>C1, C2?, E, V"]
  P0 --> DEC{"M-A: D3 do đâu?"}
  P1 --> P2["P2 v13.5a<br/>S0, D1, S3b, S5, S3a, D2"]
  DEC -->|S0| P2
  DEC -->|S1| BT1
  P2 --> P3["P3 v13.5b (nếu M6 kích hoạt)"]
  P2 --> P4["P4 v13.6<br/>BT1 → BT2 ∥ BT3 → BT4"]
  BT1["BT1 Zone LNS"] --> P4
```

| Pha | Công người | Giờ máy | Ghi chú |
|---|---|---|---|
| P0 | 1,5 ngày | khoảng 1–1,5 ngày | Viết script đo M-E. Chạy M-A..M-F song song CI và máy 20 luồng. M-A dùng phễu 2 bước. |
| P1 | 1 ngày | 0,5 ngày | |
| P2 | 4–5 ngày | 3–4 ngày | Mỗi việc A/B 3 lượt: khoảng 6–8 h đồng hồ trên CI 20 shard |
| P3 | 1 ngày | 0,5 ngày | Có điều kiện |
| P4 | 4–8 ngày | 3–5 ngày | BT1: nếu nhánh rẻ đạt thì khoảng 1 ngày; nếu phải viết worker mới thì khoảng 3–4 ngày |

---

### 8.1 Cắt gọn khi gần hạn nộp (rev 3)

Nếu còn **dưới 1 tuần** trước hạn nộp chính thức, chỉ làm theo thứ tự sau. P3 và P4 thành dự phòng.

1. P0 tối thiểu:
   - M-A bước 1 (46 file);
   - M-C (bisect `stress_36`);
   - M-D (trace);
   - M-E (bộ đo);
   - M-F (đo C2, dưới 1 giờ máy). Rev 4 thêm vào, vì bước 2 bên dưới quyết định có làm P1-C2 hay không dựa trên M-F.

   Bỏ M-A bước 2. Rút M-B xuống `strat120` × 3 lượt so với `2054139`.
2. P1: P1-C1 (có thể code song song với P0, vì lỗi đã rõ), P1-E. Chỉ làm P1-C2 nếu M-F cho thấy vượt.
3. P2-S0, P2-D1, P2-S3b, mỗi việc A/B 3 lượt trên tập con liên quan cộng `strat120`.

Nếu còn **dưới 3 ngày**: chỉ làm P1-C1 và tag `v13.4a` sau khi `strat120` × 3 lượt không âm. Mọi thay đổi solver để sau hạn nộp.

## 9. Rủi ro

| Rủi ro | Cách giảm |
|---|---|
| Sửa ô lưới làm vỡ golden | Chỉ sửa danh sách extended. Lấy lại golden phải có quyết định riêng. |
| Tối ưu tủ trên `train` | `holdout` là cổng bắt buộc. Không có bảng theo từng file. |
| Phần tăng chỉ là nhiễu | `stat_gate` với ≥ 3 lượt, `B = max(...)`. Không đọc ±1 từng file. |
| Phần cứng thi khác CI | M-A có chạy trên máy 20 luồng. Chốt mỗi pha bằng 1 lượt trên máy thi. |
| BT1 ăn thời gian của Stage 2 | Trần 30%. Chỉ bật theo điều kiện. Có tiêu chí dừng. |
| Sửa luồng chung (D1) làm hại bài thường | A/B trên `strat120` và `stress`. |
| Báo cáo lại suy diễn quá dữ liệu | Mỗi kết luận phải ghi: số lượt, máy, commit, mốc so sánh. |

---

## 10. Đối chiếu với `remediation_plan_v13_4.md` (F1–F10)

| F | Giữ, sửa hay bỏ | Lý do |
|---|---|---|
| F1 (`stress_36`) | **Sửa:** chuyển sang P2-D1, thêm bisect M-C | Đường tắt chỉ có từ `dc43f80`. V10 và V11.3 đạt 7–8 qua luồng chung, nên mức tụt nằm ở luồng chung. Không chặn `v13.4a` khi chưa biết `2054139` ra bao nhiêu. |
| F2 (`--dir`) | Giữ (P1-C1) | Sửa tên trường thành `cli.time_limit`. |
| F3 (C2) | **Sửa:** đo trước (M-F), sửa sau, chỉ 1 cách | Đây mới là rủi ro trên lý thuyết. |
| F4 (cổng, đính chính) | Giữ (M-B, P1-E) | Sửa F4(b): số R đo trên lưới chỉ sai ở **từng file**. Phân bố toàn tập chỉ lệch 7–15%: đo trên đa giác trung vị 48,6 mm, đo trên lưới 49,8 mm. |
| F5 (S0) | **Sửa:** chỉ đổi danh sách extended | `GOLDEN` có `set_000547`, là bài mảnh cong. Ghi phần `deadline` cắt `θ_h` là giả thuyết. |
| F6 (S3) | Giữ, tách thành P2-S3b và P2-S3a / BT2 | |
| F7 (D2) | **Sửa:** chờ M-D; link đúng là `try_append_sets_into_tail_and_cavities` | Link `constructive.rs#L2530` trỏ vào một test. |
| F8 (D4, S5) | Giữ (P2-S5) | |
| F9 (D5) | **Sửa:** có điều kiện theo M6 (P3) | `--deterministic` không giảm nhiễu khi thi. |
| F10 (ảnh, chỉ số) | Giữ (M-E, P1-V) | Đo trên đa giác, không đo trên lưới pixel. |
| — | **Thêm:** M-A tách 3 giả thuyết của D3, BT1–BT4, tiêu chí dừng, bảng giờ máy | `remediation_plan_v13_4.md` chưa có các phần này. |

---

## 11. Không làm

- Không sửa code trước khi P0 có số liệu, trừ P1-C1 (lỗi có bằng chứng trực tiếp trong code).
- Không thay `Instant::now()` hàng loạt: còn 314 chỗ trong production, và đây không phải khuyết điểm.
- Không tăng `--time-limit` mặc định quá 105 s để lấy điểm.
- Không đưa số `n_gap` làm mục tiêu.
- Không merge một hướng P4 vì "trông đẹp trên ảnh" mà `stat_gate` không dương.

---

## 12. Rev 2 (đối chiếu góp ý sau khi rà code)

| # | Sửa | Kiểm trong code |
|---|---|---|
| 1 | P2-S0: bỏ việc đổi thứ tự sinh góc. Ghi chú việc đưa `est_copies` / `sheet_w` lên trước. Ghi giới hạn tác động trên `pcs650`. | `arc_pool` dùng chung (`lattice.rs:1243-1245`); `est_copies` ở `:1391`; nhánh mảnh cong ở `:1242`; biến thể extended được thêm 25% `seed_budget` (`sparrow.rs:1265-1266`) |
| 2 | BT1: thêm bước 0 (nâng cấp cơ chế có sẵn trước). Chỉ viết worker mới khi bị giới hạn về cấu trúc. | `build_excavated_frontier_seed` bị chặn `total_pieces ≤ 650` (`sparrow.rs:1276`); `run_tail_frontier_worker` (`:4430`); Active-Subproblem (`:2880`) |
| 3 | M-A: phễu 2 bước. Bước 1 khoảng 12 h CPU thay vì 122 h. | — |
| 4 | P1-C1: chặn trường hợp thư mục vào trùng thư mục ra. Lưu ý code hiện tại đã ghi đè file đề khi chạy `--dir A A`. | `out_path = out_dir.join(fname)` (`main.rs:400`) |
| 5 | BT4: hạ kỳ vọng. | 48,6 mm là hốc lớn nhất của cả tấm, không phải hốc trong một ô lưới |

## 13. Rev 3

| # | Sửa | Kiểm trong code |
|---|---|---|
| 1 | P1-C1: so `canonicalize` sau `create_dir_all`, không so lúc phân tích tham số CLI. Thêm test cho trường hợp thư mục ra chưa tồn tại. | `create_dir_all(out_dir)` ở `main.rs:389` |
| 2 | BT1: giữ kiểm tra `deadline` ở vòng pre-harvest khi nới ngưỡng. Thêm nhánh nâng cấp `excavate.rs` trước khi viết worker mới. Câu "Fast-CDE nhanh hơn" ghi là giả thuyết. | `strip_pack.rs:1910-1911`; `excavate.rs:153`, `:181`, `:317`; `assign_canonical_set_ids` ở `strip_pack.rs:1650`; `optimize_cde_strip` ở `sparrow_ng.rs:215` (góp ý ghi nhầm là excavate.rs) |
| 3 | Mermaid: đổi "~2 ngày máy" thành "~1–1,5 ngày máy". | — |
| 4 | Thêm §8.1: thứ tự cắt gọn khi còn < 1 tuần và < 3 ngày. | — |

## 14. Rev 4

| # | Sửa | Kiểm |
|---|---|---|
| 1 | §8.1 (còn < 1 tuần): thêm M-F vào P0 tối thiểu. Trước đó bước 2 cần kết quả M-F nhưng bước 1 không chạy M-F. | — |
| 2 | M-C: thêm bước chốt commit V11.3. Ứng viên là `f648d8d`. Phải xác nhận qua lịch sử workflow và phải ra lại `n = 7` trên `stress_36` trước khi bisect. | Không có tag V11.3. `fa74b84` và `be6e989` đều không phải commit solver (`git log -- fabric-nest/src`). |

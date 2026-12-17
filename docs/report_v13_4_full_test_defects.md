# Báo cáo khuyết điểm sau full test `v13.4a-rc` (`feat/v13.4` @ `f0a5e76`)

- Ngày lập: 2026-12-17. Báo cáo này chỉ phân tích, không sửa code.
- Đầu vào:
  - 1.000 nghiệm ở [output_web/v13.4/v10_full_results/](../output_web/v13.4/v10_full_results/summary.md), cùng 4 bảng cổng.
  - Hai báo cáo [report_v13_4_full_1000.md](report_v13_4_full_1000.md) và [report_v13_4a_ci.md](report_v13_4a_ci.md).
  - Diff của 8 commit `e553519..f0a5e76`.
- Cách kiểm:
  - Tự tính lại `n`, `util`, `WA`, `used_max_x`, đuôi phải và mật độ lõi cho từng file từ JSON nghiệm và `train/`.
  - So với `output_web/v13` (V13_CI), `tools/ci_reference_full.csv` và `tools/oracle_baseline.csv`.
  - Script ở scratchpad (`full_audit.py`), không nằm trong repo.
- Giới hạn: không có dữ liệu từng file của `holdout`, `stress` và `adversarial` ở máy cục bộ. Số liệu của ba bộ này lấy từ `report_v13_4a_ci.md`.

---

## 0. Kết luận nhanh

Các số tổng hợp của hai báo cáo **tái lập đúng**:
- `total_n` = 18.759, và 0 bộ thiếu mảnh.
- Thắng/thua so với V13_CI là 26/12.
- Trên 962 file hòa: 132 file ngắn hơn, 103 file dài hơn.
- `tail_ratio ≥ 0,7` có 111 file; `≥ 1,0` có 11 file.

Bản này đúng hình học và đúng giờ trên CI. Còn 4 nhóm khuyết điểm:

| # | Khuyết điểm | Loại | Mức |
|---|---|---|---|
| D1 | `stress_36_n1_diagonal_long_beam` tụt 8 → 7 → **4** qua V10 → V11.3 → v13.4 | Hồi quy solver | **Cao** |
| D2 | Không tìm được nghiệm `n+1` dù còn dư ≥ 1 bộ ở đuôi phải (7 file; 6 file trong đó dưới 80%). Lỗi kéo dài qua mọi bản CI. | Điểm yếu solver | **Cao** |
| D3 | `pcs650` / `UltraDense650` thua V9 audit −33 bộ. Giả thuyết "do phần cứng" chưa được kiểm. | Điểm yếu chưa rõ nguyên nhân | Trung bình–Cao |
| D4 | Nhóm ít bộ nhiều loại mảnh (`GiantMacroLowN`, holdout `low_n_many_types`) gần như không qua sàn 80% | Điểm yếu solver | Trung bình |
| D5 | Cùng commit, cùng `--seed 42` nhưng `n` khác nhau (3/120 file lệch ±1) | Không tất định | Trung bình |
| E1–E6 | Kết luận trong hai báo cáo: suy diễn quá dữ liệu, quy sai nguyên nhân, sai số | Đo đạc và diễn giải | Trung bình |
| C1–C5 | Full test không chạm `--dir` (WP-A4), không chạm dải 10k–100k mảnh của WP-A2, chưa có A/B và Pha M | Lỗ hổng phạm vi kiểm thử | **Cao** đối với cổng `v13.4a` |
| S0–S6 | Soi 1.000 ảnh SVG (xem §6). S0: mảnh vòng cung không được thử kiểu `H_stack` (lỗi có từ `5fc68b0`/`dd90e29`, không phải từ v13.4). S1: 1/4 bên phải thưa hơn lõi 6,3 điểm (884 file). Ngoài ra: đường nối giữa các vùng lưới hở, dải mép trống (khe tới 96 mm), hốc trong lõi, khuôn bộ lặp cứng. | Khuyết điểm hình học | **Cao** (S0/S1 là ứng viên giải thích D3) |

Kết luận: **chưa đủ điều kiện gắn tag `v13.4a`**.
- Lý do chính không phải chất lượng nghiệm, mà là cổng chưa được đo đúng cách: thiếu A/B với `2054139`, chỉ có 1 lượt chạy, máy 4 vCPU.
- Ngoài ra còn D1 là hồi quy thật, chưa có nguyên nhân.

---

## 1. Khuyết điểm của solver lộ ra qua full test

### D1. `stress_36_n1_diagonal_long_beam`: −50% so với V10 (Cao)

| Bản | `n` | Nguồn |
|---|---:|---|
| Trước V11.3 | 8 | `docs/v11_3_per_test_before_after.csv` |
| V11.3_CI | 7 | như trên |
| **v13.4a-rc** | **4** | `report_v13_4a_ci.md` §4.2 |

- Đầu vào chỉ có 1 dầm `6040 × 80`, dài hơn `L = 6000`, nên bắt buộc xếp chéo. Bài này do `router::try_diagonal_needle_fastpath` xử lý (`router.rs:201`).
- Mức tụt −3 lớn gấp 3 lần mọi dao động nhiễu đã đo (`max |Δn| = 1`), nên đây là **hồi quy thật**, không phải nhiễu.
- Ngược lại, `adv_09` (kim `6150 × 4`) tăng 7 → 25. Hai bài cùng nhánh xếp chéo nhưng đi ngược chiều nhau. Có thể bản sửa cho kim mảnh đã làm hỏng trường hợp dầm rộng.
- Đã kiểm và loại một nghi phạm: `cde_float_pad_for_sheet` (commit `9e609cb`) vẫn giữ `0,003` ở tấm 6000 × 1500, nên commit này không phải nguyên nhân.
- **Vì sao đường tắt xếp chéo không cứu được** (theo trace trong `remediation_plan_v13_4.md` F1; mình chưa tự chạy lại trace; phần hình học và code đã kiểm):
  - Thanh phải nghiêng ít nhất `θ_min ≈ 7,4°` mới lọt chiều dài 6000. Ở 7,5°, thanh chiếm chiều cao `rh ≈ 868 mm`. Bước xếp chồng là `81 / cos 7,5° ≈ 81,7 mm`, nên xếp được 8 thanh.
  - `try_diagonal_needle_fastpath` chỉ quét `±18 mrad` (khoảng ±1,03°) quanh các góc ứng viên (`router.rs:234`), trong đó có góc đường chéo tấm 14,04°. Ở 13–15°, `rh ≈ 1.437 mm`, nên chỉ đặt được 1–3 thanh. Theo trace, Stage 1 dừng ở 3 thanh, SparrowNG nâng lên 4.
- **Phần chưa giải thích được:** `try_diagonal_needle_fastpath` chỉ có từ `dc43f80` (V13, 2026-12-15). V10 (n = 8) và V11.3 (n = 7) chưa có đường tắt này mà vẫn đạt 7–8 qua luồng chung Stage 1/2. Vậy mức tụt 7 → 4 nằm ở luồng chung, sau V11.3. Sửa cửa sổ góc có thể đưa bài này lên 8, nhưng sẽ che mất hồi quy ở luồng chung. Bước tiếp theo:
  1. Chạy `stress_36` trên `2054139` để biết đây có phải hồi quy của v13.4 không.
  2. Bisect từ V11.3 đến `dc43f80`, với tiêu chí "luồng chung còn đạt ≥ 7 hay không".
- **Kết quả M-C (2026-12-18, [report_v13_5_p0.md](report_v13_5_p0.md) §4):**
  - `2054139` ra 4/4/4, nên **không phải hồi quy của v13.4**.
  - Commit hỏng đầu tiên là `dc43f80` (V13); `00b9e83` (V12) ra 7.
  - Trace: Stage 2 của V13 có `evals/s = 0` suốt 104,7 s ở `n = 5`.
- Đây là ca duy nhất trong cả 1.342 lần chạy tụt hơn 1 bộ. Không cổng nào bắt được nó: `regression_gate` chỉ chạy trên `train`, và báo cáo CI chỉ ghi "cần điều tra".

### D2. Không tìm ra `n+1` dù đuôi phải còn đủ chỗ (Cao)

7 file thua Oracle mà đuôi phải trống còn dài hơn chiều dài trung bình của 1 bộ (`tail_ratio ≥ 1,0`). 6 file trong số đó đang dưới 80%:

| File | `n` hiện tại | Đuôi trống | `tail_ratio` | Util |
|---|---:|---:|---:|---:|
| `set_000481` | 14 | 428,6 mm | 1,08 | 76,99% |
| `set_000119` | 15 | 385,3 mm | 1,03 | 78,53% |
| `set_000741` | 12 | 467,7 mm | 1,01 | 77,66% |
| `set_000487` | 12 | 467,2 mm | 1,01 | 73,24% |
| `set_000837` | 17 | 336,3 mm | 1,01 | 78,75% |
| `set_000315` | 16 | 355,3 mm | 1,01 | 78,58% |

Sửa lại cách diễn giải "Cơ chế 1" trong `report_v13_4_full_1000.md` §4.1:
- **Đuôi dài là hệ quả, không phải nguyên nhân.** Thiếu 1 bộ thì `used_max_x` ngắn đi, nên đuôi tự dài ra. Vì vậy tỷ lệ `tail_ratio ≥ 0,7` cao hơn ở nhóm thua Oracle (29,4%, so với 8,2% ở nhóm còn lại) là điều tất nhiên.
- Mật độ lõi của hai nhóm gần như bằng nhau (82,36% so với 82,45%). Nén lõi tốt hơn sẽ không lấy lại được bộ đã mất.
- Lỗi thật nằm ở **bước tìm nghiệm `n+1`** của Stage 2 (Sparrow) và Stage 1D: bước này không tìm ra nghiệm `n+1` dù diện tích cho phép. Đề xuất "nén dịch trái / đào khe đuôi" trong §5.2 nhắm sai chỗ.
- Đây là lỗi **mãn tính**: mọi bản CI đều cho cùng kết quả, ví dụ `set_000439` = 21 và `set_000481` = 14 ở cả V9_CI, V11.1_CI, V13_CI và v13.4.
  - Giá trị Oracle cao hơn đến từ V7 và V9 chạy trên máy khác.
  - Vậy đây không phải hồi quy, mà là trường hợp chưa bao giờ giải được trên CI.

### D3. `pcs650` thua V9 audit −33 bộ; nguyên nhân phần cứng chưa được chứng minh (Trung bình–Cao)

- §4.2 và §5 của hai báo cáo quy khoảng cách này cho phần cứng (CI 4 vCPU so với máy nhiều luồng hơn). Bằng chứng duy nhất: V9_CI cũng thấp.
- Như vậy mới chỉ chứng minh được "trên CI thì bản nào cũng thấp". Chưa chứng minh được "trên 20 luồng v13.4 sẽ đạt mức của V9 audit".
- Cấu hình của máy V9 audit cũng không được ghi lại.
- Ảnh hưởng: nếu giả thuyết sai, `pcs650` là chỗ mất bộ lớn nhất (−39 so với Oracle) và đang bị gác lại.
- Cách đóng: chạy M1 trên máy thi 20 luồng với cả V9 (`results_1000_Hackathon-v7v9` có commit) và `f0a5e76`, trên 84 file `pcs650` × 3 lượt.

### D4. Nhóm ít bộ, nhiều loại mảnh (Trung bình)

- Trong `train`, `GiantMacroLowN` có 187/257 file dưới 80% (util trung bình 77,88%).
- Trong holdout, `low_n_many_types` chỉ có 1/30 file đạt ≥ 80% (util trung bình 72,70%, thấp nhất 62,69%).
- Câu "nhóm này đã ngang Oracle (+0), đừng dồn công" (§5.4 và §5.2) dựa trên một tiền đề sai: **Oracle là max của các bản cũ, không phải cận trên.** Ngang Oracle chỉ có nghĩa là không tệ hơn trước.
- `n_gap − n` trung bình 2,08 là nhỏ, nhưng khi `n` nhỏ thì +1 bộ đáng 5–10 điểm util. Ví dụ `set_000706`: 72,22% → 80,24%.

### D5. Không tất định dù cố định seed (Trung bình)

- `strat120` và `full` cùng chạy commit `f0a5e76`, cùng `--seed 42`, nhưng 3/120 file lệch ±1:
  - `set_000175`: 15 / 16
  - `set_000564`: 31 / 30
  - `set_000584`: 27 / 26
- Nguyên nhân khớp với K2: các worker Stage 2 đua nhau, kết quả nào xong trước thì được nhận, và thứ tự xong phụ thuộc lịch chạy của OS.
- Ước tính khoảng 25 file / 1.000 sẽ lệch giữa hai lần chạy giống hệt nhau. Mọi so sánh thắng/thua ±1 từng file chỉ dựa trên 1 lượt đều không tin được (xem E1, E2).
- Báo cáo CI kết luận "chưa kích hoạt A1" vì độ lệch trung bình 0,025 rất nhỏ so với ngưỡng 1,0. Kết luận này hợp lệ cho câu hỏi về điểm số. Nhưng nó không giải quyết được việc **không tái lập được kết quả**, thứ cần có khi nộp bài hoặc khi chấm lại.

---

## 2. Sai sót trong kết luận của hai báo cáo

| # | Chỗ | Vấn đề | Đúng là |
|---|---|---|---|
| E1 | CI §3.1: "vượt rõ V13_CI (+14, 26W/12L)" | Chỉ có 1 lượt chạy. Riêng nhiễu đã sinh khoảng 25 file lệch. Kiểm định dấu 26/38 cho p ≈ 0,017 (một phía). | Có tín hiệu cải thiện, nhưng yếu. Cần ≥ 3 lượt và `stat_gate` mới gọi là "vượt". |
| E2 | Full §4.2, §5.3: "3 ca tụt thực sự so với V11.3_CI: `set_000797`, `set_000709`, `set_000926`" | `set_000926` = 32 và `set_000709` = 27 **bằng V13_CI**, nên v13.4 không làm tụt. `set_000584` tự lệch 27/26 ngay trong cùng commit. | Chỉ `set_000797` thua V13_CI (32 → 31, ±1, nằm trong nhiễu). Không nên mổ xẻ trace từng ca ±1. |
| E3 | CI §3.3: dùng 3/120 làm "độ nhiễu thực tế" | Chỉ có 2 lượt, cùng seed, cùng loại VM, nên đây là **cận dưới** của nhiễu. | Không thay được M6 (10 file × 5 lượt). |
| E4 | CI §4: `holdout` +7, `stress` +40, `adversarial` +17.388 | So với **V11.3_CI**, không phải V13_CI, nên không quy được cho v13.4. Phần tăng lại dồn vào 1 file: `stress_00` đóng góp +32/+40, `adv_01` đóng góp +17.001/+17.388. | Phải so với V13_CI và báo từng file. Tổng `n` của `adversarial` bị `adv_03` (1.000.000) lấn át, nên vô nghĩa. |
| E5 | Full §1, §3.1: `WA = 1.736.947.775,88` | Sai số học. | `1.736.947.779,89 mm²` (khớp `summary.md` và kết quả tự tính). |
| E6 | CI §3.1: "RAM trung bình 186 MB, **tăng** so với 198 MB" | 186 nhỏ hơn 198, nên câu tự mâu thuẫn. `summary.md` cũng ghi `time_limit=<=120s` thay vì 105. | Sửa câu. Ghi đúng TL trong provenance. |

---

## 3. Lỗ hổng phạm vi kiểm thử

### C1. Full test không chạy `--dir` (WP-A4) (Cao)

- `tools/benchmark.py` gọi binary cho từng file một. CI chỉ dùng `--verify-only --dir`, và chế độ này chạy trong cùng tiến trình.
- Như vậy đường chạy tiến trình con của `run_dir_solve_with` / `spawn_child_solve` (`main.rs:350-418`) chỉ được kiểm bởi 2 unit test (`main.rs:624`, `:677`).
- Hai rủi ro trong code, chưa có test nào chạm tới:
  - **Giữ file cũ:** khi tiến trình con lỗi, cha chỉ ghi nghiệm rỗng nếu `read_solution(out)` lỗi. Nếu thư mục ra còn file hợp lệ từ lần chạy trước, và tiến trình con chết mà không ghi gì (OOM-kill, tràn stack: các lỗi này không chạy panic hook), thì **nghiệm cũ được giữ lại âm thầm**. Exit code là FAILURE, nhưng file vẫn trông như hợp lệ.
  - **Không có timeout ở tiến trình cha:** `Command::status()` chờ vô hạn. Nếu watchdog của tiến trình con không thoát được (ví dụ kẹt khi ghi đĩa), cả lô `--dir` treo.

### C2. Dải 10k–100k mảnh của WP-A2 chưa được đo (Trung bình)

- Phần dự trữ sau khi giải chỉ bật khi số mảnh vượt 10.000: `reserve = min(5,1 µs × mảnh, 0,4·TL, 5 s)` (`mod.rs`, `post_solve_deadline`). Hằng số 5,1 µs tính cho **1 lần verify** cộng ghi JSON.
- Nhánh không-huge (≤ 100.000 mảnh, `LATTICE_SEQ_PIECES`) lại gọi `select_final` trên tối đa 3 ứng viên: `best_sol`, `s1_sol`, snapshot. Hàm verify từng ứng viên khác nhau (`mod.rs:1149-1182`).
- Ở 100k mảnh:
  - chi phí xấu nhất ≈ 3 × 4,24 + 0,85 ≈ 13,6 µs/mảnh ≈ **1,36 s**;
  - phần dự trữ chỉ có 0,51 s;
  - có thể vượt deadline khoảng 0,85 s, cộng thêm 0,42 s nếu `reconcile_with_snapshot` phải verify thêm.
- Không file nào trong 1.342 lần chạy rơi vào dải này mà chạy hết giờ (`adv_00` / `adv_02` dừng ở khoảng 16,5 s). Vì vậy kết quả "0/1.342 file vượt TL + 1 s" **không bao phủ** rủi ro này.

### C3. Cổng `v13.4a` chưa được đo theo đúng định nghĩa (Cao)

- Chưa có A/B 3 lượt với `2054139` trên cùng máy (M1, M2), nên `stat_gate` chưa chạy.
- Chưa chạy đa gap (M3), độ lệch (M6) và `--early-stop` (M7).
- Toàn bộ số liệu chỉ có 1 lượt, đo trên máy 4 vCPU, khác máy thi 20 luồng.
- Báo cáo CI đã tự ghi nhận các thiếu sót này (§6.2). Báo cáo này nhấn mạnh rằng các con số "+14", "+58" chưa phải bằng chứng của cổng.

### C4. Không bật `FABRIC_NEST_TRACE` trong full test (Trung bình)

- Không có thời gian từng stage, cũng không có `t_select_final` / `t_write`, nên không chẩn đoán được D1–D3.
- Trace WP-A2.1 đã có trong code nhưng chưa được thu thập lần nào ở 105 s.

### C5. RAM 1,53 GB ở `adv_03` (Thấp–Trung bình)

- Mức này dưới ngưỡng B2 (2 GB). Nhưng giới hạn RAM của máy chấm chưa được xác nhận.
- Đây là lần chạy duy nhất trên 1 GB.

---

## 4. Những gì đã kiểm và đạt

- 1.000/1.000 file hợp lệ. 0 bộ thiếu mảnh. Tất cả là tấm 6000 × 1500.
- Thời gian chạy lớn nhất 105,31 s, 0 lần watchdog cắt. Thời gian đo bằng `perf_counter` bao quanh tiến trình (`benchmark.py:127-129`), nên đã gồm cả I/O sau khi giải.
- WP-A2.3 (dùng lại `VerifyReport`): mọi chỗ gán `best_sol` trên đường chính đều cập nhật `best_s1_rep` (`mod.rs:1560`, `1582`, `1610` gán `None`, `1810`). Stage 2 không chạy khi `is_huge`. Bộ nhớ đệm nhất quán, không có đường nào bỏ sót verify.
- WP-A5 ở `constructive.rs:1902`: đổi `take().unwrap()` thành `take()` trước điều kiện. Hành vi tương đương, vì code cũ cũng gán `best = None` ở cả hai nhánh.

---

## 5. Thứ tự xử lý đề xuất (không sửa code trong báo cáo này)

1. **D1:** đã biết vì sao đường tắt xếp chéo không cứu được (cửa sổ `±18 mrad` không với tới `θ_min ≈ 7,4°`). Còn phải chạy `2054139` và bisect hồi quy của luồng chung từ V11.3 đến `dc43f80` (xem §1-D1). Đây là hồi quy thật duy nhất có biên độ lớn.
2. **C3 + D3:** M1/M2 trên máy thi 20 luồng (A/B với `2054139`, 3 lượt, bật trace), cộng V9 trên 84 file `pcs650`. Kết quả này quyết định có gắn tag `v13.4a` hay không, và kiểm luôn giả thuyết phần cứng.
3. **D2 + D4:** dùng trace của bước 2 để xem Stage 2 dành bao nhiêu thời gian cho mức `n+1` trên 7 file ở §1-D2 và trên `low_n_many_types`.
4. **C1, C2:**
   - thêm 1 lượt `--dir` trên `strat120` vào CI (đổi workflow, không đổi solver);
   - tạo 1 input khoảng 50k–100k mảnh để đo `t_select_final` ở 105 s.
5. **E1–E6:** sửa hai báo cáo. Bỏ việc mổ xẻ từng ca ±1. Đổi mốc so sánh của holdout / stress / adversarial sang V13_CI.

---

## 6. Soi 1.000 ảnh SVG (`output_web/v13.4/v10_full_results/images`)

> Sửa lần 2: đối chiếu với báo cáo độc lập "Kiểm định khuyết điểm trên 1.000 ảnh SVG (v13.4)" (K1–K7).
> - Thêm **S0** (chọn ô lưới cho mảnh vòng cung). Mục này lấy từ K1 và đã sửa lại thời điểm sinh lỗi.
> - Sửa câu sai ở S4 về bán kính lỗ.
> - Bổ sung số đo cho S3 và S6.
> - Viết lại §6.4 cho D3: hiện có 3 giả thuyết cạnh tranh (phần cứng, S0, S1), chưa tách được.
>
> Sửa lần 3: S0, bỏ nhận xét sai rằng −70 và −55/−57 mâu thuẫn nhau (theo `remediation_plan_v13_4.md` F4(a)).
>
> Sửa lần 4:
> - D1 / §5: thêm lý do đường tắt xếp chéo không cứu được, và phần hồi quy của luồng chung còn chưa giải thích.
> - S1 / S4: số của mình (đo chính xác trên đa giác) là mốc chính; số độc lập (lưới 3 mm/px) chỉ để tham khảo.
> - S3: ghi vị trí code của cơ chế (b).
> - Sửa "2 giả thuyết" thành "3 giả thuyết".

### 6.1 Cách soi

- **Xem bằng mắt cả 1.000 ảnh.**
  - 10 tấm contact sheet, mỗi tấm 100 ảnh. Mỗi ảnh có vạch đỏ đánh dấu `used_max_x`.
  - Phóng to thêm 10 ca điển hình.
  - Ảnh nằm ở [analysis_v13_4_svg/](../analysis_v13_4_svg/); ảnh phóng to ở `detail/`.
- **Đo trên chính đa giác trong SVG** (`svg_audit.py`, `svg_zones.py`):
  - SVG có khớp JSON không;
  - lỗ trống bên trong (vùng cách mọi mảnh ≥ 1 mm);
  - mật độ theo 20 cửa sổ dọc trục x;
  - mật độ dải mép trên và dưới, mỗi dải 40 mm.
- **Đọc code** `lattice.rs` để kiểm chứng K1. Dùng `git log -S` để tìm commit sinh ra từng phần của lỗi.

### 6.2 Các mục đạt

- 1.000/1.000 SVG khớp JSON:
  - cùng số đa giác, cùng `set_id` / `piece_id`;
  - tọa độ lệch ≤ 2e-3 mm (SVG làm tròn 4 chữ số);
  - header `n=` / `placements=` đúng.
- Mọi bố cục đều chạm mép trái (`xmin = 0`). Không có bộ nào thiếu mảnh.
- Báo cáo độc lập đo thêm trên tọa độ SVG và kết luận:
  - 0 đa giác lỗi;
  - 0 tràn biên;
  - 0 chồng lấn;
  - khe nhỏ nhất `1,000420 mm`.

  Kết quả này khớp với `--verify-only` (1.000/1.000 VALID).

### 6.3 Khuyết điểm hình học thấy được trên ảnh

#### S0. Mảnh vòng cung gần như không bao giờ được thử kiểu cột chồng ngang (`H_stack`)

Lấy từ K1 của báo cáo độc lập. Mình đã kiểm code và sửa lại thời điểm sinh lỗi.

**Đã kiểm trong code (đúng):**
1. `lattice.rs:1251-1270`, trong `best_cells_for_spec_multi`, nhánh mảnh vòng cung:
   - Mảng ô được sắp theo `strip_density`.
   - Vòng `for want_horiz in [true, false]` đưa tối đa `max(k/2, 2)` ô `V_row` (`u.y = 0`, dây cung đứng xếp hàng `(((`) lên đầu mảng.
   - Ô `H_stack` (dây cung ngang, cột chữ `C` chồng theo +y) chỉ bắt đầu từ chỉ số `k/2`.
2. `lattice.rs:2160-2165` đặt `k = 8` (classic) và `k = 10` (extended). Vì vậy `H_stack` nằm ở chỉ số 4..7 hoặc 5..9.
3. `lattice.rs:4976-5000`: `try_indices` chỉ lấy `0..2` hoặc `0..3` (classic), `0..3` hoặc `0..4` (extended).
   - Biến thể duy nhất chạm được `H_stack` là `prefer_bulk_cell` (`v_mod == 5`, `lattice.rs:4136`), vì nó duyệt mảng từ cuối.
   - Vòng bổ sung `is_flat_orthogonal()` đòi `u.y ≈ 0` (`lattice.rs:45-47`), nên phần lớn ô `H_stack` có trượt cột cũng bị bỏ qua.

**Sửa so với K1:**

| Khẳng định trong K1 | Thực tế | Bằng chứng |
|---|---|---|
| "`v13.4` nâng `k` từ 6 lên 8/10" | `k = 8/10` có từ **`dd90e29` (V11, 2026-12-14)** | `git log -S"CellSelection { k: 8, extended: false }"` |
| "bỏ mất nhánh xoay vòng `(ci + variant + band_pos)` của V9" | Bỏ ở **`5fc68b0` (V9 chiral, 2026-12-13)**. Commit `0f5c308` vẫn còn nhánh này, cùng `k = 6`. | `git log -S"(ci + variant + band_pos)"`. Thứ tự: `0f5c308` < `5fc68b0` < `dd90e29` |
| Đây là lỗi của `v13.4` | V11.1_CI, V11.3_CI và V13_CI **đều đã mang lỗi**. Đây là lỗi mãn tính, không phải hồi quy của v13.4. | Như trên |
| "Khoảng cách −70 bộ … không chủ yếu do thiếu luồng CPU" | **Chưa chứng minh.** Ở 6 file thua nặng nhất, V9_CI (4 vCPU) cho `n` gần như bằng v13.4: `547` 26/26, `709` 27/27, `926` 32/32, `823` 31/32, `584` 26/26, `797` 32/31. Nếu V9_CI chạy `0f5c308` (vẫn còn `H_stack`) thì phần cứng mới là nguyên nhân chính. Nếu V9_CI chạy từ `5fc68b0` trở đi thì hai nguyên nhân lẫn vào nhau. Hiện không có ghi chép V9_CI chạy commit nào. | `tools/ci_reference_full.csv` |
| "134 bài lật `H_stack -> V_row`, −55 bộ so với `v7v9`" | Đây là **tương quan**: kiểu xếp và việc mất bộ cùng xảy ra. Chưa chứng minh được kiểu xếp gây mất bộ. *Đính chính (sửa lần 3):* bản trước ghi "−70 lệch với −55/−57" là sai. −70 là tổng của cả 312 bài mảnh cong so với `v7v9` (−5 `H_stack`, −62 `V_row`, −3 `Mixed`). −55 / −57 là tập con 134 bài đã chuyển từ `H_stack` sang `V_row`, so với `v7v9` / Oracle. Hai con số khớp nhau. | Báo cáo độc lập; `remediation_plan_v13_4.md` F4(a) |

**Đánh giá:**
- Đây là lỗi thiết kế có thật: 21/22 biến thể không bao giờ thử một hướng xếp hợp lệ.
- Mức thiệt hại chỉ xác định được bằng **A/B trên cùng máy** với 312 bài có mảnh cong (§6.6 bước 1).
- Mức: **Cao** về khả năng thu hồi bộ, **chưa đo được** về mức thiệt hại thật.

#### S1–S6

| # | Mẫu lỗi | Đo trên 1.000 ảnh | Ca điển hình (`detail/`) |
|---|---|---|---|
| **S1** | **"Bãi gom phần dư" ở 1/4 bên phải.** Phần trái là lưới đều. Phần phải gom các mảnh của mấy bộ cuối thành cột rời, xoay lung tung, có khoảng trắng lớn giữa các cột. | Mật độ 75% đầu trung bình 84,0%, 25% cuối 77,7% (tụt 6,3 điểm). **884/1.000** file có cửa sổ thưa nhất nằm trong 1/4 cuối. 209 file tụt ≥ 10 điểm; 42 file tụt ≥ 15 điểm. Báo cáo độc lập đo trên lưới 3 mm/px ra 87,2% → 81,6%, với 863 / 171 / 34 file. Hiện tượng giống nhau, nhưng mức tuyệt đối cao hơn khoảng 3 điểm: khe 1 mm bị lấp khi đo trên lưới, nên mật độ phồng lên. **Dùng số đo trên đa giác làm mốc.** | `823` (nửa phải toàn cột vụn), `547`, `003`; độc lập: `579` (tụt 21,4 điểm) |
| **S2** | **Ghép 2–5 chế độ lưới khác hướng.** Đường nối giữa các vùng hở và không được nén. | Cửa sổ dày nhất trừ cửa sổ thưa nhất: trung bình 24,3 điểm. 292 file có cửa sổ < 60%, 75 file < 50%. Độc lập: 150 file có khe sụt ≥ 10 điểm ngay giữa lõi; nặng nhất `056` (29,7 điểm). | `087`, `760`, `948`, `003` |
| **S3** | **Dải trắng sát mép trên/dưới.** Có 2 cơ chế: (a) số hàng lưới không khớp `W`, nên dư một hành lang dọc mép; (b) mảnh cong bị rải dọc mép trên, khiến khối thân chính mất 1 hàng. Nguyên nhân ở `lattice.rs:4015`: `lattice_specs.iter().chain(arc_specs.iter())` đưa cả mảnh cong vào `reserved_roof_specs`, rồi `y_body_hi` bị trừ đi chiều cao dải trần. Lệch pha từng cột cũng để hở đầu/cuối cột. | Dải 40 mm ở mép có mật độ 63–65%, giữa tấm 83,5%. 913 file có mép kém giữa ≥ 10 điểm. Độc lập đo dải 45 mm so với lõi `[90, 1410]`: 721 file. **Khe liên tục ≥ 30 mm: 35 file; ≥ 50 mm: 8 file; tối đa 96 mm** (`239`, dài 2,6 m, bằng 138,5% diện tích 1 bộ). Một phần do mảnh cong không áp được vào mép thẳng. | `087` (hở đáy khoảng 60 mm), `481`, `760`; độc lập: `239` (a), `339` (b) |
| **S4** | **Khoảng trống còn nhiều, có cả hốc lớn, nhưng không hốc nào chứa được mảnh lớn nhất.** Diện tích trống bên trong `[0, used_max_x]` có trung vị **3,1 lần diện tích 1 bộ** (độc lập đo ra 2,67). | Số lỗ trung vị 376 / file. Không lỗ nào trong 1.000 file chứa chắc chắn được mảnh lớn nhất: lỗ tốt nhất chỉ vừa mảnh bằng ≤ 35% diện tích mảnh lớn nhất. **Đính chính:** bản trước viết "bán kính nội tiếp chỉ 15–45 mm". Câu đó sai vì mình chỉ đo bán kính của lỗ có *diện tích* lớn nhất. Mình đo lại trên đa giác: tính bán kính hình tròn nội tiếp lớn nhất trên mọi lỗ trong lõi, bỏ các lỗ nối ra biên phải, rồi cộng 1 mm để quy về khoảng trống thật. Kết quả: trung vị **48,6 mm**, P75 59,4, P90 70,8, tối đa 137,7 (`271`). **461** file có hốc lọt hình tròn đường kính ≥ 100 mm; **74** file ≥ 150 mm; 704 file ≥ 80 mm. Báo cáo độc lập đo trên lưới 3 mm/px ra 49,8 / 72,0 / 136,7, với 497 / 85 file. Phân bố toàn tập gần giống, số đếm cao hơn 7–15%. Nhưng **từng file** có thể sai rất xa: theo góp ý, lưới cho `760` là 74,4 mm, còn đo đa giác chỉ 27,9 mm; `823` lưới 75,0, đa giác 35,7. Không dùng số đo trên lưới cho từng file. Bán kính hốc tương quan âm với util (r = −0,46). | `271`, `918`, `377`, `000`, `481` |
| **S5** | **Khuôn bộ lặp cứng.** Bộ hoặc nhóm bộ được xếp thành một khối rồi chép nguyên. Lỗ trống trong khối vì vậy lặp lại theo. | Thấy rõ ở file `n` nhỏ, mảnh to. `230`: 6 khối 1 bộ; mảnh nhỏ của bộ 3–6 dồn vào hốc của bộ 1–2, còn hốc cùng vị trí ở bộ 4–6 bỏ trắng. `340`: 4 khối, mỗi khối 4 bộ. | `230`, `340` |
| **S6** | **Đuôi phải trống và biên phải răng cưa** (đã nêu ở D2). | 11 file có đuôi ≥ 1 bộ; 111 file có đuôi ≥ 0,70 bộ. 62 file có vùng trống sát biên phải ≥ 1 diện tích bộ. Độc lập: 26 file mất ≥ 0,5 bộ riêng vì răng cưa (`792` mất 1,00 bộ). | `481`, `948`, `760`, `792` |

### 6.4 Bổ sung cho D2 và D3

- **D3 (`pcs650` thua V9 audit −33 bộ): có 3 giả thuyết, chưa tách được.**
  1. *Phần cứng.* V9_CI (4 vCPU) bằng v13.4 trên 6 file thua nặng nhất.
  2. *S0:* mảnh vòng cung không được thử kiểu `H_stack`. 46/84 file `pcs650` có mảnh cong. Trên 6 file thua nặng nhất, `v7v9` dùng 100% `H_stack`, còn v13.4 dùng 0/6.
  3. *S1:* bước xếp phần dư bên phải kém. Nếu nâng mật độ 1/4 cuối lên bằng 3/4 đầu, diện tích thu hồi được là:
     - `709`: 2,04 bộ;
     - `926`: 2,03 bộ;
     - `797`: 1,93 bộ;
     - `547`: 1,68 bộ.

     Các số này khớp khoảng thiếu so với Oracle (−2, −2, −2, −3). `pcs650` có mức tụt vùng phải cao nhất (8,6 điểm; 36/84 file ≥ 10 điểm). `dense85` chỉ 3,4 điểm.

  S0 và S1 có thể là **một lỗi nhìn từ hai phía**. Vùng phải thưa ở các file này chính là chỗ các mảnh cong bị xếp kiểu `V_row`, kèm trượt xiên và khe tam giác.
- **D2 có nguyên nhân hình học.**
  - Thiếu bộ `n+1` không phải vì hết diện tích: trung vị vẫn còn khoảng 2,7–3,1 bộ diện tích trống bên trong lõi.
  - Phần trống này nằm trong đường nối (S2), dải mép (S3), hốc rời (S4) và khuôn lặp (S5). Không hốc nào đủ lớn cho mảnh to nhất.
  - 54 file có phần mật độ hụt ở 1/4 cuối tương đương ≥ 1 bộ.

### 6.5 Lỗi trình bày của chính ảnh SVG (`tools/render_svg.py`)

Đã kiểm lại các số của K7 trong code:
- Khung ảnh sai tỷ lệ: `viewBox` 6080 × 1580 (tỷ lệ 3,848), trong khi `width="1600" height="440"` (tỷ lệ 3,636). Chiều cao đúng phải là 416. Xem `render_svg.py:29`.
- Chữ tiêu đề `font-size="18"` chỉ còn cao khoảng 4,7 px khi hiển thị. Nét viền `1.2` chỉ còn khoảng 0,32 px.
- Màu gán theo `(sid - 1) % len(PALETTE)` (`render_svg.py:39`), nên hai bộ kề nhau có thể trùng màu. Độc lập đếm được 742 file có cặp kề trùng màu.
- Mảnh nhỏ chỉ còn vài pixel. Ảnh không ghi `util` và `used_max_x`, không vẽ vạch `used_max_x`, không đánh dấu hốc. Tổng dung lượng thư mục ảnh khoảng 368 MiB.
- Báo cáo độc lập nhúng ảnh từ `C:\Users\Admin\.gemini\...`, nằm ngoài repo, nên người khác mở không xem được. Nên chép ảnh vào `analysis_v13_4_svg/`.

### 6.6 Hướng xử lý (không sửa code ở đây)

1. **S0 + D3, ưu tiên cao nhất.** Chạy A/B trên cùng một máy, với 312 bài có mảnh cong và 84 bài `pcs650`, 3 lượt mỗi bài:
   - (a) `0f5c308` so với `f0a5e76`, để tách S0 khỏi phần cứng;
   - (b) sau khi được phép sửa code: `f0a5e76` có xen kẽ `V_row` / `H_stack` trong `selected`, hoặc xếp hạng chung bằng `overhang_adjusted_strip_density`.

   Đồng thời ghi lại V9_CI đã chạy commit nào.
2. **S1.** Bật trace Stage 1D và Stage 2 trên `709`, `926`, `797`, `547` để xem các bộ cuối có được đưa về cùng lưới với lõi không.
3. **S3.** Với 35 file có khe mép liên tục ≥ 30 mm: kiểm số hàng và pha theo `W`, và kiểm việc tách mảnh cong lên mép trên (`339`).
4. **Đo tự động.** Thêm vào `floor_report.py` các chỉ số sau, để mỗi lần full test tự đo S0–S4 mà không cần soi ảnh bằng mắt:
   - `arc_hstack_rate`
   - `drop_last25`
   - `min_window`
   - `edge_band_drop`
   - `max_edge_gap`
   - `bounded_void_r_max`
5. **Ảnh.** Sửa `render_svg.py`: `height="416"`, chữ to hơn, ghi `util` và vẽ vạch `used_max_x`, tô màu tránh trùng giữa các bộ kề nhau.

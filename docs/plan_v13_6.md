# Plan v13.6: sửa dứt điểm khuyết điểm, tăng điểm thật và kiểm chứng trên GitHub CI

- Ngày lập: 2026-12-18. **Rev 2** (cùng ngày): sửa theo bản đánh giá rev 1 (18 điểm, §9). **Rev 2.1**: ghi rõ đánh đổi kiến trúc ở §0; C1a dùng test tất định cộng số đo CI, không dùng test đo thời gian.
- Mốc cơ sở: `feat/v13.5` @ `393b70d` (solver giống `a33484d`). Nền so sánh ổn định: `v13.4a-rc` @ `f0a5e76`.
- Nhánh làm việc: **`feat/v13.5`** (giữ nguyên nhánh để không phải dựng lại baseline và workflow; mọi lệnh ở §7 dùng nhánh này).
- Đầu vào:
  - [report_v13_5_status.md](report_v13_5_status.md) (sửa lần 3, gồm quyết định a / b ở §12) và [report_v13_5_p0.md](report_v13_5_p0.md) (sửa lần 3).
  - [plan_v13_5.md](plan_v13_5.md) rev 4.
  - Đề thi gốc Vòng loại: `02 - Đề thi IT Hackathon 2026.docx`.
- Môi trường kiểm chứng chính: **GitHub Actions CI** (4 vCPU, 20 shard, `.github/workflows/ci_and_benchmark.yml`). Chỉ chạy máy 20 luồng khi đạt ngưỡng mở khóa ở §6.

---

## 0. Mục tiêu và nguyên tắc

Tình trạng hiện tại:
- v13.5 có 4 commit đổi solver (`722c09f`, `7d5374c`, `3d0b1a1`, `a33484d`). `strat120` vẫn ngang `v13.4a-rc` (`D = −1`, `B = 3`).
- `7d5374c` gây lỗi tràn deadline của `TailFrontier`.
- Lớp 1b (`a33484d`) làm `stress_36` tụt 8 → 7.

Plan này làm theo đúng thứ tự đã chốt ở report §12:
1. **Chặn lỗi** bằng một commit gọn (Pha A).
2. **Chỉ thêm phần đo đạc rẻ** mà các bước sau cần (Pha B rút gọn): telemetry, thời gian Stage 1, bộ đề biên.
3. **Đi thẳng vào việc sinh điểm** (Pha C), có tác dụng trên cả 4 và 20 luồng.
4. **Chốt bằng full CI** (Pha D).

Các việc kiến trúc lớn (Pha E: tự nhường CPU, bảng hạn ngạch, trần Stage 1, chọn nghiệm tất định) **chỉ làm khi số liệu từ Pha B cho thấy cần**.

**Đánh đổi về kiến trúc (rev 2.1):**
- Rev 1 đặt nâng cấp kiến trúc lên trước. Rev 2 hoãn E1–E4, để Pha C tăng điểm trước.
- Lý do: CI 4 vCPU không đo được E1 / E2 ở 12 / 20 luồng. Đặt trần Stage 1 (E3) trước khi có `stage1_timing` có thể cắt mất biến thể lattice. Lớp 1b đã cho thấy luật tĩnh viết khi chưa có số liệu dễ gây hồi quy.
- **Nguyên tắc: đo B1 / B2 trước; số liệu đòi hỏi tới đâu thì mở Pha E tới đó.** Mỗi mục E có điều kiện kích hoạt riêng ở §8.
- Nếu người dùng muốn ưu tiên kiến trúc hơn điểm, chỉ cần đổi thứ tự Pha C và E. Các mục E vẫn giữ đủ thiết kế ở §8.

### Quy tắc bắt buộc
- **Một việc, một commit.** Ngoại lệ: A1 và A2 gộp chung, theo quyết định (a) của người dùng.
- **Cổng cho mọi thay đổi solver:**
  - `cargo test --release --locked -- --test-threads=2` (cấu hình của CI);
  - golden `classic_variants_match_v9_golden` (biến thể `0..21`) giữ trùng bit;
  - `tools/stat_gate.py` trên 3 lượt CI.
- **Ghi rõ phạm vi tác động:** chỉ ≤ 5 worker (CI) hay mọi số luồng. Một thay đổi chỉ chạm nhánh ≤ 5 worker không được dùng làm bằng chứng cho máy thi 20 luồng.
- **CI không đo được 8 / 12 / 20 luồng.** Thay đổi ở nhánh ≥ 6 worker phải có test bất biến, và phải ghi rõ "chưa đo".
- **Bám luật Vòng loại theo đề gốc:**
  - mục "Giới hạn": `L = 6000 mm, W = 1500 mm` (JSON vẫn truyền `L`, `W`); `g = 1 mm`;
  - xoay `[0, 2π)`, không lật;
  - tối đa 30 loại / 40 mảnh / 256 đỉnh, hoặc hình tròn `r ≥ 1`;
  - **120 s/bộ**: quá giờ hoặc sai hình học thì `n = 0`;
  - tie-break theo thời gian khi tổng `WA` chênh `< 0,01 mm²`.
- Tính năng dự phòng Chung kết (`allow_flip`, `MaxWeightedBundles`, `piece_rotations`, `defect_zones`) giữ nguyên.

---

## 1. Lộ trình

```mermaid
flowchart LR
  PA["Pha A: Chặn lỗi<br/>(A1+A2, A3, A4)"] --> PB["Pha B: Đo đạc rẻ<br/>(B1..B3)"]
  PB --> PC["Pha C: Sinh điểm<br/>(C0..C5)"]
  PC --> PD["Pha D: Tie-break + Full CI<br/>(D1..D3)"]
  PD -->|Đạt §6| LOCAL["Mở khóa máy 20 luồng"]
  PB -.->|chỉ khi số liệu cần| PE["Pha E: Kiến trúc<br/>(E1..E4)"]
```

Thời lượng tính theo giờ đồng hồ. Một run `strat120` trên CI mất khoảng 1 giờ (ví dụ: dispatch 05:37, log xong khoảng 06:40). Nhiều run chạy song song được nhưng bị giới hạn bởi số job đồng thời của runner.

| Pha | Nội dung | Thời lượng ước tính | Điều kiện qua pha |
|---|---|---:|---|
| **A** | Vá deadline `TailFrontier` + khôi phục `stress_36`, thêm số đo tràn giờ vào báo cáo CI, dọn repo | 1–1,5 h | `stress_36 = 8` (cục bộ 4 luồng, TL 10 s); `≤ 5/360` lượt `> 105,2 s`; `strat120` PASS |
| **B** | Telemetry worker thắng, dòng `stage1_timing`, bộ đề `exam_edge` | 1,5–2 h | Có số liệu: tỷ lệ thắng theo worker, thời gian Stage 1 trên CI, kết quả `exam_edge` |
| **C** | C0 chẩn đoán, C1 BT1 bước 2, C2 P2-S0, C3 P2-S3, C4 P2-S5 + D4, C5 BT3 (có điều kiện) | 7–10 h | `strat120` `D > B`; `pcs650_arc` dương; `holdout` không âm |
| **D** | `adv_02`, đo `--early-stop`, full CI | 2–3 h | Bảng §6 |
| **E** | Chỉ làm khi B / C chỉ ra cần | — | Theo từng mục |

---

## 2. Pha A: chặn lỗi, thêm số đo tràn giờ, dọn repo

### A1 + A2 (1 commit). Vá deadline `TailFrontier` và khôi phục `stress_36`

**A1. Vá deadline (`fabric-nest/src/solver/sparrow.rs`).**
- Gốc lỗi (report §4.4): từ `7d5374c`, số lượt `> 105,2 s` tăng:
  - `strat120`: 2/360 → 68/360;
  - `pcs650_arc`: 1/138 → 60/138.

  Lượt chậm gần như toàn là bài > 540 mảnh.

Thay đổi (vá tối thiểu, giữ trạng thái nhất quán cho mọi nơi gọi):
1. `run_tail_frontier_worker` (`:4526`): đổi `if (iter & 31) == 0 && shared.should_stop()` (`:4577`) thành `if shared.should_stop() { break; }` ở **mọi vòng**.
   - `should_stop()` chỉ gồm vài lệnh đọc atomic và một lệnh `Instant::now()`, nên chi phí không đáng kể so với một vòng tối ưu.
2. `smart_insert_set_into_layout` (`:4334`):
   - Kiểm `Instant::now() >= deadline` ở **đầu mỗi góc** trong `'ang_loop` (`:4443`); quá hạn thì `break 'ang_loop`.
   - Chỉ gọi `coordinate_descent_piece` (`:4498`) khi còn giờ.
   - **Giữ** nhánh thoát sớm hiện có (`:4385–4397`), gồm cả `recompute_all_losses`.
     - Hàm có 4 nơi gọi: `:2064`, `:4555`, `:4983`, `:5282`.
     - Riêng `:5282` gán lại kết quả vào `st`. Nếu trả trạng thái rỗng, toàn bộ mảnh sẽ mất.
   - Không đổi kiểu trả về của hàm.
3. **Không** sửa `try_elastic_cavity_evacuate_one` (`:3008`, kiểm 32 bước/lần). Hàm này có từ trước `7d5374c`, và khi đó `f0a5e76` chỉ có 2/360 lượt chậm, nên đây không phải gốc lỗi.

**A2. Khôi phục `stress_36 = 8`** (đã viết trong working tree, chưa commit).
- `plan_stage2_roster`: bỏ bảo vệ `Compress` khi `group == FinalsOrSpecial`. 5 nhóm thường giữ nguyên bảo vệ.
- Cập nhật snapshot. Test bất biến `stage2_roster_keeps_core_v12_slots` bỏ kiểm `Compress` cho riêng `FinalsOrSpecial`.

**Nghiệm thu A1 + A2:**

| Phép đo | Ngưỡng |
|---|---|
| `stress_36`, cục bộ 4 luồng, TL 10 s, 3 lượt | `8 / 8 / 8` |
| CI `strat120` × 3 (lượt push + 2 dispatch) | `stat_gate` PASS so với `7d5374c`; `≤ 5/360` lượt `> 105,2 s`; `max ≤ 105,45 s` |
| CI `pcs650_arc` × 3 | `≤ 3/138` lượt `> 105,2 s`; `stat_gate` không âm so với `7d5374c` |
| `adv_16_heavy_256v_x40`, `adv_12_spiral_256v_x4` (cục bộ 4 luồng, TL 10 s) | Thời gian `≤ TL + 0,3 s`, VALID |

- Mức `max ≤ 105,45 s` lấy theo thực tế: `722c09f` chưa bật `TailFrontier` mà max đã là 105,37 s.
- **Không** thêm unit test đo thời gian. Đã có 4 test nhạy tải; số đo thời gian nằm ở CI (A3).

### A3. Thêm số đo vào cổng CI (`tools/floor_report.py`, `ci_and_benchmark.yml`)
1. **`floor_report.py`:** in thêm dòng `Time overrun: p90=..s, >TL+0.2s=X/N, >TL+0.5s=Y/N` vào `summary.md` và `GITHUB_STEP_SUMMARY`. Cảnh báo khi `> TL + 0,5 s` lớn hơn 0.
2. **`stress_36` ở TL 10 s trong `quick-verify`** (thêm khoảng 10 s mỗi push):
   - Chạy `--time-limit 10 --seed 42` (`main.rs` đã có `--seed`).
   - **Giai đoạn đầu chỉ cảnh báo**, vì chưa từng đo số này trên runner CI. Ở 3 s, CI cho 6; số 8 là đo cục bộ.
   - Sau 3 lần push liên tiếp đạt `≥ 8`, đổi thành chặn cứng `n ≥ 8`. Nếu runner chỉ ổn định ở 7, chặn ở `≥ 7` và ghi lý do.
3. **`ci_and_benchmark.yml`:**
   - Thêm `exam_edge` vào `inputs.subset` (sau khi có B3).
   - Thêm `inputs.early_stop` (mặc định `false`) để làm D2 mà không cần sửa code.

### A4. Dọn repo
- **Giữ `fabric-nest/target/release/fabric-nest.exe` trong git.**
  - File được track có chủ đích từ `a4fc5b1`: `.gitignore:5` có `!/fabric-nest/target/release/fabric-nest.exe`.
  - `CONTRIBUTING.md:67` quy định chỉ cập nhật file này khi bản build đã pass test và dùng toolchain `stable-x86_64-pc-windows-gnu`. README cũng dùng đường dẫn này.
  - Vấn đề thật: build cục bộ ghi đè file này. Cách xử lý: build thử nghiệm bằng `CARGO_TARGET_DIR` riêng, và không stage file exe trừ khi cập nhật theo đúng quy định.
  - Sửa câu sai ở `report_v13_5_status.md` §11 (hiện gọi đây là lỗi vệ sinh).
- Thêm `analysis_v13_2/`, `analysis_v13_4_svg/`, `best_layouts_svg/` vào `.gitignore`.
- Ghi rõ trong `CONTRIBUTING.md` lệnh test chuẩn là `--test-threads=2` (giống CI). Không sửa 4 test nhạy tải trong plan này.
- Commit `docs/plan_v13_6.md`. Báo cáo và `bench/v13_5_l1/` đã commit ở `393b70d`.

---

## 3. Pha B: đo đạc rẻ, phục vụ Pha C

Ba việc nhỏ, không đổi thuật toán. Mục đích: lấy số liệu để chọn tham số cho Pha C và quyết định có cần Pha E hay không.

### B1. Telemetry chung V12 / V13 (`sparrow.rs`, `router.rs`)
- Thêm vào `LevelShared`:
  - `evals_v13: AtomicU64`, nối qua `BanditSharedBridge` (bandit hiện không đếm `shared.evals`);
  - nhãn worker thắng level (`winner_label`), ghi ở `try_publish_valid` và ở nhánh `V13Bandit`.
- Khi bật `FABRIC_NEST_TRACE`, mỗi level in thêm `winner=<Kind|V13Bandit:<arm>>` và `evals_v13/s` vào dòng `[trace] level ...` hiện có.
- Cập nhật `tools/trace_digest.py` để thống kê tỷ lệ thắng theo loại worker và theo `SetGroup`.
- **Nghiệm thu:** chạy trace `strat120` cục bộ 4 luồng (TL 30 s, 1 lượt) và ghi bảng tỷ lệ thắng vào báo cáo. Không đổi kết quả: snapshot roster giữ nguyên, `stat_gate` không cần chạy.

### B2. Dòng `stage1_timing` (`solver/mod.rs`)
- Trace hiện đã có các mốc `[trace] reach STAGE …`. Thêm **một dòng tóm tắt** thời gian `1C / 1E / 1A / 1A-pro / 1B / 1D / S2` ở cuối `solve_problem`.
- Không tách `solve_problem`, không thêm `Stage1Budget`.
- **Nghiệm thu:** bật trace trên 1 lượt `strat120` CI (hoặc cục bộ `RAYON_NUM_THREADS=4`, TL 105 s). Ghi phân bố thời gian Stage 1 trên 4 vCPU vào báo cáo. Số liệu này quyết định có làm E3 hay không.

### B3. Bộ đề biên theo đề gốc (`tools/gen_exam_edge_suite.py`, `exam_edge_tests/`)
- `train/` có 6–16 loại / 4–96 đỉnh / 0 hình tròn; `holdout/` có tối đa 22 loại / 96 đỉnh. Dải 23–30 loại và 97–256 đỉnh hiện chỉ có trong 72 file `stress` / `adversarial`.
- Sinh **40 file** (tấm `6000 × 1500`, `g = 1`):
  - 10 file 20–30 loại mảnh (30–40 mảnh/bộ, có đa giác lõm);
  - 10 file đa giác 128–256 đỉnh;
  - 10 file đa giác lõm + hình tròn (bán kính 5–180 mm);
  - 10 file hình phi rập quần (L / U / C lồng nhau, chữ thập, mảnh mỏng tỷ lệ cạnh 1:15).
- Mỗi file phải đọc được bằng `io::read_problem` (đa giác đơn, CCW, diện tích > 0) và có ít nhất 1 bộ vừa tấm.
- Nối `--select exam_edge` vào `floor_report.py`, và `exam_edge` vào `inputs.subset` (A3).
- **Nghiệm thu:** 1 lượt CI ở TL 105 s: 100% VALID, `0` lượt `> 106 s`. Ghi `n` / util từng nhóm làm mốc.

---

## 4. Pha C: sinh điểm

Mọi mục ở Pha C tác động **cả 4 lẫn 20 luồng** (không phụ thuộc nhánh ≤ 5 worker). Mỗi mục là 1 commit, đo bằng `stat_gate` 3 lượt trên CI, trong đó lượt push được tính là 1 lượt.

### C0. Chẩn đoán vì sao nén bị kẹt (tối đa 1 giờ, cần B1)
- Trace `926`, `792`, `709`, `547`, `119` (cục bộ 4 luồng, TL 30 s). Đo:
  1. `best_raw_loss` nhỏ nhất và số mảnh còn va chạm lúc bị kẹt;
  2. worker nào thắng hoặc tiến gần nhất (`TailFrontier`, `V13Bandit:SeamTailExcavate`, `LatticeSeed`);
  3. vùng va chạm có nằm trong phạm vi mảnh được giải phóng của `excavate.rs` (`cap_budget` = 88 hoặc 96) không.
- Kết quả quyết định tham số cho C1b: nới `cap_budget`, đổi `tail_span`, hay thêm nước đi đẩy cụm / xoay lớn.

### C1. BT1 bước 2: mở rộng đào đuôi phải (ưu tiên số 1)
**Cơ sở:**
- 884/1.000 file có cửa sổ thưa nhất nằm ở 1/4 cuối (report P0 §3).
- Tính theo số file, `pcs650` thua Oracle nhiều nhất: −39 bộ trên 84 file (`report_v13_4a_ci.md:77`).
- `build_excavated_frontier_seed` bị chặn ở `total_pieces <= 650` (`sparrow.rs:1355`).

**C1a (nhánh rẻ, 1 commit):**
- Nới `total_pieces <= 650` (`:1355`) lên `1_450`, khớp trần của khối biến thể extended ngay phía trên.
- Giữ kiểm `deadline` ở vòng pre-harvest (`strip_pack.rs:1912`); thêm kiểm deadline trong `eval_seq` (`strip_pack.rs:1953`).
- Giữ `exc_dl = 14% seed_budget`. Chỉ tăng lên 20% nếu C0 cho thấy thiếu giờ.
- **Kiểm deadline, không dùng unit test đo thời gian** (rev 2.1, cùng lý do như A1):
  - Unit test tất định: gọi `build_excavated_frontier_seed` trên bài khoảng 1.400 mảnh với `deadline = Instant::now()`, assert trả `None`.
    - Test này không bao giờ flake. Nhưng nó chỉ khóa nhánh kiểm ở đầu hàm (đã có ở `strip_pack.rs:1844`), không chạm tới chỗ kiểm mới trong `eval_seq`.
  - Chỗ kiểm mới trong vòng lặp được đo trên CI bằng dòng `Time overrun` (A3):
    - `pcs650_arc` × 3 và `strat120` × 3 phải giữ `≤ 5/360` (và `≤ 3/138`) lượt `> 105,2 s`;
    - cộng chạy cục bộ 1–2 bài trên 1.000 mảnh ở TL 10 s, ghi thời gian.

**C1b (nâng `excavate.rs` theo C0, 1 commit):**
- `excavate.rs:153`: thay `tail_span = (0,125 L).clamp(80, 780)` bằng điểm cắt động `x_c`. `x_c` là đầu đoạn có mật độ thấp nhất trong 35% cuối, sao cho phần diện tích hụt trong `[x_c, L]` đủ ít nhất 1 bộ.
- `excavate.rs:181`: đổi `cap_budget` (88 / 96) thành thang động 88..136, theo số mảnh cần giải phóng trong `[x_c, L]`.
- Truyền `x_c` vào `run_tail_frontier_worker` (`sparrow.rs:4548–4553`) thay cho các mức cố định `{720, 980, 1280} × l_scale`.
- Gán lại `set_id` bằng `assign_canonical_set_ids` (`strip_pack.rs:1650`) và kiểm bằng `verify_solution`.

**Đo trên CI:** `pcs650_arc` × 3 + `strat120` × 3, so với commit trước.
- **Nghiệm thu:** `pcs650_arc` có `D > B`; `strat120` không âm; `drop_last25` (mục "Layout geometry" của CI) giảm.
- **Tiêu chí dừng:** sau C1a + C1b (tối đa 2 vòng chỉnh), nếu `pcs650_arc` không đạt `D > B` và `strat120` không dương thì giữ phần không âm và chuyển sang C2.

### C2. P2-S0: `H_stack` mảnh cong trong extended `22..31` (`lattice.rs`)
Vị trí: `best_cells_for_spec_multi` (`lattice.rs:1215`, nhánh mảnh cong khoảng `:1242–1286`), `est_copies` (`:1391`), `overhang_adjusted_strip_density` (`:275`), khối `try_indices` nhánh `ext` (khoảng `:4994–5016`; kiểm lại số dòng khi làm).

Thiết kế (golden `0..21` giữ trùng bit):
1. Đưa `est_copies` và `sheet_w` lên trước nhánh mảnh cong.
2. Khi `!sel.extended`: giữ 100% logic cũ (golden có `set_000547`, là bài mảnh cong).
3. Khi `sel.extended`:
   - xếp `arc_cells` theo `overhang_adjusted_strip_density`;
   - xen kẽ "tốt nhất chung" và "tốt nhất của kiểu còn lại", để `selected[0..2]` có cả `H_stack` lẫn `V_row`.
4. Trong `try_indices` nhánh `ext`: với mảnh cong, luôn có ít nhất 1 ô `H_stack` (`u.y.abs() <= 1e-9`) và 1 ô `V_row`, kể cả khi `total_pieces > 650`.

**Đo:** golden pass; unit test mảnh cung tổng hợp (`extended[..2]` có đủ 2 kiểu); `pcs650_arc` × 3 + `strat120` × 3; theo dõi `arc_hstack_rate`.

### C3. P2-S3b và P2-S3a (`lattice.rs`, chỉ nhánh extended)
1. **C3a (S3b, `lattice.rs:4006–4051`):** trước khi đưa mảnh cong vào `reserved_roof_specs`, kiểm số hàng nguyên tốt nhất của mọi mảnh chính còn lại. Nếu số hàng của bất kỳ mảnh nào giảm sau khi cắt dải trần thì không cắt.
2. **C3b (S3a / BT2 gọn):**
   - Với ô lưới có phần dư mép `W − rows × v_y ≥ 30 mm`, thêm ứng viên extended: ô dịch pha `±v_y/2`, hoặc ô cùng hướng có `v_y` nhỏ hơn vừa đủ thêm 1 hàng.
   - Xếp hạng phụ theo mật độ trên toàn khổ `W`.

**Đo:** `strat120` × 3 + `holdout` × 1; theo dõi `max_edge_gap ≥ 30 mm`.

### C4. P2-S5 và D4: nhóm ít bộ, nhiều loại mảnh (`super_tile.rs`, `solver/mod.rs`, `sparrow.rs`)
**Cơ sở (sửa ở rev 2):**
- Trên `train`, `GiantMacroLowN` có 187/257 file `< 80%` nhưng **đã ngang Oracle** (`+0`, `report_v13_4a_ci.md:148`).
- Lý do làm C4 là **`holdout/low_n_many_types`**: chỉ 1/30 file `≥ 80%`, util TB 72,70% (report §3.1). Ở nhóm này, mỗi +1 bộ tăng nhiều điểm util.

**Thiết kế:**
1. **S5 (`super_tile.rs`):** sau khi lặp khối tuần hoàn, chạy `compact_valid_layout_left` (`sparrow.rs:450`) để khối sau lồng vào chỗ lõm của khối trước.
2. **Bài `n <= 12, num_specs >= 10`:** giữ khung mảnh lớn của hạt giống, thả các mảnh nhỏ hơn 5% diện tích bộ để `JostleLns` / `TailFrontier` điền vào hốc.
3. Kiểm `pro_n_cap` (`solver/mod.rs:2050`) có cắt sớm nhóm này không. Chỉ nới khi B2 cho thấy Stage 1 còn giờ.

**Đo:**
- `holdout` × 3: theo dõi riêng `low_n_many_types`, mục tiêu `≥ 4/30` file `≥ 80%`.
- `strat120` × 3: `stat_gate` không âm.
- `holdout` mới có 1 lượt mốc (`2.125`). Lượt đầu của C4 phải chạy kèm 2 lượt `holdout` cho bản trước C4, để có đủ 3 lượt mỗi bên.

### C5. BT3 (có điều kiện)
- Chỉ làm khi C1–C4 xong mà vẫn chưa đạt §6, **và** B2 cho thấy Stage 1 trên 4 vCPU chiếm trên 15% giờ.
- Xếp lại thứ tự 32 biến thể theo `SetGroup` dựa trên tần suất thắng (không bỏ biến thể nào), để dồn phần giờ tiết kiệm sang Stage 2.
- Chống học tủ: lập bảng trên `train`, nghiệm thu bắt buộc trên `holdout` × 3; dừng nếu `holdout` âm vượt nhiễu.

---

## 5. Pha D: `adv_02`, tie-break thời gian, full CI

### D1. `adv_02_micro_triangles_mixed` không tất định ở Stage 1
- `adv_02` dao động giữa 11.565 và 3.996 bộ trên cả hai binary, ngay ở Stage 1.
- Chẩn đoán bằng trace; khóa thứ tự chọn ứng viên hoặc cố định ngưỡng quét của nhánh vi mảnh.
- **Nghiệm thu:** 5 lượt liên tiếp ở 4 luồng đều `≥ 11.565`, 100% VALID.

### D2. Đo `--early-stop` (tie-break thời gian)
- A/B trên CI `strat120` × 3 với `inputs.early_stop = true` so với `false`.
- Nếu `D ≥ −1` và thời gian trung bình giảm mạnh: cân nhắc bật, hoặc chỉnh ngưỡng bế tắc.
- Nếu `n` giảm vượt nhiễu: **giữ tắt**, vì `WA` luôn là mục tiêu số 1.
- Ghi chú: tie-break chỉ có tác dụng khi tổng `WA` gần như bằng đội khác. Đây là ưu tiên thấp so với tăng `n`.

### D3. Full CI (TL 105 s)
1. `strat120` × 3 → `stat_gate` so với `bench/v13_5_baseline/strat120_f0a5e76_r*.csv`.
2. `full` 1.000 file × 1 lượt → lưu CSV vào `bench/v13_6_final/`.
3. `holdout` × 3 → so với mốc `2.125`.
4. `stress`, `adversarial`, `exam_edge` × 1 lượt.

---

## 6. Ngưỡng mở khóa máy thi 20 luồng (theo quyết định (b), report §12)

| Tiêu chí trên CI (4 vCPU, TL 105 s) | Bắt buộc |
|---|---|
| `strat120` × 3 (`stat_gate` so với `f0a5e76`) | PASS với `D > B` |
| `full` 1.000 file, 1 lượt (so với 18.759) | **`≥ 18.809` (+50)** |
| `holdout` (so với 2.125) | Không âm |
| `stress` / `adversarial` / `exam_edge` | 100% VALID; `stress_36 ≥ 8`; `adv_09 ≥ 25`; `adv_02 ≥ 11.565` |
| An toàn thời gian (luật 120 s) | `0` file `> 106 s` trên mọi tập, kể cả `exam_edge` 256 đỉnh |

- **Vì sao dùng `+50` với 1 lượt full:** mốc `f0a5e76` mới có 1 lượt full (`49957745936`). `+50` vượt chắc khỏi biên nhiễu ước lượng 9–32 bộ. Mốc `+30` chỉ dùng được nếu chạy đủ 3 lượt full mỗi bên (thêm 5 lượt full).
- **Theo dõi, không chặn:** `drop_last25` (mốc 6,3 điểm); số file có khe mép `≥ 30 mm` (mốc 35); `p99` thời gian.

Khi đạt bảng trên mới chạy máy 20 luồng, gồm `57dca4e` (V9 thật, **không dùng `0f5c308`**), `f0a5e76` và bản mới. Mục đích: chốt điểm trên phần cứng thi và đo chênh lệch giữa 4 vCPU và 20 luồng.

---

## 7. Vận hành trên GitHub Actions

1. **Mỗi lần push lên `feat/v13.5`**, workflow tự chạy:
   - `compliance`;
   - `quick-verify`: clippy, `cargo test --test-threads=2`, golden, `unshare -n`, `--dir`, 52 file `stress` ở 3 s, `stress_36` ở 10 s sau A3;
   - **1 lượt `strat120` 105 s** (lượt này được tính vào 3 lượt A/B).
2. **Thêm 2 lượt để đủ 3:**
   ```powershell
   1..2 | ForEach-Object { gh workflow run ci_and_benchmark.yml --ref feat/v13.5 -f subset=strat120 -f time_limit=105 }
   1..3 | ForEach-Object { gh workflow run ci_and_benchmark.yml --ref feat/v13.5 -f subset=pcs650_arc -f time_limit=105 }
   gh workflow run ci_and_benchmark.yml --ref feat/v13.5 -f subset=full -f time_limit=105
   ```
3. **Lấy kết quả:** shard lỗi thì không upload artifact, nên lấy `n` từ log (`gh run view <id> --log`, mẫu `] set_XXXXXX.json: OK | n=… | WA=… | util=…% | …s`). Đổi sang CSV `file,valid,n,waste_area,utilization,elapsed_sec,peak_mb`, rồi chạy:
   ```powershell
   $env:PYTHONIOENCODING = "utf-8"
   python tools/stat_gate.py --before-glob "bench/<mốc>/strat120_<sha>_r*.csv" --after-glob "bench/<bước>/strat120_<sha>_r*.csv"
   ```
   Đếm thêm số lượt `elapsed_sec > 105,2` cho mọi bước có chạm tới worker Stage 2.
4. **Baseline:** chỉ đổi mốc khi commit đã PASS. Giữ `bench/v13_5_baseline/` để luôn so được tổng lợi ích từ `f0a5e76`.

---

## 8. Pha E: việc kiến trúc, chỉ làm khi số liệu cho thấy cần

| Mục | Nội dung | Điều kiện kích hoạt | Lý do chưa làm ngay |
|---|---|---|---|
| **E1** `Compress` tự nhường CPU trên ≥ 6 worker | Dừng `run_compress_worker_until` (`sparrow.rs:2469`) khi `best_len` không giảm `≥ max(3, 0,001 L)` sau vài giây | B1 cho thấy `Compress` gần như không bao giờ thắng hoặc rút ngắn, nhưng vẫn chiếm slot | Trên ≤ 5 worker đã có cơ chế nhường: `compress_until` = 26% thời gian còn lại, kẹp 0,9–8,2 s (`:1841`), rồi chuyển sang giải `n_target`. Phần mới chỉ ở ≥ 6 worker, mà CI không đo được. Chuyển sang bandit ngay trong `run_single_worker` sẽ phá nguyên tắc chỉ một nơi chia slot (`plan_stage2_roster`). |
| **E2** Bảng hạn ngạch thay cho phép chia dư | Mỗi `SetGroup` khai báo slot V12 bắt buộc, tỷ lệ bandit, thứ tự lấp | B1 cho thấy một loại worker mạnh bị thiếu slot ở nhóm nào đó | Viết lại roster cho mọi số luồng mà không đo được 8 / 12 / 20 luồng. Lớp 1b đã cho thấy luật tĩnh dễ va chạm. |
| **E3** `Stage1Budget` có trần tổng, tách `solve_problem` | Trần `1C + 1E + …`; tách hàm 838 dòng | B2 cho thấy Stage 1 trên 4 vCPU thường vượt 25% giờ **và** C5 cần thêm giờ cho Stage 2 | Trên 12 luồng, Stage 1 đã mất 9–24 s (M-D). Trên 4 vCPU chưa đo. Trần cứng có thể cắt mất các biến thể lattice của 1C, nguồn `n` chính. Tách hàm không đem thêm điểm. |
| **E4** Chọn nghiệm tất định hơn | Thêm `variant_id` làm khóa phụ khi sắp hạt giống; cửa sổ gom ngắn ở `shared.winner` | Nhiễu che mất kết quả A/B ở Pha C (`B` trên `strat120` vượt 6) | Hạt giống đã được sắp theo `max_x` (`sparrow.rs:1382`). Nội dung hạt giống dao động vì `fit_found` và deadline trong `par_iter` của `lat_seed_pack` (`:1224–1250`), không vì thứ tự. Cửa sổ 30 ms chỉ giảm, không xóa được việc đua giữa các worker. |

---

## 9. Thay đổi so với rev 1

| # | Rev 1 | Rev 2 |
|---|---|---|
| 1 | A4 gỡ `fabric-nest.exe` khỏi git | Giữ exe theo `.gitignore:5` và `CONTRIBUTING.md:67`; dùng `CARGO_TARGET_DIR` riêng khi thử nghiệm; sửa report §11 |
| 2 | A1: trả trạng thái rỗng, bỏ `recompute`, kiểm deadline ở đầu hàm | Vá tối thiểu, giữ `recompute` và kiểu trả về (4 nơi gọi; `:5282` sẽ mất mảnh nếu trả rỗng) |
| 3 | A1.3 sửa `try_elastic_cavity_evacuate_one` | Bỏ; không phải gốc lỗi |
| 4 | `max ≤ 105,35 s` | `max ≤ 105,45 s` (`722c09f` đã 105,37 s) |
| 5 | Unit test 256 đỉnh, TL 3 s, `≤ 3,3 s` | Bỏ; đo thời gian trên CI và chạy `adv_16` / `adv_12` cục bộ |
| 6 | Chặn cứng `stress_36 ≥ 8` ở TL 10 s ngay | Chỉ cảnh báo cho tới khi đo được trên runner |
| 7 | §6 bắt buộc `≥ 18.789` | `≥ 18.809`, theo quyết định (b) |
| 8 | Pha B (B1–B4 kiến trúc) đứng trước Pha C | Pha B chỉ còn đo đạc rẻ; kiến trúc chuyển sang Pha E có điều kiện |
| 9 | B3: trần Stage 1 `min(0,24 safe, 25 s)` + tách `solve_problem` | B2 chỉ in `stage1_timing`; trần chuyển sang E3 |
| 10 | B1 Dynamic Yield + chuyển sang bandit | E1, có điều kiện; ghi rõ trên ≤ 5 worker đã có `compress_until` |
| 11 | B2 bảng hạn ngạch + telemetry | Telemetry ở B1 mới; bảng hạn ngạch chuyển sang E2 |
| 12 | B4 sắp hạt giống + `winner_grace` | E4, có điều kiện; hạt giống đã được sắp |
| 13 | Pha A khoảng 30 phút, Pha C 3–5 h | Pha A 1–1,5 h, Pha C 7–10 h (1 run `strat120` khoảng 1 h) |
| 14 | §7 lẫn `feat/v13.5` và `feat/v13.6` | Thống nhất `feat/v13.5` |
| 15 | A4 commit báo cáo và `bench/v13_5_l1` | Đã xong ở `393b70d`; chỉ còn plan |
| 16 | C1 dừng khi `D ≥ +4` | Thống nhất `D > B` |
| 17 | C4: `train/GiantMacroLowN` là lý do | Ghi nguồn; lý do thật là `holdout/low_n_many_types` (`train` đã ngang Oracle) |
| 18 | "Sau 6 commit" | "4 commit đổi solver" |
| — | `run_compress_worker_until` ở `:2530` | `:2469` |
| — | `holdout` × 3 ở C4 dựa trên mốc 1 lượt | Chạy thêm 2 lượt `holdout` cho bản trước C4 |

---

## 10. Đối chiếu khuyết điểm trong report §11

| Khuyết điểm | Xử lý tại | Tiêu chí đóng |
|---|---|---|
| Tràn deadline `TailFrontier` | A1 | `≤ 5/360` lượt `> 105,2 s`, `max ≤ 105,45 s`; `adv_16` / `adv_12` `≤ TL + 0,3 s` |
| `stress_36` 8 → 7 ở Lớp 1b | A2 (+ A3 cảnh báo / chặn) | `8/8/8` cục bộ; CI 10 s theo A3 |
| Chia slot tĩnh giữa 2 engine | B1 (đo), E1 / E2 (có điều kiện) | Có bảng tỷ lệ thắng; chỉ sửa roster khi số liệu chỉ ra |
| Stage 1 không có trần tổng | B2 (đo), E3 (có điều kiện) | Có phân bố thời gian Stage 1 trên 4 vCPU |
| D5, nhiễu ±1 | E4 (có điều kiện) | Chỉ làm khi `B > 6` che kết quả A/B |
| Thiếu tập đo dải biên (23–30 loại, 256 đỉnh, tròn) | B3 + A3 | `exam_edge` 40 file trên CI, 100% VALID, `0` lượt `> 106 s` |
| Lõi nén bị kẹt (`926`, `792`), D2 / S6 | C0 + C1 | Có chẩn đoán; `pcs650_arc` `D > B` |
| S0 | C2 | `selected[..2]` có `H_stack` và `V_row`; golden trùng bit |
| S3a / S3b | C3 | Số file khe mép `≥ 30 mm` giảm |
| S5 và D4 | C4 | `low_n_many_types ≥ 4/30` file `≥ 80%`; `holdout` không âm |
| `adv_02` không tất định | D1 | 5/5 lượt `≥ 11.565` |
| Tie-break thời gian | D2 + A3 | Có A/B `--early-stop` |
| Vệ sinh repo | A4 | `.gitignore` cập nhật; exe giữ theo quy định |
| D3 (chênh phần cứng) | §6 | Đo trên máy 20 luồng sau khi đạt ngưỡng |
| Tính năng Chung kết | Giữ nguyên | Không chặn Vòng loại |

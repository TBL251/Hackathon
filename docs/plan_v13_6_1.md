# Plan v13.6.1: khắc phục các vấn đề tồn tại của v13.6

- Ngày lập: 20/12/2026. Bản gốc: `feat/v13.5` @ `c1465f5` (solver giống `89d5a8a`).
- Đầu vào: [report_v13_6_issues.md](report_v13_6_issues.md) (26 vấn đề, mã A1–F4). Plan này dùng lại các mã đó.
- **Sửa lần 1 (sau báo cáo §26):** đo trên 210 level cho thấy Stage 2 chỉ gỡ được seed dư khoảng 0,1–0,3 chiều dài một bộ, và 67% bộ test có seed `n + 1` dư `≥ 0,5` bộ. Trọng tâm chuyển từ Stage 2 sang **chất lượng seed `n + 1`** (P2 mới); các thay đổi roster Stage 2 hạ xuống tùy chọn.
- **Sửa lần 2 (sau báo cáo §27):** lattice 1C của `3f0deb9` (repo `Hackathon-v7v9`, cùng GitHub CI) một mình đạt `n` cuối cao hơn lattice của nhánh hiện tại 1–4 bộ trên 6/6 bộ UltraDense650 đo được, trong một nửa thời gian. Thêm P2.L (so và chuyển lattice) làm hạng mục đầu tiên của P2.
- Luật đội giữ nguyên: không commit `fabric-nest.exe` từ bản build thử; chỉ chạy cục bộ 4 luồng; chạy máy 20 luồng chỉ khi CI đạt ngưỡng (trừ khi đội quyết khác ở P5); mỗi thay đổi solver một commit, có A/B trên CI.

## 0. Mục tiêu và nguyên tắc

| Mục tiêu | Chỉ tiêu nghiệm thu |
|---|---|
| Sản phẩm nộp đúng mã nguồn | Binary trong git build từ commit mới nhất, `--verify-only` 100% trên `stress` + `adversarial` |
| An toàn thời gian ở mọi TL | `adv_02` và 72 bộ `stress` + `adversarial`: thời gian `≤ TL + 0,5 s` ở TL 5 / 10 / 105, 4 và 12 luồng |
| Không lỗi đua deadline | `adv_02` TL 10, 12 luồng: 20/20 lượt `≥ 11.565` |
| Tái lập được phân tích | Clone sạch chạy được `stat_gate.py` có bảng G0–G3 và script đổi log CI sang CSV |
| Seed `n + 1` gần tấm hơn | Theo `tools/seed_gap.py` trên `strat120` + `pcs650_arc` có trace: số level dư `≤ 0,3` bộ tăng từ 43 lên `≥ 60` (trên 210); số bộ test kẹt ở `≥ 0,5` bộ giảm từ 103 xuống `≤ 85` |
| Tăng chất lượng | `strat120` × 3 `D > B` so với `f0a5e76`; `holdout/low_n_many_types ≥ 4/30` bộ `≥ 80%`; full không giảm |
| Tài liệu đúng phiên bản | README, ARCHITECTURE.md ghi v13.6.1; báo cáo §26 trở đi |

Nguyên tắc: (1) sửa an toàn và tái lập trước, tối ưu điểm sau; (2) mỗi thay đổi solver có trace trước, sửa sau; (3) thay đổi không vượt nhiễu thì revert và ghi kết quả âm.

## 1. Lộ trình

| Pha | Nội dung | Vấn đề | Ước lượng | Cổng qua pha |
|---|---|---|---|---|
| **P0** | Dọn repo, công cụ, test, tài liệu (không đổi solver) | A1, C7, D3, D4, D5, F2, F3, F4 | 3–4 h | CI xanh; clone sạch chạy `stat_gate` đủ nhóm |
| **P1** | An toàn thời gian Stage 1 | C1, C2, C3, C6, phần thời gian của B3 | 4–6 h | Mục 0 hàng 2–3; `strat120` × 3 không âm |
| **P2** | **Chất lượng seed `n + 1` (trọng tâm)**: P2.L lattice từ `3f0deb9` trước, rồi P2.0–P2.4 | B1, B2, B3, B4, B5 | 12–20 h | Hàng "Seed" ở §0; `strat120` × 3 không âm, sau đó `D > B` |
| **P3** | Hạng mục tùy chọn, chỉ làm khi P2 chưa đạt cổng: `eval_seq` tăng dần, roster Stage 2 | B4, B5 | 4–8 h, có điểm dừng | `pcs650_arc` × 3 không âm |
| **P4** | Ràng buộc Chung kết, ngưỡng theo tấm | E1, E2, E3, C5 | 3–5 h | `exam_edge`, gap 1,5 / 2,0 100% VALID |
| **P5** | Kiểm định cuối, quyết định ngưỡng, merge | A2, C4, D1, D2, F1 | 4–6 h CI | Bảng §7 |

Thứ tự bắt buộc: P0 → P1 → (P2, P4 song song được vì khác file) → P3 (tùy chọn) → P5.

---

## 2. P0: repo, công cụ, test, tài liệu

### P0.1 Binary đúng mã nguồn (A1)
- Hiện trạng: `fabric-nest/target/release/fabric-nest.exe` trong git là v13.2 (`2054139`).
- Việc làm (chỉ thực hiện **sau khi đội duyệt**, vì đây là file nộp):
  1. Trên máy chủ đạo, toolchain `stable-x86_64-pc-windows-gnu`: `cargo build --release --locked` ở `fabric-nest/`.
  2. Chạy `cargo test --release -- --test-threads=4`, rồi `--verify-only` trên `stress_tests/` và `adversarial_tests/` (TL 10).
  3. Commit binary riêng một commit, ghi hash nguồn trong message: `build: refresh release binary from <hash>`.
- Lặp lại bước này ở cuối P5 với bản cuối cùng.
- Phòng tái diễn: thêm bước CI cảnh báo khi commit sửa `src/` mà binary cũ hơn 20 commit (chỉ cảnh báo, không chặn).

### P0.2 Test nhạy thời gian (C7)
- `src/io.rs:561` `parses_all_1000_train_files_under_2_seconds`, `src/solver/router.rs:819` `epoch_stop_terminates_bandit_worker_under_200ms`, `src/solver/sparrow.rs` `achieves_over_90_percent_utilization_on_interlocking_l_and_rect_sets` fail ngẫu nhiên khi `cargo test` chạy song song mặc định.
- Sửa: hai test đo thời gian đánh dấu `#[ignore]` kèm lý do và chạy riêng trong CI bằng `cargo test --release -- --ignored --test-threads=1 <tên>`; test util 90% tăng budget hoặc dùng seed cố định và TL dài hơn để không phụ thuộc tải máy.
- Nghiệm thu: `cargo test --release` (mặc định) pass 5 lượt liên tiếp trên máy 20 luồng.

### P0.3 Công cụ đổi log CI sang CSV (D3)
- Thêm `tools/parse_ci_log.py`: đọc `gh run view <id> --log`, chỉ lấy dòng của job `Benchmark (…)`, mẫu `] <file>.json: OK|FAIL | n=… | WA=… | util=…% | …s | … MB`, ghi CSV `file,valid,n,waste_area,utilization,elapsed_sec,peak_mb` (`valid` = `True/False`, `utilization` dạng phân số 4 chữ số).
- Test: so khớp từng byte với `bench/v13_6_c1ax/pcs650_arc_3b6f05a_r0.csv` khi chạy trên log run `50539356321` (lưu một log mẫu nhỏ vào `tools/testdata/` hoặc test bằng dòng mẫu tổng hợp).
- Ghi cách dùng vào `CONTRIBUTING.md`.

### P0.4 Dữ liệu nhóm cho `stat_gate` (D4)
- `tools/stat_gate.py:287` mặc định đọc `analysis_v13_2/groups.csv` (bị ignore).
- Sửa: chuyển `groups.csv` (nhỏ) sang `tools/groups.csv` và đưa vào git; đổi mặc định `--groups`; giữ đường cũ làm dự phòng. Tương tự `tools/trace_digest.py`.
- `output_web/` (5,5 GB) giữ ngoài git; trong báo cáo, mọi số liệu dẫn từ đó phải có bản CSV tóm tắt trong `bench/` (ví dụ `bench/v13_ref/v13_ci_full.csv` = `n` từng bộ của V13_CI).
- Nghiệm thu: clone sạch → `python tools/stat_gate.py …` in đủ bảng G0–G3.

### P0.5 CI dễ đọc (D5)
- Bước "Aggregate" của `ci_and_benchmark.yml` bị hủy làm cả run `failure` dù 20/20 shard đủ kết quả (run `50558196297`).
- Sửa: đặt `timeout-minutes` hợp lý và `continue-on-error: true` cho bước tổng hợp; thêm bước cuối in số dòng benchmark đã có (`46/46`, `120/120`…) để phân biệt lỗi hạ tầng với lỗi solver.

### P0.6 Tài liệu và file rời (F2, F3, F4)
- README: cây thư mục, lệnh mẫu, nhãn phiên bản lên v13.6.1 (`README.md:37`, `:44`, `:225`); ARCHITECTURE.md: "bản v13.4" → v13.6.1, cập nhật bảng trạng thái mở rộng Chung kết.
- 12 file chưa vào git trong `docs/` (plan/report v13.2–v13.3, 6 ảnh gallery v13.4): đội chọn (a) commit vào `docs/archive/` hoặc (b) chuyển sang `local_out/`. Mặc định đề xuất (b) vì nội dung đã có trong báo cáo sau.
- `fabric-nest/target_dev/` (180 MB): xóa (bộ đệm build, tạo lại được).

---

## 3. P1: an toàn thời gian Stage 1

### P1.1 Chẩn đoán trước (C1, C3)
- Nguyên nhân đã thấy trong mã:
  - `pack_lattice_for_n` (`lattice.rs:3895`) chỉ kiểm deadline ở đầu hàm (`:3908`). Một probe đóng gói 462.600 mảnh (`adv_02`) chạy liền 1–2 s.
  - Hạn đóng gói 1C `lat_pack_cap = safe_secs × 0,14 × thread_scale` (`mod.rs`, khối Stage 1C), với `thread_scale = (8 / số luồng).clamp(0,65; 2,20)` (`mod.rs:1485`): 4 luồng được ×2,0, 12 luồng ×0,67.
- Thêm trace: mỗi probe in `n`, biến thể, thời gian, có lỡ hạn không; cuối 1C in tổng thời gian ô và đóng gói so với cap.
- Chạy `adv_02`, `adv_00`, `adv_03`, `stress_37/38` ở TL 5 / 10 / 105 × 2 / 4 / 12 luồng. Xác nhận phần quá giờ nằm ở probe, và giải thích 4 luồng chậm hơn 2 luồng (C3) bằng số probe trong tìm nhị phân.

### P1.2 Probe tôn trọng deadline (C1)
- Truyền deadline vào vòng xếp từng dải/hàng trong `pack_lattice_for_n` (kiểm mỗi dải hoặc mỗi 4.096 mảnh), trả `None` khi hết giờ.
- Trong `solve_from_cells` (`lattice.rs`, sau `try_variants_for_n`): không bắt đầu probe mới khi thời gian còn lại nhỏ hơn thời gian probe trước × 1,2.
- Nghiệm thu: ở mọi tổ hợp của P1.1, tổng thời gian `≤ TL + 0,5 s`.

### P1.3 Không mất lattice vì lỡ hạn probe đầu (C2)
- Khi probe đầu tại `n_est` lỡ hạn (không phải "không vừa"), cho **một** probe dự phòng ở biến thể 0 với hạn mềm = `min(1,5 × thời gian đo của chính probe đó, 15% thời gian còn lại)`; nếu vẫn hết giờ thì giữ hành vi cũ.
- Phân biệt "lỡ hạn" với "không vừa" bằng giá trị trả về (enum hoặc cờ), không dựa vào `None`.
- Nghiệm thu: `adv_02` TL 10, 12 luồng: 20/20 lượt `≥ 11.565`; TL 105 không đổi kết quả và thời gian.

### P1.4 Seed đào rỗng ở Stage 1 (C6)
- `strip_pack.rs` (~2.277) gọi `build_excavated_frontier_seed(…, deadline)` với hạn của Stage 1. Trace cho `set_000214` một lần gọi 2.556 ms.
- Kiểm: thêm trace hạn còn lại lúc gọi và lúc trả về; nếu vượt hạn, thêm kiểm deadline trong vòng pre-harvest và `eval_seq` theo mỗi khối (đã có), và kiểm ở đầu mỗi vòng `place_brick_left_gravity` khi số mảnh lớn.

### P1.5 Super-column vượt `pro_cap` (phần thời gian của B3)
- `solve_super_column_cover` chạy 2.786–2.812 ms so với `pro_cap` 2.750 ms: `WorkBudget::consume` chỉ kiểm giờ mỗi 8 lần gọi (`mod.rs:117`). Thêm kiểm giờ ở vòng ngoài của branch-and-bound trong `super_tile.rs`.

**Đo P1:** `strat120` × 3 + `pcs650_arc` × 3 + `adversarial` + `stress` trên CI. Cổng: `stat_gate` không âm; 0 bộ `> 106 s`.

---

## 4. P2: chất lượng seed `n + 1` (trọng tâm)

Cơ sở (báo cáo §26): level `n + 1` giải được 93% khi seed dư `≤ 0,1` chiều dài một bộ, 50% ở 0,1–0,2, 23% ở 0,2–0,3, 14% ở 0,3–0,5 và 0/103 khi `≥ 0,5`. Seed tốt nhất đến từ biến thể lattice (67%) hoặc seed đào rỗng (33%), jostle 0%. Vậy muốn thêm bộ phải kéo seed vào vùng `≤ 0,3` bộ trước khi Stage 2 bắt đầu.

**Thước đo cho mọi hạng mục P2:** độ dư seed theo chiều dài một bộ (`overhang × n`, cột `sets` của `tools/seed_gap.py`). Mỗi thay đổi chạy trước 1 lượt `strat120` + `pcs650_arc` có trace (khoảng 1 h CI), so phân bố độ dư với `bench/v13_6_seedgap/seed_gap_168ed5c.csv`. Chỉ chạy A/B 3 lượt khi phân bố dịch rõ về phía 0.

### P2.L So và chuyển lattice 1C từ `3f0deb9` (làm trước tiên)

Cơ sở (báo cáo §27): trên 6 bộ UltraDense650 mà `3f0deb9` thắng, lattice 1C của `3f0deb9` đạt 34 / 34 / 28 / 29 / 35 / 36 bộ trong 4,3–8,7 s; lattice của nhánh hiện tại đạt 30 / 31 / 27 / 25 / 33 / 35 trong 13,4–14,7 s. Stage 2 của `3f0deb9` không thêm bộ nào ở các bộ test này, nên toàn bộ lợi thế nằm ở lattice.

1. **Đo trên toàn nhóm (không sửa mã):** build `3f0deb9` (worktree riêng, `CARGO_TARGET_DIR` riêng), chạy cả hai bản trên 124 bộ UltraDense650 với `FABRIC_NEST_TRACE=1`, chỉ lấy kết quả Stage 1C (dừng sớm, ví dụ TL 30, vì lattice xong trong 15 s). So `n` và `used_max_x` của lattice từng bộ test. Chạy trên CI bằng subset tự tạo, hoặc cục bộ 4 luồng (khoảng 2 × 124 × 30 s).
2. **Đọc diff `lattice.rs`:** gốc chung `42aae49`; `3f0deb9` chỉ sửa 307 dòng. Xác định ba điểm: cách chọn ô lưới cho từng loại mảnh (`best_cells_for_spec_multi`), thứ tự và tập biến thể được thử, cách ghép cặp mảnh đối xứng (`pair.rs` +422 dòng ở `3f0deb9`). Ghi vào báo cáo trước khi sửa.
3. **Cách chuyển, an toàn với test vàng:** không đổi biến thể classic 0..21 (khóa bởi `classic_variants_match_v9_golden`). Thêm cách dựng của `3f0deb9` thành nhóm biến thể mới (ví dụ 32..) hoặc thành một ứng viên lattice riêng ở 1C; `solve_from_cells` chọn theo (`n`, `used_max_x`) như hiện nay.
4. **Thời gian:** lattice `3f0deb9` xong trong 4–9 s; nếu thêm như ứng viên song song thì kiểm `stage1_timing` để 1C không vượt hạn (liên quan P1.2).
5. **Tốc độ GLS (phụ):** `3f0deb9` đạt 220.000–390.000 `evals/s`, nhánh hiện tại 100.000–290.000 trên cùng bộ test. Đo riêng ảnh hưởng của rút gọn đa giác Visvalingam–Whyatt (`15627fd`) trước khi chuyển; chỉ chuyển nếu 100% VALID giữ nguyên.

- Nghiệm thu từng bước: (1) bảng lattice 124 bộ; (3) lattice 1C của nhánh không thua `3f0deb9` ở `≥ 90%` bộ UltraDense650, test vàng pass; CI `pcs650_arc` × 3 và `strat120` × 3 `D > B` so với `168ed5c`, full 1 lượt không âm ở GiantMacroLowN (nơi nhánh hiện tại đang hơn `3f0deb9` 25 bộ).
- Điểm dừng: nếu bước 1 cho thấy lattice `3f0deb9` chỉ hơn ở `< 15` bộ trong 124, ghi kết quả và chuyển sang P2.0.

### P2.0 Mẫu đại diện
- Chạy 1 lượt full 1.000 bộ có trace (CI, `trace=true`) để có phân bố độ dư cho mọi nhóm (mẫu §26 nghiêng về UltraDense650: 85/210 level).
- Lập bảng theo nhóm: số bộ test ở mỗi khoảng `≤ 0,3`, 0,3–0,5, `≥ 0,5` bộ; nguồn seed tốt nhất; chiều dài nghiệm `n` (`prev_len` trong dòng `level`) so với L.
- Kết quả quyết định thứ tự P2.1–P2.4 theo số bộ test có thể kéo vào vùng `≤ 0,3`.

### P2.1 Đánh bóng seed trước Stage 2 (B1)
- Hiện trạng: chỉ có bước QP 3 bậc tự do cho tối đa 2 seed dư `≤ 115 mm`, ngân sách 160 ms (`sparrow.rs:1445–1458`).
- Thay đổi: với các seed dư 0,2–0,8 bộ, chạy nén ngắn (QP 3 bậc tự do, `compact_valid_layout_left`, hoặc `Compress` có giới hạn) trên top-3 seed, tổng ngân sách 1–2 s (khoảng 1–2% thời gian Stage 2); seed sau khi nén thay vào danh sách nếu ngắn hơn.
- Đo: phân bố độ dư trước và sau bước đánh bóng, trên cùng lượt chạy (trace in cả hai giá trị).

### P2.2 Rút ngắn nghiệm `n` trước khi dựng seed `n + 1` (B1, B4)
- Seed đào rỗng dựng từ nghiệm `n` (`build_excavated_frontier_seed(…, base_insts = best_instances, …)`, `strip_pack.rs:1836`): nghiệm `n` càng ngắn thì phần đuôi trống càng dài.
- Kiểm trước: tương quan giữa `prev_len / L` và độ dư seed đào rỗng trong trace P2.0.
- Thay đổi (nếu tương quan rõ): trước khi dựng seed `n + 1`, chạy `Compress` trên nghiệm `n` một khoảng cố định (ví dụ 3–5% thời gian còn lại); dùng nghiệm ngắn nhất làm `base_insts`.

### P2.3 Seed lai lattice + đào rỗng (B1)
- Lattice cho phần thân dày đặc, đào rỗng cho đuôi đang là hai nguồn riêng. Thử: lấy seed lattice tốt nhất cho `n + 1`, cắt phần đuôi vượt tấm, rồi dùng bộ đào rỗng (pre-harvest + đặt khối) để xếp lại các mảnh ở đuôi.
- Điểm dừng: nếu trên 10 bộ test UltraDense650 và BalancedHetero độ dư trung vị không giảm `≥ 0,1` bộ, dừng.

### P2.4 Nhóm ít bộ nhiều loại mảnh (B2, B3)
- Bỏ 1A-pro khi `low_n_high_types` (`mod.rs:2157`) và `pieces_per_set > 28`, sau khi trace `s1a_pro` trên 30 bộ `low_n_many_types` và 257 bộ GiantMacroLowN của `train` xác nhận 1A-pro chưa lần nào thắng; khoảng 2,8 s dồn cho bước đánh bóng P2.1.
- Theo §25, 4 bộ test đo được có seed dư 1,5–5,8% L, tức 0,07–0,3 bộ (`n = 4–7`): đã nằm trong vùng §26 cho tỉ lệ giải 14–93%, nhưng cả 4 đều thất bại. Nhóm này kẹt ở Stage 2 nhiều hơn ở seed (nhiều loại mảnh, mỗi bộ lớn); cần đo cả 30 bộ ở P2.0 trước khi chọn giữa P2.1 và P3.2.

**Đo P2:** sau mỗi hạng mục qua thước đo: `strat120` × 3 + `pcs650_arc` × 3 (+ `holdout` × 3 cho P2.4). Cổng: không âm; sau toàn bộ P2: `strat120` `D > B`, `low_n_many_types ≥ 4/30`.

---

## 5. P3: hạng mục tùy chọn (chỉ khi P2 chưa đạt cổng)

### P3.1 `eval_seq` tăng dần trong seed đào rỗng (B4)
- Nút thắt: một lần `eval_seq` 150–650 ms trên bài khoảng 700 mảnh, chỉ 1–5 vòng tìm kiếm cục bộ.
- Thiết kế: lưu trạng thái (lưới, skyline, danh sách đã đặt) tại các mốc mỗi 16 khối; khi đột biến ở vị trí `p`, khôi phục từ mốc gần nhất trước `p` và chỉ xếp lại phần sau.
- Điểm dừng: trên 5 bộ (`317`, `725`, `945`, `547`, `214`), số vòng không tăng `≥ 3` lần hoặc độ dư seed đào rỗng không giảm, thì dừng.

### P3.2 Roster Stage 2 cho GiantMacroLowN nhiều loại mảnh (B5)
- Thay slot `V13Bandit` bằng `JostleLns` thứ hai khi GiantMacroLowN và `≥ 10` loại mảnh.
- Trần thấp: §26 cho thấy Stage 2 chỉ gỡ được 0,1–0,3 bộ; chỉ làm khi P2 đã đưa nhiều bộ test của nhóm vào vùng này.

---

## 6. P4: ràng buộc Chung kết, ngưỡng theo tấm

### P4.1 Ngưỡng gắn với tấm 6000 × 1500 (E1)
- Liệt kê 17 chỗ dùng `650.0`, `490.0`, `0.88 *` trong `src/solver/`; chuyển sang `ScaleProfile` (đã có `norm_pieces`, `norm_sets`) hoặc tỉ lệ theo `L × W`.
- Nghiệm thu: `train` 6000 × 1500 cho kết quả trùng (test vàng `classic_variants_match_v9_golden` và `strat120` 1 lượt `D = 0 ± B`); `holdout` (L, W khác) không âm.

### P4.2 Khe cắt khác 1 mm (E2)
- Sinh `strat120` ở gap 1,5 và 2,0 bằng `tools/gen_gap_variants.py`; chạy CI 1 lượt mỗi mức.
- Nghiệm thu: 100% VALID theo checker với gap tương ứng; không bộ nào `n = 0` mà ở gap 1 có `n > 0`.
- Rà các chỗ còn dùng `STAGE1_SAFE_GAP` / `STAGE2_SAFE_GAP` ngoài test, thay bằng `prep.s1_gap` / `prep.s2_gap`.

### P4.3 Mục tiêu có trọng số và xoay theo mảnh (E3)
- Không đổi thuật toán (đề hiện tại một loại bộ). Thêm vào `tests/finals_constraints.rs` một test cho mỗi đường (`MaxWeightedBundles`, `piece_rotations`) kiểm 100% VALID và không trả nghiệm kém hơn Stage 1; ghi rõ trong ARCHITECTURE.md là đường riêng.

### P4.4 `stress_36` (C5)
- Làm rõ ngưỡng §6: áp ở TL 105. Đo `stress_36` TL 105 trên CI; nếu `< 8`, chẩn đoán bằng trace (bài dầm dài chéo một bộ), nếu `≥ 8` thì sửa bước CI kiểm TL 10 thành cảnh báo dưới 7.

---

## 7. P5: kiểm định cuối, ngưỡng, merge

### P5.1 Mốc đủ lượt (D1, D2)
- Tạo tag `ref-f0a5e76` và `ref-v13.6` để dispatch workflow trên commit cũ.
- Chạy `holdout` × 2 cho `f0a5e76` (đủ 3 lượt) và full × 2 cho cả `f0a5e76` và bản cuối (đủ 3 lượt mỗi bên). Khoảng 6 lượt full × 1,5 h.

### P5.2 Quyết định ngưỡng (A2)
- Với 3 lượt full mỗi bên, dùng ngưỡng +30 (plan v13.6 §6) thay cho +50 một lượt.
- Bảng nghiệm thu cuối:

| Cổng | Ngưỡng |
|---|---|
| Full × 3 so với `f0a5e76` × 3 | `D > B` và trung bình `≥ +30` |
| `strat120` × 3 | `D > B` |
| `holdout` × 3 | không âm; `low_n_many_types ≥ 4/30` |
| `stress` / `adversarial` / `exam_edge` | 100% VALID; `stress_36 ≥ 8` (TL 105); `adv_09 ≥ 25`; `adv_02 ≥ 11.565` |
| Thời gian | 0 bộ `> 106 s` mọi tập; mọi TL ngắn `≤ TL + 0,5 s` |

### P5.3 Phần cứng thi (C4)
- Nếu bảng trên đạt: chạy máy 20 luồng cho `57dca4e` (V9 thật), `f0a5e76` và bản cuối, mỗi bản full × 1, để đo chênh lệch 4 vCPU và 20 luồng.
- Nếu không đạt: đội quyết có cho phép một lượt 20 luồng chỉ để đo (không tinh chỉnh) hay không; ghi quyết định vào báo cáo.

### P5.4 Merge (F1)
- Sau P0–P1 (an toàn, tái lập): mở PR `feat/v13.5` → `main` để `main` có bản an toàn. Sau P5: PR tiếp cho phần còn lại. Không bật auto-merge.

---

## 8. Ánh xạ vấn đề → hạng mục

| Vấn đề | Hạng mục | | Vấn đề | Hạng mục |
|---|---|---|---|---|
| A1 binary cũ | P0.1, P5 | | C5 `stress_36` | P4.4 |
| A2 ngưỡng 20 luồng | P5.1, P5.2 | | C6 seed đào rỗng Stage 1 | P1.4 |
| B1 chỉ nhóm dày đặc, kém Oracle | **P2.L**, P2.0–P2.3 | | C7 test nhạy thời gian | P0.2 |
| B2 `low_n_many_types` | P2.4 | | D1, D2 mốc 1 lượt | P5.1 |
| B3 1A-pro lãng phí | P1.5, P2.4 | | D3 script log CI | P0.3 |
| B4 C1a bão hòa | P2.2, P3.1 | | D4 dữ liệu ngoài git | P0.4 |
| B5 bandit ít thắng | P3.2 | | D5 CI dễ nhầm | P0.5 |
| C1 quá giờ TL ngắn | P1.1, P1.2 | | E1 ngưỡng theo tấm | P4.1 |
| C2 đua deadline `adv_02` | P1.3 | | E2 gap ≠ 1 | P4.2 |
| C3 bất thường theo luồng | P1.1 | | E3 mục tiêu có trọng số | P4.3 |
| C4 chưa đo trên máy thi | P5.3 | | F1 nhánh chưa merge | P5.4 |
| | | | F2–F4 tài liệu, file rời, dung lượng | P0.6 |

## 9. Ngân sách CI ước lượng

| Pha | Lượt CI | Thời gian máy CI |
|---|---|---|
| P0 | 1 push | khoảng 1 h |
| P1 | `strat120` × 3, `pcs650_arc` × 3, `adversarial`, `stress` | khoảng 3 h |
| P2 | P2.L: subset 124 bộ × 2 bản (Stage 1C), `pcs650_arc` × 3, `strat120` × 3, full × 1; full × 1 có trace; mỗi hạng mục 1 lượt `strat120` + `pcs650_arc` có trace; A/B `strat120` × 3, `pcs650_arc` × 3, `holdout` × 3 | khoảng 8–10 h |
| P3 | `pcs650_arc` × 3 (chỉ khi qua điểm dừng) | khoảng 1,5 h |
| P4 | gap 1,5 / 2,0 × 1, `stress` TL 105, `holdout` × 1 | khoảng 2 h |
| P5 | full × 6, `holdout` × 2 | khoảng 10 h |

## 10. Rủi ro

- P1.2 thêm kiểm deadline vào vòng nóng của `pack_lattice_for_n` có thể làm chậm 1C: kiểm theo dải, không theo mảnh; đo bằng `stage1_timing`.
- P2.L chạm `lattice.rs`, mô-đun lớn nhất (6.613 dòng) và có test vàng: chỉ thêm biến thể mới, không sửa biến thể classic.
- P2.1 / P2.2 lấy thời gian của Stage 2 (1–5%): seed gần tấm hơn nhưng GLS có ít giờ hơn; luôn đo cả phân bố độ dư lẫn `n`.
- P3.2 đổi roster có thể làm giảm GiantMacroLowN trên `train` (đang ngang Oracle): giới hạn đúng điều kiện `≥ 10` loại mảnh và kiểm `strat120`.
- P4.1 đổi ngưỡng chạm tới lattice golden: bắt buộc chạy `classic_variants_match_v9_golden --ignored` (khoảng 5 phút).
- Ngân sách CI P5 lớn; nếu giới hạn phút CI, ưu tiên full × 2 cho bản cuối trước.

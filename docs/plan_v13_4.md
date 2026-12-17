# Plan v13.4: khắc phục lỗi còn tồn tại của v13.3 và nghiệm thu bằng số liệu

- **Phiên bản tài liệu:** rev 3, ngày 2026-12-17. Nhật ký thay đổi: rev 2 ở mục 10, rev 3 ở mục 11. Rev 3 hợp nhất các điểm tốt của `plan_v13_4_1.md` và sửa các con số đếm sai của rev 2.
- **Điểm xuất phát:** nhánh `feat/v13.3`, HEAD `5c5a857` (18 commit so với v13.2 `2054139`).
- **Nguồn:**
  - `docs/report_v13_3.md`: mục 1–9, gồm đối chiếu với báo cáo kiểm thử độc lập K1–K8 và NOTE 30 s;
  - báo cáo tổng hợp v13.3: 430 lượt chạy solver và 12 lượt A/B;
  - `docs/plan_v13_3.md`: mục 8 (backlog v13.4) và mục 10 (O1–O9);
  - `docs/report_v13_3_merged.md` và `docs/plan_v13_4_1.md` (rev 3 lấy 7 điểm, xem mục 11).
- **Phạm vi:** đây chỉ là plan. Chưa sửa hay thêm dòng code nào. Mọi vị trí code dưới đây đã được kiểm lại trên HEAD `5c5a857`.

---

## 0. Tóm tắt điều hành

v13.3 đúng về hình học: 100% nghiệm hợp lệ, golden V9 trùng bit. Nhưng v13.3 **chưa được nghiệm thu bằng số liệu**: chưa có baseline WP0, chưa chạy `stat_gate`.

Sau khi rà lại code (rev 2), chỉ còn **một lỗi P0 đã xác minh**: thời gian verify và ghi file sau khi solver dừng (WP-A2). Lỗi K2 ("luồng xong trước thắng") bị hạ xuống **có điều kiện**, vì:
- `mod.rs:1689` nằm trong nhánh chỉ chạy khi đề có `piece_rotations` hoặc `MaxWeightedBundles`; các bộ train, strat120, holdout và ab_in không đi qua đó;
- ở Stage 2, `try_publish_valid` trả về sớm nên không bao giờ có ứng viên thứ hai để so;
- A/B 6 file ở 30 s cho kết quả trùng hoàn toàn.

Vì vậy K2 phải được đo ở 105 s trước, rồi mới quyết định có sửa hay không.

| Pha | Mục tiêu | Công | Kết thúc bằng |
|---|---|---|---|
| **v13.4a-rc: sửa lỗi** | WP-A2 (P0); các việc P1 không đổi hành vi WP-A3…A7 | Khoảng 3 ngày code | Binary ứng viên `v13.4a-rc` |
| **Pha M: đo** | Đo `v13.4a-rc` so với v13.2, gồm đo độ lệch giữa các lượt (K2) và cờ `--early-stop` | Khoảng 44 giờ máy | Cổng v13.4a (mục 5.1); tag `v13.4a`; quyết định các nhánh A1, B1, B2, B3, O6 |
| **v13.4b: tối ưu** | A1 (nếu được kích hoạt), B1–B3 (nếu được kích hoạt), O1–O9 | Theo từng mục | Cổng v13.4 (mục 5.2): tổng n ≥ V9 trên cùng máy |

**Không làm** (xem mục 6): trần cứng 35–45% cho Stage 1; điều tra bước lưới cho K3; giảm số lời gọi `Instant::now()`; dọn toàn bộ 111 cảnh báo clippy; sửa `mod.rs:1689` để chữa dao động trên bộ chuẩn.

---

## 1. Danh sách lỗi đầu vào (đã lọc, rev 2)

| Mã | Lỗi | Mức | Bằng chứng | Gói việc |
|---|---|---|---|---|
| K1-io | Verify và ghi JSON sau khi solver dừng nằm ngoài ngân sách thời gian | **P0** | `adv_03` mất 11,38 s ở TL = 5 s, vượt watchdog cứng `soft + 5 s` (`main.rs:232`). Bước verify lại trong `reconcile_with_snapshot` và bước ghi file nằm ngoài `recv_timeout(hard)` (`main.rs:259-288`) | WP-A2 |
| K1-adv03 | `adv_03` cho n dao động 53.968 / 1.000.000 giữa các lượt; **chưa rõ nguyên nhân** | P0 (điều tra) | Trần `FASTPATH_MAX_INSTANCES = 1_000_000` (`router.rs:21`, dùng ở `router.rs:85`) và `LATTICE_MAX_PIECES` (`lattice.rs:5684`) | WP-A2 bước 2 |
| K8-tool | `time_policy_report.py` không biết ngân sách thời gian của lượt chạy | P1 | `CUTOFFS_SEC` gắn cứng ở dòng 10; `main()` không có `--time-limit` (dòng 125-150) | WP-A3 |
| K7 | `panic = "abort"`, nên ở chế độ `--dir` một panic giết mọi file phía sau | P1 | `Cargo.toml:16`; vòng `--dir` ở `main.rs:317-322` chạy trong cùng tiến trình | WP-A4 |
| K6 | `clippy::unwrap_used` = 20, đúng bằng trần CI | P1 | 20 vị trí trong lib (WP-A5) | WP-A5 |
| R6 | 4 lỗi `clippy::approx_constant` | P1 | `profile.rs:554` (`0.7071`) | WP-A5 |
| R7/R8/stat_gate | Lỗi nhỏ ở công cụ và log | P2 | `report_v13_3.md` mục 4.7 và 5 | WP-A6 |
| Plan | 3 chỗ sai trong `plan_v13_3.md` | Tài liệu | `report_v13_3.md` mục 6 | WP-A7 |
| **K2** | Chọn nghiệm theo kiểu "luồng xong trước thắng" | **Đo trước, rồi có điều kiện** | Xem phân tích ở WP-A1 | M6, rồi A1 |
| K8-solver | Solver hầu như chạy hết ngân sách thời gian | Đo trước | Cờ `--early-stop` **đã có** (`main.rs:108`; `sparrow.rs:1428`, `:1555`): dừng khi một level thất bại, thay vì thử epoch mới. Báo cáo độc lập bỏ sót cờ này | M7, rồi O6 |
| R1/R2/R3 | Chưa có baseline; chưa đo WP4/WP9 trên holdout; chưa chạy bộ đa gap | Đo | `report_v13_3.md` mục 5 | Pha M |
| K1-res | Vòng Stage 1C/1E không ngắt được (vượt 1,5–1,8 s ở 3 s; +0,42 s ở 30 s) | Đo trước | Ở `set_000475`, một vòng 1C dài 3,76 s; chưa chạy lại ở ngân sách dài | M4, rồi B1 |
| K4 | Đỉnh RAM 0,7–1,35 GB trên các ca vi mảnh | Đo trước | Chưa biết giới hạn RAM của máy chấm | M2, rồi B2 |
| K5 | Các họ hình yếu | Đo trước | Mới đo util ở 2–3 s, chưa đúng thước đo | M5, rồi O1–O3 |

**Về golden:**
- Golden `classic_variants_match_v9_golden` chỉ gọi `pack_lattice_for_n` (`lattice.rs:6459-6471`), tức chỉ Stage 1C lattice. Nó **không** đi qua `solve_problem`, `select_final`, Stage 2 hay `main.rs`.
- Golden vẫn là bài test hồi quy phải pass, nhưng **không** dùng làm tiêu chí nghiệm thu cho A1 hay A2. Golden chỉ có ý nghĩa nghiệm thu cho B1, vì B1 sửa `lattice.rs`.

---

## 2. Pha v13.4a-rc: các gói việc sửa lỗi

**Nguyên tắc:**
- Mỗi WP là một commit.
- Làm trước các WP **không đổi hành vi** (A3–A7, A2 bước 1). Sau mỗi WP loại này, chạy `cargo test --release --locked -- --test-threads=2` và golden.
- WP-A2 bước 3 là WP duy nhất **đổi hành vi** trong pha này. Commit nó cuối cùng để dễ bisect.

### WP-A2: Đưa thời gian sau khi solver dừng vào ngân sách; điều tra dao động `adv_03` (P0), 1–1,5 ngày

**Hiện trạng** (dòng chảy ở `main.rs:259-288`):
- Bên trong solver: `select_final` (`mod.rs:1147-1185`) verify từng ứng viên khác nhau. Ứng viên trùng bị bỏ qua nhờ so `placements`.
- Sau khi solver trả về:
  - `reconcile_with_snapshot` (`main.rs:187-214`) verify lại snapshot khi `snap_n > o.n`;
  - `write_solution` ghi qua `BufWriter` 256 KiB (`io.rs:439-443`).
  - Hai bước này **nằm ngoài** `recv_timeout(hard)`.
- `hard = soft + 5 s`, nhưng chi phí xử lý 10⁶ mảnh không co lại theo TL.
- Snapshot hiện chỉ lưu `(n, sol)`, không lưu `VerifyReport`.

**Bước 1: đo (không đổi hành vi).**
- Thêm dòng `[trace]` cho `t_select_final` (kèm số ứng viên đã verify), `t_reconcile`, `t_write` và số mảnh đã xuất.
- Chạy `adv_00`–`adv_03` ở TL = 5 s và 105 s, mỗi mức 3 lượt.
- Kết quả cần có: thời gian chia theo từng bước; hệ số `µs/mảnh` cho verify và cho ghi file.

**Bước 2: điều tra dao động 53.968 / 1.000.000 của `adv_03`.**
- Chạy `adv_03` 10 lượt ở 5 s và 3 lượt ở 105 s, có trace. Ghi lại nhánh thắng: router fastpath (`router.rs:85`), lattice, hay nhánh khác.
- Nếu việc chọn nhánh phụ thuộc thời gian, chuyển quyết định định tuyến sang **chỉ dựa trên đặc trưng của đầu vào**.
- Kết quả cần có: một đoạn nguyên nhân gốc ghi vào báo cáo nghiệm thu.

**Bước 3: sửa (đổi hành vi). Cách sửa cụ thể chọn theo số liệu của bước 1:**

| Bước 1 cho thấy thời gian nằm chủ yếu ở | Cách sửa |
|---|---|
| Ghi file (`t_write`) | Giảm chi phí định dạng số: ghi tọa độ bằng `ryu` / định dạng có sẵn của std với số chữ số cố định, tăng bộ đệm. Không đổi định dạng đầu ra |
| Verify lặp (`t_select_final` có nhiều ứng viên, hoặc `t_reconcile`) | Lưu `VerifyReport` cạnh snapshot khi `publish_best` (hàm này đã verify), rồi dùng lại khi cùng epoch và cùng nghiệm. **Không** bỏ bước verify cuối cùng của nghiệm được ghi |
| Cả hai, hoặc vẫn vượt sau khi tối ưu | **Dành sẵn thời gian:** deadline nội bộ = `TL − reserve`, với `reserve = min(5 s, 0,4 · TL, k · n_mảnh_thực_tế)` (rev 3, lấy từ v13.4.1). `k` lấy từ bước 1. `n_mảnh_thực_tế = min(best_n × số mảnh mỗi bộ, 1_000_000)`, tính lại ở mỗi lần kiểm tra hạn dừng; **không** dùng `n_max_strict`, vì như vậy sẽ giữ lại oan cả 5 s khi thực tế chỉ xếp được khoảng 54 nghìn mảnh. Hệ quả: ở TL = 5 s thì `reserve` ≤ 2 s, nên solver luôn còn ≥ 3 s; với ≤ 10⁴ mảnh thì `reserve` chỉ cỡ mili-giây |

Trong mọi trường hợp: nếu tới bước ghi mà đã quá `hard`, vẫn ghi file, nhưng log `warning: post-solve overrun` kèm thời gian.

**Kiểm chứng** (golden không phủ đường code này, nên không dùng golden):
- `adv_00`–`adv_03`, 3 lượt ở mỗi mức thời gian (rev 3: tách ngưỡng theo TL):
  - ở TL = 105 s: mọi lượt có tổng thời gian ≤ TL + 1 s (106 s);
  - ở TL = 5 s: không lượt nào chạm watchdog cứng `soft + 5 s` (≤ 10 s). Ngưỡng chặt hơn đặt theo `k` đo ở bước 1.
- Trung vị n không giảm quá 1% so với v13.3.
- A/B 6 file train (cùng 6 file ở mục 3.4 của report) ở 30 s: n trùng hoàn toàn. Với số mảnh ≤ 10⁴ thì `reserve` không đáng kể.

### WP-A3: `time_policy_report.py` biết ngân sách thời gian (K8-tool), 0,25 ngày, chỉ sửa công cụ

1. Thêm `--time-limit <s>`, bắt buộc khi không chạy `--self-test`. Nếu `trace_digest.csv` có cột thời gian giới hạn thì đối chiếu, báo lỗi khi lệch.
2. Loại mọi mốc cắt ≥ `time-limit`. Nếu không còn mốc nào, in `NO VERDICT: cutoffs exceed run budget` và trả mã ≠ 0.
3. Thêm vào self-test: trace 3 s phải **không** cho ra kết luận "zero-loss cutoff at 30 s".

**Kiểm chứng:** `--self-test` pass; chạy trên trace 3 s của báo cáo độc lập phải ra `NO VERDICT`.

### WP-A4: Cô lập panic theo từng file trong `--dir` (K7), 0,5 ngày, không đổi kết quả từng file

**Thiết kế: tiến trình con.** Trong `run_solve_mode` (`main.rs:317-322`), mỗi file chạy bằng `std::process::Command::new(std::env::current_exe()?)` với dạng `<in> <out>`.
- Tiến trình con phải nhận lại **mọi cờ solve** đang có: `--time-limit`, `--threads`, `--seed`, `--early-stop` (danh sách cờ ở `main.rs:72-111`). Thêm cờ mới sau này thì phải cập nhật cả chỗ này. Một unit test so danh sách cờ để bắt quên.
- Ưu điểm:
  - giữ `panic = "abort"`, không phải đo lại hiệu năng solver;
  - RAM được trả lại hoàn toàn sau mỗi file.
- Khi tiến trình con chết (mã thoát ≠ 0 và không có file đầu ra): ghi `Solution::empty()` cho file đó, log lỗi, rồi tiếp tục.
- Sửa luôn 2 chỗ `in_path.file_name().unwrap()` (`main.rs:318`, `main.rs:398`).
- Chỉ áp dụng tiến trình con cho `run_solve_mode`. `--verify-only --dir` (`run_verify_mode`, `main.rs:388`) vẫn chạy trong cùng tiến trình (rev 3, lấy từ v13.4.1).

**Phương án không chọn:** `panic = "unwind"` cộng `catch_unwind`. Lý do: phải đo lại hiệu năng toàn solver, và phải viết lại panic hook ở `main.rs:244-248`.

**Test** (rev 2: không dùng `cfg(debug_assertions)`, vì cổng test chạy `--release`):
- Tách hàm chạy một file thành một tham số có thể thay thế. Bản thật gọi tiến trình con; bản test là hàm giả.
- Unit test trong `main.rs`, 3 file, hàm giả báo lỗi ở file 2. Kết quả mong đợi:
  - file 1 và file 3 được xử lý;
  - file 2 có đầu ra rỗng hợp lệ;
  - mã thoát là `FAILURE`.
- Không cần cơ chế gây panic thật trong binary, nên không có cửa hậu trong bản phát hành và vẫn qua cổng tuân thủ của CI.

### WP-A5: Đưa `unwrap_used` về 0 và xử lý `approx_constant` (K6, R6), 0,5 ngày, không đổi hành vi

| File | Dòng | Loại | Cách sửa |
|---|---|---|---|
| `solver/mod.rs` | 1689, 1696 | `lock()` / `into_inner()` | `.unwrap_or_else(std::sync::PoisonError::into_inner)` |
| `solver/sparrow.rs` | 139, 295, 1443, 1490, 1526, 1534, 1746, 1965, 2217, 2406, 4406 (11 vị trí; rev 3 bổ sung 2406 và 4406, hai dòng nằm giữa hai khối `#[cfg(test)]` ở 2328 và 5157) | `lock()` / `into_inner()` | Như trên |
| `solver/strip_pack.rs` | 2557, 2693 | `lock()` / `into_inner()` | Như trên |
| `solver/strip_pack_v9.rs` | 2019, 2155 | `lock()` / `into_inner()` | Như trên |
| `solver/sparrow_ng.rs` | 467 (biểu thức bắt đầu ở 462) | `Option::unwrap()` sau `max_by` trên `colliding_ids` (rev 3: rev 2 ghi nhầm là `into_inner()`) | `let Some(pivot_id) = … else { … }`: khi không còn mảnh va chạm thì bỏ qua bước ruin & recreate của vòng đó |
| `solver/constructive.rs` | 1905 | `best.take().unwrap()` | `let Some(..) = best.take() else { … }`, dùng nhánh lui có sẵn |
| `solver/lattice.rs` | 5574 | `as_ref().unwrap()` ngay sau khi gán (trong vòng `for`, dòng 5567) | `let Some(protos) = … else { continue };` |

- **Danh sách chuẩn khi thực thi** là kết quả của `cargo clippy --lib --locked --message-format=json` (rev 3, lấy từ v13.4.1), không phải bảng trên. Bảng trên được lập bằng script loại các khối `#[cfg(test)]` theo cặp ngoặc; lần đếm ra đúng 20.
- Khi `panic = "abort"`, mutex không bao giờ bị poison, nên các thay đổi này không đổi hành vi.
- **Dọn phụ** (rev 3, lấy từ v13.4.1): chuyển `STAGE1_SAFE_GAP` / `STAGE2_SAFE_GAP` (`mod.rs:51-52`) vào `#[cfg(test)]`. Đã kiểm: ngoài định nghĩa, mọi chỗ dùng đều nằm trong khối test (`cde/layout.rs`, `solver/cylinder.rs`, `solver/excavate.rs`). Làm vậy ngăn code mới vô tình dùng lại hằng gap cố định.
- **Mục tiêu: `unwrap_used` = 0** (rev 1 ghi ≤ 2). Hạ trần ratchet của CI xuống 0.
- **`profile.rs:554`:** **không** đổi `0.7071` thành `FRAC_1_SQRT_2`, vì giá trị khác nhau (0,70710677) và có thể đổi kết quả tìm kiếm. Thêm `#[allow(clippy::approx_constant)]` kèm comment một dòng.
- **Kiểm chứng:** golden trùng bit; `cargo clippy --lib` không còn `error`; A/B 6 file ở 30 s cho n trùng.

### WP-A6: Sửa nhỏ ở công cụ và log, 0,25 ngày

1. `select_final` (`mod.rs:1178-1185`): khi rơi về nghiệm rỗng, in `eprintln!("warning: no valid candidate; writing empty solution")`.
2. `stat_gate.py`: khi baseline chỉ có 1 lượt và không có `--noise-bound`, hiện `compute_noise_bound` cho `B = 0` (dòng 67). Đổi thành **báo lỗi**, trừ khi có `--allow-zero-noise`.
3. Self-test A/A của `stat_gate`: so `[r1]` với `[r2, r3]`, hai phía không trùng dữ liệu.
4. `floor_report.py`: khi không truyền `--host`, `--threads` hoặc `--commit`, ghi `auto-detected on report machine` vào tiêu đề.

### WP-A7: Sửa tài liệu, 0,25 ngày

1. `plan_v13_3.md`: sửa 3 chỗ theo `report_v13_3.md` mục 6:
   - `adv_10` có n = 1;
   - pad dùng ngưỡng `max(L, W) ≤ 6000`;
   - `area_ratio` được kẹp trong `[0,55; 16]`.
   - Sửa cả hai cổng: `1/1/2` thành `1/1/1`.
2. Ghi điều kiện chạy test vào cổng và vào `README.md` (rev 3): `cargo test --release --locked -- --test-threads=2`.
3. `ARCHITECTURE.md`: mô tả ngân sách sau khi solver dừng (A2), chế độ `--dir` chạy tiến trình con (A4), và **phạm vi thật của golden** (chỉ Stage 1C).
4. `report_v13_3.md`: đính chính mục 9.2 và 9.4. Chỗ "luồng xong trước thắng" ở `mod.rs:1689` chỉ chạy trên nhánh `custom_finals_geom`, không gây dao động trên bộ chuẩn. (Rev 3: hai con số `main.rs:232` và 314 lời gọi `Instant::now()` đã được sửa trong report ở lần cập nhật này.)

### WP-A1 (có điều kiện, thuộc v13.4b): Chọn nghiệm theo khóa tất định (K2)

**Phân tích lại (rev 2):**

| Vị trí | Chạy khi nào | Vì sao "thay khi tốt hơn" không đủ |
|---|---|---|
| `solver/mod.rs:1689-1694` (trong `solve_problem`, vòng leo `n_target` ở dòng 1656) | **Chỉ** khi `custom_finals_geom` (`mod.rs:1628-1632`): có `piece_rotations` hoặc `MaxWeightedBundles` | Không ảnh hưởng train, strat120, holdout, ab_in |
| `solver/sparrow.rs:283-300` (`try_publish_valid`) | Stage 2 trên mọi bộ | Hàm trả về ngay khi `found_valid` đã true (dòng 289-291), rồi `epoch_stop` dừng các worker khác. Không bao giờ có ứng viên thứ hai |
| `solver/sparrow.rs:1490-1494` (`run_stage2_portfolio`) | Stage 2 trên mọi bộ | Như trên |
| `strip_pack.rs:2694`, `strip_pack_v9.rs:2156` | Stage 1E | `sort_by` chỉ theo một khóa f64; khi bằng nhau thì thứ tự phụ thuộc thứ tự gom |

**Điều kiện kích hoạt** (từ M6): trung bình (max − min) n giữa 5 lượt ở 105 s ≥ 1 bộ mỗi file, **hoặc** `B` của M1 > 0,5% tổng n của `strat120`.

**Thiết kế khi được kích hoạt:**
1. **Cửa sổ gom là bắt buộc** (rev 1 ghi là phương án dự phòng A1b):
   - Bỏ đoạn trả về sớm theo `found_valid` ở `try_publish_valid`.
   - Sau nghiệm thắng đầu tiên, chờ thêm `min(50 ms, 1% thời gian còn lại)` rồi mới bật `epoch_stop`.
   - Trong cửa sổ đó, nhận mọi ứng viên hợp lệ, giữ ứng viên có khóa nhỏ nhất `(used_max_x asc, worker_id asc)`.
   - `try_publish_valid` hiện không nhận `worker_id`, nên phải thêm tham số này.
2. Ở `strip_pack*`, thêm khóa phụ ổn định (chỉ số seed) vào `sort_by`. Việc này không tốn thời gian và có thể làm ngay trong A5 nếu golden vẫn trùng bit.
3. `mod.rs:1689`: áp dụng cùng thiết kế, chỉ có tác dụng trên đề có `piece_rotations` / `MaxWeightedBundles`.

**Kiểm chứng:**
- Dùng `stat_gate` trên `strat120` × 3 so với `v13.4a-rc` (khoảng 10,5 giờ máy), **không** dùng golden.
- Đo lại độ lệch như M6: trung bình (max − min) phải giảm.
- Tổn thất thời gian của cửa sổ gom không được làm giảm tổng n vượt quá `B`.

**Giới hạn:** tín hiệu dừng vẫn phụ thuộc thời gian. Muốn tất định hoàn toàn phải đổi sang work-budget, việc này để sang v14.

---

## 3. Pha M: đo nghiệm thu

Pha này đo **một lần** cho `v13.4a-rc` (gồm toàn bộ code v13.3 cộng A2–A7) so với v13.2. Không đo riêng `5c5a857`; chỉ đo khi cổng FAIL và cần bisect.

| Bước | Nội dung | Giờ máy (ước tính) | Trả lời |
|---|---|---|---|
| M0 | Build `2054139` (`git archive`) và `v13.4a-rc`. Cùng máy thi, cùng số luồng | 10 phút | — |
| M1 | `strat120` × 3 ở 105 s, cả hai binary, bật `--trace-dir` | 2 × 10,5 h | R1: cổng `stat_gate` chính; `B` |
| M2 | holdout × 1 và stress × 1 ở 105 s, cả hai binary. Adversarial × **3** ở 105 s, cả hai binary | 2 × (4,4 + 1,5 + 1,75) h | R2; K4 (RAM); adversarial theo trung vị |
| M3 | Đa gap `hard45` × {0,2; 0,5; 1,5; 3,0} ở 30 s, chỉ `v13.4a-rc`, 3 lượt mỗi mức | 4,5 h | R3: đơn điệu theo gap |
| M4 | Từ trace của M1/M2 (không chạy thêm): phân bố `t_stage1 / TL`, độ vượt giờ, time-to-best | 0 | K1-res, WP5 |
| M5 | Từ M1/M2 cộng `analysis_v13_2/sets_features.csv`: khoảng cách `n_ub − n` theo nhóm | 0 | K5 |
| M6 | **Độ lệch giữa các lượt:** 10 file × 5 lượt ở 105 s, chỉ `v13.4a-rc`. Gồm 8 file `ab_in` (đã có `set_000000`, `set_000020`) và 2 file có `piece_rotations` (lấy từ fixture của `tests/finals_constraints.rs` hoặc tạo biến thể từ train) để phủ `mod.rs:1689` | 1,5 h | Kích hoạt A1 hay không |
| M7 | **Cờ `--early-stop` có sẵn:** `strat120` × 1 ở 105 s với `--early-stop`, chỉ `v13.4a-rc` | ≤ 3,5 h | Kích hoạt O6 hay không; mất bao nhiêu bộ, tiết kiệm bao nhiêu thời gian |

Tổng khoảng 46 giờ máy nếu chạy nối tiếp trên một máy, hoặc khoảng 12 giờ nếu chia cho 4 máy giống hệt nhau (rev 3, lấy từ v13.4.1).
- Khi chia máy, mỗi cặp so sánh (cùng file, v13.2 và `v13.4a-rc`) phải chạy trên **cùng một máy**, để `stat_gate` không lẫn chênh lệch phần cứng vào kết quả.
- Nếu thiếu máy, ưu tiên M1, M2, M6, M3, M7.
- M3 và M6 có thể chạy trên máy khác, vì chỉ so `v13.4a-rc` với chính nó.

**Ngưỡng kích hoạt các nhánh v13.4b:**

| Nhánh | Kích hoạt khi | Việc |
|---|---|---|
| **A1**: khóa tất định | M6: trung bình (max − min) ≥ 1 bộ mỗi file, **hoặc** M1: `B` > 0,5% tổng n | WP-A1 (mục 2) |
| **B1**: deadline trong vòng Stage 1C/1E | M4: có file với `t_stage1 > 0,6 · TL`, **hoặc** vượt giờ > 1 s, **hoặc** chạm watchdog | Dùng trace xác định vòng lặp trong `lattice.rs` / `strip_pack.rs`, thêm kiểm tra `deadline` tối đa mỗi 50 ms. **Kiểm chứng bằng golden** (đường code này có trong golden) và A/B; `set_000475` ở 3 s không còn vòng 1C nào > 1 s |
| **B2**: RAM vi mảnh | M2: đỉnh RAM > 50% giới hạn RAM của máy chấm; **nếu chưa biết giới hạn, dùng ngưỡng mặc định 2 GB** (plan v13.3 O7 từng ghi 2,1 GB cho `adv_03`) | O7 (bố cục tuần hoàn dạng luồng, ghi JSON dạng stream); trước mắt hạ trần `FASTPATH_MAX_INSTANCES` / `LATTICE_MAX_PIECES` theo RAM |
| **B3**: đơn điệu theo gap | M3: có file vi phạm theo định nghĩa ở mục 5.2 | Điều tra tham số tìm kiếm theo gap |
| **O6**: dừng sớm | M7: `--early-stop` mất ≤ `B` bộ trên `strat120` và tiết kiệm thời gian rõ rệt; **hoặc** M4 cho mốc T < TL mà mất 0 bộ | Bật `--early-stop` mặc định, hoặc thêm chính sách dừng theo cửa sổ không cải thiện |

---

## 4. Pha v13.4b: tối ưu chất lượng (kế thừa plan v13.3 mục 8 và 10)

Chỉ bắt đầu khi cổng v13.4a đạt. Thứ tự ưu tiên được chỉnh theo kết quả M5.

| # | Việc | Nhóm (theo K5) | Điều kiện |
|---|---|---|---|
| A1 | Khóa tất định + cửa sổ gom | Tất cả | Ngưỡng ở mục 3 |
| B1–B3 | Theo ngưỡng ở mục 3 | — | Ngưỡng ở mục 3 |
| O1 | Dời ngân sách từ các stage tinh thể sang Stage 2 / bandit cho bộ nhiều loại mảnh | G2, `low_n_many_types` / `GiantMacroLowN` | M5 xác nhận G2 có khoảng cách `n_ub − n` lớn nhất |
| O2 | Tỷ lệ worker bandit (`router.rs:748`, hiện `w_id % 2 == 1`): thử 1/2, 2/3, 3/4 | G2 | Sau O1 |
| O3 | Khung mảnh lớn trước, lấp hốc bằng mảnh nhỏ (`profile.rs:262-280`) | `garment_circles`, `adv_17` | M5 |
| O4 | Bộ phân loại hợp nhất `SetClass` | Tất cả | Nền cho O1–O3 |
| O5 | Thu hồi dư địa Oracle (147 file, −136 bộ) | G1/G2/G3 | Train × 1 trên máy thi |
| O6 | Dừng sớm | Tất cả | Ngưỡng ở mục 3 (M7) |
| O7 | Bố cục tuần hoàn dạng luồng | Vi mảnh | Nhánh B2 |
| O9 | Đa seed trong một lần chạy | G1/G2 | Sau A1, hoặc khi M6 cho thấy nhiễu lớn |

Backlog kế thừa, giữ nguyên điều kiện như plan v13.3 mục 8: grainline trên pipeline chính, nhiều loại bộ có trọng số (khi đề công bố), ngưỡng theo `aspect_ratio`. Rev 3 thêm: sinh biến thể lật cho `allow_flip`. `io.rs:24` / `:173` đã đọc cờ này; chỉ làm khi đề Chung kết xác nhận.

**Chống overfit:** tinh chỉnh trên train con, xác nhận trên holdout, tối đa 3–4 cấu hình mỗi thí nghiệm, không phân nhánh theo tên file.

---

## 5. Cổng phát hành

### 5.1 Cổng v13.4a (cho `v13.4a-rc`)

1. `cargo test --release --locked -- --test-threads=2` pass: lib, bin, `degenerate_fuzz`, `finals_constraints`, cùng các test mới của A4/A6.
2. Golden `classic_variants_match_v9_golden` (`--ignored`) trùng bit. Golden chỉ phủ Stage 1C; phần còn lại được kiểm bằng điều 4–6.
3. `rg -n 'partial_cmp' fabric-nest/src/` cho 0 kết quả; `unwrap_used` = 0; `cargo clippy --lib` không có `error`.
4. M1: `strat120` × 3, 100% VALID, `stat_gate` PASS so với baseline v13.2.
5. M2: holdout và stress, 100% VALID, `stat_gate` PASS với `B_tập = B · √(N_tập / 120)`. Đọc riêng nhóm `*varied_lw*` / `*scaled_aniso*` cho R2.
6. **Adversarial × 3 lượt** (rev 2: không còn 1 lượt):
   - 100% VALID;
   - `adv_06/08/10` cho n = 1/1/1 trong < 1 s ở cả 3 lượt;
   - với `adv_00`–`adv_03`, **trung vị** n của 3 lượt không thấp hơn trung vị của v13.2 quá 1%.
7. **Thời gian** (rev 2: gộp hai điều cũ): ở `--time-limit 105`, mọi file trong M1/M2 có tổng thời gian ≤ TL + 1 s (106 s), kể cả `adv_03`; không file nào bị watchdog cắt.
8. `--dir`: unit test với hàm chạy giả báo lỗi ở file giữa vẫn xử lý các file còn lại (WP-A4).
9. Self-test các công cụ pass, gồm ca mới ở A3 và A6.

Đạt cả 9 điều thì tag `v13.4a`. Lúc đó v13.3 được coi là đã nghiệm thu gián tiếp; không tag `v13.3` riêng.

### 5.2 Cổng v13.4 (sau v13.4b)

1. Toàn bộ cổng v13.4a, áp cho binary cuối.
2. Train × 1 trên máy thi: 100% VALID, **tổng n ≥ V9 chạy trên cùng máy**.
3. Đa gap, định nghĩa vi phạm theo **từng file** (rev 2: không dùng `B` của cả tập):
   - một file vi phạm khi, với hai mức gap g₁ < g₂, ta có `median n(g₁) < median n(g₂) − max(1, spread)`;
   - `spread` = max − min của n giữa các lượt ở mức gap đó;
   - yêu cầu 0 file vi phạm.
4. Mỗi mục A1/B#/O# đã nhập đều có `stat_gate` PASS riêng trên tập nhóm đích và trên `strat120`.
5. Nếu A1 đã nhập: độ lệch theo M6 giảm so với `v13.4a-rc`.

---

## 6. Những việc cố ý **không** làm, kèm lý do

| Đề xuất | Nguồn | Lý do bỏ |
|---|---|---|
| Trần cứng 35–45% `time_limit` cho Stage 1 | Báo cáo độc lập, mục 5.1 | NOTE 30 s: Stage 1 đã tự ở mức ≤ 39% ngân sách |
| Kiểm tra lại bước lưới cho K3 trên 4 file | Báo cáo độc lập, mục 5.3 | NOTE 30 s: 4/4 file đơn điệu. Thay bằng M3 đa lượt |
| Sửa `mod.rs:1689` để chữa dao động của `set_000020` | Báo cáo độc lập K2; rev 1 của plan này | Dòng đó chỉ chạy trên nhánh `custom_finals_geom`; `set_000020` không đi qua (rev 2) |
| Giảm số lời gọi `Instant::now()` (314 lời gọi trong mã sản phẩm; rev 3 sửa từ 287) | Báo cáo độc lập K2 | Con số không phải nguyên nhân. Tất định hoàn toàn cần work-budget, để sang v14 |
| Dọn 111 cảnh báo clippy | Báo cáo độc lập K6 | Không ảnh hưởng tính đúng; refactor có rủi ro đổi hành vi. Để sang v14 |
| Hạ RAM xuống < 300 MB ngay | Báo cáo độc lập, mục 5.4 | Chỉ làm khi nhánh B2 được kích hoạt |
| Đổi `0.7071` thành `FRAC_1_SQRT_2` | Gợi ý của clippy | Đổi giá trị, có thể đổi kết quả |
| Dùng golden để nghiệm thu A1/A2 | Rev 1 của plan này | Golden chỉ phủ `pack_lattice_for_n` |

---

## 7. Thứ tự thực hiện và mốc

| Ngày | Việc | Commit |
|---|---|---|
| D1 | WP-A7, WP-A6, WP-A3 | 3 commit, không đổi hành vi |
| D1–D2 | WP-A5 (unwrap về 0, `approx_constant`); golden và A/B 6 file | 1 commit, không đổi hành vi |
| D2 | WP-A4 (`--dir` tiến trình con) cùng unit test | 1 commit, không đổi kết quả từng file |
| D2–D3 | WP-A2 bước 1 (trace) và bước 2 (điều tra `adv_03`) | 1 commit, chỉ thêm trace |
| D3–D4 | WP-A2 bước 3 (cách sửa chọn theo số liệu bước 1); adv × 3 ở 5 s/105 s, A/B 6 file | 1 commit, **đổi hành vi** → `v13.4a-rc` |
| D4 → D6 | Pha M (khoảng 46 giờ máy) | — |
| D6 | Đánh giá cổng v13.4a; quyết định kích hoạt A1, B1, B2, B3, O6 | Tag `v13.4a` |
| Sau D6 | v13.4b: các nhánh đã kích hoạt, rồi O1 → O2 → O3 …, mỗi mục một chu kỳ "sửa → `stat_gate`" | Theo từng mục |

**Nếu cổng v13.4a FAIL**, bisect theo thứ tự:
1. WP-A2 bước 3;
2. WP-A5 (không đổi hành vi, nhưng kiểm cho chắc);
3. `2f7cdc8` (WP4);
4. `9e609cb` (WP9);
5. các commit WP3: `b523426^..5eb96a1`, gồm `b523426`, `14ae087`, `d2dd6d7`, `5eb96a1`. Dùng `^` vì `b523426..5eb96a1` sẽ bỏ sót chính `b523426`.

Chỉ lúc này mới chạy riêng `5c5a857` ở 105 s.

---

## 8. Rủi ro của chính plan này

| Rủi ro | Mức | Giảm thiểu |
|---|---|---|
| Golden không phủ phần lớn thay đổi, nên hồi quy có thể lọt qua | Trung bình | A/B 6 file sau mỗi WP; `stat_gate` ở pha M là chốt chặn chính |
| A2: `reserve` ước lượng sai, làm mất thời gian tìm kiếm trên bộ lớn | Thấp | `reserve` chỉ dùng khi tối ưu ghi file / verify chưa đủ; `k` lấy từ đo đạc |
| Nguyên nhân dao động `adv_03` nằm ngoài A2 | Trung bình | A2 bước 2 có đầu ra riêng; cổng dùng trung vị 3 lượt. Nếu cần sửa sâu, tách WP riêng, không chặn cổng v13.4a |
| A1, khi được kích hoạt: cửa sổ gom tốn thời gian và làm giảm n | Trung bình | Cửa sổ tối đa 50 ms hoặc 1% thời gian còn lại; nghiệm thu bằng `stat_gate`; bỏ A1 nếu FAIL |
| A4: tiến trình con quên nhận lại một cờ mới | Thấp | Unit test so danh sách cờ |
| A4: chi phí khởi động tiến trình con | Thấp | Vài mili-giây mỗi file |
| Thiếu máy thi cho khoảng 46 giờ của pha M | Cao | Ưu tiên M1, M2, M6, M3, M7; M3 và M6 có thể chạy trên máy khác |
| `--early-stop` (M7) mất bộ trên một số nhóm | Trung bình | Chỉ bật mặc định nếu mất ≤ `B`; nếu không, giữ tắt và làm O6 theo cửa sổ không cải thiện |

---

## 9. Definition of Done v13.4a

- [ ] WP-A2…A7 đã merge, mỗi WP một commit; A2 bước 3 tách riêng.
- [ ] Đủ 9 điều của cổng 5.1.
- [ ] Báo cáo nghiệm thu `docs/report_v13_4a.md` có:
  - kết quả `stat_gate` của M1 và M2;
  - phân bố `t_stage1 / TL` và độ vượt giờ ở 105 s (K1-res);
  - đỉnh RAM theo file (K4);
  - khoảng cách `n_ub − n` theo nhóm (K5);
  - nguyên nhân gốc của dao động `adv_03`;
  - độ lệch giữa các lượt (M6);
  - kết quả `--early-stop` (M7);
  - quyết định kích hoạt A1, B1, B2, B3, O6.
- [ ] `plan_v13_3.md` đã sửa 3 chỗ sai; `ARCHITECTURE.md` khớp code; `report_v13_3.md` đã đính chính mục 9.2 / 9.4.
- [ ] Tag `v13.4a`.

---

## 10. Nhật ký thay đổi rev 2 (tự rà soát rev 1 trên code)

| # | Điểm sai hoặc thiếu ở rev 1 | Bằng chứng | Sửa ở rev 2 |
|---|---|---|---|
| 1 | Coi `mod.rs:1689` là nguồn dao động trên bộ chuẩn | Dòng đó nằm trong nhánh `custom_finals_geom` (`mod.rs:1628-1632`), chỉ chạy khi có `piece_rotations` hoặc `MaxWeightedBundles` | K2 hạ xuống "đo trước, rồi có điều kiện"; đính chính ở A7.4 và mục 6 |
| 2 | "Thay khi tốt hơn" ở Stage 2 | `try_publish_valid` trả về sớm theo `found_valid` (`sparrow.rs:289-291`), nên không có ứng viên thứ hai | Cửa sổ gom thành bắt buộc trong A1; thêm tham số `worker_id` |
| 3 | Dùng golden để nghiệm thu A1/A2 | Golden chỉ gọi `pack_lattice_for_n` (`lattice.rs:6459-6471`) | A1/A2 nghiệm thu bằng A/B và `stat_gate`; golden chỉ nghiệm thu B1 |
| 4 | Xếp K2 vào P0 | A/B 6 file ở 30 s trùng hoàn toàn; nhiễu ở 3 s chủ yếu do cắt giờ Stage 1 | Thêm M6 đo độ lệch ở 105 s; A1 chuyển sang v13.4b có điều kiện |
| 5 | Bỏ sót cờ `--early-stop` có sẵn | `main.rs:108`; `sparrow.rs:1428`, `:1555` | Thêm M7; O6 bắt đầu bằng đo cờ này |
| 6 | A4 thiếu cờ `--early-stop`; test dùng `cfg(debug_assertions)` không chạy ở `--release` | Danh sách cờ `main.rs:72-111`; cổng test chạy `--release` | Tiến trình con nhận lại mọi cờ, có unit test so danh sách; test dùng hàm chạy giả |
| 7 | Cổng adversarial chỉ 1 lượt | `adv_03` dao động 18 lần, `adv_00` dao động 55% | Adversarial × 3, so trung vị |
| 8 | Cổng đa gap dùng `B` của cả tập cho từng file | Sai đơn vị | Định nghĩa vi phạm theo từng file với `max(1, spread)` |
| 9 | Tập đo độ lệch "10 file" thực ra là 8; không phủ `mod.rs:1689`; thiếu giờ máy | `set_000000`, `set_000020` đã nằm trong `ab_in` | M6: 8 file `ab_in` + 2 file có `piece_rotations`; 1,5 h trong bảng M |
| 10 | Mục tiêu `unwrap_used` ≤ 2 | Bảng A5 đã có cách sửa cho cả 20 vị trí | Mục tiêu = 0, trần CI = 0 |
| 11 | B2 chỉ kích hoạt khi biết giới hạn RAM | Giới hạn có thể không bao giờ được công bố | Ngưỡng mặc định 2 GB |
| 12 | A2 bước 3 thiết kế trước khi có số liệu; giả định có `VerifyReport` trong snapshot | Snapshot chỉ lưu `(n, sol)` | Cách sửa chọn theo kết quả bước 1 (bảng 3 nhánh) |
| 13 | Cổng thời gian "≤ TL + 1 s" và "≤ 110 s" chồng nhau | — | Gộp thành một điều: ≤ TL + 1 s, không file nào bị watchdog cắt |

---

## 11. Nhật ký thay đổi rev 3 (hợp nhất với `plan_v13_4_1.md` và tự đính chính)

`plan_v13_4_1.md` được dựng từ rev 1, nên còn 9 lỗi thiết kế mà rev 2 đã sửa (A1 là P0 và nhắm `mod.rs:1689`, dùng golden để nghiệm thu A1/A2, adversarial chỉ 1 lượt, v.v.). Rev 3 giữ rev 2 làm nền và chỉ lấy những điểm của v13.4.1 đã được kiểm đúng trên code.

### 11.1 Điểm lấy từ `plan_v13_4_1.md`

| # | Điểm | Vị trí trong rev 3 |
|---|---|---|
| 1 | `reserve = min(5 s, 0,4 · TL, k · n_mảnh_thực_tế)`, với `n_mảnh_thực_tế` tính từ `best_n` chứ không từ `n_max_strict`. Tránh trường hợp ở TL = 5 s giữ lại cả 5 s và không còn thời gian tìm kiếm | WP-A2 bước 3 |
| 2 | Ở TL = 5 s chỉ đòi không chạm watchdog (≤ 10 s); ≤ TL + 1 s chỉ áp ở 105 s | WP-A2, kiểm chứng |
| 3 | Chuyển `STAGE1_SAFE_GAP` / `STAGE2_SAFE_GAP` (`mod.rs:51-52`) vào `#[cfg(test)]`; đã kiểm, mọi chỗ dùng nằm trong khối test | WP-A5 |
| 4 | `--verify-only --dir` vẫn chạy trong cùng tiến trình | WP-A4 |
| 5 | Danh sách chuẩn của `unwrap` lấy từ `clippy --message-format=json` | WP-A5 |
| 6 | Chia 4 máy, khoảng 12 giờ; rev 3 thêm điều kiện mỗi cặp so sánh phải chạy trên cùng một máy | Mục 3 |
| 7 | Ghi điều kiện test vào `README.md`; thêm `allow_flip` vào backlog | WP-A7, mục 4 |

### 11.2 Tự đính chính các con số (rev 2, `report_v13_3.md` và v13.4.1 đều sai)

Lần đếm ở rev 2 dùng `awk`, bỏ **mọi** dòng sau `#[cfg(test)]` đầu tiên của mỗi file. Nhưng `sparrow.rs` có code sản phẩm nằm giữa hai khối test (2328 và 5157). Rev 3 đếm lại bằng script loại khối test theo cặp ngoặc.

| Nội dung | Rev 2 | v13.4.1 | Đúng (rev 3) |
|---|---|---|---|
| Vị trí `unwrap` trong `sparrow.rs` | Thiếu 2406, 4406 | Thiếu 1534; thừa 5217 (nằm trong test) | 139, 295, 1443, 1490, 1526, 1534, 1746, 1965, 2217, 2406, 4406 |
| Loại `unwrap` ở `sparrow_ng.rs:467` | `into_inner()` | `Option::unwrap()` | `Option::unwrap()` sau `max_by` |
| Dòng watchdog cứng | `main.rs:233` | `main.rs:232` | `main.rs:232` |
| Số `Instant::now()` trong mã sản phẩm | 287 | 287 | 314 (tổng kể cả test: 386) |
| Dải commit WP3 khi bisect | "các commit WP3" | `b523426..5eb96a1` (bỏ sót `b523426`) | `b523426^..5eb96a1` |

Các con số này không làm đổi kết luận hay thứ tự ưu tiên nào.

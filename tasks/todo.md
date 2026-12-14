# Danh sách đầu việc: `fabric-nest` (Rust)

Xem tài liệu kiến trúc tổng thể tại [tasks/plan.md](file:///e:/Hackathon/tasks/plan.md).

---

## Giai đoạn 1: Nền móng, Hợp đồng dữ liệu và Bộ kiểm chuẩn

### Task 1: Thiết lập Rust toolchain và khung dự án `fabric-nest`

**Mô tả:** Cài đặt `rustup` + `cargo` với toolchain thống nhất `stable-x86_64-pc-windows-gnu` (kết hợp MSYS2 sẵn trên máy) trên cả 4 máy, khởi tạo dự án `fabric-nest/` với cấu hình biên dịch tối ưu phát hành (`opt-level = 3`, `lto = "fat"`, `codegen-units = 1`, `panic = "abort"`, `-C target-cpu=native`), các phụ thuộc tối giản (`serde`, `serde_json`, `rayon`, `rand`) và khung CLI hỗ trợ cả chạy 1 file (`fabric-nest <input.json> <output.json>`) lẫn chạy cả thư mục (`fabric-nest --dir <in_dir> <out_dir>`) kèm cờ `--time-limit 105`, `--threads <N>`, `--verify-only`, `--seed <u64>`.

**Tiêu chí nghiệm thu:**
- [x] `rustc --version` và `cargo --version` hoạt động ổn định.
- [x] `fabric-nest/Cargo.toml` và `fabric-nest/.cargo/config.toml` được cấu hình đúng, không có bất kỳ crate mạng nào.
- [x] Binary biên dịch xong chạy độc lập 100% offline.

**Kiểm chứng:**
- [x] Tests pass: `cargo test` trong `e:\Hackathon\fabric-nest`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy `target\release\fabric-nest.exe --help` in ra hướng dẫn CLI.

**Phụ thuộc:** Không

**File liên quan:**
- `fabric-nest/Cargo.toml`
- `fabric-nest/.cargo/config.toml`
- `fabric-nest/src/lib.rs`
- `fabric-nest/src/main.rs`

**Phạm vi ước tính:** Nhỏ (3–4 file)

---

### Task 2: Xây dựng `model.rs` và `io.rs` (JSON chuẩn đề thi và mở rộng Chung kết)

**Mô tả:** Định nghĩa cấu trúc dữ liệu lõi (`Problem`, `PieceSpec`, `Shape::Polygon` / `Shape::Circle`, `Placement`, `Solution`, `Constraints`) và bộ đọc/ghi JSON dùng `BufWriter` (đủ nhanh để ghi file lớn ~25 MB khi $n = 60$, 40 mảnh, 256 đỉnh trong $< 0.3$ giây). Đảm bảo xuất đa giác bằng phép xoay-tịnh tiến chính xác từ đỉnh gốc, giữ nguyên số lượng và thứ tự đỉnh (kể cả đỉnh thẳng hàng), định dạng 10 chữ số thập phân (không dùng ký hiệu khoa học `1e-5`), hỗ trợ danh sách rỗng `{"placements": []}` cho $n = 0$ và nối chế độ `--dir <in_dir> <out_dir>` chạy tuần tự từng file để mỗi test nhận trọn `--threads` và `--time-limit`.

**Tiêu chí nghiệm thu:**
- [x] Parse thành công 1000/1000 file trong `train/` trong dưới 2 giây.
- [x] Đọc và xuất đúng ví dụ `R1 + C1` ($n=1$ và $n=2$) trong đề thi, kể cả đa giác lẫn hình tròn (`radius` / `center`).
- [x] Tách cấu trúc `Constraints` độc lập để sẵn sàng thêm ràng buộc mới ở Vòng Chung kết mà không phá vỡ tương thích JSON Vòng loại.

**Kiểm chứng:**
- [x] Tests pass: `cargo test io::`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy test đọc toàn bộ `train/*.json` không báo lỗi.

**Phụ thuộc:** Task 1

**File liên quan:**
- `fabric-nest/src/model.rs`
- `fabric-nest/src/io.rs`
- `fabric-nest/src/main.rs`

**Phạm vi ước tính:** Nhỏ (3 file)

---

### Task 3: Xây dựng lõi hình học chính xác (`geom/mod.rs` và `geom/distance.rs`)

**Mô tả:** Cài đặt các phép toán 2D `f64`: vector, `Aabb`, `RigidTransform` (`Rot(θ) + T`, tuyệt đối không lật), diện tích Shoelace, kiểm tra điểm nằm trong đa giác đơn (hỗ trợ đa giác lõm và đỉnh thẳng hàng), và hàm tính khoảng cách Euclid chính xác cho mọi cặp hình: đoạn thẳng–đoạn thẳng, điểm–đoạn thẳng, đa giác–đa giác, đa giác–hình tròn (bắt đủ cả 2 ca lồng nhau: tâm hình tròn nằm trong đa giác VÀ đa giác nhỏ nằm trọn trong hình tròn lớn), hình tròn–hình tròn, và kiểm tra nằm trong hình chữ nhật đóng $[0, L] \times [0, W]$.

**Tiêu chí nghiệm thu:**
- [x] Hàm khoảng cách trả về đúng `0.0` khi hai hình giao nhau, chạm nhau hoặc nằm lồng hoàn toàn trong nhau.
- [x] Trả về khoảng cách chính xác $> 0$ khi một mảnh nhỏ nằm trong hõm lõm của mảnh khác (chữ L, chữ U) nhưng không chạm.
- [x] Xử lý chính xác đa giác có đỉnh thẳng hàng liên tiếp và hình tròn có bán kính nguyên $\ge 1$.

**Kiểm chứng:**
- [x] Tests pass: `cargo test geom::distance`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Unit test phủ tối thiểu 12 ca biên (chạm mép, khe $1.000000\text{ mm}$, khe $0.99999\text{ mm}$, lồng trong hình lớn, nằm trong hõm chữ U, tâm tròn trong đa giác lõm, đa giác nhỏ nằm trọn trong hình tròn lớn).

**Phụ thuộc:** Task 2

**File liên quan:**
- `fabric-nest/src/geom/mod.rs`
- `fabric-nest/src/geom/distance.rs`

**Phạm vi ước tính:** Trung bình (2 file cốt lõi)

---

### Task 4: Xây dựng Exact Vector Verifier độc lập (`verifier.rs`)

**Mô tả:** Triển khai bộ kiểm tra độc lập mô phỏng chính xác checker của đề thi theo chuẩn nghiêm ngặt 0 lỗi: tìm phép xoay và tịnh tiến khớp nhất từ đỉnh gốc (giữ nguyên cả đỉnh thẳng hàng) sang đỉnh nộp bằng **trung bình tọa độ các đỉnh** ($\frac{1}{m}\sum P_k$, không dùng trọng tâm Shoelace) và phép quay số phức, kiểm tra độ lệch từng đỉnh $\le \varepsilon = 10^{-6}\text{ mm}$, chạy toàn bộ kiểm tra biên vải $[-\varepsilon, L+\varepsilon] \times [-\varepsilon, W+\varepsilon]$ (hình tròn $[r-\varepsilon, L-r+\varepsilon] \times [r-\varepsilon, W-r+\varepsilon]$) và khoảng cách cặp $\ge 1 - \varepsilon$ trên bản khớp chính xác (dùng phân ô lưới đơn giản để verify 1,500 mảnh trong $< 20\text{ ms}$), kiểm tra đủ mọi loại mảnh và `quantity` từng `set_id` (đánh số liên tục `1..=n`), tính `n`, `WA` và tỉ lệ sử dụng vải. Bổ sung chế độ CLI `--verify-only` (hỗ trợ cả 1 file và `--dir`).

**Tiêu chí nghiệm thu:**
- [x] Chấp nhận ví dụ $n=1, n=2$ trong đề thi và đầu ra rỗng $n=0$.
- [x] Bắt chính xác 100% các lỗi tiêm thử: lật gương, co giãn $1.0001\times$, thiếu 1 đỉnh, đảo thứ tự đỉnh, khe $0.9999\text{ mm}$, vượt mép vải $0.001\text{ mm}$, thiếu mảnh trong 1 bộ, hình tròn vi phạm khe.
- [x] Tính `WA` khớp sai lệch $< 10^{-6}\text{ mm}^2$ so với công thức đề bài.

**Kiểm chứng:**
- [x] Tests pass: `cargo test verifier::`
- [x] Build succeeds: `cargo build --release`
- [ ] Manual check: Chạy `--verify-only` trên file ví dụ đề thi và đối chiếu kết quả trên trang demo `https://it-hackathon-2026.vercel.app/`.

**Phụ thuộc:** Task 3

**File liên quan:**
- `fabric-nest/src/verifier.rs`
- `fabric-nest/src/main.rs`

**Phạm vi ước tính:** Trung bình (2 file)

---

### Task 5: Sinh bộ test ẩn tổng hợp (`stress_tests/`) và công cụ Python

**Mô tả:** Viết 3 script Python phục vụ phát triển và kiểm thử:
1. `tools/gen_stress_tests.py`: sinh ~50 file JSON trong `stress_tests/` phủ đủ 7 nhóm ẩn (hình tròn thuần/hỗn hợp, đa giác siêu lõm L/U/C/T/sao/móc câu, mảnh bắt buộc xoay góc lẻ, max spec 30 loại/40 mảnh/256 đỉnh, cực trị $n=0$, $n=1$, $n=60+$, bẫy hình học đỉnh thẳng hàng/cạnh siêu ngắn/đối xứng gương).
2. `tools/render_svg.py`: đọc input + output JSON và xuất ảnh SVG (tự đảo trục $y$) tô màu theo `set_id`.
3. `tools/benchmark.py`: chạy solver trên danh sách test, hỗ trợ chia shard cho 4 máy (`--shard k/4`), xuất bảng tổng hợp `n`, `WA`, tỉ lệ lấp đầy, thời gian chạy và trạng thái verify.

**Tiêu chí nghiệm thu:**
- [x] Sinh được ít nhất 50 file hợp lệ trong `stress_tests/`, tất cả đều là đa giác đơn ngược chiều kim đồng hồ hoặc hình tròn bán kính nguyên $\ge 1$.
- [x] Toàn bộ 50 file parse sạch qua `fabric-nest`.
- [x] `render_svg.py` vẽ đúng bố cục ví dụ $n=2$ trong đề thi (không bị ngược trục $y$).

**Kiểm chứng:**
- [x] Tests pass: `python tools/gen_stress_tests.py` và kiểm tra parse toàn bộ `stress_tests/*.json`
- [x] Manual check: Mở file SVG ví dụ $n=2$ bằng trình duyệt kiểm tra tọa độ góc dưới-trái $(0, 0)$.

**Phụ thuộc:** Task 2, Task 4

**File liên quan:**
- `tools/gen_stress_tests.py`
- `tools/render_svg.py`
- `tools/benchmark.py`

**Phạm vi ước tính:** Trung bình (3 file)

---

## Checkpoint 1: Hoàn tất Nền móng (Sau Task 1–5)
- [x] `cargo test` và `cargo build --release` chạy sạch không lỗi.
- [ ] `verifier.rs` đã kiểm chứng chéo với checker trên trang demo.
- [x] Bộ 50+ `stress_tests/` và công cụ SVG/benchmark sẵn sàng.
- [x] Rà soát nhanh kết quả với người dùng trước khi sang Giai đoạn 2.

---

## Giai đoạn 2: Tăng tốc Hình học và Cấu trúc Không gian

### Task 6: Tam giác hóa đa giác lõm (`geom/decompose.rs`) và cận trên Minkowski (`geom/offset.rs`)

**Mô tả:** Cài đặt Ear Clipping bền vững cho đa giác đơn 3–256 đỉnh (tự bỏ đỉnh thẳng hàng thừa trên bản sao nội bộ, giữ nguyên đỉnh gốc khi xuất JSON và verify). Tính cận dưới diện tích mở rộng Minkowski an toàn tuyệt đối cho cả đa giác lõm (71,9% dữ liệu `train/`, cạnh ngắn tới `0.056 mm`) lẫn hình tròn với $r = 0.4999995\text{ mm}$ bằng công thức qua các cạnh nằm trên bao lồi $\text{Conv}(P)$: $A_p^{(+r)} = A(P) + r \sum_{e \in \partial P \cap \partial\text{Conv}(P)} |e| + \pi r^2$ (hình tròn: $\pi(R + r)^2$; không dùng Steiner toàn chu vi trên đa giác lõm để tránh ước lượng quá làm cắt nhầm $+1$ bộ), từ đó ra $n_{\max}^{\text{strict}} = \lfloor (L+1)(W+1) / \sum A_p^{(+r)} \rfloor$. Tạo đa giác bao ngoài rút gọn ($\le 24$ đỉnh) ôm trọn mảnh gốc cộng biên $0.5005\text{ mm}$ cho các mảnh $> 28$ đỉnh.

**Tiêu chí nghiệm thu:**
- [x] Tổng diện tích tam giác hóa khớp diện tích Shoelace (sai số $< 10^{-5}$) trên toàn bộ 1000 file `train/` và 50 `stress_tests/`.
- [x] Mọi đỉnh của đa giác gốc đều nằm trong đa giác bao ngoài rút gọn và cách biên ngoài $\ge 0.5005\text{ mm}$.
- [x] $n_{\max}^{\text{strict}} \le \lfloor (L + 1)(W + 1) / \sum A_p \rfloor$, khớp chính xác với đa giác lồi và hình tròn ($\pi(R + r)^2$), và qua unit test xác nhận không bao giờ ước lượng quá $A_p^{(+r)}$ trên đa giác lõm có khe hẹp $< 1\text{ mm}$ và cạnh `0.056 mm`.

**Kiểm chứng:**
- [x] Tests pass: `cargo test geom::decompose` và `cargo test geom::offset`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy kiểm thử toàn bộ 1000 file `train/` + 50 `stress_tests/` không panic.

**Phụ thuộc:** Task 3

**File liên quan:**
- `fabric-nest/src/geom/decompose.rs`
- `fabric-nest/src/geom/offset.rs`
- `fabric-nest/src/geom/mod.rs`

**Phạm vi ước tính:** Trung bình (3 file)

---

### Task 7: Đường tròn nội tiếp cực đại (`geom/poles.rs`) và cấu trúc không gian (`spatial.rs`)

**Mô tả:** Cài đặt thuật toán Polylabel tính sẵn 4–12 đường tròn nội tiếp cực đại (Medial-Axis Poles) cho mỗi loại mảnh, lưu dạng mảng phẳng SoA (`xs`, `ys`, `rs`) thân thiện SIMD (AVX2/AVX-512). Cài đặt `UniformGrid` cập nhật tăng dần $O(k)$ (zero allocation khi di chuyển 1 mảnh, chỉ gỡ/chèn các ô giao với AABB cũ/mới) và lưới mật độ phân cấp tĩnh 2–3 tầng (thay Quadtree động để tránh chi phí tái cân bằng) phục vụ lọc ứng viên va chạm $O(1)$ và lấy mẫu vùng trống/thưa cho Global Jump.

**Tiêu chí nghiệm thu:**
- [x] Mọi Pole sinh ra đều nằm hoàn toàn bên trong đa giác gốc với bán kính không vượt quá khoảng cách tới biên.
- [x] `UniformGrid` trả về tập ứng viên không bao giờ bỏ sót bất kỳ cặp nào có khoảng cách $< 1.001\text{ mm}$ khi so đối chiếu với brute-force $O(N^2)$ trên 100 bố cục ngẫu nhiên 500 mảnh.
- [x] Đạt tốc độ truy vấn lọc thô + Poles $\ge 200,000$ lần/giây trên 1 luồng.

**Kiểm chứng:**
- [x] Tests pass: `cargo test geom::poles` và `cargo test spatial::`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy micro-benchmark tích hợp trong test để đo số truy vấn/giây.

**Phụ thuộc:** Task 6

**File liên quan:**
- `fabric-nest/src/geom/poles.rs`
- `fabric-nest/src/spatial.rs`

**Phạm vi ước tính:** Trung bình (2 file)

---

## Checkpoint 2: Hoàn tất Lõi Hình học (Sau Task 6–7)
- [x] Toàn bộ unit test hình học và đối chiếu brute-force đạt 100%.
- [x] 1000 file `train/` + 50 `stress_tests/` tiền xử lý (tam giác hóa + offset + Poles) sạch 0 lỗi, trung bình $< 30\text{ ms/file}$.

---

## Giai đoạn 3: Tầng 1 — Khởi tạo nhanh đa chiến lược song song

### Task 8: Khám phá cặp lồng ghép (`solver/pair.rs`) và Periodic Interlocking Strip Tiling (`solver/tiling.rs`)

**Mô tả:** Cài đặt kiểm tra khả thi từng mảnh đơn lẻ trong `solver/mod.rs` (trả ngay $n = 0$ trong $< 1\text{ ms}$ nếu có mảnh có MBR/đường kính hoặc $2R$ vượt khổ $L \times W$). Cài đặt tiền xử lý tìm các cặp mảnh ăn khớp mật độ cao (cặp cùng loại xoay $180^\circ$/góc tối ưu và cặp hai mảnh lớn khác loại). Cài đặt chiến lược xếp khối tuần hoàn $k \in \{1, 2, 3, 4\}$ bộ (tùy tỷ lệ diện tích bộ/vải để phủ kín bề rộng $W = 1500$) vào dải hẹp nhất theo chiều $L$, tính bước dịch lặp nhỏ nhất $\Delta x$ bằng tìm kiếm nhị phân theo khoảng cách chính xác để phần lồi khối sau khớp vào phần lõm khối trước (khe $\ge 1.001\text{ mm}$), nhân bản dọc theo $6000\text{ mm}$ rồi xếp nốt phần đuôi dư.

**Tiêu chí nghiệm thu:**
- [x] Chạy xong trong $< 1.5$ giây/test trên các test tiêu chuẩn.
- [x] Xử lý đúng $n = 0$ (không có mảnh vừa vải) và các bộ chứa hình tròn.
- [x] 100% đầu ra vượt qua `verifier.rs`.

**Kiểm chứng:**
- [x] Tests pass: `cargo test solver::pair` và `cargo test solver::tiling`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy thử trên 20 file `train/` + 10 file `stress_tests/` và vẽ SVG soi 3 bố cục.

**Phụ thuộc:** Task 4, Task 7

**File liên quan:**
- `fabric-nest/src/solver/pair.rs`
- `fabric-nest/src/solver/tiling.rs`
- `fabric-nest/src/solver/mod.rs`

**Phạm vi ước tính:** Trung bình (3 file)

---

### Task 9: Global Multi-Set Constructive Packing song song (`solver/constructive.rs`)

**Mô tả:** Cài đặt tìm kiếm nhị phân trên $n \in [1, n_{\max}^{\text{strict}}]$: gom toàn bộ mảnh của $n$ bộ, xếp mảnh lớn (và siêu mảnh cặp) trước, mảnh nhỏ lấp hõm lõm và khe trống sau. Dùng lưới bitset `u64` đa phân giải để tìm vị trí ứng viên Bottom-Left / Min-X / Gravity cực nhanh, sau đó **dịch chốt bằng tọa độ vector chính xác** (exact slide đến đúng khe $1.001\text{ mm}$). Chạy song song bằng Rayon trên nhiều thứ tự sắp xếp và nhiều bộ góc (góc cạnh dài nhất / MBR + 8/16/32 góc đều), chọn nghiệm hợp lệ có $n_0$ lớn nhất giữa Tiling và Global Multi-Set; dừng ngay nếu $n_0 = n_{\max}^{\text{strict}}$.

**Tiêu chí nghiệm thu:**
- [x] Tổng thời gian Tầng 1 (Tiling + Global Multi-Set song song) $< 4$ giây/test.
- [x] Đạt tổng số bộ $n$ cao hơn rõ rệt so với chỉ dùng Tiling (Task 8) trên 50 test mẫu `train/` + 50 `stress_tests/`.
- [x] 100% đầu ra vượt qua `verifier.rs` (kể cả đa giác 256 đỉnh, hình tròn và $n=0$).

**Kiểm chứng:**
- [x] Tests pass: `cargo test solver::constructive`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy `tools/benchmark.py` trên 100 file `train/` + 50 `stress_tests/` ghi nhận Baseline #1.

**Phụ thuộc:** Task 8

**File liên quan:**
- `fabric-nest/src/solver/constructive.rs`
- `fabric-nest/src/solver/mod.rs`
- `fabric-nest/src/main.rs`

**Phạm vi ước tính:** Trung bình (3 file)

---

## Checkpoint 3: Baseline V1 Hoàn chỉnh (Sau Task 8–9)
- [x] Đã có binary Rust hoàn chỉnh chạy được toàn bộ `train/` và `stress_tests/` với tỷ lệ hợp lệ **100%**.
- [x] Ghi lại bảng số liệu Baseline #1 (tổng $WA$, trung bình $n$, tỉ lệ sử dụng vải, thời gian trung bình) để làm chuẩn so sánh cho Tầng 2.
- [x] Vẽ SVG kiểm tra trực quan ít nhất 5 test `train/` và 5 test `stress_tests/` (hình tròn, lõm sâu, 256 đỉnh).

---

## Giai đoạn 4: Tầng 2 — Sparrow-style Overlap Minimization (Đẩy cực đại $n$)

### Task 10: Hàm độ chồng lấn trơn và ma trận trọng số GLS (`solver/loss.rs`)

**Mô tả:** Thiết kế hàm phạt va chạm liên tục `pair_loss(i, j)` bảo đảm `pair_loss == 0.0` khi và chỉ khi cặp mảnh hợp lệ tuyệt đối ở khe $g_{\text{safe}} = 1.0005\text{ mm}$ và tăng đơn điệu tại mọi vị trí chồng lấn (không có vùng gradient bằng phẳng): khi $0 < d < g_{\text{safe}}$ phạt theo $g_{\text{safe}} - d$; khi giao nhau ($d = 0$) phạt $g_{\text{safe}}$ cộng độ xuyên thấu kết hợp cả Poles và hình học phần mũi/góc nhọn ngoài Poles (độ sâu SAT trên cặp tam giác giao nhau từ `decompose.rs` hoặc độ sâu đỉnh lọt trong đa giác kia tới biên), kèm phạt thò biên vải $[0, L_{\text{curr}}] \times [0, W]$. Cài đặt ma trận trọng số động GLS $w_{ij}$ có chu kỳ suy giảm (decay), cập nhật `total_loss` tăng dần $O(k)$ theo tập lân cận của mảnh vừa di chuyển và bộ đệm zero-allocation.

**Tiêu chí nghiệm thu:**
- [x] Trên 500 bố cục thử nghiệm ngẫu nhiên (gồm đa giác lõm sâu và hình tròn), `total_loss == 0.0` tương đương 100% với trạng thái không vi phạm biên và không vi phạm khe của `verifier.rs`.
- [x] Khi hai mảnh tiến lại gần hoặc xuyên sâu hơn (kể cả khi chỉ có 2 mũi/góc nhọn ngoài Poles chồng lên nhau), `pair_loss` tăng đơn điệu thực sự (không phẳng gradient).
- [x] Không cấp phát heap mới và chỉ duyệt $O(k)$ lân cận trong hàm đánh giá/cập nhật mất mát của một mảnh.

**Kiểm chứng:**
- [x] Tests pass: `cargo test solver::loss`
- [x] Build succeeds: `cargo build --release`

**Phụ thuộc:** Task 7

**File liên quan:**
- `fabric-nest/src/solver/loss.rs`
- `fabric-nest/src/solver/mod.rs`

**Phạm vi ước tính:** Trung bình (2 file)

---

### Task 11: Lõi tách va chạm — Global Jump và Continuous Multi-Scale Coordinate Descent (`solver/sparrow.rs` phần 1)

**Mô tả:** Cài đặt động cơ tách va chạm cho một worker đơn luồng:
1. Chọn mảnh đang có đóng góp phạt cao nhất theo trọng số GLS.
2. Pha Global Jump: lấy mẫu ứng viên tại các ô thưa nhất của lưới mật độ phân cấp tĩnh + vị trí tiếp xúc biên lân cận trên 8–16 góc.
3. Pha Continuous Refinement (Pattern Search / Coordinate Descent): tối ưu liên tục $(x, y, \theta)$ với bước co dần từ `(40 mm, 15°)` xuống `(0.05 mm, 0.02°)` để xoay góc lẻ chính xác và trượt vào hõm lõm.
4. Pha thoát kẹt: Swap hai mảnh cùng cỡ và Ruin-and-Recreate (phá một vùng kẹt cục bộ và đặt lại).

**Tiêu chí nghiệm thu:**
- [x] Tách thành công về `total_loss == 0.0` trên các test góc lẻ bắt buộc và test lồng hõm sâu trong `stress_tests/`.
- [x] Đạt tốc độ $\ge 2,000$ bước di chuyển mảnh/giây/luồng trên bố cục 300 mảnh.
- [x] Tăng được ít nhất $+1$ bộ so với Tầng 1 trên các test mẫu có khoảng dư hình học.

**Kiểm chứng:**
- [x] Tests pass: `cargo test solver::sparrow`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy đơn luồng trên 10 test `train/` + 10 `stress_tests/` và vẽ SVG trước/sau khi tách va chạm.

**Phụ thuộc:** Task 10

**File liên quan:**
- `fabric-nest/src/solver/sparrow.rs`

**Phạm vi ước tính:** Trung bình (1–2 file, mật độ thuật toán cao)

---

### Task 12: Strip-Shrink Compaction, 16–20T Portfolio Orchestrator và Dừng sớm thích ứng (`solver/sparrow.rs` phần 2 & `solver/mod.rs`)

**Mô tả:** Kết nối Tầng 1 và Tầng 2 thành bộ điều phối hoàn chỉnh:
- Cài đặt Strip-Shrink Compaction: nén bố cục hợp lệ $n-1$ về $L_{\text{comp}} < 6000$, thả bộ thứ $n$ vào $L_{\text{curr}} > 6000$, thu hẹp dần $L_{\text{curr}} \to 6000$.
- Cài đặt nhánh **Periodic Block Sparrow** cho các test nhiều mảnh ($> 400$ mảnh; `train/` trung vị 483, tối đa 1.428 mảnh): tối ưu liên tục trên khối tuần hoàn $k$ bộ (40–120 mảnh) để thu nhỏ bước lặp $\Delta x$, nhân bản dọc $6000\text{ mm}$, xếp đuôi và đánh bóng cục bộ toàn tấm.
- Chia 16–20 luồng chạy **bất đồng bộ không khóa** (không barrier theo vòng lặp để E-core không kéo chậm P-core trên i7-13650HX 6P+8E) thành Portfolio thích ứng cùng giải $n_{\text{target}}$: test $\le 400$ mảnh chia 40% Strip-Shrink từ $n-1$, 30% Ruin-and-Recreate mạnh, 30% From-Scratch; test $> 400$ mảnh dành thêm tỷ trọng cho nhánh Periodic Block Sparrow.
- Đồng bộ dừng mức ngay lập tức qua `AtomicBool` khi bất kỳ luồng nào tìm thấy nghiệm vượt qua `verifier.rs` để cả đội cùng nhảy sang $n_{\text{target}} + 1$, chia sẻ `global_min_loss` qua `AtomicU64`.
- Cài đặt mốc thời gian mềm **105 giây**, dừng tức thì khi chạm $n_{\max}^{\text{strict}}$, và **Adaptive Stagnation Stopping bảo thủ** (chỉ cắt sớm khi `global_min_loss` lớn vượt ngưỡng tỷ lệ diện tích bộ và đứng yên qua nhiều lượt Ruin-and-Recreate toàn portfolio; tuyệt đối không hy sinh $+1$ bộ để lấy tốc độ).

**Tiêu chí nghiệm thu:**
- [x] Chạy song song 16–20 luồng không deadlock, không race condition, không vượt quá 112 giây trên mọi test (kể cả test 1,500+ mảnh).
- [x] 100% kết quả đầu ra qua Exact Vector Verifier.
- [x] Tổng $WA$ giảm đáng kể (tăng tổng $n$) so với Baseline #1 (Checkpoint 3).

**Kiểm chứng:**
- [x] Tests pass: `cargo test`
- [x] Build succeeds: `cargo build --release`
- [x] Manual check: Chạy `tools/benchmark.py` trên 100 file `train/` + 50 `stress_tests/`, so sánh trực tiếp bảng $n$, $WA$ và thời gian với Checkpoint 3.

**Phụ thuộc:** Task 9, Task 11

**File liên quan:**
- `fabric-nest/src/solver/sparrow.rs`
- `fabric-nest/src/solver/mod.rs`
- `fabric-nest/src/main.rs`

**Phạm vi ước tính:** Trung bình (3 file)

---

## Checkpoint 4: Hoàn tất Solver SOTA (Sau Task 10–12)
- [x] Solver Tầng 1 + Tầng 2 hoạt động đồng bộ, tăng tổng số bộ $n$ rõ rệt so với Baseline #1.
- [x] Mọi test trong 50 `stress_tests/` và 100 mẫu `train/` đều hợp lệ 100% và dưới 112 giây.
- [x] Soi SVG ít nhất 5 ca tăng $n$ thành công nhờ xoay góc lẻ và nhét hõm lõm.

---

## Giai đoạn 5: Benchmark 4 máy, Tinh chỉnh và Nghiệm thu

### Task 13: Benchmark toàn tập 1000 file `train/` trên 4 máy và tinh chỉnh siêu tham số

**Mô tả:** Chạy phân tán 1000 file `train/` trên cả 4 máy (mỗi máy 250 file) bằng `tools/benchmark.py --shard`. Phân tích các test có tỉ lệ lấp đầy thấp nhất hoặc thời gian chạy cao nhất để tinh chỉnh trọng số GLS, bước thu hẹp Strip-Shrink và ngưỡng Adaptive Stagnation. Chạy đo nhiệt độ, xung nhịp ổn định và tinh chỉnh `--threads` (thử 16, 18, 20 luồng) trực tiếp trên máy thi chủ đạo **i7-13650HX** (biên dịch bằng `-C target-cpu=native` trên chính máy i7).

**Tiêu chí nghiệm thu:**
- [x] Hoàn thành chạy toàn bộ 1000/1000 file `train/` và 52/52 `stress_tests/` với tỷ lệ hợp lệ **100%** (0 file lỗi, 0 file timeout $> 115$ giây) qua Kaggle (V6) và GitHub Actions 20 shard (V7).
- [ ] Có báo cáo đo định lượng trên máy thi chủ đạo **i7-13650HX** (tổng $WA$, tổng thời gian chạy, `--threads` tối ưu, nhiệt độ/xung nhịp ổn định).

**Kiểm chứng:**
- [ ] Manual check: Đối chiếu file tổng hợp CSV/JSON từ `tools/benchmark.py` của 4 máy.

**Phụ thuộc:** Task 5, Task 12

**File liên quan:**
- `tools/benchmark.py`
- `fabric-nest/src/solver/sparrow.rs`
- `fabric-nest/src/solver/mod.rs`

**Phạm vi ước tính:** Nhỏ (tinh chỉnh tham số & chạy đo)

---

### Task 14: Kiểm chứng chéo với checker web demo, Kiểm tra tuân thủ luật và Tài liệu kế thừa Chung kết

**Mô tả:** Đưa ít nhất 10 kết quả đa dạng (từ `train/`, hình tròn, đa giác 256 đỉnh, đa giác lõm sâu, $n=0$) lên checker chính thức tại `https://it-hackathon-2026.vercel.app/` để xác minh kết quả khớp 100%. Kiểm tra chạy binary trong chế độ tắt hoàn toàn mạng (Airplane Mode) để đảm bảo tuân thủ tuyệt đối luật thi. Viết tài liệu ngắn `fabric-nest/ARCHITECTURE.md` chỉ rõ các điểm nối mở rộng cho Vòng Chung kết.

**Tiêu chí nghiệm thu:**
- [ ] 10/10 file mẫu được checker chính thức trên trang demo chấm hợp lệ, khớp `n` và `WA` (sai lệch $< 0.01\text{ mm}^2$).
- [x] Binary chạy hoàn toàn bình thường khi ngắt Wi-Fi/Ethernet, không chứa logic nhận diện tên file hay mã băm.
- [x] `fabric-nest/ARCHITECTURE.md` hoàn chỉnh, ngắn gọn, sẵn sàng cho Vòng Chung kết.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release`
- [ ] Manual check: Chạy kiểm tra ở chế độ tắt mạng và đối chiếu kết quả trên trang demo.

**Phụ thuộc:** Task 13

**File liên quan:**
- `fabric-nest/ARCHITECTURE.md`

**Phạm vi ước tính:** Nhỏ (1 file + kiểm chứng thủ công)

---

## Checkpoint 5: Sẵn sàng thi đấu (Sau Task 13–14 & Giai đoạn 6)
- [ ] 100% test hợp lệ, tổng $WA$ tối ưu, 0 timeout, đã kiểm chứng chéo với checker chính thức.
- [ ] Chốt bộ tham số tối ưu (`--threads`, `--time-limit`) và bản build `-C target-cpu=native` trên máy thi chủ đạo **i7-13650HX**.
- [x] Mã nguồn gọn sạch, sẵn sàng mở rộng nhanh cho Vòng Chung kết.

---

## Giai đoạn 6: Nâng cấp V2 — Bứt phá mật độ xếp từ mốc 60,99% (Thực nghiệm 17 file `out_shard1`)

> **Số liệu chuẩn đối chứng (Baseline V1 trên Ryzen 5, `--time-limit 30`, 17 file `set_000000..000064` bước 4):**
> - Hợp lệ: `17/17 (100%)`
> - Tổng số bộ đạt được: **`total_n = 207`** (trên tổng trần diện tích `329`), hiệu suất sử dụng vải trung bình **`60,99%`**.
> - Các ca nghẽn điển hình đã chẩn đoán: `set_000036` (`n = 15/28`, `51,91%`), `set_000056` (`s1 = 2`, `n = 5/9`, `55,45%`, còn trống `793 mm` cuối vải), `set_000044` (`n = 6/10`, `56,47%`), `set_000004` (`n = 11/17`, trống `417 mm`), `set_000008` (`n = 8/13`, trống `468 mm`), `set_000060` (cắt sớm ở `26,99s` khi mới đạt `62,37%`).

### Task 15: Tăng tốc khoảng cách đa giác 50–96 đỉnh bằng chuỗi biên chia khúc (`[Aabb; 8]`) và tính lười tam giác SAT

**Mô tả:** Trên dữ liệu `train/`, các mảnh rập cong có 50–96 đỉnh làm `polygon_polygon_dist` phải xét tới `7,000+` cặp đoạn thẳng và `update_instance_in_place` phải biến đổi toàn bộ ~88 tam giác ở mỗi bước thử. Chia chuỗi đỉnh `world_poly` thành tối đa 8 khúc liên tiếp kèm mảng cố định `[Aabb; 8]` trên `PlacedInstance` để cắt tỉa 95% cặp đoạn thẳng không gần nhau mà vẫn giữ **kết quả `f64` chính xác tuyệt đối 100%**. Đồng thời bỏ lưu `world_tris` khỏi `PlacedInstance`, chỉ biến đổi tọa độ tam giác tại chỗ trong `geometric_overlap_depth` khi hai đa giác thực sự giao nhau (`d == 0.0`).

**Tiêu chí nghiệm thu:**
- [x] Kết quả khoảng cách có cắt tỉa theo khúc khớp sai số `< 1e-12` so với hàm quét toàn bộ cặp đoạn thẳng trên 200 cặp đa giác rập thật ngẫu nhiên.
- [x] Tốc độ `eval_piece_at` và `update_instance_in_place` trên mảnh 70–96 đỉnh tăng tối thiểu `4x`, không phát sinh cấp phát bộ nhớ động mới.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline geom::distance` và `cargo test --release --offline solver::loss`
- [x] Build succeeds: `cargo build --release --offline`

**Phụ thuộc:** Task 12

**File liên quan:**
- `fabric-nest/src/geom/distance.rs`
- `fabric-nest/src/solver/mod.rs`
- `fabric-nest/src/solver/loss.rs`

**Phạm vi ước tính:** Nhỏ (3 file)

---

### Task 16: Nâng cấp Tầng 1 — Quét mịn 250 hàng bitset, tiếp xúc sát mép dọc (`Flush-Y`) và ưu tiên cặp lồng `180°`

**Mô tả:** Khắc phục lỗi Tầng 1 chỉ lấy mẫu 9–11 làn `y` cố định (cách nhau `150–185 mm`) và nhảy qua toàn bộ `blocker.aabb.max_x` khiến mảnh rập không lọt vào khe hẹp hoặc hõm lõm (`set_000056` bị tụt xuống `s1 = 2`). Đổi sang quét mịn theo cột-trước-hàng-sau trên toàn bộ 250 hàng bitset (bước `1–2` ô = `6–12 mm`) kết hợp danh sách tọa độ `y` tiếp xúc sát mép (`0`, `W - ph`, `neighbor.max_y + 1.0015`, `neighbor.min_y - ph - 1.0015`) để xếp khít theo chiều rộng `1500 mm`. Đồng thời kích hoạt đặt theo cặp tự ăn khớp `SelfPairTemplate` (xoay `180°` áp sát nhau) cho các mảnh lớn có `quantity >= 2` ở cả `tiling.rs` và `constructive.rs`.

**Tiêu chí nghiệm thu:**
- [x] Riêng Tầng 1 (`n_stage1`) trên `set_000056.json` tăng từ `2` lên `>= 5` bộ (`s1 = 6`), và tăng mật độ rõ rệt trên toàn tập trong ngân sách Tầng 1 `< 4` giây.
- [x] 100% nghiệm Tầng 1 vượt qua `verifier.rs`.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline solver::`
- [x] Manual check: Chạy `--time-limit 4.0` trên `set_000036.json`, `set_000056.json`, `set_000000.json` kiểm tra chỉ số `s1=` in ra màn hình.

**Phụ thuộc:** Task 15

**File liên quan:**
- `fabric-nest/src/solver/constructive.rs`
- `fabric-nest/src/solver/tiling.rs`
- `fabric-nest/src/solver/pair.rs`

**Phạm vi ước tính:** Trung bình (3 file)

---

### Checkpoint 6: Kiểm chứng Tầng 1 V2 & Tăng tốc Hình học (Sau Task 15–16)
- [x] `cargo test --release --offline` đạt 100% không cảnh báo.
- [x] Tầng 1 tăng rõ rệt `n_stage1` trên nhóm file yếu (`set_000056`: `s1 = 2 -> 6`) mà không vượt ngân sách 4 giây.

---

### Task 17: Sửa lỗi kẹp biên `Global Jump` theo AABB xoay và lấy mẫu ngẫu nhiên đều vùng thưa

**Mô tả:** Sửa lỗi `r_pad.min(20.0)` trong `try_global_jump` khiến các mảnh lớn (`480 × 220 mm`) khi nhảy vào vùng trống sát mép phải/trên/dưới bị thò một nửa ra ngoài biên vải, nhận phạt biên lớn nên bị từ chối dù cuối vải còn trống tới 800 mm. Tính chính xác biên kẹp tâm nhảy theo AABB của từng góc xoay để mọi cú nhảy đều nằm trọn 100% trong `[0, active_length] × [0, W]` (`sheet_boundary_loss == 0.0`). Đồng thời sửa `SpatialIndex::sample_sparsest_points` chọn ngẫu nhiên đa dạng trên toàn bộ tập ô thưa nhất (thay vì luôn lấy 7 ô đầu tiên của phép thế cố định) và bổ sung điểm nhảy áp sát cạnh mảnh lân cận.

**Tiêu chí nghiệm thu:**
- [x] 100% vị trí thử nghiệm sinh ra trong `try_global_jump` (khi mảnh đơn lẻ vừa khổ vải ở góc xoay đó) đều có `sheet_boundary_loss == 0.0`.
- [x] Các điểm lấy mẫu từ `sample_sparsest_points` phân bố đều khắp vùng đuôi vải trống thay vì cụm lại ở một góc.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline spatial::` và `cargo test --release --offline solver::sparrow`
- [x] Build succeeds: `cargo build --release --offline`

**Phụ thuộc:** Task 15

**File liên quan:**
- `fabric-nest/src/solver/sparrow.rs`
- `fabric-nest/src/spatial.rs`

**Phạm vi ước tính:** Nhỏ (2 file)

---

### Task 18: Nén dồn trái hợp lệ (`Left-Gravity Compaction`) và chèn bộ mới ít chồng lấn nhất (`Least-Loss Smart Insertion`)

**Mô tả:** Trước khi chuyển từ nghiệm hợp lệ `n - 1` lên giải `n`, chạy một lượt nén dồn trái hợp lệ nhanh (trượt từng mảnh từ trái sang phải về phía `x = 0` và sát tường `y` trong khi giữ `loss == 0.0`) để dồn toàn bộ khoảng trống dư rải rác về cuối tấm vải. Sau đó thay việc thả ngẫu nhiên các mảnh của bộ thứ `n` bằng `smart_insert_set`: xét từ mảnh lớn nhất đến mảnh nhỏ nhất của bộ mới trên lưới ứng viên vùng thưa/đuôi vải × bộ góc xoay, đặt từng mảnh vào đúng vị trí + góc xoay có `eval_piece_at` nhỏ nhất trước khi bước vào vòng lặp tách va chạm Sparrow.

**Tiêu chí nghiệm thu:**
- [x] Mức `total_raw_loss` khởi đầu khi bắt đầu giải mức `n_target` giảm ít nhất `3x–10x` so với thả ngẫu nhiên.
- [x] Khắc phục được các ca dư 350–800 mm cuối vải (`set_000004`: `11->12`, `set_000008`: `8->9`, `set_000032`: `13->14`, `set_000056`: `5->6`) trong 30 giây.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline solver::sparrow`
- [x] Manual check: Đo trực tiếp trên `set_000056.json` và `set_000004.json` ở `--time-limit 15`.

**Phụ thuộc:** Task 16, Task 17

**File liên quan:**
- `fabric-nest/src/solver/sparrow.rs`

**Phạm vi ước tính:** Nhỏ (1 file)

---

### Task 19: Tối ưu Coordinate Descent 2 pha (Thô–Tinh) và chống cắt sớm khi mật độ vải còn thấp

**Mô tả:** Giảm chi phí mỗi bước `coordinate_descent_piece` bằng cách chia 2 pha: khi mảnh còn chồng sâu (`piece_raw > 12.0`) chỉ dò nhanh 4 hướng trục + 2 bước góc ở 3 thang lớn (`36 mm`, `10 mm`, `2.5 mm`, ~20 lần gọi `eval_piece_at` thay vì ~216 lần); chỉ khi mảnh đã gần hết va chạm (`piece_raw <= 12.0`) mới mở đủ 8 hướng chéo và tinh chỉnh xuống `0.04 mm, 0.018°`. Đồng thời sửa `LevelShared::should_stop`: không bao giờ dừng sớm do bão hòa khi tỉ lệ sử dụng vải hiện tại `< 78%` và vẫn còn thời gian — thay vào đó cho các worker bị kẹt lâu thực hiện tái khởi động đa điểm (nén lại từ `prev_layout` với hệ số nén và góc khác) để tận dụng trọn vẹn ngân sách 30–105 giây.

**Tiêu chí nghiệm thu:**
- [x] Số vòng lặp tách va chạm mỗi giây của Tầng 2 tăng tối thiểu `3x` so với bản V1 trên bố cục 300–550 mảnh.
- [x] Không còn hiện tượng dừng sớm ở ~27 giây khi `util` mới ~62% (`set_000060.json` chạy đủ 30s và tăng `14 -> 15` bộ).

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline`
- [x] Build succeeds: `cargo build --release --offline`

**Phụ thuộc:** Task 18

**File liên quan:**
- `fabric-nest/src/solver/sparrow.rs`

**Phạm vi ước tính:** Nhỏ (1 file)

---

### Task 20: Benchmark đối chứng A/B trên đúng 17 file `train/` và kiểm tra hồi quy 52 `stress_tests/`

**Mô tả:** Chạy lại đúng 17 file đầu của shard 1 (`set_000000.json` đến `set_000064.json`, bước 4) với `--time-limit 30` trên cùng máy Ryzen 5 để đối chiếu từng dòng với bảng Baseline V1 (`total_n = 207`, `avg_util = 60,99%`), xuất SVG kiểm tra trực quan các file tăng mạnh nhất (`set_000036`, `set_000056`, `set_000000`) và chạy lại toàn bộ 52 `stress_tests/` đảm bảo không hồi quy độ chính xác hay thời gian.

**Tiêu chí nghiệm thu:**
- [x] Hợp lệ **100%** trên cả 17/17 file `train/` đối chứng và 52/52 file `stress_tests/`.
- [x] Tổng số bộ trên 17 file tăng từ **`207` lên `226` bộ (+19 bộ, tăng trên 15/17 file, 0 file giảm)**, hiệu suất vải trung bình tăng từ **`60,99%` lên `67,15%`** (giảm `9,55 triệu mm²` vải thừa ở mốc 30s trên Ryzen 5).
- [x] Mọi file đều kết thúc an toàn đúng hạn mức thời gian (không vượt `time_limit + 1.0s`).

**Kiểm chứng:**
- [x] Manual check: Bảng so sánh trước/sau từng file trên 17 file `train/` và báo cáo 52/52 `stress_tests/` (`total_n: 1270 -> 1380`).

**Phụ thuộc:** Task 19

**File liên quan:**
- `tools/benchmark.py`
- `tasks/todo.md`

**Phạm vi ước tính:** Nhỏ (chạy đo kiểm chứng & cập nhật số liệu)

---

## Checkpoint 7: Hoàn tất Nâng cấp Solver V2 (Sau Task 15–20)
- [x] Đã có bảng đối chứng định lượng Before vs After trên 17 file `train/` chứng minh mức tăng tổng `n` (`207 -> 226`) và giảm tổng `WA` (`-9,55 triệu mm²`).
- [x] 52/52 `stress_tests/` hợp lệ 100% (`total_n: 1270 -> 1380`), 0 cảnh báo biên dịch.
- [x] Sẵn sàng cho cả 4 máy chạy full 1.000 file `train/` ở Task 13 (hỗ trợ cả Native Windows lẫn Docker).

---

## Giai đoạn 7: Đột phá V5 - Lattice Band Nesting (Phá mốc 80% hiệu suất vải)

> **Bối cảnh thực nghiệm:** Các tầng cũ (V1–V4) đều xếp theo đơn vị từng bộ nên các mảnh khác hình dạng nằm cạnh nhau tạo khe trống lớn (V4 đạt `145` bộ, `71,03%` trên 8 file `ab_in/` ở mốc 30 giây). Đề thi không yêu cầu mảnh cùng bộ phải nằm gần nhau (`set_id` chỉ là nhãn), trong khi đo mật độ mạng tinh thể kép xoay `180°` theo từng loại mảnh đạt `88%–93%`.

### Task 21: Lõi tính ô cơ sở `LatticeCell` kép 180° và chứng minh khoảng cách Cramer

**Mô tả:** Tạo mô-đun `fabric-nest/src/solver/lattice.rs` tính tối đa 6 ô cơ sở `LatticeCell` đa dạng cho mỗi loại mảnh lớn (hình chữ nhật, đa giác lõm và hình tròn theo mạng lục giác), xét cả hai chế độ hàng ngang và cột dọc, kết hợp hai họ cụm kép xoay `180°` (gạch biên phẳng và cụm lồng thung lũng giữa `[p0 - ux0, p0, p0 + ux0]`), tinh chỉnh góc cục bộ quanh các góc tốt nhất và xác nhận chặt bằng cửa sổ lân cận Cramer với khe an toàn `>= 1,001 mm`.

**Tiêu chí nghiệm thu:**
- [x] Mảnh hình chữ nhật `100 x 50` cho mật độ ô cơ sở khớp lý thuyết `(100 * 50) / (101.001 * 51.001)` trong sai số `4e-3`.
- [x] Đa giác chữ L lõm và hình thang cho khoảng cách chính xác `>= 1,001 mm` trên toàn cửa sổ `5 x 5` ô lân cận, cụm kép `180°` hình thang đạt mật độ `> 0,80`.
- [x] Tuân thủ nghiêm ngặt `RotationPolicy` và không sinh phép lật gương.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline solver::lattice`

**Phụ thuộc:** Task 20

**File liên quan:**
- `fabric-nest/src/solver/lattice.rs`

**Phạm vi ước tính:** Trung bình (1 file mới)

---

### Task 22: Đổ dải theo mặt nạ vị trí, tách trượt dồn trái và nhét mảnh phụ đơn điệu

**Mô tả:** Xây dựng `pack_lattice_for_n` cho phép các dải loại mảnh sau tự đổ vào kệ đỉnh còn trống của dải trước thông qua mặt nạ vị trí mạng tinh thể (`collect_lattice_sites`), tách bước `slide_band_left` riêng cho phần kệ đỉnh và thân dải chính để đóng kín khe đường nối, bổ sung biến thể thả tự do các mảnh lớn có `quantity = 1` vào kệ đỉnh và tăng tốc `tuck_piece_leftmost` bằng prototype xoay dựng sẵn kèm con trỏ `x` đơn điệu. Gán `set_id = (copy_idx / quantity) + 1` đảm bảo mọi bộ đầy đủ 100%.

**Tiêu chí nghiệm thu:**
- [x] Trên `ab_in/set_000000.json`, `build_and_solve_lattice` trả về lời giải hợp lệ 100% qua `verify_solution` với `n >= 20` (thực tế đạt `n = 31` ngay tại Stage 1C).
- [x] Mọi vòng lặp kiểm tra `deadline` và `abort_flag` đầy đủ để không vượt giới hạn thời gian.

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline solver::lattice::tests::solve_lattice_bands_produces_100_percent_verified_complete_sets`

**Phụ thuộc:** Task 21

**File liên quan:**
- `fabric-nest/src/solver/lattice.rs`

**Phạm vi ước tính:** Trung bình (1 file)

---

### Task 23: Nối Stage 1C song song với Stage 1A và bổ sung worker `LatticeSeed` cho Tầng 2

**Mô tả:** Chạy `lattice::build_and_solve_lattice` song song với 4 stride của Stage 1A qua `rayon::join` trong `solver/mod.rs` (tận dụng các luồng CPU nhàn rỗi và dùng tìm kiếm nội suy dây cung theo `used_max_x`), truyền danh sách `lattice_cells` vào `sparrow::run_stage2_portfolio`. Thêm `WorkerKind::LatticeSeed` và `init_lattice_seed` trong `solver/sparrow.rs` để quét 12 biến thể dải mở rộng `[0, 1.20 * L]` không chồng lấn nội bộ rồi đẩy qua cơ chế thu hẹp biên của Sparrow, đồng thời tăng ngưỡng bảo vệ chống restart sớm khi `active_length <= 1.035 * L`.

**Tiêu chí nghiệm thu:**
- [x] Toàn bộ `34/34` unit test (`31` lib + `3` CLI) vượt qua với 0 cảnh báo trình biên dịch.
- [x] Bản release biên dịch thành công ngoại tuyến (`cargo build --release --offline`).

**Kiểm chứng:**
- [x] Tests pass: `cargo test --release --offline`
- [x] Build succeeds: `cargo build --release --offline`

**Phụ thuộc:** Task 22

**File liên quan:**
- `fabric-nest/src/solver/mod.rs`
- `fabric-nest/src/solver/sparrow.rs`
- `fabric-nest/src/solver/lattice.rs`

**Phạm vi ước tính:** Trung bình (3 file)

---

### Task 24: Nghiệm thu benchmark V5 trên `ab_in/` và 52 `stress_tests/`, chuẩn hóa repo public `develop`

**Mô tả:** Chạy đối chứng bản V5 trên 8 file `ab_in/` (`--time-limit 30 --seed 42`) và 52 file `stress_tests/` (`--time-limit 2.5 --seed 42`), kiểm chứng 100% bằng `--verify-only`, xuất SVG trực quan cho các bộ tăng mạnh (`set_000000`, `set_000020`, `set_000052`), và chuẩn hóa lại repo public sạch trên nhánh mặc định `develop` (loại trừ hồ sơ đăng ký và các thư mục output/cache cục bộ trong `.gitignore`).

**Tiêu chí nghiệm thu:**
- [x] Trên 8 file `ab_in/` (`--time-limit 30`): hợp lệ `8/8`, tổng số bộ tăng từ `145` (V4) lên `165` bộ (+20 bộ, 0 file giảm), hiệu suất vải trung bình đạt `80,10%` (`total_WA = 14.331.856,52 mm²`, giảm `31,3%` vải thừa so với V4; `set_000000` đạt `89,22%`, `set_000052` đạt `85,00%`, `set_000004` đạt `80,79%`, `set_000020` đạt `80,01%`).
- [x] Trên 52 `stress_tests/` (`--time-limit 2.5`): hợp lệ `52/52`, `total_n` tăng từ `1.453` (V4) lên `1.645` bộ (+192 bộ), `total_WA` giảm từ `148,34M mm²` xuống `115,31M mm²` (-22,3% vải thừa).
- [x] Repo public `TBL251/Hackathon` hoạt động sạch trên nhánh mặc định `develop`, không chứa tệp hồ sơ đăng ký và dữ liệu cục bộ.

**Kiểm chứng:**
- [x] Automated verify: `fabric-nest.exe --verify-only --dir ab_in out_lattice` (`8/8 VALID`) và `--verify-only --dir stress_tests out_stress` (`52/52 VALID`).
- [x] Visual check: xuất SVG cho `set_000000`, `set_000020`, `set_000052`.

**Phụ thuộc:** Task 23

**File liên quan:**
- `.gitignore`
- `README.md`
- `tasks/plan.md`
- `tasks/todo.md`

**Phạm vi ước tính:** Nhỏ (đo kiểm chứng & cập nhật tài liệu)

---

## Checkpoint 8: Hoàn tất Đột phá V5 Lattice Band Nesting (Sau Task 21–24)
- [x] Vượt mốc 80% hiệu suất trung bình trên bộ chuẩn 8 file `ab_in/` (`80,10%`, `165` bộ, `8/8` hợp lệ).
- [x] Không hồi quy trên 52 `stress_tests/` (`1.645` bộ, `52/52` hợp lệ), `34/34` unit test xanh, 0 cảnh báo.
- [x] Repo public `TBL251/Hackathon` sạch lịch sử và đặt `develop` làm nhánh mặc định.

---

## Giai đoạn 8: Nâng cấp V6 -> V7, Cloud CI 20 Shard và Kiểm toán 1.000 test

### Task 25: Benchmark toàn tập 1.000 test bản V6 trên Kaggle và kiểm toán ảnh layout

**Mô tả:** Chạy toàn bộ 1.000 file `train/` ở mốc thi 105 giây/test trên 5 notebook Kaggle song song (bản V6), tổng hợp `n`, `WA`, tỉ lệ dùng vải và phân tích trực quan nguyên nhân vải thừa trên toàn bộ 1.000 kết quả.

**Tiêu chí nghiệm thu:**
- [x] `1.000/1.000` hợp lệ, `total_n = 17.927` bộ, trung bình `77,19%`, `total_WA = 2.053,10 m²`.
- [x] Xác định chính xác 5 nhóm lãng phí chính của V6 (`153` test rơi về `periodic_set_strip`, khe trên biên, cung tròn cong, lệch độ dốc băng và đuôi cột nguyên).

### Task 26: Triển khai đột phá V7 và thiết lập GitHub Actions CI + Ma trận 20 Shard

**Mô tả:** Triển khai V7 trên `mod.rs`, `lattice.rs`, `constructive.rs`, `sparrow.rs` (tách `Stage 1C` không tranh chấp, ô không trượt ngang, khóa góc bậc hàng, giữ ô trực giao 90° trong top-8, tách 2 làn ngang theo mật độ đặc 2D, trượt khít theo hàng, đảo đáy/nóc, xoay 90° đuôi băng với 20 biến thể và `Compress` chia thời gian) kèm workflow `.github/workflows/ci_and_benchmark.yml` và `tools/kaggle_sharded_run.sh`.

**Tiêu chí nghiệm thu:**
- [x] `41/41` unit test xanh (`0` cảnh báo) và `52/52` `stress_tests/` đạt `1.648` bộ trên GitHub Actions.
- [x] Bộ đối chứng 25 file yếu ở mốc 30s (V7) vượt trội so với 105s (V6): `518` bộ (`78,89%`) so với `486` bộ (`73,81%`, `+32` bộ / `+5,08%`).

### Task 27: Chạy toàn tập 1.000 test bản V7 trên Cloud CI và giải phẫu 19,90% vải thừa còn lại

**Mô tả:** Chạy ma trận 20 shard song song (`--time-limit 105 --seed 42`) trên GitHub Actions cho trọn 1.000 file `train/` (run `49052732827`, ~1 giờ 11 phút, không dùng CPU máy cá nhân), đối chiếu từng file với V6 và phân tích hình học + soi trực tiếp 22 ảnh layout của 7 nhóm điển hình.

**Tiêu chí nghiệm thu:**
- [x] `1.000/1.000` hợp lệ, `total_n = 18.638` bộ (`+711` bộ so với V6: `549` thắng, `432` hòa, `19` thua).
- [x] Hiệu suất trung bình đạt `80,10%` (`+2,91%`), trung vị `80,15%`, P90 `84,62%`, đỉnh `89,47%` (`set_000707`, 36 bộ), `517/1.000` test đạt `>= 80%`, `80/1.000` đạt `>= 85%`, giảm `262,53 m²` tổng vải thừa (`-12,8%`).
- [x] Hoàn tất giải phẫu 5 thành phần vải thừa còn lại (`1,28%` khe dao 1 mm, `11,52%` khe khí giữa hàng eo thắt, `3,23%` hốc lớn nội bộ, `2,02%` đuôi phải, `1,85%` mép biên) làm đầu vào trực tiếp cho V8.

---

## Giai đoạn 9: Triển khai và nghiệm thu V8 (Mục tiêu 83% đến 85,5% trung bình trên 1.000 test)

### Task 28: Năm hạng mục đột phá V8 và dọn bỏ thành phần phản tác dụng

- [x] Chèn mảnh nhỏ không tăng chu kỳ (`CoTileSlot` + `attach_zero_period_co_guests` + `pour_band_co_guests`) vào hốc bầu dục trong ô mạng cơ sở `3x3` cho nhóm mảnh eo thắt, tự trừ nhu cầu mảnh khách khỏi băng riêng.
- [x] Chế độ đóng siêu khối hỗn hợp cho nhóm ít bộ, nhiều loại (`n <= 9`, `>= 10` loại): siêu băng ngang 2 và 3 làn (`find_finite_multi_lane_superband`), 6 hạt giống xếp ba lô cột hỗn hợp (`solve_extended_knapsack_seeds`) và mở khóa `WorkerKind::PeriodicBlock` (`k = 2` bộ ghép `180°`).
- [x] Xếp gói thêm bộ hoàn chỉnh vào đuôi phải và hốc nội bộ (`try_append_sets_into_tail_and_cavities` hỗ trợ cả mảnh đơn 4 góc trực giao lẫn cặp `180°` từ `LatticeCell`, gọi ở Stage 1D và tái kích hoạt ngay khi `Compress` thu ngắn `best_len`).
- [x] Chấm điểm tương thích đường nối 16 lát dọc (`score_candidate_band_profile`) kết hợp hành lang nóc liên tục đặt trước (`reserve_roof_corridor` trên biến thể `12, 13, 14`) và thu hoạch tự nhiên mọi dải hẹp không phụ thuộc góc mặc định hay tỉ lệ diện tích.
- [x] Giữ 4 khe bảo lưu cho ô trực giao biên phẳng (`fit_flat_zero_shear_cell` ngang/dọc) kèm nhánh thuần trực giao (`pure_orthogonal_only` trên biến thể `1, 3, 13`), cắt bỏ `prefer_ceiling`, xóa khóa mù `start_x0_by_spec`, gộp 20 xuống 16 biến thể trực giao hóa, thay `FromScratch` khi `base_n >= 2` bằng `TailFrontier` và xóa tệp tài liệu cũ `optimization_roadmap.md`.

**Kết quả kiểm chứng cục bộ V8:**
- [x] `44/44` unit test (`41` lib + `3` CLI, gồm 3 test V8 mới) vượt qua với `0` cảnh báo; build release offline thành công.
- [x] `52/52` file `stress_tests/` (`--time-limit 2.5 --seed 42`) hợp lệ `100%` qua `--verify-only` (`total_n = 1.643` trên máy Windows cục bộ).
- [x] Trên 22 bộ chẩn đoán đại diện đủ 6 nhóm lỗi của báo cáo V7 (`22/22` hợp lệ qua `--verify-only`):
  - Ở mốc 25 giây/bộ (chưa tới 1/4 ngân sách 105 giây của V6/V7): V8 đạt `301` bộ so với `294` bộ của V7 (`+7` bộ, `7` thắng, `0` thua, hiệu suất trung bình tăng từ `73,53%` lên `75,31%`). Các bộ tăng ở 25 giây gồm `set_000274` (`24 -> 25`), `set_000223` (`8 -> 9`, `+8,52%`), `set_000751` (`8 -> 9`, `+8,68%`), `set_000890` (`18 -> 19`), `set_000239` (`33 -> 34`), `set_000921` (`10 -> 11`, `+7,48%`) và `set_000233` (`16 -> 17`, `+4,95%`).
  - Ở mốc chuẩn thi 105 giây/bộ: `set_000791` (19 loại mảnh, nhóm dưới 70%) tăng thêm từ `6` lên `7` bộ (`69,17% -> 80,70%`, `+11,53%`), nâng tổng tập 22 bộ lên `302` bộ (`+8` bộ so với V7, `8` thắng, `0` thua, trung bình `75,83%`, `+2,30%`).
- [x] Chuyển sang kiến trúc lai V9 trên nhánh độc lập `feat/v9-hybrid-skyline-pack` (giữ nguyên `develop` ở V7 và không chạy build/test cục bộ).

---

## Giai đoạn 10: Kiến trúc lai V9 Crystal-Core + Skyline Jostle trên nhánh độc lập `feat/v9-hybrid-skyline-pack`

### Task 29: Động cơ Skyline biên dạng thật, ghép cặp khác loại không lật, khóa nóc trực giao 2 làn và kiểm chứng 100% trên GitHub Actions

- [x] Bổ sung động cơ `src/solver/strip_pack.rs` (~2.380 dòng): dồn trái và dồn phải theo đường chân trời biên dạng thật (`place_brick_left_gravity`, `place_brick_right_gravity`), trượt lún hốc lõm `52 mm` khi `brick.fill < 0,90`, khử góc trùng `180°` cho khối chữ nhật (`fill >= 0,96`), dao động lắc hai chiều trái phải (`jostle_oscillate_once`) và siêu tham số Late-Acceptance ưu tiên mảnh nghẽn cổ chai (`solve_jostle_metaheuristic` ở Stage 1E với bước nhảy nội suy `proj_n`).
- [x] Tổng hợp gạch siêu khối `MacroBrick` tuân thủ tuyệt đối phép dời hình cứng `SO(2)` không lật tọa độ: xếp chồng `3..=6` cổ áo cong thành bó thìa lồng nhau (`build_arc_stack_brick`, tăng mật độ hộp bao từ `~0,31` lên `0,65..0,76`) kèm sửa hàm tìm dây cung miệng bằng cạnh đơn dài nhất trên bao lồi (`detect_curved_arc_chord`), ghép hai thân rập đối xứng gương/bổ sung khác loại (`PeerPairTemplate` trong `pair.rs` quét góc tương đối `0°/90°/180°/270°` và ép sâu `18` bước) kèm nhét thêm túi nhỏ kiểu búp bê Nga vào hốc rỗng nội bộ không làm phình hộp bao, so sánh trực tiếp `self_pair` với ô mạng `LatticeCell` 2 phần tử kèm khách `CoTileSlot`, và đan xen tỉ lệ Bresenham giữa các lớp gạch lớn/vừa để lấp kín chiều cao `1.500 mm`.
- [x] Mở rộng `src/solver/lattice.rs` lên 22 biến thể (`NUM_LATTICE_VARIANTS = 22`): giữ nguyên 100% chế độ mạng tinh thể cổ điển V7 ở biến thể `0..16`, kích hoạt toàn bộ đường ống V9 ở biến thể `16..22` gồm siêu băng ghép cặp khác loại (`build_peer_pair_lattice_cell`), khóa nóc trực giao 2 làn cùng loại mảnh (`find_self_orthogonal_lane_split`, đậy các hàng đứng bên dưới bằng hàng xoay ngang `90°` trên nóc khi tiết kiệm `> 32 mm` bề ngang thực tế, chèn ô cặp bổ sung vào khe giữa `4` để không đè `prefer_bulk_cell`), mở rộng thu hoạch khe nóc miễn phí lên `comb_h <= 245 mm`, sửa độ vươn trượt trong `simulate_finite_band_impl`, cắt bớt cột lẻ của `CrystalCore` và hoàn tất phần dư bằng `strip_pack::pack_remainders_skyline` (gồm cả `decomp_mode = 2` tách mảnh đơn cho đuôi hẹp).
- [x] Cắt bỏ `-692` dòng mã `BitsetSheet` rời rạc `6 mm` cũ trong `src/solver/constructive.rs` và chuyển toàn bộ đuôi nối bộ sang `strip_pack::append_sets_skyline`.
- [x] Nâng cấp `src/solver/sparrow.rs`: gỡ lỗi cắt sớm 15 giây ở Stage 2 cho các bộ có mật độ mục tiêu `next_util <= 0,875` (mở cửa sổ kiên nhẫn `70%` ngân sách và nới `report_shrink_progress` lên `1,18 * L`), bổ sung `WorkerKind::JostleLns` có pha ép trơn cuối, bước dịch chuyển cặp đôi khóa cứng `try_coupled_pair_move`, tái tạo điểm nóng bằng Skyline (`recreate_window_skyline`) và sửa nghiệm cận hợp lệ trong phạm vi `L + 58 mm`.
- [x] Khóa cờ biên dịch đa vi kiến trúc `RUSTFLAGS="-C target-cpu=x86-64-v3"` kèm `shared-key: "x86-64-v3"` trong `.github/workflows/ci_and_benchmark.yml` (tránh lỗi `SIGILL` khi đổi giữa runner Intel và AMD) và chạy song song 9 shard `hard-diag-105s`.

**Kết quả kiểm chứng đám mây trên nhánh `feat/v9-hybrid-skyline-pack` (GitHub Actions run `49094183560`, commit `57dca4e`, 0% build/test cục bộ):**
- [x] `0` cảnh báo biên dịch; `50/50` unit test đạt `100%` (`47` lib test + `3` CLI test, gồm các test mới kiểm chứng ghép thân quần đối xứng không lật và khóa nóc trực giao 2 làn).
- [x] `52/52` file `stress_tests/` hợp lệ `100%` ở cổng CI 3 giây trên VM 4 vCPU (`total_n = 1.612`).
- [x] Trên 22 bộ khó nhất của báo cáo kiểm toán vải thừa V7 (`--time-limit 105 --seed 42`, `22/22` hợp lệ): đạt `306` bộ so với `294` bộ của V7 và `295` bộ của V6 (`+12` bộ so với V7, `12` thắng, `0` thua, vượt tiếp bản V8 `302` thêm `+4` bộ). Hiệu suất trung bình tăng từ `73,53%` lên `77,13%` (`+3,60%`), số bộ đạt `>= 80%` tăng từ `1/22` lên `5/22`. Nổi bật nhất là `set_000948` (bộ thấp nhất toàn tập 1.000 test) tăng từ `5` lên `6` bộ (`65,49% -> 78,59%`, `+13,10%`, chạm trần nguyên lý thuyết dưới mốc `n = 7` đòi `91,69%`, hoàn tất sau `53,2s`), cùng `set_000791` (`6 -> 7`, `80,70%`), `set_000921` (`10 -> 11`, `82,23%`), `set_000904` (`16 -> 17`, `83,02%`), `set_000233` (`16 -> 17`, `84,09%`), `set_000239` (`33 -> 34`, `82,72%`), `set_000491` (`14 -> 15`, `78,36%`), `set_000768` (`14 -> 15`, `77,81%`), `set_000751` (`8 -> 9`, `78,09%`), `set_000223` (`8 -> 9`, `76,67%`), `set_000274` (`24 -> 25`, `79,54%`) và `set_000890` (`18 -> 19`, `75,70%`).
- [x] Trên 25 bộ đối chứng phân tầng CI (`--time-limit 105 --seed 42`, `25/25` hợp lệ trên VM 4 vCPU đối chiếu với V7 chạy 16 luồng): đạt `523` bộ so với `520` của V7 và `486` của V6 (`+3` bộ so với V7, `+37` bộ so với V6). Hiệu suất trung bình vượt ngưỡng `80%`, đạt `80,06%` (so với `79,11%` của V7), số bộ `>= 80%` tăng từ `8/25` lên `11/25`.
- [x] Tổng hợp toàn bộ 45 bộ chạy chuẩn thi `105s` (`45/45` hợp lệ): đạt `810` bộ so với `796` của V7 và `762` của V6 (`+14` bộ so với V7, `+48` bộ so với V6, `17` thắng / `3` thua), hiệu suất trung bình tăng từ `76,69%` lên `78,69%` (`+2,00%`), số bộ đạt `>= 80%` tăng gần gấp đôi từ `9/45` lên `16/45`.
- [ ] Bước mở rộng tùy chọn: kích hoạt ma trận 20 shard chạy trọn 1.000 file `train/` ở mốc `105s` trực tiếp trên nhánh `feat/v9-hybrid-skyline-pack` trước khi gộp nhánh.

---

## Giai đoạn 11: V11 Superset Portfolio + Variant Ladder trên nhánh `feat/v11-superset-portfolio`

Kế hoạch chi tiết: `docs/superpowers/plans/2026-12-13-v11-superset-portfolio.md`. Xuất phát từ báo cáo kiểm toán V10 (V10 thua V9 `-119` bộ trên 1.000 test, nặng nhất ở nhóm `pcs > 650` và `u7 >= 85%`).

### Task 30: Hạ tầng đo lường công bằng (oracle baseline, strat120, cổng hồi quy theo tầng)

- [x] `tools/build_oracle_baseline.py` -> `tools/oracle_baseline.csv` (n của V7 / V9 / V10 / Oracle cho từng test + 5 tầng `low75`, `mid75_80`, `mid80_85`, `pcs650`, `dense85`).
- [x] Tập đại diện `strat120` (24 test/tầng) trong `tools/floor_report.py`, mặc định cho CI khi `push`.
- [x] `tools/regression_gate.py`: Win/Tie/Loss và `dn` theo tầng; fail khi có bài không hợp lệ, tầng nghiêm ngặt âm, hoặc tổng âm.
- [x] Phát hiện quan trọng: số `v9_n` trong báo cáo kiểm toán được đo trên phần cứng mạnh hơn runner 4 vCPU (chạy lại V9 `64be715` trên chính runner CI, run `49141407088`: `2.489` bộ trên strat120 so với `2.513` của báo cáo). Cổng nghiêm ngặt vì vậy so với V9 đo trên **cùng runner** (`tools/ci_reference_strat120.csv`, cột `v9ci_n`); bảng so với `v9_n` kiểm toán và Oracle chỉ để tham khảo.

### Task 31: V11.0 Superset Portfolio (V9 chính xác từng bit + V10 chỉ bổ sung)

- [x] Một lần tổng hợp ô mạng, hai cách chọn: `classic` (V9 chính xác) cho biến thể `0..22`, `extended` (V10) cho `22..28`; mọi tính năng V10 bị khóa sau cờ `ext` nên không thể làm hỏng nhánh V9.
- [x] Test vàng `classic_variants_match_v9_golden`: 4 bộ x 22 biến thể khớp V9 tuyệt đối (chạy trong CI).
- [x] Stage 2 không dừng sớm: khi một mức `n` bế tắc thì khởi động lại với RNG/seed xoay vòng cho tới hết ngân sách (xếp hạng chỉ theo tổng WA). Cờ `--early-stop` giữ hành vi cũ.
- [x] Sửa `build_excavated_frontier_seed` thiếu kiểm tra deadline (stress test vượt `15 s` trên ngân sách `3 s`).
- [x] CI strat120 (run `49138867826`): `2.493` bộ = **`+4`** so với V9 cùng runner (`6` thắng / `112` hòa / `2` thua).

### Task 32: V11.1 Variant Ladder (đột phá cho bài lớn)

- [x] Đo đạc: một biến thể mạng ở `n` lớn cần `5..15 s` (`90%` thời gian nằm trong `tuck_piece_leftmost`), trong khi ngân sách seed Stage 2 chỉ `<= 5,4 s` cho cả 22 biến thể -> các layout mạng vừa khít `L` không bao giờ được hoàn tất (ví dụ `set_000247`: biến thể 4 xếp `n = 33` trong `5.957 mm` nhưng V9/V11.0 chỉ đạt `32`).
- [x] Stage 2: chạy trước `k` biến thể chặt nhất của mức trước (xếp hạng lại theo `used_max_x` đo được sau mỗi mức) với ngân sách đủ để hoàn tất (`22%` thời gian còn lại, `0,2..20 s`); biến thể đầu tiên vừa `L` thắng mức ngay và dừng các biến thể còn lại, nếu không thì tất cả thành seed đã xếp hạng.
- [x] `translate_instance_into` không cấp phát trong vòng quét `tuck` (số học y hệt, test vàng vẫn khớp, nhanh hơn ~14%).
- [x] Test phụ thuộc thời gian chạy trong rayon pool riêng (pool toàn cục dùng chung giữa các test gây trễ deadline trên CI).
- [x] CI strat120 (run `49147009381`, `120/120` hợp lệ): `2.505` bộ = **`+16`** so với V9 cùng runner (`17` thắng / `102` hòa / `1` thua), **`+12`** so với V11.0; mọi tầng đều dương: `low75 +3`, `mid75_80 +1`, `mid80_85 +2`, `pcs650 +4`, `dense85 +6`.
- [x] Holdout 150 test (run `49149532375`): `150/150` hợp lệ, `2.118` bộ, thời gian tối đa `105,22 s`.
- [x] Toàn tập 1.000 test (`1000/1000` hợp lệ): V11.1 (run `49149542913`) đạt **`18.740`** bộ so với **`18.701`** của V9 chạy lại trên cùng runner (run `49149553345`) = **`+39`** bộ (`53` thắng / `933` hòa / `14` thua), mọi tầng đều dương: `low75 +4`, `mid75_80 +13`, `mid80_85 +9`, `pcs650 +8`, `dense85 +5`. Số test `>= 80%` tăng `574 -> 591`, WA giảm `1.756,1 -> 1.741,8` triệu mm². Lưu tại `tools/ci_reference_full.csv` (`v9ci_n`, `v11_1ci_n`), cổng CI của tập `full` từ nay so với file này.

### Task 33: V11.2 khôi phục seed jostle V9 (sửa nguồn thua có hệ thống)

- [x] Phân tích 14 test thua: `set_000768` thua ổn định ở mọi seed (`42`, `1`, `7`: V9 `15`, V11.1 `14`). Truy vết: V9 thắng `n = 15` nhờ một seed jostle dài `6.020 mm` (lố `L` `20 mm`, được `repair_near_valid_layout` sửa) và một seed `6.149 mm`; bản strip-pack viết lại của V10 không còn tạo ra hai seed này (tốt nhất `6.152,7 mm`). Tắt ladder hay tắt extras đều không đổi kết quả -> nguyên nhân nằm ở strip-pack, không phải ladder.
- [x] `strip_pack_v9.rs` = strip-pack V9 (`64be715`) nguyên văn (các hàm phụ thuộc `build_instance`, `instances_violate_gap`, `detect_curved_arc_chord`, geom, spatial đã đối chiếu không đổi). Stage 2 chạy jostle V9 trên ô `classic` với đúng deadline seed của V9, sau đó jostle V10 chạy trên một lát thời gian **bổ sung** (`30%` ngân sách seed) -> superset thật sự.
- [x] Test `v9_jostle_seeds_keep_repairable_seed_on_set_000768` (seed tốt nhất phải `<= L + 58 mm`; đã xác nhận test FAIL với strip-pack V10: `6.152,7 mm`).
- [x] Cục bộ (4 luồng): `set_000768` `14 -> 15`; trong 14 test thua CI, `5` test về lại bằng V9 (`000023`, `000085`, `000768`, `000907`, `000966`); `7` test V9 chạy cục bộ cũng chỉ bằng V11.2 (chênh lệch do phần cứng/thời gian của runner); còn `000787` (V9 giải `n = 17` ở giây `103`) và `000850` (layout Stage 1 khác) là do Stage 1 V11 tốn thêm ~4 s cho ô mở rộng.
- [x] CI strat120 (run `49174931973`, `120/120` hợp lệ): `2.504` bộ = **`+15`** so với V9 cùng runner, **`15` thắng / `105` hòa / `0` thua**, mọi tầng dương (`low75 +3`, `mid75_80 +1`, `mid80_85 +2`, `pcs650 +3`, `dense85 +6`).
- [x] Toàn tập 1.000 test (run `49174938774`, `1000/1000` hợp lệ, tối đa `105,21 s`): `18.740` bộ = **`+39`** so với V9 cùng runner (`54` thắng / `931` hòa / `15` thua), mọi tầng dương (`low75 +3`, `mid75_80 +10`, `mid80_85 +12`, `pcs650 +7`, `dense85 +7`); `set_000768` đã về `15`. So với V11.1: `+0` (`12` thắng / `12` thua) -> biên độ nhiễu thời gian của runner giữa hai lần chạy gần như cùng mã là khoảng `±12` test, nên `15` test thua còn lại phần lớn là nhiễu deadline (danh sách thua đổi giữa các lần chạy: chỉ `9/15` trùng với V11.1).

### Task 34: V11.3 Robustness (anytime, bộ nhớ, bộ test đối kháng)

- [x] Công cụ: `tools/benchmark.py` đo RAM đỉnh từng test (`peak_mb`); `tools/gen_adversarial.py` sinh 20 ca biên/đối kháng (`adversarial_tests/`); CI có subset `stress`, `adversarial`; `tools/compare_runs.py` so sánh trước/sau từng test.
- [x] Anytime: nghiệm hợp lệ tốt nhất được lưu (`publish_best`) ở mỗi lần Stage 1/Stage 2 thắng; solver chạy trên thread riêng, watchdog ghi snapshot tại `soft + 5 s`; panic hook ghi snapshot (release dùng `panic = "abort"`). Đã thử: tiêm `sleep 60 s` và tiêm `panic!` -> cả hai ghi nghiệm hợp lệ.
- [x] Bộ nhớ: lattice giới hạn `LATTICE_MAX_PIECES = 1.000.000` mảnh, chạy tuần tự biến thể khi vượt `LATTICE_SEQ_PIECES = 100.000`; bỏ 1A/1D/Stage 2 ở chế độ khổng lồ. Sửa panic `clamp(lo, n_cap)` khi `n_est == n_cap`.
- [x] CI trước/sau (báo cáo `docs/v11_3_robustness_report.md`, CSV `docs/v11_3_per_test_before_after.csv`): adversarial thời gian tối đa `123,49 -> 105,28 s` (bản cũ fail cổng 120 s ở adv_00/02), RAM tối đa `8.757 -> 2.112 MB`, adv_03 `54.626 -> 1.000.000` bộ; train `18.739 -> 18.736` (`12/971/17`), holdout `2.116 -> 2.118`, stress `1.668 -> 1.667`, mọi test hợp lệ -> trong biên nhiễu (hai lần chạy cùng mã V11.2: `17/965/18`).
- [ ] Giới hạn đã biết: ca vừa khít khe 0 (adv_06/08/10) trả n=0 do biên an toàn; vòng tròn r=1 (adv_01) chỉ ~11%; ở chế độ `--dir` thread solver bị bỏ lại khi watchdog kích hoạt vẫn chiếm CPU.
- [x] Thử nghiệm bị loại: bật worker `Compress` ở 4 luồng khi `prev_len * (n+1) > L * n` (n nhỏ 4..7, nơi ngưỡng `0.88 L` cũ bỏ sót). A/B cục bộ 8 test n=5..7 (105 s, 4 luồng): `7` hòa, `1` thua (`set_000948` `6 -> 5`, vì slot `TailFrontier` bị thay bởi `Compress` mà `TailFrontier` mới là worker tìm ra `n = 6`). Không giữ.

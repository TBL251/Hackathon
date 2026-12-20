# fabric-nest — Bộ giải tối ưu sơ đồ cắt vải 2D (IT Hackathon 2026)

Bộ giải bài toán lập sơ đồ cắt vải 2D (marker making / 2D irregular strip packing) viết bằng **Rust**, chạy hoàn toàn ngoại tuyến, đảm bảo hợp lệ 100% theo hình học vector chính xác `f64` và được thiết kế mô-đun để kế thừa mở rộng trực tiếp ở Vòng Chung kết.

## Tóm tắt bài toán

Cho tấm vải chữ nhật $L = 6000\text{ mm}$, $W = 1500\text{ mm}$ và một bộ rập gồm tối đa 30 loại mảnh (tổng tối đa 40 mảnh/bộ). Mỗi mảnh là một đa giác đơn (3–256 đỉnh, có thể lõm, ngược chiều kim đồng hồ) hoặc một hình tròn bán kính nguyên $R \ge 1\text{ mm}$.

- Mục tiêu số 1: tối đa hóa số bộ hoàn chỉnh $n$, tương đương tối thiểu hóa diện tích vải thừa $WA = L \times W - n \times A_{\text{bộ}}$.
- Mục tiêu số 2 (xét khi chênh lệch tổng $WA < 0{,}01\text{ mm}^2$): giảm thời gian chạy, giới hạn cứng dưới 120 giây/bộ.
- Ràng buộc cứng: xoay tự do liên tục $[0, 2\pi)$ không được lật mặt, nằm trọn trong $[0, L] \times [0, W]$ (được chạm mép), khoảng cách Euclid giữa mọi cặp mảnh $\ge g = 1\text{ mm}$ (sai số kiểm tra $\varepsilon = 10^{-6}\text{ mm}$), vận hành 100% ngoại tuyến.

## Cấu trúc thư mục

```text
Hackathon/
├── .github/workflows/
│   └── ci_and_benchmark.yml       # Cloud CI miễn phí + chạy ma trận 20 shard song song 1.000 test trên GitHub Actions
├── Dockerfile                     # Multi-stage Docker build (Rust release + Python 3 tools)
├── docker-compose.yml             # Chạy ngay solver hoặc benchmark offline (network_mode: none)
├── train/                         # 1.000 bộ dữ liệu rập quần huấn luyện (set_000000..set_000999.json)
├── holdout/                       # 150 bộ kiểm thử tổng quát hóa (đa dạng L x W, mảnh tròn, lõm đồng lát)
├── stress_tests/                  # 52 bộ kiểm thử cực biên tổng hợp (tròn, 256 đỉnh, lõm sâu, n=0/1/100+)
├── adversarial_tests/             # 20 bộ đối kháng biên (khít tuyệt đối, vi mảnh 1.000.000+, hốc răng lược)
├── tools/
│   ├── gen_stress_tests.py        # Sinh và tự kiểm tra hình học 52 bộ stress_tests/
│   ├── gen_gap_variants.py        # Sinh bộ kiểm thử đa mức khe cắt gap cho WP3
│   ├── render_svg.py              # Xuất sơ đồ cắt ra ảnh SVG (tự đảo trục y, gốc (0,0) ở dưới-trái)
│   ├── benchmark.py               # Đo hàng loạt, chia shard (--shard k/N), xuất CSV và lưu *.trace.log
│   ├── floor_report.py            # Chọn tập con (strat120, hard45, ...) và lập báo cáo kèm tiêu đề nguồn gốc
│   ├── regression_gate.py         # Cổng đối chiếu 1 lượt chạy với bảng mốc cố định
│   ├── stat_gate.py               # Cổng hồi quy thống kê đa lượt chạy (trung vị, biên nhiễu B, kiểm định dấu)
│   ├── trace_digest.py            # Trích xuất n_stage1, stage thắng và time-to-best theo nhóm G0–G3
│   ├── parse_ci_log.py            # Đổi log benchmark GitHub Actions sang CSV cho stat_gate.py
│   ├── seed_gap.py                # Tỉ lệ giải level n+1 theo độ dư seed (từ *.trace.log)
│   ├── groups.csv                 # Nhãn nhóm G0–G3 và solver_group của 1.222 bộ (dùng bởi stat_gate/trace_digest)
│   ├── time_policy_report.py      # Phân tích phân phối time-to-best và đường cong cắt sớm T giây
│   └── kaggle_sharded_run.sh      # Script dự phòng chạy chia phần trên Kaggle CPU
├── docs/
│   ├── plan_v13_6_1.md            # Kế hoạch hiện hành (v13.6.1)
│   ├── report_v13_6_issues.md     # Các vấn đề tồn tại của v13.6
│   └── report_v13_5_status.md     # Nhật ký kết quả các phiên bản v13.5–v13.6 (§1–§27)
├── tasks/
│   ├── plan.md                    # Kiến trúc kỹ thuật tổng thể giai đoạn đầu
│   └── todo.md                    # Nhật ký nghiệm thu các phiên bản đầu
└── fabric-nest/                   # Mã nguồn Rust chính
    ├── Cargo.toml
    ├── .cargo/config.toml         # Bật -C target-cpu=native
    ├── ARCHITECTURE.md            # Kiến trúc v13.6 và trạng thái hỗ trợ các ràng buộc Vòng Chung kết
    ├── tests/
    │   ├── finals_constraints.rs  # 15 bài kiểm thử tích hợp cho ràng buộc Chung kết và đọc objective
    │   └── degenerate_fuzz.rs     # Bộ kiểm thử suy biến (đỉnh trùng, thẳng hàng, cạnh 0,05 mm, tự cắt)
    └── src/
        ├── lib.rs
        ├── main.rs                # CLI chạy 1 file, chạy thư mục (--dir) và kiểm chứng (--verify-only)
        ├── model.rs               # Problem, PieceSpec, Shape, Placement, Solution, Constraints, ObjectiveMode
        ├── io.rs                  # Đọc/ghi JSON nguyên tử (.tmp + rename), kiểm tra đầu vào và đọc objective
        ├── verifier.rs            # Exact Vector Verifier độc lập (khớp Procrustes trung bình đỉnh gốc)
        ├── spatial.rs             # UniformGrid cập nhật tăng dần O(1) + lưới mật độ 50x50 mm
        ├── cde/
        │   ├── mod.rs             # Biên an toàn f32 co giãn theo kích thước tấm, cờ FABRIC_NEST_TRACE
        │   ├── layout.rs          # CompiledProblem và CdeLayout (SoA f32 + kiểm tra chính xác f64)
        │   ├── quadtree.rs        # HazardQuadtree truy vấn không gian phân cấp
        │   ├── rot_bank.rs        # Ngân hàng góc xoay tiền biên dịch và tiếp xúc cặp mảnh
        │   └── surrogate.rs       # Phủ bao lồi ngoài <= 6 phần cho đa giác lõm
        ├── geom/
        │   ├── mod.rs             # Vec2, Aabb, RigidTransform, cmp_f64_asc/desc an toàn với NaN
        │   ├── distance.rs        # Khoảng cách f64 chính xác + chuỗi cạnh chia 8 khúc [Aabb; 8]
        │   ├── decompose.rs       # Tam giác hóa Ear Clipping + phân rã lồi bao ngoài + SAT
        │   ├── nfp.rs             # IFP, NFP vát góc bao ngoài và tiếp xúc quỹ đạo 2D
        │   ├── offset.rs          # Cận trên n_max_strict (Minkowski + cận 1D hình tròn) & bao ngoài <= 24 đỉnh
        │   └── poles.rs           # Đường tròn nội tiếp cực đại (Medial-Axis Poles) dạng SoA
        └── solver/
            ├── mod.rs             # Stage 0 khít biên, select_final, snapshot epoch, ScaleProfile, điều phối 2 tầng
            ├── profile.rs         # SetProfile và phân loại SetGroup theo mật độ tương đối
            ├── router.rs          # Đầu dò Fast-CDE, đường nhanh lục giác/kim chéo, bandit đa worker
            ├── pair.rs            # Góc xoay theo cạnh bao lồi/đường chéo, cặp 180°, pocket mate, macro-cluster
            ├── tiling.rs          # Tầng 1A: Periodic Interlocking Strip Tiling
            ├── super_tile.rs      # Tầng 1A-PRO: Toroidal Periodic Tiling & Super-Column Set-Cover
            ├── constructive.rs    # Tầng 1B: Global Multi-Set Constructive + chèn đuôi phải/hốc lớn
            ├── lattice.rs         # Tầng 1C: Lattice Band Nesting + 1C-ORTH + golden V9
            ├── strip_pack.rs      # Tầng 1E: Continuous Skyline BLF & Bidirectional Jostle
            ├── strip_pack_v9.rs   # Bản đối chiếu V9 sinh hạt giống jostle cho Tầng 2
            ├── nfp_blf.rs         # IFP + NFP Bottom-Left-Fill đa thứ tự
            ├── hetero_beam.rs     # Tìm kiếm chùm NFP đa loại mảnh
            ├── cylinder.rs        # Xếp tuần hoàn trên mặt trụ X rồi trải phẳng
            ├── excavate.rs        # Đào rỗng đường nối băng và đuôi phải
            ├── compaction.rs      # Nén đồng thời theo trục tách, nới mảnh khóa vòm và LNS cụm NFP
            ├── qp_compact.rs      # Nén tuyến tính hóa 3 bậc tự do bằng Dual-QP
            ├── loss.rs            # Hàm phạt trơn không phẳng gradient + trọng số GLS thưa
            ├── sparrow.rs         # Tầng 2 chính: StripShrink, LatticeSeed, JostleLns, Compress, Coord Descent
            └── sparrow_ng.rs      # Tầng 2 trên lõi Fast-CDE + chế độ MinStripLength
```

---

## Cách 1: Chạy ngay bằng Docker (clone về là chạy được trên mọi máy)

Cách này không yêu cầu cài Rust, MSYS2 hay Python trên máy chủ. Container chạy ở chế độ `network_mode: "none"` (ngắt mạng hoàn toàn đúng luật thi).

### 1.1 Dùng Docker Compose (gọn nhất)

```bash
# Build image tối ưu theo tập lệnh CPU của máy hiện tại
docker compose build

# Giải 1 file đầu vào -> ghi kết quả vào thư mục ./out/
docker compose run --rm solver train/set_000000.json out/set_000000.json --time-limit 30

# Kiểm chứng độc lập file kết quả
docker compose run --rm solver --verify-only train/set_000000.json out/set_000000.json

# Giải toàn bộ 1 thư mục
docker compose run --rm solver --dir stress_tests out/stress --time-limit 10

# Chạy benchmark phân tán chia 4 máy (máy 1 chạy 1/4, các máy khác đổi thành 2/4, 3/4, 4/4)
docker compose run --rm benchmark --input-dir train --out-dir out --shard 1/4 --time-limit 30 --csv out/shard1.csv
```

### 1.2 Dùng lệnh `docker` thuần (nếu máy chưa bật plugin Compose)

```powershell
# Build image
docker build -t fabric-nest .

# Giải 1 file trên Windows PowerShell
mkdir -Force out
docker run --rm --network none -v "${PWD}/out:/workspace/out" fabric-nest train/set_000000.json out/set_000000.json --time-limit 30

# Chạy benchmark shard 1/4 bằng Python có sẵn trong container
docker run --rm --network none -v "${PWD}/out:/workspace/out" --entrypoint python3 fabric-nest tools/benchmark.py --input-dir train --out-dir out --shard 1/4 --time-limit 30 --csv out/shard1.csv
```

> Lưu ý khi đem Docker image sang máy khác: mặc định `Dockerfile` biên dịch với `-C target-cpu=native` để đạt tốc độ cao nhất trên máy đang build. Nếu muốn build 1 image duy nhất đem sang nhiều máy x86_64 khác nhau, build bằng:
> `docker build --build-arg RUSTFLAGS="-C target-cpu=x86-64-v3" -t fabric-nest .`

---

## Cách 2: Cài đặt và chạy Native trên Windows (khuyến nghị khi thi chính thức)

Đội thống nhất sử dụng toolchain **`stable-x86_64-pc-windows-gnu`** trên cả 4 máy Windows và biên dịch bản thi chính thức trực tiếp trên máy chủ đạo **Intel Core i7-13650HX (20 luồng)**.

### 2.1 Cài đặt môi trường lần đầu

```powershell
winget install Rustlang.Rustup
$env:PATH += ";$env:USERPROFILE\.cargo\bin"
rustup default stable-x86_64-pc-windows-gnu
rustc --version
cargo --version
```

*(Tệp `fabric-nest.exe` sau khi build chỉ liên kết tới DLL hệ thống của Windows như `KERNEL32.dll`, `ntdll.dll`, `api-ms-win-crt-*`, không cần cài thêm runtime bên ngoài).*

### 2.2 Kiểm thử và biên dịch bản Release

```powershell
cd fabric-nest

# Chạy toàn bộ 110+ bài kiểm thử (unit test, CLI test, finals_constraints, degenerate_fuzz) ở chế độ release
# Chuẩn cổng nghiệm thu dùng --test-threads=2 để tránh tranh CPU trên các bài kiểm thử giới hạn thời gian ngắn
cargo test --release --locked -- --test-threads=2

# Chạy bài kiểm thử golden đối chiếu trùng bit với dải tinh thể V9
cargo test --release --offline --lib -- --ignored classic_variants_match_v9_golden

# Biên dịch file thực thi tại fabric-nest\target\release\fabric-nest.exe
cargo build --release --offline
```

> Quan trọng: Do `fabric-nest/.cargo/config.toml` bật `-C target-cpu=native`, **máy nào tự chạy `cargo build --release` trên máy đó** (không copy file `.exe` build trên máy AMD Ryzen sang máy Intel i7 để tránh lệch tập lệnh CPU).

### 2.3 Các lệnh CLI thường dùng

```powershell
# Xem hướng dẫn tham số
.\fabric-nest\target\release\fabric-nest.exe --help

# 1. Chạy giải 1 file đơn lẻ (mặc định --time-limit 105 giây, dùng toàn bộ luồng CPU)
.\fabric-nest\target\release\fabric-nest.exe train\set_000000.json out\set_000000.json --time-limit 105 --threads 20 --seed 42

# 2. Chạy giải tuần tự toàn bộ 1 thư mục (mỗi file chạy trong tiến trình con riêng, nhận trọn số luồng và time-limit, cô lập panic và giải phóng RAM giữa các file)
.\fabric-nest\target\release\fabric-nest.exe --dir train out_all --time-limit 105 --threads 20

# 3. Chế độ chỉ kiểm tra tính hợp lệ và tính WA (--verify-only) cho 1 file hoặc cả thư mục
.\fabric-nest\target\release\fabric-nest.exe --verify-only train\set_000000.json out\set_000000.json
.\fabric-nest\target\release\fabric-nest.exe --verify-only --dir train out_all

# 4. Chạy danh sách các set chỉ định trên PowerShell (ví dụ set 0, 12, 48, 52)
mkdir -Force out_custom
@(0, 12, 48, 52) | ForEach-Object {
    $name = ("set_{0:D6}.json" -f $_)
    .\fabric-nest\target\release\fabric-nest.exe "train\$name" "out_custom\$name" --time-limit 30 --seed 42
    .\fabric-nest\target\release\fabric-nest.exe --verify-only "train\$name" "out_custom\$name"
}
```

### 2.4 Công cụ Python hỗ trợ phát triển (SVG & Benchmark 4 máy)

Chỉ dùng thư viện chuẩn của Python 3.10+, không cần `pip install`:

```powershell
# Sinh lại 52 bộ kiểm thử cực biên trong stress_tests/
python tools\gen_stress_tests.py

# Xuất sơ đồ cắt ra file ảnh SVG (mở bằng trình duyệt bất kỳ để soi bố cục và khe cắt)
python tools\render_svg.py train\set_000000.json out\set_000000.json out\set_000000.svg

# Chạy benchmark phân tán trên 4 máy của đội (mỗi máy nhận đúng 250/1000 file):
# - Máy 1: --shard 1/4
# - Máy 2: --shard 2/4
# - Máy 3 (i7 chủ đạo): --shard 3/4
# - Máy 4: --shard 4/4
python tools\benchmark.py --input-dir train --out-dir out_shard1 --shard 1/4 --time-limit 30 --csv shard1.csv
```

### 2.5 Kiểm thử thống kê và đọc tiêu đề nguồn gốc báo cáo

Do Tầng 2 chạy đa luồng phụ thuộc thời gian thực, kết quả `n` cuối giữa hai lần chạy đơn lẻ có độ nhiễu tự nhiên. Khi đo đánh giá thay đổi trên máy thi, chạy lặp tối thiểu 3 lần trên tập phân tầng `strat120` và dùng bộ công cụ thống kê:

```powershell
# 1. Chọn tập con phân tầng 120 bài và chạy lặp 3 lần kèm ghi log FABRIC_NEST_TRACE
python tools\floor_report.py --select strat120 --out-dir bench\in_strat120
$env:FABRIC_NEST_TRACE = "1"
1..3 | ForEach-Object {
    python tools\benchmark.py --input-dir bench\in_strat120 --out-dir "bench\run$_" --time-limit 105 --seed 42 --csv "bench\strat120_r$_.csv"
}

# 2. Xuất báo cáo tổng hợp: dòng Provenance đầu báo cáo ghi rõ nhánh/phiên bản, mã commit, tên máy, số luồng, số lần chạy và time_limit
python tools\floor_report.py --report --csv-glob "bench\strat120_r1.csv" --label v13.6.1 --runs 3 --time-limit 105 --summary-out bench\summary.md

# 3. Trích xuất n_stage1, stage thắng, time-to-best và phân tích đường cong dừng sớm
python tools\trace_digest.py --trace-glob "bench\run1\*.trace.log" --out-csv bench\trace_digest.csv
python tools\time_policy_report.py --digest-csv bench\trace_digest.csv --time-limit 105 --markdown bench\time_policy.md

# 4. So sánh thống kê trước/sau bằng trung vị, biên nhiễu B = max(B_pair, B_var, B_boot) và kiểm định dấu
python tools\stat_gate.py --before-glob "bench\v13_2_baseline\strat120_r*.csv" --after-glob "bench\strat120_r*.csv" --markdown bench\stat_gate.md
```

---

## Cách 3: Chạy trên GitHub Actions (miễn phí, không tốn CPU máy cá nhân)

Workflow [.github/workflows/ci_and_benchmark.yml](.github/workflows/ci_and_benchmark.yml) (`Cloud CI & 1000-Test Matrix Benchmark`) chạy hoàn toàn trên máy chủ GitHub (miễn phí không giới hạn trên repo public), tự cài Rust, biên dịch release, kiểm chứng 100% và xuất sẵn JSON cùng ảnh SVG.

### 3.1 Tự động kiểm thử nhanh khi `push`

Mỗi khi push thay đổi trong `fabric-nest/`, `tools/` hoặc file workflow lên nhánh `develop` hoặc `feat/**`, job `quick-verify` tự động chạy:
- Toàn bộ 110+ bài kiểm thử (`cargo test --release --locked -- --test-threads=2`) và biên dịch bản release.
- Kiểm chứng 52 bộ `stress_tests/` (`--time-limit 3`).
- Chạy 25 bộ đối chứng `train/` ở mốc 30 giây và in bảng so sánh ngay trong trang **Summary** của lần chạy.

### 3.2 Chạy đủ 1.000 test chia 20 shard song song (qua giao diện web GitHub)

1. Mở repo trên GitHub, chọn tab **Actions**.
2. Ở cột trái, chọn workflow **Cloud CI & 1000-Test Matrix Benchmark**.
3. Bấm nút **Run workflow** ở góc phải:
   - **Use workflow from:** chọn nhánh `develop` (hoặc nhánh tính năng cần đo).
   - **Run all 1,000 train/ tests across 20 parallel cloud runners (`run_full_1000`):** tích chọn (`true`).
   - **Per-test time limit in seconds (`time_limit`):** nhập `30` để quét nhanh (~20 phút) hoặc `105` để chạy đúng mốc thi (~1 giờ 11 phút).
4. Bấm **Run workflow**. Hệ thống sẽ chạy song song 20 máy (`Shard 1/20` đến `Shard 20/20`, mỗi máy 50 test), sau đó job `Aggregate All 1,000 Tests & Zip Outputs` tự gộp kết quả.
5. Khi chạy xong, kéo xuống mục **Artifacts** ở cuối trang lần chạy và tải gói **`results_1000`** (lưu giữ 14 ngày; chứa `results_1000.zip` gồm 1.000 file JSON trong `json/`, 1.000 ảnh SVG trong `images/` và bảng tổng kết `summary.md`).

### 3.3 Kích hoạt và tải kết quả nhanh bằng GitHub CLI (`gh`)

Nếu máy đã cài và đăng nhập `gh`, có thể chạy trực tiếp từ terminal:

```bash
# Kích hoạt chạy 1.000 test ở mốc 105 giây trên nhánh develop
gh workflow run ci_and_benchmark.yml --ref develop -f run_full_1000=true -f time_limit=105

# Theo dõi tiến độ các lần chạy gần nhất
gh run list --workflow=ci_and_benchmark.yml --limit 5

# Tải artifact results_1000 sau khi hoàn tất (thay <RUN_ID> bằng mã lần chạy)
gh run download <RUN_ID> -n results_1000 -D output_web/latest
```

---

## Kiến trúc thuật toán và kết quả thực nghiệm V1 -> V7

### Các thành phần cốt lõi
1. **Cận trên toán học an toàn cho đa giác lõm ($n_{\max}^{\text{strict}}$):** 71,9% mảnh rập trong `train/` là đa giác lõm với cạnh cong ngắn tới `0.056 mm`. Thay vì dùng công thức Steiner toàn chu vi (dễ tính thừa diện tích ở khe lõm gây cắt mất nghiệm hợp lệ), `offset.rs` tính cận dưới diện tích mở rộng Minkowski bán kính $r = (1 - \varepsilon)/2 = 0{,}4999995\text{ mm}$ qua các cạnh thuộc bao lồi $\text{Conv}(P)$, đảm bảo dừng ngay khi chạm tối ưu lý thuyết mà không bao giờ cắt nhầm nghiệm.
2. **Lõi phát hiện va chạm 4 cấp + chuỗi biên chia 8 khúc:**
   - Cấp 1: `UniformGrid` cập nhật tăng dần $O(1)$ không cấp phát heap.
   - Cấp 2: Hệ đường tròn nội tiếp cực đại (`Medial-Axis Poles`) lưu dạng mảng phẳng SoA.
   - Cấp 3: Đa giác bao ngoài rút gọn $\le 24$ đỉnh (biên an toàn $\ge 0{,}5005\text{ mm}$) cho mảnh $> 28$ đỉnh.
   - Cấp 4: Đo khoảng cách Euclid `f64` chính xác có cắt tỉa theo 8 khúc cạnh liên tiếp (`[Aabb; 8]`), loại bỏ ~95% cặp đoạn thẳng thừa trên rập 50–96 đỉnh.
3. **Solver lai 2 tầng đa luồng không khóa:**
   - **Tầng 1 (0,5–4 giây):** chạy song song `Periodic Interlocking Strip Tiling` (Tầng 1A, khối $k = 6..1$ bộ) cùng `Lattice Band Nesting` (Tầng 1C, gom cùng loại mảnh vào dải mạng tinh thể kép xoay `180°` kèm mặt nạ vị trí và nhét mảnh kệ đỉnh), kết hợp `Global Multi-Set Constructive` (Tầng 1B, quét lưới bitset `[u64; 4]` độ mịn `6 mm`, bắt tiếp xúc `Flush-Y` và trượt trọng lực 3 trục).
   - **Tầng 2 (tới mốc dừng mềm 105 giây):** hàm phạt trơn kết hợp độ sâu Poles và SAT tam giác tại chỗ khi `d == 0` + trọng số động GLS thưa. Trước mỗi mức $n$, bố cục $n-1$ được trượt dồn trái vi xoay (`Left-Gravity Compaction`), các worker bất đồng bộ chạy song song qua `SmartInSheet`, `StripShrink`, `LatticeSeed` (khởi tạo dải mạng tinh thể mở rộng `0.0` chồng lấn để ép về `6000 mm`), `PeriodicBlock`, `Compress` và `2-Phase Coordinate Descent` + Simplex xuống độ mịn `0.04 mm, 0.018°`.

### Kết quả đo đối chứng trên máy Ryzen 5 (12 luồng)

- **Trên toàn bộ 52 bộ `stress_tests/` (`--time-limit 2.5`):**
  - Hợp lệ: **52/52 (100%)**.
  - Bản V1 đạt `total_n = 1.270` (`total_WA = 187,75 triệu mm²`) -> **Bản V2 đạt `total_n = 1.380` (+110 bộ)**, giảm tổng vải thừa xuống `154,47 triệu mm²` (**tiết kiệm 33,28 triệu mm²**, giảm ~18% vải thừa).
- **Trên 17 file đối chứng đầu tiên của Shard 1 (`set_000000..set_000064` bước 4, `--time-limit 30`):**
  - Hợp lệ: **17/17 (100%)**.
  - Tăng số bộ trên **15/17 file** (0 file giảm): tổng số bộ tăng từ **`207` lên `226` bộ (+19 bộ)**, hiệu suất vải trung bình tăng từ **`60,99%` lên `67,15%`** (nhiều file vượt `70%–72,86%`), giảm **`9,55 triệu mm²`** vải thừa chỉ trên 17 file.

### Bản V3 trên nhánh `develop` (đo trên Ryzen 5, cùng máy, cùng lúc với bản V2)

Hai thay đổi:
- Hàm phạt và kiểm tra va chạm chỉ tính khoảng cách chính xác tới ngưỡng `1.0005 mm` (`polygon_polygon_dist_chunked_upto`). Kết quả vẫn chính xác khi `d < 1.0005`, nhưng bỏ qua được các cặp đoạn thẳng ở xa. Stage 2 đạt 250k–620k lần đánh giá/giây.
- Worker nén (`WorkerKind::Compress`): nếu một mức `n+1` chưa giải xong sau 1 giây, 1–2 luồng chuyển sang rút ngắn bố cục `n` theo kiểu Sparrow. Các worker khác khi khởi động lại sẽ lấy bố cục ngắn nhất đã qua kiểm tra.

### Bản V4: Hoàn thiện toàn bộ lộ trình tối ưu và chốt an toàn thi đấu

Các nâng cấp chính:
- Tầng 1 ([tiling.rs](fabric-nest/src/solver/tiling.rs), [constructive.rs](fabric-nest/src/solver/constructive.rs), [pair.rs](fabric-nest/src/solver/pair.rs), [offset.rs](fabric-nest/src/geom/offset.rs)): sửa lỗi hụt 1 ULP dấu phẩy động ở biên xuất phát `x0 = 0`, sửa bước nhảy né vật cản sang `max`, tìm kiếm cục bộ tối ưu bước lặp `pitch` với ngân sách chia đều theo từng khối `k`, ghép mảnh nhỏ vào hốc lõm `Conv(A) \ A`, xếp hạng ứng viên theo `(n, -used_max_x)` và tinh chỉnh golden-section cho góc đường chéo hẹp `< 0.25°`.
- Tầng 2 ([loss.rs](fabric-nest/src/solver/loss.rs), [sparrow.rs](fabric-nest/src/solver/sparrow.rs)): bổ sung cắt nhánh sớm `eval_piece_at_bounded` / `eval_piece_raw_bounded`, SAT tam giác chính xác đối xứng theo vùng giao AABB (bỏ `step_by`), gỡ toàn bộ placeholder chưa đặt khỏi `SpatialIndex` trước khi chèn bộ mới hoặc `ruin_and_recreate_hotspot`, thêm lượt dồn trái vi xoay, trượt tiếp tuyến theo cạnh bao lồi, lật `180°` khi hoán đổi mảnh, dừng sớm thích ứng có bảo vệ worker `StripShrink`, và kiểm tra `deadline` cứng dưới 120 giây bên trong mọi vòng lặp nặng.

### Bản V5: Đột phá xếp dải mạng tinh thể theo loại mảnh (`Lattice Band Nesting`)

Thay vì ép các mảnh khác hình dạng trong cùng một bộ nằm cạnh nhau, V5 tận dụng đúng quy định của đề (`set_id` là nhãn bộ, không bắt buộc gần nhau về vị trí) để gom toàn bộ bản sao của cùng loại mảnh thành dải mạng tinh thể kép xoay `180°` (phép xoay cứng, không lật), rồi gán `set_id` đủ bộ ở bước xuất kết quả:
- [lattice.rs](fabric-nest/src/solver/lattice.rs): tìm top-6 ô cơ sở `LatticeCell` cho từng loại mảnh chính (kết hợp cụm gạch biên phẳng và cụm lồng thung lũng `[p0 - ux0, p0, p0 + ux0]`, chứng minh khoảng cách `>= 1,001 mm` bằng cửa sổ Cramer), đổ mảnh theo mặt nạ vị trí tự lấp kệ đỉnh của dải trước, tách trượt dồn trái giữa phần kệ đỉnh và thân dải chính, bổ sung biến thể thả mảnh lớn `quantity = 1` vào kệ đỉnh và nhét mảnh phụ theo con trỏ `x` đơn điệu.
- [mod.rs](fabric-nest/src/solver/mod.rs) và [sparrow.rs](fabric-nest/src/solver/sparrow.rs): chạy Stage 1C song song với Stage 1A qua `rayon::join` (tìm `n` bằng nội suy dây cung) và bổ sung `WorkerKind::LatticeSeed` khởi tạo bố cục dải mở rộng `0.0` chồng lấn trên `[0, 1.20 * L]` cho cơ chế `StripShrink` của Tầng 2.

| Bộ đo | V2 | V3 | V4 | V5 (Lattice Band) |
| :--- | :--- | :--- | :--- | :--- |
| 52 `stress_tests/`, `--time-limit 2.5` | 52/52 hợp lệ, `total_n = 1.376` (`1.380`) | 52/52 hợp lệ, `total_n = 1.388` | 52/52 hợp lệ, `total_n = 1.453` (`total_WA = 148,34M mm²`) | 52/52 hợp lệ, `total_n = 1.645` (`total_WA = 115,31M mm²`) |
| 8 file `ab_in/` (`train/`), `--time-limit 30` | 8/8 hợp lệ, `total_n = 135..136` | 8/8 hợp lệ, `total_n = 141` | 8/8 hợp lệ, `total_n = 145` (`avg_util = 71,03%`) | 8/8 hợp lệ, `total_n = 165` (`avg_util = 80,10%`, `total_WA = 14,33M mm²`) |

Chi tiết 8 file `ab_in/` ở bản V5 (`--time-limit 30`, `--seed 42`): `set_000000` đạt `32` (`89,22%`), `set_000004` đạt `14` (`80,79%`), `set_000012` đạt `23` (`79,01%`), `set_000020` đạt `34` (`80,01%`), `set_000028` đạt `18` (`78,57%`), `set_000036` đạt `23` (`79,60%`), `set_000048` đạt `7` (`68,57%`), `set_000052` đạt `14` (`85,00%`). Tăng 20 bộ và giảm `31,3%` tổng diện tích vải thừa so với V4 (0 file giảm).

### Bản V6 và V7: Vượt mốc 80% trên toàn tập 1.000 test (`train/`) và chạy 100% Cloud CI

Từ phân tích trực quan trên 1.000 test bản V6 (chạy Kaggle 105 giây/test, đạt `17.927` bộ và `77,19%`), bản V7 triển khai loạt nâng cấp trực tiếp trên toàn bộ đường ống xếp dải mạng tinh thể:
- Tách riêng pha tính ô cơ sở `Stage 1C` không tranh chấp luồng trước `Stage 1A` trong [mod.rs](fabric-nest/src/solver/mod.rs), kéo tỷ lệ rơi về dải lặp chu kỳ yếu (`periodic_set_strip`) từ `153` test xuống còn `6` test.
- Nâng cấp [lattice.rs](fabric-nest/src/solver/lattice.rs): ưu tiên lưới không trượt ngang (zero-shear-first), tính mật độ thực có trừ phần thò biên và biên hữu hạn, khóa góc bậc hàng (`row_cliff`), giữ bắt buộc ô trực giao 90° trong top-8, mở rộng nhận diện cung tròn cong, tách 2 làn ngang (`dual_lane`) bằng mật độ diện tích đặc 2D thực tế, trượt khít đường nối theo từng hàng, đảo đáy/nóc biên và xoay 90° ở đuôi băng với 20 biến thể (giữ nguyên biến thể `0..11` tương thích đơn điệu V6).
- Nâng cấp [constructive.rs](fabric-nest/src/solver/constructive.rs) và [sparrow.rs](fabric-nest/src/solver/sparrow.rs): ưu tiên xếp lồng cung tròn nối tiếp, sửa nhanh các ứng viên `lattice_seeds` sát biên (`L + 36 mm`), phân chia thời gian nén `Compress` trên máy 4–5 vCPU và thử biến hình hàng tinh thể kết hợp đuôi băng.
- Chuyển toàn bộ kiểm thử và benchmark 1.000 test lên GitHub Actions miễn phí ([ci_and_benchmark.yml](.github/workflows/ci_and_benchmark.yml)): chạy song song 20 shard (50 test/shard, hoàn tất 1.000 test ở mốc 105 giây trong khoảng 1 giờ 11 phút, không tốn CPU máy cá nhân), tự động verify 100% và đóng gói JSON + SVG thành artifact tải về.

| Bộ đo (105 giây/test, `seed = 42`) | Bản V6 (Kaggle) | Bản V7 (GitHub Actions 20 shard) | Chênh lệch |
| :--- | ---: | ---: | ---: |
| 52 `stress_tests/` (`--time-limit 2.5`) | 52/52 hợp lệ (`1.645` bộ) | 52/52 hợp lệ (`1.648` bộ) | +3 bộ |
| 1.000 file `train/` hợp lệ (`--verify-only`) | 1.000 / 1.000 (100%) | 1.000 / 1.000 (100%) | 0 |
| Tổng số bộ (`total_n`) trên 1.000 test | 17.927 bộ | 18.638 bộ | +711 bộ |
| Hiệu suất dùng vải trung bình / trung vị / P90 | 77,19% / 77,45% / 81,52% | 80,10% / 80,15% / 84,62% | +2,91% / +2,70% / +3,10% |
| Hiệu suất cao nhất | 88,52% | 89,47% (`set_000707`, 36 bộ) | +0,95% |
| Tổng diện tích vải thừa (`total_WA`) | 2.053,10 m² | 1.790,57 m² | -262,53 m² (-12,8%) |
| Số test đạt `>= 80%` / `>= 85%` | 223 / 14 | 517 / 80 | +294 / +66 |
| Thắng / Hòa / Thua số bộ so với V6 | gốc | 549 / 432 / 19 | ròng +530 test |

Bật `FABRIC_NEST_TRACE=1` để in ra stderr số bộ và `used_max_x` của Stage 1C / Stage 1, thời gian giải từng mức `n`, số lần đánh giá/giây và chiều dài bố cục trước/sau khi nén.

---

## Hướng phát triển tiếp theo (Lộ trình V8 và Vòng Chung kết)

### 1. Lộ trình V8 từ phân tích 19,90% vải thừa còn lại của V7
Xem báo cáo giải phẫu chi tiết kèm đầy đủ biểu đồ và ảnh soi trực tiếp tại [docs/v7_waste_report_1000.md](docs/v7_waste_report_1000.md). Giải phẫu hình học và ảnh layout trên 1.000 test V7 cho thấy 19,90% vải thừa gồm 1,28% khe dao cắt 1 mm bắt buộc (không thể giảm), 11,52% khe khí giữa các hàng chi tiết eo thắt, 3,23% hốc liên thông lớn (`>= 35.000 mm²`), 2,02% đuôi phải trống và 1,85% hao hụt mép biên (riêng dải nóc `y = 1400..1500` tụt còn 67,2% so với 83,4% ở giữa). Năm hạng mục ưu tiên cho V8 (mục tiêu đẩy trung bình lên 83% đến 85,5%):
- Chèn mảnh nhỏ đồng bộ vào hốc bầu dục giữa hai hàng mảnh eo thắt ngay trong ô mạng cơ sở (co-tiling đa loại).
- Chế độ đóng siêu khối hỗn hợp cho nhóm ít bộ, nhiều loại (`97` test `n <= 9, >= 12` loại đang có trung bình 75,54% và chiếm trọn toàn bộ 8 test dưới 70%).
- Xếp gói 1 bộ hỗn hợp (mọi loại xoay tự do) vào khung chữ nhật đuôi phải trống cho 44 test đang dư `>= 1,0x` diện tích 1 bộ (217 test dư `>= 0,7x`).
- Ràng buộc khớp độ dốc giữa hai băng kề nhau để xóa các khe chữ V rộng 300 đến 400 mm và trừ sẵn hành lang nóc liên tục để rải các mảnh dải hẹp.
- Giữ song song một nhánh ứng viên thuần trực giao (`0°/90°`, không nghiêng) để loại bỏ triệt để 19 test V7 thua V6.
- Đo thực tế ở mốc `--time-limit 105` trên máy Intel Core i7-13650HX (20 luồng) và đối chiếu chéo kết quả lên cổng checker trực tuyến `https://it-hackathon-2026.vercel.app/`.

### 2. Sẵn sàng mở rộng nhanh cho Vòng Chung kết
Mã nguồn đã tách sẵn hợp đồng `Constraints` trong [model.rs](file:///e:/Hackathon/fabric-nest/src/model.rs) và hướng dẫn chi tiết từng bước sửa trong 10–20 phút tại [ARCHITECTURE.md](file:///e:/Hackathon/fabric-nest/ARCHITECTURE.md) cho các kịch bản phổ biến ở Vòng Chung kết:
- **Vùng khuyết tật / lỗi trên tấm vải:** chỉ cần đọc tọa độ vùng lỗi từ JSON nạp vào `Constraints::defect_zones` (đã nối sẵn kiểm tra ở cả Tầng 1, hàm phạt Tầng 2 và `verifier.rs`).
- **Canh sợi dọc vải (grainline) hoặc giới hạn tập góc xoay cho phép:** chuyển `RotationPolicy::Continuous` sang `RotationPolicy::AllowedAnglesRad(...)`.
- **Cho phép lật mặt mảnh rập (mirror/flip):** bật `Constraints::allow_flip` để sinh thêm mẫu đối xứng gương và mở rộng hàm khớp `fit_rigid_polygon`.
- **Đa cỡ sản phẩm (S/M/L) có trọng số hoặc tối thiểu hóa chiều dài vải cắt `L_used`:** tận dụng trực tiếp cơ chế thu hẹp `LayoutState::active_length` đã có sẵn trong nhánh `Strip-Shrink` của `sparrow.rs`.

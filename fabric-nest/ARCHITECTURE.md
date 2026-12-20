# Kiến trúc mở rộng Vòng Chung kết: `fabric-nest`

Tài liệu này tóm tắt cấu trúc thư viện `fabric-nest` (bản v13.6) và trạng thái thực tế của các điểm mở rộng dành cho đề thi Vòng Chung kết IT Hackathon 2026.

## 1. Sơ đồ phân tầng

```text
src/
├── lib.rs                      # Thư viện gốc (bật cảnh báo clippy::unwrap_used cho solver)
├── main.rs                     # CLI (<in> <out> | --dir, --time-limit, --threads, --verify-only, --seed, --early-stop)
├── model.rs                    # Problem, PieceSpec, Shape, Placement, Solution, Constraints, ObjectiveMode
├── io.rs                       # Đọc/ghi JSON (kiểm tra đầu vào, đọc objective, ghi nguyên tử qua .tmp + rename)
├── spatial.rs                  # UniformGrid cập nhật tăng dần O(1) + lưới mật độ 50x50 mm
├── verifier.rs                 # Exact Vector Verifier độc lập (khớp Procrustes trung bình đỉnh gốc, 0 vi phạm)
├── cde/
│   ├── mod.rs                  # Hằng số Fast-CDE, cde_float_pad_for_sheet co giãn theo max(L, W), trace_enabled
│   ├── layout.rs               # CompiledProblem, CdeLayout (SoA f32 + kiểm chứng khoảng cách chính xác f64)
│   ├── quadtree.rs             # HazardQuadtree truy vấn lân cận phân cấp
│   ├── rot_bank.rs             # Ngân hàng góc xoay tiền biên dịch + tiếp xúc cặp mảnh chính xác
│   └── surrogate.rs            # ConcaveSurrogate (phủ bao lồi ngoài <= 6 phần cho mảnh lõm)
├── geom/
│   ├── mod.rs                  # Vec2, Aabb, RigidTransform, làm tròn 10 chữ số, cmp_f64_asc/desc an toàn NaN
│   ├── distance.rs             # Khoảng cách Euclid f64 chính xác + cắt tỉa theo 8 khúc cạnh
│   ├── decompose.rs            # Tam giác hóa Ear Clipping + phân rã phần lồi bao ngoài + SAT tam giác
│   ├── nfp.rs                  # IFP, NFP bao ngoài vát góc và tiếp xúc quỹ đạo 2D có bộ nhớ đệm
│   ├── offset.rs               # Bao lồi, cận trên n_max_strict (Minkowski + cận 1D hình tròn khít chiều rộng), bao ngoài <= 24 đỉnh
│   └── poles.rs                # Đường tròn nội tiếp cực đại (Medial-Axis Poles) dạng SoA
└── solver/
    ├── mod.rs                  # PreparedProblem (s1_gap, s2_gap, ScaleProfile), Stage 0 khít biên, select_final, snapshot epoch
    ├── profile.rs              # SetProfile, phân loại SetGroup theo mật độ tương đối ScaleProfile::area_ratio
    ├── router.rs               # Đầu dò Fast-CDE sớm, đường nhanh lục giác/kim chéo, bộ chọn nhánh bandit đa worker
    ├── pair.rs                 # Góc xoay ứng viên, cặp tự ăn khớp 180°, pocket mate và macro-cluster
    ├── tiling.rs               # Tầng 1A: Periodic Interlocking Strip Tiling
    ├── super_tile.rs           # Tầng 1A-PRO: Toroidal Periodic Tiling & Super-Column Set-Cover
    ├── constructive.rs         # Tầng 1B: Global Multi-Set Constructive + chèn thêm bộ ở đuôi phải và hốc lớn
    ├── lattice.rs              # Tầng 1C: Lattice Band Nesting + dải thuần trực giao an toàn (1C-ORTH) + golden V9 (chỉ phủ pack_lattice_for_n)
    ├── strip_pack.rs           # Tầng 1E: Continuous Skyline Bottom-Left-Fill & Bidirectional Jostle
    ├── strip_pack_v9.rs        # Bản đối chiếu V9 phục vụ sinh hạt giống jostle ở Tầng 2
    ├── nfp_blf.rs              # IFP + NFP Bottom-Left-Fill đa thứ tự trên lõi Fast-CDE
    ├── hetero_beam.rs          # Tìm kiếm chùm NFP đa loại mảnh
    ├── cylinder.rs             # Xếp tuần hoàn trên mặt trụ X (khối k = 1..4 bộ) rồi trải phẳng
    ├── excavate.rs             # Đào rỗng đường nối băng và đuôi phải để nhét thêm bộ
    ├── compaction.rs           # Nén đồng thời theo trục tách, nới mô-men mảnh khóa vòm và LNS cụm NFP
    ├── qp_compact.rs           # Nén tuyến tính hóa 3 bậc tự do (x, y, theta) bằng Dual-QP
    ├── loss.rs                 # Hàm phạt trơn (Poles + SAT tam giác) + trọng số GLS thưa
    ├── sparrow.rs              # Tầng 2 chính: StripShrink, LatticeSeed, JostleLns, Compress, Coordinate Descent
    └── sparrow_ng.rs           # Tầng 2 trên lõi Fast-CDE + chế độ nén chiều dài cố định n (MinStripLength)
```

## 2. Trạng thái hỗ trợ các ràng buộc Vòng Chung kết

| Ràng buộc / chế độ | Trạng thái trong v13.6 | Vị trí mã nguồn & lưu ý khi đề chính thức công bố |
|---|---|---|
| Vùng lỗi trên tấm vải (`defect_zones`) | Hỗ trợ đầy đủ (đọc JSON, từ chối vùng `< 3` đỉnh hoặc tọa độ không hữu hạn, né lỗi ở cả Tầng 1, Tầng 2, Fast-CDE và `verifier`) | `io.rs` (`read_problem_str`), `solver::instance_inside_sheet`, `loss::sheet_boundary_loss`, `cde::CompiledProblem`, `verifier.rs` |
| Khe dao cắt tùy biến (`gap`) | Hỗ trợ đầy đủ trên toàn bộ pipeline Tầng 1 + Tầng 2 (`s1_gap = gap + 0.001`, `s2_gap = gap + 0.0005`, bỏ nhánh rút gọn cho `gap != 1`) | `io.rs`, `PreparedProblem` (`solver/mod.rs`), `geom/offset.rs` (`strict_upper_bound_n`); sinh bộ kiểm thử bằng `tools/gen_gap_variants.py` |
| Kích thước tấm `L x W` bất kỳ | Hỗ trợ đầy đủ: ngưỡng số mảnh/số bộ chuẩn hóa theo `ScaleProfile::area_ratio`, biên lượng tử `f32` tự tăng theo `max(L, W)` | `ScaleProfile` (`solver/mod.rs`), `SetProfile::classify_group` (`solver/profile.rs`), `cde::cde_float_pad_for_sheet` |
| Giới hạn góc xoay / canh sợi (`allowed_angles_deg`) | Toàn cục chạy toàn bộ pipeline chính; theo từng mảnh (`pieces[i].allowed_angles_deg`) chạy qua nhánh `Fast-CDE + Sparrow-NG` | `io.rs`, `Constraints::effective_rotation_for` (`model.rs`), `custom_finals_geom` (`solver/mod.rs`); mở rộng grainline từng mảnh lên toàn bộ Stage 1 thuộc lộ trình v13.4 |
| Mục tiêu tối ưu (`objective`) | Đã đọc từ JSON (`max_complete_sets`, `min_strip_length` kèm `fixed_n`, `max_weighted_bundles` kèm `set_weights`) | Cấu trúc JSON tạm cô lập tại `RawObjective` trong `io.rs`. `min_strip_length` đã hoạt động qua `sparrow_ng::minimize_strip_length_for_fixed_n`; ở `max_weighted_bundles` hiện trọng số `set_weights` mới lưu hợp đồng và chưa dùng để đổi tỷ lệ bộ (solver vẫn tối đa số bộ hoàn chỉnh đồng nhất) |
| Lật mặt mảnh rập (`allow_flip`) | Đã đọc từ JSON và hỗ trợ kiểm tra phản xạ gương trong `verifier.rs`; solver hiện **chưa** sinh biến thể lật mặt | `verifier::fit_rigid_polygon`; nếu đề bật `allow_flip = true`, bổ sung mẫu phản xạ `(-x, y)` đảo chiều đỉnh vào `PreparedPiece` |

## 3. Quy tắc an toàn bắt buộc khi sửa đổi

1. **Mọi đường thoát đều đi qua `select_final` và đối chiếu snapshot:** Không trả nghiệm chưa qua `verify_solution`. Ở cuối lượt giải, `select_final` đối chiếu nghiệm Tầng 2, nghiệm Tầng 1 và snapshot cùng epoch để không bao giờ trả nghiệm rỗng khi đã có nghiệm hợp lệ `n > 0`.
2. **Ghi file nguyên tử, ngân sách hậu xử lý và cô lập tiến trình `--dir`:** `io::write_solution` ghi qua `<out>.tmp` rồi `fs::rename` (kèm nhánh ghi trực tiếp dự phòng); ngân sách thời gian nội bộ tính cả dự phòng cho bước kiểm chứng cuối và ghi JSON trên bài toán vi mảnh lớn. Bản release giữ `panic = "abort"`, còn chế độ giải `--dir` chạy mỗi file trong một tiến trình con riêng để cô lập hoàn toàn panic và giải phóng 100% RAM sau từng file (`--verify-only --dir` vẫn chạy trong cùng tiến trình).
3. **Phạm vi kiểm thử hồi quy và biên dịch ngoại tuyến trên máy thi i7-13650HX:** Golden `classic_variants_match_v9_golden` chỉ phủ `pack_lattice_for_n` (Tầng 1C), nên mọi thay đổi ở Tầng 2, `select_final` hoặc CLI bắt buộc phải kiểm chứng qua A/B và `stat_gate` (chuẩn unit test dùng `cargo test --release --locked -- --test-threads=2`). `.cargo/config.toml` bật `-C target-cpu=native`, nên luôn chạy `cargo build --release --offline` trực tiếp trên máy thi; không thêm crate mạng và không phân nhánh theo tên file test.

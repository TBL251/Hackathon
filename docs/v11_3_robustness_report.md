# V11.3 Robustness: báo cáo trước/sau (CI, 4 vCPU, seed 42, 105 s)

- Trước: commit `6d087ab` (V11.2 + công cụ đo). Run: full `49195313059`, holdout `49195317348`, stress `49195320983`, adversarial `49195324529`.
- Sau: commit `be6e989` (watchdog anytime, panic snapshot, giới hạn bộ nhớ lattice). Run: full `49202157081`, holdout `49202153801`, stress `49202150143`, adversarial `49202146649`.
- Bảng đầy đủ từng test (1.222 dòng): `docs/v11_3_per_test_before_after.csv`.
- Mọi job CI của bản sau đều xanh: compliance gate, 52 unit test, test vàng `classic_variants_match_v9_golden`, cổng không hồi quy (full, holdout, adversarial). Bản trước **fail** cổng adversarial vì quá 120 s.

## Tổng hợp

| Tập | Hợp lệ trước | Hợp lệ sau | n trước | n sau | W/T/L | Max time trước | Max time sau | Max RAM trước | Max RAM sau |
|---|---:|---:|---:|---:|---|---:|---:|---:|---:|
| train (1.000) | 1000 | 1000 | 18.739 | 18.736 | 12/971/17 | 105,21 s | 105,23 s | 72 MB | 80 MB |
| holdout (150) | 150 | 150 | 2.116 | 2.118 | 3/146/1 | 105,23 s | 105,33 s | 68 MB | 66 MB |
| stress (52) | 52 | 52 | 1.668 | 1.667 | 1/49/2 | 105,10 s | 105,04 s | 135 MB | 132 MB |
| adversarial (20) | 20 | 20 | 88.235 | 1.034.084 | 3/12/5 | **123,49 s** | **105,28 s** | **8.757 MB** | **2.112 MB** |

Mức nhiễu: hai lần chạy cùng mã V11.2 trên CI (run `49174938774` và `49195313059`) cho `17/965/18`, Δn = −1. Thay đổi trên train (−3, WA tổng 1.742,5 → 1.745,4 triệu mm²) nằm trong nhiễu deadline. Các thay đổi chỉ có tác dụng khi bố cục vượt 100.000 mảnh, nên không chạm tới train/holdout/stress.

Phân bố utilization train sau thay đổi: `<70%`: 4, `70–75%`: 45, `75–80%`: 366, `80–85%`: 501, `≥85%`: 84.

## Adversarial: từng test

| Test | Hợp lệ trước/sau | n trước | n sau | Δ | util trước | util sau | t trước (s) | t sau (s) | RAM trước (MB) | RAM sau (MB) |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| adv_00_micro_squares_3mm_x40 | True/True | 13240 | 13749 | +509 | 52.96% | 55.00% | 121.861 | 11.629 | 7134.9 | 1706.9 |
| adv_01_micro_circles_r1_x40 | True/True | 8018 | 7999 | -19 | 11.20% | 11.17% | 109.374 | 3.880 | 1958.9 | 1733.0 |
| adv_02_micro_triangles_mixed | True/True | 11570 | 11565 | -5 | 59.14% | 59.11% | 123.487 | 12.333 | 6937.2 | 806.0 |
| adv_03_one_micro_piece | True/True | 54626 | 1000000 | +945374 | 0.61% | 11.11% | 105.299 | 23.054 | 8757.0 | 2112.3 |
| adv_04_full_length_slivers_5998x2 | True/True | 477 | 478 | +1 | 63.58% | 63.71% | 105.018 | 105.009 | 18.6 | 18.6 |
| adv_05_width_slivers_1498x3_x10 | True/True | 147 | 147 | +0 | 73.40% | 73.40% | 105.008 | 105.020 | 38.4 | 37.4 |
| adv_06_exact_full_sheet_6000x1500 | True/True | 0 | 0 | +0 | 0.00% | 0.00% | 105.003 | 105.003 | 16.4 | 16.6 |
| adv_07_full_sheet_plus_one_tiny_n0 | True/True | 0 | 0 | +0 | 0.00% | 0.00% | 0.003 | 0.003 | 16.6 | 16.6 |
| adv_08_two_halves_7495_exact_gap | True/True | 0 | 0 | +0 | 0.00% | 0.00% | 105.002 | 105.004 | 16.4 | 16.6 |
| adv_09_diagonal_only_needle_6150x4 | True/True | 7 | 7 | +0 | 1.91% | 1.91% | 105.007 | 105.004 | 16.5 | 16.6 |
| adv_10_circle_r750_x2_exact_width | True/True | 0 | 0 | +0 | 0.00% | 0.00% | 105.003 | 105.004 | 16.6 | 16.5 |
| adv_11_single_giant_comb_n1 | True/True | 1 | 1 | +0 | 78.93% | 78.93% | 0.014 | 0.011 | 16.6 | 16.6 |
| adv_12_spiral_256v_x4 | True/True | 28 | 25 | -3 | 29.03% | 25.92% | 105.038 | 105.063 | 52.0 | 51.6 |
| adv_13_collinear_dense_rects | True/True | 9 | 9 | +0 | 90.00% | 90.00% | 0.548 | 0.523 | 16.5 | 16.6 |
| adv_14_micro_edge_noisy_blobs | True/True | 20 | 20 | +0 | 77.51% | 77.51% | 105.046 | 105.038 | 57.1 | 62.4 |
| adv_15_30_types_40_random_stars | True/True | 4 | 4 | +0 | 45.22% | 45.22% | 105.013 | 105.006 | 26.7 | 24.0 |
| adv_16_heavy_256v_x40 | True/True | 5 | 5 | +0 | 63.17% | 63.17% | 105.080 | 105.282 | 62.2 | 66.2 |
| adv_17_huge_plus_micro_mix | True/True | 1 | 1 | +0 | 45.05% | 45.05% | 105.005 | 105.005 | 16.2 | 16.5 |
| adv_18_long_thin_mix_with_circles | True/True | 27 | 20 | -7 | 63.73% | 47.20% | 105.005 | 105.012 | 16.8 | 16.6 |
| adv_19_extreme_aspect_triangles | True/True | 55 | 54 | -1 | 72.60% | 71.28% | 105.006 | 105.007 | 27.1 | 26.2 |

- adv_00/02: trước vượt 120 s (sẽ bị loại), sau 12 s. adv_03: trước chỉ 54.626 bộ ở 8,8 GB; sau 1.000.000 bộ (trần `LATTICE_MAX_PIECES`) ở 2,1 GB.
- adv_18 (−7) và adv_12 (−3) là nhiễu: chạy lại cục bộ cùng cấu hình, adv_18 cho bản mới **34** (80,25%) so với bản cũ 21; adv_12 hai bản giống hệt (26). Cả hai output đều VALID.
- adv_06/08/10 (vừa khít tuyệt đối, khe 0) cho n=0: giới hạn đã biết, vì solver giữ biên an toàn `STAGE1_SAFE_GAP = 1.001` và lề tấm `1e-4`. Output rỗng vẫn hợp lệ.

## Stress: các test thay đổi

Tests: 52 | W/T/L (n): 1/49/2 | Δn = -1

| Test | n before | n after | Δ | util before | util after | time after | mem after |
|---|---:|---:|---:|---:|---:|---:|---:|
| stress_01_pure_circles_uniform.json | 26 | 27 | +1 | 78.41% | 81.43% | 105.0 | 16.5 |
| stress_36_n1_diagonal_long_beam.json | 8 | 7 | -1 | 42.95% | 37.58% | 105.0 | 16.6 |
| stress_37_high_n_70_plus_small_sets.json | 115 | 114 | -1 | 89.75% | 88.97% | 105.0 | 80.6 |

## Holdout: các test thay đổi

Tests: 150 | W/T/L (n): 3/146/1 | Δn = +2

| Test | n before | n after | Δ | util before | util after | time after | mem after |
|---|---:|---:|---:|---:|---:|---:|---:|
| holdout_030_varied_lw.json | 54 | 53 | -1 | 85.03% | 83.46% | 105.0 | 51.8 |
| holdout_033_varied_lw.json | 19 | 20 | +1 | 77.94% | 82.04% | 105.0 | 61.0 |
| holdout_100_garment_circles.json | 13 | 14 | +1 | 75.31% | 81.10% | 105.0 | 57.9 |
| holdout_114_garment_circles.json | 7 | 8 | +1 | 69.27% | 79.17% | 104.3 | 41.7 |

## Train: các test thay đổi

Tests: 1000 | W/T/L (n): 12/971/17 | Δn = -3

| Test | n before | n after | Δ | util before | util after | time after | mem after |
|---|---:|---:|---:|---:|---:|---:|---:|
| set_000026.json | 29 | 28 | -1 | 85.46% | 82.52% | 105.0 | 46.9 |
| set_000088.json | 11 | 10 | -1 | 78.50% | 71.37% | 105.0 | 44.2 |
| set_000094.json | 18 | 17 | -1 | 81.55% | 77.02% | 105.0 | 59.7 |
| set_000112.json | 21 | 20 | -1 | 84.51% | 80.49% | 105.0 | 41.7 |
| set_000228.json | 25 | 24 | -1 | 80.87% | 77.64% | 105.0 | 43.4 |
| set_000297.json | 16 | 17 | +1 | 74.32% | 78.96% | 105.0 | 38.7 |
| set_000309.json | 25 | 24 | -1 | 84.53% | 81.15% | 105.0 | 43.9 |
| set_000313.json | 37 | 36 | -1 | 89.99% | 87.55% | 105.0 | 55.6 |
| set_000351.json | 26 | 27 | +1 | 80.21% | 83.30% | 105.0 | 52.7 |
| set_000365.json | 21 | 22 | +1 | 82.22% | 86.14% | 105.0 | 47.5 |
| set_000379.json | 7 | 6 | -1 | 81.82% | 70.14% | 105.1 | 41.2 |
| set_000387.json | 15 | 14 | -1 | 80.92% | 75.52% | 105.0 | 54.1 |
| set_000566.json | 15 | 16 | +1 | 76.11% | 81.19% | 105.0 | 41.1 |
| set_000585.json | 11 | 10 | -1 | 84.11% | 76.47% | 105.0 | 48.8 |
| set_000657.json | 12 | 13 | +1 | 76.78% | 83.18% | 105.0 | 68.1 |
| set_000691.json | 18 | 19 | +1 | 81.43% | 85.95% | 105.0 | 51.5 |
| set_000706.json | 9 | 10 | +1 | 72.22% | 80.24% | 105.0 | 49.0 |
| set_000709.json | 27 | 28 | +1 | 81.73% | 84.76% | 105.0 | 53.3 |
| set_000752.json | 33 | 32 | -1 | 81.50% | 79.03% | 105.0 | 46.5 |
| set_000774.json | 23 | 22 | -1 | 80.83% | 77.31% | 105.0 | 47.3 |
| set_000782.json | 30 | 31 | +1 | 84.30% | 87.11% | 103.1 | 49.4 |
| set_000843.json | 35 | 36 | +1 | 83.50% | 85.89% | 105.0 | 47.3 |
| set_000850.json | 14 | 13 | -1 | 83.34% | 77.38% | 105.0 | 43.2 |
| set_000871.json | 35 | 34 | -1 | 85.85% | 83.39% | 105.0 | 45.6 |
| set_000879.json | 18 | 19 | +1 | 77.72% | 82.04% | 105.0 | 58.6 |
| set_000907.json | 12 | 11 | -1 | 83.26% | 76.33% | 105.0 | 45.8 |
| set_000966.json | 34 | 37 | +3 | 76.73% | 83.50% | 105.0 | 62.3 |
| set_000968.json | 8 | 7 | -1 | 79.54% | 69.60% | 105.0 | 41.6 |
| set_000996.json | 25 | 24 | -1 | 84.16% | 80.79% | 105.0 | 50.5 |

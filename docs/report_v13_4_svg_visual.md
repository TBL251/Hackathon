# Báo cáo kiểm định trực quan ảnh SVG bộ 1.000 test `v13.4`

- Nguồn ảnh kiểm định: 1.000 ảnh SVG trong `output_web/v13.4/v10_full_results/images/` (`feat/v13.4` @ `f0a5e76`, CI 4 vCPU, `--time-limit 105 --seed 42`), đối chiếu trực tiếp bằng mắt với ảnh SVG cùng bài của `v7v9` (`output_web/results_1000_Hackathon-v7v9/results_1000/images/`) và `v13` (`output_web/v13/v10_full_results/images/`).
- Quy mô soi trực quan: kết xuất 36 bố cục đại diện trên 6 bảng so sánh (gồm 6 ca thua sâu nhất so với `V9_audit`, 6 ca dư đuôi phải `>= 1,00×` bộ, 6 ca hiệu suất thấp nhất, 4 ca thắng lớn / mật độ cao nhất và 6 cặp đối chiếu trực tiếp `v13.4` vs `v13`), sau đó kiểm chứng thống kê các mẫu lỗi nhìn thấy trên toàn bộ 1.000 file.

---

## 1. Phát hiện lớn nhất chỉ nhìn thấy khi soi ảnh SVG

Trước khi xem ảnh, số liệu bảng chỉ cho thấy nhóm `UltraDense650` / `pcs650` tụt `−34` bộ so với `V9_audit` và dễ quy kết toàn bộ cho chênh lệch phần cứng 4 vCPU. Khi mở ảnh SVG so kè trực tiếp giữa `v13.4` và `v7v9`, nguyên nhân hình học lộ ra ngay trên cả **6/6 ca thua nặng nhất (`−2` đến `−3` bộ)**: toàn bộ 6 ca này đều chứa các mảnh **vòng cung dài** (cổ áo / cạp cong 89–96 đỉnh, `solidity = 0,417`, chiều dài `265–337 mm`, số lượng `2–4` mảnh/bộ).

Kiểm tra thống kê lại trên toàn bộ 1.000 bài `train/` xác nhận độ phân cực rất rõ giữa hai tập bài:

| Phân nhóm hình học (1.000 file `train/`) | Số file | Util TB | `< 80%` | `v13.4` vs `V9_CI` | `v13.4` vs `V13_CI` | `v13.4` vs `V9_audit` | `v13.4` vs `Oracle` |
|---|---:|---:|---:|---:|---:|---:|---:|
| Có mảnh vòng cung dài (`solidity < 0,50`, `aspect >= 2`, dài `>= 180 mm`) | 312 | 79,90% | 159 | +40 | +9 | **−70 (13W / 76L)** | **−83** |
| Không có mảnh vòng cung dài | 688 | 81,06% | 244 | +18 | +5 | **+48 (73W / 25L)** | −39 |
| Tổng 1.000 file | 1.000 | 80,70% | 403 | +58 | +14 | −22 (86W / 101L) | −122 |

Nói gọn lại: trên **688 bài không có mảnh vòng cung dài**, `v13.4` chạy trên CI 4 vCPU đã **thắng `V9_audit` +48 bộ (`73W / 25L`)**. Ngược lại, **312 bài có mảnh vòng cung dài** (chiếm 31,2% tập dữ liệu) gánh tới **75,2% số bài thua `V9_audit` (`76/101`)**, **100% nhóm 6 ca thua sâu nhất** và **68,0% toàn bộ dư địa Oracle (`−83 / −122` bộ)**.

---

## 2. Năm mẫu khuyết điểm hình học quan sát trực tiếp trên ảnh SVG

### 2.1 Mảnh vòng cung bị xếp quạt chéo 45° hoặc bung rải thay vì chồng cột dọc `(((`

Ảnh đối chiếu: [v13_4_gallery_losses_v9_a.png](file:///E:/Hackathon/docs/images/v13_4_gallery_losses_v9_a.png) và [v13_4_gallery_losses_v9_b.png](file:///E:/Hackathon/docs/images/v13_4_gallery_losses_v9_b.png).

![So sánh 3 ca thua nặng nhất phần A: set_000547, set_000926, set_000797](images/v13_4_gallery_losses_v9_a.png)

![So sánh 3 ca thua nặng nhất phần B: set_000709, set_000823, set_000584](images/v13_4_gallery_losses_v9_b.png)

Quan sát từng cặp ảnh SVG giữa `v13.4` (trên) và `v7v9` (dưới):

- **`set_000709` (`v13.4` `n=27` vs `v7v9` `n=29`, `−2`):** Hai dải mảnh lớn bên trái gần như giống hệt nhau. Khác biệt nằm trọn ở 1/4 bên phải: `v7v9` xếp toàn bộ mảnh cạp cong (`piece3`, `piece6`, `solidity = 0,417`) thành **2 cột dọc chồng khít ngang** chiếm ~12% chiều dài tấm, còn `v13.4` xếp thành **quạt chéo ~45°** tạo 4 tam giác trắng lớn ở mép trên, mép dưới và góc phải, lãng phí khoảng 300–400 mm chiều dài.
- **`set_000926` (`v13.4` `n=32` vs `v7v9` `n=34`, `−2`):** Cùng hiện tượng quạt chéo ~45° ở khu vực bên phải, để lộ các khe tam giác lớn ở góc trên-phải và dưới-phải, cộng thêm dải đuôi trống `175 mm`. Trong khi đó `v7v9` chồng cạp cong nằm ngang thành cột thẳng đứng khít sát mép `y = 0` đến `y = 1500`.
- **`set_000547` (`v13.4` `n=26` vs `v7v9` `n=29`, `−3`, thua sâu nhất toàn tập):** Ở `v7v9`, cả mảnh khối trung bình ở giữa lẫn mảnh vòng cung bên phải đều khóa vào dải tinh thể đều tăm tắp (4 cột lồng khớp ở giữa + 2 cột chồng cạp cong bên phải). Ở `v13.4`, cả hai nhóm mảnh này bị vỡ khỏi lưới tinh thể thành bố cục rải rời rạc trên 1/3 bên phải tấm, để lại rất nhiều khe trắng bao quanh từng mảnh.
- **`set_000823` (`v13.4` `n=32` vs `v7v9` `n=34`, `−2`):** Các mảnh vòng cung của `v13.4` bị chia vụn thành 4–5 cụm nhỏ lệch hướng (cụm xoay ngang, cụm xoay dọc) chen giữa các ô trắng chữ nhật lớn (~25% diện tích vùng phải bị trống), thay vì gom thành 2 cột chồng đồng nhất như `v7v9`.
- **`set_000797` (`v13.4` `n=31` vs `v7v9` `n=33`, `−2`):** Vừa bị chọn sai hướng dải mảnh thân lớn (xếp dọc 3 hàng thay vì xếp ngang 4 hàng lồng khớp như `v7v9`), vừa để mảnh vòng cung bên phải bung thành quạt cong rời rạc.
- **`set_000584` (`v13.4` `n=26` vs `v7v9` `n=28`, `−2`):** Mảnh dài không khóa được dải nghiêng ăn khớp như `v7v9`, rơi về xếp ngang thưa với mảnh cạp cong nhét rải rác vào khe giữa các mảnh lớn và một mảng đuôi phải bị xé lẻ.

**Liên hệ trực tiếp với mã nguồn (`lattice.rs`):** Trong `evaluate_curved_arc_cells` ([lattice.rs](file:///E:/Hackathon/fabric-nest/src/solver/lattice.rs#L1127-L1190)), vòng lặp thử hướng duyệt `for base in [theta_v, theta_v + PI, theta_h, theta_h + PI]` với 7 góc nhiễu cho mỗi gốc (28 góc × 2 hướng lát = 56 lần gọi `fit_lattice_cell` trên đa giác lõm 89–96 đỉnh). Do `theta_h` (dây cung nằm ngang, chồng cột dọc `C` theo trục `+y` — đúng mẫu thắng của `v7v9`) đứng **sau** 14 góc của `theta_v` và `theta_v + PI`, trên máy 4 vCPU khi ngân sách tổng hợp ô bị chặt ở bộ 11–16 loại mảnh, vòng lặp chạm `deadline` trước khi kịp đánh giá đủ nhóm `theta_h`, khiến bộ chọn ô rơi về ô nghiêng 45° hoặc rớt khỏi lưới tinh thể.

### 2.2 Sai hướng dải chính gây dải trống đỉnh và nghẽn đuôi phải (`tail_ratio >= 1,00×`)

Ảnh đối chiếu: [v13_4_gallery_tail_nearmiss.png](file:///E:/Hackathon/docs/images/v13_4_gallery_tail_nearmiss.png).

![Các ca dư đuôi phải >= 1.0x bộ: set_000439, set_000481, set_000309, set_000741](images/v13_4_gallery_tail_nearmiss.png)

- **`set_000439` (`v13.4` `n=21`, mật độ lõi `87,31%`, dư `297 mm = 1,09×` vs `v7v9` `n=22`):** Nhìn ảnh thấy ngay nguyên nhân dù mật độ lõi của `v13.4` còn cao hơn `v7v9`: ở `v13.4`, các mảnh thân lớn xếp **đứng thẳng** 2 hàng cao ~1.320 mm trên tấm 1.500 mm, chừa một **dải trắng nằm ngang dày ~180 mm dọc mép trên** suốt nửa tấm; phần dư bên phải còn trắng trơn `297 mm`. Trong khi đó `v7v9` xoay các mảnh thân nằm **ngang hơi nghiêng** thành 5 hàng phủ kín từ `y = 0` đến `y = 1500`, xóa sạch dải trống mép trên và xếp trọn `n = 22`.
- **`set_000481` (`v13.4` `n=14`, `76,99%`, dư `429 mm = 1,08×` vs `v7v9` `n=15`, `82,49%`):** `v13.4` giữ cả 3 nhóm mảnh thân ở góc ngang `0°/180°` (4 hàng) nên còn trống nguyên dải trắng `429 mm` bên phải. `v7v9` nghiêng dải giữa khoảng `15°–20°` để ăn khớp thành 5 hàng và xoay đứng 2 mảnh cuối nhét vừa khít vào đuôi phải, nhảy thẳng từ `76,99%` lên `82,49%`.
- **`set_000309` (`n=24`, dư `260 mm = 1,09×`) và `set_000741` (`n=12`, `77,66%`, dư `468 mm = 1,01×`):** Cả hai ảnh đều hiển thị một khối tinh thể rất gọn bên trái kết thúc bằng một dải đuôi phải **trống trơn 100%**. Ở `set_000741`, 3 hàng cột đứng để lỡ khe sóng trên/dưới và bỏ trống `468 mm` bên phải — chỉ cần xoay ngang 1 bộ cuối để lấp vào khoảng `468 × 1500 mm` là vượt `80%` (`84,14%`).

### 2.3 Lỗ eo lõm sâu ở các bài ít bộ (`GiantMacroLowN`, `n = 5..9`)

Ảnh đối chiếu: [v13_4_gallery_lowest_util.png](file:///E:/Hackathon/docs/images/v13_4_gallery_lowest_util.png).

![Các ca hiệu suất thấp nhất: set_000948, set_000659, set_000968, set_000706, set_000339, set_000487](images/v13_4_gallery_lowest_util.png)

- **`set_000948` (`n=5`, `65,49%`, thấp nhất toàn tập), `set_000659` (`n=5`, `67,98%`) và `set_000968` (`n=7`, `69,60%`):** Ảnh SVG cho thấy cấu trúc rất giống nhau: toàn các mảnh thân lớn dạng đồng hồ cát (lõm sâu hai bên eo, chiều dài ~700–850 mm) xếp thành 4 hàng ngang để lại nhiều khe trắng thoi giữa các hàng và một dải đuôi phải trống từ `600` đến `850 mm`. Do kích thước 1 bộ lớn (`n` nhỏ), mỗi khi thiếu một ít diện tích để nhét thêm bộ `n + 1`, phần đuôi trống lập tức kéo `util` tụt xuống `65%–70%` (`set_000948` và `set_000968` đã rơi vào `below_infeasible`).
- **`set_000706` (`n=9`, `72,22%`, dư `577 mm = 0,96×`):** Bố cục tinh thể sạch nhưng dừng ngay ở `5.423 mm`, bỏ trống hẳn một khung trắng `577 × 1500 mm` bên phải vì còn thiếu khoảng ~40–50 mm để thêm đủ các cột của bộ thứ 10.
- **`set_000339` (`n=24`, `73,22%`, `−1` so với `v13`) và `set_000487` (`n=12`, `73,24%`, dư `467 mm`):** Cả hai lại có mảnh vòng cung bị rải sát mép trên (`set_000339`) hoặc xếp mỏng lẻ bên mép phải (`set_000487`), làm phí không gian dọc theo toàn bộ chiều dài tấm.

### 2.4 Nguyên nhân chênh lệch `±1` trực tiếp giữa `v13.4` và `v13`

Ảnh đối chiếu: [v13_4_gallery_v134_vs_v13.png](file:///E:/Hackathon/docs/images/v13_4_gallery_v134_vs_v13.png).

![Đối chiếu trực tiếp v13.4 vs v13 trên set_000797, set_000339 và set_000998](images/v13_4_gallery_v134_vs_v13.png)

- **`set_000339` (`v13.4` `n=24` vs `v13` `n=25`):** Thấy rất rõ sự khác biệt ngay trên mép trên: `v13.4` rải các mảnh vòng cung dọc mép trên (tạo cả dải khe vòm kéo dài), đẩy khối thân chính tụt xuống còn 5 hàng thưa; còn `v13` gom sạch mảnh vòng cung sang 4 khối chồng ngang bên phải nên khối thân chính xếp trọn 6 hàng kín chiều cao `W = 1500`.
- **`set_000797` (`v13.4` `n=31` vs `v13` `n=32`):** Cả hai bản đều xếp vòng cung bên phải theo quạt chéo, nhưng ở dải giữa `v13` chọn xếp ngang 6 hàng kèm lồng mảnh nhỏ (`co_tiling`), tiết kiệm đủ chiều dài cho `+1` bộ so với 3 hàng đứng của `v13.4`.
- **`set_000998` (`v13.4` `n=21` thắng `v13` `n=20`):** Ngược lại hoàn toàn — `v13` bị vỡ lưới thành mảnh rời ở vùng giữa và bên phải, còn `v13.4` giữ được kết cấu tinh thể liền mạch toàn tấm từ trái sang phải để lấy thêm `+1` bộ.

---

## 3. Điểm mạnh hình học nổi bật của `v13.4` trên ảnh SVG

Ảnh đối chiếu: [v13_4_gallery_wins_and_best.png](file:///E:/Hackathon/docs/images/v13_4_gallery_wins_and_best.png).

![Các ca thắng V9 và mật độ cao nhất của v13.4: set_000693, set_000023, set_000707, set_000000](images/v13_4_gallery_wins_and_best.png)

- **`set_000023` (`v13.4` `n=25`, `87,22%` thắng `v7v9` `n=24`):** Minh họa rõ giá trị của kỹ thuật chia làn ngang (`dual_lane_horizontal_split` + `co_tiling`): `v13.4` chia 35% mép trên cho 2 hàng mảnh trung bình chạy suốt chiều dài và 65% bên dưới cho 3 hàng mảnh thân cong lồng khít sát nhau. Ở `v7v9`, mảnh trung bình bị nhốt sang khối dọc bên trái, còn mảnh thân cong xếp 4 hàng ngang hở nhiều lỗ thoi trắng ở giữa.
- **`set_000693` (`v13.4` `n=34`, `87,37%` thắng `v7v9` `n=33`):** Kết hợp mượt cả 3 chế độ trong cùng 1 tấm: dải nghiêng ăn khớp bên trái, hai làn cột đứng chồng kín `1500 mm` ở giữa-phải và dải nghiêng khít sát mép phải, gần như không còn dải trống ở cả 4 biên.
- **`set_000707` (`n=36`, `89,47%`, cao nhất toàn tập) và `set_000000` (`n=32`, `89,22%`, đứng thứ 2):** Các dải mảnh đa hướng ăn khớp sát nhau từ mép trái tới sát `6000 mm`, các chi tiết nhỏ gom gọn vào góc dưới-phải (`set_000000`) hoặc mép trái (`set_000707`) không làm rách cấu trúc dải lớn.

---

## 4. Khuyến nghị kỹ thuật trực tiếp cho `v13.4b` từ bằng chứng ảnh SVG

Thay vì tối ưu dàn trải, ảnh SVG chỉ ra **3 điểm đánh trực diện có tỷ suất lợi ích cao nhất**:

1. **Ưu tiên số 1 — Sửa thứ tự và bảo vệ ô chồng cột vòng cung `theta_h` trong `evaluate_curved_arc_cells` (`lattice.rs:1150-1190`):**
   - Đánh giá trước đúng 2 hướng chuẩn không nhiễu `(theta_h, theta_v)` (ưu tiên `theta_h` với `horizontal_first = false` — chồng cột dọc `C` theo trục `+y`) trước khi thử các góc nhiễu `±1,8°..±8,5°` và không để `deadline` cắt mất `theta_h` trên bài nhiều loại mảnh.
   - Đánh giá mật độ hữu hạn có tính cắt biên `y = 0 / W` cho ô vòng cung để chặn ô quạt chéo 45° thắng oan ô chồng cột thẳng đứng (`set_000709`, `set_000926`, `set_000797`, `set_000547`, `set_000823`).
   - Dư địa trực tiếp: **312 bài chứa mảnh vòng cung dài** đang chiếm **−70 bộ so với `V9_audit`** và **−83 bộ so với `Oracle`**.
2. **Ưu tiên số 2 — Chống rải mảnh vòng cung lên dải trần và ghép bộ cuối xoay 90° vào đuôi phải:**
   - Với các bài đã nén lõi chặt nhưng bỏ trống đuôi phải `tail_ratio >= 0,70` (111 bài, trong đó 40 bài thua Oracle như `set_000439`, `set_000481`, `set_000309`, `set_000741`, `set_000706`), bổ sung pha kiểm thử xoay 90° riêng cho bộ cuối (`tail_box_appender` / `excavate`) và giữ nguyên khối chồng vòng cung thay vì tách rải lên mép trên (`set_000339`).
3. **Ưu tiên số 3 — Đối chứng 312 bài vòng cung trên máy thi 20 luồng:**
   - Chạy thử nhanh tập con 20–30 bài vòng cung thua `V9_audit` (gồm 6 ca ở Bảng 1–2) trên máy 20 luồng để tách rõ bao nhiêu phần trong `−70` bộ là do `evaluate_curved_arc_cells` bị cắt giờ ở 4 vCPU và bao nhiêu phần là do hàm xếp hạng ô quạt chéo 45°.

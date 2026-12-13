# Báo cáo phân tích vải thừa trên 1.000 ảnh kết quả V7

Báo cáo tổng hợp đo đạc hình học trên toàn bộ 1.000 file JSON kết quả của bản V7 (chạy GitHub Actions Cloud CI 20 shard, 105 giây/test, `seed = 42`, run `49052732827`), đối chiếu trực tiếp với 1.000 file bản V6 Kaggle và soi trực tiếp 22 ảnh layout xuất từ 7 nhóm điển hình.

## Tổng quan V7 so với V6

| Chỉ số (1.000 test `train`) | Bản V6 (Kaggle 105s) | Bản V7 (Cloud 105s) | Chênh lệch |
| --- | ---: | ---: | ---: |
| Tỉ lệ hợp lệ (`verify-only`) | 1.000 / 1.000 (100%) | 1.000 / 1.000 (100%) | 0 |
| Tổng số bộ (`total_n`) | 17.927 bộ | 18.638 bộ | +711 bộ |
| Tỉ lệ dùng vải trung bình | 77,19% | 80,10% | +2,91% |
| Trung vị / P90 / Cao nhất | 77,45% / 81,52% / 88,52% | 80,15% / 84,62% / 89,47% | +2,70% / +3,10% / +0,95% |
| Tổng diện tích vải thừa (`WA`) | 2.053,10 m² | 1.790,57 m² | -262,53 m² (-12,8%) |
| Số test đạt `>= 80%` / `>= 85%` / `>= 90%` | 223 / 14 / 0 | 517 / 80 / 0 | +294 / +66 / 0 |
| Thắng / Hòa / Thua số bộ so với V6 | gốc | 549 / 432 / 19 | ròng +530 test |

Bản V7 đã xóa gần sạch lỗi rơi về dải lặp chu kỳ yếu (`periodic_set_strip` giảm từ 153 test xuống còn 6 test) và nâng 517/1.000 test vượt mốc 80%. Dù vậy, trung bình mỗi tấm vải vẫn còn dư 19,90% diện tích (tổng cộng 1.790,57 m² trên 1.000 test) và chưa có test nào chạm 90% (cao nhất là `set_000707` đạt 89,47% với 36 bộ).

## Giải phẫu 19,90% vải thừa còn lại của V7

Đo raster độ phân giải 2 mm/pixel hiệu chuẩn trên 100 test phân tầng kết hợp quét hình học chính xác trên đủ 1.000 test cho thấy 19,90% vải thừa chia thành 5 phần rõ rệt:

| Thành phần vải thừa | % diện tích tấm vải | Tỉ trọng trong vải thừa | Có thể thu hồi? |
| --- | ---: | ---: | --- |
| Khe dao cắt 1 mm bắt buộc (cận dưới vật lý) | 1,28% | 6,4% | Không (quy tắc đề thi) |
| Dải trống đuôi phải (`x > max_x`) | 2,02% | 10,2% | Có (đặc biệt 44 test dư `>= 1,0x` diện tích 1 bộ) |
| Hao hụt sát mép biên trên/dưới (`y = 0..100`, `1400..1500`) | 1,85% | 9,3% | Có (mép trên tụt còn 67,2% so với 83,4% ở giữa) |
| Các hốc trống liên thông lớn (`>= 35.000 mm²` mỗi hốc) | 3,23% | 16,2% | Có (244 test mất từ 5% đến 12,3% vì hốc lớn) |
| Khe khí phân tán giữa các hàng và vùng lõm chi tiết | 11,52% | 57,9% | Có một phần (nguồn lãng phí lớn nhất hiện tại) |
| Tổng vải thừa trung bình | 19,90% | 100,0% | Cận thực tế có thể thu hồi khoảng +4% đến +7% |

Xét theo lượng tử hóa số bộ nguyên (`n` nguyên): 167 test đã gần trần cứng (`util + 1 bộ > 88%`, trung bình 83,76%), 504 test thuộc vùng biên khó (`84% < util + 1 bộ <= 88%`, trung bình 81,02%), và vẫn còn 329 test có dư địa rõ rệt (`util + 1 bộ <= 84%`, trung bình hiện mới 76,84%).

![Biểu đồ phân rã vải thừa V7 trên 1.000 test](images/v7_waste_anatomy.png)

> [!IMPORTANT]
> Đồ thị mật độ theo chiều cao `y` (góc phải trên của biểu đồ) cho thấy vùng lõi `y = 200..1300 mm` của V7 đã đạt trung bình 83,40% (đỉnh 85,9% ở `y = 200..300`), nhưng dải trên cùng `y = 1400..1500 mm` tụt thẳng xuống 67,2% (hụt 16,2 điểm phần trăm). Đồng thời, toàn bộ 8 test thấp điểm nhất (`set_000948` 65,49% đến `set_000383` 70,09%) đều không bị kẹt lượng tử hóa (`util + 1 bộ` mới chỉ 76,7% đến 83,5%).

## Sáu nguyên nhân gốc nhìn thấy trực tiếp trên ảnh

### 1. Hốc hình bầu dục lặp lại giữa hai hàng chi tiết eo thắt (57,9% tổng vải thừa)

![Nhóm tỉ lệ thấp thực chất: set_000890, set_000498, set_000768, set_000491](images/v7_gallery_lowest_real.png)

Quan sát `set_000498`, `set_000768`, `set_000491`, `set_000274`, `set_000904`, `set_000547` và `set_000290`: phần lớn mảnh thân quần, thân áo trong tập `train` có dạng đồng hồ cát hoặc thắt eo ở giữa nhưng phình ở cả hai đầu trái và phải.

Khi V7 xếp từng loại chi tiết thành băng mạng đơn loại thuần nhất (`clean_lattice_band`, chiếm 863/1.000 test), hai đầu phình của hàng `j` chạm trực tiếp vào hai đầu phình của hàng `j + 1`, tạo ra một dãy lỗ trắng hình bầu dục lớn lặp đi lặp lại giữa mọi cặp hàng. Điều này đẩy riêng nhóm chi tiết lõm (`solidity < 0,82`) tụt xuống trung bình 77,33%, thấp hơn 7,72 điểm phần trăm so với nhóm gần lồi (`solidity >= 0,92` đạt 85,05%).

Ngay cả khi cùng một test có sẵn các mảnh dài hẹp (dải màu cam, xanh lá, hồng ở `set_000274` và `set_000547`) đặt lọt gọn vào các lỗ bầu dục đó, V7 chỉ chèn lấp được vài vị trí rải rác ở pha hậu kỳ, để trống hàng chục lỗ bầu dục giống hệt nhau còn lại. Lý do là mạng tuần hoàn của V7 hiện chỉ tính ô cơ sở đơn loại `(A)` hoặc cặp đồng loại `(A + A)`, chưa biết ghép ô cơ sở đa loại `(A + mảnh nhỏ B nằm gọn trong eo A)` ngay từ pha tạo mạng.

![So sánh vùng lõm sâu (set_000547, set_000290) với đỉnh V7 (set_000707 89,47%, set_000000 89,22%)](images/v7_gallery_concave_vs_peak.png)

### 2. Vỡ mảnh khi số bộ nhỏ nhưng nhiều loại chi tiết (nguyên nhân của toàn bộ nhóm dưới 70%)

![Nhóm hốc trống nội bộ lớn 11% đến 12,3%: set_000661, set_000499, set_000659, set_000628](images/v7_gallery_big_voids.png)

Kiểm tra thống kê trên 1.000 test chỉ ra đúng 97 test rơi vào vùng `n <= 9` bộ kèm `>= 12` loại chi tiết, với tỉ lệ trung bình tụt xuống 75,54%. Đáng chú ý hơn, cả 8 test thấp điểm nhất toàn bộ tập dữ liệu đều nằm trọn trong nhóm này:

| Test | Số bộ `n` | Tỉ lệ V7 | Nếu thêm 1 bộ | Số loại | Đuôi phải trống | Hốc lớn nội bộ |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `set_000948` | 5 | 65,49% | 78,59% | 14 | 688 mm (0,88x bộ) | 9,9% |
| `set_000659` | 5 | 67,98% | 81,57% | 15 | 548 mm (0,67x bộ) | 11,7% |
| `set_000223` | 8 | 68,15% | 76,67% | 13 | 503 mm (0,98x bộ) | 8,8% |
| `set_000791` | 6 | 69,17% | 80,70% | 14 | 546 mm (0,79x bộ) | 9,7% |
| `set_000751` | 8 | 69,41% | 78,09% | 16 | 534 mm (1,03x bộ) | 6,1% |
| `set_000968` | 7 | 69,60% | 79,54% | 15 | 558 mm (0,94x bộ) | 8,6% |

Ảnh `set_000499` (71,04%, 6 bộ) và `set_000659` (67,98%, 5 bộ) phơi bày lý do trực quan: khi có 15 loại mảnh nhưng mỗi loại chỉ cần 5 đến 6 chiếc, việc ép từng loại dựng thành một băng mạng riêng tạo ra tới 15 băng mảnh chỉ rộng 1 đến 2 cột. Thuế biên giữa 15 băng cộng dồn tạo ra những khoảng trắng khổng lồ (hốc đơn lớn nhất trên `set_000659` lên tới 779.625 mm², gần bằng cả 1 bộ sản phẩm) và đẩy thừa thêm 548 mm đuôi phải. Với `n <= 9` và nhiều loại chi tiết, gom theo từng loại không đủ số bản sao để bù chi phí đường giáp ranh.

### 3. Hai băng kề nhau nghiêng ngược chiều tạo khe chữ V và hình thoi rộng 300 đến 400 mm

Nhìn trực tiếp `set_000628` (`big_voids = 11,0%`) và `set_000890` (71,72% dù chỉ có 6 loại chi tiết):
- Trên `set_000628`, 5 băng lớn kề nhau chọn góc nghiêng trái chiều liên tiếp: xanh dương dựng thẳng, cam nghiêng `-25°`, xanh lá nghiêng `-45°`, đỏ nghiêng `-20°`, tím lại bẻ ngược `+25°`. Tại cả 4 đường giáp ranh (`x = 1700`, `2900`, `4100`, `4800`), hai cạnh nghiêng đối nghịch tạo thành 4 khe hở hình chữ V và hình thoi trắng xóa.
- Trên `set_000890`, băng xanh dương nghiêng xuống tạo vùng chết tam giác `300 x 500 mm` tại `x = 2900..3300`, băng cam nghiêng `+20°` để lộ dải sọc trắng dày 50 đến 70 mm giữa từng cặp nghiêng, còn băng cung tròn màu tím bên phải để lại hai góc trăng khuyết lớn sát mép trên và mép dưới.

V7 chọn ô mạng tốt nhất độc lập cho từng loại chi tiết mà không ràng buộc độ dốc cạnh tiếp giáp giữa băng `k` và băng `k + 1`. Hệ quả là 244/1.000 test có tổng hốc trống liên thông lớn vượt 5% diện tích vải, và 157 test xuất hiện từ 3 thung lũng giáp ranh sâu trở lên.

### 4. Mép biên trên (`y = 1400..1500 mm`) trống kéo dài trong khi mảnh dải hẹp vẫn chiếm băng dọc riêng

Hầu hết băng mạng V7 xếp từ đáy `y = 0` đi lên bằng bội nguyên chiều cao ô `vy`. Phần dư chiều cao `1500 mod vy` (thường từ 80 đến 180 mm) dồn hết lên sát biên trên `y = 1400..1500 mm`, làm mật độ vùng này rơi xuống 67,2%.

Ảnh `set_000890` và `set_000239` minh họa lỗi rõ nhất: dải trên cùng cao `130..140 mm` chạy trống suốt 3.000 mm phía trên băng xanh dương, trong khi các mảnh dải hẹp màu đỏ trên `set_000890` (đủ lọt gọn vào khe `140 mm` đó) lại bị gom thành một khối dọc rộng 450 mm riêng biệt tại `x = 4600..5050`. V7 đã có `dual_lane` tách 2 làn ngang cho cặp chi tiết lớn (giúp `set_000738` nhảy `+13,01%` và `set_000196` nhảy `+11,64%`), nhưng chưa có cơ chế rải dải hẹp toàn chiều dài tấm vải vào hành lang dư trên nóc nhiều băng liên tiếp.

### 5. Lượng tử hóa theo cột nguyên để thừa đuôi phải lớn hơn cả 1 bộ sản phẩm

![Nhóm dải đuôi phải dư trên 1,2 lần diện tích 1 bộ: set_000274, set_000239, set_000119, set_000904](images/v7_gallery_tail_slack.png)

Toàn tập có 226 test dư đuôi phải từ 200 mm trở lên, 40 test dư từ 400 mm trở lên, và đặc biệt có 44 test mà phần vải bỏ trống hoàn toàn bên phải (`x > max_x`) có diện tích lớn hơn 100% diện tích 1 bộ sản phẩm (`>= 1,0x`, thậm chí 217 test dư `>= 0,7x`).

Trường hợp kinh điển là `set_000119`:
- Vùng đã xếp (`x = 0..5605 mm`) cực gọn với mật độ nội bộ 84,1% (3 băng dựng đứng: xanh dương, cam, xanh lá).
- Phần đuôi bên phải trống hoàn toàn một hình chữ nhật `395 x 1500 mm = 592.500 mm²`, lớn gấp 1,26 lần diện tích cả 1 bộ sản phẩm (`471.600 mm²`).
- Lý do V7 dừng ở `n = 15` mà không nhét được bộ thứ 16: khi thử `n = 16`, thuật toán buộc mỗi băng tăng thêm 1 cột dọc nguyên (3 cột dọc cộng lại cần `~480 mm > 395 mm`). V7 có bước xoay 90° ở đuôi từng băng riêng lẻ (`tail_morph`), nhưng chưa biết gom trọn vẹn đúng 1 bộ dư hỗn hợp gồm các mảnh của cả 3 loại lại và xoay ngang xếp chung vào đúng khung chữ nhật `395 x 1500 mm` ở đuôi phải.

Cơ chế tương tự xảy ra trên `set_000239` (dư `188 mm = 1,29x` bộ), `set_000904` (dư `357 mm = 1,22x` bộ) và `set_000274` (dư `262 mm = 1,37x` bộ). Ngoài ra, ở các test có cung tròn cong (`378` test `has_arc`, trung bình 79,34% so với 80,57% của nhóm không cung), các cột cung lồng nhau ở cuối tấm vẫn để lại hai nêm trắng lớn hình trăng khuyết trên/dưới hoặc đẩy các mảnh tràn cuối cùng thành vùng rải thưa (`set_000547`, `set_000290` đoạn `x = 5400..6000`).

### 6. Tại sao có 19 test V7 thụt lùi 1 bộ so với V6 và phần dư còn lại ở các test thắng lớn

![So sánh V6 và V7 trên 3 test tụt bộ mạnh nhất: set_000921, set_000052, set_000233](images/v7_gallery_regressions.png)

Soi trực tiếp 3 ca thụt mạnh nhất trên ảnh so sánh V6 và V7 cho thấy nguyên nhân hoàn toàn cụ thể:
- `set_000921` (V6 được 11 bộ 82,23% so với V7 10 bộ 74,75%, đuôi V7 dư 458 mm): V6 dựng đứng cả hai loại lớn xanh dương và cam (3 hàng dọc kín biên `0..1500 mm`, khe nội bộ cực nhỏ). V7 lại chấm điểm ô nằm ngang cao hơn và xoay cả hai nằm ngang, phơi toàn bộ lỗ bầu dục giữa các hàng và làm băng dài thêm gần 800 mm.
- `set_000052` (V6 được 14 bộ 85,00% so với V7 13 bộ 78,93%, đuôi V7 dư 319 mm): V6 xếp xanh dương nằm ngang góc `0°` phẳng hai biên, ép sát ngay băng cam dựng đứng ở `x = 3100`. V7 xoay xanh dương nghiêng `-15°`, tạo hai dải tam giác trắng dọc biên trên/dưới và đường giáp chéo mất gần 350 mm chiều dài.
- `set_000233` (V6 được 17 bộ 84,09% so với V7 16 bộ 79,14%, đuôi V7 dư 320 mm): V6 dựng đứng cam và trải dải đỏ nằm ngang chạy dọc hành lang trống trên nóc băng xanh dương (không tốn thêm chiều dài tấm). V7 xoay cam nghiêng `-20°` và dựng băng đỏ riêng rộng 500 mm ở `x = 4300..4800`, làm thiếu đúng 1 bộ.

Trung bình cả 19 test thụt lùi có đuôi phải trống tới `164,3 mm`. Nguyên nhân cốt lõi: bộ lọc xếp hạng `top-8` ô mạng mới và góc nghiêng `row_cliff` của V7 đôi khi loại mất ô trực giao `0°/90°` phẳng mà V6 từng chọn, đồng thời chia nhỏ thời gian sửa Sparrow cho 20 biến thể khiến nhánh trực giao chuẩn không được giữ làm bản đối chiếu bắt buộc.

![So sánh V6 và V7 trên 3 test thắng mạnh nhất: set_000738, set_000196, set_000601](images/v7_gallery_biggest_wins.png)

Ở chiều ngược lại, ảnh 3 test thắng lớn nhất (`set_000738` 86,75%, `set_000196` 86,15%, `set_000601` 87,56%) cũng chỉ rõ vì sao chúng vẫn dừng ở 86% đến 87% mà chưa vượt 90%: trên `set_000738`, băng cuối màu xanh lá (`x = 4600..6000`) bị rơi ra ngoài mạng tuần hoàn và xếp rải thưa (~35% không khí); trên `set_000196`, băng cam nghiêng `+12°` tạo khe tam giác với băng xanh dương và để thừa góc trên phải cho mảnh đỏ xếp rời.

## Bảng ưu tiên hướng xử lý cho V8 (tuân thủ nguyên tắc đề thi)

| Thứ tự | Mục tiêu xử lý | Nhóm test hưởng lợi | Cơ chế đề xuất | Kỳ vọng cải thiện |
| :---: | --- | --- | --- | --- |
| 1 | Chèn mảnh nhỏ đồng bộ vào eo lõm trong ô mạng (co-tiling) | ~450 test có mảnh eo thắt và mảnh nhỏ (`solidity < 0,85`) | Khi xây ô mạng cho mảnh lớn `A`, thử nhúng 1 mảnh nhỏ `B` (từ loại có tỉ lệ số lượng khớp) vào khoảng trống nội bộ của ô `A` trước khi nhân bản cả băng | +1,5% đến +2,5% trung bình |
| 2 | Chế độ đóng khối hỗn hợp cho nhóm ít bộ, nhiều loại | 97 test `n <= 9, types >= 12` (đang ở 75,54%) và 244 test `big_voids >= 5%` | Khi số bản sao trung bình mỗi loại `< 10`, chuyển sang ghép siêu khối `2x` hoặc `3x` đa loại (kết hợp nhiều loại kích thước tương đồng vào cùng cột hoặc cùng làn ngang) thay vì tách 15 băng đơn lẻ | +4% đến +8% trên nhóm yếu nhất (~+0,8% toàn tập) |
| 3 | Xếp gói 1 bộ hỗn hợp vào khung chữ nhật đuôi phải | 44 test đuôi `>= 1,0x` bộ và 217 test đuôi `>= 0,7x` bộ | Khi layout `n` bộ còn dư `tail_mm` đủ lớn (`tail_area >= 0,85 * set_area`), thử trực tiếp bài toán con xếp 1 bộ hỗn hợp (mọi loại xoay tự do) vào hộp `[max_x, 6000] x [0, 1500]` và các hốc lớn `>= 35k mm²` | +0,6% đến +1,2% toàn tập (+50 đến +120 bộ) |
| 4 | Ràng buộc khớp độ dốc giữa hai băng kề nhau + rải dải hẹp dọc hành lang biên trên | 157 test có `>= 3` thung lũng giáp ranh + hụt 16,2% ở `y = 1400..1500` | Phạt chuyển đổi góc nghiêng trái chiều giữa băng `k` và `k + 1` (ưu tiên cặp biên phẳng hoặc đồng góc), đồng thời trừ trước hành lang nóc liên tục xuyên nhiều băng để trải các loại dải hẹp | +0,7% đến +1,1% toàn tập |
| 5 | Giữ nhánh trực giao thuần không nghiêng song song với nhánh nghiêng | Khắc phục dứt điểm 19 test thụt lùi (`-7,5%` đến `-3%`) | Chạy riêng một nhánh ứng viên chỉ dùng góc trực giao phẳng (`0° / 90°`, không shear) và so sánh trực tiếp trước khi đẩy vào Sparrow, loại bỏ nguy cơ ô nghiêng đè mất nghiệm trực giao tốt hơn | Thu hồi ngay 19 test thua V6 (+0,1% đến +0,2%) |

Với lộ trình V8 trên, bài toán hoàn toàn có thể đẩy tỉ lệ trung bình 1.000 test từ 80,10% lên vùng 83% đến 85,5% (với nhiều test chạm và vượt mốc 90%), đồng thời giữ nguyên 100% quy tắc đề thi (không lật gương, khe dao `>= 1 mm`, `< 120s`/test, chạy offline không nhận diện bộ test).

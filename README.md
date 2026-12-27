# Zalo Media Backup

Sao lưu ảnh, video, file và tin nhắn thoại của Zalo trên máy tính lên Google Drive, dọn bản cũ và khôi phục khi cần.

> Dự án cá nhân, không liên kết với Zalo, VNG hay Google. Đang thử nghiệm: hãy tự giữ thêm một bản sao trước khi dùng "Dọn máy".

| | macOS (chip Apple) | Windows 10/11 (64-bit) |
|---|---|---|
| Sao lưu, khôi phục | Có | Thử nghiệm |
| Dọn máy | Có | Đang khóa |
| Đổi nơi lưu trên Drive | Ngay trong app, nếu có Google Drive cho máy tính | Qua trình duyệt |
| Đã thử với dữ liệu Zalo thật | Có | **Chưa** |

Bản Windows đã qua bài thử tự động với dữ liệu mẫu, nhưng chưa ai chạy nó với Zalo thật. Nếu bạn thử, hãy [báo kết quả](../../issues).

## Tải bản cài

Chưa có bản phát hành chính thức. Bản build tự động nằm trong mục [Actions](../../actions/workflows/build.yml): mở lần chạy màu xanh mới nhất, kéo xuống **Artifacts** (cần đăng nhập GitHub). Các bản này chưa có chữ ký số nên máy sẽ cảnh báo, và **không kèm mã Google**, nên bạn cần làm bước dưới đây một lần.

### Tạo mã Google

1. Mở [Google Cloud Console](https://console.cloud.google.com/projectcreate) và tạo một dự án.
2. Mở [Google Drive API](https://console.cloud.google.com/apis/library/drive.googleapis.com), bấm **Enable**.
3. Mở [Google Auth Platform](https://console.cloud.google.com/auth/overview), bấm **Get started**, điền tên app và email, chọn **External**.
4. Vào **Audience**, bấm **Publish app**. Nếu để ở chế độ Testing, khoảng 7 ngày phải đăng nhập lại.
5. Vào **Clients**, bấm **Create client**, chọn **Desktop app**, rồi tải file JSON.

Giữ kỹ file này và đừng xóa client sau khi đã sao lưu: app chỉ thấy những bản sao lưu được tạo bằng chính client đó. Muốn dùng chung một kho trên nhiều máy thì mọi máy phải dùng cùng file JSON.

## Cách dùng

1. **Đăng nhập:** mở app. Nếu thấy nút **Chọn file mã Google**, hãy chọn file JSON ở trên. Sau đó bấm **Đăng nhập Google** và cho phép.
2. **Cất mã khôi phục:** app hiện một mã 20 ký tự. Lưu mã ở ngoài máy này. Mất cả mã lẫn máy thì không ai mở lại được bản sao lưu.
3. **Chọn nơi lưu (không bắt buộc):** bấm **Nơi lưu**, rồi **Chọn thư mục khác…**. App báo khi Google Drive xác nhận đã chuyển.
4. **Sao lưu:** chọn tài khoản Zalo và mốc thời gian, rồi bấm **Sao lưu**. Nên thử với tài khoản nhỏ nhất trước. Nếu bị ngắt giữa chừng, bấm lại để chạy tiếp phần còn thiếu.
5. **Khôi phục:** chọn khoảng tháng và loại file.
   - **Tải về thư mục khác** để lấy một bản ra xem. Nên thử cách này trước.
   - **Trả về Zalo** để đặt file về chỗ cũ. Cần thoát hẳn Zalo. File đang có không bị ghi đè.
6. **Dọn máy (chỉ macOS):** xóa vĩnh viễn file cũ khỏi máy, không qua Thùng rác. App chỉ xóa file có bản trên Drive và nội dung vẫn khớp mã băm. Sau đó bản trên Drive có thể là bản duy nhất, đừng xóa nó.

Trên Windows, app tự dò dữ liệu trong `AppData`. Nếu không thấy, bấm **Thư mục Zalo** và chọn thư mục có chứa `ZaloDownloads`.

## Lỗi thường gặp

- **Google báo ứng dụng chưa xác minh:** nếu đây là client của chính bạn, bấm Nâng cao rồi Tiếp tục.
- **403 access_denied:** client đang ở chế độ Testing. Thêm email của bạn vào Test users hoặc bấm Publish app.
- **Báo Drive API chưa bật:** làm lại bước 2 ở phần tạo mã Google.
- **Mac không cho mở app:** vào Cài đặt hệ thống, Quyền riêng tư & Bảo mật, bấm **Vẫn mở**.
- **Windows hiện SmartScreen:** bấm **More info**, rồi **Run anyway**. Chỉ làm vậy với bản tải từ repo này.

## Giới hạn hiện tại

- Chưa sao lưu cơ sở dữ liệu tin nhắn.
- Chưa xác nhận Zalo luôn hiện lại ảnh trong khung chat sau khi khôi phục.
- Khi khôi phục trên Windows, ký tự mà Windows cấm trong tên file được đổi thành `_`.

## Tự build

Cần Rust 1.90+, Node.js và [rclone](https://rclone.org/install/). macOS cần thêm Xcode Command Line Tools, Windows cần Visual Studio Build Tools (C++).

```sh
npm install
npm test
npm run build
```

Kết quả nằm trong `target/release/bundle/`.

- Muốn gắn sẵn mã Google, lưu file JSON thành `src-tauri/google-client.json` trước khi build. Git đã bỏ qua file này. Đừng chia sẻ bản build nếu không muốn người khác dùng client của bạn.
- Nếu cài rclone bằng Chocolatey hoặc Scoop, đặt biến `RCLONE` tới file `rclone.exe` gốc.
- Xem giao diện với dữ liệu giả: `node scripts/preview.mjs`, rồi mở http://localhost:4173 (thêm `?win` để xem bản Windows).

## Cấu trúc

- `core/`: quét, đóng gói, đối chiếu, dọn và khôi phục, kèm bài thử. Phần khác nhau giữa hai hệ máy nằm chủ yếu ở `core/src/sys.rs`
- `src-tauri/`: vỏ ứng dụng Tauri
- `ui/`: giao diện HTML/CSS/JS
- `.github/workflows/build.yml`: chạy bài thử và build trên cả hai hệ máy

App dùng [rclone](https://rclone.org) (giấy phép MIT) để tải lên và mã hóa.

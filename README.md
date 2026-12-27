# Zalo Media Backup

Ứng dụng Mac giúp sao lưu ảnh, video, file và tin nhắn thoại của Zalo lên Google Drive, dọn bản cũ trên máy và khôi phục khi cần.

> Dự án cá nhân, không liên kết với Zalo, VNG hay Google. Đang ở giai đoạn thử nghiệm: hãy tự giữ thêm một bản sao trước khi dùng "Dọn máy".

## App làm gì

- **Sao lưu:** gom media theo tài khoản và tháng, mã hóa rồi tải lên Drive. Mỗi gói được đọc lại và so mã băm trước khi tính là đã sao lưu.
- **Dọn máy:** chỉ xóa file có bản trên Drive và nội dung vẫn khớp mã băm. Phải thoát Zalo trước.
- **Khôi phục:** chọn tài khoản, khoảng tháng và loại file (ảnh, video, file, tin nhắn thoại), rồi trả file về đúng chỗ trong Zalo, hoặc xuất ra thư mục khác kèm đuôi file. Không ghi đè file đang có.

Khi đăng nhập lần đầu, app tạo một **mã khôi phục**. Mất cả mã lẫn máy đang dùng thì không mở lại được bản sao lưu.

## Giới hạn hiện tại

- Chỉ hỗ trợ macOS. Bản build theo chip của máy build.
- Chưa sao lưu cơ sở dữ liệu tin nhắn.
- Chưa xác nhận Zalo luôn hiện lại ảnh trong khung chat sau khi khôi phục.
- Quyền `drive.file` gắn với OAuth client. Đổi sang client khác thì app không thấy bản sao lưu cũ.

## Build

Cần Rust 1.90+, Node.js, Xcode Command Line Tools và rclone (`brew install rclone`).

1. Trong Google Cloud, bật Google Drive API và tạo OAuth client loại **Desktop app**.
2. Lưu file JSON tải về thành `src-tauri/google-client.json`. File này đã được git bỏ qua. Nó sẽ nằm trong app sau khi build, nên đừng chia sẻ bản build nếu không muốn người khác dùng client của bạn.
3. Chạy:

```sh
npm install
npm test
npm run build
```

Kết quả nằm trong `target/release/bundle/`. App chỉ được ký ad-hoc, chưa được Apple công chứng.

Xem giao diện với dữ liệu giả: `node scripts/preview.mjs`, rồi mở http://localhost:4173.

## Cấu trúc

- `core/`: quét, đóng gói, đối chiếu, dọn và khôi phục, kèm bài thử
- `src-tauri/`: vỏ ứng dụng Tauri
- `ui/`: giao diện HTML/CSS/JS

App dùng [rclone](https://rclone.org) (giấy phép MIT) để tải lên và mã hóa.

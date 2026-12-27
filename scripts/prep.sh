#!/bin/sh
# Đóng gói rclone vào app để máy khác không cần cài thêm gì.
set -e
T=$(rustc -vV | sed -n 's/host: //p')
R=$(command -v rclone) || { echo "Cần cài rclone trước: brew install rclone"; exit 1; }
mkdir -p src-tauri/binaries
cp -fL "$R" "src-tauri/binaries/rclone-$T"
chmod 755 "src-tauri/binaries/rclone-$T"

// Đóng gói rclone vào app để máy khác không cần cài thêm gì. Đặt RCLONE=<đường dẫn> để chỉ rõ file.
import { execFileSync } from "node:child_process";
import fs from "node:fs";
const win = process.platform === "win32", ext = win ? ".exe" : "";
const target = execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/^host: (.+)$/m)[1].trim();
let from = process.env.RCLONE;
if (!from) {
  try { from = execFileSync(win ? "where" : "which", ["rclone"], { encoding: "utf8" }).split(/\r?\n/)[0]; }
  catch { console.error("Cần cài rclone trước: https://rclone.org/install/"); process.exit(1); }
}
from = fs.realpathSync(from);
// Chocolatey và Scoop đặt một file nhỏ trỏ hộ trong PATH; chép file đó thì app không chạy được.
if (fs.statSync(from).size < 5e6) { console.error(`${from} không phải rclone thật. Đặt biến RCLONE tới file rclone${ext} gốc.`); process.exit(1); }
fs.mkdirSync("src-tauri/binaries", { recursive: true });
const to = `src-tauri/binaries/rclone-${target}${ext}`;
fs.rmSync(to, { force: true });
fs.copyFileSync(from, to);
fs.chmodSync(to, 0o755);

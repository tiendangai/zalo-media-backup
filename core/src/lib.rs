//! Lõi sao lưu: quét media Zalo, đóng gói tar, đẩy qua rclone, đối chiếu, dọn, khôi phục.
//!
//! Nguyên tắc an toàn: manifest của một gói chỉ được ghi SAU KHI đã đọc lại gói đó từ
//! kho và khớp mã băm. Không có manifest nghĩa là chưa sao lưu, nên không bao giờ bị xóa.

mod place;
mod remote;
mod scan;
pub mod sys;
mod transfer;

pub use place::Local;
pub use remote::Remote;
pub use scan::{overview, scan, Group, MonthStat, Overview};
pub use transfer::{backup, cleanup, restore, BackupReport, CleanReport, RestoreReport, Target};

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FileRec {
    /// Mọi đường dẫn (tương đối so với thư mục media) cùng trỏ tới một file.
    pub paths: Vec<String>,
    pub size: u64,
    pub mtime: i64,
    pub sha256: String,
}

impl FileRec {
    /// Loại nội dung, lấy theo thư mục của Zalo. File chỉ nằm trong `resource` là "other".
    pub fn kind(&self) -> &'static str {
        ["video", "picture", "voice", "file"].into_iter()
            .find(|k| self.paths.iter().any(|p| p.split('/').nth(2) == Some(k)))
            .unwrap_or("other")
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub id: String,
    pub account: String,
    pub month: String,
    pub tar_size: u64,
    pub tar_sha256: String,
    pub files: Vec<FileRec>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Progress {
    pub phase: &'static str,
    pub done: u64,
    pub total: u64,
    pub label: String,
}

/// Báo tiến độ và nhận lệnh dừng.
pub struct Ctx<'a> {
    pub cancel: &'a AtomicBool,
    pub report: &'a (dyn Fn(Progress) + Sync),
}

impl Ctx<'_> {
    pub fn check(&self) -> anyhow::Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            anyhow::bail!("Đã dừng theo yêu cầu");
        }
        Ok(())
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

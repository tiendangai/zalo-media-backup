//! Những chỗ macOS và Windows khác nhau.
use std::path::{Path, PathBuf};
use std::process::Command;

/// Lệnh chạy ngầm. Trên Windows, không cho hiện cửa sổ đen.
pub fn command(bin: impl AsRef<std::ffi::OsStr>) -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new(bin);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    c
}

/// ((ổ đĩa, mã file), số hard link)
#[cfg(unix)]
pub fn identity(p: &Path) -> std::io::Result<((u64, u64), u64)> {
    use std::os::unix::fs::MetadataExt;
    let m = p.symlink_metadata()?;
    Ok(((m.dev(), m.ino()), m.nlink()))
}
#[cfg(windows)]
pub fn identity(p: &Path) -> std::io::Result<((u64, u64), u64)> {
    let i = winapi_util::file::information(std::fs::File::open(p)?)?;
    Ok(((i.volume_serial_number(), i.file_index()), i.number_of_links()))
}

/// Zalo có đang chạy không. Không kiểm tra được thì coi như đang chạy, để không động vào file.
pub fn zalo_running() -> bool {
    #[cfg(windows)]
    {
        command("tasklist").args(["/FI", "IMAGENAME eq Zalo.exe", "/FO", "CSV", "/NH"]).output()
            .map(|o| !o.status.success() || String::from_utf8_lossy(&o.stdout).to_lowercase().contains("zalo.exe")).unwrap_or(true)
    }
    #[cfg(not(windows))]
    {
        command("/usr/bin/pgrep").args(["-f", "Zalo.app/Contents/MacOS/"]).output()
            .map(|o| o.status.code() != Some(1)).unwrap_or(true)
    }
}

/// Mở địa chỉ web bằng trình duyệt mặc định.
pub fn open_url(url: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    command("rundll32").args(["url.dll,FileProtocolHandler", url]).status()?;
    #[cfg(not(windows))]
    command("/usr/bin/open").arg(url).status()?;
    Ok(())
}

/// Thư mục media chứa `<số tài khoản>/ZaloDownloads`.
fn is_media(p: &Path) -> bool {
    std::fs::read_dir(p).into_iter().flatten().flatten().any(|e| {
        let n = e.file_name();
        let n = n.to_string_lossy();
        !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && e.path().join("ZaloDownloads").is_dir()
    })
}

/// Tìm thư mục media quanh `p`: ngay tại đó, ở các thư mục con quen thuộc, hoặc ở vài cấp cha.
pub fn find_media(p: &Path) -> Option<PathBuf> {
    ["", "media", "ZaloPC", "ZaloPC/media", "ZaloData", "ZaloData/media"].iter()
        .map(|s| if s.is_empty() { p.to_owned() } else { s.split('/').fold(p.to_owned(), |a, x| a.join(x)) })
        .chain(p.ancestors().skip(1).take(3).map(Path::to_owned))
        .find(|x| is_media(x))
}

/// Windows cấm một số ký tự và tên file mà macOS cho phép (dấu `:` còn ghi nhầm vào luồng ẩn của NTFS).
pub(crate) fn windows_name(rel: &str) -> String {
    rel.split('/').map(|s| {
        let mut n: String = s.chars().map(|c| if c < ' ' || "<>:\"|?*\\".contains(c) { '_' } else { c }).collect();
        if n.ends_with(['.', ' ']) { n.pop(); n.push('_'); }
        let stem = n.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
            || (stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.as_bytes()[3].is_ascii_digit());
        if device { n.insert(0, '_'); }
        n
    }).collect::<Vec<_>>().join("/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_media_from_nearby_folders() {
        let t = tempfile::tempdir().unwrap();
        let media = t.path().join("ZaloPC").join("media");
        std::fs::create_dir_all(media.join("123").join("ZaloDownloads").join("video")).unwrap();
        for p in [t.path().to_owned(), t.path().join("ZaloPC"), media.clone(), media.join("123").join("ZaloDownloads")] {
            assert_eq!(find_media(&p), Some(media.clone()), "{p:?}");
        }
        assert_eq!(find_media(&t.path().join("khong-co")), None);
    }

    #[test]
    fn names_are_safe_on_windows() {
        assert_eq!(windows_name("1/báo cáo.docx"), "1/báo cáo.docx");
        assert_eq!(windows_name("a:b/c?.txt/nul.txt/x. /COM1"), "a_b/c_.txt/_nul.txt/x._/_COM1");
        assert_eq!(windows_name("common.txt"), "common.txt");
    }
}

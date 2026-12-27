//! Đổi nơi lưu bằng ứng dụng Google Drive cài trên máy: tìm thư mục kho theo ID rồi chuyển nó.
use crate::{Ctx, Remote};
use anyhow::{bail, ensure, Context, Result};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[cfg(unix)]
const ID_ATTR: &str = "com.google.drivefs.item-id#S";

/// Ứng dụng Google Drive trên Windows không cho đọc ID theo cách này, nên ở đó app dùng trình duyệt.
#[cfg(windows)]
fn drive_id(_: &Path) -> Option<String> { None }
#[cfg(unix)]
fn drive_id(p: &Path) -> Option<String> {
    String::from_utf8(xattr::get(p, ID_ATTR).ok()??).ok()
}

/// Vị trí kho trên ổ Google Drive của máy.
#[derive(Clone, Debug, PartialEq)]
pub struct Local {
    /// Thư mục "My Drive" của tài khoản chứa kho.
    pub mount: PathBuf,
    pub path: PathBuf,
}

impl Local {
    /// Dạng dễ đọc: My Drive › Sao lưu › KhoChat
    pub fn display(&self) -> String {
        let base = self.mount.parent().unwrap_or(&self.mount);
        let rel = self.path.strip_prefix(base).unwrap_or(&self.path);
        rel.iter().map(|x| x.to_string_lossy()).collect::<Vec<_>>().join(" › ")
    }
}

/// Tìm theo từng tầng, từ ngoài vào trong: Drive lớn mà đi sâu trước thì rất lâu.
fn locate(cloud: &Path, email: &str, id: &str) -> Option<Local> {
    let start = Instant::now();
    let subdirs = |p: &Path| -> Vec<PathBuf> {
        std::fs::read_dir(p).into_iter().flatten().flatten()
            .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()) && !e.file_name().to_string_lossy().starts_with('.'))
            .map(|e| e.path()).collect()
    };
    let account = cloud.join(format!("GoogleDrive-{email}"));
    let mut level: Vec<(PathBuf, PathBuf)> = subdirs(&account).into_iter().map(|m| (m.clone(), m)).collect();
    while !level.is_empty() {
        let mut next = Vec::new();
        for (mount, dir) in level {
            if start.elapsed() > Duration::from_secs(20) { return None; }
            for d in subdirs(&dir) {
                if drive_id(&d).as_deref() == Some(id) { return Some(Local { mount, path: d }); }
                next.push((mount.clone(), d));
            }
        }
        level = next;
    }
    None
}

/// Chuyển kho vào `dest`; trả về vị trí mới. Không gộp và không ghi đè.
fn shift(from: &Local, dest: &Path) -> Result<Local> {
    let (mount, dest, src) = (from.mount.canonicalize()?, dest.canonicalize()?, from.path.canonicalize()?);
    ensure!(dest.starts_with(&mount), "Hãy chọn thư mục nằm trong Google Drive đang chứa bản sao lưu");
    ensure!(!dest.starts_with(&src), "Không thể đặt thư mục sao lưu vào bên trong chính nó");
    ensure!(Some(dest.as_path()) != src.parent(), "Bản sao lưu đang nằm sẵn trong thư mục này");
    let to = dest.join(src.file_name().context("Đường dẫn lạ")?);
    ensure!(to.symlink_metadata().is_err(), "Thư mục đó đã có sẵn một mục trùng tên");
    std::fs::rename(&src, &to).context("Không chuyển được thư mục")?;
    Ok(Local { mount, path: to })
}

impl Remote {
    fn place_file(&self) -> PathBuf { self.dir.join("place.json") }

    fn save_place(&self, l: &Local) {
        if let Ok(b) = serde_json::to_vec(&(&l.mount, &l.path)) { let _ = std::fs::write(self.place_file(), b); }
    }

    /// Vị trí đã biết từ lần trước, chỉ dùng khi nó vẫn đúng ID.
    pub fn known_place(&self) -> Option<Local> {
        let (mount, path) = serde_json::from_slice(&std::fs::read(self.place_file()).ok()?).ok()?;
        let l = Local { mount, path };
        (drive_id(&l.path)? == self.folder_id()?).then_some(l)
    }

    /// `None` nếu máy này không cài Google Drive đúng tài khoản.
    pub fn find_place(&self, cloud: &Path) -> Option<Local> {
        if cfg!(windows) { return None; }
        let l = self.known_place().or_else(|| {
            let v = self.drive_api("about", &[("fields", "user(emailAddress)")]).ok()?;
            locate(cloud, v["user"]["emailAddress"].as_str()?, &self.folder_id()?)
        })?;
        self.save_place(&l);
        Some(l)
    }

    /// Thư mục cha hiện tại theo Google, dùng để biết kho đã chuyển hay chưa.
    pub fn parent_id(&self) -> Result<String> {
        let id = self.folder_id().context("Chưa có kho")?;
        let v = self.drive_api(&format!("files/{id}"), &[("fields", "parents")])?;
        Ok(v["parents"][0].as_str().unwrap_or_default().to_owned())
    }

    /// Chuyển kho rồi chờ Google xác nhận. `false` nghĩa là đã chuyển trên máy nhưng Drive chưa đồng bộ xong.
    pub fn move_place(&self, from: &Local, dest: &Path, ctx: &Ctx) -> Result<(Local, bool)> {
        let before = self.parent_id()?;
        let now = shift(from, dest)?;
        self.save_place(&now);
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(60) {
            if ctx.check().is_err() { break; }
            match self.parent_id() {
                Ok(p) if p != before => return Ok((now, true)),
                _ => std::thread::sleep(Duration::from_secs(2)),
            }
        }
        if !now.path.exists() { bail!("Google Drive đã hoàn tác việc chuyển thư mục"); }
        Ok((now, false))
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn finds_by_id_and_moves_safely() {
        let t = tempfile::tempdir().unwrap();
        let mount = t.path().canonicalize().unwrap().join("GoogleDrive-a@b.c/My Drive");
        for d in ["Kho", "Khác/Kho", "Đích", "Bận/Kho"] { fs::create_dir_all(mount.join(d)).unwrap(); }
        fs::write(mount.join("Kho/x"), b"1").unwrap();
        xattr::set(mount.join("Kho"), ID_ATTR, b"ID1").unwrap();
        xattr::set(mount.join("Khác/Kho"), ID_ATTR, b"ID2").unwrap();
        let cloud = t.path().canonicalize().unwrap();
        assert!(locate(&cloud, "a@b.c", "ID9").is_none());
        let l = locate(&cloud, "a@b.c", "ID1").unwrap();
        assert_eq!(l.path, mount.join("Kho"));
        for bad in [mount.join("Kho"), mount.clone(), mount.join("Bận"), cloud.clone()] {
            assert!(shift(&l, &bad).is_err(), "{bad:?}");
        }
        assert!(mount.join("Kho/x").exists());
        let n = shift(&l, &mount.join("Đích")).unwrap();
        assert_eq!(n.display(), "My Drive › Đích › Kho");
        assert!(mount.join("Đích/Kho/x").exists() && !mount.join("Kho").exists());
        assert_eq!(locate(&cloud, "a@b.c", "ID1").unwrap(), n);
    }
}

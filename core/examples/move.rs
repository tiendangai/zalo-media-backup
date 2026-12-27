//! Thử chuyển kho thật: move <app-data-dir> <rclone> <CloudStorage> <tên thư mục đích trong My Drive>
use backup_core::*;
use std::{path::PathBuf, sync::atomic::AtomicBool};
fn main() -> anyhow::Result<()> {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let r = Remote { bin: a[1].clone(), dir: a[0].clone() };
    let from = r.find_place(&a[2]).ok_or_else(|| anyhow::anyhow!("không thấy trên máy"))?;
    println!("từ  {}", from.display());
    let stop = AtomicBool::new(false);
    let (now, ok) = r.move_place(&from, &from.mount.join(&a[3]), &Ctx { cancel: &stop, report: &|_| {} })?;
    println!("đến {} | Google xác nhận: {ok}", now.display());
    Ok(())
}

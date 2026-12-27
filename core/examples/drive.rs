//! Thử thật trên Drive bằng một bản media nhỏ: drive <media-copy> <app-data-dir> <rclone>
use backup_core::*;
use std::{path::PathBuf, sync::atomic::AtomicBool};
fn main() -> anyhow::Result<()> {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let r = Remote { bin: a[2].clone(), dir: a[1].clone() };
    println!("folder {:?}", r.folder()?.0);
    r.sync()?;
    println!("quota ok {}, manifests {}, code ok {}", r.quota()?.0.is_some(), r.manifests()?.len(), r.recovery_code()?.len() == 24);
    if a[0].is_dir() {
        let stop = AtomicBool::new(false);
        let c = Ctx { cancel: &stop, report: &|_| {} };
        let acc: Vec<String> = overview(&a[0], &[])?.accounts.into_keys().collect();
        println!("{:?}", backup(&a[0], &r, &acc, "2099-12", &c)?);
    }
    Ok(())
}

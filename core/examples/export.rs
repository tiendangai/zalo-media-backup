//! Tải thử một phần kho thật ra thư mục khác: export <rclone> <config> <đích> <tài khoản> <tháng> <loại,...>
use backup_core::*;
use std::sync::atomic::AtomicBool;
fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let r = Remote { bin: a[0].clone().into(), dir: a[1].clone().into() };
    let kinds: Vec<String> = a[5].split(',').map(Into::into).collect();
    let c = Ctx { cancel: &AtomicBool::new(false), report: &|_| {} };
    println!("{:?}", restore(&r, &[a[3].clone()], &[a[4].clone()], &kinds, &Target::Export(a[2].clone().into()), &c)?);
    Ok(())
}

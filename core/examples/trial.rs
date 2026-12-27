//! Thử sao lưu -> dọn -> khôi phục trên một BẢN SAO: trial <media-copy> <thư mục nháp>
use backup_core::*;
use std::{path::PathBuf, sync::atomic::AtomicBool};
fn main() -> anyhow::Result<()> {
    let a: Vec<PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    anyhow::ensure!(!a[0].to_string_lossy().contains("Application Support/ZaloData"), "chỉ chạy trên bản sao");
    let r = Remote { bin: "rclone".into(), dir: a[1].join("conf") };
    r.open_vault(a[1].join("store").to_str().unwrap(), "ABCD-EFGH-JKMN-PQRS-TVWX")?;
    let stop = AtomicBool::new(false);
    let c = Ctx { cancel: &stop, report: &|_| {} };
    let acc: Vec<String> = overview(&a[0], &[])?.accounts.into_keys().collect();
    println!("{:?}", backup(&a[0], &r, &acc, "2099-12", &c)?);
    println!("{:?}", cleanup(&a[0], &r, &acc, "2099-12", &c)?);
    let months: Vec<String> = r.manifests()?.into_iter().map(|m| m.month).collect();
    println!("{:?}", restore(&r, &acc, &months, &[], &Target::InPlace(a[0].clone()), &c)?);
    println!("{:?}", restore(&r, &acc, &months, &[], &Target::Export(a[1].join("xuat")), &c)?);
    Ok(())
}

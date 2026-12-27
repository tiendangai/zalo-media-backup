use backup_core::*;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const ACC: &str = "100000000000000001";
const PASS: &str = "ABCD-EFGH-JKMN-PQRS-TVWX";

struct Env { tmp: tempfile::TempDir, root: PathBuf, remote: Remote }

fn bin() -> PathBuf {
    std::env::var_os("RCLONE").map(PathBuf::from).unwrap_or_else(|| "rclone".into())
}

fn put(root: &Path, rel: &str, data: &[u8], t: i64) {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, data).unwrap();
    filetime::set_file_mtime(&p, filetime::FileTime::from_unix_time(t, 0)).unwrap();
}

fn env() -> Env {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media");
    let z = format!("{ACC}/ZaloDownloads");
    let old = 1_700_000_000; // 2023-11
    put(&root, &format!("{z}/video/group/clip"), &[7u8; 300_000], old);
    fs::create_dir_all(root.join(format!("{z}/resource/x"))).unwrap();
    fs::hard_link(root.join(format!("{z}/video/group/clip")), root.join(format!("{z}/resource/x/abc"))).unwrap();
    put(&root, &format!("{z}/picture/ảnh đẹp"), b"\xFF\xD8\xFFjpegdata", old);
    let long = "d".repeat(120);
    put(&root, &format!("{z}/file/{long}/báo cáo.docx"), b"PK docx", old + 86400 * 40);
    put(&root, &format!("{z}/file/new.txt"), b"moi", 1_790_000_000);
    put(&root, &format!("{z}/Cache/skip"), b"cache", old);
    let remote = Remote { bin: bin(), dir: tmp.path().join("conf") };
    let store = tmp.path().join("store");
    remote.open_vault(store.to_str().unwrap(), PASS).unwrap();
    Env { root, remote, tmp }
}

fn snap(root: &Path) -> BTreeMap<String, (Vec<u8>, i64, u64)> {
    let mut m = BTreeMap::new();
    for e in walkdir::WalkDir::new(root) {
        let e = e.unwrap();
        if e.file_type().is_file() {
            let x = e.metadata().unwrap();
            m.insert(e.path().strip_prefix(root).unwrap().to_str().unwrap().replace('\\', "/"), (fs::read(e.path()).unwrap(), filetime::FileTime::from_last_modification_time(&x).unix_seconds(), sys::identity(e.path()).unwrap().1));
        }
    }
    m
}

fn run<T>(f: impl FnOnce(&Ctx) -> T) -> T {
    f(&Ctx { cancel: &AtomicBool::new(false), report: &|p| assert!(p.done <= p.total, "{p:?}") })
}
fn acc() -> Vec<String> { vec![ACC.into()] }
fn data_files(e: &Env) -> Vec<PathBuf> {
    walkdir::WalkDir::new(e.tmp.path().join("store")).into_iter().map(|x| x.unwrap())
        .filter(|x| x.file_type().is_file() && x.metadata().unwrap().len() > 100_000).map(|x| x.into_path()).collect()
}

#[test]
fn full_roundtrip() {
    let e = env();
    let before = snap(&e.root);
    let r = run(|c| backup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap();
    assert_eq!((r.files, r.parts), (3, 2));
    assert_eq!(snap(&e.root), before, "sao lưu không được đổi dữ liệu gốc");
    // chạy lại: không gửi gì thêm
    assert_eq!(run(|c| backup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap().parts, 0);

    let r = run(|c| cleanup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap();
    assert_eq!((r.files, r.skipped), (3, 0));
    let left: Vec<_> = snap(&e.root).into_keys().collect();
    assert_eq!(left, [format!("{ACC}/ZaloDownloads/Cache/skip"), format!("{ACC}/ZaloDownloads/file/new.txt")]);
    let o = overview(&e.root, &e.remote.manifests().unwrap()).unwrap();
    assert!(o.accounts[ACC]["2023-11"].remote > 300_000);

    // máy khác: chỉ có mật khẩu và kho
    let other = Remote { bin: bin(), dir: e.tmp.path().join("conf2") };
    other.open_vault(e.tmp.path().join("store").to_str().unwrap(), PASS).unwrap();
    let months: Vec<String> = other.manifests().unwrap().into_iter().map(|m| m.month).collect();
    let r = run(|c| restore(&other, &acc(), &months, &[], &Target::InPlace(e.root.clone()), c)).unwrap();
    assert_eq!(r.files, 3);
    assert_eq!(snap(&e.root), before, "khôi phục phải giống hệt, gồm cả hard link và thời gian");

    let out = e.tmp.path().join("xuat");
    run(|c| restore(&other, &acc(), &months, &[], &Target::Export(out.clone()), c)).unwrap();
    let names: Vec<_> = snap(&out).into_keys().collect();
    assert!(names.iter().any(|n| n.ends_with("ảnh đẹp.jpg")) && names.iter().any(|n| n.ends_with("báo cáo.docx")), "{names:?}");
}

#[test]
fn wrong_password_is_rejected() {
    let e = env();
    let other = Remote { bin: bin(), dir: e.tmp.path().join("conf2") };
    assert!(other.open_vault(e.tmp.path().join("store").to_str().unwrap(), "0000-1111-2222-3333-4444").is_err());
    assert!(!other.connected());
    let store = e.tmp.path().join("store");
    // Máy mới gặp kho cũ: phải hỏi mã, rồi nhận mã gõ thường không gạch.
    assert!(other.start_vault(store.to_str().unwrap()).unwrap().is_none());
    other.open_vault(store.to_str().unwrap(), "abcdefghjkmnpqrstvwx").unwrap();
    assert_eq!(other.recovery_code().unwrap(), PASS);
}

#[test]
fn new_vault_makes_a_code_that_survives_relogin() {
    let tmp = tempfile::tempdir().unwrap();
    let store = tmp.path().join("store");
    let r = Remote { bin: bin(), dir: tmp.path().join("conf") };
    let code = r.start_vault(store.to_str().unwrap()).unwrap().unwrap();
    assert_eq!(code.len(), 24);
    assert_eq!(r.start_vault(store.to_str().unwrap()).unwrap().unwrap(), code);
    let other = Remote { bin: bin(), dir: tmp.path().join("conf2") };
    other.open_vault(store.to_str().unwrap(), &code).unwrap();
}

#[test]
fn never_deletes_what_is_not_backed_up() {
    let e = env();
    let before = snap(&e.root);
    let r = run(|c| cleanup(&e.root, &e.remote, &acc(), "2024-12", c));
    assert!(r.is_err() || r.unwrap().files == 0);
    assert_eq!(snap(&e.root), before);

    run(|c| backup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap();
    // đổi nội dung nhưng giữ nguyên cỡ và thời gian: chỉ mã băm phát hiện được
    let rel = format!("{ACC}/ZaloDownloads/video/group/clip");
    put(&e.root, &rel, &[9u8; 300_000], 1_700_000_000);
    let r = run(|c| cleanup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap();
    assert_eq!((r.files, r.skipped), (2, 1));
    assert!(e.root.join(rel).exists());
}

#[test]
fn missing_or_truncated_archive_blocks_cleanup() {
    let e = env();
    run(|c| backup(&e.root, &e.remote, &acc(), "2023-11", c)).unwrap();
    let f = data_files(&e).pop().unwrap();
    let d = fs::read(&f).unwrap();
    fs::write(&f, &d[..d.len() - 70_000]).unwrap();
    assert_eq!(run(|c| cleanup(&e.root, &e.remote, &acc(), "2023-11", c)).unwrap().files, 0);
    fs::remove_file(&f).unwrap();
    assert_eq!(run(|c| cleanup(&e.root, &e.remote, &acc(), "2023-11", c)).unwrap().files, 0);
}

#[test]
fn corrupt_archive_fails_restore_and_never_overwrites() {
    let e = env();
    run(|c| backup(&e.root, &e.remote, &acc(), "2023-11", c)).unwrap();
    run(|c| cleanup(&e.root, &e.remote, &acc(), "2023-11", c)).unwrap();
    let rel = format!("{ACC}/ZaloDownloads/picture/ảnh đẹp");
    put(&e.root, &rel, b"file khac", 5);
    let months = vec!["2023-11".to_string()];
    run(|c| restore(&e.remote, &acc(), &months, &[], &Target::InPlace(e.root.clone()), c)).unwrap();
    assert_eq!(fs::read(e.root.join(&rel)).unwrap(), b"file khac");

    let f = data_files(&e).pop().unwrap();
    let mut d = fs::read(&f).unwrap();
    let mid = d.len() / 2;
    d[mid] ^= 1;
    fs::write(&f, d).unwrap();
    let out = e.tmp.path().join("xuat");
    assert!(run(|c| restore(&e.remote, &acc(), &months, &[], &Target::Export(out.clone()), c)).is_err());
    assert!(!out.join(".khochat-tmp").exists());
}

#[test]
fn cancel_leaves_no_manifest() {
    let e = env();
    let stop = AtomicBool::new(false);
    let ctx = Ctx { cancel: &stop, report: &|_| stop.store(true, Ordering::Relaxed) };
    assert!(backup(&e.root, &e.remote, &acc(), "2024-12", &ctx).is_err());
    assert!(e.remote.manifests().unwrap().is_empty());
    assert_eq!(run(|c| backup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap().files, 3);
}

#[test]
fn restore_only_chosen_kind_and_month() {
    let e = env();
    run(|c| backup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap();
    let before = snap(&e.root);
    run(|c| cleanup(&e.root, &e.remote, &acc(), "2024-12", c)).unwrap();
    let o = overview(&e.root, &e.remote.manifests().unwrap()).unwrap();
    assert_eq!(o.vault[ACC]["2023-11"]["video"], (300_000, 300_000));
    let get = |months: &[&str], kinds: &[&str]| {
        let v = |x: &[&str]| x.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        run(|c| restore(&e.remote, &acc(), &v(months), &v(kinds), &Target::InPlace(e.root.clone()), c)).unwrap().files
    };
    let has = |s: &str| e.root.join(ACC).join("ZaloDownloads").join(s).exists();
    assert_eq!(get(&["2023-11"], &["file", "voice"]), 0, "tháng này không có file tài liệu");
    assert_eq!(get(&["2023-11"], &["picture"]), 1);
    assert!(has("picture/ảnh đẹp") && !has("video/group/clip") && !has("resource/x/abc"));
    assert_eq!(get(&["2023-11"], &["video"]), 1);
    assert!(has("video/group/clip") && has("resource/x/abc"), "trả lại đủ mọi hard link");
    assert_eq!(get(&["2023-12"], &["file"]), 1);
    assert_eq!(snap(&e.root), before);
}

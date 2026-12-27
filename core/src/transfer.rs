use crate::remote::{data_path, Remote};
use crate::scan::{mtime, scan, Group, Index};
use crate::{hex, Ctx, FileRec, Manifest, Progress};
use anyhow::{bail, ensure, Context, Result};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{BufReader, Read, Write};
use std::path::{Component, Path, PathBuf};

const PART: u64 = 512 * 1024 * 1024;

#[derive(Default, Debug, Serialize)]
pub struct BackupReport { pub files: u64, pub bytes: u64, pub parts: u64 }
#[derive(Default, Debug, Serialize)]
pub struct CleanReport { pub files: u64, pub bytes: u64, pub skipped: u64 }
#[derive(Default, Debug, Serialize)]
pub struct RestoreReport { pub files: u64, pub bytes: u64, pub existing: u64 }

pub enum Target {
    /// Trả về đúng chỗ trong thư mục media của Zalo.
    InPlace(PathBuf),
    /// Xuất ra thư mục thường, thêm đuôi file để mở được.
    Export(PathBuf),
}

/// Đếm và băm mọi byte đi qua, đồng thời báo tiến độ và nghe lệnh dừng.
struct Tap<'a, T> {
    inner: T,
    hash: Sha256,
    n: u64,
    on: &'a mut dyn FnMut(u64) -> Result<()>,
}
impl<'a, T> Tap<'a, T> {
    fn new(inner: T, on: &'a mut dyn FnMut(u64) -> Result<()>) -> Self {
        Self { inner, hash: Sha256::new(), n: 0, on }
    }
    fn add(&mut self, b: &[u8]) -> std::io::Result<()> {
        self.hash.update(b);
        self.n += b.len() as u64;
        (self.on)(b.len() as u64).map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))
    }
    fn digest(self) -> (String, u64) { (hex(&self.hash.finalize()), self.n) }
}
impl<T: Read> Read for Tap<'_, T> {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        let n = self.inner.read(b)?;
        self.add(&b[..n])?;
        Ok(n)
    }
}
impl<T: Write> Write for Tap<'_, T> {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        let n = self.inner.write(b)?;
        self.add(&b[..n])?;
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> { self.inner.flush() }
}

fn split(groups: Vec<Group>) -> Vec<Vec<Group>> {
    let mut parts: Vec<Vec<Group>> = Vec::new();
    let mut size = 0;
    for g in groups {
        let fits = parts.last().and_then(|p| p.last())
            .is_some_and(|l| l.account == g.account && l.month == g.month && size + g.size <= PART);
        if !fits {
            parts.push(Vec::new());
            size = 0;
        }
        size += g.size;
        parts.last_mut().unwrap().push(g);
    }
    parts
}

fn part_id(p: &[Group]) -> String {
    let mut h = Sha256::new();
    for g in p {
        for path in &g.paths {
            h.update(path.as_bytes());
            h.update([0]);
        }
        h.update(g.size.to_le_bytes());
        h.update(g.mtime.to_le_bytes());
    }
    format!("{}-{}-{}", p[0].account, p[0].month, &hex(&h.finalize())[..12])
}

/// Sao lưu mọi file thuộc `accounts` có tháng <= `until` mà kho chưa có.
/// Chạy lại sau khi đứt mạng sẽ bỏ qua các gói đã đối chiếu xong.
pub fn backup(root: &Path, remote: &Remote, accounts: &[String], until: &str, ctx: &Ctx) -> Result<BackupReport> {
    remote.sync()?;
    let manifests = remote.manifests()?;
    let index = Index::new(&manifests);
    let (groups, _) = scan(root)?;
    let todo: Vec<Group> = groups.into_iter()
        .filter(|g| accounts.contains(&g.account) && g.month.as_str() <= until && !index.has(g))
        .collect();
    let total: u64 = todo.iter().map(|g| g.size).sum();
    if let Ok((Some(free), _)) = remote.quota() {
        ensure!(free > total + total / 50, "Drive chỉ còn trống {:.1} GB, cần {:.1} GB", free as f64 / 1e9, total as f64 / 1e9);
    }
    let mut rep = BackupReport::default();
    // Mỗi byte đi hai lượt: tải lên và đọc lại để đối chiếu.
    let mut done = 0;
    for part in split(todo) {
        let size: u64 = part.iter().map(|g| g.size).sum();
        let mut attempt = 0;
        let manifest = loop {
            ctx.check()?;
            attempt += 1;
            match send_part(root, remote, &part, done, total * 2, ctx) {
                Ok(m) => break m,
                Err(e) => {
                    ctx.check()?;
                    if attempt == 3 { return Err(e); }
                    std::thread::sleep(std::time::Duration::from_secs(2 * attempt));
                }
            }
        };
        remote.save_manifest(&manifest)?;
        done += size * 2;
        rep.parts += 1;
        rep.files += part.len() as u64;
        rep.bytes += size;
    }
    Ok(rep)
}

fn send_part(root: &Path, remote: &Remote, part: &[Group], base: u64, total: u64, ctx: &Ctx) -> Result<Manifest> {
    let id = part_id(part);
    let label = part[0].month.clone();
    let mut done = base;
    let mut files = Vec::with_capacity(part.len());

    let mut proc = remote.spawn(&["rcat", "--streaming-upload-cutoff", "0", "--drive-chunk-size", "32M", &data_path(&id)], true)?;
    let stdin = proc.child.stdin.take().unwrap();
    let mut tick = |n: u64| {
        done += n;
        (ctx.report)(Progress { phase: "upload", done: done.min(total), total, label: label.clone() });
        ctx.check()
    };
    let packed = (|| -> Result<(String, u64)> {
        let mut tar = tar::Builder::new(Tap::new(stdin, &mut tick));
        for g in part {
            let src = root.join(&g.paths[0]);
            let f = File::open(&src).with_context(|| format!("Không đọc được {}", g.paths[0]))?;
            let mut h = tar::Header::new_gnu();
            h.set_size(g.size);
            h.set_mode(0o644);
            h.set_mtime(g.mtime.max(0) as u64);
            let mut quiet = |_| Ok(());
            let mut r = Tap::new(BufReader::with_capacity(1 << 18, f).take(g.size), &mut quiet);
            tar.append_data(&mut h, &g.paths[0], &mut r)?;
            let (sha256, n) = r.digest();
            let now = fs::metadata(&src)?;
            ensure!(n == g.size && now.len() == g.size && mtime(&now) == g.mtime, "File đổi trong lúc sao lưu: {}", g.paths[0]);
            for link in &g.paths[1..] {
                let mut h = tar::Header::new_gnu();
                h.set_entry_type(tar::EntryType::Link);
                h.set_size(0);
                h.set_mode(0o644);
                tar.append_link(&mut h, link, &g.paths[0])?;
            }
            files.push(FileRec { paths: g.paths.clone(), size: g.size, mtime: g.mtime, sha256 });
        }
        // Lỗi ở trên sẽ bỏ `proc` trước khi rclone kịp chốt file; xem Proc::drop.
        Ok(tar.into_inner()?.digest())
    })();
    let (tar_sha256, tar_size) = match packed {
        Ok(v) => { proc.finish()?; v }
        Err(e) => {
            // Ống đứt thường do rclone chết trước; lỗi của nó mới có ích.
            let broken = e.chain().any(|x| x.downcast_ref::<std::io::Error>().is_some_and(|x| x.kind() == std::io::ErrorKind::BrokenPipe));
            if broken || e.to_string().contains("Broken pipe") { proc.finish()?; }
            return Err(e);
        }
    };

    let size: u64 = part.iter().map(|g| g.size).sum();
    let mut done = base + size;
    let mut tick = |n: u64| {
        done += n;
        (ctx.report)(Progress { phase: "verify", done: done.min(total), total, label: label.clone() });
        ctx.check()
    };
    let mut proc = remote.spawn(&["cat", &data_path(&id)], false)?;
    let mut r = Tap::new(proc.child.stdout.take().unwrap(), &mut tick);
    std::io::copy(&mut r, &mut std::io::sink())?;
    let got = r.digest();
    proc.finish()?;
    ensure!(got == (tar_sha256.clone(), tar_size), "Bản trên Drive không khớp bản gốc");
    Ok(Manifest { version: 1, id, account: part[0].account.clone(), month: part[0].month.clone(), tar_size, tar_sha256, files })
}

fn hash_file(p: &Path, on: &mut dyn FnMut(u64) -> Result<()>) -> Result<String> {
    let mut r = Tap::new(BufReader::with_capacity(1 << 18, File::open(p)?), on);
    std::io::copy(&mut r, &mut std::io::sink())?;
    Ok(r.digest().0)
}

/// Xóa vĩnh viễn file cũ trên máy, chỉ khi gói còn trong kho và nội dung vẫn trùng mã băm.
pub fn cleanup(root: &Path, remote: &Remote, accounts: &[String], until: &str, ctx: &Ctx) -> Result<CleanReport> {
    remote.sync()?;
    let manifests = remote.manifests()?;
    let stored = remote.stored()?;
    let mut known: HashMap<&str, &FileRec> = HashMap::new();
    for m in &manifests {
        if stored.get(&format!("{}.tar", m.id)) == Some(&m.tar_size) {
            for f in &m.files {
                for p in &f.paths { known.insert(p, f); }
            }
        }
    }
    let (groups, _) = scan(root)?;
    let todo: Vec<Group> = groups.into_iter()
        .filter(|g| accounts.contains(&g.account) && g.month.as_str() <= until).collect();
    let total: u64 = todo.iter().map(|g| g.size).sum();
    let mut done = 0;
    let mut rep = CleanReport::default();
    for g in todo {
        ctx.check()?;
        let start = done;
        let rec = known.get(g.paths[0].as_str()).copied().filter(|f| {
            f.size == g.size && f.mtime == g.mtime && g.nlink == g.paths.len() as u64
                && g.paths.iter().all(|p| f.paths.contains(p))
        });
        let same = match rec {
            None => false,
            Some(f) => {
                let mut tick = |n: u64| {
                    done += n;
                    (ctx.report)(Progress { phase: "clean", done, total, label: g.month.clone() });
                    ctx.check()
                };
                let hash = hash_file(&root.join(&g.paths[0]), &mut tick);
                ctx.check()?;
                hash.is_ok_and(|h| h == f.sha256)
            }
        };
        done = start + g.size;
        if !same {
            rep.skipped += 1;
            continue;
        }
        for p in &g.paths {
            fs::remove_file(root.join(p)).with_context(|| format!("Không xóa được {p}"))?;
        }
        rep.files += 1;
        rep.bytes += g.size;
    }
    Ok(rep)
}

fn safe(rel: &str) -> bool {
    !rel.is_empty() && Path::new(rel).components().all(|c| matches!(c, Component::Normal(_)))
}

/// Tạo thư mục cha và chắc chắn nó không trỏ ra ngoài `root` qua symlink.
fn parent_in(root: &Path, rel: &str) -> Result<PathBuf> {
    let dst = if cfg!(windows) { root.join(crate::sys::windows_name(rel)) } else { root.join(rel) };
    let parent = dst.parent().unwrap();
    fs::create_dir_all(parent)?;
    ensure!(parent.canonicalize()?.starts_with(root.canonicalize()?), "Đường dẫn ra ngoài thư mục đích");
    Ok(dst)
}

fn ext(head: &[u8]) -> &'static str {
    match head {
        [0xFF, 0xD8, 0xFF, ..] => "jpg",
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [0xFF, 0x0A, ..] | [0, 0, 0, 0x0C, b'J', b'X', b'L', ..] => "jxl",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [_, _, _, _, b'f', b't', b'y', b'p', b'h', b'e', b'i', ..] => "heic",
        [_, _, _, _, b'f', b't', b'y', b'p', b'M', b'4', b'A', ..] => "m4a",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "mp4",
        [b'%', b'P', b'D', b'F', ..] => "pdf",
        [0xFF, 0xF1 | 0xF9, ..] => "aac",
        [b'I', b'D', b'3', ..] => "mp3",
        _ => "",
    }
}

/// `kinds` rỗng nghĩa là mọi loại.
pub fn restore(remote: &Remote, accounts: &[String], months: &[String], kinds: &[String], target: &Target, ctx: &Ctx) -> Result<RestoreReport> {
    remote.sync()?;
    let dest = match target { Target::InPlace(p) | Target::Export(p) => p };
    fs::create_dir_all(dest)?;
    let wanted = |f: &FileRec| kinds.is_empty() || kinds.iter().any(|k| k == f.kind());
    let list: Vec<Manifest> = remote.manifests()?.into_iter()
        .filter(|m| accounts.contains(&m.account) && months.contains(&m.month))
        .filter(|m| m.files.iter().any(wanted)).collect();
    let total = list.iter().map(|m| m.tar_size).sum();
    let mut rep = RestoreReport::default();
    let mut done = 0;
    for m in &list {
        ctx.check()?;
        ensure!(m.files.iter().flat_map(|f| &f.paths).all(|p| safe(p)), "Danh mục chứa đường dẫn không an toàn");
        let present = |f: &FileRec| match target {
            Target::InPlace(root) => f.paths.iter().all(|p| root.join(p).exists()),
            Target::Export(_) => false,
        };
        let need: HashMap<&str, &FileRec> = m.files.iter().filter(|f| wanted(f) && !present(f)).map(|f| (f.paths[0].as_str(), f)).collect();
        rep.existing += (m.files.iter().filter(|f| wanted(f)).count() - need.len()) as u64;
        if need.is_empty() {
            done += m.tar_size;
            continue;
        }
        let stage = dest.join(".khochat-tmp");
        let _ = fs::remove_dir_all(&stage);
        fs::create_dir_all(&stage)?;
        let mut at = done;
        let mut tick = |n: u64| {
            at += n;
            (ctx.report)(Progress { phase: "restore", done: at, total, label: m.month.clone() });
            ctx.check()
        };
        let res = unpack(remote, m, &need, target, dest, &stage, &mut tick, &mut rep);
        let _ = fs::remove_dir_all(&stage);
        res?;
        done += m.tar_size;
    }
    Ok(rep)
}

#[allow(clippy::too_many_arguments)]
fn unpack(remote: &Remote, m: &Manifest, need: &HashMap<&str, &FileRec>, target: &Target, dest: &Path,
          stage: &Path, tick: &mut dyn FnMut(u64) -> Result<()>, rep: &mut RestoreReport) -> Result<()> {
    let mut proc = remote.spawn(&["cat", &data_path(&m.id)], false)?;
    let mut tar = tar::Archive::new(Tap::new(proc.child.stdout.take().unwrap(), tick));
    let mut got: HashSet<String> = HashSet::new();
    for entry in tar.entries()? {
        let mut entry = entry?;
        if entry.header().entry_type() != tar::EntryType::Regular { continue; }
        let name = entry.path()?.to_string_lossy().into_owned();
        let Some(rec) = need.get(name.as_str()) else { continue };
        let tmp = stage.join("f");
        let mut quiet = |_| Ok(());
        let mut w = Tap::new(File::create(&tmp)?, &mut quiet);
        std::io::copy(&mut entry, &mut w)?;
        let (hash, n) = w.digest();
        ensure!(hash == rec.sha256 && n == rec.size, "File trong kho bị hỏng: {name}");
        filetime::set_file_mtime(&tmp, filetime::FileTime::from_unix_time(rec.mtime, 0))?;
        match target {
            Target::InPlace(root) => {
                // Không ghi đè. Nếu một link còn sống và đúng nội dung thì nối vào nó.
                let mut src = tmp.clone();
                for p in &rec.paths {
                    let q = root.join(p);
                    if fs::metadata(&q).is_ok_and(|x| x.len() == rec.size && mtime(&x) == rec.mtime) {
                        src = q;
                        break;
                    }
                }
                for p in &rec.paths {
                    let dst = parent_in(dest, p)?;
                    if dst.symlink_metadata().is_err() { fs::hard_link(&src, &dst)?; }
                }
            }
            Target::Export(_) => {
                let mut head = [0u8; 16];
                let k = File::open(&tmp)?.read(&mut head)?;
                // Ưu tiên tên dễ hiểu (file/video/picture) hơn tên băm trong resource.
                let best = rec.paths.iter().find(|p| !p.contains("/resource/")).unwrap_or(&rec.paths[0]);
                let mut rel = format!("{}/{}", m.month, best.replacen("/ZaloDownloads/", "/", 1));
                let e = ext(&head[..k]);
                let named = Path::new(&rel).extension().and_then(|x| x.to_str())
                    .is_some_and(|x| x.len() <= 5 && x.bytes().any(|b| b.is_ascii_alphabetic()));
                if !e.is_empty() && !named { rel = format!("{rel}.{e}"); }
                let dst = parent_in(dest, &rel)?;
                if dst.symlink_metadata().is_ok() { rep.existing += 1; got.insert(name); continue; }
                fs::rename(&tmp, &dst)?;
            }
        }
        let _ = fs::remove_file(&tmp);
        rep.files += 1;
        rep.bytes += rec.size;
        got.insert(name);
    }
    // Đọc nốt phần đệm cuối để rclone kết thúc bình thường.
    std::io::copy(&mut tar.into_inner(), &mut std::io::sink())?;
    proc.finish()?;
    if got.len() != need.len() { bail!("Gói thiếu {} file", need.len() - got.len()); }
    Ok(())
}

use crate::sys::command;
use crate::{Ctx, Manifest};
use anyhow::{bail, ensure, Context, Result};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread::JoinHandle;

const FOLDER: &str = "Zalo Media Backup";
// Hai tên dưới đây có từ bản đầu tiên. Đổi chúng sẽ làm app không nhận ra các kho đã tạo.
const CHECK: &str = "khochat-ok";
/// File không mã hóa trong kho: vừa dặn người dùng, vừa để máy khác tìm ra kho đã bị chuyển chỗ.
const MARKER: &str = "KHO CHAT - KHONG XOA THU MUC NAY.txt";
const MARKER_TEXT: &str = "Thu muc nay chua ban sao luu Zalo da ma hoa cua app Zalo Media Backup.\nBan co the doi ten hoac chuyen no vao thu muc khac, nhung dung xoa hay sua cac file ben trong.\n";

/// Kho mã hóa `vault:` (rclone crypt) nằm trong thư mục kho trên Drive.
#[derive(Clone)]
pub struct Remote {
    pub bin: PathBuf,
    pub dir: PathBuf,
}

/// Tiến trình rclone; tự bị dừng nếu bị bỏ giữa chừng để không chốt một file dở.
pub(crate) struct Proc {
    pub child: Child,
    err: Option<JoinHandle<String>>,
}

impl Proc {
    pub fn finish(mut self) -> Result<()> {
        let status = self.child.wait()?;
        let err = self.err.take().and_then(|h| h.join().ok()).unwrap_or_default();
        if !status.success() {
            bail!("rclone báo lỗi: {}", tail(&err));
        }
        Ok(())
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[derive(Debug)]
struct WrongCode;
impl std::fmt::Display for WrongCode {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("Mã khôi phục không đúng")
    }
}
impl std::error::Error for WrongCode {}

/// 32 ký tự, bỏ I, L, O, U để không đọc nhầm.
const ALPHABET: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// 100 bit ngẫu nhiên, viết thành 5 cụm 4 ký tự.
fn new_code() -> Result<String> {
    let mut b = [0u8; 20];
    getrandom::fill(&mut b).map_err(|e| anyhow::anyhow!("Không tạo được mã: {e}"))?;
    let s: String = b.iter().map(|x| ALPHABET[(x & 31) as usize] as char).collect();
    tidy(&s).context("Không tạo được mã")
}

/// Chấp nhận chữ thường, thiếu gạch, và O/I/L gõ nhầm.
fn tidy(s: &str) -> Option<String> {
    let c: Vec<char> = s.chars().filter(|c| c.is_alphanumeric())
        .map(|c| match c.to_ascii_uppercase() { 'O' => '0', 'I' | 'L' => '1', x => x }).collect();
    (c.len() == 20 && c.iter().all(|x| x.is_ascii() && ALPHABET.contains(&(*x as u8))))
        .then(|| c.chunks(4).map(|x| x.iter().collect::<String>()).collect::<Vec<_>>().join("-"))
}

fn tail(s: &str) -> String {
    let lines: Vec<&str> = s.trim().lines().collect();
    lines[lines.len().saturating_sub(3)..].join(" | ")
}

impl Remote {
    pub fn conf(&self) -> PathBuf {
        self.dir.join("rclone.conf")
    }
    fn cache(&self) -> PathBuf {
        self.dir.join("manifests")
    }
    pub fn connected(&self) -> bool {
        self.dir.join("connected").exists() && self.conf().exists()
    }

    fn cmd(&self) -> Command {
        let mut c = command(&self.bin);
        c.arg("--config").arg(self.conf()).args(["--retries", "3", "--contimeout", "30s"]);
        c
    }

    pub(crate) fn spawn(&self, args: &[&str], stdin: bool) -> Result<Proc> {
        let mut child = self.cmd().args(args)
            .stdin(if stdin { Stdio::piped() } else { Stdio::null() })
            .stdout(if stdin { Stdio::null() } else { Stdio::piped() })
            .stderr(Stdio::piped())
            .spawn()
            .context("Không chạy được rclone")?;
        let mut pipe = child.stderr.take().unwrap();
        let err = std::thread::spawn(move || {
            let mut b = Vec::new();
            let _ = pipe.read_to_end(&mut b);
            String::from_utf8_lossy(&b).into_owned()
        });
        Ok(Proc { child, err: Some(err) })
    }

    fn output(&self, args: &[&str]) -> Result<String> {
        let mut p = self.spawn(args, false)?;
        let mut out = String::new();
        p.child.stdout.take().unwrap().read_to_string(&mut out)?;
        p.finish()?;
        Ok(out)
    }

    fn put(&self, path: &str, data: &[u8]) -> Result<()> {
        let mut p = self.spawn(&["rcat", path], true)?;
        let mut stdin = p.child.stdin.take().unwrap();
        stdin.write_all(data)?;
        drop(stdin);
        p.finish()
    }

    /// rclone trên Windows ghi file cấu hình với xuống dòng CRLF.
    fn read_conf(&self) -> std::io::Result<String> {
        Ok(std::fs::read_to_string(self.conf())?.replace("\r\n", "\n"))
    }

    fn write_conf(&self, text: &str) -> Result<()> {
        std::fs::create_dir_all(&self.dir)?;
        std::fs::write(self.conf(), text)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(self.conf(), std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }

    /// Mở trình duyệt để người dùng tự đăng nhập Google.
    /// Trả về mã khôi phục nếu mở được kho; `None` nghĩa là kho có sẵn từ máy khác, cần nhập mã.
    pub fn login_google(&self, client_id: &str, client_secret: &str, ctx: &Ctx) -> Result<Option<String>> {
        let old = self.read_conf().unwrap_or_default();
        let vault = old.find("[vault]").map(|i| old[i..].to_owned()).unwrap_or_default();
        let _ = std::fs::remove_file(self.dir.join("connected"));
        // Giữ khóa cũ: nếu lần trước đứt mạng giữa chừng thì mã đã tạo không bị mất.
        self.write_conf(&format!("[gdrive]\ntype = drive\nscope = drive.file\nclient_id = {client_id}\nclient_secret = {client_secret}\n\n{vault}"))?;
        let mut p = self.spawn(&["config", "reconnect", "gdrive:", "--auto-confirm"], false)?;
        // Không đọc stdout thì ống có thể đầy, nên xả nó ở luồng khác.
        let mut out = p.child.stdout.take().unwrap();
        std::thread::spawn(move || std::io::copy(&mut out, &mut std::io::sink()));
        while p.child.try_wait()?.is_none() {
            ctx.check()?;
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        p.finish()?;
        if !self.read_conf()?.contains("token") {
            bail!("Chưa đăng nhập Google xong");
        }
        self.pin_folder()?;
        let code = self.start_vault("gdrive:")?;
        if code.is_some() { self.mark()?; }
        Ok(code)
    }

    /// Hỏi Google Drive API; token đi qua stdin để không lộ trong danh sách tiến trình.
    pub(crate) fn drive_api(&self, path: &str, params: &[(&str, &str)]) -> Result<serde_json::Value> {
        self.output(&["about", "gdrive:", "--json"])?; // làm mới token nếu đã hết hạn
        let conf = self.read_conf()?;
        let raw = conf.lines().find_map(|l| l.strip_prefix("token = ")).context("Chưa đăng nhập")?;
        let token: serde_json::Value = serde_json::from_str(raw)?;
        let token = token["access_token"].as_str().context("Chưa đăng nhập")?;
        let mut c = command("curl");
        c.args(["-sS", "--max-time", "30", "-G", "-K", "-"]);
        for (k, v) in params { c.arg("--data-urlencode").arg(format!("{k}={v}")); }
        let mut c = c.arg(format!("https://www.googleapis.com/drive/v3/{path}"))
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        c.stdin.take().unwrap().write_all(format!("header = \"Authorization: Bearer {token}\"\n").as_bytes())?;
        let v: serde_json::Value = serde_json::from_slice(&c.wait_with_output()?.stdout).context("Không liên lạc được với Google Drive")?;
        if let Some(e) = v["error"]["message"].as_str() { bail!("Google Drive báo lỗi: {e}"); }
        Ok(v)
    }

    pub(crate) fn folder_id(&self) -> Option<String> {
        let conf = self.read_conf().ok()?;
        conf.lines().find_map(|l| l.strip_prefix("root_folder_id = ")).map(|s| s.trim().to_owned())
    }

    /// Ghi nhớ kho theo ID để người dùng tự do đổi tên hay chuyển thư mục trên Drive.
    fn pin_folder(&self) -> Result<()> {
        if self.folder_id().is_some() { return Ok(()); }
        let q = format!("name = '{MARKER}' and trashed = false");
        let found = self.drive_api("files", &[("q", &q), ("fields", "files(parents)"), ("orderBy", "createdTime")])?;
        let id = match found["files"][0]["parents"][0].as_str() {
            Some(id) => id.to_owned(),
            None => {
                self.output(&["mkdir", &format!("gdrive:{FOLDER}")])?;
                let list = self.output(&["lsf", "gdrive:", "--dirs-only", "-F", "ip"])?;
                list.lines().filter_map(|l| l.split_once(';')).find(|(_, p)| p.trim_end_matches('/') == FOLDER)
                    .map(|(id, _)| id.to_owned()).context("Không tạo được thư mục trên Drive")?
            }
        };
        ensure!(!id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'), "ID thư mục lạ");
        let conf = self.read_conf()?
            .replacen("scope = drive.file\n", &format!("scope = drive.file\nroot_folder_id = {id}\n"), 1)
            .replace(&format!("remote = gdrive:{FOLDER}\n"), "remote = gdrive:\n");
        self.write_conf(&conf)
    }

    fn mark(&self) -> Result<()> {
        if self.output(&["lsf", "gdrive:", "--files-only"])?.lines().any(|l| l == MARKER) { return Ok(()); }
        self.put(&format!("gdrive:{MARKER}"), MARKER_TEXT.as_bytes())
    }

    /// Tên và địa chỉ thư mục kho hiện tại. Nâng cấp luôn kho tạo bởi bản cũ.
    pub fn folder(&self) -> Result<(String, String)> {
        if self.folder_id().is_none() {
            self.pin_folder()?;
            self.mark()?;
        }
        let id = self.folder_id().context("Chưa có kho")?;
        let v = self.drive_api(&format!("files/{id}"), &[("fields", "name,trashed")])?;
        ensure!(v["trashed"] != true, "Thư mục kho đang nằm trong Thùng rác của Drive. Hãy khôi phục nó trước");
        Ok((v["name"].as_str().unwrap_or(FOLDER).to_owned(), format!("https://drive.google.com/drive/folders/{id}")))
    }

    /// Kho trống thì tạo mã mới; kho có sẵn thì thử khóa đang lưu trên máy.
    pub fn start_vault(&self, base: &str) -> Result<Option<String>> {
        self.output(&["mkdir", base])?;
        let empty = self.is_empty(base)?;
        let code = match self.recovery_code() {
            Ok(c) => c,
            Err(_) if empty => new_code()?,
            Err(_) => return Ok(None),
        };
        match self.open_vault(base, &code) {
            Ok(()) => Ok(Some(code)),
            Err(e) if e.is::<WrongCode>() => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Mở kho có sẵn bằng mã người dùng nhập.
    pub fn unlock_google(&self, code: &str) -> Result<()> {
        self.open_vault("gdrive:", code)?;
        self.mark()
    }

    /// Đọc lại mã khôi phục đang dùng trên máy này.
    pub fn recovery_code(&self) -> Result<String> {
        let conf = self.read_conf()?;
        let vault = conf.split("[vault]").nth(1).context("Chưa có kho")?;
        let secret = vault.lines().find_map(|l| l.strip_prefix("password = ")).context("Chưa có mã")?;
        Ok(self.output(&["reveal", "--", secret.trim()])?.trim().to_owned())
    }

    /// Gắn lớp mã hóa lên `base`. Nếu kho đã có dữ liệu thì mã phải khớp.
    pub fn open_vault(&self, base: &str, code: &str) -> Result<()> {
        let code = tidy(code).ok_or(WrongCode)?;
        let mut c = self.cmd().args(["obscure", "-"])
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn()?;
        c.stdin.take().unwrap().write_all(code.as_bytes())?;
        let out = c.wait_with_output()?;
        let secret = String::from_utf8(out.stdout)?.trim().to_owned();
        if !out.status.success() || secret.is_empty() {
            bail!("Không xử lý được mã");
        }
        let old = self.read_conf().unwrap_or_default();
        let keep = old.split("[vault]").next().unwrap_or("").trim_end();
        self.write_conf(&format!("{keep}\n\n[vault]\ntype = crypt\nremote = {base}\npassword = {secret}\n"))?;

        self.output(&["mkdir", base])?;
        if self.is_empty(base)? {
            self.put(&format!("vault:{CHECK}"), b"ok")?;
        }
        // `lsf` chỉ hiện những tên giải mã được, nên phân biệt được sai mã với lỗi mạng.
        if !self.output(&["lsf", "vault:"])?.lines().any(|l| l == CHECK) {
            // Không giữ khóa sai, kẻo lần sau tưởng là mã đúng.
            self.write_conf(&format!("{keep}\n"))?;
            return Err(WrongCode.into());
        }
        // Kho khác có thể dùng danh sách khác; bỏ bản lưu tạm cũ.
        let _ = std::fs::remove_dir_all(self.cache());
        self.sync()?;
        std::fs::write(self.dir.join("connected"), b"")?;
        Ok(())
    }

    fn is_empty(&self, base: &str) -> Result<bool> {
        Ok(self.output(&["lsf", base])?.lines().all(|l| l == MARKER))
    }

    /// Còn trống / tổng trên Drive.
    pub fn quota(&self) -> Result<(Option<u64>, Option<u64>)> {
        let v: serde_json::Value = serde_json::from_str(&self.output(&["about", "gdrive:", "--json"])?)?;
        Ok((v["free"].as_u64(), v["total"].as_u64()))
    }

    /// Tải các manifest còn thiếu về máy.
    pub fn sync(&self) -> Result<()> {
        std::fs::create_dir_all(self.cache())?;
        self.output(&["mkdir", "vault:manifests"])?;
        let dst = self.cache();
        self.output(&["sync", "vault:manifests", dst.to_str().context("Đường dẫn lạ")?])?;
        Ok(())
    }

    pub fn manifests(&self) -> Result<Vec<Manifest>> {
        let mut v = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.cache()) {
            for e in rd {
                let p = e?.path();
                if p.extension().is_some_and(|x| x == "json") {
                    let m: Manifest = serde_json::from_slice(&std::fs::read(&p)?)
                        .with_context(|| format!("Danh mục hỏng: {}", p.display()))?;
                    v.push(m);
                }
            }
        }
        v.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(v)
    }

    pub(crate) fn save_manifest(&self, m: &Manifest) -> Result<()> {
        let data = serde_json::to_vec(m)?;
        self.put(&format!("vault:manifests/{}.json", m.id), &data)?;
        std::fs::create_dir_all(self.cache())?;
        let tmp = self.cache().join(format!("{}.tmp", m.id));
        std::fs::write(&tmp, &data)?;
        std::fs::rename(tmp, self.cache().join(format!("{}.json", m.id)))?;
        Ok(())
    }

    /// Kích thước các gói đang thật sự có trong kho.
    pub(crate) fn stored(&self) -> Result<std::collections::HashMap<String, u64>> {
        let v: Vec<serde_json::Value> = serde_json::from_str(&self.output(&["lsjson", "vault:data"])?)?;
        Ok(v.iter().filter_map(|x| Some((x["Name"].as_str()?.to_owned(), x["Size"].as_u64()?))).collect())
    }
}

pub(crate) fn data_path(id: &str) -> String {
    format!("vault:data/{id}.tar")
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_config_with_windows_newlines() {
        let t = tempfile::tempdir().unwrap();
        let r = Remote { bin: "rclone".into(), dir: t.path().into() };
        std::fs::write(r.conf(), "[gdrive]\r\nscope = drive.file\r\nroot_folder_id = AB-c_1\r\n").unwrap();
        assert_eq!(r.folder_id().as_deref(), Some("AB-c_1"));
        assert!(r.read_conf().unwrap().contains("scope = drive.file\n"));
    }
}

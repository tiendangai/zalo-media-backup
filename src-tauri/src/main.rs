#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use backup_core::{self as core, Ctx, Overview, Remote, Target};
use serde::Serialize;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::DialogExt;

/// File JSON "Desktop app" tải từ Google Cloud, được gắn vào lúc build (xem build.rs).
const GOOGLE_CLIENT: &str = include_str!(concat!(env!("OUT_DIR"), "/google-client.json"));

type Res<T> = Result<T, String>;

#[derive(Default)]
struct Job {
    busy: AtomicBool,
    cancel: AtomicBool,
}

fn text(e: impl std::fmt::Debug + std::fmt::Display) -> String {
    format!("{e:#}")
}

fn media(app: &AppHandle) -> Res<PathBuf> {
    Ok(app.path().home_dir().map_err(text)?.join("Library/Application Support/ZaloData/media"))
}

fn remote(app: &AppHandle) -> Res<Remote> {
    let beside = std::env::current_exe().map_err(text)?.with_file_name("rclone");
    let bin = if beside.exists() { beside } else { "rclone".into() };
    Ok(Remote { bin, dir: app.path().app_data_dir().map_err(text)? })
}

fn zalo_running() -> bool {
    // Không kiểm tra được thì coi như đang chạy, để không động vào file.
    Command::new("/usr/bin/pgrep").args(["-f", "Zalo.app/Contents/MacOS/"]).output()
        .map(|o| o.status.code() != Some(1)).unwrap_or(true)
}

fn need_zalo_closed() -> Res<()> {
    if zalo_running() { Err("Hãy thoát hẳn Zalo (Cmd+Q) rồi thử lại".into()) } else { Ok(()) }
}

/// Mỗi lúc chỉ chạy một việc, ở luồng nền.
async fn job<T: Send + 'static>(app: AppHandle, f: impl FnOnce(&Ctx) -> Res<T> + Send + 'static) -> Res<T> {
    tauri::async_runtime::spawn_blocking(move || {
        let st = app.state::<Job>();
        if st.busy.swap(true, Ordering::SeqCst) {
            return Err("Đang có việc khác chạy".into());
        }
        st.cancel.store(false, Ordering::SeqCst);
        let last = Mutex::new(Instant::now() - Duration::from_secs(1));
        let report = |p: core::Progress| {
            let mut t = last.lock().unwrap();
            if t.elapsed() > Duration::from_millis(120) {
                *t = Instant::now();
                let _ = app.emit("progress", p);
            }
        };
        let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&Ctx { cancel: &st.cancel, report: &report })));
        st.busy.store(false, Ordering::SeqCst);
        out.unwrap_or_else(|_| Err("Lỗi nội bộ".into()))
    }).await.map_err(text)?
}

#[derive(Serialize)]
struct Status { connected: bool, zalo_found: bool, zalo_running: bool, free: Option<u64>, total: Option<u64>, folder: Option<String>, overview: Overview, warning: Option<String> }

#[tauri::command]
async fn status(app: AppHandle, online: bool) -> Res<Status> {
    tauri::async_runtime::spawn_blocking(move || {
        let (r, root) = (remote(&app)?, media(&app)?);
        let connected = r.connected();
        let (mut free, mut total, mut folder, mut warning) = (None, None, None, None);
        if connected && online {
            match r.folder().and_then(|f| { r.sync()?; Ok((f.0, r.quota()?)) }) {
                Ok((name, q)) => { folder = Some(r.known_place().map_or(name, |p| p.display())); (free, total) = q; }
                Err(e) => warning = Some(format!("Chưa liên lạc được với Drive. {e:#}")),
            }
        }
        let overview = core::overview(&root, &r.manifests().map_err(text)?).map_err(text)?;
        Ok(Status { connected, zalo_found: root.is_dir(), zalo_running: zalo_running(), free, total, folder, overview, warning })
    }).await.map_err(text)?
}

#[tauri::command]
async fn login(app: AppHandle) -> Res<Option<String>> {
    let r = remote(&app)?;
    let v: serde_json::Value = serde_json::from_str(GOOGLE_CLIENT).map_err(text)?;
    let field = |k: &str| v["installed"][k].as_str().map(str::to_owned);
    let (Some(id), Some(secret)) = (field("client_id"), field("client_secret")) else {
        return Err("Bản app này chưa được gắn mã đăng nhập Google".into());
    };
    job(app, move |c| r.login_google(&id, &secret, c).map_err(text)).await
}

#[tauri::command]
async fn unlock(app: AppHandle, code: String) -> Res<()> {
    let r = remote(&app)?;
    job(app, move |_| r.unlock_google(&code).map_err(text)).await
}

#[tauri::command]
async fn recovery_code(app: AppHandle) -> Res<String> {
    remote(&app)?.recovery_code().map_err(text)
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Place {
    /// Người dùng đóng cửa sổ chọn thư mục.
    Cancelled,
    Moved { path: String, confirmed: bool },
    /// Máy này không có Google Drive đúng tài khoản: đã mở trình duyệt để chuyển bằng tay.
    Browser { parent: String },
}

#[tauri::command]
async fn choose_place(app: AppHandle) -> Res<Place> {
    let (r, h) = (remote(&app)?, app.clone());
    job(app, move |c| {
        let cloud = h.path().home_dir().map_err(text)?.join("Library/CloudStorage");
        let Some(from) = r.find_place(&cloud) else {
            let (parent, (_, url)) = (r.parent_id().map_err(text)?, r.folder().map_err(text)?);
            Command::new("/usr/bin/open").arg(url).status().map_err(text)?;
            return Ok(Place::Browser { parent });
        };
        let Some(dest) = h.dialog().file().set_title("Chọn thư mục để chứa bản sao lưu")
            .set_directory(&from.mount).set_can_create_directories(true).blocking_pick_folder() else {
            return Ok(Place::Cancelled);
        };
        let (now, confirmed) = r.move_place(&from, &dest.into_path().map_err(text)?, c).map_err(text)?;
        Ok(Place::Moved { path: now.display(), confirmed })
    }).await
}

#[tauri::command]
async fn place_parent(app: AppHandle) -> Res<String> {
    let r = remote(&app)?;
    tauri::async_runtime::spawn_blocking(move || r.parent_id().map_err(text)).await.map_err(text)?
}

#[tauri::command]
async fn backup(app: AppHandle, accounts: Vec<String>, until: String) -> Res<core::BackupReport> {
    let (r, root) = (remote(&app)?, media(&app)?);
    job(app, move |c| core::backup(&root, &r, &accounts, &until, c).map_err(text)).await
}

#[tauri::command]
async fn cleanup(app: AppHandle, accounts: Vec<String>, until: String) -> Res<core::CleanReport> {
    let (r, root) = (remote(&app)?, media(&app)?);
    job(app, move |c| {
        need_zalo_closed()?;
        core::cleanup(&root, &r, &accounts, &until, c).map_err(text)
    }).await
}

#[tauri::command]
async fn restore(app: AppHandle, accounts: Vec<String>, months: Vec<String>, kinds: Vec<String>, export: bool) -> Res<Option<core::RestoreReport>> {
    let (r, root, h) = (remote(&app)?, media(&app)?, app.clone());
    job(app, move |c| {
        let target = if export {
            match h.dialog().file().blocking_pick_folder() {
                Some(p) => Target::Export(p.into_path().map_err(text)?.join("Zalo Media Backup")),
                None => return Ok(None),
            }
        } else {
            need_zalo_closed()?;
            Target::InPlace(root)
        };
        core::restore(&r, &accounts, &months, &kinds, &target, c).map(Some).map_err(text)
    }).await
}

#[tauri::command]
fn cancel(job: State<Job>) {
    job.cancel.store(true, Ordering::SeqCst);
}

fn main() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(Job::default())
        .invoke_handler(tauri::generate_handler![status, login, unlock, recovery_code, choose_place, place_parent, backup, cleanup, restore, cancel])
        .build(tauri::generate_context!())
        .expect("không mở được app")
        .run(|app, event| {
            // Thoát app thì dừng việc đang chạy, để không sót rclone chiếm cổng đăng nhập.
            if let tauri::RunEvent::Exit = event {
                let st = app.state::<Job>();
                st.cancel.store(true, Ordering::SeqCst);
                let start = Instant::now();
                while st.busy.load(Ordering::SeqCst) && start.elapsed() < Duration::from_secs(3) {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
        });
}

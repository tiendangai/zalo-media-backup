use crate::sys::identity;
use crate::Manifest;
use anyhow::{Context, Result};
use chrono::{Local, TimeZone};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::fs::{File, Metadata};
use std::path::Path;
use walkdir::WalkDir;

/// Chỉ lấy nội dung người dùng; bỏ cache và ảnh thu nhỏ vì Zalo tự tạo lại.
const KINDS: [&str; 5] = ["video", "file", "picture", "resource", "voice"];

#[derive(Clone, Debug)]
pub struct Group {
    pub account: String,
    pub month: String,
    pub paths: Vec<String>,
    pub size: u64,
    pub mtime: i64,
    pub nlink: u64,
}

#[derive(Default, Clone, Debug, Serialize)]
pub struct MonthStat {
    /// Còn trên máy, chưa sao lưu.
    pub local: u64,
    /// Còn trên máy và đã có bản đối chiếu trong kho.
    pub both: u64,
    /// Chỉ còn trong kho.
    pub remote: u64,
}

#[derive(Default, Debug, Serialize)]
pub struct Overview {
    /// tài khoản -> tháng -> số byte
    pub accounts: BTreeMap<String, BTreeMap<String, MonthStat>>,
    pub unreadable: u64,
    /// Trong kho: tài khoản -> tháng -> loại -> (tổng byte, byte không còn trên máy)
    pub vault: BTreeMap<String, BTreeMap<String, BTreeMap<&'static str, (u64, u64)>>>,
}

pub(crate) fn mtime(m: &Metadata) -> i64 {
    filetime::FileTime::from_last_modification_time(m).unix_seconds()
}

/// Gom các hard link về một nhóm. Trả về (nhóm, số file không đọc được).
pub fn scan(root: &Path) -> Result<(Vec<Group>, u64)> {
    let mut groups: HashMap<(u64, u64), Group> = HashMap::new();
    let mut unreadable = 0;
    for entry in std::fs::read_dir(root).with_context(|| format!("Không mở được {}", root.display()))? {
        let entry = entry?;
        let account = entry.file_name().to_string_lossy().into_owned();
        if account.is_empty() || !account.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        for kind in KINDS {
            let dir = entry.path().join("ZaloDownloads").join(kind);
            if !dir.is_dir() {
                continue;
            }
            for item in WalkDir::new(&dir).follow_links(false) {
                let Ok(item) = item else {
                    unreadable += 1;
                    continue;
                };
                if !item.file_type().is_file() || item.file_name() == ".DS_Store" {
                    continue;
                }
                let Ok(meta) = item.metadata() else {
                    unreadable += 1;
                    continue;
                };
                if meta.len() == 0 {
                    continue;
                }
                let Some(rel) = item.path().strip_prefix(root).ok().and_then(|p| p.to_str()) else {
                    unreadable += 1;
                    continue;
                };
                // Kho dùng dấu `/` trên mọi hệ máy.
                let rel = if cfg!(windows) { rel.replace('\\', "/") } else { rel.to_owned() };
                let Ok((key, nlink)) = identity(item.path()) else {
                    unreadable += 1;
                    continue;
                };
                if let Some(g) = groups.get_mut(&key) {
                    g.paths.push(rel);
                    continue;
                }
                if File::open(item.path()).is_err() {
                    unreadable += 1;
                    continue;
                }
                let t = mtime(&meta);
                let month = Local.timestamp_opt(t, 0).single()
                    .map(|d| d.format("%Y-%m").to_string())
                    .unwrap_or_else(|| "1970-01".into());
                groups.insert(key, Group {
                    account: account.clone(),
                    month,
                    paths: vec![rel],
                    size: meta.len(),
                    mtime: t,
                    nlink,
                });
            }
        }
    }
    let mut out: Vec<Group> = groups.into_values().collect();
    for g in &mut out {
        g.paths.sort();
    }
    out.sort_by(|a, b| (&a.account, &a.month, &a.paths).cmp(&(&b.account, &b.month, &b.paths)));
    Ok((out, unreadable))
}

/// Tra nhanh xem một nhóm đã có trong kho chưa.
pub(crate) struct Index<'a>(HashMap<&'a str, (u64, i64)>);

impl<'a> Index<'a> {
    pub fn new(manifests: &'a [Manifest]) -> Self {
        let mut map = HashMap::new();
        for f in manifests.iter().flat_map(|m| &m.files) {
            for p in &f.paths {
                map.insert(p.as_str(), (f.size, f.mtime));
            }
        }
        Self(map)
    }
    pub fn has(&self, g: &Group) -> bool {
        g.paths.iter().all(|p| self.0.get(p.as_str()) == Some(&(g.size, g.mtime)))
    }
}

pub fn overview(root: &Path, manifests: &[Manifest]) -> Result<Overview> {
    let mut o = Overview::default();
    if root.is_dir() {
        let (groups, unreadable) = scan(root)?;
        o.unreadable = unreadable;
        let index = Index::new(manifests);
        for g in &groups {
            let s = o.accounts.entry(g.account.clone()).or_default().entry(g.month.clone()).or_default();
            if index.has(g) { s.both += g.size } else { s.local += g.size }
        }
    }
    for m in manifests {
        for f in &m.files {
            let v = o.vault.entry(m.account.clone()).or_default().entry(m.month.clone()).or_default().entry(f.kind()).or_default();
            v.0 += f.size;
            if !f.paths.iter().any(|p| root.join(p).exists()) {
                v.1 += f.size;
                o.accounts.entry(m.account.clone()).or_default().entry(m.month.clone()).or_default().remote += f.size;
            }
        }
    }
    Ok(o)
}

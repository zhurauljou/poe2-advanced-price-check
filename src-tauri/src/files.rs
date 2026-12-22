use chrono::Utc;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024;
static DEMO_MODE: AtomicBool = AtomicBool::new(false);

pub fn set_demo_mode(enabled: bool) {
    DEMO_MODE.store(enabled, Ordering::Relaxed);
}

pub fn is_demo_mode() -> bool {
    DEMO_MODE.load(Ordering::Relaxed)
}

pub fn base_user_data_dir() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        return PathBuf::from(appdata).join("PoE 2 Price Checker");
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".config").join("PoE 2 Price Checker");
    }
    std::env::temp_dir().join("PoE 2 Price Checker")
}

pub fn user_data_dir() -> PathBuf {
    let base = base_user_data_dir();
    if is_demo_mode() {
        let mut s = base.into_os_string();
        s.push("-demo");
        PathBuf::from(s)
    } else {
        base
    }
}

pub fn cache_dir() -> PathBuf {
    let dir = user_data_dir().join("data-cache");
    let _ = fs::create_dir_all(&dir);
    dir
}

pub fn ban_file_path() -> PathBuf {
    base_user_data_dir().join("trade-ban.json")
}

pub fn write_file_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension(format!("tmp.{}", std::process::id()));
    fs::write(&tmp, bytes)?;
    if let Err(e) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(path);
        fs::rename(&tmp, path).map_err(|_| {
            let _ = fs::remove_file(&tmp);
            e
        })?;
    }
    Ok(())
}

pub fn log_line(msg: &str) {
    let dir = user_data_dir();
    let _ = fs::create_dir_all(&dir);
    let path = dir.join("app.log");
    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let _ = fs::write(&path, b"");
        }
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let ts = Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ");
        let _ = writeln!(f, "{ts} {msg}");
    }
}

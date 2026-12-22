use crate::files::{log_line, user_data_dir};
use base64::Engine as _;
use serde::Serialize;
use sha2::{Digest, Sha512};
use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::sync::Mutex;

const REPO: &str = "zhurauljou/poe2-advanced-price-check";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadProgress {
    pub percent: f64,
    pub transferred: u64,
    pub total: u64,
    pub speed: f64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    pub current: String,
    pub state: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<DownloadProgress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl UpdateStatus {
    fn idle() -> Self {
        Self {
            current: CURRENT.to_string(),
            state: "idle".to_string(),
            version: None,
            page: None,
            progress: None,
            error: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LatestMeta {
    pub version: String,
    pub path: String,
    pub sha512: String,
    pub size: Option<u64>,
}

pub fn parse_latest_yml(yml: &str) -> Option<LatestMeta> {
    let mut version = None;
    let mut path = None;
    let mut sha512 = None;
    let mut size = None;

    for raw in yml.lines() {
        let line = raw.trim();
        if let Some(v) = line.strip_prefix("version:") {
            version = Some(v.trim().trim_matches(|c| c == '"' || c == '\'').to_string());
        } else if let Some(v) = line.strip_prefix("path:") {
            path = Some(v.trim().trim_matches(|c| c == '"' || c == '\'').to_string());
        } else if let Some(v) = line.strip_prefix("sha512:") {
            sha512 = Some(v.trim().trim_matches(|c| c == '"' || c == '\'').to_string());
        } else if let Some(v) = line.strip_prefix("size:") {
            size = v.trim().parse::<u64>().ok();
        }
    }

    Some(LatestMeta {
        version: version.filter(|s| !s.is_empty())?,
        path: path.filter(|s| !s.is_empty())?,
        sha512: sha512.filter(|s| !s.is_empty())?,
        size,
    })
}

pub fn is_newer_version(remote: &str, current: &str) -> bool {
    let parse = |s: &str| -> Vec<u64> {
        s.trim()
            .trim_start_matches('v')
            .split('.')
            .map(|p| p.parse::<u64>().unwrap_or(0))
            .collect()
    };
    let r = parse(remote);
    let c = parse(current);
    let max_len = r.len().max(c.len());
    for i in 0..max_len {
        let rv = *r.get(i).unwrap_or(&0);
        let cv = *c.get(i).unwrap_or(&0);
        if rv != cv {
            return rv > cv;
        }
    }
    false
}

fn updates_dir() -> PathBuf {
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        let p = PathBuf::from(local)
            .join("poe2-price-checker-updater")
            .join("pending");
        if fs::create_dir_all(&p).is_ok() {
            return p;
        }
    }
    let fallback = user_data_dir().join("updates");
    let _ = fs::create_dir_all(&fallback);
    fallback
}

struct UpdaterInner {
    status: UpdateStatus,
    meta: Option<LatestMeta>,
    pending_file: Option<PathBuf>,
}

pub struct Updater {
    inner: Mutex<UpdaterInner>,
    client: reqwest::Client,
}

impl Updater {
    pub fn new() -> Self {
        let client = reqwest::Client::builder()
            .user_agent(format!("PoE2PriceChecker/{CURRENT}"))
            .timeout(Duration::from_secs(120))
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        Self {
            inner: Mutex::new(UpdaterInner {
                status: UpdateStatus::idle(),
                meta: None,
                pending_file: None,
            }),
            client,
        }
    }

    pub async fn status(&self) -> UpdateStatus {
        self.inner.lock().await.status.clone()
    }

    pub async fn tray_label(&self, is_ru: bool) -> String {
        let st = self.inner.lock().await;
        match (st.status.state.as_str(), st.status.version.as_deref()) {
            ("available", Some(v)) | ("ready", Some(v)) => {
                if is_ru {
                    format!("Обновить до v{v}…")
                } else {
                    format!("Update to v{v}…")
                }
            }
            _ => {
                if is_ru {
                    "Обновления…".to_string()
                } else {
                    "Updates…".to_string()
                }
            }
        }
    }

    fn emit(&self, app: &AppHandle, status: &UpdateStatus) {
        let _ = app.emit_to("updates", "upd-status", status);
    }

    pub async fn check(&self, app: &AppHandle) -> UpdateStatus {
        {
            let mut g = self.inner.lock().await;
            g.status = UpdateStatus {
                current: CURRENT.to_string(),
                state: "checking".to_string(),
                version: None,
                page: None,
                progress: None,
                error: None,
            };
            self.emit(app, &g.status);
        }

        let url = format!("https://github.com/{REPO}/releases/latest/download/latest.yml");
        let res = async {
            let resp = self
                .client
                .get(&url)
                .timeout(Duration::from_secs(15))
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status().as_u16()));
            }
            let text = resp.text().await.map_err(|e| e.to_string())?;
            parse_latest_yml(&text).ok_or_else(|| "Invalid latest.yml".to_string())
        }
        .await;

        let mut g = self.inner.lock().await;
        match res {
            Ok(meta) => {
                let page = format!("https://github.com/{REPO}/releases/tag/v{}", meta.version);
                if is_newer_version(&meta.version, CURRENT) {
                    log_line(&format!("update: available v{}", meta.version));
                    g.status = UpdateStatus {
                        current: CURRENT.to_string(),
                        state: "available".to_string(),
                        version: Some(meta.version.clone()),
                        page: Some(page),
                        progress: None,
                        error: None,
                    };
                    g.meta = Some(meta);
                } else {
                    log_line(&format!("update: latest (remote v{})", meta.version));
                    g.status = UpdateStatus {
                        current: CURRENT.to_string(),
                        state: "latest".to_string(),
                        version: Some(meta.version),
                        page: Some(page),
                        progress: None,
                        error: None,
                    };
                    g.meta = None;
                }
            }
            Err(err) => {
                log_line(&format!("update check failed: {err}"));
                g.status = UpdateStatus {
                    current: CURRENT.to_string(),
                    state: "error".to_string(),
                    version: None,
                    page: None,
                    progress: None,
                    error: Some(err),
                };
            }
        }
        self.emit(app, &g.status);
        g.status.clone()
    }

    pub async fn download(&self, app: &AppHandle) -> UpdateStatus {
        let meta = {
            let mut g = self.inner.lock().await;
            let Some(m) = g.meta.clone() else {
                return g.status.clone();
            };
            g.status.state = "downloading".to_string();
            g.status.error = None;
            g.status.progress = Some(DownloadProgress {
                percent: 0.0,
                transferred: 0,
                total: m.size.unwrap_or(0),
                speed: 0.0,
            });
            self.emit(app, &g.status);
            m
        };

        let url = format!(
            "https://github.com/{REPO}/releases/download/v{}/{}",
            meta.version, meta.path
        );
        let dest = updates_dir().join(&meta.path);
        let tmp = dest.with_extension("part");
        let page = format!("https://github.com/{REPO}/releases/tag/v{}", meta.version);

        let dl_res: Result<PathBuf, String> = async {
            let mut resp = self
                .client
                .get(&url)
                .send()
                .await
                .map_err(|e| e.to_string())?;
            if !resp.status().is_success() {
                return Err(format!("HTTP {}", resp.status().as_u16()));
            }
            let total = resp.content_length().or(meta.size).unwrap_or(0);
            let mut file = fs::File::create(&tmp).map_err(|e| e.to_string())?;
            let mut hasher = Sha512::new();
            let mut transferred: u64 = 0;
            let start = Instant::now();
            let mut last_emit = Instant::now();

            while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
                file.write_all(&chunk).map_err(|e| e.to_string())?;
                hasher.update(&chunk);
                transferred += chunk.len() as u64;

                if last_emit.elapsed() >= Duration::from_millis(150) {
                    last_emit = Instant::now();
                    let elapsed = start.elapsed().as_secs_f64().max(0.05);
                    let percent = if total > 0 {
                        (transferred as f64 / total as f64 * 100.0).min(99.9)
                    } else {
                        0.0
                    };
                    let mut g = self.inner.lock().await;
                    g.status.progress = Some(DownloadProgress {
                        percent,
                        transferred,
                        total,
                        speed: transferred as f64 / elapsed,
                    });
                    self.emit(app, &g.status);
                }
            }
            drop(file);

            let digest_b64 = base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
            if digest_b64 != meta.sha512 {
                let _ = fs::remove_file(&tmp);
                return Err("SHA-512 checksum mismatch".to_string());
            }

            if dest.exists() {
                let _ = fs::remove_file(&dest);
            }
            fs::rename(&tmp, &dest).map_err(|e| e.to_string())?;
            Ok(dest)
        }
        .await;

        let mut g = self.inner.lock().await;
        match dl_res {
            Ok(path) => {
                log_line(&format!("update: downloaded v{} to {}", meta.version, path.display()));
                g.pending_file = Some(path);
                g.status = UpdateStatus {
                    current: CURRENT.to_string(),
                    state: "ready".to_string(),
                    version: Some(meta.version),
                    page: Some(page),
                    progress: None,
                    error: None,
                };
            }
            Err(err) => {
                let _ = fs::remove_file(&tmp);
                log_line(&format!("update download failed: {err}"));
                g.status = UpdateStatus {
                    current: CURRENT.to_string(),
                    state: "error".to_string(),
                    version: Some(meta.version),
                    page: Some(page),
                    progress: None,
                    error: Some(err),
                };
            }
        }
        self.emit(app, &g.status);
        g.status.clone()
    }

    pub async fn install(&self, app: &AppHandle, quitting: &Arc<AtomicBool>) -> Result<bool, String> {
        let path = self
            .inner
            .lock()
            .await
            .pending_file
            .clone()
            .ok_or_else(|| "No downloaded update".to_string())?;
        log_line(&format!("update: launching installer {}", path.display()));
        std::process::Command::new(&path)
            .args(["--updated", "/S", "--force-run"])
            .spawn()
            .map_err(|e| e.to_string())?;
        quitting.store(true, Ordering::Release);
        app.exit(0);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_latest_yml_fields() {
        let yml = "\
version: 0.4.1
files:
  - url: PoE-2-Price-Checker-Setup-0.4.1.exe
    sha512: abc123==
    size: 3145728
path: PoE-2-Price-Checker-Setup-0.4.1.exe
sha512: abc123==
";
        let m = parse_latest_yml(yml).unwrap();
        assert_eq!(m.version, "0.4.1");
        assert_eq!(m.path, "PoE-2-Price-Checker-Setup-0.4.1.exe");
        assert_eq!(m.sha512, "abc123==");
        assert_eq!(m.size, Some(3145728));
    }

    #[test]
    fn compares_semver_versions() {
        assert!(is_newer_version("0.4.1", "0.4.0"));
        assert!(is_newer_version("v0.5.0", "0.4.9"));
        assert!(is_newer_version("1.0.0", "0.9.99"));
        assert!(!is_newer_version("0.4.0", "0.4.0"));
        assert!(!is_newer_version("0.3.198", "0.4.0"));
    }
}

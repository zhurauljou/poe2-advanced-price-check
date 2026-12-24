use crate::api::ApiClient;
use crate::files::cache_dir;
use crate::pricing::TradeDicts;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::sync::Arc;
use tokio::sync::RwLock;

#[derive(Clone, Default)]
pub struct IconCache {
    mem: Arc<RwLock<HashMap<String, Option<String>>>>,
}

impl IconCache {
    pub fn new() -> Self {
        Self::default()
    }

    async fn one(&self, key: &str, api: &ApiClient, dicts: &TradeDicts) -> Option<String> {
        if let Some(hit) = self.mem.read().await.get(key) {
            return hit.clone();
        }
        let url = if key.starts_with("https://web.poecdn.com/gen/image/")
            || key.starts_with("https://assets.poe.ninja/")
        {
            Some(key.to_string())
        } else {
            dicts.currency_image(key).map(|s| s.to_string())
        };
        let Some(url) = url else {
            self.mem.write().await.insert(key.to_string(), None);
            return None;
        };
        let mut hasher = Sha1::new();
        hasher.update(url.as_bytes());
        let hash = hasher.finalize();
        let hex: String = hash.iter().take(8).map(|b| format!("{b:02x}")).collect();
        let file = cache_dir().join("icons").join(format!("{hex}.png"));
        let bytes = match fs::read(&file) {
            Ok(b) => Some(b),
            Err(_) => match api.fetch_bytes(&url).await {
                Ok(b) => {
                    if let Some(parent) = file.parent() {
                        let _ = fs::create_dir_all(parent);
                    }
                    let _ = fs::write(&file, &b);
                    Some(b)
                }
                Err(_) => None,
            },
        };
        let data = bytes.map(|b| {
            let mime = if b.len() >= 12 && &b[0..4] == b"RIFF" && &b[8..12] == b"WEBP" {
                "image/webp"
            } else {
                "image/png"
            };
            format!("data:{mime};base64,{}", B64.encode(b))
        });
        self.mem
            .write()
            .await
            .insert(key.to_string(), data.clone());
        data
    }

    pub async fn fetch_many(
        &self,
        keys: Vec<String>,
        api: &ApiClient,
        dicts: &TradeDicts,
    ) -> HashMap<String, Option<String>> {
        let mut seen = HashSet::new();
        let uniq: Vec<String> = keys
            .into_iter()
            .filter(|k| seen.insert(k.clone()))
            .take(200)
            .collect();
        let mut out = HashMap::new();
        for k in uniq {
            let v = self.one(&k, api, dicts).await;
            out.insert(k, v);
        }
        out
    }
}

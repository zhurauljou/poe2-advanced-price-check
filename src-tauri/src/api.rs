use crate::files::{ban_file_path, cache_dir, write_file_atomic};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use tokio::sync::{Mutex, RwLock};

pub const TRADE: &str = "https://www.pathofexile.com";
pub const NINJA: &str = "https://poe.ninja/poe2/api";
const TIMEOUT_SECS: u64 = 20;
const MAX_SILENT_WAIT_MS: i64 = 15_000;

pub const NINJA_TYPES: &[&str] = &[
    "Currency",
    "Fragments",
    "Runes",
    "Essences",
    "Ritual",
    "Expedition",
    "Delirium",
    "Breach",
    "Abyss",
    "SoulCores",
    "UncutGems",
    "LineageSupportGems",
    "Idols",
    "Verisium",
    "Forgemarks",
];

pub const UNIQUE_TYPES: &[&str] = &[
    "UniqueWeapons",
    "UniqueArmours",
    "UniqueAccessories",
    "UniqueJewels",
    "UniqueFlasks",
    "UniqueCharms",
    "UniqueTablets",
    "UniqueSanctumRelics",
];

fn now_ms() -> i64 {
    Utc::now().timestamp_millis()
}

fn wait_text(ms: i64) -> String {
    let s = (ms as f64 / 1000.0).ceil() as i64;
    if s >= 120 {
        format!("{} min", (s as f64 / 60.0).ceil() as i64)
    } else {
        format!("{s} s")
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NinjaRow {
    pub id: String,
    pub name: String,
    pub category: String,
    pub image: Option<String>,
    pub divine: Option<f64>,
    pub volume: Option<f64>,
    pub change: Option<f64>,
    pub spark: Option<Vec<Option<f64>>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NinjaRates {
    pub chaos: Option<f64>,
    pub exalted: Option<f64>,
    pub mirror: Option<f64>,
}

#[derive(Debug, Clone, Default)]
pub struct NinjaState {
    pub league: Option<String>,
    pub at: i64,
    pub by_name: HashMap<String, NinjaRow>,
    pub by_id: HashMap<String, NinjaRow>,
    pub rates: NinjaRates,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UniquePriceInfo {
    pub divine: Option<f64>,
    pub listings: Option<i64>,
    pub change: Option<f64>,
    pub icon: Option<String>,
    pub flavour: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub struct UniquesState {
    pub league: Option<String>,
    pub at: i64,
    pub map: HashMap<String, UniquePriceInfo>,
}

struct LimitBucket {
    rules: Vec<(usize, u64)>, // (max_hits, period_secs)
    hits: Vec<i64>,
    blocked_until: i64,
}

impl LimitBucket {
    fn new(max_hits: usize, period_secs: u64) -> Self {
        Self {
            rules: vec![(max_hits, period_secs)],
            hits: Vec::new(),
            blocked_until: 0,
        }
    }

    fn compute_wait(&self, now: i64, ban_until: i64) -> i64 {
        let mut wait = (ban_until - now).max(self.blocked_until - now).max(0);
        for &(hits, period) in &self.rules {
            let p_ms = (period * 1000) as i64;
            let in_win: Vec<i64> = self
                .hits
                .iter()
                .copied()
                .filter(|t| now - *t < p_ms)
                .collect();
            if in_win.len() >= hits {
                wait = wait.max(in_win[0] + p_ms - now + 50);
            }
        }
        wait
    }
}

struct RateLimiter {
    search: LimitBucket,
    fetch: LimitBucket,
    exchange: LimitBucket,
    banned_until: Option<i64>,
}

impl RateLimiter {
    fn new() -> Self {
        Self {
            search: LimitBucket::new(5, 10),
            fetch: LimitBucket::new(12, 4),
            exchange: LimitBucket::new(4, 15),
            banned_until: None,
        }
    }

    fn bucket_mut(&mut self, kind: &str) -> &mut LimitBucket {
        match kind {
            "fetch" => &mut self.fetch,
            "exchange" => &mut self.exchange,
            _ => &mut self.search,
        }
    }

    fn bucket(&self, kind: &str) -> &LimitBucket {
        match kind {
            "fetch" => &self.fetch,
            "exchange" => &self.exchange,
            _ => &self.search,
        }
    }

    fn get_ban(&mut self) -> i64 {
        if let Some(b) = self.banned_until {
            return b;
        }
        let b = fs::read_to_string(ban_file_path())
            .ok()
            .and_then(|s| serde_json::from_str::<Value>(&s).ok())
            .and_then(|v| v.get("until").and_then(|u| u.as_i64()))
            .unwrap_or(0);
        self.banned_until = Some(b);
        b
    }

    fn set_ban(&mut self, seconds: u64) {
        let next = self.get_ban().max(now_ms() + (seconds * 1000) as i64);
        self.banned_until = Some(next);
        let body = serde_json::json!({ "until": next }).to_string();
        let _ = write_file_atomic(&ban_file_path(), body.as_bytes());
    }

    fn learn_rules(&mut self, kind: &str, headers: &reqwest::header::HeaderMap) {
        let parse = |key: &str| -> Vec<(i64, i64, i64)> {
            headers
                .get(key)
                .and_then(|v| v.to_str().ok())
                .map(|s| {
                    s.split(',')
                        .filter_map(|r| {
                            let nums: Vec<i64> =
                                r.split(':').filter_map(|x| x.trim().parse().ok()).collect();
                            if nums.len() >= 2 {
                                Some((nums[0], nums[1], nums.get(2).copied().unwrap_or(0)))
                            } else {
                                None
                            }
                        })
                        .collect()
                })
                .unwrap_or_default()
        };
        let rules = parse("x-rate-limit-ip");
        let state = parse("x-rate-limit-ip-state");
        for (_, _, ban) in &state {
            if *ban > 0 {
                self.set_ban(*ban as u64);
            }
        }
        let b = self.bucket_mut(kind);
        if !rules.is_empty() {
            b.rules = rules
                .iter()
                .map(|&(n, p, _)| ((n - 1).max(1) as usize, p.max(1) as u64))
                .collect();
        }
        let now = now_ms();
        for &(count, period, _) in &state {
            if let Some(rule) = rules.iter().find(|r| r.1 == period) {
                if period >= 60 && count >= rule.0 - 1 {
                    b.blocked_until = b.blocked_until.max(now + period * 1000);
                }
            }
        }
    }
}

#[derive(Clone)]
pub struct ApiClient {
    pub http: reqwest::Client,
    limits: Arc<Mutex<RateLimiter>>,
    generation: Arc<AtomicU64>,
    pub ninja: Arc<RwLock<NinjaState>>,
    ninja_wanted: Arc<RwLock<Option<String>>>,
    ninja_lock: Arc<Mutex<()>>,
    pub uniques: Arc<RwLock<UniquesState>>,
    uniques_lock: Arc<Mutex<()>>,
    pub offline_host: Arc<RwLock<Option<String>>>,
    on_wait: Arc<RwLock<Option<Arc<dyn Fn(i64) + Send + Sync>>>>,
}

impl ApiClient {
    pub fn new() -> Self {
        let ua = format!(
            "poe2-price-checker/{} (personal desktop tool)",
            env!("CARGO_PKG_VERSION")
        );
        let http = reqwest::Client::builder()
            .user_agent(ua)
            .timeout(Duration::from_secs(TIMEOUT_SECS))
            .gzip(true)
            .build()
            .expect("reqwest client");
        Self {
            http,
            limits: Arc::new(Mutex::new(RateLimiter::new())),
            generation: Arc::new(AtomicU64::new(0)),
            ninja: Arc::new(RwLock::new(NinjaState::default())),
            ninja_wanted: Arc::new(RwLock::new(None)),
            ninja_lock: Arc::new(Mutex::new(())),
            uniques: Arc::new(RwLock::new(UniquesState::default())),
            uniques_lock: Arc::new(Mutex::new(())),
            offline_host: Arc::new(RwLock::new(None)),
            on_wait: Arc::new(RwLock::new(None)),
        }
    }

    pub async fn set_on_wait(&self, cb: Arc<dyn Fn(i64) + Send + Sync>) {
        *self.on_wait.write().await = Some(cb);
    }

    pub fn new_generation(&self) {
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::SeqCst)
    }

    fn check_alive(&self, expected_gen: Option<u64>) -> Result<(), String> {
        if let Some(g) = expected_gen {
            if self.generation.load(Ordering::SeqCst) != g {
                return Err("⊘ Cancelled — another item was checked".to_string());
            }
        }
        Ok(())
    }

    pub async fn limit_wait(&self, kind: &str) -> i64 {
        let mut l = self.limits.lock().await;
        let ban = l.get_ban();
        let now = now_ms();
        l.bucket(kind).compute_wait(now, ban)
    }

    async fn wait_slot(&self, kind: &str, expected_gen: Option<u64>) -> Result<(), String> {
        loop {
            self.check_alive(expected_gen)?;
            let wait = {
                let mut l = self.limits.lock().await;
                let ban = l.get_ban();
                let now = now_ms();
                if ban > now {
                    return Err(format!(
                        "⏳ Trade site rate limit hit — wait {}",
                        wait_text(ban - now)
                    ));
                }
                let w = l.bucket(kind).compute_wait(now, ban);
                if w == 0 {
                    let b = l.bucket_mut(kind);
                    b.hits.push(now);
                    if b.hits.len() > 100 {
                        let extra = b.hits.len() - 100;
                        b.hits.drain(0..extra);
                    }
                }
                w
            };
            if wait == 0 {
                return Ok(());
            }
            if wait > MAX_SILENT_WAIT_MS {
                return Err(format!(
                    "⏳ Trade request limit almost used up — wait {}",
                    wait_text(wait)
                ));
            }
            if let Some(cb) = self.on_wait.read().await.as_ref() {
                cb(wait);
            }
            tokio::time::sleep(Duration::from_millis(wait as u64)).await;
        }
    }

    pub async fn trade_request(
        &self,
        kind: &str,
        url: &str,
        body: Option<&Value>,
        expected_gen: Option<u64>,
    ) -> Result<Value, String> {
        self.wait_slot(kind, expected_gen).await?;
        let req = match body {
            Some(b) => self
                .http
                .post(url)
                .header("Accept", "application/json")
                .json(b),
            None => self.http.get(url).header("Accept", "application/json"),
        };
        let res = req.send().await.map_err(|e| e.to_string())?;
        let status = res.status();
        let headers = res.headers().clone();
        self.limits.lock().await.learn_rules(kind, &headers);
        if status.as_u16() == 429 {
            let ra = headers
                .get("retry-after")
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok())
                .unwrap_or(60);
            self.limits.lock().await.set_ban(ra);
            return Err(format!(
                "⏳ Trade site rate limit hit — wait {}",
                wait_text((ra * 1000) as i64)
            ));
        }
        let data: Option<Value> = res.json().await.ok();
        if !status.is_success() {
            let msg = data
                .as_ref()
                .and_then(|d| d.get("error"))
                .and_then(|e| e.get("message"))
                .and_then(|m| m.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("Trade site responded {}", status.as_u16()));
            return Err(msg);
        }
        data.ok_or_else(|| "Empty JSON response from trade site".to_string())
    }

    pub async fn fetch_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let res = self.http.get(url).send().await.map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("{url} → {}", res.status().as_u16()));
        }
        res.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| e.to_string())
    }

    pub async fn get_json(&self, url: &str) -> Result<Value, String> {
        let res = self
            .http
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("{url} → {}", res.status().as_u16()));
        }
        res.json().await.map_err(|e| e.to_string())
    }

    pub fn cache_age_hours(name: &str) -> f64 {
        let f = cache_dir().join(name);
        fs::metadata(&f)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map_or(f64::INFINITY, |d| d.as_secs_f64() / 3600.0)
    }

    pub async fn cached(&self, name: &str, url: &str, max_age_h: u64) -> Result<Value, String> {
        let f = cache_dir().join(name);
        let fresh = fs::metadata(&f)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map_or(false, |d| d < Duration::from_secs(max_age_h * 3600));
        if fresh {
            if let Ok(text) = tokio::fs::read_to_string(&f).await {
                if let Ok(v) = serde_json::from_str::<Value>(&text) {
                    return Ok(v);
                }
            }
        }
        let host = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_string()));
        match self.get_json(url).await {
            Ok(data) => {
                if let Ok(text) = serde_json::to_string(&data) {
                    let _ = write_file_atomic(&f, text.as_bytes());
                }
                let mut off = self.offline_host.write().await;
                if *off == host {
                    *off = None;
                }
                Ok(data)
            }
            Err(e) => {
                if let Ok(text) = fs::read_to_string(&f) {
                    if let Ok(old) = serde_json::from_str::<Value>(&text) {
                        *self.offline_host.write().await = host;
                        return Ok(old);
                    }
                }
                Err(e)
            }
        }
    }

    pub async fn clear_cache(&self, prefix_only: Option<&[&str]>) {
        if let Ok(entries) = fs::read_dir(cache_dir()) {
            for ent in entries.flatten() {
                let name = ent.file_name().to_string_lossy().to_string();
                if let Some(prefixes) = prefix_only {
                    if !prefixes.iter().any(|p| name.starts_with(p)) {
                        continue;
                    }
                }
                let _ = fs::remove_file(ent.path());
            }
        }
        if prefix_only.is_none() {
            self.ninja.write().await.at = 0;
            self.uniques.write().await.at = 0;
        }
    }

    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>, String> {
        let res = self
            .http
            .get(url)
            .header("Accept", "application/json")
            .send()
            .await
            .map_err(|e| e.to_string())?;
        if !res.status().is_success() {
            return Err(format!("{url} → {}", res.status().as_u16()));
        }
        res.bytes()
            .await
            .map(|b| b.to_vec())
            .map_err(|e| e.to_string())
    }

    pub async fn cached_bytes(&self, name: &str, url: &str, max_age_h: u64) -> Result<Vec<u8>, String> {
        let f = cache_dir().join(name);
        let fresh = fs::metadata(&f)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map_or(false, |d| d < Duration::from_secs(max_age_h * 3600));
        if fresh {
            if let Ok(bytes) = tokio::fs::read(&f).await {
                if !bytes.is_empty() {
                    return Ok(bytes);
                }
            }
        }
        let host = reqwest::Url::parse(url)
            .ok()
            .and_then(|u| u.host_str().map(|s| s.to_string()));
        match self.get_bytes(url).await {
            Ok(bytes) => {
                let _ = write_file_atomic(&f, &bytes);
                let mut off = self.offline_host.write().await;
                if *off == host {
                    *off = None;
                }
                Ok(bytes)
            }
            Err(e) => {
                if let Ok(old) = fs::read(&f) {
                    if !old.is_empty() {
                        *self.offline_host.write().await = host;
                        return Ok(old);
                    }
                }
                Err(e)
            }
        }
    }

    pub async fn trade_stats_bytes(&self) -> Result<Vec<u8>, String> {
        self.cached_bytes("stats.json", &format!("{TRADE}/api/trade2/data/stats"), 24)
            .await
    }
    pub async fn trade_items_bytes(&self) -> Result<Vec<u8>, String> {
        self.cached_bytes("items.json", &format!("{TRADE}/api/trade2/data/items"), 24)
            .await
    }
    pub async fn trade_static_bytes(&self) -> Result<Vec<u8>, String> {
        self.cached_bytes(
            "static.json",
            &format!("{TRADE}/api/trade2/data/static"),
            24,
        )
        .await
    }
    pub async fn trade_leagues_bytes(&self) -> Result<Vec<u8>, String> {
        self.cached_bytes(
            "leagues.json",
            &format!("{TRADE}/api/trade2/data/leagues"),
            6,
        )
        .await
    }

    pub async fn trade_stats(&self) -> Result<Value, String> {
        self.cached("stats.json", &format!("{TRADE}/api/trade2/data/stats"), 24)
            .await
    }
    pub async fn trade_items(&self) -> Result<Value, String> {
        self.cached("items.json", &format!("{TRADE}/api/trade2/data/items"), 24)
            .await
    }
    pub async fn trade_static(&self) -> Result<Value, String> {
        self.cached(
            "static.json",
            &format!("{TRADE}/api/trade2/data/static"),
            24,
        )
        .await
    }
    pub async fn trade_leagues(&self) -> Result<Value, String> {
        self.cached(
            "leagues.json",
            &format!("{TRADE}/api/trade2/data/leagues"),
            6,
        )
        .await
    }

    pub async fn load_ninja(&self, league: &str, force: bool) -> Result<NinjaRates, String> {
        *self.ninja_wanted.write().await = Some(league.to_string());
        if !force {
            let n = self.ninja.read().await;
            if n.league.as_deref() == Some(league) && now_ms() - n.at < 15 * 60_000 {
                return Ok(n.rates.clone());
            }
        }
        let _guard = self.ninja_lock.lock().await;
        if !force {
            let n = self.ninja.read().await;
            if n.league.as_deref() == Some(league) && now_ms() - n.at < 15 * 60_000 {
                return Ok(n.rates.clone());
            }
        }

        let q = urlencoding::encode(league);
        let mut futs = Vec::with_capacity(NINJA_TYPES.len());
        for &cat in NINJA_TYPES {
            let url = format!("{NINJA}/economy/exchange/current/overview?league={q}&type={cat}");
            let this = self.clone();
            futs.push(async move { (cat, this.get_bytes(&url).await.ok()) });
        }
        let results = futures_join_all(futs).await;

        let mut by_name = HashMap::new();
        let mut by_id = HashMap::new();
        let mut core_chaos: Option<f64> = None;
        let mut core_exalted: Option<f64> = None;

        for (cat, data_opt) in results {
            let Some(raw) = data_opt else { continue };
            let Ok(d) = serde_json::from_slice::<NinjaExchangeOverview>(&raw) else {
                continue;
            };
            if let Some(ref core) = d.core {
                if let Some(ref cr) = core.rates {
                    if cr.chaos.is_some() {
                        core_chaos = cr.chaos;
                    }
                    if cr.exalted.is_some() {
                        core_exalted = cr.exalted;
                    }
                }
            }
            let mut meta: HashMap<&str, &NinjaExchangeItem> = HashMap::new();
            for it in &d.items {
                if let Some(id) = it.id.as_deref() {
                    meta.insert(id, it);
                }
            }
            if let Some(ref core) = d.core {
                for it in &core.items {
                    if let Some(id) = it.id.as_deref() {
                        meta.insert(id, it);
                    }
                }
            }
            for ln in &d.lines {
                let Some(id) = ln.id.as_deref() else {
                    continue;
                };
                let Some(it) = meta.get(id) else { continue };
                let Some(name) = it.name.as_deref() else {
                    continue;
                };
                let image = it
                    .image
                    .as_deref()
                    .filter(|p| !p.is_empty())
                    .map(|p| {
                        if p.starts_with("http://") || p.starts_with("https://") {
                            p.to_string()
                        } else {
                            format!("https://web.poecdn.com{p}")
                        }
                    });
                let spark = ln.sparkline.as_ref().and_then(|s| s.data.clone());
                let change = ln.sparkline.as_ref().and_then(|s| s.total_change);
                let row = NinjaRow {
                    id: id.to_string(),
                    name: name.to_string(),
                    category: cat.to_string(),
                    image,
                    divine: ln.primary_value,
                    volume: ln.volume_primary_value,
                    change,
                    spark,
                };
                by_name.insert(name.to_string(), row.clone());
                by_id.insert(id.to_string(), row);
            }
        }

        if by_name.is_empty() {
            let wanted = self.ninja_wanted.read().await.clone();
            if wanted.as_deref() == Some(league) {
                let mut n = self.ninja.write().await;
                if n.league.as_deref() != Some(league) {
                    *n = NinjaState {
                        league: Some(league.to_string()),
                        ..Default::default()
                    };
                }
            }
            return Err(format!("poe.ninja returned no prices for league {league}"));
        }

        if self.ninja_wanted.read().await.as_deref() != Some(league) {
            return Ok(self.ninja.read().await.rates.clone());
        }

        let per = |id: &str| {
            by_id
                .get(id)
                .and_then(|r| r.divine)
                .filter(|v| *v != 0.0)
                .map(|v| 1.0 / v)
        };
        let rates = NinjaRates {
            chaos: per("chaos").or(core_chaos),
            exalted: per("exalted").or(core_exalted),
            mirror: by_id.get("mirror").and_then(|r| r.divine),
        };
        let mut n = self.ninja.write().await;
        *n = NinjaState {
            league: Some(league.to_string()),
            at: now_ms(),
            by_name,
            by_id,
            rates: rates.clone(),
        };
        Ok(rates)
    }

    pub async fn unique_price(
        &self,
        league: &str,
        name: &str,
        base_type: &str,
    ) -> Result<Option<UniquePriceInfo>, String> {
        let needs_load = {
            let u = self.uniques.read().await;
            u.league.as_deref() != Some(league) || now_ms() - u.at > 15 * 60_000
        };
        if needs_load {
            let _guard = self.uniques_lock.lock().await;
            let still_needs = {
                let u = self.uniques.read().await;
                u.league.as_deref() != Some(league) || now_ms() - u.at > 15 * 60_000
            };
            if still_needs {
                let q = urlencoding::encode(league);
                let mut futs = Vec::with_capacity(UNIQUE_TYPES.len());
                for &ut in UNIQUE_TYPES {
                    let url =
                        format!("{NINJA}/economy/stash/current/item/overview?league={q}&type={ut}");
                    let this = self.clone();
                    futs.push(async move { this.get_bytes(&url).await.ok() });
                }
                let results = futures_join_all(futs).await;
                if results.iter().all(|r| r.is_none()) {
                    return Err("poe.ninja: no unique prices".to_string());
                }
                let mut map = HashMap::new();
                for raw in results.into_iter().flatten() {
                    let Ok(d) = serde_json::from_slice::<NinjaUniqueOverview>(&raw) else {
                        continue;
                    };
                    for ln in d.lines {
                        let (Some(nm), Some(bt)) = (ln.name, ln.base_type) else {
                            continue;
                        };
                        map.insert(
                            format!("{nm}|{bt}"),
                            UniquePriceInfo {
                                divine: ln.primary_value,
                                listings: ln.listing_count,
                                change: ln.spark_line.and_then(|s| s.total_change),
                                icon: ln.icon,
                                flavour: ln.flavour_text,
                            },
                        );
                    }
                }
                *self.uniques.write().await = UniquesState {
                    league: Some(league.to_string()),
                    at: now_ms(),
                    map,
                };
            }
        }
        let u = self.uniques.read().await;
        Ok(u.map.get(&format!("{name}|{base_type}")).cloned())
    }
}

async fn futures_join_all<F, T>(futs: Vec<F>) -> Vec<T>
where
    F: std::future::Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let mut handles = Vec::with_capacity(futs.len());
    for f in futs {
        handles.push(tokio::spawn(f));
    }
    let mut out = Vec::with_capacity(handles.len());
    for h in handles {
        if let Ok(v) = h.await {
            out.push(v);
        }
    }
    out
}

#[derive(Deserialize)]
struct NinjaExchangeOverview {
    #[serde(default)]
    lines: Vec<NinjaExchangeLine>,
    #[serde(default)]
    items: Vec<NinjaExchangeItem>,
    core: Option<NinjaExchangeCore>,
}

#[derive(Deserialize)]
struct NinjaExchangeCore {
    #[serde(default)]
    items: Vec<NinjaExchangeItem>,
    rates: Option<NinjaCoreRates>,
}

#[derive(Deserialize)]
struct NinjaCoreRates {
    chaos: Option<f64>,
    exalted: Option<f64>,
}

#[derive(Deserialize)]
struct NinjaExchangeItem {
    id: Option<String>,
    name: Option<String>,
    image: Option<String>,
}

#[derive(Deserialize)]
struct NinjaExchangeLine {
    id: Option<String>,
    #[serde(rename = "primaryValue")]
    primary_value: Option<f64>,
    #[serde(rename = "volumePrimaryValue")]
    volume_primary_value: Option<f64>,
    sparkline: Option<NinjaSparkline>,
}

#[derive(Deserialize)]
struct NinjaSparkline {
    data: Option<Vec<Option<f64>>>,
    #[serde(rename = "totalChange")]
    total_change: Option<f64>,
}

#[derive(Deserialize)]
struct NinjaUniqueOverview {
    #[serde(default)]
    lines: Vec<NinjaUniqueLine>,
}

#[derive(Deserialize)]
struct NinjaUniqueLine {
    name: Option<String>,
    #[serde(rename = "baseType")]
    base_type: Option<String>,
    #[serde(rename = "primaryValue")]
    primary_value: Option<f64>,
    #[serde(rename = "listingCount")]
    listing_count: Option<i64>,
    #[serde(rename = "sparkLine")]
    spark_line: Option<NinjaUniqueSpark>,
    icon: Option<String>,
    #[serde(rename = "flavourText")]
    flavour_text: Option<String>,
}

#[derive(Deserialize)]
struct NinjaUniqueSpark {
    #[serde(rename = "totalChange")]
    total_change: Option<f64>,
}

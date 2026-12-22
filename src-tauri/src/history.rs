use crate::files::{user_data_dir, write_file_atomic};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

const MAX_HISTORY: usize = 50;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryEntry {
    pub id: String,
    pub at: i64,
    pub name: String,
    pub base_type: String,
    pub rarity: String,
    pub league: Option<String>,
    pub ilvl: Option<u32>,
    pub quality: u32,
    pub text: String,
    pub est: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_at: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryBrief {
    pub id: String,
    pub at: i64,
    pub name: String,
    pub base_type: String,
    pub rarity: String,
    pub league: Option<String>,
    pub ilvl: Option<u32>,
    pub quality: u32,
    pub est: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_at: Option<i64>,
}

pub struct HistoryStore {
    list: Vec<HistoryEntry>,
    seq: u64,
    dirty: bool,
}

impl HistoryStore {
    fn path() -> PathBuf {
        user_data_dir().join("history.json")
    }

    pub fn load() -> Self {
        let list = fs::read_to_string(Self::path())
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<HistoryEntry>>(&s).ok())
            .unwrap_or_default();
        Self {
            list,
            seq: 0,
            dirty: false,
        }
    }

    pub fn flush(&mut self) {
        if !self.dirty {
            return;
        }
        if let Ok(json) = serde_json::to_string(&self.list) {
            let _ = write_file_atomic(&Self::path(), json.as_bytes());
            self.dirty = false;
        }
    }

    pub fn add(
        &mut self,
        name: String,
        base_type: String,
        rarity: String,
        league: Option<String>,
        ilvl: Option<u32>,
        quality: u32,
        text: String,
    ) -> String {
        let now = Utc::now().timestamp_millis();
        let id = format!("{:x}-{:x}", now, self.seq);
        self.seq = self.seq.wrapping_add(1);
        self.list.insert(
            0,
            HistoryEntry {
                id: id.clone(),
                at: now,
                name,
                base_type,
                rarity,
                league,
                ilvl,
                quality,
                text,
                est: None,
                est_at: None,
            },
        );
        if self.list.len() > MAX_HISTORY {
            self.list.truncate(MAX_HISTORY);
        }
        self.dirty = true;
        id
    }

    pub fn set_price(&mut self, id: &str, est: f64) {
        if !est.is_finite() {
            return;
        }
        if let Some(e) = self.list.iter_mut().find(|x| x.id == id) {
            e.est = Some(est);
            e.est_at = Some(Utc::now().timestamp_millis());
            self.dirty = true;
        }
    }

    pub fn get(&self, id: &str) -> Option<&HistoryEntry> {
        self.list.iter().find(|x| x.id == id)
    }

    pub fn previous(
        &self,
        name: &str,
        base_type: &str,
        rarity: &str,
        league: Option<&str>,
        ilvl: Option<u32>,
        quality: u32,
        except_id: &str,
    ) -> Option<(f64, i64)> {
        self.list
            .iter()
            .find(|x| {
                x.id != except_id
                    && x.est.is_some()
                    && x.name == name
                    && x.base_type == base_type
                    && x.rarity == rarity
                    && x.league.as_deref() == league
                    && x.ilvl == ilvl
                    && x.quality == quality
            })
            .and_then(|x| Some((x.est?, x.est_at.unwrap_or(x.at))))
    }

    pub fn brief(&self) -> Vec<HistoryBrief> {
        self.list
            .iter()
            .map(|e| HistoryBrief {
                id: e.id.clone(),
                at: e.at,
                name: e.name.clone(),
                base_type: e.base_type.clone(),
                rarity: e.rarity.clone(),
                league: e.league.clone(),
                ilvl: e.ilvl,
                quality: e.quality,
                est: e.est,
                est_at: e.est_at,
            })
            .collect()
    }
}

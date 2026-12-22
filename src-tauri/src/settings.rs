use crate::files::{user_data_dir, write_file_atomic};
use crate::hotkeys::DEFAULT_HOTKEY;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowPos {
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default)]
    pub league: Option<String>,
    #[serde(default = "default_hotkey")]
    pub hotkey: String,
    #[serde(default = "default_true")]
    pub hotkey_game_only: bool,
    #[serde(default)]
    pub start_with_windows: bool,
    #[serde(default = "default_demand_level")]
    pub demand_level: u32,
    #[serde(default = "default_ui_lang")]
    pub ui_lang: String,
    #[serde(default = "default_client_lang")]
    pub client_lang: String,
    #[serde(default = "default_scale")]
    pub ui_scale: f64,
    #[serde(default = "default_wide")]
    pub wide_window: String,
    #[serde(default)]
    pub window_pos: Option<WindowPos>,
    #[serde(default = "default_true")]
    pub search_online: bool,
    #[serde(default = "default_true")]
    pub search_flex: bool,
    #[serde(default = "default_price_currency")]
    pub price_currency: String,
    #[serde(default)]
    pub known_leagues: Option<Vec<String>>,
    #[serde(default)]
    pub welcomed: bool,
    #[serde(default = "default_true")]
    pub hotkey_v2: bool,
    #[serde(flatten)]
    pub extra: HashMap<String, Value>,
}

fn default_hotkey() -> String {
    DEFAULT_HOTKEY.to_string()
}
fn default_true() -> bool {
    true
}
fn default_demand_level() -> u32 {
    90
}
fn default_ui_lang() -> String {
    "en".to_string()
}
fn default_client_lang() -> String {
    "auto".to_string()
}
fn default_scale() -> f64 {
    1.0
}
fn default_wide() -> String {
    "off".to_string()
}
fn default_price_currency() -> String {
    "any".to_string()
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            league: None,
            hotkey: default_hotkey(),
            hotkey_game_only: true,
            start_with_windows: false,
            demand_level: 90,
            ui_lang: default_ui_lang(),
            client_lang: default_client_lang(),
            ui_scale: 1.0,
            wide_window: default_wide(),
            window_pos: None,
            search_online: true,
            search_flex: true,
            price_currency: default_price_currency(),
            known_leagues: None,
            welcomed: false,
            hotkey_v2: true,
            extra: HashMap::new(),
        }
    }
}

impl Settings {
    fn path() -> PathBuf {
        user_data_dir().join("settings.json")
    }

    pub fn load() -> Self {
        let p = Self::path();
        match fs::read_to_string(&p) {
            Ok(text) => match serde_json::from_str::<Settings>(&text) {
                Ok(mut s) => {
                    if !s.hotkey_v2 {
                        if s.hotkey == "CommandOrControl+D" {
                            s.hotkey = DEFAULT_HOTKEY.to_string();
                        }
                        s.hotkey_v2 = true;
                        let _ = s.save();
                    }
                    s
                }
                Err(_) => {
                    let bad = p.with_extension("json.bad");
                    let _ = fs::copy(&p, &bad);
                    Self::default()
                }
            },
            Err(_) => Self::default(),
        }
    }

    pub fn save(&self) -> std::io::Result<()> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        write_file_atomic(&Self::path(), json.as_bytes())
    }
}

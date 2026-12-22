use crate::files::write_file_atomic;
use crate::stats::StatsIndex;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime};

const EE2: &str =
    "https://raw.githubusercontent.com/Kvan7/Exiled-Exchange-2/master/renderer/public/data";
const SEP: &str = "--------";

static RU_HEADER: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\{ (.*) \}$").unwrap());
static RU_TIER: Lazy<Regex> = Lazy::new(|| Regex::new(r"\((?:Уровень|Ранг): (\d+)\)").unwrap());
static RU_BOOST: Lazy<Regex> = Lazy::new(|| Regex::new(r"— (\d+)% увеличение$").unwrap());
static RU_SUPERIOR: Lazy<Regex> = Lazy::new(|| Regex::new(r"^(.*) высокого качества$").unwrap());
static RU_AUG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i) \(([^()]*[а-яё][^()]*)\)").unwrap());
static QUOTED: Lazy<Regex> = Lazy::new(|| Regex::new(r#""([^"]+)""#).unwrap());
static MOD_TAG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r" \((implicit|enchant|rune|crafted|fractured|desecrated)\)$").unwrap());
static HEADER_LINE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\{.*\}$").unwrap());
static REQ_LVL: Lazy<Regex> = Lazy::new(|| Regex::new(r"Уровень").unwrap());
static REQ_STR: Lazy<Regex> = Lazy::new(|| Regex::new(r"Сила|Сил(?![а-яё])").unwrap());
static REQ_DEX: Lazy<Regex> = Lazy::new(|| Regex::new(r"Ловкость|Ловк(?![а-яё])").unwrap());
static REQ_INT: Lazy<Regex> = Lazy::new(|| Regex::new(r"Интеллект|Инт(?![а-яё])").unwrap());

const RU_PROPS: &[(&str, &str)] = &[
    ("Уровень предмета", "Item Level"),
    ("Качество", "Quality"),
    ("Броня", "Armour"),
    ("Уклонение", "Evasion Rating"),
    ("Энергетический щит", "Energy Shield"),
    ("Рунический барьер", "Runic Ward"),
    ("Дух", "Spirit"),
    ("Физический урон", "Physical Damage"),
    ("Урон от огня", "Fire Damage"),
    ("Урон от холода", "Cold Damage"),
    ("Урон от молнии", "Lightning Damage"),
    ("Урон от стихий", "Elemental Damage"),
    ("Урон хаосом", "Chaos Damage"),
    ("Шанс крит. попадания", "Critical Hit Chance"),
    ("Атак в секунду", "Attacks per Second"),
    ("Шанс блока", "Block chance"),
    ("Размер стопки", "Stack Size"),
    ("Гнезда", "Sockets"),
    ("Требуется", "Requires"),
    ("Примечание", "Note"),
    ("Радиус", "Radius"),
    ("Дарует умение", "Grants Skill"),
    ("Время перезарядки", "Reload Time"),
    ("Ячейки оберегов", "Charm Slots"),
    ("Ограничение", "Limited to"),
    ("Уровень", "Level"),
];

fn ru_rarity(s: &str) -> &str {
    match s {
        "Обычный" => "Normal",
        "Волшебный" => "Magic",
        "Редкий" => "Rare",
        "Уникальный" => "Unique",
        "Камень" => "Gem",
        "Валюта" => "Currency",
        other => other,
    }
}

fn ru_flag(s: &str) -> Option<&'static str> {
    match s {
        "Осквернено" => Some("Corrupted"),
        "Дважды осквернено" => Some("Twice Corrupted"),
        "Отражено" => Some("Mirrored"),
        "Освящено" => Some("Sanctified"),
        "Неопознано" => Some("Unidentified"),
        "Расколотый предмет" => Some("Fractured Item"),
        "Очернённый предмет" => Some("Desecrated Item"),
        _ => None,
    }
}

fn ru_kind(k: &str) -> String {
    let kl = k.to_lowercase();
    let side = if kl.contains("префикс") {
        Some("Prefix Modifier")
    } else if kl.contains("суффикс") {
        Some("Suffix Modifier")
    } else {
        None
    };
    let pre = if kl.contains("очерн") {
        "Desecrated "
    } else if kl.contains("расколот") {
        "Fractured "
    } else if kl.contains("ремесл") {
        "Crafted "
    } else {
        ""
    };
    if let Some(s) = side {
        return format!("{pre}{s}");
    }
    if kl.contains("улучшени") && kl.contains("осквернени") {
        "Corruption Enhancement".to_string()
    } else if kl.contains("осквернени") {
        "Corrupted Implicit Modifier".to_string()
    } else if kl.contains("собственное") {
        "Implicit Modifier".to_string()
    } else if kl.contains("уникальное") {
        "Unique Modifier".to_string()
    } else if kl.contains("улучшение") {
        "Enhancement".to_string()
    } else {
        format!("{pre}Modifier")
    }
}

fn plural_class(c: &str) -> String {
    match c {
        "Staff" => "Staves".to_string(),
        "Quarterstaff" | "Warstaff" => "Quarterstaves".to_string(),
        "Focus" => "Foci".to_string(),
        "Gloves" => "Gloves".to_string(),
        "Boots" => "Boots".to_string(),
        "Shield" | "TowerShield" => "Tower Shields".to_string(),
        "CrestShield" => "Crest Shields".to_string(),
        "Targe" => "Targes".to_string(),
        "TrapTool" => "Traps".to_string(),
        _ if c.ends_with('s') => c.to_string(),
        _ => format!("{c}s"),
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Ee2Item {
    name: String,
    #[serde(rename = "refName")]
    ref_name: String,
    namespace: String,
    craftable: Option<Ee2Craftable>,
    unique: Option<Ee2Unique>,
}
#[derive(Debug, Clone, Deserialize)]
struct Ee2Craftable {
    category: Option<String>,
}
#[derive(Debug, Clone, Deserialize)]
struct Ee2Unique {
    base: Option<String>,
}

#[derive(Clone)]
struct BaseEntry {
    ru: String,
    en: String,
    category: Option<String>,
}

#[derive(Default)]
pub struct ClientLang {
    lang: Option<String>,
    items: HashMap<String, Vec<Ee2Item>>,
    uniques: HashMap<String, Vec<Ee2Item>>,
    bases: Vec<BaseEntry>,
    by_en: HashMap<String, BaseEntry>,
}

impl ClientLang {
    pub fn reset(&mut self) {
        self.lang = None;
        self.items.clear();
        self.uniques.clear();
        self.bases.clear();
        self.by_en.clear();
    }

    pub fn detect(text: &str, setting: &str) -> String {
        if setting != "auto" {
            return setting.to_string();
        }
        if text.starts_with("Класс предмета: ") {
            "ru".to_string()
        } else {
            "en".to_string()
        }
    }

    fn parse_ndjson(text: &str) -> (HashMap<String, Vec<Ee2Item>>, HashMap<String, Vec<Ee2Item>>, Vec<BaseEntry>) {
        let mut items: HashMap<String, Vec<Ee2Item>> = HashMap::new();
        let mut uniques: HashMap<String, Vec<Ee2Item>> = HashMap::new();
        let mut bases: Vec<BaseEntry> = Vec::new();
        for line in text.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let Ok(x) = serde_json::from_str::<Ee2Item>(line) else {
                continue;
            };
            if x.namespace == "ITEM" {
                if let Some(ref c) = x.craftable {
                    bases.push(BaseEntry {
                        ru: x.name.clone(),
                        en: x.ref_name.clone(),
                        category: c.category.clone(),
                    });
                }
            }
            let map = if x.namespace == "UNIQUE" {
                &mut uniques
            } else {
                &mut items
            };
            map.entry(x.name.clone()).or_default().push(x);
        }
        bases.sort_by(|a, b| b.ru.len().cmp(&a.ru.len()));
        (items, uniques, bases)
    }

    pub async fn ensure_loaded(&mut self, lang: &str, cache_dir: &Path, client: &reqwest::Client) -> Result<(), String> {
        if lang != "ru" {
            self.reset();
            return Ok(());
        }
        if self.lang.as_deref() == Some(lang) {
            return Ok(());
        }
        let file = cache_dir.join(format!("ee2-{lang}-items.ndjson"));
        let fresh = fs::metadata(&file)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .map_or(false, |d| d < Duration::from_secs(7 * 24 * 3600));
        let text = if fresh {
            fs::read_to_string(&file).map_err(|e| e.to_string())?
        } else {
            let url = format!("{EE2}/{lang}/items.ndjson");
            match client.get(&url).send().await {
                Ok(r) if r.status().is_success() => {
                    let t = r.text().await.map_err(|e| e.to_string())?;
                    let (_, _, b) = Self::parse_ndjson(&t);
                    if b.len() >= 100 {
                        let _ = write_file_atomic(&file, t.as_bytes());
                        t
                    } else {
                        fs::read_to_string(&file).map_err(|e| e.to_string())?
                    }
                }
                _ => fs::read_to_string(&file).map_err(|e| e.to_string())?,
            }
        };
        let (items, uniques, bases) = Self::parse_ndjson(&text);
        self.by_en = bases.iter().map(|b| (b.en.clone(), b.clone())).collect();
        self.items = items;
        self.uniques = uniques;
        self.bases = bases;
        self.lang = Some(lang.to_string());
        Ok(())
    }

    pub fn to_english(&self, text: &str, lang: &str, stats: &StatsIndex) -> String {
        if lang != "ru" || self.lang.as_deref() != Some("ru") || !text.starts_with("Класс предмета: ") {
            return text.to_string();
        }
        let lines: Vec<&str> = text.split('\n').map(|l| l.trim_end_matches('\r')).collect();
        let sep_at = lines.iter().position(|l| l.trim() == SEP).unwrap_or(lines.len());
        let head: Vec<&str> = lines[..sep_at]
            .iter()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();
        let rarity_ru = head
            .iter()
            .find(|l| l.starts_with("Редкость: "))
            .map(|l| l["Редкость: ".len()..].trim())
            .unwrap_or("");
        let rarity = ru_rarity(rarity_ru);
        let names: Vec<&str> = head
            .iter()
            .copied()
            .filter(|l| !l.starts_with("Класс предмета: ") && !l.starts_with("Редкость: "))
            .collect();

        let base_of = |ru: &str| -> Option<BaseEntry> {
            let s = RU_SUPERIOR
                .captures(ru)
                .map(|c| c.get(1).unwrap().as_str())
                .unwrap_or(ru);
            if let Some(exact) = self
                .items
                .get(s)
                .and_then(|v| v.iter().find(|x| x.namespace == "ITEM"))
            {
                if let Some(b) = self.by_en.get(&exact.ref_name) {
                    return Some(b.clone());
                }
                return Some(BaseEntry {
                    ru: s.to_string(),
                    en: exact.ref_name.clone(),
                    category: exact.craftable.as_ref().and_then(|c| c.category.clone()),
                });
            }
            self.bases.iter().find(|b| s.contains(&b.ru)).cloned()
        };

        let mut category: Option<String> = None;
        let en_names: Vec<String> = if rarity == "Unique" && names.len() >= 2 {
            let base = base_of(names[1]);
            let u = self.uniques.get(names[0]);
            let hit = u.and_then(|list| {
                list.iter()
                    .find(|x| {
                        base.as_ref().map_or(false, |b| {
                            x.unique
                                .as_ref()
                                .and_then(|u| u.base.as_deref())
                                == Some(b.en.as_str())
                        })
                    })
                    .or_else(|| list.first())
            });
            category = base.as_ref().and_then(|b| b.category.clone());
            vec![
                hit.map(|h| h.ref_name.clone())
                    .unwrap_or_else(|| names[0].to_string()),
                base.map(|b| b.en).unwrap_or_else(|| names[1].to_string()),
            ]
        } else if rarity == "Rare" && names.len() >= 2 {
            let base = base_of(names[1]);
            category = base.as_ref().and_then(|b| b.category.clone());
            vec![
                names[0].to_string(),
                base.map(|b| b.en).unwrap_or_else(|| names[1].to_string()),
            ]
        } else if rarity == "Magic" || rarity == "Normal" {
            let last = names.last().copied().unwrap_or("");
            let base = base_of(last);
            category = base.as_ref().and_then(|b| b.category.clone());
            vec![base.map(|b| b.en).unwrap_or_else(|| last.to_string())]
        } else {
            names
                .iter()
                .map(|n| {
                    self.items
                        .get(*n)
                        .and_then(|v| v.first())
                        .map(|x| x.ref_name.clone())
                        .unwrap_or_else(|| (*n).to_string())
                })
                .collect()
        };

        let class_ru = lines[0]["Класс предмета: ".len()..].trim();
        let mut out = vec![
            format!(
                "Item Class: {}",
                category
                    .as_deref()
                    .map(plural_class)
                    .unwrap_or_else(|| class_ru.to_string())
            ),
            format!("Rarity: {rarity}"),
        ];
        out.extend(en_names);

        let rest = &lines[sep_at..];
        let mut i = 0;
        while i < rest.len() {
            let raw = rest[i];
            let l = raw.trim();
            if let Some(fl) = ru_flag(l) {
                out.push(fl.to_string());
                i += 1;
                continue;
            }
            if let Some(h) = RU_HEADER.captures(l) {
                let inner = &h[1];
                let kind = inner.split(" — ").next().unwrap_or(inner);
                let name = QUOTED.captures(kind).map(|c| c[1].to_string());
                let tier = RU_TIER.captures(kind).map(|c| c[1].to_string());
                let boost = RU_BOOST.captures(inner).map(|c| c[1].to_string());
                let kind_no_name = kind.split('"').next().unwrap_or(kind);
                let mut s = format!("{{ {}", ru_kind(kind_no_name));
                if let Some(n) = name {
                    s.push_str(&format!(" \"{n}\""));
                }
                if let Some(t) = tier {
                    s.push_str(&format!(" (Tier: {t})"));
                }
                if let Some(b) = boost {
                    s.push_str(&format!(" — {b}% Increased"));
                }
                s.push_str(" }");
                out.push(s);
                i += 1;
                continue;
            }
            if let Some((ru_k, en_k)) = RU_PROPS
                .iter()
                .find(|(ru, _)| l.starts_with(&format!("{ru}: ")))
            {
                let mut v = l[ru_k.len() + 2..].to_string();
                if *en_k == "Requires" {
                    v = REQ_LVL.replace_all(&v, "Level").into_owned();
                    v = REQ_STR.replace_all(&v, "Str").into_owned();
                    v = REQ_DEX.replace_all(&v, "Dex").into_owned();
                    v = REQ_INT.replace_all(&v, "Int").into_owned();
                }
                v = RU_AUG.replace_all(&v, " (augmented)").into_owned();
                out.push(format!("{en_k}: {v}"));
                i += 1;
                continue;
            }
            if let Some((body, tag, unscalable)) = mod_body(l) {
                let wrap = |en: &str| {
                    format!(
                        "{en}{}{}",
                        tag.unwrap_or(""),
                        if unscalable { " — Unscalable Value" } else { "" }
                    )
                };
                if let Some(en) = stats.local_to_english(body) {
                    out.push(wrap(&en));
                    i += 1;
                    continue;
                }
                if i + 1 < rest.len() {
                    if let Some((nb, nt, nu)) = mod_body(rest[i + 1].trim()) {
                        if nt == tag {
                            if let Some(en) = stats.local_to_english(&format!("{body}\n{nb}")) {
                                let parts: Vec<&str> = en.split('\n').collect();
                                if parts.len() == 2 {
                                    out.push(wrap(parts[0]));
                                    out.push(format!(
                                        "{}{}{}",
                                        parts[1],
                                        nt.unwrap_or(""),
                                        if nu { " — Unscalable Value" } else { "" }
                                    ));
                                    i += 2;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
            out.push(raw.replace(" — Неизменяемое значение", " — Unscalable Value"));
            i += 1;
        }
        out.join("\n")
    }
}

fn mod_body(l: &str) -> Option<(&str, Option<&str>, bool)> {
    if l.is_empty() || l == SEP || HEADER_LINE.is_match(l) {
        return None;
    }
    let (body0, unscalable) = match l.strip_suffix(" — Неизменяемое значение") {
        Some(s) => (s, true),
        None => (l, false),
    };
    if let Some(m) = MOD_TAG.find(body0) {
        Some((&body0[..m.start()], Some(m.as_str()), unscalable))
    } else {
        Some((body0, None, unscalable))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_1_0_classes_and_detects_ru() {
        assert_eq!(plural_class("Shield"), "Tower Shields");
        assert_eq!(plural_class("TowerShield"), "Tower Shields");
        assert_eq!(plural_class("CrestShield"), "Crest Shields");
        assert_eq!(plural_class("Targe"), "Targes");
        assert_eq!(plural_class("Warstaff"), "Quarterstaves");
        assert_eq!(plural_class("TrapTool"), "Traps");
        assert_eq!(ClientLang::detect("Класс предмета: Шлемы\n", "auto"), "ru");
        assert_eq!(ClientLang::detect("Item Class: Helmets\n", "auto"), "en");
    }
}

use crate::api::{ApiClient, NinjaRates, NinjaRow, TRADE};
use crate::files::log_line;
use crate::parser::{ParsedItem, TierRange};
use crate::stats::{OrdinalInfo, StatsIndex};
use crate::weights::{
    is_aldur_weapon, is_armour, is_martial_weapon, niche_of, tier_share, weight, ENABLE_FROM,
    KEEP_FROM,
};
use once_cell::sync::Lazy;
use regex::Regex;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt;

const PROP_MIN: f64 = 0.93;
const PROP_LOOSE: f64 = 0.85;
const SPIRIT_LOOSE: f64 = 0.97;
const TABLET_USES: f64 = 10.0;
const MIN_RESULTS: i64 = 5;
const MAX_RELAX: usize = 3;

static LOCAL_DEFENCE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(#% increased|# to) (maximum )?(Armour|Evasion Rating|Evasion|Energy Shield|Runic Ward)((,| and) (Armour|Evasion|Energy Shield|Runic Ward))*( \(Local\))?$").unwrap()
});
static LOCAL_DAMAGE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(Adds # to # (Physical|Fire|Cold|Lightning|Chaos) Damage|#% increased (Physical Damage|Attack Speed))( \(Local\))?$").unwrap()
});
static LOCAL_SPIRIT: Lazy<Regex> = Lazy::new(|| Regex::new(r"^#% increased Spirit( \(Local\))?$").unwrap());
static ELE_RES_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^#% to (.+) Resistances?$").unwrap());
static ELEMENT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\b(Fire|Cold|Lightning)\b").unwrap());
static JEWEL_KEY_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"increased Effect of (Suffixes|Prefixes)$|(Suffix|Prefix) Modifiers? allowed$").unwrap()
});
static LEVELS_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^\+?# to Level of all .*Skills$").unwrap());
static TIMELESS_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"stat_3418580811\|").unwrap());
static ANY_FORM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(desecrated|crafted|fractured)\.(.+)$").unwrap());
static CLEAN_MARKUP_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\[(?:[^|\]]*\|)?([^\]]*)\]").unwrap());
static INF_RUNE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Can roll \w+ modifiers$").unwrap());
static FORGED_LINE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Forged by the \w+ of Aldur$").unwrap());
static MAX_LEVEL_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r" \(Max Level \d+\)$").unwrap());
static NON_DIGIT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\D").unwrap());

pub fn category_of(item_class: &str) -> Option<&'static str> {
    match item_class {
        "One Hand Maces" => Some("weapon.onemace"),
        "Two Hand Maces" => Some("weapon.twomace"),
        "Quarterstaves" => Some("weapon.warstaff"),
        "Bows" => Some("weapon.bow"),
        "Crossbows" => Some("weapon.crossbow"),
        "Spears" => Some("weapon.spear"),
        "Flails" => Some("weapon.flail"),
        "Claws" => Some("weapon.claw"),
        "Daggers" => Some("weapon.dagger"),
        "One Hand Swords" => Some("weapon.onesword"),
        "Two Hand Swords" => Some("weapon.twosword"),
        "One Hand Axes" => Some("weapon.oneaxe"),
        "Two Hand Axes" => Some("weapon.twoaxe"),
        "Talismans" => Some("weapon.talisman"),
        "Wands" => Some("weapon.wand"),
        "Sceptres" => Some("weapon.sceptre"),
        "Staves" => Some("weapon.staff"),
        "Traps" => Some("weapon.trap"),
        "Helmets" => Some("armour.helmet"),
        "Body Armours" => Some("armour.chest"),
        "Gloves" => Some("armour.gloves"),
        "Boots" => Some("armour.boots"),
        "Quivers" => Some("armour.quiver"),
        "Shields" => Some("armour.shield"),
        "Tower Shields" => Some("armour.towershield"),
        "Crest Shields" => Some("armour.crestshield"),
        "Targes" => Some("armour.targe"),
        "Foci" => Some("armour.focus"),
        "Bucklers" => Some("armour.buckler"),
        "Amulets" => Some("accessory.amulet"),
        "Belts" => Some("accessory.belt"),
        "Rings" => Some("accessory.ring"),
        "Jewels" => Some("jewel"),
        "Charms" => Some("flask.charm"),
        "Life Flasks" => Some("flask.life"),
        "Mana Flasks" => Some("flask.mana"),
        "Waystones" => Some("map.waystone"),
        "Relics" => Some("sanctum.relic"),
        _ => None,
    }
}

#[derive(Debug, Clone)]
pub struct CurrencyMeta {
    pub text: String,
    pub image: Option<String>,
}

#[derive(Default)]
pub struct TradeDicts {
    pub types: FxHashSet<String>,
    pub uniques_by_base: FxHashMap<String, Vec<String>>,
    pub currency_info: FxHashMap<String, CurrencyMeta>,
    pub currency_by_text: FxHashMap<String, String>,
}

impl TradeDicts {
    #[inline]
    fn normalize_image(p: &str) -> Option<String> {
        if p.is_empty() {
            return None;
        }
        if p.starts_with("http://") || p.starts_with("https://") {
            Some(p.to_string())
        } else {
            Some(format!("https://web.poecdn.com{p}"))
        }
    }

    pub fn build_from_bytes(&mut self, items_bytes: &[u8], static_bytes: &[u8]) {
        self.types.clear();
        self.uniques_by_base.clear();
        self.currency_info.clear();
        self.currency_by_text.clear();

        #[derive(Deserialize)]
        struct ItemEntry {
            #[serde(rename = "type")]
            ty: Option<String>,
            name: Option<String>,
        }
        struct ResultEntriesSeed<F>(F);
        impl<'de, F> DeserializeSeed<'de> for ResultEntriesSeed<F>
        where
            F: FnMut(ItemEntry),
        {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_map(self)
            }
        }
        impl<'de, F> Visitor<'de> for ResultEntriesSeed<F>
        where
            F: FnMut(ItemEntry),
        {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("trade items object")
            }
            fn visit_map<A: MapAccess<'de>>(mut self, mut map: A) -> Result<(), A::Error> {
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if key == "result" {
                        map.next_value_seed(GroupsSeqSeed(&mut self.0))?;
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(())
            }
        }
        struct GroupsSeqSeed<'a, F>(&'a mut F);
        impl<'de, 'a, F: FnMut(ItemEntry)> DeserializeSeed<'de> for GroupsSeqSeed<'a, F> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_seq(self)
            }
        }
        impl<'de, 'a, F: FnMut(ItemEntry)> Visitor<'de> for GroupsSeqSeed<'a, F> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("groups array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while seq.next_element_seed(OneGroupMapSeed(self.0))?.is_some() {}
                Ok(())
            }
        }
        struct OneGroupMapSeed<'a, F>(&'a mut F);
        impl<'de, 'a, F: FnMut(ItemEntry)> DeserializeSeed<'de> for OneGroupMapSeed<'a, F> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_map(self)
            }
        }
        impl<'de, 'a, F: FnMut(ItemEntry)> Visitor<'de> for OneGroupMapSeed<'a, F> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("group object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if key == "entries" {
                        map.next_value_seed(EntriesSeqSeed(self.0))?;
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(())
            }
        }
        struct EntriesSeqSeed<'a, F>(&'a mut F);
        impl<'de, 'a, F: FnMut(ItemEntry)> DeserializeSeed<'de> for EntriesSeqSeed<'a, F> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_seq(self)
            }
        }
        impl<'de, 'a, F: FnMut(ItemEntry)> Visitor<'de> for EntriesSeqSeed<'a, F> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("entries array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while let Some(e) = seq.next_element::<ItemEntry>()? {
                    (self.0)(e);
                }
                Ok(())
            }
        }

        let mut de_items = serde_json::Deserializer::from_slice(items_bytes);
        let _ = ResultEntriesSeed(|e: ItemEntry| {
            let Some(ty) = e.ty else { return };
            if let Some(name) = e.name {
                let list = self.uniques_by_base.entry(ty).or_default();
                if !list.iter().any(|x| x == &name) {
                    list.push(name);
                }
            } else {
                self.types.insert(ty);
            }
        })
        .deserialize(&mut de_items);

        #[derive(Deserialize)]
        struct StaticEntry {
            id: Option<String>,
            text: Option<String>,
            image: Option<String>,
        }
        struct StaticRootSeed<'a>(&'a mut TradeDicts);
        impl<'de, 'a> DeserializeSeed<'de> for StaticRootSeed<'a> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_map(self)
            }
        }
        impl<'de, 'a> Visitor<'de> for StaticRootSeed<'a> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("static data object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if key == "result" {
                        map.next_value_seed(StaticGroupsSeed(self.0))?;
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(())
            }
        }
        struct StaticGroupsSeed<'a>(&'a mut TradeDicts);
        impl<'de, 'a> DeserializeSeed<'de> for StaticGroupsSeed<'a> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_seq(self)
            }
        }
        impl<'de, 'a> Visitor<'de> for StaticGroupsSeed<'a> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("static groups array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while seq.next_element_seed(StaticOneGroupSeed(self.0))?.is_some() {}
                Ok(())
            }
        }
        struct StaticOneGroupSeed<'a>(&'a mut TradeDicts);
        impl<'de, 'a> DeserializeSeed<'de> for StaticOneGroupSeed<'a> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_map(self)
            }
        }
        impl<'de, 'a> Visitor<'de> for StaticOneGroupSeed<'a> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("static group object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    if key == "entries" {
                        map.next_value_seed(StaticEntriesSeed(self.0))?;
                    } else {
                        map.next_value::<IgnoredAny>()?;
                    }
                }
                Ok(())
            }
        }
        struct StaticEntriesSeed<'a>(&'a mut TradeDicts);
        impl<'de, 'a> DeserializeSeed<'de> for StaticEntriesSeed<'a> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
                d.deserialize_seq(self)
            }
        }
        impl<'de, 'a> Visitor<'de> for StaticEntriesSeed<'a> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("static entries array")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
                while let Some(e) = seq.next_element::<StaticEntry>()? {
                    let text = e.text.unwrap_or_default();
                    let image = e.image.as_deref().and_then(TradeDicts::normalize_image);
                    if let Some(id) = e.id {
                        self.0
                            .currency_info
                            .entry(id)
                            .or_insert_with(|| CurrencyMeta {
                                text: text.clone(),
                                image: image.clone(),
                            });
                    }
                    if !text.is_empty() {
                        if let Some(img) = image {
                            self.0.currency_by_text.entry(text).or_insert(img);
                        }
                    }
                }
                Ok(())
            }
        }

        let mut de_static = serde_json::Deserializer::from_slice(static_bytes);
        let _ = StaticRootSeed(self).deserialize(&mut de_static);
    }

    pub fn build(&mut self, items: &Value, static_data: &Value) {
        self.types.clear();
        self.uniques_by_base.clear();
        if let Some(groups) = items.get("result").and_then(|x| x.as_array()) {
            for g in groups {
                if let Some(entries) = g.get("entries").and_then(|x| x.as_array()) {
                    for e in entries {
                        let Some(ty) = e.get("type").and_then(|x| x.as_str()) else {
                            continue;
                        };
                        if let Some(name) = e.get("name").and_then(|x| x.as_str()) {
                            let list = self.uniques_by_base.entry(ty.to_string()).or_default();
                            if !list.iter().any(|x| x == name) {
                                list.push(name.to_string());
                            }
                        } else {
                            self.types.insert(ty.to_string());
                        }
                    }
                }
            }
        }
        self.currency_info.clear();
        self.currency_by_text.clear();
        if let Some(groups) = static_data.get("result").and_then(|x| x.as_array()) {
            for g in groups {
                if let Some(entries) = g.get("entries").and_then(|x| x.as_array()) {
                    for e in entries {
                        let text = e
                            .get("text")
                            .and_then(|x| x.as_str())
                            .unwrap_or("")
                            .to_string();
                        let image = e
                            .get("image")
                            .and_then(|x| x.as_str())
                            .and_then(Self::normalize_image);
                        if let Some(id) = e.get("id").and_then(|x| x.as_str()) {
                            self.currency_info.entry(id.to_string()).or_insert_with(|| {
                                CurrencyMeta {
                                    text: text.clone(),
                                    image: image.clone(),
                                }
                            });
                        }
                        if !text.is_empty() {
                            if let Some(img) = image {
                                self.currency_by_text.entry(text).or_insert(img);
                            }
                        }
                    }
                }
            }
        }
    }

    pub fn currency_image(&self, key: &str) -> Option<&str> {
        self.currency_info
            .get(key)
            .and_then(|m| m.image.as_deref())
            .or_else(|| self.currency_by_text.get(key).map(|s| s.as_str()))
    }

    pub fn is_exchangeable(&self, id: &str) -> bool {
        self.currency_info.contains_key(id)
    }

    pub fn known_base(&self, base: &str) -> bool {
        self.types.is_empty() || base.is_empty() || self.types.contains(base)
    }

    pub fn resolve_base(&self, item: &ParsedItem) -> String {
        if self.types.is_empty() || self.types.contains(&item.base_type) {
            return item.base_type.clone();
        }
        let text = if item.rarity == "Magic" {
            &item.name
        } else {
            &item.base_type
        };
        let mut best = item.base_type.clone();
        let mut len = 0;
        for t in &self.types {
            if t.len() > len && text.contains(t.as_str()) {
                best = t.clone();
                len = t.len();
            }
        }
        best
    }

    pub fn name_unid_unique(&self, item: &mut ParsedItem) {
        if item.rarity != "Unique" || !item.unidentified || item.name != item.base_type {
            return;
        }
        let base = self.resolve_base(item);
        let names = self
            .uniques_by_base
            .get(&base)
            .cloned()
            .unwrap_or_default();
        if names.len() == 1 {
            item.name = names[0].clone();
        } else if names.len() > 1 {
            item.name.clear();
            item.unique_options = Some(names);
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExchangeInfo {
    #[serde(flatten)]
    pub row: NinjaRow,
    pub on_exchange: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModPart {
    pub text: String,
    pub tier: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CategoricalInfo {
    pub n: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterMod {
    pub stat_id: Option<String>,
    pub text: String,
    pub tag: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<u32>,
    #[serde(default)]
    pub merged: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<ModPart>>,
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    pub importance: f64,
    pub demand: Option<f64>,
    #[serde(default)]
    pub key: bool,
    pub enabled: bool,
    #[serde(default)]
    pub option: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(default)]
    pub forged: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ordinal: Option<OrdinalInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub categorical: Option<CategoricalInfo>,
    pub range: Option<TierRange>,
    pub roll: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_sum: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fractured_only: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterProp {
    pub key: String,
    pub label: String,
    pub covers: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stat_id: Option<String>,
    #[serde(default)]
    pub exact: bool,
    #[serde(default)]
    pub tight: bool,
    pub value: f64,
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub full: Option<f64>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub q20: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterRange {
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterSkill {
    pub enabled: bool,
    pub stat_id: String,
    pub min: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterFlag {
    pub key: String,
    pub name: String,
    pub own: bool,
    pub value: bool,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FilterExclude {
    pub stat_id: String,
    #[serde(default)]
    pub text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pct: Option<f64>,
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub any_kind: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchFilters {
    pub use_type: bool,
    pub use_name: bool,
    pub category: Option<String>,
    pub mods: Vec<FilterMod>,
    pub hidden_fixed: usize,
    pub props: Vec<FilterProp>,
    pub ilvl: Option<FilterRange>,
    pub req_level: Option<FilterRange>,
    pub sockets: Option<FilterRange>,
    pub gem_level: Option<FilterRange>,
    pub quality: Option<FilterRange>,
    pub skill: Option<FilterSkill>,
    pub flags: Vec<FilterFlag>,
    pub exclude: Vec<FilterExclude>,
    pub online: bool,
    pub flex: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price_currency: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub option_min: Option<usize>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub rolls_loosened: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub props_loosened: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreparedItem {
    pub item: ParsedItem,
    pub exchange: Option<ExchangeInfo>,
    pub filters: SearchFilters,
    pub searchable: bool,
    pub rates: NinjaRates,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ElementVariant {
    pub element: String,
    pub rune: String,
    pub filters: SearchFilters,
    pub score: f64,
}

fn min_of(v: Option<f64>) -> Option<f64> {
    let v = v?;
    if v <= 0.0 {
        return None;
    }
    if v.fract() == 0.0 && v <= 5.0 {
        return Some(v);
    }
    if v >= 5.0 {
        let m = (v * 0.8).floor();
        Some(if v.fract() == 0.0 { m.max(5.0) } else { m })
    } else {
        Some((v * 8.0).floor() / 10.0)
    }
}

fn roll_quality(v: Option<f64>, r: Option<&TierRange>) -> Option<f64> {
    let (v, r) = (v?, r?);
    if r.hi <= r.lo {
        return None;
    }
    Some(((v - r.lo) / (r.hi - r.lo)).clamp(0.0, 1.0))
}

#[inline]
fn is_short_int_range(r: &TierRange) -> bool {
    r.lo.fract() == 0.0 && r.hi.fract() == 0.0 && r.hi > r.lo && (r.hi - r.lo) <= 3.0
}

#[inline]
fn can_loosen_roll(m: &FilterMod) -> bool {
    if !m.enabled {
        return false;
    }
    if m.min.is_some() && m.min == m.max {
        return false;
    }
    let Some(ref r) = m.range else {
        return false;
    };
    !is_short_int_range(r) && m.min.map_or(false, |mv| mv > r.lo.ceil())
}

fn min_for(v: Option<f64>, range: Option<&TierRange>, importance: f64) -> Option<f64> {
    let q = roll_quality(v, range);
    let (Some(q), Some(val), Some(r)) = (q, v, range) else {
        return min_of(v);
    };
    if val.fract() == 0.0 && r.lo.fract() == 0.0 && r.hi.fract() == 0.0 && r.hi - r.lo <= 3.0 {
        return Some(val);
    }
    let mut share: f64 = if importance >= 2.4 {
        0.75
    } else if importance >= 1.2 {
        0.5
    } else {
        0.25
    };
    if q >= 0.75 {
        share = share.max(0.8);
    }
    let m = r.lo + (val - r.lo) * share;
    Some(if val.fract() == 0.0 {
        m.floor()
    } else {
        (m * 10.0).floor() / 10.0
    })
}

fn prop_min(v: f64, k: f64) -> f64 {
    if v < 20.0 {
        (v * k * 100.0).floor() / 100.0
    } else {
        (v * k).floor()
    }
}

struct PropDef {
    key: &'static str,
    label: &'static str,
    covers: Option<&'static str>,
    group: Option<&'static str>,
    stat_id: Option<&'static str>,
    exact: bool,
    tight: bool,
    juice: bool,
}

const PROPS: &[PropDef] = &[
    PropDef { key: "ar", label: "Armour", covers: Some("defence"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "ev", label: "Evasion", covers: Some("defence"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "es", label: "Energy Shield", covers: Some("defence"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "ward", label: "Runic Ward", covers: Some("defence"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "spirit", label: "Spirit", covers: Some("spirit"), group: None, stat_id: None, exact: false, tight: true, juice: false },
    PropDef { key: "dps", label: "DPS", covers: Some("damage"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "pdps", label: "Physical DPS", covers: Some("damage"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "edps", label: "Elemental DPS", covers: Some("damage"), group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "crit", label: "Critical Chance", covers: None, group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "aps", label: "Attacks per Second", covers: None, group: None, stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "map_tier", label: "Waystone Tier", covers: None, group: Some("map"), stat_id: None, exact: true, tight: false, juice: false },
    PropDef { key: "map_bonus", label: "Waystone Drop Chance", covers: None, group: Some("map"), stat_id: None, exact: false, tight: false, juice: true },
    PropDef { key: "map_iir", label: "Item Rarity", covers: None, group: Some("map"), stat_id: None, exact: false, tight: false, juice: true },
    PropDef { key: "map_packsize", label: "Pack Size", covers: None, group: Some("map"), stat_id: None, exact: false, tight: false, juice: true },
    PropDef { key: "map_magic_monsters", label: "Magic Monsters", covers: None, group: Some("map"), stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "map_rare_monsters", label: "Rare Monsters", covers: None, group: Some("map"), stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "map_revives", label: "Revives", covers: None, group: Some("map"), stat_id: None, exact: false, tight: false, juice: false },
    PropDef { key: "uses", label: "Uses Remaining", covers: None, group: Some("pseudo"), stat_id: Some("pseudo.pseudo_number_of_uses_remaining"), exact: false, tight: false, juice: false },
];

fn prop_filters(item: &ParsedItem) -> Vec<FilterProp> {
    if !["Rare", "Magic", "Normal", "Unique"].contains(&item.rarity.as_str()) {
        return Vec::new();
    }
    let unique = item.rarity == "Unique";
    let magic = item.rarity == "Magic";
    if item.item_class == "Tablet" {
        return PROPS
            .iter()
            .filter(|p| p.key == "uses")
            .filter_map(|p| {
                let v = item.props.get(p.key).copied()?;
                if v <= 0.0 {
                    return None;
                }
                let extra = v > TABLET_USES;
                Some(FilterProp {
                    key: p.key.to_string(),
                    label: p.label.to_string(),
                    covers: None,
                    group: p.group.map(|s| s.to_string()),
                    stat_id: p.stat_id.map(|s| s.to_string()),
                    exact: false,
                    tight: false,
                    value: v,
                    min: Some(v.max(TABLET_USES)),
                    max: if extra { None } else { Some(TABLET_USES) },
                    full: Some(TABLET_USES),
                    enabled: true,
                    q20: false,
                })
            })
            .collect();
    }
    if item.item_class == "Waystones" {
        return PROPS
            .iter()
            .filter(|p| p.group == Some("map"))
            .filter_map(|p| {
                let v = item.props.get(p.key).copied()?;
                if v <= 0.0 {
                    return None;
                }
                let label = item
                    .map_labels
                    .as_ref()
                    .and_then(|m| m.get(p.key))
                    .cloned()
                    .unwrap_or_else(|| p.label.to_string());
                Some(FilterProp {
                    key: p.key.to_string(),
                    label,
                    covers: None,
                    group: Some("map".to_string()),
                    stat_id: None,
                    exact: p.exact,
                    tight: false,
                    value: v,
                    min: Some(if p.exact { v } else { (v * 0.9).floor() }),
                    max: if p.exact { Some(v) } else { None },
                    full: None,
                    enabled: p.exact || p.juice,
                    q20: false,
                })
            })
            .collect();
    }
    let can_q20 = item.rarity == "Rare"
        && !item.corrupted
        && !item.sanctified
        && !item.mirrored
        && !item.unidentified
        && item.quality_kind.is_none()
        && item.quality.unwrap_or(0) < 20;
    let q_scale = 1.20 / (1.0 + item.quality.unwrap_or(0) as f64 / 100.0);
    let armour_q20 = can_q20 && is_armour(&item.item_class);
    let weapon_q20 = can_q20 && is_martial_weapon(&item.item_class);

    PROPS
        .iter()
        .filter(|p| p.group.is_none())
        .filter_map(|p| {
            let v = item.props.get(p.key).copied()?;
            if v <= 0.0 {
                return None;
            }
            let (norm_v, q20) = if armour_q20 && matches!(p.key, "ar" | "ev" | "es" | "ward") {
                let nv = (v * q_scale).floor();
                (nv, nv > v)
            } else if weapon_q20 && p.key == "pdps" {
                let nv = ((v * q_scale) * 10.0).round() / 10.0;
                (nv, nv > v)
            } else if weapon_q20 && p.key == "dps" {
                let pdps = item.props.get("pdps").copied().unwrap_or(0.0);
                if pdps > 0.0 {
                    let non_phys = (v - pdps).max(0.0);
                    let nv = ((pdps * q_scale + non_phys) * 10.0).round() / 10.0;
                    (nv, nv > v)
                } else {
                    (v, false)
                }
            } else {
                (v, false)
            };
            Some(FilterProp {
                key: p.key.to_string(),
                label: p.label.to_string(),
                covers: p.covers.map(|s| s.to_string()),
                group: None,
                stat_id: None,
                exact: false,
                tight: p.tight,
                value: norm_v,
                min: Some(prop_min(norm_v, if p.tight { 1.0 } else { PROP_MIN })),
                max: None,
                full: None,
                enabled: !unique && !magic && !["pdps", "edps", "crit", "aps"].contains(&p.key),
                q20,
            })
        })
        .collect()
}

fn life_sum_threshold(item_class: &str) -> f64 {
    match item_class {
        "Body Armours" | "Belts" => 100.0,
        _ => 75.0,
    }
}

fn pseudo_filters(mods: &mut [FilterMod], item_class: &str) -> Vec<FilterMod> {
    let mut ele = [0.0_f64; 3]; // Fire, Cold, Lightning
    let mut chaos = 0.0_f64;
    let mut life = 0.0_f64;
    let mut used_ele: Vec<usize> = Vec::new();
    let mut used_chaos: Vec<usize> = Vec::new();
    let mut used_life: Vec<usize> = Vec::new();

    for (idx, m) in mods.iter().enumerate() {
        let Some(ref raw_t) = m.template else { continue };
        let Some(v) = m.value else { continue };
        let t = raw_t.strip_suffix(" (Local)").unwrap_or(raw_t);
        if let Some(cap) = ELE_RES_RE.captures(t) {
            let kind = &cap[1];
            if kind == "all Elemental" {
                for x in &mut ele {
                    *x += v;
                }
                used_ele.push(idx);
                continue;
            }
            let mut hit = false;
            if kind.contains("Fire") {
                ele[0] += v;
                hit = true;
            }
            if kind.contains("Cold") {
                ele[1] += v;
                hit = true;
            }
            if kind.contains("Lightning") {
                ele[2] += v;
                hit = true;
            }
            if kind.contains("Chaos") {
                chaos += v;
                used_chaos.push(idx);
            }
            if hit {
                used_ele.push(idx);
            }
        } else if t == "# to maximum Life" {
            life += v;
            used_life.push(idx);
        }
    }

    let times_for = |m: &FilterMod| -> f64 {
        let raw_t = m.template.as_deref().unwrap_or("");
        let t = raw_t.strip_suffix(" (Local)").unwrap_or(raw_t);
        if let Some(cap) = ELE_RES_RE.captures(t) {
            let k = &cap[1];
            if k == "all Elemental" {
                return 3.0;
            }
            let n = ["Fire", "Cold", "Lightning"]
                .iter()
                .filter(|x| k.contains(*x))
                .count();
            return if n > 0 { n as f64 } else { 1.0 };
        }
        1.0
    };

    let mut out = Vec::new();
    let mut make = |id: &str, text: String, value: f64, group: &[usize], scale_ele: bool, force_on: bool| {
        if group.is_empty() {
            return;
        }
        let on = force_on || group.iter().any(|&i| mods[i].enabled);
        let all_ranges = group.iter().all(|&i| mods[i].range.is_some());
        let range = if all_ranges {
            let mut lo = 0.0;
            let mut hi = 0.0;
            for &i in group {
                let k = if scale_ele { times_for(&mods[i]) } else { 1.0 };
                let r = mods[i].range.as_ref().unwrap();
                lo += r.lo * k;
                hi += r.hi * k;
            }
            Some(TierRange { lo, hi })
        } else {
            None
        };
        for &i in group {
            mods[i].enabled = false;
            mods[i].in_sum = Some(id.to_string());
        }
        let min = if value > 0.0 {
            Some((value * 0.85).floor().max(1.0))
        } else {
            min_for(Some(value), range.as_ref(), 2.0)
        };
        out.push(FilterMod {
            stat_id: Some(id.to_string()),
            text,
            tag: "pseudo".to_string(),
            value: Some(value),
            enabled: on,
            roll: roll_quality(Some(value), range.as_ref()),
            min,
            range,
            ..Default::default()
        });
    };

    let ele_sum = ele[0] + ele[1] + ele[2];
    make(
        "pseudo.pseudo_total_elemental_resistance",
        format!("Σ +{ele_sum}% total Elemental Resistance"),
        ele_sum,
        &used_ele,
        true,
        ele_sum >= 55.0,
    );
    make(
        "pseudo.pseudo_total_chaos_resistance",
        format!("Σ +{chaos}% total Chaos Resistance"),
        chaos,
        &used_chaos,
        false,
        chaos >= 20.0,
    );
    make(
        "pseudo.pseudo_total_life",
        format!("Σ +{life} total maximum Life"),
        life,
        &used_life,
        false,
        life >= life_sum_threshold(item_class),
    );
    out
}

fn flag_filters(item: &ParsedItem) -> Vec<FilterFlag> {
    if item.rarity == "Currency" {
        return Vec::new();
    }
    let mut out = Vec::new();
    let pin_clean = item.rarity == "Unique" && !item.corrupted;
    out.push(FilterFlag {
        key: "corrupted".to_string(),
        name: "Corrupted".to_string(),
        own: item.corrupted,
        value: item.corrupted,
        enabled: pin_clean,
    });
    if item.twice_corrupted {
        out.push(FilterFlag {
            key: "twice_corrupted".to_string(),
            name: "Twice Corrupted".to_string(),
            own: true,
            value: true,
            enabled: true,
        });
    }
    if item.sanctified {
        out.push(FilterFlag {
            key: "sanctified".to_string(),
            name: "Sanctified".to_string(),
            own: true,
            value: true,
            enabled: false,
        });
    }
    if item.mirrored {
        out.push(FilterFlag {
            key: "mirrored".to_string(),
            name: "Mirrored".to_string(),
            own: true,
            value: true,
            enabled: false,
        });
    }
    if item.fractured_item {
        out.push(FilterFlag {
            key: "fractured_item".to_string(),
            name: "Fractured Item".to_string(),
            own: true,
            value: true,
            enabled: false,
        });
    }
    if item.desecrated_item {
        out.push(FilterFlag {
            key: "desecrated".to_string(),
            name: "Desecrated Item".to_string(),
            own: true,
            value: true,
            enabled: false,
        });
    }
    if item.unidentified {
        out.push(FilterFlag {
            key: "identified".to_string(),
            name: "Identified".to_string(),
            own: false,
            value: false,
            enabled: true,
        });
    }
    out
}

fn convertible(item: &ParsedItem) -> bool {
    item.rarity == "Rare"
        && is_aldur_weapon(&item.item_class)
        && !item.mod_lines.iter().any(|l| FORGED_LINE_RE.is_match(&l.text))
}

fn aldur_rune(el: &str) -> &'static str {
    match el {
        "Fire" => "Passion of Aldur",
        "Cold" => "Breath of Aldur",
        "Lightning" => "Ire of Aldur",
        _ => "Betrayal of Aldur",
    }
}

pub fn element_variants(
    item: &ParsedItem,
    filters: &SearchFilters,
    stats: &StatsIndex,
) -> Vec<ElementVariant> {
    if !convertible(item) {
        return Vec::new();
    }
    let mods: Vec<&FilterMod> = filters
        .mods
        .iter()
        .filter(|m| {
            m.enabled
                && m.stat_id.is_some()
                && m.tag != "pseudo"
                && m.template.as_deref().map_or(false, |t| ELEMENT_RE.is_match(t))
        })
        .collect();
    if mods.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for to in ["Fire", "Cold", "Lightning", "Chaos"] {
        if mods.iter().all(|m| {
            m.template
                .as_deref()
                .and_then(|t| ELEMENT_RE.find(t))
                .map_or(false, |x| x.as_str() == to)
        }) {
            continue;
        }
        let mut f = filters.clone();
        let mut changed = 0;
        for m in &mut f.mods {
            if !m.enabled || m.stat_id.is_none() || m.tag == "pseudo" {
                continue;
            }
            let Some(ref tpl) = m.template else { continue };
            let Some(found) = ELEMENT_RE.find(tpl) else {
                continue;
            };
            if found.as_str() == to {
                continue;
            }
            let new_text = ELEMENT_RE.replace_all(&m.text, to).into_owned();
            let first_line = new_text.lines().next().unwrap_or(&new_text);
            let tag = if m.tag == "desecrated" {
                "desecrated"
            } else {
                "explicit"
            };
            if let Some((sid, _)) = stats.stat_for(first_line, tag, &item.item_class) {
                m.stat_id = Some(sid);
                m.template = Some(ELEMENT_RE.replace_all(tpl, to).into_owned());
                if new_text.starts_with("Adds ") {
                    m.min = None;
                }
                m.text = new_text;
                changed += 1;
            }
        }
        if changed > 0 {
            out.push(ElementVariant {
                element: to.to_string(),
                rune: aldur_rune(to).to_string(),
                filters: f,
                score: 0.0,
            });
        }
    }
    out
}

fn is_unique_variant(text: &str) -> bool {
    text.starts_with("This item gains bonuses from Socketed ")
        || text.starts_with("Can Allocate Passive Skills from the ")
        || text.starts_with("You can only Socket ")
        || text.starts_with("Life Leech recovers based on your ")
        || text.starts_with("Grants effect of Guided ")
        || text.starts_with("Targets affected by Abyssal Wasting ")
        || text.starts_with("Abyssal Wasting you inflict ")
        || text.contains("in Radius are transformed to apply to ")
        || text.starts_with("Grants Skill: Purity of ")
}

pub fn prepare(
    mut item: ParsedItem,
    stats: &StatsIndex,
    dicts: &TradeDicts,
    ninja_by_name: &HashMap<String, NinjaRow>,
    rates: &NinjaRates,
) -> PreparedItem {
    item.base_type = dicts.resolve_base(&item);
    item.mods = stats.match_mods(&item);
    if item.rarity == "Unique" {
        item.mods.retain(|m| m.stat_id.is_some());
    }
    if item.item_class == "Tablet" {
        item.mods
            .retain(|m| m.stat_id.is_some() || m.tag != "implicit");
    }
    let mut hidden_fixed = 0;
    if item.rarity == "Unique" && item.advanced {
        hidden_fixed = item
            .mods
            .iter()
            .filter(|m| {
                let sid = m.stat_id.as_deref().unwrap_or("");
                let uvar = m.tag == "explicit"
                    && m.stat_id.is_some()
                    && is_unique_variant(m.template.as_deref().unwrap_or(&m.text));
                m.tag == "explicit"
                    && m.range.is_none()
                    && m.text_range.is_none()
                    && !sid.contains('|')
                    && !uvar
            })
            .count();
    }

    let exchange = ninja_by_name
        .get(&item.name)
        .or_else(|| {
            if item.rarity == "Currency" {
                ninja_by_name.get(&item.base_type)
            } else {
                None
            }
        })
        .map(|row| {
            let mut row = row.clone();
            if row.image.is_none() {
                row.image = dicts
                    .currency_image(&row.id)
                    .or_else(|| dicts.currency_image(&row.name))
                    .map(|s| s.to_string());
            }
            ExchangeInfo {
                on_exchange: dicts.is_exchangeable(&row.id),
                row,
            }
        });

    let search_mods = item.rarity == "Rare" || item.rarity == "Magic";
    let props = prop_filters(&item);
    let covered_defence = props
        .iter()
        .any(|p| p.enabled && p.covers.as_deref() == Some("defence"));
    let covered_damage = props
        .iter()
        .any(|p| p.enabled && p.covers.as_deref() == Some("damage"));
    let covered_spirit = props
        .iter()
        .any(|p| p.enabled && p.covers.as_deref() == Some("spirit"));

    let is_covered = |tpl: &str| {
        (covered_defence && LOCAL_DEFENCE.is_match(tpl))
            || (covered_damage && LOCAL_DAMAGE.is_match(tpl))
            || (covered_spirit && LOCAL_SPIRIT.is_match(tpl))
    };

    let niche = if search_mods && item.item_class != "Sceptres" {
        niche_of(&item.mods)
    } else {
        None
    };

    let unique_roll_count = if item.rarity == "Unique" {
        item.mods
            .iter()
            .filter(|m| {
                ["explicit", "desecrated", "enchant"].contains(&m.tag.as_str())
                    && m.stat_id.is_some()
                    && !m.stat_id.as_deref().unwrap_or("").contains('|')
                    && m.range.as_ref().map_or(false, |r| r.hi > r.lo && r.hi > 0.0)
            })
            .count()
    } else {
        0
    };

    let mut mods: Vec<FilterMod> = item
        .mods
        .iter()
        .map(|m| {
            let searchable = ["explicit", "fractured", "desecrated", "crafted"]
                .contains(&m.tag.as_str());
            let jewel = item.item_class == "Jewels";
            let share = if search_mods && !jewel && m.parts.is_none() {
                tier_share(
                    &item.item_class,
                    m.template.as_deref(),
                    m.range.as_ref().map(|r| r.hi),
                    m.value,
                )
            } else {
                None
            };
            let mut w = weight(
                &item.item_class,
                m.template.as_deref(),
                if jewel { None } else { m.tier },
                None,
                share,
            );
            if jewel {
                if let Some(ref tpl) = m.template {
                    if JEWEL_KEY_RE.is_match(tpl) {
                        w.key = true;
                        w.importance = w.importance.max(2.6);
                    }
                }
            }
            if let Some(nre) = niche {
                if searchable && nre.is_match(&m.text) {
                    w.key = true;
                    w.importance = w.importance.max(2.4);
                }
            }
            let sid = m.stat_id.as_deref().unwrap_or("");
            let option = sid.contains('|');
            let unique_variant = item.rarity == "Unique"
                && m.tag == "explicit"
                && m.stat_id.is_some()
                && is_unique_variant(m.template.as_deref().unwrap_or(&m.text));
            let is_fixed = item.rarity == "Unique"
                && item.advanced
                && m.tag == "explicit"
                && m.range.is_none()
                && m.text_range.is_none()
                && !option
                && !unique_variant;
            if unique_variant {
                w.key = true;
                w.importance = w.importance.max(2.6);
            }
            let reduced = m.flipped
                && m.value.map_or(false, |v| v < 0.0)
                && m.range.as_ref().map_or(false, |r| r.lo >= 0.0);
            let flipped_neg = m.flipped && m.value.map_or(false, |v| v < 0.0);
            let eff_v = if reduced { m.value.map(|v| -v) } else { m.value };
            let inf_rune = m.tag == "rune" && INF_RUNE_RE.is_match(&m.text);
            let unique_random =
                item.rarity == "Unique" && m.tag == "desecrated" && m.stat_id.is_some();
            let rolls = item.rarity == "Unique"
                && ["explicit", "desecrated", "enchant"].contains(&m.tag.as_str())
                && m.stat_id.is_some()
                && !option
                && m.range.as_ref().map_or(false, |r| r.hi > r.lo && r.hi > 0.0);
            let discrete_good = rolls
                && m.range.as_ref().map_or(false, is_short_int_range)
                && eff_v.map_or(false, |v| v > m.range.as_ref().unwrap().lo);
            if discrete_good {
                w.key = true;
                w.importance = w.importance.max(2.6);
            }
            let rq = if reduced {
                roll_quality(m.value.map(|v| -v), m.range.as_ref())
            } else {
                roll_quality(m.value, m.range.as_ref())
            };
            let rolls_enabled = rolls
                && (unique_roll_count < 3
                    || discrete_good
                    || w.key
                    || rq.map_or(false, |q| q >= 0.60));
            let tpl = m.template.as_deref().unwrap_or("");
            let enabled = !is_fixed
                && (m.forged
                    || inf_rune
                    || unique_variant
                    || (option && m.tag == "explicit")
                    || rolls_enabled
                    || unique_random
                    || (m.stat_id.is_some()
                        && search_mods
                        && searchable
                        && (w.importance >= ENABLE_FROM || w.key)
                        && !is_covered(tpl)));
            let max = if reduced {
                min_for(m.value.map(|v| -v), m.range.as_ref(), w.importance).map(|x| -x)
            } else if flipped_neg && m.range.is_none() {
                m.value
            } else if !option
                && m.value.map_or(false, |v| v.fract() == 0.0)
                && LEVELS_RE.is_match(tpl)
            {
                m.value
            } else {
                None
            };
            let min = if m.forged || inf_rune || reduced || (flipped_neg && m.range.is_none()) {
                None
            } else if option {
                if tpl.contains('#') { m.value } else { None }
            } else {
                min_for(
                    m.value,
                    m.range.as_ref(),
                    if rolls {
                        w.importance.max(1.2)
                    } else {
                        w.importance
                    },
                )
            };
            let ordinal = if option {
                stats.ordinal(sid, tpl, m.text_range.as_deref())
            } else {
                None
            };
            let categorical = if option && item.rarity == "Unique" && ordinal.is_none() {
                Some(CategoricalInfo {
                    n: stats.option_count(sid),
                })
            } else {
                None
            };
            let parts = match (&m.parts, &m.tiers) {
                (Some(ps), Some(ts)) => Some(
                    ps.iter()
                        .zip(ts.iter())
                        .map(|(t, tr)| ModPart {
                            text: t.clone(),
                            tier: *tr,
                        })
                        .collect(),
                ),
                _ => None,
            };
            FilterMod {
                stat_id: m.stat_id.clone(),
                text: m.text.clone(),
                tag: m.tag.clone(),
                tier: m.tier,
                merged: m.parts.is_some(),
                parts,
                value: m.value,
                template: m.template.clone(),
                importance: w.importance,
                demand: None,
                key: w.key,
                enabled,
                option,
                min,
                max,
                forged: m.forged || inf_rune,
                ordinal,
                categorical,
                roll: if reduced {
                    roll_quality(m.value.map(|v| -v), m.range.as_ref())
                } else {
                    roll_quality(m.value, m.range.as_ref())
                },
                range: m.range.clone(),
                in_sum: None,
                fractured_only: false,
                fixed: is_fixed,
            }
        })
        .collect();

    let mut all_mods = if search_mods {
        pseudo_filters(&mut mods, &item.item_class)
    } else {
        Vec::new()
    };
    all_mods.extend(mods);

    let skill = item
        .properties
        .iter()
        .find(|p| p.k == "Grants Skill")
        .and_then(|p| {
            let cleaned = MAX_LEVEL_RE.replace(&p.v, "");
            stats
                .find(&format!("Grants Skill: {cleaned}"), "skill")
                .and_then(|(sid, v)| {
                    let mv = v?;
                    Some(FilterSkill {
                        enabled: mv >= 19.0,
                        stat_id: sid,
                        min: mv,
                    })
                })
        });

    let mut exclude = Vec::new();
    if search_mods && !item.unidentified && item.item_class == "Boots" {
        let has_ms = item.mods.iter().any(|m| {
            m.template
                .as_deref()
                .map(|t| t.strip_suffix(" (Local)").unwrap_or(t) == "#% increased Movement Speed")
                .unwrap_or(false)
        });
        if !has_ms {
            if let Some((stat_id, _)) =
                stats.stat_for("10% increased Movement Speed", "explicit", "Boots")
            {
                exclude.push(FilterExclude {
                    stat_id,
                    text: "#% increased Movement Speed".to_string(),
                    pct: None,
                    enabled: true,
                    any_kind: true,
                });
            }
        }
    }

    let mut filters = SearchFilters {
        use_type: true,
        use_name: item.rarity == "Unique" && (!item.unidentified || !item.name.is_empty()),
        category: category_of(&item.item_class).map(|s| s.to_string()),
        mods: all_mods,
        hidden_fixed,
        props,
        ilvl: item.ilvl.map(|lv| FilterRange {
            enabled: (item.rarity == "Normal" || item.rarity == "Magic")
                && item.item_class != "Tablet",
            min: Some(lv as f64),
            max: None,
        }),
        req_level: item.req_level.map(|lv| FilterRange {
            enabled: false,
            min: None,
            max: Some(lv as f64),
        }),
        sockets: if item.sockets > 0 {
            Some(FilterRange {
                enabled: true,
                min: Some(item.sockets as f64),
                max: None,
            })
        } else {
            None
        },
        gem_level: item.gem_level.map(|lv| FilterRange {
            enabled: true,
            min: Some(lv as f64),
            max: None,
        }),
        quality: item.quality.map(|q| FilterRange {
            enabled: false,
            min: Some(q as f64),
            max: None,
        }),
        skill,
        flags: flag_filters(&item),
        exclude,
        online: true,
        flex: true,
        price_currency: None,
        option_min: None,
        rolls_loosened: false,
        props_loosened: false,
    };

    if item.item_class == "Waystones" {
        for m in &mut filters.mods {
            m.enabled = false;
        }
    }

    let searchable = exchange.is_none();
    PreparedItem {
        item,
        exchange,
        filters,
        searchable,
        rates: rates.clone(),
    }
}

fn any_form(item: &ParsedItem, stat_id: &str, stats: &StatsIndex) -> String {
    if item.rarity == "Unique" {
        return stat_id.to_string();
    }
    let Some(cap) = ANY_FORM_RE.captures(stat_id) else {
        return stat_id.to_string();
    };
    let explicit = format!("explicit.{}", &cap[2]);
    if stats.variants_of(stat_id).iter().any(|x| x == &explicit) {
        explicit
    } else {
        stat_id.to_string()
    }
}

fn is_minor(m: &FilterMod) -> bool {
    m.tag != "pseudo" && !m.option && !m.key && !m.forged && m.importance < KEEP_FROM
}

pub fn build_query(item: &ParsedItem, f: &SearchFilters, stats: &StatsIndex) -> Value {
    let mut query = json!({
        "status": { "option": if f.online { "available" } else { "any" } },
        "stats": [{ "type": "and", "filters": [] }],
        "filters": {},
    });
    let mut type_f = Map::new();
    if f.use_name {
        query["name"] = json!(item.name);
        query["type"] = json!(item.base_type);
    } else if f.use_type || f.category.is_none() {
        query["type"] = json!(item.base_type);
    } else if let Some(ref cat) = f.category {
        type_f.insert("category".to_string(), json!({ "option": cat }));
    }
    let rarity = match item.rarity.as_str() {
        "Normal" => Some("normal"),
        "Magic" => Some("magic"),
        "Rare" => Some("nonunique"),
        "Unique" => Some("unique"),
        _ => None,
    };
    if let Some(r) = rarity {
        type_f.insert("rarity".to_string(), json!({ "option": r }));
    }
    if let Some(ref il) = f.ilvl {
        if il.enabled {
            let mut o = Map::new();
            if let Some(min) = il.min {
                o.insert("min".to_string(), json!(min));
            }
            if let Some(max) = il.max {
                o.insert("max".to_string(), json!(max));
            }
            type_f.insert("ilvl".to_string(), Value::Object(o));
        }
    }
    if let Some(ref q) = f.quality {
        if q.enabled {
            if let Some(min) = q.min {
                type_f.insert("quality".to_string(), json!({ "min": min }));
            }
        }
    }
    if let Some(ref sk) = f.skill {
        if sk.enabled {
            query["stats"][0]["filters"]
                .as_array_mut()
                .unwrap()
                .push(json!({ "id": sk.stat_id, "value": { "min": sk.min } }));
        }
    }
    if let Some(ref rl) = f.req_level {
        if rl.enabled {
            if let Some(max) = rl.max {
                query["filters"]["req_filters"] = json!({ "filters": { "lvl": { "max": max } } });
            }
        }
    }
    if !type_f.is_empty() {
        query["filters"]["type_filters"] = json!({ "filters": type_f });
    }

    let options: Vec<&FilterMod> = f.mods.iter().filter(|m| m.enabled && m.option).collect();
    if !options.is_empty() {
        let min_c = options.len().min(f.option_min.unwrap_or(options.len()));
        let opt_filters: Vec<Value> = options
            .iter()
            .map(|m| {
                let sid = m.stat_id.as_deref().unwrap_or("");
                let id = if m.fractured_only {
                    sid.to_string()
                } else {
                    any_form(item, sid, stats)
                };
                if let Some(mv) = m.min {
                    if TIMELESS_RE.is_match(sid) {
                        json!({ "id": id, "value": { "min": mv, "max": mv } })
                    } else {
                        json!({ "id": id, "value": { "min": mv } })
                    }
                } else {
                    json!({ "id": id })
                }
            })
            .collect();
        query["stats"].as_array_mut().unwrap().push(json!({
            "type": "count",
            "value": { "min": min_c },
            "filters": opt_filters
        }));
    }

    let make_flt = |m: &FilterMod| {
        let sid = m.stat_id.as_deref().unwrap_or("");
        let id = if m.fractured_only {
            sid.to_string()
        } else {
            any_form(item, sid, stats)
        };
        let mut v = Map::new();
        if let Some(min) = m.min {
            v.insert("min".to_string(), json!(min));
        }
        if let Some(max) = m.max {
            v.insert("max".to_string(), json!(max));
        }
        json!({ "id": id, "value": v })
    };

    let regular: Vec<&FilterMod> = f
        .mods
        .iter()
        .filter(|m| m.enabled && m.stat_id.is_some() && !m.option)
        .collect();
    let minor: Vec<&FilterMod> = if f.flex && item.rarity != "Unique" {
        regular.iter().copied().filter(|m| is_minor(m)).collect()
    } else {
        Vec::new()
    };
    let use_flex = minor.len() >= 3;
    for m in &regular {
        if use_flex && is_minor(m) {
            continue;
        }
        query["stats"][0]["filters"]
            .as_array_mut()
            .unwrap()
            .push(make_flt(m));
    }
    if use_flex {
        let mf: Vec<Value> = minor.iter().map(|m| make_flt(m)).collect();
        query["stats"].as_array_mut().unwrap().push(json!({
            "type": "count",
            "value": { "min": minor.len() - 1 },
            "filters": mf
        }));
    }

    let mut tf = Map::new();
    tf.insert("collapse".to_string(), json!({ "option": "true" }));
    if let Some(ref pc) = f.price_currency {
        if pc != "any" && !pc.is_empty() {
            tf.insert("price".to_string(), json!({ "option": pc }));
        }
    }
    query["filters"]["trade_filters"] = json!({ "filters": tf });

    let mut equip = Map::new();
    let mut map_f = Map::new();
    for p in &f.props {
        if !p.enabled {
            continue;
        }
        let Some(min) = p.min else { continue };
        if p.group.as_deref() == Some("pseudo") {
            if let Some(ref sid) = p.stat_id {
                let mut v = json!({ "min": min });
                if let Some(max) = p.max {
                    v["max"] = json!(max);
                }
                query["stats"][0]["filters"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!({ "id": sid, "value": v }));
            }
        } else if p.group.as_deref() == Some("map") {
            let mut v = json!({ "min": min });
            if let Some(max) = p.max {
                v["max"] = json!(max);
            }
            map_f.insert(p.key.clone(), v);
        } else {
            equip.insert(p.key.clone(), json!({ "min": min }));
        }
    }
    if !map_f.is_empty() {
        query["filters"]["map_filters"] = json!({ "filters": map_f });
    }
    if let Some(ref s) = f.sockets {
        if s.enabled {
            if let Some(min) = s.min {
                equip.insert("rune_sockets".to_string(), json!({ "min": min }));
            }
        }
    }
    if !equip.is_empty() {
        query["filters"]["equipment_filters"] = json!({ "filters": equip });
    }

    let mut misc = Map::new();
    if let Some(ref gl) = f.gem_level {
        if gl.enabled {
            if let Some(min) = gl.min {
                misc.insert("gem_level".to_string(), json!({ "min": min }));
            }
        }
    }
    for fl in &f.flags {
        if fl.enabled {
            misc.insert(
                fl.key.clone(),
                json!({ "option": if fl.value { "true" } else { "false" } }),
            );
        }
    }
    if !misc.is_empty() {
        query["filters"]["misc_filters"] = json!({ "filters": misc });
    }

    let mut not_ids: Vec<String> = Vec::new();
    for x in f.exclude.iter().filter(|x| x.enabled) {
        if x.any_kind {
            not_ids.extend(stats.variants_of(&x.stat_id));
        } else {
            not_ids.push(x.stat_id.clone());
        }
    }
    if !not_ids.is_empty() {
        let mut seen = HashSet::new();
        let filters: Vec<Value> = not_ids
            .into_iter()
            .filter(|id| seen.insert(id.clone()))
            .map(|id| json!({ "id": id }))
            .collect();
        query["stats"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "type": "not", "filters": filters }));
    }

    json!({ "query": query, "sort": { "price": "asc" } })
}

fn clean_markup(s: &str) -> String {
    CLEAN_MARKUP_RE.replace_all(s, "$1").into_owned()
}

fn item_tip(it: &Value) -> Value {
    let mut mods = Vec::new();
    if let Some(obj) = it.as_object() {
        for (key, val) in obj {
            if !key.ends_with("Mods") {
                continue;
            }
            let Some(list) = val.as_array() else { continue };
            let domain = key.strip_suffix("Mods").unwrap_or(key);
            for m in list {
                if let Some(s) = m.as_str() {
                    mods.push(json!({ "text": clean_markup(s), "domain": domain }));
                } else if m.is_object() {
                    let text = clean_markup(
                        m.get("description").and_then(|x| x.as_str()).unwrap_or(""),
                    );
                    let dom = m
                        .get("domain")
                        .and_then(|x| x.as_str())
                        .unwrap_or(domain);
                    let stat_id = m
                        .get("hash")
                        .and_then(|x| x.as_str())
                        .map(|h| h.strip_prefix("stat.").unwrap_or(h));
                    let tier = m
                        .get("mods")
                        .and_then(|a| a.get(0))
                        .and_then(|x| x.get("tier"))
                        .and_then(|x| x.as_str())
                        .and_then(|s| NON_DIGIT_RE.replace_all(s, "").parse::<u32>().ok())
                        .filter(|t| *t > 0);
                    mods.push(json!({ "text": text, "domain": dom, "statId": stat_id, "tier": tier }));
                }
            }
        }
    }
    let mut states = Vec::new();
    for (k, name) in [
        ("corrupted", "Corrupted"),
        ("sanctified", "Sanctified"),
        ("duplicated", "Mirrored"),
    ] {
        if it.get(k).and_then(|v| v.as_bool()).unwrap_or(false) {
            states.push(name);
        }
    }
    if it.get("identified").and_then(|v| v.as_bool()) == Some(false) {
        states.push("Unidentified");
    }
    let socketed: Vec<String> = it
        .get("socketedItems")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| {
                    s.get("typeLine")
                        .or_else(|| s.get("baseType"))
                        .and_then(|x| x.as_str())
                        .map(|x| x.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    let props: Vec<Value> = it
        .get("properties")
        .and_then(|x| x.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|p| {
                    let v = p.get("values")?.get(0)?.get(0)?.as_str()?;
                    let k = p.get("name")?.as_str()?;
                    Some(json!({ "k": clean_markup(k), "v": clean_markup(v) }))
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "name": it.get("name").and_then(|x| x.as_str()).unwrap_or(""),
        "base": it.get("typeLine").or_else(|| it.get("baseType")).and_then(|x| x.as_str()).unwrap_or(""),
        "rarity": it.get("rarity").and_then(|x| x.as_str()).unwrap_or(""),
        "ilvl": it.get("ilvl"),
        "corrupted": it.get("corrupted").and_then(|x| x.as_bool()).unwrap_or(false),
        "sockets": it.get("sockets").and_then(|x| x.as_array()).map_or(0, |a| a.len()),
        "socketed": socketed,
        "states": states,
        "props": props,
        "mods": mods,
    })
}

enum RelaxAction {
    Rolls,
    PropLoose(String),
    Base,
    Options(usize, usize),
    Mod(usize, String),
    Prop(usize, String, f64),
    Sockets(f64),
    Quality(f64),
}

fn is_special_base(item: &ParsedItem) -> bool {
    if matches!(item.rarity.as_str(), "Normal" | "Magic")
        || matches!(item.item_class.as_str(), "Jewels" | "Sceptres")
    {
        return true;
    }
    matches!(
        item.base_type.as_str(),
        "Breach Ring"
            | "Unset Ring"
            | "Prismatic Ring"
            | "Amethyst Ring"
            | "Gold Ring"
            | "Gold Amulet"
            | "Solar Amulet"
            | "Stellar Amulet"
            | "Heavy Belt"
            | "Utility Belt"
            | "Fine Belt"
    )
}

fn pick_weakest(f: &SearchFilters, item: &ParsedItem) -> Option<RelaxAction> {
    let mut best: Option<(f64, RelaxAction)> = None;
    let mut consider = |score: f64, act: RelaxAction| {
        if !score.is_finite() {
            return;
        }
        if best.as_ref().map_or(true, |(bs, _)| score < *bs) {
            best = Some((score, act));
        }
    };

    if !f.rolls_loosened && f.mods.iter().any(can_loosen_roll) {
        consider(0.2, RelaxAction::Rolls);
    }
    if let Some(ref s) = f.sockets {
        if s.enabled {
            consider(0.3, RelaxAction::Sockets(s.min.unwrap_or(0.0)));
        }
    }
    if let Some(ref q) = f.quality {
        if q.enabled {
            consider(0.3, RelaxAction::Quality(q.min.unwrap_or(0.0)));
        }
    }
    if f.use_type && !f.use_name && f.category.is_some() {
        let score = if is_special_base(item) { 1.75 } else { 0.9 };
        consider(score, RelaxAction::Base);
    }
    if !f.props_loosened {
        let strict: Vec<String> = f
            .props
            .iter()
            .filter(|p| {
                p.enabled
                    && !p.exact
                    && p.min.map_or(false, |mv| {
                        mv > prop_min(p.value, if p.tight { SPIRIT_LOOSE } else { PROP_LOOSE })
                    })
            })
            .map(|p| p.label.clone())
            .collect();
        if !strict.is_empty() {
            consider(1.1, RelaxAction::PropLoose(strict.join(", ")));
        }
    }
    for (i, m) in f.mods.iter().enumerate() {
        if !m.enabled || m.stat_id.is_none() || m.option || m.key || m.importance >= KEEP_FROM {
            continue;
        }
        let score = if m.tag == "pseudo" { 1.8 } else { m.importance };
        let label = m.text.lines().next().unwrap_or(&m.text).to_string();
        consider(score, RelaxAction::Mod(i, label));
    }
    for (i, p) in f.props.iter().enumerate() {
        if !p.enabled || p.exact || p.tight {
            continue;
        }
        consider(
            2.5,
            RelaxAction::Prop(i, p.label.clone(), p.min.unwrap_or(0.0)),
        );
    }
    let opt_n = f.mods.iter().filter(|m| m.enabled && m.option).count();
    let cur = opt_n.min(f.option_min.unwrap_or(opt_n));
    if opt_n > 1 && cur > 1 {
        consider(2.8, RelaxAction::Options(cur - 1, opt_n));
    }
    best.map(|(_, a)| a)
}

fn apply_relax(f: &mut SearchFilters, act: &RelaxAction, base_type: &str) -> Value {
    match act {
        RelaxAction::Rolls => {
            for m in &mut f.mods {
                if can_loosen_roll(m) {
                    if let Some(ref r) = m.range {
                        m.min = Some(r.lo.ceil());
                    }
                }
            }
            f.rolls_loosened = true;
            json!({ "t": "roll minimums → tier floor" })
        }
        RelaxAction::PropLoose(label) => {
            for p in &mut f.props {
                if p.enabled && !p.exact {
                    let loose = prop_min(p.value, if p.tight { SPIRIT_LOOSE } else { PROP_LOOSE });
                    if p.min.map_or(false, |mv| mv > loose) {
                        p.min = Some(loose);
                    }
                }
            }
            f.props_loosened = true;
            json!(format!("{label} −15%"))
        }
        RelaxAction::Base => {
            f.use_type = false;
            json!({ "t": "exact base {base}", "v": { "base": base_type } })
        }
        RelaxAction::Options(k, n) => {
            f.option_min = Some(*k);
            json!({ "t": "now any {k} of {n} options", "v": { "k": k, "n": n } })
        }
        RelaxAction::Mod(i, label) => {
            f.mods[*i].enabled = false;
            json!(label)
        }
        RelaxAction::Prop(i, label, min) => {
            f.props[*i].enabled = false;
            json!(format!("{label} ≥ {min}"))
        }
        RelaxAction::Sockets(min) => {
            if let Some(ref mut s) = f.sockets {
                s.enabled = false;
            }
            json!(format!("Sockets ≥ {min}"))
        }
        RelaxAction::Quality(min) => {
            if let Some(ref mut q) = f.quality {
                q.enabled = false;
            }
            json!(format!("Quality ≥ {min}"))
        }
    }
}

fn to_divine(amount: f64, currency: &str, ninja_by_id: &HashMap<String, NinjaRow>) -> Option<f64> {
    if currency == "divine" {
        return Some(amount);
    }
    ninja_by_id
        .get(currency)
        .and_then(|r| r.divine)
        .map(|d| amount * d)
}

pub async fn quick_prices(
    api: &ApiClient,
    stats: &StatsIndex,
    league_enc: &str,
    item: &ParsedItem,
    f: &SearchFilters,
    gen: Option<u64>,
) -> Result<Value, String> {
    let q = build_query(item, f, stats);
    let s = api
        .trade_request(
            "search",
            &format!("{TRADE}/api/trade2/search/poe2/{league_enc}"),
            Some(&q),
            gen,
        )
        .await?;
    let sid = s.get("id").and_then(|x| x.as_str()).unwrap_or("");
    let total = s.get("total").and_then(|x| x.as_i64()).unwrap_or(0);
    let ids: Vec<&str> = s
        .get("result")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).take(5).collect())
        .unwrap_or_default();
    let mut lots = Vec::new();
    let mut icon: Option<String> = None;
    if !ids.is_empty() {
        let fr = api
            .trade_request(
                "fetch",
                &format!("{TRADE}/api/trade2/fetch/{}?query={sid}", ids.join(",")),
                None,
                gen,
            )
            .await?;
        let ninja_by_id = api.ninja.read().await.by_id.clone();
        if let Some(arr) = fr.get("result").and_then(|x| x.as_array()) {
            for r in arr.iter().filter(|x| !x.is_null()) {
                if icon.is_none() {
                    icon = r
                        .get("item")
                        .and_then(|it| it.get("icon"))
                        .and_then(|x| x.as_str())
                        .map(|x| x.to_string());
                }
                let p = r.get("listing").and_then(|l| l.get("price"));
                let amount = p.and_then(|x| x.get("amount")).and_then(|x| x.as_f64());
                let cur = p
                    .and_then(|x| x.get("currency"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                if let (Some(a), Some(div)) = (amount, amount.and_then(|a| to_divine(a, cur, &ninja_by_id))) {
                    let _ = a;
                    let indexed = r.get("listing").and_then(|l| l.get("indexed")).cloned();
                    let ib = r
                        .get("listing")
                        .and_then(|l| l.get("whisper"))
                        .map_or(true, |w| w.is_null());
                    lots.push(json!({ "div": div, "indexed": indexed, "ib": ib }));
                }
            }
        }
        lots.sort_by(|a, b| {
            a["div"]
                .as_f64()
                .unwrap_or(0.0)
                .partial_cmp(&b["div"].as_f64().unwrap_or(0.0))
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let divs: Vec<f64> = lots.iter().filter_map(|l| l["div"].as_f64()).collect();
    Ok(json!({
        "total": total,
        "divs": divs,
        "lots": lots,
        "icon": icon,
        "url": format!("{TRADE}/trade2/search/poe2/{league_enc}/{sid}"),
    }))
}

pub async fn search(
    api: &ApiClient,
    stats: &StatsIndex,
    dicts: &TradeDicts,
    league: &str,
    item: &ParsedItem,
    filters: &SearchFilters,
    relax: bool,
    gen: Option<u64>,
) -> Result<Value, String> {
    let mut f = filters.clone();
    let league_enc = urlencoding::encode(league);
    let mut dropped: Vec<Value> = Vec::new();
    let mut s: Option<Value> = None;
    let mut prev_f: Option<SearchFilters> = None;
    let mut relax_stopped: Option<String> = None;

    for attempt in 0.. {
        let q = build_query(item, &f, stats);
        match api
            .trade_request(
                "search",
                &format!("{TRADE}/api/trade2/search/poe2/{league_enc}"),
                Some(&q),
                gen,
            )
            .await
        {
            Ok(resp) => {
                s = Some(resp);
            }
            Err(e) => {
                if s.is_none() || e.starts_with('⊘') {
                    return Err(e);
                }
                log_line(&format!("relax stopped: {e}"));
                relax_stopped = Some(e);
                if let Some(pf) = prev_f.take() {
                    f = pf;
                }
                dropped.pop();
                break;
            }
        }
        let total = s
            .as_ref()
            .and_then(|v| v.get("total"))
            .and_then(|x| x.as_i64())
            .unwrap_or(0);
        if !relax || total >= MIN_RESULTS || attempt >= MAX_RELAX {
            break;
        }
        let Some(act) = pick_weakest(&f, item) else { break };
        prev_f = Some(f.clone());
        dropped.push(apply_relax(&mut f, &act, &item.base_type));
    }

    let s = s.ok_or_else(|| "No search response".to_string())?;
    let sid = s.get("id").and_then(|x| x.as_str()).unwrap_or("");
    let total = s.get("total").and_then(|x| x.as_i64()).unwrap_or(0);
    let url = format!("{TRADE}/trade2/search/poe2/{league_enc}/{sid}");
    let ids: Vec<&str> = s
        .get("result")
        .and_then(|x| x.as_array())
        .map(|a| a.iter().filter_map(|x| x.as_str()).take(10).collect())
        .unwrap_or_default();

    let mut listings = Vec::new();
    let mut listings_error: Option<String> = None;

    if !ids.is_empty() {
        match api
            .trade_request(
                "fetch",
                &format!("{TRADE}/api/trade2/fetch/{}?query={sid}", ids.join(",")),
                None,
                gen,
            )
            .await
        {
            Ok(fr) => {
                let ninja_by_id = api.ninja.read().await.by_id.clone();
                if let Some(arr) = fr.get("result").and_then(|x| x.as_array()) {
                    for r in arr.iter().filter(|x| !x.is_null()) {
                        let l = &r["listing"];
                        let p = &l["price"];
                        let amount = p.get("amount").and_then(|x| x.as_f64());
                        let cur_id = p.get("currency").and_then(|x| x.as_str()).unwrap_or("");
                        let cur_meta = dicts.currency_info.get(cur_id);
                        let div = amount.and_then(|a| to_divine(a, cur_id, &ninja_by_id));
                        let acc = &l["account"];
                        let seller = acc
                            .get("lastCharacterName")
                            .or_else(|| acc.get("name"))
                            .and_then(|x| x.as_str());
                        listings.push(json!({
                            "amount": amount,
                            "currency": if cur_id.is_empty() { Value::Null } else { json!(cur_id) },
                            "currencyName": cur_meta.map(|m| m.text.as_str()).unwrap_or(cur_id),
                            "currencyImage": cur_meta.and_then(|m| m.image.as_deref()),
                            "divine": div,
                            "seller": seller,
                            "account": acc.get("name"),
                            "online": acc.get("online").and_then(|x| x.as_bool()).unwrap_or(false),
                            "indexed": l.get("indexed"),
                            "whisper": l.get("whisper"),
                            "ilvl": r["item"].get("ilvl"),
                            "corrupted": r["item"].get("corrupted").and_then(|x| x.as_bool()).unwrap_or(false),
                            "tip": item_tip(&r["item"]),
                        }));
                    }
                }
            }
            Err(e) => {
                if e.starts_with('⊘') {
                    return Err(e);
                }
                log_line(&format!("listings fetch failed: {e}"));
                listings_error = Some(e);
            }
        }
    }

    let unpriced = listings
        .iter()
        .filter(|l| !l["amount"].is_null() && l["divine"].is_null())
        .count();
    let rates = api.ninja.read().await.rates.clone();

    Ok(json!({
        "total": total,
        "url": url,
        "listings": listings,
        "listingsError": listings_error,
        "unpriced": unpriced,
        "rates": rates,
        "filters": f,
        "dropped": dropped,
        "relaxStopped": relax_stopped,
        "floor": Value::Null,
    }))
}

pub async fn listing_url(
    api: &ApiClient,
    stats: &StatsIndex,
    league: &str,
    item: &ParsedItem,
    filters: &SearchFilters,
    account: &str,
    gen: Option<u64>,
) -> Result<String, String> {
    let league_enc = urlencoding::encode(league);
    let mut q = build_query(item, filters, stats);
    q["query"]["filters"]["trade_filters"]["filters"]["account"] = json!({ "input": account });
    let s = api
        .trade_request(
            "search",
            &format!("{TRADE}/api/trade2/search/poe2/{league_enc}"),
            Some(&q),
            gen,
        )
        .await?;
    let sid = s.get("id").and_then(|x| x.as_str()).unwrap_or("");
    Ok(format!("{TRADE}/trade2/search/poe2/{league_enc}/{sid}"))
}

pub async fn exchange_offers(
    api: &ApiClient,
    league: &str,
    want: &str,
    have: &str,
    gen: Option<u64>,
) -> Result<Value, String> {
    let league_enc = urlencoding::encode(league);
    let body = json!({
        "query": { "status": { "option": "online" }, "have": [have], "want": [want] },
        "sort": { "have": "asc" },
        "engine": "new"
    });
    let r = api
        .trade_request(
            "exchange",
            &format!("{TRADE}/api/trade2/exchange/poe2/{league_enc}"),
            Some(&body),
            gen,
        )
        .await?;
    let mut offers = Vec::new();
    if let Some(obj) = r.get("result").and_then(|x| x.as_object()) {
        for x in obj.values() {
            let l = &x["listing"];
            let Some(o) = l.get("offers").and_then(|a| a.get(0)) else {
                continue;
            };
            let pay = o
                .get("exchange")
                .and_then(|e| e.get("amount"))
                .and_then(|a| a.as_f64())
                .unwrap_or(0.0);
            let get = o
                .get("item")
                .and_then(|e| e.get("amount"))
                .and_then(|a| a.as_f64())
                .unwrap_or(0.0);
            if get <= 0.0 || pay <= 0.0 {
                continue;
            }
            let whisper = l.get("whisper").and_then(|w| w.as_str()).map(|tpl| {
                let it_w = o["item"]["whisper"]
                    .as_str()
                    .unwrap_or("")
                    .replace("{0}", &get.to_string());
                let ex_w = o["exchange"]["whisper"]
                    .as_str()
                    .unwrap_or("")
                    .replace("{0}", &pay.to_string());
                tpl.replace("{0}", &it_w).replace("{1}", &ex_w)
            });
            let acc = &l["account"];
            offers.push(json!({
                "pay": pay,
                "get": get,
                "rate": pay / get,
                "stock": o["item"].get("stock"),
                "seller": acc.get("lastCharacterName").or_else(|| acc.get("name")),
                "online": acc.get("online").and_then(|v| v.as_bool()).unwrap_or(false),
                "whisper": whisper,
                "indexed": l.get("indexed"),
            }));
        }
    }
    offers.sort_by(|a, b| {
        a["rate"]
            .as_f64()
            .unwrap_or(0.0)
            .partial_cmp(&b["rate"].as_f64().unwrap_or(0.0))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let total = r
        .get("total")
        .and_then(|x| x.as_i64())
        .unwrap_or(offers.len() as i64);
    offers.truncate(6);
    let sid = r.get("id").and_then(|x| x.as_str()).unwrap_or("");
    Ok(json!({
        "offers": offers,
        "total": total,
        "url": format!("{TRADE}/trade2/exchange/poe2/{league_enc}/{sid}"),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_item;
    use flate2::read::GzDecoder;
    use std::fs::File;
    use std::io::Read;

    fn load_stats() -> StatsIndex {
        let f = File::open("../test/fixtures/data/stats.json.gz").unwrap();
        let mut gz = GzDecoder::new(f);
        let mut b = Vec::new();
        gz.read_to_end(&mut b).unwrap();
        let mut idx = StatsIndex::default();
        assert!(idx.build_from_bytes(&b));
        idx
    }

    #[test]
    fn pseudo_filters_auto_enable_by_sum_thresholds() {
        let mut mods = vec![
            FilterMod {
                stat_id: Some("explicit.fire".to_string()),
                text: "+25% to Fire Resistance".to_string(),
                tag: "explicit".to_string(),
                template: Some("#% to Fire Resistance".to_string()),
                value: Some(25.0),
                enabled: false,
                ..Default::default()
            },
            FilterMod {
                stat_id: Some("explicit.cold".to_string()),
                text: "+24% to Cold Resistance".to_string(),
                tag: "explicit".to_string(),
                template: Some("#% to Cold Resistance".to_string()),
                value: Some(24.0),
                enabled: false,
                ..Default::default()
            },
            FilterMod {
                stat_id: Some("explicit.light".to_string()),
                text: "+23% to Lightning Resistance".to_string(),
                tag: "explicit".to_string(),
                template: Some("#% to Lightning Resistance".to_string()),
                value: Some(23.0),
                enabled: false,
                ..Default::default()
            },
            FilterMod {
                stat_id: Some("explicit.chaos".to_string()),
                text: "+22% to Chaos Resistance".to_string(),
                tag: "explicit".to_string(),
                template: Some("#% to Chaos Resistance".to_string()),
                value: Some(22.0),
                enabled: false,
                ..Default::default()
            },
        ];

        let pseudos = pseudo_filters(&mut mods, "Boots");
        let ele = pseudos
            .iter()
            .find(|p| p.stat_id.as_deref() == Some("pseudo.pseudo_total_elemental_resistance"))
            .expect("expected ele res pseudo");
        assert!(ele.enabled);
        assert_eq!(ele.value, Some(72.0));
        assert_eq!(ele.min, Some(61.0));

        let chaos = pseudos
            .iter()
            .find(|p| p.stat_id.as_deref() == Some("pseudo.pseudo_total_chaos_resistance"))
            .expect("expected chaos res pseudo");
        assert!(chaos.enabled);
        assert_eq!(chaos.value, Some(22.0));
    }

    #[test]
    fn relax_order_prefers_base_and_proploose_for_generic_but_not_special_base() {
        let make_filters = || SearchFilters {
            use_type: true,
            use_name: false,
            category: Some("armour.boots".to_string()),
            mods: vec![FilterMod {
                stat_id: Some("explicit.mod".to_string()),
                text: "+30% to Fire Resistance".to_string(),
                tag: "explicit".to_string(),
                importance: 1.30,
                enabled: true,
                ..Default::default()
            }],
            hidden_fixed: 0,
            props: vec![FilterProp {
                key: "es".to_string(),
                label: "Energy Shield".to_string(),
                value: 100.0,
                min: Some(93.0),
                enabled: true,
                ..Default::default()
            }],
            ilvl: None,
            req_level: None,
            sockets: None,
            gem_level: None,
            quality: None,
            skill: None,
            flags: Vec::new(),
            exclude: Vec::new(),
            online: true,
            flex: true,
            price_currency: None,
            option_min: None,
            rolls_loosened: false,
            props_loosened: false,
        };

        let boots = ParsedItem {
            item_class: "Boots".to_string(),
            rarity: "Rare".to_string(),
            base_type: "Silk Slippers".to_string(),
            ..Default::default()
        };
        let mut f = make_filters();
        assert!(matches!(pick_weakest(&f, &boots), Some(RelaxAction::Base)));
        f.use_type = false;
        assert!(matches!(
            pick_weakest(&f, &boots),
            Some(RelaxAction::PropLoose(_))
        ));
        f.props_loosened = true;
        assert!(matches!(pick_weakest(&f, &boots), Some(RelaxAction::Mod(0, _))));

        let breach_ring = ParsedItem {
            item_class: "Rings".to_string(),
            rarity: "Rare".to_string(),
            base_type: "Breach Ring".to_string(),
            ..Default::default()
        };
        let mut fr = make_filters();
        fr.category = Some("accessory.ring".to_string());
        fr.props.clear();
        assert!(matches!(
            pick_weakest(&fr, &breach_ring),
            Some(RelaxAction::Mod(0, _))
        ));
    }

    #[test]
    fn prepare_excludes_movement_speed_only_on_boots_without_it() {
        let stats = load_stats();
        let dicts = TradeDicts::default();
        let ninja = HashMap::new();
        let rates = NinjaRates::default();

        let no_ms = parse_item(
            "Item Class: Boots\nRarity: Rare\nTest Boots\nSilk Slippers\n--------\n+50 to maximum Life\n+25% to Fire Resistance\n",
        )
        .unwrap();
        let prep_no_ms = prepare(no_ms, &stats, &dicts, &ninja, &rates);
        assert_eq!(prep_no_ms.filters.exclude.len(), 1);
        let ex = &prep_no_ms.filters.exclude[0];
        assert_eq!(ex.text, "#% increased Movement Speed");
        assert!(ex.enabled);
        assert!(ex.any_kind);
        assert_eq!(ex.pct, None);

        let with_ms = parse_item(
            "Item Class: Boots\nRarity: Rare\nTest Boots\nSilk Slippers\n--------\n30% increased Movement Speed\n+50 to maximum Life\n",
        )
        .unwrap();
        let prep_with_ms = prepare(with_ms, &stats, &dicts, &ninja, &rates);
        assert!(prep_with_ms.filters.exclude.is_empty());
    }

    #[test]
    fn unique_build_query_never_uses_flex_count_group() {
        let stats = load_stats();
        let item = ParsedItem {
            item_class: "Body Armours".to_string(),
            rarity: "Unique".to_string(),
            name: "Pragmatism".to_string(),
            base_type: "Maji Platemail".to_string(),
            ..Default::default()
        };
        let f = SearchFilters {
            use_type: true,
            use_name: true,
            category: Some("armour.chest".to_string()),
            mods: vec![
                FilterMod {
                    stat_id: Some("explicit.ar_ev".to_string()),
                    text: "250% increased Armour and Evasion".to_string(),
                    tag: "explicit".to_string(),
                    importance: 1.6,
                    enabled: true,
                    min: Some(240.0),
                    ..Default::default()
                },
                FilterMod {
                    stat_id: Some("explicit.ele_res".to_string()),
                    text: "+16% to all Elemental Resistances".to_string(),
                    tag: "explicit".to_string(),
                    importance: 1.6,
                    enabled: true,
                    min: Some(13.0),
                    ..Default::default()
                },
                FilterMod {
                    stat_id: Some("explicit.charms".to_string()),
                    text: "+3 Charm Slots".to_string(),
                    tag: "explicit".to_string(),
                    importance: 1.6,
                    enabled: true,
                    min: Some(3.0),
                    max: Some(3.0),
                    ..Default::default()
                },
            ],
            hidden_fixed: 3,
            props: Vec::new(),
            ilvl: None,
            req_level: None,
            sockets: None,
            gem_level: None,
            quality: None,
            skill: None,
            flags: Vec::new(),
            exclude: Vec::new(),
            online: true,
            flex: true,
            price_currency: None,
            option_min: None,
            rolls_loosened: false,
            props_loosened: false,
        };

        let q = build_query(&item, &f, &stats);
        let groups = q["query"]["stats"].as_array().unwrap();
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0]["type"], "and");
        assert_eq!(groups[0]["filters"].as_array().unwrap().len(), 3);
    }

    #[test]
    fn relax_rolls_keeps_short_int_range_and_loosens_continuous_rolls() {
        let mut f = SearchFilters {
            use_type: true,
            use_name: true,
            category: Some("armour.chest".to_string()),
            mods: vec![
                FilterMod {
                    stat_id: Some("explicit.ar_ev".to_string()),
                    text: "250(200-260)% increased Armour and Evasion".to_string(),
                    tag: "explicit".to_string(),
                    importance: 1.6,
                    enabled: true,
                    value: Some(250.0),
                    min: Some(240.0),
                    range: Some(TierRange { lo: 200.0, hi: 260.0 }),
                    ..Default::default()
                },
                FilterMod {
                    stat_id: Some("explicit.charms".to_string()),
                    text: "+3(1-3) Charm Slots".to_string(),
                    tag: "explicit".to_string(),
                    importance: 2.6,
                    key: true,
                    enabled: true,
                    value: Some(3.0),
                    min: Some(3.0),
                    range: Some(TierRange { lo: 1.0, hi: 3.0 }),
                    ..Default::default()
                },
            ],
            hidden_fixed: 0,
            props: Vec::new(),
            ilvl: None,
            req_level: None,
            sockets: None,
            gem_level: None,
            quality: None,
            skill: None,
            flags: Vec::new(),
            exclude: Vec::new(),
            online: true,
            flex: true,
            price_currency: None,
            option_min: None,
            rolls_loosened: false,
            props_loosened: false,
        };

        apply_relax(&mut f, &RelaxAction::Rolls, "Maji Platemail");
        assert_eq!(f.mods[0].min, Some(200.0));
        assert_eq!(f.mods[1].min, Some(3.0));
    }

    #[test]
    fn prepare_marks_pragmatism_charm_slots_as_key_and_pinned() {
        let stats = load_stats();
        let dicts = TradeDicts::default();
        let ninja = HashMap::new();
        let rates = NinjaRates::default();

        let item = parse_item(
            "Item Class: Body Armours\nRarity: Unique\nPragmatism\nMaji Platemail\n--------\n{ Unique Modifier }\n250(200-260)% increased Armour and Evasion\n{ Unique Modifier }\n+16(10-20)% to all Elemental Resistances\n{ Unique Modifier }\n+3(1-3) Charm Slots\n",
        )
        .unwrap();
        let prep = prepare(item, &stats, &dicts, &ninja, &rates);
        let charm = prep
            .filters
            .mods
            .iter()
            .find(|m| m.text.contains("Charm Slot"))
            .expect("expected Charm Slot mod");
        assert!(charm.key);
        assert!(charm.importance >= KEEP_FROM);
        assert_eq!(charm.min, Some(3.0));
    }

    #[test]
    fn normalizes_rare_armour_and_weapon_props_to_q20() {
        let mut boots = ParsedItem {
            item_class: "Boots".to_string(),
            rarity: "Rare".to_string(),
            quality: Some(0),
            ..Default::default()
        };
        boots.props.insert("es".to_string(), 200.0);
        let bp = prop_filters(&boots);
        let es = bp.iter().find(|p| p.key == "es").unwrap();
        assert_eq!(es.value, 240.0);
        assert!(es.q20);
        assert_eq!(es.min, Some(223.0));

        let mut corr_boots = boots.clone();
        corr_boots.corrupted = true;
        let cbp = prop_filters(&corr_boots);
        let ces = cbp.iter().find(|p| p.key == "es").unwrap();
        assert_eq!(ces.value, 200.0);
        assert!(!ces.q20);

        let mut bow = ParsedItem {
            item_class: "Bows".to_string(),
            rarity: "Rare".to_string(),
            quality: Some(0),
            ..Default::default()
        };
        bow.props.insert("pdps".to_string(), 300.0);
        bow.props.insert("edps".to_string(), 100.0);
        bow.props.insert("dps".to_string(), 400.0);
        let wp = prop_filters(&bow);
        let pdps = wp.iter().find(|p| p.key == "pdps").unwrap();
        let dps = wp.iter().find(|p| p.key == "dps").unwrap();
        assert_eq!(pdps.value, 360.0);
        assert!(pdps.q20);
        assert_eq!(dps.value, 460.0);
        assert!(dps.q20);
    }

    #[test]
    fn unique_smart_roll_selection_filters_low_rolls_only_when_three_or_more() {
        let stats = load_stats();
        let dicts = TradeDicts::default();
        let ninja = HashMap::new();
        let rates = NinjaRates::default();

        let low3 = parse_item(
            "Item Class: Body Armours\nRarity: Unique\nPragmatism\nMaji Platemail\n--------\n{ Unique Modifier }\n205(200-260)% increased Armour and Evasion\n{ Unique Modifier }\n+11(10-20)% to all Elemental Resistances\n{ Unique Modifier }\n+3(1-3) Charm Slots\n",
        )
        .unwrap();
        let p_low3 = prepare(low3, &stats, &dicts, &ninja, &rates);
        let on_low3: Vec<&str> = p_low3
            .filters
            .mods
            .iter()
            .filter(|m| m.enabled)
            .map(|m| m.text.as_str())
            .collect();
        assert_eq!(on_low3.len(), 1);
        assert!(on_low3[0].contains("Charm Slot"));

        let high3 = parse_item(
            "Item Class: Body Armours\nRarity: Unique\nPragmatism\nMaji Platemail\n--------\n{ Unique Modifier }\n250(200-260)% increased Armour and Evasion\n{ Unique Modifier }\n+16(10-20)% to all Elemental Resistances\n{ Unique Modifier }\n+3(1-3) Charm Slots\n",
        )
        .unwrap();
        let p_high3 = prepare(high3, &stats, &dicts, &ninja, &rates);
        assert_eq!(p_high3.filters.mods.iter().filter(|m| m.enabled).count(), 3);

        let low2 = parse_item(
            "Item Class: Body Armours\nRarity: Unique\nPragmatism\nMaji Platemail\n--------\n{ Unique Modifier }\n205(200-260)% increased Armour and Evasion\n{ Unique Modifier }\n+11(10-20)% to all Elemental Resistances\n",
        )
        .unwrap();
        let p_low2 = prepare(low2, &stats, &dicts, &ninja, &rates);
        assert_eq!(p_low2.filters.mods.iter().filter(|m| m.enabled).count(), 2);
    }

    #[test]
    fn unique_variants_enabled_and_fixed_mods_kept_collapsed() {
        let stats = load_stats();
        let dicts = TradeDicts::default();
        let ninja = HashMap::new();
        let rates = NinjaRates::default();

        let belt = parse_item(
            "Item Class: Belts\nRarity: Unique\nDarkness Enthroned\nFine Belt\n--------\n{ Unique Modifier }\n81(50-100)% increased effect of Socketed Augment Items\n{ Unique Modifier }\nThis item gains bonuses from Socketed Items as though it was a Helmet\n",
        )
        .unwrap();
        let p_belt = prepare(belt, &stats, &dicts, &ninja, &rates);
        let eff = p_belt
            .filters
            .mods
            .iter()
            .find(|m| m.text.contains("Socketed Augment Items"))
            .expect("expected effect mod");
        assert!(eff.enabled);
        assert!(!eff.fixed);

        let as_helm = p_belt
            .filters
            .mods
            .iter()
            .find(|m| m.text.contains("as though it was a Helmet"))
            .expect("expected Darkness Enthroned variant mod");
        assert_eq!(as_helm.stat_id.as_deref(), Some("explicit.stat_1458343515"));
        assert!(as_helm.enabled);
        assert!(as_helm.key);
        assert!(!as_helm.fixed);

        let prag = parse_item(
            "Item Class: Body Armours\nRarity: Unique\nPragmatism\nMaji Platemail\n--------\n{ Unique Modifier }\n+3(1-3) Charm Slots\n{ Unique Modifier }\nCharms cannot be Used\n",
        )
        .unwrap();
        let p_prag = prepare(prag, &stats, &dicts, &ninja, &rates);
        assert_eq!(p_prag.filters.hidden_fixed, 1);
        let fixed = p_prag
            .filters
            .mods
            .iter()
            .find(|m| m.text.contains("Charms cannot be Used"))
            .expect("expected fixed mod kept in filters.mods");
        assert!(fixed.fixed);
        assert!(!fixed.enabled);
    }

    #[test]
    fn constricting_command_fewer_surrounded_matches_and_pins_max() {
        let stats = load_stats();
        let dicts = TradeDicts::default();
        let ninja = HashMap::new();
        let rates = NinjaRates::default();

        let adv = parse_item(
            "Item Class: Helmets\nRarity: Unique\nConstricting Command\nViper Cap\n--------\n{ Unique Modifier }\n+99 to maximum Life\n{ Unique Modifier }\n+13(10-15) to all Attributes\n{ Unique Modifier }\n8.7 Life Regeneration per second\n{ Unique Modifier }\nRequire 4(2-4) fewer enemies to be Surrounded\n",
        )
        .unwrap();
        let p_adv = prepare(adv, &stats, &dicts, &ninja, &rates);
        let surr = p_adv
            .filters
            .mods
            .iter()
            .find(|m| m.text.contains("Surrounded"))
            .expect("expected Surrounded mod");
        assert_eq!(surr.stat_id.as_deref(), Some("explicit.stat_2267564181"));
        assert!(surr.enabled);
        assert!(surr.key);
        assert_eq!(surr.min, None);
        assert_eq!(surr.max, Some(-4.0));

        let simple = parse_item(
            "Item Class: Helmets\nRarity: Unique\nConstricting Command\nViper Cap\n--------\nRequire 4 fewer enemies to be Surrounded\n",
        )
        .unwrap();
        let p_simple = prepare(simple, &stats, &dicts, &ninja, &rates);
        let s_mod = p_simple
            .filters
            .mods
            .iter()
            .find(|m| m.text.contains("Surrounded"))
            .expect("expected Surrounded mod in simple copy");
        assert_eq!(s_mod.stat_id.as_deref(), Some("explicit.stat_2267564181"));
        assert_eq!(s_mod.min, None);
        assert_eq!(s_mod.max, Some(-4.0));
    }
}

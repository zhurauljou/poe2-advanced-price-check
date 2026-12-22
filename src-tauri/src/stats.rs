use crate::parser::ParsedItem;
use crate::weights::is_local_class;
use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

static NUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"[+-]?\d+(?:\.\d+)?").unwrap());
static VARIANT_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r" \((Local|Jewel)\)$").unwrap());
static LOCAL_TAG_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r" \((Local|На предмете)\)$").unwrap());
static PAREN_END_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(.*\S) \(([^()]+)\)$").unwrap());
static RANGE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"([^\s(])\([^()\s]+-[^()\s]+\)").unwrap());
static NUM_WITH_RANGE_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"[+-]?\d+(?:\.\d+)?(?:\([^()\s]+-[^()\s]+\))?").unwrap());
static TPL_NUM_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"#|[+-]?\d+(?:\.\d+)?").unwrap());
static HASH_PLACEHOLDER: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\+?)#").unwrap());
static FORGED_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Forged by the (\w+) of Aldur$").unwrap());
static VARIANT_ID_RE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(explicit|crafted|fractured|desecrated)\.(.+)$").unwrap());
static REDUCED_WORD: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bincreased\b").unwrap());
static LESS_WORD: Lazy<Regex> = Lazy::new(|| Regex::new(r"\bmore\b").unwrap());

pub fn norm(s: &str) -> String {
    NUM_RE
        .replace_all(s, "#")
        .replace("+#", "#")
        .trim()
        .to_string()
}

#[allow(dead_code)]
pub fn template_key(s: &str) -> String {
    VARIANT_RE
        .replace(s, "")
        .replace("+#", "#")
        .to_lowercase()
}

fn variant_of(item_class: &str) -> Option<&'static str> {
    if item_class == "Jewels" {
        Some("Jewel")
    } else if is_local_class(item_class) {
        Some("Local")
    } else {
        None
    }
}

#[derive(Debug, Clone)]
pub struct StatCandidate {
    pub id: String,
    pub group: String,
    pub text: String,
    pub local: String,
    pub variant: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OrdinalInfo {
    pub idx: i64,
    pub lo: i64,
    pub hi: i64,
    pub lo_text: String,
    pub hi_text: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MatchedMod {
    pub text: String,
    pub tag: String,
    pub tier: Option<u32>,
    pub stat_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub value: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub range: Option<crate::parser::TierRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_range: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub flipped: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub forged: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tiers: Option<Vec<Option<u32>>>,
}

#[derive(Debug, Deserialize)]
struct TradeStatsJson {
    result: Vec<TradeStatGroup>,
}
#[derive(Debug, Deserialize)]
struct TradeStatGroup {
    id: String,
    entries: Vec<TradeStatEntry>,
}
#[derive(Debug, Deserialize)]
struct TradeStatEntry {
    id: String,
    text: String,
}

pub struct LookupResult<'a> {
    pub cands: &'a [StatCandidate],
    pub value: Option<f64>,
    pub flipped: bool,
}

#[derive(Default)]
pub struct StatsIndex {
    index: HashMap<String, Vec<StatCandidate>>,
    local_index: Option<HashMap<String, Vec<StatCandidate>>>,
    en_by_id: HashMap<String, String>,
    by_base_id: HashMap<String, Vec<(i64, String, String)>>, // base_id -> [(num, full_id, text)]
}

impl StatsIndex {
    pub fn build(&mut self, json: &serde_json::Value) -> bool {
        let Ok(parsed) = serde_json::from_value::<TradeStatsJson>(json.clone()) else {
            return false;
        };
        self.index.clear();
        self.en_by_id.clear();
        self.by_base_id.clear();

        let mut extra: HashMap<String, Vec<StatCandidate>> = HashMap::new();
        for g in parsed.result {
            for e in g.entries {
                let variant = VARIANT_RE.captures(&e.text).map(|c| c[1].to_string());
                let stripped = VARIANT_RE.replace(&e.text, "").into_owned();
                let key = norm(&stripped);
                let cand = StatCandidate {
                    id: e.id.clone(),
                    group: g.id.clone(),
                    text: e.text.clone(),
                    local: e.text.clone(),
                    variant,
                };
                self.en_by_id.insert(e.id.clone(), e.text.clone());
                if let Some((base, num_s)) = e.id.split_once('|') {
                    if let Ok(n) = num_s.parse::<i64>() {
                        self.by_base_id
                            .entry(base.to_string())
                            .or_default()
                            .push((n, e.id.clone(), e.text.clone()));
                    }
                }
                if let Some(m) = PAREN_END_RE.captures(&e.text) {
                    if !VARIANT_RE.is_match(&e.text) {
                        let k = norm(&m[1]);
                        extra.entry(k).or_default().push(cand.clone());
                    }
                }
                if e.text.contains(" an additional ") {
                    let k = norm(&e.text.replace(" an additional ", " # additional "));
                    extra.entry(k).or_default().push(cand.clone());
                }
                self.index.entry(key).or_default().push(cand);
            }
        }
        for (k, v) in extra {
            self.index.entry(k).or_insert(v);
        }
        true
    }

    pub fn build_local(&mut self, json: Option<&serde_json::Value>) {
        let Some(val) = json else {
            self.local_index = None;
            return;
        };
        let Ok(parsed) = serde_json::from_value::<TradeStatsJson>(val.clone()) else {
            return;
        };
        let mut idx: HashMap<String, Vec<StatCandidate>> = HashMap::new();
        for g in parsed.result {
            for e in g.entries {
                let variant = if LOCAL_TAG_RE.is_match(&e.text) {
                    Some("Local".to_string())
                } else {
                    None
                };
                let stripped = LOCAL_TAG_RE.replace(&e.text, "").into_owned();
                let key = norm(&stripped);
                let en_text = self
                    .en_by_id
                    .get(&e.id)
                    .cloned()
                    .unwrap_or_else(|| e.text.clone());
                idx.entry(key).or_default().push(StatCandidate {
                    id: e.id,
                    group: g.id.clone(),
                    text: en_text,
                    local: e.text,
                    variant,
                });
            }
        }
        self.local_index = Some(idx);
    }

    fn lookup_in<'a>(
        idx: &'a HashMap<String, Vec<StatCandidate>>,
        text: &str,
    ) -> Option<LookupResult<'a>> {
        let values: Vec<f64> = NUM_RE
            .find_iter(text)
            .filter_map(|m| m.as_str().parse::<f64>().ok())
            .collect();
        let k = norm(text);
        let mut cands = idx.get(&k).or_else(|| {
            k.strip_suffix('s').and_then(|s| idx.get(s))
        });
        let mut sign = 1.0_f64;
        if cands.is_none() {
            for (a, b) in [
                (" reduced ", " increased "),
                (" less ", " more "),
                (" уменьшение ", " увеличение "),
                (" снижение ", " повышение "),
                (" меньше", " больше"),
            ] {
                if text.contains(a) {
                    let alt = norm(&text.replace(a, b));
                    if let Some(found) = idx.get(&alt) {
                        cands = Some(found);
                        sign = -1.0;
                        break;
                    }
                }
            }
        }
        let cands = cands?;
        let value = if values.is_empty() {
            None
        } else {
            Some(sign * values.iter().sum::<f64>() / values.len() as f64)
        };
        Some(LookupResult {
            cands,
            value,
            flipped: sign < 0.0,
        })
    }

    fn lookup_any(&self, text: &str) -> Option<LookupResult<'_>> {
        if let Some(ref li) = self.local_index {
            if let Some(r) = Self::lookup_in(li, text) {
                return Some(r);
            }
        }
        Self::lookup_in(&self.index, text)
    }

    pub fn local_to_english(&self, text: &str) -> Option<String> {
        let li = self.local_index.as_ref()?;
        let cleaned = RANGE_RE.replace_all(text, "$1");
        let m = Self::lookup_in(li, &cleaned)?;
        let c = m
            .cands
            .iter()
            .find(|x| x.group == "explicit" && self.en_by_id.contains_key(&x.id))
            .or_else(|| m.cands.iter().find(|x| self.en_by_id.contains_key(&x.id)))?;
        let mut en = VARIANT_RE.replace(&self.en_by_id[&c.id], "").into_owned();
        if m.flipped {
            en = REDUCED_WORD.replace(&en, "reduced").into_owned();
            en = LESS_WORD.replace(&en, "less").into_owned();
        }
        let local_clean = LOCAL_TAG_RE.replace(&c.local, "");
        let tpl: Vec<&str> = TPL_NUM_RE.find_iter(&local_clean).map(|x| x.as_str()).collect();
        let nums: Vec<&str> = NUM_WITH_RANGE_RE.find_iter(text).map(|x| x.as_str()).collect();
        let vals: Vec<&str> = nums
            .into_iter()
            .enumerate()
            .filter(|(i, _)| tpl.get(*i).map_or(true, |t| *t == "#"))
            .map(|(_, v)| v)
            .collect();
        let mut i = 0;
        let out = HASH_PLACEHOLDER.replace_all(&en, |caps: &regex::Captures| {
            let plus = &caps[1];
            if let Some(&v) = vals.get(i) {
                i += 1;
                if !plus.is_empty() && !v.starts_with('+') && !v.starts_with('-') {
                    format!("+{v}")
                } else {
                    v.to_string()
                }
            } else {
                caps[0].to_string()
            }
        });
        Some(out.into_owned())
    }

    fn tag_group(tag: &str) -> &'static str {
        match tag {
            "implicit" | "corrupted" => "implicit",
            "enchant" => "enchant",
            "rune" => "rune",
            "crafted" => "crafted",
            "fractured" => "fractured",
            "desecrated" => "desecrated",
            _ => "explicit",
        }
    }

    fn pick<'a>(
        cands: &'a [StatCandidate],
        tag: &str,
        variant: Option<&str>,
    ) -> Option<&'a StatCandidate> {
        let group = Self::tag_group(tag);
        let mut pool: Vec<&StatCandidate> = cands.iter().filter(|c| c.group == group).collect();
        if tag == "corrupted" {
            let ench: Vec<&StatCandidate> =
                cands.iter().filter(|c| c.group == "enchant").collect();
            if !ench.is_empty() {
                pool = ench;
            }
        }
        if pool.is_empty() {
            pool = cands.iter().filter(|c| c.group == "explicit").collect();
        }
        if pool.is_empty() {
            return None;
        }
        pool.iter()
            .copied()
            .find(|c| c.variant.as_deref() == variant)
            .or_else(|| pool.first().copied())
    }

    fn forged(&self, text: &str) -> Option<&StatCandidate> {
        let m = FORGED_RE.captures(text)?;
        let el = match &m[1] {
            "Breath" => "Cold",
            "Passion" => "Fire",
            "Ire" => "Lightning",
            "Betrayal" => "Chaos",
            _ => return None,
        };
        let needle = format!("equivalent {el} modifiers");
        for list in self.index.values() {
            if let Some(c) = list.iter().find(|c| c.group == "rune" && c.text.contains(&needle)) {
                return Some(c);
            }
        }
        None
    }

    pub fn match_mods(&self, item: &ParsedItem) -> Vec<MatchedMod> {
        if self.index.is_empty() {
            return Vec::new();
        }
        let local_item = variant_of(&item.item_class);
        let ls = &item.mod_lines;
        let mut out = Vec::new();
        let mut i = 0;
        while i < ls.len() {
            let l = &ls[i];
            if i + 2 < ls.len() && ls[i + 1].tag == l.tag && ls[i + 2].tag == l.tag {
                let text3 = format!("{}\n{}\n{}", l.text, ls[i + 1].text, ls[i + 2].text);
                if let Some(joined) = self.lookup_any(&text3) {
                    if let Some(c) = Self::pick(joined.cands, &l.tag, local_item) {
                        out.push(MatchedMod {
                            text: text3,
                            tag: l.tag.clone(),
                            tier: l.tier,
                            stat_id: Some(c.id.clone()),
                            template: Some(c.text.clone()),
                            value: joined.value,
                            range: l.range.clone(),
                            ..Default::default()
                        });
                        i += 3;
                        continue;
                    }
                }
            }
            if i + 1 < ls.len() && ls[i + 1].tag == l.tag {
                let text2 = format!("{}\n{}", l.text, ls[i + 1].text);
                if let Some(joined) = self.lookup_any(&text2) {
                    if let Some(c) = Self::pick(joined.cands, &l.tag, local_item) {
                        out.push(MatchedMod {
                            text: text2,
                            tag: l.tag.clone(),
                            tier: l.tier,
                            stat_id: Some(c.id.clone()),
                            template: Some(c.text.clone()),
                            value: joined.value,
                            range: l.range.clone(),
                            ..Default::default()
                        });
                        i += 2;
                        continue;
                    }
                }
            }
            if let Some(rune) = self.forged(&l.text) {
                out.push(MatchedMod {
                    text: l.text.clone(),
                    tag: "rune".to_string(),
                    stat_id: Some(rune.id.clone()),
                    template: Some(rune.text.clone()),
                    forged: true,
                    ..Default::default()
                });
                i += 1;
                continue;
            }
            if let Some(m) = self.lookup_any(&l.text) {
                if let Some(c) = Self::pick(m.cands, &l.tag, local_item) {
                    out.push(MatchedMod {
                        text: l.text.clone(),
                        tag: l.tag.clone(),
                        tier: l.tier,
                        stat_id: Some(c.id.clone()),
                        template: Some(c.text.clone()),
                        value: m.value,
                        range: l.range.clone(),
                        text_range: l.text_range.clone(),
                        flipped: m.flipped,
                        ..Default::default()
                    });
                    i += 1;
                    continue;
                }
            }
            out.push(MatchedMod {
                text: l.text.clone(),
                tag: l.tag.clone(),
                tier: l.tier,
                ..Default::default()
            });
            i += 1;
        }
        Self::merge_same(out)
    }

    fn merge_same(mods: Vec<MatchedMod>) -> Vec<MatchedMod> {
        let mut out: Vec<MatchedMod> = Vec::new();
        let mut by_id: HashMap<String, usize> = HashMap::new();
        for m in mods {
            if let Some(ref sid) = m.stat_id {
                if let Some(&idx) = by_id.get(sid) {
                    let prev = &mut out[idx];
                    if prev.parts.is_none() {
                        prev.parts = Some(vec![prev.text.clone()]);
                        prev.tiers = Some(vec![prev.tier]);
                    }
                    prev.parts.as_mut().unwrap().push(m.text.clone());
                    prev.tiers.as_mut().unwrap().push(m.tier);
                    if let Some(v) = m.value {
                        prev.value = Some(prev.value.unwrap_or(0.0) + v);
                    }
                    prev.range = match (&prev.range, &m.range) {
                        (Some(a), Some(b)) => Some(crate::parser::TierRange {
                            lo: a.lo + b.lo,
                            hi: a.hi + b.hi,
                        }),
                        _ => None,
                    };
                    if let Some(t) = m.tier {
                        if prev.tier.map_or(true, |pt| t < pt) {
                            prev.tier = Some(t);
                        }
                    }
                    prev.text = prev.parts.as_ref().unwrap().join("\n");
                    continue;
                }
                by_id.insert(sid.clone(), out.len());
            }
            out.push(m);
        }
        out
    }

    pub fn find(&self, text: &str, group: &str) -> Option<(String, Option<f64>)> {
        let m = self
            .local_index
            .as_ref()
            .and_then(|li| Self::lookup_in(li, text))
            .or_else(|| Self::lookup_in(&self.index, text))?;
        let c = m.cands.iter().find(|x| x.group == group)?;
        Some((c.id.clone(), m.value))
    }

    pub fn stat_for(&self, text: &str, tag: &str, item_class: &str) -> Option<(String, Option<f64>)> {
        let m = Self::lookup_in(&self.index, text)?;
        let c = Self::pick(m.cands, tag, variant_of(item_class))?;
        Some((c.id.clone(), m.value))
    }

    pub fn ordinal(&self, stat_id: &str, text: &str, text_range: Option<&str>) -> Option<OrdinalInfo> {
        let tr = text_range?;
        let (base, _) = stat_id.split_once('|')?;
        let opts = self.by_base_id.get(base)?;
        if opts.len() < 3 {
            return None;
        }
        let mut pre = opts[0].2.as_str();
        let mut suf = opts[0].2.as_str();
        for (_, _, tx) in opts {
            while !tx.starts_with(pre) {
                let len = pre.chars().next_back()?.len_utf8();
                pre = &pre[..pre.len() - len];
            }
            while !tx.ends_with(suf) {
                let len = suf.chars().next()?.len_utf8();
                suf = &suf[len..];
            }
        }
        fn part<'a>(x: &'a str, pre: &str, suf: &str) -> &'a str {
            let end = x.len().saturating_sub(suf.len());
            if pre.len() <= end {
                &x[pre.len()..end]
            } else {
                ""
            }
        }
        let sizes = [
            "Very Small",
            "Small",
            "Medium-Small",
            "Medium",
            "Medium-Large",
            "Large",
            "Very Large",
            "Massive",
        ];
        if !opts.iter().all(|(_, _, tx)| sizes.contains(&part(tx, pre, suf))) {
            return None;
        }
        let by_part: HashMap<&str, i64> = opts
            .iter()
            .map(|(n, _, tx)| (part(tx, pre, suf), *n))
            .collect();
        let cur = opts.iter().find(|(_, _, tx)| tx == text)?.0;
        let tr_body = tr.strip_suffix(suf).unwrap_or(tr);
        for (i, ch) in tr_body.char_indices() {
            if ch != '-' || i == 0 {
                continue;
            }
            let a = &tr_body[..i];
            let b = &tr_body[i + 1..];
            if let (Some(&lo), Some(&hi)) = (by_part.get(a), by_part.get(b)) {
                if hi > lo {
                    return Some(OrdinalInfo {
                        idx: cur,
                        lo,
                        hi,
                        lo_text: a.to_string(),
                        hi_text: b.to_string(),
                    });
                }
            }
        }
        None
    }

    pub fn option_count(&self, stat_id: &str) -> usize {
        let Some((base, _)) = stat_id.split_once('|') else {
            return 0;
        };
        self.by_base_id
            .get(base)
            .map(|v| v.iter().map(|(_, id, _)| id).collect::<HashSet<_>>().len())
            .unwrap_or(0)
    }

    pub fn variants_of(&self, stat_id: &str) -> Vec<String> {
        let Some(m) = VARIANT_ID_RE.captures(stat_id) else {
            return vec![stat_id.to_string()];
        };
        let rest = &m[2];
        ["explicit", "crafted", "fractured", "desecrated"]
            .into_iter()
            .map(|g| format!("{g}.{rest}"))
            .filter(|id| self.en_by_id.contains_key(id))
            .collect()
    }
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
        let mut s = String::new();
        gz.read_to_string(&mut s).unwrap();
        let v: serde_json::Value = serde_json::from_str(&s).unwrap();
        let mut idx = StatsIndex::default();
        assert!(idx.build(&v));
        idx
    }

    #[test]
    fn matches_from_nothing_and_grand_spectrum() {
        let idx = load_stats();
        let fn_txt = std::fs::read_to_string("../test/fixtures/unique-from-nothing.txt").unwrap();
        let fn_it = parse_item(&fn_txt).unwrap();
        let fn_mods = idx.match_mods(&fn_it);
        assert!(fn_mods.iter().any(|m| m.stat_id.is_some()));

        let gs_txt =
            std::fs::read_to_string("../test/fixtures/unique-grand-spectrum-corrupted.txt").unwrap();
        let gs_it = parse_item(&gs_txt).unwrap();
        let gs_mods = idx.match_mods(&gs_it);
        assert!(gs_mods
            .iter()
            .any(|m| m.stat_id.as_deref().unwrap_or("").starts_with("enchant.")));
    }

    #[test]
    fn flips_reduced_to_negative_increased() {
        let idx = load_stats();
        let it = parse_item(
            "Item Class: Helmets\nRarity: Rare\nTest\nIron Crown\n--------\n25% reduced Attribute Requirements\n",
        )
        .unwrap();
        let mods = idx.match_mods(&it);
        assert_eq!(mods.len(), 1);
        assert!(mods[0].flipped);
        assert_eq!(mods[0].value, Some(-25.0));
    }
}

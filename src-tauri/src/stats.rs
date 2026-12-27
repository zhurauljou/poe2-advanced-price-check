use crate::parser::ParsedItem;
use crate::weights::{is_armour, is_local_class, is_martial_weapon, is_shield};
use rustc_hash::{FxHashMap, FxHashSet};
use serde::de::{DeserializeSeed, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use std::sync::Arc;

#[inline]
fn intern_group(g: &str) -> Cow<'static, str> {
    match g {
        "explicit" => Cow::Borrowed("explicit"),
        "implicit" => Cow::Borrowed("implicit"),
        "enchant" => Cow::Borrowed("enchant"),
        "rune" => Cow::Borrowed("rune"),
        "crafted" => Cow::Borrowed("crafted"),
        "fractured" => Cow::Borrowed("fractured"),
        "desecrated" => Cow::Borrowed("desecrated"),
        "pseudo" => Cow::Borrowed("pseudo"),
        "sanctum" => Cow::Borrowed("sanctum"),
        "skill" => Cow::Borrowed("skill"),
        other => Cow::Owned(other.to_string()),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatVariant {
    None,
    Local,
    Jewel,
}

#[inline]
fn strip_variant_en(s: &str) -> (&str, StatVariant) {
    if let Some(head) = s.strip_suffix(" (Local)") {
        (head, StatVariant::Local)
    } else if let Some(head) = s.strip_suffix(" (Jewel)") {
        (head, StatVariant::Jewel)
    } else {
        (s, StatVariant::None)
    }
}

#[inline]
fn strip_variant_local(s: &str) -> (&str, StatVariant) {
    if let Some(head) = s.strip_suffix(" (Local)") {
        (head, StatVariant::Local)
    } else if let Some(head) = s.strip_suffix(" (На предмете)") {
        (head, StatVariant::Local)
    } else {
        (s, StatVariant::None)
    }
}

#[inline]
fn strip_variant_any_en(s: &str) -> &str {
    strip_variant_en(s).0
}

#[inline]
fn strip_variant_any_local(s: &str) -> &str {
    strip_variant_local(s).0
}

#[inline]
fn paren_end_prefix(s: &str) -> Option<&str> {
    let body = s.strip_suffix(')')?;
    let open = body.rfind(" (")?;
    if open == 0 {
        return None;
    }
    let inner = &body[open + 2..];
    if inner.contains('(') || inner.contains(')') {
        return None;
    }
    Some(&body[..open])
}

#[inline]
fn variant_for_stat(item_class: &str, base_en: &str) -> StatVariant {
    if item_class == "Jewels" {
        return StatVariant::Jewel;
    }
    match base_en {
        "#% increased Attack Speed" | "# to Accuracy Rating" | "Culling Strike" => {
            if is_martial_weapon(item_class) {
                StatVariant::Local
            } else {
                StatVariant::None
            }
        }
        "#% increased Block chance" => {
            if is_shield(item_class) {
                StatVariant::Local
            } else {
                StatVariant::None
            }
        }
        "# to maximum Energy Shield"
        | "# to Evasion Rating"
        | "# to Armour"
        | "#% increased Evasion Rating"
        | "#% increased Armour" => {
            if is_armour(item_class) {
                StatVariant::Local
            } else {
                StatVariant::None
            }
        }
        _ => {
            if is_local_class(item_class) {
                StatVariant::Local
            } else {
                StatVariant::None
            }
        }
    }
}

#[inline]
fn parse_signed_number_end(bytes: &[u8], start: usize) -> Option<(usize, bool, bool)> {
    let n = bytes.len();
    let mut i = start;
    let mut neg = false;
    let mut has_sign = false;
    if i < n && (bytes[i] == b'+' || bytes[i] == b'-') {
        has_sign = true;
        neg = bytes[i] == b'-';
        i += 1;
    }
    let digit_start = i;
    while i < n && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == digit_start {
        return None;
    }
    let mut has_dot = false;
    if i + 1 < n && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        has_dot = true;
        i += 1;
        while i < n && bytes[i].is_ascii_digit() {
            i += 1;
        }
    }
    let _ = (neg, has_sign);
    Some((i, has_dot, has_sign))
}

/// Fused single-pass normalization + numeric average computation.
/// Produces the exact same normalized string as:
/// `NUM_RE.replace_all(s, "#").replace("+#", "#").trim()`
/// and returns the average of all matched numbers (or `None` if there were none).
pub fn norm_and_avg_into(s: &str, out: &mut String) -> Option<f64> {
    let trimmed = s.trim();
    out.clear();
    let bytes = trimmed.as_bytes();
    let n = bytes.len();
    let mut sum = 0.0_f64;
    let mut count = 0u32;
    let mut chunk_start = 0usize;
    let mut i = 0usize;

    while i < n {
        let b = bytes[i];
        if b == b'#' && (i > chunk_start && bytes[i - 1] == b'+' || (i == chunk_start && out.ends_with('+'))) {
            if i > chunk_start {
                out.push_str(&trimmed[chunk_start..i - 1]);
            } else {
                out.pop();
            }
            out.push('#');
            i += 1;
            chunk_start = i;
            continue;
        }
        let maybe_num = b.is_ascii_digit()
            || ((b == b'+' || b == b'-') && i + 1 < n && bytes[i + 1].is_ascii_digit());
        if maybe_num {
            if let Some((end, has_dot, has_sign)) = parse_signed_number_end(bytes, i) {
                let mut flush_end = i;
                // Collapse `+#` (which happens on `++5` after replacing `+5` with `#`).
                if flush_end > chunk_start && bytes[flush_end - 1] == b'+' {
                    flush_end -= 1;
                }
                if flush_end > chunk_start {
                    out.push_str(&trimmed[chunk_start..flush_end]);
                } else if flush_end == chunk_start && out.ends_with('+') {
                    out.pop();
                }
                out.push('#');

                // Fast integer path for numbers up to 15 digits.
                let digit_len = end - i - usize::from(has_sign);
                let val = if !has_dot && digit_len <= 15 {
                    let mut acc: i64 = 0;
                    let dstart = i + usize::from(has_sign);
                    for &d in &bytes[dstart..end] {
                        acc = acc * 10 + (d - b'0') as i64;
                    }
                    if bytes[i] == b'-' {
                        -(acc as f64)
                    } else {
                        acc as f64
                    }
                } else {
                    trimmed[i..end].parse::<f64>().unwrap_or(0.0)
                };
                sum += val;
                count += 1;
                i = end;
                chunk_start = end;
                continue;
            }
        }
        i += 1;
    }

    if chunk_start < n {
        out.push_str(&trimmed[chunk_start..n]);
    }
    if count == 0 {
        None
    } else {
        Some(sum / count as f64)
    }
}

/// Fused single-pass normalization without numeric parsing (for index building).
pub fn norm_into(s: &str, out: &mut String) {
    let trimmed = s.trim();
    out.clear();
    let bytes = trimmed.as_bytes();
    let n = bytes.len();
    let mut chunk_start = 0usize;
    let mut i = 0usize;

    while i < n {
        let b = bytes[i];
        if b == b'#' && (i > chunk_start && bytes[i - 1] == b'+' || (i == chunk_start && out.ends_with('+'))) {
            if i > chunk_start {
                out.push_str(&trimmed[chunk_start..i - 1]);
            } else {
                out.pop();
            }
            out.push('#');
            i += 1;
            chunk_start = i;
            continue;
        }
        let maybe_num = b.is_ascii_digit()
            || ((b == b'+' || b == b'-') && i + 1 < n && bytes[i + 1].is_ascii_digit());
        if maybe_num {
            if let Some((end, _, _)) = parse_signed_number_end(bytes, i) {
                let mut flush_end = i;
                if flush_end > chunk_start && bytes[flush_end - 1] == b'+' {
                    flush_end -= 1;
                }
                if flush_end > chunk_start {
                    out.push_str(&trimmed[chunk_start..flush_end]);
                } else if flush_end == chunk_start && out.ends_with('+') {
                    out.pop();
                }
                out.push('#');
                i = end;
                chunk_start = end;
                continue;
            }
        }
        i += 1;
    }

    if chunk_start < n {
        out.push_str(&trimmed[chunk_start..n]);
    }
}

pub fn norm(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    norm_into(s, &mut out);
    out
}

#[allow(dead_code)]
pub fn template_key(s: &str) -> String {
    strip_variant_any_en(s).replace("+#", "#").to_lowercase()
}

#[inline]
fn forged_index_from_word(word: &str) -> Option<usize> {
    match word {
        "Breath" => Some(0),   // Cold
        "Passion" => Some(1),  // Fire
        "Ire" => Some(2),      // Lightning
        "Betrayal" => Some(3), // Chaos
        _ => None,
    }
}

#[inline]
fn forged_word(text: &str) -> Option<&str> {
    let mid = text
        .strip_prefix("Forged by the ")
        .and_then(|r| r.strip_suffix(" of Aldur"))?;
    if !mid.is_empty() && mid.chars().all(|c| c.is_alphanumeric() || c == '_') {
        Some(mid)
    } else {
        None
    }
}

#[inline]
fn has_flip_word(s: &str) -> bool {
    s.contains(" reduced ")
        || s.contains(" less ")
        || s.contains(" fewer ")
        || s.contains(" shorter ")
        || s.contains(" slower ")
        || s.contains(" уменьшение ")
        || s.contains(" снижение ")
        || s.contains(" меньше")
}

#[inline]
fn first_line(s: &str) -> &str {
    s.split_once('\n').map_or(s, |(h, _)| h)
}

#[derive(Debug, Clone)]
pub struct StatCandidate {
    pub id: Arc<str>,
    pub group: Cow<'static, str>,
    pub text: Arc<str>,
    pub local: Arc<str>,
    pub variant: StatVariant,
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

pub struct LookupResult<'a> {
    pub cands: &'a [StatCandidate],
    pub value: Option<f64>,
    pub flipped: bool,
}

#[derive(Default)]
pub struct StatsIndex {
    index: FxHashMap<String, Vec<StatCandidate>>,
    local_index: Option<FxHashMap<String, Vec<StatCandidate>>>,
    en_by_id: FxHashMap<Arc<str>, Arc<str>>,
    by_base_id: FxHashMap<String, Vec<(i64, Arc<str>, Arc<str>)>>,
    multiline_first: FxHashSet<String>,
    local_multiline_first: FxHashSet<String>,
    forged_runes: [Option<StatCandidate>; 4],
}

impl StatsIndex {
    fn clear_en(&mut self) {
        self.index.clear();
        self.en_by_id.clear();
        self.by_base_id.clear();
        self.multiline_first.clear();
        self.forged_runes = [None, None, None, None];
    }

    fn insert_en_entry(
        &mut self,
        extra: &mut FxHashMap<String, Vec<StatCandidate>>,
        group: &Cow<'static, str>,
        eid: String,
        etext: String,
        norm_buf: &mut String,
    ) {
        let id: Arc<str> = Arc::from(eid);
        let text: Arc<str> = Arc::from(etext);
        let (stripped, variant) = strip_variant_en(&text);
        norm_into(stripped, norm_buf);
        let key = norm_buf.clone();
        if let Some((first, _)) = key.split_once('\n') {
            self.multiline_first.insert(first.to_string());
        }
        let cand = StatCandidate {
            id: id.clone(),
            group: group.clone(),
            text: text.clone(),
            local: text.clone(),
            variant,
        };
        if group == "rune" {
            for (slot, needle) in [
                (0usize, "equivalent Cold modifiers"),
                (1usize, "equivalent Fire modifiers"),
                (2usize, "equivalent Lightning modifiers"),
                (3usize, "equivalent Chaos modifiers"),
            ] {
                if self.forged_runes[slot].is_none() && text.contains(needle) {
                    self.forged_runes[slot] = Some(cand.clone());
                }
            }
        }
        self.en_by_id.insert(id.clone(), text.clone());
        if let Some((base, num_s)) = id.split_once('|') {
            if let Ok(n) = num_s.parse::<i64>() {
                self.by_base_id
                    .entry(base.to_string())
                    .or_default()
                    .push((n, id, text.clone()));
            }
        }
        if variant == StatVariant::None {
            if let Some(pfx) = paren_end_prefix(&text) {
                norm_into(pfx, norm_buf);
                let k = norm_buf.clone();
                if let Some((first, _)) = k.split_once('\n') {
                    self.multiline_first.insert(first.to_string());
                }
                extra.entry(k).or_default().push(cand.clone());
            }
        }
        if text.contains(" an additional ") {
            let alt = text.replace(" an additional ", " # additional ");
            norm_into(&alt, norm_buf);
            let k = norm_buf.clone();
            if let Some((first, _)) = k.split_once('\n') {
                self.multiline_first.insert(first.to_string());
            }
            extra.entry(k).or_default().push(cand.clone());
        }
        self.index.entry(key).or_default().push(cand);
    }

    fn finish_en(&mut self, extra: FxHashMap<String, Vec<StatCandidate>>) {
        for (k, v) in extra {
            self.index.entry(k).or_insert(v);
        }
    }

    fn insert_local_entry(
        idx: &mut FxHashMap<String, Vec<StatCandidate>>,
        multiline_first: &mut FxHashSet<String>,
        en_by_id: &FxHashMap<Arc<str>, Arc<str>>,
        group: &Cow<'static, str>,
        eid: String,
        etext: String,
        norm_buf: &mut String,
    ) {
        let id: Arc<str> = Arc::from(eid);
        let local: Arc<str> = Arc::from(etext);
        let (stripped, variant) = strip_variant_local(&local);
        norm_into(stripped, norm_buf);
        let key = norm_buf.clone();
        if let Some((first, _)) = key.split_once('\n') {
            multiline_first.insert(first.to_string());
        }
        let en_text = en_by_id.get(&id).cloned().unwrap_or_else(|| local.clone());
        idx.entry(key).or_default().push(StatCandidate {
            id,
            group: group.clone(),
            text: en_text,
            local,
            variant,
        });
    }

    /// Streaming zero-DOM parser for trade `stats.json` bytes.
    pub fn build_from_bytes(&mut self, bytes: &[u8]) -> bool {
        self.clear_en();
        let mut extra: FxHashMap<String, Vec<StatCandidate>> = FxHashMap::default();
        let mut norm_buf = String::with_capacity(128);
        let mut de = serde_json::Deserializer::from_slice(bytes);
        let seed = StatsRootSeed {
            stats: self,
            extra: &mut extra,
            norm_buf: &mut norm_buf,
            is_local: false,
            local_map: None,
        };
        if seed.deserialize(&mut de).is_err() {
            return false;
        }
        self.finish_en(extra);
        true
    }

    /// Streaming zero-DOM parser for localized `stats.json` bytes.
    pub fn build_local_from_bytes(&mut self, bytes: &[u8]) -> bool {
        let mut idx: FxHashMap<String, Vec<StatCandidate>> = FxHashMap::default();
        let mut extra: FxHashMap<String, Vec<StatCandidate>> = FxHashMap::default();
        let mut norm_buf = String::with_capacity(128);
        self.local_multiline_first.clear();
        let mut de = serde_json::Deserializer::from_slice(bytes);
        let seed = StatsRootSeed {
            stats: self,
            extra: &mut extra,
            norm_buf: &mut norm_buf,
            is_local: true,
            local_map: Some(&mut idx),
        };
        if seed.deserialize(&mut de).is_err() {
            return false;
        }
        self.local_index = Some(idx);
        true
    }

    /// Streaming zero-DOM parser for `{ "en": { "result": [...] }, "ru": { "result": [...] } }`.
    pub fn build_sample_from_bytes(&mut self, bytes: &[u8]) -> bool {
        self.clear_en();
        self.local_index = None;
        self.local_multiline_first.clear();
        let mut extra: FxHashMap<String, Vec<StatCandidate>> = FxHashMap::default();
        let mut norm_buf = String::with_capacity(128);
        let mut de = serde_json::Deserializer::from_slice(bytes);

        struct SampleSeed<'a> {
            stats: &'a mut StatsIndex,
            extra: &'a mut FxHashMap<String, Vec<StatCandidate>>,
            norm_buf: &'a mut String,
        }

        impl<'de, 'a> DeserializeSeed<'de> for SampleSeed<'a> {
            type Value = ();
            fn deserialize<D: serde::Deserializer<'de>>(
                self,
                deserializer: D,
            ) -> Result<(), D::Error> {
                deserializer.deserialize_map(self)
            }
        }

        impl<'de, 'a> Visitor<'de> for SampleSeed<'a> {
            type Value = ();
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("sample stats object with en/ru")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
                let mut local_map: Option<FxHashMap<String, Vec<StatCandidate>>> = None;
                let mut has_ru = false;
                while let Some(key) = map.next_key::<Cow<'de, str>>()? {
                    match key.as_ref() {
                        "en" => {
                            let seed = StatsRootSeed {
                                stats: self.stats,
                                extra: self.extra,
                                norm_buf: self.norm_buf,
                                is_local: false,
                                local_map: None,
                            };
                            map.next_value_seed(seed)?;
                        }
                        "ru" => {
                            has_ru = true;
                            let lm = local_map.get_or_insert_with(FxHashMap::default);
                            let seed = StatsRootSeed {
                                stats: self.stats,
                                extra: self.extra,
                                norm_buf: self.norm_buf,
                                is_local: true,
                                local_map: Some(lm),
                            };
                            map.next_value_seed(seed)?;
                        }
                        _ => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                if has_ru {
                    self.stats.local_index = local_map;
                }
                Ok(())
            }
        }

        let seed = SampleSeed {
            stats: self,
            extra: &mut extra,
            norm_buf: &mut norm_buf,
        };
        if seed.deserialize(&mut de).is_err() {
            return false;
        }
        self.finish_en(extra);
        true
    }

    pub fn build(&mut self, json: &serde_json::Value) -> bool {
        let Some(groups) = json.get("result").and_then(|v| v.as_array()) else {
            return false;
        };
        self.clear_en();
        let mut extra: FxHashMap<String, Vec<StatCandidate>> = FxHashMap::default();
        let mut norm_buf = String::with_capacity(128);
        for g in groups {
            let gid = g.get("id").and_then(|x| x.as_str()).unwrap_or("");
            let group = intern_group(gid);
            if let Some(entries) = g.get("entries").and_then(|x| x.as_array()) {
                for e in entries {
                    let (Some(eid), Some(etext)) = (
                        e.get("id").and_then(|x| x.as_str()),
                        e.get("text").and_then(|x| x.as_str()),
                    ) else {
                        continue;
                    };
                    self.insert_en_entry(
                        &mut extra,
                        &group,
                        eid.to_string(),
                        etext.to_string(),
                        &mut norm_buf,
                    );
                }
            }
        }
        self.finish_en(extra);
        true
    }

    pub fn build_local(&mut self, json: Option<&serde_json::Value>) {
        let Some(val) = json else {
            self.local_index = None;
            self.local_multiline_first.clear();
            return;
        };
        let Some(groups) = val.get("result").and_then(|v| v.as_array()) else {
            return;
        };
        let mut idx: FxHashMap<String, Vec<StatCandidate>> = FxHashMap::default();
        self.local_multiline_first.clear();
        let mut norm_buf = String::with_capacity(128);
        for g in groups {
            let gid = g.get("id").and_then(|x| x.as_str()).unwrap_or("");
            let group = intern_group(gid);
            if let Some(entries) = g.get("entries").and_then(|x| x.as_array()) {
                for e in entries {
                    let (Some(eid), Some(etext)) = (
                        e.get("id").and_then(|x| x.as_str()),
                        e.get("text").and_then(|x| x.as_str()),
                    ) else {
                        continue;
                    };
                    Self::insert_local_entry(
                        &mut idx,
                        &mut self.local_multiline_first,
                        &self.en_by_id,
                        &group,
                        eid.to_string(),
                        etext.to_string(),
                        &mut norm_buf,
                    );
                }
            }
        }
        self.local_index = Some(idx);
    }

    #[inline]
    fn could_start_multiline(&self, norm_first_line: &str) -> bool {
        self.multiline_first.contains(norm_first_line)
            || (!self.local_multiline_first.is_empty()
                && self.local_multiline_first.contains(norm_first_line))
    }

    fn lookup_pre_norm<'a>(
        idx: &'a FxHashMap<String, Vec<StatCandidate>>,
        k: &str,
        value: Option<f64>,
    ) -> Option<LookupResult<'a>> {
        let mut cands = idx
            .get(k)
            .or_else(|| k.strip_suffix('s').and_then(|s| idx.get(s)));
        let mut sign = 1.0_f64;
        if cands.is_none() && has_flip_word(k) {
            for (a, b) in [
                (" reduced ", " increased "),
                (" less ", " more "),
                (" fewer ", " additional "),
                (" shorter ", " longer "),
                (" slower ", " faster "),
                (" уменьшение ", " увеличение "),
                (" снижение ", " повышение "),
                (" меньше", " больше"),
            ] {
                if k.contains(a) {
                    let alt = k.replace(a, b);
                    if let Some(found) = idx.get(&alt) {
                        cands = Some(found);
                        sign = -1.0;
                        break;
                    }
                }
            }
        }
        let cands = cands?;
        let val = value.map(|v| sign * v);
        Some(LookupResult {
            cands,
            value: val,
            flipped: sign < 0.0,
        })
    }

    fn lookup_in<'a>(
        idx: &'a FxHashMap<String, Vec<StatCandidate>>,
        text: &str,
        norm_buf: &mut String,
    ) -> Option<LookupResult<'a>> {
        let value = norm_and_avg_into(text, norm_buf);
        Self::lookup_pre_norm(idx, norm_buf, value)
    }

    #[inline]
    fn lookup_any_pre_norm(&self, k: &str, value: Option<f64>) -> Option<LookupResult<'_>> {
        if let Some(ref li) = self.local_index {
            if let Some(r) = Self::lookup_pre_norm(li, k, value) {
                return Some(r);
            }
        }
        Self::lookup_pre_norm(&self.index, k, value)
    }

    #[inline]
    fn lookup_any(&self, text: &str, norm_buf: &mut String) -> Option<LookupResult<'_>> {
        let value = norm_and_avg_into(text, norm_buf);
        self.lookup_any_pre_norm(norm_buf, value)
    }

    pub fn local_to_english(&self, text: &str) -> Option<String> {
        let li = self.local_index.as_ref()?;
        let cleaned = strip_value_ranges_local(text);
        let mut norm_buf = String::with_capacity(cleaned.len());
        let m = Self::lookup_in(li, &cleaned, &mut norm_buf)?;
        let c = m
            .cands
            .iter()
            .find(|x| x.group == "explicit" && self.en_by_id.contains_key(&x.id))
            .or_else(|| m.cands.iter().find(|x| self.en_by_id.contains_key(&x.id)))?;
        let mut en = strip_variant_any_en(&self.en_by_id[&c.id]).to_string();
        if m.flipped {
            en = replace_word_once(&en, "increased", "reduced");
            en = replace_word_once(&en, "more", "less");
            en = replace_word_once(&en, "additional", "fewer");
            en = replace_word_once(&en, "longer", "shorter");
            en = replace_word_once(&en, "faster", "slower");
        }
        let local_clean = strip_variant_any_local(&c.local);
        let tpl = extract_tpl_tokens(local_clean);
        let nums = extract_nums_with_ranges(text);
        let vals: Vec<&str> = nums
            .into_iter()
            .enumerate()
            .filter(|(i, _)| tpl.get(*i).map_or(true, |t| *t == "#"))
            .map(|(_, v)| v)
            .collect();
        let mut out = String::with_capacity(en.len() + 16);
        let mut vi = 0usize;
        let bytes = en.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let has_plus = bytes[i] == b'+' && i + 1 < bytes.len() && bytes[i + 1] == b'#';
            if has_plus || bytes[i] == b'#' {
                if let Some(&v) = vals.get(vi) {
                    vi += 1;
                    if has_plus && !v.starts_with('+') && !v.starts_with('-') {
                        out.push('+');
                    }
                    out.push_str(v);
                } else {
                    if has_plus {
                        out.push('+');
                    }
                    out.push('#');
                }
                i += if has_plus { 2 } else { 1 };
            } else {
                let ch = en[i..].chars().next().unwrap();
                out.push(ch);
                i += ch.len_utf8();
            }
        }
        Some(out)
    }

    #[inline]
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

    /// Zero-allocation candidate picker.
    #[inline]
    fn pick<'a>(
        cands: &'a [StatCandidate],
        tag: &str,
        item_class: &str,
    ) -> Option<&'a StatCandidate> {
        let group = Self::tag_group(tag);
        let target_group = if tag == "corrupted" && cands.iter().any(|c| c.group == "enchant") {
            "enchant"
        } else if cands.iter().any(|c| c.group == group) {
            group
        } else if cands.iter().any(|c| c.group == "explicit") {
            "explicit"
        } else {
            return None;
        };
        let mut first: Option<&'a StatCandidate> = None;
        for c in cands {
            if c.group == target_group {
                let want = variant_for_stat(item_class, strip_variant_any_en(&c.text));
                if c.variant == want {
                    return Some(c);
                }
                if first.is_none() {
                    first = Some(c);
                }
            }
        }
        first
    }

    #[inline]
    fn forged(&self, text: &str) -> Option<&StatCandidate> {
        let w = forged_word(text)?;
        let slot = forged_index_from_word(w)?;
        self.forged_runes[slot].as_ref()
    }

    pub fn match_mods(&self, item: &ParsedItem) -> Vec<MatchedMod> {
        if self.index.is_empty() {
            return Vec::new();
        }
        let item_class = item.item_class.as_str();
        let ls = &item.mod_lines;
        let n = ls.len();
        let mut out = Vec::with_capacity(n);
        let mut norm_buf = String::with_capacity(128);
        let mut join_buf = String::with_capacity(192);
        let mut join_norm_buf = String::with_capacity(192);
        let mut i = 0;

        while i < n {
            let l = &ls[i];
            let first_avg = norm_and_avg_into(&l.text, &mut norm_buf);
            let try_multi = i + 1 < n
                && ls[i + 1].tag == l.tag
                && (self.could_start_multiline(first_line(&norm_buf)) || has_flip_word(&norm_buf));

            if try_multi {
                if i + 2 < n && ls[i + 2].tag == l.tag {
                    join_buf.clear();
                    join_buf.push_str(&l.text);
                    join_buf.push('\n');
                    join_buf.push_str(&ls[i + 1].text);
                    join_buf.push('\n');
                    join_buf.push_str(&ls[i + 2].text);
                    if let Some(joined) = self.lookup_any(&join_buf, &mut join_norm_buf) {
                        if let Some(c) = Self::pick(joined.cands, &l.tag, item_class) {
                            out.push(MatchedMod {
                                text: join_buf.clone(),
                                tag: l.tag.clone(),
                                tier: l.tier,
                                stat_id: Some(c.id.to_string()),
                                template: Some(c.text.to_string()),
                                value: joined.value,
                                range: l.range.clone(),
                                ..Default::default()
                            });
                            i += 3;
                            continue;
                        }
                    }
                }
                join_buf.clear();
                join_buf.push_str(&l.text);
                join_buf.push('\n');
                join_buf.push_str(&ls[i + 1].text);
                if let Some(joined) = self.lookup_any(&join_buf, &mut join_norm_buf) {
                    if let Some(c) = Self::pick(joined.cands, &l.tag, item_class) {
                        out.push(MatchedMod {
                            text: join_buf.clone(),
                            tag: l.tag.clone(),
                            tier: l.tier,
                            stat_id: Some(c.id.to_string()),
                            template: Some(c.text.to_string()),
                            value: joined.value,
                            range: l.range.clone(),
                            ..Default::default()
                        });
                        i += 2;
                        continue;
                    }
                }
            }

            if l.text.starts_with("Forged by the ") {
                if let Some(rune) = self.forged(&l.text) {
                    out.push(MatchedMod {
                        text: l.text.clone(),
                        tag: "rune".to_string(),
                        stat_id: Some(rune.id.to_string()),
                        template: Some(rune.text.to_string()),
                        forged: true,
                        ..Default::default()
                    });
                    i += 1;
                    continue;
                }
            }

            if let Some(m) = self.lookup_any_pre_norm(&norm_buf, first_avg) {
                if let Some(c) = Self::pick(m.cands, &l.tag, item_class) {
                    out.push(MatchedMod {
                        text: l.text.clone(),
                        tag: l.tag.clone(),
                        tier: l.tier,
                        stat_id: Some(c.id.to_string()),
                        template: Some(c.text.to_string()),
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
        if mods.len() <= 1 {
            return mods;
        }
        let mut out: Vec<MatchedMod> = Vec::with_capacity(mods.len());
        let mut by_id: FxHashMap<String, usize> = FxHashMap::default();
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
        let mut norm_buf = String::with_capacity(text.len());
        let val = norm_and_avg_into(text, &mut norm_buf);
        let m = self
            .local_index
            .as_ref()
            .and_then(|li| Self::lookup_pre_norm(li, &norm_buf, val))
            .or_else(|| Self::lookup_pre_norm(&self.index, &norm_buf, val))?;
        let c = m.cands.iter().find(|x| x.group == group)?;
        Some((c.id.to_string(), m.value))
    }

    pub fn stat_for(&self, text: &str, tag: &str, item_class: &str) -> Option<(String, Option<f64>)> {
        let mut norm_buf = String::with_capacity(text.len());
        let m = Self::lookup_in(&self.index, text, &mut norm_buf)?;
        let c = Self::pick(m.cands, tag, item_class)?;
        Some((c.id.to_string(), m.value))
    }

    pub fn ordinal(&self, stat_id: &str, text: &str, text_range: Option<&str>) -> Option<OrdinalInfo> {
        let tr = text_range?;
        let (base, _) = stat_id.split_once('|')?;
        let opts = self.by_base_id.get(base)?;
        if opts.len() < 3 {
            return None;
        }
        let mut pre = opts[0].2.as_ref();
        let mut suf = opts[0].2.as_ref();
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
        let by_part: FxHashMap<&str, i64> = opts
            .iter()
            .map(|(n, _, tx)| (part(tx, pre, suf), *n))
            .collect();
        let cur = opts.iter().find(|(_, _, tx)| tx.as_ref() == text)?.0;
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
            .map(|v| v.iter().map(|(_, id, _)| id).collect::<FxHashSet<_>>().len())
            .unwrap_or(0)
    }

    pub fn variants_of(&self, stat_id: &str) -> Vec<String> {
        let rest = ["explicit.", "crafted.", "fractured.", "desecrated."]
            .into_iter()
            .find_map(|pfx| stat_id.strip_prefix(pfx));
        let Some(rest) = rest.filter(|r| !r.is_empty()) else {
            return vec![stat_id.to_string()];
        };
        ["explicit", "crafted", "fractured", "desecrated"]
            .into_iter()
            .map(|g| format!("{g}.{rest}"))
            .filter(|id| self.en_by_id.contains_key(id.as_str()))
            .collect()
    }
}

// ---------- Streaming JSON Visitor ----------

struct StatsRootSeed<'a> {
    stats: &'a mut StatsIndex,
    extra: &'a mut FxHashMap<String, Vec<StatCandidate>>,
    norm_buf: &'a mut String,
    is_local: bool,
    local_map: Option<&'a mut FxHashMap<String, Vec<StatCandidate>>>,
}

impl<'de, 'a> DeserializeSeed<'de> for StatsRootSeed<'a> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de, 'a> Visitor<'de> for StatsRootSeed<'a> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("trade stats object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        while let Some(key) = map.next_key::<Cow<'de, str>>()? {
            if key == "result" {
                let seed = GroupsSeed {
                    stats: self.stats,
                    extra: self.extra,
                    norm_buf: self.norm_buf,
                    is_local: self.is_local,
                    local_map: self.local_map,
                };
                map.next_value_seed(seed)?;
                return Ok(());
            } else {
                map.next_value::<IgnoredAny>()?;
            }
        }
        Ok(())
    }
}

struct GroupsSeed<'a> {
    stats: &'a mut StatsIndex,
    extra: &'a mut FxHashMap<String, Vec<StatCandidate>>,
    norm_buf: &'a mut String,
    is_local: bool,
    local_map: Option<&'a mut FxHashMap<String, Vec<StatCandidate>>>,
}

impl<'de, 'a> DeserializeSeed<'de> for GroupsSeed<'a> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, 'a> Visitor<'de> for GroupsSeed<'a> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("array of stat groups")
    }
    fn visit_seq<A: SeqAccess<'de>>(mut self, mut seq: A) -> Result<(), A::Error> {
        loop {
            let lm = self.local_map.as_deref_mut();
            let seed = OneGroupSeed {
                stats: self.stats,
                extra: self.extra,
                norm_buf: self.norm_buf,
                is_local: self.is_local,
                local_map: lm,
            };
            if seq.next_element_seed(seed)?.is_none() {
                break;
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
struct StreamEntry {
    id: Option<String>,
    text: Option<String>,
}

struct OneGroupSeed<'a> {
    stats: &'a mut StatsIndex,
    extra: &'a mut FxHashMap<String, Vec<StatCandidate>>,
    norm_buf: &'a mut String,
    is_local: bool,
    local_map: Option<&'a mut FxHashMap<String, Vec<StatCandidate>>>,
}

impl<'de, 'a> DeserializeSeed<'de> for OneGroupSeed<'a> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_map(self)
    }
}

impl<'de, 'a> Visitor<'de> for OneGroupSeed<'a> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("stat group object")
    }
    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<(), A::Error> {
        let mut group: Option<Cow<'static, str>> = None;
        let mut deferred: Vec<(String, String)> = Vec::new();
        let mut local_map = self.local_map;
        while let Some(key) = map.next_key::<Cow<'de, str>>()? {
            match key.as_ref() {
                "id" => {
                    let id = map.next_value::<Cow<'de, str>>()?;
                    group = Some(intern_group(&id));
                }
                "entries" => {
                    if let Some(ref g) = group {
                        let seed = EntriesSeed {
                            stats: self.stats,
                            extra: self.extra,
                            norm_buf: self.norm_buf,
                            group: g,
                            is_local: self.is_local,
                            local_map: local_map.as_deref_mut(),
                        };
                        map.next_value_seed(seed)?;
                    } else {
                        let entries = map.next_value::<Vec<StreamEntry>>()?;
                        for e in entries {
                            if let (Some(id), Some(text)) = (e.id, e.text) {
                                deferred.push((id, text));
                            }
                        }
                    }
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        if !deferred.is_empty() {
            let g = group.unwrap_or(Cow::Borrowed(""));
            for (eid, etext) in deferred {
                if self.is_local {
                    if let Some(ref mut lm) = local_map {
                        StatsIndex::insert_local_entry(
                            lm,
                            &mut self.stats.local_multiline_first,
                            &self.stats.en_by_id,
                            &g,
                            eid,
                            etext,
                            self.norm_buf,
                        );
                    }
                } else {
                    self.stats
                        .insert_en_entry(self.extra, &g, eid, etext, self.norm_buf);
                }
            }
        }
        Ok(())
    }
}

struct EntriesSeed<'a> {
    stats: &'a mut StatsIndex,
    extra: &'a mut FxHashMap<String, Vec<StatCandidate>>,
    norm_buf: &'a mut String,
    group: &'a Cow<'static, str>,
    is_local: bool,
    local_map: Option<&'a mut FxHashMap<String, Vec<StatCandidate>>>,
}

impl<'de, 'a> DeserializeSeed<'de> for EntriesSeed<'a> {
    type Value = ();
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<(), D::Error> {
        deserializer.deserialize_seq(self)
    }
}

impl<'de, 'a> Visitor<'de> for EntriesSeed<'a> {
    type Value = ();
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("array of stat entries")
    }
    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<(), A::Error> {
        let mut local_map = self.local_map;
        while let Some(e) = seq.next_element::<StreamEntry>()? {
            let (Some(eid), Some(etext)) = (e.id, e.text) else {
                continue;
            };
            if self.is_local {
                if let Some(ref mut lm) = local_map {
                    StatsIndex::insert_local_entry(
                        lm,
                        &mut self.stats.local_multiline_first,
                        &self.stats.en_by_id,
                        self.group,
                        eid,
                        etext,
                        self.norm_buf,
                    );
                }
            } else {
                self.stats
                    .insert_en_entry(self.extra, self.group, eid, etext, self.norm_buf);
            }
        }
        Ok(())
    }
}

// ---------- Helpers for local_to_english ----------

fn strip_value_ranges_local(raw: &str) -> Cow<'_, str> {
    if !raw.contains('(') {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let n = bytes.len();
    let mut out: Option<String> = None;
    let mut last = 0usize;
    let mut i = 0usize;
    while i < n {
        if bytes[i] == b'(' && i > last {
            let prev = raw[..i].chars().next_back().unwrap();
            if !prev.is_whitespace() && prev != '(' {
                let mut j = i + 1;
                let mut ok = true;
                while j < n && bytes[j] != b')' {
                    if bytes[j] == b'(' {
                        ok = false;
                        break;
                    }
                    let ch = raw[j..].chars().next().unwrap();
                    if ch.is_whitespace() {
                        ok = false;
                        break;
                    }
                    j += ch.len_utf8();
                }
                if ok && j < n && bytes[j] == b')' {
                    let inner = &raw[i + 1..j];
                    let first_c = inner.chars().next().map(|c| c.len_utf8()).unwrap_or(0);
                    let last_c = inner.chars().next_back().map(|c| c.len_utf8()).unwrap_or(0);
                    if inner.len() > first_c + last_c
                        && inner[first_c..inner.len() - last_c].contains('-')
                    {
                        let buf = out.get_or_insert_with(|| String::with_capacity(n));
                        buf.push_str(&raw[last..i]);
                        last = j + 1;
                        i = j + 1;
                        continue;
                    }
                }
            }
        }
        i += 1;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&raw[last..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(raw),
    }
}

fn replace_word_once(s: &str, word: &str, replacement: &str) -> String {
    let tb = s.as_bytes();
    let wlen = word.len();
    let mut start = 0;
    while let Some(rel) = s[start..].find(word) {
        let pos = start + rel;
        let end = pos + wlen;
        let before_ok = pos == 0 || !(tb[pos - 1].is_ascii_alphanumeric() || tb[pos - 1] == b'_');
        let after_ok = end == tb.len() || !(tb[end].is_ascii_alphanumeric() || tb[end] == b'_');
        if before_ok && after_ok {
            let mut out = String::with_capacity(s.len() + replacement.len());
            out.push_str(&s[..pos]);
            out.push_str(replacement);
            out.push_str(&s[end..]);
            return out;
        }
        start = end;
    }
    s.to_string()
}

fn extract_tpl_tokens(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        if bytes[i] == b'#' {
            out.push(&s[i..i + 1]);
            i += 1;
        } else if bytes[i].is_ascii_digit()
            || ((bytes[i] == b'+' || bytes[i] == b'-')
                && i + 1 < n
                && bytes[i + 1].is_ascii_digit())
        {
            if let Some((end, _, _)) = parse_signed_number_end(bytes, i) {
                out.push(&s[i..end]);
                i = end;
                continue;
            }
            i += 1;
        } else {
            i += 1;
        }
    }
    out
}

fn extract_nums_with_ranges(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let maybe_num = bytes[i].is_ascii_digit()
            || ((bytes[i] == b'+' || bytes[i] == b'-')
                && i + 1 < n
                && bytes[i + 1].is_ascii_digit());
        if maybe_num {
            if let Some((mut end, _, _)) = parse_signed_number_end(bytes, i) {
                // Optional range suffix: ([^()\s]+-[^()\s]+)
                if end < n && bytes[end] == b'(' {
                    let mut j = end + 1;
                    let mut ok = true;
                    while j < n && bytes[j] != b')' {
                        if bytes[j] == b'(' {
                            ok = false;
                            break;
                        }
                        let ch = s[j..].chars().next().unwrap();
                        if ch.is_whitespace() {
                            ok = false;
                            break;
                        }
                        j += ch.len_utf8();
                    }
                    if ok && j < n && bytes[j] == b')' {
                        let inner = &s[end + 1..j];
                        let first_c = inner.chars().next().map(|c| c.len_utf8()).unwrap_or(0);
                        let last_c = inner.chars().next_back().map(|c| c.len_utf8()).unwrap_or(0);
                        if inner.len() > first_c + last_c
                            && inner[first_c..inner.len() - last_c].contains('-')
                        {
                            end = j + 1;
                        }
                    }
                }
                out.push(&s[i..end]);
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::parse_item;
    use flate2::read::GzDecoder;
    use std::fs::File;
    use std::io::Read;

    fn load_stats_bytes() -> Vec<u8> {
        let f = File::open("../test/fixtures/data/stats.json.gz").unwrap();
        let mut gz = GzDecoder::new(f);
        let mut b = Vec::new();
        gz.read_to_end(&mut b).unwrap();
        b
    }

    fn load_stats() -> StatsIndex {
        let b = load_stats_bytes();
        let mut idx = StatsIndex::default();
        assert!(idx.build_from_bytes(&b));
        idx
    }

    #[test]
    fn norm_handles_plus_and_signed_numbers() {
        assert_eq!(norm("+12 to maximum Life"), "# to maximum Life");
        assert_eq!(norm("++5 to Strength"), "# to Strength");
        assert_eq!(norm("-10.5% to Fire Resistance"), "#% to Fire Resistance");
        let mut buf = String::new();
        let avg = norm_and_avg_into("Adds 10 to 20 Fire Damage", &mut buf);
        assert_eq!(buf, "Adds # to # Fire Damage");
        assert_eq!(avg, Some(15.0));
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

    #[test]
    fn flips_fewer_to_negative_additional() {
        let idx = load_stats();
        let it = parse_item(
            "Item Class: Helmets\nRarity: Unique\nConstricting Command\nViper Cap\n--------\nRequire 4 fewer enemies to be Surrounded\n",
        )
        .unwrap();
        let mods = idx.match_mods(&it);
        assert_eq!(mods.len(), 1);
        assert_eq!(mods[0].stat_id.as_deref(), Some("explicit.stat_2267564181"));
        assert!(mods[0].flipped);
        assert_eq!(mods[0].value, Some(-4.0));
    }

    #[test]
    fn forged_rune_lookup_is_instant() {
        let idx = load_stats();
        let it = parse_item(
            "Item Class: Wands\nRarity: Rare\nTest Wand\nAttuned Wand\n--------\nForged by the Passion of Aldur\n",
        )
        .unwrap();
        let mods = idx.match_mods(&it);
        assert!(mods.iter().any(|m| m.forged && m.tag == "rune"));
    }

    #[test]
    fn sample_stream_and_local_to_english_work() {
        let raw = std::fs::read("../test/fixtures/stats-sample.json").unwrap();
        let mut idx = StatsIndex::default();
        assert!(idx.build_sample_from_bytes(&raw));
        assert!(!idx.index.is_empty());
        assert!(idx.local_index.is_some());
    }

    #[test]
    fn domain_aware_local_vs_global_stat_ids() {
        let idx = load_stats();

        let gloves = parse_item(
            "Item Class: Gloves\nRarity: Unique\nPlaguefinger\nGauze Wraps\n--------\n6% increased Attack Speed\n+120 to Accuracy Rating\n",
        )
        .unwrap();
        let gm = idx.match_mods(&gloves);
        assert_eq!(gm[0].stat_id.as_deref(), Some("explicit.stat_681332047")); // global AS
        assert_eq!(gm[1].stat_id.as_deref(), Some("explicit.stat_803737631")); // global Accuracy

        let bow = parse_item(
            "Item Class: Bows\nRarity: Rare\nTest Bow\nShortbow\n--------\n15% increased Attack Speed\n",
        )
        .unwrap();
        let bm = idx.match_mods(&bow);
        assert_eq!(bm[0].stat_id.as_deref(), Some("explicit.stat_210067635")); // local AS

        let helmet = parse_item(
            "Item Class: Helmets\nRarity: Rare\nTest Helm\nIron Crown\n--------\n10% increased Block chance\n",
        )
        .unwrap();
        assert_eq!(
            idx.match_mods(&helmet)[0].stat_id.as_deref(),
            Some("explicit.stat_4147897060") // global Block
        );

        let shield = parse_item(
            "Item Class: Tower Shields\nRarity: Rare\nTest Shield\nBraced Tower Shield\n--------\n10% increased Block chance\n",
        )
        .unwrap();
        assert_eq!(
            idx.match_mods(&shield)[0].stat_id.as_deref(),
            Some("explicit.stat_2481353198") // local Block
        );

        let staff = parse_item(
            "Item Class: Staves\nRarity: Rare\nTest Staff\nAshen Staff\n--------\n+50 to Armour\n",
        )
        .unwrap();
        assert_eq!(
            idx.match_mods(&staff)[0].stat_id.as_deref(),
            Some("explicit.stat_809229260") // global Armour
        );

        let body = parse_item(
            "Item Class: Body Armours\nRarity: Rare\nTest Armour\nIron Cuirass\n--------\n+50 to Armour\n",
        )
        .unwrap();
        assert_eq!(
            idx.match_mods(&body)[0].stat_id.as_deref(),
            Some("explicit.stat_3484657501") // local Armour
        );
    }
}

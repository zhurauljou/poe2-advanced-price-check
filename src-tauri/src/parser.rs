use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::collections::HashMap;

const SEP: &str = "--------";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TierRange {
    pub lo: f64,
    pub hi: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StackInfo {
    pub size: f64,
    pub max: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemProp {
    pub k: String,
    pub v: String,
    pub aug: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Affix {
    pub side: String,
    pub name: Option<String>,
    pub tag: String,
    pub tier: Option<u32>,
    pub lines: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModLine {
    pub text: String,
    pub tag: String,
    pub tier: Option<u32>,
    pub range: Option<TierRange>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_range: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParsedItem {
    pub item_class: String,
    pub rarity: String,
    pub name: String,
    pub base_type: String,
    pub ilvl: Option<u32>,
    pub quality: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality_kind: Option<String>,
    pub gem_level: Option<u32>,
    pub stack: Option<StackInfo>,
    pub corrupted: bool,
    pub twice_corrupted: bool,
    pub unidentified: bool,
    pub mirrored: bool,
    pub sanctified: bool,
    pub fractured_item: bool,
    pub desecrated_item: bool,
    pub props: HashMap<String, f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub map_labels: Option<HashMap<String, String>>,
    pub properties: Vec<ItemProp>,
    pub requires: Option<String>,
    pub req_level: Option<u32>,
    pub sockets: u32,
    pub advanced: bool,
    pub affixes: Vec<Affix>,
    pub mod_lines: Vec<ModLine>,
    #[serde(default)]
    pub mods: Vec<crate::stats::MatchedMod>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unique_options: Option<Vec<String>>,
}

struct HeaderInfo {
    tag: &'static str,
    tier: Option<u32>,
    boost: u32,
    side: Option<&'static str>,
    name: Option<String>,
    corruption: bool,
    affix_idx: Option<usize>,
}

#[inline]
fn is_not_mod(s: &str) -> bool {
    matches!(
        s,
        "Corrupted"
            | "Twice Corrupted"
            | "Mirrored"
            | "Unidentified"
            | "Fractured Item"
            | "Desecrated Item"
            | "Sanctified"
    )
}

#[inline]
fn is_skip_prop(s: &str) -> bool {
    matches!(
        s,
        "Item Level" | "Requires" | "Stack Size" | "Sockets" | "Note"
    )
}

#[inline]
fn mod_header_inner(s: &str) -> Option<&str> {
    s.strip_prefix("{ ")?.strip_suffix(" }")
}

#[inline]
fn is_paren_line(s: &str) -> bool {
    s.len() >= 2 && s.starts_with('(') && s.ends_with(')')
}

#[inline]
fn is_property_line(s: &str) -> bool {
    let bytes = s.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() {
        return false;
    }
    for i in 1..bytes.len() {
        let b = bytes[i];
        if b == b':' {
            return i + 1 < bytes.len() && bytes[i + 1] == b' ';
        }
        if !(b.is_ascii_alphabetic() || b == b' ' || b == b'\'' || b == b'(' || b == b')') {
            return false;
        }
    }
    false
}

#[inline]
fn match_tag_suffix(s: &str) -> Option<(&str, &'static str)> {
    if !s.ends_with(')') {
        return None;
    }
    const TAGS: [(&str, &str); 6] = [
        (" (implicit)", "implicit"),
        (" (enchant)", "enchant"),
        (" (rune)", "rune"),
        (" (crafted)", "crafted"),
        (" (fractured)", "fractured"),
        (" (desecrated)", "desecrated"),
    ];
    for (suf, tag) in TAGS {
        if let Some(head) = s.strip_suffix(suf) {
            return Some((head, tag));
        }
    }
    None
}

#[inline]
fn is_forged_aldur(s: &str) -> bool {
    let Some(mid) = s
        .strip_prefix("Forged by the ")
        .and_then(|r| r.strip_suffix(" of Aldur"))
    else {
        return false;
    };
    !mid.is_empty() && mid.chars().all(|c| c.is_alphanumeric() || c == '_')
}

#[inline]
fn parse_tablet_uses(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    if i == 0 {
        return None;
    }
    let rest = &s[i..];
    if rest.eq_ignore_ascii_case(" use remaining") || rest.eq_ignore_ascii_case(" uses remaining") {
        s[..i].parse::<f64>().ok()
    } else {
        None
    }
}

#[inline]
fn scan_digits_end(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_digit() {
        i += 1;
    }
    i
}

#[inline]
fn scan_float_end(bytes: &[u8], from: usize) -> usize {
    let mut i = scan_digits_end(bytes, from);
    if i == from {
        return from;
    }
    if i + 1 < bytes.len() && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
        i = scan_digits_end(bytes, i + 1);
    }
    i
}

#[inline]
fn scan_signed_float_end(bytes: &[u8], from: usize) -> usize {
    let mut i = from;
    if i < bytes.len() && bytes[i] == b'-' {
        i += 1;
    }
    let end = scan_float_end(bytes, i);
    if end == i {
        from
    } else {
        end
    }
}

#[inline]
fn parse_leading_u32(s: &str) -> Option<u32> {
    let end = scan_digits_end(s.as_bytes(), 0);
    if end == 0 {
        return None;
    }
    s[..end].parse().ok()
}

#[inline]
fn parse_leading_f64(s: &str) -> Option<f64> {
    let end = scan_float_end(s.as_bytes(), 0);
    if end == 0 {
        return None;
    }
    s[..end].parse().ok()
}

#[inline]
fn parse_leading_signed_f64(s: &str) -> Option<f64> {
    let bytes = s.as_bytes();
    let mut i = 0;
    if i < bytes.len() && bytes[i] == b'+' {
        i += 1;
    }
    let end = scan_signed_float_end(bytes, i);
    if end == i {
        return None;
    }
    s[i..end].parse().ok()
}

#[inline]
fn parse_tier_in_kind(kind: &str) -> Option<u32> {
    if let Some(p) = kind.find("(Tier: ") {
        let rest = &kind[p + 7..];
        let end = scan_digits_end(rest.as_bytes(), 0);
        if end > 0 && rest.as_bytes().get(end) == Some(&b')') {
            return rest[..end].parse().ok();
        }
    }
    if let Some(p) = kind.find("(Rank: ") {
        let rest = &kind[p + 7..];
        let end = scan_digits_end(rest.as_bytes(), 0);
        if end > 0 && rest.as_bytes().get(end) == Some(&b')') {
            return rest[..end].parse().ok();
        }
    }
    None
}

#[inline]
fn parse_boost(h: &str) -> u32 {
    let Some(before_suf) = h.strip_suffix("% Increased") else {
        return 0;
    };
    let Some(p) = before_suf.rfind("— ") else {
        return 0;
    };
    let num = &before_suf[p + "— ".len()..];
    if !num.is_empty() && num.bytes().all(|b| b.is_ascii_digit()) {
        num.parse().unwrap_or(0)
    } else {
        0
    }
}

fn header_info(h: &str) -> HeaderInfo {
    let kind = h.split(" — ").next().unwrap_or(h);
    let tag = if kind.starts_with("Implicit") {
        "implicit"
    } else if kind.starts_with("Enhancement") || kind.starts_with("Corruption Enhancement") {
        "enchant"
    } else if kind.starts_with("Corrupted") {
        "corrupted"
    } else if kind.starts_with("Crafted") {
        "crafted"
    } else if kind.starts_with("Desecrated") {
        "desecrated"
    } else if kind.starts_with("Fractured") {
        "fractured"
    } else {
        "explicit"
    };
    let tier = parse_tier_in_kind(kind);
    let boost = parse_boost(h);
    let side = if kind.contains("Prefix") {
        Some("prefix")
    } else if kind.contains("Suffix") {
        Some("suffix")
    } else {
        None
    };
    let name = kind.find('"').and_then(|start| {
        let rest = &kind[start + 1..];
        let end = rest.find('"')?;
        if end == 0 {
            None
        } else {
            Some(rest[..end].to_string())
        }
    });
    let corruption = kind.starts_with("Corruption");
    HeaderInfo {
        tag,
        tier,
        boost,
        side,
        name,
        corruption,
        affix_idx: None,
    }
}

/// Exact non-regex equivalent of `RANGE.replace_all(raw, "$1")` where
/// `RANGE = r"([^\s(])\([^()\s]+-[^()\s]+\)"`.
fn strip_value_ranges(raw: &str) -> Cow<'_, str> {
    if !raw.contains('(') {
        return Cow::Borrowed(raw);
    }
    let bytes = raw.as_bytes();
    let n = bytes.len();
    let mut out: Option<String> = None;
    let mut last_copied = 0usize;
    let mut i = 0usize;
    while i < n {
        if bytes[i] == b'(' && i > last_copied {
            let prev_char_start = raw[..i]
                .char_indices()
                .next_back()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            let prev_ch = raw[prev_char_start..i].chars().next().unwrap();
            if !prev_ch.is_whitespace() && prev_ch != '(' {
                let mut j = i + 1;
                let mut ok = true;
                let mut has_split = false;
                while j < n {
                    let b = bytes[j];
                    if b == b')' {
                        break;
                    }
                    if b == b'(' {
                        ok = false;
                        break;
                    }
                    if b < 128 {
                        if (b as char).is_whitespace() {
                            ok = false;
                            break;
                        }
                        if b == b'-' && j > i + 1 {
                            has_split = true;
                        }
                        j += 1;
                    } else {
                        let ch = raw[j..].chars().next().unwrap();
                        if ch.is_whitespace() {
                            ok = false;
                            break;
                        }
                        j += ch.len_utf8();
                    }
                }
                // Check there is a '-' strictly inside `inner` (not only at start/end),
                // matching `[^()\s]+-[^()\s]+` including negative ranges like `-20--5`.
                let valid_dash = if ok && has_split && j < n && bytes[j] == b')' {
                    let inner = &raw[i + 1..j];
                    let first_c = inner.chars().next().map(|c| c.len_utf8()).unwrap_or(0);
                    let last_c = inner.chars().next_back().map(|c| c.len_utf8()).unwrap_or(0);
                    inner.len() > first_c + last_c
                        && inner[first_c..inner.len() - last_c].contains('-')
                } else {
                    false
                };
                if valid_dash {
                    let buf = out.get_or_insert_with(|| String::with_capacity(n));
                    buf.push_str(&raw[last_copied..i]);
                    last_copied = j + 1;
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&raw[last_copied..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(raw),
    }
}

/// Exact non-regex equivalent of `TEXT_PAREN_RANGE.replace_all(s, "$1")` where
/// `TEXT_PAREN_RANGE = r"(\S)\(([^()]*[A-Za-z][^()]*)?\)"`.
fn strip_text_paren_ranges(s: &str) -> Cow<'_, str> {
    if !s.contains('(') {
        return Cow::Borrowed(s);
    }
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut out: Option<String> = None;
    let mut last_copied = 0usize;
    let mut i = 0usize;
    while i < n {
        if bytes[i] == b'(' && i > last_copied {
            let prev_char_start = s[..i]
                .char_indices()
                .next_back()
                .map(|(idx, _)| idx)
                .unwrap_or(0);
            let prev_ch = s[prev_char_start..i].chars().next().unwrap();
            if !prev_ch.is_whitespace() {
                let mut j = i + 1;
                let mut ok = true;
                let mut has_alpha = false;
                while j < n {
                    let b = bytes[j];
                    if b == b')' {
                        break;
                    }
                    if b == b'(' {
                        ok = false;
                        break;
                    }
                    if b.is_ascii_alphabetic() {
                        has_alpha = true;
                    }
                    j += 1;
                }
                if ok && j < n && bytes[j] == b')' && (has_alpha || j == i + 1) {
                    let buf = out.get_or_insert_with(|| String::with_capacity(n));
                    buf.push_str(&s[last_copied..i]);
                    last_copied = j + 1;
                    i = j + 1;
                    continue;
                }
            }
        }
        i += 1;
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&s[last_copied..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(s),
    }
}

/// Exact non-regex equivalent of `TRAILING_TEXT_RANGE.captures(&raw_no_unscal)`.
fn trailing_text_range(raw: &str) -> Option<String> {
    let cleaned: Cow<'_, str> = if raw.contains(" — Unscalable Value") {
        Cow::Owned(raw.replace(" — Unscalable Value", ""))
    } else {
        Cow::Borrowed(raw)
    };
    let s = cleaned.as_ref();
    if !s.ends_with(')') {
        return None;
    }
    let body = &s[..s.len() - 1];
    let open = body.rfind('(')?;
    let inner = &body[open + 1..];
    if inner.contains(')') {
        return None;
    }
    let prev_ch = body[..open].chars().next_back()?;
    if prev_ch.is_whitespace() {
        return None;
    }
    if inner.bytes().any(|b| b.is_ascii_alphabetic()) {
        Some(inner.to_string())
    } else {
        None
    }
}

fn boost_line(line: &str, pct: u32) -> Cow<'_, str> {
    if pct == 0 {
        return Cow::Borrowed(line);
    }
    let k = 1.0 + pct as f64 / 100.0;
    let bytes = line.as_bytes();
    let n = bytes.len();
    let mut out: Option<String> = None;
    let mut last = 0usize;
    let mut i = 0usize;
    while i < n {
        if bytes[i].is_ascii_digit() {
            let end = scan_float_end(bytes, i);
            let num_s = &line[i..end];
            let v = num_s.parse::<f64>().unwrap_or(0.0) * k;
            let buf = out.get_or_insert_with(|| String::with_capacity(n + 8));
            buf.push_str(&line[last..i]);
            if num_s.as_bytes().contains(&b'.') {
                let s = (v * 100.0).floor() / 100.0;
                use std::fmt::Write;
                let _ = write!(buf, "{s}");
            } else {
                use std::fmt::Write;
                let _ = write!(buf, "{}", v.floor() as i64);
            }
            last = end;
            i = end;
        } else {
            i += 1;
        }
    }
    match out {
        Some(mut buf) => {
            buf.push_str(&line[last..]);
            Cow::Owned(buf)
        }
        None => Cow::Borrowed(line),
    }
}

/// Exact non-regex equivalent of `NUM_RANGE_RE` matching
/// `(-?\d+(?:\.\d+)?)\((-?\d+(?:\.\d+)?)-(-?\d+(?:\.\d+)?)\)`.
fn tier_range(raw: &str, pct: u32) -> Option<TierRange> {
    if !raw.contains('(') {
        return None;
    }
    let bytes = raw.as_bytes();
    let n = bytes.len();
    let k = 1.0 + pct as f64 / 100.0;
    let scale = |v: f64| {
        if v.fract() == 0.0 {
            (v * k).floor()
        } else {
            (v * k * 100.0).floor() / 100.0
        }
    };
    let mut lo_sum = 0.0_f64;
    let mut hi_sum = 0.0_f64;
    let mut count = 0usize;
    let mut i = 0usize;
    while i < n {
        if bytes[i] == b'(' && i > 0 {
            let p_end = scan_signed_float_end(bytes, i + 1);
            if p_end > i + 1 && p_end < n && bytes[p_end] == b'-' {
                let hi_start = p_end + 1;
                let hi_end = scan_signed_float_end(bytes, hi_start);
                if hi_end > hi_start && hi_end < n && bytes[hi_end] == b')' {
                    // Verify there is a valid (-?\d+(?:\.\d+)?) ending right at `i`.
                    let mut left = i;
                    if left > 0 && bytes[left - 1].is_ascii_digit() {
                        while left > 0 && bytes[left - 1].is_ascii_digit() {
                            left -= 1;
                        }
                        if left > 1 && bytes[left - 1] == b'.' && bytes[left - 2].is_ascii_digit() {
                            left -= 2;
                            while left > 0 && bytes[left - 1].is_ascii_digit() {
                                left -= 1;
                            }
                        }
                        if let (Ok(lo), Ok(hi)) = (
                            raw[i + 1..p_end].parse::<f64>(),
                            raw[hi_start..hi_end].parse::<f64>(),
                        ) {
                            lo_sum += scale(lo);
                            hi_sum += scale(hi);
                            count += 1;
                            i = hi_end + 1;
                            continue;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    if count == 0 {
        return None;
    }
    let len = count as f64;
    Some(TierRange {
        lo: lo_sum / len,
        hi: hi_sum / len,
    })
}

fn parse_dmg_pairs(val: &str) -> f64 {
    let bytes = val.as_bytes();
    let n = bytes.len();
    let mut sum = 0.0_f64;
    let mut i = 0usize;
    while i < n {
        if bytes[i].is_ascii_digit() {
            let a_end = scan_digits_end(bytes, i);
            if a_end < n && bytes[a_end] == b'-' && a_end + 1 < n && bytes[a_end + 1].is_ascii_digit()
            {
                let b_end = scan_digits_end(bytes, a_end + 1);
                if let (Ok(a), Ok(b)) = (
                    val[i..a_end].parse::<f64>(),
                    val[a_end + 1..b_end].parse::<f64>(),
                ) {
                    sum += (a + b) / 2.0;
                }
                i = b_end;
                continue;
            }
            i = a_end;
        } else {
            i += 1;
        }
    }
    sum
}

fn parse_num(s: &str) -> f64 {
    let mut buf = String::with_capacity(s.len());
    for c in s.chars() {
        if !matches!(c, ',' | ' ' | '\u{a0}') {
            buf.push(c);
        }
    }
    buf.parse().unwrap_or(0.0)
}

fn parse_stack_info(v: &str) -> Option<StackInfo> {
    let is_stack_char = |c: char| c.is_ascii_digit() || matches!(c, ',' | '.' | ' ' | '\u{a0}' | '\t');
    let (a, b) = v.split_once('/')?;
    let a_end = a
        .char_indices()
        .find(|&(_, c)| !is_stack_char(c))
        .map(|(i, _)| i)
        .unwrap_or(a.len());
    let b_end = b
        .char_indices()
        .find(|&(_, c)| !is_stack_char(c))
        .map(|(i, _)| i)
        .unwrap_or(b.len());
    if a_end == 0 || b_end == 0 {
        return None;
    }
    Some(StackInfo {
        size: parse_num(&a[..a_end]),
        max: parse_num(&b[..b_end]),
    })
}

fn parse_quality(l: &str) -> Option<(Option<String>, u32)> {
    let rest = l.strip_prefix("Quality")?;
    let (kind, after_colon) = if let Some(r) = rest.strip_prefix(" (") {
        let close = r.find("): ")?;
        let k = &r[..close];
        if k.contains(')') {
            return None;
        }
        (Some(k.to_string()), &r[close + 3..])
    } else {
        (None, rest.strip_prefix(": ")?)
    };
    let num_s = after_colon.strip_prefix('+').unwrap_or(after_colon);
    let end = scan_digits_end(num_s.as_bytes(), 0);
    if end == 0 || num_s.as_bytes().get(end) != Some(&b'%') {
        return None;
    }
    let val = num_s[..end].parse::<u32>().ok()?;
    Some((kind, val))
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() {
        return true;
    }
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

fn map_prop_key(label: &str) -> Option<&'static str> {
    if label.eq_ignore_ascii_case("Waystone Tier") {
        Some("map_tier")
    } else if contains_ascii_ci(label, "Pack Size") {
        Some("map_packsize")
    } else if label.eq_ignore_ascii_case("Item Rarity") {
        Some("map_iir")
    } else if contains_ascii_ci(label, "Waystone Drop Chance") {
        Some("map_bonus")
    } else if contains_ascii_ci(label, "Revives") {
        Some("map_revives")
    } else if contains_ascii_ci(label, "Magic Monsters")
        || contains_ascii_ci(label, "Monster Effectiveness")
    {
        Some("map_magic_monsters")
    } else if contains_ascii_ci(label, "Rare Monsters")
        || contains_ascii_ci(label, "Monster Rarity")
    {
        Some("map_rare_monsters")
    } else {
        None
    }
}

pub fn parse_item(text: &str) -> Option<ParsedItem> {
    if text.trim().is_empty() {
        return None;
    }

    // Single pass: trim lines, split sections, and track `unidentified` / `advanced`.
    let mut sections: Vec<Vec<&str>> = Vec::with_capacity(8);
    let mut cur: Vec<&str> = Vec::with_capacity(8);
    let mut unidentified = false;
    let mut advanced = false;
    for raw in text.split('\n') {
        let l = raw.trim_end_matches('\r').trim();
        if l.is_empty() {
            continue;
        }
        if l == SEP {
            if !cur.is_empty() {
                sections.push(std::mem::take(&mut cur));
            }
        } else {
            if l == "Unidentified" {
                unidentified = true;
            } else if !advanced && mod_header_inner(l).is_some() {
                advanced = true;
            }
            cur.push(l);
        }
    }
    if !cur.is_empty() {
        sections.push(cur);
    }
    if sections.is_empty() {
        return None;
    }

    let head = &sections[0];
    let first_line = head[0];
    if !first_line.starts_with("Item Class:") {
        return None;
    }
    let item_class = first_line["Item Class:".len()..].trim().to_string();
    let rarity = head
        .iter()
        .find_map(|l| l.strip_prefix("Rarity:").map(|r| r.trim().to_string()))
        .unwrap_or_default();

    let mut item = ParsedItem {
        item_class,
        rarity,
        unidentified,
        advanced,
        ..Default::default()
    };

    let mut name0: Option<&str> = None;
    let mut name1: Option<&str> = None;
    let mut name_last: Option<&str> = None;
    let mut name_count = 0usize;
    for &l in head {
        if !l.starts_with("Item Class:") && !l.starts_with("Rarity:") {
            if name_count == 0 {
                name0 = Some(l);
            } else if name_count == 1 {
                name1 = Some(l);
            }
            name_last = Some(l);
            name_count += 1;
        }
    }
    if (item.rarity == "Rare" || item.rarity == "Unique") && name_count >= 2 {
        item.name = name0.unwrap_or("").to_string();
        item.base_type = name1.unwrap_or("").to_string();
    } else {
        item.name = name0.unwrap_or("").to_string();
        let last = name_last.unwrap_or("");
        item.base_type = last.strip_prefix("Superior ").unwrap_or(last).to_string();
    }

    let mut dmg_phys = 0.0_f64;
    let mut dmg_fire = 0.0_f64;
    let mut dmg_cold = 0.0_f64;
    let mut dmg_light = 0.0_f64;
    let mut dmg_chaos = 0.0_f64;
    let mut dmg_ele = 0.0_f64;
    let mut aps: Option<f64> = None;

    let body_secs = &sections[1..];
    let mut all_props_flags: Vec<bool> = Vec::with_capacity(body_secs.len());

    // Combined pass over sections[1..] for numeric props, flags, requires, sockets, and ItemProp entries.
    for sec in body_secs {
        let is_all_props = sec
            .iter()
            .all(|l| is_property_line(l) && match_tag_suffix(l).is_none());
        all_props_flags.push(is_all_props);

        for &l in sec {
            if let Some((k, v)) = l.split_once(": ") {
                match k {
                    "Armour" => {
                        if let Some(n) = parse_leading_u32(v) {
                            item.props.insert("ar".to_string(), n as f64);
                        }
                    }
                    "Evasion Rating" => {
                        if let Some(n) = parse_leading_u32(v) {
                            item.props.insert("ev".to_string(), n as f64);
                        }
                    }
                    "Energy Shield" => {
                        if let Some(n) = parse_leading_u32(v) {
                            item.props.insert("es".to_string(), n as f64);
                        }
                    }
                    "Spirit" => {
                        if let Some(n) = parse_leading_u32(v) {
                            item.props.insert("spirit".to_string(), n as f64);
                        }
                    }
                    "Runic Ward" => {
                        if let Some(n) = parse_leading_u32(v) {
                            item.props.insert("ward".to_string(), n as f64);
                        }
                    }
                    "Physical Damage" => dmg_phys += parse_dmg_pairs(v),
                    "Fire Damage" => dmg_fire += parse_dmg_pairs(v),
                    "Cold Damage" => dmg_cold += parse_dmg_pairs(v),
                    "Lightning Damage" => dmg_light += parse_dmg_pairs(v),
                    "Chaos Damage" => dmg_chaos += parse_dmg_pairs(v),
                    "Elemental Damage" => dmg_ele += parse_dmg_pairs(v),
                    "Attacks per Second" => {
                        if let Some(a) = parse_leading_f64(v) {
                            aps = Some(a);
                        }
                    }
                    "Critical Hit Chance" => {
                        let end = scan_float_end(v.as_bytes(), 0);
                        if end > 0 && v.as_bytes().get(end) == Some(&b'%') {
                            if let Ok(c) = v[..end].parse::<f64>() {
                                item.props.insert("crit".to_string(), c);
                            }
                        }
                    }
                    "Item Level" => {
                        item.ilvl = parse_leading_u32(v);
                    }
                    "Stack Size" => {
                        if let Some(st) = parse_stack_info(v) {
                            item.stack = Some(st);
                        }
                    }
                    "Requires" => {
                        let req = if v.contains(" (augmented)") || v.contains(" (unmet)") {
                            v.replace(" (augmented)", "").replace(" (unmet)", "")
                        } else {
                            v.to_string()
                        };
                        if let Some(lp) = req.find("Level ") {
                            item.req_level = parse_leading_u32(&req[lp + 6..]);
                        }
                        item.requires = Some(req);
                    }
                    "Sockets" => {
                        item.sockets = v.bytes().filter(|&b| b == b'S').count() as u32;
                    }
                    "Level" if item.rarity == "Gem" => {
                        item.gem_level = parse_leading_u32(v);
                    }
                    _ if k.starts_with("Quality") => {
                        if let Some((kind, q)) = parse_quality(l) {
                            item.quality = Some(q);
                            if kind.is_some() {
                                item.quality_kind = kind;
                            }
                        }
                    }
                    _ if item.item_class == "Waystones" => {
                        if let Some(key) = map_prop_key(k) {
                            if let Some(val) = parse_leading_signed_f64(v) {
                                item.props.insert(key.to_string(), val);
                                item.map_labels
                                    .get_or_insert_with(HashMap::new)
                                    .insert(key.to_string(), k.to_string());
                            }
                        }
                    }
                    _ => {}
                }

                if is_all_props && !is_skip_prop(k) {
                    let aug = v.contains(" (augmented)");
                    let val = if aug {
                        v.replace(" (augmented)", "")
                    } else {
                        v.to_string()
                    };
                    item.properties.push(ItemProp {
                        k: k.to_string(),
                        v: val,
                        aug,
                    });
                }
            } else {
                match l {
                    "Corrupted" => item.corrupted = true,
                    "Twice Corrupted" => {
                        item.corrupted = true;
                        item.twice_corrupted = true;
                    }
                    "Mirrored" => item.mirrored = true,
                    "Sanctified" => item.sanctified = true,
                    "Fractured Item" => item.fractured_item = true,
                    "Desecrated Item" => item.desecrated_item = true,
                    _ => {}
                }
            }
        }
    }

    if let Some(a) = aps {
        let ele = dmg_fire + dmg_cold + dmg_light + dmg_ele;
        let phys = dmg_phys;
        let chaos = dmg_chaos;
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        item.props.insert("pdps".to_string(), r1(phys * a));
        item.props.insert("edps".to_string(), r1(ele * a));
        item.props
            .insert("dps".to_string(), r1((phys + ele + chaos) * a));
        item.props.insert("aps".to_string(), a);
    }

    let is_mod_rarity = matches!(
        item.rarity.as_str(),
        "Normal" | "Magic" | "Rare" | "Unique"
    );

    if is_mod_rarity && !item.unidentified {
        for (si, sec) in body_secs.iter().enumerate() {
            if all_props_flags[si] {
                continue;
            }
            let mut head_info: Option<HeaderInfo> = None;
            for &raw in sec {
                if is_not_mod(raw) || is_paren_line(raw) {
                    continue;
                }
                if let Some(inner) = mod_header_inner(raw) {
                    let mut hi = header_info(inner);
                    if let Some(side) = hi.side {
                        let idx = item.affixes.len();
                        item.affixes.push(Affix {
                            side: side.to_string(),
                            name: hi.name.clone(),
                            tag: hi.tag.to_string(),
                            tier: hi.tier,
                            lines: Vec::new(),
                        });
                        hi.affix_idx = Some(idx);
                    }
                    head_info = Some(hi);
                    continue;
                }
                let no_range = strip_value_ranges(raw);
                let no_unscal: Cow<'_, str> = if no_range.contains(" — Unscalable Value") {
                    Cow::Owned(no_range.replace(" — Unscalable Value", ""))
                } else {
                    no_range
                };
                let stripped = strip_text_paren_ranges(&no_unscal);
                let boost = head_info.as_ref().map(|h| h.boost).unwrap_or(0);
                let l = boost_line(&stripped, boost);
                let t = match_tag_suffix(&l);
                if is_forged_aldur(&l) {
                    item.mod_lines.push(ModLine {
                        text: l.into_owned(),
                        tag: "rune".to_string(),
                        tier: None,
                        range: None,
                        text_range: None,
                    });
                    continue;
                }
                if advanced && head_info.is_none() && t.is_none() {
                    continue;
                }
                let tier = head_info.as_ref().and_then(|h| h.tier);
                let range = tier_range(raw, boost);
                let tr = trailing_text_range(raw);
                let base_tag: &'static str = if let Some(ref hi) = head_info {
                    if hi.tag == "enchant" && !hi.corruption && item.item_class == "Jewels" {
                        "explicit"
                    } else {
                        hi.tag
                    }
                } else {
                    "explicit"
                };
                let (mod_text, mod_tag) = if let Some((head, tag)) = t {
                    (head.to_string(), tag.to_string())
                } else {
                    (l.into_owned(), base_tag.to_string())
                };
                if item.item_class == "Tablet" {
                    if let Some(u) = parse_tablet_uses(&mod_text) {
                        item.props.insert("uses".to_string(), u);
                        continue;
                    }
                }
                if let Some(idx) = head_info.as_ref().and_then(|h| h.affix_idx) {
                    if let Some(aff) = item.affixes.get_mut(idx) {
                        aff.lines.push(mod_text.clone());
                    }
                }
                item.mod_lines.push(ModLine {
                    text: mod_text,
                    tag: mod_tag,
                    tier,
                    range,
                    text_range: tr,
                });
            }
        }
    }

    Some(item)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parses_boots_fixture() {
        let text = fs::read_to_string("../test/fixtures/craft/boots-no-ms.txt").unwrap();
        let it = parse_item(&text).unwrap();
        assert_eq!(it.item_class, "Boots");
        assert_eq!(it.rarity, "Rare");
        assert_eq!(it.ilvl, Some(82));
        assert!(it.advanced);
        assert!(it.props.get("es").copied().unwrap_or(0.0) > 0.0);
        assert!(!it.mod_lines.is_empty());
    }

    #[test]
    fn parses_runic_ward_and_corrupted_grand_spectrum() {
        let item = parse_item(
            "Item Class: Helmets\nRarity: Rare\nTest Helm\nIron Crown\n--------\nRunic Ward: 120\nItem Level: 75\n--------\n+50 to maximum Runic Ward\n",
        )
        .unwrap();
        assert_eq!(item.props.get("ward").copied(), Some(120.0));

        let gs = fs::read_to_string("../test/fixtures/unique-grand-spectrum-corrupted.txt").unwrap();
        let gs_it = parse_item(&gs).unwrap();
        assert!(gs_it.corrupted);
        assert!(gs_it.mod_lines.iter().any(|l| l.tag == "enchant"));
    }

    #[test]
    fn parses_from_nothing_midline_parens() {
        let fn_txt = fs::read_to_string("../test/fixtures/unique-from-nothing.txt").unwrap();
        let it = parse_item(&fn_txt).unwrap();
        assert!(it
            .mod_lines
            .iter()
            .any(|l| l.text.contains("Blackflame Covenant can be Allocated")));
    }

    #[test]
    fn parses_negative_tier_ranges() {
        let r = tier_range("-10(-15--5)% reduced Attribute Requirements", 0).unwrap();
        assert!((r.lo - (-15.0)).abs() < 1e-9);
        assert!((r.hi - (-5.0)).abs() < 1e-9);
    }

    #[test]
    fn rejects_non_item_text() {
        assert!(parse_item("").is_none());
        assert!(parse_item("hello world").is_none());
    }
}

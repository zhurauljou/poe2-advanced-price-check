use once_cell::sync::Lazy;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const SEP: &str = "--------";

static MOD_HEADER: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\{ (.*) \}$").unwrap());
static RANGE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"([^\s(])\([^()\s]+-[^()\s]+\)").unwrap());
static TEXT_PAREN_RANGE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(\S)\(([^()]*[A-Za-z][^()]*)?\)").unwrap());
static TRAILING_TEXT_RANGE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\S\(([^()]*[A-Za-z][^()]*)\)$").unwrap());
static TIER_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\((?:Tier|Rank): (\d+)\)").unwrap());
static BOOST_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"— (\d+)% Increased$").unwrap());
static QUOTED_NAME: Lazy<Regex> = Lazy::new(|| Regex::new(r#""([^"]+)""#).unwrap());
static NUM_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"\d+(?:\.\d+)?").unwrap());
static NUM_RANGE_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(-?\d+(?:\.\d+)?)\((-?\d+(?:\.\d+)?)-(-?\d+(?:\.\d+)?)\)").unwrap()
});
static TAGGED_RE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(.*) \((implicit|enchant|rune|crafted|fractured|desecrated)\)$").unwrap()
});
static PROPERTY_RE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^[A-Za-z][A-Za-z '()]*: ").unwrap());
static PAREN_LINE: Lazy<Regex> = Lazy::new(|| Regex::new(r"^\(.*\)$").unwrap());
static FORGED_ALDUR: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Forged by the \w+ of Aldur$").unwrap());
static TABLET_USES: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)^(\d+) uses? remaining$").unwrap());

static DEFENCE_PROP: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^(Armour|Evasion Rating|Energy Shield|Spirit|Runic Ward): (\d+)").unwrap()
});
static DMG_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^(Physical|Fire|Cold|Lightning|Chaos|Elemental) Damage: (.+)$").unwrap());
static DMG_PAIR: Lazy<Regex> = Lazy::new(|| Regex::new(r"(\d+)-(\d+)").unwrap());
static APS_PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Attacks per Second: ([\d.]+)").unwrap());
static CRIT_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Critical Hit Chance: ([\d.]+)%").unwrap());
static ILVL_PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Item Level: (\d+)").unwrap());
static QUAL_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Quality(?: \(([^)]*)\))?: \+?(\d+)%").unwrap());
static STACK_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Stack Size: ([\d,.\s]+)/([\d,.\s]+)").unwrap());
static GEM_LVL_PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Level: (\d+)").unwrap());
static MAP_NUM_PROP: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^([^:]+): \+?(-?\d+(?:\.\d+)?)%?").unwrap());
static REQ_PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Requires: (.+)$").unwrap());
static REQ_LVL: Lazy<Regex> = Lazy::new(|| Regex::new(r"Level (\d+)").unwrap());
static REQ_TAG: Lazy<Regex> = Lazy::new(|| Regex::new(r" \((augmented|unmet)\)").unwrap());
static SOCKETS_PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^Sockets: (.+)$").unwrap());
static KV_PROP: Lazy<Regex> = Lazy::new(|| Regex::new(r"^([^:]+): (.+)$").unwrap());

static NOT_MODS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    [
        "Corrupted",
        "Twice Corrupted",
        "Mirrored",
        "Unidentified",
        "Fractured Item",
        "Desecrated Item",
        "Sanctified",
    ]
    .into_iter()
    .collect()
});

static SKIP_PROPS: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    ["Item Level", "Requires", "Stack Size", "Sockets", "Note"]
        .into_iter()
        .collect()
});

static MAP_PROPS: Lazy<Vec<(Regex, &'static str)>> = Lazy::new(|| {
    vec![
        (Regex::new(r"(?i)^Waystone Tier$").unwrap(), "map_tier"),
        (Regex::new(r"(?i)Pack Size").unwrap(), "map_packsize"),
        (Regex::new(r"(?i)^Item Rarity$").unwrap(), "map_iir"),
        (Regex::new(r"(?i)Waystone Drop Chance").unwrap(), "map_bonus"),
        (Regex::new(r"(?i)Revives").unwrap(), "map_revives"),
        (
            Regex::new(r"(?i)Magic Monsters|Monster Effectiveness").unwrap(),
            "map_magic_monsters",
        ),
        (
            Regex::new(r"(?i)Rare Monsters|Monster Rarity").unwrap(),
            "map_rare_monsters",
        ),
    ]
});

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
    tag: String,
    tier: Option<u32>,
    boost: u32,
    side: Option<String>,
    name: Option<String>,
    corruption: bool,
    affix_idx: Option<usize>,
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
    }
    .to_string();
    let tier = TIER_RE.captures(kind).and_then(|c| c[1].parse().ok());
    let boost = BOOST_RE
        .captures(h)
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(0);
    let side = if kind.contains("Prefix") {
        Some("prefix".to_string())
    } else if kind.contains("Suffix") {
        Some("suffix".to_string())
    } else {
        None
    };
    let name = QUOTED_NAME.captures(kind).map(|c| c[1].to_string());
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

fn boost_line(line: &str, pct: u32) -> String {
    if pct == 0 {
        return line.to_string();
    }
    let k = 1.0 + pct as f64 / 100.0;
    NUM_RE
        .replace_all(line, |caps: &regex::Captures| {
            let n = &caps[0];
            let v = n.parse::<f64>().unwrap_or(0.0) * k;
            if n.contains('.') {
                let s = (v * 100.0).floor() / 100.0;
                format!("{s}")
            } else {
                format!("{}", v.floor() as i64)
            }
        })
        .into_owned()
}

fn tier_range(raw: &str, pct: u32) -> Option<TierRange> {
    let rs: Vec<(f64, f64)> = NUM_RANGE_RE
        .captures_iter(raw)
        .filter_map(|c| Some((c[2].parse().ok()?, c[3].parse().ok()?)))
        .collect();
    if rs.is_empty() {
        return None;
    }
    let k = 1.0 + pct as f64 / 100.0;
    let scale = |n: f64| {
        if n.fract() == 0.0 {
            (n * k).floor()
        } else {
            (n * k * 100.0).floor() / 100.0
        }
    };
    let len = rs.len() as f64;
    let lo = rs.iter().map(|r| scale(r.0)).sum::<f64>() / len;
    let hi = rs.iter().map(|r| scale(r.1)).sum::<f64>() / len;
    Some(TierRange { lo, hi })
}

fn parse_num(s: &str) -> f64 {
    s.chars()
        .filter(|c| !matches!(c, ',' | ' ' | '\u{a0}'))
        .collect::<String>()
        .parse()
        .unwrap_or(0.0)
}

pub fn parse_item(text: &str) -> Option<ParsedItem> {
    if text.trim().is_empty() {
        return None;
    }
    let lines: Vec<&str> = text
        .split('\n')
        .map(|l| l.trim_end_matches('\r').trim())
        .collect();
    let first_non_empty = lines.iter().copied().find(|l| !l.is_empty())?;
    if !first_non_empty.starts_with("Item Class:") {
        return None;
    }

    let mut sections: Vec<Vec<&str>> = Vec::new();
    let mut cur: Vec<&str> = Vec::new();
    for l in &lines {
        if *l == SEP {
            if !cur.is_empty() {
                sections.push(std::mem::take(&mut cur));
            }
        } else if !l.is_empty() {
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
    let item_class = head[0]["Item Class:".len()..].trim().to_string();
    let rarity = head
        .iter()
        .find(|l| l.starts_with("Rarity:"))
        .map(|l| l["Rarity:".len()..].trim().to_string())
        .unwrap_or_default();

    let mut item = ParsedItem {
        item_class,
        rarity,
        unidentified: lines.iter().any(|l| *l == "Unidentified"),
        ..Default::default()
    };

    let names: Vec<&str> = head
        .iter()
        .copied()
        .filter(|l| !l.starts_with("Item Class:") && !l.starts_with("Rarity:"))
        .collect();
    if (item.rarity == "Rare" || item.rarity == "Unique") && names.len() >= 2 {
        item.name = names[0].to_string();
        item.base_type = names[1].to_string();
    } else {
        item.name = names.first().copied().unwrap_or("").to_string();
        let last = names.last().copied().unwrap_or("");
        item.base_type = last.strip_prefix("Superior ").unwrap_or(last).to_string();
    }

    let mut dmg: HashMap<&str, f64> = HashMap::new();
    let mut aps: Option<f64> = None;
    for sec in &sections[1..] {
        for &l in sec {
            if let Some(m) = DEFENCE_PROP.captures(l) {
                let key = match &m[1] {
                    "Armour" => "ar",
                    "Evasion Rating" => "ev",
                    "Energy Shield" => "es",
                    "Spirit" => "spirit",
                    "Runic Ward" => "ward",
                    _ => continue,
                };
                if let Ok(v) = m[2].parse::<f64>() {
                    item.props.insert(key.to_string(), v);
                }
            } else if let Some(m) = DMG_PROP.captures(l) {
                let sum: f64 = DMG_PAIR
                    .captures_iter(&m[2])
                    .filter_map(|p| {
                        let a: f64 = p[1].parse().ok()?;
                        let b: f64 = p[2].parse().ok()?;
                        Some((a + b) / 2.0)
                    })
                    .sum();
                let k = match &m[1] {
                    "Physical" => "Physical",
                    "Fire" => "Fire",
                    "Cold" => "Cold",
                    "Lightning" => "Lightning",
                    "Chaos" => "Chaos",
                    "Elemental" => "Elemental",
                    _ => continue,
                };
                *dmg.entry(k).or_insert(0.0) += sum;
            } else if let Some(m) = APS_PROP.captures(l) {
                aps = m[1].parse().ok();
            } else if let Some(m) = CRIT_PROP.captures(l) {
                if let Ok(v) = m[1].parse::<f64>() {
                    item.props.insert("crit".to_string(), v);
                }
            } else if let Some(m) = ILVL_PROP.captures(l) {
                item.ilvl = m[1].parse().ok();
            } else if let Some(m) = QUAL_PROP.captures(l) {
                item.quality = m[2].parse().ok();
                if let Some(kind) = m.get(1) {
                    item.quality_kind = Some(kind.as_str().to_string());
                }
            } else if let Some(m) = STACK_PROP.captures(l) {
                item.stack = Some(StackInfo {
                    size: parse_num(&m[1]),
                    max: parse_num(&m[2]),
                });
            } else if item.rarity == "Gem" {
                if let Some(m) = GEM_LVL_PROP.captures(l) {
                    item.gem_level = m[1].parse().ok();
                }
            } else if item.item_class == "Waystones" {
                if let Some(m) = MAP_NUM_PROP.captures(l) {
                    let label = m[1].to_string();
                    if let Some((_, key)) = MAP_PROPS.iter().find(|(re, _)| re.is_match(&label)) {
                        if let Ok(v) = m[2].parse::<f64>() {
                            item.props.insert((*key).to_string(), v);
                            item.map_labels
                                .get_or_insert_with(HashMap::new)
                                .insert((*key).to_string(), label);
                        }
                    }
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

    for sec in &sections[1..] {
        for &l in sec {
            if let Some(m) = REQ_PROP.captures(l) {
                let req = REQ_TAG.replace_all(&m[1], "").into_owned();
                if let Some(lv) = REQ_LVL.captures(&req) {
                    item.req_level = lv[1].parse().ok();
                }
                item.requires = Some(req);
            } else if let Some(m) = SOCKETS_PROP.captures(l) {
                item.sockets = m[1].chars().filter(|c| *c == 'S').count() as u32;
            }
        }
        if !sec
            .iter()
            .all(|l| PROPERTY_RE.is_match(l) && !TAGGED_RE.is_match(l))
        {
            continue;
        }
        for &l in sec {
            if let Some(m) = KV_PROP.captures(l) {
                let k = m[1].to_string();
                if SKIP_PROPS.contains(k.as_str()) {
                    continue;
                }
                let raw_v = &m[2];
                let aug = raw_v.contains(" (augmented)");
                let v = raw_v.replace(" (augmented)", "");
                item.properties.push(ItemProp { k, v, aug });
            }
        }
    }

    if let Some(a) = aps {
        let ele = dmg.get("Fire").copied().unwrap_or(0.0)
            + dmg.get("Cold").copied().unwrap_or(0.0)
            + dmg.get("Lightning").copied().unwrap_or(0.0)
            + dmg.get("Elemental").copied().unwrap_or(0.0);
        let phys = dmg.get("Physical").copied().unwrap_or(0.0);
        let chaos = dmg.get("Chaos").copied().unwrap_or(0.0);
        let r1 = |v: f64| (v * 10.0).round() / 10.0;
        item.props.insert("pdps".to_string(), r1(phys * a));
        item.props.insert("edps".to_string(), r1(ele * a));
        item.props
            .insert("dps".to_string(), r1((phys + ele + chaos) * a));
        item.props.insert("aps".to_string(), a);
    }

    let mod_rarities = ["Normal", "Magic", "Rare", "Unique"];
    let advanced = lines.iter().any(|l| MOD_HEADER.is_match(l));
    item.advanced = advanced;

    if mod_rarities.contains(&item.rarity.as_str()) && !item.unidentified {
        for sec in &sections[1..] {
            let prop_count = sec
                .iter()
                .filter(|l| PROPERTY_RE.is_match(l) && !TAGGED_RE.is_match(l))
                .count();
            if prop_count == sec.len() {
                continue;
            }
            let mut head_info: Option<HeaderInfo> = None;
            for &raw in sec {
                if NOT_MODS.contains(raw) || PAREN_LINE.is_match(raw) {
                    continue;
                }
                if let Some(h) = MOD_HEADER.captures(raw) {
                    let mut hi = header_info(&h[1]);
                    if let Some(ref side) = hi.side {
                        let idx = item.affixes.len();
                        item.affixes.push(Affix {
                            side: side.clone(),
                            name: hi.name.clone(),
                            tag: hi.tag.clone(),
                            tier: hi.tier,
                            lines: Vec::new(),
                        });
                        hi.affix_idx = Some(idx);
                    }
                    head_info = Some(hi);
                    continue;
                }
                let no_range = RANGE.replace_all(raw, "$1");
                let no_unscal = no_range.replace(" — Unscalable Value", "");
                let stripped = TEXT_PAREN_RANGE.replace_all(&no_unscal, "$1");
                let boost = head_info.as_ref().map(|h| h.boost).unwrap_or(0);
                let l = boost_line(&stripped, boost);
                let t = TAGGED_RE.captures(&l);
                if FORGED_ALDUR.is_match(&l) {
                    item.mod_lines.push(ModLine {
                        text: l,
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
                let raw_no_unscal = raw.replace(" — Unscalable Value", "");
                let tr = TRAILING_TEXT_RANGE
                    .captures(&raw_no_unscal)
                    .map(|c| c[1].to_string());
                let tag = if let Some(ref hi) = head_info {
                    if hi.tag == "enchant" && !hi.corruption && item.item_class == "Jewels" {
                        "explicit".to_string()
                    } else {
                        hi.tag.clone()
                    }
                } else {
                    "explicit".to_string()
                };
                let (mod_text, mod_tag) = if let Some(tc) = t {
                    (tc[1].to_string(), tc[2].to_string())
                } else {
                    (l, tag)
                };
                if item.item_class == "Tablet" {
                    if let Some(u) = TABLET_USES.captures(&mod_text) {
                        if let Ok(v) = u[1].parse::<f64>() {
                            item.props.insert("uses".to_string(), v);
                            continue;
                        }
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
    fn rejects_non_item_text() {
        assert!(parse_item("").is_none());
        assert!(parse_item("hello world").is_none());
    }
}

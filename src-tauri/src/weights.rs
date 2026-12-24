use crate::stats::MatchedMod;

pub const ENABLE_FROM: f64 = 1.2;
pub const KEEP_FROM: f64 = 2.0;
const DEMAND_KEY: f64 = 60.0;
const DEMAND_HIGH: f64 = 30.0;
const TIER_FACTOR: [f64; 7] = [1.0, 1.0, 0.85, 0.7, 0.5, 0.35, 0.25];
const UNKNOWN_TIER: f64 = 0.8;
const SHARE_POW: f64 = 1.5;

pub const MARTIAL_WEAPONS: &[&str] = &[
    "One Hand Maces",
    "Two Hand Maces",
    "Quarterstaves",
    "Bows",
    "Crossbows",
    "Spears",
    "Flails",
    "Claws",
    "Daggers",
    "One Hand Swords",
    "Two Hand Swords",
    "One Hand Axes",
    "Two Hand Axes",
    "Talismans",
];

pub const CASTER_WEAPONS: &[&str] = &["Wands", "Staves"];

pub const ARMOUR: &[&str] = &[
    "Body Armours",
    "Helmets",
    "Gloves",
    "Boots",
    "Shields",
    "Tower Shields",
    "Crest Shields",
    "Targes",
    "Bucklers",
    "Foci",
];

#[inline]
fn is_martial_weapon(c: &str) -> bool {
    matches!(
        c,
        "One Hand Maces"
            | "Two Hand Maces"
            | "Quarterstaves"
            | "Bows"
            | "Crossbows"
            | "Spears"
            | "Flails"
            | "Claws"
            | "Daggers"
            | "One Hand Swords"
            | "Two Hand Swords"
            | "One Hand Axes"
            | "Two Hand Axes"
            | "Talismans"
    )
}

#[inline]
fn is_caster_weapon(c: &str) -> bool {
    matches!(c, "Wands" | "Staves")
}

#[inline]
fn is_caster_slot(c: &str) -> bool {
    matches!(c, "Wands" | "Staves" | "Foci")
}

#[inline]
fn is_armour(c: &str) -> bool {
    matches!(
        c,
        "Body Armours"
            | "Helmets"
            | "Gloves"
            | "Boots"
            | "Shields"
            | "Tower Shields"
            | "Crest Shields"
            | "Targes"
            | "Bucklers"
            | "Foci"
    )
}

#[inline]
pub fn is_local_class(item_class: &str) -> bool {
    is_armour(item_class)
        || is_martial_weapon(item_class)
        || is_caster_weapon(item_class)
        || item_class == "Sceptres"
        || item_class == "Traps"
}

#[inline]
pub fn is_aldur_weapon(item_class: &str) -> bool {
    is_martial_weapon(item_class) || is_caster_weapon(item_class)
}

#[inline]
fn is_word_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[inline]
fn contains_word_opt_s(text: &str, word: &str) -> bool {
    let tb = text.as_bytes();
    let wb = word.as_bytes();
    let wlen = wb.len();
    if tb.len() < wlen {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = text[start..].find(word) {
        let pos = start + rel;
        let before_ok = pos == 0 || !is_word_byte(tb[pos - 1]);
        let mut end = pos + wlen;
        if end < tb.len() && tb[end] == b's' {
            end += 1;
        }
        let after_ok = end == tb.len() || !is_word_byte(tb[end]);
        if before_ok && after_ok {
            return true;
        }
        start = pos + wlen;
    }
    false
}

#[inline]
fn contains_exact_word(text: &str, word: &str) -> bool {
    let tb = text.as_bytes();
    let wb = word.as_bytes();
    let wlen = wb.len();
    if tb.len() < wlen {
        return false;
    }
    let mut start = 0;
    while let Some(rel) = text[start..].find(word) {
        let pos = start + rel;
        let before_ok = pos == 0 || !is_word_byte(tb[pos - 1]);
        let end = pos + wlen;
        let after_ok = end == tb.len() || !is_word_byte(tb[end]);
        if before_ok && after_ok {
            return true;
        }
        start = pos + wlen;
    }
    false
}

#[inline]
fn contains_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
}

#[inline]
fn ends_with_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h[h.len() - n.len()..].eq_ignore_ascii_case(n)
}

#[inline]
fn starts_with_ascii_ci(haystack: &str, needle: &str) -> bool {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.len() > h.len() {
        return false;
    }
    h[..n.len()].eq_ignore_ascii_case(n)
}

#[inline]
fn is_any_key(t: &str) -> bool {
    t == "# to Spirit" || (t.starts_with("# to Level of all ") && t.ends_with("Skills"))
}

#[inline]
fn is_any_key_ci(t: &str) -> bool {
    t.eq_ignore_ascii_case("# to Spirit")
        || (starts_with_ascii_ci(t, "# to Level of all ") && ends_with_ascii_ci(t, "Skills"))
}

#[inline]
fn is_crit_key(t: &str) -> bool {
    t.starts_with("#% increased Critical Hit Chance")
        || t.starts_with("#% to Critical Hit Chance")
        || t.starts_with("#% increased Critical Damage Bonus")
        || t.starts_with("#% to Critical Damage Bonus")
}

#[inline]
fn is_spell_key(t: &str) -> bool {
    matches!(
        t,
        "#% increased Spell Damage"
            | "#% more Spell Damage"
            | "#% increased Cast Speed"
            | "#% increased Critical Hit Chance for Spells"
            | "#% increased Elemental Damage"
            | "#% increased Fire Damage"
            | "#% increased Cold Damage"
            | "#% increased Lightning Damage"
            | "#% increased Chaos Damage"
    )
}

#[inline]
fn is_adds_dmg_to_attacks(t: &str) -> bool {
    let Some(mid) = t
        .strip_prefix("Adds # to # ")
        .and_then(|r| r.strip_suffix(" Damage to Attacks"))
    else {
        return false;
    };
    !mid.is_empty() && mid.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn slot_key_matches(item_class: &str, t: &str) -> bool {
    if is_martial_weapon(item_class) {
        return is_crit_key(t);
    }
    if is_caster_slot(item_class) {
        return is_spell_key(t) || is_crit_key(t);
    }
    match item_class {
        "Boots" => t == "#% increased Movement Speed",
        "Rings" => t == "#% increased Rarity of Items found" || is_adds_dmg_to_attacks(t),
        "Amulets" => t == "#% increased Rarity of Items found" || is_crit_key(t),
        "Gloves" => {
            t == "#% increased Attack Speed" || is_adds_dmg_to_attacks(t) || is_crit_key(t)
        }
        "Helmets" => t == "#% increased Rarity of Items found",
        "Quivers" => {
            t == "#% increased Attack Speed"
                || t == "#% increased Projectile Speed"
                || is_crit_key(t)
        }
        "Shields" | "Tower Shields" | "Crest Shields" | "Targes" | "Bucklers" => {
            t.contains("Block chance")
        }
        "Sceptres" => {
            matches!(
                t,
                "Allies in your Presence deal #% increased Damage"
                    | "Allies in your Presence have #% increased Attack Speed"
                    | "Allies in your Presence have #% increased Critical Hit Chance"
                    | "Allies in your Presence have #% increased Critical Damage Bonus"
            ) || t.ends_with("maximum stacks of Puppet Master")
        }
        _ => false,
    }
}

#[inline]
fn is_weak_cs(t: &str) -> bool {
    t.contains("Attribute Requirements")
        || t.contains("Light Radius")
        || t.contains("Stun Threshold")
        || t.contains("Thorns")
        || t.contains("Mana Regeneration Rate")
        || t == "# to Accuracy Rating"
        || t.contains("Flask Charges")
        || t.contains("Charm Charges")
        || t.ends_with("Duration on you")
}

#[inline]
pub fn is_weak(template: &str) -> bool {
    contains_ascii_ci(template, "Attribute Requirements")
        || contains_ascii_ci(template, "Light Radius")
        || contains_ascii_ci(template, "Stun Threshold")
        || contains_ascii_ci(template, "Thorns")
        || contains_ascii_ci(template, "Mana Regeneration Rate")
        || template.eq_ignore_ascii_case("# to Accuracy Rating")
        || contains_ascii_ci(template, "Flask Charges")
        || contains_ascii_ci(template, "Charm Charges")
        || ends_with_ascii_ci(template, "Duration on you")
}

#[inline]
fn is_defence(text: &str) -> bool {
    contains_ascii_ci(text, "increased Energy Shield")
        || contains_ascii_ci(text, "increased Armour")
        || contains_ascii_ci(text, "increased Evasion Rating")
        || contains_ascii_ci(text, "increased Runic Ward")
        || contains_ascii_ci(text, "to maximum Energy Shield")
        || contains_ascii_ci(text, "to maximum Runic Ward")
        || contains_ascii_ci(text, "to Armour")
        || contains_ascii_ci(text, "to Evasion Rating")
}

#[inline]
fn is_attribute(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    for target in [
        "to strength",
        "to dexterity",
        "to intelligence",
        "to all attributes",
    ] {
        let mut start = 0;
        let lb = lower.as_bytes();
        while let Some(rel) = lower[start..].find(target) {
            let end = start + rel + target.len();
            if end == lb.len() || !is_word_byte(lb[end]) {
                return true;
            }
            start = end;
        }
    }
    false
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Niche {
    Minions,
    Totems,
    Companions,
}

impl Niche {
    #[inline]
    pub fn is_match(self, text: &str) -> bool {
        match self {
            Niche::Minions => {
                contains_word_opt_s(text, "Minion")
                    || contains_exact_word(text, "Puppet Master")
                    || contains_word_opt_s(text, "Command Skill")
            }
            Niche::Totems => contains_word_opt_s(text, "Totem"),
            Niche::Companions => contains_word_opt_s(text, "Companion"),
        }
    }
}

const ALL_NICHES: [Niche; 3] = [Niche::Minions, Niche::Totems, Niche::Companions];

pub fn tier_factor(tier: Option<u32>, share: Option<f64>) -> f64 {
    if let Some(s) = share {
        return ((s.powf(SHARE_POW) * 100.0).round() / 100.0).max(0.15);
    }
    match tier {
        None => UNKNOWN_TIER,
        Some(t) => TIER_FACTOR.get(t as usize).copied().unwrap_or(0.15),
    }
}

pub struct ModWeight {
    pub importance: f64,
    pub key: bool,
}

pub fn weight(
    item_class: &str,
    template: Option<&str>,
    tier: Option<u32>,
    demand_pct: Option<f64>,
    share: Option<f64>,
) -> ModWeight {
    let Some(tpl) = template else {
        return ModWeight {
            importance: 0.0,
            key: false,
        };
    };
    let t = tpl.strip_suffix(" (Local)").unwrap_or(tpl);
    let mut key = is_any_key(t) || slot_key_matches(item_class, t);
    let weak = is_weak_cs(t);
    let mut base: f64 = if key {
        3.0
    } else if weak {
        0.5
    } else {
        2.0
    };
    let mut factor = tier_factor(tier, share);
    if let Some(dp) = demand_pct {
        if dp >= DEMAND_KEY {
            key = true;
            base = 3.0;
            factor = factor.max(0.6);
        } else if dp >= DEMAND_HIGH && !weak {
            base = base.max(2.5);
            factor = factor.max(0.5);
        } else if !key {
            base = base.min(1.0);
        }
    }
    ModWeight {
        importance: (base * factor * 100.0).round() / 100.0,
        key,
    }
}

#[allow(dead_code)]
pub fn is_key(item_class: &str, template: &str) -> bool {
    let t = template.strip_suffix(" (Local)").unwrap_or(template);
    if is_any_key_ci(t) {
        return true;
    }
    slot_key_matches(item_class, t)
        || (is_caster_slot(item_class)
            && (t.eq_ignore_ascii_case("#% increased Spell Damage")
                || t.eq_ignore_ascii_case("#% more Spell Damage")))
}

pub fn niche_of(mods: &[MatchedMod]) -> Option<Niche> {
    ALL_NICHES.into_iter().find(|&niche| {
        mods.iter()
            .filter(|m| m.stat_id.is_some() && m.tag != "implicit" && niche.is_match(&m.text))
            .count()
            >= 2
    })
}

#[allow(dead_code)]
pub fn theme_mods(
    mods: &[(Option<&str>, &str, &str, Option<&str>, bool, f64)], // (statId, tag, text, template, option, importance)
    item_class: &str,
    n: usize,
) -> Vec<String> {
    let filtered_for_niche: Vec<&&str> = mods
        .iter()
        .filter(|(sid, tag, _, _, _, _)| {
            sid.is_some() && !["pseudo", "rune", "enchant", "implicit"].contains(tag)
        })
        .map(|(_, _, text, _, _, _)| text)
        .collect();
    let niche = ALL_NICHES.into_iter().find(|&nc| {
        filtered_for_niche
            .iter()
            .filter(|text| nc.is_match(text))
            .count()
            >= 2
    });
    let mut cands: Vec<(i32, f64, &str)> = mods
        .iter()
        .filter(|(sid, tag, text, _, option, _)| {
            sid.is_some()
                && !["pseudo", "implicit", "rune", "enchant"].contains(tag)
                && !*option
                && !is_attribute(text)
                && niche.map_or(true, |nc| nc.is_match(text))
        })
        .map(|(_, _, text, tpl, _, imp)| {
            let r = (if is_key(item_class, tpl.unwrap_or(text)) {
                2
            } else {
                0
            }) + (if is_defence(text) { 1 } else { 0 });
            (r, *imp, *text)
        })
        .collect();
    cands.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal))
    });
    cands
        .into_iter()
        .take(n)
        .map(|(_, _, text)| text.lines().next().unwrap_or(text).to_string())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_1_0_spell_and_shield_keys() {
        assert!(is_key("Wands", "#% more Spell Damage"));
        assert!(is_key("Staves", "#% more Spell Damage"));
        assert!(is_key("Foci", "#% more Spell Damage"));
        assert!(is_key("Tower Shields", "#% increased Block chance"));
        assert!(is_key("Crest Shields", "#% increased Block chance"));
        assert!(is_key("Targes", "#% increased Block chance"));
        assert!(is_local_class("Tower Shields"));
        assert!(is_local_class("One Hand Swords"));
    }

    #[test]
    fn weights_compute_correctly() {
        let w = weight("Boots", Some("#% increased Movement Speed"), Some(1), None, None);
        assert!(w.key);
        assert!((w.importance - 3.0).abs() < 1e-6);
        let weak = weight("Boots", Some("+# to Stun Threshold"), Some(3), Some(33.0), None);
        assert!(!weak.key);
        assert!(weak.importance < ENABLE_FROM);
    }

    #[test]
    fn niche_matching_respects_word_boundaries() {
        assert!(Niche::Minions.is_match("Minions deal 20% increased Damage"));
        assert!(Niche::Minions.is_match("Grants +1 to Level of all Command Skills"));
        assert!(!Niche::Minions.is_match("Dominion of the Wild"));
        assert!(Niche::Totems.is_match("+1 to maximum number of Totems"));
        assert!(!Niche::Totems.is_match("Totemistic power"));
    }
}

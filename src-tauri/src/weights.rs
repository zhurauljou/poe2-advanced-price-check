use crate::stats::MatchedMod;
use once_cell::sync::Lazy;
use regex::Regex;
use std::collections::HashSet;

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

pub fn is_local_class(item_class: &str) -> bool {
    ARMOUR.contains(&item_class)
        || MARTIAL_WEAPONS.contains(&item_class)
        || CASTER_WEAPONS.contains(&item_class)
        || item_class == "Sceptres"
        || item_class == "Traps"
}

pub fn is_aldur_weapon(item_class: &str) -> bool {
    MARTIAL_WEAPONS.contains(&item_class) || CASTER_WEAPONS.contains(&item_class)
}

static WEAPONS_SET: Lazy<HashSet<&'static str>> =
    Lazy::new(|| MARTIAL_WEAPONS.iter().copied().collect());
static CASTER_SET: Lazy<HashSet<&'static str>> = Lazy::new(|| {
    ["Wands", "Staves", "Foci"].into_iter().collect()
});

static ANY_KEY: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(r"^# to Level of all .*Skills$").unwrap(),
        Regex::new(r"^# to Spirit$").unwrap(),
    ]
});

static CRIT: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(r"^#% (increased|to) Critical Hit Chance").unwrap(),
        Regex::new(r"^#% (increased|to) Critical Damage Bonus").unwrap(),
    ]
});

static SPELL: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(r"^#% (increased|more) Spell Damage$").unwrap(),
        Regex::new(r"^#% increased Cast Speed$").unwrap(),
        Regex::new(r"^#% increased Critical Hit Chance for Spells$").unwrap(),
        Regex::new(r"^#% increased (Elemental|Fire|Cold|Lightning|Chaos) Damage$").unwrap(),
    ]
});

static LOCAL_SUFFIX: Lazy<Regex> = Lazy::new(|| Regex::new(r" \(Local\)$").unwrap());
static WEAK: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"Attribute Requirements|Light Radius|Stun Threshold|Thorns|Mana Regeneration Rate|^# to Accuracy Rating$|Flask Charges|Charm Charges|Duration on you$").unwrap()
});

static WEAK_CI: Lazy<Regex> = Lazy::new(|| Regex::new(&format!("(?i){}", WEAK.as_str())).unwrap());

#[allow(dead_code)]
static DEFENCE: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"(?i)(increased (Energy Shield|Armour|Evasion Rating|Runic Ward)|to maximum (Energy Shield|Runic Ward)|to Armour|to Evasion Rating)").unwrap()
});
#[allow(dead_code)]
static ATTRIBUTE: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"(?i)to (Strength|Dexterity|Intelligence|all Attributes)\b").unwrap());

static NICHES: Lazy<Vec<Regex>> = Lazy::new(|| {
    vec![
        Regex::new(r"\bMinions?\b|\bPuppet Master\b|\bCommand Skills?\b").unwrap(),
        Regex::new(r"\bTotems?\b").unwrap(),
        Regex::new(r"\bCompanions?\b").unwrap(),
    ]
});

static SLOT_MS: Lazy<Regex> = Lazy::new(|| Regex::new(r"^#% increased Movement Speed$").unwrap());
static SLOT_RARITY: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^#% increased Rarity of Items found$").unwrap());
static SLOT_ADDS_ATK: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Adds # to # \w+ Damage to Attacks$").unwrap());
static SLOT_AS: Lazy<Regex> = Lazy::new(|| Regex::new(r"^#% increased Attack Speed$").unwrap());
static SLOT_PROJ_SPD: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^#% increased Projectile Speed$").unwrap());
static SLOT_BLOCK: Lazy<Regex> = Lazy::new(|| Regex::new(r"Block chance").unwrap());
static SLOT_ALLY_DMG: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"^Allies in your Presence deal #% increased Damage$").unwrap());
static SLOT_ALLY_STATS: Lazy<Regex> = Lazy::new(|| {
    Regex::new(r"^Allies in your Presence have #% increased (Attack Speed|Critical Hit Chance|Critical Damage Bonus)$").unwrap()
});
static SLOT_PUPPET: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"maximum stacks of Puppet Master$").unwrap());

fn slot_key_matches(item_class: &str, t: &str) -> bool {
    if WEAPONS_SET.contains(item_class) {
        return CRIT.iter().any(|r| r.is_match(t));
    }
    if CASTER_SET.contains(item_class) {
        return SPELL.iter().chain(CRIT.iter()).any(|r| r.is_match(t));
    }
    match item_class {
        "Boots" => SLOT_MS.is_match(t),
        "Rings" => SLOT_RARITY.is_match(t) || SLOT_ADDS_ATK.is_match(t),
        "Amulets" => SLOT_RARITY.is_match(t) || CRIT.iter().any(|r| r.is_match(t)),
        "Gloves" => {
            SLOT_AS.is_match(t) || SLOT_ADDS_ATK.is_match(t) || CRIT.iter().any(|r| r.is_match(t))
        }
        "Helmets" => SLOT_RARITY.is_match(t),
        "Quivers" => {
            SLOT_AS.is_match(t) || SLOT_PROJ_SPD.is_match(t) || CRIT.iter().any(|r| r.is_match(t))
        }
        "Shields" | "Tower Shields" | "Crest Shields" | "Targes" | "Bucklers" => {
            SLOT_BLOCK.is_match(t)
        }
        "Sceptres" => {
            SLOT_ALLY_DMG.is_match(t) || SLOT_ALLY_STATS.is_match(t) || SLOT_PUPPET.is_match(t)
        }
        _ => false,
    }
}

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
    let t = LOCAL_SUFFIX.replace(tpl, "");
    let mut key = ANY_KEY.iter().any(|r| r.is_match(&t)) || slot_key_matches(item_class, &t);
    let mut base: f64 = if key {
        3.0
    } else if WEAK.is_match(&t) {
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
        } else if dp >= DEMAND_HIGH && !WEAK.is_match(&t) {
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
    let t = LOCAL_SUFFIX.replace(template, "");
    if ANY_KEY
        .iter()
        .any(|r| Regex::new(&format!("(?i){}", r.as_str())).unwrap().is_match(&t))
    {
        return true;
    }
    slot_key_matches(item_class, &t)
        || (CASTER_SET.contains(item_class)
            && Regex::new("(?i)^#% (increased|more) spell damage$")
                .unwrap()
                .is_match(&t))
}

#[allow(dead_code)]
pub fn is_weak(template: &str) -> bool {
    WEAK_CI.is_match(template)
}

pub fn niche_of(mods: &[MatchedMod]) -> Option<&'static Regex> {
    NICHES.iter().find(|re| {
        mods.iter()
            .filter(|m| m.stat_id.is_some() && m.tag != "implicit" && re.is_match(&m.text))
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
    let niche = NICHES.iter().find(|re| {
        filtered_for_niche
            .iter()
            .filter(|text| re.is_match(text))
            .count()
            >= 2
    });
    let mut cands: Vec<(i32, f64, &str)> = mods
        .iter()
        .filter(|(sid, tag, text, _, option, _)| {
            sid.is_some()
                && !["pseudo", "implicit", "rune", "enchant"].contains(tag)
                && !*option
                && !ATTRIBUTE.is_match(text)
                && niche.map_or(true, |re| re.is_match(text))
        })
        .map(|(_, _, text, tpl, _, imp)| {
            let r = (if is_key(item_class, tpl.unwrap_or(text)) {
                2
            } else {
                0
            }) + (if DEFENCE.is_match(text) { 1 } else { 0 });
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
}

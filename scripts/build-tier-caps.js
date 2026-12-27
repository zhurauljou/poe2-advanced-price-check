'use strict';
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');

const ROOT = path.resolve(__dirname, '..');
const MODS_GZ = path.join(ROOT, 'test', 'fixtures', 'data', 'repoe-mods.json.gz');
const BASES_GZ = path.join(ROOT, 'test', 'fixtures', 'data', 'repoe-base-items.json.gz');
const OUT = path.join(ROOT, 'src-tauri', 'src', 'tier_caps.json');

const CLASS_MAP = {
  'Body Armour': 'Body Armours',
  Helmet: 'Helmets',
  Gloves: 'Gloves',
  Boots: 'Boots',
  Ring: 'Rings',
  Amulet: 'Amulets',
  Belt: 'Belts',
  Focus: 'Foci',
  Quiver: 'Quivers',
  Warstaff: 'Quarterstaves',
  Staff: 'Staves',
  Wand: 'Wands',
  Sceptre: 'Sceptres',
  Bow: 'Bows',
  Crossbow: 'Crossbows',
  Spear: 'Spears',
  Flail: 'Flails',
  Claw: 'Claws',
  Dagger: 'Daggers',
  Talisman: 'Talismans',
  'One Hand Mace': 'One Hand Maces',
  'Two Hand Mace': 'Two Hand Maces',
  'One Hand Sword': 'One Hand Swords',
  'Two Hand Sword': 'Two Hand Swords',
  'One Hand Axe': 'One Hand Axes',
  'Two Hand Axe': 'Two Hand Axes',
  TowerShield: 'Tower Shields',
  CrestShield: 'Crest Shields',
  Targe: 'Targes',
  Buckler: 'Bucklers',
  TrapTool: 'Traps',
  Jewel: 'Jewels',
};

const SHIELD_CLASSES = new Set(['TowerShield', 'CrestShield', 'Targe', 'Buckler']);
const NO_SPELL = /^no_\w+_spell_mods$/;

function cleanText(text) {
  return String(text || '').replace(/\[(?:[^|\]]*\|)?([^\]]*)\]/g, '$1');
}

function normalizeTemplates(text) {
  return cleanText(text)
    .split('\n')
    .map((l) => l
      .replace(/\(-?[\d.]+--?[\d.]+\)/g, '#')
      .replace(/-?\d+(?:\.\d+)?/g, '#')
      .replace(/\+#/g, '#')
      .trim()
      .toLowerCase())
    .filter(Boolean);
}

function topValue(text) {
  const cleaned = cleanText(text).trim();
  const rangeHis = [...cleaned.matchAll(/\((-?[\d.]+)-(-?[\d.]+)\)/g)].map((r) => +r[2]);
  if (rangeHis.length) {
    const hi = rangeHis.reduce((a, b) => a + b, 0) / rangeHis.length;
    return hi > 0 ? hi : null;
  }
  const nums = [...cleaned.matchAll(/[+-]?\d+(?:\.\d+)?/g)].map((r) => +r[0]).filter((v) => v > 0);
  if (!nums.length) return null;
  const avg = nums.reduce((a, b) => a + b, 0) / nums.length;
  return avg > 0 ? avg : null;
}

function main() {
  const mods = JSON.parse(zlib.gunzipSync(fs.readFileSync(MODS_GZ)).toString('utf8'));
  const bases = JSON.parse(zlib.gunzipSync(fs.readFileSync(BASES_GZ)).toString('utf8'));

  const tagsByClass = new Map();
  const addTags = (cls, tags) => {
    if (!tagsByClass.has(cls)) tagsByClass.set(cls, new Set());
    const set = tagsByClass.get(cls);
    for (const tag of tags) if (!NO_SPELL.test(tag)) set.add(tag);
  };

  for (const b of Object.values(bases)) {
    if (!b || !b.item_class) continue;
    const mapped = CLASS_MAP[b.item_class];
    if (!mapped) continue;
    const tags = b.tags || [];
    addTags(mapped, tags);
    if (SHIELD_CLASSES.has(b.item_class)) addTags('Shields', tags);
  }

  const caps = new Map();
  for (const m of Object.values(mods)) {
    if (!m || (m.domain !== 'item' && m.domain !== 'desecrated')) continue;
    if (m.generation_type !== 'prefix' && m.generation_type !== 'suffix') continue;
    if (m.is_essence_only) continue;
    const lines = normalizeTemplates(m.text);
    if (lines.length !== 1) continue;
    const hi = topValue(m.text);
    if (hi == null) continue;
    const positiveTags = (m.spawn_weights || []).filter((w) => w && w.weight > 0).map((w) => w.tag);
    if (!positiveTags.length) continue;

    for (const [cls, tags] of tagsByClass.entries()) {
      if (!positiveTags.some((t) => tags.has(t))) continue;
      if (!caps.has(cls)) caps.set(cls, new Map());
      const cmap = caps.get(cls);
      const prev = cmap.get(lines[0]) || 0;
      if (hi > prev) cmap.set(lines[0], hi);
    }
  }

  const sorted = {};
  for (const cls of [...caps.keys()].sort()) {
    const cmap = caps.get(cls);
    const entries = {};
    for (const k of [...cmap.keys()].sort()) entries[k] = cmap.get(k);
    sorted[cls] = entries;
  }

  const json = JSON.stringify(sorted);
  fs.writeFileSync(OUT, json, 'utf8');
  console.log(`Wrote ${OUT}: ${caps.size} classes, ${json.length} bytes`);
  console.log('Sample Boots:', {
    life: sorted.Boots && sorted.Boots['# to maximum life'],
    ms: sorted.Boots && sorted.Boots['#% increased movement speed'],
    fireRes: sorted.Boots && sorted.Boots['#% to fire resistance'],
  });
  console.log('Sample Body Armours:', {
    life: sorted['Body Armours'] && sorted['Body Armours']['# to maximum life'],
    spirit: sorted['Body Armours'] && sorted['Body Armours']['# to spirit'],
  });
}

main();

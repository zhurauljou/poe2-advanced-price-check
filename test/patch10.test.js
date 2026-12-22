// Tests for PoE 2 1.0 ("Conquerors of Wraeclast") updates and graceful poe.ninja builds API fallback.
const test = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const path = require('path');
const zlib = require('zlib');
const Module = require('module');

const orig = Module._load;
Module._load = function (r, ...a) { if (r === 'electron') return { net: { fetch }, app: { getPath: () => require('os').tmpdir() } }; return orig.call(this, r, ...a); };

const load = (n) => JSON.parse(zlib.gunzipSync(fs.readFileSync(path.join(__dirname, 'fixtures', 'data', `${n}.gz`))).toString('utf8'));
const cached = async (n) => load(n);

test('ninjaBuilds: handles closed builds API (no snapshotVersions) with BUILDS_CLOSED and buildsPageUrl', async () => {
  const nb = require('../src/main/ninjaBuilds');
  const closedIndex = {
    economyLeagues: [{ name: 'Conquerors of Wraeclast', url: 'conquerorsofwraeclast' }],
    buildLeagues: [{ name: 'Conquerors of Wraeclast', url: 'conquerorsofwraeclast' }],
    oldBuildLeagues: [],
  };
  const mockFetch = async () => Buffer.from(JSON.stringify(closedIndex));
  await assert.rejects(
    () => nb.categoryDemand({ league: 'Conquerors of Wraeclast', itemClass: 'Boots', rarity: 'Rare' }, mockFetch),
    (err) => err && err.code === 'BUILDS_CLOSED',
  );
  assert.equal(nb.isBuildsUnavailable(), true);
  assert.equal(nb.buildsPageUrl('Conquerors of Wraeclast'), 'https://poe.ninja/poe2/builds/conquerorsofwraeclast');
  assert.equal(nb.buildsPageUrl('Conquerors of Wraeclast', { uniqueName: 'Mageblood' }), 'https://poe.ninja/poe2/builds/conquerorsofwraeclast?items=Mageblood');
});

test('craft.advise: falls back to built-in class priorities when demandMods is null', async () => {
  const stats = require('../src/main/stats');
  stats.build(load('stats.json'));
  const craft = require('../src/main/craft');
  const { parseItem } = require('../src/main/parser');
  await craft.load(cached);
  const it = parseItem(fs.readFileSync(path.join(__dirname, 'fixtures', 'craft', 'boots-no-ms.txt'), 'utf8'));
  const r = await craft.advise(it, null, cached);
  assert.equal(r.fallbackDemand, true);
  assert.ok(r.goal && r.goal.plan && r.goal.plan.length > 0, 'craft plan is built without poe.ninja demand');
});

test('1.0 classes, spell damage key weight, and Forgemarks registry', () => {
  const classes = require('../src/shared/item-classes');
  for (const c of ['Tower Shields', 'Crest Shields', 'Targes']) assert.ok(classes.ARMOUR.includes(c), c);
  const weights = require('../src/main/weights');
  assert.equal(weights.isKey('Wands', '#% more Spell Damage'), true);
  assert.equal(weights.isKey('Staves', '#% more Spell Damage'), true);
  assert.equal(weights.isKey('Tower Shields', '#% increased Block chance'), true);
  const methods = require('../src/shared/methods');
  for (const n of ['Bloodvial of Komaki', 'Crimson Iron', 'Sovereign Iron', 'Scarlet Hide', 'Auric Gold', 'Raw Bloodstone', 'Sanguar Resin']) {
    assert.ok(methods.byName(n), `missing in methods.js: ${n}`);
  }
  assert.equal(methods.byName("Medved's Saga").model, 'ignore');
});

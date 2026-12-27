// Search filters: mods, their importance, rolls and bounds.
// The window parts are plain scripts sharing one global scope (index.html loads them in order).

// ---- filters ----

// Mod importance scale for price: 0–3 pips (key for the slot × tier quality). Key mods — in gold.
const IMPACT = ['minor', 'low', 'medium', 'high'];
function meter(m) {
  if (m.importance == null) return '';
  const n = m.importance >= 2.4 ? 3 : m.importance >= 1.6 ? 2 : m.importance >= 0.8 ? 1 : 0;
  const title = `${t('Price impact:')} ${t(IMPACT[n])}${m.key ? ` — ${t('key modifier for this slot')}` : ''}${m.tier ? `, ${t('tier {n}', { n: m.tier })}` : ''}`;
  return `<span class="imp i${n}${m.key ? ' key' : ''}" title="${title}"><i></i><i></i><i></i></span>`;
}

// Mod row — in even columns, like the in-game tooltip: [importance][tier][text · category][min | max]. The whole row is the
// toggle (a hidden checkbox inside the label): an enabled mod in its own colour, a disabled one at half strength.
// Category (desecrated, rune…) goes after the text so tags of different widths don't shift the mod itself.
// Tier range and roll quality: "36–40", a near-max roll gets a gold max mark.
function rollInfo(m) {
  if (!m.range || m.roll == null) return '';
  // A near-max roll of the best tier (T1) — the range itself turns gold (a separate «max» word made the column jump).
  const max = m.tier === 1 && m.roll >= 0.9;
  const title = `${t('Tier range · roll {n}%', { n: Math.round(m.roll * 100) })}${max ? ` · ${t('Near max roll of the top tier — usually worth more')}` : ''}`;
  return `<span class="rng${max ? ' atmax' : ''}" title="${title}">${fmt(m.range.lo)}${m.range.lo < 0 ? t(' to ') : '–'}${fmt(m.range.hi)}</span>`;
}

// Which sums are expanded (reset on a new item).
const openSums = new Set();

function isFrac(v) {
  return v != null && Number.isFinite(v) && Math.abs(v - Math.round(v)) > 1e-6;
}

function sliderBounds(m) {
  if (!m || m.option || !m.statId || (m.value == null && !m.range)) {
    return { lo: 0, hi: 0, step: 1, hasSlider: false, exactInputs: false };
  }
  if (!m.range && m.min != null && m.max != null && m.min === m.max) {
    return { lo: m.min, hi: m.max, step: 1, hasSlider: false, exactInputs: true };
  }
  let lo;
  let hi;
  if (m.range && Number.isFinite(m.range.lo) && Number.isFinite(m.range.hi)) {
    if (m.range.hi <= m.range.lo) {
      return { lo: 0, hi: 0, step: 1, hasSlider: false, exactInputs: false };
    }
    lo = m.range.lo;
    hi = m.range.hi;
  } else if (m.value != null && Number.isFinite(m.value)) {
    if (m.value === 1 && !m.text.includes('%') && !m.text.includes('+')) {
      return { lo: 0, hi: 0, step: 1, hasSlider: false, exactInputs: false };
    }
    if (m.value === 0) {
      lo = 0;
      hi = 10;
    } else if (m.value > 0) {
      lo = Math.floor(m.value * 0.5);
      hi = Math.ceil(m.value * 1.25);
    } else {
      lo = Math.floor(m.value * 1.25);
      hi = Math.ceil(m.value * 0.5);
    }
  } else {
    return { lo: 0, hi: 0, step: 1, hasSlider: false, exactInputs: false };
  }
  for (const v of [m.value, m.min, m.max]) {
    if (v != null && Number.isFinite(v)) {
      if (v < lo) lo = v;
      if (v > hi) hi = v;
    }
  }
  if (hi <= lo) hi = lo + 1;
  const step = isFrac(m.value) || isFrac(m.range && m.range.lo) || isFrac(m.range && m.range.hi) || isFrac(m.min) || isFrac(m.max) ? 0.1 : 1;
  return { lo, hi, step, hasSlider: true, exactInputs: false };
}

function syncSlider(row, m) {
  if (!row || !m) return;
  const sl = row.querySelector('.rslider');
  if (!sl) return;
  const lo = Number(sl.dataset.lo);
  const hi = Number(sl.dataset.hi);
  const span = hi - lo || 1;
  const pct = (v) => `${Math.max(0, Math.min(100, ((v - lo) / span) * 100)).toFixed(2)}%`;
  const curLo = m.min == null ? lo : Number(m.min);
  const curHi = m.max == null ? hi : Number(m.max);
  sl.style.setProperty('--lo', pct(curLo));
  sl.style.setProperty('--hi', pct(curHi));
  if (m.value != null && Number.isFinite(m.value)) {
    sl.style.setProperty('--roll', pct(m.value));
  }
  const tLo = sl.querySelector('.rs-thumb.lo');
  const tHi = sl.querySelector('.rs-thumb.hi');
  if (tLo) tLo.classList.toggle('empty', m.min == null);
  if (tHi) tHi.classList.toggle('empty', m.max == null);
  const inMin = row.querySelector('input[data-k="min"]');
  const inMax = row.querySelector('input[data-k="max"]');
  if (inMin) inMin.classList.toggle('empty', m.min == null);
  if (inMax) inMax.classList.toggle('empty', m.max == null);
}

function updateFilterCount() {
  const el = $('filterCount');
  if (!el || !state || !state.filters) return;
  const modsOn = (state.filters.mods || []).filter((m) => m.statId && m.enabled && !m.inSum).length;
  const exclOn = (state.filters.exclude || []).filter((x) => x.enabled).length;
  const total = modsOn + exclOn;
  el.textContent = window.i18n.getLang() === 'ru' ? `${total} вкл` : `${total} on`;
}

function modRow(m, i) {
  if (!m.statId) {
    return `<div class="mod nomatch" title="${t('This modifier has no trade site filter')}">
      <div class="mod-top"><label><span class="imp"></span><span class="tcol">?</span><span class="txt">${esc(m.text)}</span></label></div></div>`;
  }
  const tier = m.tag === 'pseudo' ? `<span class="tcol sigma" title="${t('Total from all modifiers')}">Σ</span>`
    : `<span class="tcol">${m.tier ? `<span class="tag tier${m.tier <= 2 ? ' top' : ''}">T${m.tier}</span>` : ''}</span>`;
  const demand = m.demand >= 30 ? t('{pct}% of level {lvl}+ builds wearing this item class have this modifier (poe.ninja)', { pct: fmt(m.demand), lvl: demandLevel }) : '';
  const title = m.parts ? m.parts.map((p) => `${p.text}${p.tier ? ` (T${p.tier})` : ''}`).join('\n') : demand;
  const from = title ? ` title="${esc(title)}"` : '';
  const fire = m.demand >= 60 ? `<span class="dem hot" title="${esc(demand)}">🔥</span>` : '';
  const text = m.tag === 'pseudo' ? m.text.replace(/^Σ /, '') : m.text;
  const lock = m.tag === 'fractured' && state.item.rarity !== 'Unique';
  const kind = m.tag !== 'explicit' && m.tag !== 'pseudo'
    ? ` <span class="kind ${esc(m.tag)}${lock ? ` lockable${m.fracturedOnly ? ' on' : ''}" data-lock="1" title="${esc(t(m.fracturedOnly
      ? 'Only items where this modifier is fractured too. Click: any form'
      : 'Searched in any form. Click: only items where this modifier is fractured too (a base sold for further crafting)'))}` : ''}">${lock && m.fracturedOnly ? '🔒 ' : ''}${esc(t(m.tag))}</span>` : '';
  const cut = text.search(/\S+\s*$/);
  const body = kind && cut > 0 ? `${esc(text.slice(0, cut))}<span class="glue">${esc(text.slice(cut))}${kind}</span>` : esc(text) + kind;
  const b = sliderBounds(m);
  const hasRoll = b.hasSlider && m.value != null && Number.isFinite(m.value);
  const rollTick = hasRoll
    ? `<span class="rs-roll" title="${esc(`${t('Tier range · roll {n}%', { n: Math.round((m.roll != null ? m.roll : 0) * 100) })}`)}"></span>`
    : '';
  const rangePills = `<span class="range-in"><input type="number" class="min${m.min == null ? ' empty' : ''}" data-k="min" step="any" placeholder="${fmt(b.lo)}" value="${m.min == null ? '' : m.min}"><span class="dash">–</span><input type="number" class="max${m.max == null ? ' empty' : ''}" data-k="max" step="any" placeholder="${fmt(b.hi)}" title="${esc(t('Upper limit (optional): e.g. exactly +4, so +5 items do not count'))}" value="${m.max == null ? '' : m.max}"></span>`;
  const ctrl = b.hasSlider
    ? `<div class="mod-ctrl">
        <div class="rslider" data-lo="${b.lo}" data-hi="${b.hi}" data-step="${b.step}" data-val="${m.value == null ? '' : m.value}">
          <div class="rs-track"></div>
          <div class="rs-fill"></div>
          ${rollTick}
          <span class="rs-thumb lo${m.min == null ? ' empty' : ''}" data-thumb="min" title="${esc(t('min'))}"></span>
          <span class="rs-thumb hi${m.max == null ? ' empty' : ''}" data-thumb="max" title="${esc(t('Upper limit (optional): e.g. exactly +4, so +5 items do not count'))}"></span>
        </div>
        ${rangePills}
      </div>`
    : '';
  const inlinePills = b.exactInputs ? rangePills : '';
  return `<div class="mod t-${esc(m.tag)}${m.enabled ? '' : ' off'}" data-i="${i}" title="${esc(t(m.enabled ? 'Click to search without this modifier' : 'Click to search with this modifier'))}">
      <div class="mod-top"><label><input type="checkbox" data-k="enabled"${m.enabled ? ' checked' : ''}>${meter(m) || '<span class="imp"></span>'}${tier}
        <span class="txt"${from}>${body}${m.merged ? `<span class="sum-v"> = ${fmt(m.value)}</span>` : ''}${driveChip(i)}</span>
        <span class="m-meta">${fire}${inlinePills}</span></label></div>
      ${ctrl}
    </div>`;
}

// Price currency on trade: any (converted) or only listings in a specific currency.
const CURRENCIES = [['any', 'Any'], ['divine', 'Divine'], ['chaos', 'Chaos'], ['exalted', 'Exalted']];


function renderFilters() {
  const box = $('filters');
  box.hidden = !state.searchable;
  if ($('searchBar')) $('searchBar').hidden = !state.searchable;
  if (!state.searchable) return;
  const f = state.filters;
  // Parts of sums (Σ resistances, Σ life) — under their sum, collapsed under "+ N mods"; an enabled part expands it.
  const rows = [];
  f.mods.forEach((m, i) => {
    if (m.inSum || m.fixed) return;
    rows.push(modRow(m, i));
    if (m.tag !== 'pseudo') return;
    const parts = f.mods.map((p, j) => [p, j]).filter(([p]) => p.inSum === m.statId);
    if (!parts.length) return;
    const open = openSums.has(m.statId) || parts.some(([p]) => p.enabled);
    rows.push(`<div class="sum-toggle" data-sum="${esc(m.statId)}">${open ? '−' : '+'} ${t('{n} mods in this total', { n: parts.length })}</div>`);
    if (open) rows.push(`<div class="sum-parts">${parts.map(([p, j]) => modRow(p, j)).join('')}</div>`);
  });
  // "Without the key mod": almost all builds wear it, but the item lacks it — compare with equally incomplete items.
  (f.exclude || []).forEach((x, j) => rows.push(`<div class="mod excl${x.enabled ? '' : ' off'}" data-x="${j}" title="${esc(t('Listings that have this modifier are excluded — your item lacks it'))}">
      <label><input type="checkbox" data-k="exclude"${x.enabled ? ' checked' : ''}><span class="imp"></span><span class="tcol">≠</span>
        <span class="txt">${esc(t('Without: {mod}', { mod: x.text }))} <span class="dem hot">🔥 ${esc(x.pct != null ? t('{pct}% builds', { pct: fmt(x.pct) }) : t('key slot mod'))}</span></span></label></div>`));
  const fixedMods = f.mods.map((p, j) => [p, j]).filter(([p]) => p.fixed);
  if (fixedMods.length) {
    const open = openSums.has('__fixed__') || fixedMods.some(([p]) => p.enabled);
    rows.push(`<div class="sum-toggle" data-sum="__fixed__" title="${esc(t('Every copy usually has these — click to expand and toggle manually'))}">${open ? '−' : '+'} ${esc(t('{n} fixed modifiers', { n: fixedMods.length }))}</div>`);
    if (open) rows.push(`<div class="sum-parts">${fixedMods.map(([p, j]) => modRow(p, j)).join('')}</div>`);
  } else if (f.hiddenFixed) {
    rows.push(`<div class="muted small center">${esc(t('{n} fixed modifiers hidden — every copy has them', { n: f.hiddenFixed }))}</div>`);
  }
  $('mods').innerHTML = rows.join('');
  $('mods').querySelectorAll('.mod[data-i]').forEach((row) => syncSlider(row, f.mods[+row.dataset.i]));
  updateFilterCount();
  // Defence/DPS, levels and sockets are picked right in the tooltip under the header — here, price currency and "online".
  // Variant mods (Legacy on Mageblood) are searched as "any N of the selected": the threshold can be changed by hand.
  const opts = f.mods.filter((m) => m.enabled && m.option).length;
  const optMinHtml = opts > 1
    ? `<label class="opt opt-match">${t('Match ≥')} <input type="number" data-optmin min="1" max="${opts}" value="${Math.min(opts, f.optionMin || opts)}"> ${t('of {n} checked', { n: opts })}</label>`
    : '';
  $('misc').innerHTML = `${optMinHtml}<div class="misc-row">
    <div class="seg" title="${t('Which currency listings to search')}">${CURRENCIES.map(([id, label]) =>
      `<button data-cur="${id}"${f.priceCurrency === id ? ' class="on"' : ''}>${id === 'any' ? t(label) : label}</button>`).join('')}</div>
    <label class="opt${f.online ? '' : ' off'}"><input type="checkbox" data-o="online"${f.online ? ' checked' : ''}><span title="${t('Instant Buyout or seller online — like the trade site default')}">${t('Buyable now')}</span></label>
  </div>`;
}

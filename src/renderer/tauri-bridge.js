// Tauri 2 IPC shim — exposes window.pc and window.cfg with the exact same API
// as Electron's preload scripts. Safe no-op when running inside Electron.
(() => {
  const T = window.__TAURI__;
  if (!T || !T.core || !T.event) return;

  const invoke = (cmd, args) => T.core.invoke(cmd, args || {});
  const on = (event, cb) => {
    T.event.listen(event, (e) => cb(e.payload)).catch(() => {});
  };

  let currentUiLang = window.__PC_UI_LANG__ || 'en';
  const uiLangListeners = [];
  on('ui-lang', (lang) => {
    if (typeof lang === 'string' && lang) {
      currentUiLang = lang;
      window.__PC_UI_LANG__ = lang;
    }
    for (const cb of uiLangListeners) {
      try { cb(lang); } catch (_) {}
    }
  });

  const uiLang = () => window.__PC_UI_LANG__ || currentUiLang || 'en';
  const onUiLang = (cb) => {
    if (typeof cb === 'function') uiLangListeners.push(cb);
  };

  // Race-free handshake for lazily created main overlay WebView2 window:
  // when events.js registers onItem(), we tell Rust we're ready and immediately
  // render any pending item payload that triggered window creation.
  const itemListeners = [];
  let readySent = false;
  const deliverItem = (payload) => {
    if (!payload) return;
    for (const cb of itemListeners) {
      try { cb(payload); } catch (_) {}
    }
  };
  on('item', deliverItem);

  const onItem = (cb) => {
    if (typeof cb === 'function') itemListeners.push(cb);
    if (!readySent) {
      readySent = true;
      queueMicrotask(() => {
        invoke('overlay_ready').then(deliverItem).catch(() => {});
      });
    }
  };

  // Race-free handshake for lazily created competitor compare WebView2 window.
  const compareListeners = [];
  let compareReadySent = false;
  const deliverCompare = (html) => {
    if (typeof html !== 'string' || !html) return;
    for (const cb of compareListeners) {
      try { cb(html); } catch (_) {}
    }
  };
  on('compare', deliverCompare);

  const onCompare = (cb) => {
    if (typeof cb === 'function') compareListeners.push(cb);
    if (!compareReadySent) {
      compareReadySent = true;
      queueMicrotask(() => {
        invoke('compare_ready').then(deliverCompare).catch(() => {});
      });
    }
  };

  window.pc = {
    uiLang,
    onUiLang,
    onItem,
    onStatus: (cb) => on('status', cb),
    onRefit: (cb) => on('refit', cb),
    onLeague: (cb) => on('league', cb),
    onCompare,

    uniquePrice: (name, base) => invoke('unique_price', { name, base }),
    whisperGame: (text) => invoke('whisper_game', { text }),
    demandLevel: () => invoke('demand_level'),
    setDemandLevel: (l) => invoke('set_demand_level', { level: l }),
    listingUrl: (item, filters, account) => invoke('listing_url', { item, filters, account: account || null }),
    quickPrice: (item, filters) => invoke('quick_price', { item, filters }),
    icons: (keys) => invoke('icons', { keys }),
    search: (item, filters, relax) => invoke('search', { item, filters, relax: relax == null ? null : relax }),
    setLeague: (league) => invoke('set_league', { league }),
    builds: (opts) => invoke('builds', { opts: opts || {} }),
    demand: (opts) => invoke('demand', { opts: opts || {} }),
    craft: () => invoke('craft'),
    copy: (text) => invoke('copy', { text }),
    openUrl: (url) => invoke('open_url', { url }),
    hide: () => invoke('hide'),
    recheck: () => invoke('recheck'),
    limitWait: () => invoke('limit_wait'),
    exchangeOffers: (want, have) => invoke('exchange_offers', { want, have }),
    history: () => invoke('history'),
    historyOpen: (id) => invoke('history_open', { id }),
    historyPrice: (id, est) => invoke('history_price', { id, est }),
    setSearchDefaults: (p) => invoke('set_search_defaults', { patch: p || {} }),
    elementVariants: (item, filters) => invoke('element_variants', { item, filters }),
    pin: (onFlag) => invoke('pin', { on: !!onFlag }),
    focusSelf: () => invoke('focus_overlay'),
    setWide: (onFlag) => invoke('set_wide', { on: !!onFlag }),
    fit: (height, wide) => invoke('fit', { height, wide: !!wide }),
    compareShow: (html, y) => invoke('compare_show', { html, y }),
    compareHide: () => invoke('compare_hide'),
    compareFit: (height) => invoke('compare_fit', { height }),
  };

  window.cfg = {
    uiLang,
    onUiLang,
    onChanged: (cb) => on('settings', cb),
    get: () => invoke('settings_get'),
    set: (patch) => invoke('settings_set', { patch: patch || {} }),
    capture: (onFlag) => invoke('settings_capture', { on: !!onFlag }),
    action: (name) => invoke('settings_action', { name }),
    fit: (h) => invoke('settings_fit', { height: h }),
  };

  window.upd = {
    uiLang,
    onUiLang,
    onStatus: (cb) => on('upd-status', cb),
    ready: () => invoke('upd_ready'),
    check: () => invoke('upd_check'),
    download: () => invoke('upd_download'),
    install: () => invoke('upd_install'),
    close: () => invoke('upd_close'),
    fit: (h) => invoke('upd_fit', { height: h }),
    openUrl: (url) => invoke('open_url', { url }),
  };

  // Native window drag for .topbar (-webkit-app-region: drag is Electron-only).
  document.addEventListener('mousedown', (e) => {
    if (e.button !== 0) return;
    if (!e.target.closest('.topbar')) return;
    if (e.target.closest('button, .close, .ldrop, .hdrop, input, select, a')) return;
    invoke('start_drag').catch(() => {});
  });
})();

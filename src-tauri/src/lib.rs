pub mod api;
mod client_lang;
mod files;
mod history;
mod hotkeys;
mod icons;
pub mod parser;
pub mod pricing;
mod settings;
pub mod stats;
mod updater;
pub mod weights;
mod winapi_win;

use api::ApiClient;
use client_lang::ClientLang;
use files::{cache_dir, is_demo_mode, log_line, set_demo_mode, user_data_dir};
use history::HistoryStore;
use hotkeys::{hotkey_text, reserved_hotkey, valid_hotkey};
use icons::IconCache;
use parser::{parse_item, ParsedItem};
use pricing::{
    element_variants as pricing_element_variants, exchange_offers as pricing_exchange_offers,
    listing_url as pricing_listing_url, prepare, quick_prices as pricing_quick_prices,
    search as pricing_search, SearchFilters, TradeDicts,
};
use serde_json::{json, Value};
use settings::{Settings, WindowPos};
use stats::StatsIndex;
use updater::Updater;
use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{
    CheckMenuItemBuilder, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder,
};
use tauri::tray::{MouseButton, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};
use tokio::sync::{Mutex, RwLock};
use winapi_win::HotkeyHandle;

const OVERLAY_W: f64 = 480.0;
const OVERLAY_WIDE_W: f64 = 960.0;
const COMPARE_W: f64 = 400.0;
const SETTINGS_W: f64 = 460.0;
const UPDATES_W: f64 = 420.0;
const IDLE_UNLOAD_NO_GAME_SECS: u64 = 30;
const IDLE_UNLOAD_IN_GAME_SECS: u64 = 15 * 60;
const IDLE_CHECK_STEP_SECS: u64 = 30;

pub struct AppState {
    pub api: Arc<ApiClient>,
    pub icons: Arc<IconCache>,
    pub updater: Arc<Updater>,
    pub settings: RwLock<Settings>,
    pub history: Mutex<HistoryStore>,
    pub stats: RwLock<StatsIndex>,
    pub dicts: RwLock<TradeDicts>,
    pub client_lang: Mutex<ClientLang>,
    pub leagues: RwLock<Vec<String>>,
    pub active_league: RwLock<String>,
    pub last_text: RwLock<Option<String>>,
    pub last_item: RwLock<Option<ParsedItem>>,
    pub last_hwnd: AtomicIsize,
    pub overlay_hwnd: AtomicIsize,
    pub pinned: AtomicBool,
    pub wide: AtomicBool,
    pub hotkeys: std::sync::Mutex<Option<HotkeyHandle>>,
    pub data_ready: AtomicBool,
    pub copying: AtomicBool,
    pub hide_seq: AtomicU64,
    pub quitting: AtomicBool,
    pub overlay_ready: AtomicBool,
    pub overlay_focused: AtomicBool,
    pub overlay_visible: AtomicBool,
    pub parked_for_alt_tab: AtomicBool,
    pub positioning_until_ms: AtomicI64,
    pub anchor_y: AtomicI32,
    pub interacted: AtomicBool,
    pub compare_hwnd: AtomicIsize,
    pub compare_ready: AtomicBool,
    pub compare_wanted: AtomicBool,
    pub compare_y: AtomicI32,
    pub pending_item: Mutex<Option<Value>>,
    pub pending_compare: Mutex<Option<String>>,
}

impl AppState {
    fn new(settings: Settings) -> Self {
        let wide = settings.wide_window == "on";
        let active_league = settings
            .league
            .clone()
            .unwrap_or_else(|| "Standard".to_string());
        Self {
            api: Arc::new(ApiClient::new()),
            icons: Arc::new(IconCache::new()),
            updater: Arc::new(Updater::new()),
            settings: RwLock::new(settings),
            history: Mutex::new(HistoryStore::load()),
            stats: RwLock::new(StatsIndex::default()),
            dicts: RwLock::new(TradeDicts::default()),
            client_lang: Mutex::new(ClientLang::default()),
            leagues: RwLock::new(Vec::new()),
            active_league: RwLock::new(active_league),
            last_text: RwLock::new(None),
            last_item: RwLock::new(None),
            last_hwnd: AtomicIsize::new(0),
            overlay_hwnd: AtomicIsize::new(0),
            pinned: AtomicBool::new(false),
            wide: AtomicBool::new(wide),
            hotkeys: std::sync::Mutex::new(None),
            data_ready: AtomicBool::new(false),
            copying: AtomicBool::new(false),
            hide_seq: AtomicU64::new(0),
            quitting: AtomicBool::new(false),
            overlay_ready: AtomicBool::new(false),
            overlay_focused: AtomicBool::new(false),
            overlay_visible: AtomicBool::new(false),
            parked_for_alt_tab: AtomicBool::new(false),
            positioning_until_ms: AtomicI64::new(0),
            anchor_y: AtomicI32::new(0),
            interacted: AtomicBool::new(false),
            compare_hwnd: AtomicIsize::new(0),
            compare_ready: AtomicBool::new(false),
            compare_wanted: AtomicBool::new(false),
            compare_y: AtomicI32::new(0),
            pending_item: Mutex::new(None),
            pending_compare: Mutex::new(None),
        }
    }
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn phys_px(logical: f64, ui_scale: f64, dpr: f64) -> i32 {
    (logical * ui_scale * dpr).round() as i32
}

fn place_overlay(win: &WebviewWindow, state: &AppState, x: i32, y: i32, w: i32, h: i32) {
    let target_w = w.max(1) as u32;
    let target_h = h.max(1) as u32;
    let pos_changed = win
        .outer_position()
        .map(|p| p.x != x || p.y != y)
        .unwrap_or(true);
    let size_changed = win
        .inner_size()
        .map(|sz| sz.width != target_w || sz.height != target_h)
        .unwrap_or(true);
    if !pos_changed && !size_changed {
        return;
    }
    state
        .positioning_until_ms
        .store(now_ms() + 250, Ordering::Release);
    if pos_changed {
        let _ = win.set_position(PhysicalPosition::new(x, y));
    }
    if size_changed {
        let _ = win.set_size(PhysicalSize::new(target_w, target_h));
    }
}

fn valid_saved_pos(pos: Option<&WindowPos>, dpr: f64) -> Option<(i32, i32)> {
    let p = pos?;
    let pad_x = (40.0 * dpr).round() as i32;
    let pad_y = (20.0 * dpr).round() as i32;
    let wa = winapi_win::work_area_for_point(p.x + pad_x, p.y + pad_y);
    let inside = p.x + pad_x >= wa.x
        && p.x + pad_x <= wa.x + wa.w
        && p.y >= wa.y
        && p.y < wa.y + wa.h - pad_x;
    if inside {
        Some((p.x, p.y))
    } else {
        None
    }
}

struct CopyGuard(Arc<AppState>);
impl Drop for CopyGuard {
    fn drop(&mut self) {
        self.0.copying.store(false, Ordering::Release);
    }
}

fn league_slug(league: &str) -> String {
    let low = league.trim().to_ascii_lowercase();
    if low == "standard" {
        return "standard".to_string();
    }
    if low == "hardcore" {
        return "hardcore".to_string();
    }
    let words: Vec<&str> = low.split_whitespace().collect();
    if words.len() >= 2 && words[0] == "hc" {
        return format!("{}hc", words[words.len() - 1]);
    }
    words
        .into_iter()
        .find(|w| w.len() > 2 && *w != "of" && *w != "the")
        .unwrap_or("standard")
        .to_string()
}

fn emit_status(app: &AppHandle, text: &str, is_error: bool) {
    let payload = if is_error {
        json!({ "error": text })
    } else {
        json!({ "text": text })
    };
    let _ = app.emit_to("main", "status", payload);
}

fn sync_ui_lang(app: &AppHandle, lang: &str) {
    let js = format!(
        "window.__PC_UI_LANG__ = {};",
        serde_json::to_string(lang).unwrap_or_else(|_| "\"en\"".into())
    );
    for label in ["main", "settings", "compare", "updates"] {
        if let Some(w) = app.get_webview_window(label) {
            let _ = w.eval(&js);
        }
    }
    let _ = app.emit("ui-lang", lang);
}

fn sync_esc(_app: &AppHandle, state: &AppState) {
    let visible = state.overlay_visible.load(Ordering::Acquire);
    let focused = state.overlay_focused.load(Ordering::Relaxed);
    let pinned = state.pinned.load(Ordering::Relaxed);
    let want_esc = visible && !focused && !pinned;
    let hwnd = state.overlay_hwnd.load(Ordering::Relaxed);
    if let Ok(g) = state.hotkeys.lock() {
        if let Some(ref handle) = *g {
            handle.update(
                None,
                None,
                None,
                Some(want_esc),
                (hwnd != 0).then_some(hwnd),
                None,
            );
        }
    }
}

fn ensure_main_window(app: &AppHandle, state: &AppState) -> Result<(WebviewWindow, bool), String> {
    if let Some(w) = app.get_webview_window("main") {
        return Ok((w, false));
    }
    state.overlay_ready.store(false, Ordering::Release);
    state.overlay_focused.store(false, Ordering::Release);
    let (scale, ui_lang, wide) = state
        .settings
        .try_read()
        .map(|s| {
            (
                s.ui_scale.clamp(0.8, 1.5),
                s.ui_lang.clone(),
                state.wide.load(Ordering::Relaxed),
            )
        })
        .unwrap_or((1.0, "en".to_string(), false));
    let init_js = format!(
        "window.__PC_UI_LANG__ = {};",
        serde_json::to_string(&ui_lang).unwrap_or_else(|_| "\"en\"".into())
    );
    let w = WebviewWindowBuilder::new(
        app,
        "main",
        WebviewUrl::App("renderer/index.html".into()),
    )
    .title("PoE 2 Price Checker")
    .inner_size(if wide { OVERLAY_WIDE_W } else { OVERLAY_W }, 320.0)
    .visible(false)
    .decorations(false)
    .resizable(false)
    .skip_taskbar(true)
    .always_on_top(true)
    .focused(false)
    .initialization_script(&init_js)
    .build()
    .map_err(|e| e.to_string())?;
    let _ = w.set_zoom(scale);
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        let h = hwnd.0 as isize;
        state.overlay_hwnd.store(h, Ordering::Relaxed);
        if let Ok(g) = state.hotkeys.lock() {
            if let Some(ref handle) = *g {
                handle.update(None, None, None, None, Some(h), None);
            }
        }
    }
    log_line("lazy WebView2: created main overlay window");
    Ok((w, true))
}

fn show_overlay_inactive(app: &AppHandle, state: &AppState, _near_cursor: bool) {
    let Ok((win, _)) = ensure_main_window(app, state) else {
        return;
    };
    let (scale, saved_pos, wide) = {
        let s = match state.settings.try_read() {
            Ok(g) => g,
            Err(_) => return,
        };
        (
            s.ui_scale.clamp(0.8, 1.5),
            s.window_pos.clone(),
            state.wide.load(Ordering::Relaxed),
        )
    };
    let dpr = win.scale_factor().unwrap_or(1.0);
    let w = phys_px(if wide { OVERLAY_WIDE_W } else { OVERLAY_W }, scale, dpr);
    let h = win
        .inner_size()
        .map(|sz| sz.height as i32)
        .unwrap_or_else(|_| phys_px(320.0, scale, dpr));

    let (x, y, wa) = if let Some((sx, sy)) = valid_saved_pos(saved_pos.as_ref(), dpr) {
        let wa = winapi_win::work_area_for_point(
            sx + (40.0 * dpr).round() as i32,
            sy + (20.0 * dpr).round() as i32,
        );
        (sx, sy, wa)
    } else {
        // Never moved (or reset) — place right of cursor, flipping left if it doesn't fit.
        let (cx, cy) = winapi_win::cursor_pos();
        let wa = winapi_win::work_area_for_point(cx, cy);
        let gap = (24.0 * dpr).round() as i32;
        let mut x = cx + gap;
        if x + w > wa.x + wa.w {
            x = cx - w - gap;
        }
        x = x.max(wa.x + 8).min(wa.x + wa.w - w - 8);
        let y = (cy - (120.0 * dpr).round() as i32).max(wa.y);
        (x, y, wa)
    };

    state.anchor_y.store(y, Ordering::Relaxed);
    let fy = y.min(wa.y + wa.h - h).max(wa.y);

    let was_visible = state.overlay_visible.load(Ordering::Acquire);
    state.interacted.store(false, Ordering::Relaxed);
    state.parked_for_alt_tab.store(false, Ordering::Release);
    state.overlay_visible.store(true, Ordering::Release);
    place_overlay(&win, state, x, fy, w, h);

    if !was_visible {
        let hwnd = state.overlay_hwnd.load(Ordering::Relaxed);
        if hwnd != 0 {
            winapi_win::show_topmost_noactivate(hwnd);
        } else {
            let _ = win.set_always_on_top(true);
            let _ = win.show();
        }
    }
    sync_esc(app, state);
}

fn hide_overlay(app: &AppHandle, state: &Arc<AppState>) {
    hide_overlay_with_focus(app, state, true);
}

fn hide_overlay_with_focus(app: &AppHandle, state: &Arc<AppState>, restore_focus: bool) {
    state.compare_wanted.store(false, Ordering::Release);
    let cmp_h = state.compare_hwnd.load(Ordering::Relaxed);
    if let Some(cmp) = app.get_webview_window("compare") {
        let _ = cmp.hide();
    }
    if cmp_h != 0 {
        winapi_win::hide_hwnd(cmp_h);
    }
    let overlay_h = state.overlay_hwnd.load(Ordering::Relaxed);
    let had_focus = state.overlay_focused.load(Ordering::Relaxed)
        || (overlay_h != 0 && winapi_win::foreground_hwnd() == overlay_h);
    state.overlay_visible.store(false, Ordering::Release);
    state.parked_for_alt_tab.store(false, Ordering::Release);
    state.overlay_focused.store(false, Ordering::Relaxed);
    state.interacted.store(false, Ordering::Relaxed);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.hide();
    }
    if overlay_h != 0 {
        winapi_win::hide_hwnd(overlay_h);
    }
    state.api.new_generation();
    if let Ok(g) = state.hotkeys.lock() {
        if let Some(ref handle) = *g {
            handle.update(None, None, None, Some(false), None, None);
        }
    }
    if restore_focus && had_focus && !is_demo_mode() {
        let last_hwnd = state.last_hwnd.load(Ordering::Relaxed);
        if last_hwnd != 0 {
            winapi_win::focus_window(last_hwnd);
        }
    }
    winapi_win::trim_working_set();

    // Schedule lazy WebView2 unload after idle period (skip in --demo mode).
    if !is_demo_mode() {
        let seq = state.hide_seq.fetch_add(1, Ordering::AcqRel) + 1;
        let app_c = app.clone();
        let st_c = state.clone();
        tauri::async_runtime::spawn(async move {
            let mut elapsed = 0u64;
            let game_running = loop {
                tokio::time::sleep(Duration::from_secs(IDLE_CHECK_STEP_SECS)).await;
                if st_c.hide_seq.load(Ordering::Acquire) != seq
                    || st_c.overlay_visible.load(Ordering::Acquire)
                {
                    return;
                }
                elapsed += IDLE_CHECK_STEP_SECS;
                let running = winapi_win::is_game_running();
                if (!running && elapsed >= IDLE_UNLOAD_NO_GAME_SECS)
                    || elapsed >= IDLE_UNLOAD_IN_GAME_SECS
                {
                    break running;
                }
            };
            if let Some(cmp) = app_c.get_webview_window("compare") {
                let _ = cmp.destroy();
            }
            if let Some(main_win) = app_c.get_webview_window("main") {
                let _ = main_win.destroy();
            }
            st_c.overlay_hwnd.store(0, Ordering::Relaxed);
            st_c.overlay_ready.store(false, Ordering::Release);
            st_c.overlay_focused.store(false, Ordering::Relaxed);
            st_c.overlay_visible.store(false, Ordering::Release);
            st_c.compare_hwnd.store(0, Ordering::Relaxed);
            st_c.compare_ready.store(false, Ordering::Release);
            st_c.compare_wanted.store(false, Ordering::Release);
            if let Ok(g) = st_c.hotkeys.lock() {
                if let Some(ref handle) = *g {
                    handle.update(None, None, None, Some(false), Some(0), Some(0));
                }
            }
            log_line(&format!("idle {elapsed}s (game={game_running}): unloaded WebView2"));
            winapi_win::trim_working_set();
        });
    }
}

async fn refresh_tray_menu(app: &AppHandle, state: &AppState) {
    let (ui_lang, leagues, active) = {
        let s = state.settings.read().await;
        let ls = state.leagues.read().await.clone();
        let a = state.active_league.read().await.clone();
        (s.ui_lang.clone(), ls, a)
    };
    let is_ru = ui_lang == "ru";
    let mut league_sub = SubmenuBuilder::new(app, if is_ru { "Лига" } else { "League" });
    for lg in &leagues {
        let item = CheckMenuItemBuilder::with_id(format!("league:{lg}"), lg)
            .checked(lg == &active)
            .build(app);
        if let Ok(it) = item {
            league_sub = league_sub.item(&it);
        }
    }
    let Ok(league_menu) = league_sub.build() else {
        return;
    };
    let Ok(settings_it) = MenuItemBuilder::with_id(
        "settings",
        if is_ru {
            "Настройки…"
        } else {
            "Settings…"
        },
    )
    .build(app) else {
        return;
    };
    let upd_label = state.updater.tray_label(is_ru).await;
    let Ok(updates_it) = MenuItemBuilder::with_id("updates", upd_label).build(app) else {
        return;
    };
    let Ok(refresh_it) = MenuItemBuilder::with_id(
        "refresh",
        if is_ru {
            "Обновить данные игры"
        } else {
            "Refresh game data"
        },
    )
    .build(app) else {
        return;
    };
    let Ok(sep) = PredefinedMenuItem::separator(app) else {
        return;
    };
    let Ok(quit_it) =
        MenuItemBuilder::with_id("quit", if is_ru { "Выход" } else { "Quit" }).build(app)
    else {
        return;
    };
    if let Ok(menu) = MenuBuilder::new(app)
        .item(&league_menu)
        .item(&settings_it)
        .item(&updates_it)
        .item(&refresh_it)
        .item(&sep)
        .item(&quit_it)
        .build()
    {
        if let Some(tray) = app.tray_by_id("main-tray") {
            let _ = tray.set_menu(Some(menu));
        }
    }
}

async fn load_data(app: &AppHandle, state: &Arc<AppState>, force: bool) -> Result<(), String> {
    if force {
        state.api.clear_cache(None).await;
    }
    let (stats_res, items_res, static_res, leagues_res) = tokio::join!(
        state.api.trade_stats_bytes(),
        state.api.trade_items_bytes(),
        state.api.trade_static_bytes(),
        state.api.trade_leagues_bytes(),
    );
    let stats_bytes = stats_res?;
    let items_bytes = items_res?;
    let static_bytes = static_res?;
    let leagues_bytes = leagues_res.unwrap_or_else(|_| b"[]".to_vec());

    {
        let mut idx = state.stats.write().await;
        idx.build_from_bytes(&stats_bytes);
    }
    {
        let mut dicts = state.dicts.write().await;
        dicts.build_from_bytes(&items_bytes, &static_bytes);
    }

    #[derive(serde::Deserialize)]
    struct LeagueEntry {
        realm: Option<String>,
        id: Option<String>,
    }
    let mut league_names: Vec<String> = serde_json::from_slice::<Vec<LeagueEntry>>(&leagues_bytes)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|l| {
            let realm = l.realm.as_deref().unwrap_or("poe2");
            if realm != "poe2" {
                return None;
            }
            let id = l.id?;
            if id.contains("SSF") || id.contains("Ruthless") {
                return None;
            }
            Some(id)
        })
        .collect();

    if league_names.is_empty() {
        league_names = vec![
            "Conquerors of Wraeclast".to_string(),
            "HC Conquerors of Wraeclast".to_string(),
            "Standard".to_string(),
            "Hardcore".to_string(),
        ];
    }

    let chosen = {
        let mut s = state.settings.write().await;
        let current = s.league.clone();
        let next = match current {
            Some(ref c) if league_names.contains(c) => c.clone(),
            _ => league_names[0].clone(),
        };
        s.league = Some(next.clone());
        s.known_leagues = Some(league_names.clone());
        let _ = s.save();
        next
    };

    *state.leagues.write().await = league_names;
    *state.active_league.write().await = chosen.clone();
    state.data_ready.store(true, Ordering::Release);

    let _ = state.api.load_ninja(&chosen, force).await;
    refresh_tray_menu(app, state).await;
    let _ = app.emit_to("main", "league", &chosen);
    log_line(&format!("data loaded: league={chosen}"));
    Ok(())
}

async fn price_check_text(
    app: &AppHandle,
    state: &Arc<AppState>,
    raw_text: String,
    from_history_id: Option<String>,
    near_cursor: bool,
) {
    // Cancel any pending lazy unload timer right away.
    state.hide_seq.fetch_add(1, Ordering::AcqRel);

    if !state.data_ready.load(Ordering::Acquire) {
        show_overlay_inactive(app, state, near_cursor);
        emit_status(app, "Loading game data…", false);
        if let Err(e) = load_data(app, state, false).await {
            emit_status(app, &format!("Failed to load game data: {e}"), true);
            return;
        }
    }

    let client_lang_setting = state.settings.read().await.client_lang.clone();
    let detected_lang = ClientLang::detect(&raw_text, &client_lang_setting);
    let text = if detected_lang != "en" {
        let cdir = cache_dir();
        {
            let mut cl = state.client_lang.lock().await;
            let _ = cl.ensure_loaded(&detected_lang, &cdir, &state.api.http).await;
        }
        let stats = state.stats.read().await;
        let cl = state.client_lang.lock().await;
        cl.to_english(&raw_text, &detected_lang, &stats)
    } else {
        raw_text.clone()
    };

    let Some(parsed) = parse_item(&text) else {
        log_line("hotkey: clipboard text is not a PoE 2 item");
        return;
    };

    *state.last_text.write().await = Some(raw_text.clone());

    let league = state.active_league.read().await.clone();
    let leagues = state.leagues.read().await.clone();
    let (search_online, search_flex, price_currency, hk) = {
        let s = state.settings.read().await;
        (
            s.search_online,
            s.search_flex,
            s.price_currency.clone(),
            s.hotkey.clone(),
        )
    };

    let (mut prepared, rates) = {
        let ninja_state = state.api.ninja.read().await;
        let stats = state.stats.read().await;
        let dicts = state.dicts.read().await;
        let prep = prepare(
            parsed.clone(),
            &stats,
            &dicts,
            &ninja_state.by_name,
            &ninja_state.rates,
        );
        (prep, ninja_state.rates.clone())
    };
    prepared.filters.online = search_online;
    prepared.filters.flex = search_flex;
    *state.last_item.write().await = Some(prepared.item.clone());

    let (history_id, prev_est) = {
        let mut h = state.history.lock().await;
        let id = match from_history_id {
            Some(hid) => hid,
            None => {
                let id = h.add(
                    prepared.item.name.clone(),
                    prepared.item.base_type.clone(),
                    prepared.item.rarity.clone(),
                    Some(league.clone()),
                    prepared.item.ilvl,
                    prepared.item.quality.unwrap_or(0),
                    raw_text,
                );
                h.flush();
                id
            }
        };
        let prev = h
            .previous(
                &prepared.item.name,
                &prepared.item.base_type,
                &prepared.item.rarity,
                Some(&league),
                prepared.item.ilvl,
                prepared.item.quality.unwrap_or(0),
                &id,
            )
            .map(|(est, at)| json!({ "est": est, "at": at }));
        (id, prev)
    };

    let payload = json!({
        "item": prepared.item,
        "filters": prepared.filters,
        "exchange": prepared.exchange,
        "searchable": prepared.searchable,
        "hiddenFixed": prepared.filters.hidden_fixed,
        "wide": state.wide.load(Ordering::Relaxed),
        "league": league,
        "leagues": leagues,
        "rates": {
            "chaos": rates.chaos,
            "exalted": rates.exalted,
            "mirror": rates.mirror,
        },
        "defaults": {
            "searchOnline": search_online,
            "searchFlex": search_flex,
            "priceCurrency": price_currency,
        },
        "historyId": history_id,
        "previous": prev_est,
        "hotkey": hotkey_text(&hk),
    });

    // Store payload BEFORE creating/showing window so overlay_ready handshake never misses it.
    if state.overlay_ready.load(Ordering::Acquire) {
        show_overlay_inactive(app, state, near_cursor);
        let _ = app.emit_to("main", "item", payload);
    } else {
        *state.pending_item.lock().await = Some(payload);
        show_overlay_inactive(app, state, near_cursor);
    }
}

fn ensure_settings_window(app: &AppHandle, state: &AppState) -> Result<WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("settings") {
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(w);
    }
    let scale = state
        .settings
        .try_read()
        .map(|s| s.ui_scale.clamp(0.8, 1.5))
        .unwrap_or(1.0);
    let ui_lang = state
        .settings
        .try_read()
        .map(|s| s.ui_lang.clone())
        .unwrap_or_else(|_| "en".to_string());
    let init_js = format!(
        "window.__PC_UI_LANG__ = {};",
        serde_json::to_string(&ui_lang).unwrap_or_else(|_| "\"en\"".into())
    );
    let w = WebviewWindowBuilder::new(
        app,
        "settings",
        WebviewUrl::App("renderer/settings.html".into()),
    )
    .title("Settings — PoE 2 Price Checker")
    .inner_size(SETTINGS_W, 560.0)
    .decorations(false)
    .resizable(false)
    .always_on_top(true)
    .center()
    .initialization_script(&init_js)
    .build()
    .map_err(|e| e.to_string())?;
    let _ = w.set_zoom(scale);
    let _ = w.show();
    let _ = w.set_focus();
    Ok(w)
}

fn ensure_compare_window(app: &AppHandle, state: &AppState) -> Result<WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("compare") {
        return Ok(w);
    }
    state.compare_ready.store(false, Ordering::Release);
    let scale = state
        .settings
        .try_read()
        .map(|s| s.ui_scale.clamp(0.8, 1.5))
        .unwrap_or(1.0);
    let w = WebviewWindowBuilder::new(
        app,
        "compare",
        WebviewUrl::App("renderer/compare.html".into()),
    )
    .title("Compare")
    .inner_size(COMPARE_W, 300.0)
    .decorations(false)
    .resizable(false)
    .skip_taskbar(true)
    .always_on_top(true)
    .focused(false)
    .visible(false)
    .build()
    .map_err(|e| e.to_string())?;
    let _ = w.set_zoom(scale);
    #[cfg(windows)]
    if let Ok(hwnd) = w.hwnd() {
        let h = hwnd.0 as isize;
        state.compare_hwnd.store(h, Ordering::Relaxed);
        if let Ok(g) = state.hotkeys.lock() {
            if let Some(ref handle) = *g {
                handle.update(None, None, None, None, None, Some(h));
            }
        }
    }
    Ok(w)
}

fn parse_filters(v: Value) -> Result<SearchFilters, String> {
    serde_json::from_value(v).map_err(|e| format!("invalid filters: {e}"))
}

fn parse_item_val(v: Value, fallback: Option<&ParsedItem>) -> Result<ParsedItem, String> {
    if v.is_null() {
        return fallback
            .cloned()
            .ok_or_else(|| "missing item".to_string());
    }
    serde_json::from_value(v)
        .or_else(|e| fallback.cloned().ok_or_else(|| format!("invalid item: {e}")))
}

#[tauri::command]
async fn overlay_ready(state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    state.overlay_ready.store(true, Ordering::Release);
    Ok(state.pending_item.lock().await.take().unwrap_or(Value::Null))
}

#[tauri::command]
async fn compare_ready(state: State<'_, Arc<AppState>>) -> Result<Option<String>, String> {
    state.compare_ready.store(true, Ordering::Release);
    Ok(state.pending_compare.lock().await.take())
}

#[tauri::command]
async fn unique_price(
    state: State<'_, Arc<AppState>>,
    name: String,
    base: String,
) -> Result<Value, String> {
    let league = state.active_league.read().await.clone();
    let info = state.api.unique_price(&league, &name, &base).await?;
    Ok(serde_json::to_value(info).unwrap_or(Value::Null))
}

#[tauri::command]
async fn whisper_game(state: State<'_, Arc<AppState>>, text: String) -> Result<bool, String> {
    let hwnd = state.last_hwnd.load(Ordering::Relaxed);
    let ok = tokio::task::spawn_blocking(move || winapi_win::whisper_in_game(&text, hwnd))
        .await
        .unwrap_or(false);
    Ok(ok)
}

#[tauri::command]
async fn demand_level(state: State<'_, Arc<AppState>>) -> Result<u32, String> {
    Ok(state.settings.read().await.demand_level)
}

#[tauri::command]
async fn set_demand_level(state: State<'_, Arc<AppState>>, level: u32) -> Result<bool, String> {
    let mut s = state.settings.write().await;
    s.demand_level = level;
    let _ = s.save();
    Ok(true)
}

#[tauri::command]
async fn listing_url(
    state: State<'_, Arc<AppState>>,
    item: Value,
    filters: Value,
    account: Option<String>,
) -> Result<String, String> {
    let league = state.active_league.read().await.clone();
    let fallback = state.last_item.read().await.clone();
    let parsed = parse_item_val(item, fallback.as_ref())?;
    let f = parse_filters(filters)?;
    let stats = state.stats.read().await;
    let gen = state.api.current_generation();
    pricing_listing_url(
        &state.api,
        &stats,
        &league,
        &parsed,
        &f,
        account.as_deref().unwrap_or(""),
        Some(gen),
    )
    .await
}

#[tauri::command]
async fn quick_price(
    state: State<'_, Arc<AppState>>,
    item: Value,
    filters: Value,
) -> Result<Value, String> {
    let league = state.active_league.read().await.clone();
    let league_enc = urlencoding::encode(&league);
    let fallback = state.last_item.read().await.clone();
    let parsed = parse_item_val(item, fallback.as_ref())?;
    let f = parse_filters(filters)?;
    let stats = state.stats.read().await;
    let gen = state.api.current_generation();
    pricing_quick_prices(&state.api, &stats, &league_enc, &parsed, &f, Some(gen)).await
}

#[tauri::command]
async fn icons(
    state: State<'_, Arc<AppState>>,
    keys: Vec<String>,
) -> Result<HashMap<String, Option<String>>, String> {
    let dicts = state.dicts.read().await;
    Ok(state.icons.fetch_many(keys, &state.api, &dicts).await)
}

#[tauri::command]
async fn search(
    state: State<'_, Arc<AppState>>,
    item: Value,
    filters: Value,
    relax: Option<bool>,
) -> Result<Value, String> {
    let league = state.active_league.read().await.clone();
    let fallback = state.last_item.read().await.clone();
    let parsed = parse_item_val(item, fallback.as_ref())?;
    let f = parse_filters(filters)?;
    let stats = state.stats.read().await;
    let dicts = state.dicts.read().await;
    let gen = state.api.current_generation();
    pricing_search(
        &state.api,
        &stats,
        &dicts,
        &league,
        &parsed,
        &f,
        relax.unwrap_or(true),
        Some(gen),
    )
    .await
}

#[tauri::command]
async fn set_league(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    league: String,
) -> Result<bool, String> {
    {
        let mut s = state.settings.write().await;
        s.league = Some(league.clone());
        let _ = s.save();
    }
    *state.active_league.write().await = league.clone();
    let _ = state.api.load_ninja(&league, false).await;
    refresh_tray_menu(&app, &state).await;
    let _ = app.emit_to("main", "league", &league);
    Ok(true)
}

#[tauri::command]
async fn builds(state: State<'_, Arc<AppState>>, _opts: Option<Value>) -> Result<Value, String> {
    let league = state.active_league.read().await.clone();
    let slug = league_slug(&league);
    Ok(json!({
        "unavailable": true,
        "league": league,
        "page": format!("https://poe.ninja/poe2/builds/{slug}"),
    }))
}

#[tauri::command]
async fn demand(state: State<'_, Arc<AppState>>, _opts: Option<Value>) -> Result<Value, String> {
    let league = state.active_league.read().await.clone();
    let slug = league_slug(&league);
    Ok(json!({
        "unavailable": true,
        "league": league,
        "page": format!("https://poe.ninja/poe2/builds/{slug}"),
    }))
}

#[tauri::command]
async fn craft() -> Result<Value, String> {
    Ok(json!({
        "note": "Craft advisor will arrive in Phase 2 of the Rust rewrite."
    }))
}

#[tauri::command]
async fn copy(text: String) -> Result<bool, String> {
    let ok = tokio::task::spawn_blocking(move || winapi_win::write_clipboard_text(&text))
        .await
        .unwrap_or(false);
    Ok(ok)
}

#[tauri::command]
async fn open_url(url: String) -> Result<bool, String> {
    if url.starts_with("https://") || url.starts_with("http://") {
        let _ = open::that(&url);
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
async fn hide(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    hide_overlay(&app, state.inner());
    Ok(true)
}

#[tauri::command]
async fn recheck(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let text = state.last_text.read().await.clone();
    if let Some(t) = text {
        let app_c = app.clone();
        let st_c = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            price_check_text(&app_c, &st_c, t, None, false).await;
        });
    }
    Ok(true)
}

#[tauri::command]
async fn limit_wait(state: State<'_, Arc<AppState>>) -> Result<i64, String> {
    Ok(state.api.limit_wait("search").await)
}

#[tauri::command]
async fn exchange_offers(
    state: State<'_, Arc<AppState>>,
    want: String,
    have: String,
) -> Result<Value, String> {
    let league = state.active_league.read().await.clone();
    let gen = state.api.current_generation();
    pricing_exchange_offers(&state.api, &league, &want, &have, Some(gen)).await
}

#[tauri::command]
async fn history(state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    let h = state.history.lock().await;
    Ok(serde_json::to_value(h.brief()).unwrap_or_else(|_| json!([])))
}

#[tauri::command]
async fn history_open(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<bool, String> {
    let entry = {
        let h = state.history.lock().await;
        h.get(&id).cloned()
    };
    if let Some(e) = entry {
        let app_c = app.clone();
        let st_c = state.inner().clone();
        tauri::async_runtime::spawn(async move {
            price_check_text(&app_c, &st_c, e.text, Some(e.id), false).await;
        });
        return Ok(true);
    }
    Ok(false)
}

#[tauri::command]
async fn history_price(
    state: State<'_, Arc<AppState>>,
    id: String,
    est: f64,
) -> Result<bool, String> {
    let mut h = state.history.lock().await;
    h.set_price(&id, est);
    h.flush();
    Ok(true)
}

#[tauri::command]
async fn set_search_defaults(
    state: State<'_, Arc<AppState>>,
    patch: Value,
) -> Result<bool, String> {
    let mut s = state.settings.write().await;
    if let Some(v) = patch
        .get("online")
        .or_else(|| patch.get("searchOnline"))
        .and_then(|x| x.as_bool())
    {
        s.search_online = v;
    }
    if let Some(v) = patch
        .get("flex")
        .or_else(|| patch.get("searchFlex"))
        .and_then(|x| x.as_bool())
    {
        s.search_flex = v;
    }
    if let Some(v) = patch.get("priceCurrency").and_then(|x| x.as_str()) {
        s.price_currency = v.to_string();
    }
    let _ = s.save();
    Ok(true)
}

#[tauri::command]
async fn element_variants(
    state: State<'_, Arc<AppState>>,
    item: Value,
    filters: Value,
) -> Result<Value, String> {
    let fallback = state.last_item.read().await.clone();
    let parsed = parse_item_val(item, fallback.as_ref())?;
    let f = parse_filters(filters)?;
    let stats = state.stats.read().await;
    let out = pricing_element_variants(&parsed, &f, &stats);
    Ok(serde_json::to_value(out).unwrap_or_else(|_| json!([])))
}

#[tauri::command]
async fn pin(app: AppHandle, state: State<'_, Arc<AppState>>, on: bool) -> Result<bool, String> {
    state.pinned.store(on, Ordering::Relaxed);
    sync_esc(&app, &state);
    Ok(on)
}

#[tauri::command]
async fn focus_overlay(app: AppHandle) -> Result<bool, String> {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.set_focus();
    }
    Ok(true)
}

#[tauri::command]
fn start_drag(window: WebviewWindow) -> Result<bool, String> {
    let _ = window.start_dragging();
    Ok(true)
}

#[tauri::command]
async fn set_wide(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    on: bool,
) -> Result<bool, String> {
    state.wide.store(on, Ordering::Relaxed);
    {
        let mut s = state.settings.write().await;
        s.wide_window = if on { "on" } else { "off" }.to_string();
        let _ = s.save();
    }
    if let Some(w) = app.get_webview_window("main") {
        let scale = state.settings.read().await.ui_scale.clamp(0.8, 1.5);
        let dpr = w.scale_factor().unwrap_or(1.0);
        let h = w
            .inner_size()
            .map(|sz| sz.height as i32)
            .unwrap_or_else(|_| phys_px(360.0, scale, dpr));
        let (x, y) = w.outer_position().map(|p| (p.x, p.y)).unwrap_or((0, 0));
        let nw = phys_px(if on { OVERLAY_WIDE_W } else { OVERLAY_W }, scale, dpr);
        place_overlay(&w, &state, x, y, nw, h);
    }
    Ok(on)
}

#[tauri::command]
async fn fit(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    height: f64,
    wide: bool,
) -> Result<Value, String> {
    let scale = state.settings.read().await.ui_scale.clamp(0.8, 1.5);
    let mut actual_wide = wide;
    let mut capped = false;
    if let Some(w) = app.get_webview_window("main") {
        let dpr = w.scale_factor().unwrap_or(1.0);
        let w_narrow = phys_px(OVERLAY_W, scale, dpr);
        let w_wide = phys_px(OVERLAY_WIDE_W, scale, dpr);
        let (cur_x, cur_y) = w
            .outer_position()
            .map(|p| (p.x, p.y))
            .unwrap_or_else(|_| winapi_win::cursor_pos());
        let wa = winapi_win::work_area_for_point(cur_x + w_narrow / 2, cur_y + 40);
        let margin = (20.0 * dpr).round() as i32;
        let want_h = (height * scale * dpr).ceil() as i32;
        let actual_h = want_h
            .min(wa.h - margin)
            .max(phys_px(120.0, scale, dpr));
        capped = want_h > actual_h;
        actual_wide = wide && w_wide <= wa.w - margin;
        let actual_w = if actual_wide { w_wide } else { w_narrow };
        let anchor_y = state.anchor_y.load(Ordering::Relaxed);
        let y = anchor_y.min(wa.y + wa.h - actual_h).max(wa.y);
        let x = cur_x.min(wa.x + wa.w - actual_w).max(wa.x);
        state.wide.store(actual_wide, Ordering::Relaxed);
        place_overlay(&w, &state, x, y, actual_w, actual_h);
    } else {
        state.wide.store(actual_wide, Ordering::Relaxed);
    }
    Ok(json!({ "capped": capped, "wide": actual_wide }))
}

#[tauri::command]
async fn compare_show(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    html: String,
    y: Option<f64>,
) -> Result<bool, String> {
    if !state.overlay_visible.load(Ordering::Acquire) {
        return Ok(false);
    }
    state.compare_wanted.store(true, Ordering::Release);
    state
        .compare_y
        .store(y.unwrap_or(0.0).round() as i32, Ordering::Relaxed);
    let cmp = ensure_compare_window(&app, &state)?;
    // Never show here — wait until compare.js renders HTML and invokes compare_fit().
    if state.compare_ready.load(Ordering::Acquire) {
        let _ = cmp.emit("compare", html);
    } else {
        *state.pending_compare.lock().await = Some(html);
    }
    Ok(true)
}

#[tauri::command]
async fn compare_hide(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    state.compare_wanted.store(false, Ordering::Release);
    *state.pending_compare.lock().await = None;
    let cmp_h = state.compare_hwnd.load(Ordering::Relaxed);
    if let Some(cmp) = app.get_webview_window("compare") {
        let _ = cmp.hide();
    }
    if cmp_h != 0 {
        winapi_win::hide_hwnd(cmp_h);
    }
    Ok(true)
}

#[tauri::command]
async fn compare_fit(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    height: f64,
) -> Result<bool, String> {
    if !state.overlay_visible.load(Ordering::Acquire)
        || !state.compare_wanted.load(Ordering::Acquire)
    {
        let cmp_h = state.compare_hwnd.load(Ordering::Relaxed);
        if let Some(cmp) = app.get_webview_window("compare") {
            let _ = cmp.hide();
        }
        if cmp_h != 0 {
            winapi_win::hide_hwnd(cmp_h);
        }
        return Ok(false);
    }
    let scale = state.settings.read().await.ui_scale.clamp(0.8, 1.5);
    if let (Some(cmp), Some(main_win)) = (
        app.get_webview_window("compare"),
        app.get_webview_window("main"),
    ) {
        let dpr = main_win.scale_factor().unwrap_or(1.0);
        if let (Ok(mp), Ok(ms)) = (main_win.outer_position(), main_win.outer_size()) {
            let cw = phys_px(COMPARE_W, scale, dpr);
            let wa = winapi_win::work_area_for_point(mp.x, mp.y);
            let gap = (6.0 * dpr).round() as i32;
            let right = mp.x + ms.width as i32 + gap;
            let tx = if right + cw <= wa.x + wa.w {
                right
            } else {
                (mp.x - cw - gap).max(wa.x + 8)
            };
            let ch = phys_px(height, scale, dpr).clamp(80, (wa.h - 10).max(80));
            let cmp_y = state.compare_y.load(Ordering::Relaxed) as f64;
            let raw_ty =
                mp.y + (cmp_y * scale * dpr).round() as i32 - (40.0 * dpr).round() as i32;
            let ty = raw_ty.min(wa.y + wa.h - ch).max(wa.y);
            let target_w = cw.max(1) as u32;
            let target_h = ch.max(1) as u32;
            if cmp
                .outer_position()
                .map(|p| p.x != tx || p.y != ty)
                .unwrap_or(true)
            {
                let _ = cmp.set_position(PhysicalPosition::new(tx, ty));
            }
            if cmp
                .inner_size()
                .map(|sz| sz.width != target_w || sz.height != target_h)
                .unwrap_or(true)
            {
                let _ = cmp.set_size(PhysicalSize::new(target_w, target_h));
            }
            let cmp_h = state.compare_hwnd.load(Ordering::Relaxed);
            if cmp_h != 0 {
                winapi_win::show_topmost_noactivate(cmp_h);
            } else {
                let _ = cmp.show();
            }
        }
    }
    Ok(true)
}

async fn settings_snapshot(state: &AppState) -> Value {
    let s = state.settings.read().await.clone();
    let leagues = state.leagues.read().await.clone();
    let active_league = state.active_league.read().await.clone();
    json!({
        "league": active_league,
        "leagues": leagues,
        "hotkey": s.hotkey,
        "hotkeyLabel": hotkey_text(&s.hotkey),
        "hotkeyGameOnly": s.hotkey_game_only,
        "startWithWindows": s.start_with_windows,
        "packaged": !cfg!(debug_assertions),
        "uiLang": s.ui_lang,
        "clientLang": s.client_lang,
        "uiScale": s.ui_scale,
        "scales": [0.85, 1.0, 1.15, 1.3],
        "wideWindow": s.wide_window,
        "windowPos": s.window_pos,
    })
}

#[tauri::command]
async fn settings_get(state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    Ok(settings_snapshot(&state).await)
}

#[tauri::command]
async fn settings_set(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    patch: Value,
) -> Result<Value, String> {
    let mut ui_lang_changed: Option<String> = None;
    let mut hotkey_changed: Option<String> = None;
    let mut game_only_changed: Option<bool> = None;
    let mut league_changed: Option<String> = None;
    let mut scale_changed: Option<f64> = None;
    let mut wide_changed = false;
    let mut hotkey_err: Option<String> = None;

    {
        let mut s = state.settings.write().await;
        if let Some(hk) = patch.get("hotkey").and_then(|x| x.as_str()) {
            if !valid_hotkey(hk) {
                hotkey_err = Some("Invalid hotkey".to_string());
            } else if reserved_hotkey(hk) {
                hotkey_err = Some("Hotkey is reserved by Windows or PoE".to_string());
            } else {
                let ok = state
                    .hotkeys
                    .lock()
                    .ok()
                    .and_then(|g| g.as_ref().map(|h| h.test_register(hk)))
                    .unwrap_or(true);
                if ok {
                    s.hotkey = hk.to_string();
                    hotkey_changed = Some(hk.to_string());
                } else {
                    hotkey_err = Some("Hotkey is already used by another app".to_string());
                }
            }
        }
        if let Some(go) = patch.get("hotkeyGameOnly").and_then(|x| x.as_bool()) {
            s.hotkey_game_only = go;
            game_only_changed = Some(go);
        }
        if let Some(auto) = patch.get("startWithWindows").and_then(|x| x.as_bool()) {
            s.start_with_windows = auto;
            winapi_win::set_autostart(auto);
        }
        if let Some(lg) = patch.get("league").and_then(|x| x.as_str()) {
            s.league = Some(lg.to_string());
            league_changed = Some(lg.to_string());
        }
        if let Some(ul) = patch.get("uiLang").and_then(|x| x.as_str()) {
            s.ui_lang = ul.to_string();
            ui_lang_changed = Some(ul.to_string());
        }
        if let Some(cl) = patch.get("clientLang").and_then(|x| x.as_str()) {
            s.client_lang = cl.to_string();
        }
        if let Some(sc) = patch.get("uiScale").and_then(|x| x.as_f64()) {
            let clamped = sc.clamp(0.8, 1.5);
            s.ui_scale = clamped;
            scale_changed = Some(clamped);
        }
        if let Some(ww) = patch.get("wideWindow").and_then(|x| x.as_str()) {
            s.wide_window = ww.to_string();
            state.wide.store(ww == "on", Ordering::Relaxed);
            wide_changed = true;
        }
        if let Some(wel) = patch.get("welcomed").and_then(|x| x.as_bool()) {
            s.welcomed = wel;
        }
        let _ = s.save();
    }

    if hotkey_changed.is_some() || game_only_changed.is_some() {
        if let Ok(g) = state.hotkeys.lock() {
            if let Some(ref handle) = *g {
                handle.update(hotkey_changed, game_only_changed, None, None, None, None);
            }
        }
    }
    if let Some(ul) = ui_lang_changed {
        sync_ui_lang(&app, &ul);
        refresh_tray_menu(&app, &state).await;
    }
    if let Some(lg) = league_changed {
        *state.active_league.write().await = lg.clone();
        let _ = state.api.load_ninja(&lg, false).await;
        refresh_tray_menu(&app, &state).await;
        let _ = app.emit_to("main", "league", &lg);
    }
    let need_refit = scale_changed.is_some() || wide_changed;
    if let Some(sc) = scale_changed {
        for label in ["main", "settings", "compare"] {
            if let Some(w) = app.get_webview_window(label) {
                let _ = w.set_zoom(sc);
            }
        }
    }
    if need_refit {
        let _ = app.emit_to(
            "main",
            "refit",
            json!({ "wide": state.wide.load(Ordering::Relaxed) }),
        );
    }

    let snap = settings_snapshot(&state).await;
    let _ = app.emit_to("settings", "settings", &snap);
    Ok(json!({
        "ok": hotkey_err.is_none(),
        "error": hotkey_err,
        "settings": snap,
    }))
}

#[tauri::command]
async fn settings_capture(state: State<'_, Arc<AppState>>, on: bool) -> Result<bool, String> {
    if let Ok(g) = state.hotkeys.lock() {
        if let Some(ref handle) = *g {
            handle.update(None, None, Some(on), None, None, None);
        }
    }
    Ok(on)
}

#[tauri::command]
async fn settings_action(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
) -> Result<Value, String> {
    match name.as_str() {
        "reset-position" => {
            let mut s = state.settings.write().await;
            s.window_pos = None;
            let _ = s.save();
            drop(s);
            return Ok(settings_snapshot(&state).await);
        }
        "refresh-data" => {
            let app_c = app.clone();
            let st_c = state.inner().clone();
            tauri::async_runtime::spawn(async move {
                emit_status(&app_c, "Refreshing game data…", false);
                match load_data(&app_c, &st_c, true).await {
                    Ok(()) => emit_status(&app_c, "Game data refreshed", false),
                    Err(e) => emit_status(&app_c, &format!("Refresh failed: {e}"), true),
                }
            });
        }
        "open-logs" => {
            let dir = user_data_dir();
            let _ = fs::create_dir_all(&dir);
            let _ = open::that(dir);
        }
        "close" => {
            if let Some(w) = app.get_webview_window("settings") {
                let _ = w.hide();
                tauri::async_runtime::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(30)).await;
                    let _ = w.destroy();
                    winapi_win::trim_working_set();
                });
            }
        }
        _ => {}
    }
    Ok(json!(true))
}

#[tauri::command]
async fn settings_fit(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    height: f64,
) -> Result<bool, String> {
    let scale = state.settings.read().await.ui_scale.clamp(0.8, 1.5);
    if let Some(w) = app.get_webview_window("settings") {
        let dpr = w.scale_factor().unwrap_or(1.0);
        let nw = phys_px(SETTINGS_W, scale, dpr).max(1) as u32;
        let nh = phys_px(height, scale, dpr).clamp(240, phys_px(880.0, scale, dpr)) as u32;
        let _ = w.set_size(PhysicalSize::new(nw, nh));
    }
    Ok(true)
}

fn ensure_updates_window(app: &AppHandle, state: &AppState) -> Result<WebviewWindow, String> {
    if let Some(w) = app.get_webview_window("updates") {
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(w);
    }
    let scale = state
        .settings
        .try_read()
        .map(|s| s.ui_scale.clamp(0.8, 1.5))
        .unwrap_or(1.0);
    let ui_lang = state
        .settings
        .try_read()
        .map(|s| s.ui_lang.clone())
        .unwrap_or_else(|_| "en".to_string());
    let init_js = format!(
        "window.__PC_UI_LANG__ = {};",
        serde_json::to_string(&ui_lang).unwrap_or_else(|_| "\"en\"".into())
    );
    let w = WebviewWindowBuilder::new(
        app,
        "updates",
        WebviewUrl::App("renderer/updates.html".into()),
    )
    .title("Updates — PoE 2 Price Checker")
    .inner_size(UPDATES_W, 240.0)
    .decorations(false)
    .resizable(false)
    .always_on_top(true)
    .center()
    .initialization_script(&init_js)
    .build()
    .map_err(|e| e.to_string())?;
    let _ = w.set_zoom(scale);
    let _ = w.show();
    let _ = w.set_focus();
    Ok(w)
}

#[tauri::command]
async fn upd_ready(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    let st = state.updater.status().await;
    let _ = app.emit_to("updates", "upd-status", &st);
    Ok(true)
}

#[tauri::command]
async fn upd_check(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    let st = state.updater.check(&app).await;
    refresh_tray_menu(&app, &state).await;
    Ok(serde_json::to_value(st).unwrap_or(Value::Null))
}

#[tauri::command]
async fn upd_download(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<Value, String> {
    let st = state.updater.download(&app).await;
    refresh_tray_menu(&app, &state).await;
    Ok(serde_json::to_value(st).unwrap_or(Value::Null))
}

#[tauri::command]
async fn upd_install(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<bool, String> {
    state.quitting.store(true, Ordering::Release);
    let q = Arc::new(AtomicBool::new(true));
    match state.updater.install(&app, &q).await {
        Ok(ok) => Ok(ok),
        Err(e) => {
            state.quitting.store(false, Ordering::Release);
            Err(e)
        }
    }
}

#[tauri::command]
async fn upd_close(app: AppHandle) -> Result<bool, String> {
    if let Some(w) = app.get_webview_window("updates") {
        let _ = w.hide();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(Duration::from_millis(30)).await;
            let _ = w.destroy();
            winapi_win::trim_working_set();
        });
    }
    Ok(true)
}

#[tauri::command]
async fn upd_fit(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    height: f64,
) -> Result<bool, String> {
    let scale = state.settings.read().await.ui_scale.clamp(0.8, 1.5);
    if let Some(w) = app.get_webview_window("updates") {
        let dpr = w.scale_factor().unwrap_or(1.0);
        let nw = phys_px(UPDATES_W, scale, dpr).max(1) as u32;
        let nh = phys_px(height, scale, dpr).clamp(140, phys_px(600.0, scale, dpr)) as u32;
        let _ = w.set_size(PhysicalSize::new(nw, nh));
    }
    Ok(true)
}

fn find_demo_arg() -> Option<PathBuf> {
    for arg in std::env::args().skip(1) {
        if let Some(rest) = arg.strip_prefix("--demo=") {
            return Some(PathBuf::from(rest));
        }
    }
    None
}

pub fn run() {
    let demo_path = find_demo_arg();
    if demo_path.is_some() {
        set_demo_mode(true);
    }

    let settings = Settings::load();
    let initial_hotkey = settings.hotkey.clone();
    let initial_game_only = settings.hotkey_game_only;
    let state = Arc::new(AppState::new(settings));

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            let st = app.state::<Arc<AppState>>();
            let _ = ensure_settings_window(app, &st);
        }))
        .manage(state.clone())
        .invoke_handler(tauri::generate_handler![
            overlay_ready,
            unique_price,
            whisper_game,
            demand_level,
            set_demand_level,
            listing_url,
            quick_price,
            icons,
            search,
            set_league,
            builds,
            demand,
            craft,
            copy,
            open_url,
            hide,
            recheck,
            limit_wait,
            exchange_offers,
            history,
            history_open,
            history_price,
            set_search_defaults,
            element_variants,
            pin,
            focus_overlay,
            set_wide,
            fit,
            start_drag,
            compare_ready,
            compare_show,
            compare_hide,
            compare_fit,
            settings_get,
            settings_set,
            settings_capture,
            settings_action,
            settings_fit,
            upd_ready,
            upd_check,
            upd_download,
            upd_install,
            upd_close,
            upd_fit,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            log_line(concat!("app starting (Tauri 2 + Lazy WebView2 v", env!("CARGO_PKG_VERSION"), ")"));

            // Build system tray icon & menu (zero WebView2 spawned at startup!).
            let tray_icon = app.default_window_icon().cloned();
            let mut tray_builder = TrayIconBuilder::with_id("main-tray")
                .tooltip("PoE 2 Price Checker")
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    } = event
                    {
                        let app = tray.app_handle();
                        let st = app.state::<Arc<AppState>>();
                        let _ = ensure_settings_window(app, &st);
                    }
                })
                .on_menu_event(|app, event| {
                    let id = event.id().as_ref().to_string();
                    let st = app.state::<Arc<AppState>>().inner().clone();
                    if id == "quit" {
                        st.quitting.store(true, Ordering::Release);
                        app.exit(0);
                    } else if id == "settings" {
                        let _ = ensure_settings_window(app, &st);
                    } else if id == "updates" {
                        let _ = ensure_updates_window(app, &st);
                        let app_c = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let cur = st.updater.status().await;
                            if cur.state == "idle" || cur.state == "error" {
                                let _ = st.updater.check(&app_c).await;
                                refresh_tray_menu(&app_c, &st).await;
                            }
                        });
                    } else if id == "refresh" {
                        let app_c = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let _ = load_data(&app_c, &st, true).await;
                        });
                    } else if let Some(lg) = id.strip_prefix("league:") {
                        let lg = lg.to_string();
                        let app_c = app.clone();
                        tauri::async_runtime::spawn(async move {
                            let mut s = st.settings.write().await;
                            s.league = Some(lg.clone());
                            let _ = s.save();
                            drop(s);
                            *st.active_league.write().await = lg.clone();
                            let _ = st.api.load_ninja(&lg, false).await;
                            refresh_tray_menu(&app_c, &st).await;
                            let _ = app_c.emit_to("main", "league", &lg);
                        });
                    }
                });
            if let Some(icon) = tray_icon {
                tray_builder = tray_builder.icon(icon);
            }
            let _ = tray_builder.build(app);

            // Start native Win32 hotkey + WinEventHook thread.
            let app_hk = handle.clone();
            let st_hk = state.clone();
            let app_esc = handle.clone();
            let st_esc = state.clone();
            let app_leave = handle.clone();
            let st_leave = state.clone();
            let hk_handle = HotkeyHandle::start(
                initial_hotkey,
                initial_game_only,
                Arc::new(move || {
                    if st_hk
                        .copying
                        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                        .is_err()
                    {
                        return;
                    }
                    let _guard = CopyGuard(st_hk.clone());
                    let fg = winapi_win::foreground_hwnd();
                    let title = winapi_win::window_title(fg);
                    log_line(&format!("hotkey pressed in \"{title}\""));
                    let overlay_h = st_hk.overlay_hwnd.load(Ordering::Relaxed);
                    if fg != 0 && fg == overlay_h {
                        hide_overlay(&app_hk, &st_hk);
                        let last = st_hk.last_hwnd.load(Ordering::Relaxed);
                        if last != 0 {
                            winapi_win::focus_window(last);
                        }
                        std::thread::sleep(Duration::from_millis(80));
                    } else if fg != 0 {
                        st_hk.last_hwnd.store(fg, Ordering::Relaxed);
                    }
                    let text = winapi_win::copy_item();
                    if text.trim().is_empty() {
                        log_line("hotkey: clipboard empty");
                        return;
                    }
                    log_line(&format!("hotkey: copied {} chars", text.len()));
                    let app_c = app_hk.clone();
                    let st_c = st_hk.clone();
                    tauri::async_runtime::spawn(async move {
                        price_check_text(&app_c, &st_c, text, None, true).await;
                    });
                }),
                Arc::new(move || {
                    hide_overlay(&app_esc, &st_esc);
                }),
                Arc::new(move |in_game| {
                    if is_demo_mode() {
                        return;
                    }
                    if !in_game {
                        if !st_leave.overlay_visible.load(Ordering::Acquire) {
                            return;
                        }
                        if !st_leave.pinned.load(Ordering::Relaxed) {
                            hide_overlay_with_focus(&app_leave, &st_leave, false);
                        } else {
                            // Keep pinned state intact while parking windows off-screen during Alt+Tab.
                            st_leave.parked_for_alt_tab.store(true, Ordering::Release);
                            st_leave.overlay_visible.store(false, Ordering::Release);
                            st_leave.overlay_focused.store(false, Ordering::Relaxed);
                            let cmp_h = st_leave.compare_hwnd.load(Ordering::Relaxed);
                            if let Some(cmp) = app_leave.get_webview_window("compare") {
                                let _ = cmp.hide();
                            }
                            if cmp_h != 0 {
                                winapi_win::hide_hwnd(cmp_h);
                            }
                            if let Some(win) = app_leave.get_webview_window("main") {
                                let _ = win.hide();
                            }
                            let overlay_h = st_leave.overlay_hwnd.load(Ordering::Relaxed);
                            if overlay_h != 0 {
                                winapi_win::hide_hwnd(overlay_h);
                            }
                            if let Ok(g) = st_leave.hotkeys.lock() {
                                if let Some(ref handle) = *g {
                                    handle.update(None, None, None, Some(false), None, None);
                                }
                            }
                        }
                    } else if st_leave.parked_for_alt_tab.swap(false, Ordering::AcqRel)
                        && st_leave.pinned.load(Ordering::Relaxed)
                    {
                        st_leave.overlay_visible.store(true, Ordering::Release);
                        let overlay_h = st_leave.overlay_hwnd.load(Ordering::Relaxed);
                        if overlay_h != 0 {
                            winapi_win::show_topmost_noactivate(overlay_h);
                        } else if let Some(win) = app_leave.get_webview_window("main") {
                            let _ = win.show();
                        }
                        sync_esc(&app_leave, &st_leave);
                    }
                }),
            );
            if let Ok(mut g) = state.hotkeys.lock() {
                *g = Some(hk_handle);
            }

            // Load game data in background (and run --demo item if provided).
            let app_bg = handle.clone();
            let st_bg = state.clone();
            let demo_bg = demo_path.clone();
            tauri::async_runtime::spawn(async move {
                let app_wait = app_bg.clone();
                st_bg
                    .api
                    .set_on_wait(Arc::new(move |until_ms| {
                        let _ = app_wait.emit_to("main", "status", json!({ "waitUntil": until_ms }));
                    }))
                    .await;
                refresh_tray_menu(&app_bg, &st_bg).await;
                if let Err(e) = load_data(&app_bg, &st_bg, false).await {
                    log_line(&format!("initial data load failed: {e}"));
                }
                if let Some(path) = demo_bg {
                    if let Ok(raw) = fs::read_to_string(&path) {
                        log_line(&format!("demo mode: loaded {}", path.display()));
                        price_check_text(&app_bg, &st_bg, raw, None, false).await;
                    } else {
                        log_line(&format!("demo mode: failed to read {}", path.display()));
                    }
                } else {
                    winapi_win::trim_working_set();
                    // Silent background update check 10s after startup.
                    let app_u = app_bg.clone();
                    let st_u = st_bg.clone();
                    tauri::async_runtime::spawn(async move {
                        tokio::time::sleep(Duration::from_secs(10)).await;
                        let st = st_u.updater.check(&app_u).await;
                        if st.state == "available" {
                            refresh_tray_menu(&app_u, &st_u).await;
                        }
                    });
                }
            });

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::Moved(pos) => {
                if window.label() == "main" {
                    let app = window.app_handle();
                    let st = app.state::<Arc<AppState>>();
                    if now_ms() < st.positioning_until_ms.load(Ordering::Acquire)
                        || !st.overlay_visible.load(Ordering::Acquire)
                    {
                        return;
                    }
                    st.anchor_y.store(pos.y, Ordering::Relaxed);
                    if let Ok(mut s) = st.settings.try_write() {
                        s.window_pos = Some(WindowPos { x: pos.x, y: pos.y });
                        let _ = s.save();
                    };
                }
            }
            tauri::WindowEvent::Focused(focused) => {
                if window.label() == "main" {
                    let app = window.app_handle();
                    let st = app.state::<Arc<AppState>>();
                    st.overlay_focused.store(*focused, Ordering::Relaxed);
                    if *focused {
                        st.interacted.store(true, Ordering::Relaxed);
                        sync_esc(app, &st);
                    } else if st.interacted.load(Ordering::Relaxed)
                        && !st.pinned.load(Ordering::Relaxed)
                        && !is_demo_mode()
                    {
                        let fg = winapi_win::foreground_hwnd();
                        let cmp_h = st.compare_hwnd.load(Ordering::Relaxed);
                        if fg != 0 && fg == cmp_h {
                            sync_esc(app, &st);
                        } else {
                            hide_overlay_with_focus(app, st.inner(), false);
                        }
                    } else {
                        sync_esc(app, &st);
                    }
                }
            }
            tauri::WindowEvent::CloseRequested { api, .. } => {
                if window.label() == "main" {
                    api.prevent_close();
                    let app = window.app_handle();
                    let st = app.state::<Arc<AppState>>();
                    hide_overlay(app, st.inner());
                } else if window.label() == "compare" {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            tauri::WindowEvent::Destroyed => {
                if window.label() == "settings" || window.label() == "updates" {
                    winapi_win::trim_working_set();
                }
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app_handle, event| {
        if let tauri::RunEvent::ExitRequested { api, .. } = event {
            let st = app_handle.state::<Arc<AppState>>();
            if !st.quitting.load(Ordering::Acquire) {
                api.prevent_exit();
            }
        }
    });
}

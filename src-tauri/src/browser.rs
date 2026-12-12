use crate::flow::FlowManager;
use crate::models::{
    BrowserSettings, BrowserStateSnapshot, ClosedTab, DownloadItem, LayoutInsets, SavedSession,
    SavedTab, SystemStats, TabGroup, TabInfo,
};
use crate::omnibox;
use crate::shield::{extract_host, ShieldEngine};
use crate::storage::Storage;
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, RwLock};
use tauri::webview::{DownloadEvent, NewWindowResponse, PageLoadEvent, WebviewBuilder};
use tauri::{AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, WebviewUrl};
use url::Url;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct PageContextMenuData {
    pub tab_id: String,
    pub selection: String,
    pub link_url: String,
    pub page_title: String,
    pub page_url: String,
}

const PAGE_BRIDGE_INIT_SCRIPT: &str = r#"(function(){
  if (window.__veloPageBridgeReady) return;
  window.__veloPageBridgeReady = true;

  function sendTitleSignal(prefix, payload) {
    try {
      const orig = document.title;
      document.title = prefix + payload;
      setTimeout(() => { try { document.title = orig; } catch(_) {} }, 12);
    } catch(_) {}
  }

  // 1. Native Velo right-click context menu (Gemini Read/Summarize/Ask + browser actions)
  //    Hold Shift + Right-Click anytime if you want WebView2's raw built-in menu.
  window.addEventListener('contextmenu', function(e) {
    if (e.shiftKey) return;
    const t = e.target;
    const sel = (window.getSelection && String(window.getSelection()).trim()) || '';
    const isEditable = !!(t && (t.isContentEditable || /^(INPUT|TEXTAREA)$/i.test(t.tagName || '')));
    if (isEditable && !sel) return;
    const anchor = t && t.closest ? t.closest('a[href]') : null;
    e.preventDefault();
    e.stopPropagation();
    const payload = JSON.stringify({
      selection: sel.slice(0, 3000),
      linkUrl: anchor ? String(anchor.href || '') : '',
      pageTitle: String(document.title || ''),
      pageUrl: String(location.href || '')
    });
    sendTitleSignal('__VELO_RCLICK__', payload);
  }, true);

  // 2. Chrome Web Store: relabel "Add to Chrome" -> "Add to Velo" and intercept clicks
  //    so extensions install cleanly via Velo instead of WebView2's blocked CRX download.
  const host = (location.hostname || '').toLowerCase();
  if (host === 'chromewebstore.google.com' || host === 'chrome.google.com') {
    const extractId = () => {
      const m = location.pathname.match(/\/([a-p]{32})(?:\/|$)/i);
      return m ? m[1].toLowerCase() : null;
    };
    const isInstallBtn = (el) => {
      if (!el) return false;
      const txt = (el.innerText || el.textContent || '').trim().toLowerCase();
      return txt === 'add to chrome' || txt === 'add to velo' || txt === 'get' || txt === 'install';
    };
    const relabelButtons = () => {
      if (!extractId()) return;
      document.querySelectorAll('button, [role="button"]').forEach((btn) => {
        const txt = (btn.innerText || btn.textContent || '').trim();
        if (/^add to chrome$/i.test(txt)) {
          const walker = document.createTreeWalker(btn, NodeFilter.SHOW_TEXT);
          let node;
          while ((node = walker.nextNode())) {
            if (/add to chrome/i.test(node.nodeValue || '')) {
              node.nodeValue = node.nodeValue.replace(/add to chrome/gi, 'Add to Velo');
            }
          }
          btn.dataset.veloInstallBtn = '1';
        }
      });
    };
    const obs = new MutationObserver(relabelButtons);
    if (document.documentElement) {
      obs.observe(document.documentElement, { childList: true, subtree: true });
    }
    window.addEventListener('DOMContentLoaded', relabelButtons);
    setTimeout(relabelButtons, 800);

    window.addEventListener('click', function(e) {
      const id = extractId();
      if (!id) return;
      const btn = e.target && e.target.closest ? e.target.closest('button, [role="button"]') : null;
      if (!btn) return;
      if (btn.dataset.veloInstallBtn === '1' || isInstallBtn(btn)) {
        e.preventDefault();
        e.stopPropagation();
        e.stopImmediatePropagation();
        btn.dataset.veloInstallBtn = '1';
        sendTitleSignal('__VELO_EXT_INSTALL__', id);
      }
    }, true);
  }
})();"#;

pub struct AppState {
    pub storage: Arc<Storage>,
    pub flow: Arc<FlowManager>,
    pub settings: RwLock<BrowserSettings>,
    pub shield: RwLock<ShieldEngine>,
    pub safe_browsing: RwLock<crate::safebrowsing::SafeBrowsingEngine>,
    pub tabs: RwLock<Vec<TabInfo>>,
    pub groups: RwLock<Vec<TabGroup>>,
    pub active_tab_id: RwLock<Option<String>>,
    pub closed_tabs: RwLock<Vec<ClosedTab>>,
    pub live_webviews: RwLock<HashSet<String>>,
    pub tab_history: RwLock<HashMap<String, (Vec<String>, usize)>>,
    pub history_nav_pending: RwLock<HashSet<String>>,
    pub insets: RwLock<LayoutInsets>,
    pub total_blocked: AtomicU64,
    pub last_layout_rects: RwLock<HashMap<String, (i32, i32, i32, i32, bool)>>,
    pub last_block_emit_ms: AtomicU64,
    pub userscripts_cache: RwLock<Vec<crate::models::Userscript>>,
    pub pending_page_capture: RwLock<Option<(String, tokio::sync::oneshot::Sender<String>)>>,
    pub last_context_menu: RwLock<Option<PageContextMenuData>>,
    pub active_native_menu: RwLock<Option<String>>,
    pub last_menu_closed: RwLock<Option<(String, std::time::Instant)>>,
}

impl AppState {
    pub fn new(storage: Arc<Storage>) -> Arc<Self> {
        let settings = storage.load_settings();
        let whitelist = storage.get_shield_whitelist().unwrap_or_default();
        let (shield_feed, shield_ts) = storage.load_shield_feed_domains();
        let shield = ShieldEngine::new_with_feed(
            &settings.custom_blocklist,
            &whitelist,
            shield_feed,
            shield_ts,
        );
        let (threats, threat_ts) = storage.load_threat_domains();
        let safe_browsing = crate::safebrowsing::SafeBrowsingEngine::new(threats, threat_ts);
        let initial_userscripts = storage.get_userscripts().unwrap_or_default();
        let flow = Arc::new(FlowManager::new(storage.clone(), &settings));

        Arc::new(Self {
            storage,
            flow,
            settings: RwLock::new(settings),
            shield: RwLock::new(shield),
            safe_browsing: RwLock::new(safe_browsing),
            tabs: RwLock::new(Vec::new()),
            groups: RwLock::new(Vec::new()),
            active_tab_id: RwLock::new(None),
            closed_tabs: RwLock::new(Vec::new()),
            live_webviews: RwLock::new(HashSet::new()),
            tab_history: RwLock::new(HashMap::new()),
            history_nav_pending: RwLock::new(HashSet::new()),
            insets: RwLock::new(LayoutInsets {
                top: 112.0,
                ..Default::default()
            }),
            total_blocked: AtomicU64::new(0),
            last_layout_rects: RwLock::new(HashMap::new()),
            last_block_emit_ms: AtomicU64::new(0),
            userscripts_cache: RwLock::new(initial_userscripts),
            pending_page_capture: RwLock::new(None),
            last_context_menu: RwLock::new(None),
            active_native_menu: RwLock::new(None),
            last_menu_closed: RwLock::new(None),
        })
    }

    pub fn snapshot(&self) -> BrowserStateSnapshot {
        let tabs = self.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let active_tab_id = self.active_tab_id.read().map(|g| g.clone()).ok().flatten();
        let groups = self.groups.read().map(|g| g.clone()).unwrap_or_default();
        let closed_tabs_count = self.closed_tabs.read().map(|g| g.len()).unwrap_or(0);
        let active_webviews_count = self.live_webviews.read().map(|g| g.len()).unwrap_or(0);
        BrowserStateSnapshot {
            tabs,
            active_tab_id,
            groups,
            closed_tabs_count,
            total_blocked: self.total_blocked.load(Ordering::Relaxed),
            active_webviews_count,
        }
    }

    pub fn emit_state(&self, app: &AppHandle) {
        let snap = self.snapshot();
        if let Some(win) = app.get_window("main") {
            let win_title = snap
                .active_tab_id
                .as_deref()
                .and_then(|aid| snap.tabs.iter().find(|t| t.id == aid))
                .map(|t| {
                    if t.title.is_empty() || t.title == "New Tab" {
                        "Velo".to_string()
                    } else {
                        format!("{} — Velo", t.title)
                    }
                })
                .unwrap_or_else(|| "Velo".to_string());
            let _ = win.set_title(&win_title);
        }
        let _ = app.emit_to("chrome", "browser:state", &snap);
    }

    pub fn refresh_userscripts_cache(&self) {
        if let Ok(list) = self.storage.get_userscripts() {
            if let Ok(mut guard) = self.userscripts_cache.write() {
                *guard = list;
            }
        }
    }

    pub fn emit_state_and_persist(&self, app: &AppHandle) {
        self.emit_state(app);
        self.persist_session();
    }

    fn build_saved_session(&self) -> SavedSession {
        let tabs = self.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let active_id = self.active_tab_id.read().ok().and_then(|g| g.clone());
        let groups = self.groups.read().map(|g| g.clone()).unwrap_or_default();

        let saved_tabs: Vec<SavedTab> = tabs
            .iter()
            .filter(|t| !t.is_incognito && t.url != "velo://newtab")
            .map(|t| SavedTab {
                title: t.title.clone(),
                url: t.url.clone(),
                is_pinned: t.is_pinned,
                group_id: t.group_id.clone(),
            })
            .collect();

        let active_index = active_id
            .as_deref()
            .and_then(|aid| {
                tabs.iter()
                    .filter(|t| !t.is_incognito && t.url != "velo://newtab")
                    .position(|t| t.id == aid)
            })
            .unwrap_or(0);

        SavedSession {
            tabs: saved_tabs,
            active_index,
            groups,
        }
    }

    pub fn persist_session_sync(&self) {
        let session = self.build_saved_session();
        let _ = self.storage.save_session(&session);
    }

    pub fn persist_session(&self) {
        let session = self.build_saved_session();
        let storage = self.storage.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let _ = storage.save_session(&session);
        });
    }

    pub fn system_stats(&self) -> SystemStats {
        let tabs = self.tabs.read().map(|g| g.clone()).unwrap_or_default();
        let sleeping = tabs.iter().filter(|t| t.is_sleeping).count();
        let active_webviews = self.live_webviews.read().map(|g| g.len()).unwrap_or(0);

        #[cfg(target_os = "windows")]
        let (platform, engine) = ("Windows", "WebView2 (Chromium / Blink)");
        #[cfg(target_os = "macos")]
        let (platform, engine) = ("macOS", "WKWebView (WebKit)");
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        let (platform, engine) = ("Linux / ChromeOS", "WebKitGTK 4.1");

        SystemStats {
            version: env!("CARGO_PKG_VERSION").to_string(),
            platform: platform.into(),
            engine: engine.into(),
            active_webviews,
            sleeping_tabs: sleeping,
            total_tabs: tabs.len(),
            total_blocked: self.total_blocked.load(Ordering::Relaxed),
            data_dir: self.storage.data_dir.to_string_lossy().to_string(),
        }
    }
}

pub fn webview_label_for_tab(tab_id: &str) -> String {
    format!("tab-{}", tab_id)
}

pub fn compute_content_rect(app: &AppHandle, insets: LayoutInsets) -> Option<(f64, f64, f64, f64)> {
    let win = app.get_window("main")?;
    let scale = win.scale_factor().unwrap_or(1.0);
    let phys = win.inner_size().ok()?;
    let win_w = (phys.width as f64) / scale;
    let win_h = (phys.height as f64) / scale;

    let x = insets.left.max(0.0).ceil();
    let y = insets.top.max(0.0).ceil();
    let w = (win_w - x - insets.right.max(0.0).ceil()).floor().max(1.0);
    let h = (win_h - y - insets.bottom.max(0.0).ceil()).floor().max(1.0);
    Some((x, y, w, h))
}

fn apply_webview_rect_cached(
    state: &Arc<AppState>,
    label: &str,
    wv: &tauri::Webview,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    visible: bool,
) {
    let key = (x as i32, y as i32, w as i32, h as i32, visible);
    if let Ok(cache) = state.last_layout_rects.read() {
        if cache.get(label) == Some(&key) {
            return;
        }
    }
    if visible {
        let _ = wv.set_position(LogicalPosition::new(x, y));
        let _ = wv.set_size(LogicalSize::new(w, h));
        let _ = wv.show();
    } else {
        let _ = wv.hide();
    }
    if let Ok(mut cache) = state.last_layout_rects.write() {
        cache.insert(label.to_string(), key);
    }
}

pub fn sync_layout(app: &AppHandle, state: &Arc<AppState>) {
    let Some(win) = app.get_window("main") else {
        return;
    };
    if win.is_minimized().unwrap_or(false) {
        return;
    }
    let scale = win.scale_factor().unwrap_or(1.0);
    let Ok(phys) = win.inner_size() else {
        return;
    };
    if phys.width < 100 || phys.height < 100 {
        return;
    }
    let win_w = (phys.width as f64) / scale;
    let win_h = (phys.height as f64) / scale;

    if let Some(chrome_wv) = app.get_webview("chrome") {
        let ckey = (0, 0, win_w.max(1.0) as i32, win_h.max(1.0) as i32, true);
        let changed = state
            .last_layout_rects
            .read()
            .map(|c| c.get("chrome") != Some(&ckey))
            .unwrap_or(true);
        if changed {
            let _ = chrome_wv.set_position(LogicalPosition::new(0.0, 0.0));
            let _ = chrome_wv.set_size(LogicalSize::new(win_w.max(1.0), win_h.max(1.0)));
            if let Ok(mut c) = state.last_layout_rects.write() {
                c.insert("chrome".to_string(), ckey);
            }
        }
    }

    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let tabs = state.tabs.read().map(|g| g.clone()).unwrap_or_default();
    let live: Vec<String> = state
        .live_webviews
        .read()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default();

    let Some((x, y, w, h)) = compute_content_rect(app, insets) else {
        return;
    };

    for tid in live {
        let label = webview_label_for_tab(&tid);
        let Some(wv) = app.get_webview(&label) else {
            continue;
        };
        let tab_opt = tabs.iter().find(|t| t.id == tid);
        let should_show = !insets.overlay_active
            && active_id.as_deref() == Some(tid.as_str())
            && tab_opt
                .map(|t| !omnibox::is_internal_url(&t.url) && !t.is_sleeping)
                .unwrap_or(false);

        apply_webview_rect_cached(state, &label, &wv, x, y, w, h, should_show);
    }

    // Position or hide docked Gemini side-panel webview
    if let Some(gemini_wv) = app.get_webview("panel-gemini") {
        let show_gem = insets.gemini_open && !insets.overlay_active && insets.gemini_width > 40.0;
        if show_gem {
            let gw = insets
                .gemini_width
                .floor()
                .max(280.0)
                .min((win_w - 120.0).max(280.0));
            let gx = (win_w - gw).floor().max(0.0);
            let base_top = if insets.panel_top > 0.0 {
                insets.panel_top
            } else {
                insets.top
            };
            let gy = (base_top + insets.gemini_header_height.max(0.0)).ceil();
            let gh = (win_h - gy).floor().max(1.0);
            apply_webview_rect_cached(state, "panel-gemini", &gemini_wv, gx, gy, gw, gh, true);
        } else {
            apply_webview_rect_cached(state, "panel-gemini", &gemini_wv, 0.0, 0.0, 1.0, 1.0, false);
        }
    }
}

pub fn focus_chrome_webview(app: &AppHandle) {
    if let Some(chrome_wv) = app.get_webview("chrome") {
        let _ = chrome_wv.set_focus();
    }
}

pub fn ensure_gemini_webview(app: &AppHandle, state: &Arc<AppState>) -> Result<(), String> {
    if app.get_webview("panel-gemini").is_some() {
        sync_layout(app, state);
        return Ok(());
    }
    let win = app
        .get_window("main")
        .ok_or_else(|| "Main window not initialized".to_string())?;
    let gemini_url_str = format!("https://{}{}", "gemini.google.com", "/app");
    let parsed = Url::parse(&gemini_url_str).map_err(|e| e.to_string())?;

    let mut builder = WebviewBuilder::new("panel-gemini", WebviewUrl::External(parsed))
        .disable_drag_drop_handler();

    let profile_dir = state.storage.data_dir.join("web-profile");
    let _ = std::fs::create_dir_all(&profile_dir);
    builder = builder.data_directory(profile_dir);

    #[cfg(target_os = "windows")]
    {
        builder = builder.additional_browser_args("--disable-blink-features=AutomationControlled --enable-smooth-scrolling");
    }

    let nw_app = app.clone();
    let nw_state = state.clone();
    builder = builder.on_new_window(move |target_url, _features| {
        let url_str = target_url.to_string();
        if url_str == "about:blank" || crate::shield::is_sensitive_challenge_or_auth_url(&url_str) {
            return NewWindowResponse::Allow;
        }
        let app_c = nw_app.clone();
        let state_c = nw_state.clone();
        tauri::async_runtime::spawn(async move {
            let _ = create_tab(&app_c, &state_c, Some(url_str), false, true, None);
        });
        NewWindowResponse::Deny
    });

    let wv = win
        .add_child(
            builder,
            LogicalPosition::new(840.0, 120.0),
            LogicalSize::new(480.0, 700.0),
        )
        .map_err(|e| format!("Failed to create Gemini panel: {}", e))?;
    let _ = wv.set_zoom(0.90);
    if let Ok(mut c) = state.last_layout_rects.write() {
        c.remove("panel-gemini");
    }

    sync_layout(app, state);
    Ok(())
}

pub fn create_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    raw_url: Option<String>,
    incognito: bool,
    activate: bool,
    group_id: Option<String>,
) -> Result<TabInfo, String> {
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let mut resolved = match raw_url {
        Some(u) if !u.trim().is_empty() => omnibox::resolve_input(&u, &settings),
        _ => "velo://newtab".into(),
    };
    if settings.safe_browsing_enabled && !omnibox::is_internal_url(&resolved) {
        if let Some(hit) = state.safe_browsing.read().ok().and_then(|sb| sb.check_url(&resolved)) {
            state.total_blocked.fetch_add(1, Ordering::Relaxed);
            resolved = crate::safebrowsing::build_blocked_internal_url(&hit);
        }
    }

    let tab_id = Uuid::new_v4().simple().to_string()[..12].to_string();
    let is_internal = omnibox::is_internal_url(&resolved);
    let title = if is_internal {
        omnibox::internal_page_title(&resolved)
    } else {
        extract_host(&resolved).unwrap_or_else(|| resolved.clone())
    };
    let host_zoom = extract_host(&resolved)
        .and_then(|h| state.storage.get_domain_zoom(&h))
        .unwrap_or(settings.default_zoom);

    let tab = TabInfo {
        id: tab_id.clone(),
        title,
        url: resolved.clone(),
        favicon: omnibox::favicon_url_for(&resolved),
        is_loading: !is_internal,
        is_pinned: false,
        is_muted: false,
        is_incognito: incognito,
        is_sleeping: false,
        group_id,
        zoom: host_zoom,
        can_go_back: false,
        can_go_forward: false,
        blocked_count: 0,
        last_active_ts: Utc::now().timestamp(),
    };

    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        tabs.push(tab.clone());
    }
    {
        let mut hist = state.tab_history.write().map_err(|e| e.to_string())?;
        hist.insert(tab_id.clone(), (vec![resolved.clone()], 0));
    }

    if activate {
        if let Ok(mut active) = state.active_tab_id.write() {
            *active = Some(tab_id.clone());
        }
    }

    if !is_internal {
        ensure_tab_webview(app, state, &tab_id, &resolved, incognito, host_zoom)?;
    }

    sync_layout(app, state);
    if activate && is_internal {
        focus_chrome_webview(app);
    }
    state.emit_state_and_persist(app);
    Ok(tab)
}

pub fn ensure_tab_webview(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    target_url: &str,
    incognito: bool,
    zoom: f64,
) -> Result<(), String> {
    let label = webview_label_for_tab(tab_id);
    if app.get_webview(&label).is_some() {
        return Ok(());
    }

    let parsed = Url::parse(target_url).map_err(|e| format!("Invalid URL {}: {}", target_url, e))?;
    let win = app
        .get_window("main")
        .ok_or_else(|| "Main window not initialized".to_string())?;

    let insets = state.insets.read().map(|g| *g).unwrap_or_default();
    let (x, y, w, h) = compute_content_rect(app, insets).unwrap_or((0.0, 112.0, 1280.0, 720.0));
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();

    let mut builder = WebviewBuilder::new(&label, WebviewUrl::External(parsed))
        .incognito(incognito)
        .disable_drag_drop_handler()
        .initialization_script(PAGE_BRIDGE_INIT_SCRIPT);

    if settings.shield_enabled {
        let init_host = extract_host(target_url).unwrap_or_default();
        let is_wl = state
            .shield
            .read()
            .map(|sh| !init_host.is_empty() && sh.is_whitelisted(&init_host))
            .unwrap_or(false);
        if !is_wl {
            builder = builder.initialization_script(&crate::shield::ShieldEngine::document_start_adblock_script());
        }
    }

    if !incognito {
        let profile_dir = state.storage.data_dir.join("web-profile");
        let _ = std::fs::create_dir_all(&profile_dir);
        builder = builder.data_directory(profile_dir);
    }

    #[cfg(target_os = "windows")]
    {
        builder = builder.additional_browser_args("--disable-blink-features=AutomationControlled --enable-smooth-scrolling");
    }

    if !settings.user_agent_override.trim().is_empty() {
        builder = builder.user_agent(settings.user_agent_override.trim());
    }

    {
        let nav_state = state.clone();
        let nav_app = app.clone();
        let nav_tid = tab_id.to_string();
        builder = builder.on_navigation(move |nav_url| {
            let url_str = nav_url.as_str();
            let cfg = nav_state
                .settings
                .read()
                .map(|g| g.clone())
                .unwrap_or_default();

            if cfg.safe_browsing_enabled {
                if let Some(hit) = nav_state.safe_browsing.read().ok().and_then(|sb| sb.check_url(url_str)) {
                    nav_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                    let blocked_page = crate::safebrowsing::build_blocked_internal_url(&hit);
                    let app_c = nav_app.clone();
                    let state_c = nav_state.clone();
                    let tid_c = nav_tid.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = navigate_tab(&app_c, &state_c, &tid_c, &blocked_page);
                    });
                    return false;
                }
            }

            if cfg.shield_enabled {
                let page_host = nav_state
                    .tabs
                    .read()
                    .ok()
                    .and_then(|tabs| tabs.iter().find(|t| t.id == nav_tid).cloned())
                    .and_then(|t| extract_host(&t.url));

                let blocked = nav_state
                    .shield
                    .read()
                    .map(|sh| sh.should_block_url(url_str, page_host.as_deref()))
                    .unwrap_or(false);

                if blocked {
                    nav_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                    if let Ok(mut tabs) = nav_state.tabs.write() {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == nav_tid) {
                            t.blocked_count += 1;
                        }
                    }
                    let now_ms = Utc::now().timestamp_millis() as u64;
                    let prev_ms = nav_state.last_block_emit_ms.load(Ordering::Relaxed);
                    if now_ms.saturating_sub(prev_ms) >= 600 {
                        nav_state.last_block_emit_ms.store(now_ms, Ordering::Relaxed);
                        nav_state.emit_state(&nav_app);
                    }
                    return false;
                }
            }
            true
        });
    }

    {
        let nw_state = state.clone();
        let nw_app = app.clone();
        let nw_incognito = incognito;
        builder = builder.on_new_window(move |target_url, _features| {
            let url_str = target_url.to_string();
            let cfg = nw_state
                .settings
                .read()
                .map(|g| g.clone())
                .unwrap_or_default();

            if cfg.safe_browsing_enabled {
                if let Some(hit) = nw_state.safe_browsing.read().ok().and_then(|sb| sb.check_url(&url_str)) {
                    nw_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                    let blocked_page = crate::safebrowsing::build_blocked_internal_url(&hit);
                    let app_clone = nw_app.clone();
                    let state_clone = nw_state.clone();
                    tauri::async_runtime::spawn(async move {
                        let _ = create_tab(&app_clone, &state_clone, Some(blocked_page), nw_incognito, true, None);
                    });
                    return NewWindowResponse::Deny;
                }
            }

            if cfg.shield_enabled && cfg.block_popups {
                let blocked = nw_state
                    .shield
                    .read()
                    .map(|sh| sh.should_block_url(&url_str, None))
                    .unwrap_or(false);
                if blocked {
                    nw_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                    nw_state.emit_state(&nw_app);
                    return NewWindowResponse::Deny;
                }
            }

            // Allow native popups for OAuth login & CAPTCHA challenge flows so window.opener stays intact
            if url_str == "about:blank" || crate::shield::is_sensitive_challenge_or_auth_url(&url_str) {
                return NewWindowResponse::Allow;
            }

            let app_clone = nw_app.clone();
            let state_clone = nw_state.clone();
            tauri::async_runtime::spawn(async move {
                let _ = create_tab(&app_clone, &state_clone, Some(url_str), nw_incognito, true, None);
            });
            NewWindowResponse::Deny
        });
    }

    {
        let pl_state = state.clone();
        let pl_app = app.clone();
        let pl_tid = tab_id.to_string();
        let pl_incognito = incognito;
        builder = builder.on_page_load(move |wv, payload| {
            let url_str = payload.url().to_string();
            match payload.event() {
                PageLoadEvent::Started => {
                    if let Ok(mut tabs) = pl_state.tabs.write() {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == pl_tid) {
                            t.is_loading = true;
                            t.url = url_str.clone();
                            t.favicon = omnibox::favicon_url_for(&url_str);
                        }
                    }
                    push_tab_history(&pl_state, &pl_tid, &url_str);
                    pl_state.emit_state(&pl_app);
                }
                PageLoadEvent::Finished => {
                    let mut page_title = String::new();
                    let mut muted = false;
                    let mut desired_zoom = 1.0;

                    if let Ok(mut tabs) = pl_state.tabs.write() {
                        if let Some(t) = tabs.iter_mut().find(|t| t.id == pl_tid) {
                            t.is_loading = false;
                            t.url = url_str.clone();
                            t.favicon = omnibox::favicon_url_for(&url_str);
                            if t.title.is_empty() || t.title == "New Tab" {
                                t.title = extract_host(&url_str).unwrap_or_else(|| url_str.clone());
                            }
                            page_title = t.title.clone();
                            muted = t.is_muted;
                            desired_zoom = extract_host(&url_str)
                                .and_then(|h| pl_state.storage.get_domain_zoom(&h))
                                .unwrap_or(t.zoom);
                            t.zoom = desired_zoom;
                        }
                    }

                    if !pl_incognito {
                        let fav = omnibox::favicon_url_for(&url_str);
                        let st_bg = pl_state.storage.clone();
                        let u_bg = url_str.clone();
                        let t_bg = page_title.clone();
                        tauri::async_runtime::spawn_blocking(move || {
                            let _ = st_bg.record_visit(&u_bg, &t_bg, fav.as_deref());
                        });
                    }

                    if (desired_zoom - 1.0).abs() > 0.01 {
                        let _ = wv.set_zoom(desired_zoom);
                    }

                    inject_page_scripts(&wv, &pl_state, &url_str, muted);
                    pl_state.emit_state(&pl_app);
                }
            }
        });
    }

    {
        let dt_state = state.clone();
        let dt_app = app.clone();
        let dt_tid = tab_id.to_string();
        let dt_incognito = incognito;
        builder = builder.on_document_title_changed(move |wv, title| {
            if let Some(payload) = title.strip_prefix("__VELO_RCLICK__") {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(payload) {
                    let ctx = PageContextMenuData {
                        tab_id: dt_tid.clone(),
                        selection: val.get("selection").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        link_url: val.get("linkUrl").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        page_title: val.get("pageTitle").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        page_url: val.get("pageUrl").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                    };
                    let app_m = dt_app.clone();
                    let state_m = dt_state.clone();
                    let _ = dt_app.run_on_main_thread(move || {
                        let _ = crate::menus::show_page_context_menu(&app_m, &state_m, ctx);
                    });
                }
                return;
            }

            if let Some(ext_id_raw) = title.strip_prefix("__VELO_EXT_INSTALL__") {
                let ext_id = ext_id_raw.trim().to_string();
                let app_e = dt_app.clone();
                let state_e = dt_state.clone();
                let tid_e = dt_tid.clone();
                let _ = app_e.emit_to("chrome", "ui:toast", "Installing extension in Velo...".to_string());
                tauri::async_runtime::spawn(async move {
                    match crate::commands::install_chrome_webstore_extension_core(&app_e, &state_e, ext_id).await {
                        Ok(res) => {
                            let _ = app_e.emit_to("chrome", "ui:toast", res.message);
                            let _ = app_e.emit_to("chrome", "extensions:updated", true);
                            let lbl = webview_label_for_tab(&tid_e);
                            if let Some(tab_wv) = app_e.get_webview(&lbl) {
                                let _ = tab_wv.eval(r#"document.querySelectorAll('[data-velo-install-btn="1"]').forEach(b => { b.textContent = 'Installed in Velo'; });"#);
                            }
                        }
                        Err(err) => {
                            let _ = app_e.emit_to("chrome", "ui:toast", err);
                        }
                    }
                });
                return;
            }

            if let Some(rest) = title.strip_prefix("__VELO_CTX_") {
                if let Some((nonce, payload)) = rest.split_once("__") {
                    let tx_opt = dt_state
                        .pending_page_capture
                        .write()
                        .ok()
                        .and_then(|mut g| {
                            if g.as_ref().map(|(n, _)| n == nonce).unwrap_or(false) {
                                g.take().map(|(_, tx)| tx)
                            } else {
                                None
                            }
                        });
                    if let Some(tx) = tx_opt {
                        let _ = tx.send(payload.to_string());
                    }
                }
                return;
            }

            let clean = title.trim().to_string();
            if clean.is_empty() {
                return;
            }
            let live_url = wv.url().ok().map(|u| u.to_string());
            let mut url_for_hist = None;
            let mut changed = false;
            if let Ok(mut tabs) = dt_state.tabs.write() {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == dt_tid) {
                    if t.title != clean {
                        t.title = clean.clone();
                        changed = true;
                    }
                    if let Some(ref lu) = live_url {
                        if lu.starts_with("http://") || lu.starts_with("https://") {
                            if t.url != *lu {
                                t.url = lu.clone();
                                t.favicon = omnibox::favicon_url_for(lu);
                                changed = true;
                            }
                        }
                    }
                    url_for_hist = Some(t.url.clone());
                }
            }
            if !changed {
                return;
            }
            if !dt_incognito {
                if let Some(u) = url_for_hist {
                    let st_bg = dt_state.storage.clone();
                    let t_bg = clean.clone();
                    tauri::async_runtime::spawn_blocking(move || {
                        let _ = st_bg.update_history_title(&u, &t_bg);
                    });
                }
            }
            dt_state.emit_state(&dt_app);
        });
    }

    {
        let dl_state = state.clone();
        let dl_app = app.clone();
        let dl_ids: Arc<RwLock<HashMap<String, String>>> = Arc::new(RwLock::new(HashMap::new()));
        builder = builder.on_download(move |_wv, event| match event {
            DownloadEvent::Requested { url, destination } => {
                let cfg = dl_state
                    .settings
                    .read()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let dl_dir = PathBuf::from(&cfg.download_dir);
                let _ = std::fs::create_dir_all(&dl_dir);

                let suggested = destination
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(crate::flow::sanitize_filename)
                    .unwrap_or_else(|| "download.bin".into());

                let dl_url_raw = url.to_string();
                let dl_url_lower = dl_url_raw.to_ascii_lowercase();
                if suggested.to_ascii_lowercase().ends_with(".crx")
                    || dl_url_lower.contains("clients2.google.com/service/update2/crx")
                    || dl_url_lower.contains("clients2.googleusercontent.com/crx")
                {
                    let active_url = dl_state
                        .active_tab_id
                        .read()
                        .ok()
                        .and_then(|aid| aid.clone())
                        .and_then(|aid| {
                            dl_state
                                .tabs
                                .read()
                                .ok()
                                .and_then(|tabs| tabs.iter().find(|t| t.id == aid).map(|t| t.url.clone()))
                        })
                        .unwrap_or_default();
                    let ext_id = crate::commands::extract_chrome_extension_id(&dl_url_raw)
                        .or_else(|| crate::commands::extract_chrome_extension_id(&active_url));
                    if let Some(eid) = ext_id {
                        let app_e = dl_app.clone();
                        let state_e = dl_state.clone();
                        let _ = app_e.emit_to("chrome", "ui:toast", "Installing extension in Velo...".to_string());
                        tauri::async_runtime::spawn(async move {
                            match crate::commands::install_chrome_webstore_extension_core(&app_e, &state_e, eid).await {
                                Ok(res) => {
                                    let _ = app_e.emit_to("chrome", "ui:toast", res.message);
                                    let _ = app_e.emit_to("chrome", "extensions:updated", true);
                                }
                                Err(err) => {
                                    let _ = app_e.emit_to("chrome", "ui:toast", err);
                                }
                            }
                        });
                        return false;
                    }
                }

                if cfg.safe_browsing_enabled && cfg.block_dangerous_downloads {
                    let dl_url_str = url.to_string();
                    if let Some(reason) = dl_state
                        .safe_browsing
                        .read()
                        .ok()
                        .and_then(|sb| sb.check_download(&dl_url_str, &suggested))
                    {
                        dl_state.total_blocked.fetch_add(1, Ordering::Relaxed);
                        let blocked_item = DownloadItem {
                            id: Uuid::new_v4().to_string(),
                            filename: suggested,
                            url: dl_url_str,
                            path: reason,
                            status: "blocked (malware)".into(),
                            size_bytes: 0,
                            started_at: Utc::now().timestamp(),
                            finished_at: Some(Utc::now().timestamp()),
                        };
                        let _ = dl_state.storage.upsert_download(&blocked_item);
                        let _ = dl_app.emit_to("chrome", "downloads:updated", &blocked_item);
                        dl_state.emit_state(&dl_app);
                        return false;
                    }
                }

                let unique_dest = unique_download_path(&dl_dir, &suggested);
                let filename = unique_dest
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(&suggested)
                    .to_string();
                *destination = unique_dest.clone();

                let id = Uuid::new_v4().to_string();
                let url_str = url.to_string();
                if let Ok(mut map) = dl_ids.write() {
                    map.insert(url_str.clone(), id.clone());
                }
                let item = DownloadItem {
                    id,
                    filename,
                    url: url_str,
                    path: unique_dest.to_string_lossy().to_string(),
                    status: "downloading".into(),
                    size_bytes: 0,
                    started_at: Utc::now().timestamp(),
                    finished_at: None,
                };
                let _ = dl_state.storage.upsert_download(&item);
                let _ = dl_app.emit_to("chrome", "downloads:updated", &item);
                true
            }
            DownloadEvent::Finished { url, path, success } => {
                let url_str = url.to_string();
                let id = dl_ids
                    .write()
                    .ok()
                    .and_then(|mut m| m.remove(&url_str))
                    .unwrap_or_else(|| Uuid::new_v4().to_string());

                let path_str = path
                    .as_ref()
                    .map(|p| p.to_string_lossy().to_string())
                    .unwrap_or_default();
                let filename = path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|s| s.to_str())
                    .unwrap_or("download")
                    .to_string();
                if success {
                    if let Some(ref p) = path {
                        crate::safebrowsing::apply_mark_of_the_web(p, &url_str);
                    }
                }
                let size_bytes = path
                    .as_ref()
                    .and_then(|p| std::fs::metadata(p).ok())
                    .map(|m| m.len())
                    .unwrap_or(0);

                let item = DownloadItem {
                    id,
                    filename,
                    url: url_str,
                    path: path_str,
                    status: if success { "completed" } else { "failed" }.into(),
                    size_bytes,
                    started_at: Utc::now().timestamp(),
                    finished_at: Some(Utc::now().timestamp()),
                };
                let _ = dl_state.storage.upsert_download(&item);
                let _ = dl_app.emit_to("chrome", "downloads:updated", &item);
                true
            }
            _ => true,
        });
    }

    let wv = win
        .add_child(builder, LogicalPosition::new(x, y), LogicalSize::new(w, h))
        .map_err(|e| format!("Failed to create tab webview: {}", e))?;

    if (zoom - 1.0).abs() > 0.01 {
        let _ = wv.set_zoom(zoom);
    }

    if let Ok(mut c) = state.last_layout_rects.write() {
        c.remove(&label);
    }
    if let Ok(mut live) = state.live_webviews.write() {
        live.insert(tab_id.to_string());
    }

    enforce_webview_budget(app, state);
    Ok(())
}

fn norm_history_url(u: &str) -> &str {
    u.trim_end_matches('/')
}

fn push_tab_history(state: &Arc<AppState>, tab_id: &str, url: &str) {
    if let Ok(mut pending) = state.history_nav_pending.write() {
        if pending.remove(tab_id) {
            return;
        }
    }
    let mut can_back = false;
    let mut can_fwd = false;
    if let Ok(mut map) = state.tab_history.write() {
        let entry = map.entry(tab_id.to_string()).or_insert_with(|| (vec![], 0));
        let same_as_cur = entry
            .0
            .get(entry.1)
            .map(|s| norm_history_url(s) == norm_history_url(url))
            .unwrap_or(false);
        if !same_as_cur {
            if !entry.0.is_empty() && entry.1 + 1 < entry.0.len() {
                entry.0.truncate(entry.1 + 1);
            }
            entry.0.push(url.to_string());
            entry.1 = entry.0.len().saturating_sub(1);
        }
        can_back = entry.1 > 0;
        can_fwd = entry.1 + 1 < entry.0.len();
    }
    if let Ok(mut tabs) = state.tabs.write() {
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.can_go_back = can_back;
            t.can_go_forward = can_fwd;
        }
    }
}

fn inject_page_scripts(
    wv: &tauri::Webview,
    state: &Arc<AppState>,
    url_str: &str,
    muted: bool,
) {
    // Never inject scripts/CSS into CAPTCHA challenges or OAuth login pages
    if crate::shield::is_sensitive_challenge_or_auth_url(url_str) {
        return;
    }
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let host = extract_host(url_str).unwrap_or_default();

    if cfg.shield_enabled {
        let script = state.shield.read().ok().and_then(|sh| {
            if sh.is_whitelisted(&host) {
                None
            } else {
                Some(sh.cosmetic_injection_script())
            }
        });
        if let Some(js) = script {
            let _ = wv.eval(&js);
        }
    }

    if muted {
        let _ = wv.eval(
            "document.querySelectorAll('audio,video').forEach(m => { m.muted = true; });",
        );
    }

    let cached_scripts = state
        .userscripts_cache
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    for script in cached_scripts.into_iter().filter(|s| s.enabled) {
            if pattern_matches_url(&script.match_pattern, url_str) {
                if !script.css.trim().is_empty() {
                    let css_json = serde_json::to_string(&script.css).unwrap_or_default();
                    let id_json = serde_json::to_string(&script.id).unwrap_or_default();
                    let inject_css = format!(
                        "(function(){{ try {{ const id='__velo_us_'+{id}; if(document.getElementById(id)) return; const s=document.createElement('style'); s.id=id; s.textContent={css}; (document.head||document.documentElement).appendChild(s); }} catch(_){{}} }})();",
                        id = id_json,
                        css = css_json
                    );
                    let _ = wv.eval(&inject_css);
                }
                if !script.code.trim().is_empty() {
                    let _ = wv.eval(&script.code);
                }
            }
        }
}

fn glob_matches(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let (mut star_idx, mut match_idx) = (None, 0usize);
    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star_idx = Some(pi);
            match_idx = ti;
            pi += 1;
        } else if let Some(si) = star_idx {
            pi = si + 1;
            match_idx += 1;
            ti = match_idx;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn pattern_matches_url(pattern: &str, url: &str) -> bool {
    let p = pattern.trim();
    if p.is_empty() || p == "*" || p == "<all_urls>" || p == "*://*/*" {
        return true;
    }
    let url_l = url.to_ascii_lowercase();
    let host_l = extract_host(url).unwrap_or_default().to_ascii_lowercase();
    for raw_part in p.split([',', '\n']) {
        let part = raw_part.trim().to_ascii_lowercase();
        if part.is_empty() {
            continue;
        }
        if part == "*" || part == "<all_urls>" || part == "*://*/*" {
            return true;
        }
        if part.contains("://") {
            let normalized = if part.contains("://*.") {
                let apex = part.replacen("://*.", "://", 1);
                if glob_matches(&apex, &url_l) {
                    return true;
                }
                part
            } else {
                part
            };
            if glob_matches(&normalized, &url_l) {
                return true;
            }
        } else if part.contains('*') {
            if glob_matches(&part, &host_l) || glob_matches(&part, &url_l) {
                return true;
            }
        } else if host_l == part || host_l.ends_with(&format!(".{}", part)) || url_l.contains(&part) {
            return true;
        }
    }
    false
}

fn unique_download_path(dir: &std::path::Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = candidate
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("download");
    let ext = candidate
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{}", e))
        .unwrap_or_default();

    for i in 1..1000 {
        let next = dir.join(format!("{} ({}){}", stem, i, ext));
        if !next.exists() {
            return next;
        }
    }
    dir.join(format!("{}_{}{}", stem, Utc::now().timestamp(), ext))
}

pub fn activate_tab(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) -> Result<(), String> {
    let now = Utc::now().timestamp();
    let mut tab_copy = None;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.last_active_ts = now;
            if t.is_sleeping {
                t.is_sleeping = false;
            }
            tab_copy = Some(t.clone());
        }
    }
    let Some(tab) = tab_copy else {
        return Err("Tab not found".into());
    };

    if let Ok(mut active) = state.active_tab_id.write() {
        *active = Some(tab_id.to_string());
    }

    if !omnibox::is_internal_url(&tab.url) {
        ensure_tab_webview(app, state, &tab.id, &tab.url, tab.is_incognito, tab.zoom)?;
    }

    sync_layout(app, state);
    if omnibox::is_internal_url(&tab.url) {
        focus_chrome_webview(app);
    }
    state.emit_state(app);
    Ok(())
}

pub fn navigate_tab(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    raw_input: &str,
) -> Result<String, String> {
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let mut resolved = omnibox::resolve_input(raw_input, &settings);
    if settings.safe_browsing_enabled && !omnibox::is_internal_url(&resolved) {
        if let Some(hit) = state.safe_browsing.read().ok().and_then(|sb| sb.check_url(&resolved)) {
            state.total_blocked.fetch_add(1, Ordering::Relaxed);
            resolved = crate::safebrowsing::build_blocked_internal_url(&hit);
        }
    }
    let is_internal = omnibox::is_internal_url(&resolved);

    let incognito;
    let zoom;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) else {
            return Err("Tab not found".into());
        };
        t.url = resolved.clone();
        t.is_sleeping = false;
        t.is_loading = !is_internal;
        t.favicon = omnibox::favicon_url_for(&resolved);
        t.title = if is_internal {
            omnibox::internal_page_title(&resolved)
        } else {
            extract_host(&resolved).unwrap_or_else(|| resolved.clone())
        };
        t.last_active_ts = Utc::now().timestamp();
        incognito = t.is_incognito;
        zoom = extract_host(&resolved)
            .and_then(|h| state.storage.get_domain_zoom(&h))
            .unwrap_or(settings.default_zoom);
        t.zoom = zoom;
    }

    push_tab_history(state, tab_id, &resolved);

    let label = webview_label_for_tab(tab_id);
    if is_internal {
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.hide();
        }
    } else if let Some(wv) = app.get_webview(&label) {
        let parsed = Url::parse(&resolved).map_err(|e| e.to_string())?;
        wv.navigate(parsed).map_err(|e| e.to_string())?;
    } else {
        ensure_tab_webview(app, state, tab_id, &resolved, incognito, zoom)?;
    }

    sync_layout(app, state);
    state.emit_state_and_persist(app);
    Ok(resolved)
}

pub fn close_tab(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) -> Result<(), String> {
    let label = webview_label_for_tab(tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.close();
    }
    if let Ok(mut live) = state.live_webviews.write() {
        live.remove(tab_id);
    }
    if let Ok(mut hist) = state.tab_history.write() {
        hist.remove(tab_id);
    }
    if let Ok(mut pending) = state.history_nav_pending.write() {
        pending.remove(tab_id);
    }

    let (removed, next_active) = {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        let Some(pos) = tabs.iter().position(|t| t.id == tab_id) else {
            return Ok(());
        };
        let removed = tabs.remove(pos);
        let was_active = state
            .active_tab_id
            .read()
            .ok()
            .and_then(|g| g.clone())
            .as_deref()
            == Some(tab_id);

        let next_active = if tabs.is_empty() {
            None
        } else if was_active {
            let idx = pos.min(tabs.len() - 1);
            Some(tabs[idx].id.clone())
        } else {
            state.active_tab_id.read().ok().and_then(|g| g.clone())
        };
        (removed, next_active)
    };

    if !removed.is_incognito && removed.url != "velo://newtab" {
        if let Ok(mut closed) = state.closed_tabs.write() {
            closed.push(ClosedTab {
                title: removed.title,
                url: removed.url,
                is_pinned: removed.is_pinned,
                group_id: removed.group_id,
                closed_at: Utc::now().timestamp(),
            });
            if closed.len() > 30 {
                closed.remove(0);
            }
        }
    }

    if let Ok(mut c) = state.last_layout_rects.write() {
        c.remove(&label);
    }
    if let Some(next_id) = next_active {
        activate_tab(app, state, &next_id)?;
        state.persist_session();
    } else {
        if let Ok(mut active) = state.active_tab_id.write() {
            *active = None;
        }
        sync_layout(app, state);
        focus_chrome_webview(app);
        state.emit_state_and_persist(app);
    }
    Ok(())
}

pub fn sleep_tab(app: &AppHandle, state: &Arc<AppState>, tab_id: &str) -> Result<(), String> {
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    if active_id.as_deref() == Some(tab_id) {
        return Ok(());
    }
    let label = webview_label_for_tab(tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.close();
    }
    if let Ok(mut live) = state.live_webviews.write() {
        live.remove(tab_id);
    }
    if let Ok(mut tabs) = state.tabs.write() {
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            if !omnibox::is_internal_url(&t.url) {
                t.is_sleeping = true;
                t.is_loading = false;
            }
        }
    }
    state.emit_state(app);
    Ok(())
}

pub fn sleep_all_background_tabs(app: &AppHandle, state: &Arc<AppState>) -> usize {
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let targets: Vec<String> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| {
                    active_id.as_deref() != Some(t.id.as_str())
                        && !t.is_pinned
                        && !t.is_sleeping
                        && !omnibox::is_internal_url(&t.url)
                })
                .map(|t| t.id.clone())
                .collect()
        })
        .unwrap_or_default();

    let count = targets.len();
    for tid in targets {
        let _ = sleep_tab(app, state, &tid);
    }
    count
}

pub fn enforce_webview_budget(app: &AppHandle, state: &Arc<AppState>) {
    let max_live = state
        .settings
        .read()
        .map(|s| s.max_active_webviews.max(2))
        .unwrap_or(12);
    let live_count = state.live_webviews.read().map(|g| g.len()).unwrap_or(0);
    if live_count <= max_live {
        return;
    }

    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let live_set = state
        .live_webviews
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let mut candidates: Vec<(String, i64)> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| {
                    live_set.contains(&t.id)
                        && active_id.as_deref() != Some(t.id.as_str())
                        && !t.is_pinned
                })
                .map(|t| (t.id.clone(), t.last_active_ts))
                .collect()
        })
        .unwrap_or_default();

    candidates.sort_by_key(|(_, ts)| *ts);
    let to_sleep = live_count.saturating_sub(max_live);
    for (tid, _) in candidates.into_iter().take(to_sleep) {
        let _ = sleep_tab(app, state, &tid);
    }
}

pub fn run_memory_saver_sweep(app: &AppHandle, state: &Arc<AppState>) {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    if !cfg.memory_saver_enabled || cfg.memory_saver_minutes == 0 {
        return;
    }
    let cutoff = Utc::now().timestamp() - (cfg.memory_saver_minutes as i64 * 60);
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let live_set = state
        .live_webviews
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();

    let expired: Vec<String> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| {
                    live_set.contains(&t.id)
                        && active_id.as_deref() != Some(t.id.as_str())
                        && !t.is_pinned
                        && !t.is_sleeping
                        && t.last_active_ts < cutoff
                })
                .map(|t| t.id.clone())
                .collect()
        })
        .unwrap_or_default();

    for tid in expired {
        let _ = sleep_tab(app, state, &tid);
    }
}

pub fn navigate_history_step(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    delta: isize,
) -> Result<(), String> {
    let target_url = {
        let mut map = state.tab_history.write().map_err(|e| e.to_string())?;
        let Some((urls, idx)) = map.get_mut(tab_id) else {
            return Ok(());
        };
        let next = (*idx as isize) + delta;
        if next < 0 || (next as usize) >= urls.len() {
            return Ok(());
        }
        *idx = next as usize;
        let can_back = *idx > 0;
        let can_fwd = *idx + 1 < urls.len();
        let url = urls[*idx].clone();
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                t.can_go_back = can_back;
                t.can_go_forward = can_fwd;
                t.url = url.clone();
                t.title = if omnibox::is_internal_url(&url) {
                    omnibox::internal_page_title(&url)
                } else {
                    extract_host(&url).unwrap_or_else(|| url.clone())
                };
                t.favicon = omnibox::favicon_url_for(&url);
            }
        }
        url
    };

    if !omnibox::is_internal_url(&target_url) {
        if let Ok(mut pending) = state.history_nav_pending.write() {
            pending.insert(tab_id.to_string());
        }
    }

    let label = webview_label_for_tab(tab_id);
    if omnibox::is_internal_url(&target_url) {
        if let Some(wv) = app.get_webview(&label) {
            let _ = wv.hide();
        }
    } else if let Some(wv) = app.get_webview(&label) {
        let parsed = Url::parse(&target_url).map_err(|e| e.to_string())?;
        wv.navigate(parsed).map_err(|e| e.to_string())?;
    } else {
        let tab = state
            .tabs
            .read()
            .ok()
            .and_then(|tabs| tabs.iter().find(|t| t.id == tab_id).cloned());
        if let Some(t) = tab {
            ensure_tab_webview(app, state, &t.id, &target_url, t.is_incognito, t.zoom)?;
        }
    }

    sync_layout(app, state);
    state.emit_state(app);
    Ok(())
}

pub fn restore_startup_tabs(app: &AppHandle, state: &Arc<AppState>) {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    match cfg.startup_mode.as_str() {
        "restore" => {
            if let Some(session) = state.storage.load_session() {
                if !session.tabs.is_empty() {
                    if let Ok(mut g) = state.groups.write() {
                        *g = session.groups;
                    }
                    let mut created_ids = Vec::new();
                    for (i, st) in session.tabs.iter().enumerate() {
                        let is_active = i == session.active_index;
                        if is_active {
                            if let Ok(tab) = create_tab(
                                app,
                                state,
                                Some(st.url.clone()),
                                false,
                                true,
                                st.group_id.clone(),
                            ) {
                                if st.is_pinned {
                                    if let Ok(mut tabs) = state.tabs.write() {
                                        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab.id) {
                                            t.is_pinned = true;
                                        }
                                    }
                                }
                                created_ids.push(tab.id);
                            }
                        } else {
                            let tid = Uuid::new_v4().simple().to_string()[..12].to_string();
                            let sleeping = !omnibox::is_internal_url(&st.url);
                            let tab = TabInfo {
                                id: tid.clone(),
                                title: st.title.clone(),
                                url: st.url.clone(),
                                favicon: omnibox::favicon_url_for(&st.url),
                                is_loading: false,
                                is_pinned: st.is_pinned,
                                is_muted: false,
                                is_incognito: false,
                                is_sleeping: sleeping,
                                group_id: st.group_id.clone(),
                                zoom: cfg.default_zoom,
                                can_go_back: false,
                                can_go_forward: false,
                                blocked_count: 0,
                                last_active_ts: Utc::now().timestamp(),
                            };
                            if let Ok(mut tabs) = state.tabs.write() {
                                tabs.push(tab);
                            }
                            if let Ok(mut hist) = state.tab_history.write() {
                                hist.insert(tid.clone(), (vec![st.url.clone()], 0));
                            }
                            created_ids.push(tid);
                        }
                    }
                    if !created_ids.is_empty() {
                        let target_idx = session.active_index.min(created_ids.len() - 1);
                        let _ = activate_tab(app, state, &created_ids[target_idx]);
                        return;
                    }
                }
            }
            // Start cleanly with 0 tabs showing the Velo Home screen
            sync_layout(app, state);
            focus_chrome_webview(app);
            state.emit_state(app);
        }
        "urls" => {
            let urls: Vec<String> = cfg
                .startup_urls
                .into_iter()
                .filter(|u| !u.trim().is_empty() && u.trim() != "velo://newtab")
                .collect();
            if urls.is_empty() {
                sync_layout(app, state);
                focus_chrome_webview(app);
                state.emit_state(app);
            } else {
                for (i, u) in urls.into_iter().enumerate() {
                    let _ = create_tab(app, state, Some(u), false, i == 0, None);
                }
            }
        }
        _ => {
            sync_layout(app, state);
            focus_chrome_webview(app);
            state.emit_state(app);
        }
    }
}

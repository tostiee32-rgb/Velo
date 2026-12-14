use crate::browser::{self, AppState};
use crate::flow::FlowWsMessage;
use crate::models::{
    Bookmark, BrowserSettings, BrowserStateSnapshot, ChromeExtInstallResult, ChromeImportSummary,
    DefaultBrowserStatus, DownloadItem, FlowItem, GoogleAccountsState, FlowStatus, HistoryEntry, LayoutInsets, OmniboxSuggestion,
    PasswordAuditEntry, SafeBrowsingStatus, SavedLogin, ShieldStatus, SystemStats, TabGroup,
    UblockPopupState,
    TabInfo, Userscript,
};
use crate::omnibox;
use crate::shield::extract_host;
use base64::Engine as _;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

fn require_chrome_webview(webview: &tauri::Webview) -> Result<(), String> {
    if webview.label() != "chrome" {
        return Err("Unauthorized command caller".into());
    }
    Ok(())
}

#[tauri::command]
pub async fn get_browser_state(state: State<'_, Arc<AppState>>) -> Result<BrowserStateSnapshot, String> {
    Ok(state.snapshot())
}

#[tauri::command]
pub async fn set_layout_insets(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    insets: LayoutInsets,
) -> Result<(), String> {
    {
        let mut guard = state.insets.write().map_err(|e| e.to_string())?;
        *guard = insets;
    }
    browser::sync_layout(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn get_system_stats(state: State<'_, Arc<AppState>>) -> Result<SystemStats, String> {
    Ok(state.system_stats())
}

#[tauri::command]
pub async fn create_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: Option<String>,
    incognito: Option<bool>,
    activate: Option<bool>,
    group_id: Option<String>,
) -> Result<TabInfo, String> {
    browser::create_tab(
        &app,
        &state,
        url,
        incognito.unwrap_or(false),
        activate.unwrap_or(true),
        group_id,
    )
}

#[tauri::command]
pub async fn activate_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    browser::activate_tab(&app, &state, &tab_id)
}

#[tauri::command]
pub async fn navigate_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    input: String,
) -> Result<String, String> {
    browser::navigate_tab(&app, &state, &tab_id, &input)
}

#[tauri::command]
pub async fn close_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    browser::close_tab(&app, &state, &tab_id)
}

#[tauri::command]
pub async fn close_other_tabs(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    keep_tab_id: String,
) -> Result<(), String> {
    let to_close: Vec<String> = state
        .tabs
        .read()
        .map(|tabs| {
            tabs.iter()
                .filter(|t| t.id != keep_tab_id && !t.is_pinned)
                .map(|t| t.id.clone())
                .collect()
        })
        .unwrap_or_default();
    for tid in to_close {
        let _ = browser::close_tab(&app, &state, &tid);
    }
    Ok(())
}

#[tauri::command]
pub async fn close_tabs_to_right(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    let to_close: Vec<String> = state
        .tabs
        .read()
        .map(|tabs| {
            if let Some(pos) = tabs.iter().position(|t| t.id == tab_id) {
                tabs[pos + 1..]
                    .iter()
                    .filter(|t| !t.is_pinned)
                    .map(|t| t.id.clone())
                    .collect()
            } else {
                vec![]
            }
        })
        .unwrap_or_default();
    for tid in to_close {
        let _ = browser::close_tab(&app, &state, &tid);
    }
    Ok(())
}

#[tauri::command]
pub async fn duplicate_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<TabInfo, String> {
    let tab = state
        .tabs
        .read()
        .map_err(|e| e.to_string())?
        .iter()
        .find(|t| t.id == tab_id)
        .cloned()
        .ok_or_else(|| "Tab not found".to_string())?;
    browser::create_tab(
        &app,
        &state,
        Some(tab.url),
        tab.is_incognito,
        true,
        tab.group_id,
    )
}

pub fn reopen_closed_tab_core(
    app: &AppHandle,
    state: &Arc<AppState>,
) -> Result<Option<TabInfo>, String> {
    let closed = {
        let mut stack = state.closed_tabs.write().map_err(|e| e.to_string())?;
        stack.pop()
    };
    if let Some(ct) = closed {
        let tab = browser::create_tab(app, state, Some(ct.url), false, true, ct.group_id)?;
        if ct.is_pinned {
            if let Ok(mut tabs) = state.tabs.write() {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == tab.id) {
                    t.is_pinned = true;
                }
            }
            state.emit_state(app);
        }
        return Ok(Some(tab));
    }
    Ok(None)
}

#[tauri::command]
pub async fn reopen_closed_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<TabInfo>, String> {
    reopen_closed_tab_core(&app, &state)
}

#[tauri::command]
pub async fn reorder_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    target_index: usize,
) -> Result<(), String> {
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(from) = tabs.iter().position(|t| t.id == tab_id) {
            let item = tabs.remove(from);
            let idx = target_index.min(tabs.len());
            tabs.insert(idx, item);
        }
    }
    state.emit_state(&app);
    Ok(())
}

#[tauri::command]
pub async fn toggle_pin_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(pos) = tabs.iter().position(|t| t.id == tab_id) {
            let mut tab = tabs.remove(pos);
            tab.is_pinned = !tab.is_pinned;
            let pin_end = tabs.iter().take_while(|t| t.is_pinned).count();
            tabs.insert(pin_end, tab);
        }
    }
    state.emit_state(&app);
    Ok(())
}

#[tauri::command]
pub async fn toggle_mute_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    let mut new_muted = false;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.is_muted = !t.is_muted;
            new_muted = t.is_muted;
        }
    }
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let js = format!(
            "document.querySelectorAll('audio,video').forEach(m => {{ m.muted = {}; }});",
            if new_muted { "true" } else { "false" }
        );
        let _ = wv.eval(&js);
    }
    state.emit_state(&app);
    Ok(())
}

#[tauri::command]
pub async fn sleep_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    browser::sleep_tab(&app, &state, &tab_id)
}

#[tauri::command]
pub async fn sleep_all_background_tabs(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<usize, String> {
    Ok(browser::sleep_all_background_tabs(&app, &state))
}

#[tauri::command]
pub async fn go_back(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    browser::navigate_history_step(&app, &state, &tab_id, -1)
}

#[tauri::command]
pub async fn go_forward(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    browser::navigate_history_step(&app, &state, &tab_id, 1)
}

pub fn reload_tab_core(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
) -> Result<(), String> {
    let label = browser::webview_label_for_tab(tab_id);
    if let Some(wv) = app.get_webview(&label) {
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                t.is_loading = true;
            }
        }
        state.emit_state(app);
        let _ = wv.eval("window.__veloSaveScrollForReload && window.__veloSaveScrollForReload();");
        let _ = wv.reload();
    } else {
        let url = state
            .tabs
            .read()
            .ok()
            .and_then(|tabs| tabs.iter().find(|t| t.id == tab_id).map(|t| t.url.clone()));
        if let Some(u) = url {
            if omnibox::is_internal_url(&u) {
                if let Ok(mut tabs) = state.tabs.write() {
                    if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
                        t.is_loading = false;
                    }
                }
                state.emit_state(app);
                let _ = app.emit_to("chrome", "ui:reload_internal", tab_id.to_string());
            } else {
                let _ = browser::navigate_tab(app, state, tab_id, &u);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn reload_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    reload_tab_core(&app, &state, &tab_id)
}

#[tauri::command]
pub async fn stop_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.eval("window.stop();");
    }
    if let Ok(mut tabs) = state.tabs.write() {
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.is_loading = false;
        }
    }
    state.emit_state(&app);
    Ok(())
}

pub fn set_tab_zoom_core(
    app: &AppHandle,
    state: &Arc<AppState>,
    tab_id: &str,
    zoom: f64,
) -> Result<f64, String> {
    let clamped = (zoom * 100.0).round().clamp(30.0, 300.0) / 100.0;
    let mut host_opt = None;
    let mut is_incognito = false;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.zoom = clamped;
            is_incognito = t.is_incognito;
            host_opt = extract_host(&t.url);
        }
    }
    if !is_incognito {
        if let Some(host) = host_opt {
            let _ = state.storage.set_domain_zoom(&host, clamped);
        }
    }
    let label = browser::webview_label_for_tab(tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.set_zoom(clamped);
    }
    state.emit_state(app);
    Ok(clamped)
}

#[tauri::command]
pub async fn set_tab_zoom(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    zoom: f64,
) -> Result<f64, String> {
    set_tab_zoom_core(&app, &state, &tab_id, zoom)
}

#[tauri::command]
pub async fn find_in_tab(
    app: AppHandle,
    tab_id: String,
    query: String,
    backwards: Option<bool>,
) -> Result<(), String> {
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let q_json = serde_json::to_string(&query).unwrap_or_else(|_| "\"\"".into());
        let back = if backwards.unwrap_or(false) { "true" } else { "false" };
        let js = format!(
            "try {{ window.find({q}, false, {back}, true, false, false, false); }} catch(_){{}}",
            q = q_json,
            back = back
        );
        let _ = wv.eval(&js);
    }
    Ok(())
}

#[tauri::command]
pub async fn print_tab(app: AppHandle, tab_id: String) -> Result<(), String> {
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.eval("window.print();");
    }
    Ok(())
}

#[tauri::command]
pub async fn toggle_devtools(app: AppHandle, tab_id: Option<String>) -> Result<(), String> {
    let target = tab_id
        .as_deref()
        .map(browser::webview_label_for_tab)
        .unwrap_or_else(|| "chrome".into());
    if let Some(wv) = app.get_webview(&target).or_else(|| app.get_webview("chrome")) {
        if wv.is_devtools_open() {
            wv.close_devtools();
        } else {
            wv.open_devtools();
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn create_tab_group(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    name: String,
    color: String,
    tab_id: Option<String>,
) -> Result<TabGroup, String> {
    let grp = TabGroup {
        id: Uuid::new_v4().simple().to_string()[..8].to_string(),
        name: if name.trim().is_empty() {
            "Group".into()
        } else {
            name.trim().to_string()
        },
        color,
        collapsed: false,
    };
    {
        let mut groups = state.groups.write().map_err(|e| e.to_string())?;
        groups.push(grp.clone());
    }
    if let Some(tid) = tab_id {
        if let Ok(mut tabs) = state.tabs.write() {
            if let Some(t) = tabs.iter_mut().find(|t| t.id == tid) {
                t.group_id = Some(grp.id.clone());
            }
        }
    }
    state.emit_state(&app);
    Ok(grp)
}

#[tauri::command]
pub async fn update_tab_group(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
    name: Option<String>,
    color: Option<String>,
    collapsed: Option<bool>,
) -> Result<(), String> {
    {
        let mut groups = state.groups.write().map_err(|e| e.to_string())?;
        if let Some(g) = groups.iter_mut().find(|g| g.id == group_id) {
            if let Some(n) = name {
                g.name = n;
            }
            if let Some(c) = color {
                g.color = c;
            }
            if let Some(col) = collapsed {
                g.collapsed = col;
            }
        }
    }
    state.emit_state(&app);
    Ok(())
}

#[tauri::command]
pub async fn delete_tab_group(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    group_id: String,
) -> Result<(), String> {
    {
        let mut groups = state.groups.write().map_err(|e| e.to_string())?;
        groups.retain(|g| g.id != group_id);
    }
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        for t in tabs.iter_mut() {
            if t.group_id.as_deref() == Some(group_id.as_str()) {
                t.group_id = None;
            }
        }
    }
    state.emit_state(&app);
    Ok(())
}

#[tauri::command]
pub async fn assign_tab_group(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    group_id: Option<String>,
) -> Result<(), String> {
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.group_id = group_id;
        }
    }
    state.emit_state(&app);
    Ok(())
}

#[tauri::command]
pub async fn get_omnibox_suggestions(
    state: State<'_, Arc<AppState>>,
    query: String,
    include_remote: Option<bool>,
) -> Result<Vec<OmniboxSuggestion>, String> {
    let settings = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let tabs = state.tabs.read().map(|g| g.clone()).unwrap_or_default();
    let bookmarks = state.storage.get_bookmarks().unwrap_or_default();
    let history = state.storage.get_history(&query, 20).unwrap_or_default();

    let mut local = omnibox::build_local_suggestions(&query, &tabs, &bookmarks, &history, &settings);

    if include_remote.unwrap_or(true) {
        let remote = omnibox::fetch_remote_suggestions(&query, &settings).await;
        for r in remote {
            if !local.iter().any(|l| l.title.eq_ignore_ascii_case(&r.title)) {
                local.push(r);
            }
        }
    }
    local.truncate(10);
    Ok(local)
}

#[tauri::command]
pub async fn get_settings(state: State<'_, Arc<AppState>>) -> Result<BrowserSettings, String> {
    Ok(state.settings.read().map(|g| g.clone()).unwrap_or_default())
}

#[tauri::command]
pub async fn update_settings(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    mut settings: BrowserSettings,
) -> Result<BrowserSettings, String> {
    require_chrome_webview(&webview)?;
    let prev = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    settings.user_agent_override = settings
        .user_agent_override
        .chars()
        .filter(|c| !c.is_control())
        .take(256)
        .collect::<String>()
        .trim()
        .to_string();
    settings.default_zoom = settings.default_zoom.clamp(0.5, 2.5);
    settings.max_active_webviews = settings.max_active_webviews.clamp(2, 16);
    settings.memory_saver_minutes = settings.memory_saver_minutes.clamp(1, 240);
    settings.flow_max_upload_mb = settings.flow_max_upload_mb.clamp(1, 19);
    let dl_trim = settings.download_dir.trim();
    if dl_trim.is_empty() || std::path::Path::new(dl_trim).parent().is_none() {
        settings.download_dir = prev.download_dir.clone();
    }
    state.storage.save_settings(&settings)?;
    {
        let mut guard = state.settings.write().map_err(|e| e.to_string())?;
        *guard = settings.clone();
    }

    let whitelist = state.storage.get_shield_whitelist().unwrap_or_default();
    if let Ok(mut sh) = state.shield.write() {
        sh.update_rules(&settings.custom_blocklist, &whitelist);
    }

    state.flow.state.update_settings(&settings);
    let flow_restart = prev.flow_enabled != settings.flow_enabled
        || prev.flow_remote_relay_url != settings.flow_remote_relay_url;
    if flow_restart {
        if settings.flow_enabled {
            let _ = state
                .flow
                .configure_cloud_relay(settings.flow_remote_relay_url.clone())
                .await;
        } else {
            state.flow.stop_cloud_relay().await;
        }
    }

    if prev.use_system_titlebar != settings.use_system_titlebar {
        if let Some(win) = app.get_window("main") {
            let _ = win.set_decorations(settings.use_system_titlebar);
        }
    }

    let _ = app.emit_to("chrome", "settings:updated", &settings);
    let _ = app.emit_to("gemini-bar", "gemini:bar_state", browser::gemini_bar_state_json(&state));
    if flow_restart {
        let _ = app.emit_to("chrome", "flow:updated", &serde_json::json!({"event": "restarted"}));
    }
    Ok(settings)
}

#[tauri::command]
pub async fn reset_settings(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<BrowserSettings, String> {
    require_chrome_webview(&webview)?;
    let defaults = BrowserSettings::default();
    update_settings(webview, app, state, defaults).await
}

#[tauri::command]
pub async fn get_history(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
    limit: Option<usize>,
) -> Result<Vec<HistoryEntry>, String> {
    state
        .storage
        .get_history(query.as_deref().unwrap_or(""), limit.unwrap_or(200))
}

#[tauri::command]
pub async fn delete_history_entry(
    state: State<'_, Arc<AppState>>,
    id: i64,
) -> Result<(), String> {
    state.storage.delete_history_entry(id)
}

#[tauri::command]
pub async fn clear_browsing_data(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    range: String,
    clear_history: bool,
    clear_downloads: bool,
) -> Result<usize, String> {
    require_chrome_webview(&webview)?;
    let mut count = 0;
    if clear_history {
        count += state.storage.clear_history(&range)?;
    }
    if clear_downloads {
        let active_ids: Vec<String> = state
            .active_downloads
            .read()
            .map(|m| m.keys().cloned().collect())
            .unwrap_or_default();
        state.storage.clear_downloads_except(&active_ids)?;
    }
    Ok(count)
}

#[tauri::command]
pub async fn get_bookmarks(state: State<'_, Arc<AppState>>) -> Result<Vec<Bookmark>, String> {
    state.storage.get_bookmarks()
}

#[tauri::command]
pub async fn add_bookmark(
    state: State<'_, Arc<AppState>>,
    title: String,
    url: String,
    folder: Option<String>,
) -> Result<Bookmark, String> {
    state
        .storage
        .add_bookmark(&title, &url, folder.as_deref().unwrap_or("Bookmarks Bar"))
}

#[tauri::command]
pub async fn update_bookmark(
    state: State<'_, Arc<AppState>>,
    id: String,
    title: String,
    url: String,
    folder: String,
) -> Result<(), String> {
    state.storage.update_bookmark(&id, &title, &url, &folder)
}

#[tauri::command]
pub async fn delete_bookmark(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.storage.delete_bookmark(&id)
}

#[tauri::command]
pub async fn delete_bookmark_by_url(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<(), String> {
    state.storage.delete_bookmark_by_url(&url)
}

#[tauri::command]
pub async fn clear_bookmarks_folder(
    state: State<'_, Arc<AppState>>,
    folder: String,
) -> Result<usize, String> {
    state.storage.clear_bookmarks_folder(&folder)
}

#[tauri::command]
pub async fn import_bookmarks_html(
    state: State<'_, Arc<AppState>>,
    html: String,
) -> Result<usize, String> {
    state.storage.import_bookmarks_html(&html)
}

#[tauri::command]
pub async fn export_bookmarks_html(state: State<'_, Arc<AppState>>) -> Result<String, String> {
    let bms = state.storage.get_bookmarks()?;
    Ok(omnibox::export_bookmarks_html(&bms))
}

#[tauri::command]
pub async fn get_downloads(state: State<'_, Arc<AppState>>) -> Result<Vec<DownloadItem>, String> {
    state.storage.get_downloads()
}

#[tauri::command]
pub async fn clear_downloads(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    let active_ids: Vec<String> = state
        .active_downloads
        .read()
        .map(|m| m.keys().cloned().collect())
        .unwrap_or_default();
    state.storage.clear_downloads_except(&active_ids)
}

pub fn is_dangerous_executable(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "exe" | "msi" | "bat" | "cmd" | "ps1" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "wsh"
            | "scr" | "com" | "pif" | "hta" | "cpl" | "reg" | "sh" | "command" | "app"
            | "lnk" | "url" | "iso" | "img" | "jar" | "cab" | "appimage" | "dmg" | "pkg"
            | "deb" | "rpm" | "msc" | "inf" | "gadget" | "desktop"
    )
}

pub fn open_path_core(
    state: &Arc<AppState>,
    path: &str,
    reveal_parent: bool,
) -> Result<(), String> {
    let canon = std::fs::canonicalize(&path).map_err(|_| "Path does not exist".to_string())?;
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();

    let allowed_roots = [
        std::path::PathBuf::from(&cfg.download_dir),
        state.storage.flow_files_dir.clone(),
    ];
    let is_allowed = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|r| canon.starts_with(&r))
            .unwrap_or(false)
    });
    if !is_allowed {
        return Err("Refused to open path outside Downloads or Flow files folders".into());
    }

    let must_reveal = reveal_parent || (canon.is_file() && is_dangerous_executable(&canon));
    #[cfg(target_os = "windows")]
    {
        let clean_str = canon
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
            .to_string();
        if must_reveal && canon.is_file() {
            let arg = format!("/select,{}", clean_str);
            return std::process::Command::new("explorer.exe")
                .arg(arg)
                .spawn()
                .map(|_| ())
                .map_err(|e| format!("Failed to reveal file in Explorer: {}", e));
        }
        let target_str = if must_reveal {
            std::path::Path::new(&clean_str)
                .parent()
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or(clean_str)
        } else {
            clean_str
        };
        return open::that(&target_str).map_err(|e| format!("Failed to open path: {}", e));
    }
    #[cfg(not(target_os = "windows"))]
    {
        let target = if must_reveal {
            canon.parent().unwrap_or(&canon).to_path_buf()
        } else {
            canon
        };
        open::that(target).map_err(|e| format!("Failed to open path: {}", e))
    }
}

#[tauri::command]
pub async fn open_path(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    path: String,
    reveal_parent: Option<bool>,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    open_path_core(&state, &path, reveal_parent.unwrap_or(false))
}

#[tauri::command]
pub async fn open_or_redownload(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<String, String> {
    require_chrome_webview(&webview)?;
    browser::open_or_redownload_item(&app, &state, &id)
}

#[tauri::command]
pub async fn get_shield_whitelist(state: State<'_, Arc<AppState>>) -> Result<Vec<String>, String> {
    state.storage.get_shield_whitelist()
}

#[tauri::command]
pub async fn set_shield_whitelist(
    state: State<'_, Arc<AppState>>,
    host: String,
    whitelisted: bool,
) -> Result<Vec<String>, String> {
    state.storage.set_shield_whitelist(&host, whitelisted)?;
    let list = state.storage.get_shield_whitelist()?;
    let custom = state
        .settings
        .read()
        .map(|s| s.custom_blocklist.clone())
        .unwrap_or_default();
    if let Ok(mut sh) = state.shield.write() {
        sh.update_rules(&custom, &list);
    }
    Ok(list)
}

#[tauri::command]
pub async fn get_userscripts(state: State<'_, Arc<AppState>>) -> Result<Vec<Userscript>, String> {
    state.storage.get_userscripts()
}

#[tauri::command]
pub async fn save_userscript(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    script: Userscript,
) -> Result<Userscript, String> {
    require_chrome_webview(&webview)?;
    let saved = state.storage.save_userscript(&script)?;
    state.refresh_userscripts_cache();
    let _ = app.emit_to("chrome", "extensions:updated", true);
    Ok(saved)
}

#[tauri::command]
pub async fn toggle_userscript(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    state.storage.toggle_userscript(&id, enabled)?;
    state.refresh_userscripts_cache();
    if id == browser::UBOL_EXT_KEY && browser::is_native_ubol_installed(&state) {
        let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
        let synced = browser::sync_native_ubol_profile(&app, &state, false, false, active_id.clone());
        if !synced {
            if let Some(tid) = active_id {
                let _ = browser::recreate_tab_webview_for_reload(&app, &state, &tid);
            }
        }
    }
    let _ = app.emit_to("chrome", "extensions:updated", true);
    browser::emit_ublock_popup_state_if_visible(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn delete_userscript(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    state.storage.delete_userscript(&id)?;
    state.refresh_userscripts_cache();
    if id == browser::UBOL_EXT_KEY {
        let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
        let _ = browser::sync_native_ubol_profile(&app, &state, true, false, active_id);
        let dir = browser::native_ubol_dir(&state);
        if dir.exists() {
            let _ = std::fs::remove_dir_all(&dir);
        }
        let id_file = browser::native_extensions_root(&state).join("ubol_runtime_id.txt");
        if id_file.exists() {
            let _ = std::fs::remove_file(&id_file);
        }
        if let Ok(mut g) = state.native_ubol_webview_id.write() {
            *g = None;
        }
    }
    let _ = app.emit_to("chrome", "extensions:updated", true);
    Ok(())
}

#[tauri::command]
pub async fn get_flow_status(state: State<'_, Arc<AppState>>) -> Result<FlowStatus, String> {
    Ok(state.flow.status())
}

#[tauri::command]
pub async fn reset_flow_cloud_key(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<FlowStatus, String> {
    require_chrome_webview(&webview)?;
    state.flow.reset_pairing_key().await?;
    let _ = app.emit_to("chrome", "flow:updated", &serde_json::json!({"event": "cloud_updated"}));
    Ok(state.flow.status())
}

#[tauri::command]
pub async fn get_flow_items(state: State<'_, Arc<AppState>>) -> Result<Vec<FlowItem>, String> {
    state.storage.get_flow_items(200)
}

#[tauri::command]
pub async fn send_flow_text(
    state: State<'_, Arc<AppState>>,
    content: String,
    title: Option<String>,
) -> Result<FlowItem, String> {
    let device_name = state
        .settings
        .read()
        .map(|s| s.flow_device_name.clone())
        .unwrap_or_else(|_| "Velo Desktop".into());
    let item = state
        .flow
        .state
        .create_text_item(content, title, device_name, false)?;
    state.flow.push_item_to_cloud_bg(item.clone());
    Ok(item)
}

#[tauri::command]
pub async fn send_flow_file_base64(
    state: State<'_, Arc<AppState>>,
    filename: String,
    data_base64: String,
) -> Result<FlowItem, String> {
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim())
        .map_err(|e| format!("Invalid base64 payload: {}", e))?;
    let device_name = state
        .settings
        .read()
        .map(|s| s.flow_device_name.clone())
        .unwrap_or_else(|_| "Velo Desktop".into());
    let item = state
        .flow
        .state
        .save_uploaded_bytes(&filename, &bytes, device_name)?;
    state.flow.push_item_to_cloud_bg(item.clone());
    Ok(item)
}

#[tauri::command]
pub async fn begin_flow_file_upload(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    filename: String,
    total_size: u64,
) -> Result<String, String> {
    require_chrome_webview(&webview)?;
    let device_name = state
        .settings
        .read()
        .map(|s| s.flow_device_name.clone())
        .unwrap_or_else(|_| "Velo Desktop".into());
    state
        .flow
        .state
        .begin_file_upload(&filename, total_size, device_name)
}

#[tauri::command]
pub async fn append_flow_file_chunk(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    upload_id: String,
    data_base64: String,
) -> Result<u64, String> {
    require_chrome_webview(&webview)?;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data_base64.trim())
        .map_err(|e| format!("Invalid base64 chunk: {}", e))?;
    state.flow.state.append_file_upload_chunk(&upload_id, &bytes)
}

#[tauri::command]
pub async fn finish_flow_file_upload(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    upload_id: String,
) -> Result<FlowItem, String> {
    require_chrome_webview(&webview)?;
    let item = state.flow.state.finish_file_upload(&upload_id)?;
    state.flow.push_item_to_cloud_bg(item.clone());
    Ok(item)
}

#[tauri::command]
pub async fn cancel_flow_file_upload(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    upload_id: String,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    state.flow.state.cancel_file_upload(&upload_id);
    Ok(())
}

#[tauri::command]
pub async fn download_flow_item(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<String, String> {
    require_chrome_webview(&webview)?;
    let item = state
        .storage
        .get_flow_item_by_id(&id)?
        .ok_or_else(|| "Flow item not found".to_string())?;

    let base_dir = std::fs::canonicalize(&state.storage.flow_files_dir)
        .map_err(|e| format!("Flow dir unavailable: {}", e))?;

    let src_path = if let Some(ref fp) = item.file_path {
        match std::fs::canonicalize(fp) {
            Ok(canon) if canon.starts_with(&base_dir) && canon.is_file() => canon,
            _ => state.flow.download_cloud_file_for_item(&item).await?,
        }
    } else {
        state.flow.download_cloud_file_for_item(&item).await?
    };

    let dl_dir_str = state
        .settings
        .read()
        .map(|s| s.download_dir.clone())
        .unwrap_or_default();
    let dl_dir = if !dl_dir_str.trim().is_empty() {
        std::path::PathBuf::from(dl_dir_str)
    } else {
        dirs::download_dir().unwrap_or_else(|| std::path::PathBuf::from("."))
    };
    tokio::fs::create_dir_all(&dl_dir)
        .await
        .map_err(|e| format!("Failed to prepare Downloads folder: {}", e))?;

    let orig_name = item
        .file_name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .or_else(|| src_path.file_name().and_then(|n| n.to_str()))
        .unwrap_or("flow_file.bin");
    let dest = crate::flow::unique_download_path(&dl_dir, orig_name);
    let copied = tokio::fs::copy(&src_path, &dest)
        .await
        .map_err(|e| format!("Failed to save file to Downloads: {}", e))?;
    crate::safebrowsing::apply_mark_of_the_web(&dest, "velo-flow://cloud-relay");

    let now = chrono::Utc::now().timestamp();
    let saved_name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(orig_name)
        .to_string();
    let dest_str = dest.to_string_lossy().to_string();
    let dl_record = DownloadItem {
        id: format!("flow-dl-{}", uuid::Uuid::new_v4()),
        filename: saved_name,
        url: format!("velo://flow/{}", item.id),
        path: dest_str.clone(),
        status: "completed".into(),
        size_bytes: copied,
        started_at: now,
        finished_at: Some(now),
    };
    let _ = state.storage.upsert_download(&dl_record);
    let _ = app.emit_to("chrome", "downloads:updated", true);
    Ok(dest_str)
}

#[tauri::command]
pub async fn get_flow_file_data_url(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<String, String> {
    let item = state
        .storage
        .get_flow_item_by_id(&id)?
        .ok_or_else(|| "Flow item not found".to_string())?;
    let path = item
        .file_path
        .ok_or_else(|| "No file attached".to_string())?;
    let base_dir = std::fs::canonicalize(&state.storage.flow_files_dir)
        .map_err(|e| format!("Flow dir unavailable: {}", e))?;
    let canon = std::fs::canonicalize(&path).map_err(|_| "File missing on disk".to_string())?;
    if !canon.starts_with(&base_dir) {
        return Err("Invalid Flow file path".into());
    }
    let mime = item
        .mime_type
        .unwrap_or_else(|| "application/octet-stream".into())
        .to_ascii_lowercase();
    if !matches!(
        mime.as_str(),
        "image/png" | "image/jpeg" | "image/jpg" | "image/gif" | "image/webp" | "image/avif"
    ) {
        return Err("Inline preview is only supported for safe raster images".into());
    }
    let bytes = std::fs::read(&canon).map_err(|e| e.to_string())?;
    let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(format!("data:{};base64,{}", mime, b64))
}

#[tauri::command]
pub async fn toggle_pin_flow_item(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<bool, String> {
    let pinned = state.storage.toggle_pin_flow_item(&id)?;
    state.flow.push_pin_to_cloud_bg(id.clone());
    state
        .flow
        .state
        .broadcast_and_notify(FlowWsMessage::ItemPinned { id, pinned }, None);
    Ok(pinned)
}

#[tauri::command]
pub async fn delete_flow_item(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.storage.delete_flow_item(&id)?;
    state.flow.push_delete_to_cloud_bg(id.clone());
    state
        .flow
        .state
        .broadcast_and_notify(FlowWsMessage::ItemDeleted { id }, None);
    Ok(())
}

#[tauri::command]
pub async fn clear_flow_items(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.storage.clear_flow_items()?;
    state.flow.push_clear_to_cloud_bg();
    state
        .flow
        .state
        .broadcast_and_notify(FlowWsMessage::Cleared, None);
    Ok(())
}

#[tauri::command]
pub async fn window_minimize(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_window("main") {
        let _ = win.minimize();
    }
    Ok(())
}

#[tauri::command]
pub async fn window_toggle_maximize(app: AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_window("main") {
        if win.is_maximized().unwrap_or(false) {
            let _ = win.unmaximize();
            return Ok(false);
        } else {
            let _ = win.maximize();
            return Ok(true);
        }
    }
    Ok(false)
}

#[tauri::command]
pub async fn window_start_drag(app: AppHandle) -> Result<(), String> {
    if let Some(win) = app.get_window("main") {
        let _ = win.set_focus();
        let _ = win.start_dragging();
    }
    Ok(())
}

#[tauri::command]
pub async fn window_toggle_fullscreen(app: AppHandle) -> Result<bool, String> {
    if let Some(win) = app.get_window("main") {
        let next = !win.is_fullscreen().unwrap_or(false);
        let _ = win.set_fullscreen(next);
        return Ok(next);
    }
    Ok(false)
}

#[tauri::command]
pub async fn window_close(app: AppHandle, state: State<'_, Arc<AppState>>) -> Result<(), String> {
    crate::browser::save_current_window_bounds(&app, &state);
    state.persist_session();
    if let Some(win) = app.get_window("main") {
        let _ = win.close();
    }
    Ok(())
}


#[tauri::command]
pub async fn get_logins(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
) -> Result<Vec<SavedLogin>, String> {
    require_chrome_webview(&webview)?;
    state.storage.get_logins(query.as_deref().unwrap_or(""))
}

#[tauri::command]
pub async fn save_login(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    login: SavedLogin,
) -> Result<SavedLogin, String> {
    require_chrome_webview(&webview)?;
    state.storage.save_login(&login)
}

#[tauri::command]
pub async fn delete_login(webview: tauri::Webview, state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    state.storage.delete_login(&id)
}

#[tauri::command]
pub async fn import_chrome_passwords_csv(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    csv: String,
) -> Result<usize, String> {
    require_chrome_webview(&webview)?;
    state.storage.import_logins_csv(&csv)
}

#[tauri::command]
pub async fn export_logins_csv(webview: tauri::Webview, state: State<'_, Arc<AppState>>) -> Result<String, String> {
    require_chrome_webview(&webview)?;
    state.storage.export_logins_csv()
}

#[tauri::command]
pub async fn autofill_login_in_tab(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    login_id: String,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    let login = state
        .storage
        .get_login_by_id(&login_id)?
        .ok_or_else(|| "Saved login not found".to_string())?;

    let tab_url = state
        .tabs
        .read()
        .ok()
        .and_then(|tabs| tabs.iter().find(|t| t.id == tab_id).map(|t| t.url.clone()))
        .ok_or_else(|| "Target tab not found".to_string())?;

    // Strict origin & HTTPS check prevents accidental phishing credential leaks
    crate::vault::verify_autofill_target(&login.url, &tab_url)?;

    let label = browser::webview_label_for_tab(&tab_id);
    let Some(wv) = app.get_webview(&label) else {
        return Err("Active tab is not a web page".into());
    };
    let u_json = serde_json::to_string(&login.username).unwrap_or_else(|_| "\"\"".into());
    let p_json = serde_json::to_string(&login.password).unwrap_or_else(|_| "\"\"".into());
    let js = format!(
        r#"(function(){{
  const u = {u}; const p = {p};
  const setVal = (el, val) => {{
    if (!el) return;
    const setter = Object.getOwnPropertyDescriptor(window.HTMLInputElement.prototype, 'value')?.set;
    if (setter) setter.call(el, val); else el.value = val;
    el.dispatchEvent(new Event('input', {{ bubbles: true }}));
    el.dispatchEvent(new Event('change', {{ bubbles: true }}));
  }};
  const passEl = document.querySelector('input[type="password"]:not([disabled])');
  if (passEl && p) setVal(passEl, p);
  const form = passEl?.form || document;
  const userEl = form.querySelector('input[type="email"], input[name*="user" i], input[name*="email" i], input[name*="login" i], input[autocomplete="username"], input[type="text"]:not([disabled])');
  if (userEl && u) setVal(userEl, u);
}})();"#,
        u = u_json,
        p = p_json
    );
    wv.eval(&js).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn audit_saved_logins(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<PasswordAuditEntry>, String> {
    require_chrome_webview(&webview)?;
    let logins = state.storage.get_logins("")?;
    let mut pw_counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for l in &logins {
        if !l.password.is_empty() {
            *pw_counts.entry(l.password.clone()).or_insert(0) += 1;
        }
    }
    let unique_pws: Vec<String> = pw_counts.keys().cloned().collect();
    let breach_map = crate::vault::check_passwords_breached_k_anon(&unique_pws).await;

    let mut out = Vec::with_capacity(logins.len());
    for l in logins {
        let breach_count = breach_map.get(&l.password).copied().flatten();
        let reused_count = pw_counts.get(&l.password).copied().unwrap_or(0);
        let weakness = crate::vault::password_weakness_reason(&l.password);
        out.push(PasswordAuditEntry {
            id: l.id,
            breach_count,
            reused_count,
            weakness,
        });
    }
    Ok(out)
}

#[tauri::command]
pub async fn get_safe_browsing_status(
    state: State<'_, Arc<AppState>>,
) -> Result<SafeBrowsingStatus, String> {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let (malware_domains, phishing_domains, last_updated) = state
        .safe_browsing
        .read()
        .map(|sb| {
            let (m, p) = sb.counts();
            (m, p, sb.last_updated)
        })
        .unwrap_or((0, 0, 0));
    Ok(SafeBrowsingStatus {
        enabled: cfg.safe_browsing_enabled,
        block_dangerous_downloads: cfg.block_dangerous_downloads,
        malware_domains,
        phishing_domains,
        last_updated,
    })
}

#[tauri::command]
pub async fn refresh_safe_browsing_feeds(
    state: State<'_, Arc<AppState>>,
) -> Result<SafeBrowsingStatus, String> {
    let entries = crate::safebrowsing::fetch_live_threat_feeds().await?;
    let ts = state.storage.replace_threat_domains(&entries)?;
    if let Ok(mut sb) = state.safe_browsing.write() {
        sb.load_entries(entries, ts);
    }
    get_safe_browsing_status(state).await
}

#[tauri::command]
pub async fn bypass_safe_browsing_once(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    url: String,
) -> Result<String, String> {
    require_chrome_webview(&webview)?;
    if let Ok(mut sb) = state.safe_browsing.write() {
        sb.allow_bypass_once(&url);
    }
    browser::navigate_tab(&app, &state, &tab_id, &url)
}

#[tauri::command]
pub async fn import_chrome_local_data(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    import_bookmarks: bool,
    import_history: bool,
) -> Result<ChromeImportSummary, String> {
    require_chrome_webview(&webview)?;
    state
        .storage
        .import_chrome_local_data(import_bookmarks, import_history)
}

#[tauri::command]
pub async fn import_chrome_bookmarks_json(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    json: String,
) -> Result<usize, String> {
    require_chrome_webview(&webview)?;
    state.storage.import_chrome_bookmarks_json(&json)
}

pub fn is_public_https_url(raw: &str) -> Result<url::Url, String> {
    let parsed = url::Url::parse(raw.trim()).map_err(|_| "Invalid URL".to_string())?;
    if parsed.scheme() != "https" {
        return Err("Only HTTPS URLs are allowed".into());
    }
    let Some(host) = parsed.host_str() else {
        return Err("URL missing host".into());
    };
    let h = host.trim().trim_matches(['[', ']']).to_ascii_lowercase();
    if h.is_empty()
        || crate::shield::is_local_or_lan_host(&h)
        || h.ends_with(".internal")
        || h.ends_with(".localhost")
    {
        return Err("Blocked request to private or local network host".into());
    }
    if let Ok(ip) = h.parse::<std::net::IpAddr>() {
        let is_non_public = match ip {
            std::net::IpAddr::V4(v4) => {
                v4.is_loopback()
                    || v4.is_private()
                    || v4.is_link_local()
                    || v4.is_broadcast()
                    || v4.is_unspecified()
                    || v4.is_multicast()
                    || (v4.octets()[0] == 100 && (64..=127).contains(&v4.octets()[1]))
            }
            std::net::IpAddr::V6(v6) => {
                v6.is_loopback()
                    || v6.is_unspecified()
                    || v6.is_multicast()
                    || (v6.segments()[0] & 0xfe00) == 0xfc00
                    || (v6.segments()[0] & 0xffc0) == 0xfe80
            }
        };
        if is_non_public {
            return Err("Blocked request to non-public IP address".into());
        }
    }
    Ok(parsed)
}

#[tauri::command]
pub async fn install_userscript_from_url(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<Userscript, String> {
    require_chrome_webview(&webview)?;
    let trimmed = url.trim();
    let parsed_url = is_public_https_url(trimmed)?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("Too many redirects");
            }
            if is_public_https_url(attempt.url().as_str()).is_err() {
                return attempt.error("Blocked redirect to unsafe host");
            }
            attempt.follow()
        }))
        .user_agent("VeloBrowser/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let mut resp = client.get(parsed_url).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Download failed with HTTP {}", resp.status()));
    }
    const MAX_US_BYTES: usize = 2 * 1024 * 1024;
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        if buf.len().saturating_add(chunk.len()) > MAX_US_BYTES {
            return Err("Userscript exceeds 2 MB safety limit".into());
        }
        buf.extend_from_slice(&chunk);
    }
    let body = String::from_utf8(buf).map_err(|_| "Userscript must be valid UTF-8 text".to_string())?;

    let mut name = String::new();
    let mut desc = String::new();
    let mut matches: Vec<String> = Vec::new();

    for line in body.lines().take(120) {
        let l = line.trim();
        if let Some(rest) = l.strip_prefix("//") {
            let r = rest.trim();
            if let Some(v) = r.strip_prefix("@name") {
                if name.is_empty() && !v.starts_with(':') {
                    name = v.trim().to_string();
                }
            } else if let Some(v) = r.strip_prefix("@description") {
                if desc.is_empty() && !v.starts_with(':') {
                    desc = v.trim().to_string();
                }
            } else if let Some(v) = r.strip_prefix("@match").or_else(|| r.strip_prefix("@include")) {
                let pat = v.trim();
                if !pat.is_empty() {
                    matches.push(pat.to_string());
                }
            }
        }
    }

    if name.is_empty() {
        name = trimmed
            .rsplit('/')
            .next()
            .unwrap_or("Imported Script")
            .trim_end_matches(".user.js")
            .to_string();
    }
    if desc.is_empty() {
        desc = format!("Installed from {}", trimmed);
    }
    let match_pattern = if matches.is_empty() {
        "*".to_string()
    } else {
        matches.join(", ")
    };

    let script = Userscript {
        id: String::new(),
        name,
        description: desc,
        match_pattern,
        code: body,
        css: String::new(),
        enabled: true,
        built_in: false,
        icon: String::new(),
    };
    let saved = state.storage.save_userscript(&script)?;
    state.refresh_userscripts_cache();
    Ok(saved)
}


#[tauri::command]
pub async fn focus_chrome_ui(app: AppHandle) -> Result<(), String> {
    browser::focus_chrome_webview(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_search_bar_focused(
    state: State<'_, Arc<AppState>>,
    focused: bool,
) -> Result<(), String> {
    state
        .search_bar_focused
        .store(focused, std::sync::atomic::Ordering::SeqCst);
    Ok(())
}

#[tauri::command]
pub async fn ensure_gemini_panel(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    browser::ensure_gemini_webview(&app, &state)
}

#[tauri::command]
pub async fn reload_gemini_panel(app: AppHandle) -> Result<(), String> {
    if let Some(wv) = app.get_webview("panel-gemini") {
        let _ = wv.eval("location.reload();");
    }
    Ok(())
}

#[tauri::command]
pub async fn get_shield_status(
    state: State<'_, Arc<AppState>>,
) -> Result<ShieldStatus, String> {
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    let (domain_rules_count, last_updated) = state
        .shield
        .read()
        .map(|sh| (sh.total_rules_count(), sh.feed_last_updated))
        .unwrap_or((0, 0));
    Ok(ShieldStatus {
        enabled: cfg.shield_enabled,
        domain_rules_count,
        last_updated,
    })
}

#[tauri::command]
pub async fn refresh_shield_lists(
    state: State<'_, Arc<AppState>>,
) -> Result<ShieldStatus, String> {
    let domains = crate::shield::fetch_live_adblock_lists().await?;
    let ts = state.storage.replace_shield_feed_domains(&domains)?;
    if let Ok(mut sh) = state.shield.write() {
        sh.load_feed_domains(domains, ts);
    }
    get_shield_status(state).await
}

pub fn extract_chrome_extension_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    let is_ext_id = |seg: &str| {
        seg.len() == 32 && seg.bytes().all(|b| (b'a'..=b'p').contains(&b))
    };
    let lower = trimmed.to_ascii_lowercase();
    if is_ext_id(&lower) {
        return Some(lower);
    }
    for seg in lower.split(['/', '?', '&', '=', '#']) {
        if is_ext_id(seg) {
            return Some(seg.to_string());
        }
    }
    None
}

pub fn extract_zip_slice_from_crx(bytes: &[u8]) -> Option<&[u8]> {
    // CRX2/CRX3 files contain a standard PKZip archive starting with PK\x03\x04
    bytes
        .windows(4)
        .position(|w| w == b"PK\x03\x04")
        .map(|idx| &bytes[idx..])
}

fn resolve_locale_msg(raw: &str, messages: &serde_json::Value) -> String {
    if let Some(inner) = raw.strip_prefix("__MSG_").and_then(|x| x.strip_suffix("__")) {
        if let Some(obj) = messages.as_object() {
            if let Some(m) = obj
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(inner))
                .and_then(|(_, v)| v.get("message"))
                .and_then(|v| v.as_str())
            {
                if !m.trim().is_empty() {
                    return m.trim().to_string();
                }
            }
        }
    }
    raw.to_string()
}

fn wrap_extension_with_chrome_shim(ext_id: &str, code: &str) -> String {
    let id_json = serde_json::to_string(ext_id).unwrap_or_else(|_| "\"velo-ext\"".into());
    format!(
        r#"(function(){{
  const __extId = {id};
  const __storeKey = (area) => '__velo_ext_' + __extId + '_' + area;
  const __loadStore = (area) => {{ try {{ return JSON.parse(localStorage.getItem(__storeKey(area)) || '{{}}'); }} catch(_) {{ return {{}}; }} }};
  const __saveStore = (area, obj) => {{ try {{ localStorage.setItem(__storeKey(area), JSON.stringify(obj)); }} catch(_) {{}} }};
  const __mkArea = (area) => ({{
    get(keys, cb) {{
      const all = __loadStore(area);
      let res = {{}};
      if (keys == null) res = all;
      else if (typeof keys === 'string') res = {{ [keys]: all[keys] }};
      else if (Array.isArray(keys)) keys.forEach(k => {{ if (k in all) res[k] = all[k]; }});
      else if (typeof keys === 'object') {{
        for (const [k, defVal] of Object.entries(keys)) res[k] = (k in all) ? all[k] : defVal;
      }}
      if (typeof cb === 'function') cb(res);
      return Promise.resolve(res);
    }},
    set(items, cb) {{
      const all = Object.assign(__loadStore(area), items || {{}});
      __saveStore(area, all);
      if (typeof cb === 'function') cb();
      return Promise.resolve();
    }},
    remove(keys, cb) {{
      const all = __loadStore(area);
      (Array.isArray(keys) ? keys : [keys]).forEach(k => delete all[k]);
      __saveStore(area, all);
      if (typeof cb === 'function') cb();
      return Promise.resolve();
    }},
    clear(cb) {{
      __saveStore(area, {{}});
      if (typeof cb === 'function') cb();
      return Promise.resolve();
    }},
  }});
  const __listeners = [];
  const __shim = {{
    runtime: {{
      id: __extId,
      lastError: null,
      getURL: (p) => String(p || ''),
      getManifest: () => ({{ manifest_version: 3, version: '1.0' }}),
      onMessage: {{
        addListener: (fn) => __listeners.push(fn),
        removeListener: (fn) => {{ const i = __listeners.indexOf(fn); if (i >= 0) __listeners.splice(i, 1); }},
      }},
      sendMessage: (_msg, cb) => {{ if (typeof cb === 'function') cb(undefined); return Promise.resolve(undefined); }},
    }},
    storage: {{
      local: __mkArea('local'),
      sync: __mkArea('sync'),
      session: __mkArea('session'),
      onChanged: {{ addListener: () => {{}}, removeListener: () => {{}} }},
    }},
    i18n: {{
      getMessage: (k) => String(k || ''),
      getUILanguage: () => navigator.language || 'en',
    }},
  }};
  try {{
    (function(chrome, browser){{
{code}
    }})(__shim, __shim);
  }} catch(_) {{}}
}})();"#,
        id = id_json,
        code = code
    )
}

pub async fn download_and_unpack_native_ubol(data_dir: &std::path::Path) -> Result<String, String> {
    let ext_id = browser::UBOL_CHROME_ID;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| e.to_string())?;

    let mut bytes_opt = None;
    for (prod, prod_ver) in [
        ("chromecrx", "134.0.0.0"),
        ("chromiumcrx", "134.0.0.0"),
        ("chromecrx", "131.0.0.0"),
    ] {
        let crx_url = format!(
            "https://{}/service/update2/crx?response=redirect&os=win&arch=x64&os_arch=x86_64&nacl_arch=x86-64&prod={}&prodchannel=unknown&prodversion={}&acceptformat=crx2,crx3&x=id%3D{}%26uc",
            "clients2.google.com", prod, prod_ver, ext_id
        );
        if let Ok(resp) = client.get(&crx_url).send().await {
            if resp.status().is_success() {
                if let Ok(b) = resp.bytes().await {
                    if !b.is_empty() && extract_zip_slice_from_crx(&b).is_some() {
                        bytes_opt = Some(b);
                        break;
                    }
                }
            }
        }
    }

    let Some(bytes) = bytes_opt else {
        return Err("Could not download uBlock Origin Lite CRX package from Chrome Web Store.".into());
    };
    if bytes.len() > 35 * 1024 * 1024 {
        return Err("uBlock Origin Lite package exceeds 35 MB safety limit.".into());
    }
    let Some(zip_bytes) = extract_zip_slice_from_crx(&bytes) else {
        return Err("Invalid CRX payload returned for uBlock Origin Lite.".into());
    };

    let root = data_dir.join("native-extensions");
    std::fs::create_dir_all(&root).map_err(|e| format!("Failed to create extensions folder: {}", e))?;
    let staging = root.join("ubol.staging");
    let target = root.join("ubol");
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    std::fs::create_dir_all(&staging).map_err(|e| format!("Failed to create staging folder: {}", e))?;

    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid uBOL archive: {}", e))?;
    if archive.len() > 3000 {
        let _ = std::fs::remove_dir_all(&staging);
        return Err("uBOL archive contains too many entries".into());
    }

    let mut total_unpacked: u64 = 0;
    const MAX_UNPACKED_BYTES: u64 = 64 * 1024 * 1024;

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| format!("Zip read error: {}", e))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = staging.join(&rel_path);
        if entry.is_dir() {
            let _ = std::fs::create_dir_all(&out_path);
            continue;
        }
        if let Some(parent) = out_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let mut buf = Vec::new();
        use std::io::Read;
        let max_entry = MAX_UNPACKED_BYTES.saturating_sub(total_unpacked);
        (&mut entry)
            .take(max_entry + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("Failed extracting {:?}: {}", rel_path, e))?;
        total_unpacked = total_unpacked.saturating_add(buf.len() as u64);
        if total_unpacked > MAX_UNPACKED_BYTES {
            let _ = std::fs::remove_dir_all(&staging);
            return Err("uBlock Origin Lite unpacked size exceeds safety limit.".into());
        }
        std::fs::write(&out_path, &buf).map_err(|e| format!("Failed writing {:?}: {}", rel_path, e))?;
    }

    // Ensure manifest.json exists and grant <all_urls> host_permissions so Optimal/Complete
    // modes and YouTube MV3 scriptlets work natively in WebView2 without Chrome's prompt UI.
    let manifest_path = staging.join("manifest.json");
    let manifest_raw = std::fs::read_to_string(&manifest_path)
        .map_err(|_| "Unpacked uBlock Origin Lite is missing manifest.json".to_string())?;
    let mut manifest: serde_json::Value =
        serde_json::from_str(&manifest_raw).map_err(|e| format!("Invalid uBOL manifest.json: {}", e))?;
    let version = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .unwrap_or("1.0")
        .to_string();

    if let Some(obj) = manifest.as_object_mut() {
        let mut perms: Vec<serde_json::Value> = obj
            .get("host_permissions")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let has_all = perms.iter().any(|v| v.as_str() == Some("<all_urls>"));
        if !has_all {
            perms.push(serde_json::Value::String("<all_urls>".into()));
            obj.insert("host_permissions".into(), serde_json::Value::Array(perms));
            if let Ok(pretty) = serde_json::to_string_pretty(&manifest) {
                let _ = std::fs::write(&manifest_path, pretty);
            }
        }
    }

    if target.exists() {
        let _ = std::fs::remove_dir_all(&target);
    }
    if let Err(_) = std::fs::rename(&staging, &target) {
        // Fallback if target was briefly locked: copy recursively or retry once
        std::thread::sleep(std::time::Duration::from_millis(120));
        let _ = std::fs::remove_dir_all(&target);
        std::fs::rename(&staging, &target)
            .map_err(|e| format!("Could not finalize unpacked uBlock Origin Lite folder: {}", e))?;
    }

    Ok(version)
}

pub async fn install_chrome_webstore_extension_core(
    app: &AppHandle,
    state: &Arc<AppState>,
    url_or_id: String,
) -> Result<ChromeExtInstallResult, String> {
    let Some(ext_id) = extract_chrome_extension_id(&url_or_id) else {
        return Err(
            "Invalid Chrome Web Store URL or Extension ID. Paste a link from chromewebstore.google.com/detail/...".into(),
        );
    };

    // On Windows, install the REAL official MV3 uBlock Origin Lite CRX natively into WebView2!
    if cfg!(target_os = "windows") && ext_id == browser::UBOL_CHROME_ID {
        let ver = download_and_unpack_native_ubol(&state.storage.data_dir).await?;
        let ubo_ext = Userscript {
            id: browser::UBOL_EXT_KEY.to_string(),
            name: "uBlock Origin Lite".to_string(),
            description: format!(
                "Native WebView2 MV3 extension (v{}) — runs the real Chromium declarativeNetRequest engine & YouTube scriptlets.",
                ver
            ),
            match_pattern: "*".into(),
            css: String::new(),
            code: String::new(),
            enabled: true,
            built_in: false,
            icon: "assets/icons/ubol-on.png".to_string(),
        };
        let _ = state.storage.save_userscript(&ubo_ext);
        state.refresh_userscripts_cache();
        let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
        let synced = browser::sync_native_ubol_profile(app, state, false, true, active_id.clone());
        if !synced {
            if let Some(tid) = active_id {
                let _ = browser::recreate_tab_webview_for_reload(app, state, &tid);
            }
        }
        let _ = app.emit_to("chrome", "extensions:updated", true);
        browser::emit_ublock_popup_state_if_visible(app, state);
        return Ok(ChromeExtInstallResult {
            name: "uBlock Origin Lite".to_string(),
            scripts_installed: 1,
            used_native_shield: false,
            message: format!(
                "Installed native uBlock Origin Lite v{} directly into WebView2!",
                ver
            ),
        });
    }

    const KNOWN_ADBLOCK_IDS: &[(&str, &str)] = &[
        ("cjpalhdlnbpafiamejdnhcphjbkeiagm", "uBlock Origin"),
        ("ddkjiahejlhfcafbddmgiahcphecmpfh", "uBlock Origin Lite"),
        ("gighmmpiobklfepjocnamgkkbiglidom", "AdBlock"),
        ("cfhdojbkjhnklbpkdaibdccddilifddb", "Adblock Plus"),
    ];
    if let Some((_, friendly_name)) = KNOWN_ADBLOCK_IDS.iter().find(|(id, _)| *id == ext_id) {
        let mut count = state
            .shield
            .read()
            .map(|sh| sh.total_rules_count())
            .unwrap_or(0);
        if count < 500 {
            if let Ok(domains) = crate::shield::fetch_live_adblock_lists().await {
                if let Ok(ts) = state.storage.replace_shield_feed_domains(&domains) {
                    if let Ok(mut sh) = state.shield.write() {
                        sh.load_feed_domains(domains, ts);
                        count = sh.total_rules_count();
                    }
                }
            }
        }

        let icon_path = if ext_id == "ddkjiahejlhfcafbddmgiahcphecmpfh" {
            "assets/icons/ubol-on.png"
        } else {
            "assets/icons/ubo-on.png"
        };

        let ubo_ext = Userscript {
            id: format!("ext-adblock-{}", &ext_id[..8]),
            name: (*friendly_name).to_string(),
            description: format!(
                "Standalone content blocker ({} filter rules) — independent of Velo Shield, with per-site filtering modes and YouTube ad-slot removal.",
                count
            ),
            match_pattern: "*".into(),
            css: String::new(),
            code: String::new(),
            enabled: true,
            built_in: false,
            icon: icon_path.to_string(),
        };
        let _ = state.storage.save_userscript(&ubo_ext);
        state.refresh_userscripts_cache();
        let _ = app.emit_to("chrome", "extensions:updated", true);

        return Ok(ChromeExtInstallResult {
            name: (*friendly_name).to_string(),
            scripts_installed: 1,
            used_native_shield: false,
            message: format!(
                "Installed {} as a standalone extension ({} filter rules ready).",
                friendly_name, count
            ),
        });
    }

    if ext_id == "eimadpbcbfnmbkopoojfekhnkhdbieeh" {
        let _ = state.storage.toggle_userscript("builtin-dark-reader", true);
        state.refresh_userscripts_cache();
        let _ = app.emit_to("chrome", "extensions:updated", true);
        return Ok(ChromeExtInstallResult {
            name: "Dark Reader (Velo Native)".into(),
            scripts_installed: 1,
            used_native_shield: false,
            message: "Enabled Dark Reader Lite in Velo Extensions! Reload open tabs to apply.".into(),
        });
    }

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| e.to_string())?;

    let mut bytes_opt = None;
    for prod in ["chromecrx", "chromiumcrx"] {
        let crx_url = format!(
            "https://{}/service/update2/crx?response=redirect&os=win&arch=x64&os_arch=x86_64&nacl_arch=x86-64&prod={}&prodchannel=unknown&prodversion=131.0.0.0&acceptformat=crx2,crx3&x=id%3D{}%26uc",
            "clients2.google.com", prod, ext_id
        );
        if let Ok(resp) = client.get(&crx_url).send().await {
            if resp.status().is_success() {
                if let Ok(b) = resp.bytes().await {
                    if !b.is_empty() && extract_zip_slice_from_crx(&b).is_some() {
                        bytes_opt = Some(b);
                        break;
                    }
                }
            }
        }
    }

    let Some(bytes) = bytes_opt else {
        return Err("Chrome Web Store did not return a downloadable CRX package for this extension.".into());
    };
    if bytes.len() > 25 * 1024 * 1024 {
        return Err("Extension package exceeds 25 MB limit".into());
    }
    let Some(zip_bytes) = extract_zip_slice_from_crx(&bytes) else {
        return Err("Could not unpack CRX package from Chrome Web Store".into());
    };

    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive =
        zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid CRX archive: {}", e))?;

    fn read_zip_entry_capped<R: std::io::Read + std::io::Seek>(
        archive: &mut zip::ZipArchive<R>,
        name: &str,
        max_bytes: u64,
    ) -> Option<Vec<u8>> {
        let f = archive.by_name(name).ok()?;
        let mut buf = Vec::new();
        let mut limited = std::io::Read::take(f, max_bytes + 1);
        std::io::Read::read_to_end(&mut limited, &mut buf).ok()?;
        if (buf.len() as u64) > max_bytes {
            return None;
        }
        Some(buf)
    }

    let mut locale_messages = serde_json::Value::Null;
    for loc_path in [
        "_locales/en/messages.json",
        "_locales/en_US/messages.json",
        "_locales/en_GB/messages.json",
    ] {
        if let Some(raw) = read_zip_entry_capped(&mut archive, loc_path, 512 * 1024) {
            if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) {
                locale_messages = v;
                break;
            }
        }
    }

    let manifest_bytes = read_zip_entry_capped(&mut archive, "manifest.json", 512 * 1024)
        .ok_or_else(|| "manifest.json missing or exceeds safety size limit".to_string())?;
    let manifest: serde_json::Value =
        serde_json::from_slice(&manifest_bytes).map_err(|e| format!("Invalid manifest.json: {}", e))?;

    let raw_name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Chrome Extension");
    let mut ext_name = resolve_locale_msg(raw_name, &locale_messages);
    if ext_name.starts_with("__MSG_") {
        ext_name = format!("Chrome Extension ({})", &ext_id[..8]);
    }
    let raw_desc = manifest
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("Installed from Chrome Web Store");
    let mut ext_desc = resolve_locale_msg(raw_desc, &locale_messages);
    if ext_desc.starts_with("__MSG_") {
        ext_desc = "Installed from Chrome Web Store".into();
    }

    let mut ext_icon_data_url = String::new();
    if let Some(icons_obj) = manifest.get("icons").and_then(|v| v.as_object()) {
        for pref_size in ["128", "64", "48", "32", "16"] {
            if let Some(rel_path) = icons_obj.get(pref_size).and_then(|v| v.as_str()) {
                let clean_path = rel_path.trim_start_matches('/');
                if let Some(raw_icon) = read_zip_entry_capped(&mut archive, clean_path, 256 * 1024) {
                    if let Some(mime) = sniff_favicon_mime(None, &raw_icon) {
                        if matches!(mime, "image/png" | "image/jpeg" | "image/webp" | "image/gif") {
                            let b64 = base64::engine::general_purpose::STANDARD.encode(&raw_icon);
                            ext_icon_data_url = format!("data:{};base64,{}", mime, b64);
                            break;
                        }
                    }
                }
            }
        }
    }

    let cs_list = manifest
        .get("content_scripts")
        .and_then(|v| v.as_array())
        .cloned()
        .unwrap_or_default();

    if cs_list.is_empty() {
        return Err(format!(
            "\"{}\" has no content scripts (it relies on Chrome-only popup/background APIs not exposed by WebView2).",
            ext_name
        ));
    }

    let mut installed = 0usize;
    let mut total_extracted: usize = 0;
    const MAX_TOTAL_CRX_EXTRACTED: usize = 8 * 1024 * 1024;
    for (i, cs) in cs_list.iter().enumerate() {
        let matches: Vec<String> = cs
            .get("matches")
            .and_then(|v| v.as_array())
            .map(|arr| {
                arr.iter()
                    .filter_map(|x| x.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_else(|| vec!["*".into()]);
        let match_pattern = if matches.is_empty() {
            "*".to_string()
        } else {
            matches.join(", ")
        };

        let mut js_bundle = String::new();
        if let Some(js_arr) = cs.get("js").and_then(|v| v.as_array()) {
            for jf in js_arr.iter().filter_map(|x| x.as_str()) {
                let clean = jf.trim_start_matches('/');
                if let Some(raw) = read_zip_entry_capped(&mut archive, clean, 2 * 1024 * 1024) {
                    if total_extracted.saturating_add(raw.len()) > MAX_TOTAL_CRX_EXTRACTED {
                        return Err("Extension script payload exceeds 8 MB safety limit".into());
                    }
                    if let Ok(buf) = String::from_utf8(raw) {
                        total_extracted += buf.len();
                        js_bundle.push_str(&format!("\n/* {} */\n{}\n", clean, buf));
                    }
                }
            }
        }

        let mut css_bundle = String::new();
        if let Some(css_arr) = cs.get("css").and_then(|v| v.as_array()) {
            for cf in css_arr.iter().filter_map(|x| x.as_str()) {
                let clean = cf.trim_start_matches('/');
                if let Some(raw) = read_zip_entry_capped(&mut archive, clean, 1024 * 1024) {
                    if total_extracted.saturating_add(raw.len()) > MAX_TOTAL_CRX_EXTRACTED {
                        return Err("Extension CSS payload exceeds 8 MB safety limit".into());
                    }
                    if let Ok(buf) = String::from_utf8(raw) {
                        total_extracted += buf.len();
                        css_bundle.push_str(&format!("\n/* {} */\n{}\n", clean, buf));
                    }
                }
            }
        }

        if js_bundle.trim().is_empty() && css_bundle.trim().is_empty() {
            continue;
        }

        let wrapped_code = if js_bundle.trim().is_empty() {
            String::new()
        } else {
            wrap_extension_with_chrome_shim(&ext_id, js_bundle.trim())
        };

        let script = Userscript {
            id: format!("cws-{}-{}", &ext_id[..10], i),
            name: if cs_list.len() > 1 {
                format!("{} ({})", ext_name, i + 1)
            } else {
                ext_name.clone()
            },
            description: format!("{} [Chrome Web Store]", ext_desc),
            match_pattern,
            code: wrapped_code,
            css: css_bundle.trim().to_string(),
            enabled: true,
            built_in: false,
            icon: ext_icon_data_url.clone(),
        };
        state.storage.save_userscript(&script)?;
        installed += 1;
    }

    if installed == 0 {
        return Err(format!(
            "Could not extract any content scripts from \"{}\".",
            ext_name
        ));
    }
    state.refresh_userscripts_cache();
    let _ = app.emit_to("chrome", "extensions:updated", true);

    Ok(ChromeExtInstallResult {
        name: ext_name.clone(),
        scripts_installed: installed,
        used_native_shield: false,
        message: format!(
            "Installed \"{}\" ({} script group{})! Reload matching tabs to apply.",
            ext_name,
            installed,
            if installed > 1 { "s" } else { "" }
        ),
    })
}

#[tauri::command]
pub async fn install_chrome_webstore_extension(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url_or_id: String,
) -> Result<ChromeExtInstallResult, String> {
    require_chrome_webview(&webview)?;
    install_chrome_webstore_extension_core(&app, &state, url_or_id).await
}

pub async fn send_active_page_to_gemini_core(
    app: &AppHandle,
    state: &Arc<AppState>,
    prompt_prefix: Option<String>,
    auto_send: bool,
    selection_only: Option<String>,
) -> Result<String, String> {
    let was_already_open = app.get_webview("panel-gemini").is_some();
    let _ = browser::set_gemini_panel_open(app, state, true)?;

    let active_tab = {
        let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
        let tabs = state.tabs.read().map(|g| g.clone()).unwrap_or_default();
        active_id.and_then(|aid| tabs.into_iter().find(|t| t.id == aid))
    };

    let Some(tab) = active_tab else {
        return Err("No active webpage open to share with Gemini.".into());
    };
    if omnibox::is_internal_url(&tab.url) {
        return Err("Open a website tab first to share its content with Gemini.".into());
    }

    let mut page_title = tab.title.clone();
    let mut page_url = tab.url.clone();
    let mut selection = selection_only.clone().unwrap_or_default();
    let mut body_text = String::new();

    if selection_only.is_none() {
        let label = browser::webview_label_for_tab(&tab.id);
        if let Some(tab_wv) = app.get_webview(&label) {
            if let Ok(live_u) = tab_wv.url() {
                page_url = live_u.to_string();
            }
            let nonce = browser::generate_bridge_token();
            let (tx, rx) = tokio::sync::oneshot::channel::<String>();
            if let Ok(mut guard) = state.pending_page_capture.write() {
                *guard = Some((tab.id.clone(), nonce.clone(), tx));
            }

            let capture_js = format!(
                r#"(function(){{
  try {{
    const orig = document.title;
    const sel = (window.getSelection && String(window.getSelection())) || '';
    const root = document.querySelector('main, article, [role="main"]') || document.body;
    const raw = (root && root.innerText ? root.innerText : '').replace(/\s+/g, ' ').trim().slice(0, 9000);
    const payload = JSON.stringify({{
      title: orig,
      selection: sel.trim().slice(0, 2000),
      text: raw
    }});
    document.title = '__VELO_CTX_{nonce}__' + payload;
    setTimeout(() => {{ try {{ document.title = orig; }} catch(_) {{}} }}, 15);
  }} catch(_) {{}}
}})();"#,
                nonce = nonce
            );
            let _ = tab_wv.eval(&capture_js);

            if let Ok(Ok(json_str)) =
                tokio::time::timeout(std::time::Duration::from_millis(1400), rx).await
            {
                if let Ok(val) = serde_json::from_str::<serde_json::Value>(&json_str) {
                    if let Some(t) = val.get("title").and_then(|v| v.as_str()) {
                        if !t.trim().is_empty() {
                            page_title = t.trim().chars().take(256).collect();
                        }
                    }
                    if let Some(sel) = val.get("selection").and_then(|v| v.as_str()) {
                        selection = sel.chars().take(2000).collect();
                    }
                    if let Some(txt) = val.get("text").and_then(|v| v.as_str()) {
                        body_text = txt.chars().take(9000).collect();
                    }
                }
            } else if let Ok(mut guard) = state.pending_page_capture.write() {
                if guard
                    .as_ref()
                    .map(|(tid, n, _)| tid == &tab.id && n == &nonce)
                    .unwrap_or(false)
                {
                    guard.take();
                }
            }
        }
    }

    let prefix = prompt_prefix
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "Here is the webpage I am currently viewing in my browser. Help me with it:".into());

    let mut composed = format!(
        "{}\n\nTitle: {}\nURL: {}",
        prefix.trim(),
        page_title,
        page_url
    );
    if !selection.trim().is_empty() {
        composed.push_str(&format!("\n\nSelected text:\n{}", selection.trim()));
    }
    if !body_text.trim().is_empty() {
        composed.push_str(&format!("\n\nPage content:\n{}", body_text.trim()));
    }

    if !was_already_open {
        tokio::time::sleep(std::time::Duration::from_millis(1100)).await;
    }

    let Some(gem_wv) = app.get_webview("panel-gemini") else {
        return Err("Gemini panel is not ready yet.".into());
    };
    let text_json = serde_json::to_string(&composed).unwrap_or_else(|_| "\"\"".into());
    let send_flag = if auto_send { "true" } else { "false" };

    let inject_js = format!(
        r#"(function(){{
  const content = {text};
  const autoSend = {auto_send};
  let tries = 0;
  const attempt = () => {{
    tries++;
    const editor = document.querySelector('rich-textarea .ql-editor[contenteditable="true"], .ql-editor[contenteditable="true"], [role="textbox"][contenteditable="true"], textarea');
    if (!editor) {{
      if (tries < 40) setTimeout(attempt, 250);
      return;
    }}
    editor.focus();
    if (editor.tagName === 'TEXTAREA') {{
      editor.value = content;
      editor.dispatchEvent(new Event('input', {{ bubbles: true }}));
    }} else {{
      try {{
        const sel = window.getSelection();
        const range = document.createRange();
        range.selectNodeContents(editor);
        sel.removeAllRanges();
        sel.addRange(range);
        if (!document.execCommand('insertText', false, content)) {{
          editor.textContent = content;
          editor.dispatchEvent(new InputEvent('input', {{ bubbles: true, inputType: 'insertText', data: content }}));
        }}
      }} catch(_) {{
        editor.textContent = content;
        editor.dispatchEvent(new Event('input', {{ bubbles: true }}));
      }}
    }}
    if (autoSend) {{
      setTimeout(() => {{
        const sendBtn = document.querySelector('button[aria-label*="Send" i], button.send-button, button[mattooltip*="Send" i]');
        if (sendBtn && !sendBtn.disabled) sendBtn.click();
      }}, 260);
    }}
  }};
  attempt();
}})();"#,
        text = text_json,
        auto_send = send_flag
    );
    let _ = gem_wv.eval(&inject_js);

    if selection_only.is_some() {
        Ok("Sent selected text to Gemini".into())
    } else {
        Ok(format!("Sent \"{}\" to Gemini", page_title))
    }
}

#[tauri::command]
pub async fn send_active_page_to_gemini(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    prompt_prefix: Option<String>,
    auto_send: Option<bool>,
) -> Result<String, String> {
    send_active_page_to_gemini_core(&app, &state, prompt_prefix, auto_send.unwrap_or(false), None).await
}

#[tauri::command]
pub async fn show_chrome_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_chrome_menu(&app, &state, x, y)
}

#[tauri::command]
pub async fn show_site_security_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_site_security_menu(&app, &state, x, y)
}

#[tauri::command]
pub async fn show_shield_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_shield_menu(&app, &state, x, y)
}

#[tauri::command]
pub async fn show_downloads_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
    force_open: Option<bool>,
) -> Result<(), String> {
    crate::menus::show_downloads_menu_opts(&app, &state, x, y, force_open.unwrap_or(false))
}

#[tauri::command]
pub async fn show_flow_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_flow_menu(&app, &state, x, y)
}

#[tauri::command]
pub async fn show_extensions_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_extensions_menu(&app, &state, x, y)
}

#[tauri::command]
pub async fn show_single_extension_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ext_id: String,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_single_extension_menu(&app, &state, &ext_id, x, y)
}


#[tauri::command]
pub async fn open_ublock_popup(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ext_id: String,
    anchor_right: f64,
    anchor_bottom: f64,
) -> Result<(), String> {
    browser::open_or_toggle_ublock_popup(&app, &state, ext_id, anchor_right, anchor_bottom)
}

#[tauri::command]
pub async fn close_ublock_popup(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    browser::close_ublock_popup(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn get_ublock_popup_state(
    state: State<'_, Arc<AppState>>,
    ext_id: Option<String>,
) -> Result<UblockPopupState, String> {
    Ok(browser::build_ublock_popup_state(&state, ext_id.as_deref()))
}

#[tauri::command]
pub async fn set_site_filter_mode(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ext_id: Option<String>,
    host: String,
    mode: u8,
    reload_tab_id: Option<String>,
) -> Result<UblockPopupState, String> {
    let clamped = mode.min(3);
    let target_ext = ext_id
        .filter(|s| !s.trim().is_empty())
        .or_else(|| state.active_popup_ext_id.read().ok().map(|g| g.clone()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "ext-adblock-ddkjiahe".to_string());
    state.storage.set_ext_site_mode(&target_ext, &host, clamped)?;

    if let Some(tid) = reload_tab_id {
        let _ = browser::recreate_tab_webview_for_reload(&app, &state, &tid);
    }

    let st = browser::build_ublock_popup_state(&state, Some(&target_ext));
    let _ = app.emit_to("ext-popup", "popup:state", &st);
    Ok(st)
}

#[tauri::command]
pub async fn toggle_ublock_global(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    ext_id: String,
    enabled: bool,
) -> Result<UblockPopupState, String> {
    // Completely independent of Velo Shield: ONLY toggles this extension!
    let _ = state.storage.toggle_userscript(&ext_id, enabled);
    state.refresh_userscripts_cache();
    let _ = app.emit_to("chrome", "extensions:updated", true);

    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    if ext_id == browser::UBOL_EXT_KEY && browser::is_native_ubol_installed(&state) {
        let synced = browser::sync_native_ubol_profile(&app, &state, false, false, active_id.clone());
        if !synced {
            if let Some(tid) = active_id {
                let _ = browser::recreate_tab_webview_for_reload(&app, &state, &tid);
            }
        }
    } else if let Some(tid) = active_id {
        let _ = browser::recreate_tab_webview_for_reload(&app, &state, &tid);
    }

    let st = browser::build_ublock_popup_state(&state, Some(&ext_id));
    let _ = app.emit_to("ext-popup", "popup:state", &st);
    Ok(st)
}

#[tauri::command]
pub async fn update_native_ublock_lite(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<UblockPopupState, String> {
    if !cfg!(target_os = "windows") {
        return Err("Native WebView2 extensions are only supported on Windows.".into());
    }
    let ver = download_and_unpack_native_ubol(&state.storage.data_dir).await?;
    let enabled = browser::is_ubol_enabled_in_velo(&state);
    let ubo_ext = Userscript {
        id: browser::UBOL_EXT_KEY.to_string(),
        name: "uBlock Origin Lite".to_string(),
        description: format!(
            "Native WebView2 MV3 extension (v{}) — runs the real Chromium declarativeNetRequest engine & YouTube scriptlets.",
            ver
        ),
        match_pattern: "*".into(),
        css: String::new(),
        code: String::new(),
        enabled,
        built_in: false,
        icon: "assets/icons/ubol-on.png".to_string(),
    };
    let _ = state.storage.save_userscript(&ubo_ext);
    state.refresh_userscripts_cache();
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    let _ = browser::sync_native_ubol_profile(&app, &state, false, true, active_id);
    let _ = app.emit_to("chrome", "extensions:updated", true);
    let _ = app.emit_to("chrome", "ui:toast", format!("Updated native uBlock Origin Lite to v{}", ver));
    let st = browser::build_ublock_popup_state(&state, Some(browser::UBOL_EXT_KEY));
    let _ = app.emit_to("ext-popup", "popup:state", &st);
    Ok(st)
}

#[tauri::command]
pub async fn open_ublock_dashboard(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    browser::close_ublock_popup(&app, &state);
    let runtime_id = state
        .native_ubol_webview_id
        .read()
        .ok()
        .and_then(|g| g.clone())
        .filter(|s| s.len() == 32);

    if let Some(rid) = runtime_id {
        let url = format!("chrome-extension://{}/dashboard.html", rid);
        let _ = browser::create_tab(&app, &state, Some(url), false, true, None);
    } else {
        let _ = browser::sync_native_ubol_profile(&app, &state, false, false, None);
        let _ = app.emit_to(
            "chrome",
            "ui:toast",
            "Open any website tab once to initialize uBlock Origin Lite, then click Dashboard again.".to_string(),
        );
    }
    if let Some(win) = app.get_window("main") {
        let _ = win.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub async fn open_internal_from_popup(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<(), String> {
    browser::close_ublock_popup(&app, &state);
    let _ = browser::create_tab(&app, &state, Some(url), false, true, None);
    if let Some(win) = app.get_window("main") {
        let _ = win.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub async fn reload_active_tab_from_popup(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let active_id = state.active_tab_id.read().ok().and_then(|g| g.clone());
    if let Some(tid) = active_id {
        browser::recreate_tab_webview_for_reload(&app, &state, &tid)?;
    }
    let st = browser::build_ublock_popup_state(&state, None);
    let _ = app.emit_to("ext-popup", "popup:state", &st);
    Ok(())
}


fn sniff_favicon_mime(content_type: Option<&str>, bytes: &[u8]) -> Option<&'static str> {
    if bytes.is_empty() || bytes.len() > 160 * 1024 {
        return None;
    }
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) || bytes.starts_with(&[0x00, 0x00, 0x02, 0x00]) {
        return Some("image/x-icon");
    }
    if let Some(ct) = content_type {
        let lower = ct.to_ascii_lowercase();
        if lower.contains("image/png") {
            return Some("image/png");
        }
        if lower.contains("image/webp") {
            return Some("image/webp");
        }
        if lower.contains("image/jpeg") || lower.contains("image/jpg") {
            return Some("image/jpeg");
        }
        if lower.contains("image/x-icon") || lower.contains("image/vnd.microsoft.icon") {
            return Some("image/x-icon");
        }
    }
    None
}

fn is_safe_favicon_svg(bytes: &[u8]) -> bool {
    if bytes.is_empty() || bytes.len() > 64 * 1024 {
        return false;
    }
    let Ok(txt) = std::str::from_utf8(bytes) else {
        return false;
    };
    let lower = txt.to_ascii_lowercase();
    lower.contains("<svg")
        && !lower.contains("<script")
        && !lower.contains("javascript:")
        && !lower.contains("onload=")
        && !lower.contains("onerror=")
        && !lower.contains("<foreignobject")
}

fn encode_favicon_bytes(content_type: Option<&str>, bytes: &[u8]) -> Option<String> {
    if let Some(mime) = sniff_favicon_mime(content_type, bytes) {
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Some(format!("data:{};base64,{}", mime, b64));
    }
    let ct_is_svg = content_type
        .map(|c| c.to_ascii_lowercase().contains("image/svg"))
        .unwrap_or(false);
    if (ct_is_svg || bytes.starts_with(b"<svg") || bytes.starts_with(b"<?xml"))
        && is_safe_favicon_svg(bytes)
    {
        let b64 = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Some(format!("data:image/svg+xml;base64,{}", b64));
    }
    None
}

pub async fn fetch_direct_favicon_url(raw_url: &str) -> Option<String> {
    let parsed = is_public_https_url(raw_url).ok()?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(6))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .ok()?;
    let resp = client.get(parsed).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = resp.bytes().await.ok()?;
    encode_favicon_bytes(ct.as_deref(), &bytes)
}

fn parse_icon_max_size(tag_l: &str) -> i32 {
    let Some(spos) = tag_l.find("sizes=") else {
        return 0;
    };
    let after = tag_l[spos + 6..].trim_start();
    let val = if let Some(rest) = after.strip_prefix('"') {
        rest.split('"').next().unwrap_or("")
    } else if let Some(rest) = after.strip_prefix('\'') {
        rest.split('\'').next().unwrap_or("")
    } else {
        after.split(|c: char| c.is_whitespace() || c == '>').next().unwrap_or("")
    };
    if val.contains("any") {
        return 256;
    }
    let mut best = 0i32;
    for tok in val.split_whitespace() {
        if let Some((w_str, _)) = tok.split_once('x') {
            if let Ok(w) = w_str.parse::<i32>() {
                best = best.max(w);
            }
        }
    }
    best
}

fn extract_html_icon_urls(base_url: &url::Url, html: &str) -> Vec<String> {
    let mut scored: Vec<(i32, String)> = Vec::new();
    let lower = html.to_ascii_lowercase();
    let mut pos = 0;
    while let Some(rel_idx) = lower[pos..].find("<link") {
        let start = pos + rel_idx;
        let Some(gt_rel) = lower[start..].find('>') else {
            break;
        };
        let end = start + gt_rel + 1;
        pos = end;
        let tag = &html[start..end];
        let tag_l = &lower[start..end];
        if !tag_l.contains("icon") || tag_l.contains("mask-icon") {
            continue;
        }
        let href = if let Some(hpos) = tag_l.find("href=") {
            let after = &tag[hpos + 5..];
            let trimmed = after.trim_start();
            if let Some(rest) = trimmed.strip_prefix('"') {
                rest.split('"').next()
            } else if let Some(rest) = trimmed.strip_prefix('\'') {
                rest.split('\'').next()
            } else {
                trimmed.split(|c: char| c.is_whitespace() || c == '>').next()
            }
        } else {
            None
        };
        let Some(href_val) = href.filter(|h| !h.trim().is_empty()) else {
            continue;
        };
        let Ok(resolved) = base_url.join(href_val.trim()) else {
            continue;
        };
        if !matches!(resolved.scheme(), "https" | "http") {
            continue;
        }
        let mut score = 10;
        let is_apple = tag_l.contains("apple-touch-icon");
        if is_apple {
            // Opaque iOS icons often have solid white backgrounds — use only as fallback!
            score += 4;
        }
        if tag_l.contains("rel=\"icon\"")
            || tag_l.contains("rel=\"shortcut icon\"")
            || tag_l.contains("rel='icon'")
            || tag_l.contains("rel='shortcut icon'")
        {
            score += 45;
        }
        if tag_l.contains("dark") {
            score += 28;
        }
        let max_sz = parse_icon_max_size(tag_l);
        if max_sz >= 128 {
            score += 44;
        } else if max_sz >= 96 {
            score += 38;
        } else if max_sz >= 64 {
            score += 28;
        } else if max_sz >= 48 {
            score += 18;
        } else if max_sz > 0 && max_sz <= 32 {
            score -= 10;
        }
        let u_str = resolved.to_string();
        let u_l = u_str.to_ascii_lowercase();
        if u_l.ends_with(".svg") {
            score += 34;
        } else if u_l.ends_with(".png") {
            score += 22;
        } else if u_l.ends_with(".webp") {
            score += 20;
        } else if u_l.ends_with(".ico") {
            score += 6;
        }
        if u_l.contains("144x144") || u_l.contains("192x192") || u_l.contains("128x128") {
            score += 24;
        } else if u_l.contains("96x96") {
            score += 18;
        } else if u_l.contains("32x32") || u_l.contains("16x16") {
            score -= 12;
        }
        scored.push((score, u_str));
    }
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = Vec::new();
    for (_, u) in scored {
        if !out.contains(&u) {
            out.push(u);
        }
        if out.len() >= 6 {
            break;
        }
    }
    out
}

async fn fetch_single_icon_data_url(
    client: &reqwest::Client,
    url: &str,
    min_gstatic_bytes: usize,
) -> Option<String> {
    let resp = client
        .get(url)
        .timeout(std::time::Duration::from_secs(5))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = resp.bytes().await.ok()?;
    if min_gstatic_bytes > 0 && bytes.len() < min_gstatic_bytes {
        return None;
    }
    encode_favicon_bytes(ct.as_deref(), &bytes)
}

async fn fetch_favicon_data_url(client: &reqwest::Client, host: &str) -> Option<String> {
    let page_url_str = format!("{}://{}", "https", host);
    let gs_host = concat!("t2.", "gstatic.com");
    let gs_target = if host.starts_with("www.") || host.split('.').count() > 2 {
        page_url_str.clone()
    } else {
        format!("{}://www.{}", "https", host)
    };
    let enc_gs: String = url::form_urlencoded::byte_serialize(gs_target.as_bytes()).collect();
    let gstatic_url = format!(
        "{}://{}/faviconV2?client=SOCIAL&type=FAVICON&fallback_opts=TYPE,SIZE,URL&url={}&size=128",
        "https", gs_host, enc_gs
    );

    // Run HTML <head> icon discovery AND 128px gstatic lookup IN PARALLEL so custom sites resolve fast!
    let html_fut = async {
        let mut found: Vec<String> = Vec::new();
        let Ok(mut resp) = client
            .get(&page_url_str)
            .timeout(std::time::Duration::from_secs(4))
            .send()
            .await
        else {
            return found;
        };
        if !resp.status().is_success() {
            return found;
        }
        let final_url = resp.url().clone();
        // Guard against cross-domain login redirects (e.g. mail.google.com -> accounts.google.com)
        if let Some(final_host) = final_url.host_str() {
            let fh = final_host.to_ascii_lowercase();
            let req_h = host.to_ascii_lowercase();
            let is_login_redirect = (fh.starts_with("accounts.") || fh.starts_with("login.") || fh.starts_with("auth."))
                && !req_h.starts_with("accounts.")
                && !req_h.starts_with("login.")
                && !req_h.starts_with("auth.");
            if is_login_redirect {
                return found;
            }
        }
        let mut buf: Vec<u8> = Vec::with_capacity(32768);
        while buf.len() < 49152 {
            match resp.chunk().await {
                Ok(Some(chunk)) => {
                    let take = (49152 - buf.len()).min(chunk.len());
                    buf.extend_from_slice(&chunk[..take]);
                    let scan = String::from_utf8_lossy(&buf);
                    if scan.to_ascii_lowercase().contains("</head>") {
                        break;
                    }
                }
                _ => break,
            }
        }
        if !buf.is_empty() {
            let html = String::from_utf8_lossy(&buf);
            for icon_u in extract_html_icon_urls(&final_url, &html) {
                if !found.contains(&icon_u) {
                    found.push(icon_u);
                }
            }
        }
        found
    };

    let gs_fut = fetch_single_icon_data_url(client, &gstatic_url, 750);
    let (html_urls, gs_data_url) = tokio::join!(html_fut, gs_fut);

    // 1. Try best transparent HTML <link rel="icon"> icons first (skipping opaque apple-touch-icon until later)
    for u in html_urls.iter().filter(|u| !u.to_ascii_lowercase().contains("apple-touch-icon")) {
        if let Some(data_url) = fetch_single_icon_data_url(client, u, 0).await {
            return Some(data_url);
        }
    }

    // 2. If 128px gstatic icon already finished in parallel, return immediately!
    if let Some(data_url) = gs_data_url {
        return Some(data_url);
    }

    // 3. Direct site transparent SVG/PNG, then apex gstatic, then apple-touch-icon & favicon.ico
    let mut fallbacks: Vec<String> = vec![
        format!("{}://{}/favicon.svg", "https", host),
        format!("{}://{}/favicon.png", "https", host),
    ];
    for u in html_urls.iter().filter(|u| u.to_ascii_lowercase().contains("apple-touch-icon")) {
        if !fallbacks.contains(u) {
            fallbacks.push(u.clone());
        }
    }
    let enc_apex: String = url::form_urlencoded::byte_serialize(page_url_str.as_bytes()).collect();
    fallbacks.push(format!(
        "{}://{}/faviconV2?client=SOCIAL&type=FAVICON&fallback_opts=TYPE,SIZE,URL&url={}&size=128",
        "https", gs_host, enc_apex
    ));
    fallbacks.push(format!("{}://{}/apple-touch-icon.png", "https", host));
    fallbacks.push(format!("{}://{}/favicon.ico", "https", host));

    for u in fallbacks {
        let min_b = if u.contains("gstatic.com") { 750 } else { 0 };
        if let Some(data_url) = fetch_single_icon_data_url(client, &u, min_b).await {
            return Some(data_url);
        }
    }
    None
}

#[tauri::command]
pub async fn get_cached_favicons(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    hosts: Vec<String>,
) -> Result<HashMap<String, String>, String> {
    let mut normalized: Vec<String> = Vec::new();
    let mut seen = HashSet::new();
    for raw in hosts {
        let norm = crate::shield::normalize_domain(&raw);
        if !norm.is_empty() && !crate::shield::is_local_or_lan_host(&norm) && seen.insert(norm.clone()) {
            normalized.push(norm);
        }
        if normalized.len() >= 48 {
            break;
        }
    }

    let cached = state.storage.get_cached_favicons(&normalized)?;
    let now_ts = chrono::Utc::now().timestamp();
    let stale_cutoff = now_ts - (14 * 86_400);

    let mut immediate: HashMap<String, String> = HashMap::new();
    let mut to_fetch: Vec<String> = Vec::new();

    for host in normalized {
        if let Some((data_url, updated_at)) = cached.get(&host) {
            immediate.insert(host.clone(), data_url.clone());
            if *updated_at < stale_cutoff {
                to_fetch.push(host);
            }
        } else {
            to_fetch.push(host);
        }
    }

    if !to_fetch.is_empty() {
        let storage_bg = state.storage.clone();
        let app_bg = app.clone();
        tauri::async_runtime::spawn(async move {
            let Ok(client) = reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(8))
                .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
                .build()
            else {
                return;
            };

            for host in to_fetch.into_iter().take(24) {
                let c = client.clone();
                let st = storage_bg.clone();
                let app_c = app_bg.clone();
                tauri::async_runtime::spawn(async move {
                    if let Some(data_url) = fetch_favicon_data_url(&c, &host).await {
                        let _ = st.save_cached_favicon(&host, &data_url);
                        let _ = app_c.emit_to(
                            "chrome",
                            "favicons:updated",
                            serde_json::json!({
                                "host": host,
                                "dataUrl": data_url
                            }),
                        );
                    }
                });
            }
        });
    }

    Ok(immediate)
}


#[tauri::command]
pub async fn get_menu_payload(
    state: State<'_, Arc<AppState>>,
) -> Result<serde_json::Value, String> {
    Ok(state
        .current_menu_payload
        .read()
        .map(|g| g.clone())
        .unwrap_or(serde_json::Value::Null))
}

#[tauri::command]
pub async fn execute_menu_action(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
    keep_open: Option<bool>,
) -> Result<(), String> {
    crate::menus::handle_menu_event_opts(&app, &state, &id, keep_open.unwrap_or(false));
    Ok(())
}

#[tauri::command]
pub async fn resize_floating_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    width: f64,
    height: f64,
) -> Result<(), String> {
    crate::menus::resize_floating_menu(&app, &state, width, height)
}

#[tauri::command]
pub async fn close_floating_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    crate::menus::close_floating_menu(&app, &state);
    Ok(())
}

#[tauri::command]
pub async fn show_tab_context_menu(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    x: f64,
    y: f64,
) -> Result<(), String> {
    crate::menus::show_tab_context_menu(&app, &state, &tab_id, x, y)
}

#[tauri::command]
pub async fn set_gemini_panel_open(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    open: bool,
) -> Result<serde_json::Value, String> {
    browser::set_gemini_panel_open(&app, &state, open)
}

#[tauri::command]
pub async fn toggle_gemini_docked(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<serde_json::Value, String> {
    let cur = state.gemini_docked.load(std::sync::atomic::Ordering::Relaxed);
    state.gemini_docked.store(!cur, std::sync::atomic::Ordering::Relaxed);
    browser::sync_layout(&app, &state);
    let st = browser::gemini_bar_state_json(&state);
    let _ = app.emit_to("chrome", "gemini:state", &st);
    let _ = app.emit_to("gemini-bar", "gemini:bar_state", &st);
    Ok(st)
}

#[tauri::command]
pub async fn set_gemini_width(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    width: f64,
) -> Result<serde_json::Value, String> {
    if let Ok(mut g) = state.gemini_width.write() {
        *g = width.clamp(340.0, 720.0);
    }
    browser::sync_layout(&app, &state);
    let st = browser::gemini_bar_state_json(&state);
    let _ = app.emit_to("chrome", "gemini:state", &st);
    let _ = app.emit_to("gemini-bar", "gemini:bar_state", &st);
    Ok(st)
}

#[tauri::command]
pub async fn open_gemini_in_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    let _ = browser::set_gemini_panel_open(&app, &state, false);
    let url = format!("https://{}{}", "gemini.google.com", "/app");
    let _ = browser::create_tab(&app, &state, Some(url), false, true, None);
    if let Some(win) = app.get_window("main") {
        let _ = win.set_focus();
    }
    Ok(())
}

#[tauri::command]
pub async fn get_gemini_bar_state(
    state: State<'_, Arc<AppState>>,
) -> Result<serde_json::Value, String> {
    Ok(browser::gemini_bar_state_json(&state))
}

#[tauri::command]
pub async fn get_default_browser_status(
    webview: tauri::Webview,
) -> Result<DefaultBrowserStatus, String> {
    require_chrome_webview(&webview)?;
    tokio::task::spawn_blocking(crate::default_browser::get_status)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn set_as_default_browser(
    webview: tauri::Webview,
) -> Result<(String, DefaultBrowserStatus), String> {
    require_chrome_webview(&webview)?;
    tokio::task::spawn_blocking(crate::default_browser::request_set_default)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn set_flow_cloud_relay(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    relay_url: String,
) -> Result<FlowStatus, String> {
    require_chrome_webview(&webview)?;
    let clean = state.flow.configure_cloud_relay(relay_url).await?;
    let mut cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();
    cfg.flow_remote_relay_url = clean.clone();
    if !clean.is_empty() {
        cfg.flow_enabled = true;
    }
    state.storage.save_settings(&cfg)?;
    if let Ok(mut g) = state.settings.write() {
        *g = cfg.clone();
    }
    let _ = app.emit_to("chrome", "settings:updated", &cfg);
    let _ = app.emit_to("chrome", "flow:updated", &serde_json::json!({"event": "cloud_updated"}));
    Ok(state.flow.status())
}

#[tauri::command]
pub async fn show_omnibox_popup(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
    width: f64,
    items: serde_json::Value,
    selected_idx: i32,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    browser::show_omnibox_popup(&app, &state, x, y, width, items, selected_idx)
}

#[tauri::command]
pub async fn close_omnibox_popup(app: AppHandle) -> Result<(), String> {
    browser::close_omnibox_popup(&app);
    Ok(())
}

#[tauri::command]
pub async fn pick_omnibox_suggestion(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    url: String,
    tab_id: Option<String>,
) -> Result<(), String> {
    browser::close_omnibox_popup(&app);
    let _ = app.emit_to("chrome", "omnibox:picked", true);
    if let Some(tid) = tab_id.filter(|s| !s.trim().is_empty()) {
        browser::activate_tab(&app, &state, &tid)?;
        return Ok(());
    }
    let active = state.active_tab_id.read().ok().and_then(|g| g.clone());
    if let Some(aid) = active {
        let _ = browser::navigate_tab(&app, &state, &aid, &url)?;
    } else {
        let _ = browser::create_tab(&app, &state, Some(url), false, true, None)?;
    }
    Ok(())
}

pub async fn fetch_google_avatar_data_url(raw_url: &str) -> Option<String> {
    let parsed = is_public_https_url(raw_url).ok()?;
    let host = parsed.host_str()?.to_ascii_lowercase();
    let allowed = host == "googleusercontent.com"
        || host.ends_with(".googleusercontent.com")
        || host == "ggpht.com"
        || host.ends_with(".ggpht.com");
    if !allowed {
        return None;
    }
    // Upgrade low-res =s32-c / =s48-c / =s88-c Google avatar thumbnails to crisp HiDPI =s128-c
    let mut hi_url = raw_url.to_string();
    for small in ["=s24-c", "=s28-c", "=s32-c", "=s36-c", "=s40-c", "=s48-c", "=s64-c", "=s88-c"] {
        if hi_url.contains(small) {
            hi_url = hi_url.replace(small, "=s192-c");
            break;
        }
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(8))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .ok()?;
    let resp = client.get(&hi_url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let ct = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let bytes = resp.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > 512 * 1024 {
        return None;
    }
    let mime = if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if let Some(c) = ct.as_deref() {
        let l = c.to_ascii_lowercase();
        if l.contains("image/webp") {
            "image/webp"
        } else if l.contains("image/png") {
            "image/png"
        } else if l.contains("image/jpeg") || l.contains("image/jpg") {
            "image/jpeg"
        } else if l.contains("image/avif") {
            "image/avif"
        } else {
            return None;
        }
    } else {
        return None;
    };
    let b64 = base64::engine::general_purpose::STANDARD.encode(&bytes);
    Some(format!("data:{};base64,{}", mime, b64))
}

#[tauri::command]
pub async fn get_google_accounts(
    webview: tauri::Webview,
    state: State<'_, Arc<AppState>>,
) -> Result<GoogleAccountsState, String> {
    require_chrome_webview(&webview)?;
    Ok(state.storage.get_google_accounts())
}

#[tauri::command]
pub async fn show_google_account_menu(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    x: f64,
    y: f64,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    crate::menus::show_google_account_menu(&app, &state, x, y)
}

#[tauri::command]
pub async fn cancel_download(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    crate::browser::cancel_active_download(&app, &state, &id);
    Ok(())
}

#[tauri::command]
pub async fn force_close_app(
    webview: tauri::Webview,
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<(), String> {
    require_chrome_webview(&webview)?;
    crate::browser::cancel_all_active_downloads(&app, &state);
    state.force_exiting.store(true, std::sync::atomic::Ordering::SeqCst);
    crate::browser::close_omnibox_popup(&app);
    if let Some(o) = app.get_webview_window("velo-omnibox") {
        let _ = o.close();
    }
    if let Some(pop) = app.get_webview_window("ext-popup") {
        let _ = pop.close();
    }
    if let Some(m) = app.get_webview_window("velo-menu") {
        let _ = m.close();
    }
    if let Some(sheet) = app.get_window("gemini-sheet") {
        let _ = sheet.close();
    }
    crate::browser::save_current_window_bounds(&app, &state);
    state.persist_session_sync();
    app.exit(0);
    Ok(())
}

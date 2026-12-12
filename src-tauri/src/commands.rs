use crate::browser::{self, AppState};
use crate::flow::FlowWsMessage;
use crate::models::{
    Bookmark, BrowserSettings, BrowserStateSnapshot, ChromeExtInstallResult, ChromeImportSummary,
    DownloadItem, FlowItem, FlowStatus, HistoryEntry, LayoutInsets, OmniboxSuggestion,
    PasswordAuditEntry, SafeBrowsingStatus, SavedLogin, ShieldStatus, SystemStats, TabGroup,
    TabInfo, Userscript,
};
use crate::omnibox;
use crate::shield::extract_host;
use base64::Engine as _;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use uuid::Uuid;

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

#[tauri::command]
pub async fn reopen_closed_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<Option<TabInfo>, String> {
    let closed = {
        let mut stack = state.closed_tabs.write().map_err(|e| e.to_string())?;
        stack.pop()
    };
    if let Some(ct) = closed {
        let tab = browser::create_tab(&app, &state, Some(ct.url), false, true, ct.group_id)?;
        if ct.is_pinned {
            if let Ok(mut tabs) = state.tabs.write() {
                if let Some(t) = tabs.iter_mut().find(|t| t.id == tab.id) {
                    t.is_pinned = true;
                }
            }
            state.emit_state(&app);
        }
        return Ok(Some(tab));
    }
    Ok(None)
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

#[tauri::command]
pub async fn reload_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
) -> Result<(), String> {
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.reload();
    } else {
        let url = state
            .tabs
            .read()
            .ok()
            .and_then(|tabs| tabs.iter().find(|t| t.id == tab_id).map(|t| t.url.clone()));
        if let Some(u) = url {
            if !omnibox::is_internal_url(&u) {
                let _ = browser::navigate_tab(&app, &state, &tab_id, &u);
            }
        }
    }
    Ok(())
}

#[tauri::command]
pub async fn stop_tab(app: AppHandle, tab_id: String) -> Result<(), String> {
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.eval("window.stop();");
    }
    Ok(())
}

#[tauri::command]
pub async fn set_tab_zoom(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    zoom: f64,
) -> Result<f64, String> {
    let clamped = (zoom * 100.0).round().clamp(30.0, 300.0) / 100.0;
    let mut host_opt = None;
    {
        let mut tabs = state.tabs.write().map_err(|e| e.to_string())?;
        if let Some(t) = tabs.iter_mut().find(|t| t.id == tab_id) {
            t.zoom = clamped;
            host_opt = extract_host(&t.url);
        }
    }
    if let Some(host) = host_opt {
        let _ = state.storage.set_domain_zoom(&host, clamped);
    }
    let label = browser::webview_label_for_tab(&tab_id);
    if let Some(wv) = app.get_webview(&label) {
        let _ = wv.set_zoom(clamped);
    }
    state.emit_state(&app);
    Ok(clamped)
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
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    settings: BrowserSettings,
) -> Result<BrowserSettings, String> {
    let prev = state.settings.read().map(|g| g.clone()).unwrap_or_default();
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
        || prev.flow_port != settings.flow_port
        || prev.flow_bind_ip != settings.flow_bind_ip;
    if flow_restart {
        if settings.flow_enabled {
            let _ = state
                .flow
                .start(settings.flow_port, settings.flow_bind_ip.clone())
                .await;
        } else {
            state.flow.stop().await;
        }
    }

    if prev.use_system_titlebar != settings.use_system_titlebar {
        if let Some(win) = app.get_window("main") {
            let _ = win.set_decorations(settings.use_system_titlebar);
        }
    }

    let _ = app.emit_to("chrome", "settings:updated", &settings);
    if flow_restart {
        let _ = app.emit_to("chrome", "flow:updated", &serde_json::json!({"event": "restarted"}));
    }
    Ok(settings)
}

#[tauri::command]
pub async fn reset_settings(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
) -> Result<BrowserSettings, String> {
    let defaults = BrowserSettings::default();
    update_settings(app, state, defaults).await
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
    state: State<'_, Arc<AppState>>,
    range: String,
    clear_history: bool,
    clear_downloads: bool,
) -> Result<usize, String> {
    let mut count = 0;
    if clear_history {
        count += state.storage.clear_history(&range)?;
    }
    if clear_downloads {
        state.storage.clear_downloads()?;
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
    state.storage.clear_downloads()
}

pub fn is_dangerous_executable(path: &std::path::Path) -> bool {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(
        ext.as_str(),
        "exe" | "msi" | "bat" | "cmd" | "ps1" | "vbs" | "vbe" | "js" | "jse" | "wsf" | "scr"
            | "com" | "pif" | "hta" | "cpl" | "reg" | "sh" | "command" | "app"
    )
}

#[tauri::command]
pub async fn open_path(
    state: State<'_, Arc<AppState>>,
    path: String,
    reveal_parent: Option<bool>,
) -> Result<(), String> {
    let canon = std::fs::canonicalize(&path).map_err(|_| "Path does not exist".to_string())?;
    let cfg = state.settings.read().map(|g| g.clone()).unwrap_or_default();

    let allowed_roots = [
        std::path::PathBuf::from(&cfg.download_dir),
        state.storage.flow_files_dir.clone(),
        state.storage.data_dir.clone(),
    ];
    let is_allowed = allowed_roots.iter().any(|root| {
        std::fs::canonicalize(root)
            .map(|r| canon.starts_with(&r))
            .unwrap_or(false)
    });
    if !is_allowed {
        return Err("Refused to open path outside Velo data or Downloads folders".into());
    }

    let must_reveal = reveal_parent.unwrap_or(false) || (canon.is_file() && is_dangerous_executable(&canon));
    let target = if must_reveal {
        canon.parent().unwrap_or(&canon).to_path_buf()
    } else {
        canon
    };
    open::that(target).map_err(|e| format!("Failed to open path: {}", e))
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
    state: State<'_, Arc<AppState>>,
    script: Userscript,
) -> Result<Userscript, String> {
    state.storage.save_userscript(&script)
}

#[tauri::command]
pub async fn toggle_userscript(
    state: State<'_, Arc<AppState>>,
    id: String,
    enabled: bool,
) -> Result<(), String> {
    state.storage.toggle_userscript(&id, enabled)
}

#[tauri::command]
pub async fn delete_userscript(
    state: State<'_, Arc<AppState>>,
    id: String,
) -> Result<(), String> {
    state.storage.delete_userscript(&id)
}

#[tauri::command]
pub async fn get_flow_status(state: State<'_, Arc<AppState>>) -> Result<FlowStatus, String> {
    Ok(state.flow.status())
}

#[tauri::command]
pub async fn regenerate_flow_code(state: State<'_, Arc<AppState>>) -> Result<FlowStatus, String> {
    state.flow.state.regenerate_pair_code();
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
    state
        .flow
        .state
        .create_text_item(content, title, device_name, false)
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
    state
        .flow
        .state
        .save_uploaded_bytes(&filename, &bytes, device_name)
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
    state
        .flow
        .state
        .broadcast_and_notify(FlowWsMessage::ItemDeleted { id }, None);
    Ok(())
}

#[tauri::command]
pub async fn clear_flow_items(state: State<'_, Arc<AppState>>) -> Result<(), String> {
    state.storage.clear_flow_items()?;
    state
        .flow
        .state
        .broadcast_and_notify(FlowWsMessage::Cleared, None);
    Ok(())
}

#[tauri::command]
pub async fn revoke_flow_device(
    state: State<'_, Arc<AppState>>,
    device_id: String,
) -> Result<FlowStatus, String> {
    state.storage.revoke_flow_device(&device_id)?;
    Ok(state.flow.status())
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
    state.persist_session();
    if let Some(win) = app.get_window("main") {
        let _ = win.close();
    }
    Ok(())
}


#[tauri::command]
pub async fn get_logins(
    state: State<'_, Arc<AppState>>,
    query: Option<String>,
) -> Result<Vec<SavedLogin>, String> {
    state.storage.get_logins(query.as_deref().unwrap_or(""))
}

#[tauri::command]
pub async fn save_login(
    state: State<'_, Arc<AppState>>,
    login: SavedLogin,
) -> Result<SavedLogin, String> {
    state.storage.save_login(&login)
}

#[tauri::command]
pub async fn delete_login(state: State<'_, Arc<AppState>>, id: String) -> Result<(), String> {
    state.storage.delete_login(&id)
}

#[tauri::command]
pub async fn import_chrome_passwords_csv(
    state: State<'_, Arc<AppState>>,
    csv: String,
) -> Result<usize, String> {
    state.storage.import_logins_csv(&csv)
}

#[tauri::command]
pub async fn export_logins_csv(state: State<'_, Arc<AppState>>) -> Result<String, String> {
    state.storage.export_logins_csv()
}

#[tauri::command]
pub async fn autofill_login_in_tab(
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    login_id: String,
) -> Result<(), String> {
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
    state: State<'_, Arc<AppState>>,
) -> Result<Vec<PasswordAuditEntry>, String> {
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
    app: AppHandle,
    state: State<'_, Arc<AppState>>,
    tab_id: String,
    url: String,
) -> Result<String, String> {
    if let Ok(mut sb) = state.safe_browsing.write() {
        sb.allow_bypass_once(&url);
    }
    browser::navigate_tab(&app, &state, &tab_id, &url)
}

#[tauri::command]
pub async fn import_chrome_local_data(
    state: State<'_, Arc<AppState>>,
    import_bookmarks: bool,
    import_history: bool,
) -> Result<ChromeImportSummary, String> {
    state
        .storage
        .import_chrome_local_data(import_bookmarks, import_history)
}

#[tauri::command]
pub async fn import_chrome_bookmarks_json(
    state: State<'_, Arc<AppState>>,
    json: String,
) -> Result<usize, String> {
    state.storage.import_chrome_bookmarks_json(&json)
}

#[tauri::command]
pub async fn install_userscript_from_url(
    state: State<'_, Arc<AppState>>,
    url: String,
) -> Result<Userscript, String> {
    let trimmed = url.trim();
    if !trimmed.starts_with("https://") {
        return Err("Only HTTPS userscript URLs are allowed".into());
    }
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(12))
        .user_agent("VeloBrowser/1.0")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(trimmed).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Download failed with HTTP {}", resp.status()));
    }
    let body = resp.text().await.map_err(|e| e.to_string())?;
    if body.len() > 2 * 1024 * 1024 {
        return Err("Userscript exceeds 2 MB safety limit".into());
    }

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
    };
    state.storage.save_userscript(&script)
}


#[tauri::command]
pub async fn focus_chrome_ui(app: AppHandle) -> Result<(), String> {
    browser::focus_chrome_webview(&app);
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

#[tauri::command]
pub async fn install_chrome_webstore_extension(
    state: State<'_, Arc<AppState>>,
    url_or_id: String,
) -> Result<ChromeExtInstallResult, String> {
    let Some(ext_id) = extract_chrome_extension_id(&url_or_id) else {
        return Err(
            "Invalid Chrome Web Store URL or Extension ID. Paste a link from chromewebstore.google.com/detail/...".into(),
        );
    };

    // Known native ad-block extensions that rely on Chrome's private declarativeNetRequest/webRequest APIs:
    // Automatically activate & refresh Velo's built-in uBlock-grade Shield filter lists!
    const KNOWN_ADBLOCK_IDS: &[(&str, &str)] = &[
        ("cjpalhdlnbpafiamejdnhcphjbkeiagm", "uBlock Origin"),
        ("ddkjiahejlhfcafbddmgiahcphecmpfh", "uBlock Origin Lite"),
        ("gighmmpiobklfepjocnamgkkbiglidom", "AdBlock"),
        ("cfhdojbkjhnklbpkdaibdccddilifddb", "Adblock Plus"),
    ];
    if let Some((_, friendly_name)) = KNOWN_ADBLOCK_IDS.iter().find(|(id, _)| *id == ext_id) {
        if let Ok(mut cfg) = state.settings.write() {
            cfg.shield_enabled = true;
            let _ = state.storage.save_settings(&cfg);
        }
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
        return Ok(ChromeExtInstallResult {
            name: (*friendly_name).to_string(),
            scripts_installed: 0,
            used_native_shield: true,
            message: format!(
                "{} uses Chrome-only network APIs that WebView2 doesn't expose, so Velo enabled its native uBlock-grade Shield ({} ad & tracker rules active) instead!",
                friendly_name, count
            ),
        });
    }

    let crx_url = format!(
        "https://{}/service/update2/crx?response=redirect&prodversion=131.0.0.0&acceptformat=crx2,crx3&x=id%3D{}%26uc",
        "clients2.google.com", ext_id
    );
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(&crx_url).send().await.map_err(|e| format!("Failed to reach Chrome Web Store: {}", e))?;
    if !resp.status().is_success() {
        return Err(format!("Chrome Web Store returned HTTP {}", resp.status()));
    }
    let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
    if bytes.len() > 25 * 1024 * 1024 {
        return Err("Extension package exceeds 25 MB limit".into());
    }
    let Some(zip_bytes) = extract_zip_slice_from_crx(&bytes) else {
        return Err("Could not unpack CRX package from Chrome Web Store".into());
    };

    let cursor = std::io::Cursor::new(zip_bytes);
    let mut archive = zip::ZipArchive::new(cursor).map_err(|e| format!("Invalid CRX archive: {}", e))?;

    let mut manifest_text = String::new();
    {
        let mut mf = archive
            .by_name("manifest.json")
            .map_err(|_| "manifest.json missing in extension".to_string())?;
        std::io::Read::read_to_string(&mut mf, &mut manifest_text).map_err(|e| e.to_string())?;
    }
    let manifest: serde_json::Value =
        serde_json::from_str(&manifest_text).map_err(|e| format!("Invalid manifest.json: {}", e))?;

    let mut ext_name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or("Chrome Extension")
        .to_string();
    if ext_name.starts_with("__MSG_") {
        ext_name = format!("Chrome Extension ({})", &ext_id[..8]);
    }
    let mut ext_desc = manifest
        .get("description")
        .and_then(|v| v.as_str())
        .unwrap_or("Installed from Chrome Web Store")
        .to_string();
    if ext_desc.starts_with("__MSG_") {
        ext_desc = "Installed from Chrome Web Store".into();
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
                if let Ok(mut f) = archive.by_name(clean) {
                    let mut buf = String::new();
                    if std::io::Read::read_to_string(&mut f, &mut buf).is_ok() {
                        js_bundle.push_str(&format!("\n/* {} */\n{}\n", clean, buf));
                    }
                }
            }
        }

        let mut css_bundle = String::new();
        if let Some(css_arr) = cs.get("css").and_then(|v| v.as_array()) {
            for cf in css_arr.iter().filter_map(|x| x.as_str()) {
                let clean = cf.trim_start_matches('/');
                if let Ok(mut f) = archive.by_name(clean) {
                    let mut buf = String::new();
                    if std::io::Read::read_to_string(&mut f, &mut buf).is_ok() {
                        css_bundle.push_str(&format!("\n/* {} */\n{}\n", clean, buf));
                    }
                }
            }
        }

        if js_bundle.trim().is_empty() && css_bundle.trim().is_empty() {
            continue;
        }

        let script = Userscript {
            id: String::new(),
            name: if cs_list.len() > 1 {
                format!("{} ({})", ext_name, i + 1)
            } else {
                ext_name.clone()
            },
            description: format!("{} [Chrome Web Store]", ext_desc),
            match_pattern,
            code: js_bundle.trim().to_string(),
            css: css_bundle.trim().to_string(),
            enabled: true,
            built_in: false,
        };
        state.storage.save_userscript(&script)?;
        installed += 1;
    }

    if installed == 0 {
        return Err(format!("Could not extract any content scripts from \"{}\".", ext_name));
    }

    Ok(ChromeExtInstallResult {
        name: ext_name.clone(),
        scripts_installed: installed,
        used_native_shield: false,
        message: format!(
            "Installed \"{}\" ({} content script group{})! Reload matching tabs to apply.",
            ext_name,
            installed,
            if installed > 1 { "s" } else { "" }
        ),
    })
}

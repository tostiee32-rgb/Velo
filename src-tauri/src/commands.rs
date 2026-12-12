use crate::browser::{self, AppState};
use crate::flow::FlowWsMessage;
use crate::models::{
    Bookmark, BrowserSettings, BrowserStateSnapshot, DownloadItem, FlowItem, FlowStatus,
    HistoryEntry, LayoutInsets, OmniboxSuggestion, SystemStats, TabGroup, TabInfo, Userscript,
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

#[tauri::command]
pub async fn open_path(path: String, reveal_parent: Option<bool>) -> Result<(), String> {
    let p = std::path::PathBuf::from(&path);
    let target = if reveal_parent.unwrap_or(false) {
        p.parent().unwrap_or(&p).to_path_buf()
    } else {
        p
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
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    let mime = item
        .mime_type
        .unwrap_or_else(|| "application/octet-stream".into());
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
